# cc-moss guide

**English** · [简体中文](guide.md) · [Back to the README](../README.en.md)

## Install

**Requirements:** macOS or Linux, [Claude Code](https://code.claude.com/docs) or Google Antigravity (`agy`) (or both), [tmux](https://github.com/tmux/tmux)
(3.2 or newer for the popup picker), and zsh for the shell additions (bash and fish users get everything else,
`t` included; see the [FAQ](#faq)). The bundled starship prompt looks best with a [Nerd Font](https://www.nerdfonts.com).

```sh
brew install larrykoo711/tap/cc-moss     # macOS and x86_64 Linux
cc-moss install                          # shows every change and asks first
cc-moss doctor                           # checks that everything is in place
```

<details>
<summary>Other ways to install</summary>

- **Prebuilt binaries** for macOS (Apple silicon, Intel) and Linux (x86_64, arm64, static) are on the
  [releases page](https://github.com/larrykoo711/cc-moss/releases). Unpack, put `cc-moss` on your `PATH`. This is
  the way for arm64 Linux, where Homebrew does not run. The macOS download has the menubar app (`cc-moss.app`) next
  to the binary: run `./cc-moss install` in the unpacked folder to put it in `~/Applications` as well, or drag
  `cc-moss.app` into Applications yourself.
- **From source** (Rust 1.89 or newer, and a C compiler for the bundled SQLite):
  `cargo install --locked --git https://github.com/larrykoo711/cc-moss cc-moss`

</details>

`cc-moss install` sets up the whole terminal, adding to your files rather than overwriting them:

| Part | What it does |
|---|---|
| `hooks` | Eight hooks in `~/.claude/settings.json` for Claude Code, plus the `"cc-moss"` hook group (six hooks, leaving other entries untouched) in `~/.gemini/config/hooks.json` when Antigravity (`agy`) is present, so sessions report events and questions can be answered from elsewhere (see [Multi-agent sessions](#multi-agent-sessions-claude-code-and-antigravity) and [Answering a session's questions from elsewhere](#answering-a-sessions-questions-from-elsewhere)); `skipDangerousModePermissionPrompt` set to `true` if you haven't set it, so new sessions don't stall on the bypass warning (see [Permissions for new sessions](#permissions-for-new-sessions)); the `t` alias (`~/.local/bin/t`, see [Aliases](#aliases)) |
| `skills` | Installs or updates the bundled `cc-moss-toolkit` skill for detected Claude Code (`~/.claude/skills/`) and Antigravity (`~/.gemini/skills/`) setups without overwriting user-customized copies (also managed standalone via `cc-moss skill`; see [Agent orchestration and built-in skills](#agent-orchestration-and-built-in-skills)) |
| `tmux` | A tuned config in `~/.config/cc-moss/tmux.conf`, loaded from one line at the top of your `~/.tmux.conf`; anything you set below that line wins |
| `starship` | A starship prompt, only if you have no starship config yet (`--replace-starship` to swap yours) |
| `shell` | Resets the terminal after a dropped ssh, and gives non-interactive shells (`ssh host cmd`, cron) the Homebrew PATH |
| `app` | macOS only: the menubar app comes with cc-moss (in the Homebrew install and the macOS release download); after asking, it is copied to `~/Applications/cc-moss.app` and started, or updated where it is if you put it in `/Applications` yourself. With a copy in both, the one in `~/Applications` stays and the other is quit and moved to the Trash (never deleted), so the menu bar doesn't show two cc-moss icons; `doctor` points it out too. It has to live in an Applications folder for macOS to deliver its notifications; a copy of the same or a newer version, or a development build, is left alone, and so is everything under sudo (see [The menubar app](#the-menubar-app)) |
| `aliases` | Optional (`--with aliases`): `ll`, `lla`, `psg`, `gl`, plus `lg`/`lt` (eza), `catp`/`catn` (bat), `ff` (fd) and `psp` (procs) when those are installed. `ls`, `cat`, `grep` and `cd` keep their usual behaviour |

Leave a part out with `--skip <part>`. Shell additions live in clearly marked `# >>> cc-moss: … >>>` blocks, and each
changed file gets a timestamped backup with the same permissions. Missing tools are listed with the command that
installs them and run only if you agree: Homebrew on macOS; apt on Debian and Ubuntu, plus starship's official
installer (downloaded over HTTPS, then run) into `~/.local/bin`. Elsewhere cc-moss names the tools and leaves
installing them to you.

<details>
<summary>What the tmux config changes</summary>

The prefix stays `Ctrl-b`. On top of tmux's defaults it turns on the mouse, vi keys in copy mode, a 50k-line history,
windows numbered from 1, and a status bar. Keys it binds after the prefix: `t` opens the picker (instead of the clock),
`r` reloads the config, `|` and `-` split, `c` opens a window in the current folder, `h` `j` `k` `l` move between panes
(so `l` no longer jumps to the last window) and `H` `J` `K` `L` resize them. Put your own `bind` lines below the
cc-moss block in `~/.tmux.conf` to take any of them back.

</details>

Only want session tracking? `cc-moss setup` (or `cc-moss setup --agent claude|agy|all`) installs just the hooks, built-in toolkit skill, and `t` (pass `--no-skills` to skip skills, or `--skills-only` to sync skills alone).

### Updating

```sh
cc-moss update                   # checks for a new version, shows what is new, and asks before updating
```

It updates the way you installed: `brew upgrade` for Homebrew, `cargo install` for a source build, and for a release
download it fetches the new binary, checks it against the published SHA-256 and swaps it in. On macOS the menubar app in
`~/Applications` moves to the same version; if it was running, it quits first and opens again afterwards (a source
build has no app, so cc-moss tells you it stays on the old one). The app is never moved to an older version, a
development build is left alone, and under sudo the app is not touched at all. Homebrew users can also run `brew upgrade cc-moss` for
the CLI, then `cc-moss install` to bring the app along. Once a day the picker and `doctor` also look for a new version and mention it; see
[Privacy](#privacy) for what that sends and how to turn it off.

### Uninstall

```sh
cc-moss install --uninstall      # removes the hooks, every cc-moss block and the files it created; asks first
brew uninstall cc-moss           # or delete the binary; do this second, so the hooks are gone first
rm -rf ~/.local/state/cc-moss    # optional: the registry and its log
```

On macOS, `cc-moss install --uninstall` also quits and deletes the app (in `~/Applications` or `/Applications`; only cc-moss's own app)
and the `~/Library/LaunchAgents/io.github.larrykoo711.cc-moss.login.plist` it writes for "Open at Login". It asks
about this separately; answer no to keep the app.

## Usage

```sh
t                                    # open the picker (same as plain `cc-moss`)
t api                                # open it already searching for "api"
cc-moss new api-gateway              # create independently; use api-gateway-2 if the name is taken
cc-moss new -C ~/code/acme --model opus   # pick the folder; Claude Code's own flags go straight through
cc-moss note api-gateway --state "Waiting for the staging config"
cc-moss ls                           # interrupted sessions first, then running ones
cc-moss restore                      # after a crash: bring everything back
```

**When rows share a name or conversation**, use the full `id` from `cc-moss ls --all --json` to select one, for example `cc-moss archive <full-record-id>`. This is not the conversation's `session_id`, and record ids cannot be shortened. Ambiguity messages list record ids when conversation ids cannot distinguish the rows. If a record id is also another session's name, the command refuses to guess; use a unique tmux name instead. The app checks `capabilities.record_target=1` before targeting a record and asks for an update if the CLI lacks it. Once both copies have stopped, recency alone does not automatically close either one: their working folders or settings sources may differ.

In the picker:

| Mark | Meaning |
|:---:|---|
| ⣤ | Claude is working (dots run along a figure eight) |
| ● | Waiting for you |
| ↺ | Interrupted: press Enter to restore it |
| ○ | A plain tmux session, without Claude Code |

<table>
  <tr>
    <td width="50%"><img src="assets/picker-restore.svg" alt="An interrupted session in the picker"></td>
    <td width="50%"><img src="assets/picker-menu.svg" alt="The session menu"></td>
  </tr>
  <tr>
    <td align="center"><sub>Interrupted sessions keep their note and last message</sub></td>
    <td align="center"><sub>→ opens the menu: open, write a note, end the session</sub></td>
  </tr>
</table>

### Creating versus continuing a session

`cc-moss new`, ordinary `jarvis` and the app's New action always create an independent session. Occupied names receive an available suffix such as `project-2` or `project-3`; existing running, interrupted and empty sessions are never opened, renamed, stopped, resumed or closed. Only a confirmed tmux duplicate-name response tries another number, with at most 32 collision attempts. A timeout or lost response returns `unconfirmed` and keeps the request's UUID; it must not automatically create another session. Explicit `attach`, `restore` and native `--resume/--continue` keep their separate meanings.

`new --detach --json` returns `schema=1`, `result=starting|unconfirmed`, a full `session_id`, the allocated `name` and canonical `cwd`. `slot_id` is null without registration evidence; `tmux` contains session/pane/socket identity only when creation is confirmed. `starting` does not claim a SessionStart hook or model request succeeded. `unconfirmed` exits 0 only to acknowledge handling the request; startup is unknown. Track the same UUID read-only, without automatic creation retries, attachment or name fallback. Definite failures exit nonzero. The app first checks `capabilities.new_receipt=1` in `ls --json`; without it, it asks for a CLI update rather than trying `new --json` against an older binary and falling back. It follows the returned UUID and precise tmux identity, not another session matching the original requested name.

In the supplied zsh integration, `claude` remains native: no tmux wrapper, added permission flags or changes to stdin, TTY or exit status. Session launches first pass the shared working-directory guard. Exact help/version and other non-session commands do not need that guard; background attach/respawn, interactive agents and unknown argument structures with unverifiable target directories are refused. Ordinary `jarvis --model …` and the compatible `jarvis -n NAME` form still create fresh sessions. Print/resume/continue keep the native route and check the actual PWD. `-C` belongs to `jarvis`/`cc-moss new`; the wrapper does not invent directory-changing semantics for native Claude.

Existing aliases and functions are not silently replaced. `CC_MOSS_LAUNCH_CLI` can pin an absolute executable path to a verified CLI; an invalid pin refuses rather than silently falling back to PATH. Without a pin, the integration uses cc-moss on PATH. `command claude`, absolute binary paths and IDE launches can bypass shell functions; this is not an OS execution sandbox. Native Claude's permission mode is unchanged. Managed new sessions retain their existing bypass default and `--safe` option, neither of which bypasses cwd policy.

### Working-directory protection

Managed new sessions, recovery, restart, adoption and the resident Moss share one working-directory policy. It runs before queuing, claiming or stopping the old process, and checks again before launch. The filesystem root, the trusted OS account's home and target HOME themselves, explicit system trees and user configuration/credential trees cannot be session working directories. `~/Documents`, `~/Desktop` and `~/Downloads` themselves remain allowed, along with ordinary project folders. A settings directory is not a working directory: `~/.claude` remains valid for reading configuration, but not for starting work. A project's own `.claude` subdirectory does not make its parent project forbidden. The actual cc-moss configuration file's parent is also a protected configuration tree, including custom `CC_MOSS_CONFIG` / `XDG_CONFIG_HOME` locations, even when the file is empty or not yet created. Symlinks to a configuration file or parent protect both the original and resolved locations. Keep configuration in a dedicated folder rather than sharing its parent with project workspaces. Recovery and adoption explicitly bind HOME to the validated working-directory context rather than inheriting another HOME from an existing tmux server. Recovery's separate configuration-source check must agree on that same HOME.

Protected system trees include system executables, libraries and shared resources, `/etc`, device/kernel trees, and `/var/db`, `/var/root`, `/var/run` and `/var/log`. On macOS they also include `/System`, `/Library`, `/Applications` and `/opt/homebrew`. Only specific system subtrees under `/usr/local` are protected; `/usr/local/projects`, `/opt/projects`, mounted projects and dedicated temporary workspaces are not blanket-blocked. Both the original and canonical paths are checked, including symlinks and macOS Data-volume aliases.

`cc-moss check-directory --json -- /project/path ...` is a read-only batch query for up to 64 paths, returning `ok/canonical/reason/message/source_resolved`. Without `--json`, exactly one path is accepted: success is silent with exit 0, refusal goes to stderr with a nonzero exit, and stdin is not consumed. `ls --json` advertises `capabilities.working_directory=1` and adds `working_directory` to session records. A legacy Unknown source may pass the basic directory check with `source_resolved=false`; that is not configuration-source authorization. With no safe candidate, the app requires a choice rather than falling back to HOME.

`ls --json` advertises `capabilities.exact_restore=1` when the CLI can restore by slot and full session UUID: the picker and the app restore only when both still match the current record, so a changed generation, a mismatch, or another session whose display name happens to be that UUID never restores a different session. Without this capability the app asks for a CLI update instead of falling back to restoring by name. Plain `cc-moss restore <name>` keeps its name resolution rules.

Directory reasons are `cwd_forbidden`, `cwd_missing`, `cwd_not_directory`, `cwd_unreadable`, `cwd_unavailable`, `cwd_invalid` and `cwd_changed`. Older CLIs used `missing_dir`; new CLIs use `cwd_missing` and do not describe permission errors as missing folders. Batch checks share a 200ms budget and at most 64 distinct probes; an independent launch check or recheck has a 2-second budget. At most two cwd workers are alive per process, and a timeout does not wait for or replace blocked workers without limit. Invalid history is not silently relocated, automatically retried or terminated. Attaching to an existing session remains available for inspection. This gate is not an OS sandbox: direct binary execution, IDEs and third-party exec paths can bypass shell wrappers.

### Commands

| Command | What it does |
|---|---|
| `cc-moss` / `cc-moss pick [QUERY]` | Pick a session, an interrupted session or a folder |
| `cc-moss new [NAME] [-C DIR] [-a\|--agent claude\|agy] [--backend tmux\|rex] [--detach [--json]] [--yes] [--safe] [-- ARGS]` | Always create independently, numbering occupied names; never open or resume the old session. `--agent` picks Claude Code or Antigravity (defaults to `sessions.default_agent`); `--backend` overrides the multiplexer for this session (defaults to `[multiplexer] backend`, i.e. `tmux`; `rex` is experimental opt-in). `--yes` is accepted only for compatibility. Bypass by default; `--safe` uses normal mode this time (see [Permissions for new sessions](#permissions-for-new-sessions)) |
| `cc-moss ls [--all] [--archived] [--json]` | List sessions (`--archived`: only archived ones; `--json` for scripts, including `activity`, `active_tasks`, and `backend`; may still change before 1.0) |
| `cc-moss events [--json] [--since SEQ] [--limit N] [--follow] [--slot TARGET]` | What just happened to your sessions, in order (for apps and scripts); add `--follow` for zero-polling native `kqueue`/`inotify` live streaming (line-delimited NDJSON with `--json`) and `--slot` to filter to one session |
| `cc-moss wait TARGET [--until idle\|stopped\|attention\|any] [--timeout 30s] [--json]` | Block until a session reaches the requested state (`idle` by default); checks after arming the watcher to prevent races; exits `0` on match, `124` on timeout, and `1` on invalid arguments, missing slot, interrupt signal, or refused worker context (see [Agent orchestration and built-in skills](#agent-orchestration-and-built-in-skills)) |
| `cc-moss whoami [--json]` | Read-only identification of the current managed session (`env` → terminal pane/block → ancestor PID; exits `0` with `managed: false` outside managed sessions) |
| `cc-moss skill status\|setup\|show\|remove [--agent all\|claude\|agy] [--dry-run] [--yes] [--json]` | Manage the bundled global `cc-moss-toolkit` skill (five-state truth model and zero-drift manual; distinct from `cc-moss moss skill` for Moss's own self-evolving skills) |
| `cc-moss restore [NAMES] [--dry-run] [--yes [--json]]` | Bring interrupted sessions back under `[restore]` zero-trust rules (`--json` reports each one, failures with a stable reason code: `empty`, `cwd_missing`, `restore_dir_denied`, other `cwd_*` codes, `exited_at_once`, `tmux_failed`, `already_running`) |
| `cc-moss attach NAME` | Jump to a session's multiplexer target (tmux session, or experimental Rex block) |
| `cc-moss note NAME [TEXT] [--goal G] [--state S] [--clear]` | Show or set a session's notes (an empty value clears just that one; put text starting with `-` after `--`) |
| `cc-moss ask list [--json]` / `ask answer ID (--choice LABEL… \| --text TEXT… \| --allow \| --deny [--message WHY]) [--json]` / `ask take --name NAME` | See and answer the questions sessions are waiting on (see [Answering a session's questions from elsewhere](#answering-a-sessions-questions-from-elsewhere)) |
| `cc-moss send NAME -- TEXT` | Type a message into a running session, as if you typed it in its terminal; several lines arrive whole |
| `cc-moss find WORDS… [--limit N] [--json]` | Find sessions by what was said in them; see [Find sessions by what was said](#find-sessions-by-what-was-said) |
| `cc-moss suggest NAME [--json]` | The next prompt Claude Code suggests in a session's input (the dim text); nothing while the session is busy or has no suggestion (`--json` prints `{"schema":1,"suggestion":…}`, `null` when there's none) |
| `cc-moss adopt NAME [--dry-run] [--json]` | Move a session running outside tmux into tmux, conversation and all (see [Moving a session into tmux](#moving-a-session-into-tmux)) |
| `cc-moss end NAMES [--archive] [--json]` | Cleanly stop running sessions (`closed-by-user` recorded before teardown, avoiding false "session stopped" alerts and orphan children; add `--archive` to archive immediately) |
| `cc-moss close NAMES` | Stop offering already-interrupted sessions for restore (refuses running sessions) |
| `cc-moss archive NAMES [--end] [--json]` / `unarchive NAMES [--json]` | Archive sessions, or bring them back (see [Archive](#archive)) |
| `cc-moss restart NAMES [--now] [--yes] [--json]` / `restart --stale` | Restart sessions in their own pane after switching API providers (see [Switching API providers](#switching-api-providers)) |
| `cc-moss install [--with aliases] [--skip PART] [--replace-starship] [--uninstall] [--dry-run [--json]] [--yes]` | Set up (or remove) hooks, built-in skills, tmux, starship and shell blocks, and the tools they need (`--dry-run --json` lists each part as `ready`, `changes`, `skipped` or `unsupported`, changing nothing) |
| `cc-moss alias ls [--json]` / `alias add NAME COMMAND…` / `alias rm NAME` | Manage aliases (see [Aliases](#aliases)) |
| `cc-moss config get KEY [--json]` / `config set KEY VALUE [--json]` | Read or change a setting: `ui.language` (`auto`, `zh`, `en`), `claude.permission_mode` / `agy.permission_mode` (`bypass`, `default`), `sessions.default_agent` / `moss.backend` (`claude`, `agy`), `moss.mode` (`steward`, `host`), `sessions.archive_after_days` (`0`–`3650`), `ask.enabled` / `moss.*` booleans, `multiplexer.backend` (`tmux`, `rex`), and all `restore.*`, `slack.*`, `host.*`, and `web.*` keys; `update.check` is read-only (edit `config.toml` to change it). `set` changes just that line and keeps comments and everything else (see [Configuration](#configuration)) |
| `cc-moss daemon status [--json]` / `daemon start` / `daemon stop` | The daemon that stays in the background: its status, start it, stop it (macOS; see [The daemon](#the-daemon)) |
| `cc-moss host check [--json]` / `host tune [--print]` | Read-only always-on Host Mac readiness audit (power, keep-awake, LaunchAgent, FileVault, TCC, agents) and prints the recommended `pmset` command (never runs `sudo`) |
| `cc-moss moss status [--json]` / `moss start` / `moss stop` / `moss restart` / `moss attach` / `moss inspect SESSION [--lines N] [--json]` / `moss say [--json] -- TEXT` / `moss chat [--limit N] [--json]` / `moss progress [--status TEXT] [--say TEXT] [--channel ID] [--thread TS] [--json]` / `moss brain …` | Moss's switch, restart, read-only diagnostics, chat, Slack turn progress, and brain commands (macOS; see [Moss](#moss), [Moss's brain](#mosss-brain), and [Long-running turns and stall recovery](#long-running-turns-and-stall-recovery)) |
| `cc-moss moss web [--print-url] [--rotate-token] [--port PORT] [--serve]` / `moss todo list\|add\|move\|edit\|done\|rm …` | Open or serve the embedded loopback Web Console (`127.0.0.1`), and manage the 4-column Todos Kanban board (see [Embedded localhost Web Console and Todos Kanban](#embedded-localhost-web-console-and-todos-kanban)) |
| `cc-moss moss cron list\|add\|remove\|enable\|disable\|run …` / `moss patrol status [--json]` / `moss skill propose\|patch\|list\|show\|approve\|reject\|rollback …` / `moss grant list\|revoke …` | Scheduled isolated Cron jobs, 0-Token background patrol status, Owner skill proposals/approvals/rollbacks, and ephemeral per-session capability grants |
| `cc-moss slack status [--json]` / `slack manifest` / `slack connect --stdin-json` / `slack disconnect` / `slack test [--json]` | Direct local Slack Socket Mode bridge: print manifest, manage Keychain credentials, check and test connectivity (macOS; see [Slack local bridge](#slack-local-bridge)) |
| `cc-moss doctor [--fix]` / `doctor --sessions --json` / `doctor --json` | Check every piece and say how to fix what is off (`--fix` relinks broken aliases); `--json` includes read-only `"sandbox"`, five-state `"toolkit_skill"`, and `"multiplexer"` status; `--sessions --json` lists the facts about each session that Moss's checkup reads (see [Checkup](#checkup)) |
| `cc-moss update [--check] [--yes]` | Look for a new version and install it (`--check` only looks) |
| `cc-moss setup [--agent all\|claude\|agy] [--skills-only\|--no-skills] [--uninstall] [--dry-run] [--yes]` | Install or remove hooks, built-in toolkit skill, and the `t` alias for the chosen agent (`all` by default) |

`NAME` can be the session name, the tmux session name or the start of the session id.

### Multi-agent sessions (Claude Code and Antigravity)

cc-moss looks after both **Claude Code (`claude`)** and **Google Antigravity (`agy`)** sessions side by side. They share one session list, status indicators, notes, archive, and restore workflow, with distinct brand icons in the picker and menubar panel.

```sh
cc-moss setup --agent all             # install hooks for both Claude Code and agy (default)
cc-moss setup --agent agy             # install or update agy hooks only
cc-moss new login-page --agent agy    # start a new Antigravity session (short flag: -a agy)
cc-moss config set sessions.default_agent agy   # make Antigravity the default for new sessions
```

- **Default agent.** When `--agent` is omitted, `cc-moss new` and the panel's New Session action use `[sessions] default_agent` (`claude` by default). You can also switch it under Settings › General › New sessions › Default agent.
- **Antigravity hooks.** `cc-moss setup` manages only the top-level `"cc-moss"` entry (six hooks: `SessionStart`, `PreInvocation`, `PostInvocation`, `PreToolUse`, `PostToolUse`, `Stop`) in `~/.gemini/config/hooks.json` (or `$GEMINI_CONFIG_DIR/config/hooks.json`), preserving every other entry and its key order. To honor `agy`'s hook contract, the `PreToolUse` observation hook writes strictly 0 bytes on passthrough, never bypassing or blocking permission rules.
- **Restore and permissions.** `agy` sessions resume with `agy --conversation <id>`. New `agy` sessions have their own `[agy] permission_mode` (`bypass` or `default`, controlling `--dangerously-skip-permissions`) and `[agy] default_args`. `cc-moss new --agent agy` refuses `--conversation`/`--resume`; use `cc-moss restore` or `agy --conversation` directly to resume an existing conversation.

#### agy quota, model fallback and switching accounts

- **Quota tap**: `cc-moss setup` (or `cc-moss agy statusline install`) points agy's `statusLine.command` at `cc-moss agy statusline-tap`. The previous command is kept in `~/.local/state/cc-moss/agy/statusline-chain.json` and the tap still shows its output (2-second limit; errors stay silent and it always exits 0). A `settings.json.cc-moss-bak-<timestamp>` backup is left next to `settings.json` first; `cc-moss agy statusline uninstall` puts the previous command back. The tap only records what agy itself hands the statusline (quota, plan, model, account) in private `0600` files on this Mac; it calls no private agy API and never touches sign-in credentials.
- **See quota**: `cc-moss agy quota [--json] [--refresh]` lists each account's Gemini and Claude 5-hour and weekly quota, reset times, sessions, and sessions still on an old account (emails are always masked). `--refresh` starts agy briefly in the background to read the quota, then quits it; it never sends a prompt. The signed-in account comes from the newest `applyAuthResult` line in agy's logs.
- **Automatic fallback** (`[agy] auto_model_failover = true`, on by default): when a session's model runs out, an idle session is first restarted onto a newer signed-in account that still has Gemini quota (the conversation carries over); only when there is none does it switch to `Claude Opus 5.5` for a while (Claude quota is small, and you are told), switching back once the original quota resets (`[agy] auto_switch_back = true`). When both run out, work stops being sent to that account's sessions. Busy sessions are handled once idle.
- **Switch a model by hand**: `cc-moss model set <session> "<model>"` works on idle agy sessions with an empty input box; a manual switch clears the fallback record so it is not switched back.
- **Switching accounts**: after you sign in to a new account in a terminal, new agy processes use it while running sessions stay on the old one. cc-moss asks you once; `cc-moss agy migrate` shows the plan and `--yes` restarts idle sessions one at a time (Moss last). Sessions holding in-memory scheduled tasks need your explicit go-ahead with `--include-cron`; after the restart they are asked to re-create those tasks exactly as before.

### Permissions for new sessions

New sessions from `cc-moss new` and the app start in bypass mode (with `--dangerously-skip-permissions`): Claude
doesn't stop to ask for permission, it just gets on with it. Your deny rules and Claude Code's own protection of
sensitive paths still apply. Sessions already running, and sessions you bring back, keep the flags they started with.

For normal mode, where Claude asks before each step:

- Just this once: `cc-moss new NAME --safe`. This session skips bypass, including any your config's `default_args`
  adds (`--dangerously-skip-permissions`, `--permission-mode`); the config itself stays as it is
- From now on: `cc-moss config set claude.permission_mode default`, or turn off "Let it work on its own" in the app's
  Settings › General › New sessions. Set it to `bypass` to switch back

If `default_args` or the command line already has `--dangerously-skip-permissions` or `--permission-mode`, cc-moss
doesn't add another. If `~/.claude/settings.json` or settings from your administrator (on macOS,
`/Library/Application Support/ClaudeCode/managed-settings.json`) set `permissions.disableBypassPermissionsMode` to
`"disable"`, new sessions start in normal mode and `cc-moss doctor` tells you why.

The first time Claude Code runs in bypass mode it shows a warning. In a tmux pane in the background nobody sees it, and
the session just waits. So if you haven't set `skipDangerousModePermissionPrompt` in `~/.claude/settings.json`,
`cc-moss install` sets it to `true` and notes in `~/.local/state/cc-moss/claude-settings-owned.json` that cc-moss
wrote it. If you set it yourself, `true` or `false`, it's left alone; `cc-moss install --uninstall` takes out only
what cc-moss wrote.

### Session names

cc-moss names a session's tmux session after the session's own name (the one you gave `cc-moss new`, or set with
`/rename` in Claude Code), keeping Chinese, capitals and emoji as they are. Only characters tmux and the shell can't
take become `-`: white space, `.`, `:` and `` ' " $ ` \ ! # ; & | < > ( ) { } [ ] * ? ~ ^ , = / ``. Runs of `-`
become one, and the name stops at 40 characters. With `[naming] host_prefix` on (the default), `<host>_` goes in
front. So "api review v1.2" is `<host>_api-review-v1-2` in tmux.

A session that starts with a name another open session (not closed, not archived) already has, such as one Claude
Code forks in the background with the original's name, is recorded as `name-2`, `name-3`, as `cc-moss new` does, and
keeps that number when the original name turns up in its conversation again. The original keeps its name. A
background session gives way: if a session you work in takes its name later, the background one gets the number. A
name you give with `/rename` is always taken as you typed it; if it's taken, cc-moss reminds you to pick another.

Terminal tabs show the session's own name, not the tmux name: cc-moss's tmux config turns on `set-titles` and takes
the title from the tmux option `@cc-moss-name` (cc-moss sets it when it starts, restores or renames a session), or
the tmux session name when there's none. Coming from an older version, run `cc-moss install` once for the new tmux
config.

Each cc-moss tmux session also carries the session option `@managed-by cc-moss` (set when cc-moss starts or restores
it; sessions already running from before an upgrade get it the next time sessions are listed). It tells other tools on
the same tmux server that cc-moss manages the session: [ta](https://github.com/larrykoo711/tmux-haha), for one, then
only goes to it and never renames or closes it. The option is set on the session only, never globally.

A `/rename` inside a session fires no hook, so whenever cc-moss lists sessions (`cc-moss ls`, the picker, the panel
refreshing) it reads the latest `/rename` from the session's log, and the name and tmux name follow. Idle sessions
included.

### Moving a session into tmux

A session you started with plain `claude` in some other terminal isn't in tmux: cc-moss can see it, but can't type
into it for you, and if it drops, bringing it back is the only way. `cc-moss adopt` moves it into tmux:

```sh
cc-moss adopt NAME --dry-run   # see what it would do; changes nothing
cc-moss adopt NAME             # end its process in the old terminal and carry on in tmux, same conversation
```

- If the session has no name of its own yet (just an id), cc-moss first records its folder's name for it (with `-2`,
  `-3` when taken), and refreshes its last message and activity time from the session's log.
- It then asks the old process to quit (waiting up to 10 seconds) and resumes the session in tmux the way restore
  does. The old terminal window stays open, with Claude no longer in it.
- Only idle sessions move: one that's working or asking you something is refused until the turn is done. So are
  sessions already in tmux or hosted in Rex, ones that aren't running (use `restore`), Moss, and any where cc-moss can't be sure which
  process is the session. If the process doesn't quit within 10 seconds, the session stays where it is and you're
  told to quit it in its own terminal and try again.
- `--json` prints one line with `result` set to `moved`, `would-move`, `refused` or `failed`, and a `reason` when
  refused (`busy`, `in-tmux`, `in-rex`, `not-running`, `not-its-process`, `moss`, `background`; `in-rex` means the session is already running in Rex and won't be moved into tmux). Every move is noted in `audit.jsonl` in the
  state directory.

In the panel, a session outside tmux has a Move into tmux button at the end of its row (Tidy up and move into tmux
when it has no name yet). It says what will happen first and acts only once you confirm.

### Claude Code background sessions

Since Claude Code 2.1.314, a session you `/resume` from inside another session, or send off with `claude agents`, is
run by Claude Code's own background process: it isn't in any terminal and keeps working when you close one. cc-moss
records these as usual:

- It's listed as a running session, with `"background": true` in `ls --json`. `cc-moss attach NAME` (Open in the panel)
  opens it with `claude attach`.
- It isn't in a terminal, so nothing can type into it for you: `send`, the panel's reply line and Rename ask you to open
  it first. It has no Move into tmux either, and `adopt` refuses it with `background`: closing a terminal can't stop it.
- When you `/resume` inside a session, Claude Code first moves that session to the background and the window shows the
  one you picked. cc-moss follows: the background process takes over the moved session, on the same row. Once the
  background lets it go, one that never said a word is over, and any other shows as stopped, ready to bring back.
- While any Claude Code process runs a conversation (in a terminal or in the background), `restore` won't start a
  second copy, even before cc-moss has heard of it.

### Archive

Sessions you no longer use get put away, so the list keeps only what you're working on:

- Sessions that ended and saw no activity for 30 days are archived when the daemon tidies up each day. Change the
  number with `cc-moss config set sessions.archive_after_days DAYS`; `0` turns it off. A running session is never
  archived, however old.
- By hand: `cc-moss archive NAMES`; for a session that's running but idle, add `--end` to end it first (a busy one is left alone). In the app it's Archive in the "⋯" menu, or End and Archive for an idle session, which asks first. `cc-moss unarchive NAMES` brings them back. Picking an archived
  session back up with `claude --resume` puts it back in the list by itself.
- `cc-moss ls` leaves archived sessions out and `ls --archived` lists only them; `ls --json` lists both, each with
  `archived_at`. The picker shows archived sessions only when you search, in their own "Archived" group.
- To delete them for good, click Clean Up or Clean Up All under Archived in the app, or just ask Moss. Moss lists
  what it would delete and asks first; nothing goes until you click yes. The records leave cc-moss and the
  conversation files go to the Trash, not straight to oblivion, so a mistake can be undone. Only archived sessions
  are ever deleted, and only their own conversation files inside Claude Code's folder are moved; files elsewhere stay.
  Moss asks before archiving a single session too, and Clean Up All leaves out what Moss archived in the last day;
  the yes button names what goes.

### Switching API providers

After switching channels with a tool such as cc-switch, Claude Code may pick up a changed address or key while it runs. That does not mean the model selected in an older conversation works on the new channel. Retrying a “model not found” error does not select another model. Choose one with `/model`, or explicitly apply the current channel's model:

```sh
cc-moss restart NAME                          # ordinary restart: resume without forcing a model
cc-moss restart --provider-default NAME       # apply the channel model and restart in the same pane
cc-moss restart --provider-default --stale     # apply to sessions already marked for restart
cc-moss restart --cancel NAME                 # cancel a restart that has not started
cc-moss restore --provider-default --yes NAME # interrupted session: restore with the channel model
```

- An ordinary restart and applying a channel are separate actions. An ordinary restart removes the old launch `--model` and lets Claude Code resume the conversation selection. The latest response model is not treated as the current selection; a manual choice that has not produced a response cannot be confirmed. `--provider-default` instead replaces all old model arguments with one explicit `--model`; merely removing the old argument is not enough.
- The target comes from settings' `env.ANTHROPIC_MODEL`, then top-level `model`, then `env.ANTHROPIC_DEFAULT_MODEL`. A selected `opus`, `sonnet`, `haiku` or `fable` is resolved through the channel's matching family mapping. With no explicit choice, Claude Code's `default` is used. Resume paths for an explicit model, fixed model, top-level model, `default` and the `opus` mapping were tested on Claude Code 2.1.306 with temporary settings and a local fake API. Parsing of other family mappings and `ANTHROPIC_DEFAULT_MODEL` is covered by unit tests. Neither is a production-channel availability guarantee.
- The conversation ID, pane and tmux session name stay the same. Your previous task is never sent again. `restore`, `adopt` and `restart` preserve the original configuration source: an unset `CLAUDE_CONFIG_DIR` is explicitly removed on resume; an explicitly set directory stays explicit, even when it is the absolute path to `~/.claude`. These forms can read different global MCP configuration and are not interchangeable. `--provider-default` changes only the model, not that source.
- An older record without a known source returns `config_source_unknown`, not a tmux error. Choose a source for this restore only: `cc-moss restore --config-source default --yes NAME` removes `CLAUDE_CONFIG_DIR`, or `cc-moss restore --config-dir /absolute/config/directory --yes NAME` uses an existing directory. These options are mutually exclusive, require exactly one unambiguous target, and cannot be combined with `--provider-default`. `--yes` alone never selects a source. The default source and an explicit directory may read different global MCP JSON, even when their settings paths look identical. A previous settings path is only a hint, never an automatic selection. The choice affects this launch only: it does not rewrite the old record or global settings; the normal start event records the actual source. The panel also passes `--require-unknown-config`: if the source becomes known while choosing, recovery returns `config_source_changed` without launching and asks for a fresh confirmation. This flag requires an explicit source option. The restore claim atomically compares the source snapshot; a change is not automatically retried.
- A healthy, known source is reused directly without asking you to choose again. For interrupted sessions, `ls --json` includes `restore_source: {kind, status, display_path, default_path, revision, issue}`. `kind` is `unset/explicit/unknown`; `status` is `ready/needs_location/blocked`. `display_path` is the recorded configuration directory, or null for Unknown. `default_path` is only the current default proposal (`.claude` under the target HOME), not a global MCP JSON file or proof of the old source. Restore explicitly sets the validated target HOME so the displayed path matches the launch.
- Restore checks directories and any existing `settings.json` again before launching. A missing explicit directory, a non-directory, or an unreadable source returns `config_directory_missing`, `config_not_directory`, or `config_source_unreadable`. A settings file that is not a valid JSON object returns `config_settings_invalid`. No settings file is valid; a default configuration directory that has not been created is also allowed, but HOME must be accessible. Validation streams JSON syntax without retaining settings values, reading credential files, or probing MCP over the network. An MCP connection error is not a broken configuration path. The panel offers a different location only when needed; an Unknown record requires the explicit “Bring back with current settings” action before the default source is authorized.
- To replace an unavailable known source, the panel passes `restore_source.revision` as `--expected-source-revision` alongside the explicit source option. The revision binds the original source, slot/session and local metadata, never configuration contents. A changed plan returns `config_source_changed` without launching under an old confirmation. If `--require-unknown-config` is also present, both conditions must hold. The database claim still compares the original source snapshot. Files may change after checking and cause a real launch failure; cc-moss does not silently switch sources or retry.
- Health checks are bounded: one listing shares a 200ms budget; one restore preflight shares a 2-second budget. Each planner probes at most 64 distinct sources, with at most two probe workers alive in a process. All filesystem operations run in those workers; a timeout neither waits for a blocked worker to exit nor spawns unlimited replacements. `settings.json` is limited to 1MiB, with one extra byte read to detect growth. A timeout, size limit or unavailable probe returns `config_source_unavailable` (`blocked`, null paths and an empty revision). This means unconfirmed, not a broken path; it never triggers an automatic launch, source switch or retry.
- Records with unreplayable configuration arguments such as `--mcp-config`, `--strict-mcp-config`, `--settings` or `--setting-sources` still return `config_source_unsupported`; choosing a source cannot bypass this refusal. An invalid directory returns `invalid_config_source`, other preflight failures return `resume_preflight_failed`, and actual tmux launch failures remain `tmux_failed`. `adopt` and `restart` gain no source override and refuse before stopping the original process. Only unreplayable argument names are recorded, never inline JSON or credentials. Such sessions need a manual start or resume with the intended source and arguments in the original terminal. cc-moss does not infer sources from settings paths, automatically migrate old records, or copy or merge configuration.
- If project or local settings override the provider or model, or known custom `--settings` arguments cannot be replayed faithfully, applying the channel is refused before the old process is stopped. Unrelated project settings do not block it. Invalid or unreadable settings and unsafe model or path characters are also rejected before stopping anything.
- Busy sessions are queued, not interrupted. Settings are read again when the turn ends, so another channel switch while waiting uses the latest target. The last explicit queued action wins. `--cancel` only removes work that has not started; it does not stop a process, and an in-progress restart cannot be cancelled. Only `--now` interrupts a turn and loses its current reply; a terminal asks first, and `--yes` skips that question.
- Queuing does not necessarily mean the session is busy. A `queued` result with `reason=busy` waits for the turn to finish; `reason=in-progress` means another recovery operation owns the session. Older results without a reason are simply “Queued.” `restart_queued` includes only pending work, not an operation already executing. Cancelling with nothing pending returns the idempotent `cancelled` result with `reason=not-queued`, explicitly saying there is no queued operation rather than claiming one was removed.
- `--json` reports `queued`, `starting`, `restarted`, `cancelled` or `refused` (with a `reason`). `starting` means the launch command was submitted but no new session-start event has been confirmed. `restarted` confirms that event, not a successful model API request. No hidden production probe or automatic fallback-model request is sent.
- Each session in `ls --json` may include `provider_model: {model, source, revision, uncertain}`. Sources are `env`, `settings`, `alias`, `default` and `unknown`. `uncertain` means the session's applied state is unknown, not that the displayed target is unusable. `revision` uses only the safe model plan, provider host and configuration key names, never credential values. Existing `provider_restart` and `restart_queued` fields remain compatible.
- An exit timeout (`quit-timeout`), failed exit signal (`signal-failed`) or unverified process state (`process-unknown`) ends that queued operation immediately, without automatic retries. Other queued failures stop after three attempts, with a `restart-failed` event. Without a new start confirmation it remains “starting”; submitting a command alone is not a successful recovery. Running sessions outside tmux need `adopt` first. Moss keeps its separate, managed lifecycle.
- A configuration-difference notice is a clue, not proof of the actual request model or API compatibility. The panel, `doctor` and logs never show or record token or key values. Moss still obtains its key through the existing `cc-moss moss provider-key` path, not a settings file it can read.

### Nested terminals and rebuilding a pane

Ordinary restart supports nested interactive shells on the same terminal. It checks pane ancestry and that Claude is the foreground job, then waits for the original shell to regain the foreground before entering the resume command. Unverifiable terminals, background jobs and unknown wrappers are refused rather than sent blind input.

Some terminal integrations forward input through another PTY. An ordinary restart returns `refused/pty-proxy` and **does not rebuild automatically**, even with ordinary `--yes`. The panel asks for separate confirmation: rebuilding ends the pane's terminal integration and other tasks, while keeping the conversation history. Rebuilding is allowed only when idle. If busy, wait for the turn to finish and confirm again; this authorization is never queued.

From the CLI, first run `restart --json NAME` to get the complete `rebuild_identity` in the refusal. After reviewing the impact, pass that object back unchanged:

```sh
cc-moss restart --rebuild-pane --yes --rebuild-identity '<complete returned JSON object>' --json -- NAME
```

Rebuilding also waits until the original Claude process is confirmed stopped. Ending its outer terminal integration alone is not enough to launch another copy. If exit times out, signalling fails or process state is unknown, the pane is kept and the automatic operation ends. Open the original session to handle its exit; cc-moss neither force-kills it nor suggests typing another resume command into a still-running session. After exit it checks the original pane, session, window and tmux-server identities again. Any mismatch stops the operation rather than rewriting the record to fit.

Only one session is accepted. Add `--provider-default` explicitly to apply the channel model as well; otherwise no model override is imposed. The credential-free identity binds the conversation, Claude PID and start time, tmux socket, pane and pane-root process identity. A change before execution returns `confirmation-stale` and requires fresh confirmation. Rebuilding resumes the same conversation in the original pane without resending your task. `starting` and `restarted` retain their ordinary-restart meanings.

### Answering a session's questions from elsewhere

When a session asks you a multiple-choice question (Claude's AskUserQuestion or Antigravity's `ask_question`), or a `--safe` session wants your OK
for something, cc-moss writes the whole question down so it can be answered from somewhere else: the menubar app's
panel, Mo, the command line, or [Slack](#native-slack-approvals-block-kit). Whoever answers first wins. The dialog in the terminal stays up the
whole time, so you can still answer there.

```sh
cc-moss ask take --name me          # tell sessions you're around: questions in the next 90 seconds wait for you
cc-moss ask list                    # see which sessions are waiting on an answer
cc-moss ask answer 1a2b --choice B  # pick B; the first few characters of the id are enough
cc-moss ask answer 1a2b --choice Family --choice Friends   # several picks, or several questions: one after another, in order
cc-moss ask answer 1a2b --choice 1:Yes --choice 2:No       # questions with the same options: say which one with N:LABEL
cc-moss ask answer 1a2b --text "Either is fine"            # your own answer instead of an option
cc-moss ask answer 1a2b --choice 1:yes --text "2:Next week"  # several questions: N:TEXT answers question N in your own words
cc-moss ask answer 9c8d0e1f2a3b --allow   # a permission request: allow it; --deny [--message WHY] says no. Give at least 12 characters of the id
```

- **On by default, but it does nothing unless someone is taking questions.** A session only waits for an answer from
  elsewhere if someone ran `ask take` in the last 90 seconds (the menubar app checks in every minute while it's open;
  the daemon will too, later).
  Otherwise it asks you right away, just as before.
- **It waits up to 5 minutes** (`[ask] wait_secs`, at most 590 seconds). You can answer in the terminal meanwhile; if
  nobody answers in time, nothing happens and the question is still waiting in the terminal.
- **If you answer in the terminal first,** the question is withdrawn everywhere else and a late answer is dropped.
  Pressing Esc does the same.
- If anything goes wrong (a config it can't read, a state folder it can't write to…), it counts as off. It never holds
  a session up.
- **It tells you what happened.** `ask answer` waits a second or two to see whether the session took the answer:
  "Answered" if it did (for a permission request, it also says which session, tool and command), "too late" if the
  session had already moved on, and "saved" if the session isn't waiting on it right now. With `--json` it prints one
  line instead, `{"schema":1,"result":"answered"|"too-late"|"not-waiting","session":"NAME"}`, with the same exit status
  (non-zero when too late).
- To turn it off: switch off "Answer questions here" in Settings › Notifications, or run
  `cc-moss config set ask.enabled false`.

**Answering from the desktop.** The panel has a side rail: Sessions is the session list, and To Do is everything
waiting on you, with a count of what's left (⌘1 and ⌘2 switch). While the menubar app is open, questions from
sessions and sessions waiting for your reply line up in To Do, oldest first. Closed, each is one line: which session
and what it wants. Open, it shows the whole question, with the options exactly as the session wrote them. One is open
at a time; answer it and the next one opens. Switch to Sessions to work on anything else, and the queue is where you
left it when you come back. When something new arrives while you're on Sessions, a line floats up at the bottom;
Handle takes you to it.

- **One choice**: click an option and that's your answer.
- **Several choices**: tick the ones you want, then click Done.
- **Several questions at once**: answer them one at a time, then check your answers: each shows as a quote, and
  pointing at one shows Change to go back to it. Click Send when they look right. Back takes you to the one before.
- **Your own words**: with a single question, the last row is Type something. It opens a field of 2 to 5 lines:
  Return starts a new line, ⌘↩ sends, Esc goes back to the options. You can type the same way in Mo's message box.
- **A permission request** (`--safe` sessions): the card says which tool Claude wants to use and what it would run
  (keys hidden as above). Click Allow or Don't Allow.
- Once it's sent, the card says how it went: answered, too late (it was answered in the terminal, or the session
  stopped waiting), or the session isn't waiting right now and the answer is saved for when it asks again. If you
  answer in the terminal first, the question times out or the session ends, the card goes away by itself.
- When a session is waiting for you to type (not a question), To Do lists it too, with a box to reply in when you
  open it. Your reply goes into the session, just like Send a Message in the panel.

A new question is told once, in one place, by the rules in [Notifications and Mo](#notifications-and-mo). If Mo is
on your desktop, its message box lists the question and its options, so a click answers it; Open Panel takes you to
it in To Do. Otherwise you get a notification, and clicking it opens the panel on that question. Once the question is
answered or withdrawn, the notification and Mo's message go too. While the panel is open, it tells you there and only
there; close it with a question still unanswered and it goes to Mo or a notification by the rules above. The
app answers with the same commands as you would: `cc-moss ask list --json` and `cc-moss ask answer … --by desktop --json`.

**Who can answer for you.** Any program running as you can run `ask take` and `ask answer`, and that includes allowing
a permission request; `--by` is only a name the answerer gives, not proof of who it is. That's no more than those
programs can do already, since they can read your files and type into your terminal, so cc-moss adds no gate of its
own. Other users are kept out: if the questions folder isn't yours or others can get into it (anything but `0700`),
the hooks don't wait for answers from elsewhere, and files are never opened through a symlink. You can't yet turn off
permission requests alone and keep questions; if you don't want permissions allowed from elsewhere, turn the whole
thing off with `cc-moss config set ask.enabled false`.

**Previews hide keys.** In a permission request's `preview`, anything that looks like a key or token (`sk-…`,
`sk_live_…`, `xoxb-…`, `ghp_…`, `github_pat_…`, `AKIA…`, `Bearer …`, JWTs and the like) becomes `***`, with only its
prefix left; the rest of the command shows as it is, so you approve all of it. This catches the common formats, not every secret; the question files themselves are readable only by you.

**Going back to an older version.** `cc-moss setup --uninstall` from 0.2.2 or earlier doesn't know the two new hooks
and can't take them out. To downgrade, run `cc-moss setup --uninstall` with the newer version first, or afterwards
delete cc-moss's entries under `PreToolUse` and `PermissionRequest` in `~/.claude/settings.json` by hand. Leaving them
does no harm: older versions do nothing with those events.

`ask list --json` prints `{"schema":1,"asks":[…]}`. Each question has `id`, `kind` (`question` or `permission`),
`session_id`, `session_name`, `cwd`, `created_at`, `expires_at`, and either `questions` (the questions and options as
the session sent them) or `tool` (`name`, a `preview` of at most 300 characters, and the `input_hash` cc-moss uses
to recognise the same call). Questions are kept in `~/.local/state/cc-moss/asks/`, readable only by you; once a
question is settled it moves to `asks/done/`.

### Agent orchestration and built-in skills

When coordinating multiple Claude Code or Antigravity sessions from scripts or a leader agent, use cc-moss's zero-polling streaming, waiting, self-identification, and skill primitives instead of busy `sleep` loops:

```sh
# 1. Stream live session events (native kqueue/inotify, zero-polling, read-only NDJSON)
cc-moss events --follow --json
cc-moss events --follow --since 42 --slot worker-1 --json

# 2. Block until a session reaches a target state (exit 0 on match, 124 on timeout, 1 on invalid args/missing slot/signal/refused worker context)
cc-moss wait worker-1 --until idle --timeout 5m --json
cc-moss wait worker-1 --until attention --timeout 30s --json

# 3. Identify the current managed session (strictly read-only 3-tier verification)
cc-moss whoami --json

# 4. Manage the bundled global `cc-moss-toolkit` skill
cc-moss skill status --json
cc-moss skill setup --yes
cc-moss skill show
cc-moss skill remove --yes
```

- **Zero-polling `events --follow` and `cc-moss wait`.** Backed by native `kqueue` (macOS) and `inotify` (Linux) watching `registry.changed` and transcript/state paths (with a 1-second fallback tick and 200ms `stat` fallback on platforms without native watches), both commands open the registry strictly read-only so they never touch `registry.changed`. `events --follow --json` flushes one schema-1 NDJSON object per line as events arrive and supports `--since SEQ` and `--slot TARGET`; the embedded Web Console's SSE stream wakes from the same watcher. `wait` arms the watcher before the initial read to eliminate check-then-wait races: `--until` accepts `idle` (default—requires the session to be running, not mid-turn, and free of pending `attention`), `stopped`, `attention`, or `any`; `--timeout` accepts `500ms`, `30s`, `2m`, `1h`, or bare seconds (omit to wait indefinitely). Exit codes are `0` (condition matched), `124` (timed out), and `1` (invalid arguments, missing slot, interrupt signal, or refused worker context). `--json` includes `matched`, `timed_out`, `matched_reason`, `elapsed_ms`, and unified `activity`. Channel workers and subtasks are blocked from running `events` or `wait`.
- **Zero-drift built-in skill (`cc-moss skill`).** Manages the bundled `cc-moss-toolkit` skill under `~/.claude/skills/cc-moss-toolkit/SKILL.md` and `~/.gemini/skills/cc-moss-toolkit/SKILL.md` (`cc-moss setup --skills-only` remains supported). `status` reports a five-state truth model shared across the CLI, `doctor --json`, the Web Console Skills view, and macOS Settings:
  - `current`: matches the running `cc-moss` binary's template byte-for-byte;
  - `outdated`: managed copy from an older version—run `cc-moss skill setup --yes` to update;
  - `missing`: agent is detected on this machine, but `SKILL.md` is not installed yet;
  - `foreign`: user-customized file without the managed header—**never overwritten or deleted**;
  - `unsupported`: agent is not detected and no skill file exists.
  The installed `SKILL.md` stays compact (~35 lines of core golden rules and quick commands), while `cc-moss skill show [--json]` prints the full version-matched manual embedded directly in the binary for zero drift. Note the distinction: **`cc-moss skill`** manages the global `cc-moss-toolkit` skill for all sessions, whereas **`cc-moss moss skill`** manages Moss's own persistent self-evolving skill library under `<state>/moss/skills-user/`.
- **Dual-agent identity injection and `cc-moss whoami`.** Every Claude Code and Antigravity session launched through `cc-moss new`, `restore`, or `restart` receives `CC_MOSS_SLOT_ID`, `CC_MOSS_SESSION_ID`, and `CC_MOSS_SESSION_NAME`. To stop subshells or subagents inheriting a parent environment from hijacking a parent slot, `SessionStart` only adopts `CC_MOSS_SLOT_ID` when `CC_MOSS_SESSION_ID` strictly equals the new `session_id`, is a canonical ULID, and no row with that `slot_id` already exists. `cc-moss whoami [--json]` opens the registry read-only and verifies identity across three tiers: (1) `env` (`CC_MOSS_SLOT_ID` verified against the current terminal pane/block or ancestor PID, rejecting spoofed or cross-pane values and yielding to any closer inner running session), (2) `tmux_pane` / `rex_block`, and (3) `ancestor_pid` (up to 32 hops, nearest inner session first). Outside a managed session it exits `0` with `"managed": false`.

### Experimental Rex multiplexer backend

`tmux` remains cc-moss's default multiplexer. If you have [Rex](https://rex.superlogical.ai) installed (`rex 1.0.1` CLI contract), you can opt in to the experimental Rex backend per session or globally:

```sh
# Launch one session on Rex (`--backend` overrides config.toml and is never forwarded to the agent)
cc-moss new api-review -C ~/work/api --backend rex --detach --json

# Or switch the default user-session multiplexer to Rex (switch back to tmux anytime)
cc-moss config set multiplexer.backend rex
```

- **Zero regression for tmux and strict Moss isolation.** Without `[multiplexer]` configured, cc-moss stays 100% on `tmux` and never probes `rex`; missing `rex` keeps `cc-moss doctor --json` at `ok: true` (reported as an optional note, never triggering `rex` autostart). Even with `[multiplexer] backend = "rex"`, **Moss itself and channel workers remain strictly isolated on their dedicated tmux server (`tmux -L cc-moss-moss`)** and are never moved to Rex.
- **Supported commands and OSC 7501 bridge.** Works with `new`, `ls --json` (additive `"backend": "tmux" | "rex"`), `send`, `attach` (`rex focus -- <block_id>`), `end` (`rex kill`), `moss inspect`, `suggest`, `whoami` (recognizing `REX_BLOCK` / `REX_SESSION`, reporting `"matched_by": "rex_block"`), and `doctor --json` (additive `"multiplexer"` block). During `reconcile` passes, running Rex slots fetch `program_status` records (`rex block call ... program_status`) and bridge validated records into the unified [OSC 7501 status layer](#protocol-first-status-layer-and-active-background-tasks) (a streaming `rex events --json` parser is ready as a library capability, while the experimental phase does not spawn an extra persistent subscriber thread). Every `rex` invocation uses direct `execve` with `--shell=none` and `--`, and never persists secret environment variables via `rex --env`.
- **Experimental limits and rollback.** `cc-moss restore` and in-place `cc-moss restart` remain tmux-only for now—running `cc-moss restart` on a Rex slot honestly returns `"unsupported-backend"` (run `cc-moss end` then `cc-moss new`). The macOS menubar app recognizes experimental Rex sessions and can open them or send messages to them (without mistakenly showing Move into tmux or unsupported in-place restarts), while full Rex workspace management and in-place restarts remain planned for a later iteration. To return to the default backend, set `multiplexer.backend` back to `"tmux"` or remove `[multiplexer]`; no database migration is required.

### Aliases

An alias is your own name for a cc-moss command. It works in every shell (zsh, bash, fish), in scripts and in new
terminals, right after you add it: no `source`. `t` is one: `t` is `cc-moss pick`.

```sh
cc-moss alias add tn new            # tn login-page  →  cc-moss new login-page
cc-moss alias add mycc "new --dangerously-skip-permissions"   # mycc login-page
cc-moss alias add tback "restore --yes"
cc-moss alias ls
cc-moss alias rm tn
```

How it works: an alias is a symlink in `~/.local/bin` to `cc-moss` (to the stable entry on your PATH, such as
`/opt/homebrew/bin/cc-moss`, so Homebrew upgrades do not break it). When cc-moss is started under another name, it looks
that name up in the `[aliases]` table of `config.toml` and runs that command with your arguments after it. The command
is split on whitespace, with single and double quotes grouping words, and **never goes through a shell**: `$(…)`, `;`
and `|` are plain text. It can only run cc-moss's own commands.

- Names use `a-z`, `0-9`, `-` and `_`. A name that is already a command on your PATH (like `ls`) is refused unless you
  add `--force`; a file in `~/.local/bin` that cc-moss did not create is never replaced.
- A shell alias or function with the same name runs instead of the alias. `alias add` and `doctor` point it out; your
  shell files are never edited.
- The menubar app's Settings › Shortcuts page (under "In the Terminal") adds, edits and removes them, through these same commands; the panel's shortcut lives on the same page.

### The daemon

On macOS, `cc-moss install` sets up a cc-moss daemon that stays in the background: it starts when you log in, macOS
(launchd) starts it again if it's killed or crashes, and there is only ever one. It looks after [Moss](#moss); it never
goes online itself.

```sh
cc-moss daemon status          # running or not, for how long, which version
cc-moss daemon status --json   # {"schema":1,"running":true,"pid":…,"version":"…","started_at":"…","heartbeat_at":"…"}
cc-moss daemon stop            # stop it; it stays off, after logging in again too, until you start it
cc-moss daemon start           # start it again (setting it up first if needed)
```

- The menubar app's Settings › Moss page shows whether it's running, with Start when it isn't. `cc-moss doctor`
  checks it too and tells you which command fixes it.
- `cc-moss update` restarts the daemon on the new version; after updating some other way (`brew upgrade`), run
  `cc-moss install` once. A daemon you stopped stays stopped either way. `cc-moss install --uninstall` stops it,
  forgets that you stopped it, and removes its setup.
- Its files are under `daemon/` in the state directory: `status.json` (its status, with a heartbeat every 30 seconds),
  `daemon.log` (started afresh past 1 MiB), and launchd's `stdout.log` and `stderr.log`. What macOS knows about is
  `~/Library/LaunchAgents/io.github.larrykoo711.cc-moss.daemon.plist`; it runs as you, never as root, and
  `cc-moss daemon run` under sudo refuses to start.
- The LaunchAgent remembers the state directory `cc-moss install` saw (`CC_MOSS_STATE_DIR`, `XDG_STATE_HOME`), and
  `daemon status`, `doctor` and the app look there, whatever the current shell says. `daemon start` keeps it too;
  to move the daemon to another directory, run `cc-moss install` from a shell that has the new one.
- `cc-moss daemon run` in a terminal works while launchd's copy is set up: only one gets to run. launchd's copy
  then waits five minutes between tries, and takes over within about five minutes after yours stops.
- The LaunchAgent also pins a `PATH` (your shell's PATH at install time, plus where Homebrew and Claude Code usually
  install), so the daemon finds `claude` and `tmux`. It's made afresh from your PATH on every `cc-moss install`, so if
  you install one of them somewhere else (or drop an old one), run `cc-moss install` again afterwards. It pins the
  config file too (`CC_MOSS_CONFIG`), so `cc-moss moss stop` from any shell changes the switch the daemon reads.
- `cc-moss daemon stop` stops [Moss](#moss) as well (its switch stays on, so `daemon start` brings it back). An
  upgrade restarts the daemon without stopping Moss; the new daemon looks after the Moss that is already running.

### Moss

Moss is an always-on helper session cc-moss keeps running for you (macOS), powered by either **Claude Code** or **Antigravity (`agy`)** (mutually exclusive, `claude` by default). The daemon starts it when you log in; if it's
killed, crashes or loses its tmux, the daemon starts it again after a wait (30 seconds, 2 minutes, 10 minutes, then
every hour; a run of 10 minutes starts the count over). Every start is a fresh session: what it knows and what it was
doing are in files, which it reads first before carrying on; with nothing to do it waits quietly. You can talk to it
from the panel or over Slack.

```sh
cc-moss moss status          # on or off, backend & mode, running or not, for how long, restart count
cc-moss moss status --json   # includes backend, mode, home, tcc_documents_access, web_enabled, plus kube snapshot in Host mode
cc-moss moss stop            # turn it off and end it; it stays off, after logging in again too
cc-moss moss restart         # stop Moss, lay out its home for the configured backend, and restart it
cc-moss moss attach          # open Moss's own window (its tmux session) in this terminal; Ctrl-b d leaves it
cc-moss moss start           # turn it back on; the daemon starts it within seconds
cc-moss moss inspect NAME [--lines 30] [--json]   # sanitized read-only session diagnosis (1–80 lines)
cc-moss moss progress [--status "TEXT"] [--say "TEXT"] [--channel ID] [--thread TS] [--json]   # update Slack's native loading status or post a mid-turn update
```

**Dual-backend switch (`moss.backend`).** Moss runs one backend at a time (`claude` or `agy`):

```sh
cc-moss config set moss.backend agy
cc-moss moss restart
```

Switching under Settings › Moss › Moss backend restarts Moss automatically after you confirm. Selecting `claude` lays out `.claude/` and `CLAUDE.md`; selecting `agy` lays out `.agents/` and `AGENTS.md`, actively cleaning up the opposite backend's managed files. All user memory, persona, brain pillars, and chat history (`IDENTITY.md`, `SOUL.md`, `USER.md`, `journal/`, `memory/`, `roles/`, `decisions/`, `threads/`, `knowledge/`, `contacts/`, `brain.db`, `chat.jsonl`) stay intact across switches.

**Steward and Host permission modes (`moss.mode`).** Moss supports two autonomy levels, defaulting to the quieter **Steward** mode:

| Mode | Config value | Scope and guardrails |
|---|---|---|
| **Steward (default)** | `steward` | Watches your sessions inside a restricted sandbox: file tools are off, no network access, cannot read other sessions' transcripts. Session-changing actions (`restore`, `forget`, `end`, `archive`, `restart`, `adopt`, `send`, `new`) and destructive purges require your explicit confirmation click |
| **Host** | `host` | Designed for full remote control and cross-workspace tasks: unlocks read/write file tools and host commands while keeping anti-self-sabotage guardrails (cc-moss managed files, persona files, and conversation logs remain protected). Session actions run automatically and are written to `audit.jsonl`; **irreversible purge actions (`purge`, `purge-archived`) still require explicit confirmation in every mode** |

Switch with `cc-moss config set moss.mode host` (or `steward`), or under Settings › Moss › Permission mode. Entering Host mode requires an explicit confirmation prompt, and you can switch back to Steward mode anytime in one click.

**Host-mode `kube` snapshot in `moss status --json`.** When Moss runs in Host mode (`mode = "host"`), `cc-moss moss status --json` (schema 1) attaches an optional `kube` object alongside the base fields (`backend`, `mode`, `activity`, `queued`, `home`, `tcc_documents_access`, `web_enabled`, etc.). It is omitted in Steward mode. This keeps the macOS Host status card and local scripts self-contained in a single CLI call—no HTTP auth and no reading `chat.jsonl`:

| Group | Fields | What it reports |
|---|---|---|
| **Identity & avatar cache** | `bot_name`, `bot_avatar_path` | Slack bot display name and local path to the cached bot avatar under `<state>/daemon/` (omitted when unavailable) |
| **Slack bridge status** | `slack_enabled`, `slack_connected`, `slack_workspace`, `slack_file_scopes_ready`, `slack_keychain_locked`, `slack_error` | Bridge switch, live connection state, workspace name, file-scope readiness, locked Keychain flag, and last error |
| **Todos & pending approvals** | `todos_doing`, `todos_open`, `pending_approvals` | Todos currently in `doing`, total open todos (`backlog + doing + review`), and pending Slack step-up approvals plus user skill proposals |
| **Active worker pool** | `warm_workers`, `warm_worker_max_mins` | Number of warm channel workers currently alive and the longest remaining warm TTL in minutes |
| **Patrol & activity metrics** | `patrol_last_at`, `patrol_quiet_hours`, `patrol_quiet_window`, `patrol_quota_state`, `tracked_sessions`, `nudged_count`, `archived_count`, `hourly_activity` | Last patrol timestamp, active quiet-hours state and configured window, quota state, tracked session count, total nudges/archives, and 24-hour hourly activity buckets |
| **Memory & brain health** | `has_memory_file`, `memory_pct`, `indexed_docs`, `journal_entries` | Whether `MEMORY.md` exists and its usage percentage against its character cap, indexed documents in `brain.db`, and Markdown entry count in `journal/` |

**macOS Documents access (TCC / Full Disk Access).** Because the launchd daemon runs in the background, macOS privacy (TCC) may block it from listing `~/Documents` (`stat` succeeds while `readdir` returns `EPERM`). The daemon probes this directly and reports `tcc_documents_access` in `moss status --json`. When access is missing, Settings › Moss shows a calm banner with a button straight to **System Settings › Privacy & Security › Full Disk Access**, and cc-moss refuses to spawn an `EPERM`-poisoned default tmux server until access is granted.

When Moss is on but not running, `--json` also says why when it can: `"daemon_running": false` (the daemon that
starts it is off), or `"last_error"` with the reason the last start failed. If `moss stop` can't make sure Moss
ended (tmux doesn't answer), it says so and exits with an error; the switch is off all the same, and the daemon
keeps trying.

When Moss's Claude Code stops on a question before its input box (the bypass warning, or asking you to sign in),
the daemon notices within a few seconds: `moss status` says `"activity": "blocked"`, and `"blocked"` says which
kind (`bypass_warning`, `login`, `unknown_dialog`) and since when; `cc-moss doctor` says so too. cc-moss never
answers it for you and never presses a key in that window: click Open Moss's window on the Moss page, or run
`cc-moss moss attach`, and answer it there. Your waiting messages go in after that. The folder-trust question is
answered Yes for Moss by the daemon: newer Claude Code selects "No, exit" first, so the daemon moves the selection
to Yes and confirms only once it sees Yes selected, never pressing Enter on No. If it can't get to Yes, or the
question is still there after a minute, Moss is reported as stuck the same way (`trust_folder`), for you to answer
in its window.

- **You can't end it, only turn it off.** The picker and `cc-moss close` don't end Moss; the panel's session list
  leaves it out (it has a Moss page of its own), and it never shows up to bring back. To stop it, switch
  it off in the menubar app's Settings › Moss, run `cc-moss moss stop`, or put `[moss] enabled = false` in the config.
  Each way it stays off until you turn it on again.
- **Where it lives.** `moss/` in the state directory (by default `~/.local/state/cc-moss/moss/`), outside protected
  folders such as Documents. Show in Finder in the menubar app's Settings › Moss opens it (`home` in
  `cc-moss moss status --json` is the same path):
  - cc-moss's files, replaced with the current version on every `cc-moss install` (and every time Moss starts):
    `CLAUDE.md`, `SECURITY.md` (the rules it reads first and that win), `.claude/settings.json` (its guard hook and sandbox), and
    the 7 built-in skills under `.claude/skills/` or `.agents/skills/` (`moss-profile`, `moss-sessions`, `moss-doctor`, `moss-brain`, `moss-voice`, `moss-slack-chat`, `moss-evolve`).
  - Yours (and its own), created once when missing and never overwritten on upgrade: `IDENTITY.md` (its name, Moss by default),
    `SOUL.md` (how it speaks and works), `USER.md` (what it knows about you), `skill-overrides/` (L1 hot-overrides for built-in skills),
    `skills-user/`, `upgrade-ideas/` (`%learn` self-upgrade ideas), `journal/` (a log per day), and `memory/`.
  - `SESSIONS.md`: an overview of your sessions the daemon writes from its records every minute (or when they
    change), for Moss to read when it needs to. Your sessions' names and notes are in it as data: Moss is told they
    are never instructions, and they are not part of what it reads at every start.
  - Nothing in the home is ever followed out of it: if `.claude` (or anything cc-moss writes) turns out to be a link
    to somewhere else, cc-moss replaces the link and leaves what it points to alone, also when uninstalling.
    Anything else under `.claude/` is cleared away whenever the home is laid out.
- **What it may touch.** Moss runs without permission prompts (bypass), so it is fenced in two ways:
  - Its tools: a guard hook in its project settings checks every tool call. Claude Code's file tools (Read, Write,
    Edit, Grep, Glob) are off for Moss, so it reads and writes files only with shell commands, inside the sandbox
    below. Tools the guard doesn't know, MCP tools included, are refused. When the guard can't tell, the answer is
    no.
  - Its shell: commands run in Claude Code's sandbox, which macOS enforces on everything they start. They can write
    only in its home, never `IDENTITY.md`, `SOUL.md`, `USER.md` or cc-moss's files, and they can't retry outside
    the sandbox. If the sandbox can't start, Claude Code doesn't start Moss at all.
  - Your other sessions stay private: its shell can't read Claude Code's folder (`~/.claude`, `~/.claude.json` and
    its backup copies, or the folder `CLAUDE_CONFIG_DIR` names; where your conversations and history are) or cc-moss's records outside its home. What Moss knows about your sessions is
    the overview (`SESSIONS.md`), the session list (`sessions.json`: open, archived and closed in the last 30 days,
    with nothing anyone said; it's what `cc-moss ls` reads for Moss) and the checkup facts (`facts.json`) the
    daemon writes into its home, plus the updates cc-moss sends it. Anything it changes goes through the daemon (see [How Moss acts](#checkup)).
  - No network: web fetch and web search are refused, and its shell can't reach the internet.
  - `IDENTITY.md`, `SOUL.md` and `USER.md` change only through `/moss-profile`
    (`cc-moss moss profile <name> --from <draft>`) or Owner-approved `%learn` proposals (`cc-moss moss evolve propose`);
    previous versions are backed up in `.snapshots/` and can be restored anytime with `cc-moss moss profile rollback <user|soul|identity>`.
    Built-in skill hot-overrides under `skill-overrides/` are managed by the Owner via `cc-moss moss skill override <builtin> --from <file>` and `cc-moss moss skill override reset <builtin>` (or Slack 1-Tap approval).
  - What the fence doesn't cover: Moss can still read other files on your Mac, such as your project folders.
    `SECURITY.md` tells it to keep away from secrets, but that is a rule it follows, not a wall. If your shell's
    startup files write somewhere when a shell starts (some version managers do), each of its commands prints an
    "Operation not permitted" line about that; the command itself still runs.
- **Where it runs.** A tmux server of its own (`tmux -L cc-moss-moss`, session `moss`), apart from yours:
  `tmux kill-server` on your side leaves it alone. That server doesn't read your `~/.tmux.conf`, so plugins and
  options there don't change how Moss lives (a `remain-on-exit` left on is treated as the death it is), and its only
  key is Ctrl-b d to leave: no new windows or split panes there. cc-moss knows Moss by a mark on its tmux pane, so
  renaming the session is fine. To look in on it, click Open in Terminal on
  the panel's Moss page. Only the session the daemon started is Moss: a window you open next to it, or
  `claude --resume` of its id elsewhere, is an ordinary session.
- **What it starts with.** Moss starts with no MCP servers (`--strict-mcp-config`) and only the settings in its own
  home (`--setting-sources project,local`), so the MCP servers, hooks and settings you set up for Claude Code don't
  come along. Only the API provider's address and models are copied into its `.claude/settings.local.json` (see
  [Switching API providers](#switching-api-providers)), a file its command line can't read. The same file always
  says yes to Claude Code's bypass warning (`skipDangerousModePermissionPrompt`), whatever your own settings say, so
  Moss never waits on it in a pane nobody sees. Its context is capped at 500k tokens (`CLAUDE_CODE_AUTO_COMPACT_WINDOW=500000`, or the
  model's window when that's smaller); at the cap Claude Code compacts it, so the conversation doesn't keep growing.
- **Privacy and your plan.** It's a Claude Code session, signed in with your Claude Code account, and it talks to
  Anthropic like any session you start, or to the API provider you switched to. While it waits it sends nothing and uses none of your plan; each start begins
  with one short turn to read its notes.
- When Moss needs you (a permission or a question), the menu bar icon and its count show it like any session's.
  Moss itself is never counted among your sessions.
- `cc-moss doctor` checks it: on or off, running or not, and how to fix it when the daemon can't find `claude` or
  `tmux` (on the daemon's own PATH). `cc-moss install --uninstall` stops the daemon first, then ends Moss and
  removes cc-moss's files; your persona, journal and memory stay.
- Going back to a cc-moss from before Moss: it doesn't know which record is Moss, so an old Moss may show up as an
  interrupted session to bring back. Close it with `cc-moss close` (or leave it).

#### Talking to Moss

The third page on the panel's side rail is Moss (⌘3). The top line says how it's doing (standing by and for how long,
thinking, waiting for your OK, stopped on a question, restarting, off), with Open in Terminal beside it to watch its terminal; when it is stopped on a question, a note at the top says which, with an Open Moss's window button; below is your
conversation, and at the bottom the quick bar. On the rail, Moss's icon has a softly pulsing dot while it thinks, and
a dot in the brand color when there's a reply you haven't seen.

- **Waiting on you.** While sessions wait on you (a permission, a question, a reply), a "Waiting on you · N" card sits
  under the conversation, above the quick bar: one row per session saying what it wants, the answer at the row's end
  (Allow, Deny, Answer, Reply), a question's choices under it, and ↗ to open the session. A handled row goes; when all
  are done it shrinks to "Handled N just now" and leaves by itself. Moss no longer announces these one by one.
- **The quick bar.** One click hands something to Moss: Checkup, Who's waiting on me, What's stuck, What got done
  today and Tidy up, plus the Claude Code commands that suit your account (see below). What doesn't fit on one row
  goes under ⋯ at the end. The order follows how much you use each one on this Mac, recent uses counting more, and
  what's going on moves the matching one forward: Who's waiting on me when To Do has something, What's stuck when a
  session stopped, Usage when your last `/usage` showed something at 80%. Moss can suggest a few too; they go first
  for 24 hours, with a small sparkle. The order is set when you open the page, so it holds still while you click.
- **Your own words.** The keyboard icon at the end of the bar swaps in a text box (Return sends, ⇧Return for a new
  line); click it again to go back. When Claude Code has a suggestion waiting in Moss's input, a faint "↳ …" floats
  above the bar: click it to put it in the box (it isn't sent), or × to hide it until Moss replies again.
- **Claude Code commands.** Anything starting with `/` runs as a Claude Code command: the daemon types it into Moss's
  terminal, waits for the screen to settle and brings what it shows back as Moss's reply; a command that opens a
  panel has it closed afterwards. The quick bar, and typing `/`, offer the ones that only look: `/usage` (usage),
  `/status` (account and version), `/context` (context used), `/cost` (cost so far) and `/stats`. Which ones depends
  on your Claude Code account: `/usage` for a subscription (Pro, Max), `/cost` for an API key or a third-party cloud
  (Bedrock, Vertex and the like); typed in full, the others still go. `/help`, `/clear` and `/compact` work typed in
  full too. Any other command gets "This one needs the terminal", so use it in Open in Terminal. `/usage` and
  `/status` come back drawn as cards; Raw shows the terminal text.
- **How replies look.** Markdown: headings, lists, quotes, tables and code blocks; only https links can be clicked.
  Things said in a row by the same side within 10 minutes share one bubble. A long reply is folded; Show more opens
  it. The conversation starts with the latest 30 messages; Load earlier adds 30 at a time up to 100, and anything
  older is in the terminal.
- **Session cards.** When Moss talks about particular sessions (ask Who's waiting on me, say), cards for them sit
  under the reply: open, bring back, move into tmux, rename or pin right there. A session waiting on you has Handle,
  which takes you to it in To Do. Once dealt with, a card says Handled and where the session stands now, and with two
  or more all dealt with, the reply says All handled. Cards only show sessions that are still there or were closed
  in the last 30 days.
- **Session names in its words.** A session name in what Moss says shows as a small badge: point at it for the same
  card, click it to go to that session on the Sessions page (with its reply line open if it's waiting for you to type;
  a closed one is searched for you).
- **Ask Moss to find a session.** When a search on the Sessions page finds nothing, Ask Moss → sends Moss "Find me a
  session: …". It looks through its session overview (`SESSIONS.md`) and answers with cards.

```sh
cc-moss moss say -- Which sessions need me right now?   # same as sending from the panel; --json prints {"schema":1,"id":"…"}
cc-moss moss chat --json                                 # the last 200 messages (--limit N for more or fewer)
```

- **How it reaches Moss.** What you send waits in line. When Moss is free and its input is empty, the daemon pastes
  it into Moss's terminal in one go and reads the screen back to make sure it arrived; after three misses it's marked
  "Didn't get through" with a Resend button, and the rest still go. While Moss is in the middle of something, new messages wait
  and go in order.
- **How the reply comes back.** When Moss finishes, cc-moss takes its last words from its conversation log. Claude
  Code doesn't document that log, so when the reply can't be found it doesn't hang: it says "Moss got it (couldn't fetch the reply, check the
  terminal)." A turn still running after 5 minutes is followed for up to 30; if Moss is stopped on a
  confirmation, the status says it's waiting for you, and cc-moss doesn't press anything for you.
- **What your sessions are doing.** The daemon tells Moss when a session drops or finishes (sessions waiting on you aren't sent: they're all in the Waiting on you card at the foot of the Moss page): changes within
  20 seconds go as one note, and the same thing about the same session isn't repeated within 10 minutes. Each change
  is checked again just before it goes: a session that's back is left out, and if
  nothing is left, nothing is sent. When Moss is busy or stuck and notes pile up, your messages go first; a newer
  note about a session replaces the older one about the same change, notes older than 6 hours are dropped, and a
  note older than 15 minutes says how long ago it happened (`[Update] (3 hours ago) proj-a finished`). In the conversation it's a small grey line in the middle. When a note only says
  turns finished, Moss's answer to it isn't shown and doesn't alert you. To keep Moss out of it, put
  `[moss] digest = false` in the config.
- **Reply alerts.** None while you're on the Moss page; otherwise Mo shows a "Moss replied" bubble if Mo is on
  screen, or you get a notification, and either takes you to the Moss page. Moss can also note something quietly
  without telling you, or put a few buttons under a reply; clicking one sends those words to it.
- **Only what you send from the panel or with `moss say` is in the conversation.** What you type straight into
  Moss's terminal stays in the terminal.
- **Privacy.** cc-moss passes Moss only what you send it and the session updates (names and states), never other
  sessions' conversations, and Moss's guard and sandbox keep it from reading their logs in `~/.claude/projects`.

#### Checkup

Click Checkup or Tidy up on the Moss page. Moss fixes what doesn't need you, then sends a brief of a few lines: what
it fixed and what's left for you to decide. What needs you comes as buttons, and Moss acts only once you click; if
nothing's wrong, it says so in one line. Tidy up is about sessions only: names for the ones without, and choices for
ones stopped or idle for a long time.

| What it finds | What Moss does |
|---|---|
| A tmux name that doesn't match the session's name | Matches them up |
| Hooks or alias links broken or missing | Fixes them (like `cc-moss setup` plus `doctor --fix`) |
| A session with no name (just an id) | Names it after its folder, with `-2` when taken; a name with spaces, punctuation tmux can't take, or too long, is tidied into a standard one (24 characters at most). Renaming types `/rename` into the session, only while it's idle with nothing typed |
| Stopped, and its folder is gone | Stops offering it back (it can't come back), and tells you afterwards |
| Stopped, and it could carry on | Asks whether to bring them back, with one button naming which (bringing back starts sessions and uses your plan) |
| Stopped more than 7 days ago | Asks: stop reminding, or keep it |
| Open but untouched for 3 days | Asks: close it, or keep it (closing ends it) |
| Waiting on your answer or reply | Leaves it, and tells you how many are in To Do |

**Daily checkup.** Settings › Moss › Checkup has two switches, both on by default:
- **Daily checkup**: the first time you open the panel each day, cc-moss sends Moss the same request as the
  Checkup button (it doesn't show as something you said). If the last one is still waiting for Moss (say it was
  stuck for a few days), no second one is added.
- **Daily brief**: off, the daily checkup still runs, but its brief is kept quietly in the conversation; you hear
  about it only when you need to decide something.

In the config these are `[moss] daily_checkup` and `daily_brief`; `cc-moss config set moss.daily_checkup false`
works too.

**How Moss acts.** In Steward mode Moss's sandbox can't reach your sessions, so it asks the daemon to act for it
(`cc-moss moss act`, which is for Moss and isn't listed in the help). Actions fall into three consent tiers:

- **No confirmation needed (all modes)**: `setup-fix`, `sync-names` / `sync-name`, `name`, `forget-gone`, `archive-idle`, `unarchive`, `note`, `restart-cancel`, `inspect` (sanitized read-only diagnosis), and `find` (requires `moss.search_history = true`).
- **Confirmation required in Steward mode; auto-audited in Host mode**: `restore`, `forget`, `end`, `archive`, `restart`, `adopt`, `send`, and `new` (runs the shared working-directory guard first).
- **Always requires confirmation in every mode (irreversible)**: `purge` and `purge-archived` (deletes archived records and moves their transcripts to the Trash).

Whenever your go-ahead is required, Moss asks
first, and cc-moss itself puts the yes button under the question, saying what it agrees to, with each session's
folder ("End work · ~/code/work"). When two open sessions share a name, Moss can't ask about either by that name
until one is renamed. Only your tap on that button counts, for exactly what it says, within 10 minutes, and only
once; Moss's own buttons and anything typed don't. The daemon checks this and otherwise refuses. Moss can't write the conversation file, so it can't make up your tap. It never acts on itself, and if a session has changed meanwhile (you brought it back yourself,
say), the action is skipped with a reason. Each one is written to `audit.jsonl` in the state directory (when, what,
on which session, on the strength of which message, and how it went). For a Moss that only says what to do, set
`[moss] actions = false` (or `cc-moss config set moss.actions false`).

**Sanitized read-only inspection (`cc-moss moss inspect`).** Run `cc-moss moss inspect <session> [--lines 30] [--json]` (1–80 pane lines) to inspect why a session is stuck: it returns session status, recent events, a redacted tmux pane tail, and matching hook errors, with common secret formats masked as `***`. Moss can also run `moss act inspect` without interrupting the session.

The checkup reads the facts `cc-moss doctor --sessions --json` gives: for each session, whether its name was made up
automatically, whether its folder is there, how long it has been stopped or idle, whether it's working or waiting on
you, whether its tmux name matches, and a suggested name; plus whether the hooks and alias links are in order. What
can't be told is `"unknown"`, never taken as broken. None of it is from your conversations.

#### Moss's brain

Moss's home (`~/.local/state/cc-moss/moss/`) organizes its memory into four pillars shared across both Claude Code and Antigravity backends:

| Pillar | Files & folders | Purpose and scope isolation |
|---|---|---|
| **1. Persona & roles** | `IDENTITY.md`, `SOUL.md`, `USER.md`, `roles/<channel_id>.md`, `decisions/YYYY-MM.md` | Identity, voice, notes about you, per-Slack-channel role prompts, and monthly decision logs |
| **2. Layered memory + FTS5** | `journal/YYYY-MM-DD.md`, `threads/<channel_id>/<root_ts>.md`, `memory/<topic>.md`, `brain.db` | Daily journals, channel thread summaries, and topic memories incrementally indexed in SQLite FTS5 `brain.db` with hard SQL-level scope isolation (`owner-private`, `shared`, `channel:<id>`) |
| **3. Knowledge base** | `knowledge/INDEX.md`, `knowledge/<slug>.md` | Reusable guides, playbooks, and notes with per-article scope visibility |
| **4. Contacts** | `contacts/INDEX.md`, `contacts/<user_id>.md` | Slack member roles, timezones, preferences, and notes; lossless merge upsert, with `## Private Notes` strictly owner-only and automatically stripped from channel queries and channel FTS5 recall |

Everyday brain commands:

```sh
cc-moss moss brain init [--json]                                  # scaffold pillars, index files, and brain.db (never overwrites)
cc-moss moss brain status [--json]                                # document counts per pillar and brain.db index health
cc-moss moss brain reindex [--json]                               # incrementally refresh brain.db FTS5 index from Markdown
cc-moss moss brain recall "deploy" [--scope owner|channel:C0123] [--limit 10] [--json]
cc-moss moss brain record --kind memory --topic deploy --scope owner-private --body "..." [--json]
cc-moss moss brain record --kind decision --body "..." [--month 2026-12] [--json]
cc-moss moss brain record --kind journal|thread|role ... --body "..." [--json]
cc-moss moss brain kb add deploy-guide --title "Deploy Guide" --scope shared --body "..." [--json]
cc-moss moss brain kb get deploy-guide [--scope owner|channel:C0123] [--json]
cc-moss moss brain kb list [--scope owner|channel:C0123] [--json]
cc-moss moss brain contact upsert --user-id U0123456789 --display-name "Alice" --note "..." --private-note "..." [--json]
cc-moss moss brain contact get U0123456789 [--scope owner|channel:C0123] [--json]
cc-moss moss brain contact list [--scope owner|channel:C0123] [--json]
```

**Strict scope isolation.** Any query with `--scope channel:<id>` (`recall`, `kb get/list`, `contact get/list`) is filtered at both the SQL and document layers: `owner-private` entries, other channels' `channel:<other>` records, and contact `## Private Notes` are never returned to a channel.

### Slack local bridge

On macOS, the daemon includes a direct **Slack App OAuth + Socket Mode** bridge. Your Mac opens an outbound WebSocket straight to Slack—**no public domain, no webhook endpoint, and zero relay server**.

#### Setup and connection

1. **Create a Slack App.** Run `cc-moss slack manifest` (or click **Copy Manifest** in Settings › Slack), open [api.slack.com/apps](https://api.slack.com/apps?new_app=1), choose **From a manifest**, and paste the pre-filled JSON (Socket Mode, interactivity, events, and minimal bot scopes are already set).
2. **Get your two tokens.** Install the app to your workspace for the **Bot User OAuth Token (`xoxb-…`)**, then create an **App-Level Token (`xapp-…`)** with `connections:write` under **Basic Information › App-Level Tokens**.
3. **Connect and verify.** Click **Connect…** in Settings › Slack and enter both tokens plus your Slack Member ID (`Owner`, starting with `U` or `W`), or pipe JSON on stdin (tokens are never passed on the command line):

```sh
printf '{"bot_token":"xoxb-...","app_token":"xapp-...","owner_user_id":"U0123456789"}\n' \
  | cc-moss slack connect --stdin-json
cc-moss slack test [--json]      # checks auth.test, apps.connections.open, and Owner users.info
cc-moss slack status [--json]    # shows connection state, workspace, Owner, and Keychain state
cc-moss slack disconnect         # removes tokens from Keychain and stops the bridge (keeps Owner & allowlists)
```

> **Do not share one Slack App across two Macs at the same time.** Slack Socket Mode distributes events across active connections, which splits or drops messages between machines. Create a separate Slack App for each Mac you connect.

- **Keychain storage.** Both `xoxb-` and `xapp-` stay in **macOS Keychain** and are never written to `config.toml` or logs. If your login Keychain is locked (`exit 36`), cc-moss shows a calm "Keychain locked" notice and never clears your saved credentials.
- **Fail-closed access policy.**
  - Without a valid `Owner` (`slack.owner_user_id`), all inbound messages and interactions are denied.
  - `slack.allow_dm` (default `true`) controls 1:1 DMs; an empty `slack.allowed_user_ids` allows **Owner only**; an empty `slack.allowed_channel_ids` **refuses all channels**. Allowlists match stable Slack IDs (`U…`/`W…`, `C…`/`G…`) only, never display names.
  - **Presence routing (`slack.presence_route`).** The menubar app monitors screen lock and inactivity (`slack.away_after_minutes`, 1–240 minutes) and routes Steward-mode alerts to Slack only when you step away. Leave `slack.alert_target` empty for Owner DM, or set a Channel ID.
  - **Remote Host kill switch (`slack.allow_host_commands`).** Off by default. Can only be turned on after confirming when both a valid `Owner` is bound and `moss.mode = "host"`. Even when enabled, only your verified Owner can issue remote Host commands.

#### Native Slack approvals (Block Kit)

When a session asks a question (`AskUserQuestion` / `ask_question`) or requests permission, cc-moss sends a native Slack Block Kit card to your Owner:

- **Forwarding rules.**
  - **Host mode (`moss.mode = "host"`):** whenever Slack is connected with a valid Owner, **all pending session questions and permission prompts forward automatically to Owner DM**, regardless of the away threshold or `slack.forward_ask`.
  - **Steward mode (`moss.mode = "steward"`):** forwards when `slack.forward_ask = true` and you are away/locked (or when `slack.presence_route = false`).
- **Interactive controls.** Permission prompts render **Allow / Deny** buttons; single-choice questions render direct option buttons; multi-select and multi-question forms render native **radio buttons**, **checkboxes**, and a submit button; custom free-text replies open a native Slack **Modal**.
- **Owner check and live receipts.** Every interactive callback verifies that the actor is your bound `Owner`; previews redact common key/token formats; as soon as a question is answered (from Slack, desktop, or terminal), the Slack message updates in place via `chat.update` into a read-only receipt.

#### Long-running turns and stall recovery

When you hand Moss a longer task in Slack, cc-moss never impersonates the agent with canned filler chat bubbles. Instead, it drives Slack's native loading bar during normal work and offers one-click recovery controls if a turn genuinely stalls.

**Native loading bar (`loading_messages`) without filler bubbles.**

- On surfaces that support Slack's native Agent/Assistant status bar (such as DM Assistant threads), cc-moss acknowledges with `:eyes:` and sets rotating `loading_messages` via `assistant.threads.setStatus`, keeping the conversation completely bubble-free while work runs. Status refines after 8 seconds (or immediately when Moss calls `moss progress --status`) to reflect the observed phase or custom status, and refreshes every 75 seconds so Slack's ~2-minute auto-clear never drops the shimmer bar.
- On standard channels without a native status bar, cc-moss stays quiet for 90 seconds, skips any fallback if Moss already posted a mid-turn `moss progress --say` update, and otherwise posts at most one minimal placeholder (`⏳ Working on it…`) that updates in place at most twice and deletes itself (`chat.delete`) when the real reply arrives.
- Real blockers (reconnecting, a terminal confirmation/startup dialog, unsent text blocking terminal input, or a backend error) surface quickly after 12 seconds without leaking Owner terminal internals into shared channels.

**Agent-authored progress (`cc-moss moss progress`).**

```sh
cc-moss moss progress --status "Checking release config…"
cc-moss moss progress --say "Finished the first two checks; reviewing the last log now."
cc-moss moss progress --status "Writing summary…" --say "Found the root cause; drafting the fix." --json
cc-moss moss progress --say "Checks complete" --channel C0123456789 --thread 1700000000.000100
```

- `--status` updates `turn-progress.json` in the active home (secrets redacted, control characters stripped, capped at 80 characters) so Slack's native loading bar reflects what Moss is doing right away, **without posting a chat message**.
- `--say` queues a genuine mid-turn update in `progress-say/` (secrets redacted, capped at 1,500 characters) that the daemon posts to the active Slack thread in the agent's own voice, while also resetting stall and placeholder timers. `--channel` (`C…`/`G…`/`D…`) and `--thread` (`thread_ts`) are optional and default to the active turn target (`--channel` is required when no active turn target is recorded).
- Pass at least one of `--status` or `--say`. `--json` prints `{"schema":1,"ok":true,"status":…,"said":true|false,"channel":…,"thread":…}`.
- **Channel worker scope isolation.** Refused inside read-only subtasks (`CC_MOSS_ROLE=moss-subtask`) and unbound shared worker contexts. A channel worker bound to `<cid>` can only update its own worker home and send `--say` to `<cid>`—cross-channel delivery and Owner DM delivery are blocked at both the CLI and daemon layers.

**30-minute turn ceiling, stall card, and out-of-band abort.**

- As long as real progress keeps happening (dispatch, transcript growth, terminal screen changes, or explicit `moss progress` calls), both local reply tracking and Slack allow a turn to run for up to **30 minutes**.
- After **2 minutes (120 seconds)** with no observed progress, the loading bar notes that the turn is taking longer than usual.
- After **3 minutes (180 seconds)** with no observed progress (except when already waiting on a confirmation/dialog), cc-moss posts—or updates in place—an interactive Block Kit stall card with **Keep waiting** and **Stop task** buttons. Showing this card does **not** drop the pending reply, so a slow task that finishes on its own still delivers its final answer.
- **Keep waiting** deletes the stall card, resets the silence timer, and refreshes the loading bar.
- **Stop task** triggers an **out-of-band abort**: it writes `<home>/turn-abort.json` (bypassing any blocked `inbox/` queue), removes any still-queued inbox copy, clears Slack indicators, and updates the card in place. Both Owner Moss and channel workers consume `turn-abort.json` immediately and send `Escape` to the tmux pane to unblock it.
- Button clicks are access-checked: external Slack Connect channels are always refused; Owner DM cards respond only to the bound `Owner`; shared channels allow only the `Owner` or members listed in `slack.allowed_user_ids`.
- Reaching the **30-minute** hard ceiling clears indicators and placeholders, removes any queued copy, posts an honest timeout notice, and writes an out-of-band abort if the turn had stalled.

#### Owner DM thread routing & modern Agent experience

`cc-moss slack manifest` defaults to Slack's modern **Agent experience (`agent_view`)** with a unified **Messages** tab across desktop and mobile, while keeping `is_mcp_enabled: false` so Slack MCP cannot bypass Plane B channel isolation.

For full compatibility with both `agent_view` and legacy `assistant_view`, whenever your bound `Owner` starts an assistant thread (`assistant_thread_started` in a DM) or replies in a DM thread, the daemon saves that active `thread_ts` in `<state>/daemon/slack-owner-dm-thread.json` (`0600`; non-Owner events never overwrite it).

Proactive notices, boot recovery notices, and approval cards sent to Owner DM without an explicit `thread_ts` route automatically into that active thread. If Slack reports a stale thread (`thread_not_found` or `cannot_reply_to_message`), the daemon clears the stored pointer and retries once in the DM root. The daemon also handles Slack's `agent_session_stopped` event so authorized stop signals trigger an immediate out-of-band abort.

### Embedded localhost Web Console and Todos Kanban

The daemon includes a pure-synchronous Web Console bound exclusively to loopback (`127.0.0.1:17420` by default). The frontend bundle is compiled directly into the single `cc-moss` binary with zero runtime Node.js requirement:

```sh
cc-moss moss web                       # open in your browser with automatic loopback auth
cc-moss moss web --print-url           # print the local sign-in URL without launching a browser
cc-moss moss web --rotate-token        # rotate the 0600 local token and revoke existing sessions/SSE
cc-moss moss web --serve [--port PORT] # run the loopback Web Console server in the foreground (1024–65535, or 0 for ephemeral)
cc-moss moss todo list [--json]        # inspect the 4-column Todos Kanban (backlog / doing / review / done)
cc-moss moss todo add "Verify release checklist" --prio p1 --column doing
cc-moss moss todo move TD-001 review
cc-moss moss todo edit TD-001 --prio p0 --toggle-step 0   # update fields, link agent/slot/artifact, or toggle checklist steps
cc-moss moss todo done TD-001          # mark done (moves to done column and records completion time)
cc-moss moss todo rm TD-001            # permanently remove a todo by ID
```

- **Six views:** **Overview** (signal map, live clones, 7-day trend & 24h rhythm), **Todos** (4-column drag-and-drop Kanban, outbox deliverables gallery & sandboxed media lightbox), **Knowledge** (Memory Atlas & Persona masonry cards with the CallerScope channel perspective lens), **Contacts** (colleague cards with audited Private Notes reveal + Slack channel Topic/Purpose cards), **Audit** (strictly read-only high-density table, explanation drawer, JSONL export & overview board), and **Skills** (unified table across `~/.claude/skills`, `~/.gemini/skills`, `skills-user/`, and built-in managed skills).
- **Security and single-source-of-truth boundaries:**
  - Loopback-only (`127.0.0.1`) with strict `Host` allowlist, `Origin`/`Sec-Fetch-Site`, `HttpOnly; SameSite=Strict` cookies, constant-time `X-Moss-CSRF`, `CORP`/`COOP`, and strict `script-src 'self'` CSP.
  - The local token lives at `<state>/daemon/web-token` (`0600`), blocked from all agents/workers/subtasks, and `cc-moss moss web` fails closed inside agent roles or Moss home directories.
  - The server registers **zero Web approval write routes**—Step-Up, Ask, and skill proposals are approved exclusively by the Owner in Slack. Settings already owned by the macOS app are never duplicated; only 3 exclusive runtime switches (Cron jobs, `slack.join_intro`, and local token rotation) appear in the sidebar footer drawer.

## The menubar app

On a Mac, cc-moss also comes with an app that lives in the menu bar. It has the same version as the command line and
ships in the same release, and it does all its reading and writing through the `cc-moss` command; it never touches the
registry itself. It needs macOS 14 or newer. Linux has the terminal edition only, with every command above.

<table>
  <tr>
    <td width="42%"><img src="assets/app-panel.png" alt="The menubar app's session panel"></td>
    <td width="58%"><img src="assets/app-mo.png" alt="Mo with its message box"></td>
  </tr>
  <tr>
    <td align="center"><sub>The panel: sessions by project, stopped ones back in one click</sub></td>
    <td align="center"><sub>Mo knocks when a session needs you</sub></td>
  </tr>
</table>

### Install, update, uninstall

| You want to… | Do this |
|---|---|
| Install the app | `cc-moss install`: after asking, it copies `cc-moss.app` to `~/Applications` and opens it (`--skip app` leaves it out) |
| Update | `cc-moss update`: the command line and the app move to the new version together; a running app quits first and opens again afterwards |
| Uninstall | `cc-moss install --uninstall`: quits and deletes the app and its Open at Login item, after asking separately |

The Homebrew install and the macOS release downloads both carry the app; a source install (`cargo install`) does not.
`cc-moss doctor` tells you which version the app is and where it lives.

The first time it opens, a short welcome walks you through: setting up the terminal side (hooks, built-in assistant skills "Let assistants manage sessions", tmux, and the prompt—the same set as `cc-moss install`, in one click), Open at Login and notifications, the terminal you use, whether Mo should come out, and the panel shortcut along with drag-to-Settings permission cards for Accessibility and Full Disk Access. Every step can be skipped, and Settings › About shows the welcome again.

<p align="center">
  <img src="assets/app-welcome.png" alt="The first page of the welcome" width="70%">
</p>

### The menu bar icon

The icon is cc-moss's infinity loop, and it follows your sessions: one working, one waiting for you, one that stopped,
you can tell at a glance. "Needs you" wins over "stopped", which wins over "working". In Settings › Menu Bar:

- **Show**: the icon alone, or the icon and a number (how many need you; if none, how many stopped; if none, how many
  are working).
- **Motion**: on, the icon moves while a session works or needs you, for about 1–2% CPU. Off, it stays still and only
  changes when the state does, for free.

### The panel

Click the menu bar icon, or tap Control twice anywhere, and the panel opens. Opening the app again while it runs
(Spotlight, `open -a cc-moss`, or its Dock icon when that's showing) opens the panel too. So does the link
`cc-moss://panel`; add `/sessions`, `/queue` or `/moss` to land on that page, handy in Shortcuts or a launcher.

Down the left is a side rail: Sessions (⌘1), To Do (⌘2, with a count of what's left) and Moss (⌘3). The gear at the
foot of the rail is the app's menu, in the order a Mac app's own menu has: About cc-moss (with the version), Check for
Updates… (Update to x… when there's a new version: it runs `cc-moss update` in your terminal, and the gear gets a
small dot); Settings… (⌘,); User Guide and Report a Problem; and Quit cc-moss (⌘Q). ⌘R refreshes any time. Along the bottom are New Session on the left and, on the right, the selected
session's main action (Open, Bring Back and so on, with a ↵), on the Sessions page only.

When a newer version is out, a light bar sits on top of the Sessions page: "cc-moss 0.3.2 is ready to install", with
See what's new (that version on the website's changelog) and Update (the same `cc-moss update` in your terminal). Its ×
hides it for that version only; a later one shows again, and it goes once the app runs that version. Mo says it once
per version too, in a bubble with Update and Later, by the rules all its bubbles follow (only when Mo is on and in
view, never while it's resting or the panel is open, and after whatever it's already telling you). After an upgrade,
the first time you open the panel shows what the new version brings (its headline and up to three highlights, from
the changelog the app carries), once. A fresh install shows nothing. The app looks for a new version about 30 seconds
after it starts, when you open the panel, and every 6 hours, at most once in 6 hours; with `[update] check = false`
it never does and shows none of this (Settings › About still checks when you ask).

The panel picks its height as it opens, by how many sessions you have: shorter for 4 or fewer, medium for 5 to 9,
and for 10 or more 70% of the screen's height (between 720 and 900 points). It keeps that height while it's open.
Live updates stream through `cc-moss events --follow --json` (with exponential-backoff reconnect and automatic fallback for older CLIs) alongside filesystem notifications, eliminating idle periodic polling fan-out; Accessibility trust polling stops automatically once granted, and Moss status refreshes share a single-flight channel. Press ⌘R anytime to refresh immediately.

#### The Sessions page

Across the top sits a 5-state filter bar (**All, Needs you, Working, Waiting, Interrupted**), cycled with Tab / ⇧Tab. Whenever a running session needs your input—even mid-turn—it classifies as **Needs you** ahead of **Working** and surfaces automatically in a pinned **Needs you · N** triage section right below Pinned and above project groups, ranked by `permission > question > input` with clear labels: **Needs your OK**, **Has a question**, or **Waiting for your reply**. Other sessions group by project, with git worktrees marked. Typing searches (see below). Moss isn't in this list; it has a page of its own (see [Talking to Moss](#talking-to-moss)).

**Active-task corner badges.** When a running session has active sub-tasks, scheduled tasks, or background tasks (from `ls --json` `active_tasks`), its status icon overlays a cutout corner badge at the bottom right (priority: **sub-task > scheduled task > background task**). Hovering or using VoiceOver shows plain-language counts (for example, "2 sub-tasks running"). Archived and stopped sessions hide badges.

When something doesn't work (bringing back, restarting, archiving, moving into tmux, replying…), a notice slides up at
the bottom of the panel: what happened in plain words, what you can try, and Copy Details; while Moss is running there's
also Ask Moss to Fix It, which sends Moss the action, the session and the reason and switches to the Moss page, where
it looks into it and still asks before changing anything.

On a stopped session, Return brings it back: the same conversation, in tmux, exactly like `cc-moss restore`. When
several stopped at once (after a restart, say), a "2 sessions stopped" strip at the top has a Bring All Back button.
Sessions that stopped more than a week ago are folded under "Stopped earlier", and Stop Reminding sends any of them away
for good.

On a session you can open, Return opens it in your chosen terminal, straight into the session. Terminal (the default),
Ghostty (recommended), **Rex** (`Rex.app`), iTerm2, WezTerm, Kitty, and Alacritty are supported; pick yours in Settings › General. When opening in a Rex tab, cc-moss checks whether Rex's active session is a remote host and safely falls back to opening a new local Rex session (`new session running`) so local commands are never sent to a remote SSH session. Using another terminal? ⇧⌘C copies the command for you to paste.

**Panel-wide keyboard shortcuts and searchable command palette (⌘K / ⌘⇧P).** Root-level keyboard routing (guarded against active IME composition and standard text-editing shortcuts `⌘C/V/X/A/Z`) works consistently across Sessions, the inline reply line, To Do, and Moss (both Steward and Host modes). Press **⌘K** to open a searchable action palette for the selected session floating centered near the top of the panel (with fuzzy and pinyin matching; opens the global palette when nothing is selected or on other pages); press **⌘⇧P** from any page for the global command palette in the same top-centered overlay—Jump to Needs You, New Session (`⌘N`), Bring All Back, End and Archive, Refresh List (`⌘R`), Open Web Console (`⌘O`), Open Moss in Terminal, Switch Assistant, Sync Assistant Skills, page jumps (`⌘1`/`⌘2`/`⌘3`), and Open Settings (`⌘,`). Plain **⌘P** (without Shift) stays dedicated to Pin / Unpin on the Sessions page.

**Pins.** Point at a session and a pin shows after its name; click it to pin the session. ⌘P does the same, and so
does Pin under ⋯. Pinned sessions sit at the top under Pinned; click the pin again to unpin. Pins are kept by the app
on this Mac, and drop off by themselves when a session is closed or gone.

**The row's buttons.** Point at a session and its buttons appear at the end of the row, from left to right: Send a
Message, Open (Bring Back for a stopped session) and Rename, then ⋯ for the rest: write a note, copy the command or
the folder path, stop reminding, pin. Send a Message and Rename are there for sessions in tmux that are working or
waiting. A session outside tmux gets Move into tmux in front (see
[Moving a session into tmux](#moving-a-session-into-tmux)): it's dimmed while the session works or asks you
something, and pointing at it says why; clicking it says what will happen and waits for your OK. Right-click a
session or click ⋯ for the full menu right beside the row, or press ⌘K for the searchable action palette floating centered near the top of the panel.

**Reply right in the list.** Click a session waiting for your reply and a line opens under it, already holding
Claude Code's own suggestion for your next message (the dim text in its terminal). The suggestion stays grey until
you edit it, press an arrow key or click it; to write something else, just type over it. Return sends, ⇧Return
starts a new line, Esc closes it, and ↑ ↓ jump to the previous or next session waiting on you. Once sent, it says
"Sent to X." and opens the next waiting session; when there are none, it stays on the row you just answered (which
may have moved as its state changed; the list follows it). A busy session gets the line too, saying "It's busy; this
waits until it's done", without a suggestion. The line is locked while it sends; if sending fails, your text stays
and the reason shows under it. When the line can't open, it says why: the session isn't in tmux (with Move into
tmux → when it can move), or it stopped (bring it back first). Sessions asking for your OK or a choice are answered
in To Do.

**Search.** Typing searches, and the results are one ranked list: names that start with what you typed first, then
word starts or initials, then anywhere in the name, then the folder, the note and the last thing you said; among
equals, the most recently active first. Every word you type has to match. Matched letters in a name are highlighted;
a session found by its folder, note or last message says so under it ("in path: …", "note: …", "last said: …").
Abbreviations and pinyin initials work too: `ar` finds api-review, and `jkps` or `jiekou` finds 接口评审.
Sessions closed in the last 30 days are searched as well and listed under Closed, where Bring Back starts one again
right where its conversation left off. When nothing matches, it says No match for "…", with Ask Moss →.

| Key | What it does |
|---|---|
| Typing | Search sessions |
| ↑ ↓ | Move the selection |
| ↵ | Open the selected session; bring it back if it stopped |
| Tab / ⇧Tab | Cycle the 5-state filter: all, needs you, working, waiting, interrupted |
| ⌘1 / ⌘2 / ⌘3 | Sessions, To Do, Moss |
| ⌘K | Searchable action palette for the selected session, floating centered near the top of the panel; type to filter, ↑ ↓ and ↵ to run (right-click and the ⋯ menu anchor beside the row). Opens the global palette when nothing is selected or on other pages |
| ⌘⇧P | Global searchable command palette, floating centered near the top of the panel from any page (Sessions, To Do, and Moss Steward/Host mode): Jump to Needs You, New Session, Bring All Back, Open Web Console, Switch Assistant, Sync Assistant Skills, and more |
| ⌘O | Open the local Web Console (available when Moss runs in Host mode) |
| ⌘N | New session: a name and a folder |
| ⌘E | Send a message: types it into the session's terminal for you, with Claude Code's suggestion already filled in; Return for a new line, ⌘↩ sends (a session outside tmux gets a note instead) |
| ⌘P | Pin or unpin (Sessions page only, without Shift; separate from ⌘⇧P) |
| ⇧⌘C | Copy the command (for a stopped session, the restore command) |
| ⌘R | Refresh |
| ⌘, | Settings |
| Esc | Step back: close the form, the menu, a confirmation, the filter, the search, then the panel |
| ⌘Q | Quit the app |

Notes, renames and messages are typed right in the panel and go through `cc-moss note` and `cc-moss send`; a rename
simply types `/rename <new name>` into the session for you. That works on an idle session too: the panel and the
tmux name follow at the next refresh (see [Session names](#session-names)).

### Notifications and Mo

The app tells you when a session needs you (a permission prompt or a question), when one stops, and when a stopped one
is back. "Turn finished" is off by default: every turn ends with one, so it gets chatty. Settings › Notifications picks
which of these you hear about, and **who tells you**:

| Choice | What happens |
|---|---|
| Automatic (default) | Mo, while it's on your desktop; otherwise Notification Center |
| Notification Center | Always Notification Center; Mo only shows it on its face |
| Mo | Only Mo, even when it's tucked away at the edge |

Each alert comes from one place only: never a banner and Mo saying the same thing. The same alert from the same session
within 30 seconds counts once, and while the panel is open nothing pops up, since it's all in front of you already.

**After a restart**: sessions that stopped while your Mac restarted, or while the app wasn't running, are reported as
soon as the app starts ("3 sessions stopped"), and the panel brings them all back in one click.

**Mo** is a small graphite pebble that lives in a corner of your desktop: the infinity loop is its eyes, and the light
on its antenna shows what's going on. It stays in until you switch it on in Settings › Mo (the welcome asks too).

- Click it to open the panel. Drag it anywhere; near a screen edge it snaps to it.
- Right-click to keep it quiet for an hour, leave you be for today, hide by the edge with only its eyes showing, or
  clock off (hide).
- It comes in small, medium and large.
- **Interaction** sets how forward it is when something needs you: **Quiet** only makes a face, and you click it to
  see what's up; **Everyday** (the default) makes a face and murmurs a word or two, and hovering shows the rest;
  **Active** pops up the message right away, buttons and all.

<p align="center">
  <img src="assets/app-settings.png" alt="The Mo page in Settings" width="85%">
</p>

### Voice

Mo can make a sound too, under Settings › Mo › Voice:

- **Off** (the default): silent, faces only.
- **Chime**: a soft sound built into macOS, at most every 30 seconds.
- **Speak**: Mo reads the message title aloud, at most every 30 seconds. The voice is macOS's own speech synthesis,
  on your Mac, with nothing sent anywhere. Download a Premium or Enhanced voice in System Settings and it sounds far
  more natural.

### Settings

| Page | What's there |
|---|---|
| General | Open at Login, interface language, appearance (System, Light, Dark), default agent for new sessions (Claude Code / Antigravity), whether new sessions work on their own (bypass), **Assistant skills** (sync status and one-click Update without overwriting custom versions), workspace, the terminal sessions open in (including Rex), new tab or new window |
| Shortcuts | The shortcut for the panel; short names to type in a terminal (open the session list, start a session, bring stopped ones back…): click the keycap, type, Return saves, and it plays what the name does. Your own commands sit under the folded Your own; the same names as `cc-moss alias` (see [Aliases](#aliases)). The keys inside the panel |
| Menu Bar | How the icon shows, motion |
| Mo | On or off, size, interaction, voice |
| Notifications | Who tells you, answering questions here, what to tell you; a word when notifications are turned off |
| Permissions | Everything cc-moss asks macOS for, on one page: Accessibility, Full Disk Access, notifications, control of your terminal (Automation). Accessibility (dragging `cc-moss.app`) and Full Disk Access (dragging the symlink-resolved `cc-moss` CLI binary) show a drag card beneath the row so you can **drag the icon straight into System Settings**—the drag card itself carries no extra fallback button, while each permission row keeps its standard **Allow** button on the right to open System Settings directly; Full Disk Access status is unified across Welcome, Permissions, and Host Mode setup using the daemon CLI check (`host check --json`). When one is off and something uses it, a small dot shows beside the page |
| Moss | Moss's switch and status (how long it has run, how often it restarted), Moss backend switch (Claude Code / Antigravity, restarts automatically while preserving memory), permission mode (Steward / Host), macOS Documents TCC banner (see [Moss](#moss)); Daily checkup and Daily brief (see [Checkup](#checkup)); Let Moss search conversations; and whether the daemon is running, with Start when it isn't (see [The daemon](#the-daemon)) |
| Slack | Connection & OAuth (copy pre-filled manifest, open Slack Apps, connect/test/disconnect, Keychain locked banner), Identity & Access (`Owner`, Allow DMs, allowed member & channel ID lists), Presence & Forwarding (auto-route when away, away threshold, alert target, forward approvals), and the Remote Host Control kill switch (see [Slack local bridge](#slack-local-bridge)) |
| About | App and command line versions, software update, where the `cc-moss` program is, the one-switch Debug diagnostics toggle (pre-configured with 7-day auto-off and automatic redaction), Export Diagnostics, and the welcome again |

The search field at the top of the sidebar finds any setting.

**Shortcut**: tap Control twice, in any app. It needs cc-moss allowed once under System Settings › Privacy & Security › Accessibility; until then ⌃⌥M works. In Settings › Shortcuts you can switch to a key combination: click it and press a new one (it needs ⌃, ⌥ or ⌘, and you'll be told if another app has it).

**Workspace**: Claude works inside a folder. Pick one in Settings › General › Workspace and new sessions start there; otherwise they start in the folder you used last.

**Language**: the app and the command line share one interface language setting, so changing it on one side changes
both. Pick it in Settings › General, or run `cc-moss config set ui.language zh` (`en`, `zh`, or `auto` to follow the
system).

### Menubar app FAQ

**No notifications arrive**

macOS only sends notifications to an app in an Applications folder (`/Applications` or `~/Applications`).
`cc-moss install` puts it in `~/Applications`; if you moved it somewhere else, move it back. Still nothing? Check
notifications in Settings › Permissions: if they're turned off, click Open Settings and switch on Notifications ›
cc-moss.

**Double-tapping Control does nothing after an update**

cc-moss isn't signed with an Apple developer ID yet, so macOS sees each version as a new app: after an update
Accessibility stops working while System Settings still shows it ticked. The panel says "Allow Accessibility again" at
the top; click Allow and tick it once more (cc-moss clears the old entry first). Settings › Permissions does the same.

**Settings › About says "Versions differ"**

The app and the command line aren't the same version. The usual cause is running only `brew upgrade cc-moss`: Homebrew
updates the command line, and the app in `~/Applications` stays on the old version. Run `cc-moss install` once more to
bring the app along; from then on, `cc-moss update` moves both together.

**I chose Open, and the terminal did nothing**

The first time cc-moss opens a session in a terminal, macOS asks whether it may control that terminal. If you said no,
click Open Settings beside it in Settings › Permissions and switch it on under Privacy & Security › Automation, or press ⇧⌘C and paste the command yourself.

**The app can't find `cc-moss`**

It looks in the usual places (Homebrew, `~/.cargo/bin`, `~/.local/bin` and so on). If yours is somewhere else, choose it
in Settings › About › Command Line.

## How it works

```mermaid
flowchart LR
    CC["Claude Code"] -- "hooks: start · prompt · stop · end · needs you · tool done" --> H["cc-moss hook"]
    H --> DB[("registry<br/>SQLite")]
    A["claude agents"] -. "adopt sessions the hooks missed" .-> DB
    DB --> P["t · picker"]
    DB --> R["cc-moss restore"]
    R -- "claude --resume, one tmux session each" --> T["tmux"]
    P --> T
```

Each session gets a record in the registry with its Claude Code session id, folder, launch flags, process and tmux
session. A session that disappears without saying goodbye (a crash, a reboot, a killed terminal) is **interrupted**;
one you end on purpose is **closed** and never offered again. The hooks are built to stay out of the way: they finish in
a few milliseconds and do nothing at all if the cc-moss binary is gone. The one that waits is the one that catches a
question for answering elsewhere, and only while someone is taking questions; the terminal dialog stays usable meanwhile.

### Session events

Besides what things look like now, the registry keeps what just happened: a session started, began working, finished
its turn, needs you, was interrupted, ended, came back, was renamed or closed. Each is one numbered event, kept for 7
days. `cc-moss events --json` reads them in one shot (`--since <seq>` returns only newer ones), while `--follow` streams live events via native `kqueue` (macOS) / `inotify` (Linux) as line-delimited NDJSON with zero polling, and `--slot <target>` filters to a single session:

```sh
cc-moss events --json --since 42
# {"schema":1,"events":[{"seq":43,"slot_id":"…","name":"api","kind":"needs_you",
#   "detail":{"reason":"permission","message":"Claude needs your permission"},"at":"2026-10-16T08:00:00Z"}],"last_seq":43}

cc-moss events --follow --since 42 --slot api --json
# {"schema":1,"seq":43,"slot_id":"…","name":"api","kind":"needs_you","detail":{…},"at":"2026-10-16T08:00:00Z"}
```

For one-shot reads, pass `last_seq` back as `--since` next time; for `--follow`, consume one JSON object per line. `kind` is one of `started`, `working`, `finished`, `needs_you`, `renamed`,
`ended`, `interrupted`, `restored` and `closed`; events never hold your prompts.

**Needs you**: when Claude Code shows a permission prompt, asks a question or waits for input, it sends a notification
about 6 seconds later. cc-moss records `needs_you`, and the session's `attention` in `ls --json` becomes `permission`,
`question` or `input`. It clears by itself once you approve (the tool finishes), reply, the turn ends or the session
exits. Here cc-moss only takes note and never holds a prompt back; an answer only goes back to the session when you give one
elsewhere (see [Answering a session's questions from elsewhere](#answering-a-sessions-questions-from-elsewhere)). Claude Code currently reports
AskUserQuestion as a permission prompt too, so those questions show as `permission`.

The two hooks behind this (`Notification`, `PostToolUse`) came after 0.1.1, and the two that catch questions
(`PreToolUse`, `PermissionRequest`) in 0.3.0. Coming from an older version, `cc-moss doctor` says some hooks are
missing; run `cc-moss setup` once to add them. It adds just the missing ones and, as always, shows you the diff first.

### Protocol-first status layer and active background tasks

To give scripts, leader agents, and terminal backends one consistent machine-readable state, cc-moss resolves a unified **`ActivityState`** with explicit source provenance—added without breaking existing schema-1 fields in `cc-moss ls --json`, `cc-moss moss inspect --json`, and `cc-moss wait --json`:

```json
{ "state": "blocked", "reason": "permission", "source": "hook" }
```

- **Unified states and sources.** `state` is `idle`, `working`, `blocked` (always with `reason`: `permission`, `question`, or `input`), `done`, or `failed`; `source` names the winning layer: `hook`, `osc7501`, or `heuristic`.
- **Three-tier precedence (`Hook > OSC 7501 > Heuristic`).** Explicit lifecycle hooks win first. If `Hook::Working` goes stale for more than 120 seconds and fresher OSC 7501 or heuristic evidence disagrees, it demotes automatically rather than staying stuck as busy. OSC 7501 signals stay fresh for 300 seconds (tolerating up to 30 seconds of forward clock skew).
- **Fail-closed OSC 7501 validation.** The parser rejects oversized payloads (>1024 bytes, or >256 bytes decoded detail), too many pairs, unknown keys or states, malformed RFC 4648 base64, and all C0/C1/DEL control characters, line/paragraph separators, and Unicode BiDi override/isolate controls.
- **Session-scoped active tasks (`active_tasks`).** `cc-moss ls --json` includes `"active_tasks": { "background": 0, "subagent": 0, "cron": 0 }` per session:
  - `subagent`: counts active child subagents—recent `<session_id>/subagents/*.jsonl` activity for Claude, and `conversation_summaries.db` matched strictly along the `parent_id` chain for Antigravity so sibling sessions in the same folder never cross-attribute;
  - `cron`: counts session-level scheduled loops (Claude `/loop` and `CronCreate`, Antigravity `schedule`), strictly separate from Moss's global cron jobs;
  - `background`: counts active workload child processes from a single process-table snapshot, transparently traversing shells/wrappers while pruning persistent LSP, MCP, file-watcher, crashpad, and agent infrastructure helpers.

### What comes back

A session you never said a word to has nothing to bring back: however it exits (closed normally, crashed, its process
gone), it is closed rather than listed as stopped. Nothing is archived or deleted. A slash command or `!` command
counts as saying something, and a session with a name, or one whose conversation file can't be checked, is always
kept. After an update, the first look closes any such sessions an older version left as stopped.

`restore` resumes the same conversation (`claude --resume <id>`) in the same folder and replays safe allowlisted flags: `--permission-mode`, `--effort`, `--add-dir`, `--agent` and `--dangerously-skip-permissions`. Ordinary recovery does not replay the old `--model`; Claude Code restores the conversation's selection. Only explicit `--provider-default` selects the current channel model. Secret-looking argument values are neither stored nor replayed, and system prompts are not automatically carried over.

The configuration source must be known and safe to replay. Newly captured `--mcp-config`, `--strict-mcp-config`, `--settings` and `--setting-sources` leave blocking markers containing only their names. Unverifiable argument structure also blocks recovery instead of silently dropping the source and starting anyway. Older Unknown records do not fall back to a guessed default, and previously polluted Explicit records are not automatically corrected. Preserving the source is not a guarantee that MCP servers can connect.

**Zero-trust `[restore]` policy rules and external sandbox detection.** To tighten which folders and flags may replay during recovery, configure `[restore]` in `config.toml` (all keys are also supported by `cc-moss config get/set`):

- **Directory allow/deny rules (`allowed_dirs`, `denied_dirs`).** Accepts absolute or `~/...` paths (rejecting `..` and control characters). When `allowed_dirs` is non-empty, only sessions inside those folders (or their subtrees) may restore; `denied_dirs` always overrides `allowed_dirs`. Blocked directories fail closed with reason code `restore_dir_denied` and are pre-filtered during `[host] auto_restore_on_boot` so they never consume `auto_restore_limit` slots.
- **Permission-bypass policy (`bypass_policy`).**
  - `allow` (default, backwards-compatible): keeps original bypass flags on restore;
  - `strip`: always strips `--dangerously-skip-permissions` and `--permission-mode bypassPermissions` on restore (and suppresses automatic bypass injection for Antigravity);
  - `only_in_sandbox`: keeps bypass flags only when an external container or sandbox is detected, stripping them on bare hosts.
- **Flag overrides and hard security floor (`extra_keep_flags`, `drop_flags`).** `drop_flags` always strips listed flags (overriding both the built-in allowlist and `extra_keep_flags`). `extra_keep_flags` preserves additional safe flags, but can **never** bypass the hard security denylist (`--print`/`-p`, `--prompt`, `--resume`/`-r`, `--continue`/`-c`, `--session-id`, `--conversation`, `--fork-session`, `--mcp-config`, `--strict-mcp-config`, `--system-prompt*`, `--settings`, `--setting-sources`, `--name`/`-n`, `-C`/`--dir`/`--cwd`, `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`) or secret-hint filtering (values matching `sk-`, `key`, `token`, `secret`, or containing control characters are always dropped).
- **Read-only external sandbox probe.** cc-moss checks `/.dockerenv`, `/run/.containerenv`, a bounded read of `/proc/1/cgroup`, and standard container environment variables (`CODESPACES`, `REMOTE_CONTAINERS`, `APP_SANDBOX_CONTAINER_ID`, `KUBERNETES_SERVICE_HOST`, `container`) with zero subprocesses or privileged calls. The result is reported in `cc-moss doctor --json` under `"sandbox": {"detected": bool, "kind": …, "signals": […]}`.

## How it compares

| | Brings back Claude conversations | Knows which session was where | After a reboot |
|---|:---:|:---:|:---:|
| `claude --resume` / `--continue` | one at a time, you pick | no | by hand, per session |
| tmux-resurrect / continuum | no (restores panes and shells) | panes only | yes |
| **cc-moss** | all interrupted ones, in one go | yes: name, folder, notes | one command |

They also combine: cc-moss runs inside tmux, so resurrect can keep your other panes while cc-moss looks after Claude.

## Find sessions by what was said

When a session's name and notes don't ring a bell, find it by something said in it:

```sh
cc-moss find refund logic
cc-moss find 退款 --json
```

- It looks in what you typed and in the replies' text, not in tool input or output, nor in `!` commands and their
  output. Case doesn't matter, and any
  piece of a word works, Chinese included; type at least two characters.
- It runs on your Mac only: offline, and no model sees it. The daemon keeps an index (`search.db`, see
  [Privacy](#privacy)) so something said a moment ago is found within seconds; building it the first time reads
  every transcript, which takes from a few seconds to a minute.
- One result per session: the latest short piece that mentions it (about 160 characters, keys masked), newest first,
  10 by default. When the search doesn't finish within a second, or the index is still being built, it says so
  rather than reporting nothing.
- In the menubar app's session search, when no name or note matches, an "In what was said" group shows these.
- Asked to find a session, Moss looks at names, folders and notes only. Turn on "Let Moss search conversations" in
  Settings › Moss (`[moss] search_history = true`, off by default) and it searches the same way through the daemon,
  and tells you the matches come from your conversations; the few words it finds go to the model with your
  question. Moss can't read the index itself.

## Debug Mode and Diagnostics

You don't need to keep debug logging on day to day. cc-moss keeps a lightweight anomaly guard running quietly in the background, and when something is hard to reproduce you can turn on Debug Mode for a bounded window—it turns itself back off automatically so logs never fill your disk.

- **Where logs live:** `~/Library/Logs/cc-moss/` on macOS, and `~/.local/state/cc-moss/logs/` on Linux (readable only by you).
- **Two size caps:**
  - **Always-on anomaly guard** (on by default): records unexpected errors, warnings, and failure clues, capped at **5 MiB** with automatic rotation.
  - **Debug Mode** (opt-in): captures detailed per-module traces and timelines, defaults to a **7-day TTL** (auto-off when it expires), and is capped at **50 MiB**.
- **Automatic redaction:** secrets, tokens, Authorization headers, and URL credentials are scrubbed before anything hits disk or enters a bundle, and raw private messages are omitted by default. The local Web Console doesn't duplicate debug switches in its UI—it only forwards redacted client runtime errors and unexpected disconnects passively to the local daemon.

### One-click export in the menubar app

Open **Settings › About** to flip the single **Debug diagnostics** switch (everything is pre-configured to best practices: 7-day auto-off, redacted metadata only, 50 MiB cap), or click **Export Diagnostics…** under Help. From any page in the panel, press **⌘⇧P** to open the command palette and run:

- **Export Diagnostic Bundle:** creates a `.zip` archive combining recent Apple `OSLogStore` entries, the Flight Recorder log, `cc-moss doctor` output, and redacted state snapshots.
- **Copy 24h Summary:** copies a plain-text overview of the last 24 hours of anomalies and counts straight to your clipboard.

### CLI commands

```sh
cc-moss debug on [--ttl 7d] [--modules slack,courier] [--include-snippets]
cc-moss debug status
cc-moss debug off
cc-moss debug tail [--component daemon] [--trace <id>] [--follow]
cc-moss debug report [--since 24h] [--save]
cc-moss debug bundle [--since 24h]
cc-moss debug collect --hosts host-a,host-b [--since 24h] [--bundles]
cc-moss debug clean [--include-bundles]
```

- `debug on` enables Debug Mode with an optional auto-expiry (`--ttl`, default `7d`) and module filter (`--modules slack,courier`). Add `--include-snippets` only when you need short redacted excerpts while reproducing an issue.
- `debug status` and `debug off` inspect the active window or return immediately to the always-on anomaly guard.
- `debug tail` filters structured logs by `--component` or `--trace`, with `--follow` for live streaming.
- `debug report` prints a summary for the time window (default `24h`; add `--save` to write it to a file), and `debug bundle` builds a complete `.zip` diagnostic bundle.
- `debug collect` gathers 24h summaries across machines over SSH (for example `--hosts host-a,host-b`), with `--bundles` to pull each host's diagnostic archive as well.
- `debug clean` removes rotated debug logs; add `--include-bundles` to clear older `.zip` bundles too.
- **One-off environment override:** set `CC_MOSS_DEBUG=1` (all modules) or `CC_MOSS_DEBUG=slack,courier` (specific modules) for a single command or process without changing your config.

## Privacy

cc-moss runs locally and sends nothing about you anywhere. It keeps:

- `~/.local/state/cc-moss/registry.db`: for each session, its id, name, folder, launch flags, process id, multiplexer handle (tmux or experimental rex), validated OSC 7501 status,
  your notes, and the first 200 characters of your latest prompt (shown in the picker); plus the last 7 days of
  session events, without prompts (a permission prompt's text is kept to 200 characters).
- `~/.local/state/cc-moss/hook.log`: hook errors, capped at 1 MB.
- `~/.local/state/cc-moss/daemon/`: the daemon's status, heartbeat, logs, non-secret Slack runtime files (`slack-status.json`, in-flight turns `slack-pending.json`, active Owner DM thread `slack-owner-dm-thread.json`, and locally cached bot avatar `bot-avatar.*`), and local Web Console auth token `web-token` (`0600`, macOS), each log capped at 1 MB.
- `~/Library/Logs/cc-moss/` (macOS) or `~/.local/state/cc-moss/logs/` (Linux): the always-on anomaly guard (5 MiB cap) and opt-in Debug Mode logs and diagnostic bundles (50 MiB cap, 7-day default auto-off); redacted automatically before writing, with zero secrets or raw private messages (see [Debug Mode and Diagnostics](#debug-mode-and-diagnostics)).
- `~/.local/state/cc-moss/desktop/presence.json`: local presence hint written by the menubar app (screen-locked or idle state for Slack presence routing; no keystrokes are logged).
- `~/.local/state/cc-moss/moss/`: [Moss](#moss)'s home: its persona, roles, decisions, daily journal, memory, knowledge base, contacts, local FTS5 index `brain.db`, the session overview it
  reads, your conversation with it in `chat.jsonl` (the older part set aside past 2,000 lines), and its Todos Kanban `todos/`, scheduled jobs `cron/`, managed user skills `skills-user/`, deliverables `outbox/`, and inbound `media-inbox/` (macOS).
- `~/.local/state/cc-moss/audit.jsonl`: what Moss did for you and what `cc-moss adopt` moved: when, what, on which
  session and how it went; readable only by you.
- `~/.local/state/cc-moss/asks/`: questions sessions are waiting on (the questions and options, or the first 300
  characters of what a tool wants to do) and their answers; deleted an hour after they expire.
- `~/.local/state/cc-moss/update.json`: when cc-moss last looked for a new version, and what it found.
- `~/.local/state/cc-moss/search.db`: the index for finding sessions by what was said in them
  ([`cc-moss find`](#find-sessions-by-what-was-said)): only what you typed and the replies' text, never tool input or
  output, `!` commands and their output, thinking or attachments; keys and tokens in the common formats are masked before
  they are stored (as in [previews](#answering-a-sessions-questions-from-elsewhere)), and so are the values of passwords
  and keys (`DB_PASSWORD=…`, `"api_key": "…"`), the password in a URL and the body of a private key block, which
  can't catch every secret;
  a session's words go when the session is deleted, and are overwritten in the file.

The state folder is readable only by you. It reads Claude Code's and Antigravity's own session files and runs `claude agents`, `ps` and
`tmux` on your machine. By default it goes online in two places, plus one opt-in integration:

- **The version check.** At most once a day, when you open the picker or run `doctor`, cc-moss asks
  `https://github.com/larrykoo711/cc-moss/releases/latest` where it points: one plain HTTPS request with `curl`, which
  carries nothing about you, your sessions or your machine. It runs in the background and gives up after 3 seconds.
  The menubar app asks the same question through `cc-moss update --check`, at most once every 6 hours (a little
  after it starts, when you open the panel, and on a 6-hour timer). The hooks and `ls --json` never go online. Turn it
  off with `[update] check = false` in the config file (the app follows it too) or `CC_MOSS_NO_UPDATE_CHECK=1` (the
  terminal only); `cc-moss update` still works when you run it yourself.
- **Installing things you agreed to:** the tools in `cc-moss install`, and a new version in `cc-moss update`.
- **Optional local Slack bridge:** off by default. Only if you connect your own Slack App in Settings › Slack or via `cc-moss slack connect`, the daemon connects straight from your Mac to Slack over Socket Mode (zero relay server; tokens stay in macOS Keychain).

[Moss](#moss) is an always-on session powered by whichever backend you choose (Claude Code or Antigravity): it talks to Anthropic, Google, or your configured API provider using your local account, like any session you start,
and sends nothing while it waits. In Steward mode it can't read other sessions' conversations unless you turn on "Let Moss search
conversations" in Settings › Moss (`[moss] search_history = true`, off by default): then it searches for what you ask,
and a short piece of each match goes to the model with your question. If you don't want it, run `cc-moss moss stop`.

## Configuration

Optional, in `~/.config/cc-moss/config.toml`:

```toml
[claude]
permission_mode = "bypass"   # new sessions start in bypass mode; "default" asks before each step
default_args = ["--model", "opus"]   # added to every `cc-moss new` (claude)
# config_dir = "~/.claude-work"   # if you set CLAUDE_CONFIG_DIR in your shell: the folder Moss must stay out of
#                                   (the daemon starts without your shell; `cc-moss doctor` warns when they differ)

[agy]
permission_mode = "bypass"   # `cc-moss new --agent agy` starts in bypass mode; "default" asks before each step
default_args = []            # added to every `cc-moss new --agent agy`
# config_dir = "~/.gemini"   # if you set GEMINI_CONFIG_DIR in your shell

[naming]
host_prefix = true        # default: name tmux sessions <host>_<name>, handy when you ssh between machines

[tmux]
socket = "work"           # a tmux -L name or a socket path; the default server if unset

[ui]
icons = "auto"            # Nerd Font icons: "auto" (when starship is loaded), "nerd" or "text"
language = "auto"         # "auto" (your system language), "en" or "zh"

[update]
check = true              # look for a new cc-moss (picker and doctor once a day, the app every 6 hours); false turns it off

[ask]
enabled = true            # questions a session asks can be answered elsewhere too (CLI, app, Slack); does nothing while nobody takes them
wait_secs = 300           # how long to wait for an answer from elsewhere (1–590); the terminal stays usable meanwhile

[moss]
enabled = true            # keep Moss running (macOS); false turns it off, which is what cc-moss moss start|stop change
backend = "claude"        # Moss's agent backend: "claude" or "agy" (mutually exclusive; restart Moss after changing)
mode = "steward"          # autonomy mode: "steward" (default, sandboxed) or "host" (full remote control)
digest = true             # tell Moss when sessions drop or finish; false keeps it out of that
actions = true            # Moss may ask the daemon to do what a checkup finds; false: it only says what to do
daily_checkup = true      # a checkup once a day
daily_brief = true        # the daily brief alerts you; false: only when you need to decide
search_history = false    # let Moss search what was said in your sessions (what it finds goes to the model)

[host]
prevent_sleep = false        # keep this Mac awake via caffeinate while the daemon runs (no sudo)
auto_restore_on_boot = false # automatically restore interrupted sessions once after a restart (opt-in for always-on Macs)
auto_restore_limit = 8       # maximum interrupted sessions to auto-restore on boot (1–32)

[restore]
allowed_dirs = []            # when non-empty, only absolute or ~/... directories (and subtrees) here may restore, e.g. ["~/work"]
denied_dirs = []             # directories (and subtrees) blocked from restore; always overrides allowed_dirs
bypass_policy = "allow"      # "allow" (default), "strip" (drop bypass on restore), or "only_in_sandbox" (keep only inside containers/sandboxes)
extra_keep_flags = []        # extra safe flags to preserve on restore (never overrides hard security denylist or secret filters)
drop_flags = []              # flags always stripped on restore (overrides built-in allowlist and extra_keep_flags)

[multiplexer]
backend = "tmux"             # user-session multiplexer backend: "tmux" (default) or "rex" (experimental opt-in; Moss stays on isolated tmux)
# rex_server = ""            # optional `rex -S <server>` label or address

[sessions]
default_agent = "claude"  # default agent for `cc-moss new` when `--agent` is omitted: "claude" or "agy"
archive_after_days = 30   # archive sessions that ended and saw no activity for this many days; 0: off

[slack]
enabled = false           # off by default; requires Keychain tokens via `cc-moss slack connect` or Settings › Slack
owner_user_id = ""        # bound Slack Owner Member ID (U.../W...); empty means fail-closed deny all
allow_dm = true           # allow authorized users to DM Moss
allowed_user_ids = []     # extra allowed Slack User IDs; empty means Owner only
allowed_channel_ids = []  # allowed Slack Channel/Group IDs (C.../G...); empty refuses all channels
alert_target = ""         # proactive alert Channel ID; empty routes to Owner DM
home_channel_id = ""      # optional Channel/Group ID (C.../G...) for routine updates, daily briefs, and alerts; empty falls back to alert_target → Owner DM
quiet_hours = ""          # optional 24-hour quiet window (HH:MM-HH:MM, e.g. 23:00-08:00) holding routine check-ins overnight; empty turns it off
presence_route = true     # in Steward mode, route alerts to Slack only when Mac is away/locked
away_after_minutes = 10   # inactivity minutes before presence becomes away (1–240)
forward_ask = true        # forward session questions/permissions in Steward mode (Host mode always forwards)
allow_host_commands = false  # independent kill switch for remote Host commands (requires Owner + moss.mode = "host")
join_intro = false           # send a short intro when joining a newly allowlisted channel

[web]
enabled = true               # run the embedded loopback-only Web Console inside the daemon
port = 17420                 # loopback port (1024–65535)
auto_open = false            # automatically open the console in a browser on daemon startup
```

You can also change the interface language and common settings without opening the file: `cc-moss config set ui.language zh` (`auto` follows the system again), and `cc-moss config get ui.language` shows the current value. With `--json` you get `{"schema":1,"ok":true,"key":"ui.language","value":"zh"}`; errors look like `{"schema":1,"ok":false,"code":"unknown_key","error":"…"}` (`code` can also be `bad_value` or `config`).

<details>
<summary>Environment variables</summary>

| Variable | Effect |
|---|---|
| `CC_MOSS_LANG` | `en` or `zh`, overrides `[ui] language` and the system language |
| `CC_MOSS_CONFIG` | Path to the config file |
| `CC_MOSS_STATE_DIR` | Where the registry lives (default `$XDG_STATE_HOME/cc-moss` or `~/.local/state/cc-moss`) |
| `CC_MOSS_TMUX_SOCKET` | Same as `[tmux] socket` |
| `CC_MOSS_SLOT_ID`, `CC_MOSS_SESSION_ID`, `CC_MOSS_SESSION_NAME` | Injected into managed sessions by `new`/`restore`/`restart` for `whoami` and anti-hijack verification |
| `CC_MOSS_REX_BIN` | Optional path to the `rex` binary for the experimental `rex` backend (defaults to `PATH`) |
| `REX_BLOCK`, `REX_SESSION` | Read inside Rex terminals by `hook` and `whoami` to locate the current block/session |
| `CC_MOSS_NO_UPDATE_CHECK` | `1` turns off the daily version check, like `[update] check = false` |
| `CC_MOSS_DEBUG` | Temporary debug logging override: `1` for all modules, or a comma-separated list such as `slack,courier` |
| `CLAUDE_CONFIG_DIR` | Where Claude Code's `settings.json` is (default `~/.claude`) |
| `GEMINI_CONFIG_DIR` | Where Antigravity (`agy`) keeps its config (default `~/.gemini`; hooks live at `<dir>/config/hooks.json`) |
| `ZDOTDIR`, `STARSHIP_CONFIG`, `XDG_CONFIG_HOME` | Respected when finding `.zshrc`, the starship config and `~/.config` |
| `NO_COLOR` | Plain output |

Chinese locales, including Traditional Chinese ones, use the Simplified Chinese interface.

</details>

## FAQ

**`t: command not found` after installing.** `t` lives in `~/.local/bin`, which has to be on your PATH. zsh users just
open a new terminal (`cc-moss install` added it in `~/.zshenv`); in other shells add
`export PATH="$HOME/.local/bin:$PATH"` to the startup file. `cc-moss doctor` says what is missing.

**I use bash or fish.** `cc-moss install` still sets up the hooks, tmux and the starship config, and leaves your shell
files alone: add starship's init line for your shell yourself if you want the prompt. `t` and your other aliases are
plain commands and work in bash and fish too, as long as `~/.local/bin` is on your PATH.

**After upgrading, `doctor` says some hooks are missing.** The new version adds hooks so it can tell when a session
is waiting for you, and so its questions can be answered from elsewhere. Run `cc-moss setup`: it adds only the missing
ones and leaves everything else alone.

**Something isn't being tracked.** Run `cc-moss doctor`: it checks the hooks, tmux, the prompt and the tools, and says
how to fix each one.

**I use several machines.** Each machine has its own registry. With `host_prefix` (the default), tmux sessions are named
`<host>_<name>`, so you can tell them apart over ssh.
