//! `cc-moss install`: a complete terminal setup in one go. The Claude Code
//! hooks and `t` (as `setup` does), a tmux configuration, the starship
//! prompt and a few shell blocks, then the tools they need.
//!
//! Nothing of the user's is overwritten: tmux loads cc-moss's file from a
//! block at the top of their own config, an existing starship config is
//! kept, and shell additions live in managed blocks.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use moss_core::managed_block;
use moss_core::platform::{find_on_path, install_commands, on_path, without_sudo, Platform, Tool};

use super::files::{self, read_optional, Change, Removal};
use super::{alias, app, confirm, daemon, setup, skills};

pub const TMUX_CONF: &str = include_str!("../../assets/tmux.conf");
pub const STARSHIP_TOML: &str = include_str!("../../assets/starship.toml");
pub const PROMPT_ZSH: &str = include_str!("../../assets/zsh/prompt.zsh");
pub const SSH_TTY_ZSH: &str = include_str!("../../assets/zsh/ssh-tty-restore.zsh");
pub const PATH_ZSH: &str = include_str!("../../assets/zsh/path.zsh");
pub const ALIASES_ZSH: &str = include_str!("../../assets/zsh/aliases.zsh");
pub const LAUNCH_ZSH: &str = include_str!("../../assets/zsh/launch.zsh");

pub const TAG_TMUX: &str = "cc-moss";
pub const TAG_PROMPT: &str = "cc-moss: prompt";
pub const TAG_SSH: &str = "cc-moss: ssh-tty-restore";
pub const TAG_PATH: &str = "cc-moss: path";
pub const TAG_ALIASES: &str = "cc-moss: aliases";
pub const TAG_LAUNCH: &str = "cc-moss: launch";

/// What `install` can set up: hooks (Claude Code/AGY hooks and `t`), skills
/// (`cc-moss-toolkit`), tmux, starship, shell (ssh reset, PATH for scripts),
/// the menubar app (macOS), the background daemon + Moss home, and the
/// optional aliases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Part {
    Hooks,
    Skills,
    Tmux,
    Starship,
    Shell,
    Aliases,
    App,
    Daemon,
}

pub struct Options {
    pub dry_run: bool,
    pub yes: bool,
    pub with: Vec<Part>,
    pub skip: Vec<Part>,
    pub replace_starship: bool,
}

impl Options {
    fn wants(&self, part: Part) -> bool {
        !self.skip.contains(&part) && (part != Part::Aliases || self.with.contains(&part))
    }
}

/// Where everything lives, from `HOME`, `ZDOTDIR`, `XDG_CONFIG_HOME` and
/// `STARSHIP_CONFIG`.
///
/// `.zshenv` is always `~/.zshenv`: ZDOTDIR is usually set *in* that file, and
/// `ssh host cmd` (the shell this file is for) never sees it otherwise.
pub struct Paths {
    pub zshrc: PathBuf,
    pub zshenv: PathBuf,
    /// The user's own tmux config.
    pub tmux_conf: PathBuf,
    /// cc-moss's tmux config, loaded from the user's.
    pub moss_tmux_conf: PathBuf,
    pub starship: PathBuf,
}

impl Paths {
    pub fn detect() -> Result<Paths> {
        let env = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = env("HOME").context("HOME is not set")?;
        let zdot = env("ZDOTDIR").unwrap_or_else(|| home.clone());
        let config = env("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let classic = home.join(".tmux.conf");
        let xdg = config.join("tmux").join("tmux.conf");
        let tmux_conf = if !classic.exists() && xdg.exists() {
            xdg
        } else {
            classic
        };
        Ok(Paths {
            zshrc: real(zdot.join(".zshrc")),
            zshenv: real(home.join(".zshenv")),
            tmux_conf: real(tmux_conf),
            moss_tmux_conf: real(config.join("cc-moss").join("tmux.conf")),
            starship: real(env("STARSHIP_CONFIG").unwrap_or_else(|| config.join("starship.toml"))),
        })
    }
}

/// The login shell's name (`$SHELL`'s last part), if set.
pub fn login_shell() -> Option<String> {
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty())?;
    Path::new(&shell)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
}

/// Whether to manage the zsh files: zsh is the login shell (or `$SHELL` says
/// nothing), or the user already has a `.zshrc` or `.zshenv`.
pub fn zsh_in_use(paths: &Paths) -> bool {
    login_shell().as_deref().unwrap_or("zsh") == "zsh"
        || paths.zshrc.exists()
        || paths.zshenv.exists()
}

/// Write through symlinks (dotfile managers) instead of replacing them,
/// including links whose target does not exist yet.
fn real(path: PathBuf) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(&path) {
        return p;
    }
    match std::fs::read_link(&path) {
        Ok(target) if target.is_absolute() => target,
        Ok(target) => path.parent().map_or(target.clone(), |dir| dir.join(target)),
        // Not there yet: resolve the nearest existing directory instead, so
        // the path is the same before and after the file is created.
        Err(_) => {
            let mut rest = Vec::new();
            let mut dir = path.as_path();
            while let Some(parent) = dir.parent() {
                rest.push(dir.file_name().unwrap_or_default().to_owned());
                if let Ok(real_dir) = std::fs::canonicalize(parent) {
                    return rest.iter().rev().fold(real_dir, |p, part| p.join(part));
                }
                dir = parent;
            }
            path
        }
    }
}

/// cc-moss's tmux config, reloading from the user's own config.
pub fn rendered_tmux_conf(paths: &Paths) -> String {
    // Inside tmux double quotes, \ " and $ need a backslash.
    let conf = paths
        .tmux_conf
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$");
    TMUX_CONF.replace("{{USER_CONF}}", &conf)
}

/// The block at the top of the user's tmux config.
pub fn tmux_block(paths: &Paths) -> String {
    format!(
        "# Managed by `cc-moss install`. Settings below this block win.\nsource-file \"{}\"\n",
        paths.moss_tmux_conf.display()
    )
}

/// Whether `zshrc` starts starship by hand (outside cc-moss's block).
pub fn starts_starship_by_hand(zshrc: &str) -> bool {
    managed_block::remove(zshrc, TAG_PROMPT)
        .unwrap_or_else(|_| zshrc.to_string())
        .lines()
        .any(|l| l.contains("starship init") && !l.trim_start().starts_with('#'))
}

/// `.zshrc` with every wanted block in place. The prompt block goes first so
/// that the others land before it: starship must run last. A cc-moss block
/// found after starship init (moved by hand, or from an older layout) is
/// taken out and put back before it.
fn zshrc_text(original: &str, opts: &Options) -> Result<String> {
    let mut text = original.to_string();
    if let Some(init) = managed_block::starship_init_line(&text) {
        for (line, tag) in managed_block::tags(&text) {
            if line > init && tag != TAG_PROMPT && is_ours(&tag) {
                text = managed_block::remove(&text, &tag)?;
            }
        }
    }
    if opts.wants(Part::Starship) && !starts_starship_by_hand(&text) {
        text = managed_block::upsert(&text, TAG_PROMPT, PROMPT_ZSH)?;
    }
    // `t` used to be a function in this block; it is a native alias now.
    if opts.wants(Part::Hooks) {
        text = managed_block::remove(&text, setup::ZSH_TAG)?;
    }
    if opts.wants(Part::Shell) {
        text = managed_block::upsert(&text, TAG_SSH, SSH_TTY_ZSH)?;
        text = managed_block::upsert(&text, TAG_LAUNCH, LAUNCH_ZSH)?;
    }
    if opts.wants(Part::Aliases) {
        text = managed_block::upsert(&text, TAG_ALIASES, ALIASES_ZSH)?;
    }
    Ok(text)
}

/// What a user whose login shell is not zsh gets instead of the zsh blocks.
fn not_zsh_note(shell: &str) -> String {
    tr!(
        format!(
            "Your login shell is {shell}: the shell blocks are zsh-only for now, so no zsh files were created. `t` is a plain command in ~/.local/bin and works in {shell} too. For the starship prompt, add starship's init line for {shell} yourself (https://starship.rs)."
        ),
        format!(
            "你的登录 shell 是 {shell}：shell 配置块暂时只支持 zsh，所以没有创建 zsh 的文件。`t` 是 ~/.local/bin 里的普通命令，在 {shell} 里也能用。想用 starship 提示符的话，自己把 {shell} 对应的 starship init 那一行加上（https://starship.rs）。"
        )
    )
}

/// The managed blocks install writes into `.zshrc`.
pub fn is_ours(tag: &str) -> bool {
    [setup::ZSH_TAG, TAG_PROMPT, TAG_SSH, TAG_ALIASES, TAG_LAUNCH].contains(&tag)
}

/// A change to `path`, if `new_text` differs from what is there.
pub(super) fn change(path: &Path, new_text: String) -> Result<Option<Change>> {
    let original = read_optional(path)?;
    if original.as_deref().unwrap_or_default() == new_text {
        return Ok(None);
    }
    let done = if original.is_some() {
        tr!(
            format!("Updated {}.", path.display()),
            format!("已更新 {}。", path.display())
        )
    } else {
        tr!(
            format!("Created {}.", path.display()),
            format!("已创建 {}。", path.display())
        )
    };
    Ok(Some(Change {
        remove: Removal::No,
        link: None,
        path: path.to_path_buf(),
        original,
        new_text,
        done,
    }))
}

/// Every change install would make, each with the part it belongs to,
/// and what to tell the user. Shared by `install` and `install --dry-run --json`.
struct Gathered {
    changes: Vec<(Part, Change)>,
    notes: Vec<String>,
    /// The user's own starship config stays (no --replace-starship).
    kept_starship: bool,
}

fn tag(part: Part, changes: impl IntoIterator<Item = Change>) -> Vec<(Part, Change)> {
    changes.into_iter().map(|c| (part, c)).collect()
}

fn gather(opts: &Options, paths: &Paths, quiet: bool) -> Result<Gathered> {
    let mut notes = Vec::new();
    let mut changes = Vec::new();
    let mut kept_starship = false;

    if opts.wants(Part::Hooks) {
        let setup_opts = setup::Options {
            dry_run: opts.dry_run,
            yes: opts.yes,
            uninstall: false,
            agent: setup::SetupAgent::All,
            settings: None,
            zshrc: None,
            no_skills: true,
            skills_only: false,
            reconcile: false,
            quiet,
        };
        changes.extend(tag(Part::Hooks, setup::settings_change(&setup_opts)?));
        changes.extend(tag(Part::Hooks, setup::agy_hooks_change(&setup_opts)?));
        let place = alias::Place::detect()?;
        let (alias_changes, alias_notes) = alias::default_changes(&place)?;
        // zsh users get ~/.local/bin on PATH from the shell part's .zshenv block.
        if !alias_changes.is_empty() && !(zsh_in_use(paths) && opts.wants(Part::Shell)) {
            notes.extend(alias::path_hint(&place));
        }
        changes.extend(tag(Part::Hooks, alias_changes));
        notes.extend(alias_notes);
    }

    if opts.wants(Part::Skills) {
        let (skill_changes, skill_notes) = skills::install_changes(setup::SetupAgent::All)?;
        changes.extend(tag(Part::Skills, skill_changes));
        notes.extend(skill_notes);
    }

    let in_file = |p: &Path| format!("{}", p.display());
    let zsh = zsh_in_use(paths);
    if zsh {
        let zshrc = read_optional(&paths.zshrc)?.unwrap_or_default();
        let text = zshrc_text(&zshrc, opts).with_context(|| in_file(&paths.zshrc))?;
        changes.extend(tag(Part::Shell, change(&paths.zshrc, text)?));
    } else {
        notes.push(not_zsh_note(&login_shell().unwrap_or_default()));
    }

    if zsh && opts.wants(Part::Shell) {
        let zshenv = read_optional(&paths.zshenv)?.unwrap_or_default();
        let text = managed_block::upsert(&zshenv, TAG_PATH, PATH_ZSH)
            .with_context(|| in_file(&paths.zshenv))?;
        changes.extend(tag(Part::Shell, change(&paths.zshenv, text)?));
    }

    if opts.wants(Part::Tmux) {
        changes.extend(tag(
            Part::Tmux,
            change(&paths.moss_tmux_conf, rendered_tmux_conf(paths))?,
        ));
        let own = read_optional(&paths.tmux_conf)?.unwrap_or_default();
        let text = managed_block::upsert_top(&own, TAG_TMUX, &tmux_block(paths))
            .with_context(|| in_file(&paths.tmux_conf))?;
        changes.extend(tag(Part::Tmux, change(&paths.tmux_conf, text)?));
    }

    if opts.wants(Part::Starship) {
        match read_optional(&paths.starship)? {
            Some(theirs) if theirs != STARSHIP_TOML && !opts.replace_starship => {
                kept_starship = true;
                notes.push(
                tr!(
                    format!(
                        "Kept your starship config ({}). Add --replace-starship to use cc-moss's instead.",
                        paths.starship.display()
                    ),
                    format!(
                        "保留了你自己的 starship 配置（{}）。想换成 cc-moss 的，加上 --replace-starship。",
                        paths.starship.display()
                    )
                ),
            )
            }
            _ => changes.extend(tag(
                Part::Starship,
                change(&paths.starship, STARSHIP_TOML.to_string())?,
            )),
        }
    }

    Ok(Gathered {
        changes,
        notes,
        kept_starship,
    })
}

/// `install --dry-run --json`: each part ready, or what installing it would
/// change, for the app's welcome. Changes nothing.
pub fn plan_json(opts: &Options) -> Result<()> {
    let value = build_plan_json(opts)?;
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

const AGENT_AUTH_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(3500);
const AGY_MODELS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(8000);

struct CommandResult {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    status_code: Option<i32>,
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_probe_command(
    mut cmd: std::process::Command,
    timeout: std::time::Duration,
) -> Option<CommandResult> {
    use std::process::Stdio;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = cmd.spawn().ok()?;
    let pid = child.id() as i32;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(out)) => Some(CommandResult {
            status_code: out.status.code(),
            success: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }),
        Ok(Err(_)) => None,
        Err(_) => {
            #[cfg(unix)]
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
            None
        }
    }
}

fn parse_claude_auth_status(stdout: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    if let Some(logged_in) = v.get("loggedIn").and_then(serde_json::Value::as_bool) {
        if logged_in {
            return Some(true);
        }
        // Some custom API-key / cloud-provider builds report a non-empty
        // `authMethod` (e.g. `api_key`, `bedrock`, `vertex`) or `apiKeySource`.
        let has_method = v
            .get("authMethod")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|m| !m.trim().is_empty() && !m.eq_ignore_ascii_case("none"));
        let has_key_source = v
            .get("apiKeySource")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("none"));
        if has_method || has_key_source {
            return Some(true);
        }
        return Some(false);
    }
    None
}

fn classify_agy_models_output(success: bool, stdout: &str, stderr: &str) -> Option<bool> {
    let combined = format!("{stdout}\n{stderr}").to_lowercase();
    let needs_login = [
        "please sign in",
        "not signed in",
        "not logged in",
        "authentication required",
        "not authenticated",
        "login required",
    ]
    .iter()
    .any(|needle| combined.contains(needle));
    if needs_login {
        return Some(false);
    }
    if success
        && stdout.lines().any(|line| {
            let trimmed = line.trim();
            line.contains('\t')
                || (trimmed.contains("  ")
                    && (trimmed.starts_with("gemini-") || trimmed.starts_with("claude-")))
        })
    {
        return Some(true);
    }
    None
}

/// Fast, zero-network local credential check for Antigravity CLI inside a specific
/// data directory (`antigravity-oauth-token-unified` or legacy `antigravity-oauth-token`).
fn has_local_agy_token_in_data_dir(data_dir: &Path) -> bool {
    ["antigravity-oauth-token-unified", "antigravity-oauth-token"]
        .iter()
        .any(|name| {
            std::fs::metadata(data_dir.join(name))
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false)
        })
}

#[cfg(target_os = "macos")]
fn run_security_status(args: &[&str]) -> bool {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let Ok(mut child) = std::process::Command::new("/usr/bin/security")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Local Antigravity credential visibility from the current process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgyCredentialStatus {
    /// Flat token file exists, or macOS login Keychain is unlocked and contains
    /// Antigravity's OAuth entry.
    Present,
    /// No flat token file exists, and either we are not on macOS or the macOS
    /// login Keychain is unlocked and confirmed not to contain an entry.
    Absent,
    /// No flat token file exists and the macOS login Keychain cannot be queried
    /// from this security session (e.g., locked Keychain or non-interactive SSH
    /// Background session). Absence cannot be inferred from this process.
    KeychainUnreadable,
}

/// Metadata-only check for Antigravity's macOS Keychain entry (`gemini` /
/// `antigravity-unified` or legacy `antigravity`). Never passes `-w`, so it
/// never reads secrets or triggers interactive Keychain prompts.
///
/// First verifies that the default login Keychain is unlocked via
/// `security show-keychain-info`: on headless/SSH Macs with a locked or
/// non-interactive Keychain (`exit status 36`), returns `KeychainUnreadable` so
/// callers distinguish an unreadable SSH Keychain from a real `/logout`.
#[cfg(target_os = "macos")]
pub(crate) fn local_agy_keychain_status() -> AgyCredentialStatus {
    if cfg!(test)
        || std::env::var_os("CC_MOSS_SKIP_KEYCHAIN").is_some()
        || std::env::var_os("CC_MOSS_FORBID_LAUNCHCTL").is_some()
    {
        return AgyCredentialStatus::Absent;
    }
    if !run_security_status(&["show-keychain-info"]) {
        return AgyCredentialStatus::KeychainUnreadable;
    }
    if run_security_status(&[
        "find-generic-password",
        "-s",
        "gemini",
        "-a",
        "antigravity-unified",
    ]) || run_security_status(&["find-generic-password", "-s", "gemini", "-a", "antigravity"])
    {
        AgyCredentialStatus::Present
    } else {
        AgyCredentialStatus::Absent
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn local_agy_keychain_status() -> AgyCredentialStatus {
    AgyCredentialStatus::Absent
}

pub(crate) fn has_local_agy_keychain_entry() -> bool {
    local_agy_keychain_status() == AgyCredentialStatus::Present
}

/// Unified local credential status for Antigravity CLI: checks token files inside
/// `data_dir` (`antigravity-oauth-token-unified` or `antigravity-oauth-token`)
/// and, on macOS, the metadata-only Keychain entry.
pub(crate) fn local_agy_credentials_status_in(data_dir: Option<&Path>) -> AgyCredentialStatus {
    if data_dir.is_some_and(has_local_agy_token_in_data_dir) {
        return AgyCredentialStatus::Present;
    }
    local_agy_keychain_status()
}

/// Convenience boolean wrapper: true only when this process can confirm active
/// local Antigravity credentials.
#[cfg(test)]
pub(crate) fn has_local_agy_credentials_in(data_dir: Option<&Path>) -> bool {
    local_agy_credentials_status_in(data_dir) == AgyCredentialStatus::Present
}

fn has_local_agy_token_in(home: &Path) -> bool {
    has_local_agy_token_in_data_dir(&home.join(".gemini/antigravity-cli"))
}

/// Fast, zero-network local credential check for Antigravity CLI:
/// checks `moss_core::agent::agy::data_dir()` (respecting `GEMINI_CONFIG_DIR`),
/// `[agy] config_dir` in `config.toml`, `~/.gemini/antigravity-cli/` token files,
/// and the metadata-only macOS Keychain entry.
pub(crate) fn has_local_agy_token() -> bool {
    if let Some(data_dir) = moss_core::agent::agy::data_dir() {
        if has_local_agy_token_in_data_dir(&data_dir) {
            return true;
        }
    }
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    if let Some(cfg_dir) = moss_core::config::Config::load()
        .ok()
        .and_then(|c| c.agy.config_dir)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let resolved = match (cfg_dir.strip_prefix('~'), home.as_deref()) {
            (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => {
                h.join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(cfg_dir),
        };
        if resolved.is_absolute()
            && has_local_agy_token_in_data_dir(&resolved.join("antigravity-cli"))
        {
            return true;
        }
    }
    home.as_deref().is_some_and(has_local_agy_token_in) || has_local_agy_keychain_entry()
}

fn is_truthy_flag(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn claude_settings_has_auth(path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    if v.get("apiKeyHelper")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return true;
    }
    if let Some(env_obj) = v.get("env").and_then(serde_json::Value::as_object) {
        for key in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "ANTHROPIC_CUSTOM_HEADERS",
        ] {
            if env_obj
                .get(key)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
            {
                return true;
            }
        }
        for flag in [
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
        ] {
            if env_obj
                .get(flag)
                .and_then(serde_json::Value::as_str)
                .is_some_and(is_truthy_flag)
            {
                return true;
            }
        }
    }
    false
}

/// True when Claude Code is configured with a non-empty API key / auth token,
/// `apiKeyHelper`, cloud provider (Bedrock / Vertex / Foundry), or `~/.claude.json`
/// `primaryApiKey`, so both OAuth and API-key / custom-provider setups are recognized.
fn has_local_claude_api_auth(claude_dir: &Path, home: &Path) -> bool {
    for var in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "ANTHROPIC_CUSTOM_HEADERS",
    ] {
        if std::env::var(var)
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
        {
            return true;
        }
    }
    for flag in [
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
    ] {
        if std::env::var(flag)
            .ok()
            .as_deref()
            .is_some_and(is_truthy_flag)
        {
            return true;
        }
    }
    for name in ["settings.json", "settings.local.json"] {
        if claude_settings_has_auth(&claude_dir.join(name)) {
            return true;
        }
    }
    // Legacy/CLI `primaryApiKey` stored in `~/.claude.json` (or `<claude_dir>/.claude.json`).
    for candidate in [home.join(".claude.json"), claude_dir.join(".claude.json")] {
        if let Ok(raw) = std::fs::read_to_string(&candidate) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if v.get("primaryApiKey")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                {
                    return true;
                }
            }
        }
    }
    false
}

fn has_local_claude_oauth_credentials(claude_dir: &Path) -> bool {
    let creds = claude_dir.join(".credentials.json");
    std::fs::metadata(&creds)
        .map(|m| m.is_file() && m.len() > 2)
        .unwrap_or(false)
}

fn resolve_claude_config_dir(home: &Path) -> PathBuf {
    if let Some(dir) = super::moss::config_dir() {
        return dir;
    }
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    home.join(".claude")
}

fn probe_claude_logged_in(bin: &Path) -> Option<bool> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let claude_dir = home.as_deref().map(resolve_claude_config_dir);

    let mut cmd = std::process::Command::new(bin);
    cmd.args(["auth", "status", "--json"]);
    if let Some(dir) = claude_dir.as_deref() {
        cmd.env("CLAUDE_CONFIG_DIR", dir);
    }
    let verdict = run_probe_command(cmd, AGENT_AUTH_PROBE_TIMEOUT)
        .and_then(|res| parse_claude_auth_status(&res.stdout));
    if verdict == Some(true) {
        return Some(true);
    }
    if let (Some(home), Some(dir)) = (home.as_deref(), claude_dir.as_deref()) {
        if has_local_claude_api_auth(dir, home) {
            return Some(true);
        }
        // Only fall back to file-backed OAuth credentials when `claude auth status`
        // timed out or failed to answer (not when it explicitly said `loggedIn: false`).
        if verdict.is_none() && has_local_claude_oauth_credentials(dir) {
            return Some(true);
        }
    }
    verdict
}

#[cfg(target_os = "macos")]
fn probe_agy_keychain_status() -> Option<i32> {
    let mut kc = std::process::Command::new("/usr/bin/security");
    kc.args(["find-generic-password", "-s", "gemini", "-a", "antigravity"]);
    run_probe_command(kc, std::time::Duration::from_secs(1)).and_then(|res| res.status_code)
}

#[cfg(not(target_os = "macos"))]
fn probe_agy_keychain_status() -> Option<i32> {
    None
}

fn probe_agy_logged_in_inner(
    bin: &Path,
    local_token: bool,
    keychain_status: Option<i32>,
) -> Option<bool> {
    // 1. Zero-latency local OAuth token check (avoids 5s+ network flakiness and
    //    works offline; modern `antigravity-cli` writes this file on `agy login`).
    if local_token {
        return Some(true);
    }
    // 2. Legacy macOS Keychain check (metadata-only, never `-w`). Only treat
    //    exit 0 as confirmed signed-in; exit 36 (Keychain locked) is indeterminate
    //    (`None`); exit 44 is NOT conclusive because modern `antigravity-cli`
    //    stores tokens on disk rather than this Keychain entry.
    if keychain_status == Some(0) {
        return Some(true);
    }
    if keychain_status == Some(36) {
        return None;
    }
    // 3. Live CLI fallback when no local credential was found.
    //    Only return `Some(false)` when `classify_agy_models_output` explicitly
    //    identifies a login-required error; offline/timeout/unknown failures
    //    return `None` (matching `probe_claude_logged_in`).
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("models")
        .env_remove("SSH_CONNECTION")
        .env_remove("SSH_CLIENT")
        .env_remove("SSH_TTY");
    run_probe_command(cmd, AGY_MODELS_PROBE_TIMEOUT)
        .and_then(|res| classify_agy_models_output(res.success, &res.stdout, &res.stderr))
}

fn probe_agy_logged_in(bin: &Path) -> Option<bool> {
    let local_token = has_local_agy_token();
    if local_token {
        return Some(true);
    }
    probe_agy_logged_in_inner(bin, false, probe_agy_keychain_status())
}

fn detect_agents_json() -> Vec<serde_json::Value> {
    let skip_auth = std::env::var_os("CC_MOSS_SKIP_AGENT_AUTH_PROBE").is_some();
    let claude_bin = find_on_path(&["claude"]);
    let agy_bin = find_on_path(&["agy", "antigravity"]);

    let (claude_logged_in, agy_logged_in) = if skip_auth {
        (
            if claude_bin.is_some() {
                None
            } else {
                Some(false)
            },
            if agy_bin.is_some() { None } else { Some(false) },
        )
    } else {
        std::thread::scope(|s| {
            let c_handle = s.spawn(|| match claude_bin.as_deref() {
                Some(bin) => probe_claude_logged_in(bin),
                None => Some(false),
            });
            let a_handle = s.spawn(|| match agy_bin.as_deref() {
                Some(bin) => probe_agy_logged_in(bin),
                None => Some(false),
            });
            (
                c_handle.join().unwrap_or(None),
                a_handle.join().unwrap_or(None),
            )
        })
    };

    [
        ("claude", claude_bin, claude_logged_in),
        ("agy", agy_bin, agy_logged_in),
    ]
    .into_iter()
    .map(|(id, found, logged_in)| {
        let installed = found.is_some();
        let ready = installed && logged_in != Some(false);
        serde_json::json!({
            "id": id,
            "installed": installed,
            "path": found.map(|p| p.to_string_lossy().into_owned()),
            "logged_in": logged_in,
            "ready": ready,
        })
    })
    .collect()
}

fn build_plan_json(opts: &Options) -> Result<serde_json::Value> {
    let paths = Paths::detect()?;
    let g = gather(opts, &paths, true)?;
    let missing = missing_tools(opts);
    let missing_tool_names: Vec<&str> = missing.iter().map(|t| t.name()).collect();
    let zsh = zsh_in_use(&paths);
    let home = std::env::var("HOME").unwrap_or_default();
    let short = |p: &Path| {
        let s = p.display().to_string();
        match s.strip_prefix(&home) {
            Some(rest) if !home.is_empty() => format!("~{rest}"),
            _ => s,
        }
    };
    let mut parts = Vec::new();
    for part in [
        Part::Hooks,
        Part::Skills,
        Part::Tmux,
        Part::Starship,
        Part::Shell,
        Part::Aliases,
        Part::App,
    ] {
        let files: Vec<String> = g
            .changes
            .iter()
            .filter(|(p, _)| *p == part)
            .map(|(_, c)| short(&c.path))
            .collect();
        let tools: Vec<&str> = missing
            .iter()
            .filter(|t| tool_part(**t) == part)
            .map(|t| t.name())
            .collect();
        let (state, summary) = if part == Part::App {
            app_plan_state(opts)
        } else if !opts.wants(part) {
            ("skipped", None)
        } else if part == Part::Shell && !zsh {
            (
                "unsupported",
                Some(not_zsh_note(&login_shell().unwrap_or_default())),
            )
        } else if part == Part::Starship && g.kept_starship && tools.is_empty() {
            (
                "skipped",
                Some(
                    tr!(
                        "Your own starship config stays.",
                        "保留你自己的 starship 配置。"
                    )
                    .to_string(),
                ),
            )
        } else if files.is_empty() && tools.is_empty() {
            ("ready", None)
        } else {
            let mut what = files;
            what.extend(
                tools
                    .iter()
                    .map(|t| tr!(format!("install {t}"), format!("安装 {t}"))),
            );
            ("changes", Some(what.join(", ")))
        };
        let mut entry = serde_json::json!({ "part": part_name(part), "state": state });
        if let Some(s) = summary {
            entry["summary"] = serde_json::Value::String(s);
        }
        parts.push(entry);
    }
    let agents = detect_agents_json();
    Ok(serde_json::json!({
        "schema": 1,
        "parts": parts,
        "agents": agents,
        "missing_tools": missing_tool_names,
    }))
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::Hooks => "hooks",
        Part::Skills => "skills",
        Part::Tmux => "tmux",
        Part::Starship => "starship",
        Part::Shell => "shell",
        Part::Aliases => "aliases",
        Part::App => "app",
        Part::Daemon => "daemon",
    }
}

/// Which part a missing tool holds up.
fn tool_part(tool: Tool) -> Part {
    match tool {
        Tool::Tmux => Part::Tmux,
        Tool::Starship => Part::Starship,
        _ => Part::Aliases,
    }
}

/// The menubar app: in place and current, or what install would do.
fn app_plan_state(opts: &Options) -> (&'static str, Option<String>) {
    if !opts.wants(Part::App) {
        return ("skipped", None);
    }
    if !app::applies() {
        return ("unsupported", None);
    }
    let current = env!("CARGO_PKG_VERSION");
    match app::installed().and_then(|p| app::version(&p)) {
        Some(have) if !app::is_older(&have, current) => ("ready", None),
        _ if app::bundled().is_some() => (
            "changes",
            Some(app::display(&app::user_app().unwrap_or_default())),
        ),
        _ => ("unsupported", None),
    }
}

pub fn run(opts: Options) -> Result<()> {
    if let Some(p) = opts.with.iter().find(|p| **p != Part::Aliases) {
        anyhow::bail!(tr!(
            format!("--with only adds optional parts (aliases); {p:?} is installed by default"),
            format!("--with 只用来加可选部分（aliases）；{p:?} 默认就会安装")
        )
        .to_lowercase());
    }
    let paths = Paths::detect()?;
    let Gathered { changes, notes, .. } = gather(&opts, &paths, false)?;
    let changes: Vec<Change> = changes.into_iter().map(|(_, c)| c).collect();
    let zsh = zsh_in_use(&paths);

    if changes.is_empty() {
        println!(
            "{}",
            tr!(
                "Your terminal setup is already up to date.",
                "终端配置已经是最新的了。"
            )
        );
        for n in &notes {
            println!("{n}");
        }
    } else if files::apply(&changes, &notes, opts.dry_run, opts.yes, "install")? {
        // The note lives in the state dir; one that cannot be made (a
        // relative CC_MOSS_STATE_DIR) must not stop the rest of install.
        if let Err(e) = setup::settle_owned(&changes, None) {
            println!(
                "\n{}",
                tr!(
                    format!(
                        "Couldn't note which Claude Code settings cc-moss added: {e:#}. Uninstall will leave them in place."
                    ),
                    format!("没能记下 cc-moss 往 Claude Code 设置里加了哪些项：{e:#}。卸载时会保留它们。")
                )
            );
        }
    } else if !opts.dry_run {
        return Ok(());
    }

    // The app never stops the rest: a copy that cannot go in (or an app that
    // will not quit) is told as a warning, and the tools still get installed.
    // Only a refusal to ask (no terminal, no --yes) ends install, as above.
    if opts.wants(Part::App) {
        app::offer(opts.dry_run, opts.yes)?;
    }
    if opts.wants(Part::Daemon) {
        daemon::install_step(opts.dry_run)?;
        super::moss::install_step(opts.dry_run)?;
    }

    let tools = install_tools(&opts);
    if opts.dry_run {
        return tools;
    }
    if tools.is_ok() && missing_tools(&opts).iter().all(|t| !t.is_core()) {
        let done = if zsh {
            tr!(
                "All set. Open a new terminal (or `source ~/.zshrc`) and type `t`. In tmux, prefix + t opens the picker too.",
                "搞定。开个新终端（或者 `source ~/.zshrc`），敲 `t` 试试；在 tmux 里按 prefix + t 也能打开选择器。"
            )
        } else {
            tr!(
                "All set. Type `t` (or `cc-moss pick`) to open the picker. In tmux, prefix + t opens it too.",
                "搞定。敲 `t`（或者 `cc-moss pick`）打开选择器；在 tmux 里按 prefix + t 也行。"
            )
        };
        println!("\n{done}");
    } else {
        println!(
            "\n{}",
            tr!(
                "Almost there: `cc-moss doctor` shows what is still missing.",
                "差一点就好了：`cc-moss doctor` 会告诉你还缺什么。"
            )
        );
    }
    tools
}

/// `cc-moss install --uninstall`: take out everything install put in. Blocks
/// leave the user's files byte for byte as they were; files that held only
/// cc-moss's text are deleted. The state dir is kept.
pub fn uninstall(opts: &Options) -> Result<()> {
    let paths = Paths::detect()?;
    let mut changes = Vec::new();
    let mut notes = Vec::new();

    let setup_opts = setup::Options {
        dry_run: opts.dry_run,
        yes: opts.yes,
        uninstall: true,
        agent: setup::SetupAgent::All,
        settings: None,
        zshrc: None,
        no_skills: true,
        skills_only: false,
        reconcile: false,
        quiet: false,
    };
    changes.extend(setup::settings_change(&setup_opts)?);
    changes.extend(setup::agy_hooks_change(&setup_opts)?);
    let (skill_changes, skill_notes) = skills::uninstall_changes(setup::SetupAgent::All)?;
    changes.extend(skill_changes);
    notes.extend(skill_notes);
    let (alias_changes, alias_notes) = alias::uninstall_changes(&alias::Place::detect()?, true)?;
    changes.extend(alias_changes);
    notes.extend(alias_notes);
    let zsh_tags = [setup::ZSH_TAG, TAG_PROMPT, TAG_SSH, TAG_ALIASES, TAG_LAUNCH];
    changes.extend(strip_blocks(&paths.zshrc, &zsh_tags)?);
    changes.extend(strip_blocks(&paths.zshenv, &[TAG_PATH])?);
    changes.extend(strip_blocks(&paths.tmux_conf, &[TAG_TMUX])?);
    match read_optional(&paths.moss_tmux_conf)? {
        Some(text) if text == rendered_tmux_conf(&paths) => {
            changes.push(removal(&paths.moss_tmux_conf, text, Removal::Verbatim))
        }
        Some(_) => notes.push(tr!(
            format!(
                "Kept {}: you changed it, so it is yours now.",
                paths.moss_tmux_conf.display()
            ),
            format!(
                "保留了 {}：你改过它，现在归你了。",
                paths.moss_tmux_conf.display()
            )
        )),
        None => {}
    }
    match read_optional(&paths.starship)? {
        Some(text) if text == STARSHIP_TOML => {
            changes.push(removal(&paths.starship, text, Removal::Verbatim))
        }
        Some(_) => notes.push(tr!(
            format!(
                "Kept your starship config ({}): it is not the one cc-moss installed.",
                paths.starship.display()
            ),
            format!(
                "保留了 starship 配置（{}）：它不是 cc-moss 装的那份。",
                paths.starship.display()
            )
        )),
        None => {}
    }

    if changes.is_empty() {
        println!(
            "{}",
            tr!(
                "Nothing of cc-moss's is left to remove.",
                "cc-moss 加的东西都已经清理干净了。"
            )
        );
        for n in &notes {
            println!("{n}");
        }
    } else if files::apply(&changes, &notes, opts.dry_run, opts.yes, "uninstall")? {
        setup::settle_owned(&changes, None)?;
    } else {
        return Ok(());
    }
    // Our config dir and emptied skill dirs, if our files were all they held. Not on a dry run.
    if !opts.dry_run {
        skills::prune_empty_dirs(&changes);
        if let Some(dir) = paths.moss_tmux_conf.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    app::remove(opts.dry_run, opts.yes)?;
    // The daemon first: while it runs it would lay Moss's home out again and
    // start Moss within a minute.
    daemon::uninstall_step(opts.dry_run)?;
    super::moss::uninstall_step(opts.dry_run)?;

    let state = moss_core::store_dir::state_dir();
    println!(
        "\n{}",
        tr!(
            format!(
                "Your session records stay in {dir}. To delete them as well: rm -rf {dir}\nLast step: remove the cc-moss binary the way you installed it.",
                dir = state.display()
            ),
            format!(
                "会话记录还留在 {dir}。想一起删掉：rm -rf {dir}\n最后一步：按你当初安装的方式卸载 cc-moss 程序本身。",
                dir = state.display()
            )
        )
    );
    Ok(())
}

/// `path` without cc-moss's blocks `tags`; deleted when nothing else is left.
pub(super) fn strip_blocks(path: &Path, tags: &[&str]) -> Result<Option<Change>> {
    let Some(original) = read_optional(path)? else {
        return Ok(None);
    };
    let mut text = original.clone();
    for tag in tags {
        text = managed_block::remove(&text, tag).with_context(|| format!("{}", path.display()))?;
    }
    if text == original {
        return Ok(None);
    }
    if text.is_empty() {
        return Ok(Some(removal(path, original, Removal::WithBackup)));
    }
    Ok(Some(Change {
        path: path.to_path_buf(),
        original: Some(original),
        new_text: text,
        remove: Removal::No,
        link: None,
        done: tr!(
            format!("Removed cc-moss's blocks from {}.", path.display()),
            format!("已从 {} 移除 cc-moss 的配置块。", path.display())
        ),
    }))
}

/// Delete `path`, which holds only cc-moss's text.
fn removal(path: &Path, original: String, how: Removal) -> Change {
    Change {
        path: path.to_path_buf(),
        original: Some(original),
        new_text: String::new(),
        remove: how,
        link: None,
        done: tr!(
            format!("Deleted {}.", path.display()),
            format!("已删除 {}。", path.display())
        ),
    }
}

/// The tools the chosen parts rely on.
pub fn wanted_tools(tmux: bool, starship: bool, aliases: bool) -> Vec<Tool> {
    let mut tools = Vec::new();
    if tmux {
        tools.push(Tool::Tmux);
    }
    if starship {
        tools.push(Tool::Starship);
    }
    if aliases {
        tools.extend([Tool::Eza, Tool::Bat, Tool::Fd]);
    }
    tools
}

/// `CC_MOSS_PLATFORM` (macos, debian, other) wins over detection.
pub fn platform() -> Platform {
    match std::env::var("CC_MOSS_PLATFORM").as_deref() {
        Ok("macos") => Platform::MacOs,
        Ok("debian") => Platform::Debian,
        Ok("other") => Platform::Other,
        _ => Platform::detect(),
    }
}

/// The wanted tools that are not installed.
fn missing_tools(opts: &Options) -> Vec<Tool> {
    wanted_tools(
        opts.wants(Part::Tmux),
        opts.wants(Part::Starship),
        opts.wants(Part::Aliases),
    )
    .into_iter()
    .filter(|t| !installed(*t))
    .collect()
}

/// On the PATH, or in ~/.local/bin, where starship's installer puts it and
/// which this process's PATH may not have yet (a new shell will).
pub fn installed(tool: Tool) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let local = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin"));
    on_path(tool.commands())
        || local.is_some_and(|dir| {
            tool.commands().iter().any(|c| {
                std::fs::metadata(dir.join(c))
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
        })
}

/// Install commands for `tools` on this machine (none without Homebrew on
/// macOS, without sudo for root).
pub fn commands_for(tools: &[Tool]) -> Vec<String> {
    let platform = platform();
    if platform == Platform::MacOs && !on_path(&["brew"]) {
        return Vec::new();
    }
    let commands = install_commands(platform, tools);
    if is_root() {
        without_sudo(commands)
    } else {
        commands
    }
}

/// List what is missing, and install it once the user agrees.
fn install_tools(opts: &Options) -> Result<()> {
    let missing = missing_tools(opts);
    if missing.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = missing.iter().map(|t| t.name()).collect();
    println!(
        "\n{}",
        tr!(
            format!("Still missing: {}.", names.join(", ")),
            format!("还缺这些工具：{}。", names.join("、"))
        )
    );
    let commands = commands_for(&missing);
    if commands.is_empty() {
        println!("{}", manual_install_hint());
        return Ok(());
    }
    for c in &commands {
        println!("  $ {c}");
    }
    if opts.dry_run {
        return Ok(());
    }
    let question = tr!("Install them now?", "现在就装上吗？");
    let refused = tr!(
        "run the commands above yourself, or re-run with --yes",
        "自己运行上面的命令，或者加上 --yes 重新运行"
    );
    if !confirm::ask(opts.yes, question, refused)? {
        println!(
            "{}",
            tr!(
                "Okay. The commands above are all it takes, whenever you like.",
                "好的。什么时候想装了，运行上面的命令就行。"
            )
        );
        return Ok(());
    }
    // Run them all: one package an older system lacks should not stop the rest.
    let mut failed = Vec::new();
    for c in &commands {
        let status = std::process::Command::new("sh").args(["-c", c]).status();
        match status {
            Ok(s) if s.success() => {}
            Ok(s) => failed.push(format!("`{c}` ({s})")),
            Err(e) => failed.push(format!("`{c}` ({e})")),
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    // Only the tools cc-moss's own setup needs make this a failure; an
    // optional one an older system lacks (eza on Debian 12) is a note.
    let core_missing: Vec<&str> = missing_tools(opts)
        .into_iter()
        .filter(|t| t.is_core())
        .map(|t| t.name())
        .collect();
    if !core_missing.is_empty() {
        bail!(tr!(
            format!(
                "could not install {}: {}",
                core_missing.join(", "),
                failed.join("; ")
            ),
            format!(
                "没能装上 {}：{}",
                core_missing.join("、"),
                failed.join("；")
            )
        ));
    }
    println!(
        "{}",
        tr!(
            "Some optional tools are not available here; the aliases that need them stay off. (eza: `cargo install eza`)",
            "有些可选工具这里装不上，用到它们的别名先不生效。（eza 可以用 `cargo install eza` 安装）"
        )
    );
    Ok(())
}

/// What to say when cc-moss cannot install the tools itself.
pub fn manual_install_hint() -> &'static str {
    if platform() == Platform::MacOs {
        tr!(
            "Install Homebrew first (https://brew.sh), then run `cc-moss install` again.",
            "先装好 Homebrew（https://brew.sh），再运行一次 `cc-moss install`。"
        )
    } else {
        tr!(
            "Install them with your package manager, then run `cc-moss doctor`.",
            "用你系统的包管理器装上它们，再运行 `cc-moss doctor` 看看。"
        )
    }
}

pub(super) fn is_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_json_includes_parts_agents_and_missing_tools() {
        let opts = Options {
            dry_run: true,
            yes: false,
            with: Vec::new(),
            skip: vec![Part::App],
            replace_starship: false,
        };
        let v = build_plan_json(&opts).expect("build_plan_json");
        assert_eq!(v["schema"], 1);
        assert!(v["parts"].is_array(), "{v}");
        let agents = v["agents"].as_array().expect("agents array");
        let ids: Vec<&str> = agents.iter().filter_map(|a| a["id"].as_str()).collect();
        assert_eq!(ids, vec!["claude", "agy"]);
        for agent in agents {
            assert!(agent["installed"].is_boolean(), "{agent}");
            assert!(
                agent["path"].is_null() || agent["path"].is_string(),
                "{agent}"
            );
            assert!(
                agent["logged_in"].is_null() || agent["logged_in"].is_boolean(),
                "{agent}"
            );
            assert!(agent["ready"].is_boolean(), "{agent}");
        }
        assert!(v["missing_tools"].is_array(), "{v}");
    }

    #[test]
    fn parse_claude_auth_status_handles_logged_in_and_logged_out() {
        assert_eq!(
            parse_claude_auth_status(r#"{"loggedIn":true,"authMethod":"claude.ai"}"#),
            Some(true)
        );
        assert_eq!(
            parse_claude_auth_status(r#"{"loggedIn":false,"authMethod":"none"}"#),
            Some(false)
        );
        assert_eq!(parse_claude_auth_status("not json"), None);
    }

    #[test]
    fn classify_agy_models_output_distinguishes_ready_login_and_offline() {
        assert_eq!(
            classify_agy_models_output(
                true,
                "Fetching available models...\ngemini-4-neon-high\tGemini 4 Neon (High)\n",
                ""
            ),
            Some(true)
        );
        assert_eq!(
            classify_agy_models_output(
                false,
                "Fetching available models...\n",
                "Error: Please sign in to view available models."
            ),
            Some(false)
        );
        assert_eq!(
            classify_agy_models_output(
                true,
                "gemini-4-neon-high             Gemini 4 Neon (High)\n",
                ""
            ),
            Some(true)
        );
        assert_eq!(
            classify_agy_models_output(false, "", "dial tcp: i/o timeout"),
            None
        );
    }

    #[test]
    fn local_agy_token_and_claude_api_auth_detect_credentials() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_local_agy_token_in(dir.path()));

        let token_file = dir
            .path()
            .join(".gemini/antigravity-cli/antigravity-oauth-token");
        std::fs::create_dir_all(token_file.parent().unwrap()).unwrap();
        std::fs::write(&token_file, "").unwrap();
        assert!(
            !has_local_agy_token_in(dir.path()),
            "empty token file is not signed in"
        );

        std::fs::write(&token_file, "opaque-token-placeholder").unwrap();
        assert!(has_local_agy_token_in(dir.path()));

        let claude_dir = dir.path().join(".claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        assert!(!has_local_claude_api_auth(&claude_dir, dir.path()));

        // 1. `apiKeyHelper` in settings.json
        let claude_settings = claude_dir.join("settings.json");
        std::fs::write(
            &claude_settings,
            r#"{"apiKeyHelper":"/usr/local/bin/helper"}"#,
        )
        .unwrap();
        assert!(has_local_claude_api_auth(&claude_dir, dir.path()));
        std::fs::remove_file(&claude_settings).unwrap();

        // 2. `env.ANTHROPIC_AUTH_TOKEN` in settings.local.json
        let local_settings = claude_dir.join("settings.local.json");
        std::fs::write(
            &local_settings,
            r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"placeholder-token"}}"#,
        )
        .unwrap();
        assert!(has_local_claude_api_auth(&claude_dir, dir.path()));
        std::fs::remove_file(&local_settings).unwrap();

        // 3. Cloud provider flag (`CLAUDE_CODE_USE_BEDROCK`) in settings.json
        std::fs::write(
            &claude_settings,
            r#"{"env":{"CLAUDE_CODE_USE_BEDROCK":"1"}}"#,
        )
        .unwrap();
        assert!(has_local_claude_api_auth(&claude_dir, dir.path()));
        std::fs::remove_file(&claude_settings).unwrap();

        // 4. `primaryApiKey` in ~/.claude.json
        std::fs::write(
            dir.path().join(".claude.json"),
            r#"{"primaryApiKey":"placeholder-key"}"#,
        )
        .unwrap();
        assert!(has_local_claude_api_auth(&claude_dir, dir.path()));
    }

    #[test]
    fn local_agy_token_detects_unified_token_file() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&data_dir).unwrap();
        assert!(!has_local_agy_credentials_in(Some(&data_dir)));
        assert!(!has_local_agy_credentials_in(None));

        let unified = data_dir.join("antigravity-oauth-token-unified");
        std::fs::write(&unified, "").unwrap();
        assert!(
            !has_local_agy_token_in_data_dir(&data_dir),
            "empty unified token file must not count as signed in"
        );
        assert!(!has_local_agy_credentials_in(Some(&data_dir)));

        std::fs::write(&unified, "unified-opaque-token-placeholder").unwrap();
        assert!(has_local_agy_token_in_data_dir(&data_dir));
        assert!(has_local_agy_token_in(dir.path()));
        assert!(has_local_agy_credentials_in(Some(&data_dir)));
    }

    #[test]
    fn probe_agy_logged_in_returns_none_when_offline_or_keychain_locked() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let make_script = |name: &str, body: &str| {
            let p = dir.path().join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };

        let offline_bin = make_script(
            "agy-offline",
            "echo 'dial tcp: lookup oauth2.googleapis.com: no such host' >&2; exit 1",
        );
        let login_req_bin = make_script(
            "agy-login-req",
            "echo 'Error: Please sign in to view available models.' >&2; exit 1",
        );
        let ok_bin = make_script("agy-ok", "echo 'gemini-4-neon-high\tGemini 4 Neon (High)'");

        // Local token present -> immediately Some(true).
        assert_eq!(
            probe_agy_logged_in_inner(&offline_bin, true, None),
            Some(true)
        );
        // Keychain exit 0 -> Some(true).
        assert_eq!(
            probe_agy_logged_in_inner(&offline_bin, false, Some(0)),
            Some(true)
        );
        // Keychain exit 36 (locked) -> indeterminate None (never Some(false)).
        assert_eq!(
            probe_agy_logged_in_inner(&login_req_bin, false, Some(36)),
            None
        );
        // Offline / DNS error from `agy models` -> indeterminate None (never Some(false)).
        assert_eq!(
            probe_agy_logged_in_inner(&offline_bin, false, Some(44)),
            None
        );
        // Missing binary -> indeterminate None.
        assert_eq!(
            probe_agy_logged_in_inner(&dir.path().join("no-such-bin"), false, None),
            None
        );
        // Explicit login-required message -> Some(false).
        assert_eq!(
            probe_agy_logged_in_inner(&login_req_bin, false, Some(44)),
            Some(false)
        );
        // Live models listed -> Some(true).
        assert_eq!(
            probe_agy_logged_in_inner(&ok_bin, false, Some(44)),
            Some(true)
        );
    }
}
