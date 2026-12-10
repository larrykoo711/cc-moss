//! `cc-moss host check|tune`, daemon keep-awake (`caffeinate`), and post-reboot
//! session auto-recovery for always-on Host Macs.
//!
//! Safety rule: `cc-moss` NEVER runs `sudo` or modifies macOS `pmset` power
//! settings automatically. `host tune` only prints the recommended command and
//! explains each flag.

use std::collections::HashSet;
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use moss_core::command::{run_with_timeout, run_with_timeout_and_stop};
use moss_core::config::Config;
use moss_core::daemon::{self as core_daemon, Paths as DaemonPaths};
use moss_core::moss::tcc;
use moss_core::platform::{find_on_path, Platform};
use moss_core::proc;
use moss_core::registry::Registry;
use moss_core::restore::{plan_with_policy, Verdict};
use moss_core::slot::{now_ms, rfc3339};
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
    worker: Option<std::thread::JoinHandle<()>>,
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
            worker: None,
        }
    }

    pub fn tick(&mut self, now: Instant, log: &impl Fn(&str)) {
        if self.triggered {
            return;
        }
        if now.saturating_duration_since(self.started_at) < self.delay {
            return;
        }
        self.triggered = true;

        let cfg = Config::load_from(&self.cfg_path).unwrap_or_default();
        if !cfg.host.auto_restore_on_boot {
            return;
        }
        let Some(boot_ms) = current_boot_time_ms() else {
            return;
        };
        let last_boot_ms = read_boot_recovery(&self.daemon_dir).map(|r| r.boot_ms);
        if !should_run_boot_recovery(boot_ms, last_boot_ms, self.prev_heartbeat_ms) {
            return;
        }

        log(&format!(
            "host: reboot detected (boot_ms={boot_ms}); starting boot auto-recovery (limit={})",
            cfg.host.auto_restore_limit
        ));

        let state = self.state.clone();
        let daemon_dir = self.daemon_dir.clone();
        let stop = Arc::clone(&self.stop);
        let handle = std::thread::Builder::new()
            .name("cc-moss-boot-recovery".into())
            .spawn(move || {
                run_boot_recovery(&state, &daemon_dir, &cfg, boot_ms, &stop);
            });
        match handle {
            Ok(h) => self.worker = Some(h),
            Err(e) => log(&format!(
                "host: failed to spawn boot auto-recovery thread: {e}"
            )),
        }
    }

    pub fn join(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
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
        let notice = if failed == 0 {
            format!(
                "Host Mac reboot recovery: restored {restored}/{attempted} interrupted session(s)."
            )
        } else {
            format!(
                "Host Mac reboot recovery: restored {restored}/{attempted} interrupted session(s), {failed} failed."
            )
        };
        let _ = write_private_atomically(
            &daemon_dir.join(PENDING_BOOT_NOTICE_FILE),
            format!("{notice}\n").as_bytes(),
        );
    }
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
    let candidates = plan_with_policy(
        &rows,
        Some(&pool),
        now_ms(),
        |p: &Path| p.exists(),
        cwd_allowed,
    );
    let mut eligible: Vec<_> = candidates
        .into_iter()
        .filter(|c| c.verdict == Verdict::Restore)
        .filter(|c| {
            let cwd = Path::new(&c.slot.cwd);
            cwd.is_dir() && super::act::check_tcc_tmux_guardrail(cwd).is_ok()
        })
        .collect();
    eligible.sort_by_key(|a| std::cmp::Reverse(a.slot.last_active_at_ms));
    eligible
        .into_iter()
        .take(limit)
        .map(|c| c.slot.slot_id.clone())
        .collect()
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
}
