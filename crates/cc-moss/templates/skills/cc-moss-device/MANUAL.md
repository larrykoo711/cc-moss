# cc-moss Device Manual (v{{VERSION}})

Zero-drift multi-device operational handbook embedded directly in `cc-moss` v{{VERSION}}. Use this manual to pair `cc-moss` hosts, operate non-`cc-moss` servers over SSH, run preflight/handover gates when switching machines, and avoid cross-device split-brain or macOS TCC pitfalls.

## 1. Positioning & Two-Mode Decision Tree

Cross-device collaboration separates three orthogonal layers:

| Layer | Owner | Responsibility |
|---|---|---|
| **Code & Artifacts** | Git (`origin` + feature branches) | Source synchronization; workers push feature branches only, leader merges `main`. |
| **Session Bus & Lifecycle** | `cc-moss` (`peer` bus / `IngressGuard` / `watch`) | Native cross-host messaging, `LocalOutbox` folding, fencing epochs, and safe tmux session lifecycle. |
| **Multi-Device Discipline** | `cc-moss-device` (this handbook) | Connection mode selection, preflight/handover gates, capability probing, broadcast claims, per-host journals, and non-`cc-moss` SSH rules. |

### Mode Selection
1. **Does the target run `cc-moss`?**
   - **Yes → Mode A (`cc-moss` Peer Host)**: Pair via `[mesh]` + `[peers.*]` and use `cc-moss send <peer>:<slot>`, `cc-moss peer ...`, and remote `cc-moss-cli` over SSH. **Never** bypass `cc-moss` with raw `tmux send-keys` or `tmux kill-session`.
   - **No → Mode B (Non-`cc-moss` SSH Host — Linux, VPS, NAS, router, bare macOS)**: Use strict non-interactive SSH (`BatchMode=yes`), explicit `PATH`, and two-step interactive tmux dispatch with choice-prompt guards.

---

## 2. Mode A — Native `cc-moss` Peer Bus & Multi-Instance Pairing

### 2.1 Canonical Three-Part Addressing
- `<slot>` — local default instance (`cc-moss send worker-1 -- "..."`).
- `#<instance>:<slot>` — isolated sibling instance on the same host (zero SSH; validated against `[instances.*]` ACL and written directly via `IngressGuard`).
- `<peer>:<slot>` / `<peer>#<instance>:<slot>` / `<peer>/<instance>/<slot>` — remote paired machine over SSH `ControlMaster` multiplexing (`BatchMode=yes`, stdin-only JSON envelope, hard timeout).

### 2.2 Pairing Configuration (`~/.config/cc-moss/config.toml`)
Always name `[peers.<device_id>]` using the remote machine's exact `[mesh] device_id` so inbound `IngressGuard` allowlist lookup matches symmetrically:

```toml
[mesh]
device_id = "workstation-a"      # canonical ID used by other hosts in [peers.<id>]
instance_id = "default"
ssh_timeout_secs = 4
allow_unknown_peers = false      # fail-closed by default
auto_sync_interval_secs = 60

[peers.studio-b]
ssh_host = "studio-b-tailscale"  # prefer Tailscale/VPN alias reachable both home & away
cli_path = "/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli"
allow_inbound = true
allow_outbound = true

[instances.sandbox]
state_dir = "~/.local/state/cc-moss-sandbox"
allow_inbound = true
allow_outbound = true
```

### 2.3 Zero-Relay P2P WebSocket Mesh & Multi-Zone Isolation (Personal vs Work)
For `<15 ms` full-duplex messaging — even to laptops with **zero inbound ports** — pair peers with P2P WebSocket + OS Keychain PSK (`cc-moss.mesh`). When a laptop manages two isolated networks (e.g. `home` vs `office` VPCs), define separate `[zones.<name>]` blocks with `allow_cross_zone_relay = false`:

```toml
# Laptop (multi-homed controller / SED — opens 0 inbound TCP ports)
[mesh]
device_id = "workstation-a"
role = "sed"
allow_cross_zone_relay = false   # hard isolation: never relay or leak metadata across zones

[zones.home]
hubs = ["studio-home"]

[zones.office]
hubs = ["mini-office-a", "mini-office-b"]   # 2s automatic failover within the same zone

# Always-on Hub (router — binds ONLY Tailscale/LAN IP, never 0.0.0.0)
# [mesh]
# device_id = "studio-home"
# role = "router"
# listen_addr = "100.64.0.2:17421"
```

Pair PSKs without putting secrets in `config.toml` or argv:
```bash
# On the controller: generate 32-byte PSK into Keychain and pipe to remote peer over SSH
cc-moss peer pair studio-home --zone home --ws-url ws://100.64.0.2:17421/mesh --print-psk --json \
  | jq -r .psk | ssh studio-home 'cc-moss-cli peer pair workstation-a --zone home --psk-stdin'

# Inspect live WS tunnels, RTTs, sleep state, and PSK readiness
cc-moss peer status --json
cc-moss peer ping studio-home --json    # uses live WS (<15ms) when connected, SSH fallback otherwise
```

- **Lid-close / sleep**: macOS `willSleep` writes `power_state: "sleeping"` → controller sends `WILL_SLEEP` to all connected zones → Hubs buffer messages (`202 buffered_at_hub`) and stream them back on `WakeReady`.
- **Automatic fallback**: if WS is down or unconfigured, `cc-moss send <peer>:<slot>` seamlessly falls back to pure SSH + `LocalOutbox` folding.

### 2.4 Hub-and-Spoke & One-Way SSH Fallback (Sleeping Laptops)
When an always-on host (`studio-b`) cannot initiate inbound SSH into a mobile laptop (`workstation-a`) because of Tailscale ACLs, firewall rules, or lid-close sleep:
1. Set `ssh_timeout_secs = 1` on `studio-b`'s `[peers.workstation-a]` entry.
2. **Downlink (`workstation-a` → `studio-b`)**: `cc-moss send studio-b:<slot> -- "..."` delivers directly in ~100–350ms through `studio-b`'s embedded `IngressGuard` → `SlotInbox` → `SlotCourier`.
3. **Uplink (`studio-b` → `workstation-a`)**: `cc-moss send workstation-a:<slot> --dedup-key "<key>" -- "..."` times out cleanly in 1s and folds into `studio-b`'s durable `LocalOutbox` (`<state>/mesh/outbox/workstation-a.json`).
4. **Automatic Drain**: Whenever `workstation-a` is awake, its `cc-moss daemon` automatically runs `flush` + `pull` every `auto_sync_interval_secs` (60s) and on network wake (`cc-moss peer pull studio-b`), ingesting envelopes through `workstation-a`'s `IngressGuard` and ACKing delivered IDs back to `studio-b`.

### 2.4 Embedded `IngressGuard` Verdicts
Every cross-device envelope enters through `cc-moss inbox ingest`:
- **`accepted`**: verified allowlist, fresh TTL, valid fencing `epoch`, unseen `msg_id`, demoted strictly to `from_relation = "peer"` (`from_slot_id = None`), queued into `SlotInbox`.
- **`duplicate`**: `msg_id` already seen (idempotent exit `0`, zero duplicate tmux injection).
- **`403 unauthorized_peer` / `unauthorized_instance` / `peer_mismatch`**: sender not allowlisted with `allow_inbound = true` (never queued in Outbox).
- **`404 target_not_found`**: target slot missing on remote host.
- **`409 fencing_rejected`**: stale `--epoch` rejected against monotonic watermark or local `cc-moss watch` epoch (kills zombie split-brain watchdogs; never queued in Outbox).
- **`410 expired`**: envelope exceeded TTL (never queued in Outbox).

### 2.5 Remote Lifecycle Management on `cc-moss` Hosts
Because `cc-moss send` delivers messages while lifecycle operations stay explicit, invoke the remote `cc-moss-cli` directly over SSH (never raw `tmux`):
```bash
CLI=/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli
# Spawn managed worker/watcher remotely
ssh studio-b "$CLI new worker-24h -C ~/work/project --agent agy --bypass --role watcher --wait-ready --detach --json"
# Inspect remote sessions & watchdogs
cc-moss peer ls studio-b --json
ssh studio-b "$CLI watch status --json"
# Safely end & archive (marks closed-by-user and cleans SIGHUP-ignoring children)
ssh studio-b "$CLI end worker-24h --archive --json"
```

---

## 3. Mode B — Operating Non-`cc-moss` Hosts Over SSH

For Linux servers, VPS nodes, NAS boxes, routers, or bare macOS hosts without `cc-moss`:

1. **Always use non-interactive SSH hygiene**:
   - Pass `-o BatchMode=yes -o ConnectTimeout=5` so missing keys or prompts fail fast instead of hanging.
   - Prepend an explicit remote `PATH` (e.g. `/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:/usr/bin:/bin`); never rely on interactive zsh/bash aliases.
   - Expand `~` on the remote side and verify target directories exist before executing (`cd <dir> || exit 4`); never silently fall back to `$HOME` or localhost if a host/path is missing.
2. **Two-Step Interactive tmux Dispatch** (for remote coding agents on non-`cc-moss` hosts):
   - **Never** launch background print mode (`claude -p` / `agy -p`) for multi-turn agent tasks (blank pane, 0-byte live visibility, unrecoverable prompts).
   - Step 1: Create a detached tmux session (`tmux new-session -d -s <host_slug> -c <dir> <agent_cmd>`), wait until the prompt is visibly ready.
   - Step 2: Run `tmux capture-pane -p -t <name>` before sending text. **Refuse to send** if the screen shows a permission/trust/selection dialog (exit non-zero and surface to the human rather than blindly pressing Enter).
   - Step 3: Inject multiline briefs via `tmux load-buffer` + `tmux paste-buffer -p` (bracketed paste) followed by a single `Enter`, then go silent — never tight-poll the pane.
3. **Strict Ownership Boundary**:
   - Only kill tmux sessions you explicitly spawned (`--kill` on own task slug). Never kill pre-existing human or long-lived registered sessions.
   - Never hijack an active human terminal with `tmux attach`; print the attach command for the operator instead.

---

## 4. Multi-Device Git Discipline: Verdicts, Preflight, Handover, Claims & Journals

When a workspace is developed across multiple machines, apply these five universal checks (whether stored in workspace `.device/` metadata or run manually):

### 4.1 Five-Level Verdict Model (`unknown` Never Passes)
| Verdict | Meaning | Gate Behavior |
|---|---|---|
| `pass` | Verified healthy / clean / aligned | Proceed |
| `warn` | Notable drift or advisory | Proceed with visibility |
| `block` | Hard conflict (dirty uncommitted work, unpushed branch, conflicting claim on `main`) | Stop and resolve first |
| `unknown` | Probe failed, SSH unreachable, no upstream branch, or missing keychain/profile | **Never treat as `pass` or `0`** — always surface as `warn`/`block` |
| `pending` | Data source not yet configured | Excluded from pass counts |

### 4.2 Preflight (Before Starting Work on a Machine)
1. **Sync check**: `git fetch` across repos; verify no repo or mirror is behind `origin`.
2. **Cleanliness**: Check `git status --short` for leftover dirty files from a prior session.
3. **Claims check**: Inspect active broadcast claims from other hosts:
   - Same repo + same task + same branch → **BLOCK**
   - Different tasks both targeting `main` → **BLOCK**
   - Same task on different branches → **WARN**
   - Independent feature branches or distinct repos → **PASS**
4. **Remote journal check**: Read the most recent journal from the previous active host for uncommitted notes, handoff caveats, or open blockers.
5. **Commit identity & capability check**: Verify `git config --local user.email` and required tool capabilities (SSH, kubeconfig, signing certs) actually work on this host.

### 4.3 Handover (Before Closing Laptop / Switching Machines)
1. **No stranded local edits**: Commit and push all active feature branches (`git push origin <feature>`).
2. **`main_push` rule**: Pushing to `main` defaults to **ask** unless explicitly marked `main_push=auto` for mirror/archive repos. Feature branches may push freely.
3. **Release active claims**: Release only this host's own claim files (never delete another host's claim).
4. **Append per-host journal**: Write one append-only snapshot per host per day (never merge journals across hosts!) covering:
   - Current repos / branches / HEAD commits
   - Any intentional dirty files (human-annotated: intentional vs forgot)
   - Active background tasks / ports / watchdogs left running
   - Unfinished TODOs & next entry point
   - Pitfalls / lessons learned for the next machine

---

## 5. Cross-Device Agent-to-Agent Module Delegation

When delegating substantial coding work to a remote host:
1. **Delegate modules, not tiny tasks**: Remote agents can orchestrate their own local subagents; sending one-line tasks creates round-trip bottlenecks.
2. **Structured Envelope**: Specify `TASK`, `DEVICE`, `REPO + feature branch`, `INPUTS` (must already be pushed to `origin`!), `DELIVER`, and `OUTBOX` path or `cc-moss send <hub>:<leader>` callback target.
3. **Fixed Guardrails**: Remote workers push **feature branches only** (never `main`), never touch shared production clusters unless authorized, and write verifiable evidence (`commits`, `verify` output, `not-done`, `blockers`).
4. **Independent Review**: A worker's "done" is a self-report, not acceptance. The coordinating leader fetches the feature branch, reviews the diff, runs acceptance gates, and owns final merge/release.

---

## 6. Known Pitfalls & Troubleshooting

1. **macOS LaunchAgent `tmux` TCC Blank Pane**: After Homebrew upgrades `tmux`, macOS does not carry over Files & Folders / Full Disk Access TCC approval from the old binary. Symptom: new panes hang completely blank (`getcwd() -> open(".")`) while direct SSH commands work normally. Fix: re-grant Files & Folders / Full Disk Access to the new `tmux` binary in System Settings → Privacy & Security, then restart the tmux server.
2. **Non-Interactive SSH Missing `cc-moss-cli`**: Always invoke `/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli` (or set `cli_path` in `[peers.<id>]`), as non-interactive SSH does not source `~/.zshrc`.
3. **macOS Unix Socket `sun_path` 104-Byte Limit**: Keep SSH `ControlPath` short (`cc-moss` automatically handles long temp paths cleanly; avoid deep custom socket directories).
4. **Zsh `local path` Footgun**: Never name a local shell variable `path` in zsh scripts — it is tied to `PATH` and wipes command resolution for the entire function scope.
5. **Independent Repo Check**: Never use `git rev-parse --git-dir` to test if a subdirectory is its own repo (it succeeds inside parent repos). Normalize (`cd -P; pwd -P`) and require `git rev-parse --show-toplevel` to equal the declared path.
6. **Verify Both Sides on `403 unauthorized_peer`**: Confirm `[mesh] device_id` on the sender matches the exact `[peers.<device_id>]` table key on the receiver AND `allow_inbound = true` is set.
