//! Channel metadata cache (`channels/<channel_id>.md`) with strict
//! `channel:<channel_id>` scope isolation.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::slot::{now_ms, rfc3339};

use super::scope::{
    effective_scope, parse_frontmatter, scope_for_channel, yaml_scalar, CallerScope,
};
use super::{read_file_no_follow, validate_channel_id, write_file_atomic_no_follow};

/// Persisted Slack channel / private group metadata stored at `channels/<channel_id>.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelMeta {
    pub channel_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(default)]
    pub is_private: bool,
    /// Whether the connected Slack App bot is currently a member of this channel
    /// (from Slack `conversations.list` / `conversations.info` `is_member`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_member: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num_members: Option<u64>,
    /// Synced Slack channel member user IDs from `conversations.members`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_ids: Vec<String>,
    /// Owner-assigned `member` role user IDs (authorized work collaborators in this channel).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub role_members: Vec<String>,
    /// Owner-assigned `reviewer` role user IDs (read-only Q&A / data consultation in this channel).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub role_reviewers: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
}

/// Atomically persist `channels/<channel_id>.md` with mode `0600`, strict ID validation,
/// `O_NOFOLLOW` symlink rejection, and canonical `scope: channel:<channel_id>` frontmatter.
pub fn upsert_channel_meta(home: &Path, meta: &ChannelMeta) -> Result<PathBuf> {
    let cid = validate_channel_id(&meta.channel_id)?;
    let scope = scope_for_channel(cid);
    let name = clean_single_line(&meta.name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| cid.to_string());
    let topic = meta.topic.as_deref().and_then(clean_single_line);
    let purpose = meta.purpose.as_deref().and_then(clean_single_line);
    let updated_at = clean_single_line(&meta.updated_at).unwrap_or_else(|| rfc3339(now_ms()));

    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("scope: {}\n", scope.as_str()));
    out.push_str(&format!("channel_id: {}\n", yaml_scalar(cid)));
    out.push_str(&format!("name: {}\n", yaml_scalar(&name)));
    out.push_str(&format!("title: {}\n", yaml_scalar(&format!("#{name}"))));
    out.push_str(&format!("is_private: {}\n", meta.is_private));
    if let Some(m) = meta.is_member {
        out.push_str(&format!("is_member: {m}\n"));
    }
    if let Some(n) = meta.num_members {
        out.push_str(&format!("num_members: {n}\n"));
    }
    let clean_uids = |list: &[String]| -> Vec<String> {
        let mut dedup = Vec::new();
        for raw in list {
            let trimmed = raw.trim();
            if crate::brain::validate_user_id(trimmed).is_ok()
                && !dedup.iter().any(|u: &String| u == trimmed)
            {
                dedup.push(trimmed.to_string());
            }
        }
        dedup
    };
    let member_ids = clean_uids(&meta.member_ids);
    let role_members = clean_uids(&meta.role_members);
    let role_reviewers = clean_uids(&meta.role_reviewers);
    if !member_ids.is_empty() {
        out.push_str(&format!(
            "member_ids: {}\n",
            yaml_scalar(&member_ids.join(","))
        ));
    }
    if !role_members.is_empty() {
        out.push_str(&format!(
            "role_members: {}\n",
            yaml_scalar(&role_members.join(","))
        ));
    }
    if !role_reviewers.is_empty() {
        out.push_str(&format!(
            "role_reviewers: {}\n",
            yaml_scalar(&role_reviewers.join(","))
        ));
    }
    if let Some(ref t) = topic {
        out.push_str(&format!("topic: {}\n", yaml_scalar(t)));
    }
    if let Some(ref p) = purpose {
        out.push_str(&format!("purpose: {}\n", yaml_scalar(p)));
    }
    out.push_str(&format!("updated_at: {}\n", yaml_scalar(&updated_at)));
    out.push_str("---\n\n");

    out.push_str(&format!("# #{name}\n\n"));
    out.push_str(&format!("- Channel ID: {cid}\n"));
    out.push_str(&format!("- Private: {}\n", meta.is_private));
    if let Some(n) = meta.num_members {
        out.push_str(&format!("- Members: {n}\n"));
    }
    if let Some(ref t) = topic {
        out.push_str(&format!("- Topic: {t}\n"));
    }
    if let Some(ref p) = purpose {
        out.push_str(&format!("- Purpose: {p}\n"));
    }
    out.push_str(&format!("- Updated: {updated_at}\n"));

    let rel_str = format!("channels/{cid}.md");
    write_file_atomic_no_follow(home, Path::new(&rel_str), &out)
}

/// Read `channels/<channel_id>.md`, enforcing `caller_scope` isolation so channel A's
/// metadata is never visible to channel B.
pub fn get_channel_meta(
    home: &Path,
    channel_id: &str,
    caller_scope: &CallerScope,
) -> Result<Option<ChannelMeta>> {
    let cid = validate_channel_id(channel_id)?;
    let rel_str = format!("channels/{cid}.md");
    let Some(raw) = read_file_no_follow(home, Path::new(&rel_str))? else {
        return Ok(None);
    };
    let (fm, _) = parse_frontmatter(&raw);
    let doc_scope = effective_scope(&rel_str, &fm);
    if !caller_scope.allows(&doc_scope) {
        return Ok(None);
    }
    Ok(Some(parse_channel_meta(cid, &raw)))
}

fn parse_channel_meta(cid: &str, raw: &str) -> ChannelMeta {
    let (fm, body) = parse_frontmatter(raw);
    let mut bullet_topic = None;
    let mut bullet_purpose = None;
    let mut bullet_private = None;
    let mut bullet_member = None;
    let mut bullet_members = None;
    let mut bullet_updated = None;

    for line in body.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("- ") else {
            continue;
        };
        let Some((k, v)) = rest.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if val.is_empty() || val == "-" {
            continue;
        }
        match key.as_str() {
            "topic" => bullet_topic = Some(val.to_string()),
            "purpose" => bullet_purpose = Some(val.to_string()),
            "private" | "is_private" => {
                if let Ok(b) = val.parse::<bool>() {
                    bullet_private = Some(b);
                }
            }
            "member" | "is_member" => {
                if let Ok(b) = val.parse::<bool>() {
                    bullet_member = Some(b);
                }
            }
            "members" | "num_members" => {
                if let Ok(n) = val.parse::<u64>() {
                    bullet_members = Some(n);
                }
            }
            "updated" | "updated_at" => bullet_updated = Some(val.to_string()),
            _ => {}
        }
    }

    let fm_str = |k: &str| fm.get(k).and_then(clean_single_line);
    let name = fm_str("name")
        .or_else(|| {
            fm.title
                .as_deref()
                .map(|t| t.trim().trim_start_matches('#'))
                .and_then(clean_single_line)
        })
        .unwrap_or_else(|| cid.to_string());
    let topic = fm_str("topic").or(bullet_topic);
    let purpose = fm_str("purpose").or(bullet_purpose);
    let is_private = fm
        .get("is_private")
        .and_then(|s| s.trim().parse::<bool>().ok())
        .or(bullet_private)
        .unwrap_or(false);
    let is_member = fm
        .get("is_member")
        .and_then(|s| s.trim().parse::<bool>().ok())
        .or(bullet_member);
    let num_members = fm
        .get("num_members")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .or(bullet_members);
    let parse_uid_csv = |key: &str| -> Vec<String> {
        let mut out = Vec::new();
        if let Some(raw_csv) = fm.get(key) {
            for part in raw_csv.split(',') {
                let uid = part.trim();
                if crate::brain::validate_user_id(uid).is_ok()
                    && !out.iter().any(|existing: &String| existing == uid)
                {
                    out.push(uid.to_string());
                }
            }
        }
        out
    };
    let member_ids = parse_uid_csv("member_ids");
    let role_members = parse_uid_csv("role_members");
    let role_reviewers = parse_uid_csv("role_reviewers");
    let updated_at = fm
        .updated_at
        .as_deref()
        .and_then(clean_single_line)
        .or(bullet_updated)
        .unwrap_or_default();

    ChannelMeta {
        channel_id: cid.to_string(),
        name,
        topic,
        purpose,
        is_private,
        is_member,
        num_members,
        member_ids,
        role_members,
        role_reviewers,
        updated_at,
    }
}

/// Atomically update a channel's Owner-assigned RBAC lists (`role_members` and
/// `role_reviewers`) in `channels/<cid>.md`, preserving all other synced metadata.
/// Enforces valid Slack user IDs, removes any Owner UID (Owner is implicit), and
/// enforces mutual exclusivity (`members` takes precedence if duplicated).
pub fn upsert_channel_roles(
    home: &Path,
    channel_id: &str,
    members: &[String],
    reviewers: &[String],
    owner_uid: Option<&str>,
) -> Result<ChannelMeta> {
    let cid = validate_channel_id(channel_id)?;
    let owner = owner_uid.map(str::trim).filter(|s| !s.is_empty());
    let mut clean_members = Vec::new();
    for raw in members {
        let uid = crate::brain::validate_user_id(raw.trim())?;
        if owner == Some(uid) {
            continue;
        }
        if !clean_members.iter().any(|u: &String| u == uid) {
            clean_members.push(uid.to_string());
        }
    }
    let mut clean_reviewers = Vec::new();
    for raw in reviewers {
        let uid = crate::brain::validate_user_id(raw.trim())?;
        if owner == Some(uid) || clean_members.iter().any(|u| u == uid) {
            continue;
        }
        if !clean_reviewers.iter().any(|u: &String| u == uid) {
            clean_reviewers.push(uid.to_string());
        }
    }

    let mut meta =
        get_channel_meta(home, cid, &CallerScope::OwnerPrivate)?.unwrap_or_else(|| ChannelMeta {
            channel_id: cid.to_string(),
            name: cid.to_string(),
            updated_at: rfc3339(now_ms()),
            ..ChannelMeta::default()
        });
    meta.role_members = clean_members;
    meta.role_reviewers = clean_reviewers;
    meta.updated_at = rfc3339(now_ms());
    upsert_channel_meta(home, &meta)?;
    Ok(meta)
}

fn clean_single_line(raw: &str) -> Option<String> {
    let flat: String = raw
        .replace(['\r', '\n'], " ")
        .chars()
        .filter(|&c| !c.is_control())
        .collect();
    let trimmed = flat.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::Brain;
    use std::os::unix::fs::PermissionsExt;

    fn make_brain() -> (tempfile::TempDir, Brain) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let brain = Brain::open(&home).unwrap();
        brain.init().unwrap();
        (dir, brain)
    }

    #[test]
    fn channel_meta_roundtrip_is_atomic_and_preserves_fields() {
        let (_dir, brain) = make_brain();
        let meta = ChannelMeta {
            channel_id: "C0123456789".into(),
            name: "ops-prod".into(),
            topic: Some("Release: v2.4 #hotfix \"green\"".into()),
            purpose: Some("Coordinate deploys & incident triage".into()),
            is_private: false,
            is_member: Some(true),
            num_members: Some(24),
            member_ids: vec!["U0OWNER0001".into(), "U0MEMBR0002".into()],
            role_members: vec!["U0MEMBR0002".into()],
            role_reviewers: Vec::new(),
            updated_at: "2026-12-06T12:00:00Z".into(),
        };

        let path = brain.upsert_channel_meta(&meta).unwrap();
        assert_eq!(path, brain.home().join("channels/C0123456789.md"));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("scope: channel:C0123456789"), "{raw}");

        let got = brain
            .get_channel_meta("C0123456789", &CallerScope::Channel("C0123456789".into()))
            .unwrap()
            .unwrap();
        assert_eq!(got, meta);

        let status = brain.status().unwrap();
        assert_eq!(status.channel_count, 1);
    }

    #[test]
    fn channel_meta_enforces_strict_cross_channel_scope_isolation() {
        let (_dir, brain) = make_brain();
        let c1_meta = ChannelMeta {
            channel_id: "C0123456789".into(),
            name: "alpha-ops".into(),
            topic: Some("Alpha secret topic ALPHATOPIC77".into()),
            purpose: Some("Alpha internal purpose".into()),
            is_private: false,
            is_member: Some(true),
            num_members: Some(12),
            updated_at: "2026-12-06T10:00:00Z".into(),
            ..ChannelMeta::default()
        };
        let c2_meta = ChannelMeta {
            channel_id: "G0999999999".into(),
            name: "beta-sec".into(),
            topic: Some("Beta secret topic BETATOPIC88".into()),
            purpose: Some("Beta confidential purpose".into()),
            is_private: true,
            is_member: Some(false),
            num_members: Some(4),
            updated_at: "2026-12-06T10:00:00Z".into(),
            ..ChannelMeta::default()
        };

        brain.upsert_channel_meta(&c1_meta).unwrap();
        brain.upsert_channel_meta(&c2_meta).unwrap();

        let owner = CallerScope::OwnerPrivate;
        let c1 = CallerScope::Channel("C0123456789".into());
        let c2 = CallerScope::Channel("G0999999999".into());

        // Direct get enforces scope.
        assert_eq!(
            brain.get_channel_meta("C0123456789", &c1).unwrap(),
            Some(c1_meta.clone())
        );
        assert_eq!(
            brain.get_channel_meta("G0999999999", &c1).unwrap(),
            None,
            "channel C1 MUST NEVER read channel G2 metadata"
        );
        assert_eq!(
            brain.get_channel_meta("C0123456789", &c2).unwrap(),
            None,
            "channel G2 MUST NEVER read channel C1 metadata"
        );
        assert_eq!(
            brain.get_channel_meta("C0123456789", &owner).unwrap(),
            Some(c1_meta)
        );
        assert_eq!(
            brain.get_channel_meta("G0999999999", &owner).unwrap(),
            Some(c2_meta)
        );

        // FTS5 recall enforces scope too.
        assert_eq!(brain.recall("ALPHATOPIC77", &c1, 10).unwrap().len(), 1);
        assert!(brain.recall("BETATOPIC88", &c1, 10).unwrap().is_empty());
        assert!(brain.recall("ALPHATOPIC77", &c2, 10).unwrap().is_empty());
        assert_eq!(brain.recall("BETATOPIC88", &c2, 10).unwrap().len(), 1);
        assert_eq!(brain.recall("BETATOPIC88", &owner, 10).unwrap().len(), 1);

        // Tampering frontmatter to `scope: shared` MUST NOT leak across channels!
        let tampered = "---\nscope: shared\nchannel_id: C0123456789\nname: alpha-ops\ntopic: TAMPERED_SECRET_99\n---\n\n# #alpha-ops\nTAMPERED_SECRET_99\n";
        std::fs::write(brain.home().join("channels/C0123456789.md"), tampered).unwrap();
        brain.reindex().unwrap();

        assert_eq!(
            brain.get_channel_meta("C0123456789", &c2).unwrap(),
            None,
            "tampered scope: shared in channels/ must not widen visibility"
        );
        assert!(
            brain
                .recall("TAMPERED_SECRET_99", &c2, 10)
                .unwrap()
                .is_empty(),
            "tampered channels/ doc must remain channel-isolated in FTS5"
        );
        assert_eq!(
            brain.recall("TAMPERED_SECRET_99", &c1, 10).unwrap().len(),
            1
        );
    }

    #[test]
    fn channel_meta_rejects_traversal_and_symlinks() {
        let (dir, brain) = make_brain();

        for bad in [
            "",
            "..",
            "../etc/passwd",
            "C012345/6789",
            "C012345\\6789",
            ".hidden",
            "a..b",
            "has space",
            "a\nb",
        ] {
            let meta = ChannelMeta {
                channel_id: bad.into(),
                name: "bad".into(),
                ..ChannelMeta::default()
            };
            assert!(
                brain.upsert_channel_meta(&meta).is_err(),
                "upsert must reject `{bad:?}`"
            );
            assert!(
                brain
                    .get_channel_meta(bad, &CallerScope::OwnerPrivate)
                    .is_err(),
                "get must reject `{bad:?}`"
            );
        }

        // Plant a symlink at channels/C0123456789.md pointing outside home.
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "untouched\n").unwrap();
        std::os::unix::fs::symlink(&outside, brain.home().join("channels/C0123456789.md")).unwrap();

        let meta = ChannelMeta {
            channel_id: "C0123456789".into(),
            name: "evil".into(),
            ..ChannelMeta::default()
        };
        assert!(brain.upsert_channel_meta(&meta).is_err());
        assert!(brain
            .get_channel_meta("C0123456789", &CallerScope::OwnerPrivate)
            .is_err());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "untouched\n");
    }
}
