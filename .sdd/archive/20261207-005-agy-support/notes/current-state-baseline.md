# 现状基线盘点（005-agy-support）

> 核实日期：2026-12-01（基线提交 `b0f562e`，代码等价于 `v0.3.17` `b17e8ba`）。
> 三档判定：✅ 已抽象可直接复用 · ⚠️ 硬编码 Claude 需扩展 · ❌ 缺失。

## 一、核心库 `crates/moss-core/src/`

| 子系统 | 状态 | 关键现状（带 file:line） |
|---|---|---|
| Agent 抽象 | ⚠️ | `agent/mod.rs:3-64` 仅有 `ClaudeAgent` 与 8 变体 `HookKind`；未抽象二进制发现、配置目录、存活探针、transcript、启动/恢复参数与 settings 编辑 |
| 登记表与槽位 | ⚠️ | `registry.rs:2143` `slots` 表已有 `agent TEXT NOT NULL`，`slot.rs:41` 已有 `Slot.agent`；但 `registry.rs:396-399` `INSERT` 硬编码 `'claude'`；`event.rs:36-123` 未携带 `agent`；`backfill_names()`（`L770-803`）与 `never_spoke()`（`L1722-1750`）无条件读 Claude JSONL |
| 配置系统 | ⚠️ / ❌ | `config.rs:11-38, 126-154, 234-345` 仅含 `claude` 与 `moss.{enabled,digest,actions,daily_checkup,daily_brief,search_history}`；缺 `[agy]`、`sessions.default_agent`、`moss.agent`、`moss.mode` |
| Hooks 安装 | ⚠️ | `settings_json.rs:32-249` 仅处理 Claude `~/.claude/settings.json`，`hook_command` 不带 `--agent`；缺 `agy` `~/.gemini/config/hooks.json` 合并读写模块 |
| 启动参数与白名单 | ⚠️ | `launch_args.rs:9-461` 选项表与 `normalize_new()`（`L386-440`）均为 Claude 专属、未含 `--agent`；`argv()`/`exact_argv()`（`L467-562`）可复用 ✅ |
| Provider / LaunchSource | ⚠️ | `provider.rs:21-465` 全为 Anthropic / `CLAUDE_CONFIG_DIR` 专属；`agy` 会话必须绕过 Claude `LaunchSource::Unknown` 阻断 |
| Transcript & 全文搜索 | ⚠️ | `transcript.rs:53-555` 与 `search.rs:49-70, 304` 仅解析 Claude JSONL；FTS5 trigram 索引、250ms 切片与 `redact_kept` 脱敏可复用 ✅ |
| 恢复规划 / 进程判活 / 持久绑定 | ✅ | `restore.rs:37-167`、`proc.rs:1-515`、`process_binding.rs:1-285` 已与具体 agent 解耦 |
| 工作目录安全边界 | ⚠️ | `working_directory.rs:287-382` `USER_CONFIG` 保护 `.claude` 等目录，未包含 `.gemini` |
| Moss 状态 / 家目录 / 护栏 | ⚠️ / ❌ | `moss/mod.rs:57-198` `Stored`/`Report` 无 `agent`/`mode`；`moss/home.rs:37-206, 395` 硬编码 `.claude/` 与 `"Claude Code account"`；`moss/guard.rs:38-298` 仅认 Claude 工具名且无 `steward`/`host` 分档；`moss/inbox.rs`、`reply.rs`、`slash.rs`、`account.rs` 硬编码 Claude TUI 与账号；`keeper.rs`/`act.rs`/`chat.rs`/`digest.rs` 可复用 ✅ |

## 二、CLI 与守护进程 `crates/cc-moss/src/`

| 子系统 | 状态 | 关键现状（带 file:line） |
|---|---|---|
| 命令入口 & Pre-clap Hook | ⚠️ | `main.rs:75-117, 353-357, 476-566, 606-638`：`new`/`setup` 无 `--agent`；pre-clap `hook` 仅读 `argv[2]`，未解析 `--agent` |
| Hook 接入与代答 | ⚠️ | `cmd/hook.rs:76-146, 219-241, 406-429` 写死 `ClaudeAgent`、`CLAUDE_PID`、`claude::runs_a_session`、`CLAUDE_CODE_*`；`cmd/ask_hook.rs:27-56` 仅处理 Claude `AskUserQuestion` |
| 安装与体检 | ⚠️ | `cmd/setup.rs:71-379`、`cmd/install.rs:265-283, 550-558`、`cmd/doctor.rs:36-431` 仅覆盖 Claude；缺 `agy` hooks 安装、二进制体检与 TCC `readdir` 探针 |
| 会话生命周期命令 | ⚠️ | `cmd/launch.rs:42-82` 仅 `claude_bin()`；`new.rs:55-129`、`restore.rs:268-787`、`restart.rs:108-597`、`adopt.rs:152-229`、`attach.rs:27-56`、`process_identity.rs:12-169` 全写死 Claude |
| 列表 / 搜索 / 选择器 / 对账 | ⚠️ | `ls.rs:213` JSON 已输出 `"agent"` ✅，表格未展示；`reconcile.rs:36-395` 无条件用 `claude agents` 与 Claude sessions 文件核对（会误伤 `agy` 会话）；`pick/source.rs:9-60` 丢弃 `slot.agent` |
| 守护进程与 Moss 监管 | ⚠️ / ❌ | `cmd/moss.rs:29-258, 1050-2033` 写死 Claude 模板、`.claude/settings.json` 与启动参数；`Looker` 无 `(agent, mode)` 漂移检测与互斥停旧启新；`cmd/act.rs:38-53` 缺 `inspect`/`restart`/`restart-cancel`/`adopt`/`unarchive`/`send`/`note` |

## 三、macOS 状态栏 App `apps/macos/Sources/`

| 子系统 | 状态 | 关键现状（带 file:line） |
|---|---|---|
| 数据解码与命令客户端 | ⚠️ / ✅ | `MossKit/Snapshot.swift:5-99` 未解码 `"agent"`；`MossKit/NewSession.swift:53-144` 不传 `--agent`；`MossKit/MossStatus.swift:5-98` 无 `agent`/`mode`/`tcc`；`Client.swift:68-75` 与 `LaunchPlan.swift:39-218` 可复用 ✅ |
| 面板与新建表单 | ⚠️ | `CCMoss/Components.swift:186-402` 无 agent 徽标；`CCMoss/SessionForms.swift:14-31, 450-589` 新建无 Agent 选择；`RowActions.swift:1-99` 未按 agent 门控 Claude 专属动作 |
| 设置页（通用 / Moss） | ❌ | `SettingsView.swift:487-628`（General）缺「默认使用 Agent」；`MossSettings.swift:7-191` 缺「Moss 后端切换（提示并自动重启）」与「管家/主人模式切换（风险确认 + TCC 状态）」；`MossPage.swift:129-169` 未显示后端、模式与切换中状态 |
