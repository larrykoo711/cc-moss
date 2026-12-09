# DESIGN — 006-rex-ghostty-craft：吸收 Ghostty 与 Rex 最佳实践

> 状态：S1 设计待用户审阅 · 编写日期：`2026-12-04`
> 配套基线：`notes/current-state-baseline.md` · 锚点账本：`notes/code-anchors-verified.md`

---

## 1. 背景与定位边界

Superlogical **Rex**（`rex` 1.0.1，基于 `libghostty`）与 **Ghostty** 代表了当代终端基础设施与 macOS 原生工艺的最高水准。二者与 `cc-moss` 的关系是**互补而非替代**：

- **Rex / Ghostty 解决基础设施层**：终端渲染、C/S 多路复用、跨机隧道与开放终端协议（OSC 7501 / OSC 7577）。
- **`cc-moss` 拥有 AI 业务语义层**：Claude Code / AGY 对话恢复、`/rename` 同步、API 渠道切换、Moss 管家大脑（档案/分层记忆/知识库/通讯录）、Slack 远程问答审批与 24/7 Host Mode 托管。

本迭代不重复造终端渲染器，而是将 Ghostty 与 Rex 验证过的 **7 项高杠杆工程与交互实践**系统化吸收进 `cc-moss`，同时为未来支持 `rex` 作为可选宿主后端做好接口解耦。

---

## 2. 假设清单（请审阅纠偏）

| 编号 | 假设 | 若不成立的影响 |
|---|---|---|
| **A1** | `Rex.app` 1.0.x 的 `CFBundleIdentifier` 保持为 `com.superlogical.rex`，其 `Rex.sdef` 提供的 `run command <text>` 与 `new session running <text>` 为稳定公开 AppleScript 契约 | 需在 `LaunchPlan.swift` 降级为 `rex run` CLI 路径 |
| **A2** | `cc-moss` 保持纯同步 Rust 栈（`rusqlite` + `libc` + `signal-hook`，不引入 `tokio`），`events --follow` 与 `wait` 用操作系统原生 `kqueue`（macOS）/ `inotify`（Linux）监听 `registry.changed` | 若未来 daemon 迁移到异步运行时，可保留 `watch.rs` 同步接口供 CLI 零冷启动开销使用 |
| **A3** | `cc-moss` 所有新增 JSON 字段与 SQLite 列坚持**只增不破（additive）**，维持 `schema: 1`（CLI JSON）与 `SCHEMA_VERSION = 2`（SQLite `ensure_columns`），不破坏旧版 App / 脚本 | 若需破坏性变更须升 schema 版本并写迁移 |
| **A4** | `tmux` 在本迭代全周期仍为默认宿主后端；`RexBackend`（P5 `T5.2`）作为显式 opt-in 实验后端（`[host] backend = "rex"` 或 `--backend rex`），且守护进程 Moss 自身仍保持独立 `-L cc-moss-moss` tmux 隔离 | 保证零回归，不影响现有全部 tmux 用户 |
| **A5** | macOS 端全部新增可见文案严格遵守 `.sdd/design-voice.md`（零 CLI/hook/SKILL.md/tmux 术语，单行中文 ≤22 字、英文 ≤60 字符） | 需在 `T1.2`、`T3.1` 验收时跑 `design-voice` 逐行核查 |
| **A6** | 外部沙箱探测仅作只读环境识别与默认策略判断，不引入任何额外外部依赖或特权操作 | 无副作用，macOS/Linux 双平台可用 |

---

## 3. Capability Map（稳定模块划分，无环 DAG）

| Module ID | 职责 | 依赖 | 对应 Phase / Task |
|---|---|---|---|
| `rex-terminal-interop` | macOS 端原生接入 `Rex.app`（打开/新建标签页/独立会话/自动化权限） | — | P1 · `T1.1` |
| `activity-triage-and-skill-ui` | 修复 `needsYou` 分类 bug + 活动优先分诊区 + 欢迎页/设置页暴露 `cc-moss-toolkit` 技能状态与一键刷新 | — | P1 · `T1.2` |
| `drag-to-settings-permissions` | 借鉴 Rex Onboarding 交互：在欢迎页、权限设置页与主人模式弹窗提供「拖拽图标到系统设置」一键授权卡片（精确绑定 `cc-moss.app` 与守护进程 CLI 真实路径） | — | P1 · `T1.3` |
| `event-stream-and-wait` | `kqueue/inotify` 零轮询监听底座、`events --follow --slot` NDJSON 流与 `cc-moss wait` 同步原语 | — | P2 · `T2.1` |
| `zero-drift-skill-and-identity` | 独立 `cc-moss skill {setup,status,show,remove}` 五态与薄壳模式 + 双引擎 `CC_MOSS_SLOT_ID`/`CC_MOSS_SESSION_NAME` 注入 + `cc-moss whoami` | `event-stream-and-wait`（共享只读查询约定） | P2 · `T2.2` |
| `command-palette-and-hotkeys` | 面板根级键盘优先拦截 + 复用 `DropdownList` 打造可搜索 `⌘K` / 全局 `⌘⇧P` 动作面板 | `activity-triage-and-skill-ui` | P3 · `T3.1` |
| `zero-polling-macos-refresh` | 并行化 `MossModel`、授权后停 `HotKeyCenter` 定时、`Opener` 超时兜底、以事件流/按需触发替代多页定时轮询 | `event-stream-and-wait` | P3 · `T3.2` |
| `zero-trust-restore-rules` | `[restore]` 目录白/黑名单、`bypass_policy`、`extra_keep_flags`/`drop_flags` 与外部沙箱只读探针 | — | P4 · `T4.1` |
| `protocol-status-osc7501` | 统一 `ActivityState` + 三级优先级（`Hook > OSC 7501 > Heuristic`）+ OSC 7501 解析器与增量落库 | `event-stream-and-wait` | P4 · `T4.2` |
| `session-active-tasks-badge` | 识别会话内活跃的后台进程 / subagent / cron 定时任务（双引擎探测 + `ls --json` `active_tasks`），并在 macOS 会话前置 `24×24` 状态大图标上以重叠小角标 + 悬停明细直观呈现 | `activity-triage-and-skill-ui` | P4 · `T4.3` |
| `pluggable-host-backend` | 收敛裸 `tmux` 调用 → 抽出 `HostBackend` trait（`TmuxBackend` 零变更迁移）→ 实验性 `RexBackend` 与全量收口 | `protocol-status-osc7501`, `zero-drift-skill-and-identity` | P5 · `T5.1`, `T5.2` |

---

## 4. 核心架构设计

### 4.1 架构总览（数据流与分层）

```text
┌─────────────────────────────────────────────────────────────────────────┐
│                       macOS Native App (CCMoss / MossKit)               │
│  [Activity Triage: Needs You > Working > Waiting > Interrupted]         │
│  [Command Palette ⌘K / ⌘⇧P]  [Rex.app Terminal]  [Assistant Skills UI] │
└───────────────────────────────┬──────────────────────┬──────────────────┘
                                │ events --follow      │ AppleScript / CLI
                                │ (NDJSON, zero-poll)  ▼
┌───────────────────────────────▼─────────────────────────────────────────┐
│                         cc-moss CLI & Daemon                            │
│  wait · events --follow · skill {setup,status,show,remove} · whoami     │
│  end · new · restore ([restore] zero-trust + sandbox probe)             │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │
┌───────────────────────────────▼─────────────────────────────────────────┐
│                             moss-core                                   │
│  ┌──────────────┐  ┌─────────────────────────┐  ┌────────────────────┐ │
│  │ watch.rs     │  │ status.rs               │  │ host.rs            │ │
│  │ kqueue /     │  │ Hook > OSC 7501 > Heur. │  │ HostBackend trait  │ │
│  │ inotify      │  │ ActivityState unified   │  │ ├── TmuxBackend    │ │
│  └──────────────┘  └─────────────────────────┘  │ └── RexBackend(exp)│ │
│                                                 └────────────────────┘ │
└─────────────────────────────────────────────────────────────────────────┘
```

### 4.2 模块要点设计

#### M1 · `Rex.app` 原生终端集成（`T1.1`）
- `MossKit/Terminal.swift` 新增 `case rex`，`bundleID = "com.superlogical.rex"`，`displayName = "Rex"`，`supportsTabs = true`。
- `MossKit/LaunchPlan.swift`：
  - `.tab`：通过 `tell application id "com.superlogical.rex"` 执行 `activate` + `run command <shellLine>`（复用当前活动会话并新开标签页，无会话时自动新建）。
  - `.window`：执行 `activate` + `new session running <shellLine>`（新建独立 Rex 会话）。
- `Permissions.swift` 纳入 Automation 权限检查，`SettingsView.swift` 搜索关键词补充 `"rex"`。

#### M2 · 活动优先分诊 + 助手技能 UI（`T1.2`）
- **修复状态分类缺陷**：在 `MossKit/SessionState.swift` 新增 `.needsYou`（或优先级高于 `.working`），当 `status == "running" && needsYou` 时始终归入「需要你」，彻底解决 `busy=true && attention="permission"` 被错算进「在忙」的问题。
- **活动优先分诊区**：`StateFilterBar` 调整为 `全部 / 需要你 / 在忙 / 等你回话 / 已中断`；`SessionList` 在 `Pinned` 之后、`Projects` 之前自动浮出「需要你」分诊区（仅在存在 `needsYou` 会话时出现，按 `permission > question > input` 排序），行状态直白文案：`等你同意` / `有个问题` / `等你回话`（严守 `.sdd/design-voice.md` §2.1 & §2.3）。
- **助手技能 UI**：将 `"skills"` 加入 `InstallPlan.shown` 与 `WelcomeView.parts`（中文 `让助手会自己管会话` / 英文 `Let assistants manage sessions`）；在 `SettingsView` 新增 `助手内置技能` / `Assistant skills` 行（说明：`让助手知道怎么开、看和结束会话。` 16 字 ≤22），需更新时提供一键「更新」按钮调用 `cc-moss setup --skills-only --yes`；若检测到用户自定义版本，诚实展示「已保留你的版本」。

#### M2b · 拖拽图标到系统设置完成授权（`T1.3`）
- **交互借鉴（Rex Onboarding）**：macOS「系统设置 › 隐私与安全性 › 辅助功能 / 完全磁盘访问权限」原生列表支持直接拖入应用或二进制的文件 URL（`public.file-url`），用户无需手动点 `+` 并在 Finder 弹窗里翻找路径。
- **实现设计**：
  - 抽象可复用组件 `DraggablePermissionTargetView`（展示高分辨率 App 图标/二进制代理图标 + 拖拽手柄 + 明确悬停高亮），通过 `.onDrag { NSItemProvider(object: resolvedURL as NSURL) }` 导出标准文件 URL；支持拖拽同时保留一键「打开系统设置」按钮作为兜底。
  - **关键授权目标区分**：
    - **辅助功能（全局快捷键）**：拖拽目标为 `Bundle.main.bundleURL`（`cc-moss.app`）。
    - **完全磁盘访问（主人模式守护进程）**：真实读受保护目录的是 LaunchAgent 守护进程所运行的 CLI 二进制，拖拽目标解析为真实 `cliPath` 的规范路径（若未来 CLI 内置进 App Bundle 则自动归一为 `Bundle.main.bundleURL`），确保一拖即生效、不会出现「拖了 App 但守护进程仍无权限」的假成功。
  - **落点**：统一接入 `WelcomeView.swift`、`PermissionsSettings.swift` 与 `HostModeSetupSheet.swift`；文案遵守 `.sdd/design-voice.md`（中文：`把这个图标拖进系统设置即可` / 英文：`Drag this icon into System Settings`）。

#### M3 · 零轮询 `events --follow` 与 `cc-moss wait`（`T2.1`）
- **`moss-core/src/watch.rs`**：基于 `libc::kqueue`（macOS `EVFILT_VNODE`）与 `libc::inotify`（Linux）监听 `<state>/registry.changed`（文件未创建时监听 `<state>` 目录），附带 1s 超时滴答用于兜底静默进程退出（如 `SIGKILL` 无 hook）与响应 `SIGINT`/`SIGTERM`；降级路径 200ms `stat`。
- **防自触发铁律**：`events --follow` 与 `wait` 一律以 `Registry::open_read_only()` 打开数据库（`stamp: None`），确保观察者绝不写 WAL 或触碰 `registry.changed`。
- **`cc-moss events --follow [--since SEQ] [--slot <target>] [--json]`**：非 `--follow` 保持现有 JSON 对象兼容；`--follow --json` 逐行输出 NDJSON 并立即 `flush()`。
- **`cc-moss wait <target> [--until idle|stopped|attention|any] [--timeout Ns] [--json]`**：
  - 进入监听前先做一次即时求值（消除已满足条件时的竞态丢事件）。
  - `--until idle` 同时验证 `effective_status == Running && !provider::in_turn(slot) && slot.attention.is_none()`。
  - 返回结构化回执 `{schema: 1, result: "matched"|"timeout", condition, slot_id, status, busy, attention, last_seq, elapsed_ms}`；命中退出 `0`，超时退出 `124`。

#### M4 · 零漂移 `cc-moss skill` + 环境变量注入 + `cc-moss whoami`（`T2.2`）
- **`cc-moss skill {setup, status, show, remove}`**：
  - `status [--json]` 按目标返回精确五态：`current | outdated | missing | foreign | unsupported`（含 `agent`、`path`、`installed_version`、`expected_version`）。
  - `show` 输出当前运行二进制内嵌的最新完整操作手册；托管模板升级为**薄壳自解释形态**（核心铁律 + 常用速查 + 引导需要完整契约时运行 `cc-moss skill show`），降低版本升级漂移与常驻上下文 token 占用。
  - `setup --skills-only` 保留为兼容别名。
- **双引擎环境变量注入**：`new.rs`、`restore.rs`、`restart.rs` 对 **Claude 与 AGY 统一注入** `CC_MOSS_SLOT_ID`、`CC_MOSS_SESSION_NAME`、`CC_MOSS_SESSION_ID`。`new.rs` 预生成 ULID `slot_id`，`registry.rs` 仅在 `CC_MOSS_SESSION_ID == event.session_id` 且槽位尚未存在时采纳，杜绝子 shell / subagent 继承劫持父槽位。
- **`cc-moss whoami [--json]`**：按 `CC_MOSS_SLOT_ID`（校验 pane 或祖先 PID）→ `tmux::locate` → 祖先 PID 链三级定位，输出 `{schema: 1, managed, matched_by, slot_id, name, agent, session_id, cwd, status}`；不在受管会话中时诚实返回 `managed: false`。

#### M5 · macOS 全局命令面板 + 零冗余轮询（`T3.1`, `T3.2`）
- **命令面板（`T3.1`）**：将 `⌘K` / `⌘⇧P` / `⌘N` / `⌘R` / `⌘,` 快捷键拦截上移至 `KeyPanel` / 面板根视图，确保在 `QueuePage`、`ReplyLineView`、`MossPage` 全域有效；引入轻量 `CommandRegistry` 复用现有 `DropdownList` 毛玻璃组件，支持模糊搜索全局动作（跳到任意会话、跳到下一个「需要你」、新建、全部找回、结束并归档、切换助手、同步助手技能、打开设置）。
- **零阻塞与降扇出（`T3.2`）**：
  - `MossModel.readMoss()` 改为 `async let` 并行拉取 `mossStatus()` 与 `mossChat()`；`AppModel.load()` 仅在 `moss/chat.jsonl` 变化或 Moss 页可见时刷新 Moss。
  - `HotKeyCenter.refreshTrust()` 授权通过后立即 `invalidate()` 2s `trustTimer`。
  - `Opener.runBlocking` 补 15s 超时保护防止串行队列死锁。
  - `EventFeed` 升级接入 `events --follow --json`（带断线指数退避重连），逐步替换 `MossPage` / `MossSettings` / `HostModeSetupSheet` 的高频定时轮询。

#### M6 · 零信任 `[restore]` 规则 + 协议优先 `ActivityState`（`T4.1`, `T4.2`）
- **`[restore]` 配置与沙箱探针（`T4.1`）**：
  - `config.toml` 新增 `[restore]`：`allowed_dirs`、`denied_dirs`、`bypass_policy`（`allow` | `strip` | `only_in_sandbox`，默认 `allow` 保持兼容）、`extra_keep_flags`、`drop_flags`。
  - 新增 `moss-core/src/sandbox.rs` 只读探测容器/沙箱标记（`/.dockerenv`、`/run/.containerenv`、`cgroup`、`CODESPACES`、`REMOTE_CONTAINERS`、`APP_SANDBOX_CONTAINER_ID`），暴露于 `doctor --json`。
  - 硬安全底线不可被用户 `extra_keep_flags` 绕过（永不放行 `--print`、`--continue`、`--resume`、`--session-id`、`--mcp-config`、`--system-prompt` 与 `SECRET_HINTS`）。
- **协议优先状态层（`T4.2`）**：
  - `moss-core/src/status.rs` 定义 `ActivityState { Idle, Working, Blocked(AttentionReason), Done, Failed }` 与 `StatusSource { Hook, Osc7501, Heuristic }`，优先级 `Hook > Osc7501 > Heuristic`（附带陈旧 Hook 降级规则：当更新的 `Osc7501` 或 `transcript::turn_open == Some(false)` 表明已结束时，降级陈旧 `Hook::Working`）。
  - 实现 RFC 风格 OSC 7501 解析器（校验 key/value 字符集、base64 `msg`/`title` 控制字符拒绝、长度上限）与 `ensure_columns` 增量列 `osc_state`、`osc_updated_at`。
  - `ls --json`、`moss inspect --json`、`wait --json` 增量输出 `activity: { state, reason?, source }`。

- **会话活跃子任务识别与大图标重叠角标（`T4.3`）**：
  - **数据探测（双引擎只读，零性能回归）**：
    - **Subagent**：AGY 直接汇总 `conversation_summaries.db` 中 `parent_id == slot.session_id && is_running()` 的活跃子会话数；Claude Code 结合 hook（`SubagentStart`/`SubagentStop`）与 transcript 活跃未闭合 `Agent`/`Task` 调用（并配对活进程校验防陈旧误报）。
    - **Cron / 定时循环**：通过隔离实测固化 Claude Code（`/loop`、`CronCreate`/`CronList` 内存/transcript 记录）与 AGY（`schedule` 定时/周期任务）的精确活跃态识别规则，自动过滤已取消或已达 `MaxIterations` 的任务。
    - **Background 后台进程**：结合 agent transcript 未完成后台任务信号与 `slot.pid` 子进程树探测（排除 agent 自带常驻辅助进程/LSP/MCP server 避免误报）。
  - **契约输出（增量兼容 schema 1）**：在 `ls --json` 与 `Snapshot.swift` 新增可选字段 `active_tasks: { background: u32, subagent: u32, cron: u32 }`（全 0 时可省略或置 0，旧客户端零破坏）。
  - **macOS 图标重叠角标设计（`Components.swift` `SessionRow.stateIcon`）**：
    - 在现有 `24×24` 状态大图标瓦片的**右下角（`.bottomTrailing`）**叠加一枚 `10×10`–`11×11` pt 迷你圆形角标（带 `1.5pt` 面板底色描边做视觉镂空，确保明暗主题下与大图标清晰分离、不显拥挤）。
    - 角标图标与多类共存优先级：**`subagent`（子代理图标） > `cron`（定时时钟图标） > `background`（后台任务图标）**；当同时存在多类或数量 > 1 时，主角标显示最高优先级图标，悬停 `.tip(...)` 展示完整中文/英文人话明细（如 `2 个子代理、1 个定时任务运行中` / `2 subagents, 1 scheduled task`，严守 `.sdd/design-voice.md` 无术语规范），并同步更新 `accessibilityLabel`。

#### M7 · 可插拔宿主复用器 `HostBackend`（`T5.1`, `T5.2`）
- **第一步（`T5.1`，零行为变更）**：消除全仓 9 处裸 `tmux` 调用，统一收口进 `moss-core/src/tmux.rs`；抽象 `moss-core/src/host.rs` `HostBackend` trait（`spawn` / `attach` / `send_text` / `send_key` / `capture` / `kill` / `list` / `locate_from_env` + 可选能力 `Capabilities { respawn_in_place, sync_name, osc_status }`），落地 `TmuxBackend`；SQLite 增量加列 `backend DEFAULT 'tmux'` 与 `host_handle TEXT`。
- **第二步（`T5.2`，实验性 `RexBackend`）**：实现 `RexBackend`（对接 `rex run` / `send` / `capture` / `kill` / `ls` / `events` / `attach`，并把 `rex events` 中的 `terminal.program_status_changed` 直喂 `StatusSource::Osc7501`）；守护进程 Moss 自身仍维持 tmux `-f /dev/null` 隔离；同步中英文档与整迭代安全/架构评审。

---

## 5. 已定调决策（2026-12-04 用户拍板，防翻案）

| 编号 | 决策项 | 已拍板结论 |
|---|---|---|
| **Q1** | 实施时机与分支策略 | **已定调 A**：等 `feature/005-agy-support` 完成实机收尾并合并 `main` 后，从干净 `main` 切 `feature/006-rex-ghostty-craft` 分阶段推进；**未获用户明示「开始」前不进入 S3/S4 实施** |
| **Q2** | `cc-moss-toolkit` 模板形态 | **已定调 A**：轻量自包含核心铁律与高频命令表（~35 行，零额外工具调用即可防误杀）+ 末尾指引完整契约跑 `cc-moss skill show` |
| **Q3** | P5 `T5.2` 实验性 `RexBackend` | **已定调 A**：`T5.1`（收敛裸 `tmux` + 抽 `HostBackend`）必做，`T5.2` 作为 P5 门控任务，待深度体验 Rex 后再拍板开启 |
| **Q4** | Rex Onboarding 权限拖拽体验 | **已定调纳入 P1（`T1.3`）**：在欢迎页、设置 › 权限页与主人模式准入弹窗提供「拖拽图标到系统设置」一键授权交互 |
