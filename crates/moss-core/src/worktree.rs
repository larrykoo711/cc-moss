//! Recognising git linked worktrees (`git worktree add`), whose `.git` is a
//! file pointing into the main repository's `.git/worktrees/<name>` (or a bare
//! repository's `<repo>.git/worktrees/<name>`).

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// The worktree's top folder.
    pub root: String,
    /// The main repository it belongs to.
    pub repo: String,
}

/// Lexically collapse `.` and `..` components when a path cannot be canonicalized.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The linked worktree `dir` is in, if any. Main checkouts, submodules and
/// folders outside git are not worktrees.
///
/// On macOS, paths inside TCC-protected user folders (`~/Documents`, `~/Desktop`,
/// `~/Downloads`) are skipped immediately when the process lacks TCC access so a
/// headless `launchd` daemon never deadlocks in kernel `__open()` on `<cwd>/.git`.
pub fn of(dir: &str) -> Option<Worktree> {
    of_with_tcc_guard(dir, &crate::moss::tcc::path_blocked_by_tcc)
}

fn of_with_tcc_guard(dir: &str, is_blocked: &dyn Fn(&Path) -> bool) -> Option<Worktree> {
    if is_blocked(Path::new(dir)) {
        return None;
    }
    let mut current = Path::new(dir);
    loop {
        if is_blocked(current) {
            return None;
        }
        let git = current.join(".git");
        if git.is_dir() {
            return None;
        }
        if git.is_file() {
            let text = std::fs::read_to_string(&git).ok()?;
            let raw_gitdir = text.lines().next()?.strip_prefix("gitdir:")?.trim();
            if raw_gitdir.is_empty() {
                return None;
            }
            let gitdir_path = {
                let p = Path::new(raw_gitdir);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    current.join(p)
                }
            };
            let lexical = normalize_lexical(&gitdir_path);
            let resolved = if lexical
                .components()
                .any(|c| matches!(c, Component::ParentDir))
                && !is_blocked(&gitdir_path)
            {
                std::fs::canonicalize(&gitdir_path).unwrap_or(lexical)
            } else {
                lexical
            };
            let resolved_str = resolved.to_string_lossy().replace('\\', "/");

            let repo = if let Some((main_repo, _)) = resolved_str.rsplit_once("/.git/worktrees/") {
                main_repo.to_string()
            } else if let Some((bare_repo, _)) = resolved_str.rsplit_once("/worktrees/") {
                let bare_path = Path::new(bare_repo);
                if bare_repo.ends_with(".git") || bare_path.join("HEAD").is_file() {
                    bare_repo.to_string()
                } else {
                    return None;
                }
            } else {
                return None;
            };
            return Some(Worktree {
                root: current.to_string_lossy().into_owned(),
                repo,
            });
        }
        current = current.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_absolute_relative_and_bare_repo_worktrees() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();

        // 1. Standard repo with relative `gitdir:` inside `.worktrees/feat`.
        let main_repo = root.join("my-project");
        let wt_gitdir = main_repo.join(".git/worktrees/feat");
        let wt_dir = main_repo.join(".worktrees/feat");
        std::fs::create_dir_all(&wt_gitdir).unwrap();
        std::fs::create_dir_all(wt_dir.join("src")).unwrap();
        std::fs::write(wt_dir.join(".git"), "gitdir: ../../.git/worktrees/feat\n").unwrap();

        let wt = of(&wt_dir.join("src").to_string_lossy()).expect("relative worktree");
        assert_eq!(wt.root, wt_dir.to_string_lossy());
        assert_eq!(wt.repo, main_repo.to_string_lossy());

        // Main checkout itself is NOT a linked worktree.
        assert!(of(&main_repo.to_string_lossy()).is_none());

        // 2. Bare repo (`repo.git/worktrees/bugfix`) with absolute `gitdir:`.
        let bare_repo = root.join("service.git");
        let bare_wt_gitdir = bare_repo.join("worktrees/bugfix");
        let bare_wt_dir = root.join("service-bugfix");
        std::fs::create_dir_all(&bare_wt_gitdir).unwrap();
        std::fs::write(bare_repo.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(&bare_wt_dir).unwrap();
        std::fs::write(
            bare_wt_dir.join(".git"),
            format!("gitdir: {}\n", bare_wt_gitdir.display()),
        )
        .unwrap();

        let bare_wt = of(&bare_wt_dir.to_string_lossy()).expect("bare worktree");
        assert_eq!(bare_wt.root, bare_wt_dir.to_string_lossy());
        assert_eq!(bare_wt.repo, bare_repo.to_string_lossy());

        // 3. Submodule (`.git/modules/sub`) is NOT a worktree.
        let sub_dir = main_repo.join("vendor/sub");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::write(sub_dir.join(".git"), "gitdir: ../../.git/modules/sub\n").unwrap();
        assert!(of(&sub_dir.to_string_lossy()).is_none());
    }

    #[test]
    fn skips_tcc_blocked_documents_worktree_without_opening_git() {
        let dir = tempfile::tempdir().unwrap();
        let fake_home = std::fs::canonicalize(dir.path()).unwrap();
        let main_repo = fake_home.join("Documents/acme");
        let wt_gitdir = main_repo.join(".git/worktrees/feat");
        let wt_dir = main_repo.join(".worktrees/feat");
        std::fs::create_dir_all(&wt_gitdir).unwrap();
        std::fs::create_dir_all(&wt_dir).unwrap();
        std::fs::write(wt_dir.join(".git"), "gitdir: ../../.git/worktrees/feat\n").unwrap();

        let blocked = of_with_tcc_guard(&wt_dir.to_string_lossy(), &|p| {
            crate::moss::tcc::should_skip_tcc_path(p, Some(&fake_home), Some(false))
        });
        assert!(
            blocked.is_none(),
            "worktree::of must skip ~/Documents paths when TCC is denied"
        );

        let allowed = of_with_tcc_guard(&wt_dir.to_string_lossy(), &|p| {
            crate::moss::tcc::should_skip_tcc_path(p, Some(&fake_home), Some(true))
        });
        let wt = allowed.expect("worktree::of should resolve normally when TCC is allowed");
        assert_eq!(wt.root, wt_dir.to_string_lossy());
        assert_eq!(wt.repo, main_repo.to_string_lossy());
    }
}
