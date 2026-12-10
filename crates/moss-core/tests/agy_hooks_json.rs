//! Non-destructive management of Antigravity CLI's `~/.gemini/config/hooks.json`.

use moss_core::agent::HookKind;
use moss_core::agy_hooks_json::{
    hook_binaries, hook_command, install, install_file, is_ours, missing_hooks, uninstall,
    uninstall_file, HOOK_KEY,
};
use serde_json::{json, Value};

const EXE: &str = "/usr/local/bin/cc-moss";

fn keys(v: &Value) -> Vec<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

fn sh(command: &str) -> std::process::Output {
    std::process::Command::new("sh")
        .args(["-c", command])
        .output()
        .unwrap()
}

#[test]
fn agy_hooks_json_install_writes_exact_schema_and_matchers() {
    let doc = install(&json!({}), EXE).unwrap();
    assert_eq!(keys(&doc), [HOOK_KEY]);

    let group = &doc[HOOK_KEY];
    assert_eq!(group["enabled"], json!(true));
    assert_eq!(
        keys(group),
        [
            "enabled",
            "SessionStart",
            "PreInvocation",
            "PostInvocation",
            "PreToolUse",
            "PostToolUse",
            "Stop",
        ]
    );

    // Flat arrays for SessionStart, PreInvocation, PostInvocation, Stop.
    for (event, kind) in [
        ("SessionStart", HookKind::SessionStart),
        ("PreInvocation", HookKind::PreInvocation),
        ("PostInvocation", HookKind::PostInvocation),
        ("Stop", HookKind::Stop),
    ] {
        assert_eq!(
            group[event],
            json!([{
                "type": "command",
                "command": hook_command(EXE, kind),
                "timeout": 10,
            }]),
            "{event}"
        );
    }

    // Grouped arrays with exact matchers for PreToolUse and PostToolUse.
    assert_eq!(
        group["PreToolUse"],
        json!([{
            "matcher": "ask_question",
            "hooks": [{
                "type": "command",
                "command": hook_command(EXE, HookKind::PreToolUse),
                "timeout": 10,
            }]
        }])
    );
    assert_eq!(
        group["PostToolUse"],
        json!([{
            "matcher": "*",
            "hooks": [{
                "type": "command",
                "command": hook_command(EXE, HookKind::PostToolUse),
                "timeout": 10,
            }]
        }])
    );

    assert!(missing_hooks(&doc).is_empty());
    assert_eq!(hook_binaries(&doc), vec![EXE; 6]);
}

#[test]
fn agy_hooks_json_preserves_foreign_hooks_and_key_order() {
    let before = json!({
        "user-audit": {
            "enabled": true,
            "PreToolUse": [{ "matcher": "*", "hooks": [{ "type": "command", "command": "~/bin/audit.sh" }] }]
        },
        "custom-notify": {
            "enabled": true,
            "Stop": [{ "type": "command", "command": "~/bin/notify.sh" }]
        }
    });

    let installed = install(&before, EXE).unwrap();
    assert_eq!(keys(&installed), ["user-audit", "custom-notify", HOOK_KEY]);
    assert_eq!(installed["user-audit"], before["user-audit"]);
    assert_eq!(installed["custom-notify"], before["custom-notify"]);

    // Idempotent reinstall and path upgrade keep key order intact.
    assert_eq!(install(&installed, EXE).unwrap(), installed);
    let new_exe = "/Users/example/My Tools/cc-moss";
    let upgraded = install(&installed, new_exe).unwrap();
    assert_eq!(keys(&upgraded), ["user-audit", "custom-notify", HOOK_KEY]);
    assert_eq!(hook_binaries(&upgraded), vec![new_exe; 6]);

    // Uninstall removes only "cc-moss" and restores exact prior document.
    assert_eq!(uninstall(&upgraded).unwrap(), before);
}

#[test]
fn agy_hooks_json_missing_hooks_detects_gaps_disabled_and_wrong_matcher() {
    assert_eq!(missing_hooks(&json!({})), HookKind::AGY.to_vec());

    let mut doc = install(&json!({}), EXE).unwrap();
    doc[HOOK_KEY]["enabled"] = json!(false);
    assert_eq!(missing_hooks(&doc), HookKind::AGY.to_vec());

    let mut wrong_matcher = install(&json!({}), EXE).unwrap();
    wrong_matcher[HOOK_KEY]["PreToolUse"][0]["matcher"] = json!("*");
    assert_eq!(missing_hooks(&wrong_matcher), vec![HookKind::PreToolUse]);

    let mut removed_stop = install(&json!({}), EXE).unwrap();
    removed_stop[HOOK_KEY]
        .as_object_mut()
        .unwrap()
        .shift_remove("Stop");
    assert_eq!(missing_hooks(&removed_stop), vec![HookKind::Stop]);
}

#[test]
fn agy_hooks_json_is_ours_matches_and_rejects_safely() {
    let cmd = |c: &str| json!({ "type": "command", "command": c });
    for yes in [
        "[ -x /usr/local/bin/cc-moss ] && /usr/local/bin/cc-moss hook --agent agy stop || true",
        "[ -x /Applications/cc-moss.app/Contents/MacOS/cc-moss-cli ] && /Applications/cc-moss.app/Contents/MacOS/cc-moss-cli hook --agent agy stop || true",
        "[ -x '/opt/my tools/cc-moss' ] && '/opt/my tools/cc-moss' hook --agent agy pre-invocation || true",
        "[ -x '/tmp/a'\\''b/cc-moss' ] && '/tmp/a'\\''b/cc-moss' hook --agent agy pre-tool-use || true",
        "/usr/local/bin/cc-moss hook --agent agy session-start",
    ] {
        assert!(is_ours(&cmd(yes)), "{yes}");
    }
    for no in [
        // Claude hooks without --agent agy are not AGY hooks.
        "[ -x /usr/local/bin/cc-moss ] && /usr/local/bin/cc-moss hook stop || true",
        "[ -x /usr/local/bin/not-cc-moss ] && /usr/local/bin/not-cc-moss hook --agent agy stop || true",
        "[ -x /a/cc-moss ] && /b/cc-moss hook --agent agy stop || true",
        "[ -x /a/cc-moss ] && /a/cc-moss hook --agent agy stop || rm -rf /",
        "~/bin/notify.sh",
    ] {
        assert!(!is_ours(&cmd(no)), "{no}");
    }
}

#[test]
fn agy_hooks_json_file_round_trip_and_error_paths() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config/hooks.json");

    // Uninstalling a missing file is a no-op.
    assert!(!uninstall_file(&path).unwrap());

    // First install creates parent dir and writes file.
    assert!(install_file(&path, EXE).unwrap());
    assert!(path.is_file());
    // Second install is idempotent.
    assert!(!install_file(&path, EXE).unwrap());

    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(missing_hooks(&doc).is_empty());

    // Uninstall removes only our entry.
    assert!(uninstall_file(&path).unwrap());
    assert!(!uninstall_file(&path).unwrap());
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(doc, json!({}));

    // Non-object JSON or malformed JSON fails explicitly.
    assert!(install(&json!([]), EXE).is_err());
    assert!(uninstall(&json!("bad")).is_err());
    std::fs::write(&path, "{broken").unwrap();
    assert!(install_file(&path, EXE).is_err());
    assert!(uninstall_file(&path).is_err());
}

#[test]
fn agy_hooks_json_command_is_silent_when_missing_and_handles_spaces() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("missing/cc-moss");
    for kind in HookKind::AGY {
        let out = sh(&hook_command(gone.to_str().unwrap(), kind));
        assert_eq!(out.status.code(), Some(0), "{kind:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{kind:?}");
    }

    let odd = dir.path().join("a'b space");
    std::fs::create_dir(&odd).unwrap();
    let exe = odd.join("cc-moss");
    std::fs::write(&exe, "#!/bin/sh\nprintf '%s ' \"$@\"\n").unwrap();
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&exe)
        .status()
        .unwrap();
    let out = sh(&hook_command(
        exe.to_str().unwrap(),
        HookKind::PreInvocation,
    ));
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "hook --agent agy pre-invocation "
    );
}
