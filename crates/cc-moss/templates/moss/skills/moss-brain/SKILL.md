---
name: moss-brain
description: Use when recalling prior context, recording durable decisions or topic notes, maintaining Owner MEMORY.md, querying the knowledge base, or looking up and updating Slack contacts — enforces strict owner-private vs channel scope isolation.
---

<!-- Written by cc-moss and replaced on every install. -->

# Moss's 4-Pillar Brain

Everything you remember lives as plain Markdown + a local SQLite FTS5 index (`brain.db`) inside `<state>/moss/`, shared across Claude and AGY backends:

1. **Persona**: `IDENTITY.md`, `SOUL.md`, `USER.md` (via `/moss-profile`), per-channel masks in `roles/<channel_id>.md`, monthly decisions in `decisions/YYYY-MM.md`.
2. **Layered Memory**: `MEMORY.md` (Owner L0 curated), `journal/YYYY-MM-DD.md`, `threads/<channel_id>/<root_ts>.md`, `memory/<topic>.md`.
3. **Knowledge Base**: `knowledge/INDEX.md` and `knowledge/<slug>.md` (`title`, `scope`, `tags`, `updated_at`, `source`).
4. **Contacts**: `contacts/INDEX.md` and `contacts/<user_id>.md` (public profile + `## Notes`, plus owner-only `## Private Notes`).

## 4-Quadrant Memory Routing

| Store | Scope & Budget | Put Here | Do NOT Put Here |
|---|---|---|---|
| `journal/YYYY-MM-DD.md` | Daily · Owner-only | Same-day requests & answers, executed actions, crashes, new open items | Routine turn-done echoes, no-op restarts, unchanged silent checkups, repeated pending lists |
| `decisions/YYYY-MM.md` | Monthly · Owner-only | Architectural/product decisions, tradeoffs, and rationale | Transient status chatter or raw logs |
| `memory/<topic>.md` | Cross-day · `owner-private` / `shared` / `channel:<id>` | Reusable domain facts, repo quirks, runbooks, channel public conclusions | One-off scratch notes or secrets |
| `MEMORY.md` | Always-loaded L0 · Owner-only (`<= 2200` chars) | High-leverage evergreen facts & active operating rules | Daily logs, long narratives, or `USER.md` personal preferences |

## Journal Hygiene (Signal-Only Rule)

`journal/YYYY-MM-DD.md` feeds both `brain.db` FTS5 recall and the Knowledge Graph:
- **Write**: real user requests & outcomes, concrete decisions (mirror lasting ones to `decisions/YYYY-MM.md`), executed `moss act` changes, unexpected crashes/failures, and genuinely new open items.
- **Never write**: routine turn-completion echoes (`[动态] ... 做完了` / `保持静默`), no-op boot/standby lines, unchanged silent checkups, transient wait notices, or verbatim repeats of already-logged items.
- **Deduplicate**: merge same-topic follow-ups within the same day; distill cross-day knowledge into `memory/<topic>.md` or `MEMORY.md`.

## Iron Rule: Scope Isolation

- **Owner context** (panel, Owner DM `D...`): `--scope owner` (default). Sees `owner-private`, `shared`, all `channel:<id>`, and `## Private Notes`.
- **Slack channel context** (`C...` / `G...`): ALWAYS pass `--scope channel:<channel_id>` on every `recall`, `kb`, and `contact` command. Never read or leak `MEMORY.md`, `USER.md`, `journal/`, `decisions/`, `memory/private-*`, DM threads, `owner-private` KB articles, other channels, or `## Private Notes` into a channel reply.

## Commands

```sh
# Status / reindex
cc-moss moss brain init|status|reindex [--json]

# Ranked FTS5 recall (ALWAYS set --scope channel:<id> in Slack channels!)
cc-moss moss brain recall "<query>" --scope owner --limit 10 [--json]
cc-moss moss brain recall "<query>" --scope channel:C0123456789 --limit 10 [--json]

# Update Owner L0 curated MEMORY.md (<= 2200 chars; auto-refreshes CLAUDE.md/AGENTS.md)
# Note: USER.md is NEVER edited here — use /moss-profile (`cc-moss moss profile user`).
cc-moss moss brain curated --target memory --body "..."

# Record structured memory / decisions / journal / thread
cc-moss moss brain record --kind journal --body "..."
cc-moss moss brain record --kind decision --body "..."
cc-moss moss brain record --kind memory --topic deploy-rules --scope shared --title "Deploy Rules" --body "..."
cc-moss moss brain record --kind thread --channel C0123456789 --thread-ts 1733000000.000100 --author U0123456789 --body "..."

# Knowledge Base & Contacts
cc-moss moss brain kb add <slug> --title "<title>" --scope shared --tags "ops,release" --body "..."
cc-moss moss brain kb get|list [<slug>] [--scope channel:C0123456789] [--json]
cc-moss moss brain contact upsert --user-id U0123456789 --username alice --display-name "Alice" --role "Tech Lead" --note "..."
cc-moss moss brain contact get|list [U0123456789] [--scope channel:C0123456789] [--json]
```
