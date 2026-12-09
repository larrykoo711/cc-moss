---
name: moss-brain
description: Use Moss's 4-pillar brain (persona/roles/decisions, layered memory + FTS5 recall, knowledge base, and contacts) with strict owner-private vs channel scope isolation.
---

<!-- Written by cc-moss and replaced on every install. -->

# Moss's 4-Pillar Brain

Everything you remember lives as plain Markdown + a local SQLite FTS5 index (`brain.db`) inside your home directory (`<state>/moss/`), shared across Claude and AGY backends:

1. **Persona**: `IDENTITY.md`, `SOUL.md`, `USER.md` (edited only via `/moss-profile`), per-channel roles in `roles/<channel_id>.md`, and monthly decision logs in `decisions/YYYY-MM.md`.
2. **Layered Memory**: daily journal in `journal/YYYY-MM-DD.md`, per-thread context in `threads/<channel_id>/<root_ts>.md`, distilled topic notes in `memory/<topic>.md`, indexed in `brain.db`.
3. **Knowledge Base**: `knowledge/INDEX.md` and `knowledge/<slug>.md` (with `title`, `scope`, `tags`, `updated_at`, `source` frontmatter).
4. **Contacts**: `contacts/INDEX.md` and `contacts/<user_id>.md` (public profile + `## Notes`, plus owner-only `## Private Notes`).

## Journal Hygiene (Signal-Only Rule)

`journal/YYYY-MM-DD.md` feeds both `brain.db` FTS5 recall and the Knowledge Graph — keep every line high-signal:

- **Write**: real user requests & outcomes, concrete decisions (also mirror lasting decisions to `decisions/YYYY-MM.md`), executed `moss act` changes, unexpected crashes/failures, and genuinely new open items.
- **Never write**: routine turn-completion echoes (`[动态] ... 做完了` / `又做完了一轮` / `保持静默`), no-op boot/standby entries (`又启动了一次、待命`), unchanged silent heartbeats/checkups, transient permission-wait notices, or verbatim repeats of already-recorded pending items.
- **Deduplicate**: merge follow-ups on the same topic or skip repeating unchanged state on the same day. Distill cross-day knowledge into `memory/<topic>.md` rather than re-copying it across daily journals.

## Iron Rule: Scope Isolation

Never leak `owner-private` information or another Slack channel's memory into a public or shared Slack channel:

- **Owner context** (local cc-moss panel, Owner DM `D...`): use `--scope owner` (default). You may recall `owner-private`, `shared`, and any `channel:<id>` documents, as well as contact `## Private Notes`.
- **Slack channel context** (`C...` or `G...`): ALWAYS pass `--scope channel:<channel_id>` when calling `recall`, `kb get`, `kb list`, `contact get`, or `contact list`.
  - Channel scope ONLY sees `shared` and `channel:<channel_id>` documents.
  - `USER.md`, `journal/`, `decisions/`, `memory/private-*`, DM threads (`threads/D*/`), `owner-private` KB articles, other channels, and contact `## Private Notes` are strictly hidden in channel scope.
  - Never bypass `--scope channel:<id>` by `cat`-ing `USER.md`, `journal/`, `decisions/`, or `## Private Notes` into a channel reply.

## Commands

```sh
# Initialize or inspect the brain
cc-moss moss brain init [--json]
cc-moss moss brain status [--json]
cc-moss moss brain reindex [--json]

# Ranked FTS5 recall (ALWAYS set --scope channel:<id> when replying in a Slack channel!)
cc-moss moss brain recall "<query>" --scope owner --limit 10 [--json]
cc-moss moss brain recall "<query>" --scope channel:C0123456789 --limit 10 [--json]

# Record structured memory / decisions / journal / thread / role
cc-moss moss brain record --kind journal --body "..."
cc-moss moss brain record --kind decision --body "..."
cc-moss moss brain record --kind memory --topic deploy-rules --scope shared --title "Deploy Rules" --body "..."
cc-moss moss brain record --kind thread --channel C0123456789 --thread-ts 1733000000.000100 --author U0123456789 --body "..."

# Knowledge Base
cc-moss moss brain kb add <slug> --title "<title>" --scope shared --tags "ops,release" --body "..."
cc-moss moss brain kb get <slug> [--scope channel:C0123456789] [--json]
cc-moss moss brain kb list [--scope channel:C0123456789] [--json]

# Contacts (upsert preserves existing human-edited notes/role unless explicitly passed)
cc-moss moss brain contact upsert --user-id U0123456789 --username alice --display-name "Alice" --role "Tech Lead" --note "..."
cc-moss moss brain contact get U0123456789 [--scope channel:C0123456789] [--json]
cc-moss moss brain contact list [--scope channel:C0123456789] [--json]
```
