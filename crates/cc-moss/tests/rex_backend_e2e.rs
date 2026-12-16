//! End-to-end tests for the experimental `RexBackend` (`[multiplexer]` & `--backend rex`)
//! driven entirely against an isolated temp-dir fake `rex` stub via `CC_MOSS_REX_BIN`.
//! Never contacts any host Rex server or user tmux server.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use common::{bin, fixture, wait_for};
use serde_json::{json, Value};

const FAKE_REX_SCRIPT: &str = r#"#!/bin/bash
set -euo pipefail

STUB_DIR="${REX_STUB_DIR:?REX_STUB_DIR must be set}"
mkdir -p "$STUB_DIR/sessions"

# Log every invocation verbatim (tab-separated) for contract assertions.
{
  first=1
  for a in "$@"; do
    if [ "$first" -eq 1 ]; then
      printf '%s' "$a"
      first=0
    else
      printf '\t%s' "$a"
    fi
  done
  printf '\n'
} >> "$STUB_DIR/calls.log"

# Strip leading global flags (-S/--server, --autostart=..., --timeout=...)
SERVER=""
while [ $# -gt 0 ]; do
  case "$1" in
    -S|--server)
      SERVER="$2"
      shift 2
      ;;
    --server=*)
      SERVER="${1#--server=}"
      shift
      ;;
    --autostart|--autostart=*|--timeout=*|--color=*)
      shift
      ;;
    --timeout|--color|-C|--client)
      shift 2
      ;;
    *)
      break
      ;;
  esac
done

SUBCMD="${1:-}"
[ -n "$SUBCMD" ] && shift || true

find_session_by_block() {
  local target_block="$1"
  for d in "$STUB_DIR/sessions"/*; do
    [ -d "$d" ] || continue
    if [ -f "$d/block_id" ] && [ "$(cat "$d/block_id")" = "$target_block" ]; then
      basename "$d"
      return 0
    fi
  done
  return 1
}

case "$SUBCMD" in
  version)
    printf '{"rex_version":"1.0.1","platform":"darwin/arm64","api_revision":31}\n'
    ;;

  new)
    CWD="$PWD"
    LABEL=""
    while [ $# -gt 0 ]; do
      case "$1" in
        --cwd=*) CWD="${1#--cwd=}"; shift ;;
        -c|--cwd) CWD="$2"; shift 2 ;;
        --shell=*) shift ;;
        --shell) shift 2 ;;
        --json|--keep-open|--interactive) shift ;;
        --env|--env=*)
          echo "FORBIDDEN --env passed to rex new" >&2
          exit 99
          ;;
        --) shift; break ;;
        -*) echo "unknown flag $1" >&2; exit 2 ;;
        *)
          if [ -z "$LABEL" ]; then
            LABEL="$1"
          fi
          shift
          ;;
      esac
    done
    if [ $# -eq 0 ]; then
      echo "missing command after --" >&2
      exit 2
    fi
    SEQ_FILE="$STUB_DIR/seq"
    SEQ=0
    [ -f "$SEQ_FILE" ] && SEQ="$(cat "$SEQ_FILE")"
    SEQ=$((SEQ + 1))
    echo "$SEQ" > "$SEQ_FILE"
    SID="session:${SEQ}"
    WID="window:${SEQ}"
    BID="block:${SEQ}"
    SDIR="$STUB_DIR/sessions/$SID"
    mkdir -p "$SDIR"
    printf '%s' "$LABEL" > "$SDIR/label"
    printf '%s' "$BID" > "$SDIR/block_id"
    printf '%s' "$CWD" > "$SDIR/cwd"
    printf '%s' "$SERVER" > "$SDIR/server"
    : > "$SDIR/screen.txt"
    printf '{"records":[]}\n' > "$SDIR/program_status.json"

    (
      cd "$CWD"
      unset TMUX TMUX_PANE
      export REX_BLOCK="$BID"
      export REX_SESSION="$SID"
      exec "$@"
    ) </dev/null >/dev/null 2>&1 &
    CHILD_PID=$!
    printf '%s' "$CHILD_PID" > "$SDIR/pid"
    printf '%s\n' "$CHILD_PID" >> "$STUB_DIR/spawned_pids.log"

    printf '{"session_id":"%s","initial_windows":[{"window_id":"%s","block_ids":["%s"],"revision":1}]}\n' \
      "$SID" "$WID" "$BID"
    ;;

  ls)
    printf '{"sessions":['
    first=1
    for d in "$STUB_DIR/sessions"/*; do
      [ -d "$d" ] || continue
      sid="$(basename "$d")"
      label="$(cat "$d/label")"
      cwd="$(cat "$d/cwd")"
      [ "$first" -eq 1 ] || printf ','
      first=0
      printf '{"session_id":"%s","label":"%s","cwd":"%s","attached":false}' "$sid" "$label" "$cwd"
    done
    printf ']}\n'
    ;;

  send)
    SID=""
    BID=""
    while [ $# -gt 0 ]; do
      case "$1" in
        -s|--session) SID="$2"; shift 2 ;;
        -b|--block) BID="$2"; shift 2 ;;
        --) shift; break ;;
        *) break ;;
      esac
    done
    TEXT="${1:-}"
    if [ -z "$SID" ] && [ -n "$BID" ]; then
      SID="$(find_session_by_block "$BID" || true)"
    fi
    SDIR="$STUB_DIR/sessions/$SID"
    [ -d "$SDIR" ] || { echo "session not found" >&2; exit 1; }
    printf '%s' "$TEXT" >> "$SDIR/screen.txt"
    printf '%s\n' "$TEXT" >> "$SDIR/sent.log"
    ;;

  send-key)
    SID=""
    BID=""
    while [ $# -gt 0 ]; do
      case "$1" in
        -s|--session) SID="$2"; shift 2 ;;
        -b|--block) BID="$2"; shift 2 ;;
        --) shift; break ;;
        *) break ;;
      esac
    done
    KEY="${1:-}"
    if [ -z "$SID" ] && [ -n "$BID" ]; then
      SID="$(find_session_by_block "$BID" || true)"
    fi
    SDIR="$STUB_DIR/sessions/$SID"
    [ -d "$SDIR" ] || { echo "session not found" >&2; exit 1; }
    printf '%s\n' "$KEY" >> "$SDIR/keys.log"
    if [ "$KEY" = "enter" ]; then
      printf '\n' >> "$SDIR/screen.txt"
    fi
    ;;

  capture)
    SID=""
    BID=""
    while [ $# -gt 0 ]; do
      case "$1" in
        -s|--session) SID="$2"; shift 2 ;;
        -b|--block) BID="$2"; shift 2 ;;
        --format=*|--trim|--unwrap) shift ;;
        --format) shift 2 ;;
        *) shift ;;
      esac
    done
    if [ -z "$SID" ] && [ -n "$BID" ]; then
      SID="$(find_session_by_block "$BID" || true)"
    fi
    SDIR="$STUB_DIR/sessions/$SID"
    [ -d "$SDIR" ] || { echo "block not found" >&2; exit 1; }
    cat "$SDIR/screen.txt"
    ;;

  block)
    ACTION="${1:-}"
    shift || true
    if [ "$ACTION" != "call" ]; then
      echo "unsupported block action: $ACTION" >&2
      exit 2
    fi
    SID=""
    BID=""
    METHOD=""
    while [ $# -gt 0 ]; do
      case "$1" in
        -s|--session) SID="$2"; shift 2 ;;
        -b|--block) BID="$2"; shift 2 ;;
        *)
          if [ -z "$METHOD" ]; then
            METHOD="$1"
          fi
          shift
          ;;
      esac
    done
    if [ -z "$SID" ] && [ -n "$BID" ]; then
      SID="$(find_session_by_block "$BID" || true)"
    fi
    SDIR="$STUB_DIR/sessions/$SID"
    [ -d "$SDIR" ] || { echo "block not found" >&2; exit 1; }
    case "$METHOD" in
      process)
        PID="$(cat "$SDIR/pid")"
        printf '{"child":{"pid":%s}}\n' "$PID"
        ;;
      program_status)
        cat "$SDIR/program_status.json"
        ;;
      *)
        echo "unknown block method: $METHOD" >&2
        exit 2
        ;;
    esac
    ;;

  whoami)
    SID="${REX_SESSION:-}"
    if [ -z "$SID" ] && [ -n "${REX_BLOCK:-}" ]; then
      SID="$(find_session_by_block "$REX_BLOCK" || true)"
    fi
    if [ -z "$SID" ]; then
      echo "not in rex session" >&2
      exit 1
    fi
    printf '{"session_id":"%s"}\n' "$SID"
    ;;

  focus)
    SID=""
    while [ $# -gt 0 ]; do
      case "$1" in
        -s|--session) SID="$2"; shift 2 ;;
        --) shift; break ;;
        -b|--block)
          echo "rex focus does not accept -b" >&2
          exit 2
          ;;
        *) break ;;
      esac
    done
    TARGET="${1:-}"
    [ -n "$TARGET" ] || { echo "missing focus target" >&2; exit 2; }
    printf '%s %s\n' "$SID" "$TARGET" >> "$STUB_DIR/focus.log"
    ;;

  kill)
    while [ $# -gt 0 ]; do
      case "$1" in
        --) shift; break ;;
        *) break ;;
      esac
    done
    SID="${1:-}"
    SDIR="$STUB_DIR/sessions/$SID"
    if [ ! -d "$SDIR" ]; then
      echo "session not found" >&2
      exit 1
    fi
    if [ -f "$SDIR/pid" ]; then
      PID="$(cat "$SDIR/pid")"
      kill -TERM "$PID" 2>/dev/null || true
    fi
    rm -rf "$SDIR"
    printf '%s\n' "$SID" >> "$STUB_DIR/killed.log"
    ;;

  *)
    echo "unsupported subcommand: $SUBCMD" >&2
    exit 2
    ;;
esac
"#;

struct RexWorld {
    dir: tempfile::TempDir,
    rex_bin: PathBuf,
    stub_dir: PathBuf,
    claude: PathBuf,
}

impl RexWorld {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let stub_dir = dir.path().join("rex-stub");
        let rex_bin = dir.path().join("bin/rex");
        fs::create_dir_all(rex_bin.parent().unwrap()).unwrap();
        fs::create_dir_all(&stub_dir).unwrap();
        fs::create_dir_all(dir.path().join("work")).unwrap();
        fs::create_dir_all(dir.path().join("home")).unwrap();
        fs::create_dir_all(dir.path().join("fifos")).unwrap();
        fs::create_dir_all(dir.path().join("config/cc-moss")).unwrap();

        fs::write(&rex_bin, FAKE_REX_SCRIPT).unwrap();
        fs::set_permissions(&rex_bin, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            dir.path().join("config/cc-moss/config.toml"),
            "[claude]\ndefault_args = [\"--dangerously-skip-permissions\"]\n",
        )
        .unwrap();

        Self {
            dir,
            rex_bin,
            stub_dir,
            claude: fixture("fake-claude"),
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn config_path(&self) -> PathBuf {
        self.path("config/cc-moss/config.toml")
    }

    fn state(&self) -> PathBuf {
        self.path("state")
    }

    fn cc_moss(&self) -> Command {
        let mut cmd = bin();
        cmd.env("HOME", self.path("home"))
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_CONFIG", self.config_path())
            .env("CC_MOSS_HOST_PREFIX", "host")
            .env("CC_MOSS_CLAUDE_BIN", &self.claude)
            .env("CC_MOSS_BIN", env!("CARGO_BIN_EXE_cc-moss"))
            .env("CC_MOSS_FAKE_DIR", self.path("fifos"))
            .env("CC_MOSS_REX_BIN", &self.rex_bin)
            .env("REX_STUB_DIR", &self.stub_dir);
        cmd
    }

    fn ls_json(&self, all: bool) -> Value {
        let mut cmd = self.cc_moss();
        cmd.args(["ls", "--json"]);
        if all {
            cmd.arg("--all");
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "ls failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("valid ls json")
    }

    fn write_program_status(&self, rex_sid: &str, payload: &Value) {
        let p = self
            .stub_dir
            .join("sessions")
            .join(rex_sid)
            .join("program_status.json");
        fs::write(&p, payload.to_string()).unwrap();
    }
}

impl Drop for RexWorld {
    fn drop(&mut self) {
        let log = self.stub_dir.join("spawned_pids.log");
        if let Ok(text) = fs::read_to_string(&log) {
            for line in text.lines() {
                if let Ok(pid) = line.trim().parse::<i32>() {
                    if pid > 1 {
                        // SAFETY: terminating child processes spawned inside this test sandbox.
                        unsafe {
                            libc::kill(pid, libc::SIGKILL);
                        }
                    }
                }
            }
        }
    }
}

fn find_slot<'a>(ls: &'a Value, name: &str) -> Option<&'a Value> {
    ls["sessions"]
        .as_array()?
        .iter()
        .find(|s| s["name"] == name)
}

#[test]
fn rex_backend_full_lifecycle_and_osc7501_bridge_with_stub() {
    let w = RexWorld::new();

    // 1. Spawn detached Rex session via explicit `--backend rex` and inspect JSON receipt.
    let new_out = w
        .cc_moss()
        .args([
            "new",
            "rex-demo",
            "--backend",
            "rex",
            "--detach",
            "--json",
            "-C",
        ])
        .arg(w.path("work"))
        .output()
        .unwrap();
    assert!(
        new_out.status.success(),
        "new --backend rex failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&new_out.stdout),
        String::from_utf8_lossy(&new_out.stderr)
    );
    let receipt: Value = serde_json::from_slice(&new_out.stdout).unwrap();
    assert_eq!(receipt["schema"], 1);
    assert_eq!(receipt["result"], "starting");
    assert_eq!(receipt["agent"], "claude");
    assert_eq!(receipt["backend"], "rex");
    assert_eq!(receipt["name"], "rex-demo");
    assert!(receipt["tmux"].is_null());
    assert_eq!(receipt["host_handle"]["backend"], "rex");
    let rex_sid = receipt["host_handle"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let rex_bid = receipt["host_handle"]["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(rex_sid, "session:1");
    assert_eq!(rex_bid, "block:1");

    // Verify rex new invocation used --shell=none + --, injected CC_MOSS_HOST_BACKEND=rex
    // via env wrapper, and NEVER passed --env to rex new.
    let calls = fs::read_to_string(w.stub_dir.join("calls.log")).unwrap();
    let new_call = calls
        .lines()
        .find(|l| l.starts_with("new\t"))
        .expect("rex new recorded");
    assert!(new_call.contains("\t--shell=none\t"), "{new_call}");
    assert!(new_call.contains("\t--\t"), "{new_call}");
    assert!(
        new_call.contains("\tCC_MOSS_HOST_BACKEND=rex\t"),
        "rex new must pass CC_MOSS_HOST_BACKEND=rex inside env wrapper: {new_call}"
    );
    assert!(
        !new_call.contains("--env"),
        "must never pass --env: {new_call}"
    );

    // 2. Wait for fake-claude's SessionStart hook to register the Rex slot in registry.db.
    let slot = wait_for(|| {
        let ls = w.ls_json(true);
        let row = find_slot(&ls, "rex-demo")?.clone();
        (row["backend"] == "rex" && row["status"] == "running").then_some(row)
    });
    let slot_id = slot["id"].as_str().unwrap().to_string();
    assert!(slot["tmux"].is_null());

    // Direct SessionStart hook with explicit opt-in (`CC_MOSS_HOST_BACKEND=rex`) under REX_BLOCK
    // must not emit warn_outside_tmux.
    {
        let mut hook_cmd = w.cc_moss();
        hook_cmd
            .env("CC_MOSS_HOST_BACKEND", "rex")
            .env("REX_BLOCK", "block:99")
            .env("REX_SESSION", "session:99")
            .env("CLAUDE_PID", common::dead_pid().to_string())
            .args(["hook", "session-start"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = hook_cmd.spawn().unwrap();
        use std::io::Write;
        let payload = common::start_json("s-rex-nowarn", "startup", Some("nowarn-rex"));
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        let hook_out = child.wait_with_output().unwrap();
        assert!(hook_out.status.success());
        let hook_stdout = String::from_utf8_lossy(&hook_out.stdout);
        assert!(
            hook_stdout.trim().is_empty(),
            "Rex session must not trigger warn_outside_tmux: {hook_stdout}"
        );
    }

    // 3. `cc-moss send` writes to the fake Rex block buffer and presses normalized `enter`.
    let send_out = w
        .cc_moss()
        .args(["send", "rex-demo", "--", "hello from rex"])
        .output()
        .unwrap();
    assert!(
        send_out.status.success(),
        "send failed:\nstderr: {}",
        String::from_utf8_lossy(&send_out.stderr)
    );
    let sent_log = fs::read_to_string(w.stub_dir.join("sessions/session:1/sent.log")).unwrap();
    assert!(
        sent_log.contains("[cc-moss msg #") && sent_log.trim_end().ends_with("hello from rex"),
        "expected enveloped send payload ending with 'hello from rex', got: {sent_log:?}"
    );
    let keys_log = fs::read_to_string(w.stub_dir.join("sessions/session:1/keys.log")).unwrap();
    assert_eq!(keys_log.trim(), "enter");

    // 4. `cc-moss moss inspect` reads back captured screen lines via RexBackend::capture.
    let inspect_out = w
        .cc_moss()
        .args(["moss", "inspect", "rex-demo", "--json"])
        .output()
        .unwrap();
    assert!(
        inspect_out.status.success(),
        "moss inspect failed:\nstderr: {}",
        String::from_utf8_lossy(&inspect_out.stderr)
    );
    let inspect_json: Value = serde_json::from_slice(&inspect_out.stdout).unwrap();
    let tail = inspect_json["tmux_tail"]
        .as_array()
        .expect("captured tail lines from RexBackend");
    assert!(
        tail.iter().any(|l| l == "hello from rex"),
        "expected captured Rex text in tmux_tail: {inspect_json}"
    );

    // `cc-moss suggest` also dispatches through AnyHostBackend without error on Rex slots.
    let suggest_out = w
        .cc_moss()
        .args(["suggest", "rex-demo", "--json"])
        .output()
        .unwrap();
    assert!(
        suggest_out.status.success(),
        "suggest failed:\nstderr: {}",
        String::from_utf8_lossy(&suggest_out.stderr)
    );
    let suggest_json: Value = serde_json::from_slice(&suggest_out.stdout).unwrap();
    assert_eq!(suggest_json["schema"], 1);

    // 5. `cc-moss whoami --json` verifies Tier 2 (`rex_block` via env or whoami fallback),
    //    Tier 1 (`env` verified against REX_BLOCK), and rejects spoofed CC_MOSS_SLOT_ID
    //    (with explicit opt-in `CC_MOSS_HOST_BACKEND=rex`, matching sessions launched by `new --backend rex`).
    let whoami_block = w
        .cc_moss()
        .env("CC_MOSS_HOST_BACKEND", "rex")
        .env("REX_BLOCK", &rex_bid)
        .env("REX_SESSION", &rex_sid)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(whoami_block.status.success());
    let wb: Value = serde_json::from_slice(&whoami_block.stdout).unwrap();
    assert_eq!(wb["managed"], true);
    assert_eq!(wb["matched_by"], "rex_block");
    assert_eq!(wb["backend"], "rex");
    assert_eq!(wb["slot_id"], slot_id);

    // REX_BLOCK alone -> backfills session_id via `rex --autostart=false whoami --json`.
    let whoami_fallback = w
        .cc_moss()
        .env("CC_MOSS_HOST_BACKEND", "rex")
        .env("REX_BLOCK", &rex_bid)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(whoami_fallback.status.success());
    let wf: Value = serde_json::from_slice(&whoami_fallback.stdout).unwrap();
    assert_eq!(wf["managed"], true);
    assert_eq!(wf["matched_by"], "rex_block");
    assert_eq!(wf["slot_id"], slot_id);

    // Tier 1 env verified by matching REX_BLOCK.
    let whoami_env = w
        .cc_moss()
        .env("CC_MOSS_HOST_BACKEND", "rex")
        .env("CC_MOSS_SLOT_ID", &slot_id)
        .env("REX_BLOCK", &rex_bid)
        .env("REX_SESSION", &rex_sid)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(whoami_env.status.success());
    let we: Value = serde_json::from_slice(&whoami_env.stdout).unwrap();
    assert_eq!(we["managed"], true);
    assert_eq!(we["matched_by"], "env");
    assert_eq!(we["backend"], "rex");
    assert_eq!(we["slot_id"], slot_id);

    // Spoofed CC_MOSS_SLOT_ID in an unmanaged Rex block must be rejected.
    let whoami_spoof = w
        .cc_moss()
        .env("CC_MOSS_HOST_BACKEND", "rex")
        .env("CC_MOSS_SLOT_ID", &slot_id)
        .env("REX_BLOCK", "block:999")
        .env("REX_SESSION", "session:999")
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(whoami_spoof.status.success());
    let ws: Value = serde_json::from_slice(&whoami_spoof.stdout).unwrap();
    assert_eq!(ws["managed"], false);

    // 6. OSC 7501 bridge via reconcile (`program_status`):
    //    6a. Poisoned BiDi payload must be rejected (never enters osc_state).
    let now_ms = moss_core::slot::now_ms() + 100;
    w.write_program_status(
        &rex_sid,
        &json!({
            "records": [{
                "id": "",
                "state": "blocked",
                "kind": "permission",
                "msg": "evil\u{202E}spoof",
                "updated_at_ms": now_ms
            }]
        }),
    );
    let ls_poison = w.ls_json(true);
    let row_poison = find_slot(&ls_poison, "rex-demo").unwrap();
    assert_ne!(
        row_poison["activity"]["source"], "osc7501",
        "BiDi-poisoned program_status must be discarded: {row_poison}"
    );

    //    6a2. Missing timestamp (`None`) and far-future clock skew (`now + 1h`) must both be
    //         rejected without pinning `osc_updated_at`.
    w.write_program_status(
        &rex_sid,
        &json!({
            "records": [{
                "id": "",
                "state": "error",
                "app": "claude"
            }]
        }),
    );
    let ls_no_ts = w.ls_json(true);
    let row_no_ts = find_slot(&ls_no_ts, "rex-demo").unwrap();
    assert_ne!(
        row_no_ts["activity"]["source"], "osc7501",
        "program_status without timestamp must be ignored: {row_no_ts}"
    );

    w.write_program_status(
        &rex_sid,
        &json!({
            "records": [{
                "id": "",
                "state": "error",
                "app": "claude",
                "updated_at_ms": moss_core::slot::now_ms() + 3_600_000
            }]
        }),
    );
    let ls_future = w.ls_json(true);
    let row_future = find_slot(&ls_future, "rex-demo").unwrap();
    assert_ne!(
        row_future["activity"]["source"], "osc7501",
        "future-skewed program_status must be ignored: {row_future}"
    );

    //    6a3. Record older than the slot's last_active_at_ms must NOT revive over newer Hook state.
    w.write_program_status(
        &rex_sid,
        &json!({
            "records": [{
                "id": "",
                "state": "error",
                "app": "claude",
                "updated_at_ms": moss_core::slot::now_ms() - 60_000
            }]
        }),
    );
    let ls_older = w.ls_json(true);
    let row_older = find_slot(&ls_older, "rex-demo").unwrap();
    assert_ne!(
        row_older["activity"]["source"], "osc7501",
        "program_status older than last_active_at_ms must not revive: {row_older}"
    );

    //    6b. Valid `working` status syncs cleanly as `osc7501`.
    let ts_work = moss_core::slot::now_ms() + 200;
    w.write_program_status(
        &rex_sid,
        &json!({
            "records": [{
                "id": "",
                "state": "working",
                "app": "claude",
                "updated_at_ms": ts_work
            }]
        }),
    );
    let ls_work = w.ls_json(true);
    let row_work = find_slot(&ls_work, "rex-demo").unwrap();
    assert_eq!(
        row_work["activity"],
        json!({ "state": "working", "source": "osc7501" })
    );

    //    6c. Valid `blocked:permission` status syncs as `osc7501` AND wakes `wait --until attention`.
    let ts_block = moss_core::slot::now_ms() + 300;
    w.write_program_status(
        &rex_sid,
        &json!({
            "records": [{
                "id": "",
                "state": "blocked",
                "kind": "permission",
                "app": "claude",
                "updated_at_ms": ts_block
            }]
        }),
    );
    let ls_block = w.ls_json(true);
    let row_block = find_slot(&ls_block, "rex-demo").unwrap();
    assert_eq!(
        row_block["activity"],
        json!({ "state": "blocked", "reason": "permission", "source": "osc7501" })
    );

    let wait_out = w
        .cc_moss()
        .args([
            "wait",
            "rex-demo",
            "--until",
            "attention",
            "--timeout",
            "2s",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        wait_out.status.success(),
        "wait --until attention failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&wait_out.stdout),
        String::from_utf8_lossy(&wait_out.stderr)
    );
    let wait_json: Value = serde_json::from_slice(&wait_out.stdout).unwrap();
    assert_eq!(wait_json["matched"], true);
    assert_eq!(wait_json["matched_reason"], "attention");
    assert_eq!(
        wait_json["activity"],
        json!({ "state": "blocked", "reason": "permission", "source": "osc7501" })
    );

    // 7. `cc-moss restart` honestly refuses Rex slots with `"unsupported-backend"` (never `"not-in-tmux"`).
    let restart_out = w
        .cc_moss()
        .args(["restart", "rex-demo", "--now", "--json"])
        .output()
        .unwrap();
    let restart_json: Value = serde_json::from_slice(&restart_out.stdout).unwrap();
    let first_restart = &restart_json["results"][0];
    assert_eq!(first_restart["result"], "refused");
    assert_eq!(first_restart["reason"], "unsupported-backend");

    // 8. `cc-moss adopt` refuses already-hosted Rex slots with `"in-rex"`.
    let adopt_out = w
        .cc_moss()
        .args(["adopt", "rex-demo", "--json"])
        .output()
        .unwrap();
    let adopt_json: Value = serde_json::from_slice(&adopt_out.stdout).unwrap();
    assert_eq!(adopt_json["result"], "refused");
    assert_eq!(adopt_json["reason"], "in-rex");

    // 9. `cc-moss attach` executes `rex focus -s session:1 -- block:1` and exits 0.
    let attach_out = w.cc_moss().args(["attach", "rex-demo"]).output().unwrap();
    assert!(
        attach_out.status.success(),
        "attach failed:\nstderr: {}",
        String::from_utf8_lossy(&attach_out.stderr)
    );
    let focus_log = fs::read_to_string(w.stub_dir.join("focus.log")).unwrap();
    assert_eq!(focus_log.trim(), "session:1 block:1");

    // 10. `cc-moss end` closes registry slot FIRST and kills the Rex session via `rex kill -- session:1`.
    let end_out = w
        .cc_moss()
        .args(["end", "rex-demo", "--json"])
        .output()
        .unwrap();
    assert!(
        end_out.status.success(),
        "end failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&end_out.stdout),
        String::from_utf8_lossy(&end_out.stderr)
    );
    let end_json: Value = serde_json::from_slice(&end_out.stdout).unwrap();
    assert_eq!(end_json["results"][0]["ok"], true);
    assert_eq!(end_json["results"][0]["result"], "ended");
    let killed_log = fs::read_to_string(w.stub_dir.join("killed.log")).unwrap();
    assert!(killed_log.lines().any(|l| l == "session:1"), "{killed_log}");

    let ls_after = w.ls_json(true);
    let closed_row = find_slot(&ls_after, "rex-demo").unwrap();
    assert_eq!(closed_row["status"], "closed");
    assert_eq!(closed_row["end_reason"], "closed-by-user");
}

#[test]
fn multiplexer_config_and_doctor_default_tmux_zero_regression() {
    let w = RexWorld::new();

    // 1. Default `tmux` user without `rex` installed: `doctor --json` stays healthy (`ok: true`)
    //    and reports multiplexer.backend == "tmux", rex_installed == false, check status == "note".
    let fake_bin_dir = w.path("fake-tools");
    fs::create_dir_all(&fake_bin_dir).unwrap();
    for tool in ["claude", "tmux", "starship"] {
        let p = fake_bin_dir.join(tool);
        let script = if tool == "tmux" {
            "#!/bin/sh\necho 'tmux 3.5a'\n"
        } else {
            "#!/bin/sh\nexit 0\n"
        };
        fs::write(&p, script).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let clean_path = format!("{}:/usr/bin:/bin", fake_bin_dir.display());
    let run_doctor = |extra: &[(&str, &str)]| -> Value {
        let mut cmd = bin();
        cmd.stdin(std::process::Stdio::null())
            .env("HOME", w.path("home"))
            .env("PATH", &clean_path)
            .env("SHELL", "/bin/zsh")
            .env("CC_MOSS_PLATFORM", "other")
            .env("CC_MOSS_STATE_DIR", w.state())
            .env("CC_MOSS_CONFIG", w.config_path())
            .env("CC_MOSS_SKIP_AGENT_AUTH_PROBE", "1")
            .env_remove("CC_MOSS_CLAUDE_BIN")
            .env_remove("STARSHIP_CONFIG")
            .env_remove("STARSHIP_SHELL");
        for (k, v) in extra {
            cmd.env(k, v);
        }
        let out = cmd.args(["doctor", "--json"]).output().unwrap();
        serde_json::from_slice(&out.stdout).expect("doctor --json output")
    };

    // Install baseline hooks/config so doctor's required checks pass cleanly.
    let install_out = bin()
        .stdin(std::process::Stdio::null())
        .env("HOME", w.path("home"))
        .env("PATH", &clean_path)
        .env("SHELL", "/bin/zsh")
        .env("CC_MOSS_PLATFORM", "other")
        .env("CC_MOSS_STATE_DIR", w.state())
        .env("CC_MOSS_CONFIG", w.config_path())
        .env_remove("CC_MOSS_CLAUDE_BIN")
        .args(["install", "--yes"])
        .output()
        .unwrap();
    assert!(
        install_out.status.success(),
        "install failed: {}",
        String::from_utf8_lossy(&install_out.stderr)
    );

    // 1. Default `tmux` user: even when `CC_MOSS_REX_BIN` points to a real/stub `rex`,
    //    `doctor --json` skips all `rex` probing (zero `rex` calls), stays healthy (`ok: true`),
    //    and reports multiplexer.backend == "tmux", rex_installed == null, check status == "note".
    let doc_default = run_doctor(&[
        ("CC_MOSS_REX_BIN", w.rex_bin.to_str().unwrap()),
        ("REX_STUB_DIR", w.stub_dir.to_str().unwrap()),
    ]);
    assert_eq!(
        doc_default["ok"], true,
        "default tmux must stay ok: {doc_default}"
    );
    assert_eq!(
        doc_default["multiplexer"],
        json!({
            "backend": "tmux",
            "rex_installed": null,
            "rex_version": null,
        })
    );
    let mux_row = doc_default["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "multiplexer")
        .expect("multiplexer check row");
    assert_eq!(mux_row["status"], "note");
    assert!(
        !w.stub_dir.join("calls.log").exists(),
        "default tmux doctor must make ZERO rex calls, saw: {:?}",
        fs::read_to_string(w.stub_dir.join("calls.log"))
    );

    // 2. Configure `[multiplexer] backend = "rex"` via `cc-moss config set`:
    let cfg_set = w
        .cc_moss()
        .args(["config", "set", "multiplexer.backend", "rex"])
        .output()
        .unwrap();
    assert!(
        cfg_set.status.success(),
        "config set failed: {}",
        String::from_utf8_lossy(&cfg_set.stderr)
    );

    // 2a. With `multiplexer.backend = "rex"` and missing `rex`, doctor warns clearly.
    let doc_rex_missing = run_doctor(&[]);
    assert_eq!(doc_rex_missing["multiplexer"]["backend"], "rex");
    assert_eq!(doc_rex_missing["multiplexer"]["rex_installed"], false);
    let mux_warn = doc_rex_missing["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "multiplexer")
        .unwrap();
    assert_eq!(mux_warn["status"], "warn");

    // 2b. With `multiplexer.backend = "rex"` and fake `rex` stub, doctor reports version 1.0.1
    //     and spawns `rex version --json` EXACTLY ONCE (no duplicate probe between checks & JSON).
    let doc_rex_ok = run_doctor(&[
        ("CC_MOSS_REX_BIN", w.rex_bin.to_str().unwrap()),
        ("REX_STUB_DIR", w.stub_dir.to_str().unwrap()),
    ]);
    assert_eq!(
        doc_rex_ok["multiplexer"],
        json!({
            "backend": "rex",
            "rex_installed": true,
            "rex_version": "1.0.1",
        })
    );
    let mux_ok = doc_rex_ok["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "multiplexer")
        .unwrap();
    assert_eq!(mux_ok["status"], "ok");
    let version_calls = fs::read_to_string(w.stub_dir.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|l| *l == "version\t--json")
        .count();
    assert_eq!(
        version_calls, 1,
        "doctor --json must probe `rex version --json` at most once"
    );

    // 3. `cc-moss new` WITHOUT `--backend` obeys `[multiplexer] backend = "rex"`.
    let new_from_cfg = w
        .cc_moss()
        .args(["new", "from-cfg", "--detach", "--json", "-C"])
        .arg(w.path("work"))
        .output()
        .unwrap();
    assert!(
        new_from_cfg.status.success(),
        "new via [multiplexer] failed:\nstderr: {}",
        String::from_utf8_lossy(&new_from_cfg.stderr)
    );
    let receipt: Value = serde_json::from_slice(&new_from_cfg.stdout).unwrap();
    assert_eq!(receipt["backend"], "rex");
    assert_eq!(receipt["host_handle"]["backend"], "rex");

    // Cleanly end the configured Rex session.
    wait_for(|| {
        let ls = w.ls_json(true);
        find_slot(&ls, "from-cfg").cloned()
    });
    let end_cfg = w
        .cc_moss()
        .args(["end", "from-cfg", "--json"])
        .output()
        .unwrap();
    assert!(end_cfg.status.success());

    // 4. Moss status under `[multiplexer] backend = "rex"` never invokes `rex`
    //    (Moss stays strictly on isolated tmux).
    let calls_before_moss = fs::read_to_string(w.stub_dir.join("calls.log")).unwrap_or_default();
    let moss_status = w
        .cc_moss()
        .args(["moss", "status", "--json"])
        .output()
        .unwrap();
    assert!(moss_status.status.success());
    let calls_after_moss = fs::read_to_string(w.stub_dir.join("calls.log")).unwrap_or_default();
    assert_eq!(
        calls_before_moss, calls_after_moss,
        "Moss daemon inspection must never call rex"
    );
}

fn run_hook_with_env(
    w: &RexWorld,
    event: &str,
    payload: &str,
    pid: u32,
    extra_env: &[(&str, &str)],
) -> std::process::Output {
    use std::io::Write;
    let mut cmd = w.cc_moss();
    cmd.env("CLAUDE_PID", pid.to_string());
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.args(["hook", event])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "hook {event} failed: {out:?}");
    out
}

#[test]
fn rex_opt_in_isolation_default_tmux_ignores_rex_block_without_opt_in() {
    let w = RexWorld::new();
    let proc = common::FakeProcess::spawn();
    let pid = proc.pid().unwrap();

    // 1. Default `tmux` config + REX_BLOCK ONLY (no CC_MOSS_HOST_BACKEND=rex):
    //    hook must NOT invoke `rex`, slot stays backend=="tmux" with no tmux handle,
    //    warn_outside_tmux is emitted, whoami does NOT invoke `rex`, and `end` never kills rex.
    let hook_out = run_hook_with_env(
        &w,
        "session-start",
        &common::start_json("s-plain-rex-tab", "startup", Some("plain-rex-tab")),
        pid,
        &[("REX_BLOCK", "block:tab-1")],
    );
    let hook_stdout = String::from_utf8_lossy(&hook_out.stdout);
    assert!(
        hook_stdout.contains("not in tmux"),
        "ordinary Rex.app tab under default tmux must keep non-tmux guidance: {hook_stdout}"
    );
    assert!(
        !w.stub_dir.join("calls.log").exists(),
        "default tmux hook with only REX_BLOCK must make ZERO rex calls"
    );

    let ls = w.ls_json(true);
    let row = find_slot(&ls, "plain-rex-tab").expect("slot registered");
    assert_eq!(row["backend"], "tmux");
    assert!(row["tmux"].is_null());

    // whoami under default tmux + only REX_BLOCK must also make ZERO rex calls.
    let who = w
        .cc_moss()
        .env("REX_BLOCK", "block:tab-1")
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(who.status.success());
    let who_json: Value = serde_json::from_slice(&who.stdout).unwrap();
    assert_eq!(who_json["managed"], false);
    assert!(
        !w.stub_dir.join("calls.log").exists(),
        "default tmux whoami with only REX_BLOCK must make ZERO rex calls"
    );

    // `cc-moss end` stops the session cleanly without ever invoking `rex kill`.
    let end_out = w
        .cc_moss()
        .args(["end", "plain-rex-tab", "--json"])
        .output()
        .unwrap();
    assert!(end_out.status.success(), "{end_out:?}");
    assert!(
        !w.stub_dir.join("calls.log").exists(),
        "ending a non-opt-in slot in a Rex.app tab must NEVER invoke rex"
    );
}

#[test]
fn rex_opt_in_isolation_new_backend_rex_and_config_opt_in_and_nested_tmux() {
    let w = RexWorld::new();

    // 2. Default `tmux` config + `new --backend rex` injects `CC_MOSS_HOST_BACKEND=rex`:
    //    hook and whoami recognize backend == "rex".
    let new_out = w
        .cc_moss()
        .args([
            "new",
            "optin-cli",
            "--backend",
            "rex",
            "--detach",
            "--json",
            "-C",
        ])
        .arg(w.path("work"))
        .output()
        .unwrap();
    assert!(new_out.status.success(), "{new_out:?}");
    let receipt: Value = serde_json::from_slice(&new_out.stdout).unwrap();
    let rex_sid = receipt["host_handle"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let rex_bid = receipt["host_handle"]["pane_id"]
        .as_str()
        .unwrap()
        .to_string();

    let slot = wait_for(|| {
        let ls = w.ls_json(true);
        let row = find_slot(&ls, "optin-cli")?.clone();
        (row["backend"] == "rex" && row["status"] == "running").then_some(row)
    });
    let optin_slot_id = slot["id"].as_str().unwrap().to_string();

    let who_optin = w
        .cc_moss()
        .env("CC_MOSS_HOST_BACKEND", "rex")
        .env("REX_BLOCK", &rex_bid)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(who_optin.status.success());
    let who_optin_json: Value = serde_json::from_slice(&who_optin.stdout).unwrap();
    assert_eq!(who_optin_json["managed"], true);
    assert_eq!(who_optin_json["backend"], "rex");
    assert_eq!(who_optin_json["matched_by"], "rex_block");
    assert_eq!(who_optin_json["slot_id"], optin_slot_id);

    // 3. `[multiplexer] backend = "rex"` + `REX_BLOCK` (without CC_MOSS_HOST_BACKEND):
    //    hook and whoami recognize backend == "rex".
    let cfg_out = w
        .cc_moss()
        .args(["config", "set", "multiplexer.backend", "rex"])
        .output()
        .unwrap();
    assert!(cfg_out.status.success());

    let proc_cfg = common::FakeProcess::spawn();
    let cfg_hook = run_hook_with_env(
        &w,
        "session-start",
        &common::start_json("s-cfg-rex", "startup", Some("cfg-rex")),
        proc_cfg.pid().unwrap(),
        &[("REX_BLOCK", &rex_bid)],
    );
    assert!(
        String::from_utf8_lossy(&cfg_hook.stdout).trim().is_empty(),
        "configured rex backend must not emit warn_outside_tmux"
    );
    let ls_cfg = w.ls_json(true);
    let cfg_row = find_slot(&ls_cfg, "cfg-rex").expect("cfg-rex slot");
    assert_eq!(cfg_row["backend"], "rex");

    let who_cfg = w
        .cc_moss()
        .env("REX_BLOCK", &rex_bid)
        .env("REX_SESSION", &rex_sid)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(who_cfg.status.success());
    let who_cfg_json: Value = serde_json::from_slice(&who_cfg.stdout).unwrap();
    assert_eq!(who_cfg_json["managed"], true);
    assert_eq!(who_cfg_json["backend"], "rex");
    assert_eq!(who_cfg_json["matched_by"], "rex_block");

    // 4. `TMUX` + `TMUX_PANE` + `REX_BLOCK` (tmux nested inside Rex.app, even with
    //    `multiplexer.backend = "rex"` and `CC_MOSS_HOST_BACKEND=rex`):
    //    `whoami` MUST skip `rex whoami` with ZERO rex subprocess calls.
    let calls_before = fs::read_to_string(w.stub_dir.join("calls.log")).unwrap_or_default();
    let who_nested = w
        .cc_moss()
        .env("TMUX", "/tmp/nonexistent-nested-tmux-sock,12345,0")
        .env("TMUX_PANE", "%7")
        .env("REX_BLOCK", &rex_bid)
        .env("CC_MOSS_HOST_BACKEND", "rex")
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(who_nested.status.success());
    let calls_after = fs::read_to_string(w.stub_dir.join("calls.log")).unwrap_or_default();
    assert_eq!(
        calls_before, calls_after,
        "whoami inside tmux (TMUX + TMUX_PANE set) must skip rex whoami completely"
    );

    // Cleanly tear down spawned rex session.
    let end_out = w
        .cc_moss()
        .args(["end", "optin-cli", "--json"])
        .output()
        .unwrap();
    assert!(end_out.status.success());
}
