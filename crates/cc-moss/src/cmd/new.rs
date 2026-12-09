//! `cc-moss new`: a fresh named Claude Code session in its own tmux session.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context as _, Result};
use moss_core::agent::AgentKind;
use moss_core::config::{Config, PermissionMode};
use moss_core::launch_args::{sets_permissions, without_permissions};
use moss_core::registry::Registry;
use moss_core::slot::Status;
use moss_core::tmux::{NewSessionFailure, Socket, Tmux};
use moss_core::{naming, proc, store_dir};
use serde_json::json;

pub struct NewArgs {
    pub name: Option<String>,
    pub dir: Option<PathBuf>,
    pub agent: Option<AgentKind>,
    pub detach: bool,
    /// 兼容旧命令；新建不再把此参数解释为恢复已有会话。
    pub yes: bool,
    pub safe: bool,
    pub claude_args: Vec<String>,
}

pub fn run(args: NewArgs) -> Result<()> {
    create(args, false)
}

pub fn run_json(args: NewArgs) -> Result<()> {
    if !args.detach {
        bail!("new --json requires --detach");
    }
    create(args, true)
}

fn occupied_names() -> Result<HashSet<String>> {
    let path = store_dir::registry_path();
    if !path.exists() {
        return Ok(HashSet::new());
    }
    Ok(Registry::open(&path)?
        .slots()?
        .into_iter()
        .filter(|slot| {
            !slot.is_archived() && slot.effective_status(proc::is_alive) != Status::Closed
        })
        .filter_map(|slot| slot.name)
        .map(|name| naming::sanitize(&name))
        .collect())
}

fn create(args: NewArgs, json_out: bool) -> Result<()> {
    let config = Config::load()?;
    let agent = args.agent.unwrap_or(config.sessions.default_agent);
    match agent {
        AgentKind::Claude => {
            if !moss_core::launch_args::fresh_arguments(&args.claude_args)
                || !moss_core::launch_args::fresh_arguments(&config.claude.default_args)
            {
                bail!("new requires fresh-session arguments; use native claude for explicit resume/continue and pass the new name as a positional argument");
            }
        }
        AgentKind::Agy => {
            if has_agy_resume_flag(&args.claude_args)
                || has_agy_resume_flag(&config.agy.default_args)
            {
                bail!("new --agent agy requires fresh-session arguments; use `cc-moss restore` or `agy --conversation` to resume");
            }
        }
    }
    let current = std::env::current_dir()?;
    let requested = args.dir.clone().unwrap_or_else(|| current.clone());
    let requested = if requested.is_absolute() {
        requested
    } else {
        current.join(requested)
    };
    let wd_context = match agent {
        AgentKind::Claude => super::working_directory::current_context()?,
        AgentKind::Agy => super::working_directory::agy_context()?,
    };
    let validated = moss_core::working_directory::check(&requested, &wd_context)?;
    let cwd = validated.canonical().to_path_buf();
    let launch_env = match agent {
        AgentKind::Claude => {
            let launch_source =
                moss_core::provider::LaunchSource::capture(std::env::var_os("CLAUDE_CONFIG_DIR"));
            let mut env = launch_source.env_argv().map_err(anyhow::Error::msg)?;
            env.push(format!("HOME={}", validated.target_home().display()));
            env
        }
        AgentKind::Agy => {
            // Strip SSH session variables so `agy` does not misdetect a remote
            // headless shell and fall back to degraded TUI rendering.
            let mut env = vec![
                "env".to_string(),
                "-u".to_string(),
                "SSH_CONNECTION".to_string(),
                "-u".to_string(),
                "SSH_CLIENT".to_string(),
                "-u".to_string(),
                "SSH_TTY".to_string(),
            ];
            if let Some(dir) = std::env::var_os("GEMINI_CONFIG_DIR").filter(|v| !v.is_empty()) {
                let s = dir.to_string_lossy();
                if !s.chars().any(char::is_control) {
                    env.push(format!("GEMINI_CONFIG_DIR={s}"));
                }
            }
            env.push(format!("HOME={}", validated.target_home().display()));
            env
        }
    };
    super::launch::require_tmux()?;
    let seed = args.name.clone().unwrap_or_else(|| {
        cwd.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "session".into())
    });
    let _ = args.yes;
    let session_id = uuid::Uuid::new_v4().to_string();
    let socket = Socket::from_config(config.tmux_socket().as_deref());
    let mut timeout = Duration::from_secs(10);
    if cfg!(debug_assertions) {
        if let Some(ms) = std::env::var("CC_MOSS_NEW_TIMEOUT_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
        {
            timeout = Duration::from_millis(ms.max(1));
        }
    }
    let tmux = Tmux::with_timeout(socket.clone(), timeout);
    let prefix = config
        .naming
        .host_prefix
        .then(naming::host_prefix)
        .flatten();
    let bin = super::launch::agent_bin(agent)?;
    let bypass = match agent {
        AgentKind::Claude => wants_bypass(&config, args.safe, &args.claude_args),
        AgentKind::Agy => wants_agy_bypass(&config, args.safe, &args.claude_args),
    };
    let mut occupied = occupied_names()?;
    let mut tmux_taken: HashSet<String> = tmux.session_names()?.into_iter().collect();
    let mut ordinal = 1usize;
    for _ in 0..32 {
        let (name, tmux_name) = loop {
            let name = naming::fresh_name(&seed, ordinal);
            ordinal += 1;
            let tmux_name = naming::session_name(prefix.as_deref(), &name);
            if !occupied.contains(&naming::sanitize(&name)) && !tmux_taken.contains(&tmux_name) {
                break (name, tmux_name);
            }
        };
        let mut argv = launch_env.clone();
        match agent {
            AgentKind::Claude => {
                argv.extend([
                    bin.clone(),
                    format!("--name={name}"),
                    "--session-id".into(),
                    session_id.clone(),
                ]);
                if bypass {
                    argv.push(BYPASS_FLAG.into());
                }
                if args.safe {
                    argv.extend(without_permissions(&config.claude.default_args));
                } else {
                    argv.extend(config.claude.default_args.iter().cloned());
                }
                argv.extend(args.claude_args.iter().cloned());
            }
            AgentKind::Agy => {
                argv.push(format!("CC_MOSS_SESSION_NAME={name}"));
                argv.push(bin.clone());
                if bypass {
                    argv.push(BYPASS_FLAG.into());
                }
                if args.safe {
                    argv.extend(without_permissions(&config.agy.default_args));
                } else {
                    argv.extend(config.agy.default_args.iter().cloned());
                }
                argv.extend(args.claude_args.iter().cloned());
            }
        }
        moss_core::working_directory::recheck(&validated)?;
        moss_core::tmux::ensure_access(&tmux, &cwd.to_string_lossy())?;
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        moss_core::working_directory::recheck(&validated)?;
        let pane = match tmux.new_session(&tmux_name, &cwd.to_string_lossy(), &words) {
            Ok(pane) => pane,
            Err(error)
                if error.downcast_ref::<NewSessionFailure>()
                    == Some(&NewSessionFailure::DuplicateName) =>
            {
                occupied.insert(naming::sanitize(&name));
                tmux_taken.insert(tmux_name);
                continue;
            }
            Err(error)
                if error.downcast_ref::<NewSessionFailure>()
                    == Some(&NewSessionFailure::Unconfirmed) =>
            {
                if json_out {
                    println!(
                        "{}",
                        json!({"schema":1,"result":"unconfirmed","agent":agent.as_str(),"session_id":session_id,"name":name,"cwd":cwd,"slot_id":null,"tmux":null})
                    );
                    return Ok(());
                }
                bail!("new session {session_id} ({name}) has an unconfirmed launch result; check that UUID before trying again");
            }
            Err(error) => return Err(error).context("start tmux session"),
        };
        if super::launch::exited_at_start(&tmux, &pane) {
            bail!(super::launch::exited_message_for(
                agent,
                &name,
                &bin,
                &cwd.to_string_lossy()
            ));
        }
        let _ = tmux.set_display_name(&pane.session_id, &name);
        let _ = tmux.mark_managed(&pane.session_id);
        if json_out {
            println!(
                "{}",
                json!({"schema":1,"result":"starting","agent":agent.as_str(),"session_id":session_id,"name":name,"cwd":cwd,"slot_id":null,
                "tmux":{"session_id":pane.session_id,"pane_id":pane.pane_id,"socket":tmux.socket_path()}})
            );
        } else {
            println!(
                "{}",
                tr!(
                    format!("Started {name} in tmux session {tmux_name}."),
                    format!("已启动 {name}（tmux 会话 {tmux_name}）。")
                )
            );
        }
        if args.detach {
            return Ok(());
        }
        if let Some(current) = std::env::var_os("TMUX") {
            if !tmux.matches_client(&current.to_string_lossy()) {
                bail!("created session {session_id}, but the current terminal uses another tmux server; attach to the new session explicitly");
            }
        }
        return super::attach::attach_tmux(&socket, &pane.session_id);
    }
    bail!("could not reserve a new session name after 32 confirmed collisions; no existing session was opened")
}

const BYPASS_FLAG: &str = "--dangerously-skip-permissions";

fn wants_bypass(config: &Config, safe: bool, claude_args: &[String]) -> bool {
    !safe
        && config.claude.permission_mode == PermissionMode::Bypass
        && !sets_permissions(&config.claude.default_args)
        && !sets_permissions(claude_args)
        && super::setup::bypass_blocked_by().is_none()
}

fn wants_agy_bypass(config: &Config, safe: bool, extra_args: &[String]) -> bool {
    !safe
        && config.agy.permission_mode == PermissionMode::Bypass
        && !sets_permissions(&config.agy.default_args)
        && !sets_permissions(extra_args)
}

fn has_agy_resume_flag(args: &[String]) -> bool {
    args.iter().take_while(|a| a.as_str() != "--").any(|a| {
        let flag = a.split_once('=').map_or(a.as_str(), |(f, _)| f);
        matches!(flag, "--conversation" | "-r" | "--resume")
    })
}
