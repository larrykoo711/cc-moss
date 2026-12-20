//! `cc-moss host check|tune`, daemon keep-awake (`caffeinate`), and post-reboot
//! session auto-recovery for always-on Host Macs.
//!
//! Safety rule: `cc-moss` NEVER runs `sudo` or modifies macOS `pmset` power
//! settings automatically. `host tune` only prints the recommended command and
//! explains each flag.

use std::collections::{HashMap, HashSet};
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use moss_core::command::{run_with_timeout, run_with_timeout_and_stop, RunError};
use moss_core::config::{Config, MossMode};
use moss_core::daemon::{self as core_daemon, Paths as DaemonPaths};
use moss_core::debug::{DebugEvent, DebugLevel};
use moss_core::host::BackendKind;
use moss_core::moss::tcc;
use moss_core::platform::{find_on_path, Platform};
use moss_core::proactive::{
    enqueue_notice, new_notice_id, ProactiveNotice, ProactiveNoticeKind, PROACTIVE_NOTICE_SCHEMA,
};
use moss_core::proc;
use moss_core::registry::Registry;
use moss_core::restore::{plan_with_policy, Verdict};
use moss_core::slot::{now_ms, rfc3339, Slot, Status};
use moss_core::team::TeamMember;
use moss_core::tmux::{CaptureOptions, Socket as TmuxSocket, Tmux};
use serde::{Deserialize, Serialize};

use super::{app, daemon, install};

pub const HOST_SCHEMA: u32 = 1;
pub const TUNE_COMMAND: &str =
    "sudo pmset -a sleep 0 disksleep 0 autorestart 1 womp 1 tcpkeepalive 1";

pub const KEEP_AWAKE_PID_FILE: &str = "keep-awake.pid";
pub const LAST_BOOT_RECOVERY_FILE: &str = "last-boot-recovery.json";
pub const PENDING_BOOT_NOTICE_FILE: &str = "pending-boot-notice.txt";
pub const LAST_HEARTBEAT_FILE: &str = "last-heartbeat-ms";

const KEEP_AWAKE_INTERVAL: Duration = Duration::from_secs(5);
const BOOT_RECOVERY_DELAY: Duration = Duration::from_secs(8);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const RESTORE_TIMEOUT: Duration = Duration::from_secs(90);
const TMUX_LOSS_CHECK_INTERVAL: Duration = Duration::from_secs(5);
const TMUX_LOSS_STARTUP_GRACE: Duration = Duration::from_secs(15);
const TMUX_LOSS_COOLDOWN: Duration = Duration::from_secs(60);
const TMUX_SERVER_PID_TIMEOUT: Duration = Duration::from_secs(2);
const TMUX_HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(60);
const TMUX_HEALTH_PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const TMUX_HEALTH_ALERT_COOLDOWN: Duration = Duration::from_secs(30 * 60);
const TMUX_HEALTH_TIMEOUT_THRESHOLD: u32 = 2;
/// Maximum idle age before automatic boot recovery skips a stale session (7 days).
const BOOT_RESTORE_MAX_IDLE_MS: i64 = 7 * 86_400_000;
/// Threshold separating real Unix millisecond timestamps (post-2001) from tiny
/// synthetic timestamps used in legacy unit tests.
const MIN_REAL_UNIX_MS: i64 = 1_000_000_000_000;

static HOST_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Ok,
    Warn,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostCheck {
    pub id: &'static str,
    pub status: CheckStatus,
    pub summary: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootRecoveryRecord {
    pub at: String,
    pub boot_ms: i64,
    pub attempted: u32,
    pub restored: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostReport {
    pub schema: u32,
    pub mode: String,
    pub prevent_sleep: bool,
    pub caffeinate_active: bool,
    pub auto_restore_on_boot: bool,
    pub auto_restore_limit: u32,
    pub tune_command: &'static str,
    pub last_boot_recovery: Option<BootRecoveryRecord>,
    pub checks: Vec<HostCheck>,
}

// ---------------------------------------------------------------- CLI commands

/// `cc-moss host check [--json]`: read-only always-on Host Mac readiness audit.
pub fn check(as_json: bool) -> Result<()> {
    let report = collect_report();
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    let color = io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    println!(
        "{}",
        tr!(
            format!("cc-moss host check (mode: {})", report.mode),
            format!("cc-moss 主人模式检查（当前模式：{}）", report.mode)
        )
    );
    for c in &report.checks {
        let (sign, code) = match c.status {
            CheckStatus::Ok => ("✓", "32"),
            CheckStatus::Warn => ("!", "33"),
            CheckStatus::Unknown => ("?", "2"),
        };
        let sign = if color {
            format!("\x1b[{code}m{sign}\x1b[0m")
        } else {
            sign.to_string()
        };
        println!("  {sign} {} {}", super::pad(c.id, 20), c.summary);
        if !c.detail.is_empty() {
            println!("      {}", c.detail);
        }
    }
    if let Some(rec) = &report.last_boot_recovery {
        println!();
        println!(
            "{}",
            tr!(
                format!(
                    "Last boot recovery ({}): attempted {}, restored {}, failed {}.",
                    rec.at, rec.attempted, rec.restored, rec.failed
                ),
                format!(
                    "上次开机自动恢复（{}）：尝试 {}，成功 {}，失败 {}。",
                    rec.at, rec.attempted, rec.restored, rec.failed
                )
            )
        );
    }
    let warn_count = report
        .checks
        .iter()
        .filter(|c| c.status == CheckStatus::Warn)
        .count();
    println!();
    if warn_count == 0 {
        println!(
            "{}",
            tr!(
                "Host Mac readiness looks good.",
                "主人模式主机就绪状态良好。"
            )
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "{warn_count} item(s) need attention. Run `cc-moss host tune --print` for recommended power settings."
                ),
                format!(
                    "有 {warn_count} 项需要注意。运行 `cc-moss host tune --print` 查看建议电源配置命令。"
                )
            )
        );
    }
    Ok(())
}

/// `cc-moss host tune [--print]`: print the recommended `pmset` command and explain each flag.
/// Never executes `sudo` or modifies system settings.
pub fn tune(print: bool) -> Result<()> {
    let _ = print;
    println!(
        "{}",
        tr!(
            "Recommended macOS power settings for a 24/7 always-on Host Mac (cc-moss never runs sudo automatically; review and run manually):",
            "24/7 常驻主人模式 Mac 的推荐电源配置（cc-moss 绝不自动执行 sudo；请确认后手动运行）："
        )
    );
    println!();
    println!("  {TUNE_COMMAND}");
    println!();
    println!("{}", tr!("What each flag does:", "各参数说明："));
    for (flag, en, zh) in [
        (
            "sleep 0",
            "Prevent system sleep while idle",
            "禁止系统空闲休眠",
        ),
        (
            "disksleep 0",
            "Prevent disks from spinning down / sleeping",
            "禁止磁盘休眠",
        ),
        (
            "autorestart 1",
            "Automatically boot back up after a power failure",
            "断电恢复后自动开机",
        ),
        (
            "womp 1",
            "Wake on network access (Wake for Wi-Fi / Ethernet)",
            "允许网络访问唤醒（Wake on LAN）",
        ),
        (
            "tcpkeepalive 1",
            "Keep TCP connections alive (for Slack Socket Mode & SSH)",
            "保持 TCP 连接活跃（便于 Slack Socket Mode 与 SSH）",
        ),
    ] {
        println!("  - {:<16} {}", flag, tr!(en, zh));
    }
    println!();
    println!(
        "{}",
        tr!(
            "No-sudo alternative while the daemon runs: `cc-moss config set host.prevent_sleep true` (uses macOS `caffeinate -i -s -w <daemon_pid>`).",
            "免 sudo 替代方案（守护进程运行期间有效）：`cc-moss config set host.prevent_sleep true`（使用 macOS `caffeinate -i -s -w <daemon_pid>`）。"
        )
    );
    Ok(())
}

// ---------------------------------------------------------------- checks

fn effective_state_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CC_MOSS_STATE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    daemon::state()
}

fn effective_config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CC_MOSS_CONFIG").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    daemon::pinned_config().unwrap_or_else(moss_core::config::config_path)
}

pub fn collect_report() -> HostReport {
    let state = effective_state_dir();
    let daemon_dir = DaemonPaths::new(&state).dir;
    let cfg = Config::load_from(&effective_config_path()).unwrap_or_default();
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    let is_macos = install::platform() == Platform::MacOs;
    let caffeinate_pid = active_keep_awake_pid(&daemon_dir);
    let caffeinate_active = caffeinate_pid.is_some();
    let last_boot_recovery = read_boot_recovery(&daemon_dir);

    // Run the two TCC directory probes concurrently so worst-case blocking on a
    // fresh Mac without TCC grants is capped at one 1.5s probe window instead of 3s.
    let (full_disk_access, documents_access) = std::thread::scope(|s| {
        let fda = s.spawn(|| check_full_disk_access(is_macos, home.as_deref()));
        let docs = check_documents_access(home.as_deref());
        let fda = fda
            .join()
            .unwrap_or_else(|_| check_full_disk_access(is_macos, home.as_deref()));
        (fda, docs)
    });

    let checks = vec![
        check_power(is_macos),
        check_keep_awake(is_macos, cfg.host.prevent_sleep, caffeinate_pid),
        check_daemon_launchd(),
        check_filevault_autologin(is_macos),
        full_disk_access,
        documents_access,
        check_agents(),
    ];

    HostReport {
        schema: HOST_SCHEMA,
        mode: cfg.moss.mode.as_str().to_string(),
        prevent_sleep: cfg.host.prevent_sleep,
        caffeinate_active,
        auto_restore_on_boot: cfg.host.auto_restore_on_boot,
        auto_restore_limit: cfg.host.auto_restore_limit,
        tune_command: TUNE_COMMAND,
        last_boot_recovery,
        checks,
    }
}

/// Parsed fields of interest from `pmset -g custom`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PmsetCustom {
    pub sleep: Option<u32>,
    pub disksleep: Option<u32>,
    pub autorestart: Option<u32>,
    pub womp: Option<u32>,
    pub tcpkeepalive: Option<u32>,
}

impl PmsetCustom {
    fn has_any(&self) -> bool {
        self.sleep.is_some()
            || self.disksleep.is_some()
            || self.autorestart.is_some()
            || self.womp.is_some()
            || self.tcpkeepalive.is_some()
    }

    /// Flags whose values do not match the always-on Host target.
    pub fn mismatched(&self) -> Vec<String> {
        let mut issues = Vec::new();
        for (name, actual, want) in [
            ("sleep", self.sleep, 0),
            ("disksleep", self.disksleep, 0),
            ("autorestart", self.autorestart, 1),
            ("womp", self.womp, 1),
            ("tcpkeepalive", self.tcpkeepalive, 1),
        ] {
            match actual {
                Some(v) if v == want => {}
                Some(v) => issues.push(format!("{name}={v} (want {want})")),
                None => issues.push(format!("{name}=unset (want {want})")),
            }
        }
        issues
    }
}

/// Pure parser for `pmset -g custom` output.
///
/// Prefers the `AC Power:` section when present (MacBooks list both `Battery Power:`
/// and `AC Power:`; desktop Macs list `AC Power:`). Falls back to flat lines when no
/// section headers are present.
pub fn parse_pmset_custom(output: &str) -> PmsetCustom {
    let has_sections = output.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty() && !line.starts_with(char::is_whitespace) && trimmed.ends_with(':')
    });
    let has_ac = output.lines().any(|line| {
        !line.starts_with(char::is_whitespace) && line.trim().eq_ignore_ascii_case("AC Power:")
    });

    let mut in_target = !has_sections || !has_ac;
    let mut parsed = PmsetCustom::default();

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) && trimmed.ends_with(':') {
            in_target = if has_ac {
                trimmed.eq_ignore_ascii_case("AC Power:")
            } else {
                true
            };
            continue;
        }
        if !in_target {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let Some(val) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        match key {
            "sleep" => parsed.sleep = Some(val),
            "disksleep" => parsed.disksleep = Some(val),
            "autorestart" => parsed.autorestart = Some(val),
            "womp" => parsed.womp = Some(val),
            "tcpkeepalive" => parsed.tcpkeepalive = Some(val),
            _ => {}
        }
    }

    parsed
}

fn check_power(is_macos: bool) -> HostCheck {
    if !is_macos {
        return HostCheck {
            id: "power",
            status: CheckStatus::Unknown,
            summary: tr!(
                "pmset power settings check is macOS-only",
                "pmset 电源设置检查仅适用于 macOS"
            )
            .to_string(),
            detail: String::new(),
        };
    }
    let out = run_with_timeout(
        Command::new("/usr/bin/pmset").args(["-g", "custom"]),
        PROBE_TIMEOUT,
    );
    let Ok(out) = out else {
        return HostCheck {
            id: "power",
            status: CheckStatus::Unknown,
            summary: tr!(
                "could not read `pmset -g custom`",
                "无法读取 `pmset -g custom`"
            )
            .to_string(),
            detail: String::new(),
        };
    };
    if !out.status.success() {
        return HostCheck {
            id: "power",
            status: CheckStatus::Unknown,
            summary: tr!(
                "`pmset -g custom` exited with an error",
                "`pmset -g custom` 执行失败"
            )
            .to_string(),
            detail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        };
    }
    let parsed = parse_pmset_custom(&String::from_utf8_lossy(&out.stdout));
    if !parsed.has_any() {
        return HostCheck {
            id: "power",
            status: CheckStatus::Unknown,
            summary: tr!(
                "no AC Power settings found in `pmset -g custom`",
                "`pmset -g custom` 中未发现 AC Power 设置"
            )
            .to_string(),
            detail: String::new(),
        };
    }
    let issues = parsed.mismatched();
    if issues.is_empty() {
        HostCheck {
            id: "power",
            status: CheckStatus::Ok,
            summary: tr!(
                "AC Power tuned for always-on operation",
                "交流电源设置已适配 24/7 常驻运行"
            )
            .to_string(),
            detail: "sleep=0, disksleep=0, autorestart=1, womp=1, tcpkeepalive=1".to_string(),
        }
    } else {
        HostCheck {
            id: "power",
            status: CheckStatus::Warn,
            summary: tr!(
                format!(
                    "{} pmset flag(s) differ from always-on target",
                    issues.len()
                ),
                format!("有 {} 项 pmset 电源设置未达到常驻推荐值", issues.len())
            ),
            detail: tr!(
                format!(
                    "{}; run `cc-moss host tune --print` for the recommended command",
                    issues.join(", ")
                ),
                format!(
                    "{}；运行 `cc-moss host tune --print` 查看推荐命令",
                    issues.join("，")
                )
            ),
        }
    }
}

fn check_keep_awake(is_macos: bool, prevent_sleep: bool, caffeinate_pid: Option<u32>) -> HostCheck {
    if !is_macos {
        return HostCheck {
            id: "keep_awake",
            status: CheckStatus::Unknown,
            summary: tr!(
                "caffeinate keep-awake is macOS-only",
                "caffeinate 防休眠仅适用于 macOS"
            )
            .to_string(),
            detail: format!("host.prevent_sleep = {prevent_sleep}"),
        };
    }
    match (prevent_sleep, caffeinate_pid) {
        (true, Some(pid)) => HostCheck {
            id: "keep_awake",
            status: CheckStatus::Ok,
            summary: tr!("keep-awake active (caffeinate running)", "防休眠生效中（caffeinate 运行中）")
                .to_string(),
            detail: format!("host.prevent_sleep = true, caffeinate pid {pid}"),
        },
        (true, None) => HostCheck {
            id: "keep_awake",
            status: CheckStatus::Warn,
            summary: tr!(
                "host.prevent_sleep is enabled, but caffeinate is not active",
                "host.prevent_sleep 已开启，但 caffeinate 未在运行"
            )
            .to_string(),
            detail: tr!(
                "ensure `cc-moss daemon` is running (`cc-moss daemon start`)",
                "请确认 `cc-moss daemon` 正在运行（`cc-moss daemon start`）"
            )
            .to_string(),
        },
        (false, _) => HostCheck {
            id: "keep_awake",
            status: CheckStatus::Warn,
            summary: tr!("host.prevent_sleep is off", "host.prevent_sleep 未开启").to_string(),
            detail: tr!(
                "enable with `cc-moss config set host.prevent_sleep true` to keep this Mac awake while the daemon runs (no sudo)",
                "运行 `cc-moss config set host.prevent_sleep true` 可在守护进程运行期间免 sudo 阻止休眠"
            )
            .to_string(),
        },
    }
}

fn check_daemon_launchd() -> HostCheck {
    let report = daemon::report();
    if !daemon::applies() {
        return if report.running {
            HostCheck {
                id: "daemon_launchd",
                status: CheckStatus::Ok,
                summary: tr!("daemon is running", "守护进程运行中").to_string(),
                detail: format!(
                    "pid {}, version {}",
                    report.pid.unwrap_or_default(),
                    report.version.as_deref().unwrap_or("?")
                ),
            }
        } else {
            HostCheck {
                id: "daemon_launchd",
                status: CheckStatus::Warn,
                summary: tr!("daemon is not running", "守护进程未运行").to_string(),
                detail: tr!(
                    "launchd is macOS-only; run `cc-moss daemon run` under your supervisor",
                    "launchd 仅适用于 macOS；请在进程管理器下运行 `cc-moss daemon run`"
                )
                .to_string(),
            }
        };
    }

    let plist_ok = daemon::plist_present();
    match (plist_ok, report.running) {
        (true, true) => {
            let up = daemon::uptime(&report).unwrap_or_else(|| "?".into());
            HostCheck {
                id: "daemon_launchd",
                status: CheckStatus::Ok,
                summary: tr!(
                    "LaunchAgent installed and daemon running",
                    "LaunchAgent 已安装且守护进程运行中"
                )
                .to_string(),
                detail: format!(
                    "pid {}, up {}, version {}",
                    report.pid.unwrap_or_default(),
                    up,
                    report.version.as_deref().unwrap_or("?")
                ),
            }
        }
        (true, false) => HostCheck {
            id: "daemon_launchd",
            status: CheckStatus::Warn,
            summary: tr!(
                "LaunchAgent installed, but daemon is not running",
                "LaunchAgent 已安装，但守护进程未运行"
            )
            .to_string(),
            detail: tr!(
                "start with `cc-moss daemon start`",
                "运行 `cc-moss daemon start` 启动"
            )
            .to_string(),
        },
        (false, true) => HostCheck {
            id: "daemon_launchd",
            status: CheckStatus::Warn,
            summary: tr!(
                "daemon is running, but LaunchAgent plist is missing",
                "守护进程运行中，但缺少 LaunchAgent plist"
            )
            .to_string(),
            detail: tr!(
                "run `cc-moss install` so launchd restarts the daemon after login",
                "运行 `cc-moss install` 以确保登录后 launchd 自动拉起守护进程"
            )
            .to_string(),
        },
        (false, false) => HostCheck {
            id: "daemon_launchd",
            status: CheckStatus::Warn,
            summary: tr!(
                "LaunchAgent not installed and daemon not running",
                "LaunchAgent 未安装且守护进程未运行"
            )
            .to_string(),
            detail: tr!(
                "run `cc-moss install` to set up and start the daemon",
                "运行 `cc-moss install` 完成安装并启动守护进程"
            )
            .to_string(),
        },
    }
}

/// Pure parser for `fdesetup status` output.
pub fn parse_filevault_status(output: &str) -> Option<bool> {
    let lower = output.to_ascii_lowercase();
    if lower.contains("filevault is on") {
        Some(true)
    } else if lower.contains("filevault is off") {
        Some(false)
    } else {
        None
    }
}

/// Pure parser for `defaults read /Library/Preferences/com.apple.loginwindow autoLoginUser`.
pub fn parse_autologin_user(success: bool, stdout: &str) -> Option<String> {
    if !success {
        return None;
    }
    let user = stdout.trim();
    (!user.is_empty()).then(|| user.to_string())
}

fn check_filevault_autologin(is_macos: bool) -> HostCheck {
    if !is_macos {
        return HostCheck {
            id: "filevault_autologin",
            status: CheckStatus::Unknown,
            summary: tr!(
                "FileVault / auto-login check is macOS-only",
                "FileVault 与自动登录检查仅适用于 macOS"
            )
            .to_string(),
            detail: String::new(),
        };
    }

    let fv = run_with_timeout(
        Command::new("/usr/bin/fdesetup").arg("status"),
        PROBE_TIMEOUT,
    )
    .ok()
    .and_then(|o| {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        parse_filevault_status(&combined)
    });

    let autologin = run_with_timeout(
        Command::new("/usr/bin/defaults").args([
            "read",
            "/Library/Preferences/com.apple.loginwindow",
            "autoLoginUser",
        ]),
        PROBE_TIMEOUT,
    )
    .ok()
    .and_then(|o| parse_autologin_user(o.status.success(), &String::from_utf8_lossy(&o.stdout)));

    match (fv, autologin) {
        (Some(false), Some(user)) => HostCheck {
            id: "filevault_autologin",
            status: CheckStatus::Ok,
            summary: tr!(
                format!("FileVault is Off and auto-login is set ({user})"),
                format!("FileVault 已关闭且已配置自动登录（{user}）")
            ),
            detail: tr!(
                "LaunchAgent, Moss, and Slack can start automatically after reboot (verify Login Keychain unlocks cleanly).",
                "重启后 LaunchAgent、Moss 与 Slack 可自动启动（请同时确认登录钥匙串可正常解锁）。"
            )
            .to_string(),
        },
        (Some(true), autologin) => HostCheck {
            id: "filevault_autologin",
            status: CheckStatus::Warn,
            summary: tr!(
                "FileVault is On (unattended reboot requires unlock)",
                "FileVault 已开启（重启后需要手动解锁）"
            )
            .to_string(),
            detail: tr!(
                format!(
                    "FileVault=On, autoLoginUser={}. After a reboot, GUI login / FileVault unlock is required before LaunchAgent, Login Keychain, Moss, and Slack start.",
                    autologin.as_deref().unwrap_or("unset")
                ),
                format!(
                    "FileVault=On，autoLoginUser={}。重启后必须先解锁 FileVault 并完成图形界面登录，LaunchAgent、登录钥匙串、Moss 与 Slack 才会启动。",
                    autologin.as_deref().unwrap_or("未设置")
                )
            ),
        },
        (Some(false), None) => HostCheck {
            id: "filevault_autologin",
            status: CheckStatus::Warn,
            summary: tr!(
                "FileVault is Off, but automatic login is unset",
                "FileVault 已关闭，但未启用自动登录"
            )
            .to_string(),
            detail: tr!(
                "autoLoginUser is unset. After a reboot, GUI login is needed before LaunchAgent, Login Keychain, Moss, and Slack start.",
                "未配置 autoLoginUser。重启后仍需图形界面登录，LaunchAgent、登录钥匙串、Moss 与 Slack 才会启动。"
            )
            .to_string(),
        },
        (None, Some(user)) => HostCheck {
            id: "filevault_autologin",
            status: CheckStatus::Unknown,
            summary: tr!(
                format!("could not read FileVault status (autoLoginUser={user})"),
                format!("无法读取 FileVault 状态（autoLoginUser={user}）")
            ),
            detail: tr!(
                "If FileVault is On, GUI unlock is required after reboot before LaunchAgent, Login Keychain, Moss, and Slack start.",
                "若 FileVault 开启，重启后必须手动解锁，LaunchAgent、登录钥匙串、Moss 与 Slack 才会启动。"
            )
            .to_string(),
        },
        (None, None) => HostCheck {
            id: "filevault_autologin",
            status: CheckStatus::Unknown,
            summary: tr!(
                "could not read FileVault or auto-login status",
                "无法读取 FileVault 或自动登录状态"
            )
            .to_string(),
            detail: String::new(),
        },
    }
}

/// Safe read-only Full Disk Access probe using `~/Library/Safari` (never touches `TCC.db`).
/// Bounded to [`tcc::TCC_PROBE_TIMEOUT`] (1.5s) so macOS 27 TCC blocking never stalls
/// `host check`; treats `PermissionDenied`, `Interrupted` (`EINTR`), and timeout as denied.
pub fn probe_full_disk_access(home: &Path) -> CheckStatus {
    match tcc::probe_dir_with_timeout(home.join("Library/Safari"), tcc::TCC_PROBE_TIMEOUT) {
        Some(true) => CheckStatus::Ok,
        Some(false) => CheckStatus::Warn,
        None => CheckStatus::Unknown,
    }
}

fn check_full_disk_access(is_macos: bool, home: Option<&Path>) -> HostCheck {
    if !is_macos {
        return HostCheck {
            id: "full_disk_access",
            status: CheckStatus::Unknown,
            summary: tr!(
                "Full Disk Access check is macOS-only",
                "完全磁盘访问权限检查仅适用于 macOS"
            )
            .to_string(),
            detail: String::new(),
        };
    }
    let Some(home) = home else {
        return HostCheck {
            id: "full_disk_access",
            status: CheckStatus::Unknown,
            summary: tr!("HOME is not set", "未设置 HOME").to_string(),
            detail: String::new(),
        };
    };
    match probe_full_disk_access(home) {
        CheckStatus::Ok => HostCheck {
            id: "full_disk_access",
            status: CheckStatus::Ok,
            summary: tr!(
                "Full Disk Access appears granted",
                "已具备完全磁盘访问权限"
            )
            .to_string(),
            detail: "~/Library/Safari is readable".to_string(),
        },
        CheckStatus::Warn => HostCheck {
            id: "full_disk_access",
            status: CheckStatus::Warn,
            summary: tr!(
                "Full Disk Access denied for this process",
                "当前进程缺少完全磁盘访问权限"
            )
            .to_string(),
            detail: tr!(
                "grant Full Disk Access to cc-moss in System Settings › Privacy & Security › Full Disk Access so the daemon can manage ~/Documents sessions after reboot",
                "请在「系统设置 › 隐私与安全性 › 完全磁盘访问权限」为 cc-moss 授权，确保重启后守护进程可恢复 ~/Documents 下的会话"
            )
            .to_string(),
        },
        CheckStatus::Unknown => HostCheck {
            id: "full_disk_access",
            status: CheckStatus::Unknown,
            summary: tr!(
                "could not determine Full Disk Access (~/Library/Safari absent)",
                "无法判断完全磁盘访问权限（~/Library/Safari 不存在）"
            )
            .to_string(),
            detail: String::new(),
        },
    }
}

fn check_documents_access(home: Option<&Path>) -> HostCheck {
    let access = home
        .map(tcc::probe_documents_access)
        .unwrap_or_else(tcc::probe_current_home);
    match access {
        Some(true) => HostCheck {
            id: "documents_access",
            status: CheckStatus::Ok,
            summary: tr!("~/Documents access granted", "~/Documents 访问已授权").to_string(),
            detail: String::new(),
        },
        Some(false) => HostCheck {
            id: "documents_access",
            status: CheckStatus::Warn,
            summary: tr!(
                "~/Documents access denied by macOS TCC",
                "~/Documents 访问被 macOS TCC 拒绝"
            )
            .to_string(),
            detail: tr!(
                "grant Full Disk Access to cc-moss or start tmux from a terminal with Documents access",
                "请为 cc-moss 授予完全磁盘访问权限，或从已授权的终端先启动 tmux"
            )
            .to_string(),
        },
        None => HostCheck {
            id: "documents_access",
            status: CheckStatus::Unknown,
            summary: tr!(
                "~/Documents not present or probe unavailable",
                "~/Documents 不存在或无法探测"
            )
            .to_string(),
            detail: String::new(),
        },
    }
}

fn check_agents() -> HostCheck {
    let claude = find_on_path(&["claude"]);
    let agy = find_on_path(&["agy", "antigravity"]);
    let tmux = find_on_path(&["tmux"]);

    let fmt_bin = |name: &str, path: &Option<PathBuf>| match path {
        Some(p) => format!("{name}={}", p.display()),
        None => format!("{name}=missing"),
    };
    let detail = format!(
        "{}, {}, {}",
        fmt_bin("claude", &claude),
        fmt_bin("agy", &agy),
        fmt_bin("tmux", &tmux)
    );

    if tmux.is_some() && (claude.is_some() || agy.is_some()) {
        let found: Vec<&str> = [
            claude.as_ref().map(|_| "claude"),
            agy.as_ref().map(|_| "agy"),
            tmux.as_ref().map(|_| "tmux"),
        ]
        .into_iter()
        .flatten()
        .collect();
        HostCheck {
            id: "agents",
            status: CheckStatus::Ok,
            summary: tr!(
                format!("found on PATH: {}", found.join(", ")),
                format!("PATH 中已找到：{}", found.join("、"))
            ),
            detail,
        }
    } else {
        let mut missing = Vec::new();
        if tmux.is_none() {
            missing.push("tmux");
        }
        if claude.is_none() && agy.is_none() {
            missing.push("claude/agy");
        }
        HostCheck {
            id: "agents",
            status: CheckStatus::Warn,
            summary: tr!(
                format!("missing on PATH: {}", missing.join(", ")),
                format!("PATH 中缺少：{}", missing.join("、"))
            ),
            detail,
        }
    }
}

// ---------------------------------------------------------------- keep-awake (daemon)

/// Read `<daemon_dir>/keep-awake.pid` and verify that the recorded process is alive.
pub fn active_keep_awake_pid(daemon_dir: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(daemon_dir.join(KEEP_AWAKE_PID_FILE)).ok()?;
    let pid = text.split_whitespace().next()?.parse::<u32>().ok()?;
    proc::may_be_running(pid).then_some(pid)
}

fn keep_awake_interval() -> Duration {
    app::test_override("CC_MOSS_KEEP_AWAKE_CHECK_MS")
        .and_then(|v| v.to_str()?.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(KEEP_AWAKE_INTERVAL)
}

fn caffeinate_binary() -> Option<PathBuf> {
    if let Some(custom) =
        app::test_override("CC_MOSS_CAFFEINATE_BIN").filter(|p| !p.as_os_str().is_empty())
    {
        return Some(custom);
    }
    if cfg!(target_os = "macos") {
        Some(PathBuf::from("/usr/bin/caffeinate"))
    } else {
        None
    }
}

/// Manages a child `caffeinate -i -s -w <daemon_pid>` process while `[host] prevent_sleep = true`.
pub struct KeepAwake {
    daemon_dir: PathBuf,
    cfg_path: PathBuf,
    daemon_pid: u32,
    interval: Duration,
    last_check: Option<Instant>,
    child: Option<Child>,
}

impl KeepAwake {
    pub fn new(state: &Path, cfg_path: PathBuf, daemon_pid: u32) -> Self {
        KeepAwake {
            daemon_dir: DaemonPaths::new(state).dir,
            cfg_path,
            daemon_pid,
            interval: keep_awake_interval(),
            last_check: None,
            child: None,
        }
    }

    pub fn tick(&mut self, now: Instant, log: &impl Fn(&str)) {
        if self
            .last_check
            .is_some_and(|prev| now.saturating_duration_since(prev) < self.interval)
        {
            return;
        }
        self.last_check = Some(now);

        // Reap child if it exited on its own.
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                self.child = None;
                let _ = std::fs::remove_file(self.pid_path());
            }
        }

        let prevent_sleep = Config::load_from(&self.cfg_path)
            .map(|c| c.host.prevent_sleep)
            .unwrap_or(false);

        if prevent_sleep {
            if self.child.is_none() {
                if let Some(bin) = caffeinate_binary() {
                    match Command::new(&bin)
                        .args(["-i", "-s", "-w", &self.daemon_pid.to_string()])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        Ok(child) => {
                            let cpid = child.id();
                            let _ = write_private_atomically(
                                &self.pid_path(),
                                format!("{cpid}\n").as_bytes(),
                            );
                            log(&format!("host: keep-awake started (caffeinate pid {cpid})"));
                            self.child = Some(child);
                        }
                        Err(e) => {
                            log(&format!(
                                "host: failed to start keep-awake ({}): {e}",
                                bin.display()
                            ));
                        }
                    }
                }
            }
        } else if self.child.is_some() {
            self.stop(log);
        }
    }

    pub fn stop(&mut self, log: &impl Fn(&str)) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(self.pid_path());
            log("host: keep-awake stopped");
        }
    }

    fn pid_path(&self) -> PathBuf {
        self.daemon_dir.join(KEEP_AWAKE_PID_FILE)
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(self.pid_path());
        }
    }
}

// ---------------------------------------------------------------- boot auto-recovery (daemon)

/// Read the last recorded boot recovery result, if any.
pub fn read_boot_recovery(daemon_dir: &Path) -> Option<BootRecoveryRecord> {
    let text = std::fs::read_to_string(daemon_dir.join(LAST_BOOT_RECOVERY_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Persist the daemon's most recent heartbeat timestamp in a file that survives
/// clean shutdowns, so graceful macOS reboots (which remove `status.json`) are
/// still detected reliably on the next boot.
pub fn write_last_heartbeat_ms(daemon_dir: &Path, heartbeat_ms: i64) {
    let _ = write_private_atomically(
        &daemon_dir.join(LAST_HEARTBEAT_FILE),
        format!("{heartbeat_ms}\n").as_bytes(),
    );
}

/// Read the last persisted heartbeat timestamp, if any.
pub fn read_last_heartbeat_ms(daemon_dir: &Path) -> Option<i64> {
    std::fs::read_to_string(daemon_dir.join(LAST_HEARTBEAT_FILE))
        .ok()?
        .trim()
        .parse::<i64>()
        .ok()
}

/// OS boot time in Unix milliseconds, with a debug-only override for tests.
pub fn current_boot_time_ms() -> Option<i64> {
    if let Some(raw) = app::test_override("CC_MOSS_TEST_BOOT_MS") {
        if let Some(ms) = raw.to_str().and_then(|s| s.trim().parse::<i64>().ok()) {
            return Some(ms);
        }
    }
    proc::boot_time_ms()
}

/// Pure decision function: should post-reboot auto-recovery run on this daemon startup?
///
/// - Never runs twice for the same `boot_ms`.
/// - When a previous daemon heartbeat is known, requires `prev_heartbeat_ms < boot_ms`
///   (proving the OS rebooted after the daemon last ran).
/// - When no previous heartbeat is known, runs only if an older boot recovery record
///   exists from an earlier boot (`last_recovery_boot_ms < boot_ms`).
pub fn should_run_boot_recovery(
    boot_ms: i64,
    last_recovery_boot_ms: Option<i64>,
    prev_heartbeat_ms: Option<i64>,
) -> bool {
    if last_recovery_boot_ms == Some(boot_ms) {
        return false;
    }
    match prev_heartbeat_ms {
        Some(hb) => hb < boot_ms,
        None => last_recovery_boot_ms.is_some_and(|prev| prev < boot_ms),
    }
}

fn boot_recovery_delay() -> Duration {
    app::test_override("CC_MOSS_BOOT_RECOVERY_DELAY_MS")
        .and_then(|v| v.to_str()?.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(BOOT_RECOVERY_DELAY)
}

/// One-shot post-reboot auto-recovery controller ticked in `daemon::run()`.
pub struct BootRecovery {
    state: PathBuf,
    daemon_dir: PathBuf,
    cfg_path: PathBuf,
    started_at: Instant,
    delay: Duration,
    prev_heartbeat_ms: Option<i64>,
    stop: Arc<AtomicBool>,
    triggered: bool,
    deferred_offline_logged: bool,
    just_finished: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    heal_worker: Option<std::thread::JoinHandle<()>>,
}

impl BootRecovery {
    pub fn new(
        state: &Path,
        cfg_path: PathBuf,
        prev_heartbeat_ms: Option<i64>,
        stop: Arc<AtomicBool>,
    ) -> Self {
        BootRecovery {
            state: state.to_path_buf(),
            daemon_dir: DaemonPaths::new(state).dir,
            cfg_path,
            started_at: Instant::now(),
            delay: boot_recovery_delay(),
            prev_heartbeat_ms,
            stop,
            triggered: false,
            deferred_offline_logged: false,
            just_finished: Arc::new(AtomicBool::new(false)),
            worker: None,
            heal_worker: None,
        }
    }

    #[allow(dead_code)]
    pub fn tick(&mut self, now: Instant, log: &impl Fn(&str)) {
        self.tick_with_network(now, false, log);
    }

    pub fn tick_with_network(&mut self, now: Instant, is_offline: bool, log: &impl Fn(&str)) {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(w) = self.worker.take() {
                let _ = w.join();
            }
        }
        if self.heal_worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(w) = self.heal_worker.take() {
                let _ = w.join();
            }
        }

        if self.triggered {
            return;
        }
        if now.saturating_duration_since(self.started_at) < self.delay {
            return;
        }

        let cfg = Config::load_from(&self.cfg_path).unwrap_or_default();
        if !cfg.host.auto_restore_on_boot {
            self.triggered = true;
            return;
        }
        let Some(boot_ms) = current_boot_time_ms() else {
            self.triggered = true;
            return;
        };
        let last_boot_ms = read_boot_recovery(&self.daemon_dir).map(|r| r.boot_ms);
        if !should_run_boot_recovery(boot_ms, last_boot_ms, self.prev_heartbeat_ms) {
            self.triggered = true;
            return;
        }

        if is_offline {
            if !self.deferred_offline_logged {
                self.deferred_offline_logged = true;
                log("host: reboot detected; deferring boot auto-recovery until network is online");
            }
            return;
        }

        self.triggered = true;
        log(&format!(
            "host: reboot detected (boot_ms={boot_ms}); starting boot auto-recovery (limit={})",
            cfg.host.auto_restore_limit
        ));

        let state = self.state.clone();
        let daemon_dir = self.daemon_dir.clone();
        let stop = Arc::clone(&self.stop);
        let just_finished = Arc::clone(&self.just_finished);
        let handle = std::thread::Builder::new()
            .name("cc-moss-boot-recovery".into())
            .spawn(move || {
                run_boot_recovery(&state, &daemon_dir, &cfg, boot_ms, &stop);
                just_finished.store(true, Ordering::Release);
            });
        match handle {
            Ok(h) => self.worker = Some(h),
            Err(e) => log(&format!(
                "host: failed to spawn boot auto-recovery thread: {e}"
            )),
        }
    }

    /// Returns `true` once when a boot auto-recovery background pass has just completed.
    pub fn take_just_finished(&self) -> bool {
        self.just_finished.swap(false, Ordering::AcqRel)
    }

    /// True while a background boot-recovery worker thread is still restoring slots.
    pub fn is_restoring(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    /// Dedicated `NetworkRestore` hook invoked when connectivity recovers:
    /// runs any deferred boot recovery and scans running `agy` tmux slots for
    /// stale `Select login method` dialogs to restart them automatically when a
    /// local AGY OAuth token is present.
    pub fn on_network_recovered(&mut self, now: Instant, log: &impl Fn(&str)) {
        if !self.triggered {
            self.tick_with_network(now, false, log);
        }
        self.spawn_agy_login_heal(log);
    }

    /// Spawn the bounded background scan that heals login-blocked `agy` sessions.
    pub fn spawn_agy_login_heal(&mut self, log: &impl Fn(&str)) {
        if self.heal_worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(w) = self.heal_worker.take() {
                let _ = w.join();
            }
        }
        if self.heal_worker.is_some() {
            return;
        }
        let state = self.state.clone();
        let daemon_dir = self.daemon_dir.clone();
        let cfg_path = self.cfg_path.clone();
        let stop = Arc::clone(&self.stop);
        match std::thread::Builder::new()
            .name("cc-moss-net-restore".into())
            .spawn(move || {
                heal_login_blocked_agy_sessions(&state, &daemon_dir, &cfg_path, &stop);
            }) {
            Ok(h) => self.heal_worker = Some(h),
            Err(e) => log(&format!(
                "host: failed to spawn network-restore agy heal thread: {e}"
            )),
        }
    }

    pub fn join(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(heal) = self.heal_worker.take() {
            let _ = heal.join();
        }
    }
}

fn log_daemon_line(daemon_dir: &Path, line: &str) {
    let stamped = format!("{} {line}", rfc3339(now_ms()));
    let _ = core_daemon::append_log(&daemon_dir.join("daemon.log"), &stamped);
}

fn run_boot_recovery(
    state: &Path,
    daemon_dir: &Path,
    cfg: &Config,
    boot_ms: i64,
    stop: &Arc<AtomicBool>,
) {
    let limit = cfg.host.auto_restore_limit.clamp(1, 32) as usize;
    let selected = select_boot_restore_slots(state, cfg, limit);

    let mut attempted: u32 = 0;
    let mut restored: u32 = 0;
    let mut failed: u32 = 0;
    let exe = std::env::current_exe().ok();

    for slot_id in selected {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        attempted += 1;
        let Some(ref bin) = exe else {
            failed += 1;
            continue;
        };
        match restore_slot_via_cli(bin, &slot_id, stop) {
            Ok(()) => {
                restored += 1;
                log_daemon_line(daemon_dir, &format!("host: boot-restored slot {slot_id}"));
            }
            Err(e) => {
                failed += 1;
                log_daemon_line(
                    daemon_dir,
                    &format!("host: boot-restore failed for slot {slot_id}: {e}"),
                );
            }
        }
    }

    let record = BootRecoveryRecord {
        at: rfc3339(now_ms()),
        boot_ms,
        attempted,
        restored,
        failed,
    };
    if let Ok(mut json) = serde_json::to_string_pretty(&record) {
        json.push('\n');
        let _ =
            write_private_atomically(&daemon_dir.join(LAST_BOOT_RECOVERY_FILE), json.as_bytes());
    }

    log_daemon_line(
        daemon_dir,
        &format!(
            "host: boot auto-recovery finished (attempted {attempted}, restored {restored}, failed {failed})"
        ),
    );

    if cfg.slack.enabled && cfg.slack.owner_user_id.is_some() && attempted > 0 {
        let moss_blocked = moss_core::moss::read_blocked(state);
        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
        let notice = format_boot_recovery_notice(
            attempted,
            restored,
            failed,
            moss_blocked.as_ref().map(|b| b.kind.as_str()),
            zh,
        );
        let _ = write_private_atomically(
            &daemon_dir.join(PENDING_BOOT_NOTICE_FILE),
            format!("{notice}\n").as_bytes(),
        );
    }
}

pub(crate) fn format_boot_recovery_notice(
    attempted: u32,
    restored: u32,
    failed: u32,
    blocked_kind: Option<&str>,
    zh: bool,
) -> String {
    let mut notice = if attempted == 0 {
        if zh {
            "刚我的 Mac 重启回来了，现在已经在线。".to_string()
        } else {
            "My Mac just finished rebooting and I'm back online.".to_string()
        }
    } else if failed == 0 {
        if zh {
            format!("刚我的 Mac 重启回来了，中断的 {restored} 个会话我都顺手拉起来了。")
        } else {
            format!(
                "My Mac just finished rebooting — I brought all {restored} interrupted sessions back up."
            )
        }
    } else if zh {
        format!(
            "刚我的 Mac 重启回来了，拉起了 {restored}/{attempted} 个会话，还有 {failed} 个没拉起来，方便时瞄一眼。"
        )
    } else {
        format!(
            "My Mac just finished rebooting — I brought back {restored} of {attempted} sessions ({failed} still need a quick look)."
        )
    };
    if let Some(kind) = blocked_kind {
        if kind == moss_core::moss::reply::Dialog::Login.as_str() {
            notice.push_str(if zh {
                "\n顺便说一声，我这边现在停在登录验证页，需要你在我这台 Mac 上点一下登录。"
            } else {
                "\nHeads up — I'm paused on a sign-in prompt on my Mac and need a quick click to log in."
            });
        } else {
            notice.push_str(if zh {
                "\n顺便说一声，我这边现在有个待确认弹窗卡着，需要你在我这台 Mac 上看一下。"
            } else {
                "\nHeads up — I'm paused on a confirmation prompt on my Mac and need a quick look."
            });
        }
    }
    notice
}

/// Scan `Running` non-Moss `agy` tmux slots (up to `auto_restore_limit`): if any
/// pane is stuck on a `Select login method` dialog while a local AGY OAuth token
/// exists on disk, restart that slot cleanly via `cc-moss restart --yes --json --now`.
fn heal_login_blocked_agy_sessions(
    state: &Path,
    daemon_dir: &Path,
    cfg_path: &Path,
    stop: &Arc<AtomicBool>,
) {
    if !install::has_local_agy_token() {
        return;
    }
    let db = state.join("registry.db");
    if !db.exists() {
        return;
    }
    let Ok(registry) = Registry::open_read_only(&db) else {
        return;
    };
    let Ok(slots) = registry.slots() else {
        return;
    };
    let cfg = Config::load_from(cfg_path).unwrap_or_default();
    let limit = cfg.host.auto_restore_limit.clamp(1, 32) as usize;
    let moss_sock_suffix = format!("/{}", moss_core::moss::SOCKET);
    let candidates: Vec<Slot> = slots
        .into_iter()
        .filter(|s| {
            !s.is_moss()
                && !s.is_archived()
                && s.agent == "agy"
                && s.backend == BackendKind::Tmux
                && s.tmux.as_ref().is_some_and(|t| {
                    t.socket != moss_core::moss::SOCKET && !t.socket.ends_with(&moss_sock_suffix)
                })
                && crate::reconcile::slot_effective_status(s) == Status::Running
        })
        .take(limit)
        .collect();

    if candidates.is_empty() {
        return;
    }

    let exe = std::env::current_exe().ok();
    let mut scanned: u32 = 0;
    let mut healed: u32 = 0;
    let mut failed: u32 = 0;

    for slot in candidates {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Some(ref loc) = slot.tmux else {
            continue;
        };
        scanned += 1;
        let tmux = Tmux::with_timeout(
            TmuxSocket::from_config(Some(&loc.socket)),
            Duration::from_secs(2),
        );
        let Ok(screen) = tmux.capture_pane(
            &loc.pane_id,
            CaptureOptions {
                escape_sequences: false,
                start_line: Some(-40),
            },
        ) else {
            continue;
        };
        if moss_core::moss::reply::blocking_dialog(&screen)
            != Some(moss_core::moss::reply::Dialog::Login)
        {
            continue;
        }
        let Some(ref bin) = exe else {
            failed += 1;
            continue;
        };
        match restart_slot_via_cli(bin, &slot.slot_id, stop) {
            Ok(()) => {
                healed += 1;
                log_daemon_line(
                    daemon_dir,
                    &format!(
                        "network-restore: restarted login-blocked agy slot {}",
                        slot.slot_id
                    ),
                );
            }
            Err(e) => {
                failed += 1;
                log_daemon_line(
                    daemon_dir,
                    &format!(
                        "network-restore: failed to restart login-blocked agy slot {}: {e}",
                        slot.slot_id
                    ),
                );
            }
        }
    }

    if healed > 0 || failed > 0 {
        log_daemon_line(
            daemon_dir,
            &format!("network-restore: healed {healed} login-blocked agy session(s)"),
        );
    }
    DebugEvent::builder(DebugLevel::Info, "host", "network_restore")
        .decision(if healed > 0 { "heal" } else { "noop" })
        .data(serde_json::json!({
            "scanned_agy_sessions": scanned,
            "healed_agy_sessions": healed,
            "failed_agy_sessions": failed,
        }))
        .emit();
}

fn restart_slot_via_cli(
    exe: &Path,
    slot_id: &str,
    stop: &Arc<AtomicBool>,
) -> std::result::Result<(), String> {
    let out = run_with_timeout_and_stop(
        Command::new(exe).args(["restart", "--yes", "--json", "--now", "--", slot_id]),
        RESTORE_TIMEOUT,
        stop,
    )
    .map_err(|e| format!("restart did not finish: {e:?}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("exit {}", out.status)
        } else {
            stderr
        });
    }
    Ok(())
}

/// Topological priority sort key for batch session auto-recovery:
/// - Tier `0`: enrolled team leader (`enrolled == true` and `org_role` matches `"leader"` case-insensitively)
/// - Tier `1`: other enrolled team members (`enrolled == true`)
/// - Tier `2`: standalone / unenrolled slots
///
/// Within the same tier, most recently active sessions come first (`Reverse(last_active_at_ms)`).
pub(crate) fn restore_priority_key(
    slot: &Slot,
    member: Option<&TeamMember>,
) -> (u8, std::cmp::Reverse<i64>) {
    let tier = match member {
        Some(m) if m.enrolled => {
            let is_leader = m
                .org_role
                .as_deref()
                .map(str::trim)
                .is_some_and(|r| r.eq_ignore_ascii_case("leader"));
            if is_leader {
                0
            } else {
                1
            }
        }
        _ => 2,
    };
    (tier, std::cmp::Reverse(slot.last_active_at_ms))
}

fn select_boot_restore_slots(state: &Path, cfg: &Config, limit: usize) -> Vec<String> {
    let db = state.join("registry.db");
    if !db.exists() {
        return Vec::new();
    }
    let Ok(registry) = Registry::open(&db) else {
        return Vec::new();
    };
    let Ok(slots) = registry.slots() else {
        return Vec::new();
    };
    let team_members: HashMap<String, TeamMember> = registry
        .team_members()
        .unwrap_or_default()
        .into_iter()
        .map(|m| (m.slot_id.clone(), m))
        .collect();
    let rows: Vec<_> = slots
        .into_iter()
        .map(|s| (crate::reconcile::slot_effective_status(&s), s))
        .collect();
    let pool: HashSet<String> = rows
        .iter()
        .filter(|(_, s)| !s.is_moss() && !s.is_archived() && !s.ended_on_purpose())
        .map(|(_, s)| s.slot_id.clone())
        .collect();
    let dir_rules = moss_core::working_directory::RestoreDirRules::from_config(&cfg.restore);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let cwd_allowed = |p: &Path| {
        if dir_rules.is_empty() {
            return true;
        }
        let Some(home) = home.as_deref() else {
            return false;
        };
        moss_core::working_directory::check_restore_dir_policy(p, &dir_rules, home).is_ok()
    };
    let now = now_ms();
    let candidates = plan_with_policy(&rows, Some(&pool), now, |p: &Path| p.exists(), cwd_allowed);
    let mut eligible: Vec<_> = candidates
        .into_iter()
        .filter(|c| c.verdict == Verdict::Restore)
        .filter(|c| {
            let effective_name = c
                .slot
                .name
                .as_deref()
                .or_else(|| c.slot.tmux.as_ref().and_then(|t| t.session_name.as_deref()));
            !effective_name.is_some_and(moss_core::proactive::is_ephemeral_run_name)
        })
        .filter(|c| {
            c.slot.last_active_at_ms < MIN_REAL_UNIX_MS
                || now.saturating_sub(c.slot.last_active_at_ms) <= BOOT_RESTORE_MAX_IDLE_MS
        })
        .filter(|c| {
            let cwd = Path::new(&c.slot.cwd);
            cwd.is_dir() && super::act::check_tcc_tmux_guardrail(cwd).is_ok()
        })
        .collect();
    eligible.sort_by_key(|c| restore_priority_key(c.slot, team_members.get(&c.slot.slot_id)));
    eligible
        .into_iter()
        .take(limit)
        .map(|c| c.slot.slot_id.clone())
        .collect()
}

// ---------------------------------------------------------------- mid-uptime tmux mass-loss recovery (daemon)

/// Pure decision helper for mid-uptime `tmux` server mass-loss detection.
///
/// Triggers only when:
/// - not inside recovery cooldown (`!recently_recovered`), AND
/// - at least 2 live non-Moss tmux sessions were running (`prev_running >= 2`), AND
/// - all of them dropped to 0 simultaneously (`cur_running == 0`), AND
/// - the tmux server disappeared (`cur_server_pid.is_none()`) OR its PID changed
///   (`prev_server_pid.is_some_and(|p| Some(p) != cur_server_pid)`).
pub(crate) fn detect_tmux_mass_loss(
    prev_running: usize,
    prev_server_pid: Option<u32>,
    cur_running: usize,
    cur_server_pid: Option<u32>,
    recently_recovered: bool,
) -> bool {
    !recently_recovered
        && prev_running >= 2
        && cur_running == 0
        && (cur_server_pid.is_none() || prev_server_pid.is_some_and(|p| Some(p) != cur_server_pid))
}

/// Whether mid-uptime tmux mass-loss should automatically trigger batch session restore.
pub(crate) fn should_auto_restore_on_tmux_loss(cfg: &Config) -> bool {
    cfg.host.auto_restore_on_tmux_loss
        || (cfg.host.auto_restore_on_boot && cfg.moss.mode == MossMode::Host)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TmuxLossSnapshot {
    running_slots: usize,
    server_pid: Option<u32>,
    timed_out: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TmuxPidProbe {
    pid: Option<u32>,
    timed_out: bool,
}

fn tmux_loss_check_interval() -> Duration {
    app::test_override("CC_MOSS_TMUX_LOSS_CHECK_MS")
        .and_then(|v| v.to_str()?.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(TMUX_LOSS_CHECK_INTERVAL)
}

fn query_tmux_server_pid(socket: Option<&str>, stop: &AtomicBool) -> TmuxPidProbe {
    let mut cmd = Command::new("tmux");
    cmd.env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .args(TmuxSocket::from_config(socket).args())
        .args(["display-message", "-p", "#{pid}"]);
    match run_with_timeout_and_stop(&mut cmd, TMUX_SERVER_PID_TIMEOUT, stop) {
        Ok(out) if out.status.success() => {
            let pid = String::from_utf8_lossy(&out.stdout)
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|&p| p > 0);
            TmuxPidProbe {
                pid,
                timed_out: false,
            }
        }
        Ok(_) => TmuxPidProbe {
            pid: None,
            timed_out: false,
        },
        Err(RunError::TimedOut) => TmuxPidProbe {
            pid: None,
            timed_out: true,
        },
        Err(RunError::NotStarted(_) | RunError::Stopped) => TmuxPidProbe {
            pid: None,
            timed_out: false,
        },
    }
}

fn count_live_user_tmux_slots(state: &Path) -> usize {
    let db = state.join("registry.db");
    if !db.exists() {
        return 0;
    }
    let Ok(registry) = Registry::open_read_only(&db) else {
        return 0;
    };
    let Ok(slots) = registry.slots() else {
        return 0;
    };
    let moss_sock_suffix = format!("/{}", moss_core::moss::SOCKET);
    slots
        .into_iter()
        .filter(|s| {
            !s.is_moss()
                && !s.is_archived()
                && s.backend == BackendKind::Tmux
                && s.tmux.as_ref().is_some_and(|t| {
                    t.socket != moss_core::moss::SOCKET && !t.socket.ends_with(&moss_sock_suffix)
                })
                && crate::reconcile::slot_effective_status(s) == Status::Running
        })
        .count()
}

/// Watches the user `tmux` server mid-uptime and triggers one aggregated
/// topologically-prioritized recovery if all live sessions disappear together
/// (e.g. `tmux kill-server`, `brew upgrade tmux`, or tmux OOM).
pub struct TmuxLossWatcher {
    state: PathBuf,
    daemon_dir: PathBuf,
    cfg_path: PathBuf,
    started_at: Instant,
    interval: Duration,
    startup_grace: Duration,
    cooldown: Duration,
    last_check: Option<Instant>,
    last_healthy_running_slots: usize,
    last_healthy_server_pid: Option<u32>,
    last_recovery_at: Option<Instant>,
    stop: Arc<AtomicBool>,
    probe: Option<std::thread::JoinHandle<TmuxLossSnapshot>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl TmuxLossWatcher {
    pub fn new(state: &Path, cfg_path: PathBuf, stop: Arc<AtomicBool>) -> Self {
        TmuxLossWatcher {
            state: state.to_path_buf(),
            daemon_dir: DaemonPaths::new(state).dir,
            cfg_path,
            started_at: Instant::now(),
            interval: tmux_loss_check_interval(),
            startup_grace: TMUX_LOSS_STARTUP_GRACE,
            cooldown: TMUX_LOSS_COOLDOWN,
            last_check: None,
            last_healthy_running_slots: 0,
            last_healthy_server_pid: None,
            last_recovery_at: None,
            stop,
            probe: None,
            worker: None,
        }
    }

    pub fn tick(&mut self, now: Instant, log: &impl Fn(&str)) {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(w) = self.worker.take() {
                let _ = w.join();
            }
        }

        if self.probe.as_ref().is_some_and(|p| p.is_finished()) {
            if let Some(handle) = self.probe.take() {
                if let Ok(snap) = handle.join() {
                    self.handle_snapshot(snap, now, log);
                }
            }
        }

        // Guard against real OS reboot: BootRecovery owns the startup window (< 15s).
        if now.saturating_duration_since(self.started_at) < self.startup_grace {
            return;
        }
        if self.probe.is_some() || self.worker.is_some() {
            return;
        }
        if self
            .last_check
            .is_some_and(|prev| now.saturating_duration_since(prev) < self.interval)
        {
            return;
        }
        self.last_check = Some(now);

        let cfg = Config::load_from(&self.cfg_path).unwrap_or_default();
        if cfg.multiplexer.backend != BackendKind::Tmux {
            return;
        }
        if !self.state.join("registry.db").exists() {
            return;
        }

        let state = self.state.clone();
        let socket = cfg.tmux_socket();
        let stop = Arc::clone(&self.stop);
        match std::thread::Builder::new()
            .name("cc-moss-tmux-loss-probe".into())
            .spawn(move || {
                let running_slots = count_live_user_tmux_slots(&state);
                let pid_probe = query_tmux_server_pid(socket.as_deref(), &stop);
                TmuxLossSnapshot {
                    running_slots,
                    server_pid: pid_probe.pid,
                    timed_out: pid_probe.timed_out,
                }
            }) {
            Ok(handle) => self.probe = Some(handle),
            Err(e) => log(&format!(
                "host: failed to spawn tmux-loss probe thread: {e}"
            )),
        }
    }

    fn handle_snapshot(&mut self, snap: TmuxLossSnapshot, now: Instant, log: &impl Fn(&str)) {
        if snap.timed_out {
            // Server is wedged rather than gone; TmuxHealthWatch handles wedged alerts.
            return;
        }

        if snap.running_slots > 0 {
            self.last_healthy_running_slots = snap.running_slots;
            if snap.server_pid.is_some() {
                self.last_healthy_server_pid = snap.server_pid;
            }
            return;
        }

        let prev_running = self.last_healthy_running_slots;
        let prev_server_pid = self.last_healthy_server_pid;
        let recently_recovered = self.worker.is_some()
            || self
                .last_recovery_at
                .is_some_and(|t| now.saturating_duration_since(t) < self.cooldown);

        // Always update baseline once cur_running reaches 0 so cooldown expiry
        // never re-triggers for an old event.
        self.last_healthy_running_slots = 0;
        self.last_healthy_server_pid = snap.server_pid;

        if !detect_tmux_mass_loss(
            prev_running,
            prev_server_pid,
            snap.running_slots,
            snap.server_pid,
            recently_recovered,
        ) {
            return;
        }

        self.last_recovery_at = Some(now);
        let cfg = Config::load_from(&self.cfg_path).unwrap_or_default();
        let should_restore = should_auto_restore_on_tmux_loss(&cfg);

        log(&format!(
            "host: tmux server mass-loss detected (prev_running={prev_running}, prev_pid={prev_server_pid:?}, cur_pid={:?}, should_restore={should_restore})",
            snap.server_pid
        ));
        DebugEvent::builder(DebugLevel::Warn, "host", "tmux_server_mass_loss")
            .decision(if should_restore {
                "auto_restore"
            } else {
                "notify_only"
            })
            .reason(format!(
                "prev_running={prev_running}, prev_pid={prev_server_pid:?}, cur_pid={:?}",
                snap.server_pid
            ))
            .emit();

        if should_restore {
            let state = self.state.clone();
            let daemon_dir = self.daemon_dir.clone();
            let stop = Arc::clone(&self.stop);
            match std::thread::Builder::new()
                .name("cc-moss-tmux-recovery".into())
                .spawn(move || {
                    run_tmux_loss_recovery(&state, &daemon_dir, &cfg, prev_running, &stop);
                }) {
                Ok(h) => self.worker = Some(h),
                Err(e) => log(&format!(
                    "host: failed to spawn tmux mass-loss recovery thread: {e}"
                )),
            }
        } else if cfg.slack.enabled && cfg.slack.owner_user_id.is_some() {
            let notice = tr!(
                format!(
                    "The background terminal service exited unexpectedly and {prev_running} running session(s) dropped. Let me know if you'd like me to restore them, or turn on auto-restore in Settings."
                ),
                format!(
                    "后台终端服务刚才意外退出了，有 {prev_running} 个运行中的会话同时中断。方便时可以让我帮你恢复，或者在设置里打开自动恢复。"
                )
            );
            let _ = write_private_atomically(
                &self.daemon_dir.join(PENDING_BOOT_NOTICE_FILE),
                format!("{notice}\n").as_bytes(),
            );
        }
    }

    pub fn join(&mut self) {
        if let Some(probe) = self.probe.take() {
            let _ = probe.join();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_tmux_loss_recovery(
    state: &Path,
    daemon_dir: &Path,
    cfg: &Config,
    prev_running: usize,
    stop: &Arc<AtomicBool>,
) {
    let limit = cfg.host.auto_restore_limit.clamp(1, 32) as usize;
    let selected = select_boot_restore_slots(state, cfg, limit);

    let mut attempted: u32 = 0;
    let mut restored: u32 = 0;
    let mut failed: u32 = 0;
    let exe = std::env::current_exe().ok();

    for slot_id in selected {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        attempted += 1;
        let Some(ref bin) = exe else {
            failed += 1;
            continue;
        };
        match restore_slot_via_cli(bin, &slot_id, stop) {
            Ok(()) => {
                restored += 1;
                log_daemon_line(
                    daemon_dir,
                    &format!("host: tmux-loss-restored slot {slot_id}"),
                );
            }
            Err(e) => {
                failed += 1;
                log_daemon_line(
                    daemon_dir,
                    &format!("host: tmux-loss-restore failed for slot {slot_id}: {e}"),
                );
            }
        }
    }

    log_daemon_line(
        daemon_dir,
        &format!(
            "host: tmux mass-loss auto-recovery finished (prev_running={prev_running}, attempted={attempted}, restored={restored}, failed={failed})"
        ),
    );

    if cfg.slack.enabled && cfg.slack.owner_user_id.is_some() {
        let notice = if attempted == 0 {
            tr!(
                format!(
                    "The background terminal service exited unexpectedly ({prev_running} session(s) dropped), and none were eligible for auto-restore — worth a quick look."
                ),
                format!(
                    "后台终端服务刚才意外退出了（{prev_running} 个会话中断），不过没找到可以自动恢复的会话，方便时瞄一眼。"
                )
            )
        } else if failed == 0 {
            tr!(
                format!(
                    "The background terminal service exited unexpectedly, so I went ahead and brought all {restored} interrupted session(s) back up."
                ),
                format!(
                    "后台终端服务刚才意外退出了，我已经顺手把中断的 {restored} 个会话都拉起来了。"
                )
            )
        } else {
            tr!(
                format!(
                    "The background terminal service exited unexpectedly — I brought {restored}/{attempted} session(s) back up, and {failed} couldn't restart. Worth a quick look when you have a moment."
                ),
                format!(
                    "后台终端服务刚才意外退出了，拉起了 {restored}/{attempted} 个会话，还有 {failed} 个没拉起来，方便时看一下。"
                )
            )
        };
        let _ = write_private_atomically(
            &daemon_dir.join(PENDING_BOOT_NOTICE_FILE),
            format!("{notice}\n").as_bytes(),
        );
    }
}

// ---------------------------------------------------------------- periodic tmux 2s hang watch (daemon)

/// Outcome of a bounded 2-second `tmux` responsiveness probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TmuxProbeOutcome {
    /// `tmux` returned within 2s (exit 0 or clean non-zero such as "no server running").
    Responsive,
    /// `tmux` did not finish within 2s (server likely wedged, e.g. macOS TCC block).
    TimedOut,
    /// Probe could not run or was cancelled (e.g. `tmux` missing or daemon stopping).
    Skipped,
}

/// Pure state machine tracking consecutive `tmux` probe timeouts and alert cooldown.
#[derive(Debug, Default)]
pub(crate) struct TmuxHealthState {
    consecutive_timeouts: u32,
    last_alert_at: Option<Instant>,
}

impl TmuxHealthState {
    /// Record one probe outcome and return `true` when a `tmux_server_wedged` alert should fire.
    pub(crate) fn record(
        &mut self,
        outcome: TmuxProbeOutcome,
        now: Instant,
        cooldown: Duration,
    ) -> bool {
        match outcome {
            TmuxProbeOutcome::Responsive => {
                self.consecutive_timeouts = 0;
                false
            }
            TmuxProbeOutcome::Skipped => false,
            TmuxProbeOutcome::TimedOut => {
                self.consecutive_timeouts = self.consecutive_timeouts.saturating_add(1);
                if self.consecutive_timeouts < TMUX_HEALTH_TIMEOUT_THRESHOLD {
                    return false;
                }
                if self
                    .last_alert_at
                    .is_some_and(|prev| now.saturating_duration_since(prev) < cooldown)
                {
                    return false;
                }
                self.last_alert_at = Some(now);
                true
            }
        }
    }

    pub(crate) fn consecutive_timeouts(&self) -> u32 {
        self.consecutive_timeouts
    }
}

fn tmux_health_check_interval() -> Duration {
    app::test_override("CC_MOSS_TMUX_HEALTH_CHECK_MS")
        .and_then(|v| v.to_str()?.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(TMUX_HEALTH_CHECK_INTERVAL)
}

fn probe_tmux_responsiveness(socket: Option<&str>, stop: &AtomicBool) -> TmuxProbeOutcome {
    let mut cmd = Command::new("tmux");
    cmd.env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .args(TmuxSocket::from_config(socket).args())
        .arg("list-sessions");
    match run_with_timeout_and_stop(&mut cmd, TMUX_HEALTH_PROBE_TIMEOUT, stop) {
        Ok(_) => TmuxProbeOutcome::Responsive,
        Err(RunError::TimedOut) => TmuxProbeOutcome::TimedOut,
        Err(RunError::NotStarted(_) | RunError::Stopped) => TmuxProbeOutcome::Skipped,
    }
}

/// Periodic non-blocking `tmux` 2-second hang watcher ticked in `daemon::run()`.
///
/// Spawns at most one short-lived probe thread every 60s when `multiplexer.backend == Tmux`.
/// Two consecutive 2s timeouts emit a `tmux_server_wedged` [`DebugEvent`] and enqueue one
/// [`ProactiveNotice`] (rate-limited to once per 30 minutes).
pub struct TmuxHealthWatch {
    state: PathBuf,
    cfg_path: PathBuf,
    interval: Duration,
    alert_cooldown: Duration,
    last_check: Instant,
    health: TmuxHealthState,
    stop: Arc<AtomicBool>,
    probe: Option<std::thread::JoinHandle<TmuxProbeOutcome>>,
}

impl TmuxHealthWatch {
    pub fn new(state: &Path, cfg_path: PathBuf, stop: Arc<AtomicBool>) -> Self {
        TmuxHealthWatch {
            state: state.to_path_buf(),
            cfg_path,
            interval: tmux_health_check_interval(),
            alert_cooldown: TMUX_HEALTH_ALERT_COOLDOWN,
            last_check: Instant::now(),
            health: TmuxHealthState::default(),
            stop,
            probe: None,
        }
    }

    pub fn tick(&mut self, now: Instant, log: &impl Fn(&str)) {
        if self.probe.as_ref().is_some_and(|p| p.is_finished()) {
            if let Some(handle) = self.probe.take() {
                if let Ok(outcome) = handle.join() {
                    if self.health.record(outcome, now, self.alert_cooldown) {
                        self.emit_wedged_alert(log);
                    }
                }
            }
        }

        if self.probe.is_some() {
            return;
        }
        if now.saturating_duration_since(self.last_check) < self.interval {
            return;
        }
        self.last_check = now;

        let cfg = Config::load_from(&self.cfg_path).unwrap_or_default();
        if cfg.multiplexer.backend != BackendKind::Tmux {
            return;
        }

        let socket = cfg.tmux_socket();
        let stop = Arc::clone(&self.stop);
        match std::thread::Builder::new()
            .name("cc-moss-tmux-health-probe".into())
            .spawn(move || probe_tmux_responsiveness(socket.as_deref(), &stop))
        {
            Ok(handle) => self.probe = Some(handle),
            Err(e) => log(&format!(
                "host: failed to spawn tmux-health probe thread: {e}"
            )),
        }
    }

    fn emit_wedged_alert(&self, log: &impl Fn(&str)) {
        let count = self.health.consecutive_timeouts();
        let secs = TMUX_HEALTH_PROBE_TIMEOUT.as_secs();
        log(&format!(
            "host: tmux server appears wedged (consecutive_timeouts={count}, timeout={secs}s)"
        ));
        DebugEvent::builder(DebugLevel::Warn, "host", "tmux_server_wedged")
            .decision("alert")
            .reason(format!("consecutive_timeouts={count}"))
            .emit();

        if !self.state.is_absolute() {
            return;
        }
        let now_millis = now_ms();
        let notice = ProactiveNotice {
            schema: PROACTIVE_NOTICE_SCHEMA,
            id: new_notice_id(now_millis),
            kind: ProactiveNoticeKind::EnvHygiene,
            title: crate::cmd::proactive::PROACTIVE_NO_HEADER_TITLE.to_string(),
            body: tr!(
                format!(
                    "The background terminal manager stopped responding ({count} checks in a row) — it may be waiting on a macOS folder permission prompt or need a quick restart on this Mac."
                ),
                format!(
                    "后台终端管理刚才连续 {count} 次没响应，可能是系统目录权限卡住了或者服务卡死，方便时在本机看一下或重启一下终端服务。"
                )
            ),
            target_channel: None,
            target_thread_ts: None,
            dedup_key: Some("host:tmux_server_wedged".to_string()),
            created_at_ms: now_millis,
        };
        if let Err(e) = enqueue_notice(&self.state, &notice) {
            log(&format!(
                "host: failed to enqueue tmux_server_wedged proactive notice: {e:#}"
            ));
        }
    }

    pub fn join(&mut self) {
        if let Some(probe) = self.probe.take() {
            let _ = probe.join();
        }
    }
}

fn restore_slot_via_cli(
    exe: &Path,
    slot_id: &str,
    stop: &Arc<AtomicBool>,
) -> std::result::Result<(), String> {
    let out = run_with_timeout_and_stop(
        Command::new(exe).args(["restore", "--yes", "--json", "--", slot_id]),
        RESTORE_TIMEOUT,
        stop,
    )
    .map_err(|e| format!("restore did not finish: {e:?}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("exit {}", out.status)
        } else {
            stderr
        });
    }
    let said: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("invalid JSON: {e}"))?;
    let results = said["results"].as_array().cloned().unwrap_or_default();
    match results.first() {
        Some(r) if r["ok"] == true => Ok(()),
        Some(r) => Err(r["message"]
            .as_str()
            .unwrap_or("restore failed")
            .to_string()),
        None => Err("nothing to restore".to_string()),
    }
}

fn write_private_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let pid = std::process::id();
    let (tmp, mut f) = loop {
        let seq = HOST_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!(".{name}.{pid}.{seq}.tmp"));
        match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let res = (|| -> io::Result<()> {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pmset_custom_prefers_ac_power_section() {
        let sample = "\
Battery Power:
 sleep                1
 disksleep            10
 autorestart          0
 womp                 0
 tcpkeepalive         0
AC Power:
 Sleep On Power Button 1
 sleep                0
 disksleep            0
 autorestart          1
 womp                 1
 tcpkeepalive         1
";
        let parsed = parse_pmset_custom(sample);
        assert_eq!(
            parsed,
            PmsetCustom {
                sleep: Some(0),
                disksleep: Some(0),
                autorestart: Some(1),
                womp: Some(1),
                tcpkeepalive: Some(1),
            }
        );
        assert!(parsed.mismatched().is_empty());
    }

    #[test]
    fn parse_pmset_custom_reports_mismatched_and_missing_flags() {
        let sample = "\
AC Power:
 sleep                10
 disksleep            0
 womp                 0
 tcpkeepalive         1
";
        let parsed = parse_pmset_custom(sample);
        assert_eq!(parsed.sleep, Some(10));
        assert_eq!(parsed.disksleep, Some(0));
        assert_eq!(parsed.autorestart, None);
        assert_eq!(parsed.womp, Some(0));
        assert_eq!(parsed.tcpkeepalive, Some(1));

        let issues = parsed.mismatched();
        assert_eq!(
            issues,
            vec![
                "sleep=10 (want 0)",
                "autorestart=unset (want 1)",
                "womp=0 (want 1)",
            ]
        );
    }

    #[test]
    fn parse_pmset_custom_handles_flat_and_empty_output() {
        let flat = " sleep 0\n disksleep 0\n autorestart 1\n womp 1\n tcpkeepalive 1\n";
        let parsed = parse_pmset_custom(flat);
        assert!(parsed.mismatched().is_empty());

        let empty = parse_pmset_custom("");
        assert!(!empty.has_any());
    }

    #[test]
    fn parse_filevault_and_autologin_helpers() {
        assert_eq!(parse_filevault_status("FileVault is On.\n"), Some(true));
        assert_eq!(parse_filevault_status("FileVault is Off.\n"), Some(false));
        assert_eq!(parse_filevault_status("Error: permission denied"), None);

        assert_eq!(
            parse_autologin_user(true, "hostuser\n"),
            Some("hostuser".to_string())
        );
        assert_eq!(parse_autologin_user(true, "   \n"), None);
        assert_eq!(parse_autologin_user(false, "hostuser\n"), None);
    }

    #[test]
    fn probe_full_disk_access_handles_missing_and_readable_safari_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(probe_full_disk_access(dir.path()), CheckStatus::Unknown);

        let safari = dir.path().join("Library/Safari");
        std::fs::create_dir_all(&safari).unwrap();
        assert_eq!(probe_full_disk_access(dir.path()), CheckStatus::Ok);
    }

    #[test]
    fn should_run_boot_recovery_is_once_per_boot_and_requires_reboot() {
        let boot_1 = 1_700_000_000_000_i64;
        let boot_2 = 1_700_003_600_000_i64;

        // First ever start: no prior heartbeat, no prior recovery -> false.
        assert!(!should_run_boot_recovery(boot_1, None, None));

        // Same boot restart (previous heartbeat >= boot time) -> false.
        assert!(!should_run_boot_recovery(
            boot_1,
            None,
            Some(boot_1 + 5_000)
        ));
        assert!(!should_run_boot_recovery(boot_1, None, Some(boot_1)));

        // Reboot detected: previous heartbeat strictly before new boot -> true.
        assert!(should_run_boot_recovery(boot_2, None, Some(boot_2 - 1_000)));

        // Already ran for this boot -> never runs a second time.
        assert!(!should_run_boot_recovery(
            boot_2,
            Some(boot_2),
            Some(boot_2 - 1_000)
        ));
        assert!(!should_run_boot_recovery(boot_2, Some(boot_2), None));

        // Clean shutdown on boot_1 (no heartbeat) -> new boot_2 with older record boot_1 -> true.
        assert!(should_run_boot_recovery(boot_2, Some(boot_1), None));
    }

    #[test]
    fn boot_restore_pre_filters_restore_denied_dirs_before_limit() {
        use moss_core::event::{Context as EventContext, Event, StartSource};

        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        std::fs::create_dir_all(&state).unwrap();

        let allowed = temp.path().join("allowed");
        let denied = allowed.join("secret");
        let ok_dir_2 = allowed.join("proj-2");
        let ok_dir_3 = allowed.join("proj-3");
        for d in [&allowed, &denied, &ok_dir_2, &ok_dir_3] {
            std::fs::create_dir_all(d).unwrap();
        }
        let t1 = temp.path().join("s1.jsonl");
        let t2 = temp.path().join("s2.jsonl");
        let t3 = temp.path().join("s3.jsonl");
        for t in [&t1, &t2, &t3] {
            std::fs::write(t, "{}\n").unwrap();
        }

        let mut registry = Registry::open(&state.join("registry.db")).unwrap();
        let mut insert_interrupted =
            |sid: &str, cwd: &Path, transcript: &Path, ts: i64| -> String {
                // Distinct dead pid per slot so registry does not treat them as one process.
                let mut child = Command::new("true").spawn().unwrap();
                let dead_pid = child.id();
                child.wait().unwrap();
                let ctx = EventContext {
                    pid: Some(dead_pid),
                    pid_start: Some(format!("1970-01-01-{ts}")),
                    tmux: None,
                    launch_args: None,
                    provider: None,
                    now_ms: ts,
                };
                registry
                    .apply(
                        &Event::Start {
                            session_id: sid.into(),
                            cwd: cwd.to_string_lossy().into_owned(),
                            title: Some(sid.into()),
                            transcript_path: Some(transcript.to_string_lossy().into_owned()),
                            source: StartSource::Startup,
                        },
                        &ctx,
                    )
                    .unwrap();
                registry
                    .apply(
                        &Event::Prompt {
                            session_id: sid.into(),
                            title: Some(sid.into()),
                            prompt: Some("work".into()),
                        },
                        &EventContext {
                            now_ms: ts + 1,
                            ..ctx
                        },
                    )
                    .unwrap();
                registry
                    .slots()
                    .unwrap()
                    .into_iter()
                    .find(|s| s.session_id == sid)
                    .unwrap()
                    .slot_id
            };

        // 3 interrupted sessions ordered newest -> oldest: [denied_newest, ok_2, ok_3].
        let _denied_slot = insert_interrupted("sess-denied-newest", &denied, &t1, 3_000);
        let ok_2_slot = insert_interrupted("sess-ok-2", &ok_dir_2, &t2, 2_000);
        let ok_3_slot = insert_interrupted("sess-ok-3", &ok_dir_3, &t3, 1_000);

        let mut cfg = Config::default();
        cfg.restore.allowed_dirs = vec![allowed.to_string_lossy().into_owned()];
        cfg.restore.denied_dirs = vec![denied.to_string_lossy().into_owned()];

        let selected = select_boot_restore_slots(&state, &cfg, 2);
        assert_eq!(selected, vec![ok_2_slot, ok_3_slot]);
    }

    fn test_slot(slot_id: &str, last_active_at_ms: i64) -> Slot {
        Slot {
            slot_id: slot_id.into(),
            agent: "claude".into(),
            session_id: format!("sess-{slot_id}"),
            session_ids: vec![format!("sess-{slot_id}")],
            name: Some(slot_id.into()),
            cwd: "/tmp".into(),
            pid: None,
            pid_start: None,
            tmux: None,
            status: Status::Interrupted,
            end_reason: None,
            notes: Default::default(),
            launch_args: Vec::new(),
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 1_000,
            last_active_at_ms,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        }
    }

    fn test_team_member(slot_id: &str, enrolled: bool, org_role: Option<&str>) -> TeamMember {
        TeamMember {
            slot_id: slot_id.into(),
            parent_slot_id: Some("moss".into()),
            org_role: org_role.map(str::to_string),
            team_group: None,
            enrolled,
            org_rev: 1,
            injected_rev: 1,
            updated_at_ms: 1_000,
        }
    }

    #[test]
    fn restore_priority_key_orders_leader_before_worker_before_standalone() {
        let leader_old = test_slot("leader-old", 1_000);
        let leader_new = test_slot("leader-new", 2_000);
        let worker_mid = test_slot("worker-mid", 5_000);
        let enrolled_plain = test_slot("enrolled-plain", 4_000);
        let standalone_newest = test_slot("standalone-newest", 9_000);
        let unenrolled_stale_leader = test_slot("unenrolled-stale", 8_000);

        let members: HashMap<&str, TeamMember> = [
            (
                "leader-old",
                test_team_member("leader-old", true, Some("leader")),
            ),
            (
                "leader-new",
                test_team_member("leader-new", true, Some(" Leader ")),
            ),
            (
                "worker-mid",
                test_team_member("worker-mid", true, Some("worker")),
            ),
            (
                "enrolled-plain",
                test_team_member("enrolled-plain", true, None),
            ),
            (
                "unenrolled-stale",
                test_team_member("unenrolled-stale", false, Some("leader")),
            ),
        ]
        .into_iter()
        .collect();

        let mut slots = [
            standalone_newest,
            unenrolled_stale_leader,
            worker_mid,
            leader_old,
            enrolled_plain,
            leader_new,
        ];
        slots.sort_by_key(|s| restore_priority_key(s, members.get(s.slot_id.as_str())));

        let ordered: Vec<&str> = slots.iter().map(|s| s.slot_id.as_str()).collect();
        assert_eq!(
            ordered,
            vec![
                "leader-new",
                "leader-old",
                "worker-mid",
                "enrolled-plain",
                "standalone-newest",
                "unenrolled-stale",
            ]
        );
    }

    #[test]
    fn select_boot_restore_slots_prioritizes_leader_over_worker_and_standalone() {
        use moss_core::event::{Context as EventContext, Event, StartSource};

        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        std::fs::create_dir_all(&state).unwrap();

        let dir_leader = temp.path().join("proj-leader");
        let dir_worker = temp.path().join("proj-worker");
        let dir_standalone = temp.path().join("proj-standalone");
        for d in [&dir_leader, &dir_worker, &dir_standalone] {
            std::fs::create_dir_all(d).unwrap();
        }
        let t_leader = temp.path().join("leader.jsonl");
        let t_worker = temp.path().join("worker.jsonl");
        let t_standalone = temp.path().join("standalone.jsonl");
        for t in [&t_leader, &t_worker, &t_standalone] {
            std::fs::write(t, "{}\n").unwrap();
        }

        let mut registry = Registry::open(&state.join("registry.db")).unwrap();
        let mut insert_interrupted =
            |sid: &str, cwd: &Path, transcript: &Path, ts: i64| -> String {
                let mut child = Command::new("true").spawn().unwrap();
                let dead_pid = child.id();
                child.wait().unwrap();
                let ctx = EventContext {
                    pid: Some(dead_pid),
                    pid_start: Some(format!("1970-01-01-{ts}")),
                    tmux: None,
                    launch_args: None,
                    provider: None,
                    now_ms: ts,
                };
                registry
                    .apply(
                        &Event::Start {
                            session_id: sid.into(),
                            cwd: cwd.to_string_lossy().into_owned(),
                            title: Some(sid.into()),
                            transcript_path: Some(transcript.to_string_lossy().into_owned()),
                            source: StartSource::Startup,
                        },
                        &ctx,
                    )
                    .unwrap();
                registry
                    .apply(
                        &Event::Prompt {
                            session_id: sid.into(),
                            title: Some(sid.into()),
                            prompt: Some("work".into()),
                        },
                        &EventContext {
                            now_ms: ts + 1,
                            ..ctx
                        },
                    )
                    .unwrap();
                registry
                    .slots()
                    .unwrap()
                    .into_iter()
                    .find(|s| s.session_id == sid)
                    .unwrap()
                    .slot_id
            };

        // Standalone is newest (3000), worker is middle (2000), leader is oldest (1000).
        let leader_slot = insert_interrupted("sess-leader", &dir_leader, &t_leader, 1_000);
        let worker_slot = insert_interrupted("sess-worker", &dir_worker, &t_worker, 2_000);
        let standalone_slot =
            insert_interrupted("sess-standalone", &dir_standalone, &t_standalone, 3_000);

        registry
            .team_enroll(&leader_slot, None, Some("leader"), Some("core"), 1_500)
            .unwrap();
        registry
            .team_enroll(
                &worker_slot,
                Some(&leader_slot),
                Some("worker"),
                Some("core"),
                2_500,
            )
            .unwrap();

        let cfg = Config::default();
        assert_eq!(
            select_boot_restore_slots(&state, &cfg, 2),
            vec![leader_slot.clone(), worker_slot.clone()]
        );
        assert_eq!(
            select_boot_restore_slots(&state, &cfg, 3),
            vec![leader_slot, worker_slot, standalone_slot]
        );
    }

    #[test]
    fn select_boot_restore_slots_skips_ephemeral_and_stale_zombie_sessions() {
        use moss_core::event::{Context as EventContext, Event, StartSource};

        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        std::fs::create_dir_all(&state).unwrap();

        let dir_recent = temp.path().join("proj-recent");
        let dir_ephemeral = temp.path().join("proj-ephemeral");
        let dir_stale = temp.path().join("proj-stale");
        for d in [&dir_recent, &dir_ephemeral, &dir_stale] {
            std::fs::create_dir_all(d).unwrap();
        }
        let t_recent = temp.path().join("recent.jsonl");
        let t_ephemeral = temp.path().join("ephemeral.jsonl");
        let t_stale = temp.path().join("stale.jsonl");
        for t in [&t_recent, &t_ephemeral, &t_stale] {
            std::fs::write(t, "{}\n").unwrap();
        }

        let mut registry = Registry::open(&state.join("registry.db")).unwrap();
        let mut insert_interrupted =
            |sid: &str, name: &str, cwd: &Path, transcript: &Path, ts: i64| -> String {
                let mut child = Command::new("true").spawn().unwrap();
                let dead_pid = child.id();
                child.wait().unwrap();
                let ctx = EventContext {
                    pid: Some(dead_pid),
                    pid_start: Some(format!("1970-01-01-{ts}")),
                    tmux: None,
                    launch_args: None,
                    provider: None,
                    now_ms: ts,
                };
                registry
                    .apply(
                        &Event::Start {
                            session_id: sid.into(),
                            cwd: cwd.to_string_lossy().into_owned(),
                            title: Some(name.into()),
                            transcript_path: Some(transcript.to_string_lossy().into_owned()),
                            source: StartSource::Startup,
                        },
                        &ctx,
                    )
                    .unwrap();
                registry
                    .apply(
                        &Event::Prompt {
                            session_id: sid.into(),
                            title: Some(name.into()),
                            prompt: Some("work".into()),
                        },
                        &EventContext {
                            now_ms: ts + 1,
                            ..ctx
                        },
                    )
                    .unwrap();
                registry
                    .slots()
                    .unwrap()
                    .into_iter()
                    .find(|s| s.session_id == sid)
                    .unwrap()
                    .slot_id
            };

        let now = now_ms();
        let recent_slot = insert_interrupted(
            "sess-recent",
            "app-server",
            &dir_recent,
            &t_recent,
            now - 3_600_000,
        );
        let _ephemeral_slot = insert_interrupted(
            "sess-ephemeral",
            "job-run-20261220-080010",
            &dir_ephemeral,
            &t_ephemeral,
            now - 60_000,
        );
        let _stale_slot = insert_interrupted(
            "sess-stale",
            "old-service",
            &dir_stale,
            &t_stale,
            now - 8 * 86_400_000,
        );

        let cfg = Config::default();
        assert_eq!(
            select_boot_restore_slots(&state, &cfg, 10),
            vec![recent_slot]
        );
    }

    #[test]
    fn detect_tmux_mass_loss_handles_normal_crash_single_exit_and_cooldown() {
        // Normal running state: no trigger.
        assert!(!detect_tmux_mass_loss(3, Some(100), 3, Some(100), false));
        // Partial drop (3 -> 1): no trigger.
        assert!(!detect_tmux_mass_loss(3, Some(100), 1, Some(100), false));
        // Single session exit when tmux auto-exits (1 -> 0, None): no trigger.
        assert!(!detect_tmux_mass_loss(1, Some(100), 0, None, false));
        // Clean exit of 2 sessions while same tmux server stays alive: no trigger.
        assert!(!detect_tmux_mass_loss(2, Some(100), 0, Some(100), false));
        // Server crash / kill-server with 3 running sessions: triggers!
        assert!(detect_tmux_mass_loss(3, Some(100), 0, None, false));
        // Server crashed and restarted with a new PID while sessions dropped: triggers!
        assert!(detect_tmux_mass_loss(2, Some(100), 0, Some(200), false));
        // Cooldown active suppresses trigger even on server crash.
        assert!(!detect_tmux_mass_loss(3, Some(100), 0, None, true));
    }

    #[test]
    fn should_auto_restore_on_tmux_loss_respects_host_config_and_mode() {
        let mut cfg = Config::default();
        assert!(!should_auto_restore_on_tmux_loss(&cfg));

        // auto_restore_on_boot in steward mode does not implicitly enable tmux-loss restore.
        cfg.host.auto_restore_on_boot = true;
        cfg.moss.mode = MossMode::Steward;
        assert!(!should_auto_restore_on_tmux_loss(&cfg));

        // auto_restore_on_boot in host mode enables tmux-loss restore.
        cfg.moss.mode = MossMode::Host;
        assert!(should_auto_restore_on_tmux_loss(&cfg));

        // Explicit auto_restore_on_tmux_loss works regardless of moss mode.
        cfg.host.auto_restore_on_boot = false;
        cfg.moss.mode = MossMode::Steward;
        cfg.host.auto_restore_on_tmux_loss = true;
        assert!(should_auto_restore_on_tmux_loss(&cfg));
    }

    #[test]
    fn tmux_health_state_machine_tracks_consecutive_timeouts_cooldown_and_recovery() {
        let mut state = TmuxHealthState::default();
        let cooldown = Duration::from_secs(1800);
        let t0 = Instant::now();

        // 1st timeout -> no alert.
        assert!(!state.record(TmuxProbeOutcome::TimedOut, t0, cooldown));
        assert_eq!(state.consecutive_timeouts(), 1);

        // Skipped does not reset or trigger.
        assert!(!state.record(
            TmuxProbeOutcome::Skipped,
            t0 + Duration::from_secs(30),
            cooldown
        ));
        assert_eq!(state.consecutive_timeouts(), 1);

        // 2nd consecutive timeout -> alert fires!
        assert!(state.record(
            TmuxProbeOutcome::TimedOut,
            t0 + Duration::from_secs(60),
            cooldown
        ));
        assert_eq!(state.consecutive_timeouts(), 2);

        // 3rd timeout inside 30-min cooldown -> suppressed.
        assert!(!state.record(
            TmuxProbeOutcome::TimedOut,
            t0 + Duration::from_secs(120),
            cooldown
        ));
        assert_eq!(state.consecutive_timeouts(), 3);

        // Recovery resets consecutive timeout counter to 0.
        assert!(!state.record(
            TmuxProbeOutcome::Responsive,
            t0 + Duration::from_secs(180),
            cooldown
        ));
        assert_eq!(state.consecutive_timeouts(), 0);

        // After cooldown expires, a single timeout still does not alert until 2 consecutive.
        let after_cooldown = t0 + Duration::from_secs(60 + 1800);
        assert!(!state.record(TmuxProbeOutcome::TimedOut, after_cooldown, cooldown));
        assert_eq!(state.consecutive_timeouts(), 1);
        assert!(state.record(
            TmuxProbeOutcome::TimedOut,
            after_cooldown + Duration::from_secs(60),
            cooldown
        ));
        assert_eq!(state.consecutive_timeouts(), 2);
    }

    #[test]
    fn boot_recovery_defers_while_offline_and_runs_once_online() {
        use std::sync::Mutex;

        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        let daemon_dir = DaemonPaths::new(&state).dir;
        std::fs::create_dir_all(&daemon_dir).unwrap();

        let cfg_path = tmp.path().join("config.toml");
        std::fs::write(&cfg_path, "[host]\nauto_restore_on_boot = true\n").unwrap();

        // Use a prev_heartbeat strictly before any real OS boot time (epoch 1_000 ms).
        let stop = Arc::new(AtomicBool::new(false));
        let mut br = BootRecovery::new(&state, cfg_path, Some(1_000), stop);
        br.delay = Duration::ZERO;

        let logs = Mutex::new(Vec::<String>::new());
        let log_fn = |line: &str| logs.lock().unwrap().push(line.to_string());
        let now = Instant::now();

        // While offline: must NOT trigger and must NOT write last-boot-recovery.json.
        br.tick_with_network(now, true, &log_fn);
        assert!(!br.triggered);
        assert!(read_boot_recovery(&daemon_dir).is_none());
        assert_eq!(logs.lock().unwrap().len(), 1);
        assert!(logs.lock().unwrap()[0]
            .contains("deferring boot auto-recovery until network is online"));

        // Repeated offline tick does not spam logs or trigger.
        br.tick_with_network(now + Duration::from_secs(1), true, &log_fn);
        assert!(!br.triggered);
        assert_eq!(logs.lock().unwrap().len(), 1);
        assert!(read_boot_recovery(&daemon_dir).is_none());

        // Once online: triggers and persists last-boot-recovery.json.
        br.tick_with_network(now + Duration::from_secs(2), false, &log_fn);
        br.join();
        assert!(br.triggered);
        let rec = read_boot_recovery(&daemon_dir)
            .expect("boot recovery record written once network came online");
        assert_eq!(rec.attempted, 0);
        assert!(br.take_just_finished());
        assert!(!br.take_just_finished());
    }

    #[test]
    fn format_boot_recovery_notice_uses_first_person_host_voice() {
        assert_eq!(
            format_boot_recovery_notice(0, 0, 0, None, true),
            "刚我的 Mac 重启回来了，现在已经在线。"
        );
        assert_eq!(
            format_boot_recovery_notice(2, 2, 0, None, true),
            "刚我的 Mac 重启回来了，中断的 2 个会话我都顺手拉起来了。"
        );
        assert_eq!(
            format_boot_recovery_notice(3, 2, 1, None, true),
            "刚我的 Mac 重启回来了，拉起了 2/3 个会话，还有 1 个没拉起来，方便时瞄一眼。"
        );
        assert_eq!(
            format_boot_recovery_notice(0, 0, 0, None, false),
            "My Mac just finished rebooting and I'm back online."
        );
        assert_eq!(
            format_boot_recovery_notice(2, 2, 0, None, false),
            "My Mac just finished rebooting — I brought all 2 interrupted sessions back up."
        );
        assert_eq!(
            format_boot_recovery_notice(3, 2, 1, None, false),
            "My Mac just finished rebooting — I brought back 2 of 3 sessions (1 still need a quick look)."
        );
        let login_zh = format_boot_recovery_notice(1, 1, 0, Some("login"), true);
        assert!(
            login_zh.contains("我的 Mac") && !login_zh.contains("本机"),
            "{login_zh}"
        );
        let login_en = format_boot_recovery_notice(1, 1, 0, Some("login"), false);
        assert!(
            login_en.contains("my Mac") && !login_en.contains("this Mac"),
            "{login_en}"
        );
    }
}
