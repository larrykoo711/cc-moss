//! Slack Canvas Markdown AST sanitizer (T2.2).
//!
//! Normalizes Markdown before `canvases.create` so Slack's Canvas parser does not
//! reject documents with `canvas_editing_failed`:
//! - Downgrades unsupported `h4–h6` headings (`####`..`######`) to `###`.
//! - Flattens nested lists inside blockquotes (`> - ...`, `> > 1. ...`) to plain
//!   blockquote bullets (`> • ...`).
//! - Guards Markdown tables against Slack Canvas's 300-cell cap by converting
//!   oversized tables (`rows * cols > 300`) into fenced ` ```text ` blocks.
//! - Preserves fenced code blocks verbatim while detecting ` ```mermaid ` blocks.
//! - Applies [`crate::slack::policy::sanitize_outbound`] (secret redaction + broadcast
//!   mention neutralization) and enforces the 1 MiB UTF-8 byte cap.

use crate::slack::policy::sanitize_outbound;

/// Slack Canvas maximum Markdown payload size (1 MiB).
pub const CANVAS_MAX_BYTES: usize = 1024 * 1024;

/// Slack Canvas maximum total table cells (`rows * cols`) before falling back to code fence.
pub const CANVAS_MAX_TABLE_CELLS: usize = 300;

/// Suffix appended when Canvas Markdown exceeds [`CANVAS_MAX_BYTES`].
const TRUNCATION_NOTICE: &str = "\n\n… (truncated to fit Slack Canvas 1 MiB limit)";

/// Maximum fence marker run length (backticks or tildes) recognized as a fence delimiter.
const MAX_FENCE_MARKER_LEN: usize = 16;

/// Maximum info-string characters after opening backticks/tildes.
const MAX_FENCE_INFO_CHARS: usize = 64;

/// Maximum leading whitespace characters before a recognized fenced code block opener.
const MAX_FENCE_INDENT_CHARS: usize = 8;

/// Maximum leading spaces allowed before a closing code fence (CommonMark §4.5).
const MAX_FENCE_CLOSE_INDENT_SPACES: usize = 3;

/// Result of [`sanitize_canvas_markdown`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasSanitized {
    pub markdown: String,
    pub downgraded_headings: usize,
    pub converted_tables: usize,
    pub flattened_quotes: usize,
    pub has_mermaid: bool,
    pub truncated: bool,
}

/// Sanitize raw Markdown for Slack `canvases.create`.
pub fn sanitize_canvas_markdown(raw: &str) -> CanvasSanitized {
    let normalized = raw.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());

    let mut in_fence: Option<(char, usize)> = None;
    let mut prev_was_blockquote = false;
    let mut downgraded_headings = 0usize;
    let mut converted_tables = 0usize;
    let mut flattened_quotes = 0usize;
    let mut has_mermaid = false;

    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];

        if let Some((ch, min_len)) = in_fence {
            out.push(line.to_string());
            if is_fence_close(line, ch, min_len) {
                in_fence = None;
            }
            i += 1;
            continue;
        }

        if let Some((ch, len, info)) = detect_fence_open(line) {
            if prev_was_blockquote && out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            prev_was_blockquote = false;
            in_fence = Some((ch, len));
            let lang = info.split_whitespace().next().unwrap_or("");
            if lang.eq_ignore_ascii_case("mermaid") {
                has_mermaid = true;
                // Slack `canvases.create` rejects unknown `mermaid` fence info strings with
                // `canvas_creation_failed`; strip the language tag in the Canvas copy so the
                // document still renders natively as a clean Canvas code block.
                let indent_len = line.len() - line.trim_start().len();
                let marker = ch.to_string().repeat(len);
                out.push(format!("{}{marker}", &line[..indent_len]));
            } else {
                out.push(line.to_string());
            }
            i += 1;
            continue;
        }

        // Check for a GFM pipe table starting at line `i`.
        if let Some((end_idx, row_count, col_count)) = scan_pipe_table(&lines, i) {
            if out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            let total_cells = row_count.saturating_mul(col_count);
            if total_cells > CANVAS_MAX_TABLE_CELLS {
                let table_slice = &lines[i..end_idx];
                let fence = safe_backtick_fence(table_slice);
                out.push(format!("{fence}text"));
                for table_line in table_slice {
                    out.push((*table_line).to_string());
                }
                out.push(fence);
                converted_tables += 1;
            } else {
                for (offset, table_line) in lines[i..end_idx].iter().enumerate() {
                    if offset == 1 {
                        out.push(normalize_table_delimiter_row(table_line));
                    } else {
                        out.push(replace_html_br_tags(table_line, "; "));
                    }
                }
            }
            if end_idx < lines.len() && !lines[end_idx].trim().is_empty() {
                out.push(String::new());
            }
            prev_was_blockquote = false;
            i = end_idx;
            continue;
        }

        let cur_is_blockquote = line.trim_start().starts_with('>');
        if cur_is_blockquote {
            if !prev_was_blockquote && out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            prev_was_blockquote = true;
        } else if line.trim().is_empty() {
            prev_was_blockquote = false;
        } else {
            if prev_was_blockquote && out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            prev_was_blockquote = false;
        }

        // Downgrade h4–h6 headings (`#### `, `##### `, `###### `) -> `### `.
        if let Some(downgraded) = try_downgrade_heading(line) {
            out.push(replace_html_br_tags(&downgraded, " "));
            downgraded_headings += 1;
            i += 1;
            continue;
        }

        // Flatten nested lists inside blockquotes (`> - ...`, `> > 1. ...`) -> `> • ...`.
        if let Some(flattened) = try_flatten_blockquote_list(line) {
            out.push(replace_html_br_tags(&flattened, " "));
            flattened_quotes += 1;
            i += 1;
            continue;
        }

        out.push(replace_html_br_tags(line, "\n"));
        i += 1;
    }

    let mut markdown = sanitize_outbound(&out.join("\n"));
    let mut truncated = false;
    if markdown.len() > CANVAS_MAX_BYTES {
        let mut cut = CANVAS_MAX_BYTES.saturating_sub(TRUNCATION_NOTICE.len());
        let suffix = loop {
            while cut > 0 && !markdown.is_char_boundary(cut) {
                cut -= 1;
            }
            let close_fence = match open_fence_at_end(&markdown[..cut]) {
                Some((ch, len)) => {
                    let marker = ch.to_string().repeat(len);
                    if markdown[..cut].ends_with('\n') {
                        marker
                    } else {
                        format!("\n{marker}")
                    }
                }
                None => String::new(),
            };
            let needed = close_fence.len() + TRUNCATION_NOTICE.len();
            if cut + needed <= CANVAS_MAX_BYTES {
                break format!("{close_fence}{TRUNCATION_NOTICE}");
            }
            let next_cut = CANVAS_MAX_BYTES.saturating_sub(needed);
            if next_cut >= cut {
                cut = cut.saturating_sub(1);
            } else {
                cut = next_cut;
            }
        };
        markdown.truncate(cut);
        markdown.push_str(&suffix);
        debug_assert!(markdown.len() <= CANVAS_MAX_BYTES);
        truncated = true;
    }

    CanvasSanitized {
        markdown,
        downgraded_headings,
        converted_tables,
        flattened_quotes,
        has_mermaid,
        truncated,
    }
}

/// Replace raw HTML `<br>`, `<br/>`, `<br />` tags (case-insensitive) outside
/// inline code spans so Slack's strict Canvas Markdown parser does not reject
/// documents with `canvas_creation_failed`.
fn replace_html_br_tags(line: &str, replacement: &str) -> String {
    if !line.contains('<') {
        return line.to_string();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    let mut in_inline_code = false;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            out.push('`');
            i += 1;
            continue;
        }
        if !in_inline_code && bytes[i] == b'<' {
            if let Some(end_rel) = match_html_br_at(&bytes[i..]) {
                out.push_str(replacement);
                i += end_rel;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Match `<br>`, `<br/>`, `<br />` (case-insensitive) at the start of `slice`,
/// returning the byte length consumed on match.
fn match_html_br_at(slice: &[u8]) -> Option<usize> {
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
    if j < slice.len() && slice[j] == b'>' {
        Some(j + 1)
    } else {
        None
    }
}

/// Detect whether `line` opens a fenced code block (3..=16 backticks or tildes).
/// Returns `(marker_char, marker_len, trimmed_info_string)`.
pub(crate) fn detect_fence_open(line: &str) -> Option<(char, usize, &str)> {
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
    let info = trimmed[len..].trim();
    if info.chars().count() > MAX_FENCE_INFO_CHARS {
        return None;
    }
    if first == '`' && info.contains('`') {
        return None;
    }
    Some((first, len, info))
}

/// Check whether `line` closes a fenced code block opened with `(ch, min_len)`.
///
/// Per CommonMark §4.5, a closing fence may be indented by at most 3 spaces (never a tab or
/// 4+ spaces) and may only be followed by optional trailing spaces/tabs.
pub(crate) fn is_fence_close(line: &str, ch: char, min_len: usize) -> bool {
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > MAX_FENCE_CLOSE_INDENT_SPACES {
        return false;
    }
    let after_indent = &line[leading_spaces..];
    if !after_indent.starts_with(ch) {
        return false;
    }
    let marker_len = after_indent.bytes().take_while(|&b| b == ch as u8).count();
    if marker_len < min_len {
        return false;
    }
    after_indent[marker_len..]
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

fn open_fence_at_end(text: &str) -> Option<(char, usize)> {
    let mut in_fence: Option<(char, usize)> = None;
    for line in text.split('\n') {
        if let Some((ch, min_len)) = in_fence {
            if is_fence_close(line, ch, min_len) {
                in_fence = None;
            }
        } else if let Some((ch, len, _)) = detect_fence_open(line) {
            in_fence = Some((ch, len));
        }
    }
    in_fence
}

/// Parse a GFM Markdown pipe-table row, honoring escaped `\|` inside cells.
pub(crate) fn parse_pipe_row(line: &str) -> Option<Vec<String>> {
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
pub(crate) fn is_delimiter_row(line: &str, expected_cols: usize) -> bool {
    let Some(cells) = parse_pipe_row(line) else {
        return false;
    };
    if cells.len() != expected_cols {
        return false;
    }
    cells.iter().all(|cell| {
        let stripped_left = cell.strip_prefix(':').unwrap_or(cell);
        let core = stripped_left.strip_suffix(':').unwrap_or(stripped_left);
        !core.is_empty() && core.bytes().all(|b| b == b'-')
    })
}

/// Normalize a GFM pipe-table divider row (`|---|---|` -> `| --- | --- |`)
/// while preserving `:---`, `---:`, and `:---:` alignment markers cleanly so Slack's
/// strict Canvas Markdown parser never rejects compact divider syntax.
fn normalize_table_delimiter_row(line: &str) -> String {
    let Some(cells) = parse_pipe_row(line) else {
        return line.to_string();
    };
    let normalized: Vec<String> = cells
        .into_iter()
        .map(|cell| {
            let trimmed = cell.trim();
            let left = trimmed.starts_with(':');
            let right = trimmed.ends_with(':') && trimmed.len() > 1;
            match (left, right) {
                (true, true) => ":---:".to_string(),
                (true, false) => ":---".to_string(),
                (false, true) => "---:".to_string(),
                (false, false) => "---".to_string(),
            }
        })
        .collect();
    format!("| {} |", normalized.join(" | "))
}

/// Scan a GFM pipe table starting at `start_idx`.
/// Returns `Some((end_idx_exclusive, row_count_including_header, max_col_count))`.
fn scan_pipe_table(lines: &[&str], start_idx: usize) -> Option<(usize, usize, usize)> {
    if start_idx + 1 >= lines.len() {
        return None;
    }
    let header = parse_pipe_row(lines[start_idx])?;
    if !is_delimiter_row(lines[start_idx + 1], header.len()) {
        return None;
    }

    let mut max_cols = header.len();
    let mut data_rows = 0usize;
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
        max_cols = max_cols.max(row.len());
        data_rows += 1;
        j += 1;
    }

    Some((j, 1 + data_rows, max_cols))
}

fn try_downgrade_heading(line: &str) -> Option<String> {
    let mut rest = line.trim_start();
    let mut quote_depth = 0usize;
    while let Some(after_gt) = rest.strip_prefix('>') {
        quote_depth += 1;
        rest = after_gt.trim_start_matches([' ', '\t']);
    }
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if !(4..=6).contains(&hashes) {
        return None;
    }
    let after_hashes = &rest[hashes..];
    if !after_hashes.is_empty() && !after_hashes.starts_with(' ') && !after_hashes.starts_with('\t')
    {
        return None;
    }
    let title = after_hashes.trim_start();
    let heading = if title.is_empty() {
        "###".to_string()
    } else {
        format!("### {title}")
    };
    if quote_depth == 0 {
        Some(heading)
    } else {
        let prefix = vec![">"; quote_depth].join(" ");
        Some(format!("{prefix} {heading}"))
    }
}

fn try_flatten_blockquote_list(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('>') {
        return None;
    }
    let mut rest = trimmed;
    let mut depth = 0usize;
    while let Some(after_gt) = rest.strip_prefix('>') {
        depth += 1;
        rest = after_gt.trim_start_matches([' ', '\t']);
    }
    if depth == 0 {
        return None;
    }
    let item = strip_list_marker(rest)?;
    if item.is_empty() {
        Some("> •".to_string())
    } else {
        Some(format!("> • {item}"))
    }
}

fn strip_list_marker(s: &str) -> Option<&str> {
    // Unordered list marker: `- `, `* `, `+ ` (or tab).
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && matches!(bytes[0], b'-' | b'*' | b'+')
        && matches!(bytes[1], b' ' | b'\t')
    {
        return Some(s[2..].trim_start());
    }

    // Ordered list marker: `1. `, `12. `, `1) ` (up to 9 digits).
    let digit_count = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digit_count)
        && bytes.len() >= digit_count + 2
        && matches!(bytes[digit_count], b'.' | b')')
        && matches!(bytes[digit_count + 1], b' ' | b'\t')
    {
        return Some(s[digit_count + 2..].trim_start());
    }

    None
}

/// Return a backtick fence delimiter guaranteed not to collide with any backtick run in `lines`.
fn safe_backtick_fence(lines: &[&str]) -> String {
    let mut max_run = 0usize;
    for line in lines {
        let mut run = 0usize;
        for b in line.bytes() {
            if b == b'`' {
                run += 1;
                max_run = max_run.max(run);
            } else {
                run = 0;
            }
        }
    }
    let len = (max_run + 1).max(3);
    "`".repeat(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_h4_nested_blockquote_lists_and_large_tables() {
        let mut md = String::from(
            "# Report\n\
             ## Summary\n\
             ### Keep H3\n\
             #### Deep Heading 4\n\
             ##### Deep Heading 5\n\
             ###### Deep Heading 6\n\
             \n\
             > Plain blockquote stays intact.\n\
             > - Top quote bullet\n\
             >   * Nested quote bullet\n\
             > + Plus quote bullet\n\
             > 1. Ordered quote item\n\
             > > - Double nested quote list\n\
             \n\
             | Col A | Col B | Col C |\n\
             | --- | --- | --- |\n",
        );
        // 1 header + 100 data rows = 101 rows * 3 cols = 303 cells (> 300).
        for row in 1..=100 {
            md.push_str(&format!("| r{row}a | r{row}b | r{row}c |\n"));
        }

        let res = sanitize_canvas_markdown(&md);
        assert_eq!(res.downgraded_headings, 3);
        assert_eq!(res.flattened_quotes, 5);
        assert_eq!(res.converted_tables, 1);
        assert!(!res.has_mermaid);
        assert!(!res.truncated);

        assert!(res.markdown.contains("### Keep H3"));
        assert!(res.markdown.contains("### Deep Heading 4"));
        assert!(res.markdown.contains("### Deep Heading 5"));
        assert!(res.markdown.contains("### Deep Heading 6"));
        assert!(
            !res.markdown.contains("#### "),
            "h4 must not remain in sanitized canvas markdown:\n{}",
            res.markdown
        );
        assert!(!res.markdown.contains("##### "));
        assert!(!res.markdown.contains("###### "));

        assert!(res.markdown.contains("> Plain blockquote stays intact."));
        assert!(res.markdown.contains("> • Top quote bullet"));
        assert!(res.markdown.contains("> • Nested quote bullet"));
        assert!(res.markdown.contains("> • Plus quote bullet"));
        assert!(res.markdown.contains("> • Ordered quote item"));
        assert!(res.markdown.contains("> • Double nested quote list"));
        assert!(!res.markdown.contains("> - "));
        assert!(!res.markdown.contains("> > - "));

        assert!(
            res.markdown
                .contains("```text\n| Col A | Col B | Col C |\n| --- | --- | --- |\n| r1a |"),
            "oversized table must be wrapped in a fenced text block"
        );
        assert!(res.markdown.contains("| r100a | r100b | r100c |\n```"));
    }

    #[test]
    fn preserves_small_tables_and_code_fences_while_detecting_mermaid() {
        let mut md = String::from(
            "### Architecture\n\
             \n\
             ```markdown\n\
             #### Heading inside fence stays untouched\n\
             > - Quote list inside fence stays untouched\n\
             ```\n\
             \n\
             ```mermaid\n\
             graph TD\n\
               A[Client] --> B[Moss]\n\
             ```\n\
             \n\
             | Service | Status | Notes |\n\
             | --- | --- | --- |\n",
        );
        // 1 header + 99 data rows = 100 rows * 3 cols = 300 cells (exact boundary: keep native).
        for row in 1..=99 {
            md.push_str(&format!("| svc-{row} | ok | v1 |\n"));
        }

        let res = sanitize_canvas_markdown(&md);
        assert_eq!(res.downgraded_headings, 0);
        assert_eq!(res.flattened_quotes, 0);
        assert_eq!(res.converted_tables, 0);
        assert!(res.has_mermaid);
        assert!(!res.truncated);

        assert!(res
            .markdown
            .contains("#### Heading inside fence stays untouched"));
        assert!(res
            .markdown
            .contains("> - Quote list inside fence stays untouched"));
        assert!(
            res.markdown.contains("```\ngraph TD"),
            "mermaid fence language tag must be stripped for Slack Canvas compatibility:\n{}",
            res.markdown
        );
        assert!(!res.markdown.contains("```mermaid"));
        assert!(!res.markdown.contains("```text"));
        assert!(res.markdown.contains("| svc-99 | ok | v1 |"));
    }

    #[test]
    fn enforces_1mib_utf8_cap_and_redacts_secrets() {
        // Fill past 1 MiB using 3-byte UTF-8 CJK characters to verify clean char-boundary truncation,
        // plus embedded secrets and broadcast mentions.
        let mut md = String::from(concat!(
            "# Secret Audit\n\
             Notify <!here> and <!channel|channel> using xox",
            "b-1234567890-secretvalue9999.\n\n"
        ));
        let chunk = "中文状态报告摘要行内容测试\n"; // 37 bytes per line
        while md.len() <= CANVAS_MAX_BYTES + 4096 {
            md.push_str(chunk);
        }

        let res = sanitize_canvas_markdown(&md);
        assert!(res.truncated);
        assert!(
            res.markdown.len() <= CANVAS_MAX_BYTES,
            "canvas markdown exceeded 1 MiB: {}",
            res.markdown.len()
        );
        assert!(res
            .markdown
            .ends_with("… (truncated to fit Slack Canvas 1 MiB limit)"));
        assert!(
            !res.markdown.contains("xoxb-"),
            "secret leaked into canvas output"
        );
        assert!(res.markdown.contains("[REDACTED]"));
        assert!(!res.markdown.contains("<!here>"));
        assert!(!res.markdown.contains("<!channel"));
        assert!(res.markdown.contains("`@here`"));
        assert!(res.markdown.contains("`@channel`"));
    }

    #[test]
    fn downgrades_blockquote_and_empty_headings_and_ignores_indented_fence_close() {
        let md = "\
> #### Quote Heading
> > ##### Nested Quote Heading
> ### Keep Quote H3
#### 
#####
######   

```markdown
        ```
#### Heading After Indented Backticks Stays Inside Fence
```
";
        let res = sanitize_canvas_markdown(md);
        assert_eq!(res.downgraded_headings, 5);
        assert!(res.markdown.contains("> ### Quote Heading"));
        assert!(res.markdown.contains("> > ### Nested Quote Heading"));
        assert!(res.markdown.contains("> ### Keep Quote H3"));
        assert!(res.markdown.contains("\n###\n###\n###\n"));
        assert!(
            res.markdown
                .contains("#### Heading After Indented Backticks Stays Inside Fence"),
            "8-space indented backticks must not close the outer fence:\n{}",
            res.markdown
        );
    }

    #[test]
    fn truncation_inside_open_code_fence_closes_fence_cleanly() {
        let mut md = String::from("# Big Dump\n\n```rust\n");
        let line = "let value = 42; // repeated payload line\n";
        while md.len() <= CANVAS_MAX_BYTES + 4096 {
            md.push_str(line);
        }
        md.push_str("```\n");

        let res = sanitize_canvas_markdown(&md);
        assert!(res.truncated);
        assert!(
            res.markdown.len() <= CANVAS_MAX_BYTES,
            "truncated canvas exceeded 1 MiB: {}",
            res.markdown.len()
        );
        assert!(
            open_fence_at_end(&res.markdown).is_none(),
            "truncated canvas must not leave an unclosed code fence"
        );
        assert!(
            res.markdown.ends_with(&format!("\n```{TRUNCATION_NOTICE}")),
            "closing fence must appear cleanly before truncation notice"
        );
    }

    #[test]
    fn normalizes_html_br_tags_outside_code_spans_and_fences() {
        let md = "\
| Rule | Details |
| --- | --- |
| A | line1<br>line2<br />line3 |
| B | keep `<br>` inside inline code |

Paragraph line1<BR/>line2.

```html
<div><br/>inside fence untouched</div>
```
";
        let res = sanitize_canvas_markdown(md);
        assert!(
            res.markdown.contains("| A | line1; line2; line3 |"),
            "{}",
            res.markdown
        );
        assert!(
            res.markdown
                .contains("| B | keep `<br>` inside inline code |"),
            "{}",
            res.markdown
        );
        assert!(
            res.markdown.contains("Paragraph line1\nline2."),
            "{}",
            res.markdown
        );
        assert!(
            res.markdown
                .contains("<div><br/>inside fence untouched</div>"),
            "{}",
            res.markdown
        );
    }

    #[test]
    fn normalizes_compact_table_dividers_and_blank_lines_around_tables_and_quotes() {
        let md = "\
# Executive Brief
> Verdict: ship Plan A this week.
> Secondary note stays grouped.
## Metrics
|Metric|Before|After|Delta|
|---|:---|---:|:---:|
|Latency|420ms|180ms|-57%|
|Errors|1.2%|0.1%|-91%|
## Decisions
1. **Delivery Mode**
   - **A（推荐）**: Visual Brief PNG by default
   - **B**: Raw Markdown attachment
2. **Rollout**
   - **A（推荐）**: Ship to DM first
";
        let res = sanitize_canvas_markdown(md);
        assert!(
            res.markdown
                .contains("# Executive Brief\n\n> Verdict: ship Plan A this week.\n> Secondary note stays grouped.\n\n## Metrics"),
            "blockquote must be surrounded by blank lines:\n{}",
            res.markdown
        );
        assert!(
            res.markdown.contains(
                "## Metrics\n\n|Metric|Before|After|Delta|\n| --- | :--- | ---: | :---: |\n|Latency|420ms|180ms|-57%|\n|Errors|1.2%|0.1%|-91%|\n\n## Decisions"
            ),
            "compact table divider and surrounding blank lines must normalize cleanly:\n{}",
            res.markdown
        );
        assert!(
            res.markdown
                .contains("1. **Delivery Mode**\n   - **A（推荐）**: Visual Brief PNG by default"),
            "numbered lists with nested sub-lists must stay intact:\n{}",
            res.markdown
        );
    }
}
