# Phase 5–8 Dual Independent R1 Review Report (`007-moss-kube-agent`)

- **Date**: 2026-12-07
- **Branch**: `feature/007-moss-kube-agent`
- **Scope**: `T5.1`–`T8.2` (Persistent 4-column Todos Store & CLI, Embedded Pure-Sync Rust HTTP/SSE Console Server, Zero-Trust Loopback Auth, Slack Bot Avatar Cache, macOS Open Web Console Entry, `apps/console/` Warm Moss Studio `ConsoleShell variant="inset"` 6-page Web Console, Global Skills & Read-Only Audit TanStack Tables, Real-Time SSE & 3 Exclusive Switches, `rust-embed` Single-Binary Packaging, CI & Release Workflows)
- **Final Verdict**: **DUAL PASS — ZERO remaining P0 / P1**

---

## Track 1 — Independent Red-Team Web & Local Security Audit

- **Round 1 Verdict**: FAIL (1 × P0, 4 × P1, 5 × P2)
- **Round 2 Re-Verification Verdict**: **PASS (ZERO remaining P0 / P1)**

| ID | Severity | Finding | Fix & Verified Evidence | Status |
|---|---|---|---|---|
| SEC-P0-1 | P0 | `cc-moss moss web` CLI lacked runtime `CC_MOSS_ROLE`/`CC_MOSS_BRAIN_SCOPE`/subtask/CWD guard (`web-token` theft risk under Host mode) | `cmd/web/mod.rs:625` calls fail-closed `proactive::refuse_any_agent_role` before reading config/token or binding; E2E regression tests (`--print-url`/`--rotate-token`/`--serve`) in `web_console_e2e.rs:1072-1164` | **FIXED & VERIFIED** |
| SEC-P1-1 | P1 | Non-ASCII filenames silently dropped `Content-Disposition` in `tiny_http::Header::from_bytes` + missing `sandbox` CSP on non-HTML attachments (e.g. PDF) | `api_overview_todos.rs:991-1065` emits pure-ASCII fallback + RFC 5987 `filename*=UTF-8''...` and attaches strict `sandbox; default-src 'none'` CSP on all non-image media; `报告.pdf` E2E test in `web_console_e2e.rs:1166-1217` | **FIXED & VERIFIED** |
| SEC-P1-2 | P1 | Active SSE connections ignored `web-token` rotation (revocation bypass + 8-slot SSE exhaustion) | `WebContext.auth_epoch: AtomicU64` (`mod.rs:53,73-109`, `auth.rs:249-293`) terminates SSE cleanly (`0\r\n\r\n`) and frees `SseCounterGuard` on API or on-disk rotation; 8-slot rotation E2E test in `web_console_e2e.rs:1245-1341` | **FIXED & VERIFIED** |
| SEC-P1-3 | P1 | macOS `parseLoopbackConsoleURL` Foundation vs. WHATWG backslash/userinfo URL parser differential | `Client.swift:102-123` rejects `\`, newlines, any `user`/`password` on both `URL` & `URLComponents`, `port < 1024`, and `path != "/auth"`; negative tests in `WebConsoleTests.swift:48-60` | **FIXED & VERIFIED** |
| SEC-P1-4 | P1 | Private local paths in `smoke-e2e.mjs` and `T5.3` spec | Rewrote `smoke-e2e.mjs` with self-contained Node 22 WebSocket CDP client (zero local paths); scrubbed `T5.3` spec; repo-wide hygiene scan 0 hits | **FIXED & VERIFIED** |
| SEC-P2-* | P2 | `CORP`/`COOP` isolation, `CC_MOSS_WEB_DEV_DIR` debug-only gate, strict `script-src 'self'` CSP, `guard.rs` `web-port`/`bot-avatar.*` & symlink checks, `PATCH /api/v1/switches` audit trail, media walker depth/entry caps | All 5 P2 hardening items implemented and verified (`mod.rs`, `assets.rs`, `public/theme-init.js`, `guard.rs`, `slack/mod.rs`, `api_switches_sse.rs`, `api_overview_todos.rs`) | **FIXED & VERIFIED** |

---

## Track 2 — Independent Architecture, Reliability & `larry-ui` Craft Audit

- **Round 1 Verdict**: BLOCK (1 × P0, 4 × P1, 6 × P2)
- **Round 2 Re-Verification Verdict**: **PASS (ZERO remaining P0 / P1)**

| ID | Severity | Finding | Fix & Verified Evidence | Status |
|---|---|---|---|---|
| ARCH-P0-1 | P0 | `.github/workflows/{ci,release}.yml` `console` job omitted `pnpm` version (incompatible with `pnpm 11` lockfile) | Upgraded both workflows to `pnpm/action-setup@v6` (`version: 11`) + `actions/setup-node@v7` (`node-version: "22"`), matching `site.yml` | **FIXED & VERIFIED** |
| ARCH-P1-1 | P1 | `smoke-e2e.mjs` hardcoded personal path, omitted `--no-open`, checked wrong inset/brand DOM selectors | Built-in Node 22 WebSocket CDP client, `--no-open`, strict assertions on `[data-variant="inset"] === 'inset'` and `[data-slot="moss-brand-identity"] === 'Moss'` | **FIXED & VERIFIED** |
| ARCH-P1-2 | P1 | Single-thread HTTP accept loop risked head-of-line blocking and daemon shutdown hang | Fixed 4-thread `std::thread` pool (`HTTP_WORKER_THREADS = 4`) on `Arc<Server>` + `server.unblock()` in `WebServerHandle::stop_and_join()` (zero Tokio preserved) | **FIXED & VERIFIED** |
| ARCH-P1-3 | P1 | SSE pending count mismatch caused badge flicker; 5s idle `fsync`/overview refetch storm; missing `step_up`/`switches` event wiring | Unified `slack_pending_total` (`step_ups + asks + proposals`); `semantic_key()` throttles idle snapshot writes to ≥60s; SSE monitors `cron/jobs.json`, `config.toml`, `.proposals/`, `asks/` and emits `step_up`/`switches`; full frontend subscription alignment | **FIXED & VERIFIED** |
| ARCH-P1-4 | P1 | `DataTable` client-side pagination retained out-of-range `pageIndex` after filtering | Clamped `safePageIndex = Math.min(pageIndex, totalPages - 1)` in `DataTable.tsx:133-176` with effect resync | **FIXED & VERIFIED** |
| ARCH-P2-* | P2 | `AuditBoard` 5th `patrol` KPI, disjoint 7d trend, Kanban keyboard a11y, plain-language copy, History API routing, Contacts `-` suppression, tablet inset rounded border, dev-dir `assets/` cache header | All resolved and verified across Rust & `apps/console/` | **FIXED & VERIFIED** |

---

## Verified Invariants

- **Zero Tokio**: `cargo tree -p cc-moss -i tokio` → zero matches.
- **Zero Web Approval Routes**: Physically absent from HTTP router and UI (`web_console_e2e::zero_web_approval_routes_enforced` + `lint:all` + `smoke-e2e.mjs`).
- **Zero Duplicated macOS Settings**: All 24 macOS client keys excluded; `PATCH /api/v1/switches` uses `#[serde(deny_unknown_fields)]` and rejects client keys fail-closed (`400`).
- **Single-Engine `larry-ui` Compliance**: 41 files pass 7/7 static UI gates + Oxc AST `check-no-double-hover` (0 violations) + `check-cursors` (0 violations).
- **Single-Binary Offline Serving**: `rust-embed` compiles `apps/console/dist/` into `cc-moss` with fallback empty dir for bare Rust CI builds.
