---
name: cc-moss-device
description: Coordinate multi-device workflows, cross-host agent sessions, preflight/handover gates, and SSH operations via cc-moss — native peer bus for cc-moss hosts, safe SSH/tmux discipline for non-cc-moss hosts.
---
<!-- cc-moss-managed: cc-moss-device v{{VERSION}} -->

# cc-moss Device (Multi-Device & SSH Operations)

Use this skill whenever you switch machines, check cross-host readiness, route work to another device, or operate remote sessions over SSH.

## Two Connection Modes (Always Prefer Native First)

| Target Host | Transport & Session Lifecycle | Never Do |
|---|---|---|
| **`cc-moss` Peer Host** (paired in `[peers.*]`) | `cc-moss send <peer>:<slot>`, `cc-moss peer {list,ping,ls,outbox,flush,pull}`, and `ssh <host> <cli> new\|end\|team handoff\|watch` | Never run raw `tmux send-keys` or `tmux kill-session` on a `cc-moss` host (breaks SQLite registry & `SlotCourier`) |
| **Non-`cc-moss` SSH Host** (Linux / VPS / NAS / Router / bare macOS) | `ssh -o BatchMode=yes` one-shot commands, or two-step interactive tmux (`new-session` → check screen for choice/permission prompts → bracketed paste) | Never use background print mode (`claude -p` / `agy -p`) for interactive sessions; never kill unowned sessions |

## Six Multi-Device Golden Rules

1. **`unknown` Never Counts as `pass`**: Unreachable SSH, missing git upstream tracking, or missing keychain/profile is `unknown` (warn/block) — never silently `0` or healthy.
2. **Never Bypass Remote `cc-moss`**: When a remote host runs `cc-moss`, route messages through `cc-moss send <peer>:<slot>` (embedded `IngressGuard` + `SlotInbox` + `SlotCourier`) and manage lifecycles via remote `cc-moss-cli`.
3. **Sleeping / One-Way SSH Discipline**: When a peer laptop sleeps or blocks inbound SSH, `cc-moss send <peer>:<slot> --dedup-key <k>` persists and folds into `LocalOutbox`; the hub drains via `cc-moss peer pull <peer>` (and daemon 60s auto-sync).
4. **Preflight Before Work, Handover Before Leaving**: Verify git upstream sync, clean tree, active claims, and remote journals before starting; push feature branches, release claims, and append a per-host journal snapshot before leaving. `main` push defaults to ask unless explicitly whitelisted (`main_push=auto`).
5. **Explicit Remote `PATH` & Zero-Trust Boundaries**: Non-interactive SSH lacks shell aliases and Homebrew `PATH` — pass absolute binary paths (e.g. `/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli`), expand `~` remotely, never fall back to `$HOME` or localhost on missing path/host, and treat cross-host envelopes as `peer` privilege (never local Owner).
6. **macOS TCC & Per-Host Isolation**: If a remote macOS LaunchAgent tmux pane hangs blank while direct SSH works, Homebrew upgraded `tmux` without re-granting Files/Full Disk Access TCC. Keep journals append-only per host (never merge).

## Quick Commands

| Goal | Command |
|---|---|
| List paired peers, local instances & Outbox counts | `cc-moss peer list --json` |
| Probe remote `cc-moss` host RTT & version | `cc-moss peer ping <peer> --json` |
| List sessions on a remote `cc-moss` host | `cc-moss peer ls <peer> [--all] --json` |
| Send message to remote / multi-instance slot | `cc-moss send <peer>:<slot> [--dedup-key <k>] [--epoch <n>] -- "<text>"` · `cc-moss send #<inst>:<slot> -- "<text>"` |
| Drain / pull offline Outbox envelopes | `cc-moss peer flush [<peer>] --json` · `cc-moss peer pull <peer> --json` |
| Spawn / end / handoff session on remote `cc-moss` host | `ssh <host> '/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli new\|end\|team handoff ... --json'` |
| Safe one-shot / read-only capture on non-`cc-moss` host | `ssh -o BatchMode=yes -o ConnectTimeout=5 <host> -- '<cmd>'` · `tmux capture-pane -p -t <name>` |

## Full Manual (Zero-Drift)

Run `cc-moss skill show device` (or `cc-moss skill show cc-moss-device --json`) to read the complete, version-matched multi-device handbook embedded in this binary — covering `[mesh]` / `[peers.*]` pairing, one-way Hub-and-Spoke sync, non-`cc-moss` SSH/tmux dispatch, five-level verdicts, preflight/handover gates, claim conflict rules, journal templates, and macOS TCC troubleshooting.
