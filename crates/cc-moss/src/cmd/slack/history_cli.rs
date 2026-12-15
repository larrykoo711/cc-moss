#[allow(unused_imports)]
use super::*;

pub(super) const HISTORY_DEFAULT_SINCE: &str = "24h";
pub(super) const HISTORY_MAX_SINCE_SECS: i64 = 30 * 24 * 60 * 60;
pub(super) const HISTORY_DEFAULT_LIMIT: usize = 20;
pub(super) const HISTORY_MAX_LIMIT: usize = 30;
pub(super) const HISTORY_API_PAGE_LIMIT: usize = 50;
pub(super) const HISTORY_MAX_API_PAGES: usize = 3;
pub(super) const HISTORY_MAX_RAW_SCAN: usize = 150;
pub(super) const HISTORY_MAX_OUTPUT_CHARS: usize = 8_000;

/// Parse a `--since` duration (`<N>m`, `<N>h`, `<N>d`), bounded to `1s..=30d`.
pub(super) fn parse_history_since_secs(raw: &str) -> Result<i64> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() < 2 {
        bail!("invalid --since `{raw}`: expected duration like 2h, 24h, or 7d");
    }
    let (num_str, unit) = s.split_at(s.len() - 1);
    let n: i64 = num_str.parse().map_err(|_| {
        anyhow::anyhow!("invalid --since `{raw}`: expected positive integer + m|h|d")
    })?;
    if n <= 0 {
        bail!("invalid --since `{raw}`: duration must be positive");
    }
    let mult: i64 = match unit {
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => bail!("invalid --since `{raw}`: unit must be m, h, or d (e.g. 2h, 24h, 7d)"),
    };
    let secs = n
        .checked_mul(mult)
        .ok_or_else(|| anyhow::anyhow!("--since `{raw}` overflows"))?;
    if secs > HISTORY_MAX_SINCE_SECS {
        bail!("--since `{raw}` exceeds maximum lookback window of 30d");
    }
    Ok(secs)
}

pub(super) fn detect_worker_bound_channel(
    state: &Path,
    cwd: &Path,
) -> Result<(bool, Option<String>)> {
    let cwd_cid =
        crate::cmd::brain::detect_worker_scope_from_cwd(state, cwd).and_then(|s| match s {
            moss_core::brain::CallerScope::Channel(cid) => Some(cid),
            _ => None,
        });
    let env_worker_ch = std::env::var(crate::cmd::moss_worker::WORKER_CHANNEL_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let env_scope_ch = std::env::var(crate::cmd::moss_worker::BRAIN_SCOPE_ENV)
        .ok()
        .and_then(
            |raw| match moss_core::brain::CallerScope::parse(raw.trim()) {
                Ok(moss_core::brain::CallerScope::Channel(cid)) => Some(cid),
                _ => None,
            },
        );
    let is_worker = crate::cmd::moss_worker::is_worker_context()
        || moss_core::moss::guard::is_worker_context()
        || cwd_cid.is_some()
        || env_worker_ch.is_some();
    if !is_worker {
        return Ok((false, None));
    }

    let mut canonical: Option<String> = None;
    for candidate in [cwd_cid, env_scope_ch, env_worker_ch].into_iter().flatten() {
        if let Some(ref existing) = canonical {
            if existing != &candidate {
                bail!("conflicting Plane B worker channel scopes (`{existing}` vs `{candidate}`); refusing fail-closed");
            }
        } else {
            canonical = Some(candidate);
        }
    }
    Ok((true, canonical))
}

pub(super) fn resolve_history_channel(
    state: &Path,
    requested: Option<&str>,
    cfg: &Config,
    is_worker: bool,
    worker_bound_channel: Option<&str>,
) -> Result<String> {
    let req = requested.map(str::trim).filter(|s| !s.is_empty());
    if is_worker {
        let Some(bound) = worker_bound_channel
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            bail!("Plane B worker has no verifiable bound Slack channel; refusing fail-closed");
        };
        if !is_valid_slack_home_channel_id(bound) {
            bail!(
                "Plane B worker bound channel `{bound}` is not a valid shared channel (C.../G...)"
            );
        }
        if let Some(r) = req {
            if r != bound {
                bail!("Plane B worker is locked to channel `{bound}`; refusing access to `{r}`");
            }
        }
        if !is_channel_active_for_bot_and_owner(state, cfg, bound) {
            bail!("channel `{bound}` is not an active authorized channel (bot and Owner must both be members)");
        }
        return Ok(bound.to_string());
    }

    let Some(cid) = req else {
        bail!("--channel <C...|G...> is required outside a Plane B channel worker");
    };
    if cid.starts_with('D') {
        bail!("DM channels (`{cid}`) are blocked in `cc-moss slack history`; specify an authorized shared channel (C.../G...)");
    }
    if !is_valid_slack_home_channel_id(cid) {
        bail!("invalid Slack channel ID `{cid}` (expected C... or G...)");
    }
    if !is_channel_active_for_bot_and_owner(state, cfg, cid) {
        bail!("channel `{cid}` is not an active authorized channel (bot and Owner must both be members)");
    }
    Ok(cid.to_string())
}

#[derive(Debug, Clone, serde::Serialize)]
pub(super) struct HistoryMessageOut {
    pub(super) ts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) thread_ts: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bot_id: Option<String>,
    pub(super) text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) files: Vec<moss_core::slack::api::SlackFileSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) attachments_summary: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct HistoryOutput {
    pub(super) channel_id: String,
    pub(super) thread_ts: Option<String>,
    pub(super) since: String,
    pub(super) query: Option<String>,
    pub(super) messages: Vec<HistoryMessageOut>,
    pub(super) rendered_text: String,
    pub(super) truncated: bool,
    pub(super) has_more: bool,
    pub(super) next_before_ts: Option<String>,
}

pub(super) fn ts_sort_tuple(ts: &str) -> (u64, u64) {
    let mut parts = ts.trim().split('.');
    let secs = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let micros = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    (secs, micros)
}

pub(super) fn format_history_line(m: &HistoryMessageOut) -> String {
    let speaker = m
        .user_id
        .as_deref()
        .map(str::to_string)
        .or_else(|| m.bot_id.as_deref().map(|b| format!("bot:{b}")))
        .unwrap_or_else(|| "unknown".to_string());
    let mut parts: Vec<String> = Vec::new();
    let body = m.text.trim();
    if !body.is_empty() {
        parts.push(body.to_string());
    }
    for f in &m.files {
        let mime = f.mimetype.as_deref().unwrap_or("unknown");
        let size = f
            .size
            .map(|sz| format!("{sz}B"))
            .unwrap_or_else(|| "?".to_string());
        parts.push(format!("[file: {}, {}, {}]", f.name, mime, size));
    }
    for att in &m.attachments_summary {
        if !att.is_empty() {
            parts.push(format!("[attachment: {att}]"));
        }
    }
    let content = parts.join(" ");
    let thread_tag = m
        .thread_ts
        .as_deref()
        .filter(|t| *t != m.ts.as_str())
        .map(|t| format!(" thread:{t}"))
        .unwrap_or_default();
    format!("[{}{thread_tag}] {speaker}: {content}", m.ts)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_history_query(
    state: &Path,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    args: &HistoryArgs,
    is_worker: bool,
    worker_bound_channel: Option<&str>,
    now_secs: i64,
) -> Result<HistoryOutput> {
    let channel_id = resolve_history_channel(
        state,
        args.channel.as_deref(),
        cfg,
        is_worker,
        worker_bound_channel,
    )?;
    let since_label = args
        .since
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(HISTORY_DEFAULT_SINCE)
        .to_string();
    let since_secs = parse_history_since_secs(&since_label)?;
    let oldest = format!("{}.000000", now_secs.saturating_sub(since_secs));

    let thread_ts = match args
        .thread
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(ts) => {
            routing::validate_thread_ts(ts)?;
            Some(ts.to_string())
        }
        None => None,
    };
    let before_ts = match args
        .before
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(ts) => {
            routing::validate_thread_ts(ts)?;
            Some(ts.to_string())
        }
        None => None,
    };
    let limit = args
        .limit
        .unwrap_or(HISTORY_DEFAULT_LIMIT)
        .clamp(1, HISTORY_MAX_LIMIT);
    let query_norm = args
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    let mut seen_ts: HashSet<String> = HashSet::new();
    let mut matched: Vec<HistoryMessageOut> = Vec::new();
    let mut raw_scanned = 0usize;
    let mut cursor: Option<String> = None;
    let mut api_has_more = false;
    let mut oldest_scanned_ts: Option<String> = None;

    for _ in 0..HISTORY_MAX_API_PAGES {
        if raw_scanned >= HISTORY_MAX_RAW_SCAN {
            api_has_more = true;
            break;
        }
        let remaining_scan = HISTORY_MAX_RAW_SCAN - raw_scanned;
        let page_size = HISTORY_API_PAGE_LIMIT.min(remaining_scan);
        let page = if let Some(ref root) = thread_ts {
            api.conversations_replies_page(
                bot_token,
                &channel_id,
                root,
                page_size,
                Some(&oldest),
                before_ts.as_deref(),
                cursor.as_deref(),
            )
        } else {
            api.conversations_history(
                bot_token,
                &channel_id,
                page_size,
                Some(&oldest),
                before_ts.as_deref(),
                cursor.as_deref(),
            )
        }
        .map_err(|e| {
            anyhow::anyhow!(
                "Slack history query failed: {}",
                redact_text(&e.to_string())
            )
        })?;

        let mut hit_raw_cap = false;
        for msg in page.messages {
            if raw_scanned >= HISTORY_MAX_RAW_SCAN {
                hit_raw_cap = true;
                break;
            }
            raw_scanned += 1;
            if !seen_ts.insert(msg.ts.clone()) {
                continue;
            }
            if oldest_scanned_ts
                .as_deref()
                .is_none_or(|prev| ts_sort_tuple(&msg.ts) < ts_sort_tuple(prev))
            {
                oldest_scanned_ts = Some(msg.ts.clone());
            }
            if let Some(ref sub) = msg.subtype {
                if !matches!(
                    sub.as_str(),
                    "file_share" | "thread_broadcast" | "bot_message"
                ) {
                    continue;
                }
            }
            let safe_text = redact_text(&msg.text).replace('\r', "").trim().to_string();
            let safe_files: Vec<moss_core::slack::api::SlackFileSummary> = msg
                .files
                .into_iter()
                .map(|f| moss_core::slack::api::SlackFileSummary {
                    name: redact_text(&f.name),
                    mimetype: f.mimetype.map(|m| redact_text(&m)),
                    size: f.size,
                })
                .collect();
            let safe_atts: Vec<String> = msg
                .attachments_summary
                .into_iter()
                .map(|a| redact_text(&a))
                .filter(|a| !a.trim().is_empty())
                .collect();
            if safe_text.is_empty() && safe_files.is_empty() && safe_atts.is_empty() {
                continue;
            }
            if let Some(ref q) = query_norm {
                let text_hit = safe_text.to_ascii_lowercase().contains(q);
                let file_hit = safe_files
                    .iter()
                    .any(|f| f.name.to_ascii_lowercase().contains(q));
                let att_hit = safe_atts.iter().any(|a| a.to_ascii_lowercase().contains(q));
                if !text_hit && !file_hit && !att_hit {
                    continue;
                }
            }
            matched.push(HistoryMessageOut {
                ts: msg.ts,
                thread_ts: msg.thread_ts,
                user_id: msg.user_id,
                bot_id: msg.bot_id,
                text: safe_text,
                files: safe_files,
                attachments_summary: safe_atts,
            });
        }

        api_has_more = page.has_more || hit_raw_cap;
        if matched.len() >= limit && thread_ts.is_none() {
            break;
        }
        match page.next_cursor {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => cursor = Some(next),
            _ => break,
        }
    }

    matched.sort_by_key(|m| ts_sort_tuple(&m.ts));
    let mut has_more = api_has_more;
    if matched.len() > limit {
        matched = matched.split_off(matched.len() - limit);
        has_more = true;
    }

    // Enforce hard 8_000-char output budget, preserving the most recent chronological messages.
    let mut kept_rev: Vec<(HistoryMessageOut, String)> = Vec::new();
    let mut used_chars = 0usize;
    let mut truncated = false;
    for msg in matched.into_iter().rev() {
        let mut line = format_history_line(&msg);
        let max_single = HISTORY_MAX_OUTPUT_CHARS.saturating_sub(64);
        if line.chars().count() > max_single {
            line = format!("{}…", line.chars().take(max_single).collect::<String>());
            truncated = true;
        }
        let line_len = line.chars().count() + 1;
        if used_chars + line_len > HISTORY_MAX_OUTPUT_CHARS {
            truncated = true;
            has_more = true;
            if kept_rev.is_empty() {
                let clipped: String = line.chars().take(HISTORY_MAX_OUTPUT_CHARS).collect();
                kept_rev.push((msg, clipped));
            }
            break;
        }
        used_chars += line_len;
        kept_rev.push((msg, line));
    }
    kept_rev.reverse();

    let (messages, lines): (Vec<HistoryMessageOut>, Vec<String>) = kept_rev.into_iter().unzip();
    let next_before_ts = if has_more {
        messages.first().map(|m| m.ts.clone()).or(oldest_scanned_ts)
    } else {
        None
    };

    let raw_body = if lines.is_empty() {
        "(no matching messages in window)".to_string()
    } else {
        lines.join("\n")
    };
    let rendered_text = moss_core::slack::untrusted::wrap_untrusted_content(
        &moss_core::slack::untrusted::UntrustedSource::SlackChannelHistory {
            channel_id: channel_id.clone(),
        },
        &raw_body,
    )
    .wrapped;

    Ok(HistoryOutput {
        channel_id,
        thread_ts,
        since: since_label,
        query: args
            .query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        messages,
        rendered_text,
        truncated,
        has_more,
        next_before_ts,
    })
}

pub(super) fn load_history_bot_token() -> Result<String> {
    if let Some(tok) = std::env::var("CC_MOSS_SLACK_BOT_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Ok(tok);
    }
    let store = keychain::default_store();
    let tokens = keychain::load_tokens(&*store).map_err(|e| {
        anyhow::anyhow!(
            "cannot load Slack bot token: {}",
            redact_text(&e.to_string())
        )
    })?;
    Ok(tokens.bot_token)
}

pub(super) fn cmd_history(args: HistoryArgs) -> Result<()> {
    let state = effective_state_dir();
    let cfg_path = effective_config_path();
    let cfg = Config::load_from(&cfg_path).unwrap_or_default();
    let cwd = std::env::current_dir()?;
    let (is_worker, worker_bound_channel) = detect_worker_bound_channel(&state, &cwd)?;
    let bot_token = load_history_bot_token()?;
    let api = HttpSlackApi::from_env();
    let out = execute_history_query(
        &state,
        &api,
        &bot_token,
        &cfg,
        &args,
        is_worker,
        worker_bound_channel.as_deref(),
        now_ms() / 1000,
    )?;

    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "untrusted": true,
                "channel_id": out.channel_id,
                "thread_ts": out.thread_ts,
                "since": out.since,
                "query": out.query,
                "count": out.messages.len(),
                "truncated": out.truncated,
                "has_more": out.has_more,
                "next_before_ts": out.next_before_ts,
                "messages": out.messages,
            }))?
        );
    } else {
        println!("{}", out.rendered_text);
        if let Some(ref next_ts) = out.next_before_ts {
            eprintln!("(more messages available; pass --before {next_ts} to paginate earlier)");
        }
    }
    Ok(())
}
