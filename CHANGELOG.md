# Changelog

All notable changes to cc-moss are recorded here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, minor versions may change behaviour.

## [Unreleased]

## [0.4.0] - 2026-12-10

### Added

- **Apple Developer ID code signing & notarization on macOS.**
  - Release builds now sign both `cc-moss.app` (`io.github.larrykoo711.cc-moss`) and the `cc-moss` CLI binary (`io.github.larrykoo711.cc-moss.cli`) with Hardened Runtime, secure timestamp, and AppleEvents entitlements, notarize both via Apple Notary service, and staple the ticket onto `cc-moss.app`. macOS permissions (Full Disk Access, Accessibility, Automation) granted once now persist across future in-place upgrades.
- **Dual coding assistant support (`claude` and `agy`) with dual-mode Moss (`steward` / `host`).**
  - First-class support for Google Antigravity CLI (`agy`) alongside Claude Code, exclusive Moss backend switching, Slack App OAuth Agent bridge with human-like voice, and macOS TCC readiness guardrails.
- **Moss Digital Teammate upgrade (dual-plane isolation, rich Slack delivery, layered memory, 0-Token patrol, and defense-in-depth).**
  - Physical separation between Owner main brain (Plane A) and allowlisted channel workers (Plane B, 10-minute warm pool) with zero cross-channel/private leakage, Slack org/channel Topic/thread backfill, human-like `moss-voice`, Block Kit / Canvas / Markdown / HTML+PNG delivery routing, 3-tier prompt cache snapshots, `skills-user/` self-evolution with Slack Diff approval, `restart-sentinel` self-restart, Rust 0-Token background patrol & isolated Cron, untrusted content framing, 300s Fail-Closed Step-Up approvals, and ephemeral `NEEDS_GRANT` session grants.
- **Persistent 4-column Todos Kanban (`<state>/moss/todos/`) and `cc-moss moss todo` CLI.**
  - Advisory `flock` + `O_NOFOLLOW` atomic storage across `backlog` / `doing` / `review` / `done` with subtask steps, priority rails, session/artifact links, Worker/Subtask write refusal, and daemon-owned `patrol-status.json` / `workers-status.json` snapshots.
- **Embedded localhost Web Console (`127.0.0.1:17420`, `cc-moss moss web`, and macOS menubar "Open Web Console").**
  - Pure-synchronous Rust HTTP/SSE server inside the daemon (zero Tokio, zero runtime Node) with compile-time `rust-embed` static bundling, zero-trust loopback auth (`0600` `web-token`, `HttpOnly; SameSite=Strict` cookie, `X-Moss-CSRF`, `Host`/`Origin`/`CORP`/`COOP`/strict `script-src 'self'` CSP), Slack bot avatar local caching, and zero Web approval write routes.
  - Warm Moss Studio inset-canvas UI (`Overview`, `Todos`, `Knowledge` Memory & Persona card masonry with CallerScope perspective lens, `Contacts` & Channel Topics with audited private-notes reveal, read-only `Audit` table & board, machine-wide `Skills` table, live SSE updates, and 3 non-duplicated runtime switches).
- **Rex & Ghostty-inspired native craft, zero-polling events, zero-trust `[restore]`, OSC 7501 & pluggable `HostBackend`.**
  - macOS menu bar: `Rex.app` terminal support (with remote-session guard), Needs You triage section & 5-state assistant skills status, drag-to-settings permission onboarding with unified CLI Full Disk Access probing, global keyboard-first command palette (`⌘K`/`⇧⌘P`/`⌘P`/`⌘O`), streaming `EventFeed`, conditional parallel Moss refresh, and active background/subagent/cron task icon badges.
  - CLI & Core: zero-dependency `kqueue`/`inotify` watcher, `events --follow --slot`, `cc-moss wait` (`0/124/1`), `cc-moss skill {setup,status,show,remove}` with compact `SKILL.md`, dual-agent `CC_MOSS_SLOT_ID` anti-hijack & read-only `whoami`, zero-trust `[restore]` directory/flag/bypass policy rules & external sandbox probe, protocol-first `ActivityState` (`Hook > OSC 7501 > Heuristic`), centralized `tmux` layer (`HostBackend` trait + `TmuxBackend`), and opt-in experimental `RexBackend` (`[multiplexer]`).

## [0.3.17] - 2026-11-24

### Fixed

- **tmux sessions are no longer mis-labeled or mis-marked after a tmux server restart.** When a tmux server restarts,
  session ids start again from `$0`. Stale registry records from before the restart could stamp `@managed-by cc-moss`
  and old `@cc-moss-name` titles onto newly created unrelated sessions that reused those ids, or block newer live
  Claude Code sessions from updating their own title. cc-moss now verifies that the recorded Claude process is still
  alive and actually lives inside that tmux session's panes before setting either option, and automatically clears
  stale cc-moss marks from sessions that no longer hold a live cc-moss session (leaving other tools' `@managed-by`
  values untouched).

## [0.3.16] - 2026-11-23

### Added

- **cc-moss's tmux sessions now say that cc-moss manages them.** Each one carries the tmux session option
  `@managed-by cc-moss`, so other tools on the same tmux server can leave it alone. The `ta` session tool
  ([tmux-haha](https://github.com/larrykoo711/tmux-haha)) then only goes to such a session and never renames or closes
  it under Claude Code. Sessions already running from before the upgrade get the option the next time sessions are
  listed, without a restart. It is set on each session only, never globally.

## [0.3.15] - 2026-11-23

### Fixed

- **The menu bar app's session list refreshes fast again with many sessions.** Listing sessions (`cc-moss ls --json`,
  which the app runs on every refresh) started `ps` once or twice per session: with 89 sessions that was 186 `ps` runs
  and about 1.5 seconds. On macOS the liveness check now asks the kernel directly and writes the start time exactly as
  `ps` does, so recorded sessions still match; the same list now takes about 0.05 seconds. `ps` remains the fallback.
- **Sessions no longer show "the working directory could not be checked" by mistake.** The slow listing used up the
  working-directory checks' time budget, so many sessions came back unchecked. They are checked again, and a folder
  that is really gone is reported as such.
- **A stopped session's old process id is no longer read.** Restarting a session on its provider's default model read
  the launch arguments of whatever process now held a stopped session's old pid, and could refuse because of that
  other process's `--settings`. Only the session's own running process is read now.

## [0.3.14] - 2026-11-22

### Fixed

- **The menu bar app no longer uses CPU while its panel is closed.** Closing the panel only hid its window, and the
  turning "working" ring kept redrawing the whole panel 30 times a second: with a few sessions working, the app sat
  at around 40% CPU while nobody was looking. The ring now stops while the panel is closed (and with Reduce
  Motion), and when the panel is open it turns without redrawing the list.

## [0.3.13] - 2026-11-18

### Fixed

- **Two rows for one conversation can be managed separately.** Commands now accept the full record id (`id` in
  `cc-moss ls --json`), and ambiguous names show record ids when conversation ids cannot distinguish the rows.
  The app targets the selected record and asks for a CLI update when that capability is unavailable. If a record
  id is also another session's name, commands refuse rather than guess; use a unique tmux name instead.
  Stopped copies are not automatically closed just because another copy was used more recently: their working
  directories and settings sources may differ.

## [0.3.12] - 2026-11-14

### Fixed

- **Restoring a session from the picker opens it even when tmux was slow to answer.** When a session's start-up
  couldn't look up which tmux session it was in, it wrote that blank over what cc-moss already knew, and the picker
  then had nothing to open. What's known about the same pane is now kept.
- **After a rename, the terminal tab shows the new name first.** The tab's name changes before the tmux session's,
  so the two never disagree the other way round.

## [0.3.11] - 2026-11-14

### Fixed

- **`cc-moss doctor` finds Claude Code where sessions do.** It looked only on the PATH, so in a shell without
  `~/.local/bin` on it (an agent's, launchd's, an ssh command's) it said Claude Code was missing while sessions
  started fine. It now looks the way sessions are started: `CC_MOSS_CLAUDE_BIN`, the PATH, then where Claude Code's
  installers put it, and shows the path when it isn't the PATH's `claude`.
- **Updating cc-moss no longer leaves the daemon off.** When `cc-moss install` swapped in a new LaunchAgent while
  the old daemon was still shutting down, launchd refused the new one, and install took the departing one for it:
  it said the daemon was updated, and the daemon (with Moss's messages) stayed down until `cc-moss daemon start`.
  It now waits for the old one to be gone, and says the daemon is up only once it is running.
- **The menubar app comes back after an update.** Right after the old copy quit, macOS sometimes refused to open the
  new one (error -600) and the app stayed closed, while install still said it had restarted it. Install now tries
  again for a few seconds, and says it restarted the app only when it did.
- **Installing from a new shell doesn't rewrite the daemon's settings for nothing.** The folders fnm makes for each
  shell are left off the daemon's PATH, so they no longer pile up there or make every install restart it.

## [0.3.10] - 2026-11-11

### Changed

- **A session that went away is called "stopped" in English everywhere**, as in the rest of the app, instead of
  "dropped".

### Fixed

- **A session you pick up again after a restart isn't taken for a stopped one.** A session cc-moss found running,
  whose conversation was last written before the Mac started, was called stopped (and, with this version, would have
  been closed as one that never got a word). When cc-moss knows when the process started, that now decides.
- **A session Claude Code compacted while it sat idle no longer looks busy.** Claude Code writes its compaction
  summary as if you had said it, so cc-moss took the session for one still working: a restart queued for it waited
  for a turn that never ends. The summary no longer counts as the start of a turn.
- **Moss no longer stops on Claude Code's bypass warning.** The answer to the warning was in Moss's project settings,
  where Claude Code ignores it, so a fresh Moss could wait on the warning for days. It is now in Moss's local
  settings, every time.
- **When Moss is stuck on a question, it says so.** If Claude Code shows Moss a question it can't get past (a
  warning, a sign-in), `cc-moss moss status` and `cc-moss doctor` say what it is, and the Moss page shows a note with
  an Open Moss's window button instead of "Sending…". cc-moss never answers it for you. `cc-moss moss attach` opens
  Moss's window from a terminal.
- **Moss's window is only for looking.** In `cc-moss moss attach` the only tmux key left is Ctrl-b d to leave, so a
  window opened there by accident can no longer hide Moss from cc-moss or keep a stopped Moss from starting again.
- **Moss gets past Claude Code's "trust this folder" question again.** Newer Claude Code selects "No, exit" first,
  so a Moss starting on a new Mac stopped there. The daemon now moves to Yes, checks that Yes is selected before
  confirming, and never confirms No; when it can't, Moss is reported as stuck so you can answer it.
- **Your messages to Moss go before its session updates.** When updates piled up, Moss read every one of them before
  your message. Now yours go first, a newer update about a session replaces the older one, updates older than 6
  hours are dropped, and an update older than 15 minutes says how long ago it happened, so Moss no longer takes
  last week's "finished" for today's. The daily checkup is no longer asked for twice while one is still waiting.
- **A session forked in the background no longer shows up with the same name as the original.** It now gets
  `name-2`, `name-3`, like `cc-moss new`, and keeps that number; the original keeps its name. A name you give with
  `/rename` is always kept as you typed it.
- **A session you never said a word to is closed when it exits, instead of showing as stopped.** Bringing it back
  only failed with "empty". Ones an older version left stopped are closed at the first look after the update.
  Sessions with a name are always kept.

## [0.3.9] - 2026-11-06

### Fixed

- **Finding a session by what was said works while the index is being built.** While the daemon was writing the
  index, which it does most of the time during a first build, `cc-moss find` failed with "database is locked", so the
  panel's "In what was said" stayed empty and Moss's search failed. It now searches what is indexed so far and says
  the search didn't finish. Two searches catching the index up at once no longer store the same lines twice.
- **`!` shell commands and their output stay out of the index.** Claude Code records them as if you had typed them,
  so `! cat .env` put that file's contents in the index, where a search (Moss's too) could show them. The daemon
  builds the index again once after the update, which also leaves out what was stored before.
- **More kinds of keys and passwords are masked.** Permission previews and the index also mask `sk_live_`-style keys,
  JWTs and `Basic` credentials; the rest of a command in a preview stays in view, so you still approve all of it. The
  index also masks the value of names like `DB_PASSWORD=` or `"api_key":`, the password in a URL, and the body of a
  private key block.
- **Turning "Let Moss search conversations" on and straight off leaves it off.** The second change was skipped while
  the first was still being saved, so the setting stayed on while the switch showed off. Changes are now saved in
  order, and the switch shows what was saved.

### Changed

- What Moss finds in conversations is no longer written to its action log or the daemon's log, only how many sessions
  matched. A `!` shell command no longer counts as you asking something: the session doesn't show as working for it,
  and its last message isn't the command. Words deleted from the index are overwritten in its file, a transcript path
  that isn't a plain file is passed over instead of holding up the rest, and a snippet of a very long message is made
  in one quick pass.

## [0.3.8] - 2026-11-06

### Fixed

- **A session that just started can be restarted or restored right away.** cc-moss recorded a session as running
  first and where its settings come from a moment later, so a restart or restore in between refused with "the
  session's config source is unknown". Both are now recorded together.
- **Moss hears about a session that was killed even when it lingers as a zombie.** The daemon's quick check for a
  gone session counted a process that had exited but wasn't reaped yet as still running, so a session killed under
  a parent that didn't reap it was never reported as dropped. The quick check now sees zombies (`/proc` on Linux,
  the process state on macOS).
- **A question you answer in the terminal right away no longer shows up again.** Claude Code starts the hook that
  lets the menu bar app or Moss answer in the background, so you can answer in the terminal before it begins. That
  hook then asked the question afresh, showed it in the app though nobody needed to answer it, and waited until it
  timed out. It now sees that the question was already answered, and lets go.

### Added

- **Settings › Moss leads you to Moss.** Talk to Moss opens its page, and Show in Finder opens Moss's folder, where
  its memory, skills and settings live. Until you first open the Moss page, its icon in the panel carries a dot, and
  the page says what the quick actions are for until you use one. The page's words are plainer too.

- **Find a session by what was said in it.** `cc-moss find refund logic` looks in what you typed and in the replies'
  text (never tool output) across every session on this Mac, archived ones too, and shows a short piece of each match.
  The panel's search shows these under "In what was said" when no name or note matches. It all stays on your Mac:
  the daemon keeps a local index, with keys masked before they are stored. Moss can search the same way only when
  you turn on "Let Moss search conversations" in Settings › Moss, since what it finds goes to the model.

### Changed

- Dependency updates: uuid 1.29.0, rusqlite 0.41.1; the website's build tool moves to wrangler 4.154.0, which no
  longer needs the undici override.
- Tests keep their preferences out of `~/Library/Preferences`: every run of the menu bar app's tests used to leave
  empty plist files there, since removing a preferences domain empties its file but never deletes it.

## [0.3.7] - 2026-10-30

### Fixed

- **Sessions Claude Code runs in the background show up once, and right.** Since Claude Code 2.1.314, `/resume`
  inside a session hands that session to Claude Code's background process and shows the one you picked, which also
  runs there. cc-moss took the background process for a `claude -p` run and ignored it. So the resumed session showed
  as dropped while it kept working, and the window that resumed it kept its old name, where Rename then renamed the
  other session. Background sessions are now recorded as running outside tmux. `attach` opens them with
  `claude attach`, and `send` and `adopt` say why they don't apply. A window's own session follows it into the
  background, and is let go once the background drops it. `restore` never starts a second copy of a conversation a
  Claude Code process still runs, even one cc-moss hasn't heard of.
- **Chinese session names read right outside tmux.** The daemon and the menu bar app usually run with no UTF-8 locale,
  where tmux printed each Chinese letter of a session name as `_`. The checkup then reported the tmux name as out of
  sync and every refresh rewrote the tab title. cc-moss now always reads tmux as a UTF-8 client (`tmux -u`).

### Changed

- Dependency updates: signal-hook 0.4.5; the website's build tools move to Tailwind CSS 4.3.3, linkedom 0.18.14
  and wrangler 4.151.3.
- Tests read tmux as a UTF-8 client too, so the suite passes whatever the locale.

## [0.3.6] - 2026-10-25

### Fixed

- **End a session that outlived a Claude Code update.** Archive with end, move into tmux and restart refused every
  session started before Claude Code's updater installed a new release, because the running process still used
  the previous release. An earlier release in the same Claude Code `versions` directory now counts as the
  configured Claude; every other identity check is unchanged, and a binary anywhere else, or a release the updater
  already removed, is still refused.
- **Don't show the settings folder as if it were the project path.** A session waiting to be brought back
  showed its settings folder, unlabeled, under its name, so the default `~/.claude` read like the session's folder.
  The row now names a settings folder only when it was set explicitly, labeled "Settings:".
- **Folder checks no longer report "unavailable" by mistake.** A check handed back its answer before giving back
  its worker slot, so on a busy machine the next checks in a row could find both slots taken and fail closed.
  The slot now returns as soon as the check finishes; a check stuck on a hung filesystem still holds it.

### Security

- **Website:** `/mcp` rejects a request body over 64 KB before reading it (counted in bytes as it streams when no
  length is declared), and the site's build stops on any known advisory in its dependencies. The site's
  development tooling moves to undici 7.30.1. The cc-moss program itself is unaffected.

### Changed

- Dependency updates: toml_edit 0.25.17 and libc 0.2.191.

## [0.3.5] - 2026-10-23

### Fixed

- **Recognize a session after an in-process resume.** Archive, move into tmux and restart share a persistent
  process-identity check. For a newly verified startup followed by one matching resume transition in the same
  process, the current conversation is no longer rejected just because the process still names the conversation
  it started with. Conversation histories stay separate; missing evidence, ambiguous ownership and further
  cross-conversation hops remain refused. These bindings survive event-log cleanup, without weakening operation
  claims or the identity checks before signals and terminal input.
- **Keep the original settings source when bringing a session back.** Restore, move into tmux and restart
  preserve whether `CLAUDE_CONFIG_DIR` was unset or explicitly set, even when its value was the default directory.
  An originally unset variable is removed from the new process's environment rather than inherited from tmux.
  Applying a provider's model does not switch that source. This prevents a recovery from silently selecting a
  different global MCP configuration; it does not guarantee that any MCP server can connect.
- **Stop rather than silently drop settings.** Unknown launch sources and unsupported MCP/settings launch
  options are refused before stopping the old session or launching a replacement. An unknown source is never
  guessed from a settings file path or recovered from a running process's environment. Unsupported options are
  recorded by name only, without inline configuration or credentials.
  Sessions already restarted with the wrong source are not automatically rewritten or repaired.
- **Bring a session back with the settings it started with.** When the original settings source is still
  healthy, restore uses it directly and shows its path; you only choose when that source is missing or broken.
  For older sessions whose source was never recorded, the restore card asks which settings to use this time
  (default settings or a folder you pick), with no preselection and no change to your global settings. The error
  now says the source is unknown instead of reporting a tmux failure.
- **Restore exactly the session you clicked.** The app, the picker and "Restore all" name the session by its slot
  and full ID, one at a time, so a different session whose name happens to match can no longer be restored in
  its place. A session that changed in the meantime fails with "This session has changed. Refresh and try
  again." rather than counting as restored. With an older terminal CLI the app asks you to update it and sends
  no restore request.
- **Moss answers `/status` and `/usage` again.** Moss's own Claude Code now always uses its inline screen, where
  these commands print something the panel can read; your other sessions keep the screen you chose.
- **The "Session restored" note goes away once you use the session.** It clears when the session starts working
  or shows a new prompt.
- **The session panel shows the current state after a restart.** With nothing to fix, a session's provider and
  model are shown as plain information, and restarting with them is a quiet option, not an orange call to action.

### Changed

- **Sessions never start in system, home or configuration folders.** `/`, your home folder itself, system folders
  and configuration folders such as `~/.claude` are refused as a session's working folder by `cc-moss new`,
  restore, restart, the app (including its folder suggestions and history) and Moss. Container folders such as
  `~/Documents`, `~/Desktop` and `~/Downloads` stay allowed. Reading settings from `~/.claude` is unaffected. New:
  `cc-moss check-directory` checks folders without starting anything.
- **`jarvis` always starts a new session.** A plain `jarvis` (and `cc-moss new`) gets its own tmux session; when the
  name is taken, the next free number is added (`project-2`, `project-3`) instead of joining the existing session.
  `attach`, `restore` and `--resume` keep their meaning.
- **`claude` stays native, with a folder check.** The shell integration checks the working folder before `claude`
  starts a session and otherwise runs Claude Code unchanged in the current terminal; `--help` and `--version` are
  not checked. A custom `claude` or `jarvis` function or alias you already have is left alone, and
  `CC_MOSS_LAUNCH_CLI` pins the wrapper to one cc-moss binary. This is a guard in the shell, not a sandbox.

### Compatibility

- The registry moves to schema 2 with an initially empty process-binding table; existing session records and
  conversation history are preserved. Old events and running sessions are not backfilled with trusted bindings,
  so an older affected session can still be refused when its startup link cannot be proved.
- Back up the registry with SQLite's backup mechanism before upgrading. Older versions refuse to write schema 2:
  rolling back only the binary does not restore write access. Restoring a pre-upgrade database snapshot is a
  separate, explicit recovery step and loses registry changes made after that snapshot. Do not lower the schema
  version or delete the binding table to bypass this protection.

## [0.3.4] - 2026-10-21

### Fixed

- **Apply the provider's model deliberately.** Ordinary restart and applying the current provider's default
  model are separate actions. `restart --provider-default` and `restore --provider-default` resume the same
  conversation with the model selected in its settings, without resending the last task. Busy sessions queue
  the restart, read the latest settings when their turn ends, and let you cancel before it starts. Unsafe or
  unsupported settings are rejected before stopping the old process; this does not guarantee the provider
  accepts the model.
- **API failures have their own notice.** Explicit API error records, including an unavailable model, are shown
  separately from a settings-change reminder. Repeated errors are deduplicated and a confirmed successful
  response clears the failure. When the failed model already matches the target, the panel no longer keeps
  recommending the same model switch. No production test requests or automatic model retries are sent.
- **Restart waits for the old process to exit.** A failed signal, an unknown process state or an exit timeout
  stops the operation rather than starting a second copy. Nested interactive shells are checked before typing
  a resume command; terminal integrations using a separate PTY require explicit, identity-bound confirmation
  to rebuild the original pane, only while idle. Rebuilding ends that pane's terminal integration and other
  tasks, and preserves the conversation. Existing orphan processes or mismatched session records are not
  cleaned up automatically.
- **One recovery status at a time.** The panel shows one progress indicator and one failure notice, with
  technical details folded away. Queued operations say what they are waiting for, and a late result from an
  earlier session or recovery request does not overwrite the current session's notice. Without confirmation,
  the panel stays waiting and offers Open/Collapse; it does not infer success from a running process.
  A session-start confirmation is not an API availability test.

## [0.3.3] - 2026-10-20

### Fixed

- One menubar app: `cc-moss install` and `update` update the app where it is (also in `/Applications`), and
  with a copy in both Applications folders they keep `~/Applications`' and move the other to the Trash; `doctor`
  warns about two copies. Before, an app in `/Applications` got a second copy in `~/Applications`, and both ran.
- Moving a session into tmux works for a session started with `--fork-session` or one that went through `/clear`:
  its process still names the conversation it started from, which cc-moss took for another session's.
- `/clear` and compaction no longer move a session's folder to wherever Claude Code happened to be working (a
  worktree it had stepped into, say): the folder stays the one it started in, where `claude --resume` finds the
  conversation, so bringing it back or moving it into tmux keeps working after the worktree is gone.

## [0.3.2] - 2026-10-20

### Added

- **Update tips in the app.** When a newer version is out, a light bar on top of the panel says so, with a link to
  that version on the website's changelog and an Update button (the same `cc-moss update`); its × hides it for that
  version only. Mo tells you once per version in a bubble, by its usual rules. After an upgrade, the first panel
  open shows what the new version brings, from the changelog bundled into the app. The app now checks a little after
  launch and every 6 hours as well as on panel open (still at most once in 6 hours), and never with
  `[update] check = false`, which `cc-moss config get update.check` now reads.

### Fixed

- Moss can look up archived sessions and ones closed in the last 30 days: `cc-moss ls` (and `--all`, `--archived`,
  `--json`) works in Moss's sandbox, reading a session list the daemon writes into its home with nothing anyone
  said. Before, Moss was told to run `ls` but its sandbox couldn't open the records, so it only saw today's list.

## [0.3.1] - 2026-10-20

### Added

- **Archive.** Sessions that ended and saw no activity for 30 days are archived each day
  (`sessions.archive_after_days`, `0` turns it off); running sessions never are. `cc-moss archive` / `unarchive`
  do it by hand (`--end` ends an idle running session first; End and Archive in the app), `ls --archived` lists
  them, and resuming one brings it back by itself. The app keeps them in a folded "Archived" group with Bring Back
  and Clean Up. Clean Up goes through Moss, which asks before deleting; records leave cc-moss and the session's own
  conversation files go to the Trash. Moss also asks before archiving a single session, and Clean Up All leaves out
  what Moss archived in the last day.
- **Switching API providers without starting over.** The daemon notices when Claude Code's settings point at a new
  provider. Most switches apply to running sessions from the next message, and the panel says so. When one can't
  (back to your subscription, or `ANTHROPIC_MODEL` in the settings' `env`), the sessions affected are marked, and
  `cc-moss restart` (Restart / Restart All in the app) restarts them in their own tmux pane, same conversation;
  busy ones wait for their turn to end. `/model` never asks for a restart. Each session is judged against the
  settings file it started with, and `cc-moss doctor` shows the provider's host and warns when sessions read another
  settings folder. Moss follows the switch too; its key comes from `cc-moss moss provider-key`, never from a file it
  can read. Token and key values are never shown or recorded.
- **Waiting on you.** One live card on the Moss page lists every session waiting for an answer or a permission, and
  you can answer them there. Moss is no longer told about each one.
- **When something fails, the panel says so.** Bring back, restart, archive, move into tmux and reply all end in a
  plain-words notice with Copy Details, and Ask Moss to Fix It when Moss is running.
- The gear menu follows a Mac app's own menu (About cc-moss, Check for Updates, Settings, User Guide, Report a Problem, Quit). The
  About page shows the slogan, the MIT license and links to the website and GitHub. Jump to bottom on the Moss page is
  a quiet strip above the composer.

### Fixed

- Headless `claude -p` runs (plugins' background summaries, scripts) no longer pile up as interrupted sessions:
  `claude agents` lists them as interactive, and cc-moss now reads the process's exact arguments before adopting one.
- A background task's notice is no longer shown as a session's last message.
- An ended session brought back from Archived shows in the list again; Bring Back All skips sessions you ended on
  purpose.
- A session stopped with Esc no longer stays "working" until restart.
- Return picks the word while a Chinese input method is composing instead of sending.
- Settings no longer freezes when macOS's login item service stalls.
- The app no longer freezes when macOS's file events service (fseventsd) stops answering: the watcher starts off the
  main thread, and the app looks at the state folder every 2 seconds until it does.
- Moss's yes buttons wrap instead of being cut off; Mo's options show the pointing hand.
- `cc-moss doctor` no longer calls a model setting alone "your own API key".
- Superseded copies of a session close quietly, and `--json` names sessions that share a name.
- The app acts on the session you clicked by its conversation id, not its name: archiving, bringing back,
  restarting, replying or opening one of two sessions that share a name no longer fails as ambiguous.

### Security

- Session names are cleaned of control and invisible characters on the way in, and restart refuses arguments
  that hold them.
- Purge moves only a session's own transcripts inside Claude Code's folder; on Linux the Trash follows
  `XDG_DATA_HOME` and never replaces a file.
- Restart types into a pane only when a known shell holds it; Moss answers the folder trust question only at the
  bottom of the screen, once per start.

## [0.3.0] - 2026-10-19

Sessions start in bypass mode, questions can be answered from the panel or Mo, and Moss moves in: a Claude Code
session that keeps your sessions tidy, runs a daily checkup and answers when you ask.

### Added

- **A cc-moss daemon that stays in the background (macOS).** `cc-moss install` sets it up: it starts when you log in,
  comes back if it's killed, and only one ever runs. `cc-moss daemon status` says whether it's up, for how long and
  which version; `daemon stop` and `daemon start` turn it off and on. Settings has a new Moss page showing the same,
  with Start when it's not running, and `cc-moss doctor` checks it.
- **Moss, a Claude Code session cc-moss keeps running (macOS).** The daemon starts it at login and brings it back,
  fresh, if it's killed or crashes (after 30 s, 2 min, 10 min, then hourly), on a tmux server of its own. It lives in
  `moss/` under the state directory with its own persona (`IDENTITY.md`, `SOUL.md`, `USER.md`), journal and memory;
  install refreshes cc-moss's files there and never touches those. It works on files only through shell commands,
  which run in Claude Code's sandbox and can write only there; Claude Code's file tools are off for it, and a guard
  hook checks every tool call and refuses tools it doesn't know, MCP tools included. It has no network, can't read Claude Code's folder
  (`~/.claude`) or cc-moss's records outside its home, and learns about your sessions from the overview
  (`SESSIONS.md`) and checkup facts (`facts.json`) the daemon writes there; it loads only its own project settings
  (`--setting-sources project`), not yours. The picker and `cc-moss close` can't end it, and the panel's session list
  leaves it out; turn it off in Settings › Moss, with `cc-moss moss stop`, or with `[moss] enabled = false`.
  `cc-moss daemon stop` stops it too. `cc-moss moss status [--json]` says how long it has run, how often it
  restarted, and why it isn't running when it isn't; `ls --json` marks it `"role": "moss"`. When it needs you, the
  menu bar icon says so. It uses your Claude Code sign-in and nothing while it waits. Going back to an older cc-moss
  may show an old Moss as an interrupted session to bring back; `cc-moss close` it.
- **Talk to Moss (macOS).** The panel's side rail has a Moss page (⌘3): how Moss is doing at the top (standing by,
  thinking, waiting for you to confirm, restarting, off), your conversation below, and a quick bar at the bottom with
  a keyboard button for writing your own. The daemon
  pastes what you send into Moss's terminal when it's free, checks it arrived, and brings the reply back; when the
  reply can't be read it says so instead of hanging. Moss also hears when a session needs you, drops or finishes
  (batched, not repeated, checked again before it goes; `[moss] digest = false` turns it off), and its answers to
  routine "turn finished" news stay quiet. A reply rings Mo or a notification unless you're on the Moss page.
  `cc-moss moss say` and `cc-moss moss chat --json` do the same from the terminal.
- **More on the Moss page.** The quick bar holds Checkup, Who's waiting on me, What's stuck, What got done today and
  Tidy up, plus Claude Code's `/usage`, `/status`, `/context`, `/cost` and `/stats` as fits your account (drawn as
  cards for `/usage` and `/status`), ranked by use and by what's going on, with the rest under ⋯ and Moss's own picks
  first. Replies render Markdown, group within 10 minutes, fold when long and carry session cards (open, bring back,
  move into tmux, rename, pin, Handle); session names in them are badges you can point at or click. Moss's guess at
  your next message floats above the bar.
- **Checkup (macOS).** Checkup and Tidy up on the Moss page: Moss fixes what doesn't need you (tmux names, hooks and
  aliases, names for sessions without one, dropped sessions whose folder is gone), sends a short brief, and asks with
  yes/no buttons before bringing back, forgetting or ending anything. It acts through the daemon
  (`cc-moss moss act`), which for those needs your tap on the yes button cc-moss itself puts under the question
  (worded with what it agrees to, such as "End work"), in the last 10 minutes, and counts each tap once; it logs every action to `audit.jsonl`, and can be
  switched off (`moss.actions`). It runs by itself the first time you open the panel each day; Settings › Moss has Daily checkup and Daily brief
  (`moss.daily_checkup`, `moss.daily_brief`). `cc-moss doctor --sessions --json` lists the facts it reads.
- **Sessions page: pins, replies and search (macOS).** Pin sessions to a Pinned section (the pin after the name, or
  ⌘P). Click a session waiting on you to reply on the spot, with Claude Code's own suggestion already typed (also in
  ⌘E); after a send the next waiting session opens, and a busy one queues your message. Search ranks one list,
  highlights matches and says why a row matched, reads abbreviations and pinyin initials, finds sessions closed in
  the last 30 days, and offers to ask Moss when nothing matches. `cc-moss suggest` reads the suggestion.
- **Move a session into tmux.** `cc-moss adopt NAME [--dry-run] [--json]`, or Move into tmux on its row: an idle
  session started outside tmux ends in its old terminal and carries on in tmux, named after its folder if it had no
  name.
- **Open the panel from anywhere (macOS).** Opening the app again (Spotlight, `open -a cc-moss`, the Dock) opens the
  panel, and so do `cc-moss://panel` links (`/sessions`, `/queue`, `/moss`). Settings › General has Appearance:
  System, Light or Dark.
- **Answer a session's question from elsewhere.** When a session asks a multiple-choice question, or a `--safe`
  session asks for permission, cc-moss writes it down: `cc-moss ask list` shows it and
  `cc-moss ask answer ID --choice LABEL` (or `--text`, `--allow`, `--deny`; with several questions `--choice N:LABEL` and `--text N:TEXT`, mixed freely) hands the answer back, and the session
  carries on. The terminal dialog stays up meanwhile, and whoever answers first wins. Sessions only wait while someone
  takes questions (`cc-moss ask take`; the menubar app does it while it's open, Slack will later), for at most 5 minutes
  (`[ask] wait_secs`); otherwise, or if anything goes wrong, nothing changes. Two new hooks, `PreToolUse` and
  `PermissionRequest`: run `cc-moss setup` after upgrading. Turn it off with `cc-moss config set ask.enabled false`.
  Any program running as you can answer, permission requests included; previews hide things that look like keys. An
  older `setup --uninstall` can't remove the two new hooks: uninstall with this version before downgrading.
- **Answer from the panel or Mo (macOS).** While the menubar app is open, sessions wait for it. The panel has a side
  rail: Sessions, and To Do with everything waiting on you, oldest first, one item open at a time with the session's
  name, the whole question and its options as written; answer one and the next opens. A line at the bottom of
  Sessions says when something new is waiting.
  Click an option, tick several and click Done, Type something (2–5 lines, ⌘↩ sends, in Mo's bubble too, on every question of a several-question ask), or
  Allow / Don't Allow a `--safe` session's request;
  several questions are answered one by one and sent together. The card says whether it was answered, too late, or
  saved for later, and disappears by itself when the question is answered in the terminal, times out or the session
  ends. Mo's message box lists the options so a click answers there; otherwise a notification opens the panel on the
  question, and both are taken back once it's gone. A question that arrived while the panel was open goes to Mo or a
  notification when you close it unanswered. A session waiting for you to type gets a reply box in To Do. `cc-moss ask answer --json` says how an answer went in one line (`answered`, `too-late`, `not-waiting`). Switch it off
  in Settings › Notifications › Answer questions here (`ask.enabled`).

### Changed

- **The daemon runs at normal priority and with a PATH.** Its LaunchAgent now says `ProcessType` `Standard` (not
  `Background`, which slowed Moss and everything it starts) and pins a `PATH` with your shell's folders plus where
  Homebrew and Claude Code install, so it finds `claude` and `tmux`, and the config file it reads. Run
  `cc-moss install` after upgrading.

- **New sessions start in bypass mode.** Sessions from `cc-moss new` and the app no longer stop to ask for each
  permission. For normal mode once, use `cc-moss new NAME --safe`; to turn it off for good, run
  `cc-moss config set claude.permission_mode default` or switch off "Let it work on its own" in Settings › General.
  Install sets Claude Code's `skipDangerousModePermissionPrompt` only if you haven't set it, so sessions don't stall on
  the bypass warning, and uninstall takes out only that. A policy that disables bypass is respected, and `doctor`
  says so.
- **The panel has a side rail and one app menu (macOS).** Sessions ⌘1, To Do ⌘2, Moss ⌘3; the gear at the foot holds
  Settings, Refresh, the version or Update, and Quit. The footer has New Session and the selected row's Open. The
  panel picks one of three heights as it opens, by how many sessions you have, and refreshes when sessions change
  (`registry.changed`), at most every 1.5 s (5 s with the panel closed).
- **Moss starts without MCP servers**, and its context is capped at 500k tokens
  (`CLAUDE_CODE_AUTO_COMPACT_WINDOW`), so a session that never ends doesn't keep growing.
- **tmux names keep the session's own name.** Chinese, capitals and emoji stay; only white space, `.`, `:` and shell
  characters become `-`, up to 40 characters. Terminal tabs show the session's own name (run `cc-moss install` for
  the new tmux config).
- **A new session starts with a free name.** When a session already has the folder's name, the form suggests the next
  one (`docs-2`). Typing a taken name outlines the field and says what Return will do (open it, or offer to bring a
  stopped one back), with a free name one click away.

### Fixed

- **Clicking a session selects it.** Hovering no longer moves the selection, so passing over other rows on the way to
  a button doesn't change what it acts on.
- The buttons at the end of a row no longer blink every few seconds as the list refreshes.
- A new session's name field has the keyboard as soon as the form opens.
- A rename from the panel shows even while the session is idle.
- A question's bubble stays put between steps, and the review shows each answer as a quote you can change.

## [0.2.2] - 2026-10-18

Each session carries its own actions, one place for permissions, and a crash fix.

### Added

- **A Permissions page in Settings**: Accessibility, notifications and control of your terminal (Automation), each
  with where it stands, what it's for and Allow when it's missing. A dot beside the page means one is off while
  something uses it. Pages that rely on a permission show the same row where it's missing.
- **Told when an update takes Accessibility away.** The panel says "Allow Accessibility again" at the top, with Allow,
  instead of the shortcut going quiet without a word.

### Changed

- **Each session carries its own actions.** Point at a session and Rename, Send a Message and Open sit at the end of
  its row, with ⋯ for the rest (a note, copying, stop reminding). Right-click it, or press ⌘K, for all of them, right
  beside the session. New session, refresh, settings and quit moved to the cc-moss logo at the bottom left.

### Fixed

- **The app no longer quits when you leave Settings › Shortcuts too quickly.** Moving to another page while it was
  still reading your names could close cc-moss.
- **Choosing a folder for a new session.** The folder list opens right under its button and the panel stays open
  (it used to vanish, and the list could appear far away). Each folder reads as its name and where it lives, on one
  line; type a path such as `~/code` to use any folder; ↑↓ and Return work. "Another folder…" opens the system picker
  above the panel, and you come back to the form as you left it.
- Every "Choose…" in Settings and the welcome opens as a sheet on its own window instead of a separate dialog in the
  middle of the screen.

## [0.2.1] - 2026-10-17

Tabs instead of piles of windows, and every shortcut on one settings page.

### Added

- **Sessions open as tabs.** Settings › General › Terminal has a new "Open as" choice, new tab (the default) or new
  window. Ghostty 1.3 or newer, iTerm2 and WezTerm open real tabs; Terminal opens a tab when cc-moss is allowed under
  Accessibility, otherwise a window; kitty and Alacritty keep opening windows.
- **A Shortcuts page in Settings** (it replaces Aliases): the key that shows the panel (moved from General), the short
  names you type in a terminal, and the keys inside the panel. A short name is set like the panel key: click the
  keycap, type, press Return (Esc cancels, an empty name removes it). Saving plays a little preview of what the name
  does.

### Changed

- Settings looks quieter: the sidebar uses plain monochrome symbols and setting rows no longer carry coloured icons.
- In English, Mo's spoken lines call it "Moss". Chinese stays 小莫.

### Fixed

- Opening a session when the terminal isn't running no longer leaves two windows: the session runs in the window the
  terminal starts with.
- Mo's message bubble stays above other floating windows and the Dock.
- Switching the language during the welcome no longer pops up a closed Settings window.
- The Accessibility step no longer gets stuck after an update. Each update looked like a new app to macOS, so the old
  permission stopped working while System Settings still showed it ticked; cc-moss now clears its stale entry before
  asking again, and you tick it once more.
- The short-name preview no longer jumps while it plays.

## [0.2.0] - 2026-10-17

The menubar app: on a Mac, your Claude Code sessions are now one glance away.

### Added

- **The menubar app** (macOS 14 or newer). A native app in the menu bar that reads and writes everything through the
  `cc-moss` command and never touches the registry itself.
  - **An icon that moves with your sessions**: working, waiting, needs you, stopped. Settings › Menu Bar can show a
    number beside it, and with Motion off it stays still and only changes when the state does.
  - **A Raycast-style panel** (click the icon, or tap Control twice from anywhere): type to search, Tab to filter by state, sessions
    grouped by project with worktree labels. Return opens a session in a new window of your terminal: Terminal by
    default, Ghostty recommended, iTerm2, WezTerm, Kitty and Alacritty too; ⇧⌘C copies the command for any other.
    Stopped sessions come back one by one or all at once, and older ones are folded away. New session, notes, send a
    message, rename and stop reminding are all there, and ⌘K lists every action with its shortcut.
  - **Alerts in one place**: a session needs you, stopped, or is back (and, if you ask, finished a turn), told by
    Notification Center or by Mo, never both. The same alert within 30 seconds counts once, and nothing pops up while
    the panel is open. A banner can open the session or bring it back.
  - **A startup reminder**: sessions that stopped while your Mac restarted, or while the app was away, are reported
    as soon as it starts.
  - **Mo, the desktop companion** (off until you switch it on): a small graphite pebble whose face shows how your
    sessions are doing. Three interaction modes (quiet, everyday, active) and three sizes; click it for the panel, drag
    it anywhere (it snaps to screen edges), right-click to keep it quiet for an hour or for the day, tuck it by the edge
    or send it off. Optional voice: a chime, or the message title spoken by macOS's own speech synthesis, at most once
    every 30 seconds.
  - **Settings** in six pages (General, Menu Bar, Mo, Notifications, Aliases, About) with search: Open at Login, the
    global shortcut (tap Control twice, or a key combination), a workspace where new sessions start, the terminal, the interface language (shared with the CLI), software update,
    and "Versions differ" when the app and the CLI are not the same version.
  - **A first-run welcome** in six skippable steps: set up the terminal side in one click, Open at Login and
    notifications, your terminal, Mo, and the shortcut. Settings › About shows it again.

- The app ships with cc-moss: same version, same release. The Homebrew formula and the macOS release archives
  carry `cc-moss.app` (ad-hoc signed); `cc-moss install` asks, then copies it to `~/Applications`, where macOS
  delivers its notifications (`--skip app` leaves it out). `cc-moss update` brings the app to the new version and
  restarts it if it was running, and `cc-moss doctor` reports its version and where it lives. Replacing the app is
  all or nothing (a failure keeps the old one), it is never downgraded, and under sudo it is left alone.
  `cc-moss install --uninstall` removes it too, with its "Open at Login" launch agent. Linux keeps the terminal
  edition.

- Native aliases: `cc-moss alias add tn new` makes `tn` work in every shell right away. Aliases are links in
  `~/.local/bin`, never go through a shell, and can be managed from the menubar app's Settings › Aliases.
  `doctor` reports broken or hidden ones; `doctor --fix` relinks them.

- Session events: two new hooks (`Notification`, `PostToolUse`) tell cc-moss when a session is waiting for your
  permission or answer. `cc-moss events [--json] [--since SEQ] [--limit N]` lists what just happened (kept for 7 days,
  never your prompts), and `ls --json` gains `attention`. Coming from 0.1.x, `doctor` reports the 2 missing hooks and
  `cc-moss setup` adds just those.

- `cc-moss send NAME -- TEXT` types a message into a running session, as if you typed it in its terminal; several
  lines arrive whole.

- `cc-moss config get|set ui.language` reads or changes the interface language without opening the file; comments
  and everything else in `config.toml` stay as they were.

- JSON for scripts and the app: `restore --yes --json` (with stable reason codes for failures),
  `install --dry-run --json`, `update --check --json`, `alias ls|add|rm --json`, `config get|set --json`, and
  `state_dir` and per-session `worktree` in `ls --json`.

### Changed

- `t` is now a native alias instead of a zsh function, so bash and fish users get it too. `setup` and `install`
  take the old function out of `.zshrc` (only cc-moss's own block).
- `cc-moss new` takes Claude Code's flags directly (`cc-moss new api --model opus`); the `--` before them is now
  optional.
- `cc-moss note` clears a field given as an empty string instead of saving it blank.

## [0.1.1] - 2026-10-16

### Changed

- The picker's menu, note box and "end it?" question open right under the session card, where "↵ Open  → More"
  was, instead of at the bottom of a tall terminal.
- Dependencies: ratatui 0.30, crossterm 0.29, rusqlite 0.40, toml 1, ulid 3.

### Fixed

- "Last message" no longer shows Claude Code's own markup (`<cross-session-message …>`, `<command-name>`) for
  messages from other sessions and slash commands: it shows the words inside, or nothing.

## [0.1.0] - 2026-10-16

The first release: Claude Code sessions that survive crashes, reboots and closed tabs.

### Added

- **Session registry.** Claude Code hooks (start, prompt, stop, end) record every interactive session in a local
  SQLite registry: session id, folder, launch arguments, process and tmux session. Sessions that were already running
  before setup are adopted the next time you look.
- **`cc-moss restore`.** Brings every interrupted session back in its own tmux session with `claude --resume`, in its
  original folder, with `--model`, `--permission-mode`, `--effort`, `--add-dir`, `--agent` and
  `--dangerously-skip-permissions` as they were. Anything that looks like a secret is dropped. A Claude Code that
  exits right after starting is reported, not counted as restored. `--dry-run` and `--yes` are supported.
- **`cc-moss new [NAME]`.** One name, one session: jumps into a running session, offers to restore an interrupted one,
  or starts a new one. `/rename` inside Claude Code renames the tmux session too.
- **Notes.** `cc-moss note` records a session's goal and where it stopped.
- **The picker** (`t`, or plain `cc-moss`; `t api` opens it already searching). Type to search or name a new session, arrows and Enter to open, → for the
  session menu, mouse support. Marks for working, waiting, interrupted and plain tmux sessions, plus git worktree
  labels.
- **`cc-moss install` and `cc-moss doctor`.** Set up hooks, a tuned tmux config, a starship prompt, shell fixes and
  optional aliases in marked blocks with timestamped backups. Missing tools are installed with Homebrew or apt, after
  asking. `doctor` checks every piece and says how to fix it. `install --uninstall` takes it all out again. On a
  login shell other than zsh, the zsh parts are skipped and your shell files are left alone.
- **`cc-moss setup` / `setup --uninstall`.** Hooks and the `t` shortcut only.
- **`cc-moss update`.** Checks for a new version and, after asking, updates the way cc-moss was installed:
  `brew upgrade`, `cargo install`, or for a release download, a SHA-256-verified, test-run, atomic swap of the binary
  that leaves the old one untouched if anything fails. Once a day the picker (top line, "Update to X.Y.Z") and
  `doctor` mention a new version; one HTTPS request to the GitHub releases page, never from the hooks. Turn it off
  with `[update] check = false` or `CC_MOSS_NO_UPDATE_CHECK=1`.
- **`cc-moss ls`** (with `--json` for scripts), **`attach`** and **`close`**.
- **English and Simplified Chinese**, picked from the system language (`CC_MOSS_LANG` or `[ui] language` overrides it).
- **Built to stay out of the way.** The hook never blocks a prompt, never exits non-zero and does nothing if the
  cc-moss binary is gone. State files are private to you. An older cc-moss leaves a newer registry alone.
- **The Continuum mark**: a coral ∞ in the README, the picker and `cc-moss --version`.
- Prebuilt binaries for macOS (Apple silicon, Intel) and Linux (x86_64, arm64, static musl), plus a Homebrew formula.

[Unreleased]: https://github.com/larrykoo711/cc-moss/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/larrykoo711/cc-moss/compare/v0.3.17...v0.4.0
[0.3.17]: https://github.com/larrykoo711/cc-moss/compare/v0.3.16...v0.3.17
[0.3.16]: https://github.com/larrykoo711/cc-moss/compare/v0.3.15...v0.3.16
[0.3.15]: https://github.com/larrykoo711/cc-moss/compare/v0.3.14...v0.3.15
[0.3.14]: https://github.com/larrykoo711/cc-moss/compare/v0.3.13...v0.3.14
[0.3.13]: https://github.com/larrykoo711/cc-moss/compare/v0.3.12...v0.3.13
[0.3.12]: https://github.com/larrykoo711/cc-moss/compare/v0.3.11...v0.3.12
[0.3.11]: https://github.com/larrykoo711/cc-moss/compare/v0.3.10...v0.3.11
[0.3.10]: https://github.com/larrykoo711/cc-moss/compare/v0.3.9...v0.3.10
[0.3.9]: https://github.com/larrykoo711/cc-moss/compare/v0.3.8...v0.3.9
[0.3.8]: https://github.com/larrykoo711/cc-moss/compare/v0.3.7...v0.3.8
[0.3.7]: https://github.com/larrykoo711/cc-moss/compare/v0.3.6...v0.3.7
[0.3.6]: https://github.com/larrykoo711/cc-moss/compare/v0.3.5...v0.3.6
[0.3.5]: https://github.com/larrykoo711/cc-moss/compare/v0.3.4...v0.3.5
[0.3.4]: https://github.com/larrykoo711/cc-moss/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/larrykoo711/cc-moss/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/larrykoo711/cc-moss/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/larrykoo711/cc-moss/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/larrykoo711/cc-moss/compare/v0.2.2...v0.3.0
[0.2.2]: https://github.com/larrykoo711/cc-moss/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/larrykoo711/cc-moss/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/larrykoo711/cc-moss/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/larrykoo711/cc-moss/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/larrykoo711/cc-moss/releases/tag/v0.1.0
