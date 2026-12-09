---
name: cc-moss-toolkit
description: Manage Claude Code and Antigravity (agy) tmux sessions through cc-moss — list, spawn, send instructions, inspect, note, restore, and safely end/recycle sessions without triggering false "session stopped" alerts or leaking orphan processes. Use whenever creating, steering, inspecting, or closing managed agent sessions.
---
<!-- cc-moss-managed: cc-moss-toolkit v{{VERSION}} -->

# cc-moss Toolkit

Use `cc-moss` whenever you orchestrate, inspect, or clean up local Claude Code (`claude`) or Antigravity (`agy`) tmux sessions on this machine.

## Golden Rules

1. **Never run raw `tmux kill-session` on a session managed by `cc-moss`.**
   - Always stop managed sessions with `cc-moss end <name>` (or `cc-moss end --archive <name> --json`).
   - Why: `cc-moss end` marks the slot `closed-by-user` in the registry **before** tearing down tmux, preventing false "session stopped" alerts, and cleans up SIGHUP-ignoring child processes (such as `agy`) so no `PPID=1` orphans linger.
   - Only use raw `tmux kill-session` for plain, unmanaged tmux sessions that do not appear in `cc-moss ls --all --json`.
2. **Never end Moss itself.**
   - Moss is protected; use `cc-moss moss stop` / `cc-moss moss restart` when explicitly asked by the user.
3. **Only touch sessions you own** (or that the user explicitly asked you to act on).

## Command Reference

| Goal | Command |
|---|---|
| List active & interrupted sessions | `cc-moss ls --json` (`--all` includes closed; `--archived` lists archived) |
| Recent session events | `cc-moss events --json` |
| Start a new managed worker session | `cc-moss new <name> -C <workdir> --agent <claude\|agy> --detach --json` |
| Send text to a running session | `cc-moss send <name> -- "<text>"` |
| Read-only sanitized screen & hook check | `cc-moss moss inspect <name> --json` |
| Record progress / handoff note | `cc-moss note <name> --goal "<goal>" --state "<state>"` |
| **Safely end & recycle a running session** | `cc-moss end <name> --json` (add `--archive` to archive immediately) |
| Dismiss an already-interrupted session | `cc-moss close <name>` |
| Archive / unarchive a stopped session | `cc-moss archive <name> --json` · `cc-moss unarchive <name> --json` |
| Restore interrupted session(s) | `cc-moss restore --yes --json <name>` |
| Attach interactively (for humans) | `cc-moss attach <name>` or `cc-moss` (`t`) |
| Check hooks, tools & toolkit skill health | `cc-moss doctor --json` |
| Check 24/7 Host Mode Mac readiness | `cc-moss host check --json` |

## Safe Worker Lifecycle (Leader Best Practice)

1. **Spawn**: run `cc-moss new <name> -C <workdir> --agent <claude|agy> --detach --json` and save the returned session `name` / `id`.
2. **Wait & brief**: wait until the target pane shows a ready prompt (never type into a folder-trust or permission dialog), then hand off a self-contained brief with explicit verification criteria and deliverable paths.
3. **Observe**: check `cc-moss ls --json` and `cc-moss moss inspect <name> --json` instead of scraping raw state files.
4. **Verify before recycling**: independently verify commits, test outputs, or deliverables before closing the worker.
5. **Recycle cleanly**:
   ```bash
   cc-moss end <name> --json
   # or end and archive in one step:
   cc-moss end --archive <name> --json
   ```
   `cc-moss end` is idempotent: if the session is running it stops and closes it cleanly; if it already stopped or was interrupted it marks it closed without error.

## Notes on `close` vs `end` vs `archive`

- `cc-moss end <name>`: **stops a running session** and marks it cleanly closed (works for both `claude` and `agy`, no false interrupted alert).
- `cc-moss close <name>`: dismisses an **already-interrupted** session from the restore list (refuses running sessions).
- `cc-moss archive <name>`: hides a stopped session from the main list while keeping it recoverable via `cc-moss unarchive <name>`. Add `--end` only when you want it to stop an *idle* session before archiving.
