# 008-moss-team — 迭代计划与 Kanban 真相表

> **总览**：6 Phase × 17 Task（**17/17 全部 Done** · P0 Round 1 `6/6` · P1 Wave 1 `2/2` · P2–P3 Wave 2 `4/4` · P4–P5 Wave 3 `5/5`，D1–D6 全部按 Option A 落地闭环）
> **架构规格**：[DESIGN.md](DESIGN.md) · **交互评审与拍板台**：[playground.html](playground.html)

## 波次与发版路线图

| 阶段 | 波次 / 版本 | 目标主题 | 状态 |
|---|---|---|---|
| **P0** | Round 1 (`0.4.1-dev.10–dev.42`) | `moss-team` 组织树、双引擎 Hook 注入、Slack 保密防线、Web 拓扑画布与分层历史 | ✅ 已上线（6/6） |
| **P1** | Wave 1 (`0.4.1-dev.43`) | 线上止血：P0 安全/Daemon/Proactive、Slack 独立 ACK 线程/RBAC/重连环与 macOS/Web P0 | ✅ 已上线 4/4 Mac（2/2） |
| **P2** | Wave 2A (`0.4.1-dev.44`) | 底座瘦身（依赖/死代码清理 + HIG）+ `moss say` `FROM_YOU` 安全修补 + Slack 投递/审批/防串线 9 项硬修 | ✅ 已上线 4/4 Mac（2/2） |
| **P3** | Wave 2B (`0.4.1-dev.44`) | 第 7 内置技能 `moss-slack-chat` + 三层热叠加层 + 升级版 `%learn` 1-Tap 闭环与自升级桥接 | ✅ 已上线 4/4 Mac（2/2） |
| **P4** | Wave 3A (`0.4.1-dev.45`) | 全舰队 Per-Slot 持久化总线 + `SlotCourier` + 上级 `interrupt`/`compact` 看门狗 + 7 类 Hook | ✅ 已完成待签名发版（3/3） |
| **P5** | Wave 3B (`0.4.1-dev.45`) | 统一舰队持久化 Cron（一次性定时器 + Session 目标 + 1-Tap + Web CRUD）+ 深层结构重构 | ✅ 已完成待签名发版（2/2） |

## Kanban 真相表

| Task | 仓 | 依赖 | 状态 | SDD | 验收锚点 |
|---|---|---|---|---|---|
| **T8.1** `moss-core` 组织树数据模型（`team_members` / `team_links` + 环路检测） | moss-core | — | ✅ Done | SDD-T8.1 | `cargo test -p moss-core team` 全绿，环路/自引用单测覆盖 |
| **T8.2** `cc-moss team` CLI、`new` 自动归属与 Claude/AGY 双引擎 Hook 注入 | cc-moss | T8.1 | ✅ Done | SDD-T8.2 | `cc-moss team whoami --json` 与双引擎单次注入集成测试全绿 |
| **T8.3** Slack 非 Owner 私信婉拒门禁 + Plane B 群组保密防线与出站脱敏 | cc-moss | T8.1 | ✅ Done | SDD-T8.3 | `NonOwnerDmBlocked` 冷却测试与 `scrub_channel_leakage` 安全单测全绿 |
| **T8.4** Web 控制台「团队」页（`@xyflow/react` 组织拓扑画布 / 通讯录 / 群组） | web / cc-moss | T8.1, T8.2 | ✅ Done | SDD-T8.4 | `/api/v1/team/*` 集成测试 + 前端 typecheck / lint / build 全绿 |
| **T8.5** Slack 分层历史 L1 增强（头尾锚定线程回填 + 群主时间线浅窗回填） | moss-core / cc-moss | T8.3 | ✅ Done | SDD-T8.5 | 首帖必保 + 预算 ≤3500 字 + 脱敏包装单测全绿 |
| **T8.6** Slack 分层历史 L2 频道锁死深查 CLI（`cc-moss slack history`） | moss-core / cc-moss | T8.5 | ✅ Done | SDD-T8.6 | Plane B 跨频道 fail-closed 拒测 + 上限 30 条/8000 字单测全绿 |
| **T8.7** P0 安全/Daemon/Proactive 加固与线上 6 项高频 Bug 修复 | moss-core / cc-moss | T8.6 | ✅ Done | SDD-T8.7 | `cargo test --all` + `clippy -D warnings` 全绿，6 项线上回归单测通过 |
| **T8.8** Slack 独立 ACK 线程 + RBAC + ULID/DNS 重连环 + macOS/Web P0 | cc-moss / macOS / web | T8.7 | ✅ Done | SDD-T8.8 | 断网恢复无重连环、ULID 零泄漏、macOS/Web P0 验证通过 |
| **T8.9** 全仓依赖清理、约 12k 行死代码清扫与 macOS/Web HIG 抛光 | workspace / web / macOS | T8.8 | ✅ Done | SDD-T8.9 | 零新增警告，`cargo clippy`/`pnpm build`/`swift build` 全绿且死代码清零 |
| **T8.10** `moss say` `FROM_YOU` 安全修补 + Slack 投递/审批/防串线 9 项硬修（DM 回流 / 自动引用 / CJK / `NO_REPLY` / Step-Up 续跑 / Canvas 解析 / 旧版子集防重 / 长回合续期 / 防跨线程串线） | moss-core / cc-moss | T8.8 | ✅ Done | SDD-T8.10 | 子会话调 `moss say` 绝不写 `FROM_YOU`/`user-say.txt`；Step-Up 续跑、Canvas 转 Markdown、旧版子集防重、长回合续期防串线及 4 项 Slack UX 单测全绿 |
| **T8.11** 第 7 内置技能 `moss-slack-chat` + `skill-overrides/` 热叠加层 + Owner CLI 与控制台覆写态 | moss-core / cc-moss / web | T8.10 | ✅ Done | SDD-T8.11 | 启动对账保留叠加层、Agent 写 `skill-overrides/` 被 `guard.rs` 硬拦截、Web 一键恢复默认 |
| **T8.12** 升级版 `%learn` 上下文复盘 + Daemon 提案 + 1-Tap 进化卡片 + `profile rollback` + 自升级工单桥接 | moss-core / cc-moss / web | T8.11 | ✅ Done | SDD-T8.12 | 裸发 `%learn` 自动提炼 + SHA256 防篡改 + 4 类分流 1-Tap 审批 + 回滚闭环全测绿 |
| **T8.13** Per-Slot 持久化收件箱 + 统一 `SlotCourier`（4 道门禁）+ 可靠 `cc-moss send` | moss-core / cc-moss | T8.10 | ✅ Done | SDD-T8.13 | `0o600`+`flock` 持久化、弹窗/busy/人类输入门禁拦截、回读校验与退避重试全绿 |
| **T8.14** 上级 `cc-moss interrupt` 打断改派 + `cc-moss compact` 90s 卡死看门狗 | moss-core / cc-moss | T8.13 | ✅ Done | SDD-T8.14 | 平级/下级调用硬拒 `forbidden`；`Escape` 停稳后注入新指令；90s `CompactHung` 触发上报 |
| **T8.15** 7 类下级异常 & 50%/70%/85% `ContextPressure` Hook 路由器 + 拓扑卡片上下文占比 | moss-core / cc-moss / web | T8.13, T8.14 | ✅ Done | SDD-T8.15 | 7 类事件均按 `parent_slot_id` 路由并带冷却/越级兜底；拓扑卡片实时显示 `context_usage` |
| **T8.16** 统一舰队 Cron（一次性定时器 + Session 目标 + `moss cron propose` 1-Tap + Web CRUD） | moss-core / cc-moss / web | T8.13 | ✅ Done | SDD-T8.16 | 旧 `jobs.json` 无损兼容、`Once` 自动清理、`NoAgent` 拒 Agent 创建、1-Tap 与 Web CRUD 全绿 |
| **T8.17** 深层结构重构（`fs_atomic` / `cmd/slack/` 模块拆分 / Web & Swift 去重） | workspace / web / macOS | T8.15, T8.16 | ✅ Done | SDD-T8.17 | 全仓零行为回归，L3 全检（`fmt`/`clippy`/`test`/`web`/`swift`）绿 |

## 任务明细（Steps）

**T8.1 `moss-core` 组织树数据模型**【moss-core】：在 `registry.db` 落地 `team_members` 与 `team_links` 表；实现 `team_set_parent` 环路与自引用检测；补充 `[team]` 配置开关与只读查表接口。验收：`cargo test -p moss-core team` 全绿。

**T8.2 `cc-moss team` CLI 与双引擎 Hook 注入**【cc-moss】：实现 `cc-moss team` 系列子命令与 `whoami --json`；升级 `cc-moss new` 支持 `--parent/--role/--group/--peer` 与调用者自动归属；在 `hook.rs` 实现 Claude 与 AGY 按 `org_rev > injected_rev` 精准单次注入。验收：双引擎注入集成测试全绿。

**T8.3 Slack 非 Owner 私信门禁与 Plane B 保密防线**【cc-moss】：新增 `DenyReason::NonOwnerDmBlocked` 与 10 分钟冷却礼貌婉拒；移除 `known_peer_dms` 出站旁路；落地 Plane B Prompt 守口如瓶规则与 `scrub_channel_leakage` 路径/ULID/内网 IP 出站脱敏。验收：私信门禁与出站脱敏安全测试全绿。

**T8.4 Web 控制台「团队」页**【web / cc-moss】：实现 `/api/v1/team/*` 接口与 SSE 刷新；将侧栏「通讯」升级为「团队」（协作拓扑画布 / 通讯录 / 群组）；基于 `@xyflow/react` + `@dagrejs/dagre` 实现节点卡片、语义连线与检查抽屉。验收：前端 typecheck/lint/build 与 API 集成测试全绿。

**T8.5 Slack 分层历史 L1 增强**【moss-core / cc-moss】：新增 `conversations_history` API 封装；升级线程回填为首帖必保 + 最近 8 条头尾锚定（24h 窗、≤3500 字）；新增群主时间线 L1 浅窗回填（2h、≤2500 字）与 `untrusted` 包装。验收：回填裁剪与脱敏单测全绿。

**T8.6 Slack 分层历史 L2 频道锁死深查 CLI**【moss-core / cc-moss】：实现只读子命令 `cc-moss slack history`；在 `guard.rs` 与 CLI 实施 Plane B `CC_MOSS_WORKER_CHANNEL` 频道硬锁 fail-closed；强制 30 条/8000 字硬上限与附件仅吐元信息。验收：跨频道拒测与边界单测全绿。

**T8.7 P0 安全/Daemon/Proactive 加固与线上 6 项高频 Bug 修复**【moss-core / cc-moss】：修复 30 分钟心跳/巡检误刷屏与误归档根因；加固 Daemon 重启哨兵与状态对账；补齐 6 项线上实测问题回归用例。验收：`cargo test --all` 与 `clippy -D warnings` 全绿。

**T8.8 Slack 独立 ACK 线程 + RBAC + ULID/DNS 重连环 + macOS/Web P0**【cc-moss / macOS / web】：将长任务确认收敛至独立 ACK 线程；收紧 RBAC 动作校验；修复出站文本 26 位 ULID 泄漏与 DNS 抖动重连死循环；修复 macOS 与 Web P0 交互缺陷。验收：断网恢复压测、ULID 过滤单测与端到端冒烟全绿。

**T8.9 全仓依赖清理、死代码清扫与 HIG 抛光**【workspace / web / macOS】：审计并清理 Rust/Web 冗余依赖与未引用模块（目标清扫约 12k 行死代码）；统一 macOS Settings 与 Web Console HIG 间距、焦态与文案一致性。验收：`cargo clippy`/`pnpm build`/`swift build` 全绿且无死代码警告。

**T8.10 `moss say` `FROM_YOU` 安全修补与 Slack 投递/审批/防串线 9 项硬修**【moss-core / cc-moss】：堵死子会话 `cc-moss moss say` 写入 `user-say.txt` 与伪造 `FROM_YOU`（改标 `session:<name>` + `KIND_CALLBACK`）；`act.rs` 继承 `active-slack-target.json` 使回执自动回流 Owner DM 并与 `progress --say` 去重；实现 DM `latest_dm_inbound_ts` 错位自动引用；三层统一清洗 `NO_REPLY` 变体并在 `format.rs` 新增代码块/URL 安全 `normalize_cjk_bold`；`handle_step_up_interaction` 批准后稳定入队高优 `KIND_STEP_UP_RESUME`（对已批准 `action_digest` 免 Taint）自动续跑被拦 `moss act`；入站解析 Slack Canvas/Huddle（`quip`/`vnd.slack-docs`）为干净 Markdown 并还原 `@U...`，存 `<file_id>-<clean-title>.md` 且不暴露 `moss/media-inbox/`；旧版提醒改存已通知 `(slot_id, version)` 集合，子集缩减不重发；`moss_talk` 活跃长工具回合自动续期、兜底文案读人格名并移除「去终端看」；回合结束/超时强清 `active-slack-target.json` 且 `progress --say` 校验 `msg_id` 杜绝跨线程串线。验收：安全防伪造、9 项 Slack 投递/审批/防串线回归单测全绿。

**T8.11 第 7 内置技能 `moss-slack-chat` 与 `skill-overrides/` 热叠加层**【moss-core / cc-moss / web】：新增 `templates/moss/skills/moss-slack-chat/SKILL.md` 并接入启动对账与审核清单；实现 `<moss_home>/skill-overrides/<builtin>.md` 热加载（优先覆盖 L0 同项、发版绝不覆盖）与 `guard.rs` Agent 写拦截；新增 Owner 终端 `cc-moss moss skill override/reset`；Web Skills 页展示「已覆写」标识、叠加预览与一键恢复默认。验收：对账保留叠加层测试、`guard.rs` 拦测与 Web 构建全绿。

**T8.12 升级版 `%learn` 上下文复盘 + 1-Tap 进化卡片 + 自升级工单桥接**【moss-core / cc-moss / web】：升级 `%learn [可选描述]` 支持裸发回溯最近 5–10 轮上下文与纠偏自动提炼；落地 `<state>/daemon/evolve-proposals/<ulid>.json`（含 `content_sha256` 与 Unified Diff）及 4 类智能分流 1-Tap Slack 卡片；实现 `upgrade-ideas/<ulid>.md` 自升级清单与可选开发会话派发；补齐 `cc-moss moss profile rollback <user|soul|identity>`。验收：4 类提案审批、篡改校验、快照回滚与双端复盘测试全绿。

**T8.13 Per-Slot 持久化收件箱 + 统一 `SlotCourier` + 可靠 `cc-moss send`**【moss-core / cc-moss】：实现 `<state>/inboxes/<slot_id>/<ulid>.json`（`0o600`、`O_NOFOLLOW`、`flock` 原子写、50 条上限、24h TTL）；实现 `SlotCourier` 4 道门禁（Running / 无弹窗 / 非 busy / 输入框干净）+ 屏幕回读校验 + 2s/5s/15s 退避重试；升级 `cc-moss send` 默认可靠入队（`--priority`/`--wait-delivered`/`--json`/`--raw-immediate`）并强制 `send moss` 走收件箱；新增 `msg status` 与 `inbox list`。验收：门禁拦截、并发串行与离线恢复投递集成测试全绿。

**T8.14 上级 `cc-moss interrupt` 打断改派与 `compact` 90s 看门狗**【moss-core / cc-moss】：基于 `team_members` 实现严格祖先链路校验（平级/下级硬拒 `forbidden`）；实现 `interrupt` 状态机（暂停低优入队 → `Escape` 中断与 1.5s 重试 → 8s 有界等待 `idle` → 可选 `--then` 高优信封注入与回读确认，仅 `--abort-shell` 补 `C-c`）；实现 `cc-moss compact <child> [--focus ...]` 与 90 秒 `CompactHung` 看门狗自动上报上级。验收：越权拒绝、打断改派与看门狗超时单测全绿。

**T8.15 7 类下级异常 & 50%/70%/85% `ContextPressure` Hook 路由器**【moss-core / cc-moss / web】：统一路由 `NeedsYou`/`SessionEnd`/`Stuck`/`ApiOrAuthError`/`ToolDeniedLoop`/`ContextPressure`/`Stop` 至 `parent_slot_id` 对应收件箱；双端采集 Claude JSONL `usage` 与 AGY token 占比写入 `Slot.context_usage` 并同步到 Web 拓扑卡片；落实每类事件去重冷却、50%/70%/85% 单次触发与上级离线 >5m 越级兜底。验收：7 类事件路由、去重冷却、越级兜底与前端卡片展示验证全绿。

**T8.16 统一舰队 Cron & 一次性定时器**【moss-core / cc-moss / web】：向后兼容扩展 `cron/jobs.json` 支持 `Recurring` 与 `Once`（`--after`/`--at`，触发后 24h 自动清理）及 `Slack`/`Session` 双目标投递；保留 `NoAgent` 仅 Owner 创建红线；实现 `cc-moss moss cron propose` 与 1-Tap 审批卡片（展示未来 3 次触发时间）；补齐 Web 巡检/定时页新建、编辑、试跑、暂停与删除 CRUD。验收：兼容解析、一次性触发清理、权限红线与 Web CRUD 验证全绿。

**T8.17 深层结构重构（`fs_atomic` / `cmd/slack/` 拆分 / Web & Swift 去重）**【workspace / web / macOS】：抽取公共 `fs_atomic` 原子写原语消除重复；按职责将超长 `cmd/slack.rs` 拆分为子模块目录；清理 Web Console 与 macOS Swift 侧重复组件与状态胶水。验收：零行为变更，L3 全量 CI（`fmt` / `clippy` / `test` / Web / Swift）全绿。

## 变更日志

- `2026-12-11`：Round 1 (`T8.1`–`T8.6`) 立项并陆续合入 `main`。
- `2026-12-15`：启动 Round 2 升级规划（`T8.7`–`T8.17`），完成行业标杆对标、四大支柱架构设计与交互式拍板台 `playground.html`（待 Owner 拍板 D1–D6）。
- `2026-12-15`：将 2 项生产实测缺口纳入 `T8.10`（Step-Up 批准后 `KIND_STEP_UP_RESUME` 自动续跑闭环、Slack Canvas/Huddle `quip` 转 Markdown 与受控 handoff 转交），同步更新 `DESIGN.md`、`gaps-and-anchors.md` 与 `playground.html`。
- `2026-12-15`：`T8.7`/`T8.8` (`0.4.1-dev.43`) 全网 4/4 Mac 验收上线标 Done；将 3 项新增现场实证 Bug（旧版提醒子集缩减防重、长工具回合 60s 续期与人格名兜底、`active-slack-target` 超时清零防串线）补入 `T8.10`。
- `2026-12-15`：D1–D6 全部按 Option A 拍板；Wave 2（`0.4.1-dev.44` · `T8.9`–`T8.12`）4 轨实施并全栈验绿（净删 16k+ 行死代码、568+439 Rust 单测、70/70 E2E、1,193 Swift 测试、8/8 `larry-ui`），已 4/4 Mac 签名上线。
- `2026-12-15`：Wave 3（`0.4.1-dev.45` · `T8.13`–`T8.17`）4 轨全量收口（Per-Slot 收件箱 + `SlotCourier` + 祖先专属 `interrupt`/`compact` 90s 看门狗 + 7 类异常与 50/70/85% `ContextPressure` Hook + 统一舰队 Cron/1-Tap/Web CRUD + `cmd/slack/` 13 模块拆分 + Web/Swift `code-simplifier` 重构），全仓 **17/17 Done**、587+453 Rust 单测、76/76 E2E、1,197 Swift 测试与 8/8 `larry-ui` 全绿。
