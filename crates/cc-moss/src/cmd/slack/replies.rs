#[allow(unused_imports)]
use super::*;

/// Character count threshold above which a plain English/ASCII Slack reply is
/// automatically upgraded to a 2x Retina visual brief PNG (or `.md` fallback) + short teaser.
pub(super) const AUTO_ATTACH_REPLY_CHAR_LIMIT: usize = 900;
/// Non-empty line count threshold for automatic visual brief upgrade (English/ASCII).
pub(super) const AUTO_ATTACH_REPLY_LINE_LIMIT: usize = 14;
/// Character count threshold for CJK-dominant Slack replies (concise 300–450 char updates
/// stay crisp in native Slack Block Kit `markdown` bubbles; >= 550 chars promote to visual cards).
pub(super) const AUTO_ATTACH_REPLY_CJK_CHAR_LIMIT: usize = 550;
/// Non-empty line count threshold for CJK-dominant Slack replies.
pub(super) const AUTO_ATTACH_REPLY_CJK_LINE_LIMIT: usize = 10;
/// Character threshold when a CJK reply contains >= 6 structured list/heading/table lines.
pub(super) const AUTO_ATTACH_REPLY_STRUCTURED_CJK_CHAR_LIMIT: usize = 480;
/// Character threshold when a non-CJK reply contains >= 6 structured list/heading/table lines.
pub(super) const AUTO_ATTACH_REPLY_STRUCTURED_EN_CHAR_LIMIT: usize = 650;
/// Minimum characters when a reply contains a multi-section heading (`>= 2` ATX headings)
/// or a GFM pipe table (`>= 3` pipe-table lines) to promote directly to a visual brief card.
pub(super) const AUTO_ATTACH_REPLY_RICH_STRUCTURE_MIN_CHARS: usize = 260;

fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF
    )
}

fn is_structured_line(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("• ")
        || t.starts_with("· ")
        || t.starts_with('#')
        || t.starts_with('|')
    {
        return true;
    }
    let bytes = t.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_digit()
        && matches!(bytes[1], b'.' | b')')
        && bytes[2] == b' '
    {
        return true;
    }
    bytes.len() >= 4
        && bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && matches!(bytes[2], b'.' | b')')
        && bytes[3] == b' '
}

/// Pure content check: returns `true` when `text` is too dense/long for a plain Slack
/// chat bubble and should be upgraded to a 2x Retina visual brief PNG + short teaser.
/// Concise 300–450 char 4-bullet CJK updates stay inline in native Slack Block Kit Markdown;
/// replies >= 550 CJK chars, >= 10 lines, >= 6 structured lines (>= 480 chars), or carrying
/// GFM pipe tables / multi-section headings upgrade to crisp visual brief cards.
pub(super) fn is_oversized_for_plain_chat(text: &str) -> bool {
    let mut total_chars = 0usize;
    let mut cjk_chars = 0usize;
    for ch in text.chars() {
        total_chars += 1;
        if is_cjk_char(ch) {
            cjk_chars += 1;
        }
    }
    if total_chars == 0 {
        return false;
    }
    let mut non_empty_lines = 0usize;
    let mut structured_lines = 0usize;
    let mut heading_lines = 0usize;
    let mut pipe_table_lines = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            non_empty_lines += 1;
            if is_structured_line(line) {
                structured_lines += 1;
            }
            if trimmed.starts_with('#')
                && trimmed
                    .trim_start_matches('#')
                    .starts_with([' ', '\t'])
            {
                heading_lines += 1;
            }
            if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 3 {
                pipe_table_lines += 1;
            }
        }
    }
    let has_rich_structure = (pipe_table_lines >= 3 || heading_lines >= 2)
        && total_chars >= AUTO_ATTACH_REPLY_RICH_STRUCTURE_MIN_CHARS;
    if has_rich_structure {
        return true;
    }
    let cjk_dominant = cjk_chars >= 40 || cjk_chars.saturating_mul(4) >= total_chars;
    if cjk_dominant {
        total_chars >= AUTO_ATTACH_REPLY_CJK_CHAR_LIMIT
            || non_empty_lines >= AUTO_ATTACH_REPLY_CJK_LINE_LIMIT
            || (structured_lines >= 6
                && total_chars >= AUTO_ATTACH_REPLY_STRUCTURED_CJK_CHAR_LIMIT)
    } else {
        total_chars >= AUTO_ATTACH_REPLY_CHAR_LIMIT
            || non_empty_lines >= AUTO_ATTACH_REPLY_LINE_LIMIT
            || (structured_lines >= 6
                && total_chars >= AUTO_ATTACH_REPLY_STRUCTURED_EN_CHAR_LIMIT)
    }
}

const ACK_REACTION_EMOJIS: &[&str] = &[
    "ok_hand",
    "saluting_face",
    "thumbsup",
    "+1",
    "white_check_mark",
    "pray",
    "eyes",
];

const REDUNDANT_ACK_MAX_CHARS: usize = 45;

const REDUNDANT_ACK_SAFETY_EXCLUSIONS: &[&str] = &[
    "?",
    "？",
    "http://",
    "https://",
    "<http",
    "已上线",
    "已修完",
    "已关单",
    "查到了",
    "报错",
    "失败",
    "卡点",
    "阻塞",
    "异常",
    "待拍板",
    "建议",
    "推荐",
    "需要你",
    "不过",
    "但是",
    "注意",
    "5xx",
    "4xx",
    "error",
    "failed",
    "blocked",
    "ready",
    "shipped",
    "deployed",
];

const REDUNDANT_ACK_ZH_STARTERS: &[&str] = &[
    "好，已",
    "好,已",
    "好，我",
    "好,我",
    "好的，已",
    "好的,已",
    "好嘞",
    "好，这就",
    "好的，这就",
    "这就去",
    "马上查",
    "我这就",
    "收到",
    "都收到了",
    "记下了",
    "明白",
    "没问题，已",
    "没问题,已",
    "已转给",
    "已一并转",
    "已让团队",
    "已安排",
    "已同步",
    "已交代",
    "已通知",
];

const REDUNDANT_ACK_EN_STARTERS: &[&str] = &[
    "got it",
    "on it",
    "noted",
    "will do",
    "checking now",
    "looking into it",
    "passed it on",
    "roger",
    "copy that",
    "sure thing",
    "done, passed",
];

/// Pure helper: returns `true` when a short single-line reply is just a mechanical
/// echo/filler acknowledgement duplicating an attached ack emoji reaction, with no
/// questions, links, or concrete outcomes/blockers/decisions.
pub(crate) fn is_redundant_ack_after_reaction(reactions: &[String], text: &str) -> bool {
    let has_ack_reaction = reactions.iter().any(|r| {
        let norm = r.trim().trim_matches(':').to_ascii_lowercase();
        ACK_REACTION_EMOJIS.contains(&norm.as_str())
    });
    if !has_ack_reaction {
        return false;
    }
    let trimmed = text.trim();
    if trimmed.is_empty()
        || trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.chars().count() > REDUNDANT_ACK_MAX_CHARS
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if REDUNDANT_ACK_SAFETY_EXCLUSIONS
        .iter()
        .any(|kw| lower.contains(kw))
    {
        return false;
    }
    if REDUNDANT_ACK_ZH_STARTERS
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        return true;
    }
    REDUNDANT_ACK_EN_STARTERS.iter().any(|prefix| {
        lower.strip_prefix(prefix).is_some_and(|rest| {
            rest.is_empty() || !rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        })
    })
}

/// Decide whether a plain user-turn Slack reply should be auto-upgraded into a visual brief
/// PNG (or `.md` fallback) + short teaser. Replies with interactive buttons/confirms/sessions
/// stay inline so their Block Kit controls remain clickable.
pub(super) fn should_auto_attach_long_reply(
    origin: TurnOrigin,
    has_interactive_markers: bool,
    text: &str,
) -> bool {
    if origin != TurnOrigin::User || has_interactive_markers {
        return false;
    }
    is_oversized_for_plain_chat(text)
}

/// Build a crisp 1–2 line Slack companion teaser for an auto-upgraded visual brief PNG
/// (lead verdict + optional single action/ask line, capped at <= 120 chars/line) so Slack
/// doesn't duplicate the entire bullet body above the rendered image card.
pub(super) fn build_compact_brief_teaser(safe_md: &str, fallback_title: &str) -> String {
    const ACTION_HINTS: &[&str] = &[
        "？",
        "?",
        "待拍板",
        "待确认",
        "请确认",
        "需要你",
        "只差",
        "等你",
        "阻塞",
        "阻断",
        "action needed",
        "please confirm",
        "blocked",
    ];
    let raw_teaser = delivery::build_three_line_teaser(safe_md, None);
    let teaser_lines: Vec<&str> = raw_teaser
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if teaser_lines.is_empty() {
        return fallback_title.to_string();
    }

    let clip_line = |line: &str| -> String {
        let trimmed = line.trim().trim_end_matches(['：', ':']).trim();
        let chars: Vec<char> = trimmed.chars().collect();
        if chars.len() <= 120 {
            trimmed.to_string()
        } else {
            let head: String = chars[..119].iter().collect();
            format!("{}…", head.trim_end_matches(['*', '~', '`', ' ']))
        }
    };

    let first = clip_line(teaser_lines[0]);
    // Optionally include ONE concise action/ask line from the document if it's distinct from line 1.
    let action_line = safe_md
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .skip(1)
        .find(|l| {
            let lower = l.to_ascii_lowercase();
            ACTION_HINTS.iter().any(|kw| lower.contains(kw))
        })
        .map(|l| clip_line(l))
        .filter(|l| !l.is_empty() && l != &first);

    match action_line {
        Some(act) => format!("{first}\n{act}"),
        None => first,
    }
}

/// Attempt to deliver an oversized plain chat reply as a 2x Retina visual brief PNG
/// (falling back seamlessly to `files.uploadV2` `.md` + 3-line teaser when Chrome is
/// unavailable). Returns `true` if uploaded cleanly; returns `false` on any upload error
/// so the caller gracefully falls back to normal chunked chat posting without losing the reply.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_auto_attach_long_reply(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    thread_ts: Option<&str>,
    msg_id: &str,
    outbound_text: &str,
) -> bool {
    let safe_md = policy::sanitize_outbound(outbound_text);
    let safe_md = if !channel.starts_with('D') {
        policy::scrub_channel_leakage(&safe_md)
    } else {
        safe_md
    };
    let fallback_title = if crate::i18n::lang() == crate::i18n::Lang::Zh {
        "详细回复"
    } else {
        "Detailed Reply"
    };
    let extracted_title =
        moss_core::slack::visual_brief::extract_brief_headline(&safe_md, fallback_title);
    let title = if extracted_title.trim().is_empty() {
        fallback_title.to_string()
    } else {
        extracted_title
    };
    // Keep visual-brief companion copy ultra-crisp (1–2 lines: verdict + optional action/ask)
    // so Slack doesn't duplicate the entire bullet body above the rendered image card.
    let teaser = build_compact_brief_teaser(&safe_md, &title);

    // Prefer visual briefing card PNG(s) so oversized replies stay crisp on desktop & mobile.
    // Pass empty title when `safe_md` has no `# Heading` so `render_markdown_to_editorial_html`
    // promotes the opening summary line into Headline + Hero Verdict cleanly without duplicating it.
    let has_explicit_h1 = safe_md.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("# ") || t.starts_with("#\t")
    });
    let render_title = if has_explicit_h1 {
        title.as_str()
    } else {
        ""
    };
    let brief_author = paths.dir.parent().map(|state_dir| {
        let moss_home = moss::home_dir(state_dir);
        crate::cmd::web::api_overview_todos::resolve_bot_display_name(state_dir, &moss_home, None)
    });
    if let Ok(pages) = moss_core::slack::visual_brief::render_markdown_to_png_pages_with_author(
        render_title,
        &safe_md,
        moss_core::slack::visual_brief::RenderOptions::visual_brief(),
        brief_author.as_deref(),
    ) {
        let total = pages.len();
        let mut uploaded_ids: Vec<String> = Vec::with_capacity(total);
        let mut all_ok = true;
        for (idx, png_bytes) in pages.iter().enumerate() {
            let page_filename = if total == 1 {
                "reply-brief.png".to_string()
            } else {
                format!("reply-brief-p{}.png", idx + 1)
            };
            let page_title = if total == 1 {
                title.clone()
            } else {
                format!("{title} ({}/{total})", idx + 1)
            };
            let page_comment = if idx == 0 {
                UploadComment::InitialComment(teaser.clone())
            } else {
                UploadComment::None
            };
            match execute_three_step_upload_parts(
                api,
                bot_token,
                channel,
                thread_ts,
                &page_filename,
                &page_title,
                None,
                page_comment,
                png_bytes,
            ) {
                Ok(file_id) => uploaded_ids.push(file_id),
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!(
                            "visual brief auto-attach page {}/{total} failed for {msg_id} ({e:?}); falling back",
                            idx + 1
                        ),
                    );
                    all_ok = false;
                    break;
                }
            }
        }
        if all_ok && !uploaded_ids.is_empty() {
            let chars = outbound_text.chars().count();
            let non_empty_lines = outbound_text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count();
            log_daemon(
                paths,
                &format!(
                    "auto-attached oversized Slack reply {msg_id} ({chars} chars, {non_empty_lines} lines) as {total} visual PNG card(s): {}",
                    uploaded_ids.join(",")
                ),
            );
            return true;
        }
        if !uploaded_ids.is_empty() {
            // Avoid double-posting after page 1 already landed in Slack.
            return true;
        }
    }

    let comment = UploadComment::InitialComment(teaser);
    match execute_three_step_upload_parts(
        api,
        bot_token,
        channel,
        thread_ts,
        "reply-details.md",
        &title,
        Some("markdown"),
        comment,
        safe_md.as_bytes(),
    ) {
        Ok(file_id) => {
            let chars = outbound_text.chars().count();
            let non_empty_lines = outbound_text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count();
            log_daemon(
                paths,
                &format!(
                    "auto-attached oversized Slack reply {msg_id} ({chars} chars, {non_empty_lines} lines) as file {file_id}"
                ),
            );
            if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "slack") {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Info,
                    "slack",
                    "reply_auto_attached_markdown",
                )
                .decision("upgrade")
                .data(serde_json::json!({
                    "msg_id": msg_id,
                    "chars": chars,
                    "non_empty_lines": non_empty_lines,
                    "file_id": file_id,
                }))
                .emit();
            }
            true
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!(
                    "auto-attach fallback for oversized reply {msg_id} failed ({e:?}); posting inline chat chunks"
                ),
            );
            false
        }
    }
}

/// Detect raw backend / Go transport / model API error strings that must never
/// leak verbatim to Owner Slack DMs (suppress completely on non-user turns, and
/// replace with a friendly bilingual notice on direct user turns).
pub(super) fn is_raw_backend_api_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("api error (attempt ") {
        return true;
    }
    if lower.contains("request failed: post \"https://")
        || lower.contains("request failed: get \"https://")
    {
        return true;
    }
    if lower.contains("dial tcp")
        && (lower.contains("i/o timeout")
            || lower.contains("no such host")
            || lower.contains("connection refused")
            || lower.contains("connection reset"))
    {
        return true;
    }
    if text.contains("⚠ NOT_FOUND (code ") || lower.contains("streamgeneratecontent") {
        return true;
    }
    false
}

/// Friendly bilingual replacement for raw backend API errors on direct user turns.
pub(super) fn backend_api_error_fallback(zh: bool) -> &'static str {
    if zh {
        "刚才模型接口网络波动超时了，我缓一下再接着处理。"
    } else {
        "Hit a brief upstream network timeout — give me a moment and I'll pick this back up."
    }
}

/// Strip any accidental literal `NO_REPLY` token/line from an outbound Slack reply,
/// and scrub internal leaks (persona filenames, `.snapshots/` paths, ULIDs) whenever
/// a `.snapshots/` path appears in the outbound text.
pub(super) fn sanitize_outbound_reply_for_slack(raw: &str) -> String {
    let mut cleaned_lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim().trim_matches(|c: char| {
            matches!(
                c,
                '`' | '*' | '_' | '"' | '\'' | '“' | '”' | '.' | '!' | '。' | '！'
            )
        });
        if trimmed.eq_ignore_ascii_case("NO_REPLY") {
            continue;
        }
        if line.contains("NO_REPLY") || line.contains("no_reply") {
            let kept: Vec<&str> = line
                .split_whitespace()
                .filter(|tok| {
                    let clean_tok = tok.trim_matches(|c: char| {
                        matches!(
                            c,
                            '`' | '*'
                                | '_'
                                | '"'
                                | '\''
                                | '“'
                                | '”'
                                | '.'
                                | '!'
                                | '。'
                                | '！'
                                | ','
                                | '，'
                                | ';'
                                | '；'
                        )
                    });
                    !clean_tok.eq_ignore_ascii_case("NO_REPLY")
                })
                .collect();
            let joined = kept.join(" ");
            if !joined.trim().is_empty() {
                cleaned_lines.push(joined);
            }
        } else {
            cleaned_lines.push(line.to_string());
        }
    }
    let mut cleaned = cleaned_lines.join("\n").trim().to_string();
    if cleaned.contains(".snapshots/") {
        cleaned = scrub_internal_leaks_for_human(&cleaned);
    }
    cleaned.trim().to_string()
}

/// Split `text` into UTF-8-safe chunks of ~`chunk_chars` characters, preferring newline/space boundaries.
pub(super) fn split_stream_chunks(text: &str, chunk_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut cut = rest.len();
        let mut last_soft = None;
        for (count, (idx, ch)) in rest.char_indices().enumerate() {
            if count >= chunk_chars {
                cut = last_soft.unwrap_or(idx);
                break;
            }
            if ch == '\n' || ch == ' ' {
                last_soft = Some(idx + ch.len_utf8());
            }
        }
        if cut == 0 {
            cut = rest.len();
        }
        chunks.push(rest[..cut].to_string());
        rest = &rest[cut..];
    }
    chunks
}

/// Attempt to stream a substantive reply via Slack's native `chat.startStream` /
/// `chat.appendStream` / `chat.stopStream` APIs. Returns `false` if the workspace
/// does not support streaming so the caller falls back cleanly to `chat.postMessage`.
pub(super) fn try_stream_reply(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    thread_ts: Option<&str>,
    markdown_text: &str,
    rendered_blocks: &[Value],
) -> bool {
    // Sanitize outbound BEFORE chunk splitting so secrets or broadcast mentions
    // straddling chunk boundaries can never bypass redaction.
    let sanitized_text = policy::sanitize_outbound(markdown_text);
    let chunks = split_stream_chunks(&sanitized_text, 260);
    if chunks.len() < 2 {
        return false;
    }
    let start_req = StartStreamRequest {
        channel: channel.to_string(),
        thread_ts: thread_ts.map(str::to_string),
        recipient_user_id: None,
        recipient_team_id: None,
        markdown_text: Some(chunks[0].clone()),
    };
    let started = match api.chat_start_stream(bot_token, &start_req) {
        Ok(resp) if !resp.ts.trim().is_empty() => resp,
        Ok(_) => return false,
        Err(e) => {
            log_daemon(paths, &format!("chat.startStream fallback: {e}"));
            return false;
        }
    };
    let last_idx = chunks.len() - 1;
    for chunk in &chunks[1..last_idx] {
        if let Err(e) = api.chat_append_stream(
            bot_token,
            &AppendStreamRequest {
                channel: started.channel.clone(),
                ts: started.ts.clone(),
                markdown_text: Some(chunk.clone()),
            },
        ) {
            log_daemon(
                paths,
                &format!("chat.appendStream failed: {e}; aborting stream and falling back"),
            );
            let _ = api.chat_stop_stream(
                bot_token,
                &StopStreamRequest {
                    channel: started.channel.clone(),
                    ts: started.ts.clone(),
                    markdown_text: None,
                    blocks: None,
                },
            );
            let _ = api.chat_delete(bot_token, &started.channel, &started.ts);
            return false;
        }
    }
    // Preserve trailing interactive/session/feedback blocks on stopStream.
    let trailing_blocks: Vec<Value> = rendered_blocks
        .iter()
        .filter(|b| {
            matches!(
                b.get("type").and_then(Value::as_str),
                Some("actions" | "context" | "context_actions")
            )
        })
        .cloned()
        .collect();
    let stop_req = StopStreamRequest {
        channel: started.channel.clone(),
        ts: started.ts.clone(),
        markdown_text: Some(chunks[last_idx].clone()),
        blocks: (!trailing_blocks.is_empty()).then_some(trailing_blocks),
    };
    if let Err(e) = api.chat_stop_stream(bot_token, &stop_req) {
        log_daemon(paths, &format!("chat.stopStream warning: {e}"));
        if api
            .chat_delete(bot_token, &started.channel, &started.ts)
            .is_ok()
        {
            return false;
        }
    }
    true
}

pub(super) fn post_rendered_reply_chunk(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    thread_ts: Option<&str>,
    msg: RenderedSlackMessage,
) {
    let fallback = msg.fallback_text;
    let req = PostMessageRequest {
        channel: channel.to_string(),
        text: fallback.clone(),
        thread_ts: thread_ts.map(str::to_string),
        blocks: Some(msg.blocks),
    };
    let started = Instant::now();
    match api.chat_post_message(bot_token, &req) {
        Ok(_) => {
            if moss_core::debug::should_record(moss_core::debug::DebugLevel::Debug, "slack") {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Debug,
                    "slack",
                    "post_message",
                )
                .decision("deliver")
                .duration_ms(started.elapsed().as_millis() as u64)
                .data(serde_json::json!({ "channel": channel }))
                .emit();
            }
        }
        Err(SlackApiError::SlackErrorCode(ref code))
            if matches!(
                moss_core::slack::api::base_slack_error_code(code),
                "invalid_blocks" | "msg_too_long"
            ) =>
        {
            log_daemon(
                paths,
                &format!("chat.postMessage returned {code}; retrying with legacy mrkdwn fallback"),
            );
            let retry_req = PostMessageRequest {
                channel: channel.to_string(),
                text: fallback,
                thread_ts: thread_ts.map(str::to_string),
                blocks: None,
            };
            if let Err(e) = api.chat_post_message(bot_token, &retry_req) {
                log_daemon(
                    paths,
                    &format!("failed to post Moss legacy fallback reply: {e}"),
                );
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Error,
                    "slack",
                    "post_message_failed",
                )
                .decision("fail")
                .reason(format!("fallback_failed: {e}"))
                .duration_ms(started.elapsed().as_millis() as u64)
                .emit();
            } else if moss_core::debug::should_record(moss_core::debug::DebugLevel::Debug, "slack")
            {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Debug,
                    "slack",
                    "post_message",
                )
                .decision("deliver")
                .reason(format!("legacy_fallback:{code}"))
                .duration_ms(started.elapsed().as_millis() as u64)
                .emit();
            }
        }
        Err(e) => {
            log_daemon(paths, &format!("failed to post Moss reply: {e}"));
            moss_core::debug::DebugEvent::builder(
                moss_core::debug::DebugLevel::Error,
                "slack",
                "post_message_failed",
            )
            .decision("fail")
            .reason(e.to_string())
            .duration_ms(started.elapsed().as_millis() as u64)
            .emit();
        }
    }
}

pub(super) fn resolve_channel_mention_targets(
    main_home: &Path,
    channel_id: &str,
    context_cache: Option<&WorkspaceContextCache>,
    bot_user_id: Option<&str>,
) -> Vec<format::SlackMentionTarget> {
    let brain = moss_core::brain::Brain::open(main_home).ok();
    if let Some(cache) = context_cache {
        return cache.mention_targets_for_channel(channel_id, brain.as_ref(), bot_user_id);
    }
    WorkspaceContextCache::new().mention_targets_for_channel(
        channel_id,
        brain.as_ref(),
        bot_user_id,
    )
}

pub(super) fn build_quote_prefix(
    api: &dyn SlackApi,
    bot_token: &str,
    post_channel: &str,
    quote_ts: &str,
    fallback_source_text: Option<&str>,
    zh: bool,
) -> Option<String> {
    if let Ok(permalink) = api.chat_get_permalink(bot_token, post_channel, quote_ts) {
        let clean = permalink.trim();
        let valid_url = (clean.starts_with("https://") || clean.starts_with("http://"))
            && !clean
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '|'));
        if valid_url {
            let label = if zh {
                "引用原消息"
            } else {
                "Quoted message"
            };
            return Some(format!("> <{clean}|{label}>"));
        }
    }
    // Best-effort fallback: quote the redacted inbound message snippet when referencing trigger ts.
    if let Some(raw) = fallback_source_text {
        let snippet = collapse_redacted_preview(raw, FEEDBACK_PREVIEW_MAX_CHARS);
        if !snippet.is_empty() {
            return Some(format!("> {snippet}"));
        }
    }
    None
}

pub(super) fn resolve_session_display_names(
    state: &Path,
    slot_ids: &[String],
) -> HashMap<String, String> {
    let mut names = HashMap::new();
    if slot_ids.is_empty() {
        return names;
    }
    let Ok(reg) = Registry::open_read_only(&state.join("registry.db")) else {
        return names;
    };
    let Ok(slots) = reg.slots() else {
        return names;
    };
    for wanted in slot_ids {
        if let Some(slot) = slots
            .iter()
            .find(|s| s.slot_id == *wanted || s.session_id == *wanted)
        {
            if let Some(display) = slot
                .name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
            {
                names.insert(wanted.clone(), display.to_string());
            }
        }
    }
    names
}

#[cfg(test)]
pub(super) fn flush_moss_replies(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    pending_replies: &mut HashMap<String, PendingReply>,
) {
    flush_moss_replies_with_context(paths, api, bot_token, pending_replies, None, None, None);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn flush_moss_replies_with_context(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    pending_replies: &mut HashMap<String, PendingReply>,
    context_cache: Option<&WorkspaceContextCache>,
    bot_user_id: Option<&str>,
    latest_dm_inbound_ts: Option<&HashMap<String, String>>,
) {
    if pending_replies.is_empty() {
        return;
    }
    let state = paths.dir.parent().unwrap_or(&paths.dir);
    let main_home = moss::home_dir(state);
    let sla_cfg = effective_sla_config();
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let now_epoch = now_ms();
    let mut cached_lines: HashMap<PathBuf, Vec<chat::Line>> = HashMap::new();
    let mut cached_progress: HashMap<PathBuf, Option<progress::TurnProgress>> = HashMap::new();
    let mut cached_agent_status: HashMap<PathBuf, Option<progress::AgentStatus>> = HashMap::new();
    let mut done = Vec::new();
    let mut dirty = false;

    for (msg_id, target) in pending_replies.iter_mut() {
        let is_owner_dm = target.worker_home == main_home && target.channel.starts_with('D');
        // In modern `agent_view` DMs, top-level DM turns reply directly in the DM main stream
        // (`thread_ts: None`) like a real human colleague, while explicit DM threads and all
        // group channels keep their thread_ts cleanly anchored.
        let post_thread_default: Option<String> = (!target.top_level_dm
            && !target.thread_ts.trim().is_empty())
        .then(|| target.thread_ts.clone());
        let lines = cached_lines
            .entry(target.worker_home.clone())
            .or_insert_with(|| chat::lines(&target.worker_home));
        if let Some(reply) = lines.iter().rev().find(|l| {
            l.state.is_none()
                && l.from.as_deref() == Some(chat::FROM_MOSS)
                && l.reply_to.as_deref() == Some(msg_id.as_str())
        }) {
            // CRITICAL ORDERING INVARIANT:
            // 1. Remove `:eyes:` reaction FIRST.
            // 2. Clear assistant thread status (`""`) SECOND.
            // 3. Delete any temporary blocker/placeholder/stall card so zero stale filler
            //    ever lingers above the real reply.
            clear_reply_indicators(
                paths,
                api,
                bot_token,
                &target.channel,
                &target.thread_ts,
                target.source_ts.as_deref(),
                target.eyes_attached,
                target.status_active,
            );
            if let Some(ref ts) = target.sla.progress_msg_ts {
                if let Err(e) = api.chat_delete(bot_token, &target.channel, ts) {
                    log_daemon(
                        paths,
                        &format!("chat.delete(progress placeholder) ignored: {e}"),
                    );
                }
            }
            progress::clear_active_target(&target.worker_home, Some(msg_id));
            progress::clear_turn_plan(&target.worker_home, Some(msg_id));

            // 3. Decode interactive reply directives (`[[reply:<ts>]]`, `[[quote:<ts>]]`,
            //    `[[react:<emoji>@<ts>]]`) and evaluate the outbound gate BEFORE applying
            //    reactions or posting so a `Muted` `TurnOrigin::Internal` turn never emits noise.
            let raw_text_orig = reply.text.as_deref().unwrap_or_default();
            let directives = crate::cmd::moss_talk::decode_reply_directives_from_chat_line(
                raw_text_orig,
                &reply.reactions,
            );
            let raw_text = directives.text.as_str();
            let allowed_targets = [target.chat_key.clone()];
            let mut verdict = if reply.silent || proactive::is_heartbeat_ok_or_silent(raw_text) {
                if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "slack") {
                    moss_core::debug::DebugEvent::builder(
                        moss_core::debug::DebugLevel::Info,
                        "slack",
                        "reply_suppressed",
                    )
                    .trace_id(msg_id.clone())
                    .decision("skip")
                    .reason("no_reply_or_silent")
                    .emit();
                }
                OutboundVerdict::Muted
            } else {
                match routing::evaluate_outbound_gate(target.origin, raw_text, &allowed_targets) {
                    OutboundVerdict::Deliver { ref text, .. }
                        if proactive::is_heartbeat_ok_or_silent(text) =>
                    {
                        if moss_core::debug::should_record(
                            moss_core::debug::DebugLevel::Info,
                            "slack",
                        ) {
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Info,
                                "slack",
                                "reply_suppressed",
                            )
                            .trace_id(msg_id.clone())
                            .decision("skip")
                            .reason("no_reply_or_silent")
                            .emit();
                        }
                        OutboundVerdict::Muted
                    }
                    other => other,
                }
            };

            let allow_reactions = match target.origin {
                // User turns may pair `[[silent]]` with `[[react:<emoji>]]` to acknowledge
                // via emoji without posting a text bubble; Internal turns remain strictly
                // gated on an explicit whitelisted `[[say:<chatKey>]]` and must never react
                // on suppressed raw backend API errors.
                TurnOrigin::User => true,
                TurnOrigin::Internal => {
                    matches!(verdict, OutboundVerdict::Deliver { .. })
                        && !is_raw_backend_api_error(raw_text)
                }
            };
            if target.origin == TurnOrigin::User
                && allow_reactions
                && reply.buttons.is_empty()
                && reply.proposals.is_empty()
                && reply.sessions.is_empty()
                && (!directives.reactions.is_empty() || !directives.targeted_reactions.is_empty())
            {
                if let OutboundVerdict::Deliver {
                    target: None,
                    ref text,
                } = verdict
                {
                    let mut all_rx: Vec<String> = Vec::new();
                    if target.source_ts.as_deref().is_some_and(|s| !s.is_empty()) {
                        all_rx.extend(directives.reactions.iter().cloned());
                    }
                    all_rx.extend(directives.targeted_reactions.iter().map(|(e, _)| e.clone()));
                    if is_redundant_ack_after_reaction(&all_rx, text) {
                        if moss_core::debug::should_record(
                            moss_core::debug::DebugLevel::Info,
                            "slack",
                        ) {
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Info,
                                "slack",
                                "reply_suppressed",
                            )
                            .trace_id(msg_id.clone())
                            .decision("skip")
                            .reason("redundant_ack_after_reaction")
                            .emit();
                        }
                        verdict = OutboundVerdict::Muted;
                    }
                }
            }
            if allow_reactions {
                if let Some(ts) = target.source_ts.as_deref().filter(|s| !s.is_empty()) {
                    for emoji in &directives.reactions {
                        match api.reactions_add(bot_token, &target.channel, ts, emoji) {
                            Ok(()) => {
                                if moss_core::debug::should_record(
                                    moss_core::debug::DebugLevel::Info,
                                    "slack",
                                ) {
                                    moss_core::debug::DebugEvent::builder(
                                        moss_core::debug::DebugLevel::Info,
                                        "slack",
                                        "reaction_sent",
                                    )
                                    .trace_id(msg_id.clone())
                                    .decision("ok")
                                    .reason(emoji.clone())
                                    .emit();
                                }
                            }
                            Err(e) => {
                                log_daemon(paths, &format!("reactions.add({emoji}) ignored: {e}"));
                            }
                        }
                    }
                }
                // Targeted reactions (`[[react:<emoji>@<ts>]]`) are strictly scoped to `&target.channel`.
                for (emoji, target_ts) in &directives.targeted_reactions {
                    match api.reactions_add(bot_token, &target.channel, target_ts, emoji) {
                        Ok(()) => {
                            if moss_core::debug::should_record(
                                moss_core::debug::DebugLevel::Info,
                                "slack",
                            ) {
                                moss_core::debug::DebugEvent::builder(
                                    moss_core::debug::DebugLevel::Info,
                                    "slack",
                                    "reaction_sent",
                                )
                                .trace_id(msg_id.clone())
                                .decision("ok")
                                .reason(format!("{emoji}@targeted"))
                                .emit();
                            }
                        }
                        Err(e) => {
                            log_daemon(
                                paths,
                                &format!("reactions.add({emoji}@{target_ts}) ignored: {e}"),
                            );
                        }
                    }
                }
            }

            // 4. Post rendered Block Kit reply ONLY when non-silent and non-empty after outbound gate.
            match verdict {
                OutboundVerdict::Deliver {
                    target: explicit,
                    text,
                } => {
                    let (post_channel, mut post_thread, target_chat_key_str) = match explicit {
                        Some(ck) => {
                            let key_str = ck.to_string();
                            (
                                ck.channel_id,
                                ck.thread_ts.or_else(|| post_thread_default.clone()),
                                key_str,
                            )
                        }
                        None => (
                            target.channel.clone(),
                            post_thread_default.clone(),
                            target.chat_key.to_string(),
                        ),
                    };
                    // Apply explicit `[[reply:<ts>]]` when not conflicting with a cross-channel override.
                    if let Some(ref rts) = directives.reply_to_ts {
                        if post_channel == target.channel {
                            post_thread = Some(rts.clone());
                        }
                    }
                    let is_plane_b_channel =
                        target.worker_home != main_home || !post_channel.starts_with('D');
                    let mut outbound_text = if is_plane_b_channel {
                        let scrubbed =
                            policy::scrub_channel_leakage(&policy::sanitize_outbound(&text));
                        let mention_targets = resolve_channel_mention_targets(
                            &main_home,
                            &post_channel,
                            context_cache,
                            bot_user_id,
                        );
                        format::resolve_member_mentions(&scrubbed, &mention_targets)
                    } else {
                        text
                    };
                    outbound_text = sanitize_outbound_reply_for_slack(&outbound_text);
                    if is_raw_backend_api_error(&outbound_text) {
                        if target.origin != TurnOrigin::User {
                            log_daemon(
                                paths,
                                &format!(
                                    "suppressed raw backend API error on non-user turn {msg_id}"
                                ),
                            );
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Warn,
                                "slack",
                                "suppressed_backend_api_error",
                            )
                            .trace_id(msg_id.clone())
                            .decision("suppress")
                            .reason("non_user_turn_raw_api_error")
                            .emit();
                            done.push(msg_id.clone());
                            dirty = true;
                            continue;
                        }
                        log_daemon(
                            paths,
                            &format!("sanitized raw backend API error on user turn {msg_id}"),
                        );
                        moss_core::debug::DebugEvent::builder(
                            moss_core::debug::DebugLevel::Warn,
                            "slack",
                            "suppressed_backend_api_error",
                        )
                        .trace_id(msg_id.clone())
                        .decision("sanitize")
                        .reason("user_turn_raw_api_error")
                        .emit();
                        outbound_text = backend_api_error_fallback(zh).to_string();
                    }
                    if outbound_text.is_empty() {
                        done.push(msg_id.clone());
                        dirty = true;
                        continue;
                    }
                    // Apply explicit `[[quote:<ts>]]` / `[[quote]]` (scoped to same channel),
                    // or automatically quote the trigger message when an Owner top-level DM
                    // reply arrives out-of-order (strictly older than the latest inbound DM ts).
                    if post_channel == target.channel && !outbound_text.trim().is_empty() {
                        let effective_qts: Option<&str> =
                            if let Some(ref raw_qts) = directives.quote_ts {
                                if raw_qts.trim().is_empty() {
                                    target.source_ts.as_deref().filter(|s| !s.trim().is_empty())
                                } else {
                                    Some(raw_qts.trim())
                                }
                            } else if is_owner_dm && target.top_level_dm && post_thread.is_none() {
                                let src_ts = target
                                    .source_ts
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty());
                                let latest_ts = latest_dm_inbound_ts
                                    .and_then(|m| m.get(&post_channel))
                                    .map(String::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty());
                                match (src_ts, latest_ts) {
                                    (Some(src), Some(latest))
                                        if ts_sort_tuple(src) < ts_sort_tuple(latest) =>
                                    {
                                        Some(src)
                                    }
                                    _ => None,
                                }
                            } else {
                                None
                            };
                        if let Some(qts) = effective_qts {
                            let fallback_src = target
                                .source_ts
                                .as_deref()
                                .filter(|src| *src == qts)
                                .and_then(|_| {
                                    lines
                                        .iter()
                                        .rev()
                                        .find(|l| l.state.is_none() && l.id == *msg_id)
                                        .and_then(|l| l.text.as_deref())
                                });
                            if let Some(prefix) = build_quote_prefix(
                                api,
                                bot_token,
                                &post_channel,
                                qts,
                                fallback_src,
                                zh,
                            ) {
                                outbound_text = format!("{prefix}\n\n{outbound_text}");
                            }
                        }
                    }
                    let has_interactive_markers = !reply.buttons.is_empty()
                        || !reply.proposals.is_empty()
                        || !reply.sessions.is_empty();
                    let auto_attached = should_auto_attach_long_reply(
                        target.origin,
                        has_interactive_markers,
                        &outbound_text,
                    ) && try_auto_attach_long_reply(
                        paths,
                        api,
                        bot_token,
                        &post_channel,
                        post_thread.as_deref(),
                        msg_id,
                        &outbound_text,
                    );
                    if !auto_attached {
                        let mut rendered = format::render_reply_messages(
                            &outbound_text,
                            format::SLACK_MARKDOWN_BLOCK_CHAR_LIMIT,
                        );
                        if let Some(last) = rendered.last_mut() {
                            let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
                            let session_names =
                                resolve_session_display_names(state, &reply.sessions);
                            blockkit::append_reply_marker_blocks_lang(
                                &mut last.blocks,
                                reply,
                                &target_chat_key_str,
                                &session_names,
                                zh,
                            );
                            let min_feedback_chars = if is_owner_dm { 40 } else { 120 };
                            let is_substantive = target.origin == TurnOrigin::User
                                && (outbound_text.chars().count() >= min_feedback_chars
                                    || outbound_text.contains('\n'));
                            if is_substantive {
                                blockkit::append_feedback_buttons_block(
                                    &mut last.blocks,
                                    msg_id,
                                    zh,
                                );
                            }
                        }
                        let streamed = target.origin == TurnOrigin::User
                            && rendered.len() == 1
                            && outbound_text.chars().count() >= 180
                            && post_thread.is_some()
                            && try_stream_reply(
                                paths,
                                api,
                                bot_token,
                                &post_channel,
                                post_thread.as_deref(),
                                &outbound_text,
                                &rendered[0].blocks,
                            );
                        if !streamed {
                            for msg in rendered {
                                post_rendered_reply_chunk(
                                    paths,
                                    api,
                                    bot_token,
                                    &post_channel,
                                    post_thread.as_deref(),
                                    msg,
                                );
                            }
                        }
                    }
                }
                OutboundVerdict::Muted => {
                    if !reply.silent && target.origin == TurnOrigin::Internal {
                        log_daemon(
                            paths,
                            &format!(
                                "muted internal turn reply {msg_id} (no whitelisted [[say:]])"
                            ),
                        );
                    }
                }
            }
            done.push(msg_id.clone());
            dirty = true;
        } else if let Some(failed) = lines
            .iter()
            .rev()
            .find(|l| l.state.as_deref() == Some("failed") && l.id == *msg_id)
        {
            if let Some(err) = failed.error.as_deref().filter(|s| !s.trim().is_empty()) {
                log_daemon(
                    paths,
                    &format!("clearing Slack indicators for failed turn {msg_id}: {err}"),
                );
            } else {
                log_daemon(
                    paths,
                    &format!("clearing Slack indicators for failed turn {msg_id}"),
                );
            }
            clear_reply_indicators(
                paths,
                api,
                bot_token,
                &target.channel,
                &target.thread_ts,
                target.source_ts.as_deref(),
                target.eyes_attached,
                target.status_active,
            );
            if let Some(ref ts) = target.sla.progress_msg_ts {
                let _ = api.chat_delete(bot_token, &target.channel, ts);
            }
            progress::clear_active_target(&target.worker_home, Some(msg_id));
            progress::clear_turn_plan(&target.worker_home, Some(msg_id));
            let user_aborted = failed
                .error
                .as_deref()
                .is_some_and(|e| e.eq_ignore_ascii_case("aborted by user"));
            if target.origin == TurnOrigin::User && !user_aborted {
                let notice =
                    response_sla::build_failed_notice(failed.error.as_deref(), is_owner_dm, zh);
                let req = PostMessageRequest {
                    channel: target.channel.clone(),
                    text: notice,
                    thread_ts: post_thread_default.clone(),
                    blocks: None,
                };
                if let Err(e) = api.chat_post_message(bot_token, &req) {
                    log_daemon(paths, &format!("failed to post failed-turn notice: {e}"));
                }
            }
            done.push(msg_id.clone());
            dirty = true;
        } else {
            // Still in flight: evaluate the L0–L4 human-like response SLA ladder using
            // real observed telemetry from disk (zero fabrication!).
            let elapsed_ms = i64::try_from(target.queued_at.elapsed().as_millis()).unwrap_or(0);
            let effective_now_ms = target
                .queued_at_ms
                .saturating_add(elapsed_ms)
                .max(now_epoch);
            let mut active_progress = cached_progress
                .entry(target.worker_home.clone())
                .or_insert_with(|| progress::read(&target.worker_home))
                .clone();
            let agent_status = cached_agent_status
                .entry(target.worker_home.clone())
                .or_insert_with(|| progress::read_agent_status(&target.worker_home));
            if let Some(ref ast) = agent_status {
                if ast.msg_id == *msg_id {
                    match active_progress.as_mut() {
                        Some(p) if p.active_msg_id == *msg_id => p.overlay_agent_status(ast),
                        _ => {
                            let mut synth = progress::TurnProgress {
                                schema: progress::PROGRESS_SCHEMA,
                                updated_at_ms: ast.updated_at_ms,
                                active_msg_id: msg_id.clone(),
                                phase: progress::TurnPhase::Thinking,
                                tool_name: None,
                                dispatched_at_ms: target.queued_at_ms,
                                last_progress_at_ms: ast.updated_at_ms,
                                error_hint: None,
                                custom_status: None,
                                agent_progress_at_ms: None,
                                agent_say_at_ms: None,
                            };
                            synth.overlay_agent_status(ast);
                            active_progress = Some(synth);
                        }
                    }
                }
            }
            let progress_matches_this_turn = active_progress
                .as_ref()
                .is_some_and(|p| p.active_msg_id == *msg_id);
            let is_plane_a = target.worker_home == main_home;
            let backend_running = if is_plane_a {
                moss::read_error(state).is_none()
            } else {
                true
            };
            let backend_blocked = is_plane_a && moss::read_blocked(state).is_some();
            let input_busy = target.worker_home.join(inbox::INPUT_BUSY).exists();
            let queued_ahead = inbox::queue_position(&target.worker_home, msg_id);
            let obs = ObservedTurnContext {
                queued_ahead,
                active_progress,
                progress_matches_this_turn,
                backend_running,
                backend_blocked,
                input_busy,
                is_owner_dm,
                supports_status_bar: target.status_active,
            };
            let actions = response_sla::evaluate_sla(
                target.origin,
                target.queued_at_ms,
                effective_now_ms,
                &obs,
                &sla_cfg,
                zh,
                &mut target.sla,
            );
            // Sync live structured Block Kit `plan` / `task_card` widget when the agent
            // published an updated `turn-plan.json` for this turn.
            if let Some(turn_plan) =
                progress::read_turn_plan(&target.worker_home).filter(|p| p.msg_id == *msg_id)
            {
                if !turn_plan.tasks.is_empty()
                    && turn_plan.updated_at_ms > target.sla.plan_updated_at_ms.unwrap_or(0)
                {
                    let plan_tasks: Vec<PlanTask> = turn_plan
                        .tasks
                        .iter()
                        .map(|t| {
                            let clean_title = if !is_plane_a {
                                policy::scrub_channel_leakage(&policy::sanitize_outbound(&t.title))
                            } else {
                                policy::sanitize_outbound(&t.title)
                            };
                            PlanTask {
                                task_id: t.task_id.clone(),
                                title: clean_title,
                                status: PlanTaskStatus::parse(&t.status)
                                    .unwrap_or(PlanTaskStatus::Pending),
                                details: t.details.clone(),
                                output: t.output.clone(),
                            }
                        })
                        .collect();
                    let plan_title = if !is_plane_a {
                        policy::scrub_channel_leakage(&policy::sanitize_outbound(&turn_plan.title))
                    } else {
                        policy::sanitize_outbound(&turn_plan.title)
                    };
                    let plan_block = blockkit::render_plan_block(&plan_title, &plan_tasks);
                    let fallback = blockkit::render_plan_fallback_mrkdwn(&plan_title, &plan_tasks);
                    if let Some(ref existing_ts) = target.sla.plan_msg_ts {
                        let req = UpdateMessageRequest {
                            channel: target.channel.clone(),
                            ts: existing_ts.clone(),
                            text: fallback.clone(),
                            blocks: Some(vec![plan_block]),
                        };
                        if let Err(SlackApiError::SlackErrorCode(ref code)) =
                            api.chat_update(bot_token, &req)
                        {
                            let base = moss_core::slack::api::base_slack_error_code(code);
                            if base == "invalid_blocks" || base == "invalid_arguments" {
                                let fb_req = UpdateMessageRequest {
                                    channel: target.channel.clone(),
                                    ts: existing_ts.clone(),
                                    text: fallback,
                                    blocks: Some(vec![]),
                                };
                                let _ = api.chat_update(bot_token, &fb_req);
                            }
                        }
                    } else {
                        let req = PostMessageRequest {
                            channel: target.channel.clone(),
                            text: fallback.clone(),
                            thread_ts: post_thread_default.clone(),
                            blocks: Some(vec![plan_block]),
                        };
                        match api.chat_post_message(bot_token, &req) {
                            Ok(resp) if !resp.ts.trim().is_empty() => {
                                target.sla.plan_msg_ts = Some(resp.ts);
                            }
                            Err(SlackApiError::SlackErrorCode(ref code))
                                if matches!(
                                    moss_core::slack::api::base_slack_error_code(code),
                                    "invalid_blocks" | "invalid_arguments"
                                ) =>
                            {
                                let fb_req = PostMessageRequest {
                                    channel: target.channel.clone(),
                                    text: fallback,
                                    thread_ts: post_thread_default.clone(),
                                    blocks: None,
                                };
                                if let Ok(resp) = api.chat_post_message(bot_token, &fb_req) {
                                    if !resp.ts.trim().is_empty() {
                                        target.sla.plan_msg_ts = Some(resp.ts);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    target.sla.plan_updated_at_ms = Some(turn_plan.updated_at_ms);
                    dirty = true;
                }
            }
            for action in actions {
                dirty = true;
                match action {
                    SlaAction::UpdateStatusBar {
                        status,
                        loading_messages,
                    } => {
                        if let Err(e) = api.assistant_threads_set_status_with_loading(
                            bot_token,
                            &target.channel,
                            &target.thread_ts,
                            &status,
                            &loading_messages,
                        ) {
                            log_daemon(
                                paths,
                                &format!("assistant.threads.setStatus(L1) ignored: {e}"),
                            );
                        }
                    }
                    SlaAction::PostCheckIn(text) => {
                        let req = PostMessageRequest {
                            channel: target.channel.clone(),
                            text,
                            thread_ts: post_thread_default.clone(),
                            blocks: None,
                        };
                        match api.chat_post_message(bot_token, &req) {
                            Ok(resp) => {
                                if !resp.ts.trim().is_empty() {
                                    target.sla.progress_msg_ts = Some(resp.ts);
                                }
                            }
                            Err(e) => {
                                log_daemon(paths, &format!("failed to post L2 notice: {e}"));
                            }
                        }
                    }
                    SlaAction::UpdateCheckIn { ts, text } => {
                        let req = UpdateMessageRequest {
                            channel: target.channel.clone(),
                            ts,
                            text,
                            blocks: Some(vec![]),
                        };
                        if let Err(e) = api.chat_update(bot_token, &req) {
                            log_daemon(paths, &format!("failed to update L3 notice: {e}"));
                        }
                    }
                    SlaAction::PostStallCard { text, update_ts } => {
                        let blocks = blockkit::render_stall_card_blocks(msg_id, &text, zh);
                        if let Some(ts) = update_ts {
                            let req = UpdateMessageRequest {
                                channel: target.channel.clone(),
                                ts,
                                text,
                                blocks: Some(blocks),
                            };
                            if let Err(e) = api.chat_update(bot_token, &req) {
                                log_daemon(paths, &format!("failed to update stall card: {e}"));
                            }
                        } else {
                            let req = PostMessageRequest {
                                channel: target.channel.clone(),
                                text,
                                thread_ts: post_thread_default.clone(),
                                blocks: Some(blocks),
                            };
                            match api.chat_post_message(bot_token, &req) {
                                Ok(resp) => {
                                    if !resp.ts.trim().is_empty() {
                                        target.sla.progress_msg_ts = Some(resp.ts);
                                    }
                                }
                                Err(e) => {
                                    log_daemon(paths, &format!("failed to post stall card: {e}"));
                                }
                            }
                        }
                    }
                    SlaAction::TimeoutFallback { notice, stalled } => {
                        log_daemon(
                            paths,
                            &format!(
                                "SLA L4 timeout for {msg_id} (stalled={stalled}); clearing indicators"
                            ),
                        );
                        clear_reply_indicators(
                            paths,
                            api,
                            bot_token,
                            &target.channel,
                            &target.thread_ts,
                            target.source_ts.as_deref(),
                            target.eyes_attached,
                            target.status_active,
                        );
                        progress::clear_active_target(&target.worker_home, Some(msg_id));
                        progress::clear_turn_plan(&target.worker_home, Some(msg_id));
                        // Remove still-queued inbox file first so a timed-out queued turn
                        // never overwrites an active turn's abort signal.
                        let mut removed_from_inbox = false;
                        for (path, msg) in inbox::waiting(&target.worker_home) {
                            if msg.as_ref().is_some_and(|m| m.id == *msg_id) {
                                let _ = inbox::take(&target.worker_home, &path);
                                removed_from_inbox = true;
                            }
                        }
                        if stalled && !removed_from_inbox {
                            let _ = progress::write_abort(
                                &target.worker_home,
                                &progress::TurnAbort {
                                    schema: progress::PROGRESS_SCHEMA,
                                    msg_id: msg_id.clone(),
                                    requested_at_ms: now_epoch,
                                    reason: "sla_hard_timeout_stalled".into(),
                                },
                            );
                        }
                        if let Some(ref ts) = target.sla.progress_msg_ts {
                            if notice.is_empty() {
                                let _ = api.chat_delete(bot_token, &target.channel, ts);
                            } else {
                                let req = UpdateMessageRequest {
                                    channel: target.channel.clone(),
                                    ts: ts.clone(),
                                    text: notice,
                                    blocks: Some(vec![]),
                                };
                                if let Err(e) = api.chat_update(bot_token, &req) {
                                    log_daemon(
                                        paths,
                                        &format!("failed to update L4 timeout notice: {e}"),
                                    );
                                }
                            }
                        } else if !notice.is_empty() {
                            let req = PostMessageRequest {
                                channel: target.channel.clone(),
                                text: notice,
                                thread_ts: post_thread_default.clone(),
                                blocks: None,
                            };
                            if let Err(e) = api.chat_post_message(bot_token, &req) {
                                log_daemon(
                                    paths,
                                    &format!("failed to post L4 timeout notice: {e}"),
                                );
                            }
                        }
                        done.push(msg_id.clone());
                    }
                }
            }
        }
    }
    for id in done {
        pending_replies.remove(&id);
    }
    if dirty {
        persist_pending_replies(state, pending_replies);
    }
}

#[cfg(test)]
mod raw_api_error_tests {
    use super::*;
    use moss_core::slack::api::{
        AuthTestResponse, ConnectionsOpenResponse, ConversationOpenResponse, PostMessageResponse,
        UserInfoResponse,
    };
    use std::sync::Mutex;

    #[derive(Default)]
    struct CaptureApi {
        posted: Mutex<Vec<PostMessageRequest>>,
        reactions: Mutex<Vec<(String, String, String)>>,
    }

    impl SlackApi for CaptureApi {
        fn auth_test(&self, _bot_token: &str) -> Result<AuthTestResponse, SlackApiError> {
            Err(SlackApiError::SlackErrorCode("unimplemented".into()))
        }
        fn apps_connections_open(
            &self,
            _app_token: &str,
        ) -> Result<ConnectionsOpenResponse, SlackApiError> {
            Err(SlackApiError::SlackErrorCode("unimplemented".into()))
        }
        fn conversations_open(
            &self,
            _bot_token: &str,
            _user_id: &str,
        ) -> Result<ConversationOpenResponse, SlackApiError> {
            Err(SlackApiError::SlackErrorCode("unimplemented".into()))
        }
        fn users_info(
            &self,
            _bot_token: &str,
            _user_id: &str,
        ) -> Result<UserInfoResponse, SlackApiError> {
            Err(SlackApiError::SlackErrorCode("unimplemented".into()))
        }
        fn chat_post_message(
            &self,
            _bot_token: &str,
            req: &PostMessageRequest,
        ) -> Result<PostMessageResponse, SlackApiError> {
            self.posted.lock().unwrap().push(req.clone());
            Ok(PostMessageResponse {
                ts: "1700000000.000100".into(),
                channel: req.channel.clone(),
            })
        }
        fn chat_update(
            &self,
            _bot_token: &str,
            _req: &UpdateMessageRequest,
        ) -> Result<(), SlackApiError> {
            Ok(())
        }
        fn views_open(
            &self,
            _bot_token: &str,
            _trigger_id: &str,
            _view: &Value,
        ) -> Result<(), SlackApiError> {
            Ok(())
        }
        fn reactions_add(
            &self,
            _bot_token: &str,
            channel: &str,
            timestamp: &str,
            name: &str,
        ) -> Result<(), SlackApiError> {
            self.reactions.lock().unwrap().push((
                channel.to_string(),
                timestamp.to_string(),
                name.to_string(),
            ));
            Ok(())
        }
    }

    #[test]
    fn is_raw_backend_api_error_detects_all_patterns() {
        assert!(is_raw_backend_api_error(
            "API error (attempt 1): transient failure"
        ));
        assert!(is_raw_backend_api_error(
            "api error (attempt 3): context deadline exceeded"
        ));
        assert!(is_raw_backend_api_error(
            "request failed: Post \"https://example.invalid/v1/stream\": EOF"
        ));
        assert!(is_raw_backend_api_error(
            "request failed: Get \"https://example.invalid/models\": timeout"
        ));
        assert!(is_raw_backend_api_error(
            "dial tcp 198.51.100.1:443: i/o timeout"
        ));
        assert!(is_raw_backend_api_error(
            "dial tcp: lookup example.invalid: no such host"
        ));
        assert!(is_raw_backend_api_error(
            "dial tcp 127.0.0.1:443: connection refused"
        ));
        assert!(is_raw_backend_api_error(
            "dial tcp 198.51.100.2:443: connection reset by peer"
        ));
        assert!(is_raw_backend_api_error("⚠ NOT_FOUND (code 404): model"));
        assert!(is_raw_backend_api_error(
            "error calling streamGenerateContent endpoint"
        ));

        assert!(!is_raw_backend_api_error("All tests passed cleanly."));
        assert!(!is_raw_backend_api_error(
            "The API returned 200 OK for our healthcheck."
        ));
    }

    fn enqueue_reply_line(home: &Path, msg_id: &str, text: &str) {
        std::fs::create_dir_all(home).unwrap();
        let line = serde_json::json!({
            "schema": 1,
            "id": format!("reply-{msg_id}"),
            "at": rfc3339(now_ms()),
            "from": chat::FROM_MOSS,
            "reply_to": msg_id,
            "text": text,
        });
        std::fs::write(home.join("chat.jsonl"), format!("{line}\n")).unwrap();
    }

    fn make_pending(home: PathBuf, origin: TurnOrigin) -> PendingReply {
        let now = now_ms();
        PendingReply {
            worker_home: home,
            chat_key: ChatKey {
                team_id: "T000TEST".into(),
                channel_id: "D000OWNER".into(),
                thread_ts: None,
            },
            origin,
            channel: "D000OWNER".into(),
            thread_ts: String::new(),
            top_level_dm: true,
            source_ts: Some("1700000000.000001".into()),
            eyes_attached: false,
            status_active: false,
            queued_at: Instant::now(),
            queued_at_ms: now,
            sla: SlaTracker::new(now),
        }
    }

    #[test]
    fn raw_backend_api_error_suppressed_on_non_user_turn_and_sanitized_on_user_turn() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let paths = Paths::new(state);
        std::fs::create_dir_all(&paths.dir).unwrap();
        let home = moss::home_dir(state);
        let raw_err = "API error (attempt 2): request failed: Post \"https://api.example.invalid/v1:streamGenerateContent\": dial tcp 198.51.100.10:443: i/o timeout";

        // 1. Non-user (Internal) turn with explicit `[[say:D000OWNER]]`: MUST be suppressed completely.
        enqueue_reply_line(
            &home,
            "msg-internal",
            &format!("[[say:D000OWNER]] {raw_err}"),
        );
        let api = CaptureApi::default();
        let mut pending = HashMap::new();
        pending.insert(
            "msg-internal".to_string(),
            make_pending(home.clone(), TurnOrigin::Internal),
        );
        flush_moss_replies(&paths, &api, concat!("xox", "b-test"), &mut pending);
        assert!(pending.is_empty());
        assert!(
            api.posted.lock().unwrap().is_empty(),
            "non-user turn raw backend API error must never post to Slack"
        );

        // 2. Direct User turn: MUST NOT leak URLs/IPs/Go errors; must post friendly fallback.
        enqueue_reply_line(&home, "msg-user", raw_err);
        let api_user = CaptureApi::default();
        let mut pending_user = HashMap::new();
        pending_user.insert("msg-user".to_string(), make_pending(home, TurnOrigin::User));
        flush_moss_replies(&paths, &api_user, "xoxb-test", &mut pending_user);
        assert!(pending_user.is_empty());
        let posted = api_user.posted.lock().unwrap();
        assert_eq!(posted.len(), 1);
        let text = &posted[0].text;
        assert!(!text.contains("https://"));
        assert!(!text.contains("198.51.100.10"));
        assert!(!text.contains("dial tcp"));
        assert!(!text.contains("API error"));
        assert!(
            text.contains("刚才模型接口网络波动超时了")
                || text.contains("brief upstream network timeout"),
            "unexpected fallback text: {text}"
        );
    }

    #[test]
    fn redundant_ack_after_reaction_suppresses_mechanical_echoes_and_preserves_substantive_replies()
    {
        let ok = vec!["ok_hand".to_string()];
        let salute = vec!["saluting_face".to_string()];
        let eyes = vec!["eyes".to_string()];

        // Positive: real mechanical echoes paired with ack emojis MUST be suppressed.
        for (rx, msg) in [
            (&salute, "好，已让团队去 #2383 @XX 催一下。"),
            (&ok, "好，已顺手同步团队，免得重复建。"),
            (&ok, "都收到了，也已经转给团队，不会重复建。"),
            (
                &salute,
                "好，已让团队加进排除名单，后面早晚报不会再算作外部用户了。",
            ),
            (&eyes, "好，这就去查。"),
            (&eyes, "马上查一下。"),
            (&ok, "记下了，已安排。"),
            (&salute, "Got it, passing to the team."),
            (&eyes, "Looking into it now."),
            (&ok, "Noted!"),
            (&salute, "Done, passed it along."),
        ] {
            assert!(
                is_redundant_ack_after_reaction(rx, msg),
                "expected suppression for rx={rx:?}, msg={msg:?}"
            );
        }

        // Negative safety checks: MUST NEVER suppress questions, links, >45 chars,
        // multi-line replies, non-ack reactions, concrete outcomes, or recommendations.
        let non_ack = vec!["tada".to_string()];
        let joy = vec!["joy".to_string()];
        let fire = vec!["fire".to_string()];
        let empty_rx: Vec<String> = Vec::new();
        let over_45 =
            "好，已让团队去查一下今天下午的全部发布记录，同时核对上下游网关、缓存和数据库节点的监控延迟指标。";
        assert!(over_45.chars().count() > 45);

        for (rx, msg) in [
            (&ok, "收到，要顺便帮你看看日志吗？"),
            (&ok, "Got it, should I also check staging?"),
            (&ok, "收到，详情见 https://example.invalid/pr/42"),
            (&ok, "Got it, see <https://example.invalid/run/9>"),
            (&ok, over_45),
            (&ok, "收到。\n顺便发现接口延迟偏高。"),
            (&non_ack, "好，已转给团队。"),
            (&fire, "Got it, passing to the team."),
            (&joy, "收到，已安排。"),
            (&empty_rx, "好，已让团队去催一下。"),
            (&ok, "已上线验真，全绿。"),
            (&ok, "收到，已上线验真，全绿。"),
            (&ok, "收到，查到了根因在配置项。"),
            (&ok, "收到，不过我建议先跑回归。"),
            (&ok, "Got it, but build failed with 5xx error."),
            (&ok, "Got it — shipped and ready."),
            (&ok, "On its own this looks fine."),
        ] {
            assert!(
                !is_redundant_ack_after_reaction(rx, msg),
                "must NOT suppress rx={rx:?}, msg={msg:?}"
            );
        }
    }

    #[test]
    fn flush_moss_replies_suppresses_redundant_ack_text_while_still_sending_reaction() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let paths = Paths::new(state);
        std::fs::create_dir_all(&paths.dir).unwrap();
        let home = moss::home_dir(state);

        // 1. User turn with ack reaction + mechanical echo -> reaction sent, ZERO text posted.
        enqueue_reply_line(
            &home,
            "msg-ack-suppress",
            "[[react:saluting_face]] 好，已让团队去 #2383 @XX 催一下。",
        );
        let api = CaptureApi::default();
        let mut pending = HashMap::new();
        pending.insert(
            "msg-ack-suppress".to_string(),
            make_pending(home.clone(), TurnOrigin::User),
        );
        flush_moss_replies(&paths, &api, concat!("xox", "b-test"), &mut pending);
        assert!(pending.is_empty());
        assert!(
            api.posted.lock().unwrap().is_empty(),
            "redundant mechanical ack bubble must be suppressed when ack reaction is attached"
        );
        let rx = api.reactions.lock().unwrap();
        assert_eq!(rx.len(), 1);
        assert_eq!(rx[0].2, "saluting_face");
        drop(rx);

        // 2. User turn with ack reaction + concrete shipped outcome -> reaction AND text BOTH sent.
        enqueue_reply_line(
            &home,
            "msg-ack-substantive",
            "[[react:ok_hand]] 收到，已上线验真，全绿。",
        );
        let api_sub = CaptureApi::default();
        let mut pending_sub = HashMap::new();
        pending_sub.insert(
            "msg-ack-substantive".to_string(),
            make_pending(home, TurnOrigin::User),
        );
        flush_moss_replies(&paths, &api_sub, concat!("xox", "b-test"), &mut pending_sub);
        assert!(pending_sub.is_empty());
        assert_eq!(api_sub.reactions.lock().unwrap().len(), 1);
        assert_eq!(api_sub.posted.lock().unwrap().len(), 1);
    }
}
