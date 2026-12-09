//! Bundled `cc-moss-toolkit` skill lifecycle: `install`, `setup --skills-only`,
//! `doctor`, `--skip skills`, custom skill preservation, and `--uninstall`.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;

use common::bin;

struct TestHome {
    dir: tempfile::TempDir,
    bin_dir: PathBuf,
}

impl TestHome {
    fn new(tools: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        for tool in tools {
            let p = bin_dir.join(tool);
            fs::write(&p, "#!/bin/sh\nexit 0\n").unwrap();
            let mut perms = fs::metadata(&p).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&p, perms).unwrap();
        }
        Self { dir, bin_dir }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn run(&self, args: &[&str]) -> Output {
        let path_env = format!("{}:/usr/bin:/bin", self.bin_dir.display());
        bin()
            .stdin(std::process::Stdio::null())
            .env("HOME", self.dir.path())
            .env("PATH", path_env)
            .env("SHELL", "/bin/zsh")
            .env("CC_MOSS_PLATFORM", "other")
            .env("CC_MOSS_STATE_DIR", self.path("state"))
            .env("CC_MOSS_SKIP_AGENT_AUTH_PROBE", "1")
            .env_remove("STARSHIP_CONFIG")
            .env_remove("STARSHIP_SHELL")
            .env_remove("CC_MOSS_CLAUDE_BIN")
            .env_remove("CC_MOSS_AGY_BIN")
            .args(args)
            .output()
            .expect("run cc-moss")
    }
}

fn assert_ok(out: &Output) -> String {
    assert!(
        out.status.success(),
        "command failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

#[test]
fn install_deploys_toolkit_skill_for_claude_and_agy_and_uninstall_cleans_up() {
    let h = TestHome::new(&["claude", "agy", "tmux", "starship"]);

    assert_ok(&h.run(&["install", "--yes"]));

    let claude_skill = h.path(".claude/skills/cc-moss-toolkit/SKILL.md");
    let agy_skill = h.path(".gemini/skills/cc-moss-toolkit/SKILL.md");
    assert!(claude_skill.exists(), "claude skill missing");
    assert!(agy_skill.exists(), "agy skill missing");
    assert!(read(&claude_skill).contains("cc-moss-managed: cc-moss-toolkit"));
    assert!(read(&claude_skill).contains("cc-moss end <name>"));
    assert_eq!(read(&claude_skill), read(&agy_skill));

    // Doctor reports toolkit skill healthy.
    let doc = assert_ok(&h.run(&["doctor"]));
    assert!(doc.contains("toolkit skill"), "{doc}");
    assert!(doc.contains("cc-moss-toolkit"), "{doc}");

    // Uninstall removes managed skill files and prunes emptied skill directories.
    assert_ok(&h.run(&["install", "--uninstall", "--yes"]));
    assert!(!claude_skill.exists());
    assert!(!agy_skill.exists());
    assert!(!h.path(".claude/skills").exists());
    assert!(!h.path(".gemini/skills").exists());
}

#[test]
fn skip_skills_omits_skill_and_setup_skills_only_refreshes_outdated() {
    let h = TestHome::new(&["claude", "tmux", "starship"]);

    assert_ok(&h.run(&["install", "--yes", "--skip", "skills"]));
    let claude_skill = h.path(".claude/skills/cc-moss-toolkit/SKILL.md");
    assert!(!claude_skill.exists());

    // Simulate an older managed version and verify `setup --skills-only --yes` updates it.
    fs::create_dir_all(claude_skill.parent().unwrap()).unwrap();
    fs::write(
        &claude_skill,
        "---\nname: cc-moss-toolkit\n---\n<!-- cc-moss-managed: cc-moss-toolkit v0.0.1 -->\nold\n",
    )
    .unwrap();

    let doc_before = assert_ok(&h.run(&["doctor"]));
    assert!(doc_before.contains("out of date"), "{doc_before}");

    assert_ok(&h.run(&["setup", "--skills-only", "--yes"]));
    let updated = read(&claude_skill);
    assert!(updated.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))));
    assert!(updated.contains("cc-moss end <name>"));

    // Idempotent second run.
    let again = assert_ok(&h.run(&["setup", "--skills-only", "--yes"]));
    assert!(again.contains("already up to date"), "{again}");
}

#[test]
fn custom_user_skill_is_never_overwritten_or_deleted() {
    let h = TestHome::new(&["claude", "tmux", "starship"]);
    let claude_skill = h.path(".claude/skills/cc-moss-toolkit/SKILL.md");
    fs::create_dir_all(claude_skill.parent().unwrap()).unwrap();
    let custom = "---\nname: cc-moss-toolkit\n---\n# My custom rules\n";
    fs::write(&claude_skill, custom).unwrap();

    let out = assert_ok(&h.run(&["setup", "--skills-only", "--yes"]));
    assert!(out.contains("Kept your own cc-moss-toolkit skill"), "{out}");
    assert_eq!(read(&claude_skill), custom);

    let un = assert_ok(&h.run(&["setup", "--skills-only", "--uninstall", "--yes"]));
    assert!(un.contains("Kept your own cc-moss-toolkit skill"), "{un}");
    assert_eq!(read(&claude_skill), custom);
}
