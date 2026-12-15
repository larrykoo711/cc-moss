//! Session-scoped active background task detection:
//! - Background child processes from a single OS process-table snapshot with
//!   3-state noise filtering (LSP / MCP / watchers / infrastructure pruned).
//! - Active child subagents for Claude (`<session_id>/subagents/*.jsonl`) and
//!   AGY (`conversation_summaries.db` matched strictly by `parent_id` chain).
//! - Session-level scheduled loops (Claude `CronCreate`/`CronDelete` and AGY
//!   `schedule`/`manage_task(kill)`), strictly isolated from Moss global cron.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::agy::{self, AgyConversationSummary, AgySummarySnapshot};
use crate::proc::ProcessRow;
use crate::slot::{Slot, Status};
use crate::transcript;

/// Recent mtime window (10s) treating a Claude subagent JSONL as still active.
pub const SUBAGENT_RECENT_MTIME_MS: i64 = 10_000;

/// Maximum tail bytes read from a session transcript when scanning for
/// session-level scheduled loops.
pub const CRON_SCAN_BUDGET_BYTES: u64 = 2 * 1024 * 1024;

/// Slack subtracted from `slot.pid_start` when filtering stale pre-restart
/// Claude `CronCreate` entries (absorbs 1s `ps lstart` truncation and small jitter).
const CRON_PID_START_SLACK_MS: i64 = 5_000;

/// Maximum descendant depth traversed from a session PID in the process table.
const MAX_PROC_DEPTH: usize = 6;
/// Maximum descendant nodes inspected per session PID in the process table.
const MAX_PROC_VISITED: usize = 64;
/// Maximum `parent_id` hops followed when attributing AGY subagents to a slot.
const MAX_AGY_ANCESTOR_HOPS: usize = 8;

/// Counts of active background work attached to a single running session.
///
/// Protocol literal mirrored in `apps/macos/Sources/MossKit/ActiveTasks.swift`
/// and `apps/macos/Sources/MossKit/Snapshot.swift` (`schema: 1`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveTasks {
    pub background: u32,
    pub subagent: u32,
    pub cron: u32,
}

/// Classification of a child process in a session's process subtree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessRole {
    /// Shell / runtime wrapper: not counted itself, but its children are traversed.
    Transparent,
    /// Persistent auxiliary helper (LSP, MCP, watcher, agent daemon): pruned along with its subtree.
    IgnoreSubtree,
    /// Real user/agent background workload: counted once without expanding internal workers.
    Workload,
}

const TRANSPARENT_EXECUTABLES: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "env",
    "nohup",
    "timeout",
    "nice",
    "caffeinate",
    "script",
];

const IGNORED_EXECUTABLES: &[&str] = &[
    // LSP servers
    "rust-analyzer",
    "rust-analyzer-proc-macro-srv",
    "proc-macro-srv",
    "typescript-language-server",
    "tsserver",
    "pyright",
    "pyright-langserver",
    "basedpyright",
    "basedpyright-langserver",
    "gopls",
    "clangd",
    "sourcekit-lsp",
    "lua-language-server",
    "jdtls",
    "vtsls",
    "pylsp",
    "marksman",
    "zls",
    "ocamllsp",
    "solargraph",
    "taplo",
    // MCP servers
    "mcp-server",
    "mcp_server",
    "fastmcp",
    "playwright-mcp",
    "chrome-devtools-mcp",
    "mcp-stdio",
    // Watchers, crash reporters, and agent / terminal infrastructure
    "fswatch",
    "watchman",
    "cc-moss",
    "claude",
    "agy",
    "antigravity",
    "tmux",
    "rex",
    "sandbox-exec",
    "crashpad_handler",
    "chrome_crashpad_handler",
];

const IGNORED_SCRIPT_TARGETS: &[&str] = &[
    "typescript-language-server",
    "tsserver",
    "pyright",
    "pyright-langserver",
    "basedpyright",
    "basedpyright-langserver",
    "vtsls",
    "jdtls",
    "pylsp",
    "fastmcp",
    "mcp-server",
    "mcp_server",
    "playwright-mcp",
    "chrome-devtools-mcp",
    "mcp-stdio",
];

/// Classify a single process command line for background workload counting.
pub fn classify_process(cmdline: &str) -> ProcessRole {
    let trimmed = cmdline.trim();
    if trimmed.is_empty() {
        return ProcessRole::IgnoreSubtree;
    }

    let Some((exe, spaced_tail_exe, args)) = extract_executable_and_args(trimmed) else {
        return ProcessRole::IgnoreSubtree;
    };

    if is_agy_runtime_exe(&exe) {
        return ProcessRole::Transparent;
    }

    if TRANSPARENT_EXECUTABLES.contains(&exe.as_str()) {
        return ProcessRole::Transparent;
    }

    if spaced_tail_exe
        .as_deref()
        .is_some_and(is_ignored_executable)
    {
        return ProcessRole::IgnoreSubtree;
    }

    if is_ignored_process(&exe, &args) {
        return ProcessRole::IgnoreSubtree;
    }

    ProcessRole::Workload
}

fn is_agy_runtime_exe(exe: &str) -> bool {
    exe.starts_with("language_server_macos") || exe.starts_with("language_server_linux")
}

fn is_ignored_executable(exe: &str) -> bool {
    IGNORED_EXECUTABLES.contains(&exe)
        || is_lsp_name(exe)
        || is_mcp_name(exe)
        || exe.contains("crashpad")
}

fn extract_executable_and_args(trimmed: &str) -> Option<(String, Option<String>, Vec<&str>)> {
    // Quoted executable path (e.g. `"/Library/Application Support/.../crashpad_handler" --flag`).
    let first_byte = *trimmed.as_bytes().first()?;
    if first_byte == b'"' || first_byte == b'\'' {
        let quote = first_byte as char;
        if let Some(rel_end) = trimmed[1..].find(quote) {
            let exe_raw = &trimmed[1..1 + rel_end];
            let rest = &trimmed[1 + rel_end + 1..];
            let exe = executable_basename(exe_raw);
            let args: Vec<&str> = rest.split_whitespace().collect();
            return Some((exe, None, args));
        }
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let &first = tokens.first()?;

    // Unquoted absolute path that may contain spaces (e.g. macOS
    // `/Library/Application Support/.../crashpad_handler` or `.app/Contents/...` helpers).
    if trimmed.starts_with('/') && tokens.len() >= 2 {
        let mut prefix_end = 1usize;
        while prefix_end < tokens.len() {
            let t = tokens[prefix_end];
            if t.starts_with('-') || t.starts_with('/') {
                break;
            }
            prefix_end += 1;
        }
        if prefix_end >= 2 {
            let prefix = &tokens[..prefix_end];
            if let Some(last_slash) = (1..prefix.len()).rev().find(|&i| prefix[i].contains('/')) {
                let joined_to_slash = prefix[..=last_slash].join(" ");
                let joined_lower = joined_to_slash.to_ascii_lowercase();
                let candidate_exe = executable_basename(prefix[last_slash]);
                let is_spaced_bundle_or_sys = joined_lower.contains("/application support/")
                    || joined_lower.contains(".app/contents/")
                    || joined_lower.contains(".framework/")
                    || joined_lower.starts_with("/applications/")
                    || joined_lower.starts_with("/library/");
                let is_known_spaced_binary = is_agy_runtime_exe(&candidate_exe)
                    || candidate_exe == "crashpad_handler"
                    || candidate_exe == "chrome_crashpad_handler";
                if is_spaced_bundle_or_sys || is_known_spaced_binary {
                    let spaced_tail = if is_spaced_bundle_or_sys && last_slash + 1 < prefix.len() {
                        let full_joined = prefix.join(" ");
                        let tail = executable_basename(&full_joined);
                        tail.contains("crashpad").then_some(tail)
                    } else {
                        None
                    };
                    let args = tokens[last_slash + 1..].to_vec();
                    return Some((candidate_exe, spaced_tail, args));
                }
            }
        }
    }

    Some((executable_basename(first), None, tokens[1..].to_vec()))
}

fn executable_basename(token: &str) -> String {
    let stripped = token.trim_matches(|c| matches!(c, '"' | '\''));
    let base = stripped.rsplit('/').next().unwrap_or(stripped);
    base.trim_start_matches('-').to_ascii_lowercase()
}

fn is_lsp_name(name: &str) -> bool {
    name.ends_with("-language-server")
        || name.ends_with("_language_server")
        || name.ends_with("-langserver")
        || name.ends_with("_langserver")
        || name == "language-server"
        || name == "langserver"
        || name.ends_with("-lsp")
        || name.ends_with("_lsp")
        || name == "lsp-server"
        || name == "lsp_server"
}

fn is_mcp_name(name: &str) -> bool {
    name.contains("mcp-server")
        || name.contains("mcp_server")
        || name.ends_with("-mcp")
        || name.ends_with("_mcp")
        || name.starts_with("mcp-")
        || name.starts_with("mcp_")
        || name == "fastmcp"
        || name == "mcp-stdio"
}

fn is_test_script_name(stem: &str) -> bool {
    stem.starts_with("test_")
        || stem.starts_with("test-")
        || stem.ends_with("_test")
        || stem.ends_with("-test")
        || stem.ends_with(".test")
        || stem.ends_with(".spec")
}

fn is_script_launcher(exe: &str) -> bool {
    matches!(
        exe,
        "node"
            | "nodejs"
            | "bun"
            | "bunx"
            | "deno"
            | "npm"
            | "npx"
            | "pnpm"
            | "pnpx"
            | "yarn"
            | "python"
            | "python3"
            | "uv"
            | "uvx"
            | "pipx"
            | "ruby"
            | "java"
            | "dotnet"
            | "tsx"
            | "ts-node"
            | "perl"
            | "php"
    ) || exe.starts_with("python3.")
}

fn strip_script_ext(name: &str) -> &str {
    for ext in [".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".py"] {
        if let Some(stem) = name.strip_suffix(ext) {
            return stem;
        }
    }
    name
}

fn strip_pkg_version(name: &str) -> &str {
    if name.starts_with('@') {
        name
    } else {
        name.split('@').next().unwrap_or(name)
    }
}

fn is_ignored_target_stem(stem: &str) -> bool {
    !stem.is_empty()
        && !is_test_script_name(stem)
        && (IGNORED_SCRIPT_TARGETS.contains(&stem) || is_lsp_name(stem) || is_mcp_name(stem))
}

fn is_ignored_package_name(raw: &str) -> bool {
    let clean = raw.trim_matches(|c| matches!(c, '"' | '\''));
    if clean.is_empty() {
        return false;
    }
    // pnpm virtual store format: `@scope+pkg@version` (e.g. `@upstash+context7-mcp@1.0.0`).
    if let Some(rest) = clean.strip_prefix('@') {
        if let Some((scope, pkg_and_ver)) = rest.split_once('+') {
            if scope == "modelcontextprotocol" {
                return true;
            }
            let pkg = strip_pkg_version(pkg_and_ver);
            if scope == "anthropic-ai" && pkg == "claude-code" {
                return true;
            }
            return is_ignored_target_stem(strip_script_ext(pkg));
        }
        return false;
    }
    let no_ver = strip_pkg_version(clean);
    let stem = strip_script_ext(no_ver);
    is_ignored_target_stem(stem)
}

fn is_ignored_scoped_pair(scope: &str, pkg: Option<&str>) -> bool {
    if scope == "@modelcontextprotocol" {
        return true;
    }
    let Some(pkg) = pkg else {
        return false;
    };
    let pkg_no_ver = strip_pkg_version(pkg);
    if scope == "@anthropic-ai" && pkg_no_ver == "claude-code" {
        return true;
    }
    is_ignored_package_name(pkg)
}

/// Inspect ONLY package-container positions within a path (`node_modules/`,
/// `node_modules/@scope/`, `.bin/`, `_npx/`, `.pnpm/`, `site-packages/`,
/// `dist-packages/`), plus explicit `@modelcontextprotocol` /
/// `@anthropic-ai/claude-code` scoped segments. Never matches arbitrary
/// workspace ancestor directories (e.g. `/work/cc-moss/...` or `/work/my-mcp/...`).
fn has_ignored_package_container_segment(comps: &[&str]) -> bool {
    for (i, &comp) in comps.iter().enumerate() {
        if comp == "@modelcontextprotocol" {
            return true;
        }
        if comp == "@anthropic-ai"
            && comps
                .get(i + 1)
                .is_some_and(|p| strip_pkg_version(p) == "claude-code")
        {
            return true;
        }
        match comp {
            "node_modules" | "_npx" => {
                let Some(&next) = comps.get(i + 1) else {
                    continue;
                };
                if next.starts_with('@') {
                    if is_ignored_scoped_pair(next, comps.get(i + 2).copied()) {
                        return true;
                    }
                } else if !matches!(next, ".bin" | ".pnpm") && is_ignored_package_name(next) {
                    return true;
                }
            }
            ".bin" | ".pnpm" | "site-packages" | "dist-packages" => {
                if let Some(&next) = comps.get(i + 1) {
                    if is_ignored_package_name(next) {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// Package-position check applied even for unknown outer wrappers (e.g. `volta`,
/// `mise`, `asdf`): matches explicit scoped packages, bare well-known MCP
/// package names, or package-container paths — never ordinary workspace paths
/// like `--manifest-path /work/mcp-server/Cargo.toml`.
fn is_universal_ignored_package_arg(tok: &str) -> bool {
    let clean = tok.trim_matches(|c| matches!(c, '"' | '\''));
    let clean = clean.strip_prefix("npm:").unwrap_or(clean);
    if clean.is_empty() || clean.starts_with('-') {
        return false;
    }
    if !clean.contains('/') {
        let base = strip_pkg_version(clean);
        return matches!(base, "chrome-devtools-mcp" | "playwright-mcp");
    }
    if clean.starts_with('@') {
        let mut parts = clean.split('/');
        let scope = parts.next().unwrap_or("");
        let pkg = parts.next();
        return scope == "@modelcontextprotocol"
            || (scope == "@anthropic-ai"
                && pkg.is_some_and(|p| strip_pkg_version(p) == "claude-code"))
            || pkg.is_some_and(|p| {
                matches!(
                    strip_pkg_version(p),
                    "chrome-devtools-mcp" | "playwright-mcp"
                )
            });
    }
    let comps: Vec<&str> = clean.split('/').filter(|c| !c.is_empty()).collect();
    has_ignored_package_container_segment(&comps)
}

fn is_launcher_value_flag(raw_arg: &str, lower_arg: &str) -> bool {
    matches!(raw_arg, "-C" | "-F" | "-X" | "-W")
        || matches!(
            lower_arg,
            "--dir"
                | "--cwd"
                | "--prefix"
                | "--directory"
                | "--project"
                | "--manifest-path"
                | "--root"
                | "--workspace"
                | "--config"
                | "--env-file"
                | "--tsconfig"
                | "--filter"
                | "--python"
                | "--with"
                | "--specifier"
                | "-r"
                | "--require"
                | "--import"
                | "--loader"
        )
}

fn is_launcher_subcommand(tok: &str) -> bool {
    matches!(tok, "exec" | "dlx" | "run" | "x" | "tool")
}

fn is_ignored_process(exe: &str, args: &[&str]) -> bool {
    if is_ignored_executable(exe) {
        return true;
    }

    let lower_args: Vec<String> = args.iter().map(|t| t.to_ascii_lowercase()).collect();

    // `esbuild --service` (persistent daemon mode) is ignored; one-shot builds remain workloads.
    let is_esbuild = exe == "esbuild"
        || lower_args
            .iter()
            .any(|t| executable_basename(t) == "esbuild");
    if is_esbuild
        && lower_args
            .iter()
            .any(|t| t == "--service" || t.starts_with("--service="))
    {
        return true;
    }

    if exe == "git" && lower_args.iter().any(|t| t == "fsmonitor--daemon") {
        return true;
    }

    // Universal LSP/MCP flags and package-position targets regardless of launcher.
    for tok in &lower_args {
        if matches!(
            tok.as_str(),
            "--mcp" | "mcp-stdio" | "--mcp-stdio" | "--lsp" | "lsp-proxy"
        ) || is_universal_ignored_package_arg(tok)
        {
            return true;
        }
    }

    if is_script_launcher(exe) {
        let mut seen_target = false;
        let mut skip_next = false;
        for (raw, tok) in args.iter().zip(lower_args.iter()) {
            if skip_next {
                skip_next = false;
                continue;
            }
            if is_launcher_value_flag(raw, tok) {
                skip_next = true;
                continue;
            }
            if tok.starts_with('-') {
                continue;
            }
            if exe == "java" && (tok.contains("jdtls") || tok.contains("org.eclipse.jdt.ls")) {
                return true;
            }
            let clean = tok.trim_matches(|c| matches!(c, '"' | '\''));
            let clean = clean.strip_prefix("npm:").unwrap_or(clean);
            if clean.is_empty() {
                continue;
            }
            if !seen_target && is_launcher_subcommand(clean) {
                continue;
            }
            if !clean.contains('/') {
                if !seen_target {
                    seen_target = true;
                    if is_ignored_package_name(clean) {
                        return true;
                    }
                }
                continue;
            }
            if clean.starts_with('@') {
                let mut parts = clean.split('/');
                let scope = parts.next().unwrap_or("");
                let pkg = parts.next();
                if is_ignored_scoped_pair(scope, pkg) {
                    return true;
                }
                if !seen_target {
                    seen_target = true;
                }
                continue;
            }
            let comps: Vec<&str> = clean.split('/').filter(|c| !c.is_empty()).collect();
            if has_ignored_package_container_segment(&comps) {
                return true;
            }
            if !seen_target {
                seen_target = true;
                if let Some(&file_name) = comps.last() {
                    let stem = strip_script_ext(file_name);
                    if is_ignored_target_stem(stem) {
                        return true;
                    }
                }
            }
        }
    }

    false
}

fn is_zombie_stat(stat: &str) -> bool {
    stat.starts_with('Z') || stat.starts_with('X')
}

/// Count real background workloads in `root_pid`'s descendant tree using a
/// single pre-fetched `table` snapshot.
pub fn count_background_processes(root_pid: u32, table: &[ProcessRow]) -> u32 {
    if root_pid == 0 || table.is_empty() {
        return 0;
    }

    let mut children: HashMap<u32, Vec<&ProcessRow>> = HashMap::new();
    for row in table {
        if row.pid == 0 || is_zombie_stat(&row.stat) {
            continue;
        }
        children.entry(row.ppid).or_default().push(row);
    }

    let mut visited: HashSet<u32> = HashSet::new();
    visited.insert(root_pid);
    let mut queue: VecDeque<(u32, usize)> = VecDeque::new();
    queue.push_back((root_pid, 0));

    let mut count: u32 = 0;
    let mut inspected: usize = 0;

    while let Some((ppid, depth)) = queue.pop_front() {
        if depth >= MAX_PROC_DEPTH {
            continue;
        }
        let Some(kids) = children.get(&ppid) else {
            continue;
        };
        for child in kids {
            if inspected >= MAX_PROC_VISITED {
                return count;
            }
            if !visited.insert(child.pid) {
                continue;
            }
            inspected += 1;
            match classify_process(&child.args) {
                ProcessRole::Transparent => {
                    queue.push_back((child.pid, depth + 1));
                }
                ProcessRole::IgnoreSubtree => {}
                ProcessRole::Workload => {
                    count = count.saturating_add(1);
                }
            }
        }
    }

    count
}

fn is_safe_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains('/')
        && !s.contains('\\')
        && !s.chars().any(char::is_control)
}

/// Count active Claude subagent JSONL transcripts strictly scoped to `session_id`
/// (and `transcript_path`'s own stem when distinct). Never falls back to a shared
/// `parent/subagents` directory when a session identifier is known.
pub fn count_claude_subagents(transcript_path: &Path, session_id: &str, now_ms: i64) -> u32 {
    let Some(parent) = transcript_path.parent() else {
        return 0;
    };

    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if is_safe_segment(session_id) {
        candidate_dirs.push(parent.join(session_id).join("subagents"));
    }
    if let Some(stem) = transcript_path.file_stem().and_then(|s| s.to_str()) {
        if is_safe_segment(stem) && stem != session_id {
            candidate_dirs.push(parent.join(stem).join("subagents"));
        }
    }

    if candidate_dirs.is_empty() {
        return 0;
    }

    let mut seen_files: HashSet<(u64, u64)> = HashSet::new();
    let mut count: u32 = 0;

    for dir in candidate_dirs {
        // Reject symlinks on both `<session_dir>` and `<session_dir>/subagents`.
        if let Some(session_dir) = dir.parent() {
            let Ok(smeta) = std::fs::symlink_metadata(session_dir) else {
                continue;
            };
            if smeta.file_type().is_symlink() || !smeta.file_type().is_dir() {
                continue;
            }
        }
        let Ok(meta) = std::fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(fmeta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if fmeta.file_type().is_symlink() || !fmeta.file_type().is_file() {
                continue;
            }
            if !seen_files.insert((fmeta.dev(), fmeta.ino())) {
                continue;
            }
            if transcript::turn_open(&path) == Some(true) {
                count = count.saturating_add(1);
                continue;
            }
            if let Ok(mtime) = fmeta.modified() {
                if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                    let mtime_ms = i64::try_from(dur.as_millis()).unwrap_or(i64::MAX);
                    if mtime_ms >= now_ms.saturating_sub(SUBAGENT_RECENT_MTIME_MS)
                        && mtime_ms <= now_ms.saturating_add(2_000)
                    {
                        count = count.saturating_add(1);
                    }
                }
            }
        }
    }

    count
}

/// Count active AGY child/descendant subagents attributed strictly by `parent_id`
/// chain (up to 8 hops, cycle-guarded) to `slot.session_id`. Never matches by
/// `workspace`.
///
/// The `not_fully_idle` self-fallback is enabled ONLY when
/// `snapshot.has_parent_column` is `false` (legacy AGY DB schema lacking
/// `parent_conversation_id`). On modern DBs (`has_parent_column == true`), a
/// top-level idle session holding a background `run_command` (`not_fully_idle = 1`
/// with zero active children) returns `0` rather than falsely reporting a subagent.
pub fn count_agy_subagents(slot: &Slot, snapshot: &AgySummarySnapshot) -> u32 {
    if slot.session_id.is_empty() || snapshot.summaries.is_empty() {
        return 0;
    }

    let by_id: HashMap<&str, &AgyConversationSummary> = snapshot
        .summaries
        .iter()
        .map(|s| (s.conversation_id.as_str(), s))
        .collect();

    let mut count: u32 = 0;
    for s in &snapshot.summaries {
        if s.conversation_id == slot.session_id {
            continue;
        }
        if !s.is_subagent || s.killed || !(s.is_running() || s.not_fully_idle) {
            continue;
        }
        if belongs_to_ancestor(s, &slot.session_id, &by_id) {
            count = count.saturating_add(1);
        }
    }

    if count > 0 || snapshot.has_parent_column {
        return count;
    }

    // Fallback for legacy AGY summary DBs lacking `parent_conversation_id`:
    // only trigger when the slot itself is NOT actively running a main turn
    // yet still reports `not_fully_idle` (waiting on child/background tasks).
    let self_waiting = snapshot.summaries.iter().any(|s| {
        s.conversation_id == slot.session_id && !s.killed && !s.is_running() && s.not_fully_idle
    });
    u32::from(self_waiting)
}

fn belongs_to_ancestor(
    start: &AgyConversationSummary,
    root_id: &str,
    by_id: &HashMap<&str, &AgyConversationSummary>,
) -> bool {
    let mut visited: HashSet<&str> = HashSet::new();
    visited.insert(start.conversation_id.as_str());
    let mut cur = start.parent_id.as_deref();

    for _ in 0..MAX_AGY_ANCESTOR_HOPS {
        let Some(pid) = cur else {
            return false;
        };
        if pid == root_id {
            return true;
        }
        if !visited.insert(pid) {
            return false;
        }
        cur = by_id
            .get(pid)
            .and_then(|parent| parent.parent_id.as_deref());
    }
    false
}

/// Count active subagents for either a Claude or AGY slot, loading AGY
/// conversation summaries at most once across a batch.
pub fn count_subagents(
    slot: &Slot,
    now_ms: i64,
    agy_summaries: &mut Option<AgySummarySnapshot>,
) -> u32 {
    if slot.agent == "agy" {
        let snapshot = agy_summaries.get_or_insert_with(|| {
            agy::data_dir()
                .and_then(|dir| {
                    agy::read_conversation_summaries_snapshot(
                        &dir.join("conversation_summaries.db"),
                    )
                    .ok()
                })
                .unwrap_or_default()
        });
        return count_agy_subagents(slot, snapshot);
    }
    let Some(tp) = slot.transcript_path.as_deref() else {
        return 0;
    };
    count_claude_subagents(Path::new(tp), &slot.session_id, now_ms)
}

#[derive(Debug, Clone)]
struct TrackedCron {
    call_id: String,
    job_id: Option<String>,
    recurring: bool,
    created_ms: Option<i64>,
    expires_at_ms: Option<i64>,
    batch_line: usize,
}

impl TrackedCron {
    fn matches_id(&self, id: &str) -> bool {
        self.call_id == id || self.job_id.as_deref() == Some(id)
    }

    fn is_live(&self, now_ms: i64) -> bool {
        self.expires_at_ms.is_none_or(|exp| exp > now_ms)
    }
}

/// Count active session-level scheduled loops (Claude `/loop` & `CronCreate`,
/// AGY `schedule`) by scanning at most the trailing [`CRON_SCAN_BUDGET_BYTES`]
/// of `transcript_path`. Never reads `<state_dir>/moss/cron/jobs.json`.
pub fn count_session_crons(agent: &str, transcript_path: &Path, now_ms: i64) -> u32 {
    count_session_crons_since(agent, transcript_path, now_ms, None)
}

/// Like [`count_session_crons`], but when `min_created_ms` is `Some(floor)` for
/// a Claude session, ignores `CronCreate` entries whose timestamp predates
/// `floor` (e.g. stale in-memory timers from an earlier process before resume).
pub fn count_session_crons_since(
    agent: &str,
    transcript_path: &Path,
    now_ms: i64,
    min_created_ms: Option<i64>,
) -> u32 {
    let Ok(meta) = std::fs::symlink_metadata(transcript_path) else {
        return 0;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return 0;
    }

    let Ok(mut file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(transcript_path)
    else {
        return 0;
    };
    let Ok(fmeta) = file.metadata() else {
        return 0;
    };
    if !fmeta.is_file() {
        return 0;
    }
    let len = fmeta.len();
    if len == 0 {
        return 0;
    }

    let offset = len.saturating_sub(CRON_SCAN_BUDGET_BYTES);
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return 0;
    }
    let Ok(to_read) = usize::try_from(len - offset) else {
        return 0;
    };
    let mut buf = vec![0u8; to_read];
    if file.read_exact(&mut buf).is_err() {
        return 0;
    }

    let text = String::from_utf8_lossy(&buf);
    let slice = if offset > 0 {
        match text.find('\n') {
            Some(idx) => &text[idx + 1..],
            None => return 0,
        }
    } else {
        &text
    };

    if agent == "agy" {
        count_agy_session_crons(slice, now_ms)
    } else {
        count_claude_session_crons_with_offset(slice, now_ms, min_created_ms, &local_utc_offset)
    }
}

fn count_claude_session_crons_with_offset(
    text: &str,
    now_ms: i64,
    min_created_ms: Option<i64>,
    local_offset_for: &dyn Fn(i64) -> time::UtcOffset,
) -> u32 {
    let mut jobs: Vec<TrackedCron> = Vec::new();

    for (line_idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.contains("CronCreate")
            && !trimmed.contains("CronDelete")
            && !trimmed.contains("tool_result")
            && !trimmed.contains("toolUseResult")
            && !trimmed.contains("task-notification")
        {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                let created_dt = parse_timestamp_dt(&v);
                let created_ms = created_dt
                    .and_then(offset_dt_to_ms)
                    .or_else(|| parse_timestamp_ms(&v));
                let Some(parts) = v
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_array)
                else {
                    continue;
                };
                for (part_idx, part) in parts.iter().enumerate() {
                    if part.get("type").and_then(Value::as_str) != Some("tool_use") {
                        continue;
                    }
                    let Some(name) = part.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let input = part.get("input").unwrap_or(&Value::Null);
                    match name {
                        "CronCreate" => {
                            if let (Some(floor), Some(ts)) = (min_created_ms, created_ms) {
                                if ts < floor {
                                    continue;
                                }
                            }
                            let call_id = part
                                .get("id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(String::from)
                                .unwrap_or_else(|| format!("claude-cron-{line_idx}-{part_idx}"));
                            let recurring = input
                                .get("recurring")
                                .and_then(Value::as_bool)
                                .unwrap_or(true);
                            let explicit_job_id = extract_id_field(input);
                            let input_max_age = parse_positive_ms(
                                input.get("maxAgeMs").or_else(|| input.get("max_age_ms")),
                            );
                            let max_age_exp = created_ms
                                .zip(input_max_age)
                                .map(|(c, age)| c.saturating_add(age));
                            let expires_at_ms = if recurring {
                                max_age_exp
                            } else {
                                let oneshot_exp = claude_oneshot_expiry_ms(
                                    input,
                                    created_dt,
                                    created_ms,
                                    local_offset_for,
                                );
                                earlier_opt(oneshot_exp, max_age_exp)
                            };
                            if !jobs.iter().any(|j| j.call_id == call_id) {
                                jobs.push(TrackedCron {
                                    call_id,
                                    job_id: explicit_job_id,
                                    recurring,
                                    created_ms,
                                    expires_at_ms,
                                    batch_line: line_idx,
                                });
                            }
                        }
                        "CronDelete" => {
                            if let Some(target) = extract_id_field(input) {
                                jobs.retain(|j| !j.matches_id(&target));
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("user") => {
                let result_ts_ms = parse_timestamp_ms(&v);
                let Some(content) = v.get("message").and_then(|m| m.get("content")) else {
                    continue;
                };
                if let Some(parts) = content.as_array() {
                    let tool_result_count = parts
                        .iter()
                        .filter(|p| p.get("type").and_then(Value::as_str) == Some("tool_result"))
                        .count();
                    let line_tool_use_result = (tool_result_count == 1)
                        .then(|| v.get("toolUseResult"))
                        .flatten();
                    for part in parts {
                        if part.get("type").and_then(Value::as_str) != Some("tool_result") {
                            continue;
                        }
                        let Some(use_id) = part.get("tool_use_id").and_then(Value::as_str) else {
                            continue;
                        };
                        if let Some(pos) = jobs.iter().position(|j| j.call_id == use_id) {
                            if part.get("is_error").and_then(Value::as_bool) == Some(true) {
                                jobs.remove(pos);
                                continue;
                            }
                            let part_content = part.get("content");
                            if let Some(jid) = extract_job_id_from_claude_result(
                                part_content,
                                line_tool_use_result,
                            ) {
                                jobs[pos].job_id = Some(jid);
                            }
                            apply_claude_result_metadata(
                                &mut jobs[pos],
                                part_content,
                                line_tool_use_result,
                                result_ts_ms,
                            );
                        }
                    }
                }
                let combined_text = collect_content_text(content);
                if combined_text.contains("<task-notification>") {
                    handle_task_notification(&mut jobs, &combined_text);
                }
            }
            _ => {}
        }
    }

    jobs.into_iter()
        .filter(|j| j.is_live(now_ms))
        .count()
        .min(u32::MAX as usize) as u32
}

fn earlier_opt(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

fn parse_content_json_object(content: Option<&Value>) -> Option<Value> {
    let content = content?;
    if content.is_object() {
        return Some(content.clone());
    }
    let text = collect_content_text(content);
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        serde_json::from_str::<Value>(trimmed)
            .ok()
            .filter(Value::is_object)
    } else {
        None
    }
}

fn apply_claude_result_metadata(
    job: &mut TrackedCron,
    part_content: Option<&Value>,
    tool_use_result: Option<&Value>,
    result_ts_ms: Option<i64>,
) {
    let parsed_content = parse_content_json_object(part_content);
    let sources: [Option<&Value>; 2] = [tool_use_result, parsed_content.as_ref()];

    if let Some(rec) = sources
        .iter()
        .flatten()
        .find_map(|src| src.get("recurring").and_then(Value::as_bool))
    {
        job.recurring = rec;
    }

    if !job.recurring {
        let next_fire_at = sources.iter().flatten().find_map(|src| {
            src.get("nextFireAt")
                .or_else(|| src.get("next_fire_at"))
                .and_then(parse_json_timestamp_ms)
        });
        if let Some(fire_at) = next_fire_at {
            job.expires_at_ms = Some(fire_at);
        }
    }

    let max_age_ms = sources
        .iter()
        .flatten()
        .find_map(|src| parse_positive_ms(src.get("maxAgeMs").or_else(|| src.get("max_age_ms"))));
    if let Some(age_ms) = max_age_ms {
        if let Some(base) = job.created_ms.or(result_ts_ms) {
            let cap = base.saturating_add(age_ms);
            job.expires_at_ms = earlier_opt(job.expires_at_ms, Some(cap));
        }
    }
}

fn claude_oneshot_expiry_ms(
    input: &Value,
    created_dt: Option<time::OffsetDateTime>,
    created_ms: Option<i64>,
    local_offset_for: &dyn Fn(i64) -> time::UtcOffset,
) -> Option<i64> {
    for key in ["expires_at", "fire_at", "at"] {
        if let Some(raw) = input.get(key) {
            if let Some(ms) = parse_json_timestamp_ms(raw) {
                return Some(ms);
            }
        }
    }
    for key in ["delay_seconds", "duration_seconds"] {
        if let Some(secs) = parse_positive_secs(input.get(key)) {
            if let Some(base) = created_ms {
                return Some(base.saturating_add(secs.saturating_mul(1000)));
            }
        }
    }
    if let (Some(expr), Some(after)) = (input.get("cron").and_then(Value::as_str), created_dt) {
        let local_after = after.to_offset(local_offset_for(after.unix_timestamp()));
        return next_cron_fire_ms(expr, local_after);
    }
    None
}

fn handle_task_notification(jobs: &mut Vec<TrackedCron>, text: &str) {
    const OPEN: &str = "<task-notification>";
    const CLOSE: &str = "</task-notification>";

    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let after_open = &rest[start + OPEN.len()..];
        let (block, next) = match after_open.find(CLOSE) {
            Some(end) => (&after_open[..end], &after_open[end + CLOSE.len()..]),
            None => match after_open.find(OPEN) {
                Some(next_open) => (&after_open[..next_open], &after_open[next_open..]),
                None => (after_open, ""),
            },
        };
        apply_single_task_notification(jobs, block);
        rest = next;
    }
}

fn apply_single_task_notification(jobs: &mut Vec<TrackedCron>, block: &str) {
    let tagged_id = extract_xml_tag(block, "task-id").or_else(|| extract_xml_tag(block, "job-id"));
    if let Some(id) = tagged_id {
        jobs.retain(|j| j.recurring || !j.matches_id(&id));
        return;
    }
    jobs.retain(|j| {
        if j.recurring {
            return true;
        }
        let matched =
            j.job_id.as_deref().is_some_and(|id| block.contains(id)) || block.contains(&j.call_id);
        !matched
    });
}

fn extract_xml_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    let val = text[start..end].trim();
    (!val.is_empty()).then(|| val.to_string())
}

fn count_agy_session_crons(text: &str, now_ms: i64) -> u32 {
    let mut jobs: Vec<TrackedCron> = Vec::new();

    for (line_idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.contains("schedule")
            && !trimmed.contains("manage_task")
            && !trimmed.contains("TOOL_RESPONSE")
            && !trimmed.contains("TOOL_RESULT")
            && !trimmed.contains("FUNCTION_RESPONSE")
            && !trimmed.contains("tool_result")
            && !trimmed.contains("tool_call_id")
            && !trimmed.contains("call_id")
            && !trimmed.contains("TaskId")
            && !trimmed.contains("task_id")
            && !trimmed.contains("taskId")
            && !trimmed.contains("with task id:")
            && !trimmed.contains("Task Description: Cron:")
            && !trimmed.contains("Task Description: Timer:")
        {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        let line_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        if line_type == "PLANNER_RESPONSE" || v.get("tool_calls").is_some() {
            let created_ms = parse_timestamp_ms(&v);
            if let Some(calls) = v.get("tool_calls").and_then(Value::as_array) {
                for (call_idx, tc) in calls.iter().enumerate() {
                    let Some(raw_name) = tc.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let name = raw_name.rsplit(':').next().unwrap_or(raw_name);
                    let args = extract_agy_args(tc);
                    let call_id = tc
                        .get("id")
                        .or_else(|| tc.get("call_id"))
                        .or_else(|| tc.get("tool_call_id"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(|| format!("agy-sched-{line_idx}-{call_idx}"));

                    match name {
                        "schedule" => {
                            let duration_secs = parse_positive_secs(
                                args.get("DurationSeconds")
                                    .or_else(|| args.get("duration_seconds")),
                            );
                            let cron_expr = args
                                .get("CronExpression")
                                .or_else(|| args.get("cron_expression"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty());

                            let (recurring, expires_at_ms) = if let Some(secs) = duration_secs {
                                (
                                    false,
                                    created_ms.map(|t| t.saturating_add(secs.saturating_mul(1000))),
                                )
                            } else if cron_expr.is_some() {
                                (true, None)
                            } else {
                                continue;
                            };

                            let explicit_task_id = extract_id_field(&args);
                            if !jobs.iter().any(|j| j.call_id == call_id) {
                                jobs.push(TrackedCron {
                                    call_id,
                                    job_id: explicit_task_id,
                                    recurring,
                                    created_ms,
                                    expires_at_ms,
                                    batch_line: line_idx,
                                });
                            }
                        }
                        "manage_task" => {
                            let action = args
                                .get("Action")
                                .or_else(|| args.get("action"))
                                .and_then(Value::as_str)
                                .map(str::trim);
                            if action.is_some_and(|a| a.eq_ignore_ascii_case("kill")) {
                                if let Some(target) = extract_id_field(&args) {
                                    jobs.retain(|j| !j.matches_id(&target));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            continue;
        }

        if line_type == "GENERIC" {
            if !apply_agy_tool_result(&mut jobs, &v) {
                apply_agy_generic_task_id(&mut jobs, &v);
            }
            continue;
        }

        // Map tool responses back to pending `schedule` calls so subsequent
        // `manage_task(Action="kill", TaskId=...)` matches the assigned task ID.
        if let Some(results) = v
            .get("tool_results")
            .or_else(|| v.get("responses"))
            .and_then(Value::as_array)
        {
            for res in results {
                apply_agy_tool_result(&mut jobs, res);
            }
        } else {
            apply_agy_tool_result(&mut jobs, &v);
        }
    }

    jobs.into_iter()
        .filter(|j| j.is_live(now_ms))
        .count()
        .min(u32::MAX as usize) as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgyGenericTaskKind {
    Cron,
    Timer,
    Other,
    Unspecified,
}

fn classify_agy_task_description(text: &str) -> AgyGenericTaskKind {
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(pos) = lower.find("task description:") {
            let rest = lower[pos + "task description:".len()..].trim_start();
            if rest.starts_with("cron:") || rest == "cron" {
                return AgyGenericTaskKind::Cron;
            }
            if rest.starts_with("timer:") || rest == "timer" {
                return AgyGenericTaskKind::Timer;
            }
            return AgyGenericTaskKind::Other;
        }
    }
    AgyGenericTaskKind::Unspecified
}

fn extract_with_task_id(text: &str) -> Option<String> {
    const MARKER: &str = "with task id:";
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(pos) = lower.find(MARKER) {
            let after = &line[pos + MARKER.len()..];
            if let Some(tok) = after.split_whitespace().next() {
                if let Some(clean) = clean_id_token(tok) {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn apply_agy_generic_task_id(jobs: &mut [TrackedCron], obj: &Value) {
    let is_err = obj.get("is_error").and_then(Value::as_bool) == Some(true)
        || obj.get("status").and_then(Value::as_str) == Some("ERROR");
    if is_err {
        return;
    }
    let text = obj
        .get("content")
        .or_else(|| obj.get("text"))
        .or_else(|| obj.get("output"))
        .or_else(|| obj.get("result"))
        .map(collect_content_text)
        .unwrap_or_default();
    if text.is_empty() {
        return;
    }
    let Some(task_id) = extract_with_task_id(&text) else {
        return;
    };
    let recurring_filter = match classify_agy_task_description(&text) {
        AgyGenericTaskKind::Cron => Some(true),
        AgyGenericTaskKind::Timer => Some(false),
        AgyGenericTaskKind::Other => return,
        AgyGenericTaskKind::Unspecified => None,
    };
    if jobs
        .iter()
        .any(|j| j.job_id.as_deref() == Some(task_id.as_str()))
    {
        return;
    }
    let target_batch = jobs
        .iter()
        .filter(|j| j.job_id.is_none() && recurring_filter.is_none_or(|r| j.recurring == r))
        .map(|j| j.batch_line)
        .max();
    if let Some(batch) = target_batch {
        if let Some(job) = jobs.iter_mut().find(|j| {
            j.batch_line == batch
                && j.job_id.is_none()
                && recurring_filter.is_none_or(|r| j.recurring == r)
        }) {
            job.job_id = Some(task_id);
        }
    }
}

fn apply_agy_tool_result(jobs: &mut Vec<TrackedCron>, obj: &Value) -> bool {
    let Some(cid) = obj
        .get("tool_call_id")
        .or_else(|| obj.get("call_id"))
        .or_else(|| obj.get("tool_use_id"))
        .and_then(Value::as_str)
    else {
        return false;
    };
    let Some(pos) = jobs.iter().position(|j| j.call_id == cid) else {
        return false;
    };
    let is_err = obj.get("is_error").and_then(Value::as_bool) == Some(true)
        || obj.get("status").and_then(Value::as_str) == Some("ERROR");
    if is_err {
        jobs.remove(pos);
        return true;
    }
    let tid = extract_id_field(obj)
        .or_else(|| obj.get("result").and_then(extract_id_from_value))
        .or_else(|| obj.get("output").and_then(extract_id_from_value))
        .or_else(|| obj.get("response").and_then(extract_id_from_value))
        .or_else(|| obj.get("content").and_then(extract_id_from_value));
    if let Some(tid) = tid {
        jobs[pos].job_id = Some(tid);
        return true;
    }
    false
}

fn extract_agy_args(tc: &Value) -> Value {
    let raw = tc
        .get("args")
        .or_else(|| tc.get("arguments"))
        .or_else(|| tc.get("input"));
    match raw {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    }
}

fn extract_id_field(v: &Value) -> Option<String> {
    for key in ["TaskId", "task_id", "taskId", "job_id", "jobId", "id"] {
        if let Some(s) = v.get(key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_job_id_from_claude_result(
    content: Option<&Value>,
    tool_use_result: Option<&Value>,
) -> Option<String> {
    if let Some(res) = tool_use_result {
        if let Some(id) = extract_id_from_value(res) {
            return Some(id);
        }
    }
    content.and_then(extract_id_from_value)
}

fn extract_id_from_value(v: &Value) -> Option<String> {
    if let Some(id) = extract_id_field(v) {
        return Some(id);
    }
    let text = collect_content_text(v);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
        if let Some(id) = extract_id_field(&parsed) {
            return Some(id);
        }
    }
    extract_id_from_text(trimmed)
}

fn extract_id_from_text(text: &str) -> Option<String> {
    if let Some(id) = extract_xml_tag(text, "task-id").or_else(|| extract_xml_tag(text, "job-id")) {
        return Some(id);
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, &w) in words.iter().enumerate() {
        let lower = w.to_ascii_lowercase();
        for prefix in ["taskid=", "task_id=", "job_id=", "jobid=", "id="] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                let offset = w.len() - rest.len();
                if let Some(clean) = clean_id_token(&w[offset..]) {
                    return Some(clean);
                }
            }
        }
        let key = lower.trim_end_matches(':');
        if matches!(
            key,
            "id" | "job_id" | "jobid" | "task_id" | "taskid" | "job" | "task"
        ) {
            if let Some(&next) = words.get(i + 1) {
                if let Some(clean) = clean_id_token(next) {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn clean_id_token(raw: &str) -> Option<String> {
    let tok = raw.trim_matches(|c: char| {
        matches!(
            c,
            ',' | '.' | ')' | '(' | ';' | ':' | '"' | '\'' | '`' | '[' | ']' | '{' | '}'
        )
    });
    if tok.is_empty() {
        return None;
    }
    let lower = tok.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "id" | "is"
            | "was"
            | "for"
            | "with"
            | "created"
            | "scheduled"
            | "deleted"
            | "recurring"
            | "one-shot"
            | "job"
            | "task"
    ) {
        return None;
    }
    Some(tok.to_string())
}

fn collect_content_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.as_str().or_else(|| p.get("text").and_then(Value::as_str)))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => map
            .get("text")
            .or_else(|| map.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

fn parse_positive_secs(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    let secs = if let Some(n) = v.as_i64() {
        n
    } else if let Some(u) = v.as_u64() {
        i64::try_from(u).ok()?
    } else {
        let f = v.as_f64()?;
        if !f.is_finite() || f <= 0.0 || f > 9_000_000_000_000_000_000.0 {
            return None;
        }
        f.ceil() as i64
    };
    (secs > 0).then_some(secs)
}

fn parse_positive_ms(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    let ms = if let Some(n) = v.as_i64() {
        n
    } else if let Some(u) = v.as_u64() {
        i64::try_from(u).ok()?
    } else {
        let f = v.as_f64()?;
        if !f.is_finite() || f <= 0.0 || f > 9_000_000_000_000_000_000.0 {
            return None;
        }
        f.round() as i64
    };
    (ms > 0).then_some(ms)
}

fn local_utc_offset(unix_secs: i64) -> time::UtcOffset {
    let secs = unix_secs as libc::time_t;
    // SAFETY: `localtime_r` initializes `tm` via a valid stack out-pointer.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        tm
    };
    i32::try_from(tm.tm_gmtoff)
        .ok()
        .and_then(|s| time::UtcOffset::from_whole_seconds(s).ok())
        .unwrap_or(time::UtcOffset::UTC)
}

fn normalize_epoch_ms(n: i64) -> i64 {
    if n > 0 && n < 10_000_000_000 {
        n.saturating_mul(1000)
    } else {
        n
    }
}

fn normalize_epoch_f64_ms(f: f64) -> Option<i64> {
    if !f.is_finite() || f < 0.0 || f > 9_000_000_000_000_000_000.0 {
        return None;
    }
    if f > 0.0 && f < 10_000_000_000.0 {
        Some((f * 1000.0).round() as i64)
    } else {
        Some(f.round() as i64)
    }
}

fn parse_timestamp_dt(v: &Value) -> Option<time::OffsetDateTime> {
    let raw = v.get("created_at").or_else(|| v.get("timestamp"))?;
    if let Some(s) = raw.as_str() {
        return time::OffsetDateTime::parse(
            s.trim(),
            &time::format_description::well_known::Rfc3339,
        )
        .ok();
    }
    let ms = parse_json_timestamp_ms(raw)?;
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).ok()
}

fn offset_dt_to_ms(dt: time::OffsetDateTime) -> Option<i64> {
    i64::try_from(dt.unix_timestamp_nanos() / 1_000_000).ok()
}

fn parse_timestamp_ms(v: &Value) -> Option<i64> {
    let raw = v.get("created_at").or_else(|| v.get("timestamp"))?;
    parse_json_timestamp_ms(raw)
}

fn parse_json_timestamp_ms(raw: &Value) -> Option<i64> {
    if let Some(s) = raw.as_str() {
        let trimmed = s.trim();
        if let Ok(n) = trimmed.parse::<i64>() {
            return Some(normalize_epoch_ms(n));
        }
        if let Ok(f) = trimmed.parse::<f64>() {
            return normalize_epoch_f64_ms(f);
        }
        let dt =
            time::OffsetDateTime::parse(trimmed, &time::format_description::well_known::Rfc3339)
                .ok()?;
        return offset_dt_to_ms(dt);
    }
    if let Some(n) = raw.as_i64() {
        return Some(normalize_epoch_ms(n));
    }
    if let Some(u) = raw.as_u64() {
        return i64::try_from(u).ok().map(normalize_epoch_ms);
    }
    if let Some(f) = raw.as_f64() {
        return normalize_epoch_f64_ms(f);
    }
    None
}

/// Compute the next fire timestamp (Unix ms) strictly after `after` for a
/// 5-field cron expression (`minute hour dom month dow`) in `after`'s offset.
fn next_cron_fire_ms(expr: &str, after: time::OffsetDateTime) -> Option<i64> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return None;
    }
    let minutes = parse_cron_mask(fields[0], 0, 59, false)?;
    let hours = parse_cron_mask(fields[1], 0, 23, false)?;
    let doms = parse_cron_mask(fields[2], 1, 31, false)?;
    let months = parse_cron_mask(fields[3], 1, 12, false)?;
    let dows = parse_cron_mask(fields[4], 0, 6, true)?;
    let dom_wild = matches!(fields[2], "*" | "*/1");
    let dow_wild = matches!(fields[4], "*" | "*/1");

    let start_secs = (after.unix_timestamp().div_euclid(60) + 1) * 60;
    let start_dt = time::OffsetDateTime::from_unix_timestamp(start_secs)
        .ok()?
        .to_offset(after.offset());
    let offset = after.offset();

    let mut year = start_dt.year();
    let mut month = start_dt.month() as u8;
    let mut day = start_dt.day();
    let mut hour = start_dt.hour();
    let mut minute = start_dt.minute();
    let max_year = year + 4;

    while year <= max_year {
        if (months & (1u64 << month)) == 0 {
            month += 1;
            if month > 12 {
                month = 1;
                year += 1;
            }
            day = 1;
            hour = 0;
            minute = 0;
            continue;
        }
        let Ok(m_enum) = time::Month::try_from(month) else {
            return None;
        };
        let Ok(date) = time::Date::from_calendar_date(year, m_enum, day) else {
            // Day exceeds days in this month -> advance to 1st of next month.
            month += 1;
            if month > 12 {
                month = 1;
                year += 1;
            }
            day = 1;
            hour = 0;
            minute = 0;
            continue;
        };
        let dow = date.weekday().number_days_from_sunday();
        let dom_ok = (doms & (1u64 << day)) != 0;
        let dow_ok = (dows & (1u64 << dow)) != 0;
        let day_match = match (dom_wild, dow_wild) {
            (true, true) => true,
            (true, false) => dow_ok,
            (false, true) => dom_ok,
            (false, false) => dom_ok || dow_ok,
        };
        if !day_match {
            let next_date = date.next_day()?;
            year = next_date.year();
            month = next_date.month() as u8;
            day = next_date.day();
            hour = 0;
            minute = 0;
            continue;
        }
        if (hours & (1u64 << hour)) == 0 {
            hour += 1;
            minute = 0;
            if hour > 23 {
                let next_date = date.next_day()?;
                year = next_date.year();
                month = next_date.month() as u8;
                day = next_date.day();
                hour = 0;
            }
            continue;
        }
        if (minutes & (1u64 << minute)) == 0 {
            minute += 1;
            if minute > 59 {
                minute = 0;
                hour += 1;
                if hour > 23 {
                    let next_date = date.next_day()?;
                    year = next_date.year();
                    month = next_date.month() as u8;
                    day = next_date.day();
                    hour = 0;
                }
            }
            continue;
        }
        let clock = time::Time::from_hms(hour, minute, 0).ok()?;
        let dt = time::PrimitiveDateTime::new(date, clock).assume_offset(offset);
        return offset_dt_to_ms(dt);
    }

    None
}

fn parse_cron_mask(field: &str, min: u8, max: u8, is_dow: bool) -> Option<u64> {
    if field.is_empty() {
        return None;
    }
    let mut mask = 0u64;
    for part in field.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => {
                let st: u8 = s.parse().ok()?;
                if st == 0 {
                    return None;
                }
                (r, st)
            }
            None => (part, 1),
        };
        let (start, end) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            let lo = parse_cron_val(a, min, max, is_dow)?;
            let hi = parse_cron_val(b, min, max, is_dow)?;
            if lo > hi {
                return None;
            }
            (lo, hi)
        } else {
            let v = parse_cron_val(range, min, max, is_dow)?;
            (v, v)
        };
        let mut cur = start;
        while cur <= end {
            let bit = if is_dow && cur == 7 { 0 } else { cur };
            mask |= 1u64 << bit;
            match cur.checked_add(step) {
                Some(n) => cur = n,
                None => break,
            }
        }
    }
    (mask != 0).then_some(mask)
}

fn parse_cron_val(raw: &str, min: u8, max: u8, is_dow: bool) -> Option<u8> {
    let v: u8 = raw.parse().ok()?;
    let ceiling = if is_dow { 7 } else { max };
    if v < min || v > ceiling {
        return None;
    }
    Some(v)
}

/// Detect all three active task categories for one slot. Non-running slots
/// always short-circuit to [`ActiveTasks::default()`].
pub fn detect_for_slot(
    slot: &Slot,
    effective: Status,
    now_ms: i64,
    process_table: &[ProcessRow],
    agy_summaries: &mut Option<AgySummarySnapshot>,
) -> ActiveTasks {
    if effective != Status::Running {
        return ActiveTasks::default();
    }
    let background = slot
        .pid
        .map_or(0, |pid| count_background_processes(pid, process_table));
    let subagent = count_subagents(slot, now_ms, agy_summaries);
    let min_cron_created_ms = if slot.agent == "agy" {
        None
    } else {
        slot.pid_start
            .as_deref()
            .and_then(crate::proc::start_time_epoch_secs)
            .map(|secs| {
                secs.saturating_mul(1000)
                    .saturating_sub(CRON_PID_START_SLACK_MS)
            })
    };
    let cron = slot.transcript_path.as_deref().map_or(0, |tp| {
        count_session_crons_since(&slot.agent, Path::new(tp), now_ms, min_cron_created_ms)
    });
    ActiveTasks {
        background,
        subagent,
        cron,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slot::Notes;

    fn test_slot(agent: &str, session_id: &str, cwd: &str, transcript: Option<&Path>) -> Slot {
        Slot {
            slot_id: format!("slot-{session_id}"),
            agent: agent.into(),
            session_id: session_id.into(),
            session_ids: vec![session_id.into()],
            name: Some(session_id.into()),
            cwd: cwd.into(),
            pid: Some(100),
            pid_start: None,
            tmux: None,
            status: Status::Running,
            end_reason: None,
            notes: Notes::default(),
            launch_args: vec![],
            transcript_path: transcript.map(|p| p.to_string_lossy().into_owned()),
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 0,
            last_active_at_ms: 0,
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

    fn agy_summary(
        cid: &str,
        workspace: &str,
        status: &str,
        not_fully_idle: bool,
        killed: bool,
        parent_id: Option<&str>,
    ) -> AgyConversationSummary {
        AgyConversationSummary {
            conversation_id: cid.into(),
            title: None,
            explicit_rename: None,
            status: Some(status.into()),
            not_fully_idle,
            killed,
            last_modified_time: None,
            workspace: Some(workspace.into()),
            preview: None,
            parent_id: parent_id.map(String::from),
            is_subagent: parent_id.is_some(),
        }
    }

    fn proc_row(pid: u32, ppid: u32, stat: &str, args: &str) -> ProcessRow {
        ProcessRow {
            pid,
            ppid,
            stat: stat.into(),
            args: args.into(),
        }
    }

    fn agy_snapshot(
        summaries: Vec<AgyConversationSummary>,
        has_parent_column: bool,
    ) -> AgySummarySnapshot {
        AgySummarySnapshot {
            summaries,
            has_parent_column,
        }
    }

    #[test]
    fn agy_subagent_never_cross_attributes_sibling_session_in_same_workspace() {
        let ws = "/work/proj";
        let slot_a = test_slot("agy", "sess-a", ws, None);
        let slot_b = test_slot("agy", "sess-b", ws, None);

        // Two sibling AGY sessions share the exact same workspace; only A has an active child.
        let summaries = vec![
            agy_summary("sess-a", ws, "CASCADE_RUN_STATUS_IDLE", true, false, None),
            agy_summary("sess-b", ws, "CASCADE_RUN_STATUS_IDLE", false, false, None),
            agy_summary(
                "child-a1",
                ws,
                "CASCADE_RUN_STATUS_RUNNING",
                true,
                false,
                Some("sess-a"),
            ),
            // Killed child of A must not count.
            agy_summary(
                "child-dead",
                ws,
                "CASCADE_RUN_STATUS_RUNNING",
                true,
                true,
                Some("sess-a"),
            ),
        ];
        let modern = agy_snapshot(summaries.clone(), true);
        assert_eq!(count_agy_subagents(&slot_a, &modern), 1);
        assert_eq!(
            count_agy_subagents(&slot_b, &modern),
            0,
            "sibling session B in the same workspace must never inherit A's subagent"
        );

        // Grandchild C -> child-a1 -> sess-a: both active descendants attribute to A only.
        let mut with_grandchild = summaries;
        with_grandchild.push(agy_summary(
            "grandchild-c",
            ws,
            "CASCADE_RUN_STATUS_RUNNING",
            true,
            false,
            Some("child-a1"),
        ));
        let modern_gc = agy_snapshot(with_grandchild, true);
        assert_eq!(count_agy_subagents(&slot_a, &modern_gc), 2);
        assert_eq!(count_agy_subagents(&slot_b, &modern_gc), 0);

        // Cycle in parent_id must terminate cleanly without false attribution.
        let cyclic = agy_snapshot(
            vec![
                agy_summary("sess-a", ws, "CASCADE_RUN_STATUS_IDLE", false, false, None),
                agy_summary(
                    "cyc-1",
                    ws,
                    "CASCADE_RUN_STATUS_RUNNING",
                    true,
                    false,
                    Some("cyc-2"),
                ),
                agy_summary(
                    "cyc-2",
                    ws,
                    "CASCADE_RUN_STATUS_RUNNING",
                    true,
                    false,
                    Some("cyc-1"),
                ),
            ],
            true,
        );
        assert_eq!(count_agy_subagents(&slot_a, &cyclic), 0);

        // Modern DB (`has_parent_column == true`) with zero active children and
        // `not_fully_idle == true` (e.g. idle session holding a background
        // `run_command`) MUST return 0 and never falsely report a subagent.
        let modern_bg_only = agy_snapshot(
            vec![agy_summary(
                "sess-a",
                ws,
                "CASCADE_RUN_STATUS_IDLE",
                true,
                false,
                None,
            )],
            true,
        );
        assert_eq!(
            count_agy_subagents(&slot_a, &modern_bg_only),
            0,
            "modern DB with parent_conversation_id must not trigger not_fully_idle fallback"
        );

        // Legacy AGY DB lacking `parent_conversation_id` (`has_parent_column == false`):
        // only self `!is_running && not_fully_idle` counts as 1; normal active turn
        // (`is_running() == true`) must NOT false-positive.
        let legacy = agy_snapshot(
            vec![
                agy_summary("sess-a", ws, "CASCADE_RUN_STATUS_IDLE", true, false, None),
                agy_summary(
                    "sess-b",
                    ws,
                    "CASCADE_RUN_STATUS_RUNNING",
                    true,
                    false,
                    None,
                ),
            ],
            false,
        );
        assert_eq!(count_agy_subagents(&slot_a, &legacy), 1);
        assert_eq!(count_agy_subagents(&slot_b, &legacy), 0);
    }

    #[test]
    fn claude_subagent_skips_shared_parent_dir_when_session_id_known() {
        let dir = tempfile::tempdir().unwrap();
        let tp_a = dir.path().join("sess-a.jsonl");
        let tp_b = dir.path().join("sess-b.jsonl");
        std::fs::write(&tp_a, "{}\n").unwrap();
        std::fs::write(&tp_b, "{}\n").unwrap();

        let sub_a = dir.path().join("sess-a").join("subagents");
        let sub_b = dir.path().join("sess-b").join("subagents");
        let shared = dir.path().join("subagents");
        std::fs::create_dir_all(&sub_a).unwrap();
        std::fs::create_dir_all(&sub_b).unwrap();
        std::fs::create_dir_all(&shared).unwrap();

        let open_turn = "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"go\"}}\n";
        let closed_turn = concat!(
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"done\"}}\n",
            "{\"type\":\"system\",\"subtype\":\"turn_duration\"}\n"
        );

        // Two active subagents under sess-a.
        std::fs::write(sub_a.join("agent-1.jsonl"), open_turn).unwrap();
        std::fs::write(sub_a.join("agent-2.jsonl"), open_turn).unwrap();
        // One closed stale subagent under sess-a.
        std::fs::write(sub_a.join("agent-done.jsonl"), closed_turn).unwrap();
        // A symlinked active JSONL under sess-a must be skipped.
        let outside = dir.path().join("outside.jsonl");
        std::fs::write(&outside, open_turn).unwrap();
        std::os::unix::fs::symlink(&outside, sub_a.join("agent-link.jsonl")).unwrap();

        // Active JSONL inside the shared `parent/subagents` directory.
        std::fs::write(shared.join("shared-active.jsonl"), open_turn).unwrap();

        let future_ms = crate::slot::now_ms() + 600_000;
        assert_eq!(
            count_claude_subagents(&tp_a, "sess-a", future_ms),
            2,
            "sess-a must count its 2 real open subagents, ignoring stale, symlink, and shared dir"
        );
        assert_eq!(
            count_claude_subagents(&tp_b, "sess-b", future_ms),
            0,
            "sess-b must NEVER scan shared parent/subagents or sess-a/subagents"
        );

        // Closed subagent written just now is counted within the 10s mtime window.
        assert_eq!(
            count_claude_subagents(&tp_a, "sess-a", crate::slot::now_ms()),
            3
        );
    }

    #[test]
    fn background_process_filter_excludes_lsp_mcp_and_prunes_subtrees() {
        // Table-driven check across common LSP, MCP, watcher, and infra helpers.
        let ignored_cases = [
            "/usr/local/bin/rust-analyzer",
            "rust-analyzer-proc-macro-srv",
            "node /work/node_modules/.bin/typescript-language-server --stdio",
            "node /work/node_modules/typescript/lib/tsserver.js",
            "pyright-langserver --stdio",
            "basedpyright-langserver --stdio",
            "gopls serve",
            "clangd --background-index",
            "sourcekit-lsp",
            "lua-language-server",
            "jdtls",
            "node /path/to/vtsls --stdio",
            "yaml-language-server --stdio",
            "custom-lsp --stdio",
            "custom_lsp",
            "mcp-server",
            "mcp_server --port 9000",
            "node /home/u/.npm/_npx/1/node_modules/@modelcontextprotocol/server-filesystem /work",
            "uvx fastmcp run server.py",
            "npx playwright-mcp",
            "npx chrome-devtools-mcp --isolated",
            "python3 app.py --mcp",
            "node bridge.js mcp-stdio",
            "fswatch -o /work",
            "watchman --foreground",
            "/work/node_modules/@esbuild/darwin-arm64/bin/esbuild --service=0.24.0 --ping",
            "/opt/homebrew/bin/cc-moss hook post-tool-use",
            "claude --resume abc",
            "agy",
            "/opt/homebrew/bin/antigravity",
            "tmux list-panes",
            "rex status",
            "sandbox-exec -f /tmp/p.sb /bin/sh",
            "/opt/app/chrome_crashpad_handler --monitor-self",
            "node /work/proj/node_modules/.bin/typescript-language-server --stdio",
            "npm exec @upstash/context7-mcp",
            "npm exec typescript-language-server",
            "npm exec -- @upstash/context7-mcp@latest",
            "bunx playwright-mcp",
            "pnpx chrome-devtools-mcp --isolated",
            "node /work/proj/node_modules/@upstash/context7-mcp/dist/index.js",
            "node /work/proj/node_modules/.pnpm/@upstash+context7-mcp@1.0.0/node_modules/@upstash/context7-mcp/dist/index.js",
            "python3 /venv/lib/python3.12/site-packages/fastmcp/cli.py",
            "python3 /usr/lib/python3/dist-packages/pylsp/__main__.py",
            "/Library/Application Support/Google/Antigravity/crashpad_handler --monitor-self",
            "/Users/alice/Library/Application Support/Claude/crashpad_handler --database=/tmp/db",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/130/Helpers/chrome_crashpad_handler --no-rate-limit",
            "/Applications/Visual Studio Code.app/Contents/Resources/app/extensions/ts/typescript-language-server --stdio",
            "\"/Library/Application Support/Custom/crashpad_handler\" --monitor-self",
        ];
        for cmd in ignored_cases {
            assert_eq!(
                classify_process(cmd),
                ProcessRole::IgnoreSubtree,
                "expected IgnoreSubtree for: {cmd}"
            );
        }

        // Transparent wrappers and AGY runtime containers.
        for cmd in [
            "/bin/sh -c npm run dev",
            "-zsh",
            "/opt/homebrew/bin/zsh -c \"npm run dev\"",
            "/bin/bash -l",
            "fish",
            "dash",
            "/usr/bin/env NODE_ENV=dev node app.js",
            "nohup sleep 60",
            "timeout 30 cargo test",
            "nice -n 10 make",
            "caffeinate -i",
            "script -q /dev/null",
            "/opt/agy/language_server_macos_arm64 --port 4321",
            "/opt/agy/language_server_linux_x64 --workspace /work",
            "/Users/alice/Library/Application Support/Google/Antigravity/language_server_macos_arm64 --port 4321",
        ] {
            assert_eq!(
                classify_process(cmd),
                ProcessRole::Transparent,
                "expected Transparent for: {cmd}"
            );
        }

        // Real workloads (including workspace paths named `cc-moss`/`*-mcp`/`*-lsp`,
        // test commands mentioning `mcp`, and one-shot esbuild).
        for cmd in [
            "npm run dev",
            "node vite",
            "node /work/cc-moss/apps/console/node_modules/.bin/vite dev",
            "pnpm --dir /work/my-mcp/site dev",
            "pnpm --dir /work/my-mcp dev",
            "node /work/foo-lsp/scripts/dev-server.js",
            "node /work/proj/app.js /work/my-mcp",
            "cargo test --all",
            "cargo test --filter mcp",
            "cargo test --manifest-path /work/mcp-server/Cargo.toml",
            "cargo test --manifest-path /work/chrome-devtools-mcp/Cargo.toml",
            "python3 /work/mcp_server/app.py",
            "uv run --directory /work/foo-lsp pytest",
            "esbuild src/index.ts --bundle",
            "python3 -m http.server 8000",
            "sleep 60",
            "tail -f /tmp/server.log",
        ] {
            assert_eq!(
                classify_process(cmd),
                ProcessRole::Workload,
                "expected Workload for: {cmd}"
            );
        }

        // Full tree test: pruned subtrees + idle AGY container = 0.
        let idle_tree = vec![
            proc_row(100, 1, "Ss", "claude"),
            proc_row(101, 100, "Sl", "rust-analyzer"),
            proc_row(102, 101, "S", "proc-macro-srv"),
            proc_row(103, 101, "S", "sleep 60"), // pruned because parent is rust-analyzer!
            proc_row(
                104,
                100,
                "Sl",
                "node /tmp/@modelcontextprotocol/server-filesystem /work",
            ),
            proc_row(105, 104, "S", "node worker.js"), // pruned under MCP server!
            proc_row(106, 100, "S", "fswatch /work"),
            proc_row(107, 100, "S", "cc-moss hook post-tool-use"),
            proc_row(108, 100, "S", "zsh"), // idle shell with no children
            proc_row(109, 100, "Sl", "/opt/agy/language_server_macos_arm64"),
            proc_row(110, 109, "S", "crashpad_handler"),
            proc_row(111, 100, "Z+", "sleep 60"), // zombie ignored
        ];
        assert_eq!(count_background_processes(100, &idle_tree), 0);

        // AGY container -> zsh -c "npm run dev" -> node vite -> child worker = 1.
        let mut one_workload = idle_tree.clone();
        one_workload.push(proc_row(120, 109, "S", "zsh -c \"npm run dev\""));
        one_workload.push(proc_row(121, 120, "Sl", "node vite"));
        one_workload.push(proc_row(122, 121, "S", "node vite-worker"));
        assert_eq!(count_background_processes(100, &one_workload), 1);

        // Second parallel background command -> 2.
        let mut two_workloads = one_workload;
        two_workloads.push(proc_row(130, 100, "S", "sh -c \"cargo test\""));
        two_workloads.push(proc_row(131, 130, "R", "cargo test"));
        two_workloads.push(proc_row(132, 131, "R", "rustc --crate-name demo"));
        assert_eq!(count_background_processes(100, &two_workloads), 2);

        // Cyclic PIDs terminate cleanly without infinite loop.
        let cyclic_tree = vec![
            proc_row(200, 1, "S", "claude"),
            proc_row(201, 200, "S", "zsh"),
            proc_row(202, 201, "S", "zsh"),
            proc_row(201, 202, "S", "zsh"),
        ];
        assert_eq!(count_background_processes(200, &cyclic_tree), 0);
    }

    #[test]
    fn session_cron_detects_claude_and_agy_loops_and_ignores_moss_global_cron() {
        let dir = tempfile::tempdir().unwrap();
        // Create a Moss global cron/jobs.json alongside to prove strict isolation.
        let moss_cron_dir = dir.path().join("state/moss/cron");
        std::fs::create_dir_all(&moss_cron_dir).unwrap();
        std::fs::write(
            moss_cron_dir.join("jobs.json"),
            r#"[{"id":"global-1","schedule":"*/5 * * * *","enabled":true}]"#,
        )
        .unwrap();

        // Empty Claude transcript with Moss global cron present -> 0.
        let empty_tp = dir.path().join("empty.jsonl");
        std::fs::write(&empty_tp, "{}\n").unwrap();
        let t0 = 1_796_810_400_000_i64; // 2026-12-09T10:00:00Z
        assert_eq!(count_session_crons("claude", &empty_tp, t0), 0);

        // Claude: 2 recurring CronCreate + 1 CronDelete -> net 1.
        let claude_tp = dir.path().join("claude-cron.jsonl");
        let claude_lines = concat!(
            r#"{"type":"assistant","timestamp":"2026-12-09T10:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"CronCreate","input":{"cron":"*/5 * * * *","prompt":"ping","recurring":true}},{"type":"tool_use","id":"tu_2","name":"CronCreate","input":{"cron":"*/10 * * * *","prompt":"poll","recurring":true}}]}}"#,
            "\n",
            r#"{"type":"user","timestamp":"2026-12-09T10:00:01Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"Scheduled recurring job job-alpha (*/5 * * * *)"},{"type":"tool_result","tool_use_id":"tu_2","content":"{\"job_id\":\"job-beta\"}"}]}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-12-09T10:01:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_3","name":"CronDelete","input":{"id":"job-alpha"}}]}}"#,
            "\n"
        );
        std::fs::write(&claude_tp, claude_lines).unwrap();
        assert_eq!(count_session_crons("claude", &claude_tp, t0 + 120_000), 1);

        // Claude one-shot (`recurring: false`): active before fire time, 0 after expiry.
        // Build the fallback cron expression in the host's local timezone (matching Claude Code).
        let oneshot_fire_dt = time::OffsetDateTime::from_unix_timestamp((t0 + 300_000) / 1000)
            .unwrap()
            .to_offset(local_utc_offset((t0 + 300_000) / 1000));
        let oneshot_cron = format!(
            "{} {} {} {} *",
            oneshot_fire_dt.minute(),
            oneshot_fire_dt.hour(),
            oneshot_fire_dt.day(),
            oneshot_fire_dt.month() as u8
        );
        let oneshot_tp = dir.path().join("claude-oneshot.jsonl");
        std::fs::write(
            &oneshot_tp,
            format!(
                concat!(
                    r#"{{"type":"assistant","timestamp":"2026-12-09T10:00:00Z","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"tu_once","name":"CronCreate","input":{{"cron":"{cron}","prompt":"remind","recurring":false}}}}]}}}}"#,
                    "\n",
                    r#"{{"type":"user","timestamp":"2026-12-09T10:00:01Z","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"tu_once","content":"{{\"id\":\"job-once\"}}"}}]}}}}"#,
                    "\n"
                ),
                cron = oneshot_cron,
            ),
        )
        .unwrap();
        // t0 + 2m < t0 + 5m -> still active (1).
        assert_eq!(count_session_crons("claude", &oneshot_tp, t0 + 120_000), 1);
        // t0 + 6m > t0 + 5m -> expired (0).
        assert_eq!(count_session_crons("claude", &oneshot_tp, t0 + 360_000), 0);

        // Claude one-shot cleared immediately by `<task-notification>` even before expiry.
        let notified_tp = dir.path().join("claude-notified.jsonl");
        std::fs::write(
            &notified_tp,
            concat!(
                r#"{"type":"assistant","timestamp":"2026-12-09T10:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_once2","name":"CronCreate","input":{"cron":"30 10 9 12 *","prompt":"remind","recurring":false}}]}}"#,
                "\n",
                r#"{"type":"user","timestamp":"2026-12-09T10:00:01Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_once2","content":"{\"id\":\"job-once2\"}"}]}}"#,
                "\n",
                r#"{"type":"user","timestamp":"2026-12-09T10:02:00Z","message":{"role":"user","content":"<task-notification><task-id>job-once2</task-id><status>completed</status></task-notification>"}}"#,
                "\n"
            ),
        )
        .unwrap();
        assert_eq!(count_session_crons("claude", &notified_tp, t0 + 180_000), 0);

        // AGY: CronExpression + DurationSeconds (unexpired vs expired) + manage_task(kill).
        let agy_tp = dir.path().join("agy-sched.jsonl");
        let agy_before_kill = concat!(
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-09T10:00:00Z","tool_calls":[{"id":"call_cron","name":"schedule","args":{"CronExpression":"*/5 * * * *","Prompt":"watch"}},{"id":"call_timer","name":"schedule","args":{"DurationSeconds":120,"Prompt":"ping later"}}]}"#,
            "\n",
            r#"{"step_index":2,"type":"TOOL_RESULT","tool_call_id":"call_cron","result":{"TaskId":"sched-cron-1"}}"#,
            "\n"
        );
        std::fs::write(&agy_tp, agy_before_kill).unwrap();
        // 60s later: both recurring cron and 120s one-shot timer are active -> 2.
        assert_eq!(count_session_crons("agy", &agy_tp, t0 + 60_000), 2);
        // 180s later: 120s timer expired, recurring cron remains -> 1.
        assert_eq!(count_session_crons("agy", &agy_tp, t0 + 180_000), 1);

        // After manage_task(Action="kill", TaskId="sched-cron-1") -> 0.
        let agy_after_kill = format!(
            "{agy_before_kill}{}",
            r#"{"step_index":3,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-09T10:04:00Z","tool_calls":[{"id":"call_kill","name":"manage_task","args":{"Action":"kill","TaskId":"sched-cron-1"}}]}"#
        );
        std::fs::write(&agy_tp, agy_after_kill).unwrap();
        assert_eq!(count_session_crons("agy", &agy_tp, t0 + 250_000), 0);

        // Symlinked transcript is refused and returns 0.
        let link_tp = dir.path().join("link.jsonl");
        std::os::unix::fs::symlink(&claude_tp, &link_tp).unwrap();
        assert_eq!(count_session_crons("claude", &link_tp, t0 + 120_000), 0);
    }

    #[test]
    fn non_running_slot_always_returns_empty_active_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let tp = dir.path().join("sess-stop.jsonl");
        std::fs::write(
            &tp,
            r#"{"type":"assistant","timestamp":"2026-12-09T10:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"CronCreate","input":{"cron":"*/5 * * * *","prompt":"ping","recurring":true}}]}}"#,
        )
        .unwrap();
        let sub_dir = dir.path().join("sess-stop").join("subagents");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::write(
            sub_dir.join("agent-1.jsonl"),
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n",
        )
        .unwrap();

        let slot = test_slot("claude", "sess-stop", "/work", Some(&tp));
        let table = vec![
            proc_row(100, 1, "S", "claude"),
            proc_row(101, 100, "S", "sleep 60"),
        ];
        let mut agy_cache = None;
        let now = crate::slot::now_ms();

        // Running sees all 3 active categories.
        assert_eq!(
            detect_for_slot(&slot, Status::Running, now, &table, &mut agy_cache),
            ActiveTasks {
                background: 1,
                subagent: 1,
                cron: 1,
            }
        );
        // Closed and Interrupted always return all zeros.
        assert_eq!(
            detect_for_slot(&slot, Status::Closed, now, &table, &mut agy_cache),
            ActiveTasks::default()
        );
        assert_eq!(
            detect_for_slot(&slot, Status::Interrupted, now, &table, &mut agy_cache),
            ActiveTasks::default()
        );
    }

    #[test]
    fn agy_generic_transcript_binds_task_id_and_kills_to_zero() {
        let dir = tempfile::tempdir().unwrap();
        let tp = dir.path().join("transcript_full.jsonl");
        let t0 = 1_796_810_400_000_i64; // 2026-12-09T10:00:00Z
        let conv = "f453c115-d553-4d4b-95e5-92180924aba4";

        // Realistic AGY transcript_full.jsonl: `PLANNER_RESPONSE.tool_calls` have
        // NO `id`/`call_id`, and task IDs arrive on subsequent `GENERIC` lines.
        // An interleaved background `run_command` GENERIC (`Task Description: Command:`)
        // must NOT steal the binding from `schedule` Cron/Timer entries.
        let before_kills = format!(
            concat!(
                r#"{{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-09T10:00:00Z","tool_calls":[{{"name":"run_command","args":{{"CommandLine":"cargo test"}}}},{{"name":"schedule","args":{{"CronExpression":"*/5 * * * *","Prompt":"poll ci"}}}},{{"name":"schedule","args":{{"DurationSeconds":600,"Prompt":"check later"}}}}]}}"#,
                "\n",
                r#"{{"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-12-09T10:00:01Z","content":"Tool is running as a background task with task id: {conv}/task-0001\nTask Description: Command: cargo test"}}"#,
                "\n",
                r#"{{"step_index":3,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-12-09T10:00:02Z","content":"Tool is running as a background task with task id: {conv}/task-0002\nTask Description: Cron: */5 * * * * poll ci"}}"#,
                "\n",
                r#"{{"step_index":4,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-12-09T10:00:03Z","content":"Tool is running as a background task with task id: {conv}/task-0003\nTask Description: Timer: 600s check later"}}"#,
                "\n",
            ),
            conv = conv
        );
        std::fs::write(&tp, &before_kills).unwrap();
        // Both Cron and Timer are live at t0 + 60s.
        assert_eq!(count_session_crons("agy", &tp, t0 + 60_000), 2);

        // Killing the unrelated `run_command` task leaves both schedules intact.
        let after_kill_cmd = format!(
            "{before_kills}{}\n",
            format_args!(
                r#"{{"step_index":5,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-09T10:01:00Z","tool_calls":[{{"name":"manage_task","args":{{"Action":"kill","TaskId":"{conv}/task-0001"}}}}]}}"#
            )
        );
        std::fs::write(&tp, &after_kill_cmd).unwrap();
        assert_eq!(count_session_crons("agy", &tp, t0 + 65_000), 2);

        // Killing the Cron task removes only the Cron (Timer remains -> 1).
        let after_kill_cron = format!(
            "{after_kill_cmd}{}\n",
            format_args!(
                r#"{{"step_index":6,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-09T10:02:00Z","tool_calls":[{{"name":"manage_task","args":{{"Action":"kill","TaskId":"{conv}/task-0002"}}}}]}}"#
            )
        );
        std::fs::write(&tp, &after_kill_cron).unwrap();
        assert_eq!(count_session_crons("agy", &tp, t0 + 130_000), 1);

        // Killing the Timer task brings the count cleanly to 0 before expiry.
        let after_kill_both = format!(
            "{after_kill_cron}{}\n",
            format_args!(
                r#"{{"step_index":7,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-09T10:03:00Z","tool_calls":[{{"name":"manage_task","args":{{"Action":"kill","TaskId":"{conv}/task-0003"}}}}]}}"#
            )
        );
        std::fs::write(&tp, &after_kill_both).unwrap();
        assert_eq!(count_session_crons("agy", &tp, t0 + 190_000), 0);
    }

    #[test]
    fn claude_cron_prefers_float_next_fire_at_max_age_local_tz_and_pid_start() {
        let dir = tempfile::tempdir().unwrap();

        // 1. Float `toolUseResult.nextFireAt` (real Claude Code value `1794474624443.9412`)
        //    takes precedence over fallback cron estimate and expires cleanly to 0.
        let float_tp = dir.path().join("claude-float-next-fire.jsonl");
        std::fs::write(
            &float_tp,
            concat!(
                r#"{"type":"assistant","timestamp":"2026-11-12T09:05:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_float","name":"CronCreate","input":{"cron":"10 18 12 11 *","prompt":"ping","recurring":false}}]}}"#,
                "\n",
                r#"{"type":"user","timestamp":"2026-11-12T09:05:01Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_float","content":"Scheduled one-shot job job-flt"}]},"toolUseResult":{"id":"job-flt","recurring":false,"nextFireAt":1794474624443.9412}}"#,
                "\n"
            ),
        )
        .unwrap();
        assert_eq!(
            parse_json_timestamp_ms(&serde_json::json!(1794474624443.9412_f64)),
            Some(1_794_474_624_444)
        );
        // 1s before `nextFireAt` -> active (1); 1s after `nextFireAt` -> expired (0).
        assert_eq!(
            count_session_crons("claude", &float_tp, 1_794_474_623_444),
            1
        );
        assert_eq!(
            count_session_crons("claude", &float_tp, 1_794_474_625_444),
            0
        );

        // 2. `maxAgeMs` expires even a recurring Claude cron after `created_ms + maxAgeMs`.
        let t0 = 1_796_810_400_000_i64; // 2026-12-09T10:00:00Z
        let max_age_tp = dir.path().join("claude-max-age.jsonl");
        std::fs::write(
            &max_age_tp,
            concat!(
                r#"{"type":"assistant","timestamp":"2026-12-09T10:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_rec","name":"CronCreate","input":{"cron":"*/5 * * * *","prompt":"watch","recurring":true}}]}}"#,
                "\n",
                r#"{"type":"user","timestamp":"2026-12-09T10:00:01Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_rec","content":"Scheduled recurring job job-rec"}]},"toolUseResult":{"id":"job-rec","recurring":true,"nextFireAt":1796810700000.5,"maxAgeMs":3600000}}"#,
                "\n"
            ),
        )
        .unwrap();
        // Recurring job stays alive past its first `nextFireAt` (+5m) until `maxAgeMs` (+1h).
        assert_eq!(
            count_session_crons("claude", &max_age_tp, t0 + 1_800_000),
            1
        );
        assert_eq!(
            count_session_crons("claude", &max_age_tp, t0 + 3_601_000),
            0
        );

        // 3. Fallback `next_cron_fire_ms` uses local timezone offset rather than UTC:
        //    - UTC+09:00: `2026-12-09T10:00:00Z` == `19:00+09:00`; cron `5 19 9 12 *` fires at `+5m`.
        let jst_line = concat!(
            r#"{"type":"assistant","timestamp":"2026-12-09T10:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_jst","name":"CronCreate","input":{"cron":"5 19 9 12 *","prompt":"jst","recurring":false}}]}}"#,
            "\n"
        );
        let jst_offset = |_: i64| time::UtcOffset::from_hms(9, 0, 0).unwrap();
        assert_eq!(
            count_claude_session_crons_with_offset(jst_line, t0 + 120_000, None, &jst_offset),
            1
        );
        assert_eq!(
            count_claude_session_crons_with_offset(jst_line, t0 + 360_000, None, &jst_offset),
            0
        );

        //    - UTC-08:00 midnight rollover: `2026-12-10T07:00:00Z` == `2026-12-09 23:00-08:00`;
        //      cron `5 23 9 12 *` must fire at `+5m` (not jump 365 days in UTC!).
        let pst_base = 1_796_886_000_000_i64; // 2026-12-10T07:00:00Z
        let pst_line = concat!(
            r#"{"type":"assistant","timestamp":"2026-12-10T07:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_pst","name":"CronCreate","input":{"cron":"5 23 9 12 *","prompt":"pst","recurring":false}}]}}"#,
            "\n"
        );
        let pst_offset = |_: i64| time::UtcOffset::from_hms(-8, 0, 0).unwrap();
        assert_eq!(
            count_claude_session_crons_with_offset(pst_line, pst_base + 120_000, None, &pst_offset),
            1
        );
        assert_eq!(
            count_claude_session_crons_with_offset(pst_line, pst_base + 360_000, None, &pst_offset),
            0
        );

        // 4. `detect_for_slot` skips stale Claude `CronCreate` entries predating `slot.pid_start`
        //    while keeping live entries created after `pid_start`, and preserves all entries when
        //    `pid_start` is `None`.
        let resumed_tp = dir.path().join("claude-resumed.jsonl");
        std::fs::write(
            &resumed_tp,
            concat!(
                r#"{"type":"assistant","timestamp":"2026-12-09T09:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_stale","name":"CronCreate","input":{"cron":"*/5 * * * *","prompt":"old run","recurring":true}}]}}"#,
                "\n",
                r#"{"type":"assistant","timestamp":"2026-12-09T10:05:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_live","name":"CronCreate","input":{"cron":"*/5 * * * *","prompt":"new run","recurring":true}}]}}"#,
                "\n"
            ),
        )
        .unwrap();
        let mut slot = test_slot("claude", "sess-resumed", "/work", Some(&resumed_tp));
        let mut agy_cache = None;
        // Without `pid_start`, both entries count (backward-compatible default).
        assert_eq!(
            detect_for_slot(&slot, Status::Running, t0 + 600_000, &[], &mut agy_cache).cron,
            2
        );
        // With `pid_start` at 2026-12-09 10:00:00 UTC, only the 10:05 entry counts.
        slot.pid_start = Some("Wed Dec  9 10:00:00 2026".into());
        assert_eq!(
            detect_for_slot(&slot, Status::Running, t0 + 600_000, &[], &mut agy_cache).cron,
            1
        );
    }

    #[test]
    fn claude_multiple_task_notifications_in_single_user_message_clear_all() {
        let dir = tempfile::tempdir().unwrap();
        let t0 = 1_796_810_400_000_i64; // 2026-12-09T10:00:00Z
        let tp = dir.path().join("claude-multi-notify.jsonl");
        std::fs::write(
            &tp,
            concat!(
                r#"{"type":"assistant","timestamp":"2026-12-09T10:00:00Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"CronCreate","input":{"delay_seconds":3600,"prompt":"first","recurring":false}},{"type":"tool_use","id":"tu_2","name":"CronCreate","input":{"delay_seconds":3600,"prompt":"second","recurring":false}},{"type":"tool_use","id":"tu_rec","name":"CronCreate","input":{"cron":"*/5 * * * *","prompt":"keep","recurring":true}}]}}"#,
                "\n",
                r#"{"type":"user","timestamp":"2026-12-09T10:00:01Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"{\"id\":\"job-one\"}"},{"type":"tool_result","tool_use_id":"tu_2","content":"{\"id\":\"job-two\"}"},{"type":"tool_result","tool_use_id":"tu_rec","content":"{\"id\":\"job-rec\"}"}]}}"#,
                "\n",
                r#"{"type":"user","timestamp":"2026-12-09T10:02:00Z","message":{"role":"user","content":"<task-notification><task-id>job-one</task-id><status>completed</status></task-notification>\n<task-notification><job-id>job-two</job-id><status>completed</status></task-notification>\n<task-notification><task-id>job-rec</task-id><status>completed</status></task-notification>"}}"#,
                "\n"
            ),
        )
        .unwrap();
        // Both one-shot jobs cleared; recurring job remains active (1).
        assert_eq!(count_session_crons("claude", &tp, t0 + 180_000), 1);
    }
}
