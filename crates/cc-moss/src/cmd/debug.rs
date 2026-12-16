//! `cc-moss debug`: opt-in Debug Mode and structured Flight Recorder CLI.
//!
//! Subcommands:
//! - `on` / `off` / `status`: toggle opt-in debug mode (with TTL & module filter) or inspect live status
//! - `tail`: read or follow (`--follow`) filtered flight-recorder events
//! - `emit`: record one structured event (used by macOS App, hooks, and scripts)
//! - `report`: build an aggregated Markdown/JSON diagnostic summary
//! - `bundle`: package redacted diagnostics, snapshots, logs, and optional macOS oslog into a `0600` zip/tar.gz
//! - `collect`: multi-device SSH fleet diagnostic collector
//! - `clean`: prune aged flight-recorder logs (and optionally bundles/reports)

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use moss_core::config::{config_path, Config};
use moss_core::debug::{
    build_report, bundles_dir, clean_logs, compute_status, day_file_name, ensure_log_dir,
    flight_recorder_dir, invalidate_config_cache, log_dir, parse_duration_secs, parse_env_override,
    parse_ttl_secs, read_events, record_event_with_override, reports_dir, sanitize_json_value,
    short_host_label, DebugEvent, DebugLevel, DebugReport, DebugStatus, EventFilter,
};
use moss_core::fs_atomic::write_atomic_private;
use moss_core::moss::inspect::redact;
use moss_core::slot::{now_ms, rfc3339};
use moss_core::store_dir;
use serde::Serialize;
use serde_json::{json, Value};

pub const JSON_SCHEMA: u32 = 1;
const TAIL_POLL_INTERVAL: Duration = Duration::from_millis(400);
const LOG_TAIL_LINES: usize = 400;
const MAX_OSLOG_BYTES: usize = 2 * 1024 * 1024;
const MAX_HOST_LEN: usize = 128;

pub enum DebugAction {
    On {
        ttl: String,
        modules: Option<String>,
        include_snippets: bool,
        json: bool,
    },
    Off {
        json: bool,
    },
    Status {
        json: bool,
    },
    Tail {
        component: Option<String>,
        level: Option<String>,
        trace: Option<String>,
        slot: Option<String>,
        lines: usize,
        follow: bool,
        json: bool,
    },
    Emit {
        component: String,
        level: String,
        event: String,
        trace: Option<String>,
        slot: Option<String>,
        decision: Option<String>,
        reason: Option<String>,
        duration_ms: Option<u64>,
        data: Option<String>,
        json: bool,
    },
    Report {
        since: String,
        save: bool,
        json: bool,
    },
    Bundle {
        since: String,
        out: Option<PathBuf>,
        oslog: Option<PathBuf>,
        json: bool,
    },
    Collect {
        hosts: String,
        since: String,
        bundles: bool,
        out: Option<PathBuf>,
        json: bool,
    },
    Clean {
        keep_days: u32,
        include_bundles: bool,
        json: bool,
    },
}

pub fn run(action: DebugAction) -> Result<()> {
    match action {
        DebugAction::On {
            ttl,
            modules,
            include_snippets,
            json,
        } => cmd_on(&ttl, modules.as_deref(), include_snippets, json),
        DebugAction::Off { json } => cmd_off(json),
        DebugAction::Status { json } => cmd_status(json),
        DebugAction::Tail {
            component,
            level,
            trace,
            slot,
            lines,
            follow,
            json,
        } => cmd_tail(component, level, trace, slot, lines, follow, json),
        DebugAction::Emit {
            component,
            level,
            event,
            trace,
            slot,
            decision,
            reason,
            duration_ms,
            data,
            json,
        } => cmd_emit(
            component,
            level,
            event,
            trace,
            slot,
            decision,
            reason,
            duration_ms,
            data,
            json,
        ),
        DebugAction::Report { since, save, json } => cmd_report(&since, save, json),
        DebugAction::Bundle {
            since,
            out,
            oslog,
            json,
        } => cmd_bundle(&since, out, oslog, json),
        DebugAction::Collect {
            hosts,
            since,
            bundles,
            out,
            json,
        } => cmd_collect(&hosts, &since, bundles, out, json),
        DebugAction::Clean {
            keep_days,
            include_bundles,
            json,
        } => cmd_clean(keep_days, include_bundles, json),
    }
}

fn effective_state_dir() -> PathBuf {
    if std::env::var_os("CC_MOSS_STATE_DIR").is_some_and(|v| !v.is_empty()) {
        store_dir::state_dir()
    } else {
        super::daemon::state()
    }
}

// ------------------------------------------------------------------ on / off / status

fn cmd_on(ttl: &str, modules: Option<&str>, include_snippets: bool, as_json: bool) -> Result<()> {
    let state_dir = effective_state_dir();
    super::proactive::refuse_any_agent_role(&state_dir, "toggle cc-moss debug mode (`debug on`)")?;

    let ttl_secs = parse_ttl_secs(ttl)?;
    let now = now_ms();
    let expires_at_ms = match ttl_secs {
        Some(secs) => {
            let delta = i64::try_from(secs.saturating_mul(1000)).unwrap_or(i64::MAX);
            now.saturating_add(delta)
        }
        None => 0,
    };

    let cfg_file = config_path();
    super::config::store_at(&cfg_file, "debug.enabled", "true")?;
    super::config::store_at(&cfg_file, "debug.expires_at_ms", &expires_at_ms.to_string())?;
    super::config::store_at(
        &cfg_file,
        "debug.include_snippets",
        if include_snippets { "true" } else { "false" },
    )?;
    if let Some(mods) = modules {
        super::config::store_at(&cfg_file, "debug.modules", mods)?;
    }

    invalidate_config_cache();
    let cfg = Config::load().unwrap_or_default();
    let log_root = log_dir();

    let ev = DebugEvent::builder(DebugLevel::Info, "cli", "debug_enabled")
        .ts_ms(now)
        .decision("allow")
        .data(json!({
            "ttl": ttl,
            "expires_at_ms": expires_at_ms,
            "include_snippets": include_snippets,
            "modules": cfg.debug.modules,
        }))
        .build();
    let _ = record_event_with_override(&log_root, &cfg.debug, parse_env_override().as_ref(), ev);

    let status = compute_status(&log_root, &cfg.debug, now_ms());
    if as_json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }

    let ttl_text = format_remaining_ttl(status.remaining_secs);
    let mods_text = if status.modules.is_empty() {
        tr!("all", "全部").to_string()
    } else {
        status.modules.join(", ")
    };
    println!(
        "{}",
        tr!(
            format!("Debug mode enabled (TTL: {ttl_text}, modules: {mods_text})."),
            format!("已开启调试模式（有效期：{ttl_text}，模块：{mods_text}）。")
        )
    );
    println!(
        "{}",
        tr!(
            format!("Logs: {}", status.log_dir),
            format!("日志目录：{}", status.log_dir)
        )
    );
    Ok(())
}

fn cmd_off(as_json: bool) -> Result<()> {
    let state_dir = effective_state_dir();
    super::proactive::refuse_any_agent_role(&state_dir, "toggle cc-moss debug mode (`debug off`)")?;

    let cfg_file = config_path();
    super::config::store_at(&cfg_file, "debug.enabled", "false")?;
    super::config::store_at(&cfg_file, "debug.expires_at_ms", "0")?;

    invalidate_config_cache();
    let cfg = Config::load().unwrap_or_default();
    let log_root = log_dir();
    let status = compute_status(&log_root, &cfg.debug, now_ms());

    if as_json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }

    println!(
        "{}",
        tr!(
            "Debug mode disabled. Always-on warn/error anomaly capture stays active.",
            "已关闭调试模式。常驻 warn/error 异常捕获仍保持开启。"
        )
    );
    if let Some(ref ov) = status.env_override {
        println!(
            "{}",
            tr!(
                format!("Note: CC_MOSS_DEBUG={ov} environment override is currently active."),
                format!("注意：当前环境变量 CC_MOSS_DEBUG={ov} 正在覆盖配置文件。")
            )
        );
    }
    Ok(())
}

fn cmd_status(as_json: bool) -> Result<()> {
    let cfg = Config::load().unwrap_or_default();
    let log_root = log_dir();
    let status = compute_status(&log_root, &cfg.debug, now_ms());

    if as_json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }

    print_status_human(&status);
    Ok(())
}

fn print_status_human(s: &DebugStatus) {
    let state_label = if s.enabled {
        tr!("active", "已开启")
    } else {
        tr!(
            "off (always-on warn/error only)",
            "已关闭（仅常驻 warn/error）"
        )
    };
    println!("{}: {state_label}", tr!("Debug mode", "调试模式"));
    if s.enabled {
        println!(
            "{}: {}",
            tr!("TTL remaining", "剩余有效期"),
            format_remaining_ttl(s.remaining_secs)
        );
    }
    if let Some(ref ov) = s.env_override {
        println!(
            "{}: CC_MOSS_DEBUG={ov}",
            tr!("Env override", "环境变量覆盖")
        );
    }
    if !s.modules.is_empty() {
        println!("{}: {}", tr!("Modules", "模块过滤"), s.modules.join(", "));
    }
    println!("{}: {}", tr!("Log dir", "日志目录"), s.log_dir);
    println!(
        "{}: {} ({}, max {}d / {})",
        tr!("Flight recorder", "飞行记录"),
        tr!(
            format!("{} file(s)", s.file_count),
            format!("{} 个文件", s.file_count)
        ),
        format_bytes(s.total_bytes),
        s.max_days,
        format_bytes(s.max_bytes)
    );
    println!(
        "{}: {} total · {} error(s) · {} warning(s)",
        tr!("Last 24h", "近 24 小时"),
        s.events_24h,
        s.errors_24h,
        s.warnings_24h
    );
    if let Some(ref summary) = s.last_error_summary {
        let at = s.last_error_at.as_deref().unwrap_or("-");
        println!("{}: [{at}] {summary}", tr!("Last error", "最近错误"));
    }
}

fn format_remaining_ttl(remaining_secs: Option<u64>) -> String {
    match remaining_secs {
        None => tr!("no expiry", "永不过期").to_string(),
        Some(0) => tr!("expired", "已过期").to_string(),
        Some(secs) => {
            let days = secs / 86_400;
            let hours = (secs % 86_400) / 3_600;
            let mins = (secs % 3_600) / 60;
            if days > 0 {
                format!("{days}d {hours}h")
            } else if hours > 0 {
                format!("{hours}h {mins}m")
            } else if mins > 0 {
                format!("{mins}m")
            } else {
                format!("{secs}s")
            }
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    if bytes >= GIB {
        format!("{:.2} GiB", bytes as f64 / GIB as f64)
    } else if bytes >= MIB {
        format!("{:.2} MiB", bytes as f64 / MIB as f64)
    } else if bytes >= KIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else {
        format!("{bytes} B")
    }
}

// ------------------------------------------------------------------ tail

#[allow(clippy::too_many_arguments)]
fn cmd_tail(
    component: Option<String>,
    level: Option<String>,
    trace: Option<String>,
    slot: Option<String>,
    lines: usize,
    follow: bool,
    as_json: bool,
) -> Result<()> {
    let min_level = match level {
        Some(ref raw) => match DebugLevel::parse(raw) {
            Some(lvl) => Some(lvl),
            None => bail!("invalid debug level `{raw}`; expected one of: debug, info, warn, error"),
        },
        None => None,
    };

    let filter = EventFilter {
        since_ms: None,
        component,
        min_level,
        trace_id: trace,
        slot_id: slot,
        limit: Some(lines),
    };
    let log_root = log_dir();

    if !follow {
        let events = read_events(&log_root, &filter)?;
        let mut out = std::io::stdout().lock();
        if events.is_empty() && !as_json {
            let _ = write_line_or_broken_pipe(
                &mut out,
                tr!(
                    "No matching flight-recorder events.",
                    "没有匹配的飞行记录事件。"
                ),
            )?;
            return Ok(());
        }
        for ev in &events {
            let line = format_event_line(ev, as_json)?;
            if !write_line_or_broken_pipe(&mut out, &line)? {
                return Ok(());
            }
        }
        return Ok(());
    }

    run_tail_follow(&log_root, &filter, as_json)
}

fn run_tail_follow(log_root: &Path, filter: &EventFilter, as_json: bool) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register(sig, Arc::clone(&stop));
    }

    let fr_dir = flight_recorder_dir(log_root);
    let mut current_day = day_file_name(now_ms());
    let mut current_path = fr_dir.join(&current_day);

    // Capture current file length BEFORE reading initial backlog so we don't duplicate
    // already-printed lines, while starting cleanly at the end of the file.
    let mut offset = fs::metadata(&current_path).map(|m| m.len()).unwrap_or(0);

    let initial = read_events(log_root, filter)?;
    let mut last_ts_ms = initial.last().map(|e| e.ts_ms).unwrap_or(0);
    {
        let mut out = std::io::stdout().lock();
        for ev in &initial {
            let line = format_event_line(ev, as_json)?;
            if !write_line_and_flush(&mut out, &line)? {
                return Ok(());
            }
        }
    }

    while !stop.load(Ordering::Relaxed) && !stdout_pipe_closed() {
        let today = day_file_name(now_ms());
        if today != current_day {
            // Drain any remaining lines on the previous day file before rolling over.
            if !drain_new_lines(&current_path, &mut offset, filter, as_json, &mut last_ts_ms)? {
                return Ok(());
            }
            current_day = today;
            current_path = fr_dir.join(&current_day);
            offset = 0;
        }

        if !drain_new_lines(&current_path, &mut offset, filter, as_json, &mut last_ts_ms)? {
            return Ok(());
        }

        // Sleep in small slices so SIGINT/SIGTERM wakes promptly.
        let mut waited = Duration::ZERO;
        let slice = Duration::from_millis(50);
        while waited < TAIL_POLL_INTERVAL {
            if stop.load(Ordering::Relaxed) || stdout_pipe_closed() {
                return Ok(());
            }
            let step = (TAIL_POLL_INTERVAL - waited).min(slice);
            std::thread::sleep(step);
            waited += step;
        }
    }
    Ok(())
}

fn drain_new_lines(
    path: &Path,
    offset: &mut u64,
    filter: &EventFilter,
    as_json: bool,
    last_ts_ms: &mut i64,
) -> Result<bool> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(true);
    };
    if !meta.file_type().is_file() {
        return Ok(true);
    }
    let len = meta.len();
    if len < *offset {
        // File was trimmed or recreated; restart from beginning.
        *offset = 0;
    }
    if len == *offset {
        return Ok(true);
    }

    let Ok(mut file) = File::open(path) else {
        return Ok(true);
    };
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return Ok(true);
    }

    let mut reader = BufReader::new(file);
    let mut buf = String::new();
    let mut out = std::io::stdout().lock();

    loop {
        buf.clear();
        let bytes_read = reader.read_line(&mut buf).unwrap_or(0);
        if bytes_read == 0 {
            break;
        }
        // Only advance past complete newline-terminated lines to avoid partial JSON reads.
        if !buf.ends_with('\n') {
            break;
        }
        *offset = offset.saturating_add(bytes_read as u64);
        let trimmed = buf.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(ev) = serde_json::from_str::<DebugEvent>(trimmed) else {
            continue;
        };
        if !event_matches_filter(&ev, filter) {
            continue;
        }
        if ev.ts_ms < *last_ts_ms {
            // Avoid re-printing earlier lines after a file trim reset.
            continue;
        }
        *last_ts_ms = ev.ts_ms;
        let line = format_event_line(&ev, as_json)?;
        if !write_line_and_flush(&mut out, &line)? {
            return Ok(false);
        }
    }

    Ok(true)
}

fn event_matches_filter(ev: &DebugEvent, filter: &EventFilter) -> bool {
    if let Some(since) = filter.since_ms {
        if ev.ts_ms < since {
            return false;
        }
    }
    if let Some(min_level) = filter.min_level {
        if ev.level < min_level {
            return false;
        }
    }
    if let Some(ref comp) = filter.component {
        let needle = comp.trim();
        if !needle.is_empty() && !ev.component.eq_ignore_ascii_case(needle) {
            return false;
        }
    }
    if let Some(ref tid) = filter.trace_id {
        let needle = tid.trim();
        if !needle.is_empty() && ev.trace_id.as_deref() != Some(needle) {
            return false;
        }
    }
    if let Some(ref sid) = filter.slot_id {
        let needle = sid.trim();
        if !needle.is_empty() && ev.slot_id.as_deref() != Some(needle) {
            return false;
        }
    }
    true
}

fn format_event_line(ev: &DebugEvent, as_json: bool) -> Result<String> {
    if as_json {
        return Ok(serde_json::to_string(ev)?);
    }
    let hms = extract_hms(&ev.ts);
    let level = match ev.level {
        DebugLevel::Debug => "DEBUG",
        DebugLevel::Info => "INFO ",
        DebugLevel::Warn => "WARN ",
        DebugLevel::Error => "ERROR",
    };
    let mut parts = vec![format!("[{hms}] {level} {}/{}", ev.component, ev.event)];
    if let Some(ref d) = ev.decision {
        parts.push(format!("decision={d}"));
    }
    if let Some(ref r) = ev.reason {
        parts.push(format!("reason={r}"));
    }
    if let Some(ms) = ev.duration_ms {
        parts.push(format!("({ms}ms)"));
    }
    if let Some(ref sid) = ev.slot_id {
        parts.push(format!("slot={sid}"));
    }
    if let Some(ref tid) = ev.trace_id {
        parts.push(format!("trace={tid}"));
    }
    Ok(parts.join(" "))
}

fn extract_hms(rfc3339_ts: &str) -> &str {
    // Format is `YYYY-MM-DDTHH:MM:SSZ` (or with fractional seconds)
    if let Some((_, rest)) = rfc3339_ts.split_once('T') {
        if rest.len() >= 8 {
            return &rest[..8];
        }
    }
    rfc3339_ts
}

fn write_line_or_broken_pipe(out: &mut impl Write, line: &str) -> Result<bool> {
    if let Err(err) = writeln!(out, "{line}") {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            return Ok(false);
        }
        return Err(err.into());
    }
    Ok(true)
}

fn write_line_and_flush(out: &mut impl Write, line: &str) -> Result<bool> {
    if !write_line_or_broken_pipe(out, line)? {
        return Ok(false);
    }
    if let Err(err) = out.flush() {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            return Ok(false);
        }
        return Err(err.into());
    }
    Ok(true)
}

fn stdout_pipe_closed() -> bool {
    let mut pfd = libc::pollfd {
        fd: libc::STDOUT_FILENO,
        events: 0,
        revents: 0,
    };
    // SAFETY: `&mut pfd` points to 1 initialized `pollfd` struct; timeout 0 is non-blocking.
    let rc = unsafe { libc::poll(&mut pfd, 1, 0) };
    rc > 0 && (pfd.revents & (libc::POLLERR | libc::POLLHUP)) != 0
}

// ------------------------------------------------------------------ emit

#[allow(clippy::too_many_arguments)]
fn cmd_emit(
    component: String,
    level: String,
    event: String,
    trace: Option<String>,
    slot: Option<String>,
    decision: Option<String>,
    reason: Option<String>,
    duration_ms: Option<u64>,
    data: Option<String>,
    as_json: bool,
) -> Result<()> {
    let parsed_level = DebugLevel::parse(&level).ok_or_else(|| {
        anyhow::anyhow!("invalid debug level `{level}`; expected one of: debug, info, warn, error")
    })?;
    let parsed_data = match data {
        Some(raw) => Some(
            serde_json::from_str::<Value>(&raw).with_context(|| "invalid JSON passed to --data")?,
        ),
        None => None,
    };

    let ev = DebugEvent::builder(parsed_level, component, event)
        .opt_trace_id(trace)
        .opt_slot_id(slot)
        .opt_decision(decision)
        .opt_reason(reason)
        .opt_duration_ms(duration_ms)
        .opt_data(parsed_data)
        .build();

    let cfg = Config::load().unwrap_or_default();
    let log_root = log_dir();
    let recorded =
        record_event_with_override(&log_root, &cfg.debug, parse_env_override().as_ref(), ev);

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "recorded": recorded,
            }))?
        );
    }
    Ok(())
}

// ------------------------------------------------------------------ report

fn os_info_string() -> String {
    static CACHED_OS: OnceLock<String> = OnceLock::new();
    CACHED_OS
        .get_or_init(|| {
            if cfg!(target_os = "macos") {
                if let Ok(output) = Command::new("/usr/bin/sw_vers")
                    .arg("-productVersion")
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                {
                    if output.status.success() {
                        let ver = String::from_utf8_lossy(&output.stdout).trim().to_string();
                        if !ver.is_empty() {
                            return format!("macOS {ver} ({})", std::env::consts::ARCH);
                        }
                    }
                }
            }
            format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
        })
        .clone()
}

fn collect_doctor_summary() -> (Option<bool>, Vec<String>, Option<Value>) {
    match super::doctor::collect_json_snapshot() {
        Ok((ok, issues, mut payload)) => {
            sanitize_json_value(&mut payload, false);
            (Some(ok), issues, Some(payload))
        }
        Err(_) => (None, Vec::new(), None),
    }
}

fn compact_timestamp_utc(ts_ms: i64) -> String {
    // Convert RFC3339 `2026-12-16T04:13:29Z` -> `20261216-041329`
    let raw = rfc3339(ts_ms);
    let bytes: Vec<char> = raw.chars().collect();
    if bytes.len() >= 19 {
        format!(
            "{}{}{}-{}{}{}",
            &raw[0..4],
            &raw[5..7],
            &raw[8..10],
            &raw[11..13],
            &raw[14..16],
            &raw[17..19]
        )
    } else {
        ts_ms.to_string()
    }
}

fn cmd_report(since: &str, save: bool, as_json: bool) -> Result<()> {
    let since_secs = parse_duration_secs(since)?;
    let now = now_ms();
    let cfg = Config::load().unwrap_or_default();
    let log_root = log_dir();
    let os_info = os_info_string();
    let (doctor_ok, doctor_issues, _doctor_json) = collect_doctor_summary();

    let report = build_report(
        &log_root,
        &cfg.debug,
        since_secs,
        now,
        env!("CARGO_PKG_VERSION"),
        &os_info,
        doctor_ok,
        doctor_issues,
    )?;
    let markdown = report.render_markdown();

    let saved_path = if save {
        let dir = reports_dir(&log_root);
        ensure_log_dir(&dir)
            .with_context(|| format!("create reports directory {}", dir.display()))?;
        let filename = format!("report-{}.md", compact_timestamp_utc(now));
        let dest = dir.join(filename);
        write_atomic_private(&dest, markdown.as_bytes())
            .with_context(|| format!("write report {}", dest.display()))?;
        Some(dest.display().to_string())
    } else {
        None
    };

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "markdown": markdown,
                "saved_path": saved_path,
                "report": report,
            }))?
        );
    } else {
        println!("{markdown}");
        if let Some(ref path) = saved_path {
            eprintln!(
                "{}",
                tr!(
                    format!("Saved report to {path}"),
                    format!("报告已保存到 {path}")
                )
            );
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ bundle

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cmd_bundle(
    since: &str,
    out: Option<PathBuf>,
    oslog: Option<PathBuf>,
    as_json: bool,
) -> Result<()> {
    let since_secs = parse_duration_secs(since)?;
    let now = now_ms();
    let cfg = Config::load().unwrap_or_default();
    let log_root = log_dir();
    let state_dir = effective_state_dir();
    let host = short_host_label();
    let stamp = compact_timestamp_utc(now);
    let bundle_stem = format!("cc-moss-diag-{host}-{stamp}");
    let os_info = os_info_string();

    let b_dir = bundles_dir(&log_root);
    ensure_log_dir(&b_dir)
        .with_context(|| format!("create bundles directory {}", b_dir.display()))?;

    let stage_parent = b_dir.join(format!(".tmp-stage-{}-{now}", std::process::id()));
    ensure_log_dir(&stage_parent)?;
    let _stage_guard = TempDirGuard(stage_parent.clone());

    let stage_root = stage_parent.join(&bundle_stem);
    ensure_log_dir(&stage_root)?;

    let mut manifest_files: Vec<String> = Vec::new();

    // 1. Report + doctor snapshot
    let (doctor_ok, doctor_issues, doctor_json) = collect_doctor_summary();
    let report = build_report(
        &log_root,
        &cfg.debug,
        since_secs,
        now,
        env!("CARGO_PKG_VERSION"),
        &os_info,
        doctor_ok,
        doctor_issues,
    )?;
    let report_md = report.render_markdown();
    let report_json = serde_json::to_string_pretty(&report)?;

    write_bundle_file(
        &stage_root,
        "report.md",
        report_md.as_bytes(),
        &mut manifest_files,
    )?;
    write_bundle_file(
        &stage_root,
        "report.json",
        report_json.as_bytes(),
        &mut manifest_files,
    )?;

    if let Some(doc_val) = doctor_json {
        let doc_str = serde_json::to_string_pretty(&doc_val)?;
        write_bundle_file(
            &stage_root,
            "doctor.json",
            doc_str.as_bytes(),
            &mut manifest_files,
        )?;
    }

    // 2. Flight-recorder events within `--since` window, re-redacted for defense-in-depth
    let window_ms = i64::try_from(since_secs.saturating_mul(1000)).unwrap_or(i64::MAX);
    let since_ms = now.saturating_sub(window_ms);
    let events = read_events(
        &log_root,
        &EventFilter {
            since_ms: Some(since_ms),
            ..Default::default()
        },
    )?;
    let events_included = events.len();
    if !events.is_empty() {
        let mut by_day: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for ev in &events {
            let mut val = serde_json::to_value(ev)?;
            sanitize_json_value(&mut val, false);
            let line = serde_json::to_string(&val)?;
            by_day
                .entry(day_file_name(ev.ts_ms))
                .or_default()
                .push(line);
        }
        for (day_name, lines) in by_day {
            let rel = format!("flight-recorder/{day_name}");
            let mut body = lines.join("\n");
            body.push('\n');
            write_bundle_file(&stage_root, &rel, body.as_bytes(), &mut manifest_files)?;
        }
    }

    // 3. Redacted non-secret daemon snapshots (strict allowlist; NEVER web-token/slack-secrets/chat.jsonl/registry.db)
    let snapshot_names = [
        "status.json",
        "slack-status.json",
        "patrol-status.json",
        "watch-status.json",
        "runtime-versions-cache.json",
    ];
    let daemon_dir = state_dir.join("daemon");
    for name in snapshot_names {
        let src = daemon_dir.join(name);
        if let Some(content) = read_regular_file_capped(&src, 512 * 1024) {
            let sanitized = sanitize_snapshot_text(&content);
            let rel = format!("snapshots/{name}");
            write_bundle_file(&stage_root, &rel, sanitized.as_bytes(), &mut manifest_files)?;
        }
    }

    // 4. Redacted last 400 lines of allowlisted logs
    let log_sources: [(&str, PathBuf); 5] = [
        ("daemon.log", daemon_dir.join("daemon.log")),
        ("daemon.log.1", daemon_dir.join("daemon.log.1")),
        ("hook.log", state_dir.join("hook.log")),
        ("hook.log.1", state_dir.join("hook.log.1")),
        ("audit.jsonl", state_dir.join("audit.jsonl")),
    ];
    for (dest_name, src) in log_sources {
        if let Some(tail_redacted) = read_redacted_log_tail(&src, LOG_TAIL_LINES) {
            let rel = format!("logs/{dest_name}");
            write_bundle_file(
                &stage_root,
                &rel,
                tail_redacted.as_bytes(),
                &mut manifest_files,
            )?;
        }
    }

    // 5. Optional macOS oslog file (capped at 2 MiB, every line redacted)
    let mut oslog_included = false;
    if let Some(ref oslog_path) = oslog {
        if let Some(raw) = read_regular_file_capped(oslog_path, MAX_OSLOG_BYTES) {
            let redacted_lines: Vec<String> = raw.lines().map(redact).collect();
            let mut body = redacted_lines.join("\n");
            if !body.is_empty() {
                body.push('\n');
            }
            write_bundle_file(
                &stage_root,
                "macos-oslog.txt",
                body.as_bytes(),
                &mut manifest_files,
            )?;
            oslog_included = true;
        }
    }

    // 6. Manifest (includes itself at the front for deterministic listing)
    let mut all_files = vec!["manifest.json".to_string()];
    all_files.extend(manifest_files);
    let manifest = json!({
        "schema": JSON_SCHEMA,
        "created_at": rfc3339(now),
        "host": host,
        "version": env!("CARGO_PKG_VERSION"),
        "os_info": os_info,
        "arch": std::env::consts::ARCH,
        "since_secs": since_secs,
        "privacy": "All credentials, tokens, and private text redacted at capture and export.",
        "files": all_files,
    });
    let manifest_str = serde_json::to_string_pretty(&manifest)?;
    write_atomic_private(&stage_root.join("manifest.json"), manifest_str.as_bytes())?;

    // 7. Package into .zip (macOS ditto) or .tar.gz fallback
    let ditto_available = cfg!(target_os = "macos") && Path::new("/usr/bin/ditto").is_file();
    let wants_tar = out.as_ref().is_some_and(|p| {
        let s = p.to_string_lossy();
        s.ends_with(".tar.gz") || s.ends_with(".tgz")
    });
    let use_zip = ditto_available && !wants_tar;
    let format = if use_zip { "zip" } else { "tar.gz" };

    let dest_path = match out {
        Some(p) => {
            if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .with_context(|| format!("create output directory {}", parent.display()))?;
            }
            p
        }
        None => {
            let ext = if use_zip { "zip" } else { "tar.gz" };
            b_dir.join(format!("{bundle_stem}.{ext}"))
        }
    };

    if use_zip {
        let status = Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(&stage_root)
            .arg(&dest_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .context("spawn /usr/bin/ditto")?;
        if !status.status.success() {
            let stderr = String::from_utf8_lossy(&status.stderr);
            bail!("ditto failed creating bundle: {}", stderr.trim());
        }
    } else {
        let status = Command::new("tar")
            .args(["-czf"])
            .arg(&dest_path)
            .arg("-C")
            .arg(&stage_parent)
            .arg(&bundle_stem)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .context("spawn tar")?;
        if !status.status.success() {
            let stderr = String::from_utf8_lossy(&status.stderr);
            bail!("tar failed creating bundle: {}", stderr.trim());
        }
    }

    // Enforce 0600 permissions on the final archive.
    store_dir::make_private(&dest_path, 0o600);
    let bytes = fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "path": dest_path.display().to_string(),
                "format": format,
                "bytes": bytes,
                "files": all_files,
                "events_included": events_included,
                "oslog_included": oslog_included,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Created diagnostic bundle: {} ({}, {} file(s), {} event(s))",
                    dest_path.display(),
                    format_bytes(bytes),
                    all_files.len(),
                    events_included
                ),
                format!(
                    "已生成诊断包：{}（{}，{} 个文件，{} 条事件）",
                    dest_path.display(),
                    format_bytes(bytes),
                    all_files.len(),
                    events_included
                )
            )
        );
    }

    Ok(())
}

fn write_bundle_file(
    stage_root: &Path,
    rel: &str,
    bytes: &[u8],
    manifest_files: &mut Vec<String>,
) -> Result<()> {
    let dest = stage_root.join(rel);
    if let Some(parent) = dest.parent() {
        ensure_log_dir(parent)?;
    }
    write_atomic_private(&dest, bytes)?;
    manifest_files.push(rel.to_string());
    Ok(())
}

fn read_regular_file_capped(path: &Path, max_bytes: usize) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(max_bytes as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn sanitize_snapshot_text(raw: &str) -> String {
    if let Ok(mut val) = serde_json::from_str::<Value>(raw) {
        sanitize_json_value(&mut val, false);
        if let Ok(pretty) = serde_json::to_string_pretty(&val) {
            return format!("{pretty}\n");
        }
    }
    let mut out = raw.lines().map(redact).collect::<Vec<_>>().join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

fn read_redacted_log_tail(path: &Path, max_lines: usize) -> Option<String> {
    // Cap raw read at 4 MiB so huge rotated logs never spike memory.
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = meta.len();
    const MAX_TAIL_READ: u64 = 4 * 1024 * 1024;
    if len > MAX_TAIL_READ {
        let _ = file.seek(SeekFrom::Start(len - MAX_TAIL_READ));
    }
    let mut raw = Vec::new();
    file.read_to_end(&mut raw).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    let mut out = lines[start..]
        .iter()
        .map(|l| redact(l))
        .collect::<Vec<_>>()
        .join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Some(out)
}

// ------------------------------------------------------------------ collect

/// Strict hostname validator to prevent SSH option/command injection.
pub fn validate_ssh_host(host: &str) -> Result<String> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        bail!("SSH host cannot be empty");
    }
    if trimmed.len() > MAX_HOST_LEN {
        bail!("SSH host `{trimmed}` exceeds maximum length ({MAX_HOST_LEN})");
    }
    if trimmed.starts_with('-') {
        bail!("invalid SSH host `{trimmed}`: leading `-` is not allowed");
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'@' | b'-'))
    {
        bail!(
            "invalid SSH host `{trimmed}`: only ASCII letters, digits, `.`, `_`, `@`, and `-` are allowed"
        );
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Serialize)]
struct HostCollectResult {
    host: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<DebugReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bundle_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn cmd_collect(
    hosts_csv: &str,
    since: &str,
    bundles: bool,
    out_dir: Option<PathBuf>,
    as_json: bool,
) -> Result<()> {
    let since_secs = parse_duration_secs(since)?;
    let normalized_since = format!("{since_secs}s");

    let mut hosts = Vec::new();
    for raw in hosts_csv.split(',') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        hosts.push(validate_ssh_host(trimmed)?);
    }
    if hosts.is_empty() {
        bail!("at least one host is required via --hosts");
    }

    let fleet_out_dir = if bundles {
        let dir = match out_dir {
            Some(p) => p,
            None => {
                let log_root = log_dir();
                bundles_dir(&log_root).join(format!("fleet-{}", compact_timestamp_utc(now_ms())))
            }
        };
        ensure_log_dir(&dir)
            .with_context(|| format!("create fleet output dir {}", dir.display()))?;
        Some(dir)
    } else {
        None
    };

    let handles: Vec<_> = hosts
        .into_iter()
        .map(|host| {
            let since_arg = normalized_since.clone();
            let dest_dir = fleet_out_dir.clone();
            std::thread::spawn(move || collect_one_host(&host, &since_arg, dest_dir.as_deref()))
        })
        .collect();

    let mut results = Vec::with_capacity(handles.len());
    for handle in handles {
        match handle.join() {
            Ok(res) => results.push(res),
            Err(_) => results.push(HostCollectResult {
                host: "unknown".to_string(),
                ok: false,
                report: None,
                bundle_path: None,
                error: Some("collector worker panicked".to_string()),
            }),
        }
    }

    if as_json {
        println!("{}", serde_json::to_string_pretty(&results)?);
    } else {
        println!("{}", render_fleet_markdown(&results, since_secs));
    }

    Ok(())
}

fn collect_one_host(
    host: &str,
    normalized_since: &str,
    fleet_out_dir: Option<&Path>,
) -> HostCollectResult {
    let remote_report_cmd = format!(
        "PATH=\"$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\" cc-moss debug report --since {normalized_since} --json"
    );
    let output = match Command::new("ssh")
        .args([
            "-n",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "--",
            host,
            &remote_report_cmd,
        ])
        .stdin(Stdio::null())
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            return HostCollectResult {
                host: host.to_string(),
                ok: false,
                report: None,
                bundle_path: None,
                error: Some(format!("failed to run ssh: {e}")),
            };
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return HostCollectResult {
            host: host.to_string(),
            ok: false,
            report: None,
            bundle_path: None,
            error: Some(if stderr.is_empty() {
                format!("ssh exited with {}", output.status)
            } else {
                redact(&stderr)
            }),
        };
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = match serde_json::from_str(stdout.trim()) {
        Ok(v) => v,
        Err(e) => {
            return HostCollectResult {
                host: host.to_string(),
                ok: false,
                report: None,
                bundle_path: None,
                error: Some(format!("invalid JSON from remote debug report: {e}")),
            };
        }
    };

    let report: DebugReport = match parsed
        .get("report")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("missing `report` field"))
        .and_then(|v| serde_json::from_value(v).map_err(Into::into))
    {
        Ok(r) => r,
        Err(e) => {
            return HostCollectResult {
                host: host.to_string(),
                ok: false,
                report: None,
                bundle_path: None,
                error: Some(format!("failed to parse remote DebugReport: {e}")),
            };
        }
    };

    let mut bundle_path = None;
    let mut bundle_err = None;
    if let Some(local_dir) = fleet_out_dir {
        match fetch_remote_bundle(host, normalized_since, local_dir) {
            Ok(p) => bundle_path = Some(p.display().to_string()),
            Err(e) => bundle_err = Some(format!("{e:#}")),
        }
    }

    HostCollectResult {
        host: host.to_string(),
        ok: bundle_err.is_none(),
        report: Some(report),
        bundle_path,
        error: bundle_err,
    }
}

fn fetch_remote_bundle(host: &str, normalized_since: &str, local_dir: &Path) -> Result<PathBuf> {
    let remote_bundle_cmd = format!(
        "PATH=\"$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\" cc-moss debug bundle --since {normalized_since} --json"
    );
    let out = Command::new("ssh")
        .args([
            "-n",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "--",
            host,
            &remote_bundle_cmd,
        ])
        .stdin(Stdio::null())
        .output()
        .context("spawn ssh for remote debug bundle")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("remote debug bundle failed: {}", redact(stderr.trim()));
    }

    let parsed: Value =
        serde_json::from_slice(&out.stdout).context("parse JSON from remote debug bundle")?;
    let remote_path = parsed
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.starts_with('-') && !p.contains('\n'))
        .ok_or_else(|| anyhow::anyhow!("remote debug bundle returned invalid path"))?;

    let filename = Path::new(remote_path)
        .file_name()
        .and_then(|f| f.to_str())
        .filter(|s| !s.is_empty() && !s.starts_with('.'))
        .unwrap_or("bundle.zip");
    let local_dest = local_dir.join(format!("{host}-{filename}"));
    let remote_spec = format!("{host}:{remote_path}");

    let scp = Command::new("scp")
        .args([
            "-q",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "--",
            &remote_spec,
        ])
        .arg(&local_dest)
        .stdin(Stdio::null())
        .output()
        .context("spawn scp for remote debug bundle")?;

    if !scp.status.success() {
        let stderr = String::from_utf8_lossy(&scp.stderr);
        bail!("scp failed: {}", redact(stderr.trim()));
    }

    store_dir::make_private(&local_dest, 0o600);
    Ok(local_dest)
}

fn render_fleet_markdown(results: &[HostCollectResult], since_secs: u64) -> String {
    let mut out = Vec::new();
    out.push("# cc-moss Fleet Diagnostic Digest".to_string());
    out.push(String::new());
    out.push(format!(
        "- **Generated**: `{}` · **Window**: `{since_secs}s` · **Hosts**: `{}`",
        rfc3339(now_ms()),
        results.len()
    ));
    out.push(String::new());
    out.push(
        "| Host | Version | Debug | Events | Errors | Warnings | Doctor | Top Issue |".to_string(),
    );
    out.push("|---|---|---|---:|---:|---:|---|---|".to_string());

    for item in results {
        if let Some(ref rep) = item.report {
            let errs = rep.by_level.get("error").copied().unwrap_or(0);
            let warns = rep.by_level.get("warn").copied().unwrap_or(0);
            let doc = match rep.doctor_ok {
                Some(true) => "ok",
                Some(false) => "issues",
                None => "-",
            };
            let top = rep
                .top_anomalies
                .first()
                .map(|a| format!("{}.{} (x{})", a.component, a.event, a.count))
                .or_else(|| item.error.clone())
                .unwrap_or_else(|| "-".to_string());
            out.push(format!(
                "| `{}` | `{}` | `{}` | {} | {} | {} | `{}` | {} |",
                item.host,
                rep.version,
                if rep.debug_enabled { "on" } else { "off" },
                rep.total_events,
                errs,
                warns,
                doc,
                top.replace('|', "\\|")
            ));
        } else {
            let err = item
                .error
                .as_deref()
                .unwrap_or("unreachable")
                .replace('|', "\\|");
            out.push(format!(
                "| `{}` | - | - | - | - | - | `error` | {} |",
                item.host, err
            ));
        }
    }

    for item in results {
        if let Some(ref rep) = item.report {
            if !rep.top_anomalies.is_empty() {
                out.push(String::new());
                out.push(format!("## {} — Top Anomalies", item.host));
                for a in rep.top_anomalies.iter().take(5) {
                    let reason = if a.reason.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", a.reason)
                    };
                    out.push(format!(
                        "- `[{}]` `{}.{}` x{}{}",
                        a.level, a.component, a.event, a.count, reason
                    ));
                }
            }
        }
        if let Some(ref bp) = item.bundle_path {
            out.push(format!("- Bundle ({}): `{bp}`", item.host));
        }
    }

    out.join("\n")
}

// ------------------------------------------------------------------ clean

fn cmd_clean(keep_days: u32, include_bundles: bool, as_json: bool) -> Result<()> {
    let log_root = log_dir();
    let res = clean_logs(&log_root, keep_days, include_bundles, now_ms())?;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "removed_files": res.removed_files,
                "freed_bytes": res.freed_bytes,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Removed {} file(s), freed {}.",
                    res.removed_files,
                    format_bytes(res.freed_bytes)
                ),
                format!(
                    "已清理 {} 个文件，释放 {}。",
                    res.removed_files,
                    format_bytes(res.freed_bytes)
                )
            )
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_host_validation_blocks_option_and_shell_injection() {
        assert!(validate_ssh_host("node-1.local").is_ok());
        assert!(validate_ssh_host("user@192.0.2.10").is_ok());
        assert!(validate_ssh_host("dev_box-02").is_ok());

        assert!(validate_ssh_host("").is_err());
        assert!(validate_ssh_host("   ").is_err());
        assert!(validate_ssh_host("-oProxyCommand=id").is_err());
        assert!(validate_ssh_host("host;rm -rf /").is_err());
        assert!(validate_ssh_host("host $(whoami)").is_err());
        assert!(validate_ssh_host("host/path").is_err());
        assert!(validate_ssh_host("host:22").is_err());
    }
}
