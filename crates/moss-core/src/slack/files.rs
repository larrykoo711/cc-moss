//! Atomic Slack outbox file staging and plane-isolated inbound media inbox (T2.1).
//!
//! Security invariants:
//! - Strict SSRF host allowlists before sending Bearer tokens (`is_allowed_slack_download_url`)
//!   or uploading raw bytes to presigned URLs (`is_allowed_upload_url`).
//! - Atomic staging (`<home>/outbox/.staging/<id>.tmp` with `O_NOFOLLOW | O_EXCL` & `0o600`
//!   → atomic `rename` to `<home>/outbox/files/<id>-<safe_name>` → atomic `O_APPEND` to
//!   `<home>/outbox/manifest.jsonl`).
//! - Outbox consumption rejects symlinks at any component, path traversal (`..`, absolute
//!   paths, backslashes), and files outside canonical `<home>/outbox/files/` or > 25 MiB.
//! - Inbound media downloads save strictly inside the target execution plane's isolated
//!   `<target_home>/media-inbox/` with sanitized filenames, a 10 MiB per-file ceiling,
//!   and deterministic LRU eviction capped at 500 MiB.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::slack::redact_text;
use crate::slack::routing::validate_channel_id;
use crate::slot::{now_ms, rfc3339};

/// Schema version for `outbox/manifest.jsonl` and `outbox/results.jsonl`.
pub const OUTBOX_SCHEMA: u32 = 1;
/// Subdirectory under a Moss home holding atomic outbound file uploads.
pub const OUTBOX_DIR: &str = "outbox";
/// Subdirectory under a Moss or channel worker home holding downloaded Slack attachments.
/// Kept distinct from `<home>/inbox/` (reserved exclusively for Moss prompt JSON messages).
pub const MEDIA_INBOX_DIR: &str = "media-inbox";
/// Maximum outbound upload size accepted by the outbox pipeline (25 MiB).
pub const OUTBOX_MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;
/// Maximum size of a single inbound Slack attachment downloaded to `media-inbox/` (10 MiB).
pub const INBOUND_MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
/// Maximum total disk footprint per plane's `media-inbox/` before LRU eviction (500 MiB).
pub const INBOUND_CACHE_MAX_BYTES: u64 = 500 * 1024 * 1024;
/// Maximum number of inbound Slack attachments processed per message/burst.
pub const MAX_INBOUND_FILES_PER_MESSAGE: usize = 5;

const MAX_SANITIZED_FILENAME_CHARS: usize = 120;
const MAX_SANITIZED_FILENAME_BYTES: usize = 180;
/// Maximum bytes read from a single outbox JSONL log file (16 MiB).
const MAX_OUTBOX_JSONL_BYTES: usize = 16 * 1024 * 1024;
const FALLBACK_FILENAME: &str = "attachment.bin";

// ---------------------------------------------------------------- SSRF URL guards

/// Validate that `raw` is a safe Slack private-file download URL before ever
/// attaching `Authorization: Bearer <bot_token>`.
///
/// - Release builds: ONLY `https://*.slack.com/...` (including `files.slack.com`,
///   `files-pri.slack.com`, `files-origin.slack.com`), default HTTPS port (omitted or 443),
///   zero userinfo (`@`), zero control chars/backslashes.
/// - Debug builds: additionally permits `http://127.0.0.1[:port]/...` and
///   `http://localhost[:port]/...` for isolated loopback tests.
pub fn is_allowed_slack_download_url(raw: &str) -> bool {
    is_allowed_url(raw, &["slack.com"])
}

/// Validate that `raw` is a safe external presigned upload URL returned by
/// `files.getUploadURLExternal`.
///
/// - Release builds: ONLY `https://*.slack.com/...`, `https://*.slack-edge.com/...`,
///   or `https://*.amazonaws.com/...`, default HTTPS port (omitted or 443),
///   zero userinfo (`@`), zero control chars/backslashes.
/// - Debug builds: additionally permits `http://127.0.0.1[:port]/...` and
///   `http://localhost[:port]/...` for isolated loopback tests.
pub fn is_allowed_upload_url(raw: &str) -> bool {
    is_allowed_url(raw, &["slack.com", "slack-edge.com", "amazonaws.com"])
}

/// Validate that `raw` is a safe Slack public CDN avatar URL (`avatars.slack-edge.com`,
/// `ca.slack-edge.com`, `*.slack.com`, or `secure.gravatar.com`).
///
/// Never attach a Slack Bot token when fetching avatar URLs.
/// In debug builds, additionally permits `http://127.0.0.1[:port]/...` and
/// `http://localhost[:port]/...` for isolated loopback tests.
pub fn is_allowed_avatar_url(raw: &str) -> bool {
    is_allowed_url(raw, &["slack-edge.com", "slack.com", "gravatar.com"])
}

fn is_allowed_url(raw: &str, allowed_https_suffixes: &[&str]) -> bool {
    if raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return false;
    }

    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };

    // Split authority from path/query/fragment. Require a leading `/` path component.
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    if authority.is_empty() || !tail.starts_with('/') {
        return false;
    }
    // Reject userinfo (`user:pass@host`) and bracketed IPv6 literals.
    if authority.contains('@') || authority.contains('[') || authority.contains(']') {
        return false;
    }

    let (host_raw, port_raw) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host_raw.is_empty() {
        return false;
    }
    let host = host_raw.to_ascii_lowercase();

    if scheme.eq_ignore_ascii_case("https") {
        if let Some(p) = port_raw {
            if p != "443" {
                return false;
            }
        }
        if !is_valid_hostname(&host) {
            return false;
        }
        return allowed_https_suffixes
            .iter()
            .any(|suffix| is_strict_subdomain(&host, suffix));
    }

    #[cfg(debug_assertions)]
    if scheme.eq_ignore_ascii_case("http") && (host == "127.0.0.1" || host == "localhost") {
        if let Some(p) = port_raw {
            let Ok(num) = p.parse::<u16>() else {
                return false;
            };
            if num == 0 {
                return false;
            }
        }
        return true;
    }

    false
}

fn is_valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        let bytes = label.as_bytes();
        if bytes.first() == Some(&b'-') || bytes.last() == Some(&b'-') {
            return false;
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        {
            return false;
        }
    }
    true
}

fn is_strict_subdomain(host: &str, base_domain: &str) -> bool {
    host.len() > base_domain.len() + 1
        && host.ends_with(base_domain)
        && host.as_bytes()[host.len() - base_domain.len() - 1] == b'.'
}

// ---------------------------------------------------------------- filename sanitization

/// Sanitize an untrusted filename into a safe single path component:
/// - Strips `/` and `\`, NUL bytes, and all control characters.
/// - Collapses repeated `..` sequences so traversal tokens can never appear.
/// - Trims leading dots/spaces and trailing spaces.
/// - Caps length to both `120` chars and `180` UTF-8 bytes on valid char boundaries
///   (preserving a short ASCII extension `<= 16` bytes) so `<ulid>-preview-<name>`
///   never exceeds APFS/ext4 `NAME_MAX` (255 bytes).
/// - Falls back to `"attachment.bin"` if nothing usable remains.
pub fn sanitize_filename(raw: &str) -> String {
    let mut cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && c != '/' && c != '\\')
        .collect();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", ".");
    }
    let trimmed = cleaned
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end_matches(|c: char| c.is_whitespace());
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return FALLBACK_FILENAME.to_string();
    }
    if trimmed.chars().count() <= MAX_SANITIZED_FILENAME_CHARS
        && trimmed.len() <= MAX_SANITIZED_FILENAME_BYTES
    {
        return trimmed.to_string();
    }

    // Preserve a short ASCII extension (e.g. `.png`, `.pdf`, `.md`) when truncating long names.
    if let Some((stem, ext)) = trimmed.rsplit_once('.') {
        if !stem.is_empty()
            && !ext.is_empty()
            && ext.len() <= 16
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
        {
            let ext_len = ext.len() + 1; // ASCII-only, so char count == UTF-8 byte count
            let keep_chars = MAX_SANITIZED_FILENAME_CHARS.saturating_sub(ext_len);
            let keep_bytes = MAX_SANITIZED_FILENAME_BYTES.saturating_sub(ext_len);
            if keep_chars > 0 && keep_bytes > 0 {
                let prefix = truncate_str_chars_and_bytes(stem, keep_chars, keep_bytes)
                    .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
                if !prefix.is_empty() {
                    return format!("{prefix}.{ext}");
                }
            }
        }
    }

    let capped = truncate_str_chars_and_bytes(
        trimmed,
        MAX_SANITIZED_FILENAME_CHARS,
        MAX_SANITIZED_FILENAME_BYTES,
    )
    .trim_end_matches(|c: char| c.is_whitespace());
    if capped.is_empty() || capped == "." || capped == ".." {
        FALLBACK_FILENAME.to_string()
    } else {
        capped.to_string()
    }
}

fn truncate_str_chars_and_bytes(s: &str, max_chars: usize, max_bytes: usize) -> &str {
    let mut end = 0usize;
    for (chars, (idx, ch)) in s.char_indices().enumerate() {
        let next_end = idx + ch.len_utf8();
        if chars >= max_chars || next_end > max_bytes {
            break;
        }
        end = next_end;
    }
    &s[..end]
}

/// Return `true` if `name` has an `.svg` or `.svgz` extension either in its raw
/// trimmed form (ignoring trailing spaces/slashes/dots) or after [`sanitize_filename`]
/// normalization and truncation.
pub fn is_svg_filename(name: &str) -> bool {
    let has_svg_ext = |s: &str| {
        let trimmed = s
            .trim()
            .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '/' | '\\' | '.'));
        let lower = trimmed.to_ascii_lowercase();
        lower.ends_with(".svg") || lower.ends_with(".svgz")
    };
    has_svg_ext(name) || has_svg_ext(&sanitize_filename(name))
}

fn sanitize_file_id(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned
    }
}

// ---------------------------------------------------------------- Slack Canvas / Quip Markdown cleaner

/// Detect whether an inbound Slack file is a Slack Canvas / Huddle AI Notes document
/// (`filetype == "quip"`, `mimetype == "application/vnd.slack-docs"`, or raw HTML
/// containing Slack's `quip-canvas-content` wrapper).
pub fn is_slack_canvas_doc(
    filetype: Option<&str>,
    mimetype: Option<&str>,
    raw_bytes: &[u8],
) -> bool {
    if filetype.is_some_and(|ft| ft.trim().eq_ignore_ascii_case("quip")) {
        return true;
    }
    if mimetype.is_some_and(|mt| {
        mt.split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("application/vnd.slack-docs")
    }) {
        return true;
    }
    if raw_bytes.is_empty() {
        return false;
    }
    let sample_len = raw_bytes.len().min(4096);
    let head = String::from_utf8_lossy(&raw_bytes[..sample_len]);
    let trimmed = head.trim_start_matches('\u{feff}').trim_start();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("<div class=\"quip-canvas-content\"")
        || lower.starts_with("<div class='quip-canvas-content'")
        || lower.contains("quip-canvas-content")
}

/// Produce a readable, sanitized `.md` filename `<safe_file_id>-<clean-title>.md`
/// for a parsed Slack Canvas / Huddle AI Notes document (never `attachment.bin`).
pub fn readable_canvas_filename(
    file_id: &str,
    title: Option<&str>,
    fallback_name: Option<&str>,
) -> String {
    let safe_id = sanitize_file_id(file_id);

    let clean_stem = |raw: &str| -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(FALLBACK_FILENAME) {
            return None;
        }
        // Strip known extensions before sanitizing so we don't emit `.bin.md` or `.md.md`.
        let mut without_ext = trimmed;
        for ext in [".md", ".markdown", ".html", ".htm", ".bin", ".quip"] {
            if let Some(prefix) = strip_suffix_ci(without_ext, ext) {
                without_ext = prefix;
                break;
            }
        }
        let mut buf = String::with_capacity(without_ext.len());
        for ch in without_ext.chars() {
            if ch.is_control() {
                continue;
            }
            if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                buf.push('-');
            } else {
                buf.push(ch);
            }
        }
        while buf.contains("..") {
            buf = buf.replace("..", ".");
        }
        // Collapse repeated spaces and dashes cleanly.
        let mut collapsed = String::with_capacity(buf.len());
        let mut prev_ws = false;
        let mut prev_dash = false;
        for ch in buf.chars() {
            if ch.is_whitespace() {
                if !prev_ws {
                    collapsed.push(' ');
                }
                prev_ws = true;
                prev_dash = false;
            } else if ch == '-' {
                if !prev_dash {
                    collapsed.push('-');
                }
                prev_dash = true;
                prev_ws = false;
            } else {
                collapsed.push(ch);
                prev_ws = false;
                prev_dash = false;
            }
        }
        let final_stem = collapsed
            .trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '-')
            .to_string();
        if final_stem.is_empty() || final_stem.eq_ignore_ascii_case("attachment") {
            None
        } else {
            Some(final_stem)
        }
    };

    let stem = title
        .and_then(clean_stem)
        .or_else(|| fallback_name.and_then(clean_stem))
        .unwrap_or_else(|| "canvas".to_string());

    // Reserve bytes/chars for `<safe_id>-` and `.md` within safe NAME_MAX bounds.
    let overhead_chars = safe_id.chars().count() + 1 + 3;
    let overhead_bytes = safe_id.len() + 1 + 3;
    let keep_chars = MAX_SANITIZED_FILENAME_CHARS
        .saturating_sub(overhead_chars)
        .max(16);
    let keep_bytes = MAX_SANITIZED_FILENAME_BYTES
        .saturating_sub(overhead_bytes)
        .max(24);
    let capped = truncate_str_chars_and_bytes(&stem, keep_chars, keep_bytes)
        .trim_end_matches(|c: char| c.is_whitespace() || c == '.' || c == '-');
    let final_stem = if capped.is_empty() { "canvas" } else { capped };
    format!("{safe_id}-{final_stem}.md")
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    if s.len() < suffix.len() {
        return None;
    }
    let split = s.len() - suffix.len();
    if !s.is_char_boundary(split) {
        return None;
    }
    s[split..]
        .eq_ignore_ascii_case(suffix)
        .then_some(&s[..split])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CanvasListKind {
    Unordered,
    Ordered(usize),
}

struct CanvasLinkState {
    href: Option<String>,
    text: String,
    from_control: bool,
}

/// Parse Slack Canvas / Huddle AI Notes HTML (`<div class="quip-canvas-content">...`)
/// into `(Option<title>, structured_markdown)`:
/// - Extracts clean title from the first `<h1>...</h1>` when present.
/// - Converts headings (`h1`–`h6`), paragraphs, lists (`ul`/`ol`/`li`), bold, italic,
///   strikethrough, inline `code`, fenced `pre`, blockquotes, and links to Markdown.
/// - Strips `<control>`, `<img>`, `<svg>`, `<script>`, `<style>` noise and decodes HTML entities.
/// - Resolves `<control><a>@U...</a></control>` and bare `@U[A-Z0-9]+` user mentions
///   via `resolve_user`.
pub fn clean_slack_canvas_to_markdown(
    raw_html: &str,
    resolve_user: impl Fn(&str) -> Option<String>,
) -> (Option<String>, String) {
    let mut out = String::with_capacity(raw_html.len());
    let mut title: Option<String> = None;
    let mut in_h1 = false;
    let mut h1_plain = String::new();
    let mut skip_depth: usize = 0;
    let mut in_pre = false;
    let mut in_code = false;
    let mut in_control: usize = 0;
    let mut in_blockquote: usize = 0;
    let mut list_stack: Vec<CanvasListKind> = Vec::new();
    let mut link_stack: Vec<CanvasLinkState> = Vec::new();

    let push_text = |text: &str,
                     out: &mut String,
                     in_h1: bool,
                     h1_plain: &mut String,
                     link_stack: &mut [CanvasLinkState]| {
        if let Some(link) = link_stack.last_mut() {
            link.text.push_str(text);
        } else {
            out.push_str(text);
        }
        if in_h1 {
            h1_plain.push_str(text);
        }
    };

    let bytes = raw_html.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Skip HTML comments `<!-- ... -->`.
            if raw_html[i..].starts_with("<!--") {
                if let Some(end) = raw_html[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                    continue;
                }
                break;
            }
            if let Some(rel_end) = find_html_tag_end(&raw_html[i..]) {
                let tag_body = &raw_html[i + 1..i + rel_end];
                i += rel_end + 1;
                let trimmed = tag_body.trim();
                if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
                    continue;
                }
                let closing = trimmed.starts_with('/');
                let self_closing = trimmed.ends_with('/');
                let inner = trimmed.trim_start_matches('/').trim_end_matches('/').trim();
                let name_end = inner
                    .find(|c: char| c.is_whitespace() || c == '/')
                    .unwrap_or(inner.len());
                let tag_name = inner[..name_end].to_ascii_lowercase();
                let raw_attrs = &inner[name_end..];

                if matches!(tag_name.as_str(), "script" | "style" | "head" | "svg") {
                    if closing {
                        skip_depth = skip_depth.saturating_sub(1);
                    } else if !self_closing {
                        skip_depth += 1;
                    }
                    continue;
                }
                if skip_depth > 0 {
                    continue;
                }

                match tag_name.as_str() {
                    "img" | "meta" | "link" | "input" | "button" | "source" => {}
                    "control" => {
                        if closing {
                            in_control = in_control.saturating_sub(1);
                        } else if !self_closing {
                            in_control += 1;
                        }
                    }
                    "br" => {
                        if link_stack.is_empty() {
                            out.push('\n');
                            if in_blockquote > 0 {
                                out.push_str(&"> ".repeat(in_blockquote));
                            }
                        }
                    }
                    "hr" => {
                        ensure_blank_line(&mut out);
                        out.push_str("---\n\n");
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        let level = tag_name.as_bytes()[1].saturating_sub(b'0') as usize;
                        if closing {
                            if tag_name == "h1" && in_h1 {
                                in_h1 = false;
                                if title.is_none() {
                                    let clean_t: String =
                                        h1_plain.split_whitespace().collect::<Vec<_>>().join(" ");
                                    if !clean_t.is_empty() {
                                        title = Some(clean_t);
                                    }
                                }
                                h1_plain.clear();
                            }
                            ensure_blank_line(&mut out);
                        } else {
                            ensure_blank_line(&mut out);
                            for _ in 0..level {
                                out.push('#');
                            }
                            out.push(' ');
                            if tag_name == "h1" && title.is_none() {
                                in_h1 = true;
                                h1_plain.clear();
                            }
                        }
                    }
                    "p" | "section" | "article" | "header" | "footer" => {
                        if closing || (!out.is_empty() && !out.ends_with('\n')) {
                            ensure_blank_line(&mut out);
                        }
                    }
                    "div" => {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    "blockquote" => {
                        if closing {
                            in_blockquote = in_blockquote.saturating_sub(1);
                            ensure_blank_line(&mut out);
                        } else {
                            in_blockquote += 1;
                            ensure_blank_line(&mut out);
                            out.push_str(&"> ".repeat(in_blockquote));
                        }
                    }
                    "ul" => {
                        if closing {
                            list_stack.pop();
                            if list_stack.is_empty() {
                                ensure_blank_line(&mut out);
                            }
                        } else {
                            if list_stack.is_empty() {
                                ensure_blank_line(&mut out);
                            } else if !out.ends_with('\n') {
                                out.push('\n');
                            }
                            list_stack.push(CanvasListKind::Unordered);
                        }
                    }
                    "ol" => {
                        if closing {
                            list_stack.pop();
                            if list_stack.is_empty() {
                                ensure_blank_line(&mut out);
                            }
                        } else {
                            if list_stack.is_empty() {
                                ensure_blank_line(&mut out);
                            } else if !out.ends_with('\n') {
                                out.push('\n');
                            }
                            list_stack.push(CanvasListKind::Ordered(0));
                        }
                    }
                    "li" => {
                        if closing {
                            if !out.ends_with('\n') {
                                out.push('\n');
                            }
                        } else {
                            if !out.is_empty() && !out.ends_with('\n') {
                                out.push('\n');
                            }
                            let depth = list_stack.len().saturating_sub(1);
                            for _ in 0..depth {
                                out.push_str("  ");
                            }
                            match list_stack.last_mut() {
                                Some(CanvasListKind::Ordered(n)) => {
                                    *n += 1;
                                    out.push_str(&format!("{}. ", *n));
                                }
                                _ => {
                                    out.push_str("- ");
                                }
                            }
                        }
                    }
                    "b" | "strong" => {
                        if !in_pre && !in_code {
                            if let Some(link) = link_stack.last_mut() {
                                link.text.push_str("**");
                            } else {
                                out.push_str("**");
                            }
                        }
                    }
                    "i" | "em" => {
                        if !in_pre && !in_code {
                            if let Some(link) = link_stack.last_mut() {
                                link.text.push('*');
                            } else {
                                out.push('*');
                            }
                        }
                    }
                    "del" | "s" | "strike" => {
                        if !in_pre && !in_code {
                            if let Some(link) = link_stack.last_mut() {
                                link.text.push_str("~~");
                            } else {
                                out.push_str("~~");
                            }
                        }
                    }
                    "pre" => {
                        if closing {
                            if in_pre {
                                if !out.ends_with('\n') {
                                    out.push('\n');
                                }
                                out.push_str("```\n\n");
                                in_pre = false;
                            }
                        } else {
                            ensure_blank_line(&mut out);
                            out.push_str("```\n");
                            in_pre = true;
                        }
                    }
                    "code" => {
                        if !in_pre {
                            if closing {
                                if in_code {
                                    if let Some(link) = link_stack.last_mut() {
                                        link.text.push('`');
                                    } else {
                                        out.push('`');
                                    }
                                    in_code = false;
                                }
                            } else if !in_code {
                                if let Some(link) = link_stack.last_mut() {
                                    link.text.push('`');
                                } else {
                                    out.push('`');
                                }
                                in_code = true;
                            }
                        }
                    }
                    "a" => {
                        if closing {
                            if let Some(link) = link_stack.pop() {
                                let label = link.text.trim();
                                let rendered = if link.from_control
                                    || label.starts_with('@')
                                    || link.href.as_deref().is_none_or(|h| h.is_empty())
                                {
                                    label.to_string()
                                } else if let Some(href) = link.href.as_deref() {
                                    let valid_scheme = href.starts_with("https://")
                                        || href.starts_with("http://")
                                        || href.starts_with("mailto:")
                                        || href.starts_with("slack://");
                                    if !valid_scheme {
                                        label.to_string()
                                    } else if label.is_empty() || label == href {
                                        href.to_string()
                                    } else {
                                        format!("[{label}]({href})")
                                    }
                                } else {
                                    label.to_string()
                                };
                                if let Some(parent) = link_stack.last_mut() {
                                    parent.text.push_str(&rendered);
                                } else {
                                    out.push_str(&rendered);
                                }
                            }
                        } else if !self_closing {
                            let href = extract_html_attr(raw_attrs, "href")
                                .map(|h| decode_html_entities(&h).trim().to_string())
                                .filter(|h| !h.is_empty());
                            link_stack.push(CanvasLinkState {
                                href,
                                text: String::new(),
                                from_control: in_control > 0,
                            });
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }

        // Plain text run until next `<`.
        let next_tag = raw_html[i..]
            .find('<')
            .map_or(raw_html.len(), |rel| i + rel);
        let chunk = &raw_html[i..next_tag];
        i = next_tag;

        if skip_depth > 0 || chunk.is_empty() {
            continue;
        }

        let decoded = decode_html_entities(chunk);
        if in_pre {
            push_text(&decoded, &mut out, in_h1, &mut h1_plain, &mut link_stack);
        } else {
            let collapsed = collapse_html_whitespace(&decoded);
            if collapsed.is_empty() {
                continue;
            }
            // Avoid leading spaces right after a newline or list bullet/heading prefix.
            let text_to_push = if collapsed == " "
                && (out.is_empty()
                    || out.ends_with('\n')
                    || out.ends_with(' ')
                    || out.ends_with("# "))
                && link_stack.is_empty()
            {
                String::new()
            } else {
                let resolved = if in_code {
                    collapsed
                } else {
                    resolve_canvas_user_mentions(&collapsed, &resolve_user)
                };
                if (out.is_empty() || out.ends_with('\n')) && link_stack.is_empty() {
                    resolved.trim_start().to_string()
                } else {
                    resolved
                }
            };
            if !text_to_push.is_empty() {
                push_text(
                    &text_to_push,
                    &mut out,
                    in_h1,
                    &mut h1_plain,
                    &mut link_stack,
                );
            }
        }
    }

    // Flush any unclosed link buffer.
    for link in link_stack {
        if !link.text.trim().is_empty() {
            out.push_str(link.text.trim());
        }
    }

    let cleaned_md = tidy_canvas_markdown(&out);
    (title, cleaned_md)
}

fn ensure_blank_line(out: &mut String) {
    let trimmed_end = out.trim_end_matches(' ');
    if trimmed_end.len() != out.len() {
        out.truncate(trimmed_end.len());
    }
    if out.is_empty() {
        return;
    }
    if out.ends_with("\n\n") {
        return;
    }
    if out.ends_with('\n') {
        out.push('\n');
    } else {
        out.push_str("\n\n");
    }
}

fn find_html_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in s.bytes().enumerate().skip(1) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(idx),
            None => {}
        }
    }
    None
}

fn extract_html_attr(raw_attrs: &str, target: &str) -> Option<String> {
    let bytes = raw_attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name = &raw_attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1; // skip `=`
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != q {
                i += 1;
            }
            let val = &raw_attrs[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            val
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &raw_attrs[val_start..i]
        };
        if name.eq_ignore_ascii_case(target) {
            return Some(value.to_string());
        }
    }
    None
}

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';').filter(|&pos| pos <= 12) {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'.to_string()),
                "lt" => Some('<'.to_string()),
                "gt" => Some('>'.to_string()),
                "quot" => Some('"'.to_string()),
                "apos" => Some('\''.to_string()),
                "nbsp" => Some(' '.to_string()),
                "mdash" => Some('—'.to_string()),
                "ndash" => Some('–'.to_string()),
                "hellip" => Some('…'.to_string()),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                _ if entity.starts_with('#') => entity[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push_str(&ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn collapse_html_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_ws = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    out
}

fn resolve_canvas_user_mentions(
    text: &str,
    resolve_user: &impl Fn(&str) -> Option<String>,
) -> String {
    if !text.contains('@') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'@' {
            let left_ok = i == 0
                || text[..i]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')));
            if left_ok {
                let after = &text[i + 1..];
                let uid_len = after
                    .bytes()
                    .take_while(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                    .count();
                if uid_len >= 7
                    && matches!(after.as_bytes().first(), Some(b'U' | b'W'))
                    && after[uid_len..]
                        .chars()
                        .next()
                        .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
                {
                    let uid = &after[..uid_len];
                    if let Some(display) = resolve_user(uid)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                    {
                        if display.starts_with('@') {
                            out.push_str(&display);
                        } else {
                            out.push('@');
                            out.push_str(&display);
                        }
                        i += 1 + uid_len;
                        continue;
                    }
                }
            }
            out.push('@');
            i += 1;
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn tidy_canvas_markdown(raw: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut blank_run = 0usize;
    let mut in_fence = false;
    for line in raw.replace("\r\n", "\n").split('\n') {
        let trimmed_end = line.trim_end();
        if trimmed_end.starts_with("```") {
            in_fence = !in_fence;
            blank_run = 0;
            out.push(trimmed_end.to_string());
            continue;
        }
        if in_fence {
            out.push(trimmed_end.to_string());
            continue;
        }
        if trimmed_end.is_empty() {
            if !out.is_empty() && blank_run == 0 {
                out.push(String::new());
                blank_run += 1;
            }
        } else {
            blank_run = 0;
            out.push(trimmed_end.to_string());
        }
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

// ---------------------------------------------------------------- Atomic Outbox

/// How the Slack bridge should deliver a staged outbox artifact (extensible by T2.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxDeliveryMode {
    #[default]
    FileUpload,
    CanvasOrMd,
    HtmlWithPreview,
    VisualBrief,
}

/// One staged artifact entry persisted in `<home>/outbox/manifest.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxItem {
    pub schema: u32,
    pub id: String,
    pub created_at: String,
    pub channel_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
    pub title: String,
    pub filename: String,
    pub rel_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_rel_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teaser: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet_type: Option<String>,
    #[serde(default)]
    pub mode: OutboxDeliveryMode,
}

/// Metadata passed to [`stage_outbox_bytes`] or [`stage_outbox_file`].
#[derive(Debug, Clone, Default)]
pub struct OutboxStageRequest {
    pub channel_id: String,
    pub thread_ts: Option<String>,
    pub title: String,
    pub initial_comment: Option<String>,
    pub teaser: Option<String>,
    pub snippet_type: Option<String>,
    pub mode: OutboxDeliveryMode,
    pub preview_rel_path: Option<String>,
}

/// Terminal settlement status recorded in `<home>/outbox/results.jsonl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxStatus {
    Sent,
    MissingScope,
    Rejected,
    Failed,
}

/// Append-only delivery receipt written to `<home>/outbox/results.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxResult {
    pub schema: u32,
    pub id: String,
    pub status: OutboxStatus,
    pub completed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slack_file_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `<home>/outbox/`.
pub fn outbox_dir(home: &Path) -> PathBuf {
    home.join(OUTBOX_DIR)
}

/// `<home>/outbox/files/`.
pub fn outbox_files_dir(home: &Path) -> PathBuf {
    outbox_dir(home).join("files")
}

/// `<home>/outbox/.staging/`.
pub fn outbox_staging_dir(home: &Path) -> PathBuf {
    outbox_dir(home).join(".staging")
}

/// `<home>/outbox/manifest.jsonl`.
pub fn outbox_manifest_path(home: &Path) -> PathBuf {
    outbox_dir(home).join("manifest.jsonl")
}

/// `<home>/outbox/results.jsonl`.
pub fn outbox_results_path(home: &Path) -> PathBuf {
    outbox_dir(home).join("results.jsonl")
}

/// `<home>/media-inbox/`.
pub fn media_inbox_dir(home: &Path) -> PathBuf {
    home.join(MEDIA_INBOX_DIR)
}

/// Atomically stage raw bytes into `<home>/outbox/`:
/// 1. Validates size (`1..=25 MiB`) and target `channel_id`.
/// 2. Writes `<home>/outbox/.staging/<id>.tmp` with `O_NOFOLLOW | O_EXCL` & `0o600` + `fsync`.
/// 3. Atomically renames to `<home>/outbox/files/<id>-<safe_name>`.
/// 4. Appends one JSON line to `<home>/outbox/manifest.jsonl` (`O_APPEND | O_NOFOLLOW`, `0o600`).
pub fn stage_outbox_bytes(
    home: &Path,
    filename: &str,
    bytes: &[u8],
    req: OutboxStageRequest,
) -> Result<OutboxItem> {
    if bytes.is_empty() {
        bail!("cannot stage empty file into outbox");
    }
    if bytes.len() > OUTBOX_MAX_UPLOAD_BYTES {
        bail!(
            "outbox file size {} exceeds {} byte limit",
            bytes.len(),
            OUTBOX_MAX_UPLOAD_BYTES
        );
    }
    validate_channel_id(&req.channel_id)
        .map_err(|e| anyhow::anyhow!("invalid outbox channel_id `{}`: {e}", req.channel_id))?;

    let staging_dir = ensure_real_dir_chain(home, &[OUTBOX_DIR, ".staging"])?;
    let files_dir = ensure_real_dir_chain(home, &[OUTBOX_DIR, "files"])?;

    let id = ulid::Ulid::generate().to_string();
    let safe_name = sanitize_filename(filename);
    let stored_name = format!("{id}-{safe_name}");
    let tmp_path = staging_dir.join(format!("{id}.tmp"));
    let final_path = files_dir.join(&stored_name);

    write_atomic_no_follow(&tmp_path, &final_path, bytes)
        .with_context(|| format!("failed to stage outbox file {}", final_path.display()))?;

    let title = if req.title.trim().is_empty() {
        safe_name.clone()
    } else {
        req.title.trim().to_string()
    };
    let item = OutboxItem {
        schema: OUTBOX_SCHEMA,
        id,
        created_at: rfc3339(now_ms()),
        channel_id: req.channel_id,
        thread_ts: clean_opt(req.thread_ts.as_deref()),
        title,
        filename: safe_name,
        rel_path: format!("files/{stored_name}"),
        preview_rel_path: clean_opt(req.preview_rel_path.as_deref()),
        initial_comment: clean_opt(req.initial_comment.as_deref()),
        teaser: clean_opt(req.teaser.as_deref()),
        snippet_type: clean_opt(req.snippet_type.as_deref()),
        mode: req.mode,
    };

    let manifest_path = outbox_manifest_path(home);
    if let Err(e) = append_jsonl_private(&manifest_path, &item) {
        let _ = std::fs::remove_file(&final_path);
        return Err(e).with_context(|| format!("failed to append {}", manifest_path.display()));
    }
    Ok(item)
}

/// Stage an existing local regular file (up to 25 MiB) into `<home>/outbox/`.
///
/// Opens with `O_NOFOLLOW` and validates via `fstat` (`file.metadata()`) plus bounded reading
/// so symlink swaps or concurrent file growth cannot bypass the regular-file or 25 MiB caps.
pub fn stage_outbox_file(
    home: &Path,
    source_path: &Path,
    filename: Option<&str>,
    req: OutboxStageRequest,
) -> Result<OutboxItem> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(source_path)
        .with_context(|| format!("cannot open source file {}", source_path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("cannot stat source file {}", source_path.display()))?;
    if !meta.is_file() {
        bail!(
            "source path {} is not a regular file",
            source_path.display()
        );
    }
    if meta.len() > OUTBOX_MAX_UPLOAD_BYTES as u64 {
        bail!(
            "source file {} ({} bytes) exceeds {} byte limit",
            source_path.display(),
            meta.len(),
            OUTBOX_MAX_UPLOAD_BYTES
        );
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take((OUTBOX_MAX_UPLOAD_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .with_context(|| format!("cannot read source file {}", source_path.display()))?;
    if bytes.len() > OUTBOX_MAX_UPLOAD_BYTES {
        bail!(
            "source file {} exceeds {} byte limit",
            source_path.display(),
            OUTBOX_MAX_UPLOAD_BYTES
        );
    }
    let derived_name = filename
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            source_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| FALLBACK_FILENAME.to_string());
    stage_outbox_bytes(home, &derived_name, &bytes, req)
}

/// Verify that `rel_path` points strictly to a regular file inside canonical
/// `<home>/outbox/files/` with no symlinks at any component, no path traversal,
/// and size `<= OUTBOX_MAX_UPLOAD_BYTES`.
///
/// Accepts either `"files/<name>"` (as stored in `OutboxItem::rel_path`) or
/// `"<name>"` relative directly to `<home>/outbox/files/`.
pub fn verify_outbox_file_path(home: &Path, rel_path: &str) -> Result<PathBuf> {
    if rel_path.is_empty()
        || rel_path.contains('\0')
        || rel_path.contains('\\')
        || rel_path.chars().any(char::is_control)
    {
        bail!("invalid outbox file path");
    }
    let raw = Path::new(rel_path);
    if raw.is_absolute() || rel_path.starts_with('/') {
        bail!("outbox path must be relative");
    }

    let sub = rel_path.strip_prefix("files/").unwrap_or(rel_path);
    if sub.is_empty() || sub.starts_with('/') {
        bail!("outbox path must name a file under outbox/files/");
    }

    let components: Vec<std::ffi::OsString> = Path::new(sub)
        .components()
        .map(|c| match c {
            Component::Normal(part) => Ok(part.to_os_string()),
            _ => bail!("outbox path contains disallowed component (`..` or root)"),
        })
        .collect::<Result<_>>()?;
    if components.is_empty() {
        bail!("empty outbox file path");
    }

    // Refuse symlinks on `<home>`, `<home>/outbox`, and `<home>/outbox/files`.
    for dir in [home.to_path_buf(), outbox_dir(home), outbox_files_dir(home)] {
        let meta = std::fs::symlink_metadata(&dir)
            .with_context(|| format!("missing outbox directory {}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            bail!("refusing symlink or non-directory {}", dir.display());
        }
    }

    let files_dir = outbox_files_dir(home);
    let mut cur = files_dir.clone();
    let last_idx = components.len() - 1;
    for (idx, part) in components.iter().enumerate() {
        cur.push(part);
        let meta = std::fs::symlink_metadata(&cur)
            .with_context(|| format!("missing outbox file {}", cur.display()))?;
        if meta.file_type().is_symlink() {
            bail!("refusing symlink in outbox path {}", cur.display());
        }
        if idx < last_idx {
            if !meta.file_type().is_dir() {
                bail!("expected directory component in outbox path");
            }
        } else {
            if !meta.file_type().is_file() {
                bail!("outbox target is not a regular file");
            }
            if meta.len() > OUTBOX_MAX_UPLOAD_BYTES as u64 {
                bail!(
                    "outbox file size {} exceeds {} byte limit",
                    meta.len(),
                    OUTBOX_MAX_UPLOAD_BYTES
                );
            }
        }
    }

    let canon_root = std::fs::canonicalize(&files_dir)
        .with_context(|| format!("cannot canonicalize {}", files_dir.display()))?;
    let canon_file = std::fs::canonicalize(&cur)
        .with_context(|| format!("cannot canonicalize {}", cur.display()))?;
    if !canon_file.starts_with(&canon_root) || canon_file == canon_root {
        bail!("outbox file escapes outbox/files/ boundary");
    }
    Ok(canon_file)
}

/// Read all settled [`OutboxResult`] entries from `<home>/outbox/results.jsonl`.
pub fn read_outbox_results(home: &Path) -> Vec<OutboxResult> {
    let Ok(text) = read_plain_jsonl(home, "results.jsonl") else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<OutboxResult>(l).ok())
        .collect()
}

/// Read pending [`OutboxItem`] entries from `<home>/outbox/manifest.jsonl`,
/// skipping any item whose `id` is already settled in `results.jsonl` or
/// duplicated within `manifest.jsonl`.
pub fn read_pending_outbox(home: &Path) -> Vec<OutboxItem> {
    let settled: HashSet<String> = read_outbox_results(home)
        .into_iter()
        .map(|r| r.id)
        .collect();
    let Ok(text) = read_plain_jsonl(home, "manifest.jsonl") else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut pending = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(item) = serde_json::from_str::<OutboxItem>(trimmed) else {
            continue;
        };
        if settled.contains(&item.id) || !seen.insert(item.id.clone()) {
            continue;
        }
        pending.push(item);
    }
    pending
}

/// Atomically append a delivery receipt to `<home>/outbox/results.jsonl`
/// (`O_APPEND | O_NOFOLLOW`, `0o600`), redacting any credential material in `error`.
pub fn record_outbox_result(home: &Path, result: &OutboxResult) -> Result<()> {
    ensure_real_dir_chain(home, &[OUTBOX_DIR])?;
    let mut sanitized = result.clone();
    sanitized.error = sanitized
        .error
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(redact_text);
    let results_path = outbox_results_path(home);
    append_jsonl_private(&results_path, &sanitized)
        .with_context(|| format!("failed to append {}", results_path.display()))
}

// ---------------------------------------------------------------- Inbound Media Inbox

/// Metadata for one inbound file attachment extracted from a Slack Events API `event.files` array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundSlackFile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filetype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mimetype: Option<String>,
    pub size: u64,
    pub download_url: String,
}

/// Extract valid downloadable file entries from a Slack Events API `event` object.
///
/// Covers direct `event.files[]` (`file_share` / image uploads), nested
/// `event.message.files[]` (`thread_broadcast` / wrapper payloads), and
/// forwarded-message `event.attachments[].files[]`, deduplicated by file ID.
pub fn extract_inbound_files(event: &Value) -> Vec<InboundSlackFile> {
    let mut out = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    let mut collect = |arr: Option<&Vec<Value>>| {
        let Some(files) = arr else {
            return;
        };
        for entry in files {
            let Some(id) = clean_opt(entry.get("id").and_then(Value::as_str)) else {
                continue;
            };
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let Some(download_url) = clean_opt(
                entry
                    .get("url_private_download")
                    .and_then(Value::as_str)
                    .or_else(|| entry.get("url_private").and_then(Value::as_str)),
            ) else {
                continue;
            };
            let name = clean_opt(
                entry
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| entry.get("title").and_then(Value::as_str)),
            )
            .unwrap_or_else(|| FALLBACK_FILENAME.to_string());
            let filetype = clean_opt(entry.get("filetype").and_then(Value::as_str));
            let mimetype = clean_opt(entry.get("mimetype").and_then(Value::as_str));
            let size = entry.get("size").and_then(Value::as_u64).unwrap_or(0);
            out.push(InboundSlackFile {
                id,
                name,
                filetype,
                mimetype,
                size,
                download_url,
            });
        }
    };

    collect(event.get("files").and_then(Value::as_array));
    collect(
        event
            .get("message")
            .and_then(|m| m.get("files"))
            .and_then(Value::as_array),
    );
    if let Some(atts) = event.get("attachments").and_then(Value::as_array) {
        for att in atts {
            collect(att.get("files").and_then(Value::as_array));
        }
    }
    out
}

/// Extract forwarded / shared message text snippets from `event.attachments[]`
/// (e.g. Slack forwarded messages or link previews when top-level `text` is empty).
pub fn extract_forwarded_attachment_text(event: &Value) -> Option<String> {
    let atts = event.get("attachments").and_then(Value::as_array)?;
    let mut snippets = Vec::new();
    for att in atts.iter().take(4) {
        let author = clean_opt(att.get("author_name").and_then(Value::as_str));
        let body = clean_opt(att.get("text").and_then(Value::as_str))
            .or_else(|| clean_opt(att.get("fallback").and_then(Value::as_str)))
            .or_else(|| clean_opt(att.get("pretext").and_then(Value::as_str)));
        if let Some(text) = body {
            match author {
                Some(a) => snippets.push(format!("[转发 · {a}] {text}")),
                None => snippets.push(format!("[转发] {text}")),
            }
        }
    }
    (!snippets.is_empty()).then(|| snippets.join("\n"))
}

/// Save downloaded inbound attachment bytes into `<target_home>/media-inbox/<safe_id>-<safe_name>`
/// atomically (`O_NOFOLLOW | O_EXCL`, `0o600`), enforcing the 10 MiB per-file cap and pruning
/// the directory to `max_cache_bytes` via LRU eviction.
pub fn save_inbound_attachment(
    target_home: &Path,
    file_id: &str,
    filename: &str,
    bytes: &[u8],
    max_cache_bytes: u64,
) -> Result<PathBuf> {
    if bytes.len() > INBOUND_MAX_FILE_BYTES {
        bail!(
            "inbound attachment size {} exceeds {} byte (10 MiB) limit",
            bytes.len(),
            INBOUND_MAX_FILE_BYTES
        );
    }
    if bytes.len() as u64 > max_cache_bytes {
        bail!(
            "inbound attachment size {} exceeds cache cap {} bytes",
            bytes.len(),
            max_cache_bytes
        );
    }
    let inbox_dir = ensure_real_dir_chain(target_home, &[MEDIA_INBOX_DIR])?;
    let safe_id = sanitize_file_id(file_id);
    let safe_name = sanitize_filename(filename);
    let prefix = format!("{safe_id}-");
    let final_name = if safe_name.starts_with(&prefix) {
        safe_name
    } else {
        format!("{prefix}{safe_name}")
    };
    let final_path = inbox_dir.join(&final_name);

    // Refuse if a directory already occupies the target name.
    if let Ok(meta) = std::fs::symlink_metadata(&final_path) {
        if meta.file_type().is_dir() {
            bail!(
                "refusing to overwrite directory at {}",
                final_path.display()
            );
        }
    }

    let tmp_name = format!(
        ".{safe_id}.{}.{}.tmp",
        std::process::id(),
        ulid::Ulid::generate()
    );
    let tmp_path = inbox_dir.join(tmp_name);
    write_atomic_no_follow(&tmp_path, &final_path, bytes)
        .with_context(|| format!("failed to write inbound media {}", final_path.display()))?;

    prune_media_inbox_lru(&inbox_dir, max_cache_bytes, Some(&final_path))?;
    Ok(final_path)
}

/// Evict oldest regular files in `dir` by `(mtime, filename)` ascending until
/// total regular-file bytes `<= max_bytes`. Never follows symlinks, and never
/// evicts `keep` (e.g. a freshly written inbound attachment).
/// Returns the number of evicted files.
pub fn prune_media_inbox_lru(dir: &Path, max_bytes: u64, keep: Option<&Path>) -> Result<usize> {
    let dir_meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        bail!(
            "refusing to prune symlink or non-directory {}",
            dir.display()
        );
    }

    struct Entry {
        mtime: SystemTime,
        name: OsString,
        path: PathBuf,
        len: u64,
    }

    let mut entries = Vec::new();
    let mut total_bytes: u64 = 0;

    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else {
            continue;
        };
        let path = item.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        // Never follow symlinks or touch subdirectories.
        if !meta.file_type().is_file() {
            continue;
        }
        let name = item.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') && name_str.ends_with(".tmp") {
            continue;
        }
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total_bytes = total_bytes.saturating_add(len);
        entries.push(Entry {
            mtime,
            name,
            path,
            len,
        });
    }

    if total_bytes <= max_bytes {
        return Ok(0);
    }

    entries.sort_by(|a, b| a.mtime.cmp(&b.mtime).then_with(|| a.name.cmp(&b.name)));
    let keep_name = keep.and_then(|p| p.file_name());
    let mut evicted = 0usize;
    for entry in entries {
        if total_bytes <= max_bytes {
            break;
        }
        if keep.is_some_and(|k| entry.path == k)
            || keep_name.is_some_and(|kn| entry.name.as_os_str() == kn)
        {
            continue;
        }
        if std::fs::remove_file(&entry.path).is_ok() {
            total_bytes = total_bytes.saturating_sub(entry.len);
            evicted += 1;
        }
    }
    Ok(evicted)
}

// ---------------------------------------------------------------- low-level I/O helpers

fn clean_opt(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Ensure `root` and every relative subdirectory component in `rel_components` exist as
/// real non-symlink directories (`0o700` when created).
pub fn ensure_real_dir_chain(root: &Path, rel_components: &[&str]) -> Result<PathBuf> {
    match std::fs::symlink_metadata(root) {
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) => {
            bail!("refusing symlink or non-directory {}", root.display());
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(root)
                .with_context(|| format!("failed to create directory {}", root.display()))?;
        }
        Err(e) => {
            return Err(e)
                .with_context(|| format!("failed to inspect directory {}", root.display()));
        }
    }

    let mut cur = root.to_path_buf();
    for part in rel_components {
        if part.is_empty()
            || *part == "."
            || *part == ".."
            || part.contains('/')
            || part.contains('\\')
            || part.contains('\0')
        {
            bail!("invalid directory component `{part}`");
        }
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => {
                bail!("refusing symlink or non-directory {}", cur.display());
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                match DirBuilder::new().mode(0o700).create(&cur) {
                    Ok(()) => {}
                    Err(create_err) if create_err.kind() == io::ErrorKind::AlreadyExists => {
                        let meta = std::fs::symlink_metadata(&cur).with_context(|| {
                            format!("failed to inspect directory {}", cur.display())
                        })?;
                        if !meta.file_type().is_dir() {
                            bail!("refusing symlink or non-directory {}", cur.display());
                        }
                    }
                    Err(create_err) => {
                        return Err(create_err).with_context(|| {
                            format!("failed to create directory {}", cur.display())
                        });
                    }
                }
            }
            Err(e) => {
                return Err(e)
                    .with_context(|| format!("failed to inspect directory {}", cur.display()));
            }
        }
    }
    Ok(cur)
}

fn write_atomic_no_follow(tmp_path: &Path, final_path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(tmp_path)?;
    let write_res = f.write_all(bytes).and_then(|()| f.sync_all());
    drop(f);
    let done = write_res.and_then(|()| std::fs::rename(tmp_path, final_path));
    if done.is_err() {
        let _ = std::fs::remove_file(tmp_path);
    }
    done
}

fn append_jsonl_private<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("refusing non-file jsonl target {}", path.display()),
            ));
        }
    }
    let mut line = serde_json::to_string(value).map_err(io::Error::other)?;
    line.push('\n');
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(path)?;
    f.write_all(line.as_bytes())?;
    f.sync_all()
}

fn read_plain_jsonl(home: &Path, filename: &str) -> io::Result<String> {
    let dir = outbox_dir(home);
    let dir_meta = std::fs::symlink_metadata(&dir)?;
    if !dir_meta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing symlink outbox dir",
        ));
    }
    let path = dir.join(filename);
    let meta = std::fs::symlink_metadata(&path)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing non-file jsonl",
        ));
    }
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)?;
    let fd_meta = f.metadata()?;
    if !fd_meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing non-file jsonl",
        ));
    }
    let mut raw = Vec::new();
    f.take((MAX_OUTBOX_JSONL_BYTES as u64) + 1)
        .read_to_end(&mut raw)?;
    if raw.len() > MAX_OUTBOX_JSONL_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("outbox jsonl exceeds {MAX_OUTBOX_JSONL_BYTES} bytes"),
        ));
    }
    String::from_utf8(raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn sanitize_filename_strips_separators_and_traversal() {
        assert_eq!(sanitize_filename("report.pdf"), "report.pdf");
        assert_eq!(sanitize_filename("../../etc/passwd"), "etcpasswd");
        assert_eq!(sanitize_filename(r"..\..\evil\run.exe"), "evilrun.exe");
        assert_eq!(sanitize_filename("..hidden.txt"), "hidden.txt");
        assert_eq!(sanitize_filename("foo\x00bar\r\n.png"), "foobar.png");
        assert_eq!(sanitize_filename("..."), "attachment.bin");
        assert_eq!(sanitize_filename("///\\\\\0\t  "), "attachment.bin");

        let long = format!("{}.png", "a".repeat(200));
        let sanitized = sanitize_filename(&long);
        assert!(sanitized.chars().count() <= 120, "{sanitized}");
        assert!(
            sanitized.ends_with(".png"),
            "extension must survive cap: {sanitized}"
        );
        assert!(!sanitized.contains('/'));
        assert!(!sanitized.contains('\\'));
        assert!(!sanitized.contains(".."));
    }

    #[test]
    fn sanitize_filename_caps_utf8_bytes_for_long_cjk_names() {
        // 100 Chinese chars = 300 UTF-8 bytes (> 255 NAME_MAX if uncapped by bytes).
        let long_cjk = format!("{}.pdf", "季度报告".repeat(25));
        assert_eq!(long_cjk.chars().count(), 104);
        assert!(long_cjk.len() > 300);

        let sanitized = sanitize_filename(&long_cjk);
        assert!(
            sanitized.len() <= MAX_SANITIZED_FILENAME_BYTES,
            "sanitized CJK filename exceeded 180 bytes ({}): {sanitized}",
            sanitized.len()
        );
        assert!(
            sanitized.ends_with(".pdf"),
            "extension must be preserved: {sanitized}"
        );

        let long_cjk_no_ext = "季度报告".repeat(25);
        let sanitized_no_ext = sanitize_filename(&long_cjk_no_ext);
        assert!(
            sanitized_no_ext.len() <= MAX_SANITIZED_FILENAME_BYTES,
            "sanitized CJK filename without ext exceeded 180 bytes ({}): {sanitized_no_ext}",
            sanitized_no_ext.len()
        );
    }

    #[test]
    fn is_svg_filename_catches_trailing_chars_case_and_truncation() {
        let truncated_svg = format!("{}.svg.{}", "a".repeat(116), "x".repeat(20));
        assert!(is_svg_filename("diagram.svg "));
        assert!(is_svg_filename("diagram.svg/"));
        assert!(is_svg_filename(&truncated_svg));
        assert!(is_svg_filename("chart.SVGZ"));

        assert!(!is_svg_filename("diagram.png"));
        assert!(!is_svg_filename("diagram.svg.png"));
        assert!(!is_svg_filename("report.md"));
    }

    #[test]
    fn stage_outbox_file_refuses_symlinks_via_nofollow() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let real = dir.path().join("secret.txt");
        std::fs::write(&real, b"sensitive").unwrap();
        let link = dir.path().join("alias.txt");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let err = stage_outbox_file(
            &home,
            &link,
            None,
            OutboxStageRequest {
                channel_id: "C0123456789".into(),
                title: "Leak".into(),
                ..Default::default()
            },
        )
        .expect_err("stage_outbox_file must refuse symlink source via O_NOFOLLOW");
        assert!(
            !err.to_string().is_empty(),
            "expected error opening symlink"
        );
    }

    #[test]
    fn outbox_stage_and_pending_dedup_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");

        let item1 = stage_outbox_bytes(
            &home,
            "../quarterly report.md",
            b"# Q4 Summary\nAll green.\n",
            OutboxStageRequest {
                channel_id: "C0123456789".into(),
                thread_ts: Some("1733000100.000100".into()),
                title: "Q4 Summary".into(),
                initial_comment: Some("Here is the report.".into()),
                snippet_type: Some("markdown".into()),
                mode: OutboxDeliveryMode::CanvasOrMd,
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(item1.schema, OUTBOX_SCHEMA);
        assert_eq!(item1.filename, "quarterly report.md");
        assert!(item1.rel_path.starts_with("files/"));
        assert_eq!(item1.mode, OutboxDeliveryMode::CanvasOrMd);

        let verified = verify_outbox_file_path(&home, &item1.rel_path).unwrap();
        assert_eq!(
            std::fs::read(&verified).unwrap(),
            b"# Q4 Summary\nAll green.\n"
        );
        let file_mode = std::fs::symlink_metadata(&verified)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600, "staged outbox file must be 0600");

        // Staging from disk file also works.
        let src = dir.path().join("chart.png");
        std::fs::write(&src, b"\x89PNG\r\n\x1a\nfake").unwrap();
        let item2 = stage_outbox_file(
            &home,
            &src,
            None,
            OutboxStageRequest {
                channel_id: "D0123456789".into(),
                title: "Chart".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(item2.filename, "chart.png");
        assert_eq!(item2.mode, OutboxDeliveryMode::FileUpload);

        let pending = read_pending_outbox(&home);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].id, item1.id);
        assert_eq!(pending[1].id, item2.id);

        // Recording result settles item1 and redacts secrets in errors.
        record_outbox_result(
            &home,
            &OutboxResult {
                schema: OUTBOX_SCHEMA,
                id: item1.id.clone(),
                status: OutboxStatus::Sent,
                completed_at: rfc3339(now_ms()),
                slack_file_id: Some("F0123456789".into()),
                canvas_id: None,
                error: Some(concat!("debug xox", "b-1234567890-secretvalue").into()),
            },
        )
        .unwrap();

        let pending_after = read_pending_outbox(&home);
        assert_eq!(pending_after.len(), 1);
        assert_eq!(pending_after[0].id, item2.id);

        let results = read_outbox_results(&home);
        assert_eq!(results.len(), 1);
        let err = results[0].error.as_deref().unwrap();
        assert!(!err.contains("secretvalue"), "token leaked: {err}");
        assert!(err.contains("[REDACTED]"), "{err}");
    }

    #[test]
    fn outbox_rejects_symlink_and_path_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let files_dir = ensure_real_dir_chain(&home, &[OUTBOX_DIR, "files"]).unwrap();

        // Legitimate file inside outbox/files/ succeeds.
        let ok_file = files_dir.join("good.txt");
        std::fs::write(&ok_file, b"hello").unwrap();
        assert!(verify_outbox_file_path(&home, "files/good.txt").is_ok());
        assert!(verify_outbox_file_path(&home, "good.txt").is_ok());

        // Outside secret file targeted via traversal, absolute path, or symlink.
        let outside = dir.path().join("secret.txt");
        std::fs::write(&outside, b"TOP_SECRET").unwrap();

        for bad in [
            "",
            "/etc/passwd",
            outside.to_str().unwrap(),
            "../secret.txt",
            "files/../../secret.txt",
            "files/../../../secret.txt",
            "files\\good.txt",
            "files/./good.txt",
            "files/good.txt\0",
        ] {
            assert!(
                verify_outbox_file_path(&home, bad).is_err(),
                "must reject traversal/invalid path `{bad}`"
            );
        }

        // Direct symlink inside outbox/files/ pointing outside.
        let link_out = files_dir.join("escape.txt");
        std::os::unix::fs::symlink(&outside, &link_out).unwrap();
        assert!(
            verify_outbox_file_path(&home, "files/escape.txt").is_err(),
            "must reject direct symlink escaping outbox/files/"
        );

        // Even an internal symlink pointing to another file in outbox/files/ is rejected.
        let link_in = files_dir.join("alias.txt");
        std::os::unix::fs::symlink(&ok_file, &link_in).unwrap();
        assert!(
            verify_outbox_file_path(&home, "files/alias.txt").is_err(),
            "must reject internal symlink"
        );

        // Directory symlink inside outbox/files/ pointing outside.
        let outside_dir = dir.path().join("outside-dir");
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(outside_dir.join("leak.txt"), b"leak").unwrap();
        std::os::unix::fs::symlink(&outside_dir, files_dir.join("sub")).unwrap();
        assert!(
            verify_outbox_file_path(&home, "files/sub/leak.txt").is_err(),
            "must reject symlinked intermediate directory"
        );

        // Staging refuses bytes over OUTBOX_MAX_UPLOAD_BYTES (25 MiB).
        let huge = vec![0u8; OUTBOX_MAX_UPLOAD_BYTES + 1];
        assert!(stage_outbox_bytes(
            &home,
            "huge.bin",
            &huge,
            OutboxStageRequest {
                channel_id: "C0123456789".into(),
                ..Default::default()
            },
        )
        .is_err());
    }

    #[test]
    fn inbound_media_enforces_host_10mb_and_lru_caps() {
        // 1. SSRF host allowlist for private downloads (never send Bearer to non-Slack hosts!).
        assert!(is_allowed_slack_download_url(
            "https://files.slack.com/files-pri/T01234-F01234/download/a.png"
        ));
        assert!(is_allowed_slack_download_url(
            "https://files-origin.slack.com/files-pri/T01234-F01234/a.png"
        ));
        assert!(is_allowed_slack_download_url(
            "https://files.slack.com:443/files-pri/a.png"
        ));
        for bad in [
            "",
            "http://files.slack.com/files-pri/a.png",
            "https://evil.example.com/a.png",
            "https://files.slack.com@evil.example.com/a.png",
            "https://files.slack.com.evil.com/a.png",
            "https://evilslack.com/a.png",
            "https://files.slack.com:8443/a.png",
            "https://files.slack.com\\evil.com/a.png",
            "https://files.slack.com/a.png\r\nX-Hdr: 1",
            "http://169.254.169.254/latest/meta-data/",
            "file:///etc/passwd",
            "https://s3.us-east-1.amazonaws.com/bucket/a.png", // NOT allowed for Bearer download!
        ] {
            assert!(
                !is_allowed_slack_download_url(bad),
                "download SSRF guard MUST reject `{bad}`"
            );
        }

        // Upload allowlist additionally permits Slack presigned targets (*.slack-edge.com, *.amazonaws.com).
        assert!(is_allowed_upload_url(
            "https://files.slack.com/upload/v1/abc"
        ));
        assert!(is_allowed_upload_url(
            "https://uploads.slack-edge.com/v1/abc"
        ));
        assert!(is_allowed_upload_url(
            "https://slack-uploads.s3.us-east-1.amazonaws.com/obj?sig=1"
        ));
        assert!(!is_allowed_upload_url("https://evil.example.com/upload"));
        assert!(!is_allowed_upload_url(
            "https://files.slack.com@evil.example.com/upload"
        ));

        // 2. 10 MiB per-file cap enforced.
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let over_10mb = vec![b'x'; INBOUND_MAX_FILE_BYTES + 1];
        assert!(
            save_inbound_attachment(
                &home,
                "F0001",
                "giant.bin",
                &over_10mb,
                INBOUND_CACHE_MAX_BYTES,
            )
            .is_err(),
            "must reject attachment larger than 10 MiB"
        );

        // 3. Deterministic LRU eviction under tight cache cap (keeps newest files, never follows symlinks).
        let cap = 100u64;
        let p1 = save_inbound_attachment(&home, "F001", "../one.txt", &[b'1'; 40], cap).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let p2 = save_inbound_attachment(&home, "F002", "two.txt", &[b'2'; 40], cap).unwrap();
        assert!(p1.is_file() && p2.is_file());
        assert_eq!(p1.file_name().unwrap().to_string_lossy(), "F001-one.txt");

        // Plant a symlink to an external victim inside media-inbox; LRU pruning must ignore it!
        let victim = dir.path().join("victim.txt");
        std::fs::write(&victim, b"untouched").unwrap();
        std::os::unix::fs::symlink(&victim, media_inbox_dir(&home).join("AAA-symlink.txt"))
            .unwrap();

        std::thread::sleep(std::time::Duration::from_millis(20));
        let p3 = save_inbound_attachment(&home, "F003", "three.txt", &[b'3'; 40], cap).unwrap();

        // Total would be 120 > 100 -> oldest file p1 (F001) evicted; p2 and p3 remain (80 <= 100).
        assert!(!p1.exists(), "oldest file must be evicted by LRU");
        assert!(p2.is_file(), "second file must remain");
        assert!(p3.is_file(), "newest file must remain");
        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"untouched",
            "LRU pruning must never touch symlink target"
        );

        // Saving a file whose name sorts first on mtime tie must NEVER immediately evict itself,
        // and explicit `keep: Some(&path)` protects the target even if `len > max_bytes`.
        let p4 = save_inbound_attachment(&home, "F000", "aaa.txt", &[b'4'; 80], cap).unwrap();
        assert!(
            p4.is_file(),
            "freshly saved attachment must never be evicted by immediate LRU prune"
        );
        let evicted = prune_media_inbox_lru(&media_inbox_dir(&home), 10, Some(&p4)).unwrap();
        assert!(p4.is_file(), "kept file must survive LRU prune");
        assert!(evicted <= 2);
    }

    #[test]
    fn slack_canvas_detection_markdown_cleaning_and_readable_filename() {
        // 1. Detection covers filetype=quip, mimetype=application/vnd.slack-docs, and raw HTML.
        assert!(is_slack_canvas_doc(Some("quip"), None, b""));
        assert!(is_slack_canvas_doc(Some("QUIP"), None, b""));
        assert!(is_slack_canvas_doc(
            None,
            Some("application/vnd.slack-docs; charset=utf-8"),
            b""
        ));
        assert!(is_slack_canvas_doc(
            None,
            Some("text/html"),
            b"<div class=\"quip-canvas-content\"><h1>Notes</h1></div>"
        ));
        assert!(!is_slack_canvas_doc(
            Some("pdf"),
            Some("application/pdf"),
            b"%PDF-1.7"
        ));

        // 2. Anonymized Quip Canvas / Huddle AI Notes HTML fixture -> clean Markdown + resolved users.
        let html = r#"
<div class="quip-canvas-content">
  <style>.hidden { display: none; }</style>
  <h1>Weekly Sync &amp; Huddle Notes: <control><a href="https://workspace.slack.com/team/U0123456789">@U0123456789</a></control></h1>
  <p>Attendees: <control><a>@U0123456789</a></control> and <control><a>@U0987654321</a></control>. <img src="https://files.slack.com/icon.png" alt="noise"/></p>
  <h2>Action Items</h2>
  <ul>
    <li><b>@U0123456789</b>: finalize <code>config.toml</code> &mdash; due Friday</li>
    <li>Review <a href="https://docs.example.com/rfc-42">RFC 42</a> with <i>platform team</i></li>
  </ul>
  <ol>
    <li>Run checks</li>
    <li>Deploy canary</li>
  </ol>
  <pre><code>cargo test -p moss-core</code></pre>
</div>
"#;
        let resolve = |uid: &str| match uid {
            "U0123456789" => Some("Alice".to_string()),
            "U0987654321" => Some("@Bob".to_string()),
            _ => None,
        };
        let (title, md) = clean_slack_canvas_to_markdown(html, resolve);
        assert_eq!(title.as_deref(), Some("Weekly Sync & Huddle Notes: @Alice"));
        assert!(md.contains("# Weekly Sync & Huddle Notes: @Alice"), "{md}");
        assert!(md.contains("Attendees: @Alice and @Bob."), "{md}");
        assert!(md.contains("## Action Items"), "{md}");
        assert!(
            md.contains("- **@Alice**: finalize `config.toml` — due Friday"),
            "{md}"
        );
        assert!(
            md.contains("- Review [RFC 42](https://docs.example.com/rfc-42) with *platform team*"),
            "{md}"
        );
        assert!(md.contains("1. Run checks\n2. Deploy canary"), "{md}");
        assert!(md.contains("```\ncargo test -p moss-core\n```"), "{md}");
        assert!(!md.contains("quip-canvas-content"), "{md}");
        assert!(!md.contains("<control>"), "{md}");
        assert!(!md.contains("display: none"), "{md}");
        assert!(!md.contains("U0123456789"), "{md}");

        // 3. Readable canvas filename never produces `attachment.bin`.
        let fn1 = readable_canvas_filename("F0CANVAS1", title.as_deref(), Some("attachment.bin"));
        assert_eq!(fn1, "F0CANVAS1-Weekly Sync & Huddle Notes- @Alice.md");
        assert!(!fn1.contains("attachment.bin"));

        let fn2 = readable_canvas_filename("F0CANVAS2", None, Some("attachment.bin"));
        assert_eq!(fn2, "F0CANVAS2-canvas.md");

        let fn3 = readable_canvas_filename("F0CANVAS3", Some("周会纪要 / 架构评审.md"), None);
        assert_eq!(fn3, "F0CANVAS3-周会纪要 - 架构评审.md");

        let long_cjk = "深度复盘纪要".repeat(30);
        let fn4 = readable_canvas_filename("F0CANVAS4", Some(&long_cjk), None);
        assert!(fn4.starts_with("F0CANVAS4-"));
        assert!(fn4.ends_with(".md"));
        assert!(fn4.len() <= MAX_SANITIZED_FILENAME_BYTES);
    }
}
