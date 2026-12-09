# 007-moss-kube-agent Post-Merge Slack & macOS Full Code Review (2026-12-09)

> **Scope**: 7 post-merge feature/UX commits (`4b83017..bfb0213`, 49 files, `+5,733 / -659`) covering Slack native Agent `loading_messages` & out-of-band stall abort, `moss progress` CLI, decoupled `chat.jsonl` & 6-msg/2h thread backfill, macOS hover cursor fix, hidden-panel hibernation & split FSEvents, 10-msg latest-snapped Moss chat, Host-mode `moss-kube` visual dashboard, and Owner DM active Assistant thread routing.
>
> **Review Panel**: Three independent read-only review tracks (Rust & Slack Security ∥ macOS SwiftUI & Lifecycle ∥ Public-Repo Hygiene & Cross-Commit Regressions) + `cargo fmt` / `cargo clippy` gates.
>
> **Verdict**: **PASS (0 remaining P0/P1/P2)** after full remediation across 49 files.

## Findings & Remediation Summary

### P0 — Critical Security, Taint Isolation & Main-Thread Stability (3/3 Fixed)
1. **P0-1 (`flush_progress_says` outbound authorization, taint & symlink bypass)**: Enforced `cfg` channel/DM allowlist and Plane A `turn-taint.json` cross-channel exfiltration blocking, symlink-safe `workers/` enumeration, `dir.files("json")` queue reading with bounded retries (5 attempts / 15m TTL), Markdown chunking for `KIND_DELEGATION`, and `post_to_owner_dm` fallback routing.
2. **P0-2 (Premature taint clear on out-of-band abort + untainted `KIND_DELEGATION` injection)**: Introduced `AbortingTurn` in `moss_talk` and `moss_worker` so `turn-taint.json`, `active_turn_id`, and `courier` remain armed until the backend turn actually closes; wrapped delegated session `result_excerpt` in `<<<EXTERNAL_UNTRUSTED_CONTENT>>>` with `taint_sources` in `proactive.rs`.
3. **P0-3 (`HostAvatarCache` synchronous MainActor I/O & symlink/FIFO risk)**: Moved avatar loading off `@MainActor` into `actor HostAvatarCache`, validating `<stateDir>/daemon/bot-avatar.{png,jpg,jpeg,webp}`, opening with `O_RDONLY | O_NOFOLLOW | O_NONBLOCK` + `fstat` (`S_ISREG`, `<= 2 MiB`), keying cache on `(path, ino, size, mtime)`, verifying raster UTI, and downsampling via `CGImageSourceCreateThumbnailAtIndex` (`maxPixelSize: 128`).

### P1 — Functional, Concurrency, Reliability & UX (15/15 Fixed)
- **Rust & Slack (8/8)**:
  - Persisted `pushed_thread_ts` on `StepUpRequest` & `PushedAsk` with same-thread ambiguity protection so bare `!approve`/`!deny` resolves inside Owner DM active Assistant threads.
  - Restricted `progress-say/` draining to `dir.files("json")` and fixed empty-`safe_id` `.json` fallback.
  - Made `take_abort` atomic via `rename` and restricted `!stop` abort writes to active in-flight turns (removing queued siblings from `inbox/` first).
  - Moved `active-slack-target.json` writes from enqueue time to dispatch time (`Outcome::Sent`) via `inbox::Message::with_slack_target`.
  - Fixed all 4 SLA state machine regressions (`[Keep waiting]` resetting `SlaLevel::L1Status`, `UpdateCheckIn` clearing `blocks: Some(vec![])`, blockers/stalls taking priority over `custom_status`, and `agent_say_at_ms` decoupled from `--status`).
  - Added `conversations_replies_since` with `oldest` + bounded 5-page pagination for >20-message threads, and passed in-memory `bot_user_id` into `flush_due_bursts`.
  - Hardened `build_kube_snapshot` (`O_NOFOLLOW` + 256 KiB cap on `MEMORY.md`, reused `Brain::status().journal_count`, cleared stale Slack fields when `!slack_enabled`).
  - Split `agent-status.json` from `turn-progress.json` to eliminate RMW races, added `AtomicU64` temp nonces & bounded `O_NOFOLLOW` reads, stripped control chars on `--say`, and surfaced errors when `--status` runs without an active turn.
- **macOS SwiftUI (7/7)**:
  - Re-evaluated `MossReadPolicy.plan` for `chat` after `mossStatus()` updates mode; propagated `mossDesk.update(status:)` in `MossSettings`.
  - Split disjoint `workingCount` / `waitingCount` so waiting-only renders `.warn` (`"N waiting"` / `"N 个待确认"`).
  - Closed floating `.statusBar` panel via `@Environment(\.closePanel)` after opening Moss in Terminal.
  - Added `initial: true` post-layout scroll on hibernation wake for `selectedID` and `focusAsk`.
  - Fixed `CancellationError` fall-through in `AppModel.scheduleRefresh` and `mossChatChanged`.
  - Fixed `MossConversation` 1.08s scroll-up lock, `Load earlier` slice/anchor & `newBelow` accounting, `MossDesk.pending` TTL/eviction pruning, `MossReplyWatch` `.replied`/eviction cleanup, and Host-mode `sayToMoss` handoff guidance.
  - Added `@MainActor NonKeyCursorStack` + `@Environment(\.isEnabled)` cursor gating, stripped stacked `.handCursor()`, and aligned Host Hero quota warning + `NavRail.mossDot` `.waiting` states.

### P2 — Hardening, Cleanup, Unit Tests & Bilingual Docs (8/8 Fixed)
- Recorded Owner DM active thread from coalesced `flush_due_bursts` (excluding `!stop`) with `O_NOFOLLOW` + schema checks.
- Added `slack-owner-dm-thread.json`, `slack-backfilled-threads.json`, and `slack-pending.json` to `guard.rs::DAEMON_SECURITY_ENTRIES` and bounded `load_backfilled_threads`.
- Enforced strict `suffix == val_id`, exact `channel_id` matching, and Host-mode command gating in `handle_turn_control_interaction`.
- Scoped Plane B thread-backfill dedup to per-worker session epoch and suppressed duplicate robotic `DelegationStarted` Slack notices when Moss is live.
- Disabled implicit Core Animation fades and fixed initial Retina `contentsScale` in `BreathingDotView`/`ThinkingDotsView`; hardened panel wake layout & `searchFocused` gating; fixed `SessionSegmentedBar` gap math, Host-mode `fetchMossSuggestion()` guard, EN pluralization, and offline patrol copy.
- Removed dead helper `progress::clear_abort`, marked test-only thread-history wrappers `#[cfg(test)]`, added targeted Rust & Swift unit tests, and updated `docs/guide.md` + `docs/guide.en.md`.

## Verification Evidence
- `cargo fmt --all -- --check`: **PASS**
- `cargo clippy --workspace --all-targets -- -D warnings`: **PASS (0 warnings)**
- `cargo test --workspace`: **PASS (98 suites, 1,737 passed, 0 failed)**
- `./apps/macos/scripts/swift.sh test`: **PASS (145 suites, 1,076 passed, 0 failed)**
- `pnpm --dir apps/console typecheck && pnpm --dir apps/console lint:all && pnpm --dir apps/console build`: **PASS (54 files, 8 UI gates)**
- `cd site && npm run build && npm test`: **PASS (77 passed, 0 failed)**
- Public-repo PII / secret scan across all added lines: **PASS (0 leaks)**
