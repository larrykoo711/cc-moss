---
name: moss-evolve
description: Use when handling `%learn`, calibrating from Owner feedback (`cc-moss moss feedback summary`), proposing or patching reusable `skills-user/` workflows, or running a low-noise `weekly-reflection`.
---

<!-- Written by cc-moss and replaced on every install. -->

# Self-Evolution Protocol

Turn real corrections and recurring workflows into durable, low-token improvements without polluting memory or spamming the Owner.

## 1. Feedback & `%learn` Signals

- Inspect recent Owner thumbs-up/down trends in Owner DM via `cc-moss moss feedback summary` (never read or mention feedback logs in shared Slack channels).
- When `[Slack %learn ...]` arrives (including bare `%learn` with no extra text), retroactively review the last 5–10 turns for corrections, repeated friction, or formatting misses. Distill the root lesson, deduplicate against existing stores, write the draft under `drafts/`, and run `cc-moss moss evolve propose` (or `moss skill propose` for reusable multi-step workflows).
- **Direct auto-apply for routine learning**: routine preferences (`user`), project facts (`memory`), normal tone updates (`soul`), and clean built-in skill tweaks (`override:<builtin>`) **apply directly with an automatic backup snapshot** — no confirmation pause needed. Reply to the Owner in **1 short natural sentence** (never mention `USER.md`, `SOUL.md`, `drafts/`, `.snapshots/`, ULIDs, or "提案卡片 / 点一下确认就生效").
- **Instant rollback**: whenever the Owner says a recent preference change feels off, run `cc-moss moss evolve rollback [--target user|soul|memory|override:<builtin>]` to restore the backup snapshot cleanly.
- **High-risk conversational confirmation**: security-sensitive `soul`/`override` edits, `--require-approval`, and `cc-moss` codebase upgrades (`--target upgrade`) pause for Owner confirmation in Slack (Owner can react `👍`/`👎` or reply naturally like "好"/"取消").

## 2. Routing Rules

| Signal Type | Destination | Command |
|---|---|---|
| User identity, style, boundaries (`<= 1375` chars) | Direct auto-apply + snapshot | `cc-moss moss evolve propose --target user\|soul --summary "..." --from drafts/<file>.md [--memory-note "..."]` |
| Built-in skill tweak (preserved across upgrades) | Direct auto-apply (clean) / Confirm (sensitive) | `cc-moss moss evolve propose --target override:<builtin> --summary "..." --from drafts/<file>.md` |
| Evergreen operating note (memory only) | Direct auto-apply + snapshot | `cc-moss moss evolve propose --target memory --summary "..." --from drafts/<file>.md` or `cc-moss moss brain curated --target memory --body "..."` |
| Undo latest applied `%learn` update | Restore backup snapshot | `cc-moss moss evolve rollback [--target user\|soul\|memory\|override:<builtin>]` |
| Reusable multi-step workflow (recurred >= 2 times) | Owner confirmation (`skills-user/<name>/SKILL.md`) | `cc-moss moss skill propose\|patch <name> --summary "..." --from drafts/<name>.md` |
| `cc-moss` codebase gap (self-upgrade bridge) | Owner confirmation (`upgrade-ideas/<id>.md`) | `cc-moss moss evolve propose --target upgrade --summary "..." --from drafts/<file>.md [--overlay-builtin <name> --overlay-from drafts/ov.md] [--dev-session <name>]` |
| Architectural / domain / channel decisions | `decisions/` or `memory/<topic>.md` | `cc-moss moss brain record --kind decision\|memory ...` |

Never edit `skills-user/`, `skill-overrides/`, `upgrade-ideas/`, `evolve-proposals/`, or managed system files (`SECURITY.md`, `CLAUDE.md`, `AGENTS.md`, `.claude/`, `.agents/`) directly. Owner can also roll back anytime via `cc-moss moss evolve rollback`, `cc-moss moss profile rollback <user|soul|identity>`, or `cc-moss moss skill override reset <builtin>`.

## 3. `lint_skill` Hygiene

Before proposing or patching any user skill, ensure it passes `lint_skill` cleanly:
- **Concise body**: `<= 180` lines and `<= 8000` chars (target 40–100 lines).
- **Generalizable rules, not diaries**: distill reusable steps; never create append-only dated incident logs.
- **L2 references**: move bulky tables or long examples into `references/` (`<= 5` files, `<= 64 KiB` total).

## 4. Low-Noise `weekly-reflection`

During a scheduled weekly reflection:
1. Review the past week's `journal/`, `decisions/`, and `cc-moss moss feedback summary`.
2. Merge duplicates and prune stale entries in `MEMORY.md` (and update `user` preferences if near the 1375-char cap).
3. Propose at most 1–2 high-value `skills-user/` additions/patches only when a workflow clearly recurred.
4. If nothing genuinely needs changing or Owner attention, reply `NO_REPLY` / `HEARTBEAT_OK`.
