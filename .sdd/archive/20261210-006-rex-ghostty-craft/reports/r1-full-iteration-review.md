# Iteration 006 (`006-rex-ghostty-craft`) — R1 Full-Iteration Review & L3 Verification Report

- **Branch**: `feature/006-rex-ghostty-craft` (base `main @ 88bafa7`)
- **Review Baseline**: `cc46f6d` (all 12 tasks implemented: 11/12 Done + T5.2 in Review)
- **Remediation Commits**: `37f318e` (Rust / CLI / `MANUAL.md`), `810ad06` (bilingual docs), `7628f5f` (macOS)
- **Review Method**: Two independent read-only auditors in parallel — **Auditor A** (security boundaries, Rust core, `T5.2 RexBackend`, static escape gates, MSRV 1.89 / Linux CI portability) and **Auditor B** (bilingual docs accuracy, Rust↔macOS cross-layer protocol alignment, `design-voice.md` compliance, public-repo PII hygiene).

---

## 1. Verdict Summary

| Metric | R1 Audit (`cc46f6d`) | Post-Remediation (`7628f5f`) |
|---|---:|---:|
| **Critical** | **0** | **0** |
| **Important** | **8** (4 Rust/T5.2 + 4 Cross-Layer/macOS/Docs) | **0 (8/8 resolved & verified)** |
| **Minor** | **12** (5 Rust + 5 Docs + 2 macOS/Help) | **0 (12/12 resolved & verified)** |
| **Cross-Iteration Security Redlines (6/6)** | **PASS** | **PASS** |
| **Static Zero-Escape Gates** | **PASS** | **PASS** |
| **Public-Repo PII / Secret Scan (`main..HEAD`)** | **0 hits** | **0 hits** |
| **Full Serialized L3 (Rust + Shell + macOS)** | — | **100% PASS (0 failures, 0 warnings)** |

---

## 2. Six Cross-Iteration Security Redlines (All PASS)

1. **`CC_MOSS_SLOT_ID` / `SlotHint` anti-hijack & nested `whoami` isolation — PASS**: `resolve_new_slot_id` enforces fresh slot creation + `expected_session_id == session_id` + canonical 26-char ULID + non-existence; `whoami` opens the registry read-only without touching `registry.changed` and enforces innermost-slot precedence.
2. **Zero-trust `[restore]` policy rules, `bypass_policy`, `HARD_DENIED_RESTORE_FLAGS` case-insensitivity & pre-`SIGTERM` `adopt` guard — PASS**: `built-in > denied_dirs > allowed_dirs` with logical + canonical path checks and TOCTOU recheck; case-insensitive long flags and clustered short flags blocked; `adopt` blocks disallowed dirs before `SIGTERM`; boot restore pre-filters denied dirs before claiming `auto_restore_limit`; `sandbox.rs` uses bounded 64 KiB reads.
3. **OSC 7501 strict parser & lifecycle clearing — PASS**: Double-layer C0/C1/DEL/U+2028..2029/BiDi rejection, 1024B/256B/16-pair caps, strict RFC 4648 base64 validation, freshness window (`-30s..=300s`), and `osc_state`/`osc_updated_at` cleared on all lifecycle termination/transition paths.
4. **`active_tasks` symlink / OOM / `parent_id` isolation — PASS**: 3-layer `symlink_metadata` + `O_NOFOLLOW` + 2 MiB tail budget; AGY strict `parent_id` 8-hop cycle-guarded lineage (never workspace-matching); 6-depth / 64-node process tree cap with LSP/MCP filtering.
5. **`skills` leaf/dangling symlink hardening & Plane B write refusal — PASS**: Shared `skills/` root symlink permitted while leaf/dangling/out-of-bounds symlinks degrade to read-only foreign; `O_NOFOLLOW | O_NONBLOCK` 1 MiB reads and `create_new` atomic writes; `refuse_untrusted_skill_write()` enforced across CLI and Web Console API.
6. **Public repository hygiene (`main..HEAD`) — PASS**: Zero personal home paths, zero private IPs/hostnames, zero credentials/tokens/keys, zero internal-only identifiers.

---

## 3. R1 Findings & Verified Remediation

### Important (8/8 Resolved)

| ID | Area | Finding Summary | Resolution & Verification |
|---|---|---|---|
| **A-I1** | `moss-core/src/host_rex.rs` | `is_rex_no_server_error_msg` missed real `rex 1.0.1` no-server error text (`no Rex server is running ...`, `No Rex server was running`), breaking `list()`→`Ok(vec![])` and idempotent `kill()`. | Added both patterns + real `rex 1.0.1` unit & E2E tests (`37f318e`). |
| **A-I2** | `cmd/{new,hook,whoami}.rs` | `hook.rs` unconditionally called `locate_rex_from_env()` whenever `REX_BLOCK` was present (always set in `Rex.app` tabs), misclassifying default `tmux` users' plain `Rex.app` sessions as `backend = "rex"` (risking `cc-moss end` killing the whole Rex session and blocking `adopt`). | Injected non-secret `CC_MOSS_HOST_BACKEND=rex` on `new --backend rex` (scrubbed in `tests/common/mod.rs`); gated `hook.rs` and `whoami.rs` Rex lookup strictly behind `tmux.is_none() && (backend == Rex \|\| CC_MOSS_HOST_BACKEND == "rex")`; added 4 E2E regression tests (`37f318e`). |
| **A-I3** | `moss-core/src/host_rex.rs` | `ingest_rex_events_reader` used unbounded `reader.lines()` (OOM DoS risk) and `parse_rex_program_status_record` base64-encoded before checking `MAX_OSC7501_DETAIL_BYTES`. | Added `MAX_REX_EVENT_LINE_BYTES = 64 KiB`, replaced with bounded `fill_buf`/`consume` line reader draining over-limit lines without allocation, and added pre-base64 size guard + unit/E2E tests (`37f318e`). |
| **A-I4** | `host_rex.rs` & `reconcile.rs` | Rex OSC 7501 bridge lacked `is_fresh_osc` future-skew rejection and fabricated `now_ms()` when `updated_at` was absent, risking permanent `osc_updated_at` pinning or stale-state resurrection over newer Hooks. | Enforced `is_fresh_osc(ts, now)` in both `ingest_rex_events_reader` and `reconcile::sync_rex_program_status`, rejected missing `updated_at`, required `ts > last_active_at_ms` and monotonic non-duplicate writes + unit/E2E tests (`37f318e`). |
| **B-I1** | `apps/macos/Sources/MossKit/*` & `ProviderRecoveryView.swift` | `Snapshot.swift` did not decode `backend` or `activity`, causing opt-in Rex sessions to degrade to `.copyPath`, disable Send/Rename, and falsely expose a guaranteed-to-fail "Move into tmux" button. | Decoded optional `backend` (`isRex`, `inHostBackend`) and `activity` (`osc7501` `blocked`/`working`/`idle`/`done`), enabled `canOpen` & `Message.allowed` for Rex while excluding `isRex` from `Adopt` & tmux-only `Restart`/`Provider`, and added Swift tests (`7628f5f`). |
| **B-I2** | `cmd/doctor.rs` & `docs/guide*.md` | Bilingual docs promised zero `rex` probing when `[multiplexer]` is unconfigured, but `doctor` still scanned PATH and ran `rex version --json`. | Made `probe_multiplexer()` skip `rex_bin()` and `detect_version()` when `backend == Tmux` and reused a single probe across `checks()` and `run_json()` (`37f318e`). |
| **B-I3** | `apps/macos/Sources/MossKit/InstallPlan.swift` | `ToolkitSkillStatus.decodeDoctor` ignored top-level structured `toolkit_skill` and matched hardcoded English `"toolkit skill"` in `checks` (fragile against localization; mapped `status_for` errors to `.needsUpdate`). | Decoded top-level structured `toolkit_skill.targets` first (mapping errors/unknowns to `.unavailable`), keeping legacy `checks` fallback only for older CLIs + 5-state & localized-check unit tests (`7628f5f`). |
| **B-I4** | `apps/macos/Sources/CCMoss/ShortcutsSettings.swift` | Settings › Shortcuts (`PanelKeys`) omitted `⇧⌘P` and `⌘P` added in T3.1 and kept pre-006 `⌘K` copy. | Added `⇧⌘P` and `⌘P` and synced `⌘K` copy in strict compliance with `.sdd/design-voice.md` (`7628f5f`). |

### Minor (12/12 Resolved)

- **Rust (`37f318e`)**:
  - `A-M1`: Added `--autostart=false` to `focus`/`send`/`send-key` in `host_rex.rs`.
  - `A-M2`: Aligned `RexBackend::for_handle` to `validate_optional_server` and tightened `validate_safe_arg` to check `trim_start().starts_with('-')`.
  - `A-M3`: Added `reject_secret_env_in_argv` defense-in-depth check on leading `env` tokens in `RexBackend::spawn`.
  - `A-M4`: Cleared stale `Hook::Working` `effective_in_turn` on fresh `Osc7501::Idle|Done` in `cmd/wait.rs` and passed resolved `activity` into `emit_result`.
  - `A-M5`: Reused single `probe_multiplexer()` in `doctor.rs`; made missing-handle errors in `act.rs`/`send.rs` backend-neutral.
  - `B-Minor 6` + `MANUAL.md`: Aligned EN/ZH `CONFIG_SET_LONG` (`restore.*` + `multiplexer.backend`); added `wait` exit code `1` to `cc-moss-toolkit/MANUAL.md` (`SKILL.md` remains 34 lines ≤ 42).
- **Bilingual Docs (`810ad06`)**:
  - `B-Minor 1–5`: Clarified Rex `reconcile` `program_status` pull vs library-level `rex events` parser + macOS Rex boundary note; fixed `⌘K` centered-top popover position vs row context menu; added `"in-rex"` to `adopt --json` refusal reasons; documented `wait` exit code `1`; aligned permission row `去允许 / Allow` button label. Verified 0 broken anchors/links.
- **macOS (`7628f5f`)**:
  - `B-Minor 7a–c`: Unified `Moss` naming in `CommandRegistry.swift` visible tooltips (with regression test); reset `EventFeed` cursor on `cliPath` change; made `AppModel.syncToolkitSkills()` re-query actual five-state status for honest outcome toasts.

---

## 4. Full Serialized L3 Verification Evidence

| Gate | Command / Scope | Result |
|---|---|---|
| **Zero New Rust Crates** | `git diff main -- Cargo.toml crates/*/Cargo.toml` | **0 lines changed** (MSRV 1.89 preserved) |
| **Static Zero-Escape Gates** | `Command::new("tmux")` / `Command::new("rex")` / `.runner()` outside `moss-core/src/{tmux,host_rex}.rs` | **0 hits** |
| **Toolkit Skill Cap** | `wc -l crates/cc-moss/templates/skills/cc-moss-toolkit/SKILL.md` | **34 lines** (limit ≤ 42) |
| **Shell Assets Syntax** | `zsh -n` across all tracked `.sh` / `.zsh` scripts | **PASS** |
| **Rust Format & Lint** | `cargo fmt --all --check` & `cargo clippy --all-targets -- -D warnings` | **PASS (0 warnings)** |
| **Rust Full Test Suite** | `cargo test --all --no-fail-fast` | **PASS — all 106 test binaries + `Doc-tests moss_core` (0 failures, 0 errors)** |
| **macOS Full Test Suite** | `./apps/macos/scripts/swift.sh test` | **PASS — 1,154 tests in 150 suites in 2.112s (0 failures, 0 warnings)** |
| **macOS App Build** | `./apps/macos/scripts/swift.sh build --product CCMoss` | **PASS — 0 compiler warnings** |
| **Bilingual Docs & Copy** | Link/anchor check + `.sdd/design-voice.md` forbidden-word check | **0 broken links, 0 forbidden words** |
| **Public-Repo PII Scan** | Full regex scan over `git diff main..HEAD` | **0 PII / 0 secret / 0 private-term hits** |
