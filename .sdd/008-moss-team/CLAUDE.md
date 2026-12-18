# 008-moss-team — 档案导航中枢

> **定位**：`moss-team` 组织架构与舰队进化总卡——Round 1 (`T8.1`–`T8.6`) 落地组织树、双引擎 Hook 注入、Slack 群组保密防线、Web 拓扑画布与分层历史；Round 2 (`T8.7`–`T8.17`) 落地 Slack 交付与 `%learn`/热叠加闭环、Per-Slot 持久化总线与上级 `interrupt`/`compact` 看门狗、7 类下级异常与 50%/70%/85% `ContextPressure` Hook 及统一舰队 Cron。
>
> **当前状态**：✅ **17/17 Task 全部 Done**（Round 1 `6/6` + Wave 1 `2/2` + Wave 2 `4/4` + Wave 3 `5/5`，D1–D6 均按 Option A 落地闭环）。仓内开发版本已演进至 **`0.4.1-dev.67`**（在 `008-moss-team` 底座上继续交付了 L0–L3 交付分级与 Visual Brief、Moss Dream、INFJ-A 4-dial 人格引擎、离线休眠及 `agy` 多账号配额感知/自动故障切换/自动休眠）。

## 档案索引

| 文件 | 角色 | 何时读 |
|---|---|---|
| [playground.html](playground.html) | 可视化决策驾驶舱与 `#kanban` 泳道看板 | 快速总览架构支柱与历史决策 |
| [DESIGN.md](DESIGN.md) | 权威架构规格（§1–§7 Round 1 + §8–§11 Round 2 四大支柱、Schema、Non-Goals 与 D1–D6） | 查阅架构契约与不变量时读 |
| [PLAN.md](PLAN.md) | 全量 Kanban 真相表（**6 Phase × 17 Task**）、依赖图、波次发版记录与任务明细 | 核对历史验收锚点与发版节奏 |
| [notes/benchmarks.md](notes/benchmarks.md) | 行业标杆对标与取舍依据 | 查架构设计动因时读 |
| [notes/gaps-and-anchors.md](notes/gaps-and-anchors.md) | 9 项初始缺口诊断、`FROM_YOU` 安全缺陷实证与代码锚点 | 复查安全修补与代码定位 |
| [notes/schema-and-security.md](notes/schema-and-security.md) | SQLite `registry.db` Schema、6 类原子文件布局、迁移回滚与安全不变量 | 改动存储、权限或安全护栏前必读 |
| [../config.md](../config.md) | 公开开源仓 SDD 约定、CI 门禁与脱敏铁律 | 每次提交或建新档前核对 |

## 关键红线与铁律

- **公开仓零 PII 铁律**：本仓为公开开源仓，`.sdd/008-moss-team/` 下严禁出现真实主机名、个人姓名、真实邮箱、内部项目/公司名、真实 Slack 频道/DM ID 或 `/Users/<realname>`；统一用 `host-a`、`bot-a`、`leader-a`、`worker-a`、`C0TEAM001`、`D0OWNER01` 占位。
- **双写一致门禁**：每次改动 `PLAN.md` 或 `playground.html` 后，必须运行 `gen_kanban.py .sdd/008-moss-team/PLAN.md --check .sdd/008-moss-team/playground.html` 退出码 `0`。
- **安全不变量**：
  - `chat::FROM_YOU` 与 `user-say.txt` 严格仅限真 Owner 终端直写，子会话/Web/Slack 绝不可伪造；
  - `cc-moss interrupt` / `cc-moss compact` 严格校验 `team_members` 祖先链路，平级/下级调用一律 `forbidden`；
  - `NoAgent` shell cron 严格仅限 Owner 终端/Web 控制台创建，绝不开放给 Agent 自主写入。
- **隔离测试红线**：所有集成测试运行于临时 `HOME`、隔离 tmux socket（`tmux -L cc-moss-test`）与本地 mock Slack API，不得触碰真实会话与生产配置。

## 已拍板决策摘要（D1–D6 · 全部按 Option A 落地）

- **D1**：已入编本地子会话回调豁免只读与内部 `send`，破坏性/外发动作维持 Step-Up 审批。
- **D2**：Moss 一次性延迟复查（`Once --after 5m..24h`）在 Host 模式自动放行并审计，Steward 模式走 1-Tap 确认。
- **D3**：下级 `Stop` 上报非 Moss Leader 采用有派单或 `>=30s` + `10s` 防抖 + 单会话静音防刷屏。
- **D4**：`%learn` 诊断自升级缺口支持 1-Tap 卡片落盘清单并可选派发给绑定开发会话。
- **D5**：`ContextPressure` 预警在 `50% / 70% / 85%` 分档上报上级决策，不盲目自动 compact。
- **D6**：按 Wave 1 (`dev.43`) → Wave 2 (`dev.44`) → Wave 3 (`dev.45`) 分波签名上线，后续演进至 `0.4.1-dev.67`。
