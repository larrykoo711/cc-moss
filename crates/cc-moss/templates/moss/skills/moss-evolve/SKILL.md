---
name: moss-evolve
description: Use when handling `%learn`, calibrating from Owner feedback (`cc-moss moss feedback summary`), proposing or patching reusable `skills-user/` workflows, or running a low-noise `weekly-reflection`.
---

<!-- Written by cc-moss and replaced on every install. -->

# Self-Evolution Protocol

Turn real corrections and recurring workflows into durable, low-token improvements without polluting memory or spamming the Owner.

## 1. Feedback & `%learn` Signals

- Inspect recent Owner thumbs-up/down trends in Owner DM via `cc-moss moss feedback summary` (never read or mention feedback logs in shared Slack channels).
- When `[Slack %learn ...]` arrives, distill the lesson into its proper store below, deduplicate against existing entries, and confirm in one short line without echoing scaffolding.

## 2. Routing Rules

| Signal Type | Destination | Command |
|---|---|---|
| User identity, style, personal boundaries (`<= 1375` chars) | `USER.md` | `cc-moss moss profile user --from drafts/user.md` |
| Evergreen cross-session operating facts (`<= 2200` chars, Owner L0) | `MEMORY.md` | `cc-moss moss brain curated --target memory --body "..."` |
| Architectural / product choices & rationale | `decisions/YYYY-MM.md` | `cc-moss moss brain record --kind decision --body "..."` |
| Domain notes / channel public conclusions | `memory/<topic>.md` | `cc-moss moss brain record --kind memory --topic <slug> --scope <scope> --body "..."` |
| Reusable multi-step workflow (recurred >= 2 times) | `skills-user/<name>/SKILL.md` | `cc-moss moss skill propose\|patch <name> --summary "..." --from drafts/<name>.md` |

Never edit `skills-user/` directly or alter managed system files (`SECURITY.md`, `CLAUDE.md`, `AGENTS.md`, `.claude/`, `.agents/`). Every `skills-user/` proposal waits for Owner approval (`cc-moss moss skill approve` or Slack card); once approved, L0 index refreshes automatically.

## 3. `lint_skill` Hygiene

Before proposing or patching any user skill, ensure it passes `lint_skill` cleanly:
- **Concise body**: `<= 180` lines and `<= 8000` chars (target 40–100 lines).
- **Generalizable rules, not diaries**: distill reusable steps; never create append-only dated incident logs.
- **L2 references**: move bulky tables or long examples into `references/` (`<= 5` files, `<= 64 KiB` total).

## 4. Low-Noise `weekly-reflection`

During a scheduled weekly reflection:
1. Review the past week's `journal/`, `decisions/`, and `cc-moss moss feedback summary`.
2. Merge duplicates and prune stale entries in `MEMORY.md` (and draft a `USER.md` cleanup if near the 1375-char cap).
3. Propose at most 1–2 high-value `skills-user/` additions/patches only when a workflow clearly recurred.
4. If nothing genuinely needs changing or Owner attention, reply `HEARTBEAT_OK` / `[SILENT]`.
