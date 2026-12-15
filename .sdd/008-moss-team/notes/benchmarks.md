# 行业标杆对标与架构取舍（Round 2）

> 返回决策台：[../playground.html#overview](../playground.html#overview) · 权威规格：[../DESIGN.md](../DESIGN.md)
> 核验基线：`cc-moss` `main (3778d53)` · 日期：`2026-12-15`

## 1. 对标总览矩阵

| 参照系统 | 核心标杆机制 | `cc-moss` Round 2 工程落点 | 取舍与超越 |
|---|---|---|---|
| **Anthropic Agent Teams** | ① Mailbox 邮箱解耦替代盲敲终端；② 上级直接 Interrupt / Steer 改派；③ `TeammateIdle` / `TaskCompleted` 生命周期 Hook 驱动协作。 | Per-Slot 持久化收件箱 + `SlotCourier`；祖先专属 `cc-moss interrupt`；7 类下级异常与 `ContextPressure` Hook 按 `parent_slot_id` 路由。 | 补齐基于 `team_members` 祖先链的硬权限校验、4 道终端防误触门禁与 90s `compact` 卡死看门狗。 |
| **OpenClaw** | ① `queue` / `steer` / `interrupt` 三级投递语义分离；② 组织 Allowlist 与深度边界防越权；③ Cron + Heartbeat + Memory 三层常驻引擎。 | `send` 默认入队（`normal`/`urgent`）+ `interrupt` 强改派；`team_members`/`team_links` 权限隔离；持久化 `jobs.json` 扩展 `Once` 与 `Session` 目标。 | 平级/下级严禁越权打断；`NoAgent` shell cron 仍严格锁死 Owner 终端/Web，不向 Agent 敞口。 |
| **Hermes Agent** | ① 从真实纠偏/报错闭环提炼 `agentskills.io` Markdown 技能并渐进加载；② 分层记忆防失忆与上下文膨胀。 | 三层技能治理（L0 内置只读 / L1 `skill-overrides/` 热叠加 / L2 `USER.md` & `skills-user/` 自进化）+ 新增第 7 内置技能 `moss-slack-chat`。 | 发版对账只同步 L0 底座、绝不覆写 L1/L2；全链路 `.snapshots/` 自动备份与一键回滚。 |
| **AGY 内置 `/learn`** | 审视当前会话用户纠偏与排障过程，自动沉淀持久化规则。 | 升级 `cc-moss` 专属 **`%learn [可选描述]`**：支持裸发回溯最近 5–10 轮上下文自动提炼，Claude & AGY 双端统一生效。 | **拒绝直接透传 `/learn`**（防单端分裂与绕过 `guard.rs` 写散落目录）；新增 SHA256 1-Tap Diff 审批与 `cc-moss` 本体自升级工单桥接。 |

## 2. 逐系统深度拆解

### 2.1 Anthropic Agent Teams：邮箱解耦与生命周期事件
- **为何借鉴**：多 Agent 协作最大的工程脆弱点是「直接向对端终端盲敲字符」，导致覆盖人类输入、误确认 Ask/Permission 弹窗、或在流式输出中途截断回合。Anthropic Agent Teams 用 Mailbox 队列把「发消息」与「何时消费」解耦，并通过 `TeammateIdle`/`TaskCompleted` 事件驱动上级调度。
- **`cc-moss` 落地细节**：
  - 统一建一套 **Per-Slot 持久化收件箱**（`<state>/inboxes/<slot_id>/<ulid>.json`）+ 单槽严格串行的 **`SlotCourier`**（`Running` / 无弹窗 / 非 `busy` / 输入框干净 4 道门禁 + 屏幕回读确认 + `2s→5s→15s` 指数退避重试）。
  - 把事件面扩展为 **7 类下级 Hook**（`NeedsYou`、`SessionEnd`、`Stuck`、`ApiOrAuthError`、`ToolDeniedLoop`、`ContextPressure`、`Stop`），全部按 `team_members.parent_slot_id` 经同一条收件箱投递，并支持上级离线 >5m 自动越级兜底。

### 2.2 OpenClaw：三级投递语义与常驻调度边界
- **为何借鉴**：OpenClaw 清晰区分了普通排队（`queue`）、温和平滑引导（`steer`）与紧急中止改派（`interrupt`），同时把定时唤醒（Cron）作为独立常驻能力托管给守护进程。
- **`cc-moss` 落地细节**：
  - `cc-moss send` 默认走可靠排队（`--priority normal|urgent`），紧急改派显式走 `cc-moss interrupt <child> [--then ...]`（或 `send --interrupt`），严格校验 `team_members` 祖先链。
  - 将原本绑定在会话内存里的临时定时迁移到 Daemon 持久化的 `cron/jobs.json`，支持 `Recurring` 与 `Once`（`--after`/`--at`）及 `Slack`/`Session` 双目标投递，彻底消除「重启丢失」与「阻塞 runtime 升级」的双向矛盾。

### 2.3 Hermes Agent：从纠偏闭环到分层技能治理
- **为何借鉴**：Agent 长期可用的关键不是把所有规则塞进单一大 Prompt，而是从真实对话纠偏中提炼结构化 Markdown 技能，按需渐进加载并保持升级可维护。
- **`cc-moss` 落地细节**：
  - 将提示词与技能拆为 **L0（内置只读底座）/ L1（`skill-overrides/` 热叠加层）/ L2（`USER.md`、`SOUL.md`、`skills-user/`）** 三层。
  - 既保证 `cc-moss` 发版时能安全同步 L0 安全红线与 CLI 契约，又保证 Owner 的个性化调教（L1/L2）秒级热生效且发版永不丢失。

### 2.4 AGY 内置 `/learn`：为什么不直接透传而升级 `%learn`
- **不直接透传的 3 个硬原因**：
  1. **单端分裂**：AGY `/learn` 仅在 Antigravity 侧生效，无法覆盖 Claude Code 会话与 Moss 统一规则库。
  2. **绕过安全护栏**：内置 `/learn` 直接改写本地散落规则文件，绕过 `moss/guard.rs` 写保护、缺乏 SHA256 防篡改与 Owner 1-Tap 审批。
  3. **缺少分层与自升级分流**：无法区分「个人偏好」「内置技能热叠加」「可复用工作流」与「`cc-moss` 本体代码缺口」。
- **升级版 `%learn` 的超越**：
  - 支持 Owner 在 Slack 裸发 `%learn` 或带描述 `%learn <内容>`，自动回溯最近 5–10 轮上下文提炼教训；
  - 统一生成 `<state>/daemon/evolve-proposals/<ulid>.json`（含 `content_sha256` 与 Unified Diff），按 4 类推送 1-Tap Slack 卡片；
  - 第 4 类命中 `cc-moss` 本体代码缺口时，沉淀至 `<moss_home>/upgrade-ideas/<ulid>.md`，支持 Owner 一键「记入升级清单」或「热叠加止血 + 派给绑定开发会话」。

## 3. 核心架构收敛结论

四套系统的亮点并未被拼凑成 4 个孤立子系统，而是全部收敛到**唯一共享底座**：
1. **统一传输层**：Per-Slot 持久化收件箱 + `SlotCourier`（服务上下级 `send`、7 类异常 Hook、Cron 唤醒与 `%learn` 开发会话派发）。
2. **统一控制原语**：基于 `team_members` 祖先链的 `interrupt` 与 `compact`（90s 看门狗）。
3. **零外部依赖**：坚持单二进制 + 本地 SQLite + 原子文件，绝不引入 Redis / NATS 等外部中间件。
