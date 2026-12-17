//! Contacts pillar (`contacts/INDEX.md` and `contacts/<user_id>.md`).
//!
//! Contact cards split public profile + `## Notes` (visible in `shared` scope)
//! from `## Private Notes` (strictly `owner-private`, stripped for non-owner
//! callers and indexed separately under `owner-private`).

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::scope::{effective_scope, parse_frontmatter, yaml_scalar, CallerScope, DocScope};
use super::{read_file_no_follow, validate_user_id, write_file_atomic_no_follow};

/// Default skeleton for `contacts/INDEX.md` created on `init()` when absent.
pub const DEFAULT_INDEX_MD: &str = "# Contacts\n\n\
    No contacts yet. Add or update one with `cc-moss moss brain contact upsert --user-id <U...>`.\n";

/// Local clock & working-hours snapshot derived from a contact's timezone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactLocalTime {
    /// Local 24-hour clock formatted as `HH:MM`.
    pub hhmm: String,
    /// Human-readable UTC offset (e.g. `UTC+8`, `UTC+9`, `UTC-7`, `UTC+5:30`).
    pub offset_label: String,
    /// Working-hours period: `"working"` (09:00–19:00), `"evening"` (19:00–22:30),
    /// or `"off_hours"` (22:30–09:00).
    pub period: String,
    /// Local hour (`0..=23`).
    pub hour: u8,
}

/// A person or digital teammate Moss knows (typically keyed by Slack user ID `U...`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactCard {
    pub user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Preferred communication language tag (core tag, e.g. `zh`, `en`, `ja`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// IANA timezone or UTC offset label (core tag, e.g. `Asia/Shanghai`, `Asia/Tokyo`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// UTC offset in seconds (seeded from Slack `tz_offset` or inferred from `timezone`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tz_offset_secs: Option<i32>,
    /// Live Slack presence (`active`, `away`, `offline`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<String>,
    /// RFC 3339 timestamp of the last presence refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_updated_at: Option<String>,
    /// Slack profile status emoji (e.g. `:palm_tree:`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_emoji: Option<String>,
    /// Slack profile status text (e.g. `In a meeting`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_text: Option<String>,
    /// Optional evolving MBTI profile (e.g. `INFJ-A`, `INTJ`, `ENFP-T`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mbti: Option<String>,
    /// Confidence of MBTI assessment (`low`, `medium`, `high`, `confirmed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mbti_confidence: Option<String>,
    /// Brief communication cues observed across past conversations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mbti_notes: Option<String>,
    /// Custom free-form tags (e.g. `backend`, `design`, `agent:chief`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferences: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Owner-only private notes; ALWAYS `None` when returned to non-owner callers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_notes: Option<String>,
    /// Whether the Owner starred/followed this colleague to appear in the Team Topology graph.
    #[serde(default)]
    pub followed: bool,
}

impl ContactCard {
    /// Return a copy with `private_notes` redacted when `caller_scope` is not Owner.
    pub fn scoped(mut self, caller_scope: &CallerScope) -> Self {
        if !caller_scope.is_owner() {
            self.private_notes = None;
        }
        self
    }

    /// Render the contact card as Markdown for `caller_scope` (omitting `## Private Notes`
    /// when `caller_scope` is not Owner).
    pub fn render_for_scope(&self, caller_scope: &CallerScope) -> String {
        let copy = self.clone().scoped(caller_scope);
        render_contact_md(&copy)
    }
}

/// Partial update applied via [`upsert_contact`].
/// Any `None` (or whitespace-only) field preserves the existing stored value.
#[derive(Debug, Clone, Default)]
pub struct ContactUpdate {
    pub user_id: String,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub language: Option<String>,
    pub timezone: Option<String>,
    pub tz_offset_secs: Option<i32>,
    pub presence: Option<String>,
    pub presence_updated_at: Option<String>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
    pub mbti: Option<String>,
    pub mbti_confidence: Option<String>,
    pub mbti_notes: Option<String>,
    pub tags: Option<Vec<String>>,
    pub preferences: Option<String>,
    pub last_seen_at: Option<String>,
    pub notes: Option<String>,
    pub private_notes: Option<String>,
    pub followed: Option<bool>,
    /// Explicit clear flags for editable profile fields (e.g. from Console UI).
    pub clear_mbti: bool,
    pub clear_status: bool,
}

/// Split representation used by `brain.db` FTS5 indexing so private notes
/// never enter the `shared` index entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactIndexParts {
    pub title: String,
    pub public_scope: DocScope,
    pub public_body: String,
    pub private_body: Option<String>,
}

/// Idempotently create or update `contacts/<user_id>.md` and refresh `contacts/INDEX.md`.
///
/// Existing human-curated fields (`role`, `timezone`, `preferences`, `notes`,
/// `private_notes`) are preserved unless explicitly provided in `update`.
pub fn upsert_contact(home: &Path, update: &ContactUpdate) -> Result<ContactCard> {
    let uid = validate_user_id(&update.user_id)?;
    if uid.eq_ignore_ascii_case("index") {
        bail!("contact user_id `INDEX` is reserved for the index file");
    }

    let rel_str = format!("contacts/{uid}.md");
    let (existing, scope) = match read_file_no_follow(home, Path::new(&rel_str))? {
        Some(raw) => {
            let (fm, _) = parse_frontmatter(&raw);
            let existing_scope = effective_scope(&rel_str, &fm);
            (parse_contact(uid, &raw), existing_scope)
        }
        None => (
            ContactCard {
                user_id: uid.to_string(),
                ..ContactCard::default()
            },
            DocScope::Shared,
        ),
    };

    let timezone = clean_opt(&update.timezone).or(existing.timezone);
    let tz_offset_secs = update
        .tz_offset_secs
        .or_else(|| update.timezone.as_deref().and_then(infer_tz_offset_secs))
        .or(existing.tz_offset_secs)
        .or_else(|| timezone.as_deref().and_then(infer_tz_offset_secs));
    let mbti = if update.clear_mbti {
        None
    } else {
        update
            .mbti
            .as_deref()
            .and_then(normalize_mbti)
            .or(existing.mbti)
    };
    let mbti_confidence = if update.clear_mbti {
        None
    } else {
        update
            .mbti_confidence
            .as_deref()
            .and_then(normalize_mbti_confidence)
            .or(existing.mbti_confidence)
    };
    let mbti_notes = if update.clear_mbti {
        None
    } else {
        clean_opt(&update.mbti_notes).or(existing.mbti_notes)
    };
    let status_emoji = if update.clear_status {
        None
    } else {
        clean_opt(&update.status_emoji).or(existing.status_emoji)
    };
    let status_text = if update.clear_status {
        None
    } else {
        clean_opt(&update.status_text).or(existing.status_text)
    };
    let tags = match &update.tags {
        Some(list) => normalize_tags(list),
        None => existing.tags,
    };

    let merged = ContactCard {
        user_id: uid.to_string(),
        username: clean_username(&update.username).or(existing.username),
        display_name: clean_opt(&update.display_name).or(existing.display_name),
        role: clean_opt(&update.role).or(existing.role),
        language: update
            .language
            .as_deref()
            .and_then(normalize_language)
            .or(existing.language),
        timezone,
        tz_offset_secs,
        presence: update
            .presence
            .as_deref()
            .and_then(normalize_presence)
            .or(existing.presence),
        presence_updated_at: clean_opt(&update.presence_updated_at)
            .or(existing.presence_updated_at),
        status_emoji,
        status_text,
        mbti,
        mbti_confidence,
        mbti_notes,
        tags,
        preferences: clean_opt(&update.preferences).or(existing.preferences),
        last_seen_at: clean_opt(&update.last_seen_at).or(existing.last_seen_at),
        notes: clean_multiline_opt(&update.notes).or(existing.notes),
        private_notes: clean_multiline_opt(&update.private_notes).or(existing.private_notes),
        followed: update.followed.unwrap_or(existing.followed),
    };

    let md = render_contact_md_with_scope(&merged, &scope);
    write_file_atomic_no_follow(home, Path::new(&rel_str), &md)?;
    rebuild_index(home)?;
    Ok(merged)
}

/// Read one contact card, stripping `private_notes` when `caller_scope != OwnerPrivate`.
pub fn get_contact(
    home: &Path,
    user_id: &str,
    caller_scope: &CallerScope,
) -> Result<Option<ContactCard>> {
    let uid = validate_user_id(user_id)?;
    if uid.eq_ignore_ascii_case("index") {
        return Ok(None);
    }
    let rel_str = format!("contacts/{uid}.md");
    let Some(raw) = read_file_no_follow(home, Path::new(&rel_str))? else {
        return Ok(None);
    };
    let (fm, _) = parse_frontmatter(&raw);
    let doc_scope = effective_scope(&rel_str, &fm);
    if !caller_scope.allows(&doc_scope) {
        return Ok(None);
    }
    let card = parse_contact(uid, &raw).scoped(caller_scope);
    Ok(Some(card))
}

/// List all contact cards visible to `caller_scope`, redacting `private_notes` for non-owners.
pub fn list_contacts(home: &Path, caller_scope: &CallerScope) -> Result<Vec<ContactCard>> {
    let all = load_all_contacts(home)?;
    Ok(all
        .into_iter()
        .filter(|(scope, _)| caller_scope.allows(scope))
        .map(|(_, card)| card.scoped(caller_scope))
        .collect())
}

/// Regenerate `contacts/INDEX.md` using ONLY public fields of `shared` contacts
/// (never `private_notes`, and never listing `owner-private` / channel-scoped contacts).
pub fn rebuild_index(home: &Path) -> Result<PathBuf> {
    let contacts: Vec<_> = load_all_contacts(home)?
        .into_iter()
        .filter(|(scope, _)| *scope == DocScope::Shared)
        .collect();
    let mut out = String::from("# Contacts\n\n");
    if contacts.is_empty() {
        out.push_str("No contacts yet.\n");
    } else {
        out.push_str("| User ID | Handle | Name | Role | Lang | Timezone | Presence | MBTI | Tags | Last Seen |\n");
        out.push_str("|---|---|---|---|---|---|---|---|---|---|\n");
        for (_, c) in &contacts {
            let handle = c
                .username
                .as_deref()
                .map(|u| format!("@{u}"))
                .unwrap_or_else(|| "-".into());
            let name = c.display_name.as_deref().unwrap_or("-");
            let role = c.role.as_deref().unwrap_or("-");
            let lang = c.language.as_deref().unwrap_or("-");
            let tz = c.timezone.as_deref().unwrap_or("-");
            let presence = c.presence.as_deref().unwrap_or("-");
            let mbti = c.mbti.as_deref().unwrap_or("-");
            let tags = if c.tags.is_empty() {
                "-".to_string()
            } else {
                c.tags.join(", ")
            };
            let last_seen = c.last_seen_at.as_deref().unwrap_or("-");
            out.push_str(&format!(
                "| [`{}`]({}.md) | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                escape_cell(&c.user_id),
                escape_cell(&c.user_id),
                escape_cell(&handle),
                escape_cell(name),
                escape_cell(role),
                escape_cell(lang),
                escape_cell(tz),
                escape_cell(presence),
                escape_cell(mbti),
                escape_cell(&tags),
                escape_cell(last_seen),
            ));
        }
    }
    write_file_atomic_no_follow(home, Path::new("contacts/INDEX.md"), &out)
}

/// Split a contact card Markdown document into public vs private sections for FTS5 indexing.
pub fn split_contact_for_index(rel_path: &str, raw: &str) -> ContactIndexParts {
    let (fm, body) = parse_frontmatter(raw);
    let public_scope = effective_scope(rel_path, &fm);

    let fallback_id = Path::new(rel_path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| rel_path.to_string());

    let display = fm
        .get("display_name")
        .or_else(|| fm.get("username"))
        .map(str::to_string);
    let title = fm
        .title
        .clone()
        .or(display)
        .or_else(|| {
            body.lines()
                .find_map(|l| l.trim().strip_prefix("# ").map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or(fallback_id);

    let mut public_lines = Vec::new();
    let mut private_lines = Vec::new();
    let mut in_private = false;

    for line in body.lines() {
        if in_private {
            // `## Private Notes` is terminal: all remaining lines until EOF stay
            // strictly private and can NEVER flip back into `public_body`.
            private_lines.push(line);
            continue;
        }
        let trimmed = line.trim();
        if trimmed.starts_with("## ") || trimmed.starts_with("# ") {
            let heading = trimmed.trim_start_matches('#').trim();
            if is_private_notes_heading(heading) {
                in_private = true;
                continue;
            }
            public_lines.push(line);
        } else {
            public_lines.push(line);
        }
    }

    let public_body = public_lines.join("\n").trim().to_string();
    let private_text = private_lines.join("\n").trim().to_string();
    let private_body = (!private_text.is_empty()).then_some(private_text);

    ContactIndexParts {
        title,
        public_scope,
        public_body,
        private_body,
    }
}

fn load_all_contacts(home: &Path) -> Result<Vec<(DocScope, ContactCard)>> {
    let dir = home.join("contacts");
    match std::fs::symlink_metadata(&dir) {
        Ok(m) if m.file_type().is_dir() => {}
        Ok(_) => bail!("{} is not a real directory", dir.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    }

    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("INDEX.md") || !name.ends_with(".md") {
            continue;
        }
        let uid = name.trim_end_matches(".md");
        if validate_user_id(uid).is_err() {
            continue;
        }
        let rel_str = format!("contacts/{name}");
        if let Some(raw) = read_file_no_follow(home, Path::new(&rel_str))? {
            let (fm, _) = parse_frontmatter(&raw);
            let scope = effective_scope(&rel_str, &fm);
            let card = parse_contact(uid, &raw);
            out.push((scope, card));
        }
    }
    out.sort_by(|a, b| a.1.user_id.cmp(&b.1.user_id));
    Ok(out)
}

fn render_contact_md(c: &ContactCard) -> String {
    render_contact_md_with_scope(c, &DocScope::Shared)
}

fn render_contact_md_with_scope(c: &ContactCard, scope: &DocScope) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("scope: {}\n", scope.as_str()));
    out.push_str(&format!("user_id: {}\n", yaml_scalar(&c.user_id)));
    if let Some(ref u) = c.username {
        out.push_str(&format!("username: {}\n", yaml_scalar(u)));
    }
    if let Some(ref d) = c.display_name {
        out.push_str(&format!("display_name: {}\n", yaml_scalar(d)));
    }
    if let Some(ref r) = c.role {
        out.push_str(&format!("role: {}\n", yaml_scalar(r)));
    }
    if let Some(ref lang) = c.language {
        out.push_str(&format!("language: {}\n", yaml_scalar(lang)));
    }
    if let Some(ref tz) = c.timezone {
        out.push_str(&format!("timezone: {}\n", yaml_scalar(tz)));
    }
    if let Some(off) = c.tz_offset_secs {
        out.push_str(&format!("tz_offset_secs: {off}\n"));
    }
    if let Some(ref p) = c.presence {
        out.push_str(&format!("presence: {}\n", yaml_scalar(p)));
    }
    if let Some(ref pat) = c.presence_updated_at {
        out.push_str(&format!("presence_updated_at: {}\n", yaml_scalar(pat)));
    }
    if let Some(ref em) = c.status_emoji {
        out.push_str(&format!("status_emoji: {}\n", yaml_scalar(em)));
    }
    if let Some(ref st) = c.status_text {
        out.push_str(&format!("status_text: {}\n", yaml_scalar(st)));
    }
    if let Some(ref mbti) = c.mbti {
        out.push_str(&format!("mbti: {}\n", yaml_scalar(mbti)));
    }
    if let Some(ref conf) = c.mbti_confidence {
        out.push_str(&format!("mbti_confidence: {}\n", yaml_scalar(conf)));
    }
    if let Some(ref mn) = c.mbti_notes {
        out.push_str(&format!("mbti_notes: {}\n", yaml_scalar(mn)));
    }
    if !c.tags.is_empty() {
        let rendered: Vec<String> = c.tags.iter().map(|t| yaml_scalar(t)).collect();
        out.push_str(&format!("tags: [{}]\n", rendered.join(", ")));
    }
    if let Some(ref pref) = c.preferences {
        out.push_str(&format!("preferences: {}\n", yaml_scalar(pref)));
    }
    if let Some(ref seen) = c.last_seen_at {
        out.push_str(&format!("last_seen_at: {}\n", yaml_scalar(seen)));
    }
    if c.followed {
        out.push_str("followed: true\n");
    }
    out.push_str("---\n\n");

    let heading = match (&c.display_name, &c.username) {
        (Some(d), Some(u)) => format!("{d} (@{u})"),
        (Some(d), None) => d.clone(),
        (None, Some(u)) => format!("@{u}"),
        (None, None) => c.user_id.clone(),
    };
    out.push_str(&format!("# {heading}\n\n"));
    out.push_str(&format!("- User ID: {}\n", c.user_id));
    if let Some(ref u) = c.username {
        out.push_str(&format!("- Username: @{u}\n"));
    }
    if let Some(ref d) = c.display_name {
        out.push_str(&format!("- Display Name: {d}\n"));
    }
    if let Some(ref r) = c.role {
        out.push_str(&format!("- Role: {r}\n"));
    }
    if let Some(ref lang) = c.language {
        out.push_str(&format!("- Language: {lang}\n"));
    }
    if let Some(ref tz) = c.timezone {
        out.push_str(&format!("- Timezone: {tz}\n"));
    }
    if let Some(ref p) = c.presence {
        out.push_str(&format!("- Presence: {p}\n"));
    }
    if c.status_emoji.is_some() || c.status_text.is_some() {
        let joined = [
            c.status_emoji.as_deref().unwrap_or(""),
            c.status_text.as_deref().unwrap_or(""),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
        if !joined.is_empty() {
            out.push_str(&format!("- Status: {joined}\n"));
        }
    }
    if let Some(ref mbti) = c.mbti {
        let conf = c
            .mbti_confidence
            .as_deref()
            .map(|c| format!(" ({c})"))
            .unwrap_or_default();
        out.push_str(&format!("- MBTI: {mbti}{conf}\n"));
    }
    if !c.tags.is_empty() {
        out.push_str(&format!("- Tags: {}\n", c.tags.join(", ")));
    }
    if let Some(ref pref) = c.preferences {
        out.push_str(&format!("- Preferences: {pref}\n"));
    }
    if let Some(ref seen) = c.last_seen_at {
        out.push_str(&format!("- Last Seen: {seen}\n"));
    }

    out.push_str("\n## Notes\n\n");
    if let Some(ref notes) = c.notes {
        out.push_str(&neutralize_note_headings(notes.trim()));
        out.push('\n');
    }

    if let Some(ref priv_notes) = c.private_notes {
        out.push_str("\n## Private Notes\n\n");
        out.push_str(&neutralize_note_headings(priv_notes.trim()));
        out.push('\n');
    }

    out
}

pub(crate) fn parse_contact(user_id: &str, raw: &str) -> ContactCard {
    let (fm, body) = parse_frontmatter(raw);
    let mut bullet_username = None;
    let mut bullet_display = None;
    let mut bullet_role = None;
    let mut bullet_tz = None;
    let mut bullet_pref = None;
    let mut bullet_seen = None;

    enum Section {
        Header,
        Notes,
        PrivateNotes,
        Other,
    }
    let mut section = Section::Header;
    let mut notes_lines = Vec::new();
    let mut private_lines = Vec::new();

    for line in body.lines() {
        if matches!(section, Section::PrivateNotes) {
            // `## Private Notes` is terminal: all remaining lines stay private until EOF.
            private_lines.push(line);
            continue;
        }
        let trimmed = line.trim();
        if let Some(h) = trimmed.strip_prefix("## ") {
            let heading = h.trim();
            if heading.eq_ignore_ascii_case("notes") || heading == "备注" {
                section = Section::Notes;
            } else if is_private_notes_heading(heading) {
                section = Section::PrivateNotes;
            } else {
                section = Section::Other;
            }
            continue;
        }
        match section {
            Section::Header => {
                if let Some(rest) = trimmed.strip_prefix("- ") {
                    if let Some((k, v)) = rest.split_once(':') {
                        let key = k.trim().to_ascii_lowercase();
                        let val = v.trim();
                        if !val.is_empty() && val != "-" {
                            match key.as_str() {
                                "username" => {
                                    let u = val.trim_start_matches('@').trim();
                                    if !u.is_empty() {
                                        bullet_username = Some(u.to_string());
                                    }
                                }
                                "display name" | "display_name" => {
                                    bullet_display = Some(val.to_string());
                                }
                                "role" => bullet_role = Some(val.to_string()),
                                "timezone" => bullet_tz = Some(val.to_string()),
                                "preferences" => bullet_pref = Some(val.to_string()),
                                "last seen" | "last_seen" | "last_seen_at" => {
                                    bullet_seen = Some(val.to_string());
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            Section::Notes => notes_lines.push(line),
            Section::PrivateNotes => private_lines.push(line),
            Section::Other => {}
        }
    }

    let fm_str = |k: &str| {
        fm.get(k)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let notes = {
        let s = notes_lines.join("\n").trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    let private_notes = {
        let s = private_lines.join("\n").trim().to_string();
        (!s.is_empty()).then_some(s)
    };

    let followed = fm
        .get("followed")
        .and_then(|s| s.trim().parse::<bool>().ok())
        .unwrap_or(false);
    let timezone = bullet_tz.or_else(|| fm_str("timezone"));
    let tz_offset_secs = fm
        .get("tz_offset_secs")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .or_else(|| timezone.as_deref().and_then(infer_tz_offset_secs));
    let tags = if !fm.tags.is_empty() {
        normalize_tags(&fm.tags)
    } else {
        fm_str("tags")
            .map(|raw_tags| {
                let parts: Vec<String> = raw_tags
                    .trim_matches(|c| c == '[' || c == ']')
                    .split(',')
                    .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
                    .collect();
                normalize_tags(&parts)
            })
            .unwrap_or_default()
    };

    ContactCard {
        user_id: user_id.to_string(),
        username: bullet_username
            .or_else(|| fm_str("username").map(|u| u.trim_start_matches('@').to_string())),
        display_name: bullet_display.or_else(|| fm_str("display_name")),
        role: bullet_role.or_else(|| fm_str("role")),
        language: fm_str("language").and_then(|s| normalize_language(&s)),
        timezone,
        tz_offset_secs,
        presence: fm_str("presence").and_then(|s| normalize_presence(&s)),
        presence_updated_at: fm_str("presence_updated_at"),
        status_emoji: fm_str("status_emoji"),
        status_text: fm_str("status_text"),
        mbti: fm_str("mbti").and_then(|s| normalize_mbti(&s)),
        mbti_confidence: fm_str("mbti_confidence").and_then(|s| normalize_mbti_confidence(&s)),
        mbti_notes: fm_str("mbti_notes"),
        tags,
        preferences: bullet_pref.or_else(|| fm_str("preferences")),
        last_seen_at: bullet_seen.or_else(|| fm_str("last_seen_at")),
        notes,
        private_notes,
        followed,
    }
}

/// Normalize a language code/tag (e.g. `zh`, `en`, `ja`, `ko`, `zh-TW`).
pub fn normalize_language(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 24 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "zh" | "zh-cn" | "zh_cn" | "chinese" | "中文" | "简体中文" => "zh",
        "zh-tw" | "zh_tw" | "zh-hk" | "繁体中文" => "zh-TW",
        "en" | "en-us" | "en-gb" | "english" | "英文" | "英语" => "en",
        "ja" | "jp" | "japanese" | "日文" | "日语" => "ja",
        "ko" | "kr" | "korean" | "韩文" | "韩语" => "ko",
        "fr" | "french" | "法语" => "fr",
        "de" | "german" | "德语" => "de",
        "es" | "spanish" | "西班牙语" => "es",
        _ => {
            if trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Some(trimmed.to_string());
            }
            return None;
        }
    };
    Some(canonical.to_string())
}

/// Validate and normalize an MBTI code (`[IE][NS][FT][JP]` + optional `-A`/`-T`).
pub fn normalize_mbti(raw: &str) -> Option<String> {
    let up = raw.trim().to_ascii_uppercase().replace('_', "-");
    if up.is_empty() {
        return None;
    }
    let (base, suffix) = match up.split_once('-') {
        Some((b, s)) if s == "A" || s == "T" => (b, Some(s)),
        Some(_) => return None,
        None => (up.as_str(), None),
    };
    let bytes = base.as_bytes();
    if bytes.len() != 4 {
        return None;
    }
    let ok = matches!(bytes[0], b'I' | b'E')
        && matches!(bytes[1], b'N' | b'S')
        && matches!(bytes[2], b'F' | b'T')
        && matches!(bytes[3], b'J' | b'P');
    if !ok {
        return None;
    }
    Some(match suffix {
        Some(s) => format!("{base}-{s}"),
        None => base.to_string(),
    })
}

/// Normalize MBTI confidence (`low`, `medium`, `high`, `confirmed`).
pub fn normalize_mbti_confidence(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low" | "medium" | "high" | "confirmed" => Some(raw.trim().to_ascii_lowercase()),
        _ => None,
    }
}

/// Normalize Slack presence (`active`, `away`, `offline`).
pub fn normalize_presence(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "active" | "online" => Some("active".to_string()),
        "away" => Some("away".to_string()),
        "offline" => Some("offline".to_string()),
        _ => None,
    }
}

/// Sanitize, deduplicate, and cap custom tags (max 16 tags, 32 chars each).
pub fn normalize_tags(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        let cleaned = item
            .replace(['\r', '\n', ','], " ")
            .trim()
            .chars()
            .take(32)
            .collect::<String>();
        let cleaned = cleaned.trim().to_string();
        if cleaned.is_empty() {
            continue;
        }
        if !out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&cleaned))
        {
            out.push(cleaned);
            if out.len() >= 16 {
                break;
            }
        }
    }
    out
}

/// Best-effort UTC offset lookup (in seconds) for common IANA timezones or `UTC±HH[:MM]` labels.
pub fn infer_tz_offset_secs(timezone: &str) -> Option<i32> {
    let tz = timezone.trim();
    if tz.is_empty() {
        return None;
    }
    let known = match tz {
        "UTC" | "Etc/UTC" | "GMT" | "Europe/London" => Some(0),
        "Europe/Paris" | "Europe/Berlin" | "Europe/Amsterdam" | "Europe/Zurich" => Some(3600),
        "Europe/Helsinki" | "Europe/Athens" => Some(2 * 3600),
        "Europe/Moscow" | "Asia/Riyadh" => Some(3 * 3600),
        "Asia/Dubai" => Some(4 * 3600),
        "Asia/Kolkata" | "Asia/Calcutta" => Some(5 * 3600 + 1800),
        "Asia/Bangkok" | "Asia/Ho_Chi_Minh" | "Asia/Jakarta" => Some(7 * 3600),
        "Asia/Shanghai" | "Asia/Chongqing" | "Asia/Hong_Kong" | "Asia/Taipei"
        | "Asia/Singapore" | "Asia/Kuala_Lumpur" | "Asia/Manila" | "Australia/Perth" => {
            Some(8 * 3600)
        }
        "Asia/Tokyo" | "Asia/Seoul" => Some(9 * 3600),
        "Australia/Sydney" | "Australia/Melbourne" => Some(10 * 3600),
        "Pacific/Auckland" => Some(12 * 3600),
        "America/Los_Angeles" | "America/Vancouver" | "US/Pacific" => Some(-8 * 3600),
        "America/Denver" | "US/Mountain" => Some(-7 * 3600),
        "America/Chicago" | "US/Central" => Some(-6 * 3600),
        "America/New_York" | "America/Toronto" | "US/Eastern" => Some(-5 * 3600),
        "America/Sao_Paulo" => Some(-3 * 3600),
        _ => None,
    };
    if known.is_some() {
        return known;
    }
    let up = tz.to_ascii_uppercase();
    let rest = up.strip_prefix("UTC").or_else(|| up.strip_prefix("GMT"))?;
    if rest.is_empty() {
        return Some(0);
    }
    let (sign, digits) = if let Some(r) = rest.strip_prefix('+') {
        (1, r)
    } else {
        let r = rest.strip_prefix('-')?;
        (-1, r)
    };
    let (h_str, m_str) = digits.split_once(':').unwrap_or((digits, "0"));
    let h: i32 = h_str.parse().ok()?;
    let m: i32 = m_str.parse().ok()?;
    if !(0..=14).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Some(sign * (h * 3600 + m * 60))
}

/// Format a UTC offset in seconds as `UTC+8`, `UTC-5`, `UTC+5:30`, or `UTC`.
pub fn format_utc_offset(offset_secs: i32) -> String {
    if offset_secs == 0 {
        return "UTC".to_string();
    }
    let sign = if offset_secs >= 0 { '+' } else { '-' };
    let abs = offset_secs.unsigned_abs();
    let h = abs / 3600;
    let m = (abs % 3600) / 60;
    if m == 0 {
        format!("UTC{sign}{h}")
    } else {
        format!("UTC{sign}{h}:{m:02}")
    }
}

/// Compute a contact's current local clock and working-hours period from UTC offset / IANA tz.
pub fn compute_local_time(
    tz_offset_secs: Option<i32>,
    timezone: Option<&str>,
    now_unix_secs: i64,
) -> Option<ContactLocalTime> {
    let offset = tz_offset_secs.or_else(|| timezone.and_then(infer_tz_offset_secs))?;
    let local_secs = now_unix_secs + i64::from(offset);
    let secs_in_day = local_secs.rem_euclid(86_400);
    let hour = (secs_in_day / 3600) as u8;
    let minute = ((secs_in_day % 3600) / 60) as u8;
    let mins_total = u16::from(hour) * 60 + u16::from(minute);
    let period = if (9 * 60..19 * 60).contains(&mins_total) {
        "working"
    } else if (19 * 60..22 * 60 + 30).contains(&mins_total) {
        "evening"
    } else {
        "off_hours"
    };
    Some(ContactLocalTime {
        hhmm: format!("{hour:02}:{minute:02}"),
        offset_label: format_utc_offset(offset),
        period: period.to_string(),
        hour,
    })
}

fn is_private_notes_heading(heading: &str) -> bool {
    let h = heading.trim();
    h.eq_ignore_ascii_case("private notes") || h == "私有备注"
}

fn clean_opt(opt: &Option<String>) -> Option<String> {
    opt.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.replace(['\r', '\n'], " "))
}

fn clean_username(opt: &Option<String>) -> Option<String> {
    clean_opt(opt)
        .map(|s| s.trim_start_matches('@').trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Demote any `# ` or `## ` Markdown headings inside free-form notes to `### `
/// so user/contact text can never inject top-level sections (e.g. breaking out
/// of `## Private Notes` into `## Notes`).
fn neutralize_note_headings(text: &str) -> String {
    text.lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("## ") {
                format!("### {rest}")
            } else if let Some(rest) = trimmed.strip_prefix("# ") {
                format!("### {rest}")
            } else if trimmed == "##" || trimmed == "#" {
                "###".to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn clean_multiline_opt(opt: &Option<String>) -> Option<String> {
    opt.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(neutralize_note_headings)
}

fn escape_cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_language_canonicalizes_aliases_and_rejects_invalid() {
        assert_eq!(normalize_language("zh"), Some("zh".into()));
        assert_eq!(normalize_language("zh-CN"), Some("zh".into()));
        assert_eq!(normalize_language("中文"), Some("zh".into()));
        assert_eq!(normalize_language("zh_tw"), Some("zh-TW".into()));
        assert_eq!(normalize_language("English"), Some("en".into()));
        assert_eq!(normalize_language("jp"), Some("ja".into()));
        assert_eq!(normalize_language("韩语"), Some("ko".into()));
        assert_eq!(normalize_language("pt-BR"), Some("pt-BR".into()));
        assert_eq!(normalize_language(""), None);
        assert_eq!(normalize_language("   "), None);
        assert_eq!(normalize_language("bad value!"), None);
    }

    #[test]
    fn normalize_mbti_validates_type_and_optional_variant() {
        assert_eq!(normalize_mbti("infj-a"), Some("INFJ-A".into()));
        assert_eq!(normalize_mbti(" INTJ "), Some("INTJ".into()));
        assert_eq!(normalize_mbti("enfp_t"), Some("ENFP-T".into()));
        assert_eq!(normalize_mbti("ESTP"), Some("ESTP".into()));
        assert_eq!(normalize_mbti("INFJ-X"), None);
        assert_eq!(normalize_mbti("ABCD"), None);
        assert_eq!(normalize_mbti("INF"), None);
        assert_eq!(normalize_mbti(""), None);
    }

    #[test]
    fn compute_local_time_classifies_working_evening_and_off_hours() {
        // 2026-01-01 00:00:00 UTC
        let base_utc: i64 = 1_767_225_600;

        // UTC+8 -> 13:55 (working)
        let working = compute_local_time(
            Some(8 * 3600),
            Some("Asia/Shanghai"),
            base_utc + 5 * 3600 + 55 * 60,
        )
        .unwrap();
        assert_eq!(working.hhmm, "13:55");
        assert_eq!(working.offset_label, "UTC+8");
        assert_eq!(working.period, "working");
        assert_eq!(working.hour, 13);

        // Inferred from IANA tz (Asia/Tokyo = UTC+9) -> 20:30 (evening)
        let evening =
            compute_local_time(None, Some("Asia/Tokyo"), base_utc + 11 * 3600 + 30 * 60).unwrap();
        assert_eq!(evening.hhmm, "20:30");
        assert_eq!(evening.offset_label, "UTC+9");
        assert_eq!(evening.period, "evening");
        assert_eq!(evening.hour, 20);

        // 23:15 local -> off_hours
        let late_night = compute_local_time(
            Some(-5 * 3600),
            Some("America/New_York"),
            base_utc + 4 * 3600 + 15 * 60,
        )
        .unwrap();
        assert_eq!(late_night.hhmm, "23:15");
        assert_eq!(late_night.offset_label, "UTC-5");
        assert_eq!(late_night.period, "off_hours");
        assert_eq!(late_night.hour, 23);

        // 07:30 local -> off_hours
        let early_morning =
            compute_local_time(Some(0), None, base_utc + 7 * 3600 + 30 * 60).unwrap();
        assert_eq!(early_morning.hhmm, "07:30");
        assert_eq!(early_morning.offset_label, "UTC");
        assert_eq!(early_morning.period, "off_hours");

        // Half-hour offset (India UTC+5:30)
        let india = compute_local_time(None, Some("Asia/Kolkata"), base_utc + 4 * 3600).unwrap();
        assert_eq!(india.hhmm, "09:30");
        assert_eq!(india.offset_label, "UTC+5:30");
        assert_eq!(india.period, "working");
    }

    #[test]
    fn contact_extended_fields_roundtrip_and_clear_flags_work() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();

        let saved = upsert_contact(
            home,
            &ContactUpdate {
                user_id: "U0123456789".into(),
                username: Some("@alice".into()),
                display_name: Some("Alice Demo".into()),
                role: Some("Backend Lead".into()),
                language: Some("中文".into()),
                timezone: Some("Asia/Shanghai".into()),
                tz_offset_secs: Some(28_800),
                presence: Some("active".into()),
                presence_updated_at: Some("2026-12-17T05:00:00Z".into()),
                status_emoji: Some(":palm_tree:".into()),
                status_text: Some("On vacation".into()),
                mbti: Some("infj-a".into()),
                mbti_confidence: Some("confirmed".into()),
                mbti_notes: Some("Direct, structured thinker".into()),
                tags: Some(vec!["backend".into(), "Backend".into(), "sre".into()]),
                preferences: Some("Prefers async PR reviews".into()),
                last_seen_at: Some("2026-12-17T04:55:00Z".into()),
                notes: Some("Owns core API.".into()),
                private_notes: Some("Owner-only note.".into()),
                followed: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(saved.language.as_deref(), Some("zh"));
        assert_eq!(saved.timezone.as_deref(), Some("Asia/Shanghai"));
        assert_eq!(saved.tz_offset_secs, Some(28_800));
        assert_eq!(saved.presence.as_deref(), Some("active"));
        assert_eq!(
            saved.presence_updated_at.as_deref(),
            Some("2026-12-17T05:00:00Z")
        );
        assert_eq!(saved.status_emoji.as_deref(), Some(":palm_tree:"));
        assert_eq!(saved.status_text.as_deref(), Some("On vacation"));
        assert_eq!(saved.mbti.as_deref(), Some("INFJ-A"));
        assert_eq!(saved.mbti_confidence.as_deref(), Some("confirmed"));
        assert_eq!(
            saved.mbti_notes.as_deref(),
            Some("Direct, structured thinker")
        );
        assert_eq!(saved.tags, vec!["backend".to_string(), "sre".to_string()]);
        assert!(saved.followed);

        // Reload from disk and confirm full frontmatter roundtrip + private_notes redaction for shared scope.
        let owner_loaded = get_contact(home, "U0123456789", &CallerScope::OwnerPrivate)
            .unwrap()
            .unwrap();
        assert_eq!(owner_loaded, saved);

        let shared_loaded = get_contact(home, "U0123456789", &CallerScope::Shared)
            .unwrap()
            .unwrap();
        assert_eq!(shared_loaded.language.as_deref(), Some("zh"));
        assert_eq!(shared_loaded.mbti.as_deref(), Some("INFJ-A"));
        assert_eq!(shared_loaded.private_notes, None);

        // Clear status and MBTI explicitly while preserving other fields.
        let cleared = upsert_contact(
            home,
            &ContactUpdate {
                user_id: "U0123456789".into(),
                clear_status: true,
                clear_mbti: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(cleared.status_emoji, None);
        assert_eq!(cleared.status_text, None);
        assert_eq!(cleared.mbti, None);
        assert_eq!(cleared.mbti_confidence, None);
        assert_eq!(cleared.mbti_notes, None);
        assert_eq!(cleared.language.as_deref(), Some("zh"));
        assert_eq!(cleared.tags, vec!["backend".to_string(), "sre".to_string()]);
        assert_eq!(cleared.private_notes.as_deref(), Some("Owner-only note."));
    }
}
