//! Hermetic end-to-end tests for `cc-moss debug` subcommands.
//!
//! All tests isolate `HOME`, `CC_MOSS_CONFIG`, `CC_MOSS_STATE_DIR`, and `CC_MOSS_LOG_DIR`
//! inside a `tempfile::TempDir` and never touch live user directories.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

struct DebugEnv {
    dir: tempfile::TempDir,
}

impl DebugEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("home")).unwrap();
        fs::create_dir_all(dir.path().join("state")).unwrap();
        fs::create_dir_all(dir.path().join("logs")).unwrap();
        Self { dir }
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("conf/cc-moss/config.toml")
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn logs(&self) -> PathBuf {
        self.dir.path().join("logs")
    }

    fn cc(&self, args: &[&str]) -> Output {
        common::bin()
            .env("HOME", self.dir.path().join("home"))
            .env("CC_MOSS_CONFIG", self.config())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_LOG_DIR", self.logs())
            .env("CC_MOSS_NO_UPDATE_CHECK", "1")
            .env("CC_MOSS_HOST_PREFIX", "test-node")
            .env_remove("CC_MOSS_DEBUG")
            .env_remove("CC_MOSS_ROLE")
            .args(args)
            .output()
            .unwrap()
    }

    fn cc_with_env(&self, extra_env: &[(&str, &str)], args: &[&str]) -> Output {
        let mut cmd = common::bin();
        cmd.env("HOME", self.dir.path().join("home"))
            .env("CC_MOSS_CONFIG", self.config())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_LOG_DIR", self.logs())
            .env("CC_MOSS_NO_UPDATE_CHECK", "1")
            .env("CC_MOSS_HOST_PREFIX", "test-node")
            .env_remove("CC_MOSS_DEBUG")
            .env_remove("CC_MOSS_ROLE");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.args(args).output().unwrap()
    }

    fn json_ok(&self, args: &[&str]) -> Value {
        let out = self.cc(args);
        assert!(
            out.status.success(),
            "{args:?} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "{args:?} returned non-JSON ({e}): {}",
                String::from_utf8_lossy(&out.stdout)
            )
        })
    }
}

#[test]
fn debug_status_on_off_lifecycle() {
    let env = DebugEnv::new();

    // Initially off.
    let s0 = env.json_ok(&["debug", "status", "--json"]);
    assert_eq!(s0["schema"], 1);
    assert_eq!(s0["enabled"], false);
    assert_eq!(s0["config_enabled"], false);

    // Enable with 24h TTL + module filter.
    let s1 = env.json_ok(&[
        "debug",
        "on",
        "--ttl",
        "24h",
        "--modules",
        "slack,courier",
        "--json",
    ]);
    assert_eq!(s1["schema"], 1);
    assert_eq!(s1["enabled"], true);
    assert_eq!(s1["config_enabled"], true);
    assert!(
        s1["remaining_secs"].as_u64().unwrap_or(0) > 80_000,
        "expected ~24h TTL remaining: {s1}"
    );
    assert_eq!(s1["modules"], serde_json::json!(["slack", "courier"]));

    // Status reflects active state.
    let s2 = env.json_ok(&["debug", "status", "--json"]);
    assert_eq!(s2["enabled"], true);
    assert_eq!(s2["modules"], serde_json::json!(["slack", "courier"]));

    // Disable debug mode.
    let s3 = env.json_ok(&["debug", "off", "--json"]);
    assert_eq!(s3["schema"], 1);
    assert_eq!(s3["enabled"], false);
    assert_eq!(s3["expires_at_ms"], 0);
}

#[test]
fn debug_emit_and_tail_filtering() {
    let env = DebugEnv::new();
    let _ = env.json_ok(&["debug", "on", "--ttl", "1h", "--json"]);

    let fake_tok = concat!("sk-", "abcdef1234567890abcdef123456");

    let e1 = env.json_ok(&[
        "debug",
        "emit",
        "--component",
        "slack",
        "--level",
        "info",
        "--event",
        "inbound_routed",
        "--trace",
        "01TRACEALPHA",
        "--slot",
        "slot-1",
        "--decision",
        "route",
        "--duration-ms",
        "42",
        "--data",
        r#"{"snippet":"private text","channel":"C01"}"#,
        "--json",
    ]);
    assert_eq!(e1["schema"], 1);
    assert_eq!(e1["ok"], true);
    assert_eq!(e1["recorded"], true);

    let e2 = env.json_ok(&[
        "debug",
        "emit",
        "--component",
        "courier",
        "--level",
        "error",
        "--event",
        "dead_letter",
        "--trace",
        "01TRACEBETA",
        "--slot",
        "slot-2",
        "--decision",
        "fail",
        "--reason",
        &format!("auth failed with {fake_tok}"),
        "--json",
    ]);
    assert_eq!(e2["recorded"], true);

    // Filter by component + trace.
    let out_slack = env.cc(&[
        "debug",
        "tail",
        "--component",
        "slack",
        "--trace",
        "01TRACEALPHA",
        "--json",
    ]);
    assert!(out_slack.status.success());
    let lines: Vec<Value> = String::from_utf8_lossy(&out_slack.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["component"], "slack");
    assert_eq!(lines[0]["event"], "inbound_routed");
    assert_eq!(lines[0]["duration_ms"], 42);
    // Snippets stripped by default.
    assert!(lines[0]["data"].get("snippet").is_none());

    // Filter by level=error and verify secret redaction.
    let out_err = env.cc(&["debug", "tail", "--level", "error", "--json"]);
    assert!(out_err.status.success());
    let err_lines: Vec<Value> = String::from_utf8_lossy(&out_err.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(err_lines.len(), 1);
    assert_eq!(err_lines[0]["component"], "courier");
    let reason = err_lines[0]["reason"].as_str().unwrap();
    assert!(
        !reason.contains(fake_tok),
        "secret leaked into tail: {reason}"
    );
    assert!(
        reason.contains("[REDACTED]"),
        "expected redaction marker: {reason}"
    );
}

#[test]
fn debug_report_aggregates_anomalies_latencies_and_saves_file() {
    let env = DebugEnv::new();
    let _ = env.json_ok(&["debug", "on", "--ttl", "1h", "--json"]);

    for ms in ["15", "35", "95"] {
        let _ = env.json_ok(&[
            "debug",
            "emit",
            "--component",
            "courier",
            "--level",
            "info",
            "--event",
            "delivered",
            "--decision",
            "deliver",
            "--duration-ms",
            ms,
            "--json",
        ]);
    }
    let _ = env.json_ok(&[
        "debug",
        "emit",
        "--component",
        "guard",
        "--level",
        "warn",
        "--event",
        "pre_tool_denied",
        "--decision",
        "deny",
        "--reason",
        "outside workspace",
        "--json",
    ]);

    let rep = env.json_ok(&["debug", "report", "--since", "24h", "--save", "--json"]);
    assert_eq!(rep["schema"], 1);
    assert_eq!(rep["ok"], true);
    let md = rep["markdown"].as_str().unwrap();
    assert!(md.contains("# cc-moss Debug Report"), "{md}");
    assert!(md.contains("pre_tool_denied"), "{md}");
    assert!(md.contains("delivered"), "{md}");

    let saved_path = PathBuf::from(rep["saved_path"].as_str().unwrap());
    assert!(saved_path.exists());
    let mode = fs::metadata(&saved_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "saved report must be 0600, got {mode:o}");

    let report_obj = &rep["report"];
    assert_eq!(report_obj["schema"], 1);
    assert!(!report_obj["top_anomalies"].as_array().unwrap().is_empty());
    assert!(!report_obj["latencies"].as_array().unwrap().is_empty());
}

#[test]
fn debug_bundle_packages_redacted_diagnostics_with_0600_and_never_leaks_secrets() {
    let env = DebugEnv::new();
    let _ = env.json_ok(&["debug", "on", "--ttl", "1h", "--json"]);

    // Seed an event.
    let _ = env.json_ok(&[
        "debug",
        "emit",
        "--component",
        "slack",
        "--level",
        "error",
        "--event",
        "socket_connect_error",
        "--reason",
        "transient eof",
        "--json",
    ]);

    // Seed synthetic daemon state files including sensitive `web-token` (MUST NEVER be bundled).
    let daemon_dir = env.state().join("daemon");
    fs::create_dir_all(&daemon_dir).unwrap();
    let secret_web_token = "deadbeef0123456789abcdef0123456789abcdef0123456789abcdef01234567";
    let fake_slack_tok = concat!("xox", "b-9876543210-1234567890-abcdef123456");
    fs::write(daemon_dir.join("web-token"), secret_web_token).unwrap();
    fs::write(
        daemon_dir.join("status.json"),
        serde_json::json!({
            "running": true,
            "api_key": "must-be-redacted-key"
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        daemon_dir.join("daemon.log"),
        format!("2026-12-16T00:00:00Z error: auth failed {fake_slack_tok}\n"),
    )
    .unwrap();

    // Seed synthetic macOS oslog file with a secret token.
    let oslog_path = env.dir.path().join("sample-oslog.txt");
    fs::write(
        &oslog_path,
        format!("2026-12-16 00:00:01 MossApp token={fake_slack_tok} started\n"),
    )
    .unwrap();

    let res = env.json_ok(&[
        "debug",
        "bundle",
        "--since",
        "24h",
        "--oslog",
        oslog_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(res["schema"], 1);
    assert_eq!(res["ok"], true);
    assert_eq!(res["oslog_included"], true);
    assert!(res["events_included"].as_u64().unwrap() >= 1);
    assert!(res["bytes"].as_u64().unwrap() > 0);

    let archive_path = PathBuf::from(res["path"].as_str().unwrap());
    assert!(archive_path.exists());
    let mode = fs::metadata(&archive_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "bundle archive must be 0600, got {mode:o}");

    // Extract archive and inspect every file for redaction & secret absence.
    let extract_dir = tempfile::tempdir().unwrap();
    let format = res["format"].as_str().unwrap();
    if format == "zip" {
        let status = Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(&archive_path)
            .arg(extract_dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "failed to extract zip bundle");
    } else {
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(&archive_path)
            .arg("-C")
            .arg(extract_dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "failed to extract tar.gz bundle");
    }

    let mut found_manifest = false;
    let mut found_oslog = false;
    let mut found_daemon_log = false;
    let mut found_report_md = false;
    visit_files(extract_dir.path(), &mut |path| {
        let name = path.file_name().unwrap().to_string_lossy();
        assert_ne!(name, "web-token", "web-token MUST NEVER be bundled");
        assert_ne!(name, "registry.db", "registry.db MUST NEVER be bundled");
        assert_ne!(name, "chat.jsonl", "chat.jsonl MUST NEVER be bundled");

        let body = fs::read_to_string(path).unwrap_or_default();
        assert!(
            !body.contains(secret_web_token),
            "web-token secret leaked into {}",
            path.display()
        );
        assert!(
            !body.contains(fake_slack_tok),
            "slack token leaked into {}: {body}",
            path.display()
        );
        assert!(
            !body.contains("must-be-redacted-key"),
            "api_key leaked into {}: {body}",
            path.display()
        );
        if name == "manifest.json" {
            found_manifest = true;
        } else if name == "macos-oslog.txt" {
            found_oslog = true;
            assert!(
                body.contains("[REDACTED]"),
                "oslog should contain [REDACTED]: {body}"
            );
        } else if name == "daemon.log" {
            found_daemon_log = true;
            assert!(
                body.contains("[REDACTED]"),
                "daemon.log should contain [REDACTED]: {body}"
            );
        } else if name == "report.md" {
            found_report_md = true;
        }
    });

    assert!(found_manifest, "manifest.json missing from bundle");
    assert!(found_report_md, "report.md missing from bundle");
    assert!(found_oslog, "macos-oslog.txt missing from bundle");
    assert!(found_daemon_log, "logs/daemon.log missing from bundle");

    // Clean logs + bundles.
    let cleaned = env.json_ok(&["debug", "clean", "--include-bundles", "--json"]);
    assert_eq!(cleaned["schema"], 1);
    assert_eq!(cleaned["ok"], true);
    assert!(cleaned["removed_files"].as_u64().unwrap() >= 2);
    assert!(!archive_path.exists());
}

fn visit_files(dir: &Path, f: &mut impl FnMut(&Path)) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            visit_files(&path, f);
        } else if path.is_file() {
            f(&path);
        }
    }
}

#[test]
fn debug_collect_rejects_unsafe_ssh_hostnames() {
    let env = DebugEnv::new();

    for bad in ["-oProxyCommand=id", "node1;whoami", "node1 $(id)"] {
        let out = env.cc(&["debug", "collect", "--hosts", bad, "--json"]);
        assert!(
            !out.status.success(),
            "expected collect to reject unsafe host `{bad}`"
        );
    }
}

#[test]
fn agent_role_cannot_toggle_debug_mode() {
    let env = DebugEnv::new();

    let on_out = env.cc_with_env(&[("CC_MOSS_ROLE", "moss")], &["debug", "on", "--json"]);
    assert!(
        !on_out.status.success(),
        "agent role must be refused from `debug on`"
    );
    assert!(
        !env.config().exists(),
        "refused `debug on` must not create config.toml"
    );

    let off_out = env.cc_with_env(&[("CC_MOSS_ROLE", "moss")], &["debug", "off", "--json"]);
    assert!(
        !off_out.status.success(),
        "agent role must be refused from `debug off`"
    );
}
