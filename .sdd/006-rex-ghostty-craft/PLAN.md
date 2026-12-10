# PLAN — 006-rex-ghostty-craft：吸收 Ghostty 与 Rex 最佳实践（5 Phase × 12 Task）

## 配套文档

| 文档 | 用途 |
|---|---|
| `DESIGN-rex-ghostty-craft.md` ⭐ | 权威设计（A1–A6、Capability Map、post-007 防回归约束与决策台账 Q1–Q7） |
| `notes/current-state-baseline.md` ⭐ | Rust 与 macOS 双端三档现状基线盘点（2026-12-09 重核） |
| `notes/code-anchors-verified.md` ⭐ | 精确代码锚点账本（2026-12-09 重核，基线 `main @ 88bafa7`） |
| `CLAUDE.md` | 冷启动档案导航中枢 |

## 铁律

- **规划先行，未获用户明示「开始」前不进入 S3/S4 实施**；每个任务实施前先写 spec 入 `tasks/draft/` 并通过 `sdd-gate.sh`（G3）再移入 `todo/`
- 实施分支落 `feature/006-rex-ghostty-craft`（从 `main @ 88bafa7` 切出），每个模块完成即 pathspec commit，S6 无损 squash 合入 `main`
- 合入候选 L2 绿：`cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test --all`；macOS 改动必跑 `./apps/macos/scripts/swift.sh test`；**禁止并行跑 Rust 与 Swift 重构建**
- 隔离环境红线：所有 CLI 集成测试一律通过 `crates/cc-moss/tests/common/mod.rs::bin()` 沙箱运行（隔离 `HOME`、`CC_MOSS_SYSTEM_APPLICATIONS`、`launchctl`、Keychain 与独立 tmux socket），严禁触碰真实 `/Applications`、`~/.claude`、`~/.gemini` 或运行中的用户会话
- 公开仓红线：提交前必跑私有词表扫描，正文不出现任何主机名、内网 IP、个人账号、私有仓名、真实 Slack ID 与凭据
- macOS 可见文案严格遵循 `.sdd/design-voice.md`（严禁 CLI/hook/SKILL.md/tmux/subagent/cron/PID/进程 术语，单行中文 ≤22 字、英文 ≤60 字符）；宿主事实见 `.sdd/config.md`

## 总览（按用户价值纵切分 Phase）

| Phase | 主题 | Task | 仓 | 价值 |
|---|---|---|---|---|
| **P1** | MVP：Rex.app 终端接入、`needsYou` 分诊、技能 UI 与拖拽授权 | T1.1–T1.3 | cc-moss | `cc-moss` 原生在 `Rex.app` 打开会话；修复阻塞会话错归「在忙」并置顶「需要你」分诊区（兼容 Host 仪表盘）；欢迎页/设置页可见助手技能；拖拽图标到系统设置一键授权且探测口径统一 |
| **P2** | Agent 编排闭环：`events --follow`、`wait`、零漂移 `skill` 与 `whoami` | T2.1–T2.2 | cc-moss | Leader Agent 与 Web Console SSE 获得零轮询事件流与 `wait` 同步原语；独立 `cc-moss skill` 真五态体检并回灌 `doctor`/Web/macOS；双引擎注入 `CC_MOSS_SLOT_ID` 与 `whoami` 自省 |
| **P3** | Ghostty/Rex 级 macOS 原生工艺：全局命令面板与零冗余轮询 | T3.1–T3.2 | cc-moss | `KeyPanel` 根级快捷键跨页（含 Host 模式）生效与可搜索 `⌘K`/`⌘⇧P` 动作面板；在 post-007 休眠与三通道底座上收尾条件并行、停表、超时、流式事件与单飞去重 |
| **P4** | 零信任恢复护栏 + 协议优先状态层（OSC 7501）+ 活跃子任务角标 | T4.1–T4.3 | cc-moss | `[restore]` 目录策略/参数白名单/外部沙箱探测与开机恢复前置过滤；统一 `ActivityState` 与 OSC 7501 分层；抽离修复子代理探针并扩展后台/定时任务计数与大图标镂空角标 |
| **P5** | 可插拔宿主复用器（`HostBackend`：`tmux` \| `rex`）与收口 | T5.1–T5.2 | cc-moss | 全量收口 12+4 处裸 `tmux` 调用并抽离 `HostBackend` trait（零回归）；门控交付实验性 `RexBackend`（`[multiplexer]`）、中英文档同步与重型评审 |

## 依赖图

```text
P1 (MVP)   T1.1 macOS 接入 Rex.app 终端    T1.2 needsYou 分诊修复 + 技能 UI    T1.3 拖拽图标授权
                                                    │
                                    ┌───────────────┴───────────────┐
                                    ▼                               ▼
P3/P4                      T3.1 全局快捷键与命令面板        T4.3 活跃子任务识别与角标

P2         T2.1 watch.rs + events --follow + wait ──┬──► T2.2 skill 子命令 + env 注入 + whoami
                    │                               │                 │
                    ├───────────────────────────────┼──► T3.2 消除冗余轮询与零阻塞加固
                    │                               │
                    ▼                               │
P4         T4.2 协议优先状态层 (OSC 7501) ◄─────────┘    T4.1 零信任 [restore] 规则与沙箱探测
                    │                                                 │
                    └───────────────────────┬─────────────────────────┘
                                            ▼
P5                                 T5.1 收敛 12+4 裸 tmux + HostBackend trait (TmuxBackend)
                                            │
                                            ▼（门控确认）
                                   T5.2 实验性 RexBackend ([multiplexer]) + 文档与重型评审 (R1)
```

- **关键路径**：`T2.1 → T4.2 → T5.1 → T5.2`
- **并行窗口**：
  - **Wave 1（立即并行）**：`T1.1`、`T1.2`、`T1.3`、`T2.1`、`T4.1` 彼此低耦合（注意串行安排 Rust 与 Swift 构建测试，最多 3–4 路并行）；
  - **Wave 2**：`T1.2` 绿后启动 `T3.1` ∥ `T4.3`；`T2.1` 绿后启动 `T2.2` ∥ `T3.2` ∥ `T4.2`；
  - **Wave 3**：`T2.2` + `T4.1` + `T4.2` 汇合后推进 `T5.1` → 门控确认后收口 `T5.2`。

## 任务

**T1.1 macOS 接入 Rex.app 终端与自动化权限**【cc-moss】：在 `MossKit/Terminal.swift` 新增 `Terminal.rex`（`com.superlogical.rex`，支持 tabs）；在 `MossKit/LaunchPlan.swift` 实现 `.rex` 的 AppleScript 启动方案（`.tab` 走 `Rex.sdef` `run command`，`.window` 走 `new session running`）；在 `MossKit/Permissions.swift` 纳入 Automation 权限检查，并在 `SettingsView.swift` 补充 `"rex"` 搜索关键词；补齐 `TerminalTests`、`LaunchPlanTests`、`PermissionsTests` 单测。验收：`./apps/macos/scripts/swift.sh test` 全绿，本机 `Rex.app` 在设置 › 通用可选中并一键打开会话。

- 文件：`apps/macos/Sources/MossKit/{Terminal,LaunchPlan,Permissions}.swift`、`apps/macos/Sources/CCMoss/SettingsView.swift`、`apps/macos/Tests/MossKitTests/{Terminal,LaunchPlan,Permissions}Tests.swift`
- 依赖：—
- commit：`feat(macos): support Rex.app terminal for opening sessions`

**T1.2 修复 `needsYou` 状态错归 + 活动优先分诊 + 助手技能 UI 暴露**【cc-moss】：修复 `MossKit/SessionState.swift`（含 `Adopt.swift:21-22`）中 `busy=true && attention!=nil` 被错算为 `.working` 的缺陷，统一按 `needsYou > working > waiting > interrupted` 分类并新增 `SessionState.isRunning`；同步更新 `MossHostWorkspace.swift:22,30` 等 12+ 处 `.working || .waiting` 调用点防 Host 仪表盘 `waitingCount` 归零；升级 `Filter.swift`、`SessionList.swift`、`Components.swift` 在面板顶栏与列表顶部增加自动浮出的「需要你」分诊区并区分 `等你同意` / `有个问题` / `等你回话`；将 `"skills"` 纳入 `InstallPlan.shown` 与 `WelcomeView.parts`，在 `SettingsView.swift` 新增「助手内置技能」状态行与一键「更新」按钮（调用 `cc-moss setup --skills-only --yes`，严守 `.sdd/design-voice.md`）。验收：`swift.sh test` 全绿，覆盖 `busy+permission` 分类、`MossHostWorkspace` `waitingCount` 不回归、`Needs You` 分组排序与 `InstallPlan` 含 `skills` 单测，中英明暗离屏渲染通过。

- 文件：`apps/macos/Sources/MossKit/{SessionState,Adopt,Filter,Grouping,SessionList,InstallPlan,Message,NewSession,StartupCheck,MossSessionCard,IconState,Suggestion}.swift`、`apps/macos/Sources/CCMoss/{MossHostWorkspace,MossSessionCards,Theme,Components,PetController,WelcomeView,SettingsView,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/*`
- 依赖：—
- commit：`feat(macos): fix needs-you triage ordering and surface assistant skills status`

**T1.3 拖拽图标到系统设置完成授权（Drag-to-Settings Onboarding）**【cc-moss】：新增可复用 `DraggablePermissionTargetView` 组件（展示 App / CLI 图标并通过 `.onDrag { NSItemProvider(object: url as NSURL) }` 导出标准 `public.file-url`，仅用于辅助功能与完全磁盘访问，保留 Files & Folders / Automation 既有按钮）；在 `MossKit` 提供纯函数 `PermissionDragTarget.resolve(for:bundleURL:cliPath:)` 区分辅助功能目标（`cc-moss.app`）与完全磁盘访问目标（经 `resolvingSymlinksInPath()` 归一的守护进程 CLI 路径）；统一 `WelcomeView.swift`、`PermissionsSettings.swift` 与 `HostModeSetupSheet.swift` 的完全磁盘访问探测口径（优先采用 CLI `host check --json`，仅缺失/旧版时降级 GUI 探测）并接入拖拽卡片，保留一键打开系统设置按钮兜底。验收：`swift.sh test` 全绿，覆盖 `PermissionDragTarget`（bundle/symlink/缺失降级）与 FDA 探测统一口径单测，中英明暗离屏渲染通过且本机拖入「辅助功能 / 完全磁盘访问」实测生效。

- 文件：`apps/macos/Sources/MossKit/{PermissionDragTarget,HostReadiness}.swift`、`apps/macos/Sources/CCMoss/{DraggablePermissionTargetView,WelcomeView,PermissionsSettings,HostModeSetupSheet,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/PermissionDragTargetTests.swift`
- 依赖：—
- commit：`feat(macos): add drag-to-settings icon onboarding for macOS permissions`

**T2.1 零轮询事件监控底座 + `events --follow` 流式订阅 + `cc-moss wait`**【cc-moss】：在 `moss-core/src/watch.rs` 基于 `libc::kqueue`（macOS）/ `libc::inotify`（Linux）零新增依赖实现 `registry.changed` 及状态目录监听（附 1s 兜底滴答与信号退出，降级 200ms `stat`）；扩展 `cmd/events.rs` 与 `registry.rs` 支持 `--follow`（NDJSON 实时流，保留 `:15-17` worker/subtask 拒访护栏并切至 `Registry::open_read_only()` 防自触发）与 `--slot <target>`；新增 `cmd/wait.rs` 实现 `cc-moss wait <target> --until idle|stopped|attention|any --timeout Ns --json`（先检后等防竞态、组合 `provider::in_turn` 判 idle、超时返回 124）；将 Web Console `cmd/web/api_switches_sse.rs:429-486` 接入 `watch.rs` 唤醒（保 2s 兜底）；同步 `help_zh.rs` 与集成测试。验收：`cargo test` 覆盖 `events --follow` 实时输出、`--slot` 过滤、worker 拒访、`wait` 即时/跃迁命中与 124 超时及只读不触碰 `registry.changed`，L2 全绿。

- 文件：`crates/moss-core/src/{watch,registry,lib}.rs`、`crates/cc-moss/src/{main,help_zh}.rs`、`crates/cc-moss/src/cmd/{mod,events,wait,web/api_switches_sse}.rs`、`crates/cc-moss/tests/wait_events_cli.rs`
- 依赖：—
- commit：`feat(cli): add kqueue/inotify watcher, streaming events --follow and wait command`

**T2.2 零漂移 `cc-moss skill` 子命令 + 双引擎环境变量注入 + `cc-moss whoami`**【cc-moss】：以独立 `ToolkitSkillCommand`（避开 `007` `main.rs:992` `SkillCommand`）升格 `cmd/skills.rs` 为顶层 `cc-moss skill {setup,status,show,remove}`（保留 `setup --skills-only` 兼容，帮助文案明确区分 `cc-moss moss skill`）；在 `cmd/skills.rs` 实现按 agent 拆分的真五态（`current|outdated|missing|foreign|unsupported`）并回灌 `cmd/doctor.rs` 与 `cmd/web/api_audit_skills.rs:734,776-783`（修复 Web 端丢缺失项），升级 `cc-moss-toolkit` 模板为轻量核心铁律 + `cc-moss skill show` 自解释模式；在 `new.rs`/`restore.rs`/`restart.rs` 为 Claude 与 AGY 统一注入 `CC_MOSS_SLOT_ID`、`CC_MOSS_SESSION_NAME`、`CC_MOSS_SESSION_ID`，在 `registry.rs` 强校验 `hint_slot_id` 防继承劫持；新增 `cmd/whoami.rs`（`env → pane → pid` 三级定位）并补全 `tests/common/mod.rs` 环境变量擦除清单。验收：单测与隔离 e2e 覆盖 `skill` 四子命令与五态 JSON、Web 技能列表含缺失态、双引擎 env 注入与防劫持、`whoami` 托管/非托管双路径，L2 全绿。

- 文件：`crates/moss-core/src/{event,registry}.rs`、`crates/cc-moss/src/{main,help_zh}.rs`、`crates/cc-moss/src/cmd/{mod,skills,whoami,new,restore,restart,hook,doctor,web/api_audit_skills}.rs`、`crates/cc-moss/templates/skills/cc-moss-toolkit/SKILL.md`、`crates/cc-moss/tests/{common/mod,skills_cli,whoami_cli}.rs`
- 依赖：T2.1
- commit：`feat(cli): add skill subcommands, dual-agent slot env injection and whoami`

**T3.1 全局键盘优先与统一动作命令面板（`⌘K` / `⌘⇧P`）**【cc-moss】：在 `KeyPanel` / 面板根视图（带 `!imeComposing()` 护栏）统一拦截 `⌘K`、`⌘⇧P`、`⌘N`、`⌘R`、`⌘,`、`⌘O`，修复 `PanelView.swift:1008` `case "p"` 吞掉 `⌘⇧P` 的冲突并给 `QueueViews.swift:47` 设置按钮补齐真实 `key:` 绑定，确保在 `.sessions`、`ReplyLineView`、`.queue` 与 `.moss`（含 Steward 与 Host `MossHostWorkspace`）全域可用；新增轻量 `CommandRegistry` 复用 `DropdownList` 毛玻璃浮层，升级 `⌘K` 支持上下文过滤与顶部搜索，新增 `⌘⇧P` 聚合全局动作（含 post-007「打开控制台 `⌘O`」、Host 模式「在终端打开 Moss」、跳到下一个「需要你」、新建、全部找回、结束归档、切换助手、同步助手技能、打开设置），标签严守 `.sdd/design-voice.md`。验收：`swift.sh test` 全绿，覆盖 `CommandRegistry` 搜索排序、`⌘P`/`⌘⇧P` 互斥与无术语检查，离屏渲染 + 键盘探针验证 `QueuePage` 与 Host `MossHostWorkspace` 触发 `⌘⇧P` 生效。

- 文件：`apps/macos/Sources/MossKit/CommandRegistry.swift`、`apps/macos/Sources/CCMoss/{StatusItem,PanelView,Components,QueueViews,MossHostWorkspace,CCMossApp,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/CommandRegistryTests.swift`
- 依赖：T1.2
- commit：`feat(macos): add searchable command palette and panel-wide keyboard shortcuts`

**T3.2 消除冗余轮询与零阻塞加固（post-007 瘦身版）**【cc-moss】：在 `main @ 8843312` 已完成的休眠/三通道 FSEvents/`MossReadPolicy` 底座上，将 `MossModel.readMoss()` 改为安全条件并行（仅 `shouldFetchStatus && prePlan.chat` 时 `async let` 并行并按最新模式裁决丢弃，`prePlan.chat == false` 保持仅 `mossStatus()` 并在 `host -> steward` 跃迁时补拉 `mossChat()`）；修复 `HotKeyCenter.refreshTrust()` 授权后立即停掉 2s `trustTimer` 并将 `forgetStaleAccessibility()` 移出主线程；为 `Opener.runBlocking` 增加 15s 子进程超时终止；升级 `EventFeed` 接入 `cc-moss events --follow --json`（指数退避重连 + 旧 CLI 降级）；将 `MossSettings.swift` `MossCard` 重复的 `mossStatus()` 收口至 `model.refreshMossStatus()` 单飞通道，并降噪 `MossPage`/`HostModeSetupSheet`/`SlackSettingsView` 可见期轮询。验收：`swift.sh test` 全绿，单测覆盖 `readMoss()` `host -> steward` / `steward -> host` 防回归、`HotKeyCenter` 停表、`Opener` 15s 超时与 `EventFeed` NDJSON 重连，面板空闲态零周期 CLI 扇出。

- 文件：`apps/macos/Sources/CCMoss/{MossModel,EventFeed,Opener,HotKeyCenter,MossPage,MossSettings,HostModeSetupSheet,SlackSettingsView}.swift`、`apps/macos/Tests/*`
- 依赖：T2.1
- commit：`perf(macos): parallelize moss refresh safely, stream events and remove redundant polling`

**T4.1 零信任 `[restore]` 恢复规则与外部沙箱探测**【cc-moss】：在 `moss-core/src/config.rs` 新增 `[restore]` 配置节（`allowed_dirs`、`denied_dirs`、`bypass_policy = allow|strip|only_in_sandbox`、`extra_keep_flags`、`drop_flags`）并接入 `config get/set`；新增 `moss-core/src/sandbox.rs` 只读探测外部容器/沙箱标记并暴露于 `doctor --json`；在 `working_directory.rs`、`launch_args.rs` 与 `cmd/restore.rs` 统一强制执行目录策略与参数过滤（确保 `extra_keep_flags` 不可突破安全底线与 `SECRET_HINTS`），同步在 `cmd/host.rs:1258-1293`（`select_boot_restore_slots`）前置过滤被拒目录防占用 `auto_restore_limit` 名额。验收：安全单测与变异测试覆盖目录逃逸拒绝、`only_in_sandbox` 在宿主机剥离 bypass、禁止 `extra_keep_flags` 放行危险参数与开机恢复前置过滤，L2 全绿。

- 文件：`crates/moss-core/src/{config,sandbox,working_directory,launch_args,restore,lib}.rs`、`crates/cc-moss/src/cmd/{restore,host,doctor}.rs`、`crates/cc-moss/tests/restore_rules_cli.rs`
- 依赖：—
- commit：`feat(restore): add zero-trust restore policy rules and external sandbox detection`

**T4.2 协议优先状态分层（`Hook > OSC 7501 > Heuristic`）与统一 `ActivityState`**【cc-moss】：新增 `moss-core/src/status.rs` 定义 `ActivityState`（`idle|working|blocked(reason)|done|failed`）、`StatusSource`（`hook|osc7501|heuristic`）、OSC 7501 严格解析器（含字符集/base64 控制字符/长度校验）与纯函数状态裁决器（含陈旧 `Hook::Working` 降级机制，与 `007` `TurnPhase` 解耦，Heuristic 层可复用 `transcript::latest_activity`）；通过 `registry.rs::ensure_columns` 增量新增 `osc_state`、`osc_updated_at` 列与 `apply_osc_status()` 接口；在 `ls --json`、`moss inspect --json`、`wait --json` 增量输出 `activity` 字段，保留全部既有 schema-1 字段向后兼容。验收：单测覆盖 OSC 7501 合法/畸形/控制字符拒绝用例、三级优先级裁决矩阵、陈旧 hook 降级与 `ls --json` 向后兼容，L2 全绿。

- 文件：`crates/moss-core/src/{status,registry,slot,lib}.rs`、`crates/cc-moss/src/cmd/{ls,moss,wait}.rs`、`crates/cc-moss/src/reconcile.rs`、`crates/cc-moss/tests/status_protocol_cli.rs`
- 依赖：T2.1
- commit：`feat(core): add protocol-first ActivityState resolver and OSC 7501 parser`

**T4.3 会话活跃后台任务识别（后台进程 / subagent / cron）与大图标重叠角标展示**【cc-moss】：先修复并抽离 `007` `cmd/proactive.rs:695-791` 的双引擎子代理探针至 `moss-core/src/active_tasks.rs`（在 `agent/agy.rs:231-246` 暴露 `pub parent_id: Option<String>` 改按 `parent_id == slot.session_id` 精确归属，去掉已知 `session_id` 时宽扫 `parent/subagents` 的误报隐患，让 `proactive.rs` 直接复用）；补齐计数统计、后台命令子进程探测（严格过滤 LSP/MCP 常驻辅助进程）与会话级定时循环探测（Claude `/loop` & `CronCreate`，AGY `schedule`），经 `reconcile`/`ls --json` 增量输出 `active_tasks: { background, subagent, cron }`；在 `MossKit/Snapshot.swift` 解析并在 `CCMoss/Components.swift:391-419` `SessionRow.stateIcon`（`24×24`）右下角叠加 `10–11pt` 镂空描边角标（优先级 `subagent > cron > background`），悬停 tooltip 与无障碍标签严守 `.sdd/design-voice.md`（使用「子任务 / 定时任务 / 后台任务」禁用技术术语）。验收：Rust 单测覆盖同目录双 AGY 不误归、三类任务计数与降噪、`ls --json` 兼容；Swift 单测覆盖角标优先级与文案；中英明暗离屏渲染验收各状态清晰无裁切。

- 文件：`crates/moss-core/src/{active_tasks,agent/agy,agent/claude,slot,lib}.rs`、`crates/cc-moss/src/{reconcile,cmd/ls,cmd/proactive}.rs`、`apps/macos/Sources/MossKit/Snapshot.swift`、`apps/macos/Sources/CCMoss/{Components,Theme,Localizable*}.swift`、`crates/cc-moss/tests/active_tasks_cli.rs`、`apps/macos/Tests/MossKitTests/*`
- 依赖：T1.2
- commit：`feat(status,macos): detect active background/subagent/cron tasks with icon badge overlay`

**T5.1 收敛全仓 12+4 处裸 `tmux` 调用并抽离 `HostBackend` trait（`TmuxBackend` 零回归迁移）**【cc-moss】：先为 `moss-core/src/tmux.rs` 补齐 `Socket::Isolated`（`-L <name> -f /dev/null`）与类型化方法（`capture_pane`/`paste_buffer`/`send_key`/`pane_pids`/`pane_current_path`/`pane_probe`/`attach_command`/`version`），将生产代码全仓 12 处裸 `tmux` 调用（10 文件，含 `moss.rs:616,1664,1802` 供 `moss_worker.rs`/`proactive.rs` 复用）与 4 处 `.runner().run()` 逃逸口全部收口（Moss 隔离服与 worker 继续走 `Tmux` `Socket::Isolated`）；再新增 `moss-core/src/host.rs` 定义 `HostBackend` trait 与 `TmuxBackend` 实现；SQLite 通过 `ensure_columns` 增量新增 `backend DEFAULT 'tmux'` 与 `host_handle TEXT` 列。验收：除 `moss-core/src/tmux.rs` 外生产代码零裸 `Command::new("tmux")` / `tmux::command()` 与 `.runner().run()` 逃逸口，全量既有 CLI 与 tmux e2e 零回归，L2 全绿。

- 文件：`crates/moss-core/src/{host,tmux,registry,lib}.rs`、`crates/cc-moss/src/cmd/{send,archive,suggest,moss,moss_talk,moss_worker,end,act,checkup,doctor,launch,new,restore,restart,attach,proactive}.rs`、`crates/cc-moss/src/reconcile.rs`
- 依赖：T2.2, T4.1, T4.2
- commit：`refactor(host): centralize tmux calls and extract pluggable HostBackend trait`

**T5.2 实验性 `RexBackend` 实现 + 文档同步与整迭代重型评审（R1）**【cc-moss】：在 `moss-core/src/host_rex.rs` 实现 opt-in `RexBackend`（对接 `rex run/send/capture/kill/ls/events/attach`，并将 `rex events` 中的 `terminal.program_status_changed` 写入 `StatusSource::Osc7501`；配置节采用 `[multiplexer] backend = "tmux"|"rex"` 避开 `007` `[host]`，默认 `tmux`，Moss 守护会话保持 tmux `Socket::Isolated` 隔离）；中英同步更新 `README*.md`、`docs/guide*.md` 与 `cc-moss-toolkit`；执行整迭代安全/架构重型评审（重点审计：环境变量防继承劫持、`[restore]` 零信任边界、OSC 7501 解析防注入、公开仓零私有信息）并跑通全量 L3。验收：假 `rex` stub 集成测试覆盖 `new/send/capture/wait/end/osc7501` 全链路、重型评审 Critical/Important 清零、L3 全绿。

- 文件：`crates/moss-core/src/{host_rex,host,config}.rs`、`crates/cc-moss/tests/rex_backend_e2e.rs`、`README*.md`、`docs/guide*.md`、`.sdd/006-rex-ghostty-craft/reports/*`
- 依赖：T5.1
- commit：`feat(host): add experimental RexBackend, docs and full-iteration review`

## Kanban

| Task | 仓 | 依赖 | 状态 | SDD | 验收锚点 |
|---|---|---|---|---|---|
| **T1.1** macOS 接入 Rex.app 终端与自动化权限 | cc-moss | — | ✅ Done | `T1.1-rex-terminal.spec.md` | `Terminal.rex` + `LaunchPlan` (`run command`/`new session`) + `Permissions` 单测绿，真机可选 Rex |
| **T1.2** 修复 `needsYou` 分诊与助手技能 UI 暴露 | cc-moss | — | ✅ Done | `T1.2-needs-you-triage-and-skills-ui.spec.md` | `SessionState.isRunning` 保 Host 仪表盘零回归 + `busy+permission` 置顶分诊 + `InstallPlan`/设置页技能绿 |
| **T1.3** 拖拽图标到系统设置完成授权（Drag-to-Settings） | cc-moss | — | ✅ Done | `T1.3-drag-to-settings-permissions.spec.md` | `PermissionDragTarget` 区分 App/CLI + 三处统一 CLI FDA 探测口径 + 拖入系统设置实测生效 |
| **T2.1** 零轮询监听 + `events --follow` + `cc-moss wait` | cc-moss | — | ✅ Done | `T2.1-watch-events-follow-wait.spec.md` | `kqueue/inotify` 只读监听 + NDJSON 流（保 worker 护栏）+ `wait` 命中/124 超时 + SSE 接入绿 |
| **T2.2** 零漂移 `skill` 子命令 + 双引擎 env 注入 + `whoami` | cc-moss | T2.1 | ✅ Done | `T2.2-skill-env-whoami.spec.md` | `ToolkitSkillCommand` 真五态回灌 `doctor`/Web + `CC_MOSS_SLOT_ID` 防劫持 + `whoami` e2e 绿 |
| **T3.1** 全局键盘优先与可搜索命令面板（`⌘K`/`⌘⇧P`） | cc-moss | T1.2 | ✅ Done | `T3.1-global-command-palette.spec.md` | `KeyPanel` 根拦截跨页（含 Host）+ `⌘P`/`⌘⇧P` 互斥 + `CommandRegistry` 含 `⌘O` 与零术语绿 |
| **T3.2** 消除冗余轮询与零阻塞加固（post-007 瘦身版） | cc-moss | T2.1 | ✅ Done | `T3.2-zero-polling-macos-refresh.spec.md` | `readMoss` 条件并行防回归 + `HotKeyCenter` 停表 + `Opener` 15s 超时 + `EventFeed` 流式 + `MossCard` 单飞绿 |
| **T4.1** 零信任 `[restore]` 恢复规则与外部沙箱探测 | cc-moss | — | ✅ Done | `T4.1-zero-trust-restore-rules.spec.md` | 目录策略 + `only_in_sandbox` 剥离 bypass + 安全底线变异必红 + `host.rs` 开机恢复前置过滤绿 |
| **T4.2** 协议优先状态分层（OSC 7501）与 `ActivityState` | cc-moss | T2.1 | ✅ Done | `T4.2-protocol-status-osc7501.spec.md` | OSC 7501 严格解析 + `Hook > OSC7501 > Heuristic` 矩阵（与 `TurnPhase` 解耦）+ `ls/inspect/wait` 绿 |
| **T4.3** 会话活跃后台/subagent/cron 识别与大图标角标 | cc-moss | T1.2 | ✅ Done | `T4.3-active-tasks-badge.spec.md` | 抽离并修 `parent_id` 同目录误归 + 三类计数降噪 + `active_tasks` + `stateIcon` 镂空角标与无术语离屏绿 |
| **T5.1** 收敛 12+4 处裸 `tmux` 并抽离 `HostBackend` trait | cc-moss | T2.2,T4.1,T4.2 | ✅ Done | `T5.1-host-backend-tmux.spec.md` | 12+4 处裸 tmux 清零（保 `Socket::Isolated`）+ `HostBackend`/`TmuxBackend` + 增量列，全量 e2e 零回归 |
| **T5.2** 实验性 `RexBackend` + 文档同步与重型评审 | cc-moss | T5.1 | ✅ Done | `T5.2-rex-backend-docs-review.spec.md` | `[multiplexer]` + 假 `rex` stub 全链路 + 中英文档 + 重型评审清零 + L3 全绿（T5.1 后门控） |

## 日志

<!-- SKIP-GATE / AMEND / DISTILL / E2E / REPORT / RETRO 行追加在这里；空是健康态 -->
- G0 2026-12-04: 立项完成；基于 Rex 1.0.1 实测文档与双端并行探索（Rust Core + macOS Native UX）完成现状基线与精确锚点核实，建档 `.sdd/006-rex-ghostty-craft/`。
- G1-APPROVED 2026-12-04: 用户拍板 Q1=A、Q2=A、Q3=A，并追加 Rex Onboarding「拖拽图标到系统设置完成权限配置」体验纳入 P1 `T1.3`（总计 5 Phase × 11 Task）；保持规划态，待用户明示「开始」后再进入 S3/S4 实施。
- PLAN-ADD 2026-12-04: 追加 `T4.3`「会话活跃后台进程 / subagent / cron 定时任务识别与大图标重叠小角标展示」（总计 5 Phase × 12 Task，依赖 `T1.2`，可在 Wave 2 并行推进）；继续保持规划态待命。
- ALIGN 2026-12-07: 跨迭代对齐记录——① `T4.3` 的 Claude `subagents/*.jsonl` 与 AGY `conversation_summaries.db` 活跃子代理探针已在 `007-moss-kube-agent` (`crates/cc-moss/src/cmd/proactive.rs`) 先行落地，`006` 实施 `T4.3` 时直接复用并抽至 `moss-core`，避免重复建设；② `T2.1` (`watch.rs` + `events --follow`) 与 `T4.2` (`ActivityState`) 将作为共享底座服务于 `007` Phase 5–8 内嵌 Web 控制台的实时事件推送。
- RE-AUDIT 2026-12-09: 基于 `main @ 88bafa7`（`007-moss-kube-agent` 全量合入并归档后）完成双端全量重核，刷新基线、锚点账本、设计文档与 12 项任务验收口径：① `T3.2` 瘦身移除已被 `8843312` 完成的 50–60% 项并固化 `readMoss()` 条件并行防回归策略；② `T4.3` 锁定复用 `proactive.rs` 并同步修复 `AgyConversationSummary.parent_id` 缺失与宽扫 `parent/subagents` 两处误报；③ 规避两处命名碰撞（`T5.2` `[host]` → `[multiplexer]`、`T2.2` `ToolkitSkillCommand` 避开 `007` `SkillCommand` 并统一真五态回灌 Web Console）；④ 补齐三处高危防回归约束（`T1.2` `SessionState.isRunning` 保 `MossHostWorkspace`、`T1.3` 三处统一 CLI FDA 探测口径、`T3.1` 拆开 `⌘P`/`⌘⇧P` 并在 `KeyPanel` 覆盖 Host 模式）；⑤ 更新 `T5.1` 裸 tmux 清单为 12 处裸调用 + 4 处 `.runner().run()` 逃逸口（含 `Socket::Isolated`）。
- G2-APPROVED 2026-12-09: 用户拍板 Q5=A（`[multiplexer]`）、Q6=A（三处统一 CLI FDA 口径）、Q7=A（全量 5 Phase × 12 Task 开工，agent-team 推进 Wave 1），切出 `feature/006-rex-ghostty-craft` 进入 S3/S4 实施（`T5.2` 保留 `T5.1` 后门控）。

- AMEND 2026-12-09: T1.1 Rex `.tab` 增补多主机防误投护栏（当 `remote of current session` 为 true 时自动回退 `new session running`，防本地路径发往远端 SSH 会话）；同期 T2.1/T4.1 独立评审 10/10 修复收口转 Done。
- T5.2-GATE-APPROVED 2026-12-10: 前 11/12 任务全部经独立评审闭环转 Done 后，用户拍板方案 A 开启完整 `T5.2`（实验性 `RexBackend` `[multiplexer]` + 中英文档同步 + R1 整迭代重型评审 + L3 收口）。
- R1 2026-12-10: 两位独立只读评审员完成整迭代重型审计（0 Critical / 8 Important / 12 Minor，6 大安全红线与零 PII 全通过）；全部 8 Important + 12 Minor 已在 `37f318e`（Rust）、`810ad06`（双语文档）、`7628f5f`（macOS）清零并通过串行全量 L3（106 Rust 测试二进制 + Doc-tests 全绿、1,154 Swift 测试全绿、0 warnings）。
- REPORT 2026-12-10: `.sdd/006-rex-ghostty-craft/reports/r1-full-iteration-review.md` — 完整 R1 整迭代重型评审、修复闭环与全量 L3 验证报告。

## 推进节奏

1. **Wave 1（立即并行，MVP + 核心底座）**：`T1.1`（Rex.app 终端）∥ `T1.2`（`needsYou` 分诊 + 技能 UI）∥ `T1.3`（拖拽图标授权）∥ `T2.1`（`watch.rs` + `events --follow` + `wait` + SSE 唤醒）∥ `T4.1`（零信任 `[restore]` + 沙箱探针）。*注：Rust 与 Swift 重构建串行错峰。*
2. **Wave 2（能力扩展与原生工艺）**：`T1.2` 绿后并行派 `T3.1`（全局命令面板）∥ `T4.3`（后台/subagent/cron 识别与大图标角标）；`T2.1` 绿后并行派 `T2.2`（`skill` 五态 + env + `whoami`）∥ `T3.2`（post-007 瘦身版零轮询加固）∥ `T4.2`（OSC 7501 状态分层）。
3. **Wave 3（架构解耦与收口）**：`T5.1`（收敛 12+4 裸 tmux + `HostBackend` / `TmuxBackend`）→ 经用户二次拍板后推进 `T5.2`（实验性 `RexBackend` + 中英文档 + R1 重型评审 + L3）。

## 开放问题

- 无未决设计问题（`T5.2` 保留在 `T5.1` 完成后的门控确认点）。

## 已定调（防翻案）

- 2026-12-04 用户拍板：Q1 = A（从干净 `main` 切 `feature/006-rex-ghostty-craft` 实施，未明示「开始」前不写代码）
- 2026-12-04 用户拍板：Q2 = A（`cc-moss-toolkit` 保留精简核心铁律与高频表 + 末尾引导 `cc-moss skill show`）
- 2026-12-04 用户拍板：Q3 = A（`T5.1` 必做，`T5.2` 实验性 `RexBackend` 作为 P5 门控任务，待深度体验 Rex 后确认）
- 2026-12-04 用户拍板：Q4 纳入 `T1.3`「拖拽 App / 二进制图标到系统设置完成权限配置」交互（学习 Rex Onboarding 体验）
- 2026-12-09 用户拍板：Q5 = A（`T5.2` 配置节改用 `[multiplexer] backend = "tmux" | "rex"`，避开 `007` `[host]`）
- 2026-12-09 用户拍板：Q6 = A（`T1.3` 三处权限 UI 统一以守护进程 CLI FDA `host check --json` 为准，拖拽指向规范 CLI 路径）
- 2026-12-09 用户拍板：Q7 = A（全量 5 Phase × 12 Task 立即以 agent-team 开工 Wave 1）
