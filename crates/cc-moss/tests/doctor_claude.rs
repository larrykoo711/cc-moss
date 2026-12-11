//! `cc-moss doctor` finds Claude Code the way sessions are started, not only
//! on the PATH (a throwaway HOME, a PATH without `~/.local/bin`).

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::bin;

fn claude_line(home: &Path, pinned: Option<&str>) -> String {
    let mut cmd = bin();
    cmd.env("HOME", home)
        .env("CC_MOSS_STATE_DIR", home.join("state"))
        .env("CC_MOSS_PLATFORM", "other")
        .env("CC_MOSS_LANG", "en")
        .env("PATH", "/usr/bin:/bin")
        .env_remove("CC_MOSS_CLAUDE_BIN")
        .arg("doctor");
    if let Some(p) = pinned {
        cmd.env("CC_MOSS_CLAUDE_BIN", p);
    }
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines()
        .skip_while(|l| !l.contains("Claude Code"))
        .take(2)
        .collect::<Vec<_>>()
        .join("\n")
}

fn fake_claude(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "#!/bin/sh\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn claude_in_the_native_installer_spot_is_installed_though_not_on_path() {
    let home = tempfile::tempdir().unwrap();
    fake_claude(&home.path().join(".local/bin/claude"));
    let line = claude_line(home.path(), None);
    assert!(line.contains("✓"), "{line}");
    assert!(line.contains("installed: ~/.local/bin/claude"), "{line}");
}

#[test]
fn claude_nowhere_is_not_found() {
    let home = tempfile::tempdir().unwrap();
    let line = claude_line(home.path(), None);
    assert!(line.contains("✗"), "{line}");
    assert!(line.contains("not found"), "{line}");
}

#[test]
fn a_pinned_claude_is_installed_at_its_path() {
    let home = tempfile::tempdir().unwrap();
    let pinned = home.path().join("tools/claude");
    fake_claude(&pinned);
    let line = claude_line(home.path(), Some(pinned.to_str().unwrap()));
    assert!(line.contains("✓"), "{line}");
    assert!(line.contains("installed: ~/tools/claude"), "{line}");
}

#[test]
fn a_pinned_claude_that_is_not_executable_says_why() {
    let home = tempfile::tempdir().unwrap();
    let pinned = home.path().join("tools/claude");
    let line = claude_line(home.path(), Some(pinned.to_str().unwrap()));
    assert!(line.contains("✗"), "{line}");
    assert!(line.contains("CC_MOSS_CLAUDE_BIN"), "{line}");
}

#[test]
fn doctor_json_includes_runtime_binaries_and_restart_stale_binary_handles_empty() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state");

    let doc = bin()
        .env("HOME", home.path())
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_FORBID_LAUNCHCTL", "1")
        .env("CC_MOSS_LANG", "en")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    // `doctor` exits non-zero in a blank HOME when Claude/hooks are missing;
    // verify the JSON payload still includes the structured `runtime_binaries` report.
    let v: serde_json::Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(v["runtime_binaries"]["unlinked_count"], 0, "{v}");
    assert_eq!(v["runtime_binaries"]["outdated_count"], 0, "{v}");
    assert!(v["runtime_binaries"]["sessions"].is_array(), "{v}");
    assert!(v["runtime_binaries"]["tmux_servers"].is_array(), "{v}");

    let restart = bin()
        .env("HOME", home.path())
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_FORBID_LAUNCHCTL", "1")
        .env("CC_MOSS_LANG", "en")
        .args(["restart", "--stale-binary", "--json"])
        .output()
        .unwrap();
    assert!(restart.status.success(), "{restart:?}");
    let rv: serde_json::Value = serde_json::from_slice(&restart.stdout).unwrap();
    assert!(rv.is_array() || rv.is_object(), "{rv}");
}
