//! Native pure-SSH cross-device & multi-instance session agent bus CLI (`cc-moss peer`,
//! `cc-moss inbox ingest`, and transparent `PeerRouter` for `cc-moss send`).
//!
//! Architecture & security invariants:
//! - Zero shell string concatenation: SSH is always invoked via `Command::new(ssh_bin)`
//!   with explicit argv, validated `ssh_host` / `cli_path` / remote tokens, and
//!   envelope JSON passed strictly over **stdin**.
//! - Bounded output capture + hard wall-clock deadline (`timeout_secs + 2s`) that
//!   kills and reaps hanging SSH children cleanly.
//! - Embedded fail-closed `IngressGuard` (`inbox ingest`) enforcing provenance match,
//!   peer/instance allowlists (`403`), TTL expiry (`410`), monotonic fencing `epoch`
//!   (`409`), idempotent `msg_id` dedup, and zero-trust demotion to
//!   `SenderRelation::Peer` (`from_slot_id = None`).
//! - Explicit remote rejections (`400`/`403`/`404`/`409`/`410`) are NEVER queued in
//!   the local Outbox; only SSH transport/timeout failures queue (unless `--no-queue`).
//! - Same-host multi-instance routing (`#<instance>:<slot>`) delivers in-process with
//!   ZERO SSH after strict `resolve_local_instance_state_dir` containment checks.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::config::{Config, PeerConfig};
use moss_core::fs_atomic::{ensure_private_dir, read_no_follow};
use moss_core::mesh::{
    evaluate_and_record_ingress, outbox_ack, outbox_enqueue, outbox_export_for_device, outbox_list,
    outbox_list_peers, resolve_local_instance_state_dir, validate_slug, validate_ssh_host,
    IngressDecision, MeshAddress, MeshEnvelope, DEFAULT_MESH_TTL_SECS, MAX_ENVELOPE_BYTES,
    MESH_ENVELOPE_SCHEMA,
};
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::moss::inbox as moss_inbox;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, rfc3339, Slot, Status};
use moss_core::slot_inbox::{self, SlotMessageKind};
use moss_core::{moss, proc, store_dir};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::send::SendOptions;
use super::slot_courier;

pub const JSON_SCHEMA: u32 = 1;

/// Maximum bytes read from a single SSH command's stdout or stderr (4 MiB).
const MAX_SSH_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum literal template length for `<state_dir>/mesh/ssh-%C` so that after
/// OpenSSH expands `%C` (40 hex chars, +38) and appends a temporary bind suffix
/// (+17), the final Unix domain socket path stays strictly within macOS's
/// 104-byte `sun_path` limit (48 + 55 = 103).
const MAX_CONTROL_PATH_TEMPLATE_LEN: usize = 48;
/// Maximum `msg_id` values acknowledged per remote `peer outbox-ack` SSH call.
const MAX_ACK_IDS_PER_CALL: usize = 50;
/// Polling sleep between `child.try_wait()` checks for the SSH hard deadline.
const SSH_POLL_INTERVAL: Duration = Duration::from_millis(20);
/// Maximum length of a remote `cli_path` executable string.
const MAX_REMOTE_CLI_LEN: usize = 256;

/// Subcommand dispatch enum for `cc-moss peer`.
pub enum PeerAction {
    List {
        json: bool,
    },
    Ping {
        peer: String,
        json: bool,
    },
    Ls {
        peer: String,
        all: bool,
        json: bool,
    },
    Outbox {
        peer: Option<String>,
        json: bool,
    },
    Flush {
        peer: Option<String>,
        json: bool,
    },
    Pull {
        peer: String,
        json: bool,
    },
    OutboxExport {
        for_device: String,
        json: bool,
    },
    OutboxAck {
        for_device: String,
        ids: String,
        json: bool,
    },
    Status {
        json: bool,
    },
    Pair {
        peer: String,
        zone: Option<String>,
        ws_url: Option<String>,
        psk_stdin: bool,
        print_psk: bool,
        json: bool,
    },
}

/// Result of running embedded `IngressGuard` delivery against a local `state_dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestOutcome {
    Accepted {
        msg_id: String,
        target: String,
        target_slot_id: Option<String>,
        delivery_status: String,
        from: String,
        relation: String,
    },
    Duplicate {
        msg_id: String,
    },
    Rejected {
        code: u16,
        reason: String,
        msg_id: Option<String>,
    },
}

/// Transport that actually delivered a remote peer message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryTransport {
    Ws,
    Ssh,
}

impl DeliveryTransport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ws => "ws",
            Self::Ssh => "ssh",
        }
    }

    pub fn direct_audit_message(self) -> &'static str {
        match self {
            Self::Ws => "delivered directly over ws",
            Self::Ssh => "delivered directly over ssh",
        }
    }
}

/// Classification of a single direct P2P WebSocket or SSH `inbox ingest` attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteDeliveryOutcome {
    Accepted {
        status: String,
        remote_slot_id: Option<String>,
        delivery_status: Option<String>,
        transport: DeliveryTransport,
    },
    ExplicitReject {
        code: u16,
        reason: String,
    },
    TransportError(String),
}

/// Per-peer summary produced by [`flush_one_peer`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PeerFlushItem {
    pub peer: String,
    pub reachable: bool,
    pub delivered: usize,
    pub duplicates: usize,
    pub dropped: usize,
    pub deferred_404: usize,
    pub remaining: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Summary produced by [`pull_from_peer`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PeerPullSummary {
    pub peer: String,
    pub pulled: usize,
    pub accepted: usize,
    pub duplicates: usize,
    pub rejected: usize,
    pub deferred_404: usize,
    pub acked: usize,
}

#[derive(Debug)]
struct SshExecOutput {
    exit_code: Option<i32>,
    success: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    elapsed_ms: u64,
}

#[derive(Debug, Clone)]
enum SshTransportError {
    InvalidConfig(String),
    SpawnFailed(String),
    Timeout { timeout_secs: u64 },
}

impl std::fmt::Display for SshTransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid_ssh_config: {msg}"),
            Self::SpawnFailed(msg) => write!(f, "ssh_spawn_failed: {msg}"),
            Self::Timeout { timeout_secs } => {
                write!(
                    f,
                    "transport_timeout: ssh exceeded {timeout_secs}s deadline"
                )
            }
        }
    }
}

// ------------------------------------------------------------------ SSH Transport

fn ssh_executable() -> String {
    std::env::var("CC_MOSS_MESH_SSH_BIN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ssh".to_string())
}

/// Validate `[peers.<name>] cli_path`: non-empty, <= 256 bytes, no leading `-`,
/// no `..`, and only shell-safe path characters `[a-zA-Z0-9._/-]`.
pub(crate) fn validate_remote_cli(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > MAX_REMOTE_CLI_LEN {
        bail!("invalid remote cli_path `{raw}`: length must be 1..={MAX_REMOTE_CLI_LEN}");
    }
    if raw.starts_with('-') {
        bail!("invalid remote cli_path `{raw}`: must not start with `-`");
    }
    if raw.contains("..") {
        bail!("invalid remote cli_path `{raw}`: `..` is not allowed");
    }
    if !raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
    {
        bail!("invalid remote cli_path `{raw}`: contains disallowed or shell metacharacters");
    }
    Ok(raw)
}

/// Validate a single remote CLI argument sent over SSH.
///
/// OpenSSH joins remote command tokens with spaces for the remote login shell,
/// so every token must be strictly ASCII `[a-zA-Z0-9._/,:-]` with zero spaces,
/// quotes, or shell metacharacters.
pub(crate) fn validate_remote_arg(arg: &str) -> Result<&str> {
    if arg.is_empty() {
        bail!("remote ssh argument cannot be empty");
    }
    if !arg
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b',' | b':'))
    {
        bail!("remote ssh argument `{arg}` contains disallowed characters");
    }
    Ok(arg)
}

/// Return `<state_dir>/mesh/ssh-%C` when it safely fits inside macOS's 104-byte
/// Unix domain socket `sun_path` limit (accounting for `%C` 40-char expansion
/// plus OpenSSH's temporary bind suffix) and contains no literal `%` in its
/// directory prefix. Otherwise returns `None` so SSH skips ControlMaster cleanly.
pub(crate) fn control_path_if_fits(state_dir: &Path) -> Option<PathBuf> {
    if !state_dir.is_absolute() {
        return None;
    }
    let mesh_dir = state_dir.join("mesh");
    if ensure_private_dir(&mesh_dir).is_err() {
        return None;
    }
    let dir_str = mesh_dir.to_str()?;
    if dir_str.contains('%') || dir_str.chars().any(char::is_control) {
        return None;
    }
    let candidate = mesh_dir.join("ssh-%C");
    let cand_str = candidate.to_str()?;
    if cand_str.len() <= MAX_CONTROL_PATH_TEMPLATE_LEN {
        Some(candidate)
    } else {
        None
    }
}

fn read_capped_stream<R: Read>(reader: R, max_bytes: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = reader.take(max_bytes as u64).read_to_end(&mut buf);
    buf
}

fn run_ssh_command(
    state_dir: &Path,
    ssh_host: &str,
    remote_cli: &str,
    remote_args: &[&str],
    stdin_bytes: Option<&[u8]>,
    timeout_secs: u64,
) -> std::result::Result<SshExecOutput, SshTransportError> {
    let valid_host =
        validate_ssh_host(ssh_host).map_err(|e| SshTransportError::InvalidConfig(e.to_string()))?;
    let valid_cli = validate_remote_cli(remote_cli)
        .map_err(|e| SshTransportError::InvalidConfig(e.to_string()))?;
    for arg in remote_args {
        validate_remote_arg(arg).map_err(|e| SshTransportError::InvalidConfig(e.to_string()))?;
    }

    if state_dir.is_absolute() {
        let _ = ensure_private_dir(&state_dir.join("mesh"));
    }

    let ssh_bin = ssh_executable();
    let mut cmd = Command::new(&ssh_bin);
    cmd.args([
        "-o",
        "BatchMode=yes",
        "-o",
        &format!("ConnectTimeout={timeout_secs}"),
        "-o",
        "ServerAliveInterval=5",
        "-o",
        "ServerAliveCountMax=1",
    ]);

    if let Some(cp) = control_path_if_fits(state_dir) {
        cmd.args([
            "-o",
            "ControlMaster=auto",
            "-o",
            "ControlPersist=60",
            "-o",
            &format!("ControlPath={}", cp.display()),
        ]);
    }

    cmd.arg("--").arg(valid_host).arg(valid_cli);
    cmd.args(remote_args);

    if stdin_bytes.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| SshTransportError::SpawnFailed(format!("{ssh_bin}: {e}")))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdin_pipe = child.stdin.take();

    // Write stdin in a dedicated thread so large envelopes (up to 256 KiB, larger
    // than macOS's 64 KiB pipe buffer) never deadlock waiting for child output.
    let stdin_handle = if let (Some(mut pipe), Some(payload)) = (stdin_pipe, stdin_bytes) {
        let owned = payload.to_vec();
        Some(std::thread::spawn(move || {
            let _ = pipe.write_all(&owned);
            let _ = pipe.flush();
            drop(pipe);
        }))
    } else {
        None
    };

    let stdout_handle = std::thread::spawn(move || {
        stdout_pipe
            .map(|p| read_capped_stream(p, MAX_SSH_OUTPUT_BYTES))
            .unwrap_or_default()
    });
    let stderr_handle = std::thread::spawn(move || {
        stderr_pipe
            .map(|p| read_capped_stream(p, MAX_SSH_OUTPUT_BYTES))
            .unwrap_or_default()
    });

    let hard_timeout_secs = timeout_secs.saturating_add(2);
    let deadline = started + Duration::from_secs(hard_timeout_secs);

    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Detach reader/writer threads on timeout so a stray grandchild
                    // holding stdout open can never stall the caller past deadline.
                    return Err(SshTransportError::Timeout {
                        timeout_secs: hard_timeout_secs,
                    });
                }
                std::thread::sleep(SSH_POLL_INTERVAL);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(SshTransportError::SpawnFailed(format!("wait ssh: {e}")));
            }
        }
    };

    if let Some(h) = stdin_handle {
        let _ = h.join();
    }
    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    let elapsed_ms = started.elapsed().as_millis() as u64;

    Ok(SshExecOutput {
        exit_code: status.code(),
        success: status.success(),
        stdout,
        stderr,
        elapsed_ms,
    })
}

fn parse_json_response(stdout: &[u8]) -> Option<Value> {
    if let Ok(v) = serde_json::from_slice::<Value>(stdout) {
        if v.is_object() {
            return Some(v);
        }
    }
    let text = std::str::from_utf8(stdout).ok()?;
    for line in text.lines().rev() {
        let trimmed = line.trim();
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
                if v.is_object() {
                    return Some(v);
                }
            }
        }
    }
    None
}

// ------------------------------------------------------------------ Helpers

pub(crate) fn effective_device_slug(cfg: &Config) -> String {
    let raw = cfg.mesh.effective_device_id();
    if validate_slug(&raw).is_ok() {
        return raw;
    }
    let mut cleaned = String::with_capacity(raw.len().min(64));
    let mut prev_dot = false;
    for ch in raw.chars() {
        let mapped = if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            ch
        } else {
            '-'
        };
        if mapped == '.' && prev_dot {
            continue;
        }
        prev_dot = mapped == '.';
        if cleaned.is_empty() && !mapped.is_ascii_alphanumeric() {
            continue;
        }
        if cleaned.len() >= 64 {
            break;
        }
        cleaned.push(mapped);
    }
    if validate_slug(&cleaned).is_ok() {
        cleaned
    } else {
        "local".to_string()
    }
}

pub(crate) fn sanitize_sender_slot(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "cli".to_string();
    }
    let mut out = String::with_capacity(trimmed.len().min(128));
    let mut prev_dot = false;
    for ch in trimmed.chars() {
        if ch.is_control() {
            continue;
        }
        let mapped = match ch {
            '/' | '\\' | ':' => '_',
            other => other,
        };
        if mapped == '.' && prev_dot {
            continue;
        }
        prev_dot = mapped == '.';
        if out.len() + mapped.len_utf8() > 128 {
            break;
        }
        out.push(mapped);
    }
    let out = out.trim();
    if out.is_empty() || out == "." || out == ".." {
        "cli".to_string()
    } else {
        out.to_string()
    }
}

fn detect_mesh_sender_slot(state_dir: &Path, from_override: Option<&str>) -> String {
    if let Some(over) = from_override.map(str::trim).filter(|s| !s.is_empty()) {
        return sanitize_sender_slot(over);
    }
    if std::env::var(moss::ROLE_ENV).ok().as_deref() == Some(moss::ROLE) {
        return "moss".to_string();
    }
    let db = state_dir.join("registry.db");
    if db.exists() {
        if let Ok(registry) = Registry::open_read_only(&db) {
            if let Ok(slots) = registry.slots() {
                let probe = super::whoami::probe_current_process();
                if let Some((slot, _)) = super::whoami::resolve_self(&slots, &probe, proc::is_alive)
                {
                    let label = slot
                        .name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&slot.slot_id);
                    return sanitize_sender_slot(label);
                }
            }
        }
    }
    for key in ["CC_MOSS_SESSION_NAME", "CC_MOSS_SLOT", "CC_MOSS_SLOT_ID"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return sanitize_sender_slot(trimmed);
            }
        }
    }
    "cli".to_string()
}

struct MeshAudit<'a> {
    by: &'a str,
    action: &'a str,
    msg_id: Option<&'a str>,
    outcome: &'a str,
    message: &'a str,
    extra: Value,
}

fn record_mesh_audit(state_dir: &Path, now: i64, entry: MeshAudit<'_>) {
    if !state_dir.is_absolute() {
        return;
    }
    if ensure_private_dir(state_dir).is_err() {
        return;
    }
    let mut obj = serde_json::Map::new();
    obj.insert("schema".into(), json!(1));
    obj.insert("at".into(), json!(rfc3339(now)));
    obj.insert("by".into(), json!(entry.by));
    obj.insert("action".into(), json!(entry.action));
    if let Some(id) = entry.msg_id {
        obj.insert("id".into(), json!(id));
    }
    obj.insert("outcome".into(), json!(entry.outcome));
    obj.insert("message".into(), json!(entry.message));
    if let Some(map) = entry.extra.as_object() {
        for (k, v) in map {
            obj.insert(k.clone(), v.clone());
        }
    }
    let _ = append_audit(&audit_path(state_dir), &Value::Object(obj).to_string());
}

fn home_dir_path() -> Result<PathBuf> {
    let raw = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .context("HOME is not set")?;
    let p = PathBuf::from(raw);
    if !p.is_absolute() {
        bail!("HOME `{}` must be an absolute path", p.display());
    }
    Ok(p)
}

fn load_instance_config_or_fallback(target_state_dir: &Path, fallback: &Config) -> Config {
    let candidate = target_state_dir.join("config.toml");
    let clone_fallback = || Config {
        mesh: fallback.mesh.clone(),
        peers: fallback.peers.clone(),
        instances: fallback.instances.clone(),
        ..Config::default()
    };
    let Ok(meta) = std::fs::symlink_metadata(&candidate) else {
        return clone_fallback();
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return clone_fallback();
    }
    Config::load_from(&candidate).unwrap_or_else(|_| clone_fallback())
}

fn is_mesh_moss_target(slot_name: &str) -> bool {
    let trimmed = slot_name.trim();
    trimmed.eq_ignore_ascii_case("moss") || trimmed.eq_ignore_ascii_case("moss-kube")
}

// ------------------------------------------------------------------ Embedded IngressGuard

/// Run the embedded fail-closed `IngressGuard` and deliver accepted envelopes into
/// `state_dir` (either Moss's durable inbox or the target slot's durable inbox).
pub fn ingest_into_state_dir(
    state_dir: &Path,
    cfg: &Config,
    envelope: &MeshEnvelope,
    claimed_peer: Option<&str>,
    is_local_instance: bool,
    now: i64,
) -> Result<IngestOutcome> {
    let decision = evaluate_and_record_ingress(
        state_dir,
        cfg,
        envelope,
        claimed_peer,
        is_local_instance,
        now,
    )?;

    match decision {
        IngressDecision::Duplicate { msg_id } => {
            record_mesh_audit(
                state_dir,
                now,
                MeshAudit {
                    by: "mesh-ingress",
                    action: "mesh_ingress_duplicate",
                    msg_id: Some(&msg_id),
                    outcome: "duplicate",
                    message: "duplicate mesh msg_id ignored idempotently",
                    extra: json!({
                        "from_device": envelope.from_device,
                        "from_instance": envelope.from_instance,
                        "to_slot": envelope.to_slot,
                    }),
                },
            );
            Ok(IngestOutcome::Duplicate { msg_id })
        }
        IngressDecision::Reject { code, reason } => {
            record_mesh_audit(
                state_dir,
                now,
                MeshAudit {
                    by: "mesh-ingress",
                    action: "mesh_ingress_reject",
                    msg_id: Some(&envelope.msg_id),
                    outcome: "rejected",
                    message: &reason,
                    extra: json!({
                        "code": code,
                        "from_device": envelope.from_device,
                        "from_instance": envelope.from_instance,
                        "to_slot": envelope.to_slot,
                    }),
                },
            );
            Ok(IngestOutcome::Rejected {
                code,
                reason,
                msg_id: Some(envelope.msg_id.clone()),
            })
        }
        IngressDecision::Accept {
            demoted_relation,
            sender_label,
        } => {
            // If this remote envelope targets a non-default local instance on this host,
            // resolve that local instance safely before writing to its inbox.
            let dest_state_dir =
                if !is_local_instance && envelope.to_instance != cfg.mesh.effective_instance_id() {
                    let Some(inst) = cfg.instances.get(&envelope.to_instance) else {
                        let reason = "instance_not_found".to_string();
                        record_mesh_audit(
                            state_dir,
                            now,
                            MeshAudit {
                                by: "mesh-ingress",
                                action: "mesh_ingress_reject",
                                msg_id: Some(&envelope.msg_id),
                                outcome: "rejected",
                                message: &reason,
                                extra: json!({
                                    "code": 404,
                                    "to_instance": envelope.to_instance,
                                    "to_slot": envelope.to_slot,
                                }),
                            },
                        );
                        return Ok(IngestOutcome::Rejected {
                            code: 404,
                            reason,
                            msg_id: Some(envelope.msg_id.clone()),
                        });
                    };
                    if !inst.allow_inbound {
                        let reason = "instance_inbound_denied".to_string();
                        record_mesh_audit(
                            state_dir,
                            now,
                            MeshAudit {
                                by: "mesh-ingress",
                                action: "mesh_ingress_reject",
                                msg_id: Some(&envelope.msg_id),
                                outcome: "rejected",
                                message: &reason,
                                extra: json!({
                                    "code": 403,
                                    "to_instance": envelope.to_instance,
                                }),
                            },
                        );
                        return Ok(IngestOutcome::Rejected {
                            code: 403,
                            reason,
                            msg_id: Some(envelope.msg_id.clone()),
                        });
                    }
                    let home = home_dir_path()?;
                    match resolve_local_instance_state_dir(&inst.state_dir, &home) {
                        Ok(dir) => dir,
                        Err(e) => {
                            let reason = format!("invalid_instance_state_dir:{e}");
                            record_mesh_audit(
                                state_dir,
                                now,
                                MeshAudit {
                                    by: "mesh-ingress",
                                    action: "mesh_ingress_reject",
                                    msg_id: Some(&envelope.msg_id),
                                    outcome: "rejected",
                                    message: &reason,
                                    extra: json!({
                                        "code": 403,
                                        "to_instance": envelope.to_instance,
                                    }),
                                },
                            );
                            return Ok(IngestOutcome::Rejected {
                                code: 403,
                                reason,
                                msg_id: Some(envelope.msg_id.clone()),
                            });
                        }
                    }
                } else {
                    state_dir.to_path_buf()
                };

            if is_mesh_moss_target(&envelope.to_slot) {
                let moss_home = moss::home_dir(&dest_state_dir);
                let inbox_msg = moss_inbox::Message {
                    schema: 1,
                    id: moss_inbox::new_id(now),
                    at: rfc3339(now),
                    from: sender_label.clone(),
                    text: envelope.text.clone(),
                    kind: Some(moss_inbox::KIND_CALLBACK.to_string()),
                    taint_sources: Some(vec![sender_label.clone()]),
                    route_owner_dm: false,
                    ..moss_inbox::Message::default()
                };
                moss_inbox::put(&moss_home, &inbox_msg)
                    .context("enqueue mesh envelope into Moss inbox")?;

                record_mesh_audit(
                    &dest_state_dir,
                    now,
                    MeshAudit {
                        by: "mesh-ingress",
                        action: "mesh_ingress_accept",
                        msg_id: Some(&envelope.msg_id),
                        outcome: "accepted",
                        message: "delivered to moss inbox",
                        extra: json!({
                            "from": sender_label,
                            "relation": demoted_relation.as_str(),
                            "target": "moss",
                        }),
                    },
                );

                return Ok(IngestOutcome::Accepted {
                    msg_id: envelope.msg_id.clone(),
                    target: "moss".to_string(),
                    target_slot_id: None,
                    delivery_status: "queued".to_string(),
                    from: sender_label,
                    relation: demoted_relation.as_str().to_string(),
                });
            }

            let db_path = dest_state_dir.join("registry.db");
            let resolved_slot: Option<Slot> = if db_path.exists() {
                Registry::open_read_only(&db_path)
                    .ok()
                    .and_then(|reg| reg.slots().ok())
                    .and_then(|slots| super::resolve(&slots, &envelope.to_slot).ok().cloned())
            } else {
                None
            };

            let Some(slot) = resolved_slot else {
                record_mesh_audit(
                    &dest_state_dir,
                    now,
                    MeshAudit {
                        by: "mesh-ingress",
                        action: "mesh_ingress_reject",
                        msg_id: Some(&envelope.msg_id),
                        outcome: "rejected",
                        message: "target_not_found",
                        extra: json!({
                            "code": 404,
                            "from": sender_label,
                            "to_slot": envelope.to_slot,
                        }),
                    },
                );
                return Ok(IngestOutcome::Rejected {
                    code: 404,
                    reason: "target_not_found".to_string(),
                    msg_id: Some(envelope.msg_id.clone()),
                });
            };

            let slot_msg = envelope.to_slot_message(&slot.slot_id, sender_label.clone(), now);
            let (saved, _inserted) = slot_inbox::enqueue_with_id(&dest_state_dir, slot_msg)?;

            // Best-effort fast-path delivery only when the slot is live, idle, and
            // attached to a managed terminal pane; otherwise leave queued for daemon.
            let final_msg = if slot.resolved_host_handle().is_some()
                && !slot.is_archived()
                && !slot.busy
                && slot.attention.is_none()
                && crate::reconcile::slot_effective_status(&slot) == Status::Running
            {
                slot_courier::try_deliver_one_now(&dest_state_dir, &slot, &saved.id, now)
                    .unwrap_or(saved)
            } else {
                saved
            };

            record_mesh_audit(
                &dest_state_dir,
                now,
                MeshAudit {
                    by: "mesh-ingress",
                    action: "mesh_ingress_accept",
                    msg_id: Some(&envelope.msg_id),
                    outcome: "accepted",
                    message: "delivered to slot inbox",
                    extra: json!({
                        "from": sender_label,
                        "relation": demoted_relation.as_str(),
                        "target_slot_id": slot.slot_id,
                        "delivery_status": final_msg.status.as_str(),
                    }),
                },
            );

            Ok(IngestOutcome::Accepted {
                msg_id: envelope.msg_id.clone(),
                target: envelope.to_slot.clone(),
                target_slot_id: Some(slot.slot_id),
                delivery_status: final_msg.status.as_str().to_string(),
                from: sender_label,
                relation: demoted_relation.as_str().to_string(),
            })
        }
    }
}

/// CLI entrypoint for `cc-moss inbox ingest [--from-peer <peer>] [--local-instance] [--envelope <path>] [--json]`.
pub fn cmd_inbox_ingest(
    from_peer: Option<&str>,
    local_instance: bool,
    envelope_path: Option<&Path>,
    json_out: bool,
) -> ExitCode {
    let state_dir = store_dir::state_dir();
    let now = now_ms();

    let raw_bytes = if let Some(path) = envelope_path {
        match read_no_follow(path, MAX_ENVELOPE_BYTES) {
            Ok(b) => b,
            Err(e) => {
                let reason = format!("envelope_read_failed:{e}");
                record_mesh_audit(
                    &state_dir,
                    now,
                    MeshAudit {
                        by: "mesh-ingress",
                        action: "mesh_ingress_reject",
                        msg_id: None,
                        outcome: "rejected",
                        message: &reason,
                        extra: json!({ "code": 400 }),
                    },
                );
                return emit_ingest_rejected(json_out, 400, &reason, None);
            }
        }
    } else {
        let mut buf = Vec::new();
        let cap = (MAX_ENVELOPE_BYTES as u64).saturating_add(1);
        if let Err(e) = io::stdin().take(cap).read_to_end(&mut buf) {
            let reason = format!("stdin_read_failed:{e}");
            record_mesh_audit(
                &state_dir,
                now,
                MeshAudit {
                    by: "mesh-ingress",
                    action: "mesh_ingress_reject",
                    msg_id: None,
                    outcome: "rejected",
                    message: &reason,
                    extra: json!({ "code": 400 }),
                },
            );
            return emit_ingest_rejected(json_out, 400, &reason, None);
        }
        if buf.len() > MAX_ENVELOPE_BYTES {
            let reason = format!("envelope_too_large:exceeds_{MAX_ENVELOPE_BYTES}_bytes");
            record_mesh_audit(
                &state_dir,
                now,
                MeshAudit {
                    by: "mesh-ingress",
                    action: "mesh_ingress_reject",
                    msg_id: None,
                    outcome: "rejected",
                    message: &reason,
                    extra: json!({ "code": 400 }),
                },
            );
            return emit_ingest_rejected(json_out, 400, &reason, None);
        }
        buf
    };

    let envelope = match MeshEnvelope::from_json_bounded(&raw_bytes) {
        Ok(env) => env,
        Err(e) => {
            let reason = format!("invalid_envelope:{e}");
            record_mesh_audit(
                &state_dir,
                now,
                MeshAudit {
                    by: "mesh-ingress",
                    action: "mesh_ingress_reject",
                    msg_id: None,
                    outcome: "rejected",
                    message: &reason,
                    extra: json!({ "code": 400 }),
                },
            );
            return emit_ingest_rejected(json_out, 400, &reason, None);
        }
    };

    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            let reason = format!("config_load_failed:{e}");
            record_mesh_audit(
                &state_dir,
                now,
                MeshAudit {
                    by: "mesh-ingress",
                    action: "mesh_ingress_reject",
                    msg_id: Some(&envelope.msg_id),
                    outcome: "rejected",
                    message: &reason,
                    extra: json!({ "code": 500 }),
                },
            );
            return emit_ingest_rejected(json_out, 500, &reason, Some(&envelope.msg_id));
        }
    };

    match ingest_into_state_dir(&state_dir, &cfg, &envelope, from_peer, local_instance, now) {
        Ok(IngestOutcome::Accepted {
            msg_id,
            target,
            target_slot_id,
            delivery_status,
            from,
            relation,
        }) => {
            if json_out {
                println!(
                    "{}",
                    json!({
                        "schema": JSON_SCHEMA,
                        "ok": true,
                        "status": "accepted",
                        "code": 200,
                        "msg_id": msg_id,
                        "target": target,
                        "target_slot_id": target_slot_id,
                        "delivery_status": delivery_status,
                        "from": from,
                        "relation": relation,
                    })
                );
            } else {
                println!("Accepted mesh message {msg_id} for {target} (from {from}, {relation}).");
            }
            ExitCode::SUCCESS
        }
        Ok(IngestOutcome::Duplicate { msg_id }) => {
            if json_out {
                println!(
                    "{}",
                    json!({
                        "schema": JSON_SCHEMA,
                        "ok": true,
                        "status": "duplicate",
                        "code": 200,
                        "msg_id": msg_id,
                    })
                );
            } else {
                println!("Duplicate mesh message {msg_id} ignored.");
            }
            ExitCode::SUCCESS
        }
        Ok(IngestOutcome::Rejected {
            code,
            reason,
            msg_id,
        }) => emit_ingest_rejected(json_out, code, &reason, msg_id.as_deref()),
        Err(e) => emit_ingest_rejected(
            json_out,
            500,
            &format!("ingress_error:{e}"),
            Some(&envelope.msg_id),
        ),
    }
}

fn emit_ingest_rejected(json_out: bool, code: u16, reason: &str, msg_id: Option<&str>) -> ExitCode {
    if json_out {
        println!(
            "{}",
            json!({
                "schema": JSON_SCHEMA,
                "ok": false,
                "status": "rejected",
                "code": code,
                "reason": reason,
                "msg_id": msg_id,
            })
        );
    } else {
        eprintln!("cc-moss: mesh ingress rejected ({code}): {reason}");
    }
    ExitCode::FAILURE
}

// ------------------------------------------------------------------ PeerRouter

fn classify_remote_ingest_response(exec: &SshExecOutput) -> RemoteDeliveryOutcome {
    if let Some(val) = parse_json_response(&exec.stdout) {
        let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let status = val.get("status").and_then(Value::as_str).unwrap_or(if ok {
            "accepted"
        } else {
            "rejected"
        });
        if ok && matches!(status, "accepted" | "duplicate") {
            return RemoteDeliveryOutcome::Accepted {
                status: status.to_string(),
                remote_slot_id: val
                    .get("target_slot_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                delivery_status: val
                    .get("delivery_status")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                transport: DeliveryTransport::Ssh,
            };
        }
        if let Some(code_u64) = val.get("code").and_then(Value::as_u64) {
            let code = code_u64 as u16;
            if matches!(code, 400 | 403 | 404 | 409 | 410) {
                let reason = val
                    .get("reason")
                    .or_else(|| val.get("error"))
                    .and_then(Value::as_str)
                    .unwrap_or("rejected")
                    .to_string();
                return RemoteDeliveryOutcome::ExplicitReject { code, reason };
            }
        }
    }

    let stderr = String::from_utf8_lossy(&exec.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&exec.stdout).trim().to_string();
    let detail = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!(
            "ssh exited with status {}",
            exec.exit_code
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".to_string())
        )
    };
    RemoteDeliveryOutcome::TransportError(detail)
}

/// Attempt one direct delivery of `envelope` to `peer_cfg`:
/// 1. Fast path: delegate via local `mesh.sock` to the daemon's authenticated live P2P WS
///    tunnel (or parent-hub sleep Outbox buffer) in <15ms with zero SSH fork.
/// 2. Fallback: existing `dev.75` pure-SSH `inbox ingest`.
pub fn deliver_envelope_direct(
    state_dir: &Path,
    cfg: &Config,
    peer_cfg: &PeerConfig,
    envelope: &MeshEnvelope,
) -> RemoteDeliveryOutcome {
    if let Some(ws_outcome) =
        super::mesh_supervisor::try_deliver_via_uds(state_dir, &envelope.to_device, envelope)
    {
        return ws_outcome;
    }

    let payload = match serde_json::to_vec(envelope) {
        Ok(b) => b,
        Err(e) => return RemoteDeliveryOutcome::TransportError(format!("serialize envelope: {e}")),
    };
    let local_device = effective_device_slug(cfg);
    let timeout_secs = peer_cfg.effective_ssh_timeout_secs(&cfg.mesh);
    let remote_cli = peer_cfg.effective_cli_path();

    match run_ssh_command(
        state_dir,
        &peer_cfg.ssh_host,
        remote_cli,
        &["inbox", "ingest", "--from-peer", &local_device, "--json"],
        Some(&payload),
        timeout_secs,
    ) {
        Ok(exec) => classify_remote_ingest_response(&exec),
        Err(err) => RemoteDeliveryOutcome::TransportError(err.to_string()),
    }
}

/// Construct and validate a remote `MeshEnvelope` addressed to `peer`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_remote_envelope(
    cfg: &Config,
    peer: &str,
    peer_cfg: &PeerConfig,
    to_instance: Option<String>,
    from_slot: String,
    to_slot: String,
    text: String,
    priority: moss_core::slot_inbox::SlotMessagePriority,
    dedup_key: Option<String>,
    epoch: Option<u64>,
    watchdog_id: Option<String>,
    now: i64,
) -> Result<MeshEnvelope> {
    let local_device = effective_device_slug(cfg);
    let local_instance = cfg.mesh.effective_instance_id().to_string();
    let msg_id = moss_core::debug::new_trace_id();
    let to_instance =
        to_instance.unwrap_or_else(|| peer_cfg.effective_default_instance().to_string());
    let envelope = MeshEnvelope {
        schema: MESH_ENVELOPE_SCHEMA,
        msg_id,
        from_device: local_device,
        from_instance: local_instance,
        from_slot,
        to_device: peer.to_string(),
        to_instance,
        to_slot,
        priority,
        kind: SlotMessageKind::Chat,
        text,
        dedup_key,
        epoch,
        watchdog_id,
        created_at_ms: now,
        expires_at_ms: now.saturating_add((DEFAULT_MESH_TTL_SECS as i64) * 1000),
        folded_count: 0,
    };
    envelope.validate()?;
    Ok(envelope)
}

/// Outcome of delivering a `MeshEnvelope` over live P2P WS with automatic Outbox queueing
/// when the peer or daemon UDS is unreachable (used by the Web Console API).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WebPeerSendOutcome {
    Sent {
        message_id: String,
        delivered: bool,
        queued: bool,
        transport: &'static str,
        rtt_ms: Option<u64>,
        delivery_status: String,
    },
    Rejected {
        code: u16,
        reason: String,
        message_id: String,
    },
}

/// Attempt live P2P WS delivery of `envelope` via local `mesh.sock` (where `MeshSupervisor`
/// attaches peer-PSK HMAC `origin_mac` and routes 1-hop or intra-zone multi-hop); if the peer
/// or daemon UDS is unreachable (or returns a transient 502..=504/restoring defer), enqueue
/// durably into the local Outbox. Explicit remote rejections (`400`/`403`/`404`/`409`/`410`)
/// are NEVER queued.
pub(crate) fn send_remote_envelope_ws_or_outbox(
    state_dir: &Path,
    peer: &str,
    envelope: MeshEnvelope,
    now: i64,
) -> Result<WebPeerSendOutcome> {
    use moss_core::mesh_p2p::{LocalMeshRequest, LocalMeshResponse, WireAckStatus};

    let msg_id = envelope.msg_id.clone();
    let ws_resp = super::mesh_supervisor::call_local_mesh_uds(
        state_dir,
        &LocalMeshRequest::Send {
            peer: peer.to_string(),
            envelope: envelope.clone(),
        },
        Duration::from_secs(5),
    );

    if let Some(LocalMeshResponse::Delivered {
        status,
        code,
        reason,
        remote_slot_id,
        delivery_status,
        rtt_ms,
    }) = ws_resp
    {
        match status {
            WireAckStatus::Accepted | WireAckStatus::Duplicate => {
                let status_str = if status == WireAckStatus::Duplicate {
                    "duplicate"
                } else {
                    "accepted"
                };
                let deliv = delivery_status.unwrap_or_else(|| {
                    if status == WireAckStatus::Duplicate {
                        "duplicate".to_string()
                    } else {
                        "ws_delivered".to_string()
                    }
                });
                record_mesh_audit(
                    state_dir,
                    now,
                    MeshAudit {
                        by: "mesh-egress",
                        action: "mesh_egress_direct",
                        msg_id: Some(&msg_id),
                        outcome: status_str,
                        message: DeliveryTransport::Ws.direct_audit_message(),
                        extra: json!({
                            "peer": peer,
                            "transport": DeliveryTransport::Ws.as_str(),
                            "to_slot": envelope.to_slot,
                            "remote_slot_id": remote_slot_id,
                            "delivery_status": deliv,
                        }),
                    },
                );
                return Ok(WebPeerSendOutcome::Sent {
                    message_id: msg_id,
                    delivered: true,
                    queued: false,
                    transport: "ws",
                    rtt_ms: Some(rtt_ms),
                    delivery_status: deliv,
                });
            }
            WireAckStatus::BufferedAtHub => {
                let deliv = delivery_status.unwrap_or_else(|| "buffered_at_hub".to_string());
                record_mesh_audit(
                    state_dir,
                    now,
                    MeshAudit {
                        by: "mesh-egress",
                        action: "mesh_egress_direct",
                        msg_id: Some(&msg_id),
                        outcome: "buffered_at_hub",
                        message: "buffered at remote hub over ws",
                        extra: json!({
                            "peer": peer,
                            "transport": DeliveryTransport::Ws.as_str(),
                            "to_slot": envelope.to_slot,
                            "delivery_status": deliv,
                        }),
                    },
                );
                return Ok(WebPeerSendOutcome::Sent {
                    message_id: msg_id,
                    delivered: false,
                    queued: true,
                    transport: "ws",
                    rtt_ms: Some(rtt_ms),
                    delivery_status: deliv,
                });
            }
            WireAckStatus::Rejected if !matches!(code, 502..=504) => {
                let rej_reason = reason.unwrap_or_else(|| "rejected".to_string());
                record_mesh_audit(
                    state_dir,
                    now,
                    MeshAudit {
                        by: "mesh-egress",
                        action: "mesh_egress_rejected",
                        msg_id: Some(&msg_id),
                        outcome: "rejected",
                        message: &rej_reason,
                        extra: json!({
                            "peer": peer,
                            "code": code,
                            "to_slot": envelope.to_slot,
                        }),
                    },
                );
                return Ok(WebPeerSendOutcome::Rejected {
                    code,
                    reason: rej_reason,
                    message_id: msg_id,
                });
            }
            WireAckStatus::DeferredRestoring | WireAckStatus::Rejected => {
                // Transient relay/restoring error -> fall through to durable local Outbox.
            }
        }
    }

    let to_slot = envelope.to_slot.clone();
    let res = outbox_enqueue(state_dir, peer, envelope, now)?;
    record_mesh_audit(
        state_dir,
        now,
        MeshAudit {
            by: "mesh-egress",
            action: "mesh_egress_queued",
            msg_id: Some(&msg_id),
            outcome: "queued",
            message: "peer unreachable; queued in local outbox",
            extra: json!({
                "peer": peer,
                "to_slot": to_slot,
                "transport": "outbox",
                "folded": res.folded,
                "folded_count": res.folded_count,
                "pending_count": res.pending_count,
            }),
        },
    );
    Ok(WebPeerSendOutcome::Sent {
        message_id: msg_id,
        delivered: false,
        queued: true,
        transport: "outbox",
        rtt_ms: None,
        delivery_status: "queued_outbox".to_string(),
    })
}

/// Transparent mesh routing entrypoint called by `cmd::send::run_with_options`
/// whenever `parse_mesh_address` resolves to `LocalInstance` or `Remote`.
pub fn route_mesh_send(
    addr: MeshAddress,
    text: &str,
    opts: &SendOptions,
    cfg: &Config,
) -> ExitCode {
    if opts.raw_immediate {
        return print_mesh_send_err(
            opts.json,
            "raw_immediate_unsupported",
            Some(400),
            None,
            None,
            "--raw-immediate is only supported for local sessions",
        );
    }

    let state_dir = store_dir::state_dir();
    let local_device = effective_device_slug(cfg);
    let local_instance = cfg.mesh.effective_instance_id().to_string();
    let from_slot = detect_mesh_sender_slot(&state_dir, opts.from_override.as_deref());
    let now = now_ms();
    let msg_id = moss_core::debug::new_trace_id();

    match addr {
        MeshAddress::LocalSlot { .. } => print_mesh_send_err(
            opts.json,
            "internal_routing_error",
            Some(500),
            Some(&msg_id),
            None,
            "local slot unexpectedly routed to PeerRouter",
        ),
        MeshAddress::LocalInstance { instance, slot } => {
            let Some(inst_cfg) = cfg.instances.get(&instance) else {
                return print_mesh_send_err(
                    opts.json,
                    "unknown_instance",
                    Some(404),
                    Some(&msg_id),
                    None,
                    &format!("local instance `{instance}` is not configured under [instances.{instance}]"),
                );
            };
            if !inst_cfg.allow_outbound {
                return print_mesh_send_err(
                    opts.json,
                    "outbound_denied",
                    Some(403),
                    Some(&msg_id),
                    None,
                    &format!("outbound delivery to local instance `{instance}` is disabled"),
                );
            }
            let home = match home_dir_path() {
                Ok(h) => h,
                Err(e) => {
                    return print_mesh_send_err(
                        opts.json,
                        "home_unresolved",
                        Some(500),
                        Some(&msg_id),
                        None,
                        &e.to_string(),
                    );
                }
            };
            let target_state_dir =
                match resolve_local_instance_state_dir(&inst_cfg.state_dir, &home) {
                    Ok(p) => p,
                    Err(e) => {
                        return print_mesh_send_err(
                            opts.json,
                            "invalid_instance_state_dir",
                            Some(403),
                            Some(&msg_id),
                            None,
                            &e.to_string(),
                        );
                    }
                };

            let envelope = MeshEnvelope {
                schema: MESH_ENVELOPE_SCHEMA,
                msg_id: msg_id.clone(),
                from_device: local_device.clone(),
                from_instance: local_instance,
                from_slot,
                to_device: local_device,
                to_instance: instance.clone(),
                to_slot: slot,
                priority: opts.priority,
                kind: SlotMessageKind::Chat,
                text: text.to_string(),
                dedup_key: opts.dedup_key.clone(),
                epoch: opts.epoch,
                watchdog_id: opts.watchdog_id.clone(),
                created_at_ms: now,
                expires_at_ms: now.saturating_add((DEFAULT_MESH_TTL_SECS as i64) * 1000),
                folded_count: 0,
            };
            if let Err(e) = envelope.validate() {
                return print_mesh_send_err(
                    opts.json,
                    "invalid_envelope",
                    Some(400),
                    Some(&msg_id),
                    None,
                    &e.to_string(),
                );
            }

            let target_cfg = load_instance_config_or_fallback(&target_state_dir, cfg);
            match ingest_into_state_dir(&target_state_dir, &target_cfg, &envelope, None, true, now)
            {
                Ok(IngestOutcome::Accepted {
                    msg_id,
                    target,
                    target_slot_id,
                    delivery_status,
                    from,
                    relation,
                }) => {
                    if opts.json {
                        println!(
                            "{}",
                            json!({
                                "ok": true,
                                "mode": "local_instance",
                                "status": "accepted",
                                "msg_id": msg_id,
                                "instance": instance,
                                "target": target,
                                "target_slot_id": target_slot_id,
                                "delivery_status": delivery_status,
                                "from": from,
                                "relation": relation,
                            })
                        );
                    } else {
                        println!(
                            "Delivered message {msg_id} to local instance #{instance}:{target} ({delivery_status})."
                        );
                    }
                    ExitCode::SUCCESS
                }
                Ok(IngestOutcome::Duplicate { msg_id }) => {
                    if opts.json {
                        println!(
                            "{}",
                            json!({
                                "ok": true,
                                "mode": "local_instance",
                                "status": "duplicate",
                                "msg_id": msg_id,
                                "instance": instance,
                            })
                        );
                    } else {
                        println!("Duplicate message {msg_id} for local instance #{instance}.");
                    }
                    ExitCode::SUCCESS
                }
                Ok(IngestOutcome::Rejected {
                    code,
                    reason,
                    msg_id,
                }) => print_mesh_send_err(
                    opts.json,
                    &reason,
                    Some(code),
                    msg_id.as_deref(),
                    None,
                    &format!("local instance #{instance} rejected message ({code}): {reason}"),
                ),
                Err(e) => print_mesh_send_err(
                    opts.json,
                    "local_instance_failed",
                    Some(500),
                    Some(&msg_id),
                    None,
                    &e.to_string(),
                ),
            }
        }
        MeshAddress::Remote {
            peer,
            instance,
            slot,
        } => {
            let Some(peer_cfg) = cfg.peers.get(&peer) else {
                return print_mesh_send_err(
                    opts.json,
                    "unknown_peer",
                    Some(404),
                    Some(&msg_id),
                    Some(&peer),
                    &format!("peer `{peer}` is not configured under [peers.{peer}]"),
                );
            };
            if !peer_cfg.allow_outbound {
                return print_mesh_send_err(
                    opts.json,
                    "outbound_denied",
                    Some(403),
                    Some(&msg_id),
                    Some(&peer),
                    &format!("outbound delivery to peer `{peer}` is disabled"),
                );
            }

            let envelope = match build_remote_envelope(
                cfg,
                &peer,
                peer_cfg,
                instance,
                from_slot,
                slot,
                text.to_string(),
                opts.priority,
                opts.dedup_key.clone(),
                opts.epoch,
                opts.watchdog_id.clone(),
                now,
            ) {
                Ok(env) => env,
                Err(e) => {
                    return print_mesh_send_err(
                        opts.json,
                        "invalid_envelope",
                        Some(400),
                        Some(&msg_id),
                        Some(&peer),
                        &e.to_string(),
                    );
                }
            };
            let msg_id = envelope.msg_id.clone();

            match deliver_envelope_direct(&state_dir, cfg, peer_cfg, &envelope) {
                RemoteDeliveryOutcome::Accepted {
                    status,
                    remote_slot_id,
                    delivery_status,
                    transport,
                } => {
                    record_mesh_audit(
                        &state_dir,
                        now,
                        MeshAudit {
                            by: "mesh-egress",
                            action: "mesh_egress_direct",
                            msg_id: Some(&msg_id),
                            outcome: &status,
                            message: transport.direct_audit_message(),
                            extra: json!({
                                "peer": peer,
                                "transport": transport.as_str(),
                                "to_slot": envelope.to_slot,
                                "remote_slot_id": remote_slot_id,
                            }),
                        },
                    );
                    if opts.json {
                        println!(
                            "{}",
                            json!({
                                "ok": true,
                                "mode": "peer_direct",
                                "transport": transport.as_str(),
                                "status": status,
                                "msg_id": msg_id,
                                "peer": peer,
                                "remote_slot_id": remote_slot_id,
                                "delivery_status": delivery_status,
                            })
                        );
                    } else {
                        println!(
                            "Delivered message {msg_id} to {peer}:{} ({status} via {}).",
                            envelope.to_slot,
                            transport.as_str(),
                        );
                    }
                    ExitCode::SUCCESS
                }
                RemoteDeliveryOutcome::ExplicitReject { code, reason } => {
                    // Explicit remote security/fencing/target rejections are NEVER queued!
                    record_mesh_audit(
                        &state_dir,
                        now,
                        MeshAudit {
                            by: "mesh-egress",
                            action: "mesh_egress_rejected",
                            msg_id: Some(&msg_id),
                            outcome: "rejected",
                            message: &reason,
                            extra: json!({
                                "peer": peer,
                                "code": code,
                                "to_slot": envelope.to_slot,
                            }),
                        },
                    );
                    print_mesh_send_err(
                        opts.json,
                        &reason,
                        Some(code),
                        Some(&msg_id),
                        Some(&peer),
                        &format!("peer `{peer}` rejected message ({code}): {reason}"),
                    )
                }
                RemoteDeliveryOutcome::TransportError(transport_error) => {
                    if opts.no_queue {
                        record_mesh_audit(
                            &state_dir,
                            now,
                            MeshAudit {
                                by: "mesh-egress",
                                action: "mesh_egress_failed",
                                msg_id: Some(&msg_id),
                                outcome: "failed",
                                message: &transport_error,
                                extra: json!({
                                    "peer": peer,
                                    "no_queue": true,
                                }),
                            },
                        );
                        if opts.json {
                            println!(
                                "{}",
                                json!({
                                    "ok": false,
                                    "mode": "peer_direct",
                                    "error": "transport_failed",
                                    "msg_id": msg_id,
                                    "peer": peer,
                                    "transport_error": transport_error,
                                })
                            );
                        } else {
                            eprintln!(
                                "cc-moss: failed reaching peer `{peer}` (--no-queue): {transport_error}"
                            );
                        }
                        return ExitCode::FAILURE;
                    }

                    match outbox_enqueue(&state_dir, &peer, envelope, now) {
                        Ok(res) => {
                            record_mesh_audit(
                                &state_dir,
                                now,
                                MeshAudit {
                                    by: "mesh-egress",
                                    action: "mesh_egress_queued",
                                    msg_id: Some(&msg_id),
                                    outcome: "queued",
                                    message: "peer unreachable; queued in local outbox",
                                    extra: json!({
                                        "peer": peer,
                                        "folded": res.folded,
                                        "folded_count": res.folded_count,
                                        "pending_count": res.pending_count,
                                    }),
                                },
                            );
                            if opts.json {
                                println!(
                                    "{}",
                                    json!({
                                        "ok": true,
                                        "mode": "peer_outbox_queued",
                                        "queued": res.queued,
                                        "folded": res.folded,
                                        "folded_count": res.folded_count,
                                        "pending_count": res.pending_count,
                                        "msg_id": msg_id,
                                        "peer": peer,
                                        "transport_error": transport_error,
                                    })
                                );
                            } else {
                                println!(
                                    "Peer `{peer}` unreachable; queued {msg_id} in outbox (pending: {}, folded: {}).",
                                    res.pending_count, res.folded_count
                                );
                            }
                            ExitCode::SUCCESS
                        }
                        Err(e) => print_mesh_send_err(
                            opts.json,
                            "outbox_enqueue_failed",
                            Some(500),
                            Some(&msg_id),
                            Some(&peer),
                            &format!("peer unreachable and failed queueing outbox: {e}"),
                        ),
                    }
                }
            }
        }
    }
}

fn print_mesh_send_err(
    json_out: bool,
    error: &str,
    code: Option<u16>,
    msg_id: Option<&str>,
    peer: Option<&str>,
    message: &str,
) -> ExitCode {
    if json_out {
        println!(
            "{}",
            json!({
                "ok": false,
                "error": error,
                "code": code,
                "msg_id": msg_id,
                "peer": peer,
                "message": message,
            })
        );
    } else {
        eprintln!("cc-moss: {message}");
    }
    ExitCode::FAILURE
}

// ------------------------------------------------------------------ Flush & Pull Primitives

/// Flush pending Outbox envelopes for one configured peer.
///
/// - Acks accepted & duplicate deliveries.
/// - Drops and audits permanently rejected `400`/`403`/`409`/`410` poison pills.
/// - Leaves `404` (`target_not_found`) and unreachable transport failures queued.
pub fn flush_one_peer(
    state_dir: &Path,
    cfg: &Config,
    peer_name: &str,
    peer_cfg: &PeerConfig,
    now: i64,
) -> Result<PeerFlushItem> {
    let mut item = PeerFlushItem {
        peer: peer_name.to_string(),
        reachable: true,
        ..PeerFlushItem::default()
    };

    let pending = outbox_list(state_dir, peer_name, now)?;
    if pending.is_empty() {
        return Ok(item);
    }

    if !peer_cfg.allow_outbound {
        item.reachable = false;
        item.remaining = pending.len();
        item.error = Some("outbound_denied".to_string());
        return Ok(item);
    }

    let mut ack_ids = Vec::new();
    for env in &pending {
        match deliver_envelope_direct(state_dir, cfg, peer_cfg, env) {
            RemoteDeliveryOutcome::Accepted { status, .. } => {
                if status == "duplicate" {
                    item.duplicates += 1;
                } else {
                    item.delivered += 1;
                }
                ack_ids.push(env.msg_id.clone());
            }
            RemoteDeliveryOutcome::ExplicitReject { code, reason } => {
                if matches!(code, 400 | 403 | 409 | 410) {
                    item.dropped += 1;
                    ack_ids.push(env.msg_id.clone());
                    record_mesh_audit(
                        state_dir,
                        now,
                        MeshAudit {
                            by: "mesh-outbox",
                            action: "mesh_outbox_drop",
                            msg_id: Some(&env.msg_id),
                            outcome: "dropped",
                            message: &reason,
                            extra: json!({
                                "peer": peer_name,
                                "code": code,
                                "to_slot": env.to_slot,
                            }),
                        },
                    );
                } else {
                    // e.g. 404 target_not_found while a peer's session is still restoring:
                    // keep queued for a later retry while continuing to drain other slots.
                    item.deferred_404 += 1;
                }
            }
            RemoteDeliveryOutcome::TransportError(err) => {
                item.reachable = false;
                item.error = Some(err);
                break;
            }
        }
    }

    if !ack_ids.is_empty() {
        let _ = outbox_ack(state_dir, peer_name, &ack_ids, now)?;
    }
    item.remaining = outbox_list(state_dir, peer_name, now)?.len();
    Ok(item)
}

#[derive(Debug, Deserialize)]
struct RemoteOutboxExport {
    #[serde(default)]
    envelopes: Vec<MeshEnvelope>,
}

/// Pull pending Outbox messages destined for this device from `peer_name`,
/// validate and deliver each envelope through the local `IngressGuard`, and
/// acknowledge all processed message IDs on the remote peer.
pub fn pull_from_peer(
    state_dir: &Path,
    cfg: &Config,
    peer_name: &str,
    peer_cfg: &PeerConfig,
    now: i64,
) -> Result<PeerPullSummary> {
    let local_device = effective_device_slug(cfg);
    let timeout_secs = peer_cfg.effective_ssh_timeout_secs(&cfg.mesh);
    let remote_cli = peer_cfg.effective_cli_path();

    let exec = run_ssh_command(
        state_dir,
        &peer_cfg.ssh_host,
        remote_cli,
        &["peer", "outbox-export", "--for", &local_device, "--json"],
        None,
        timeout_secs,
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;

    if !exec.success {
        let stderr = String::from_utf8_lossy(&exec.stderr).trim().to_string();
        bail!(
            "remote outbox-export failed on `{peer_name}`: {}",
            if stderr.is_empty() {
                format!("exit {:?}", exec.exit_code)
            } else {
                stderr
            }
        );
    }

    let val = parse_json_response(&exec.stdout)
        .context("remote outbox-export did not return valid JSON")?;
    let exported: RemoteOutboxExport =
        serde_json::from_value(val).context("decode remote outbox-export JSON")?;

    let mut summary = PeerPullSummary {
        peer: peer_name.to_string(),
        pulled: exported.envelopes.len(),
        ..PeerPullSummary::default()
    };

    let mut processed_ids = Vec::with_capacity(exported.envelopes.len());
    for env in &exported.envelopes {
        match ingest_into_state_dir(state_dir, cfg, env, Some(peer_name), false, now)? {
            IngestOutcome::Accepted { msg_id, .. } => {
                summary.accepted += 1;
                processed_ids.push(msg_id);
            }
            IngestOutcome::Duplicate { msg_id } => {
                summary.duplicates += 1;
                processed_ids.push(msg_id);
            }
            IngestOutcome::Rejected { msg_id, code, .. } => {
                if code == 404 {
                    // Defer 404 target_not_found without ACKing so envelopes targeting
                    // slots still being restored by BootRecovery are not lost.
                    summary.deferred_404 += 1;
                } else {
                    summary.rejected += 1;
                    if let Some(id) = msg_id {
                        processed_ids.push(id);
                    }
                }
            }
        }
    }

    for chunk in processed_ids.chunks(MAX_ACK_IDS_PER_CALL) {
        let joined = chunk.join(",");
        if joined.is_empty() {
            continue;
        }
        let ack_exec = run_ssh_command(
            state_dir,
            &peer_cfg.ssh_host,
            remote_cli,
            &[
                "peer",
                "outbox-ack",
                "--for",
                &local_device,
                "--ids",
                &joined,
                "--json",
            ],
            None,
            timeout_secs,
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        if !ack_exec.success {
            let stderr = String::from_utf8_lossy(&ack_exec.stderr).trim().to_string();
            bail!("remote outbox-ack failed on `{peer_name}`: {stderr}");
        }
        if let Some(v) = parse_json_response(&ack_exec.stdout) {
            summary.acked += v
                .get("acked")
                .and_then(Value::as_u64)
                .unwrap_or(chunk.len() as u64) as usize;
        } else {
            summary.acked += chunk.len();
        }
    }

    if summary.pulled > 0 {
        record_mesh_audit(
            state_dir,
            now,
            MeshAudit {
                by: "mesh-pull",
                action: "mesh_peer_pull",
                msg_id: None,
                outcome: "ok",
                message: "pulled and acknowledged remote outbox",
                extra: json!({
                    "peer": peer_name,
                    "pulled": summary.pulled,
                    "accepted": summary.accepted,
                    "duplicates": summary.duplicates,
                    "rejected": summary.rejected,
                    "acked": summary.acked,
                }),
            },
        );
    }

    Ok(summary)
}

// ------------------------------------------------------------------ `cc-moss peer` CLI

pub fn run(action: PeerAction) -> ExitCode {
    match action {
        PeerAction::List { json } => cmd_list(json),
        PeerAction::Ping { peer, json } => cmd_ping(&peer, json),
        PeerAction::Ls { peer, all, json } => cmd_ls(&peer, all, json),
        PeerAction::Outbox { peer, json } => cmd_outbox(peer.as_deref(), json),
        PeerAction::Flush { peer, json } => cmd_flush(peer.as_deref(), json),
        PeerAction::Pull { peer, json } => cmd_pull(&peer, json),
        PeerAction::OutboxExport { for_device, json } => cmd_outbox_export(&for_device, json),
        PeerAction::OutboxAck {
            for_device,
            ids,
            json,
        } => cmd_outbox_ack(&for_device, &ids, json),
        PeerAction::Status { json } => cmd_status(json),
        PeerAction::Pair {
            peer,
            zone,
            ws_url,
            psk_stdin,
            print_psk,
            json,
        } => cmd_pair(
            &peer,
            zone.as_deref(),
            ws_url.as_deref(),
            psk_stdin,
            print_psk,
            json,
        ),
    }
}

fn print_peer_err(json_out: bool, error: &str, peer: Option<&str>, message: &str) -> ExitCode {
    if json_out {
        println!(
            "{}",
            json!({
                "schema": JSON_SCHEMA,
                "ok": false,
                "peer": peer,
                "error": error,
                "message": message,
            })
        );
    } else {
        eprintln!("cc-moss: {message}");
    }
    ExitCode::FAILURE
}

fn cmd_list(json_out: bool) -> ExitCode {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => return print_peer_err(json_out, "config_load_failed", None, &e.to_string()),
    };
    let state_dir = store_dir::state_dir();
    let now = now_ms();
    let device_id = effective_device_slug(&cfg);
    let instance_id = cfg.mesh.effective_instance_id().to_string();

    let runtime_status = moss_core::mesh_p2p::read_runtime_status(&state_dir);

    let peers_json: Vec<Value> = cfg
        .peers
        .iter()
        .map(|(name, p)| {
            let pending = outbox_list(&state_dir, name, now)
                .map(|v| v.len())
                .unwrap_or(0);
            let live = runtime_status
                .as_ref()
                .and_then(|rs| rs.peers.iter().find(|r| r.peer == *name));
            json!({
                "name": name,
                "ssh_host": p.ssh_host,
                "zone": p.zone,
                "ws_url": p.ws_url,
                "ws_state": live.map(|l| l.state),
                "ws_rtt_ms": live.and_then(|l| l.rtt_ms),
                "cli_path": p.effective_cli_path(),
                "default_instance": p.effective_default_instance(),
                "allow_inbound": p.allow_inbound,
                "allow_outbound": p.allow_outbound,
                "ssh_timeout_secs": p.effective_ssh_timeout_secs(&cfg.mesh),
                "pending_outbox": pending,
            })
        })
        .collect();

    let instances_json: Vec<Value> = cfg
        .instances
        .iter()
        .map(|(name, inst)| {
            json!({
                "name": name,
                "state_dir": inst.state_dir,
                "allow_inbound": inst.allow_inbound,
                "allow_outbound": inst.allow_outbound,
            })
        })
        .collect();

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "device_id": device_id,
                "instance_id": instance_id,
                "peers": peers_json,
                "instances": instances_json,
            }))
            .unwrap_or_default()
        );
    } else {
        println!("Device: {device_id} (instance: {instance_id})");
        if cfg.peers.is_empty() {
            println!("Peers: (none configured under [peers.<name>] in config.toml)");
        } else {
            println!("Peers:");
            for (name, p) in &cfg.peers {
                let pending = outbox_list(&state_dir, name, now)
                    .map(|v| v.len())
                    .unwrap_or(0);
                println!(
                    "  {name}  ssh={}  in={}  out={}  outbox={pending}",
                    p.ssh_host, p.allow_inbound, p.allow_outbound
                );
            }
        }
        if !cfg.instances.is_empty() {
            println!("Local instances:");
            for (name, inst) in &cfg.instances {
                println!(
                    "  #{name}  state_dir={}  in={}  out={}",
                    inst.state_dir, inst.allow_inbound, inst.allow_outbound
                );
            }
        }
    }

    ExitCode::SUCCESS
}

fn cmd_ping(peer: &str, json_out: bool) -> ExitCode {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            return print_peer_err(json_out, "config_load_failed", Some(peer), &e.to_string())
        }
    };
    let Some(peer_cfg) = cfg.peers.get(peer) else {
        return print_peer_err(
            json_out,
            "unknown_peer",
            Some(peer),
            &format!("peer `{peer}` is not configured under [peers.{peer}]"),
        );
    };

    let state_dir = store_dir::state_dir();

    // Fast path: probe live P2P WebSocket tunnel via local daemon UDS if active.
    if let Some(moss_core::mesh_p2p::LocalMeshResponse::Pong {
        rtt_ms,
        zone,
        peer_state,
        ..
    }) = super::mesh_supervisor::call_local_mesh_uds(
        &state_dir,
        &moss_core::mesh_p2p::LocalMeshRequest::Ping {
            peer: peer.to_string(),
        },
        Duration::from_secs(3),
    ) {
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema": JSON_SCHEMA,
                    "ok": true,
                    "peer": peer,
                    "transport": "ws",
                    "zone": zone,
                    "ws_url": peer_cfg.ws_url,
                    "ssh_host": peer_cfg.ssh_host,
                    "reachable": true,
                    "rtt_ms": rtt_ms,
                    "peer_state": peer_state,
                }))
                .unwrap_or_default()
            );
        } else {
            let z = zone.as_deref().unwrap_or("-");
            println!("pong {peer} [ws · zone={z} · state={peer_state:?}] in {rtt_ms}ms");
        }
        return ExitCode::SUCCESS;
    }

    let timeout_secs = peer_cfg.effective_ssh_timeout_secs(&cfg.mesh);
    let started = Instant::now();
    match run_ssh_command(
        &state_dir,
        &peer_cfg.ssh_host,
        peer_cfg.effective_cli_path(),
        &["--version"],
        None,
        timeout_secs,
    ) {
        Ok(exec) if exec.success => {
            let remote_version = String::from_utf8_lossy(&exec.stdout).trim().to_string();
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": JSON_SCHEMA,
                        "ok": true,
                        "peer": peer,
                        "transport": "ssh",
                        "ssh_host": peer_cfg.ssh_host,
                        "reachable": true,
                        "rtt_ms": exec.elapsed_ms,
                        "remote_version": remote_version,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "pong {peer} ({}) in {}ms — {remote_version}",
                    peer_cfg.ssh_host, exec.elapsed_ms
                );
            }
            ExitCode::SUCCESS
        }
        Ok(exec) => {
            let stderr = String::from_utf8_lossy(&exec.stderr).trim().to_string();
            let err = if stderr.is_empty() {
                format!("remote exited with {:?}", exec.exit_code)
            } else {
                stderr
            };
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": JSON_SCHEMA,
                        "ok": false,
                        "peer": peer,
                        "ssh_host": peer_cfg.ssh_host,
                        "reachable": false,
                        "rtt_ms": exec.elapsed_ms,
                        "error": err,
                    }))
                    .unwrap_or_default()
                );
            } else {
                eprintln!(
                    "cc-moss: peer `{peer}` unreachable ({}ms): {err}",
                    exec.elapsed_ms
                );
            }
            ExitCode::FAILURE
        }
        Err(e) => {
            let rtt_ms = started.elapsed().as_millis() as u64;
            let err = e.to_string();
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": JSON_SCHEMA,
                        "ok": false,
                        "peer": peer,
                        "ssh_host": peer_cfg.ssh_host,
                        "reachable": false,
                        "rtt_ms": rtt_ms,
                        "error": err,
                    }))
                    .unwrap_or_default()
                );
            } else {
                eprintln!("cc-moss: peer `{peer}` unreachable ({rtt_ms}ms): {err}");
            }
            ExitCode::FAILURE
        }
    }
}

fn cmd_ls(peer: &str, all: bool, json_out: bool) -> ExitCode {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            return print_peer_err(json_out, "config_load_failed", Some(peer), &e.to_string())
        }
    };
    let Some(peer_cfg) = cfg.peers.get(peer) else {
        return print_peer_err(
            json_out,
            "unknown_peer",
            Some(peer),
            &format!("peer `{peer}` is not configured under [peers.{peer}]"),
        );
    };

    let state_dir = store_dir::state_dir();

    // Fast path: query remote session summaries over live P2P WebSocket (1-hop or intra-zone multi-hop).
    if let Some(moss_core::mesh_p2p::LocalMeshResponse::Sessions {
        peer: resp_peer,
        zone,
        rtt_ms,
        hop_count,
        via_hub,
        sessions,
    }) = super::mesh_supervisor::call_local_mesh_uds(
        &state_dir,
        &moss_core::mesh_p2p::LocalMeshRequest::ListSessions {
            peer: peer.to_string(),
            include_all: all,
        },
        Duration::from_secs(5),
    ) {
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema": JSON_SCHEMA,
                    "ok": true,
                    "peer": resp_peer,
                    "zone": zone,
                    "transport": "ws",
                    "rtt_ms": rtt_ms,
                    "hop_count": hop_count,
                    "via_hub": via_hub,
                    "ssh_host": peer_cfg.ssh_host,
                    "sessions": sessions,
                }))
                .unwrap_or_default()
            );
        } else {
            let hop_desc = match via_hub.as_deref() {
                Some(hub) => format!("{hop_count} hops via {hub}"),
                None => format!("{} hop", hop_count.max(1)),
            };
            let zone_desc = zone
                .as_deref()
                .map(|z| format!(" · zone={z}"))
                .unwrap_or_default();
            println!(
                "Peer `{resp_peer}` [ws · {rtt_ms}ms · {hop_desc}{zone_desc}] ({} session(s))",
                sessions.len()
            );
            if sessions.is_empty() {
                println!("  No sessions on peer `{resp_peer}`.");
            } else {
                for s in &sessions {
                    let cwd = s.cwd_label.as_deref().unwrap_or("-");
                    let att = s
                        .attention
                        .as_deref()
                        .map(|a| format!("  attn={a}"))
                        .unwrap_or_default();
                    println!(
                        "  {}:{}  [{}/{}]  {}  {}  ({}){}",
                        resp_peer, s.name, s.status, s.activity, s.agent, cwd, s.slot_id, att
                    );
                }
            }
        }
        return ExitCode::SUCCESS;
    }

    let timeout_secs = peer_cfg.effective_ssh_timeout_secs(&cfg.mesh);
    let remote_args: &[&str] = if all {
        &["ls", "--all", "--json"]
    } else {
        &["ls", "--json"]
    };

    let exec = match run_ssh_command(
        &state_dir,
        &peer_cfg.ssh_host,
        peer_cfg.effective_cli_path(),
        remote_args,
        None,
        timeout_secs,
    ) {
        Ok(out) => out,
        Err(e) => return print_peer_err(json_out, "transport_failed", Some(peer), &e.to_string()),
    };

    if !exec.success {
        let stderr = String::from_utf8_lossy(&exec.stderr).trim().to_string();
        return print_peer_err(
            json_out,
            "remote_ls_failed",
            Some(peer),
            if stderr.is_empty() {
                "remote `cc-moss ls --json` failed"
            } else {
                &stderr
            },
        );
    }

    let Some(remote_val) = parse_json_response(&exec.stdout) else {
        return print_peer_err(
            json_out,
            "invalid_remote_json",
            Some(peer),
            "remote `cc-moss ls --json` returned non-JSON output",
        );
    };

    let sessions = remote_val
        .get("sessions")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "peer": peer,
                "transport": "ssh",
                "ssh_host": peer_cfg.ssh_host,
                "sessions": sessions,
            }))
            .unwrap_or_default()
        );
    } else if let Some(arr) = sessions.as_array() {
        if arr.is_empty() {
            println!("No sessions on peer `{peer}`.");
        } else {
            for s in arr {
                let name = s.get("name").and_then(Value::as_str).unwrap_or("-");
                let status = s.get("status").and_then(Value::as_str).unwrap_or("-");
                let agent = s.get("agent").and_then(Value::as_str).unwrap_or("-");
                let slot_id = s
                    .get("id")
                    .or_else(|| s.get("slot_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("-");
                println!("{peer}:{name}  [{status}]  {agent}  ({slot_id})");
            }
        }
    }

    ExitCode::SUCCESS
}

fn cmd_outbox(peer: Option<&str>, json_out: bool) -> ExitCode {
    let state_dir = store_dir::state_dir();
    let now = now_ms();

    let envelopes_res: Result<Vec<MeshEnvelope>> = (|| {
        if let Some(p) = peer {
            let valid = validate_slug(p)?;
            return outbox_list(&state_dir, valid, now);
        }
        let mut all = Vec::new();
        for (p, _) in outbox_list_peers(&state_dir)? {
            all.extend(outbox_list(&state_dir, &p, now)?);
        }
        Ok(all)
    })();

    match envelopes_res {
        Ok(envelopes) => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": JSON_SCHEMA,
                        "ok": true,
                        "peer": peer,
                        "count": envelopes.len(),
                        "envelopes": envelopes,
                    }))
                    .unwrap_or_default()
                );
            } else if envelopes.is_empty() {
                println!("No pending mesh outbox messages.");
            } else {
                for env in &envelopes {
                    let preview: String = env
                        .text
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(50)
                        .collect();
                    println!(
                        "{}  {}/{}:{}  {}  folded={}  {}",
                        env.msg_id,
                        env.to_device,
                        env.to_instance,
                        env.to_slot,
                        env.priority.as_str(),
                        env.folded_count,
                        preview,
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => print_peer_err(json_out, "outbox_list_failed", peer, &e.to_string()),
    }
}

fn cmd_flush(peer: Option<&str>, json_out: bool) -> ExitCode {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => return print_peer_err(json_out, "config_load_failed", peer, &e.to_string()),
    };
    let state_dir = store_dir::state_dir();
    let now = now_ms();

    let target_peers: Vec<String> = if let Some(p) = peer {
        if let Err(e) = validate_slug(p) {
            return print_peer_err(json_out, "invalid_peer", Some(p), &e.to_string());
        }
        if !cfg.peers.contains_key(p) {
            return print_peer_err(
                json_out,
                "unknown_peer",
                Some(p),
                &format!("peer `{p}` is not configured under [peers.{p}]"),
            );
        }
        vec![p.to_string()]
    } else {
        match outbox_list_peers(&state_dir) {
            Ok(list) => list.into_iter().map(|(p, _)| p).collect(),
            Err(e) => return print_peer_err(json_out, "outbox_list_failed", None, &e.to_string()),
        }
    };

    let mut results = Vec::new();
    let mut total_delivered = 0usize;
    let mut total_duplicates = 0usize;
    let mut total_dropped = 0usize;
    let mut total_remaining = 0usize;
    let mut total_unreachable = 0usize;

    for peer_name in target_peers {
        let Some(peer_cfg) = cfg.peers.get(&peer_name) else {
            let rem = outbox_list(&state_dir, &peer_name, now)
                .map(|v| v.len())
                .unwrap_or(0);
            total_remaining += rem;
            total_unreachable += 1;
            results.push(PeerFlushItem {
                peer: peer_name,
                reachable: false,
                remaining: rem,
                error: Some("unknown_peer".to_string()),
                ..PeerFlushItem::default()
            });
            continue;
        };

        match flush_one_peer(&state_dir, &cfg, &peer_name, peer_cfg, now) {
            Ok(item) => {
                total_delivered += item.delivered;
                total_duplicates += item.duplicates;
                total_dropped += item.dropped;
                total_remaining += item.remaining;
                if !item.reachable {
                    total_unreachable += 1;
                }
                results.push(item);
            }
            Err(e) => {
                return print_peer_err(json_out, "flush_failed", Some(&peer_name), &e.to_string());
            }
        }
    }

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "delivered": total_delivered,
                "duplicates": total_duplicates,
                "dropped": total_dropped,
                "remaining": total_remaining,
                "unreachable": total_unreachable,
                "peers": results,
            }))
            .unwrap_or_default()
        );
    } else if results.is_empty() {
        println!("Outbox is empty; nothing to flush.");
    } else {
        for r in &results {
            if r.reachable {
                println!(
                    "Flushed {}: delivered={}, duplicates={}, dropped={}, remaining={}",
                    r.peer, r.delivered, r.duplicates, r.dropped, r.remaining
                );
            } else {
                println!(
                    "Peer {} unreachable (remaining={}): {}",
                    r.peer,
                    r.remaining,
                    r.error.as_deref().unwrap_or("unreachable")
                );
            }
        }
    }

    ExitCode::SUCCESS
}

fn cmd_pull(peer: &str, json_out: bool) -> ExitCode {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            return print_peer_err(json_out, "config_load_failed", Some(peer), &e.to_string())
        }
    };
    let Some(peer_cfg) = cfg.peers.get(peer) else {
        return print_peer_err(
            json_out,
            "unknown_peer",
            Some(peer),
            &format!("peer `{peer}` is not configured under [peers.{peer}]"),
        );
    };

    let state_dir = store_dir::state_dir();
    let now = now_ms();
    match pull_from_peer(&state_dir, &cfg, peer, peer_cfg, now) {
        Ok(summary) => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": JSON_SCHEMA,
                        "ok": true,
                        "peer": summary.peer,
                        "pulled": summary.pulled,
                        "accepted": summary.accepted,
                        "duplicates": summary.duplicates,
                        "rejected": summary.rejected,
                        "deferred_404": summary.deferred_404,
                        "acked": summary.acked,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "Pulled from {}: pulled={}, accepted={}, duplicates={}, rejected={}, acked={}",
                    summary.peer,
                    summary.pulled,
                    summary.accepted,
                    summary.duplicates,
                    summary.rejected,
                    summary.acked
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => print_peer_err(json_out, "pull_failed", Some(peer), &e.to_string()),
    }
}

fn cmd_outbox_export(for_device: &str, json_out: bool) -> ExitCode {
    let valid_device = match validate_slug(for_device) {
        Ok(d) => d,
        Err(e) => return print_peer_err(json_out, "invalid_device", None, &e.to_string()),
    };
    let state_dir = store_dir::state_dir();
    let now = now_ms();
    match outbox_export_for_device(&state_dir, valid_device, now) {
        Ok(envelopes) => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": JSON_SCHEMA,
                        "for_device": valid_device,
                        "count": envelopes.len(),
                        "envelopes": envelopes,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "Exported {} pending outbox envelope(s) for `{valid_device}`.",
                    envelopes.len()
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => print_peer_err(json_out, "outbox_export_failed", None, &e.to_string()),
    }
}

fn cmd_outbox_ack(for_device: &str, ids_csv: &str, json_out: bool) -> ExitCode {
    let valid_device = match validate_slug(for_device) {
        Ok(d) => d,
        Err(e) => return print_peer_err(json_out, "invalid_device", None, &e.to_string()),
    };
    let mut ids = Vec::new();
    for raw in ids_csv.split(',') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        match validate_slug(trimmed) {
            Ok(id) => ids.push(id.to_string()),
            Err(e) => return print_peer_err(json_out, "invalid_msg_id", None, &e.to_string()),
        }
    }

    let state_dir = store_dir::state_dir();
    let now = now_ms();

    let ack_res: Result<usize> = (|| {
        let mut total = outbox_ack(&state_dir, valid_device, &ids, now)?;
        if total < ids.len() {
            for (peer_file, _) in outbox_list_peers(&state_dir)? {
                if peer_file == valid_device {
                    continue;
                }
                let matches_device = peer_file.eq_ignore_ascii_case(valid_device)
                    || outbox_list(&state_dir, &peer_file, now)
                        .map(|envs| {
                            envs.iter()
                                .any(|e| e.to_device.eq_ignore_ascii_case(valid_device))
                        })
                        .unwrap_or(false);
                if matches_device {
                    total += outbox_ack(&state_dir, &peer_file, &ids, now)?;
                }
            }
        }
        Ok(total)
    })();

    match ack_res {
        Ok(acked) => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": JSON_SCHEMA,
                        "for_device": valid_device,
                        "acked": acked,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("Acknowledged {acked} outbox envelope(s) for `{valid_device}`.");
            }
            ExitCode::SUCCESS
        }
        Err(e) => print_peer_err(json_out, "outbox_ack_failed", None, &e.to_string()),
    }
}

fn cmd_status(json_out: bool) -> ExitCode {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => return print_peer_err(json_out, "config_load_failed", None, &e.to_string()),
    };
    let state_dir = store_dir::state_dir();
    let psk_store =
        moss_core::mesh_p2p::default_psk_store(&state_dir, cfg.mesh.effective_psk_service());

    let live = match super::mesh_supervisor::call_local_mesh_uds(
        &state_dir,
        &moss_core::mesh_p2p::LocalMeshRequest::Status,
        Duration::from_secs(2),
    ) {
        Some(moss_core::mesh_p2p::LocalMeshResponse::Status { snapshot }) => Some(snapshot),
        _ => moss_core::mesh_p2p::read_runtime_status(&state_dir),
    };

    let now = now_ms();
    let peers_out: Vec<Value> = cfg
        .peers
        .iter()
        .map(|(name, pcfg)| {
            let live_peer = live
                .as_ref()
                .and_then(|s| s.peers.iter().find(|p| p.peer == *name));
            let has_psk =
                moss_core::mesh_p2p::load_peer_psk(psk_store.as_ref(), name, pcfg).is_ok();
            let depth = outbox_list(&state_dir, name, now)
                .map(|v| v.len())
                .unwrap_or(0);
            json!({
                "peer": name,
                "zone": pcfg.zone,
                "ws_url": pcfg.ws_url,
                "ssh_host": pcfg.ssh_host,
                "psk_configured": has_psk,
                "state": live_peer.map(|l| l.state).unwrap_or_else(|| {
                    if pcfg.ws_url.is_some() {
                        moss_core::mesh_p2p::PeerLinkState::WsReconnecting
                    } else {
                        moss_core::mesh_p2p::PeerLinkState::SshOnly
                    }
                }),
                "peer_node_state": live_peer.map(|l| l.peer_node_state).unwrap_or_default(),
                "rtt_ms": live_peer.and_then(|l| l.rtt_ms),
                "rtt_history_ms": live_peer.map(|l| l.rtt_history_ms.clone()).unwrap_or_default(),
                "via_hub": live_peer.and_then(|l| l.via_hub.clone()),
                "hop_count": live_peer.map(|l| l.hop_count).unwrap_or(0),
                "last_seen_ms": live_peer.and_then(|l| l.last_seen_ms),
                "last_error": live_peer.and_then(|l| l.last_error.clone()),
                "outbox_depth": depth,
            })
        })
        .collect();

    let zones_out: Value = serde_json::to_value(&cfg.zones).unwrap_or_else(|_| json!({}));
    let routes_out: Value = live
        .as_ref()
        .map(|s| serde_json::to_value(&s.routes).unwrap_or_else(|_| json!([])))
        .unwrap_or_else(|| json!([]));

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "ok": true,
                "device_id": effective_device_slug(&cfg),
                "role": cfg.mesh.role,
                "listen_addr": live.as_ref().and_then(|s| s.listen_addr.clone()).or_else(|| cfg.mesh.listen_addr.clone()),
                "allow_cross_zone_relay": cfg.mesh.allow_cross_zone_relay,
                "local_node_state": live.as_ref().map(|s| s.local_node_state).unwrap_or_default(),
                "uds_active": live.as_ref().map(|s| s.uds_active).unwrap_or(false),
                "zones": zones_out,
                "peers": peers_out,
                "routes": routes_out,
            }))
            .unwrap_or_default()
        );
    } else {
        println!(
            "Mesh device: {}  role={}  cross_zone_relay={}  uds={}",
            effective_device_slug(&cfg),
            cfg.mesh.role.as_str(),
            cfg.mesh.allow_cross_zone_relay,
            live.as_ref().map(|s| s.uds_active).unwrap_or(false)
        );
        if let Some(addr) = live
            .as_ref()
            .and_then(|s| s.listen_addr.as_deref())
            .or(cfg.mesh.listen_addr.as_deref())
        {
            println!("Router WS listen: {addr}");
        }
        if !cfg.zones.is_empty() {
            println!("Zones (isolated):");
            for (z, zc) in &cfg.zones {
                println!(
                    "  [{z}] hubs=[{}] failover={}",
                    zc.hubs.join(", "),
                    zc.allow_intra_zone_failover
                );
            }
        }
        for p in &peers_out {
            let via_suffix = p["via_hub"]
                .as_str()
                .map(|h| format!("  via={h}(hops={})", p["hop_count"].as_u64().unwrap_or(0)))
                .unwrap_or_default();
            println!(
                "  {}  zone={}  state={}  psk={}  rtt={}ms  outbox={}{via_suffix}",
                p["peer"].as_str().unwrap_or("-"),
                p["zone"].as_str().unwrap_or("-"),
                p["state"].as_str().unwrap_or("-"),
                p["psk_configured"].as_bool().unwrap_or(false),
                p["rtt_ms"]
                    .as_u64()
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                p["outbox_depth"].as_u64().unwrap_or(0),
            );
        }
    }
    ExitCode::SUCCESS
}

fn cmd_pair(
    peer: &str,
    zone: Option<&str>,
    ws_url: Option<&str>,
    psk_stdin: bool,
    print_psk: bool,
    json_out: bool,
) -> ExitCode {
    if let Err(e) = validate_slug(peer) {
        return print_peer_err(json_out, "invalid_peer", Some(peer), &e.to_string());
    }
    if let Some(z) = zone {
        if let Err(e) = validate_slug(z) {
            return print_peer_err(json_out, "invalid_zone", Some(peer), &e.to_string());
        }
    }
    if let Some(u) = ws_url {
        if let Err(e) = moss_core::mesh_p2p::validate_ws_url(u) {
            return print_peer_err(json_out, "invalid_ws_url", Some(peer), &e.to_string());
        }
    }

    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            return print_peer_err(json_out, "config_load_failed", Some(peer), &e.to_string())
        }
    };
    let state_dir = store_dir::state_dir();

    let (psk, generated) = if psk_stdin {
        let mut raw = String::new();
        if let Err(e) = io::stdin().read_to_string(&mut raw) {
            return print_peer_err(json_out, "stdin_read_failed", Some(peer), &e.to_string());
        }
        let trimmed = raw.trim().to_string();
        if let Err(e) = moss_core::mesh_p2p::validate_psk(&trimmed) {
            return print_peer_err(json_out, "invalid_psk", Some(peer), &e.to_string());
        }
        (trimmed, false)
    } else {
        match moss_core::mesh_p2p::generate_random_hex(moss_core::mesh_p2p::MESH_PSK_BYTES) {
            Ok(hex) => (hex, true),
            Err(e) => return print_peer_err(json_out, "csprng_failed", Some(peer), &e.to_string()),
        }
    };

    let peer_cfg = cfg.peers.get(peer).cloned().unwrap_or_default();
    let keychain_ref = peer_cfg.effective_keychain_ref(peer);
    let store =
        moss_core::mesh_p2p::default_psk_store(&state_dir, cfg.mesh.effective_psk_service());
    if let Err(e) = moss_core::mesh_p2p::save_peer_psk(store.as_ref(), peer, &peer_cfg, &psk) {
        return print_peer_err(json_out, "psk_store_failed", Some(peer), &e.to_string());
    }

    let cfg_updated = if zone.is_some() || ws_url.is_some() {
        let cfg_path = moss_core::config::config_path();
        if let Err(e) = moss_core::mesh_p2p::upsert_peer_ws_config(&cfg_path, peer, zone, ws_url) {
            return print_peer_err(json_out, "config_write_failed", Some(peer), &e.to_string());
        }
        true
    } else {
        false
    };

    if json_out {
        let mut out = json!({
            "schema": JSON_SCHEMA,
            "ok": true,
            "peer": peer,
            "keychain_service": cfg.mesh.effective_psk_service(),
            "keychain_ref": keychain_ref,
            "generated": generated,
            "config_updated": cfg_updated,
            "zone": zone.or(peer_cfg.zone.as_deref()),
            "ws_url": ws_url.or(peer_cfg.ws_url.as_deref()),
        });
        if print_psk {
            out["psk"] = json!(psk);
        }
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else {
        println!(
            "Paired peer `{peer}` (PSK stored in {} / account `{keychain_ref}`, config_updated={cfg_updated}).",
            cfg.mesh.effective_psk_service()
        );
        if print_psk {
            println!("PSK: {psk}");
        } else {
            println!("Re-run with --print-psk (or pipe via --psk-stdin on the remote peer) to sync keys.");
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::config::PeerConfig;
    use moss_core::moss::act::read_audit_entries;
    use moss_core::slot_inbox::{SenderRelation, SlotMessagePriority};

    fn sample_envelope(msg_id: &str, to_slot: &str, now: i64) -> MeshEnvelope {
        MeshEnvelope {
            schema: MESH_ENVELOPE_SCHEMA,
            msg_id: msg_id.to_string(),
            from_device: "studio-b".to_string(),
            from_instance: "default".to_string(),
            from_slot: "watcher".to_string(),
            to_device: "workstation-a".to_string(),
            to_instance: "default".to_string(),
            to_slot: to_slot.to_string(),
            priority: SlotMessagePriority::Normal,
            kind: SlotMessageKind::Chat,
            text: "build green".to_string(),
            dedup_key: None,
            epoch: None,
            watchdog_id: None,
            created_at_ms: now,
            expires_at_ms: now + 60_000,
            folded_count: 0,
        }
    }

    fn cfg_with_peer(peer: &str, allow_inbound: bool) -> Config {
        let mut cfg = Config::default();
        cfg.mesh.device_id = Some("workstation-a".to_string());
        cfg.peers.insert(
            peer.to_string(),
            PeerConfig {
                ssh_host: format!("{peer}-ssh"),
                allow_inbound,
                ..PeerConfig::default()
            },
        );
        cfg
    }

    #[test]
    fn remote_cli_and_arg_validators_block_injection() {
        assert!(validate_remote_cli("cc-moss").is_ok());
        assert!(
            validate_remote_cli("/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli").is_ok()
        );
        assert!(validate_remote_cli("/usr/local/bin/cc-moss").is_ok());

        for bad in [
            "",
            "-oProxyCommand=id",
            "cc-moss; id",
            "cc-moss\nid",
            "cc-moss | sh",
            "$(whoami)",
            "../bin/cc-moss",
            "cc-moss --version",
        ] {
            assert!(
                validate_remote_cli(bad).is_err(),
                "expected bad remote_cli `{bad}` to fail"
            );
        }

        assert!(validate_remote_arg("--from-peer").is_ok());
        assert!(validate_remote_arg("workstation-a").is_ok());
        assert!(validate_remote_arg("id1,id2,id3").is_ok());
        for bad in ["", "a b", "id;rm", "x$(id)", "a\nb", "a'b"] {
            assert!(
                validate_remote_arg(bad).is_err(),
                "expected bad remote_arg `{bad}` to fail"
            );
        }
    }

    #[test]
    fn control_path_respects_macos_sun_path_limit() {
        let short = tempfile::Builder::new()
            .prefix("cm")
            .tempdir_in("/tmp")
            .unwrap();
        let cp = control_path_if_fits(short.path());
        assert!(cp.is_some(), "short /tmp path should fit sun_path limit");
        assert!(cp.unwrap().ends_with("mesh/ssh-%C"));

        let long_nested = short
            .path()
            .join("very-long-nested-directory-name-exceeding-macos-unix-socket-limit");
        std::fs::create_dir_all(&long_nested).unwrap();
        assert!(
            control_path_if_fits(&long_nested).is_none(),
            "long path must cleanly skip ControlMaster to avoid sun_path overflow"
        );
    }

    #[test]
    fn classify_remote_ingest_distinguishes_accept_reject_and_transport_error() {
        let ok_accept = SshExecOutput {
            exit_code: Some(0),
            success: true,
            stdout: br#"{"ok":true,"status":"accepted","code":200,"target_slot_id":"S1","delivery_status":"queued"}"#.to_vec(),
            stderr: Vec::new(),
            elapsed_ms: 12,
        };
        assert_eq!(
            classify_remote_ingest_response(&ok_accept),
            RemoteDeliveryOutcome::Accepted {
                status: "accepted".into(),
                remote_slot_id: Some("S1".into()),
                delivery_status: Some("queued".into()),
                transport: DeliveryTransport::Ssh,
            }
        );
        assert_eq!(
            DeliveryTransport::Ws.direct_audit_message(),
            "delivered directly over ws"
        );
        assert_eq!(
            DeliveryTransport::Ssh.direct_audit_message(),
            "delivered directly over ssh"
        );

        let rej_409 = SshExecOutput {
            exit_code: Some(1),
            success: false,
            stdout: br#"{"ok":false,"status":"rejected","code":409,"reason":"fencing_rejected:watermark_3"}"#.to_vec(),
            stderr: Vec::new(),
            elapsed_ms: 9,
        };
        assert_eq!(
            classify_remote_ingest_response(&rej_409),
            RemoteDeliveryOutcome::ExplicitReject {
                code: 409,
                reason: "fencing_rejected:watermark_3".into(),
            }
        );

        let ssh_offline = SshExecOutput {
            exit_code: Some(255),
            success: false,
            stdout: Vec::new(),
            stderr: b"ssh: connect to host studio-b port 22: Operation timed out\n".to_vec(),
            elapsed_ms: 3001,
        };
        assert!(matches!(
            classify_remote_ingest_response(&ssh_offline),
            RemoteDeliveryOutcome::TransportError(msg) if msg.contains("Operation timed out")
        ));
    }

    #[test]
    fn ingest_routes_moss_enforces_security_gates_and_audits() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let now = 1_800_000_000_000;

        // 1. Unauthorized peer rejected 403 before touching Moss inbox or registry.
        let denied_cfg = cfg_with_peer("studio-b", false);
        let env1 = sample_envelope("01JMESH0000000000000000001", "moss", now);
        let res =
            ingest_into_state_dir(state, &denied_cfg, &env1, Some("studio-b"), false, now).unwrap();
        assert!(matches!(
            res,
            IngestOutcome::Rejected {
                code: 403,
                ref reason,
                ..
            } if reason == "unauthorized_peer"
        ));

        // 2. Authorized peer targeting `moss` lands in Moss inbox with taint_sources.
        let ok_cfg = cfg_with_peer("studio-b", true);
        let res =
            ingest_into_state_dir(state, &ok_cfg, &env1, Some("studio-b"), false, now).unwrap();
        assert!(matches!(
            res,
            IngestOutcome::Accepted {
                ref target,
                ref relation,
                ..
            } if target == "moss" && relation == SenderRelation::Peer.as_str()
        ));
        let moss_msgs = moss_inbox::waiting(&moss::home_dir(state));
        assert_eq!(moss_msgs.len(), 1);
        let stored = moss_msgs[0].1.as_ref().unwrap();
        assert_eq!(stored.from, "peer:studio-b/default:watcher");
        assert_eq!(stored.text, "build green");
        assert_eq!(
            stored.taint_sources,
            Some(vec!["peer:studio-b/default:watcher".to_string()])
        );

        // 3. Replaying same msg_id returns Duplicate without adding a second Moss message.
        let dup =
            ingest_into_state_dir(state, &ok_cfg, &env1, Some("studio-b"), false, now).unwrap();
        assert_eq!(
            dup,
            IngestOutcome::Duplicate {
                msg_id: "01JMESH0000000000000000001".to_string()
            }
        );
        assert_eq!(moss_inbox::waiting(&moss::home_dir(state)).len(), 1);

        // 4. Non-existent local slot returns 404 target_not_found.
        let env2 = sample_envelope("01JMESH0000000000000000002", "ghost-slot", now);
        let not_found =
            ingest_into_state_dir(state, &ok_cfg, &env2, Some("studio-b"), false, now).unwrap();
        assert!(matches!(
            not_found,
            IngestOutcome::Rejected {
                code: 404,
                ref reason,
                ..
            } if reason == "target_not_found"
        ));

        let audits = read_audit_entries(state, 10);
        assert_eq!(audits.len(), 4);
        assert_eq!(audits[0].action.as_deref(), Some("mesh_ingress_reject"));
        assert_eq!(audits[1].action.as_deref(), Some("mesh_ingress_duplicate"));
        assert_eq!(audits[2].action.as_deref(), Some("mesh_ingress_accept"));
        assert_eq!(audits[3].action.as_deref(), Some("mesh_ingress_reject"));
    }
}
