//! Isolated end-to-end CLI tests for `cc-moss moss todo list|add|move|edit|done|rm`.
//!
//! 100% isolated: temporary `HOME`, `CC_MOSS_STATE_DIR`, and `CC_MOSS_CONFIG`.
//! Zero live tmux, zero real daemon, zero Keychain, zero `~/.claude` / `~/.gemini`.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

struct IsolatedEnv {
    dir: tempfile::TempDir,
}

impl IsolatedEnv {
    fn new() -> Self {
        let env = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(env.home()).unwrap();
        std::fs::create_dir_all(env.state()).unwrap();
        std::fs::create_dir_all(env.config().parent().unwrap()).unwrap();
        std::fs::write(env.config(), "[moss]\nenabled = false\n").unwrap();
        env
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("config/cc-moss/config.toml")
    }

    fn cmd(&self) -> Command {
        let mut c = common::bin();
        c.env("HOME", self.home())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_CONFIG", self.config())
            .env_remove("CC_MOSS_ROLE")
            .env_remove("CC_MOSS_BRAIN_SCOPE")
            .env_remove("CC_MOSS_SUBTASK_MAX_STEPS")
            .env_remove("CC_MOSS_SUBTASK_PARENT_SCOPE");
        c
    }
}

#[test]
fn todos_cli_full_lifecycle_and_json_contract() {
    let env = IsolatedEnv::new();

    // 1. Empty board list returns valid schema & zero counts.
    let empty = env
        .cmd()
        .args(["moss", "todo", "list", "--json"])
        .output()
        .unwrap();
    assert!(
        empty.status.success(),
        "empty list failed: {}",
        String::from_utf8_lossy(&empty.stderr)
    );
    let empty_json: Value = serde_json::from_slice(&empty.stdout).unwrap();
    assert_eq!(empty_json["schema"], 1);
    assert_eq!(empty_json["items"].as_array().unwrap().len(), 0);
    assert_eq!(empty_json["counts"]["total"], 0);

    // 2. Add two todos with full metadata (desc, prio, column, source, tags, steps).
    let add1 = env
        .cmd()
        .args([
            "moss",
            "todo",
            "add",
            "Fix gateway retry backoff",
            "--desc",
            "Add bounded exponential jitter for 502 responses",
            "--prio",
            "P0",
            "--column",
            "backlog",
            "--source",
            "Owner DM",
            "--tag",
            "security",
            "--tag",
            "gateway",
            "--step",
            "Reproduce timeout flake",
            "--step",
            "Ship retry patch",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        add1.status.success(),
        "todo add 1 failed: {}",
        String::from_utf8_lossy(&add1.stderr)
    );
    let add1_json: Value = serde_json::from_slice(&add1.stdout).unwrap();
    let id1 = add1_json["item"]["id"].as_str().unwrap().to_string();
    assert_eq!(id1, "TD-001");
    assert_eq!(add1_json["item"]["priority"], "P0");
    assert_eq!(add1_json["item"]["column"], "backlog");
    assert_eq!(add1_json["item"]["source"], "Owner DM");
    assert_eq!(add1_json["item"]["steps"].as_array().unwrap().len(), 2);

    // Verify 0600 permissions on stored index & item files.
    let index_path = env.state().join("moss/todos/index.json");
    let item_path = env.state().join("moss/todos/items/TD-001.json");
    assert_eq!(
        std::fs::metadata(&index_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(&item_path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let add2 = env
        .cmd()
        .args([
            "moss",
            "todo",
            "add",
            "Draft weekly digest",
            "--prio",
            "P2",
            "--column",
            "doing",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(add2.status.success());
    let add2_json: Value = serde_json::from_slice(&add2.stdout).unwrap();
    assert_eq!(add2_json["item"]["id"], "TD-002");

    // 3. List all & filter by column.
    let list_all = env
        .cmd()
        .args(["moss", "todo", "list", "--json"])
        .output()
        .unwrap();
    assert!(list_all.status.success());
    let list_all_json: Value = serde_json::from_slice(&list_all.stdout).unwrap();
    assert_eq!(list_all_json["items"].as_array().unwrap().len(), 2);
    assert_eq!(list_all_json["counts"]["backlog"], 1);
    assert_eq!(list_all_json["counts"]["doing"], 1);
    assert_eq!(list_all_json["counts"]["total"], 2);

    let list_doing = env
        .cmd()
        .args(["moss", "todo", "list", "--column", "doing", "--json"])
        .output()
        .unwrap();
    assert!(list_doing.status.success());
    let list_doing_json: Value = serde_json::from_slice(&list_doing.stdout).unwrap();
    assert_eq!(list_doing_json["items"].as_array().unwrap().len(), 1);
    assert_eq!(list_doing_json["items"][0]["id"], "TD-002");

    // 4. Move TD-001 -> doing at order 0.
    let moved = env
        .cmd()
        .args([
            "moss", "todo", "move", &id1, "doing", "--order", "0", "--json",
        ])
        .output()
        .unwrap();
    assert!(
        moved.status.success(),
        "todo move failed: {}",
        String::from_utf8_lossy(&moved.stderr)
    );
    let moved_json: Value = serde_json::from_slice(&moved.stdout).unwrap();
    assert_eq!(moved_json["item"]["column"], "doing");
    assert_eq!(moved_json["item"]["order"], 0);
    assert_eq!(moved_json["item"]["steps"].as_array().unwrap().len(), 2);

    // 5. Edit TD-001: title, prio, agent, slot, artifact, and --toggle-step 0.
    let edited = env
        .cmd()
        .args([
            "moss",
            "todo",
            "edit",
            &id1,
            "--title",
            "Fix gateway retry backoff v2",
            "--prio",
            "P1",
            "--agent",
            "agy",
            "--slot",
            "api-gateway",
            "--artifact",
            "20261207/report.html",
            "--toggle-step",
            "0",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        edited.status.success(),
        "todo edit failed: {}",
        String::from_utf8_lossy(&edited.stderr)
    );
    let edited_json: Value = serde_json::from_slice(&edited.stdout).unwrap();
    assert_eq!(edited_json["item"]["title"], "Fix gateway retry backoff v2");
    assert_eq!(edited_json["item"]["priority"], "P1");
    assert_eq!(edited_json["item"]["agent"], "agy");
    assert_eq!(edited_json["item"]["session_slot"], "api-gateway");
    assert_eq!(
        edited_json["item"]["artifact_paths"],
        serde_json::json!(["20261207/report.html"])
    );
    assert_eq!(edited_json["item"]["steps"][0]["done"], true);
    assert_eq!(edited_json["item"]["steps"][1]["done"], false);

    // 6. Move to review, then mark done and verify completed_at & preserved links.
    let to_review = env
        .cmd()
        .args(["moss", "todo", "move", &id1, "review", "--json"])
        .output()
        .unwrap();
    assert!(to_review.status.success());

    let done = env
        .cmd()
        .args(["moss", "todo", "done", &id1, "--json"])
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "todo done failed: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    let done_json: Value = serde_json::from_slice(&done.stdout).unwrap();
    assert_eq!(done_json["item"]["column"], "done");
    assert!(done_json["item"]["completed_at"].as_str().is_some());
    assert_eq!(
        done_json["item"]["artifact_paths"],
        serde_json::json!(["20261207/report.html"])
    );
    assert_eq!(done_json["item"]["steps"][0]["done"], true);

    // Human-readable output renders cleanly without errors.
    let human = env.cmd().args(["moss", "todo", "list"]).output().unwrap();
    assert!(human.status.success());
    let human_out = String::from_utf8_lossy(&human.stdout);
    assert!(human_out.contains("TD-001"));
    assert!(human_out.contains("api-gateway"));
    assert!(human_out.contains("Totals:"));

    // 7. Remove TD-001 and verify board counts drop to 1.
    let removed = env
        .cmd()
        .args(["moss", "todo", "rm", &id1, "--json"])
        .output()
        .unwrap();
    assert!(
        removed.status.success(),
        "todo rm failed: {}",
        String::from_utf8_lossy(&removed.stderr)
    );
    let removed_json: Value = serde_json::from_slice(&removed.stdout).unwrap();
    assert_eq!(removed_json["deleted"], true);
    assert_eq!(removed_json["id"], "TD-001");

    let after_rm = env
        .cmd()
        .args(["moss", "todo", "list", "--json"])
        .output()
        .unwrap();
    assert!(after_rm.status.success());
    let after_rm_json: Value = serde_json::from_slice(&after_rm.stdout).unwrap();
    assert_eq!(after_rm_json["counts"]["total"], 1);
    assert_eq!(after_rm_json["items"][0]["id"], "TD-002");
}

#[test]
fn todos_cli_invalid_inputs_and_worker_subtask_boundaries_fail_closed() {
    let env = IsolatedEnv::new();

    // Seed one valid item so edit/move/done/rm error paths test against a live store.
    let seed = env
        .cmd()
        .args([
            "moss",
            "todo",
            "add",
            "Baseline task",
            "--step",
            "Only step",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(seed.status.success());

    // Invalid column / priority / traversal IDs / nonexistent ID / bad artifact / bad step index.
    let failing_invocations: &[&[&str]] = &[
        &["moss", "todo", "list", "--column", "invalid", "--json"],
        &["moss", "todo", "add", "Bad col", "--column", "bogus"],
        &["moss", "todo", "add", "Bad prio", "--prio", "P9"],
        &["moss", "todo", "move", "TD-001", "invalid-col"],
        &["moss", "todo", "move", "../escape", "doing"],
        &["moss", "todo", "move", "TD-999", "doing"],
        &["moss", "todo", "edit", "../../etc/passwd", "--title", "x"],
        &[
            "moss",
            "todo",
            "edit",
            "TD-001",
            "--artifact",
            "../secret.md",
        ],
        &[
            "moss",
            "todo",
            "edit",
            "TD-001",
            "--artifact",
            "/etc/passwd",
        ],
        &["moss", "todo", "edit", "TD-001", "--agent", "unknown"],
        &["moss", "todo", "edit", "TD-001", "--toggle-step", "9"],
        &["moss", "todo", "done", "TD-999"],
        &["moss", "todo", "rm", "TD-999"],
        &["moss", "todo", "rm", "../escape"],
    ];
    for args in failing_invocations {
        let out = env.cmd().args(*args).output().unwrap();
        assert!(
            !out.status.success(),
            "expected non-zero exit for `{args:?}`, got stdout={}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    // Channel Workers (env role, brain scope, or worker cwd) & Subtasks are refused fail-closed.
    let worker_dir = env.state().join("moss/workers/C0123456789");
    std::fs::create_dir_all(&worker_dir).unwrap();

    for (label, role, scope, cwd) in [
        ("worker-role", Some("moss-worker"), None, None),
        ("worker-scope", None, Some("channel:C0123456789"), None),
        ("worker-cwd", None, None, Some(worker_dir.as_path())),
        ("subtask-role", Some("moss-subtask"), None, None),
    ] {
        for sub_args in [
            &["moss", "todo", "list", "--json"][..],
            &["moss", "todo", "add", "Injected task", "--json"][..],
            &["moss", "todo", "move", "TD-001", "done"][..],
            &["moss", "todo", "done", "TD-001"][..],
            &["moss", "todo", "rm", "TD-001"][..],
        ] {
            let mut cmd = env.cmd();
            if let Some(r) = role {
                cmd.env("CC_MOSS_ROLE", r);
            }
            if let Some(s) = scope {
                cmd.env("CC_MOSS_BRAIN_SCOPE", s);
            }
            if let Some(d) = cwd {
                cmd.current_dir(d);
            }
            let out = cmd.args(sub_args).output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success(),
                "{label} must be refused for `{sub_args:?}`"
            );
            assert!(
                !stderr.contains("Usage:"),
                "{label} refusal should come from role guard, not clap: {stderr}"
            );
        }
    }

    // OwnerMain (`CC_MOSS_ROLE=moss` outside worker home) IS permitted.
    let owner_main = env
        .cmd()
        .env("CC_MOSS_ROLE", "moss")
        .args(["moss", "todo", "list", "--json"])
        .output()
        .unwrap();
    assert!(
        owner_main.status.success(),
        "OwnerMain must be permitted to run `moss todo list`: {}",
        String::from_utf8_lossy(&owner_main.stderr)
    );
}
