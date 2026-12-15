//! Daemon-owned self-evolution persistence:
//! - L1 built-in skill hot-overrides (`<moss_home>/skill-overrides/<builtin>.md`),
//!   preserved across `cc-moss` upgrades with `.snapshots/` backups and instant reset.
//! - Profile rollback (`<moss_home>/.snapshots/<IDENTITY|SOUL|USER>-*.md`), reversible
//!   by snapshotting the live file before restoring.
//! - Self-upgrade ideas pool (`<moss_home>/upgrade-ideas/<ulid>.md`) for `%learn`
//!   findings diagnosed as `cc-moss` codebase gaps (Owner Decision D4).
//! - Daemon-owned `%learn` evolution proposals (`<state>/daemon/evolve-proposals/<ulid>.json`)
//!   with SHA-256 content verification and unified line diffs for 1-Tap Slack approval.
//!
//! Security & durability invariants:
//! - All directory walks and file operations verify `symlink_metadata` and open files
//!   with `O_NOFOLLOW` + `0o600` (dirs `0o700`), refusing symlinks fail-closed.
//! - Mutations are serialized with exclusive advisory `flock` and committed atomically
//!   via `O_CREAT | O_EXCL | O_NOFOLLOW` temp files + `sync_all` + `rename`.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::brain::snapshot::sha256_hex;
use crate::slot::{now_ms, rfc3339};

/// Canonical allowlist of the 7 built-in managed Moss skills that accept L1 overrides.
pub const BUILTIN_SKILLS: &[&str] = &[
    "moss-brain",
    "moss-doctor",
    "moss-evolve",
    "moss-profile",
    "moss-sessions",
    "moss-voice",
    "moss-slack-chat",
];

/// Subdirectory under `<moss_home>/` for L1 built-in skill overrides.
pub const SKILL_OVERRIDES_DIR: &str = "skill-overrides";

/// Subdirectory under `<moss_home>/` for `cc-moss` self-upgrade ideas.
pub const UPGRADE_IDEAS_DIR: &str = "upgrade-ideas";

/// Subdirectory under `<state>/daemon/` for daemon-owned evolution proposals.
pub const EVOLVE_PROPOSALS_DIR: &str = "evolve-proposals";

/// Subdirectory under `<moss_home>/` for profile and override snapshots.
pub const SNAPSHOTS_DIR: &str = ".snapshots";

/// Maximum size of a single L1 built-in skill override Markdown file.
pub const MAX_OVERRIDE_BYTES: usize = 32 * 1024;

/// Maximum size of a proposal draft or upgrade idea body.
pub const MAX_DRAFT_BYTES: usize = 64 * 1024;

/// Maximum size of a serialized proposal JSON file read from disk.
const MAX_PROPOSAL_JSON_BYTES: usize = 256 * 1024;

/// Maximum length of a proposal summary.
const MAX_SUMMARY_CHARS: usize = 240;

/// Maximum length of a computed diff preview (kept compact for Slack Block Kit).
const MAX_DIFF_PREVIEW_CHARS: usize = 2_400;

/// Minimum hex prefix length accepted when verifying a button-carried SHA-256 digest.
pub const SHA256_PREFIX_MIN_LEN: usize = 16;

const LOCK_FILENAME: &str = ".lock";
const LEARNED_MEMORY_REL: &str = "learned.md";

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- Public types

/// Target store for a `%learn` evolution proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EvolveTarget {
    User,
    Soul,
    Override {
        builtin: String,
    },
    Memory,
    UpgradeIdea {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dev_session: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        overlay_builtin: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        overlay_draft: Option<String>,
    },
}

/// Lifecycle state of a daemon-owned evolution proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvolveStatus {
    Pending,
    Applied,
    SavedMemory,
    SavedUpgradeIdea,
    DispatchedUpgrade,
    Discarded,
}

/// Owner decision applied to a pending evolution proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvolveDecision {
    Apply,
    SaveMemory,
    SaveUpgradeIdea,
    DispatchUpgrade,
    Discard,
}

/// One persisted evolution proposal under `<state>/daemon/evolve-proposals/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolveProposal {
    pub schema: u32,
    pub id: String,
    pub target: EvolveTarget,
    pub summary: String,
    pub draft_content: String,
    pub content_sha256: String,
    pub diff_preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_fallback_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_thread_ts: Option<String>,
    pub created_at_ms: i64,
    pub status: EvolveStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_idea_path: Option<String>,
}

/// Metadata for a saved profile snapshot inside `<moss_home>/.snapshots/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSnapshot {
    pub file_name: String,
    pub path: PathBuf,
    pub created_at: String,
}

// ---------------------------------------------------------------- Path helpers & validation

/// `<moss_home>/skill-overrides/`.
pub fn overrides_dir(home: &Path) -> PathBuf {
    home.join(SKILL_OVERRIDES_DIR)
}

/// `<moss_home>/upgrade-ideas/`.
pub fn upgrade_ideas_dir(home: &Path) -> PathBuf {
    home.join(UPGRADE_IDEAS_DIR)
}

/// `<state>/daemon/evolve-proposals/`.
pub fn proposals_dir(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state)
        .dir
        .join(EVOLVE_PROPOSALS_DIR)
}

/// Validate `name` against the 7 built-in managed Moss skills.
pub fn validate_builtin_skill_name(name: &str) -> Result<&'static str> {
    let trimmed = name.trim();
    BUILTIN_SKILLS
        .iter()
        .copied()
        .find(|b| *b == trimmed)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "unknown built-in skill `{trimmed}`; expected one of: {}",
                BUILTIN_SKILLS.join(", ")
            )
        })
}

/// Validate a profile target (`user`, `soul`, `identity`, or `.md` filename) and
/// return its canonical filename (`USER.md`, `SOUL.md`, or `IDENTITY.md`).
pub fn validate_profile_target(target: &str) -> Result<&'static str> {
    match target.trim().to_ascii_lowercase().as_str() {
        "user" | "user.md" => Ok("USER.md"),
        "soul" | "soul.md" => Ok("SOUL.md"),
        "identity" | "identity.md" => Ok("IDENTITY.md"),
        other => bail!("unknown profile target `{other}`; expected `user`, `soul`, or `identity`"),
    }
}

/// Compute the canonical SHA-256 digest binding a proposal's target content (and
/// any optional temporary override draft) against on-disk tampering.
pub fn compute_proposal_sha256(target: &EvolveTarget, draft_content: &str) -> String {
    match target {
        EvolveTarget::UpgradeIdea {
            overlay_builtin: Some(builtin),
            overlay_draft: Some(ov),
            ..
        } => {
            let mut buf = Vec::with_capacity(draft_content.len() + builtin.len() + ov.len() + 16);
            buf.extend_from_slice(draft_content.as_bytes());
            buf.extend_from_slice(b"\0overlay:");
            buf.extend_from_slice(builtin.as_bytes());
            buf.push(0);
            buf.extend_from_slice(ov.as_bytes());
            sha256_hex(&buf)
        }
        _ => sha256_hex(draft_content.as_bytes()),
    }
}

// ---------------------------------------------------------------- L1 Built-in Skill Overrides

/// Read an active L1 override for built-in skill `name` from
/// `<moss_home>/skill-overrides/<name>.md`.
///
/// Returns `Some((content, rfc3339_mtime))` when a plain non-symlink file exists
/// and is non-empty; returns `None` if absent, invalid, or symlinked.
pub fn read_override(home: &Path, name: &str) -> Option<(String, Option<String>)> {
    let canonical = validate_builtin_skill_name(name).ok()?;
    let dir = overrides_dir(home);
    if !is_real_dir(&dir) {
        return None;
    }
    let path = dir.join(format!("{canonical}.md"));
    let (content, mtime) = read_regular_file_with_mtime(&path, MAX_OVERRIDE_BYTES).ok()??;
    if content.trim().is_empty() {
        return None;
    }
    Some((content, mtime))
}

/// Atomically write an L1 override for built-in skill `name` under
/// `<moss_home>/skill-overrides/<name>.md`.
///
/// If a prior override existed, snapshots it to
/// `<moss_home>/.snapshots/OVERRIDE-<NAME>-<ts>.md` first and returns `Some(snapshot_path)`.
pub fn write_override(home: &Path, name: &str, content: &str) -> Result<Option<String>> {
    let canonical = validate_builtin_skill_name(name)?;
    let normalized = normalize_markdown_body(content, MAX_OVERRIDE_BYTES, "override")?;

    ensure_real_dir_chain(home)?;
    let dir = overrides_dir(home);
    ensure_private_real_dir(&dir)?;
    let _lock = acquire_dir_lock(&dir)?;

    let target_path = dir.join(format!("{canonical}.md"));
    let snapshot_path = match read_regular_file_with_mtime(&target_path, MAX_OVERRIDE_BYTES)? {
        Some((old, _)) => {
            let stem = format!("OVERRIDE-{}", canonical.to_ascii_uppercase());
            let snap = write_snapshot_file(home, &stem, &old)?;
            Some(snap.display().to_string())
        }
        None => None,
    };

    atomic_write_private(&target_path, normalized.as_bytes())?;
    Ok(snapshot_path)
}

/// Snapshot and remove `<moss_home>/skill-overrides/<name>.md`.
///
/// Returns `Ok(true)` if an active override was removed, or `Ok(false)` if none existed.
pub fn reset_override(home: &Path, name: &str) -> Result<bool> {
    let canonical = validate_builtin_skill_name(name)?;
    let dir = overrides_dir(home);
    if !dir.exists() {
        return Ok(false);
    }
    ensure_real_dir_chain(home)?;
    ensure_private_real_dir(&dir)?;
    let _lock = acquire_dir_lock(&dir)?;

    let target_path = dir.join(format!("{canonical}.md"));
    let Some((old, _)) = read_regular_file_with_mtime(&target_path, MAX_OVERRIDE_BYTES)? else {
        return Ok(false);
    };

    let stem = format!("OVERRIDE-{}", canonical.to_ascii_uppercase());
    let _ = write_snapshot_file(home, &stem, &old)?;
    remove_regular_no_follow(&target_path)?;
    Ok(true)
}

// ---------------------------------------------------------------- Profile Rollback

/// List saved snapshots for `USER.md`, `SOUL.md`, or `IDENTITY.md` inside
/// `<moss_home>/.snapshots/`, ordered newest-first.
pub fn list_profile_snapshots(home: &Path, target: &str) -> Result<Vec<ProfileSnapshot>> {
    let file = validate_profile_target(target)?;
    let stem = file.trim_end_matches(".md");
    let prefix = format!("{stem}-");
    let snap_dir = home.join(SNAPSHOTS_DIR);
    if !snap_dir.exists() {
        return Ok(Vec::new());
    }
    verify_not_symlink(&snap_dir)?;
    let rd = std::fs::read_dir(&snap_dir)
        .with_context(|| format!("cannot read snapshots dir {}", snap_dir.display()))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) || !name.ends_with(".md") {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        let created_at = name
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(".md"))
            .unwrap_or(&name)
            .to_string();
        out.push(ProfileSnapshot {
            file_name: name,
            path,
            created_at,
        });
    }
    out.sort_by(|a, b| b.file_name.cmp(&a.file_name));
    Ok(out)
}

/// Restore the newest snapshot for `USER.md`, `SOUL.md`, or `IDENTITY.md`.
///
/// Before overwriting the live profile file, saves the current file into
/// `<moss_home>/.snapshots/` so the rollback itself is reversible.
/// Returns the filename of the snapshot that was restored.
pub fn rollback_profile(home: &Path, target: &str) -> Result<String> {
    let file = validate_profile_target(target)?;
    let stem = file.trim_end_matches(".md");
    ensure_real_dir_chain(home)?;
    let snap_dir = home.join(SNAPSHOTS_DIR);
    ensure_private_real_dir(&snap_dir)?;
    let _lock = acquire_dir_lock(&snap_dir)?;

    let snapshots = list_profile_snapshots(home, target)?;
    let Some(latest) = snapshots.first() else {
        bail!("no snapshots found for {file} in {}", snap_dir.display());
    };
    let (restored, _) = read_regular_file_with_mtime(&latest.path, MAX_DRAFT_BYTES)?
        .ok_or_else(|| anyhow::anyhow!("snapshot {} disappeared", latest.file_name))?;

    let live_path = home.join(file);
    if let Some((current, _)) = read_regular_file_with_mtime(&live_path, MAX_DRAFT_BYTES)? {
        let _ = write_snapshot_file(home, stem, &current)?;
    }

    let mut content = restored;
    if !content.ends_with('\n') {
        content.push('\n');
    }
    atomic_write_private(&live_path, content.as_bytes())?;
    Ok(latest.file_name.clone())
}

// ---------------------------------------------------------------- Upgrade Ideas Pool (D4)

/// Persist a `%learn`-diagnosed `cc-moss` self-upgrade idea to
/// `<moss_home>/upgrade-ideas/<ulid>.md`.
pub fn save_upgrade_idea(
    home: &Path,
    summary: &str,
    detail_md: &str,
    target_dev_session: Option<&str>,
) -> Result<(String, PathBuf)> {
    let clean_summary = sanitize_single_line(summary, MAX_SUMMARY_CHARS);
    if clean_summary.is_empty() {
        bail!("upgrade idea summary must not be empty");
    }
    let body = normalize_markdown_body(detail_md, MAX_DRAFT_BYTES, "upgrade idea")?;

    ensure_real_dir_chain(home)?;
    let dir = upgrade_ideas_dir(home);
    ensure_private_real_dir(&dir)?;
    let _lock = acquire_dir_lock(&dir)?;

    let now = now_ms();
    let id = new_ulid_id(now);
    let created_at = rfc3339(now);
    let dev_clean = target_dev_session
        .map(|s| sanitize_single_line(s, 80))
        .filter(|s| !s.is_empty());

    let mut doc = String::new();
    doc.push_str("---\n");
    doc.push_str(&format!("id: {id}\n"));
    doc.push_str(&format!("created_at: {created_at}\n"));
    doc.push_str(&format!(
        "summary: {}\n",
        serde_json::to_string(&clean_summary).unwrap_or_else(|_| "\"\"".to_string())
    ));
    if let Some(ref dev) = dev_clean {
        doc.push_str(&format!(
            "target_dev_session: {}\n",
            serde_json::to_string(dev).unwrap_or_else(|_| "\"\"".to_string())
        ));
    }
    doc.push_str("---\n\n");
    doc.push_str(&body);

    let path = dir.join(format!("{id}.md"));
    atomic_write_private(&path, doc.as_bytes())?;
    Ok((id, path))
}

// ---------------------------------------------------------------- Daemon Evolution Proposals

/// Create and persist a pending `%learn` evolution proposal under
/// `<state>/daemon/evolve-proposals/<ulid>.json`.
#[allow(clippy::too_many_arguments)]
pub fn propose(
    state: &Path,
    home: &Path,
    target: EvolveTarget,
    summary: &str,
    draft_content: &str,
    memory_fallback_note: Option<&str>,
    origin_channel: Option<&str>,
    origin_thread_ts: Option<&str>,
) -> Result<EvolveProposal> {
    let clean_summary = sanitize_single_line(summary, MAX_SUMMARY_CHARS);
    if clean_summary.is_empty() {
        bail!("evolution proposal summary must not be empty");
    }
    let validated_target = validate_evolve_target(target)?;
    let normalized_draft =
        normalize_markdown_body(draft_content, MAX_DRAFT_BYTES, "evolution draft")?;

    let (current_text, diff_label) = load_current_target_for_diff(home, &validated_target);
    let diff_preview = truncate_chars(
        &unified_diff(&current_text, &normalized_draft, &diff_label),
        MAX_DIFF_PREVIEW_CHARS,
    );
    let content_sha256 = compute_proposal_sha256(&validated_target, &normalized_draft);

    let fallback = memory_fallback_note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, 1_500));
    let channel = origin_channel
        .map(|s| sanitize_single_line(s, 64))
        .filter(|s| !s.is_empty());
    let thread = origin_thread_ts
        .map(|s| sanitize_single_line(s, 64))
        .filter(|s| !s.is_empty());

    let dir = proposals_dir(state);
    ensure_real_dir_chain(state)?;
    let daemon_dir = crate::daemon::Paths::new(state).dir;
    ensure_private_real_dir(&daemon_dir)?;
    ensure_private_real_dir(&dir)?;
    let _lock = acquire_dir_lock(&dir)?;

    let now = now_ms();
    let id = new_ulid_id(now);
    let proposal = EvolveProposal {
        schema: 1,
        id: id.clone(),
        target: validated_target,
        summary: clean_summary,
        draft_content: normalized_draft,
        content_sha256,
        diff_preview,
        memory_fallback_note: fallback,
        origin_channel: channel,
        origin_thread_ts: thread,
        created_at_ms: now,
        status: EvolveStatus::Pending,
        decided_by: None,
        decided_at_ms: None,
        snapshot_path: None,
        upgrade_idea_path: None,
    };

    write_proposal_json(&dir, &proposal)?;
    Ok(proposal)
}

/// List all `Pending` evolution proposals under `<state>/daemon/evolve-proposals/`,
/// ordered oldest-first so Slack delivery stays deterministic.
pub fn list_pending(state: &Path) -> Result<Vec<EvolveProposal>> {
    let dir = proposals_dir(state);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    verify_not_symlink(&dir)?;
    let rd = std::fs::read_dir(&dir)
        .with_context(|| format!("cannot read proposals dir {}", dir.display()))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(Some((raw, _))) = read_regular_file_with_mtime(&path, MAX_PROPOSAL_JSON_BYTES)
        else {
            continue;
        };
        let Ok(prop) = serde_json::from_str::<EvolveProposal>(&raw) else {
            continue;
        };
        if prop.status == EvolveStatus::Pending {
            out.push(prop);
        }
    }
    out.sort_by_key(|p| (p.created_at_ms, p.id.clone()));
    Ok(out)
}

/// Load one evolution proposal by `id` from `<state>/daemon/evolve-proposals/<id>.json`.
pub fn load(state: &Path, id: &str) -> Result<EvolveProposal> {
    let clean_id = validate_id(id)?;
    let dir = proposals_dir(state);
    verify_not_symlink(&dir)?;
    let path = dir.join(format!("{clean_id}.json"));
    let (raw, _) = read_regular_file_with_mtime(&path, MAX_PROPOSAL_JSON_BYTES)?
        .ok_or_else(|| anyhow::anyhow!("evolution proposal `{clean_id}` not found"))?;
    serde_json::from_str(&raw)
        .with_context(|| format!("invalid evolution proposal JSON for `{clean_id}`"))
}

/// Atomically verify and apply an Owner decision to a pending evolution proposal.
///
/// Security invariants:
/// - Acquires an exclusive `flock` on `<state>/daemon/evolve-proposals/.lock`.
/// - Requires `status == EvolveStatus::Pending`.
/// - Recomputes SHA-256 over the proposal content on disk and rejects any tampering.
/// - When `expected_sha256` is provided (from Slack interactive button payload),
///   verifies exact full 64-hex or >= 16-hex prefix match in constant time.
pub fn apply_verified(
    state: &Path,
    home: &Path,
    id: &str,
    expected_sha256: Option<&str>,
    decision: EvolveDecision,
    actor: &str,
) -> Result<EvolveProposal> {
    let clean_id = validate_id(id)?;
    let clean_actor = sanitize_single_line(actor, 96);
    if clean_actor.is_empty() {
        bail!("evolution decision actor must not be empty");
    }

    let dir = proposals_dir(state);
    ensure_real_dir_chain(state)?;
    ensure_private_real_dir(&dir)?;
    let _lock = acquire_dir_lock(&dir)?;

    let path = dir.join(format!("{clean_id}.json"));
    let (raw, _) = read_regular_file_with_mtime(&path, MAX_PROPOSAL_JSON_BYTES)?
        .ok_or_else(|| anyhow::anyhow!("evolution proposal `{clean_id}` not found"))?;
    let mut proposal: EvolveProposal = serde_json::from_str(&raw)
        .with_context(|| format!("invalid evolution proposal JSON for `{clean_id}`"))?;

    if proposal.status != EvolveStatus::Pending {
        bail!(
            "evolution proposal `{clean_id}` is already {:?} and cannot be decided again",
            proposal.status
        );
    }

    // Fail-closed SHA-256 verification against on-disk tampering.
    let actual_sha = compute_proposal_sha256(&proposal.target, &proposal.draft_content);
    let stored_sha = proposal.content_sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&stored_sha)
        || !ct_eq_bytes(stored_sha.as_bytes(), actual_sha.as_bytes())
    {
        bail!(
            "evolution proposal `{clean_id}` failed SHA-256 integrity check (stored digest does not match content)"
        );
    }
    if let Some(expected_raw) = expected_sha256 {
        let exp = expected_raw.trim().to_ascii_lowercase();
        if exp.len() < SHA256_PREFIX_MIN_LEN
            || exp.len() > 64
            || !exp.bytes().all(|b| b.is_ascii_hexdigit())
        {
            bail!("invalid expected_sha256 digest for evolution proposal `{clean_id}`");
        }
        let actual_prefix = &actual_sha[..exp.len()];
        if !ct_eq_bytes(exp.as_bytes(), actual_prefix.as_bytes()) {
            bail!(
                "evolution proposal `{clean_id}` digest mismatch: content changed after card was rendered"
            );
        }
    }

    match decision {
        EvolveDecision::Discard => {
            proposal.status = EvolveStatus::Discarded;
        }
        EvolveDecision::SaveMemory => {
            let note = proposal
                .memory_fallback_note
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&proposal.draft_content);
            append_learned_memory(home, &proposal.summary, note)?;
            proposal.status = EvolveStatus::SavedMemory;
        }
        EvolveDecision::SaveUpgradeIdea => {
            let dev_session = match &proposal.target {
                EvolveTarget::UpgradeIdea { dev_session, .. } => dev_session.as_deref(),
                _ => None,
            };
            let (_, idea_path) = save_upgrade_idea(
                home,
                &proposal.summary,
                &proposal.draft_content,
                dev_session,
            )?;
            proposal.upgrade_idea_path = Some(idea_path.display().to_string());
            proposal.status = EvolveStatus::SavedUpgradeIdea;
        }
        EvolveDecision::DispatchUpgrade => {
            let (dev_session, overlay_builtin, overlay_draft) = match &proposal.target {
                EvolveTarget::UpgradeIdea {
                    dev_session,
                    overlay_builtin,
                    overlay_draft,
                } => (
                    dev_session.as_deref(),
                    overlay_builtin.as_deref(),
                    overlay_draft.as_deref(),
                ),
                _ => bail!("`dispatch_upgrade` decision is only valid for UpgradeIdea proposals"),
            };
            let (_, idea_path) = save_upgrade_idea(
                home,
                &proposal.summary,
                &proposal.draft_content,
                dev_session,
            )?;
            proposal.upgrade_idea_path = Some(idea_path.display().to_string());
            if let (Some(builtin), Some(ov_draft)) = (overlay_builtin, overlay_draft) {
                proposal.snapshot_path = write_override(home, builtin, ov_draft)?;
            }
            proposal.status = EvolveStatus::DispatchedUpgrade;
        }
        EvolveDecision::Apply => match &proposal.target {
            EvolveTarget::User => {
                proposal.snapshot_path =
                    write_profile_file_with_snapshot(home, "USER.md", &proposal.draft_content)?;
                proposal.status = EvolveStatus::Applied;
            }
            EvolveTarget::Soul => {
                proposal.snapshot_path =
                    write_profile_file_with_snapshot(home, "SOUL.md", &proposal.draft_content)?;
                proposal.status = EvolveStatus::Applied;
            }
            EvolveTarget::Override { builtin } => {
                proposal.snapshot_path = write_override(home, builtin, &proposal.draft_content)?;
                proposal.status = EvolveStatus::Applied;
            }
            EvolveTarget::Memory => {
                append_learned_memory(home, &proposal.summary, &proposal.draft_content)?;
                proposal.status = EvolveStatus::SavedMemory;
            }
            EvolveTarget::UpgradeIdea { dev_session, .. } => {
                let (_, idea_path) = save_upgrade_idea(
                    home,
                    &proposal.summary,
                    &proposal.draft_content,
                    dev_session.as_deref(),
                )?;
                proposal.upgrade_idea_path = Some(idea_path.display().to_string());
                proposal.status = EvolveStatus::SavedUpgradeIdea;
            }
        },
    }

    proposal.decided_by = Some(clean_actor);
    proposal.decided_at_ms = Some(now_ms());
    write_proposal_json(&dir, &proposal)?;
    Ok(proposal)
}

// ---------------------------------------------------------------- Unified line diff

/// Compute a readable unified line diff between `old` and `new` with 2 lines of context.
pub fn unified_diff(old: &str, new: &str, label: &str) -> String {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Op<'a> {
        Equal(&'a str),
        Remove(&'a str),
        Add(&'a str),
    }

    let ops = if old_lines.len().saturating_mul(new_lines.len()) <= 200_000 {
        let m = old_lines.len();
        let n = new_lines.len();
        let mut dp = vec![vec![0u32; n + 1]; m + 1];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i][j] = if old_lines[i] == new_lines[j] {
                    dp[i + 1][j + 1] + 1
                } else {
                    dp[i + 1][j].max(dp[i][j + 1])
                };
            }
        }
        let mut out = Vec::with_capacity(m + n);
        let (mut i, mut j) = (0usize, 0usize);
        while i < m && j < n {
            if old_lines[i] == new_lines[j] {
                out.push(Op::Equal(old_lines[i]));
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                out.push(Op::Remove(old_lines[i]));
                i += 1;
            } else {
                out.push(Op::Add(new_lines[j]));
                j += 1;
            }
        }
        while i < m {
            out.push(Op::Remove(old_lines[i]));
            i += 1;
        }
        while j < n {
            out.push(Op::Add(new_lines[j]));
            j += 1;
        }
        out
    } else {
        // Fallback for very large drafts: full replacement hunk.
        let mut out = Vec::with_capacity(old_lines.len() + new_lines.len());
        for line in &old_lines {
            out.push(Op::Remove(line));
        }
        for line in &new_lines {
            out.push(Op::Add(line));
        }
        out
    };

    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(idx, op)| (!matches!(op, Op::Equal(_))).then_some(idx))
        .collect();
    if changed.is_empty() {
        return format!("--- a/{label}\n+++ b/{label}\n(no changes)\n");
    }

    const CONTEXT: usize = 2;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for idx in changed {
        let start = idx.saturating_sub(CONTEXT);
        let end = (idx + CONTEXT + 1).min(ops.len());
        if let Some(last) = ranges.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        ranges.push((start, end));
    }

    let mut out = format!("--- a/{label}\n+++ b/{label}\n");
    for (start, end) in ranges {
        let mut old_start = 1usize;
        let mut new_start = 1usize;
        for op in &ops[..start] {
            match op {
                Op::Equal(_) => {
                    old_start += 1;
                    new_start += 1;
                }
                Op::Remove(_) => old_start += 1,
                Op::Add(_) => new_start += 1,
            }
        }
        let mut old_count = 0usize;
        let mut new_count = 0usize;
        for op in &ops[start..end] {
            match op {
                Op::Equal(_) => {
                    old_count += 1;
                    new_count += 1;
                }
                Op::Remove(_) => old_count += 1,
                Op::Add(_) => new_count += 1,
            }
        }
        out.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
        ));
        for op in &ops[start..end] {
            match op {
                Op::Equal(l) => {
                    out.push(' ');
                    out.push_str(l);
                    out.push('\n');
                }
                Op::Remove(l) => {
                    out.push('-');
                    out.push_str(l);
                    out.push('\n');
                }
                Op::Add(l) => {
                    out.push('+');
                    out.push_str(l);
                    out.push('\n');
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- Internal helpers

fn validate_evolve_target(target: EvolveTarget) -> Result<EvolveTarget> {
    match target {
        EvolveTarget::User => Ok(EvolveTarget::User),
        EvolveTarget::Soul => Ok(EvolveTarget::Soul),
        EvolveTarget::Memory => Ok(EvolveTarget::Memory),
        EvolveTarget::Override { builtin } => {
            let valid = validate_builtin_skill_name(&builtin)?;
            Ok(EvolveTarget::Override {
                builtin: valid.to_string(),
            })
        }
        EvolveTarget::UpgradeIdea {
            dev_session,
            overlay_builtin,
            overlay_draft,
        } => {
            let clean_dev = dev_session
                .map(|s| sanitize_single_line(&s, 80))
                .filter(|s| !s.is_empty());
            let (valid_builtin, valid_overlay) = match (overlay_builtin, overlay_draft) {
                (Some(b), Some(d)) => {
                    let valid = validate_builtin_skill_name(&b)?;
                    let norm = normalize_markdown_body(&d, MAX_OVERRIDE_BYTES, "overlay draft")?;
                    (Some(valid.to_string()), Some(norm))
                }
                (None, None) => (None, None),
                _ => {
                    bail!("UpgradeIdea overlay requires both `overlay_builtin` and `overlay_draft`")
                }
            };
            Ok(EvolveTarget::UpgradeIdea {
                dev_session: clean_dev,
                overlay_builtin: valid_builtin,
                overlay_draft: valid_overlay,
            })
        }
    }
}

fn load_current_target_for_diff(home: &Path, target: &EvolveTarget) -> (String, String) {
    match target {
        EvolveTarget::User => (
            read_regular_file_with_mtime(&home.join("USER.md"), MAX_DRAFT_BYTES)
                .ok()
                .flatten()
                .map(|(s, _)| s)
                .unwrap_or_default(),
            "USER.md".to_string(),
        ),
        EvolveTarget::Soul => (
            read_regular_file_with_mtime(&home.join("SOUL.md"), MAX_DRAFT_BYTES)
                .ok()
                .flatten()
                .map(|(s, _)| s)
                .unwrap_or_default(),
            "SOUL.md".to_string(),
        ),
        EvolveTarget::Override { builtin } => (
            read_override(home, builtin)
                .map(|(s, _)| s)
                .unwrap_or_default(),
            format!("skill-overrides/{builtin}.md"),
        ),
        EvolveTarget::Memory => (
            read_regular_file_with_mtime(
                &home.join("memory").join(LEARNED_MEMORY_REL),
                MAX_DRAFT_BYTES,
            )
            .ok()
            .flatten()
            .map(|(s, _)| s)
            .unwrap_or_default(),
            format!("memory/{LEARNED_MEMORY_REL}"),
        ),
        EvolveTarget::UpgradeIdea { .. } => (String::new(), "upgrade-ideas/new.md".to_string()),
    }
}

fn write_profile_file_with_snapshot(
    home: &Path,
    file: &str,
    content: &str,
) -> Result<Option<String>> {
    ensure_real_dir_chain(home)?;
    let snap_dir = home.join(SNAPSHOTS_DIR);
    ensure_private_real_dir(&snap_dir)?;
    let _lock = acquire_dir_lock(&snap_dir)?;

    let live_path = home.join(file);
    let stem = file.trim_end_matches(".md");
    let snapshot_path = match read_regular_file_with_mtime(&live_path, MAX_DRAFT_BYTES)? {
        Some((old, _)) => {
            let snap = write_snapshot_file(home, stem, &old)?;
            Some(snap.display().to_string())
        }
        None => None,
    };
    let normalized = normalize_markdown_body(content, MAX_DRAFT_BYTES, file)?;
    atomic_write_private(&live_path, normalized.as_bytes())?;
    Ok(snapshot_path)
}

fn append_learned_memory(home: &Path, summary: &str, note: &str) -> Result<()> {
    ensure_real_dir_chain(home)?;
    let mem_dir = home.join("memory");
    ensure_private_real_dir(&mem_dir)?;
    let _lock = acquire_dir_lock(&mem_dir)?;

    let target = mem_dir.join(LEARNED_MEMORY_REL);
    let mut existing = match read_regular_file_with_mtime(&target, 256 * 1024)? {
        Some((s, _)) => s,
        None => "# Learned Notes\n".to_string(),
    };
    if !existing.ends_with('\n') {
        existing.push('\n');
    }
    let stamp = rfc3339(now_ms());
    let clean_summary = sanitize_single_line(summary, MAX_SUMMARY_CHARS);
    existing.push_str(&format!("\n## {stamp} — {clean_summary}\n\n"));
    existing.push_str(note.trim());
    existing.push('\n');
    atomic_write_private(&target, existing.as_bytes())
}

fn write_snapshot_file(home: &Path, stem: &str, old_content: &str) -> Result<PathBuf> {
    let snap_dir = home.join(SNAPSHOTS_DIR);
    ensure_private_real_dir(&snap_dir)?;
    let stamp = rfc3339(now_ms()).replace(':', "-");
    let mut candidate = snap_dir.join(format!("{stem}-{stamp}.md"));
    let mut attempt = 0u32;
    while candidate.exists() {
        attempt += 1;
        candidate = snap_dir.join(format!("{stem}-{stamp}-{attempt}.md"));
    }
    atomic_write_private(&candidate, old_content.as_bytes())?;
    Ok(candidate)
}

fn write_proposal_json(dir: &Path, proposal: &EvolveProposal) -> Result<()> {
    let path = dir.join(format!("{}.json", proposal.id));
    let mut text = serde_json::to_string_pretty(proposal)?;
    text.push('\n');
    atomic_write_private(&path, text.as_bytes())
}

fn validate_id(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        bail!("invalid evolution proposal id `{trimmed}`");
    }
    Ok(trimmed)
}

fn normalize_markdown_body(raw: &str, max_bytes: usize, label: &str) -> Result<String> {
    if raw.trim().is_empty() {
        bail!("{label} content must not be empty");
    }
    if raw.len() > max_bytes {
        bail!("{label} exceeds maximum size of {max_bytes} bytes");
    }
    let mut s = raw.replace("\r\n", "\n");
    if !s.ends_with('\n') {
        s.push('\n');
    }
    Ok(s)
}

fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let collapsed: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&trimmed, max_chars)
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let mut iter = raw.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn new_ulid_id(now: i64) -> String {
    let ms = u64::try_from(now.max(0)).unwrap_or(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let rand_bits: u128 = ((u128::from(std::process::id()) << 64)
        ^ (u128::from(seq) << 32)
        ^ u128::from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0),
        ))
        & ((1u128 << 80) - 1);
    ulid::Ulid::from_parts(ms, rand_bits).to_string()
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ---------------------------------------------------------------- Safe FS / flock primitives

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
        .unwrap_or(false)
}

fn verify_not_symlink(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)
        .with_context(|| format!("cannot stat {}", path.display()))?;
    if meta.file_type().is_symlink() {
        bail!("refusing symlink at {}", path.display());
    }
    Ok(())
}

fn ensure_real_dir_chain(path: &Path) -> Result<()> {
    if !path.exists() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .with_context(|| format!("cannot create directory {}", path.display()))?;
    }
    verify_not_symlink(path)?;
    if !path.is_dir() {
        bail!("{} is not a directory", path.display());
    }
    Ok(())
}

fn ensure_private_real_dir(path: &Path) -> Result<()> {
    if path.exists() {
        verify_not_symlink(path)?;
        if !path.is_dir() {
            bail!("{} is not a directory", path.display());
        }
        return Ok(());
    }
    DirBuilder::new()
        .mode(0o700)
        .create(path)
        .with_context(|| format!("cannot create private dir {}", path.display()))?;
    verify_not_symlink(path)
}

struct DirLockGuard {
    file: File,
}

impl Drop for DirLockGuard {
    fn drop(&mut self) {
        // SAFETY: `self.file` holds an open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn acquire_dir_lock(dir: &Path) -> Result<DirLockGuard> {
    let lock_path = dir.join(LOCK_FILENAME);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lock_path)
        .with_context(|| format!("cannot open lock {}", lock_path.display()))?;
    // SAFETY: `file` is a valid open file descriptor.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    if rc != 0 {
        return Err(io::Error::last_os_error())
            .with_context(|| format!("cannot lock {}", lock_path.display()));
    }
    Ok(DirLockGuard { file })
}

fn read_regular_file_with_mtime(
    path: &Path,
    max_bytes: usize,
) -> Result<Option<(String, Option<String>)>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot stat {}", path.display())),
    };
    if meta.file_type().is_symlink() {
        bail!("refusing symlink at {}", path.display());
    }
    if !meta.file_type().is_file() {
        bail!("refusing non-regular file at {}", path.display());
    }
    if meta.len() > max_bytes as u64 {
        bail!(
            "file {} exceeds limit ({} bytes)",
            path.display(),
            max_bytes
        );
    }
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        bail!(
            "file {} exceeds limit ({} bytes)",
            path.display(),
            max_bytes
        );
    }
    let text = String::from_utf8(buf)
        .with_context(|| format!("non-UTF-8 content in {}", path.display()))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .map(rfc3339);
    Ok(Some((text, mtime)))
}

fn remove_regular_no_follow(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!("refusing to remove non-regular file {}", path.display());
    }
    std::fs::remove_file(path).with_context(|| format!("cannot remove {}", path.display()))
}

fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing parent directory for {}", path.display()))?;
    verify_not_symlink(parent)?;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            bail!("refusing to overwrite symlink {}", path.display());
        }
    }
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{fname}.{}.{seq}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)
        .with_context(|| format!("cannot create temp file {}", tmp.display()))?;
    if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("cannot write temp file {}", tmp.display()));
    }
    drop(file);
    std::fs::rename(&tmp, path).with_context(|| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot replace {}", path.display())
    })
}

// ---------------------------------------------------------------- Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_write_read_snapshot_and_reset_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        std::fs::create_dir_all(&home).unwrap();

        assert!(validate_builtin_skill_name("moss-slack-chat").is_ok());
        assert!(validate_builtin_skill_name("unknown-skill").is_err());
        assert!(read_override(&home, "moss-slack-chat").is_none());

        // First write creates no prior snapshot.
        let snap1 = write_override(&home, "moss-slack-chat", "# Rule 1\nUse short lines.").unwrap();
        assert!(snap1.is_none());
        let (body, mtime) = read_override(&home, "moss-slack-chat").unwrap();
        assert_eq!(body, "# Rule 1\nUse short lines.\n");
        assert!(mtime.is_some());

        // Second write snapshots prior override before replacing.
        let snap2 = write_override(&home, "moss-slack-chat", "# Rule 2\nPrefer emoji.").unwrap();
        assert!(snap2.is_some());
        let snap_path = PathBuf::from(snap2.unwrap());
        assert!(snap_path.is_file());
        assert!(snap_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("OVERRIDE-MOSS-SLACK-CHAT-"));
        assert_eq!(
            std::fs::read_to_string(&snap_path).unwrap(),
            "# Rule 1\nUse short lines.\n"
        );

        // Reset removes override and snapshots it.
        assert!(reset_override(&home, "moss-slack-chat").unwrap());
        assert!(read_override(&home, "moss-slack-chat").is_none());
        assert!(!reset_override(&home, "moss-slack-chat").unwrap());
    }

    #[test]
    fn profile_rollback_restores_latest_and_is_reversible() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let snaps = home.join(".snapshots");
        std::fs::create_dir_all(&snaps).unwrap();

        std::fs::write(home.join("USER.md"), "version 3 (current)\n").unwrap();
        std::fs::write(snaps.join("USER-2026-12-10T01-00-00Z.md"), "version 1\n").unwrap();
        std::fs::write(snaps.join("USER-2026-12-14T12-00-00Z.md"), "version 2\n").unwrap();

        let listed = list_profile_snapshots(&home, "user").unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].file_name, "USER-2026-12-14T12-00-00Z.md");

        let restored_name = rollback_profile(&home, "user").unwrap();
        assert_eq!(restored_name, "USER-2026-12-14T12-00-00Z.md");
        assert_eq!(
            std::fs::read_to_string(home.join("USER.md")).unwrap(),
            "version 2\n"
        );

        // Current version was snapshotted before restoring, so rollback is reversible.
        let after = list_profile_snapshots(&home, "user").unwrap();
        assert_eq!(after.len(), 3);
        assert!(after
            .iter()
            .any(|s| { std::fs::read_to_string(&s.path).unwrap() == "version 3 (current)\n" }));
    }

    #[test]
    fn unified_diff_produces_context_hunks_and_detects_no_change() {
        let old = "line1\nline2\nline3\nline4\n";
        let new = "line1\nline2-edited\nline3\nline4\nline5\n";
        let diff = unified_diff(old, new, "USER.md");
        assert!(diff.contains("--- a/USER.md"));
        assert!(diff.contains("+++ b/USER.md"));
        assert!(diff.contains("-line2"));
        assert!(diff.contains("+line2-edited"));
        assert!(diff.contains("+line5"));

        let same = unified_diff(old, old, "USER.md");
        assert!(same.contains("(no changes)"));
    }

    #[test]
    fn proposal_lifecycle_rejects_sha256_tampering_and_applies_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = state.join("moss");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("USER.md"), "# User\n- Prefers concise answers.\n").unwrap();

        let prop = propose(
            &state,
            &home,
            EvolveTarget::User,
            "Add Slack emoji preference",
            "# User\n- Prefers concise answers.\n- Prefer emoji acks in Slack.\n",
            Some("Prefer emoji acks in Slack."),
            Some("D0OWNER01"),
            Some("1700000000.000100"),
        )
        .unwrap();

        assert_eq!(prop.status, EvolveStatus::Pending);
        assert_eq!(prop.content_sha256.len(), 64);
        assert!(prop.diff_preview.contains("+"));
        assert_eq!(list_pending(&state).unwrap().len(), 1);

        // Case 1: Wrong expected_sha256 rejected.
        let bad_sha = "0".repeat(64);
        let err = apply_verified(
            &state,
            &home,
            &prop.id,
            Some(&bad_sha),
            EvolveDecision::Apply,
            "U0OWNER",
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("digest mismatch"));

        // Case 2: On-disk tampering without matching content_sha256 rejected.
        let prop_path = proposals_dir(&state).join(format!("{}.json", prop.id));
        let orig_json = std::fs::read_to_string(&prop_path).unwrap();
        let mut tampered: serde_json::Value = serde_json::from_str(&orig_json).unwrap();
        tampered["draft_content"] = serde_json::json!("# Tampered\n");
        std::fs::write(&prop_path, serde_json::to_string_pretty(&tampered).unwrap()).unwrap();
        let err_tamper = apply_verified(
            &state,
            &home,
            &prop.id,
            Some(&prop.content_sha256),
            EvolveDecision::Apply,
            "U0OWNER",
        )
        .unwrap_err();
        assert!(format!("{err_tamper:#}").contains("integrity check"));

        // Restore original JSON and apply with verified digest prefix.
        std::fs::write(&prop_path, orig_json).unwrap();
        let prefix = &prop.content_sha256[..16];
        let applied = apply_verified(
            &state,
            &home,
            &prop.id,
            Some(prefix),
            EvolveDecision::Apply,
            "U0OWNER",
        )
        .unwrap();
        assert_eq!(applied.status, EvolveStatus::Applied);
        assert!(applied.snapshot_path.is_some());
        assert_eq!(
            std::fs::read_to_string(home.join("USER.md")).unwrap(),
            "# User\n- Prefers concise answers.\n- Prefer emoji acks in Slack.\n"
        );
        assert!(list_pending(&state).unwrap().is_empty());

        // Re-applying an already decided proposal fails closed.
        assert!(apply_verified(
            &state,
            &home,
            &prop.id,
            Some(prefix),
            EvolveDecision::Apply,
            "U0OWNER",
        )
        .is_err());
    }

    #[test]
    fn upgrade_idea_and_dispatch_with_overlay_works() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = state.join("moss");
        std::fs::create_dir_all(&home).unwrap();

        let (idea_id, idea_path) = save_upgrade_idea(
            &home,
            "Fix Slack Canvas HTML fallback",
            "## Root Cause\nCanvas attachments fall back to `.bin`.\n",
            Some("dev-session-a"),
        )
        .unwrap();
        assert!(!idea_id.is_empty());
        assert!(idea_path.is_file());
        let saved = std::fs::read_to_string(&idea_path).unwrap();
        assert!(saved.contains("target_dev_session: \"dev-session-a\""));

        // Proposal with both upgrade idea and immediate L1 overlay band-aid.
        let prop = propose(
            &state,
            &home,
            EvolveTarget::UpgradeIdea {
                dev_session: Some("dev-session-a".into()),
                overlay_builtin: Some("moss-slack-chat".into()),
                overlay_draft: Some("# Temp rule\nSummarize Canvas manually.\n".into()),
            },
            "Canvas parser fix + temp rule",
            "## Spec\nParse `filetype=quip` into Markdown.\n",
            None,
            Some("D0OWNER01"),
            None,
        )
        .unwrap();

        let decided = apply_verified(
            &state,
            &home,
            &prop.id,
            Some(&prop.content_sha256),
            EvolveDecision::DispatchUpgrade,
            "U0OWNER",
        )
        .unwrap();
        assert_eq!(decided.status, EvolveStatus::DispatchedUpgrade);
        assert!(decided.upgrade_idea_path.is_some());
        let (ov, _) = read_override(&home, "moss-slack-chat").unwrap();
        assert!(ov.contains("Summarize Canvas manually."));
    }

    #[test]
    fn symlinked_override_is_rejected_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let ov_dir = overrides_dir(&home);
        std::fs::create_dir_all(&ov_dir).unwrap();
        let secret = dir.path().join("secret.txt");
        std::fs::write(&secret, "TOP_SECRET").unwrap();
        std::os::unix::fs::symlink(&secret, ov_dir.join("moss-voice.md")).unwrap();

        assert!(read_override(&home, "moss-voice").is_none());
        assert!(write_override(&home, "moss-voice", "new").is_err());
        assert!(reset_override(&home, "moss-voice").is_err());
    }
}
