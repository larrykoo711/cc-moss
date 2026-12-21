//! Editorial Visual Brief HTML compiler and headless Chrome 2× Retina PNG renderer.
//!
//! Plan A visual-first Slack delivery:
//! - Compiles sanitized Markdown into a self-contained, zero-CDN, strict-CSP, 100% XSS-safe
//!   magazine-grade executive card calibrated for 780px logical width @ 2× DPR (1560px PNG)
//!   so briefs stay razor-sharp on both iPhone Slack and Mac Desktop Slack.
//! - Renders any local HTML file (compiled brief or interactive `.html` explainer) to 2× Retina
//!   PNG page(s) via headless Chrome/Chromium CDP over pure-Rust `tungstenite` with RAII
//!   process + temp-profile cleanup and zero new Cargo dependencies.

use std::fs::DirBuilder;
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::slack::canvas::{detect_fence_open, is_delimiter_row, is_fence_close, parse_pipe_row};

/// Environment variable allowing explicit override (or disabling via `/nonexistent`) of the
/// Chrome/Chromium binary used for headless PNG rendering.
pub const CHROME_BIN_ENV: &str = "CC_MOSS_CHROME_BIN";

/// Default logical viewport width in CSS pixels for Slack-inline Visual Brief cards
/// (560px @ 2× DPR -> 1120px crisp Retina PNG, directly legible inside Slack chat thumbnails).
pub const DEFAULT_VIEWPORT_WIDTH: u32 = 560;

/// Logical viewport width in CSS pixels for interactive `.html` explainer previews
/// (780px @ 2× DPR -> 1560px crisp PNG suited for wide architecture/diagram layouts).
pub const HTML_PREVIEW_VIEWPORT_WIDTH: u32 = 780;

/// Default device pixel ratio for Retina PNG capture.
pub const DEFAULT_DEVICE_SCALE: f64 = 2.0;

/// Maximum logical height (px) captured as a single continuous PNG page in `VisualBrief` mode.
pub const SINGLE_PAGE_MAX_HEIGHT: u32 = 1900;

/// Target maximum logical height (px) per page when slicing tall briefs into multiple PNGs.
pub const MULTI_PAGE_MAX_SLICE_HEIGHT: u32 = 1500;

/// Minimum logical height (px) per slice when snapping cuts to DOM block boundaries.
const MULTI_PAGE_MIN_SLICE_HEIGHT: u32 = 580;

/// Maximum logical height (px) captured for an interactive `.html` preview screenshot.
pub const HTML_PREVIEW_MAX_HEIGHT: u32 = 1600;

/// Default maximum number of PNG pages emitted for a single visual brief.
pub const DEFAULT_MAX_PAGES: usize = 4;

/// Hard wall-clock timeout for Chrome startup and DevTools websocket readiness.
const CHROME_STARTUP_TIMEOUT: Duration = Duration::from_secs(12);

/// Hard timeout waiting for `Page.loadEventFired` and individual CDP responses.
const CDP_IO_TIMEOUT: Duration = Duration::from_secs(12);

/// Maximum WebSocket frame/message size for base64-encoded 2× Retina PNG payloads (64 MiB).
const CDP_MAX_WS_BYTES: usize = 64 * 1024 * 1024;

/// PNG 8-byte magic header.
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Rendering profile controlling settle delay and single- vs multi-page slicing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    /// Editorial brief compiled from Markdown: single pixel-exact full-height PNG up to
    /// `SINGLE_PAGE_MAX_HEIGHT`, or up to `max_pages` clean DOM-aligned slices.
    VisualBrief,
    /// Interactive `.html` explainer preview: longer JS/SVG settle window + crisp top showcase
    /// viewport (capped at `HTML_PREVIEW_MAX_HEIGHT`).
    HtmlPreview,
}

/// Configuration for [`render_html_to_png_pages`] and [`render_markdown_to_png_pages`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOptions {
    pub mode: RenderMode,
    pub width: u32,
    pub scale: f64,
    pub max_pages: usize,
}

impl RenderOptions {
    /// Preset for editorial Markdown visual briefs (560px @ 2×, up to 4 pages).
    pub fn visual_brief() -> Self {
        Self {
            mode: RenderMode::VisualBrief,
            width: DEFAULT_VIEWPORT_WIDTH,
            scale: DEFAULT_DEVICE_SCALE,
            max_pages: DEFAULT_MAX_PAGES,
        }
    }

    /// Preset for `.html` interactive explainer previews (780px @ 2×, single hero showcase).
    pub fn html_preview() -> Self {
        Self {
            mode: RenderMode::HtmlPreview,
            width: HTML_PREVIEW_VIEWPORT_WIDTH,
            scale: DEFAULT_DEVICE_SCALE,
            max_pages: 1,
        }
    }
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self::visual_brief()
    }
}

/// Verify PNG magic + IHDR header and return `(width_px, height_px)`.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != PNG_MAGIC || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (width > 0 && height > 0).then_some((width, height))
}

// ============================================================================
// Part A: Pure-Rust Markdown -> Editorial Magazine HTML Compiler
// ============================================================================

fn is_generic_brief_title(title: &str) -> bool {
    let t = title.trim();
    t.is_empty()
        || t == "详细回复"
        || t.eq_ignore_ascii_case("Detailed Reply")
        || t.eq_ignore_ascii_case("Brief")
}

/// Split an opening summary paragraph into `(headline, optional_verdict_subline)` when
/// the Markdown has no explicit `# Heading`, avoiding meaningless generic titles like "详细回复".
fn split_opening_lead(lead: &str) -> (String, Option<String>) {
    let cleaned = lead
        .trim()
        .trim_start_matches('>')
        .trim()
        .trim_end_matches(['：', ':'])
        .trim();
    if cleaned.is_empty() {
        return (String::new(), None);
    }

    // Prefer splitting cleanly at the first major Chinese/English clause delimiter
    // when the opening clause is a crisp standalone headline (6..=32 visible chars).
    for (byte_idx, ch) in cleaned.char_indices() {
        if matches!(ch, '，' | '。' | '；' | ';')
            || (ch == ',' && cleaned[byte_idx + 1..].starts_with(' '))
        {
            let head = cleaned[..byte_idx].trim();
            let rest = cleaned[byte_idx + ch.len_utf8()..]
                .trim()
                .trim_end_matches(['：', ':'])
                .trim();
            let head_vis = strip_inline_md_markers(head).chars().count();
            if (6..=34).contains(&head_vis) && !rest.is_empty() {
                return (head.to_string(), Some(rest.to_string()));
            }
            break;
        }
    }

    (cleaned.to_string(), None)
}

fn strip_inline_md_markers(s: &str) -> String {
    s.replace("**", "")
        .replace("~~", "")
        .replace('`', "")
        .trim()
        .to_string()
}

/// Derive a crisp human-readable brief headline from Markdown content when no explicit
/// non-generic title is provided (avoids generic "详细回复" / "Detailed Reply" titles).
pub fn extract_brief_headline(markdown: &str, fallback_title: &str) -> String {
    let normalized = markdown.replace("\r\n", "\n");
    let raw_lines: Vec<&str> = normalized.split('\n').collect();
    let start_idx = skip_yaml_frontmatter(&raw_lines);
    let lines = &raw_lines[start_idx..];

    // 1. Prefer the first ATX heading (`# ...`).
    for &line in lines {
        if let Some((_, heading)) = parse_atx_heading(line) {
            let clean = strip_inline_md_markers(heading);
            if !clean.is_empty() {
                return clean.chars().take(60).collect();
            }
        }
    }

    // 2. Respect an explicit non-generic caller title.
    if !is_generic_brief_title(fallback_title) {
        return fallback_title.trim().chars().take(60).collect();
    }

    // 3. Promote the opening plain-text summary line into a crisp headline.
    for &line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || is_horizontal_rule(trimmed)
            || detect_fence_open(line).is_some()
            || parse_top_list_marker(line).is_some()
            || trimmed.starts_with('|')
        {
            continue;
        }
        let (head, _) = split_opening_lead(trimmed);
        let clean = strip_inline_md_markers(&head);
        if !clean.is_empty() {
            return clean.chars().take(42).collect();
        }
        break;
    }

    let fb = fallback_title.trim();
    if fb.is_empty() {
        "Brief".to_string()
    } else {
        fb.chars().take(60).collect()
    }
}

/// Compile Markdown into a self-contained, zero-CDN, strict-CSP, 100% XSS-safe
/// executive editorial HTML document calibrated for 560px @ 2× Retina PNG capture.
pub fn render_markdown_to_editorial_html(title: &str, markdown: &str) -> String {
    render_markdown_to_editorial_html_with_author(title, markdown, None)
}

/// Compile Markdown into an editorial HTML brief signed with the local Moss agent's
/// own display name (e.g. `Atlas · Brief`, falling back to `Moss · Brief`).
pub fn render_markdown_to_editorial_html_with_author(
    title: &str,
    markdown: &str,
    author: Option<&str>,
) -> String {
    let normalized = markdown.replace("\r\n", "\n");
    let raw_lines: Vec<&str> = normalized.split('\n').collect();
    let start_idx = skip_yaml_frontmatter(&raw_lines);
    let lines = &raw_lines[start_idx..];

    let trimmed_title = title.trim();
    let generic_title = is_generic_brief_title(trimmed_title);
    let doc_title_owned = extract_brief_headline(markdown, trimmed_title);
    let doc_title = doc_title_owned.as_str();

    let mut body = String::with_capacity(markdown.len().saturating_mul(2).max(1024));
    let first_non_empty_idx = lines.iter().position(|l| !l.trim().is_empty());
    let first_non_empty = first_non_empty_idx.map(|idx| lines[idx]);
    let starts_with_h1 =
        first_non_empty.is_some_and(|l| parse_atx_heading(l).is_some_and(|(lv, _)| lv == 1));
    let mut rendered_top_h1 = false;
    let mut just_rendered_h1 = false;
    let mut seen_h2_or_body = false;
    let mut i = 0usize;

    if !starts_with_h1 {
        // When no explicit `# Heading` is present and caller passed a generic fallback title
        // (e.g. "详细回复"), promote the opening summary paragraph directly into Headline + Hero Verdict.
        let can_promote_opening_para = generic_title
            && first_non_empty_idx.is_some_and(|idx| {
                let l = lines[idx];
                let t = l.trim();
                detect_fence_open(l).is_none()
                    && parse_atx_heading(l).is_none()
                    && !is_horizontal_rule(t)
                    && !t.starts_with('>')
                    && parse_gfm_table(lines, idx).is_none()
                    && parse_top_list_marker(l).is_none()
            });

        if can_promote_opening_para {
            let mut idx = first_non_empty_idx.unwrap();
            let mut lead_lines: Vec<&str> = Vec::new();
            while idx < lines.len() {
                let cur = lines[idx];
                let cur_t = cur.trim();
                if cur_t.is_empty()
                    || detect_fence_open(cur).is_some()
                    || parse_atx_heading(cur).is_some()
                    || is_horizontal_rule(cur_t)
                    || cur_t.starts_with('>')
                    || parse_gfm_table(lines, idx).is_some()
                    || parse_top_list_marker(cur).is_some()
                {
                    break;
                }
                lead_lines.push(cur_t);
                idx += 1;
            }
            let joined_lead = lead_lines.join(" ");
            let (headline, sub_verdict) = split_opening_lead(&joined_lead);
            if !headline.is_empty() {
                body.push_str("<h1 class=\"doc-title\" data-brief-block=\"1\">");
                body.push_str(&render_inline_markdown(&headline));
                body.push_str("</h1>\n");
                rendered_top_h1 = true;
                just_rendered_h1 = true;
                if let Some(verdict) = sub_verdict {
                    let tone = classify_status_tone(&joined_lead);
                    body.push_str(&format!(
                        "<div class=\"hero-verdict hero-verdict-{tone}\" data-brief-block=\"1\"><span class=\"hero-verdict-dot\"></span><span>"
                    ));
                    body.push_str(&render_inline_markdown(&verdict));
                    body.push_str("</span></div>\n");
                    just_rendered_h1 = false;
                }
                i = idx;
            }
        } else if !trimmed_title.is_empty() {
            body.push_str("<h1 class=\"doc-title\" data-brief-block=\"1\">");
            body.push_str(&render_inline_markdown(trimmed_title));
            body.push_str("</h1>\n");
            rendered_top_h1 = true;
            just_rendered_h1 = true;
        }
    }

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // 1. Fenced code block (``` or ~~~).
        if let Some((ch, min_len, info)) = detect_fence_open(line) {
            let lang = info.split_whitespace().next().unwrap_or("").trim();
            i += 1;
            let mut code_lines: Vec<&str> = Vec::new();
            while i < lines.len() {
                if is_fence_close(lines[i], ch, min_len) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            body.push_str("<div class=\"code-block\" data-brief-block=\"1\">");
            if !lang.is_empty() {
                body.push_str("<div class=\"code-lang\">");
                body.push_str(&escape_html(lang));
                body.push_str("</div>");
            }
            body.push_str("<pre><code>");
            body.push_str(&escape_html(&code_lines.join("\n")));
            body.push_str("</code></pre></div>\n");
            just_rendered_h1 = false;
            seen_h2_or_body = true;
            continue;
        }

        // 2. ATX Heading (`#`..`######`).
        if let Some((level, text)) = parse_atx_heading(line) {
            match level {
                1 => {
                    let cls = if !rendered_top_h1 {
                        rendered_top_h1 = true;
                        just_rendered_h1 = true;
                        "doc-title"
                    } else {
                        just_rendered_h1 = false;
                        seen_h2_or_body = true;
                        "doc-title doc-title-sub"
                    };
                    body.push_str(&format!("<h1 class=\"{cls}\" data-brief-block=\"1\">"));
                    body.push_str(&render_inline_markdown(text));
                    body.push_str("</h1>\n");
                }
                2 => {
                    let cls = if seen_h2_or_body {
                        "sec-h2 sec-h2-divided"
                    } else {
                        "sec-h2"
                    };
                    body.push_str(&format!(
                        "<h2 class=\"{cls}\" data-brief-block=\"1\"><span class=\"sec-bar\"></span><span>"
                    ));
                    body.push_str(&render_inline_markdown(text));
                    body.push_str("</span></h2>\n");
                    just_rendered_h1 = false;
                    seen_h2_or_body = true;
                }
                3 => {
                    body.push_str("<h3 class=\"sec-h3\" data-brief-block=\"1\">");
                    body.push_str(&render_inline_markdown(text));
                    body.push_str("</h3>\n");
                    just_rendered_h1 = false;
                    seen_h2_or_body = true;
                }
                _ => {
                    body.push_str("<h4 class=\"sec-h4\" data-brief-block=\"1\">");
                    body.push_str(&render_inline_markdown(text));
                    body.push_str("</h4>\n");
                    just_rendered_h1 = false;
                    seen_h2_or_body = true;
                }
            }
            i += 1;
            continue;
        }

        // 3. Horizontal rule (`---`, `***`, `___`).
        if is_horizontal_rule(trimmed) {
            body.push_str("<hr class=\"divider\" data-brief-block=\"1\">\n");
            just_rendered_h1 = false;
            seen_h2_or_body = true;
            i += 1;
            continue;
        }

        // 4. Blockquote / Hero Verdict Callout (`> ...`).
        if trimmed.starts_with('>') {
            let mut quote_lines: Vec<String> = Vec::new();
            while i < lines.len() {
                let cur = lines[i].trim_start();
                if let Some(after_gt) = cur.strip_prefix('>') {
                    let inner = after_gt.strip_prefix(' ').unwrap_or(after_gt);
                    quote_lines.push(inner.trim_end().to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            let cls = if just_rendered_h1 {
                "callout callout-hero"
            } else {
                "callout"
            };
            body.push_str(&format!(
                "<blockquote class=\"{cls}\" data-brief-block=\"1\">"
            ));
            render_blockquote_inner(&quote_lines, &mut body);
            body.push_str("</blockquote>\n");
            just_rendered_h1 = false;
            seen_h2_or_body = true;
            continue;
        }

        // 5. GFM Pipe Table.
        if let Some(table) = parse_gfm_table(lines, i) {
            render_table_html(&table.header, &table.aligns, &table.rows, &mut body);
            i = table.end_idx;
            just_rendered_h1 = false;
            seen_h2_or_body = true;
            continue;
        }

        // 6. Ordered or Unordered List (including 1-level nested sub-bullets & Decision Cards).
        if parse_top_list_marker(line).is_some() {
            let (end_idx, ordered, items) = parse_list_block(lines, i);
            render_list_html(ordered, &items, &mut body);
            i = end_idx;
            just_rendered_h1 = false;
            seen_h2_or_body = true;
            continue;
        }

        // 7. Plain paragraph.
        let mut para_lines: Vec<&str> = Vec::new();
        while i < lines.len() {
            let cur = lines[i];
            let cur_trimmed = cur.trim();
            if cur_trimmed.is_empty()
                || detect_fence_open(cur).is_some()
                || parse_atx_heading(cur).is_some()
                || is_horizontal_rule(cur_trimmed)
                || cur_trimmed.starts_with('>')
                || parse_gfm_table(lines, i).is_some()
                || parse_top_list_marker(cur).is_some()
            {
                break;
            }
            para_lines.push(cur_trimmed);
            i += 1;
        }
        if !para_lines.is_empty() {
            let joined = para_lines.join(" ");
            let cls = if contains_recommendation_marker(&joined) {
                "para para-rec"
            } else {
                "para"
            };
            body.push_str(&format!("<p class=\"{cls}\" data-brief-block=\"1\">"));
            body.push_str(&render_inline_markdown(&joined));
            body.push_str("</p>\n");
            just_rendered_h1 = false;
            seen_h2_or_body = true;
        }
    }

    let date_label = today_utc_iso_date();
    let escaped_title = escape_html(doc_title);
    let brand_author = author
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Moss");
    let escaped_author = escape_html(brand_author);

    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:;">
<title>{escaped_title}</title>
<style>{EDITORIAL_CSS}</style>
</head>
<body>
<main class="brief-shell">
  <article class="brief-card">
    <div class="brief-accent"></div>
    <div class="brief-body">
{body}      <footer class="brief-footer" data-brief-block="1">
        <span class="brief-brand">{escaped_author} &middot; Brief</span>
        <span class="brief-date">{date_label}</span>
      </footer>
    </div>
  </article>
</main>
</body>
</html>
"#
    )
}

const EDITORIAL_CSS: &str = r#"
*, *::before, *::after { box-sizing: border-box; }
html, body {
  margin: 0;
  padding: 0;
  background: #F4F3EF;
  color: #1E293B;
  font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Hiragino Sans GB", "SF Pro Display", "SF Pro Text", "Helvetica Neue", sans-serif;
  font-size: 16.5px;
  line-height: 1.62;
  -webkit-font-smoothing: antialiased;
  text-rendering: optimizeLegibility;
}
.brief-shell {
  width: 100%;
  padding: 14px;
}
.brief-card {
  background: #FFFFFF;
  border: 1px solid #E5E4DE;
  border-radius: 16px;
  box-shadow: 0 1px 2px rgba(15, 23, 42, 0.04), 0 8px 24px rgba(15, 23, 42, 0.05);
  overflow: hidden;
}
.brief-accent {
  height: 3.5px;
  background: linear-gradient(90deg, #0F172A 0%, #0F766E 62%, #10B981 100%);
}
.brief-body {
  padding: 24px 26px 20px;
}
.doc-title {
  margin: 0 0 14px;
  font-size: 24px;
  font-weight: 700;
  line-height: 1.28;
  letter-spacing: -0.025em;
  color: #0F172A;
  overflow-wrap: anywhere;
}
.doc-title-sub {
  margin-top: 24px;
  padding-top: 16px;
  border-top: 1px solid #EFECE6;
}
.hero-verdict {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 0 0 18px;
  padding: 11px 14px;
  border-radius: 10px;
  font-size: 16px;
  font-weight: 500;
  line-height: 1.48;
  overflow-wrap: anywhere;
}
.hero-verdict strong {
  font-weight: 700;
}
.hero-verdict-dot {
  width: 8px;
  height: 8px;
  border-radius: 999px;
  flex-shrink: 0;
}
.hero-verdict-ok {
  background: #F0FDF9;
  border: 1px solid #CCFBF1;
  color: #115E59;
}
.hero-verdict-ok .hero-verdict-dot {
  background: #10B981;
  box-shadow: 0 0 0 3px rgba(16, 185, 129, 0.18);
}
.hero-verdict-ok strong { color: #064E3B; }
.hero-verdict-warn {
  background: #FFFBEB;
  border: 1px solid #FDE68A;
  color: #92400E;
}
.hero-verdict-warn .hero-verdict-dot {
  background: #F59E0B;
  box-shadow: 0 0 0 3px rgba(245, 158, 11, 0.18);
}
.hero-verdict-warn strong { color: #78350F; }
.hero-verdict-danger {
  background: #FEF2F2;
  border: 1px solid #FECACA;
  color: #991B1B;
}
.hero-verdict-danger .hero-verdict-dot {
  background: #EF4444;
  box-shadow: 0 0 0 3px rgba(239, 68, 68, 0.18);
}
.hero-verdict-danger strong { color: #7F1D1D; }
.hero-verdict-info {
  background: #F8FAFC;
  border: 1px solid #E2E8F0;
  color: #334155;
}
.hero-verdict-info .hero-verdict-dot {
  background: #0D9488;
  box-shadow: 0 0 0 3px rgba(13, 148, 136, 0.16);
}
.hero-verdict-info strong { color: #0F172A; }
.sec-h2 {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 22px 0 12px;
  font-size: 18.5px;
  font-weight: 700;
  line-height: 1.35;
  letter-spacing: -0.015em;
  color: #0F172A;
  overflow-wrap: anywhere;
}
.sec-h2-divided {
  margin-top: 24px;
  padding-top: 16px;
  border-top: 1px solid #EFECE6;
}
.sec-bar {
  display: inline-block;
  width: 3.5px;
  height: 17px;
  border-radius: 2px;
  background: #0D9488;
  flex-shrink: 0;
}
.sec-h3 {
  margin: 16px 0 8px;
  font-size: 16.5px;
  font-weight: 600;
  line-height: 1.4;
  color: #1E293B;
  overflow-wrap: anywhere;
}
.sec-h4 {
  margin: 14px 0 6px;
  font-size: 15.5px;
  font-weight: 600;
  color: #334155;
  overflow-wrap: anywhere;
}
.para {
  margin: 0 0 12px;
  color: #334155;
  overflow-wrap: anywhere;
}
.para-rec {
  padding: 11px 14px;
  border-radius: 10px;
  background: #F0FDF9;
  border: 1px solid #CCFBF1;
  color: #064E3B;
}
strong {
  font-weight: 650;
  color: #0F172A;
}
em {
  font-style: italic;
  color: #334155;
}
del {
  text-decoration: line-through;
  color: #64748B;
}
code {
  font-family: "SF Mono", ui-monospace, Menlo, Monaco, Consolas, monospace;
  font-size: 0.87em;
  background: #F3F4F6;
  color: #0F172A;
  border: 1px solid #E2E8F0;
  border-radius: 5px;
  padding: 1px 6px;
  overflow-wrap: anywhere;
}
.link-text {
  color: #0F766E;
  font-weight: 500;
  text-decoration: underline;
  text-decoration-color: rgba(15, 118, 110, 0.35);
  text-underline-offset: 2px;
}
.callout {
  margin: 12px 0 16px;
  padding: 13px 16px 13px 18px;
  border-radius: 10px;
  background: #EFF6FF;
  border: 1px solid #DBEAFE;
  box-shadow: inset 3.5px 0 0 #2563EB;
  color: #1E293B;
}
.callout-hero {
  margin: 0 0 18px;
  padding: 13px 16px 13px 18px;
  border-radius: 10px;
  background: #F0FDF9;
  border: 1px solid #CCFBF1;
  box-shadow: inset 3.5px 0 0 #0D9488;
  color: #134E4A;
}
.callout p {
  margin: 0 0 6px;
  overflow-wrap: anywhere;
}
.callout p:last-child {
  margin-bottom: 0;
}
.callout-bullet {
  padding-left: 14px;
  position: relative;
}
.callout-bullet::before {
  content: "\2022";
  position: absolute;
  left: 0;
  color: #0D9488;
  font-weight: 700;
}
.kv-list {
  margin: 4px 0 6px;
  display: flex;
  flex-direction: column;
}
.kv-row {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 13px 0;
  border-top: 1px solid #F0EFE9;
}
.kv-row:first-child {
  border-top: none;
  padding-top: 4px;
}
.kv-row:last-child {
  padding-bottom: 4px;
}
.kv-dot {
  width: 9px;
  height: 9px;
  border-radius: 999px;
  margin-top: 8px;
  flex-shrink: 0;
}
.kv-dot-ok {
  background: #10B981;
  box-shadow: 0 0 0 3px rgba(16, 185, 129, 0.16);
}
.kv-dot-warn {
  background: #F59E0B;
  box-shadow: 0 0 0 3px rgba(245, 158, 11, 0.18);
}
.kv-dot-danger {
  background: #EF4444;
  box-shadow: 0 0 0 3px rgba(239, 68, 68, 0.18);
}
.kv-dot-info {
  background: #0D9488;
  box-shadow: 0 0 0 3px rgba(13, 148, 136, 0.15);
}
.kv-content {
  min-width: 0;
  flex: 1;
}
.kv-title {
  font-size: 18px;
  font-weight: 700;
  line-height: 1.36;
  letter-spacing: -0.012em;
  color: #0F172A;
  margin-bottom: 4px;
  overflow-wrap: anywhere;
}
.kv-desc {
  font-size: 16px;
  line-height: 1.6;
  color: #475569;
  overflow-wrap: anywhere;
}
.table-wrap {
  margin: 12px 0 16px;
  border: 1px solid #E5E4DE;
  border-radius: 10px;
  overflow: hidden;
  background: #FFFFFF;
}
table {
  width: 100%;
  border-collapse: collapse;
}
thead th {
  background: #F6F5F1;
  color: #475569;
  font-size: 14px;
  font-weight: 600;
  padding: 10px 12px;
  border-bottom: 1px solid #E5E4DE;
  text-align: left;
  overflow-wrap: anywhere;
}
tbody td {
  font-size: 15px;
  line-height: 1.5;
  color: #1E293B;
  padding: 10px 12px;
  border-bottom: 1px solid #F0EFEA;
  vertical-align: top;
  overflow-wrap: anywhere;
}
tbody tr:nth-child(even) td {
  background: #FCFCFA;
}
tbody tr:last-child td {
  border-bottom: none;
}
.align-left { text-align: left; }
.align-center { text-align: center; }
.align-right { text-align: right; }
.code-block {
  margin: 12px 0 16px;
  border: 1px solid #E2E8F0;
  border-radius: 10px;
  background: #F8FAFC;
  overflow: hidden;
}
.code-lang {
  padding: 5px 12px;
  font-family: "SF Mono", ui-monospace, Menlo, monospace;
  font-size: 12px;
  font-weight: 600;
  color: #64748B;
  background: #F1F5F9;
  border-bottom: 1px solid #E2E8F0;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}
.code-block pre {
  margin: 0;
  padding: 12px 14px;
  font-family: "SF Mono", ui-monospace, Menlo, Monaco, Consolas, monospace;
  font-size: 13.5px;
  line-height: 1.52;
  color: #1E293B;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.code-block pre code {
  background: transparent;
  border: none;
  padding: 0;
  font-size: inherit;
  color: inherit;
}
.divider {
  border: none;
  height: 1px;
  background: #ECEAE4;
  margin: 18px 0;
}
.brief-list {
  margin: 8px 0 14px;
  padding-left: 20px;
}
.brief-list > li {
  margin-bottom: 8px;
  color: #334155;
  overflow-wrap: anywhere;
}
.brief-list > li::marker {
  color: #0D9488;
  font-weight: 600;
}
.brief-sublist {
  margin: 6px 0 2px;
  padding-left: 18px;
  list-style-type: disc;
}
.brief-sublist > li {
  margin-bottom: 4px;
  font-size: 15px;
  color: #475569;
  overflow-wrap: anywhere;
}
.decision-list {
  margin: 10px 0 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.decision-card {
  padding: 13px 15px;
  border: 1px solid #E5E4DE;
  border-radius: 12px;
  background: #FDFDFB;
}
.decision-card-rec {
  border-color: #BDE7D5;
  background: #F7FCF9;
}
.decision-head {
  display: flex;
  align-items: baseline;
  gap: 9px;
  font-size: 16.5px;
  font-weight: 600;
  line-height: 1.45;
  color: #0F172A;
  overflow-wrap: anywhere;
}
.decision-num {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 22px;
  height: 22px;
  padding: 0 6px;
  border-radius: 999px;
  background: #0F172A;
  color: #FFFFFF;
  font-size: 12.5px;
  font-weight: 600;
  flex-shrink: 0;
}
.decision-options {
  margin-top: 9px;
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.option-row {
  padding: 8px 12px;
  border-radius: 9px;
  font-size: 15px;
  line-height: 1.5;
  background: #F7F6F2;
  border: 1px solid #ECEAE4;
  color: #334155;
  overflow-wrap: anywhere;
}
.option-rec {
  background: #F0FDF9;
  border: 1px solid #B7E8D4;
  color: #064E3B;
}
.rec-pill {
  display: inline-block;
  background: #ECFDF5;
  color: #047857;
  border: 1px solid #A7F3D0;
  border-radius: 999px;
  padding: 0 8px;
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.5;
  margin: 0 1px 0 5px;
  vertical-align: 1px;
}
.brief-footer {
  margin-top: 18px;
  padding-top: 12px;
  border-top: 1px solid #F0EFE9;
  display: flex;
  justify-content: space-between;
  align-items: center;
  font-size: 12.5px;
  color: #94A3B8;
  letter-spacing: 0.01em;
}
.brief-brand {
  font-weight: 600;
  color: #64748B;
}
"#;

fn today_utc_iso_date() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        u8::from(now.month()),
        now.day()
    )
}

fn skip_yaml_frontmatter(lines: &[&str]) -> usize {
    if lines.first().map(|l| l.trim()) != Some("---") {
        return 0;
    }
    for (idx, line) in lines.iter().enumerate().skip(1) {
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            return idx + 1;
        }
    }
    0
}

fn parse_atx_heading(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return None;
    }
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    (!title.is_empty()).then_some((hashes, title))
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let no_ws: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if no_ws.len() < 3 {
        return false;
    }
    let first = no_ws.as_bytes()[0];
    matches!(first, b'-' | b'*' | b'_') && no_ws.bytes().all(|b| b == first)
}

fn render_blockquote_inner(quote_lines: &[String], out: &mut String) {
    let mut para_buf: Vec<&str> = Vec::new();
    let flush_para = |buf: &mut Vec<&str>, out: &mut String| {
        if !buf.is_empty() {
            let joined = buf.join(" ");
            out.push_str("<p>");
            out.push_str(&render_inline_markdown(&joined));
            out.push_str("</p>");
            buf.clear();
        }
    };
    for raw in quote_lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            flush_para(&mut para_buf, out);
            continue;
        }
        if let Some(item) = strip_unordered_marker(trimmed).or_else(|| {
            trimmed
                .strip_prefix("• ")
                .or_else(|| trimmed.strip_prefix("•"))
                .map(str::trim)
        }) {
            flush_para(&mut para_buf, out);
            out.push_str("<p class=\"callout-bullet\">");
            out.push_str(&render_inline_markdown(item));
            out.push_str("</p>");
        } else {
            para_buf.push(trimmed);
        }
    }
    flush_para(&mut para_buf, out);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColAlign {
    Left,
    Center,
    Right,
}

struct ParsedTable {
    end_idx: usize,
    header: Vec<String>,
    aligns: Vec<ColAlign>,
    rows: Vec<Vec<String>>,
}

fn parse_gfm_table(lines: &[&str], start_idx: usize) -> Option<ParsedTable> {
    if start_idx + 1 >= lines.len() {
        return None;
    }
    let header = parse_pipe_row(lines[start_idx])?;
    if !is_delimiter_row(lines[start_idx + 1], header.len()) {
        return None;
    }
    let delim_cells = parse_pipe_row(lines[start_idx + 1])?;
    let aligns: Vec<ColAlign> = delim_cells
        .iter()
        .map(|cell| {
            let t = cell.trim();
            let left = t.starts_with(':');
            let right = t.ends_with(':') && t.len() > 1;
            match (left, right) {
                (true, true) => ColAlign::Center,
                (false, true) => ColAlign::Right,
                _ => ColAlign::Left,
            }
        })
        .collect();

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut j = start_idx + 2;
    while j < lines.len() {
        let candidate = lines[j];
        let trimmed = candidate.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with('>')
            || detect_fence_open(candidate).is_some()
        {
            break;
        }
        let Some(row) = parse_pipe_row(candidate) else {
            break;
        };
        rows.push(row);
        j += 1;
    }
    Some(ParsedTable {
        end_idx: j,
        header,
        aligns,
        rows,
    })
}

fn render_table_html(
    header: &[String],
    aligns: &[ColAlign],
    rows: &[Vec<String>],
    out: &mut String,
) {
    let col_count = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    out.push_str("<div class=\"table-wrap\" data-brief-block=\"1\"><table><thead><tr>");
    for col in 0..col_count {
        let align_cls = align_class(aligns.get(col).copied().unwrap_or(ColAlign::Left));
        let text = header.get(col).map(String::as_str).unwrap_or("");
        out.push_str(&format!("<th class=\"{align_cls}\">"));
        out.push_str(&render_table_cell_markdown(text));
        out.push_str("</th>");
    }
    out.push_str("</tr></thead><tbody>");
    for row in rows {
        out.push_str("<tr>");
        for col in 0..col_count {
            let align_cls = align_class(aligns.get(col).copied().unwrap_or(ColAlign::Left));
            let text = row.get(col).map(String::as_str).unwrap_or("");
            out.push_str(&format!("<td class=\"{align_cls}\">"));
            out.push_str(&render_table_cell_markdown(text));
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>\n");
}

fn align_class(align: ColAlign) -> &'static str {
    match align {
        ColAlign::Left => "align-left",
        ColAlign::Center => "align-center",
        ColAlign::Right => "align-right",
    }
}

/// Render a GFM table cell safely: splits literal `<br>`, `<br/>`, `<br />` outside inline
/// code spans into safe `<br>` elements while HTML-escaping every other character.
fn render_table_cell_markdown(cell: &str) -> String {
    let segments = split_safe_br_outside_code(cell);
    segments
        .into_iter()
        .map(|seg| render_inline_markdown(&seg))
        .collect::<Vec<_>>()
        .join("<br>")
}

fn split_safe_br_outside_code(s: &str) -> Vec<String> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut i = 0usize;
    let mut in_code = false;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_code = !in_code;
            cur.push('`');
            i += 1;
            continue;
        }
        if !in_code && bytes[i] == b'<' {
            if let Some(consumed) = match_literal_br(&bytes[i..]) {
                parts.push(std::mem::take(&mut cur));
                i += consumed;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        cur.push(ch);
        i += ch.len_utf8();
    }
    parts.push(cur);
    parts
}

fn match_literal_br(slice: &[u8]) -> Option<usize> {
    if slice.len() < 4 || slice[0] != b'<' {
        return None;
    }
    if !slice[1].eq_ignore_ascii_case(&b'b') || !slice[2].eq_ignore_ascii_case(&b'r') {
        return None;
    }
    let mut j = 3usize;
    while j < slice.len() && slice[j].is_ascii_whitespace() {
        j += 1;
    }
    if j < slice.len() && slice[j] == b'/' {
        j += 1;
        while j < slice.len() && slice[j].is_ascii_whitespace() {
            j += 1;
        }
    }
    (j < slice.len() && slice[j] == b'>').then_some(j + 1)
}

#[derive(Debug, Clone)]
struct ParsedListItem {
    num: Option<usize>,
    text: String,
    sub_items: Vec<String>,
}

fn parse_top_list_marker(line: &str) -> Option<(bool, Option<usize>, &str)> {
    let indent = leading_indent_cols(line);
    if indent > 1 {
        return None;
    }
    let trimmed = line.trim_start();
    if let Some((num, rest)) = strip_ordered_marker(trimmed) {
        return Some((true, Some(num), rest));
    }
    if let Some(rest) = strip_unordered_marker(trimmed) {
        return Some((false, None, rest));
    }
    None
}

fn parse_sub_list_marker(line: &str) -> Option<&str> {
    let indent = leading_indent_cols(line);
    if indent < 2 {
        return None;
    }
    let trimmed = line.trim_start();
    if let Some(rest) = strip_unordered_marker(trimmed) {
        return Some(rest);
    }
    if let Some((_, rest)) = strip_ordered_marker(trimmed) {
        return Some(rest);
    }
    None
}

fn leading_indent_cols(line: &str) -> usize {
    let mut cols = 0usize;
    for b in line.bytes() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4,
            _ => break,
        }
    }
    cols
}

fn strip_unordered_marker(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && matches!(bytes[0], b'-' | b'*' | b'+')
        && matches!(bytes[1], b' ' | b'\t')
    {
        Some(s[2..].trim_start())
    } else {
        None
    }
}

fn strip_ordered_marker(s: &str) -> Option<(usize, &str)> {
    let bytes = s.as_bytes();
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=6).contains(&digits)
        && bytes.len() >= digits + 2
        && matches!(bytes[digits], b'.' | b')')
        && matches!(bytes[digits + 1], b' ' | b'\t')
    {
        let num = s[..digits].parse::<usize>().ok()?;
        Some((num, s[digits + 2..].trim_start()))
    } else {
        None
    }
}

fn parse_list_block(lines: &[&str], start_idx: usize) -> (usize, bool, Vec<ParsedListItem>) {
    let Some((first_ordered, _, _)) = parse_top_list_marker(lines[start_idx]) else {
        return (start_idx, false, Vec::new());
    };
    let mut items: Vec<ParsedListItem> = Vec::new();
    let mut i = start_idx;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            // Allow a single blank line between list items of the same list kind.
            if i + 1 < lines.len() {
                if let Some((next_ordered, _, _)) = parse_top_list_marker(lines[i + 1]) {
                    if next_ordered == first_ordered {
                        i += 1;
                        continue;
                    }
                }
            }
            break;
        }
        if let Some((is_ordered, num, rest)) = parse_top_list_marker(line) {
            if is_ordered != first_ordered && !items.is_empty() {
                break;
            }
            items.push(ParsedListItem {
                num,
                text: rest.trim_end().to_string(),
                sub_items: Vec::new(),
            });
            i += 1;
            continue;
        }
        if let Some(sub_rest) = parse_sub_list_marker(line) {
            if let Some(last) = items.last_mut() {
                last.sub_items.push(sub_rest.trim_end().to_string());
                i += 1;
                continue;
            }
        }
        if leading_indent_cols(line) >= 2
            && detect_fence_open(line).is_none()
            && parse_atx_heading(line).is_none()
            && !trimmed.starts_with('>')
        {
            if let Some(last) = items.last_mut() {
                if let Some(last_sub) = last.sub_items.last_mut() {
                    last_sub.push(' ');
                    last_sub.push_str(trimmed);
                } else {
                    last.text.push(' ');
                    last.text.push_str(trimmed);
                }
                i += 1;
                continue;
            }
        }
        break;
    }

    (i, first_ordered, items)
}

fn contains_recommendation_marker(s: &str) -> bool {
    s.contains("（推荐）")
        || s.contains("(推荐)")
        || s.contains("(Recommended)")
        || s.contains("(recommended)")
        || s.contains("推荐选")
        || s.contains("全选 A")
        || s.contains("全选A")
}

fn is_decision_item(item: &ParsedListItem) -> bool {
    contains_recommendation_marker(&item.text)
        || item
            .sub_items
            .iter()
            .any(|s| contains_recommendation_marker(s))
}

fn classify_status_tone(text: &str) -> &'static str {
    let lower = text.to_ascii_lowercase();
    // Neutralize negated error phrases ("零 5xx", "零告警", "无报错", "0 errors", "照常")
    // before checking danger/warn keywords so healthy summaries never flash red.
    let scrubbed = [
        "零 5xx",
        "零5xx",
        "0 5xx",
        "零告警",
        "无告警",
        "0 告警",
        "告警照常",
        "告警与早晚报照常",
        "零报错",
        "无报错",
        "0 报错",
        "零故障",
        "无故障",
        "零异常",
        "无异常",
        "零失败",
        "无失败",
        "0 errors",
        "zero errors",
        "no errors",
        "0 failures",
        "zero failures",
    ]
    .iter()
    .fold(lower, |acc, pat| acc.replace(pat, ""));

    if [
        "失败",
        "报错",
        "告警",
        "异常",
        "故障",
        "中断",
        "不可合入",
        "阻断",
        "p0",
        "p1",
        "outage",
        "failed",
        "error",
        "blocked",
        "critical",
    ]
    .iter()
    .any(|kw| scrubbed.contains(kw))
    {
        return "danger";
    }
    if [
        "只差", "待", "需", "卡", "注意", "冲突", "风险", "警告", "等待", "pending", "waiting",
        "todo", "action", "warn", "risk",
    ]
    .iter()
    .any(|kw| scrubbed.contains(kw))
    {
        return "warn";
    }
    if [
        "清零",
        "搞定",
        "全绿",
        "完成",
        "已就绪",
        "已上线",
        "通过",
        "恢复",
        "正常",
        "已关闭",
        "clean",
        "done",
        "pass",
        "ready",
        "shipped",
        "fixed",
        "green",
        "healthy",
    ]
    .iter()
    .any(|kw| scrubbed.contains(kw))
    {
        return "ok";
    }
    "info"
}

fn classify_kv_tone(topic: &str, _detail: &str) -> &'static str {
    // Classify strictly from the item topic/headline so calm prose mentioning words like
    // "高危告警照常" in the description never false-triggers a red alert dot.
    classify_status_tone(topic)
}

/// Detect structured `**Topic**：Detail` or `Topic：Detail` bullet items so brief cards
/// render scannable two-tier rows (bold title + soft secondary body) instead of flat walls.
fn split_topic_detail(text: &str) -> Option<(String, String)> {
    let trimmed = text.trim();
    // Pattern 1: Bold lead `**Topic**：Detail`, `**Topic**: Detail`, `**Topic：** Detail`.
    if let Some(after_open) = trimmed.strip_prefix("**") {
        if let Some(close_rel) = find_closing_delim(after_open, "**") {
            if close_rel > 0 {
                let raw_topic = after_open[..close_rel].trim();
                let after_close = after_open[close_rel + 2..].trim_start();
                let (topic_clean, detail_opt) = if let Some(stripped) = raw_topic
                    .strip_suffix('：')
                    .or_else(|| raw_topic.strip_suffix(':'))
                {
                    (stripped.trim(), Some(after_close))
                } else if let Some(rest) = after_close
                    .strip_prefix('：')
                    .or_else(|| after_close.strip_prefix(": "))
                    .or_else(|| after_close.strip_prefix(':'))
                {
                    (raw_topic, Some(rest.trim_start()))
                } else {
                    (raw_topic, None)
                };
                if let Some(detail) = detail_opt {
                    let topic_vis = strip_inline_md_markers(topic_clean).chars().count();
                    if (1..=36).contains(&topic_vis) && !detail.is_empty() {
                        return Some((topic_clean.to_string(), detail.to_string()));
                    }
                }
            }
        }
    }

    // Pattern 2: Plain `Topic：Detail` or `Topic: Detail` (outside inline code).
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    let mut in_code = false;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if !in_code {
            let rest = &trimmed[i..];
            let sep_len = if rest.starts_with('：') {
                Some('：'.len_utf8())
            } else if rest.starts_with(": ") {
                Some(2)
            } else {
                None
            };
            if let Some(slen) = sep_len {
                let topic = trimmed[..i].trim();
                let detail = trimmed[i + slen..].trim();
                let topic_vis = strip_inline_md_markers(topic);
                let topic_chars = topic_vis.chars().count();
                if (2..=24).contains(&topic_chars)
                    && !topic_vis.contains(['。', '！', '？', '\n'])
                    && detail.chars().count() >= 6
                {
                    return Some((topic.to_string(), detail.to_string()));
                }
                break;
            }
        }
        let ch = trimmed[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    None
}

fn render_list_html(ordered: bool, items: &[ParsedListItem], out: &mut String) {
    let has_decisions = items.iter().any(is_decision_item);
    if has_decisions {
        out.push_str("<div class=\"decision-list\">\n");
        for (idx, item) in items.iter().enumerate() {
            let head_rec = contains_recommendation_marker(&item.text);
            let card_cls = if head_rec && item.sub_items.is_empty() {
                "decision-card decision-card-rec"
            } else {
                "decision-card"
            };
            out.push_str(&format!(
                "<div class=\"{card_cls}\" data-brief-block=\"1\"><div class=\"decision-head\">"
            ));
            if ordered {
                let n = item.num.unwrap_or(idx + 1);
                out.push_str(&format!("<span class=\"decision-num\">{n}</span>"));
            }
            out.push_str("<span>");
            out.push_str(&render_inline_markdown(&item.text));
            out.push_str("</span></div>");
            if !item.sub_items.is_empty() {
                out.push_str("<div class=\"decision-options\">");
                for sub in &item.sub_items {
                    let opt_cls = if contains_recommendation_marker(sub) {
                        "option-row option-rec"
                    } else {
                        "option-row"
                    };
                    out.push_str(&format!("<div class=\"{opt_cls}\">"));
                    out.push_str(&render_inline_markdown(sub));
                    out.push_str("</div>");
                }
                out.push_str("</div>");
            }
            out.push_str("</div>\n");
        }
        out.push_str("</div>\n");
        return;
    }

    // Upgrade structured `**Topic**：Detail` lists (>= 2 items, majority structured) into
    // scannable two-tier rows with semantic accent dots and subtle hairline dividers.
    let parsed_kv: Vec<Option<(String, String)>> = items
        .iter()
        .map(|it| split_topic_detail(&it.text))
        .collect();
    let kv_matches = parsed_kv.iter().filter(|p| p.is_some()).count();
    if items.len() >= 2 && kv_matches >= 2 && kv_matches.saturating_mul(2) >= items.len() {
        out.push_str("<div class=\"kv-list\">\n");
        for (item, kv) in items.iter().zip(parsed_kv) {
            let (tone, title_html, desc_html) = if let Some((topic, detail)) = kv {
                let tone = classify_kv_tone(&topic, &detail);
                (
                    tone,
                    Some(render_inline_markdown(&topic)),
                    render_inline_markdown(&detail),
                )
            } else {
                ("info", None, render_inline_markdown(&item.text))
            };
            out.push_str(&format!(
                "<div class=\"kv-row\" data-brief-block=\"1\"><span class=\"kv-dot kv-dot-{tone}\"></span><div class=\"kv-content\">"
            ));
            if let Some(t_html) = title_html {
                out.push_str("<div class=\"kv-title\">");
                out.push_str(&t_html);
                out.push_str("</div>");
            }
            out.push_str("<div class=\"kv-desc\">");
            out.push_str(&desc_html);
            out.push_str("</div>");
            if !item.sub_items.is_empty() {
                out.push_str("<ul class=\"brief-sublist\">");
                for sub in &item.sub_items {
                    out.push_str("<li>");
                    out.push_str(&render_inline_markdown(sub));
                    out.push_str("</li>");
                }
                out.push_str("</ul>");
            }
            out.push_str("</div></div>\n");
        }
        out.push_str("</div>\n");
        return;
    }

    let tag = if ordered { "ol" } else { "ul" };
    out.push_str(&format!(
        "<{tag} class=\"brief-list\" data-brief-block=\"1\">"
    ));
    for item in items {
        out.push_str("<li>");
        out.push_str(&render_inline_markdown(&item.text));
        if !item.sub_items.is_empty() {
            out.push_str("<ul class=\"brief-sublist\">");
            for sub in &item.sub_items {
                out.push_str("<li>");
                out.push_str(&render_inline_markdown(sub));
                out.push_str("</li>");
            }
            out.push_str("</ul>");
        }
        out.push_str("</li>");
    }
    out.push_str(&format!("</{tag}>\n"));
}

/// Escape raw HTML metacharacters so untrusted text can never inject HTML/JS.
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Pure-Rust inline Markdown formatter with 100% XSS-safe escaping:
/// handles inline `` `code` ``, `[label](https://...)`, `**bold**`, `~~strike~~`, `*italic*`,
/// and smart emerald pills for recommendation markers.
fn render_inline_markdown(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 16);
    let mut i = 0usize;

    while i < bytes.len() {
        // 1. Inline code span (`...`): escape verbatim without further inline formatting.
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let rest = &input[i + tick_len..];
            let needle = "`".repeat(tick_len);
            if let Some(close_rel) = rest.find(&needle) {
                let code_content = &rest[..close_rel];
                out.push_str("<code>");
                out.push_str(&escape_html(code_content.trim()));
                out.push_str("</code>");
                i += tick_len + close_rel + tick_len;
                continue;
            }
        }

        // 2. Markdown link `[label](url)` — allow ONLY `https://` or `http://`, render clean styled label.
        if bytes[i] == b'[' {
            if let Some((label, url, consumed)) = parse_markdown_link(&input[i..]) {
                let clean_url = url.trim();
                if clean_url.starts_with("https://") || clean_url.starts_with("http://") {
                    out.push_str("<span class=\"link-text\">");
                    out.push_str(&render_inline_markdown(label));
                    out.push_str("</span>");
                    i += consumed;
                    continue;
                }
            }
        }

        // 3. Bold `**...**`.
        if input[i..].starts_with("**") {
            if let Some(close_rel) = find_closing_delim(&input[i + 2..], "**") {
                if close_rel > 0 {
                    out.push_str("<strong>");
                    out.push_str(&render_inline_markdown(&input[i + 2..i + 2 + close_rel]));
                    out.push_str("</strong>");
                    i += 2 + close_rel + 2;
                    continue;
                }
            }
        }

        // 4. Strikethrough `~~...~~`.
        if input[i..].starts_with("~~") {
            if let Some(close_rel) = find_closing_delim(&input[i + 2..], "~~") {
                if close_rel > 0 {
                    out.push_str("<del>");
                    out.push_str(&render_inline_markdown(&input[i + 2..i + 2 + close_rel]));
                    out.push_str("</del>");
                    i += 2 + close_rel + 2;
                    continue;
                }
            }
        }

        // 5. Italic `*...*` (single asterisk, not followed by space or `*`).
        if bytes[i] == b'*'
            && !input[i..].starts_with("**")
            && input[i + 1..]
                .chars()
                .next()
                .is_some_and(|c| !c.is_whitespace())
        {
            if let Some(close_rel) = find_single_asterisk_close(&input[i + 1..]) {
                if close_rel > 0 {
                    out.push_str("<em>");
                    out.push_str(&render_inline_markdown(&input[i + 1..i + 1 + close_rel]));
                    out.push_str("</em>");
                    i += 1 + close_rel + 1;
                    continue;
                }
            }
        }

        // 6. Recommendation pill highlights (`（推荐）`, `(推荐)`, `(Recommended)`, `推荐选`, `全选 A`).
        if let Some((pill_label, consumed)) = match_recommendation_pill(&input[i..]) {
            out.push_str("<span class=\"rec-pill\">");
            out.push_str(pill_label);
            out.push_str("</span>");
            i += consumed;
            continue;
        }

        // 7. Plain character -> HTML-escape.
        let ch = input[i..].chars().next().unwrap();
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
        i += ch.len_utf8();
    }

    out
}

fn match_recommendation_pill(rest: &str) -> Option<(&'static str, usize)> {
    const PATTERNS: &[(&str, &str)] = &[
        ("（推荐）", "推荐"),
        ("(推荐)", "推荐"),
        ("(Recommended)", "Recommended"),
        ("(recommended)", "Recommended"),
        ("推荐选", "推荐选"),
        ("全选 A", "全选 A"),
        ("全选A", "全选 A"),
    ];
    for &(pat, label) in PATTERNS {
        if rest.starts_with(pat) {
            return Some((label, pat.len()));
        }
    }
    None
}

fn parse_markdown_link(s: &str) -> Option<(&str, &str, usize)> {
    if !s.starts_with('[') {
        return None;
    }
    let close_bracket = s[1..].find(']')? + 1;
    let label = &s[1..close_bracket];
    if label.is_empty() {
        return None;
    }
    let after_bracket = &s[close_bracket + 1..];
    if !after_bracket.starts_with('(') {
        return None;
    }
    let close_paren = after_bracket[1..].find(')')? + 1;
    let url = &after_bracket[1..close_paren];
    let total = close_bracket + 1 + close_paren + 1;
    Some((label, url, total))
}

fn find_closing_delim(s: &str, delim: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut in_code = false;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if !in_code && s[i..].starts_with(delim) {
            return Some(i);
        }
        let ch = s[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    None
}

fn find_single_asterisk_close(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut in_code = false;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if !in_code && bytes[i] == b'*' {
            let next_is_star = bytes.get(i + 1) == Some(&b'*');
            let prev_is_ws = i > 0 && s[..i].chars().next_back().is_some_and(char::is_whitespace);
            if !next_is_star && !prev_is_ws {
                return Some(i);
            }
            if next_is_star {
                i += 2;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    None
}

// ============================================================================
// Part B: Headless Chrome CDP 2x Retina PNG Renderer (Pure Rust)
// ============================================================================

/// Discover an executable Chrome/Chromium binary safely.
///
/// Precedence:
/// 1. Explicit `CC_MOSS_CHROME_BIN` env override (fail-closed if set to an empty or
///    non-executable path).
/// 2. Standalone `chrome-headless-shell` (via `PATH`, Playwright, Puppeteer, or `cc-moss`
///    cache directories). On macOS, preferring standalone `chrome-headless-shell` over
///    `/Applications/*.app` completely avoids `kTCCServiceSystemPolicyAppBundles`
///    ("App Management") prompts caused when a background daemon spawns a full `.app`
///    bundle whose startup touches its own bundle or notification helpers.
/// 3. Fallback to system browser binaries (`/Applications/*.app` on macOS, `PATH`
///    `google-chrome` / `chromium` binaries).
pub fn find_chrome_binary() -> Result<PathBuf, String> {
    let raw_env = std::env::var_os(CHROME_BIN_ENV);
    let path_env = std::env::var_os("PATH");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let pw_env = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").map(PathBuf::from);
    let pup_env = std::env::var_os("PUPPETEER_CACHE_DIR").map(PathBuf::from);
    let xdg_cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);

    let (pw_roots, pup_roots, moss_roots) = default_headless_shell_roots(
        home.as_deref(),
        pw_env.as_deref(),
        pup_env.as_deref(),
        xdg_cache.as_deref(),
    );

    discover_chrome_binary(
        raw_env.as_deref(),
        path_env.as_deref(),
        &pw_roots,
        &pup_roots,
        &moss_roots,
        MACOS_BROWSER_CANDIDATES,
    )
}

const MACOS_BROWSER_CANDIDATES: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
];

fn default_headless_shell_roots(
    home: Option<&Path>,
    pw_env: Option<&Path>,
    pup_env: Option<&Path>,
    xdg_cache: Option<&Path>,
) -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
    let mut pw_roots = Vec::new();
    if let Some(p) = pw_env {
        let s = p.to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() && trimmed != "0" {
            pw_roots.push(PathBuf::from(trimmed));
        }
    }
    if let Some(h) = home {
        if cfg!(target_os = "macos") {
            pw_roots.push(h.join("Library/Caches/ms-playwright"));
        }
        if let Some(xdg) = xdg_cache.filter(|p| !p.as_os_str().is_empty()) {
            pw_roots.push(xdg.join("ms-playwright"));
        }
        pw_roots.push(h.join(".cache/ms-playwright"));
    }

    let mut pup_roots = Vec::new();
    if let Some(p) = pup_env.filter(|p| !p.as_os_str().is_empty()) {
        pup_roots.push(p.to_path_buf());
    }
    if let Some(h) = home {
        pup_roots.push(h.join(".cache/puppeteer"));
    }

    let mut moss_roots = Vec::new();
    if let Some(h) = home {
        if cfg!(target_os = "macos") {
            moss_roots.push(h.join("Library/Caches/cc-moss/chrome-headless-shell"));
        }
        if let Some(xdg) = xdg_cache.filter(|p| !p.as_os_str().is_empty()) {
            moss_roots.push(xdg.join("cc-moss/chrome-headless-shell"));
        }
        moss_roots.push(h.join(".cache/cc-moss/chrome-headless-shell"));
        moss_roots.push(h.join(".local/bin"));
    }
    if cfg!(target_os = "macos") {
        moss_roots.push(PathBuf::from("/opt/homebrew/bin"));
        moss_roots.push(PathBuf::from("/usr/local/bin"));
    }

    (pw_roots, pup_roots, moss_roots)
}

fn discover_chrome_binary(
    raw_env: Option<&std::ffi::OsStr>,
    path_env: Option<&std::ffi::OsStr>,
    playwright_roots: &[PathBuf],
    puppeteer_roots: &[PathBuf],
    moss_roots: &[PathBuf],
    macos_candidates: &[&str],
) -> Result<PathBuf, String> {
    if let Some(env_val) = raw_env {
        let candidate = PathBuf::from(env_val.to_string_lossy().trim());
        if !candidate.as_os_str().is_empty() && is_executable_file(&candidate) {
            return Ok(candidate);
        }
        return Err(format!(
            "chrome_unavailable: {CHROME_BIN_ENV}={:?} is not an executable file",
            env_val
        ));
    }

    // 1. Prefer standalone `chrome-headless-shell` in PATH.
    if let Some(path_os) = path_env {
        for dir in std::env::split_paths(path_os) {
            let candidate = dir.join("chrome-headless-shell");
            if is_executable_file(&candidate) {
                return Ok(candidate);
            }
        }
    }

    // 2. Prefer standalone `chrome-headless-shell` in dedicated cc-moss / Playwright / Puppeteer caches.
    if let Some(bin) = find_in_moss_headless_roots(moss_roots) {
        return Ok(bin);
    }
    if let Some(bin) = find_in_playwright_roots(playwright_roots) {
        return Ok(bin);
    }
    if let Some(bin) = find_in_puppeteer_roots(puppeteer_roots) {
        return Ok(bin);
    }

    // 3. Fallback to system browser app bundles / PATH binaries.
    for path_str in macos_candidates {
        let p = Path::new(path_str);
        if is_executable_file(p) {
            return Ok(p.to_path_buf());
        }
    }

    if let Some(path_os) = path_env {
        for dir in std::env::split_paths(path_os) {
            for bin in [
                "google-chrome",
                "google-chrome-stable",
                "chromium",
                "chromium-browser",
            ] {
                let candidate = dir.join(bin);
                if is_executable_file(&candidate) {
                    return Ok(candidate);
                }
            }
        }
    }

    Err("chrome_unavailable: no Chrome or Chromium binary found".to_string())
}

fn headless_shell_rel_paths() -> &'static [&'static str] {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        &[
            "chrome-headless-shell-mac-arm64/chrome-headless-shell",
            "chrome-headless-shell-mac-x64/chrome-headless-shell",
            "chrome-mac/headless_shell",
        ]
    }
    #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
    {
        &[
            "chrome-headless-shell-mac-x64/chrome-headless-shell",
            "chrome-headless-shell-mac-arm64/chrome-headless-shell",
            "chrome-mac/headless_shell",
        ]
    }
    #[cfg(not(target_os = "macos"))]
    {
        &[
            "chrome-headless-shell-linux64/chrome-headless-shell",
            "chrome-headless-shell-linux-arm64/chrome-headless-shell",
            "chrome-linux/headless_shell",
        ]
    }
}

fn parse_numeric_version_key(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}

fn find_in_moss_headless_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    let rels = headless_shell_rel_paths();
    for root in roots {
        let direct = root.join("chrome-headless-shell");
        if is_executable_file(&direct) {
            return Some(direct);
        }
        for rel in rels {
            let candidate = root.join(rel);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_in_playwright_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    let rels = headless_shell_rel_paths();
    let mut candidates: Vec<(Vec<u64>, PathBuf)> = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if !name.starts_with("chromium_headless_shell-") {
                continue;
            }
            let dir = entry.path();
            for rel in rels {
                let bin = dir.join(rel);
                if is_executable_file(&bin) {
                    candidates.push((parse_numeric_version_key(name), bin));
                    break;
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    candidates.into_iter().next().map(|(_, path)| path)
}

fn find_in_puppeteer_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    let rels = headless_shell_rel_paths();
    let mut candidates: Vec<(Vec<u64>, PathBuf)> = Vec::new();
    for root in roots {
        let base = root.join("chrome-headless-shell");
        let Ok(entries) = std::fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            let dir = entry.path();
            for rel in rels {
                let bin = dir.join(rel);
                if is_executable_file(&bin) {
                    candidates.push((parse_numeric_version_key(name), bin));
                    break;
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    candidates.into_iter().next().map(|(_, path)| path)
}

fn is_executable_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
}

/// Compile Markdown into editorial HTML in an isolated private temp directory and render
/// 2× Retina PNG page(s) via headless Chrome CDP.
pub fn render_markdown_to_png_pages(
    title: &str,
    markdown: &str,
    options: RenderOptions,
) -> Result<Vec<Vec<u8>>, String> {
    render_markdown_to_png_pages_with_author(title, markdown, options, None)
}

/// Compile Markdown signed with the local Moss agent's own display name and render
/// 2× Retina PNG page(s) via headless Chrome CDP.
pub fn render_markdown_to_png_pages_with_author(
    title: &str,
    markdown: &str,
    options: RenderOptions,
    author: Option<&str>,
) -> Result<Vec<Vec<u8>>, String> {
    // Fail fast before creating temp files when Chrome is unavailable.
    let _ = find_chrome_binary()?;
    let html = render_markdown_to_editorial_html_with_author(title, markdown, author);
    let tmp_dir = TempDirGuard::create("cc-moss-brief")?;
    let html_path = tmp_dir.path().join("brief.html");
    std::fs::write(&html_path, html.as_bytes())
        .map_err(|e| format!("failed to write temporary visual brief HTML: {e}"))?;
    render_html_to_png_pages(&html_path, options)
}

/// Render a local HTML file into 1 or more 2× Retina PNG pages using headless Chrome CDP.
pub fn render_html_to_png_pages(
    html_path: &Path,
    options: RenderOptions,
) -> Result<Vec<Vec<u8>>, String> {
    let chrome_bin = find_chrome_binary()?;
    let canon_html = std::fs::canonicalize(html_path)
        .map_err(|e| format!("cannot canonicalize HTML path {}: {e}", html_path.display()))?;
    let meta = std::fs::metadata(&canon_html)
        .map_err(|e| format!("cannot stat HTML path {}: {e}", canon_html.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(format!(
            "HTML source is not a non-empty regular file: {}",
            canon_html.display()
        ));
    }

    let file_url = path_to_file_url(&canon_html);
    let width = options.width.clamp(320, 2400);
    let scale = if options.scale.is_finite() && options.scale >= 1.0 && options.scale <= 3.0 {
        options.scale
    } else {
        DEFAULT_DEVICE_SCALE
    };
    let max_pages = options.max_pages.clamp(1, 8);

    let profile_dir = TempDirGuard::create("cc-moss-chrome")?;
    let args = chrome_headless_args(profile_dir.path(), width);
    let mut child = Command::new(&chrome_bin)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!(
                "failed to spawn headless Chrome ({}): {e}",
                chrome_bin.display()
            )
        })?;

    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "failed to capture Chrome stderr pipe".to_string())?;
    let _chrome_guard = ChromeChildGuard::new(child);

    let browser_ws_url = wait_for_devtools_ws_url(stderr, CHROME_STARTUP_TIMEOUT)?;
    let mut cdp = CdpClient::connect(&browser_ws_url)?;

    let create_res = cdp.call(
        None,
        "Target.createTarget",
        json!({
            "url": "about:blank",
        }),
    )?;
    let target_id = create_res
        .get("targetId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "CDP Target.createTarget missing targetId".to_string())?
        .to_string();

    let attach_res = cdp.call(
        None,
        "Target.attachToTarget",
        json!({
            "targetId": target_id,
            "flatten": true,
        }),
    )?;
    let session_id = attach_res
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "CDP Target.attachToTarget missing sessionId".to_string())?
        .to_string();

    cdp.call(Some(&session_id), "Page.enable", json!({}))?;
    // CRITICAL: Keep the initial measurement viewport short (100px) so Chromium's
    // `documentElement.scrollHeight` never inflates short visual briefs with blank
    // bottom whitespace (setting height=1000 floored every short card to 1000px!).
    cdp.call(
        Some(&session_id),
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": width,
            "height": 100,
            "deviceScaleFactor": scale,
            "mobile": false,
        }),
    )?;

    cdp.call(
        Some(&session_id),
        "Page.navigate",
        json!({ "url": file_url }),
    )?;
    cdp.wait_for_event(&session_id, "Page.loadEventFired", CDP_IO_TIMEOUT)?;

    // Wait for document fonts (bounded at 1.5s) and layout settle.
    let _ = cdp.call(
        Some(&session_id),
        "Runtime.evaluate",
        json!({
            "expression": "Promise.race([document.fonts ? document.fonts.ready : Promise.resolve(), new Promise(r => setTimeout(r, 1500))]).then(() => true)",
            "awaitPromise": true,
            "returnByValue": true,
        }),
    );
    let settle_ms = match options.mode {
        RenderMode::VisualBrief => 150,
        RenderMode::HtmlPreview => 450,
    };
    std::thread::sleep(Duration::from_millis(settle_ms));

    let metrics_res = cdp.call(
        Some(&session_id),
        "Runtime.evaluate",
        json!({
            "expression": MEASURE_LAYOUT_JS,
            "returnByValue": true,
        }),
    )?;
    let metrics_val = metrics_res
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null);
    let measured_height = metrics_val
        .get("height")
        .and_then(Value::as_u64)
        .map(|h| h.clamp(120, 20_000) as u32)
        .unwrap_or(600);
    let breaks: Vec<u32> = metrics_val
        .get("breaks")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_u64)
                .filter_map(|v| u32::try_from(v).ok())
                .collect()
        })
        .unwrap_or_default();

    let slices = plan_page_slices(measured_height, &breaks, options.mode, max_pages);

    // Update viewport metrics to match measured height (capped at 1800px) at target 2× DPR.
    cdp.call(
        Some(&session_id),
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": width,
            "height": measured_height.min(1800),
            "deviceScaleFactor": scale,
            "mobile": false,
        }),
    )?;

    let mut png_pages: Vec<Vec<u8>> = Vec::with_capacity(slices.len());
    for (slice_y, slice_h) in slices {
        let shot = cdp.call(
            Some(&session_id),
            "Page.captureScreenshot",
            json!({
                "format": "png",
                "captureBeyondViewport": true,
                "clip": {
                    "x": 0,
                    "y": slice_y,
                    "width": width,
                    "height": slice_h,
                    "scale": 1.0,
                }
            }),
        )?;
        let b64 = shot
            .get("data")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "CDP Page.captureScreenshot returned empty data".to_string())?;
        let bytes = decode_base64(b64)
            .map_err(|e| format!("failed to decode Chrome PNG screenshot base64: {e}"))?;
        if png_dimensions(&bytes).is_none() {
            return Err("Chrome screenshot output failed PNG magic/IHDR validation".to_string());
        }
        png_pages.push(bytes);
    }

    let _ = cdp.call(None, "Browser.close", json!({}));
    cdp.close();
    Ok(png_pages)
}

/// Build the headless Chrome CLI argv for isolated, zero-UI, zero-Keychain rendering.
///
/// CRITICAL (macOS): `--use-mock-keychain` and `--password-store=basic` are mandatory so
/// Chrome never triggers a macOS Keychain modal ("A keychain cannot be found to store 'Chrome.'"),
/// especially when running under an isolated or temporary `HOME`.
fn chrome_headless_args(profile_dir: &Path, width: u32) -> Vec<String> {
    vec![
        "--headless=new".to_string(),
        "--remote-debugging-port=0".to_string(),
        format!("--user-data-dir={}", profile_dir.display()),
        "--use-mock-keychain".to_string(),
        "--password-store=basic".to_string(),
        "--disable-gpu".to_string(),
        "--hide-scrollbars".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-extensions".to_string(),
        "--disable-default-apps".to_string(),
        "--disable-notifications".to_string(),
        "--disable-crash-reporter".to_string(),
        "--disable-breakpad".to_string(),
        "--disable-domain-reliability".to_string(),
        "--no-pings".to_string(),
        "--disable-background-networking".to_string(),
        "--disable-component-update".to_string(),
        "--disable-background-timer-throttling".to_string(),
        "--disable-renderer-backgrounding".to_string(),
        "--disable-ipc-flooding-protection".to_string(),
        "--no-service-autorun".to_string(),
        "--disable-client-side-phishing-detection".to_string(),
        "--disable-sync".to_string(),
        "--metrics-recording-only".to_string(),
        "--mute-audio".to_string(),
        format!("--window-size={width},100"),
        "about:blank".to_string(),
    ]
}

const MEASURE_LAYOUT_JS: &str = r#"(() => {
  const shell = document.querySelector('.brief-shell');
  const card = document.querySelector('.brief-card');
  let height;
  if (shell && card) {
    const shellRect = shell.getBoundingClientRect();
    const cardRect = card.getBoundingClientRect();
    const padBottom = parseFloat(getComputedStyle(shell).paddingBottom) || 14;
    height = Math.ceil(Math.max(shellRect.bottom, cardRect.bottom + padBottom));
  } else {
    const doc = document.documentElement;
    const body = document.body;
    height = Math.ceil(Math.max(
      doc ? doc.scrollHeight : 0,
      body ? body.scrollHeight : 0
    ));
  }
  const breaks = new Set();
  const els = document.querySelectorAll('[data-brief-block], section, article, h1, h2, h3, table, tr, pre, blockquote, hr, .decision-card, .kv-row, .callout, .table-wrap');
  for (const el of els) {
    const r = el.getBoundingClientRect();
    if (r.height > 4 && r.top > 40) {
      breaks.add(Math.floor(r.top - 8));
    }
  }
  return { height, breaks: Array.from(breaks).sort((a, b) => a - b) };
})()"#;

/// Plan `(y, height)` logical CSS-pixel capture slices for a document.
fn plan_page_slices(
    total_height: u32,
    breaks: &[u32],
    mode: RenderMode,
    max_pages: usize,
) -> Vec<(u32, u32)> {
    let total = total_height.max(120);
    if mode == RenderMode::HtmlPreview {
        return vec![(0, total.min(HTML_PREVIEW_MAX_HEIGHT))];
    }
    if total <= SINGLE_PAGE_MAX_HEIGHT || max_pages <= 1 {
        return vec![(0, total.min(SINGLE_PAGE_MAX_HEIGHT.max(total)))];
    }

    let mut slices = Vec::new();
    let mut cur_y = 0u32;
    for page_idx in 0..max_pages {
        if cur_y >= total {
            break;
        }
        let remaining = total.saturating_sub(cur_y);
        let is_last = page_idx + 1 == max_pages;
        if is_last || remaining <= MULTI_PAGE_MAX_SLICE_HEIGHT {
            let h = remaining.min(SINGLE_PAGE_MAX_HEIGHT);
            slices.push((cur_y, h));
            break;
        }

        let pages_left = (max_pages - page_idx) as u32;
        let ideal_target = remaining.div_ceil(pages_left).clamp(
            MULTI_PAGE_MIN_SLICE_HEIGHT + 160,
            MULTI_PAGE_MAX_SLICE_HEIGHT,
        );
        let min_cut = cur_y.saturating_add(MULTI_PAGE_MIN_SLICE_HEIGHT);
        let max_cut = cur_y.saturating_add(MULTI_PAGE_MAX_SLICE_HEIGHT);
        let ideal_cut = cur_y.saturating_add(ideal_target);

        // Pick the safe DOM break closest to `ideal_cut` within `[min_cut, max_cut]`.
        let chosen_cut = breaks
            .iter()
            .copied()
            .filter(|&b| b >= min_cut && b <= max_cut && b < total)
            .min_by_key(|&b| b.abs_diff(ideal_cut))
            .unwrap_or(max_cut.min(total));

        let slice_h = chosen_cut.saturating_sub(cur_y).max(120);
        slices.push((cur_y, slice_h));
        cur_y = cur_y.saturating_add(slice_h);
    }

    if slices.is_empty() {
        slices.push((0, total.min(SINGLE_PAGE_MAX_HEIGHT)));
    }
    slices
}

fn path_to_file_url(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::from("file://");
    for b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn wait_for_devtools_ws_url(
    stderr: std::process::ChildStderr,
    timeout: Duration,
) -> Result<String, String> {
    let (tx, rx) = mpsc::channel::<Option<String>>();
    std::thread::spawn(move || {
        let reader = BufReader::new(stderr);
        for line in reader.lines() {
            match line {
                Ok(l) => {
                    if tx.send(Some(l)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
    });

    let deadline = Instant::now() + timeout;
    let mut last_lines: Vec<String> = Vec::new();
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "timed out after {}s waiting for headless Chrome DevTools URL (stderr: {})",
                timeout.as_secs(),
                last_lines.join(" | ")
            ));
        }
        match rx.recv_timeout(deadline.saturating_duration_since(now)) {
            Ok(Some(line)) => {
                if let Some(url) = extract_devtools_ws_url(&line) {
                    return Ok(url);
                }
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if last_lines.len() >= 4 {
                        last_lines.remove(0);
                    }
                    last_lines.push(trimmed.chars().take(160).collect());
                }
            }
            Ok(None) => {
                return Err(format!(
                    "headless Chrome exited before reporting DevTools URL (stderr: {})",
                    last_lines.join(" | ")
                ));
            }
            Err(_) => {
                return Err(format!(
                    "timed out waiting for headless Chrome DevTools URL (stderr: {})",
                    last_lines.join(" | ")
                ));
            }
        }
    }
}

fn extract_devtools_ws_url(line: &str) -> Option<String> {
    let marker = "DevTools listening on ";
    let idx = line.find(marker)?;
    let url = line[idx + marker.len()..].split_whitespace().next()?.trim();
    if url.starts_with("ws://127.0.0.1:") || url.starts_with("ws://[::1]:") {
        Some(url.to_string())
    } else {
        None
    }
}

struct CdpClient {
    ws: WebSocket<TcpStream>,
    next_id: u64,
}

impl CdpClient {
    fn connect(ws_url: &str) -> Result<Self, String> {
        let after_scheme = ws_url
            .strip_prefix("ws://")
            .ok_or_else(|| format!("unexpected DevTools WS URL: {ws_url}"))?;
        let authority = after_scheme.split('/').next().unwrap_or(after_scheme);
        let addr: SocketAddr = authority
            .parse()
            .map_err(|e| format!("invalid DevTools loopback address `{authority}`: {e}"))?;
        if !addr.ip().is_loopback() {
            return Err(format!(
                "refusing non-loopback DevTools address `{authority}`"
            ));
        }

        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
            .map_err(|e| format!("failed to connect to Chrome DevTools {addr}: {e}"))?;
        let _ = stream.set_read_timeout(Some(CDP_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(CDP_IO_TIMEOUT));

        let cfg = WebSocketConfig {
            max_message_size: Some(CDP_MAX_WS_BYTES),
            max_frame_size: Some(CDP_MAX_WS_BYTES),
            ..Default::default()
        };

        let (ws, _resp) = tungstenite::client::client_with_config(ws_url, stream, Some(cfg))
            .map_err(|e| format!("Chrome DevTools WebSocket handshake failed: {e}"))?;
        Ok(Self { ws, next_id: 1 })
    }

    fn call(
        &mut self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let mut payload = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        if let Some(sid) = session_id {
            payload["sessionId"] = json!(sid);
        }
        self.ws
            .send(Message::Text(payload.to_string()))
            .map_err(|e| format!("CDP send `{method}` failed: {e}"))?;

        let deadline = Instant::now() + CDP_IO_TIMEOUT;
        loop {
            if Instant::now() >= deadline {
                return Err(format!("CDP `{method}` timed out"));
            }
            match self.ws.read() {
                Ok(Message::Text(text)) => {
                    let Ok(val) = serde_json::from_str::<Value>(&text) else {
                        continue;
                    };
                    if val.get("id").and_then(Value::as_u64) == Some(id) {
                        if let Some(err) = val.get("error") {
                            return Err(format!("CDP `{method}` error: {err}"));
                        }
                        return Ok(val.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Ok(Message::Ping(data)) => {
                    let _ = self.ws.send(Message::Pong(data));
                }
                Ok(Message::Close(_)) => {
                    return Err(format!(
                        "CDP connection closed while waiting for `{method}`"
                    ));
                }
                Ok(_) => {}
                Err(e) => return Err(format!("CDP read failed during `{method}`: {e}")),
            }
        }
    }

    fn wait_for_event(
        &mut self,
        session_id: &str,
        method: &str,
        timeout: Duration,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            if Instant::now() >= deadline {
                return Err(format!("CDP timed out waiting for `{method}`"));
            }
            match self.ws.read() {
                Ok(Message::Text(text)) => {
                    let Ok(val) = serde_json::from_str::<Value>(&text) else {
                        continue;
                    };
                    let matches_method = val.get("method").and_then(Value::as_str) == Some(method);
                    let matches_session =
                        val.get("sessionId").and_then(Value::as_str) == Some(session_id);
                    if matches_method && matches_session {
                        return Ok(());
                    }
                }
                Ok(Message::Ping(data)) => {
                    let _ = self.ws.send(Message::Pong(data));
                }
                Ok(Message::Close(_)) => {
                    return Err(format!("CDP connection closed waiting for `{method}`"));
                }
                Ok(_) => {}
                Err(e) => return Err(format!("CDP read failed waiting for `{method}`: {e}")),
            }
        }
    }

    fn close(mut self) {
        let _ = self.ws.close(None);
    }
}

struct ChromeChildGuard {
    child: Option<Child>,
}

impl ChromeChildGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }
}

impl Drop for ChromeChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create(prefix: &str) -> Result<Self, String> {
        let name = format!("{prefix}-{}-{}", std::process::id(), ulid::Ulid::generate());
        let path = std::env::temp_dir().join(name);
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| format!("failed to create temp dir {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Pure-Rust RFC 4648 base64 decoder (ignores ASCII whitespace).
pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf = [0u8; 4];
    let mut len = 0usize;
    let mut seen_pad = false;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            seen_pad = true;
            buf[len] = 0xFF;
            len += 1;
        } else {
            if seen_pad {
                return Err("non-padding byte after base64 padding");
            }
            let val = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err("invalid base64 character"),
            };
            buf[len] = val;
            len += 1;
        }
        if len == 4 {
            if buf[0] == 0xFF || buf[1] == 0xFF {
                return Err("invalid base64 padding position");
            }
            out.push((buf[0] << 2) | (buf[1] >> 4));
            if buf[2] != 0xFF {
                out.push((buf[1] << 4) | (buf[2] >> 2));
                if buf[3] != 0xFF {
                    out.push((buf[2] << 6) | buf[3]);
                }
            } else if buf[3] != 0xFF {
                return Err("malformed base64 double padding");
            }
            len = 0;
        }
    }
    if len != 0 {
        return Err("truncated base64 quantum");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editorial_html_escapes_xss_and_enforces_strict_csp() {
        let md = "\
# <script>alert(1)</script> Security Brief

> Verdict: keep `<img src=x onerror=alert(2)>` escaped, and visit [Safe Docs](https://example.com/docs) vs [Evil](javascript:alert(3)).

| Payload | Notes |
| --- | --- |
| `<svg onload=alert(4)>` | raw <b>html</b> must stay text |

<iframe src=\"https://evil.example\"></iframe>
";
        let html = render_markdown_to_editorial_html("<b>Title</b>", md);
        assert!(
            html.contains(
                "content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:;\""
            ),
            "strict CSP meta tag missing"
        );
        assert!(!html.contains("<script>"), "raw <script> leaked: {html}");
        assert!(!html.contains("<iframe"), "raw <iframe> leaked: {html}");
        assert!(!html.contains("<img"), "raw <img> tag leaked: {html}");
        assert!(!html.contains("<svg"), "raw <svg> tag leaked: {html}");
        assert!(
            !html.contains("href="),
            "editorial brief must never emit raw href attributes: {html}"
        );
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("<code>&lt;img src=x onerror=alert(2)&gt;</code>"));
        assert!(html.contains("<code>&lt;svg onload=alert(4)&gt;</code>"));
        assert!(html.contains("&lt;iframe src=&quot;https://evil.example&quot;&gt;"));
        assert!(html.contains("<span class=\"link-text\">Safe Docs</span>"));
        assert!(!html.contains("https://example.com/docs"));
        assert!(html.contains("Moss &middot; Brief"));
        let signed =
            render_markdown_to_editorial_html_with_author("Signed", "Hello", Some("Agent<script>"));
        assert!(
            signed.contains("Agent&lt;script&gt; &middot; Brief"),
            "{signed}"
        );
    }

    #[test]
    fn editorial_html_renders_hero_callout_tables_decision_cards_nested_lists_and_code() {
        let md = "\
# Delivery Upgrade Plan

> **Verdict**: Ship Plan A Visual Brief PNG as the default for Markdown reports.

## Key Metrics
| Surface | Before | After |
| :--- | :---: | ---: |
| iPhone Slack | Clipped MD | 2x Retina PNG |
| Mac Desktop | Plain file<br>preview | Executive Card |

## Decisions
1. **Default `.md` Delivery**
   - **A（推荐）**: Editorial 2x Retina PNG with graceful Canvas fallback
   - **B**: Native Slack Canvas only
2. **HTML Preview**
   - **A (Recommended)**: Auto-capture hero PNG when `--preview` is omitted
   - **B**: Upload `.html` alone

## Implementation Notes
- Uses pure Rust CDP over `tungstenite`
  - Zero new Cargo dependencies
  - Isolated temp profile cleaned on drop

```rust
let opts = RenderOptions::visual_brief();
```
";
        let html = render_markdown_to_editorial_html("Delivery Upgrade Plan", md);
        assert!(html.contains("class=\"callout callout-hero\""), "{html}");
        assert!(html.contains("class=\"table-wrap\""), "{html}");
        assert!(html.contains("class=\"align-center\""), "{html}");
        assert!(html.contains("class=\"align-right\""), "{html}");
        assert!(html.contains("Plain file<br>preview"), "{html}");
        assert!(html.contains("class=\"decision-card\""), "{html}");
        assert!(html.contains("class=\"option-row option-rec\""), "{html}");
        assert!(
            html.contains("<span class=\"rec-pill\">推荐</span>"),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"rec-pill\">Recommended</span>"),
            "{html}"
        );
        assert!(html.contains("class=\"brief-sublist\""), "{html}");
        assert!(html.contains("class=\"code-lang\">rust</div>"), "{html}");
        assert!(html.contains("let opts = RenderOptions::visual_brief();"));
        // Avoid duplicating H1 when markdown already starts with `# ...`.
        assert_eq!(html.matches("<h1 ").count(), 1, "{html}");
    }

    #[test]
    fn base64_decoder_handles_standard_vectors_whitespace_and_errors() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("Zg==").unwrap(), b"f");
        assert_eq!(decode_base64("Zm8=").unwrap(), b"fo");
        assert_eq!(decode_base64("Zm9v").unwrap(), b"foo");
        assert_eq!(decode_base64("Zm9v YmFy\n").unwrap(), b"foobar");
        assert_eq!(decode_base64("iVBORw0KGgo=").unwrap(), b"\x89PNG\r\n\x1a\n");
        assert!(decode_base64("abc").is_err());
        assert!(decode_base64("a*bc").is_err());
        assert!(decode_base64("====").is_err());
    }

    #[test]
    fn page_slicer_handles_single_page_multi_page_snapping_and_html_preview() {
        // Short brief -> 1 exact full-height page.
        assert_eq!(
            plan_page_slices(1240, &[300, 650, 980], RenderMode::VisualBrief, 4),
            vec![(0, 1240)]
        );
        // Tall brief -> snaps cleanly to safe DOM block breaks without cutting mid-row.
        let slices = plan_page_slices(
            3200,
            &[400, 920, 1380, 1620, 2100, 2650, 3050],
            RenderMode::VisualBrief,
            4,
        );
        assert!(slices.len() >= 2 && slices.len() <= 4, "{slices:?}");
        assert_eq!(slices[0].0, 0);
        // First cut should land on one of our safe breaks in [580..=1500].
        assert!(
            [920u32, 1380].contains(&slices[0].1),
            "expected cut on safe DOM break, got {:?}",
            slices
        );
        // Contiguous coverage from 0 to 3200.
        let end_y: u32 = slices.iter().map(|(_, h)| *h).sum();
        assert_eq!(end_y, 3200, "{slices:?}");

        // HtmlPreview caps to crisp top showcase viewport (<= 1600px, single page).
        assert_eq!(
            plan_page_slices(4200, &[800, 1500], RenderMode::HtmlPreview, 4),
            vec![(0, HTML_PREVIEW_MAX_HEIGHT)]
        );
    }

    #[test]
    fn chrome_launch_args_forbid_macos_keychain_prompts() {
        let args = chrome_headless_args(Path::new("/tmp/test-chrome-profile"), 780);
        for required in [
            "--headless=new",
            "--use-mock-keychain",
            "--password-store=basic",
            "--disable-component-update",
            "--disable-notifications",
            "--disable-default-apps",
            "--disable-crash-reporter",
            "--disable-breakpad",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--disable-ipc-flooding-protection",
            "--no-service-autorun",
            "--disable-client-side-phishing-detection",
        ] {
            assert!(
                args.iter().any(|a| a == required),
                "headless Chrome argv missing mandatory flag `{required}`: {args:?}"
            );
        }
    }

    #[test]
    fn discover_chrome_binary_prefers_newest_headless_shell_over_app_bundles() {
        let tmp = TempDirGuard::create("cc-moss-chrome-disc").unwrap();
        let make_exec = |p: &Path| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };

        let rel = headless_shell_rel_paths()[0];
        let pw_root = tmp.path().join("ms-playwright");
        let pw_old = pw_root.join("chromium_headless_shell-999").join(rel);
        let pw_new = pw_root.join("chromium_headless_shell-1255").join(rel);
        make_exec(&pw_old);
        make_exec(&pw_new);

        let fake_app = tmp.path().join("Applications/Google Chrome");
        make_exec(&fake_app);
        let fake_app_str = fake_app.to_string_lossy().into_owned();

        // Playwright newest numeric revision (1255 > 999) beats /Applications fallback.
        let picked = discover_chrome_binary(
            None,
            None,
            std::slice::from_ref(&pw_root),
            &[],
            &[],
            &[fake_app_str.as_str()],
        )
        .unwrap();
        assert_eq!(picked, pw_new);

        // Puppeteer cache picks highest semver when Playwright cache is absent.
        let pup_root = tmp.path().join("puppeteer");
        let pup_old = pup_root
            .join("chrome-headless-shell/mac_arm-120.0.6099.109")
            .join(rel);
        let pup_new = pup_root
            .join("chrome-headless-shell/mac_arm-135.0.7049.42")
            .join(rel);
        make_exec(&pup_old);
        make_exec(&pup_new);
        let picked_pup =
            discover_chrome_binary(None, None, &[], &[pup_root], &[], &[fake_app_str.as_str()])
                .unwrap();
        assert_eq!(picked_pup, pup_new);

        // Explicit PATH chrome-headless-shell beats cache dirs.
        let path_dir = tmp.path().join("bin");
        let path_shell = path_dir.join("chrome-headless-shell");
        make_exec(&path_shell);
        let picked_path = discover_chrome_binary(
            None,
            Some(path_dir.as_os_str()),
            std::slice::from_ref(&pw_root),
            &[],
            &[],
            &[fake_app_str.as_str()],
        )
        .unwrap();
        assert_eq!(picked_path, path_shell);

        // Explicit env override still wins and fails closed when invalid.
        let picked_env = discover_chrome_binary(
            Some(fake_app.as_os_str()),
            Some(path_dir.as_os_str()),
            std::slice::from_ref(&pw_root),
            &[],
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(picked_env, fake_app);

        let err = discover_chrome_binary(
            Some(std::ffi::OsStr::new("/nonexistent/chrome")),
            Some(path_dir.as_os_str()),
            &[pw_root],
            &[],
            &[],
            &[fake_app_str.as_str()],
        )
        .unwrap_err();
        assert!(err.starts_with("chrome_unavailable:"), "{err}");

        // Falls back to app bundle when no headless-shell exists.
        let picked_fallback =
            discover_chrome_binary(None, None, &[], &[], &[], &[fake_app_str.as_str()]).unwrap();
        assert_eq!(picked_fallback, fake_app);
    }

    #[test]
    fn chrome_html_to_png_smoke_test_when_installed() {
        // Skip gracefully on CI hosts without Chrome/Chromium installed.
        if find_chrome_binary().is_err() {
            return;
        }
        let md = "\
# Executive Smoke Brief

> **Conclusion**: Headless Chrome 2x Retina rendering verified cleanly.

| Check | Status |
| --- | --- |
| Width | 780px @ 2x = 1560px |
| CSP | Strict zero-network |

## Approval
1. **Ship Plan A**
   - **A（推荐）**: Enable Visual Brief PNG default
   - **B**: Keep text-only fallback
";
        let pages = render_markdown_to_png_pages(
            "Executive Smoke Brief",
            md,
            RenderOptions::visual_brief(),
        )
        .expect("Chrome headless render should succeed on hosts with Chrome installed");
        assert_eq!(pages.len(), 1, "short brief should produce 1 PNG page");
        let (w, h) = png_dimensions(&pages[0]).expect("valid PNG magic and IHDR dimensions");
        assert_eq!(
            w,
            DEFAULT_VIEWPORT_WIDTH * 2,
            "expected 2x Retina width ({}px), got {w}x{h}",
            DEFAULT_VIEWPORT_WIDTH * 2
        );
        assert!(
            (400..=SINGLE_PAGE_MAX_HEIGHT * 2).contains(&h),
            "unexpected 2x Retina height: {w}x{h}"
        );
    }

    #[test]
    fn editorial_html_promotes_opening_lead_and_renders_structured_kv_rows_tightly() {
        let sample_md = "\
周五收尾和 Stage Clean 全绿搞定了，线上累计 **213.2h+** 零 5xx：
- **安全漏洞 100% 清零**：Alex 刚把 `#2471` (`acme-support`) 修完上线并开了 Dependabot 关单，全组织 6 大仓目前 0 已知漏洞。
- **`#2383` 只差最后一把钥匙**：Alex 已上线 `acme-support#1`，留言说共享密钥私下发你了；我侧 `#274` 已就绪，你收到后同步过来随时合入联调。
- **Stage Clean**：6 个本地仓全部干净对齐最新 `main`，临时 worktree、已合分支与残留文件均已清零。
- **看门狗周末已降频**：常规巡检改为每 3 小时一轮（省 83% 额度，下周一恢复），统计窗拉宽到 3.5 小时确保零盲区，安全核查、高危告警与早晚报照常；明天 `#2424` 08:30 和 15:45 两个节点按计划执行。";

        // Generic fallback title ("详细回复") is replaced by auto-promoted opening headline + verdict.
        let html = render_markdown_to_editorial_html("详细回复", sample_md);
        assert!(
            !html.contains("详细回复"),
            "generic title must be promoted: {html}"
        );
        assert!(html.contains("<h1 class=\"doc-title\""), "{html}");
        assert!(html.contains("周五收尾和 Stage Clean 全绿搞定了"), "{html}");
        assert!(
            html.contains("class=\"hero-verdict hero-verdict-ok\""),
            "{html}"
        );
        assert!(html.contains("<strong>213.2h+</strong>"), "{html}");
        assert!(html.contains("class=\"kv-list\""), "{html}");
        assert!(html.contains("class=\"kv-dot kv-dot-ok\""), "{html}");
        assert!(html.contains("class=\"kv-dot kv-dot-warn\""), "{html}");
        assert!(html.contains("class=\"kv-dot kv-dot-info\""), "{html}");

        if find_chrome_binary().is_ok() {
            let pages = render_markdown_to_png_pages("", sample_md, RenderOptions::visual_brief())
                .expect("Chrome render of short structured brief must succeed");
            assert_eq!(pages.len(), 1);
            let (w, h) = png_dimensions(&pages[0]).expect("valid PNG dimensions");
            assert_eq!(w, DEFAULT_VIEWPORT_WIDTH * 2, "got {w}x{h}");
            // Short 4-row card must tightly fit content — NEVER inflated to 1000px * 2 = 2000px!
            assert!(
                h < 1700,
                "short card height should tightly crop without blank bottom (got {w}x{h})"
            );
        }
    }
}
