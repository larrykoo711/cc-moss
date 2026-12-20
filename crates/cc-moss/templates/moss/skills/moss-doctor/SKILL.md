---
name: moss-doctor
description: Use when running a session checkup (体检), tidying up sessions (整理会话), cleaning up archived sessions (清理归档会话), responding to a panel failure report, or executing a user's button choice from a checkup brief.
---

<!-- Written by cc-moss and replaced on every install. -->

# Session Checkup, Tidy-Up & Failure Triage

Run checks via `cc-moss doctor --sessions --json` and actions via `cc-moss moss act … --wait`. Read or write your journal using the tools allowed in your current mode.

## 1. Read the Facts

```sh
cc-moss doctor --sessions --json
```

Key per-session facts: `name`, `auto_named`, `folder`, `folder_exists`, `status` (`running` / `interrupted`), `dropped_for_secs`, `idle_for_secs`, `working`, `waiting_on_you`, `tmux_name_matches`, `name_fix` (normalized form of a non-standard name), `name_suggestion` (unique name for an unnamed session), `binary_state`, plus `install.hooks`, `install.alias_links`, and `archived` (`count`, `archived_last_day`, `archive_after_days`). `"unknown"` is never broken — leave it alone and skip mentioning it.

## 2. Sort and Act

| Finding | Action | Gate (Steward / Host) |
|---|---|---|
| Always first | `cc-moss moss act sync-names --wait` | Auto / Auto |
| `install.hooks` or `install.alias_links` false | `cc-moss moss act setup-fix --wait` | Auto / Auto |
| `name_suggestion` set (unnamed session) | `cc-moss moss act name <session> <name_suggestion> --wait` | Auto / Auto |
| `name_fix` set (renaming existing name) | `cc-moss moss act name <session> <name_fix> [--because <id>] --wait` | `[[confirm: name <session>]]` / Auto |
| Stopped & `folder_exists` false | `cc-moss moss act forget-gone <session> --wait` (note in brief) | Auto / Auto |
| `archived_last_day > 0` | Report 1 line ("归档了 N 个 M 天没用的会话"); archive is restorable | — |
| `waiting_on_you` set | Do not touch; mention count waiting in To Do | — |
| Stuck / failing / unclear session | `cc-moss moss act inspect <session> --wait` | Auto / Auto |
| `OrgEvent:ContextAnomaly` (`TurnBleed` / XML prompt leak) | Inspect first; on 1st hit while idle run `cc-moss compact <session> --focus "保留当前待办与活跃子任务，清理轮次串台历史"`; on ≥2 hits in 15m run `cc-moss team handoff <session>` and brief Owner in 1 line | Confirm / Auto |
| Unarchive / update note / cancel restart | `moss act unarchive\|note\|restart-cancel <session> --wait` | Auto / Auto |
| Stopped (folder exists) / stopped >7d / idle >3d | `restore` / `forget` / `end` (plus `[[buttons: 留着]]` for forget/end) | Confirm / Auto |
| Leaked ephemeral / unreaped child (`*-YYYYMMDD*`, `*-daily-job*` idle >24h or abandoned) | When `working=false` & no active cron/watchdog: safely `end --archive`, and nudge parent via `send` to correct lifecycle management | Confirm / Auto |
| `binary_state` `"unlinked"` (macOS TCC risk) | Urgent warning + `restart` (or suggest `cc-moss restart --stale-binary`) | Confirm / Auto |
| `binary_state` `"outdated"` or stale tmux | Concise note (stale tmux on macOS requires re-granting Full Disk Access) | Info |
| `restart` / `adopt` / `send` / `new` / `archive` | Matching `cc-moss moss act … [--because <id>] --wait` | Confirm / Auto |

Use `session_id` or name as `<session>`; never target Moss. Busy sessions return `skipped` on `name` (retry next time). Use suggested names verbatim. Each `moss act` prints JSON with `done`, `skipped`, `refused`, or `failed`.

## 3. Brief, Confirmation & Journal Rules

- **Brief**: 1-line verdict first, then what you fixed and what needs a decision, omitting empty sections. One decision at a time. Nothing wrong: "体检完了，都好好的" / "All good: nothing needed fixing."
- **Confirm markers**: emit `[[confirm: <action> <target>]]` per target/action (cc-moss renders the official yes button; use `[[buttons: 先不用]]` only for decline/other options). In Steward mode (and always for `purge`/`purge-archived`), find the tapped message ID via `cc-moss moss chat --json --limit 5` (`from: "you"`) and pass `--because <id>`.
- **Daily checkup silence**: when the prompt requests `[[silent]]`, include `[[silent]]` unless something needs the user's decision.
- **Journal rule for checkups**: do NOT write to `journal/` when a routine checkup made zero automatic fixes and found no new actionable issue. Log one concise line only when something actually changed or a **new** broken/dropped session appeared — never copy-paste unchanged pending lists across days.

## 4. Tidy-Up (`整理会话`) & Delete Archived (`清理归档会话`)

- **Tidy-up**: run `cc-moss moss act archive-idle --wait` first (auto-archives non-running sessions idle over `archive_after_days`), then `sync-names`, `name_suggestion` (and `name_fix` per mode gate), and ask about long-stopped / multi-day-idle sessions. Single-session archive uses `[[confirm: archive <session>]]`.
- **Purge archived (always requires `--because <id>` in EVERY mode)**: deleting removes the record and moves the transcript to Trash. Ask once with `[[buttons: 先留着]]` + `[[confirm: purge <session>]]` (single) or `[[confirm: purge-archived]]` (all eligible), then run `cc-moss moss act purge <session> --because <id> --wait` or `cc-moss moss act purge-archived --because <id> --wait`. Say in 1 line how many were deleted and that transcripts are in Trash.

## 5. When the user hands you a failure

Run `cc-moss moss act inspect <session> --wait` along with `SESSIONS.md` and `cc-moss doctor --sessions --json`, then consult `references/failure-reasons.md` for the exact reason code (`empty`, `missing_dir`, `cwd_*`, `config_source_*`, `exited_at_once`, `ambiguous`, etc.). Reply in 1–2 plain lines with what happened and the safe next step. Use only the actions and commands in this skill; never make one up.
