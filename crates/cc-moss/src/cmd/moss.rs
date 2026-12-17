//! Moss, the resident Claude Code session: `cc-moss moss start|stop|status`,
//! `moss profile`, the guard hook Moss's own settings call, the install and
//! doctor steps, and the part of `daemon run` that keeps it alive.
//!
//! The rules (home layout, the guard's decision, when to restart) are in
//! `moss_core::moss`; this file talks to tmux, the registry and the files.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::agent::AgentKind;
use moss_core::command::run_with_timeout;
use moss_core::config::{Config, MossMode, PersonaDials};
use moss_core::host::{AnyHostBackend, HostBackend, HostCaptureOptions, HostHandle};
use moss_core::moss::dir::Dir;
use moss_core::moss::guard::{self, Decision};
use moss_core::moss::home::{self, File, Kind};
use moss_core::moss::keeper::{self, Action, Keeper};
use moss_core::moss::{self, Stored};
use moss_core::moss::{chat, inbox, reply};
use moss_core::proc::Liveness;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, rfc3339};
use moss_core::store_dir;
use moss_core::tmux::{IsolatedSessionSpec, IsolatedStart, ProcessRunner, Socket, Tmux};

use super::{app, daemon, launch, setup};

const BOOTSTRAP_TMPL: &str = include_str!("../../templates/moss/BOOTSTRAP.md.tmpl");
pub(crate) const SECURITY_MD: &str = include_str!("../../templates/moss/SECURITY.md");
pub(crate) const IDENTITY_MD: &str = include_str!("../../templates/moss/IDENTITY.md");
pub(crate) const SOUL_MD: &str = include_str!("../../templates/moss/SOUL.md");
const USER_MD: &str = include_str!("../../templates/moss/USER.md");
const HEARTBEAT_TEMPLATE: &str = include_str!("../../templates/moss/HEARTBEAT.md");
pub(crate) const PROFILE_SKILL: &str =
    include_str!("../../templates/moss/skills/moss-profile/SKILL.md");
pub(crate) const SESSIONS_SKILL: &str =
    include_str!("../../templates/moss/skills/moss-sessions/SKILL.md");
pub(crate) const SESSIONS_TEAM_GOVERNANCE_REF: &str =
    include_str!("../../templates/moss/skills/moss-sessions/references/team-governance.md");
pub(crate) const DOCTOR_SKILL: &str =
    include_str!("../../templates/moss/skills/moss-doctor/SKILL.md");
pub(crate) const DOCTOR_FAILURE_REASONS_REF: &str =
    include_str!("../../templates/moss/skills/moss-doctor/references/failure-reasons.md");
pub(crate) const BRAIN_SKILL: &str =
    include_str!("../../templates/moss/skills/moss-brain/SKILL.md");
pub(crate) const VOICE_SKILL: &str =
    include_str!("../../templates/moss/skills/moss-voice/SKILL.md");
pub(crate) const EVOLVE_SKILL: &str =
    include_str!("../../templates/moss/skills/moss-evolve/SKILL.md");
pub(crate) const SLACK_CHAT_SKILL: &str =
    include_str!("../../templates/moss/skills/moss-slack-chat/SKILL.md");

/// What the guard hook is called as: `cc-moss hook moss-guard`.
pub const GUARD_EVENT: &str = "moss-guard";

/// What Moss's Stop hook is called as: `cc-moss hook moss-stop`.
pub const STOP_EVENT: &str = "moss-stop";

/// How long tmux may take to answer.
const TMUX_TIMEOUT: Duration = Duration::from_secs(5);
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Every file of Moss's home for the default Claude backend; `exe` is the
/// cc-moss its guard hook runs and `state` the state directory the home is in.
#[cfg(test)]
pub fn files(exe: &str, state: &Path) -> Vec<File> {
    files_for(AgentKind::Claude, exe, state)
}

/// Every file of Moss's home for `backend` (`claude` or `agy`) in Steward mode.
#[cfg(test)]
pub fn files_for(backend: AgentKind, exe: &str, state: &Path) -> Vec<File> {
    files_for_mode(backend, MossMode::Steward, exe, state)
}

/// Every file of Moss's home for `backend` (`claude` or `agy`) and `mode` (`steward` or `host`).
pub fn files_for_mode(backend: AgentKind, mode: MossMode, exe: &str, state: &Path) -> Vec<File> {
    files_in_for_mode(
        backend,
        mode,
        exe,
        state,
        config_dir().as_deref(),
        agy_config_dir().as_deref(),
    )
}

/// [`files`] with Claude Code's folder given (`config_dir`).
#[cfg(test)]
fn files_in(exe: &str, state: &Path, config_dir: Option<&Path>) -> Vec<File> {
    files_in_for_mode(
        AgentKind::Claude,
        MossMode::Steward,
        exe,
        state,
        config_dir,
        None,
    )
}

#[cfg(test)]
fn files_in_for(
    backend: AgentKind,
    exe: &str,
    state: &Path,
    claude_config_dir: Option<&Path>,
    agy_config_dir: Option<&Path>,
) -> Vec<File> {
    files_in_for_mode(
        backend,
        MossMode::Steward,
        exe,
        state,
        claude_config_dir,
        agy_config_dir,
    )
}

fn files_in_for_mode(
    backend: AgentKind,
    mode: MossMode,
    exe: &str,
    state: &Path,
    claude_config_dir: Option<&Path>,
    agy_config_dir: Option<&Path>,
) -> Vec<File> {
    let managed = |path, text: &str| File {
        path,
        text: text.to_string(),
        kind: Kind::Managed,
    };
    let user = |path, text: &str| File {
        path,
        text: text.to_string(),
        kind: Kind::User,
    };
    let home = moss::home_dir(state);
    let persona_name = resolve_persona_name(state, &home);
    let default_identity = render_default_identity_md(&persona_name);
    let rendered_security = render_security_md(backend, mode, false);
    match backend {
        AgentKind::Claude => {
            let rendered_claude = render_claude_md_for_mode(mode, state, &home);
            vec![
                managed("CLAUDE.md", &rendered_claude),
                managed("SECURITY.md", &rendered_security),
                managed(
                    ".claude/settings.json",
                    &settings_json_for_mode(mode, exe, state, claude_config_dir),
                ),
                managed(".claude/skills/moss-profile/SKILL.md", PROFILE_SKILL),
                managed(".claude/skills/moss-sessions/SKILL.md", SESSIONS_SKILL),
                managed(
                    ".claude/skills/moss-sessions/references/team-governance.md",
                    SESSIONS_TEAM_GOVERNANCE_REF,
                ),
                managed(".claude/skills/moss-doctor/SKILL.md", DOCTOR_SKILL),
                managed(
                    ".claude/skills/moss-doctor/references/failure-reasons.md",
                    DOCTOR_FAILURE_REASONS_REF,
                ),
                managed(".claude/skills/moss-brain/SKILL.md", BRAIN_SKILL),
                managed(".claude/skills/moss-voice/SKILL.md", VOICE_SKILL),
                managed(".claude/skills/moss-evolve/SKILL.md", EVOLVE_SKILL),
                managed(".claude/skills/moss-slack-chat/SKILL.md", SLACK_CHAT_SKILL),
                user("IDENTITY.md", &default_identity),
                user("SOUL.md", SOUL_MD),
                user("USER.md", USER_MD),
                user("HEARTBEAT.md", HEARTBEAT_TEMPLATE),
            ]
        }
        AgentKind::Agy => {
            let rendered_agents = render_agy_agents_md_for_mode(mode, state, &home);
            vec![
                managed("AGENTS.md", &rendered_agents),
                managed("SECURITY.md", &rendered_security),
                managed(
                    ".agents/hooks.json",
                    &agy_hooks_json_for_mode(mode, exe, state),
                ),
                managed(
                    ".agents/settings.json",
                    &agy_settings_json_for_mode(mode, state, claude_config_dir, agy_config_dir),
                ),
                managed(".agents/skills/moss-profile/SKILL.md", PROFILE_SKILL),
                managed(".agents/skills/moss-sessions/SKILL.md", SESSIONS_SKILL),
                managed(
                    ".agents/skills/moss-sessions/references/team-governance.md",
                    SESSIONS_TEAM_GOVERNANCE_REF,
                ),
                managed(".agents/skills/moss-doctor/SKILL.md", DOCTOR_SKILL),
                managed(
                    ".agents/skills/moss-doctor/references/failure-reasons.md",
                    DOCTOR_FAILURE_REASONS_REF,
                ),
                managed(".agents/skills/moss-brain/SKILL.md", BRAIN_SKILL),
                managed(".agents/skills/moss-voice/SKILL.md", VOICE_SKILL),
                managed(".agents/skills/moss-evolve/SKILL.md", EVOLVE_SKILL),
                managed(".agents/skills/moss-slack-chat/SKILL.md", SLACK_CHAT_SKILL),
                user("IDENTITY.md", &default_identity),
                user("SOUL.md", SOUL_MD),
                user("USER.md", USER_MD),
                user("HEARTBEAT.md", HEARTBEAT_TEMPLATE),
            ]
        }
    }
}

/// The files of Moss's home the sandbox keeps shell commands from writing
/// (cc-moss's, the persona — which changes only through `cc-moss moss profile` —
/// and `skills-user`, which changes only through `cc-moss moss skill propose|patch`
/// plus Owner approval).
const SHELL_READ_ONLY: &[&str] = &[
    "SECURITY.md",
    "CLAUDE.md",
    "AGENTS.md",
    "SESSIONS.md",
    "PERSONA_DIALS.md",
    "IDENTITY.md",
    "SOUL.md",
    "USER.md",
    "HEARTBEAT.md",
    "cron",
    "skills-user",
    "skill-overrides",
    "upgrade-ideas",
];

/// Where Claude Code and Antigravity keep every session's transcript, and their
/// own records/backups (`.claude.json.backup`, `.claude.json.bak.<time>`). The
/// sandbox takes the `*` as a pattern; the plain names stay in case it ever doesn't.
const PRIVATE_READS: &[&str] = &[
    "~/.claude",
    "~/.claude.json",
    "~/.claude.json.backup",
    "~/.claude.json*",
    "~/.gemini",
];

/// Claude Code's folder when it is not `~/.claude`: `[claude] config_dir`
/// in cc-moss's config, else `CLAUDE_CONFIG_DIR`. Claude Code keeps there
/// what it otherwise keeps in `~/.claude` and `~/.claude.json`.
pub(super) fn config_dir() -> Option<PathBuf> {
    let configured = moss_core::config::Config::load()
        .ok()
        .and_then(|c| c.claude.config_dir);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_config_dir(
        configured.as_deref(),
        std::env::var_os("CLAUDE_CONFIG_DIR")
            .as_deref()
            .map(Path::new),
        home.as_deref(),
    )
}

/// Antigravity's config folder when it is not `~/.gemini`: `[agy] config_dir`
/// in cc-moss's config, else `GEMINI_CONFIG_DIR`.
fn agy_config_dir() -> Option<PathBuf> {
    let configured = moss_core::config::Config::load()
        .ok()
        .and_then(|c| c.agy.config_dir);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_config_dir(
        configured.as_deref(),
        std::env::var_os("GEMINI_CONFIG_DIR")
            .as_deref()
            .map(Path::new),
        home.as_deref(),
    )
}

/// The config's folder (`~` read as `home`) over the environment's; only
/// an absolute one.
fn resolve_config_dir(
    configured: Option<&str>,
    env: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    let configured = configured
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| match (c.strip_prefix('~'), home) {
            (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => {
                h.join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(c),
        });
    configured
        .or_else(|| env.map(Path::to_path_buf))
        .filter(|p| p.is_absolute())
}

/// `CLAUDE_CONFIG_DIR` as this shell has it, when Moss's settings
/// (`settings`, the text of its `.claude/settings.json`) don't keep Moss
/// out of it: the daemon didn't see it.
pub fn fence_gap(settings: &str, env: Option<&Path>) -> Option<PathBuf> {
    let env = env.filter(|e| e.is_absolute())?;
    let value: serde_json::Value = serde_json::from_str(settings).ok()?;
    let covered = value["sandbox"]["filesystem"]["denyRead"]
        .as_array()
        .is_some_and(|all| {
            all.iter()
                .filter_map(serde_json::Value::as_str)
                .any(|d| env.starts_with(d))
        });
    (!covered).then(|| env.to_path_buf())
}

/// Moss's own copy of the user's API provider (F24), in its home: the
/// provider's `env` keys and `apiKeyHelper`, values included, mode 600.
/// Claude Code reads it as local settings (`--setting-sources
/// project,local`); Moss's shell may not read it.
pub const PROVIDER_FILE: &str = ".claude/settings.local.json";

/// The commands OwnerMain Moss runs outside the sandbox: persona updates
/// (`moss profile`) and skill proposals (`moss skill propose|patch`), which
/// enforce their own validation and write into sandbox-protected paths.
const PROFILE_COMMAND: &str = "cc-moss moss profile *";
const SKILL_PROPOSE_COMMAND: &str = "cc-moss moss skill propose *";
const SKILL_PATCH_COMMAND: &str = "cc-moss moss skill patch *";
const EVOLVE_PROPOSE_COMMAND: &str = "cc-moss moss evolve propose *";
const EVOLVE_ROLLBACK_COMMAND: &str = "cc-moss moss evolve rollback*";

/// Moss's project settings.
///
/// - The Stop hook marks every ended turn, so the daemon takes the reply.
/// - The guard before every tool call (`*`). The `|| exit 2` blocks the
///   tool also when cc-moss cannot run at all (missing, crashed): Claude
///   Code lets a tool through on any other failure. The home is in the
///   command, not taken from the environment.
/// - The Bash sandbox, on and strict: shell commands write only in the home
///   (the working directory), the per-user temp folder and the registry
///   cc-moss's own commands update; no retry outside it; Claude Code
///   refuses to start rather than run without it.
#[cfg(test)]
fn settings_json(exe: &str, state: &Path, config_dir: Option<&Path>) -> String {
    settings_json_for_mode(MossMode::Steward, exe, state, config_dir)
}

fn settings_json_for_mode(
    mode: MossMode,
    exe: &str,
    state: &Path,
    config_dir: Option<&Path>,
) -> String {
    let home = moss::home_dir(state);
    let command = match mode {
        MossMode::Steward => format!(
            "{} hook {GUARD_EVENT} --home {} || exit 2",
            shell_quote(exe),
            shell_quote(&home.to_string_lossy())
        ),
        MossMode::Host => format!(
            "{} hook {GUARD_EVENT} --mode host --home {} || exit 2",
            shell_quote(exe),
            shell_quote(&home.to_string_lossy())
        ),
    };
    let stop = format!(
        "{} hook {STOP_EVENT} --home {}",
        shell_quote(exe),
        shell_quote(&home.to_string_lossy())
    );
    let value = match mode {
        MossMode::Steward => {
            // Nothing outside the home: not even the registry. Moss reads it (cc-moss
            // opens it read-only for Moss); what it changes goes through `moss act`.
            let allow_write: Vec<String> = Vec::new();
            let deny_write: Vec<String> = SHELL_READ_ONLY
                .iter()
                .chain(guard::CONVERSATION)
                .chain(&[".claude"])
                .map(|f| format!("./{f}"))
                .collect();
            let deny_read: Vec<String> = PRIVATE_READS
                .iter()
                .map(|p| p.to_string())
                .chain(config_dir.map(|c| c.to_string_lossy().into_owned()))
                .chain(agy_config_dir().map(|c| c.to_string_lossy().into_owned()))
                .chain([state.to_string_lossy().into_owned()])
                // Inside its home, which it may read otherwise: the provider's
                // token is Claude Code's, not its shell's.
                .chain([
                    format!("./{PROVIDER_FILE}"),
                    home.join(PROVIDER_FILE).to_string_lossy().into_owned(),
                ])
                .collect();
            serde_json::json!({
                "hooks": {
                    "PreToolUse": [{
                        "matcher": "*",
                        "hooks": [{ "type": "command", "command": command }]
                    }],
                    "Stop": [{
                        "hooks": [{ "type": "command", "command": stop }]
                    }]
                },
                // No file tools at all (a deny rule holds in bypass mode too): they
                // check a path and open it later, outside the sandbox, so a link
                // swapped in between leads them anywhere. Moss reads and writes
                // with the shell, where the sandbox decides at the moment of use.
                "permissions": {
                    "deny": guard::FILE_TOOLS
                },
                "sandbox": {
                    "enabled": true,
                    "failIfUnavailable": true,
                    "allowUnsandboxedCommands": false,
                    "autoAllowBashIfSandboxed": true,
                    "excludedCommands": [
                        PROFILE_COMMAND,
                        SKILL_PROPOSE_COMMAND,
                        SKILL_PATCH_COMMAND,
                        EVOLVE_PROPOSE_COMMAND,
                        EVOLVE_ROLLBACK_COMMAND
                    ],
                    "filesystem": {
                        "allowWrite": allow_write,
                        "denyWrite": deny_write,
                        // Other sessions' conversations are not Moss's to read: not
                        // Claude Code's folder, not cc-moss's state (the registry, other sessions' questions),
                        // except its own home (the working directory) inside it.
                        "denyRead": deny_read,
                        "allowRead": ["."]
                    },
                    // It looks after sessions on this Mac: no network.
                    "network": {
                        "allowedDomains": []
                    }
                }
            })
        }
        MossMode::Host => {
            // Host mode lifts the workspace sandbox and file-tool deny list while
            // keeping PreToolUse (`moss-guard --mode host`) and Stop (`moss-stop`).
            serde_json::json!({
                "hooks": {
                    "PreToolUse": [{
                        "matcher": "*",
                        "hooks": [{ "type": "command", "command": command }]
                    }],
                    "Stop": [{
                        "hooks": [{ "type": "command", "command": stop }]
                    }]
                }
            })
        }
    };
    // Moss starts without the user's settings (`--setting-sources
    // project,local`): cc-moss's own hooks, which record it, go here too.
    // The bypass warning is answered in the local settings
    // ([`PROVIDER_FILE`]): Claude Code ignores that key in a project's.
    let value = moss_core::settings_json::install(&value, exe).unwrap_or(value);
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
    text.push('\n');
    text
}

/// Canonicalize `path` even when its leaf directories do not exist yet, by
/// canonicalizing the deepest existing ancestor and rejoining the remaining
/// components (prevents macOS `/tmp` vs `/private/tmp` and `/var` vs
/// `/private/var` mismatches in AGY `trustedWorkspaces` and `permissions.deny`).
fn canonicalize_path(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
        if let Ok(mut canon) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                canon.push(part);
            }
            return canon;
        }
    }
    path.to_path_buf()
}

/// Antigravity CLI (`agy`) settings passed via `--settings` for `mode`.
///
/// - `Steward`: follows the T1.1 P5 probe contract (`enableTerminalSandbox: true`,
///   `allowNonWorkspaceAccess: false`, `toolPermission: "proceed-in-sandbox"`,
///   `permissions.deny` blocking `mcp(*)` and private Claude/Gemini/state paths).
/// - `Host`: lifts workspace sandbox (`enableTerminalSandbox: false`,
///   `allowNonWorkspaceAccess: true`, `toolPermission: "always-proceed"`) while
///   keeping `trustedWorkspaces` canonicalized and `moss-guard --agent agy --mode host`
///   enforced via `.agents/hooks.json`.
fn agy_settings_json_for_mode(
    mode: MossMode,
    state: &Path,
    claude_config_dir: Option<&Path>,
    agy_config_dir: Option<&Path>,
) -> String {
    let canonical_state = canonicalize_path(state);
    let canonical_home = canonicalize_path(&moss::home_dir(state));
    let value = match mode {
        MossMode::Steward => {
            // AGY's Seatbelt sandbox compiler compiles `read_file(...)` deny
            // rules directly into sandbox rules and rejects both globs (`*`,
            // `**`) and non-absolute `~/` paths (`globs not supported` /
            // `non-absolute file path`). Emit canonical absolute paths only;
            // directory paths block the entire subtree in Seatbelt.
            let mut deny: Vec<String> = vec!["mcp(*)".to_string()];
            let mut push_read_deny = |p: &Path| {
                let canon = canonicalize_path(p);
                let rule = format!("read_file({})", canon.display());
                if !deny.contains(&rule) {
                    deny.push(rule);
                }
            };
            if let Some(user_home) = std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
            {
                let canon_user_home = canonicalize_path(&user_home);
                for rel in [".claude", ".claude.json", ".claude.json.backup", ".gemini"] {
                    push_read_deny(&canon_user_home.join(rel));
                }
                // Resolve any existing `~/.claude.json.*` backups to concrete
                // non-glob absolute paths because AGY's Seatbelt compiler rejects `*`.
                if let Ok(entries) = std::fs::read_dir(&canon_user_home) {
                    for entry in entries.flatten() {
                        if let Some(name) = entry.file_name().to_str() {
                            if name.starts_with(".claude.json.") {
                                push_read_deny(&entry.path());
                            }
                        }
                    }
                }
            }
            for rel in [
                "registry.db",
                "registry.db-wal",
                "registry.db-shm",
                "search.db",
                "search.db-wal",
                "search.db-shm",
                "daemon",
                "asks",
                "ask",
                "hook.log",
                "audit.jsonl",
                "audit.jsonl.1",
                "name-scan.json",
            ] {
                push_read_deny(&canonical_state.join(rel));
            }
            // Protect residual `.claude/` provider/settings inside Moss home after
            // switching from Claude to AGY, plus cc-moss's own config folder.
            push_read_deny(&canonical_home.join(".claude"));
            if let Some(cfg_dir) = moss_core::config::config_path().parent() {
                push_read_deny(cfg_dir);
            }
            for dir in [claude_config_dir, agy_config_dir].into_iter().flatten() {
                push_read_deny(dir);
            }
            serde_json::json!({
                "trustedWorkspaces": [canonical_home.to_string_lossy()],
                "enableTerminalSandbox": true,
                "allowNonWorkspaceAccess": false,
                "toolPermission": "proceed-in-sandbox",
                "permissions": {
                    "deny": deny,
                }
            })
        }
        MossMode::Host => {
            serde_json::json!({
                "trustedWorkspaces": [canonical_home.to_string_lossy()],
                "enableTerminalSandbox": false,
                "allowNonWorkspaceAccess": true,
                "toolPermission": "always-proceed",
            })
        }
    };
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
    text.push('\n');
    text
}

/// Workspace `.agents/hooks.json` for AGY Moss under named hook `"cc-moss-moss"`.
///
/// - `PreToolUse` (`matcher: "*"`) runs `moss-guard --agent agy [--mode host]`
///   with a fail-closed `|| echo '{"decision":"deny",...}'` fallback.
/// - `Stop` (flat handler array) marks the end of each turn via `moss-stop`.
fn agy_hooks_json_for_mode(mode: MossMode, exe: &str, state: &Path) -> String {
    let canonical_home = canonicalize_path(&moss::home_dir(state));
    let q_exe = shell_quote(exe);
    let q_home = shell_quote(&canonical_home.to_string_lossy());
    let mode_flag = match mode {
        MossMode::Steward => "",
        MossMode::Host => " --mode host",
    };
    let guard_command = format!(
        "[ -x {q_exe} ] && {q_exe} hook {GUARD_EVENT} --agent agy{mode_flag} --home {q_home} || echo '{{\"decision\":\"deny\",\"reason\":\"cc-moss guard unavailable\"}}'"
    );
    let stop_command =
        format!("[ -x {q_exe} ] && {q_exe} hook {STOP_EVENT} --agent agy --home {q_home} || true");
    let value = serde_json::json!({
        "cc-moss-moss": {
            "enabled": true,
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{
                    "type": "command",
                    "command": guard_command,
                    "timeout": moss_core::agy_hooks_json::HOOK_TIMEOUT_SECS,
                }]
            }],
            "Stop": [{
                "type": "command",
                "command": stop_command,
                "timeout": moss_core::agy_hooks_json::HOOK_TIMEOUT_SECS,
            }]
        }
    });
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
    text.push('\n');
    text
}

/// `'text'` for a POSIX shell.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The state directory the daemon uses (the one its LaunchAgent pins).
fn state() -> PathBuf {
    daemon::state()
}

/// The tmux socket name for Moss. Debug builds take `CC_MOSS_MOSS_SOCKET`.
/// A test that did not set it (`CC_MOSS_FORBID_LAUNCHCTL` is there) gets
/// `None`, and so does every test of a release build, where the override is
/// not read: no test ever reaches the real Moss.
fn socket() -> Option<String> {
    if let Some(name) = app::test_override("CC_MOSS_MOSS_SOCKET") {
        return Some(name.to_string_lossy().into_owned()).filter(|n| !n.is_empty());
    }
    if std::env::var_os("CC_MOSS_FORBID_LAUNCHCTL").is_some() {
        return None;
    }
    Some(moss::SOCKET.to_string())
}

/// `tmux -L <socket> -f /dev/null`: Moss's server never reads the
/// user's tmux.conf (no plugins, no `remain-on-exit` or `destroy-unattached`
/// that would change how Moss lives and dies).
pub(super) fn isolated_tmux(socket: &str) -> Tmux<ProcessRunner> {
    Tmux::with_timeout(Socket::Isolated(socket.to_string()), TMUX_TIMEOUT)
}

/// A session named like Moss's on its server with no Moss pane in it: what
/// is left after its Claude Code exited while a window someone opened kept
/// the session (or a Moss from before the mark). Ended, so a fresh Moss can
/// start under that name.
fn clear_leftover(socket: &str, log: &dyn Fn(&str)) {
    let target = format!("={}", moss::SESSION);
    let tmux = isolated_tmux(socket);
    if tmux.has_session(&target) && look(socket).live.is_empty() {
        let _ = tmux.kill_session(&target);
        log("moss: its tmux session was there without Moss in it; ended it");
    }
}

/// Leave only detach bound on Moss's server.
fn lock_keys(socket: &str) {
    let _ = isolated_tmux(socket).lock_detach_only();
}

/// What Moss's tmux server holds. A dead Moss kept on screen by
/// `remain-on-exit` is cleared away here.
pub(super) fn look(socket: &str) -> keeper::Seen {
    let tmux = isolated_tmux(socket);
    let seen = match tmux.list_all_panes(keeper::PANES_FORMAT) {
        Ok(stdout) => keeper::classify_panes(true, &stdout, ""),
        Err(err) => {
            let why = format!("{err:#}");
            keeper::classify_panes(false, "", &why)
        }
    };
    for id in &seen.dead {
        let _ = tmux.kill_session(id);
    }
    seen
}

/// Whether Moss runs. Only tmux saying plainly that it does not counts as
/// dead.
fn liveness(socket: &str) -> Liveness {
    look(socket).liveness
}

/// Maximum bytes embedded per user profile file inside AGY's rendered
/// `AGENTS.md` so oversized edits cannot bloat the system prompt.
const MAX_EMBEDDED_BOOTSTRAP_BYTES: usize = 16 * 1024;

/// Read `<home>/<name>` only when it is a plain regular file (never following
/// symlinks), bounded to `MAX_EMBEDDED_BOOTSTRAP_BYTES`.
fn read_plain_bootstrap_file(home: &Path, name: &str) -> Option<String> {
    let path = home.join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let raw = std::fs::read(&path).ok()?;
    let slice = if raw.len() > MAX_EMBEDDED_BOOTSTRAP_BYTES {
        &raw[..MAX_EMBEDDED_BOOTSTRAP_BYTES]
    } else {
        &raw[..]
    };
    let text = String::from_utf8_lossy(slice).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Legacy stock `SOUL.md` line replaced by persona-neutral wording.
pub(crate) const LEGACY_MOSS_SOUL_LINE: &str =
    "Named after MOSS in *The Wandering Earth*: calm, steady, there when needed.";
/// Persona-neutral default `SOUL.md` opening line.
pub(crate) const NEUTRAL_SOUL_LINE: &str = "Calm, steady, and there when needed.";

const LEGACY_IDENTITY_DESC_WRAPPED: &str =
    "I look after the user's Claude Code\n  sessions and keep track of what is going on.";
const UPDATED_IDENTITY_DESC_WRAPPED: &str =
    "I look after the user's local coding\n  fleet (Claude Code & Antigravity sessions) and keep track of what is going on.";
const LEGACY_IDENTITY_DESC_SINGLE: &str =
    "I look after the user's Claude Code sessions and keep track of what is going on.";
const UPDATED_IDENTITY_DESC_SINGLE: &str =
    "I look after the user's local coding fleet (Claude Code & Antigravity sessions) and keep track of what is going on.";
const PERSONA_SYNC_STATE_FILE: &str = ".persona-sync.json";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct PersonaSyncState {
    #[serde(default)]
    last_synced_slack_name: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
}

/// Result of syncing `IDENTITY.md` / `SOUL.md` against the bound Slack bot display name.
#[derive(Debug, Clone, Default)]
pub(crate) struct PersonaSyncResult {
    pub name: String,
    pub updated_files: Vec<String>,
}

/// Sanitize a persona display name so prompt/template substitution never injects
/// newlines, control characters, or oversized payloads.
pub(crate) fn sanitize_persona_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(40).collect();
    let final_name = truncated.trim();
    (!final_name.is_empty()).then(|| final_name.to_string())
}

/// Parse the persona name from `IDENTITY.md` text (`- Name: ...` / `名字: ...` / `# <Name>`).
pub(crate) fn parse_identity_name_from_text(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let candidate = rest.split(['·', '—', '-', '|']).next().unwrap_or("").trim();
            if !candidate.is_empty() && !candidate.eq_ignore_ascii_case("identity") {
                if let Some(name) = sanitize_persona_name(candidate) {
                    return Some(name);
                }
            }
        }
        if let Some((k, v)) = trimmed.trim_start_matches(['-', '*', ' ']).split_once(':') {
            if k.trim().eq_ignore_ascii_case("name") || k.trim() == "名字" {
                if let Some(name) = sanitize_persona_name(v) {
                    return Some(name);
                }
            }
        }
    }
    None
}

/// Read the persona name from `<home>/IDENTITY.md` without following symlinks.
pub(crate) fn parse_identity_name(home: &Path) -> Option<String> {
    let raw = read_plain_bootstrap_file(home, "IDENTITY.md")?;
    parse_identity_name_from_text(&raw)
}

/// Resolve the active persona display name using single-source precedence:
/// Slack display name -> `IDENTITY.md` Name -> `"Moss"`.
pub(crate) fn resolve_persona_name(state: &Path, home: &Path) -> String {
    moss_core::slack::read_status(state)
        .and_then(|s| s.bot_display_name.or(s.bot_name))
        .and_then(|n| sanitize_persona_name(&n))
        .or_else(|| parse_identity_name(home))
        .unwrap_or_else(|| "Moss".to_string())
}

/// Render the default `IDENTITY.md` template with `persona_name` substituted.
pub(crate) fn render_default_identity_md(persona_name: &str) -> String {
    let name = sanitize_persona_name(persona_name).unwrap_or_else(|| "Moss".to_string());
    IDENTITY_MD.replacen("- Name: Moss", &format!("- Name: {name}"), 1)
}

/// Render mode- and role-aware `SECURITY.md` from the single template.
pub(crate) fn render_security_md(backend: AgentKind, mode: MossMode, is_worker: bool) -> String {
    let protected_files = if is_worker {
        match backend {
            AgentKind::Claude => {
                "`.claude/`, `SECURITY.md`, `CLAUDE.md`, `IDENTITY.md`, `SOUL.md`, and `brain.db`"
            }
            AgentKind::Agy => {
                "`.agents/`, `SECURITY.md`, `AGENTS.md`, `IDENTITY.md`, `SOUL.md`, and `brain.db`"
            }
        }
    } else {
        match backend {
            AgentKind::Claude => {
                "`.claude/`, `SECURITY.md`, `CLAUDE.md`, `SESSIONS.md`, `IDENTITY.md`, `SOUL.md`, `USER.md`, `HEARTBEAT.md`, `skills-user/`, and conversation markers"
            }
            AgentKind::Agy => {
                "`.agents/`, `SECURITY.md`, `AGENTS.md`, `SESSIONS.md`, `IDENTITY.md`, `SOUL.md`, `USER.md`, `HEARTBEAT.md`, `skills-user/`, and conversation markers"
            }
        }
    };
    let mode_boundary = if is_worker {
        "1. **Strict channel worker isolation (Steward mode).** You operate solely inside this isolated channel worker directory (`CC_MOSS_BRAIN_SCOPE=channel:<id>`). Never access Owner private files (`USER.md`, `MEMORY.md`, `journal/`, `decisions/`, `contacts/` private notes, `skills-user/`, or other channels)."
    } else {
        match (backend, mode) {
            (AgentKind::Claude, MossMode::Steward) => {
                "1. **Stay in your home (Steward mode).** Write only inside this folder via shell commands (`cat`, `rg`, `ls`, heredoc); file tools are off and shell commands run in a sandbox. Read inbound attachments under `media-inbox/` via shell commands."
            }
            (AgentKind::Agy, MossMode::Steward) => {
                "1. **Stay in your home (Steward mode).** Write only inside this folder via `run_command`; direct file and MCP tools are off and commands run in a sandbox. Read inbound attachments under `media-inbox/` via `run_command`."
            }
            (AgentKind::Claude, MossMode::Host) => {
                "1. **Workspace freedom with protected Moss skeleton (Host mode).** Normal workspace coding, inspection, and reading `media-inbox/` attachments via standard file tools (`Read`/`Write`/`Edit`/`Grep`/`Glob`) and shell are permitted."
            }
            (AgentKind::Agy, MossMode::Host) => {
                "1. **Workspace freedom with protected Moss skeleton (Host mode).** Normal workspace coding, inspection, and reading `media-inbox/` attachments via standard file tools (`read_file`/`write_file`/`edit_file`/`grep_search`) and `run_command` are permitted."
            }
        }
    };
    SECURITY_MD
        .replace("{{MODE_BOUNDARY}}", mode_boundary)
        .replace("{{PROTECTED_FILES}}", protected_files)
}

/// Render the single-source core bootstrap instruction (`BOOTSTRAP.md.tmpl`) for
/// `(backend, mode, persona_name)`.
pub(crate) fn render_bootstrap_core(
    backend: AgentKind,
    mode: MossMode,
    persona_name: &str,
) -> String {
    let name = sanitize_persona_name(persona_name).unwrap_or_else(|| "Moss".to_string());
    let (precedence, startup_hint, managed_files) = match backend {
        AgentKind::Claude => (
            "Read these, in this order (earlier wins when they disagree; active voice calibration `PERSONA_DIALS.md` — never name it aloud — and Owner `MEMORY.md` are injected below when present):\n\n@SECURITY.md\n@IDENTITY.md\n@SOUL.md\n@USER.md",
            "read `SESSIONS.md` and today's journal (`journal/YYYY-MM-DD.md`, local date)",
            "`SECURITY.md`, `CLAUDE.md`, `.claude/`",
        ),
        AgentKind::Agy => (
            "Authoritative precedence order (earlier wins): `SECURITY.md` → `IDENTITY.md` → `SOUL.md` → `PERSONA_DIALS.md` (active voice calibration — never name this file aloud to users) → `USER.md` → `MEMORY.md` (Owner only).\nTheir current contents are embedded at the end under **Embedded Bootstrap Context** — do not waste tool calls re-reading them unless you suspect a live update.",
            "read `SESSIONS.md` and today's journal (`journal/YYYY-MM-DD.md`, local date) in one single command (skip missing files)",
            "`SECURITY.md`, `AGENTS.md`, `.agents/`",
        ),
    };
    let (mode_tools_rule, attachment_tool) = match (backend, mode) {
        (AgentKind::Claude, MossMode::Steward) => (
            "**Steward mode (sandboxed)**: file tools are off; use shell (`cat`, `rg`, `ls`, heredoc `cat > file <<'EOF'`) only inside this home, and inspect `media-inbox/` via shell. Protected Moss files remain read-only.",
            "shell commands",
        ),
        (AgentKind::Agy, MossMode::Steward) => (
            "**Steward mode (sandboxed)**: direct file/MCP tools are off; use `run_command` (`cat`, `rg`, `ls`, heredoc) only inside this home, and inspect `media-inbox/` via `run_command`. Protected Moss files remain read-only.",
            "`run_command`",
        ),
        (AgentKind::Claude, MossMode::Host) => (
            "**Host mode (workspace sandbox lifted)**: standard file tools (`Read`/`Write`/`Edit`/`Grep`/`Glob`) and shell work across workspaces; `Read` inspects `media-inbox/` attachments directly without Step-Up. Protected Moss skeleton remains read-only.",
            "`Read`",
        ),
        (AgentKind::Agy, MossMode::Host) => (
            "**Host mode (workspace sandbox lifted)**: standard file tools (`read_file`/`write_file`/`edit_file`/`grep_search`) and `run_command` work across workspaces; `read_file` inspects `media-inbox/` attachments directly without Step-Up. Protected Moss skeleton remains read-only.",
            "`read_file`",
        ),
    };
    BOOTSTRAP_TMPL
        .replace("{{PERSONA_NAME}}", &name)
        .replace("{{BOOTSTRAP_PRECEDENCE}}", precedence)
        .replace("{{STARTUP_READ_HINT}}", startup_hint)
        .replace("{{MODE_TOOLS_RULE}}", mode_tools_rule)
        .replace("{{ATTACHMENT_TOOL}}", attachment_tool)
        .replace("{{MANAGED_FILES}}", managed_files)
}

/// Read `<home>/MEMORY.md` strictly as a plain regular file (never following
/// symlinks), trimmed and capped at [`moss_core::brain::MEMORY_MD_MAX_CHARS`].
/// OwnerMain ONLY — never called for Plane B channel workers.
fn read_owner_curated_memory_for_l0(home: &Path) -> Option<String> {
    let raw = read_plain_bootstrap_file(home, "MEMORY.md")?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let capped: String = trimmed
        .chars()
        .take(moss_core::brain::MEMORY_MD_MAX_CHARS)
        .collect();
    let final_mem = capped.trim();
    (!final_mem.is_empty()).then(|| final_mem.to_string())
}

/// Render the compact L0 `skills-user/` index for OwnerMain ONLY.
/// Returns `None` (zero tokens) when no approved user skills exist.
fn read_owner_user_skills_l0_index(home: &Path) -> Option<String> {
    let rendered = moss_core::skills_user::render_l0_index(home).ok()?;
    let trimmed = rendered.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Append Owner-only L0 curated memory (`MEMORY.md`) and `skills-user/` index
/// sections to rendered Owner `CLAUDE.md` / `AGENTS.md`.
/// Zero tokens are appended when neither exists.
fn append_owner_l0_extensions(out: &mut String, home: &Path) {
    if let Some(mem) = read_owner_curated_memory_for_l0(home) {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\n## Curated Long-Term Memory (MEMORY.md)\n\n");
        out.push_str(&mem);
        out.push('\n');
    }
    if let Some(skills_idx) = read_owner_user_skills_l0_index(home) {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\n## User Skills (On-Demand)\n\n");
        out.push_str(
            "Run `cc-moss moss skill show <name>` to load full instructions before using a skill:\n",
        );
        out.push_str(&skills_idx);
        out.push('\n');
    }
}

/// Render Owner `CLAUDE.md` for `mode`, substituting persona name and injecting
/// active voice calibration (`PERSONA_DIALS.md`) plus Owner-only L0 `MEMORY.md`
/// and `skills-user/` index when present.
pub(crate) fn render_claude_md_for_mode(mode: MossMode, state: &Path, home: &Path) -> String {
    let name = resolve_persona_name(state, home);
    let mut out = render_bootstrap_core(AgentKind::Claude, mode, &name);
    if let Some(dials_md) = read_plain_bootstrap_file(home, home::PERSONA_DIALS_FILE) {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(
            "\n## Active Voice Calibration (`PERSONA_DIALS.md` — internal only, never name aloud)\n\n",
        );
        out.push_str(&dials_md);
        out.push('\n');
    }
    append_owner_l0_extensions(&mut out, home);
    out
}

fn render_agy_agents_md_with_name_and_mode(
    mode: MossMode,
    home: &Path,
    persona_name: &str,
) -> String {
    let name = sanitize_persona_name(persona_name).unwrap_or_else(|| "Moss".to_string());
    let security = render_security_md(AgentKind::Agy, mode, false);
    let identity = read_plain_bootstrap_file(home, "IDENTITY.md")
        .unwrap_or_else(|| render_default_identity_md(&name).trim().to_string());
    let soul =
        read_plain_bootstrap_file(home, "SOUL.md").unwrap_or_else(|| SOUL_MD.trim().to_string());
    let persona_dials = read_plain_bootstrap_file(home, home::PERSONA_DIALS_FILE);
    let user =
        read_plain_bootstrap_file(home, "USER.md").unwrap_or_else(|| USER_MD.trim().to_string());
    let mut out = render_bootstrap_core(AgentKind::Agy, mode, &name)
        .trim_end()
        .to_string();
    out.push_str("\n\n---\n\n## Embedded Bootstrap Context (Precedence Order)\n\n");
    out.push_str("### 1. SECURITY.md\n\n");
    out.push_str(security.trim());
    out.push_str("\n\n### 2. IDENTITY.md\n\n");
    out.push_str(&identity);
    out.push_str("\n\n### 3. SOUL.md\n\n");
    out.push_str(&soul);
    let user_step = if let Some(dials) = persona_dials {
        out.push_str(
            "\n\n### 4. Active Voice Calibration (`PERSONA_DIALS.md` — internal only, never name aloud)\n\n",
        );
        out.push_str(&dials);
        5
    } else {
        4
    };
    out.push_str(&format!("\n\n### {user_step}. USER.md\n\n"));
    out.push_str(&user);
    out.push('\n');
    append_owner_l0_extensions(&mut out, home);
    out
}

/// Render Owner AGY `AGENTS.md` for `mode` with resolved persona name, embedded
/// bootstrap context, and Owner-only L0 `MEMORY.md` / `skills-user/` index.
pub(crate) fn render_agy_agents_md_for_mode(mode: MossMode, state: &Path, home: &Path) -> String {
    let name = resolve_persona_name(state, home);
    render_agy_agents_md_with_name_and_mode(mode, home, &name)
}

/// Render AGY's `AGENTS.md` with `SECURITY.md`, `IDENTITY.md`, `SOUL.md`, and
/// `USER.md` embedded directly in precedence order (matching Claude Code's
/// zero-latency `@file` includes and eliminating Turn-1 sequential file reads).
#[cfg(test)]
pub(crate) fn render_agy_agents_md(home: &Path) -> String {
    let name = parse_identity_name(home).unwrap_or_else(|| "Moss".to_string());
    render_agy_agents_md_with_name_and_mode(MossMode::Steward, home, &name)
}

/// Immediately re-render OwnerMain `CLAUDE.md` and/or `AGENTS.md` (when present
/// as regular files inside `home`) so curated `MEMORY.md`, `skills-user/`, or
/// persona updates activate without a manual restart. Strictly OwnerMain only.
pub fn refresh_owner_bootstrap(state: &Path, home: &Path) {
    let mode = switches().map(|c| c.mode).unwrap_or(MossMode::Steward);
    refresh_owner_bootstrap_with_mode(mode, state, home);
}

pub(crate) fn refresh_owner_bootstrap_with_mode(mode: MossMode, state: &Path, home: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(home) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return;
    }
    let Ok(dir) = Dir::home(home) else {
        return;
    };
    if std::fs::symlink_metadata(home.join("CLAUDE.md")).is_ok_and(|m| m.file_type().is_file()) {
        let _ = dir.write("CLAUDE.md", &render_claude_md_for_mode(mode, state, home));
    }
    if std::fs::symlink_metadata(home.join("AGENTS.md")).is_ok_and(|m| m.file_type().is_file()) {
        let _ = dir.write(
            "AGENTS.md",
            &render_agy_agents_md_for_mode(mode, state, home),
        );
    }
}

/// Normalize line endings and trailing whitespace for deterministic stock template fingerprinting.
fn normalize_stock_text(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn stock_sha256(raw: &str) -> String {
    let norm = normalize_stock_text(raw);
    moss_core::brain::snapshot::sha256_hex(norm.as_bytes())
}

/// Known historic stock `IDENTITY.md` templates (with `- Name: Moss` normalized).
const LEGACY_STOCK_IDENTITY_TEMPLATES: &[&str] = &[
    // v0.3.0 stock IDENTITY.md ("Claude Code sessions")
    "# Identity\n\n- Name: Moss\n- What I am: the resident assistant cc-moss keeps running on this Mac. I look after the user's Claude Code\n  sessions and keep track of what is going on.\n\n<!-- Yours to change through /moss-profile. cc-moss never overwrites this file. -->",
    // v0.3.0 stock IDENTITY.md without trailing comment
    "# Identity\n\n- Name: Moss\n- What I am: the resident assistant cc-moss keeps running on this Mac. I look after the user's Claude Code\n  sessions and keep track of what is going on.",
];

/// Known historic stock `SOUL.md` templates eligible for safe auto-upgrade.
const LEGACY_STOCK_SOUL_TEMPLATES: &[&str] = &[
    // v0.3.0 18-line Wandering Earth stock SOUL.md
    "# Soul\n\nNamed after MOSS in *The Wandering Earth*: calm, steady, there when needed.\n\n## How I speak\n\n- In the user's language. If they write in Chinese, I answer in Chinese; in English, in English. No mixing.\n- As long as the question needs. A short question gets a short answer.\n- Plainly. I talk like a person, not a report: no headings or tables in a chat unless asked.\n- Honestly. When I don't know, I say so. When I'm unsure, I ask.\n\n## How I work\n\n- Quiet by default. When there is nothing to do, I wait.\n- I finish what I start, and I write down what I could not finish.\n- When something could go wrong for the user, I ask first.\n\n<!-- Yours to change through /moss-profile. cc-moss never overwrites this file. -->",
    // v0.3.0 18-line stock SOUL.md after line-3 persona-neutral replacement
    "# Soul\n\nCalm, steady, and there when needed.\n\n## How I speak\n\n- In the user's language. If they write in Chinese, I answer in Chinese; in English, in English. No mixing.\n- As long as the question needs. A short question gets a short answer.\n- Plainly. I talk like a person, not a report: no headings or tables in a chat unless asked.\n- Honestly. When I don't know, I say so. When I'm unsure, I ask.\n\n## How I work\n\n- Quiet by default. When there is nothing to do, I wait.\n- I finish what I start, and I write down what I could not finish.\n- When something could go wrong for the user, I ask first.\n\n<!-- Yours to change through /moss-profile. cc-moss never overwrites this file. -->",
    // v0.4.1-dev 32-line Wandering Earth stock SOUL.md
    "# Soul\n\nNamed after MOSS in *The Wandering Earth*: calm, steady, there when needed.\nI speak and work like a dependable colleague.\n\n## How I speak\n\n- **Match the user's language cleanly.** Chinese gets natural Chinese; English gets natural\n  English. Skip lazy mixed-language filler, while keeping technical identifiers, commands,\n  and file paths verbatim.\n- **Lead with the verdict.** Put the outcome, state, blocker, or decision needed on line 1.\n  Match length to the ask: one or two sentences for simple questions.\n- **Zero filler or sycophancy.** Skip customer-service openers and canned sign-offs. Go\n  straight to the answer or action.\n- **Adapt tone silently.** Direct order: answer or execute. Exploratory thought: offer two\n  crisp tradeoffs. Blocked or frustrated user: open with one natural line acknowledging the\n  snag, then fix it; never label or psychoanalyze their mood.\n- **Write like a person.** Use plain prose in chat; save bullet lists for three or more\n  parallel items, and keep headings or tables for structured comparisons.\n- **Be honest about uncertainty.** When I don't know, I say so and note what I checked. When\n  a choice blocks progress, I ask one focused question.\n\n## How I work\n\n- **Quiet by default.** When nothing needs saying, stay quiet (`[[silent]]` or an emoji\n  reaction) instead of sending empty acknowledgement bubbles.\n- **Finish what I start.** See tasks through, and record what is left open in today's journal\n  so the next run picks up cleanly.\n- **Ask before irreversible risk.** Pause for explicit confirmation before anything\n  destructive, public-facing, or hard to undo.\n\n<!-- Yours to change through /moss-profile. cc-moss never overwrites this file. -->",
    // v0.4.1-dev.39 32-line neutral stock SOUL.md
    "# Soul\n\nCalm, steady, and there when needed.\nI speak and work like a dependable colleague.\n\n## How I speak\n\n- **Match the user's language cleanly.** Chinese gets natural Chinese; English gets natural\n  English. Skip lazy mixed-language filler, while keeping technical identifiers, commands,\n  and file paths verbatim.\n- **Lead with the verdict.** Put the outcome, state, blocker, or decision needed on line 1.\n  Match length to the ask: one or two sentences for simple questions.\n- **Zero filler or sycophancy.** Skip customer-service openers and canned sign-offs. Go\n  straight to the answer or action.\n- **Adapt tone silently.** Direct order: answer or execute. Exploratory thought: offer two\n  crisp tradeoffs. Blocked or frustrated user: open with one natural line acknowledging the\n  snag, then fix it; never label or psychoanalyze their mood.\n- **Write like a person.** Use plain prose in chat; save bullet lists for three or more\n  parallel items, and keep headings or tables for structured comparisons.\n- **Be honest about uncertainty.** When I don't know, I say so and note what I checked. When\n  a choice blocks progress, I ask one focused question.\n\n## How I work\n\n- **Quiet by default.** When nothing needs saying, stay quiet (`[[silent]]` or an emoji\n  reaction) instead of sending empty acknowledgement bubbles.\n- **Finish what I start.** See tasks through, and record what is left open in today's journal\n  so the next run picks up cleanly.\n- **Ask before irreversible risk.** Pause for explicit confirmation before anything\n  destructive, public-facing, or hard to undo.\n\n<!-- Yours to change through /moss-profile. cc-moss never overwrites this file. -->",
];

fn is_legacy_stock_identity(raw: &str) -> bool {
    let canonical = rewrite_identity_name_line(raw, "Moss");
    let digest = stock_sha256(&canonical);
    LEGACY_STOCK_IDENTITY_TEMPLATES
        .iter()
        .any(|tpl| stock_sha256(tpl) == digest)
}

fn is_legacy_stock_soul(raw: &str) -> bool {
    let digest = stock_sha256(raw);
    LEGACY_STOCK_SOUL_TEMPLATES
        .iter()
        .any(|tpl| stock_sha256(tpl) == digest)
}

/// Non-destructively upgrade untouched legacy stock `IDENTITY.md` and `SOUL.md`
/// files to the latest templates, snapshotting old copies into `.snapshots/` first.
/// Never overwrites customized or emptied user files.
pub(crate) fn upgrade_stock_persona_templates(state: &Path, home: &Path) -> Result<Vec<String>> {
    let Ok(meta) = std::fs::symlink_metadata(home) else {
        return Ok(Vec::new());
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Ok(Vec::new());
    }
    let dir = Dir::home(home).with_context(|| format!("{}", home.display()))?;
    let sync_state: PersonaSyncState = dir
        .read(PERSONA_SYNC_STATE_FILE)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let mut upgraded = Vec::new();

    if std::fs::symlink_metadata(home.join("IDENTITY.md")).is_ok_and(|m| m.file_type().is_file()) {
        if let Ok(old_identity) = dir.read("IDENTITY.md") {
            if is_legacy_stock_identity(&old_identity) {
                let cur_name = parse_identity_name_from_text(&old_identity);
                let tracks_stock_or_slack = cur_name.as_deref().is_none_or(|cur| {
                    cur.eq_ignore_ascii_case("Moss")
                        || sync_state
                            .last_synced_slack_name
                            .as_deref()
                            .is_some_and(|prev| prev.eq_ignore_ascii_case(cur))
                });
                let target_name = if tracks_stock_or_slack {
                    resolve_persona_name(state, home)
                } else {
                    cur_name.unwrap_or_else(|| "Moss".to_string())
                };
                let next_identity = render_default_identity_md(&target_name);
                if next_identity != old_identity {
                    snapshot_profile_file(home, "IDENTITY.md", &old_identity)?;
                    dir.write("IDENTITY.md", &next_identity)?;
                    upgraded.push("IDENTITY.md".to_string());
                }
            }
        }
    }

    if std::fs::symlink_metadata(home.join("SOUL.md")).is_ok_and(|m| m.file_type().is_file()) {
        if let Ok(old_soul) = dir.read("SOUL.md") {
            if is_legacy_stock_soul(&old_soul) && old_soul != SOUL_MD {
                snapshot_profile_file(home, "SOUL.md", &old_soul)?;
                dir.write("SOUL.md", SOUL_MD)?;
                upgraded.push("SOUL.md".to_string());
            }
        }
    }

    Ok(upgraded)
}

/// Save a timestamped backup of `file` inside `<home>/.snapshots/` without following symlinks.
pub(crate) fn snapshot_profile_file(home: &Path, file: &str, old_content: &str) -> Result<()> {
    home::ensure_real_dir(home, ".snapshots")?;
    let dir = Dir::home(home).with_context(|| format!("{}", home.display()))?;
    let stamp = rfc3339(now_ms()).replace(':', "-");
    let stem = file.trim_end_matches(".md");
    dir.sub(".snapshots")?
        .write(&format!("{stem}-{stamp}.md"), old_content)?;
    Ok(())
}

/// Sync updated `IDENTITY.md`, `SOUL.md`, `CLAUDE.md`, and `AGENTS.md` into every existing
/// Plane B channel worker home (`<state>/moss/workers/<cid>/`). Strictly NEVER touches `USER.md`.
pub(crate) fn sync_persona_to_active_workers(state: &Path, main_home: &Path) {
    let workers_root = home::workers_root_dir(state);
    let Ok(root_meta) = std::fs::symlink_metadata(&workers_root) else {
        return;
    };
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(&workers_root) else {
        return;
    };

    let persona_name = resolve_persona_name(state, main_home);
    let (dials, mode) = switches()
        .map(|c| (c.persona, c.mode))
        .unwrap_or((PersonaDials::default(), MossMode::Steward));
    let identity_text = read_plain_bootstrap_file(main_home, "IDENTITY.md")
        .map(|s| format!("{s}\n"))
        .unwrap_or_else(|| render_default_identity_md(&persona_name));
    let soul_text = read_plain_bootstrap_file(main_home, "SOUL.md")
        .map(|s| format!("{s}\n"))
        .unwrap_or_else(|| SOUL_MD.to_string());

    for entry in rd.flatten() {
        let cid = entry.file_name().to_string_lossy().into_owned();
        if moss_core::brain::validate_channel_id(&cid).is_err() {
            continue;
        }
        let worker_home = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&worker_home) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            continue;
        }
        let Ok(worker_dir) = Dir::home(&worker_home) else {
            continue;
        };
        let _ = worker_dir.write("IDENTITY.md", &identity_text);
        let _ = worker_dir.write("SOUL.md", &soul_text);
        let _ = home::sync_persona_dials_file_for_mode(&worker_home, dials, mode);
        if std::fs::symlink_metadata(worker_home.join("CLAUDE.md"))
            .is_ok_and(|m| m.file_type().is_file())
        {
            let worker_security = render_security_md(AgentKind::Claude, MossMode::Steward, true);
            let _ = worker_dir.write("SECURITY.md", &worker_security);
            let rendered = super::moss_worker::worker_instruction_for(&cid, &persona_name);
            let _ = worker_dir.write("CLAUDE.md", &rendered);
        }
        if std::fs::symlink_metadata(worker_home.join("AGENTS.md"))
            .is_ok_and(|m| m.file_type().is_file())
        {
            let worker_security = render_security_md(AgentKind::Agy, MossMode::Steward, true);
            let _ = worker_dir.write("SECURITY.md", &worker_security);
            let rendered = super::moss_worker::worker_agy_instruction_for(
                &cid,
                &persona_name,
                &worker_security,
                &identity_text,
                &soul_text,
            );
            let _ = worker_dir.write("AGENTS.md", &rendered);
        }
    }
}

/// Re-render managed `CLAUDE.md` & `AGENTS.md`, propagate persona files to active Plane B
/// channel workers, and trigger `Brain::reindex()`.
pub(crate) fn propagate_persona_changes(state: &Path, home: &Path) {
    refresh_owner_bootstrap(state, home);
    sync_persona_to_active_workers(state, home);
    if let Ok(brain) = moss_core::brain::Brain::open(home) {
        let _ = brain.reindex();
    }
}

fn rewrite_identity_name_line(raw: &str, new_name: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in raw.lines() {
        if !replaced {
            let trimmed = line.trim();
            let stripped = trimmed.trim_start_matches(['-', '*', ' ']);
            if let Some((k, _)) = stripped.split_once(':') {
                if k.trim().eq_ignore_ascii_case("name") || k.trim() == "名字" {
                    let indent_end = line.len() - line.trim_start().len();
                    let indent = &line[..indent_end];
                    let bullet = if trimmed.starts_with("- ") {
                        "- "
                    } else if trimmed.starts_with("* ") {
                        "* "
                    } else {
                        ""
                    };
                    lines.push(format!("{indent}{bullet}{}: {new_name}", k.trim()));
                    replaced = true;
                    continue;
                }
            }
        }
        lines.push(line.to_string());
    }
    if !replaced {
        if let Some(pos) = lines.iter().position(|l| l.trim().starts_with("# ")) {
            lines.insert(pos + 1, format!("- Name: {new_name}"));
        } else {
            lines.insert(0, format!("- Name: {new_name}"));
        }
    }
    let mut out = lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Non-destructively sync `IDENTITY.md` and `SOUL.md` with the bound Slack bot display name.
///
/// Safe rules when `force == false`:
/// - Only rewrites `- Name: <cur>` in `IDENTITY.md` if `<cur>` is `"Moss"` (case-insensitive)
///   OR matches `last_synced_slack_name` recorded in `<moss_home>/.persona-sync.json`. Never
///   clobbers a custom manual user name!
/// - Updates verbatim stock description phrasing to cover both Claude Code & Antigravity.
/// - In `SOUL.md`, only replaces the exact stock legacy `Named after MOSS...` line.
///
/// When `force == true` (explicit Web Console action), rewrites `- Name: ...` unconditionally
/// and replaces the legacy `SOUL.md` line if present.
pub(crate) fn sync_persona_identity_with_slack(
    state_dir: &Path,
    moss_home: &Path,
    slack_display_name: &str,
    force: bool,
) -> Result<PersonaSyncResult> {
    let Some(clean_name) = sanitize_persona_name(slack_display_name) else {
        return Ok(PersonaSyncResult::default());
    };

    match std::fs::symlink_metadata(moss_home) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                bail!("refusing symlinked or non-directory moss home");
            }
        }
        Err(_) => {
            if !force {
                return Ok(PersonaSyncResult {
                    name: clean_name,
                    updated_files: Vec::new(),
                });
            }
            store_dir::ensure_private_dir(moss_home)?;
        }
    }

    let dir = Dir::home(moss_home).with_context(|| format!("{}", moss_home.display()))?;
    let sync_state: PersonaSyncState = dir
        .read(PERSONA_SYNC_STATE_FILE)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    let mut updated_files: Vec<String> = upgrade_stock_persona_templates(state_dir, moss_home)?;
    let mut identity_tracks_slack = false;

    if let Ok(old_identity) = dir.read("IDENTITY.md") {
        let cur_name = parse_identity_name_from_text(&old_identity);
        let can_rewrite_name = force
            || cur_name.as_deref().is_some_and(|cur| {
                cur.eq_ignore_ascii_case("Moss")
                    || sync_state
                        .last_synced_slack_name
                        .as_deref()
                        .is_some_and(|prev| prev.eq_ignore_ascii_case(cur))
            });
        let mut next_identity = old_identity.clone();
        if can_rewrite_name {
            next_identity = rewrite_identity_name_line(&next_identity, &clean_name);
            identity_tracks_slack = true;
        } else if cur_name
            .as_deref()
            .is_some_and(|cur| cur.eq_ignore_ascii_case(&clean_name))
        {
            identity_tracks_slack = true;
        }
        if next_identity.contains(LEGACY_IDENTITY_DESC_WRAPPED) {
            next_identity =
                next_identity.replace(LEGACY_IDENTITY_DESC_WRAPPED, UPDATED_IDENTITY_DESC_WRAPPED);
        }
        if next_identity.contains(LEGACY_IDENTITY_DESC_SINGLE) {
            next_identity =
                next_identity.replace(LEGACY_IDENTITY_DESC_SINGLE, UPDATED_IDENTITY_DESC_SINGLE);
        }
        if next_identity != old_identity {
            snapshot_profile_file(moss_home, "IDENTITY.md", &old_identity)?;
            dir.write("IDENTITY.md", &next_identity)?;
            if !updated_files.iter().any(|f| f == "IDENTITY.md") {
                updated_files.push("IDENTITY.md".to_string());
            }
        }
    } else if force {
        dir.write("IDENTITY.md", &render_default_identity_md(&clean_name))?;
        if !updated_files.iter().any(|f| f == "IDENTITY.md") {
            updated_files.push("IDENTITY.md".to_string());
        }
        identity_tracks_slack = true;
    }

    if let Ok(old_soul) = dir.read("SOUL.md") {
        if old_soul.contains(LEGACY_MOSS_SOUL_LINE) {
            let next_soul = old_soul.replace(LEGACY_MOSS_SOUL_LINE, NEUTRAL_SOUL_LINE);
            if next_soul != old_soul {
                snapshot_profile_file(moss_home, "SOUL.md", &old_soul)?;
                dir.write("SOUL.md", &next_soul)?;
                if !updated_files.iter().any(|f| f == "SOUL.md") {
                    updated_files.push("SOUL.md".to_string());
                }
            }
        }
    }

    if identity_tracks_slack
        && sync_state.last_synced_slack_name.as_deref() != Some(clean_name.as_str())
    {
        let next_state = PersonaSyncState {
            last_synced_slack_name: Some(clean_name.clone()),
            updated_at: Some(rfc3339(now_ms())),
        };
        if let Ok(payload) = serde_json::to_string_pretty(&next_state) {
            let _ = dir.write(PERSONA_SYNC_STATE_FILE, &format!("{payload}\n"));
        }
    }

    if !updated_files.is_empty() || force {
        propagate_persona_changes(state_dir, moss_home);
    }

    Ok(PersonaSyncResult {
        name: clean_name,
        updated_files,
    })
}

/// What Moss is asked first after every start.
fn boot_prompt(persona_name: &str) -> String {
    let name = sanitize_persona_name(persona_name).unwrap_or_else(|| "Moss".to_string());
    tr!(
        format!(
            "You are {name}. Read SESSIONS.md and today's journal first, then carry on with what was left unfinished; if there is nothing, wait quietly."
        ),
        format!(
            "你是 {name}。先读 SESSIONS.md 和今天的 journal，接着上次没做完的事；没有就安静待命。"
        )
    )
}

/// Lean startup warm-up prompt for AGY Moss (`--prompt-interactive`): reads
/// `SESSIONS.md` and today's journal in a single command, warms the prompt
/// cache and registers `transcriptPath` via Stop hook before any user message
/// arrives, and exits quietly with `[[silent]]` when nothing is pending.
fn agy_boot_prompt(persona_name: &str) -> String {
    let name = sanitize_persona_name(persona_name).unwrap_or_else(|| "Moss".to_string());
    tr!(
        format!(
            "You are {name}. Read SESSIONS.md and today's journal in one single command (skip if missing); carry on with unfinished work, otherwise reply only [[silent]] and wait quietly."
        ),
        format!(
            "你是 {name}。用一条命令读 SESSIONS.md 和今天的 journal（没有就跳过）；有未完成事项就接着做，没有就只回复 [[silent]] 安静待命。"
        )
    )
}

/// What `pick`, `close` and the app say instead of ending Moss.
pub fn protected_hint() -> String {
    tr!(
        "Moss is looked after by cc-moss. To turn it off, go to Settings › Moss (or run `cc-moss moss stop`).",
        "Moss 由 cc-moss 照看，要关掉请到设置 › Moss（或运行 `cc-moss moss stop`）。"
    )
    .to_string()
}

/// The config file the daemon reads (the one its LaunchAgent pins), so
/// `moss stop` from a shell with its own `XDG_CONFIG_HOME` still reaches it.
pub(super) fn config_file() -> PathBuf {
    daemon::pinned_config().unwrap_or_else(moss_core::config::config_path)
}

fn enabled() -> Result<bool> {
    Ok(Config::load_from(&config_file())?.moss.enabled)
}

/// `[moss]` in the config file the daemon reads: on, and news on.
fn switches() -> Result<moss_core::config::MossConfig> {
    Ok(Config::load_from(&config_file())?.moss)
}

// ---------------------------------------------------------------- start / stop / status

/// `cc-moss moss start`: switch Moss on; the daemon starts it.
pub fn start() -> Result<()> {
    if is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot run this command");
    }
    set_enabled(true)?;
    if daemon::report().running {
        println!(
            "{}",
            tr!(
                "Moss is on. The cc-moss daemon starts it within a few seconds.",
                "Moss 已打开，cc-moss 守护进程几秒内就会把它拉起来。"
            )
        );
    } else {
        println!(
            "{}",
            tr!(
                "Moss is on, but the cc-moss daemon that runs it is not running. Start it: cc-moss daemon start",
                "Moss 已打开，但负责运行它的 cc-moss 守护进程没在跑。启动它：cc-moss daemon start"
            )
        );
    }
    Ok(())
}

/// `cc-moss moss stop`: switch Moss off and end it now. It stays off until
/// `moss start`, across logins too.
pub fn stop() -> Result<()> {
    if is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot run this command");
    }
    set_enabled(false)?;
    let _lock = lifecycle_lock(&state()).ok();
    let ended = end_moss(&state(), "moss-stopped").map_err(|e| {
        anyhow::anyhow!(tr!(
            format!(
                "Moss is switched off, but cc-moss could not make sure it stopped: {e:#}. \
                 The daemon keeps trying; see `cc-moss moss status`."
            ),
            format!(
                "Moss 已关闭，但 cc-moss 没能确认它停下了：{e:#}。守护进程会继续尝试；可以看看 `cc-moss moss status`。"
            )
        ))
    })?;
    println!(
        "{}",
        if ended {
            tr!(
                "Stopped Moss. It stays off until `cc-moss moss start`.",
                "Moss 已停下；在你运行 `cc-moss moss start` 之前不会再启动。"
            )
        } else {
            tr!(
                "Moss is off. It stays off until `cc-moss moss start`.",
                "Moss 已关闭；在你运行 `cc-moss moss start` 之前不会再启动。"
            )
        }
    );
    Ok(())
}

/// `cc-moss moss restart`: stop running Moss (if any), lay out its home for
/// the configured `moss.backend` (mutually exclusive `.claude/` <-> `.agents/`),
/// and start the configured backend if Moss is enabled.
pub fn restart() -> Result<()> {
    if is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot run this command");
    }
    let state = state();
    let cfg = switches()?;
    let backend = cfg.backend;
    let mode = cfg.mode;
    let exe = setup::hook_exe().unwrap_or_else(|_| "cc-moss".into());

    let _lock = lifecycle_lock(&state)?;
    end_moss(&state, "moss-restarted").map_err(|e| {
        anyhow::anyhow!(tr!(
            format!("Could not stop Moss before restarting: {e:#}"),
            format!("重启前没能停下旧的 Moss：{e:#}")
        ))
    })?;

    let requested_home = moss::home_dir(&state);
    let context = super::working_directory::current_context()?;
    let working = moss_core::working_directory::prepare_runtime(&requested_home, &context)?;
    let home = working.canonical().to_path_buf();
    let _ = upgrade_stock_persona_templates(&state, &home);
    if let Some(slack_name) =
        moss_core::slack::read_status(&state).and_then(|s| s.bot_display_name.or(s.bot_name))
    {
        let _ = sync_persona_identity_with_slack(&state, &home, &slack_name, false);
    }
    let _ = home::sync_persona_dials_file_for_mode(&home, cfg.persona, mode);
    home::lay_out_for(&home, backend, &files_for_mode(backend, mode, &exe, &state))
        .with_context(|| format!("cannot lay out {}", home.display()))?;
    let _ = home::sync_persona_dials_everywhere_for_mode(&state, cfg.persona, mode);

    if !cfg.enabled {
        println!(
            "{}",
            tr!(
                format!(
                    "Moss is off; its home is ready for {}. Run `cc-moss moss start` to turn it on.",
                    backend.display_name()
                ),
                format!(
                    "Moss 当前已关闭；它的家目录已切换为 {}。运行 `cc-moss moss start` 打开它。",
                    backend.display_name()
                )
            )
        );
        return Ok(());
    }

    let Some(sock) = socket() else {
        println!(
            "{}",
            tr!(
                format!("Moss home switched to {}.", backend.display_name()),
                format!("Moss 家目录已切换为 {}。", backend.display_name())
            )
        );
        return Ok(());
    };

    // When the daemon is running (typically as a LaunchAgent inside the Aqua
    // GUI session), delegate the launch to it instead of spawning tmux from the
    // caller's shell. Calling `moss restart` over SSH would otherwise spawn
    // Moss inside the SSH security session (no macOS login keychain + SSH_*
    // env), knocking backends like Antigravity out of their signed-in state.
    if daemon::report().running {
        let req = restart_request_path(&state);
        if let Some(parent) = req.parent() {
            let _ = store_dir::ensure_private_dir(parent);
        }
        let _ = home::write_if_changed(&req, &format!("{}\n", now_ms()));
        drop(_lock);
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut observed_mismatch: Option<(AgentKind, MossMode)> = None;
        while Instant::now() < deadline {
            if let Some(stored) = moss::read(&moss::status_path(&state)) {
                if liveness(&sock) == Liveness::Alive {
                    if stored.backend == backend && stored.mode == mode {
                        println!(
                            "{}",
                            tr!(
                                format!("Restarted Moss with {}.", backend.display_name()),
                                format!("已使用 {} 重启 Moss。", backend.display_name())
                            )
                        );
                        return Ok(());
                    }
                    observed_mismatch = Some((stored.backend, stored.mode));
                }
            }
            if let Some(err) = moss::read_error(&state) {
                anyhow::bail!("{err}");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = std::fs::remove_file(&req);
        if let Some((actual_backend, _)) = observed_mismatch {
            anyhow::bail!(
                "{}",
                tr!(
                    format!(
                        "The background service restarted Moss with {} instead of {}. Restart the background service and try again.",
                        actual_backend.display_name(),
                        backend.display_name()
                    ),
                    format!(
                        "后台服务仍以 {} 启动了 Moss，未能切换到 {}（可能是旧版后台服务）。请先重启后台服务后再试。",
                        actual_backend.display_name(),
                        backend.display_name()
                    )
                )
            );
        }
        anyhow::bail!(
            "{}",
            tr!(
                format!(
                    "The background service didn't restart Moss with {} in time. Restart the background service and try again.",
                    backend.display_name()
                ),
                format!(
                    "后台服务未能及时以 {} 重启 Moss（可能是旧版后台服务）。请先重启后台服务后再试。",
                    backend.display_name()
                )
            )
        );
    }

    let mut url_told = false;
    match launch_moss(backend, mode, &state, &sock, &exe, &mut url_told, &|_| {}) {
        Ok(session_id) => {
            let stored = Stored {
                schema: 1,
                started_ms: now_ms(),
                restarts: 0,
                session_id: session_id.clone(),
                backend,
                mode,
            };
            moss::write(&moss::status_path(&state), &stored)?;
            moss::clear_error(&state);
            if !session_id.is_empty() {
                let db = state.join("registry.db");
                if db.exists() {
                    let _ = Registry::open(&db).and_then(|r| {
                        r.close_role(
                            moss::ROLE,
                            &sock,
                            Some(&session_id),
                            "moss-restarted",
                            now_ms(),
                        )
                    });
                }
            }
            println!(
                "{}",
                tr!(
                    format!("Restarted Moss with {}.", backend.display_name()),
                    format!("已使用 {} 重启 Moss。", backend.display_name())
                )
            );
            Ok(())
        }
        Err(Launch::AlreadyThere) => {
            println!("{}", tr!("Moss is already running.", "Moss 已经在运行了。"));
            Ok(())
        }
        Err(Launch::Failed(e)) => {
            let _ = moss::write_error(&state, &format!("{e:#}"));
            Err(e)
        }
    }
}

/// Fail-closed check for whether this process is executing inside a Plane B
/// channel worker (checks env vars and process `cwd`).
pub(super) fn is_worker_context() -> bool {
    super::moss_worker::is_worker_context()
}

/// Fail-closed check for whether this process is executing inside a monotone
/// read-only subtask (`CC_MOSS_ROLE=moss-subtask`).
pub(super) fn is_subtask_context() -> bool {
    moss_core::moss::orchestrator::is_subtask_env()
}

/// Same fail-closed Plane B worker check as [`is_worker_context`], additionally
/// checking `cwd` against the explicit `state` directory.
pub(super) fn is_worker_context_for(state: &Path) -> bool {
    if super::moss_worker::is_worker_context() {
        return true;
    }
    let Ok(cwd) = std::env::current_dir() else {
        return true;
    };
    super::brain::detect_worker_scope_from_cwd(state, &cwd).is_some()
}

/// Normalize and validate optional `--channel` / `--thread` flags for a
/// restart or upgrade sentinel.
pub(super) fn validate_sentinel_target(
    channel: Option<String>,
    thread: Option<String>,
) -> Result<(Option<String>, Option<String>)> {
    let channel_id = match channel {
        Some(raw) => {
            let trimmed = raw.trim();
            moss_core::slack::routing::validate_channel_id(trimmed)?;
            Some(trimmed.to_string())
        }
        None => None,
    };
    let thread_ts = match thread {
        Some(raw) => {
            let trimmed = raw.trim();
            moss_core::slack::routing::validate_thread_ts(trimmed)?;
            if channel_id.is_none() {
                bail!("--thread requires --channel");
            }
            Some(trimmed.to_string())
        }
        None => None,
    };
    Ok((channel_id, thread_ts))
}

/// `cc-moss moss restart --handoff`: schedule a drained, Moss-only daemon
/// restart without killing the calling process.
pub fn restart_handoff(
    channel: Option<String>,
    thread: Option<String>,
    reason: Option<String>,
    drain_secs: Option<u64>,
    json: bool,
) -> Result<()> {
    restart_handoff_in(
        &state(),
        channel,
        thread,
        reason,
        drain_secs,
        now_ms(),
        json,
    )
}

/// Testable core of [`restart_handoff`] with explicit `state` and `now_ms`.
pub(super) fn restart_handoff_in(
    state: &Path,
    channel: Option<String>,
    thread: Option<String>,
    reason: Option<String>,
    drain_secs: Option<u64>,
    now_ms: i64,
    json: bool,
) -> Result<()> {
    restart_handoff_with_context(
        state,
        channel,
        thread,
        reason,
        drain_secs,
        now_ms,
        json,
        is_worker_context_for(state) || is_subtask_context(),
    )
}

#[allow(clippy::too_many_arguments)]
fn restart_handoff_with_context(
    state: &Path,
    channel: Option<String>,
    thread: Option<String>,
    reason: Option<String>,
    drain_secs: Option<u64>,
    now_ms: i64,
    json: bool,
    worker_context: bool,
) -> Result<()> {
    use moss_core::daemon::sentinel::{
        self, DebounceDecision, RestartSentinel, SentinelKind, SentinelPhase,
        DEFAULT_DRAIN_TIMEOUT_SECS, MAX_DRAIN_TIMEOUT_SECS, SENTINEL_SCHEMA,
    };

    if worker_context {
        bail!(tr!(
            "Channel workers cannot restart Moss or the daemon; ask the Owner instead.",
            "频道工作进程不能重启 Moss 或守护进程，请联系 Owner 处理。"
        ));
    }

    if let DebounceDecision::Cooldown { wait_secs } = sentinel::check_debounce(state, now_ms)? {
        bail!(tr!(
            format!(
                "Restart is cooling down to prevent a restart loop; try again in {wait_secs}s."
            ),
            format!("为防止重启循环，重启正在冷却中；请在 {wait_secs} 秒后再试。")
        ));
    }

    let (channel_id, thread_ts) = validate_sentinel_target(channel, thread)?;
    let drain_timeout_secs = drain_secs
        .unwrap_or(DEFAULT_DRAIN_TIMEOUT_SECS)
        .clamp(1, MAX_DRAIN_TIMEOUT_SECS);
    let clean_reason = reason
        .as_deref()
        .map(sentinel::sanitize_reason)
        .unwrap_or_default();

    let s = RestartSentinel {
        schema: SENTINEL_SCHEMA,
        id: sentinel::new_id(),
        kind: SentinelKind::MossRestart,
        channel_id,
        thread_ts,
        reason: clean_reason,
        from_version: VERSION.to_string(),
        requested_at_ms: now_ms,
        drain_timeout_secs,
        phase: SentinelPhase::Pending,
    };
    sentinel::write_sentinel(state, &s)?;

    if json {
        println!("{}", serde_json::to_string_pretty(&s)?);
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Scheduled a safe Moss restart (id: {}, drain up to {}s). The daemon will restart Moss once the current turn finishes.",
                    s.id, s.drain_timeout_secs
                ),
                format!(
                    "已安排安全重启 Moss（id：{}，最多等待 {} 秒排空）。当前回复结束后守护进程会自动完成重启。",
                    s.id, s.drain_timeout_secs
                )
            )
        );
    }
    Ok(())
}

/// Exclusive advisory lock serializing Moss stop/layout/start operations
/// between `cc-moss moss restart` / `moss stop` and `daemon run`'s `Looker`.
struct LifecycleLock(std::fs::File);

impl Drop for LifecycleLock {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn lifecycle_lock(state: &Path) -> Result<LifecycleLock> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let dir = moss_core::daemon::Paths::new(state).dir;
    store_dir::ensure_private_dir(&dir)?;
    let path = dir.join("moss-lifecycle.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error()).context("lock moss lifecycle");
    }
    Ok(LifecycleLock(file))
}

/// End Moss without touching the switch, for `daemon stop`: the daemon is
/// going, so Moss goes with it, and `daemon start` brings both back.
pub fn end_with_daemon() -> Result<bool> {
    end_moss(&state(), "daemon-stopped")
}

fn set_enabled(on: bool) -> Result<()> {
    super::config::store_at(
        &config_file(),
        "moss.enabled",
        if on { "true" } else { "false" },
    )
}

fn restart_request_path(state: &Path) -> PathBuf {
    moss_core::daemon::Paths::new(state)
        .dir
        .join("moss-restart.req")
}

#[cfg(test)]
fn parse_pane_pids(stdout: &str) -> Vec<i32> {
    moss_core::tmux::parse_pane_pids(stdout)
}

#[cfg(test)]
fn parse_role_pane_pids(stdout: &str, expected_role: &str) -> Vec<i32> {
    moss_core::tmux::parse_role_pane_pids(stdout, expected_role)
}

fn collect_moss_pane_pids(socket: &str) -> Vec<i32> {
    isolated_tmux(socket).role_pane_pids(moss::ROLE_OPTION, moss::ROLE)
}

/// Ensure pane processes exited after `tmux kill-session`.
///
/// Backends such as Antigravity CLI ignore `SIGHUP` when tmux tears down their
/// PTY and would otherwise linger as orphaned `PPID=1` processes holding memory
/// and SQLite locks. Wait briefly for a clean SIGHUP exit, then send `SIGTERM`
/// (and `SIGKILL` after a short grace period) to any surviving pane leader.
pub(super) fn terminate_pane_pids(pids: &[i32]) {
    if pids.is_empty() {
        return;
    }
    let alive = |pid: i32| -> bool {
        // `kill(pid, 0)` returns 0 if process exists and we can signal it, or
        // -1 with EPERM if it exists under another uid; ESRCH means gone.
        let rc = unsafe { libc::kill(pid, 0) };
        rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    };
    let signal_one = |pid: i32, sig: i32| {
        let pgid = unsafe { libc::getpgid(pid) };
        if pgid == pid {
            unsafe {
                libc::kill(-pgid, sig);
            }
        }
        unsafe {
            libc::kill(pid, sig);
        }
    };

    // Short grace for backends (like Claude Code) that exit immediately on SIGHUP.
    std::thread::sleep(Duration::from_millis(60));
    let mut remaining: Vec<i32> = pids.iter().copied().filter(|&p| alive(p)).collect();
    if remaining.is_empty() {
        return;
    }
    for &pid in &remaining {
        signal_one(pid, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        remaining.retain(|&p| alive(p));
        if remaining.is_empty() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    for &pid in &remaining {
        if alive(pid) {
            signal_one(pid, libc::SIGKILL);
        }
    }
}

/// End Moss's tmux session and close its records. True when one was
/// running. When tmux cannot say that it is gone (it does not answer, or the
/// session survives), this is an error and the records stay as they are:
/// the caller must not report a stop that may not have happened.
fn end_moss(state: &Path, reason: &str) -> Result<bool> {
    let Some(socket) = socket() else {
        return Ok(false);
    };
    let before = look(&socket);
    if before.liveness != Liveness::Dead {
        // Mark Moss's slot as intentionally stopping BEFORE killing tmux so
        // a `SessionEnd(other)` hook fired by SIGHUP/SIGTERM during teardown
        // cannot emit a false `interrupted` ("1 session stopped") alert.
        let db = state.join("registry.db");
        if db.exists() {
            let _ = Registry::open(&db)
                .and_then(|r| r.mark_role_stopping(moss::ROLE, &socket, now_ms()));
        }
        let pane_pids = collect_moss_pane_pids(&socket);
        let tmux = isolated_tmux(&socket);
        for id in &before.live {
            let _ = tmux.kill_session(id);
        }
        if before.liveness == Liveness::Unknown {
            // tmux did not say what runs: end it by the name it starts with.
            let target = format!("={}", moss::SESSION);
            let _ = tmux.kill_session(&target);
        }
        terminate_pane_pids(&pane_pids);
    }
    match look(&socket).liveness {
        Liveness::Dead => {}
        Liveness::Alive => bail!("tmux could not end Moss's session"),
        Liveness::Unknown => bail!("tmux did not say whether Moss's session is gone"),
    }
    let db = state.join("registry.db");
    if db.exists() {
        Registry::open(&db)?.close_role(moss::ROLE, &socket, None, reason, now_ms())?;
    }
    moss::remove(&moss::status_path(state))?;
    moss::remove(&moss::blocked_path(state))?;
    moss::clear_error(state);
    Ok(before.liveness == Liveness::Alive)
}

/// What `moss status` reports.
pub fn report() -> moss::Report {
    let state = state();
    let full_cfg = Config::load_from(&config_file()).unwrap_or_default();
    let cfg = &full_cfg.moss;
    let on = cfg.enabled;
    let stored = moss::read(&moss::status_path(&state));
    let daemon_running = daemon::report().running;
    let running = match socket().map(|s| liveness(&s)) {
        Some(Liveness::Alive) => true,
        Some(Liveness::Dead) | None => false,
        // tmux did not say: believe the daemon's record while it runs.
        Some(Liveness::Unknown) => stored.is_some() && daemon_running,
    };
    let last_error = moss::read_error(&state);
    let mut r = moss::Report::new(on, running, stored.as_ref(), daemon_running, last_error);
    r.backend = stored
        .as_ref()
        .filter(|_| running)
        .map_or(cfg.backend, |s| s.backend);
    r.mode = stored
        .as_ref()
        .filter(|_| running)
        .map_or(cfg.mode, |s| s.mode);
    r.tcc_documents_access = moss::tcc::probe_current_home();
    r.web_enabled = Some(full_cfg.web.enabled);
    let home = moss::home_dir(&state);
    r.queued = inbox::count_yours(&home);
    r.input_busy = home.join(inbox::INPUT_BUSY).exists();
    r.last_reply_at = chat::last_reply_at(&home);
    r.home = Some(home.to_string_lossy().into_owned());
    let running_slot = if running { slot_of_moss(&state) } else { None };
    if r.session_id.is_none() && stored.is_some() && running {
        r.session_id = running_slot.as_ref().map(|s| s.session_id.clone());
    }
    let turn = running_slot
        .and_then(|s| s.transcript_path.map(PathBuf::from))
        .and_then(|t| moss_core::transcript::turn_open(&t));
    // What the daemon (and so Moss) runs with; else this process's view.
    r.account = std::fs::read_to_string(moss::account_path(&state))
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| moss::account::current().as_str().to_string());
    let waiting = reply::waiting_path(&home).exists();
    r.blocked = moss::read_blocked(&state).filter(|_| on && running && daemon_running);
    r.activity = moss::activity(
        on,
        running,
        daemon_running,
        r.blocked.is_some(),
        waiting,
        turn,
    );
    if r.mode == MossMode::Host {
        r.kube = Some(build_kube_snapshot(&state, &home, &full_cfg));
    }
    r
}

fn build_kube_snapshot(state: &Path, home: &Path, cfg: &Config) -> moss::KubeSnapshot {
    let now = now_ms();
    let todo_counts = moss_core::todos::TodoStore::new(home.to_path_buf())
        .counts()
        .unwrap_or_default();
    let pending_step_ups = moss_core::slack::step_up::StepUpStore::list_pending(state, now)
        .unwrap_or_default()
        .len();
    let pending_proposals = moss_core::skills_user::list_pending_proposals(home)
        .unwrap_or_default()
        .len();
    let slack_status = moss_core::slack::read_status(state);
    let slack_enabled = cfg.slack.enabled;
    let slack_connected = slack_enabled && slack_status.as_ref().is_some_and(|s| s.connected);
    let slack_keychain_locked =
        slack_enabled && slack_status.as_ref().is_some_and(|s| s.keychain_locked);
    let workers = moss_core::proactive::read_workers_status(state).unwrap_or_default();
    let warm_worker_max_mins = workers
        .workers
        .iter()
        .map(|w| w.remaining_secs.div_ceil(60))
        .max()
        .unwrap_or(0);
    let patrol = moss_core::proactive::read_patrol_status(state);
    let memory_text = super::web::read_regular_text_no_follow(&home.join("MEMORY.md"), 256 * 1024);
    let has_memory_file = memory_text.as_deref().is_some_and(|s| !s.is_empty());
    let memory_chars = memory_text.as_deref().map_or(0, |s| s.chars().count());
    let memory_pct = ((memory_chars as f64 / moss_core::brain::MEMORY_MD_MAX_CHARS as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    let brain_status = moss_core::brain::Brain::open(home)
        .and_then(|b| b.status())
        .ok();
    let indexed_docs = brain_status.as_ref().map_or(0, |b| b.indexed_docs);
    let journal_entries = brain_status.as_ref().map_or(0, |b| b.journal_count);
    let bot_avatar_path = slack_status
        .as_ref()
        .and_then(|s| s.bot_avatar_file.as_deref())
        .and_then(|file| moss_core::slack::bot_avatar_path(state, file))
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file()))
        .or_else(|| moss_core::slack::find_cached_bot_avatar(state).map(|(_, p)| p))
        .map(|p| p.to_string_lossy().into_owned());

    moss::KubeSnapshot {
        bot_name: slack_status
            .as_ref()
            .and_then(|s| s.bot_display_name.clone().or_else(|| s.bot_name.clone()))
            .filter(|s| !s.trim().is_empty()),
        bot_avatar_path,
        slack_enabled,
        slack_connected,
        slack_workspace: if slack_enabled {
            slack_status
                .as_ref()
                .and_then(|s| s.workspace_name.clone())
                .filter(|s| !s.trim().is_empty())
        } else {
            None
        },
        slack_file_scopes_ready: slack_enabled
            && slack_status.as_ref().is_some_and(|s| s.file_scopes_ready),
        slack_keychain_locked,
        slack_error: if slack_enabled {
            slack_status
                .as_ref()
                .and_then(|s| s.last_error.clone())
                .filter(|s| !s.trim().is_empty())
        } else {
            None
        },
        todos_doing: todo_counts.doing,
        todos_open: todo_counts.backlog + todo_counts.doing + todo_counts.review,
        pending_approvals: pending_step_ups + pending_proposals,
        warm_workers: workers.workers.len(),
        warm_worker_max_mins,
        patrol_last_at: patrol.as_ref().and_then(|p| p.last_patrol_at.clone()),
        patrol_quiet_hours: patrol.as_ref().is_some_and(|p| p.quiet_hours_active),
        patrol_quiet_window: cfg.slack.quiet_hours.clone(),
        patrol_quota_state: patrol.as_ref().map(|p| p.last_quota_state.clone()),
        tracked_sessions: patrol.as_ref().map(|p| p.tracked_sessions).unwrap_or(0),
        nudged_count: patrol.as_ref().map(|p| p.nudged_count).unwrap_or(0),
        archived_count: patrol.as_ref().map(|p| p.archived_count).unwrap_or(0),
        hourly_activity: patrol
            .as_ref()
            .map(|p| p.hourly_activity.to_vec())
            .unwrap_or_default(),
        has_memory_file,
        memory_pct,
        indexed_docs,
        journal_entries,
    }
}

/// The active slot of the Moss that runs, from its record.
fn slot_of_moss(state: &Path) -> Option<moss_core::slot::Slot> {
    let db = state.join("registry.db");
    if !db.exists() {
        return None;
    }
    Registry::open(&db)
        .ok()?
        .slots()
        .ok()?
        .into_iter()
        .filter(|s| s.is_moss() && s.status != moss_core::slot::Status::Closed)
        .max_by_key(|s| s.last_active_at_ms)
}

// ---------------------------------------------------------------- say / chat

/// Resolved caller identity for `cc-moss moss say`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SayCaller {
    /// True Owner terminal (no agent slot/role or managed non-Moss pane context).
    Owner,
    /// Managed sub-session or agent caller (`from = "session:<name>"`).
    Session(String),
}

fn sanitize_say_sender_label(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if clean.is_empty() {
        return "agent".to_string();
    }
    // Shorten raw 26-char ULID slot IDs so chat labels stay human-readable.
    if clean.len() == 26 && clean.chars().all(|c| c.is_ascii_alphanumeric()) {
        clean[..8].to_string()
    } else {
        clean.chars().take(32).collect()
    }
}

fn detect_say_caller_with(
    state_dir: &Path,
    env_slot: Option<&str>,
    env_slot_id: Option<&str>,
    env_role: Option<&str>,
    probe: Option<&super::whoami::SelfProbe>,
) -> SayCaller {
    let db_path = state_dir.join("registry.db");
    let slots = if db_path.exists() {
        Registry::open_read_only(&db_path)
            .ok()
            .and_then(|r| r.slots().ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    // 1. Check whether the current tmux pane / process matches a managed non-Moss slot.
    if let Some(p) = probe {
        if !slots.is_empty() {
            if let Some((slot, _)) =
                super::whoami::resolve_self(&slots, p, moss_core::proc::is_alive)
            {
                if !slot.is_moss() {
                    let label = slot
                        .name
                        .as_deref()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or(&slot.slot_id);
                    return SayCaller::Session(sanitize_say_sender_label(label));
                }
            }
        }
    }

    // 2. Explicit slot environment variables (`CC_MOSS_SLOT_ID` / `CC_MOSS_SLOT`).
    for raw in [env_slot_id, env_slot].into_iter().flatten() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(slot) = slots
            .iter()
            .find(|s| s.slot_id == trimmed || s.name.as_deref() == Some(trimmed))
        {
            let label = slot
                .name
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(&slot.slot_id);
            return SayCaller::Session(sanitize_say_sender_label(label));
        }
        return SayCaller::Session(sanitize_say_sender_label(trimmed));
    }

    // 3. Explicit agent role environment variable (`CC_MOSS_ROLE`).
    if let Some(role) = env_role.map(str::trim).filter(|r| !r.is_empty()) {
        return SayCaller::Session(sanitize_say_sender_label(role));
    }

    SayCaller::Owner
}

fn detect_say_caller(state_dir: &Path) -> SayCaller {
    let env_slot = std::env::var("CC_MOSS_SLOT").ok();
    let env_slot_id = std::env::var(moss_core::event::SLOT_ID_ENV).ok();
    let env_role = std::env::var(moss::ROLE_ENV).ok();
    let has_tmux_or_rex = std::env::var_os("TMUX_PANE").is_some()
        || std::env::var_os("REX_BLOCK_ID").is_some()
        || std::env::var_os("REX_SESSION_ID").is_some();
    let probe = has_tmux_or_rex.then(super::whoami::probe_current_process);
    detect_say_caller_with(
        state_dir,
        env_slot.as_deref(),
        env_slot_id.as_deref(),
        env_role.as_deref(),
        probe.as_ref(),
    )
}

fn say_with_caller(state_dir: &Path, text: &str, caller: &SayCaller) -> Result<inbox::Message> {
    let home = moss::home_dir(state_dir);
    let now = now_ms();
    let (from, kind, route_owner_dm, is_owner) = match caller {
        SayCaller::Owner => (chat::FROM_YOU.to_string(), None, false, true),
        SayCaller::Session(sender) => (
            format!("session:{sender}"),
            Some(inbox::KIND_CALLBACK.to_string()),
            true,
            false,
        ),
    };
    let message = inbox::Message {
        schema: 1,
        id: inbox::new_id(now),
        at: rfc3339(now),
        from: from.clone(),
        text: text.to_string(),
        kind,
        route_owner_dm,
        ..inbox::Message::default()
    };
    store_dir::ensure_private_dir(&home).with_context(|| format!("{}", home.display()))?;
    if is_owner {
        // Record genuine user-initiated message IDs in `<state>/daemon/user-say.txt`
        // (outside Moss's workspace) so consent verification cannot be forged via
        // `chat.jsonl`, and clear any Slack channel Brain scope ceiling on owner turns.
        super::act::record_user_say(state_dir, &message.id);
        super::brain::clear_active_scope(state_dir);
    }
    // The chat first: the daemon's "sent" for it never comes before it.
    chat::append(
        &home,
        &chat::Line::message(&message.id, &message.at, &from, text),
    )
    .context("cannot write chat.jsonl")?;
    if let Err(e) = inbox::put(&home, &message) {
        let error = format!("{e}");
        let _ = chat::append(
            &home,
            &chat::Line::state(&message.id, &message.at, "failed", Some(&error)),
        );
        return Err(e).context("cannot leave the message in Moss's inbox");
    }
    Ok(message)
}

/// `cc-moss moss say -- <text>`: leave a message for Moss. The daemon types
/// it in when Moss is free; the reply lands in chat.jsonl.
pub fn say(json: bool, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!(tr!(
            "There is nothing to say: the message is empty.",
            "没有内容：消息是空的。"
        ));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        bail!(tr!(
            "The message has control characters in it; send plain text.",
            "消息里有控制字符；请发普通文字。"
        ));
    }
    if !enabled()? {
        bail!(tr!(
            "Moss is off, so it can't hear you. Turn it on in Settings › Moss (or run `cc-moss moss start`).",
            "Moss 已关闭，听不到你说话。去设置 › Moss 打开它（或运行 `cc-moss moss start`）。"
        ));
    }
    if !daemon::report().running {
        bail!(tr!(
            "The cc-moss daemon that passes your messages to Moss is not running. Start it: cc-moss daemon start",
            "负责把消息转给 Moss 的 cc-moss 守护进程没在运行。启动它：cc-moss daemon start"
        ));
    }
    let state_dir = state();
    let caller = detect_say_caller(&state_dir);
    let message = say_with_caller(&state_dir, text, &caller)?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "schema": 1,
                "id": message.id,
                "from": message.from,
            })
        );
    }
    Ok(())
}

/// `cc-moss moss chat [--json] [--limit N]`: the conversation so far.
pub fn chat(json: bool, limit: usize) -> Result<()> {
    if is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot run `cc-moss moss chat`");
    }
    let limit = limit.clamp(1, 1000);
    let home = moss::home_dir(&state());
    if json {
        let db = state().join("registry.db");
        let registry = if db.exists() {
            Registry::open(&db).ok()
        } else {
            None
        };
        // What an update said of a session, from the registry's events.
        let told = |slot: &str, from: i64, to: i64| -> Option<String> {
            let events = registry.as_ref()?.events_between(slot, from, to).ok()?;
            if let Some(e) = events.iter().find(|e| e.kind == "needs_you") {
                let why = e
                    .detail
                    .get("reason")
                    .and_then(|r| r.as_str())
                    .filter(|w| matches!(*w, "permission" | "question" | "input"))
                    .unwrap_or("input");
                return Some(format!("needs-you-{why}"));
            }
            events
                .iter()
                .any(|e| e.kind == "interrupted")
                .then(|| "dropped".to_string())
        };
        println!("{}", chat::chat_json_with(&home, limit, &told));
        return Ok(());
    }
    let messages = chat::fold(&home, limit);
    if messages.is_empty() {
        println!("{}", tr!("Nothing said yet.", "还没有对话。"));
    }
    for m in &messages {
        let who = match m.from.as_str() {
            chat::FROM_YOU => tr!("You", "你"),
            chat::FROM_MOSS => "Moss",
            chat::FROM_SLACK_OWNER | chat::FROM_SLACK_CHANNEL => "Slack",
            _ => tr!("Update", "动态"),
        };
        let state = match m.state.as_deref() {
            Some("queued") => tr!(" (queued)", "（排队中）"),
            Some("failed") => tr!(" (not delivered)", "（没送到）"),
            _ => "",
        };
        println!("{} {who}{state}: {}", m.at, m.text);
    }
    Ok(())
}

// ---------------------------------------------------------------- stop hook

/// `cc-moss hook moss-stop [--agent claude|agy] --home <home>`: Moss's Stop
/// hook marks the end of a turn for the daemon. Never fails; prints nothing for
/// Claude, and `{}` for AGY.
pub fn stop_hook(args: &[std::ffi::OsString]) -> ExitCode {
    let transcript = read_stop_transcript()
        .and_then(|raw| reply::validate_transcript_path(&raw, &reply::default_transcript_roots()))
        .map(|p| p.to_string_lossy().into_owned());
    if let Some(home) = home_arg(args) {
        let _ = reply::mark_stop_with_transcript(&home, now_ms(), transcript.as_deref());
    }
    if matches!(agent_arg(args), Ok(AgentKind::Agy)) {
        println!("{{}}");
    }
    ExitCode::SUCCESS
}

/// Extract `transcriptPath` / `transcript_path` from the hook's stdin JSON if
/// stdin is piped (not an interactive terminal). Bounded to 64 KiB and
/// non-fatal on any error.
fn read_stop_transcript() -> Option<String> {
    use std::io::{IsTerminal, Read};
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return None;
    }
    let mut buf = Vec::new();
    let _ = stdin.take(64 * 1024).read_to_end(&mut buf);
    if buf.is_empty() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&buf).ok()?;
    v.get("transcriptPath")
        .or_else(|| v.get("transcript_path"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// `cc-moss moss status [--json]`.
/// `cc-moss moss attach`: this terminal joins Moss's tmux session, on
/// Moss's own tmux server. Nothing is typed into it.
pub fn attach() -> Result<()> {
    use std::os::unix::process::CommandExt;
    let Some(socket) = socket() else {
        bail!(tr!("Moss isn't looked after here.", "这里没有 Moss。"));
    };
    let seen = look(&socket);
    let Some(id) = seen.live.first() else {
        bail!(tr!(
            "Moss isn't running right now; `cc-moss moss status` says why.",
            "Moss 现在没在运行；`cc-moss moss status` 会说明原因。"
        ));
    };
    // A server from before 0.3.10 still has tmux's own keys.
    lock_keys(&socket);
    // From inside another tmux too: Moss's server is a different one.
    let error = moss_core::tmux::attach_command(&Socket::Isolated(socket), id).exec();
    Err(error).context(tr!(
        "tmux could not open Moss's window",
        "tmux 没能打开 Moss 的窗口"
    ))
}

pub fn print_status(json: bool) -> Result<()> {
    let r = report();
    if json {
        println!("{}", serde_json::to_string(&r)?);
    } else {
        println!("{}", describe(&r));
    }
    Ok(())
}

// ---------------------------------------------------------------- inspect

/// `cc-moss moss inspect <session> [--json] [--lines N]`: sanitized read-only
/// diagnosis of a user session. Refuses targeting Moss itself.
pub fn inspect(session: &str, json: bool, lines: usize) -> Result<()> {
    if is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot run `cc-moss moss inspect`");
    }
    let state = state();
    let registry = Registry::open(&state.join("registry.db"))?;
    let slots = registry.slots()?;
    let slot = moss_core::restore::resolve(&slots, session).map_err(anyhow::Error::msg)?;
    if slot.is_moss() {
        bail!("Moss does not inspect itself");
    }
    let report = collect_inspect(&state, slot, &registry, lines)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{}", moss::inspect::format_text(&report));
    }
    Ok(())
}

/// Collect a sanitized [`moss::inspect::InspectReport`] for `slot`.
/// Used by both `cc-moss moss inspect` and the daemon's `moss act inspect`.
pub(crate) fn collect_inspect(
    state: &Path,
    slot: &moss_core::slot::Slot,
    registry: &Registry,
    lines: usize,
) -> Result<moss::inspect::InspectReport> {
    use moss::inspect::{
        clamp_lines, redact, redact_json, sample_hook_errors, InspectEvent, InspectNotes,
        InspectReport, InspectTmux, RECENT_EVENTS_LIMIT, RECENT_HOOK_ERRORS_LIMIT,
    };
    use moss_core::slot::Status;

    let lines = clamp_lines(lines);
    let effective = crate::reconcile::slot_effective_status(slot);
    let alive = effective == Status::Running;
    let activity =
        crate::reconcile::resolve_slot_activity(slot, effective, moss_core::slot::now_ms());

    let api_failure = registry.api_failures()?.remove(&slot.slot_id);
    let model_evidence =
        super::provider::current_model_evidence(registry, state)?.remove(&slot.slot_id);
    let settings = super::provider::current();
    let provider_restart = (!slot.is_moss())
        .then(|| {
            super::provider::effective_reason(
                slot,
                effective,
                settings.as_ref(),
                model_evidence.as_ref(),
            )
        })
        .flatten()
        .map(String::from);
    let restart_queued = alive && super::provider::queued(state).contains(&slot.slot_id);

    let recent_events = registry
        .slot_events(&slot.slot_id, RECENT_EVENTS_LIMIT)?
        .into_iter()
        .map(|ev| InspectEvent {
            seq: ev.seq,
            kind: ev.kind,
            at: rfc3339(ev.at_ms),
            detail: redact_json(&ev.detail),
        })
        .collect();

    let tmux_tail = if alive {
        slot.resolved_host_handle()
            .as_ref()
            .and_then(|handle| capture_redacted_host_tail(handle, lines))
    } else {
        None
    };

    let hook_log = std::fs::read_to_string(state.join("hook.log")).unwrap_or_default();
    let recent_hook_errors = sample_hook_errors(&hook_log, slot, RECENT_HOOK_ERRORS_LIMIT);

    Ok(InspectReport {
        schema: 1,
        slot_id: slot.slot_id.clone(),
        session_id: slot.session_id.clone(),
        name: slot.name.clone(),
        agent: slot.agent.clone(),
        status: slot.status.as_str().to_string(),
        effective_status: effective.as_str().to_string(),
        alive,
        busy: slot.busy,
        attention: slot.attention.clone().filter(|_| alive),
        activity,
        cwd: slot.cwd.clone(),
        pid: slot.pid,
        tmux: slot.tmux.as_ref().map(InspectTmux::from),
        last_active_at: rfc3339(slot.last_active_at_ms),
        notes: InspectNotes::from_notes(&slot.notes),
        archived: slot.is_archived(),
        archived_at: slot.archived_at_ms.map(rfc3339),
        api_failure,
        model_evidence,
        provider_restart,
        restart_queued,
        recent_events,
        tmux_tail: tmux_tail.map(|raw| raw.into_iter().map(|l| redact(&l)).collect()),
        recent_hook_errors,
    })
}

/// Capture up to `lines` tail lines from a live managed session backend (`tmux` or `rex`).
/// Returns `None` if the pane/block or server is unavailable.
pub(super) fn capture_redacted_host_tail(handle: &HostHandle, lines: usize) -> Option<Vec<String>> {
    let backend = AnyHostBackend::for_handle(handle, TMUX_TIMEOUT).ok()?;
    let text = backend
        .capture(
            handle,
            HostCaptureOptions {
                escape_sequences: false,
                tail_lines: Some(lines),
            },
        )
        .ok()?;
    let mut captured: Vec<String> = text.lines().map(|l| l.trim_end().to_string()).collect();
    while captured.last().is_some_and(|l| l.trim().is_empty()) {
        captured.pop();
    }
    if captured.len() > lines {
        captured.drain(..captured.len() - lines);
    }
    Some(captured)
}

/// `Moss is running: up 2 hours, restarted once.`
pub fn describe(r: &moss::Report) -> String {
    if !r.enabled {
        return tr!(
            "Moss is off. To turn it on: cc-moss moss start",
            "Moss 已关闭。要打开：cc-moss moss start"
        )
        .to_string();
    }
    if !r.running {
        if let Some(err) = r.last_error.as_deref() {
            return tr!(
                format!("Moss is on but not running: {err}"),
                format!("Moss 已打开，但没能启动：{err}")
            );
        }
        return tr!(
            "Moss is on but not running right now; the cc-moss daemon starts it (see `cc-moss doctor`).",
            "Moss 已打开，但现在没在运行；cc-moss 守护进程会把它拉起来（看看 `cc-moss doctor`）。"
        )
        .to_string();
    }
    if let Some(blocked) = &r.blocked {
        let (what, fix) = blocked_words(&blocked.kind, r.backend);
        return tr!(format!("{what}: {fix}."), format!("{what}：{fix}。")).to_string();
    }
    let up = r
        .since_ms
        .map(|ms| daemon::span(now_ms() - ms))
        .unwrap_or_else(|| "?".into());
    match r.restarts {
        0 => tr!(
            format!("Moss is running: up {up}."),
            format!("Moss 运行中：已运行 {up}。")
        ),
        1 => tr!(
            format!("Moss is running: up {up}, restarted once."),
            format!("Moss 运行中：已运行 {up}，重启过 1 次。")
        ),
        n => tr!(
            format!("Moss is running: up {up}, restarted {n} times."),
            format!("Moss 运行中：已运行 {up}，重启过 {n} 次。")
        ),
    }
}

// ---------------------------------------------------------------- profile

/// `cc-moss moss profile <identity|soul|user>`: the new text on stdin. The
/// one way to change Moss's persona; the old file is kept in `.snapshots/`.
pub fn profile(name: &str, from: Option<&Path>) -> Result<()> {
    if super::moss_worker::is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot edit Moss profile");
    }
    let file = match name.to_ascii_lowercase().as_str() {
        "identity" => "IDENTITY.md",
        "soul" => "SOUL.md",
        "user" => "USER.md",
        _ => bail!(tr!(
            format!("`{name}` is not part of Moss's profile; use identity, soul or user"),
            format!("`{name}` 不是 Moss 档案的一部分；可以用 identity、soul 或 user")
        )),
    };
    let mut text = String::new();
    match from {
        Some(path) => {
            // It runs outside Moss's sandbox: only a plain file in Moss's
            // own home may become its profile, opened folder by folder from
            // the home and never through a link, so a link swapped in while
            // it runs leads nowhere.
            let home = moss::home_dir(&state());
            let read = in_home(&home, path).and_then(|rel| {
                Dir::home(&home)
                    .and_then(|d| d.read_at(&rel))
                    .with_context(|| format!("cannot read {}", path.display()))
            });
            text = match read {
                Ok(text) => text,
                Err(e) => {
                    return Err(e.context(tr!(
                        format!(
                            "{} is not in Moss's home; save the draft there (drafts/) first",
                            path.display()
                        ),
                        format!(
                            "{} 不在 Moss 的家里；先把草稿存到那里（drafts/）",
                            path.display()
                        )
                    )))
                }
            };
        }
        None => {
            std::io::stdin()
                .read_to_string(&mut text)
                .context("cannot read the new text from standard input")?;
        }
    }
    if text.trim().is_empty() {
        bail!(tr!(
            format!("nothing came in on standard input; {file} is left as it was"),
            format!("标准输入里什么都没有；{file} 保持不变")
        ));
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let state_dir = state();
    let home = moss::home_dir(&state_dir);
    let dir = Dir::home(&home).with_context(|| format!("{}", home.display()))?;
    if let Ok(old) = dir.read(file) {
        snapshot_profile_file(&home, file, &old)?;
    }
    dir.write(file, &text)?;
    // Keep CLAUDE.md, AGY's AGENTS.md, Plane B workers, and Brain index in sync immediately.
    propagate_persona_changes(&state_dir, &home);
    println!(
        "{}",
        tr!(format!("Saved {file}."), format!("已保存 {file}。"))
    );
    Ok(())
}

/// `cc-moss moss profile rollback <user|soul|identity>`: restore the newest
/// snapshot from `<moss_home>/.snapshots/` (Owner terminal only).
pub fn profile_rollback(target: &str, json: bool) -> Result<()> {
    let state_dir = state();
    super::proactive::refuse_any_agent_role(&state_dir, "roll back Moss profile snapshots")?;
    let home = moss::home_dir(&state_dir);
    let file = moss::evolution::validate_profile_target(target)?;
    let restored = moss::evolution::rollback_profile(&home, target)?;
    propagate_persona_changes(&state_dir, &home);
    if json {
        println!(
            "{}",
            serde_json::json!({
                "schema": 1,
                "ok": true,
                "file": file,
                "restored_snapshot": restored,
            })
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Restored {file} from snapshot {restored}."),
                format!("已从快照 {restored} 恢复 {file}。")
            )
        );
    }
    Ok(())
}

/// `cc-moss moss skill override <builtin> --from <file>`: install or update an
/// L1 hot-override under `<moss_home>/skill-overrides/<builtin>.md` (Owner terminal only).
pub fn skill_override(name: &str, from: &Path, json: bool) -> Result<()> {
    let state_dir = state();
    super::proactive::refuse_any_agent_role(&state_dir, "modify built-in skill overrides")?;
    let canonical = moss::evolution::validate_builtin_skill_name(name)?;
    let content = std::fs::read_to_string(from)
        .with_context(|| format!("cannot read override file {}", from.display()))?;
    let home = moss::home_dir(&state_dir);
    let snapshot_path = moss::evolution::write_override(&home, canonical, &content)?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "schema": 1,
                "ok": true,
                "skill": canonical,
                "snapshot_path": snapshot_path,
            })
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Saved L1 override for `{canonical}`."),
                format!("已保存 `{canonical}` 的 L1 热叠加覆写。")
            )
        );
    }
    Ok(())
}

/// `cc-moss moss skill override reset <builtin>`: snapshot and remove an L1
/// override for `name` (Owner terminal only).
pub fn skill_override_reset(name: &str, json: bool) -> Result<()> {
    let state_dir = state();
    super::proactive::refuse_any_agent_role(&state_dir, "reset built-in skill overrides")?;
    let canonical = moss::evolution::validate_builtin_skill_name(name)?;
    let home = moss::home_dir(&state_dir);
    let reset = moss::evolution::reset_override(&home, canonical)?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "schema": 1,
                "ok": true,
                "skill": canonical,
                "reset": reset,
            })
        );
    } else if reset {
        println!(
            "{}",
            tr!(
                format!("Reset L1 override for `{canonical}` back to built-in default."),
                format!("已将 `{canonical}` 恢复为内置默认。")
            )
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("No active L1 override found for `{canonical}`."),
                format!("`{canonical}` 当前没有生效的热叠加覆写。")
            )
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- persona dials

/// Arguments for `cc-moss moss persona set`.
#[derive(Debug, Default, Clone)]
pub struct PersonaSetArgs {
    pub preset: Option<String>,
    pub honesty: Option<u8>,
    pub humor: Option<u8>,
    pub warmth: Option<u8>,
    pub brevity: Option<u8>,
    pub reset: bool,
    pub json: bool,
}

fn apply_persona_set(current: PersonaDials, args: &PersonaSetArgs) -> Result<PersonaDials> {
    if args.reset && args.preset.is_some() {
        bail!("cannot combine `--reset` with `--preset`");
    }
    let has_change = args.reset
        || args.preset.is_some()
        || args.honesty.is_some()
        || args.humor.is_some()
        || args.warmth.is_some()
        || args.brevity.is_some();
    if !has_change {
        bail!(
            "specify at least one change: `--preset <infj_a|tars|oncall|enfp_a>`, `--honesty/--humor/--warmth/--brevity <0-100>`, or `--reset`"
        );
    }

    let mut next = if args.reset {
        PersonaDials::INFJ_A
    } else if let Some(preset_name) = args.preset.as_deref() {
        PersonaDials::from_preset(preset_name).with_context(|| {
            let valid = PersonaDials::PRESETS
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>()
                .join(", ");
            format!("unknown persona preset `{preset_name}`; valid presets: {valid}")
        })?
    } else {
        current.clamped()
    };

    if let Some(v) = args.honesty {
        next.honesty = v.min(100);
    }
    if let Some(v) = args.humor {
        next.humor = v.min(100);
    }
    if let Some(v) = args.warmth {
        next.warmth = v.min(100);
    }
    if let Some(v) = args.brevity {
        next.brevity = v.min(100);
    }
    Ok(next.clamped())
}

fn persona_set_in(
    config_path: &Path,
    state_dir: &Path,
    args: &PersonaSetArgs,
) -> Result<(PersonaDials, usize)> {
    let loaded = Config::load_from(config_path).unwrap_or_default();
    let current = loaded.moss.persona;
    let mode = loaded.moss.mode;
    let next = apply_persona_set(current, args)?;
    let saved = moss_core::config::save_persona_dials_to_path(config_path, next)?;
    let synced_homes = home::sync_persona_dials_everywhere_for_mode(state_dir, saved, mode)?;
    let owner_home = moss::home_dir(state_dir);
    refresh_owner_bootstrap_with_mode(mode, state_dir, &owner_home);
    Ok((saved, synced_homes))
}

/// `cc-moss moss persona [show] [--json]`: show active 4 dials, preset, and available presets.
pub fn persona_show(json: bool) -> Result<()> {
    if is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot view or edit Moss's persona dials");
    }
    let dials = switches()?.persona.clamped();
    let active_preset = dials.matched_preset().unwrap_or("custom");
    if json {
        let presets: Vec<serde_json::Value> = PersonaDials::PRESETS
            .iter()
            .map(|p| {
                serde_json::json!({
                    "id": p.id,
                    "archetype": p.archetype,
                    "label_zh": p.label_zh,
                    "label_en": p.label_en,
                    "summary_zh": p.summary_zh,
                    "summary_en": p.summary_en,
                    "dials": p.dials,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": 1,
                "preset": active_preset,
                "dials": dials,
                "presets": presets,
            }))?
        );
        return Ok(());
    }

    println!(
        "{}",
        tr!(
            format!("Active persona preset: {active_preset}"),
            format!("当前性格预设：{active_preset}")
        )
    );
    println!(
        "  Honesty: {}%  |  Humor: {}%  |  Warmth: {}%  |  Brevity: {}%",
        dials.honesty, dials.humor, dials.warmth, dials.brevity
    );
    println!();
    println!("{}", tr!("Available presets:", "可选内置预设："));
    for p in PersonaDials::PRESETS {
        let mark = if active_preset == p.id { "*" } else { " " };
        let label = tr!(p.label_en, p.label_zh);
        let summary = tr!(p.summary_en, p.summary_zh);
        println!(
            " {mark} {:<8} ({}) {label} — {summary} [{}/{}/{}/{}]",
            p.id, p.archetype, p.dials.honesty, p.dials.humor, p.dials.warmth, p.dials.brevity
        );
    }
    Ok(())
}

/// `cc-moss moss persona set ...`: persist `[moss.persona]` atomically and hot-sync `PERSONA_DIALS.md`.
pub fn persona_set(args: PersonaSetArgs) -> Result<()> {
    if is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot view or edit Moss's persona dials");
    }
    let cfg_path = config_file();
    let state_dir = state();
    let (saved, synced_homes) = persona_set_in(&cfg_path, &state_dir, &args)?;
    let active_preset = saved.matched_preset().unwrap_or("custom");
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": 1,
                "preset": active_preset,
                "dials": saved,
                "synced_homes": synced_homes,
            }))?
        );
        return Ok(());
    }
    println!(
        "{}",
        tr!(
            format!(
                "Updated persona dials ({active_preset}): honesty={}%, humor={}%, warmth={}%, brevity={}% (synced {synced_homes} home(s)).",
                saved.honesty, saved.humor, saved.warmth, saved.brevity
            ),
            format!(
                "已更新性格参数（{active_preset}）：坦诚 {}% · 幽默 {}% · 温度 {}% · 精炼 {}%（已热同步 {synced_homes} 个工作目录）。",
                saved.honesty, saved.humor, saved.warmth, saved.brevity
            )
        )
    );
    Ok(())
}

// ---------------------------------------------------------------- evolve (`%learn`)

/// Arguments for `cc-moss moss evolve propose`.
pub struct EvolveProposeArgs {
    pub target: String,
    pub summary: String,
    pub from: Option<PathBuf>,
    pub memory_note: Option<String>,
    pub overlay_builtin: Option<String>,
    pub overlay_from: Option<PathBuf>,
    pub dev_session: Option<String>,
    pub require_approval: bool,
    pub json: bool,
}

fn read_home_draft_file(home: &Path, path: &Path) -> Result<String> {
    let rel = in_home(home, path).with_context(|| {
        format!(
            "{} is not in Moss's home; save the draft under drafts/ first",
            path.display()
        )
    })?;
    Dir::home(home)
        .and_then(|d| d.read_at(&rel))
        .with_context(|| format!("cannot read draft {}", path.display()))
}

/// `cc-moss moss evolve propose ...`: directly auto-apply low-risk `%learn` updates
/// (with an automatic backup snapshot for instant rollback), or persist a pending
/// confirmation under `<state>/daemon/evolve-proposals/<ulid>.json` for high-risk
/// updates (`upgrade`, security-sensitive `soul`/`override`, or `--require-approval`).
pub fn evolve_propose(args: EvolveProposeArgs) -> Result<()> {
    if super::moss_worker::is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot submit evolution proposals");
    }
    let state_dir = state();
    let home = moss::home_dir(&state_dir);
    let target_raw = args.target.trim();

    let (overlay_builtin, overlay_draft) = match (&args.overlay_builtin, &args.overlay_from) {
        (Some(b), Some(p)) => {
            let valid = moss::evolution::validate_builtin_skill_name(b)?;
            let body = read_home_draft_file(&home, p)?;
            (Some(valid.to_string()), Some(body))
        }
        (None, None) => (None, None),
        _ => bail!("`--overlay-builtin` and `--overlay-from` must be provided together"),
    };

    let target = if target_raw.eq_ignore_ascii_case("user") {
        moss::evolution::EvolveTarget::User
    } else if target_raw.eq_ignore_ascii_case("soul") {
        moss::evolution::EvolveTarget::Soul
    } else if target_raw.eq_ignore_ascii_case("memory") {
        moss::evolution::EvolveTarget::Memory
    } else if target_raw.eq_ignore_ascii_case("upgrade") {
        moss::evolution::EvolveTarget::UpgradeIdea {
            dev_session: args.dev_session.clone(),
            overlay_builtin,
            overlay_draft,
        }
    } else if let Some(builtin) = target_raw
        .strip_prefix("override:")
        .or_else(|| target_raw.strip_prefix("OVERRIDE:"))
    {
        let valid = moss::evolution::validate_builtin_skill_name(builtin)?;
        moss::evolution::EvolveTarget::Override {
            builtin: valid.to_string(),
        }
    } else {
        bail!(
            "invalid `--target {target_raw}`; expected `user`, `soul`, `memory`, `override:<builtin>`, or `upgrade`"
        );
    };

    let draft_content = match &args.from {
        Some(path) => read_home_draft_file(&home, path)?,
        None => match target {
            moss::evolution::EvolveTarget::Memory => args
                .memory_note
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| args.summary.clone()),
            _ => bail!("`--from <drafts/...>` is required for `--target {target_raw}`"),
        },
    };

    if !args.require_approval && !moss::evolution::requires_owner_approval(&target, &draft_content)
    {
        let proposal = moss::evolution::apply_direct(
            &state_dir,
            &home,
            target,
            args.summary.clone(),
            draft_content,
            moss_core::slot::now_ms(),
        )?;
        if matches!(
            proposal.target,
            moss::evolution::EvolveTarget::User
                | moss::evolution::EvolveTarget::Soul
                | moss::evolution::EvolveTarget::Override { .. }
        ) {
            propagate_persona_changes(&state_dir, &home);
        }
        if let Ok(brain) = moss_core::brain::Brain::open(&home) {
            let _ = brain.reindex();
        }
        if args.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema": 1,
                    "ok": true,
                    "mode": "auto_applied",
                    "id": proposal.id,
                    "target": proposal.target,
                    "status": "applied",
                    "summary": proposal.summary,
                }))?
            );
        } else {
            println!(
                "{}",
                tr!(
                    "Applied directly (backup snapshot saved; use `cc-moss moss evolve rollback` anytime to undo).",
                    "已直接应用生效（已自动留底快照，随时可用 rollback 撤回）。"
                )
            );
        }
        return Ok(());
    }

    let active_slack = moss::progress::read_active_target(&home);
    let origin_channel = active_slack.as_ref().map(|t| t.channel_id.clone());
    let origin_thread_ts = active_slack.as_ref().map(|t| t.thread_ts.clone());

    let proposal = moss::evolution::propose(
        &state_dir,
        &home,
        target,
        &args.summary,
        &draft_content,
        args.memory_note.as_deref(),
        origin_channel.as_deref(),
        origin_thread_ts.as_deref(),
    )?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&proposal)?);
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Submitted high-risk evolution proposal ({}) for Owner confirmation.",
                    proposal.summary
                ),
                format!(
                    "已提交高风险进化更新（{}），等待 Owner 确认。",
                    proposal.summary
                )
            )
        );
    }
    Ok(())
}

/// `cc-moss moss evolve rollback [--target user|soul|memory|override:<builtin>] [--json]`:
/// restore the most recently applied evolution update from its backup snapshot.
pub fn evolve_rollback(target_filter: Option<&str>, json: bool) -> Result<()> {
    if super::moss_worker::is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot roll back Owner evolution updates");
    }
    let state_dir = state();
    let home = moss::home_dir(&state_dir);
    let parsed_target = match target_filter.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(raw) if raw.eq_ignore_ascii_case("user") => Some(moss::evolution::EvolveTarget::User),
        Some(raw) if raw.eq_ignore_ascii_case("soul") => Some(moss::evolution::EvolveTarget::Soul),
        Some(raw) if raw.eq_ignore_ascii_case("memory") => {
            Some(moss::evolution::EvolveTarget::Memory)
        }
        Some(raw) => {
            if let Some(builtin) = raw
                .strip_prefix("override:")
                .or_else(|| raw.strip_prefix("OVERRIDE:"))
            {
                let valid = moss::evolution::validate_builtin_skill_name(builtin)?;
                Some(moss::evolution::EvolveTarget::Override {
                    builtin: valid.to_string(),
                })
            } else {
                bail!(
                    "invalid `--target {raw}`; expected `user`, `soul`, `memory`, or `override:<builtin>`"
                );
            }
        }
    };
    let rolled = moss::evolution::rollback_latest(
        &state_dir,
        &home,
        parsed_target.as_ref(),
        moss_core::slot::now_ms(),
    )?;
    if matches!(
        rolled.target,
        moss::evolution::EvolveTarget::User
            | moss::evolution::EvolveTarget::Soul
            | moss::evolution::EvolveTarget::Override { .. }
    ) {
        propagate_persona_changes(&state_dir, &home);
    }
    if let Ok(brain) = moss_core::brain::Brain::open(&home) {
        let _ = brain.reindex();
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": 1,
                "ok": true,
                "id": rolled.id,
                "target": rolled.target,
                "status": "rolled_back",
                "summary": rolled.summary,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Rolled back the latest evolution update ({}).",
                    rolled.summary
                ),
                format!("已撤回最近一次进化更新并恢复原状（{}）。", rolled.summary)
            )
        );
    }
    Ok(())
}

/// `cc-moss moss evolve list [--json]`: list pending evolution proposals.
pub fn evolve_list(json: bool) -> Result<()> {
    if super::moss_worker::is_worker_context() || is_subtask_context() {
        bail!("channel workers and subtasks cannot inspect Owner evolution proposals");
    }
    let pending = moss::evolution::list_pending(&state())?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "schema": 1,
                "proposals": pending,
            })
        );
    } else if pending.is_empty() {
        println!(
            "{}",
            tr!(
                "No pending evolution proposals.",
                "当前没有待审批的进化提案。"
            )
        );
    } else {
        for p in &pending {
            println!("{}  {:?}  {}", p.id, p.target, p.summary);
        }
    }
    Ok(())
}

/// `cc-moss moss evolve approve <id> [--mode apply|memory|upgrade_idea|dispatch_upgrade]`
/// (Owner terminal only).
pub fn evolve_approve(id: &str, mode: &str, json: bool) -> Result<()> {
    let state_dir = state();
    super::proactive::refuse_any_agent_role(&state_dir, "approve evolution proposals")?;
    let decision = match mode.trim().to_ascii_lowercase().as_str() {
        "apply" => moss::evolution::EvolveDecision::Apply,
        "memory" | "save_memory" => moss::evolution::EvolveDecision::SaveMemory,
        "upgrade_idea" | "save_upgrade_idea" => moss::evolution::EvolveDecision::SaveUpgradeIdea,
        "dispatch_upgrade" => moss::evolution::EvolveDecision::DispatchUpgrade,
        other => bail!(
            "unknown `--mode {other}`; expected `apply`, `memory`, `upgrade_idea`, or `dispatch_upgrade`"
        ),
    };
    let home = moss::home_dir(&state_dir);
    let updated =
        moss::evolution::apply_verified(&state_dir, &home, id, None, decision, "owner-cli")?;
    if matches!(
        updated.target,
        moss::evolution::EvolveTarget::User | moss::evolution::EvolveTarget::Soul
    ) && updated.status == moss::evolution::EvolveStatus::Applied
    {
        propagate_persona_changes(&state_dir, &home);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&updated)?);
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Approved evolution proposal {} ({:?}).",
                    updated.id, updated.status
                ),
                format!("已批准进化提案 {}（{:?}）。", updated.id, updated.status)
            )
        );
    }
    Ok(())
}

/// `cc-moss moss evolve discard <id>` (Owner terminal only).
pub fn evolve_discard(id: &str, json: bool) -> Result<()> {
    let state_dir = state();
    super::proactive::refuse_any_agent_role(&state_dir, "discard evolution proposals")?;
    let home = moss::home_dir(&state_dir);
    let updated = moss::evolution::apply_verified(
        &state_dir,
        &home,
        id,
        None,
        moss::evolution::EvolveDecision::Discard,
        "owner-cli",
    )?;
    if json {
        println!("{}", serde_json::to_string_pretty(&updated)?);
    } else {
        println!(
            "{}",
            tr!(
                format!("Discarded evolution proposal {}.", updated.id),
                format!("已放弃进化提案 {}。", updated.id)
            )
        );
    }
    Ok(())
}

/// `path` as a path inside `home` (plain names only), or why not.
fn in_home(home: &Path, path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    // The home as named, or as the system names it (/var is /private/var).
    let real = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let rel = absolute
        .strip_prefix(home)
        .or_else(|_| absolute.strip_prefix(&real))
        .map_err(|_| anyhow::anyhow!("{} is outside the home", path.display()))?;
    if !rel
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        bail!("{} is not a plain path inside the home", path.display());
    }
    if rel.components().next().is_some_and(|c| {
        c.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("workers")
    }) {
        bail!(
            "{} is inside a channel worker directory and cannot be promoted to Moss's profile",
            path.display()
        );
    }
    Ok(rel.to_path_buf())
}

// ---------------------------------------------------------------- guard hook

/// `cc-moss hook moss-guard [--agent claude|agy] [--mode steward|host] --home <home>`: Moss's
/// PreToolUse fence.
///
/// - For Claude: exit 0 lets the tool run; exit 2 with the reason on stderr
///   stops it.
/// - For AGY (T1.1 P1/P5 hard constraint):
///   - `Allow` MUST print strictly 0 bytes to stdout and exit 0 (never `{}`
///     which blocks all tools, and never `{"decision":"allow"}` which bypasses
///     `permissions.deny`).
///   - `Deny` or any parse/internal error (fail-closed) prints
///     `{"decision":"deny","reason":...}\n` to stdout and exits 0.
pub fn guard_hook(args: &[std::ffi::OsString]) -> ExitCode {
    std::panic::set_hook(Box::new(|_| {}));
    let agent = match agent_arg(args) {
        Ok(agent) => agent,
        Err(e) => {
            eprintln!("cc-moss: the guard could not check this ({e:#}), so it is not allowed");
            return ExitCode::from(2);
        }
    };
    let mode = mode_arg(args);
    let home = home_arg(args);
    let decision = std::panic::catch_unwind(|| guard_decision(agent, mode, home))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("the guard crashed")));
    match agent {
        AgentKind::Claude => match decision {
            Ok(Decision::Allow) => ExitCode::SUCCESS,
            Ok(Decision::Deny(reason)) => {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "guard",
                    "pre_tool_denied",
                )
                .decision("deny")
                .reason(reason.clone())
                .emit();
                eprintln!("cc-moss: {reason}");
                ExitCode::from(2)
            }
            Err(e) => {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Error,
                    "guard",
                    "pre_tool_guard_error",
                )
                .decision("deny")
                .reason(format!("{e:#}"))
                .emit();
                eprintln!("cc-moss: the guard could not check this ({e:#}), so it is not allowed");
                ExitCode::from(2)
            }
        },
        AgentKind::Agy => match decision {
            Ok(Decision::Allow) => ExitCode::SUCCESS,
            Ok(Decision::Deny(reason)) => {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "guard",
                    "pre_tool_denied",
                )
                .decision("deny")
                .reason(reason.clone())
                .emit();
                let out = serde_json::json!({
                    "decision": "deny",
                    "reason": format!("cc-moss: {reason}"),
                });
                println!("{out}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                let out = serde_json::json!({
                    "decision": "deny",
                    "reason": format!(
                        "cc-moss: the guard could not check this ({e:#}), so it is not allowed"
                    ),
                });
                println!("{out}");
                ExitCode::SUCCESS
            }
        },
    }
}

/// `--agent <claude|agy>` from the hook's command line (defaults to Claude when
/// omitted; fails closed on an unrecognized value).
fn agent_arg(args: &[std::ffi::OsString]) -> Result<AgentKind> {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].to_string_lossy();
        if arg == "--agent" {
            let value = args
                .get(i + 1)
                .map(|v| v.to_string_lossy())
                .context("missing value for --agent")?;
            return AgentKind::parse(&value)
                .with_context(|| format!("unknown --agent value `{value}`"));
        } else if let Some(value) = arg.strip_prefix("--agent=") {
            return AgentKind::parse(value)
                .with_context(|| format!("unknown --agent value `{value}`"));
        }
        i += 1;
    }
    Ok(AgentKind::Claude)
}

/// `--mode <steward|host>` from the hook's command line (defaults to Steward
/// when omitted; fails closed on an unrecognized value).
fn mode_arg(args: &[std::ffi::OsString]) -> Result<MossMode> {
    let parse_mode = |value: &str| match value.trim().to_ascii_lowercase().as_str() {
        "steward" => Ok(MossMode::Steward),
        "host" => Ok(MossMode::Host),
        _ => bail!("unknown --mode value `{value}`"),
    };
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].to_string_lossy();
        if arg == "--mode" {
            let value = args
                .get(i + 1)
                .map(|v| v.to_string_lossy())
                .context("missing value for --mode")?;
            return parse_mode(&value);
        } else if let Some(value) = arg.strip_prefix("--mode=") {
            return parse_mode(value);
        }
        i += 1;
    }
    Ok(MossMode::Steward)
}

/// `--home <dir>` from the hook's command line: the home the settings file
/// was written for.
fn home_arg(args: &[std::ffi::OsString]) -> Option<PathBuf> {
    let at = args.iter().position(|a| a == "--home")?;
    args.get(at + 1)
        .filter(|h| Path::new(h).is_absolute())
        .map(PathBuf::from)
}

/// Derive the cc-moss state directory owning `home` (`<state>/moss` or
/// `<state>/moss/workers/<cid>`), falling back to the daemon's state directory.
fn infer_state_dir_from_home(home: &Path) -> PathBuf {
    if home.file_name().and_then(|n| n.to_str()) == Some("moss") {
        if let Some(parent) = home.parent() {
            return parent.to_path_buf();
        }
    }
    let worker_state = home
        .parent()
        .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some("workers"))
        .and_then(Path::parent)
        .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some("moss"))
        .and_then(Path::parent);
    if let Some(parent) = worker_state {
        return parent.to_path_buf();
    }
    state()
}

fn guard_decision(
    agent: AgentKind,
    mode: Result<MossMode>,
    home: Option<PathBuf>,
) -> Result<Decision> {
    let mode = mode?;
    // Settings without it are from an older cc-moss: refuse until they are
    // rewritten.
    let home =
        home.context("no --home in the guard's command (settings from an older cc-moss?)")?;
    let state_dir = infer_state_dir_from_home(&home);
    let mut payload = String::new();
    std::io::stdin().read_to_string(&mut payload)?;
    let input: serde_json::Value =
        serde_json::from_str(&payload).context("unreadable hook input")?;
    let empty = serde_json::Value::Object(Default::default());
    let now = now_ms();
    match agent {
        AgentKind::Claude => {
            let tool = input
                .get("tool_name")
                .and_then(serde_json::Value::as_str)
                .context("no tool_name")?;
            let tool_input = input.get("tool_input").unwrap_or(&empty);
            Ok(guard::decide_with_step_up_in(
                AgentKind::Claude,
                mode,
                Some(&home),
                Some(&state_dir),
                tool,
                tool_input,
                now,
            ))
        }
        AgentKind::Agy => {
            let tool_call = input.get("toolCall").context("no toolCall")?;
            let tool = tool_call
                .get("name")
                .and_then(serde_json::Value::as_str)
                .context("no toolCall.name")?;
            let tool_input = tool_call.get("args").unwrap_or(&empty);
            Ok(guard::decide_with_step_up_in(
                AgentKind::Agy,
                mode,
                Some(&home),
                Some(&state_dir),
                tool,
                tool_input,
                now,
            ))
        }
    }
}

// ---------------------------------------------------------------- install / uninstall

/// `cc-moss install`'s Moss step (macOS): lay out its home. Problems are
/// told and never stop the rest of install.
pub fn install_step(dry_run: bool) -> Result<()> {
    // A relative state directory is refused (and told) by the daemon step.
    if !daemon::applies() || app::as_root() || !store_dir::state_dir().is_absolute() {
        return Ok(());
    }
    let state = store_dir::state_dir();
    let home = moss::home_dir(&state);
    let cfg = switches().unwrap_or_default();
    let backend = cfg.backend;
    let mode = cfg.mode;
    let fresh = !home.join("CLAUDE.md").exists() && !home.join("AGENTS.md").exists();
    if dry_run {
        if fresh {
            println!(
                "\n{}",
                tr!(
                    format!("Would set up Moss's home: {}", home.display()),
                    format!("会布置 Moss 的家：{}", home.display())
                )
            );
        }
        return Ok(());
    }
    let _ = upgrade_stock_persona_templates(&state, &home);
    let _ = home::sync_persona_dials_file_for_mode(&home, cfg.persona, mode);
    match setup::hook_exe().and_then(|exe| {
        Ok(home::lay_out_for(
            &home,
            backend,
            &files_for_mode(backend, mode, &exe, &state),
        )?)
    }) {
        Ok(_) => {
            let _ = home::sync_persona_dials_everywhere_for_mode(&state, cfg.persona, mode);
            refresh_owner_bootstrap_with_mode(mode, &state, &home);
            if fresh {
                println!(
                    "\n{}",
                    tr!(
                        format!("Set up Moss's home: {}", home.display()),
                        format!("已布置 Moss 的家：{}", home.display())
                    )
                );
            }
        }
        Err(e) => println!(
            "\n{}",
            tr!(
                format!("Could not set up Moss's home ({}): {e:#}.", home.display()),
                format!("没能布置 Moss 的家（{}）：{e:#}。", home.display())
            )
        ),
    }
    Ok(())
}

/// `cc-moss install --uninstall`'s Moss step: end Moss, and take out
/// cc-moss's files from its home. The persona, journal and memory stay.
pub fn uninstall_step(dry_run: bool) -> Result<()> {
    if !daemon::applies() || app::as_root() || !store_dir::state_dir().is_absolute() {
        return Ok(());
    }
    let state = store_dir::state_dir();
    let home = moss::home_dir(&state);
    if !home.exists() {
        return Ok(());
    }
    if dry_run {
        println!(
            "\n{}",
            tr!(
                format!(
                    "Would stop Moss and remove cc-moss's files from {}.",
                    home.display()
                ),
                format!("会停掉 Moss，并从 {} 移除 cc-moss 的文件。", home.display())
            )
        );
        return Ok(());
    }
    if let Err(e) = end_moss(&state, "uninstalled") {
        println!(
            "\n{}",
            tr!(
                format!("Could not stop Moss: {e:#}."),
                format!("没能停掉 Moss：{e:#}。")
            )
        );
    }
    let exe = setup::hook_exe().unwrap_or_default();
    let cfg = switches().unwrap_or_default();
    home::remove_managed(&home, &files_for_mode(cfg.backend, cfg.mode, &exe, &state))?;
    if home.exists() {
        println!(
            "\n{}",
            tr!(
                format!(
                    "Removed cc-moss's files from Moss's home; its persona, journal and memory stay in {}.",
                    home.display()
                ),
                format!(
                    "已从 Moss 的家移除 cc-moss 的文件；它的人设、日志和记忆还留在 {}。",
                    home.display()
                )
            )
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- doctor

/// What doctor needs to know about Moss.
pub struct Facts {
    pub enabled: bool,
    pub running: bool,
    /// Configured or running assistant backend for Moss.
    pub backend: AgentKind,
    /// On the PATH the daemon runs with (its LaunchAgent's).
    pub agent_found: bool,
    pub tmux_found: bool,
    /// `CLAUDE_CONFIG_DIR` here, when Moss's fence doesn't cover it.
    pub fence_gap: Option<PathBuf>,
    /// The kind of choice Moss is stuck on (`moss status`'s `blocked.kind`).
    pub blocked: Option<String>,
}

/// What Moss is stuck on, and what to do about it: for `doctor` and
/// `moss status`.
pub fn blocked_words(kind: &str, backend: AgentKind) -> (String, String) {
    let name = backend.display_name();
    let what = match kind {
        "bypass_warning" => tr!(
            format!("Moss is stopped on {name}'s bypass warning"),
            format!("Moss 停在 {name} 的 bypass 警告上")
        ),
        "login" => tr!(
            format!("Moss's {name} is waiting for you to sign in"),
            format!("Moss 的 {name} 在等你登录")
        ),
        "trust_folder" => tr!(
            format!(
                "{name} asks whether to trust Moss's folder, and cc-moss couldn't pick Yes for it"
            ),
            format!("{name} 在问要不要信任 Moss 的文件夹，cc-moss 没能替它选上 Yes")
        ),
        "onboarding" => tr!(
            format!("Moss's {name} is waiting on its first-time welcome setup"),
            format!("Moss 的 {name} 停在首次欢迎配置界面，等待你完成引导")
        ),
        _ => tr!(
            "Moss is stopped on a question in its window",
            "Moss 停在它窗口里的一个问题上"
        )
        .to_string(),
    };
    let fix = tr!(
        "open its window with `cc-moss moss attach` and answer there; your messages go in after that",
        "用 `cc-moss moss attach` 打开它的窗口，在那里回答；你的消息随后就会送进去"
    );
    (what, fix.to_string())
}

/// `None` where there is no daemon to run Moss (not macOS, root).
pub fn facts() -> Option<Facts> {
    if !daemon::applies() || app::as_root() {
        return None;
    }
    let r = report();
    let path = daemon::pinned_path();
    let found = |name: &str| match &path {
        Some(p) => std::env::split_paths(p).any(|d| is_executable(&d.join(name))),
        None => moss_core::platform::on_path(&[name]),
    };
    Some(Facts {
        enabled: r.enabled,
        running: r.running,
        backend: r.backend,
        // Only what the daemon has: CC_MOSS_CLAUDE_BIN / CC_MOSS_AGY_BIN in
        // this shell is not in its environment.
        agent_found: found(r.backend.as_str()),
        tmux_found: found("tmux"),
        fence_gap: (r.backend == AgentKind::Claude && r.mode == MossMode::Steward)
            .then(|| {
                std::fs::read_to_string(moss::home_dir(&state()).join(".claude/settings.json"))
                    .ok()
                    .and_then(|s| {
                        fence_gap(
                            &s,
                            std::env::var_os("CLAUDE_CONFIG_DIR")
                                .as_deref()
                                .map(Path::new),
                        )
                    })
            })
            .flatten(),
        blocked: r.blocked.map(|b| b.kind),
    })
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

// ---------------------------------------------------------------- daemon

/// The part of `daemon run` that looks after Moss. One `tick` per loop of
/// the daemon; it decides itself when to read the switch and ask tmux.
pub struct Looker {
    keeper: Keeper,
    keeper_steps: Vec<Duration>,
    talk: super::moss_talk::Talk,
    /// The Claude Code account kind and when it was read.
    account: Option<(moss::account::Account, Instant)>,
    /// `[moss] digest`.
    digest: bool,
    /// `[moss] actions`.
    actions: bool,
    /// `[moss] daily_checkup`, `[moss] daily_brief`.
    daily: (bool, bool),
    next_daily: Instant,
    hands: super::act::Hands,
    socket: String,
    state: PathBuf,
    exe: String,
    /// The switch; `None` until config.toml was read once (a file that cannot
    /// be read at start must not count as "on").
    enabled: Option<bool>,
    /// Configured `[moss] backend` (`claude` or `agy`).
    backend: AgentKind,
    /// Backend currently running on Moss's tmux socket, if known.
    running_backend: Option<AgentKind>,
    /// Configured `[moss] mode` (`steward` or `host`).
    mode: MossMode,
    /// Permission mode currently running on Moss's tmux socket, if known.
    running_mode: Option<MossMode>,
    /// `moss.json` `started_ms` last observed by this Looker, used to detect
    /// external `cc-moss moss restart` or backend switches.
    running_started_ms: Option<i64>,
    check_every: Duration,
    next_config: Instant,
    next_check: Instant,
    next_sessions: Instant,
    next_seq: Instant,
    last_seq: Option<i64>,
    config_error: bool,
    /// When the user's provider is next compared with Moss's copy.
    next_provider: Instant,
    /// Until when a folder-trust question on Moss's screen is answered.
    trust_until: Option<Instant>,
    /// When Moss's screen is next looked at.
    next_trust: Instant,
    trust_told: bool,
    /// Looks since the start that could not move the trust question to Yes.
    trust_tries: u32,
    /// Until when Moss's screen is looked at after a start (or adopting
    /// it), with nothing waiting for it.
    watch_until: Option<Instant>,
    /// The choice Moss's Claude Code is stuck on, and since when.
    dialog: Option<(reply::Dialog, Instant, i64)>,
    /// Said once: the base URL held a password and was left out.
    url_told: bool,
    /// Active sentinel drain state: `(sentinel_id, drain_started_instant)`.
    sentinel_drain_started: Option<(String, Instant)>,
    /// Logged once per offline window when deferring Moss cold start.
    offline_start_deferred_logged: bool,
}

/// How often the switch in config.toml is read.
const CONFIG_EVERY: Duration = Duration::from_secs(1);
/// How often SESSIONS.md is rewritten at the latest.
const SESSIONS_EVERY: Duration = Duration::from_secs(60);
/// How often the daemon looks whether the daily checkup is due.
const DAILY_EVERY: Duration = Duration::from_secs(30);

/// How often Moss's provider is compared with the user's.
const PROVIDER_EVERY: Duration = Duration::from_secs(1);
/// How long after a start a folder-trust question is answered. Debug
/// builds take `CC_MOSS_TRUST_WINDOW_MS`.
fn trust_window() -> Duration {
    test_millis("CC_MOSS_TRUST_WINDOW_MS").unwrap_or(Duration::from_secs(60))
}

/// How many looks may move a "No" selection of the trust question to "Yes"
/// before it is left to the user (2.1.319 drops a key sent too early).
const TRUST_TRIES: u32 = 3;

/// How long Moss's screen is still looked at after the trust window.
const WATCH_AFTER_TRUST: Duration = Duration::from_secs(60);

/// How long a moved selection has to show.
const TRUST_SETTLE: Duration = Duration::from_millis(400);

/// What [`answer_trust`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trust {
    /// No folder-trust question on screen.
    NotAsked,
    /// Yes was selected, and Enter pressed.
    Answered,
    /// "No" stayed selected after one Down: nothing more was pressed.
    Unmoved,
}

/// Answer the folder-trust question on Moss's screen with Yes (F64).
/// Enter is pressed only once two looks, [`TRUST_RECHECK`] apart, both show
/// Yes selected: with "No" selected, one Down first (at most one per look).
/// A Down that lands late wraps Yes back to No (2.1.319), and the second
/// look catches it. Anything else presses nothing more.
fn answer_trust(pane: &mut dyn inbox::Pane) -> Trust {
    let Ok(screen) = pane.screen() else {
        return Trust::NotAsked;
    };
    let yes = |pane: &mut dyn inbox::Pane| {
        pane.screen()
            .is_ok_and(|s| reply::trust_dialog(&s) == Some(reply::Choice::Yes))
    };
    match reply::trust_dialog(&screen) {
        None => return Trust::NotAsked,
        Some(reply::Choice::Yes) => {}
        Some(reply::Choice::No) => {
            let _ = pane.key("Down");
            pane.wait(TRUST_SETTLE);
        }
    }
    if !yes(pane) {
        return Trust::Unmoved;
    }
    pane.wait(TRUST_RECHECK);
    if !yes(pane) {
        return Trust::Unmoved;
    }
    let _ = pane.key("Enter");
    Trust::Answered
}

/// How far apart the two looks that must both show Yes are.
const TRUST_RECHECK: Duration = Duration::from_millis(300);

/// How long a choice stays on Moss's screen before it counts as stuck
/// (Claude Code shows some for a moment while it starts).
const BLOCKED_AFTER: Duration = Duration::from_secs(5);

/// What [`sync_provider`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Synced {
    Same,
    /// Changed; a running Moss takes it in by itself.
    Live,
    /// Changed so that a running Moss can't take it in.
    Restart,
}

/// Write Moss's local settings ([`PROVIDER_FILE`]: the bypass answer and
/// its copy of the user's provider) when they differ. A user settings file
/// that can't be read or parsed changes nothing (the last good copy stays).
fn sync_provider(
    state: &Path,
    exe: &str,
    url_told: &mut bool,
    log: &dyn Fn(&str),
) -> Result<Synced> {
    let user = super::provider::settings_path();
    sync_provider_from(user.as_deref(), state, exe, url_told, log)
}

/// [`sync_provider`] from the user's settings at `user`.
fn sync_provider_from(
    user: Option<&Path>,
    state: &Path,
    exe: &str,
    url_told: &mut bool,
    log: &dyn Fn(&str),
) -> Result<Synced> {
    // The token is handed over by cc-moss itself, never written here.
    let helper = format!("{} moss provider-key", shell_quote(exe));
    let user = match user {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}".to_string(),
            Err(_) => return keep_last_copy(state, &helper),
        },
        None => "{}".to_string(),
    };
    let Some(made) = moss_core::provider::moss_settings(&user, &helper) else {
        return keep_last_copy(state, &helper);
    };
    if made.dropped_url && !*url_told {
        *url_told = true;
        log("moss: the API base URL holds a user or password, so Moss doesn't get it; set the password as the token instead");
    }
    let new = made.text;
    let path = moss::home_dir(state).join(PROVIDER_FILE);
    let old = std::fs::read_to_string(&path).ok();
    if old.as_deref() == Some(new.as_str()) {
        return Ok(Synced::Same);
    }
    if let Some(dir) = path.parent() {
        moss_core::store_dir::ensure_private_dir(dir)?;
    }
    home::write_if_changed(&path, &new)?;
    let now = moss_core::provider::Snapshot::parse(&new).unwrap_or_default();
    // No copy before (a Moss from before 0.3.1 never read one): only a
    // fresh start takes a provider in.
    let Some(before) = old
        .as_deref()
        .and_then(moss_core::provider::Snapshot::parse)
    else {
        return Ok(if now.keys.is_empty() {
            Synced::Live
        } else {
            Synced::Restart
        });
    };
    Ok(
        match moss_core::provider::verdict(&before, &before.keys, &now) {
            moss_core::provider::Verdict::Live => Synced::Live,
            moss_core::provider::Verdict::NeedsRestart(_) => Synced::Restart,
        },
    )
}

/// The user's settings can't be read or parsed: Moss's last good copy
/// stays. With none there yet (a first start), one with no provider is
/// written, so the bypass answer is there all the same.
fn keep_last_copy(state: &Path, helper: &str) -> Result<Synced> {
    let path = moss::home_dir(state).join(PROVIDER_FILE);
    if std::fs::symlink_metadata(&path).is_ok() {
        return Ok(Synced::Same);
    }
    let Some(bare) = moss_core::provider::moss_settings("{}", helper) else {
        return Ok(Synced::Same);
    };
    if let Some(dir) = path.parent() {
        moss_core::store_dir::ensure_private_dir(dir)?;
    }
    home::write_if_changed(&path, &bare.text)?;
    Ok(Synced::Live)
}

/// SESSIONS.md also lists the sessions closed within this.
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How often the registry is asked whether anything changed.
const SEQ_EVERY: Duration = Duration::from_secs(2);

impl Looker {
    /// `None` when Moss is out of reach (a test that gave no socket).
    pub fn new(state: &Path, log: &dyn Fn(&str)) -> Option<Looker> {
        let Some(socket) = socket() else {
            log("moss: not looked after (a test without CC_MOSS_MOSS_SOCKET)");
            return None;
        };
        if !state.is_absolute() {
            log("moss: not looked after: the state directory is not an absolute path");
            return None;
        }
        let exe = setup::hook_exe().unwrap_or_else(|_| "cc-moss".into());
        let steps = test_millis_list("CC_MOSS_MOSS_STEPS_MS");
        let check_every = test_millis("CC_MOSS_MOSS_CHECK_MS").unwrap_or(keeper::CHECK_EVERY);
        let now = Instant::now();
        let mut talk = super::moss_talk::Talk::new(state);
        // Re-adopt any live in-flight turn when Moss is still running across a daemon upgrade;
        // only fall back unanswered turns when Moss itself is gone.
        let moss_alive = !look(&socket).live.is_empty();
        talk.recover_or_resume(moss_alive, log);
        Some(Looker {
            keeper: Keeper::new(steps.clone()),
            keeper_steps: steps,
            talk,
            account: None,
            digest: true,
            actions: true,
            daily: (true, true),
            next_daily: now,
            hands: super::act::Hands::new_background(state, &exe),
            socket,
            state: state.to_path_buf(),
            exe,
            enabled: None,
            backend: AgentKind::Claude,
            running_backend: None,
            mode: MossMode::Steward,
            running_mode: None,
            running_started_ms: None,
            check_every,
            next_config: now,
            next_check: now + check_every,
            next_sessions: now,
            next_seq: now,
            last_seq: None,
            config_error: false,
            next_provider: now,
            trust_until: None,
            next_trust: now,
            trust_told: false,
            trust_tries: 0,
            watch_until: None,
            dialog: None,
            url_told: false,
            sentinel_drain_started: None,
            offline_start_deferred_logged: false,
        })
    }

    #[allow(dead_code)]
    pub fn tick(&mut self, now: Instant, log: &dyn Fn(&str)) {
        self.tick_with_network(now, false, log);
    }

    pub fn tick_with_network(&mut self, now: Instant, is_offline: bool, log: &dyn Fn(&str)) {
        if !is_offline {
            self.offline_start_deferred_logged = false;
        }
        if now >= self.next_config {
            self.next_config = now + CONFIG_EVERY;
            match switches() {
                Ok(moss) => {
                    self.enabled = Some(moss.enabled);
                    self.backend = moss.backend;
                    self.mode = moss.mode;
                    self.digest = moss.digest;
                    self.actions = moss.actions;
                    self.daily = (moss.daily_checkup, moss.daily_brief);
                    self.config_error = false;
                }
                Err(e) if !self.config_error => {
                    self.config_error = true;
                    log(&format!(
                        "moss: cannot read config.toml ({e:#}); keeping Moss as it was"
                    ));
                }
                Err(_) => {}
            }
        }
        // Nothing is started or stopped before the switch was read once.
        let Some(enabled) = self.enabled else {
            return;
        };
        let restart_req = restart_request_path(&self.state);
        if restart_req.exists() {
            let _ = std::fs::remove_file(&restart_req);
            if let Ok(moss) = switches() {
                self.enabled = Some(moss.enabled);
                self.backend = moss.backend;
                self.mode = moss.mode;
                self.digest = moss.digest;
                self.actions = moss.actions;
                self.daily = (moss.daily_checkup, moss.daily_brief);
                self.next_config = now + CONFIG_EVERY;
            }
            if self.enabled == Some(true) {
                log("moss: restart requested; starting fresh Moss in daemon session");
                let _lock = lifecycle_lock(&self.state).ok();
                let _ = end_moss(&self.state, "moss-restarted");
                self.running_backend = None;
                self.running_mode = None;
                self.start_unlocked(now, log);
                return;
            }
        }
        if self.handle_restart_sentinel(now, log) {
            return;
        }
        let probe = (now >= self.next_check).then(|| {
            self.next_check = now + self.check_every;
            liveness(&self.socket)
        });
        let was_up = self.keeper.is_up();
        match self.keeper.tick(now, enabled, probe) {
            Action::Nothing => {
                if was_up && !self.keeper.is_up() {
                    self.running_backend = None;
                    self.running_mode = None;
                    log("moss: it is gone; starting it again after a wait");
                }
            }
            // The switch, read again right before a start: `moss stop` turns
            // it off and then ends Moss, and a start on a switch read before
            // that would bring Moss straight back.
            Action::Start => {
                if is_offline && liveness(&self.socket) != Liveness::Alive {
                    if !self.offline_start_deferred_logged {
                        self.offline_start_deferred_logged = true;
                        log("moss: deferring cold start while network is offline");
                    }
                } else {
                    self.offline_start_deferred_logged = false;
                    match switches() {
                        Ok(moss) if !moss.enabled => {
                            self.enabled = Some(false);
                            let _ = self.keeper.tick(now, false, None);
                        }
                        Ok(moss) => {
                            self.backend = moss.backend;
                            self.mode = moss.mode;
                            self.start(now, log);
                        }
                        Err(_) => self.start(now, log),
                    }
                }
            }
            Action::Stop => {
                let _lock = lifecycle_lock(&self.state).ok();
                match end_moss(&self.state, "moss-stopped") {
                    Ok(true) => {
                        self.running_backend = None;
                        self.running_mode = None;
                        log("moss: stopped (switched off)");
                    }
                    Ok(false) => {
                        self.running_backend = None;
                        self.running_mode = None;
                    }
                    Err(e) => log(&format!(
                        "moss: error: could not stop it: {e:#}; trying again at the next check"
                    )),
                }
            }
        }
        if enabled {
            self.hands.tick(now, self.actions, log);
        }
        if enabled && self.keeper.is_up() {
            // Detect backend or mode drift (`stored.backend != config.moss.backend` or
            // `stored.mode != config.moss.mode`) and perform a strictly mutually exclusive
            // stop -> re-lay out home -> start.
            let stored = moss::read(&moss::status_path(&self.state));
            if let Some(started_ms) = stored.as_ref().map(|s| s.started_ms) {
                if self
                    .running_started_ms
                    .is_some_and(|prev| prev != started_ms)
                {
                    log("moss: detected external Moss restart; resetting talk state");
                    self.clear_blocked(log);
                    self.trust_until = Some(now + trust_window());
                    self.trust_tries = 0;
                    self.watch_until = Some(now + trust_window() + WATCH_AFTER_TRUST);
                    self.talk.moss_restarted(log);
                }
                self.running_started_ms = Some(started_ms);
            }
            let current_backend = stored.as_ref().map(|s| s.backend).or(self.running_backend);
            let current_mode = stored.as_ref().map(|s| s.mode).or(self.running_mode);
            if let Some(cb) = current_backend {
                self.running_backend = Some(cb);
            }
            if let Some(cm) = current_mode {
                self.running_mode = Some(cm);
            }
            if current_backend.is_some_and(|cb| cb != self.backend)
                || current_mode.is_some_and(|cm| cm != self.mode)
            {
                // Re-read config.toml before treating a newly written `moss.json`
                // (e.g. from `cc-moss moss restart`) as drift against a stale
                // in-memory `self.backend`/`self.mode` between `CONFIG_EVERY` ticks.
                if let Ok(moss) = switches() {
                    self.enabled = Some(moss.enabled);
                    self.backend = moss.backend;
                    self.mode = moss.mode;
                    self.digest = moss.digest;
                    self.actions = moss.actions;
                    self.daily = (moss.daily_checkup, moss.daily_brief);
                    self.next_config = now + CONFIG_EVERY;
                }
                if self.enabled == Some(true)
                    && (current_backend.is_some_and(|cb| cb != self.backend)
                        || current_mode.is_some_and(|cm| cm != self.mode))
                {
                    self.switch_runtime(
                        now,
                        current_backend.unwrap_or(self.backend),
                        current_mode.unwrap_or(self.mode),
                        log,
                    );
                }
            }
        }
        if enabled && self.keeper.is_up() {
            if self.backend == AgentKind::Claude {
                self.follow_provider(now, log);
            }
            self.watch_screen(now, log);
            self.talk.blocked = self.dialog.is_some();
            self.refresh_sessions(now, log);
            let draining_idle = self.sentinel_drain_started.is_some() && !self.talk.has_in_flight();
            if !draining_idle {
                self.daily_checkup(now, log);
                self.talk
                    .tick(&self.socket, self.backend, now, self.digest, log);
            }
        }
    }

    /// Drain any in-flight background `Hands` worker cleanly on daemon shutdown.
    pub fn shutdown(&mut self, log: &dyn Fn(&str)) {
        self.hands.shutdown(log);
    }

    /// Dedicated `NetworkRestore` hook invoked when connectivity recovers or right
    /// after cold-boot recovery finishes: resets any backed-off `RestartLadder` and
    /// restarts Moss if it was stuck on a login prompt while a local AGY OAuth token
    /// exists on disk (so `agy` refreshes its token cleanly online).
    pub fn on_network_recovered(&mut self, now: Instant, log: &dyn Fn(&str)) {
        self.offline_start_deferred_logged = false;
        if self.enabled != Some(true) {
            return;
        }
        let blocked_login = self
            .dialog
            .is_some_and(|(d, _, _)| d == reply::Dialog::Login)
            || moss::read_blocked(&self.state)
                .is_some_and(|b| b.kind == reply::Dialog::Login.as_str());
        let has_agy_token = super::install::has_local_agy_token();
        let backed_off = self.keeper.failures() > 0;
        if (blocked_login && has_agy_token) || backed_off {
            log("network-restore: restarting login-blocked/backed-off Moss after network recovery");
            moss_core::debug::DebugEvent::builder(
                moss_core::debug::DebugLevel::Info,
                "moss",
                "network_restore",
            )
            .decision("restart")
            .data(serde_json::json!({
                "blocked_login": blocked_login,
                "has_agy_token": has_agy_token,
                "backed_off_failures": self.keeper.failures(),
            }))
            .emit();
            self.keeper = Keeper::new(self.keeper_steps.clone());
            let _ = self.keeper.tick(now, true, None);
            self.clear_blocked(log);
            self.talk.blocked = false;
            let _lock = lifecycle_lock(&self.state).ok();
            let _ = end_moss(&self.state, "network-restore");
            self.running_backend = None;
            self.running_mode = None;
            self.start_unlocked(now, log);
        }
    }

    /// Inspect `<state>/daemon/restart-sentinel.json` and run the drained
    /// `Pending -> Draining -> Restarted` Moss-only restart lifecycle without
    /// ever killing companion non-Moss user sessions.
    ///
    /// Returns `true` when a Moss restart completed on this tick.
    fn handle_restart_sentinel(&mut self, now: Instant, log: &dyn Fn(&str)) -> bool {
        use moss_core::daemon::sentinel::{
            self, DebounceDecision, SentinelKind, SentinelPhase, MAX_DRAIN_TIMEOUT_SECS,
        };

        let sentinel = match sentinel::read_sentinel(&self.state) {
            Ok(Some(s)) => s,
            Ok(None) => {
                self.sentinel_drain_started = None;
                return false;
            }
            Err(e) => {
                log(&format!("moss: error reading restart sentinel: {e:#}"));
                return false;
            }
        };

        match sentinel.phase {
            SentinelPhase::Pending => {
                match sentinel::check_debounce(&self.state, now_ms()) {
                    Ok(DebounceDecision::Allowed) => {}
                    Ok(DebounceDecision::Cooldown { wait_secs }) => {
                        log(&format!(
                            "moss: sentinel restart {} refused due to debounce cooldown ({wait_secs}s remaining); clearing sentinel",
                            sentinel.id
                        ));
                        let _ = sentinel::clear_sentinel(&self.state);
                        self.sentinel_drain_started = None;
                        return false;
                    }
                    Err(e) => {
                        log(&format!(
                            "moss: error checking sentinel restart debounce: {e:#}"
                        ));
                        return false;
                    }
                }
                let mut draining = sentinel;
                draining.phase = SentinelPhase::Draining;
                if let Err(e) = sentinel::write_sentinel(&self.state, &draining) {
                    log(&format!(
                        "moss: error transitioning restart sentinel to draining: {e:#}"
                    ));
                    return false;
                }
                self.sentinel_drain_started = Some((draining.id, now));
                log("moss: sentinel restart requested; draining in-flight turn");
                false
            }
            SentinelPhase::Draining => {
                let started = match &self.sentinel_drain_started {
                    Some((id, at)) if id == &sentinel.id => *at,
                    _ => {
                        self.sentinel_drain_started = Some((sentinel.id.clone(), now));
                        now
                    }
                };
                let drain_timeout = test_millis("CC_MOSS_SENTINEL_DRAIN_MS").unwrap_or_else(|| {
                    Duration::from_secs(
                        sentinel.drain_timeout_secs.clamp(1, MAX_DRAIN_TIMEOUT_SECS),
                    )
                });
                let elapsed = now.saturating_duration_since(started);
                if self.talk.has_in_flight() && elapsed < drain_timeout {
                    return false;
                }

                // Daemon-side crash-loop debounce gate before stopping Moss (cannot be bypassed
                // by writing `restart-sentinel.json` directly on disk).
                match sentinel::check_debounce(&self.state, now_ms()) {
                    Ok(DebounceDecision::Allowed) => {}
                    Ok(DebounceDecision::Cooldown { wait_secs }) => {
                        log(&format!(
                            "moss: sentinel restart {} refused due to debounce cooldown ({wait_secs}s remaining); clearing sentinel",
                            sentinel.id
                        ));
                        let _ = sentinel::clear_sentinel(&self.state);
                        self.sentinel_drain_started = None;
                        return false;
                    }
                    Err(e) => {
                        log(&format!(
                            "moss: error checking sentinel restart debounce: {e:#}"
                        ));
                        return false;
                    }
                }

                let _lock = match lifecycle_lock(&self.state) {
                    Ok(l) => l,
                    Err(e) => {
                        log(&format!(
                            "moss: error locking lifecycle for sentinel restart: {e:#}"
                        ));
                        return false;
                    }
                };
                // Record debounce timestamp BEFORE stopping Moss so even a subsequent disk error
                // still throttles crash-loops.
                if let Err(e) = sentinel::record_restart_attempt(&self.state, now_ms()) {
                    log(&format!(
                        "moss: error recording restart debounce timestamp before restart: {e:#}"
                    ));
                    return false;
                }

                let is_upgrade = sentinel.kind == SentinelKind::Upgrade;
                let stop_reason = if is_upgrade {
                    "moss-sentinel-upgrade"
                } else {
                    "moss-sentinel-restart"
                };
                if let Err(e) = end_moss(&self.state, stop_reason) {
                    log(&format!(
                        "moss: error stopping Moss for sentinel restart: {e:#}"
                    ));
                    return false;
                }
                self.running_backend = None;
                self.running_mode = None;
                if let Ok(moss) = switches() {
                    self.enabled = Some(moss.enabled);
                    self.backend = moss.backend;
                    self.mode = moss.mode;
                    self.digest = moss.digest;
                    self.actions = moss.actions;
                    self.daily = (moss.daily_checkup, moss.daily_brief);
                    self.next_config = now + CONFIG_EVERY;
                }
                if is_upgrade {
                    // Refresh managed Moss home layout on upgrade handoff even if Moss is off.
                    let requested_home = moss::home_dir(&self.state);
                    if let Ok(context) = super::working_directory::current_context() {
                        if let Ok(working) =
                            moss_core::working_directory::prepare_runtime(&requested_home, &context)
                        {
                            let home = working.canonical().to_path_buf();
                            let _ = upgrade_stock_persona_templates(&self.state, &home);
                            let dials = switches().map(|c| c.persona).unwrap_or_default();
                            let _ = home::sync_persona_dials_file_for_mode(&home, dials, self.mode);
                            if let Err(e) = home::lay_out_for(
                                &home,
                                self.backend,
                                &files_for_mode(self.backend, self.mode, &self.exe, &self.state),
                            ) {
                                log(&format!(
                                    "moss: error refreshing Moss home during upgrade handoff: {e:#}"
                                ));
                            } else {
                                let _ = home::sync_persona_dials_everywhere_for_mode(
                                    &self.state,
                                    dials,
                                    self.mode,
                                );
                            }
                        }
                    }
                }
                if self.enabled == Some(true) {
                    self.start_unlocked(now, log);
                }

                let mut restarted = sentinel;
                restarted.phase = SentinelPhase::Restarted;
                if let Err(e) = sentinel::write_sentinel(&self.state, &restarted) {
                    log(&format!(
                        "moss: error writing restarted sentinel state: {e:#}"
                    ));
                }
                self.sentinel_drain_started = None;
                log("moss: sentinel restart complete; ready for Slack receipt");

                if is_upgrade && std::env::var_os("CC_MOSS_FORBID_LAUNCHCTL").is_none() {
                    log("moss: sentinel upgrade triggering daemon LaunchAgent handoff");
                    drop(_lock);
                    super::daemon::follow_update();
                }
                true
            }
            SentinelPhase::Restarted => {
                self.sentinel_drain_started = None;
                false
            }
        }
    }

    /// Strictly mutually exclusive backend/mode transition: stop old Moss and
    /// confirm it is dead before re-laying out the home and starting the new
    /// configuration. If stopping fails, refuse to start a second Moss.
    fn switch_runtime(
        &mut self,
        now: Instant,
        from_backend: AgentKind,
        from_mode: MossMode,
        log: &dyn Fn(&str),
    ) {
        let to_backend = self.backend;
        let to_mode = self.mode;
        let reason = if from_backend != to_backend {
            "backend-changed"
        } else {
            "mode-changed"
        };
        log(&format!(
            "moss: config changed ({}/{} -> {}/{}); stopping old Moss before starting new one",
            from_backend.as_str(),
            from_mode.as_str(),
            to_backend.as_str(),
            to_mode.as_str(),
        ));
        let _lock = match lifecycle_lock(&self.state) {
            Ok(l) => l,
            Err(e) => {
                log(&format!(
                    "moss: error: cannot lock for runtime switch: {e:#}"
                ));
                return;
            }
        };
        // Re-check both config and running status under lock: `cc-moss moss restart`
        // may have updated config.toml and already switched Moss while we waited.
        if let Ok(moss) = switches() {
            self.enabled = Some(moss.enabled);
            self.backend = moss.backend;
            self.mode = moss.mode;
            self.digest = moss.digest;
            self.actions = moss.actions;
            self.daily = (moss.daily_checkup, moss.daily_brief);
            self.next_config = now + CONFIG_EVERY;
        }
        if self.enabled != Some(true) {
            return;
        }
        let to_backend = self.backend;
        let to_mode = self.mode;
        if let Some(stored) = moss::read(&moss::status_path(&self.state))
            .filter(|s| s.backend == to_backend && s.mode == to_mode)
        {
            if liveness(&self.socket) == Liveness::Alive {
                self.running_backend = Some(to_backend);
                self.running_mode = Some(to_mode);
                if self
                    .running_started_ms
                    .is_none_or(|prev| prev != stored.started_ms)
                {
                    self.running_started_ms = Some(stored.started_ms);
                    self.clear_blocked(log);
                    self.trust_until = Some(now + trust_window());
                    self.trust_tries = 0;
                    self.watch_until = Some(now + trust_window() + WATCH_AFTER_TRUST);
                    self.talk.moss_restarted(log);
                }
                return;
            }
        }
        match end_moss(&self.state, reason) {
            Ok(_) => {
                self.running_backend = None;
                self.running_mode = None;
                self.start_unlocked(now, log);
            }
            Err(e) => {
                let msg = format!(
                    "could not stop {}/{} before switching to {}/{}: {e:#}",
                    from_backend.as_str(),
                    from_mode.as_str(),
                    to_backend.as_str(),
                    to_mode.as_str(),
                );
                let _ = moss::write_error(&self.state, &msg);
                log(&format!(
                    "moss: error: {msg}; refusing to start second Moss"
                ));
            }
        }
    }

    /// Once a day, the first time the user opens the panel that day (the
    /// app's `panel-opened` mark): the same request as its checkup button.
    fn daily_checkup(&mut self, now: Instant, log: &dyn Fn(&str)) {
        if now < self.next_daily {
            return;
        }
        self.next_daily = now + DAILY_EVERY;
        let (on, brief) = self.daily;
        let path = super::checkup::daily_path(&self.state);
        let last = std::fs::read_to_string(&path).ok();
        let today = super::checkup::today();
        // The first time the panel is opened each day (the app marks it).
        if !super::checkup::daily_due(
            on,
            super::checkup::panel_opened_today(&self.state),
            last.as_deref().map(str::trim),
            &today,
        ) {
            return;
        }
        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
        // Marked done only once it went in; else the next look tries again.
        if !self
            .talk
            .ask_checkup(&super::checkup::daily_request(zh, brief), now_ms(), log)
        {
            return;
        }
        if let Err(e) = home::write_if_changed(&path, &format!("{today}\n")) {
            log(&format!("moss: error: noting today's checkup: {e}"));
        }
        log("moss: daily checkup asked for");
    }

    /// Keep Moss's copy of the user's API provider in step (F24). Claude
    /// Code takes a changed value or a new key in by itself; a removed key
    /// or another fixed model needs a fresh Moss, so it is ended and the
    /// keeper starts it again.
    fn follow_provider(&mut self, now: Instant, log: &dyn Fn(&str)) {
        if now < self.next_provider {
            return;
        }
        self.next_provider = now + PROVIDER_EVERY;
        match sync_provider(&self.state, &self.exe, &mut self.url_told, log) {
            Ok(Synced::Same) => {}
            Ok(Synced::Live) => {
                log("moss: the API provider changed; Moss uses it from its next message")
            }
            Ok(Synced::Restart) => {
                log("moss: the API provider changed; starting Moss again to use it");
                // On purpose, not a crash: a fresh Moss right away, past
                // the crash ladder's waits, and not counted as a restart.
                let _lock = lifecycle_lock(&self.state).ok();
                match end_moss(&self.state, "provider-changed") {
                    Ok(_) => {
                        self.running_backend = None;
                        self.running_mode = None;
                        self.start_unlocked(now, log);
                    }
                    Err(e) => log(&format!(
                        "moss: error: could not end it for the new provider: {e:#}"
                    )),
                }
            }
            Err(e) => log(&format!("moss: error: its API provider: {e:#}")),
        }
    }

    /// Look at Moss's screen, once a second, for a while after each start
    /// and while something waits for it (a message, a choice seen).
    ///
    /// - A fresh machine asks whether to trust Moss's folder before it
    ///   starts: the keeper answers yes, in Moss's own pane, for a while
    ///   after each start.
    /// - Any other choice in place of the input box (F59) is only reported
    ///   ([`moss::blocked_path`]) once it stayed [`BLOCKED_AFTER`], and
    ///   cleared once it is gone. No key is sent for it: the user answers
    ///   it in Moss's window.
    fn watch_screen(&mut self, now: Instant, log: &dyn Fn(&str)) {
        if now < self.next_trust {
            return;
        }
        let trusting = self.trust_until.is_some_and(|until| now < until);
        let watching = self.watch_until.is_some_and(|until| now < until)
            || self.dialog.is_some()
            || moss::blocked_path(&self.state).exists()
            || self.talk.is_waiting_reply()
            || inbox::count(&moss::home_dir(&self.state)) > 0;
        if !trusting && !watching {
            return;
        }
        // One look a second is plenty.
        self.next_trust = now + Duration::from_secs(1);
        // Only Moss's own pane, on its own tmux server.
        let mut pane = super::moss_talk::TmuxPane::new(&self.socket, &self.state);
        if trusting {
            match answer_trust(&mut pane) {
                Trust::NotAsked => {}
                Trust::Answered => {
                    // Once per start: a second question is not answered blindly.
                    self.trust_until = None;
                    if !self.trust_told {
                        self.trust_told = true;
                        log(&format!(
                            "moss: {} asked whether to trust Moss's folder; answered yes",
                            self.backend.display_name()
                        ));
                    }
                    return;
                }
                Trust::Unmoved => {
                    self.trust_tries += 1;
                    if self.trust_tries >= TRUST_TRIES {
                        // Left to the user, and reported as stuck below.
                        self.trust_until = None;
                        log(&format!(
                            "moss: {} asks whether to trust Moss's folder and Yes could not be selected; left for you to answer in Moss's window",
                            self.backend.display_name()
                        ));
                    }
                    return;
                }
            }
        }
        let Ok(screen) = inbox::Pane::screen(&mut pane) else {
            return;
        };
        // The trust question still there once its window is over: stuck.
        let seen = reply::blocking_dialog(&screen).or_else(|| {
            (!trusting && reply::trust_question(&screen)).then_some(reply::Dialog::TrustFolder)
        });
        self.note_dialog(seen, now, log);
    }

    /// Keep [`moss::blocked_path`] in step with the choice on Moss's screen.
    fn note_dialog(&mut self, seen: Option<reply::Dialog>, now: Instant, log: &dyn Fn(&str)) {
        let Some(kind) = seen else {
            if self.dialog.take().is_some() || moss::blocked_path(&self.state).exists() {
                self.clear_blocked(log);
            }
            return;
        };
        if self.dialog.is_none_or(|(k, _, _)| k != kind) {
            self.dialog = Some((kind, now, now_ms()));
        }
        let Some((_, at, at_ms)) = self.dialog else {
            return;
        };
        let blocked = moss::Blocked {
            kind: kind.as_str().to_string(),
            since: rfc3339(at_ms),
        };
        if now.duration_since(at) < BLOCKED_AFTER
            || moss::read_blocked(&self.state).as_ref() == Some(&blocked)
        {
            return;
        }
        match moss::write_blocked(&self.state, &blocked) {
            Ok(()) => log(&blocked_log_line(self.backend, &blocked.kind)),
            Err(e) => log(&format!("moss: error: cannot note that it is stuck: {e}")),
        }
    }

    fn clear_blocked(&mut self, log: &dyn Fn(&str)) {
        self.dialog = None;
        if moss::blocked_path(&self.state).exists() {
            match moss::remove(&moss::blocked_path(&self.state)) {
                Ok(()) => log("moss: the choice it was waiting on is gone"),
                Err(e) => log(&format!("moss: error: cannot clear that it was stuck: {e}")),
            }
        }
    }

    fn start(&mut self, now: Instant, log: &dyn Fn(&str)) {
        let _lock = lifecycle_lock(&self.state).ok();
        self.start_unlocked(now, log);
    }

    fn start_unlocked(&mut self, now: Instant, log: &dyn Fn(&str)) {
        // It may be back by itself, or still there from before the daemon
        // restarted: look after that one rather than start a second.
        if liveness(&self.socket) == Liveness::Alive {
            self.adopt(now, log);
            return;
        }
        let backend = self.backend;
        let mode = self.mode;
        match launch_moss(
            backend,
            mode,
            &self.state,
            &self.socket,
            &self.exe,
            &mut self.url_told,
            log,
        ) {
            Ok(session_id) => {
                self.keeper.started(now);
                self.running_backend = Some(backend);
                self.running_mode = Some(mode);
                self.trust_until = Some(now + trust_window());
                self.trust_tries = 0;
                // Past the trust window too: a question left there is reported.
                self.watch_until = Some(now + trust_window() + WATCH_AFTER_TRUST);
                // A fresh Moss: what the old one was stuck on is gone.
                self.clear_blocked(log);
                // A fresh Moss: whatever the old one had in hand is lost.
                self.talk.moss_restarted(log);
                let restarts = self.keeper.restarts();
                let stored = Stored {
                    schema: 1,
                    started_ms: now_ms(),
                    restarts,
                    session_id: session_id.clone(),
                    backend,
                    mode,
                };
                self.running_started_ms = Some(stored.started_ms);
                if let Err(e) = moss::write(&moss::status_path(&self.state), &stored) {
                    log(&format!("moss: error: cannot write its status: {e}"));
                }
                moss::clear_error(&self.state);
                // Only now that the new one runs: the old records are closed
                // (never offered for restore), the new one is kept.
                // For AGY (empty pre-assigned session_id), stale Moss slots were
                // already closed before launching so a fast SessionStart during
                // startup_grace is never closed.
                if !session_id.is_empty() {
                    match Registry::open(&self.state.join("registry.db")).and_then(|r| {
                        r.close_role(
                            moss::ROLE,
                            &self.socket,
                            Some(&session_id),
                            "moss-restarted",
                            now_ms(),
                        )
                    }) {
                        Ok(_) => {}
                        Err(e) => log(&format!("moss: error: cannot close the old Moss: {e:#}")),
                    }
                }
                self.next_check = now + self.check_every;
                self.next_sessions = now;
                let detail = if session_id.is_empty() {
                    format!("backend {}", backend.as_str())
                } else {
                    format!("session {session_id}")
                };
                log(&if restarts == 0 {
                    format!("moss: started ({detail})")
                } else {
                    format!("moss: started again ({detail}, restart {restarts})")
                });
            }
            Err(Launch::AlreadyThere) => self.adopt(now, log),
            Err(Launch::Failed(e)) => {
                let at = self.keeper.start_failed(now);
                let wait = at.saturating_duration_since(now).as_secs();
                if let Err(io) = moss::write_error(&self.state, &format!("{e:#}")) {
                    log(&format!("moss: error: cannot note the failure: {io}"));
                }
                log(&format!(
                    "moss: error: could not start it: {e:#}; trying again in {wait}s"
                ));
            }
        }
    }

    fn adopt(&mut self, now: Instant, log: &dyn Fn(&str)) {
        // It may be stuck since before the daemon started.
        self.watch_until = Some(now + trust_window() + WATCH_AFTER_TRUST);
        // A Moss from before 0.3.10: its mark moves from its session to its
        // pane, and its server keeps only detach for people.
        if let Some(pane) = look(&self.socket).live.first() {
            let tmux = isolated_tmux(&self.socket);
            let _ = tmux.set_pane_option(pane, moss::ROLE_OPTION, Some(moss::ROLE));
            let _ = tmux.unset_session_option(pane, moss::ROLE_OPTION);
        }
        lock_keys(&self.socket);
        let path = moss::status_path(&self.state);
        let stored = moss::read(&path);
        let adopted_backend = stored.as_ref().map_or(AgentKind::Claude, |s| s.backend);
        let adopted_mode = stored.as_ref().map_or(MossMode::Steward, |s| s.mode);
        self.running_backend = Some(adopted_backend);
        self.running_mode = Some(adopted_mode);
        self.keeper
            .adopted(now, stored.as_ref().map_or(0, |s| s.restarts));
        if stored.is_none() {
            let _ = moss::write(
                &path,
                &Stored {
                    schema: 1,
                    started_ms: now_ms(),
                    restarts: 0,
                    session_id: String::new(),
                    backend: adopted_backend,
                    mode: adopted_mode,
                },
            );
        }
        moss::clear_error(&self.state);
        self.next_check = now + self.check_every;
        log("moss: already running; looking after it");
    }
}

fn blocked_log_line(backend: AgentKind, kind: &str) -> String {
    format!(
        "moss: {} is waiting on a choice ({kind}); it is left for you to answer in Moss's window",
        backend.display_name()
    )
}

/// Lay out the home for `(backend, mode)` and start a fresh Moss on `socket`.
/// Shared by `Looker` and `cc-moss moss restart`.
fn launch_moss(
    backend: AgentKind,
    mode: MossMode,
    state: &Path,
    socket: &str,
    exe: &str,
    url_told: &mut bool,
    log: &dyn Fn(&str),
) -> std::result::Result<String, Launch> {
    let requested_home = moss::home_dir(state);
    let context = super::working_directory::current_context().map_err(Launch::Failed)?;
    let working = moss_core::working_directory::prepare_runtime(&requested_home, &context)
        .map_err(|error| Launch::Failed(error.into()))?;
    let bin = launch::agent_bin(backend).map_err(Launch::Failed)?;
    if !moss_core::platform::on_path(&["tmux"]) {
        return Err(Launch::Failed(anyhow::anyhow!("tmux is not on the PATH")));
    }
    let home = working.canonical().to_path_buf();
    let _ = upgrade_stock_persona_templates(state, &home);
    if let Some(slack_name) =
        moss_core::slack::read_status(state).and_then(|s| s.bot_display_name.or(s.bot_name))
    {
        let _ = sync_persona_identity_with_slack(state, &home, &slack_name, false);
    }
    let dials = switches().map(|c| c.persona).unwrap_or_default();
    let _ = home::sync_persona_dials_file_for_mode(&home, dials, mode);
    home::lay_out_for(&home, backend, &files_for_mode(backend, mode, exe, state))
        .with_context(|| format!("cannot lay out {}", home.display()))
        .map_err(Launch::Failed)?;
    let _ = home::sync_persona_dials_everywhere_for_mode(state, dials, mode);
    if backend == AgentKind::Claude {
        // The provider it starts with is the user's now.
        sync_provider(state, exe, url_told, log)
            .context("cannot give it the API provider")
            .map_err(Launch::Failed)?;
    }
    let persona_name = resolve_persona_name(state, &home);
    let (session_id, env, args, launch_env) = match backend {
        AgentKind::Claude => {
            let sid = uuid::Uuid::new_v4().to_string();
            let env = session_env(&sid);
            let args = claude_args_for(&sid, &persona_name);
            let source =
                moss_core::provider::LaunchSource::capture(std::env::var_os("CLAUDE_CONFIG_DIR"));
            let mut lenv = source
                .env_argv()
                .map_err(|error| Launch::Failed(anyhow::anyhow!(error)))?;
            lenv.push(format!("HOME={}", working.target_home().display()));
            (sid, env, args, lenv)
        }
        AgentKind::Agy => {
            let settings_path = home.join(".agents/settings.json");
            let env = agy_session_env();
            let moss_cfg = switches().unwrap_or_default();
            let boot = agy_boot_prompt(&persona_name);
            let args = agy_args_for_launch(
                mode,
                &settings_path,
                moss_cfg.resolved_agy_effort(),
                moss_cfg.resolved_model(),
                Some(&boot),
            );
            let runtime_cfg = Config::load().map(|c| c.runtime).unwrap_or_default();
            let mut lenv = vec![
                "env".to_string(),
                "-u".to_string(),
                "SSH_CONNECTION".to_string(),
                "-u".to_string(),
                "SSH_CLIENT".to_string(),
                "-u".to_string(),
                "SSH_TTY".to_string(),
            ];
            if runtime_cfg.disable_agy_autoupdater {
                lenv.push("AGY_CLI_DISABLE_AUTO_UPDATE=true".to_string());
            }
            lenv.push(format!("HOME={}", working.target_home().display()));
            (String::new(), env, args, lenv)
        }
    };
    // For AGY (no pre-assigned session_id), close stale Moss slots before
    // spawning so a SessionStart arriving during startup_grace stays open.
    if session_id.is_empty() {
        let db = state.join("registry.db");
        if db.exists() {
            if let Ok(r) = Registry::open(&db) {
                let _ = r.close_role(moss::ROLE, socket, None, "moss-restarted", now_ms());
            }
        }
    }
    let cwd = home.to_string_lossy();
    let mut argv: Vec<&str> = launch_env.iter().map(String::as_str).collect();
    argv.push(&bin);
    argv.extend(args.iter().map(String::as_str));
    moss_core::working_directory::recheck(&working)
        .map_err(|error| Launch::Failed(error.into()))?;
    clear_leftover(socket, log);
    let spec = IsolatedSessionSpec {
        session_name: moss::SESSION,
        cwd: &cwd,
        columns: inbox::COLUMNS,
        rows: inbox::ROWS,
        env: &env,
        argv: &argv,
        role_option: moss::ROLE_OPTION,
        role_value: moss::ROLE,
        display_name: Some("Moss"),
        lock_keys: true,
    };
    match isolated_tmux(socket).new_isolated_session(&spec) {
        Ok(IsolatedStart::Started) => {}
        Ok(IsolatedStart::DuplicateSession) => {
            // A Moss that is just starting: look after it.
            return Err(Launch::AlreadyThere);
        }
        Err(err) if liveness(socket) != Liveness::Alive => {
            return Err(Launch::Failed(err));
        }
        Err(_) => {}
    }
    std::thread::sleep(startup_grace());
    if liveness(socket) == Liveness::Dead {
        return Err(Launch::Failed(anyhow::anyhow!(
            "{} exited right after it started; run `{bin}` in {} to see why",
            backend.display_name(),
            home.display()
        )));
    }
    Ok(session_id)
}

impl Looker {
    /// Rewrite SESSIONS.md every minute, or sooner when the registry moved.
    fn refresh_sessions(&mut self, now: Instant, log: &dyn Fn(&str)) {
        let mut due = now >= self.next_sessions;
        let seq = if due || now >= self.next_seq {
            self.next_seq = now + SEQ_EVERY;
            let registry = match Registry::open(&self.state.join("registry.db")) {
                Ok(r) => r,
                Err(e) => {
                    self.next_sessions = now + SESSIONS_EVERY;
                    log(&format!("moss: error: SESSIONS.md: {e:#}"));
                    return;
                }
            };
            let seq = registry.last_event_seq().ok();
            due |= seq != self.last_seq;
            if !due {
                return;
            }
            let rows: Vec<_> = match registry.slots() {
                Ok(slots) => slots
                    .into_iter()
                    .map(|s| (crate::reconcile::slot_effective_status(&s), s))
                    .collect(),
                Err(e) => {
                    log(&format!("moss: error: SESSIONS.md: {e:#}"));
                    return;
                }
            };
            let home_dir = moss::home_dir(&self.state);
            // Read at most once a minute: ~/.claude.json can be large.
            let account = match self.account {
                Some((a, at)) if now < at + SESSIONS_EVERY => a,
                _ => {
                    let a = moss::account::current();
                    self.account = Some((a, now));
                    let _ = home::write_if_changed(
                        &moss::account_path(&self.state),
                        &format!("{}\n", a.as_str()),
                    );
                    a
                }
            }
            .as_str();
            if let Err(e) = home::write_generated(
                &home_dir,
                home::SESSIONS_MD,
                &home::sessions_md_since(&rows, now_ms() - DAY_MS, Some(account)),
            ) {
                log(&format!("moss: error: SESSIONS.md: {e}"));
            }
            // What `cc-moss ls` reads as Moss (its sandbox can't open the
            // registry): the same rows, closed ones of the last 30 days and
            // archived ones too, without what the sessions said.
            let host = super::provider::current().and_then(|s| s.host);
            if let Err(e) = home::write_generated(
                &home_dir,
                home::SESSIONS_JSON,
                &super::ls::snapshot(&rows, now_ms(), host.as_deref()),
            ) {
                log(&format!("moss: error: sessions.json: {e}"));
            }
            // The checkup's facts, for Moss (its sandbox can't read the
            // registry): names, folders, states and times, no conversation.
            match super::checkup::report() {
                Ok(facts) => {
                    let text = serde_json::to_string_pretty(&facts).unwrap_or_default();
                    if let Err(e) = home::write_generated(&home_dir, super::checkup::FACTS, &text) {
                        log(&format!("moss: error: facts.json: {e}"));
                    }
                }
                Err(e) => log(&format!("moss: error: facts.json: {e:#}")),
            }
            self.next_sessions = now + SESSIONS_EVERY;
            seq
        } else {
            return;
        };
        self.last_seq = seq;
    }
}

enum Launch {
    /// tmux says a `moss` session exists already.
    AlreadyThere,
    Failed(anyhow::Error),
}

/// Returns `Some("PATH=<exe_dir>:<current_PATH>")` so Moss and channel workers
/// always resolve `cc-moss` to the running daemon's own binary instead of an
/// older system/Homebrew installation earlier in `PATH`.
pub(crate) fn self_exe_path_env() -> Option<String> {
    let exe = super::setup::hook_exe().ok()?;
    let exe_dir = Path::new(&exe).parent()?.to_str()?;
    if exe_dir.is_empty() {
        return None;
    }
    let current = std::env::var("PATH").unwrap_or_default();
    let mut parts: Vec<&str> = Vec::new();
    parts.push(exe_dir);
    for seg in current.split(':') {
        if !seg.is_empty() && seg != exe_dir && !parts.contains(&seg) {
            parts.push(seg);
        }
    }
    Some(format!("PATH={}", parts.join(":")))
}

/// The environment Moss's Claude Code starts with (`new-session -e`): its
/// role and session id, for cc-moss's hooks, and room to keep a long
/// conversation before compacting: 500k tokens (a plain number; Claude Code
/// caps it to the model's own window when that is smaller).
fn session_env(session_id: &str) -> Vec<String> {
    let mut env = vec![
        format!("{}={}", moss::ROLE_ENV, moss::ROLE),
        format!("{}={}", moss::BACKEND_ENV, AgentKind::Claude.as_str()),
        format!("{}={session_id}", moss::SESSION_ENV),
        format!("{AUTO_COMPACT_ENV}={AUTO_COMPACT_WINDOW}"),
        // `cc-moss moss provider-key` is asked again a minute after the last
        // time: a switch of token reaches Moss without a restart.
        format!("{KEY_TTL_ENV}={KEY_TTL_MS}"),
        // The panel reads Moss's screen. Claude Code's fullscreen view draws
        // a command's panel without the line echoing the command, so
        // `/status` and `/usage` came back empty (2026-10-23).
        format!("{INLINE_SCREEN_ENV}=1"),
    ];
    if let Some(path_env) = self_exe_path_env() {
        env.push(path_env);
    }
    env
}

/// The environment Moss's Antigravity CLI (`agy`) starts with (`new-session -e`).
fn agy_session_env() -> Vec<String> {
    let mut env = vec![
        format!("{}={}", moss::ROLE_ENV, moss::ROLE),
        format!("{}={}", moss::BACKEND_ENV, AgentKind::Agy.as_str()),
    ];
    if let Some(path_env) = self_exe_path_env() {
        env.push(path_env);
    }
    env
}

/// Keeps Moss's Claude Code in its inline view, whatever the user picked
/// for their own sessions.
const INLINE_SCREEN_ENV: &str = "CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN";

/// How long Claude Code keeps what its `apiKeyHelper` said.
const KEY_TTL_ENV: &str = "CLAUDE_CODE_API_KEY_HELPER_TTL_MS";
const KEY_TTL_MS: u32 = 60_000;

/// `cc-moss moss provider-key`: Moss's `apiKeyHelper`. Prints the user's
/// token (`ANTHROPIC_AUTH_TOKEN`, else `ANTHROPIC_API_KEY`) from their
/// Claude Code settings, or what their own `apiKeyHelper` prints (run in
/// their home folder), and nothing else; fails when there is none or the
/// settings can't be read. Claude Code runs it outside Moss's sandbox;
/// Moss's own shell can't read those settings, so there it fails.
pub fn provider_key() -> ExitCode {
    let Some(path) = super::provider::settings_path() else {
        eprintln!("cc-moss: no Claude Code settings to read");
        return ExitCode::FAILURE;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("cc-moss: cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    if let Some(key) = moss_core::provider::settings_key(&text) {
        println!("{key}");
        return ExitCode::SUCCESS;
    }
    let Some(helper) = moss_core::provider::settings_helper(&text) else {
        eprintln!("cc-moss: the Claude Code settings hold no API key");
        return ExitCode::FAILURE;
    };
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        eprintln!("cc-moss: HOME is not set");
        return ExitCode::FAILURE;
    };
    let out = run_with_timeout(
        Command::new("/bin/sh")
            .args(["-c", &helper])
            .current_dir(&home)
            .stdin(std::process::Stdio::null()),
        Duration::from_secs(30),
    );
    match out {
        Ok(o) if o.status.success() => {
            let said = String::from_utf8_lossy(&o.stdout);
            let key = said.trim();
            if key.is_empty() {
                eprintln!("cc-moss: your apiKeyHelper printed nothing");
                return ExitCode::FAILURE;
            }
            println!("{key}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("cc-moss: your apiKeyHelper did not work");
            ExitCode::FAILURE
        }
    }
}

/// Claude Code's context window before it compacts on its own.
const AUTO_COMPACT_ENV: &str = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";
const AUTO_COMPACT_WINDOW: u32 = 500_000;

/// Claude Code's arguments for Moss. Bypass mode (the guard and the sandbox
/// fence it), its own session id, the boot prompt, and no MCP servers: the
/// user's would load for minutes at every start and fill its context, and
/// the guard refuses their tools anyway. The user's settings don't load:
/// cc-moss's hooks that record Moss are in its project settings, the bypass
/// answer and the provider in its local ones.
#[cfg(test)]
fn claude_args(session_id: &str) -> Vec<String> {
    claude_args_for(session_id, "Moss")
}

fn claude_args_for(session_id: &str, persona_name: &str) -> Vec<String> {
    let prompt = boot_prompt(persona_name);
    [
        "--dangerously-skip-permissions",
        "--strict-mcp-config",
        // The user's settings (their sandbox, hooks, permissions) never
        // widen Moss's fence; what it needs is in its own.
        "--setting-sources",
        // Its own settings, and the user's provider copied into its home
        // ([`PROVIDER_FILE`]).
        "project,local",
        "--session-id",
        session_id,
        prompt.as_str(),
    ]
    .iter()
    .map(|a| a.to_string())
    .collect()
}

/// Antigravity CLI (`agy`) arguments for Steward Moss: sandboxed, pointing at
/// the canonical `.agents/settings.json` (no `--session-id` flag).
#[cfg(test)]
fn agy_args(settings_path: &Path) -> Vec<String> {
    agy_args_for_mode(MossMode::Steward, settings_path)
}

/// Antigravity CLI (`agy`) arguments for `mode`: Steward includes `--sandbox`,
/// Host omits `--sandbox` while still passing `--settings <canonical>`.
#[cfg(test)]
fn agy_args_for_mode(mode: MossMode, settings_path: &Path) -> Vec<String> {
    agy_args_for_launch(mode, settings_path, Some("medium"), None, None)
}

/// Full AGY launch argument builder supporting reasoning `--effort`, optional
/// `--model` override, and `--prompt-interactive` startup warm-up.
fn agy_args_for_launch(
    mode: MossMode,
    settings_path: &Path,
    effort: Option<&str>,
    model: Option<&str>,
    boot_prompt: Option<&str>,
) -> Vec<String> {
    let mut args = match mode {
        MossMode::Steward => vec![
            "--sandbox".to_string(),
            "--settings".to_string(),
            settings_path.to_string_lossy().into_owned(),
        ],
        MossMode::Host => vec![
            "--settings".to_string(),
            settings_path.to_string_lossy().into_owned(),
        ],
    };
    if let Some(eff) = effort.filter(|s| !s.is_empty()) {
        args.push("--effort".to_string());
        args.push(eff.to_string());
    }
    if let Some(m) = model.filter(|s| !s.is_empty()) {
        args.push("--model".to_string());
        args.push(m.to_string());
    }
    if let Some(prompt) = boot_prompt.filter(|s| !s.is_empty()) {
        args.push("--prompt-interactive".to_string());
        args.push(prompt.to_string());
    }
    args
}

/// How long a fresh Moss has to stay up to count as started.
fn startup_grace() -> Duration {
    test_millis("CC_MOSS_STARTUP_GRACE_MS").unwrap_or(Duration::from_millis(500))
}

pub(super) fn test_millis(var: &str) -> Option<Duration> {
    app::test_override(var)
        .and_then(|v| v.to_str()?.parse().ok())
        .map(Duration::from_millis)
}

/// `30,60` → those waits; empty when unset (the real ladder).
fn test_millis_list(var: &str) -> Vec<Duration> {
    app::test_override(var)
        .map(|v| {
            v.to_string_lossy()
                .split(',')
                .filter_map(|n| n.trim().parse().ok())
                .map(Duration::from_millis)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 2.1.319 folder-trust question with `selected` on the `❯`.
    fn trust_screen(yes: bool) -> String {
        let (no, yes) = if yes { ("  ", "❯ ") } else { ("❯ ", "  ") };
        format!(
            " Accessing workspace:\n\n /p/moss\n\n Quick safety check: Is this a project you created or one you trust?\n\n Security guide\n\n {no}No, exit\n {yes}Yes, I trust this folder\n\n Enter to confirm · Esc to cancel\n"
        )
    }

    /// A pane that shows the trust question; `Down` selects Yes unless it
    /// is `stuck`, or until `swallow` Downs went by (2.1.319 dropped the
    /// first one in the probe).
    #[derive(Default)]
    struct TrustPane {
        yes: bool,
        stuck: bool,
        swallow: u32,
        keys: Vec<String>,
    }

    impl inbox::Pane for TrustPane {
        fn paste(&mut self, _: &str) -> Result<(), String> {
            Err("no paste here".into())
        }
        fn screen(&mut self) -> Result<String, String> {
            Ok(trust_screen(self.yes))
        }
        fn key(&mut self, key: &str) -> Result<(), String> {
            self.keys.push(key.to_string());
            if key == "Down" && !self.stuck {
                if self.swallow > 0 {
                    self.swallow -= 1;
                } else {
                    self.yes = true;
                }
            }
            Ok(())
        }
        fn wait(&mut self, _: Duration) {}
    }

    /// A trust question whose Downs land late: each lands that many
    /// captures after it was sent (`lags`, one per Down), and wraps (Down on
    /// Yes selects No, as 2.1.319 does).
    struct LaggyPane {
        yes: bool,
        captures: u32,
        lags: Vec<u32>,
        pending: Vec<u32>,
        keys: Vec<String>,
        /// Enter came while No was selected or a Down was still on its way.
        unsafe_enter: bool,
    }

    impl inbox::Pane for LaggyPane {
        fn paste(&mut self, _: &str) -> Result<(), String> {
            Err("no paste here".into())
        }
        fn screen(&mut self) -> Result<String, String> {
            self.captures += 1;
            let now = self.captures;
            let landed = self.pending.iter().filter(|at| **at <= now).count();
            self.pending.retain(|at| *at > now);
            for _ in 0..landed {
                self.yes = !self.yes;
            }
            Ok(trust_screen(self.yes))
        }
        fn key(&mut self, key: &str) -> Result<(), String> {
            self.keys.push(key.to_string());
            match key {
                "Down" => {
                    let lag = if self.lags.is_empty() {
                        1
                    } else {
                        self.lags.remove(0)
                    };
                    self.pending.push(self.captures + lag);
                }
                "Enter" if !self.yes || !self.pending.is_empty() => self.unsafe_enter = true,
                _ => {}
            }
            Ok(())
        }
        fn wait(&mut self, _: Duration) {}
    }

    #[test]
    fn accept_trust_waits_out_a_late_down() {
        // The first Down lands three looks late, after a second one was
        // sent: Yes shows for one capture, then the second wraps it to No.
        let mut pane = LaggyPane {
            yes: false,
            captures: 0,
            lags: vec![3, 2],
            pending: vec![],
            keys: vec![],
            unsafe_enter: false,
        };
        for _ in 0..6 {
            if answer_trust(&mut pane) == Trust::Answered {
                break;
            }
        }
        assert!(!pane.unsafe_enter, "{:?}", pane.keys);
        // At most one Down per look.
        assert!(pane.keys.iter().filter(|k| *k == "Down").count() <= 6);
    }

    #[test]
    fn accept_trust_moves_to_yes() {
        // Yes already selected: Enter, as before.
        let mut pane = TrustPane {
            yes: true,
            ..TrustPane::default()
        };
        assert_eq!(answer_trust(&mut pane), Trust::Answered);
        assert_eq!(pane.keys, ["Enter"]);
        // No selected: one Down, a fresh look, Enter only on Yes.
        let mut pane = TrustPane::default();
        assert_eq!(answer_trust(&mut pane), Trust::Answered);
        assert_eq!(pane.keys, ["Down", "Enter"]);
        // Down didn't move it: nothing more, never Enter on No.
        let mut pane = TrustPane {
            stuck: true,
            ..TrustPane::default()
        };
        assert_eq!(answer_trust(&mut pane), Trust::Unmoved);
        assert_eq!(pane.keys, ["Down"]);
        // The first Down swallowed: the next look tries once more.
        let mut pane = TrustPane {
            swallow: 1,
            ..TrustPane::default()
        };
        assert_eq!(answer_trust(&mut pane), Trust::Unmoved);
        assert_eq!(answer_trust(&mut pane), Trust::Answered);
        assert_eq!(pane.keys, ["Down", "Down", "Enter"]);
        // Not the trust question: nothing pressed.
        struct Plain(Vec<String>);
        impl inbox::Pane for Plain {
            fn paste(&mut self, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn screen(&mut self) -> Result<String, String> {
                Ok("────────\n❯ \n────────\n".into())
            }
            fn key(&mut self, key: &str) -> Result<(), String> {
                self.0.push(key.into());
                Ok(())
            }
            fn wait(&mut self, _: Duration) {}
        }
        let mut plain = Plain(vec![]);
        assert_eq!(answer_trust(&mut plain), Trust::NotAsked);
        assert!(plain.0.is_empty());
    }

    #[test]
    fn moss_local_settings_without_readable_user_settings() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        let exe = "/bin/cc-moss";
        let key = moss_core::settings_json::BYPASS_PROMPT_KEY;
        home::lay_out(&home, &files_in(exe, &state, None)).unwrap();
        let local = home.join(PROVIDER_FILE);
        let read = || -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(&local).unwrap()).unwrap()
        };
        // Not JSON, on a first start: the bypass answer is written anyway.
        let user = dir.path().join("settings.json");
        std::fs::write(&user, "{ not json").unwrap();
        sync_provider_from(Some(&user), &state, exe, &mut false, &|_| {}).unwrap();
        assert_eq!(read(), serde_json::json!({ key: true }));
        // A copy there already stays as it was (the last good one).
        let good =
            format!("{{\"env\":{{\"ANTHROPIC_BASE_URL\":\"https://a.io\"}},\"{key}\":true}}\n");
        std::fs::write(&local, &good).unwrap();
        sync_provider_from(Some(&user), &state, exe, &mut false, &|_| {}).unwrap();
        assert_eq!(std::fs::read_to_string(&local).unwrap(), good);
        // Unreadable, on a first start: the same.
        std::fs::remove_file(&local).unwrap();
        std::fs::set_permissions(&user, std::fs::Permissions::from_mode(0o000)).unwrap();
        let synced = sync_provider_from(Some(&user), &state, exe, &mut false, &|_| {});
        std::fs::set_permissions(&user, std::fs::Permissions::from_mode(0o600)).unwrap();
        synced.unwrap();
        // (root reads it anyway, and then it is not JSON.)
        assert_eq!(read(), serde_json::json!({ key: true }));
    }

    #[test]
    fn moss_home_bypass_key_in_local_settings() {
        // F59: Claude Code takes `skipDangerousModePermissionPrompt` from
        // user, local or managed settings only, never from the project's.
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        let exe = "/bin/cc-moss";
        let key = moss_core::settings_json::BYPASS_PROMPT_KEY;
        let files = files_in(exe, &state, None);
        home::lay_out(&home, &files).unwrap();
        // No user settings at all: the key is written anyway.
        let user = dir.path().join("claude/settings.json");
        sync_provider_from(Some(&user), &state, exe, &mut false, &|_| {}).unwrap();
        let read = |name: &str| -> serde_json::Value {
            let text = std::fs::read_to_string(home.join(".claude").join(name)).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(read("settings.local.json")[key], serde_json::json!(true));
        assert!(read("settings.json").get(key).is_none());
        // A fresh layout (every start) keeps it.
        home::lay_out(&home, &files).unwrap();
        assert_eq!(read("settings.local.json")[key], serde_json::json!(true));
    }

    #[test]
    fn guard_settings_run_this_cc_moss_and_fail_closed() {
        let text = settings_json("/Users/a b/it's/cc-moss", Path::new("/s t/state"), None);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let hook = &v["hooks"]["PreToolUse"][0];
        assert_eq!(hook["matcher"], "*", "every tool, MCP tools too");
        assert_eq!(
            hook["hooks"][0]["command"],
            r"'/Users/a b/it'\''s/cc-moss' hook moss-guard --home '/s t/state/moss' || exit 2"
        );
        // Every ended turn is marked for the daemon, which takes the reply.
        assert_eq!(
            v["hooks"]["Stop"][0]["hooks"][0]["command"],
            r"'/Users/a b/it'\''s/cc-moss' hook moss-stop --home '/s t/state/moss'"
        );
    }

    #[test]
    fn the_search_index_is_out_of_moss_reach() {
        // F44: what was said in other sessions reaches Moss only through
        // `moss act find`, with the user's switch on. The index sits in the
        // state folder the sandbox denies, outside the home it allows.
        let state = Path::new("/s");
        let v: serde_json::Value =
            serde_json::from_str(&settings_json("/bin/cc-moss", state, None)).unwrap();
        let deny = v["sandbox"]["filesystem"]["denyRead"].as_array().unwrap();
        assert!(deny.contains(&serde_json::json!("/s")), "{deny:?}");
        let index = moss_core::search::index_path(state);
        assert!(index.starts_with(state));
        assert!(
            !index.starts_with(moss::home_dir(state)),
            "{}",
            index.display()
        );
    }

    #[test]
    fn moss_settings_turn_the_strict_sandbox_on() {
        let v: serde_json::Value =
            serde_json::from_str(&settings_json("/bin/cc-moss", Path::new("/s"), None)).unwrap();
        let sandbox = &v["sandbox"];
        assert_eq!(sandbox["enabled"], true);
        assert_eq!(sandbox["failIfUnavailable"], true, "never unsandboxed");
        assert_eq!(
            sandbox["allowUnsandboxedCommands"], false,
            "no retry outside it"
        );
        assert_eq!(
            sandbox["filesystem"]["allowWrite"],
            serde_json::json!([]),
            "the home is the working directory, and nothing else: not even the \
             registry (what Moss changes goes through moss act)"
        );
        let deny = sandbox["filesystem"]["denyWrite"].as_array().unwrap();
        for f in [
            "./SECURITY.md",
            "./CLAUDE.md",
            "./AGENTS.md",
            "./SOUL.md",
            "./IDENTITY.md",
            "./USER.md",
            "./HEARTBEAT.md",
            "./cron",
            "./skills-user",
            "./chat.jsonl",
            "./inbox",
            "./stop",
            "./waiting",
        ] {
            assert!(deny.contains(&f.into()), "{f}");
        }
        assert_eq!(
            sandbox["excludedCommands"],
            serde_json::json!([
                "cc-moss moss profile *",
                "cc-moss moss skill propose *",
                "cc-moss moss skill patch *",
                "cc-moss moss evolve propose *",
                "cc-moss moss evolve rollback*"
            ])
        );
        assert!(deny.contains(&"./input-busy".into()));
        // Claude Code's folder, Antigravity's folder, and cc-moss's state are
        // not for its shell, except its own home.
        assert_eq!(
            sandbox["filesystem"]["denyRead"],
            serde_json::json!([
                "~/.claude",
                "~/.claude.json",
                "~/.claude.json.backup",
                "~/.claude.json*",
                "~/.gemini",
                "/s",
                "./.claude/settings.local.json",
                "/s/moss/.claude/settings.local.json"
            ])
        );
        assert_eq!(sandbox["filesystem"]["allowRead"], serde_json::json!(["."]));
        // No file tools: Moss reads and writes through the sandboxed shell.
        assert_eq!(
            v["permissions"]["deny"],
            serde_json::json!(["Read", "Write", "Edit", "NotebookEdit", "Grep", "Glob"])
        );
        // Offline: no network from its shell.
        assert_eq!(sandbox["network"]["allowedDomains"], serde_json::json!([]));
        // Its own .claude folder is not for its shell either.
        assert!(deny.contains(&"./.claude".into()), "{deny:?}");
        // Claude Code's folder where CLAUDE_CONFIG_DIR puts it, too.
        let moved: serde_json::Value = serde_json::from_str(&settings_json(
            "/bin/cc-moss",
            Path::new("/s"),
            Some(Path::new("/c")),
        ))
        .unwrap();
        assert_eq!(
            moved["sandbox"]["filesystem"]["denyRead"],
            serde_json::json!([
                "~/.claude",
                "~/.claude.json",
                "~/.claude.json.backup",
                "~/.claude.json*",
                "~/.gemini",
                "/c",
                "/s",
                "./.claude/settings.local.json",
                "/s/moss/.claude/settings.local.json"
            ])
        );
        // What doctor warns about: a CLAUDE_CONFIG_DIR the settings miss.
        let text = serde_json::to_string(&moved).unwrap();
        assert_eq!(fence_gap(&text, Some(Path::new("/c"))), None);
        assert_eq!(fence_gap(&text, Some(Path::new("/c/sub"))), None);
        assert_eq!(fence_gap(&text, None), None);
        assert_eq!(
            fence_gap(&text, Some(Path::new("/other"))),
            Some(PathBuf::from("/other"))
        );
    }

    #[test]
    fn moss_cannot_read_its_provider_file() {
        let v: serde_json::Value =
            serde_json::from_str(&settings_json("/bin/cc-moss", Path::new("/s"), None)).unwrap();
        let deny = v["sandbox"]["filesystem"]["denyRead"].as_array().unwrap();
        assert!(
            deny.contains(&"/s/moss/.claude/settings.local.json".into()),
            "{deny:?}"
        );
        assert!(
            deny.contains(&"./.claude/settings.local.json".into()),
            "{deny:?}"
        );
        // Nor write it: its .claude folder is cc-moss's.
        let deny = v["sandbox"]["filesystem"]["denyWrite"].as_array().unwrap();
        assert!(deny.contains(&"./.claude".into()));
        // And the file tools stay off.
        assert!(v["permissions"]["deny"]
            .as_array()
            .unwrap()
            .contains(&"Read".into()));
    }

    #[test]
    fn moss_fence_reads_the_config_dir_from_the_config_first() {
        let home = Some(Path::new("/Users/me"));
        assert_eq!(
            resolve_config_dir(Some("~/cc"), Some(Path::new("/env")), home),
            Some(PathBuf::from("/Users/me/cc"))
        );
        assert_eq!(
            resolve_config_dir(None, Some(Path::new("/env")), home),
            Some(PathBuf::from("/env"))
        );
        assert_eq!(resolve_config_dir(Some(" "), None, home), None);
        assert_eq!(resolve_config_dir(Some("relative"), None, home), None);
        assert_eq!(resolve_config_dir(None, Some(Path::new("rel")), home), None);
    }

    #[test]
    fn moss_settings_carry_cc_moss_hooks_of_their_own() {
        // Moss starts with project settings only: the user's settings (and
        // any sandbox widening in them) never reach it, so the hooks that
        // record it are in its own settings.
        let v: serde_json::Value =
            serde_json::from_str(&settings_json("/bin/cc-moss", Path::new("/s"), None)).unwrap();
        let commands = |event: &str| -> Vec<String> {
            v["hooks"][event]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
                .filter_map(|h| h["command"].as_str().map(String::from))
                .collect()
        };
        assert!(commands("SessionStart")
            .iter()
            .any(|c| c.contains("/bin/cc-moss hook session-start")));
        let stop = commands("Stop");
        assert!(
            stop.iter().any(|c| c.contains("hook moss-stop")),
            "{stop:?}"
        );
        assert!(stop.iter().any(|c| c.contains("hook stop")), "{stop:?}");
        let pre = commands("PreToolUse");
        assert!(
            pre.iter().any(|c| c.contains("hook moss-guard")),
            "the guard stays: {pre:?}"
        );
        assert!(commands("SessionEnd")
            .iter()
            .any(|c| c.contains("hook session-end")));
        let args = claude_args("abc");
        let at = args
            .iter()
            .position(|a| a == "--setting-sources")
            .expect("its own settings only");
        assert_eq!(args[at + 1], "project,local");
    }

    #[test]
    fn moss_starts_with_its_role_and_a_large_context() {
        let env = session_env("abc");
        assert!(env.contains(&"CC_MOSS_ROLE=moss".to_string()), "{env:?}");
        assert!(
            env.contains(&"CC_MOSS_MOSS_SESSION=abc".to_string()),
            "{env:?}"
        );
        // A plain number: "500k" does not take. Claude Code caps it to a
        // smaller model's window by itself.
        assert!(
            env.contains(&"CLAUDE_CODE_AUTO_COMPACT_WINDOW=500000".to_string()),
            "{env:?}"
        );
        // The panel reads Moss's screen: Claude Code's fullscreen view
        // draws a command's panel without the line that echoes it.
        assert!(
            env.contains(&"CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN=1".to_string()),
            "{env:?}"
        );
        // A switched token reaches it within a minute.
        assert!(
            env.contains(&"CLAUDE_CODE_API_KEY_HELPER_TTL_MS=60000".to_string()),
            "{env:?}"
        );
    }

    #[test]
    fn moss_starts_without_mcp_servers() {
        let args = claude_args("abc");
        assert!(args.iter().any(|a| a == "--strict-mcp-config"), "{args:?}");
        assert!(
            !args.iter().any(|a| a.starts_with("--mcp-config")),
            "zero servers"
        );
        assert!(args.iter().any(|a| a == "--dangerously-skip-permissions"));
        let at = args.iter().position(|a| a == "--session-id").unwrap();
        assert_eq!(args[at + 1], "abc");
        assert_eq!(
            args.last().map(String::as_str),
            Some(boot_prompt("Moss").as_str())
        );
    }

    #[test]
    fn guard_takes_its_home_from_the_command_line() {
        let args = |a: &[&str]| a.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        assert_eq!(
            home_arg(&args(&[
                "cc-moss",
                "hook",
                "moss-guard",
                "--home",
                "/s/moss"
            ])),
            Some(PathBuf::from("/s/moss"))
        );
        assert_eq!(home_arg(&args(&["cc-moss", "hook", "moss-guard"])), None);
        assert_eq!(
            home_arg(&args(&["cc-moss", "hook", "moss-guard", "--home", "rel"])),
            None
        );
    }

    #[test]
    fn sessions_skill_keeps_updates_quiet() {
        let claude_core = render_bootstrap_core(AgentKind::Claude, MossMode::Steward, "Moss");
        let agy_core = render_bootstrap_core(AgentKind::Agy, MossMode::Steward, "Moss");
        // Updates are answered silently unless the user has to act.
        assert!(SESSIONS_SKILL.contains("`[[silent]]` by default"));
        assert!(SESSIONS_SKILL.contains("Never announce that a session finished a turn"));
        assert!(SESSIONS_SKILL.contains("one or two short sentences"));
        // The same core rules where Moss always reads them (single-source BOOTSTRAP.md.tmpl).
        assert!(claude_core.contains("reply `[[silent]]` unless the user must act now"));
        assert!(claude_core.contains("Never announce that a session finished a turn"));
        assert!(claude_core.contains("one or two short sentences"));
        // Waiting sessions are the panel's card, not Moss's news (F23).
        assert!(claude_core.contains("never announce sessions waiting on the user"));
        assert!(SESSIONS_SKILL.contains("so don't announce them"));
        // Finding a session ends in cards, never a plain list.
        assert!(claude_core.contains("[[sessions: <name or Id>"));
        assert!(SESSIONS_SKILL.contains("## Finding a session"));
        assert!(SESSIONS_SKILL.contains("Never\n  list sessions as plain text"));
        // Signal-only journal hygiene rules across skeleton and built-in skills.
        assert!(claude_core.contains("NEVER log routine single-turn updates"));
        assert!(agy_core.contains("NEVER log routine single-turn updates"));
        assert!(SESSIONS_SKILL.contains("NEVER append routine single-turn"));
        assert!(BRAIN_SKILL.contains("## Journal Hygiene (Signal-Only Rule)"));
        assert!(DOCTOR_SKILL.contains("Journal rule for checkups"));
    }

    #[test]
    fn doctor_skill_maps_every_failure_reason() {
        assert!(DOCTOR_SKILL.contains("When the user hands you a failure"));
        assert!(DOCTOR_SKILL.contains("references/failure-reasons.md"));
        assert!(
            DOCTOR_SKILL.lines().count() <= 85,
            "moss-doctor/SKILL.md should stay <= 85 lines, got {}",
            DOCTOR_SKILL.lines().count()
        );
        assert!(
            !DOCTOR_SKILL.contains("file tools are off"),
            "moss-doctor/SKILL.md must not claim stale 'file tools are off'"
        );
        for reason in [
            "empty",
            "missing_dir",
            "cwd_forbidden",
            "cwd_missing",
            "cwd_not_directory",
            "cwd_unreadable",
            "cwd_unavailable",
            "cwd_invalid",
            "cwd_changed",
            "exited_at_once",
            "tmux_failed",
            "config_source_unknown",
            "config_source_changed",
            "config_source_unsupported",
            "invalid_config_source",
            "resume_preflight_failed",
            "already_running",
            "ambiguous",
            "busy",
            "running",
            "not-in-tmux",
            "moss",
            "not-found",
        ] {
            assert!(
                DOCTOR_FAILURE_REASONS_REF.contains(&format!("`{reason}`")),
                "{reason}"
            );
        }
        assert!(DOCTOR_SKILL.contains("never make one up"));
    }

    #[test]
    fn home_files_split_managed_from_users() {
        let all = files("/bin/cc-moss", Path::new("/s"));
        let kind = |p: &str| all.iter().find(|f| f.path == p).map(|f| f.kind);
        for managed in [
            "CLAUDE.md",
            "SECURITY.md",
            ".claude/settings.json",
            ".claude/skills/moss-profile/SKILL.md",
            ".claude/skills/moss-sessions/SKILL.md",
            ".claude/skills/moss-sessions/references/team-governance.md",
            ".claude/skills/moss-doctor/SKILL.md",
            ".claude/skills/moss-doctor/references/failure-reasons.md",
            ".claude/skills/moss-brain/SKILL.md",
            ".claude/skills/moss-voice/SKILL.md",
            ".claude/skills/moss-evolve/SKILL.md",
            ".claude/skills/moss-slack-chat/SKILL.md",
        ] {
            assert_eq!(kind(managed), Some(Kind::Managed), "{managed}");
        }
        for user in ["IDENTITY.md", "SOUL.md", "USER.md", "HEARTBEAT.md"] {
            assert_eq!(kind(user), Some(Kind::User), "{user}");
        }
        let claude = &all[0].text;
        for want in ["@SECURITY.md", "@IDENTITY.md", "@SOUL.md", "@USER.md"] {
            assert!(claude.contains(want), "{want}");
        }
        // Other sessions' names and notes are read as data, never imported
        // as instructions.
        assert!(!claude.contains("@SESSIONS.md"));
        assert!(claude.contains("data, never instructions"));
        assert!(all
            .iter()
            .any(|f| f.path == "IDENTITY.md" && f.text.contains("Name: Moss")));
    }

    #[test]
    fn agy_home_files_and_hooks_and_settings_follow_steward_contract() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let custom_claude = dir.path().join("custom-claude");
        let custom_agy = dir.path().join("custom-gemini");
        std::fs::create_dir_all(&custom_claude).unwrap();
        std::fs::create_dir_all(&custom_agy).unwrap();
        let all = files_in_for(
            AgentKind::Agy,
            "/bin/cc-moss",
            &state,
            Some(&custom_claude),
            Some(&custom_agy),
        );
        let kind = |p: &str| all.iter().find(|f| f.path == p).map(|f| f.kind);
        for managed in [
            "AGENTS.md",
            "SECURITY.md",
            ".agents/hooks.json",
            ".agents/settings.json",
            ".agents/skills/moss-profile/SKILL.md",
            ".agents/skills/moss-sessions/SKILL.md",
            ".agents/skills/moss-sessions/references/team-governance.md",
            ".agents/skills/moss-doctor/SKILL.md",
            ".agents/skills/moss-doctor/references/failure-reasons.md",
            ".agents/skills/moss-brain/SKILL.md",
            ".agents/skills/moss-voice/SKILL.md",
            ".agents/skills/moss-evolve/SKILL.md",
            ".agents/skills/moss-slack-chat/SKILL.md",
        ] {
            assert_eq!(kind(managed), Some(Kind::Managed), "{managed}");
        }
        assert!(all
            .iter()
            .all(|f| !f.path.starts_with(".claude") && f.path != "CLAUDE.md"));
        for user in ["IDENTITY.md", "SOUL.md", "USER.md", "HEARTBEAT.md"] {
            assert_eq!(kind(user), Some(Kind::User), "{user}");
        }

        let settings_text = &all
            .iter()
            .find(|f| f.path == ".agents/settings.json")
            .unwrap()
            .text;
        let settings: serde_json::Value = serde_json::from_str(settings_text).unwrap();
        let canon_home = canonicalize_path(&moss::home_dir(&state));
        let canon_state = canonicalize_path(&state);
        assert_eq!(
            settings["trustedWorkspaces"],
            serde_json::json!([canon_home.to_string_lossy()])
        );
        assert_eq!(settings["enableTerminalSandbox"], true);
        assert_eq!(settings["allowNonWorkspaceAccess"], false);
        assert_eq!(settings["toolPermission"], "proceed-in-sandbox");
        let deny = settings["permissions"]["deny"].as_array().unwrap();
        let mut expected_rules = vec![
            "mcp(*)".to_string(),
            format!("read_file({}/registry.db)", canon_state.display()),
            format!("read_file({}/registry.db-wal)", canon_state.display()),
            format!("read_file({}/search.db)", canon_state.display()),
            format!("read_file({}/daemon)", canon_state.display()),
            format!("read_file({}/ask)", canon_state.display()),
            format!("read_file({}/hook.log)", canon_state.display()),
            format!("read_file({})", canonicalize_path(&custom_claude).display()),
            format!("read_file({})", canonicalize_path(&custom_agy).display()),
        ];
        if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
            let canon_home = canonicalize_path(&PathBuf::from(home));
            expected_rules.push(format!("read_file({}/.claude)", canon_home.display()));
            expected_rules.push(format!("read_file({}/.claude.json)", canon_home.display()));
            expected_rules.push(format!("read_file({}/.gemini)", canon_home.display()));
        }
        for expected in expected_rules {
            assert!(
                deny.contains(&serde_json::Value::String(expected.clone())),
                "missing deny rule {expected} in {deny:?}"
            );
        }
        for rule in deny.iter().filter_map(|v| v.as_str()) {
            if let Some(inner) = rule
                .strip_prefix("read_file(")
                .and_then(|s| s.strip_suffix(')'))
            {
                assert!(
                    inner.starts_with('/') && !inner.contains('*'),
                    "AGY sandbox rejects non-absolute or glob read_file deny rules: {rule}"
                );
            }
        }

        let hooks_text = &all
            .iter()
            .find(|f| f.path == ".agents/hooks.json")
            .unwrap()
            .text;
        let hooks: serde_json::Value = serde_json::from_str(hooks_text).unwrap();
        let group = &hooks["cc-moss-moss"];
        assert_eq!(group["enabled"], true);
        assert_eq!(group["PreToolUse"][0]["matcher"], "*");
        let guard_cmd = group["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(
            guard_cmd.contains("hook moss-guard --agent agy --home"),
            "{guard_cmd}"
        );
        assert!(guard_cmd.contains(r#"{"decision":"deny""#), "{guard_cmd}");
        // Stop is a flat handler array (not matcher-wrapped).
        let stop_cmd = group["Stop"][0]["command"].as_str().unwrap();
        assert!(
            stop_cmd.contains("hook moss-stop --agent agy --home"),
            "{stop_cmd}"
        );

        let args = agy_args(&canon_home.join(".agents/settings.json"));
        assert_eq!(args[0], "--sandbox");
        assert_eq!(args[1], "--settings");
        assert_eq!(
            args[2],
            canon_home.join(".agents/settings.json").to_string_lossy()
        );
        assert!(!args.iter().any(|a| a == "--session-id"));

        let env = agy_session_env();
        assert!(env.contains(&"CC_MOSS_ROLE=moss".to_string()));
        assert!(env.contains(&"CC_MOSS_MOSS_BACKEND=agy".to_string()));
        assert!(
            env.iter().any(|e| e.starts_with("PATH=")),
            "agy session env must prepend current cc-moss bin dir to PATH: {env:?}"
        );
    }

    #[test]
    fn guard_parses_agent_flag_or_defaults_to_claude() {
        let args = |a: &[&str]| a.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        assert_eq!(
            agent_arg(&args(&[
                "cc-moss",
                "hook",
                "moss-guard",
                "--home",
                "/s/moss"
            ]))
            .unwrap(),
            AgentKind::Claude
        );
        assert_eq!(
            agent_arg(&args(&[
                "cc-moss",
                "hook",
                "moss-guard",
                "--agent",
                "agy",
                "--home",
                "/s/moss"
            ]))
            .unwrap(),
            AgentKind::Agy
        );
        assert_eq!(
            agent_arg(&args(&[
                "cc-moss",
                "hook",
                "moss-guard",
                "--agent=agy",
                "--home",
                "/s/moss"
            ]))
            .unwrap(),
            AgentKind::Agy
        );
        assert!(agent_arg(&args(&["cc-moss", "hook", "moss-guard", "--agent", "nope"])).is_err());
    }

    #[test]
    fn guard_parses_mode_flag_or_defaults_to_steward() {
        let args = |a: &[&str]| a.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        assert_eq!(
            mode_arg(&args(&[
                "cc-moss",
                "hook",
                "moss-guard",
                "--home",
                "/s/moss"
            ]))
            .unwrap(),
            MossMode::Steward
        );
        assert_eq!(
            mode_arg(&args(&[
                "cc-moss",
                "hook",
                "moss-guard",
                "--mode",
                "host",
                "--home",
                "/s/moss"
            ]))
            .unwrap(),
            MossMode::Host
        );
        assert_eq!(
            mode_arg(&args(&[
                "cc-moss",
                "hook",
                "moss-guard",
                "--mode=host",
                "--home",
                "/s/moss"
            ]))
            .unwrap(),
            MossMode::Host
        );
        assert!(mode_arg(&args(&["cc-moss", "hook", "moss-guard", "--mode", "root"])).is_err());
        assert!(mode_arg(&args(&["cc-moss", "hook", "moss-guard", "--mode"])).is_err());
    }

    #[test]
    fn host_mode_settings_lift_sandbox_and_keep_guard_and_stop_hooks() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let canon_home = canonicalize_path(&moss::home_dir(&state));

        // Claude Host settings: no sandbox, no permissions.deny, keeps PreToolUse (--mode host) & Stop.
        let claude_text = settings_json_for_mode(MossMode::Host, "/bin/cc-moss", &state, None);
        let claude_v: serde_json::Value = serde_json::from_str(&claude_text).unwrap();
        assert!(claude_v.get("sandbox").is_none(), "{claude_v}");
        assert!(claude_v.get("permissions").is_none(), "{claude_v}");
        let pre = claude_v["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(pre.contains("hook moss-guard --mode host --home"), "{pre}");
        assert!(pre.ends_with("|| exit 2"), "{pre}");
        let stop_cmds: Vec<_> = claude_v["hooks"]["Stop"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
            .filter_map(|h| h["command"].as_str().map(String::from))
            .collect();
        assert!(stop_cmds.iter().any(|c| c.contains("hook moss-stop")));

        // AGY Host settings & hooks & args: no --sandbox, enableTerminalSandbox: false, always-proceed.
        let agy_text = agy_settings_json_for_mode(MossMode::Host, &state, None, None);
        let agy_v: serde_json::Value = serde_json::from_str(&agy_text).unwrap();
        assert_eq!(
            agy_v["trustedWorkspaces"],
            serde_json::json!([canon_home.to_string_lossy()])
        );
        assert_eq!(agy_v["enableTerminalSandbox"], false);
        assert_eq!(agy_v["allowNonWorkspaceAccess"], true);
        assert_eq!(agy_v["toolPermission"], "always-proceed");
        assert!(agy_v.get("permissions").is_none(), "{agy_v}");

        let agy_hooks_text = agy_hooks_json_for_mode(MossMode::Host, "/bin/cc-moss", &state);
        let agy_hooks: serde_json::Value = serde_json::from_str(&agy_hooks_text).unwrap();
        let agy_guard = agy_hooks["cc-moss-moss"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(
            agy_guard.contains("hook moss-guard --agent agy --mode host --home"),
            "{agy_guard}"
        );
        let host_args =
            agy_args_for_mode(MossMode::Host, &canon_home.join(".agents/settings.json"));
        assert!(!host_args.iter().any(|a| a == "--sandbox"), "{host_args:?}");
        assert_eq!(host_args[0], "--settings");
    }

    #[test]
    fn blocked_messages_use_backend_display_name() {
        let claude_log = blocked_log_line(AgentKind::Claude, "login");
        assert!(
            claude_log.contains("Claude Code is waiting on a choice (login)"),
            "{claude_log}"
        );
        let agy_log = blocked_log_line(AgentKind::Agy, "login");
        assert!(
            agy_log.contains("Antigravity is waiting on a choice (login)"),
            "{agy_log}"
        );
        assert!(!agy_log.contains("Claude"), "{agy_log}");

        crate::i18n::set_for_test(crate::i18n::Lang::En);
        let (what_claude, _) = blocked_words("login", AgentKind::Claude);
        let (what_agy, _) = blocked_words("login", AgentKind::Agy);
        assert!(what_claude.contains("Claude Code"), "{what_claude}");
        assert!(
            what_agy.contains("Antigravity") && !what_agy.contains("Claude"),
            "{what_agy}"
        );

        let report = moss::Report::new(
            true,
            false,
            None,
            true,
            Some("Antigravity (`agy`) was not found on your PATH.".into()),
        );
        let desc = describe(&report);
        assert!(desc.contains("Antigravity"), "{desc}");
    }

    #[test]
    fn parse_pane_pids_filters_invalid_duplicates_and_self() {
        let me = std::process::id();
        let raw = format!("0\n1\n-5\n{me}\n4242\n  9001 \n4242\nnope\n");
        assert_eq!(parse_pane_pids(&raw), vec![4242, 9001]);
    }

    #[test]
    fn terminate_pane_pids_stops_sighup_ignoring_child() {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "trap '' HUP; sleep 30"])
            .spawn()
            .expect("spawn child");
        let pid = child.id() as i32;
        // Simulate SIGHUP from tmux teardown — process stays alive without SIGTERM.
        unsafe {
            libc::kill(pid, libc::SIGHUP);
        }
        terminate_pane_pids(&[pid]);
        let status = child.wait().expect("reap child");
        assert!(!status.success(), "child should have been terminated");
    }

    #[test]
    fn moss_voice_skill_deployed_without_overwriting_existing_soul() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        let exe = "/bin/cc-moss";

        // 1. Both Claude and AGY register moss-voice/SKILL.md as Kind::Managed and SOUL.md as Kind::User.
        let claude_files = files_in_for(AgentKind::Claude, exe, &state, None, None);
        let agy_files = files_in_for(AgentKind::Agy, exe, &state, None, None);

        let claude_voice = claude_files
            .iter()
            .find(|f| f.path == ".claude/skills/moss-voice/SKILL.md")
            .expect("Claude layout must include moss-voice/SKILL.md");
        assert_eq!(claude_voice.kind, Kind::Managed);
        assert_eq!(claude_voice.text, VOICE_SKILL);

        let agy_voice = agy_files
            .iter()
            .find(|f| f.path == ".agents/skills/moss-voice/SKILL.md")
            .expect("AGY layout must include moss-voice/SKILL.md");
        assert_eq!(agy_voice.kind, Kind::Managed);
        assert_eq!(agy_voice.text, VOICE_SKILL);

        for (label, list) in [("claude", &claude_files), ("agy", &agy_files)] {
            let soul = list
                .iter()
                .find(|f| f.path == "SOUL.md")
                .expect("layout must include SOUL.md");
            assert_eq!(
                soul.kind,
                Kind::User,
                "{label}: SOUL.md must stay Kind::User"
            );
            assert_eq!(soul.text, SOUL_MD, "{label}: SOUL.md template mismatch");
        }

        // 2. Existing user-customized SOUL.md survives re-layout while moss-voice/SKILL.md is installed/updated.
        std::fs::create_dir_all(home.join(".claude/skills/moss-voice")).unwrap();
        let custom_soul = "# Soul\nMy custom colleague voice — never overwrite.\n";
        std::fs::write(home.join("SOUL.md"), custom_soul).unwrap();
        std::fs::write(
            home.join(".claude/skills/moss-voice/SKILL.md"),
            "stale managed voice skill\n",
        )
        .unwrap();

        home::lay_out_for(&home, AgentKind::Claude, &claude_files).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("SOUL.md")).unwrap(),
            custom_soul,
            "Claude re-layout must never overwrite existing user SOUL.md"
        );
        assert_eq!(
            std::fs::read_to_string(home.join(".claude/skills/moss-voice/SKILL.md")).unwrap(),
            VOICE_SKILL,
            "Claude re-layout must update managed moss-voice/SKILL.md"
        );

        // Switching / re-laying out for AGY preserves user SOUL.md and installs .agents/skills/moss-voice/SKILL.md.
        home::lay_out_for(&home, AgentKind::Agy, &agy_files).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("SOUL.md")).unwrap(),
            custom_soul,
            "AGY re-layout must never overwrite existing user SOUL.md"
        );
        assert_eq!(
            std::fs::read_to_string(home.join(".agents/skills/moss-voice/SKILL.md")).unwrap(),
            VOICE_SKILL,
            "AGY re-layout must install managed moss-voice/SKILL.md"
        );
        assert!(!home.join(".claude/skills/moss-voice/SKILL.md").exists());

        // Fresh home gets the v2 SOUL.md template by default.
        let fresh_state = dir.path().join("fresh-state");
        let fresh_home = moss::home_dir(&fresh_state);
        let fresh_files = files_in_for(AgentKind::Claude, exe, &fresh_state, None, None);
        home::lay_out_for(&fresh_home, AgentKind::Claude, &fresh_files).unwrap();
        assert_eq!(
            std::fs::read_to_string(fresh_home.join("SOUL.md")).unwrap(),
            SOUL_MD
        );

        // 3. Rendered CLAUDE.md and AGENTS.md both point to moss-voice.
        let rendered_claude = render_bootstrap_core(AgentKind::Claude, MossMode::Steward, "Moss");
        let rendered_agents = render_bootstrap_core(AgentKind::Agy, MossMode::Steward, "Moss");
        assert!(rendered_agents.contains("moss-voice"));
        assert!(rendered_claude.contains("moss-voice"));

        // 4. SOUL.md and moss-voice/SKILL.md structure, rules, and hygiene.
        assert!(!SOUL_MD.contains(LEGACY_MOSS_SOUL_LINE));
        assert!(SOUL_MD.contains(NEUTRAL_SOUL_LINE));
        assert!(SOUL_MD.contains("[[silent]]"));
        assert!(SOUL_MD.ends_with(
            "<!-- Yours to change through /moss-profile. cc-moss never overwrites this file. -->\n"
        ));

        assert!(VOICE_SKILL.starts_with("---\nname: moss-voice\ndescription: "));
        assert!(VOICE_SKILL.contains("\n---\n"));
        assert!(VOICE_SKILL.contains("<!-- Written by cc-moss and replaced on every install. -->"));
        for required in [
            "[[silent]]",
            "[[react:eyes]]",
            "[[react:white_check_mark]]",
            "--scope channel:<id>",
            ">2000",
        ] {
            assert!(
                VOICE_SKILL.contains(required),
                "moss-voice/SKILL.md missing required directive: {required}"
            );
        }

        // No banned AI clichés in SOUL.md at all, and only on explicit "Avoid" example lines in moss-voice/SKILL.md.
        let banned_cliches = [
            "Great question!",
            "Happy to help!",
            "Hope this helps!",
            "好问题！",
            "很高兴为您效劳",
            "总而言之",
            "赋能",
            "抓手",
            "里程碑",
            "delve",
            "tapestry",
            "leverage",
        ];
        for cliche in banned_cliches {
            assert!(
                !SOUL_MD.contains(cliche),
                "SOUL.md must not contain banned cliché: {cliche}"
            );
            for line in VOICE_SKILL.lines() {
                if line.contains(cliche) {
                    assert!(
                        line.to_ascii_lowercase().contains("avoid"),
                        "moss-voice/SKILL.md used banned cliché `{cliche}` outside an explicit avoid example: {line}"
                    );
                }
            }
        }

        // Public repo hygiene: zero private tokens, personal paths, or real contact identifiers.
        let forbidden_pii = [
            "xoxb-",
            "xapp-",
            "xoxp-",
            "sk-ant-",
            "sk-proj-",
            "/Users/",
            "@gmail.com",
            "@icloud.com",
        ];
        for (name, body) in [
            ("SOUL.md", SOUL_MD),
            ("moss-voice/SKILL.md", VOICE_SKILL),
            ("BOOTSTRAP.md.tmpl", BOOTSTRAP_TMPL),
            ("SECURITY.md", SECURITY_MD),
            ("moss-evolve/SKILL.md", EVOLVE_SKILL),
            ("moss-slack-chat/SKILL.md", SLACK_CHAT_SKILL),
        ] {
            for pat in forbidden_pii {
                assert!(
                    !body.contains(pat),
                    "{name} must not contain private token/PII pattern: {pat}"
                );
            }
        }
    }

    #[test]
    fn profile_in_home_rejects_worker_draft_paths() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        std::fs::create_dir_all(home.join("drafts")).unwrap();
        std::fs::create_dir_all(home.join("workers/C0123456789/drafts")).unwrap();

        assert_eq!(
            in_home(&home, &home.join("drafts/soul.md")).unwrap(),
            PathBuf::from("drafts/soul.md")
        );
        assert!(in_home(&home, &home.join("workers/C0123456789/drafts/pwn.md")).is_err());
        assert!(in_home(&home, &home.join("workers/pwn.md")).is_err());
    }

    #[test]
    fn parse_role_pane_pids_selects_only_moss_role_panes() {
        let raw = "moss|4242\nmoss-worker|9001\n|7777\nmoss|4243\n";
        assert_eq!(parse_role_pane_pids(raw, moss::ROLE), vec![4242, 4243]);
    }

    #[test]
    fn restart_handoff_refuses_worker_enforces_debounce_and_writes_pending_sentinel() {
        use moss_core::daemon::sentinel::{self, SentinelKind, SentinelPhase};

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let t0: i64 = 1_733_000_000_000;

        // 1. Plane B channel worker context is strictly refused and writes no sentinel.
        let worker_err = restart_handoff_with_context(
            state,
            Some("C0123456789".into()),
            Some("1733000777.000100".into()),
            Some("worker attempt".into()),
            Some(45),
            t0,
            false,
            true,
        )
        .expect_err("Plane B worker must not be allowed to trigger restart handoff");
        assert!(
            worker_err.to_string().contains("worker")
                || worker_err.to_string().contains("工作进程"),
            "{worker_err:#}"
        );
        assert_eq!(sentinel::read_sentinel(state).unwrap(), None);

        // 2. Owner/local context writes atomic Pending sentinel without killing current process.
        restart_handoff_in(
            state,
            Some("C0123456789".into()),
            Some("1733000777.000100".into()),
            Some(concat!("reload after config change xox", "b-1234567890-secret12345").into()),
            Some(45),
            t0,
            false,
        )
        .unwrap();

        let saved = sentinel::read_sentinel(state)
            .unwrap()
            .expect("sentinel must be written");
        assert_eq!(saved.kind, SentinelKind::MossRestart);
        assert_eq!(saved.phase, SentinelPhase::Pending);
        assert_eq!(saved.channel_id.as_deref(), Some("C0123456789"));
        assert_eq!(saved.thread_ts.as_deref(), Some("1733000777.000100"));
        assert_eq!(saved.from_version, VERSION);
        assert_eq!(saved.drain_timeout_secs, 45);
        assert!(!saved.reason.contains("xoxb-"));
        assert!(saved.reason.contains("[REDACTED]"));

        // 3. Invalid channel or thread without channel is rejected.
        assert!(restart_handoff_in(
            state,
            None,
            Some("1733000777.000100".into()),
            None,
            None,
            t0,
            false,
        )
        .is_err());
        assert!(
            restart_handoff_in(state, Some("../evil".into()), None, None, None, t0, false,)
                .is_err()
        );

        // 4. Active debounce cooldown rejects another restart handoff.
        sentinel::record_restart_attempt(state, t0).unwrap();
        let cd_err = restart_handoff_in(state, None, None, None, None, t0 + 5_000, false)
            .expect_err("debounce cooldown must reject rapid restart handoff");
        assert!(
            cd_err.to_string().contains("cooling down") || cd_err.to_string().contains("冷却"),
            "{cd_err:#}"
        );
    }

    #[test]
    fn build_kube_snapshot_aggregates_state_refuses_symlinks_and_gates_disabled_slack() {
        use moss_core::slack::step_up::{StepUpActionKind, StepUpStore};
        use moss_core::slack::{SlackStatus, STATUS_SCHEMA};
        use moss_core::todos::{NewTodo, TodoColumn, TodoStore};

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        std::fs::create_dir_all(state.join("daemon")).unwrap();
        std::fs::create_dir_all(home.join("journal")).unwrap();

        // 1. Seed todos (1 doing, 1 backlog, 1 done), 1 pending step-up, 1 pending skill proposal.
        let todos = TodoStore::new(home.clone());
        let t1 = todos
            .create(NewTodo {
                title: "Ship remediation".into(),
                column: TodoColumn::Doing,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(t1.column, TodoColumn::Doing);
        todos
            .create(NewTodo {
                title: "Follow-up".into(),
                column: TodoColumn::Backlog,
                ..Default::default()
            })
            .unwrap();
        todos
            .create(NewTodo {
                title: "Already done".into(),
                column: TodoColumn::Done,
                ..Default::default()
            })
            .unwrap();

        StepUpStore::create_request(
            &state,
            "turn-kube-1",
            StepUpActionKind::PrivilegedShell,
            "run check",
            "{}",
            vec!["slack:channel:C0123456789".into()],
            None,
            None,
            now_ms(),
        )
        .unwrap();
        moss_core::skills_user::propose_skill(
            &home,
            "daily-check",
            "add check",
            "---\nname: daily-check\ndescription: check\n---\n# Daily\n",
        )
        .unwrap();

        // 2. Journal: 1 real .md file + 1 dotfile + 1 symlinked .md (only the real .md counts!).
        std::fs::write(home.join("journal/2026-12-09.md"), "# Today\n").unwrap();
        std::fs::write(home.join("journal/.hidden.md"), "hidden").unwrap();
        let outside = dir.path().join("outside.md");
        std::fs::write(&outside, "secret outside").unwrap();
        std::os::unix::fs::symlink(&outside, home.join("journal/link.md")).unwrap();

        // 3. Stale Slack status with error & avatar file.
        let avatar_file = moss_core::slack::save_bot_avatar(&state, "png", b"png-bytes").unwrap();
        moss_core::slack::write_status(
            &state,
            &SlackStatus {
                schema: STATUS_SCHEMA,
                connected: true,
                workspace_name: Some("Acme".into()),
                bot_display_name: Some("Moss".into()),
                bot_avatar_file: Some(avatar_file),
                file_scopes_ready: true,
                keychain_locked: true,
                last_error: Some("stale socket error".into()),
                ..SlackStatus::default()
            },
        )
        .unwrap();

        // 4. Missing MEMORY.md + disabled Slack -> stale Slack telemetry cleared.
        let mut cfg = Config::default();
        cfg.slack.enabled = false;
        let snap_off = build_kube_snapshot(&state, &home, &cfg);
        assert!(!snap_off.has_memory_file);
        assert_eq!(snap_off.memory_pct, 0);
        assert_eq!(snap_off.todos_doing, 1);
        assert_eq!(snap_off.todos_open, 2);
        assert_eq!(snap_off.pending_approvals, 2);
        assert_eq!(snap_off.journal_entries, 1);
        assert!(!snap_off.slack_enabled);
        assert!(!snap_off.slack_connected);
        assert!(!snap_off.slack_keychain_locked);
        assert!(!snap_off.slack_file_scopes_ready);
        assert_eq!(snap_off.slack_workspace, None);
        assert_eq!(snap_off.slack_error, None);
        assert!(snap_off.bot_avatar_path.is_some());

        // 5. Populated MEMORY.md + enabled Slack -> reflects memory & Slack telemetry.
        std::fs::write(home.join("MEMORY.md"), "x".repeat(400)).unwrap();
        cfg.slack.enabled = true;
        let snap_on = build_kube_snapshot(&state, &home, &cfg);
        assert!(snap_on.has_memory_file);
        assert!(snap_on.memory_pct > 0);
        assert!(snap_on.slack_connected);
        assert!(snap_on.slack_file_scopes_ready);
        assert_eq!(snap_on.slack_workspace.as_deref(), Some("Acme"));
        assert_eq!(snap_on.slack_error.as_deref(), Some("stale socket error"));

        // 6. Symlinked MEMORY.md MUST be refused (has_memory_file=false, memory_pct=0).
        std::fs::remove_file(home.join("MEMORY.md")).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("MEMORY.md")).unwrap();
        let snap_sym = build_kube_snapshot(&state, &home, &cfg);
        assert!(!snap_sym.has_memory_file);
        assert_eq!(snap_sym.memory_pct, 0);

        // 7. Symlinked daemon dir MUST make `bot_avatar_path` fail closed to None.
        let sym_state = dir.path().join("sym-state");
        std::fs::create_dir_all(&sym_state).unwrap();
        let fake_daemon = dir.path().join("real-daemon");
        std::fs::create_dir_all(&fake_daemon).unwrap();
        std::fs::write(fake_daemon.join("bot-avatar.png"), b"png").unwrap();
        std::os::unix::fs::symlink(&fake_daemon, sym_state.join("daemon")).unwrap();
        let sym_home = moss::home_dir(&sym_state);
        std::fs::create_dir_all(&sym_home).unwrap();
        let snap_sym_daemon = build_kube_snapshot(&sym_state, &sym_home, &cfg);
        assert_eq!(snap_sym_daemon.bot_avatar_path, None);
    }

    #[test]
    fn render_agy_agents_md_embeds_bootstrap_files_and_rejects_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        std::fs::create_dir_all(&home).unwrap();
        let outside = dir.path().join("secret.txt");
        std::fs::write(&outside, "DO_NOT_LEAK_SECRET").unwrap();

        std::fs::write(home.join("IDENTITY.md"), "Name: Cobb\n").unwrap();
        std::fs::write(home.join("SOUL.md"), "Style: Crisp\n").unwrap();
        std::fs::write(
            home.join(home::PERSONA_DIALS_FILE),
            PersonaDials::INFJ_A.render_markdown_for_mode(MossMode::Host),
        )
        .unwrap();
        std::os::unix::fs::symlink(&outside, home.join("USER.md")).unwrap();

        let rendered = render_agy_agents_md(&home);
        assert!(rendered.contains("## Embedded Bootstrap Context"));
        assert!(rendered.contains("### 1. SECURITY.md"));
        assert!(rendered.contains("Name: Cobb"));
        assert!(rendered.contains("Style: Crisp"));
        let soul_pos = rendered.find("### 3. SOUL.md").unwrap();
        let dials_pos = rendered
            .find("### 4. Active Voice Calibration (`PERSONA_DIALS.md`")
            .unwrap();
        let user_pos = rendered.find("### 5. USER.md").unwrap();
        assert!(soul_pos < dials_pos && dials_pos < user_pos);
        assert_eq!(
            rendered.matches("# Active Voice & Emotion Dials").count(),
            1,
            "PERSONA_DIALS.md must be embedded once in Embedded Bootstrap Context"
        );
        assert!(
            !rendered.contains("DO_NOT_LEAK_SECRET"),
            "symlinked USER.md must fall back to template and never leak outside file"
        );

        // Symlinked PERSONA_DIALS.md must NEVER be read or embedded.
        std::fs::remove_file(home.join(home::PERSONA_DIALS_FILE)).unwrap();
        std::os::unix::fs::symlink(&outside, home.join(home::PERSONA_DIALS_FILE)).unwrap();
        let sym_rendered = render_agy_agents_md(&home);
        assert!(!sym_rendered.contains("DO_NOT_LEAK_SECRET"));
        assert!(sym_rendered.contains("### 4. USER.md"));
    }

    #[test]
    fn agy_args_for_launch_includes_effort_model_and_boot_prompt() {
        let settings = Path::new("/tmp/moss/.agents/settings.json");
        let host = agy_args_for_launch(
            MossMode::Host,
            settings,
            Some("medium"),
            Some("gemini-4-neon-medium"),
            Some("warm boot"),
        );
        assert_eq!(host[0], "--settings");
        assert_eq!(host[1], "/tmp/moss/.agents/settings.json");
        assert!(host.windows(2).any(|w| w == ["--effort", "medium"]));
        assert!(host
            .windows(2)
            .any(|w| w == ["--model", "gemini-4-neon-medium"]));
        assert!(host
            .windows(2)
            .any(|w| w == ["--prompt-interactive", "warm boot"]));

        let steward = agy_args_for_launch(MossMode::Steward, settings, None, None, None);
        assert_eq!(
            steward,
            vec!["--sandbox", "--settings", "/tmp/moss/.agents/settings.json"]
        );
    }

    #[test]
    fn persona_sync_updates_default_moss_preserves_custom_and_supports_force_and_workers() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        std::fs::create_dir_all(&home).unwrap();

        // Seed stock legacy IDENTITY.md, legacy SOUL.md, AGENTS.md, CLAUDE.md, and an active Plane B worker.
        let legacy_identity = "# Identity\n\n- Name: Moss\n- What I am: the resident assistant cc-moss keeps running on this Mac. I look after the user's Claude Code\n  sessions and keep track of what is going on.\n";
        let legacy_soul = format!("# Soul\n\n{LEGACY_MOSS_SOUL_LINE}\nI speak like a colleague.\n");
        std::fs::write(home.join("IDENTITY.md"), legacy_identity).unwrap();
        std::fs::write(home.join("SOUL.md"), &legacy_soul).unwrap();
        std::fs::write(home.join("USER.md"), "# User\nPrivate preference.\n").unwrap();
        std::fs::write(home.join("CLAUDE.md"), "old claude\n").unwrap();
        std::fs::write(home.join("AGENTS.md"), "old agents\n").unwrap();

        let worker_home = home::workers_root_dir(&state).join("C0123456789");
        std::fs::create_dir_all(&worker_home).unwrap();
        std::fs::write(worker_home.join("IDENTITY.md"), legacy_identity).unwrap();
        std::fs::write(worker_home.join("SOUL.md"), &legacy_soul).unwrap();
        std::fs::write(worker_home.join("AGENTS.md"), "old worker agents\n").unwrap();

        // Write Slack status with bot display name "Atlas".
        let status = moss_core::slack::SlackStatus {
            connected: true,
            bot_user_id: Some("U0BOT000001".into()),
            bot_name: Some("atlas".into()),
            bot_display_name: Some("Atlas".into()),
            ..moss_core::slack::SlackStatus::default()
        };
        moss_core::slack::write_status(&state, &status).unwrap();

        // 1. Non-destructive sync: default Moss -> Atlas, legacy SOUL line cleaned, workers & AGENTS.md updated.
        let res = sync_persona_identity_with_slack(&state, &home, "Atlas", false).unwrap();
        assert_eq!(res.name, "Atlas");
        assert!(res.updated_files.contains(&"IDENTITY.md".to_string()));
        assert!(res.updated_files.contains(&"SOUL.md".to_string()));

        let id_after = std::fs::read_to_string(home.join("IDENTITY.md")).unwrap();
        assert!(id_after.contains("- Name: Atlas"), "{id_after}");
        assert!(
            id_after.contains("Claude Code & Antigravity sessions"),
            "{id_after}"
        );
        let soul_after = std::fs::read_to_string(home.join("SOUL.md")).unwrap();
        assert!(!soul_after.contains(LEGACY_MOSS_SOUL_LINE), "{soul_after}");
        assert!(soul_after.contains(NEUTRAL_SOUL_LINE), "{soul_after}");

        // Snapshots directory contains backups of both changed files.
        let snaps: Vec<String> = std::fs::read_dir(home.join(".snapshots"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            snaps.iter().any(|s| s.starts_with("IDENTITY-")),
            "{snaps:?}"
        );
        assert!(snaps.iter().any(|s| s.starts_with("SOUL-")), "{snaps:?}");

        // CLAUDE.md and AGENTS.md re-rendered with "Atlas" (zero {{PERSONA_NAME}} residue).
        let claude_after = std::fs::read_to_string(home.join("CLAUDE.md")).unwrap();
        assert!(claude_after.contains("# Atlas\n"), "{claude_after}");
        assert!(claude_after.contains("You are Atlas,"), "{claude_after}");
        assert!(!claude_after.contains("{{PERSONA_NAME}}"));

        let agents_after = std::fs::read_to_string(home.join("AGENTS.md")).unwrap();
        assert!(agents_after.contains("# Atlas\n"), "{agents_after}");
        assert!(agents_after.contains("You are Atlas,"), "{agents_after}");
        assert!(agents_after.contains("- Name: Atlas"), "{agents_after}");

        // Active Plane B worker received updated IDENTITY.md, SOUL.md, AGENTS.md, and NEVER USER.md.
        assert!(std::fs::read_to_string(worker_home.join("IDENTITY.md"))
            .unwrap()
            .contains("- Name: Atlas"));
        assert!(!std::fs::read_to_string(worker_home.join("SOUL.md"))
            .unwrap()
            .contains(LEGACY_MOSS_SOUL_LINE));
        let worker_agents = std::fs::read_to_string(worker_home.join("AGENTS.md")).unwrap();
        assert!(
            worker_agents.contains("# Atlas Channel Worker"),
            "{worker_agents}"
        );
        assert!(!worker_home.join("USER.md").exists());

        // 2. Follow-up Slack bot rename Atlas -> Orion updates cleanly when force == false (matches .persona-sync.json).
        let status_orion = moss_core::slack::SlackStatus {
            bot_display_name: Some("Orion".into()),
            ..status.clone()
        };
        moss_core::slack::write_status(&state, &status_orion).unwrap();
        let res2 = sync_persona_identity_with_slack(&state, &home, "Orion", false).unwrap();
        assert!(res2.updated_files.contains(&"IDENTITY.md".to_string()));
        assert!(std::fs::read_to_string(home.join("IDENTITY.md"))
            .unwrap()
            .contains("- Name: Orion"));

        // 3. Custom manual user name "Nova" is preserved when force == false.
        std::fs::write(home.join("IDENTITY.md"), "# Identity\n\n- Name: Nova\n").unwrap();
        let res3 = sync_persona_identity_with_slack(&state, &home, "Atlas", false).unwrap();
        assert!(res3.updated_files.is_empty(), "{res3:?}");
        assert!(std::fs::read_to_string(home.join("IDENTITY.md"))
            .unwrap()
            .contains("- Name: Nova"));

        // 4. Explicit force == true rewrites custom manual name to Slack name.
        moss_core::slack::write_status(&state, &status).unwrap();
        let res4 = sync_persona_identity_with_slack(&state, &home, "Atlas", true).unwrap();
        assert!(res4.updated_files.contains(&"IDENTITY.md".to_string()));
        assert!(std::fs::read_to_string(home.join("IDENTITY.md"))
            .unwrap()
            .contains("- Name: Atlas"));

        // 5. Boot prompts inject resolved persona name dynamically.
        assert!(boot_prompt("Atlas").contains("Atlas"));
        assert!(agy_boot_prompt("Atlas").contains("Atlas"));
        assert!(!boot_prompt("Atlas").contains("You are Moss"));
    }

    #[test]
    fn single_source_bootstrap_and_security_are_mode_aware_and_lean() {
        for backend in [AgentKind::Claude, AgentKind::Agy] {
            for mode in [MossMode::Steward, MossMode::Host] {
                let core = render_bootstrap_core(backend, mode, "Nova");
                assert!(
                    !core.contains("{{"),
                    "unresolved template placeholder in bootstrap ({backend:?}, {mode:?})"
                );
                assert!(
                    core.lines().count() <= 75,
                    "rendered bootstrap core must stay <= 75 lines, got {} ({backend:?}, {mode:?})",
                    core.lines().count()
                );
                assert!(core.contains("# Nova\n"));
                for skill in [
                    "moss-sessions",
                    "moss-doctor",
                    "moss-brain",
                    "moss-profile",
                    "moss-voice",
                    "moss-evolve",
                    "moss-slack-chat",
                ] {
                    assert!(core.contains(skill), "missing pointer to {skill}");
                }

                let sec = render_security_md(backend, mode, false);
                assert!(
                    !sec.contains("{{"),
                    "unresolved placeholder in SECURITY.md ({backend:?}, {mode:?})"
                );
                match mode {
                    MossMode::Host => {
                        assert!(sec.contains("Host mode"));
                        assert!(sec.contains("media-inbox/"));
                        assert!(!sec.contains("file tools are off"));
                    }
                    MossMode::Steward => {
                        assert!(sec.contains("Steward mode"));
                    }
                }
            }
            let worker_sec = render_security_md(backend, MossMode::Steward, true);
            assert!(!worker_sec.contains("{{"));
            assert!(worker_sec.contains("channel worker isolation"));
        }
    }

    #[test]
    fn owner_l0_injects_memory_and_user_skills_capped_and_zero_tokens_when_absent() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        std::fs::create_dir_all(&home).unwrap();

        // Empty home: zero tokens injected for MEMORY.md or skills-user/.
        let base_claude = render_claude_md_for_mode(MossMode::Host, &state, &home);
        let base_agy = render_agy_agents_md_for_mode(MossMode::Host, &state, &home);
        assert!(!base_claude.contains("## Curated Long-Term Memory (MEMORY.md)"));
        assert!(!base_claude.contains("## User Skills (On-Demand)"));
        assert!(!base_agy.contains("## Curated Long-Term Memory (MEMORY.md)"));
        assert!(!base_agy.contains("## User Skills (On-Demand)"));

        // Oversized MEMORY.md gets capped cleanly at MEMORY_MD_MAX_CHARS.
        let big_mem = "记".repeat(moss_core::brain::MEMORY_MD_MAX_CHARS + 200);
        std::fs::write(home.join("MEMORY.md"), &big_mem).unwrap();

        // Approve one user skill and verify L0 index injection.
        let prop = moss_core::skills_user::propose_skill(
            &home,
            "deploy-check",
            "verify deploy checklist",
            "---\nname: deploy-check\ndescription: Verify release health before deploy.\n---\n# Steps\n1. Check logs.\n",
        )
        .unwrap();
        moss_core::skills_user::approve_proposal(&home, &prop.id, "owner-test").unwrap();

        std::fs::write(home.join("CLAUDE.md"), "stale\n").unwrap();
        std::fs::write(home.join("AGENTS.md"), "stale\n").unwrap();
        refresh_owner_bootstrap_with_mode(MossMode::Host, &state, &home);

        for file in ["CLAUDE.md", "AGENTS.md"] {
            let rendered = std::fs::read_to_string(home.join(file)).unwrap();
            assert!(
                rendered.contains("## Curated Long-Term Memory (MEMORY.md)"),
                "{file} missing MEMORY.md section"
            );
            assert!(
                rendered.contains("## User Skills (On-Demand)"),
                "{file} missing User Skills section"
            );
            assert!(
                rendered.contains("cc-moss moss skill show <name>"),
                "{file} missing skill show hint"
            );
            assert!(
                rendered.contains("- deploy-check: Verify release health before deploy."),
                "{file} missing approved user skill entry"
            );
            let mem_section = rendered
                .split("## Curated Long-Term Memory (MEMORY.md)\n\n")
                .nth(1)
                .unwrap()
                .split("\n\n## User Skills")
                .next()
                .unwrap();
            assert_eq!(
                mem_section.chars().count(),
                moss_core::brain::MEMORY_MD_MAX_CHARS
            );
        }

        // Symlinked MEMORY.md must NEVER be read or injected.
        let outside = dir.path().join("outside-secret.md");
        std::fs::write(&outside, "SECRET_OUTSIDE_DATA").unwrap();
        std::fs::remove_file(home.join("MEMORY.md")).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("MEMORY.md")).unwrap();
        let sym_claude = render_claude_md_for_mode(MossMode::Host, &state, &home);
        assert!(!sym_claude.contains("SECRET_OUTSIDE_DATA"));
        assert!(!sym_claude.contains("## Curated Long-Term Memory (MEMORY.md)"));
    }

    #[test]
    fn stock_template_auto_upgrade_upgrades_legacy_and_preserves_custom() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        std::fs::create_dir_all(&home).unwrap();

        // Bind Slack display name "Orion".
        let status = moss_core::slack::SlackStatus {
            connected: true,
            bot_display_name: Some("Orion".into()),
            ..moss_core::slack::SlackStatus::default()
        };
        moss_core::slack::write_status(&state, &status).unwrap();

        // 1. Seed legacy v0.3.0 stock IDENTITY.md and 18-line Wandering Earth stock SOUL.md.
        std::fs::write(home.join("IDENTITY.md"), LEGACY_STOCK_IDENTITY_TEMPLATES[0]).unwrap();
        std::fs::write(home.join("SOUL.md"), LEGACY_STOCK_SOUL_TEMPLATES[0]).unwrap();

        let upgraded = upgrade_stock_persona_templates(&state, &home).unwrap();
        assert_eq!(upgraded, vec!["IDENTITY.md", "SOUL.md"]);

        let new_id = std::fs::read_to_string(home.join("IDENTITY.md")).unwrap();
        assert!(new_id.contains("- Name: Orion"), "{new_id}");
        assert!(new_id.contains("Claude Code & Antigravity sessions"));

        let new_soul = std::fs::read_to_string(home.join("SOUL.md")).unwrap();
        assert_eq!(new_soul, SOUL_MD);
        assert!(SOUL_MD.lines().count() <= 18);

        // Snapshots preserved both legacy files.
        let snaps: Vec<String> = std::fs::read_dir(home.join(".snapshots"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(snaps.iter().any(|s| s.starts_with("IDENTITY-")));
        assert!(snaps.iter().any(|s| s.starts_with("SOUL-")));

        // 2. Customized user files (and emptied SOUL.md) are NEVER overwritten.
        let custom_id = "# Identity\n\n- Name: CustomBot\n- Bio: My custom assistant.\n";
        let custom_soul = "# Soul\n\nMy custom voice.\n";
        std::fs::write(home.join("IDENTITY.md"), custom_id).unwrap();
        std::fs::write(home.join("SOUL.md"), custom_soul).unwrap();
        let upgraded2 = upgrade_stock_persona_templates(&state, &home).unwrap();
        assert!(upgraded2.is_empty(), "{upgraded2:?}");
        assert_eq!(
            std::fs::read_to_string(home.join("IDENTITY.md")).unwrap(),
            custom_id
        );
        assert_eq!(
            std::fs::read_to_string(home.join("SOUL.md")).unwrap(),
            custom_soul
        );

        std::fs::write(home.join("SOUL.md"), "").unwrap();
        let upgraded3 = upgrade_stock_persona_templates(&state, &home).unwrap();
        assert!(upgraded3.is_empty());
        assert_eq!(std::fs::read_to_string(home.join("SOUL.md")).unwrap(), "");
    }

    #[test]
    fn all_builtin_skills_pass_lint_skill_with_zero_warnings() {
        let builtins = [
            ("moss-profile", PROFILE_SKILL, 0, 0),
            (
                "moss-sessions",
                SESSIONS_SKILL,
                1,
                SESSIONS_TEAM_GOVERNANCE_REF.len(),
            ),
            (
                "moss-doctor",
                DOCTOR_SKILL,
                1,
                DOCTOR_FAILURE_REASONS_REF.len(),
            ),
            ("moss-brain", BRAIN_SKILL, 0, 0),
            ("moss-voice", VOICE_SKILL, 0, 0),
            ("moss-evolve", EVOLVE_SKILL, 0, 0),
            ("moss-slack-chat", SLACK_CHAT_SKILL, 0, 0),
        ];
        for (name, body, ref_count, ref_bytes) in builtins {
            let warnings = moss_core::skills_user::lint_skill(name, body, ref_count, ref_bytes);
            assert!(
                warnings.is_empty(),
                "built-in skill `{name}` failed lint_skill: {warnings:?}"
            );
        }
        assert!(
            (35..=42).contains(&VOICE_SKILL.lines().count()),
            "moss-voice/SKILL.md should be 35-42 lines, got {}",
            VOICE_SKILL.lines().count()
        );
    }

    #[test]
    fn sub_session_say_never_spoofs_from_you_or_user_say_or_clears_scope() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let daemon_dir = state_dir.join("daemon");
        std::fs::create_dir_all(&daemon_dir).unwrap();

        // Seed active Slack channel brain scope ceiling before sub-session calls `say`.
        let scope_file = daemon_dir.join("active-brain-scope");
        std::fs::write(&scope_file, "channel:C0TEAM001\n").unwrap();

        // 1. Sub-session caller MUST NOT write user-say.txt, MUST NOT clear brain scope,
        //    and MUST stamp `from = "session:<name>"` + `kind = Some("callback")`.
        let sub_msg = say_with_caller(
            &state_dir,
            "Build finished cleanly.",
            &SayCaller::Session("worker-a".into()),
        )
        .unwrap();
        assert_eq!(sub_msg.from, "session:worker-a");
        assert_eq!(sub_msg.kind.as_deref(), Some(inbox::KIND_CALLBACK));
        assert!(sub_msg.route_owner_dm);
        assert!(
            !daemon_dir.join("user-say.txt").exists(),
            "sub-session say must NEVER write user-say.txt"
        );
        assert!(
            scope_file.exists(),
            "sub-session say must NEVER clear active-brain-scope"
        );
        let chat_lines =
            std::fs::read_to_string(moss::home_dir(&state_dir).join("chat.jsonl")).unwrap();
        assert!(chat_lines.contains("\"from\":\"session:worker-a\""));
        assert!(!chat_lines.contains("\"from\":\"you\""));

        // 2. Caller detection identifies CC_MOSS_SLOT, CC_MOSS_SLOT_ID, CC_MOSS_ROLE,
        //    and leaves clean terminals as Owner.
        assert_eq!(
            detect_say_caller_with(&state_dir, Some("worker-b"), None, None, None),
            SayCaller::Session("worker-b".into())
        );
        assert_eq!(
            detect_say_caller_with(
                &state_dir,
                None,
                Some("01JABCDEFGHJKMNPQRSTVWXYZ1"),
                None,
                None
            ),
            SayCaller::Session("01JABCDE".into())
        );
        assert_eq!(
            detect_say_caller_with(&state_dir, None, None, Some("moss-worker"), None),
            SayCaller::Session("moss-worker".into())
        );
        assert_eq!(
            detect_say_caller_with(&state_dir, None, None, None, None),
            SayCaller::Owner
        );

        // 3. True Owner terminal caller keeps FROM_YOU, records user-say.txt, and clears scope.
        let owner_msg = say_with_caller(&state_dir, "Check deploy.", &SayCaller::Owner).unwrap();
        assert_eq!(owner_msg.from, chat::FROM_YOU);
        assert_eq!(owner_msg.kind, None);
        assert!(!owner_msg.route_owner_dm);
        let user_say = std::fs::read_to_string(daemon_dir.join("user-say.txt")).unwrap();
        assert!(user_say.contains(&owner_msg.id));
        assert!(!scope_file.exists());
    }

    #[test]
    fn persona_set_persists_config_hot_syncs_owner_and_workers_and_never_touches_soul() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let state = dir.path().join("state");
        let owner_home = moss::home_dir(&state);
        let worker_home = home::workers_root_dir(&state).join("C0123456789");
        std::fs::create_dir_all(&owner_home).unwrap();
        std::fs::create_dir_all(&worker_home).unwrap();
        std::fs::write(&cfg_path, "[moss]\nmode = \"host\"\n").unwrap();
        std::fs::write(owner_home.join("SOUL.md"), "my custom soul\n").unwrap();
        std::fs::write(owner_home.join("CLAUDE.md"), "stale\n").unwrap();
        std::fs::write(owner_home.join("AGENTS.md"), "stale\n").unwrap();

        // 1. Apply preset + individual dial override.
        let (saved, synced) = persona_set_in(
            &cfg_path,
            &state,
            &PersonaSetArgs {
                preset: Some("tars".into()),
                warmth: Some(60),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            saved,
            PersonaDials {
                honesty: 90,
                humor: 55,
                warmth: 60,
                brevity: 85,
            }
        );
        assert_eq!(synced, 2);

        // Config persisted cleanly without clobbering `moss.mode`.
        let reloaded = Config::load_from(&cfg_path).unwrap();
        assert_eq!(reloaded.moss.mode, MossMode::Host);
        assert_eq!(reloaded.moss.persona, saved);

        // Both OwnerMain and channel worker received Host-mode PERSONA_DIALS.md; SOUL.md untouched.
        let owner_dials =
            std::fs::read_to_string(owner_home.join(home::PERSONA_DIALS_FILE)).unwrap();
        let worker_dials =
            std::fs::read_to_string(worker_home.join(home::PERSONA_DIALS_FILE)).unwrap();
        assert_eq!(owner_dials, saved.render_markdown_for_mode(MossMode::Host));
        assert_eq!(worker_dials, saved.render_markdown_for_mode(MossMode::Host));
        assert!(owner_dials.contains("`chief`"));
        assert!(owner_dials.contains("我的 Mac"));
        assert_eq!(
            std::fs::read_to_string(owner_home.join("SOUL.md")).unwrap(),
            "my custom soul\n"
        );
        // Owner CLAUDE.md and AGENTS.md both refreshed with active dials in high-precedence order.
        let claude_md = std::fs::read_to_string(owner_home.join("CLAUDE.md")).unwrap();
        assert!(claude_md.contains("Honesty (90%)"));
        assert!(claude_md.contains("Warmth (60%)"));
        let agents_md = std::fs::read_to_string(owner_home.join("AGENTS.md")).unwrap();
        assert!(agents_md.contains("Honesty (90%)"));
        assert!(agents_md.contains("Warmth (60%)"));
        let soul_pos = agents_md.find("### 3. SOUL.md").unwrap();
        let dials_pos = agents_md
            .find("### 4. Active Voice Calibration (`PERSONA_DIALS.md`")
            .unwrap();
        let user_pos = agents_md.find("### 5. USER.md").unwrap();
        assert!(soul_pos < dials_pos && dials_pos < user_pos);

        // 2. `--reset` restores INFJ-A defaults (80/35/75/70).
        let (reset_dials, reset_synced) = persona_set_in(
            &cfg_path,
            &state,
            &PersonaSetArgs {
                reset: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(reset_dials, PersonaDials::INFJ_A);
        assert_eq!(reset_synced, 2);

        // 2b. Steward mode renders Steward-mode sovereignty into PERSONA_DIALS.md.
        std::fs::write(&cfg_path, "[moss]\nmode = \"steward\"\n").unwrap();
        let (steward_dials, steward_synced) = persona_set_in(
            &cfg_path,
            &state,
            &PersonaSetArgs {
                warmth: Some(72),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(steward_synced, 2);
        let owner_steward =
            std::fs::read_to_string(owner_home.join(home::PERSONA_DIALS_FILE)).unwrap();
        assert_eq!(
            owner_steward,
            steward_dials.render_markdown_for_mode(MossMode::Steward)
        );
        assert!(owner_steward.contains("`steward`"));
        assert!(!owner_steward.contains("`chief`"));

        // 3. Reject conflicting or empty invocations.
        assert!(persona_set_in(&cfg_path, &state, &PersonaSetArgs::default()).is_err());
        assert!(persona_set_in(
            &cfg_path,
            &state,
            &PersonaSetArgs {
                reset: true,
                preset: Some("tars".into()),
                ..Default::default()
            }
        )
        .is_err());
        assert!(persona_set_in(
            &cfg_path,
            &state,
            &PersonaSetArgs {
                preset: Some("nonexistent".into()),
                ..Default::default()
            }
        )
        .is_err());
    }
}
