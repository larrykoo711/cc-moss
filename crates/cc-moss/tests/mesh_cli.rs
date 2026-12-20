//! Hermetic end-to-end tests for native pure-SSH cross-device & multi-instance
//! session agent bus (`cc-moss peer`, `cc-moss inbox ingest`, and transparent
//! `cc-moss send <peer>:<slot>` / `#<instance>:<slot>`).
//!
//! All tests run strictly inside `tempfile::TempDir` using an injected mock SSH
//! script via `CC_MOSS_MESH_SSH_BIN` — zero network calls, zero live tmux/HOME
//! access, and zero PII.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use moss_core::mesh::{MeshEnvelope, MESH_ENVELOPE_SCHEMA};
use moss_core::moss::act::read_audit_entries;
use moss_core::slot::now_ms;
use moss_core::slot_inbox::{SlotMessageKind, SlotMessagePriority};
use serde_json::Value;

struct MeshLab {
    dir: tempfile::TempDir,
    ssh_bin: PathBuf,
    ssh_log: PathBuf,
    _procs: Vec<common::FakeProcess>,
}

impl MeshLab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        for node in ["a", "b", "c"] {
            fs::create_dir_all(root.join(node).join("home/.config/cc-moss")).unwrap();
            fs::create_dir_all(root.join(node).join("home/.local/state/cc-moss")).unwrap();
        }
        // Secondary local instance strictly inside workstation-a's HOME.
        fs::create_dir_all(root.join("a/home/.local/state/cc-moss-sandbox")).unwrap();

        let ssh_bin = root.join("mock-ssh");
        let ssh_log = root.join("ssh.log");
        let cc_moss_bin = env!("CARGO_BIN_EXE_cc-moss");

        let script = format!(
            r#"#!/bin/sh
set -eu
ROOT="{root}"
CC_BIN="{cc_bin}"
LOG="{ssh_log}"

printf '%s\n' "$*" >> "$LOG"

# Skip ssh options up to `--`
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--" ]; then
    shift
    break
  fi
  shift
done

if [ "$#" -lt 2 ]; then
  echo "mock-ssh: missing host or remote command" >&2
  exit 255
fi

HOST="$1"
REMOTE_CLI="$2"
shift 2

if [ "$HOST" = "hang-host" ]; then
  exec sleep 30
fi

if [ -f "$ROOT/offline.$HOST" ]; then
  echo "ssh: connect to host $HOST port 22: Operation timed out" >&2
  exit 255
fi

case "$HOST" in
  workstation-a-ssh)
    TARGET_NODE="a"
    PREFIX="workstation-a"
    ;;
  studio-b-ssh)
    TARGET_NODE="b"
    PREFIX="studio-b"
    ;;
  rogue-c-ssh)
    TARGET_NODE="c"
    PREFIX="rogue-c"
    ;;
  *)
    echo "ssh: Could not resolve hostname $HOST" >&2
    exit 255
    ;;
esac

# Validate that remote_cli was passed cleanly (matches our configured cli_path)
if [ "$REMOTE_CLI" != "cc-moss" ] && [ "$REMOTE_CLI" != "$CC_BIN" ]; then
  echo "mock-ssh: unexpected remote cli $REMOTE_CLI" >&2
  exit 127
fi

exec env \
  HOME="$ROOT/$TARGET_NODE/home" \
  CC_MOSS_CONFIG="$ROOT/$TARGET_NODE/home/.config/cc-moss/config.toml" \
  CC_MOSS_STATE_DIR="$ROOT/$TARGET_NODE/home/.local/state/cc-moss" \
  CC_MOSS_HOST_PREFIX="$PREFIX" \
  CC_MOSS_MESH_SSH_BIN="$ROOT/mock-ssh" \
  CC_MOSS_NO_UPDATE_CHECK=1 \
  CC_MOSS_FORBID_LAUNCHCTL=1 \
  CC_MOSS_FORBID_KEYCHAIN=1 \
  CC_MOSS_LANG=en \
  "$CC_BIN" "$@"
"#,
            root = root.display(),
            cc_bin = cc_moss_bin,
            ssh_log = ssh_log.display(),
        );
        fs::write(&ssh_bin, script).unwrap();
        let mut perms = fs::metadata(&ssh_bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&ssh_bin, perms).unwrap();

        let lab = Self {
            dir,
            ssh_bin,
            ssh_log,
            _procs: Vec::new(),
        };
        lab.write_default_configs();
        lab
    }

    fn write_default_configs(&self) {
        let outside_dir = self.dir.path().join("outside-escape");
        fs::create_dir_all(&outside_dir).unwrap();

        // workstation-a config: trusts studio-b, has local instance sandbox, plus blocked/escaped/hang test configs.
        fs::write(
            self.config_of("a"),
            format!(
                r#"[mesh]
device_id = "workstation-a"
instance_id = "default"
ssh_timeout_secs = 3

[peers.studio-b]
ssh_host = "studio-b-ssh"
cli_path = "cc-moss"
allow_inbound = true
allow_outbound = true

[peers.hang-peer]
ssh_host = "hang-host"
cli_path = "cc-moss"
ssh_timeout_secs = 1
allow_inbound = true
allow_outbound = true

[instances.sandbox]
state_dir = "~/.local/state/cc-moss-sandbox"
allow_inbound = true
allow_outbound = true

[instances.blocked]
state_dir = "~/.local/state/cc-moss-sandbox"
allow_inbound = true
allow_outbound = false

[instances.escaped]
state_dir = "{outside}"
allow_inbound = true
allow_outbound = true
"#,
                outside = outside_dir.display()
            ),
        )
        .unwrap();

        // studio-b config: trusts workstation-a ONLY (rogue-c is NOT allowed!).
        fs::write(
            self.config_of("b"),
            r#"[mesh]
device_id = "studio-b"
instance_id = "default"
ssh_timeout_secs = 3
allow_unknown_peers = false

[peers.workstation-a]
ssh_host = "workstation-a-ssh"
cli_path = "cc-moss"
allow_inbound = true
allow_outbound = true
"#,
        )
        .unwrap();

        // rogue-c config: knows studio-b, but studio-b does NOT trust rogue-c.
        fs::write(
            self.config_of("c"),
            r#"[mesh]
device_id = "rogue-c"
instance_id = "default"
ssh_timeout_secs = 3

[peers.studio-b]
ssh_host = "studio-b-ssh"
cli_path = "cc-moss"
allow_inbound = true
allow_outbound = true
"#,
        )
        .unwrap();
    }

    fn home_of(&self, node: &str) -> PathBuf {
        self.dir.path().join(node).join("home")
    }

    fn config_of(&self, node: &str) -> PathBuf {
        self.home_of(node).join(".config/cc-moss/config.toml")
    }

    fn state_of(&self, node: &str) -> PathBuf {
        self.home_of(node).join(".local/state/cc-moss")
    }

    fn sandbox_state(&self) -> PathBuf {
        self.home_of("a").join(".local/state/cc-moss-sandbox")
    }

    fn set_offline(&self, ssh_host: &str, offline: bool) {
        let marker = self.dir.path().join(format!("offline.{ssh_host}"));
        if offline {
            fs::write(&marker, "1").unwrap();
        } else {
            let _ = fs::remove_file(&marker);
        }
    }

    fn clear_ssh_log(&self) {
        let _ = fs::remove_file(&self.ssh_log);
    }

    fn ssh_invocations(&self) -> Vec<String> {
        fs::read_to_string(&self.ssh_log)
            .map(|s| s.lines().map(String::from).collect())
            .unwrap_or_default()
    }

    fn register_slot(&mut self, state_dir: &Path, session_id: &str, name: &str) -> String {
        let proc = common::FakeProcess::spawn();
        let pid = proc.pid();
        common::hook(
            state_dir,
            "session-start",
            &common::start_json(session_id, "startup", Some(name)),
            pid,
        );
        common::said(state_dir, session_id, Some(name), pid);
        self._procs.push(proc);

        let ls = common::ls_json(state_dir, true);
        ls["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .expect("registered slot found")
            .get("id")
            .unwrap()
            .as_str()
            .unwrap()
            .to_string()
    }

    fn run_on(&self, node: &str, args: &[&str]) -> Output {
        self.run_in(
            &self.home_of(node),
            &self.config_of(node),
            &self.state_of(node),
            args,
            None,
        )
    }

    fn run_on_sandbox(&self, args: &[&str]) -> Output {
        self.run_in(
            &self.home_of("a"),
            &self.config_of("a"),
            &self.sandbox_state(),
            args,
            None,
        )
    }

    fn run_in(
        &self,
        home: &Path,
        config: &Path,
        state: &Path,
        args: &[&str],
        stdin_bytes: Option<&[u8]>,
    ) -> Output {
        let mut cmd = common::bin();
        cmd.env("HOME", home)
            .env("CC_MOSS_CONFIG", config)
            .env("CC_MOSS_STATE_DIR", state)
            .env("CC_MOSS_MESH_SSH_BIN", &self.ssh_bin)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if stdin_bytes.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        let mut child = cmd.spawn().unwrap();
        if let Some(bytes) = stdin_bytes {
            child.stdin.take().unwrap().write_all(bytes).unwrap();
        }
        child.wait_with_output().unwrap()
    }

    fn json_ok(&self, node: &str, args: &[&str]) -> Value {
        let out = self.run_on(node, args);
        assert!(
            out.status.success(),
            "node={node} args={args:?} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        parse_json(&out, args)
    }
}

fn parse_json(out: &Output, args: &[&str]) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{args:?} returned non-JSON ({e}):\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

#[test]
fn peer_list_ping_ls_and_direct_cross_device_send() {
    let mut lab = MeshLab::new();
    let slot_a = lab.register_slot(&lab.state_of("a"), "sess-a1", "worker-a");
    let slot_b = lab.register_slot(&lab.state_of("b"), "sess-b1", "worker-b");

    // 1. `peer list --json` lists configured peers & local instances.
    let list = lab.json_ok("a", &["peer", "list", "--json"]);
    assert_eq!(list["schema"], 1);
    assert_eq!(list["ok"], true);
    assert_eq!(list["device_id"], "workstation-a");
    assert_eq!(list["instance_id"], "default");
    assert!(list["peers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "studio-b" && p["ssh_host"] == "studio-b-ssh"));
    assert!(list["instances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["name"] == "sandbox"));

    // 2. `peer ping studio-b --json` measures RTT and remote version.
    let ping = lab.json_ok("a", &["peer", "ping", "studio-b", "--json"]);
    assert_eq!(ping["ok"], true);
    assert_eq!(ping["reachable"], true);
    assert_eq!(ping["peer"], "studio-b");
    assert!(ping["remote_version"].as_str().unwrap().contains("cc-moss"));

    // 3. `peer ls studio-b --json` proxies remote `ls --json` (falls back cleanly to SSH when no WS UDS).
    let pls = lab.json_ok("a", &["peer", "ls", "studio-b", "--json"]);
    assert_eq!(pls["ok"], true);
    assert_eq!(pls["peer"], "studio-b");
    assert_eq!(pls["transport"], "ssh");
    assert!(pls["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["name"] == "worker-b" && s["id"] == slot_b));

    // 4. Transparent `cc-moss send studio-b:worker-b` delivers directly over SSH with
    //    zero-trust demotion (`from_relation == "peer"`, `from_slot_id == null`).
    let sent = lab.json_ok(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--from",
            "lead-a",
            "--priority",
            "urgent",
            "--json",
            "--",
            "run integration tests",
        ],
    );
    assert_eq!(sent["ok"], true);
    assert_eq!(sent["mode"], "peer_direct");
    assert_eq!(sent["transport"], "ssh");
    assert_eq!(sent["status"], "accepted");
    assert_eq!(sent["peer"], "studio-b");
    assert_eq!(sent["remote_slot_id"], slot_b);
    let msg_id = sent["msg_id"].as_str().unwrap().to_string();

    // Verify SSH direct egress audit log accurately records transport="ssh".
    let audit_raw = fs::read_to_string(moss_core::moss::act::audit_path(&lab.state_of("a")))
        .expect("read node a audit log");
    let ssh_audit: Value = audit_raw
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["id"] == msg_id && v["action"] == "mesh_egress_direct")
        .expect("ssh mesh_egress_direct audit entry");
    assert_eq!(ssh_audit["message"], "delivered directly over ssh");
    assert_eq!(ssh_audit["transport"], "ssh");

    let b_inbox = lab.json_ok("b", &["inbox", "list", "worker-b", "--json"]);
    assert_eq!(b_inbox["count"], 1);
    let received = &b_inbox["messages"][0];
    assert_eq!(received["id"], msg_id);
    assert_eq!(received["target_slot_id"], slot_b);
    assert_eq!(received["from_relation"], "peer");
    assert!(received["from_slot_id"].is_null());
    assert_eq!(received["from_name"], "peer:workstation-a/default:lead-a");
    assert_eq!(received["priority"], "urgent");
    assert_eq!(received["text"], "run integration tests");

    // 5. Cross-device `send studio-b:moss` routes into studio-b's Moss inbox with taint_sources.
    let to_moss = lab.json_ok(
        "a",
        &[
            "send",
            "studio-b:moss",
            "--from",
            "watcher-a",
            "--json",
            "--",
            "peer health check",
        ],
    );
    assert_eq!(to_moss["ok"], true);
    assert_eq!(to_moss["mode"], "peer_direct");
    assert_eq!(to_moss["status"], "accepted");

    let b_moss_home = moss_core::moss::home_dir(&lab.state_of("b"));
    let waiting = moss_core::moss::inbox::waiting(&b_moss_home);
    assert_eq!(waiting.len(), 1);
    let moss_msg = waiting[0].1.as_ref().unwrap();
    assert_eq!(moss_msg.from, "peer:workstation-a/default:watcher-a");
    assert_eq!(moss_msg.text, "peer health check");
    assert_eq!(
        moss_msg.taint_sources,
        Some(vec!["peer:workstation-a/default:watcher-a".to_string()])
    );

    // 6. Self-addressed `local:worker-a` and `workstation-a:worker-a` collapse locally with ZERO SSH!
    lab.clear_ssh_log();
    let self_send = lab.json_ok(
        "a",
        &[
            "send",
            "workstation-a:worker-a",
            "--json",
            "--",
            "self ping",
        ],
    );
    assert_eq!(self_send["ok"], true);
    assert_eq!(self_send["mode"], "slot_inbox");
    assert_eq!(self_send["target_slot_id"], slot_a);
    assert!(
        lab.ssh_invocations().is_empty(),
        "self-collapsed send must never invoke SSH"
    );
}

#[test]
fn offline_outbox_dedup_folding_no_queue_and_flush_recovery() {
    let mut lab = MeshLab::new();
    let _slot_b = lab.register_slot(&lab.state_of("b"), "sess-b1", "worker-b");

    // Take studio-b offline.
    lab.set_offline("studio-b-ssh", true);

    // 1. `peer ping` fails cleanly while offline.
    let ping_off = lab.run_on("a", &["peer", "ping", "studio-b", "--json"]);
    assert!(!ping_off.status.success());
    let ping_json = parse_json(&ping_off, &["peer", "ping"]);
    assert_eq!(ping_json["ok"], false);
    assert_eq!(ping_json["reachable"], false);

    // 2. `--no-queue` fails fast without writing to Outbox.
    let no_q = lab.run_on(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--no-queue",
            "--json",
            "--",
            "must not queue",
        ],
    );
    assert!(!no_q.status.success());
    let no_q_json = parse_json(&no_q, &["send", "--no-queue"]);
    assert_eq!(no_q_json["ok"], false);
    assert_eq!(no_q_json["error"], "transport_failed");
    assert_eq!(lab.json_ok("a", &["peer", "outbox", "--json"])["count"], 0);

    // 3. Default send queues in Outbox; second send with same `--dedup-key` folds in place.
    let q1 = lab.json_ok(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--dedup-key",
            "alert:disk",
            "--json",
            "--",
            "disk 88%",
        ],
    );
    assert_eq!(q1["ok"], true);
    assert_eq!(q1["mode"], "peer_outbox_queued");
    assert_eq!(q1["queued"], true);
    assert_eq!(q1["folded"], false);
    assert_eq!(q1["folded_count"], 0);
    assert_eq!(q1["pending_count"], 1);

    let q2 = lab.json_ok(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--dedup-key",
            "alert:disk",
            "--json",
            "--",
            "disk 94%",
        ],
    );
    assert_eq!(q2["ok"], true);
    assert_eq!(q2["mode"], "peer_outbox_queued");
    assert_eq!(q2["queued"], true);
    assert_eq!(q2["folded"], true);
    assert_eq!(q2["folded_count"], 1);
    assert_eq!(q2["pending_count"], 1);

    // 4. Urgent message also queues and sorts ahead of normal in `peer outbox`.
    let q3 = lab.json_ok(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--priority",
            "urgent",
            "--json",
            "--",
            "urgent deploy freeze",
        ],
    );
    assert_eq!(q3["pending_count"], 2);

    let ob = lab.json_ok("a", &["peer", "outbox", "studio-b", "--json"]);
    assert_eq!(ob["count"], 2);
    assert_eq!(ob["envelopes"][0]["priority"], "urgent");
    assert_eq!(ob["envelopes"][1]["text"], "disk 94%");
    assert_eq!(ob["envelopes"][1]["folded_count"], 1);

    // 5. `peer flush` while offline leaves both queued.
    let flush_off = lab.json_ok("a", &["peer", "flush", "studio-b", "--json"]);
    assert_eq!(flush_off["delivered"], 0);
    assert_eq!(flush_off["remaining"], 2);
    assert_eq!(flush_off["unreachable"], 1);

    // 6. Bring studio-b back online and flush -> drains Outbox completely.
    lab.set_offline("studio-b-ssh", false);
    let flush_on = lab.json_ok("a", &["peer", "flush", "studio-b", "--json"]);
    assert_eq!(flush_on["ok"], true);
    assert_eq!(flush_on["delivered"], 2);
    assert_eq!(flush_on["remaining"], 0);
    assert_eq!(flush_on["unreachable"], 0);
    assert_eq!(lab.json_ok("a", &["peer", "outbox", "--json"])["count"], 0);

    let b_inbox = lab.json_ok("b", &["inbox", "list", "worker-b", "--json"]);
    assert_eq!(b_inbox["count"], 2);
    assert_eq!(b_inbox["messages"][0]["text"], "urgent deploy freeze");
    assert_eq!(b_inbox["messages"][1]["text"], "disk 94%");
}

#[test]
fn pull_on_wake_export_ingest_and_ack_cycle() {
    let mut lab = MeshLab::new();
    let _slot_a = lab.register_slot(&lab.state_of("a"), "sess-a1", "worker-a");

    // workstation-a goes to sleep; studio-b queues 2 messages for workstation-a.
    lab.set_offline("workstation-a-ssh", true);
    let _ = lab.json_ok(
        "b",
        &[
            "send",
            "workstation-a:worker-a",
            "--from",
            "watcher-b",
            "--json",
            "--",
            "nightly build passed",
        ],
    );
    let _ = lab.json_ok(
        "b",
        &[
            "send",
            "workstation-a:worker-a",
            "--from",
            "watcher-b",
            "--priority",
            "urgent",
            "--json",
            "--",
            "check canary metrics",
        ],
    );

    let exported = lab.json_ok(
        "b",
        &["peer", "outbox-export", "--for", "workstation-a", "--json"],
    );
    assert_eq!(exported["schema"], 1);
    assert_eq!(exported["for_device"], "workstation-a");
    assert_eq!(exported["count"], 2);

    // workstation-a wakes up and pulls directly from studio-b.
    lab.set_offline("workstation-a-ssh", false);
    let pulled = lab.json_ok("a", &["peer", "pull", "studio-b", "--json"]);
    assert_eq!(pulled["ok"], true);
    assert_eq!(pulled["peer"], "studio-b");
    assert_eq!(pulled["pulled"], 2);
    assert_eq!(pulled["accepted"], 2);
    assert_eq!(pulled["duplicates"], 0);
    assert_eq!(pulled["rejected"], 0);
    assert_eq!(pulled["acked"], 2);

    // Local inbox received both messages demoted to `peer`, and studio-b's Outbox is drained!
    let a_inbox = lab.json_ok("a", &["inbox", "list", "worker-a", "--json"]);
    assert_eq!(a_inbox["count"], 2);
    assert_eq!(a_inbox["messages"][0]["from_relation"], "peer");
    assert!(a_inbox["messages"][0]["from_slot_id"].is_null());
    assert_eq!(
        a_inbox["messages"][0]["from_name"],
        "peer:studio-b/default:watcher-b"
    );
    assert_eq!(lab.json_ok("b", &["peer", "outbox", "--json"])["count"], 0);
}

#[test]
fn security_gates_allowlist_fencing_ttl_duplicate_symlink_and_poison_pill_drop() {
    let mut lab = MeshLab::new();
    let _slot_b = lab.register_slot(&lab.state_of("b"), "sess-b1", "worker-b");

    // 1. Unauthorized peer (rogue-c) is rejected 403 and NEVER queued in Outbox.
    let unauth = lab.run_on(
        "c",
        &["send", "studio-b:worker-b", "--json", "--", "spoofed msg"],
    );
    assert!(!unauth.status.success());
    let unauth_json = parse_json(&unauth, &["send", "unauthorized"]);
    assert_eq!(unauth_json["ok"], false);
    assert_eq!(unauth_json["code"], 403);
    assert_eq!(unauth_json["error"], "unauthorized_peer");
    assert_eq!(lab.json_ok("c", &["peer", "outbox", "--json"])["count"], 0);

    // 2. Non-existent target slot returns 404 and is NEVER queued in Outbox.
    let missing = lab.run_on(
        "a",
        &["send", "studio-b:no-such-slot", "--json", "--", "hello"],
    );
    assert!(!missing.status.success());
    let missing_json = parse_json(&missing, &["send", "missing"]);
    assert_eq!(missing_json["code"], 404);
    assert_eq!(missing_json["error"], "target_not_found");
    assert_eq!(lab.json_ok("a", &["peer", "outbox", "--json"])["count"], 0);

    // 3. Monotonic fencing epoch: epoch 2 accepted, stale epoch 1 rejected 409 (NOT queued!).
    let ep2 = lab.json_ok(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--watchdog-id",
            "fleet-soak",
            "--epoch",
            "2",
            "--json",
            "--",
            "epoch 2 active",
        ],
    );
    assert_eq!(ep2["ok"], true);
    assert_eq!(ep2["mode"], "peer_direct");

    let ep1 = lab.run_on(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--watchdog-id",
            "fleet-soak",
            "--epoch",
            "1",
            "--json",
            "--",
            "stale zombie alert",
        ],
    );
    assert!(!ep1.status.success());
    let ep1_json = parse_json(&ep1, &["send", "stale-epoch"]);
    assert_eq!(ep1_json["code"], 409);
    assert!(ep1_json["error"]
        .as_str()
        .unwrap()
        .starts_with("fencing_rejected"));
    assert_eq!(lab.json_ok("a", &["peer", "outbox", "--json"])["count"], 0);

    // 4. `inbox ingest --envelope <file>`: accept, duplicate idempotency, expired 410, and symlink refusal.
    let now = now_ms();
    let valid_env = MeshEnvelope {
        schema: MESH_ENVELOPE_SCHEMA,
        msg_id: "01JMESHFILE000000000000001".to_string(),
        from_device: "workstation-a".to_string(),
        from_instance: "default".to_string(),
        from_slot: "cli".to_string(),
        to_device: "studio-b".to_string(),
        to_instance: "default".to_string(),
        to_slot: "worker-b".to_string(),
        priority: SlotMessagePriority::Normal,
        kind: SlotMessageKind::Chat,
        text: "from file envelope".to_string(),
        dedup_key: None,
        epoch: None,
        watchdog_id: None,
        created_at_ms: now,
        expires_at_ms: now + 60_000,
        folded_count: 0,
    };
    let env_file = lab.dir.path().join("valid-env.json");
    fs::write(&env_file, serde_json::to_vec(&valid_env).unwrap()).unwrap();

    let first = lab.json_ok(
        "b",
        &[
            "inbox",
            "ingest",
            "--from-peer",
            "workstation-a",
            "--envelope",
            env_file.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(first["ok"], true);
    assert_eq!(first["status"], "accepted");

    let replay = lab.json_ok(
        "b",
        &[
            "inbox",
            "ingest",
            "--from-peer",
            "workstation-a",
            "--envelope",
            env_file.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(replay["ok"], true);
    assert_eq!(replay["status"], "duplicate");

    // Expired envelope returns 410.
    let mut expired_env = valid_env.clone();
    expired_env.msg_id = "01JMESHFILE000000000000002".to_string();
    expired_env.expires_at_ms = now - 1_000;
    let exp_out = lab.run_in(
        &lab.home_of("b"),
        &lab.config_of("b"),
        &lab.state_of("b"),
        &["inbox", "ingest", "--from-peer", "workstation-a", "--json"],
        Some(&serde_json::to_vec(&expired_env).unwrap()),
    );
    assert!(!exp_out.status.success());
    let exp_json = parse_json(&exp_out, &["inbox", "ingest", "expired"]);
    assert_eq!(exp_json["code"], 410);
    assert_eq!(exp_json["reason"], "expired");

    // Symlink `--envelope` is refused by O_NOFOLLOW.
    let sym_env = lab.dir.path().join("sym-env.json");
    symlink(&env_file, &sym_env).unwrap();
    let sym_out = lab.run_on(
        "b",
        &[
            "inbox",
            "ingest",
            "--from-peer",
            "workstation-a",
            "--envelope",
            sym_env.to_str().unwrap(),
            "--json",
        ],
    );
    assert!(!sym_out.status.success());
    let sym_json = parse_json(&sym_out, &["inbox", "ingest", "symlink"]);
    assert_eq!(sym_json["code"], 400);

    // 5. Poison pill drop during `peer flush`: queue stale epoch 1 while studio-b is offline,
    //    then bring studio-b online and flush -> permanently rejected 409 is dropped & audited.
    lab.set_offline("studio-b-ssh", true);
    let queued_stale = lab.json_ok(
        "a",
        &[
            "send",
            "studio-b:worker-b",
            "--watchdog-id",
            "fleet-soak",
            "--epoch",
            "1",
            "--json",
            "--",
            "poison pill stale epoch",
        ],
    );
    assert_eq!(queued_stale["mode"], "peer_outbox_queued");
    assert_eq!(queued_stale["pending_count"], 1);

    lab.set_offline("studio-b-ssh", false);
    let flushed = lab.json_ok("a", &["peer", "flush", "studio-b", "--json"]);
    assert_eq!(flushed["delivered"], 0);
    assert_eq!(flushed["dropped"], 1);
    assert_eq!(flushed["remaining"], 0);

    let a_audits = read_audit_entries(&lab.state_of("a"), 20);
    assert!(
        a_audits
            .iter()
            .any(|e| e.action.as_deref() == Some("mesh_outbox_drop")),
        "expected mesh_outbox_drop audit entry: {a_audits:?}"
    );
    let b_audits = read_audit_entries(&lab.state_of("b"), 20);
    assert!(
        b_audits
            .iter()
            .any(|e| e.action.as_deref() == Some("mesh_ingress_reject")),
        "expected mesh_ingress_reject audit entry: {b_audits:?}"
    );
}

#[test]
fn same_host_multi_instance_delivery_uses_zero_ssh_and_enforces_boundaries() {
    let mut lab = MeshLab::new();
    let sb_slot = lab.register_slot(&lab.sandbox_state(), "sess-sb1", "worker-sb");
    lab.clear_ssh_log();

    // 1. `#sandbox:worker-sb` delivers directly to local instance state_dir with ZERO SSH!
    let res1 = lab.json_ok(
        "a",
        &[
            "send",
            "#sandbox:worker-sb",
            "--from",
            "chief-default",
            "--json",
            "--",
            "hello local sandbox",
        ],
    );
    assert_eq!(res1["ok"], true);
    assert_eq!(res1["mode"], "local_instance");
    assert_eq!(res1["status"], "accepted");
    assert_eq!(res1["instance"], "sandbox");
    assert_eq!(res1["target_slot_id"], sb_slot);
    assert_eq!(res1["relation"], "peer");

    // 2. `workstation-a#sandbox:worker-sb` collapses to LocalInstance with ZERO SSH!
    let res2 = lab.json_ok(
        "a",
        &[
            "send",
            "workstation-a#sandbox:worker-sb",
            "--json",
            "--",
            "second local instance msg",
        ],
    );
    assert_eq!(res2["ok"], true);
    assert_eq!(res2["mode"], "local_instance");

    // 3. `allow_outbound = false` instance is blocked 403.
    let blocked = lab.run_on("a", &["send", "#blocked:worker-sb", "--json", "--", "nope"]);
    assert!(!blocked.status.success());
    let blocked_json = parse_json(&blocked, &["send", "#blocked"]);
    assert_eq!(blocked_json["code"], 403);
    assert_eq!(blocked_json["error"], "outbound_denied");

    // 4. Escaped `state_dir` outside HOME is blocked 403.
    let escaped = lab.run_on("a", &["send", "#escaped:worker-sb", "--json", "--", "nope"]);
    assert!(!escaped.status.success());
    let escaped_json = parse_json(&escaped, &["send", "#escaped"]);
    assert_eq!(escaped_json["code"], 403);
    assert_eq!(escaped_json["error"], "invalid_instance_state_dir");

    // Verify ZERO SSH commands were invoked across all 4 local-instance calls!
    assert!(
        lab.ssh_invocations().is_empty(),
        "local instance delivery must invoke ZERO SSH, saw: {:?}",
        lab.ssh_invocations()
    );

    // Inspect sandbox's durable slot inbox directly.
    let sb_inbox_out = lab.run_on_sandbox(&["inbox", "list", "worker-sb", "--json"]);
    assert!(sb_inbox_out.status.success());
    let sb_inbox = parse_json(&sb_inbox_out, &["inbox", "list"]);
    assert_eq!(sb_inbox["count"], 2);
    assert_eq!(sb_inbox["messages"][0]["from_relation"], "peer");
    assert!(sb_inbox["messages"][0]["from_slot_id"].is_null());
    assert_eq!(
        sb_inbox["messages"][0]["from_name"],
        "instance:default:chief-default"
    );
    assert_eq!(sb_inbox["messages"][0]["text"], "hello local sandbox");
}

#[test]
fn ssh_hard_timeout_kills_hanging_process_and_queues_outbox() {
    let lab = MeshLab::new();

    // `hang-peer` sleeps 30s, configured with `ssh_timeout_secs = 1` -> hard deadline 3s.
    let start = Instant::now();
    let ping = lab.run_on("a", &["peer", "ping", "hang-peer", "--json"]);
    let elapsed = start.elapsed();
    assert!(!ping.status.success());
    assert!(
        elapsed < Duration::from_secs(10),
        "hard deadline must kill hanging ssh well before 30s sleep, took {elapsed:?}"
    );
    let ping_json = parse_json(&ping, &["peer", "ping", "hang-peer"]);
    assert_eq!(ping_json["ok"], false);
    assert_eq!(ping_json["reachable"], false);
    assert!(ping_json["error"]
        .as_str()
        .unwrap()
        .contains("transport_timeout"));

    // Sending to a hanging peer hits timeout and gracefully falls back to Outbox.
    let start2 = Instant::now();
    let sent = lab.json_ok(
        "a",
        &[
            "send",
            "hang-peer:worker-1",
            "--json",
            "--",
            "queued after timeout",
        ],
    );
    let elapsed2 = start2.elapsed();
    assert!(
        elapsed2 < Duration::from_secs(10),
        "send hard deadline took too long: {elapsed2:?}"
    );
    assert_eq!(sent["ok"], true);
    assert_eq!(sent["mode"], "peer_outbox_queued");
    assert_eq!(sent["queued"], true);
    assert!(sent["transport_error"]
        .as_str()
        .unwrap()
        .contains("transport_timeout"));
}

#[test]
fn peer_pair_and_status_keep_psks_out_of_config_toml() {
    let lab = MeshLab::new();
    let psks_file = lab.dir.path().join("isolated-psks.json");

    // 1. Pair studio-b on host A, generating a fresh 64-hex PSK and writing zone + ws_url.
    let mut cmd_a = std::process::Command::new(env!("CARGO_BIN_EXE_cc-moss"));
    cmd_a
        .args([
            "peer",
            "pair",
            "studio-b",
            "--zone",
            "home",
            "--ws-url",
            "ws://100.64.0.10:17421/mesh",
            "--print-psk",
            "--json",
        ])
        .env("HOME", lab.home_of("a"))
        .env("XDG_CONFIG_HOME", lab.home_of("a").join(".config"))
        .env("CC_MOSS_STATE_DIR", lab.state_of("a"))
        .env("CC_MOSS_MESH_PSKS_FILE", &psks_file);
    let out_a = cmd_a.output().expect("run peer pair");
    assert!(
        out_a.status.success(),
        "peer pair failed: {}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    let pair_json = parse_json(&out_a, &["peer", "pair"]);
    let psk = pair_json["psk"].as_str().expect("printed psk");
    assert_eq!(psk.len(), 64);
    assert_eq!(pair_json["ok"], true);
    assert_eq!(pair_json["zone"], "home");
    assert_eq!(pair_json["config_updated"], true);

    // PSK must NEVER be written into config.toml!
    let cfg_raw = std::fs::read_to_string(lab.home_of("a").join(".config/cc-moss/config.toml"))
        .expect("read config.toml");
    assert!(!cfg_raw.contains(psk), "PSK leaked into config.toml!");
    assert!(cfg_raw.contains("zone = \"home\""));
    assert!(cfg_raw.contains("ws://100.64.0.10:17421/mesh"));

    // 2. Import the same PSK via --psk-stdin on host B and verify `peer status --json`.
    let mut cmd_b = std::process::Command::new(env!("CARGO_BIN_EXE_cc-moss"));
    cmd_b
        .args([
            "peer",
            "pair",
            "workstation-a",
            "--zone",
            "home",
            "--psk-stdin",
            "--json",
        ])
        .env("HOME", lab.home_of("b"))
        .env("XDG_CONFIG_HOME", lab.home_of("b").join(".config"))
        .env("CC_MOSS_STATE_DIR", lab.state_of("b"))
        .env("CC_MOSS_MESH_PSKS_FILE", &psks_file)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd_b.spawn().expect("spawn peer pair --psk-stdin");
    use std::io::Write as _;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{psk}\n").as_bytes())
        .unwrap();
    let out_b = child.wait_with_output().unwrap();
    assert!(out_b.status.success());
    let pair_b = parse_json(&out_b, &["peer", "pair", "--psk-stdin"]);
    assert_eq!(pair_b["ok"], true);
    assert_eq!(pair_b["generated"], false);
    assert!(
        pair_b.get("psk").is_none(),
        "must not print psk without --print-psk"
    );

    // 3. `peer status --json` shows psk_configured=true and never leaks the secret.
    let mut cmd_st = std::process::Command::new(env!("CARGO_BIN_EXE_cc-moss"));
    cmd_st
        .args(["peer", "status", "--json"])
        .env("HOME", lab.home_of("a"))
        .env("XDG_CONFIG_HOME", lab.home_of("a").join(".config"))
        .env("CC_MOSS_STATE_DIR", lab.state_of("a"))
        .env("CC_MOSS_MESH_PSKS_FILE", &psks_file);
    let out_st = cmd_st.output().expect("run peer status");
    assert!(out_st.status.success());
    let stdout_st = String::from_utf8_lossy(&out_st.stdout);
    assert!(!stdout_st.contains(psk), "peer status leaked PSK!");
    let st_json = parse_json(&out_st, &["peer", "status"]);
    assert_eq!(st_json["ok"], true);
    assert_eq!(st_json["role"], "sed");
    assert_eq!(st_json["allow_cross_zone_relay"], false);
    let sb = st_json["peers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["peer"] == "studio-b")
        .unwrap();
    assert_eq!(sb["psk_configured"], true);
    assert_eq!(sb["zone"], "home");
    assert!(st_json["routes"].is_array());
}

#[test]
fn doctor_and_ls_json_complete_fast_when_tcc_documents_denied() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = home.join(".local/state/cc-moss");
    let config = home.join(".config/cc-moss/config.toml");
    let docs_proj = home.join("Documents/blocked-project");
    fs::create_dir_all(docs_proj.join(".claude")).unwrap();
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(home.join(".claude")).unwrap();
    fs::write(
        home.join(".claude/settings.json"),
        r#"{"env":{"ANTHROPIC_BASE_URL":"https://relay.example"}}"#,
    )
    .unwrap();
    fs::write(
        docs_proj.join(".claude/settings.json"),
        r#"{"env":{"ANTHROPIC_BASE_URL":"https://project.example"}}"#,
    )
    .unwrap();

    // Register a live Claude session whose cwd is inside ~/Documents.
    let proc = common::FakeProcess::spawn();
    let start_ev = serde_json::json!({
        "session_id": "tcc-fast-sess",
        "source": "startup",
        "cwd": docs_proj.to_string_lossy(),
        "title": "tcc-worker"
    })
    .to_string();
    common::hook(&state, "session-start", &start_ev, proc.pid());

    // Run `cc-moss ls --json` with CC_MOSS_TEST_TCC_DOCUMENTS=deny -> completes in <2s.
    let ls_start = Instant::now();
    let ls_out = common::bin()
        .env("HOME", &home)
        .env("CC_MOSS_CONFIG", &config)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_TEST_TCC_DOCUMENTS", "deny")
        .args(["ls", "--json"])
        .output()
        .expect("run ls --json");
    let ls_elapsed = ls_start.elapsed();
    assert!(
        ls_out.status.success(),
        "ls --json failed: {}",
        String::from_utf8_lossy(&ls_out.stderr)
    );
    assert!(
        ls_elapsed < Duration::from_secs(2),
        "ls --json took {ls_elapsed:?} (>= 2s) when TCC denied"
    );
    let ls_json = parse_json(&ls_out, &["ls", "--json"]);
    assert!(ls_json["sessions"].is_array());

    // Run `cc-moss doctor --json` with CC_MOSS_TEST_TCC_DOCUMENTS=deny -> completes in <2s
    // and reports tcc_documents_access == false without opening ~/Documents settings.
    let doc_start = Instant::now();
    let doc_out = common::bin()
        .env("HOME", &home)
        .env("CC_MOSS_CONFIG", &config)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_TEST_TCC_DOCUMENTS", "deny")
        .args(["doctor", "--json"])
        .output()
        .expect("run doctor --json");
    let doc_elapsed = doc_start.elapsed();
    assert!(
        doc_elapsed < Duration::from_secs(2),
        "doctor --json took {doc_elapsed:?} (>= 2s) when TCC denied"
    );
    let doc_json = parse_json(&doc_out, &["doctor", "--json"]);
    assert_eq!(doc_json["tcc_documents_access"], false);
}
