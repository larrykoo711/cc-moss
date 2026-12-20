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
4. **Follow pyramid governance (`moss-team`).**
   - Same-workspace `cc-moss new` auto-attaches under you (cross-workspace defaults to `moss-kube`); manage only your own strict descendants, never enroll orphans yourself, and use `cc-moss team transfer` or `cc-moss team handoff --request` for cross-branch Step-Up approval.
5. **Enforce Spawn-and-Reap lifecycle discipline.**
   - Every agent spawning temporary/ephemeral workers (`cc-moss new ... --agent <claude|agy>`) owns their full lifecycle from launch through teardown: ALWAYS reap finished, abandoned, or startup-failed (e.g., folder trust or login dialog) workers with `cc-moss end --archive <name> --json`.
   - Never spawn raw `tmux new-session` for managed workers (which bypasses registry tracking and cleanup), never rely on matching the initial tmux name after `cc-moss` renames it (track the `slot_id` returned by `--json`), and never abandon duplicate/numbered zombies (`*-2`, `*-YYYYMMDD*`).

## Complete Command Reference

| Goal | Command |
|---|---|
| Identify current managed session (read-only) | `cc-moss whoami --json` |
| List active & interrupted sessions | `cc-moss ls --json` (`--all` includes closed; `--archived` lists archived) |
| Recent session events (one-shot) | `cc-moss events --json` (`--since <seq> --limit <n> --slot <name>`) |
| Stream live session events (NDJSON) | `cc-moss events --follow --slot <name> --json` |
| Block until a session changes state | `cc-moss wait <name> --until <idle\|stopped\|attention\|any> --timeout <dur> --json` |
| Start a new managed worker session (optional wait + initial prompt) | `cc-moss new <name> -C <workdir> --agent <claude\|agy> [--bypass\|--safe] [--backend <tmux\|rex>] [--parent <moss\|slot>] [--role <role>] [--group <group>] [--peer <slot>] [--prompt <text>\|--prompt-file <path>] [--wait-ready] [--ready-timeout 45s] --detach --json` |
| Atomic 1-command session replacement & handoff | `cc-moss team handoff <old> <new-name> [--agent <claude\|agy>] [-C <dir>] [--bypass\|--safe] [--prompt <text>\|--prompt-file <path>] [--parent <slot\|moss>] [--role <r>] [--group <g>] [--no-copy-peers] [--no-transfer-subordinates] [--archive-old\|--force-archive-old] [--request --reason "..."] [--ready-timeout 45s] --json` |
| Inspect org chart & own org relations | `cc-moss team tree [--json]` · `cc-moss team whoami [--json]` |
| Manage org hierarchy & peer links (`moss-team`) | `cc-moss team {enroll,unenroll,parent,role,group,transfer,sync,link,unlink,handoff}` |
| Send text to a running session | `cc-moss send <name> -- "<text>"` |
| Read-only sanitized screen & hook check | `cc-moss moss inspect <name> --json` |
| Record progress / handoff note | `cc-moss note <name> --goal "<goal>" --state "<state>"` |
| **Safely end & recycle a running session** | `cc-moss end <name> --json` (add `--archive` to archive immediately) |
| Dismiss an already-interrupted session | `cc-moss close <name>` |
| Archive / unarchive (`--end --force` handles compact-hung sessions; single-target `--json` hoists top-level `slot_id`, `archived`, `result`, `status`) | `cc-moss archive <name> [--end [--force]] --json` · `cc-moss unarchive <name> --json` |
| Restore interrupted session(s) | `cc-moss restore --yes --json <name>` |
| Restart a session in place | `cc-moss restart <name> --json` |
| Attach interactively (for humans) | `cc-moss attach <name>` or `cc-moss` (`t`) |
| Check hooks, tools & toolkit skill health | `cc-moss doctor --json` |
| Inspect / install / update / remove toolkit skill | `cc-moss skill status --json` · `cc-moss skill setup --yes` · `cc-moss skill show` · `cc-moss skill remove --yes` |
| Check 24/7 Host Mode Mac readiness | `cc-moss host check --json` |

## Safe Worker Lifecycle (Leader Best Practice)

1. **Identify yourself**: run `cc-moss whoami --json` to confirm your own `slot_id`, `session_id`, `name`, and `agent` before coordinating sibling sessions.
2. **Spawn & brief atomically**:
   ```bash
   cc-moss new <name> -C <workdir> --agent <claude|agy> --parent <me> --role worker --prompt-file /path/to/brief.md --wait-ready --detach --json
   ```
   - `--prompt` / `--prompt-file` (UTF-8, max 64 KiB, validated before spawning) automatically implies `--wait-ready` (and `--detach` when `--json` is passed), waits for a ready empty input prompt (failing fast on crashed launches or folder-trust dialogs), delivers the prompt via bracketed paste + Enter, and returns the registered `slot_id`, actual `session_id`, `status`, `prompt_delivered`, and `team` metadata in one JSON receipt.
   - **AGY registration tip**: Antigravity (`agy`) only fires `SessionStart` on its first prompt. Passing `--prompt` or `--prompt-file` causes AGY to register its `slot_id` and conversation `session_id` immediately in the same `cc-moss new` call (avoiding `slot_id: null`).
3. **Replace / hand off an existing session in one command**:
   ```bash
   cc-moss team handoff <old> <new-name> --agent <claude|agy> --prompt-file /path/to/handoff.md --archive-old --json
   # For a compact-hung / busy session that cannot go idle:
   cc-moss team handoff <old> <new-name> --agent <claude|agy> --prompt-file /path/to/handoff.md --force-archive-old --json
   ```
   - Inherits `<old>`'s `cwd`, active enrolled `parent`, `org_role`, `team_group`, and active enrolled peer links (pass `--no-copy-peers` to skip), spawns & briefs `<new-name>` via `--wait-ready`, **automatically transfers all active enrolled direct subordinates from `<old>` to `<new-name>` BEFORE archiving `<old>`** (pass `--no-transfer-subordinates` to skip; auto-syncs idle subordinates' charters and reports `transferred_subordinates[]` in JSON), and safely ends & archives `<old>` (`--archive-old` for idle-only, `--force-archive-old` for hung/busy sessions).
   - If you do not manage `<old>` (cross-branch peer/Leader request), pass `--request --reason "..."` to submit a tainted escalation to `moss-kube` — Moss triggers a 1-tap Owner Step-Up approval card in Slack DM and executes `moss act team-handoff` once approved.
4. **Wait & observe without busy-polling**:
   - Prefer `cc-moss wait <name> --until idle --timeout 5m --json` (exits `0` on match, `124` on timeout, `1` on invalid arguments, missing slot, signal interruption, or when invoked from a worker/subtask) or `cc-moss events --follow --slot <name> --json` over tight polling loops.
   - Use `cc-moss ls --json` and `cc-moss moss inspect <name> --json` instead of scraping raw state files.
5. **Verify before recycling**: independently verify commits, test outputs, or deliverables before closing the worker.
6. **Recycle cleanly (Spawn-and-Reap)**:
   ```bash
   cc-moss end <name> --json
   # or end and archive in one step (preferred for ephemeral / dated-run workers):
   cc-moss end --archive <name> --json
   # or archive an idle/stopped session (single-target --json includes top-level slot_id, archived, result, status + results[]):
   cc-moss archive <name> --end --json
   ```
   - **Own every launch, including failures**: if `cc-moss new` times out or stalls on a folder-trust or login dialog, immediately reap the failed session with `cc-moss end --archive <slot_id|name> --json` instead of blindly retrying and leaving `*-2` / `*-YYYYMMDD*` zombies behind.
   - Track spawned workers by the `slot_id` returned in `--json` rather than assuming the initial tmux session name stays unchanged after `cc-moss` renames it.
   - `cc-moss end` is idempotent: if the session is running it stops and closes it cleanly; if it already stopped or was interrupted it marks it closed without error.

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
  - **Cross-branch transfer**: `cc-moss team transfer <session>... --to <target-parent> [--reason "..."]` moves directly if every target and `<target-parent>` are in your subtree, or submits one consolidated tainted escalation to your superior / `moss-kube` (for 1-tap Owner Step-Up approval) when crossing branches.
  - **Atomic session handoff**: `cc-moss team handoff <old> <new-name> --agent <claude|agy> --prompt-file <path> [--archive-old|--force-archive-old] --json` enforces pyramid authority (Owner, `moss act team-handoff`, or managing Leader of `<old>`), inherits org placement, active enrolled peers, AND transfers all active enrolled direct subordinates before archiving `<old>`. Use `--request --reason "..."` for cross-branch requests routed through Moss Step-Up.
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
- `cc-moss archive <name>`: hides a stopped session from the main list while keeping it recoverable via `cc-moss unarchive <name>`. Add `--end` only when you want it to stop an *idle* session before archiving. With `--json`, single-target calls expose top-level `slot_id`, `session_id`, `name`, `status`, `archived`, and `result` (plus `reason`/`message` when refused) alongside the `results[]` array.

## Cross-Device & Multi-Instance Peer Bus (`[mesh]`, `[peers.*]`, `[instances.*]`)

`cc-moss` routes messages across machines and across isolated local instances through the same `cc-moss send` command, backed by an embedded fail-closed `IngressGuard` (`cc-moss inbox ingest`) and a durable `LocalOutbox` — with zero extra daemons or open network ports.

### Canonical Three-Part Addressing
- `<slot>` — local default instance (unchanged single-host fast path).
- `#<instance>:<slot>` — another isolated local `cc-moss` instance on the same host (zero SSH; writes directly via `IngressGuard` into the target instance's `SlotInbox`).
- `<peer>:<slot>` or `<peer>#<instance>:<slot>` or `<peer>/<instance>/<slot>` — remote paired machine over SSH `ControlMaster` multiplexing (`BatchMode=yes`, stdin-only JSON envelope, hard timeout).

### Minimal `config.toml` Pairing Example
```toml
[mesh]
device_id = "workstation-a"      # canonical peer key other hosts put in [peers.<device_id>]
instance_id = "default"
ssh_timeout_secs = 4
allow_unknown_peers = false      # fail-closed by default
auto_sync_interval_secs = 60

[peers.studio-b]
ssh_host = "studio-b-tailscale"
cli_path = "/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli"
allow_inbound = true
allow_outbound = true

[instances.sandbox]
state_dir = "~/.local/state/cc-moss-sandbox"
allow_inbound = true
allow_outbound = true
```

### Delivery Guarantees, One-Way SSH & Error Codes
- **Embedded `IngressGuard` (4 deterministic gates)**: every cross-device envelope must pass `cc-moss inbox ingest` before touching `SlotInbox` (never raw `tmux send-keys`):
  - `403 unauthorized_peer` / `unauthorized_instance` / `peer_mismatch` — sender is not allowlisted with `allow_inbound = true`. Not queued in Outbox.
  - `404 target_not_found` — target slot does not exist on the remote host.
  - `409 fencing_rejected` — stale `--epoch` rejected against monotonic watermark or local watchdog epoch (anti-split-brain). Not queued in Outbox.
  - `410 expired` — envelope exceeded TTL. Not queued in Outbox.
  - `duplicate` — `msg_id` already processed (idempotent success, zero duplicate delivery).
  - **Zero-trust demotion**: cross-device messages always arrive with `from_relation = "peer"` and `from_slot_id = None`; remote peers can never spoof the local Owner.
- **Offline & One-Way SSH (`LocalOutbox` + `peer pull`)**: when SSH times out (target laptop asleep or inbound SSH blocked by ACL), `cc-moss send` queues the envelope in `<state>/mesh/outbox/<peer>.json` (folding repeated `--dedup-key` entries in place). Pass `--no-queue` to fail immediately instead. When the hub host is awake, its daemon automatically runs `flush` + `pull` every `auto_sync_interval_secs` (exponential backoff on unreachable peers) and on network wake; you can also trigger manually via `cc-moss peer flush [<peer>]` or `cc-moss peer pull <peer>`.
- **Peer commands**: `cc-moss peer list`, `cc-moss peer ping <peer>`, `cc-moss peer ls <peer> [--all]`, `cc-moss peer outbox [<peer>]`, `cc-moss peer flush [<peer>]`, `cc-moss peer pull <peer>` (all support `--json`).

## `cc-moss skill` vs `cc-moss moss skill`

- `cc-moss skill {setup,status,show,remove}` manages bundled global skills (`cc-moss-toolkit`, `cc-moss-watchdog`, `cc-moss-device` under `~/.claude/skills/` and `~/.gemini/skills/`). Run `cc-moss skill show watchdog` or `cc-moss skill show device` for those handbooks. User-customized (`foreign`) copies without the managed header are never overwritten or deleted.
- `cc-moss moss skill {propose,patch,list,show,approve,reject,rollback}` manages Moss's own persistent self-evolving skill library under `<state>/moss/skills-user/`.
