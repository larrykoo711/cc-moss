# PLAN — 006-rex-ghostty-craft：吸收 Ghostty 与 Rex 最佳实践（5 Phase × 12 Task）

## 配套文档

| 文档 | 用途 |
|---|---|
| `DESIGN-rex-ghostty-craft.md` ⭐ | 权威设计（A1–A6、Capability Map C1–C7、架构数据流与开放问题 Q1–Q3） |
| `notes/current-state-baseline.md` ⭐ | Rust 与 macOS 双端三档现状基线盘点（✅ / ⚠️ / ❌） |
| `notes/code-anchors-verified.md` ⭐ | 精确代码锚点账本（核实日期 2026-12-04） |
| `CLAUDE.md` | 冷启动档案导航中枢 |

## 铁律

- **规划先行，未获用户明示「开始」前不进入 S3/S4 实施**；每个任务实施前先写 spec 入 `tasks/draft/` 并通过 `sdd-gate.sh`（G3）再移入 `todo/`
- 实施分支落 `feature/006-rex-ghostty-craft`，每个模块完成即 pathspec commit，S6 无损 squash 合入 `main`
- 合入候选 L2 绿：`cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test --all`；macOS 改动必跑 `apps/macos/scripts/swift.sh test`
- 隔离环境红线：所有 CLI 集成测试一律通过 `crates/cc-moss/tests/common/mod.rs::bin()` 沙箱运行（隔离 `HOME`、`CC_MOSS_SYSTEM_APPLICATIONS`、`launchctl`、Keychain 与独立 tmux socket），严禁触碰真实 `/Applications`、`~/.claude`、`~/.gemini` 或运行中的用户会话
- 公开仓红线：提交前必跑私有词表扫描，正文不出现任何主机名、内网 IP、个人账号、私有仓名与凭据
- macOS 可见文案严格遵循 `.sdd/design-voice.md`；宿主事实见 `.sdd/config.md`

## 总览（按用户价值纵切分 Phase）

| Phase | 主题 | Task | 仓 | 价值 |
|---|---|---|---|---|
| **P1** | MVP：Rex.app 终端接入、`needsYou` 分诊、技能 UI 与拖拽授权 | T1.1–T1.3 | cc-moss | `cc-moss` 原生在 `Rex.app` 打开会话；修复阻塞会话错归「在忙」并置顶「需要你」分诊区；欢迎页/设置页可见助手技能并支持拖拽图标到系统设置一键授权 |
| **P2** | Agent 编排闭环：`events --follow`、`wait`、零漂移 `skill` 与 `whoami` | T2.1–T2.2 | cc-moss | Leader Agent 获得零轮询事件流与 `wait` 同步原语；独立 `cc-moss skill` 五态体检与自解释 `show`；双引擎注入 `CC_MOSS_SLOT_ID` 与 `whoami` 自省 |
| **P3** | Ghostty/Rex 级 macOS 原生工艺：全局命令面板与零冗余轮询 | T3.1–T3.2 | cc-moss | 跨页生效的键盘优先快捷键与可搜索 `⌘K`/`⌘⇧P` 动作面板；并行刷新 + 停冗余定时器 + 超时兜底 + 接入事件流 |
| **P4** | 零信任恢复护栏 + 协议优先状态层（OSC 7501）+ 活跃子任务角标 | T4.1–T4.3 | cc-moss | `[restore]` 目录策略/参数白名单/外部沙箱探测；统一 `ActivityState` 与 OSC 7501 分层；识别会话内后台进程/subagent/cron 并在大图标叠加小角标直观提示 |
| **P5** | 可插拔宿主复用器（`HostBackend`：`tmux` \| `rex`）与收口 | T5.1–T5.2 | cc-moss | 收口全仓裸 `tmux` 调用并抽离 `HostBackend` trait（零回归）；按需交付实验性 `RexBackend`、中英文档同步与重型评审 |

## 依赖图

```text
P1 (MVP)   T1.1 macOS 接入 Rex.app 终端            T1.2 needsYou 分诊修复 + 技能 UI
                                                            │
                                                            ▼
P3                                                 T3.1 全局键盘优先与命令面板 (⌘K / ⌘⇧P)

P2         T2.1 watch.rs + events --follow + wait ──┬──► T2.2 skill 子命令 + env 注入 + whoami
                    │                               │                 │
                    ├───────────────────────────────┼──► T3.2 消除冗余轮询与零阻塞加固
                    │                               │
                    ▼                               │
P4         T4.2 协议优先状态层 (OSC 7501) ◄─────────┘    T4.1 零信任 [restore] 规则与沙箱探测
                    │                                                 │
                    └───────────────────────┬─────────────────────────┘
                                            ▼
P5                                 T5.1 收敛裸 tmux + HostBackend trait (TmuxBackend)
                                            │
                                            ▼
                                   T5.2 实验性 RexBackend + 文档同步与重型评审 (R1)
```

- **关键路径**：`T2.1 → T4.2 → T5.1 → T5.2`
- **并行窗口**：
  - **Wave 1（立即并行）**：`T1.1`、`T1.2`、`T2.1`、`T4.1` 彼此零冲突，可按 agent-team 最多 3–4 路并行推进；
  - **Wave 2**：`T1.2` 绿后启动 `T3.1`；`T2.1` 绿后并行启动 `T2.2`、`T3.2`、`T4.2`；
  - **Wave 3**：`T2.2` + `T4.1` + `T4.2` 汇合后推进 `T5.1` → `T5.2` 收口。

## 任务

**T1.1 macOS 接入 Rex.app 终端与自动化权限**【cc-moss】：在 `MossKit/Terminal.swift` 新增 `Terminal.rex`（`com.superlogical.rex`，支持 tabs）；在 `MossKit/LaunchPlan.swift` 实现 `.rex` 的 AppleScript 启动方案（`.tab` 走 `Rex.sdef` `run command`，`.window` 走 `new session running`）；在 `MossKit/Permissions.swift` 纳入 Automation 权限检查，并在 `SettingsView.swift` 补充 `"rex"` 搜索关键词；补齐 `TerminalTests`、`LaunchPlanTests`、`PermissionsTests` 单测。验收：`apps/macos/scripts/swift.sh test` 全绿，真实本机安装 `Rex.app` 后在设置 › 通用可选中 Rex 并一键打开会话。

- 文件：`apps/macos/Sources/MossKit/{Terminal,LaunchPlan,Permissions}.swift`、`apps/macos/Sources/CCMoss/SettingsView.swift`、`apps/macos/Tests/MossKitTests/{Terminal,LaunchPlan,Permissions}Tests.swift`
- 依赖：—
- commit：`feat(macos): support Rex.app terminal for opening sessions`

**T1.2 修复 `needsYou` 状态错归 + 活动优先分诊 + 助手技能 UI 暴露**【cc-moss】：修复 `MossKit/SessionState.swift` 中 `busy=true && attention!=nil` 被错算为 `.working` 的缺陷，统一按 `needsYou > working > waiting > interrupted` 分类；升级 `Filter.swift`、`SessionList.swift`、`Components.swift` 在面板顶栏与列表顶部增加自动浮出的「需要你」分诊区并区分 `等你同意` / `有个问题` / `等你回话` 直白提示；将 `"skills"` 纳入 `InstallPlan.shown` 与 `WelcomeView.parts`，并在 `SettingsView.swift` 新增「助手内置技能」状态行与一键「更新」按钮（调用 `cc-moss setup --skills-only --yes`，遵循 `.sdd/design-voice.md` 字符上限与零术语规范）。验收：`swift.sh test` 全绿，补齐 `busy+permission` 分类、`Needs You` 分组排序及 `InstallPlan` 含 `skills` 单测，中英明暗离屏渲染验收通过。

- 文件：`apps/macos/Sources/MossKit/{SessionState,Filter,Grouping,SessionList,InstallPlan}.swift`、`apps/macos/Sources/CCMoss/{Components,WelcomeView,SettingsView,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/*`
- 依赖：—
- commit：`feat(macos): fix needs-you triage ordering and surface assistant skills status`

**T1.3 拖拽图标到系统设置完成授权（Drag-to-Settings Onboarding）**【cc-moss】：借鉴 Rex Onboarding 体验，新增可复用 `DraggablePermissionTargetView` 组件（展示 App / 二进制图标并通过 `.onDrag { NSItemProvider(object: url as NSURL) }` 导出标准 `public.file-url`）；在 `MossKit` 提供纯函数 `PermissionDragTarget.resolve(for:bundleURL:cliPath:)` 精确区分辅助功能目标（`cc-moss.app`）与完全磁盘访问目标（守护进程实际运行的规范 CLI 路径，若 CLI 内置进 App Bundle 则自动归一）；统一接入 `WelcomeView.swift`、`PermissionsSettings.swift` 与 `HostModeSetupSheet.swift`，保留一键打开系统设置按钮兜底并严守 `.sdd/design-voice.md` 文案规范。验收：`swift.sh test` 全绿，覆盖 `PermissionDragTarget` 路径解析单测（App bundle / symlink 解析 / 缺失降级），中英明暗离屏渲染验收且真机实测拖入「系统设置 › 完全磁盘访问 / 辅助功能」一次生效。

- 文件：`apps/macos/Sources/MossKit/PermissionDragTarget.swift`、`apps/macos/Sources/CCMoss/{DraggablePermissionTargetView,WelcomeView,PermissionsSettings,HostModeSetupSheet,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/PermissionDragTargetTests.swift`
- 依赖：—
- commit：`feat(macos): add drag-to-settings icon onboarding for macOS permissions`

**T2.1 零轮询事件监控底座 + `events --follow` 流式订阅 + `cc-moss wait`**【cc-moss】：在 `moss-core/src/watch.rs` 基于 `libc::kqueue`（macOS）/ `libc::inotify`（Linux）实现零新增依赖的 `registry.changed` 监听（附 1s 兜底滴答与信号退出，降级 200ms `stat`）；扩展 `cmd/events.rs` 与 `registry.rs` 支持 `--follow`（NDJSON 实时流，强制 `Registry::open_read_only()` 防自触发）与 `--slot <target>`；新增 `cmd/wait.rs` 实现 `cc-moss wait <target> --until idle|stopped|attention|any --timeout Ns --json`（先检后等防竞态、组合 `provider::in_turn` 判 idle、超时返回 124）；同步 `help_zh.rs` 与集成测试。验收：`cargo test` 覆盖 `events --follow` 实时输出、`--slot` 过滤、`wait` 即时命中/状态跃迁命中/超时退出码 124 及只读不触碰 `registry.changed`，L2 全绿。

- 文件：`crates/moss-core/src/{watch,registry,lib}.rs`、`crates/cc-moss/src/{main,help_zh}.rs`、`crates/cc-moss/src/cmd/{mod,events,wait}.rs`、`crates/cc-moss/tests/wait_events_cli.rs`
- 依赖：—
- commit：`feat(cli): add kqueue/inotify watcher, streaming events --follow and wait command`

**T2.2 零漂移 `cc-moss skill` 子命令 + 双引擎环境变量注入 + `cc-moss whoami`**【cc-moss】：将 `cmd/skills.rs` 升格为独立 `cc-moss skill {setup,status,show,remove}` 子命令（保留 `setup --skills-only` 兼容），`status --json` 输出精确五态（`current|outdated|missing|foreign|unsupported`），升级 `cc-moss-toolkit` 模板为精简核心铁律 + `cc-moss skill show` 自解释模式；在 `new.rs`/`restore.rs`/`restart.rs` 为 Claude 与 AGY 统一注入 `CC_MOSS_SLOT_ID`、`CC_MOSS_SESSION_NAME`、`CC_MOSS_SESSION_ID`，并在 `registry.rs` 对 `hint_slot_id` 施加强绑定校验防子进程继承劫持；新增 `cmd/whoami.rs`（`env → pane → pid` 三级定位，输出 JSON）；同步 `tests/common/mod.rs` 环境变量擦除清单。验收：单测与隔离 e2e 覆盖 `skill` 四子命令与五态 JSON、双引擎 env 注入与防子 shell 劫持、`whoami` 托管/非托管双路径，L2 全绿。

- 文件：`crates/moss-core/src/{event,registry}.rs`、`crates/cc-moss/src/{main,help_zh}.rs`、`crates/cc-moss/src/cmd/{mod,skills,whoami,new,restore,restart,hook,doctor}.rs`、`crates/cc-moss/templates/skills/cc-moss-toolkit/SKILL.md`、`crates/cc-moss/tests/{common/mod,skills_cli,whoami_cli}.rs`
- 依赖：T2.1
- commit：`feat(cli): add skill subcommands, dual-agent slot env injection and whoami`

**T3.1 全局键盘优先与统一动作命令面板（`⌘K` / `⌘⇧P`）**【cc-moss】：将面板级快捷键（`⌘K`、`⌘⇧P`、`⌘N`、`⌘R`、`⌘,`）上移至 `KeyPanel` / 面板根视图，确保在 `QueuePage`、`ReplyLineView`、`MossPage` 全域可用；新增轻量 `CommandRegistry` 复用现有 `DropdownList` 毛玻璃浮层：升级 `⌘K` 支持顶部过滤当前会话动作，新增 `⌘⇧P` 聚合全局动作（跳到任意会话、跳到下一个「需要你」、新建会话、全部找回、安全结束并归档、切换默认助手、同步助手技能、打开设置）；全部动作标签遵守 `.sdd/design-voice.md` 纯动词规范。验收：`swift.sh test` 全绿，覆盖 `CommandRegistry` 搜索排序与无术语检查，离屏渲染 + 键盘探针验证 `QueuePage` 下触发 `⌘⇧P` 生效。

- 文件：`apps/macos/Sources/MossKit/CommandRegistry.swift`、`apps/macos/Sources/CCMoss/{PanelView,Components,QueueViews,CCMossApp,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/CommandRegistryTests.swift`
- 依赖：T1.2
- commit：`feat(macos): add searchable command palette and panel-wide keyboard shortcuts`

**T3.2 消除冗余轮询与零阻塞加固**【cc-moss】：将 `MossModel.readMoss()` 的 `mossStatus()` 与 `mossChat()` 改为 `async let` 并行；`AppModel.load()` 仅在 `moss/chat.jsonl` 变更或 Moss 页可见时刷新 Moss；`HotKeyCenter.refreshTrust()` 拿到 `allowed == true` 后立即停掉 2s `trustTimer`；为 `Opener.runBlocking` 增加 15s 子进程超时兜底；升级 `EventFeed` 接入 `cc-moss events --follow --json`（断线指数退避重连），消减 `MossPage` / `MossSettings` / `HostModeSetupSheet` 冗余定时器并让 `MossSettings` 共享 `AppModel.mossDesk`。验收：`swift.sh test` 全绿，单测覆盖 `HotKeyCenter` 授权后停表、`Opener` 超时终止与 `EventFeed` NDJSON 解析/重连，实测面板空闲状态下零周期性 CLI 子进程扇出。

- 文件：`apps/macos/Sources/CCMoss/{AppModel,MossModel,EventFeed,Opener,HotKeyCenter,MossPage,MossSettings,HostModeSetupSheet}.swift`、`apps/macos/Tests/*`
- 依赖：T2.1
- commit：`perf(macos): parallelize moss refresh, stream events and remove redundant polling`

**T4.1 零信任 `[restore]` 恢复规则与外部沙箱探测**【cc-moss】：在 `moss-core/src/config.rs` 新增 `[restore]` 配置节（`allowed_dirs`、`denied_dirs`、`bypass_policy = allow|strip|only_in_sandbox`、`extra_keep_flags`、`drop_flags`）并接入 `config get/set`；新增 `moss-core/src/sandbox.rs` 只读探测外部容器/沙箱标记并暴露于 `doctor --json`；在 `working_directory.rs`、`launch_args.rs` 与 `cmd/restore.rs` 统一强制执行目录策略与参数过滤（确保 `extra_keep_flags` 不可突破安全底线与 `SECRET_HINTS`），覆盖 `restore --dry-run`、`restore --yes` 与 `host.auto_restore_on_boot`。验收：安全单测与变异测试覆盖目录逃逸拒绝、`only_in_sandbox` 在宿主机剥离 bypass、禁止 `extra_keep_flags` 放行 `--print`/`--mcp-config`/`SECRET_HINTS`，L2 全绿。

- 文件：`crates/moss-core/src/{config,sandbox,working_directory,launch_args,restore,lib}.rs`、`crates/cc-moss/src/cmd/{restore,doctor}.rs`、`crates/cc-moss/tests/restore_rules_cli.rs`
- 依赖：—
- commit：`feat(restore): add zero-trust restore policy rules and external sandbox detection`

**T4.2 协议优先状态分层（`Hook > OSC 7501 > Heuristic`）与统一 `ActivityState`**【cc-moss】：新增 `moss-core/src/status.rs` 定义 `ActivityState`（`idle|working|blocked(reason)|done|failed`）、`StatusSource`（`hook|osc7501|heuristic`）、OSC 7501 严格解析器（含字符集/base64 控制字符/长度校验）与纯函数状态裁决器（含陈旧 `Hook::Working` 降级机制）；通过 `registry.rs::ensure_columns` 增量新增 `osc_state`、`osc_updated_at` 列与 `apply_osc_status()` 接口；在 `ls --json`、`moss inspect --json`、`wait --json` 增量输出 `activity` 字段，保留全部既有 schema-1 字段向后兼容。验收：单测覆盖 OSC 7501 合法/畸形/控制字符拒绝用例、三级优先级裁决矩阵、陈旧 hook 降级与 `ls --json` 向后兼容，L2 全绿。

- 文件：`crates/moss-core/src/{status,registry,slot,lib}.rs`、`crates/cc-moss/src/cmd/{ls,moss,wait}.rs`、`crates/cc-moss/src/reconcile.rs`、`crates/cc-moss/tests/status_protocol_cli.rs`
- 依赖：T2.1
- commit：`feat(core): add protocol-first ActivityState resolver and OSC 7501 parser`

**T4.3 会话活跃后台任务识别（后台进程 / subagent / cron）与大图标重叠角标展示**【cc-moss】：先做只读隔离探针固化 Claude Code 与 AGY 的三类活跃后台任务信号（AGY `conversation_summaries.db` `parent_id` 活跃子代理 + `schedule` 定时任务 + 后台命令子进程；Claude Code `SubagentStart/Stop` 或活跃 `Agent` 调用 + `/loop`/`CronCreate` 定时任务 + 后台命令进程，严格过滤 LSP/MCP 等常驻辅助进程避免误报）；在 `moss-core` 与 `reconcile`/`ls --json` 增量输出 `active_tasks: { background, subagent, cron }`（向后兼容 schema 1）；在 `MossKit/Snapshot.swift` 解析并在 `CCMoss/Components.swift` `SessionRow.stateIcon`（`24×24` 状态大图标）右下角叠加带底色镂空描边的迷你角标（优先级 `subagent > cron > background`），悬停 tooltip 与无障碍标签完整展示人话明细（严守 `.sdd/design-voice.md`）。验收：Rust 单测覆盖三类任务探测、辅助进程降噪与 `ls --json` 兼容；Swift 单测覆盖角标优先级与文案；中英明暗离屏渲染验收大图标叠加小角标在空闲/在忙/需要你/已中断各状态下清晰无裁切。

- 文件：`crates/moss-core/src/{active_tasks,agent/agy,agent/claude,slot}.rs`、`crates/cc-moss/src/{reconcile,cmd/ls}.rs`、`apps/macos/Sources/MossKit/Snapshot.swift`、`apps/macos/Sources/CCMoss/{Components,Icons,Localizable*}.swift`、`crates/cc-moss/tests/active_tasks_cli.rs`、`apps/macos/Tests/MossKitTests/*`
- 依赖：T1.2
- commit：`feat(status,macos): detect active background/subagent/cron tasks with icon badge overlay`

**T5.1 收敛裸 `tmux` 调用并抽离 `HostBackend` trait（`TmuxBackend` 零回归迁移）**【cc-moss】：先将全仓 9 处绕过 `Tmux<R>` 的裸 `tmux` 调用（`send.rs`、`archive.rs`、`suggest.rs`、`moss.rs:1479`、`end.rs:64`、`act.rs:1492`、`checkup.rs:149` 等）收口到 `moss-core/src/tmux.rs` 类型化方法；再新增 `moss-core/src/host.rs` 定义 `HostBackend` trait（`spawn`/`attach`/`send_text`/`send_key`/`capture`/`kill`/`list`/`locate_from_env` + `Capabilities`）与 `TmuxBackend` 实现；SQLite 通过 `ensure_columns` 增量新增 `backend DEFAULT 'tmux'` 与 `host_handle TEXT` 列。验收：全量现有 CLI 与 tmux e2e 测试零回归通过，全仓除 `moss-core/src/tmux.rs` 外不再存在裸 `Command::new("tmux")` 或 `tmux::command()` 调用，L2 全绿。

- 文件：`crates/moss-core/src/{host,tmux,registry,lib}.rs`、`crates/cc-moss/src/cmd/{send,archive,suggest,moss,end,act,checkup,new,restore,attach}.rs`、`crates/cc-moss/src/reconcile.rs`
- 依赖：T2.2, T4.1, T4.2
- commit：`refactor(host): centralize tmux calls and extract pluggable HostBackend trait`

**T5.2 实验性 `RexBackend` 实现 + 文档同步与整迭代重型评审（R1）**【cc-moss】：在 `moss-core/src/host_rex.rs` 实现 opt-in `RexBackend`（对接 `rex run/send/capture/kill/ls/events/attach`，并将 `rex events` 中的 `terminal.program_status_changed` 写入 `StatusSource::Osc7501`；配置 `[host] backend = "tmux"|"rex"`，默认 `tmux`，Moss 守护会话保持 tmux 隔离）；中英同步更新 `README*.md`、`docs/guide*.md` 与 `cc-moss-toolkit`；执行整迭代安全/架构重型评审（重点审计：环境变量防继承劫持、`[restore]` 零信任边界、OSC 7501 解析防注入、公开仓零私有信息）并跑通全量 L3。验收：假 `rex` stub 集成测试覆盖 `new/send/capture/wait/end/osc7501` 全链路、重型评审 Critical/Important 清零、L3 全绿。

- 文件：`crates/moss-core/src/{host_rex,host,config}.rs`、`crates/cc-moss/tests/rex_backend_e2e.rs`、`README*.md`、`docs/guide*.md`、`.sdd/006-rex-ghostty-craft/reports/*`
- 依赖：T5.1
- commit：`feat(host): add experimental RexBackend, docs and full-iteration review`

## Kanban

| Task | 仓 | 依赖 | 状态 | SDD | 验收锚点 |
|---|---|---|---|---|---|
| **T1.1** macOS 接入 Rex.app 终端与自动化权限 | cc-moss | — | ⬜ Backlog | — | `Terminal.rex` + `LaunchPlan` (`run command`/`new session`) + `Permissions` 单测绿，真机可选 Rex |
| **T1.2** 修复 `needsYou` 分诊与助手技能 UI 暴露 | cc-moss | — | ⬜ Backlog | — | `busy+permission` 归「需要你」+ 置顶分诊区 + `InstallPlan`/设置页技能状态与更新按钮绿 |
| **T1.3** 拖拽图标到系统设置完成授权（Drag-to-Settings） | cc-moss | — | ⬜ Backlog | — | `PermissionDragTarget` 精确区分 App/CLI 路径 + 欢迎页/权限页/主人弹窗拖入系统设置生效 |
| **T2.1** 零轮询监听 + `events --follow` + `cc-moss wait` | cc-moss | — | ⬜ Backlog | — | `kqueue/inotify` 只读监听 + NDJSON 流 + `wait --until/--timeout` 命中/124 超时集成测试绿 |
| **T2.2** 零漂移 `skill` 子命令 + 双引擎 env 注入 + `whoami` | cc-moss | T2.1 | ⬜ Backlog | — | `skill {setup,status,show,remove}` 五态 JSON + `CC_MOSS_SLOT_ID` 防劫持 + `whoami` e2e 绿 |
| **T3.1** 全局键盘优先与可搜索命令面板（`⌘K`/`⌘⇧P`） | cc-moss | T1.2 | ⬜ Backlog | — | 面板根级快捷键跨页生效 + `CommandRegistry` 复用 `DropdownList` + `design-voice` 零术语绿 |
| **T3.2** 消除冗余轮询与零阻塞加固 | cc-moss | T2.1 | ⬜ Backlog | — | `readMoss` 并行 + `HotKeyCenter` 停表 + `Opener` 15s 超时 + `EventFeed` 流式接入单测绿 |
| **T4.1** 零信任 `[restore]` 恢复规则与外部沙箱探测 | cc-moss | — | ⬜ Backlog | — | 目录策略 + `only_in_sandbox` 剥离 bypass + `extra_keep_flags` 不可突破安全底线变异必红 |
| **T4.2** 协议优先状态分层（OSC 7501）与 `ActivityState` | cc-moss | T2.1 | ⬜ Backlog | — | OSC 7501 严格解析 + `Hook > OSC7501 > Heuristic` 矩阵 + `ls/inspect/wait` 增量字段绿 |
| **T4.3** 会话活跃后台/subagent/cron 识别与大图标角标 | cc-moss | T1.2 | ⬜ Backlog | — | 双引擎三类任务探测（降噪无误报）+ `ls --json` `active_tasks` + `stateIcon` 右下角重叠小角标与离屏绿 |
| **T5.1** 收敛裸 `tmux` 调用并抽离 `HostBackend` trait | cc-moss | T2.2,T4.1,T4.2 | ⬜ Backlog | — | 9 处裸 tmux 清零 + `HostBackend`/`TmuxBackend` + 增量列，全量既有 e2e 零回归 |
| **T5.2** 实验性 `RexBackend` + 文档同步与重型评审 | cc-moss | T5.1 | ⬜ Backlog | — | 假 `rex` stub 覆盖 `new/send/wait/end/osc7501` + 中英文档 + 重型评审清零 + L3 全绿 |

## 日志

<!-- SKIP-GATE / AMEND / DISTILL / E2E / REPORT / RETRO 行追加在这里；空是健康态 -->
- G0 2026-12-04: 立项完成；基于 Rex 1.0.1 实测文档与双端并行探索（Rust Core + macOS Native UX）完成现状基线与精确锚点核实，建档 `.sdd/006-rex-ghostty-craft/`。
- G1-APPROVED 2026-12-04: 用户拍板 Q1=A、Q2=A、Q3=A，并追加 Rex Onboarding「拖拽图标到系统设置完成权限配置」体验纳入 P1 `T1.3`（总计 5 Phase × 11 Task）；保持规划态，待用户明示「开始」后再进入 S3/S4 实施。
- PLAN-ADD 2026-12-04: 追加 `T4.3`「会话活跃后台进程 / subagent / cron 定时任务识别与大图标重叠小角标展示」（总计 5 Phase × 12 Task，依赖 `T1.2`，可在 Wave 2 并行推进）；继续保持规划态待命。
- ALIGN 2026-12-07: 跨迭代对齐记录——① `T4.3` 的 Claude `subagents/*.jsonl` 与 AGY `conversation_summaries.db` 活跃子代理探针已在 `007-moss-kube-agent` (`crates/cc-moss/src/cmd/proactive.rs`) 先行落地，`006` 实施 `T4.3` 时直接复用并抽至 `moss-core`，避免重复建设；② `T2.1` (`watch.rs` + `events --follow`) 与 `T4.2` (`ActivityState`) 将作为共享底座服务于 `007` Phase 5–8 内嵌 Web 控制台的实时事件推送。

## 推进节奏

1. **Wave 1（立即并行，MVP + 核心底座）**：`T1.1`（Rex.app 终端）∥ `T1.2`（`needsYou` 分诊 + 技能 UI）∥ `T1.3`（拖拽图标授权）∥ `T2.1`（`watch.rs` + `events --follow` + `wait`）。
2. **Wave 2（能力扩展与原生工艺）**：`T1.2` 绿后并行派 `T3.1`（全局命令面板）∥ `T4.3`（后台/subagent/cron 识别与大图标角标）；`T2.1` 绿后并行派 `T2.2`（`skill` + env + `whoami`）∥ `T3.2`（零轮询加固）∥ `T4.1`（零信任 `[restore]`）∥ `T4.2`（OSC 7501 状态分层）。
3. **Wave 3（架构解耦与收口）**：`T5.1`（`HostBackend` / `TmuxBackend`）→ 经用户二次拍板后推进 `T5.2`（实验性 `RexBackend` + 文档 + 重型评审 + L3）。

## 开放问题

- 无未决设计问题；等待用户明示「开始」进入 S3/S4 实施（`T5.2` 保留在 `T5.1` 完成后的门控确认点）。

## 已定调（防翻案）

- 2026-12-04 用户拍板：Q1 = A（等 `005` 合并 `main` 后切 `feature/006-rex-ghostty-craft` 实施，未明示「开始」前不写代码）
- 2026-12-04 用户拍板：Q2 = A（`cc-moss-toolkit` 保留精简核心铁律与高频表 + 末尾引导 `cc-moss skill show`）
- 2026-12-04 用户拍板：Q3 = A（`T5.1` 必做，`T5.2` 实验性 `RexBackend` 作为 P5 门控任务，待深度体验 Rex 后确认）
- 2026-12-04 用户拍板：纳入 `T1.3`「拖拽 App / 二进制图标到系统设置完成权限配置」交互（学习 Rex Onboarding 体验）
