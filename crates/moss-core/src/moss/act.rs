//! The files of Moss's action channel (T2.4): a request Moss leaves in
//! `<home>/actions/<id>.json`, and the daemon's answer next to it in
//! `<id>.result.json`. The binary checks and carries them out.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

pub fn dir(home: &Path) -> PathBuf {
    home.join("actions")
}

pub fn result_path(home: &Path, id: &str) -> PathBuf {
    dir(home).join(format!("{id}.result.json"))
}

/// `<state>/audit.jsonl`: one line per action, whatever became of it.
pub fn audit_path(state: &Path) -> PathBuf {
    state.join("audit.jsonl")
}

/// `<state>/audit.jsonl.1`: previous rotated audit log segment.
pub fn rotated_audit_path(state: &Path) -> PathBuf {
    let primary = audit_path(state);
    let mut old = primary.as_os_str().to_owned();
    old.push(".1");
    PathBuf::from(old)
}

/// The audit log is kept to this size; the one before is kept as `.1`.
const AUDIT_MAX_BYTES: u64 = 1 << 20;
/// Maximum bytes read from a single audit log file during structured parsing (4 MiB).
const MAX_AUDIT_READ_BYTES: u64 = 4 << 20;

/// Add one line to the audit log, starting a new one (and keeping the last
/// as `audit.jsonl.1`) past [`AUDIT_MAX_BYTES`].
pub fn append_audit(path: &Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if std::fs::symlink_metadata(path).is_ok_and(|m| {
        !m.file_type().is_symlink() && m.file_type().is_file() && m.len() > AUDIT_MAX_BYTES
    }) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        std::fs::rename(path, old)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?
        .write_all(format!("{}\n", line.trim_end()).as_bytes())
}

fn default_audit_schema() -> u32 {
    1
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// One structured audit record parsed from `<state>/audit.jsonl` (or `.1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    #[serde(default = "default_audit_schema")]
    pub schema: u32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub at: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub outcome: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub message: String,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Read up to `limit` newest-first audit entries from `<state>/audit.jsonl`
/// (falling back into `<state>/audit.jsonl.1` when fewer than `limit` entries
/// are present in the active file). Skips malformed lines and refuses symlinks.
pub fn read_audit_entries(state: &Path, limit: usize) -> Vec<AuditEntry> {
    if limit == 0 {
        return Vec::new();
    }
    if std::fs::symlink_metadata(state)
        .map(|m| m.file_type().is_symlink() || !m.file_type().is_dir())
        .unwrap_or(true)
    {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(limit.min(256));
    for path in [audit_path(state), rotated_audit_path(state)] {
        if out.len() >= limit {
            break;
        }
        let Some(text) = read_audit_file_no_follow(&path) else {
            continue;
        };
        for line in text.lines().rev() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<AuditEntry>(trimmed) {
                out.push(entry);
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    out
}

fn read_audit_file_no_follow(path: &Path) -> Option<String> {
    use std::os::unix::fs::OpenOptionsExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_AUDIT_READ_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    match String::from_utf8(bytes) {
        Ok(s) => Some(s),
        Err(e) => Some(String::from_utf8_lossy(e.as_bytes()).into_owned()),
    }
}

/// What Moss asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub schema: u32,
    pub id: String,
    pub at: String,
    pub action: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<String>,
}

/// What became of it: `done`, `refused`, `skipped` or `failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub schema: u32,
    pub id: String,
    pub outcome: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use serde_json::json;

    use super::*;

    #[test]
    fn read_audit_entries_empty_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_audit_entries(dir.path(), 50).is_empty());
        assert!(read_audit_entries(dir.path(), 0).is_empty());
    }

    #[test]
    fn read_audit_entries_newest_first_with_rotated_fallback_and_corrupt_tolerance() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        // Older rotated file (.1) has 2 valid entries and 1 corrupt line.
        let rotated_lines = [
            json!({
                "schema": 1,
                "at": "2026-12-07T08:00:00Z",
                "by": "moss",
                "mode": "steward",
                "id": "aud-1",
                "action": "restore",
                "args": ["slot-a"],
                "because": "msg-1",
                "outcome": "done",
                "message": "restored slot-a",
                "channel": "D0OWNER001"
            })
            .to_string(),
            "{not valid json".to_string(),
            json!({
                "schema": 1,
                "at": "2026-12-07T08:05:00Z",
                "by": "you",
                "action": "adopt",
                "args": ["s1"],
                "outcome": "moved",
                "message": "adopted"
            })
            .to_string(),
        ];
        std::fs::write(rotated_audit_path(state), rotated_lines.join("\n") + "\n").unwrap();

        // Active audit.jsonl has 2 valid entries (including null args + extra metadata) + garbage.
        let active_lines = [
            json!({
                "schema": 1,
                "at": "2026-12-07T09:00:00Z",
                "by": "moss",
                "mode": "host",
                "id": "aud-3",
                "action": null,
                "args": null,
                "because": null,
                "outcome": "refused",
                "message": "bad request"
            })
            .to_string(),
            "truncated-line".to_string(),
            "   ".to_string(),
            json!({
                "schema": 1,
                "at": "2026-12-07T09:10:00Z",
                "by": "owner-web",
                "action": "reveal_private_notes",
                "outcome": "allowed",
                "message": "revealed notes",
                "uid": "U001"
            })
            .to_string(),
        ];
        std::fs::write(audit_path(state), active_lines.join("\n") + "\n").unwrap();

        let all = read_audit_entries(state, 10);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].at, "2026-12-07T09:10:00Z");
        assert_eq!(all[0].action.as_deref(), Some("reveal_private_notes"));
        assert_eq!(all[0].extra.get("uid"), Some(&json!("U001")));
        assert_eq!(all[1].id.as_deref(), Some("aud-3"));
        assert!(all[1].args.is_empty());
        assert_eq!(all[1].outcome, "refused");
        assert_eq!(all[2].action.as_deref(), Some("adopt"));
        assert_eq!(all[2].by, "you");
        assert_eq!(all[3].id.as_deref(), Some("aud-1"));
        assert_eq!(all[3].because.as_deref(), Some("msg-1"));
        assert_eq!(all[3].extra.get("channel"), Some(&json!("D0OWNER001")));

        // Limit strictly truncates newest-first.
        let top2 = read_audit_entries(state, 2);
        assert_eq!(top2.len(), 2);
        assert_eq!(top2[0].at, "2026-12-07T09:10:00Z");
        assert_eq!(top2[1].at, "2026-12-07T09:00:00Z");

        // Limit = 3 pulls 2 from active + 1 newest from rotated `.1`.
        let top3 = read_audit_entries(state, 3);
        assert_eq!(top3.len(), 3);
        assert_eq!(top3[2].at, "2026-12-07T08:05:00Z");
    }

    #[test]
    fn read_audit_entries_refuses_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let outside = dir.path().join("secret.jsonl");
        std::fs::write(
            &outside,
            format!(
                "{}\n",
                json!({"schema": 1, "at": "2026-12-07T10:00:00Z", "by": "moss", "outcome": "done", "message": "secret"})
            ),
        )
        .unwrap();
        symlink(&outside, audit_path(&state)).unwrap();
        assert!(
            read_audit_entries(&state, 10).is_empty(),
            "symlinked audit.jsonl must never be followed"
        );
    }

    #[test]
    fn append_audit_roundtrips_via_read_audit_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = audit_path(dir.path());
        append_audit(
            &path,
            &json!({
                "schema": 1,
                "at": "2026-12-07T11:00:00Z",
                "by": "moss",
                "mode": "steward",
                "id": "act-1",
                "action": "name",
                "args": ["abc", "web"],
                "outcome": "done",
                "message": "renamed"
            })
            .to_string(),
        )
        .unwrap();
        let entries = read_audit_entries(dir.path(), 5);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id.as_deref(), Some("act-1"));
        assert_eq!(entries[0].args, vec!["abc", "web"]);
        assert_eq!(entries[0].outcome, "done");
    }

    #[test]
    fn append_audit_does_not_rotate_or_follow_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("big-victim.jsonl");
        std::fs::write(&target, vec![b'x'; (AUDIT_MAX_BYTES as usize) + 64]).unwrap();
        let audit = audit_path(dir.path());
        symlink(&target, &audit).unwrap();

        assert!(
            append_audit(&audit, "{\"schema\":1}").is_err(),
            "append_audit must refuse symlinked audit.jsonl"
        );
        assert!(
            !rotated_audit_path(dir.path()).exists(),
            "symlinked audit.jsonl must never be rotated"
        );
        assert!(target.is_file(), "symlink target must remain intact");
    }
}
