//! `cc-moss doctor`: check every piece cc-moss installs, and say how to fix
//! what is off. Exits non-zero when something is broken.

use std::io::IsTerminal;

use anyhow::Result;
use moss_core::managed_block;
use moss_core::platform::{on_path, Tool};

use super::files::read_optional;
use super::install::{self, Paths};
use super::{alias, app, daemon, setup, skills};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Ok,
    /// Fine as it is; worth knowing.
    Note,
    /// Not installed or out of date; nothing is broken.
    Warn,
    /// Broken: doctor exits non-zero.
    Fail,
}

impl Mark {
    fn as_str(self) -> &'static str {
        match self {
            Mark::Ok => "ok",
            Mark::Note => "note",
            Mark::Warn => "warn",
            Mark::Fail => "fail",
        }
    }
}

struct Check {
    mark: Mark,
    what: String,
    detail: String,
    fix: Option<String>,
}

/// Claude Code, found the way sessions are started (`launch::claude_bin`):
/// `CC_MOSS_CLAUDE_BIN`, the PATH, then where its installers put it. A PATH
/// lookup alone calls an installed `claude` missing in shells (agents,
/// launchd, ssh commands) whose PATH lacks `~/.local/bin`.
fn claude_check() -> Check {
    let what = "Claude Code";
    let pinned = std::env::var_os("CC_MOSS_CLAUDE_BIN").is_some_and(|v| !v.is_empty());
    match super::launch::claude_bin() {
        Err(e) => check(
            Mark::Fail,
            what,
            if pinned {
                e.to_string()
            } else {
                tr!("not found", "没找到").to_string()
            },
            Some("https://code.claude.com/docs".into()),
        ),
        Ok(_) if !pinned && on_path(&["claude"]) => {
            check(Mark::Ok, what, tr!("installed", "已安装"), None)
        }
        Ok(path) => {
            let shown = home_tilde(&path);
            check(
                Mark::Ok,
                what,
                tr!(format!("installed: {shown}"), format!("已安装：{shown}")),
                None,
            )
        }
    }
}

/// `path` with the home directory written as `~`.
fn home_tilde(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path.starts_with(&format!("{home}/")) => {
            format!("~{}", &path[home.len()..])
        }
        _ => path.to_string(),
    }
}

fn check(mark: Mark, what: &str, detail: impl Into<String>, fix: Option<String>) -> Check {
    Check {
        mark,
        what: what.to_string(),
        detail: detail.into(),
        fix,
    }
}

/// True when nothing is broken. `fix` first recreates alias links that are
/// missing or broken (never touching a file that is not cc-moss's).
pub fn run(fix: bool) -> Result<bool> {
    if fix {
        let place = alias::Place::detect()?;
        let config = moss_core::config::Config::load()?;
        let done = alias::fix_links(&place, &config);
        if done.is_empty() {
            println!(
                "{}",
                tr!("No alias links to fix.", "没有需要修复的别名链接。")
            );
        }
        for line in &done {
            println!("{line}");
        }
        if let Ok((skill_changes, _)) = skills::install_changes(setup::SetupAgent::All) {
            if !skill_changes.is_empty() {
                let _ = super::files::apply(&skill_changes, &[], false, true, "doctor --fix");
            }
        }
        println!();
    }
    let mux_probe = probe_multiplexer();
    let runtime_bins = super::runtime_binaries::scan_all();
    let tcc_documents_access = super::provider::cached_tcc_documents_access();
    let checks = checks(&mux_probe, &runtime_bins, tcc_documents_access)?;
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    println!("{}", tr!("cc-moss doctor", "cc-moss 体检"));
    for c in &checks {
        let (sign, code) = match c.mark {
            Mark::Ok => ("✓", "32"),
            Mark::Note => ("·", "2"),
            Mark::Warn => ("!", "33"),
            Mark::Fail => ("✗", "31"),
        };
        let sign = if color {
            format!("\x1b[{code}m{sign}\x1b[0m")
        } else {
            sign.to_string()
        };
        println!("  {sign} {} {}", super::pad(&c.what, 18), c.detail);
        if let Some(fix) = &c.fix {
            println!("      → {fix}");
        }
    }
    let broken = checks.iter().filter(|c| c.mark == Mark::Fail).count();
    let todo = checks.iter().filter(|c| c.mark == Mark::Warn).count();
    println!();
    println!(
        "{}",
        match (broken, todo) {
            (0, 0) => tr!(
                "Everything looks healthy. MOSS approves.".to_string(),
                "一切正常，MOSS 很满意。".to_string()
            ),
            (0, n) => tr!(
                if n == 1 {
                    "Nothing broken; one thing could be better.".to_string()
                } else {
                    format!("Nothing broken; {n} things could be better.")
                },
                format!("没有坏掉的；有 {n} 处可以更好。")
            ),
            (n, _) => tr!(
                if n == 1 {
                    "One thing needs fixing.".to_string()
                } else {
                    format!("{n} things need fixing.")
                },
                format!("有 {n} 处需要修。")
            ),
        }
    );
    Ok(broken == 0)
}

/// Collect structured `doctor --json` health check snapshot without printing.
/// Returns `(ok, issues, payload)`.
pub fn collect_json_snapshot() -> Result<(bool, Vec<String>, serde_json::Value)> {
    let mux_probe = probe_multiplexer();
    let runtime_bins = super::runtime_binaries::scan_all();
    let tcc_documents_access = super::provider::cached_tcc_documents_access();
    let checks = checks(&mux_probe, &runtime_bins, tcc_documents_access)?;
    let broken = checks.iter().filter(|c| c.mark == Mark::Fail).count();
    let issues: Vec<String> = checks
        .iter()
        .filter(|c| matches!(c.mark, Mark::Fail | Mark::Warn))
        .map(|c| format!("[{}] {}: {}", c.mark.as_str(), c.what, c.detail))
        .collect();
    let agy_bin = super::launch::agy_bin().ok();
    let agy_hooks_json = if agy_bin.is_some()
        || moss_core::agy_hooks_json::hooks_path().is_some_and(|p| p.exists())
    {
        match setup::agy_hook_status() {
            Ok(setup::HookStatus::Current) => serde_json::json!({
                "status": "current",
                "missing_hooks": [],
                "broken_binary": null,
            }),
            Ok(setup::HookStatus::Outdated) => serde_json::json!({
                "status": "outdated",
                "missing_hooks": [],
                "broken_binary": null,
            }),
            Ok(setup::HookStatus::Incomplete(missing)) => serde_json::json!({
                "status": "incomplete",
                "missing_hooks": missing,
                "broken_binary": null,
            }),
            Ok(setup::HookStatus::Broken { path, missing }) => serde_json::json!({
                "status": "broken",
                "missing_hooks": [],
                "broken_binary": path,
                "broken_missing": missing,
            }),
            Err(e) => serde_json::json!({
                "status": "error",
                "error": format!("{e:#}"),
                "missing_hooks": [],
                "broken_binary": null,
            }),
        }
    } else {
        serde_json::json!({
            "status": "not_installed",
            "missing_hooks": [],
            "broken_binary": null,
        })
    };
    let check_rows: Vec<_> = checks
        .iter()
        .map(|c| {
            serde_json::json!({
                "status": c.mark.as_str(),
                "name": c.what,
                "detail": c.detail,
                "fix": c.fix,
            })
        })
        .collect();
    let sandbox = moss_core::sandbox::detect();
    let toolkit_targets = skills::status_for(setup::SetupAgent::All).unwrap_or_default();
    let bundled_skills_json: Vec<_> = skills::BUNDLED_SKILLS
        .iter()
        .map(|skill| {
            let targets =
                skills::status_for_skill(skill, setup::SetupAgent::All).unwrap_or_default();
            serde_json::json!({
                "name": skill.name,
                "expected_version": env!("CARGO_PKG_VERSION"),
                "targets": targets,
            })
        })
        .collect();
    let payload = serde_json::json!({
        "schema": 1,
        "ok": broken == 0,
        "checks": check_rows,
        "tcc_documents_access": tcc_documents_access,
        "runtime_binaries": runtime_bins,
        "sandbox": sandbox,
        "multiplexer": {
            "backend": mux_probe.backend.as_str(),
            "rex_installed": mux_probe.rex_installed,
            "rex_version": mux_probe.rex_version,
        },
        "tmux_info": {
            "bytes": mux_probe.tmux_info.bytes,
            "attached_clients": mux_probe.tmux_info.attached_clients,
            "timed_out": mux_probe.tmux_info.timed_out,
        },
        "agy": {
            "installed": agy_bin.is_some(),
            "binary": agy_bin,
            "hooks": agy_hooks_json,
        },
        "toolkit_skill": {
            "name": skills::SKILL_NAME,
            "expected_version": env!("CARGO_PKG_VERSION"),
            "targets": toolkit_targets,
        },
        "bundled_skills": bundled_skills_json,
    });
    Ok((broken == 0, issues, payload))
}

/// `cc-moss doctor --json`: structured health checks (schema 1), including
/// Antigravity (`agy`) binary and `~/.gemini/config/hooks.json` status.
pub fn run_json() -> Result<bool> {
    let (ok, _issues, payload) = collect_json_snapshot()?;
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(ok)
}

/// Optional Antigravity CLI (`agy`) binary and `~/.gemini/config/hooks.json`
/// health checks. Never fails `doctor` when `agy` is simply not installed.
fn agy_checks() -> Vec<Check> {
    let what = "Antigravity";
    let pinned = std::env::var_os("CC_MOSS_AGY_BIN").is_some_and(|v| !v.is_empty());
    let fix_agy_setup = Some("cc-moss setup --agent agy".to_string());
    let mut out = Vec::new();
    let installed = match super::launch::agy_bin() {
        Ok(_) if !pinned && on_path(&["agy"]) => {
            out.push(check(Mark::Ok, what, tr!("installed", "已安装"), None));
            true
        }
        Ok(path) => {
            let shown = home_tilde(&path);
            out.push(check(
                Mark::Ok,
                what,
                tr!(format!("installed: {shown}"), format!("已安装：{shown}")),
                None,
            ));
            true
        }
        Err(_) => {
            out.push(check(
                Mark::Note,
                what,
                tr!("optional, not installed", "可选，未安装"),
                None,
            ));
            false
        }
    };
    let has_hooks_file = moss_core::agy_hooks_json::hooks_path().is_some_and(|p| p.exists());
    if !installed && !has_hooks_file {
        return out;
    }
    let hook_label = tr!("agy hooks", "agy 钩子");
    match setup::agy_hook_status() {
        Ok(setup::HookStatus::Current) => {
            out.push(check(
                Mark::Ok,
                hook_label,
                tr!("installed", "已安装"),
                None,
            ));
        }
        Ok(setup::HookStatus::Outdated) => {
            if installed {
                out.push(check(
                    Mark::Warn,
                    hook_label,
                    tr!(
                        "missing or outdated: agy sessions are not recorded",
                        "没装或已过期：agy 会话不会被登记"
                    ),
                    fix_agy_setup,
                ));
            }
        }
        Ok(setup::HookStatus::Incomplete(missing)) => {
            out.push(check(
                Mark::Fail,
                hook_label,
                tr!(
                    format!(
                        "{} hook(s) missing ({}): session events are incomplete",
                        missing.len(),
                        missing.join(", ")
                    ),
                    format!(
                        "少了 {} 个钩子（{}）：会话事件不完整",
                        missing.len(),
                        missing.join("、")
                    )
                ),
                fix_agy_setup,
            ));
        }
        Ok(setup::HookStatus::Broken { path, missing }) => {
            out.push(check(
                Mark::Fail,
                hook_label,
                if missing {
                    tr!(
                        format!("run {path}, which is missing: agy sessions are not recorded"),
                        format!("指向的 {path} 不见了：agy 会话不会被登记")
                    )
                } else {
                    tr!(
                        format!(
                            "run {path}, which is not executable: agy sessions are not recorded"
                        ),
                        format!("指向的 {path} 不能执行：agy 会话不会被登记")
                    )
                },
                fix_agy_setup,
            ));
        }
        Err(e) => {
            out.push(check(Mark::Fail, hook_label, format!("{e:#}"), None));
        }
    }
    if installed {
        let cfg = moss_core::config::Config::load().unwrap_or_default();
        let state = moss_core::store_dir::state_dir();
        let tap_label = tr!("agy quota tap", "agy 额度探针");
        let fix_tap = Some("cc-moss agy statusline install".to_string());
        match super::agy::tap_status(&state, &cfg) {
            moss_core::agy_quota::TapStatus::Installed => {
                out.push(check(Mark::Ok, tap_label, tr!("installed", "已安装"), None))
            }
            moss_core::agy_quota::TapStatus::ChainBroken => out.push(check(
                Mark::Warn,
                tap_label,
                tr!(
                    "installed, but the statusline command it forwards to is gone",
                    "已安装，但它转发的原状态栏命令不见了"
                ),
                fix_tap,
            )),
            moss_core::agy_quota::TapStatus::Missing => out.push(check(
                Mark::Note,
                tap_label,
                tr!(
                    "not installed: agy quota and account switches are not watched",
                    "未安装：不会盯 agy 额度和账号切换"
                ),
                fix_tap,
            )),
        }
    }
    out
}

fn format_skill_targets(items: &[&skills::SkillTargetStatus], sep: &str) -> String {
    items
        .iter()
        .map(|t| format!("{} ({})", t.skill, t.agent))
        .collect::<Vec<_>>()
        .join(sep)
}

/// Bundled global skills health (`cc-moss-toolkit`, `cc-moss-watchdog`) for
/// installed agents (five-state truth).
fn toolkit_skill_check() -> Option<Check> {
    let what = "toolkit skill";
    let fix = Some("cc-moss skill setup --yes".to_string());
    match skills::status_all(setup::SetupAgent::All) {
        Ok(targets) => {
            let relevant: Vec<_> = targets
                .iter()
                .filter(|t| t.state != skills::SkillState::Unsupported)
                .collect();
            if relevant.is_empty() {
                return None;
            }
            let missing: Vec<_> = relevant
                .iter()
                .copied()
                .filter(|t| t.state == skills::SkillState::Missing)
                .collect();
            let outdated: Vec<_> = relevant
                .iter()
                .copied()
                .filter(|t| t.state == skills::SkillState::Outdated)
                .collect();
            let foreign: Vec<_> = relevant
                .iter()
                .copied()
                .filter(|t| t.state == skills::SkillState::Foreign)
                .collect();
            let current: Vec<_> = relevant
                .iter()
                .copied()
                .filter(|t| t.state == skills::SkillState::Current)
                .collect();

            if !missing.is_empty() || !outdated.is_empty() {
                let detail = match (missing.is_empty(), outdated.is_empty()) {
                    (false, true) => tr!(
                        format!("not installed: {}", format_skill_targets(&missing, ", ")),
                        format!("还没装：{}", format_skill_targets(&missing, "、"))
                    ),
                    (true, false) => tr!(
                        format!("out of date: {}", format_skill_targets(&outdated, ", ")),
                        format!("不是最新版本：{}", format_skill_targets(&outdated, "、"))
                    ),
                    _ => tr!(
                        format!(
                            "missing ({}) or out of date ({})",
                            format_skill_targets(&missing, ", "),
                            format_skill_targets(&outdated, ", ")
                        ),
                        format!(
                            "缺失（{}）或不是最新版本（{}）",
                            format_skill_targets(&missing, "、"),
                            format_skill_targets(&outdated, "、")
                        )
                    ),
                };
                return Some(check(Mark::Warn, what, detail, fix));
            }
            if !foreign.is_empty() && current.is_empty() {
                return Some(check(
                    Mark::Note,
                    what,
                    tr!("your own (kept as is)", "你自己改过的（原样保留）"),
                    None,
                ));
            }
            let mut agents: Vec<&str> = Vec::new();
            for t in &current {
                if !agents.contains(&t.agent) {
                    agents.push(t.agent);
                }
            }
            let agent_count = agents.len();
            let skill_names = skills::BUNDLED_SKILLS
                .iter()
                .map(|s| s.name)
                .collect::<Vec<_>>()
                .join(", ");
            let detail = if foreign.is_empty() {
                tr!(
                    format!(
                        "{skill_names} v{} ({agent_count} agent dir{})",
                        env!("CARGO_PKG_VERSION"),
                        if agent_count == 1 { "" } else { "s" }
                    ),
                    format!(
                        "{skill_names} v{}（已同步 {agent_count} 个代理目录）",
                        env!("CARGO_PKG_VERSION")
                    )
                )
            } else {
                tr!(
                    format!(
                        "{skill_names} v{} ({} current, {} custom kept)",
                        env!("CARGO_PKG_VERSION"),
                        current.len(),
                        foreign.len()
                    ),
                    format!(
                        "{skill_names} v{}（已同步 {} 项，自定义保留 {} 项）",
                        env!("CARGO_PKG_VERSION"),
                        current.len(),
                        foreign.len()
                    )
                )
            };
            Some(check(Mark::Ok, what, detail, None))
        }
        Err(e) => Some(check(Mark::Warn, what, format!("{e:#}"), fix)),
    }
}

/// How `cc-moss new` starts sessions: bypass by default, normal mode when
/// the config says so or a Claude Code setting turns bypass off.
fn permission_check() -> Check {
    use moss_core::config::{Config, PermissionMode};
    let what = tr!("new sessions", "新会话");
    let config = match Config::load() {
        Ok(c) => c,
        Err(e) => return check(Mark::Fail, what, format!("{e:#}"), None),
    };
    if config.claude.permission_mode == PermissionMode::Default {
        return check(
            Mark::Ok,
            what,
            tr!(
                "normal mode: Claude Code asks before it acts",
                "普通模式：Claude Code 动手前会先问你"
            ),
            None,
        );
    }
    if let Some(path) = setup::bypass_blocked_by() {
        return check(
            Mark::Note,
            what,
            tr!(
                format!(
                    "bypass is turned off by a policy in {}; new sessions start in normal mode",
                    path.display()
                ),
                format!(
                    "{} 里的管理策略禁用了 bypass，新会话按普通模式开",
                    path.display()
                )
            ),
            None,
        );
    }
    check(
        Mark::Ok,
        what,
        tr!(
            "bypass: they don't stop to ask for permission",
            "bypass：不再逐条问你权限"
        ),
        None,
    )
}

/// Read-only external container / sandbox observation. Never fails `doctor`.
fn sandbox_check() -> Check {
    let status = moss_core::sandbox::detect();
    let what = tr!("sandbox", "沙箱环境");
    let detail = if status.detected {
        let kind = status.kind.map_or("container", |k| k.as_str());
        let signals = status.signals.join(", ");
        tr!(
            format!("detected: {kind} ({signals})"),
            format!("已检测到：{kind}（{signals}）")
        )
    } else {
        tr!(
            "host (no container or sandbox detected)".to_string(),
            "宿主机（未检测到容器或沙箱）".to_string()
        )
    };
    check(Mark::Note, what, detail, None)
}

/// macOS kernel default pipe buffer size (16 KiB). Older `agy` versions (< 1.5.32)
/// invoked `tmux info` during startup without draining stdout concurrently, which
/// deadlocked whenever `tmux info` exceeded 16,384 bytes (typically ≥ 3 attached
/// clients, each dumping ~7.5 KiB of terminfo capabilities).
const TMUX_INFO_PIPE_BUF_BYTES: usize = 16_384;
/// First `agy` version observed cleanly starting when `tmux info` exceeds 16 KiB.
const AGY_TMUX_INFO_SAFE_MIN_VERSION: &str = "1.5.32";

#[derive(Debug, Clone, Default)]
struct TmuxInfoProbe {
    /// Byte length of `tmux info` stdout when the server answered within timeout.
    bytes: Option<usize>,
    /// Number of attached terminal clients (`Terminal N:` sections in `tmux info`).
    attached_clients: usize,
    /// True when `tmux info` did not finish within the bounded probe timeout.
    timed_out: bool,
}

struct MultiplexerProbe {
    backend: moss_core::host::BackendKind,
    /// `None` when default `tmux` is active (zero `rex` probing); `Some(bool)`
    /// only when `[multiplexer] backend = "rex"` is explicitly configured.
    rex_installed: Option<bool>,
    rex_version: Option<String>,
    tmux_info: TmuxInfoProbe,
}

/// Count attached client terminal sections (`Terminal <n>: ...`) in `tmux info` output.
fn count_tmux_info_terminals(raw: &[u8]) -> usize {
    String::from_utf8_lossy(raw)
        .lines()
        .filter(|line| {
            line.strip_prefix("Terminal ")
                .and_then(|rest| rest.split_once(':'))
                .is_some_and(|(num, _)| !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()))
        })
        .count()
}

/// Probe `tmux info` with a 2-second timeout while draining stdout/stderr concurrently
/// so the probe itself never deadlocks on large (> 16 KiB) terminfo dumps.
fn probe_tmux_info(socket: Option<&str>) -> TmuxInfoProbe {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    if !on_path(&["tmux"]) {
        return TmuxInfoProbe::default();
    }
    let mut cmd = Command::new("tmux");
    cmd.args(moss_core::tmux::Socket::from_config(socket).args())
        .arg("info")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => return TmuxInfoProbe::default(),
    };
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut out) = stdout_pipe {
            let _ = out.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_handle = std::thread::spawn(move || {
        if let Some(mut err) = stderr_pipe {
            let _ = std::io::copy(&mut err, &mut std::io::sink());
        }
    });

    let deadline = Instant::now() + Duration::from_secs(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return TmuxInfoProbe {
                    bytes: None,
                    attached_clients: 0,
                    timed_out: true,
                };
            }
        }
    };
    let buf = stdout_handle.join().unwrap_or_default();
    let _ = stderr_handle.join();
    if status.is_some_and(|st| st.success()) {
        TmuxInfoProbe {
            bytes: Some(buf.len()),
            attached_clients: count_tmux_info_terminals(&buf),
            timed_out: false,
        }
    } else {
        TmuxInfoProbe::default()
    }
}

/// Read-only `[multiplexer]` observation. When default `tmux` is configured,
/// skips `launch::rex_bin()` and `host_rex::detect_version()` completely
/// (zero `rex` lookups or subprocesses). Never triggers `rex --autostart`.
fn probe_multiplexer() -> MultiplexerProbe {
    let cfg = moss_core::config::Config::load().unwrap_or_default();
    let backend = cfg.multiplexer.backend;
    if backend == moss_core::host::BackendKind::Tmux {
        let tmux_info = probe_tmux_info(cfg.tmux_socket().as_deref());
        return MultiplexerProbe {
            backend,
            rex_installed: None,
            rex_version: None,
            tmux_info,
        };
    }
    let rex_installed = super::launch::rex_bin().is_some();
    let rex_version = if rex_installed {
        moss_core::host_rex::detect_version().map(|v| v.rex_version)
    } else {
        None
    };
    MultiplexerProbe {
        backend,
        rex_installed: Some(rex_installed),
        rex_version,
        tmux_info: TmuxInfoProbe::default(),
    }
}

fn evaluate_tmux_info_check(
    probe: &TmuxInfoProbe,
    agy_installed: bool,
    agy_version: Option<&str>,
) -> Option<Check> {
    let what = tr!("tmux info", "tmux 信息");
    if probe.timed_out {
        return Some(check(
            Mark::Warn,
            what,
            tr!(
                "`tmux info` did not respond within 2s — the tmux server may be wedged or blocked by macOS TCC",
                "`tmux info` 2 秒内未响应——tmux 服务可能已卡死或被 macOS TCC 阻塞"
            ),
            Some(
                tr!(
                    "check macOS Full Disk Access for tmux and restart the tmux server if wedged",
                    "检查 macOS「完全磁盘访问权限」中的 tmux 授权，必要时重启 tmux 服务"
                )
                .to_string(),
            ),
        ));
    }
    let bytes = probe.bytes?;
    if bytes < TMUX_INFO_PIPE_BUF_BYTES {
        return None;
    }
    let kib = (bytes as f64) / 1024.0;
    let clients = probe.attached_clients;
    let agy_vulnerable = agy_installed
        && agy_version
            .is_some_and(|v| super::runtime::is_newer_version(v, AGY_TMUX_INFO_SAFE_MIN_VERSION));
    if agy_vulnerable {
        let ver = agy_version.unwrap_or("unknown");
        return Some(check(
            Mark::Warn,
            what,
            tr!(
                format!(
                    "{kib:.1} KiB ({clients} attached client(s)) exceeds the 16 KiB pipe buffer and can deadlock agy {ver} on startup"
                ),
                format!(
                    "输出 {kib:.1} KiB（{clients} 个已连接客户端），超过 16 KiB 管道缓冲，可能导致旧版 agy {ver} 启动死锁"
                )
            ),
            Some(
                tr!(
                    "upgrade agy to >= 1.5.32 or detach extra tmux clients (`tmux detach-client -a`)",
                    "升级 agy 至 >= 1.5.32，或断开多余 tmux 客户端（`tmux detach-client -a`）"
                )
                .to_string(),
            ),
        ));
    }
    Some(check(
        Mark::Note,
        what,
        tr!(
            format!(
                "{kib:.1} KiB ({clients} attached client(s), above 16 KiB pipe buffer; older agy < 1.5.32 may hang on startup)"
            ),
            format!(
                "输出 {kib:.1} KiB（{clients} 个已连接客户端，超过 16 KiB 管道缓冲；旧版 agy < 1.5.32 启动可能卡死）"
            )
        ),
        None,
    ))
}

fn tmux_info_check(mux_probe: &MultiplexerProbe) -> Option<Check> {
    if mux_probe.backend != moss_core::host::BackendKind::Tmux {
        return None;
    }
    if !mux_probe.tmux_info.timed_out
        && mux_probe
            .tmux_info
            .bytes
            .is_none_or(|b| b < TMUX_INFO_PIPE_BUF_BYTES)
    {
        return None;
    }
    let agy_bin = super::launch::agy_bin().ok();
    let agy_version = agy_bin
        .as_deref()
        .and_then(|bin| super::runtime::probe_cli_version(bin, "--version"));
    evaluate_tmux_info_check(
        &mux_probe.tmux_info,
        agy_bin.is_some(),
        agy_version.as_deref(),
    )
}

fn multiplexer_check(probe: &MultiplexerProbe) -> Check {
    let what = tr!("multiplexer", "终端复用后端");
    match (
        probe.backend,
        probe.rex_installed,
        probe.rex_version.as_deref(),
    ) {
        (moss_core::host::BackendKind::Tmux, _, _) => check(
            Mark::Note,
            what,
            tr!("tmux (default)", "tmux（默认）"),
            None,
        ),
        (moss_core::host::BackendKind::Rex, Some(true), Some(ver)) => check(
            Mark::Ok,
            what,
            tr!(
                format!("rex (experimental; version {ver})"),
                format!("rex（实验性；版本 {ver}）")
            ),
            None,
        ),
        (moss_core::host::BackendKind::Rex, Some(true), None) => check(
            Mark::Ok,
            what,
            tr!("rex (experimental; installed)", "rex（实验性；已安装）"),
            None,
        ),
        (moss_core::host::BackendKind::Rex, _, _) => check(
            Mark::Warn,
            what,
            tr!(
                "rex is configured, but `rex` was not found on PATH",
                "已配置使用 rex，但 PATH 中没找到 `rex`"
            ),
            Some(
                tr!(
                    "install Rex, set CC_MOSS_REX_BIN, or run `cc-moss config set multiplexer.backend tmux`",
                    "安装 Rex、设置 CC_MOSS_REX_BIN，或运行 `cc-moss config set multiplexer.backend tmux` 切回 tmux"
                )
                .to_string(),
            ),
        ),
    }
}

/// How to install `tools`: the commands for this system, else in words.
fn install_hint(tools: &[Tool]) -> Option<String> {
    let cmds = install::commands_for(tools);
    Some(if cmds.is_empty() {
        install::manual_install_hint().to_string()
    } else {
        cmds.join(" && ")
    })
}

/// Return running session folders that configure their own project-level Claude
/// provider override, skipping macOS TCC-protected user directories when TCC
/// access is denied/blocking (`Some(false)`) to avoid 10–15s `EINTR` stalls.
fn folders_with_own_provider<'a>(
    cwds: impl IntoIterator<Item = &'a str>,
    home: Option<&std::path::Path>,
    tcc_documents_access: Option<bool>,
) -> std::collections::BTreeSet<&'a str> {
    cwds.into_iter()
        .filter(|cwd| {
            let cwd_path = std::path::Path::new(cwd);
            if super::provider::should_skip_tcc_path(cwd_path, home, tcc_documents_access) {
                return false;
            }
            ["settings.json", "settings.local.json"].iter().any(|f| {
                moss_core::provider::Snapshot::read(&cwd_path.join(".claude").join(f))
                    .is_some_and(|s| !s.keys.is_empty())
            })
        })
        .collect()
}

/// The API provider Claude Code's settings name, and whether running
/// sessions still use an older one (T2.6). Folders whose own settings pick
/// a provider are pointed out: a switch doesn't reach them.
fn provider_check(tcc_documents_access: Option<bool>) -> Option<Check> {
    let now = super::provider::current()?;
    // A model alone (`/model` writes one) is still your Claude account.
    let own_key = ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "apiKeyHelper"]
        .iter()
        .any(|k| now.keys.contains(*k));
    let mut detail = match &now.host {
        Some(host) => tr!(format!("sessions use {host}"), format!("会话连的是 {host}")),
        None if own_key => tr!(
            "sessions use an API key of your own",
            "会话用的是你自己的 API key"
        )
        .into(),
        None => tr!(
            "sessions use your Claude account",
            "会话用的是你的 Claude 账号"
        )
        .into(),
    };
    let path = moss_core::store_dir::registry_path();
    let slots = if path.exists() {
        moss_core::registry::Registry::open(&path)
            .and_then(|r| r.slots())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let running: Vec<_> = slots
        .iter()
        .filter(|s| !s.is_moss() && s.agent == "claude")
        .filter(|s| {
            s.effective_status(moss_core::proc::is_alive) == moss_core::slot::Status::Running
        })
        .collect();
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(std::path::PathBuf::from);
    let stale = running
        .iter()
        .filter(|s| {
            super::provider::restart_reason_with_tcc(
                s,
                moss_core::slot::Status::Running,
                Some(&now),
                home.as_deref(),
                tcc_documents_access,
                false,
            )
            .is_some()
        })
        .count();
    let own = folders_with_own_provider(
        running.iter().map(|s| s.cwd.as_str()),
        home.as_deref(),
        tcc_documents_access,
    );
    if !own.is_empty() {
        detail.push_str(&tr!(
            format!(
                "; {} folder(s) pick their own, a switch doesn't reach them",
                own.len()
            ),
            format!("；{} 个目录自己指定了供应商，切换对它们不生效", own.len())
        ));
    }
    // Sessions whose Claude Code reads another settings folder than the
    // daemon (a CLAUDE_CONFIG_DIR of their own): a switch has to happen there.
    let daemon_reads = super::provider::settings_path();
    let elsewhere = running
        .iter()
        .filter(|s| {
            super::provider::settings_of(s).is_some_and(|p| Some(&p) != daemon_reads.as_ref())
        })
        .count();
    let mut mark = Mark::Note;
    if elsewhere > 0 {
        mark = Mark::Warn;
        detail.push_str(&tr!(
            format!(
                "; {elsewhere} session(s) read another Claude Code settings folder than cc-moss does; set [claude] config_dir to the folder you switch in"
            ),
            format!(
                "；{elsewhere} 个会话读的 Claude Code 设置目录和 cc-moss 看的不一样；把 [claude] config_dir 设成你切换供应商的那个目录"
            )
        ));
    }
    Some(if stale > 0 {
        detail.push_str(&tr!(
            format!("; {stale} session(s) need a restart to use it"),
            format!("；{stale} 个会话要重开才能用上")
        ));
        check(
            Mark::Warn,
            tr!("API provider", "API 供应商"),
            detail,
            Some("cc-moss restart --stale".into()),
        )
    } else {
        check(mark, tr!("API provider", "API 供应商"), detail, None)
    })
}

fn runtime_binaries_check(report: &super::runtime_binaries::RuntimeBinaryReport) -> Option<Check> {
    if report.sessions.is_empty() && report.tmux_servers.is_empty() {
        return None;
    }
    let what = tr!("runtime binaries", "运行时二进制");
    let unlinked_sessions = report.unlinked_sessions();
    let outdated_sessions = report.outdated_sessions();
    let stale_tmux = report.stale_tmux_servers();

    if report.unlinked_count > 0 {
        let mut parts: Vec<String> = Vec::new();
        if !unlinked_sessions.is_empty() {
            let names: Vec<String> = unlinked_sessions
                .iter()
                .take(4)
                .map(|s| {
                    let label = s.name.as_deref().unwrap_or(&s.slot_id);
                    format!("{label} ({})", s.agent)
                })
                .collect();
            let more = if unlinked_sessions.len() > 4 {
                format!(" +{}", unlinked_sessions.len() - 4)
            } else {
                String::new()
            };
            parts.push(tr!(
                format!(
                    "{} session(s) running deleted binary: {}{more}",
                    unlinked_sessions.len(),
                    names.join(", ")
                ),
                format!(
                    "{} 个会话正在运行磁盘上已删除的旧二进制：{}{more}",
                    unlinked_sessions.len(),
                    names.join("、")
                )
            ));
        }
        if !outdated_sessions.is_empty() {
            parts.push(tr!(
                format!("{} outdated", outdated_sessions.len()),
                format!("{} 个版本滞后", outdated_sessions.len())
            ));
        }
        let unlinked_tmux: Vec<_> = stale_tmux
            .iter()
            .filter(|t| t.state == moss_core::stale_binary::BinaryState::Unlinked)
            .collect();
        if !unlinked_tmux.is_empty() {
            let labels: Vec<&str> = unlinked_tmux.iter().map(|t| t.label.as_str()).collect();
            parts.push(tr!(
                format!("tmux server binary deleted ({})", labels.join(", ")),
                format!("tmux 服务二进制已被删除（{}）", labels.join("、"))
            ));
        }
        let mut detail = parts.join(tr!("; ", "；"));
        if cfg!(target_os = "macos") {
            detail.push_str(tr!(
                " — critical: may poison macOS ~/Documents TCC cache for all sessions in this tmux server",
                " — 严重风险：可能触发 macOS tccd 路径校验失败，连带毒化同 tmux 服务的 ~/Documents 权限缓存"
            ));
        }
        let mut fixes: Vec<String> = Vec::new();
        if report.has_stale_non_moss_sessions() {
            fixes.push("cc-moss restart --stale-binary".to_string());
        }
        if report.has_stale_moss() {
            fixes.push("cc-moss moss restart".to_string());
        }
        if !unlinked_tmux.is_empty() {
            fixes.push(
                tr!(
                    "restart the stale tmux server (on macOS, re-grant Full Disk Access if Cellar path changed)",
                    "重启旧版 tmux 服务（macOS 若 Cellar 路径变更需同步在「完全磁盘访问权限」重授权）"
                )
                .to_string(),
            );
        }
        return Some(check(
            Mark::Warn,
            what,
            detail,
            (!fixes.is_empty()).then(|| fixes.join(" · ")),
        ));
    }

    if report.outdated_count > 0 {
        let mut parts: Vec<String> = Vec::new();
        if !outdated_sessions.is_empty() {
            let mut by_agent: std::collections::BTreeMap<&str, usize> =
                std::collections::BTreeMap::new();
            for s in &outdated_sessions {
                *by_agent.entry(s.agent.as_str()).or_default() += 1;
            }
            let breakdown: Vec<String> = by_agent.iter().map(|(a, n)| format!("{a}×{n}")).collect();
            parts.push(tr!(
                format!(
                    "{} session(s) on older binary ({}); next auto-update may unlink it",
                    outdated_sessions.len(),
                    breakdown.join(", ")
                ),
                format!(
                    "{} 个会话仍在跑旧版二进制（{}），下次自动更新可能删除其映像",
                    outdated_sessions.len(),
                    breakdown.join("、")
                )
            ));
        }
        if !stale_tmux.is_empty() {
            let labels: Vec<&str> = stale_tmux.iter().map(|t| t.label.as_str()).collect();
            let tcc_note = stale_tmux.iter().any(|t| t.macos_tcc_regrant_needed);
            let mut msg = tr!(
                format!("tmux server running older binary ({})", labels.join(", ")),
                format!("tmux 服务仍在跑旧版二进制（{}）", labels.join("、"))
            );
            if tcc_note {
                msg.push_str(tr!(
                    "; restarting onto a new Homebrew Cellar version requires re-granting Full Disk Access on macOS",
                    "；重启切到新版 Homebrew Cellar 路径后需在 macOS「完全磁盘访问权限」重新授权"
                ));
            }
            parts.push(msg);
        }
        let mut fixes: Vec<String> = Vec::new();
        if report.has_stale_non_moss_sessions() {
            fixes.push("cc-moss restart --stale-binary".to_string());
        }
        if report.has_stale_moss() {
            fixes.push("cc-moss moss restart".to_string());
        }
        return Some(check(
            Mark::Warn,
            what,
            parts.join(tr!("; ", "；")),
            (!fixes.is_empty()).then(|| fixes.join(" · ")),
        ));
    }

    let detail = tr!(
        format!(
            "all current ({} session(s), {} tmux server(s))",
            report.sessions.len(),
            report.tmux_servers.len()
        ),
        format!(
            "全部为最新二进制（{} 个运行中会话、{} 个 tmux 服务）",
            report.sessions.len(),
            report.tmux_servers.len()
        )
    );
    Some(check(Mark::Ok, what, detail, None))
}

fn checks(
    mux_probe: &MultiplexerProbe,
    runtime_bins: &super::runtime_binaries::RuntimeBinaryReport,
    tcc_documents_access: Option<bool>,
) -> Result<Vec<Check>> {
    let paths = Paths::detect()?;
    let zshrc = read_optional(&paths.zshrc)?.unwrap_or_default();
    let zshenv = read_optional(&paths.zshenv)?.unwrap_or_default();
    let has = managed_block::contains;
    let fix_install = Some("cc-moss install".to_string());
    let fix_setup = Some("cc-moss setup".to_string());
    let zsh = install::zsh_in_use(&paths);
    let shell = install::login_shell().unwrap_or_default();
    let skipped = |what: &str| {
        check(
            Mark::Note,
            what,
            tr!(
                format!("skipped: zsh only (your shell is {shell})"),
                format!("跳过：只支持 zsh（你用的是 {shell}）")
            ),
            None,
        )
    };
    let mut out = vec![version_check()];
    out.extend(app_check());
    out.extend(daemon_check());
    out.extend(super::moss::facts().map(|f| moss_check(&f)));
    out.extend(host_readiness_check());
    out.extend(tcc_check(tcc_documents_access));
    out.extend(runtime_binaries_check(runtime_bins));
    out.push(sandbox_check());
    out.push(multiplexer_check(mux_probe));
    out.extend(tmux_info_check(mux_probe));
    out.extend(provider_check(tcc_documents_access));

    // Claude Code and the hooks that register its sessions.
    out.push(claude_check());
    out.push(match setup::hook_status() {
        Ok(setup::HookStatus::Current) => check(
            Mark::Ok,
            tr!("hooks", "钩子"),
            tr!("installed", "已安装"),
            None,
        ),
        Ok(setup::HookStatus::Outdated) => check(
            Mark::Fail,
            tr!("hooks", "钩子"),
            tr!(
                "missing or outdated: new sessions are not recorded",
                "没装或已过期：新会话不会被登记"
            ),
            fix_setup.clone(),
        ),
        // Only the question hooks: sessions are still recorded, they just
        // can't be answered from elsewhere until the next install.
        Ok(setup::HookStatus::Incomplete(missing))
            if missing
                .iter()
                .all(|m| matches!(*m, "PreToolUse" | "PermissionRequest")) =>
        {
            check(
                Mark::Warn,
                tr!("hooks", "钩子"),
                tr!(
                    "the hooks for answering a session's questions from elsewhere aren't set up yet",
                    "替会话接住问题的钩子还没装上"
                ),
                fix_setup.clone(),
            )
        }
        Ok(setup::HookStatus::Incomplete(missing)) => check(
            Mark::Fail,
            tr!("hooks", "钩子"),
            tr!(
                format!(
                    "{} hook(s) missing ({}): session events are incomplete",
                    missing.len(),
                    missing.join(", ")
                ),
                format!(
                    "少了 {} 个钩子（{}）：会话事件不完整",
                    missing.len(),
                    missing.join("、")
                )
            ),
            fix_setup.clone(),
        ),
        Ok(setup::HookStatus::Broken { path, missing }) => check(
            Mark::Fail,
            tr!("hooks", "钩子"),
            if missing {
                tr!(
                    format!("run {path}, which is missing: new sessions are not recorded"),
                    format!("指向的 {path} 不见了：新会话不会被登记")
                )
            } else {
                tr!(
                    format!("run {path}, which is not executable: new sessions are not recorded"),
                    format!("指向的 {path} 不能执行：新会话不会被登记")
                )
            },
            fix_setup.clone(),
        ),
        Err(e) => check(Mark::Fail, tr!("hooks", "钩子"), format!("{e:#}"), None),
    });
    out.extend(agy_checks());
    if let Some(skill_check) = toolkit_skill_check() {
        out.push(skill_check);
    }
    out.push(permission_check());
    if let Some(n) = sessions_without_pid().filter(|n| *n > 0) {
        out.push(check(
            Mark::Warn,
            tr!("process ids", "进程号"),
            tr!(
                if n == 1 {
                    "1 recent session was recorded without a process id; crash recovery cannot see it"
                        .to_string()
                } else {
                    format!("{n} recent sessions were recorded without a process id; crash recovery cannot see them")
                },
                format!("{n} 个最近的会话没有记下进程号，中断后没法找回它们")
            ),
            Some(
                tr!(
                    "update Claude Code: cc-moss reads the CLAUDE_PID it sets for hooks",
                    "升级 Claude Code：cc-moss 靠它给钩子的 CLAUDE_PID 认进程"
                )
                .into(),
            ),
        ));
    }
    out.extend(alias_checks(&zshrc, zsh, &zshenv));

    // tmux and its configuration.
    out.push(if on_path(&["tmux"]) {
        let version = tmux_version();
        match version {
            Some(v) if v < (3, 2) => check(
                Mark::Warn,
                "tmux",
                tr!(
                    format!(
                        "{}.{}: prefix + t needs 3.2 or newer; everything else works",
                        v.0, v.1
                    ),
                    format!("{}.{}：prefix + t 需要 3.2 及以上，其他都能用", v.0, v.1)
                ),
                install_hint(&[Tool::Tmux]),
            ),
            Some(v) => check(Mark::Ok, "tmux", format!("{}.{}", v.0, v.1), None),
            None => check(Mark::Ok, "tmux", tr!("installed", "已安装"), None),
        }
    } else {
        check(
            Mark::Fail,
            "tmux",
            tr!("not found", "没找到"),
            install_hint(&[Tool::Tmux]),
        )
    });
    let own_tmux = read_optional(&paths.tmux_conf)?.unwrap_or_default();
    let moss_tmux = read_optional(&paths.moss_tmux_conf)?;
    out.push(match (has(&own_tmux, install::TAG_TMUX), moss_tmux) {
        (false, _) => check(
            Mark::Warn,
            tr!("tmux config", "tmux 配置"),
            tr!("not installed", "还没装"),
            fix_install.clone(),
        ),
        (true, None) => check(
            Mark::Fail,
            tr!("tmux config", "tmux 配置"),
            tr!(
                format!("{} is missing", paths.moss_tmux_conf.display()),
                format!("{} 不见了", paths.moss_tmux_conf.display())
            ),
            fix_install.clone(),
        ),
        (true, Some(t)) if t != install::rendered_tmux_conf(&paths) => check(
            Mark::Warn,
            tr!("tmux config", "tmux 配置"),
            tr!("out of date", "不是最新"),
            fix_install.clone(),
        ),
        _ => check(
            Mark::Ok,
            tr!("tmux config", "tmux 配置"),
            tr!("installed", "已安装"),
            None,
        ),
    });

    // starship: the binary, its config, and running last (pitfall #8).
    // A hand-written `starship init` errors on every shell start without
    // starship; cc-moss's prompt block checks first and just does nothing.
    let by_hand = install::starts_starship_by_hand(&zshrc);
    let ours = has(&zshrc, install::TAG_PROMPT);
    out.push(match (install::installed(Tool::Starship), by_hand, ours) {
        (true, _, _) => check(Mark::Ok, "starship", tr!("installed", "已安装"), None),
        (false, true, _) => check(
            Mark::Fail,
            "starship",
            tr!(
                "started in .zshrc but not installed",
                ".zshrc 里启用了，但没安装"
            ),
            install_hint(&[Tool::Starship]),
        ),
        (false, false, true) => check(
            Mark::Warn,
            "starship",
            tr!(
                "not installed: plain prompt for now",
                "还没装：暂时是普通提示符"
            ),
            install_hint(&[Tool::Starship]),
        ),
        (false, false, false) => check(
            Mark::Warn,
            "starship",
            tr!("not installed", "还没装"),
            fix_install.clone(),
        ),
    });
    out.push(match read_optional(&paths.starship)? {
        None => check(
            Mark::Warn,
            tr!("starship config", "starship 配置"),
            tr!("none yet", "还没有"),
            fix_install.clone(),
        ),
        Some(t) if t == install::STARSHIP_TOML => check(
            Mark::Ok,
            tr!("starship config", "starship 配置"),
            tr!("cc-moss's", "cc-moss 的"),
            None,
        ),
        Some(_) => check(
            Mark::Note,
            tr!("starship config", "starship 配置"),
            tr!("your own (kept as is)", "你自己的（原样保留）"),
            None,
        ),
    });
    let late = blocks_after_starship(&zshrc);
    out.push(if !zsh {
        skipped(tr!("prompt order", "提示符顺序"))
    } else if late.is_empty() {
        check(
            Mark::Ok,
            tr!("prompt order", "提示符顺序"),
            tr!("starship runs last", "starship 最后执行"),
            None,
        )
    } else {
        check(
            Mark::Fail,
            tr!("prompt order", "提示符顺序"),
            tr!(
                format!("after starship init: {}", late.join(", ")),
                format!("在 starship init 之后：{}", late.join("、"))
            ),
            fix_install.clone(),
        )
    });

    // Shell blocks: ssh reset (pitfall #13), PATH for scripts (pitfall #12).
    if !zsh {
        out.push(skipped(tr!("shell blocks", "shell 配置块")));
        return Ok(out);
    }
    out.push(if has(&zshrc, install::TAG_SSH) {
        check(
            Mark::Ok,
            tr!("ssh reset", "ssh 复位"),
            tr!("installed", "已安装"),
            None,
        )
    } else {
        check(
            Mark::Warn,
            tr!("ssh reset", "ssh 复位"),
            tr!(
                "a dropped ssh can leave the terminal in mouse mode",
                "ssh 断线后终端可能卡在鼠标上报模式"
            ),
            fix_install.clone(),
        )
    });
    out.push(if has(&zshenv, install::TAG_PATH) {
        check(
            Mark::Ok,
            tr!("script PATH", "脚本 PATH"),
            tr!("installed", "已安装"),
            None,
        )
    } else {
        check(
            Mark::Warn,
            tr!("script PATH", "脚本 PATH"),
            tr!(
                "`ssh host cmd` may not find Homebrew tools",
                "`ssh 主机 命令` 可能找不到 Homebrew 装的工具"
            ),
            fix_install.clone(),
        )
    });

    // Aliases: optional; their tools, and hand-written twins (pitfall #10).
    if has(&zshrc, install::TAG_ALIASES) {
        let twins = aliases_outside_block(&zshrc);
        out.push(if twins.is_empty() {
            check(
                Mark::Ok,
                tr!("shell aliases", "shell 别名"),
                tr!("installed", "已安装"),
                None,
            )
        } else {
            check(
                Mark::Warn,
                tr!("shell aliases", "shell 别名"),
                tr!(
                    format!("also defined by hand: {}", twins.join(", ")),
                    format!("手写的同名别名：{}", twins.join("、"))
                ),
                Some(
                    tr!(
                        "remove the hand-written ones so the two do not fight",
                        "删掉手写的那些，免得两边打架"
                    )
                    .into(),
                ),
            )
        });
        let missing: Vec<Tool> = install::wanted_tools(false, false, true)
            .into_iter()
            .filter(|t| !install::installed(*t))
            .collect();
        if !missing.is_empty() {
            let names: Vec<&str> = missing.iter().map(|t| t.name()).collect();
            out.push(check(
                Mark::Note,
                tr!("alias tools", "别名工具"),
                tr!(
                    format!("not installed: {}", names.join(", ")),
                    format!("没装：{}", names.join("、"))
                ),
                install_hint(&missing),
            ));
        }
    } else {
        out.push(check(
            Mark::Note,
            tr!("shell aliases", "shell 别名"),
            tr!("optional, not installed", "可选，没装"),
            Some("cc-moss install --with aliases".into()),
        ));
    }
    Ok(out)
}

/// `t` and every other native alias: its link, its command, whether the
/// shell hides it, and whether `~/.local/bin` is on `PATH`.
fn alias_checks(zshrc: &str, zsh: bool, zshenv: &str) -> Vec<Check> {
    let mut out = Vec::new();
    let place = match alias::Place::detect() {
        Ok(p) => p,
        Err(e) => return vec![check(Mark::Fail, "t", format!("{e:#}"), None)],
    };
    let config = match moss_core::config::Config::load() {
        Ok(c) => c,
        Err(e) => {
            return vec![check(
                Mark::Fail,
                tr!("aliases", "别名"),
                format!("{e:#}"),
                None,
            )]
        }
    };
    let rows = alias::rows(&place, &config, true);
    let ignored = read_optional(&place.config)
        .ok()
        .flatten()
        .map(|t| moss_core::aliases::ignored_entries(&t))
        .unwrap_or_default();
    if !ignored.is_empty() {
        out.push(check(
            Mark::Warn,
            tr!("aliases", "别名"),
            tr!(
                format!(
                    "skipped in {}: {} (an alias is a string, e.g. t = \"pick\")",
                    place.config.display(),
                    ignored.join(", ")
                ),
                format!(
                    "{} 里跳过了 {}（别名要写成字符串，比如 t = \"pick\"）",
                    place.config.display(),
                    ignored.join("、")
                )
            ),
            Some(format!(
                "cc-moss alias add {} <{}>",
                ignored[0],
                tr!("command", "命令")
            )),
        ));
    }
    let fix_doctor = Some("cc-moss doctor --fix".to_string());
    if !rows.iter().any(|r| r.name == alias::DEFAULT_NAME) {
        out.push(check(
            Mark::Warn,
            "t",
            tr!("not set up", "还没设置"),
            Some("cc-moss setup".into()),
        ));
    }
    // The 0.1 `t` was a zsh function in cc-moss's block; it hides the link.
    if zsh && managed_block::contains(zshrc, setup::ZSH_TAG) {
        out.push(check(
            Mark::Warn,
            "t",
            tr!(
                "still the old zsh function from cc-moss 0.1",
                "还是 cc-moss 0.1 的旧 zsh 函数"
            ),
            Some("cc-moss setup".into()),
        ));
    }
    for row in &rows {
        let what = row.name.clone();
        let runs = format!("→ {}", row.command);
        out.push(match row.problem(&place) {
            None => check(Mark::Ok, &what, runs, None),
            Some((detail, fix)) => {
                let mark = match row.status() {
                    "invalid" | "broken" | "foreign" => Mark::Fail,
                    _ => Mark::Warn,
                };
                let fix = match row.status() {
                    "missing" | "broken" | "stale" => fix_doctor.clone(),
                    _ => Some(fix),
                };
                check(mark, &what, format!("{runs}: {detail}"), fix)
            }
        });
    }
    if !rows.is_empty() && !place.dir_on_path() {
        // install's .zshenv block puts ~/.local/bin on PATH in new shells.
        out.push(
            if zsh && managed_block::contains(zshenv, install::TAG_PATH) {
                check(
                    Mark::Note,
                    tr!("alias PATH", "别名 PATH"),
                    tr!(
                        format!(
                            "{} joins PATH in new terminals (~/.zshenv)",
                            place.dir.display()
                        ),
                        format!(
                            "新开的终端会把 {} 加进 PATH（~/.zshenv）",
                            place.dir.display()
                        )
                    ),
                    None,
                )
            } else {
                check(
                    Mark::Warn,
                    tr!("alias PATH", "别名 PATH"),
                    tr!(
                        format!(
                            "{} is not on PATH: your shell cannot find the aliases",
                            place.dir.display()
                        ),
                        format!("{} 不在 PATH 里：shell 找不到这些别名", place.dir.display())
                    ),
                    Some(if zsh {
                        "cc-moss install".to_string()
                    } else {
                        tr!(
                        "add `export PATH=\"$HOME/.local/bin:$PATH\"` to your shell's startup file",
                        "在 shell 启动文件里加一行 `export PATH=\"$HOME/.local/bin:$PATH\"`"
                    )
                        .to_string()
                    }),
                )
            },
        );
    }
    out
}

/// This version, and whether a newer one is out. Doctor is interactive, so
/// it may ask GitHub (briefly, once a day) unless checking is turned off.
fn version_check() -> Check {
    use moss_core::update::{self, Version};
    let what = tr!("version", "版本");
    let current = Version::current();
    let config = moss_core::config::Config::load().unwrap_or_default();
    if !update::enabled_here(&config) {
        return check(
            Mark::Note,
            what,
            tr!(
                format!("{current} (new-version check skipped: turned off)"),
                format!("{current}（新版本检查已关闭，跳过）")
            ),
            None,
        );
    }
    match update::latest_checking_if_stale(update::QUICK_TIMEOUT) {
        Some(latest) if latest.is_newer_than(&current) => check(
            Mark::Warn,
            what,
            tr!(
                format!("{current}; {latest} is out"),
                format!("{current}；{latest} 已经发布")
            ),
            Some("cc-moss update".into()),
        ),
        Some(_) => check(
            Mark::Ok,
            what,
            tr!(
                format!("{current}, the latest"),
                format!("{current}，已是最新")
            ),
            None,
        ),
        None => check(
            Mark::Note,
            what,
            tr!(
                format!("{current} (could not check for a newer one)"),
                format!("{current}（没能检查有没有新版本）")
            ),
            None,
        ),
    }
}

/// The resident daemon (macOS): running, on this version.
fn daemon_check() -> Option<Check> {
    if !daemon::applies() || app::as_root() {
        return None;
    }
    let what = tr!("daemon", "守护进程");
    let r = daemon::report();
    let current = env!("CARGO_PKG_VERSION");
    Some(if !r.running {
        if daemon::plist_present() {
            check(
                Mark::Warn,
                what,
                tr!("not running", "没在运行"),
                Some("cc-moss daemon start".into()),
            )
        } else {
            check(
                Mark::Warn,
                what,
                tr!("not set up", "还没设置"),
                Some("cc-moss install".into()),
            )
        }
    } else if r.version.as_deref() != Some(current) {
        let have = r.version.clone().unwrap_or_else(|| "?".into());
        check(
            Mark::Warn,
            what,
            tr!(
                format!("running {have}, not {current}"),
                format!("跑的是 {have}，不是 {current}")
            ),
            Some("cc-moss install".into()),
        )
    } else {
        let up = daemon::uptime(&r).unwrap_or_else(|| "?".into());
        check(
            Mark::Ok,
            what,
            tr!(format!("running for {up}"), format!("运行中，已 {up}")),
            None,
        )
    })
}

/// Concise Host-mode readiness summary when `[moss] mode = "host"`.
fn host_readiness_check() -> Option<Check> {
    let cfg = moss_core::config::Config::load().unwrap_or_default();
    if cfg.moss.mode != moss_core::config::MossMode::Host {
        return None;
    }
    let report = super::host::collect_report();
    let ok = report
        .checks
        .iter()
        .filter(|c| c.status == super::host::CheckStatus::Ok)
        .count();
    let warn = report
        .checks
        .iter()
        .filter(|c| c.status == super::host::CheckStatus::Warn)
        .count();
    let total = report.checks.len();
    let what = tr!("Host Readiness", "主人模式就绪度");
    if warn == 0 {
        Some(check(
            Mark::Ok,
            what,
            tr!(
                format!("{ok}/{total} checks ok"),
                format!("{ok}/{total} 项检查通过")
            ),
            None,
        ))
    } else {
        Some(check(
            Mark::Warn,
            what,
            tr!(
                format!("{ok}/{total} ok, {warn} warning(s)"),
                format!("{ok}/{total} 通过，{warn} 项提醒")
            ),
            Some("cc-moss host check".into()),
        ))
    }
}

/// macOS TCC Documents access probe (`~/Documents` `readdir`).
fn tcc_check(tcc_documents_access: Option<bool>) -> Option<Check> {
    let what = tr!("Documents access", "文稿目录权限");
    match tcc_documents_access? {
        true => Some(check(Mark::Ok, what, tr!("granted", "已授权"), None)),
        false => Some(check(
            Mark::Warn,
            what,
            tr!(
                "denied by macOS privacy (TCC): daemon cannot open ~/Documents sessions",
                "被 macOS 隐私权限（TCC）拒绝：守护进程无法打开 ~/Documents 下的会话"
            ),
            Some(
                tr!(
                    "grant Full Disk Access to cc-moss in System Settings › Privacy & Security, or start tmux from your terminal first",
                    "在「系统设置 › 隐私与安全性 › 完全磁盘访问权限」里为 cc-moss 授权，或先在终端里启动 tmux"
                )
                .into(),
            ),
        )),
    }
}

/// Moss (macOS): on and running, and what the daemon needs to start it.
fn moss_check(f: &super::moss::Facts) -> Check {
    let what = "Moss";
    if !f.enabled {
        return check(
            Mark::Note,
            what,
            tr!("off", "已关闭"),
            Some("cc-moss moss start".into()),
        );
    }
    let missing: Vec<&str> = [(f.backend.as_str(), f.agent_found), ("tmux", f.tmux_found)]
        .iter()
        .filter(|(_, found)| !found)
        .map(|(name, _)| *name)
        .collect();
    if !missing.is_empty() {
        let names = missing.join(", ");
        return check(
            Mark::Warn,
            what,
            tr!(
                format!("the daemon can't find {names}, so it can't start Moss"),
                format!("守护进程找不到 {names}，所以没法启动 Moss")
            ),
            Some(tr!(
                format!("install {names}, then run `cc-moss install` so the daemon sees it"),
                format!("先装好 {names}，再运行 `cc-moss install` 让守护进程看得到它")
            )),
        );
    }
    if let Some(dir) = &f.fence_gap {
        let dir = dir.display();
        return check(
            Mark::Warn,
            what,
            tr!(
                format!("CLAUDE_CONFIG_DIR is {dir} here, but Moss isn't kept out of it"),
                format!("这里的 CLAUDE_CONFIG_DIR 是 {dir}，但 Moss 没被挡在外面")
            ),
            Some(tr!(
                format!("add `config_dir = \"{dir}\"` under [claude] in config.toml, then run `cc-moss install`"),
                format!("在 config.toml 的 [claude] 下加 `config_dir = \"{dir}\"`，再运行 `cc-moss install`")
            )),
        );
    }
    if let Some(kind) = f.blocked.as_deref().filter(|_| f.running) {
        let (stuck, fix) = super::moss::blocked_words(kind, f.backend);
        return check(Mark::Warn, what, stuck, Some(fix));
    }
    if f.running {
        check(Mark::Ok, what, tr!("running", "运行中"), None)
    } else {
        check(
            Mark::Warn,
            what,
            tr!("on, but not running", "已打开，但没在运行"),
            Some("cc-moss daemon start".into()),
        )
    }
}

/// The menubar app (macOS only): in an Applications folder, where its
/// notifications work, and the same version as this cc-moss.
fn app_check() -> Option<Check> {
    if !app::applies() {
        return None;
    }
    let what = tr!("menubar app", "状态栏 App");
    let current = env!("CARGO_PKG_VERSION");
    let bundled = app::bundled();
    let fix_install = Some("cc-moss install".to_string());
    let Some(installed) = app::installed() else {
        return Some(if bundled.is_some() {
            check(
                Mark::Note,
                what,
                tr!(
                    "not in an Applications folder yet: notifications need it there",
                    "还没放进「应用程序」目录：放进去才能收到通知"
                ),
                fix_install,
            )
        } else {
            check(
                Mark::Note,
                what,
                tr!(
                    "not installed (it comes with the Homebrew install and the macOS release download)",
                    "没装（Homebrew 安装和 macOS 的 Release 下载包里都带着它）"
                ),
                None,
            )
        });
    };
    let have = app::version(&installed).unwrap_or_else(|| "?".into());
    let place = app::display(&installed);
    // Two copies run two menu bar icons and say everything twice.
    let extras = app::extra_copies(&installed);
    if !extras.is_empty() {
        let others: Vec<String> = extras.iter().map(|p| app::display(p)).collect();
        return Some(check(
            Mark::Warn,
            what,
            tr!(
                format!(
                    "two copies: {place} and {}; `cc-moss install` keeps the first and moves the other to the Trash",
                    others.join(", ")
                ),
                format!(
                    "有两份：{place} 和 {}；`cc-moss install` 留下前一份，另一份移到废纸篓",
                    others.join("、")
                )
            ),
            fix_install,
        ));
    }
    if have == current {
        return Some(check(
            Mark::Ok,
            what,
            tr!(format!("{have}, in {place}"), format!("{have}，在 {place}")),
            None,
        ));
    }
    // An older app with a bundled one of the right version is one `install`
    // away (install never downgrades); otherwise the CLI itself is behind or
    // ahead, and `update` sorts both out.
    let bundled_current = bundled
        .as_deref()
        .and_then(app::version)
        .is_some_and(|v| v == current)
        && app::is_older(&have, current);
    Some(check(
        Mark::Warn,
        what,
        tr!(
            format!("{have} in {place}, but cc-moss is {current}"),
            format!("{place} 里是 {have}，但 cc-moss 是 {current}")
        ),
        Some(if bundled_current {
            "cc-moss install".to_string()
        } else {
            "cc-moss update".to_string()
        }),
    ))
}

/// Sessions active in the last week that the hooks recorded without a pid
/// (Claude Code did not set `CLAUDE_PID`). Without a pid a crashed session
/// looks like it is still running, so restore never offers it. `None` when
/// there is no registry or it cannot be read; doctor creates nothing.
fn sessions_without_pid() -> Option<usize> {
    const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;
    let path = moss_core::store_dir::registry_path();
    if !path.exists() {
        return None;
    }
    let since = moss_core::slot::now_ms() - WEEK_MS;
    let slots = moss_core::registry::Registry::open(&path)
        .ok()?
        .slots()
        .ok()?;
    Some(
        slots
            .iter()
            .filter(|s| s.pid.is_none() && s.last_active_at_ms >= since)
            .count(),
    )
}

/// `tmux -V` as (major, minor); `3.5a` reads as (3, 5).
fn tmux_version() -> Option<(u32, u32)> {
    moss_core::tmux::version()
}

/// cc-moss's `.zshrc` blocks that open after `starship init`.
fn blocks_after_starship(zshrc: &str) -> Vec<String> {
    let Some(init) = managed_block::starship_init_line(zshrc) else {
        return Vec::new();
    };
    managed_block::tags(zshrc)
        .into_iter()
        .filter(|(line, tag)| *line > init && tag != install::TAG_PROMPT && install::is_ours(tag))
        .map(|(_, tag)| tag)
        .collect()
}

/// Names the aliases block defines that `.zshrc` also defines elsewhere.
fn aliases_outside_block(zshrc: &str) -> Vec<String> {
    let names = alias_names(install::ALIASES_ZSH);
    let outside = managed_block::remove(zshrc, install::TAG_ALIASES).unwrap_or_default();
    let theirs = alias_names(&outside);
    names.into_iter().filter(|n| theirs.contains(n)).collect()
}

/// Every alias name defined in `text`, wherever `alias` appears (also after
/// `then`, `&&` or `;`), sorted and without repeats.
fn alias_names(text: &str) -> Vec<String> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '{' | '('))
        .filter(|w| !w.is_empty())
        .collect();
    let names: std::collections::BTreeSet<String> = words
        .windows(2)
        .filter(|w| w[0] == "alias")
        .filter_map(|w| {
            let (name, _) = w[1].split_once('=')?;
            (!name.is_empty()).then(|| name.to_string())
        })
        .collect();
    names.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_names_missing_claude_for_moss() {
        use moss_core::agent::AgentKind;
        crate::i18n::set_for_test(crate::i18n::Lang::En);
        let facts = |backend, agent_found, tmux_found| super::super::moss::Facts {
            enabled: true,
            running: false,
            backend,
            agent_found,
            tmux_found,
            fence_gap: None,
            blocked: None,
        };
        let c = moss_check(&facts(AgentKind::Claude, false, true));
        assert_eq!(c.mark, Mark::Warn);
        assert!(
            c.detail.contains("claude") && !c.detail.contains("tmux"),
            "{}",
            c.detail
        );
        assert!(c
            .fix
            .as_deref()
            .is_some_and(|f| f.contains("cc-moss install")));
        let agy_missing = moss_check(&facts(AgentKind::Agy, false, true));
        assert_eq!(agy_missing.mark, Mark::Warn);
        assert!(
            agy_missing.detail.contains("agy") && !agy_missing.detail.contains("claude"),
            "{}",
            agy_missing.detail
        );
        let both = moss_check(&facts(AgentKind::Claude, false, false));
        assert!(both.detail.contains("claude, tmux"), "{}", both.detail);
        let fine = moss_check(&super::super::moss::Facts {
            enabled: true,
            running: true,
            backend: AgentKind::Claude,
            agent_found: true,
            tmux_found: true,
            fence_gap: None,
            blocked: None,
        });
        assert_eq!(fine.mark, Mark::Ok);
        let gap = moss_check(&super::super::moss::Facts {
            enabled: true,
            running: true,
            backend: AgentKind::Claude,
            agent_found: true,
            tmux_found: true,
            fence_gap: Some("/c".into()),
            blocked: None,
        });
        assert_eq!(gap.mark, Mark::Warn);
        assert!(gap.detail.contains("CLAUDE_CONFIG_DIR"), "{}", gap.detail);
        assert!(gap.fix.as_deref().is_some_and(|f| f.contains("config_dir")));
        let off = moss_check(&super::super::moss::Facts {
            enabled: false,
            running: false,
            backend: AgentKind::Claude,
            agent_found: false,
            tmux_found: false,
            fence_gap: None,
            blocked: None,
        });
        assert_eq!(off.mark, Mark::Note, "off is a choice, not a problem");
    }

    #[test]
    fn doctor_reports_moss_blocked() {
        use moss_core::agent::AgentKind;
        let facts = |backend: AgentKind, blocked: Option<&str>| super::super::moss::Facts {
            enabled: true,
            running: true,
            backend,
            agent_found: true,
            tmux_found: true,
            fence_gap: None,
            blocked: blocked.map(String::from),
        };
        crate::i18n::set_for_test(crate::i18n::Lang::En);
        let fine = moss_check(&facts(AgentKind::Claude, None));
        assert_eq!(fine.mark, Mark::Ok);
        assert!(fine.fix.is_none());
        let stuck = moss_check(&facts(AgentKind::Claude, Some("bypass_warning")));
        assert_eq!(stuck.mark, Mark::Warn);
        assert!(stuck.detail.contains("bypass warning"), "{}", stuck.detail);
        assert!(
            stuck
                .fix
                .as_deref()
                .is_some_and(|f| f.contains("cc-moss moss attach")),
            "{:?}",
            stuck.fix
        );
        let login = moss_check(&facts(AgentKind::Claude, Some("login")));
        assert!(login.detail.contains("Claude Code"), "{}", login.detail);
        assert!(login.detail.contains("sign in"), "{}", login.detail);
        let agy_login = moss_check(&facts(AgentKind::Agy, Some("login")));
        assert!(
            agy_login.detail.contains("Antigravity") && !agy_login.detail.contains("Claude"),
            "{}",
            agy_login.detail
        );
        let trust = moss_check(&facts(AgentKind::Claude, Some("trust_folder")));
        assert!(
            trust.detail.contains("trust Moss's folder"),
            "{}",
            trust.detail
        );
        let other = moss_check(&facts(AgentKind::Claude, Some("unknown_dialog")));
        assert!(other.detail.contains("question"), "{}", other.detail);
        crate::i18n::set_for_test(crate::i18n::Lang::Zh);
        let zh = moss_check(&facts(AgentKind::Claude, Some("bypass_warning")));
        assert!(zh.detail.contains("警告"), "{}", zh.detail);
        let zh_trust = moss_check(&facts(AgentKind::Claude, Some("trust_folder")));
        assert!(zh_trust.detail.contains("信任"), "{}", zh_trust.detail);
        assert!(zh
            .fix
            .as_deref()
            .is_some_and(|f| f.contains("cc-moss moss attach")));
        crate::i18n::set_for_test(crate::i18n::Lang::En);
    }

    #[test]
    fn finds_blocks_after_starship() {
        let rc = "# >>> cc-moss: ssh-tty-restore >>>\n# <<< cc-moss: ssh-tty-restore <<<\n\
                  eval \"$(starship init zsh)\"\n# >>> cc-moss >>>\n# <<< cc-moss <<<\n";
        assert_eq!(blocks_after_starship(rc), ["cc-moss"]);
        let other = "eval \"$(starship init zsh)\"\n# >>> conda >>>\n# <<< conda <<<\n";
        assert!(blocks_after_starship(other).is_empty(), "not ours");
        assert!(blocks_after_starship("# starship init is described here\n").is_empty());
    }

    #[test]
    fn finds_hand_written_twins() {
        let rc = "alias ll='ls -lh'\nalias x=1\n# >>> cc-moss: aliases >>>\nalias ll='ls -l'\n# <<< cc-moss: aliases <<<\n";
        assert_eq!(aliases_outside_block(rc), ["ll"]);
    }

    #[test]
    fn finds_aliases_after_then_and_and() {
        let names = alias_names(super::install::ALIASES_ZSH);
        for want in ["ll", "catp", "catn", "ff", "psp", "lg"] {
            assert!(names.contains(&want.to_string()), "{want}: {names:?}");
        }
        assert_eq!(
            names.iter().filter(|n| *n == "catp").count(),
            1,
            "no repeats"
        );
    }

    #[test]
    fn multiplexer_check_covers_default_tmux_and_rex_states() {
        crate::i18n::set_for_test(crate::i18n::Lang::En);
        let tmux_default = multiplexer_check(&MultiplexerProbe {
            backend: moss_core::host::BackendKind::Tmux,
            rex_installed: None,
            rex_version: None,
            tmux_info: TmuxInfoProbe::default(),
        });
        assert_eq!(tmux_default.mark, Mark::Note);
        assert_eq!(tmux_default.detail, "tmux (default)");
        assert!(tmux_default.fix.is_none());

        let rex_ok = multiplexer_check(&MultiplexerProbe {
            backend: moss_core::host::BackendKind::Rex,
            rex_installed: Some(true),
            rex_version: Some("1.0.1".into()),
            tmux_info: TmuxInfoProbe::default(),
        });
        assert_eq!(rex_ok.mark, Mark::Ok);
        assert!(rex_ok.detail.contains("1.0.1"), "{}", rex_ok.detail);

        let rex_missing = multiplexer_check(&MultiplexerProbe {
            backend: moss_core::host::BackendKind::Rex,
            rex_installed: Some(false),
            rex_version: None,
            tmux_info: TmuxInfoProbe::default(),
        });
        assert_eq!(rex_missing.mark, Mark::Warn);
        assert!(rex_missing.fix.is_some());
    }

    #[test]
    fn tmux_info_check_detects_timeout_and_16kib_agy_risk() {
        crate::i18n::set_for_test(crate::i18n::Lang::En);
        let sample = b"Terminal 0: xterm-ghostty for /dev/ttys001\n   0: acsc\nTerminal 1: xterm-ghostty for /dev/ttys002\nTerminal foo: ignored\n";
        assert_eq!(count_tmux_info_terminals(sample), 2);

        // Under 16 KiB -> silent (None).
        let small = TmuxInfoProbe {
            bytes: Some(7_570),
            attached_clients: 1,
            timed_out: false,
        };
        assert!(evaluate_tmux_info_check(&small, true, Some("1.5.31")).is_none());

        // Timeout -> Warn even without bytes.
        let hung = TmuxInfoProbe {
            bytes: None,
            attached_clients: 0,
            timed_out: true,
        };
        let hung_chk = evaluate_tmux_info_check(&hung, false, None).expect("timeout warns");
        assert_eq!(hung_chk.mark, Mark::Warn);
        assert!(hung_chk.fix.is_some());

        // >= 16 KiB with vulnerable agy < 1.5.32 -> Warn with upgrade/detach fix.
        let large = TmuxInfoProbe {
            bytes: Some(22_710),
            attached_clients: 3,
            timed_out: false,
        };
        let warn_chk = evaluate_tmux_info_check(&large, true, Some("1.5.31")).expect("warn");
        assert_eq!(warn_chk.mark, Mark::Warn);
        assert!(warn_chk.detail.contains("1.5.31"), "{}", warn_chk.detail);
        assert!(
            warn_chk.detail.contains("3 attached"),
            "{}",
            warn_chk.detail
        );
        assert!(warn_chk.fix.is_some());

        // >= 16 KiB with safe agy >= 1.5.32 -> Note (no spurious warning).
        let note_chk = evaluate_tmux_info_check(&large, true, Some("1.5.32")).expect("note");
        assert_eq!(note_chk.mark, Mark::Note);
        assert!(note_chk.fix.is_none());
    }

    #[test]
    fn provider_check_skips_tcc_protected_dirs_when_denied() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let docs_proj = home.join("Documents/work");
        let desktop_proj = home.join("Desktop/demo");
        let code_proj = home.join("code/service");
        for p in [&docs_proj, &desktop_proj, &code_proj] {
            let claude_dir = p.join(".claude");
            std::fs::create_dir_all(&claude_dir).unwrap();
            std::fs::write(
                claude_dir.join("settings.json"),
                r#"{"env":{"ANTHROPIC_BASE_URL":"https://relay.example"}}"#,
            )
            .unwrap();
        }
        let docs_s = docs_proj.to_string_lossy().into_owned();
        let desktop_s = desktop_proj.to_string_lossy().into_owned();
        let code_s = code_proj.to_string_lossy().into_owned();
        let cwds = [docs_s.as_str(), desktop_s.as_str(), code_s.as_str()];

        // When TCC is granted (`Some(true)`), all 3 project overrides are inspected.
        let granted = folders_with_own_provider(cwds, Some(&home), Some(true));
        assert_eq!(granted.len(), 3);

        // When TCC is denied (`Some(false)`), ~/Documents and ~/Desktop are fast-path skipped
        // without opening `.claude/settings*.json`, while ~/code/service is still checked.
        let denied = folders_with_own_provider(cwds, Some(&home), Some(false));
        assert_eq!(denied.len(), 1);
        assert!(denied.contains(code_s.as_str()));
        assert!(!denied.contains(docs_s.as_str()));
        assert!(!denied.contains(desktop_s.as_str()));
    }
}
