//! End-to-end tests for T5.3 (Moss Human-Grade Brain):
//! - Full 4-pillar CLI round-trip (`init`, `status`, `reindex`, `recall`, `contact`, `kb`, `record`)
//! - Strict SQL-level FTS5 scope isolation (`owner` vs `channel:<id>`)
//! - Lossless contact upsert merge + `## Private Notes` redaction in channels
//! - Strict path-traversal / malformed ID / symlink rejection
//! - Byte-for-byte brain asset survival across Claude <-> AGY backend switches
//! - Dual-backend `moss-brain/SKILL.md` deployment
//!
//! 100% isolated: temporary `HOME`, `CC_MOSS_STATE_DIR`, `XDG_CONFIG_HOME`,
//! `CC_MOSS_FORBID_LAUNCHCTL=1`. Zero real state, zero real tmux, zero network.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

struct IsolatedEnv {
    _dir: TempDir,
    home: PathBuf,
    state: PathBuf,
    config: PathBuf,
}

impl IsolatedEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let state = dir.path().join("state");
        let xdg_cfg = dir.path().join("config");
        let config = xdg_cfg.join("cc-moss/config.toml");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        Self {
            _dir: dir,
            home,
            state,
            config,
        }
    }

    fn moss_home(&self) -> PathBuf {
        self.state.join("moss")
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cc-moss"));
        c.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("CC_MOSS_STATE_DIR", &self.state)
            .env("CC_MOSS_CONFIG", &self.config)
            .env("XDG_CONFIG_HOME", self._dir.path().join("config"))
            .env("XDG_STATE_HOME", &self.state)
            .env("CC_MOSS_FORBID_LAUNCHCTL", "1")
            .env("LC_ALL", "C");
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd().args(args).output().unwrap()
    }

    fn run_ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "command `cc-moss {}` failed:\nstdout: {}\nstderr: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn run_json(&self, args: &[&str]) -> Value {
        let stdout = self.run_ok(args);
        serde_json::from_str(&stdout).unwrap_or_else(|e| {
            panic!(
                "invalid JSON from `cc-moss {}`: {e}\n{stdout}",
                args.join(" ")
            )
        })
    }
}

fn read_bytes(root: &Path, rel: &str) -> Vec<u8> {
    fs::read(root.join(rel)).unwrap_or_else(|e| panic!("failed to read {rel}: {e}"))
}

#[test]
fn brain_recall_enforces_strict_scope_isolation_between_owner_and_channels() {
    let env = IsolatedEnv::new();
    env.run_json(&["moss", "brain", "init", "--json"]);

    // Owner-private documents across all pillars
    fs::write(
        env.moss_home().join("USER.md"),
        "Owner private token OWNERONLY777\n",
    )
    .unwrap();
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "journal",
        "--date",
        "2026-12-01",
        "--body",
        "Daily reflection OWNERONLY777",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "decision",
        "--month",
        "2026-12",
        "--body",
        "Owner budget approval OWNERONLY777",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "memory",
        "--topic",
        "private-goals",
        "--scope",
        "owner-private",
        "--title",
        "Private Goals",
        "--body",
        "Annual goal OWNERONLY777",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        "D0123456789",
        "--thread-ts",
        "1733000000.000100",
        "--author",
        "U0123456789",
        "--body",
        "DM discussion OWNERONLY777",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "owner-secret-kb",
        "--title",
        "Owner Secret KB",
        "--scope",
        "owner-private",
        "--tags",
        "private,ops",
        "--body",
        "Private runbook OWNERONLY777",
    ]);

    // Channel C1 documents
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "role",
        "--channel",
        "C0123456789",
        "--body",
        "Act as concise release assistant in C1 CHANONE111",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        "C0123456789",
        "--thread-ts",
        "1733000001.000200",
        "--author",
        "U0222222222",
        "--body",
        "Release train notes CHANONE111",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "memory",
        "--topic",
        "channel-C0123456789",
        "--scope",
        "channel:C0123456789",
        "--title",
        "C1 Rules",
        "--body",
        "C1 deploys on Tuesday CHANONE111",
    ]);

    // Channel C2 document
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        "C0999999999",
        "--thread-ts",
        "1733000002.000300",
        "--author",
        "U0333333333",
        "--body",
        "C2 private channel topic CHANTWO222",
    ]);

    // Shared KB + Contact with both public notes and owner-only private_notes
    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "shared-handbook",
        "--title",
        "Shared Handbook",
        "--scope",
        "shared",
        "--tags",
        "team,guide",
        "--body",
        "Engineering handbook SHAREDALL333",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "contact",
        "upsert",
        "--user-id",
        "U0222222222",
        "--username",
        "bob",
        "--display-name",
        "Bob",
        "--role",
        "Staff Engineer",
        "--note",
        "Public contact note SHAREDALL333",
        "--private-note",
        "Confidential review OWNERONLY777",
    ]);

    let reindex = env.run_json(&["moss", "brain", "reindex", "--json"]);
    assert!(reindex["total"].as_u64().unwrap() >= 12);

    // Owner recalls ALL owner-private docs + contact private_notes + C1 + C2 + shared.
    let owner_secret = env.run_json(&[
        "moss",
        "brain",
        "recall",
        "OWNERONLY777",
        "--scope",
        "owner",
        "--limit",
        "20",
        "--json",
    ]);
    let owner_hits = owner_secret["hits"].as_array().unwrap();
    assert!(
        owner_hits.len() >= 7,
        "owner must recall all private docs and contact private notes: {owner_hits:?}"
    );
    assert!(owner_hits
        .iter()
        .any(|h| h["rel_path"] == "contacts/U0222222222.md" && h["scope"] == "owner-private"));

    // Channel C1 MUST NEVER see owner-private, contact private_notes, or C2!
    let c1_secret = env.run_json(&[
        "moss",
        "brain",
        "recall",
        "OWNERONLY777",
        "--scope",
        "channel:C0123456789",
        "--json",
    ]);
    assert!(
        c1_secret["hits"].as_array().unwrap().is_empty(),
        "C1 leaked owner-private memory: {c1_secret}"
    );

    let c1_other = env.run_json(&[
        "moss",
        "brain",
        "recall",
        "CHANTWO222",
        "--scope",
        "channel:C0123456789",
        "--json",
    ]);
    assert!(
        c1_other["hits"].as_array().unwrap().is_empty(),
        "C1 leaked C2 memory: {c1_other}"
    );

    // Channel C1 DOES see C1 docs and shared docs (including contact public notes).
    let c1_own = env.run_json(&[
        "moss",
        "brain",
        "recall",
        "CHANONE111",
        "--scope",
        "channel:C0123456789",
        "--json",
    ]);
    assert_eq!(c1_own["hits"].as_array().unwrap().len(), 3);

    let c1_shared = env.run_json(&[
        "moss",
        "brain",
        "recall",
        "SHAREDALL333",
        "--scope",
        "channel:C0123456789",
        "--json",
    ]);
    let shared_hits = c1_shared["hits"].as_array().unwrap();
    assert_eq!(shared_hits.len(), 2);
    assert!(shared_hits.iter().all(|h| h["scope"] == "shared"));

    // KB get & list respect channel scope too.
    let kb_denied = env.run(&[
        "moss",
        "brain",
        "kb",
        "get",
        "owner-secret-kb",
        "--scope",
        "channel:C0123456789",
    ]);
    assert!(!kb_denied.status.success());
    let kb_c1_list = env.run_json(&[
        "moss",
        "brain",
        "kb",
        "list",
        "--scope",
        "channel:C0123456789",
        "--json",
    ]);
    assert_eq!(kb_c1_list["articles"].as_array().unwrap().len(), 1);
    assert_eq!(kb_c1_list["articles"][0]["slug"], "shared-handbook");
}

#[test]
fn brain_assets_survive_claude_agy_backend_switch_byte_for_byte() {
    let env = IsolatedEnv::new();
    // Keep Moss disabled so `moss restart` lays out the home cleanly without spawning tmux/claude/agy.
    fs::write(
        &env.config,
        "[moss]\nenabled = false\nbackend = \"claude\"\n",
    )
    .unwrap();

    env.run_ok(&["moss", "restart"]);
    assert!(env.moss_home().join("CLAUDE.md").is_file());
    assert!(env
        .moss_home()
        .join(".claude/skills/moss-brain/SKILL.md")
        .is_file());
    for dir in [
        "journal",
        "memory",
        "roles",
        "decisions",
        "threads",
        "knowledge",
        "contacts",
    ] {
        assert!(
            env.moss_home().join(dir).is_dir(),
            "lay_out_for must scaffold {dir}/"
        );
    }

    // Populate all 4 brain pillars + brain.db.
    env.run_ok(&["moss", "brain", "init"]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "role",
        "--channel",
        "C0123456789",
        "--body",
        "Concise SRE role",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "decision",
        "--month",
        "2026-12",
        "--body",
        "Use local FTS5 only",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "journal",
        "--date",
        "2026-12-01",
        "--body",
        "Completed brain setup",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        "C0123456789",
        "--thread-ts",
        "1733000000.000100",
        "--author",
        "U0123456789",
        "--body",
        "Thread summary",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "memory",
        "--topic",
        "architecture",
        "--scope",
        "shared",
        "--title",
        "Architecture",
        "--body",
        "Shared across Claude and AGY",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "deploy-guide",
        "--title",
        "Deploy Guide",
        "--scope",
        "shared",
        "--tags",
        "ops",
        "--body",
        "Run cargo test --all before shipping",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "contact",
        "upsert",
        "--user-id",
        "U0123456789",
        "--username",
        "alice",
        "--display-name",
        "Alice",
        "--role",
        "Owner",
        "--note",
        "Prefers crisp status tables",
        "--private-note",
        "Private reminder",
    ]);

    let tracked = [
        "IDENTITY.md",
        "SOUL.md",
        "USER.md",
        "roles/C0123456789.md",
        "decisions/2026-12.md",
        "journal/2026-12-01.md",
        "threads/C0123456789/1733000000.000100.md",
        "memory/architecture.md",
        "knowledge/deploy-guide.md",
        "knowledge/INDEX.md",
        "contacts/U0123456789.md",
        "contacts/INDEX.md",
        "brain.db",
    ];
    let snapshot: Vec<(&str, Vec<u8>)> = tracked
        .iter()
        .map(|rel| (*rel, read_bytes(&env.moss_home(), rel)))
        .collect();

    // Switch backend: Claude -> AGY
    fs::write(&env.config, "[moss]\nenabled = false\nbackend = \"agy\"\n").unwrap();
    env.run_ok(&["moss", "restart"]);
    assert!(!env.moss_home().join(".claude").exists());
    assert!(!env.moss_home().join("CLAUDE.md").exists());
    assert!(env.moss_home().join("AGENTS.md").is_file());
    assert!(env
        .moss_home()
        .join(".agents/skills/moss-brain/SKILL.md")
        .is_file());

    let agents_md = fs::read_to_string(env.moss_home().join("AGENTS.md")).unwrap();
    assert!(agents_md.contains("moss-brain"));
    assert!(agents_md.contains("--scope channel:<id>"));

    for (rel, expected) in &snapshot {
        assert_eq!(
            &read_bytes(&env.moss_home(), rel),
            expected,
            "{rel} mutated during Claude -> AGY switch"
        );
    }

    // Switch backend: AGY -> Claude
    fs::write(
        &env.config,
        "[moss]\nenabled = false\nbackend = \"claude\"\n",
    )
    .unwrap();
    env.run_ok(&["moss", "restart"]);
    assert!(!env.moss_home().join(".agents").exists());
    assert!(!env.moss_home().join("AGENTS.md").exists());
    assert!(env.moss_home().join("CLAUDE.md").is_file());
    assert!(env
        .moss_home()
        .join(".claude/skills/moss-brain/SKILL.md")
        .is_file());

    let claude_md = fs::read_to_string(env.moss_home().join("CLAUDE.md")).unwrap();
    assert!(claude_md.contains("moss-brain"));
    assert!(claude_md.contains("--scope channel:<id>"));

    for (rel, expected) in &snapshot {
        assert_eq!(
            &read_bytes(&env.moss_home(), rel),
            expected,
            "{rel} mutated during AGY -> Claude switch"
        );
    }
}

#[test]
fn brain_contacts_upsert_merges_safely_and_redacts_private_notes_in_channels() {
    let env = IsolatedEnv::new();
    env.run_ok(&["moss", "brain", "init"]);

    env.run_json(&[
        "moss",
        "brain",
        "contact",
        "upsert",
        "--user-id",
        "U0123456789",
        "--username",
        "alice",
        "--display-name",
        "Alice",
        "--role",
        "Principal Engineer",
        "--timezone",
        "Asia/Tokyo",
        "--preferences",
        "Async Slack updates",
        "--last-seen-at",
        "2026-12-01T08:00:00Z",
        "--note",
        "Maintains deployment pipeline.",
        "--private-note",
        "Discuss promotion packet in Q1.",
        "--json",
    ]);

    // Upsert again with only username/display-name/last-seen-at: human-curated fields MUST stay!
    let merged = env.run_json(&[
        "moss",
        "brain",
        "contact",
        "upsert",
        "--user-id",
        "U0123456789",
        "--username",
        "@alice_renamed",
        "--display-name",
        "Alice Lin",
        "--last-seen-at",
        "2026-12-01T15:30:00Z",
        "--json",
    ]);
    let c = &merged["contact"];
    assert_eq!(c["username"], "alice_renamed");
    assert_eq!(c["display_name"], "Alice Lin");
    assert_eq!(c["last_seen_at"], "2026-12-01T15:30:00Z");
    assert_eq!(c["role"], "Principal Engineer");
    assert_eq!(c["timezone"], "Asia/Tokyo");
    assert_eq!(c["preferences"], "Async Slack updates");
    assert_eq!(c["notes"], "Maintains deployment pipeline.");
    assert_eq!(c["private_notes"], "Discuss promotion packet in Q1.");

    // Channel scope get & list MUST redact private_notes.
    let ch_get = env.run_json(&[
        "moss",
        "brain",
        "contact",
        "get",
        "U0123456789",
        "--scope",
        "channel:C0123456789",
        "--json",
    ]);
    assert_eq!(ch_get["contact"]["notes"], "Maintains deployment pipeline.");
    assert!(ch_get["contact"].get("private_notes").is_none());

    let ch_text = env.run_ok(&[
        "moss",
        "brain",
        "contact",
        "get",
        "U0123456789",
        "--scope",
        "channel:C0123456789",
    ]);
    assert!(ch_text.contains("Maintains deployment pipeline."));
    assert!(!ch_text.contains("promotion packet"));

    let ch_list = env.run_json(&[
        "moss",
        "brain",
        "contact",
        "list",
        "--scope",
        "channel:C0123456789",
        "--json",
    ]);
    assert_eq!(ch_list["contacts"].as_array().unwrap().len(), 1);
    assert!(ch_list["contacts"][0].get("private_notes").is_none());

    // Owner scope sees private_notes.
    let owner_get = env.run_json(&[
        "moss",
        "brain",
        "contact",
        "get",
        "U0123456789",
        "--scope",
        "owner",
        "--json",
    ]);
    assert_eq!(
        owner_get["contact"]["private_notes"],
        "Discuss promotion packet in Q1."
    );

    // contacts/INDEX.md NEVER leaks private_notes.
    let index_md = fs::read_to_string(env.moss_home().join("contacts/INDEX.md")).unwrap();
    assert!(index_md.contains("U0123456789"));
    assert!(!index_md.contains("promotion packet"));
}

#[test]
fn brain_rejects_path_traversal_and_malformed_ids() {
    let env = IsolatedEnv::new();
    env.run_ok(&["moss", "brain", "init"]);

    for bad in ["../escape", "a/b", ".hidden", "a..b"] {
        assert!(
            !env.run(&["moss", "brain", "kb", "add", bad, "--title", "T", "--body", "B",])
                .status
                .success(),
            "kb add should reject `{bad}`"
        );
        assert!(
            !env.run(&[
                "moss",
                "brain",
                "contact",
                "upsert",
                "--user-id",
                bad,
                "--username",
                "bob",
            ])
            .status
            .success(),
            "contact upsert should reject `{bad}`"
        );
        assert!(
            !env.run(&[
                "moss",
                "brain",
                "record",
                "--kind",
                "thread",
                "--channel",
                bad,
                "--thread-ts",
                "1733000000.000100",
                "--body",
                "hi",
            ])
            .status
            .success(),
            "record thread channel should reject `{bad}`"
        );
        assert!(
            !env.run(&[
                "moss",
                "brain",
                "record",
                "--kind",
                "thread",
                "--channel",
                "C0123456789",
                "--thread-ts",
                bad,
                "--body",
                "hi",
            ])
            .status
            .success(),
            "record thread_ts should reject `{bad}`"
        );
        assert!(
            !env.run(&[
                "moss",
                "brain",
                "recall",
                "test",
                "--scope",
                &format!("channel:{bad}"),
            ])
            .status
            .success(),
            "recall scope should reject `{bad}`"
        );
    }

    // Symlink safety: symlink at knowledge/trap.md must be refused without touching outside file.
    let outside = env._dir.path().join("outside-secret.txt");
    fs::write(&outside, "untouched\n").unwrap();
    std::os::unix::fs::symlink(&outside, env.moss_home().join("knowledge/trap.md")).unwrap();

    let res = env.run(&[
        "moss", "brain", "kb", "add", "trap", "--title", "Trap", "--body", "hacked",
    ]);
    assert!(!res.status.success());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "untouched\n");
}

#[test]
fn brain_status_incremental_reindex_and_zh_help_work_end_to_end() {
    let env = IsolatedEnv::new();
    let init = env.run_json(&["moss", "brain", "init", "--json"]);
    assert_eq!(init["schema"], 1);
    assert!(init["db_size_bytes"].as_u64().unwrap() > 0);

    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "api-guide",
        "--title",
        "API Guide",
        "--body",
        "Idempotency key guide.",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "journal",
        "--date",
        "2026-12-01",
        "--body",
        "Shipped brain CLI.",
    ]);

    let status = env.run_json(&["moss", "brain", "status", "--json"]);
    assert_eq!(status["kb_count"], 1);
    assert_eq!(status["journal_count"], 1);
    assert_eq!(status["indexed_docs"], 2);

    // Incremental reindex with no changes reports 0 updated, 2 unchanged.
    let r1 = env.run_json(&["moss", "brain", "reindex", "--json"]);
    assert_eq!(r1["indexed"], 0);
    assert_eq!(r1["unchanged"], 2);
    assert_eq!(r1["removed"], 0);

    // Delete file manually -> reindex prunes it.
    fs::remove_file(env.moss_home().join("knowledge/api-guide.md")).unwrap();
    let r2 = env.run_json(&["moss", "brain", "reindex", "--json"]);
    assert_eq!(r2["removed"], 1);
    assert_eq!(r2["total"], 1);

    // Chinese --help works for nested moss brain commands.
    let zh = env
        .cmd()
        .env("LC_ALL", "zh_CN.UTF-8")
        .args(["moss", "brain", "--help"])
        .output()
        .unwrap();
    assert!(zh.status.success());
    let help = String::from_utf8_lossy(&zh.stdout);
    assert!(help.contains("大脑"), "expected Chinese help: {help}");
    assert!(
        help.contains("recall"),
        "expected recall subcommand: {help}"
    );
}
