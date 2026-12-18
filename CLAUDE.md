# cc-moss

Recoverable Claude Code and Antigravity (`agy`) sessions, a persistent Moss daemon (Slack Socket Mode, Moss Dream, visual briefs, team orchestration, and unified Cron), an embedded localhost Web Console, and a native macOS menubar app. Written in Rust, React 19, and SwiftUI. Open source under `larrykoo711/cc-moss` (`Cargo.toml` currently `0.4.1-dev.67`, MSRV `1.89`).

The name comes from MOSS in *The Wandering Earth*: crashes and reboots happen, the work carries on.

## Layout

| Path | Purpose |
|---|---|
| `crates/moss-core/` | Core library: SQLite registry, dual-engine hooks (Claude + `agy`), tmux/`HostBackend`, restore planning, `agy` multi-account quota sensing/failover/auto-hibernate (`agy_quota.rs`), Moss daemon/dream/team/todos/slot-inbox/Slack/brain |
| `crates/cc-moss/` | `cc-moss` CLI binary, TUI picker, daemon, Slack Socket Mode runtime, and pure-sync embedded HTTP/SSE Web Console server (`127.0.0.1:17420`, `rust-embed`) |
| `apps/console/` | Embedded Web Console (React 19 + Tailwind v4 + `larry-ui`, locked to `data-skin="taobao"` Light-only & `data-chart-palette="boardui-apple"`); built into `dist/` and compiled into the Rust binary |
| `apps/macos/` | Native SwiftUI macOS 14+ menubar app (`Package.swift`: `MossKit` + `CCMoss` + `MossKitTests`); packaged and verified with `scripts/bundle.sh` & `scripts/check-bundle.sh` |
| `site/` | Marketing site at `cc-moss.larrykoo.com` governed by `site/DESIGN.md`: static EN + `/zh/` + Markdown twins (`build.mjs`), served by Cloudflare Worker (`worker/index.mjs`, content negotiation + `/mcp`), deployed by `.github/workflows/site.yml` |
| `docs/assets/` · `packaging/homebrew/` | README visuals; Homebrew formula template rendered into `larrykoo711/homebrew-tap` by `release.yml` |
| `.sdd/` · `.github/` | Public SDD archive (`config.md`, `design-voice.md`, active iterations, `archive/`); CI, release & site workflows |

## Conventions

- **Public repo — zero PII**: never commit hostnames, private IPs, real emails, account names, internal project/company names, real Slack channel/user IDs, or credentials anywhere (including `.sdd/`). Use placeholders (`host-a`, `192.0.2.x`, `C0TEAM001`).
- **Commits & docs**: English Conventional Commits (subject + bullets, no AI trailer). `README.md` (Chinese first) and `README.en.md` stay short and friendly; commands and internals live in `docs/guide.md` and `docs/guide.en.md` (update both languages together). See `CONTRIBUTING.md` / `CONTRIBUTING.zh-CN.md`.
- **Isolated E2E**: tests always run against an isolated tmux socket (`tmux -L cc-moss-test`) and a temporary `HOME`, never the user's live tmux server or `~/.claude`.
- **Console vs. site UI boundaries**: `apps/console/` follows `larry-ui` (`taobao` skin, `pnpm lint:all`); `site/` follows `site/DESIGN.md` ("Warm lamplight on a dark desk").

## Pre-Commit Verification (Core Checks)

```bash
# Rust workspace
cargo fmt --all --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --all --locked

# Web console (rebuild before Rust release/embed if console changed)
(cd apps/console && pnpm lint:all && pnpm test:unit && pnpm build)

# macOS menubar app (macOS)
(cd apps/macos && scripts/swift.sh build && scripts/swift.sh test)
# Release bundle & signature check:
(cd apps/macos && scripts/bundle.sh && scripts/check-bundle.sh)

# Website (when site/ changed)
(cd site && pnpm build && pnpm test && pnpm run audit)
```

Additional CI gates (`.github/workflows/ci.yml`): shell asset syntax (`for f in crates/cc-moss/assets/zsh/*.zsh; do zsh -n "$f"; done`), `test-permits` release-feature guard (`cargo tree -p cc-moss -e normal,build,features -i moss-core --locked`), MSRV check, and Homebrew formula render (`packaging/homebrew/render.sh`).

## User-Facing Copy & Website

- In-app and site copy is written for everyday users: plain words, no jargon, sentence case in English, native English rather than translated Chinese. Full rules live in `.sdd/design-voice.md`.
- The website exposes the home page with a plain FAQ and a `/changelog/` timeline (`site/src/changelog.json`, written for people; a test enforces parity with `CHANGELOG.md` versions/dates). Machine/assistant docs live at `/guide/index.md`, `/llms.txt`, and `/mcp`.
- Every claim on `site/` must match `docs/guide.md`. Because pages live under language subpaths (`/zh/`), all links and assets in `site/src` must be root-absolute (`/icon.svg`, verified by `site/test/build.test.mjs`). Structured data must reflect rendered facts only.
