//! `cc-moss moss skill propose|patch|list|show|approve|reject|rollback` CLI commands (T3.2).
//!
//! Security invariants:
//! - Plane B channel workers (`is_worker_context` / `cwd` inside `<state>/moss/workers/...` /
//!   channel or shared scope ceiling) are unconditionally refused from mutating, proposing,
//!   or reading Owner's `skills-user/`.
//! - Self-approval is impossible: `approve`, `reject`, and `rollback` are unconditionally
//!   refused whenever `CC_MOSS_ROLE` is set and non-empty (blocking both `moss` OwnerMain
//!   and `moss-worker` agent shells). Only a human terminal (no `CC_MOSS_ROLE`) or an
//!   Owner Slack approval button click in the daemon can approve/reject/rollback.
//! - `--from <file>` opens with `O_NOFOLLOW`, requires a regular file `<= SKILL_MAX_BYTES`,
//!   and in OwnerMain Steward context enforces strict non-symlink containment inside
//!   `<state>/moss/` (blocking arbitrary host reads like `~/.ssh/id_rsa` and internal
//!   sensitive Moss files).
//! - When `skills_guard` quarantines a `Dangerous` skill draft, the command prints the
//!   quarantine verdict/findings and returns `Err(...)` (non-zero exit).

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context, Result};
use moss_core::brain::CallerScope;
use moss_core::config::{Config, MossMode};
use moss_core::moss;
use moss_core::skills_user::{self, ProposalStatus, SKILL_MAX_BYTES};
use serde_json::json;

/// Subcommands under `cc-moss moss skill`.
pub enum SkillAction {
    Propose {
        name: String,
        summary: String,
        body: Option<String>,
        from: Option<PathBuf>,
        json: bool,
    },
    Patch {
        name: String,
        summary: String,
        body: Option<String>,
        from: Option<PathBuf>,
        json: bool,
    },
    List {
        index: bool,
        json: bool,
    },
    Show {
        name: String,
        reference: Option<String>,
        json: bool,
    },
    Approve {
        proposal_id: String,
        json: bool,
    },
    Reject {
        proposal_id: String,
        json: bool,
    },
    Rollback {
        name: String,
        json: bool,
    },
}

pub fn run(action: SkillAction) -> Result<()> {
    if moss_core::moss::orchestrator::is_subtask_env() {
        bail!("read-only subtasks cannot access or modify Owner skills");
    }
    let state = effective_state_dir();
    let home = moss::home_dir(&state);

    match action {
        SkillAction::Propose {
            name,
            summary,
            body,
            from,
            json,
        } => {
            refuse_worker(&state)?;
            let content = resolve_body(&state, &home, body.as_deref(), from.as_deref())?;
            run_propose(&home, &name, &summary, &content, false, json)
        }
        SkillAction::Patch {
            name,
            summary,
            body,
            from,
            json,
        } => {
            refuse_worker(&state)?;
            let content = resolve_body(&state, &home, body.as_deref(), from.as_deref())?;
            run_propose(&home, &name, &summary, &content, true, json)
        }
        SkillAction::List { index, json } => {
            refuse_worker(&state)?;
            run_list(&home, index, json)
        }
        SkillAction::Show {
            name,
            reference,
            json,
        } => {
            refuse_worker(&state)?;
            run_show(&home, &name, reference.as_deref(), json)
        }
        SkillAction::Approve { proposal_id, json } => {
            refuse_worker(&state)?;
            refuse_agent_role(&state, "approve")?;
            let decided = skills_user::approve_proposal(&home, &proposal_id, "owner-cli")?;
            super::moss::refresh_owner_bootstrap(&state, &home);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "proposal": decided,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Approved proposal {} — live skill `{}` updated.",
                            decided.id, decided.skill_name
                        ),
                        format!(
                            "已批准提案 {} —— 技能 `{}` 已生效。",
                            decided.id, decided.skill_name
                        )
                    )
                );
            }
            Ok(())
        }
        SkillAction::Reject { proposal_id, json } => {
            refuse_worker(&state)?;
            refuse_agent_role(&state, "reject")?;
            let decided = skills_user::reject_proposal(&home, &proposal_id, "owner-cli")?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "proposal": decided,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Rejected proposal {} for skill `{}`.",
                            decided.id, decided.skill_name
                        ),
                        format!(
                            "已拒绝技能 `{}` 的提案 {}。",
                            decided.skill_name, decided.id
                        )
                    )
                );
            }
            Ok(())
        }
        SkillAction::Rollback { name, json } => {
            refuse_worker(&state)?;
            refuse_agent_role(&state, "rollback")?;
            let snapshot = skills_user::rollback_skill(&home, &name)?;
            super::moss::refresh_owner_bootstrap(&state, &home);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "skill_name": name,
                        "restored_from": snapshot.to_string_lossy(),
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Rolled back skill `{name}` from snapshot {}.",
                            snapshot.display()
                        ),
                        format!("已将技能 `{name}` 回滚到快照 {}。", snapshot.display())
                    )
                );
            }
            Ok(())
        }
    }
}

fn effective_state_dir() -> PathBuf {
    let state = super::brain::effective_state_dir();
    let daemon_state = super::daemon::state();
    if let Ok(cwd) = std::env::current_dir() {
        if super::brain::detect_worker_scope_from_cwd(&state, &cwd).is_none()
            && daemon_state != state
            && super::brain::detect_worker_scope_from_cwd(&daemon_state, &cwd).is_some()
        {
            return daemon_state;
        }
    }
    state
}

fn is_worker_caller(state: &Path) -> bool {
    if super::moss::is_worker_context() || super::moss::is_worker_context_for(state) {
        return true;
    }
    match super::brain::effective_ceiling() {
        Ok(Some(CallerScope::Channel(_)) | Some(CallerScope::Shared)) | Err(_) => true,
        Ok(None | Some(CallerScope::OwnerPrivate)) => false,
    }
}

fn refuse_worker(state: &Path) -> Result<()> {
    if is_worker_caller(state) {
        bail!(tr!(
            "Channel workers cannot access or modify Owner skills (`skills-user/`); ask the Owner instead.",
            "频道工作进程不能访问或修改 Owner 的技能库（`skills-user/`），请联系 Owner 处理。"
        ));
    }
    Ok(())
}

fn moss_home_candidates(state: &Path) -> Vec<PathBuf> {
    let mut homes = vec![moss::home_dir(state)];
    let daemon_home = moss::home_dir(&super::daemon::state());
    if !homes.contains(&daemon_home) {
        homes.push(daemon_home);
    }
    let default_home = moss::home_dir(&moss_core::store_dir::state_dir());
    if !homes.contains(&default_home) {
        homes.push(default_home);
    }
    homes
}

fn refuse_agent_role(state: &Path, verb: &str) -> Result<()> {
    let role_env = std::env::var(moss::ROLE_ENV).ok();
    let Ok(cwd) = std::env::current_dir() else {
        bail!("cannot determine current working directory to authorize skill {verb}");
    };
    let homes = moss_home_candidates(state);
    refuse_agent_role_with(role_env.as_deref(), &homes, &cwd, verb)
}

fn refuse_agent_role_with(
    role_env: Option<&str>,
    moss_homes: &[PathBuf],
    cwd: &Path,
    verb: &str,
) -> Result<()> {
    let has_role = role_env.is_some_and(|v| !v.trim().is_empty());
    let canon_cwd = canonicalize_best_effort(cwd);
    let inside_moss = moss_homes.iter().any(|home| {
        let canon_home = canonicalize_best_effort(home);
        is_equal_or_inside(&canon_cwd, &canon_home)
    });
    if has_role || inside_moss {
        bail!(tr!(
            format!(
                "Agent sessions (`{}` or cwd inside Moss home) cannot {verb} skill proposals; Owner approval is required via Slack or a human terminal outside Moss home.",
                moss::ROLE_ENV
            ),
            format!(
                "代理会话（已设置 `{}` 或当前目录在 Moss 家目录内）不能执行技能 {verb}；必须由 Owner 通过 Slack 卡片或在 Moss 家目录外的本地终端亲自审批。",
                moss::ROLE_ENV
            )
        ));
    }
    Ok(())
}

fn run_propose(
    home: &Path,
    name: &str,
    summary: &str,
    content: &str,
    require_existing: bool,
    as_json: bool,
) -> Result<()> {
    let valid_name = skills_user::validate_skill_name(name)?;
    if require_existing && skills_user::read_skill(home, valid_name)?.is_none() {
        bail!(tr!(
            format!(
                "skill `{valid_name}` does not exist yet; use `cc-moss moss skill propose` to create it"
            ),
            format!(
                "技能 `{valid_name}` 尚不存在；请改用 `cc-moss moss skill propose` 新建提案"
            )
        ));
    }

    let proposal = skills_user::propose_skill(home, valid_name, summary, content)?;

    if proposal.status == ProposalStatus::Quarantined {
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema": 1,
                    "status": "quarantined",
                    "proposal": proposal,
                }))?
            );
        } else {
            eprintln!(
                "{}",
                tr!(
                    format!(
                        "BLOCKED & QUARANTINED: skill `{}` failed skills_guard ({} finding(s)); moved to .quarantine/.",
                        proposal.skill_name,
                        proposal.guard.findings.len()
                    ),
                    format!(
                        "已拦截并隔离：技能 `{}` 未通过 skills_guard 安全检查（{} 项命中），已移入 .quarantine/。",
                        proposal.skill_name,
                        proposal.guard.findings.len()
                    )
                )
            );
            for f in &proposal.guard.findings {
                eprintln!("  - [{}] {}: {}", f.severity.as_str(), f.rule, f.detail);
            }
        }
        bail!(tr!(
            format!(
                "skill proposal `{}` was quarantined by skills_guard and cannot be activated",
                proposal.skill_name
            ),
            format!(
                "技能提案 `{}` 已被 skills_guard 隔离，无法进入审批或生效",
                proposal.skill_name
            )
        ));
    }

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "status": "pending",
                "proposal": proposal,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Created pending skill proposal {} for `{}` (guard: {}, {} lint warning(s)). Waiting for Owner approval.",
                    proposal.id,
                    proposal.skill_name,
                    proposal.guard.verdict.as_str(),
                    proposal.lint_warnings.len()
                ),
                format!(
                    "已创建技能 `{}` 的待审批提案 {}（安全扫描：{}，Lint 提醒：{} 项），等待 Owner 审批。",
                    proposal.skill_name,
                    proposal.id,
                    proposal.guard.verdict.as_str(),
                    proposal.lint_warnings.len()
                )
            )
        );
        for w in &proposal.lint_warnings {
            println!("  [lint:{}] {}", w.code.as_str(), w.message);
        }
    }
    Ok(())
}

fn run_list(home: &Path, index: bool, as_json: bool) -> Result<()> {
    if index {
        let rendered = skills_user::render_l0_index(home)?;
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema": 1,
                    "index": rendered,
                }))?
            );
        } else {
            print!("{rendered}");
        }
        return Ok(());
    }

    let skills = skills_user::list_skills(home)?;
    let pending = skills_user::list_pending_proposals(home)?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "skills": skills,
                "pending_proposals": pending,
            }))?
        );
        return Ok(());
    }

    if skills.is_empty() && pending.is_empty() {
        println!(
            "{}",
            tr!(
                "No user skills installed in `skills-user/` and no pending proposals.",
                "`skills-user/` 中暂无已生效技能，也没有待审批提案。"
            )
        );
        return Ok(());
    }
    if !skills.is_empty() {
        println!("{}", tr!("Installed skills:", "已生效技能："));
        for s in &skills {
            let refs = if s.has_references { " [refs]" } else { "" };
            if s.description.is_empty() {
                println!("  - {}{refs}", s.name);
            } else {
                println!("  - {}: {}{refs}", s.name, s.description);
            }
        }
    }
    if !pending.is_empty() {
        println!("{}", tr!("Pending proposals:", "待审批提案："));
        for p in &pending {
            println!(
                "  - {} ({}, guard: {}): {}",
                p.id,
                p.skill_name,
                p.guard.verdict.as_str(),
                p.summary
            );
        }
    }
    Ok(())
}

fn run_show(home: &Path, name: &str, reference: Option<&str>, as_json: bool) -> Result<()> {
    let valid_name = skills_user::validate_skill_name(name)?;
    let content = match reference {
        Some(rel) => {
            skills_user::read_skill_reference(home, valid_name, rel)?.ok_or_else(|| {
                anyhow::anyhow!("reference `{rel}` not found for skill `{valid_name}`")
            })?
        }
        None => skills_user::read_skill(home, valid_name)?
            .ok_or_else(|| anyhow::anyhow!("skill `{valid_name}` not found"))?,
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "name": valid_name,
                "reference": reference,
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

fn resolve_body(
    state: &Path,
    home: &Path,
    inline_body: Option<&str>,
    from: Option<&Path>,
) -> Result<String> {
    match (inline_body, from) {
        (Some(body), None) => Ok(body.to_string()),
        (None, Some(path)) => read_skill_draft_file(state, home, path),
        (Some(_), Some(_)) => bail!("specify either --body or --from, not both"),
        (None, None) => bail!("must provide either --body or --from"),
    }
}

fn read_skill_draft_file(state: &Path, home: &Path, path: &Path) -> Result<String> {
    let enforce_steward_boundary = should_enforce_steward_boundary(state, home);
    let target_path = if enforce_steward_boundary {
        ensure_inside_moss_home(home, path)?
    } else {
        path.to_path_buf()
    };

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&target_path)
        .with_context(|| {
            format!(
                "cannot open skill draft {} without following symlinks",
                path.display()
            )
        })?;
    let meta = file
        .metadata()
        .with_context(|| format!("cannot stat skill draft {}", path.display()))?;
    if !meta.is_file() {
        bail!("skill draft {} is not a regular file", path.display());
    }
    if meta.len() > SKILL_MAX_BYTES as u64 {
        bail!(
            "skill draft {} ({} bytes) exceeds {} byte limit",
            path.display(),
            meta.len(),
            SKILL_MAX_BYTES
        );
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take((SKILL_MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .with_context(|| format!("cannot read skill draft {}", path.display()))?;
    if bytes.len() > SKILL_MAX_BYTES {
        bail!(
            "skill draft {} exceeds {} byte limit",
            path.display(),
            SKILL_MAX_BYTES
        );
    }
    String::from_utf8(bytes)
        .with_context(|| format!("skill draft {} is not valid UTF-8", path.display()))
}

fn should_enforce_steward_boundary(state: &Path, home: &Path) -> bool {
    let role_is_moss =
        std::env::var(moss::ROLE_ENV).ok().as_deref().map(str::trim) == Some(moss::ROLE);
    let cwd_inside_moss = match std::env::current_dir() {
        Ok(cwd) => {
            let canon_cwd = canonicalize_best_effort(&cwd);
            let mut homes = moss_home_candidates(state);
            let explicit = home.to_path_buf();
            if !homes.contains(&explicit) {
                homes.push(explicit);
            }
            homes.iter().any(|h| {
                let canon_home = canonicalize_best_effort(h);
                is_equal_or_inside(&canon_cwd, &canon_home)
            })
        }
        Err(_) => true,
    };
    if !(role_is_moss || cwd_inside_moss) {
        return false;
    }
    let mode = Config::load()
        .map(|c| c.moss.mode)
        .unwrap_or(MossMode::Steward);
    mode == MossMode::Steward
}

fn ensure_inside_moss_home(home: &Path, path: &Path) -> Result<PathBuf> {
    let hmeta = std::fs::symlink_metadata(home)
        .with_context(|| format!("Moss home not found: {}", home.display()))?;
    if hmeta.file_type().is_symlink() || !hmeta.file_type().is_dir() {
        bail!(
            "refusing symlink or non-directory Moss home: {}",
            home.display()
        );
    }

    let abs_path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("cannot determine current directory")?
            .join(path)
    };
    let meta = std::fs::symlink_metadata(&abs_path)
        .with_context(|| format!("skill draft not found: {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!(
            "refusing symlink or non-regular file as skill draft: {}",
            path.display()
        );
    }

    let canon_home = std::fs::canonicalize(home)
        .with_context(|| format!("cannot canonicalize Moss home {}", home.display()))?;
    let canon_file = std::fs::canonicalize(&abs_path)
        .with_context(|| format!("cannot canonicalize skill draft {}", path.display()))?;
    let rel = strip_prefix_ci(&canon_file, &canon_home)
        .filter(|r| !r.as_os_str().is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Steward mode requires --from path `{}` to reside inside {}",
                path.display(),
                home.display()
            )
        })?;

    // Walk EVERY prefix component of the RAW un-canonicalized `abs_path` under `home`
    // so ancestor symlinks like `home/link -> home/drafts` or `/tmp/link_to_moss/drafts/x.md`
    // are always rejected.
    reject_symlinks_under_boundary(&abs_path, &canon_home)?;

    // Also verify every canonical relative component under `canon_home` and block internal paths.
    let mut cur = canon_home.clone();
    for (idx, comp) in rel.components().enumerate() {
        let Component::Normal(part) = comp else {
            bail!(
                "disallowed path component in skill draft path: {}",
                path.display()
            );
        };
        let name = part.to_string_lossy();
        if idx == 0 {
            let lower = name.to_ascii_lowercase();
            if is_blocked_internal_component(&lower) {
                bail!("refusing internal Moss path `{}` in --from", path.display());
            }
        }
        cur.push(part);
        let m = std::fs::symlink_metadata(&cur)
            .with_context(|| format!("cannot inspect path component {}", cur.display()))?;
        if m.file_type().is_symlink() {
            bail!(
                "refusing symlink in skill draft path component {}",
                cur.display()
            );
        }
    }
    Ok(canon_file)
}

fn reject_symlinks_under_boundary(abs_input: &Path, canon_home: &Path) -> Result<()> {
    let mut cur = PathBuf::new();
    let mut inside = false;
    for comp in abs_input.components() {
        cur.push(comp.as_os_str());
        match comp {
            Component::Normal(_) => {
                if inside {
                    let meta = std::fs::symlink_metadata(&cur).with_context(|| {
                        format!("cannot inspect path component {}", cur.display())
                    })?;
                    if meta.file_type().is_symlink() {
                        bail!(
                            "refusing symlink ancestor in skill draft path component {}",
                            cur.display()
                        );
                    }
                } else if let Ok(canon_cur) = std::fs::canonicalize(&cur) {
                    if is_equal_or_inside(&canon_cur, canon_home) {
                        let meta = std::fs::symlink_metadata(&cur).with_context(|| {
                            format!("cannot inspect path component {}", cur.display())
                        })?;
                        if meta.file_type().is_symlink() {
                            bail!(
                                "refusing symlink ancestor in skill draft path component {}",
                                cur.display()
                            );
                        }
                        inside = true;
                    }
                }
            }
            Component::ParentDir => {
                if inside {
                    inside = std::fs::canonicalize(&cur)
                        .ok()
                        .is_some_and(|c| is_equal_or_inside(&c, canon_home));
                }
            }
            Component::RootDir | Component::Prefix(_) | Component::CurDir => {}
        }
    }
    Ok(())
}

fn is_blocked_internal_component(top_lower: &str) -> bool {
    matches!(
        top_lower,
        ".claude"
            | ".agents"
            | "outbox"
            | "inbox"
            | "workers"
            | ".snapshots"
            | "stop"
            | "waiting"
            | "input-busy"
            | "skills-user"
    ) || top_lower == "brain.db"
        || top_lower.starts_with("brain.db-")
        || top_lower.starts_with("brain.db.")
        || top_lower == "chat.jsonl"
        || top_lower.starts_with("chat.jsonl.")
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

fn strip_prefix_ci(path: &Path, base: &Path) -> Option<PathBuf> {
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

fn is_equal_or_inside(path: &Path, base: &Path) -> bool {
    strip_prefix_ci(path, base).is_some()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn refuse_agent_role_blocks_role_env_and_moss_home_cwd_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("state/moss");
        let drafts = home.join("drafts");
        let outside = dir.path().join("human");
        std::fs::create_dir_all(&drafts).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let homes = vec![home.clone()];

        // 1. CC_MOSS_ROLE set -> refused even outside Moss home.
        assert!(refuse_agent_role_with(Some("moss"), &homes, &outside, "approve").is_err());

        // 2. CC_MOSS_ROLE unset but cwd is inside Moss home -> refused!
        assert!(refuse_agent_role_with(None, &homes, &home, "approve").is_err());
        assert!(refuse_agent_role_with(None, &homes, &drafts, "reject").is_err());

        // 3. Case-insensitive APFS containment check blocks mismatched-case cwd paths.
        let upper_cwd = dir.path().join("state/MOSS/drafts");
        assert!(refuse_agent_role_with(None, &homes, &upper_cwd, "rollback").is_err());

        // 4. Legitimate human terminal outside Moss home with unset CC_MOSS_ROLE -> allowed.
        assert!(refuse_agent_role_with(None, &homes, &outside, "approve").is_ok());
    }

    #[test]
    fn ensure_inside_moss_home_rejects_symlinks_and_blocked_internal_paths() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("state/moss");
        let drafts = home.join("drafts");
        std::fs::create_dir_all(&drafts).unwrap();

        let good_draft = drafts.join("good.md");
        std::fs::write(&good_draft, "# Valid skill\n").unwrap();
        assert!(ensure_inside_moss_home(&home, &good_draft).is_ok());

        // 1. Symlinked Moss home itself is rejected.
        let home_link = dir.path().join("state/moss-link");
        symlink(&home, &home_link).unwrap();
        assert!(ensure_inside_moss_home(&home_link, &good_draft).is_err());

        // 2. In-home ancestor symlink (`home/link -> home/drafts`) is rejected.
        let in_home_link = home.join("alias");
        symlink(&drafts, &in_home_link).unwrap();
        assert!(ensure_inside_moss_home(&home, &in_home_link.join("good.md")).is_err());

        // 3. External ancestor symlink pointing to Moss home (`/tmp/link_to_moss/drafts/good.md`) is rejected.
        let ext_moss_link = dir.path().join("link_to_moss");
        symlink(&home, &ext_moss_link).unwrap();
        assert!(ensure_inside_moss_home(&home, &ext_moss_link.join("drafts/good.md")).is_err());

        // 4. External ancestor symlink pointing to `home/drafts` is rejected.
        let ext_drafts_link = dir.path().join("link_to_drafts");
        symlink(&drafts, &ext_drafts_link).unwrap();
        assert!(ensure_inside_moss_home(&home, &ext_drafts_link.join("good.md")).is_err());

        // 5. File outside Moss home is rejected.
        let outside = dir.path().join("secret.md");
        std::fs::write(&outside, "secret").unwrap();
        assert!(ensure_inside_moss_home(&home, &outside).is_err());

        // 6. Blocked internal top-level components are rejected.
        for internal in [
            ".claude/settings.local.json",
            ".agents/settings.json",
            "outbox/x.md",
            "inbox/x.md",
            "workers/C01/x.md",
            ".snapshots/x.md",
            "brain.db",
            "brain.db-wal",
            "chat.jsonl",
            "chat.jsonl.1",
            "stop",
            "waiting",
            "input-busy",
            "skills-user/live/SKILL.md",
        ] {
            let p = home.join(internal);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&p, "internal").unwrap();
            assert!(
                ensure_inside_moss_home(&home, &p).is_err(),
                "internal path `{internal}` must be blocked in --from"
            );
        }
    }
}
