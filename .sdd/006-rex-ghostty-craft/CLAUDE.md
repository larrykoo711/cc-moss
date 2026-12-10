# 006: feature — 吸收 Ghostty 与 Rex 最佳实践（编排原语、零信任恢复、原生工艺与可插拔宿主）

## 来源
- 无 tracker，序号 `006`（见 `.sdd/config.md` `{EDITION}`）；承接 `005-agy-support` 与 `007-moss-kube-agent`（已全量合入 `main @ 88bafa7`）后的工程工艺与架构升级
- 触发：2026-12-04 深度实测与拆解 Superlogical Rex（`rex` 1.0.x / `Rex.app`）及 Ghostty（`libghostty`）的开放协议、CLI 自动化原语、零信任恢复规则与 macOS 原生交互设计，提炼 7 项高价值实践反哺 `cc-moss`；2026-12-09 基于 `main @ 88bafa7` 完成全量重核与去重

## 需求摘要
- 核心驱动与缺口（2026-12-09 重核三档盘点见 `notes/current-state-baseline.md`）：
  - **D1 终端生态、注意力分诊与拖拽授权**：macOS 端尚未接入 `Rex.app`（`com.superlogical.rex`）；`SessionState` 仍存在 `busy=true && attention!=nil` 错归「在忙」缺陷（新增 `.needsYou` 须经 `isRunning` 保护 `007` 的 `MossHostWorkspace`）；权限页缺 Rex 式拖拽图标授权且 GUI/CLI 的 FDA 探测口径不统一
  - **D2 多 Agent 编排缺少同步等待与事件流**：已有 `events` 一次性查询，仍缺 `cc-moss wait` 与 `events --follow`（NDJSON 流，须保留 007 worker 拒访护栏并切只读）及 `moss-core/src/watch.rs`（同步为 Web Console SSE 提速）
  - **D3 助手技能与会话自省未形成零漂移闭环**：内置 `cc-moss-toolkit` 尚无独立 `cc-moss skill {setup,status,show,remove}` 真五态（避开 `007` `enum SkillCommand` 并同步回灌 `doctor` / Web Console `api_audit_skills.rs` / macOS UI）；`CC_MOSS_SLOT_ID` 缺失且 Claude 未注入 `CC_MOSS_SESSION_NAME`
  - **D4 键盘优先与剩余轮询收尾**：`⌘K` 不可搜索、`PanelView.swift:1008` `⌘P` 吞掉 `⌘⇧P`、快捷键在 `QueuePage`/`ReplyLineView`/Host `MossHostWorkspace` 失活；`007` 已完成约 50–60% 的轮询优化，剩余 `readMoss()` 安全条件并行化、`HotKeyCenter.trustTimer` 授权停表、`Opener` 15s 超时、`EventFeed` 接入事件流与 `MossCard` 单飞去重
  - **D5 自动恢复缺少零信任边界**：`launch_args` 白名单硬编码且不可配置，缺 `[restore]` 目录白/黑名单、外部沙箱探测、`bypass_policy` 与 `host.rs` 开机恢复前置过滤
  - **D6 状态判定缺协议优先抽象与活跃子任务透出**：缺 `Hook > OSC 7501 > Heuristic` 分层与统一 `ActivityState`（与 `007` `TurnPhase` 解耦）；`007` `proactive.rs` 仅落地 subagent `bool` 探针且有 `parent_id` 缺失误报，缺计数、后台子进程、会话级 cron 与 macOS 大图标镂空角标
  - **D7 宿主复用器强耦合 `tmux`**：生产代码现存 **12 处裸 `tmux` 调用 + 4 处 `.runner().run()` 逃逸口**，需先收敛（保 `Socket::Isolated` 给 Moss 与 `moss_worker`）再抽 `HostBackend` trait；`T5.2` 配置节避开 `007` `[host]` 改用 `[multiplexer]`
- 性质：能力建设 + 原生工艺 + 架构演进 epic（`arch_level: yes`）
- 边界：
  - **S3/S4 实施中**：分支 `feature/006-rex-ghostty-craft`（2026-12-09 用户拍板 Q5–Q7 全按推荐开工），不动 `main`
  - 公开仓红线：正文严禁出现任何私有主机名、内网 IP、个人账号、私有仓名、真实 Slack ID 或凭据

## 改动范围
- `crates/moss-core`：`watch.rs`（`kqueue`/`inotify`）、`status.rs`（OSC 7501 + `ActivityState`）、`active_tasks.rs`（+ `agent/agy.rs` 暴露 `parent_id`）、`sandbox.rs` + `[restore]` 配置与过滤、`host.rs` + `tmux.rs`（`Socket::Isolated` + 全量类型化）+ 可选 `host_rex.rs`（`[multiplexer]`）、增量 SQLite 列
- `crates/cc-moss`：`events --follow --slot`、`wait`、`skill {setup,status,show,remove}`（`ToolkitSkillCommand`）、`whoami`、双引擎 env 注入、`web/api_switches_sse.rs` 与 `web/api_audit_skills.rs` 协同复用、`host.rs` 开机恢复前置过滤、统一经 `Tmux`/`HostBackend` 调度
- `apps/macos`（`MossKit` + `CCMoss`）：`Terminal.rex`、`SessionState.isRunning` + `needsYou` 分诊区、技能 UI、拖拽图标授权与统一 FDA 口径、`KeyPanel` 全局快捷键与 `⌘K`/`⌘⇧P` 命令面板、post-007 瘦身版零轮询收尾、`SessionRow.stateIcon` 活跃子任务角标
- `docs/guide*.md`、`README*.md`：中英同步文档
- 详细锚点见 `notes/code-anchors-verified.md`（2026-12-09 重核）

## 目录索引
| 文件 | 用途 |
|---|---|
| `notes/current-state-baseline.md` ⭐ | Rust 与 macOS 双端现状三档盘点（2026-12-09 重核，基线 `main @ 88bafa7`） |
| `notes/code-anchors-verified.md` ⭐ | 精确代码锚点核实账本（2026-12-09 重核，供 S3 保鲜门禁） |
| `DESIGN-rex-ghostty-craft.md` ⭐ | 权威设计：假设清单（A1–A6）、Capability Map、post-007 防回归约束与决策台账（Q1–Q7） |
| `PLAN.md` ⭐ | 5 Phase × 12 Task 分阶段编排、依赖图、Kanban 五态表与推进节奏 |
| `playground.html` | 可视化工程仪表盘（与 `PLAN.md` 双写一致） |

## 依赖链 & 推进
- **当前阶段**：S3/S4 实施中（分支 `feature/006-rex-ghostty-craft`，Wave 1 启动）
- **关键路径**：`T2.1 → T4.2 → T5.1 → T5.2`（Wave 1：`T1.1` / `T1.2` / `T1.3` / `T2.1` / `T4.1` 并行；Wave 2：`T3.1` / `T4.3` / `T2.2` / `T3.2` / `T4.2`；Wave 3：`T5.1` → 门控 `T5.2`）

## 开发笔记
- 本机已安装 `/Applications/Rex.app` 与 `/opt/homebrew/bin/rex`，`T1.1` 与 `T5.2` 具备实机验证条件
- `events --follow` 与 `wait` 必须用 `Registry::open_read_only()` 打开 `registry.db`（`stamp: None`）并保留 `cmd/events.rs:15-17` 007 worker 拒访护栏
- `T1.2` 新增 `SessionState.needsYou` 时务必先抽 `SessionState.isRunning` 并同步 12+ 处调用点（尤其是 `MossHostWorkspace.swift:22`），防 Host 仪表盘 `waitingCount` 归零
- `T3.2` 并行化 `MossModel.readMoss()` 必须按 `prePlan.chat` 分支，保证 Host 态零多余 `mossChat` 且 `host -> steward` 跃迁首帧不漏刷聊天
- macOS 文案严守 `.sdd/design-voice.md`：零 CLI/hook/SKILL.md/tmux/subagent/cron/PID/进程 术语，单行中文 ≤22 字、英文 ≤60 字符
- 任何涉及 `install --uninstall` 的集成测试必须经 `tests/common/mod.rs::bin()` 沙箱运行；**严禁同时并行跑 Rust 与 Swift 重构建**
