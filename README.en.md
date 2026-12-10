<p align="center">
  <img src="docs/assets/banner.svg" alt="cc-moss — Civilizations carry on. So do conversations." width="100%">
</p>

<p align="center">
  <a href="README.md">简体中文</a> · <b>English</b>
</p>

<p align="center">
  <a href="https://github.com/larrykoo711/cc-moss/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/larrykoo711/cc-moss?style=flat-square&color=FF5A3C"></a>
  <img alt="macOS · Linux" src="https://img.shields.io/badge/macOS%20%C2%B7%20Linux-71717a?style=flat-square">
  <a href="LICENSE"><img alt="MIT" src="https://img.shields.io/badge/license-MIT-3b82f6?style=flat-square"></a>
  <a href="https://cc-moss.larrykoo.com/"><img alt="Website" src="https://img.shields.io/badge/website-cc--moss.larrykoo.com-18181b?style=flat-square"></a>
</p>

---

The laptop reboots. The editor crashes. A terminal tab closes when you didn't mean it to.

And the Claude Code or Antigravity (`agy`) sessions you had open are gone. Which one was fixing the login page? Which one was halfway
through a bug, waiting for your answer? You dig through transcripts and try to remember.

**cc-moss is a small tool for exactly that moment.** It quietly keeps track of every Claude Code and Google Antigravity (`agy`) session you start.
When something goes wrong, one command brings them all back: same folder, same conversation, right where you left off.

<p align="center">
  <img src="docs/assets/picker.svg" alt="The cc-moss session panel" width="92%">
</p>

## What it does for you

- **Nothing to remember.** Use Claude Code or Antigravity (`agy`) as you always do; cc-moss keeps the list for you.
- **One command after a crash.** Run `cc-moss restore` after a crash or a reboot, and every session picks up where
  the conversation stopped.
- **Every session at a glance.** Type `t` and they are all there—both Claude Code and `agy` sessions, grouped by project: which one is working, which one
  is waiting for you, which one got cut off.
- **A note for later.** Jot down what a session is for and where it stopped, so tomorrow you know where to start.
- **Always-on Moss (Mac).** Runs on either Claude Code or Antigravity (`moss.backend`, mutually exclusive—switching restarts Moss automatically and keeps its memory intact). Default **Steward** mode watches your sessions and asks before anything risky; **Host** mode unlocks full remote control with audit logging. Its 4-pillar local brain (persona & roles, scoped memory with SQLite FTS5 `brain.db`, knowledge base, and contacts) strictly isolates `owner-private` notes from shared channels.
- **Direct local Slack bridge (Mac, optional).** Connect your own Slack App over Socket Mode straight from your Mac—no relay server, tokens stored in macOS Keychain. Presence routing forwards alerts when you step away, and Host mode delivers session questions, Step-Up confirmations, and self-learned skill proposals as native Slack Block Kit cards for the Owner to approve.
- **Embedded localhost Web Console (single binary, zero runtime Node).** The daemon serves a loopback-only (`127.0.0.1:17420`) Warm Moss observatory (`cc-moss moss web` or **Open Web Console** in the menubar gear menu) with six views: Overview, 4-column Todos Kanban & Deliverables, Knowledge Masonry (Memory Atlas with CallerScope perspective lens + Persona), Contacts & Channel Topics, read-only Audit, and machine-wide Global Skills management. All approvals remain Slack-Owner-only, and the `0600` auth token is isolated from agents.
- **Built for multi-agent orchestration and scripts.** Block cleanly with `cc-moss wait`, stream live events with `events --follow`, identify the current managed session with `whoami`, and manage the zero-drift toolkit skill with `cc-moss skill`—paired with zero-trust `[restore]` guardrails and an experimental Rex multiplexer backend.

No shortcuts to learn: type to search, arrows to choose, Enter to go in. It speaks English and Chinese, following your
system language.

## The menubar app (Mac)

On a Mac there is also a small app that lives in your menu bar, so you can see how your sessions are doing without even
opening a terminal.

<p align="center">
  <img src="docs/assets/app-panel.png" alt="The menubar app's session panel" width="420">
</p>

- **An icon that moves.** When a session is working or waiting for you, the menu bar icon comes alive. Find it
  distracting? Tell it to sit still and only change when the state does.
- **Every session in one panel.** Click the icon or tap Control twice anywhere: sessions needing your input rise into a pinned **Needs you** triage section (*Needs your OK*, *Has a question*, *Waiting for your reply*) alongside a 5-state filter bar, while the rest group by project. Return opens a session in your terminal (Terminal, Ghostty, Rex and friends), and a stopped one comes back with a click. Sessions running sub-tasks, scheduled tasks, or background work show a corner badge on their status icon—hover for details. New sessions, notes, and quick replies live here too.
- **Keyboard-first and drag-to-Settings setup.** From any page—including To Do and Moss Host mode—press `⌘K` for searchable actions on the selected session or `⌘⇧P` for the global command palette (jump to Needs you, open the Web Console with `⌘O`, switch default assistant, sync built-in skills, and more). Grant Accessibility and Full Disk Access by dragging the icon straight into System Settings, and update built-in assistant skills in one click from Welcome or Settings.
- **It speaks up only when it matters.** A session needs your OK, or one just stopped? You'll hear about it, from
  Notification Center or from Mo, never both.
- **Answer without the terminal.** A session asks you to pick an option, or wants your OK? Click your answer in the
  panel or in Mo's bubble, and the session carries on.
- **Mo.** A little pebble on your desktop whose face tells you how your sessions are doing. Pick quiet, everyday or
  active, and if you like, it can chime or read the message out loud.
- **Moss and Slack.** Chat with Moss in the panel, run checkups or read-only session diagnostics (`moss inspect`), switch between Claude Code and Antigravity backends or Steward and Host modes in Settings › Moss, and configure your Slack `Owner`, DM/channel allowlists, presence routing, and remote approvals in Settings › Slack.
- **Calm after a restart.** Your Mac rebooted? The app tells you "3 sessions stopped" straight away, and one click
  brings them all back.

Want the details? [The menubar app chapter](docs/guide.en.md#the-menubar-app) of the guide covers shortcuts, Moss, and
Slack settings.

## Three steps to set up

```sh
brew install larrykoo711/tap/cc-moss
cc-moss install
cc-moss doctor
```

`install` shows you every change before it makes it, and only goes ahead when you say yes. It **adds** to your
configuration and never overwrites what you have; every file it touches is backed up first. If a tool is missing
(tmux, say), it tells you and offers to install it. `doctor` then checks each piece and tells you how to fix anything
that is off.

On a Mac, `install` also offers to put the menubar app in your Applications folder; say yes and it shows up in the
menu bar. From then on, `cc-moss update` updates the command line and the app together. On Linux you get the terminal
edition, with everything described above.

You need a Mac or a Linux machine with [Claude Code](https://code.claude.com/docs) or Google Antigravity (`agy`) (or both). No Homebrew? You can also
[download a release or build from source](docs/guide.en.md#install).

## Everyday use

A few commands cover almost everything:

| You want to… | Do this |
|---|---|
| See all your sessions | type `t` |
| Start a new one | `cc-moss new <name>`, e.g. `cc-moss new login-page` (add `--agent agy` for Antigravity) |
| Get everything back after a crash | `cc-moss restore` |
| Install hooks for an agent | `cc-moss setup --agent all` (or `claude` / `agy`) |
| Inspect or search Moss's brain | `cc-moss moss brain status` / `recall` / `record` / `kb` / `contact` |
| Open the local Web Console / manage Todos | `cc-moss moss web` · `cc-moss moss todo list` / `add` / `move` |
| Wait for a session or stream live events | `cc-moss wait <name> --until idle` · `cc-moss events --follow --json` |
| Identify current session / manage toolkit skill | `cc-moss whoami` · `cc-moss skill status` / `setup` / `show` |

<table>
  <tr>
    <td width="50%"><img src="docs/assets/picker-restore.svg" alt="A session that got cut off"></td>
    <td width="50%"><img src="docs/assets/picker-menu.svg" alt="The session menu"></td>
  </tr>
  <tr>
    <td align="center"><sub>A session that got cut off keeps your note and its last message; Enter picks it back up</sub></td>
    <td align="center"><sub>→ opens the menu: open, write a note, end the session</sub></td>
  </tr>
</table>

When a new version is out, the panel says so at the top; choose it and press Enter to update.

## Your data

Everything—including Moss's local brain and memory index—stays on your own machine: nothing is uploaded, and there is no tracking. By default, the only time cc-moss goes
online is to ask GitHub, at most once a day, whether there is a new version. That request says nothing about you, and
you can [turn it off](docs/guide.en.md#privacy). If you choose to connect your own Slack App, the daemon connects straight from your Mac to Slack over Socket Mode (no relay server, tokens kept in macOS Keychain).

## Changed your mind?

```sh
cc-moss install --uninstall
brew uninstall cc-moss
```

The first command takes out everything cc-moss added (the menubar app too, on a Mac) and puts your files back; the
second removes the program itself.

## Learn more

- [The guide](docs/guide.en.md): every command and setting, how it works, and how it compares with other approaches
- [The menubar app](docs/guide.en.md#the-menubar-app): panel shortcuts, notifications, Mo and its voice
- [FAQ](docs/guide.en.md#faq): `t` does nothing after installing? Using bash? It's in there
- [Changelog](CHANGELOG.md)
- Want to help make it better? Start with [CONTRIBUTING](CONTRIBUTING.md)

## Why "MOSS"?

MOSS is the AI in *The Wandering Earth* whose mission is to keep human civilization going. cc-moss has a much smaller
mission: whatever happens to your computer, keep your conversations with your coding agents going.

---

<sub>Open source under [MIT](LICENSE). cc-moss is an independent project, not affiliated with Anthropic or Google.</sub>
