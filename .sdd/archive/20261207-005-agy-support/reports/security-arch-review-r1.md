# R1 Security & Architecture Review Report — `005-agy-support`

- **Review Scope**: `b0f562e..5a0a979` (`crates/moss-core/`, `crates/cc-moss/`, `apps/macos/`)
- **Date**: 2026-12-01
- **Status**: **CLOSED (0 open P0 / 0 open P1)** — all 3 P0 and 5 P1 findings fixed with regression tests and verified green across Rust (1,360 tests) and Swift (1,028 tests).

## Findings Summary

| Severity | ID | Area | Summary | Disposition |
|---|---|---|---|---|
| **P0** | P0-1 | Slack Bridge (`cmd/slack.rs`, `policy.rs`, `cmd/act.rs`) | `can_run_host_command` unused at runtime; non-owner Slack messages written as `FROM_YOU` (consent forgery risk); channel messages stripped scope context and control-char check | **FIXED & VERIFIED** (`can_run_host_command` enforced; `FROM_SLACK_OWNER`/`FROM_SLACK_CHANNEL` tags; channel scope framing + control-char stripping) |
| **P0** | P0-2 | Moss Baseline Guard (`moss/guard.rs`, `cmd/moss.rs`) | `--home` discarded before `guard::decide_for_mode`; `check_write_tool` checked first path key only without symlink/canonical resolution; `shell()` missed inline scripting interpreters, non-adjacent `sed -i`, and glob stems | **FIXED & VERIFIED** (`decide_for_mode_in` wired with `--home`; all path keys + symlink/canonical resolution; scripting interpreters, `sed/perl -i`, and protected globs blocked) |
| **P0** | P0-3 | Moss Brain Contacts (`brain/contacts.rs`) | Markdown heading injection in `## Private Notes` flipped index/parser back to `shared`; `upsert_contact` hardcoded `scope: shared` overwriting `owner-private` contacts | **FIXED & VERIFIED** (`#`/`##` demoted; `## Private Notes` terminal to EOF; existing contact frontmatter `scope` preserved) |
| **P1** | P1-1 | Swift ↔ Rust JSON Error Contract (`MossKit/Client.swift`, `SlackSettings.swift`) | Non-zero exit on multi-line JSON errors caused `firstLine(out)` to surface literal `"{"` | **FIXED & VERIFIED** (`extractJSONError(from:)` + unit test) |
| **P1** | P1-2 | Slack Channel Mentions (`policy.rs`, `cmd/slack.rs`) | Channel listener ignored `is_app_mention` and deduped before mention check | **FIXED & VERIFIED** (`DenyReason::MentionRequired` + dedup after auth) |
| **P1** | P1-3 | Slack Status Owner Sync (`cmd/slack.rs`) | Clearing `slack.owner_user_id` left stale Owner fields in `slack status --json` | **FIXED & VERIFIED** (`compute_status` clears stale Owner fields) |
| **P1** | P1-4 | Brain Channel Role Frontmatter (`brain/store.rs`) | `set_channel_role` accepted arbitrary incoming frontmatter `scope:` | **FIXED & VERIFIED** (incoming frontmatter stripped before canonical scope) |
| **P1** | P1-5 | Slack Bridge Auth Recovery & URL Redaction (`cmd/slack.rs`, `moss/inspect.rs`) | `fatal_auth_paused` stuck after reconnect; `ticket=` query param not in `SECRET_KV_NAMES` | **FIXED & VERIFIED** (`FatalAuthPause` token/mtime fingerprint + `"ticket"` redaction & WS query stripping) |

## Verified Clean Invariants

- AGY `PreToolUse` 0-byte passthrough across both session hooks (`cmd/hook.rs`, `agent/agy.rs`) and Moss guard (`cmd/moss.rs`).
- Slack tokens never passed in CLI argv; Keychain `exit 36` mapped to `SecretError::Locked` without clearing saved tokens.
- Slack Web API form endpoints (`auth.test`, `apps.connections.open`, `conversations.open`, `users.info`) strictly use `application/x-www-form-urlencoded` with redirects disabled.
- Block Kit interactive actions enforce Owner-only verification and atomic `ask::Store` `O_NOFOLLOW` handling.
- Brain FTS5 `BrainIndex::recall` enforces SQL-level `WHERE d.scope IN ('shared', ?2)` and path-traversal / `O_NOFOLLOW` guards.
- Moss dual-backend mutual exclusion (`claude` XOR `agy`) with `moss-lifecycle.lock` and symlink-safe `.claude/` ↔ `.agents/` cleanup.
- Reconcile & restore cleanly partition `claude` vs `agy`.
- Test suite tmux isolation and public-repo privacy hygiene verified clean.
