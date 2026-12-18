//! Native Slack Block Kit `markdown` / `table` formatter, fence-safe chunker,
//! and legacy `mrkdwn` fallback converter (T1.3).
//!
//! Enforces Slack's 2025/2026 Block Kit limits:
//! - Cumulative `type: "markdown"` characters per message <= [`SLACK_MARKDOWN_BLOCK_CHAR_LIMIT`] (12,000).
//! - At most ONE `type: "table"` block per message, with 2..=100 rows, 1..=20 columns,
//!   and <= 10,000 total cell characters (with non-empty `raw_text` cells).
//! - At most [`SLACK_MAX_BLOCKS_PER_MSG`] (50) blocks per message.
//! - Every emitted block text and `fallback_text` passes through [`sanitize_outbound`].

use serde_json::{json, Value};

use crate::slack::policy::sanitize_outbound;

/// Slack's cumulative character limit across all `type: "markdown"` blocks in one message.
pub const SLACK_MARKDOWN_BLOCK_CHAR_LIMIT: usize = 12_000;

/// Maximum rows (including header) in a native Slack Block Kit `table` block.
pub const SLACK_TABLE_MAX_ROWS: usize = 100;

/// Maximum columns in a native Slack Block Kit `table` block.
pub const SLACK_TABLE_MAX_COLS: usize = 20;

/// Maximum cumulative cell characters in a native Slack Block Kit `table` block.
pub const SLACK_TABLE_MAX_CHARS: usize = 10_000;

/// Slack's hard block count cap per `chat.postMessage` payload.
pub const SLACK_MAX_BLOCKS_PER_MSG: usize = 50;

/// Maximum length for notification `fallback_text` paired with `blocks`.
const FALLBACK_TEXT_MAX_CHARS: usize = 12_000;

/// Channel member identity target used by [`resolve_member_mentions`] to rewrite
/// plain `@username` or `@DisplayName` references into native Slack `<@UID>` mentions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackMentionTarget {
    pub uid: String,
    pub username: Option<String>,
    pub display_name: Option<String>,
}

/// Rewrite plain `@username` / `@DisplayName` references in outbound Slack text
/// into native Slack `<@UID>` mentions.
///
/// Guarantees:
/// - Never modifies fenced code blocks (`` ``` `` / `~~~`), inline code spans (`` `...` ``),
///   existing Slack angle-bracket tokens (`<@...>`, `<http...>`, `<#...>`, `<!...>`),
///   or bare `http://` / `https://` URLs.
/// - Case-insensitive matching with word/punctuation boundary checks (never mangles emails
///   like `user@alice.com` or partial identifiers like `@alice_smith`).
/// - Prefers longer names first to avoid prefix collisions (e.g. `@Alice Chen` before `@Alice`,
///   `@张三丰` before `@张三`).
/// - Skips ambiguous duplicate names shared by distinct user IDs so the wrong person is never pinged.
/// - NEVER resolves `@channel`, `@here`, or `@everyone` (they remain neutralized by `sanitize_outbound`).
pub fn resolve_member_mentions(text: &str, members: &[SlackMentionTarget]) -> String {
    if text.is_empty() || members.is_empty() {
        return text.to_string();
    }

    let mut name_to_uid: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    for m in members {
        let uid = m.uid.trim();
        if uid.is_empty()
            || !uid
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            continue;
        }
        for raw_name in [m.username.as_deref(), m.display_name.as_deref()]
            .into_iter()
            .flatten()
        {
            let trimmed = raw_name.trim().trim_start_matches('@').trim();
            if trimmed.is_empty() || trimmed.contains(['\n', '\r']) {
                continue;
            }
            let lower = trimmed.to_lowercase();
            if matches!(lower.as_str(), "channel" | "here" | "everyone") {
                continue;
            }
            match name_to_uid.get_mut(&lower) {
                Some(slot) => {
                    if slot.as_deref() != Some(uid) {
                        // Ambiguous duplicate across distinct UIDs: never guess.
                        *slot = None;
                    }
                }
                None => {
                    name_to_uid.insert(lower, Some(uid.to_string()));
                }
            }
        }
    }

    let mut candidates: Vec<(Vec<char>, String)> = name_to_uid
        .into_iter()
        .filter_map(|(name, uid)| uid.map(|u| (name.chars().collect::<Vec<char>>(), u)))
        .collect();
    if candidates.is_empty() {
        return text.to_string();
    }
    candidates.sort_by(|a, b| {
        b.0.len()
            .cmp(&a.0.len())
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });

    let normalized = text.replace("\r\n", "\n");
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_fence: Option<(char, usize)> = None;

    for line in normalized.split('\n') {
        if let Some((ch, len)) = in_fence {
            out_lines.push(line.to_string());
            if is_fence_close(line, ch, len) {
                in_fence = None;
            }
            continue;
        }
        if let Some(fence) = detect_fence_open(line) {
            in_fence = Some(fence);
            out_lines.push(line.to_string());
            continue;
        }
        out_lines.push(resolve_mentions_in_line(line, &candidates));
    }

    out_lines.join("\n")
}

fn resolve_mentions_in_line(line: &str, candidates: &[(Vec<char>, String)]) -> String {
    let mut out = String::with_capacity(line.len());
    let mut prose = String::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let search_start = i + tick_len;
            if let Some(close_end) = find_closing_backticks(bytes, search_start, tick_len) {
                if !prose.is_empty() {
                    out.push_str(&replace_mentions_in_prose(&prose, candidates));
                    prose.clear();
                }
                out.push_str(&line[i..close_end]);
                i = close_end;
                continue;
            }
            for _ in 0..tick_len {
                prose.push('`');
            }
            i += tick_len;
            continue;
        }

        if bytes[i] == b'<' {
            let rest = &line[i..];
            let is_slack_token = rest.starts_with("<@")
                || rest.starts_with("<!")
                || rest.starts_with("<#")
                || rest.starts_with("<http://")
                || rest.starts_with("<https://")
                || rest.starts_with("<mailto:")
                || rest.starts_with("<slack://");
            if is_slack_token {
                if let Some(rel_end) = rest.find('>') {
                    if !prose.is_empty() {
                        out.push_str(&replace_mentions_in_prose(&prose, candidates));
                        prose.clear();
                    }
                    let token_end = i + rel_end + 1;
                    out.push_str(&line[i..token_end]);
                    i = token_end;
                    continue;
                }
            }
        }

        if bytes[i] == b'h'
            && (line[i..].starts_with("https://") || line[i..].starts_with("http://"))
        {
            if !prose.is_empty() {
                out.push_str(&replace_mentions_in_prose(&prose, candidates));
                prose.clear();
            }
            let rest = &line[i..];
            let url_len = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\''))
                .unwrap_or(rest.len());
            out.push_str(&rest[..url_len]);
            i += url_len;
            continue;
        }

        let ch = line[i..].chars().next().unwrap();
        prose.push(ch);
        i += ch.len_utf8();
    }

    if !prose.is_empty() {
        out.push_str(&replace_mentions_in_prose(&prose, candidates));
    }
    out
}

fn is_ascii_ident_before_at(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-' | '+' | '@')
}

fn match_prefix_ci(haystack: &str, needle_lower: &[char]) -> Option<usize> {
    let mut h_iter = haystack.char_indices();
    let mut n_idx = 0usize;
    let mut end_byte = 0usize;
    while n_idx < needle_lower.len() {
        let (byte_pos, h_ch) = h_iter.next()?;
        for lc in h_ch.to_lowercase() {
            if n_idx >= needle_lower.len() || needle_lower[n_idx] != lc {
                return None;
            }
            n_idx += 1;
        }
        end_byte = byte_pos + h_ch.len_utf8();
    }
    Some(end_byte)
}

fn is_valid_mention_end_boundary(matched: &str, tail: &str) -> bool {
    let Some(next_ch) = tail.chars().next() else {
        return true;
    };
    let last_ch = matched.chars().next_back();
    let ends_ascii_ident = last_ch.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ends_ascii_ident {
        return true;
    }
    if next_ch.is_ascii_alphanumeric() || matches!(next_ch, '_' | '-') {
        return false;
    }
    if next_ch == '.' {
        let after_dot = &tail[next_ch.len_utf8()..];
        if after_dot
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            return false;
        }
    }
    true
}

fn replace_mentions_in_prose(segment: &str, candidates: &[(Vec<char>, String)]) -> String {
    let mut out = String::with_capacity(segment.len());
    let bytes = segment.as_bytes();
    let mut pos = 0usize;

    while pos < bytes.len() {
        if bytes[pos] == b'@' {
            let left_ok = pos == 0
                || segment[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(|prev| !is_ascii_ident_before_at(prev));
            if left_ok {
                let after = &segment[pos + 1..];
                let mut matched_target: Option<(usize, &str)> = None;
                for (needle, uid) in candidates {
                    if let Some(mlen) = match_prefix_ci(after, needle) {
                        let matched = &after[..mlen];
                        let tail = &after[mlen..];
                        if is_valid_mention_end_boundary(matched, tail) {
                            matched_target = Some((mlen, uid.as_str()));
                            break;
                        }
                    }
                }
                if let Some((mlen, uid)) = matched_target {
                    out.push_str("<@");
                    out.push_str(uid);
                    out.push('>');
                    pos += 1 + mlen;
                    continue;
                }
            }
            out.push('@');
            pos += 1;
        } else {
            let ch = segment[pos..].chars().next().unwrap();
            out.push(ch);
            pos += ch.len_utf8();
        }
    }
    out
}

/// Normalize `**...**` bold delimiter boundaries for CJK text and Unicode/fullwidth
/// punctuation so CommonMark / Slack native `markdown` blocks never render raw `**`
/// due to flanking failures (e.g. `**白屏问题（已修）**：` or `这是**「重点」**内容`).
///
/// Guarantees:
/// - Never modifies fenced code blocks (`` ``` `` / `~~~`), inline code spans (`` `...` ``),
///   Slack angle-bracket tokens (`<@...>`, `<http...>`, `<#...>`, `<!...>`), or bare URLs.
/// - Idempotent: already-spaced spans remain unchanged.
pub fn normalize_cjk_bold(text: &str) -> String {
    if !text.contains("**") {
        return text.to_string();
    }
    let normalized = text.replace("\r\n", "\n");
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_fence: Option<(char, usize)> = None;

    for line in normalized.split('\n') {
        if let Some((ch, len)) = in_fence {
            out_lines.push(line.to_string());
            if is_fence_close(line, ch, len) {
                in_fence = None;
            }
            continue;
        }
        if let Some(fence) = detect_fence_open(line) {
            in_fence = Some(fence);
            out_lines.push(line.to_string());
            continue;
        }
        out_lines.push(normalize_cjk_bold_in_line(line));
    }

    out_lines.join("\n")
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
            | 0x20000..=0x2A6DF
    )
}

fn is_fullwidth_cjk_punct(ch: char) -> bool {
    matches!(
        ch,
        '：' | '，'
            | '。'
            | '、'
            | '；'
            | '！'
            | '？'
            | '（'
            | '）'
            | '「'
            | '」'
            | '『'
            | '』'
            | '《'
            | '》'
            | '【'
            | '】'
            | '〈'
            | '〉'
            | '“'
            | '”'
            | '‘'
            | '’'
            | '—'
            | '…'
            | '～'
            | '·'
    ) || matches!(
        ch as u32,
        0x3000..=0x303F | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65
    )
}

fn is_cjk_or_fullwidth_punct(ch: char) -> bool {
    is_cjk_char(ch) || is_fullwidth_cjk_punct(ch)
}

fn is_unicode_punct(ch: char) -> bool {
    ch.is_ascii_punctuation() || is_fullwidth_cjk_punct(ch)
}

fn normalize_cjk_bold_in_line(line: &str) -> String {
    if !line.contains("**") {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + 8);
    let mut prose = String::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let search_start = i + tick_len;
            if let Some(close_end) = find_closing_backticks(bytes, search_start, tick_len) {
                if !prose.is_empty() {
                    out.push_str(&normalize_cjk_bold_in_prose(&prose));
                    prose.clear();
                }
                out.push_str(&line[i..close_end]);
                i = close_end;
                continue;
            }
            for _ in 0..tick_len {
                prose.push('`');
            }
            i += tick_len;
            continue;
        }

        if bytes[i] == b'<' {
            let rest = &line[i..];
            let is_slack_token = rest.starts_with("<@")
                || rest.starts_with("<!")
                || rest.starts_with("<#")
                || rest.starts_with("<http://")
                || rest.starts_with("<https://")
                || rest.starts_with("<mailto:")
                || rest.starts_with("<slack://");
            if is_slack_token {
                if let Some(rel_end) = rest.find('>') {
                    if !prose.is_empty() {
                        out.push_str(&normalize_cjk_bold_in_prose(&prose));
                        prose.clear();
                    }
                    let token_end = i + rel_end + 1;
                    out.push_str(&line[i..token_end]);
                    i = token_end;
                    continue;
                }
            }
        }

        if bytes[i] == b'h'
            && (line[i..].starts_with("https://") || line[i..].starts_with("http://"))
        {
            if !prose.is_empty() {
                out.push_str(&normalize_cjk_bold_in_prose(&prose));
                prose.clear();
            }
            let rest = &line[i..];
            let url_len = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\''))
                .unwrap_or(rest.len());
            out.push_str(&rest[..url_len]);
            i += url_len;
            continue;
        }

        let ch = line[i..].chars().next().unwrap();
        prose.push(ch);
        i += ch.len_utf8();
    }

    if !prose.is_empty() {
        out.push_str(&normalize_cjk_bold_in_prose(&prose));
    }
    out
}

fn normalize_cjk_bold_in_prose(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len() + 8);
    let mut rest = segment;

    while let Some(start) = rest.find("**") {
        let after_start = &rest[start + 2..];
        // Skip runs of 3+ asterisks (`***`) verbatim so italic+bold or horizontal rules are untouched.
        if after_start.starts_with('*') {
            let run = rest[start..].bytes().take_while(|&b| b == b'*').count();
            out.push_str(&rest[..start + run]);
            rest = &rest[start + run..];
            continue;
        }
        if let Some(end) = after_start.find("**") {
            let inner = &after_start[..end];
            let valid_inner = !inner.is_empty()
                && !inner.starts_with(char::is_whitespace)
                && !inner.ends_with(char::is_whitespace)
                && !inner.starts_with('*')
                && !inner.ends_with('*');
            if valid_inner {
                out.push_str(&rest[..start]);
                let prev_ch = out.chars().next_back();
                let first_ch = inner.chars().next();
                let last_ch = inner.chars().next_back();
                let tail = &after_start[end + 2..];
                let next_ch = tail.chars().next();

                let need_leading_space = prev_ch.is_some_and(|p| {
                    !p.is_whitespace() && (is_cjk_or_fullwidth_punct(p) || p.is_alphanumeric())
                }) && first_ch.is_some_and(is_unicode_punct);
                if need_leading_space {
                    out.push(' ');
                }
                out.push_str("**");
                out.push_str(inner);
                out.push_str("**");

                let need_trailing_space = last_ch.is_some_and(is_unicode_punct)
                    && next_ch.is_some_and(|n| {
                        !n.is_whitespace() && (is_cjk_or_fullwidth_punct(n) || n.is_alphanumeric())
                    });
                if need_trailing_space {
                    out.push(' ');
                }

                rest = tail;
                continue;
            }
        }
        out.push_str(&rest[..start + 2]);
        rest = after_start;
    }

    out.push_str(rest);
    out
}

/// One ready-to-post Slack message produced by [`render_reply_messages`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedSlackMessage {
    pub fallback_text: String,
    pub blocks: Vec<Value>,
}

/// Render Markdown into one or more Slack Block Kit messages.
///
/// Guarantees for every emitted [`RenderedSlackMessage`]:
/// - Every emitted block text and `fallback_text` is sanitized with [`sanitize_outbound`].
/// - At most ONE `type: "table"` block per message (valid 2..=100 rows, 1..=20 cols,
///   <= 10,000 cell chars, uniform columns, non-empty `raw_text` cells).
/// - Extra or oversized tables remain as Markdown inside `type: "markdown"` blocks.
/// - Cumulative `type: "markdown"` text characters <= `min(max_markdown_chars, 12_000)`.
/// - `blocks.len() <= 50`.
pub fn render_reply_messages(
    raw_markdown: &str,
    max_markdown_chars: usize,
) -> Vec<RenderedSlackMessage> {
    let md_limit = if max_markdown_chars == 0 {
        SLACK_MARKDOWN_BLOCK_CHAR_LIMIT
    } else {
        max_markdown_chars.min(SLACK_MARKDOWN_BLOCK_CHAR_LIMIT)
    };

    let sanitized = normalize_cjk_bold(&sanitize_outbound(raw_markdown).replace("\r\n", "\n"));
    if sanitized.trim().is_empty() {
        return Vec::new();
    }

    let segments = segment_markdown(&sanitized);
    let mut builder = MessageBuilder::new(md_limit);

    for seg in segments {
        match seg {
            Segment::Table {
                raw_markdown: table_md,
                rows,
                total_chars,
            } => {
                let col_count = rows.first().map_or(0, Vec::len);
                let eligible = (2..=SLACK_TABLE_MAX_ROWS).contains(&rows.len())
                    && (1..=SLACK_TABLE_MAX_COLS).contains(&col_count)
                    && total_chars <= SLACK_TABLE_MAX_CHARS;

                if eligible && !builder.has_table {
                    builder.push_table(&rows, table_md);
                } else {
                    builder.push_markdown(&table_md);
                }
            }
            Segment::Markdown(md) => {
                builder.push_markdown(&md);
            }
        }
    }

    builder.finish()
}

struct MessageBuilder {
    md_limit: usize,
    messages: Vec<RenderedSlackMessage>,
    blocks: Vec<Value>,
    md_chars: usize,
    has_table: bool,
    fallback_parts: Vec<String>,
}

impl MessageBuilder {
    fn new(md_limit: usize) -> Self {
        Self {
            md_limit,
            messages: Vec::new(),
            blocks: Vec::new(),
            md_chars: 0,
            has_table: false,
            fallback_parts: Vec::new(),
        }
    }

    fn flush(&mut self) {
        if self.blocks.is_empty() {
            return;
        }
        let combined_raw = self.fallback_parts.join("\n\n");
        let legacy = to_legacy_mrkdwn(&combined_raw);
        let fallback_text = clip_chars(&legacy, FALLBACK_TEXT_MAX_CHARS);
        self.messages.push(RenderedSlackMessage {
            fallback_text,
            blocks: std::mem::take(&mut self.blocks),
        });
        self.md_chars = 0;
        self.has_table = false;
        self.fallback_parts.clear();
    }

    fn push_table(&mut self, rows: &[Vec<String>], raw_markdown: String) {
        if self.blocks.len() >= SLACK_MAX_BLOCKS_PER_MSG {
            self.flush();
        }
        let table_rows: Vec<Value> = rows
            .iter()
            .map(|row| {
                Value::Array(
                    row.iter()
                        .map(|cell| {
                            let safe = sanitize_outbound(cell);
                            let text = if safe.trim().is_empty() {
                                " ".to_string()
                            } else {
                                safe
                            };
                            json!({
                                "type": "raw_text",
                                "text": text
                            })
                        })
                        .collect(),
                )
            })
            .collect();
        self.blocks.push(json!({
            "type": "table",
            "rows": table_rows
        }));
        self.has_table = true;
        self.fallback_parts.push(raw_markdown);
    }

    fn push_markdown(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let len = trimmed.chars().count();

        // Try merging into the immediately preceding markdown block in the same message.
        if let Some(last) = self.blocks.last_mut() {
            if last.get("type").and_then(Value::as_str) == Some("markdown")
                && self.md_chars + 2 + len <= self.md_limit
            {
                if let Some(prev) = last.get("text").and_then(Value::as_str) {
                    let merged = format!("{prev}\n\n{trimmed}");
                    *last = json!({
                        "type": "markdown",
                        "text": merged
                    });
                    self.md_chars += 2 + len;
                    self.fallback_parts.push(trimmed.to_string());
                    return;
                }
            }
        }

        // Try pushing as a new markdown block in the current message.
        if self.md_chars + len <= self.md_limit && self.blocks.len() < SLACK_MAX_BLOCKS_PER_MSG {
            self.blocks.push(json!({
                "type": "markdown",
                "text": trimmed
            }));
            self.md_chars += len;
            self.fallback_parts.push(trimmed.to_string());
            return;
        }

        // Current message doesn't have room; flush it before placing this markdown.
        if !self.blocks.is_empty() {
            self.flush();
        }

        if len <= self.md_limit {
            self.blocks.push(json!({
                "type": "markdown",
                "text": trimmed
            }));
            self.md_chars = len;
            self.fallback_parts.push(trimmed.to_string());
            return;
        }

        // Split oversized markdown cleanly using the fence-safe chunker.
        let chunks = split_markdown_chunks(trimmed, self.md_limit);
        let total = chunks.len();
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let chunk_len = chunk.chars().count();
            self.blocks.push(json!({
                "type": "markdown",
                "text": chunk
            }));
            self.md_chars = chunk_len;
            self.fallback_parts.push(chunk);
            if idx + 1 < total {
                self.flush();
            }
        }
    }

    fn finish(mut self) -> Vec<RenderedSlackMessage> {
        self.flush();
        self.messages
    }
}

enum Segment {
    Markdown(String),
    Table {
        raw_markdown: String,
        rows: Vec<Vec<String>>,
        total_chars: usize,
    },
}

/// Maximum info-string characters after opening backticks/tildes for a line to be
/// treated as a fenced code block opener (bounds reopened fence header overhead).
const MAX_FENCE_INFO_CHARS: usize = 64;

/// Maximum fence marker run length (backticks or tildes) recognized as a fence delimiter.
const MAX_FENCE_MARKER_LEN: usize = 16;

/// Maximum leading whitespace characters before a recognized fenced code block opener.
const MAX_FENCE_INDENT_CHARS: usize = 8;

/// Detect whether `line` opens a fenced code block (3..=16 backticks or tildes)
/// with a bounded info string (`<= 64` chars) and bounded leading indentation.
/// Backtick info strings containing another backtick are treated as inline code, not fences.
fn detect_fence_open(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let indent_chars = line[..line.len() - trimmed.len()].chars().count();
    if indent_chars > MAX_FENCE_INDENT_CHARS {
        return None;
    }
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|&b| b == first as u8).count();
    if !(3..=MAX_FENCE_MARKER_LEN).contains(&len) {
        return None;
    }
    let info = trimmed[len..].trim_end();
    if info.chars().count() > MAX_FENCE_INFO_CHARS {
        return None;
    }
    if first == '`' && info.contains('`') {
        return None;
    }
    Some((first, len))
}

/// Check whether `line` closes a fenced code block opened with `(ch, min_len)`.
fn is_fence_close(line: &str, ch: char, min_len: usize) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= min_len && trimmed.bytes().all(|b| b == ch as u8)
}

/// Parse a GFM Markdown pipe-table row, honoring escaped `\|` inside cells.
fn parse_pipe_row(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if trimmed.is_empty() || !trimmed.contains('|') {
        return None;
    }

    let mut cells: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut escaped = false;
    let mut unescaped_pipes = 0usize;
    let mut starts_with_pipe = false;
    let mut ends_with_unescaped_pipe = false;

    for (idx, ch) in trimmed.char_indices() {
        if escaped {
            if ch == '|' {
                current.push('|');
            } else {
                current.push('\\');
                current.push(ch);
            }
            escaped = false;
            ends_with_unescaped_pipe = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            ends_with_unescaped_pipe = false;
            continue;
        }
        if ch == '|' {
            if idx == 0 {
                starts_with_pipe = true;
            }
            unescaped_pipes += 1;
            cells.push(std::mem::take(&mut current));
            ends_with_unescaped_pipe = true;
        } else {
            current.push(ch);
            ends_with_unescaped_pipe = false;
        }
    }
    if escaped {
        current.push('\\');
    }
    cells.push(current);

    if unescaped_pipes == 0 {
        return None;
    }
    if starts_with_pipe && !cells.is_empty() {
        cells.remove(0);
    }
    if ends_with_unescaped_pipe && !cells.is_empty() {
        cells.pop();
    }
    if cells.is_empty() {
        return None;
    }
    Some(cells.into_iter().map(|c| c.trim().to_string()).collect())
}

/// Return `true` if `line` is a valid GFM table separator row matching `expected_cols`.
fn is_delimiter_row(line: &str, expected_cols: usize) -> bool {
    let Some(cells) = parse_pipe_row(line) else {
        return false;
    };
    if cells.len() != expected_cols {
        return false;
    }
    cells.iter().all(|cell| {
        let core = cell
            .strip_prefix(':')
            .unwrap_or(cell)
            .strip_suffix(':')
            .unwrap_or(cell.strip_prefix(':').unwrap_or(cell));
        !core.is_empty() && core.bytes().all(|b| b == b'-')
    })
}

/// Segment Markdown into prose/code chunks and GFM pipe tables (only outside code fences).
fn segment_markdown(text: &str) -> Vec<Segment> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut segments: Vec<Segment> = Vec::new();
    let mut md_buf: Vec<&str> = Vec::new();
    let mut in_fence: Option<(char, usize)> = None;

    let flush_md = |buf: &mut Vec<&str>, out: &mut Vec<Segment>| {
        let joined = buf.join("\n");
        let trimmed = joined.trim();
        if !trimmed.is_empty() {
            out.push(Segment::Markdown(trimmed.to_string()));
        }
        buf.clear();
    };

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];

        if let Some((ch, len)) = in_fence {
            md_buf.push(line);
            if is_fence_close(line, ch, len) {
                in_fence = None;
            }
            i += 1;
            continue;
        }

        if let Some(fence) = detect_fence_open(line) {
            in_fence = Some(fence);
            md_buf.push(line);
            i += 1;
            continue;
        }

        // Attempt to parse a GFM pipe table starting at line `i`.
        if i + 2 < lines.len() {
            if let Some(header) = parse_pipe_row(line) {
                if is_delimiter_row(lines[i + 1], header.len()) {
                    let mut body_rows: Vec<Vec<String>> = Vec::new();
                    let mut j = i + 2;
                    while j < lines.len() {
                        let candidate = lines[j];
                        let trimmed = candidate.trim();
                        if trimmed.is_empty()
                            || trimmed.starts_with('#')
                            || detect_fence_open(candidate).is_some()
                        {
                            break;
                        }
                        let Some(row) = parse_pipe_row(candidate) else {
                            break;
                        };
                        body_rows.push(row);
                        j += 1;
                    }

                    if !body_rows.is_empty() {
                        flush_md(&mut md_buf, &mut segments);
                        let raw_markdown = lines[i..j].join("\n");
                        let mut rows = Vec::with_capacity(1 + body_rows.len());
                        rows.push(header);
                        rows.extend(body_rows);
                        let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                        for row in &mut rows {
                            if row.len() < max_cols {
                                row.resize(max_cols, String::new());
                            }
                        }
                        let total_chars: usize = rows
                            .iter()
                            .flatten()
                            .map(|cell| {
                                let trimmed = cell.trim();
                                if trimmed.is_empty() {
                                    1
                                } else {
                                    trimmed.chars().count()
                                }
                            })
                            .sum();
                        segments.push(Segment::Table {
                            raw_markdown,
                            rows,
                            total_chars,
                        });
                        i = j;
                        continue;
                    }
                }
            }
        }

        md_buf.push(line);
        i += 1;
    }

    flush_md(&mut md_buf, &mut segments);
    segments
}

enum MdElement {
    Paragraph(String),
    Fence {
        opener: String,
        body_lines: Vec<String>,
        closer: String,
    },
}

fn parse_md_elements(text: &str) -> Vec<MdElement> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut elements = Vec::new();
    let mut para: Vec<&str> = Vec::new();

    let flush_para = |p: &mut Vec<&str>, out: &mut Vec<MdElement>| {
        if !p.is_empty() {
            out.push(MdElement::Paragraph(p.join("\n")));
            p.clear();
        }
    };

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some((ch, len)) = detect_fence_open(line) {
            flush_para(&mut para, &mut elements);
            let opener = line.trim_end().to_string();
            let mut body_lines = Vec::new();
            let mut closer = ch.to_string().repeat(len);
            i += 1;
            while i < lines.len() {
                if is_fence_close(lines[i], ch, len) {
                    let close_trimmed = lines[i].trim();
                    if close_trimmed.len() <= MAX_FENCE_MARKER_LEN {
                        closer = close_trimmed.to_string();
                    }
                    i += 1;
                    break;
                }
                body_lines.push(lines[i].to_string());
                i += 1;
            }
            elements.push(MdElement::Fence {
                opener,
                body_lines,
                closer,
            });
            continue;
        }

        if line.trim().is_empty() {
            flush_para(&mut para, &mut elements);
        } else {
            para.push(line);
        }
        i += 1;
    }
    flush_para(&mut para, &mut elements);
    elements
}

/// Split `line` into pieces each having at most `max_chars` Unicode scalar values.
/// When `prefer_word_break` is true, tries to split on whitespace in the second half.
fn split_long_line(line: &str, max_chars: usize, prefer_word_break: bool) -> Vec<String> {
    let limit = max_chars.max(1);
    if line.chars().count() <= limit {
        return vec![line.to_string()];
    }
    let mut pieces = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let total = rest.chars().count();
        if total <= limit {
            pieces.push(rest.to_string());
            break;
        }
        let mut split_byte = rest
            .char_indices()
            .nth(limit)
            .map_or(rest.len(), |(idx, _)| idx);

        if prefer_word_break {
            let half = limit / 2;
            let mut last_ws: Option<usize> = None;
            for (count, (byte_idx, ch)) in rest.char_indices().enumerate() {
                if count >= limit {
                    break;
                }
                if count >= half && ch.is_whitespace() {
                    last_ws = Some(byte_idx);
                }
            }
            if let Some(ws_idx) = last_ws {
                let head = rest[..ws_idx].trim_end();
                if !head.is_empty() {
                    pieces.push(head.to_string());
                    rest = rest[ws_idx..].trim_start();
                    continue;
                }
            }
        }

        if split_byte == 0 {
            split_byte = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        pieces.push(rest[..split_byte].to_string());
        rest = &rest[split_byte..];
    }
    pieces
}

/// Split long Markdown into chunks of at most `max_chars` characters on paragraph
/// and line boundaries while preserving fenced code blocks across chunk splits.
///
/// Whenever a fenced code block (e.g. ```` ```rust ... ``` ````) must span multiple
/// chunks, each chunk closes the fence cleanly with matching backticks/tildes and the
/// next chunk reopens it with the original opening fence line (including language tag).
pub fn split_markdown_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n");
    if normalized.trim().is_empty() {
        return Vec::new();
    }
    let limit = max_chars.max(1);
    if normalized.chars().count() <= limit {
        return vec![normalized];
    }

    let elements = parse_md_elements(&normalized);
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();

    let append_unit = |chunks: &mut Vec<String>, current: &mut String, unit: String| {
        if unit.is_empty() {
            return;
        }
        if current.is_empty() {
            *current = unit;
        } else if current.chars().count() + 2 + unit.chars().count() <= limit {
            current.push_str("\n\n");
            current.push_str(&unit);
        } else {
            chunks.push(std::mem::take(current));
            *current = unit;
        }
    };

    for elem in elements {
        match elem {
            MdElement::Paragraph(para) => {
                if para.chars().count() <= limit {
                    append_unit(&mut chunks, &mut current, para);
                    continue;
                }
                if !current.is_empty() {
                    chunks.push(std::mem::take(&mut current));
                }
                let mut acc = String::new();
                for line in para.split('\n') {
                    for piece in split_long_line(line, limit, true) {
                        if acc.is_empty() {
                            acc = piece;
                        } else if acc.chars().count() + 1 + piece.chars().count() <= limit {
                            acc.push('\n');
                            acc.push_str(&piece);
                        } else {
                            chunks.push(std::mem::take(&mut acc));
                            acc = piece;
                        }
                    }
                }
                if !acc.is_empty() {
                    current = acc;
                }
            }
            MdElement::Fence {
                opener,
                body_lines,
                closer,
            } => {
                let rendered = if body_lines.is_empty() {
                    format!("{opener}\n{closer}")
                } else {
                    format!("{opener}\n{}\n{closer}", body_lines.join("\n"))
                };
                if rendered.chars().count() <= limit {
                    append_unit(&mut chunks, &mut current, rendered);
                    continue;
                }

                if !current.is_empty() {
                    chunks.push(std::mem::take(&mut current));
                }

                let overhead = opener.chars().count() + 1 + 1 + closer.chars().count();
                if overhead >= limit {
                    // Fence wrapper alone cannot fit inside `limit`; degrade to hard
                    // line splitting so the `<= limit` postcondition is never violated.
                    for line in rendered.split('\n') {
                        for piece in split_long_line(line, limit, false) {
                            if current.is_empty() {
                                current = piece;
                            } else if current.chars().count() + 1 + piece.chars().count() <= limit {
                                current.push('\n');
                                current.push_str(&piece);
                            } else {
                                chunks.push(std::mem::take(&mut current));
                                current = piece;
                            }
                        }
                    }
                    continue;
                }
                let body_budget = limit - overhead;
                let mut body_chunks: Vec<String> = Vec::new();
                let mut body_acc = String::new();
                let mut has_body_line = false;

                for line in body_lines {
                    let slices = if line.is_empty() {
                        vec![String::new()]
                    } else {
                        split_long_line(&line, body_budget, false)
                    };
                    for slice in slices {
                        if !has_body_line {
                            body_acc = slice;
                            has_body_line = true;
                        } else if body_acc.chars().count() + 1 + slice.chars().count()
                            <= body_budget
                        {
                            body_acc.push('\n');
                            body_acc.push_str(&slice);
                        } else {
                            body_chunks.push(std::mem::take(&mut body_acc));
                            body_acc = slice;
                        }
                    }
                }
                if has_body_line {
                    body_chunks.push(body_acc);
                }
                if body_chunks.is_empty() {
                    current = format!("{opener}\n{closer}");
                } else {
                    let count = body_chunks.len();
                    for (idx, body) in body_chunks.into_iter().enumerate() {
                        let wrapped = format!("{opener}\n{body}\n{closer}");
                        if idx + 1 < count {
                            chunks.push(wrapped);
                        } else {
                            current = wrapped;
                        }
                    }
                }
            }
        }
    }

    if !current.is_empty() {
        chunks.push(current);
    }

    // Hard postcondition: every emitted chunk MUST be strictly `<= limit` characters.
    let mut bounded = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        if chunk.chars().count() <= limit {
            bounded.push(chunk);
        } else {
            bounded.extend(split_long_line(&chunk, limit, false));
        }
    }
    bounded
}

/// Convert standard Markdown into Slack legacy `mrkdwn` (for `invalid_blocks` fallback
/// and push notification `fallback_text`), preserving inline code and fenced code blocks
/// untouched and sanitizing outbound secrets & broadcast mentions.
pub fn to_legacy_mrkdwn(md: &str) -> String {
    let sanitized = sanitize_outbound(md).replace("\r\n", "\n");
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_fence: Option<(char, usize)> = None;

    for line in sanitized.split('\n') {
        if let Some((ch, len)) = in_fence {
            out_lines.push(line.to_string());
            if is_fence_close(line, ch, len) {
                in_fence = None;
            }
            continue;
        }
        if let Some(fence) = detect_fence_open(line) {
            in_fence = Some(fence);
            out_lines.push(line.to_string());
            continue;
        }
        out_lines.push(convert_legacy_line(line));
    }

    sanitize_outbound(&out_lines.join("\n"))
}

fn convert_legacy_line(line: &str) -> String {
    // Convert ATX headings `# Title` .. `###### Title` -> `*Title*`.
    let trimmed_start = line.trim_start();
    let indent_cols = line.len() - trimmed_start.len();
    let hashes = trimmed_start.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed_start[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            let heading_raw = rest.trim().trim_end_matches('#').trim();
            if !heading_raw.is_empty() {
                // Convert inline links/strikethrough, stripping redundant `**` wrappers inside heading.
                let heading_inline = convert_inline_outside_code(heading_raw, true);
                return format!("*{heading_inline}*");
            }
        }
    }

    // Convert Markdown unordered list items (`- `, `* `, `+ `) into visual Slack bullets
    // (`• ` / `  ◦ `) since Slack legacy `mrkdwn` leaves raw `- ` literal.
    let bytes = trimmed_start.as_bytes();
    if bytes.len() >= 2
        && matches!(bytes[0], b'-' | b'*' | b'+')
        && matches!(bytes[1], b' ' | b'\t')
    {
        let item_body = trimmed_start[2..].trim_start();
        let bullet = if indent_cols >= 2 { "  ◦ " } else { "• " };
        return format!("{bullet}{}", convert_inline_outside_code(item_body, false));
    }

    convert_inline_outside_code(line, false)
}

fn needs_space_before_inline_code(ch: char) -> bool {
    matches!(
        ch,
        '(' | '（' | '[' | '【' | '「' | '『' | '《' | '*' | '~' | '_'
    ) || is_cjk_char(ch)
}

fn needs_space_after_inline_code(ch: char) -> bool {
    matches!(
        ch,
        ')' | '）' | ']' | '】' | '」' | '』' | '》' | '*' | '~' | '_'
    ) || is_cjk_char(ch)
}

fn find_closing_double_delim_outside_code(s: &str, delim: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(close_end) = find_closing_backticks(bytes, i + tick_len, tick_len) {
                i = close_end;
                continue;
            }
            i += tick_len;
            continue;
        }
        if s[i..].starts_with(delim) {
            return Some(i);
        }
        let ch = s[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    None
}

fn push_inline_code_with_slack_bounds(out: &mut String, span: &str, next_ch: Option<char>) {
    if out
        .chars()
        .next_back()
        .is_some_and(needs_space_before_inline_code)
    {
        out.push(' ');
    }
    out.push_str(span);
    if next_ch.is_some_and(needs_space_after_inline_code) {
        out.push(' ');
    }
}

/// Emit a bold span (`**inner**`) into Slack legacy `mrkdwn` (`*...*`), handling
/// inline `` `code` `` spans cleanly by closing bold around code (Slack `mrkdwn`
/// rejects `*` touching `` ` ``) and padding CJK/fullwidth punctuation boundaries.
fn emit_legacy_bold_span(out: &mut String, inner: &str, tail: &str, strip_bold_stars: bool) {
    if strip_bold_stars {
        out.push_str(&convert_inline_outside_code(inner, true));
        return;
    }

    if !inner.contains('`') {
        let converted = convert_prose_without_bold(inner);
        if converted.trim().is_empty() {
            return;
        }
        if out
            .chars()
            .next_back()
            .is_some_and(is_cjk_or_fullwidth_punct)
        {
            out.push(' ');
        }
        out.push('*');
        out.push_str(&converted);
        out.push('*');
        if tail.chars().next().is_some_and(is_cjk_or_fullwidth_punct) {
            out.push(' ');
        }
        return;
    }

    // Split bold inner around inline code spans so Slack renders both code pills and bold.
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    let mut prose = String::new();

    let flush_bold_prose = |out: &mut String, buf: &mut String, following: Option<char>| {
        if buf.is_empty() {
            return;
        }
        let has_leading_ws = buf.starts_with(char::is_whitespace);
        let has_trailing_ws = buf.ends_with(char::is_whitespace);
        let trimmed = buf.trim();
        if trimmed.is_empty() {
            if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                out.push(' ');
            }
            buf.clear();
            return;
        }
        if has_leading_ws
            || out
                .chars()
                .next_back()
                .is_some_and(|c| is_cjk_or_fullwidth_punct(c) || c == '`')
        {
            if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                out.push(' ');
            }
        }
        let converted = convert_prose_without_bold(trimmed);
        out.push('*');
        out.push_str(&converted);
        out.push('*');
        if has_trailing_ws
            || following.is_some_and(|c| is_cjk_or_fullwidth_punct(c) || c == '`')
        {
            out.push(' ');
        }
        buf.clear();
    };

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(close_end) = find_closing_backticks(bytes, i + tick_len, tick_len) {
                flush_bold_prose(out, &mut prose, Some('`'));
                let next_after = inner[close_end..]
                    .chars()
                    .next()
                    .or_else(|| tail.chars().next());
                push_inline_code_with_slack_bounds(out, &inner[i..close_end], next_after);
                i = close_end;
                continue;
            }
            for _ in 0..tick_len {
                prose.push('`');
            }
            i += tick_len;
            continue;
        }
        let ch = inner[i..].chars().next().unwrap();
        prose.push(ch);
        i += ch.len_utf8();
    }
    flush_bold_prose(out, &mut prose, tail.chars().next());
}

/// Apply inline Markdown -> Slack `mrkdwn` conversions while keeping inline `` `code` `` spans verbatim
/// (with Slack-safe spacing around brackets/CJK) and allowing `**bold**` to span inline code.
fn convert_inline_outside_code(line: &str, strip_bold_stars: bool) -> String {
    let mut out = String::with_capacity(line.len() + 8);
    let mut prose = String::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let search_start = i + tick_len;
            if let Some(close_end) = find_closing_backticks(bytes, search_start, tick_len) {
                if !prose.is_empty() {
                    out.push_str(&convert_prose_segment(&prose, strip_bold_stars));
                    prose.clear();
                }
                let next_ch = line[close_end..].chars().next();
                push_inline_code_with_slack_bounds(&mut out, &line[i..close_end], next_ch);
                i = close_end;
                continue;
            }
            for _ in 0..tick_len {
                prose.push('`');
            }
            i += tick_len;
        } else if line[i..].starts_with("**") && !line[i..].starts_with("***") {
            let after_open = &line[i + 2..];
            if let Some(close_rel) = find_closing_double_delim_outside_code(after_open, "**") {
                let inner = &after_open[..close_rel];
                if !inner.is_empty() && !inner.trim().is_empty() {
                    if !prose.is_empty() {
                        out.push_str(&convert_prose_segment(&prose, strip_bold_stars));
                        prose.clear();
                    }
                    let tail = &after_open[close_rel + 2..];
                    emit_legacy_bold_span(&mut out, inner, tail, strip_bold_stars);
                    i += 2 + close_rel + 2;
                    continue;
                }
            }
            prose.push_str("**");
            i += 2;
        } else if bytes[i] == b'<' {
            let rest = &line[i..];
            let is_slack_token = rest.starts_with("<@")
                || rest.starts_with("<!")
                || rest.starts_with("<#")
                || rest.starts_with("<http://")
                || rest.starts_with("<https://")
                || rest.starts_with("<mailto:")
                || rest.starts_with("<slack://");
            if is_slack_token {
                if let Some(rel_end) = rest.find('>') {
                    if !prose.is_empty() {
                        out.push_str(&convert_prose_segment(&prose, strip_bold_stars));
                        prose.clear();
                    }
                    let token_end = i + rel_end + 1;
                    out.push_str(&line[i..token_end]);
                    i = token_end;
                    continue;
                }
            }
            prose.push('<');
            i += 1;
        } else if bytes[i] == b'h'
            && !prose.ends_with("](")
            && (line[i..].starts_with("https://") || line[i..].starts_with("http://"))
        {
            if !prose.is_empty() {
                out.push_str(&convert_prose_segment(&prose, strip_bold_stars));
                prose.clear();
            }
            let rest = &line[i..];
            let url_len = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\''))
                .unwrap_or(rest.len());
            out.push_str(&rest[..url_len]);
            i += url_len;
        } else {
            let ch = line[i..].chars().next().unwrap();
            prose.push(ch);
            i += ch.len_utf8();
        }
    }

    if !prose.is_empty() {
        out.push_str(&convert_prose_segment(&prose, strip_bold_stars));
    }
    out
}

fn find_closing_backticks(bytes: &[u8], mut pos: usize, tick_len: usize) -> Option<usize> {
    while pos < bytes.len() {
        if bytes[pos] == b'`' {
            let run = bytes[pos..].iter().take_while(|&&b| b == b'`').count();
            if run == tick_len {
                return Some(pos + run);
            }
            pos += run;
        } else {
            pos += 1;
        }
    }
    None
}

fn convert_prose_without_bold(segment: &str) -> String {
    let with_links = convert_markdown_links(segment);
    convert_delimited_spans(&with_links, "~~", "~")
}

fn convert_prose_segment(segment: &str, strip_bold_stars: bool) -> String {
    let with_links = convert_markdown_links(segment);
    let with_bold =
        convert_delimited_spans(&with_links, "**", if strip_bold_stars { "" } else { "*" });
    convert_delimited_spans(&with_bold, "~~", "~")
}

/// Convert `[label](url)` and `![alt](url)` with safe URL schemes to Slack `<url|label>`.
fn convert_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(open_bracket) = rest.find('[') {
        let is_image = open_bracket > 0 && rest.as_bytes()[open_bracket - 1] == b'!';
        let prefix_end = if is_image {
            open_bracket - 1
        } else {
            open_bracket
        };
        let after_open = &rest[open_bracket + 1..];
        let Some(close_bracket) = after_open.find(']') else {
            out.push_str(rest);
            return out;
        };
        let label = &after_open[..close_bracket];
        let after_bracket = &after_open[close_bracket + 1..];
        if let Some(after_paren) = after_bracket.strip_prefix('(') {
            if let Some(close_paren) = after_paren.find(')') {
                let url = after_paren[..close_paren].trim();
                let valid_scheme = url.starts_with("https://")
                    || url.starts_with("http://")
                    || url.starts_with("mailto:")
                    || url.starts_with("slack://");
                if valid_scheme && !url.chars().any(char::is_whitespace) {
                    out.push_str(&rest[..prefix_end]);
                    if label.trim().is_empty() {
                        out.push_str(&format!("<{url}>"));
                    } else {
                        out.push_str(&format!("<{url}|{label}>"));
                    }
                    rest = &after_paren[close_paren + 1..];
                    continue;
                }
            }
        }
        // Not a valid link; emit up through `[` and continue scanning.
        out.push_str(&rest[..open_bracket + 1]);
        rest = after_open;
    }

    out.push_str(rest);
    out
}

/// Replace matched paired delimiters like `**bold**` -> `*bold*` or `~~strike~~` -> `~strike~`.
///
/// When emitting legacy Slack `mrkdwn` bold (`replacement == "*"`), inserts minimal
/// whitespace boundaries if adjacent to CJK characters or full-width punctuation
/// (`：`, `，`, `。`, etc.) so Slack parses bold instead of showing literal asterisks.
fn convert_delimited_spans(input: &str, open_close: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let pad_cjk_bold = replacement == "*";

    while let Some(start) = rest.find(open_close) {
        let after_start = &rest[start + open_close.len()..];
        if let Some(end) = after_start.find(open_close) {
            let inner = &after_start[..end];
            if !inner.is_empty() && !inner.trim().is_empty() {
                out.push_str(&rest[..start]);
                if pad_cjk_bold
                    && out
                        .chars()
                        .next_back()
                        .is_some_and(is_cjk_or_fullwidth_punct)
                {
                    out.push(' ');
                }
                out.push_str(replacement);
                out.push_str(inner);
                out.push_str(replacement);
                let tail = &after_start[end + open_close.len()..];
                if pad_cjk_bold && tail.chars().next().is_some_and(is_cjk_or_fullwidth_punct) {
                    out.push(' ');
                }
                rest = tail;
                continue;
            }
        }
        out.push_str(&rest[..start + open_close.len()]);
        rest = after_start;
    }

    out.push_str(rest);
    out
}

fn clip_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_markdown_chars(msg: &RenderedSlackMessage) -> usize {
        msg.blocks
            .iter()
            .filter(|b| b["type"] == "markdown")
            .filter_map(|b| b["text"].as_str())
            .map(|s| s.chars().count())
            .sum()
    }

    fn count_table_blocks(msg: &RenderedSlackMessage) -> usize {
        msg.blocks.iter().filter(|b| b["type"] == "table").count()
    }

    #[test]
    fn enforces_slack_block_limits_and_single_table() {
        // 1. Two valid tables in a short reply: ONLY the first becomes `type: "table"`,
        //    the second stays as `type: "markdown"` (never >1 table per message).
        let two_tables = "\
Intro summary.

| Service | Status |
| --- | --- |
| api | healthy |
| worker | healthy |

Second table below:

| Metric | Value |
| --- | --- |
| p95 | 42ms |
| err | 0% |
";
        let msgs = render_reply_messages(two_tables, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
        assert_eq!(msgs.len(), 1);
        assert_eq!(
            count_table_blocks(&msgs[0]),
            1,
            "must emit at most one table block per message: {:?}",
            msgs[0].blocks
        );
        assert!(msgs[0].blocks.len() <= SLACK_MAX_BLOCKS_PER_MSG);
        assert!(count_markdown_chars(&msgs[0]) <= SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
        // Second table text is still preserved in a markdown block.
        let md_all: String = msgs[0]
            .blocks
            .iter()
            .filter(|b| b["type"] == "markdown")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(md_all.contains("p95") && md_all.contains("42ms"));

        // 2. Oversized markdown (> 12,000 chars) splits across multiple messages,
        //    each strictly <= 12,000 cumulative markdown chars and <= 50 blocks.
        let mut long_md = String::new();
        for i in 0..300 {
            long_md.push_str(&format!(
                "Paragraph {i:03}: Status check completed with deterministic metrics across cluster nodes.\n\n"
            ));
        }
        assert!(long_md.chars().count() > SLACK_MARKDOWN_BLOCK_CHAR_LIMIT * 2);

        // Even if caller passes a limit > 12_000, the Slack 12,000 cap is enforced!
        let split_msgs = render_reply_messages(&long_md, 50_000);
        assert!(split_msgs.len() >= 3);
        for msg in &split_msgs {
            let md_chars = count_markdown_chars(msg);
            assert!(
                md_chars <= SLACK_MARKDOWN_BLOCK_CHAR_LIMIT,
                "exceeded 12K cumulative markdown limit: {md_chars}"
            );
            assert!(msg.blocks.len() <= SLACK_MAX_BLOCKS_PER_MSG);
            assert!(count_table_blocks(msg) <= 1);
        }

        // 3. Oversized tables (>100 rows or >20 cols) are NOT emitted as `type: "table"`.
        let mut big_rows = String::from("| ColA | ColB |\n| --- | --- |\n");
        for r in 0..105 {
            big_rows.push_str(&format!("| row-{r} | ok |\n"));
        }
        let big_row_msgs = render_reply_messages(&big_rows, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
        assert!(big_row_msgs.iter().all(|m| count_table_blocks(m) == 0));

        let header_21 = format!(
            "| {} |",
            (1..=21)
                .map(|c| format!("C{c}"))
                .collect::<Vec<_>>()
                .join(" | ")
        );
        let sep_21 = format!("| {} |", vec!["---"; 21].join(" | "));
        let row_21 = format!("| {} |", vec!["x"; 21].join(" | "));
        let wide_table = format!("{header_21}\n{sep_21}\n{row_21}");
        let wide_msgs = render_reply_messages(&wide_table, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
        assert!(wide_msgs.iter().all(|m| count_table_blocks(m) == 0));
    }

    #[test]
    fn chunker_preserves_code_fences() {
        let mut code = String::from("Here is the trace:\n\n```rust\n");
        for i in 0..30 {
            code.push_str(&format!("let line_{i:02} = compute_value({i});\n"));
        }
        code.push_str("```\n\nAll done.");

        let limit = 220;
        let chunks = split_markdown_chunks(&code, limit);
        assert!(
            chunks.len() >= 4,
            "expected multi-chunk split, got {}",
            chunks.len()
        );

        let mut code_chunks = 0usize;
        for (idx, chunk) in chunks.iter().enumerate() {
            assert!(
                chunk.chars().count() <= limit,
                "chunk {idx} exceeded limit {limit}: len={}\n{chunk}",
                chunk.chars().count()
            );

            // Verify every fence opened in this chunk is cleanly closed within the same chunk.
            let mut open: Option<(char, usize)> = None;
            let mut saw_rust_opener = false;
            for line in chunk.split('\n') {
                if let Some((ch, len)) = open {
                    if is_fence_close(line, ch, len) {
                        open = None;
                    }
                } else if let Some(f) = detect_fence_open(line) {
                    if line.trim() == "```rust" {
                        saw_rust_opener = true;
                    }
                    open = Some(f);
                }
            }
            assert!(
                open.is_none(),
                "chunk {idx} left an unclosed code fence:\n{chunk}"
            );
            if chunk.contains("compute_value(") {
                assert!(
                    saw_rust_opener,
                    "chunk {idx} containing code must reopen with ```rust:\n{chunk}"
                );
                code_chunks += 1;
            }
        }
        assert!(
            code_chunks >= 3,
            "code block should have split across multiple balanced fenced chunks"
        );

        // Verify no lines were lost across splits.
        let combined = chunks.join("\n");
        for i in 0..30 {
            let needle = format!("let line_{i:02} = compute_value({i});");
            assert!(combined.contains(&needle), "missing {needle}");
        }
        assert!(combined.contains("Here is the trace:"));
        assert!(combined.contains("All done."));
    }

    #[test]
    fn renders_table_block_and_sanitizes_outbound_secrets_and_broadcasts() {
        let md = concat!(
            "\
<!here> Deployment report (token xox",
            "b-1234567890-secretvalue12345):

| Slot | Token | Note |
| --- | --- | --- |
| api | xox",
            "b-9999999999-leakedtoken99999 |  |
| web | <!channel> | ready |

```markdown
| Not | A | Table |
| --- | --- | --- |
| inside | code | fence |
```
"
        );
        let msgs = render_reply_messages(md, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
        assert_eq!(msgs.len(), 1);
        let msg = &msgs[0];

        // Entire JSON payload and fallback text must contain zero secrets or raw broadcasts.
        let serialized = serde_json::to_string(&msg.blocks).unwrap();
        assert!(!serialized.contains("xoxb-"), "secret leaked: {serialized}");
        assert!(
            !serialized.contains("<!here>") && !serialized.contains("<!channel>"),
            "broadcast mention leaked: {serialized}"
        );
        assert!(!msg.fallback_text.contains("xoxb-"));
        assert!(!msg.fallback_text.contains("<!here>"));
        assert!(!msg.fallback_text.contains("<!channel>"));

        // Exactly ONE table block (the table inside ```markdown must stay code!).
        assert_eq!(count_table_blocks(msg), 1);
        let table = msg.blocks.iter().find(|b| b["type"] == "table").unwrap();
        let rows = table["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for row in rows {
            let cells = row.as_array().unwrap();
            assert_eq!(cells.len(), 3, "uniform 3 columns");
            for cell in cells {
                assert_eq!(cell["type"], "raw_text");
                let text = cell["text"].as_str().unwrap();
                assert!(!text.is_empty(), "empty raw_text cell would be rejected");
            }
        }
        // Empty cell in row 1 col 2 becomes single-space fallback `" "`.
        assert_eq!(rows[1][2]["text"], " ");
        // Redacted token in table cell.
        assert!(rows[1][1]["text"].as_str().unwrap().contains("[REDACTED]"));
    }

    #[test]
    fn to_legacy_mrkdwn_converts_bold_links_and_headings_preserving_code() {
        let md = concat!("\
# Release Summary

## **Highlights**

**Status**: green — check [CI run](https://ci.example.com/42) and ~~old~~ `**keep_bold** [keep](https://x.io)`.

```python
# keep python comment
msg = \"**not bold** [not link](https://example.com)\"
```

Alert <!everyone> with xap", "p-1-A01234567-1234567890-secretsecret
");
        let out = to_legacy_mrkdwn(md);
        assert!(out.contains("*Release Summary*"), "{out}");
        assert!(out.contains("*Highlights*"), "{out}");
        assert!(out.contains("*Status*: green"), "{out}");
        assert!(out.contains("<https://ci.example.com/42|CI run>"), "{out}");
        assert!(out.contains("~old~"), "{out}");
        assert!(
            out.contains("`**keep_bold** [keep](https://x.io)`"),
            "inline code must remain untouched: {out}"
        );
        assert!(
            out.contains("# keep python comment"),
            "fenced code comments must not convert to bold headings: {out}"
        );
        assert!(
            out.contains("msg = \"**not bold** [not link](https://example.com)\""),
            "fenced code body must remain untouched: {out}"
        );
        assert!(!out.contains("<!everyone>"), "{out}");
        assert!(!out.contains("xapp-1-"), "{out}");
    }

    #[test]
    fn oversized_fence_opener_never_exceeds_12k_limit() {
        // 1. Pathological 15,000-char info string after opening backticks.
        let huge_info = format!("```{}\nlet x = 1;\n```", "a".repeat(15_000));
        // 2. Pathological 15,000 backticks in one line.
        let huge_ticks = format!("{}\nbody line\n```", "`".repeat(15_000));
        // 3. Pathological 15,000 leading spaces before fence opener mid-message.
        let huge_indent = format!("intro\n\n{}```rust\nlet y = 2;\n```", " ".repeat(15_000));

        for (label, input, expect_multi_msg) in [
            ("huge_info", huge_info, true),
            ("huge_ticks", huge_ticks, true),
            ("huge_indent", huge_indent, false),
        ] {
            let chunks = split_markdown_chunks(&input, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
            assert!(!chunks.is_empty(), "{label}: expected non-empty chunks");
            if expect_multi_msg {
                assert!(
                    chunks.len() >= 2,
                    "{label}: expected multi-chunk split, got {}",
                    chunks.len()
                );
            }
            for (idx, chunk) in chunks.iter().enumerate() {
                let len = chunk.chars().count();
                assert!(
                    len <= SLACK_MARKDOWN_BLOCK_CHAR_LIMIT,
                    "{label}: chunk {idx} exceeded 12K limit: {len}"
                );
            }

            let msgs = render_reply_messages(&input, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
            assert!(!msgs.is_empty(), "{label}: expected non-empty messages");
            if expect_multi_msg {
                assert!(
                    msgs.len() >= 2,
                    "{label}: expected multiple Slack messages, got {}",
                    msgs.len()
                );
            }
            for (mi, msg) in msgs.iter().enumerate() {
                let cumulative = count_markdown_chars(msg);
                assert!(
                    cumulative <= SLACK_MARKDOWN_BLOCK_CHAR_LIMIT,
                    "{label}: message {mi} cumulative markdown exceeded 12K: {cumulative}"
                );
                for block in &msg.blocks {
                    if block["type"] == "markdown" {
                        let blen = block["text"].as_str().unwrap_or_default().chars().count();
                        assert!(
                            blen <= SLACK_MARKDOWN_BLOCK_CHAR_LIMIT,
                            "{label}: markdown block exceeded 12K: {blen}"
                        );
                    }
                }
            }
        }

        // 4. Tiny limit smaller than valid fence overhead still obeys `<= limit` postcondition.
        let tiny_chunks = split_markdown_chunks("```rust\nlet x = 1;\n```", 5);
        assert!(!tiny_chunks.is_empty());
        for chunk in &tiny_chunks {
            assert!(
                chunk.chars().count() <= 5,
                "tiny chunk exceeded limit 5: {chunk:?}"
            );
        }
    }

    #[test]
    fn resolve_member_mentions_handles_code_cjk_boundaries_broadcasts_and_collisions() {
        let members = vec![
            SlackMentionTarget {
                uid: "U01ALICE01".into(),
                username: Some("alice".into()),
                display_name: Some("Alice".into()),
            },
            SlackMentionTarget {
                uid: "U02ALICEC2".into(),
                username: Some("alice.chen".into()),
                display_name: Some("Alice Chen".into()),
            },
            SlackMentionTarget {
                uid: "U03ZHANG03".into(),
                username: Some("zhangsan".into()),
                display_name: Some("张三".into()),
            },
            SlackMentionTarget {
                uid: "U04ZHANGF4".into(),
                username: Some("zhangsanfeng".into()),
                display_name: Some("张三丰".into()),
            },
            // Ambiguous duplicate display name across two distinct UIDs -> must NOT guess!
            SlackMentionTarget {
                uid: "U05DUPONE5".into(),
                username: Some("alex_a".into()),
                display_name: Some("Alex".into()),
            },
            SlackMentionTarget {
                uid: "U06DUPTWO6".into(),
                username: Some("alex_b".into()),
                display_name: Some("Alex".into()),
            },
            // Broadcast names must be ignored even if passed in roster.
            SlackMentionTarget {
                uid: "U07BCAST07".into(),
                username: Some("here".into()),
                display_name: Some("channel".into()),
            },
            SlackMentionTarget {
                uid: "U08HER0008".into(),
                username: Some("her".into()),
                display_name: None,
            },
        ];

        // 1. Prefix collision (longer name wins) + case-insensitivity + sentence punctuation.
        let r1 = resolve_member_mentions(
            "Hey @ALICE CHEN and @alice. Please check @alice.chen's PR!",
            &members,
        );
        assert_eq!(
            r1,
            "Hey <@U02ALICEC2> and <@U01ALICE01>. Please check <@U02ALICEC2>'s PR!"
        );

        // 2. CJK display names with no trailing spaces + prefix collision (`@张三丰` vs `@张三`).
        let r2 =
            resolve_member_mentions("请@张三丰和@张三看一下这个方案，谢谢@zhangsan！", &members);
        assert_eq!(
            r2,
            "请<@U04ZHANGF4>和<@U03ZHANG03>看一下这个方案，谢谢<@U03ZHANG03>！"
        );

        // 3. Code block, inline code, existing Slack tokens, emails, and URLs stay untouched.
        let r3 = resolve_member_mentions(
            concat!(
                "Ping @alice, keep `@alice` and <@U01ALICE01> and <https://example.com/@alice|link> ",
                "and https://medium.com/@alice/post and ops@alice.com and @alice_other and @alice-dev.\n",
                "```txt\n",
                "@alice @Alice Chen @张三\n",
                "```\n",
                "After fence: @alice"
            ),
            &members,
        );
        assert!(r3.starts_with("Ping <@U01ALICE01>, keep `@alice` and <@U01ALICE01>"));
        assert!(r3.contains("<https://example.com/@alice|link>"));
        assert!(r3.contains("https://medium.com/@alice/post"));
        assert!(r3.contains("ops@alice.com"));
        assert!(r3.contains("@alice_other"));
        assert!(r3.contains("@alice-dev"));
        assert!(r3.contains("```txt\n@alice @Alice Chen @张三\n```"));
        assert!(r3.ends_with("After fence: <@U01ALICE01>"));

        // 4. Broadcast mentions NEVER resolve (and `@her` does not partially match `@here`).
        let r4 = resolve_member_mentions("Alert @here @channel @everyone and @her.", &members);
        assert_eq!(r4, "Alert @here @channel @everyone and <@U08HER0008>.");

        // 5. Ambiguous duplicate display name `@Alex` stays unresolved, while unique handles resolve.
        let r5 = resolve_member_mentions("Ask @Alex or @alex_a and @alex_b.", &members);
        assert_eq!(r5, "Ask @Alex or <@U05DUPONE5> and <@U06DUPTWO6>.");
    }

    #[test]
    fn normalize_cjk_bold_fixes_flanking_and_preserves_code_links_and_urls() {
        // 1. CommonMark flanking failures with CJK + fullwidth punctuation.
        assert_eq!(
            normalize_cjk_bold("**白屏问题（已修）**：查看详情"),
            "**白屏问题（已修）** ：查看详情"
        );
        assert_eq!(
            normalize_cjk_bold("这是**「重点」**内容"),
            "这是 **「重点」** 内容"
        );
        // Idempotent when already spaced.
        assert_eq!(
            normalize_cjk_bold("这是 **「重点」** 内容"),
            "这是 **「重点」** 内容"
        );
        // Normal ASCII bold + colon untouched.
        assert_eq!(normalize_cjk_bold("**Status**: green"), "**Status**: green");

        // 2. Inline code, fenced code blocks, Slack tokens, and URLs remain untouched.
        let mixed = concat!(
            "说明：**白屏问题（已修）**：保留 `**「内联代码」**内容` 和 ",
            "<https://example.com|**「链接」**内容> 与 https://example.com/**白屏（已修）**：x\n",
            "```md\n",
            "这是**「代码块」**内容\n",
            "**白屏问题（已修）**：不变\n",
            "```\n",
            "结尾：这是**「重点」**内容"
        );
        let out = normalize_cjk_bold(mixed);
        assert!(out.contains("**白屏问题（已修）** ：保留"), "{out}");
        assert!(out.contains("`**「内联代码」**内容`"), "{out}");
        assert!(
            out.contains("<https://example.com|**「链接」**内容>"),
            "{out}"
        );
        assert!(
            out.contains("https://example.com/**白屏（已修）**：x"),
            "{out}"
        );
        assert!(
            out.contains("```md\n这是**「代码块」**内容\n**白屏问题（已修）**：不变\n```"),
            "{out}"
        );
        assert!(out.ends_with("结尾：这是 **「重点」** 内容"), "{out}");

        // 3. `render_reply_messages` applies `normalize_cjk_bold` to markdown blocks
        //    and `to_legacy_mrkdwn` pads `*中文*` boundaries next to CJK / fullwidth punct.
        let rendered =
            render_reply_messages("**白屏问题（已修）**：这是**重点**内容，已完成。", 12_000);
        assert_eq!(rendered.len(), 1);
        let md_text = rendered[0].blocks[0]["text"].as_str().unwrap();
        assert!(md_text.contains("**白屏问题（已修）** ："), "{md_text}");
        let legacy = &rendered[0].fallback_text;
        assert!(legacy.contains("*白屏问题（已修）* ："), "{legacy}");
        assert!(legacy.contains("这是 *重点* 内容"), "{legacy}");

        let legacy_direct = to_legacy_mrkdwn(
            "请看**核心结论**，另外**Status**: ok 和 `**不改**` 与 https://a.test/**b**。",
        );
        assert!(
            legacy_direct.contains("请看 *核心结论* ，"),
            "{legacy_direct}"
        );
        assert!(legacy_direct.contains("*Status*: ok"), "{legacy_direct}");
        assert!(legacy_direct.contains("`**不改**`"), "{legacy_direct}");
        assert!(
            legacy_direct.contains("https://a.test/**b**"),
            "{legacy_direct}"
        );
    }

    #[test]
    fn to_legacy_mrkdwn_handles_bullets_bold_spanning_code_and_bracketed_code() {
        let md = "\
周五收尾和 Stage Clean 全绿搞定了，线上累计 **213.2h+** 零 5xx：
- **安全漏洞 100% 清零**：Alex 刚把 `#2471` (`acme-support`) 修完上线并开了 Dependabot 关单。
- **`#2383` 只差最后一把钥匙**：Alex 已上线 `acme-support#1`，留言说共享密钥私下发你了；我侧 `#274` 已就绪。
  - 子项检查：`ok`";
        let out = to_legacy_mrkdwn(md);
        // Zero raw `**` leaked.
        assert!(!out.contains("**"), "raw ** leaked in mrkdwn: {out}");
        // Bold metric converted cleanly.
        assert!(out.contains("线上累计 *213.2h+* 零 5xx"), "{out}");
        // Unordered list dashes converted to visual bullets.
        assert!(out.contains("• *安全漏洞 100% 清零* ："), "{out}");
        assert!(out.contains("  ◦ 子项检查："), "{out}");
        // Bracketed inline code gets Slack-safe spaces so code pill renders reliably.
        assert!(out.contains("( `acme-support` )"), "{out}");
        // Bold spanning inline code closes cleanly around `#2383` without touching `*` to `` ` ``.
        assert!(out.contains("• `#2383` *只差最后一把钥匙* ："), "{out}");
        // Comma-followed inline code stays clean without spurious space before `，`.
        assert!(out.contains("`acme-support#1`，"), "{out}");
    }
}
