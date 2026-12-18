# sdd 项目配置（cc-moss）

> 位置：`cc-moss/.sdd/config.md`。本仓为公开开源仓，档案随仓公开——正文严禁出现真实主机名、内网地址、真实邮箱、账号、凭据、内部项目/公司名或真实 Slack ID；示例一律用 `host-a` / `192.0.2.x`（RFC 5737）/`C0TEAM001` 占位。

## {WORKSPACE}
- 值：`.sdd/`；入 git：是（公开）；目录命名：`<ID>-<slug>`，ID 为三位自增序号

## {EDITION}
- 当前无 tracker：三位自增序号（`001`、`002`…）。
- 已归档（`archive/`）：
  - `20261016-001-cli` — Stage 1 终端版
  - `20261017-002-menubar` — Stage 2 macOS 状态栏 App
  - `20261017-003-site-agent` — 官网与 Agent 可读端点
  - `20261201-004-moss-agent` — Stage 3 Moss 常驻与会话运维（v0.3.0–v0.3.17）
  - `20261207-005-agy-support` — Google `agy` 接入、双后端互斥与 Slack App Agent
  - `20261209-007-moss-kube-agent` — 数字人员工双面隔离、Todos 看板与内嵌 Web 控制台
  - `20261210-006-rex-ghostty-craft` — Rex/Ghostty 工艺、零轮询事件、零信任 `[restore]` 与 `HostBackend`
- 当前主卡：`008-moss-team` — 组织树、双引擎 Hook、Slack 分层历史/交付、Per-Slot 总线、`interrupt`/`compact` 看门狗、7 类异常 Hook 与统一舰队 Cron（17/17 Done，持续演进至 `0.4.1-dev.67`）
- 后续待立项：`009-voice`（语音对话）

## {REPOS}
| 子项目 | 语言 | 完整 CI 命令（L3 的组成） |
|---|---|---|
| `cc-moss`（Cargo workspace） | Rust（MSRV `1.89`） | `cargo fmt --all --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --all --locked` |
| `apps/console`（内嵌 Web 控制台） | TypeScript / React 19 / Tailwind v4 (`larry-ui`) | `cd apps/console && pnpm lint:all && pnpm test:unit && pnpm build` |
| `apps/macos`（状态栏 App） | Swift / SwiftUI（macOS 14+） | `cd apps/macos && scripts/swift.sh build && scripts/swift.sh test`（发版增跑 `scripts/bundle.sh` + `scripts/check-bundle.sh`） |
| `site`（官网 `cc-moss.larrykoo.com`） | JS / Cloudflare Worker | `cd site && pnpm build && pnpm test && pnpm run audit` |
| shell 资产（zsh / tmux / starship） | zsh / toml | `zsh -n` 语法检查 + `cargo test` 临时 HOME 集成测试 |

- 分支流：S4 实施走 `feature/<ID>-<slug>` 分支，S6 集成 squash 回 `main`；推 `main` 须用户明确授权。
- commit message：英文 Conventional Commits（`feat:` `fix:` `docs:` `chore:` `refactor:` `test:`），一行主题 + 要点列表，不带 AI 生成信息。

## {CHECK_TIERS}
- L1：spec 的 `verify:`（单 crate `cargo test -p <crate> <filter>` / `pnpm test:unit` / `swift.sh test`）
- L2：`cargo clippy --all-targets --locked -- -D warnings && cargo test --all --locked` + 对应子项目检查
- L3：`{REPOS}` 全部受影响子项目完整 CI 命令
- SDD_KEY_ENV：`TZ`

## {REVIEW_AGENTS}
- 专职子 Agent + 自拟维度；涉及 shell 注入、文件覆盖、钩子写入或公开仓脱敏的任务必加一名安全与零 PII 评审者

## {REQUIRED_SKILLS}
| 阶段 | 子 skill / 规范 |
|---|---|
| S1 设计出图 | `archify` |
| S4 `apps/console` 前端 | `larry-ui`（锁定 `data-skin="taobao"` Light-only）+ `impeccable` + `better-*` |
| S4 `site/` 官网前端 | `site/DESIGN.md` + `larry-design` + `better-*` |
| S6 发版 | `references/release-protocol.md`（GitHub Releases + Apple Developer ID 签名公证 + `larrykoo711/homebrew-tap`） |

## {BACKUP_SKILL}
- 档案入 git，无需额外备份

## {TRACKER}
- 无

## {REGISTER}
- 跨迭代约定写在仓库根 `CLAUDE.md` 与 `CONTRIBUTING.md`

## {RELEASE}
- `release-protocol` 兜底；分发渠道：GitHub Releases（签名公证 `cc-moss.app` + CLI）+ `larrykoo711/homebrew-tap`

## {LESSONS_TEMPLATE}
- 三段式「现象 → 根因 → 规避」

## {E2E_ENV}
- 端到端验证在本机用独立 tmux socket（`tmux -L cc-moss-test`）与临时 `HOME` 跑，绝不碰用户默认 tmux server 与真实 `~/.claude`
