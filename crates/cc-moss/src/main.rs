//! cc-moss: civilizations carry on, so do conversations.

#[cfg(not(unix))]
compile_error!("cc-moss supports macOS and Linux only");

#[macro_use]
mod i18n;
mod cmd;
mod help_zh;
mod pick;
mod reconcile;
mod version;

use clap::{CommandFactory, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "cc-moss",
    about = "Recoverable Claude Code sessions in tmux",
    after_help = "Run `cc-moss` without a command to open the session picker (the `t` shortcut).",
    disable_version_flag = true
)]
struct Cli {
    /// Print version.
    #[arg(short = 'V', long)]
    version: bool,
    /// Without a command, open the session picker (same as `t`).
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// List sessions: interrupted ones first, then running ones.
    Ls {
        /// Include sessions that were closed on purpose.
        #[arg(long)]
        all: bool,
        /// Only archived sessions (they are left out otherwise).
        #[arg(long)]
        archived: bool,
        /// Machine-readable output (schema 1); lists archived sessions too.
        #[arg(long)]
        json: bool,
    },
    /// Classify shell launch arguments without starting a process.
    #[command(hide = true)]
    LaunchMode {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Check working directories without starting a session; success is silent unless --json.
    CheckDirectory {
        /// Return one structured result per path (up to 64 paths).
        #[arg(long)]
        json: bool,
        /// Absolute working directories to check.
        #[arg(required = true)]
        paths: Vec<std::path::PathBuf>,
    },
    /// What just happened to the sessions, oldest first (for apps and scripts).
    Events {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// Only events after this sequence number; without it, the latest 50.
        #[arg(long, value_name = "SEQ")]
        since: Option<i64>,
        /// At most this many events (1 or more).
        #[arg(long, default_value_t = 500, value_name = "N",
              value_parser = clap::value_parser!(u64).range(1..))]
        limit: u64,
        /// Keep streaming new events as they arrive (one JSON object per line with --json).
        #[arg(long)]
        follow: bool,
        /// Only events for one session (name, tmux name, or id prefix).
        #[arg(long, value_name = "TARGET")]
        slot: Option<String>,
    },
    /// Wait until a session becomes idle, stops, or needs attention.
    Wait {
        /// Session name, tmux name, or id prefix.
        target: String,
        /// Condition to wait for: idle (default), stopped, attention, or any.
        #[arg(long, value_enum, default_value_t = cmd::wait::WaitUntil::Idle)]
        until: cmd::wait::WaitUntil,
        /// Maximum time to wait (e.g. 500ms, 30s, 2m, 1h, 60); omit to wait indefinitely.
        #[arg(long, value_name = "DURATION", allow_hyphen_values = true)]
        timeout: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Start a named Claude Code session in its own tmux session.
    New {
        /// Session name; defaults to the directory name.
        name: Option<String>,
        /// Working directory (default: current directory).
        #[arg(short = 'C', long = "dir")]
        dir: Option<std::path::PathBuf>,
        /// Which AI coding agent to start (default: [sessions] default_agent, or claude).
        #[arg(short = 'a', long = "agent", value_enum)]
        agent: Option<AgentArg>,
        /// Which multiplexer backend to host this session in (default: [multiplexer] backend, or tmux).
        #[arg(long = "backend", value_enum)]
        backend: Option<BackendArg>,
        /// Superior session (slot/name) or `moss` under moss-team org hierarchy (Host mode).
        #[arg(long = "parent", value_name = "SLOT|MOSS")]
        parent: Option<String>,
        /// Organization role label for moss-team (e.g. leader, worker, reviewer).
        #[arg(long = "role", value_name = "ROLE")]
        role: Option<String>,
        /// Squad/project group label for moss-team (defaults to directory name).
        #[arg(long = "group", value_name = "GROUP")]
        group: Option<String>,
        /// Establish a lateral peer collaboration link with an existing session (repeatable).
        #[arg(long = "peer", value_name = "SESSION")]
        peer: Vec<String>,
        /// Initial prompt delivered once the new session's TUI is ready (implies --wait-ready).
        #[arg(
            long = "prompt",
            conflicts_with = "prompt_file",
            allow_hyphen_values = true,
            value_name = "TEXT"
        )]
        prompt: Option<String>,
        /// Read initial UTF-8 prompt from a file (max 64 KiB; implies --wait-ready).
        #[arg(long = "prompt-file", conflicts_with = "prompt", value_name = "PATH")]
        prompt_file: Option<std::path::PathBuf>,
        /// Wait until the new session's TUI is ready (and registered in registry.db).
        #[arg(long = "wait-ready")]
        wait_ready: bool,
        /// Maximum time to wait for readiness/registration (e.g. 30s, 2m; default: 45s).
        #[arg(
            long = "ready-timeout",
            value_name = "DURATION",
            allow_hyphen_values = true
        )]
        ready_timeout: Option<String>,
        /// Do not attach to the new session.
        #[arg(long)]
        detach: bool,
        /// Machine-readable receipt for this fresh session (requires --detach unless --prompt/--prompt-file is given).
        #[arg(long)]
        json: bool,
        /// Accepted for compatibility; new sessions never restore an existing name.
        #[arg(long)]
        yes: bool,
        /// Normal mode this time: no bypass, not even one added in the config's default_args.
        #[arg(long, conflicts_with = "bypass")]
        safe: bool,
        /// Explicitly enable bypass permission mode (`--dangerously-skip-permissions`) for Claude or AGY.
        #[arg(long, conflicts_with = "safe")]
        bypass: bool,
        /// Extra arguments for the agent, e.g. `--model opus`; `--` is optional.
        #[arg(last = true)]
        claude_args: Vec<String>,
    },
    /// Install the hooks that register sessions with cc-moss.
    ///
    /// Shows the change to settings as a diff and asks before writing;
    /// a timestamped backup is kept next to the file.
    Setup {
        /// Show the diff only; write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking (required when stdin is not a terminal).
        #[arg(long)]
        yes: bool,
        /// Remove the cc-moss hooks and the `t` alias; everything else stays.
        #[arg(long)]
        uninstall: bool,
        /// Which agent's hooks to manage: all (default), claude, or agy.
        #[arg(long, value_enum, default_value_t = cmd::setup::SetupAgent::All)]
        agent: cmd::setup::SetupAgent,
        /// Settings file to edit [default: ~/.claude/settings.json].
        #[arg(long, value_name = "PATH")]
        settings: Option<std::path::PathBuf>,
        /// zsh startup file to take the old `t` function out of [default: ~/.zshrc].
        #[arg(long, value_name = "PATH")]
        zshrc: Option<std::path::PathBuf>,
        /// Skip installing or removing the bundled `cc-moss-toolkit` skill.
        #[arg(long, conflicts_with = "skills_only")]
        no_skills: bool,
        /// Only install/update (or with --uninstall, remove) the bundled `cc-moss-toolkit` skill.
        #[arg(long, conflicts_with_all = ["settings", "zshrc"])]
        skills_only: bool,
        /// Post-upgrade idempotent reconciliation of managed hooks, toolkit skill, and stale alias links.
        #[arg(long, conflicts_with_all = ["uninstall", "skills_only", "zshrc"])]
        reconcile: bool,
    },
    /// Set up the terminal: hooks, skills, tmux, starship and shell blocks, then the tools they need (and the menubar app on macOS).
    Install {
        /// Also install an optional part: aliases.
        #[arg(long, value_enum, value_name = "PART", hide_possible_values = true)]
        with: Vec<cmd::install::Part>,
        /// Leave a part out: hooks, skills, tmux, starship, shell, app, daemon or aliases.
        #[arg(long, value_enum, value_name = "PART", hide_possible_values = true)]
        skip: Vec<cmd::install::Part>,
        /// Replace an existing starship config with cc-moss's.
        #[arg(long)]
        replace_starship: bool,
        /// Undo install: remove the hooks, blocks and files it added, and the menubar app (macOS).
        #[arg(long, conflicts_with_all = ["with", "skip", "replace_starship"])]
        uninstall: bool,
        /// Show what would change; change nothing.
        #[arg(long)]
        dry_run: bool,
        /// With --dry-run: each part's state as JSON (for the menubar app).
        #[arg(long, requires = "dry_run", conflicts_with = "uninstall")]
        json: bool,
        /// Apply without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Check hooks, aliases, tmux, starship, shell blocks and tools.
    Doctor {
        /// Recreate alias links that are missing or broken.
        #[arg(long)]
        fix: bool,
        /// Facts about every session and the install, for Moss's checkup.
        #[arg(long, conflicts_with = "fix")]
        sessions: bool,
        /// Machine-readable output (schema 1).
        #[arg(long, conflicts_with = "fix")]
        json: bool,
    },
    /// Your own names for cc-moss commands, usable in any shell (`t` is one).
    Alias {
        #[command(subcommand)]
        action: AliasCommand,
    },
    /// Read or change a setting in config.toml (`config set --help` lists them).
    Config {
        #[command(subcommand)]
        action: ConfigCommand,
    },
    /// Look for a new version of cc-moss and install it.
    Update {
        /// Only look; change nothing.
        #[arg(long, conflicts_with = "schedule", group = "update_json_mode")]
        check: bool,
        /// Schedule a drained restart-sentinel upgrade handoff instead of upgrading inline.
        #[arg(long, conflicts_with_all = ["check", "yes"], group = "update_json_mode")]
        schedule: bool,
        /// With --schedule: Slack channel or DM ID for the post-upgrade receipt.
        #[arg(long, requires = "schedule")]
        channel: Option<String>,
        /// With --schedule: Slack parent thread timestamp (`thread_ts`) for the receipt.
        #[arg(long, requires = "schedule")]
        thread: Option<String>,
        /// With --schedule: short reason recorded on the upgrade sentinel.
        #[arg(long, requires = "schedule")]
        reason: Option<String>,
        /// With --check or --schedule: print the answer as JSON.
        #[arg(long, requires = "update_json_mode")]
        json: bool,
        /// Update without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Pick a session, folder or interrupted session (the `t` shortcut).
    Pick {
        /// Start with this search, e.g. `cc-moss pick api`.
        #[arg(value_name = "QUERY")]
        query: Vec<String>,
    },
    /// Bring interrupted sessions back, each in its own tmux session.
    Restore {
        /// Restore without asking.
        #[arg(long)]
        yes: bool,
        /// List what would be restored; change nothing.
        #[arg(long)]
        dry_run: bool,
        /// With --yes: print each session's result as JSON (for the menubar app).
        #[arg(long, requires = "yes", conflicts_with = "dry_run")]
        json: bool,
        /// Explicitly apply the current channel's model when restoring.
        #[arg(long)]
        provider_default: bool,
        /// Use the default config source for this one restore (unset CLAUDE_CONFIG_DIR).
        #[arg(long, value_parser = ["default"], conflicts_with_all = ["config_dir", "provider_default"], requires = "names", group = "restore_config_override")]
        config_source: Option<String>,
        /// Use this absolute, existing config directory for this one restore.
        #[arg(long, conflicts_with_all = ["config_source", "provider_default"], requires = "names", group = "restore_config_override")]
        config_dir: Option<String>,
        /// Refuse this source choice if the recorded source is no longer unknown.
        #[arg(long, requires = "restore_config_override")]
        require_unknown_config: bool,
        /// Replace a source only if this read-only source plan is still current.
        #[arg(long, requires = "restore_config_override")]
        expected_source_revision: Option<String>,
        /// Internal exact current slot/session selection; never resolve by display name.
        #[arg(long, hide = true, requires = "names")]
        exact_slot_id: Option<String>,
        /// Only these sessions (Claude name, tmux name or id prefix).
        names: Vec<String>,
    },
    /// Jump to a session's tmux session.
    Attach {
        /// Session name (Claude name, tmux name or id prefix).
        name: String,
    },
    /// Stop offering sessions for restore.
    Close {
        /// Session names (Claude name, tmux name or id prefix).
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Cleanly stop running sessions without triggering false "session stopped" alerts.
    End {
        /// Session names (session name, tmux name or id prefix).
        #[arg(required = true)]
        names: Vec<String>,
        /// Also move the ended sessions to the archive.
        #[arg(long)]
        archive: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Put away sessions that aren't running: off the list, but you can bring them back.
    Archive {
        /// Session names (Claude name, tmux name or id prefix).
        #[arg(required = true)]
        names: Vec<String>,
        /// End a running session first, if it is idle (its turn is over, nothing typed).
        #[arg(long)]
        end: bool,
        /// With --end: forcefully end even a busy or compact-hung running session before archiving.
        #[arg(long, requires = "end")]
        force: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Start sessions again in place (same tmux pane) to use a new API provider.
    ///
    /// A busy session restarts after its turn, unless --now.
    Restart {
        /// Session names (Claude name, tmux name or id prefix).
        #[arg(required_unless_present_any = ["stale", "stale_binary"])]
        names: Vec<String>,
        /// Every running session the provider switch didn't reach.
        #[arg(long)]
        stale: bool,
        /// Every running session (agy or claude) executing an outdated or unlinked binary.
        #[arg(long)]
        stale_binary: bool,
        /// With --stale-binary: also include sessions that have active in-memory cron jobs (skipped by default).
        #[arg(long, requires = "stale_binary")]
        include_cron: bool,
        /// Restart a busy session right away; its current turn is lost.
        #[arg(long)]
        now: bool,
        /// Apply the model from the session's current channel settings.
        #[arg(long)]
        provider_default: bool,
        /// Cancel a queued restart without stopping the session.
        #[arg(long, conflicts_with_all = ["now", "provider_default", "stale", "stale_binary", "from_queue"])]
        cancel: bool,
        #[arg(long, hide = true)]
        from_queue: bool,
        /// Rebuild this pane, ending its terminal integration and other tasks.
        #[arg(long, requires_all = ["yes", "rebuild_identity"], conflicts_with_all = ["stale", "stale_binary", "cancel", "from_queue", "now"])]
        rebuild_pane: bool,
        /// The complete identity returned by a pty-proxy refusal, unchanged.
        #[arg(long, requires = "rebuild_pane")]
        rebuild_identity: Option<String>,
        /// With --now: don't ask.
        #[arg(long)]
        yes: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Bring archived sessions back into the list.
    Unarchive {
        /// Session names (Claude name, tmux name or id prefix).
        #[arg(required = true)]
        names: Vec<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Show or set a session's notes: what it is doing, where it stopped.
    Note {
        /// Session name (Claude name, tmux name or id prefix).
        name: String,
        /// What the session is for.
        #[arg(long)]
        goal: Option<String>,
        /// Where it stopped / what it waits for.
        #[arg(long)]
        state: Option<String>,
        /// Free-form note.
        text: Option<String>,
        /// Remove all notes.
        #[arg(long, conflicts_with_all = ["goal", "state", "text"])]
        clear: bool,
    },
    /// Send a message to a running session via its durable inbox (supports `<peer>:<slot>`, `#<instance>:<slot>`, or `--raw-immediate`).
    Send {
        /// Target session (`<slot>`, `moss`, `#<instance>:<slot>`, `<peer>:<slot>`, `<peer>#<instance>:<slot>`, or `<peer>/<instance>/<slot>`).
        target: String,
        /// Delivery priority (`urgent` or `normal`; urgent drains first).
        #[arg(long, default_value = "normal", value_name = "LEVEL")]
        priority: String,
        /// Wait up to SECS seconds for the courier to confirm delivery (default 30s if flag given without value).
        #[arg(
            long = "wait-delivered",
            num_args = 0..=1,
            default_missing_value = "30",
            value_name = "SECS"
        )]
        wait_delivered: Option<u64>,
        /// Bypass the durable inbox and type directly into the terminal immediately.
        #[arg(long = "raw-immediate")]
        raw_immediate: bool,
        /// Optional sender display name override.
        #[arg(long, value_name = "NAME")]
        from: Option<String>,
        /// Optional deduplication/folding key (folds pending offline Outbox entries and deduplicates slot inbox).
        #[arg(long = "dedup-key", value_name = "KEY")]
        dedup_key: Option<String>,
        /// Optional monotonic fencing epoch attached to cross-device/cross-instance mesh envelopes.
        #[arg(long, value_name = "EPOCH")]
        epoch: Option<u64>,
        /// Optional watchdog slug scoped to `--epoch` fencing on cross-device/cross-instance envelopes.
        #[arg(long = "watchdog-id", value_name = "ID")]
        watchdog_id: Option<String>,
        /// Fail immediately instead of queueing into the local Outbox when a remote peer is unreachable.
        #[arg(long = "no-queue")]
        no_queue: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// What to send; several lines arrive whole.
        #[arg(last = true, required = true)]
        text: Vec<String>,
    },
    /// Inspect per-slot durable message delivery records.
    Msg {
        #[command(subcommand)]
        action: MsgCommand,
    },
    /// Inspect per-slot durable message inboxes.
    Inbox {
        #[command(subcommand)]
        action: InboxCommand,
    },
    /// Interrupt a running subordinate session (`Escape` + optional follow-up directive).
    Interrupt {
        /// Target session name (Claude name, tmux name, or id prefix).
        target: String,
        /// Optional high-priority follow-up directive queued right after the session becomes idle.
        #[arg(long, allow_hyphen_values = true, value_name = "TEXT")]
        then: Option<String>,
        /// Also send a single Ctrl-C if the session stays busy running a foreground shell command.
        #[arg(long = "abort-shell")]
        abort_shell: bool,
        /// Maximum seconds to wait for the session to become idle (default: 8).
        #[arg(
            long,
            default_value_t = cmd::interrupt::DEFAULT_INTERRUPT_TIMEOUT_SECS,
            value_name = "SECS"
        )]
        timeout: u64,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Trigger `/compact` on an idle subordinate session (with optional focus hint).
    Compact {
        /// Target session name (Claude name, tmux name, or id prefix).
        target: String,
        /// Optional compaction focus instructions appended to `/compact`.
        #[arg(long, allow_hyphen_values = true, value_name = "TEXT")]
        focus: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Move a session running outside tmux into tmux (it quits and resumes there).
    Adopt {
        /// Session name (Claude name, tmux name or id prefix).
        name: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// Say what it would do; change nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Find sessions by what was said in them: what you typed and the replies' text,
    /// never tool output. Local and read-only.
    Find {
        /// Words to look for (case doesn't matter).
        #[arg(required = true, num_args = 1..)]
        words: Vec<String>,
        /// At most this many sessions.
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// The next prompt Claude Code suggests in a session's input (the dim text).
    Suggest {
        /// Session name (Claude name, tmux name or id prefix).
        name: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// The resident cc-moss daemon that launchd keeps running (macOS).
    Daemon {
        #[command(subcommand)]
        action: DaemonCommand,
    },
    /// Moss, the session cc-moss keeps running for you: switch it on or off.
    Moss {
        #[command(subcommand)]
        action: MossCommand,
    },
    /// Questions sessions are waiting on: see them, answer them from here.
    Ask {
        #[command(subcommand)]
        action: AskCommand,
    },
    /// Connect cc-moss to Slack via Socket Mode and manage its credentials.
    Slack {
        #[command(subcommand)]
        action: SlackCommand,
    },
    /// Identify the current managed cc-moss session (read-only).
    Whoami {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Manage the Host-mode organization chart, session hierarchy, and lateral peer links (`moss-team`).
    Team {
        #[command(subcommand)]
        action: TeamCommand,
    },
    /// Manage the bundled global agent toolkit skill (`cc-moss-toolkit` in ~/.claude & ~/.gemini); for Moss's own self-evolving skills, use `cc-moss moss skill`.
    Skill {
        #[command(subcommand)]
        action: ToolkitSkillCommand,
    },
    /// Antigravity (agy) quota per account, the statusline quota tap, and moving sessions to a new login.
    Agy {
        #[command(subcommand)]
        action: AgyCommand,
    },
    /// Switch an agy session's model through its own picker.
    Model {
        #[command(subcommand)]
        action: ModelCommand,
    },
    /// Always-on Host Mac readiness checks and recommended power tuning (read-only).
    Host {
        #[command(subcommand)]
        action: HostCommand,
    },
    /// Inspect and safely upgrade managed agent runtimes (`claude`, `agy`, `tmux`) and environment health.
    Runtime {
        #[command(subcommand)]
        action: RuntimeCommand,
    },
    /// Opt-in Debug Mode and structured Flight Recorder diagnostics (on/off/status/tail/emit/report/bundle/collect/clean).
    Debug {
        #[command(subcommand)]
        action: DebugCommand,
    },
    /// Manage durable agent watchdogs (fencing epochs, 3-strike circuit breaker, and 0-Token Dead-Man's Switch).
    Watch {
        #[command(subcommand)]
        action: WatchCommand,
    },
    /// Manage pure-SSH cross-device peers, local instances, durable Outbox, and pull-on-wake sync.
    Peer {
        #[command(subcommand)]
        action: PeerCommand,
    },
    /// Entry point for agent hooks. Always exits 0.
    #[command(hide = true)]
    Hook {
        /// Agent emitting this hook: claude (default) or agy.
        #[arg(long, value_enum)]
        agent: Option<AgentArg>,
        /// session-start | user-prompt-submit | pre-invocation | post-invocation
        /// | stop | session-end | notification | post-tool-use | pre-tool-use
        /// | permission-request
        event: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum AgentArg {
    Claude,
    Agy,
}

impl From<AgentArg> for moss_core::agent::AgentKind {
    fn from(arg: AgentArg) -> Self {
        match arg {
            AgentArg::Claude => moss_core::agent::AgentKind::Claude,
            AgentArg::Agy => moss_core::agent::AgentKind::Agy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum BackendArg {
    Tmux,
    Rex,
}

impl From<BackendArg> for moss_core::host::BackendKind {
    fn from(arg: BackendArg) -> Self {
        match arg {
            BackendArg::Tmux => moss_core::host::BackendKind::Tmux,
            BackendArg::Rex => moss_core::host::BackendKind::Rex,
        }
    }
}

#[derive(Subcommand)]
enum AgyCommand {
    /// Quota left on each agy account (emails masked) and which one is signed in.
    Quota {
        /// Machine-readable output (same shape as the console's accounts API).
        #[arg(long)]
        json: bool,
        /// Start agy briefly in the background to read the current quota first.
        #[arg(long)]
        refresh: bool,
    },
    /// Install, remove or check the statusline quota tap in agy's settings.
    Statusline {
        #[command(subcommand)]
        action: AgyStatuslineCommand,
    },
    /// Move sessions still on an older agy login onto the current one (idle ones, one at a time).
    Migrate {
        /// Go ahead; without it, only show the plan.
        #[arg(long)]
        yes: bool,
        /// Only these sessions (name or id prefix; repeat or comma-separate).
        #[arg(long, value_name = "NAME", value_delimiter = ',')]
        only: Vec<String>,
        /// Also restart sessions holding in-memory scheduled tasks (they are asked to re-create them).
        #[arg(long)]
        include_cron: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// agy's statusline command: records quota, then runs the previous statusline.
    #[command(hide = true)]
    StatuslineTap {
        /// One-off background reading for `quota --refresh`.
        #[arg(long)]
        probe: bool,
    },
    /// One pass of quota sensing, alerts, failover and queued moves (the daemon runs it).
    #[command(hide = true)]
    Autopilot {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AgyStatuslineCommand {
    /// Put the tap in agy's settings.json, keeping the current statusline as its output.
    Install {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Take the tap out and put the previous statusline back.
    Uninstall {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Whether the tap is installed.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ModelCommand {
    /// Switch an idle agy session to another model (e.g. "Claude Opus 5.5").
    Set {
        /// Session name, tmux name, or id prefix.
        session: String,
        /// The model's name as agy's picker shows it.
        model: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AskCommand {
    /// List the questions sessions are waiting on.
    List {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Answer a question; the session carries on as if you answered in its terminal.
    #[command(group(clap::ArgGroup::new("reply").required(true).multiple(true).args(["choice", "text", "allow", "deny"])))]
    Answer {
        /// The question's id from `cc-moss ask list` (a prefix is enough; 12 characters for a permission).
        id: String,
        /// The option to pick; repeat for several, in question order, or as N:LABEL for question N.
        #[arg(long, value_name = "LABEL")]
        choice: Vec<String>,
        /// Your own answer instead of an option; with several questions, N:TEXT for question N (repeat per question).
        #[arg(long, value_name = "TEXT", conflicts_with_all = ["allow", "deny"])]
        text: Vec<String>,
        /// Let the tool run.
        #[arg(long, conflicts_with_all = ["choice", "deny"])]
        allow: bool,
        /// Don't let the tool run.
        #[arg(long, conflicts_with_all = ["choice"])]
        deny: bool,
        /// With --deny: what to tell Claude instead.
        #[arg(long, requires = "deny")]
        message: Option<String>,
        /// Who is answering (for the app, the daemon and Slack).
        #[arg(long, value_enum, default_value = "cli", hide = true)]
        by: AnswerBy,
        /// Say how it went as one line of JSON (schema 1): `result` is answered, too-late or not-waiting.
        #[arg(long)]
        json: bool,
    },
    /// Say you are here to take questions, so sessions wait for you a while (90 seconds per call).
    Take {
        /// Your name: a-z, 0-9, - and _.
        #[arg(long)]
        name: String,
    },
}

#[derive(Subcommand)]
enum SlackCommand {
    /// Show Slack bridge connection status, workspace, Owner, and Keychain state.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Print the pre-filled Slack App Manifest JSON for api.slack.com/apps.
    Manifest,
    /// Save Slack Bot & App tokens in Keychain and verify connectivity (tokens read from stdin JSON only).
    Connect {
        /// Read {"bot_token","app_token","owner_user_id"} JSON from standard input.
        #[arg(long)]
        stdin_json: bool,
    },
    /// Remove saved Slack tokens from Keychain and disable the Slack bridge.
    Disconnect,
    /// Verify stored Slack tokens against auth.test, apps.connections.open, and Owner users.info.
    Test {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Read bounded, channel-locked Slack channel or thread history on demand.
    History {
        /// Slack channel/group ID (C.../G...); Plane B workers default to and are locked to their bound channel.
        #[arg(long, value_name = "CHANNEL_ID")]
        channel: Option<String>,
        /// Optional thread root timestamp (`thread_ts`) to inspect replies inside one thread.
        #[arg(long, value_name = "TS")]
        thread: Option<String>,
        /// Lookback window (e.g. 2h, 24h, 7d; default 24h, max 30d).
        #[arg(long, value_name = "DURATION")]
        since: Option<String>,
        /// Paginate earlier messages strictly before this Slack timestamp.
        #[arg(long, value_name = "TS")]
        before: Option<String>,
        /// Maximum number of messages to return (1..=30, default 20).
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
        /// Optional case-insensitive keyword filter (scans up to 3 pages / 150 raw messages).
        #[arg(long, value_name = "KEYWORD")]
        query: Option<String>,
        /// Machine-readable JSON output (includes `untrusted: true`, `has_more`, `next_before_ts`).
        #[arg(long)]
        json: bool,
    },
    /// List cached Slack workspace members, channels, and local avatar paths.
    Directory {
        /// Fetch a bounded live refresh of workspace members, channels, and avatars from Slack.
        #[arg(long)]
        refresh: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum HostCommand {
    /// Read-only check of always-on Host Mac readiness (power, keep-awake, LaunchAgent, FileVault, TCC, agents).
    Check {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Print the recommended `sudo pmset` command for an always-on Host Mac (never runs sudo).
    Tune {
        /// Print the recommended command and flag explanations without making any changes.
        #[arg(long)]
        print: bool,
    },
}

#[derive(Subcommand)]
enum DebugCommand {
    /// Enable opt-in Debug Mode with optional TTL expiry and module allowlist.
    On {
        /// Auto-expiry duration (e.g. 1h, 24h, 7d, or never/off/0).
        #[arg(long, default_value = "7d", value_name = "DURATION")]
        ttl: String,
        /// Comma-separated component allowlist (e.g. slack,courier,org); omit for all components.
        #[arg(long, value_name = "CSV")]
        modules: Option<String>,
        /// Allow redacted, truncated (<=240 char) snippet fields in flight-recorder events.
        #[arg(long)]
        include_snippets: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Disable opt-in Debug Mode (always-on warn/error anomaly capture stays active).
    Off {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Show live Debug Mode state, TTL remaining, disk usage, and 24h anomaly counts.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Read or stream filtered Flight Recorder events.
    Tail {
        /// Filter to one component (e.g. slack, courier, org, guard, web).
        #[arg(long, value_name = "COMPONENT")]
        component: Option<String>,
        /// Minimum severity level: debug, info, warn, or error.
        #[arg(long, value_name = "LEVEL")]
        level: Option<String>,
        /// Filter to one ULID trace/correlation ID.
        #[arg(long, value_name = "TRACE_ID")]
        trace: Option<String>,
        /// Filter to one session slot ID.
        #[arg(long, value_name = "SLOT_ID")]
        slot: Option<String>,
        /// Maximum number of recent events to print initially.
        #[arg(short = 'n', long = "lines", default_value_t = 50, value_name = "N")]
        lines: usize,
        /// Keep streaming new events as they are written to the Flight Recorder.
        #[arg(long)]
        follow: bool,
        /// Output one JSON object per line (JSONL).
        #[arg(long)]
        json: bool,
    },
    /// Record one structured event into the Flight Recorder (for apps, hooks, and scripts).
    Emit {
        /// Component name (e.g. app, slack, courier, hook).
        #[arg(long, value_name = "COMPONENT")]
        component: String,
        /// Severity level: debug, info, warn, or error.
        #[arg(long, value_name = "LEVEL")]
        level: String,
        /// Short snake_case event name.
        #[arg(long, value_name = "EVENT")]
        event: String,
        /// Optional correlation/trace ID.
        #[arg(long, value_name = "TRACE_ID")]
        trace: Option<String>,
        /// Optional session slot ID.
        #[arg(long, value_name = "SLOT_ID")]
        slot: Option<String>,
        /// Optional decision outcome (e.g. allow, skip, defer, deny, route, deliver).
        #[arg(long, value_name = "DECISION")]
        decision: Option<String>,
        /// Optional human-readable reason (automatically redacted).
        #[arg(long, allow_hyphen_values = true, value_name = "REASON")]
        reason: Option<String>,
        /// Optional operation latency in milliseconds.
        #[arg(long, value_name = "MS")]
        duration_ms: Option<u64>,
        /// Optional structured JSON metadata object (automatically redacted).
        #[arg(long, allow_hyphen_values = true, value_name = "JSON")]
        data: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Build an aggregated diagnostic report over a recent time window.
    Report {
        /// Lookback window (e.g. 1h, 24h, 7d).
        #[arg(long, default_value = "24h", value_name = "DURATION")]
        since: String,
        /// Also save the rendered Markdown report under the logs `reports/` directory.
        #[arg(long)]
        save: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Export a redacted diagnostic bundle (.zip on macOS, .tar.gz fallback) with 0600 permissions.
    Bundle {
        /// Lookback window for flight-recorder events (e.g. 1h, 24h, 7d).
        #[arg(long, default_value = "24h", value_name = "DURATION")]
        since: String,
        /// Destination archive path (defaults to `<log_dir>/bundles/cc-moss-diag-<host>-<ts>.zip`).
        #[arg(long, value_name = "PATH")]
        out: Option<std::path::PathBuf>,
        /// Optional macOS `log show` text file to redact and include as `macos-oslog.txt` (max 2 MiB).
        #[arg(long, value_name = "PATH")]
        oslog: Option<std::path::PathBuf>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Collect diagnostic reports (and optionally bundles) across multiple SSH hosts in parallel.
    Collect {
        /// Comma-separated SSH host aliases or `user@host` targets.
        #[arg(long, allow_hyphen_values = true, value_name = "HOSTS")]
        hosts: String,
        /// Lookback window (e.g. 1h, 24h, 7d).
        #[arg(long, default_value = "24h", value_name = "DURATION")]
        since: String,
        /// Also generate and download each host's diagnostic bundle via scp.
        #[arg(long)]
        bundles: bool,
        /// Local directory for downloaded fleet bundles.
        #[arg(long, value_name = "DIR")]
        out: Option<std::path::PathBuf>,
        /// Machine-readable JSON array output.
        #[arg(long)]
        json: bool,
    },
    /// Prune Flight Recorder logs (and optionally saved bundles and reports).
    Clean {
        /// Keep logs from the last N days (`0` removes all flight-recorder files).
        #[arg(long, default_value_t = 0, value_name = "DAYS")]
        keep_days: u32,
        /// Also prune files under `bundles/` and `reports/`.
        #[arg(long)]
        include_bundles: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum WatchCommand {
    /// Register (or re-register with bumped epoch) a durable watchdog.
    Register {
        /// Unique watchdog slug (1..=64 ASCII [a-zA-Z0-9._-], starting with letter or digit).
        id: String,
        /// Operating mode: fleet (default), supervisor, or audit.
        #[arg(long, value_enum, default_value_t = cmd::watch::WatchModeArg::Fleet)]
        mode: cmd::watch::WatchModeArg,
        /// Expected heartbeat interval (e.g. 300s, 10m, 1h, 300; minimum 10s).
        #[arg(long, default_value = "300s", value_name = "DURATION")]
        interval: String,
        /// Dead-man deadline multiplier (`deadline = interval * grace`, clamped 1.2..=10.0).
        #[arg(
            long,
            default_value_t = moss_core::watchdog::DEFAULT_GRACE_MULTIPLIER,
            value_name = "MULTIPLIER"
        )]
        grace: f64,
        /// Consecutive `fail` verdicts before opening the circuit breaker (clamped 1..=20).
        #[arg(
            long = "max-strikes",
            default_value_t = moss_core::watchdog::DEFAULT_MAX_STRIKES,
            value_name = "N"
        )]
        max_strikes: u32,
        /// Owning session name/id (auto-detected via `whoami` / `CC_MOSS_SLOT_ID` when omitted).
        #[arg(long, value_name = "SLOT")]
        slot: Option<String>,
        /// Optional probe command description recorded with this watchdog.
        #[arg(long, value_name = "CMD")]
        probe: Option<String>,
        /// Optional free-form note describing what this watchdog monitors.
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Report a heartbeat verdict, enforce fencing epoch, and evaluate alert & breaker gates.
    Heartbeat {
        /// Watchdog ID slug.
        id: String,
        /// Probe verdict: ok (default), warn, fail, or recovered.
        #[arg(long, value_enum, default_value_t = cmd::watch::WatchVerdictArg::Ok)]
        verdict: cmd::watch::WatchVerdictArg,
        /// Concise one-line probe summary.
        #[arg(long, allow_hyphen_values = true, value_name = "TEXT")]
        summary: Option<String>,
        /// Deduplication fingerprint key for repeated `warn` / `fail` alerts.
        #[arg(long, value_name = "KEY")]
        fingerprint: Option<String>,
        /// Deduplication cooldown window for identical fingerprints (default: 30m).
        #[arg(long, value_name = "DURATION")]
        cooldown: Option<String>,
        /// Expected fencing token (`epoch`); mismatches reject stale/split-brain holders.
        #[arg(long, value_name = "EPOCH")]
        epoch: Option<u64>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Show live watchdog status with computed `age_secs`, `deadline_secs`, and `is_overdue`.
    Status {
        /// Optional watchdog ID (shows that record even if completed).
        id: Option<String>,
        /// Filter to watchdogs bound to one session name or slot ID.
        #[arg(long, value_name = "SLOT")]
        slot: Option<String>,
        /// Include completed watchdogs when listing all.
        #[arg(long)]
        all: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Atomically hand off a watchdog to another session and increment its fencing `epoch`.
    Handoff {
        /// Watchdog ID slug.
        id: String,
        /// New owning session name or slot ID.
        #[arg(long, value_name = "SLOT")]
        to: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Pause a watchdog so the Dead-Man's Switch ignores it until resumed.
    Pause {
        /// Watchdog ID slug.
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Resume a paused, stale, or tripped watchdog (bumps `epoch`).
    Resume {
        /// Watchdog ID slug.
        id: String,
        /// Clear consecutive failure strikes and close a tripped `circuit_open` breaker.
        #[arg(long = "reset-breaker")]
        reset_breaker: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Mark a watchdog as completed and cleanly disarm the Dead-Man's Switch.
    Complete {
        /// Watchdog ID slug.
        id: String,
        /// Optional final completion summary.
        #[arg(long, allow_hyphen_values = true, value_name = "TEXT")]
        summary: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Permanently remove a watchdog record from the registry.
    Remove {
        /// Watchdog ID slug.
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum AnswerBy {
    Cli,
    Desktop,
    Slack,
    Moss,
}

impl From<AnswerBy> for moss_core::ask::By {
    fn from(by: AnswerBy) -> Self {
        match by {
            AnswerBy::Cli => moss_core::ask::By::Cli,
            AnswerBy::Desktop => moss_core::ask::By::Desktop,
            AnswerBy::Slack => moss_core::ask::By::Slack,
            AnswerBy::Moss => moss_core::ask::By::Moss,
        }
    }
}

#[derive(Subcommand)]
enum AliasCommand {
    /// List your aliases and whether each one works.
    Ls {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Add an alias, or change what it runs.
    ///
    /// `cc-moss alias add tn new` makes `tn login-page` run
    /// `cc-moss new login-page`, in any shell, right away. One quoted
    /// argument is read as command text: `cc-moss alias add tback "restore --yes"`.
    /// Put --force and --json before the name.
    Add {
        /// Use the name even if it is already a command on your PATH.
        #[arg(long)]
        force: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// The alias: a-z, 0-9, - and _.
        name: String,
        /// The cc-moss command it runs, with arguments.
        #[arg(required = true, num_args = 1.., trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Remove an alias and its link.
    Rm {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// The alias to remove.
        name: String,
    },
}

#[derive(Subcommand)]
enum DaemonCommand {
    /// Run in the foreground; this is what launchd starts.
    Run,
    /// Have launchd start the daemon, setting it up if needed.
    Start,
    /// Stop the daemon; it stays off, across logins too, until `start`.
    Stop,
    /// Restart the daemon under launchd without stopping Moss sessions.
    Restart,
    /// Whether the daemon is running, since when, and which version.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum MossCommand {
    /// Switch Moss on; the daemon starts it and keeps it running.
    Start,
    /// Switch Moss off and end it; it stays off until `start`.
    Stop,
    /// Stop Moss (if running), lay out its home for the configured backend, and start it again.
    Restart {
        /// Hand off a drained Moss-only restart to the daemon via restart-sentinel.
        #[arg(long)]
        handoff: bool,
        /// With --handoff: Slack channel or DM ID for the post-restart receipt.
        #[arg(long, requires = "handoff")]
        channel: Option<String>,
        /// With --handoff: Slack parent thread timestamp (`thread_ts`) for the receipt.
        #[arg(long, requires = "handoff")]
        thread: Option<String>,
        /// With --handoff: short reason recorded on the restart sentinel.
        #[arg(long, requires = "handoff")]
        reason: Option<String>,
        /// With --handoff: seconds to wait for an in-flight turn to drain before restarting.
        #[arg(long, requires = "handoff")]
        drain_secs: Option<u64>,
        /// With --handoff: machine-readable output (schema 1).
        #[arg(long, requires = "handoff")]
        json: bool,
    },
    /// Open Moss's own window (its tmux session) in this terminal, to see
    /// what it shows or answer what it asks.
    Attach,
    /// Whether Moss is on and running, since when, and how often it restarted.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Sanitized read-only diagnosis of a session (status, recent events, redacted tmux tail and hook errors).
    Inspect {
        /// Session name, slot id, or id prefix.
        session: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// Number of tmux pane lines to include (default 30, 1..=80).
        #[arg(long, default_value_t = moss_core::moss::inspect::DEFAULT_LINES)]
        lines: usize,
    },
    /// What Moss asks the daemon to do for it (its sandbox can't reach your
    /// sessions); `restore`, `forget`, `end`, `archive`, `purge`, `restart`,
    /// `adopt`, `send`, `new`, and `team-*` need your go-ahead in Steward mode.
    #[command(hide = true)]
    Act {
        /// setup-fix | sync-names | sync-name | name | forget-gone | archive | archive-idle
        /// | unarchive | note | inspect | restart-cancel | restore | forget | end
        /// | restart | adopt | send | new | purge | purge-archived | find
        /// | team-enroll | team-unenroll | team-parent | team-role | team-group
        /// | team-link | team-unlink | team-handoff
        action: String,
        /// The session/directory and any action arguments.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
        /// For `new`: which agent backend to launch (`claude` or `agy`).
        #[arg(long)]
        agent: Option<String>,
        /// For `new`: session name.
        #[arg(long)]
        name: Option<String>,
        /// For `inspect`: number of tmux pane lines to include (1..=80).
        #[arg(long)]
        lines: Option<usize>,
        /// For `new`/`send`/`restore`: originating Slack channel ID for completion callback.
        #[arg(long)]
        origin_channel: Option<String>,
        /// For `new`/`send`/`restore`: originating Slack thread timestamp (`thread_ts`).
        #[arg(long)]
        origin_thread: Option<String>,
        /// For `new`/`send`/`restore`: concise delegated task summary.
        #[arg(long)]
        summary: Option<String>,
        /// The id of your message that said yes.
        #[arg(long)]
        because: Option<String>,
        /// Wait for the result and print it as JSON.
        #[arg(long)]
        wait: bool,
    },
    /// Moss's apiKeyHelper: the user's API key from their Claude Code
    /// settings, for Claude Code only.
    #[command(hide = true)]
    ProviderKey,
    /// Say something to Moss; its reply shows in `moss chat` and the panel.
    Say {
        /// Print the message's id as JSON (schema 1).
        #[arg(long)]
        json: bool,
        /// What to say; several lines arrive whole.
        #[arg(last = true, required = true)]
        text: Vec<String>,
    },
    /// The conversation with Moss so far.
    Chat {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// How many of the latest messages.
        #[arg(long, default_value_t = moss_core::moss::chat::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Replace Moss's identity, soul or notes about you with new text (from
    /// standard input or --from; what /moss-profile uses), or roll back a snapshot
    /// (`cc-moss moss profile rollback <user|soul|identity>`).
    #[command(hide = true)]
    Profile {
        /// `identity` | `soul` | `user` | `rollback`
        name: String,
        /// Target file (`user` | `soul` | `identity`) when `name` is `rollback`.
        target: Option<String>,
        /// Read the new text from this file instead of standard input.
        #[arg(long)]
        from: Option<std::path::PathBuf>,
        /// Machine-readable output (schema 1, used with `rollback`).
        #[arg(long)]
        json: bool,
    },
    /// Inspect or tune Moss's 4-dial personality & emotional tone profile.
    Persona {
        /// Machine-readable output (schema 1) when invoked without a subcommand.
        #[arg(long)]
        json: bool,
        #[command(subcommand)]
        action: Option<PersonaCommand>,
    },
    /// Submit or manage `%learn` 1-Tap evolution proposals (`evolve-proposals/`).
    Evolve {
        #[command(subcommand)]
        action: EvolveCommand,
    },
    /// Moss's 4-pillar brain: persona/roles, scoped FTS5 memory, knowledge base, and contacts.
    Brain {
        #[command(subcommand)]
        action: BrainCommand,
    },
    /// Deliver a document, report, chart, or interactive HTML file to Slack via the smart router.
    Deliver {
        /// Path to the local artifact file to deliver.
        file: std::path::PathBuf,
        /// Target Slack channel or DM ID (`C...`, `G...`, `D...`).
        #[arg(long)]
        channel: String,
        /// Optional Slack parent thread timestamp (`thread_ts`).
        #[arg(long)]
        thread: Option<String>,
        /// Optional 1–3 line plain-language takeaway posted alongside the artifact.
        #[arg(long)]
        teaser: Option<String>,
        /// Optional display title for the Canvas or uploaded file.
        #[arg(long)]
        title: Option<String>,
        /// Optional raster preview image (`.png`/`.jpg`/`.webp`) paired with an `.html` artifact (auto-captured when omitted).
        #[arg(long)]
        preview: Option<std::path::PathBuf>,
        /// Deliver Markdown via native Slack Canvas (`canvases.create`, with `.md` fallback) instead of Visual Brief PNG.
        #[arg(long, conflicts_with = "as_file")]
        canvas: bool,
        /// Skip Visual Brief PNG and Slack Canvas and upload directly as a regular Slack file (`files.uploadV2`).
        #[arg(long = "as-file", alias = "no-canvas")]
        as_file: bool,
        /// Wait up to 30s for the daemon Slack bridge to settle the outbox delivery receipt.
        #[arg(long)]
        wait: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Publish an agent-authored native Slack loading status (`--status`), mid-turn update (`--say`), or structured plan card (`--plan` / `--task`).
    Progress {
        /// Short natural status text rendered in Slack's native loading bar (no chat message).
        #[arg(long)]
        status: Option<String>,
        /// Genuine mid-turn update posted in your own voice to the active Slack thread.
        #[arg(long)]
        say: Option<String>,
        /// Optional title for a live collapsible Slack Block Kit `plan` card.
        #[arg(long)]
        plan: Option<String>,
        /// Repeatable task step upsert formatted as `<id>:<pending|in_progress|complete|error>:<title>`.
        #[arg(long = "task")]
        tasks: Vec<String>,
        /// Optional explicit Slack channel/DM ID (`C...`/`G...`/`D...`); defaults to the active turn.
        #[arg(long)]
        channel: Option<String>,
        /// Optional explicit Slack parent thread timestamp (`thread_ts`); defaults to the active turn.
        #[arg(long)]
        thread: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Manage Moss's persistent user skills (`skills-user/`), proposals, approvals, and rollbacks (for the global `cc-moss-toolkit` skill, use `cc-moss skill`).
    Skill {
        #[command(subcommand)]
        action: SkillCommand,
    },
    /// Manage isolated Cron jobs (`cron/jobs.json`) for scheduled probes and agent turns.
    Cron {
        #[command(subcommand)]
        action: CronCommand,
    },
    /// Inspect deterministic 0-Token background patrol status, pending notices, and delegations.
    Patrol {
        #[command(subcommand)]
        action: PatrolCommand,
    },
    /// List and revoke ephemeral per-session capability grants (Owner terminal only).
    Grant {
        #[command(subcommand)]
        action: GrantCommand,
    },
    /// Manage Moss's 4-column Digital Employee Todos Kanban board (backlog/doing/review/done).
    Todo {
        #[command(subcommand)]
        action: TodoCommand,
    },
    /// Open or serve the embedded localhost Web Console (`127.0.0.1`).
    Web {
        /// Print the authenticated localhost URL without opening a browser.
        #[arg(long)]
        print_url: bool,
        /// Do not open a browser; print the authenticated localhost URL instead.
        #[arg(long)]
        no_open: bool,
        /// Rotate `<state>/daemon/web-token` before opening or printing the URL.
        #[arg(long)]
        rotate_token: bool,
        /// Override the loopback port (`1024..=65535`, or `0` with `--serve` for an ephemeral port).
        #[arg(long)]
        port: Option<u16>,
        /// Run the embedded Web Console HTTP/SSE server in the foreground until signaled.
        #[arg(long)]
        serve: bool,
    },
    /// Inspect Owner DM feedback statistics (read-only; blocked for channel workers and subtasks).
    Feedback {
        #[command(subcommand)]
        action: FeedbackCommand,
    },
    /// Add or remove a Slack emoji reaction on a specific message timestamp.
    React {
        /// Target Slack channel or DM ID (`C...`, `G...`, `D...`).
        #[arg(long)]
        channel: String,
        /// Target Slack message timestamp (`<digits>.<digits>`).
        #[arg(long)]
        ts: String,
        /// Slack emoji short name (e.g. `white_check_mark`, `eyes`, `thumbsup`).
        #[arg(long)]
        emoji: String,
        /// Remove the reaction instead of adding it.
        #[arg(long)]
        remove: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Inspect, configure, or run Moss Dream idle sleep-time consolidation & self-evolution.
    Dream {
        #[command(subcommand)]
        action: Box<DreamCommand>,
    },
}

#[derive(Subcommand)]
enum DreamCommand {
    /// Show Moss Dream configuration, run state, live idle-window eligibility, and latest report.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Run a Moss Dream consolidation cycle now (deterministic Stage 1 plus optional isolated reflection).
    Run {
        /// Bypass active-turn / eligibility gates and run immediately.
        #[arg(long)]
        force: bool,
        /// Audit only without modifying files, contacts, or state.
        #[arg(long)]
        dry_run: bool,
        /// Run Stage-1 deterministic collectors only without spawning isolated LLM reflection.
        #[arg(long)]
        no_llm: bool,
        /// Restrict to one module: memory | voice | colleagues | ops.
        #[arg(long, value_name = "MODULE")]
        module: Option<String>,
        /// Suppress Morning Digest delivery to Slack Owner DM for this run.
        #[arg(long)]
        no_digest: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// List recent Moss Dream run reports (newest first).
    History {
        /// Maximum number of recent runs to list (default 10).
        #[arg(long, default_value_t = 10, value_name = "N")]
        limit: usize,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Persist `[moss.dream]` schedule, quiet-idle threshold, digest, and per-module settings.
    Config {
        /// Enable scheduled Moss Dream cycles.
        #[arg(long, conflicts_with = "disable")]
        enable: bool,
        /// Disable scheduled Moss Dream cycles.
        #[arg(long, conflicts_with = "enable")]
        disable: bool,
        /// Local hour window in `START-END` form (e.g. `2-6` or `23-5`).
        #[arg(long, value_name = "START-END")]
        window: Option<String>,
        /// Minimum quiet idle minutes since last human activity (5..=720).
        #[arg(long, value_name = "MINS")]
        min_idle: Option<u32>,
        /// Minimum hours between scheduled Dream runs (1..=168).
        #[arg(long, value_name = "HOURS")]
        min_interval: Option<u32>,
        /// Toggle Morning Digest delivery to Owner DM (`on` or `off`).
        #[arg(long, value_name = "on|off")]
        digest: Option<String>,
        /// Toggle Memory & Space module (`on` or `off`).
        #[arg(long, value_name = "on|off")]
        module_memory: Option<String>,
        /// Toggle Slack Voice module (`on` or `off`).
        #[arg(long, value_name = "on|off")]
        module_voice: Option<String>,
        /// Toggle Colleague Intelligence module (`on` or `off`).
        #[arg(long, value_name = "on|off")]
        module_colleagues: Option<String>,
        /// Toggle Fleet & Ops Retro module (`on` or `off`).
        #[arg(long, value_name = "on|off")]
        module_ops: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum FeedbackCommand {
    /// Summarize recent Owner DM reply feedback (thumbs up/down, reason tags, length stats).
    Summary {
        /// Lookback window in days (accepts `7` or `7d`, default `7`).
        #[arg(long, default_value = "7")]
        since: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TodoCommand {
    /// List todos on the 4-column Kanban board, optionally filtered by column.
    List {
        /// Filter to one column: backlog | doing | review | done.
        #[arg(long)]
        column: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Add a new todo item to the Kanban board.
    Add {
        /// Short single-line task title (max 240 chars).
        title: String,
        /// Optional multi-line description.
        #[arg(long)]
        desc: Option<String>,
        /// Priority: P0 | P1 (default) | P2.
        #[arg(long)]
        prio: Option<String>,
        /// Initial column: backlog (default) | doing | review | done.
        #[arg(long)]
        column: Option<String>,
        /// Source label (e.g. "Owner DM", "0-Token Patrol", "Owner CLI").
        #[arg(long)]
        source: Option<String>,
        /// Tag(s) attached to this todo (repeatable or comma-separated).
        #[arg(long = "tag")]
        tag: Vec<String>,
        /// Checklist step(s) attached to this todo (repeatable).
        #[arg(long = "step")]
        step: Vec<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Move a todo to another column (or reorder within a column).
    Move {
        /// Todo ID (e.g. TD-001).
        id: String,
        /// Target column: backlog | doing | review | done.
        column: String,
        /// Optional 0-based position inside the target column.
        #[arg(long)]
        order: Option<u32>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Edit fields, link an agent/slot or outbox artifact, or toggle a checklist step.
    Edit {
        /// Todo ID (e.g. TD-001).
        id: String,
        /// Replace the task title.
        #[arg(long)]
        title: Option<String>,
        /// Replace the task description.
        #[arg(long)]
        desc: Option<String>,
        /// Change priority: P0 | P1 | P2.
        #[arg(long)]
        prio: Option<String>,
        /// Link or clear agent backend (`agy`, `claude`, or `none`).
        #[arg(long)]
        agent: Option<String>,
        /// Link or clear active session slot (`<slot>` or `none`).
        #[arg(long)]
        slot: Option<String>,
        /// Append a safe relative `outbox/` artifact path (repeatable).
        #[arg(long = "artifact")]
        artifact: Vec<String>,
        /// Toggle done state on 0-based checklist step index.
        #[arg(long)]
        toggle_step: Option<usize>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Mark a todo done (moves it into the `done` column and stamps `completed_at`).
    Done {
        /// Todo ID (e.g. TD-001).
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Remove a todo permanently by ID.
    Rm {
        /// Todo ID (e.g. TD-001).
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum MsgCommand {
    /// Inspect the delivery status of a per-slot inbox message by ID.
    Status {
        /// Message ID (ULID returned by `cc-moss send`).
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PeerCommand {
    /// List configured SSH peers, local instances, and pending Outbox counts.
    List {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Measure SSH RTT and verify remote `cc-moss --version` reachability.
    Ping {
        /// Configured peer slug under `[peers.<name>]`.
        peer: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// List sessions on a remote peer by proxying `cc-moss ls --json` over SSH.
    Ls {
        /// Configured peer slug under `[peers.<name>]`.
        peer: String,
        /// Include closed sessions on the remote peer.
        #[arg(long)]
        all: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Inspect pending local Outbox envelopes queued for offline peer(s).
    Outbox {
        /// Optional peer slug filter; omit to list across all peers.
        peer: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Flush queued local Outbox envelopes to reachable peer(s), dropping permanently rejected poison pills.
    Flush {
        /// Optional peer slug to flush; omit to flush all peers with queued messages.
        peer: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Pull pending Outbox messages waiting for this device from a remote peer and ingest them locally.
    Pull {
        /// Configured peer slug to pull waiting envelopes from.
        peer: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Export pending local Outbox envelopes addressed to a specific remote device (used by `peer pull`).
    OutboxExport {
        /// Target device or peer slug requesting its waiting envelopes.
        #[arg(long = "for", value_name = "DEVICE")]
        for_device: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Acknowledge and remove delivered Outbox envelope IDs for a remote device (used by `peer pull`).
    OutboxAck {
        /// Target device or peer slug acknowledging envelopes.
        #[arg(long = "for", value_name = "DEVICE")]
        for_device: String,
        /// Comma-separated list of `msg_id` slugs to acknowledge.
        #[arg(long, value_name = "IDS")]
        ids: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Show live P2P WebSocket Mesh status, isolated zones, peer RTTs, and Keychain PSK readiness.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Generate or import a 32-byte per-peer PSK into the OS Keychain and optionally set zone / ws_url.
    Pair {
        /// Peer slug under `[peers.<name>]`.
        peer: String,
        /// Optional isolated zone slug (e.g. `home`, `office`).
        #[arg(long, value_name = "ZONE")]
        zone: Option<String>,
        /// Optional P2P WebSocket URL (e.g. `ws://100.64.0.2:17421/mesh`).
        #[arg(long, value_name = "URL")]
        ws_url: Option<String>,
        /// Read an existing PSK from stdin instead of generating a new random key.
        #[arg(long)]
        psk_stdin: bool,
        /// Print the stored PSK to stdout so it can be piped to the remote peer.
        #[arg(long)]
        print_psk: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum InboxCommand {
    /// List queued (or all) durable per-slot inbox messages.
    List {
        /// Optional target session name or slot ID; omit to list across all slots.
        target: Option<String>,
        /// Include delivered, expired, and failed records in addition to pending messages.
        #[arg(long)]
        all: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Ingest a cross-device or cross-instance mesh envelope through the embedded zero-trust IngressGuard.
    Ingest {
        /// Provenance peer slug claimed by the SSH transport (must match envelope `from_device`).
        #[arg(long = "from-peer", value_name = "PEER")]
        from_peer: Option<String>,
        /// Evaluate ingress against `[instances.*]` local-instance allowlists instead of `[peers.*]`.
        #[arg(long = "local-instance")]
        local_instance: bool,
        /// Read envelope JSON from a regular file (opened with `O_NOFOLLOW`) instead of stdin.
        #[arg(long, value_name = "PATH")]
        envelope: Option<std::path::PathBuf>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum CronExecutionArg {
    Isolated,
    TwoStage,
    RollingWorker,
    Session,
}

impl From<CronExecutionArg> for moss_core::proactive::CronExecution {
    fn from(arg: CronExecutionArg) -> Self {
        match arg {
            CronExecutionArg::Isolated => Self::Isolated,
            CronExecutionArg::TwoStage => Self::TwoStage,
            CronExecutionArg::RollingWorker => Self::RollingWorker,
            CronExecutionArg::Session => Self::LegacySession,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum CronEffortArg {
    Low,
    Medium,
    High,
}

impl CronEffortArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum CronDeliveryArg {
    Slack,
    Brain,
    EscalateMoss,
}

impl From<CronDeliveryArg> for moss_core::proactive::CronDelivery {
    fn from(arg: CronDeliveryArg) -> Self {
        match arg {
            CronDeliveryArg::Slack => Self::Slack,
            CronDeliveryArg::Brain => Self::Brain,
            CronDeliveryArg::EscalateMoss => Self::EscalateMoss,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum CronFailureDeliveryArg {
    Local,
    OwnerDm,
    Channel,
}

impl From<CronFailureDeliveryArg> for moss_core::proactive::CronFailureDelivery {
    fn from(arg: CronFailureDeliveryArg) -> Self {
        match arg {
            CronFailureDeliveryArg::Local => Self::Local,
            CronFailureDeliveryArg::OwnerDm => Self::OwnerDm,
            CronFailureDeliveryArg::Channel => Self::Channel,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum CronCatchUpArg {
    Skip,
    RunOnce,
}

impl From<CronCatchUpArg> for moss_core::proactive::CronCatchUpPolicy {
    fn from(arg: CronCatchUpArg) -> Self {
        match arg {
            CronCatchUpArg::Skip => Self::Skip,
            CronCatchUpArg::RunOnce => Self::RunOnce,
        }
    }
}

#[derive(Subcommand)]
enum CronCommand {
    /// List configured isolated Cron jobs from `cron/jobs.json`.
    List {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Add an isolated Cron job (`--prompt` for an Agent turn, or `--no-agent` for a zero-token probe).
    Add {
        /// Human-readable job name.
        #[arg(long)]
        name: String,
        /// Standard 5-field Cron expression (`minute hour dom month dow`).
        #[arg(long, conflicts_with_all = ["after", "at"])]
        schedule: Option<String>,
        /// Relative one-shot delay (e.g. `15m`, `2h`, `1h30m`).
        #[arg(long, conflicts_with_all = ["schedule", "at"], value_name = "DUR")]
        after: Option<String>,
        /// Absolute one-shot fire time (RFC 3339, `YYYY-MM-DD HH:MM`, or local `HH:MM`).
        #[arg(long, conflicts_with_all = ["schedule", "after"], value_name = "TIME")]
        at: Option<String>,
        /// Isolated agent turn prompt (mutually exclusive with --no-agent).
        #[arg(long, allow_hyphen_values = true, conflicts_with = "no_agent")]
        prompt: Option<String>,
        /// Zero-token argv command tokens executed directly without a shell (Owner terminal only).
        #[arg(long, num_args = 1.., conflicts_with = "prompt")]
        no_agent: Vec<String>,
        /// Optional target Slack channel ID (`C...`/`G...`/`D...`); defaults to home_channel_id.
        #[arg(long, conflicts_with = "target_session")]
        channel: Option<String>,
        /// Optional target session (`moss` or enrolled slot ID) to deliver prompt via per-slot inbox.
        #[arg(
            long = "target-session",
            conflicts_with = "channel",
            value_name = "SLOT"
        )]
        target_session: Option<String>,
        /// Suppress delivery when a `--no-agent` command produces empty output.
        #[arg(long)]
        silent_if_empty: bool,
        /// Execution strategy (`isolated`, `two-stage`, `rolling-worker`, `session`).
        #[arg(long, value_enum, conflicts_with = "isolated")]
        execution: Option<CronExecutionArg>,
        /// Convenience flag equivalent to `--execution isolated`.
        #[arg(long, conflicts_with = "execution")]
        isolated: bool,
        /// Zero-token Stage-1 preflight command argv (auto-selects `--execution two-stage` when omitted).
        #[arg(long, num_args = 1.., value_name = "CMD")]
        preflight: Vec<String>,
        /// Explicit model override for headless / rolling-worker Cron turns.
        #[arg(long)]
        model: Option<String>,
        /// Reasoning effort override (`low`, `medium`, `high`).
        #[arg(long, value_enum)]
        effort: Option<CronEffortArg>,
        /// Turn budget for isolated turns (clamped 1..=32).
        #[arg(long = "max-turns", value_name = "N")]
        max_turns: Option<u32>,
        /// Wall-clock timeout in seconds (clamped 10..=600).
        #[arg(long, value_name = "SECS")]
        timeout: Option<u64>,
        /// Outbound delivery target for non-silent output (`slack`, `brain`, `escalate-moss`).
        #[arg(long, value_enum)]
        delivery: Option<CronDeliveryArg>,
        /// Failure routing policy (`local`, `owner-dm`, `channel`).
        #[arg(long = "failure-delivery", value_enum)]
        failure_delivery: Option<CronFailureDeliveryArg>,
        /// Local active window (`HH:MM-HH:MM`) outside which scheduled ticks are suppressed.
        #[arg(long = "active-hours", value_name = "HH:MM-HH:MM")]
        active_hours: Option<String>,
        /// Missed-tick catch-up policy (`skip` or `run-once`).
        #[arg(long = "catch-up", value_enum)]
        catch_up: Option<CronCatchUpArg>,
        /// Working directory for headless / preflight command execution.
        #[arg(long, value_name = "PATH")]
        workdir: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Propose an Agent Cron job (Host one-shot 5m..24h auto-allows; recurring/Steward creates 1-Tap Slack approval).
    Propose {
        /// Human-readable job name.
        #[arg(long)]
        name: String,
        /// Standard 5-field Cron expression (`minute hour dom month dow`).
        #[arg(long, conflicts_with_all = ["after", "at"])]
        schedule: Option<String>,
        /// Relative one-shot delay (`5m`..`24h`, e.g. `15m`, `2h`).
        #[arg(long, conflicts_with_all = ["schedule", "at"], value_name = "DUR")]
        after: Option<String>,
        /// Absolute one-shot fire time (RFC 3339, `YYYY-MM-DD HH:MM`, or local `HH:MM`).
        #[arg(long, conflicts_with_all = ["schedule", "after"], value_name = "TIME")]
        at: Option<String>,
        /// Optional target Slack channel ID (`C...`/`G...`/`D...`).
        #[arg(
            long = "target-channel",
            conflicts_with = "target_session",
            value_name = "CID"
        )]
        target_channel: Option<String>,
        /// Optional target session (`moss` or direct subordinate slot ID).
        #[arg(
            long = "target-session",
            conflicts_with = "target_channel",
            value_name = "SLOT"
        )]
        target_session: Option<String>,
        /// Isolated agent prompt (NoAgent shell commands are never proposable).
        #[arg(long, allow_hyphen_values = true, value_name = "TEXT")]
        prompt: String,
        /// Execution strategy (`isolated`, `rolling-worker`, `session`).
        #[arg(long, value_enum, conflicts_with = "isolated")]
        execution: Option<CronExecutionArg>,
        /// Convenience flag equivalent to `--execution isolated`.
        #[arg(long, conflicts_with = "execution")]
        isolated: bool,
        /// Explicit model override for headless / rolling-worker Cron turns.
        #[arg(long)]
        model: Option<String>,
        /// Reasoning effort override (`low`, `medium`, `high`).
        #[arg(long, value_enum)]
        effort: Option<CronEffortArg>,
        /// Turn budget for isolated turns (clamped 1..=32).
        #[arg(long = "max-turns", value_name = "N")]
        max_turns: Option<u32>,
        /// Wall-clock timeout in seconds (clamped 10..=600).
        #[arg(long, value_name = "SECS")]
        timeout: Option<u64>,
        /// Outbound delivery target for non-silent output (`slack`, `brain`, `escalate-moss`).
        #[arg(long, value_enum)]
        delivery: Option<CronDeliveryArg>,
        /// Failure routing policy (`local`, `owner-dm`, `channel`).
        #[arg(long = "failure-delivery", value_enum)]
        failure_delivery: Option<CronFailureDeliveryArg>,
        /// Local active window (`HH:MM-HH:MM`) outside which scheduled ticks are suppressed.
        #[arg(long = "active-hours", value_name = "HH:MM-HH:MM")]
        active_hours: Option<String>,
        /// Missed-tick catch-up policy (`skip` or `run-once`).
        #[arg(long = "catch-up", value_enum)]
        catch_up: Option<CronCatchUpArg>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Remove a Cron job by ID (Owner terminal only).
    Remove {
        /// Cron job ID from `cc-moss moss cron list`.
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Enable a Cron job by ID (Owner terminal only).
    Enable {
        /// Cron job ID from `cc-moss moss cron list`.
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Disable a Cron job by ID (Owner terminal only).
    Disable {
        /// Cron job ID from `cc-moss moss cron list`.
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Run a Cron job immediately once for verification.
    Run {
        /// Cron job ID from `cc-moss moss cron list`.
        id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PatrolCommand {
    /// Show deterministic 0-Token patrol configuration, pending notices, delegations, and Cron counts.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum GrantCommand {
    /// List active ephemeral capability grants (Owner terminal only).
    List {
        /// Optional session slot ID to filter grants.
        #[arg(long)]
        slot: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Revoke one grant (`--grant-id`) or all grants (`--all`) for a session slot (Owner terminal only).
    Revoke {
        /// Session slot ID whose grant(s) to revoke.
        slot: String,
        /// Specific grant ID to revoke (mutually exclusive with --all).
        #[arg(long, conflicts_with = "all")]
        grant_id: Option<String>,
        /// Revoke all active grants for this slot (mutually exclusive with --grant-id).
        #[arg(long, conflicts_with = "grant_id")]
        all: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum RuntimeCommand {
    /// Inspect installed runtime versions, drift, disk space, and environment hygiene.
    Check {
        /// Also query upstream registries/Homebrew for newer runtime versions.
        #[arg(long)]
        refresh: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Safely upgrade `claude` and/or `agy`, verify codesign, and optionally recycle idle sessions (skipping active crons).
    Upgrade {
        /// Which runtime to upgrade: all (default), claude, or agy.
        #[arg(value_enum, default_value_t = cmd::runtime::RuntimeTarget::All)]
        target: cmd::runtime::RuntimeTarget,
        /// After verified upgrade, recycle idle stale-binary sessions (automatically skips sessions with active crons).
        #[arg(long)]
        restart_idle: bool,
        /// Show what would be upgraded without executing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking (required with --json unless --dry-run is set).
        #[arg(long)]
        yes: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ToolkitSkillCommand {
    /// Install or update the bundled `cc-moss-toolkit` skill for detected (or selected) agents.
    Setup {
        /// Which agent's skill directory to manage: all (default), claude, or agy.
        #[arg(long, value_enum, default_value_t = cmd::setup::SetupAgent::All)]
        agent: cmd::setup::SetupAgent,
        /// Show what would change; write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking (required with --json unless --dry-run is set).
        #[arg(long)]
        yes: bool,
        /// Machine-readable output (schema 1); requires --yes or --dry-run.
        #[arg(long)]
        json: bool,
    },
    /// Show five-state status (`current|outdated|missing|foreign|unsupported`) for each agent target.
    Status {
        /// Which agent's skill target to inspect: all (default), claude, or agy.
        #[arg(long, value_enum, default_value_t = cmd::setup::SetupAgent::All)]
        agent: cmd::setup::SetupAgent,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Print the complete, version-matched bundled skill manual (`toolkit` by default, `watchdog`, or `device`).
    Show {
        /// Bundled skill name or alias: `toolkit` / `cc-moss-toolkit` (default), `watchdog` / `cc-moss-watchdog`, or `device` / `cc-moss-device`.
        name: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Remove managed `cc-moss-toolkit` skill files (never removes user-customized foreign files).
    Remove {
        /// Which agent's skill directory to clean: all (default), claude, or agy.
        #[arg(long, value_enum, default_value_t = cmd::setup::SetupAgent::All)]
        agent: cmd::setup::SetupAgent,
        /// Show what would be removed; delete nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking (required with --json unless --dry-run is set).
        #[arg(long)]
        yes: bool,
        /// Machine-readable output (schema 1); requires --yes or --dry-run.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SkillCommand {
    /// Propose a new or updated persistent user skill (runs skills_guard & linter; waits for Owner approval).
    #[command(group(clap::ArgGroup::new("propose_source").required(true).args(["body", "from"])))]
    Propose {
        /// Skill slug (`[a-z0-9][a-z0-9-]{0,62}`).
        name: String,
        /// Short summary explaining what this skill does and why it is needed.
        #[arg(long)]
        summary: String,
        /// Inline Markdown body of SKILL.md (mutually exclusive with --from).
        #[arg(long, allow_hyphen_values = true)]
        body: Option<String>,
        /// Read SKILL.md body from a local file (mutually exclusive with --body).
        #[arg(long, value_name = "PATH")]
        from: Option<std::path::PathBuf>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Propose a patch to an existing live skill in `skills-user/` (waits for Owner approval).
    #[command(group(clap::ArgGroup::new("patch_source").required(true).args(["body", "from"])))]
    Patch {
        /// Existing skill slug to update.
        name: String,
        /// Short summary explaining the change.
        #[arg(long)]
        summary: String,
        /// Inline replacement Markdown body of SKILL.md (mutually exclusive with --from).
        #[arg(long, allow_hyphen_values = true)]
        body: Option<String>,
        /// Read replacement SKILL.md body from a local file (mutually exclusive with --body).
        #[arg(long, value_name = "PATH")]
        from: Option<std::path::PathBuf>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// List live skills in `skills-user/` and pending proposals (or print compact L0 index with --index).
    List {
        /// Print the compact 1-line-per-skill L0 index for prompt injection.
        #[arg(long)]
        index: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Show a live skill's L1 SKILL.md body or one of its L2 references/ files.
    Show {
        /// Skill slug.
        name: String,
        /// Optional relative path under `references/` to read (L2 disclosure).
        #[arg(long, value_name = "REL_PATH")]
        reference: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Approve a pending skill proposal and activate it (Owner terminal only; blocked inside agent shells).
    Approve {
        /// Proposal ID from `cc-moss moss skill list` or Slack card.
        proposal_id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Reject a pending skill proposal without touching the live skill (Owner terminal only).
    Reject {
        /// Proposal ID to reject.
        proposal_id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Restore a live skill from its newest backup snapshot in `.snapshots/` (Owner terminal only).
    Rollback {
        /// Skill slug to roll back.
        name: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Manage L1 hot-overrides for built-in skills (`skill-overrides/<builtin>.md`; Owner terminal only).
    /// Use `override <builtin> --from <file>` or `override reset <builtin>`.
    Override {
        /// Built-in skill name, or `reset` followed by the built-in skill name.
        target: String,
        /// Built-in skill name when `target` is `reset`.
        reset_target: Option<String>,
        /// Read override Markdown from this file (required unless resetting).
        #[arg(long, value_name = "PATH")]
        from: Option<std::path::PathBuf>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum EvolveCommand {
    /// Propose or auto-apply a `%learn` evolution update (persona, built-in skill override, memory, or cc-moss upgrade idea).
    Propose {
        /// Target: `user`, `soul`, `memory`, `override:<builtin>`, or `upgrade`.
        #[arg(long)]
        target: String,
        /// Concise summary describing this evolution update.
        #[arg(long)]
        summary: String,
        /// Draft file under `drafts/` containing the proposed content.
        #[arg(long, value_name = "PATH")]
        from: Option<std::path::PathBuf>,
        /// Optional fallback memory note when Owner chooses "Save to Memory Only".
        #[arg(long)]
        memory_note: Option<String>,
        /// Optional built-in skill name for an immediate temporary override (`--target upgrade`).
        #[arg(long)]
        overlay_builtin: Option<String>,
        /// Optional draft file under `drafts/` for the temporary override (`--overlay-builtin`).
        #[arg(long, value_name = "PATH")]
        overlay_from: Option<std::path::PathBuf>,
        /// Optional target development session name or ID (`--target upgrade`).
        #[arg(long)]
        dev_session: Option<String>,
        /// Force pausing for Owner confirmation in Slack instead of auto-applying low-risk updates.
        #[arg(long)]
        require_approval: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Roll back the most recently applied `%learn` evolution update from its backup snapshot.
    Rollback {
        /// Optional target filter: `user`, `soul`, `memory`, or `override:<builtin>`.
        #[arg(long)]
        target: Option<String>,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// List pending evolution proposals.
    List {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Approve a pending evolution proposal (Owner terminal only).
    Approve {
        /// Proposal ID.
        proposal_id: String,
        /// Decision mode: `apply`, `memory`, `upgrade_idea`, or `dispatch_upgrade`.
        #[arg(long, default_value = "apply")]
        mode: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Discard a pending evolution proposal (Owner terminal only).
    Discard {
        /// Proposal ID.
        proposal_id: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PersonaCommand {
    /// Show current 4 personality dials, active preset, and available presets.
    Show {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Update personality dials (by preset, individual 0-100 dial, or --reset) and hot-sync PERSONA_DIALS.md.
    Set {
        /// Apply a named preset first (`infj_a`, `tars`, `oncall`, `enfp_a`).
        #[arg(long)]
        preset: Option<String>,
        /// Directness & candor dial (0-100).
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
        honesty: Option<u8>,
        /// Light wit & levity dial (0-100; auto-suppressed to 0 during P0/incidents).
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
        humor: Option<u8>,
        /// Empathy & natural human emotion dial (0-100).
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
        warmth: Option<u8>,
        /// Conciseness & signal density dial (0-100).
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
        brevity: Option<u8>,
        /// Reset all 4 dials back to the calibrated INFJ-A defaults (80/35/75/70).
        #[arg(long)]
        reset: bool,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BrainCommand {
    /// Initialize brain directories, index files, and brain.db (never overwrites existing edits).
    Init {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Show brain pillar document counts and brain.db index health.
    Status {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Incrementally refresh the brain.db SQLite FTS5 index from Markdown files.
    Reindex {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Search Moss's brain with strict scope isolation (owner or channel:<id>).
    Recall {
        /// Query words to search for.
        query: String,
        /// Caller scope: owner (default) or channel:<id>.
        #[arg(long, default_value = "owner")]
        scope: String,
        /// Maximum number of ranked hits to return.
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=100))]
        limit: u64,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Manage Moss's contacts directory (merges safely and redacts Private Notes in channels).
    Contact {
        #[command(subcommand)]
        action: BrainContactCommand,
    },
    /// Manage Moss's knowledge base articles under knowledge/.
    Kb {
        #[command(subcommand)]
        action: BrainKbCommand,
    },
    /// Record a structured memory, decision, journal, thread, or channel role entry.
    Record {
        /// Entry kind: memory, decision, journal, thread, or role.
        #[arg(long, value_enum)]
        kind: cmd::brain::RecordKind,
        /// Topic slug (required for --kind memory).
        #[arg(long)]
        topic: Option<String>,
        /// Scope for memory entries: owner-private (default), shared, or channel:<id>.
        #[arg(long)]
        scope: Option<String>,
        /// Optional title for memory entries.
        #[arg(long)]
        title: Option<String>,
        /// Optional comma-separated tags for memory entries.
        #[arg(long)]
        tags: Vec<String>,
        /// Month YYYY-MM for --kind decision (defaults to current UTC month).
        #[arg(long)]
        month: Option<String>,
        /// Date YYYY-MM-DD for --kind journal (defaults to current UTC date).
        #[arg(long)]
        date: Option<String>,
        /// Slack channel ID (required for --kind thread or --kind role).
        #[arg(long)]
        channel: Option<String>,
        /// Slack thread root timestamp (required for --kind thread).
        #[arg(long)]
        thread_ts: Option<String>,
        /// Optional author ID or handle for --kind thread.
        #[arg(long)]
        author: Option<String>,
        /// Markdown content to record.
        #[arg(long)]
        body: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Build a 3-tier prompt-cache-stable brain snapshot for the specified caller scope.
    Snapshot {
        /// Caller scope: owner (default) or channel:<id>.
        #[arg(long, default_value = "owner")]
        scope: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Write a bounded curated memory file (`MEMORY.md` or `USER.md`) for Tier 1 prompt caching.
    Curated {
        /// Target curated file: `memory` (`MEMORY.md`) or `user` (`USER.md`).
        #[arg(long)]
        target: String,
        /// Markdown body to persist (within the curated character budget).
        #[arg(long, allow_hyphen_values = true)]
        body: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args)]
struct BrainContactUpsertArgs {
    /// Slack user ID (e.g. U0123456789).
    #[arg(long)]
    user_id: String,
    /// Slack username handle (with or without leading @).
    #[arg(long)]
    username: Option<String>,
    /// Display name.
    #[arg(long)]
    display_name: Option<String>,
    /// Person's role or title.
    #[arg(long)]
    role: Option<String>,
    /// Preferred communication language (e.g. zh, en, ja).
    #[arg(long)]
    language: Option<String>,
    /// Timezone (e.g. Asia/Tokyo).
    #[arg(long)]
    timezone: Option<String>,
    /// Optional MBTI profile (e.g. INFJ-A, INTJ, ENFP-T).
    #[arg(long)]
    mbti: Option<String>,
    /// Confidence of MBTI assessment (low, medium, high, confirmed).
    #[arg(long)]
    mbti_confidence: Option<String>,
    /// Brief communication cues supporting the MBTI observation.
    #[arg(long)]
    mbti_notes: Option<String>,
    /// Custom colleague tag (repeatable; replaces stored tags when provided).
    #[arg(long = "tag")]
    tags: Vec<String>,
    /// Clear stored MBTI fields (mbti, mbti_confidence, mbti_notes).
    #[arg(long)]
    clear_mbti: bool,
    /// Communication preferences.
    #[arg(long)]
    preferences: Option<String>,
    /// Last seen timestamp (RFC 3339; defaults to now).
    #[arg(long)]
    last_seen_at: Option<String>,
    /// Public notes (visible in shared scope).
    #[arg(long)]
    note: Option<String>,
    /// Owner-only private notes (stripped in channel scope).
    #[arg(long)]
    private_note: Option<String>,
    /// Machine-readable output (schema 1).
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum BrainContactCommand {
    /// Create or merge a contact card without overwriting existing human-curated fields.
    Upsert(Box<BrainContactUpsertArgs>),
    /// Show one contact card under the specified caller scope.
    Get {
        /// Slack user ID (e.g. U0123456789).
        user_id: String,
        /// Caller scope: owner (default) or channel:<id>.
        #[arg(long, default_value = "owner")]
        scope: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// List contact cards visible under the specified caller scope.
    List {
        /// Caller scope: owner (default) or channel:<id>.
        #[arg(long, default_value = "owner")]
        scope: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BrainKbCommand {
    /// Add or update a knowledge base article and refresh knowledge/INDEX.md.
    Add {
        /// URL-safe article slug (e.g. deploy-guide).
        slug: String,
        /// Article title.
        #[arg(long)]
        title: String,
        /// Article scope: shared (default), owner-private, or channel:<id>.
        #[arg(long, default_value = "shared")]
        scope: String,
        /// Optional comma-separated tags.
        #[arg(long)]
        tags: Vec<String>,
        /// Optional source reference.
        #[arg(long)]
        source: Option<String>,
        /// Article Markdown body.
        #[arg(long)]
        body: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// Read a knowledge base article under the specified caller scope.
    Get {
        /// Article slug.
        slug: String,
        /// Caller scope: owner (default) or channel:<id>.
        #[arg(long, default_value = "owner")]
        scope: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
    /// List knowledge base articles visible under the specified caller scope.
    List {
        /// Caller scope: owner (default) or channel:<id>.
        #[arg(long, default_value = "owner")]
        scope: String,
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TeamCommand {
    /// Display the organization chart (Owner -> moss-kube -> sessions, orphans, and Slack summary).
    Tree {
        /// Machine-readable TeamTopologyResponse JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Show the calling session's organization placement, superior, peers, subordinates, and Slack channels.
    Whoami {
        /// Machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Enroll a session into the moss-team organization chart.
    Enroll {
        /// Session name, tmux name, slot_id, or session_id.
        session: String,
        /// Direct superior session or `moss` (default: moss).
        #[arg(long, value_name = "SLOT|MOSS")]
        parent: Option<String>,
        /// Organization role label (e.g. leader, worker, watchdog, reviewer).
        #[arg(long, value_name = "ROLE")]
        role: Option<String>,
        /// Squad/project group label (default: directory name).
        #[arg(long, value_name = "GROUP")]
        group: Option<String>,
        /// Send a brief non-intrusive notice if the session is running and idle.
        #[arg(long)]
        notify: bool,
    },
    /// Remove a session from active org enrollment (moves it to the unmanaged/orphan pool).
    Unenroll {
        /// Session name, tmux name, slot_id, or session_id.
        session: String,
    },
    /// Reparent an enrolled session under another session or `moss`.
    Parent {
        /// Session name, tmux name, slot_id, or session_id.
        session: String,
        /// New superior session or `moss`.
        parent: String,
    },
    /// Set or update an enrolled session's organization role label.
    Role {
        /// Session name, tmux name, slot_id, or session_id.
        session: String,
        /// New role label (pass empty string to clear).
        role: String,
    },
    /// Set or update an enrolled session's squad/project group label.
    Group {
        /// Session name, tmux name, slot_id, or session_id.
        session: String,
        /// New group label (pass empty string to clear).
        group: String,
    },
    /// Transfer one or more subordinates to another manager (or escalate to superior / moss-kube if crossing branches).
    Transfer {
        /// Subordinate session(s) (name, tmux name, slot_id, or session_id).
        #[arg(required = true)]
        sessions: Vec<String>,
        /// Target superior session or `moss`.
        #[arg(long, value_name = "SLOT|MOSS")]
        to: String,
        /// Optional short reason for the transfer request.
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
    },
    /// Immediately sync the latest org charter into a running idle session.
    Sync {
        /// Session name, tmux name, slot_id, or session_id.
        session: String,
        /// Force sync even if `injected_rev` already matches `org_rev`.
        #[arg(long)]
        force: bool,
    },
    /// Create a symmetric lateral peer collaboration link between two sessions.
    Link {
        /// First session (name, slot_id, or session_id).
        session_a: String,
        /// Second session (name, slot_id, or session_id).
        session_b: String,
        /// Optional short collaboration note.
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
    },
    /// Remove any lateral collaboration link between two sessions.
    Unlink {
        /// First session (name, slot_id, or session_id).
        session_a: String,
        /// Second session (name, slot_id, or session_id).
        session_b: String,
    },
    /// Atomically replace an existing session with a new one, inheriting cwd, org placement, and peers.
    Handoff(Box<HandoffCliArgs>),
}

#[derive(clap::Args)]
struct HandoffCliArgs {
    /// Existing session to hand off from (name, tmux name, slot_id, or session_id).
    old: String,
    /// Name for the new replacement session.
    new_name: String,
    /// Target agent (`claude` or `agy`; defaults to the old session's agent).
    #[arg(short = 'a', long = "agent", value_enum)]
    agent: Option<AgentArg>,
    /// Working directory (defaults to the old session's cwd).
    #[arg(short = 'C', long = "dir")]
    dir: Option<std::path::PathBuf>,
    /// Initial handoff prompt text delivered once the new session is ready.
    #[arg(
        long = "prompt",
        conflicts_with = "prompt_file",
        allow_hyphen_values = true,
        value_name = "TEXT"
    )]
    prompt: Option<String>,
    /// Read initial handoff prompt from a UTF-8 file (max 64 KiB).
    #[arg(long = "prompt-file", conflicts_with = "prompt", value_name = "PATH")]
    prompt_file: Option<std::path::PathBuf>,
    /// Override direct superior (defaults to old session's active enrolled superior).
    #[arg(long = "parent", value_name = "SLOT|MOSS")]
    parent: Option<String>,
    /// Override organization role label (defaults to old session's role).
    #[arg(long = "role", value_name = "ROLE")]
    role: Option<String>,
    /// Override squad/project group label (defaults to old session's group).
    #[arg(long = "group", value_name = "GROUP")]
    group: Option<String>,
    /// Do not inherit active enrolled lateral peer links from the old session.
    #[arg(long = "no-copy-peers")]
    no_copy_peers: bool,
    /// Do not automatically transfer active enrolled direct subordinates from the old session to the new session.
    #[arg(long = "no-transfer-subordinates")]
    no_transfer_subordinates: bool,
    /// After the new session is ready (and subordinates transferred), safely end (if idle) and archive the old session.
    #[arg(long = "archive-old")]
    archive_old: bool,
    /// After the new session is ready (and subordinates transferred), forcefully end (even if busy/compact-hung) and archive the old session.
    #[arg(long = "force-archive-old")]
    force_archive_old: bool,
    /// Maximum time to wait for the new session to become ready (default: 45s).
    #[arg(
        long = "ready-timeout",
        value_name = "DURATION",
        allow_hyphen_values = true
    )]
    ready_timeout: Option<String>,
    /// Disable bypass permission mode for the new session.
    #[arg(long, conflicts_with = "bypass")]
    safe: bool,
    /// Explicitly enable bypass permission mode (`--dangerously-skip-permissions`) for the new session.
    #[arg(long, conflicts_with = "safe")]
    bypass: bool,
    /// Submit a cross-branch handoff request to moss-kube (triggers Owner Step-Up confirmation instead of executing directly).
    #[arg(long)]
    request: bool,
    /// Optional short reason attached to `--request`.
    #[arg(long, value_name = "TEXT", requires = "request")]
    reason: Option<String>,
    /// Machine-readable JSON receipt (schema 1).
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print a setting's value (the default when it is not set).
    Get {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// The setting, e.g. ui.language or moss.daily_checkup.
        key: String,
    },
    /// Change a setting; comments and everything else in the file stay.
    ///
    /// `cc-moss config set ui.language zh` switches cc-moss to Chinese;
    /// `auto` follows the system again. Known keys: ui.language (auto, zh,
    /// en), claude.permission_mode (bypass, default), multiplexer.backend
    /// (tmux, rex), restore policy (restore.allowed_dirs, restore.denied_dirs,
    /// restore.bypass_policy: allow/strip/only_in_sandbox,
    /// restore.extra_keep_flags, restore.drop_flags), and true/false ones:
    /// ask.enabled, moss.enabled, moss.digest, moss.actions,
    /// moss.daily_checkup, moss.daily_brief, moss.search_history.
    Set {
        /// Machine-readable output (schema 1).
        #[arg(long)]
        json: bool,
        /// The setting, e.g. ui.language or moss.daily_checkup.
        key: String,
        /// The new value: for ui.language auto, zh or en; true or false for switches.
        value: String,
    },
}

/// cc-moss's commands that people may run (and aliases may stand for).
pub(crate) fn subcommands() -> Vec<String> {
    Cli::command()
        .get_subcommands()
        .filter(|c| !c.is_hide_set())
        .map(|c| c.get_name().to_string())
        .collect()
}

/// The arguments to parse: the real ones, or, when cc-moss was started under
/// an alias's name (a link in ~/.local/bin), `cc-moss` plus the alias's
/// words plus the user's arguments. No shell is involved: the words come
/// from the alias tokenizer and the user's arguments are passed as they are.
fn arguments() -> Result<Vec<std::ffi::OsString>, anyhow::Error> {
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let name = args
        .first()
        .and_then(|a| std::path::Path::new(a).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.is_empty() || moss_core::aliases::is_own_name(&name) {
        return Ok(args);
    }
    let words = cmd::alias::expand_invocation(&name)?;
    let user = args.split_off(1);
    Ok(std::iter::once(std::ffi::OsString::from("cc-moss"))
        .chain(words.into_iter().map(Into::into))
        .chain(user)
        .collect())
}

fn main() -> std::process::ExitCode {
    let mut argv = match arguments() {
        Ok(argv) => argv,
        Err(e) => return report(Err(e)),
    };
    // `cc-moss new` takes Claude Code's own flags without a `--`, so an
    // alias such as `mycc = "new --dangerously-skip-permissions"` works.
    if argv.get(1).is_some_and(|a| a == "new") {
        let rest: Vec<String> = argv[2..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        argv.truncate(2);
        argv.extend(normalize_new_argv(&rest).into_iter().map(Into::into));
    }
    // Hooks never go through clap: a usage error exits 2, which Claude Code
    // treats as a blocking error on UserPromptSubmit. Arguments a newer
    // cc-moss might add are ignored; the event is the first non-flag word
    // (apart from the value of `--agent`). An alias can never expand to `hook`.
    // agy's statusline: never through clap, never slow, always exit 0.
    if argv.get(1).is_some_and(|a| a == "agy") && argv.get(2).is_some_and(|a| a == "statusline-tap")
    {
        let probe = argv.iter().skip(3).any(|a| a == "--probe");
        return cmd::agy::statusline_tap(probe);
    }
    let mut args = argv.iter().skip(1);
    if args.next().is_some_and(|a| a == "hook") {
        let rest: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
        let (agent, event) = parse_hook_args(&rest);
        // Moss's fence decides, and fails closed; not a session event.
        if event == cmd::moss::GUARD_EVENT {
            return cmd::moss::guard_hook(&argv);
        }
        // Moss's turn ended: a marker for the daemon, nothing else.
        if event == cmd::moss::STOP_EVENT {
            return cmd::moss::stop_hook(&argv);
        }
        if let Some(agent) = agent {
            cmd::hook::run_for(agent, &event);
        }
        return std::process::ExitCode::SUCCESS;
    }
    let cli = match Cli::try_parse_from(&argv) {
        Ok(cli) => cli,
        Err(e) => explain(e, &argv),
    };
    if cli.version {
        version::print();
        return std::process::ExitCode::SUCCESS;
    }
    let Some(command) = cli.command else {
        return report(pick::run(""));
    };
    match command {
        // Handled before parsing; kept in `Command` for the help text.
        Command::Hook { agent, event } => {
            cmd::hook::run_for(agent.map(Into::into).unwrap_or_default(), &event);
            std::process::ExitCode::SUCCESS
        }
        Command::New {
            name,
            dir,
            agent,
            backend,
            parent,
            role,
            group,
            peer,
            prompt,
            prompt_file,
            wait_ready,
            ready_timeout,
            detach,
            json,
            yes,
            safe,
            bypass,
            claude_args,
        } => {
            let args = cmd::new::NewArgs {
                name,
                dir,
                agent: agent.map(Into::into),
                backend: backend.map(Into::into),
                parent,
                role,
                group,
                peers: peer,
                detach,
                yes,
                safe,
                bypass,
                claude_args,
            };
            let ready = cmd::new::NewReadyArgs {
                prompt,
                prompt_file,
                wait_ready,
                ready_timeout,
                team_plan_override: None,
            };
            report(cmd::new::run_cli(args, ready, json))
        }
        Command::Ls {
            all,
            archived,
            json,
        } => report(cmd::ls::run(all, archived, json)),
        Command::Archive {
            names,
            end,
            force,
            json,
        } => exit(cmd::archive::archive(&names, end, force, json)),
        Command::Unarchive { names, json } => exit(cmd::archive::unarchive(&names, json)),
        Command::Restart {
            rebuild_pane,
            rebuild_identity,
            provider_default,
            cancel,
            from_queue,
            names,
            stale,
            stale_binary,
            include_cron,
            now,
            yes,
            json,
        } => exit(cmd::restart::run(cmd::restart::RestartArgs {
            rebuild_pane,
            rebuild_identity,
            provider_default,
            cancel,
            from_queue,
            names,
            now,
            yes,
            stale,
            stale_binary,
            include_cron,
            json,
        })),
        Command::LaunchMode { args } => {
            println!("{}", moss_core::launch_args::shell_mode(&args).as_str());
            std::process::ExitCode::SUCCESS
        }
        Command::CheckDirectory { json, paths } => report(cmd::working_directory::run(paths, json)),
        Command::Events {
            json,
            since,
            limit,
            follow,
            slot,
        } => report(cmd::events::run(cmd::events::EventsArgs {
            since,
            limit: usize::try_from(limit).unwrap_or(usize::MAX),
            json,
            follow,
            slot,
        })),
        Command::Wait {
            target,
            until,
            timeout,
            json,
        } => match cmd::wait::run(cmd::wait::WaitArgs {
            target,
            until,
            timeout,
            json,
        }) {
            Ok(cmd::wait::WaitOutcome::Matched) => std::process::ExitCode::SUCCESS,
            Ok(cmd::wait::WaitOutcome::TimedOut) => {
                std::process::ExitCode::from(cmd::wait::TIMEOUT_EXIT_CODE)
            }
            Err(e) => report(Err(e)),
        },
        Command::Pick { query } => report(pick::run(&query.join(" "))),
        Command::Install {
            with,
            skip,
            replace_starship,
            uninstall,
            dry_run,
            json,
            yes,
        } => {
            let opts = cmd::install::Options {
                dry_run,
                yes,
                with,
                skip,
                replace_starship,
            };
            report(if uninstall {
                cmd::install::uninstall(&opts)
            } else if json {
                cmd::install::plan_json(&opts)
            } else {
                cmd::install::run(opts)
            })
        }
        Command::Doctor {
            sessions: true,
            json: true,
            ..
        } => report(cmd::checkup::print_sessions_json()),
        Command::Doctor { sessions: true, .. } => report(cmd::checkup::print_sessions_table()),
        Command::Doctor { json: true, .. } => match cmd::doctor::run_json() {
            Ok(true) => std::process::ExitCode::SUCCESS,
            Ok(false) => std::process::ExitCode::FAILURE,
            Err(e) => report(Err(e)),
        },
        Command::Doctor { fix, .. } => match cmd::doctor::run(fix) {
            Ok(true) => std::process::ExitCode::SUCCESS,
            Ok(false) => std::process::ExitCode::FAILURE,
            Err(e) => report(Err(e)),
        },
        Command::Update {
            check,
            schedule,
            channel,
            thread,
            reason,
            json,
            yes,
        } => report(if schedule {
            cmd::update::schedule_upgrade(channel, thread, reason, json)
        } else {
            cmd::update::run(cmd::update::UpdateArgs { check, json, yes })
        }),
        Command::Restore {
            provider_default,
            config_source,
            config_dir,
            require_unknown_config,
            expected_source_revision,
            exact_slot_id,
            yes,
            dry_run,
            json,
            names,
        } => {
            let args = cmd::restore::RestoreArgs {
                config_source: match (config_source, config_dir) {
                    (_, Some(path)) => cmd::restart::RestoreConfigSource::Directory(path),
                    (Some(_), None) => cmd::restart::RestoreConfigSource::Default,
                    (None, None) => cmd::restart::RestoreConfigSource::Recorded,
                },
                require_unknown_config,
                expected_source_revision,
                provider_default,
                yes,
                dry_run,
                json,
                names,
            };
            report(match exact_slot_id {
                Some(slot_id) => cmd::restore::run_exact(args, &slot_id),
                None => cmd::restore::run(args),
            })
        }
        Command::Attach { name } => report(cmd::attach::run(&name)),
        Command::Close { names } => report(cmd::close::run(&names)),
        Command::End {
            names,
            archive,
            json,
        } => match cmd::end::run(&names, archive, json) {
            Ok(true) => std::process::ExitCode::SUCCESS,
            Ok(false) => std::process::ExitCode::FAILURE,
            Err(e) => report(Err(e)),
        },
        Command::Send {
            target,
            priority,
            wait_delivered,
            raw_immediate,
            from,
            dedup_key,
            epoch,
            watchdog_id,
            no_queue,
            json,
            text,
        } => {
            let Some(parsed_priority) =
                moss_core::slot_inbox::SlotMessagePriority::parse(&priority)
            else {
                let err =
                    format!("invalid --priority `{priority}` (expected `urgent` or `normal`)");
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "ok": false,
                            "error": "invalid_priority",
                            "message": err,
                        })
                    );
                } else {
                    eprintln!("cc-moss: {err}");
                }
                return std::process::ExitCode::FAILURE;
            };
            cmd::send::run_with_options(
                &target,
                &text.join(" "),
                cmd::send::SendOptions {
                    priority: parsed_priority,
                    wait_delivered_secs: wait_delivered,
                    raw_immediate,
                    json,
                    from_override: from,
                    dedup_key,
                    epoch,
                    watchdog_id,
                    no_queue,
                },
            )
        }
        Command::Msg { action } => match action {
            MsgCommand::Status { id, json } => cmd::send::cmd_msg_status(&id, json),
        },
        Command::Inbox { action } => match action {
            InboxCommand::List { target, all, json } => {
                cmd::send::cmd_inbox_list(target.as_deref(), all, json)
            }
            InboxCommand::Ingest {
                from_peer,
                local_instance,
                envelope,
                json,
            } => cmd::peer::cmd_inbox_ingest(
                from_peer.as_deref(),
                local_instance,
                envelope.as_deref(),
                json,
            ),
        },
        Command::Interrupt {
            target,
            then,
            abort_shell,
            timeout,
            json,
        } => cmd::interrupt::run_interrupt(&target, then.as_deref(), abort_shell, timeout, json),
        Command::Compact {
            target,
            focus,
            json,
        } => cmd::interrupt::run_compact(&target, focus.as_deref(), json),
        Command::Find { words, limit, json } => report(cmd::find::run(&words, limit, json)),
        Command::Suggest { name, json } => report(cmd::suggest::run(&name, json)),
        Command::Adopt {
            name,
            json,
            dry_run,
        } => match cmd::adopt::run(&name, json, dry_run) {
            Ok(true) => std::process::ExitCode::SUCCESS,
            Ok(false) => std::process::ExitCode::FAILURE,
            Err(e) => report(Err(e)),
        },
        Command::Daemon { action } => match action {
            DaemonCommand::Run => match cmd::daemon::run() {
                Ok(true) => std::process::ExitCode::SUCCESS,
                Ok(false) => std::process::ExitCode::FAILURE,
                Err(e) => report(Err(e)),
            },
            DaemonCommand::Start => report(cmd::daemon::start()),
            DaemonCommand::Stop => report(cmd::daemon::stop()),
            DaemonCommand::Restart => report(cmd::daemon::restart()),
            DaemonCommand::Status { json } => report(cmd::daemon::print_status(json)),
        },
        Command::Moss {
            action: MossCommand::ProviderKey,
        } => cmd::moss::provider_key(),
        Command::Moss {
            action:
                MossCommand::Act {
                    action,
                    args,
                    agent,
                    name,
                    lines,
                    origin_channel,
                    origin_thread,
                    summary,
                    because,
                    wait,
                },
        } => {
            let (mut args, because, wait) =
                match cmd::act::extract_control_flags(&action, args, because, wait) {
                    Ok(v) => v,
                    Err(e) => return report(Err(e)),
                };
            if let Some(a) = agent {
                args.push("--agent".into());
                args.push(a);
            }
            if let Some(n) = name {
                args.push("--name".into());
                args.push(n);
            }
            if let Some(l) = lines {
                args.push("--lines".into());
                args.push(l.to_string());
            }
            if let Some(ch) = origin_channel {
                args.push("--origin-channel".into());
                args.push(ch);
            }
            if let Some(ts) = origin_thread {
                args.push("--origin-thread".into());
                args.push(ts);
            }
            if let Some(s) = summary {
                args.push("--summary".into());
                args.push(s);
            }
            match cmd::act::run(&action, &args, because.as_deref(), wait) {
                Ok(true) => std::process::ExitCode::SUCCESS,
                Ok(false) => std::process::ExitCode::FAILURE,
                Err(e) => report(Err(e)),
            }
        }
        Command::Moss { action } => report(match action {
            MossCommand::Start => cmd::moss::start(),
            MossCommand::Stop => cmd::moss::stop(),
            MossCommand::Restart {
                handoff,
                channel,
                thread,
                reason,
                drain_secs,
                json,
            } => {
                if handoff {
                    cmd::moss::restart_handoff(channel, thread, reason, drain_secs, json)
                } else {
                    cmd::moss::restart()
                }
            }
            MossCommand::Attach => cmd::moss::attach(),
            MossCommand::Status { json } => cmd::moss::print_status(json),
            MossCommand::Inspect {
                session,
                json,
                lines,
            } => cmd::moss::inspect(&session, json, lines),
            MossCommand::Say { json, text } => cmd::moss::say(json, &text.join(" ")),
            MossCommand::Chat { json, limit } => cmd::moss::chat(json, limit),
            MossCommand::Profile {
                name,
                target,
                from,
                json,
            } => {
                if name.eq_ignore_ascii_case("rollback") {
                    match target.as_deref() {
                        Some(t) => cmd::moss::profile_rollback(t, json),
                        None => Err(anyhow::anyhow!(
                            "missing rollback target; usage: `cc-moss moss profile rollback <user|soul|identity>`"
                        )),
                    }
                } else {
                    cmd::moss::profile(&name, from.as_deref())
                }
            }
            MossCommand::Persona { json, action } => match action {
                None => cmd::moss::persona_show(json),
                Some(PersonaCommand::Show { json: sub_json }) => {
                    cmd::moss::persona_show(json || sub_json)
                }
                Some(PersonaCommand::Set {
                    preset,
                    honesty,
                    humor,
                    warmth,
                    brevity,
                    reset,
                    json: sub_json,
                }) => cmd::moss::persona_set(cmd::moss::PersonaSetArgs {
                    preset,
                    honesty,
                    humor,
                    warmth,
                    brevity,
                    reset,
                    json: json || sub_json,
                }),
            },
            MossCommand::Evolve { action } => match action {
                EvolveCommand::Propose {
                    target,
                    summary,
                    from,
                    memory_note,
                    overlay_builtin,
                    overlay_from,
                    dev_session,
                    require_approval,
                    json,
                } => cmd::moss::evolve_propose(cmd::moss::EvolveProposeArgs {
                    target,
                    summary,
                    from,
                    memory_note,
                    overlay_builtin,
                    overlay_from,
                    dev_session,
                    require_approval,
                    json,
                }),
                EvolveCommand::Rollback { target, json } => {
                    cmd::moss::evolve_rollback(target.as_deref(), json)
                }
                EvolveCommand::List { json } => cmd::moss::evolve_list(json),
                EvolveCommand::Approve {
                    proposal_id,
                    mode,
                    json,
                } => cmd::moss::evolve_approve(&proposal_id, &mode, json),
                EvolveCommand::Discard { proposal_id, json } => {
                    cmd::moss::evolve_discard(&proposal_id, json)
                }
            },
            MossCommand::Brain { action } => cmd::brain::run(match action {
                BrainCommand::Init { json } => cmd::brain::Action::Init { json },
                BrainCommand::Status { json } => cmd::brain::Action::Status { json },
                BrainCommand::Reindex { json } => cmd::brain::Action::Reindex { json },
                BrainCommand::Recall {
                    query,
                    scope,
                    limit,
                    json,
                } => cmd::brain::Action::Recall {
                    query,
                    scope,
                    limit: usize::try_from(limit).unwrap_or(10),
                    json,
                },
                BrainCommand::Contact { action } => cmd::brain::Action::Contact(match action {
                    BrainContactCommand::Upsert(args) => {
                        let BrainContactUpsertArgs {
                            user_id,
                            username,
                            display_name,
                            role,
                            language,
                            timezone,
                            mbti,
                            mbti_confidence,
                            mbti_notes,
                            tags,
                            clear_mbti,
                            preferences,
                            last_seen_at,
                            note,
                            private_note,
                            json,
                        } = *args;
                        cmd::brain::ContactAction::Upsert(Box::new(cmd::brain::ContactUpsertArgs {
                            user_id,
                            username,
                            display_name,
                            role,
                            language,
                            timezone,
                            mbti,
                            mbti_confidence,
                            mbti_notes,
                            tags,
                            clear_mbti,
                            preferences,
                            last_seen_at,
                            note,
                            private_note,
                            json,
                        }))
                    }
                    BrainContactCommand::Get {
                        user_id,
                        scope,
                        json,
                    } => cmd::brain::ContactAction::Get {
                        user_id,
                        scope,
                        json,
                    },
                    BrainContactCommand::List { scope, json } => {
                        cmd::brain::ContactAction::List { scope, json }
                    }
                }),
                BrainCommand::Kb { action } => cmd::brain::Action::Kb(match action {
                    BrainKbCommand::Add {
                        slug,
                        title,
                        scope,
                        tags,
                        source,
                        body,
                        json,
                    } => cmd::brain::KbAction::Add {
                        slug,
                        title,
                        scope,
                        tags,
                        source,
                        body,
                        json,
                    },
                    BrainKbCommand::Get { slug, scope, json } => {
                        cmd::brain::KbAction::Get { slug, scope, json }
                    }
                    BrainKbCommand::List { scope, json } => {
                        cmd::brain::KbAction::List { scope, json }
                    }
                }),
                BrainCommand::Record {
                    kind,
                    topic,
                    scope,
                    title,
                    tags,
                    month,
                    date,
                    channel,
                    thread_ts,
                    author,
                    body,
                    json,
                } => cmd::brain::Action::Record(cmd::brain::RecordArgs {
                    kind,
                    topic,
                    scope,
                    title,
                    tags,
                    month,
                    date,
                    channel,
                    thread_ts,
                    author,
                    body,
                    json,
                }),
                BrainCommand::Snapshot { scope, json } => {
                    cmd::brain::Action::Snapshot { scope, json }
                }
                BrainCommand::Curated { target, body, json } => {
                    cmd::brain::Action::Curated { target, body, json }
                }
            }),
            MossCommand::Deliver {
                file,
                channel,
                thread,
                teaser,
                title,
                preview,
                canvas,
                as_file,
                wait,
                json,
            } => cmd::deliver::run(cmd::deliver::DeliverArgs {
                file,
                channel,
                thread,
                teaser,
                title,
                preview,
                canvas,
                as_file,
                wait,
                json,
            }),
            MossCommand::Progress {
                status,
                say,
                plan,
                tasks,
                channel,
                thread,
                json,
            } => cmd::progress::run(cmd::progress::ProgressArgs {
                status,
                say,
                plan,
                tasks,
                channel,
                thread,
                json,
            }),
            MossCommand::Skill { action } => match action {
                SkillCommand::Override {
                    target,
                    reset_target,
                    from,
                    json,
                } => {
                    if target.eq_ignore_ascii_case("reset") {
                        match reset_target.as_deref() {
                            Some(skill_name) => cmd::moss::skill_override_reset(skill_name, json),
                            None => Err(anyhow::anyhow!(
                                "missing built-in skill name; usage: `cc-moss moss skill override reset <builtin>`"
                            )),
                        }
                    } else {
                        match from.as_deref() {
                            Some(path) => cmd::moss::skill_override(&target, path, json),
                            None => Err(anyhow::anyhow!(
                                "missing `--from <file>`; usage: `cc-moss moss skill override <builtin> --from <file>`"
                            )),
                        }
                    }
                }
                other => cmd::skill::run(match other {
                    SkillCommand::Propose {
                        name,
                        summary,
                        body,
                        from,
                        json,
                    } => cmd::skill::SkillAction::Propose {
                        name,
                        summary,
                        body,
                        from,
                        json,
                    },
                    SkillCommand::Patch {
                        name,
                        summary,
                        body,
                        from,
                        json,
                    } => cmd::skill::SkillAction::Patch {
                        name,
                        summary,
                        body,
                        from,
                        json,
                    },
                    SkillCommand::List { index, json } => {
                        cmd::skill::SkillAction::List { index, json }
                    }
                    SkillCommand::Show {
                        name,
                        reference,
                        json,
                    } => cmd::skill::SkillAction::Show {
                        name,
                        reference,
                        json,
                    },
                    SkillCommand::Approve { proposal_id, json } => {
                        cmd::skill::SkillAction::Approve { proposal_id, json }
                    }
                    SkillCommand::Reject { proposal_id, json } => {
                        cmd::skill::SkillAction::Reject { proposal_id, json }
                    }
                    SkillCommand::Rollback { name, json } => {
                        cmd::skill::SkillAction::Rollback { name, json }
                    }
                    SkillCommand::Override { .. } => unreachable!(),
                }),
            },
            MossCommand::Cron { action } => match action {
                CronCommand::List { json } => {
                    cmd::proactive::run_cron(cmd::proactive::CronAction::List { json })
                }
                CronCommand::Add {
                    name,
                    schedule,
                    after,
                    at,
                    prompt,
                    no_agent,
                    channel,
                    target_session,
                    silent_if_empty,
                    execution,
                    isolated,
                    preflight,
                    model,
                    effort,
                    max_turns,
                    timeout,
                    delivery,
                    failure_delivery,
                    active_hours,
                    catch_up,
                    workdir,
                    json,
                } => {
                    let resolved_execution = if isolated {
                        Some(moss_core::proactive::CronExecution::Isolated)
                    } else {
                        execution.map(Into::into)
                    };
                    let options = cmd::proactive::CronJobOptions {
                        execution: resolved_execution,
                        preflight_cmd: (!preflight.is_empty()).then_some(preflight),
                        model,
                        effort: effort.map(|e| e.as_str().to_string()),
                        max_turns,
                        timeout_secs: timeout,
                        delivery: delivery.map(Into::into),
                        failure_delivery: failure_delivery.map(Into::into),
                        active_hours,
                        catch_up: catch_up.map(Into::into),
                        workdir,
                    };
                    if after.is_none() && at.is_none() && target_session.is_none() {
                        match schedule {
                            Some(schedule) => {
                                cmd::proactive::run_cron(cmd::proactive::CronAction::Add {
                                    name,
                                    schedule,
                                    prompt,
                                    no_agent_cmd: no_agent,
                                    channel,
                                    silent_if_empty,
                                    options: Box::new(options),
                                    json,
                                })
                            }
                            None => Err(anyhow::anyhow!(
                                "specify exactly one of --schedule, --after, or --at"
                            )),
                        }
                    } else {
                        run_cron_add_extended(
                            name,
                            schedule,
                            after,
                            at,
                            prompt,
                            no_agent,
                            channel,
                            target_session,
                            silent_if_empty,
                            options,
                            json,
                        )
                    }
                }
                CronCommand::Propose {
                    name,
                    schedule,
                    after,
                    at,
                    target_channel,
                    target_session,
                    prompt,
                    execution,
                    isolated,
                    model,
                    effort,
                    max_turns,
                    timeout,
                    delivery,
                    failure_delivery,
                    active_hours,
                    catch_up,
                    json,
                } => {
                    let resolved_execution = if isolated {
                        Some(moss_core::proactive::CronExecution::Isolated)
                    } else {
                        execution.map(Into::into)
                    };
                    let options = cmd::proactive::CronJobOptions {
                        execution: resolved_execution,
                        preflight_cmd: None,
                        model,
                        effort: effort.map(|e| e.as_str().to_string()),
                        max_turns,
                        timeout_secs: timeout,
                        delivery: delivery.map(Into::into),
                        failure_delivery: failure_delivery.map(Into::into),
                        active_hours,
                        catch_up: catch_up.map(Into::into),
                        workdir: None,
                    };
                    run_cron_propose_cli(
                        name,
                        schedule,
                        after,
                        at,
                        target_channel,
                        target_session,
                        prompt,
                        options,
                        json,
                    )
                }
                CronCommand::Remove { id, json } => {
                    cmd::proactive::run_cron(cmd::proactive::CronAction::Remove { id, json })
                }
                CronCommand::Enable { id, json } => {
                    cmd::proactive::run_cron(cmd::proactive::CronAction::Enable { id, json })
                }
                CronCommand::Disable { id, json } => {
                    cmd::proactive::run_cron(cmd::proactive::CronAction::Disable { id, json })
                }
                CronCommand::Run { id, json } => {
                    cmd::proactive::run_cron(cmd::proactive::CronAction::Run { id, json })
                }
            },
            MossCommand::Patrol { action } => cmd::proactive::run_patrol(match action {
                PatrolCommand::Status { json } => cmd::proactive::PatrolAction::Status { json },
            }),
            MossCommand::Grant { action } => cmd::proactive::run_grant(match action {
                GrantCommand::List { slot, json } => {
                    cmd::proactive::GrantAction::List { slot, json }
                }
                GrantCommand::Revoke {
                    slot,
                    grant_id,
                    all,
                    json,
                } => cmd::proactive::GrantAction::Revoke {
                    slot,
                    grant_id,
                    all,
                    json,
                },
            }),
            MossCommand::Todo { action } => cmd::todo::run(match action {
                TodoCommand::List { column, json } => cmd::todo::TodoAction::List { column, json },
                TodoCommand::Add {
                    title,
                    desc,
                    prio,
                    column,
                    source,
                    tag,
                    step,
                    json,
                } => cmd::todo::TodoAction::Add {
                    title,
                    desc,
                    prio,
                    column,
                    source,
                    tags: tag,
                    steps: step,
                    json,
                },
                TodoCommand::Move {
                    id,
                    column,
                    order,
                    json,
                } => cmd::todo::TodoAction::Move {
                    id,
                    column,
                    order,
                    json,
                },
                TodoCommand::Edit {
                    id,
                    title,
                    desc,
                    prio,
                    agent,
                    slot,
                    artifact,
                    toggle_step,
                    json,
                } => cmd::todo::TodoAction::Edit {
                    id,
                    title,
                    desc,
                    prio,
                    agent,
                    slot,
                    artifacts: artifact,
                    toggle_step,
                    json,
                },
                TodoCommand::Done { id, json } => cmd::todo::TodoAction::Done { id, json },
                TodoCommand::Rm { id, json } => cmd::todo::TodoAction::Rm { id, json },
            }),
            MossCommand::Web {
                print_url,
                no_open,
                rotate_token,
                port,
                serve,
            } => cmd::web::run_cli(cmd::web::WebCliArgs {
                print_url,
                no_open,
                rotate_token,
                port,
                serve,
            }),
            MossCommand::Feedback { action } => match action {
                FeedbackCommand::Summary { since, json } => {
                    let days = since
                        .trim()
                        .trim_end_matches(['d', 'D'])
                        .parse::<u32>()
                        .unwrap_or(7)
                        .clamp(1, 365);
                    cmd::moss_feedback::run_feedback_summary(days, json)
                }
            },
            MossCommand::React {
                channel,
                ts,
                emoji,
                remove,
                json,
            } => cmd::moss_feedback::run_react(&channel, &ts, &emoji, remove, json),
            MossCommand::Dream { action } => cmd::dream::run_cli(match *action {
                DreamCommand::Status { json } => cmd::dream::DreamAction::Status { json },
                DreamCommand::Run {
                    force,
                    dry_run,
                    no_llm,
                    module,
                    no_digest,
                    json,
                } => cmd::dream::DreamAction::Run {
                    force,
                    dry_run,
                    no_llm,
                    module,
                    no_digest,
                    json,
                },
                DreamCommand::History { limit, json } => {
                    cmd::dream::DreamAction::History { limit, json }
                }
                DreamCommand::Config {
                    enable,
                    disable,
                    window,
                    min_idle,
                    min_interval,
                    digest,
                    module_memory,
                    module_voice,
                    module_colleagues,
                    module_ops,
                    json,
                } => cmd::dream::DreamAction::Config {
                    enable,
                    disable,
                    window,
                    min_idle,
                    min_interval,
                    digest,
                    module_memory,
                    module_voice,
                    module_colleagues,
                    module_ops,
                    json,
                },
            }),
            // Taken above.
            MossCommand::Act { .. } | MossCommand::ProviderKey => Ok(()),
        }),
        Command::Ask { action } => report(cmd::ask::run(match action {
            AskCommand::List { json } => cmd::ask::Action::List { json },
            AskCommand::Answer {
                id,
                choice,
                text,
                allow,
                deny,
                message,
                by,
                json,
            } => cmd::ask::Action::Answer {
                id,
                choices: choice,
                texts: text,
                allow,
                deny,
                message,
                by: by.into(),
                json,
            },
            AskCommand::Take { name } => cmd::ask::Action::Take { name },
        })),
        Command::Slack { action } => cmd::slack::run(match action {
            SlackCommand::Status { json } => cmd::slack::Action::Status { json },
            SlackCommand::Manifest => cmd::slack::Action::Manifest,
            SlackCommand::Connect { stdin_json } => cmd::slack::Action::Connect { stdin_json },
            SlackCommand::Disconnect => cmd::slack::Action::Disconnect,
            SlackCommand::Test { json } => cmd::slack::Action::Test { json },
            SlackCommand::History {
                channel,
                thread,
                since,
                before,
                limit,
                query,
                json,
            } => cmd::slack::Action::History(cmd::slack::HistoryArgs {
                channel,
                thread,
                since,
                before,
                limit,
                query,
                json,
            }),
            SlackCommand::Directory { refresh, json } => {
                cmd::slack::Action::Directory { refresh, json }
            }
        }),
        Command::Whoami { json } => report(cmd::whoami::run(json)),
        Command::Team { action } => report(cmd::team::run(match action {
            TeamCommand::Tree { json } => cmd::team::Action::Tree { json },
            TeamCommand::Whoami { json } => cmd::team::Action::Whoami { json },
            TeamCommand::Enroll {
                session,
                parent,
                role,
                group,
                notify,
            } => cmd::team::Action::Enroll {
                session,
                parent,
                role,
                group,
                notify,
            },
            TeamCommand::Unenroll { session } => cmd::team::Action::Unenroll { session },
            TeamCommand::Parent { session, parent } => {
                cmd::team::Action::Parent { session, parent }
            }
            TeamCommand::Role { session, role } => cmd::team::Action::Role { session, role },
            TeamCommand::Group { session, group } => cmd::team::Action::Group { session, group },
            TeamCommand::Transfer {
                sessions,
                to,
                reason,
            } => cmd::team::Action::Transfer {
                sessions,
                to,
                reason,
            },
            TeamCommand::Sync { session, force } => cmd::team::Action::Sync { session, force },
            TeamCommand::Link {
                session_a,
                session_b,
                note,
            } => cmd::team::Action::Link {
                session_a,
                session_b,
                note,
            },
            TeamCommand::Unlink {
                session_a,
                session_b,
            } => cmd::team::Action::Unlink {
                session_a,
                session_b,
            },
            TeamCommand::Handoff(args) => cmd::team::Action::Handoff(cmd::team::HandoffArgs {
                old: args.old,
                new_name: args.new_name,
                agent: args.agent.map(Into::into),
                dir: args.dir,
                prompt: args.prompt,
                prompt_file: args.prompt_file,
                parent: args.parent,
                role: args.role,
                group: args.group,
                no_copy_peers: args.no_copy_peers,
                no_transfer_subordinates: args.no_transfer_subordinates,
                archive_old: args.archive_old,
                force_archive_old: args.force_archive_old,
                ready_timeout: args.ready_timeout,
                safe: args.safe,
                bypass: args.bypass,
                request: args.request,
                reason: args.reason,
                json: args.json,
            }),
        })),
        Command::Skill { action } => report(cmd::skills::run_cli(match action {
            ToolkitSkillCommand::Setup {
                agent,
                dry_run,
                yes,
                json,
            } => cmd::skills::ToolkitSkillAction::Setup {
                agent,
                dry_run,
                yes,
                json,
            },
            ToolkitSkillCommand::Status { agent, json } => {
                cmd::skills::ToolkitSkillAction::Status { agent, json }
            }
            ToolkitSkillCommand::Show { name, json } => {
                cmd::skills::ToolkitSkillAction::Show { name, json }
            }
            ToolkitSkillCommand::Remove {
                agent,
                dry_run,
                yes,
                json,
            } => cmd::skills::ToolkitSkillAction::Remove {
                agent,
                dry_run,
                yes,
                json,
            },
        })),
        Command::Agy { action } => match action {
            AgyCommand::Quota { json, refresh } => report(cmd::agy::quota_cli(json, refresh)),
            AgyCommand::Statusline { action } => report(match action {
                AgyStatuslineCommand::Install { json } => {
                    cmd::agy::statusline_cli(cmd::agy::StatuslineAction::Install, json)
                }
                AgyStatuslineCommand::Uninstall { json } => {
                    cmd::agy::statusline_cli(cmd::agy::StatuslineAction::Uninstall, json)
                }
                AgyStatuslineCommand::Status { json } => {
                    cmd::agy::statusline_cli(cmd::agy::StatuslineAction::Status, json)
                }
            }),
            AgyCommand::Migrate {
                yes,
                only,
                include_cron,
                json,
            } => exit(cmd::agy::migrate_cli(yes, &only, include_cron, json)),
            AgyCommand::StatuslineTap { probe } => cmd::agy::statusline_tap(probe),
            AgyCommand::Autopilot { json } => report(cmd::agy::autopilot_cli(json)),
        },
        Command::Model { action } => match action {
            ModelCommand::Set {
                session,
                model,
                json,
            } => exit(cmd::agy::model_set_cli(&session, &model, json)),
        },
        Command::Host { action } => report(match action {
            HostCommand::Check { json } => cmd::host::check(json),
            HostCommand::Tune { print } => cmd::host::tune(print),
        }),
        Command::Runtime { action } => report(cmd::runtime::run_cli(match action {
            RuntimeCommand::Check { refresh, json } => {
                cmd::runtime::RuntimeAction::Check { json, refresh }
            }
            RuntimeCommand::Upgrade {
                target,
                restart_idle,
                dry_run,
                yes,
                json,
            } => cmd::runtime::RuntimeAction::Upgrade {
                target,
                restart_idle,
                dry_run,
                yes,
                json,
            },
        })),
        Command::Debug { action } => report(cmd::debug::run(match action {
            DebugCommand::On {
                ttl,
                modules,
                include_snippets,
                json,
            } => cmd::debug::DebugAction::On {
                ttl,
                modules,
                include_snippets,
                json,
            },
            DebugCommand::Off { json } => cmd::debug::DebugAction::Off { json },
            DebugCommand::Status { json } => cmd::debug::DebugAction::Status { json },
            DebugCommand::Tail {
                component,
                level,
                trace,
                slot,
                lines,
                follow,
                json,
            } => cmd::debug::DebugAction::Tail {
                component,
                level,
                trace,
                slot,
                lines,
                follow,
                json,
            },
            DebugCommand::Emit {
                component,
                level,
                event,
                trace,
                slot,
                decision,
                reason,
                duration_ms,
                data,
                json,
            } => cmd::debug::DebugAction::Emit {
                component,
                level,
                event,
                trace,
                slot,
                decision,
                reason,
                duration_ms,
                data,
                json,
            },
            DebugCommand::Report { since, save, json } => {
                cmd::debug::DebugAction::Report { since, save, json }
            }
            DebugCommand::Bundle {
                since,
                out,
                oslog,
                json,
            } => cmd::debug::DebugAction::Bundle {
                since,
                out,
                oslog,
                json,
            },
            DebugCommand::Collect {
                hosts,
                since,
                bundles,
                out,
                json,
            } => cmd::debug::DebugAction::Collect {
                hosts,
                since,
                bundles,
                out,
                json,
            },
            DebugCommand::Clean {
                keep_days,
                include_bundles,
                json,
            } => cmd::debug::DebugAction::Clean {
                keep_days,
                include_bundles,
                json,
            },
        })),
        Command::Watch { action } => report(cmd::watch::run(match action {
            WatchCommand::Register {
                id,
                mode,
                interval,
                grace,
                max_strikes,
                slot,
                probe,
                note,
                json,
            } => cmd::watch::WatchAction::Register {
                id,
                mode,
                interval,
                grace,
                max_strikes,
                slot,
                probe,
                note,
                json,
            },
            WatchCommand::Heartbeat {
                id,
                verdict,
                summary,
                fingerprint,
                cooldown,
                epoch,
                json,
            } => cmd::watch::WatchAction::Heartbeat {
                id,
                verdict,
                summary,
                fingerprint,
                cooldown,
                epoch,
                json,
            },
            WatchCommand::Status {
                id,
                slot,
                all,
                json,
            } => cmd::watch::WatchAction::Status {
                id,
                slot,
                all,
                json,
            },
            WatchCommand::Handoff { id, to, json } => {
                cmd::watch::WatchAction::Handoff { id, to, json }
            }
            WatchCommand::Pause { id, json } => cmd::watch::WatchAction::Pause { id, json },
            WatchCommand::Resume {
                id,
                reset_breaker,
                json,
            } => cmd::watch::WatchAction::Resume {
                id,
                reset_breaker,
                json,
            },
            WatchCommand::Complete { id, summary, json } => {
                cmd::watch::WatchAction::Complete { id, summary, json }
            }
            WatchCommand::Remove { id, json } => cmd::watch::WatchAction::Remove { id, json },
        })),
        Command::Peer { action } => cmd::peer::run(match action {
            PeerCommand::List { json } => cmd::peer::PeerAction::List { json },
            PeerCommand::Ping { peer, json } => cmd::peer::PeerAction::Ping { peer, json },
            PeerCommand::Ls { peer, all, json } => cmd::peer::PeerAction::Ls { peer, all, json },
            PeerCommand::Outbox { peer, json } => cmd::peer::PeerAction::Outbox { peer, json },
            PeerCommand::Flush { peer, json } => cmd::peer::PeerAction::Flush { peer, json },
            PeerCommand::Pull { peer, json } => cmd::peer::PeerAction::Pull { peer, json },
            PeerCommand::OutboxExport { for_device, json } => {
                cmd::peer::PeerAction::OutboxExport { for_device, json }
            }
            PeerCommand::OutboxAck {
                for_device,
                ids,
                json,
            } => cmd::peer::PeerAction::OutboxAck {
                for_device,
                ids,
                json,
            },
            PeerCommand::Status { json } => cmd::peer::PeerAction::Status { json },
            PeerCommand::Pair {
                peer,
                zone,
                ws_url,
                psk_stdin,
                print_psk,
                json,
            } => cmd::peer::PeerAction::Pair {
                peer,
                zone,
                ws_url,
                psk_stdin,
                print_psk,
                json,
            },
        }),
        Command::Note {
            name,
            goal,
            state,
            text,
            clear,
        } => report(cmd::note::run(cmd::note::NoteArgs {
            name,
            goal,
            state,
            text,
            clear,
        })),
        Command::Alias { action } => cmd::alias::run(match action {
            AliasCommand::Ls { json } => cmd::alias::Action::Ls { json },
            AliasCommand::Add {
                force,
                json,
                name,
                command,
            } => cmd::alias::Action::Add {
                name,
                command,
                force,
                json,
            },
            AliasCommand::Rm { json, name } => cmd::alias::Action::Rm { name, json },
        }),
        Command::Config { action } => cmd::config::run(match action {
            ConfigCommand::Get { json, key } => cmd::config::Action::Get { key, json },
            ConfigCommand::Set { json, key, value } => {
                cmd::config::Action::Set { key, value, json }
            }
        }),
        Command::Setup {
            dry_run,
            yes,
            uninstall,
            agent,
            settings,
            zshrc,
            no_skills,
            skills_only,
            reconcile,
        } => report(cmd::setup::run(cmd::setup::Options {
            dry_run,
            yes,
            uninstall,
            agent,
            settings,
            zshrc,
            no_skills,
            skills_only,
            reconcile,
            quiet: false,
        })),
    }
}

/// Keep `cc-moss new`'s orchestration flags (`--prompt`, `--prompt-file`,
/// `--wait-ready`, `--ready-timeout`) out of `claude_args` before running
/// `moss_core::launch_args::normalize_new`, while leaving anything after `--`
/// untouched.
fn normalize_new_argv(rest: &[String]) -> Vec<String> {
    const READY_WITH_VALUE: [&str; 3] = ["--prompt", "--prompt-file", "--ready-timeout"];
    const READY_BOOLEAN: [&str; 2] = ["--wait-ready", "--bypass"];
    const PASS_THROUGH_WITH_VALUE: [&str; 11] = [
        "-C",
        "--dir",
        "-a",
        "--agent",
        "--backend",
        "--parent",
        "--role",
        "--group",
        "--peer",
        "-n",
        "--name",
    ];
    let mut extracted = Vec::new();
    let mut remaining = Vec::with_capacity(rest.len());
    let mut i = 0;
    while i < rest.len() {
        let arg = &rest[i];
        i += 1;
        if arg == "--" {
            remaining.push(arg.clone());
            remaining.extend(rest[i..].iter().cloned());
            break;
        }
        let flag = arg.split_once('=').map_or(arg.as_str(), |(f, _)| f);
        if READY_BOOLEAN.contains(&arg.as_str()) {
            extracted.push(arg.clone());
        } else if READY_WITH_VALUE.contains(&flag) {
            extracted.push(arg.clone());
            if !arg.contains('=') && i < rest.len() {
                extracted.push(rest[i].clone());
                i += 1;
            }
        } else if PASS_THROUGH_WITH_VALUE.contains(&flag) {
            remaining.push(arg.clone());
            if !arg.contains('=') && i < rest.len() {
                remaining.push(rest[i].clone());
                i += 1;
            }
        } else {
            remaining.push(arg.clone());
        }
    }
    let normalized = moss_core::launch_args::normalize_new(&remaining);
    extracted.extend(normalized);
    extracted
}

/// Pre-clap argument parser for `cc-moss hook [--agent <claude|agy>] <event>`.
/// Accepts `--agent` before or after `<event>`, in `--agent <v>` or
/// `--agent=<v>` form, and ignores unknown flags so hooks never exit 2.
fn parse_hook_args(args: &[String]) -> (Option<moss_core::agent::AgentKind>, String) {
    let mut agent = Some(moss_core::agent::AgentKind::Claude);
    let mut event = String::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--agent" {
            if let Some(value) = args.get(i) {
                i += 1;
                agent = moss_core::agent::AgentKind::parse(value);
            } else {
                agent = None;
            }
        } else if let Some(value) = arg.strip_prefix("--agent=") {
            agent = moss_core::agent::AgentKind::parse(value);
        } else if !arg.starts_with('-') && event.is_empty() {
            event = arg.clone();
        }
    }
    (agent, event)
}

/// Help, version and usage errors, in the reader's language. Only reached
/// when something is shown, so the hooks never decide a language.
fn explain(error: clap::Error, argv: &[std::ffi::OsString]) -> ! {
    if i18n::lang() == i18n::Lang::Zh {
        if let Err(zh) = help_zh::localize(Cli::command()).try_get_matches_from(argv) {
            zh.exit();
        }
    }
    error.exit()
}

/// Success when it worked, failure when it said no (exit 1).
fn exit(result: anyhow::Result<bool>) -> std::process::ExitCode {
    match result {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(e) => report(Err(e)),
    }
}

fn cron_cli_state_dir() -> std::path::PathBuf {
    if let Some(env_state) = std::env::var_os("CC_MOSS_STATE_DIR").filter(|v| !v.is_empty()) {
        return std::path::PathBuf::from(env_state);
    }
    moss_core::store_dir::state_dir()
}

fn is_worker_cli_context(state: &std::path::Path) -> bool {
    if std::env::var(moss_core::moss::ROLE_ENV).ok().as_deref() == Some("moss-worker") {
        return true;
    }
    if std::env::var("CC_MOSS_BRAIN_SCOPE")
        .ok()
        .is_some_and(|v| v.trim().starts_with("channel:"))
    {
        return true;
    }
    if std::env::var("CC_MOSS_WORKER_CHANNEL")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return true;
    }
    let Ok(cwd) = std::env::current_dir() else {
        return true;
    };
    let workers_dir = moss_core::moss::home_dir(state).join("workers");
    let canon_cwd = std::fs::canonicalize(&cwd).unwrap_or(cwd);
    let canon_workers = std::fs::canonicalize(&workers_dir).unwrap_or(workers_dir);
    canon_cwd == canon_workers || canon_cwd.starts_with(&canon_workers)
}

#[allow(clippy::too_many_arguments)]
fn run_cron_add_extended(
    name: String,
    schedule: Option<String>,
    after: Option<String>,
    at: Option<String>,
    prompt: Option<String>,
    no_agent_cmd: Vec<String>,
    channel: Option<String>,
    target_session: Option<String>,
    silent_if_empty: bool,
    mut options: cmd::proactive::CronJobOptions,
    as_json: bool,
) -> anyhow::Result<()> {
    use anyhow::bail;
    use moss_core::proactive::{
        CronJob, CronMode, CronSchedule, CronStore, CronTarget, CronTrigger,
    };

    let state = cron_cli_state_dir();
    if is_worker_cli_context(&state) {
        bail!("Channel workers cannot run `moss cron`.");
    }
    if moss_core::moss::orchestrator::is_subtask_env() {
        bail!("Read-only subtasks cannot run `moss cron`.");
    }
    cmd::proactive::refuse_any_agent_role(&state, "register Cron jobs")?;

    let trigger_count =
        usize::from(schedule.is_some()) + usize::from(after.is_some()) + usize::from(at.is_some());
    if trigger_count != 1 {
        bail!("specify exactly one of --schedule, --after, or --at");
    }

    let is_agent = prompt.is_some();
    let mode = match (prompt, no_agent_cmd.is_empty()) {
        (Some(prompt), true) => CronMode::Agent { prompt },
        (None, false) => CronMode::NoAgent {
            command: no_agent_cmd,
        },
        (Some(_), false) => bail!("specify either --prompt or --no-agent, not both"),
        (None, true) => bail!("must specify either --prompt or --no-agent"),
    };
    cmd::proactive::validate_cron_job_options(&mut options, is_agent)?;

    let now = moss_core::slot::now_ms();
    let (schedule_str, trigger) = if let Some(sched) = schedule {
        CronSchedule::parse(&sched)?;
        let trimmed = sched.trim().to_string();
        (
            trimmed.clone(),
            CronTrigger::Recurring { schedule: trimmed },
        )
    } else if let Some(after_raw) = after {
        let delay = cmd::proactive::parse_cron_after_ms(&after_raw)?;
        (
            String::new(),
            CronTrigger::Once {
                run_at_ms: now.saturating_add(delay),
                completed_at_ms: None,
            },
        )
    } else {
        let at_raw = at.as_deref().unwrap_or("");
        let run_at_ms = cmd::proactive::parse_cron_at_ms(at_raw, now)?;
        (
            String::new(),
            CronTrigger::Once {
                run_at_ms,
                completed_at_ms: None,
            },
        )
    };

    let (target_channel, target) = if let Some(slot_raw) = target_session {
        let trimmed = slot_raw.trim().to_string();
        if trimmed.is_empty() {
            bail!("--target-session cannot be empty");
        }
        (None, CronTarget::Session { slot_id: trimmed })
    } else {
        let target_channel = match channel {
            Some(raw) if !raw.trim().is_empty() => {
                let trimmed = raw.trim().to_string();
                moss_core::slack::routing::validate_channel_id(&trimmed)?;
                Some(trimmed)
            }
            _ => None,
        };
        (
            target_channel.clone(),
            CronTarget::Slack {
                channel_id: target_channel,
            },
        )
    };

    let id_prefix = if matches!(trigger, CronTrigger::Once { .. }) {
        "once"
    } else {
        "cron"
    };
    let job = CronJob {
        id: format!("{id_prefix}-{}", uuid::Uuid::new_v4().simple()),
        name: name.trim().to_string(),
        schedule: schedule_str,
        enabled: true,
        mode,
        target_channel,
        silent_if_empty,
        last_run_slot: None,
        last_run_at_ms: None,
        last_output_hash: None,
        trigger: Some(trigger),
        target: Some(target),
        origin_channel: None,
        origin_thread_ts: None,
        execution: options.execution,
        preflight_cmd: options.preflight_cmd,
        model: options.model,
        effort: options.effort,
        max_turns: options.max_turns,
        timeout_secs: options.timeout_secs,
        delivery: options.delivery,
        failure_delivery: options.failure_delivery,
        active_hours: options.active_hours,
        catch_up: options.catch_up,
        workdir: options.workdir,
    };
    job.validate()?;

    let home = moss_core::moss::home_dir(&state);
    CronStore::mutate_locked(&home, |jobs| {
        jobs.push(job.clone());
        Ok(())
    })?;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": 1,
                "job": job,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Added Cron job `{}` ({}).", job.name, job.id),
                format!("已新增定时任务 `{}`（{}）。", job.name, job.id)
            )
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_cron_propose_cli(
    name: String,
    schedule: Option<String>,
    after: Option<String>,
    at: Option<String>,
    target_channel: Option<String>,
    target_session: Option<String>,
    prompt: String,
    options: cmd::proactive::CronJobOptions,
    as_json: bool,
) -> anyhow::Result<()> {
    use anyhow::bail;

    let state = cron_cli_state_dir();
    if is_worker_cli_context(&state) {
        bail!("Channel workers cannot propose Cron jobs.");
    }
    if moss_core::moss::orchestrator::is_subtask_env() {
        bail!("Read-only subtasks cannot propose Cron jobs.");
    }

    let home = moss_core::moss::home_dir(&state);
    let active_target = moss_core::moss::progress::read_active_target(&home);
    let origin_channel = active_target
        .as_ref()
        .map(|t| t.channel_id.trim().to_string())
        .filter(|s| !s.is_empty());
    let origin_thread_ts = active_target
        .as_ref()
        .map(|t| t.thread_ts.trim().to_string())
        .filter(|s| !s.is_empty());

    let proposed_by = if std::env::var(moss_core::moss::ROLE_ENV).ok().as_deref()
        == Some(moss_core::moss::ROLE)
    {
        moss_core::team::MOSS_ROOT_ID.to_string()
    } else {
        "owner".to_string()
    };

    let outcome = cmd::proactive::cmd_cron_propose(
        &state,
        &moss_core::config::config_path(),
        cmd::proactive::CronProposeInput {
            name,
            schedule,
            after,
            at,
            target: target_channel.or(target_session),
            prompt,
            proposed_by,
            origin_channel,
            origin_thread_ts,
            options,
            now_ms: moss_core::slot::now_ms(),
        },
    )?;

    if as_json {
        println!("{}", serde_json::to_string_pretty(&outcome)?);
    } else {
        match outcome {
            cmd::proactive::CronProposeOutcome::AutoAllowed { job } => {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Auto-allowed one-shot Cron job `{}` ({}).",
                            job.name, job.id
                        ),
                        format!(
                            "Host 模式已自动放行一次性定时任务 `{}`（{}）。",
                            job.name, job.id
                        )
                    )
                );
            }
            cmd::proactive::CronProposeOutcome::PendingApproval { proposal } => {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Queued Cron proposal `{}` ({}) for 1-Tap Owner Slack approval.",
                            proposal.name, proposal.id
                        ),
                        format!(
                            "已提交定时任务提案 `{}`（{}），等待 Owner 在 Slack 一键审批。",
                            proposal.name, proposal.id
                        )
                    )
                );
            }
        }
    }
    Ok(())
}

fn report(result: anyhow::Result<()>) -> std::process::ExitCode {
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            let newer = e
                .chain()
                .find_map(|c| c.downcast_ref::<moss_core::registry::NewerSchema>());
            match newer {
                Some(_) => eprintln!(
                    "cc-moss: {}",
                    tr!(
                        "this registry was written by a newer cc-moss, so this version only reads it; upgrade cc-moss",
                        "这份会话记录是更新版本的 cc-moss 写的，当前版本只能读不能改，请升级 cc-moss"
                    )
                ),
                None => eprintln!("cc-moss: {e:#}"),
            }
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_new_argv_preserves_ready_and_prompt_flags_and_forwards_agent_flags() {
        // Run with an 8 MiB stack (matching main thread) because debug `Cli::try_parse_from`
        // materializes all 25+ subcommand enums on the stack.
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let raw: Vec<String> = [
                    "worker-a",
                    "-C",
                    "/tmp/work",
                    "--prompt",
                    "-hyphen prompt",
                    "--wait-ready",
                    "--ready-timeout",
                    "30s",
                    "--bypass",
                    "--model",
                    "opus",
                    "--detach",
                    "--json",
                ]
                .into_iter()
                .map(String::from)
                .collect();
                let mut argv = vec!["cc-moss".to_string(), "new".to_string()];
                argv.extend(normalize_new_argv(&raw));
                let cli = Cli::try_parse_from(&argv).expect("normalized argv should parse cleanly");
                match cli.command {
                    Some(Command::New {
                        name,
                        prompt,
                        wait_ready,
                        ready_timeout,
                        bypass,
                        detach,
                        json,
                        claude_args,
                        ..
                    }) => {
                        assert_eq!(name.as_deref(), Some("worker-a"));
                        assert_eq!(prompt.as_deref(), Some("-hyphen prompt"));
                        assert!(wait_ready);
                        assert_eq!(ready_timeout.as_deref(), Some("30s"));
                        assert!(bypass);
                        assert!(detach);
                        assert!(json);
                        assert_eq!(claude_args, vec!["--model", "opus"]);
                    }
                    _ => panic!("expected Command::New"),
                }

                // Everything after `--` stays forwarded to the agent unchanged.
                let raw_dash: Vec<String> = ["worker-b", "--", "--prompt", "agent-flag"]
                    .into_iter()
                    .map(String::from)
                    .collect();
                let mut argv_dash = vec!["cc-moss".to_string(), "new".to_string()];
                argv_dash.extend(normalize_new_argv(&raw_dash));
                let cli_dash = Cli::try_parse_from(&argv_dash).unwrap();
                match cli_dash.command {
                    Some(Command::New {
                        name,
                        prompt,
                        claude_args,
                        ..
                    }) => {
                        assert_eq!(name.as_deref(), Some("worker-b"));
                        assert!(prompt.is_none());
                        assert_eq!(claude_args, vec!["--prompt", "agent-flag"]);
                    }
                    _ => panic!("expected Command::New"),
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn wave3_cli_commands_parse_cleanly() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                // 1. send with priority, wait-delivered (default & explicit), raw-immediate, from, json
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "send",
                    "worker-1",
                    "--priority",
                    "urgent",
                    "--wait-delivered",
                    "15",
                    "--from",
                    "lead",
                    "--json",
                    "--",
                    "run",
                    "tests",
                ])
                .unwrap();
                match cli.command {
                    Some(Command::Send {
                        target,
                        priority,
                        wait_delivered,
                        raw_immediate,
                        from,
                        dedup_key,
                        epoch,
                        watchdog_id,
                        no_queue,
                        json,
                        text,
                    }) => {
                        assert_eq!(target, "worker-1");
                        assert_eq!(priority, "urgent");
                        assert_eq!(wait_delivered, Some(15));
                        assert!(!raw_immediate);
                        assert_eq!(from.as_deref(), Some("lead"));
                        assert!(dedup_key.is_none());
                        assert!(epoch.is_none());
                        assert!(watchdog_id.is_none());
                        assert!(!no_queue);
                        assert!(json);
                        assert_eq!(text, vec!["run", "tests"]);
                    }
                    _ => panic!("expected Command::Send"),
                }

                // 2. msg status
                let cli =
                    Cli::try_parse_from(["cc-moss", "msg", "status", "01JMSG123", "--json"])
                        .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Msg {
                        action: MsgCommand::Status { ref id, json: true }
                    }) if id == "01JMSG123"
                ));

                // 3. inbox list
                let cli =
                    Cli::try_parse_from(["cc-moss", "inbox", "list", "worker-1", "--all", "--json"])
                        .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Inbox {
                        action: InboxCommand::List { ref target, all: true, json: true }
                    }) if target.as_deref() == Some("worker-1")
                ));

                // 4. interrupt
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "interrupt",
                    "worker-1",
                    "--then",
                    "switch branch",
                    "--abort-shell",
                    "--timeout",
                    "12",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Interrupt {
                        ref target,
                        ref then,
                        abort_shell: true,
                        timeout: 12,
                        json: true,
                    }) if target == "worker-1" && then.as_deref() == Some("switch branch")
                ));

                // 5. compact
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "compact",
                    "worker-1",
                    "--focus",
                    "keep PR diff",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Compact {
                        ref target,
                        ref focus,
                        json: true,
                    }) if target == "worker-1" && focus.as_deref() == Some("keep PR diff")
                ));

                // 6. moss cron add with --after & --target-session
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "cron",
                    "add",
                    "--name",
                    "check",
                    "--after",
                    "15m",
                    "--target-session",
                    "worker-1",
                    "--prompt",
                    "verify build",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Cron {
                            action: CronCommand::Add {
                                ref name,
                                schedule: None,
                                ref after,
                                at: None,
                                ref target_session,
                                json: true,
                                ..
                            }
                        }
                    }) if name == "check" && after.as_deref() == Some("15m") && target_session.as_deref() == Some("worker-1")
                ));

                // 7. moss cron propose
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "cron",
                    "propose",
                    "--name",
                    "daily",
                    "--schedule",
                    "0 9 * * *",
                    "--target-channel",
                    "C0123456789",
                    "--prompt",
                    "morning summary",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Cron {
                            action: CronCommand::Propose {
                                ref name,
                                ref schedule,
                                ref target_channel,
                                ref prompt,
                                json: true,
                                ..
                            }
                        }
                    }) if name == "daily" && schedule.as_deref() == Some("0 9 * * *") && target_channel.as_deref() == Some("C0123456789") && prompt == "morning summary"
                ));

                // 8. moss cron add with OS-native low-cost runtime flags
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "cron",
                    "add",
                    "--name",
                    "two-stage-watch",
                    "--schedule",
                    "*/10 * * * *",
                    "--preflight",
                    "/bin/echo",
                    "ok",
                    "--prompt",
                    "summarize changes",
                    "--model",
                    "fast-model",
                    "--effort",
                    "low",
                    "--max-turns",
                    "6",
                    "--timeout",
                    "90",
                    "--delivery",
                    "brain",
                    "--failure-delivery",
                    "owner-dm",
                    "--active-hours",
                    "08:00-22:00",
                    "--catch-up",
                    "run-once",
                    "--workdir",
                    "/tmp",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Cron {
                            action: CronCommand::Add {
                                ref name,
                                ref preflight,
                                ref model,
                                effort: Some(CronEffortArg::Low),
                                max_turns: Some(6),
                                timeout: Some(90),
                                delivery: Some(CronDeliveryArg::Brain),
                                failure_delivery: Some(CronFailureDeliveryArg::OwnerDm),
                                ref active_hours,
                                catch_up: Some(CronCatchUpArg::RunOnce),
                                ref workdir,
                                json: true,
                                ..
                            }
                        }
                    }) if name == "two-stage-watch"
                        && preflight == &vec!["/bin/echo".to_string(), "ok".to_string()]
                        && model.as_deref() == Some("fast-model")
                        && active_hours.as_deref() == Some("08:00-22:00")
                        && workdir.as_deref() == Some("/tmp")
                ));

                // 9. --isolated convenience flag parses cleanly and conflicts with --execution
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "cron",
                    "add",
                    "--name",
                    "iso",
                    "--schedule",
                    "0 * * * *",
                    "--isolated",
                    "--prompt",
                    "ping",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Cron {
                            action: CronCommand::Add {
                                isolated: true,
                                execution: None,
                                ..
                            }
                        }
                    })
                ));
                assert!(Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "cron",
                    "add",
                    "--name",
                    "conflict",
                    "--schedule",
                    "0 * * * *",
                    "--isolated",
                    "--execution",
                    "two-stage",
                    "--prompt",
                    "ping",
                ])
                .is_err());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn moss_dream_cli_subcommands_parse_cleanly() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let cli =
                    Cli::try_parse_from(["cc-moss", "moss", "dream", "status", "--json"]).unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Dream { action }
                    }) if matches!(*action, DreamCommand::Status { json: true })
                ));

                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "dream",
                    "run",
                    "--force",
                    "--dry-run",
                    "--no-llm",
                    "--module",
                    "voice",
                    "--no-digest",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Dream { action }
                    }) if matches!(
                        *action,
                        DreamCommand::Run {
                            force: true,
                            dry_run: true,
                            no_llm: true,
                            module: Some(ref m),
                            no_digest: true,
                            json: true,
                        } if m == "voice"
                    )
                ));

                let cli = Cli::try_parse_from([
                    "cc-moss", "moss", "dream", "history", "--limit", "5", "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Dream { action }
                    }) if matches!(*action, DreamCommand::History { limit: 5, json: true })
                ));

                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "dream",
                    "config",
                    "--enable",
                    "--window",
                    "2-6",
                    "--min-idle",
                    "30",
                    "--min-interval",
                    "18",
                    "--digest",
                    "on",
                    "--module-memory",
                    "on",
                    "--module-voice",
                    "off",
                    "--module-colleagues",
                    "on",
                    "--module-ops",
                    "on",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Moss {
                        action: MossCommand::Dream { action }
                    }) if matches!(
                        *action,
                        DreamCommand::Config {
                            enable: true,
                            disable: false,
                            window: Some(ref w),
                            min_idle: Some(30),
                            min_interval: Some(18),
                            digest: Some(ref d),
                            module_memory: Some(_),
                            module_voice: Some(_),
                            module_colleagues: Some(_),
                            module_ops: Some(_),
                            json: true,
                        } if w == "2-6" && d == "on"
                    )
                ));

                // --enable and --disable conflict
                assert!(Cli::try_parse_from([
                    "cc-moss",
                    "moss",
                    "dream",
                    "config",
                    "--enable",
                    "--disable",
                ])
                .is_err());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn peer_and_mesh_cli_subcommands_parse_cleanly() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "send",
                    "studio-b:worker-1",
                    "--priority",
                    "urgent",
                    "--dedup-key",
                    "alert:api",
                    "--epoch",
                    "4",
                    "--watchdog-id",
                    "fleet-soak",
                    "--no-queue",
                    "--json",
                    "--",
                    "hello",
                    "peer",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Send {
                        ref target,
                        ref dedup_key,
                        epoch: Some(4),
                        ref watchdog_id,
                        no_queue: true,
                        json: true,
                        ..
                    }) if target == "studio-b:worker-1"
                        && dedup_key.as_deref() == Some("alert:api")
                        && watchdog_id.as_deref() == Some("fleet-soak")
                ));

                let cli = Cli::try_parse_from([
                    "cc-moss",
                    "inbox",
                    "ingest",
                    "--from-peer",
                    "studio-b",
                    "--local-instance",
                    "--envelope",
                    "/tmp/env.json",
                    "--json",
                ])
                .unwrap();
                assert!(matches!(
                    cli.command,
                    Some(Command::Inbox {
                        action: InboxCommand::Ingest {
                            ref from_peer,
                            local_instance: true,
                            ref envelope,
                            json: true,
                        }
                    }) if from_peer.as_deref() == Some("studio-b")
                        && envelope.as_deref() == Some(std::path::Path::new("/tmp/env.json"))
                ));

                assert!(matches!(
                    Cli::try_parse_from(["cc-moss", "peer", "list", "--json"])
                        .unwrap()
                        .command,
                    Some(Command::Peer {
                        action: PeerCommand::List { json: true }
                    })
                ));
                assert!(matches!(
                    Cli::try_parse_from(["cc-moss", "peer", "ping", "studio-b", "--json"])
                        .unwrap()
                        .command,
                    Some(Command::Peer {
                        action: PeerCommand::Ping { ref peer, json: true }
                    }) if peer == "studio-b"
                ));
                assert!(matches!(
                    Cli::try_parse_from(["cc-moss", "peer", "ls", "studio-b", "--all", "--json"])
                        .unwrap()
                        .command,
                    Some(Command::Peer {
                        action: PeerCommand::Ls { ref peer, all: true, json: true }
                    }) if peer == "studio-b"
                ));
                assert!(matches!(
                    Cli::try_parse_from(["cc-moss", "peer", "outbox", "studio-b", "--json"])
                        .unwrap()
                        .command,
                    Some(Command::Peer {
                        action: PeerCommand::Outbox { ref peer, json: true }
                    }) if peer.as_deref() == Some("studio-b")
                ));
                assert!(matches!(
                    Cli::try_parse_from(["cc-moss", "peer", "flush", "--json"])
                        .unwrap()
                        .command,
                    Some(Command::Peer {
                        action: PeerCommand::Flush {
                            peer: None,
                            json: true
                        }
                    })
                ));
                assert!(matches!(
                    Cli::try_parse_from(["cc-moss", "peer", "pull", "studio-b", "--json"])
                        .unwrap()
                        .command,
                    Some(Command::Peer {
                        action: PeerCommand::Pull { ref peer, json: true }
                    }) if peer == "studio-b"
                ));
                assert!(matches!(
                    Cli::try_parse_from([
                        "cc-moss",
                        "peer",
                        "outbox-export",
                        "--for",
                        "workstation-a",
                        "--json"
                    ])
                    .unwrap()
                    .command,
                    Some(Command::Peer {
                        action: PeerCommand::OutboxExport { ref for_device, json: true }
                    }) if for_device == "workstation-a"
                ));
                assert!(matches!(
                    Cli::try_parse_from([
                        "cc-moss",
                        "peer",
                        "outbox-ack",
                        "--for",
                        "workstation-a",
                        "--ids",
                        "ID1,ID2",
                        "--json"
                    ])
                    .unwrap()
                    .command,
                    Some(Command::Peer {
                        action: PeerCommand::OutboxAck { ref for_device, ref ids, json: true }
                    }) if for_device == "workstation-a" && ids == "ID1,ID2"
                ));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
