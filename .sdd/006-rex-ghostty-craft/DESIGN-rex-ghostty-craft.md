# DESIGN — 006-rex-ghostty-craft：吸收 Ghostty 与 Rex 最佳实践

> 状态：S3/S4 实施中（2026-12-09 用户已拍板 Q5=A / Q6=A / Q7=A，分支 `feature/006-rex-ghostty-craft`）
> 首次编写：`2026-12-04` · **最新重核：`2026-12-09`（对齐 `main @ 88bafa7`，`007-moss-kube-agent` 全量合入后）**
> 配套基线：`notes/current-state-baseline.md` · 锚点账本：`notes/code-anchors-verified.md`

---

## 1. 背景与定位边界

Superlogical **Rex**（`rex` 1.0.x，基于 `libghostty`）与 **Ghostty** 代表了当代终端基础设施与 macOS 原生工艺的高水准。二者与 `cc-moss` 的关系是**互补而非替代**：

- **Rex / Ghostty 解决基础设施层**：终端渲染、C/S 多路复用、跨机隧道与开放终端协议（OSC 7501 / OSC 7577）。
- **`cc-moss` 拥有 AI 业务语义层**：Claude Code / AGY 对话恢复、`/rename` 同步、API 渠道切换、Moss 管家/主人双模式数字人（分层记忆/知识库/通讯录/自演化技能/定时巡检）、Slack 远程审批、内嵌 Web 控制台与 24/7 Host Mode 托管。

本迭代不重复造终端渲染器，而是将 Ghostty 与 Rex 验证过的 **7 项高杠杆工程与交互实践**系统化吸收进 `cc-moss`，同时在 `007-moss-kube-agent` 已落地的底座上零冲突演进、零回归收口。

---

## 2. 假设清单（已于 2026-12-09 按 `main @ 88bafa7` 重核）

| 编号 | 假设 | 若不成立的影响 |
|---|---|---|
| **A1** | `Rex.app` 1.0.x 的 `CFBundleIdentifier` 保持为 `com.superlogical.rex`，其 `Rex.sdef` 提供的 `run command <text>` 与 `new session running <text>` 为稳定公开 AppleScript 契约（本机已安装 `/Applications/Rex.app` 与 `/opt/homebrew/bin/rex`，可实机核验） | 需在 `LaunchPlan.swift` 降级为 `rex run` CLI 路径 |
| **A2** | `cc-moss` 保持纯同步 Rust 栈（`rusqlite` + `libc` + `signal-hook`，零新增依赖），`events --follow` 与 `wait` 用操作系统原生 `kqueue`（macOS）/ `inotify`（Linux）监听 `registry.changed` | 若未来 daemon 迁移到异步运行时，可保留 `watch.rs` 同步接口供 CLI 零冷启动开销使用 |
| **A3** | `cc-moss` 所有新增 JSON 字段与 SQLite 列坚持**只增不破（additive）**，维持 `schema: 1`（CLI JSON）与 `SCHEMA_VERSION = 2`（SQLite `ensure_columns`），不破坏旧版 App / 脚本 / Web Console | 若需破坏性变更须升 schema 版本并写迁移 |
| **A4** | `tmux` 在本迭代全周期仍为默认宿主后端；`RexBackend`（P5 `T5.2`）作为显式 opt-in 实验后端，**配置段避开 `007` 已占用的 `[host]`，改用 `[multiplexer] backend = "tmux" \| "rex"`**（默认 `tmux`），且守护进程 Moss 自身与 `moss_worker` 仍保持独立 tmux `Socket::Isolated` 隔离 | 保证与 `007` Host Mode 配置零冲突、现有 tmux 用户零回归 |
| **A5** | macOS 端全部新增可见文案严格遵守 `.sdd/design-voice.md`（零 CLI/hook/SKILL.md/tmux/subagent/cron/PID/进程 术语，单行中文 ≤22 字、英文 ≤60 字符） | 需在 `T1.2`、`T1.3`、`T3.1`、`T4.3` 验收时跑 `design-voice` 逐行核查 |
| **A6** | 外部沙箱探测仅作只读环境识别与默认策略判断，不引入任何额外外部依赖或特权操作 | 无副作用，macOS/Linux 双平台可用 |

---

## 3. Capability Map（稳定模块划分，无环 DAG）

| Module ID | 职责 | 依赖 | 对应 Phase / Task |
|---|---|---|---|
| `rex-terminal-interop` | macOS 端原生接入 `Rex.app`（打开/新建标签页/独立会话/自动化权限） | — | P1 · `T1.1` |
| `activity-triage-and-skill-ui` | 修复 `needsYou` 分类 bug（含 `SessionState.isRunning` 与 `MossHostWorkspace` 防回归）+ 活动优先分诊区 + 欢迎页/设置页暴露 `cc-moss-toolkit` 技能状态与一键刷新 | — | P1 · `T1.2` |
| `drag-to-settings-permissions` | 借鉴 Rex Onboarding 交互：在欢迎页、权限设置页与主人模式弹窗提供「拖拽图标到系统设置」一键授权卡片，并统一 GUI/CLI 的 FDA 探测与目标解析口径 | — | P1 · `T1.3` |
| `event-stream-and-wait` | `kqueue/inotify` 零轮询监听底座、`events --follow --slot` NDJSON 流与 `cc-moss wait` 同步原语（兼为 Web Console SSE 提供事件唤醒） | — | P2 · `T2.1` |
| `zero-drift-skill-and-identity` | 独立 `cc-moss skill {setup,status,show,remove}`（`ToolkitSkillCommand`）真五态并统一回灌 `doctor`/Web Console + 双引擎 `CC_MOSS_SLOT_ID`/`CC_MOSS_SESSION_NAME` 注入 + `cc-moss whoami` | `event-stream-and-wait` | P2 · `T2.2` |
| `command-palette-and-hotkeys` | `KeyPanel` 面板根级键盘优先拦截（拆开 `⌘P`/`⌘⇧P`，覆盖 Host `MossHostWorkspace` 与 Web Console `⌘O`）+ 复用 `DropdownList` 打造可搜索 `⌘K` / 全局 `⌘⇧P` 动作面板 | `activity-triage-and-skill-ui` | P3 · `T3.1` |
| `zero-polling-macos-refresh` | （post-007 瘦身版）`readMoss()` 安全条件并行化、`HotKeyCenter` 授权停表、`Opener` 15s 超时、`EventFeed` 接 `events --follow`、`MossCard` 单飞去重与可见期轮询降噪 | `event-stream-and-wait` | P3 · `T3.2` |
| `zero-trust-restore-rules` | `[restore]` 目录白/黑名单、`bypass_policy`、`extra_keep_flags`/`drop_flags`、外部沙箱只读探针与 `host.rs` 开机恢复前置过滤 | — | P4 · `T4.1` |
| `protocol-status-osc7501` | 统一 `ActivityState` + 三级优先级（`Hook > OSC 7501 > Heuristic`）+ OSC 7501 解析器与增量落库（与 `007` `TurnPhase` 解耦） | `event-stream-and-wait` | P4 · `T4.2` |
| `session-active-tasks-badge` | 抽离并修复 `007` `proactive.rs` 子代理探针（补 `AgyConversationSummary.parent_id` 精确归属），补齐后台子进程（降噪）与会话级 cron，经 `ls --json` `active_tasks` 在 `SessionRow.stateIcon` 右下角叠加镂空小角标 | `activity-triage-and-skill-ui` | P4 · `T4.3` |
| `pluggable-host-backend` | 收敛全仓 12+4 处裸 `tmux` 调用（含 `Socket::Isolated` 隔离服）→ 抽出 `HostBackend` trait（`TmuxBackend` 零变更迁移）→ 实验性 `RexBackend`（`[multiplexer]`）与全量收口 | `protocol-status-osc7501`, `zero-drift-skill-and-identity` | P5 · `T5.1`, `T5.2` |

---

## 4. 核心架构设计

### 4.1 架构总览（数据流与分层）

```text
┌─────────────────────────────────────────────────────────────────────────┐
│               macOS Native App (CCMoss / MossKit) & Web Console         │
│  [Triage: Needs You > Working > Waiting > Interrupted]  [Task Badges]   │
│  [KeyPanel ⌘K / ⌘⇧P / ⌘O]  [Rex.app]  [Drag-to-Settings]  [Skills UI]   │
└───────────────────────────────┬──────────────────────┬──────────────────┘
                                │ events --follow      │ AppleScript / CLI
                                │ (NDJSON, zero-poll)  ▼
┌───────────────────────────────▼─────────────────────────────────────────┐
│                         cc-moss CLI & Daemon                            │
│  wait · events --follow · skill {setup,status,show,remove} · whoami     │
│  end · new · restore ([restore] + BootRecovery filter) · web SSE watch  │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │
┌───────────────────────────────▼─────────────────────────────────────────┐
│                             moss-core                                   │
│  ┌──────────────┐  ┌─────────────────────────┐  ┌────────────────────┐ │
│  │ watch.rs     │  │ status.rs / active_tasks│  │ host.rs / tmux.rs  │ │
│  │ kqueue /     │  │ Hook > OSC 7501 > Heur. │  │ HostBackend trait  │ │
│  │ inotify      │  │ subagent / cron / bg    │  │ ├── TmuxBackend    │ │
│  └──────────────┘  └─────────────────────────┘  │ └── RexBackend(exp)│ │
│                                                 │ + Socket::Isolated │ │
│                                                 └────────────────────┘ │
└─────────────────────────────────────────────────────────────────────────┘
```

### 4.2 模块要点设计（含 `2026-12-09` post-007 修正与防回归约束）

#### M1 · `Rex.app` 原生终端集成（`T1.1`）
- `MossKit/Terminal.swift` 新增 `case rex`，`bundleID = "com.superlogical.rex"`，`displayName = "Rex"`，`supportsTabs = true`。
- `MossKit/LaunchPlan.swift`：
  - `.tab`：`tell application id "com.superlogical.rex"` 执行 `activate` + `run command <shellLine>`（复用当前活动会话并新开标签页，无会话时自动新建）。
  - `.window`：执行 `activate` + `new session running <shellLine>`（新建独立 Rex 会话）。
- `Permissions.swift` 纳入 Automation 权限检查，`SettingsView.swift` 搜索关键词补充 `"rex"`。

#### M2 · 活动优先分诊 + 助手技能 UI（`T1.2`）
- **修复状态分类缺陷 + `isRunning` 防回归**：
  - 在 `MossKit/SessionState.swift` 新增 `.needsYou`（优先级高于 `.working`：`needsYou > working > waiting > interrupted`），同步修复 `MossKit/Adopt.swift:21-22` 同源顺序缺陷。
  - **关键防回归**：给 `SessionState` 增加 `public var isRunning: Bool`（覆盖 `.needsYou | .working | .waiting`），并全量更新 `CCMoss/MossHostWorkspace.swift:22,30`、`MossKit/Message.swift:14`、`NewSession.swift:79`、`StartupCheck.swift:18`、`MossSessionCard.swift:87-90`、`MossSessionCards.swift:392-429`、`IconState.swift:25-37,55-62`、`Suggestion.swift:96`、`Theme.swift:47-54,126-133`、`Components.swift:20-27,134,391-419`、`PetController.swift:400-401`，确保 Host 模式仪表盘 `liveSessions` 与 `waitingCount` 零回归。
- **活动优先分诊区**：`StateFilterBar` 调整为 `全部 / 需要你 / 在忙 / 等你回话 / 已中断`；`SessionList` 在 `Pinned` 之后、`Projects` 之前自动浮出「需要你」分诊区（仅存在 `needsYou` 会话时出现，按 `permission > question > input` 排序），直白文案：`等你同意` / `有个问题` / `等你回话`。
- **助手技能 UI**：将 `"skills"` 加入 `InstallPlan.shown` 与 `WelcomeView.parts`（中文 `让助手会自己管会话` / 英文 `Let assistants manage sessions`）；在 `SettingsView` 新增 `助手内置技能` / `Assistant skills` 行（说明：`让助手知道怎么开、看和结束会话。` 16 字 ≤22），需更新时一键「更新」调用 `cc-moss setup --skills-only --yes`；用户自定义版本诚实展示「已保留你的版本」。

#### M2b · 拖拽图标到系统设置完成授权（`T1.3`）
- **交互借鉴（Rex Onboarding）**：仅针对系统设置支持拖入 `public.file-url` 的两类权限——**辅助功能**与**完全磁盘访问权限**——提供可复用 `DraggablePermissionTargetView`（展示高分辨率图标 + 拖拽手柄 + 悬停高亮，`.onDrag { NSItemProvider(object: resolvedURL as NSURL) }`），同时保留一键「打开系统设置」按钮兜底。**文件与文件夹（`Files & Folders`）**与**自动化（`Automation`）**继续保留系统弹窗/开关按钮，不做无效拖拽入口。
- **关键口径统一（post-007 修正）**：
  - **辅助功能（全局快捷键）**：目标为 `Bundle.main.bundleURL`（`cc-moss.app`）。
  - **完全磁盘访问（主人模式守护进程）**：解析真实 LaunchAgent / CLI 规范路径（`resolvingSymlinksInPath()`，若内置进 App Bundle 则自动归一）；**同时统一 `PermissionsSettings`、`WelcomeView` 与 `HostModeSetupSheet` 的 FDA 探测口径**——优先读取 CLI `host check --json` 的 `full_disk_access`（校验守护进程实际权限），仅在 CLI 缺失或旧版无此项时降级到 `FullDiskAccess.statusAsync()`，避免「拖完 CLI 图标后 `HostModeSetupSheet` 变绿但设置/欢迎页仍红」的撕裂体验。
- **落点**：统一接入 `WelcomeView.swift`、`PermissionsSettings.swift` 与 `HostModeSetupSheet.swift`，文案严守 `.sdd/design-voice.md`。

#### M3 · 零轮询 `events --follow` 与 `cc-moss wait`（`T2.1`）
- **`moss-core/src/watch.rs`**：基于 `libc::kqueue`（macOS `EVFILT_VNODE`）与 `libc::inotify`（Linux）零新增依赖实现单文件/多路径监听（文件未创建时监听父目录），附带 1s 超时滴答兜底静默退出与 `SIGINT`/`SIGTERM`，降级 200ms `stat`。
- **防自触发与 007 护栏保留**：`events --follow` 与 `wait` 一律使用 `Registry::open_read_only()`（`stamp: None`），并完整保留 `cmd/events.rs:15-17` 的 007 worker/subtask 拒访护栏。
- **Web Console SSE 协同**：让 `cmd/web/api_switches_sse.rs:429-486` 接入 `watch.rs` 监听 `registry.changed` 与状态目录，保留 2s 语义指纹兜底，消除 2s 固定延迟。
- **`cc-moss events --follow [--since SEQ] [--slot <target>] [--json]`**：非 `--follow` 保持现有 JSON 对象兼容；`--follow --json` 逐行输出 NDJSON 并立即 `flush()`。
- **`cc-moss wait <target> [--until idle|stopped|attention|any] [--timeout Ns] [--json]`**：先检后等防竞态、`--until idle` 结合 `provider::in_turn` 与 `attention.is_none()`、命中退出 `0`、超时退出 `124`。

#### M4 · 零漂移 `cc-moss skill` + 双引擎环境变量注入 + `cc-moss whoami`（`T2.2`）
- **命名与真相源统一（post-007 修正）**：
  - `main.rs:992` 已为 `007` 的 `cc-moss moss skill`（Owner `skills-user/` 自演化）占用 `enum SkillCommand`；顶层 `Command::Skill` 使用独立枚举名 `ToolkitSkillCommand`，并在 `--help` 与 `help_zh.rs` 清晰说明二者边界。
  - 在 `cmd/skills.rs` 实现按目标（`claude` / `agy`）拆分的真五态结构：`current | outdated | missing | foreign | unsupported`（含 `agent`、`path`、`installed_version`、`expected_version`），同时回写 `cmd/doctor.rs:349-400` 与 `cmd/web/api_audit_skills.rs:734,776-783`（修复 Web 端缺失项不入表与折叠失真），让 CLI、Web Console 与 macOS 共用同一份真相源。
  - `show` 输出当前二进制内嵌完整操作手册；托管模板升级为轻量自包含核心铁律（~35 行）+ 末尾引导 `cc-moss skill show`；保留 `setup --skills-only` 兼容。
- **双引擎环境变量注入**：`new.rs`、`restore.rs`、`restart.rs` 对 Claude 与 AGY 统一注入 `CC_MOSS_SLOT_ID`、`CC_MOSS_SESSION_NAME`、`CC_MOSS_SESSION_ID`；`registry.rs` 仅在 `CC_MOSS_SESSION_ID == event.session_id` 且槽位尚未存在时采纳 `hint_slot_id`，防子 shell/subagent 继承劫持；同步更新 `tests/common/mod.rs:16-30` 环境变量擦除清单。
- **`cc-moss whoami [--json]`**：按 `CC_MOSS_SLOT_ID`（校验 pane 或祖先 PID）→ `tmux::locate` → 祖先 PID 链三级定位，输出结构化 JSON。

#### M5 · macOS 全局命令面板 + 零冗余轮询（`T3.1`, `T3.2`）
- **全局命令面板（`T3.1`）**：
  - 在 `KeyPanel`（`StatusItem.swift:59-75`）或面板根级 `.keyDown` monitor（带 `!imeComposing()` 护栏）统一拦截 `⌘K`、`⌘⇧P`、`⌘N`、`⌘R`、`⌘,`、`⌘O`，并给 `QueueViews.swift:47` 设置按钮补齐真实 `⌘,` 绑定。
  - **修复冲突**：显式拆分 `PanelView.swift:1008` 的 `⌘P`（置顶，`!shift`）与 `⌘⇧P`（全局命令面板，`shift`）。
  - **覆盖 Host 模式与新动作**：在 `.sessions`、`ReplyLineView`、`.queue`、`.moss`（Steward + **Host `MossHostWorkspace`**）全域可用；`CommandRegistry` 复用 `DropdownList` 毛玻璃样式并吸收 post-007 动作（打开控制台 `⌘O`、Host 模式下「在终端打开 Moss」、跳到下一个「需要你」、新建、全部找回、结束并归档、切换助手、同步助手技能、打开设置）。
- **零阻塞与降扇出（`T3.2`，post-007 瘦身版）**：
  - *已在 `main @ 8843312` 完成（不再重复）*：隐藏面板休眠、三通道 FSEvents、`MossReadPolicy` 懒加载、Host 跳过 `mossChat`、`AppModel.load()` 并行 `asks+moss`、TCC 异步化。
  - *本任务精准收尾 5 项*：
    1. **`MossModel.readMoss()` 安全条件并行化**：仅当 `shouldFetchStatus && prePlan.chat`（已知 Steward 稳态）时用 `async let` 并行拉 `mossStatus()` + `mossChat()`（若最新状态已切 Host 则静默丢弃 `chatResult`）；当 `prePlan.chat == false`（Host 态）时仅拉 `mossStatus()`，仅在最新 `postPlan.chat` 由 `false` 翻 `true`（`host -> steward` 跃迁）时同 tick 补拉 `mossChat()`。
    2. **`HotKeyCenter.swift`**：`allowed == true` 后立即 `invalidate()` 2s `trustTimer`（改在激活/打开权限页按需复核），并把 `forgetStaleAccessibility()`（`89-103`）同步 `tccutil` 移出主线程。
    3. **`Opener.swift`**：给 `cc-moss.opener` 串行队列 `runBlocking` 补 15s 超时强杀兜底。
    4. **`EventFeed.swift`**：升级接入 `cc-moss events --follow --json`（指数退避重连 + 旧 CLI 降级）。
    5. **设置页与可见期去重**：将 `MossSettings.swift` `MossCard` 重复的 `client.mossStatus()` 收口到 `model.refreshMossStatus()` 单飞通道；收紧 `MossPage`（接事件流后空闲降频）、`HostModeSetupSheet`（解耦 FDA 与 `hostCheck` 频率）、`SlackSettingsView`（失焦暂停 10s 轮询）。

#### M6 · 零信任 `[restore]` 规则 + 协议优先 `ActivityState` + 活跃子任务角标（`T4.1`, `T4.2`, `T4.3`）
- **`[restore]` 配置与沙箱探针（`T4.1`）**：
  - `config.toml` 新增 `[restore]`：`allowed_dirs`、`denied_dirs`、`bypass_policy`（`allow` | `strip` | `only_in_sandbox`，默认 `allow` 保持兼容）、`extra_keep_flags`、`drop_flags`。
  - 新增 `moss-core/src/sandbox.rs` 只读探测容器/沙箱标记并暴露于 `doctor --json`。
  - 安全底线不可被 `extra_keep_flags` 绕过；除覆盖 `restore --dry-run`/`--yes` 外，同步在 `cmd/host.rs:1258-1293`（`select_boot_restore_slots`）前置过滤被拒目录，避免白白占满 `auto_restore_limit` 名额。
- **协议优先状态层（`T4.2`）**：
  - `moss-core/src/status.rs` 定义 `ActivityState { Idle, Working, Blocked(AttentionReason), Done, Failed }` 与 `StatusSource { Hook, Osc7501, Heuristic }`，优先级 `Hook > Osc7501 > Heuristic`（带陈旧 `Hook::Working` 降级机制）。
  - 与 `007` 的 `TurnPhase`（`progress.rs:53-66`）保持解耦，`Heuristic` 层可按需复用 `transcript::latest_activity`。
  - 严格 OSC 7501 解析器 + `ensure_columns` 增量列 `osc_state`/`osc_updated_at`；`ls --json`、`moss inspect --json`、`wait --json` 增量输出 `activity`。
- **会话活跃子任务识别与大图标重叠角标（`T4.3`，post-007 复用+修虫版）**：
  - **先修后抽再扩**：把 `007` `cmd/proactive.rs:695-791` 的双引擎 subagent 探针抽至 `moss-core/src/active_tasks.rs` 统一服务 `proactive.rs` 与 `reconcile`/`ls --json`，并同步修复两处误报隐患：① `agent/agy.rs:231-246,569-585` 保留 `pub parent_id: Option<String>`，改按 `parent_id == slot.session_id` 精确归属（修同目录多 AGY 会话误归）；② 去掉 `proactive.rs:734` 在已知 `session_id` 时的宽泛 `parent/subagents` 目录扫描。
  - **三类计数**：输出 `active_tasks: { background: u32, subagent: u32, cron: u32 }`（增量兼容 schema 1），补齐后台子进程树探测（严格排除 LSP/MCP 等常驻辅助进程）与会话级定时循环探测（Claude `/loop` & `CronCreate`，AGY `schedule`；区分于 Moss 全局 `cron/jobs.json`）。
  - **macOS 角标（`Components.swift:391-419`）**：在 `24×24` `SessionRow.stateIcon` 右下角（`.bottomTrailing`）叠加 `10×10`–`11×11` pt 镂空描边圆角标（`48pt` 行内上下 `12pt`/右 `10pt` 余量，零裁切；优先级 `subagent > cron > background`）。文案严格遵守 `.sdd/design-voice.md`（禁用 `subagent`/`cron`/`PID`/`进程`，使用中文「子任务 / 定时任务 / 后台任务」、英文 `sub-task / scheduled task / background task`）。

#### M7 · 可插拔宿主复用器 `HostBackend`（`T5.1`, `T5.2`）
- **第一步（`T5.1`，零行为变更）**：给 `moss-core/src/tmux.rs` 补 `Socket::Isolated`（`-L <name> -f /dev/null`）与全部类型化方法，先将全仓 **12 处裸 `tmux` 调用 + 4 处 `.runner().run()` 逃逸口**全量收口（Moss 隔离服与 `moss_worker.rs` 继续走 `Tmux` `Socket::Isolated`，不强塞进用户会话 `HostBackend`）；再抽 `moss-core/src/host.rs` `HostBackend` trait 与 `TmuxBackend` 实现；SQLite 增量加列 `backend DEFAULT 'tmux'` 与 `host_handle TEXT`。
- **第二步（`T5.2`，实验性 `RexBackend`，P5 门控）**：实现 `RexBackend`（对接 `rex run/send/capture/kill/ls/events/attach`，`terminal.program_status_changed` 直喂 `StatusSource::Osc7501`）；配置节改用 **`[multiplexer] backend = "tmux" | "rex"`**（避开 `007` 的 `[host]`）；同步中英文档与整迭代安全/架构重型评审（R1）。

---

## 5. 决策台账

### 已定调决策（2026-12-04 拍板，防翻案）

| 编号 | 决策项 | 已拍板结论 |
|---|---|---|
| **Q1** | 实施时机与分支策略 | **已定调 A**：从干净 `main` 切 `feature/006-rex-ghostty-craft` 分阶段推进（`005` 与 `007` 均已合入 `main @ 88bafa7`）；**未获用户明示「开始」前不进入 S3/S4 实施** |
| **Q2** | `cc-moss-toolkit` 模板形态 | **已定调 A**：轻量自包含核心铁律与高频命令表（~35 行）+ 末尾指引完整契约跑 `cc-moss skill show` |
| **Q3** | P5 `T5.2` 实验性 `RexBackend` | **已定调 A**：`T5.1` 必做，`T5.2` 保留在 `T5.1` 完成后的门控确认点 |
| **Q4** | Rex Onboarding 权限拖拽体验 | **已定调纳入 P1（`T1.3`）**：欢迎页、权限设置页与主人模式准入弹窗提供拖拽图标一键授权 |

### 已定调决策（2026-12-09 重核拍板，防翻案）

| 编号 | 决策项 | 已拍板结论 |
|---|---|---|
| **Q5** | `T5.2` 多路复用器配置节名（避开 `007` `[host]`） | **已定调 A**：`[multiplexer] backend = "tmux" \| "rex"`（默认 `tmux`） |
| **Q6** | `T1.3` 完全磁盘访问探测与拖拽口径统一 | **已定调 A**：三处（`WelcomeView` / `PermissionsSettings` / `HostModeSetupSheet`）统一以守护进程 CLI FDA（`host check --json`）为准，拖拽指向规范 CLI 路径（仅 CLI 缺失/旧版时降级 GUI 探测） |
| **Q7** | 开工范围与 Wave 1 节奏 | **已定调 A**：按重核后的 5 Phase × 12 Task 立即切 `feature/006-rex-ghostty-craft` 并以 agent-team 推进 Wave 1（`T1.1` + `T1.2` + `T1.3` + `T2.1` + `T4.1`），`T5.2` 保留在 `T5.1` 完成后的门控确认点 |
