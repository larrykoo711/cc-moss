# 代码锚点核实账本（006-rex-ghostty-craft）

> 首次核实：`2026-12-04`（`feature/005-agy-support @ 51d6306`）
> **最新全量重核：`2026-12-09` · 基线分支：`main`（`88bafa7`，`007-moss-kube-agent` 合入并归档后）**
> S3 写 spec 前若距核实日期超过 7 天或主干合入涉及以下文件，须先重核并回填本表。

---

## 一、Rust Core（`crates/moss-core`）

| 锚点 | 文件与行号（`88bafa7`） | 现状职责与 `007` 后变化 | 涉及任务 |
|---|---|---|---|
| `R-REG-STAMP` | `crates/moss-core/src/registry.rs:52-62,131-132` | `CHANGED_FILE = "registry.changed"` 与 `Drop` 写变更戳（无漂移） | T2.1 |
| `R-REG-RO` | `crates/moss-core/src/registry.rs:138-155` | `Registry::open_read_only`（`SQLITE_OPEN_READ_ONLY`, `stamp: None`，无漂移） | T2.1 |
| `R-REG-EV` | `crates/moss-core/src/registry.rs:1676-1771,2252-2264` | `events()`/`:1676-1703`、`events_between()`/`:1707-1723`、`slot_events()`/`:1726-1741`、`last_event_seq()`/`:1746-1771`、`events_slot` 索引 `:2261`（较 12-04 漂移 +15/+13 行） | T2.1 |
| `R-REG-START` | `crates/moss-core/src/registry.rs:458-475` | `Event::Start` 懒生成 ULID `slot_id`（无漂移） | T2.2 |
| `R-REG-MIG` | `crates/moss-core/src/registry.rs:2187-2266,2286-2289` | `ensure_columns`（007 新增 `api_results.model_evidence` 迁移 `:2196-2213`），`slots` 加列循环 `:2215-2249`，`tmux_*` 列 `:2286-2289` | T4.2, T5.1 |
| `R-SLOT` | `crates/moss-core/src/slot.rs:5-10,39-79,113-142` | `Status`、`Slot`（`busy`/`attention`/`end_reason`）、`effective_status_since`（无漂移） | T4.2, T4.3 |
| `R-EVENT` | `crates/moss-core/src/event.rs:35-109` | `Event`（`:35-68`）、`AttentionReason`（`:86-101`）、`TmuxLoc`（`:103-109`，无漂移） | T4.2, T5.1 |
| `R-CFG` | `crates/moss-core/src/config.rs:11-31,224-244,522-557` | **重大变化**：007 占用 `host: HostConfig`（`:22,224-244`）与 `slack`/`web`，`KEYS` 扩至 34 项（`:522-557`）；仍无 `[restore]`；T5.2 须改用 `[multiplexer]` | T4.1, T5.2 |
| `R-LARGS` | `crates/moss-core/src/launch_args.rs:304-351,467-641` | `SECRET_HINTS`（`:314`）、Claude 白名单（`:318-351`）、`argv`（`:467-557`）、`agy_filter_args`（`:591-636`） | T4.1 |
| `R-WD` | `crates/moss-core/src/working_directory.rs:12-34,177-203,265-399` | 目录黑名单策略、canonicalize 与 TOCTOU `recheck()`（无漂移） | T4.1 |
| `R-INBOX` | `crates/moss-core/src/moss/inbox.rs:372-399,406-708` | **+123 行漂移**：`Pane` trait（`:372-399`）与 ANSI 屏显启发式解析（`:406-708`） | T4.2, T5.1 |
| `R-PROGRESS` | `crates/moss-core/src/moss/progress.rs:53-66` + `transcript.rs:100-113` | **007 新增**：Moss/Slack 回合内 `TurnPhase` 与 `TranscriptActivity`（与 `ActivityState` 保持解耦；`Heuristic` 层可复用 `transcript::latest_activity`） | T4.2 |
| `R-TMUX` | `crates/moss-core/src/tmux.rs:36-45,64-145,219-577` | `command()`、`Runner`、`Socket`、`Tmux<R>`、`locate()`（无漂移；T5.1 增 `Socket::Isolated` 与类型化方法） | T5.1 |
| `R-AGY-SUB` | `crates/moss-core/src/agent/agy.rs:231-252,569-585` | SQL 读 `parent_id`/`nesting_depth`（`:569-570`）并算 `is_subagent`（`:584`），但 **未把 `parent_id` 存为结构体字段**（T4.3 须补 `pub parent_id: Option<String>`） | T4.3 |
| `R-CLAUDE-BG` | `crates/moss-core/src/agent/claude.rs:111-148,201-212` | 仅表征 Claude supervisor `background` fork，不含会话内后台子进程/子代理/定时循环 | T4.3 |

---

## 二、Rust CLI（`crates/cc-moss`）

| 锚点 | 文件与行号（`88bafa7`） | 现状职责与 `007` 后变化 | 涉及任务 |
|---|---|---|---|
| `C-MAIN` | `crates/cc-moss/src/main.rs:62-73,104-153,250-260,393-396,747-751,992-1073` | **重大扩增（2123 行）**：007 新增 `Command::Host`（`:393-396`）与 `MossCommand::Skill` / `enum SkillCommand`（`:747-751,992-1073`）；`Setup` `:104-129`，`Install` `:131-153`，`End` `:250-260` | T2.1, T2.2 |
| `C-EVENTS` | `crates/cc-moss/src/cmd/events.rs:14-70` | 007 在 `:15-17` 增加 worker/subtask 拒访护栏；`:20` 仍用 `Registry::open`（扩展 `--follow` 时须保留护栏并切到 `open_read_only`） | T2.1 |
| `C-SSE` | `crates/cc-moss/src/cmd/web/api_switches_sse.rs:370-489` | **007 新增**：Web Console SSE 循环（`:429-486`），当前 200ms/2s 轮询且未监听 `registry.changed`；可复用 `watch.rs` 加速唤醒 | T2.1 |
| `C-SKILLS` | `crates/cc-moss/src/cmd/skills.rs:17-299` | 全局 `cc-moss-toolkit` 模板、4 态 `SkillHealth`（`:260-272`）与 `health()`（`:274-299`） | T2.2 |
| `C-MOSS-SKILL` | `crates/cc-moss/src/cmd/skill.rs:31-185` | **007 新增**：`cc-moss moss skill`（Owner `skills-user/` 自演化技能），与顶层 `cc-moss skill` 职责隔离 | T2.2 |
| `C-WEB-SKILLS` | `crates/cc-moss/src/cmd/web/api_audit_skills.rs:731-815,1124-1177` | **007 新增（事实纠偏）**：调旧 `global_skills::health()` 压扁为 `"active"`/`"outdated"` 且丢缺失项；T2.2 下沉五态后同步复用 | T2.2 |
| `C-SETUP` | `crates/cc-moss/src/cmd/setup.rs:50-84,97-105` | `--skills-only` / `--no-skills` 分支（无漂移） | T2.2 |
| `C-DOCTOR` | `crates/cc-moss/src/cmd/doctor.rs:111-116,349-400,1383-1395` | `toolkit_skill_check`、外部沙箱暴露点与 `tmux_version`（`:1383-1395`） | T2.2, T4.1, T5.1 |
| `C-NEW` | `crates/cc-moss/src/cmd/new.rs:87-116,124,158-190` | `launch_env`（`:96-106` `Agy` 剥 `SSH_*`）、UUID `:124`、仅 `Agy` 注入 `CC_MOSS_SESSION_NAME`（`:178`） | T2.2, T5.1 |
| `C-RESTART` | `crates/cc-moss/src/cmd/restart.rs:108-124,178-236,863-937,1181` | 参数构造、`agy_resume_argv`（`:178-236`）、50ms 轮询 `wait_for_start_in_pane`（`:867-937`）、`.runner().run`（`:1181`） | T2.1, T2.2, T4.1, T5.1 |
| `C-RESTORE` | `crates/cc-moss/src/cmd/restore.rs:245-300,706-860` | `PlanningChecks`（`:245-266`）与 `Launcher::launch`（`:706-860`） | T2.2, T4.1 |
| `C-HOST-BOOT` | `crates/cc-moss/src/cmd/host.rs:1108-1310` | **007 新增**：`BootRecovery`（`select_boot_restore_slots` `:1258-1293`、`restore_slot_via_cli` `:1295-1310`），须前置过滤 `[restore]` 被拒目录 | T4.1 |
| `C-HOOK` | `crates/cc-moss/src/cmd/hook.rs:270-275,468-478,561-563` | 环境变量读取与 `is_moss_start`（`:561-563`） | T2.2 |
| `C-LS` | `crates/cc-moss/src/cmd/ls.rs:89-94,230-266` | `capabilities`（`:90`）与 `to_json`（`:230-266`；`activity` 与 `active_tasks` 增量输出点） | T4.2, T4.3, T5.1 |
| `C-RECON` | `crates/cc-moss/src/reconcile.rs:84-107,123-395,444-530,705-899,992` | 状态对账、`sync_tmux_marks`（`:444-530`）、活进程判定与 2 处 `.runner().run`（`:233,:992`） | T4.2, T4.3, T5.1 |
| `C-PROACTIVE-SUB` | `crates/cc-moss/src/cmd/proactive.rs:695-791` | **007 新增**：Claude `subagents/*.jsonl` 与 AGY `conversation_summaries.db` 活跃子代理 `bool` 探针（含 2 处误报隐患，T4.3 抽至 `moss-core` 并修复） | T4.3 |
| `C-RAW-TMUX` | **12 处裸调用（10 文件）**：`cmd/end.rs:64`, `cmd/attach.rs:98,110`, `cmd/send.rs:179`, `cmd/suggest.rs:45`, `cmd/checkup.rs:149`, `cmd/doctor.rs:1384`, `cmd/archive.rs:235`, `cmd/act.rs:1909`, `cmd/moss.rs:616,1664,1802`<br>**+ 4 处 `.runner().run` 逃逸口**：`cmd/launch.rs:160`, `cmd/restart.rs:1181`, `reconcile.rs:233,992` | 生产代码全量裸 tmux 收敛清单（注：`moss.rs:616` 被 `moss_worker.rs` ×5 调用，`moss.rs:1802` 被 `proactive.rs:683` 复用；隔离测试夹具 18 处除外） | T5.1 |
| `C-TEST-BIN` | `crates/cc-moss/tests/common/mod.rs:13-61` | 隔离测试环境变量擦除清单（补 `CC_MOSS_SLOT_ID`/`CC_MOSS_SESSION_ID`/`CC_MOSS_ROLE`/`CC_MOSS_SUBTASK`） | T2.2 |

---

## 三、macOS App（`apps/macos/Sources/`）

| 锚点 | 文件与行号（`88bafa7`） | 现状职责与 `007` 后变化 | 涉及任务 |
|---|---|---|---|
| `M-TERM` | `apps/macos/Sources/MossKit/Terminal.swift:4-54` | 6 终端枚举、bundle ID、displayName、tab 支持判定（无漂移） | T1.1 |
| `M-LPLAN` | `apps/macos/Sources/MossKit/LaunchPlan.swift:100-207` | 6 终端 AppleScript/CLI 启动方案生成（无漂移） | T1.1 |
| `M-PERM` | `apps/macos/Sources/MossKit/Permissions.swift:48-59,72-83` | `PermissionNeeds.automation`（`:48-59`）；007 新增 `PermissionSummary.attention` 含 `fullDiskAccess` 与 `documentsAccess`（`:72-83`） | T1.1, T1.3 |
| `M-SSTATE` | `apps/macos/Sources/MossKit/SessionState.swift:4-40` + `Adopt.swift:21-22` | `SessionState` 缺陷仍在（`:36` 忽略 `attention`）；`Adopt.swift:21-22` 同源顺序缺陷 | T1.2 |
| `M-HOSTWS` | `apps/macos/Sources/CCMoss/MossHostWorkspace.swift:21-40` | **007 新增（高危）**：`:22` 用 `state == .working \|\| state == .waiting` 算 `liveSessions` 再算 `waitingCount`；须随 `SessionState.isRunning` 同步改（另有 11 处同类调用点） | T1.2, T3.1 |
| `M-FILTER` | `apps/macos/Sources/MossKit/Filter.swift:36-52` | `StateCounts` 与筛选条计数（无漂移，仍缺 `needsYou`） | T1.2 |
| `M-LIST` | `apps/macos/Sources/MossKit/SessionList.swift:74-102` + `Grouping.swift:36-56` | 列表分组与排序规则（无漂移，仍缺置顶分诊区） | T1.2 |
| `M-INST` | `apps/macos/Sources/MossKit/InstallPlan.swift:84-90,130-142` | `InstallPlan.shown`（`:85`）仍过滤 `"skills"`（CLI `install.rs:598` 已输出） | T1.2 |
| `M-WELC` | `apps/macos/Sources/CCMoss/WelcomeView.swift:84-90,253-290,595-598,889-915,970-1017` | `parts`（`:253-258`）缺 `"skills"`；`.shortcut`（`:889-915`）与 Host FDA 卡片（`:970-993`，仅查 GUI `FullDiskAccess.statusAsync()`） | T1.2, T1.3 |
| `M-HOSTSHEET` | `apps/macos/Sources/CCMoss/HostModeSetupSheet.swift:48-85,120-223,360-407` + `MossKit/HostReadiness.swift:474-482` | 主人模式准入弹窗（2.5s 轮询 `:72-81`，`.fullDiskAccess` 按钮 `:202-206`）；优先用 CLI `host check --json` 探测 FDA | T1.3, T3.2 |
| `M-PERMS-UI` | `apps/macos/Sources/CCMoss/PermissionsSettings.swift:10-177,191-358` | 007 扩张为 3 张卡片（System / Host & Files / Automation），TCC 探针已异步化（`:59-72,107-116`），FDA 仍仅查 GUI App | T1.3 |
| `M-SETT` | `apps/macos/Sources/CCMoss/SettingsView.swift:71-72,84-86,579-616,690-726,773-778` | `.general` 关键词（`:71-72`）与 `GeneralSettings`（`:579-616`）仍缺 `"rex"` 与助手内置技能行 | T1.1, T1.2 |
| `M-PANEL` | `apps/macos/Sources/CCMoss/PanelView.swift:49-59,120-123,296-336,783-823,876-882,1003-1026,1069-1170` | **行号大漂移**：休眠门控 `:49-59`、`searchBar` `:296-336`、`appSections` `:783-823`、`commandK()` `:876-882`、`shortcut()` `:1003-1026`（`:1008` `case "p"` 吞 `⌘⇧P`）、`ReplyLineView` `:1069-1170` | T3.1 |
| `M-KEYPANEL` | `apps/macos/Sources/CCMoss/StatusItem.swift:59-75,221` | `KeyPanel`（`:59-75`，T3.1 根级快捷键拦截落点）与 `hibernateWhenHidden: true`（`:221`） | T3.1, T3.2 |
| `M-DROP` | `apps/macos/Sources/CCMoss/TerminalViews.swift:387-525` + `Components.swift:563-662` | 可搜索 `DropdownList`（`:387-525`）与静态 `ActionsMenu`（`:563-662`，含 `blocksInteraction`） | T3.1 |
| `M-QUEUE` | `apps/macos/Sources/CCMoss/QueueViews.swift:10-89,112-216,223-321` | `NavRail`（`:10-89`，含 `⌘1/2/3/O`，`:47` 齿轮未绑 `key:`）、`RailButton`（`:112-216`）、`QueuePage`（`:223-321`） | T3.1 |
| `M-APPMOD` | `apps/macos/Sources/CCMoss/AppModel.swift:553-756` + `MossModel.swift:10-87` + `MossKit/{StateChange,MossReadPolicy}.swift` | **007 架构升级**：三通道 FSEvents + `MossReadPolicy` + `load()` 并行 `asks+moss` 已落地；剩余 `readMoss()`（`:32-87`）按 `prePlan.chat` 条件并行化 | T3.2 |
| `M-MOSS-SET` | `apps/macos/Sources/CCMoss/MossSettings.swift:48-58,283-294,328-329,378,409-410,465-466,491-492` + `SlackSettingsView.swift:110-122` | `MossCard` 仍重复 fork `client.mossStatus()`（应统一单飞至 `model.refreshMossStatus()`）；`SlackSettingsView` 10s 轮询失焦可暂停 | T3.2 |
| `M-FEED` | `apps/macos/Sources/CCMoss/EventFeed.swift:31-64` | 仍一次性调 `client.events(since:)`，未接 `events --follow --json` | T3.2 |
| `M-OPENER` | `apps/macos/Sources/CCMoss/Opener.swift:193-251` | 串行 `cc-moss.opener` 队列上 `runBlocking` 仍无 15s 超时保护 | T3.2 |
| `M-HOTKEY` | `apps/macos/Sources/CCMoss/HotKeyCenter.swift:89-103,146-171` | `trustTimer`（2s，`:146-171`）授权后永不停表；`forgetStaleAccessibility`（`:89-103`）主线程同步 `tccutil` | T3.2 |
| `M-ROW-ICON` | `apps/macos/Sources/CCMoss/Components.swift:391-419` + `Theme.swift:63-134` | `SessionRow.stateIcon`（`24×24`，`48pt` 行内上下 `12pt`/右 `10pt` 余量，右下角 `10–11pt` 镂空角标零裁切） | T4.3 |
| `M-SNAP` | `apps/macos/Sources/MossKit/Snapshot.swift:5-106` | schema 1，`convertFromSnakeCase`，`Session.init(from:)`（`:78-105`）增量解析 `activeTasks: ActiveTasks?` 落点 | T4.3 |
