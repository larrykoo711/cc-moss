# 代码锚点核实表（005-agy-support）

> 核实日期：2026-12-01（基线提交 `b0f562e`）。S3 写每个任务 spec 前如超过 7 天或主干大合入须重核。

| 区域 | 文件与行号 | 核实内容 | 核实日期 |
|---|---|---|---|
| Agent Trait | `crates/moss-core/src/agent/mod.rs:13-64` | `HookKind`（8 变体）与 `trait Agent { name, parse_hook }` | 2026-12-01 |
| Claude 适配器 | `crates/moss-core/src/agent/claude.rs:11-276` | `ClaudeAgent`、`live_sessions()`、`ProcessEntry`、`runs_a_session()`、`transcript_path()` | 2026-12-01 |
| Registry 写死 agent | `crates/moss-core/src/registry.rs:396-399, 1981, 2143` | `slots.agent` 列已存在，`INSERT` 硬编码 `'claude'` | 2026-12-01 |
| Registry 不变量 | `crates/moss-core/src/registry.rs:18, 95-111, 282-292, 2050-2129` | `SCHEMA_VERSION = 2`、Moss 只读门禁、`PostToolUse` 快速路径、`ensure_columns()` | 2026-12-01 |
| Event / Slot | `crates/moss-core/src/event.rs:36-123`、`slot.rs:39-79` | `Slot.agent` 已存在，`Event`/`Context` 缺 `agent` | 2026-12-01 |
| Config 白名单 | `crates/moss-core/src/config.rs:11-38, 126-154, 234-374` | `Config`、`MossConfig`、`KEYS`、`BOOL_KEYS`、`check_setting`/`get_setting`/`set_in_text` | 2026-12-01 |
| Claude Settings | `crates/moss-core/src/settings_json.rs:32-249` | `hook_command()`、`parse_command()`、`install()`/`uninstall()` | 2026-12-01 |
| 启动参数解析 | `crates/moss-core/src/launch_args.rs:9-562` | `option_arity`、`NEW_OWN_WITH_VALUE`、`normalize_new`、`is_headless`、`argv` | 2026-12-01 |
| Provider 隔离 | `crates/moss-core/src/provider.rs:21-95, 366-465` | `LaunchSource`、`settings_path`、`moss_settings` 均 Claude 专属 | 2026-12-01 |
| Transcript / Search | `crates/moss-core/src/transcript.rs:53-571`、`search.rs:49-70, 304` | Claude JSONL 解析与 FTS5 索引（`SCHEMA = 3`） | 2026-12-01 |
| 工作目录政策 | `crates/moss-core/src/working_directory.rs:287-382, 418-449` | `USER_CONFIG` 保护表、`accessible()` | 2026-12-01 |
| Moss 核心模块 | `crates/moss-core/src/moss/{mod,home,guard,keeper,inbox,reply,slash,account,act}.rs` | `Stored`/`Report`、`OWN_DIR = ".claude"`、`guard::decide`、`Keeper`、TUI 交互与动作协议 | 2026-12-01 |
| Pre-clap Hook 入口 | `crates/cc-moss/src/main.rs:606-638` | `normalize_new` 与 pre-clap `hook` 截获 | 2026-12-01 |
| Hook 调度 | `crates/cc-moss/src/cmd/hook.rs:42-241, 406-429` | 写死 `ClaudeAgent`、`CLAUDE_PID`、`caller()` | 2026-12-01 |
| 启动/恢复/重开/收编 | `crates/cc-moss/src/cmd/{launch,new,restore,restart,adopt,attach,process_identity}.rs` | 仅 `claude_bin()` 与 `TrustedClaude` | 2026-12-01 |
| 对账与选择器 | `crates/cc-moss/src/reconcile.rs:36-395`、`pick/source.rs:9-60` | `reconcile` 仅调 `claude::live_sessions`；`SlotRow` 未带 `agent` | 2026-12-01 |
| Moss 守护与动作 | `crates/cc-moss/src/cmd/moss.rs:29-258, 1090-2033`、`cmd/act.rs:38-53` | `Looker`、家目录铺设、13 项 `Action` 枚举 | 2026-12-01 |
| macOS 解码与设置 | `apps/macos/Sources/MossKit/{Snapshot,NewSession,MossStatus,RowActions}.swift`、`CCMoss/{SettingsView,MossSettings,Components,SessionForms,MossPage}.swift` | 解码缺 `agent`/`mode`；设置页缺默认 Agent、Moss 后端切换与管家/主人模式切换 | 2026-12-01 |
