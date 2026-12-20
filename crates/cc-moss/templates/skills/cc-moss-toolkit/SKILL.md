---
name: cc-moss-toolkit
description: Manage Claude Code and Antigravity (agy) tmux sessions locally and across paired devices/instances through cc-moss — list, spawn, send (<slot>, #<inst>:<slot>, <peer>:<slot>), peer sync, wait, inspect self identity, and safely end/recycle sessions without false alerts or orphan processes.
---
<!-- cc-moss-managed: cc-moss-toolkit v{{VERSION}} -->

# cc-moss Toolkit

Use `cc-moss` whenever you orchestrate, inspect, or clean up local Claude Code (`claude`) or Antigravity (`agy`) tmux sessions.

## Golden Rules

1. **Never run raw `tmux kill-session` on a `cc-moss` session.** Always use `cc-moss end <name>` (or `cc-moss end --archive <name> --json`) so the registry marks `closed-by-user` before teardown and cleans up SIGHUP-ignoring children (such as `agy`).
2. **Never end Moss itself.** Use `cc-moss moss stop` / `restart` only when explicitly asked by the user.
3. **Only touch sessions you own** (or those the user explicitly asked you to act on).
4. **Follow pyramid governance (`moss-team`)**: same-workspace `cc-moss new` auto-attaches under you (cross-workspace defaults to `moss-kube`); manage only your own strict descendants, never enroll orphans yourself, and use `cc-moss team transfer <session>... --to <target> --reason "..."` or `cc-moss team handoff <old> <new-name> --request --reason "..."` for cross-branch requests (routed to `moss-kube` for 1-tap Owner Step-Up approval).
5. **Enforce Spawn-and-Reap lifecycle discipline**: every agent spawning temporary/ephemeral workers (`cc-moss new ... --agent <claude|agy>`) owns their full lifecycle — ALWAYS reap finished, abandoned, or startup-failed (folder trust / login dialog) workers with `cc-moss end --archive <name> --json`. Never spawn raw `tmux new-session` for managed workers, never rely on matching the initial tmux name after `cc-moss` renames it, and never abandon duplicate/numbered zombies (`*-2`, `*-YYYYMMDD*`).

## Quick Commands

| Goal | Command |
|---|---|
| Identify current session | `cc-moss whoami --json` |
| List sessions | `cc-moss ls --json` (`--all` / `--archived`) |
| Spawn & brief worker (AGY registers `slot_id` with `--prompt`/`--prompt-file`; `--bypass` aligns with `agyx`) | `cc-moss new <name> -C <dir> --agent <claude\|agy> [--bypass\|--safe] [--parent <moss\|slot>] [--role <r>] [--prompt-file <path>] --wait-ready --detach --json` |
| Atomic 1-step handoff (inherits org/peers/subordinates; `--force-archive-old` for hung; `--request` for Step-Up) | `cc-moss team handoff <old> <new-name> --agent <claude\|agy> --prompt-file <path> --force-archive-old --json` |
| Inspect org chart & role | `cc-moss team tree --json` · `cc-moss team whoami --json` |
| Manage org & peer links | `cc-moss team {enroll,unenroll,parent,role,group,transfer,sync,link,unlink,handoff}` |
| Send prompt to session | `cc-moss send <name> -- "<text>"` |
| Cross-device / instance bus | `cc-moss send <peer>:<slot> -- "<text>"` · `cc-moss send #<inst>:<slot> -- "<text>"` · `cc-moss peer {list,ping,ls,outbox,flush,pull} --json` |
| Wait for state change | `cc-moss wait <name> --until idle --timeout 5m --json` |
| Stream live events | `cc-moss events --follow --slot <name> --json` |
| Read-only inspect & note | `cc-moss moss inspect <name> --json` · `cc-moss note <name> --goal "..."` |
| Safely end / archive (`--end --force` handles compact-hung sessions) | `cc-moss end <name> --archive --json` · `cc-moss archive <name> --end [--force] --json` |
| Restore interrupted session | `cc-moss restore --yes --json <name>` |
| Run 24/7 watchdogs & heartbeats (`cc-moss skill show watchdog`) | `cc-moss watch {register,heartbeat,status,handoff,pause,resume,complete,remove} --json` |
| Check hooks & skill health | `cc-moss doctor --json` · `cc-moss skill status --json` |

## Full Manual (Zero-Drift)

Run `cc-moss skill show` (or `cc-moss skill show --json`) to read the complete, version-matched manual embedded in this binary — covering worker lifecycle, cross-device/multi-instance `peer` bus & `IngressGuard`, `wait`, `events --follow`, `whoami`, `--backend` / `[multiplexer]`, `[restore]`, `activity` / `active_tasks`, `close`/`end`/`archive` semantics, and troubleshooting.
