//! Bundled global skills (`cc-moss-toolkit`, `cc-moss-watchdog`) lifecycle:
//! `install`, `setup --skills-only`, `setup --reconcile`, `doctor`, `--skip skills`,
//! per-skill custom (`foreign`) preservation, and `--uninstall`.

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
        self.run_with_env(args, &[])
    }

    fn run_with_env(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
        let path_env = format!("{}:/usr/bin:/bin", self.bin_dir.display());
        let mut cmd = bin();
        cmd.stdin(std::process::Stdio::null())
            .env("HOME", self.dir.path())
            .env("PATH", path_env)
            .env("SHELL", "/bin/zsh")
            .env("CC_MOSS_PLATFORM", "other")
            .env("CC_MOSS_STATE_DIR", self.path("state"))
            .env("CC_MOSS_SKIP_AGENT_AUTH_PROBE", "1")
            .env_remove("STARSHIP_CONFIG")
            .env_remove("STARSHIP_SHELL");
        if self.bin_dir.join("claude").exists() {
            cmd.env_remove("CC_MOSS_CLAUDE_BIN");
        }
        if self.bin_dir.join("agy").exists() {
            cmd.env_remove("CC_MOSS_AGY_BIN");
        }
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.args(args).output().expect("run cc-moss")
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
    let claude_wd = h.path(".claude/skills/cc-moss-watchdog/SKILL.md");
    let agy_wd = h.path(".gemini/skills/cc-moss-watchdog/SKILL.md");
    assert!(claude_skill.exists(), "claude toolkit skill missing");
    assert!(agy_skill.exists(), "agy toolkit skill missing");
    assert!(claude_wd.exists(), "claude watchdog skill missing");
    assert!(agy_wd.exists(), "agy watchdog skill missing");
    assert!(read(&claude_skill).contains("cc-moss-managed: cc-moss-toolkit"));
    assert!(read(&claude_skill).contains("cc-moss end <name>"));
    assert!(read(&claude_skill).contains("cc-moss watch"));
    assert_eq!(read(&claude_skill), read(&agy_skill));
    assert!(read(&claude_wd).contains("cc-moss-managed: cc-moss-watchdog"));
    assert!(read(&claude_wd).contains("cc-moss watch heartbeat"));
    assert_eq!(read(&claude_wd), read(&agy_wd));

    // Doctor reports bundled skills healthy.
    let doc = assert_ok(&h.run(&["doctor"]));
    assert!(doc.contains("toolkit skill"), "{doc}");
    assert!(doc.contains("cc-moss-toolkit"), "{doc}");
    assert!(doc.contains("cc-moss-watchdog"), "{doc}");

    // Uninstall removes managed skill files and prunes emptied skill directories.
    assert_ok(&h.run(&["install", "--uninstall", "--yes"]));
    assert!(!claude_skill.exists());
    assert!(!agy_skill.exists());
    assert!(!claude_wd.exists());
    assert!(!agy_wd.exists());
    assert!(!h.path(".claude/skills").exists());
    assert!(!h.path(".gemini/skills").exists());
}

#[test]
fn skip_skills_omits_skill_and_setup_skills_only_refreshes_outdated() {
    let h = TestHome::new(&["claude", "tmux", "starship"]);

    assert_ok(&h.run(&["install", "--yes", "--skip", "skills"]));
    let claude_skill = h.path(".claude/skills/cc-moss-toolkit/SKILL.md");
    let claude_wd = h.path(".claude/skills/cc-moss-watchdog/SKILL.md");
    assert!(!claude_skill.exists());
    assert!(!claude_wd.exists());

    // Simulate an older managed version and verify `setup --skills-only --yes` updates both.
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
    let updated_wd = read(&claude_wd);
    assert!(updated_wd.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))));
    assert!(updated_wd.contains("cc-moss-managed: cc-moss-watchdog"));

    // Idempotent second run.
    let again = assert_ok(&h.run(&["setup", "--skills-only", "--yes"]));
    assert!(again.contains("already up to date"), "{again}");
}

#[test]
fn custom_user_skill_is_never_overwritten_or_deleted() {
    let h = TestHome::new(&["claude", "tmux", "starship"]);
    let claude_skill = h.path(".claude/skills/cc-moss-toolkit/SKILL.md");
    let claude_wd = h.path(".claude/skills/cc-moss-watchdog/SKILL.md");
    fs::create_dir_all(claude_skill.parent().unwrap()).unwrap();
    let custom = "---\nname: cc-moss-toolkit\n---\n# My custom rules\n";
    fs::write(&claude_skill, custom).unwrap();

    // Preserves custom cc-moss-toolkit while still installing managed cc-moss-watchdog.
    let out = assert_ok(&h.run(&["setup", "--skills-only", "--yes"]));
    assert!(out.contains("Kept your own cc-moss-toolkit skill"), "{out}");
    assert_eq!(read(&claude_skill), custom);
    assert!(claude_wd.exists());
    assert!(read(&claude_wd).contains("cc-moss-managed: cc-moss-watchdog"));

    // Uninstall removes managed cc-moss-watchdog and keeps custom cc-moss-toolkit untouched.
    let un = assert_ok(&h.run(&["setup", "--skills-only", "--uninstall", "--yes"]));
    assert!(un.contains("Kept your own cc-moss-toolkit skill"), "{un}");
    assert_eq!(read(&claude_skill), custom);
    assert!(!claude_wd.exists());

    // Per-skill foreign protection in reverse: custom cc-moss-watchdog is preserved while
    // managed cc-moss-toolkit installs and removes cleanly.
    fs::remove_file(&claude_skill).unwrap();
    fs::create_dir_all(claude_wd.parent().unwrap()).unwrap();
    let custom_wd = "---\nname: cc-moss-watchdog\n---\n# Custom watchdog policy\n";
    fs::write(&claude_wd, custom_wd).unwrap();

    let out_wd = assert_ok(&h.run(&["setup", "--skills-only", "--yes"]));
    assert!(
        out_wd.contains("Kept your own cc-moss-watchdog skill"),
        "{out_wd}"
    );
    assert_eq!(read(&claude_wd), custom_wd);
    assert!(claude_skill.exists());
    assert!(read(&claude_skill).contains("cc-moss-managed: cc-moss-toolkit"));

    let un_wd = assert_ok(&h.run(&["setup", "--skills-only", "--uninstall", "--yes"]));
    assert!(
        un_wd.contains("Kept your own cc-moss-watchdog skill"),
        "{un_wd}"
    );
    assert_eq!(read(&claude_wd), custom_wd);
    assert!(!claude_skill.exists());
}

#[test]
fn skill_subcommands_five_state_lifecycle_and_json_contract() {
    let h = TestHome::new(&["claude", "tmux", "starship"]);
    let expected_ver = env!("CARGO_PKG_VERSION");
    let claude_skill = h.path(".claude/skills/cc-moss-toolkit/SKILL.md");
    let claude_wd = h.path(".claude/skills/cc-moss-watchdog/SKILL.md");
    let claude_dev = h.path(".claude/skills/cc-moss-device/SKILL.md");
    let agy_dir = h.path(".gemini");

    // 1. Initial status: claude=missing, agy=unsupported for all 3 bundled skills.
    let status_out = assert_ok(&h.run(&["skill", "status", "--json"]));
    let status: serde_json::Value = serde_json::from_str(&status_out).unwrap();
    assert_eq!(status["schema"], 1);
    assert_eq!(status["name"], "cc-moss-toolkit");
    assert_eq!(status["expected_version"], expected_ver);
    assert_eq!(status["healthy"], false);
    assert_eq!(status["needs_update"], true);
    let targets = status["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 6);
    assert_eq!(targets[0]["skill"], "cc-moss-toolkit");
    assert_eq!(targets[0]["agent"], "claude");
    assert_eq!(targets[0]["state"], "missing");
    assert!(targets[0]["installed_version"].is_null());
    assert_eq!(targets[1]["skill"], "cc-moss-toolkit");
    assert_eq!(targets[1]["agent"], "agy");
    assert_eq!(targets[1]["state"], "unsupported");
    assert!(targets[1]["installed_version"].is_null());
    assert_eq!(targets[2]["skill"], "cc-moss-watchdog");
    assert_eq!(targets[2]["agent"], "claude");
    assert_eq!(targets[2]["state"], "missing");
    assert_eq!(targets[3]["skill"], "cc-moss-watchdog");
    assert_eq!(targets[3]["agent"], "agy");
    assert_eq!(targets[3]["state"], "unsupported");
    assert_eq!(targets[4]["skill"], "cc-moss-device");
    assert_eq!(targets[4]["agent"], "claude");
    assert_eq!(targets[4]["state"], "missing");
    assert_eq!(targets[5]["skill"], "cc-moss-device");
    assert_eq!(targets[5]["agent"], "agy");
    assert_eq!(targets[5]["state"], "unsupported");
    let skills_arr = status["skills"].as_array().unwrap();
    assert_eq!(skills_arr.len(), 3);
    assert_eq!(skills_arr[0]["name"], "cc-moss-toolkit");
    assert_eq!(skills_arr[1]["name"], "cc-moss-watchdog");
    assert_eq!(skills_arr[2]["name"], "cc-moss-device");

    // `--agent claude` filters to claude only (all 3 bundled skills).
    let status_c: serde_json::Value = serde_json::from_str(&assert_ok(
        &h.run(&["skill", "status", "--agent", "claude", "--json"]),
    ))
    .unwrap();
    assert_eq!(status_c["targets"].as_array().unwrap().len(), 3);
    assert_eq!(status_c["targets"][0]["skill"], "cc-moss-toolkit");
    assert_eq!(status_c["targets"][0]["agent"], "claude");
    assert_eq!(status_c["targets"][1]["skill"], "cc-moss-watchdog");
    assert_eq!(status_c["targets"][1]["agent"], "claude");
    assert_eq!(status_c["targets"][2]["skill"], "cc-moss-device");
    assert_eq!(status_c["targets"][2]["agent"], "claude");

    // 2. `skill setup --json` without --yes or --dry-run must fail without writing.
    let bad_setup = h.run(&["skill", "setup", "--json"]);
    assert!(!bad_setup.status.success());
    assert!(
        String::from_utf8_lossy(&bad_setup.stderr).contains("--yes"),
        "expected --yes hint: {}",
        String::from_utf8_lossy(&bad_setup.stderr)
    );
    assert!(!claude_skill.exists());
    assert!(!claude_wd.exists());

    // 3. `skill setup --dry-run --json` reports planned changes for all 3 skills, writes nothing.
    let dry_out = assert_ok(&h.run(&["skill", "setup", "--dry-run", "--json"]));
    let dry: serde_json::Value = serde_json::from_str(&dry_out).unwrap();
    assert_eq!(dry["schema"], 1);
    assert_eq!(dry["action"], "setup");
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["applied"], false);
    assert_eq!(dry["changed_paths"].as_array().unwrap().len(), 3);
    assert_eq!(dry["targets"][0]["state"], "missing");
    assert_eq!(dry["targets"][2]["state"], "missing");
    assert_eq!(dry["targets"][4]["state"], "missing");
    assert!(!claude_skill.exists());
    assert!(!claude_wd.exists());
    assert!(!claude_dev.exists());

    // 4. `skill setup --yes --json` writes all 3 SKILL.md files for claude only, leaves agy unsupported.
    let setup_out = assert_ok(&h.run(&["skill", "setup", "--yes", "--json"]));
    let setup: serde_json::Value = serde_json::from_str(&setup_out).unwrap();
    assert_eq!(setup["schema"], 1);
    assert_eq!(setup["action"], "setup");
    assert_eq!(setup["dry_run"], false);
    assert_eq!(setup["applied"], true);
    assert_eq!(setup["changed_paths"].as_array().unwrap().len(), 3);
    assert_eq!(setup["kept_foreign"].as_array().unwrap().len(), 0);
    assert_eq!(setup["targets"][0]["agent"], "claude");
    assert_eq!(setup["targets"][0]["state"], "current");
    assert_eq!(setup["targets"][0]["installed_version"], expected_ver);
    assert_eq!(setup["targets"][1]["agent"], "agy");
    assert_eq!(setup["targets"][1]["state"], "unsupported");
    assert_eq!(setup["targets"][2]["skill"], "cc-moss-watchdog");
    assert_eq!(setup["targets"][2]["agent"], "claude");
    assert_eq!(setup["targets"][2]["state"], "current");
    assert_eq!(setup["targets"][2]["installed_version"], expected_ver);
    assert_eq!(setup["targets"][3]["agent"], "agy");
    assert_eq!(setup["targets"][3]["state"], "unsupported");
    assert_eq!(setup["targets"][4]["skill"], "cc-moss-device");
    assert_eq!(setup["targets"][4]["agent"], "claude");
    assert_eq!(setup["targets"][4]["state"], "current");
    assert_eq!(setup["targets"][4]["installed_version"], expected_ver);
    assert_eq!(setup["targets"][5]["agent"], "agy");
    assert_eq!(setup["targets"][5]["state"], "unsupported");
    assert!(claude_skill.exists());
    assert!(claude_wd.exists());
    assert!(claude_dev.exists());
    assert!(
        !agy_dir.exists(),
        "must not create .gemini for unsupported agy"
    );

    let installed_text = read(&claude_skill);
    assert!(installed_text.lines().count() <= 42);
    assert!(installed_text.contains("cc-moss skill show"));
    let installed_wd = read(&claude_wd);
    assert!(installed_wd.lines().count() <= 70);
    assert!(installed_wd.contains("cc-moss skill show watchdog"));
    let installed_dev = read(&claude_dev);
    assert!(installed_dev.lines().count() <= 70);
    assert!(installed_dev.contains("cc-moss skill show device"));

    // Verify `skill show device --json` returns embedded cc-moss-device manual.
    let show_dev: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "show", "device", "--json"]))).unwrap();
    assert_eq!(show_dev["name"], "cc-moss-device");
    assert_eq!(show_dev["version"], expected_ver);
    assert!(show_dev["content"]
        .as_str()
        .unwrap()
        .contains("cc-moss Device Manual"));

    // 5. `skill show` (text and JSON) returns embedded complete manual with current version.
    let show_text = assert_ok(&h.run(&["skill", "show"]));
    assert!(
        show_text.contains(&format!("(v{expected_ver})")),
        "{show_text}"
    );
    assert!(show_text.contains("cc-moss wait"), "{show_text}");
    assert!(show_text.contains("cc-moss whoami"), "{show_text}");
    assert!(show_text.contains("cc-moss events --follow"), "{show_text}");
    assert!(!show_text.contains("{{VERSION}}"), "{show_text}");

    let show_json_out = assert_ok(&h.run(&["skill", "show", "--json"]));
    let show_json: serde_json::Value = serde_json::from_str(&show_json_out).unwrap();
    assert_eq!(show_json["schema"], 1);
    assert_eq!(show_json["name"], "cc-moss-toolkit");
    assert_eq!(show_json["version"], expected_ver);
    assert_eq!(show_json["content"], show_text);

    // 6. Simulate older managed version -> status reports `outdated` with installed_version.
    fs::write(
        &claude_skill,
        "---\nname: cc-moss-toolkit\n---\n<!-- cc-moss-managed: cc-moss-toolkit v0.1.0 -->\nold\n",
    )
    .unwrap();
    let st_old: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
    assert_eq!(st_old["healthy"], false);
    assert_eq!(st_old["needs_update"], true);
    assert_eq!(st_old["targets"][0]["state"], "outdated");
    assert_eq!(st_old["targets"][0]["installed_version"], "0.1.0");

    // Re-running `skill setup --yes --json` updates the strictly managed file
    // atomically back to current without piling up `.cc-moss-*.bak` backups.
    let upd: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"]))).unwrap();
    assert_eq!(upd["applied"], true);
    assert_eq!(upd["targets"][0]["state"], "current");
    let bak_files: Vec<_> = fs::read_dir(claude_skill.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
        .collect();
    assert!(
        bak_files.is_empty(),
        "managed SKILL.md upgrade must not leave .bak files behind: {bak_files:?}"
    );

    // 7. `skill remove`: requires --yes or --dry-run with --json; removes managed file.
    assert!(!h.run(&["skill", "remove", "--json"]).status.success());
    let rm_dry: serde_json::Value = serde_json::from_str(&assert_ok(&h.run(&[
        "skill",
        "remove",
        "--dry-run",
        "--json",
    ])))
    .unwrap();
    assert_eq!(rm_dry["action"], "remove");
    assert_eq!(rm_dry["dry_run"], true);
    assert_eq!(rm_dry["applied"], false);
    assert!(claude_skill.exists());

    let rm: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "remove", "--yes", "--json"]))).unwrap();
    assert_eq!(rm["action"], "remove");
    assert_eq!(rm["applied"], true);
    assert_eq!(rm["targets"][0]["state"], "missing");
    assert_eq!(rm["targets"][2]["state"], "missing");
    assert!(!claude_skill.exists());
    assert!(!claude_wd.exists());

    // On a clean install (no `.bak` left over), `skill remove` also prunes emptied skill dirs.
    let h_clean = TestHome::new(&["claude", "tmux", "starship"]);
    assert_ok(&h_clean.run(&["skill", "setup", "--yes", "--json"]));
    assert_ok(&h_clean.run(&["skill", "remove", "--yes", "--json"]));
    assert!(!h_clean.path(".claude/skills").exists());
}

#[test]
fn skill_preserves_foreign_and_blocks_worker_subtask_writes() {
    let h = TestHome::new(&["claude", "agy", "tmux", "starship"]);
    let claude_skill = h.path(".claude/skills/cc-moss-toolkit/SKILL.md");
    let agy_skill = h.path(".gemini/skills/cc-moss-toolkit/SKILL.md");
    let claude_wd = h.path(".claude/skills/cc-moss-watchdog/SKILL.md");
    let agy_wd = h.path(".gemini/skills/cc-moss-watchdog/SKILL.md");
    fs::create_dir_all(claude_skill.parent().unwrap()).unwrap();
    let foreign_body = "---\nname: cc-moss-toolkit\n---\n# User owned custom skill\n";
    fs::write(&claude_skill, foreign_body).unwrap();
    fs::create_dir_all(agy_wd.parent().unwrap()).unwrap();
    let foreign_wd_body = "---\nname: cc-moss-watchdog\n---\n# User owned custom watchdog\n";
    fs::write(&agy_wd, foreign_wd_body).unwrap();

    // Status reports claude/toolkit=foreign, agy/toolkit=missing, claude/watchdog=missing, agy/watchdog=foreign.
    let st: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
    assert_eq!(st["targets"][0]["state"], "foreign");
    assert!(st["targets"][0]["installed_version"].is_null());
    assert_eq!(st["targets"][1]["state"], "missing");
    assert_eq!(st["targets"][2]["state"], "missing");
    assert_eq!(st["targets"][3]["state"], "foreign");
    assert!(st["targets"][3]["installed_version"].is_null());

    // Setup installs missing managed skills (agy/toolkit + claude/watchdog + claude/agy device) and preserves both foreign files untouched.
    let setup: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"]))).unwrap();
    assert_eq!(setup["applied"], true);
    assert_eq!(setup["kept_foreign"].as_array().unwrap().len(), 2);
    assert_eq!(setup["changed_paths"].as_array().unwrap().len(), 4);
    assert_eq!(read(&claude_skill), foreign_body);
    assert_eq!(read(&agy_wd), foreign_wd_body);
    assert!(agy_skill.exists());
    assert!(claude_wd.exists());
    assert_eq!(setup["targets"][0]["state"], "foreign");
    assert_eq!(setup["targets"][1]["state"], "current");
    assert_eq!(setup["targets"][2]["state"], "current");
    assert_eq!(setup["targets"][3]["state"], "foreign");

    // Plane B channel worker and read-only subtask are blocked from setup/remove
    // (including `setup --skills-only`), while read-only status/show remain allowed.
    for role in ["moss-worker", "moss-subtask"] {
        let env = [("CC_MOSS_ROLE", role)];
        let deny_setup = h.run_with_env(&["skill", "setup", "--yes", "--json"], &env);
        assert!(
            !deny_setup.status.success(),
            "role `{role}` must be denied `skill setup`"
        );
        let deny_rm = h.run_with_env(&["skill", "remove", "--yes", "--json"], &env);
        assert!(
            !deny_rm.status.success(),
            "role `{role}` must be denied `skill remove`"
        );
        let deny_setup_skills_only = h.run_with_env(&["setup", "--skills-only", "--yes"], &env);
        assert!(
            !deny_setup_skills_only.status.success(),
            "role `{role}` must be denied `setup --skills-only --yes`"
        );
        let deny_setup_skills_rm =
            h.run_with_env(&["setup", "--skills-only", "--uninstall", "--yes"], &env);
        assert!(
            !deny_setup_skills_rm.status.success(),
            "role `{role}` must be denied `setup --skills-only --uninstall --yes`"
        );
        assert!(
            agy_skill.exists(),
            "denied `{role}` must not delete agy skill"
        );
        assert!(
            claude_wd.exists(),
            "denied `{role}` must not delete claude watchdog skill"
        );
        assert_eq!(read(&claude_skill), foreign_body);
        assert_eq!(read(&agy_wd), foreign_wd_body);
        assert_ok(&h.run_with_env(&["skill", "status", "--json"], &env));
        assert_ok(&h.run_with_env(&["skill", "show", "--json"], &env));
    }

    // Remove deletes managed files only and keeps both foreign files intact.
    let rm: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "remove", "--yes", "--json"]))).unwrap();
    assert_eq!(rm["applied"], true);
    assert_eq!(rm["kept_foreign"].as_array().unwrap().len(), 2);
    assert_eq!(read(&claude_skill), foreign_body);
    assert_eq!(read(&agy_wd), foreign_wd_body);
    assert!(!agy_skill.exists());
    assert!(!claude_wd.exists());
}

#[test]
fn doctor_json_exposes_five_state_toolkit_skill_and_help_distinguishes_moss_skill() {
    let h = TestHome::new(&["claude", "tmux", "starship"]);
    let expected_ver = env!("CARGO_PKG_VERSION");

    // `doctor --json` exposes `toolkit_skill` with five-state targets (even when overall doctor is not ok).
    let out = h.run(&["doctor", "--json"]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid doctor json");
    assert_eq!(doc["schema"], 1);
    assert!(doc.get("checks").is_some());
    assert!(doc.get("agy").is_some());
    assert!(doc.get("sandbox").is_some());
    assert_eq!(doc["toolkit_skill"]["name"], "cc-moss-toolkit");
    assert_eq!(doc["toolkit_skill"]["expected_version"], expected_ver);
    let targets = doc["toolkit_skill"]["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0]["agent"], "claude");
    assert_eq!(targets[0]["state"], "missing");
    assert_eq!(targets[1]["agent"], "agy");
    assert_eq!(targets[1]["state"], "unsupported");
    let bundled = doc["bundled_skills"].as_array().unwrap();
    assert_eq!(bundled.len(), 3);
    assert_eq!(bundled[0]["name"], "cc-moss-toolkit");
    assert_eq!(bundled[1]["name"], "cc-moss-watchdog");
    assert_eq!(bundled[2]["name"], "cc-moss-device");
    assert_eq!(bundled[1]["targets"][0]["agent"], "claude");
    assert_eq!(bundled[1]["targets"][0]["state"], "missing");
    assert_eq!(bundled[2]["targets"][0]["agent"], "claude");
    assert_eq!(bundled[2]["targets"][0]["state"], "missing");

    // After installing, `doctor --json` reflects `current` for claude across both bundled skills.
    assert_ok(&h.run(&["skill", "setup", "--yes", "--json"]));
    let out2 = h.run(&["doctor", "--json"]);
    let doc2: serde_json::Value = serde_json::from_slice(&out2.stdout).expect("valid doctor json");
    assert_eq!(doc2["toolkit_skill"]["targets"][0]["state"], "current");
    assert_eq!(
        doc2["toolkit_skill"]["targets"][0]["installed_version"],
        expected_ver
    );
    assert_eq!(doc2["bundled_skills"][1]["targets"][0]["state"], "current");
    assert_eq!(
        doc2["bundled_skills"][1]["targets"][0]["installed_version"],
        expected_ver
    );

    // English and Chinese `--help` clearly distinguish `cc-moss skill` vs `cc-moss moss skill`.
    for lang in ["en", "zh"] {
        let top_help = assert_ok(&h.run_with_env(&["skill", "--help"], &[("CC_MOSS_LANG", lang)]));
        assert!(
            top_help.contains("cc-moss moss skill"),
            "lang={lang} `skill --help` should distinguish moss skill:\n{top_help}"
        );
        let moss_help =
            assert_ok(&h.run_with_env(&["moss", "skill", "--help"], &[("CC_MOSS_LANG", lang)]));
        assert!(
            moss_help.contains("cc-moss skill"),
            "lang={lang} `moss skill --help` should distinguish top-level skill:\n{moss_help}"
        );
    }
}

#[test]
fn skill_protects_leaf_symlinks_dir_escapes_dangling_links_and_dedups_shared_dir() {
    use std::os::unix::fs::symlink;

    // 1. Leaf `SKILL.md` symlink pointing outside (even WITH a managed header) must be
    //    classified `foreign` and never overwritten, backed up, or deleted.
    {
        let h = TestHome::new(&["claude", "tmux", "starship"]);
        let outside = tempfile::tempdir().unwrap();
        let ext_file = outside.path().join("external-managed.md");
        let ext_body = "---\nname: cc-moss-toolkit\n---\n\
            <!-- cc-moss-managed: cc-moss-toolkit v0.0.1 -->\nEXTERNAL_MANAGED_SENTINEL\n";
        fs::write(&ext_file, ext_body).unwrap();

        let skill_dir = h.path(".claude/skills/cc-moss-toolkit");
        fs::create_dir_all(&skill_dir).unwrap();
        let skill_link = skill_dir.join("SKILL.md");
        symlink(&ext_file, &skill_link).unwrap();

        let st: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
        assert_eq!(st["targets"][0]["state"], "foreign");
        assert!(st["targets"][0]["installed_version"].is_null());
        // Sibling `cc-moss-watchdog` and `cc-moss-device` are still missing on claude -> needs_update is true.
        assert_eq!(st["targets"][2]["state"], "missing");
        assert_eq!(st["targets"][4]["state"], "missing");
        assert_eq!(st["needs_update"], true);

        // Setup installs only `cc-moss-watchdog` + `cc-moss-device` and keeps symlinked `cc-moss-toolkit` untouched.
        let setup: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"])))
                .unwrap();
        assert_eq!(setup["applied"], true);
        let setup_paths: Vec<&str> = setup["changed_paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(setup_paths.len(), 2);
        assert!(setup_paths
            .iter()
            .any(|p| p.ends_with("cc-moss-watchdog/SKILL.md")));
        assert!(setup_paths
            .iter()
            .any(|p| p.ends_with("cc-moss-device/SKILL.md")));
        assert_eq!(setup["kept_foreign"].as_array().unwrap().len(), 1);
        assert_eq!(read(&ext_file), ext_body);
        assert!(fs::symlink_metadata(&skill_link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_link(&skill_link).unwrap(), ext_file);

        let setup_cmd = assert_ok(&h.run(&["setup", "--skills-only", "--yes"]));
        assert!(
            setup_cmd.contains("Kept your own cc-moss-toolkit skill"),
            "{setup_cmd}"
        );
        assert_eq!(read(&ext_file), ext_body);

        // Remove deletes only managed `cc-moss-watchdog` + `cc-moss-device` and keeps symlinked `cc-moss-toolkit` untouched.
        let rm: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "remove", "--yes", "--json"])))
                .unwrap();
        assert_eq!(rm["applied"], true);
        assert_eq!(rm["changed_paths"].as_array().unwrap().len(), 2);
        assert_eq!(rm["kept_foreign"].as_array().unwrap().len(), 1);
        assert_eq!(read(&ext_file), ext_body);
        assert!(fs::symlink_metadata(&skill_link)
            .unwrap()
            .file_type()
            .is_symlink());

        assert_ok(&h.run(&["setup", "--skills-only", "--uninstall", "--yes"]));
        assert_eq!(read(&ext_file), ext_body);
        assert_eq!(
            fs::read_dir(outside.path()).unwrap().count(),
            1,
            "must not create backup or extra files in external target dir"
        );
    }

    // 2. Directory symlink escape (`cc-moss-toolkit -> /outside/cc-moss-toolkit`) must be
    //    classified `foreign` and never write, delete, or prune the external directory.
    {
        let h = TestHome::new(&["claude", "tmux", "starship"]);
        let outside = tempfile::tempdir().unwrap();
        let ext_dir = outside.path().join("cc-moss-toolkit");
        fs::create_dir_all(&ext_dir).unwrap();
        let ext_file = ext_dir.join("SKILL.md");
        let ext_body = "---\nname: cc-moss-toolkit\n---\n\
            <!-- cc-moss-managed: cc-moss-toolkit v0.0.1 -->\nEXT_DIR_SENTINEL\n";
        fs::write(&ext_file, ext_body).unwrap();

        let skills_root = h.path(".claude/skills");
        fs::create_dir_all(&skills_root).unwrap();
        let dir_link = skills_root.join("cc-moss-toolkit");
        symlink(&ext_dir, &dir_link).unwrap();

        let st: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
        assert_eq!(st["targets"][0]["state"], "foreign");
        assert!(st["targets"][0]["installed_version"].is_null());

        let setup: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"])))
                .unwrap();
        assert_eq!(setup["applied"], true);
        let setup_paths: Vec<&str> = setup["changed_paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(setup_paths.len(), 2);
        assert!(setup_paths
            .iter()
            .any(|p| p.ends_with("cc-moss-watchdog/SKILL.md")));
        assert!(setup_paths
            .iter()
            .any(|p| p.ends_with("cc-moss-device/SKILL.md")));
        assert_eq!(read(&ext_file), ext_body);

        let rm: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "remove", "--yes", "--json"])))
                .unwrap();
        assert_eq!(rm["applied"], true);
        assert_eq!(rm["changed_paths"].as_array().unwrap().len(), 2);
        assert_eq!(read(&ext_file), ext_body);
        assert!(ext_dir.exists(), "external dir must never be pruned");
        assert!(fs::symlink_metadata(&dir_link)
            .unwrap()
            .file_type()
            .is_symlink());
    }

    // 3. Dangling dotfiles symlinks (both leaf `SKILL.md` and skill dir) must be
    //    classified `foreign` (never `missing`) and preserved untouched across all bundled skills.
    {
        let h = TestHome::new(&["claude", "agy", "tmux", "starship"]);
        let claude_dir = h.path(".claude/skills/cc-moss-toolkit");
        fs::create_dir_all(&claude_dir).unwrap();
        let dangling_leaf = claude_dir.join("SKILL.md");
        let dangling_leaf_target = PathBuf::from("/nonexistent/dotfiles/cc-moss-toolkit/SKILL.md");
        symlink(&dangling_leaf_target, &dangling_leaf).unwrap();

        let claude_wd_dir = h.path(".claude/skills/cc-moss-watchdog");
        fs::create_dir_all(&claude_wd_dir).unwrap();
        let dangling_wd_leaf = claude_wd_dir.join("SKILL.md");
        let dangling_wd_target = PathBuf::from("/nonexistent/dotfiles/cc-moss-watchdog/SKILL.md");
        symlink(&dangling_wd_target, &dangling_wd_leaf).unwrap();

        let claude_dev_dir = h.path(".claude/skills/cc-moss-device");
        fs::create_dir_all(&claude_dev_dir).unwrap();
        let dangling_dev_leaf = claude_dev_dir.join("SKILL.md");
        let dangling_dev_target = PathBuf::from("/nonexistent/dotfiles/cc-moss-device/SKILL.md");
        symlink(&dangling_dev_target, &dangling_dev_leaf).unwrap();

        let agy_skills = h.path(".gemini/skills");
        fs::create_dir_all(&agy_skills).unwrap();
        let dangling_dir = agy_skills.join("cc-moss-toolkit");
        let dangling_dir_target = PathBuf::from("/nonexistent/dotfiles/cc-moss-toolkit");
        symlink(&dangling_dir_target, &dangling_dir).unwrap();
        let dangling_wd_dir = agy_skills.join("cc-moss-watchdog");
        let dangling_wd_dir_target = PathBuf::from("/nonexistent/dotfiles/cc-moss-watchdog");
        symlink(&dangling_wd_dir_target, &dangling_wd_dir).unwrap();
        let dangling_dev_dir = agy_skills.join("cc-moss-device");
        let dangling_dev_dir_target = PathBuf::from("/nonexistent/dotfiles/cc-moss-device");
        symlink(&dangling_dev_dir_target, &dangling_dev_dir).unwrap();

        let st: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
        assert_eq!(st["targets"][0]["state"], "foreign");
        assert_eq!(st["targets"][1]["state"], "foreign");
        assert_eq!(st["targets"][2]["state"], "foreign");
        assert_eq!(st["targets"][3]["state"], "foreign");
        assert_eq!(st["targets"][4]["state"], "foreign");
        assert_eq!(st["targets"][5]["state"], "foreign");
        assert_eq!(st["needs_update"], false);

        let setup: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"])))
                .unwrap();
        assert_eq!(setup["applied"], false);
        assert!(setup["changed_paths"].as_array().unwrap().is_empty());
        assert_eq!(setup["kept_foreign"].as_array().unwrap().len(), 6);
        assert_eq!(fs::read_link(&dangling_leaf).unwrap(), dangling_leaf_target);
        assert_eq!(fs::read_link(&dangling_dir).unwrap(), dangling_dir_target);
        assert_eq!(
            fs::read_link(&dangling_wd_leaf).unwrap(),
            dangling_wd_target
        );
        assert_eq!(
            fs::read_link(&dangling_wd_dir).unwrap(),
            dangling_wd_dir_target
        );
        assert_eq!(
            fs::read_link(&dangling_dev_leaf).unwrap(),
            dangling_dev_target
        );
        assert_eq!(
            fs::read_link(&dangling_dev_dir).unwrap(),
            dangling_dev_dir_target
        );

        let rm: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "remove", "--yes", "--json"])))
                .unwrap();
        assert_eq!(rm["applied"], false);
        assert!(rm["changed_paths"].as_array().unwrap().is_empty());
        assert_eq!(rm["kept_foreign"].as_array().unwrap().len(), 6);
        assert_eq!(fs::read_link(&dangling_leaf).unwrap(), dangling_leaf_target);
        assert_eq!(fs::read_link(&dangling_dir).unwrap(), dangling_dir_target);
    }

    // 4. Shared parent skills directory (`~/.gemini/skills -> ~/.claude/skills`) stays supported
    //    for managed install/remove AND deduplicates `kept_foreign` when customized.
    {
        let h = TestHome::new(&["claude", "agy", "tmux", "starship"]);
        let claude_skills = h.path(".claude/skills");
        fs::create_dir_all(&claude_skills).unwrap();
        fs::create_dir_all(h.path(".gemini")).unwrap();
        symlink(&claude_skills, h.path(".gemini/skills")).unwrap();

        let setup: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"])))
                .unwrap();
        assert_eq!(setup["applied"], true);
        assert_eq!(setup["changed_paths"].as_array().unwrap().len(), 3);
        assert_eq!(setup["targets"][0]["state"], "current");
        assert_eq!(setup["targets"][1]["state"], "current");
        assert_eq!(setup["targets"][2]["state"], "current");
        assert_eq!(setup["targets"][3]["state"], "current");
        assert_eq!(setup["targets"][4]["state"], "current");
        assert_eq!(setup["targets"][5]["state"], "current");

        let rm: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "remove", "--yes", "--json"])))
                .unwrap();
        assert_eq!(rm["applied"], true);
        assert_eq!(rm["changed_paths"].as_array().unwrap().len(), 3);
        assert!(
            claude_skills.exists(),
            "shared skills dir target must stay alive so ~/.gemini/skills does not dangle"
        );

        let custom = "---\nname: cc-moss-toolkit\n---\n# Shared custom skill\n";
        let shared_file = claude_skills.join("cc-moss-toolkit/SKILL.md");
        fs::create_dir_all(shared_file.parent().unwrap()).unwrap();
        fs::write(&shared_file, custom).unwrap();
        let custom_wd = "---\nname: cc-moss-watchdog\n---\n# Shared custom watchdog\n";
        let shared_wd_file = claude_skills.join("cc-moss-watchdog/SKILL.md");
        fs::create_dir_all(shared_wd_file.parent().unwrap()).unwrap();
        fs::write(&shared_wd_file, custom_wd).unwrap();
        let custom_dev = "---\nname: cc-moss-device\n---\n# Shared custom device\n";
        let shared_dev_file = claude_skills.join("cc-moss-device/SKILL.md");
        fs::create_dir_all(shared_dev_file.parent().unwrap()).unwrap();
        fs::write(&shared_dev_file, custom_dev).unwrap();

        let setup_foreign: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"])))
                .unwrap();
        assert_eq!(setup_foreign["applied"], false);
        assert_eq!(
            setup_foreign["kept_foreign"].as_array().unwrap().len(),
            3,
            "kept_foreign must deduplicate shared symlinked skills dir: {setup_foreign}"
        );
        assert_eq!(setup_foreign["targets"][0]["state"], "foreign");
        assert_eq!(setup_foreign["targets"][1]["state"], "foreign");
        assert_eq!(setup_foreign["targets"][2]["state"], "foreign");
        assert_eq!(setup_foreign["targets"][3]["state"], "foreign");
        assert_eq!(setup_foreign["targets"][4]["state"], "foreign");
        assert_eq!(setup_foreign["targets"][5]["state"], "foreign");

        let rm_foreign: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "remove", "--yes", "--json"])))
                .unwrap();
        assert_eq!(rm_foreign["applied"], false);
        assert_eq!(
            rm_foreign["kept_foreign"].as_array().unwrap().len(),
            3,
            "kept_foreign must deduplicate shared symlinked skills dir on remove: {rm_foreign}"
        );
        assert_eq!(read(&shared_file), custom);
        assert_eq!(read(&shared_wd_file), custom_wd);
        assert_eq!(read(&shared_dev_file), custom_dev);
    }
}

#[test]
fn skills_json_single_source_and_zero_bak_on_managed_upgrade() {
    let h = TestHome::new(&["claude", "agy"]);
    let claude_skills = h.path(".claude/skills");
    let gemini_cfg_dir = h.path(".gemini/config");
    fs::create_dir_all(&claude_skills).unwrap();
    fs::create_dir_all(&gemini_cfg_dir).unwrap();
    fs::write(
        gemini_cfg_dir.join("skills.json"),
        serde_json::json!({
            "entries": [
                { "path": claude_skills.display().to_string() }
            ]
        })
        .to_string(),
    )
    .unwrap();

    // 1. Setup writes ONLY ~/.claude/skills/{cc-moss-toolkit,cc-moss-watchdog,cc-moss-device}/SKILL.md
    //    (single source); never creates ~/.gemini/skills/.
    let setup: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "setup", "--yes", "--json"]))).unwrap();
    assert_eq!(setup["applied"], true);
    assert_eq!(setup["changed_paths"].as_array().unwrap().len(), 3);
    assert_eq!(setup["targets"][0]["agent"], "claude");
    assert_eq!(setup["targets"][0]["state"], "current");
    assert_eq!(setup["targets"][1]["agent"], "agy");
    assert_eq!(setup["targets"][1]["state"], "current");
    assert_eq!(setup["targets"][2]["skill"], "cc-moss-watchdog");
    assert_eq!(setup["targets"][2]["agent"], "claude");
    assert_eq!(setup["targets"][2]["state"], "current");
    assert_eq!(setup["targets"][3]["skill"], "cc-moss-watchdog");
    assert_eq!(setup["targets"][3]["agent"], "agy");
    assert_eq!(setup["targets"][3]["state"], "current");
    assert_eq!(setup["targets"][4]["skill"], "cc-moss-device");
    assert_eq!(setup["targets"][4]["agent"], "claude");
    assert_eq!(setup["targets"][4]["state"], "current");
    assert_eq!(setup["targets"][5]["skill"], "cc-moss-device");
    assert_eq!(setup["targets"][5]["agent"], "agy");
    assert_eq!(setup["targets"][5]["state"], "current");
    assert!(
        !h.path(".gemini/skills").exists(),
        "~/.gemini/skills must NOT be created when skills.json points to ~/.claude/skills"
    );

    // 2. Both `skill status --json` and `doctor --json` stay healthy & read-only.
    let status: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
    assert_eq!(status["healthy"], true);
    assert_eq!(status["needs_update"], false);
    assert!(!h.path(".gemini/skills").exists());

    let doc_out = h.run(&["doctor", "--json"]);
    let doc_json: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&doc_out.stdout)).unwrap();
    assert_eq!(doc_json["toolkit_skill"]["targets"][1]["state"], "current");
    assert_eq!(
        doc_json["bundled_skills"][1]["targets"][1]["state"],
        "current"
    );
    assert!(!h.path(".gemini/skills").exists());

    // 3. Upgrading outdated managed files leaves ZERO `.cc-moss-*.bak` files behind
    //    and `setup --reconcile --yes` restores both cleanly.
    let skill_dir = claude_skills.join("cc-moss-toolkit");
    let skill_md = skill_dir.join("SKILL.md");
    fs::write(
        &skill_md,
        "---\nname: cc-moss-toolkit\n---\n<!-- cc-moss-managed: cc-moss-toolkit v0.0.1 -->\nold\n",
    )
    .unwrap();
    let wd_dir = claude_skills.join("cc-moss-watchdog");
    let wd_md = wd_dir.join("SKILL.md");
    fs::write(
        &wd_md,
        "---\nname: cc-moss-watchdog\n---\n<!-- cc-moss-managed: cc-moss-watchdog v0.0.1 -->\nold\n",
    )
    .unwrap();
    assert_ok(&h.run(&["setup", "--reconcile", "--yes"]));
    let upgrade: serde_json::Value =
        serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
    assert_eq!(upgrade["healthy"], true);
    assert_eq!(upgrade["targets"][0]["state"], "current");
    assert_eq!(upgrade["targets"][1]["state"], "current");
    assert_eq!(upgrade["targets"][2]["state"], "current");
    assert_eq!(upgrade["targets"][3]["state"], "current");

    for dir in [&skill_dir, &wd_dir] {
        let bak_files: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".bak"))
            .collect();
        assert!(
            bak_files.is_empty(),
            "managed bundled skill upgrade in {} must not pile up .bak files, found: {bak_files:?}",
            dir.display()
        );
    }

    // 4. Dotfiles symlink inside $HOME (`~/.gemini/config/skills.json -> ~/.claude/skills/_host-config/gemini/skills.json`)
    //    must work identically to a regular file; a symlink escaping $HOME must be rejected.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let host_cfg_dir = claude_skills.join("_host-config/gemini");
        fs::create_dir_all(&host_cfg_dir).unwrap();
        let target_cfg = host_cfg_dir.join("skills.json");
        fs::write(
            &target_cfg,
            serde_json::json!({
                "entries": [{ "path": claude_skills.display().to_string() }]
            })
            .to_string(),
        )
        .unwrap();
        let skills_json_link = gemini_cfg_dir.join("skills.json");
        fs::remove_file(&skills_json_link).unwrap();
        symlink(&target_cfg, &skills_json_link).unwrap();

        let st_link: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
        assert_eq!(st_link["healthy"], true);
        assert_eq!(st_link["targets"][1]["state"], "current");
        assert_eq!(st_link["targets"][3]["state"], "current");
        assert!(!h.path(".gemini/skills").exists());

        // Escaping symlink outside $HOME must fail closed (falls back to ~/.gemini/skills -> missing).
        let outside = tempfile::tempdir().unwrap();
        let outside_cfg = outside.path().join("skills.json");
        fs::write(
            &outside_cfg,
            serde_json::json!({
                "entries": [{ "path": claude_skills.display().to_string() }]
            })
            .to_string(),
        )
        .unwrap();
        fs::remove_file(&skills_json_link).unwrap();
        symlink(&outside_cfg, &skills_json_link).unwrap();

        let st_escape: serde_json::Value =
            serde_json::from_str(&assert_ok(&h.run(&["skill", "status", "--json"]))).unwrap();
        assert_eq!(st_escape["targets"][1]["state"], "missing");
        assert_eq!(st_escape["targets"][3]["state"], "missing");
    }
}
