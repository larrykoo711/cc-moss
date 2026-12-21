//! `cc-moss agy …` (quota sensing, statusline tap, account migration) and
//! `cc-moss model set` (switching an agy session's model through its picker).
//!
//! The policy lives in [`moss_core::agy_quota`] as pure functions; this file
//! is the thin IO around it: reading the registry and panes, typing into
//! idle sessions, restarting them, and telling the Owner in plain words.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::agy_quota::{
    self as q, AgyAction, AgyQuotaSnapshot, AlertKind, ExhaustionHit, ExhaustionStore,
    FailoverEvent, FailoverRecord, FailoverStore, Family, HibernateTransition, LoginState,
    ManagedAgySession, MigrationStore, PolicyInput, PolicyNote, QuotaHibernationState,
    StatuslineChain, SwitchKind, TapStatus,
};
use moss_core::config::Config;
use moss_core::host::{
    AnyHostBackend, HostBackend, HostCaptureOptions, SendTextMode, SendTextOptions,
};
use moss_core::moss::{inbox as moss_inbox, reply as moss_reply};
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::store_dir;
use serde_json::{json, Value};

const PANE_TIMEOUT: Duration = Duration::from_secs(5);
const CHAIN_TIMEOUT: Duration = Duration::from_secs(2);
const STDIN_WAIT: Duration = Duration::from_millis(800);
const PROBE_WAIT: Duration = Duration::from_secs(15);
const FAST_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const PROBE_AUTO_EVERY_MS: i64 = 20 * 60_000;
const PROBE_HIBERNATE_EVERY_MS: i64 = 5 * 60_000;
const PROBE_MANUAL_COOLDOWN_MS: i64 = 10_000;
const MIGRATE_VERIFY: Duration = Duration::from_secs(60);
const MAX_ACTIONS_PER_PASS: usize = 3;

// ---------------------------------------------------------------- the tap

/// `cc-moss agy statusline-tap [--probe]`: record what agy shows, then hand
/// the same bytes to the statusline command that was there before. Never
/// fails, never waits long, always exits 0.
pub fn statusline_tap(probe: bool) -> ExitCode {
    let _ = std::panic::catch_unwind(|| tap_inner(probe));
    let _ = std::io::stdout().flush();
    ExitCode::SUCCESS
}

/// Read stdin until EOF, a complete JSON value, the cap, or a short deadline
/// (agy may keep the pipe open).
fn read_stdin_bounded() -> Vec<u8> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match stdin.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(chunk[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let deadline = Instant::now() + STDIN_WAIT;
    let mut buf = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(part) => {
                buf.extend_from_slice(&part);
                if buf.len() >= q::STDIN_CAP {
                    buf.truncate(q::STDIN_CAP);
                    break;
                }
                if serde_json::from_slice::<serde::de::IgnoredAny>(&buf).is_ok() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    buf
}

fn tap_inner(probe: bool) {
    let buf = read_stdin_bounded();
    let state = store_dir::state_dir();
    let now = now_ms();
    if state.is_absolute() {
        if let Some(mut rec) = q::normalize_payload(&buf, now) {
            rec.probe = probe;
            if probe {
                let _ = q::save_json(&q::probe_path(&state), &rec);
            } else {
                // SAFETY: getppid has no preconditions.
                let ppid = unsafe { libc::getppid() } as u32;
                let stem = q::telemetry_stem(&rec, ppid);
                let _ = q::write_telemetry(&state, &stem, &rec);
            }
        }
        if now % 97 == 0 {
            q::prune_telemetry(&state);
        }
    }
    if probe || !state.is_absolute() {
        return;
    }
    let chain: StatuslineChain = q::load_json(&q::chain_path(&state));
    if let Some(cmd) = chain
        .previous_command
        .filter(|c| !c.trim().is_empty() && !q::is_tap_command(c))
    {
        if let Some(out) = run_chained(&cmd, &buf, CHAIN_TIMEOUT) {
            let mut stdout = std::io::stdout().lock();
            let _ = stdout.write_all(&out);
        }
    }
}

/// Run `cmd` through `sh -c` with `input` on stdin; its stdout, or `None` on
/// a spawn failure. Killed (with its process group) after `timeout`.
pub(crate) fn run_chained(cmd: &str, input: &[u8], timeout: Duration) -> Option<Vec<u8>> {
    use std::os::unix::process::CommandExt;
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let collected = Arc::new(Mutex::new(Vec::new()));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Some(mut stdout) = child.stdout.take() {
        let collected = Arc::clone(&collected);
        let done = Arc::clone(&done);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut c = collected.lock().unwrap_or_else(|e| e.into_inner());
                        if c.len() < 64 * 1024 {
                            c.extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            done.store(true, std::sync::atomic::Ordering::SeqCst);
        });
    } else {
        done.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                // SAFETY: negative pid targets the child's own process group.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let settle = Instant::now() + Duration::from_millis(100);
    while !done.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < settle {
        std::thread::sleep(Duration::from_millis(2));
    }
    let out = collected.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Some(out)
}

// ---------------------------------------------------------------- installer

/// agy's data dir: `[agy] config_dir` when set (the daemon starts without the
/// shell's `GEMINI_CONFIG_DIR`), else the usual place.
pub(crate) fn agy_data_dir(cfg: &Config) -> Option<PathBuf> {
    cfg.agy
        .config_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| {
            let d = d
                .strip_prefix("~/")
                .and_then(|rest| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest)))
                .unwrap_or_else(|| PathBuf::from(d));
            d.join("antigravity-cli")
        })
        .or_else(moss_core::agent::agy::data_dir)
}

fn read_settings(path: &Path) -> Result<Option<(String, Value)>> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let doc: Value = serde_json::from_str(&text)
                .with_context(|| format!("{} is not valid JSON", path.display()))?;
            Ok(Some((text, doc)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
    }
}

fn backup_settings(path: &Path, text: &str, now: i64) -> Result<PathBuf> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".into());
    let backup = path.with_file_name(format!("{name}.cc-moss-bak-{now}"));
    moss_core::fs_atomic::write_atomic_private(&backup, text.as_bytes())
        .with_context(|| format!("write {}", backup.display()))?;
    Ok(backup)
}

#[derive(Debug)]
pub(crate) struct InstallOutcome {
    pub changed: bool,
    pub previous: Option<String>,
    pub backup: Option<PathBuf>,
}

/// Install the tap into `<data_dir>/settings.json`, chaining what was there.
pub(crate) fn install_tap(
    data_dir: &Path,
    state: &Path,
    exe: &str,
    now: i64,
) -> Result<InstallOutcome> {
    let path = q::agy_settings_path(data_dir);
    let (text, doc) = read_settings(&path)?.unwrap_or_else(|| (String::new(), json!({})));
    let (new_doc, previous) = q::install_statusline(&doc, &q::tap_command(exe))?;
    let chain_path = q::chain_path(state);
    if previous.is_some() || !chain_path.exists() {
        q::save_json(
            &chain_path,
            &StatuslineChain {
                previous_command: previous.clone(),
                installed_at_ms: Some(now),
            },
        )
        .context("write the statusline chain")?;
    }
    if new_doc == doc && !text.is_empty() {
        return Ok(InstallOutcome {
            changed: false,
            previous,
            backup: None,
        });
    }
    let backup = if text.is_empty() {
        None
    } else {
        Some(backup_settings(&path, &text, now)?)
    };
    moss_core::fs_atomic::write_atomic_private(
        &path,
        moss_core::settings_json::to_claude_string(&new_doc).as_bytes(),
    )
    .with_context(|| format!("write {}", path.display()))?;
    Ok(InstallOutcome {
        changed: true,
        previous,
        backup,
    })
}

/// Take the tap out, putting the previous command back. `true` if changed.
pub(crate) fn uninstall_tap(data_dir: &Path, state: &Path, now: i64) -> Result<bool> {
    let path = q::agy_settings_path(data_dir);
    let Some((text, doc)) = read_settings(&path)? else {
        return Ok(false);
    };
    let chain: StatuslineChain = q::load_json(&q::chain_path(state));
    let new_doc = q::uninstall_statusline(&doc, chain.previous_command.as_deref())?;
    if new_doc == doc {
        return Ok(false);
    }
    backup_settings(&path, &text, now)?;
    moss_core::fs_atomic::write_atomic_private(
        &path,
        moss_core::settings_json::to_claude_string(&new_doc).as_bytes(),
    )
    .with_context(|| format!("write {}", path.display()))?;
    let _ = std::fs::remove_file(q::chain_path(state));
    Ok(true)
}

/// Whether the tap is in agy's settings (and its chain resolves).
pub(crate) fn tap_status(state: &Path, cfg: &Config) -> TapStatus {
    let Some(data) = agy_data_dir(cfg) else {
        return TapStatus::Missing;
    };
    let chain: StatuslineChain = q::load_json(&q::chain_path(state));
    q::tap_status(&q::agy_settings_path(&data), &chain)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatuslineAction {
    Install,
    Uninstall,
    Status,
}

/// `cc-moss agy statusline install|uninstall|status`.
pub fn statusline_cli(action: StatuslineAction, json_out: bool) -> Result<()> {
    let state = store_dir::state_dir();
    let cfg = Config::load().unwrap_or_default();
    let data = agy_data_dir(&cfg).context("HOME is not set; cannot find agy's settings")?;
    let path = q::agy_settings_path(&data);
    let now = now_ms();
    match action {
        StatuslineAction::Install => {
            let exe = super::setup::hook_exe()?;
            let out = install_tap(&data, &state, &exe, now)?;
            if json_out {
                println!(
                    "{}",
                    json!({
                        "schema": 1,
                        "changed": out.changed,
                        "chained": out.previous.is_some(),
                        "settings": path,
                        "backup": out.backup,
                    })
                );
            } else if out.changed {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Installed the cc-moss quota tap in {}; agy's own statusline still shows as before. New and redrawn agy sessions report their quota.",
                            path.display()
                        ),
                        format!(
                            "已在 {} 装好 cc-moss 额度探针；agy 原来的状态栏照常显示。新开或刷新的 agy 会话会自动上报额度。",
                            path.display()
                        )
                    )
                );
                if let Some(b) = out.backup {
                    println!("{} {}", tr!("Backup:", "备份："), b.display());
                }
            } else {
                println!(
                    "{}",
                    tr!(
                        "The cc-moss quota tap is already installed.",
                        "cc-moss 额度探针已经装好了。"
                    )
                );
            }
        }
        StatuslineAction::Uninstall => {
            let changed = uninstall_tap(&data, &state, now)?;
            if json_out {
                println!("{}", json!({ "schema": 1, "changed": changed }));
            } else if changed {
                println!(
                    "{}",
                    tr!(
                        "Removed the cc-moss quota tap; agy's previous statusline is back.",
                        "已移除 cc-moss 额度探针，agy 原来的状态栏已恢复。"
                    )
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        "The cc-moss quota tap is not installed; nothing to remove.",
                        "没有装 cc-moss 额度探针，不用移除。"
                    )
                );
            }
        }
        StatuslineAction::Status => {
            let status = tap_status(&state, &cfg);
            let chain: StatuslineChain = q::load_json(&q::chain_path(&state));
            if json_out {
                println!(
                    "{}",
                    json!({
                        "schema": 1,
                        "status": status.as_str(),
                        "chained": chain.previous_command.is_some(),
                        "settings": path,
                    })
                );
            } else {
                println!(
                    "{}",
                    match status {
                        TapStatus::Installed => tr!(
                            "Quota tap: installed.",
                            "额度探针：已安装。"
                        ),
                        TapStatus::ChainBroken => tr!(
                            "Quota tap: installed, but the previous statusline command it forwards to is gone.",
                            "额度探针：已安装，但它转发的原状态栏命令不见了。"
                        ),
                        TapStatus::Missing => tr!(
                            "Quota tap: not installed (run `cc-moss agy statusline install`).",
                            "额度探针：未安装（运行 `cc-moss agy statusline install`）。"
                        ),
                    }
                );
            }
        }
    }
    Ok(())
}

/// The setup step for the tap, as a reviewable file change. Only when agy
/// has a data dir (it has been run) and, for uninstall, the tap is there.
pub(super) fn setup_change(uninstall: bool, dry_run: bool) -> Result<Option<super::files::Change>> {
    let cfg = Config::load().unwrap_or_default();
    let Some(data) = agy_data_dir(&cfg) else {
        return Ok(None);
    };
    if !data.is_dir() {
        return Ok(None);
    }
    let path = q::agy_settings_path(&data);
    let existing = read_settings(&path)?;
    let doc = existing
        .as_ref()
        .map(|(_, d)| d.clone())
        .unwrap_or_else(|| json!({}));
    let state = store_dir::state_dir();
    let new_doc = if uninstall {
        if existing.is_none() {
            return Ok(None);
        }
        let chain: StatuslineChain = q::load_json(&q::chain_path(&state));
        q::uninstall_statusline(&doc, chain.previous_command.as_deref())?
    } else {
        let exe = super::setup::hook_exe()?;
        let (new_doc, previous) = q::install_statusline(&doc, &q::tap_command(&exe))?;
        if !dry_run && (previous.is_some() || !q::chain_path(&state).exists()) {
            q::save_json(
                &q::chain_path(&state),
                &StatuslineChain {
                    previous_command: previous,
                    installed_at_ms: Some(now_ms()),
                },
            )?;
        }
        new_doc
    };
    if new_doc == doc && existing.is_some() {
        return Ok(None);
    }
    Ok(Some(super::files::Change {
        original: existing.map(|(t, _)| t),
        new_text: moss_core::settings_json::to_claude_string(&new_doc),
        remove: super::files::Removal::No,
        link: None,
        done: if uninstall {
            tr!(
                format!("Removed the cc-moss quota tap from {}.", path.display()),
                format!("已从 {} 移除 cc-moss 额度探针。", path.display())
            )
        } else {
            tr!(
                format!(
                    "Installed the cc-moss quota tap in {} (agy's own statusline still shows).",
                    path.display()
                ),
                format!(
                    "已在 {} 装好 cc-moss 额度探针（agy 原来的状态栏照常显示）。",
                    path.display()
                )
            )
        },
        path,
    }))
}

// ---------------------------------------------------------------- gathering

/// A running agy session with its pane, as seen right now.
pub(crate) struct LiveAgy {
    pub slot: Slot,
    pub managed: ManagedAgySession,
    pub screen: Option<String>,
}

fn open_registry(state: &Path) -> Option<Registry> {
    let db = state.join("registry.db");
    if !db.exists() {
        return None;
    }
    Registry::open_read_only(&db).ok()
}

fn capture(slot: &Slot) -> Option<String> {
    let handle = slot.resolved_host_handle()?;
    let backend = AnyHostBackend::for_handle(&handle, PANE_TIMEOUT).ok()?;
    backend
        .capture(
            &handle,
            HostCaptureOptions {
                escape_sequences: true,
                tail_lines: Some(80),
            },
        )
        .ok()
}

/// Every running agy session cc-moss manages (with its pane when asked).
pub(crate) fn live_agy_sessions(state: &Path, cfg: &Config, with_panes: bool) -> Vec<LiveAgy> {
    let Some(registry) = open_registry(state) else {
        return Vec::new();
    };
    let Ok(slots) = registry.slots() else {
        return Vec::new();
    };
    let data_dir = agy_data_dir(cfg);
    let now = now_ms();
    let mut summaries = None;
    let mut out = Vec::new();
    for slot in slots {
        if slot.agent != "agy" || slot.is_archived() {
            continue;
        }
        if crate::reconcile::slot_effective_status(&slot) != Status::Running {
            continue;
        }
        let cron = moss_core::active_tasks::detect_for_slot(
            &slot,
            Status::Running,
            now,
            &[],
            &mut summaries,
        )
        .cron;
        let screen = if with_panes { capture(&slot) } else { None };
        let mut session_ids = slot.session_ids.clone();
        if !slot.session_id.is_empty() && !session_ids.contains(&slot.session_id) {
            session_ids.push(slot.session_id.clone());
        }
        let busy =
            super::provider::in_turn(&slot) || screen.as_deref().is_some_and(moss_reply::working);
        let fallback_email = data_dir.as_deref().and_then(|d| {
            let started_ms = slot
                .pid_start
                .as_deref()
                .and_then(|s| q::parse_ps_lstart_ms(s, 0))?;
            q::email_for_process_start(d, started_ms)
        });
        let managed = ManagedAgySession {
            slot_id: slot.slot_id.clone(),
            name: super::restore::display_name(&slot),
            session_ids,
            running: true,
            is_moss: slot.is_moss(),
            busy,
            cron,
            source: slot.backend.as_str().to_string(),
            pane_model: screen.as_deref().and_then(q::parse_pane_model),
            fallback_email,
        };
        out.push(LiveAgy {
            slot,
            managed,
            screen,
        });
    }
    out
}

use super::install::AgyCredentialStatus;

fn resolve_active_login_with_status(
    state: &Path,
    data_dir: Option<&Path>,
    cred_status: AgyCredentialStatus,
    now: i64,
) -> Option<q::LoginObs> {
    if cred_status == AgyCredentialStatus::Absent {
        return None;
    }
    let stored_login: LoginState = if cred_status == AgyCredentialStatus::KeychainUnreadable {
        let s: LoginState = q::load_json(&q::login_state_path(state));
        if s.logged_out {
            return None;
        }
        s
    } else {
        LoginState::default()
    };
    let scan = data_dir.map(|d| q::scan_logs(d, now));
    let log_logout = scan.as_ref().is_some_and(q::LogScan::is_logged_out);
    if log_logout {
        return None;
    }
    let last_logout = scan.as_ref().and_then(|s| s.last_logout_at_ms);
    let mut login = scan.and_then(|s| s.current_login());
    let probe_rec: q::TelemetryRecord = q::load_json(&q::probe_path(state));
    if probe_rec.probe
        && probe_rec.observed_at_ms > 0
        && !last_logout.is_some_and(|out_ms| out_ms >= probe_rec.observed_at_ms)
    {
        if let Some(ref probe_email) = probe_rec.email {
            let use_probe = match &login {
                None => true,
                Some(l) => {
                    !l.email.eq_ignore_ascii_case(probe_email) && probe_rec.observed_at_ms > l.at_ms
                }
            };
            if use_probe {
                login = Some(q::LoginObs {
                    email: probe_email.clone(),
                    auth_method: Some("cli".into()),
                    at_ms: probe_rec.observed_at_ms,
                    log_file: "probe.json".into(),
                });
            }
        }
    }
    if login.is_none() && cred_status == AgyCredentialStatus::KeychainUnreadable {
        if let Some(email) = stored_login.last_email {
            let at_ms = stored_login.detected_at_ms.unwrap_or(0);
            if !last_logout.is_some_and(|out_ms| out_ms >= at_ms) {
                login = Some(q::LoginObs {
                    email,
                    auth_method: stored_login.auth_method,
                    at_ms,
                    log_file: "login-state.json".into(),
                });
            }
        }
    }
    login
}

/// Derive the effective signed-out state from stored `login-state.json`,
/// credential presence, and explicit `Logging out current user` log lines.
fn effective_logged_out_state(
    stored: &LoginState,
    data_dir: Option<&Path>,
    cred_status: AgyCredentialStatus,
    snap: &AgyQuotaSnapshot,
    now: i64,
) -> (LoginState, bool) {
    if snap.active_login.is_some() {
        return (stored.clone(), false);
    }
    let scan = data_dir.map(|d| q::scan_logs(d, now));
    let log_logout = scan.as_ref().is_some_and(q::LogScan::is_logged_out);
    let log_logout_at = scan.as_ref().and_then(|s| s.last_logout_at_ms);
    let log_last_email = scan
        .as_ref()
        .and_then(q::LogScan::newest_login_raw)
        .map(|l| l.email);
    if cred_status == AgyCredentialStatus::Present && !log_logout {
        return (stored.clone(), false);
    }
    // When running from an SSH / Background security session on macOS where the
    // login Keychain cannot be inspected, never synthesize a false logout unless
    // an explicit `/logout` log entry or persisted Aqua-daemon `logged_out` says so.
    if cred_status == AgyCredentialStatus::KeychainUnreadable && !log_logout {
        return (stored.clone(), stored.logged_out);
    }
    let mut seeded = stored.clone();
    if seeded.last_email.is_none() {
        seeded.last_email =
            log_last_email.or_else(|| snap.accounts.first().map(|a| a.email.clone()));
    }
    if seeded.last_email.is_none() && !log_logout {
        return (stored.clone(), false);
    }
    if let Some(mut next) = q::evaluate_logout_transition(&seeded, false, now) {
        if let Some(at) = log_logout_at {
            next.logged_out_at_ms = Some(at);
        }
        (next, true)
    } else if seeded.logged_out {
        (seeded, true)
    } else if log_logout {
        seeded.logged_out = true;
        seeded.logged_out_at_ms = seeded.logged_out_at_ms.or(log_logout_at).or(Some(now));
        (seeded, true)
    } else {
        (stored.clone(), false)
    }
}

#[cfg(test)]
fn resolve_active_login(state: &Path, cfg: &Config, now: i64) -> Option<q::LoginObs> {
    let data_dir = agy_data_dir(cfg);
    let cred_status = super::install::local_agy_credentials_status_in(data_dir.as_deref());
    resolve_active_login_with_status(state, data_dir.as_deref(), cred_status, now)
}

/// Conversation IDs belonging to non-running or archived managed `agy` slots
/// (e.g. a closed pre-restart Moss conversation or an archived worker). These
/// must never be resurfaced as live `"terminal"` sessions in quota snapshots.
fn inactive_managed_agy_session_ids(state: &Path, live: &[LiveAgy]) -> HashSet<String> {
    let live_slots: HashSet<&str> = live.iter().map(|l| l.slot.slot_id.as_str()).collect();
    let Some(reg) = open_registry(state) else {
        return HashSet::new();
    };
    let Ok(slots) = reg.slots() else {
        return HashSet::new();
    };
    let mut out = HashSet::new();
    for slot in slots {
        if slot.agent != "agy" || live_slots.contains(slot.slot_id.as_str()) {
            continue;
        }
        if !slot.session_id.is_empty() {
            out.insert(slot.session_id);
        }
        for sid in slot.session_ids {
            if !sid.is_empty() {
                out.insert(sid);
            }
        }
    }
    out
}

fn snapshot_now_with_status(
    state: &Path,
    data_dir: Option<&Path>,
    cred_status: AgyCredentialStatus,
    live: &[LiveAgy],
) -> AgyQuotaSnapshot {
    let now = now_ms();
    let telemetry = q::read_telemetry(state, now, q::TELEMETRY_MAX_AGE_MS);
    let login = resolve_active_login_with_status(state, data_dir, cred_status, now);
    let hits: ExhaustionStore = q::load_json(&q::exhaustion_path(state));
    let managed: Vec<ManagedAgySession> = live.iter().map(|l| l.managed.clone()).collect();
    let inactive_ids = inactive_managed_agy_session_ids(state, live);
    q::build_snapshot_with_terminal_filter(
        &telemetry,
        login.as_ref(),
        &managed,
        &hits,
        now,
        &inactive_ids,
        |cid| data_dir.is_none_or(|d| q::is_agy_conversation_alive(d, cid)),
    )
}

/// The snapshot as of now, from the files on disk (no pane work).
pub(crate) fn snapshot_now(state: &Path, cfg: &Config, live: &[LiveAgy]) -> AgyQuotaSnapshot {
    let data_dir = agy_data_dir(cfg);
    let cred_status = super::install::local_agy_credentials_status_in(data_dir.as_deref());
    snapshot_now_with_status(state, data_dir.as_deref(), cred_status, live)
}

/// Whether the host is currently in agy quota-limit hibernation.
pub(crate) fn is_quota_hibernating(state: &Path) -> bool {
    q::is_quota_hibernating(state, now_ms())
}

/// Sanitized hibernation JSON for API responses (never contains raw emails).
pub(crate) fn hibernation_api_value(state: &Path) -> Value {
    let st: QuotaHibernationState = q::load_json(&q::hibernate_path(state));
    q::hibernation_api_json(&st)
}

/// `GET /api/v1/agy/accounts`.
pub(crate) fn accounts_api_value(state: &Path, cfg: &Config) -> Value {
    let now = now_ms();
    let data_dir = agy_data_dir(cfg);
    let cred_status = super::install::local_agy_credentials_status_in(data_dir.as_deref());
    let live = live_agy_sessions(state, cfg, false);
    let snap = snapshot_now_with_status(state, data_dir.as_deref(), cred_status, &live);
    let stored_login: LoginState = q::load_json(&q::login_state_path(state));
    let (login, _) =
        effective_logged_out_state(&stored_login, data_dir.as_deref(), cred_status, &snap, now);
    let migration: MigrationStore = q::load_json(&q::migration_path(state));
    let failover: FailoverStore = q::load_json(&q::failover_path(state));
    let tap = tap_status(state, cfg) != TapStatus::Missing;
    let mut v = q::accounts_api_json(&snap, &login, &migration, &failover, tap);
    if let Some(obj) = v.as_object_mut() {
        obj.insert("hibernation".to_string(), hibernation_api_value(state));
    }
    v
}

/// The `quota_skills` watch line: warn when a bucket of the current login is
/// at or below 20%, alert when it is out of both families.
pub(crate) fn quota_watch(state: &Path, cfg: &Config) -> (String, Option<String>) {
    let now = now_ms();
    let data_dir = agy_data_dir(cfg);
    let cred_status = super::install::local_agy_credentials_status_in(data_dir.as_deref());
    let telemetry = q::read_telemetry(state, now, q::TELEMETRY_MAX_AGE_MS);
    let login = resolve_active_login_with_status(state, data_dir.as_deref(), cred_status, now);
    let hits: ExhaustionStore = q::load_json(&q::exhaustion_path(state));
    let snap = q::build_snapshot(&telemetry, login.as_ref(), &[], &hits, now);
    let Some(active) = snap.active_account() else {
        let login_state: LoginState = q::load_json(&q::login_state_path(state));
        let (_, is_logged_out) =
            effective_logged_out_state(&login_state, data_dir.as_deref(), cred_status, &snap, now);
        if is_logged_out && snap.active_login.is_none() {
            return (
                "warn".into(),
                Some(
                    tr!(
                        "agy is signed out — waiting for re-login",
                        "agy 当前已退出登录，等待重新登录"
                    )
                    .into(),
                ),
            );
        }
        return ("ok".into(), None);
    };
    if active.family_exhausted(Family::Gemini) && active.family_exhausted(Family::Claude) {
        return (
            "alert".into(),
            Some(format!(
                "agy 当前账号 {} 的 Gemini 与 Claude 额度均已用完",
                q::mask_email(&active.email)
            )),
        );
    }
    let low: Vec<String> = active
        .buckets
        .iter()
        .filter(|(n, b)| {
            q::name_family(n) != Family::Other
                && !b.disabled
                && (b.exhausted || b.remaining_fraction <= q::LOW_FRACTION)
        })
        .map(|(n, b)| format!("{} {}%", bucket_label_zh(n), pct(b.remaining_fraction)))
        .collect();
    if low.is_empty() {
        (
            "ok".into(),
            Some(format!(
                "agy 当前账号 {} 额度充足",
                q::mask_email(&active.email)
            )),
        )
    } else {
        (
            "warn".into(),
            Some(format!("agy 额度偏低：{}", low.join(" · "))),
        )
    }
}

fn pct(f: f64) -> i64 {
    (f * 100.0).round() as i64
}

fn bucket_label_zh(name: &str) -> String {
    let fam = q::name_family(name).label();
    let win = if name.ends_with("_weekly") {
        "本周"
    } else if name.ends_with("_5h") {
        "5 小时"
    } else {
        ""
    };
    format!("{fam} {win}").trim().to_string()
}

fn bucket_label_en(name: &str) -> String {
    let fam = q::name_family(name).label();
    let win = if name.ends_with("_weekly") {
        "weekly"
    } else if name.ends_with("_5h") {
        "5-hour"
    } else {
        ""
    };
    format!("{fam} {win}").trim().to_string()
}

/// `2 days`, `5 hours`, `30 minutes` (rounded, both languages).
fn human_eta(ms: i64) -> String {
    let mins = (ms.max(0) / 60_000).max(1);
    let (n, en, zh) = if mins >= 36 * 60 {
        ((mins + 720) / 1440, "days", "天")
    } else if mins >= 90 {
        ((mins + 30) / 60, "hours", "小时")
    } else {
        (mins, "minutes", "分钟")
    };
    tr!(format!("{n} {en}"), format!("{n} {zh}"))
}

// ---------------------------------------------------------------- model switching

/// Keys and screen of one pane, so the picker driver can be tested.
pub(crate) trait PaneKeys {
    fn screen(&mut self) -> Result<String>;
    fn text(&mut self, text: &str) -> Result<()>;
    fn key(&mut self, key: &str) -> Result<()>;
    fn sleep(&mut self, d: Duration);
}

struct HostKeys {
    handle: moss_core::host::HostHandle,
    backend: AnyHostBackend,
}

impl PaneKeys for HostKeys {
    fn screen(&mut self) -> Result<String> {
        self.backend.capture(
            &self.handle,
            HostCaptureOptions {
                escape_sequences: true,
                tail_lines: Some(80),
            },
        )
    }
    fn text(&mut self, text: &str) -> Result<()> {
        self.backend.send_text(
            &self.handle,
            text,
            &SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            },
        )
    }
    fn key(&mut self, key: &str) -> Result<()> {
        self.backend.send_key(&self.handle, key)
    }
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Switched {
    Already,
    Switched,
}

fn poll(keys: &mut dyn PaneKeys, total: Duration, test: &dyn Fn(&str) -> bool) -> bool {
    let step = Duration::from_millis(150);
    let mut waited = Duration::ZERO;
    loop {
        if keys.screen().is_ok_and(|s| test(&s)) {
            return true;
        }
        if waited >= total {
            return false;
        }
        keys.sleep(step);
        waited += step;
    }
}

fn picker_open(screen: &str) -> bool {
    let plain = moss_inbox::plain(screen);
    plain.contains("Switch Model") || plain.contains("Search:")
}

fn picker_selected(screen: &str, model: &str) -> bool {
    moss_inbox::plain(screen).lines().any(|l| {
        let t = l.trim_start();
        t.strip_prefix('>')
            .or_else(|| t.strip_prefix('❯'))
            .is_some_and(|rest| rest.trim_start().starts_with(model))
    })
}

fn cancel_picker(keys: &mut dyn PaneKeys) {
    let _ = keys.key("Escape");
    keys.sleep(Duration::from_millis(150));
    let _ = keys.key("Escape");
}

/// Drive agy's `/model` picker to `model`: only from an idle, empty input;
/// checks the highlighted line before Enter and the statusline after.
pub(crate) fn drive_model_picker(keys: &mut dyn PaneKeys, model: &str) -> Result<Switched> {
    let screen = keys.screen()?;
    if q::parse_pane_model(&screen).is_some_and(|m| m.eq_ignore_ascii_case(model)) {
        return Ok(Switched::Already);
    }
    if moss_reply::working(&screen)
        || moss_reply::confirm_prompt(&screen)
        || !moss_inbox::input_empty(&screen)
    {
        bail!(tr!(
            "the session is not idle with an empty input box; nothing was typed",
            "会话不空闲或输入框里有内容，没有输入任何东西"
        ));
    }
    keys.text("/model")?;
    keys.sleep(Duration::from_millis(150));
    keys.key("Enter")?;
    if !poll(keys, Duration::from_secs(3), &picker_open) {
        cancel_picker(keys);
        bail!(tr!(
            "agy's model picker did not open",
            "agy 的模型选择框没有打开"
        ));
    }
    keys.text(model)?;
    if !poll(keys, Duration::from_secs(3), &|s| picker_selected(s, model)) {
        cancel_picker(keys);
        bail!(tr!(
            format!("the model picker does not offer `{model}`; cancelled"),
            format!("模型列表里找不到 `{model}`，已取消")
        ));
    }
    keys.key("Enter")?;
    let ok = poll(keys, Duration::from_secs(5), &|s| {
        q::parse_pane_model(s).is_some_and(|m| m.eq_ignore_ascii_case(model))
    });
    if !ok {
        bail!(tr!(
            format!("picked `{model}`, but the statusline does not show it yet"),
            format!("已选择 `{model}`，但状态栏还没显示它")
        ));
    }
    Ok(Switched::Switched)
}

/// Switch a running, idle agy session's model.
pub(crate) fn switch_model(slot: &Slot, model: &str) -> Result<Switched> {
    if slot.agent != "agy" {
        bail!(tr!(
            "only agy sessions have a model picker",
            "只有 agy 会话能这样切换模型"
        ));
    }
    if slot.is_archived() || crate::reconcile::slot_effective_status(slot) != Status::Running {
        bail!(tr!("the session is not running", "会话没有在运行"));
    }
    if super::provider::in_turn(slot) || slot.attention.is_some() {
        bail!(tr!(
            "the session is busy; try again once it is idle",
            "会话正忙，等它空闲再试"
        ));
    }
    let handle = slot.resolved_host_handle().context(tr!(
        "the session has no terminal cc-moss can type into",
        "这个会话没有 cc-moss 能输入的终端"
    ))?;
    let backend = AnyHostBackend::for_handle(&handle, PANE_TIMEOUT)?;
    drive_model_picker(&mut HostKeys { handle, backend }, model)
}

/// `cc-moss model set <session> "<model>"`. A manual switch is the Owner's
/// choice: it clears any automatic failover record so nothing switches back.
pub fn model_set_cli(target: &str, model: &str, json_out: bool) -> Result<bool> {
    let model = model.trim();
    if model.is_empty() || model.chars().any(char::is_control) || model.len() > 60 {
        bail!(tr!("that is not a model name", "这不是有效的模型名"));
    }
    let state = store_dir::state_dir();
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = super::resolve(&slots, target)?.clone();
    let name = super::restore::display_name(&slot);
    let result = switch_model(&slot, model);
    if result.is_ok() {
        let mut fo: FailoverStore = q::load_json(&q::failover_path(&state));
        if fo.slots.remove(&slot.slot_id).is_some() {
            let _ = q::save_json(&q::failover_path(&state), &fo);
        }
    }
    let ok = result.is_ok();
    if json_out {
        let v = match &result {
            Ok(s) => json!({
                "schema": 1,
                "session": name,
                "model": model,
                "result": if *s == Switched::Already { "already" } else { "switched" },
            }),
            Err(e) => json!({
                "schema": 1,
                "session": name,
                "model": model,
                "result": "refused",
                "message": format!("{e:#}"),
            }),
        };
        println!("{v}");
    } else {
        match result {
            Ok(Switched::Already) => println!(
                "{}",
                tr!(
                    format!("{name} is already on {model}."),
                    format!("{name} 已经在用 {model}。")
                )
            ),
            Ok(Switched::Switched) => println!(
                "{}",
                tr!(
                    format!("Switched {name} to {model}."),
                    format!("已把 {name} 切到 {model}。")
                )
            ),
            Err(e) => bail!(e),
        }
    }
    Ok(ok)
}

// ---------------------------------------------------------------- alerts out

fn alerts_enabled(cfg: &Config) -> bool {
    cfg.slack.enabled || cfg.moss.enabled
}

/// Tell the Owner once (by `key`); `fact` goes to Moss to phrase it, `body`
/// is the plain fallback.
fn alert_once(state: &Path, cfg: &Config, key: &str, body: &str, fact: &str) -> bool {
    let now = now_ms();
    let mut st: q::AlertState = q::load_json(&q::alerts_path(state));
    if !st.first_time(key, now) {
        return false;
    }
    let _ = q::save_json(&q::alerts_path(state), &st);
    q::journal(state, now, "alert", json!({ "key": key }));
    if alerts_enabled(cfg) {
        super::proactive::deliver_agy_quota_alert(
            state,
            now,
            cfg.slack.home_channel_id.as_deref(),
            key,
            body,
            fact,
        );
    }
    true
}

fn low_text(
    bucket: &str,
    remaining: f64,
    reset_at: Option<i64>,
    new_account: bool,
    now: i64,
) -> String {
    let p = pct(remaining);
    let eta = reset_at.map(|r| human_eta(r - now));
    tr!(
        format!(
            "My agy {} quota{} is down to {p}%{}.",
            bucket_label_en(bucket),
            if new_account {
                " on the new account"
            } else {
                ""
            },
            eta.as_deref()
                .map(|e| format!("; it resets in about {e}"))
                .unwrap_or_default()
        ),
        format!(
            "我在 agy {}的 {} 额度只剩 {p}% 了{}。",
            if new_account {
                "新账号上"
            } else {
                "当前账号上"
            },
            bucket_label_zh(bucket),
            eta.as_deref()
                .map(|e| format!("，大约 {e}后重置"))
                .unwrap_or_default()
        )
    )
}

fn new_login_text(email: &str, plan: Option<&str>, stale: usize, exhausted: usize) -> String {
    let who = match plan {
        Some(p) => format!("{} · {p}", q::mask_email(email)),
        None => q::mask_email(email),
    };
    tr!(
        format!(
            "agy is signed in to a new account ({who}). {stale} session(s) are still on the old one ({exhausted} of them out of quota). Shall I move them over one by one when each is idle?"
        ),
        format!(
            "我这边检测到 agy 换成了新账号（{who}）。还有 {stale} 个会话在旧账号上（其中 {exhausted} 个额度已用完）。要我把它们空闲时逐个切到新账号吗？"
        )
    )
}

const MIGRATE_NOTE: &str = "（只给你看的执行备注，不要转述给主人：主人同意后运行 `cc-moss agy migrate --yes`；含内存定时任务的会话需主人明确同意后再加 `--include-cron`。回复时不要出现会话 ID，邮箱只用打码形式。）";

// ---------------------------------------------------------------- migration

fn exe_path() -> Result<PathBuf> {
    std::env::current_exe().context("cannot locate the cc-moss executable")
}

fn caller_is_moss() -> bool {
    std::env::var(moss_core::moss::ROLE_ENV).ok().as_deref() == Some(moss_core::moss::ROLE)
}

/// Run a cc-moss subcommand and parse its JSON stdout.
fn run_self_json(args: &[&str], timeout: Duration) -> Result<Value> {
    let exe = exe_path()?;
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("start cc-moss")?;
    let mut stdout = child.stdout.take().context("stdout")?;
    let mut stderr = child.stderr.take().context("stderr")?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait()? {
            Some(_) => break,
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("`cc-moss {}` took too long", args.join(" "));
            }
        }
    }
    let text = reader.join().unwrap_or_default();
    let err_text = err_reader.join().unwrap_or_default();
    let start = text.find('{').unwrap_or(0);
    serde_json::from_str(&text[start..]).with_context(|| {
        let detail = err_text.trim();
        if detail.is_empty() {
            format!("`cc-moss {}` did not answer in JSON", args.join(" "))
        } else {
            format!(
                "`cc-moss {}` did not answer in JSON ({detail})",
                args.join(" ")
            )
        }
    })
}

fn fresh_slot(state: &Path, slot_id: &str) -> Option<Slot> {
    open_registry(state)?
        .slots()
        .ok()?
        .into_iter()
        .find(|s| s.slot_id == slot_id)
}

/// Wait for proof the restarted session runs under `email`: its telemetry,
/// or a login line newer than the restart.
fn verify_account(
    state: &Path,
    cfg: &Config,
    session_ids: &[String],
    email: &str,
    since: i64,
) -> Option<&'static str> {
    let deadline = Instant::now() + MIGRATE_VERIFY;
    loop {
        let tel = q::read_telemetry(state, now_ms(), 10 * 60_000);
        let seen = tel.iter().any(|r| {
            r.observed_at_ms >= since
                && r.email
                    .as_deref()
                    .is_some_and(|e| e.eq_ignore_ascii_case(email))
                && r.conversation_id
                    .as_deref()
                    .is_some_and(|c| session_ids.iter().any(|s| s == c))
        });
        if seen {
            return Some("telemetry");
        }
        let logged = agy_data_dir(cfg)
            .and_then(|d| q::current_agy_login(&d, now_ms()))
            .is_some_and(|l| l.at_ms >= since - 2000 && l.email.eq_ignore_ascii_case(email));
        if logged && Instant::now() + Duration::from_secs(45) > deadline {
            // Give telemetry a moment first; the log line alone also proves it.
            return Some("log");
        }
        if Instant::now() >= deadline {
            return logged.then_some("log");
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn cron_message() -> String {
    tr!(
        "You were just restarted onto a new agy account (your conversation is intact). The restart cleared the scheduled tasks you had in memory: please re-create each of them exactly as before, then confirm in one short line.",
        "你刚被切换到新的 agy 账号并重启了（对话上下文都在）。重启清掉了你内存里的定时任务，请按之前完全一样的设置把它们逐个重新创建好，完成后用一句话简短确认。"
    )
    .to_string()
}

fn nudge_message() -> String {
    tr!(
        "Your last turn stopped because the model ran out of quota. The model has been switched; please carry on with what you were doing.",
        "上一轮因模型额度中断，已切换模型，请继续刚才的任务。"
    )
    .to_string()
}

/// Send `text` to a session through the normal delivery path.
fn send_to(slot_id: &str, text: &str) -> Result<()> {
    if caller_is_moss() {
        let v = run_self_json(
            &["moss", "act", "send", slot_id, text, "--wait"],
            Duration::from_secs(45),
        )?;
        if v.get("outcome").and_then(Value::as_str) != Some("done") {
            bail!(
                "{}",
                v.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("send failed")
            );
        }
        return Ok(());
    }
    let v = run_self_json(
        &["send", slot_id, "--json", "--", text],
        Duration::from_secs(30),
    )?;
    if v.get("ok").and_then(Value::as_bool) == Some(false) {
        bail!(
            "{}",
            v.get("message")
                .and_then(Value::as_str)
                .unwrap_or("send failed")
        );
    }
    Ok(())
}

fn is_queued_restart_message(msg: &str) -> bool {
    msg.contains("when this turn is done")
        || msg.contains("这一轮结束后重开")
        || msg.contains("in the queue")
        || msg.contains("排进队列")
}

/// Move one session onto the current login: restart it (same conversation),
/// confirm the account, restore its original model, re-arm its crons.
fn migrate_one(
    state: &Path,
    cfg: &Config,
    slot: &Slot,
    active_email: &str,
    cron: u32,
    nudge: bool,
) -> Result<&'static str> {
    let started = now_ms();
    if slot.is_moss() {
        if super::provider::in_turn(slot) || caller_is_moss() {
            bail!("moss-busy");
        }
        run_self_json(
            &[
                "moss",
                "restart",
                "--handoff",
                "--reason",
                "agy-account-migration",
                "--json",
            ],
            Duration::from_secs(120),
        )?;
        return Ok("handed-off");
    }
    if caller_is_moss() {
        // Respect the read-only registry boundary when invoked from Moss:
        // route through the daemon's audited `moss act restart` gate.
        let v = run_self_json(
            &["moss", "act", "restart", &slot.slot_id, "--wait"],
            Duration::from_secs(150),
        )?;
        let outcome = v.get("outcome").and_then(Value::as_str).unwrap_or("");
        let msg = v
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the restart did not go through");
        if outcome != "done" {
            bail!("{msg}");
        }
        if is_queued_restart_message(msg) {
            bail!("busy-queued");
        }
    } else {
        let v = run_self_json(
            &["restart", &slot.slot_id, "--json"],
            Duration::from_secs(150),
        )?;
        let first = v
            .get("results")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .cloned()
            .unwrap_or(Value::Null);
        let result = first.get("result").and_then(Value::as_str).unwrap_or("");
        if result == "queued" {
            bail!("busy-queued");
        }
        if !matches!(result, "restarted" | "starting") {
            bail!(
                "{}",
                first
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("the restart did not go through")
            );
        }
    }
    let mut ids = slot.session_ids.clone();
    ids.push(slot.session_id.clone());
    let Some(how) = verify_account(state, cfg, &ids, active_email, started) else {
        bail!(tr!(
            "restarted, but could not confirm it is on the new account",
            "已重启，但没能确认它已在新账号上"
        ));
    };
    // Restore the original model when the new account has that family.
    let mut fo: FailoverStore = q::load_json(&q::failover_path(state));
    if let Some(rec) = fo.slots.get(&slot.slot_id).cloned() {
        let live = live_agy_sessions(state, cfg, false);
        let snap = snapshot_now(state, cfg, &live);
        let orig = q::model_family(&rec.original_model);
        let available = snap
            .account(active_email)
            .is_none_or(|a| a.family_available(orig, true));
        if available {
            std::thread::sleep(Duration::from_secs(3));
            if let Some(fresh) = fresh_slot(state, &slot.slot_id) {
                if switch_model(&fresh, &rec.original_model).is_ok() {
                    fo.slots.remove(&slot.slot_id);
                    fo.push_event(FailoverEvent {
                        session: super::restore::display_name(slot),
                        from: rec.switched_to.clone(),
                        to: rec.original_model.clone(),
                        at_ms: now_ms(),
                        kind: "restore".into(),
                    });
                    let _ = q::save_json(&q::failover_path(state), &fo);
                }
            }
        }
    }
    if cron > 0 {
        let _ = send_to(&slot.slot_id, &cron_message());
    } else if nudge {
        let _ = send_to(&slot.slot_id, &nudge_message());
    }
    q::journal(
        state,
        now_ms(),
        "migrated",
        json!({ "slot_id": slot.slot_id, "verified_by": how }),
    );
    Ok(how)
}

/// Hold the agy autopilot lock (non-blocking), released on drop.
struct AgyLock(std::fs::File);

impl AgyLock {
    fn try_acquire(state: &Path, wait: Duration) -> Option<AgyLock> {
        use std::os::fd::AsRawFd;
        moss_core::fs_atomic::ensure_private_dir(&q::agy_state_dir(state)).ok()?;
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(q::lock_path(state))
            .ok()?;
        let deadline = Instant::now() + wait;
        loop {
            // SAFETY: valid fd owned by `f`.
            let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc == 0 {
                return Some(AgyLock(f));
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

impl Drop for AgyLock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // SAFETY: valid fd owned by `self.0`.
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// `cc-moss agy migrate [--yes] [--only <names>] [--include-cron]`.
pub fn migrate_cli(yes: bool, only: &[String], include_cron: bool, json_out: bool) -> Result<bool> {
    let state = store_dir::state_dir();
    let cfg = Config::load().unwrap_or_default();
    let live = live_agy_sessions(&state, &cfg, false);
    let snap = snapshot_now(&state, &cfg, &live);
    let Some(active) = snap.active_email().map(str::to_string) else {
        bail!(tr!(
            "cannot tell which account agy is signed in to (no login in agy's logs yet)",
            "看不出 agy 当前登录的是哪个账号（agy 日志里还没有登录记录）"
        ));
    };
    let plan = q::plan_migration(&snap, include_cron, only);
    let names = |v: &[q::MigrationStep]| v.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    if !yes {
        if json_out {
            println!(
                "{}",
                json!({
                    "schema": 1,
                    "dry_run": true,
                    "to": q::mask_email(&active),
                    "steps": names(&plan.steps),
                    "queued": names(&plan.queued),
                    "needs_decision": plan.skipped.iter().map(|(s, why)| json!({"name": s.name, "reason": why})).collect::<Vec<_>>(),
                })
            );
        } else {
            println!(
                "{}",
                tr!(
                    format!(
                        "{} session(s) would move to {} now, {} once idle, {} need your decision (in-memory scheduled tasks). Add --yes to go ahead.",
                        plan.steps.len(),
                        q::mask_email(&active),
                        plan.queued.len(),
                        plan.skipped.len()
                    ),
                    format!(
                        "现在可切到 {} 的有 {} 个会话，空闲后再切 {} 个，{} 个含内存定时任务需要你拍板。确认请加 --yes。",
                        q::mask_email(&active),
                        plan.steps.len(),
                        plan.queued.len(),
                        plan.skipped.len()
                    )
                )
            );
        }
        return Ok(true);
    }
    let Some(_lock) = AgyLock::try_acquire(&state, Duration::from_secs(30)) else {
        bail!(tr!(
            "another agy maintenance pass is running; try again shortly",
            "另一轮 agy 维护正在进行，稍后再试"
        ));
    };
    let now = now_ms();
    let mut mig: MigrationStore = q::load_json(&q::migration_path(&state));
    mig.approved_for_email = Some(active.clone());
    mig.approved_at_ms = Some(now);
    mig.include_cron = include_cron;
    for s in &plan.queued {
        if !mig.queued.contains(&s.slot_id) {
            mig.queued.push(s.slot_id.clone());
        }
    }
    let mut done = Vec::new();
    let mut failed: Option<(String, String)> = None;
    let mut queued_names = names(&plan.queued);
    for step in &plan.steps {
        let Some(slot) = live.iter().find(|l| l.slot.slot_id == step.slot_id) else {
            continue;
        };
        match migrate_one(&state, &cfg, &slot.slot, &active, step.cron, false) {
            Ok(_) => {
                mig.queued.retain(|id| id != &step.slot_id);
                done.push(step.name.clone());
            }
            Err(e) if matches!(format!("{e}").as_str(), "moss-busy" | "busy-queued") => {
                if !mig.queued.contains(&step.slot_id) {
                    mig.queued.push(step.slot_id.clone());
                }
                queued_names.push(step.name.clone());
            }
            Err(e) => {
                failed = Some((step.name.clone(), format!("{e:#}")));
                break;
            }
        }
    }
    let _ = q::save_json(&q::migration_path(&state), &mig);
    q::journal(
        &state,
        now_ms(),
        "migrate",
        json!({ "done": done.len(), "queued": mig.queued.len(), "failed": failed.is_some() }),
    );
    let decision: Vec<String> = plan.skipped.iter().map(|(s, _)| s.name.clone()).collect();
    if json_out {
        println!(
            "{}",
            json!({
                "schema": 1,
                "to": q::mask_email(&active),
                "moved": done,
                "queued": queued_names,
                "needs_decision": decision,
                "failed": failed.as_ref().map(|(n, m)| json!({"name": n, "message": m})),
            })
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Moved {} session(s) to {}; {} will follow once idle.",
                    done.len(),
                    q::mask_email(&active),
                    queued_names.len()
                ),
                format!(
                    "已把 {} 个会话切到 {}；还有 {} 个等空闲后再切。",
                    done.len(),
                    q::mask_email(&active),
                    queued_names.len()
                )
            )
        );
        if !decision.is_empty() {
            println!(
                "{}",
                tr!(
                    format!(
                        "Holding in-memory scheduled tasks, left alone for your decision: {} (re-run with --include-cron).",
                        decision.join(", ")
                    ),
                    format!(
                        "这些会话有内存定时任务，先没动，等你决定：{}（同意可加 --include-cron 重跑）。",
                        decision.join("、")
                    )
                )
            );
        }
        if let Some((n, m)) = &failed {
            println!(
                "{}",
                tr!(
                    format!("Stopped at {n}: {m}"),
                    format!("在 {n} 这里停下了：{m}")
                )
            );
        }
    }
    Ok(failed.is_none())
}

// ---------------------------------------------------------------- probe

fn probe_last_at_ms(state: &Path) -> Option<i64> {
    let last: Value = q::load_json(&q::probe_stamp_path(state));
    last.get("at_ms").and_then(Value::as_i64)
}

fn probe_due_interval(state: &Path, now: i64, interval_ms: i64) -> bool {
    probe_last_at_ms(state).is_none_or(|at| now.saturating_sub(at) >= interval_ms)
}

/// Run an `agy` CLI subcommand with SSH env stripped and a strict wall-clock timeout.
fn run_agy_cli_bounded(agy: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    use std::os::unix::process::CommandExt;
    let mut child = Command::new(agy)
        .args(args)
        .env_remove("SSH_CONNECTION")
        .env_remove("SSH_CLIENT")
        .env_remove("SSH_TTY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let collected = Arc::new(Mutex::new(Vec::new()));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Some(mut stdout) = child.stdout.take() {
        let collected = Arc::clone(&collected);
        let done = Arc::clone(&done);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut c = collected.lock().unwrap_or_else(|e| e.into_inner());
                        if c.len() < 128 * 1024 {
                            c.extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            done.store(true, std::sync::atomic::Ordering::SeqCst);
        });
    } else {
        done.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    let deadline = Instant::now() + timeout;
    let exited_ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // SAFETY: negative pid targets the child's own process group.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    if !exited_ok {
        return None;
    }
    let settle = Instant::now() + Duration::from_millis(100);
    while !done.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < settle {
        std::thread::sleep(Duration::from_millis(5));
    }
    let bytes = collected.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (!text.trim().is_empty()).then_some(text)
}

/// Fast path: query `agy usage` + `agy login --status` directly with zero tmux.
fn try_fast_probe(state: &Path, cfg: &Config, agy: &Path) -> Option<q::TelemetryRecord> {
    let usage_out = run_agy_cli_bounded(agy, &["usage"], FAST_PROBE_TIMEOUT)?;
    let now = now_ms();
    let buckets = q::parse_agy_usage_output(&usage_out, now, q::local_offset_secs());
    if buckets.is_empty() {
        return None;
    }
    let email = run_agy_cli_bounded(agy, &["login", "--status"], FAST_PROBE_TIMEOUT)
        .and_then(|out| q::parse_agy_login_status(&out))
        .or_else(|| {
            agy_data_dir(cfg)
                .and_then(|d| q::current_agy_login(&d, now))
                .map(|l| l.email)
        });
    let plan_tier = email.as_deref().and_then(|e| {
        q::read_telemetry(state, now, q::TELEMETRY_MAX_AGE_MS)
            .into_iter()
            .find(|r| {
                r.email
                    .as_deref()
                    .is_some_and(|re| re.eq_ignore_ascii_case(e))
                    && r.plan_tier.is_some()
            })
            .and_then(|r| r.plan_tier)
    });
    let rec = q::TelemetryRecord {
        schema: q::SCHEMA,
        observed_at_ms: now,
        email,
        plan_tier,
        probe: true,
        buckets,
        ..q::TelemetryRecord::default()
    };
    let _ = q::save_json(&q::probe_path(state), &rec);
    let _ = q::save_json(&q::telemetry_dir(state).join("probe.json"), &rec);
    Some(rec)
}

/// Probe current agy quota: fast `agy usage` + `agy login --status` first (zero
/// tmux), falling back to a hidden tmux statusline tap only if `agy usage`
/// fails or returns no buckets.
#[allow(dead_code)]
pub(crate) fn probe(state: &Path) -> Result<bool> {
    let cfg = Config::load().unwrap_or_default();
    probe_with_cfg(state, &cfg)
}

pub(crate) fn probe_with_cfg(state: &Path, cfg: &Config) -> Result<bool> {
    let agy = super::launch::agent_bin(moss_core::agent::AgentKind::Agy)?;
    let start = now_ms();
    let _ = q::save_json(&q::probe_stamp_path(state), &json!({ "at_ms": start }));
    if try_fast_probe(state, cfg, Path::new(&agy)).is_some() {
        return Ok(true);
    }
    if !moss_core::platform::on_path(&["tmux"]) {
        bail!("tmux is not on the PATH");
    }
    let exe = super::setup::hook_exe()?;
    let dir = q::agy_state_dir(state).join(format!("probe-{}", std::process::id()));
    moss_core::fs_atomic::ensure_private_dir(&dir)?;
    let _ = std::fs::remove_file(q::probe_path(state));
    let settings = json!({
        "statusLine": {
            "type": "command",
            "command": format!("{} --probe", q::tap_command(&exe)),
            "enabled": true,
        },
        "trustedWorkspaces": [dir.to_string_lossy()],
    })
    .to_string();
    let sock = "cc-moss-agy-probe";
    let name = format!("probe-{}", std::process::id());
    let status = Command::new("tmux")
        .args([
            "-L",
            sock,
            "new-session",
            "-d",
            "-s",
            &name,
            "-x",
            "120",
            "-y",
            "40",
            "-c",
        ])
        .arg(&dir)
        .arg(&agy)
        .arg("--settings")
        .arg(&settings)
        .env("CC_MOSS_STATE_DIR", state)
        .env_remove("SSH_CONNECTION")
        .env_remove("SSH_CLIENT")
        .env_remove("SSH_TTY")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("start the probe")?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        bail!("tmux could not start the probe");
    }
    let deadline = Instant::now() + PROBE_WAIT;
    let mut got = false;
    while Instant::now() < deadline {
        let rec: q::TelemetryRecord = q::load_json(&q::probe_path(state));
        if rec.observed_at_ms >= start && rec.email.is_some() {
            got = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let target = format!("={name}");
    let alive = || {
        Command::new("tmux")
            .args(["-L", sock, "has-session", "-t", &target])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    for _ in 0..2 {
        let _ = Command::new("tmux")
            .args(["-L", sock, "send-keys", "-t", &target, "C-c"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        std::thread::sleep(Duration::from_millis(400));
    }
    let gone_by = Instant::now() + Duration::from_secs(5);
    while alive() && Instant::now() < gone_by {
        std::thread::sleep(Duration::from_millis(250));
    }
    if alive() {
        // Our own throwaway session on our own socket; nothing else lives there.
        let _ = Command::new("tmux")
            .args(["-L", sock, "kill-session", "-t", &target])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = std::fs::remove_dir_all(&dir);
    if got {
        // Keep the reading as regular telemetry so the snapshot sees it.
        let mut rec: q::TelemetryRecord = q::load_json(&q::probe_path(state));
        rec.probe = true;
        let _ = q::save_json(&q::telemetry_dir(state).join("probe.json"), &rec);
    }
    Ok(got)
}

/// Evaluate quota hibernation, persist `hibernate.json`, update `dispatch-paused.json`,
/// and emit journal + Owner alerts on Entered / WokeUp transitions.
fn evaluate_and_apply_hibernation(
    state: &Path,
    cfg: &Config,
    live: &[LiveAgy],
    snap: &AgyQuotaSnapshot,
    now: i64,
) -> QuotaHibernationState {
    let prev_hib: QuotaHibernationState = q::load_json(&q::hibernate_path(state));
    let active_email = snap.active_account().map(|a| a.email.as_str());
    let active_slot_ids: Vec<String> = live
        .iter()
        .filter(|l| {
            let view = snap
                .sessions
                .iter()
                .find(|s| s.slot_id.as_deref() == Some(l.slot.slot_id.as_str()));
            match (view.and_then(|s| s.email.as_deref()), active_email) {
                (Some(e), Some(a)) => e.eq_ignore_ascii_case(a),
                (None, Some(_)) => true,
                _ => false,
            }
        })
        .map(|l| l.slot.slot_id.clone())
        .collect();

    let (next_hib, transition) =
        q::evaluate_hibernation(snap, &prev_hib, active_slot_ids.len(), now);
    let _ = q::save_json(&q::hibernate_path(state), &next_hib);

    let pause_path = q::dispatch_pause_path(state);
    if next_hib.active {
        let mut pause: q::DispatchPause = q::load_json(&pause_path);
        pause.slots.retain(|_, until| *until > now);
        let until = next_hib.earliest_reset_at_ms.unwrap_or(now + 30 * 60_000);
        for id in &active_slot_ids {
            pause.slots.insert(id.clone(), until);
        }
        if !pause.slots.is_empty() {
            let _ = q::save_json(&pause_path, &pause);
        }
    }

    match transition {
        Some(HibernateTransition::Entered) => {
            let masked = next_hib
                .email
                .as_deref()
                .map(q::mask_email)
                .unwrap_or_else(|| "***".into());
            q::journal(
                state,
                now,
                "hibernate_enter",
                json!({
                    "email_masked": masked,
                    "earliest_reset_at_ms": next_hib.earliest_reset_at_ms,
                    "paused_sessions": next_hib.paused_sessions,
                }),
            );
            let eta_zh = next_hib
                .earliest_reset_at_ms
                .filter(|r| *r > now)
                .map(|r| format!("，预计约 {}后恢复", human_eta(r - now)))
                .unwrap_or_default();
            let eta_en = next_hib
                .earliest_reset_at_ms
                .filter(|r| *r > now)
                .map(|r| format!(" (resets in about {})", human_eta(r - now)))
                .unwrap_or_default();
            let sess_zh = if next_hib.paused_sessions > 0 {
                format!(
                    "并暂停 {} 个运行中 agy 会话的自动派单，",
                    next_hib.paused_sessions
                )
            } else {
                String::new()
            };
            let sess_en = if next_hib.paused_sessions > 0 {
                format!(
                    " and paused dispatch to {} agy session(s)",
                    next_hib.paused_sessions
                )
            } else {
                String::new()
            };
            let body = tr!(
                format!(
                    "The agy account {masked} is out of both Gemini and Claude quota{eta_en}. I've entered quota hibernation: paused agy background cron, Dream, and memory flush{sess_en}. I'll check every 5 minutes and wake up automatically once quota returns."
                ),
                format!(
                    "我检测到 agy 账号 {masked} 的 Gemini 和 Claude 额度均已耗尽{eta_zh}，已自动进入配额休眠模式：暂停后台 agy 定时任务、Dream 和记忆整理，{sess_zh}每 5 分钟探测一次，额度恢复后会自动唤醒。"
                )
            );
            let acct_key = next_hib
                .email
                .as_deref()
                .map(q::account_key)
                .unwrap_or_else(|| "none".into());
            let bucket_hr = next_hib.earliest_reset_at_ms.unwrap_or(now) / 3_600_000;
            let key = format!("hibernate_enter:{acct_key}:{bucket_hr}");
            alert_once(state, cfg, &key, &body, &format!("{body}\n{MIGRATE_NOTE}"));
        }
        Some(HibernateTransition::WokeUp) => {
            let masked = prev_hib
                .email
                .as_deref()
                .map(q::mask_email)
                .unwrap_or_else(|| "***".into());
            q::journal(
                state,
                now,
                "hibernate_wake",
                json!({
                    "email_masked": masked,
                    "woke_at_ms": now,
                }),
            );
            if pause_path.exists() {
                let mut pause: q::DispatchPause = q::load_json(&pause_path);
                let active_set: HashSet<&str> =
                    active_slot_ids.iter().map(String::as_str).collect();
                pause
                    .slots
                    .retain(|id, until| *until > now && !active_set.contains(id.as_str()));
                if pause.slots.is_empty() {
                    let _ = std::fs::remove_file(&pause_path);
                } else {
                    let _ = q::save_json(&pause_path, &pause);
                }
            }
            let body = tr!(
                format!(
                    "Quota is back on agy account {masked}; I've exited quota hibernation and resumed scheduled tasks."
                ),
                format!(
                    "agy 账号 {masked} 的额度已恢复，我已退出配额休眠模式并恢复定时任务与后台巡检。"
                )
            );
            let acct_key = prev_hib
                .email
                .as_deref()
                .map(q::account_key)
                .unwrap_or_else(|| "none".into());
            let key = format!("hibernate_wake:{acct_key}:{}", now / 60_000);
            alert_once(state, cfg, &key, &body, &body);
        }
        None => {}
    }

    next_hib
}

/// On-demand authoritative refresh (`POST /api/v1/agy/quota/refresh`):
/// acquires `AgyLock` (up to 5s wait), probes if >= 10s since last probe,
/// re-evaluates quota hibernation + dispatch-pause, and returns fresh state.
pub(crate) fn refresh_quota_and_hibernation(state: &Path, cfg: &Config) -> Result<Value> {
    let lock = AgyLock::try_acquire(state, Duration::from_secs(5));
    let mut probed = false;
    if lock.is_some() {
        let now = now_ms();
        let data_dir = agy_data_dir(cfg);
        let cred_status = super::install::local_agy_credentials_status_in(data_dir.as_deref());
        let log_logout = data_dir
            .as_deref()
            .is_some_and(|d| q::scan_logs(d, now).is_logged_out());
        if cred_status == AgyCredentialStatus::Present
            && !log_logout
            && probe_due_interval(state, now, PROBE_MANUAL_COOLDOWN_MS)
        {
            probed = probe_with_cfg(state, cfg).unwrap_or(false);
        }
        let live = live_agy_sessions(state, cfg, false);
        let snap = snapshot_now(state, cfg, &live);
        evaluate_and_apply_hibernation(state, cfg, &live, &snap, now_ms());
    }
    Ok(json!({
        "schema": 1,
        "probed": probed,
        "hibernation": hibernation_api_value(state),
        "accounts": accounts_api_value(state, cfg),
    }))
}

// ---------------------------------------------------------------- quota CLI

/// `cc-moss agy quota [--json] [--refresh]`.
pub fn quota_cli(json_out: bool, refresh: bool) -> Result<()> {
    let state = store_dir::state_dir();
    let cfg = Config::load().unwrap_or_default();
    if refresh {
        match probe_with_cfg(&state, &cfg) {
            Ok(true) => {}
            Ok(false) => eprintln!(
                "{}",
                tr!(
                    "cc-moss: the probe did not report in time; showing what is known",
                    "cc-moss：探测没有及时返回，先显示已知的数据"
                )
            ),
            Err(e) => eprintln!("cc-moss: {e:#}"),
        }
        let live = live_agy_sessions(&state, &cfg, false);
        let snap = snapshot_now(&state, &cfg, &live);
        evaluate_and_apply_hibernation(&state, &cfg, &live, &snap, now_ms());
    }
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&accounts_api_value(&state, &cfg))?
        );
        return Ok(());
    }
    let live = live_agy_sessions(&state, &cfg, false);
    let data_dir = agy_data_dir(&cfg);
    let cred_status = super::install::local_agy_credentials_status_in(data_dir.as_deref());
    let snap = snapshot_now_with_status(&state, data_dir.as_deref(), cred_status, &live);
    let now = snap.now_ms;
    match &snap.active_login {
        Some(l) => println!(
            "{} {}",
            tr!("Signed in:", "当前登录："),
            q::mask_email(&l.email)
        ),
        None => {
            let stored: LoginState = q::load_json(&q::login_state_path(&state));
            let (eff, is_out) =
                effective_logged_out_state(&stored, data_dir.as_deref(), cred_status, &snap, now);
            if is_out {
                let prev = eff
                    .last_email
                    .as_deref()
                    .map(q::mask_email)
                    .unwrap_or_else(|| "***".into());
                println!(
                    "{}",
                    tr!(
                        format!("Signed in: signed out (previous account {prev})"),
                        format!("当前登录：已退出登录（原账号 {prev}）")
                    )
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        "Signed in: unknown (no login in agy's logs)",
                        "当前登录：未知（agy 日志里没有登录记录）"
                    )
                );
            }
        }
    }
    let hib: QuotaHibernationState = q::load_json(&q::hibernate_path(&state));
    if hib.active {
        let wake = hib
            .earliest_reset_at_ms
            .filter(|r| *r > now)
            .map(|r| {
                tr!(
                    format!(" (auto-wakes in about {})", human_eta(r - now)),
                    format!("（预计约 {}后自动唤醒）", human_eta(r - now))
                )
            })
            .unwrap_or_default();
        println!(
            "{}",
            tr!(
                format!("Quota hibernation: active — all families exhausted{wake}"),
                format!("配额休眠：已激活——Gemini 与 Claude 额度均已用尽{wake}")
            )
        );
    }
    if snap.accounts.is_empty() {
        println!(
            "{}",
            tr!(
                "No quota readings yet. Install the tap (`cc-moss agy statusline install`) or run with --refresh.",
                "还没有额度数据。先装探针（`cc-moss agy statusline install`）或加 --refresh。"
            )
        );
        return Ok(());
    }
    let cell = |a: &q::AccountView, name: &str| -> String {
        match a.buckets.get(name) {
            Some(b) if b.disabled => tr!("disabled", "未启用").into(),
            Some(b) => {
                let eta = b
                    .reset_at_ms
                    .filter(|r| *r > now)
                    .map(|r| format!(" ↻{}", human_eta(r - now)))
                    .unwrap_or_default();
                let mark = if b.exhausted { "!" } else { "" };
                format!("{}%{mark}{eta}", pct(b.remaining_fraction))
            }
            None => "—".into(),
        }
    };
    for a in &snap.accounts {
        let sessions: Vec<&q::SessionView> = snap
            .sessions
            .iter()
            .filter(|s| {
                s.email
                    .as_deref()
                    .is_some_and(|e| e.eq_ignore_ascii_case(&a.email))
            })
            .collect();
        let stale = sessions.iter().filter(|s| s.stale_account).count();
        println!();
        println!(
            "{}{}  {}",
            q::mask_email(&a.email),
            if a.is_active_login {
                tr!(" (current)", "（当前）")
            } else {
                ""
            },
            a.plan_tier.as_deref().unwrap_or("")
        );
        println!(
            "  Gemini 5h {} · {} {}",
            cell(a, "gemini_5h"),
            tr!("weekly", "本周"),
            cell(a, "gemini_weekly")
        );
        println!(
            "  Claude 5h {} · {} {}",
            cell(a, "claude_5h"),
            tr!("weekly", "本周"),
            cell(a, "claude_weekly")
        );
        println!(
            "  {}",
            tr!(
                format!("{} session(s), {stale} on an old account", sessions.len()),
                format!("{} 个会话，{stale} 个在旧账号上", sessions.len())
            )
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- autopilot

/// Record quota hits from panes and logs; returns slot ids whose last turn
/// ended on the quota banner.
fn sense_hits(
    state: &Path,
    cfg: &Config,
    live: &[LiveAgy],
    snap: &AgyQuotaSnapshot,
    now: i64,
) -> HashSet<String> {
    let mut hits: ExhaustionStore = q::load_json(&q::exhaustion_path(state));
    let mut changed = false;
    let mut banner_slots = HashSet::new();
    let active = snap.active_email().map(str::to_string);
    for l in live {
        let Some(screen) = l.screen.as_deref() else {
            continue;
        };
        let Some(banner) = q::parse_quota_banner(screen) else {
            continue;
        };
        banner_slots.insert(l.slot.slot_id.clone());
        let view = snap
            .sessions
            .iter()
            .find(|s| s.slot_id.as_deref() == Some(l.slot.slot_id.as_str()));
        let Some(email) = view.and_then(|s| s.email.clone()) else {
            continue;
        };
        let fam = match view.map(|s| s.model_family) {
            Some(Family::Claude) => Family::Claude,
            _ => Family::Gemini,
        };
        changed |= hits.record(
            ExhaustionHit {
                email,
                family: fam,
                at_ms: now,
                reset_at_ms: banner.resets_in_secs.map(|s| now + s * 1000),
                source: "banner".into(),
            },
            now,
        );
    }
    if let Some(data) = agy_data_dir(cfg) {
        for e in q::scan_logs(&data, now).exhaustion {
            if now - e.at_ms > 6 * 3_600_000 {
                continue;
            }
            let Some(email) = e.email.clone().or_else(|| active.clone()) else {
                continue;
            };
            // Which family: the one whose readings are lower on that account.
            let fam = snap
                .account(&email)
                .map(|a| {
                    let g = a.min_remaining(Family::Gemini).unwrap_or(1.0);
                    let c = a.min_remaining(Family::Claude).unwrap_or(1.0);
                    if c < g {
                        Family::Claude
                    } else {
                        Family::Gemini
                    }
                })
                .unwrap_or(Family::Gemini);
            changed |= hits.record(
                ExhaustionHit {
                    email,
                    family: fam,
                    at_ms: e.at_ms,
                    reset_at_ms: e.reset_at_ms,
                    source: "log".into(),
                },
                now,
            );
        }
    }
    if changed {
        let _ = q::save_json(&q::exhaustion_path(state), &hits);
    }
    banner_slots
}

fn send_alerts(state: &Path, cfg: &Config, snap: &AgyQuotaSnapshot, now: i64) {
    let login_state: LoginState = q::load_json(&q::login_state_path(state));
    let mut mig: MigrationStore = q::load_json(&q::migration_path(state));
    let (alerts, next) = q::plan_alerts(snap, &login_state, &mig);
    if next != login_state {
        let _ = q::save_json(&q::login_state_path(state), &next);
    }
    for a in alerts {
        match &a.kind {
            AlertKind::Low {
                bucket,
                remaining,
                reset_at_ms,
                ..
            } => {
                let body = low_text(
                    bucket,
                    *remaining,
                    *reset_at_ms,
                    next.previous_email.is_some(),
                    now,
                );
                alert_once(state, cfg, &a.key, &body, &body);
            }
            AlertKind::NewLogin {
                email,
                plan_tier,
                stale,
                stale_exhausted,
            } => {
                let body = new_login_text(email, plan_tier.as_deref(), *stale, *stale_exhausted);
                let fact = format!("{body}\n{MIGRATE_NOTE}");
                if alert_once(state, cfg, &a.key, &body, &fact) {
                    mig.asked_for_email = Some(email.clone());
                    mig.asked_at_ms = Some(now);
                    let _ = q::save_json(&q::migration_path(state), &mig);
                }
            }
        }
    }
}

fn apply_notes(
    state: &Path,
    cfg: &Config,
    snap: &AgyQuotaSnapshot,
    notes: &[PolicyNote],
    now: i64,
) {
    let mut pause = q::DispatchPause::default();
    for n in notes {
        let PolicyNote::BothExhausted { email, slot_ids } = n;
        let until = snap
            .account(email)
            .and_then(|a| {
                [
                    a.family_reset_at(Family::Gemini),
                    a.family_reset_at(Family::Claude),
                ]
                .into_iter()
                .flatten()
                .min()
            })
            .unwrap_or(now + 30 * 60_000);
        for id in slot_ids {
            pause.slots.insert(id.clone(), until);
        }
        let is_active_acct = snap
            .active_email()
            .is_some_and(|a| a.eq_ignore_ascii_case(email));
        if !is_active_acct {
            let key = format!("both:{}:{}", q::account_key(email), until / 3_600_000);
            let eta = human_eta(until - now);
            let body = tr!(
                format!(
                    "The agy account {} is out of both Gemini and Claude quota; I've paused sending work to its {} session(s) (back in about {eta}). Once you sign in to another account I can move them over.",
                    q::mask_email(email),
                    slot_ids.len()
                ),
                format!(
                    "agy 账号 {} 的 Gemini 和 Claude 额度都用完了，它上面的 {} 个会话我先暂停派活（大约 {eta}后恢复）。你换个账号登录后，我可以把它们切过去。",
                    q::mask_email(email),
                    slot_ids.len()
                )
            );
            let fact = format!("{body}\n{MIGRATE_NOTE}");
            alert_once(state, cfg, &key, &body, &fact);
        }
    }
    let path = q::dispatch_pause_path(state);
    if pause.slots.is_empty() {
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    } else {
        let _ = q::save_json(&path, &pause);
    }
}

fn execute_actions(
    state: &Path,
    cfg: &Config,
    live: &[LiveAgy],
    snap: &AgyQuotaSnapshot,
    actions: Vec<AgyAction>,
    report: &mut Vec<Value>,
) {
    let active = snap.active_email().map(str::to_string);
    for action in actions.into_iter().take(MAX_ACTIONS_PER_PASS) {
        match action {
            AgyAction::SwitchModel {
                slot_id,
                name,
                from_model,
                to_model,
                kind,
                original_reset_at_ms,
                nudge,
                claude_5h_remaining,
            } => {
                let Some(l) = live.iter().find(|l| l.slot.slot_id == slot_id) else {
                    continue;
                };
                let now = now_ms();
                let res = switch_model(&l.slot, &to_model);
                let mut fo: FailoverStore = q::load_json(&q::failover_path(state));
                match res {
                    Ok(_) => {
                        let from = from_model.clone().unwrap_or_default();
                        match kind {
                            SwitchKind::Failover => {
                                fo.slots
                                    .entry(slot_id.clone())
                                    .or_insert_with(|| FailoverRecord {
                                        name: name.clone(),
                                        original_model: from.clone(),
                                        switched_to: to_model.clone(),
                                        at_ms: now,
                                        email: snap
                                            .sessions
                                            .iter()
                                            .find(|s| {
                                                s.slot_id.as_deref() == Some(slot_id.as_str())
                                            })
                                            .and_then(|s| s.email.clone()),
                                        original_reset_at_ms,
                                    })
                                    .switched_to
                                    .clone_from(&to_model);
                            }
                            SwitchKind::SwitchBack => {
                                fo.slots.remove(&slot_id);
                            }
                        }
                        fo.push_event(FailoverEvent {
                            session: name.clone(),
                            from: from.clone(),
                            to: to_model.clone(),
                            at_ms: now,
                            kind: if kind == SwitchKind::Failover {
                                "failover".into()
                            } else {
                                "switch_back".into()
                            },
                        });
                        let _ = q::save_json(&q::failover_path(state), &fo);
                        q::journal(
                            state,
                            now,
                            if kind == SwitchKind::Failover {
                                "failover"
                            } else {
                                "switch_back"
                            },
                            json!({ "slot_id": slot_id, "from": from, "to": to_model }),
                        );
                        if kind == SwitchKind::Failover {
                            if q::model_family(&to_model) == Family::Claude {
                                let p = claude_5h_remaining.map(pct);
                                let body = tr!(
                                    format!(
                                        "{name} ran out of Gemini quota, so I switched it to {to_model} for now. Claude quota is small ({} left in the 5-hour window) and lasts maybe half an hour; best to sign in to an account with Gemini quota soon.",
                                        p.map(|p| format!("{p}%")).unwrap_or_else(|| "little".into())
                                    ),
                                    format!(
                                        "「{name}」的 Gemini 额度用完了，我先临时把它切到 {to_model} 顶一下。不过 Claude 额度很少（5 小时额度还剩 {}），大概只够撑半小时左右，最好尽快换个有 Gemini 额度的账号登录。",
                                        p.map(|p| format!("{p}%")).unwrap_or_else(|| "不多".into())
                                    )
                                );
                                let key = format!("stopgap:{slot_id}:{}", now / 3_600_000);
                                alert_once(
                                    state,
                                    cfg,
                                    &key,
                                    &body,
                                    &format!("{body}\n{MIGRATE_NOTE}"),
                                );
                            }
                            if nudge {
                                std::thread::sleep(Duration::from_secs(2));
                                let _ = send_to(&slot_id, &nudge_message());
                            }
                        }
                        report.push(json!({ "action": "switch", "session": name, "to": to_model, "ok": true }));
                    }
                    Err(e) => {
                        q::journal(
                            state,
                            now,
                            "switch_failed",
                            json!({ "slot_id": slot_id, "to": to_model, "error": format!("{e:#}") }),
                        );
                        report.push(json!({ "action": "switch", "session": name, "to": to_model, "ok": false }));
                    }
                }
            }
            AgyAction::Migrate {
                slot_id,
                name,
                nudge,
            } => {
                let (Some(l), Some(email)) = (
                    live.iter().find(|l| l.slot.slot_id == slot_id),
                    active.as_deref(),
                ) else {
                    continue;
                };
                match migrate_one(state, cfg, &l.slot, email, l.managed.cron, nudge) {
                    Ok(_) => {
                        let body = tr!(
                            format!(
                                "{name} ran out of quota on the old agy account, so I moved it to the new one ({}); its conversation carried over.",
                                q::mask_email(email)
                            ),
                            format!(
                                "「{name}」在旧账号上额度用完了，我已经把它切到新账号（{}）继续干活，上下文都在。",
                                q::mask_email(email)
                            )
                        );
                        let key = format!("moved:{slot_id}:{}", q::account_key(email));
                        alert_once(state, cfg, &key, &body, &body);
                        report.push(json!({ "action": "migrate", "session": name, "ok": true }));
                    }
                    Err(e) => {
                        q::journal(
                            state,
                            now_ms(),
                            "migrate_failed",
                            json!({ "slot_id": slot_id, "error": format!("{e:#}") }),
                        );
                        report.push(json!({ "action": "migrate", "session": name, "ok": false }));
                    }
                }
            }
        }
    }
}

fn run_queue(
    state: &Path,
    cfg: &Config,
    live: &[LiveAgy],
    snap: &AgyQuotaSnapshot,
    report: &mut Vec<Value>,
) {
    let mut mig: MigrationStore = q::load_json(&q::migration_path(state));
    if mig.queued.is_empty() {
        return;
    }
    let Some(active) = snap.active_email().map(str::to_string) else {
        return;
    };
    let approved = mig
        .approved_for_email
        .as_deref()
        .is_some_and(|e| e.eq_ignore_ascii_case(&active));
    if !approved {
        return;
    }
    let mut keep = Vec::new();
    let mut moved = 0usize;
    // Moss last.
    let mut queue = mig.queued.clone();
    queue.sort_by_key(|id| {
        live.iter()
            .any(|l| &l.slot.slot_id == id && l.slot.is_moss())
    });
    for id in queue {
        let Some(view) = snap
            .sessions
            .iter()
            .find(|s| s.slot_id.as_deref() == Some(id.as_str()))
        else {
            continue; // gone
        };
        if !view.stale_account {
            continue; // already moved
        }
        let Some(l) = live.iter().find(|l| l.slot.slot_id == id) else {
            continue;
        };
        if view.busy || moved >= 2 || (view.cron > 0 && !mig.include_cron) {
            keep.push(id);
            continue;
        }
        match migrate_one(state, cfg, &l.slot, &active, l.managed.cron, false) {
            Ok(_) => {
                moved += 1;
                report
                    .push(json!({ "action": "migrate_queued", "session": view.name, "ok": true }));
            }
            Err(e) => {
                q::journal(
                    state,
                    now_ms(),
                    "migrate_failed",
                    json!({ "slot_id": id, "error": format!("{e:#}") }),
                );
                keep.push(id);
            }
        }
    }
    mig.queued = keep;
    let _ = q::save_json(&q::migration_path(state), &mig);
}

/// `cc-moss agy autopilot`: one pass of sensing, alerts, failover and queued
/// migrations. The daemon runs it every minute in the background.
pub fn autopilot_cli(json_out: bool) -> Result<()> {
    let state = store_dir::state_dir();
    let cfg = Config::load().unwrap_or_default();
    let Some(_lock) = AgyLock::try_acquire(&state, Duration::ZERO) else {
        if json_out {
            println!("{}", json!({ "schema": 1, "skipped": "locked" }));
        }
        return Ok(());
    };
    let report = autopilot_pass(&state, &cfg);
    if json_out {
        println!("{}", json!({ "schema": 1, "actions": report }));
    }
    Ok(())
}

fn autopilot_pass(state: &Path, cfg: &Config) -> Vec<Value> {
    let now = now_ms();
    let data_dir = agy_data_dir(cfg);
    let cred_status = super::install::local_agy_credentials_status_in(data_dir.as_deref());
    let mut login_state: LoginState = q::load_json(&q::login_state_path(state));
    let mut report = Vec::new();

    let live = live_agy_sessions(state, cfg, true);
    let first = snapshot_now_with_status(state, data_dir.as_deref(), cred_status, &live);
    let (eff_login, is_logged_out) =
        effective_logged_out_state(&login_state, data_dir.as_deref(), cred_status, &first, now);

    if is_logged_out && !login_state.logged_out {
        let _ = q::save_json(&q::login_state_path(state), &eff_login);
        let _ = std::fs::remove_file(q::probe_path(state));
        let masked = eff_login
            .last_email
            .as_deref()
            .map(q::mask_email)
            .unwrap_or_else(|| "***".into());
        let acct_key = eff_login
            .last_email
            .as_deref()
            .map(q::account_key)
            .unwrap_or_else(|| "none".into());
        q::journal(state, now, "logged_out", json!({ "email_masked": masked }));
        let body = tr!(
            format!(
                "I noticed local Antigravity ({masked}) signed out; I'm waiting for you to sign back in."
            ),
            format!(
                "我检测到本机 Antigravity（{masked}）已退出登录，正在等你重新登录。"
            )
        );
        let key = format!("logged_out:{acct_key}:{}", now / 3_600_000);
        alert_once(state, cfg, &key, &body, &body);
        report.push(json!({ "action": "logged_out", "email_masked": masked }));
        login_state = eff_login;
    }

    let banner_slots = sense_hits(state, cfg, &live, &first, now);
    let mut snap = snapshot_now_with_status(state, data_dir.as_deref(), cred_status, &live);

    // Authoritative probe cadence:
    // - While signed out (`is_logged_out` or credentials unavailable to this process):
    //   never spawn headless probes (would hit OAuth).
    // - While quota-hibernating: every 5 minutes (auto-wakes promptly).
    // - After re-login or when active account has no reading at all: immediately
    //   on first tick so quiet hosts detect account/quota changes promptly.
    // - Otherwise: every 20 minutes when the active reading is stale.
    let quota_hibernating = q::is_quota_hibernating(state, now);
    let active_acct = snap.active_account();
    let login_at = snap.active_login.as_ref().map(|l| l.at_ms).unwrap_or(0);
    let last_auth_completed = data_dir
        .as_deref()
        .and_then(|d| q::scan_logs(d, now).last_auth_completed_at_ms);
    let last_probe_at = probe_last_at_ms(state);
    let needs_probe = if cred_status != AgyCredentialStatus::Present || is_logged_out {
        false
    } else if quota_hibernating {
        probe_due_interval(state, now, PROBE_HIBERNATE_EVERY_MS)
    } else if login_state.logged_out {
        let out_at = login_state.logged_out_at_ms.unwrap_or(0);
        last_probe_at.is_none_or(|at| at < out_at || now.saturating_sub(at) >= PROBE_AUTO_EVERY_MS)
    } else if snap.active_login.is_none() {
        let auth_at = last_auth_completed.unwrap_or(0);
        last_probe_at.is_none_or(|at| at < auth_at || now.saturating_sub(at) >= PROBE_AUTO_EVERY_MS)
    } else if active_acct.is_some_and(|a| a.observed_at_ms.is_none()) {
        last_probe_at
            .is_none_or(|at| at < login_at || now.saturating_sub(at) >= PROBE_AUTO_EVERY_MS)
    } else {
        let reading_stale = active_acct.is_none_or(|a| {
            a.observed_at_ms
                .is_none_or(|obs| now.saturating_sub(obs) >= PROBE_AUTO_EVERY_MS)
        });
        reading_stale && probe_due_interval(state, now, PROBE_AUTO_EVERY_MS)
    };
    if needs_probe {
        let ok = probe_with_cfg(state, cfg).unwrap_or(false);
        report.push(json!({ "action": "probe", "ok": ok }));
        if ok {
            snap = snapshot_now_with_status(state, data_dir.as_deref(), cred_status, &live);
        }
    }

    send_alerts(state, cfg, &snap, now);
    let failover: FailoverStore = q::load_json(&q::failover_path(state));
    let out = q::plan_failover(&PolicyInput {
        snapshot: &snap,
        failover: &failover,
        auto_failover: cfg.agy.auto_model_failover,
        auto_switch_back: cfg.agy.auto_switch_back,
        banner_slots: &banner_slots,
    });
    apply_notes(state, cfg, &snap, &out.notes, now);
    execute_actions(state, cfg, &live, &snap, out.actions, &mut report);
    run_queue(state, cfg, &live, &snap, &mut report);

    let next_hib = evaluate_and_apply_hibernation(state, cfg, &live, &snap, now_ms());
    if next_hib.active {
        report.push(json!({
            "action": "hibernate",
            "active": true,
            "paused_sessions": next_hib.paused_sessions,
        }));
    }
    report
}

/// The daemon's handle on the background autopilot pass.
#[derive(Default)]
pub struct AutopilotRunner {
    child: Option<std::process::Child>,
    last: Option<Instant>,
}

const AUTOPILOT_EVERY: Duration = Duration::from_secs(60);

impl AutopilotRunner {
    /// Non-blocking child reap so Steward daemons never leave `<defunct>` children
    /// between 60-second ticks.
    pub fn reap_finished(&mut self) {
        if let Some(child) = self.child.as_mut() {
            if !matches!(child.try_wait(), Ok(None)) {
                self.child = None;
            }
        }
    }

    /// Start a pass when due and none is running. Cheap when nothing is due.
    pub fn tick(&mut self, now: Instant, cfg: &Config) {
        self.reap_finished();
        if self.child.is_some() {
            return;
        }
        if self
            .last
            .is_some_and(|l| now.duration_since(l) < AUTOPILOT_EVERY)
        {
            return;
        }
        self.last = Some(now);
        if !agy_data_dir(cfg).is_some_and(|d| d.is_dir()) {
            return;
        }
        let Ok(exe) = exe_path() else { return };
        self.child = Command::new(exe)
            .args(["agy", "autopilot"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake agy pane that behaves like the real picker.
    struct FakePicker {
        model: String,
        input: String,
        picker: bool,
        search: String,
        offered: Vec<&'static str>,
        busy: bool,
        typed: Vec<String>,
    }

    impl FakePicker {
        fn new(model: &str) -> Self {
            FakePicker {
                model: model.into(),
                input: String::new(),
                picker: false,
                search: String::new(),
                offered: q::KNOWN_MODELS.to_vec(),
                busy: false,
                typed: Vec::new(),
            }
        }
    }

    impl PaneKeys for FakePicker {
        fn screen(&mut self) -> Result<String> {
            let rule = "─".repeat(40);
            if self.picker {
                let sel = self
                    .offered
                    .iter()
                    .find(|m| m.to_lowercase().contains(&self.search.to_lowercase()))
                    .map(|m| format!("> {m}"))
                    .unwrap_or_default();
                return Ok(format!("Switch Model\nSearch: {}\n{sel}\n", self.search));
            }
            let working = if self.busy {
                "✻ Thinking… (esc to cancel)\n"
            } else {
                ""
            };
            Ok(format!(
                "history\n{working}{rule}\n> {}\n{rule}\n  7d 50%\n{}  Medium\n",
                self.input, self.model
            ))
        }
        fn text(&mut self, text: &str) -> Result<()> {
            self.typed.push(text.into());
            if self.picker {
                self.search.push_str(text);
            } else {
                self.input.push_str(text);
            }
            Ok(())
        }
        fn key(&mut self, key: &str) -> Result<()> {
            self.typed.push(format!("<{key}>"));
            match key {
                "Enter" if self.picker => {
                    if let Some(m) = self
                        .offered
                        .iter()
                        .find(|m| m.to_lowercase().contains(&self.search.to_lowercase()))
                    {
                        self.model = (*m).to_string();
                    }
                    self.picker = false;
                    self.search.clear();
                }
                "Enter" => {
                    if self.input == "/model" {
                        self.picker = true;
                    }
                    self.input.clear();
                }
                "Escape" => {
                    self.picker = false;
                    self.search.clear();
                }
                _ => {}
            }
            Ok(())
        }
        fn sleep(&mut self, _d: Duration) {}
    }

    #[test]
    fn drives_picker_and_verifies_statusline() {
        let mut p = FakePicker::new("Gemini 4 Neon");
        assert_eq!(
            drive_model_picker(&mut p, "Claude Opus 5.5").unwrap(),
            Switched::Switched
        );
        assert_eq!(p.model, "Claude Opus 5.5");
        assert_eq!(p.typed[0], "/model");
        assert_eq!(
            drive_model_picker(&mut p, "Claude Opus 5.5").unwrap(),
            Switched::Already
        );
    }

    #[test]
    fn picker_cancels_when_model_missing_and_refuses_busy() {
        let mut p = FakePicker::new("Gemini 4 Neon");
        p.offered = vec!["Gemini 4 Neon"];
        assert!(drive_model_picker(&mut p, "Claude Opus 5.5").is_err());
        assert!(!p.picker, "Escape closed the picker");
        assert!(p.typed.iter().filter(|t| *t == "<Escape>").count() >= 2);
        let mut busy = FakePicker::new("Gemini 4 Neon");
        busy.busy = true;
        assert!(drive_model_picker(&mut busy, "Claude Opus 5.5").is_err());
        assert!(busy.typed.is_empty(), "nothing typed into a busy session");
        let mut draft = FakePicker::new("Gemini 4 Neon");
        draft.input = "half typed".into();
        assert!(drive_model_picker(&mut draft, "Claude Opus 5.5").is_err());
        assert_eq!(draft.typed.len(), 0);
    }

    #[test]
    fn chained_command_gets_stdin_and_returns_stdout() {
        let out = run_chained("tr a-z A-Z", b"hello", Duration::from_secs(2)).unwrap();
        assert_eq!(out, b"HELLO");
        // A broken command returns empty output, not an error.
        let out = run_chained("/nonexistent/thing", b"x", Duration::from_secs(2)).unwrap();
        assert!(out.is_empty());
        // A hanging command is cut off at the timeout.
        let t = Instant::now();
        let out = run_chained("sleep 5; echo late", b"", Duration::from_millis(300)).unwrap();
        assert!(t.elapsed() < Duration::from_secs(2));
        assert!(out.is_empty());
    }

    #[test]
    fn human_eta_rounds() {
        let _ = human_eta(2 * 86_400_000);
        assert!(human_eta(2 * 86_400_000).starts_with('2'));
        assert!(human_eta(5 * 3_600_000).starts_with('5'));
        assert!(human_eta(30 * 60_000).starts_with("30"));
    }

    #[test]
    fn fast_probe_strips_ssh_env_and_hibernation_enters_and_wakes() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();

        // Seed prior telemetry with plan_tier so try_fast_probe preserves it.
        let prior = q::TelemetryRecord {
            schema: q::SCHEMA,
            observed_at_ms: now_ms() - 60_000,
            email: Some("alice@example.com".into()),
            plan_tier: Some("Google AI Ultra".into()),
            ..q::TelemetryRecord::default()
        };
        q::save_json(&q::telemetry_dir(&state).join("conv-prior.json"), &prior).unwrap();

        // Fake `agy` binary that verifies SSH_* vars were stripped.
        let fake_agy = dir.path().join("fake-agy");
        std::fs::write(
            &fake_agy,
            "#!/bin/sh\n\
             if [ -n \"$SSH_CONNECTION\" ] || [ -n \"$SSH_CLIENT\" ] || [ -n \"$SSH_TTY\" ]; then\n\
               echo 'SSH env leaked' >&2\n\
               exit 2\n\
             fi\n\
             if [ \"$1\" = \"usage\" ]; then\n\
               printf 'Gemini Models\\tWeekly Limit Remaining\\t0%%\\t2099-12-20T06:23:31Z\\n'\n\
               printf 'Gemini Models\\tFive Hour Limit Remaining\\tdisabled\\n'\n\
               printf 'Claude and GPT models\\tWeekly Limit Remaining\\t0%%\\t2099-12-19T12:00:00Z\\n'\n\
               exit 0\n\
             fi\n\
             if [ \"$1\" = \"login\" ] && [ \"$2\" = \"--status\" ]; then\n\
               echo 'Signed in as alice@example.com (Google AI Ultra)'\n\
               exit 0\n\
             fi\n\
             exit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake_agy, std::fs::Permissions::from_mode(0o755)).unwrap();

        let agy_cfg_dir = dir.path().join("gemini");
        let agy_data = agy_cfg_dir.join("antigravity-cli");
        std::fs::create_dir_all(&agy_data).unwrap();
        std::fs::write(
            agy_data.join("antigravity-oauth-token-unified"),
            "test-token",
        )
        .unwrap();

        let mut cfg = Config::default();
        cfg.agy.config_dir = Some(agy_cfg_dir.to_string_lossy().into_owned());
        let rec = try_fast_probe(&state, &cfg, &fake_agy).expect("fast probe should parse usage");
        assert_eq!(rec.email.as_deref(), Some("alice@example.com"));
        assert_eq!(rec.plan_tier.as_deref(), Some("Google AI Ultra"));
        assert!(rec.probe);
        assert_eq!(rec.buckets["gemini_weekly"].remaining_fraction, 0.0);
        assert!(rec.buckets["gemini_5h"].disabled);
        assert_eq!(rec.buckets["claude_weekly"].remaining_fraction, 0.0);
        assert!(q::probe_path(&state).is_file());
        assert!(q::telemetry_dir(&state).join("probe.json").is_file());

        // Evaluate hibernation -> should enter active hibernation.
        let now = now_ms();
        let snap = snapshot_now(&state, &cfg, &[]);
        let hib = evaluate_and_apply_hibernation(&state, &cfg, &[], &snap, now);
        assert!(hib.active);
        assert!(is_quota_hibernating(&state));
        assert_eq!(hib.plan_tier.as_deref(), Some("Google AI Ultra"));
        let api = hibernation_api_value(&state);
        assert_eq!(api["active"], true);
        assert_eq!(api["email_masked"], "a**ce@example.com");
        assert!(!api.to_string().contains("alice@example.com"));

        // Overwrite probe with recovered quota -> should wake up.
        let mut recovered = rec;
        recovered.observed_at_ms = now + 5_000;
        recovered
            .buckets
            .get_mut("claude_weekly")
            .unwrap()
            .remaining_fraction = 0.75;
        q::save_json(&q::probe_path(&state), &recovered).unwrap();
        q::save_json(&q::telemetry_dir(&state).join("probe.json"), &recovered).unwrap();

        let snap2 = snapshot_now(&state, &cfg, &[]);
        let hib2 = evaluate_and_apply_hibernation(&state, &cfg, &[], &snap2, now + 5_000);
        assert!(!hib2.active);
        assert!(!is_quota_hibernating(&state));
        assert_eq!(hib2.last_woke_at_ms, Some(now + 5_000));
    }

    fn write_test_auth_log(data_dir: &Path, email: &str, now: i64) {
        let log_dir = data_dir.join("log");
        std::fs::create_dir_all(&log_dir).unwrap();
        let secs = (now / 1000 - 30) as libc::time_t;
        // SAFETY: localtime_r initializes a zeroed stack `tm`.
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&secs, &mut tm);
            tm
        };
        let stamp = format!(
            "I{:02}{:02} {:02}:{:02}:{:02}.000000",
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        );
        std::fs::write(
            log_dir.join("cli-20990101_000000.log"),
            format!(
                "{stamp}     351 server_oauth.go:382] applyAuthResult: email={email}, authMethod=consumer, quotaProject=\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn resolve_active_login_requires_credentials_and_accepts_unified_token() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let gemini_dir = dir.path().join("gemini");
        let data_dir = gemini_dir.join("antigravity-cli");
        std::fs::create_dir_all(&data_dir).unwrap();

        let mut cfg = Config::default();
        cfg.agy.config_dir = Some(gemini_dir.to_string_lossy().into_owned());

        let now = now_ms();
        write_test_auth_log(&data_dir, "alice@example.com", now);
        let stale_probe = q::TelemetryRecord {
            schema: q::SCHEMA,
            observed_at_ms: now - 5_000,
            email: Some("bob@example.com".into()),
            probe: true,
            ..q::TelemetryRecord::default()
        };
        q::save_json(&q::probe_path(&state), &stale_probe).unwrap();

        // Missing credentials -> must NEVER fall back to historical log or stale probe.json.
        assert_eq!(resolve_active_login(&state, &cfg, now), None);

        // Once antigravity-oauth-token-unified exists, login resolves cleanly.
        std::fs::write(
            data_dir.join("antigravity-oauth-token-unified"),
            "unified-token-placeholder",
        )
        .unwrap();
        let resolved = resolve_active_login(&state, &cfg, now)
            .expect("should resolve login when unified token exists");
        assert_eq!(resolved.email, "bob@example.com");

        // Removing stale probe.json falls back to the auth log while credentials exist.
        std::fs::remove_file(q::probe_path(&state)).unwrap();
        let from_log = resolve_active_login(&state, &cfg, now)
            .expect("should resolve login from auth log when unified token exists");
        assert_eq!(from_log.email, "alice@example.com");
    }

    #[test]
    fn quota_watch_warns_when_logged_out_and_autopilot_cleans_stale_probe() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let gemini_dir = dir.path().join("gemini");
        let data_dir = gemini_dir.join("antigravity-cli");
        std::fs::create_dir_all(&data_dir).unwrap();

        let mut cfg = Config::default();
        cfg.agy.config_dir = Some(gemini_dir.to_string_lossy().into_owned());

        // Never logged in -> quota_watch stays silent ("ok", None).
        assert_eq!(quota_watch(&state, &cfg), ("ok".into(), None));

        // Seed previous signed-in state + stale probe.json, but NO credentials on disk.
        let now = now_ms();
        write_test_auth_log(&data_dir, "alice@example.com", now);
        q::save_json(
            &q::login_state_path(&state),
            &LoginState {
                last_email: Some("alice@example.com".into()),
                detected_at_ms: Some(now - 60_000),
                auth_method: Some("consumer".into()),
                previous_email: None,
                logged_out: false,
                logged_out_at_ms: None,
            },
        )
        .unwrap();
        q::save_json(
            &q::probe_path(&state),
            &q::TelemetryRecord {
                schema: q::SCHEMA,
                observed_at_ms: now - 10_000,
                email: Some("alice@example.com".into()),
                probe: true,
                ..q::TelemetryRecord::default()
            },
        )
        .unwrap();

        // Autopilot detects logout, removes stale probe.json, journals & persists logged_out=true.
        let report = autopilot_pass(&state, &cfg);
        assert!(
            report.iter().any(|r| r["action"] == "logged_out"),
            "expected logged_out action in report: {report:?}"
        );
        assert!(
            !report.iter().any(|r| r["action"] == "probe"),
            "must skip headless probe while logged out: {report:?}"
        );
        assert!(
            !q::probe_path(&state).exists(),
            "stale probe.json must be removed on logout"
        );
        let ls: LoginState = q::load_json(&q::login_state_path(&state));
        assert!(ls.logged_out);
        assert!(ls.logged_out_at_ms.is_some());

        // quota_watch reports warn with signed-out summary.
        let (status, summary) = quota_watch(&state, &cfg);
        assert_eq!(status, "warn");
        let msg = summary.expect("expected signed-out summary");
        assert!(
            msg.contains("signed out") || msg.contains("已退出登录"),
            "unexpected summary: {msg}"
        );

        // Re-login with unified token clears logged_out flag via send_alerts.
        std::fs::write(
            data_dir.join("antigravity-oauth-token-unified"),
            "restored-token",
        )
        .unwrap();
        let snap = snapshot_now(&state, &cfg, &[]);
        assert_eq!(snap.active_email(), Some("alice@example.com"));
        send_alerts(&state, &cfg, &snap, now + 10_000);
        let cleared: LoginState = q::load_json(&q::login_state_path(&state));
        assert!(!cleared.logged_out);
        assert_eq!(cleared.logged_out_at_ms, None);
    }

    #[test]
    fn queued_restart_message_classifier_and_presence_filter_work() {
        assert!(is_queued_restart_message(
            "01ABC 正在干活，这一轮结束后重开。"
        ));
        assert!(is_queued_restart_message(
            "worker is working; it restarts when this turn is done."
        ));
        assert!(is_queued_restart_message(
            "worker is being restarted already; it is in the queue."
        ));
        assert!(!is_queued_restart_message("已在原窗格启动"));
    }

    #[test]
    fn explicit_logout_log_overrides_stale_creds_and_probe_until_relogin() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let gemini_dir = dir.path().join("gemini");
        let data_dir = gemini_dir.join("antigravity-cli");
        let log_dir = data_dir.join("log");
        std::fs::create_dir_all(&log_dir).unwrap();

        let mut cfg = Config::default();
        cfg.agy.config_dir = Some(gemini_dir.to_string_lossy().into_owned());

        // Simulate stale credential file still present (e.g. stale Keychain item)
        // AND stale probe.json from before logout.
        std::fs::write(
            data_dir.join("antigravity-oauth-token-unified"),
            "stale-cred-placeholder",
        )
        .unwrap();
        let now = now_ms();
        let format_glog = |ms: i64| -> String {
            let secs = (ms / 1000) as libc::time_t;
            let tm = unsafe {
                let mut tm: libc::tm = std::mem::zeroed();
                libc::localtime_r(&secs, &mut tm);
                tm
            };
            format!(
                "I{:02}{:02} {:02}:{:02}:{:02}.000000",
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
                tm.tm_sec
            )
        };
        let t_login = now - 60_000;
        let t_probe = now - 40_000;
        let t_logout = now - 20_000;
        std::fs::write(
            log_dir.join("cli-20990101_000000.log"),
            format!(
                "{} 100 server_oauth.go:382] applyAuthResult: email=alice@example.com, authMethod=consumer, quotaProject=\n\
                 {} 100 auth_manager.go:574] Logging out current user\n",
                format_glog(t_login),
                format_glog(t_logout),
            ),
        )
        .unwrap();
        q::save_json(
            &q::probe_path(&state),
            &q::TelemetryRecord {
                schema: q::SCHEMA,
                observed_at_ms: t_probe,
                email: Some("alice@example.com".into()),
                probe: true,
                ..q::TelemetryRecord::default()
            },
        )
        .unwrap();

        // Even with stale creds + stale probe.json + no prior login-state.json:
        // explicit logout log makes active_login=None, accounts_api logged_out=true,
        // quota_watch=warn, and autopilot logs logged_out & skips probe.
        assert_eq!(resolve_active_login(&state, &cfg, now), None);
        let api = accounts_api_value(&state, &cfg);
        assert_eq!(api["logged_out"], true);
        assert_eq!(api["active_login"], Value::Null);
        assert_eq!(api["last_known_email_masked"], "a**ce@example.com");

        let (watch_status, _) = quota_watch(&state, &cfg);
        assert_eq!(watch_status, "warn");

        let report = autopilot_pass(&state, &cfg);
        assert!(
            report.iter().any(|r| r["action"] == "logged_out"),
            "expected logged_out transition: {report:?}"
        );
        assert!(
            !report.iter().any(|r| r["action"] == "probe"),
            "must skip probe while explicitly logged out: {report:?}"
        );
        assert!(!q::probe_path(&state).exists());

        // Newer login after logout restores active_login immediately.
        let t_relogin = now - 5_000;
        std::fs::write(
            log_dir.join("cli-20990101_000100.log"),
            format!(
                "{} 200 server_oauth.go:382] applyAuthResult: email=bob@example.com, authMethod=consumer, quotaProject=\n",
                format_glog(t_relogin),
            ),
        )
        .unwrap();
        let resolved = resolve_active_login(&state, &cfg, now)
            .expect("newer applyAuthResult must recover active login");
        assert_eq!(resolved.email, "bob@example.com");
        let api2 = accounts_api_value(&state, &cfg);
        assert_eq!(api2["logged_out"], false);
        assert_eq!(api2["active_login"]["email_masked"], "b***@example.com");
    }

    #[test]
    fn keychain_unreadable_preserves_aqua_signed_in_state_and_honors_explicit_logout() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let gemini_dir = dir.path().join("gemini");
        let data_dir = gemini_dir.join("antigravity-cli");
        std::fs::create_dir_all(&data_dir).unwrap();

        let now = now_ms();
        // Aqua daemon persisted signed-in state + fresh probe.json, no flat token file
        // (credentials live in macOS login Keychain, unreadable from SSH Background session).
        let stored_signed_in = LoginState {
            last_email: Some("alice@example.com".into()),
            detected_at_ms: Some(now - 60_000),
            auth_method: Some("consumer".into()),
            previous_email: None,
            logged_out: false,
            logged_out_at_ms: None,
        };
        q::save_json(&q::login_state_path(&state), &stored_signed_in).unwrap();
        q::save_json(
            &q::probe_path(&state),
            &q::TelemetryRecord {
                schema: q::SCHEMA,
                observed_at_ms: now - 10_000,
                email: Some("alice@example.com".into()),
                probe: true,
                ..q::TelemetryRecord::default()
            },
        )
        .unwrap();

        let login = resolve_active_login_with_status(
            &state,
            Some(&data_dir),
            AgyCredentialStatus::KeychainUnreadable,
            now,
        )
        .expect("KeychainUnreadable must preserve Aqua-signed-in active login");
        assert_eq!(login.email, "alice@example.com");

        let snap = snapshot_now_with_status(
            &state,
            Some(&data_dir),
            AgyCredentialStatus::KeychainUnreadable,
            &[],
        );
        let (_, is_out) = effective_logged_out_state(
            &stored_signed_in,
            Some(&data_dir),
            AgyCredentialStatus::KeychainUnreadable,
            &snap,
            now,
        );
        assert!(
            !is_out,
            "SSH KeychainUnreadable must never falsely report logged_out=true"
        );

        // If Aqua daemon itself persisted logged_out=true, SSH still reports logged_out=true.
        let stored_logged_out = LoginState {
            logged_out: true,
            logged_out_at_ms: Some(now - 5_000),
            ..stored_signed_in.clone()
        };
        q::save_json(&q::login_state_path(&state), &stored_logged_out).unwrap();
        assert_eq!(
            resolve_active_login_with_status(
                &state,
                Some(&data_dir),
                AgyCredentialStatus::KeychainUnreadable,
                now
            ),
            None
        );
        let snap_out = snapshot_now_with_status(
            &state,
            Some(&data_dir),
            AgyCredentialStatus::KeychainUnreadable,
            &[],
        );
        let (_, is_out2) = effective_logged_out_state(
            &stored_logged_out,
            Some(&data_dir),
            AgyCredentialStatus::KeychainUnreadable,
            &snap_out,
            now,
        );
        assert!(is_out2);

        // Explicit `/logout` in cli*.log ALWAYS wins even under KeychainUnreadable.
        q::save_json(&q::login_state_path(&state), &stored_signed_in).unwrap();
        let format_glog = |ms: i64| -> String {
            let secs = (ms / 1000) as libc::time_t;
            let tm = unsafe {
                let mut tm: libc::tm = std::mem::zeroed();
                libc::localtime_r(&secs, &mut tm);
                tm
            };
            format!(
                "I{:02}{:02} {:02}:{:02}:{:02}.000000",
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
                tm.tm_sec
            )
        };
        let log_dir = data_dir.join("log");
        std::fs::create_dir_all(&log_dir).unwrap();
        std::fs::write(
            log_dir.join("cli-20990101_000200.log"),
            format!(
                "{} 100 auth_manager.go:195] Logging out current user\n",
                format_glog(now - 2_000),
            ),
        )
        .unwrap();
        assert_eq!(
            resolve_active_login_with_status(
                &state,
                Some(&data_dir),
                AgyCredentialStatus::KeychainUnreadable,
                now
            ),
            None
        );
        let snap_log_out = snapshot_now_with_status(
            &state,
            Some(&data_dir),
            AgyCredentialStatus::KeychainUnreadable,
            &[],
        );
        let (_, is_out3) = effective_logged_out_state(
            &stored_signed_in,
            Some(&data_dir),
            AgyCredentialStatus::KeychainUnreadable,
            &snap_log_out,
            now,
        );
        assert!(is_out3);
    }
}
