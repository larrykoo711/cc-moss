//! Runtime binary governance (`cc-moss runtime check|upgrade`), disk health probe,
//! and environment hygiene probe shared by CLI, 0-Token Watch patrol, and Web Console.

use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{bail, Result};
use moss_core::active_tasks;
use moss_core::command::run_with_timeout;
use moss_core::config::{Config, RuntimeConfig};
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, rfc3339, Status};
use moss_core::stale_binary::BinaryState;
use moss_core::store_dir;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::runtime_binaries::{ExpectedBinaries, RuntimeBinaryReport};
use super::setup::{self, HookStatus, SetupAgent};
use super::skills::{self, SkillState};

const PROBE_TIMEOUT: Duration = Duration::from_secs(6);
const UPGRADE_TIMEOUT: Duration = Duration::from_secs(120);
const RUNTIME_CACHE_FILE: &str = "runtime-versions-cache.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum RuntimeTarget {
    All,
    Claude,
    Agy,
}

pub enum RuntimeAction {
    Check {
        json: bool,
        refresh: bool,
    },
    Upgrade {
        target: RuntimeTarget,
        restart_idle: bool,
        dry_run: bool,
        yes: bool,
        json: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeItem {
    pub id: String,
    pub label: String,
    pub installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    /// `"ok"` | `"update_available"` | `"outdated_sessions"` | `"unlinked_sessions"` | `"missing"`
    pub status: String,
    pub status_label: String,
    pub update_available: bool,
    pub stale_sessions: usize,
    pub unlinked_sessions: usize,
    pub cron_protected_sessions: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codesign_ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskHealth {
    pub avail_gib: f64,
    pub total_gib: f64,
    pub used_pct: u8,
    /// `"ok"` | `"warn"` | `"urgent"`
    pub level: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvHygiene {
    pub claude_hooks: String,
    pub agy_hooks: String,
    pub toolkit_healthy: bool,
    pub toolkit_detail: String,
    pub t_alias_ok: bool,
    pub t_alias_detail: String,
    pub tcc_documents_ok: bool,
    pub tcc_detail: String,
    /// `"ok"` | `"warn"` | `"alert"`
    pub status: String,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuntimeVersionCache {
    pub schema: u32,
    pub checked_at: Option<String>,
    #[serde(default)]
    pub latest: HashMap<String, String>,
}

pub fn cache_path(state: &Path) -> PathBuf {
    state.join("daemon").join(RUNTIME_CACHE_FILE)
}

pub fn read_version_cache(state: &Path) -> RuntimeVersionCache {
    let path = cache_path(state);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return RuntimeVersionCache::default();
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return RuntimeVersionCache::default();
    }
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return RuntimeVersionCache::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn write_version_cache(state: &Path, cache: &RuntimeVersionCache) {
    let path = cache_path(state);
    if let Ok(bytes) = serde_json::to_vec_pretty(cache) {
        let _ = super::files::write_atomically(&path, &bytes);
    }
}

/// Pure `statvfs("/")` root disk check — zero subprocess spawns.
pub fn probe_disk_space(runtime_cfg: &RuntimeConfig) -> DiskHealth {
    probe_disk_space_at(Path::new("/"), runtime_cfg)
}

pub fn probe_disk_space_at(path: &Path, runtime_cfg: &RuntimeConfig) -> DiskHealth {
    let Some((avail_bytes, total_bytes)) = statvfs_bytes(path) else {
        return DiskHealth {
            avail_gib: 0.0,
            total_gib: 0.0,
            used_pct: 0,
            level: "ok".to_string(),
            summary: "无法读取磁盘空间".to_string(),
            hint: None,
        };
    };
    let gib = 1024.0 * 1024.0 * 1024.0;
    let avail_gib = ((avail_bytes as f64 / gib) * 10.0).round() / 10.0;
    let total_gib = ((total_bytes as f64 / gib) * 10.0).round() / 10.0;
    let used_pct = if total_bytes > 0 {
        let used = total_bytes.saturating_sub(avail_bytes);
        ((used as f64 / total_bytes as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8
    } else {
        0
    };

    let urgent_thresh = runtime_cfg.disk_urgent_gib.max(1) as f64;
    let warn_thresh = runtime_cfg.disk_warn_gib.max(runtime_cfg.disk_urgent_gib) as f64;

    if avail_gib < urgent_thresh {
        DiskHealth {
            avail_gib,
            total_gib,
            used_pct,
            level: "urgent".to_string(),
            summary: format!(
                "根分区仅剩 {avail_gib:.1} GiB（低于紧急阈值 {urgent_thresh:.0} GiB）"
            ),
            hint: Some(
                "建议立即清理 Rust target/debug、Swift .build、Docker/Homebrew 缓存或旧构建归档。"
                    .to_string(),
            ),
        }
    } else if avail_gib < warn_thresh {
        DiskHealth {
            avail_gib,
            total_gib,
            used_pct,
            level: "warn".to_string(),
            summary: format!("根分区剩余 {avail_gib:.1} GiB（低于预警阈值 {warn_thresh:.0} GiB）"),
            hint: Some("建议择机清理可再生的构建缓存与临时安装包。".to_string()),
        }
    } else {
        DiskHealth {
            avail_gib,
            total_gib,
            used_pct,
            level: "ok".to_string(),
            summary: format!(
                "根分区剩余 {avail_gib:.1} GiB / {total_gib:.0} GiB（已用 {used_pct}%）"
            ),
            hint: None,
        }
    }
}

fn statvfs_bytes(path: &Path) -> Option<(u64, u64)> {
    let cpath = CString::new(path.to_str()?).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let avail = (stat.f_bavail as u64).saturating_mul(frsize);
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    Some((avail, total))
}

/// Strictly read-only environment hygiene check (Claude/AGY hooks, `cc-moss-toolkit`,
/// `t` alias link, and macOS `~/Documents` TCC access).
pub fn probe_env_hygiene() -> EnvHygiene {
    let mut issues = Vec::new();
    let claude_hooks = match setup::hook_status() {
        Ok(HookStatus::Current) => "current".to_string(),
        Ok(HookStatus::Outdated) => {
            issues.push(
                "Claude Code 钩子已过期（运行 `cc-moss setup --reconcile --yes` 修复）".to_string(),
            );
            "outdated".to_string()
        }
        Ok(HookStatus::Incomplete(_)) => {
            issues.push(
                "Claude Code 钩子不完整（运行 `cc-moss setup --reconcile --yes` 修复）".to_string(),
            );
            "incomplete".to_string()
        }
        Ok(HookStatus::Broken { .. }) => {
            issues.push("Claude Code 钩子指向无效二进制".to_string());
            "broken".to_string()
        }
        Err(_) => "unknown".to_string(),
    };

    let agy_present = super::launch::agy_bin().is_ok()
        || moss_core::agy_hooks_json::hooks_path().is_some_and(|p| p.exists());
    let agy_hooks = if !agy_present {
        "not_installed".to_string()
    } else {
        match setup::agy_hook_status() {
            Ok(HookStatus::Current) => "current".to_string(),
            Ok(HookStatus::Outdated) => {
                issues.push(
                    "AGY 钩子已过期（运行 `cc-moss setup --reconcile --yes` 修复）".to_string(),
                );
                "outdated".to_string()
            }
            Ok(HookStatus::Incomplete(_)) => {
                issues.push("AGY 钩子不完整".to_string());
                "incomplete".to_string()
            }
            Ok(HookStatus::Broken { .. }) => {
                issues.push("AGY 钩子指向无效二进制".to_string());
                "broken".to_string()
            }
            Err(_) => "unknown".to_string(),
        }
    };

    let (toolkit_healthy, toolkit_detail) = match skills::status_all(SetupAgent::All) {
        Ok(targets) => {
            let mut need: Vec<String> = targets
                .iter()
                .filter(|t| matches!(t.state, SkillState::Missing | SkillState::Outdated))
                .map(|t| format!("{}:{}", t.skill, t.agent))
                .collect();
            need.dedup();
            if need.is_empty() {
                (true, "全部已单源同步".to_string())
            } else {
                let d = format!("待同步：{}", need.join("、"));
                issues.push(format!("内置技能 {d}"));
                (false, d)
            }
        }
        Err(_) => (true, "未检测".to_string()),
    };

    let (t_alias_ok, t_alias_detail) = match (super::alias::Place::detect(), Config::load()) {
        (Ok(place), Ok(cfg)) => {
            let rows = super::alias::rows(&place, &cfg, false);
            if let Some(t_row) = rows.iter().find(|r| r.name == "t") {
                if t_row.link == moss_core::aliases::LinkState::Ok {
                    (true, "软链正常".to_string())
                } else {
                    let d = format!("t 别名状态：{:?}", t_row.link);
                    issues.push("`t` 别名软链已失效或指向旧路径（可运行对账修复）".to_string());
                    (false, d)
                }
            } else {
                (true, "未配置".to_string())
            }
        }
        _ => (true, "未检测".to_string()),
    };

    let tcc = moss_core::moss::tcc::probe_current_home_detailed();
    let tcc_documents_ok = !matches!(
        tcc,
        Some(
            moss_core::moss::tcc::DocumentsAccessOutcome::Denied
                | moss_core::moss::tcc::DocumentsAccessOutcome::BlockedTimeout
        )
    );
    let tcc_detail = match tcc {
        Some(moss_core::moss::tcc::DocumentsAccessOutcome::Allowed) => {
            "允许访问 ~/Documents".to_string()
        }
        Some(
            outcome @ (moss_core::moss::tcc::DocumentsAccessOutcome::Denied
            | moss_core::moss::tcc::DocumentsAccessOutcome::BlockedTimeout),
        ) => {
            let self_stale = moss_core::stale_binary::inspect_pid(
                std::process::id(),
                "cc-moss",
                std::env::current_exe().ok().as_deref(),
            )
            .state
            .is_stale();
            if self_stale {
                issues.push(
                    "当前守护进程正运行已替换或已删除的旧版二进制导致 ~/Documents 访问被拒，请执行 cc-moss daemon restart（或等待守护进程自动重启）"
                        .to_string(),
                );
                "~/Documents 权限被拒".to_string()
            } else if outcome == moss_core::moss::tcc::DocumentsAccessOutcome::BlockedTimeout {
                issues.push(
                    "macOS ~/Documents 访问被系统隐私弹窗阻塞超时（请检查桌面是否有待确认的权限弹窗，或确认 cc-moss 具备完全磁盘访问权限）"
                        .to_string(),
                );
                "~/Documents 权限被弹窗阻塞".to_string()
            } else {
                issues.push(
                    "macOS ~/Documents 访问权限被拒（请在系统设置 → 隐私与安全性 → 完全磁盘访问权限确认已勾选 cc-moss，若刚升级可重启守护进程刷新 TCC 缓存）"
                        .to_string(),
                );
                "~/Documents 权限被拒".to_string()
            }
        }
        None => "不适用 / 未检测".to_string(),
    };

    let status = if !tcc_documents_ok || claude_hooks == "broken" || agy_hooks == "broken" {
        "alert".to_string()
    } else if !issues.is_empty() {
        "warn".to_string()
    } else {
        "ok".to_string()
    };

    EnvHygiene {
        claude_hooks,
        agy_hooks,
        toolkit_healthy,
        toolkit_detail,
        t_alias_ok,
        t_alias_detail,
        tcc_documents_ok,
        tcc_detail,
        status,
        issues,
    }
}

/// Probe installed runtimes (`cc-moss`, `claude`, `agy`, `tmux`), binary drift across live
/// sessions, cron-protected counts, and cached upstream latest versions.
pub fn probe_runtime_inventory(state: &Path) -> (Vec<RuntimeItem>, RuntimeBinaryReport) {
    let expected = ExpectedBinaries::detect();
    let db = state.join("registry.db");
    let slots = if db.exists() {
        Registry::open_read_only(&db)
            .ok()
            .and_then(|r| r.slots().ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let report = super::runtime_binaries::scan_slots_and_tmux(&slots, &expected);
    let cache = read_version_cache(state);
    let now = now_ms();

    let count_drift = |agent: &str| -> (usize, usize, usize) {
        let mut stale = 0usize;
        let mut unlinked = 0usize;
        let mut cron_prot = 0usize;
        let mut agy_sum = None;
        for s in &report.sessions {
            if s.agent != agent || !s.state.is_stale() {
                continue;
            }
            stale += 1;
            if s.state == BinaryState::Unlinked {
                unlinked += 1;
            }
            if let Some(slot) = slots.iter().find(|sl| sl.slot_id == s.slot_id) {
                let tasks =
                    active_tasks::detect_for_slot(slot, Status::Running, now, &[], &mut agy_sum);
                if tasks.cron > 0 {
                    cron_prot += 1;
                }
            }
        }
        (stale, unlinked, cron_prot)
    };

    let mut items = Vec::new();

    // 1. cc-moss itself
    let ccmoss_ver = env!("CARGO_PKG_VERSION").to_string();
    let ccmoss_latest = cache.latest.get("cc-moss").cloned();
    let ccmoss_upd = ccmoss_latest
        .as_deref()
        .is_some_and(|l| is_newer_version(&ccmoss_ver, l));
    items.push(RuntimeItem {
        id: "cc-moss".to_string(),
        label: "cc-moss".to_string(),
        installed: true,
        path: std::env::current_exe()
            .ok()
            .map(|p| p.display().to_string()),
        version: Some(format!("v{ccmoss_ver}")),
        latest_version: ccmoss_latest.map(|v| normalize_v(&v)),
        status: if ccmoss_upd {
            "update_available".to_string()
        } else {
            "ok".to_string()
        },
        status_label: if ccmoss_upd {
            "有新版本".to_string()
        } else {
            "最新".to_string()
        },
        update_available: ccmoss_upd,
        stale_sessions: 0,
        unlinked_sessions: 0,
        cron_protected_sessions: 0,
        codesign_ok: None,
        repair_hint: ccmoss_upd.then(|| "运行 `cc-moss update` 升级本机 cc-moss。".to_string()),
    });

    // 2–4. Probe Claude Code, Antigravity (agy), and tmux concurrently so even a
    // cold cache miss pays max(t) instead of sum(t); steady-state calls hit the
    // inode-keyed version/codesign cache in <1ms.
    let claude_drift = count_drift("claude");
    let agy_drift = count_drift("agy");
    let claude_latest = cache.latest.get("claude").map(String::as_str);
    let agy_latest = cache.latest.get("agy").map(String::as_str);
    let tmux_stale = report.stale_tmux_servers().len();
    let tmux_unlinked = report
        .tmux_servers
        .iter()
        .filter(|t| t.state == BinaryState::Unlinked)
        .count();
    let tmux_tcc_warn = report
        .tmux_servers
        .iter()
        .any(|t| t.macos_tcc_regrant_needed);
    let tmux_path = expected.tmux.as_ref().map(|p| p.display().to_string());

    let (claude_item, agy_item, tmux_ver) = std::thread::scope(|s| {
        let claude_h = s.spawn(|| {
            build_agent_runtime_item(
                "claude",
                "Claude Code",
                super::launch::claude_bin().ok(),
                expected.claude.as_deref(),
                claude_latest,
                claude_drift,
                "安装或修复：运行 `curl -fsSL https://claude.ai/install.sh | bash` 或确认 `~/.local/bin/claude` 在 PATH 中。",
            )
        });
        let agy_h = s.spawn(|| {
            build_agent_runtime_item(
                "agy",
                "Antigravity (agy)",
                super::launch::agy_bin().ok(),
                expected.agy.as_deref(),
                agy_latest,
                agy_drift,
                "安装或修复：运行 `brew install --cask antigravity-cli` 并确认 `agy` 在 PATH 中。",
            )
        });
        let tmux_h = s.spawn(|| {
            tmux_path
                .as_deref()
                .and_then(|p| probe_cli_version(p, "-V"))
        });
        (
            claude_h.join().expect("claude probe thread"),
            agy_h.join().expect("agy probe thread"),
            tmux_h.join().expect("tmux probe thread"),
        )
    });

    items.push(claude_item);
    items.push(agy_item);
    let (tmux_status, tmux_label, tmux_hint) = if tmux_path.is_none() {
        (
            "missing",
            "未安装",
            Some("安装：运行 `brew install tmux`（cc-moss 需要 tmux 托管持久会话）。".to_string()),
        )
    } else if tmux_unlinked > 0 {
        (
            "unlinked_sessions",
            "服务端已删除",
            Some(
                if tmux_tcc_warn {
                    "tmux 服务端运行在已删除的 Homebrew Cellar 路径，重启后需在系统设置重新勾选 tmux 完全磁盘访问权限。"
                } else {
                    "tmux 服务端运行已删除二进制，建议在空闲窗口重启 tmux 服务端。"
                }
                .to_string(),
            ),
        )
    } else if tmux_stale > 0 {
        (
            "outdated_sessions",
            "服务端旧版",
            Some("tmux 已升级，现有服务端仍在旧版本路径运行。".to_string()),
        )
    } else {
        ("ok", "正常", None)
    };
    items.push(RuntimeItem {
        id: "tmux".to_string(),
        label: "tmux".to_string(),
        installed: tmux_path.is_some(),
        path: tmux_path,
        version: tmux_ver,
        latest_version: None,
        status: tmux_status.to_string(),
        status_label: tmux_label.to_string(),
        update_available: false,
        stale_sessions: tmux_stale,
        unlinked_sessions: tmux_unlinked,
        cron_protected_sessions: 0,
        codesign_ok: None,
        repair_hint: tmux_hint,
    });

    (items, report)
}

fn build_agent_runtime_item(
    id: &str,
    label: &str,
    bin_path: Option<String>,
    resolved: Option<&Path>,
    cached_latest: Option<&str>,
    drift: (usize, usize, usize),
    missing_hint: &str,
) -> RuntimeItem {
    let (stale_sessions, unlinked_sessions, cron_protected_sessions) = drift;
    let installed = bin_path.is_some();
    let version = bin_path
        .as_deref()
        .and_then(|p| probe_cli_version(p, "--version"));
    let codesign_ok = resolved.and_then(verify_codesign_macos);
    let update_available = match (version.as_deref(), cached_latest) {
        (Some(cur), Some(lat)) => is_newer_version(cur, lat),
        _ => false,
    };

    let (status, status_label, repair_hint) = if !installed {
        ("missing", "未安装", Some(missing_hint.to_string()))
    } else if unlinked_sessions > 0 {
        (
            "unlinked_sessions",
            "存在已删除会话",
            Some(format!(
                "{unlinked_sessions} 个会话运行已删除二进制（{cron_protected_sessions} 个含内存 cron 受保护）；空闲会话会自动安全重启，含 cron 会话请确认后点名重启。"
            )),
        )
    } else if update_available {
        (
            "update_available",
            "有新版本",
            Some(format!(
                "可运行 `cc-moss runtime upgrade {id} --restart-idle` 或在 Slack 发送 `%runtime-upgrade {id}`。"
            )),
        )
    } else if stale_sessions > 0 {
        (
            "outdated_sessions",
            "有旧版会话",
            Some(format!(
                "{stale_sessions} 个会话仍在跑旧版二进制，可在空闲窗口执行 `cc-moss restart --stale-binary`。"
            )),
        )
    } else {
        ("ok", "正常", None)
    };

    RuntimeItem {
        id: id.to_string(),
        label: label.to_string(),
        installed,
        path: resolved.map(|p| p.display().to_string()).or(bin_path),
        version,
        latest_version: cached_latest.map(normalize_v),
        status: status.to_string(),
        status_label: status_label.to_string(),
        update_available,
        stale_sessions,
        unlinked_sessions,
        cron_protected_sessions,
        codesign_ok,
        repair_hint,
    }
}

fn normalize_v(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with('v') || t.starts_with('V') {
        t.to_string()
    } else {
        format!("v{t}")
    }
}

fn extract_semver_token(raw: &str) -> Option<String> {
    for tok in raw.split_whitespace() {
        let clean =
            tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-'));
        let bare = clean.strip_prefix('v').unwrap_or(clean);
        if bare.chars().next().is_some_and(|c| c.is_ascii_digit()) && bare.contains('.') {
            return Some(bare.to_string());
        }
    }
    None
}

fn parse_semver_nums(raw: &str) -> Option<(Vec<u64>, Option<String>)> {
    let tok = extract_semver_token(raw)?;
    let (core, pre) = match tok.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string())),
        None => (tok.as_str(), None),
    };
    let nums: Option<Vec<u64>> = core.split('.').map(|s| s.parse::<u64>().ok()).collect();
    Some((nums?, pre))
}

/// Returns `true` strictly when `latest` is a newer semver than `current`.
/// Avoids false-positive update alerts when a self-updating CLI (e.g. `agy` v1.5.28)
/// is ahead of its Homebrew cask metadata (e.g. v1.5.26).
pub(super) fn is_newer_version(current: &str, latest: &str) -> bool {
    if versions_equal(current, latest) {
        return false;
    }
    if let (Some((c_nums, c_pre)), Some((l_nums, l_pre))) =
        (parse_semver_nums(current), parse_semver_nums(latest))
    {
        let max_len = c_nums.len().max(l_nums.len());
        for i in 0..max_len {
            let cv = c_nums.get(i).copied().unwrap_or(0);
            let lv = l_nums.get(i).copied().unwrap_or(0);
            if lv != cv {
                return lv > cv;
            }
        }
        return match (c_pre, l_pre) {
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(cp), Some(lp)) => lp > cp,
            (None, None) => false,
        };
    }
    false
}

fn versions_equal(a: &str, b: &str) -> bool {
    match (extract_semver_token(a), extract_semver_token(b)) {
        (Some(va), Some(vb)) => va == vb,
        _ => a.trim().trim_start_matches('v') == b.trim().trim_start_matches('v'),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BinaryProbeKey {
    canonical_path: PathBuf,
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
    arg: String,
}

fn binary_probe_key(path: &Path, arg: &str) -> Option<BinaryProbeKey> {
    let canonical_path = std::fs::canonicalize(path).ok()?;
    let meta = std::fs::metadata(&canonical_path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(BinaryProbeKey {
        canonical_path,
        dev: meta.dev(),
        ino: meta.ino(),
        len: meta.len(),
        mtime: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        arg: arg.to_string(),
    })
}

fn version_probe_cache() -> &'static Mutex<HashMap<BinaryProbeKey, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<BinaryProbeKey, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn codesign_probe_cache() -> &'static Mutex<HashMap<BinaryProbeKey, Option<bool>>> {
    static CACHE: OnceLock<Mutex<HashMap<BinaryProbeKey, Option<bool>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn probe_cli_version(bin: &str, arg: &str) -> Option<String> {
    let key = binary_probe_key(Path::new(bin), arg);
    if let Some(ref k) = key {
        if let Some(cached) = version_probe_cache()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(k)
            .cloned()
        {
            return cached;
        }
    }
    let mut cmd = Command::new(bin);
    cmd.arg(arg);
    let result = run_with_timeout(&mut cmd, PROBE_TIMEOUT)
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| {
            let text = String::from_utf8_lossy(&out.stdout);
            let line = text.lines().next()?.trim();
            extract_semver_token(line)
                .map(|v| format!("v{v}"))
                .or_else(|| (!line.is_empty()).then(|| line.chars().take(48).collect()))
        });
    if let Some(k) = key {
        // Only cache successful version parses so transient startup timeouts can recover on next check.
        if result.is_some() {
            let mut map = version_probe_cache()
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if map.len() > 64 {
                map.clear();
            }
            map.insert(k, result.clone());
        }
    }
    result
}

fn verify_codesign_macos(path: &Path) -> Option<bool> {
    if !cfg!(target_os = "macos") || !path.is_file() {
        return None;
    }
    let key = binary_probe_key(path, "codesign");
    if let Some(ref k) = key {
        if let Some(cached) = codesign_probe_cache()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(k)
            .copied()
        {
            return cached;
        }
    }
    let mut cmd = Command::new("/usr/bin/codesign");
    cmd.args(["--verify", "--strict"]).arg(path);
    let result = run_with_timeout(&mut cmd, Duration::from_secs(4))
        .ok()
        .map(|o| o.status.success());
    if let Some(k) = key {
        if result.is_some() {
            let mut map = codesign_probe_cache()
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if map.len() > 64 {
                map.clear();
            }
            map.insert(k, result);
        }
    }
    result
}

/// Read-only upstream latest-version probe for `claude` (npm registry / brew) and `agy` (brew cask)
/// cached under `<state>/daemon/runtime-versions-cache.json`.
pub fn refresh_upstream_version_cache(state: &Path) -> RuntimeVersionCache {
    let mut cache = read_version_cache(state);
    cache.schema = 1;
    cache.checked_at = Some(rfc3339(now_ms()));

    // Check npm registry for `@anthropic-ai/claude-code` latest version (fast, read-only, 5s timeout).
    let mut npm_cmd = Command::new("curl");
    npm_cmd.args([
        "-fsSL",
        "--max-time",
        "5",
        "https://registry.npmjs.org/@anthropic-ai/claude-code/latest",
    ]);
    if let Ok(out) = run_with_timeout(&mut npm_cmd, Duration::from_secs(6)) {
        if out.status.success() {
            if let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) {
                if let Some(ver) = val.get("version").and_then(|v| v.as_str()) {
                    if !ver.trim().is_empty() {
                        cache
                            .latest
                            .insert("claude".to_string(), ver.trim().to_string());
                    }
                }
            }
        }
    }

    // Check Homebrew cask version for `antigravity-cli` if brew is installed (read-only).
    let mut brew_cmd = Command::new("brew");
    brew_cmd.args(["info", "--cask", "--json=v2", "antigravity-cli"]);
    if let Ok(out) = run_with_timeout(&mut brew_cmd, Duration::from_secs(6)) {
        if out.status.success() {
            if let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) {
                if let Some(ver) = val
                    .get("casks")
                    .and_then(|c| c.as_array())
                    .and_then(|a| a.first())
                    .and_then(|c| c.get("version"))
                    .and_then(|v| v.as_str())
                {
                    let base = ver.split(',').next().unwrap_or(ver).trim();
                    if !base.is_empty() {
                        cache.latest.insert("agy".to_string(), base.to_string());
                    }
                }
            }
        }
    }

    write_version_cache(state, &cache);
    cache
}

/// Execute `cc-moss runtime {check,upgrade}`.
pub fn run_cli(action: RuntimeAction) -> Result<()> {
    let state = store_dir::state_dir();
    let cfg = Config::load().unwrap_or_default();
    match action {
        RuntimeAction::Check {
            json: as_json,
            refresh,
        } => {
            if refresh {
                let _ = refresh_upstream_version_cache(&state);
            }
            let (runtimes, _report) = probe_runtime_inventory(&state);
            let disk = probe_disk_space(&cfg.runtime);
            let hygiene = probe_env_hygiene();
            let cache = read_version_cache(&state);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "checked_at": cache.checked_at,
                        "auto_upgrade": cfg.runtime.auto_upgrade.as_str(),
                        "maintenance_window": cfg.runtime.maintenance_window,
                        "runtimes": runtimes,
                        "disk": disk,
                        "hygiene": hygiene,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!("Runtime & Environment Status", "运行环境与版本状态")
                );
                for item in &runtimes {
                    let ver = item.version.as_deref().unwrap_or("missing");
                    let latest = item
                        .latest_version
                        .as_deref()
                        .map(|l| format!(" (latest {l})"))
                        .unwrap_or_default();
                    println!(
                        "  {:18} [{}] {}{}",
                        item.label, item.status_label, ver, latest
                    );
                    if let Some(ref hint) = item.repair_hint {
                        println!("      → {hint}");
                    }
                }
                println!("  {:18} [{}] {}", "Disk", disk.level, disk.summary);
                println!(
                    "  {:18} [{}] hooks=claude:{}/agy:{} toolkit={} t_alias={} tcc={}",
                    "Env Hygiene",
                    hygiene.status,
                    hygiene.claude_hooks,
                    hygiene.agy_hooks,
                    hygiene.toolkit_healthy,
                    hygiene.t_alias_ok,
                    hygiene.tcc_documents_ok
                );
            }
            Ok(())
        }
        RuntimeAction::Upgrade {
            target,
            restart_idle,
            dry_run,
            yes,
            json: as_json,
        } => {
            super::skills::refuse_untrusted_skill_write()?;
            if as_json && !yes && !dry_run {
                bail!("`cc-moss runtime upgrade --json` requires --yes or --dry-run");
            }
            let targets: Vec<&'static str> = match target {
                RuntimeTarget::All => vec!["claude", "agy"],
                RuntimeTarget::Claude => vec!["claude"],
                RuntimeTarget::Agy => vec!["agy"],
            };
            let mut results = Vec::new();
            for name in targets {
                results.push(upgrade_one_runtime(name, dry_run, yes));
            }
            let mut restart_note = None;
            if restart_idle && !dry_run {
                let any_ok = results
                    .iter()
                    .any(|r| r.status == "upgraded" || r.status == "up_to_date");
                if any_ok {
                    if let Ok(exe) = std::env::current_exe() {
                        let mut cmd = Command::new(exe);
                        cmd.args(["restart", "--stale-binary", "--json"]);
                        if let Ok(out) = run_with_timeout(&mut cmd, Duration::from_secs(60)) {
                            restart_note =
                                Some(String::from_utf8_lossy(&out.stdout).trim().to_string());
                        }
                    }
                }
            }
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "dry_run": dry_run,
                        "restart_idle": restart_idle,
                        "results": results,
                        "restart_output": restart_note,
                    }))?
                );
            } else {
                for r in &results {
                    println!("[{}] {} — {}", r.runtime, r.status, r.message);
                }
            }
            Ok(())
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RuntimeUpgradeOutcome {
    pub runtime: String,
    pub status: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codesign_ok: Option<bool>,
}

pub fn upgrade_one_runtime(runtime: &str, dry_run: bool, _yes: bool) -> RuntimeUpgradeOutcome {
    let bin = match runtime {
        "claude" => super::launch::claude_bin().ok(),
        "agy" => super::launch::agy_bin().ok(),
        _ => None,
    };
    let Some(bin_path) = bin else {
        return RuntimeUpgradeOutcome {
            runtime: runtime.to_string(),
            status: "missing".to_string(),
            message: format!("未检测到 `{runtime}`，请先安装后再升级。"),
            before_version: None,
            after_version: None,
            codesign_ok: None,
        };
    };
    let before_version = probe_cli_version(&bin_path, "--version");
    if dry_run {
        return RuntimeUpgradeOutcome {
            runtime: runtime.to_string(),
            status: "planned".to_string(),
            message: format!("演练模式：将执行 `{runtime} update` 并校验 codesign 与版本号。"),
            before_version,
            after_version: None,
            codesign_ok: None,
        };
    }

    let mut cmd = Command::new(&bin_path);
    cmd.arg("update");
    match run_with_timeout(&mut cmd, UPGRADE_TIMEOUT) {
        Ok(out) if out.status.success() => {
            let after_version = probe_cli_version(&bin_path, "--version");
            let resolved =
                moss_core::stale_binary::resolve_current_executable(Path::new(&bin_path));
            let codesign_ok = resolved.as_deref().and_then(verify_codesign_macos);
            if codesign_ok == Some(false) {
                return RuntimeUpgradeOutcome {
                    runtime: runtime.to_string(),
                    status: "codesign_failed".to_string(),
                    message: format!("`{runtime}` 更新后 codesign 校验失败，已中止自动重启会话。"),
                    before_version,
                    after_version,
                    codesign_ok,
                };
            }
            let status = if before_version == after_version {
                "up_to_date"
            } else {
                "upgraded"
            };
            RuntimeUpgradeOutcome {
                runtime: runtime.to_string(),
                status: status.to_string(),
                message: format!(
                    "{runtime}: {} → {}",
                    before_version.as_deref().unwrap_or("?"),
                    after_version.as_deref().unwrap_or("?")
                ),
                before_version,
                after_version,
                codesign_ok,
            }
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            RuntimeUpgradeOutcome {
                runtime: runtime.to_string(),
                status: "failed".to_string(),
                message: if err.is_empty() {
                    format!("`{runtime} update` 退出码非零")
                } else {
                    format!("`{runtime} update` 失败：{err}")
                },
                before_version,
                after_version: None,
                codesign_ok: None,
            }
        }
        Err(e) => RuntimeUpgradeOutcome {
            runtime: runtime.to_string(),
            status: "failed".to_string(),
            message: format!("执行 `{runtime} update` 异常：{e:?}"),
            before_version,
            after_version: None,
            codesign_ok: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_probe_reports_positive_total_and_classifies_thresholds() {
        let cfg = RuntimeConfig {
            disk_warn_gib: 15,
            disk_urgent_gib: 8,
            ..RuntimeConfig::default()
        };
        let d = probe_disk_space(&cfg);
        assert!(d.total_gib > 0.0, "expected positive root disk size: {d:?}");
        assert!(matches!(d.level.as_str(), "ok" | "warn" | "urgent"));

        // Extreme high thresholds must force urgent classification deterministically.
        let strict = RuntimeConfig {
            disk_warn_gib: 1_000_000,
            disk_urgent_gib: 500_000,
            ..RuntimeConfig::default()
        };
        let d2 = probe_disk_space(&strict);
        assert_eq!(d2.level, "urgent");
        assert!(d2.hint.is_some());
    }

    #[test]
    fn semver_extraction_and_comparison_ignore_prefixes_and_labels() {
        assert_eq!(
            extract_semver_token("2.1.346 (Claude Code)"),
            Some("2.1.346".into())
        );
        assert_eq!(extract_semver_token("tmux 3.5a"), Some("3.5a".into()));
        assert!(versions_equal("v2.1.346", "2.1.346"));
        assert!(!versions_equal("v1.5.28", "1.5.30"));
        assert!(is_newer_version("v1.5.28", "v1.5.30"));
        assert!(!is_newer_version("v1.5.28", "v1.5.26"));
        assert!(!is_newer_version("v2.1.346", "2.1.346"));
    }

    #[test]
    fn probe_cli_version_caches_by_inode_and_invalidates_on_replacement() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("fake-cli");
        let count_file = dir.path().join("calls.txt");
        let write_script = |path: &Path, ver: &str| {
            let body = format!(
                "#!/bin/sh\necho x >> \"{}\"\necho \"fake {ver}\"\n",
                count_file.display()
            );
            std::fs::write(path, body).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };

        write_script(&bin, "1.0.0");
        assert_eq!(
            probe_cli_version(bin.to_str().unwrap(), "--version").as_deref(),
            Some("v1.0.0")
        );
        // Second call hits the inode cache -> subprocess NOT invoked again.
        assert_eq!(
            probe_cli_version(bin.to_str().unwrap(), "--version").as_deref(),
            Some("v1.0.0")
        );
        let calls_after_hit = std::fs::read_to_string(&count_file)
            .unwrap()
            .lines()
            .count();
        assert_eq!(
            calls_after_hit, 1,
            "expected 1 subprocess call, got {calls_after_hit}"
        );

        // Atomic replacement creates a new inode -> cache invalidates immediately.
        let staging = dir.path().join("fake-cli.new");
        write_script(&staging, "2.0.0");
        std::fs::rename(&staging, &bin).unwrap();
        assert_eq!(
            probe_cli_version(bin.to_str().unwrap(), "--version").as_deref(),
            Some("v2.0.0")
        );
        let calls_after_replace = std::fs::read_to_string(&count_file)
            .unwrap()
            .lines()
            .count();
        assert_eq!(
            calls_after_replace, 2,
            "expected cache invalidation on inode change"
        );
    }
}
