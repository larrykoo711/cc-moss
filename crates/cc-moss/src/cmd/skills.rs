//! Bundled user-facing `cc-moss-toolkit` skill management.
//!
//! Installed and kept up to date automatically by `cc-moss install`,
//! `cc-moss setup`, and `cc-moss update`, and checked by `cc-moss doctor`.
//! Never overwrites a skill file the user customized (lacking the managed
//! marker).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result};

use super::files::{read_optional, Change, Removal};
use super::setup::SetupAgent;

pub const SKILL_NAME: &str = "cc-moss-toolkit";
pub const MANAGED_PREFIX: &str = "<!-- cc-moss-managed: cc-moss-toolkit";
const TEMPLATE: &str = include_str!("../../templates/skills/cc-moss-toolkit/SKILL.md");

const FOLLOW_UPDATE_TIMEOUT: Duration = Duration::from_secs(10);

/// Rendered skill text stamped with the running cc-moss version.
pub fn rendered() -> String {
    TEMPLATE.replace("{{VERSION}}", env!("CARGO_PKG_VERSION"))
}

/// Whether `text` was written by cc-moss and may be updated or removed cleanly.
pub fn is_managed(text: &str) -> bool {
    text.contains(MANAGED_PREFIX)
}

pub(crate) fn home_dir() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .context("HOME is not set")
}

pub(crate) fn claude_root(home: &Path) -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"))
}

pub(crate) fn gemini_skills_dir(home: &Path) -> PathBuf {
    home.join(".gemini").join("skills")
}

fn claude_skill_path(home: &Path) -> PathBuf {
    claude_root(home)
        .join("skills")
        .join(SKILL_NAME)
        .join("SKILL.md")
}

fn agy_skill_path(home: &Path) -> PathBuf {
    home.join(".gemini")
        .join("skills")
        .join(SKILL_NAME)
        .join("SKILL.md")
}

fn resolve_symlink(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// Which `SKILL.md` paths apply to this machine and agent filter.
///
/// For install/check: targets Claude Code when requested or present, and
/// Antigravity (`agy`) when requested or installed/configured. Never creates
/// skill directories for an agent that is neither requested nor present.
/// For uninstall: targets every existing skill file matching `agent`.
pub fn target_paths(agent: SetupAgent, uninstall: bool) -> Result<Vec<PathBuf>> {
    let home = home_dir()?;
    let mut paths = Vec::new();

    if agent != SetupAgent::Agy {
        let root = claude_root(&home);
        let path = resolve_symlink(claude_skill_path(&home));
        let want = if uninstall {
            path.exists()
        } else {
            agent == SetupAgent::Claude
                || moss_core::platform::on_path(&["claude"])
                || super::launch::claude_bin().is_ok()
                || root.exists()
                || path.exists()
        };
        if want {
            paths.push(path);
        }
    }

    if agent != SetupAgent::Claude {
        let gemini = home.join(".gemini");
        let path = resolve_symlink(agy_skill_path(&home));
        let want = if uninstall {
            path.exists()
        } else {
            agent == SetupAgent::Agy
                || super::launch::agy_bin().is_ok()
                || gemini.join("skills").exists()
                || gemini.join("config").join("hooks.json").exists()
                || path.exists()
        };
        if want && !paths.contains(&path) {
            paths.push(path);
        }
    }

    Ok(paths)
}

/// File changes needed to install or update the `cc-moss-toolkit` skill.
pub fn install_changes(agent: SetupAgent) -> Result<(Vec<Change>, Vec<String>)> {
    let want = rendered();
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    for path in target_paths(agent, false)? {
        let original = read_optional(&path)?;
        match original.as_deref() {
            Some(text) if text == want => continue,
            Some(text) if !is_managed(text) => {
                notes.push(tr!(
                    format!(
                        "Kept your own {SKILL_NAME} skill at {}: it is not managed by cc-moss.",
                        path.display()
                    ),
                    format!(
                        "保留了你自定义的 {SKILL_NAME} skill（{}）：它不是 cc-moss 托管的。",
                        path.display()
                    )
                ));
                continue;
            }
            _ => {}
        }
        let done = if original.is_some() {
            tr!(
                format!("Updated {SKILL_NAME} skill at {}.", path.display()),
                format!("已更新 {SKILL_NAME} skill（{}）。", path.display())
            )
        } else {
            tr!(
                format!("Installed {SKILL_NAME} skill at {}.", path.display()),
                format!("已安装 {SKILL_NAME} skill（{}）。", path.display())
            )
        };
        changes.push(Change {
            remove: Removal::No,
            link: None,
            path,
            original,
            new_text: want.clone(),
            done,
        });
    }
    Ok((changes, notes))
}

/// File changes needed to uninstall managed `cc-moss-toolkit` skill files.
pub fn uninstall_changes(agent: SetupAgent) -> Result<(Vec<Change>, Vec<String>)> {
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    for path in target_paths(agent, true)? {
        let Some(original) = read_optional(&path)? else {
            continue;
        };
        if !is_managed(&original) {
            notes.push(tr!(
                format!(
                    "Kept your own {SKILL_NAME} skill at {}: it is not managed by cc-moss.",
                    path.display()
                ),
                format!(
                    "保留了你自定义的 {SKILL_NAME} skill（{}）：它不是 cc-moss 托管的。",
                    path.display()
                )
            ));
            continue;
        }
        changes.push(Change {
            remove: Removal::Verbatim,
            link: None,
            done: tr!(
                format!("Removed {SKILL_NAME} skill from {}.", path.display()),
                format!("已移除 {SKILL_NAME} skill（{}）。", path.display())
            ),
            path,
            original: Some(original),
            new_text: String::new(),
        });
    }
    Ok((changes, notes))
}

/// Remove empty `cc-moss-toolkit/` (and parent `skills/` if empty) directories
/// left behind after uninstalling managed skill files.
pub fn prune_empty_dirs(changes: &[Change]) {
    for c in changes {
        if c.remove == Removal::No {
            continue;
        }
        if c.path.file_name().and_then(|n| n.to_str()) != Some("SKILL.md") {
            continue;
        }
        let Some(skill_dir) = c.path.parent() else {
            continue;
        };
        if skill_dir.file_name().and_then(|n| n.to_str()) != Some(SKILL_NAME) {
            continue;
        }
        let _ = std::fs::remove_dir(skill_dir);
        if let Some(skills_root) = skill_dir.parent() {
            if skills_root.file_name().and_then(|n| n.to_str()) == Some("skills") {
                let _ = std::fs::remove_dir(skills_root);
            }
        }
    }
}

/// Refresh installed `cc-moss-toolkit` skills after `cc-moss update` installs a
/// new version. Prefers invoking the newly installed binary so its freshly
/// bundled template is written.
pub fn follow_update(new_exe: Option<&Path>) {
    if let Some(exe) = new_exe.filter(|p| p.exists()) {
        let mut cmd = Command::new(exe);
        cmd.args(["setup", "--skills-only", "--yes"]);
        match moss_core::command::run_with_timeout(&mut cmd, FOLLOW_UPDATE_TIMEOUT) {
            Ok(out) if out.status.success() => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    if line.contains(SKILL_NAME) {
                        println!("{line}");
                    }
                }
                return;
            }
            _ => {
                // Fall back to in-process sync if the upgraded binary is older
                // or does not recognize `--skills-only`.
            }
        }
    }
    let Ok((changes, _)) = install_changes(SetupAgent::All) else {
        return;
    };
    if changes.is_empty() {
        return;
    }
    if super::files::apply(&changes, &[], false, true, "update").is_ok() {
        // `files::apply` already prints the per-file `done` messages.
    }
}

/// Summary of `cc-moss-toolkit` skill health for `cc-moss doctor`.
#[derive(Debug, PartialEq, Eq)]
pub enum SkillHealth {
    /// No supported agent is installed yet.
    NotApplicable,
    /// All target skill files match the current cc-moss version.
    Current(Vec<PathBuf>),
    /// One or more target skill files are missing or outdated.
    NeedsUpdate {
        missing: Vec<PathBuf>,
        outdated: Vec<PathBuf>,
    },
    /// User replaced the file with their own custom skill.
    Custom(Vec<PathBuf>),
}

pub fn health() -> Result<SkillHealth> {
    let paths = target_paths(SetupAgent::All, false)?;
    if paths.is_empty() {
        return Ok(SkillHealth::NotApplicable);
    }
    let want = rendered();
    let mut current = Vec::new();
    let mut missing = Vec::new();
    let mut outdated = Vec::new();
    let mut custom = Vec::new();
    for path in paths {
        match read_optional(&path)? {
            None => missing.push(path),
            Some(text) if text == want => current.push(path),
            Some(text) if is_managed(&text) => outdated.push(path),
            Some(_) => custom.push(path),
        }
    }
    if !missing.is_empty() || !outdated.is_empty() {
        return Ok(SkillHealth::NeedsUpdate { missing, outdated });
    }
    if !custom.is_empty() && current.is_empty() {
        return Ok(SkillHealth::Custom(custom));
    }
    Ok(SkillHealth::Current(current))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered_contains_managed_marker_and_version() {
        let text = rendered();
        assert!(is_managed(&text));
        assert!(text.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))));
        assert!(text.contains("cc-moss end <name>"));
        assert!(!text.contains("{{VERSION}}"));
    }

    #[test]
    fn custom_text_without_marker_is_not_managed() {
        assert!(!is_managed(
            "---\nname: cc-moss-toolkit\n---\n# my custom skill\n"
        ));
    }
}
