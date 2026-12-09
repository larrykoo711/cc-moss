# 代码锚点核实账本（006-rex-ghostty-craft）

> 核实日期：`2026-12-04` · 基线分支：`feature/005-agy-support`（`51d6306`）
> S3 写 spec 前若距核实日期超过 7 天或主干合入涉及以下文件，须先重核并回填本表。

---

## 一、Rust Core（`crates/moss-core`）

| 锚点 | 文件与行号 | 现状职责 | 涉及任务 |
|---|---|---|---|
| `R-REG-STAMP` | `crates/moss-core/src/registry.rs:52-62,131-132` | `CHANGED_FILE = "registry.changed"` 与 `Drop` 写变更戳 | T2.1 |
| `R-REG-RO` | `crates/moss-core/src/registry.rs:138-155` | `Registry::open_read_only`（`SQLITE_OPEN_READ_ONLY`, `stamp: None`） | T2.1 |
| `R-REG-EV` | `crates/moss-core/src/registry.rs:1661-1756,2239-2248` | `events()`/`events_between()`/`slot_events()` 及 `events_slot(slot_id, seq)` 索引 | T2.1 |
| `R-REG-START` | `crates/moss-core/src/registry.rs:458-475` | `Event::Start` 懒生成 ULID `slot_id` | T2.2 |
| `R-REG-MIG` | `crates/moss-core/src/registry.rs:2200-2234,2271-2274` | `ensure_columns` 增量加列模式与 `tmux_*` 现有列 | T4.2, T5.1 |
| `R-SLOT` | `crates/moss-core/src/slot.rs:5-10,39-79,113-142` | `Status`、`Slot`（`busy`/`attention`/`end_reason`）、`effective_status_since` | T4.2 |
| `R-EVENT` | `crates/moss-core/src/event.rs:35-109` | `Event`、`AttentionReason`、`TmuxLoc` | T4.2, T5.1 |
| `R-CFG` | `crates/moss-core/src/config.rs:11-30,418-447` | `Config` 顶层表与 `KEYS` 列表（新增 `[restore]` / `[host]`） | T4.1, T5.1 |
| `R-LARGS` | `crates/moss-core/src/launch_args.rs:304-351,467-633` | Claude/AGY 参数白名单、`SECRET_HINTS` 与内核 argv 读取 | T4.1 |
| `R-WD` | `crates/moss-core/src/working_directory.rs:12-34,177-203,265-399` | 目录黑名单策略、canonicalize 与 TOCTOU `recheck()` | T4.1 |
| `R-INBOX` | `crates/moss-core/src/moss/inbox.rs:249-276,284-462` | `Pane` trait 与 ANSI 屏显启发式解析 | T4.2, T5.1 |
| `R-TMUX` | `crates/moss-core/src/tmux.rs:36-45,64-145,218-577` | `command()`、`Runner`、`Socket`、`Tmux<R>`、`locate()` | T5.1 |
| `R-AGY-SUB` | `crates/moss-core/src/agent/agy.rs:245,565` | `AgyConversationSummary` 已识别 `parent_id`/`nesting_depth`/`is_subagent` 与 `is_running()` | T4.3 |
| `R-CLAUDE-BG` | `crates/moss-core/src/agent/claude.rs:111-145` | 当前 `background` 仅表征 Claude supervisor fork，不含会话内后台任务/子代理/定时循环 | T4.3 |

## 二、Rust CLI（`crates/cc-moss`）

| 锚点 | 文件与行号 | 现状职责 | 涉及任务 |
|---|---|---|---|
| `C-MAIN` | `crates/cc-moss/src/main.rs:62-73,120-150,225-245` | `Events`/`Setup`/`Install`/`End` 子命令定义与派发 | T2.1, T2.2 |
| `C-EVENTS` | `crates/cc-moss/src/cmd/events.rs:14-67` | 一次性 `events` 查询与 schema-1 JSON 输出 | T2.1 |
| `C-SKILLS` | `crates/cc-moss/src/cmd/skills.rs:17-295` | `cc-moss-toolkit` 模板渲染、变更集计算与 `SkillHealth` | T2.2 |
| `C-SETUP` | `crates/cc-moss/src/cmd/setup.rs:50-84,97-105` | `--skills-only` / `--no-skills` 分支 | T2.2 |
| `C-DOCTOR` | `crates/cc-moss/src/cmd/doctor.rs:111,350-400` | `toolkit_skill_check` 与 `--fix` | T2.2, T4.1 |
| `C-NEW` | `crates/cc-moss/src/cmd/new.rs:87-106,114,148-180` | `launch_env`、UUID 生成、当前仅 `agy` 写 `CC_MOSS_SESSION_NAME` | T2.2, T5.1 |
| `C-RESTART` | `crates/cc-moss/src/cmd/restart.rs:108-124,168-248,834-875` | Claude/AGY 重启参数构造与内部轮询 `wait_for_start_in_pane` | T2.1, T2.2, T4.1 |
| `C-RESTORE` | `crates/cc-moss/src/cmd/restore.rs:244-294,700-838` | `PlanningChecks` 与 `Launcher::launch` 预检及二次核验 | T2.2, T4.1 |
| `C-HOOK` | `crates/cc-moss/src/cmd/hook.rs:270,468-478,544-546` | 环境变量读取与 `is_moss_start` 防继承护栏 | T2.2 |
| `C-LS` | `crates/cc-moss/src/cmd/ls.rs:80-89,224-260` | `ls --json` `capabilities` 与会话字段投影 | T4.2, T5.1 |
| `C-RECON` | `crates/cc-moss/src/reconcile.rs:80-103,123-355,445-459,739-850` | 状态对账、tmux 名称同步与活进程判定 | T4.2, T5.1 |
| `C-RAW-TMUX` | `cmd/send.rs:138-179`, `cmd/archive.rs:225`, `cmd/suggest.rs:45`, `cmd/moss.rs:1479`, `cmd/end.rs:64`, `cmd/act.rs:1492`, `cmd/checkup.rs:149` | 9 处绕过 `Tmux<R>` 的裸 `tmux` 调用点（Phase 5 首步收敛对象） | T5.1 |
| `C-TEST-BIN` | `crates/cc-moss/tests/common/mod.rs:13-61` | 隔离测试环境变量擦除清单（补 `CC_MOSS_SLOT_ID`、`CC_MOSS_SESSION_ID`） | T2.2 |

## 三、macOS App（`apps/macos/Sources/`）

| 锚点 | 文件与行号 | 现状职责 | 涉及任务 |
|---|---|---|---|
| `M-TERM` | `apps/macos/Sources/MossKit/Terminal.swift:4-54` | 终端枚举、bundle ID、displayName、tab 支持判定 | T1.1 |
| `M-LPLAN` | `apps/macos/Sources/MossKit/LaunchPlan.swift:100-207` | 各终端 AppleScript / CLI 启动方案生成 | T1.1 |
| `M-PERM` | `apps/macos/Sources/MossKit/Permissions.swift:48-59` | 终端自动化权限推导 `PermissionNeeds.automation` | T1.1 |
| `M-SSTATE` | `apps/macos/Sources/MossKit/SessionState.swift:4-40` | 会话 UI 状态分类（`busy ? .working : .waiting` 忽略 `attention` 的缺陷点） | T1.2 |
| `M-FILTER` | `apps/macos/Sources/MossKit/Filter.swift:36-52` | `StateCounts` 与筛选条计数 | T1.2 |
| `M-LIST` | `apps/macos/Sources/MossKit/SessionList.swift:74-102` + `Grouping.swift:36-56` | 列表分组结构与排序规则 | T1.2 |
| `M-INST` | `apps/macos/Sources/MossKit/InstallPlan.swift:84-90,130-142` | `InstallPlan.shown` 硬编码 4 项（漏 `"skills"`） | T1.2 |
| `M-WELC` | `apps/macos/Sources/CCMoss/WelcomeView.swift:253-289` | 欢迎页终端组件清单、权限引导与安装按钮 | T1.2, T1.3 |
| `M-HOSTSHEET` | `apps/macos/Sources/CCMoss/HostModeSetupSheet.swift:47-120` | 主人模式准入弹窗（完全磁盘访问引导落点） | T1.3 |
| `M-PERMS-UI` | `apps/macos/Sources/CCMoss/PermissionsSettings.swift:59-175` | 设置 › 权限页（辅助功能 / 完全磁盘访问 / 自动化引导） | T1.3 |
| `M-SETT` | `apps/macos/Sources/CCMoss/SettingsView.swift:71-72,579-616,773-778` | 设置搜索关键词与通用/关于区行定义 | T1.1, T1.2 |
| `M-PANEL` | `apps/macos/Sources/CCMoss/PanelView.swift:279-307,753-852,942-964` | 快捷键监听位置、`commandK()` 与 `appSections` | T3.1 |
| `M-DROP` | `apps/macos/Sources/CCMoss/TerminalViews.swift:387-525` + `Components.swift:563-630` | 可复用可搜索 `DropdownList` 与当前静态 `ActionsMenu` | T3.1 |
| `M-QUEUE` | `apps/macos/Sources/CCMoss/QueueViews.swift:19-29,137,157-190` | 队列页与导航栏（未挂面板快捷键） | T3.1 |
| `M-APPMOD` | `apps/macos/Sources/CCMoss/AppModel.swift:544-644` + `MossModel.swift:18-29` | FSEvents 触发刷新扇出与串行 `readMoss()` | T3.2 |
| `M-FEED` | `apps/macos/Sources/CCMoss/EventFeed.swift:31-64` | 事件流拉取逻辑 | T3.2 |
| `M-OPENER` | `apps/macos/Sources/CCMoss/Opener.swift:193-251` | 无超时保护的 `runBlocking` | T3.2 |
| `M-HOTKEY` | `apps/macos/Sources/CCMoss/HotKeyCenter.swift:146-171` | 授权后未停表的 2s `trustTimer` | T3.2 |
| `M-ROW-ICON` | `apps/macos/Sources/CCMoss/Components.swift:391-420` | `SessionRow.stateIcon`（`24×24` 状态大图标瓦片，右下角重叠小角标落点） | T4.3 |
