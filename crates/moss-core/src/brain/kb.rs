//! Knowledge Base pillar (`knowledge/INDEX.md` and `knowledge/<slug>.md`).

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::slot::{now_ms, rfc3339};

use super::scope::{
    effective_scope, infer_title, parse_frontmatter, yaml_scalar, CallerScope, DocScope,
};
use super::{read_file_no_follow, validate_slug, write_file_atomic_no_follow};

/// Default skeleton for `knowledge/INDEX.md` created on `init()` when absent.
pub const DEFAULT_INDEX_MD: &str = "# Knowledge Base\n\n\
    No articles yet. Add one with `cc-moss moss brain kb add <slug> --title <title> --body <text>`.\n";

/// One knowledge base article stored at `knowledge/<slug>.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeArticle {
    pub slug: String,
    pub title: String,
    pub scope: DocScope,
    pub tags: Vec<String>,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub body: String,
    pub rel_path: String,
}

/// Add or update a knowledge base article at `knowledge/<slug>.md` and refresh `knowledge/INDEX.md`.
pub fn add_article(
    home: &Path,
    slug: &str,
    title: &str,
    scope: DocScope,
    tags: &[String],
    source: Option<&str>,
    body: &str,
) -> Result<KnowledgeArticle> {
    let slug = validate_slug(slug)?;
    if slug.eq_ignore_ascii_case("index") {
        bail!("knowledge slug `INDEX` is reserved for the index file");
    }
    let title = title.trim();
    if title.is_empty() {
        bail!("knowledge article title must not be empty");
    }
    let body = body.trim();
    if body.is_empty() {
        bail!("knowledge article body must not be empty");
    }

    let clean_tags: Vec<String> = tags
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let clean_source = source
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let updated_at = rfc3339(now_ms());

    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("title: {}\n", yaml_scalar(title)));
    out.push_str(&format!("scope: {}\n", scope.as_str()));
    if !clean_tags.is_empty() {
        let rendered: Vec<String> = clean_tags.iter().map(|t| yaml_scalar(t)).collect();
        out.push_str(&format!("tags: [{}]\n", rendered.join(", ")));
    }
    out.push_str(&format!("updated_at: {updated_at}\n"));
    if let Some(ref src) = clean_source {
        out.push_str(&format!("source: {}\n", yaml_scalar(src)));
    }
    out.push_str("---\n\n");
    if !body.starts_with("# ") {
        out.push_str(&format!("# {title}\n\n"));
    }
    out.push_str(body);
    out.push('\n');

    let rel_str = format!("knowledge/{slug}.md");
    write_file_atomic_no_follow(home, Path::new(&rel_str), &out)?;
    rebuild_index(home)?;

    Ok(KnowledgeArticle {
        slug: slug.to_string(),
        title: title.to_string(),
        scope,
        tags: clean_tags,
        updated_at,
        source: clean_source,
        body: body.to_string(),
        rel_path: rel_str,
    })
}

/// Fetch one knowledge base article by `slug`, enforcing `caller_scope`.
pub fn get_article(
    home: &Path,
    slug: &str,
    caller_scope: &CallerScope,
) -> Result<Option<KnowledgeArticle>> {
    let slug = validate_slug(slug)?;
    if slug.eq_ignore_ascii_case("index") {
        return Ok(None);
    }
    let rel_str = format!("knowledge/{slug}.md");
    let Some(raw) = read_file_no_follow(home, Path::new(&rel_str))? else {
        return Ok(None);
    };
    let article = parse_article(slug, &rel_str, &raw);
    if !caller_scope.allows(&article.scope) {
        return Ok(None);
    }
    Ok(Some(article))
}

/// List all knowledge base articles visible to `caller_scope`, sorted by slug.
pub fn list_articles(home: &Path, caller_scope: &CallerScope) -> Result<Vec<KnowledgeArticle>> {
    let all = load_all_articles(home)?;
    Ok(all
        .into_iter()
        .filter(|a| caller_scope.allows(&a.scope))
        .collect())
}

/// Regenerate `knowledge/INDEX.md` from all valid articles under `knowledge/`.
pub fn rebuild_index(home: &Path) -> Result<PathBuf> {
    let articles = load_all_articles(home)?;
    let mut out = String::from("# Knowledge Base\n\n");
    if articles.is_empty() {
        out.push_str("No articles yet.\n");
    } else {
        out.push_str("| Slug | Title | Scope | Tags | Updated |\n");
        out.push_str("|---|---|---|---|---|\n");
        for a in &articles {
            let tags = a.tags.join(", ");
            out.push_str(&format!(
                "| [`{}`]({}.md) | {} | `{}` | {} | {} |\n",
                escape_cell(&a.slug),
                escape_cell(&a.slug),
                escape_cell(&a.title),
                escape_cell(&a.scope.as_str()),
                escape_cell(&tags),
                escape_cell(&a.updated_at),
            ));
        }
    }
    write_file_atomic_no_follow(home, Path::new("knowledge/INDEX.md"), &out)
}

fn load_all_articles(home: &Path) -> Result<Vec<KnowledgeArticle>> {
    let dir = home.join("knowledge");
    match std::fs::symlink_metadata(&dir) {
        Ok(m) if m.file_type().is_dir() => {}
        Ok(_) => bail!("{} is not a real directory", dir.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    }

    let mut articles = Vec::new();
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
        let slug = name.trim_end_matches(".md");
        if validate_slug(slug).is_err() {
            continue;
        }
        let rel_str = format!("knowledge/{name}");
        if let Some(raw) = read_file_no_follow(home, Path::new(&rel_str))? {
            articles.push(parse_article(slug, &rel_str, &raw));
        }
    }
    articles.sort_by(|a, b| a.slug.cmp(&b.slug));
    Ok(articles)
}

fn parse_article(slug: &str, rel_path: &str, raw: &str) -> KnowledgeArticle {
    let (fm, body) = parse_frontmatter(raw);
    let scope = effective_scope(rel_path, &fm);
    let title = infer_title(rel_path, &fm, body);
    let updated_at = fm.updated_at.unwrap_or_default();
    KnowledgeArticle {
        slug: slug.to_string(),
        title,
        scope,
        tags: fm.tags,
        updated_at,
        source: fm.source,
        body: body.trim().to_string(),
        rel_path: rel_path.to_string(),
    }
}

fn escape_cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\r', '\n'], " ")
}
