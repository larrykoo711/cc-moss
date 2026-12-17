//! `cc-moss moss brain init|status|reindex|recall|contact|kb|record` CLI commands.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use clap::ValueEnum;
use moss_core::brain::{
    Brain, CallerScope, ContactCard, ContactUpdate, CuratedKind, DocScope, PromptSnapshot,
};
use moss_core::moss;
use moss_core::slot::{now_ms, rfc3339};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RecordKind {
    Memory,
    Decision,
    Journal,
    Thread,
    Role,
}

pub enum Action {
    Init {
        json: bool,
    },
    Status {
        json: bool,
    },
    Reindex {
        json: bool,
    },
    Recall {
        query: String,
        scope: String,
        limit: usize,
        json: bool,
    },
    Contact(ContactAction),
    Kb(KbAction),
    Record(RecordArgs),
    Snapshot {
        scope: String,
        json: bool,
    },
    Curated {
        target: String,
        body: String,
        json: bool,
    },
}

pub struct ContactUpsertArgs {
    pub user_id: String,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub language: Option<String>,
    pub timezone: Option<String>,
    pub mbti: Option<String>,
    pub mbti_confidence: Option<String>,
    pub mbti_notes: Option<String>,
    pub tags: Vec<String>,
    pub clear_mbti: bool,
    pub preferences: Option<String>,
    pub last_seen_at: Option<String>,
    pub note: Option<String>,
    pub private_note: Option<String>,
    pub json: bool,
}

pub enum ContactAction {
    Upsert(Box<ContactUpsertArgs>),
    Get {
        user_id: String,
        scope: String,
        json: bool,
    },
    List {
        scope: String,
        json: bool,
    },
}

pub enum KbAction {
    Add {
        slug: String,
        title: String,
        scope: String,
        tags: Vec<String>,
        source: Option<String>,
        body: String,
        json: bool,
    },
    Get {
        slug: String,
        scope: String,
        json: bool,
    },
    List {
        scope: String,
        json: bool,
    },
}

#[derive(Clone)]
pub struct RecordArgs {
    pub kind: RecordKind,
    pub topic: Option<String>,
    pub scope: Option<String>,
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub month: Option<String>,
    pub date: Option<String>,
    pub channel: Option<String>,
    pub thread_ts: Option<String>,
    pub author: Option<String>,
    pub body: String,
    pub json: bool,
}

pub(super) fn effective_state_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CC_MOSS_STATE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    super::daemon::state()
}

fn open_brain() -> Result<Brain> {
    let state = effective_state_dir();
    let home = moss::home_dir(&state);
    Brain::open(&home)
}

fn split_tags(raw: &[String]) -> Vec<String> {
    raw.iter()
        .flat_map(|s| s.split(','))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn run(action: Action) -> Result<()> {
    match action {
        Action::Init { json } => cmd_init(json),
        Action::Status { json } => cmd_status(json),
        Action::Reindex { json } => cmd_reindex(json),
        Action::Recall {
            query,
            scope,
            limit,
            json,
        } => cmd_recall(&query, &scope, limit, json),
        Action::Contact(sub) => cmd_contact(sub),
        Action::Kb(sub) => cmd_kb(sub),
        Action::Record(args) => cmd_record(args),
        Action::Snapshot { scope, json } => cmd_snapshot(&scope, json),
        Action::Curated { target, body, json } => cmd_curated(&target, &body, json),
    }
}

fn refuse_subtask(action: &str) -> Result<()> {
    if moss_core::moss::orchestrator::is_subtask_env() {
        bail!(
            "read-only subtasks ({}={}) cannot {action}",
            moss::ROLE_ENV,
            moss_core::moss::orchestrator::SUBTASK_ROLE
        );
    }
    Ok(())
}

fn cmd_init(as_json: bool) -> Result<()> {
    refuse_subtask("initialize Moss brain")?;
    require_owner_ceiling("initialize Moss brain")?;
    let brain = open_brain()?;
    let status = brain.init()?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&status)?);
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Initialized Moss brain at {} ({} indexed docs).",
                    status.home, status.indexed_docs
                ),
                format!(
                    "已初始化 Moss 大脑：{}（已索引 {} 篇文档）。",
                    status.home, status.indexed_docs
                )
            )
        );
    }
    Ok(())
}

fn cmd_status(as_json: bool) -> Result<()> {
    require_owner_ceiling("inspect workspace brain status")?;
    let brain = open_brain()?;
    let status = brain.status()?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }
    println!("Home: {}", status.home);
    println!(
        "Index: {} ({} bytes, {} docs)",
        status.db_path, status.db_size_bytes, status.indexed_docs
    );
    println!(
        "Persona: {} core · {} roles · {} decisions",
        status.persona_count, status.role_count, status.decision_count
    );
    println!(
        "Memory:  {} journals · {} threads · {} topics",
        status.journal_count, status.thread_count, status.memory_count
    );
    println!("Knowledge: {} articles", status.kb_count);
    println!("Contacts:  {} people", status.contact_count);
    Ok(())
}

fn cmd_reindex(as_json: bool) -> Result<()> {
    refuse_subtask("reindex Moss brain")?;
    require_owner_ceiling("reindex Moss brain")?;
    let brain = open_brain()?;
    let report = brain.reindex()?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Reindexed brain.db: {} updated, {} unchanged, {} removed ({} total).",
                    report.indexed, report.unchanged, report.removed, report.total
                ),
                format!(
                    "已完成 brain.db 增量索引：更新 {}，未变 {}，清理 {}（共 {} 项）。",
                    report.indexed, report.unchanged, report.removed, report.total
                )
            )
        );
    }
    Ok(())
}

fn active_scope_path(state: &Path) -> std::path::PathBuf {
    moss_core::daemon::Paths::new(state)
        .dir
        .join("active-brain-scope")
}

/// Record an active non-owner Slack channel scope ceiling while a channel turn
/// is in flight, preventing prompt-injected turns from invoking `--scope owner`.
#[allow(dead_code)]
pub(super) fn set_active_scope(state: &Path, scope: &str) {
    let path = active_scope_path(state);
    if let Some(dir) = path.parent() {
        let _ = moss_core::store_dir::ensure_private_dir(dir);
    }
    let _ = moss_core::moss::home::write_if_changed(&path, &format!("{scope}\n"));
}

/// Clear any active Slack channel scope ceiling (owner turn or channel reply done).
pub(super) fn clear_active_scope(state: &Path) {
    let _ = std::fs::remove_file(active_scope_path(state));
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
        if let Ok(mut canon) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                canon.push(part);
            }
            return canon;
        }
    }
    path.to_path_buf()
}

fn strip_prefix_components(path: &Path, base: &Path) -> Option<PathBuf> {
    if let Ok(rel) = path.strip_prefix(base) {
        return Some(rel.to_path_buf());
    }
    let p_comps: Vec<_> = path.components().collect();
    let b_comps: Vec<_> = base.components().collect();
    if p_comps.len() < b_comps.len() {
        return None;
    }
    for (p, b) in p_comps.iter().zip(b_comps.iter()) {
        if !p
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
        {
            return None;
        }
    }
    let mut out = PathBuf::new();
    for c in &p_comps[b_comps.len()..] {
        out.push(c.as_os_str());
    }
    Some(out)
}

/// Unforgeable worker scope detection derived from process working directory (`cwd`).
///
/// If `cwd` is equal to or inside `<state>/moss/workers/<cid>`, validates `<cid>`
/// and returns `Some(CallerScope::Channel(cid))`. If `cwd` is inside `<workers_root>`
/// without a valid channel subdirectory, fails closed to `Some(CallerScope::Shared)`.
pub(super) fn detect_worker_scope_from_cwd(state_dir: &Path, cwd: &Path) -> Option<CallerScope> {
    let workers_root = canonicalize_best_effort(&moss::home::workers_root_dir(state_dir));
    let canon_cwd = canonicalize_best_effort(cwd);
    let rel = strip_prefix_components(&canon_cwd, &workers_root)?;
    let mut comps = rel.components();
    let Some(std::path::Component::Normal(first)) = comps.next() else {
        return Some(CallerScope::Shared);
    };
    let Some(cid) = first.to_str() else {
        return Some(CallerScope::Shared);
    };
    if moss_core::slack::routing::validate_channel_id(cid).is_ok() {
        Some(CallerScope::Channel(cid.to_string()))
    } else {
        Some(CallerScope::Shared)
    }
}

/// Compute the effective brain scope ceiling with strict fail-closed priority:
/// 1. Unforgeable `cwd` inside `<state>/moss/workers/<cid>` (NEVER widened by env).
/// 2. `CC_MOSS_ROLE=moss-worker` without a valid channel ceiling fails closed.
/// 3. `CC_MOSS_BRAIN_SCOPE` env var (invalid value fails closed).
/// 4. `<state>/daemon/active-brain-scope` file fallback.
fn effective_ceiling_with(
    env_ceiling: Option<&str>,
    role_env: Option<&str>,
    state_dir: &Path,
    cwd: &Path,
) -> Result<Option<CallerScope>> {
    // Priority 1 (UNFORGEABLE): cwd inside `<workers_root>/<cid>` is mandatory.
    if let Some(cwd_scope) = detect_worker_scope_from_cwd(state_dir, cwd) {
        if let Some(raw_env) = env_ceiling.map(str::trim).filter(|s| !s.is_empty()) {
            let env_scope = CallerScope::parse(raw_env)?;
            return match (&cwd_scope, &env_scope) {
                // Attempt to widen to `owner` is ignored: `cwd_scope` wins!
                (_, CallerScope::OwnerPrivate) => Ok(Some(cwd_scope)),
                (a, b) if a == b => Ok(Some(cwd_scope)),
                // Strictly narrower intersection (`shared` inside `channel:<cid>`).
                (CallerScope::Channel(_), CallerScope::Shared) => Ok(Some(CallerScope::Shared)),
                _ => bail!(
                    "conflicting channel worker scope: working directory enforces `{}` while {} specifies `{}`",
                    cwd_scope.as_str(),
                    super::moss_worker::BRAIN_SCOPE_ENV,
                    env_scope.as_str()
                ),
            };
        }
        return Ok(Some(cwd_scope));
    }

    // Priority 2: `CC_MOSS_ROLE=moss-worker` without a valid channel ceiling fails closed.
    if role_env.map(str::trim) == Some(super::moss_worker::WORKER_ROLE) {
        let Some(raw_env) = env_ceiling.map(str::trim).filter(|s| !s.is_empty()) else {
            bail!(
                "{}={} requires a valid channel ceiling in {}",
                moss::ROLE_ENV,
                super::moss_worker::WORKER_ROLE,
                super::moss_worker::BRAIN_SCOPE_ENV
            );
        };
        let parsed = CallerScope::parse(raw_env)?;
        if !matches!(parsed, CallerScope::Channel(_)) {
            bail!(
                "{}={} requires a channel scope ceiling (got `{}`)",
                moss::ROLE_ENV,
                super::moss_worker::WORKER_ROLE,
                parsed.as_str()
            );
        }
        return Ok(Some(parsed));
    }

    // Priority 2b: `CC_MOSS_ROLE=moss-subtask` enforces monotone scope
    // (`CC_MOSS_BRAIN_SCOPE` <= `CC_MOSS_SUBTASK_PARENT_SCOPE`, fail-closed to `shared` if unset).
    if role_env.map(str::trim) == Some(moss_core::moss::orchestrator::SUBTASK_ROLE) {
        let parent_raw =
            std::env::var(moss_core::moss::orchestrator::SUBTASK_PARENT_SCOPE_ENV).ok();
        return resolve_subtask_ceiling(parent_raw.as_deref(), env_ceiling);
    }

    // Priority 3: `CC_MOSS_BRAIN_SCOPE` env var (must parse cleanly).
    let mut env_owner = false;
    if let Some(raw_env) = env_ceiling.map(str::trim).filter(|s| !s.is_empty()) {
        let ceiling = CallerScope::parse(raw_env)?;
        if !ceiling.is_owner() {
            return Ok(Some(ceiling));
        }
        env_owner = true;
    }

    // Priority 4: `<state>/daemon/active-brain-scope` file fallback.
    let ceiling_path = active_scope_path(state_dir);
    if let Ok(raw) = std::fs::read_to_string(&ceiling_path) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let ceiling = CallerScope::parse(trimmed)?;
            return Ok(Some(ceiling));
        }
    }

    if env_owner {
        Ok(Some(CallerScope::OwnerPrivate))
    } else {
        Ok(None)
    }
}

fn resolve_subtask_ceiling(
    parent_raw: Option<&str>,
    requested_raw: Option<&str>,
) -> Result<Option<CallerScope>> {
    let parent_scope = match parent_raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(CallerScope::parse(raw)?),
        None => None,
    };
    let requested_scope = match requested_raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(CallerScope::parse(raw)?),
        None => None,
    };
    // Fail-closed: when `CC_MOSS_SUBTASK_PARENT_SCOPE` is unset, default the parent
    // ceiling to `CallerScope::Shared` so a subtask can NEVER elevate to `OwnerPrivate`
    // or any channel scope by setting `CC_MOSS_BRAIN_SCOPE`.
    let effective_parent = parent_scope.unwrap_or(CallerScope::Shared);
    let effective = moss_core::moss::orchestrator::SubtaskPolicy::for_parent(
        effective_parent,
        requested_scope,
    )?
    .effective_scope()
    .clone();
    Ok(Some(effective))
}

pub(super) fn effective_ceiling() -> Result<Option<CallerScope>> {
    let env_val = std::env::var(super::moss_worker::BRAIN_SCOPE_ENV).ok();
    let role_val = std::env::var(moss::ROLE_ENV).ok();
    let state = effective_state_dir();
    let cwd = std::env::current_dir()?;
    let daemon_state = super::daemon::state();
    if detect_worker_scope_from_cwd(&state, &cwd).is_none()
        && daemon_state != state
        && detect_worker_scope_from_cwd(&daemon_state, &cwd).is_some()
    {
        return effective_ceiling_with(
            env_val.as_deref(),
            role_val.as_deref(),
            &daemon_state,
            &cwd,
        );
    }
    effective_ceiling_with(env_val.as_deref(), role_val.as_deref(), &state, &cwd)
}

fn require_owner_ceiling(action: &str) -> Result<()> {
    if let Some(ceiling) = effective_ceiling()? {
        if !ceiling.is_owner() {
            bail!(
                "channel workers cannot {action} (scope ceiling `{}`)",
                ceiling.as_str()
            );
        }
    }
    Ok(())
}

fn enforce_scope_against_ceiling(
    scope_raw: &str,
    ceiling: Option<&CallerScope>,
) -> Result<CallerScope> {
    let requested = CallerScope::parse(scope_raw)?;
    if let Some(ceiling) = ceiling {
        let allowed = match ceiling {
            CallerScope::OwnerPrivate => true,
            CallerScope::Channel(cid) => match &requested {
                CallerScope::Channel(req_cid) => req_cid == cid,
                CallerScope::Shared => true,
                CallerScope::OwnerPrivate => false,
            },
            CallerScope::Shared => matches!(requested, CallerScope::Shared),
        };
        if !allowed {
            bail!(
                "scope ceiling restricts brain access to `{}` (requested `{}`)",
                ceiling.as_str(),
                requested.as_str()
            );
        }
    }
    Ok(requested)
}

#[cfg(test)]
fn parse_enforced_scope_with(
    scope_raw: &str,
    env_ceiling: Option<&str>,
    role_env: Option<&str>,
    state_dir: &Path,
    cwd: &Path,
) -> Result<CallerScope> {
    let ceiling = effective_ceiling_with(env_ceiling, role_env, state_dir, cwd)?;
    enforce_scope_against_ceiling(scope_raw, ceiling.as_ref())
}

fn parse_enforced_scope(scope_raw: &str) -> Result<CallerScope> {
    let ceiling = effective_ceiling()?;
    enforce_scope_against_ceiling(scope_raw, ceiling.as_ref())
}

/// Defense-in-depth contact sanitizer ensuring non-owner callers NEVER see `private_notes`.
fn sanitize_contact_for_scope(card: ContactCard, caller: &CallerScope) -> ContactCard {
    card.scoped(caller)
}

fn ensure_existing_doc_writable_by_ceiling(
    home: &Path,
    rel_path: &str,
    ceiling: Option<&CallerScope>,
) -> Result<()> {
    let Some(c) = ceiling.filter(|c| !c.is_owner()) else {
        return Ok(());
    };
    let expected = match c {
        CallerScope::Channel(cid) => DocScope::Channel(cid.clone()),
        _ => bail!(
            "scope ceiling `{}` cannot write brain document `{rel_path}`",
            c.as_str()
        ),
    };
    let full = home.join(rel_path);
    match std::fs::symlink_metadata(&full) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                bail!("refusing to overwrite non-regular brain path `{rel_path}`");
            }
            let raw = std::fs::read_to_string(&full)?;
            let (fm, _) = moss_core::brain::scope::parse_frontmatter(&raw);
            let existing_scope = moss_core::brain::scope::effective_scope(rel_path, &fm);
            if existing_scope != expected {
                bail!(
                    "channel worker with scope ceiling `{}` cannot overwrite existing `{rel_path}` (owned by `{}`)",
                    c.as_str(),
                    existing_scope.as_str()
                );
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn validate_kb_add_against_ceiling(
    doc_scope: &DocScope,
    ceiling: Option<&CallerScope>,
) -> Result<()> {
    if let Some(c) = ceiling.filter(|c| !c.is_owner()) {
        match c {
            CallerScope::Channel(cid) if *doc_scope == DocScope::Channel(cid.clone()) => {}
            _ => bail!(
                "channel workers with scope ceiling `{}` cannot add knowledge articles with scope `{}`",
                c.as_str(),
                doc_scope.as_str()
            ),
        }
    }
    Ok(())
}

fn validate_record_against_ceiling(args: &RecordArgs, ceiling: Option<&CallerScope>) -> Result<()> {
    let Some(c) = ceiling.filter(|c| !c.is_owner()) else {
        return Ok(());
    };
    match args.kind {
        RecordKind::Decision => bail!("channel workers cannot record owner-private decisions"),
        RecordKind::Journal => bail!("channel workers cannot record owner-private journal entries"),
        RecordKind::Role => bail!("channel workers cannot overwrite channel roles"),
        RecordKind::Memory => {
            if let Some(topic) = args.topic.as_deref() {
                let lower = topic.to_ascii_lowercase();
                if lower.starts_with("private-") {
                    bail!("channel workers cannot write owner-private memory topics (`{topic}`)");
                }
                if let Some(rest) = lower.strip_prefix("channel-") {
                    let allowed = match c {
                        CallerScope::Channel(cid) => {
                            rest == cid.to_ascii_lowercase()
                                || rest.starts_with(&format!("{}-", cid.to_ascii_lowercase()))
                        }
                        _ => false,
                    };
                    if !allowed {
                        bail!(
                            "channel workers with scope ceiling `{}` cannot write cross-channel memory topic (`{topic}`)",
                            c.as_str()
                        );
                    }
                }
            }
            let Some(scope_raw) = args.scope.as_deref() else {
                bail!(
                    "channel workers must pass explicit `--scope {}` for `--kind memory`",
                    c.as_str()
                );
            };
            let doc_scope = DocScope::parse(scope_raw)?;
            match c {
                CallerScope::Channel(cid) if doc_scope == DocScope::Channel(cid.clone()) => Ok(()),
                _ => bail!(
                    "channel workers with scope ceiling `{}` cannot record memory with scope `{}`",
                    c.as_str(),
                    doc_scope.as_str()
                ),
            }
        }
        RecordKind::Thread => {
            let channel = args
                .channel
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("--channel is required for `--kind thread`"))?;
            match c {
                CallerScope::Channel(cid) if channel == cid => Ok(()),
                _ => bail!(
                    "channel workers with scope ceiling `{}` cannot record thread for channel `{channel}`",
                    c.as_str()
                ),
            }
        }
    }
}

fn cmd_recall(query: &str, scope_raw: &str, limit: usize, as_json: bool) -> Result<()> {
    let state = effective_state_dir();
    let cwd = std::env::current_dir()?;
    let ceiling = effective_ceiling()?;
    let caller = enforce_scope_against_ceiling(scope_raw, ceiling.as_ref())?;

    let daemon_state = super::daemon::state();
    let cwd_worker = detect_worker_scope_from_cwd(&state, &cwd)
        .map(|s| (state.clone(), s))
        .or_else(|| {
            (daemon_state != state)
                .then(|| {
                    detect_worker_scope_from_cwd(&daemon_state, &cwd).map(|s| (daemon_state, s))
                })
                .flatten()
        });

    let hits = if let Some((worker_state, cwd_scope)) = cwd_worker {
        let CallerScope::Channel(cid) = cwd_scope else {
            bail!("cannot recall from invalid channel worker directory");
        };
        let worker_home = moss::home::worker_home_dir(&worker_state, &cid)?;
        let worker_brain = Brain::open(&worker_home)?;
        worker_brain.recall_readonly(query, &caller, limit)?
    } else {
        let brain = open_brain()?;
        if !moss_core::moss::orchestrator::is_subtask_env()
            && ceiling.as_ref().is_none_or(CallerScope::is_owner)
        {
            // Keep index incrementally fresh so hand-edited markdown files are immediately searchable.
            let _ = brain.reindex()?;
            brain.recall(query, &caller, limit)?
        } else {
            brain.recall_readonly(query, &caller, limit)?
        }
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "query": query,
                "scope": caller.as_str(),
                "hits": hits,
            }))?
        );
        return Ok(());
    }
    if hits.is_empty() {
        println!(
            "{}",
            tr!("No matching brain memories.", "没有找到匹配的大脑记忆。")
        );
        return Ok(());
    }
    for hit in hits {
        println!(
            "[{} | {}] {} — {}\n  {}",
            hit.pillar, hit.scope, hit.rel_path, hit.title, hit.snippet
        );
    }
    Ok(())
}

fn cmd_contact(sub: ContactAction) -> Result<()> {
    match sub {
        ContactAction::Upsert(args) => {
            let ContactUpsertArgs {
                user_id,
                username,
                display_name,
                role,
                language,
                timezone,
                mbti,
                mbti_confidence,
                mbti_notes,
                tags,
                clear_mbti,
                preferences,
                last_seen_at,
                note,
                private_note,
                json: as_json,
            } = *args;
            refuse_subtask("upsert workspace contacts")?;
            let ceiling = effective_ceiling()?;
            if let Some(ref c) = ceiling {
                if !c.is_owner() {
                    bail!(
                        "channel workers cannot upsert workspace contacts (scope ceiling `{}`)",
                        c.as_str()
                    );
                }
            }
            let validated_language = match language {
                Some(ref raw) => match moss_core::brain::contacts::normalize_language(raw) {
                    Some(norm) => Some(norm),
                    None => bail!("invalid --language `{raw}` (expected e.g. zh, en, ja)"),
                },
                None => None,
            };
            let validated_mbti = match mbti {
                Some(ref raw) => match moss_core::brain::contacts::normalize_mbti(raw) {
                    Some(norm) => Some(norm),
                    None => bail!(
                        "invalid --mbti `{raw}` (expected 4-letter type like INFJ-A, INTJ, ENFP-T)"
                    ),
                },
                None => None,
            };
            let validated_mbti_confidence = match mbti_confidence {
                Some(ref raw) => match moss_core::brain::contacts::normalize_mbti_confidence(raw) {
                    Some(norm) => Some(norm),
                    None => bail!(
                        "invalid --mbti-confidence `{raw}` (expected low, medium, high, or confirmed)"
                    ),
                },
                None => None,
            };
            let parsed_tags = (!tags.is_empty()).then(|| split_tags(&tags));
            let brain = open_brain()?;
            let card = brain.upsert_contact(&ContactUpdate {
                user_id,
                username,
                display_name,
                role,
                language: validated_language,
                timezone,
                mbti: validated_mbti,
                mbti_confidence: validated_mbti_confidence,
                mbti_notes,
                tags: parsed_tags,
                clear_mbti,
                preferences,
                last_seen_at: last_seen_at.or_else(|| Some(rfc3339(now_ms()))),
                notes: note,
                private_notes: private_note,
                followed: None,
                ..Default::default()
            })?;
            let output_scope = ceiling.unwrap_or(CallerScope::OwnerPrivate);
            let card = sanitize_contact_for_scope(card, &output_scope);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "contact": card,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!("Saved contact {}.", card.user_id),
                        format!("已保存联系人 {}。", card.user_id)
                    )
                );
            }
            Ok(())
        }
        ContactAction::Get {
            user_id,
            scope,
            json: as_json,
        } => {
            let caller = parse_enforced_scope(&scope)?;
            let brain = open_brain()?;
            let Some(card) = brain.get_contact(&user_id, &caller)? else {
                bail!("contact `{user_id}` not found");
            };
            let card = sanitize_contact_for_scope(card, &caller);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "scope": caller.as_str(),
                        "contact": card,
                    }))?
                );
            } else {
                print!("{}", card.render_for_scope(&caller));
            }
            Ok(())
        }
        ContactAction::List {
            scope,
            json: as_json,
        } => {
            let caller = parse_enforced_scope(&scope)?;
            let brain = open_brain()?;
            let contacts: Vec<ContactCard> = brain
                .list_contacts(&caller)?
                .into_iter()
                .map(|c| sanitize_contact_for_scope(c, &caller))
                .collect();
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "scope": caller.as_str(),
                        "contacts": contacts,
                    }))?
                );
                return Ok(());
            }
            if contacts.is_empty() {
                println!("{}", tr!("No contacts yet.", "还没有联系人。"));
                return Ok(());
            }
            for c in contacts {
                let handle = c
                    .username
                    .as_deref()
                    .map(|u| format!("@{u}"))
                    .unwrap_or_else(|| "-".into());
                let name = c.display_name.as_deref().unwrap_or("-");
                let role = c.role.as_deref().unwrap_or("-");
                println!("{}  {}  {}  ({})", c.user_id, handle, name, role);
            }
            Ok(())
        }
    }
}

fn cmd_kb(sub: KbAction) -> Result<()> {
    match sub {
        KbAction::Add {
            slug,
            title,
            scope,
            tags,
            source,
            body,
            json: as_json,
        } => {
            refuse_subtask("add knowledge articles")?;
            let doc_scope = DocScope::parse(&scope)?;
            let ceiling = effective_ceiling()?;
            validate_kb_add_against_ceiling(&doc_scope, ceiling.as_ref())?;
            let brain = open_brain()?;
            let clean_slug = moss_core::brain::validate_slug(&slug)?;
            ensure_existing_doc_writable_by_ceiling(
                brain.home(),
                &format!("knowledge/{clean_slug}.md"),
                ceiling.as_ref(),
            )?;
            let parsed_tags = split_tags(&tags);
            let article = brain.add_article(
                &slug,
                &title,
                doc_scope,
                &parsed_tags,
                source.as_deref(),
                &body,
            )?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "article": article,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Saved knowledge article {} ({}).",
                            article.slug, article.rel_path
                        ),
                        format!(
                            "已保存知识库文档 {}（{}）。",
                            article.slug, article.rel_path
                        )
                    )
                );
            }
            Ok(())
        }
        KbAction::Get {
            slug,
            scope,
            json: as_json,
        } => {
            let caller = parse_enforced_scope(&scope)?;
            let brain = open_brain()?;
            let Some(article) = brain.get_article(&slug, &caller)? else {
                bail!("knowledge article `{slug}` not found");
            };
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "scope": caller.as_str(),
                        "article": article,
                    }))?
                );
            } else {
                println!("# {}\n\n{}", article.title, article.body);
            }
            Ok(())
        }
        KbAction::List {
            scope,
            json: as_json,
        } => {
            let caller = parse_enforced_scope(&scope)?;
            let brain = open_brain()?;
            let articles = brain.list_articles(&caller)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "scope": caller.as_str(),
                        "articles": articles,
                    }))?
                );
                return Ok(());
            }
            if articles.is_empty() {
                println!(
                    "{}",
                    tr!("No knowledge articles yet.", "还没有知识库文档。")
                );
                return Ok(());
            }
            for a in articles {
                println!("{}  [{}]  {}", a.slug, a.scope.as_str(), a.title);
            }
            Ok(())
        }
    }
}

fn cmd_record(args: RecordArgs) -> Result<()> {
    refuse_subtask("record brain entries")?;
    let ceiling = effective_ceiling()?;
    validate_record_against_ceiling(&args, ceiling.as_ref())?;
    let brain = open_brain()?;
    let path = match args.kind {
        RecordKind::Memory => {
            let topic = args
                .topic
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("--topic is required for `--kind memory`"))?;
            let clean_topic = moss_core::brain::validate_topic(topic)?;
            ensure_existing_doc_writable_by_ceiling(
                brain.home(),
                &format!("memory/{clean_topic}.md"),
                ceiling.as_ref(),
            )?;
            let scope = match args.scope.as_deref() {
                Some(s) => DocScope::parse(s)?,
                None => DocScope::OwnerPrivate,
            };
            let tags = split_tags(&args.tags);
            brain.write_memory(topic, scope, args.title.as_deref(), &tags, &args.body)?
        }
        RecordKind::Decision => brain.append_decision(args.month.as_deref(), &args.body)?,
        RecordKind::Journal => brain.append_journal(args.date.as_deref(), &args.body)?,
        RecordKind::Thread => {
            let channel = args
                .channel
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("--channel is required for `--kind thread`"))?;
            let thread_ts = args
                .thread_ts
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("--thread-ts is required for `--kind thread`"))?;
            brain.append_thread(channel, thread_ts, args.author.as_deref(), &args.body)?
        }
        RecordKind::Role => {
            let channel = args
                .channel
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("--channel is required for `--kind role`"))?;
            brain.set_channel_role(channel, &args.body)?
        }
    };

    let rel = path
        .strip_prefix(brain.home())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string_lossy().into_owned());

    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "path": path.to_string_lossy(),
                "rel_path": rel,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(format!("Recorded to {rel}."), format!("已记录到 {rel}。"))
        );
    }
    Ok(())
}

fn validate_curated_against_ceiling(ceiling: Option<&CallerScope>) -> Result<()> {
    if let Some(c) = ceiling {
        if !c.is_owner() {
            bail!(
                "channel workers cannot write owner-private curated memory (scope ceiling `{}`)",
                c.as_str()
            );
        }
    }
    Ok(())
}

fn is_cwd_inside_moss_home(state_dirs: &[PathBuf], cwd: &Path) -> bool {
    let canon_cwd = canonicalize_best_effort(cwd);
    state_dirs.iter().any(|state| {
        let canon_home = canonicalize_best_effort(&moss::home_dir(state));
        strip_prefix_components(&canon_cwd, &canon_home).is_some()
    })
}

fn validate_curated_write_with(
    kind: CuratedKind,
    ceiling: Option<&CallerScope>,
    role_env: Option<&str>,
    state_dirs: &[PathBuf],
    cwd: &Path,
) -> Result<()> {
    validate_curated_against_ceiling(ceiling)?;
    if kind == CuratedKind::UserMd {
        let has_agent_role = role_env.is_some_and(|v| !v.trim().is_empty());
        if has_agent_role || is_cwd_inside_moss_home(state_dirs, cwd) {
            bail!(
                "USER.md must be updated through `/moss-profile` (`cc-moss moss profile user`), not `brain curated`"
            );
        }
    }
    Ok(())
}

fn build_snapshot_for_caller(brain: &Brain, caller: &CallerScope) -> Result<PromptSnapshot> {
    match caller {
        CallerScope::Channel(cid) => {
            let meta = brain.get_channel_meta(cid, caller)?;
            let role = brain.get_channel_role(cid, caller)?;
            brain.build_prompt_snapshot(caller, meta.as_ref(), role.as_deref())
        }
        CallerScope::OwnerPrivate | CallerScope::Shared => {
            brain.build_prompt_snapshot(caller, None, None)
        }
    }
}

fn cmd_snapshot(scope_raw: &str, as_json: bool) -> Result<()> {
    let caller = parse_enforced_scope(scope_raw)?;
    let brain = open_brain()?;
    let snapshot = build_snapshot_for_caller(&brain, &caller)?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "snapshot": snapshot,
            }))?
        );
        return Ok(());
    }
    println!("Scope: {}", snapshot.scope);
    println!("Prefix-Hash: {}", snapshot.prefix_hash);
    if !snapshot.tier1_stable.is_empty() {
        println!("\n=== Tier 1 (Stable) ===\n{}", snapshot.tier1_stable);
    }
    if !snapshot.tier2_context.is_empty() {
        println!("\n=== Tier 2 (Context) ===\n{}", snapshot.tier2_context);
    }
    if !snapshot.tier3_volatile.is_empty() {
        println!("\n=== Tier 3 (Volatile) ===\n{}", snapshot.tier3_volatile);
    }
    Ok(())
}

fn cmd_curated(target: &str, body: &str, as_json: bool) -> Result<()> {
    refuse_subtask("write curated memory")?;
    let ceiling = effective_ceiling()?;
    let kind = CuratedKind::parse(target)?;
    let role_val = std::env::var(moss::ROLE_ENV).ok();
    let cwd = std::env::current_dir()?;
    let mut state_dirs = vec![effective_state_dir()];
    let daemon_state = super::daemon::state();
    if !state_dirs.contains(&daemon_state) {
        state_dirs.push(daemon_state);
    }
    let default_state = moss_core::store_dir::state_dir();
    if !state_dirs.contains(&default_state) {
        state_dirs.push(default_state);
    }
    validate_curated_write_with(
        kind,
        ceiling.as_ref(),
        role_val.as_deref(),
        &state_dirs,
        &cwd,
    )?;
    let brain = open_brain()?;
    let path = brain.write_curated_memory(kind, body)?;
    let state_dir = effective_state_dir();
    let home = moss::home_dir(&state_dir);
    super::moss::refresh_owner_bootstrap(&state_dir, &home);
    let chars = body.chars().count();
    let max_chars = kind.max_chars();
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "target": kind.filename(),
                "path": path.to_string_lossy(),
                "chars": chars,
                "max_chars": max_chars,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Saved {} ({chars}/{max_chars} chars).", kind.filename()),
                format!("已保存 {}（{chars}/{max_chars} 字符）。", kind.filename())
            )
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_scope_ceiling_blocks_owner_and_other_channels_and_falls_back_to_file() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();

        // 1. Env ceiling strictly restricts access to `channel:C0123456789`.
        assert!(parse_enforced_scope_with(
            "owner",
            Some("channel:C0123456789"),
            None,
            state,
            &outside
        )
        .is_err());
        assert!(parse_enforced_scope_with(
            "channel:C0999999999",
            Some("channel:C0123456789"),
            None,
            state,
            &outside
        )
        .is_err());
        assert_eq!(
            parse_enforced_scope_with(
                "channel:C0123456789",
                Some("channel:C0123456789"),
                None,
                state,
                &outside
            )
            .unwrap(),
            CallerScope::Channel("C0123456789".into())
        );
        // Invalid env ceiling fails closed.
        assert!(
            parse_enforced_scope_with("owner", Some("invalid-scope"), None, state, &outside)
                .is_err()
        );

        // 2. When env ceiling is unset, fallback file ceiling applies.
        set_active_scope(state, "channel:C0123456789");
        assert!(parse_enforced_scope_with("owner", None, None, state, &outside).is_err());
        assert_eq!(
            parse_enforced_scope_with("channel:C0123456789", None, None, state, &outside).unwrap(),
            CallerScope::Channel("C0123456789".into())
        );

        clear_active_scope(state);
        assert_eq!(
            parse_enforced_scope_with("owner", None, None, state, &outside).unwrap(),
            CallerScope::OwnerPrivate
        );
    }

    #[test]
    fn cwd_worker_ceiling_is_unforgeable_and_blocks_env_override_or_role_bypass() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let worker_c1 = state.join("moss/workers/C0123456789");
        let worker_sub = worker_c1.join("drafts");
        let worker_bad = state.join("moss/workers/not-a-channel");
        let outside = dir.path().join("work");
        std::fs::create_dir_all(&worker_sub).unwrap();
        std::fs::create_dir_all(&worker_bad).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        // Priority 1: cwd inside worker wins even when env is unset OR forged to "owner".
        assert_eq!(
            effective_ceiling_with(None, None, &state, &worker_c1).unwrap(),
            Some(CallerScope::Channel("C0123456789".into()))
        );
        assert_eq!(
            effective_ceiling_with(Some("owner"), None, &state, &worker_sub).unwrap(),
            Some(CallerScope::Channel("C0123456789".into()))
        );
        assert!(
            parse_enforced_scope_with("owner", Some("owner"), None, &state, &worker_c1).is_err()
        );
        assert!(
            parse_enforced_scope_with("channel:C0999999999", None, None, &state, &worker_c1)
                .is_err()
        );
        // Conflicting channel in env fails closed.
        assert!(
            effective_ceiling_with(Some("channel:C0999999999"), None, &state, &worker_c1).is_err()
        );
        // Narrowing to `shared` is permitted (intersection).
        assert_eq!(
            effective_ceiling_with(Some("shared"), None, &state, &worker_c1).unwrap(),
            Some(CallerScope::Shared)
        );
        // Invalid subdir under `<workers_root>` fails closed to Shared.
        assert_eq!(
            detect_worker_scope_from_cwd(&state, &worker_bad),
            Some(CallerScope::Shared)
        );
        assert!(
            parse_enforced_scope_with("channel:C0123456789", None, None, &state, &worker_bad)
                .is_err()
        );

        // Priority 2: `CC_MOSS_ROLE=moss-worker` without valid channel ceiling fails closed.
        assert!(effective_ceiling_with(None, Some("moss-worker"), &state, &outside).is_err());
        assert!(
            effective_ceiling_with(Some("owner"), Some("moss-worker"), &state, &outside).is_err()
        );
        assert_eq!(
            effective_ceiling_with(
                Some("channel:C0123456789"),
                Some("moss-worker"),
                &state,
                &outside
            )
            .unwrap(),
            Some(CallerScope::Channel("C0123456789".into()))
        );
    }

    #[test]
    fn write_validators_block_owner_shared_and_cross_channel_mutations_for_workers() {
        let c1 = CallerScope::Channel("C0123456789".into());

        // KB add: only exact matching channel scope allowed under worker ceiling.
        assert!(validate_kb_add_against_ceiling(&DocScope::OwnerPrivate, Some(&c1)).is_err());
        assert!(validate_kb_add_against_ceiling(&DocScope::Shared, Some(&c1)).is_err());
        assert!(validate_kb_add_against_ceiling(
            &DocScope::Channel("C0999999999".into()),
            Some(&c1)
        )
        .is_err());
        assert!(validate_kb_add_against_ceiling(
            &DocScope::Channel("C0123456789".into()),
            Some(&c1)
        )
        .is_ok());

        let base_record = |kind: RecordKind| RecordArgs {
            kind,
            topic: Some("deploy".into()),
            scope: None,
            title: None,
            tags: vec![],
            month: None,
            date: None,
            channel: None,
            thread_ts: Some("1733000000.000100".into()),
            author: None,
            body: "body".into(),
            json: false,
        };

        assert!(
            validate_record_against_ceiling(&base_record(RecordKind::Decision), Some(&c1)).is_err()
        );
        assert!(
            validate_record_against_ceiling(&base_record(RecordKind::Journal), Some(&c1)).is_err()
        );
        let mut role_args = base_record(RecordKind::Role);
        role_args.channel = Some("C0123456789".into());
        assert!(validate_record_against_ceiling(&role_args, Some(&c1)).is_err());

        // Memory requires explicit matching channel scope and non-private topic.
        assert!(
            validate_record_against_ceiling(&base_record(RecordKind::Memory), Some(&c1)).is_err()
        );
        let mut mem_ok = base_record(RecordKind::Memory);
        mem_ok.scope = Some("channel:C0123456789".into());
        assert!(validate_record_against_ceiling(&mem_ok, Some(&c1)).is_ok());
        let mut mem_priv_topic = mem_ok.clone();
        mem_priv_topic.topic = Some("private-secret".into());
        assert!(validate_record_against_ceiling(&mem_priv_topic, Some(&c1)).is_err());
        let mut mem_other_chan = mem_ok.clone();
        mem_other_chan.topic = Some("channel-C0999999999".into());
        assert!(validate_record_against_ceiling(&mem_other_chan, Some(&c1)).is_err());
        let mut mem_own_chan = mem_ok.clone();
        mem_own_chan.topic = Some("channel-C0123456789".into());
        assert!(validate_record_against_ceiling(&mem_own_chan, Some(&c1)).is_ok());

        // Existing owner/shared/other-channel docs cannot be overwritten by a channel worker.
        let dir = tempfile::tempdir().unwrap();
        let brain = Brain::open(dir.path()).unwrap();
        brain.init().unwrap();
        brain
            .add_article(
                "owner-runbook",
                "Owner Runbook",
                DocScope::OwnerPrivate,
                &[],
                None,
                "secret",
            )
            .unwrap();
        brain
            .add_article(
                "shared-guide",
                "Shared Guide",
                DocScope::Shared,
                &[],
                None,
                "public",
            )
            .unwrap();
        brain
            .add_article(
                "c1-notes",
                "C1 Notes",
                DocScope::Channel("C0123456789".into()),
                &[],
                None,
                "c1",
            )
            .unwrap();
        brain
            .write_memory("architecture", DocScope::OwnerPrivate, None, &[], "priv")
            .unwrap();
        assert!(ensure_existing_doc_writable_by_ceiling(
            dir.path(),
            "knowledge/owner-runbook.md",
            Some(&c1)
        )
        .is_err());
        assert!(ensure_existing_doc_writable_by_ceiling(
            dir.path(),
            "knowledge/shared-guide.md",
            Some(&c1)
        )
        .is_err());
        assert!(ensure_existing_doc_writable_by_ceiling(
            dir.path(),
            "memory/architecture.md",
            Some(&c1)
        )
        .is_err());
        assert!(ensure_existing_doc_writable_by_ceiling(
            dir.path(),
            "knowledge/c1-notes.md",
            Some(&c1)
        )
        .is_ok());
        assert!(ensure_existing_doc_writable_by_ceiling(
            dir.path(),
            "knowledge/brand-new.md",
            Some(&c1)
        )
        .is_ok());

        // Thread requires matching channel ID.
        let mut th_other = base_record(RecordKind::Thread);
        th_other.channel = Some("C0999999999".into());
        assert!(validate_record_against_ceiling(&th_other, Some(&c1)).is_err());
        let mut th_ok = base_record(RecordKind::Thread);
        th_ok.channel = Some("C0123456789".into());
        assert!(validate_record_against_ceiling(&th_ok, Some(&c1)).is_ok());
    }

    #[test]
    fn curated_and_snapshot_enforce_owner_and_channel_ceilings() {
        let c1 = CallerScope::Channel("C0123456789".into());

        // Curated memory writes are strictly Owner-only.
        assert!(validate_curated_against_ceiling(Some(&c1)).is_err());
        assert!(validate_curated_against_ceiling(Some(&CallerScope::Shared)).is_err());
        assert!(validate_curated_against_ceiling(Some(&CallerScope::OwnerPrivate)).is_ok());
        assert!(validate_curated_against_ceiling(None).is_ok());

        let dir = tempfile::tempdir().unwrap();
        let brain = Brain::open(&dir.path().join("moss")).unwrap();
        brain.init().unwrap();
        std::fs::write(brain.home().join("SOUL.md"), "Human voice\n").unwrap();
        std::fs::write(brain.home().join("AGENTS.md"), "Ops guide\n").unwrap();
        brain
            .write_curated_memory(CuratedKind::MemoryMd, "OWNER_CURATED_SECRET_111")
            .unwrap();
        brain
            .write_curated_memory(CuratedKind::UserMd, "OWNER_USER_SECRET_222")
            .unwrap();
        brain
            .upsert_channel_meta(&moss_core::brain::ChannelMeta {
                channel_id: "C0123456789".into(),
                name: "infra".into(),
                topic: Some("Release deploys".into()),
                purpose: Some("Infra coordination".into()),
                ..Default::default()
            })
            .unwrap();
        brain
            .set_channel_role("C0123456789", "Act as concise infra SRE.")
            .unwrap();

        // Channel snapshot includes channel meta & role, and strictly omits MEMORY.md / USER.md.
        let ch_snap = build_snapshot_for_caller(&brain, &c1).unwrap();
        assert!(ch_snap.tier1_stable.contains("Human voice"));
        assert!(ch_snap.tier2_context.contains("#infra"));
        assert!(ch_snap.tier2_context.contains("Topic: Release deploys"));
        assert!(ch_snap.tier2_context.contains("Act as concise infra SRE."));
        assert!(ch_snap.tier3_volatile.is_empty());
        assert!(!ch_snap
            .render_combined()
            .contains("OWNER_CURATED_SECRET_111"));
        assert!(!ch_snap.render_combined().contains("OWNER_USER_SECRET_222"));

        // Owner snapshot includes Tier 3 curated memory.
        let owner_snap = build_snapshot_for_caller(&brain, &CallerScope::OwnerPrivate).unwrap();
        assert!(owner_snap
            .tier3_volatile
            .contains("OWNER_CURATED_SECRET_111"));
        assert!(owner_snap.tier3_volatile.contains("OWNER_USER_SECRET_222"));
    }

    #[test]
    fn curated_user_md_is_refused_for_agents_while_memory_md_is_allowed_for_owner_main() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let moss_home = state.join("moss");
        let moss_sub = moss_home.join("drafts");
        let outside = dir.path().join("human-terminal");
        std::fs::create_dir_all(&moss_sub).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let states = vec![state.clone()];

        // OwnerMain with CC_MOSS_ROLE=moss cannot write USER.md via `brain curated`.
        let err_role = validate_curated_write_with(
            CuratedKind::UserMd,
            Some(&CallerScope::OwnerPrivate),
            Some("moss"),
            &states,
            &outside,
        )
        .expect_err("CC_MOSS_ROLE=moss must be blocked from writing USER.md via brain curated");
        assert!(
            err_role.to_string().contains("cc-moss moss profile user"),
            "{err_role:#}"
        );

        // Even if CC_MOSS_ROLE is cleared, cwd inside <state>/moss/ blocks USER.md.
        let err_cwd =
            validate_curated_write_with(CuratedKind::UserMd, None, None, &states, &moss_sub)
                .expect_err(
                "cwd inside <state>/moss/ must be blocked from writing USER.md via brain curated",
            );
        assert!(
            err_cwd.to_string().contains("cc-moss moss profile user"),
            "{err_cwd:#}"
        );

        // OwnerMain IS allowed to write MEMORY.md (with Brain's 2200-char backpressure).
        validate_curated_write_with(
            CuratedKind::MemoryMd,
            Some(&CallerScope::OwnerPrivate),
            Some("moss"),
            &states,
            &moss_home,
        )
        .expect("OwnerMain must be allowed to write MEMORY.md");

        // Direct human terminal CLI outside <state>/moss/ without CC_MOSS_ROLE can write both.
        validate_curated_write_with(CuratedKind::UserMd, None, None, &states, &outside)
            .expect("human terminal CLI outside Moss home should be allowed");

        // Channel workers are still blocked from both MEMORY.md and USER.md.
        let c1 = CallerScope::Channel("C0123456789".into());
        assert!(validate_curated_write_with(
            CuratedKind::MemoryMd,
            Some(&c1),
            Some("moss-worker"),
            &states,
            &outside
        )
        .is_err());
        assert!(validate_curated_write_with(
            CuratedKind::UserMd,
            Some(&c1),
            Some("moss-worker"),
            &states,
            &outside
        )
        .is_err());
    }

    #[test]
    fn subtask_ceiling_fails_closed_when_parent_scope_env_unset() {
        // Without CC_MOSS_SUBTASK_PARENT_SCOPE, requesting `owner` or a channel must be refused.
        assert!(
            resolve_subtask_ceiling(None, Some("owner")).is_err(),
            "moss-subtask must never elevate to OwnerPrivate when parent scope is unset"
        );
        assert!(
            resolve_subtask_ceiling(None, Some("channel:C0123456789")).is_err(),
            "moss-subtask must not elevate to channel scope when parent scope is unset"
        );
        assert_eq!(
            resolve_subtask_ceiling(None, Some("shared")).unwrap(),
            Some(CallerScope::Shared)
        );
        assert_eq!(
            resolve_subtask_ceiling(None, None).unwrap(),
            Some(CallerScope::Shared)
        );
        assert_eq!(
            resolve_subtask_ceiling(Some("owner"), Some("shared")).unwrap(),
            Some(CallerScope::Shared)
        );
        assert!(resolve_subtask_ceiling(Some("channel:C0123456789"), Some("owner")).is_err());
    }

    #[test]
    fn contact_upsert_cli_flags_validate_and_persist_extended_fields() {
        let dir = tempfile::tempdir().unwrap();
        let brain = Brain::open(&dir.path().join("moss")).unwrap();
        brain.init().unwrap();

        let saved = brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0777777777".into(),
                display_name: Some("Alex".into()),
                language: moss_core::brain::contacts::normalize_language("zh-CN"),
                mbti: moss_core::brain::contacts::normalize_mbti("infj-a"),
                mbti_confidence: moss_core::brain::contacts::normalize_mbti_confidence("confirmed"),
                mbti_notes: Some("Prefers concise bullet summaries".into()),
                tags: Some(split_tags(&["backend,sre".into(), "oncall".into()])),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(saved.language.as_deref(), Some("zh"));
        assert_eq!(saved.mbti.as_deref(), Some("INFJ-A"));
        assert_eq!(saved.mbti_confidence.as_deref(), Some("confirmed"));
        assert_eq!(
            saved.mbti_notes.as_deref(),
            Some("Prefers concise bullet summaries")
        );
        assert_eq!(
            saved.tags,
            vec![
                "backend".to_string(),
                "sre".to_string(),
                "oncall".to_string()
            ]
        );

        let cleared = brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0777777777".into(),
                clear_mbti: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(cleared.mbti, None);
        assert_eq!(cleared.mbti_confidence, None);
        assert_eq!(cleared.mbti_notes, None);
        assert_eq!(cleared.language.as_deref(), Some("zh"));
    }
}
