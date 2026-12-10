//! Experimental [`HostBackend`] implementation for Rex (`rex 1.0.1` CLI contract)
//! plus strict OSC 7501 (`com.superlogical.terminal` `program_status`) bridging.
//!
//! All CLI invocations go through [`RexRunner`] so unit tests exercise the exact
//! argument contract without touching any live Rex server on the host.

use std::io::BufRead;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Context as _, Result};
use serde::Deserialize;
use serde_json::Value;

use crate::command::{output_with_timeout, run_with_timeout, RunError};
use crate::host::{
    BackendKind, Capabilities, HostBackend, HostCaptureOptions, HostEnv, HostHandle, HostedSession,
    SendTextOptions, SpawnSpec, SpawnedSession,
};
use crate::registry::Registry;
use crate::slot::Status;
use crate::status::{parse_osc7501_payload, ParsedOsc7501};
use crate::tmux::NewSessionFailure;

/// Rex block creator name for native terminal blocks emitting OSC 7501 updates.
const REX_TERMINAL_CREATOR: &str = "com.superlogical.terminal";

/// Maximum accepted byte length of a single NDJSON line from `rex events --json`.
/// Lines exceeding this limit are discarded without unbounded allocation.
pub const MAX_REX_EVENT_LINE_BYTES: usize = 64 * 1024;

/// Low-level subprocess runner for `rex` CLI invocations.
pub trait RexRunner {
    fn run(&self, args: &[String]) -> Result<String>;
}

/// Real `rex` CLI runner executing `bin` directly via `execve` with a bounded timeout.
pub struct ProcessRexRunner {
    pub bin: PathBuf,
    pub timeout: Duration,
}

impl RexRunner for ProcessRexRunner {
    fn run(&self, args: &[String]) -> Result<String> {
        let subcmd = extract_rex_subcommand(args);
        let mut cmd = Command::new(&self.bin);
        // Never inherit REX_SERVER (Rex docs warn a dead REX_SERVER may silently fall back locally).
        cmd.env_remove("REX_SERVER").args(args);
        let out = match run_with_timeout(&mut cmd, self.timeout) {
            Ok(out) => out,
            Err(RunError::TimedOut) => {
                if subcmd == "new" {
                    return Err(NewSessionFailure::Unconfirmed.into());
                }
                bail!("rex {subcmd} did not finish");
            }
            Err(RunError::NotStarted(err)) => {
                bail!("rex {subcmd} failed to start: {err}");
            }
            Err(RunError::Stopped) => {
                bail!("rex {subcmd} was stopped");
            }
        };
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            let why = why.trim();
            if subcmd == "new" && is_duplicate_name_error(why) {
                return Err(NewSessionFailure::DuplicateName.into());
            }
            if why.is_empty() {
                bail!("rex {subcmd} failed");
            }
            bail!("rex {subcmd} failed: {why}");
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// Output of `rex version --json` (strictly local, never connects to a server).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RexVersion {
    pub rex_version: String,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub api_revision: Option<u32>,
}

/// Experimental [`HostBackend`] backed by the `rex` CLI.
pub struct RexBackend<R: RexRunner = ProcessRexRunner> {
    bin: PathBuf,
    server: Option<String>,
    runner: R,
}

impl RexBackend<ProcessRexRunner> {
    pub fn with_timeout(server: Option<String>, timeout: Duration) -> Self {
        let bin = resolve_rex_bin();
        let runner = ProcessRexRunner {
            bin: bin.clone(),
            timeout,
        };
        Self {
            bin,
            server: server.filter(|s| !s.trim().is_empty()),
            runner,
        }
    }

    pub fn for_handle(handle: &HostHandle, timeout: Duration) -> Result<Self> {
        ensure_rex_handle(handle)?;
        let server = validate_optional_server(handle.endpoint.as_deref())?.map(String::from);
        Ok(Self::with_timeout(server, timeout))
    }
}

impl<R: RexRunner> RexBackend<R> {
    pub fn new(server: Option<String>, runner: R) -> Self {
        Self::with_bin(resolve_rex_bin(), server, runner)
    }

    pub fn with_bin(bin: PathBuf, server: Option<String>, runner: R) -> Self {
        Self {
            bin,
            server: server.filter(|s| !s.trim().is_empty()),
            runner,
        }
    }

    pub fn runner(&self) -> &R {
        &self.runner
    }

    /// Query the `rex` binary version locally (`rex version --json`).
    pub fn version(&self) -> Option<RexVersion> {
        let args = vec!["version".to_string(), "--json".to_string()];
        let out = self.runner.run(&args).ok()?;
        let parsed: RexVersion = serde_json::from_str(&out).ok()?;
        (!parsed.rex_version.trim().is_empty()).then_some(parsed)
    }

    /// Build a non-autostarting `rex events --json` streaming command.
    ///
    /// Always passes either `-s <session_id>` or `--all` because `rex events`
    /// without a session selector omits `block_event` records.
    pub fn events_command(&self, session_id: Option<&str>) -> Result<Command> {
        let server = validate_optional_server(self.server.as_deref())?;
        let sid = match session_id {
            Some(s) => Some(validate_safe_arg("session_id", s)?),
            None => None,
        };
        let mut cmd = Command::new(&self.bin);
        cmd.env_remove("REX_SERVER").arg("--autostart=false");
        if let Some(s) = server {
            cmd.args(["-S", s]);
        }
        cmd.arg("events");
        if let Some(s) = sid {
            cmd.args(["-s", s]);
        } else {
            cmd.arg("--all");
        }
        cmd.arg("--json");
        Ok(cmd)
    }

    /// Query current OSC 7501 `program_status` records for a Rex terminal block.
    ///
    /// Every candidate record is validated through [`parse_rex_program_status_record`]
    /// (which enforces [`parse_osc7501_payload`]). Invalid records are ignored.
    pub fn query_program_status(
        &self,
        handle: &HostHandle,
    ) -> Result<Option<(ParsedOsc7501, Option<i64>)>> {
        let block_id = require_block(handle)?;
        let session_id = optional_session_id(handle)?;
        let server = resolve_server(self.server.as_deref(), handle.endpoint.as_deref())?;
        let mut args = Vec::with_capacity(11);
        args.push("--autostart=false".to_string());
        push_server_args(&mut args, server);
        args.push("block".to_string());
        args.push("call".to_string());
        push_session_arg(&mut args, session_id);
        args.push("-b".to_string());
        args.push(block_id.to_string());
        args.push("program_status".to_string());

        let out = self.runner.run(&args)?;
        let val: Value = serde_json::from_str(&out).context("parse rex program_status JSON")?;
        let Some(records) = val.get("records").and_then(Value::as_array) else {
            return Ok(None);
        };

        let mut best: Option<(i64, bool, usize, ParsedOsc7501, Option<i64>)> = None;
        for (idx, record) in records.iter().enumerate() {
            let Some((parsed, updated_at_ms)) = parse_rex_program_status_record(record) else {
                continue;
            };
            let is_root = record
                .get("id")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty);
            let sort_ts = updated_at_ms.unwrap_or(i64::MIN);
            let replace = match &best {
                None => true,
                Some((best_ts, best_root, best_idx, _, _)) => {
                    (sort_ts, is_root, idx) > (*best_ts, *best_root, *best_idx)
                }
            };
            if replace {
                best = Some((sort_ts, is_root, idx, parsed, updated_at_ms));
            }
        }
        Ok(best.map(|(_, _, _, parsed, updated_at_ms)| (parsed, updated_at_ms)))
    }

    fn query_block_pid(
        &self,
        server: Option<&str>,
        session_id: &str,
        block_id: &str,
    ) -> Option<u32> {
        let mut args = Vec::with_capacity(11);
        args.push("--autostart=false".to_string());
        push_server_args(&mut args, server);
        args.push("block".to_string());
        args.push("call".to_string());
        args.push("-s".to_string());
        args.push(session_id.to_string());
        args.push("-b".to_string());
        args.push(block_id.to_string());
        args.push("process".to_string());

        let out = self.runner.run(&args).ok()?;
        parse_process_pid(&out)
    }
}

impl<R: RexRunner> HostBackend for RexBackend<R> {
    fn kind(&self) -> BackendKind {
        BackendKind::Rex
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            respawn_in_place: false,
            sync_name: false,
            osc_status: true,
        }
    }

    fn spawn(&self, spec: &SpawnSpec<'_>) -> Result<SpawnedSession> {
        let server = validate_optional_server(self.server.as_deref())?;
        let name = validate_safe_arg("session name", spec.name)?;
        validate_cwd(spec.cwd)?;
        if spec.argv.is_empty() {
            bail!("rex spawn requires non-empty argv");
        }
        for arg in spec.argv {
            if arg.contains('\0') {
                bail!("rex spawn argv must not contain NUL bytes");
            }
        }
        reject_secret_env_in_argv(spec.argv)?;

        // Security invariant: always pass `--shell=none` and `--` before argv,
        // and NEVER emit `rex new --env` (Rex persists `--env` in terminal metadata).
        let mut args = Vec::with_capacity(9 + spec.argv.len());
        push_server_args(&mut args, server);
        args.push("new".to_string());
        args.push(format!("--cwd={}", spec.cwd));
        args.push("--shell=none".to_string());
        args.push("--json".to_string());
        args.push(name.to_string());
        args.push("--".to_string());
        for arg in spec.argv {
            args.push((*arg).to_string());
        }

        let out = self.runner.run(&args)?;
        let created: RexNewResponse =
            serde_json::from_str(&out).context("parse rex new --json output")?;
        let session_id = validate_safe_arg("rex session_id", created.session_id.trim())
            .context("invalid session_id returned by rex new")?
            .to_string();
        let block_id = created
            .initial_windows
            .into_iter()
            .flat_map(|w| w.block_ids.into_iter())
            .find(|id| !id.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("rex new --json output missing initial block_id"))?;
        let block_id = validate_safe_arg("rex block_id", block_id.trim())
            .context("invalid block_id returned by rex new")?
            .to_string();

        let pid = self
            .query_block_pid(server, &session_id, &block_id)
            .unwrap_or(0);

        Ok(SpawnedSession {
            handle: HostHandle {
                backend: BackendKind::Rex,
                endpoint: server.map(String::from),
                session_id: Some(session_id),
                session_name: Some(name.to_string()),
                pane_id: Some(block_id),
            },
            pid,
            start_command: spec.argv.join(" "),
        })
    }

    fn attach_command(&self, handle: &HostHandle) -> Result<Command> {
        let block_id = require_block(handle)?;
        let session_id = optional_session_id(handle)?;
        let server = resolve_server(self.server.as_deref(), handle.endpoint.as_deref())?;
        let mut cmd = Command::new(&self.bin);
        cmd.env_remove("REX_SERVER").arg("--autostart=false");
        if let Some(s) = server {
            cmd.args(["-S", s]);
        }
        cmd.arg("focus");
        if let Some(sid) = session_id {
            cmd.args(["-s", sid]);
        }
        // `rex focus` takes the target block/window ID positionally (no `-b` flag).
        cmd.args(["--", block_id]);
        Ok(cmd)
    }

    fn send_text(
        &self,
        handle: &HostHandle,
        text: &str,
        _opts: &SendTextOptions<'_>,
    ) -> Result<()> {
        let block_id = require_block(handle)?;
        let session_id = optional_session_id(handle)?;
        let server = resolve_server(self.server.as_deref(), handle.endpoint.as_deref())?;
        if text.contains('\0') {
            bail!("rex send_text cannot contain NUL bytes");
        }
        let mut args = Vec::with_capacity(10);
        args.push("--autostart=false".to_string());
        push_server_args(&mut args, server);
        args.push("send".to_string());
        push_session_arg(&mut args, session_id);
        args.push("-b".to_string());
        args.push(block_id.to_string());
        args.push("--".to_string());
        args.push(text.to_string());
        self.runner.run(&args)?;
        Ok(())
    }

    fn send_key(&self, handle: &HostHandle, key: &str) -> Result<()> {
        let block_id = require_block(handle)?;
        let session_id = optional_session_id(handle)?;
        let server = resolve_server(self.server.as_deref(), handle.endpoint.as_deref())?;
        let normalized = normalize_rex_key(key)?;
        let mut args = Vec::with_capacity(10);
        args.push("--autostart=false".to_string());
        push_server_args(&mut args, server);
        args.push("send-key".to_string());
        push_session_arg(&mut args, session_id);
        args.push("-b".to_string());
        args.push(block_id.to_string());
        args.push("--".to_string());
        args.push(normalized);
        self.runner.run(&args)?;
        Ok(())
    }

    fn capture(&self, handle: &HostHandle, opts: HostCaptureOptions) -> Result<String> {
        let block_id = require_block(handle)?;
        let session_id = optional_session_id(handle)?;
        let server = resolve_server(self.server.as_deref(), handle.endpoint.as_deref())?;
        let format = if opts.escape_sequences { "vt" } else { "text" };
        let mut args = Vec::with_capacity(11);
        args.push("--autostart=false".to_string());
        push_server_args(&mut args, server);
        args.push("capture".to_string());
        push_session_arg(&mut args, session_id);
        args.push("-b".to_string());
        args.push(block_id.to_string());
        args.push(format!("--format={format}"));
        args.push("--trim".to_string());

        let raw = self.runner.run(&args)?;
        Ok(truncate_tail_lines(&raw, opts.tail_lines))
    }

    fn kill(&self, handle: &HostHandle) -> Result<()> {
        let session_id = require_session_id(handle)?;
        let server = resolve_server(self.server.as_deref(), handle.endpoint.as_deref())?;
        let mut args = Vec::with_capacity(6);
        args.push("--autostart=false".to_string());
        push_server_args(&mut args, server);
        args.push("kill".to_string());
        args.push("--".to_string());
        args.push(session_id.to_string());
        match self.runner.run(&args) {
            Ok(_) => Ok(()),
            Err(err) if is_rex_session_already_gone(&err) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn list(&self) -> Result<Vec<HostedSession>> {
        let server = validate_optional_server(self.server.as_deref())?;
        let mut args = Vec::with_capacity(6);
        args.push("--autostart=false".to_string());
        push_server_args(&mut args, server);
        args.push("ls".to_string());
        args.push("--json".to_string());
        args.push("--short=false".to_string());

        let raw = match self.runner.run(&args) {
            Ok(out) => out,
            Err(err) if is_rex_no_server_error(&err) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let parsed: RexListResponse =
            serde_json::from_str(&raw).context("parse rex ls --json output")?;
        let endpoint = server.map(String::from);
        let mut out = Vec::new();
        for s in parsed.sessions.unwrap_or_default() {
            let sid = s.session_id.trim();
            if sid.is_empty() || validate_safe_arg("session_id", sid).is_err() {
                continue;
            }
            let name = s
                .label
                .as_deref()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .unwrap_or(sid)
                .to_string();
            let attached = s.attached.unwrap_or_else(|| s.clients.unwrap_or(0) > 0);
            let activity_ms = s
                .updated_at
                .as_ref()
                .and_then(parse_json_timestamp_ms)
                .or_else(|| {
                    s.last_activity_at
                        .as_ref()
                        .and_then(parse_json_timestamp_ms)
                })
                .unwrap_or(0);
            let path = s.cwd.or(s.path).unwrap_or_default();
            out.push(HostedSession {
                handle: HostHandle {
                    backend: BackendKind::Rex,
                    endpoint: endpoint.clone(),
                    session_id: Some(sid.to_string()),
                    session_name: Some(name.clone()),
                    pane_id: None,
                },
                name,
                activity_ms,
                attached,
                path,
            });
        }
        Ok(out)
    }

    fn locate_from_env(&self, env: &HostEnv) -> Option<HostHandle> {
        let server = validate_optional_server(self.server.as_deref()).ok()?;
        let block_id = match env
            .rex_block
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => Some(validate_safe_arg("REX_BLOCK", raw).ok()?.to_string()),
            None => None,
        };
        let env_sid = match env
            .rex_session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => Some(validate_safe_arg("REX_SESSION", raw).ok()?.to_string()),
            None => None,
        };
        if block_id.is_none() && env_sid.is_none() {
            return None;
        }

        let mut session_id = env_sid;
        let mut endpoint = server.map(String::from);

        if block_id.is_some() && session_id.is_none() {
            let mut args = Vec::with_capacity(5);
            args.push("--autostart=false".to_string());
            push_server_args(&mut args, server);
            args.push("whoami".to_string());
            args.push("--json".to_string());
            if let Ok(raw) = self.runner.run(&args) {
                if let Ok(whoami) = serde_json::from_str::<RexWhoamiResponse>(&raw) {
                    if let Some(sid) = whoami
                        .session_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .and_then(|s| validate_safe_arg("session_id", s).ok())
                    {
                        session_id = Some(sid.to_string());
                    }
                    if endpoint.is_none() {
                        if let Some(ep) = whoami
                            .endpoint
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .and_then(|s| validate_safe_arg("endpoint", s).ok())
                        {
                            endpoint = Some(ep.to_string());
                        }
                    }
                }
            }
        }

        Some(HostHandle {
            backend: BackendKind::Rex,
            endpoint,
            session_id,
            session_name: None,
            pane_id: block_id,
        })
    }
}

/// Parsed `terminal.program_status_changed` event from `rex events --json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RexProgramStatusEvent {
    pub session_id: String,
    pub block_id: String,
    pub record_id: Option<String>,
    pub status: ParsedOsc7501,
    pub updated_at_ms: Option<i64>,
}

/// Resolve the `rex` binary path (`CC_MOSS_REX_BIN`, else `"rex"` on `PATH`).
pub fn resolve_rex_bin() -> PathBuf {
    std::env::var_os("CC_MOSS_REX_BIN")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("rex"))
}

/// Probe the installed `rex` version locally (`rex version --json`) without
/// connecting to or autostarting a server.
pub fn detect_version() -> Option<RexVersion> {
    let mut cmd = Command::new(resolve_rex_bin());
    cmd.env_remove("REX_SERVER").args(["version", "--json"]);
    let out = output_with_timeout(&mut cmd, Duration::from_secs(3))?;
    if !out.status.success() {
        return None;
    }
    let parsed: RexVersion = serde_json::from_slice(&out.stdout).ok()?;
    (!parsed.rex_version.trim().is_empty()).then_some(parsed)
}

/// Returns `true` when an environment variable name looks like it may carry a
/// secret or credential and MUST NEVER be passed via `rex new --env`.
pub fn is_secret_env_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return false;
    }
    const EXACT: &[&str] = &[
        "KEY",
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "PASS",
        "AUTH",
        "AUTHORIZATION",
        "COOKIE",
        "CREDENTIAL",
        "CREDENTIALS",
        "APIKEY",
    ];
    if EXACT.contains(&upper.as_str()) {
        return true;
    }
    const SUBSTRINGS: &[&str] = &[
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "ACCESS_KEY",
        "AUTH_KEY",
        "SIGNING_KEY",
        "SESSION_KEY",
        "MASTER_KEY",
        "ENCRYPTION_KEY",
        "CREDENTIAL",
        "COOKIE",
        "BEARER",
        "DATABASE_URL",
        "ANTHROPIC_AUTH",
        "OPENAI_API",
        "GEMINI_API",
        "GOOGLE_API",
    ];
    if SUBSTRINGS.iter().any(|needle| upper.contains(needle)) {
        return true;
    }
    const SUFFIXES: &[&str] = &[
        "_KEY",
        "_SECRET",
        "_TOKEN",
        "_PASSWORD",
        "_PASSWD",
        "_PASS",
        "_AUTH",
        "_CRED",
        "_CREDENTIALS",
        "_CREDENTIAL",
        "_DSN",
        "_PAT",
    ];
    SUFFIXES.iter().any(|suffix| upper.ends_with(suffix))
}

/// Whether an error from `rex kill` plainly means the target session or server
/// is already gone (as opposed to permission denied, timeout, or another error).
pub fn is_rex_session_already_gone(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}").to_ascii_lowercase();
    msg.contains("not found")
        || msg.contains("matches nothing")
        || msg.contains("no such session")
        || msg.contains("session does not exist")
        || is_rex_no_server_error_msg(&msg)
}

/// Normalize a key name (tmux or Rex syntax) into Rex's lowercase `+` syntax.
pub fn normalize_rex_key(key: &str) -> Result<String> {
    if key.is_empty()
        || key.chars().any(is_forbidden_control_or_bidi)
        || key.chars().any(char::is_whitespace)
    {
        bail!("invalid rex key: {key:?}");
    }
    if key.starts_with('-') {
        bail!("rex key must not start with '-': {key:?}");
    }

    // Handle tmux-style `C-`, `M-`, `S-` prefix chains (e.g. `C-u`, `C-M-a`, `S-Tab`).
    let mut rest = key;
    let mut mods: Vec<&'static str> = Vec::new();
    loop {
        if let Some(after) = rest.strip_prefix("C-") {
            if !after.is_empty() {
                mods.push("ctrl");
                rest = after;
                continue;
            }
        } else if let Some(after) = rest.strip_prefix("M-") {
            if !after.is_empty() {
                mods.push("alt");
                rest = after;
                continue;
            }
        } else if let Some(after) = rest.strip_prefix("S-") {
            if !after.is_empty() {
                mods.push("shift");
                rest = after;
                continue;
            }
        }
        break;
    }

    if !mods.is_empty() {
        let base = normalize_single_key_token(rest)?;
        let mut out = mods.join("+");
        out.push('+');
        out.push_str(&base);
        return Ok(out);
    }

    // Handle Rex-style `mod+key` chords (e.g. `ctrl+c`, `shift+left`).
    if key.contains('+') {
        let parts: Vec<&str> = key.split('+').collect();
        if parts.len() < 2 || parts.iter().any(|p| p.is_empty()) {
            bail!("malformed rex key chord: {key:?}");
        }
        let mut normalized = Vec::with_capacity(parts.len());
        for &m in &parts[..parts.len() - 1] {
            let lower = m.to_ascii_lowercase();
            let canon = match lower.as_str() {
                "ctrl" | "control" => "ctrl",
                "alt" | "meta" => "alt",
                "shift" => "shift",
                "super" | "cmd" | "command" => "super",
                _ => bail!("unknown rex key modifier `{m}` in {key:?}"),
            };
            normalized.push(canon.to_string());
        }
        let base = normalize_single_key_token(parts[parts.len() - 1])?;
        normalized.push(base);
        return Ok(normalized.join("+"));
    }

    // Special tmux key that expands to a modifier chord.
    if key.eq_ignore_ascii_case("btab") {
        return Ok("shift+tab".to_string());
    }

    normalize_single_key_token(key)
}

/// Convert a Rex `program_status` JSON record into a strictly validated
/// [`ParsedOsc7501`] and optional Unix-millisecond timestamp.
///
/// Always validates through [`parse_osc7501_payload`] so control characters,
/// Unicode BiDi overrides, unknown states, and oversized details fail closed.
pub fn parse_rex_program_status_record(record: &Value) -> Option<(ParsedOsc7501, Option<i64>)> {
    let obj = record.as_object()?;
    let raw_state = obj.get("state")?.as_str()?;
    if raw_state.is_empty()
        || raw_state.len() > crate::status::MAX_OSC7501_BYTES
        || raw_state.contains(';')
        || raw_state.contains('=')
        || raw_state.chars().any(is_forbidden_control_or_bidi)
    {
        return None;
    }

    let detail = obj
        .get("msg")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            obj.get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        });
    if let Some(text) = detail {
        if text.len() > crate::status::MAX_OSC7501_DETAIL_BYTES {
            return None;
        }
    }

    // Reject control/BiDi characters in any text metadata field (never silently strip).
    for field in ["kind", "app", "effective_app", "msg", "title"] {
        if let Some(val) = obj.get(field).and_then(Value::as_str) {
            if matches!(field, "msg" | "title")
                && val.len() > crate::status::MAX_OSC7501_DETAIL_BYTES
            {
                return None;
            }
            if val.len() > crate::status::MAX_OSC7501_BYTES
                || val.chars().any(is_forbidden_control_or_bidi)
            {
                return None;
            }
        }
    }

    let raw_kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let reason = match raw_kind {
        None => None,
        Some("auth") => Some("input"),
        Some(k) if k.contains(';') || k.contains('=') => return None,
        Some(k) => Some(k),
    };

    let program = obj
        .get("effective_app")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            obj.get("app")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        });
    if let Some(app) = program {
        if app.contains(';') || app.contains('=') {
            return None;
        }
    }

    let mut payload = format!("v=1;state={raw_state}");
    if let Some(r) = reason {
        payload.push_str(";reason=");
        payload.push_str(r);
    }
    if let Some(app) = program {
        payload.push_str(";program=");
        payload.push_str(app);
    }
    if let Some(text) = detail {
        payload.push_str(";detail_b64=");
        payload.push_str(&encode_rfc4648_base64(text.as_bytes()));
    }

    let parsed = parse_osc7501_payload(&payload).ok()?;
    let updated_at_ms = obj
        .get("updated_at_ms")
        .and_then(parse_json_timestamp_ms)
        .or_else(|| obj.get("updated_at").and_then(parse_json_timestamp_ms));

    Some((parsed, updated_at_ms))
}

/// Parse one NDJSON line from `rex events --json` for a `program_status_changed`
/// block event emitted by `com.superlogical.terminal`.
pub fn parse_rex_program_status_event(line: &str) -> Option<RexProgramStatusEvent> {
    let (session_id, block_id, name, ep) = parse_terminal_block_event(line)?;
    if name != "program_status_changed" {
        return None;
    }
    let record_id = ep.get("id").and_then(Value::as_str).map(String::from);
    if let Some(id) = record_id.as_deref() {
        if id.chars().any(is_forbidden_control_or_bidi) {
            return None;
        }
    }
    let record = ep.get("record")?;
    let (status, updated_at_ms) = parse_rex_program_status_record(record)?;
    Some(RexProgramStatusEvent {
        session_id,
        block_id,
        record_id,
        status,
        updated_at_ms,
    })
}

/// Parse one NDJSON line from `rex events --json` for a `program_status_removed`
/// block event emitted by `com.superlogical.terminal`.
///
/// Returns `(session_id, block_id, removed_record_ids)`.
pub fn parse_rex_program_status_removed(line: &str) -> Option<(String, String, Vec<String>)> {
    let (session_id, block_id, name, ep) = parse_terminal_block_event(line)?;
    if name != "program_status_removed" {
        return None;
    }
    let ids = if let Some(arr) = ep.get("ids").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let s = item.as_str()?;
            if s.chars().any(is_forbidden_control_or_bidi) {
                return None;
            }
            out.push(s.to_string());
        }
        out
    } else {
        let single = ep.get("id").and_then(Value::as_str)?;
        if single.chars().any(is_forbidden_control_or_bidi) {
            return None;
        }
        vec![single.to_string()]
    };
    Some((session_id, block_id, ids))
}

/// Stream NDJSON lines from `rex events --json`, applying validated OSC 7501
/// status transitions (and root record removals) to matching running Rex slots.
///
/// Returns the number of registry updates applied.
pub fn ingest_rex_events_reader<R: BufRead>(
    registry: &Registry,
    mut reader: R,
    now_ms: impl Fn() -> i64,
) -> Result<usize> {
    let mut applied = 0usize;
    let mut buf = Vec::new();
    loop {
        let line = match read_bounded_line(&mut reader, &mut buf, MAX_REX_EVENT_LINE_BYTES)? {
            BoundedLine::Eof => break,
            BoundedLine::Skipped => continue,
            BoundedLine::Line(line) => line,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(ev) = parse_rex_program_status_event(trimmed) {
            let now = now_ms();
            let ts = ev.updated_at_ms.unwrap_or(now);
            if !crate::status::is_fresh_osc(ts, now) {
                continue;
            }
            let slots = registry.slots()?;
            if let Some(slot) = find_matching_rex_slot(&slots, &ev.session_id, &ev.block_id) {
                if registry.apply_osc_status(&slot.slot_id, ev.status.state, ts)? {
                    applied += 1;
                }
            }
        } else if let Some((session_id, block_id, ids)) = parse_rex_program_status_removed(trimmed)
        {
            // Only removing the root status record (`""`) clears the slot's OSC status.
            if !ids.iter().any(String::is_empty) {
                continue;
            }
            let slots = registry.slots()?;
            if let Some(slot) = find_matching_rex_slot(&slots, &session_id, &block_id) {
                if slot.osc_state.is_some() || slot.osc_updated_at_ms.is_some() {
                    registry.clear_osc_status(&slot.slot_id)?;
                    applied += 1;
                }
            }
        }
    }
    Ok(applied)
}

// ---------------------------------------------------------------- internals

#[derive(Deserialize)]
struct RexNewResponse {
    session_id: String,
    #[serde(default)]
    initial_windows: Vec<RexInitialWindow>,
}

#[derive(Deserialize)]
struct RexInitialWindow {
    #[serde(default)]
    block_ids: Vec<String>,
}

#[derive(Deserialize)]
struct RexListResponse {
    #[serde(default)]
    sessions: Option<Vec<RexListSession>>,
}

#[derive(Deserialize)]
struct RexListSession {
    session_id: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    attached: Option<bool>,
    #[serde(default)]
    clients: Option<usize>,
    #[serde(default)]
    updated_at: Option<Value>,
    #[serde(default)]
    last_activity_at: Option<Value>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Deserialize)]
struct RexWhoamiResponse {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    endpoint: Option<String>,
}

fn find_matching_rex_slot<'a>(
    slots: &'a [crate::slot::Slot],
    session_id: &str,
    block_id: &str,
) -> Option<&'a crate::slot::Slot> {
    slots.iter().find(|slot| {
        if slot.status != Status::Running || slot.backend != BackendKind::Rex {
            return false;
        }
        let Some(handle) = slot.resolved_host_handle() else {
            return false;
        };
        if handle.backend != BackendKind::Rex {
            return false;
        }
        if handle.pane_id.as_deref() != Some(block_id) {
            return false;
        }
        match handle.session_id.as_deref().filter(|s| !s.is_empty()) {
            Some(known_sid) => known_sid == session_id,
            None => true,
        }
    })
}

fn parse_terminal_block_event(line: &str) -> Option<(String, String, String, Value)> {
    if line.len() > MAX_REX_EVENT_LINE_BYTES {
        return None;
    }
    let val: Value = serde_json::from_str(line).ok()?;
    if val.get("type")?.as_str()? != "session_event" {
        return None;
    }
    let sp = val.get("payload")?;
    let session_id = validate_safe_arg("session_id", sp.get("session_id")?.as_str()?)
        .ok()?
        .to_string();
    let ev = sp.get("event")?;
    if ev.get("type")?.as_str()? != "block_event" {
        return None;
    }
    let bp = ev.get("payload")?;
    if bp.get("creator_name")?.as_str()? != REX_TERMINAL_CREATOR {
        return None;
    }
    let name = bp.get("name")?.as_str()?.to_string();
    let block_id = validate_safe_arg("block_id", bp.get("block_id")?.as_str()?)
        .ok()?
        .to_string();
    let ep = bp.get("payload")?.clone();
    Some((session_id, block_id, name, ep))
}

fn ensure_rex_handle(handle: &HostHandle) -> Result<()> {
    if handle.backend != BackendKind::Rex {
        bail!(
            "RexBackend cannot operate on {} handle",
            handle.backend.as_str()
        );
    }
    Ok(())
}

fn require_block(handle: &HostHandle) -> Result<&str> {
    ensure_rex_handle(handle)?;
    let raw = handle
        .pane_id
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| anyhow::anyhow!("rex handle is missing pane_id (block id)"))?;
    validate_safe_arg("block_id", raw)
}

fn require_session_id(handle: &HostHandle) -> Result<&str> {
    ensure_rex_handle(handle)?;
    let raw = handle
        .session_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("rex handle is missing session_id"))?;
    validate_safe_arg("session_id", raw)
}

fn optional_session_id(handle: &HostHandle) -> Result<Option<&str>> {
    match handle.session_id.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => Ok(Some(validate_safe_arg("session_id", raw)?)),
        None => Ok(None),
    }
}

fn validate_optional_server(server: Option<&str>) -> Result<Option<&str>> {
    match server.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Ok(Some(validate_safe_arg("rex server", s)?)),
        None => Ok(None),
    }
}

fn resolve_server<'a>(
    backend_server: Option<&'a str>,
    handle_endpoint: Option<&'a str>,
) -> Result<Option<&'a str>> {
    let chosen = backend_server
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| handle_endpoint.map(str::trim).filter(|s| !s.is_empty()));
    validate_optional_server(chosen)
}

fn validate_safe_arg<'a>(label: &str, value: &'a str) -> Result<&'a str> {
    if value.trim().is_empty() {
        bail!("rex {label} must not be empty");
    }
    if value.trim_start().starts_with('-') {
        bail!("rex {label} must not start with '-': {value:?}");
    }
    if value.chars().any(is_forbidden_control_or_bidi) {
        bail!("rex {label} contains forbidden control or BiDi characters");
    }
    Ok(value)
}

enum BoundedLine {
    Eof,
    Skipped,
    Line(String),
}

/// Read one `\n`-delimited line from `reader` while enforcing `max_bytes`.
/// Oversized or invalid UTF-8 lines are drained up to `\n` or EOF without
/// unbounded heap growth so subsequent valid lines continue to be processed.
fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<BoundedLine> {
    buf.clear();
    let mut oversized = false;
    let mut saw_any = false;
    loop {
        let avail = match reader.fill_buf() {
            Ok(chunk) => chunk,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if avail.is_empty() {
            if !saw_any {
                return Ok(BoundedLine::Eof);
            }
            break;
        }
        saw_any = true;
        let newline_pos = avail.iter().position(|&b| b == b'\n');
        let (segment, consumed, finished) = match newline_pos {
            Some(pos) => (&avail[..pos], pos + 1, true),
            None => (avail, avail.len(), false),
        };
        if !oversized {
            let effective = if finished {
                segment.strip_suffix(b"\r").unwrap_or(segment)
            } else {
                segment
            };
            if buf.len().saturating_add(effective.len()) > max_bytes {
                oversized = true;
                buf.clear();
            } else {
                buf.extend_from_slice(effective);
            }
        }
        reader.consume(consumed);
        if finished {
            break;
        }
    }
    if oversized {
        return Ok(BoundedLine::Skipped);
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    match std::str::from_utf8(buf) {
        Ok(s) => Ok(BoundedLine::Line(s.to_owned())),
        Err(_) => Ok(BoundedLine::Skipped),
    }
}

fn is_env_wrapper(prog: &str) -> bool {
    prog == "env"
        || std::path::Path::new(prog)
            .file_name()
            .and_then(|n| n.to_str())
            == Some("env")
}

/// Reject secret `KEY=VAL` assignments passed through a leading `env` wrapper
/// before `rex new -- ...` so credentials cannot leak into Rex RPC arguments.
fn reject_secret_env_in_argv(argv: &[&str]) -> Result<()> {
    let Some(&prog) = argv.first() else {
        return Ok(());
    };
    if !is_env_wrapper(prog) {
        return Ok(());
    }
    let mut i = 1usize;
    let mut after_double_dash = false;
    while i < argv.len() {
        let arg = argv[i];
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                i += 1;
                continue;
            }
            if matches!(
                arg,
                "-u" | "--unset" | "-C" | "--chdir" | "-P" | "-a" | "--argv0"
            ) {
                i += 2;
                continue;
            }
            if matches!(arg, "-S" | "--split-string") {
                if let Some(&split_arg) = argv.get(i + 1) {
                    for token in split_arg.split_whitespace() {
                        if let Some((key, _)) = token.split_once('=') {
                            if !key.is_empty() && is_secret_env_key(key) {
                                bail!(
                                    "rex spawn refuses secret environment variable `{key}` in argv"
                                );
                            }
                        }
                    }
                }
                i += 2;
                continue;
            }
            if let Some(split_val) = arg.strip_prefix("--split-string=") {
                for token in split_val.split_whitespace() {
                    if let Some((key, _)) = token.split_once('=') {
                        if !key.is_empty() && is_secret_env_key(key) {
                            bail!("rex spawn refuses secret environment variable `{key}` in argv");
                        }
                    }
                }
                i += 1;
                continue;
            }
            if arg.starts_with('-') {
                i += 1;
                continue;
            }
        }
        if let Some((key, _)) = arg.split_once('=') {
            if !key.is_empty() {
                if is_secret_env_key(key) {
                    bail!("rex spawn refuses secret environment variable `{key}` in argv");
                }
                i += 1;
                continue;
            }
        }
        break;
    }
    Ok(())
}

fn validate_cwd(cwd: &str) -> Result<()> {
    if cwd.trim().is_empty() {
        bail!("rex cwd must not be empty");
    }
    if cwd.chars().any(is_forbidden_control_or_bidi) {
        bail!("rex cwd contains forbidden control or BiDi characters");
    }
    Ok(())
}

fn is_forbidden_control_or_bidi(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{2028}'..='\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}

fn push_server_args(args: &mut Vec<String>, server: Option<&str>) {
    if let Some(s) = server {
        args.push("-S".to_string());
        args.push(s.to_string());
    }
}

fn push_session_arg(args: &mut Vec<String>, session_id: Option<&str>) {
    if let Some(sid) = session_id {
        args.push("-s".to_string());
        args.push(sid.to_string());
    }
}

fn truncate_tail_lines(raw: &str, tail_lines: Option<usize>) -> String {
    let Some(limit) = tail_lines else {
        return raw.to_string();
    };
    if limit == 0 {
        return String::new();
    }
    let lines: Vec<&str> = raw.lines().collect();
    if lines.len() <= limit {
        return raw.to_string();
    }
    let mut out = lines[lines.len() - limit..].join("\n");
    if raw.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn parse_process_pid(raw: &str) -> Option<u32> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let pid_of = |field: &str| {
        val.get(field)
            .and_then(|v| v.get("pid"))
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok())
            .filter(|&p| p > 0)
    };
    pid_of("child").or_else(|| pid_of("foreground"))
}

fn parse_json_timestamp_ms(val: &Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return (n > 0).then_some(n);
    }
    let s = val.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    let dt = time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()?;
    i64::try_from(dt.unix_timestamp_nanos() / 1_000_000).ok()
}

fn is_rex_no_server_error(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}").to_ascii_lowercase();
    is_rex_no_server_error_msg(&msg)
}

fn is_rex_no_server_error_msg(msg: &str) -> bool {
    msg.contains("no server running")
        || msg.contains("server is not running")
        || msg.contains("no rex server is running")
        || msg.contains("no rex server was running")
        || msg.contains("connection refused")
        || msg.contains("no such file or directory")
}

fn is_duplicate_name_error(stderr: &str) -> bool {
    let msg = stderr.to_ascii_lowercase();
    msg.contains("already exists") || msg.contains("duplicate session")
}

fn extract_rex_subcommand(args: &[String]) -> &str {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if matches!(
            a,
            "-S" | "--server" | "-C" | "--client" | "--timeout" | "--color"
        ) {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        return a;
    }
    ""
}

fn normalize_single_key_token(token: &str) -> Result<String> {
    if token.is_empty() || token.starts_with('-') {
        bail!("invalid rex key token: {token:?}");
    }
    let mapped = match token.to_ascii_lowercase().as_str() {
        "enter" | "return" | "cr" => Some("enter"),
        "escape" | "esc" => Some("escape"),
        "tab" => Some("tab"),
        "bspace" | "backspace" => Some("backspace"),
        "dc" | "delete" | "del" => Some("delete"),
        "space" => Some("space"),
        "up" => Some("up"),
        "down" => Some("down"),
        "left" => Some("left"),
        "right" => Some("right"),
        "home" => Some("home"),
        "end" => Some("end"),
        "ppage" | "pageup" | "page_up" => Some("pageup"),
        "npage" | "pagedown" | "page_down" => Some("pagedown"),
        "ic" | "insert" => Some("insert"),
        _ => None,
    };
    if let Some(m) = mapped {
        return Ok(m.to_string());
    }
    // Physical bracketed key like `[Slash]` preserves case inside brackets.
    if token.starts_with('[') && token.ends_with(']') && token.len() >= 3 {
        let inner = &token[1..token.len() - 1];
        if inner.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Ok(token.to_string());
        }
        bail!("invalid rex physical key token: {token:?}");
    }
    let lower = token.to_ascii_lowercase();
    if lower
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'/' | b'.' | b','))
    {
        return Ok(lower);
    }
    bail!("unsupported rex key token: {token:?}")
}

fn encode_rfc4648_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    #[test]
    fn no_server_error_matches_real_rex_1_0_1_strings() {
        assert!(is_rex_no_server_error_msg(
            "rex ls failed: error: no rex server is running at /tmp/rex.sock, and autostart is disabled"
        ));
        assert!(is_rex_no_server_error_msg(
            "rex kill failed: no rex server was running"
        ));
        assert!(!is_rex_no_server_error_msg(
            "rex ls failed: permission denied"
        ));
    }

    #[test]
    fn validate_safe_arg_rejects_leading_whitespace_dash() {
        assert!(validate_safe_arg("server", " -evil").is_err());
        assert!(validate_safe_arg("server", "\t--flag").is_err());
        assert!(validate_safe_arg("server", "   ").is_err());
        assert_eq!(validate_safe_arg("server", "lab").unwrap(), "lab");
    }

    #[test]
    fn bounded_line_reader_drains_oversized_lines_without_unbounded_growth() {
        // Use a tiny 8-byte BufReader capacity to exercise multi-chunk boundary handling.
        let oversized = format!("{}\n", "Z".repeat(256));
        let data = format!("ok-1\r\n{oversized}ok-2\n");
        let mut reader = BufReader::with_capacity(8, data.as_bytes());
        let mut buf = Vec::new();

        match read_bounded_line(&mut reader, &mut buf, 64).unwrap() {
            BoundedLine::Line(s) => assert_eq!(s, "ok-1"),
            _ => panic!("expected first line"),
        }
        match read_bounded_line(&mut reader, &mut buf, 64).unwrap() {
            BoundedLine::Skipped => {}
            _ => panic!("expected oversized line to be skipped"),
        }
        assert!(
            buf.capacity() <= 64,
            "oversized line must never grow buffer beyond max_bytes: cap={}",
            buf.capacity()
        );
        match read_bounded_line(&mut reader, &mut buf, 64).unwrap() {
            BoundedLine::Line(s) => assert_eq!(s, "ok-2"),
            _ => panic!("expected subsequent valid line after oversized line"),
        }
        assert!(matches!(
            read_bounded_line(&mut reader, &mut buf, 64).unwrap(),
            BoundedLine::Eof
        ));
    }

    #[test]
    fn reject_secret_env_in_argv_blocks_secrets_and_allows_benign_keys() {
        assert!(reject_secret_env_in_argv(&["/usr/bin/env", "API_KEY=123", "claude"]).is_err());
        assert!(reject_secret_env_in_argv(&[
            "env",
            "-u",
            "SSH_TTY",
            "ANTHROPIC_AUTH_TOKEN=tok",
            "claude"
        ])
        .is_err());
        assert!(reject_secret_env_in_argv(&[
            "/usr/bin/env",
            "-u",
            "ANTHROPIC_API_KEY",
            "CC_MOSS_SLOT_ID=01JTEST",
            "CC_MOSS_HOST_BACKEND=rex",
            "/bin/claude",
            "--name=demo"
        ])
        .is_ok());
    }
}
