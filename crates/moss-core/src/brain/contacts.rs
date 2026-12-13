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

/// A person Moss knows (typically keyed by Slack user ID `U...`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactCard {
    pub user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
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
    pub timezone: Option<String>,
    pub preferences: Option<String>,
    pub last_seen_at: Option<String>,
    pub notes: Option<String>,
    pub private_notes: Option<String>,
    pub followed: Option<bool>,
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

    let merged = ContactCard {
        user_id: uid.to_string(),
        username: clean_username(&update.username).or(existing.username),
        display_name: clean_opt(&update.display_name).or(existing.display_name),
        role: clean_opt(&update.role).or(existing.role),
        timezone: clean_opt(&update.timezone).or(existing.timezone),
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
        out.push_str("| User ID | Handle | Name | Role | Last Seen |\n");
        out.push_str("|---|---|---|---|---|\n");
        for (_, c) in &contacts {
            let handle = c
                .username
                .as_deref()
                .map(|u| format!("@{u}"))
                .unwrap_or_else(|| "-".into());
            let name = c.display_name.as_deref().unwrap_or("-");
            let role = c.role.as_deref().unwrap_or("-");
            let last_seen = c.last_seen_at.as_deref().unwrap_or("-");
            out.push_str(&format!(
                "| [`{}`]({}.md) | {} | {} | {} | {} |\n",
                escape_cell(&c.user_id),
                escape_cell(&c.user_id),
                escape_cell(&handle),
                escape_cell(name),
                escape_cell(role),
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
    if let Some(ref tz) = c.timezone {
        out.push_str(&format!("timezone: {}\n", yaml_scalar(tz)));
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
    if let Some(ref tz) = c.timezone {
        out.push_str(&format!("- Timezone: {tz}\n"));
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

    ContactCard {
        user_id: user_id.to_string(),
        username: bullet_username
            .or_else(|| fm_str("username").map(|u| u.trim_start_matches('@').to_string())),
        display_name: bullet_display.or_else(|| fm_str("display_name")),
        role: bullet_role.or_else(|| fm_str("role")),
        timezone: bullet_tz.or_else(|| fm_str("timezone")),
        preferences: bullet_pref.or_else(|| fm_str("preferences")),
        last_seen_at: bullet_seen.or_else(|| fm_str("last_seen_at")),
        notes,
        private_notes,
        followed,
    }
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
