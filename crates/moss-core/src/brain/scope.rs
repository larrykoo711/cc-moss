//! Scope isolation model and lightweight YAML frontmatter parsing for Moss's brain.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::validate_channel_id;

/// Visibility scope attached to every brain document and index entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum DocScope {
    /// Visible ONLY to the Owner (local panel, CLI default, Owner DM).
    OwnerPrivate,
    /// Visible to the Owner AND inside the specified Slack channel.
    Channel(String),
    /// Visible to the Owner AND all authorized Slack channels.
    Shared,
}

impl DocScope {
    pub fn as_str(&self) -> String {
        match self {
            DocScope::OwnerPrivate => "owner-private".to_string(),
            DocScope::Channel(id) => format!("channel:{id}"),
            DocScope::Shared => "shared".to_string(),
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        match trimmed {
            "owner-private" | "owner" => Ok(DocScope::OwnerPrivate),
            "shared" => Ok(DocScope::Shared),
            other => {
                if let Some(cid) = other.strip_prefix("channel:") {
                    validate_channel_id(cid)?;
                    Ok(DocScope::Channel(cid.to_string()))
                } else {
                    bail!(
                        "invalid doc scope `{trimmed}` (expected owner-private, shared, or channel:<id>)"
                    )
                }
            }
        }
    }
}

impl From<DocScope> for String {
    fn from(scope: DocScope) -> Self {
        scope.as_str()
    }
}

impl TryFrom<String> for DocScope {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self> {
        DocScope::parse(&value)
    }
}

/// Caller context performing a brain read or FTS5 recall query.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum CallerScope {
    /// Owner context (local panel, Owner DM, CLI owner). Sees all scopes.
    OwnerPrivate,
    /// Specific Slack channel context. Sees ONLY `shared` and `channel:<id>`.
    Channel(String),
    /// Strictly shared-only context (fail-closed ceiling). Sees ONLY `shared`.
    Shared,
}

impl CallerScope {
    pub fn as_str(&self) -> String {
        match self {
            CallerScope::OwnerPrivate => "owner-private".to_string(),
            CallerScope::Channel(id) => format!("channel:{id}"),
            CallerScope::Shared => "shared".to_string(),
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        match trimmed {
            "owner" | "owner-private" => Ok(CallerScope::OwnerPrivate),
            "shared" => Ok(CallerScope::Shared),
            other => {
                if let Some(cid) = other.strip_prefix("channel:") {
                    validate_channel_id(cid)?;
                    Ok(CallerScope::Channel(cid.to_string()))
                } else {
                    bail!(
                        "invalid caller scope `{trimmed}` (expected owner, shared, or channel:<id>)"
                    )
                }
            }
        }
    }

    /// Hard isolation predicate:
    /// - `OwnerPrivate` sees all scopes.
    /// - `Channel(id)` sees ONLY `Shared` or its own `Channel(id)`.
    /// - `Shared` sees ONLY `Shared`.
    pub fn allows(&self, doc_scope: &DocScope) -> bool {
        match self {
            CallerScope::OwnerPrivate => true,
            CallerScope::Channel(cid) => match doc_scope {
                DocScope::Shared => true,
                DocScope::Channel(doc_cid) => doc_cid == cid,
                DocScope::OwnerPrivate => false,
            },
            CallerScope::Shared => matches!(doc_scope, DocScope::Shared),
        }
    }

    /// Whether this caller is allowed to see `## Private Notes` on contact cards.
    pub fn is_owner(&self) -> bool {
        matches!(self, CallerScope::OwnerPrivate)
    }
}

impl From<CallerScope> for String {
    fn from(scope: CallerScope) -> Self {
        scope.as_str()
    }
}

impl TryFrom<String> for CallerScope {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self> {
        CallerScope::parse(&value)
    }
}

/// The four pillars of Moss's brain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pillar {
    Persona,
    Memory,
    Knowledge,
    Contacts,
    Channels,
}

impl Pillar {
    pub fn as_str(self) -> &'static str {
        match self {
            Pillar::Persona => "persona",
            Pillar::Memory => "memory",
            Pillar::Knowledge => "knowledge",
            Pillar::Contacts => "contacts",
            Pillar::Channels => "channels",
        }
    }

    pub fn from_rel_path(rel_path: &str) -> Self {
        if rel_path.starts_with("knowledge/") {
            Pillar::Knowledge
        } else if rel_path.starts_with("contacts/") {
            Pillar::Contacts
        } else if rel_path.starts_with("channels/") {
            Pillar::Channels
        } else if rel_path.starts_with("journal/")
            || rel_path.starts_with("threads/")
            || rel_path.starts_with("memory/")
        {
            Pillar::Memory
        } else {
            Pillar::Persona
        }
    }
}

/// Infer the default scope for a brain document when frontmatter omits `scope:`.
///
/// Always fails closed to `OwnerPrivate` for unknown paths so private notes
/// can never accidentally leak into public channels.
pub fn default_scope_for_path(rel_path: &str) -> DocScope {
    if rel_path.eq_ignore_ascii_case("USER.md") || rel_path.eq_ignore_ascii_case("MEMORY.md") {
        return DocScope::OwnerPrivate;
    }
    match rel_path {
        "IDENTITY.md" | "SOUL.md" => return DocScope::Shared,
        _ => {}
    }
    if rel_path.starts_with("journal/") || rel_path.starts_with("decisions/") {
        return DocScope::OwnerPrivate;
    }
    if let Some(rest) = rel_path.strip_prefix("memory/") {
        if rest.starts_with("private-") {
            return DocScope::OwnerPrivate;
        }
        if let Some(id) = rest
            .strip_prefix("channel-")
            .and_then(|s| s.strip_suffix(".md"))
        {
            if validate_channel_id(id).is_ok() {
                return DocScope::Channel(id.to_string());
            }
        }
        return DocScope::OwnerPrivate;
    }
    if let Some(rest) = rel_path.strip_prefix("threads/") {
        if let Some((ch, _)) = rest.split_once('/') {
            if ch.starts_with('D') {
                return DocScope::OwnerPrivate;
            }
            if (ch.starts_with('C') || ch.starts_with('G')) && validate_channel_id(ch).is_ok() {
                return DocScope::Channel(ch.to_string());
            }
        }
        return DocScope::OwnerPrivate;
    }
    if let Some(rest) = rel_path.strip_prefix("roles/") {
        if let Some(ch) = rest.strip_suffix(".md") {
            if (ch.starts_with('C') || ch.starts_with('G')) && validate_channel_id(ch).is_ok() {
                return DocScope::Channel(ch.to_string());
            }
        }
        return DocScope::OwnerPrivate;
    }
    if let Some(rest) = rel_path.strip_prefix("channels/") {
        if let Some(ch) = rest.strip_suffix(".md") {
            if (ch.starts_with('C') || ch.starts_with('G')) && validate_channel_id(ch).is_ok() {
                return DocScope::Channel(ch.to_string());
            }
        }
        return DocScope::OwnerPrivate;
    }
    if rel_path.starts_with("knowledge/") || rel_path.starts_with("contacts/") {
        return DocScope::Shared;
    }
    DocScope::OwnerPrivate
}

/// Default scope for a Slack channel / DM thread or role file.
pub fn scope_for_channel(channel_id: &str) -> DocScope {
    if channel_id.starts_with('D') {
        DocScope::OwnerPrivate
    } else if (channel_id.starts_with('C') || channel_id.starts_with('G'))
        && validate_channel_id(channel_id).is_ok()
    {
        DocScope::Channel(channel_id.to_string())
    } else {
        DocScope::OwnerPrivate
    }
}

/// Parsed lightweight YAML frontmatter block (`---` ... `---`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Frontmatter {
    pub scope: Option<String>,
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub updated_at: Option<String>,
    pub source: Option<String>,
    pub fields: Vec<(String, String)>,
}

impl Frontmatter {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

/// Resolve the effective scope for `rel_path` given its parsed frontmatter.
/// If frontmatter specifies an unparseable `scope:`, fail closed to `OwnerPrivate`.
///
/// Path-bound privacy invariants (can NEVER be widened by hand-tampered YAML frontmatter):
/// - `USER.md`, `MEMORY.md`, `journal/*`, `decisions/*`, `memory/private-*`, `threads/D*/*`,
///   `roles/D*.md`, and `channels/D*.md` are ALWAYS `DocScope::OwnerPrivate`.
/// - `channels/<cid>.md`, `roles/<cid>.md`, and `threads/<cid>/*` (for `C*`/`G*`)
///   are ALWAYS `DocScope::Channel(cid)` (or `OwnerPrivate` if frontmatter restricts
///   them further — never `Shared` or another channel).
pub fn effective_scope(rel_path: &str, fm: &Frontmatter) -> DocScope {
    if rel_path.eq_ignore_ascii_case("USER.md")
        || rel_path.eq_ignore_ascii_case("MEMORY.md")
        || rel_path.starts_with("journal/")
        || rel_path.starts_with("decisions/")
        || rel_path.starts_with("memory/private-")
    {
        return DocScope::OwnerPrivate;
    }
    if rel_path.starts_with("channels/")
        || rel_path.starts_with("roles/")
        || rel_path.starts_with("threads/")
    {
        let expected = default_scope_for_path(rel_path);
        if expected == DocScope::OwnerPrivate {
            return DocScope::OwnerPrivate;
        }
        return match fm.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => match DocScope::parse(raw) {
                Ok(DocScope::OwnerPrivate) => DocScope::OwnerPrivate,
                Ok(ds) if ds == expected => ds,
                Ok(_) => expected,
                Err(_) => DocScope::OwnerPrivate,
            },
            None => expected,
        };
    }
    match fm.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => DocScope::parse(raw).unwrap_or(DocScope::OwnerPrivate),
        None => default_scope_for_path(rel_path),
    }
}

/// Parse optional leading YAML frontmatter delimited by `---` lines.
/// Returns `(frontmatter, body_without_frontmatter)`.
pub fn parse_frontmatter(raw: &str) -> (Frontmatter, &str) {
    let rest = if let Some(r) = raw.strip_prefix("---\n") {
        r
    } else if let Some(r) = raw.strip_prefix("---\r\n") {
        r
    } else {
        return (Frontmatter::default(), raw);
    };

    let mut offset = 0usize;
    let mut header_end = None;
    let mut body_start = 0usize;

    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']).trim();
        if trimmed == "---" {
            header_end = Some(offset);
            body_start = offset + line.len();
            break;
        }
        offset += line.len();
    }

    let Some(end) = header_end else {
        return (Frontmatter::default(), raw);
    };

    let header = &rest[..end];
    let body = &rest[body_start..];
    let mut fm = Frontmatter::default();
    let mut in_tags_list = false;

    for raw_line in header.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if in_tags_list {
            if let Some(item) = line.strip_prefix("- ") {
                let tag = unquote_yaml(item);
                if !tag.is_empty() {
                    fm.tags.push(tag);
                }
                continue;
            }
            in_tags_list = false;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val_raw = v.trim();
        match key.as_str() {
            "scope" => {
                let v = unquote_yaml(val_raw);
                if !v.is_empty() {
                    fm.scope = Some(v);
                }
            }
            "title" => {
                let v = unquote_yaml(val_raw);
                if !v.is_empty() {
                    fm.title = Some(v);
                }
            }
            "updated_at" => {
                let v = unquote_yaml(val_raw);
                if !v.is_empty() {
                    fm.updated_at = Some(v);
                }
            }
            "source" => {
                let v = unquote_yaml(val_raw);
                if !v.is_empty() {
                    fm.source = Some(v);
                }
            }
            "tags" => {
                if val_raw.is_empty() {
                    in_tags_list = true;
                } else {
                    fm.tags.extend(parse_inline_tags(val_raw));
                }
            }
            _ => {
                let v = unquote_yaml(val_raw);
                if !v.is_empty() {
                    fm.fields.push((key, v));
                }
            }
        }
    }

    (fm, body)
}

/// Escape a scalar value for single-line YAML frontmatter output.
pub fn yaml_scalar(value: &str) -> String {
    let single_line = value.replace(['\r', '\n'], " ");
    let trimmed = single_line.trim();
    if trimmed.is_empty() {
        return "\"\"".to_string();
    }
    let needs_quote = trimmed.starts_with([
        '-', '?', ':', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`',
    ]) || trimmed.contains(": ")
        || trimmed.contains(" #")
        || trimmed.contains('"');
    if needs_quote {
        let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        trimmed.to_string()
    }
}

fn unquote_yaml(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        inner.replace("\\\"", "\"").replace("\\\\", "\\")
    } else if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].replace("''", "'")
    } else {
        s.to_string()
    }
}

fn parse_inline_tags(raw: &str) -> Vec<String> {
    let stripped = raw
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw);
    stripped
        .split(',')
        .map(unquote_yaml)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Extract a best-effort document title from frontmatter, first Markdown `# ` heading, or file stem.
pub fn infer_title(rel_path: &str, fm: &Frontmatter, body: &str) -> String {
    if let Some(t) = fm.title.as_deref().filter(|s| !s.trim().is_empty()) {
        return t.trim().to_string();
    }
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(h) = trimmed.strip_prefix("# ") {
            let h = h.trim();
            if !h.is_empty() {
                return h.to_string();
            }
        }
    }
    std::path::Path::new(rel_path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| rel_path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_scopes_follow_pillar_and_fail_closed_rules() {
        assert_eq!(default_scope_for_path("USER.md"), DocScope::OwnerPrivate);
        assert_eq!(default_scope_for_path("MEMORY.md"), DocScope::OwnerPrivate);
        assert_eq!(default_scope_for_path("memory.md"), DocScope::OwnerPrivate);
        assert_eq!(default_scope_for_path("IDENTITY.md"), DocScope::Shared);
        assert_eq!(default_scope_for_path("SOUL.md"), DocScope::Shared);
        assert_eq!(
            default_scope_for_path("journal/2026-12-01.md"),
            DocScope::OwnerPrivate
        );
        assert_eq!(
            default_scope_for_path("decisions/2026-12.md"),
            DocScope::OwnerPrivate
        );
        assert_eq!(
            default_scope_for_path("memory/private-taxes.md"),
            DocScope::OwnerPrivate
        );
        assert_eq!(
            default_scope_for_path("memory/channel-C0123456789.md"),
            DocScope::Channel("C0123456789".into())
        );
        assert_eq!(
            default_scope_for_path("memory/unscoped.md"),
            DocScope::OwnerPrivate
        );
        assert_eq!(
            default_scope_for_path("threads/D0123456789/1733000000.000100.md"),
            DocScope::OwnerPrivate
        );
        assert_eq!(
            default_scope_for_path("threads/C0123456789/1733000000.000100.md"),
            DocScope::Channel("C0123456789".into())
        );
        assert_eq!(
            default_scope_for_path("threads/G0123456789/1733000000.000100.md"),
            DocScope::Channel("G0123456789".into())
        );
        assert_eq!(
            default_scope_for_path("roles/C0123456789.md"),
            DocScope::Channel("C0123456789".into())
        );
        assert_eq!(
            default_scope_for_path("roles/D0123456789.md"),
            DocScope::OwnerPrivate
        );
        assert_eq!(
            default_scope_for_path("channels/C0123456789.md"),
            DocScope::Channel("C0123456789".into())
        );
        assert_eq!(
            default_scope_for_path("channels/G0123456789.md"),
            DocScope::Channel("G0123456789".into())
        );
        assert_eq!(
            default_scope_for_path("channels/D0123456789.md"),
            DocScope::OwnerPrivate
        );
        let shared_fm = Frontmatter {
            scope: Some("shared".into()),
            ..Frontmatter::default()
        };
        assert_eq!(
            effective_scope("channels/C0123456789.md", &shared_fm),
            DocScope::Channel("C0123456789".into())
        );
        assert_eq!(
            default_scope_for_path("knowledge/deploy-guide.md"),
            DocScope::Shared
        );
        assert_eq!(
            default_scope_for_path("contacts/U0123456789.md"),
            DocScope::Shared
        );
        assert_eq!(
            default_scope_for_path("unknown/random.md"),
            DocScope::OwnerPrivate
        );
    }

    #[test]
    fn caller_scope_allows_only_permitted_docs() {
        let owner = CallerScope::OwnerPrivate;
        let c1 = CallerScope::Channel("C1".into());
        assert!(owner.allows(&DocScope::OwnerPrivate));
        assert!(owner.allows(&DocScope::Shared));
        assert!(owner.allows(&DocScope::Channel("C1".into())));
        assert!(owner.allows(&DocScope::Channel("C2".into())));

        assert!(!c1.allows(&DocScope::OwnerPrivate));
        assert!(c1.allows(&DocScope::Shared));
        assert!(c1.allows(&DocScope::Channel("C1".into())));
        assert!(!c1.allows(&DocScope::Channel("C2".into())));

        let shared = CallerScope::Shared;
        assert!(!shared.allows(&DocScope::OwnerPrivate));
        assert!(shared.allows(&DocScope::Shared));
        assert!(!shared.allows(&DocScope::Channel("C1".into())));
        assert!(!shared.is_owner());
        assert_eq!(CallerScope::parse("shared").unwrap(), CallerScope::Shared);
        assert_eq!(CallerScope::Shared.as_str(), "shared");
    }

    #[test]
    fn effective_scope_cannot_be_widened_by_tampered_frontmatter() {
        let shared_fm = Frontmatter {
            scope: Some("shared".into()),
            ..Frontmatter::default()
        };
        let other_ch_fm = Frontmatter {
            scope: Some("channel:C0999999999".into()),
            ..Frontmatter::default()
        };
        let private_fm = Frontmatter {
            scope: Some("owner-private".into()),
            ..Frontmatter::default()
        };
        let invalid_fm = Frontmatter {
            scope: Some("not-a-valid-scope".into()),
            ..Frontmatter::default()
        };

        // Strictly OwnerPrivate paths can NEVER be widened to shared or any channel.
        for owner_only in [
            "USER.md",
            "user.md",
            "MEMORY.md",
            "memory.md",
            "journal/2026-12-01.md",
            "decisions/2026-12.md",
            "memory/private-finance.md",
            "threads/D0123456789/1733000000.000100.md",
            "roles/D0123456789.md",
            "channels/D0123456789.md",
        ] {
            assert_eq!(
                effective_scope(owner_only, &shared_fm),
                DocScope::OwnerPrivate,
                "{owner_only} must stay OwnerPrivate against scope: shared"
            );
            assert_eq!(
                effective_scope(owner_only, &other_ch_fm),
                DocScope::OwnerPrivate,
                "{owner_only} must stay OwnerPrivate against cross-channel scope"
            );
        }

        // Channel-bound paths can NEVER widen to shared or a different channel,
        // but MAY narrow further to OwnerPrivate (and fail closed on invalid scope).
        for ch_path in [
            "channels/C0123456789.md",
            "roles/C0123456789.md",
            "threads/C0123456789/1733000000.000100.md",
        ] {
            assert_eq!(
                effective_scope(ch_path, &shared_fm),
                DocScope::Channel("C0123456789".into()),
                "{ch_path} must not widen to shared"
            );
            assert_eq!(
                effective_scope(ch_path, &other_ch_fm),
                DocScope::Channel("C0123456789".into()),
                "{ch_path} must not pivot to another channel"
            );
            assert_eq!(
                effective_scope(ch_path, &private_fm),
                DocScope::OwnerPrivate,
                "{ch_path} may narrow to owner-private"
            );
            assert_eq!(
                effective_scope(ch_path, &invalid_fm),
                DocScope::OwnerPrivate,
                "{ch_path} must fail closed on invalid scope"
            );
        }
    }

    #[test]
    fn frontmatter_parses_inline_and_multiline_tags_and_invalid_scope_fails_closed() {
        let raw = "---\nscope: channel:C0123456789\ntitle: \"Deploy: Prod\"\ntags: [ops, release]\nupdated_at: 2026-12-01T10:00:00Z\nsource: manual\n---\n\n# Body\nHello\n";
        let (fm, body) = parse_frontmatter(raw);
        assert_eq!(fm.scope.as_deref(), Some("channel:C0123456789"));
        assert_eq!(fm.title.as_deref(), Some("Deploy: Prod"));
        assert_eq!(fm.tags, vec!["ops", "release"]);
        assert_eq!(fm.updated_at.as_deref(), Some("2026-12-01T10:00:00Z"));
        assert_eq!(fm.source.as_deref(), Some("manual"));
        assert_eq!(body.trim(), "# Body\nHello");
        assert_eq!(
            effective_scope("memory/foo.md", &fm),
            DocScope::Channel("C0123456789".into())
        );

        let bad = "---\nscope: ../../etc/passwd\ntags:\n  - alpha\n  - beta\n---\nbody\n";
        let (fm2, _) = parse_frontmatter(bad);
        assert_eq!(fm2.tags, vec!["alpha", "beta"]);
        assert_eq!(
            effective_scope("knowledge/foo.md", &fm2),
            DocScope::OwnerPrivate
        );
    }
}
