# 005: feature — Google Antigravity (`agy`) 支持、守护进程 Moss 双后端互斥切换与管家/主人双模式

## 来源
- 无 tracker，序号 005（见 `.sdd/config.md` `{EDITION}`）；`001`–`004` 已于 2026-12-01 归档至 `.sdd/archive/`
- 触发：用户 2026-12-01 提出两类核心演进：
  1. 为 `cc-moss` 增加 Google Antigravity CLI（`agy`）的完整支持，并支持守护进程 Moss 在 `claude` / `agy` 之间**严格互斥切换**（防止双守护 agent 冲突），`cc-moss new` 默认 agent 与 Moss 后端均在设置中可配、切换后自动重启；
  2. 解决 Moss 处理会话故障时频繁撞墙（launchd TCC + Seatbelt 沙箱 + `moss act` 能力不足），并面向未来 Slack 远程整机托管场景，确立守护进程 Moss 的 **管家模式（Steward，受控） / 主人模式（Host，完全控制）** 双模式架构。

## 需求摘要
- 缺口与驱动（证据见 `notes/drivers-evidence.md`）：
  - **D1 仅支持 Claude Code**：`cc-moss` 的钩子安装、新建、恢复、对账、transcript 解析与搜索均硬编码 Claude Code，无法管理与恢复 `agy` 会话
  - **D2 守护进程 Moss 绑定 Claude 单后端**：用户希望在 `claude` 与 `agy` 间自由切换 Moss，且二者**绝对互斥**（同刻仅一后端运行）
  - **D3 新会话默认 Agent 缺少设置项**：需要支持 `--agent` 与设置页选择默认 `claude` / `agy`
  - **D4 Moss 排障能力受限（三层墙）**：launchd TCC + Seatbelt 沙箱 + `moss act` 动作缺项导致大量故障只能退回终端手动处理
  - **D5 面向远程整机托管（Slack Bot）的架构缺位**：需要在不破坏管家模式安全底线的前提下，支持切换为可完全接管本机与会话的「主人模式（Host Mode）」
- 性质：能力建设 epic，架构级（`arch_level: yes`）
- 边界：
  - 本迭代统一分 6 个 Stage 交付：`agy` 全链路支持、Moss `claude`/`agy` 互斥切换、管家/主人双模式与 `moss inspect`/扩展 `moss act`/TCC 护栏、`larry-design` 图标与 macOS App 全量适配、以及 **Slack App OAuth Agent 接入 + 在场路由 + 独立「设置 › Slack」窗格**；
  - 公开仓：正文不得出现主机名、内网地址、个人账号、私有仓名与真实凭据。

## 改动范围
- `crates/moss-core`：多 Agent 抽象（`agent/agy.rs`、`hooks_json.rs`、`transcript` 按 agent 分发、`config.rs` 新增 `sessions.default_agent` / `moss.agent` / `moss.mode`、`moss/` 双后端互斥状态机与双模式护栏、`working_directory` / TCC 诊断）
- `crates/cc-moss`：`setup`/`doctor`/`hook`/`new`/`restore`/`restart`/`adopt`/`ls`/`find`/`pick`/`reconcile` 适配 `agy`；`daemon` & `moss` 实现互斥切换重启、双模式铺家、`moss inspect` 与扩展 `moss act`
- `apps/macos`（`MossKit` + `CCMoss`）：会话列表与新建表单支持 `claude`/`agy`；设置 › 通用加入默认 Agent；设置 › Moss 加入后端切换（提示并自动重启）与管家/主人模式切换（风险确认 + TCC 指引）
- `docs/guide*.md`、`README*.md`、`site/`：中英同步文档与隐私说明
- 详细代码锚点见 `notes/current-state-baseline.md` 与 `notes/code-anchors-verified.md`

## 目录索引
| 文件 | 用途 |
|------|------|
| `notes/drivers-evidence.md` ⭐ | 立项依据、用户原话驱动、三层权限墙实证与 S0 复发检查 |
| `notes/agy-facts.md` ⭐ | Antigravity CLI (`agy` v1.5.20) 实测与官方文档事实（hooks / flags / sandbox / transcript / 待探针清单） |
| `notes/current-state-baseline.md` ⭐ | 现有 `cc-moss` 代码基线三档盘点（✅ / ⚠️ / ❌ + file:line） |
| `notes/code-anchors-verified.md` | 锚点逐条核实表（带核实日期，供 S3 保鲜校验） |
| `DESIGN-agy-support.md` ⭐ | 权威设计：假设清单、Capability Map、多 Agent 抽象、Moss 互斥切换状态机、管家/主人双模式与 TCC 架构 |
| `diagrams/architecture-multi-agent-moss.html` | 多 Agent + Moss 双后端互斥与管家/主人双模式架构图（archify） |
| `diagrams/sequence-moss-switch.html` | Moss 后端/模式互斥切换与自动重启时序图（archify） |
| `PLAN.md` ⭐ | 6 Phase × 12 Task 分 Stage 编排、依赖图、Kanban 与日志 |
| `playground.html` | 可视化工程看板（与 PLAN.md 双写一致） |

## 依赖链 & 推进
- **当前阶段**：📦 **已归档（`archive/20261207-005-agy-support` · 12/12 Done）**（2026-12-03 完成全部 6 Phase × 12 Task、R1/R2 评审与真机 E2E；2026-12-04 修复 AGY `--effort` 恢复冲突 `b8ef430`；2026-12-07 补齐 `SSH_*` 清理与 S6 收尾日志后归档；代码已线性承接于 `feature/007-moss-kube-agent`，随 `007` 整链合入 `main`）
- **关键路径**：`T1.1 → T1.2 → T1.3 → T2.1 → T3.1 → T3.2 → T5.1 → T5.2 → T5.3 → T6.1`（全部完成）

## 开发笔记
- 公开仓：提交前一律用私有词表扫描新增文件与 diff
- 所有探针与测试使用独立 tmux socket 与临时 `HOME` / `CC_MOSS_STATE_DIR`，不得污染用户真实 `~/.claude`、`~/.gemini` 或运行中的 tmux server
- `agy` 的 `hooks.json` 要求 stdout 输出合法 JSON（空行为需输出 `{}`），且无 `SessionEnd` 钩子——这是与 Claude 适配器的核心差异
- 守护进程切换 `moss.agent` 或 `moss.mode` 时必须遵循「旧进程确证退出 → 清理对端托管配置 → 启动新后端」的硬不变量，绝不允许双 Moss 并存
