# 008-moss-team — 档案导航中枢

> **定位**：`moss-team` 组织架构与舰队进化总卡——Round 1 (`T8.1`–`T8.6`) 已落地组织树、双引擎 Hook 注入、Slack 群组保密防线、Web 拓扑画布与分层历史；**Round 2 (`T8.7`–`T8.17`)** 围绕「Slack 体验与三层技能/`%learn` 闭环」「Per-Slot 持久化总线与上级 `interrupt`/`compact` 看门狗」「7 类下级异常与 50%/70%/85% `ContextPressure` Hook」「统一舰队 Cron」4 大支柱升级全舰队可靠通信与自进化底座。
>
> **当前状态**：🧭 **Round 2 方案待拍板（D1–D6）** · Round 1 (`P0`: `T8.1`–`T8.6`) **6/6 Done**；Wave 1 (`P1`: `T8.7`–`T8.8`, `0.4.1-dev.43`) **2/2 Review 收口中**；Wave 2–3 (`P2`–`P5`: `T8.9`–`T8.17`) **待拍板后按波实施**。

## 档案索引

| 文件 | 角色 | 何时读 |
|---|---|---|
| [playground.html](playground.html) | **极简视觉决策驾驶舱**（一屏全景 + 4 大支柱交互预览 + **D1–D6 拍板台** + 关联文档架 + `#kanban` 泳道看板） | **Owner 60–90 秒拍板首读**；日常查进度直达 `#kanban` |
| [DESIGN.md](DESIGN.md) | 权威架构规格（§1–§7 Round 1 已上线定案 + §8–§11 Round 2 四大支柱、Schema、Non-Goals 与 D1–D6） | 写任何 Task Spec 或架构评审前必读 |
| [PLAN.md](PLAN.md) | 全量 Kanban 真相表（**6 Phase × 17 Task**）、依赖图、波次发版计划与任务工作项明细 | 派发、更新任务状态、核对验收锚点必读 |
| [notes/benchmarks.md](notes/benchmarks.md) | 行业标杆深度对标（Anthropic Agent Teams / OpenClaw / Hermes Agent / AGY `/learn`）与取舍依据 | 查架构设计动因与竞品取舍时读 |
| [notes/gaps-and-anchors.md](notes/gaps-and-anchors.md) | 9 项现状缺口诊断、`moss say` `FROM_YOU` 安全缺陷实证与 10 处精确 `file:line` 代码锚点 | 编写 Spec / 动手改代码前定位入口必读 |
| [notes/schema-and-security.md](notes/schema-and-security.md) | SQLite `registry.db` Schema、6 类原子文件布局、迁移回滚方案、安全不变量与 Non-Goals | 实现存储、安全校验与边界护栏前必读 |
| [../config.md](../config.md) | 公开开源仓 SDD 约定、CI 门禁与脱敏铁律 | 每次提交或建新档前核对 |

## 关键红线与铁律

- **公开仓零 PII 铁律**：本仓为公开开源仓，`.sdd/008-moss-team/` 下严禁出现真实主机名、个人姓名、内部项目/公司名、真实 Slack 频道/DM ID 或 `/Users/<realname>`；统一用 `host-a`、`bot-a`、`leader-a`、`worker-a`、`C0TEAM001`、`D0OWNER01` 占位。
- **双写一致门禁**：每次改动 `PLAN.md` 或 `playground.html` 后，必须运行 `gen_kanban.py .sdd/008-moss-team/PLAN.md --check .sdd/008-moss-team/playground.html` 退出码 `0`。
- **安全不变量**：
  - `chat::FROM_YOU` 与 `user-say.txt` 严格仅限真 Owner 终端直写，子会话/Web/Slack 绝不可伪造；
  - `cc-moss interrupt` / `cc-moss compact` 严格校验 `team_members` 祖先链路，平级/下级调用一律 `forbidden`；
  - `NoAgent` shell cron 严格仅限 Owner 终端/Web 控制台创建，绝不开放给 Agent 自主写入。
- **隔离测试红线**：所有集成测试运行于临时 `HOME`、隔离 tmux socket（`tmux -L cc-moss-test`）与本地 mock Slack API，不得触碰真实会话与生产配置。

## 待拍板清单（打开 `playground.html#decisions` 一键导出）

- **D1**：已入编本地子会话回调 Taint / Step-Up 边界（推荐：豁免只读与内部 `send`，破坏性/外发仍 Step-Up）
- **D2**：Moss 一次性延迟复查（`Once --after 5m..24h`）审批策略（推荐：Host 自动放行 + 审计 / Steward 1-Tap）
- **D3**：下级 `Stop` 上报非 Moss Leader 防刷屏策略（推荐：有派单或 ≥30s + 10s 防抖 + 单会话静音）
- **D4**：`%learn` 诊断 `cc-moss` 代码缺口自升级桥接（推荐：1-Tap 卡片记清单 + 可选派给绑定开发会话）
- **D5**：`ContextPressure` 预警档位与默认行为（推荐：50%/70%/85% 报上级决策，绝不盲目自动 compact）
- **D6**：施工与发版节奏（推荐：先发 Wave 1 `dev.43` 止血，再依次推进 Wave 2 `dev.44` 与 Wave 3 `dev.45`）
