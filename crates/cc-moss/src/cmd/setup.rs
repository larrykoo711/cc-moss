//! `cc-moss setup`: register (or remove) the cc-moss hooks in Claude Code's
//! user settings.
//!
//! The file belongs to the user, so this command is deliberately cautious:
//! it refuses to touch a file it cannot parse, shows the exact change first,
//! asks before writing, keeps a backup and replaces the file atomically.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use moss_core::agent::HookKind;
use moss_core::agy_hooks_json;
use moss_core::managed_block;
use moss_core::settings_json::{self, to_claude_string};
use serde_json::{json, Value};

use super::files::{self, read_optional, Change, Removal};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum SetupAgent {
    #[default]
    All,
    Claude,
    Agy,
}

pub struct Options {
    pub dry_run: bool,
    pub yes: bool,
    pub uninstall: bool,
    pub agent: SetupAgent,
    pub settings: Option<PathBuf>,
    pub zshrc: Option<PathBuf>,
    /// Skip installing/removing the bundled `cc-moss-toolkit` skill.
    pub no_skills: bool,
    /// Only install/update (or uninstall) the bundled `cc-moss-toolkit` skill.
    pub skills_only: bool,
    /// Post-upgrade idempotent reconciliation: refresh outdated/broken cc-moss hooks,
    /// managed `cc-moss-toolkit` skill, and stale alias links without touching shell rc
    /// files or creating configs for agents that are not installed.
    pub reconcile: bool,
    /// Say nothing when there is nothing to do (`install --dry-run --json`).
    pub quiet: bool,
}

/// The managed `.zshrc` block where versions before 0.2 kept `t` as a zsh
/// function. `t` is a native alias now; setup takes this block out.
pub(super) const ZSH_TAG: &str = "cc-moss";

pub fn run(opts: Options) -> Result<()> {
    super::skills::refuse_untrusted_skill_write()?;
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    if opts.skills_only {
        let (skill_changes, skill_notes) = if opts.uninstall {
            super::skills::uninstall_changes(opts.agent)?
        } else {
            super::skills::install_changes(opts.agent)?
        };
        changes.extend(skill_changes);
        notes.extend(skill_notes);
        if changes.is_empty() {
            for n in &notes {
                println!("{n}");
            }
            if notes.is_empty() && !opts.quiet {
                println!(
                    "{}",
                    if opts.uninstall {
                        tr!(
                            "No managed cc-moss-toolkit skill to remove.",
                            "没有需要移除的 cc-moss-toolkit skill。"
                        )
                    } else {
                        tr!(
                            "cc-moss-toolkit skill is already up to date.",
                            "cc-moss-toolkit skill 已是最新。"
                        )
                    }
                );
            }
            return Ok(());
        }
        if files::apply(&changes, &notes, opts.dry_run, opts.yes, "setup")? && !opts.dry_run {
            super::skills::prune_empty_dirs(&changes);
        }
        return Ok(());
    }
    if opts.reconcile {
        return run_reconcile(opts);
    }
    let do_claude = opts.agent != SetupAgent::Agy;
    let do_agy = opts.agent != SetupAgent::Claude;
    if do_claude {
        if let Some(c) = settings_change(&opts)? {
            changes.push(c);
        }
    }
    if do_agy {
        if let Some(c) = agy_hooks_change(&opts)? {
            changes.push(c);
        }
        // The agy quota tap (statusline), only once agy has a data dir.
        if opts.settings.is_none() {
            if let Some(c) = super::agy::setup_change(opts.uninstall, opts.dry_run)? {
                changes.push(c);
            }
        }
    }
    if !opts.no_skills && opts.settings.is_none() {
        let (skill_changes, skill_notes) = if opts.uninstall {
            super::skills::uninstall_changes(opts.agent)?
        } else {
            super::skills::install_changes(opts.agent)?
        };
        changes.extend(skill_changes);
        notes.extend(skill_notes);
    }
    if do_claude {
        if let Some(c) = zshrc_change(&opts)? {
            changes.push(c);
        }
        let place = super::alias::Place::detect()?;
        let (alias_changes, alias_notes) = if opts.uninstall {
            super::alias::uninstall_changes(&place, false)?
        } else {
            super::alias::default_changes(&place)?
        };
        let linking = !opts.uninstall && !alias_changes.is_empty();
        changes.extend(alias_changes);
        notes.extend(alias_notes);
        // `t` is a link in ~/.local/bin now, so that directory must be on PATH.
        // For zsh, setup adds the same PATH-only block install uses (shown in the
        // diff like everything else); other shells get a one-line hint.
        let paths = super::install::Paths::detect()?;
        if super::install::zsh_in_use(&paths) {
            changes.extend(zshenv_change(&opts, &paths)?);
        } else if linking {
            notes.extend(super::alias::path_hint(&place));
        }
    }
    if changes.is_empty() {
        for n in &notes {
            println!("{n}");
        }
    }
    if files::apply(&changes, &notes, opts.dry_run, opts.yes, "setup")? {
        if do_claude {
            settle_owned(&changes, opts.settings.as_deref())?;
        }
        if !opts.dry_run {
            super::skills::prune_empty_dirs(&changes);
        }
    }
    Ok(())
}

/// Post-upgrade idempotent reconciliation (`cc-moss setup --reconcile --yes`):
/// - Refreshes Claude hooks only if `~/.claude/settings.json` already exists.
/// - Refreshes AGY hooks only if AGY is detected or `~/.gemini/config/hooks.json` exists.
/// - Syncs managed `cc-moss-toolkit` skill (respecting `skills.json` single-source, zero `.bak`).
/// - Repairs stale/broken cc-moss alias links (`t -> cc-moss`) without touching foreign links
///   or shell rc files.
fn run_reconcile(opts: Options) -> Result<()> {
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    let do_claude = opts.agent != SetupAgent::Agy;
    let do_agy = opts.agent != SetupAgent::Claude;

    if do_claude {
        if let Ok(path) = settings_path(opts.settings.as_deref()) {
            if path.exists() {
                if let Some(c) = settings_change(&opts)? {
                    changes.push(c);
                }
            }
        }
    }
    if do_agy {
        let agy_present = super::launch::agy_bin().is_ok()
            || agy_hooks_json::hooks_path().is_some_and(|p| p.exists());
        if agy_present {
            if let Some(c) = agy_hooks_change(&opts)? {
                changes.push(c);
            }
        }
    }
    if !opts.no_skills && opts.settings.is_none() {
        let (skill_changes, skill_notes) = super::skills::install_changes(opts.agent)?;
        changes.extend(skill_changes);
        notes.extend(skill_notes);
    }

    let applied = if changes.is_empty() {
        true
    } else {
        files::apply(
            &changes,
            &notes,
            opts.dry_run,
            opts.yes,
            "setup --reconcile",
        )?
    };

    if applied && !opts.dry_run {
        if do_claude && !changes.is_empty() {
            settle_owned(&changes, opts.settings.as_deref())?;
        }
        // Repair stale/broken managed alias links (`t -> cc-moss` etc.).
        if let (Ok(place), Ok(config)) = (
            super::alias::Place::detect(),
            moss_core::config::Config::load(),
        ) {
            for line in super::alias::fix_links(&place, &config) {
                if !opts.quiet {
                    println!("{line}");
                }
            }
        }
    } else if changes.is_empty() && !opts.quiet {
        for n in &notes {
            println!("{n}");
        }
    }
    Ok(())
}

/// Quiet in-process idempotent reconciliation for Web Console & background Watch.
/// Returns the list of paths/actions updated.
pub fn reconcile_quiet() -> Result<Vec<String>> {
    let opts = Options {
        dry_run: false,
        yes: true,
        uninstall: false,
        agent: SetupAgent::All,
        settings: None,
        zshrc: None,
        no_skills: false,
        skills_only: false,
        reconcile: true,
        quiet: true,
    };
    let mut changes = Vec::new();
    let mut updated = Vec::new();
    // Self-heal any dangling `*.app/Contents/MacOS/cc-moss-cli` symlinks on PATH first
    // so downstream hook / alias probes resolve a live binary instead of deadlocking.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(app_bundle) = super::app::app_for_cli(&exe) {
            let fixed = super::app::refresh_cli_symlinks(&app_bundle);
            if fixed > 0 {
                updated.push(format!("CLI 软链已自动修复 ({fixed})"));
            }
        }
    }
    if let Ok(path) = settings_path(None) {
        if path.exists() {
            if let Some(c) = settings_change(&opts)? {
                updated.push(c.path.display().to_string());
                changes.push(c);
            }
        }
    }
    let agy_present = super::launch::agy_bin().is_ok()
        || agy_hooks_json::hooks_path().is_some_and(|p| p.exists());
    if agy_present {
        if let Some(c) = agy_hooks_change(&opts)? {
            updated.push(c.path.display().to_string());
            changes.push(c);
        }
    }
    if let Ok((skill_changes, _)) = super::skills::install_changes(SetupAgent::All) {
        for c in &skill_changes {
            updated.push(c.path.display().to_string());
        }
        changes.extend(skill_changes);
    }
    if !changes.is_empty() {
        files::apply_quiet(&changes)?;
        settle_owned(&changes, None)?;
    }
    if let (Ok(place), Ok(config)) = (
        super::alias::Place::detect(),
        moss_core::config::Config::load(),
    ) {
        for line in super::alias::fix_links(&place, &config) {
            updated.push(line);
        }
    }
    Ok(updated)
}

/// Post-update hook/skill/alias reconciliation called by `cc-moss update`.
/// Invokes `<new_exe> setup --reconcile --yes` when available, falling back to
/// `skills::follow_update` for older binaries that predate `--reconcile`.
pub fn follow_update(new_exe: Option<&std::path::Path>) {
    if let Some(exe) = new_exe.filter(|p| p.exists()) {
        let mut cmd = std::process::Command::new(exe);
        cmd.args(["setup", "--reconcile", "--yes"]);
        if let Ok(out) =
            moss_core::command::run_with_timeout(&mut cmd, std::time::Duration::from_secs(15))
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    let t = line.trim();
                    if !t.is_empty() {
                        println!("{t}");
                    }
                }
                return;
            }
        }
    }
    // Fallback for older upgraded binaries or in-process sync.
    if run_reconcile(Options {
        dry_run: false,
        yes: true,
        uninstall: false,
        agent: SetupAgent::All,
        settings: None,
        zshrc: None,
        no_skills: false,
        skills_only: false,
        reconcile: true,
        quiet: true,
    })
    .is_err()
    {
        super::skills::follow_update(new_exe);
    }
}

/// The settings.json at `settings` (default: Claude Code's), through any symlink.
fn settings_path(settings: Option<&std::path::Path>) -> Result<PathBuf> {
    let path = match settings {
        Some(p) => p.to_path_buf(),
        None => default_settings_path()?,
    };
    // Dotfile managers often symlink settings.json; write through the link
    // instead of replacing it with a regular file.
    Ok(fs::canonicalize(&path).unwrap_or(path))
}

pub(super) fn settings_change(opts: &Options) -> Result<Option<Change>> {
    let path = settings_path(opts.settings.as_deref())?;
    let original = read_optional(&path)?;
    let old_doc: Value = match &original {
        Some(text) => serde_json::from_str(text).with_context(|| {
            format!(
                "{} is not valid JSON; refusing to modify it. Fix the file and run setup again",
                path.display()
            )
        })?,
        None => json!({}),
    };
    let with_hooks = if opts.uninstall {
        settings_json::uninstall(&old_doc)?
    } else {
        settings_json::install(&old_doc, &hook_exe()?)?
    };
    // New sessions start in bypass mode (T1.2): without this key each one
    // would first stop on Claude Code's bypass warning, unseen in tmux.
    let new_doc = if opts.uninstall {
        settings_json::forget_owned(&with_hooks, &read_owned())?
    } else {
        settings_json::accept_bypass_prompt(&with_hooks)?
    };
    let only_prompt = with_hooks == old_doc;
    // Compare documents, not text: a file the user formatted differently
    // should not be rewritten when nothing changes semantically.
    if new_doc == old_doc && (original.is_some() || opts.uninstall) {
        if opts.quiet {
            return Ok(None);
        }
        if opts.uninstall {
            println!(
                "{}",
                tr!(
                    format!("No cc-moss hooks in {}; nothing to remove.", path.display()),
                    format!("{} 里没有 cc-moss 钩子，不用移除。", path.display())
                )
            );
        } else {
            println!(
                "{}",
                tr!(
                    format!(
                        "cc-moss hooks in {} are already up to date.",
                        path.display()
                    ),
                    format!("{} 里的 cc-moss 钩子已是最新。", path.display())
                )
            );
        }
        return Ok(None);
    }
    Ok(Some(Change {
        remove: Removal::No,
        link: None,
        original,
        new_text: to_claude_string(&new_doc),
        done: if opts.uninstall && only_prompt {
            tr!(
                format!("Took cc-moss's bypass setting out of {}.", path.display()),
                format!("已从 {} 拿掉 cc-moss 加的 bypass 设置。", path.display())
            )
        } else if opts.uninstall {
            tr!(
                format!("Removed the cc-moss hooks from {}.", path.display()),
                format!("已从 {} 移除 cc-moss 钩子。", path.display())
            )
        } else if only_prompt {
            tr!(
                format!(
                    "Updated {}: new sessions no longer stop on Claude Code's bypass warning.",
                    path.display()
                ),
                format!(
                    "已更新 {}：新会话不会再卡在 Claude Code 的 bypass 警告上。",
                    path.display()
                )
            )
        } else {
            tr!(
                format!(
                    "Installed the cc-moss hooks in {}. New Claude Code sessions will check in automatically.",
                    path.display()
                ),
                format!(
                    "已在 {} 装好 cc-moss 钩子，之后新开的 Claude Code 会话会自动登记。",
                    path.display()
                )
            )
        },
        path,
    }))
}

/// The settings.json keys cc-moss added, from the state dir. A missing or
/// unreadable record counts as none: uninstall then leaves the keys alone,
/// which is the safe way to be wrong about a file that belongs to the user.
fn read_owned() -> Vec<String> {
    std::fs::read_to_string(moss_core::store_dir::claude_settings_owned_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// After `changes` were written: note in the state dir which settings.json
/// keys cc-moss added, and forget the ones it took out again.
pub(super) fn settle_owned(changes: &[Change], settings: Option<&std::path::Path>) -> Result<()> {
    let path = settings_path(settings)?;
    let Some(c) = changes
        .iter()
        .find(|c| c.path == path && c.link.is_none() && c.remove == Removal::No)
    else {
        return Ok(());
    };
    let parse = |text: &str| serde_json::from_str::<Value>(text).unwrap_or_else(|_| json!({}));
    let before = c.original.as_deref().map_or_else(|| json!({}), parse);
    let after = parse(&c.new_text);
    let added = settings_json::added_keys(&before, &after);
    let removed = settings_json::removed_keys(&before, &after);
    if added.is_empty() && removed.is_empty() {
        return Ok(());
    }
    let mut owned = read_owned();
    owned.retain(|k| !removed.contains(k));
    for k in added {
        if !owned.contains(&k) {
            owned.push(k);
        }
    }
    let record = moss_core::store_dir::claude_settings_owned_path();
    if owned.is_empty() {
        return match fs::remove_file(&record) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("cannot delete {}", record.display()))
            }
            _ => Ok(()),
        };
    }
    moss_core::store_dir::ensure_private_dir(&moss_core::store_dir::state_dir())
        .context("cannot create the cc-moss state directory")?;
    let text = serde_json::to_string_pretty(&owned)? + "\n";
    files::write_atomically(&record, text.as_bytes())
}

/// The first Claude Code settings file that turns bypass mode off
/// (`permissions.disableBypassPermissionsMode = "disable"`): the user's own
/// settings, then the managed settings an administrator installs. Only read.
pub(crate) fn bypass_blocked_by() -> Option<PathBuf> {
    let user = default_settings_path().ok();
    [user, Some(managed_settings_path())]
        .into_iter()
        .flatten()
        .find(|p| {
            fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .is_some_and(|doc| settings_json::disables_bypass(&doc))
        })
}

/// Where Claude Code reads managed (administrator) settings. Tests point
/// `$CC_MOSS_CLAUDE_MANAGED_SETTINGS` elsewhere.
fn managed_settings_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CC_MOSS_CLAUDE_MANAGED_SETTINGS").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/ClaudeCode/managed-settings.json")
    } else {
        PathBuf::from("/etc/claude-code/managed-settings.json")
    }
}

/// Add the `cc-moss: path` block to `~/.zshenv` (it puts `~/.local/bin`
/// on PATH), or on uninstall take it out again unless `install`'s shell
/// blocks are there too: then it is install's to remove.
fn zshenv_change(opts: &Options, paths: &super::install::Paths) -> Result<Option<Change>> {
    use super::install::{self, TAG_PATH, TAG_SSH};
    if opts.uninstall {
        let zshrc = opts.zshrc.clone().or_else(default_zshrc_path);
        let zshrc = match zshrc {
            Some(p) => read_optional(&p)?.unwrap_or_default(),
            None => String::new(),
        };
        if managed_block::contains(&zshrc, TAG_SSH) {
            return Ok(None);
        }
        return install::strip_blocks(&paths.zshenv, &[TAG_PATH]);
    }
    let original = read_optional(&paths.zshenv)?.unwrap_or_default();
    let text = managed_block::upsert(&original, TAG_PATH, install::PATH_ZSH)
        .with_context(|| format!("cannot update {}", paths.zshenv.display()))?;
    install::change(&paths.zshenv, text)
}

/// Take the old `function t` block out of `.zshrc`: `t` is a link now, and
/// a function of the same name would hide it. Only cc-moss's own block is
/// touched; a `t` the user wrote is reported by `doctor`, never edited.
fn zshrc_change(opts: &Options) -> Result<Option<Change>> {
    let Some(path) = opts.zshrc.clone().or_else(default_zshrc_path) else {
        return Ok(None);
    };
    let path = fs::canonicalize(&path).unwrap_or(path);
    let Some(original) = read_optional(&path)? else {
        return Ok(None);
    };
    let new_text = managed_block::remove(&original, ZSH_TAG)
        .with_context(|| format!("cannot update {}", path.display()))?;
    if new_text == original {
        return Ok(None);
    }
    Ok(Some(Change {
        remove: Removal::No,
        link: None,
        original: Some(original),
        new_text,
        done: tr!(
            format!(
                "Took the old `t` shell function out of {}: `t` is a native alias now.",
                path.display()
            ),
            format!(
                "已从 {} 移除旧的 `t` shell 函数：`t` 现在是原生别名。",
                path.display()
            )
        ),
        path,
    }))
}

/// `$ZDOTDIR/.zshrc`, else `~/.zshrc`.
pub fn default_zshrc_path() -> Option<PathBuf> {
    let dir = std::env::var_os("ZDOTDIR")
        .filter(|d| !d.is_empty())
        .or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(dir).join(".zshrc"))
}

/// Claude Code's user settings: `$CLAUDE_CONFIG_DIR/settings.json` when that
/// variable is set (Claude Code honours it), else `~/.claude/settings.json`.
pub(super) fn default_settings_path() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("settings.json"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set; pass --settings <path>")?;
    Ok(PathBuf::from(home).join(".claude").join("settings.json"))
}

/// The cc-moss path the hooks run: the stable `PATH` entry for this binary
/// when there is one, else the running binary itself.
pub(super) fn hook_exe() -> Result<String> {
    let exe = std::env::current_exe().context("cannot locate the cc-moss executable")?;
    let exe = moss_core::aliases::stable_entry(&exe, std::env::var_os("PATH").as_deref());
    exe.into_os_string()
        .into_string()
        .map_err(|_| anyhow::anyhow!("the cc-moss executable path is not valid UTF-8"))
}

/// What `doctor` reports about the hooks in Claude Code's settings.
pub(super) enum HookStatus {
    Current,
    /// Missing, or written by another cc-moss install or version.
    Outdated,
    /// Installed, but without hooks a newer cc-moss added (Claude Code
    /// event names, e.g. `Notification`).
    Incomplete(Vec<&'static str>),
    /// A hook runs a cc-moss that is gone or cannot be executed.
    Broken {
        path: String,
        missing: bool,
    },
}

/// Non-destructive update to Antigravity's `~/.gemini/config/hooks.json`.
///
/// In `SetupAgent::All` mode, hooks are installed only when `agy` is detected
/// (or already configured with cc-moss hooks), and uninstalled whenever the
/// file exists and contains the `"cc-moss"` entry. In `SetupAgent::Agy` mode,
/// the file is always processed.
pub(super) fn agy_hooks_change(opts: &Options) -> Result<Option<Change>> {
    if opts.agent == SetupAgent::Claude {
        return Ok(None);
    }
    let Some(raw_path) = agy_hooks_json::hooks_path() else {
        if opts.agent == SetupAgent::Agy {
            anyhow::bail!("HOME is not set; cannot locate ~/.gemini/config/hooks.json");
        }
        return Ok(None);
    };
    let path = fs::canonicalize(&raw_path).unwrap_or(raw_path);
    let original = read_optional(&path)?;
    if opts.agent == SetupAgent::All {
        if opts.uninstall {
            let Some(text) = &original else {
                return Ok(None);
            };
            let has_ours = serde_json::from_str::<Value>(text)
                .ok()
                .is_some_and(|doc| doc.get(agy_hooks_json::HOOK_KEY).is_some());
            if !has_ours {
                return Ok(None);
            }
        } else if super::launch::agy_bin().is_err() {
            let has_ours = original.as_deref().is_some_and(|text| {
                serde_json::from_str::<Value>(text)
                    .ok()
                    .is_some_and(|doc| doc.get(agy_hooks_json::HOOK_KEY).is_some())
            });
            if !has_ours {
                return Ok(None);
            }
        }
    }
    let old_doc: Value = match &original {
        Some(text) => serde_json::from_str(text).with_context(|| {
            format!(
                "{} is not valid JSON; refusing to modify it. Fix the file and run setup again",
                path.display()
            )
        })?,
        None => json!({}),
    };
    let new_doc = if opts.uninstall {
        agy_hooks_json::uninstall(&old_doc)?
    } else {
        agy_hooks_json::install(&old_doc, &hook_exe()?)?
    };
    if new_doc == old_doc && (original.is_some() || opts.uninstall) {
        if !opts.quiet && opts.agent == SetupAgent::Agy {
            if opts.uninstall {
                println!(
                    "{}",
                    tr!(
                        format!("No cc-moss hooks in {}; nothing to remove.", path.display()),
                        format!("{} 里没有 cc-moss 钩子，不用移除。", path.display())
                    )
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "cc-moss hooks in {} are already up to date.",
                            path.display()
                        ),
                        format!("{} 里的 cc-moss 钩子已是最新。", path.display())
                    )
                );
            }
        }
        return Ok(None);
    }
    Ok(Some(Change {
        remove: Removal::No,
        link: None,
        original,
        new_text: to_claude_string(&new_doc),
        done: if opts.uninstall {
            tr!(
                format!("Removed the cc-moss hooks from {}.", path.display()),
                format!("已从 {} 移除 cc-moss 钩子。", path.display())
            )
        } else {
            tr!(
                format!(
                    "Installed the cc-moss hooks in {}. New Antigravity sessions will check in automatically.",
                    path.display()
                ),
                format!(
                    "已在 {} 装好 cc-moss 钩子，之后新开的 Antigravity 会话会自动登记。",
                    path.display()
                )
            )
        },
        path,
    }))
}

pub(super) fn hook_status() -> Result<HookStatus> {
    let path = default_settings_path()?;
    let path = fs::canonicalize(&path).unwrap_or(path);
    let Some(text) = read_optional(&path)? else {
        return Ok(HookStatus::Outdated);
    };
    let doc: Value = serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON", path.display()))?;
    for bin in settings_json::hook_binaries(&doc) {
        if let Some(missing) = unusable(&bin) {
            return Ok(HookStatus::Broken { path: bin, missing });
        }
    }
    let missing = settings_json::missing_hooks(&doc);
    if !missing.is_empty() && missing.len() < HookKind::CLAUDE.len() {
        return Ok(HookStatus::Incomplete(
            missing.into_iter().map(settings_json::event_name).collect(),
        ));
    }
    Ok(if settings_json::install(&doc, &hook_exe()?)? == doc {
        HookStatus::Current
    } else {
        HookStatus::Outdated
    })
}

pub(super) fn agy_hook_status() -> Result<HookStatus> {
    let path = agy_hooks_json::hooks_path()
        .context("HOME is not set; cannot locate ~/.gemini/config/hooks.json")?;
    let path = fs::canonicalize(&path).unwrap_or(path);
    let Some(text) = read_optional(&path)? else {
        return Ok(HookStatus::Outdated);
    };
    let doc: Value = serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON", path.display()))?;
    for bin in agy_hooks_json::hook_binaries(&doc) {
        if let Some(missing) = unusable(&bin) {
            return Ok(HookStatus::Broken { path: bin, missing });
        }
    }
    let missing = agy_hooks_json::missing_hooks(&doc);
    if !missing.is_empty() && missing.len() < HookKind::AGY.len() {
        return Ok(HookStatus::Incomplete(
            missing
                .into_iter()
                .filter_map(agy_hooks_json::event_name)
                .collect(),
        ));
    }
    Ok(if agy_hooks_json::install(&doc, &hook_exe()?)? == doc {
        HookStatus::Current
    } else {
        HookStatus::Outdated
    })
}

/// `Some(true)` when `bin` does not exist, `Some(false)` when it exists but
/// is not an executable file, `None` when it can run. A bare `cc-moss` is
/// looked up on `PATH`, as the shell would.
fn unusable(bin: &str) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt;
    let found = if bin.contains('/') {
        Some(PathBuf::from(bin))
    } else {
        std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join(bin))
                .find(|c| c.exists())
        })
    };
    let Some(meta) = found.and_then(|p| fs::metadata(p).ok()) else {
        return Some(true);
    };
    (!(meta.is_file() && meta.permissions().mode() & 0o111 != 0)).then_some(false)
}
