---
name: cc-moss-toolkit
description: Manage Claude Code and Antigravity (agy) tmux sessions through cc-moss — list, spawn, send, wait, inspect self identity, and safely end/recycle sessions without false alerts or orphan processes.
---
<!-- cc-moss-managed: cc-moss-toolkit v{{VERSION}} -->

# cc-moss Toolkit

Use `cc-moss` whenever you orchestrate, inspect, or clean up local Claude Code (`claude`) or Antigravity (`agy`) tmux sessions.

## Golden Rules

1. **Never run raw `tmux kill-session` on a `cc-moss` session.** Always use `cc-moss end <name>` (or `cc-moss end --archive <name> --json`) so the registry marks `closed-by-user` before teardown and cleans up SIGHUP-ignoring children (such as `agy`).
2. **Never end Moss itself.** Use `cc-moss moss stop` / `restart` only when explicitly asked by the user.
3. **Only touch sessions you own** (or those the user explicitly asked you to act on).
4. **Follow pyramid governance (`moss-team`)**: same-workspace `cc-moss new` auto-attaches under you (cross-workspace defaults to `moss-kube`); manage only your own strict descendants, never enroll orphans yourself, and use `cc-moss team transfer <subordinate> --to <target> --reason "..."` for cross-branch handoffs.

## Quick Commands

| Goal | Command |
|---|---|
| Identify current managed session | `cc-moss whoami --json` |
| List active & interrupted sessions | `cc-moss ls --json` (`--all` / `--archived`) |
| Start & brief a new worker (AGY registers `slot_id` immediately with `--prompt`/`--prompt-file`) | `cc-moss new <name> -C <dir> --agent <claude\|agy> [--parent <moss\|slot>] [--role <r>] [--prompt-file <path>] --wait-ready --detach --json` |
| Atomic 1-command session handoff (inherits cwd, parent, role, group & active peers) | `cc-moss team handoff <old> <new-name> --agent <claude\|agy> --prompt-file <path> --archive-old --json` |
| Inspect org chart & own team placement | `cc-moss team tree --json` · `cc-moss team whoami --json` |
| Manage subordinates & peer links (`moss-team`) | `cc-moss team {enroll,unenroll,parent,role,group,transfer,sync,link,unlink,handoff}` |
| Send text to a running session | `cc-moss send <name> -- "<text>"` |
| Wait for idle / stopped / attention | `cc-moss wait <name> --until idle --timeout 5m --json` |
| Stream live session events | `cc-moss events --follow --slot <name> --json` |
| Read-only inspect & handoff note | `cc-moss moss inspect <name> --json` · `cc-moss note <name> --goal "..."` |
| Safely end / archive (top-level `slot_id`, `archived`, `result`) | `cc-moss end <name> --archive --json` · `cc-moss archive <name> --end --json` |
| Restore interrupted session(s) | `cc-moss restore --yes --json <name>` |
| Check hooks, tools & skill health | `cc-moss doctor --json` · `cc-moss skill status --json` |

## Full Manual (Zero-Drift)

Run `cc-moss skill show` (or `cc-moss skill show --json`) to read the complete, version-matched manual embedded in this binary — covering worker lifecycle, `wait`, `events --follow`, `whoami`, `--backend` / `[multiplexer]`, `[restore]`, `activity` / `active_tasks`, `close`/`end`/`archive` semantics, and troubleshooting.
