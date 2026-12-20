//! Bundled user-facing global agent skills (`cc-moss-toolkit`, `cc-moss-watchdog`).
//!
//! Installed and kept up to date automatically by `cc-moss install`,
//! `cc-moss setup`, and `cc-moss update`, and checked by `cc-moss doctor`.
//! Never overwrites a skill file the user customized (lacking the per-skill
//! managed marker).

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::json;

use super::files::{Change, Removal};
use super::setup::SetupAgent;

pub const SKILL_NAME: &str = "cc-moss-toolkit";
pub const WATCHDOG_SKILL_NAME: &str = "cc-moss-watchdog";
pub const DEVICE_SKILL_NAME: &str = "cc-moss-device";
pub const MANAGED_PREFIX: &str = "<!-- cc-moss-managed: cc-moss-toolkit";
pub const WATCHDOG_MANAGED_PREFIX: &str = "<!-- cc-moss-managed: cc-moss-watchdog";
pub const DEVICE_MANAGED_PREFIX: &str = "<!-- cc-moss-managed: cc-moss-device";

/// Static descriptor for a global agent skill bundled inside the `cc-moss` binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BundledSkill {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub managed_prefix: &'static str,
    pub template: &'static str,
    pub manual_template: &'static str,
}

impl BundledSkill {
    /// Rendered compact `SKILL.md` stamped with the running cc-moss version.
    pub fn rendered(&self) -> String {
        self.template
            .replace("{{VERSION}}", env!("CARGO_PKG_VERSION"))
    }

    /// Rendered full zero-drift operational manual embedded in this binary.
    pub fn manual_rendered(&self) -> String {
        self.manual_template
            .replace("{{VERSION}}", env!("CARGO_PKG_VERSION"))
    }

    /// Whether `text` was written by cc-moss for this specific bundled skill.
    pub fn is_managed(&self, text: &str) -> bool {
        text.contains(self.managed_prefix)
    }

    /// Extract the version string (without leading `v`) from this skill's managed header.
    pub fn parse_managed_version(&self, text: &str) -> Option<String> {
        parse_managed_version_with_prefix(text, self.managed_prefix)
    }
}

pub const BUNDLED_SKILLS: &[BundledSkill] = &[
    BundledSkill {
        name: SKILL_NAME,
        aliases: &["toolkit", SKILL_NAME],
        managed_prefix: MANAGED_PREFIX,
        template: include_str!("../../templates/skills/cc-moss-toolkit/SKILL.md"),
        manual_template: include_str!("../../templates/skills/cc-moss-toolkit/MANUAL.md"),
    },
    BundledSkill {
        name: WATCHDOG_SKILL_NAME,
        aliases: &["watchdog", WATCHDOG_SKILL_NAME],
        managed_prefix: WATCHDOG_MANAGED_PREFIX,
        template: include_str!("../../templates/skills/cc-moss-watchdog/SKILL.md"),
        manual_template: include_str!("../../templates/skills/cc-moss-watchdog/MANUAL.md"),
    },
    BundledSkill {
        name: DEVICE_SKILL_NAME,
        aliases: &["device", DEVICE_SKILL_NAME],
        managed_prefix: DEVICE_MANAGED_PREFIX,
        template: include_str!("../../templates/skills/cc-moss-device/SKILL.md"),
        manual_template: include_str!("../../templates/skills/cc-moss-device/MANUAL.md"),
    },
];

const FOLLOW_UPDATE_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether `name` matches one of the bundled skills managed by `cc-moss`.
pub fn is_bundled_skill_name(name: &str) -> bool {
    BUNDLED_SKILLS.iter().any(|s| s.name == name)
}

/// Resolve an optional skill name or short alias (`toolkit`, `watchdog`, etc.)
/// to its static [`BundledSkill`] descriptor. Defaults to `cc-moss-toolkit`
/// when `query` is `None` or blank.
pub fn resolve_bundled_skill(query: Option<&str>) -> Option<&'static BundledSkill> {
    let q = match query.map(str::trim).filter(|s| !s.is_empty()) {
        None => return Some(&BUNDLED_SKILLS[0]),
        Some(q) => q,
    };
    BUNDLED_SKILLS.iter().find(|s| {
        s.name.eq_ignore_ascii_case(q) || s.aliases.iter().any(|a| a.eq_ignore_ascii_case(q))
    })
}

/// Print the embedded zero-drift operational manual for a bundled skill
/// (`None` defaults to `cc-moss-toolkit`).
pub fn show_bundled_skill(name: Option<&str>, json: bool) -> Result<()> {
    let Some(skill) = resolve_bundled_skill(name) else {
        let requested = name.unwrap_or("");
        let known: Vec<&str> = BUNDLED_SKILLS.iter().map(|s| s.name).collect();
        bail!(tr!(
            format!(
                "unknown bundled skill `{requested}` (available: {})",
                known.join(", ")
            ),
            format!("未知内置技能 `{requested}`（可用：{}）", known.join("、"))
        ));
    };
    let content = skill.manual_rendered();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "name": skill.name,
                "version": env!("CARGO_PKG_VERSION"),
                "content": content,
            }))?
        );
    } else {
        print!("{content}");
        if !content.ends_with('\n') {
            println!();
        }
    }
    Ok(())
}

/// Rendered compact `cc-moss-toolkit` skill text stamped with the running cc-moss version.
#[allow(dead_code)]
pub fn rendered() -> String {
    BUNDLED_SKILLS[0].rendered()
}

/// Rendered full zero-drift `cc-moss-toolkit` manual embedded in this binary.
#[allow(dead_code)]
pub fn manual_rendered() -> String {
    BUNDLED_SKILLS[0].manual_rendered()
}

/// Whether `text` carries any bundled `cc-moss` managed skill header.
#[allow(dead_code)]
pub fn is_managed(text: &str) -> bool {
    BUNDLED_SKILLS.iter().any(|s| s.is_managed(text))
}

fn parse_managed_version_with_prefix(text: &str, prefix: &str) -> Option<String> {
    let idx = text.find(prefix)?;
    let rest = &text[idx + prefix.len()..];
    let end = rest.find("-->").unwrap_or(rest.len());
    let inner = rest[..end].trim();
    let ver = inner.strip_prefix('v').unwrap_or(inner).trim();
    if ver.is_empty()
        || !ver
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        return None;
    }
    Some(ver.to_string())
}

/// Extract the version string (without leading `v`) from a managed skill header
/// such as `<!-- cc-moss-managed: cc-moss-toolkit v0.3.17 -->`.
#[allow(dead_code)]
pub fn parse_managed_version(text: &str) -> Option<String> {
    BUNDLED_SKILLS
        .iter()
        .find_map(|s| s.parse_managed_version(text))
}

/// Five-state truth model for a per-agent `cc-moss-toolkit` skill target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillState {
    /// On-disk file exists and matches the running binary's template byte-for-byte.
    Current,
    /// On-disk file carries the managed header but differs from the running template.
    Outdated,
    /// Agent is detected/configured on this machine, but `SKILL.md` is not installed.
    Missing,
    /// On-disk file exists without the managed header (user-customized; never overwritten/deleted).
    Foreign,
    /// Agent is neither installed nor configured and no `SKILL.md` exists.
    Unsupported,
}

impl SkillState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Outdated => "outdated",
            Self::Missing => "missing",
            Self::Foreign => "foreign",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Per-agent status entry for a bundled skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillTargetStatus {
    pub skill: &'static str,
    pub agent: &'static str,
    pub path: PathBuf,
    pub state: SkillState,
    pub installed_version: Option<String>,
    pub expected_version: String,
}

/// Subcommands under top-level `cc-moss skill` (bundled global `cc-moss-toolkit`).
pub enum ToolkitSkillAction {
    Setup {
        agent: SetupAgent,
        dry_run: bool,
        yes: bool,
        json: bool,
    },
    Status {
        agent: SetupAgent,
        json: bool,
    },
    Show {
        name: Option<String>,
        json: bool,
    },
    Remove {
        agent: SetupAgent,
        dry_run: bool,
        yes: bool,
        json: bool,
    },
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

pub(crate) fn gemini_skills_config_path(home: &Path) -> PathBuf {
    home.join(".gemini").join("config").join("skills.json")
}

fn claude_skills_dir(home: &Path) -> PathBuf {
    claude_root(home).join("skills")
}

/// Safely read `~/.gemini/config/skills.json` (`{ "entries": [{ "path": "..." }] }`)
/// and return deduplicated canonical directory roots contained inside `$HOME`
/// (or matching `CLAUDE_CONFIG_DIR/skills`).
///
/// Allows `skills.json` itself to be a dotfiles symlink (for example
/// `~/.gemini/config/skills.json -> ~/.claude/skills/_host-config/gemini/skills.json`)
/// as long as its canonical target is a regular file contained strictly inside `$HOME`.
/// Fails closed on symlinks escaping `$HOME`, dangling links, oversized files, invalid JSON,
/// relative paths, `..` traversal, or directories outside `$HOME`.
pub(crate) fn agy_configured_skills_roots(home: &Path) -> Vec<PathBuf> {
    let cfg_path = gemini_skills_config_path(home);
    let Ok(canon_home) = std::fs::canonicalize(home) else {
        return Vec::new();
    };
    let Ok(canon_cfg) = std::fs::canonicalize(&cfg_path) else {
        return Vec::new();
    };
    if !canon_cfg.starts_with(&canon_home) || !canon_cfg.is_file() {
        return Vec::new();
    }
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&canon_cfg)
    else {
        return Vec::new();
    };
    if !file.metadata().is_ok_and(|m| m.file_type().is_file()) {
        return Vec::new();
    }
    const MAX_CFG_BYTES: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    if file
        .take(MAX_CFG_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_CFG_BYTES
    {
        return Vec::new();
    }
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Vec::new();
    };
    let Some(entries) = val.get("entries").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let canon_claude = std::fs::canonicalize(claude_skills_dir(home)).ok();

    let mut out = Vec::new();
    for entry in entries {
        let raw = entry
            .get("path")
            .and_then(|v| v.as_str())
            .or_else(|| entry.as_str())
            .map(str::trim)
            .unwrap_or("");
        if raw.is_empty() {
            continue;
        }
        let expanded = if let Some(rest) = raw.strip_prefix("~/") {
            home.join(rest)
        } else {
            PathBuf::from(raw)
        };
        if !expanded.is_absolute()
            || expanded
                .components()
                .any(|c| matches!(c, Component::ParentDir))
        {
            continue;
        }
        let Ok(canon) = std::fs::canonicalize(&expanded) else {
            continue;
        };
        if !canon.is_dir() {
            continue;
        }
        let inside_home = canon.starts_with(&canon_home);
        let matches_claude = canon_claude.as_ref().is_some_and(|c| *c == canon);
        if !inside_home && !matches_claude {
            continue;
        }
        if !out.contains(&canon) {
            out.push(canon);
        }
    }
    out
}

/// Resolve the single canonical skills root for Antigravity (`agy`) for `skill_name`.
///
/// When `~/.gemini/config/skills.json` declares valid roots (for example
/// `~/.claude/skills`), AGY shares that configured root natively so cc-moss
/// never creates duplicate copies under `~/.gemini/skills/`.
/// Falls back to `~/.gemini/skills` when `skills.json` is absent or empty.
pub(crate) fn agy_skills_dir_for(home: &Path, skill_name: &str) -> PathBuf {
    let configured = agy_configured_skills_roots(home);
    if configured.is_empty() {
        return gemini_skills_dir(home);
    }
    let claude_dir = claude_skills_dir(home);
    let canon_claude = std::fs::canonicalize(&claude_dir).ok();

    // 1. Prefer a configured root that matches Claude's skills root (single-source convergence).
    if let Some(ref cc) = canon_claude {
        if configured.iter().any(|r| r == cc) {
            return claude_dir;
        }
    }
    // 2. Otherwise prefer a configured root that already holds `<skill_name>/SKILL.md`
    //    (or any sibling bundled skill so bundled skills stay colocated).
    if let Some(found) = configured.iter().find(|r| {
        !matches!(
            probe_skill_target(r, skill_name),
            TargetProbe::Absent { .. }
        )
    }) {
        return found.clone();
    }
    if let Some(found) = configured.iter().find(|r| {
        BUNDLED_SKILLS
            .iter()
            .any(|s| !matches!(probe_skill_target(r, s.name), TargetProbe::Absent { .. }))
    }) {
        return found.clone();
    }
    // 3. Otherwise use the first configured root.
    configured[0].clone()
}

/// Resolve the single canonical skills root for Antigravity (`agy`) `cc-moss-toolkit`.
#[allow(dead_code)]
pub(crate) fn agy_toolkit_skills_dir(home: &Path) -> PathBuf {
    agy_skills_dir_for(home, SKILL_NAME)
}

/// All skills root directories loaded by Antigravity (`agy`), combining
/// configured `~/.gemini/config/skills.json` entries and legacy `~/.gemini/skills`.
pub(crate) fn agy_all_skills_roots(home: &Path) -> Vec<PathBuf> {
    let mut roots = agy_configured_skills_roots(home);
    let legacy = gemini_skills_dir(home);
    if legacy.is_dir() {
        if let Ok(canon) = std::fs::canonicalize(&legacy) {
            if !roots.contains(&canon) {
                roots.push(canon);
            }
        }
    }
    roots
}

/// Safely read `<skills_root>/<skill_name>/SKILL.md` up to `max_bytes`.
///
/// Allows `skills_root` itself to be a shared symlink (for example
/// `~/.gemini/skills -> ~/.claude/skills`), but rejects any symlink (including
/// dangling) at `<skill_name>` or `SKILL.md`, rejects non-regular files, and
/// requires canonical containment inside `skills_root` before opening with
/// `O_NOFOLLOW | O_NONBLOCK`.
pub(crate) fn read_safe_skill_file(
    skills_root: &Path,
    skill_name: &str,
    max_bytes: usize,
) -> Option<String> {
    let mut comps = Path::new(skill_name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => return None,
    }
    let canon_root = std::fs::canonicalize(skills_root).ok()?;
    if !canon_root.is_dir() {
        return None;
    }
    let skill_dir = canon_root.join(skill_name);
    let dir_meta = std::fs::symlink_metadata(&skill_dir).ok()?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return None;
    }
    let canon_dir = std::fs::canonicalize(&skill_dir).ok()?;
    if !canon_dir.starts_with(&canon_root) {
        return None;
    }
    let skill_file = canon_dir.join("SKILL.md");
    let file_meta = std::fs::symlink_metadata(&skill_file).ok()?;
    if file_meta.file_type().is_symlink() || !file_meta.file_type().is_file() {
        return None;
    }
    let canon_file = std::fs::canonicalize(&skill_file).ok()?;
    if !canon_file.starts_with(&canon_root) {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&canon_file)
        .ok()?;
    if !file.metadata().ok()?.file_type().is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max_bytes as u64).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

enum TargetProbe {
    /// Safe regular `SKILL.md` file contained inside the agent's canonical `skills/` root.
    Regular { path: PathBuf, content: String },
    /// Absent `SKILL.md` with safe (or not-yet-created) parent directories.
    Absent { path: PathBuf },
    /// Leaf symlink (including dangling), symlinked `cc-moss-toolkit` dir, non-regular
    /// entry, or target escaping `skills/` root. Always treated as `Foreign` (read-only).
    UnsafeForeign { path: PathBuf },
}

impl TargetProbe {
    fn path(&self) -> &Path {
        match self {
            Self::Regular { path, .. } | Self::Absent { path } | Self::UnsafeForeign { path } => {
                path
            }
        }
    }
}

struct InspectedTarget {
    skill: &'static BundledSkill,
    agent: &'static str,
    detected: bool,
    explicit: bool,
    probe: TargetProbe,
}

fn probe_skill_target(skills_root: &Path, skill_name: &str) -> TargetProbe {
    let fallback_path = skills_root.join(skill_name).join("SKILL.md");

    match std::fs::symlink_metadata(skills_root) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return TargetProbe::Absent {
                path: fallback_path,
            };
        }
        Err(_) => {
            return TargetProbe::UnsafeForeign {
                path: fallback_path,
            };
        }
        Ok(_) => {}
    }

    let Ok(canon_root) = std::fs::canonicalize(skills_root) else {
        // e.g. `skills_root` is a dangling symlink or unreadable.
        return TargetProbe::UnsafeForeign {
            path: fallback_path,
        };
    };
    if !canon_root.is_dir() {
        return TargetProbe::UnsafeForeign {
            path: fallback_path,
        };
    }

    let skill_dir = canon_root.join(skill_name);
    let canon_fallback = skill_dir.join("SKILL.md");
    let dir_meta = match std::fs::symlink_metadata(&skill_dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return TargetProbe::Absent {
                path: canon_fallback,
            };
        }
        Err(_) => {
            return TargetProbe::UnsafeForeign {
                path: canon_fallback,
            };
        }
        Ok(m) => m,
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return TargetProbe::UnsafeForeign {
            path: canon_fallback,
        };
    }
    let Ok(canon_dir) = std::fs::canonicalize(&skill_dir) else {
        return TargetProbe::UnsafeForeign {
            path: canon_fallback,
        };
    };
    if !canon_dir.starts_with(&canon_root) {
        return TargetProbe::UnsafeForeign {
            path: canon_fallback,
        };
    }

    let skill_file = canon_dir.join("SKILL.md");
    let file_meta = match std::fs::symlink_metadata(&skill_file) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return TargetProbe::Absent { path: skill_file };
        }
        Err(_) => {
            return TargetProbe::UnsafeForeign { path: skill_file };
        }
        Ok(m) => m,
    };
    if file_meta.file_type().is_symlink() || !file_meta.file_type().is_file() {
        return TargetProbe::UnsafeForeign { path: skill_file };
    }
    let Ok(canon_file) = std::fs::canonicalize(&skill_file) else {
        return TargetProbe::UnsafeForeign { path: skill_file };
    };
    if !canon_file.starts_with(&canon_root) {
        return TargetProbe::UnsafeForeign { path: skill_file };
    }

    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&canon_file)
    {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return TargetProbe::Absent { path: canon_file };
        }
        Err(_) => {
            return TargetProbe::UnsafeForeign { path: canon_file };
        }
    };
    if !file.metadata().is_ok_and(|m| m.file_type().is_file()) {
        return TargetProbe::UnsafeForeign { path: canon_file };
    }
    const MAX_READ_BYTES: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    if file
        .take(MAX_READ_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_READ_BYTES
    {
        return TargetProbe::UnsafeForeign { path: canon_file };
    }
    match String::from_utf8(bytes) {
        Ok(content) => TargetProbe::Regular {
            path: canon_file,
            content,
        },
        Err(_) => TargetProbe::UnsafeForeign { path: canon_file },
    }
}

fn inspect_targets_for_skill(
    skill: &'static BundledSkill,
    agent: SetupAgent,
) -> Result<Vec<InspectedTarget>> {
    let home = home_dir()?;
    let mut out = Vec::new();
    if agent != SetupAgent::Agy {
        out.push(InspectedTarget {
            skill,
            agent: "claude",
            detected: detect_claude(&home),
            explicit: agent == SetupAgent::Claude,
            probe: probe_skill_target(&claude_skills_dir(&home), skill.name),
        });
    }
    if agent != SetupAgent::Claude {
        out.push(InspectedTarget {
            skill,
            agent: "agy",
            detected: detect_agy(&home),
            explicit: agent == SetupAgent::Agy,
            probe: probe_skill_target(&agy_skills_dir_for(&home, skill.name), skill.name),
        });
    }
    Ok(out)
}

fn inspect_all_targets(agent: SetupAgent) -> Result<Vec<InspectedTarget>> {
    let mut out = Vec::new();
    for skill in BUNDLED_SKILLS {
        out.extend(inspect_targets_for_skill(skill, agent)?);
    }
    Ok(out)
}

fn detect_claude(home: &Path) -> bool {
    super::launch::claude_bin().is_ok() || claude_root(home).exists()
}

fn detect_agy(home: &Path) -> bool {
    let gemini = home.join(".gemini");
    super::launch::agy_bin().is_ok()
        || gemini.join("skills").exists()
        || gemini.join("config").join("hooks.json").exists()
        || gemini.join("config").join("skills.json").exists()
}

/// Pure five-state classifier for one bundled skill and one agent target.
pub fn classify_skill_target(
    skill: &'static BundledSkill,
    agent: &'static str,
    path: PathBuf,
    content: Option<&str>,
    expected_text: &str,
    expected_version: &str,
    detected: bool,
) -> SkillTargetStatus {
    let (state, installed_version) = match content {
        Some(text) if text == expected_text => (
            SkillState::Current,
            skill
                .parse_managed_version(text)
                .or_else(|| Some(expected_version.to_string())),
        ),
        Some(text) if skill.is_managed(text) => {
            (SkillState::Outdated, skill.parse_managed_version(text))
        }
        Some(_) => (SkillState::Foreign, None),
        None if detected => (SkillState::Missing, None),
        None => (SkillState::Unsupported, None),
    };
    SkillTargetStatus {
        skill: skill.name,
        agent,
        path,
        state,
        installed_version,
        expected_version: expected_version.to_string(),
    }
}

/// Pure five-state classifier for one `cc-moss-toolkit` agent target (legacy compatibility).
#[allow(dead_code)]
pub fn classify_target(
    agent: &'static str,
    path: PathBuf,
    content: Option<&str>,
    expected_text: &str,
    expected_version: &str,
    detected: bool,
) -> SkillTargetStatus {
    classify_skill_target(
        &BUNDLED_SKILLS[0],
        agent,
        path,
        content,
        expected_text,
        expected_version,
        detected,
    )
}

/// Inspect the five-state status of one bundled skill for each requested agent.
pub fn status_for_skill(
    skill: &'static BundledSkill,
    agent: SetupAgent,
) -> Result<Vec<SkillTargetStatus>> {
    let expected_text = skill.rendered();
    let expected_version = env!("CARGO_PKG_VERSION");
    let mut out = Vec::new();

    for target in inspect_targets_for_skill(skill, agent)? {
        let status = match target.probe {
            TargetProbe::Regular { path, content } => classify_skill_target(
                target.skill,
                target.agent,
                path,
                Some(&content),
                &expected_text,
                expected_version,
                target.detected,
            ),
            TargetProbe::Absent { path } => classify_skill_target(
                target.skill,
                target.agent,
                path,
                None,
                &expected_text,
                expected_version,
                target.detected,
            ),
            TargetProbe::UnsafeForeign { path } => SkillTargetStatus {
                skill: target.skill.name,
                agent: target.agent,
                path,
                state: SkillState::Foreign,
                installed_version: None,
                expected_version: expected_version.to_string(),
            },
        };
        out.push(status);
    }

    Ok(out)
}

/// Inspect the five-state status of `cc-moss-toolkit` for each requested agent.
///
/// Kept scoped to `cc-moss-toolkit` for backwards compatibility with existing
/// callers expecting two per-agent entries; use [`status_all`] for all bundled
/// skills (`cc-moss-toolkit`, `cc-moss-watchdog`, ...).
pub fn status_for(agent: SetupAgent) -> Result<Vec<SkillTargetStatus>> {
    status_for_skill(&BUNDLED_SKILLS[0], agent)
}

/// Inspect the five-state status of every bundled skill for each requested agent.
pub fn status_all(agent: SetupAgent) -> Result<Vec<SkillTargetStatus>> {
    let mut out = Vec::new();
    for skill in BUNDLED_SKILLS {
        out.extend(status_for_skill(skill, agent)?);
    }
    Ok(out)
}

/// Which `SKILL.md` paths apply to this machine and agent filter across all bundled skills.
///
/// For install/check: targets Claude Code when requested or present, and
/// Antigravity (`agy`) when requested or installed/configured. Never creates
/// skill directories for an agent that is neither requested nor present, and
/// never returns paths that escape via leaf or directory symlinks.
/// For uninstall: targets every safe existing skill file matching `agent`.
#[allow(dead_code)]
pub fn target_paths(agent: SetupAgent, uninstall: bool) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for target in inspect_all_targets(agent)? {
        let path = match target.probe {
            TargetProbe::Regular { path, .. } => Some(path),
            TargetProbe::Absent { path } if !uninstall && (target.explicit || target.detected) => {
                Some(path)
            }
            TargetProbe::Absent { .. } | TargetProbe::UnsafeForeign { .. } => None,
        };
        if let Some(p) = path {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    Ok(paths)
}

fn kept_foreign_note(skill_name: &str, path: &Path) -> String {
    tr!(
        format!(
            "Kept your own {skill_name} skill at {}: it is not managed by cc-moss.",
            path.display()
        ),
        format!(
            "保留了你自定义的 {skill_name} skill（{}）：它不是 cc-moss 托管的。",
            path.display()
        )
    )
}

/// File changes needed to install or update all bundled skills (`cc-moss-toolkit`, `cc-moss-watchdog`).
pub fn install_changes(agent: SetupAgent) -> Result<(Vec<Change>, Vec<String>)> {
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for skill in BUNDLED_SKILLS {
        let want = skill.rendered();
        let skill_name = skill.name;
        for target in inspect_targets_for_skill(skill, agent)? {
            let should_handle = match &target.probe {
                TargetProbe::Regular { .. } | TargetProbe::UnsafeForeign { .. } => true,
                TargetProbe::Absent { .. } => target.explicit || target.detected,
            };
            if !should_handle {
                continue;
            }
            if !seen.insert(target.probe.path().to_path_buf()) {
                continue;
            }
            let (path, original) = match target.probe {
                TargetProbe::UnsafeForeign { path } => {
                    notes.push(kept_foreign_note(skill_name, &path));
                    continue;
                }
                TargetProbe::Regular { path, content } => {
                    if content == want {
                        continue;
                    }
                    if !skill.is_managed(&content) {
                        notes.push(kept_foreign_note(skill_name, &path));
                        continue;
                    }
                    (path, Some(content))
                }
                TargetProbe::Absent { path } => (path, None),
            };
            let done = if original.is_some() {
                tr!(
                    format!("Updated {skill_name} skill at {}.", path.display()),
                    format!("已更新 {skill_name} skill（{}）。", path.display())
                )
            } else {
                tr!(
                    format!("Installed {skill_name} skill at {}.", path.display()),
                    format!("已安装 {skill_name} skill（{}）。", path.display())
                )
            };
            changes.push(Change {
                // Strictly managed bundled skill files (never user-customized
                // Foreign files) update atomically without piling up `.cc-moss-*.bak`.
                remove: Removal::NoBackup,
                link: None,
                path,
                original,
                new_text: want.clone(),
                done,
            });
        }
    }
    Ok((changes, notes))
}

/// File changes needed to uninstall all managed bundled skill files.
pub fn uninstall_changes(agent: SetupAgent) -> Result<(Vec<Change>, Vec<String>)> {
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for skill in BUNDLED_SKILLS {
        let skill_name = skill.name;
        for target in inspect_targets_for_skill(skill, agent)? {
            match target.probe {
                TargetProbe::Absent { .. } => continue,
                TargetProbe::UnsafeForeign { path } => {
                    if seen.insert(path.clone()) {
                        notes.push(kept_foreign_note(skill_name, &path));
                    }
                    continue;
                }
                TargetProbe::Regular { path, content } => {
                    if !seen.insert(path.clone()) {
                        continue;
                    }
                    if !skill.is_managed(&content) {
                        notes.push(kept_foreign_note(skill_name, &path));
                        continue;
                    }
                    changes.push(Change {
                        remove: Removal::Verbatim,
                        link: None,
                        done: tr!(
                            format!("Removed {skill_name} skill from {}.", path.display()),
                            format!("已移除 {skill_name} skill（{}）。", path.display())
                        ),
                        path,
                        original: Some(content),
                        new_text: String::new(),
                    });
                }
            }
        }
    }
    Ok((changes, notes))
}

fn allowed_skills_roots() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let Ok(home) = home_dir() else {
        return (Vec::new(), Vec::new());
    };
    let mut roots = Vec::new();
    let mut protected_roots = Vec::new();
    let configured = agy_configured_skills_roots(&home);
    let mut candidates = vec![claude_skills_dir(&home), gemini_skills_dir(&home)];
    candidates.extend(configured.iter().cloned());
    for root in candidates {
        let is_link = std::fs::symlink_metadata(&root).is_ok_and(|m| m.file_type().is_symlink());
        if let Ok(canon) = std::fs::canonicalize(&root) {
            if canon.is_dir() {
                if !roots.contains(&canon) {
                    roots.push(canon.clone());
                }
                if (is_link || configured.contains(&canon)) && !protected_roots.contains(&canon) {
                    protected_roots.push(canon);
                }
            }
        }
    }
    (roots, protected_roots)
}

/// Remove empty bundled skill directories (and parent `skills/` if empty)
/// left behind after uninstalling managed skill files.
///
/// Refuses to prune symlinked directories or directories outside the agent
/// `skills/` roots, and preserves shared `skills/` directories referenced by an
/// agent symlink so the symlink is never left dangling.
pub fn prune_empty_dirs(changes: &[Change]) {
    let (roots, symlink_targets) = allowed_skills_roots();
    for c in changes {
        if !c.remove.is_delete() {
            continue;
        }
        if c.path.file_name().and_then(|n| n.to_str()) != Some("SKILL.md") {
            continue;
        }
        let Some(skill_dir) = c.path.parent() else {
            continue;
        };
        let Some(dir_name) = skill_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_bundled_skill_name(dir_name) {
            continue;
        }
        if !std::fs::symlink_metadata(skill_dir).is_ok_and(|m| m.file_type().is_dir()) {
            continue;
        }
        let Ok(canon_dir) = std::fs::canonicalize(skill_dir) else {
            continue;
        };
        let Some(skills_root) = skill_dir.parent() else {
            continue;
        };
        if !std::fs::symlink_metadata(skills_root).is_ok_and(|m| m.file_type().is_dir()) {
            continue;
        }
        let Ok(canon_root) = std::fs::canonicalize(skills_root) else {
            continue;
        };
        if !canon_dir.starts_with(&canon_root) || !roots.contains(&canon_root) {
            continue;
        }
        let _ = std::fs::remove_dir(skill_dir);
        if skills_root.file_name().and_then(|n| n.to_str()) == Some("skills")
            && !symlink_targets.contains(&canon_root)
        {
            let _ = std::fs::remove_dir(skills_root);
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
                    if BUNDLED_SKILLS.iter().any(|s| line.contains(s.name)) {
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

/// Summary of `cc-moss-toolkit` skill health (legacy aggregate preserved for compatibility).
#[allow(dead_code)]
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

#[allow(dead_code)]
pub fn health() -> Result<SkillHealth> {
    let targets = status_all(SetupAgent::All)?;
    let mut current = Vec::new();
    let mut missing = Vec::new();
    let mut outdated = Vec::new();
    let mut custom = Vec::new();
    for t in targets {
        match t.state {
            SkillState::Unsupported => {}
            SkillState::Current => current.push(t.path),
            SkillState::Missing => missing.push(t.path),
            SkillState::Outdated => outdated.push(t.path),
            SkillState::Foreign => custom.push(t.path),
        }
    }
    if current.is_empty() && missing.is_empty() && outdated.is_empty() && custom.is_empty() {
        return Ok(SkillHealth::NotApplicable);
    }
    if !missing.is_empty() || !outdated.is_empty() {
        return Ok(SkillHealth::NeedsUpdate { missing, outdated });
    }
    if !custom.is_empty() && current.is_empty() {
        return Ok(SkillHealth::Custom(custom));
    }
    Ok(SkillHealth::Current(current))
}

pub(crate) fn refuse_untrusted_skill_write() -> Result<()> {
    if super::moss::is_worker_context() || super::moss::is_subtask_context() {
        bail!(tr!(
            "channel workers and subtasks cannot modify bundled global cc-moss skills",
            "频道工作进程和子任务不能修改全局内置 cc-moss 技能"
        ));
    }
    Ok(())
}

fn unique_foreign_paths(targets: &[SkillTargetStatus]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for t in targets {
        if t.state == SkillState::Foreign && !out.contains(&t.path) {
            out.push(t.path.clone());
        }
    }
    out
}

/// Execute top-level `cc-moss skill {setup,status,show,remove}`.
pub fn run_cli(action: ToolkitSkillAction) -> Result<()> {
    match action {
        ToolkitSkillAction::Status { agent, json } => {
            let targets = status_all(agent)?;
            let needs_update = targets
                .iter()
                .any(|t| matches!(t.state, SkillState::Missing | SkillState::Outdated));
            let healthy = !needs_update;
            if json {
                let skills: Vec<serde_json::Value> = BUNDLED_SKILLS
                    .iter()
                    .map(|skill| {
                        let skill_targets: Vec<&SkillTargetStatus> =
                            targets.iter().filter(|t| t.skill == skill.name).collect();
                        let skill_needs_update = skill_targets
                            .iter()
                            .any(|t| matches!(t.state, SkillState::Missing | SkillState::Outdated));
                        json!({
                            "name": skill.name,
                            "expected_version": env!("CARGO_PKG_VERSION"),
                            "healthy": !skill_needs_update,
                            "needs_update": skill_needs_update,
                            "targets": skill_targets,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "name": SKILL_NAME,
                        "expected_version": env!("CARGO_PKG_VERSION"),
                        "healthy": healthy,
                        "needs_update": needs_update,
                        "targets": targets,
                        "skills": skills,
                    }))?
                );
            } else {
                for skill in BUNDLED_SKILLS {
                    println!("{} (v{})", skill.name, env!("CARGO_PKG_VERSION"));
                    for t in targets.iter().filter(|t| t.skill == skill.name) {
                        let ver = t
                            .installed_version
                            .as_deref()
                            .map(|v| format!(" v{v}"))
                            .unwrap_or_default();
                        println!(
                            "  {} [{}]{}  {}",
                            t.agent,
                            t.state.as_str(),
                            ver,
                            t.path.display()
                        );
                    }
                }
                if needs_update {
                    println!(
                        "{}",
                        tr!(
                            "Run `cc-moss skill setup --yes` to install or update.",
                            "运行 `cc-moss skill setup --yes` 即可安装或更新。"
                        )
                    );
                }
            }
            Ok(())
        }
        ToolkitSkillAction::Show { name, json } => show_bundled_skill(name.as_deref(), json),
        ToolkitSkillAction::Setup {
            agent,
            dry_run,
            yes,
            json,
        } => {
            refuse_untrusted_skill_write()?;
            if json && !yes && !dry_run {
                bail!("`cc-moss skill setup --json` requires --yes or --dry-run");
            }
            let (changes, notes) = install_changes(agent)?;
            if json {
                let changed_paths: Vec<PathBuf> = changes.iter().map(|c| c.path.clone()).collect();
                let before = status_all(agent)?;
                let kept_foreign = unique_foreign_paths(&before);
                let applied = if dry_run || changes.is_empty() {
                    false
                } else {
                    super::files::apply_quiet(&changes)?;
                    true
                };
                let targets = if applied { status_all(agent)? } else { before };
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "action": "setup",
                        "dry_run": dry_run,
                        "applied": applied,
                        "changed_paths": changed_paths,
                        "kept_foreign": kept_foreign,
                        "targets": targets,
                    }))?
                );
                return Ok(());
            }
            if changes.is_empty() {
                for n in &notes {
                    println!("{n}");
                }
                if notes.is_empty() {
                    println!(
                        "{}",
                        tr!(
                            "Bundled cc-moss skills are already up to date.",
                            "内置 cc-moss skills 已是最新。"
                        )
                    );
                }
                return Ok(());
            }
            super::files::apply(&changes, &notes, dry_run, yes, "skill setup")?;
            Ok(())
        }
        ToolkitSkillAction::Remove {
            agent,
            dry_run,
            yes,
            json,
        } => {
            refuse_untrusted_skill_write()?;
            if json && !yes && !dry_run {
                bail!("`cc-moss skill remove --json` requires --yes or --dry-run");
            }
            let (changes, notes) = uninstall_changes(agent)?;
            if json {
                let changed_paths: Vec<PathBuf> = changes.iter().map(|c| c.path.clone()).collect();
                let before = status_all(agent)?;
                let kept_foreign = unique_foreign_paths(&before);
                let applied = if dry_run || changes.is_empty() {
                    false
                } else {
                    super::files::apply_quiet(&changes)?;
                    prune_empty_dirs(&changes);
                    true
                };
                let targets = if applied { status_all(agent)? } else { before };
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "action": "remove",
                        "dry_run": dry_run,
                        "applied": applied,
                        "changed_paths": changed_paths,
                        "kept_foreign": kept_foreign,
                        "targets": targets,
                    }))?
                );
                return Ok(());
            }
            if changes.is_empty() {
                for n in &notes {
                    println!("{n}");
                }
                if notes.is_empty() {
                    println!(
                        "{}",
                        tr!(
                            "No managed cc-moss skills to remove.",
                            "没有需要移除的托管 cc-moss skills。"
                        )
                    );
                }
                return Ok(());
            }
            if super::files::apply(&changes, &notes, dry_run, yes, "skill remove")? && !dry_run {
                prune_empty_dirs(&changes);
            }
            Ok(())
        }
    }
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

    #[test]
    fn five_state_classification_and_version_parsing() {
        let expected_ver = env!("CARGO_PKG_VERSION");
        let expected_text = rendered();
        let p = PathBuf::from("/tmp/fake/SKILL.md");

        // 1. current
        let cur = classify_target(
            "claude",
            p.clone(),
            Some(&expected_text),
            &expected_text,
            expected_ver,
            true,
        );
        assert_eq!(cur.state, SkillState::Current);
        assert_eq!(cur.installed_version.as_deref(), Some(expected_ver));
        assert_eq!(cur.expected_version, expected_ver);

        // 2. outdated (managed header, older version)
        let old = "---\nname: cc-moss-toolkit\n---\n<!-- cc-moss-managed: cc-moss-toolkit v0.1.2 -->\nold\n";
        let out = classify_target(
            "claude",
            p.clone(),
            Some(old),
            &expected_text,
            expected_ver,
            true,
        );
        assert_eq!(out.state, SkillState::Outdated);
        assert_eq!(out.installed_version.as_deref(), Some("0.1.2"));

        // 3. foreign (no managed marker, never overwritten/deleted)
        let foreign_text = "---\nname: cc-moss-toolkit\n---\n# User custom rules\n";
        let foreign = classify_target(
            "agy",
            p.clone(),
            Some(foreign_text),
            &expected_text,
            expected_ver,
            true,
        );
        assert_eq!(foreign.state, SkillState::Foreign);
        assert_eq!(foreign.installed_version, None);

        // 4. missing (absent file, agent detected)
        let missing = classify_target(
            "claude",
            p.clone(),
            None,
            &expected_text,
            expected_ver,
            true,
        );
        assert_eq!(missing.state, SkillState::Missing);
        assert_eq!(missing.installed_version, None);

        // 5. unsupported (absent file, agent not detected)
        let unsup = classify_target("agy", p, None, &expected_text, expected_ver, false);
        assert_eq!(unsup.state, SkillState::Unsupported);
        assert_eq!(unsup.installed_version, None);

        // parse_managed_version edge cases
        assert_eq!(
            parse_managed_version("<!-- cc-moss-managed: cc-moss-toolkit v0.3.17 -->"),
            Some("0.3.17".to_string())
        );
        assert_eq!(
            parse_managed_version("<!-- cc-moss-managed: cc-moss-toolkit -->"),
            None
        );
        assert_eq!(parse_managed_version("plain markdown without marker"), None);
    }

    #[test]
    fn rendered_skill_is_compact_and_manual_is_complete() {
        let skill = rendered();
        let line_count = skill.lines().count();
        assert!(
            line_count <= 42,
            "compact SKILL.md must be <= 42 lines, got {line_count}:\n{skill}"
        );
        assert!(skill.contains(MANAGED_PREFIX));
        assert!(skill.contains("cc-moss skill show"));
        assert!(skill.contains("cc-moss end <name>"));
        assert!(skill.contains("Spawn-and-Reap"));
        assert!(skill.contains("cc-moss end --archive <name> --json"));
        assert!(skill.contains("tmux new-session"));
        assert!(!skill.contains("{{VERSION}}"));

        let manual = manual_rendered();
        assert!(!manual.contains("{{VERSION}}"));
        assert!(manual.contains(&format!("(v{})", env!("CARGO_PKG_VERSION"))));
        for needle in [
            "cc-moss wait",
            "cc-moss whoami",
            "cc-moss events --follow",
            "cc-moss skill show",
            "cc-moss end",
            "cc-moss end --archive <name> --json",
            "Spawn-and-Reap",
            "tmux new-session",
            "cc-moss close",
            "cc-moss archive",
            "cc-moss moss skill",
        ] {
            assert!(manual.contains(needle), "MANUAL.md missing `{needle}`");
        }
    }

    #[test]
    fn bundled_skill_resolution_and_watchdog_templates_are_complete() {
        assert_eq!(BUNDLED_SKILLS.len(), 3);
        assert!(is_bundled_skill_name(SKILL_NAME));
        assert!(is_bundled_skill_name(WATCHDOG_SKILL_NAME));
        assert!(is_bundled_skill_name(DEVICE_SKILL_NAME));
        assert!(!is_bundled_skill_name("unknown-skill"));

        assert_eq!(resolve_bundled_skill(None).unwrap().name, SKILL_NAME);
        assert_eq!(resolve_bundled_skill(Some("  ")).unwrap().name, SKILL_NAME);
        assert_eq!(
            resolve_bundled_skill(Some("toolkit")).unwrap().name,
            SKILL_NAME
        );
        assert_eq!(
            resolve_bundled_skill(Some("cc-moss-toolkit")).unwrap().name,
            SKILL_NAME
        );
        assert_eq!(
            resolve_bundled_skill(Some("watchdog")).unwrap().name,
            WATCHDOG_SKILL_NAME
        );
        assert_eq!(
            resolve_bundled_skill(Some("CC-MOSS-WATCHDOG"))
                .unwrap()
                .name,
            WATCHDOG_SKILL_NAME
        );
        assert_eq!(
            resolve_bundled_skill(Some("device")).unwrap().name,
            DEVICE_SKILL_NAME
        );
        assert_eq!(
            resolve_bundled_skill(Some("CC-MOSS-DEVICE")).unwrap().name,
            DEVICE_SKILL_NAME
        );
        assert!(resolve_bundled_skill(Some("does-not-exist")).is_none());

        let toolkit = resolve_bundled_skill(Some("toolkit")).unwrap();
        let watchdog = resolve_bundled_skill(Some("watchdog")).unwrap();
        let device = resolve_bundled_skill(Some("device")).unwrap();

        let wd_skill = watchdog.rendered();
        let wd_lines = wd_skill.lines().count();
        assert!(
            (45..=70).contains(&wd_lines),
            "compact cc-moss-watchdog SKILL.md should be ~55-65 lines, got {wd_lines}:\n{wd_skill}"
        );
        assert!(watchdog.is_managed(&wd_skill));
        assert!(is_managed(&wd_skill));
        assert!(!toolkit.is_managed(&wd_skill));
        assert!(!watchdog.is_managed(&toolkit.rendered()));
        assert_eq!(
            watchdog.parse_managed_version(&wd_skill).as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            parse_managed_version(&wd_skill).as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert!(!wd_skill.contains("{{VERSION}}"));
        for needle in [
            "name: cc-moss-watchdog",
            "0-Token Probe First",
            "Quiet-Watchdog Silence",
            "3-Strike Circuit Breaker",
            "Fencing Epoch",
            "cc-moss watch register",
            "cc-moss watch heartbeat",
            "cc-moss watch status",
            "cc-moss watch handoff",
            "cc-moss watch pause",
            "cc-moss watch complete",
            "cc-moss skill show watchdog",
        ] {
            assert!(
                wd_skill.contains(needle),
                "cc-moss-watchdog SKILL.md missing `{needle}`"
            );
        }

        let wd_manual = watchdog.manual_rendered();
        assert!(!wd_manual.contains("{{VERSION}}"));
        assert!(wd_manual.contains(&format!("(v{})", env!("CARGO_PKG_VERSION"))));
        for needle in [
            "flock",
            "cc-moss watch heartbeat",
            "should_alert",
            "allow_self_heal",
            "circuit_open",
            "epoch_accepted",
            "supervisor",
            "Evidence Card",
            "cc-moss team handoff",
            "cc-moss watch handoff",
            "outbox",
            "cc-moss watch complete",
        ] {
            assert!(
                wd_manual.contains(needle),
                "cc-moss-watchdog MANUAL.md missing `{needle}`"
            );
        }

        // Cross-skill isolation: a toolkit marker inside watchdog SKILL.md is Foreign for watchdog.
        let spoofed =
            "---\nname: cc-moss-watchdog\n---\n<!-- cc-moss-managed: cc-moss-toolkit v0.0.1 -->\n";
        let st = classify_skill_target(
            watchdog,
            "claude",
            PathBuf::from("/tmp/fake/cc-moss-watchdog/SKILL.md"),
            Some(spoofed),
            &wd_skill,
            env!("CARGO_PKG_VERSION"),
            true,
        );
        assert_eq!(st.skill, WATCHDOG_SKILL_NAME);
        assert_eq!(st.state, SkillState::Foreign);
        assert_eq!(st.installed_version, None);

        // Verify cc-moss-device templates and cross-skill Foreign isolation.
        let dev_skill = device.rendered();
        let dev_lines = dev_skill.lines().count();
        assert!(
            (35..=70).contains(&dev_lines),
            "compact cc-moss-device SKILL.md should be ~45-62 lines, got {dev_lines}:\n{dev_skill}"
        );
        assert!(device.is_managed(&dev_skill));
        assert!(is_managed(&dev_skill));
        assert!(!toolkit.is_managed(&dev_skill));
        assert!(!watchdog.is_managed(&dev_skill));
        assert!(!device.is_managed(&toolkit.rendered()));
        assert!(!dev_skill.contains("{{VERSION}}"));
        for needle in [
            "name: cc-moss-device",
            "cc-moss peer",
            "cc-moss send <peer>:<slot>",
            "unknown",
            "BatchMode=yes",
            "cc-moss skill show device",
        ] {
            assert!(
                dev_skill.contains(needle),
                "cc-moss-device SKILL.md missing `{needle}`"
            );
        }
        let dev_manual = device.manual_rendered();
        assert!(!dev_manual.contains("{{VERSION}}"));
        assert!(dev_manual.contains(&format!("(v{})", env!("CARGO_PKG_VERSION"))));
        for needle in [
            "IngressGuard",
            "LocalOutbox",
            "409 fencing_rejected",
            "Preflight",
            "Handover",
            "TCC",
        ] {
            assert!(
                dev_manual.contains(needle),
                "cc-moss-device MANUAL.md missing `{needle}`"
            );
        }
        let st_dev = classify_skill_target(
            device,
            "claude",
            PathBuf::from("/tmp/fake/cc-moss-device/SKILL.md"),
            Some(spoofed),
            &dev_skill,
            env!("CARGO_PKG_VERSION"),
            true,
        );
        assert_eq!(st_dev.skill, DEVICE_SKILL_NAME);
        assert_eq!(st_dev.state, SkillState::Foreign);
        assert_eq!(st_dev.installed_version, None);
    }
}
