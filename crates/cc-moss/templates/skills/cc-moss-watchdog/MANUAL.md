# cc-moss Watchdog Manual (v{{VERSION}})

Zero-drift operational manual embedded directly in `cc-moss` v{{VERSION}}. Use this handbook to design, run, hand off, and retire resilient 24/7 watchdogs for services, multi-host fleets, rollouts, and multi-agent swarms without token burn, alert fatigue, split-brain duplicates, or zombie loops.

## 1. Three-Layer Architecture (`L0` vs `L1` vs `L2`)

Separate liveness, protocol state, and domain checks into three clean layers so no single layer depends on an LLM staying awake:

| Layer | Owner | Responsibility | Token Cost |
|---|---|---|---|
| **L0 — Daemon Patrol** | `cc-moss` daemon | Host & tmux/Rex slot liveness, dead-man's switch (detects overdue watchdogs whose heartbeats stopped), crash recovery | 0 tokens |
| **L1 — Watchdog Protocol** | `cc-moss watch` registry | Durable watchdog state on disk: fencing `epoch`, fingerprint dedup + cooldown (`should_alert`), 3-Strike Circuit Breaker (`allow_self_heal` / `circuit_open`), handoff & completion lifecycle | 0 tokens |
| **L2 — Domain Probes & Escalation** | Tier-0 scripts + on-demand LLM slot | Deterministic probes returning compact JSON diffs; wakes the LLM **only** on state transitions, anomalies, circuit-open incidents, or scheduled digests | 0 tokens on steady ticks; bounded tokens on incidents |

```text
cron / launchd / systemd / loop
        │
        ▼
[Tier-0 Runner] (flock + adaptive cadence)
   ├── runs L2 probes (probes.d/*.sh) -> JSON diff
   ├── calls `cc-moss watch heartbeat` (L1 fencing + dedup + 3-strike breaker)
   ├── appends 1 line to ledger.jsonl
   └── ONLY if `should_alert=true` or `circuit_open=true`:
          ├── allowlisted idle-guarded L1 self-heal (if `allow_self_heal=true`)
          └── write Outbox event / wake LLM slot for Evidence Card escalation
```

## 2. Six Golden Contracts (Operational Detail)

1. **0-Token Probe First (Two-Tier Loop)**
   - Never ask an LLM to run `curl`, `systemctl status`, `git status`, or `cc-moss ls` every 5 minutes in a conversational loop.
   - Put every deterministic check in a script/CLI that outputs compact JSON. Wake the LLM strictly on `OK→WARN/FAIL`, `FAIL→RECOVERED`, novel anomalies, or explicit scheduled digests.
2. **Quiet-Watchdog Silence**
   - Steady-state `ok` ticks append exactly one JSONL line to the local ledger and emit **zero** chat or webhook messages.
   - Deduplicate ongoing failures using a stable `--fingerprint` + `--cooldown` (e.g. `30m`).
   - Hold non-P0 alerts (`P2`, digests) during configured quiet hours; never suppress `P0` or `circuit_open=true` escalations.
   - Always send one brief closure notice on `FAIL → RECOVERED` so operators know the incident resolved without checking manually.
3. **Durable State & Restart Survival**
   - In-memory timers die when a CLI session restarts, compacts, or crashes. Persist probe state, last fingerprints, and backoff intervals on disk (e.g. under a dedicated watchdog state directory).
   - Register every watchdog with `cc-moss watch register` so the daemon's dead-man's switch detects if the watchdog itself goes dark.
   - On session start or resume, run `cc-moss watch status --slot <self> --json` to read active IDs, current `epoch`, and breaker state before re-arming.
4. **Blast-Radius & 3-Strike Circuit Breaker**
   - Start every new watchdog in **L0 Read-Only Observe** (`--role watcher`). Promote to L1 self-healing only for narrowly allowlisted, idempotent actions (e.g. restarting a stateless worker, clearing a stuck lockfile).
   - Enforce an **idle guard** before any destructive or restart action: never kill, restart, or compact a session with an attached human or an active in-turn `working` state.
   - Bound every self-heal loop with `--max-strikes 3`. After 3 consecutive failed ticks/remediations, `cc-moss watch heartbeat` flips `circuit_open=true` and `allow_self_heal=false`. Immediately halt all mutations and escalate an Evidence Card. Resume self-healing only after root-cause inspection via `cc-moss watch resume --reset-breaker <id> --json`.
5. **Single-Active Sovereignty (Fencing Epoch)**
   - Every registered watchdog carries a monotonically increasing integer `epoch` (starts at `1`, incremented on every `cc-moss watch handoff`).
   - Pass `--epoch <n>` on every `cc-moss watch heartbeat`. If the registry returns `epoch_accepted=false`, a newer holder owns the watchdog — **abort immediately**, emit zero notifications, and disarm the local runner.
   - During cross-host migration, always pause and archive the old host's watchdog *before* activating the new host.
6. **Context-Rot Rotation & Clean Exit**
   - Even quiet LLM sessions accumulate drift after repeated escalations. Rotate long-running watchdog slots before context hits **65%** or session age hits **72 hours** via `cc-moss team handoff` + `cc-moss watch handoff`.
   - Bounded watchdogs (rollouts, migrations, soak tests) must declare exit criteria up front and call `cc-moss watch complete` + archive cleanly as soon as criteria pass.

## 3. Designing Tier-0 0-Token Probe Scripts

### 3.1 Standard Probe JSON Contract

Every probe script under `probes.d/` should exit `0` when it successfully produced a JSON observation (even if the verdict is `fail`) and reserve non-zero exits for probe runtime crashes (which the runner maps to `verdict="warn"`, `fingerprint="probe-crash:<name>"`):

```json
{
  "probe": "api-edge-health",
  "ts": "2026-01-15T12:00:00Z",
  "verdict": "fail",
  "severity": "P1",
  "fingerprint": "api-edge-1:http-503",
  "changed": true,
  "summary": "host-a api-edge-1 returned HTTP 503 (p95 1420ms, err 18.4%)",
  "metrics": { "http_status": 503, "p95_ms": 1420, "error_rate_pct": 18.4 },
  "suggested_l1": "restart-edge-proxy",
  "evidence_lines": [
    "GET https://api.example.test/healthz -> 503 Service Unavailable",
    "upstream pool=backend-a healthy=0/3"
  ],
  "log_path": "/var/log/watchdogs/api-edge-health.log"
}
```

### 3.2 Overlap Lock (`flock` / Portable Stale-TTL Lockdir)

Slow probes must never overlap and create fork storms. Guard every runner tick with a non-blocking lock plus a stale-lock TTL safeguard:

```bash
LOCK_DIR="${STATE_DIR}/runner.lock"
LOCK_TTL_SEC=600

acquire_lock() {
  if mkdir "${LOCK_DIR}" 2>/dev/null; then
    printf '%s %s\n' "$$" "$(date +%s)" > "${LOCK_DIR}/owner"
    trap 'rm -rf "${LOCK_DIR}"' EXIT INT TERM
    return 0
  fi
  # Reclaim stale lock only if owner PID is gone or lock age exceeds TTL
  read -r old_pid old_ts < "${LOCK_DIR}/owner" 2>/dev/null || true
  now=$(date +%s)
  if [ -n "${old_pid:-}" ] && ! kill -0 "${old_pid}" 2>/dev/null; then
    rm -rf "${LOCK_DIR}" && acquire_lock && return 0
  fi
  if [ -n "${old_ts:-}" ] && [ $((now - old_ts)) -gt "${LOCK_TTL_SEC}" ]; then
    rm -rf "${LOCK_DIR}" && acquire_lock && return 0
  fi
  exit 0  # Previous tick still legitimately running
}
```

On Linux/macOS with `flock` installed, `exec 9>"${STATE_DIR}/runner.flock"; flock -n 9 || exit 0` is even simpler.

### 3.3 Adaptive Cadence & Backoff

Avoid burning I/O when a soak target has been healthy for hours, while snapping back to tight cadence immediately on any fault:

- **Steady `ok` ladder**: `5m` (first 6 ticks) → `15m` (next 8 ticks) → `60m` (steady cruise). Always stay strictly below the `cc-moss watch register --interval` dead-man window (e.g. if max backoff is `60m`, register `--interval 90m`, or send lightweight keepalive heartbeats on the registered interval).
- **Anomaly snap-back**: on any `warn` or `fail`, immediately reset cadence to `1m` or `5m`.
- **Recovery hysteresis**: require **2 consecutive `ok` ticks** before transitioning `FAIL → RECOVERED` and climbing the backoff ladder again (prevents flapping alerts).

### 3.4 Multi-Duty Probe Registry Pattern

Instead of spawning five separate watchdog sessions for one host or service group, run **one thin runner + N isolated probe scripts**:

```text
watchdog-home/
├── run-tick.sh               # Thin dispatcher: lock, iterate probes.d/*, call watch heartbeat
├── probes.d/
│   ├── 10-http-edge.sh       # Independent timeout, independent JSON output
│   ├── 20-disk-quota.sh
│   └── 30-cert-expiry.sh
├── state/
│   ├── 10-http-edge.json     # Per-probe last verdict, streak, backoff, epoch
│   └── 20-disk-quota.json
├── outbox/                   # Durable alert queue for vendor-neutral egress
└── ledger.jsonl              # 1 compact line per tick (rotate at 5 MiB)
```

One failing probe never blocks sibling probes; each probe maintains its own state file and fingerprint namespace.

## 4. Wiring `cc-moss watch heartbeat` Directly in Tier-0 Scripts

Invoke `cc-moss watch heartbeat` inside the Tier-0 script itself so fencing, deduplication, cooldown, and the 3-Strike Circuit Breaker all run at **0 LLM tokens**:

```bash
#!/usr/bin/env bash
set -euo pipefail

WATCH_ID="fleet-edge-soak"
STATE_DIR="${HOME}/.local/state/watchdogs/${WATCH_ID}"
EPOCH="$(jq -r '.epoch // 1' "${STATE_DIR}/meta.json")"
SLOT="$(jq -r '.slot' "${STATE_DIR}/meta.json")"

# 1. Run deterministic Tier-0 probe (0 LLM tokens)
PROBE_JSON="$("${STATE_DIR}/probes.d/10-http-edge.sh")"
VERDICT="$(jq -r '.verdict' <<<"${PROBE_JSON}")"
FINGERPRINT="$(jq -r '.fingerprint' <<<"${PROBE_JSON}")"
SUMMARY="$(jq -r '.summary' <<<"${PROBE_JSON}")"

# 2. Report to cc-moss watch L1 registry
HB_JSON="$(cc-moss watch heartbeat "${WATCH_ID}" \
  --verdict "${VERDICT}" \
  --fingerprint "${FINGERPRINT}" \
  --cooldown 30m \
  --epoch "${EPOCH}" \
  --summary "${SUMMARY}" \
  --json)"

# 3. Fencing check: abort immediately if another holder owns a higher epoch
if [ "$(jq -r '.epoch_accepted // true' <<<"${HB_JSON}")" != "true" ]; then
  printf '{"ts":"%s","watch":"%s","event":"fenced","epoch":%s}\n' \
    "$(date -u +%FT%TZ)" "${WATCH_ID}" "${EPOCH}" >> "${STATE_DIR}/ledger.jsonl"
  exit 2
fi

SHOULD_ALERT="$(jq -r '.should_alert // false' <<<"${HB_JSON}")"
ALLOW_HEAL="$(jq -r '.allow_self_heal // false' <<<"${HB_JSON}")"
CIRCUIT_OPEN="$(jq -r '.circuit_open // false' <<<"${HB_JSON}")"

# 4. Append 1 silent ledger line on every tick
jq -cn --arg ts "$(date -u +%FT%TZ)" --arg v "${VERDICT}" --arg fp "${FINGERPRINT}" \
  --argjson alert "${SHOULD_ALERT}" --argjson open "${CIRCUIT_OPEN}" \
  '{ts:$ts,verdict:$v,fingerprint:$fp,should_alert:$alert,circuit_open:$open}' \
  >> "${STATE_DIR}/ledger.jsonl"

# 5. Steady state: exit silently (0 tokens, 0 notifications)
if [ "${VERDICT}" = "ok" ] && [ "${SHOULD_ALERT}" != "true" ]; then
  exit 0
fi

# 6. Allowlisted, idle-guarded L1 self-heal before waking the LLM
if [ "${ALLOW_HEAL}" = "true" ] && [ "${CIRCUIT_OPEN}" != "true" ]; then
  "${STATE_DIR}/l1-allowlist.sh" "${PROBE_JSON}" && exit 0
fi

# 7. Escalate ONLY when dedup/cooldown permits or breaker just tripped
if [ "${SHOULD_ALERT}" = "true" ] || [ "${CIRCUIT_OPEN}" = "true" ]; then
  cc-moss send "${SLOT}" -- \
    "Watchdog ${WATCH_ID} escalation (circuit_open=${CIRCUIT_OPEN}): ${SUMMARY}. Read ${STATE_DIR}/last-probe.json and emit an Evidence Card."
fi
```

### Decision Matrix for Heartbeat Receipts

| `epoch_accepted` | `verdict` | `should_alert` | `allow_self_heal` | `circuit_open` | Action |
|---|---|---|---|---|---|
| `false` | any | any | any | any | **Abort immediately**; disarm local timer; send zero alerts |
| `true` | `ok` | `false` | `false` | `false` | Append 1 ledger line; exit `0` silently |
| `true` | `recovered` | `true` | `false` | `false` | Emit 1-line recovery closure notice; reset local failure streak |
| `true` | `warn`/`fail` | `false` | `true` | `false` | Inside cooldown window: attempt allowlisted idle-guarded L1 only; no duplicate alert |
| `true` | `warn`/`fail` | `true` | `true` | `false` | Attempt allowlisted L1; if L1 fails or not allowlisted, wake LLM / emit Evidence Card |
| `true` | `warn`/`fail` | any | `false` | `true` | **Breaker open**: stop all mutations immediately; escalate Evidence Card once |

## 5. Agent-Team Supervisor Mode (`--mode supervisor`)

Supervising AI worker sessions differs from monitoring HTTP servers: a worker can look "running" while spinning on the same broken test or drifting off scope.

### 5.1 Observe Real Progress Edges (Not Heartbeats Alone)

Inspect workers read-only via `cc-moss ls --json` and `cc-moss moss inspect <slot> --json` combined with workspace artifacts:

- **Protocol activity state**: `activity.state` (`idle | working | blocked | done | failed`), `activity.reason` (`permission | question | input`), and `active_tasks` (running child commands/subagents).
- **Observable progress edges**: new git commits, modified file mtimes/diffstat, test pass-count deltas, or updated handoff/status artifacts.
- **Stall definition**: a worker is stalled only when **both** `activity.state` is `idle`/`blocked`/`failed` (or unchanged across 2+ intervals) **and** zero artifact/git/test progress occurred.

### 5.2 Graduated Intervention Ladder (`Wake → Refocus → Escalate`)

1. **Level 1 — Wake** (strike 1): Worker is `idle` past threshold with unfinished deliverable and no active subtasks → send one crisp nudge via `cc-moss send <slot> -- "<exact next milestone>"`.
2. **Level 2 — Refocus** (strike 2): Worker is looping on the same error or drifting outside owned files → send concrete constraint + exact failing command/file path; never rewrite their task from scratch.
3. **Level 3 — Alignment-Checkpoint / Escalate** (strike 3, `circuit_open=true`): Worker is blocked on an external decision, permission, or 3 nudges produced zero progress → **stop nudging** and escalate an Evidence Card to the parent leader or human owner.

### 5.3 Anti-Cadence-Pollution & Anti-Bureaucracy-Theater

- **Never interrupt an in-turn worker**: if `activity.state == "working"` or `active_tasks` is non-empty, skip nudging — injecting "are you done?" messages pollutes context and degrades reasoning.
- **No synthetic standups**: do not request periodic "status update" replies from healthy workers or post multi-paragraph "all 4 workers progressing normally" digests.
- **No watchdog-watching-watchdog chains**: rely on L0 `cc-moss` daemon patrol for watchdog liveness instead of stacking LLM supervisors on top of LLM supervisors.

## 6. Evidence Card Format (1-Screen Incident Brief)

Every human or leader escalation must fit on **one screen (≤ 18 lines)** so a responder can decide in 10 seconds. Never paste multi-hundred-line logs into chat.

```markdown
[P1] fleet-edge-soak · FAIL · epoch 3 · strikes 3/3 (circuit_open)
- Changed: api-edge-1 transitioned OK -> FAIL (HTTP 503, error rate 18.4%, p95 1420ms)
- Since: 2026-01-15T11:45:00Z (15m, 3 consecutive failed ticks, fp=api-edge-1:http-503)
- Blast radius: host-a edge proxy degraded; host-b healthy (50% capacity remaining)
- Evidence (snippet; full log at /var/log/watchdogs/api-edge-health.log):
    GET https://api.example.test/healthz -> 503 Service Unavailable
    upstream pool=backend-a healthy=0/3 (connect refused 192.0.2.10:8080)
- L1 tried: restarted edge-proxy on strike 1 & 2 (no recovery; upstream still down); halted on strike 3
- Next step: inspect backend-a process on host-a (`systemctl status svc-backend`) or drain host-a traffic
```

**Recovery Closure Notice** (sent automatically once `FAIL → RECOVERED`):
```markdown
[RECOVERED] fleet-edge-soak · epoch 3 · resolved at 2026-01-15T12:12:00Z (duration 27m, 2/2 clean ticks, p95 42ms). Breaker still requires `cc-moss watch resume --reset-breaker fleet-edge-soak` if L1 should re-enable.
```

## 7. Graceful Context-Rot Handoff & Cross-Host Migration (5-Step SOP)

Rotate long-running watchdogs before **context ≥ 65%**, **age ≥ 72h**, or planned host maintenance:

1. **Freeze & Checkpoint**
   - `cc-moss watch pause <id> --json`
   - Flush probe state JSON, open incident fingerprints, and write a concise `handoff.md` containing `<id>`, current `epoch`, active incidents, allowlisted L1 rules, and exit criteria.
2. **Archive Old Holder**
   - Same host: run atomic `cc-moss team handoff <old-slot> <new-slot> --agent <claude|agy> --prompt-file handoff.md --archive-old --json` (use `--force-archive-old` only if the old slot is compact-hung).
   - Cross-host migration (`host-a` → `host-b`): stop the Tier-0 runner and archive `<old-slot>` on `host-a` **before** enabling `host-b`, ensuring zero dual-active overlap.
3. **Increment Epoch / Transfer Lease**
   - `cc-moss watch handoff <id> --to <new-slot> --json`
   - Record the returned `epoch` (`old_epoch + 1`) in the new holder's `meta.json`. Any late heartbeat from the old slot with `old_epoch` is automatically fenced (`epoch_accepted=false`).
4. **Spawn & Dry-Run Smoke**
   - New holder reads `handoff.md`, runs Tier-0 probes in read-only dry-run mode, verifies state directory permissions and egress reachability.
5. **Resume & Verify First Heartbeat**
   - `cc-moss watch resume <id> --json`
   - Execute one real tick with the new `--epoch` and verify `cc-moss watch status <id> --json` reports `epoch_accepted`, fresh `last_heartbeat_at`, and the new `slot`.

### Cross-Host Delivery & Vendor-Neutral Egress (`cc-moss send <peer>:<slot>` + Outbox)

When a 24/7 watchdog runs on an always-on host (`studio-b`) while its parent leader runs on a mobile laptop (`workstation-a`):
- **Routine / Evidence Cards to parent leader**: send via `cc-moss send workstation-a:<leader-slot> --epoch <n> --watchdog-id <id> --dedup-key "<fp>" -- "<1-screen brief>" --json`.
  - If `workstation-a` is reachable via SSH, it ingests immediately through `IngressGuard` (with `409` fencing protection and `msg_id` dedup).
  - If `workstation-a` is asleep or behind one-way SSH ACL, `cc-moss send` automatically persists and folds the envelope in `<state>/mesh/outbox/workstation-a.json`; `workstation-a`'s daemon pulls and ACKs it automatically via `cc-moss peer pull studio-b` once online.
- **24/7 Human P0 Egress (laptop asleep)**: never make P0 human paging depend on a sleeping laptop. Also write critical alerts to a vendor-neutral outbox or direct outbound webhook adapter (generic HTTPS webhook `https://hooks.example.test/watch`, chat bot API, or email) with idempotency keys and exponential retry so P0 alerts reach humans even while the laptop is closed.

## 8. Retirement & Anti-Zombie Checklist

Every bounded watchdog (canary rollout, migration, soak window) must retire cleanly the moment its exit criteria are satisfied:

1. **Confirm exit criteria** (e.g. `24h clean soak`, `0 P0/P1 open`, `target version 100% rolled out`).
2. **Emit final closure brief** summarizing total duration, tick count, incidents caught, and final metrics.
3. **Close registry record**: run `cc-moss watch complete <id> --json` (preserves history and turns off dead-man alerts) or `cc-moss watch remove <id> --json` to delete ephemeral tests.
4. **Disarm external triggers**: remove/disable cron, `launchd`, `systemd` timers, or background runner scripts; verify `pgrep` and lockdirs show zero leftover loops.
5. **Recycle the slot safely**: run `cc-moss end <slot> --archive --json` (never raw `tmux kill-session`).
6. **Verify zero zombies**: run `cc-moss watch status --all --json` and confirm no unexpected `active` or `stale` watchdogs remain.

## 9. Complete Command Reference

| Goal | Command |
|---|---|
| Register a new watchdog | `cc-moss watch register <id> --mode <fleet\|supervisor\|audit> --interval <dur> [--max-strikes 3] [--probe "<cmd>"] --json` |
| Report tick (fencing + dedup + breaker) | `cc-moss watch heartbeat <id> --verdict <ok\|warn\|fail\|recovered> [--fingerprint "<key>"] [--cooldown 30m] [--epoch <n>] [--summary "..."] --json` |
| Inspect one, own-slot, or all watchdogs | `cc-moss watch status [<id>] [--slot <name>] [--all] --json` |
| Transfer ownership & bump fencing epoch | `cc-moss watch handoff <id> --to <new-slot> --json` |
| Pause active watchdog (suppresses dead-man) | `cc-moss watch pause <id> --json` |
| Resume watchdog (optionally reset breaker) | `cc-moss watch resume [--reset-breaker] <id> --json` |
| Mark bounded watchdog completed | `cc-moss watch complete <id> --json` |
| Remove watchdog record permanently | `cc-moss watch remove <id> --json` |
| Cross-device alert with fencing + dedup | `cc-moss send <peer>:<slot> --epoch <n> --watchdog-id <id> --dedup-key "<key>" -- "<brief>" --json` |
| Check peer connectivity & drain Outbox | `cc-moss peer ping <peer> --json` · `cc-moss peer pull\|flush [<peer>] --json` |
| Read this manual from the installed binary | `cc-moss skill show watchdog` (`--json`) |
