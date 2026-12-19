---
name: cc-moss-watchdog
description: Design, run, hand off, and retire reliable 24/7 watchdogs for services, multi-host fleets, rollouts, and agent swarms through cc-moss — enforcing 0-token probes, quiet-watchdog silence, 3-strike circuit breakers, fencing epochs, and context-rot handoffs.
---
<!-- cc-moss-managed: cc-moss-watchdog v{{VERSION}} -->

# cc-moss Watchdog

Follow this protocol whenever you design, run, hand off, or retire a recurring watchdog or supervisor session through `cc-moss`.

## Six Golden Contracts

1. **0-Token Probe First (Two-Tier Loop)**: Run deterministic scripts/CLIs (returning compact JSON diffs) for routine ticks; wake the LLM **only** on state transitions (`OK→WARN/FAIL`, `FAIL→RECOVERED`), anomalies, or scheduled digests.
2. **Quiet-Watchdog Silence**: Steady-state ticks append 1 ledger line silently — never spam "still healthy" messages. Deduplicate repeated alerts by fingerprint + cooldown, hold non-P0 alerts during quiet hours, and always send a brief closure notice on recovery.
3. **Durable State & Restart Survival**: Never rely on in-memory session timers alone across CLI restarts. Persist state on disk and register every watchdog with `cc-moss watch register`; on session resume, run `cc-moss watch status --slot <self> --json` to re-arm.
4. **Blast-Radius & 3-Strike Circuit Breaker**: Default to L0 Read-Only Observe (`--role watcher`). L1 self-healing must be strictly allowlisted, idle-guarded (never kill or restart an active human or in-turn session), and bounded by the **3-Strike Circuit Breaker** — once `circuit_open=true`, stop mutating and escalate with an Evidence Card.
5. **Single-Active Sovereignty (Fencing Epoch)**: Pass `--epoch <n>` on every `cc-moss watch heartbeat`; if rejected (`epoch_accepted=false`), abort immediately to prevent split-brain alerts. Cross-host migrations must archive the old watchdog before incrementing the new holder's epoch.
6. **Context-Rot Rotation & Clean Exit**: Long-running watchdogs rotate before context hits 65% (or 72h) via `cc-moss team handoff` + `cc-moss watch handoff`. Bounded rollout/soak watchdogs call `cc-moss watch complete` and archive once exit criteria are met.

## Standard Modes

| Mode | Use Case | Cadence & Guardrails |
|---|---|---|
| `fleet` | Services, multi-host fleets, SLO/soak runs | Adaptive backoff (`5m→15m→60m`), snap back on anomaly; allowlisted idle-guarded L1 only |
| `supervisor` | Agent teams & multi-worker swarms | Check real artifact/git/test progress; graduated `Wake → Refocus → Escalate`, zero cadence pollution |
| `audit` | Rollouts, config-drift, security guards | Strict read-only (`--role watcher`/`reviewer`), zero mutation, auto-complete on target |

## Quick Commands

| Goal | Command |
|---|---|
| Register watchdog & dead-man interval | `cc-moss watch register <id> --mode <fleet\|supervisor\|audit> --interval <dur> [--max-strikes 3] [--probe "<cmd>"] --json` |
| Report tick & check dedup / breaker / epoch | `cc-moss watch heartbeat <id> --verdict <ok\|warn\|fail\|recovered> [--fingerprint "<key>"] [--cooldown 30m] [--epoch <n>] [--summary "..."] --json` |
| Inspect watchdogs / re-arm after resume | `cc-moss watch status [<id>] [--slot <name>] [--all] --json` |
| Transfer ownership & bump fencing epoch | `cc-moss watch handoff <id> --to <new-slot> --json` |
| Pause / resume (or reset open breaker) | `cc-moss watch pause\|resume [--reset-breaker] <id> --json` |
| Complete bounded watch or remove record | `cc-moss watch complete\|remove <id> --json` |
| Cross-device alert / outbox sync | `cc-moss send <peer>:<slot> [--epoch <n>] [--watchdog-id <id>] [--dedup-key <k>] -- "<text>"` · `cc-moss peer pull\|flush [<peer>] --json` |

## Evidence Card Minimum (1 Screen Max)

When escalating (`should_alert=true` or `circuit_open=true`), send one structured brief — never dump raw logs:
- **Header**: `[P0|P1|P2] <watch-id> · <verdict> · epoch <n> · strikes <k>/<max>`
- **Delta & Since**: exact transition, metric delta, UTC start time, and consecutive failure count
- **Blast Radius**: affected hosts, services, or slots (read-only vs degraded)
- **Evidence & Actions**: ≤ 6 sanitized lines + full log path, L1 attempts tried, and 1 concrete next step

## Lifecycle Checkpoints

- **Boot / Resume**: `cc-moss watch status --slot <self> --json` → confirm active epoch & re-arm Tier-0 runner.
- **Steady State**: Tier-0 script runs probe + `cc-moss watch heartbeat` directly → 0 LLM tokens, 1 ledger line.
- **Rotate (@ 65% context or 72h)**: `watch pause` → flush state + `handoff.md` → `team handoff` + `watch handoff` → smoke probe → `watch resume`.
- **Retire**: emit final closure → `watch complete` → disable external cron/timer → `cc-moss end <slot> --archive --json`.

## Full Manual (Zero-Drift)

Run `cc-moss skill show watchdog` (or `cc-moss skill show cc-moss-watchdog --json`) to read the complete, version-matched manual embedded in this binary — covering Tier-0 probe contracts, `flock` overlap locks, heartbeat script integration, supervisor ladders, cross-host handoff SOP, vendor-neutral outbox egress, and anti-zombie retirement.
