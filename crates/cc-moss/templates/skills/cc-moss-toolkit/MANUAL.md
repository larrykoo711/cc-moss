# cc-moss Toolkit Manual (v{{VERSION}})

Zero-drift operational manual embedded directly in `cc-moss` v{{VERSION}}. Use `cc-moss` whenever you orchestrate, inspect, or clean up local Claude Code (`claude`) or Antigravity (`agy`) tmux sessions on this machine.

## Golden Rules

1. **Never run raw `tmux kill-session` on a session managed by `cc-moss`.**
   - Always stop managed sessions with `cc-moss end <name>` (or `cc-moss end --archive <name> --json`).
   - Why: `cc-moss end` marks the slot `closed-by-user` in the registry **before** tearing down tmux, preventing false "session stopped" alerts, and cleans up SIGHUP-ignoring child processes (such as `agy`) so no `PPID=1` orphans linger.
   - Only use raw `tmux kill-session` for plain, unmanaged tmux sessions that do not appear in `cc-moss ls --all --json`.
2. **Never end Moss itself.**
   - Moss is protected; use `cc-moss moss stop` / `cc-moss moss restart` only when explicitly asked by the user.
3. **Only touch sessions you own** (or that the user explicitly asked you to act on).

## Complete Command Reference

| Goal | Command |
|---|---|
| Identify current managed session (read-only) | `cc-moss whoami --json` |
| List active & interrupted sessions | `cc-moss ls --json` (`--all` includes closed; `--archived` lists archived) |
| Recent session events (one-shot) | `cc-moss events --json` (`--since <seq> --limit <n> --slot <name>`) |
| Stream live session events (NDJSON) | `cc-moss events --follow --slot <name> --json` |
| Block until a session changes state | `cc-moss wait <name> --until <idle\|stopped\|attention\|any> --timeout <dur> --json` |
| Start a new managed worker session | `cc-moss new <name> -C <workdir> --agent <claude\|agy> [--backend <tmux\|rex>] [--parent <moss\|slot>] [--role <role>] [--group <group>] [--peer <slot>] --detach --json` |
| Inspect org chart & own org relations | `cc-moss team tree [--json]` · `cc-moss team whoami [--json]` |
| Manage org hierarchy & peer links (`moss-team`) | `cc-moss team {enroll,unenroll,parent,role,group,transfer,sync,link,unlink}` |
| Send text to a running session | `cc-moss send <name> -- "<text>"` |
| Read-only sanitized screen & hook check | `cc-moss moss inspect <name> --json` |
| Record progress / handoff note | `cc-moss note <name> --goal "<goal>" --state "<state>"` |
| **Safely end & recycle a running session** | `cc-moss end <name> --json` (add `--archive` to archive immediately) |
| Dismiss an already-interrupted session | `cc-moss close <name>` |
| Archive / unarchive a stopped session | `cc-moss archive <name> --json` · `cc-moss unarchive <name> --json` |
| Restore interrupted session(s) | `cc-moss restore --yes --json <name>` |
| Restart a session in place | `cc-moss restart <name> --json` |
| Attach interactively (for humans) | `cc-moss attach <name>` or `cc-moss` (`t`) |
| Check hooks, tools & toolkit skill health | `cc-moss doctor --json` |
| Inspect / install / update / remove toolkit skill | `cc-moss skill status --json` · `cc-moss skill setup --yes` · `cc-moss skill show` · `cc-moss skill remove --yes` |
| Check 24/7 Host Mode Mac readiness | `cc-moss host check --json` |

## Safe Worker Lifecycle (Leader Best Practice)

1. **Identify yourself**: run `cc-moss whoami --json` to confirm your own `slot_id`, `session_id`, `name`, and `agent` before coordinating sibling sessions.
2. **Spawn**: run `cc-moss new <name> -C <workdir> --agent <claude|agy> --detach --json` and record the returned `name`, `session_id`, and `tmux` receipt.
3. **Wait & brief**: wait until the target pane shows a ready prompt (never type into a folder-trust or permission dialog), then hand off a self-contained brief with explicit verification criteria and deliverable paths.
4. **Wait & observe without busy-polling**:
   - Prefer `cc-moss wait <name> --until idle --timeout 5m --json` (exits `0` on match, `124` on timeout, `1` on invalid arguments, missing slot, signal interruption, or when invoked from a worker/subtask) or `cc-moss events --follow --slot <name> --json` over tight polling loops.
   - Use `cc-moss ls --json` and `cc-moss moss inspect <name> --json` instead of scraping raw state files.
5. **Verify before recycling**: independently verify commits, test outputs, or deliverables before closing the worker.
6. **Recycle cleanly**:
   ```bash
   cc-moss end <name> --json
   # or end and archive in one step:
   cc-moss end --archive <name> --json
   ```
   `cc-moss end` is idempotent: if the session is running it stops and closes it cleanly; if it already stopped or was interrupted it marks it closed without error.

## Self-Identity & Environment Contract (`cc-moss whoami`)

- Every session launched via `cc-moss new`, `restore`, or `restart` (both `claude` and `agy`) receives `CC_MOSS_SLOT_ID`, `CC_MOSS_SESSION_ID`, and `CC_MOSS_SESSION_NAME`.
- Subshells or subagents that inherit `CC_MOSS_SLOT_ID` cannot hijack a parent slot: `SessionStart` only adopts the hinted `slot_id` when `CC_MOSS_SESSION_ID` strictly equals the new `session_id`, the ID is a canonical ULID, and no row with that `slot_id` already exists.
- `cc-moss whoami [--json]` opens the registry strictly read-only (zero writes, never touches `registry.changed`) and resolves identity in three verified tiers:
  1. `env`: `CC_MOSS_SLOT_ID` verified against the current tmux pane, Rex block, or ancestor PID chain (forged or stale cross-pane values are rejected);
  2. `tmux_pane` / `rex_block`: current `TMUX` + `TMUX_PANE` or `REX_BLOCK` (+ `REX_SESSION`) matching a live running slot;
  3. `ancestor_pid`: nearest running slot PID in the current process ancestor chain.
- Outside any managed session, `cc-moss whoami --json` exits `0` with `"managed": false` and `null` slot fields.

## Organization Chart & Pyramid Governance (`moss-team`)

In Host mode (`moss-kube`), sessions form a strict pyramid rooted at `moss`:

- **Inspection**: `cc-moss team tree [--json]` displays the full hierarchy, unmanaged/orphan pool, and Slack summary; `cc-moss team whoami [--json]` prints your current superior, authorized lateral peers, subordinates, and authorized Slack channels.
- **Spawning with placement (`cc-moss new`)**: pass `--parent <moss|slot>`, `--role <role>`, `--group <group>`, and repeatable `--peer <slot>`. When `--parent` is omitted by an enrolled caller, same-workspace or same-group (including sibling git worktrees) launches auto-attach under the caller; cross-workspace launches default to `moss`. Non-Owner callers may only target `--parent` or `--peer` inside their own subtree (and `--parent moss`).
- **Pyramid authority**:
  - **Enroll / unenroll orphans** (`team enroll`, `team unenroll`): restricted to Owner or `moss-kube` (via `cc-moss moss act team-enroll|team-unenroll`).
  - **Downward management** (`team role`, `team group`, `team parent`, `team sync`, `team link`, `team unlink`): an enrolled session may manage only its own strict descendants (and in-subtree links/reparenting) — never itself, superiors, peers, or outside branches.
  - **Cross-branch transfer**: `cc-moss team transfer <subordinate> --to <target-parent> [--reason "..."]` moves directly if `<target-parent>` is in your subtree, or escalates to your direct superior / `moss-kube` when crossing branches.
  - **Live charter sync**: `cc-moss team sync <session> [--force]` pushes an updated org charter into an idle running session with an empty prompt (and `/clear` / `/compact` automatically reset `injected_rev` so the charter re-injects on the next turn).

## Protocol-First Activity, Active Subtasks & Restore Policy

- **`activity` (`Hook > OSC 7501 > Heuristic`)**: `cc-moss ls --json`, `cc-moss moss inspect --json`, and `cc-moss wait --json` report a canonical `activity` object (`state`: `idle | working | blocked | done | failed`, optional `reason`: `permission | question | input`, and `source`: `hook | osc7501 | heuristic`).
- **`active_tasks`**: live snapshots expose running background child commands, active subagents, and session-level loops without scraping terminal buffers.
- **`[restore]` policy**: restrict automated or manual restores via `cc-moss config set` keys `restore.allowed_dirs`, `restore.denied_dirs`, `restore.bypass_policy` (`allow | strip | only_in_sandbox`), `restore.extra_keep_flags`, and `restore.drop_flags`.

## Experimental Rex Backend (`[multiplexer]`)

- Default user-session multiplexer is `tmux` (100% unchanged unless explicitly opted in).
- Opt in per session with `cc-moss new <name> --backend rex --detach --json`, or set a default via `cc-moss config set multiplexer.backend rex` (optional `[multiplexer] rex_server` in `config.toml`; override binary with `CC_MOSS_REX_BIN`).
- **Boundaries**: Moss itself and channel workers always stay on isolated tmux; `cc-moss restore` and in-place `cc-moss restart` remain tmux-only (`restart` returns `reason: "unsupported-backend"` on Rex slots — use `end` + `new` instead).

## Notes on `close` vs `end` vs `archive`

- `cc-moss end <name>`: **stops a running session** and marks it cleanly closed (works for both `claude` and `agy`, no false interrupted alert).
- `cc-moss close <name>`: dismisses an **already-interrupted** session from the restore list (refuses running sessions).
- `cc-moss archive <name>`: hides a stopped session from the main list while keeping it recoverable via `cc-moss unarchive <name>`. Add `--end` only when you want it to stop an *idle* session before archiving.

## `cc-moss skill` vs `cc-moss moss skill`

- `cc-moss skill {setup,status,show,remove}` manages this bundled global toolkit skill (`cc-moss-toolkit` under `~/.claude/skills/` and `~/.gemini/skills/`). User-customized (`foreign`) copies without the managed header are never overwritten or deleted.
- `cc-moss moss skill {propose,patch,list,show,approve,reject,rollback}` manages Moss's own persistent self-evolving skill library under `<state>/moss/skills-user/`.
