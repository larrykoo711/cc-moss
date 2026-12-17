//! Slack App Socket Mode bridge, Keychain credential storage, Fail-Closed
//! authorization policy, Web API client, and native Block Kit interactive UI.

pub mod api;
pub mod app_home;
pub mod approval;
pub mod blockkit;
pub mod burst;
pub mod canvas;
pub mod context;
pub mod delivery;
pub mod files;
pub mod format;
pub mod keychain;
pub mod manifest;
pub mod policy;
pub mod response_sla;
pub mod routing;
pub mod socket;
pub mod step_up;
pub mod untrusted;
pub mod visual_brief;

use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::moss::inspect;

/// Schema version for `cc-moss slack status --json` and `slack-status.json`.
pub const STATUS_SCHEMA: u32 = 1;

/// Maximum age (ms) for a `connected: true` Slack status snapshot before it is
/// treated as stale when reading `slack-status.json` (3 minutes; bridge refreshes every 30s).
pub const STATUS_FRESHNESS_MS: i64 = 180_000;

/// Non-secret connection status snapshot written to `<state>/daemon/slack-status.json`
/// and printed by `cc-moss slack status --json`.
///
/// Matches `SlackStatus` in `apps/macos/Sources/MossKit/SlackSettings.swift`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackStatus {
    pub schema: u32,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_avatar_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_avatar_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_avatar_path: Option<String>,
    #[serde(default)]
    pub keychain_locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Whether `files:write`/`files:read` manifest scopes are verified ready
    /// (`false` when missing_scope was observed or not yet verified).
    #[serde(default)]
    pub file_scopes_ready: bool,
    /// Number of pending `skills-user/` proposals waiting for Owner approval.
    #[serde(default)]
    pub pending_skill_proposals: usize,
    /// Number of active Step-Up approvals waiting for Owner confirmation.
    #[serde(default)]
    pub pending_step_up_count: usize,
    /// PID of the daemon process owning the active Socket Mode connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_pid: Option<u32>,
    /// Unix epoch milliseconds when this status snapshot was last written or refreshed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_ms: Option<i64>,
}

impl Default for SlackStatus {
    fn default() -> Self {
        Self {
            schema: STATUS_SCHEMA,
            connected: false,
            workspace_name: None,
            bot_user_id: None,
            bot_name: None,
            bot_display_name: None,
            bot_avatar_file: None,
            bot_avatar_path: None,
            owner_user_id: None,
            owner_username: None,
            owner_display_name: None,
            owner_avatar_path: None,
            keychain_locked: false,
            last_error: None,
            file_scopes_ready: false,
            pending_skill_proposals: 0,
            pending_step_up_count: 0,
            daemon_pid: None,
            updated_at_ms: None,
        }
    }
}

impl SlackStatus {
    /// Return a copy whose string fields are trimmed, whose display fields are
    /// stripped of ASCII control characters and redacted, and whose `last_error`
    /// is redacted so no credential can ever be written to disk or stdout.
    pub fn sanitized(&self) -> Self {
        Self {
            schema: STATUS_SCHEMA,
            connected: self.connected,
            workspace_name: clean_display_opt(self.workspace_name.as_deref()),
            bot_user_id: clean_opt(self.bot_user_id.as_deref()),
            bot_name: clean_display_opt(self.bot_name.as_deref()),
            bot_display_name: clean_display_opt(self.bot_display_name.as_deref()),
            bot_avatar_file: clean_avatar_file(self.bot_avatar_file.as_deref()),
            bot_avatar_path: clean_opt(self.bot_avatar_path.as_deref()),
            owner_user_id: clean_opt(self.owner_user_id.as_deref()),
            owner_username: clean_opt(self.owner_username.as_deref()),
            owner_display_name: clean_display_opt(self.owner_display_name.as_deref()),
            owner_avatar_path: clean_opt(self.owner_avatar_path.as_deref()),
            keychain_locked: self.keychain_locked,
            last_error: clean_opt(self.last_error.as_deref()).map(|e| inspect::redact(&e)),
            file_scopes_ready: self.file_scopes_ready,
            pending_skill_proposals: self.pending_skill_proposals,
            pending_step_up_count: self.pending_step_up_count,
            daemon_pid: self.daemon_pid.filter(|&pid| pid > 0),
            updated_at_ms: self.updated_at_ms.filter(|&ts| ts > 0),
        }
    }

    /// Reconcile `connected` against recorded `daemon_pid` liveness and
    /// `updated_at_ms` freshness so crashed or stalled bridges never falsely
    /// report `connected: true`.
    pub fn with_liveness_checked(mut self, now_ms: i64) -> Self {
        if !self.connected {
            return self;
        }
        if let Some(pid) = self.daemon_pid {
            if pid == 0 || !crate::proc::is_alive(pid, None) {
                self.connected = false;
                if self.last_error.is_none() {
                    self.last_error = Some("Slack bridge daemon is not running".into());
                }
                return self;
            }
        }
        if let Some(ts) = self.updated_at_ms {
            if now_ms.saturating_sub(ts) > STATUS_FRESHNESS_MS {
                self.connected = false;
                if self.last_error.is_none() {
                    self.last_error = Some("Slack bridge status heartbeat is stale".into());
                }
            }
        }
        self
    }
}

fn clean_opt(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn clean_display_opt(v: Option<&str>) -> Option<String> {
    let raw = v?;
    let redacted = inspect::redact(raw);
    let stripped: String = redacted.chars().filter(|c| !c.is_ascii_control()).collect();
    let cleaned = inspect::redact(&stripped);
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

const BOT_AVATAR_FILES: &[&str] = &[
    "bot-avatar.png",
    "bot-avatar.jpg",
    "bot-avatar.jpeg",
    "bot-avatar.webp",
];

/// Validate a cached bot avatar filename (`bot-avatar.{png,jpg,jpeg,webp}`).
pub fn is_valid_bot_avatar_filename(raw: &str) -> bool {
    BOT_AVATAR_FILES.contains(&raw.trim())
}

fn clean_avatar_file(v: Option<&str>) -> Option<String> {
    let raw = v?.trim();
    is_valid_bot_avatar_filename(raw).then(|| raw.to_string())
}

/// Safe `<state>/daemon/bot-avatar.<ext>` path when `filename` is valid and neither
/// `state` nor `<state>/daemon` is a symlink.
pub fn bot_avatar_path(state: &Path, filename: &str) -> Option<PathBuf> {
    if !is_valid_bot_avatar_filename(filename) {
        return None;
    }
    if reject_symlink_dir(state, "state dir").is_err() {
        return None;
    }
    let daemon_dir = crate::daemon::Paths::new(state).dir;
    if reject_symlink_dir(&daemon_dir, "daemon dir").is_err() {
        return None;
    }
    Some(daemon_dir.join(filename.trim()))
}

fn reject_symlink_dir(path: &Path, label: &str) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing symlink at {label}"),
        )),
        Ok(meta) if !meta.file_type().is_dir() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} is not a directory"),
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Atomically persist `<state>/daemon/bot-avatar.<ext>` with `O_NOFOLLOW | O_EXCL` & `0o600`,
/// rejecting symlinked `state`/`daemon` directories and removing any older `bot-avatar.*`
/// with a different extension.
pub fn save_bot_avatar(state: &Path, ext: &str, bytes: &[u8]) -> io::Result<String> {
    let filename = match ext {
        "png" => "bot-avatar.png",
        "jpg" | "jpeg" => "bot-avatar.jpg",
        "webp" => "bot-avatar.webp",
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsupported bot avatar extension `{other}`"),
            ));
        }
    };
    reject_symlink_dir(state, "state dir")?;
    crate::store_dir::ensure_private_dir(state)?;
    reject_symlink_dir(state, "state dir")?;
    let daemon_dir = crate::daemon::Paths::new(state).dir;
    reject_symlink_dir(&daemon_dir, "daemon dir")?;
    crate::store_dir::ensure_private_dir(&daemon_dir)?;
    reject_symlink_dir(&daemon_dir, "daemon dir")?;
    let target = daemon_dir.join(filename);
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing symlink at bot-avatar target",
            ));
        }
    }
    let tmp = daemon_dir.join(format!(".{filename}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, &target)?;

    for other in BOT_AVATAR_FILES {
        if *other != filename {
            let stale = daemon_dir.join(other);
            if std::fs::symlink_metadata(&stale).is_ok_and(|m| m.file_type().is_file()) {
                let _ = std::fs::remove_file(&stale);
            }
        }
    }
    Ok(filename.to_string())
}

/// Find any valid cached `bot-avatar.*` file under `<state>/daemon/` without following symlinks.
pub fn find_cached_bot_avatar(state: &Path) -> Option<(String, PathBuf)> {
    if reject_symlink_dir(state, "state dir").is_err() {
        return None;
    }
    let daemon_dir = crate::daemon::Paths::new(state).dir;
    if reject_symlink_dir(&daemon_dir, "daemon dir").is_err() {
        return None;
    }
    for name in BOT_AVATAR_FILES {
        let p = daemon_dir.join(name);
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
            return Some(((*name).to_string(), p));
        }
    }
    None
}

/// Resolve a cached bot avatar file under `<state>/daemon/` without following
/// symlinks on `state`, `daemon`, or the avatar file itself.
pub fn resolve_bot_avatar_path(state: &Path, preferred_file: Option<&str>) -> Option<PathBuf> {
    if let Some(file) = preferred_file {
        if let Some(path) = bot_avatar_path(state, file) {
            if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
                return Some(path);
            }
        }
    }
    find_cached_bot_avatar(state).map(|(_, path)| path)
}

/// Remove any locally cached `bot-avatar.*` files under `<state>/daemon/`.
pub fn clear_bot_avatars(state: &Path) {
    if reject_symlink_dir(state, "state dir").is_err() {
        return;
    }
    let daemon_dir = crate::daemon::Paths::new(state).dir;
    if reject_symlink_dir(&daemon_dir, "daemon dir").is_err() {
        return;
    }
    for name in BOT_AVATAR_FILES {
        let p = daemon_dir.join(name);
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

const USER_AVATAR_EXTS: &[&str] = &["png", "jpg", "webp"];

fn user_avatars_dir(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state).dir.join("avatars")
}

/// Atomically persist `<state>/daemon/avatars/<user_id>.<ext>` with `O_NOFOLLOW | O_EXCL`
/// & `0o600`, validating `user_id` strictly and rejecting symlinked parent directories.
pub fn save_user_avatar(
    state: &Path,
    user_id: &str,
    ext: &str,
    bytes: &[u8],
) -> io::Result<String> {
    let uid = crate::brain::validate_user_id(user_id).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid user_id for avatar cache: {e}"),
        )
    })?;
    let norm_ext = match ext {
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsupported user avatar extension `{other}`"),
            ));
        }
    };
    let filename = format!("{uid}.{norm_ext}");
    reject_symlink_dir(state, "state dir")?;
    crate::store_dir::ensure_private_dir(state)?;
    reject_symlink_dir(state, "state dir")?;
    let daemon_dir = crate::daemon::Paths::new(state).dir;
    reject_symlink_dir(&daemon_dir, "daemon dir")?;
    crate::store_dir::ensure_private_dir(&daemon_dir)?;
    reject_symlink_dir(&daemon_dir, "daemon dir")?;
    let avatars_dir = user_avatars_dir(state);
    reject_symlink_dir(&avatars_dir, "avatars dir")?;
    crate::store_dir::ensure_private_dir(&avatars_dir)?;
    reject_symlink_dir(&avatars_dir, "avatars dir")?;

    let target = avatars_dir.join(&filename);
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing symlink at user-avatar target",
            ));
        }
    }
    let tmp = avatars_dir.join(format!(".{filename}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, &target)?;

    for other_ext in USER_AVATAR_EXTS {
        if *other_ext != norm_ext {
            let stale = avatars_dir.join(format!("{uid}.{other_ext}"));
            if std::fs::symlink_metadata(&stale).is_ok_and(|m| m.file_type().is_file()) {
                let _ = std::fs::remove_file(&stale);
            }
        }
    }
    Ok(filename)
}

/// Find any valid cached `<user_id>.<ext>` avatar file under `<state>/daemon/avatars/`
/// without following symlinks.
pub fn find_cached_user_avatar(state: &Path, user_id: &str) -> Option<(String, PathBuf)> {
    let uid = crate::brain::validate_user_id(user_id).ok()?;
    if reject_symlink_dir(state, "state dir").is_err() {
        return None;
    }
    let daemon_dir = crate::daemon::Paths::new(state).dir;
    if reject_symlink_dir(&daemon_dir, "daemon dir").is_err() {
        return None;
    }
    let avatars_dir = user_avatars_dir(state);
    if reject_symlink_dir(&avatars_dir, "avatars dir").is_err() {
        return None;
    }
    for ext in USER_AVATAR_EXTS {
        let name = format!("{uid}.{ext}");
        let p = avatars_dir.join(&name);
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
            return Some((name, p));
        }
    }
    None
}

/// Returns `true` when `user_id` has no cached avatar or its cached file is older than `max_age`.
pub fn user_avatar_needs_refresh(
    state: &Path,
    user_id: &str,
    max_age: std::time::Duration,
) -> bool {
    let Some((_, path)) = find_cached_user_avatar(state, user_id) else {
        return true;
    };
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    match modified.elapsed() {
        Ok(age) => age >= max_age,
        Err(_) => false,
    }
}

/// `<state>/daemon/slack-status.json`.
pub fn status_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state)
        .dir
        .join("slack-status.json")
}

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Read the saved non-secret Slack status snapshot, if present and valid,
/// verifying recorded `daemon_pid` liveness and `updated_at_ms` freshness.
pub fn read_status(state: &Path) -> Option<SlackStatus> {
    let text = std::fs::read_to_string(status_path(state)).ok()?;
    let status: SlackStatus = serde_json::from_str(&text).ok()?;
    Some(status.with_liveness_checked(now_epoch_ms()))
}

/// Atomically persist the sanitized Slack status snapshot with 0600 permissions.
pub fn write_status(state: &Path, status: &SlackStatus) -> io::Result<()> {
    let path = status_path(state);
    if let Some(dir) = path.parent() {
        crate::store_dir::ensure_private_dir(dir)?;
    }
    let mut clean = status.sanitized();
    if clean.updated_at_ms.is_none() {
        clean.updated_at_ms = Some(now_epoch_ms());
    }
    let mut text = serde_json::to_string_pretty(&clean).map_err(io::Error::other)?;
    text.push('\n');
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, &path)
}

/// Remove the Slack status snapshot if it exists.
pub fn clear_status(state: &Path) -> io::Result<()> {
    match std::fs::remove_file(status_path(state)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Validate a Slack Bot OAuth token (`xoxb-...`, >= 15 chars, no whitespace/control chars).
pub fn is_valid_bot_token(raw: &str) -> bool {
    let s = raw.trim();
    s.starts_with("xoxb-")
        && s.len() >= 15
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
}

/// Validate a Slack App-Level Socket Mode token (`xapp-...`, >= 15 chars, no whitespace/control chars).
pub fn is_valid_app_token(raw: &str) -> bool {
    let s = raw.trim();
    s.starts_with("xapp-")
        && s.len() >= 15
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
}

/// Redact any credential material before logging or surfacing an error.
pub fn redact_text(raw: &str) -> String {
    inspect::redact(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_roundtrip_and_redacts_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_status(dir.path()), None);

        let st = SlackStatus {
            schema: STATUS_SCHEMA,
            connected: true,
            workspace_name: Some("demo-workspace".into()),
            bot_user_id: Some("U0BOT12345".into()),
            bot_name: Some("moss".into()),
            owner_user_id: Some("U0123456789".into()),
            owner_username: Some("alice".into()),
            owner_display_name: Some("Alice".into()),
            keychain_locked: false,
            last_error: Some(concat!("failed with xox", "b-1234567890-abcdef123456").into()),
            ..SlackStatus::default()
        };
        write_status(dir.path(), &st).unwrap();
        let read_back = read_status(dir.path()).unwrap();
        assert!(read_back.connected);
        assert_eq!(read_back.owner_username.as_deref(), Some("alice"));
        let err = read_back.last_error.unwrap();
        assert!(!err.contains("xoxb-"), "token leaked into status: {err}");
        assert!(err.contains("[REDACTED]"), "{err}");

        clear_status(dir.path()).unwrap();
        assert_eq!(read_status(dir.path()), None);
    }

    #[test]
    fn status_sanitized_redacts_and_strips_controls_on_display_fields() {
        let dirty = SlackStatus {
            schema: STATUS_SCHEMA,
            connected: true,
            workspace_name: Some(
                concat!(
                    "acme\x1b[31m\nhttps://hooks.slack.com/",
                    "services/T00000000/B00000000/secret1234567890"
                )
                .into(),
            ),
            bot_name: Some(concat!("moss\r\n xox", "c-1234567890-abcdef12345\x00").into()),
            owner_display_name: Some(concat!("Alice\twh", "sec_1234567890abcdef123456").into()),
            ..SlackStatus::default()
        };
        let clean = dirty.sanitized();
        for (label, field) in [
            ("workspace_name", clean.workspace_name.as_deref().unwrap()),
            ("bot_name", clean.bot_name.as_deref().unwrap()),
            (
                "owner_display_name",
                clean.owner_display_name.as_deref().unwrap(),
            ),
        ] {
            assert!(
                !field.chars().any(|c| c.is_ascii_control()),
                "{label} still has ASCII control chars: {field:?}"
            );
            assert!(
                field.contains("[REDACTED]"),
                "{label} did not redact secret: {field:?}"
            );
            assert!(
                !field.contains("secret1234567890")
                    && !field.contains("xoxc-")
                    && !field.contains("whsec_"),
                "{label} leaked secret material: {field:?}"
            );
        }
    }

    #[test]
    fn token_shape_validation() {
        assert!(is_valid_bot_token(concat!(
            "xox",
            "b-1234567890-abcdef12345"
        )));
        assert!(!is_valid_bot_token(concat!(
            "xap",
            "p-1234567890-abcdef12345"
        )));
        assert!(!is_valid_bot_token(concat!("xox", "b-short")));
        assert!(!is_valid_bot_token(concat!(
            "xox",
            "b-1234567890 has space"
        )));

        assert!(is_valid_app_token(concat!(
            "xap",
            "p-1-A01234567-1234567890-abcdef"
        )));
        assert!(!is_valid_app_token(concat!(
            "xox",
            "b-1234567890-abcdef12345"
        )));
        assert!(!is_valid_app_token(concat!("xap", "p-short")));
    }

    #[test]
    fn save_bot_avatar_rejects_symlinked_state_and_daemon_dirs() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let decoy = dir.path().join("decoy");
        std::fs::create_dir_all(&decoy).unwrap();

        // 1. Symlinked `state` directory must fail closed.
        let sym_state = dir.path().join("sym-state");
        symlink(&decoy, &sym_state).unwrap();
        let err = save_bot_avatar(&sym_state, "png", b"\x89PNG").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(find_cached_bot_avatar(&sym_state).is_none());
        assert!(!decoy.join("daemon/bot-avatar.png").exists());

        // 2. Real `state` dir with symlinked `daemon` directory must fail closed.
        let real_state = dir.path().join("real-state");
        std::fs::create_dir_all(&real_state).unwrap();
        symlink(&decoy, real_state.join("daemon")).unwrap();
        let err = save_bot_avatar(&real_state, "png", b"\x89PNG").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(find_cached_bot_avatar(&real_state).is_none());
        assert!(!decoy.join("bot-avatar.png").exists());
    }

    #[test]
    fn save_and_find_user_avatar_validates_uid_and_rejects_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();

        // Invalid user IDs must fail closed.
        assert!(save_user_avatar(&state, "../escape", "png", b"\x89PNG").is_err());
        assert!(find_cached_user_avatar(&state, "../escape").is_none());

        // Valid save + lookup + extension replacement.
        let f1 = save_user_avatar(&state, "U0123456789", "png", b"\x89PNG\r\n\x1a\n").unwrap();
        assert_eq!(f1, "U0123456789.png");
        let (found, _) = find_cached_user_avatar(&state, "U0123456789").unwrap();
        assert_eq!(found, "U0123456789.png");
        assert!(!user_avatar_needs_refresh(
            &state,
            "U0123456789",
            std::time::Duration::from_secs(3600)
        ));

        let f2 = save_user_avatar(&state, "U0123456789", "jpg", b"\xff\xd8\xff").unwrap();
        assert_eq!(f2, "U0123456789.jpg");
        assert!(!state.join("daemon/avatars/U0123456789.png").exists());

        // Symlinked avatars directory must fail closed.
        let sym_state = dir.path().join("sym-state");
        let decoy = dir.path().join("decoy");
        std::fs::create_dir_all(sym_state.join("daemon")).unwrap();
        std::fs::create_dir_all(&decoy).unwrap();
        symlink(&decoy, sym_state.join("daemon/avatars")).unwrap();
        assert!(save_user_avatar(&sym_state, "U0123456789", "png", b"\x89PNG").is_err());
        assert!(find_cached_user_avatar(&sym_state, "U0123456789").is_none());
    }

    #[test]
    fn status_liveness_rejects_dead_pid_and_stale_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_epoch_ms();

        // Live PID + fresh timestamp stays connected.
        let live = SlackStatus {
            connected: true,
            daemon_pid: Some(std::process::id()),
            updated_at_ms: Some(now),
            ..SlackStatus::default()
        };
        write_status(dir.path(), &live).unwrap();
        let read_live = read_status(dir.path()).unwrap();
        assert!(read_live.connected);
        assert_eq!(read_live.daemon_pid, Some(std::process::id()));
        assert!(read_live.updated_at_ms.is_some());

        // Dead PID must flip connected -> false.
        let dead = SlackStatus {
            connected: true,
            daemon_pid: Some(u32::MAX / 2),
            updated_at_ms: Some(now),
            ..SlackStatus::default()
        };
        write_status(dir.path(), &dead).unwrap();
        let read_dead = read_status(dir.path()).unwrap();
        assert!(
            !read_dead.connected,
            "dead daemon PID must not report connected"
        );
        assert!(read_dead.last_error.is_some());

        // Stale timestamp (> STATUS_FRESHNESS_MS) must flip connected -> false.
        let stale = SlackStatus {
            connected: true,
            daemon_pid: Some(std::process::id()),
            updated_at_ms: Some(now - STATUS_FRESHNESS_MS - 10_000),
            ..SlackStatus::default()
        };
        write_status(dir.path(), &stale).unwrap();
        let read_stale = read_status(dir.path()).unwrap();
        assert!(
            !read_stale.connected,
            "stale updated_at_ms must not report connected"
        );
        assert!(read_stale.last_error.is_some());
    }
}
