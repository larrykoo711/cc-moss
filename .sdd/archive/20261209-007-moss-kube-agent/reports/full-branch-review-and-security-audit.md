# Full-Branch Code Review, `/larry-security` & Dependabot Audit Report (`007-moss-kube-agent`)

- **Date**: 2026-12-08
- **Branch Scope**: `main..HEAD` (`feature/007-moss-kube-agent` — full `005` + `007` Phase 1–8)
- **Final Verdict**: **ALL P0 / P1 / High-Impact P2 RESOLVED · SCA 0 VULNERABILITIES · PRODUCTION SECRETS 0 HITS · FULL L3 GREEN**

---

## 1. `/larry-security` Scanner & GitHub Defense Execution Ledger

| Check | Status | Tool & Version | Exit | Scope / Source | Findings | Notes |
|---|---|---|---|---|---|---|
| **OSV SCA (Before Fix)** | `completed_findings` | `osv-scanner 2.7.0` (`osv-scalibr 0.5.3`) | `1` | `Cargo.lock` (246) + `apps/console/pnpm-lock.yaml` (211) + `site/pnpm-lock.yaml` (170) | **3** (Rust) / 0 (Node) | `rustix@1.1.5` (`RUSTSEC-2026-0486`), `serde_json@1.0.154` (`RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`) |
| **OSV SCA (After Fix)** | `completed_zero` | `osv-scanner 2.7.0` | `0` | `Cargo.lock` (247) + `apps/console/pnpm-lock.yaml` (211) + `site/pnpm-lock.yaml` (212) | **0** | Upgraded `rustix -> 1.1.6`, `serde_json -> 1.0.157`, `rusqlite -> 0.43` (SQLite 3.54.1 / `RUSTSEC-2026-0459`), `wrangler -> 4.168.0` |
| **npm Official Audit (`apps/console`)** | `completed_zero` | `pnpm 11.24.0` (`--registry=https://registry.npmjs.org`) | `0` | All scopes (`apps/console/pnpm-lock.yaml`) | **0** | Verified directly against `registry.npmjs.org` (bypassing local mirror lacking audit endpoint) |
| **npm Official Audit (`site`)** | `completed_zero` | `pnpm 11.24.0` (`--registry=https://registry.npmjs.org`) | `0` | All scopes (`site/pnpm-lock.yaml`) | **0** | Also passed `pnpm --dir site run audit` after fixing `site/pnpm-workspace.yaml` |
| **Secret Scan (Working Tree & `main..HEAD`)** | `completed_zero` (production) | `gitleaks 8.30.1` (`--redact`) | `1` (test fixtures) | Full tree + 75 branch commits | **0 production** (47 tree / 40 git hits, 100% inside `tests/` or `#[cfg(test)]` redaction fixtures) | Programmatically verified every hit lies inside `tests/` or below `#[cfg(test)]` |
| **GitHub Dependabot Alerts API** | `not_run` (unauthorized) | `gh` REST API | `403` | `repos/larrykoo711/cc-moss/dependabot/alerts` | `null` | Current `gh` OAuth token lacks `admin:repo_hook` / `security_events` scope; not counted as zero |
| **GitHub Code Scanning / Secret Scanning API** | `not_run` / `unsupported` | `gh` REST API | `403` / `404` | `code-scanning/alerts`, `secret-scanning/alerts` | `null` | Reported honestly as not accessible / not configured on public repo |
| **GitHub Dependabot PRs & Config** | `completed_remediated` | `gh pr list` + `.github/dependabot.yml` | `0` | PRs `#87`, `#88`, `#97` + `.github/dependabot.yml` | **3 PRs absorbed + 1 config gap fixed** | Absorbed `#87` (`rusqlite 0.43`), `#88` (`wrangler 4.168`), `#97` (`anyhow 1.0.105` + `clap 4.6.10`); added `/apps/console` npm ecosystem to `.github/dependabot.yml` |

---

## 2. Full-Branch Code Review Findings & Resolutions

### P0 Critical (5/5 Resolved)
1. **Security fence directory typo (`<state>/ask` vs `<state>/asks/`)**: Protected BOTH `asks` and `ask` across `crates/moss-core/src/moss/guard.rs`, `crates/cc-moss/src/cmd/moss.rs` (Steward Seatbelt), and `crates/cc-moss/src/cmd/moss_worker.rs` (Plane B Seatbelt) with read/write regression tests on `state.join("asks/...")`.
2. **Plane B AGY hot-worker cross-channel / Plane A read escape**: Enforced virtual owner-home vs worker-home boundary across `check_read_tool`, `check_write_tool`, `check_cd_and_protected_cwd`, and `shell_in` whenever `worker == true`, plus added `"drafts"` / `"topics"` to `harden_agy_worker_settings` + regression test.
3. **Boot-time `Instant::now() - 30s` underflow panic**: Replaced with `last_taker_touch: Option<Instant> = None` in `crates/cc-moss/src/cmd/slack.rs`.
4. **`serde_json 1.0.154` `RUSTSEC-2026-0650` (untrusted JSON stack overflow) & `rustix 1.1.5` `RUSTSEC-2026-0486` & `rusqlite 0.41` `RUSTSEC-2026-0459`**: Upgraded to `serde_json 1.0.157`, `rustix 1.1.6`, `rusqlite 0.43` (SQLite 3.54.1), verified 0 OSV hits.
5. **`site/pnpm-workspace.yaml` unedited pnpm 11 placeholders & `site.yml` version drift**: Fixed explicit booleans (`'@parcel/watcher': false`, `esbuild: true`, `workerd: true`), removed deprecated `pnpm.onlyBuiltDependencies`, aligned `.github/workflows/site.yml` to `pnpm/action-setup@v6` (`version: 11`).

### P1 High (19/19 Resolved)
- **Rust (6)**: Unique `AtomicU64` + `create_new` + `O_NOFOLLOW` temp files & `<config_dir>/.config.toml.lock` `flock`; isolated `web_stop` from `daemon_stop`; bounded `TcpStream::connect_timeout` + TLS + 2 MiB WS frame cap + strict `validate_slack_wss_url`; tracked & joined SSE worker threads with 5s write timeout; local-timezone aligned 24h `hourly_activity` zeroing; exponential backoff (`Retry-After`-aware) on Slack `sync_asks` / `sync_skill_proposals` / Outbox `Defer`.
- **Frontend & API Contract (7)**: Unified Overview→Audit IDs (`proposal-<id>`, 1-based `aud-<n>`); `MemoryMasonry` cross-channel card locking & stale clearing; `TodosPage` per-ID functional rollback, `AbortController` + mutation guard, non-destructive outbox/inbox error handling, `TodoDetailSheet` error/busy guards; `ContactsPage` `AbortController`, manual-refresh re-seal, `Set<string>` concurrent reveal lock; `MediaLightbox` scalar effect deps, unclipped scroll-zoom, parent `open` sync; `DataTable` disable misleading client sort on `manualPagination` + `AuditPage` page clamp; WCAG 2.1 AA contrast (`--subtle` & Light `--primary` ≥ 4.8:1).
- **macOS Swift (4)**: `HostReadinessCard` explicit `Binding(get:set:)` (no `.onChange` error-wiping loop) + `mossMode` task id; `MossClient.openWebConsole()` propagates `false` return as error (+ unit test); `SlackPresenceMonitor` gated on `cfg.enabled && cfg.presenceRoute` + `watchedDir` readiness sync + `applicationWillTerminate` `stop()`; `HostModeSetupSheet` surfaces config write failures.
- **CI / Release / Dependabot (2)**: Added `/apps/console` to `.github/dependabot.yml`; added `pnpm audit --prod --registry=https://registry.npmjs.org` to `ci.yml`/`release.yml` and bundled `THIRD-PARTY-LICENSES-CONSOLE.txt` in release archives.

### P2 Medium & Open-Source Hygiene (All Resolved)
- Fail-closed `skills_user` 64-hex `content_sha256`; fail-closed `moss-subtask` ceiling when parent scope unset; `BrainIndex::open` `AlreadyExists` race + `open_readonly` status; `GrantStore::list_all_slots` dir lock; `percent_decode_path` vs query + duplicate `Host`/`Origin`/`Sec-Fetch-Site` rejection + fd `set_permissions`; `prune_media_inbox_lru` `keep` guard + bounded `is_file()` reads; iterative O(N×M) `glob_matches`; stop-aware `BootRecovery`; `symlink_metadata` before `audit.jsonl` rotation; recursive `build.rs` `rerun-if-changed`; mobile drawer focus trap + `aria-expanded`; `Audit`/`RuntimeSwitchesSheet`/`App`/`KanbanBoard`/`sse.ts` (401 detection + jitter)/`api.ts` (403 CSRF retry) hardening; Swift `design-voice.md` copy alignment; bilingual `docs/guide*.md` & `site/` parity; scrubbed `agy.rs`/`agy_e2e.rs` test fixtures, `.sdd/archive/005` generator email, and stray `apps/macos/--demo`.

---

## 3. Final Verification Proof
- **OSV SCA (670 pkgs across Rust + Console + Site)**: `0 issues` (exit 0)
- **npm Official Audit (`apps/console` + `site`)**: `0 vulnerabilities` (exit 0)
- **Gitleaks**: `0 production secrets`
- **Rust L3**: `cargo fmt` + `cargo clippy --all-targets -- -D warnings` + **1,685 passed / 0 failed** + **Zero Tokio**
- **Console L3**: `tsc` 0 errors + 41 files 7/7 UI gates + Oxc AST 0 violations + `vite build` 151ms + **live embedded single-binary 3-viewport Light/Dark E2E PASS**
- **macOS Swift**: **1,053 passed / 0 failed** (143 suites)
- **Site**: **77 passed / 0 failed** · **Shell `zsh -n`**: OK · **Privacy scan**: 0 hits · **Kanban check**: 21/21 consistent.
