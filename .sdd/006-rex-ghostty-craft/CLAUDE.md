# 006: feature — 吸收 Ghostty 与 Rex 最佳实践（编排原语、零信任恢复、原生工艺与可插拔宿主）

## 来源
- 无 tracker，序号 `006`（见 `.sdd/config.md` `{EDITION}`）；承接 `005-agy-support` 完成多 Agent 与 Moss 双模式底座后的下一阶段工程工艺与架构升级
- 触发：2026-12-04 深度实测与拆解 Superlogical Rex（`rex` 1.0.1 / `Rex.app`）及 Ghostty（`libghostty`）的开放协议、CLI 自动化原语、零信任恢复规则与 macOS 原生交互设计，提炼 7 项高价值实践反哺 `cc-moss`

## 需求摘要
- 核心驱动与缺口（完整三档盘点见 `notes/current-state-baseline.md`）：
  - **D1 终端生态与注意力分诊缺口**：macOS 端尚未支持 `Rex.app`（`com.superlogical.rex`）；且 `Session.state` 存在 `busy=true && attention!=nil` 被错归为「在忙」而非「需要你」的缺陷，列表纯按目录+时间排序缺少活动优先分诊
  - **D2 多 Agent 编排缺少同步等待与事件流**：`cc-moss` 已有 `new`/`send`/`events`/`end`，但缺少 `cc-moss wait`（阻塞等到目标空闲/阻塞/结束并回传结构化回执）与 `cc-moss events --follow`（NDJSON 实时流），导致 Leader 仍需依赖定时轮询
  - **D3 助手技能与会话自省未形成零漂移闭环**：内置 `cc-moss-toolkit` 尚无独立 `cc-moss skill {setup,status,show,remove}` 五态接口与薄壳自解释模式；`CC_MOSS_SLOT_ID` 缺失且 `CC_MOSS_SESSION_NAME` 仅注入 `agy`；macOS `InstallPlan.shown` 硬过滤掉 `"skills"`，UI 看不到也点不到
  - **D4 键盘优先与零冗余轮询工艺**：`⌘K` 不可搜索且在 `QueuePage`/`ReplyLineView` 失活，缺全局 `⌘⇧P` 动作注册表；FSEvents 单次触发扇出 5 进程且多页存在 2.5–10s 定时轮询、`HotKeyCenter.trustTimer` 授权后不停止、`Opener.runBlocking` 无超时保护
  - **D5 自动恢复缺少零信任边界**：`launch_args` 白名单硬编码且不可配置，缺少 `[restore]` 目录白名单/外部沙箱探测与 `bypass_policy` 分级策略
  - **D6 状态判定缺协议优先抽象**：`busy`/`attention` 散落于 hook 与 `capture-pane` 屏显启发式，尚未分层（`Hook > OSC 7501 > Heuristic`）与统一 `ActivityState`
  - **D7 宿主复用器强耦合 `tmux`**：约 32 处 `tmux` 调用分散在 16 个文件（含 9 处绕过 `Tmux<R>` 的裸命令），难以平滑支持 `rex` 等新一代复用器作为可选宿主
- 性质：能力建设 + 原生工艺 + 架构演进 epic（`arch_level: yes`）
- 边界：
  - **只规划、待用户明示「开始」后再进 S3/S4 实施**；实施时全部改动落 `feature/006-rex-ghostty-craft` 分支（或待 `005` 收尾合并后切出），不动 `main`
  - 公开仓红线：正文严禁出现任何私有主机名、内网 IP、个人账号、私有仓名或凭据

## 改动范围
- `crates/moss-core`：非轮询文件监听（`watch.rs`）、协议优先状态层与 OSC 7501 解析（`status.rs`）、外部沙箱探测与 `[restore]` 零信任配置（`sandbox.rs`、`config.rs`、`working_directory.rs`、`launch_args.rs`）、可插拔宿主抽象（`host.rs` + `tmux.rs` 收敛 + 可选 `rex` 适配器）、增量 SQLite 列（保持 schema 向前兼容）
- `crates/cc-moss`：`events --follow --slot`、`wait`、`skill {setup,status,show,remove}`、`whoami`、`new`/`restore`/`restart` 环境变量注入、统一经 `HostBackend` 调度
- `apps/macos`（`MossKit` + `CCMoss`）：新增 `Terminal.rex`、修复 `needsYou` 状态分类与活动优先分诊区、接入 `skills` 欢迎页/设置页状态与刷新、全局可搜索命令面板（`⌘K` / `⌘⇧P`）、并行化刷新与消除冗余定时器
- `docs/guide*.md`、`README*.md`：中英同步文档
- 详细锚点见 `notes/code-anchors-verified.md`

## 目录索引
| 文件 | 用途 |
|---|---|
| `notes/current-state-baseline.md` ⭐ | Rust 与 macOS 双端现状三档盘点（✅ / ⚠️ / ❌ + file:line） |
| `notes/code-anchors-verified.md` ⭐ | 精确代码锚点核实账本（核实日期 2026-12-04，供 S3 保鲜门禁） |
| `DESIGN-rex-ghostty-craft.md` ⭐ | 权威设计：假设清单（A1–A6）、Capability Map（C1–C7）、分模块架构与开放决策（Q1–Q3） |
| `PLAN.md` ⭐ | 5 Phase × 12 Task 分阶段编排、依赖图、Kanban 五态表与推进节奏 |
| `playground.html` | 可视化工程仪表盘（与 `PLAN.md` 双写一致） |

## 依赖链 & 推进
- **当前阶段**：S0–S2 规划就绪（**等待用户审阅设计/开放问题并明示「开始」后进入 S3 spec 化与 S4 实施**）
- **关键路径**：`T1.1 / T1.2（P1 MVP）→ T2.1 → T2.2 → T4.2 → T5.1 → T5.2`（`T2.1` 后 `T3.2` 与 `T4.1` 并行；`T1.2` 后 `T3.1` 可随时并行）

## 开发笔记
- `Rex.app` 实测 `CFBundleIdentifier = com.superlogical.rex`，原生 `Rex.sdef` 提供 `run command <text>`（当前会话开新 tab）与 `new session running <text>`（新建独立会话），接入 `Terminal.rex` 只需改 4 个生产文件 + 3 个单测文件
- `events --follow` 与 `wait` 必须用 `Registry::open_read_only()` 打开 `registry.db`（`stamp: None`），防止只读监听写 WAL 触发自身 `registry.changed` 死循环
- 注入 `CC_MOSS_SLOT_ID` 时必须配对校验 `CC_MOSS_SESSION_ID == event.session_id` 且槽位尚未存在，防止嵌套 shell / 子 Agent 继承环境变量劫持父会话槽位
- macOS 文案严守 `.sdd/design-voice.md`：零 CLI/hook/SKILL.md/tmux 术语，单行说明中文 ≤22 字、英文 ≤60 字符
- 任何涉及 `install --uninstall` 的集成测试必须经 `tests/common/mod.rs::bin()` 沙箱运行，严禁裸调二进制触碰真实 `/Applications`
