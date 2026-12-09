# 现状基线盘点（006-rex-ghostty-craft）

> 核实日期：`2026-12-04` · 覆盖范围：`crates/moss-core`、`crates/cc-moss`、`apps/macos/Sources/`
> 判定三档：`✅生效`（已有完整实现并接入主链路） · `⚠️未接通`（底座或局部已存在，缺关键闭环或存在边界缺陷） · `❌没有`（完全缺失）

---

## 一、Rust Core & CLI 基线（`crates/moss-core` + `crates/cc-moss`）

| 能力 | 状态 | 代码证据（`file:line`） | 关键缺口 |
|---|---|---|---|
| **1a. 事件存储与变更通知** | `✅生效` | `crates/moss-core/src/registry.rs:52-62,138-155,1661-1756,2239-2248`<br>`crates/cc-moss/src/cmd/events.rs:14-67` | 仅有一次性拉取（`--since` / `--limit` 输出 JSON 对象）；缺少 `--follow` 实时 NDJSON 流与 `--slot <target>` 过滤 |
| **1b. 同步等待原语 `cc-moss wait`** | `❌没有` | 仅内部 50ms 轮询 `cmd/restart.rs:834-875` 与 `moss act --wait`（`main.rs:623`） | 无面向 Leader Agent 的 `cc-moss wait <target> --until idle\|stopped\|attention\|any --timeout Ns --json` |
| **2a. 内置 Skill 生命周期** | `⚠️未接通` | `crates/cc-moss/src/cmd/skills.rs:17-295`<br>`crates/cc-moss/src/cmd/setup.rs:50-84`<br>`crates/cc-moss/src/cmd/doctor.rs:350-400`<br>`crates/cc-moss/templates/skills/cc-moss-toolkit/SKILL.md:1-57` | 无独立 `cc-moss skill {setup,status,show,remove}` 子命令；`SkillHealth` 合并了 `missing`/`outdated`，缺少按目标拆分的五态（`current\|outdated\|missing\|foreign\|unsupported`）与 JSON 输出；模板为全量副本而非指向 `skill show` 的薄壳模式 |
| **2b. 会话自省与环境变量注入** | `⚠️未接通` | `cmd/new.rs:150-180`（仅 `agy` 在 `:168` 注入 `CC_MOSS_SESSION_NAME`）<br>`cmd/restart.rs:108-124,187,217-248`<br>`cmd/hook.rs:270,544-546`<br>`moss-core/src/registry.rs:458-475` | 全链路缺失 `CC_MOSS_SLOT_ID`（`slot_id` 仅在首次 hook 懒生成）；Claude 启动未注入 `CC_MOSS_SESSION_NAME`；无 `cc-moss whoami --json` |
| **3a. 启动参数持久化与过滤白名单** | `✅生效` | `crates/moss-core/src/launch_args.rs:304-351,467-633`<br>`crates/cc-moss/src/cmd/restart.rs:108-124,192,233` | 白名单与 `SECRET_HINTS` 硬编码；不支持用户通过 `config.toml` 配置 `extra_keep_flags` / `drop_flags` |
| **3b. 零信任 `[restore]` 规则与外部沙箱探测** | `⚠️未接通` / `❌没有` | `crates/moss-core/src/working_directory.rs:177-203,265-399`<br>`crates/moss-core/src/config.rs:11-30`<br>`crates/cc-moss/src/cmd/restore.rs:244-294,700-838` | 已有系统/配置目录黑名单与 inode TOCTOU `recheck()`，但 `config.rs` 无 `[restore]` 段（无 `allowed_dirs`/`denied_dirs`/`bypass_policy`）；无容器/外部沙箱探测 |
| **4. 协议优先状态层（OSC 7501）** | `❌没有` | `crates/moss-core/src/slot.rs:5-10,39-79`<br>`crates/moss-core/src/event.rs:35-101`<br>`crates/cc-moss/src/reconcile.rs:80-103,456-459,739-742,838-850`<br>`crates/moss-core/src/moss/inbox.rs:284-462` | 状态分散在 `busy: bool`、`attention: Option<String>`、`transcript::turn_open` 与 ANSI 屏显抓取；无统一 `ActivityState`、无 `StatusSource` 优先级、无 OSC 7501 解析器与存储列 |
| **5. 可插拔宿主复用器（`HostBackend`）** | `❌没有` | `crates/moss-core/src/tmux.rs:36-45,64-145,218-577`<br>全仓 16 个文件共约 32 处 `tmux` 调用点（含 9 处绕过 `Tmux<R>` 裸调命令） | `TmuxLoc` 固化于 SQLite 4 列与 JSON；无 `HostBackend` trait；无法接入 `rex` 作为可选宿主后端 |

---

## 二、macOS Native App 基线（`apps/macos/Sources/`）

| 能力 | 状态 | 代码证据（`file:line`） | 关键缺口 |
|---|---|---|---|
| **6. 终端 App 支持（接入 Rex.app）** | `❌没有`（Rex）<br>`✅生效`（6 款） | `MossKit/Terminal.swift:4-54`<br>`MossKit/LaunchPlan.swift:100-207`<br>`MossKit/Permissions.swift:48-59`<br>`CCMoss/Opener.swift:7-16,133-189` | 支持 Terminal/Ghostty/iTerm2/WezTerm/Kitty/Alacritty；未接入 `Rex.app`（`com.superlogical.rex`，自带 `Rex.sdef` 原生 `run command` 与 `new session running`） |
| **7. 活动优先注意力分诊** | `⚠️未接通` | `MossKit/IconState.swift:6-8,24-37,55-62`<br>`MossKit/SessionState.swift:4-40`<br>`MossKit/Filter.swift:36-52`<br>`MossKit/Grouping.swift:36-56`<br>`MossKit/SessionList.swift:74-102`<br>`CCMoss/Components.swift:20-27,391-419` | **存在分类缺陷**：`Session.state` 在 `status=="running"` 时只看 `busy ? .working : .waiting`，导致 `busy=true && attention="permission"` 被错算进「在忙」而非「需要你」；列表纯按目录+时间倒序，阻塞会话会沉底；缺少按 `permission/question/input` 细分的「需要你」置顶分诊区 |
| **8. 键盘优先与统一命令面板** | `⚠️未接通` | `CCMoss/PanelView.swift:279-307,753-852,942-964`<br>`CCMoss/Components.swift:563-630`<br>`CCMoss/TerminalViews.swift:387-525`（`DropdownList`）<br>`CCMoss/QueueViews.swift:19-29,137,157-190` | 已有 `⌘K` 与可复用的可搜索 `DropdownList`，但 `ActionsMenu` **不可搜索**且只覆盖单会话/App 其一；快捷键仅绑在搜索框，在 `QueuePage`/`ReplyLineView` 失活；缺全局 `⌘⇧P` 跨范围动作面板 |
| **9. 主线程零阻塞与事件驱动刷新** | `✅生效`（核心 I/O）<br>`⚠️未接通`（轮询扇出） | `MossKit/Runner.swift:56-114`<br>`MossKit/Watcher.swift:9-154`<br>`CCMoss/AppModel.swift:544-644`<br>`CCMoss/MossModel.swift:18-29`<br>`CCMoss/EventFeed.swift:31-64`<br>`CCMoss/Opener.swift:193-251`<br>`CCMoss/HotKeyCenter.swift:146-171` | 单次 `registry.changed` 扇出 5 进程（且 `MossModel.readMoss` 串行跑 `mossStatus` → `mossChat`）；多页保留 2.5–10s 定时轮询；`HotKeyCenter.trustTimer` (2s) 授权后永不停止；`Opener.runBlocking` 无超时保护 |
| **10. Agent Toolkit Skill UI 暴露** | `❌没有`（UI）<br>`✅生效`（CLI） | `crates/cc-moss/src/cmd/install.rs:291-293,597`<br>`MossKit/InstallPlan.swift:84-90`<br>`CCMoss/WelcomeView.swift:253-289`<br>`CCMoss/SettingsView.swift:579-616` | CLI `install --dry-run --json` 已返回 `part: "skills"`，但 `InstallPlan.shown` 硬编码 4 项将其过滤，欢迎页与设置页均无状态显示与一键刷新按钮 |
| **11. 会话活跃子任务识别与角标展示（后台进程 / subagent / cron）** | `❌没有` | `moss-core/src/agent/claude.rs:111-145`（仅识别 Claude 托管的 `background` fork，不含会话内后台进程/子代理/定时任务）<br>`moss-core/src/agent/agy.rs:245,565`（已解析 `is_subagent` 与 `parent_id`，但仅用于跳过登记、未统计到父槽位）<br>`CCMoss/Components.swift:391-420`（`SessionRow.stateIcon` 无角标叠加） | 无法识别运行中会话是否还挂着后台命令进程、活跃 subagent 或 cron/loop 定时任务；主会话看似 idle 时用户误判可安全回收，且 `24×24` 状态大图标缺少叠加小角标提示 |
