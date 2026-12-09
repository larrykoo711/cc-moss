# R2 Stage Clean, UI/UX, Code Review & Security Audit Report

**Branch**: `feature/005-agy-support` · **Baseline**: `ac9c04f` · **Date**: `2026-12-02`

## 1. Scope & Methods

| Pillar | Skill / Standard | Scope | Findings Found → Fixed |
|---|---|---|---|
| **Stage Clean** | `cargo fmt` · `cargo clippy -D warnings` · Swift build · `site` test | Full monorepo | 10 Rust fmt files + 2 Swift compiler warnings → **All fixed (0 warnings)** |
| **UI/UX & Interaction** | `impeccable` + `larry-design` + `.sdd/design-voice.md` | `apps/macos` + `site` | 0 P0 / 8 P1 / 10 P2 → **8/8 P1 + 10/10 P2 fixed** |
| **Full-Module Code Review** | `larry-review` | `crates/moss-core` + `crates/cc-moss` + `apps/macos` | 3 P0 / 7 P1 / 5 P2 → **3/3 P0 + 7/7 P1 + 5/5 P2 fixed** |
| **Security & Privacy (R2)** | `larry-security` (`pnpm audit`, `gitleaks`, manual source review) | `main..HEAD` + tracked tree | 2 P0 / 4 P1 / 7 P2 → **2/2 P0 + 4/4 P1 + 6/7 P2 fixed** (`cargo-audit` CI workflow left as optional P2) |

> **Scanner disclosure (`larry-security`)**:
> - `site/` Node SCA (`pnpm audit` / `node scripts/security-audit.mjs`): `completed_zero` (**0 vulnerabilities**, `ws@8.23.1` via `site/pnpm-workspace.yaml` override; verified under pnpm 10 & pnpm 11).
> - Secret / privacy scan (`gitleaks` + PCRE2 heuristic across `main..HEAD`): `completed_zero` (**0 real secrets / 0 PII leaks**; synthetic test fixtures only).
> - Rust crate SCA (`cargo-audit` / `osv-scanner`) & Semgrep SAST: `not_run` (not installed / no approved local ruleset; covered by manual source review).

## 2. Remediated P0 & P1 Highlights

### Security & Trust Boundaries (P0 + P1)
- **SEC P0-1 (`transcriptPath` validation & bounded reads)**: Added `reply::validate_transcript_path` enforced in both `cmd/moss.rs::stop_hook` and `reply::take_stops_with_transcript` (absolute `.jsonl`, regular non-symlink file, canonical prefix under `~/.gemini/antigravity-cli/brain` or `~/.claude/projects`); hardened `reply::lines_from` with `O_NOFOLLOW`, regular-file check, and 16 MiB cap; hardened `reply::newer_transcript` to skip symlinks.
- **SEC P0-2 (AGY Steward write integrity & cross-backend read-deny symmetry)**:
  - Hardened `guard::decide_agy_steward` (`shell_agy_steward`) to block variable/command expansion, globs, subshells, and scripting interpreters on file-modifying commands and restrict literal shell writes to `journal/`, `memory/`, `drafts/`, `contacts/`, `topics/`, `threads/`, `/dev/null`.
  - Added daemon-side genuine user message ID log (`<state>/daemon/user-say.txt`, outside Moss's workspace) verified by `cmd/act.rs::Hands` before accepting `--because` consent.
  - Closed Steward read-deny symmetry gaps: added `~/.claude.json.backup`, concrete `~/.claude.json.*` backups, `audit.jsonl*`, `name-scan.json`, `<moss_home>/.claude`, and cc-moss config dir to AGY Steward; added `~/.gemini` + `agy_config_dir` to Claude Steward `denyRead` and `AGENTS.md` to `SHELL_READ_ONLY`.
- **SEC P1-1 (`site/` HIGH dev-dep `GHSA-37g9-w4hg-h9qr`)**: Added `site/pnpm-workspace.yaml` override `ws: ">=8.23.0"` resolving `ws@8.23.1`; `npm run audit` exits `0`.
- **SEC P1-2 (Slack Brain scope enforcement)**: Added daemon-managed `<state>/daemon/active-brain-scope` ceiling while non-owner Slack channel turns are in flight, enforced fail-closed in `cmd/brain.rs` (`recall`, `contact get`, `contact list`).
- **SEC P1-3 & P1-4 (`tmux` option termination & `/rename` hardening)**: Added `--` before literal text/names in `send-keys` (`send.rs`, `tmux.rs`) and `rename-session` (`tmux.rs`); validated `/rename` targets (<= 60 visible chars, no control/hidden chars, no leading `-`) and hardened `send.rs::paste` (`O_NOFOLLOW | create_new`, `--`, `delete-buffer` cleanup on error).

### Rust Correctness & Reliability (P0 + P1)
- **CODE P0-1 (AGY-aware liveness everywhere)**: Switched `cmd/moss_talk.rs`, `cmd/moss.rs`, `cmd/act.rs`, and `cmd/restore.rs` to `reconcile::slot_effective_status`; cleanly exited AGY sessions close quietly via `close_by_user` instead of firing false `Interrupted` digests.
- **CODE P0-2 (`sync_agy_state` write/refresh loop)**: Normalized `summary.title` via `naming::clean_name`, handled `foo-2` collision suffixes (`matches_name_or_collision`), skipped no-op `take_name` writes, and guarded `registry::set_tmux_session_name` with `AND COALESCE(tmux_session_name, '') <> ?2`.
- **CODE P0-3 (External restart / backend switch reset)**: Tracked `Looker.running_started_ms` and invoked `talk.moss_restarted(log)` + dialog/trust reset on external `moss restart` or `switch_runtime` early-return.
- **CODE P1-1..P1-6**: Switched `agy::is_presence_locked` to `LOCK_SH | LOCK_NB`; deduplicated multi-PID lock holders and pre-filtered Moss/subagents before `lsof` in `adopt_agy_if_needed`; prevented `newer_transcript` from downgrading `transcript_full.jsonl` to `transcript.jsonl`; aligned AGY `ERROR_MESSAGE.error`/compound content/`status == "ERROR"` parsing in `reply.rs`; fixed `inbox::input()` multiline `> quote` handling & AGY `>` confirm prompts; confirmed AGY `/rename` DB persistence before writing registry.

### macOS UI/UX & Site (8 P1 + 10 P2)
- **Panel & Hover (`PanelView.swift`, `StatusItem.swift`, `Components.swift`, `TooltipCenter.swift`)**: Immediate `pointerRowID` for right-clicks within 120ms row dwell, `clearRowHover()` cancelling `hoverTask` on scroll/data change/disappear + re-checking `hoverGate`, proper `NSEvent.removeMonitor` cleanup, `Esc` & scroll dismissal for `MentionHoverLayer`, empty `.tip("")` guard, instant hover inside open `ActionsMenu`.
- **AGY `/usage` & Visual Craft (`MossCommand.swift`, `MossQuick.swift`, `MossUsage.swift`, `MossScreenCards.swift`, `Theme.swift`)**: Exposed `/usage` (and hid Claude API-only `/cost`) for AGY backend under all account types; added WCAG AA `Theme.amberText(_:)` (5.5:1 light mode); fixed `compactTrailingTile` truncation & `quotaGrid` equal-height alignment; POSIX decimal formatting; dynamic brand glyphs & VoiceOver remaining/used values.
- **Controls, Settings & Copy (`SettingsView.swift`, `SlackSettingsView.swift`, `MossSettings.swift`, `SessionForms.swift`, `MossSessionCards.swift`, `Render.swift`, `site/src/index.template.html`)**: `@Environment(\.isEnabled)` styling/cursor in `SoftButton`/`PressStyle`; visible inline & top-banner save errors in `SlackSettingsView`; `SlackConnectSheet` copy feedback + Return submit; `monoPill` width cap; `MossCard` initial seed without jump + `applyMode` transition; dynamic agent names in forms/empty/about; aligned `site/` Hero & Meet Moss copy with `PRODUCT.md` and Steward/Host FAQ.

## 3. Verification Results

- **Rust**: `cargo fmt --all -- --check` PASS · `cargo clippy --workspace --all-targets -- -D warnings` **0 warnings** · `cargo test --workspace` **100% PASS** (`cc-moss` 215 unit + all integration suites, `moss-core` 292 unit + all integration suites).
- **macOS Swift**: `./scripts/swift.sh test` **0 warnings** · **1,033 tests in 141 suites PASS**.
- **Site**: `npm run build` PASS (4 pages, 6 Markdown docs) · `npm test` **77/77 PASS** · `npm run audit` **0 vulnerabilities (exit 0)**.

## 4. Remaining Optional Item

- **CI Rust SCA (`cargo-audit` / `rustsec/audit-check`)**: Not yet added to `.github/workflows/` (local machine has no `cargo-audit` installed; recommended as a follow-up PR/CI task).
