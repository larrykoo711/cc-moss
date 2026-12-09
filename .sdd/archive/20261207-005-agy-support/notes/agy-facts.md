# Antigravity CLI (`agy`) 实测与官方事实（005-agy-support）

> 采集日期：2026-12-01。基线版本：`agy 1.5.20`（运行中旧实例实测可见 `1.5.13`）。
> 数据来源：本机 `agy --help` / 子命令帮助、内置 `agy-customizations` 规范、官方文档 `antigravity.google/docs/{cli/reference,sandbox,permissions}.md`、以及本机磁盘格式只读抽样（不含任何个人内容）。
> 标有 `⏳ T1.1 探针待实测` 的条目必须在实施前通过隔离环境真 `agy` 探针验证，不得凭文档猜测。

## 1. 可执行文件与进程特征

- 入口命令：`agy`（Homebrew cask 安装时符号链接指向 `.../antigravity` 二进制，进程 `comm` / `argv[0]` 为 `antigravity`）。
- 交互会话典型启动参数：`antigravity [--dangerously-skip-permissions] [--sandbox] [--mode auto|accept-edits|plan] [--model <m>] [--conversation <id> | -r <id> | -c] [--settings <json|path>]`
- 非交互 / 无头形态（必须从会话登记与对账中过滤）：
  - `-p` / `--print` / `--prompt`
  - 子命令 `acp`、`remote-control`、`conversations`、`models`、`agents`、`mcp`、`plugin`、`update`、`install`、`changelog`、`mic-serve`
- **关键差异（对比 Claude Code）**：
  - **无 `--session-id <uuid>`**：新建对话时由 `agy` 自身分配 UUID（`conversationId`），不能由外部预指定；恢复已有对话使用 `--conversation <id>`（短参 `-r`、别名 `--resume`）。
  - **无 `agy agents --json` 活跃进程列表**：`agy agents` 列出的是自定义 agent 角色定义，不是运行中的 CLI 进程。

## 2. 生命周期 Hooks（`hooks.json`）

- **配置位置**：
  - 全局：`~/.gemini/config/hooks.json`
  - 项目 / 工作区：`<workspace>/.agents/hooks.json`（及 `.agent/`）
  - 顶层结构为命名 hook 对象字典（`{ "cc-moss": { "enabled": true, ... } }`），多个命名 hook 自动合并顺序执行，支持以独立 key 增量安装与卸载。
- **支持事件与结构**：

| 事件 | 触发时机 | 结构 | 对映 cc-moss 事件 |
|---|---|---|---|
| `SessionStart` | 会话启动时 | 扁平 handler 数组 | `Event::Start` |
| `PreInvocation` | 模型调用前（每轮用户输入触发） | 扁平 handler 数组 | `Event::Prompt`（含 `lastUserInput`） |
| `PostInvocation` | 工具调用结束后 | 扁平 handler 数组 | — |
| `PreToolUse` | 工具执行前 | `{ matcher, hooks }` 分组 | Moss 护栏 `moss-guard` / 潜在 `ask` 拦截 |
| `PostToolUse` | 工具执行后 | `{ matcher, hooks }` 分组 | `Event::ToolDone`（清 attention） |
| `Stop` | 执行循环终止（`NO_TOOL_CALL`、`USER_CANCELED`、`ERROR` 等） | 扁平 handler 数组 | `Event::Stop`（且 `ERROR` 可供故障提示） |

- **协议契约**：
  - stdin JSON 使用 **camelCase**（protojson）：`conversationId`、`workspacePaths`、`transcriptPath`、`artifactDirectoryPath`、`modelName`、`lastUserInput`、`hookEventName`、`cwd`。
  - stdout **必须输出合法 JSON**（例如 `PostToolUse` 期望 `{}`；`Stop` 非 `{ "decision": "continue" }` 则允许停止；`PreToolUse` 返回 `{ "decision": "allow" | "deny" | "ask" | "force_ask", "reason": "...", "overwrite": {...} }`）。
  - **缺失事件（核心差距）**：
    - ❌ **无 `SessionEnd` 钩子**：需结合进程存活检测 + tmux 退出状态 / `conversation_summaries.db` 判定正常结束 vs 中断。
    - ❌ **无 `Notification` / `PermissionRequest` 钩子**：`PreToolUse` 可拦截工具调用，但原生审批弹框与提问的实时通知能力需通过 T1.1 探针核实。

## 3. 设置与沙箱（`settings.json` + `--settings` + `--sandbox`）

- 用户设置文件：`~/.gemini/antigravity-cli/settings.json`
- **会话级临时覆盖（不写回用户设置）**：`--settings <inline JSON 或文件路径>` —— 极适合 Moss！
- 关键设置键：
  - `toolPermission`：`"request-review"` | `"proceed-in-sandbox"` | `"always-proceed"` | `"strict"`
  - `enableTerminalSandbox`：`bool`（与 `--sandbox` 等价；macOS 底层走 `sandbox-exec` Seatbelt，Linux 走 kernel namespaces）
  - `allowNonWorkspaceAccess`：`bool`（默认 `false`）
  - `agentMode`：`""` | `"accept-edits"` | `"auto"` | `"plan"`
  - `trustedWorkspaces`：`string[]`（免弹「信任工作区」提示）
  - `permissions`：`{ "allow": [...], "ask": [...], "deny": [...] }`，支持 `read_file(...)`、`write_file(...)`、`command(...)`、`read_url(...)`、`mcp(...)`、`*`；规则语义：**Deny read implies deny write**；沙箱内默认断网（除非 `read_url` 放行域名）。
- **定制目录优先级**：
  - 工作区 `AGENTS.md` / `GEMINI.md` + `.agents/rules/*.md` + `.agents/skills/*/SKILL.md` + `.agents/hooks.json` 优先级高于全局 `~/.gemini/config/`。

## 4. 磁盘状态与对话记录格式

- 根数据目录：`~/.gemini/antigravity-cli/`
- **对话记录（Transcript）**：`~/.gemini/antigravity-cli/brain/<conversationId>/.system_generated/logs/transcript.jsonl`
  - 实测字段：`step_index`、`type`、`status`、`source`、`created_at`、`content`、`thinking`、`tool_calls`、`error`、`model`、`input_tokens`、`output_tokens`、`cache_read_tokens`、`truncated_fields`。
  - 实测 `type` 枚举：`USER_INPUT`、`PLANNER_RESPONSE`、`SYSTEM_MESSAGE`、`GENERIC`、`CHECKPOINT`、`ERROR_MESSAGE`。
  - 实测 `status` 枚举：`DONE`、`RUNNING`、`ERROR`。
  - 实测 `source` 枚举：`USER_EXPLICIT`、`MODEL`、`SYSTEM`、`SYSTEM_SDK`。
- **会话摘要库**：`~/.gemini/antigravity-cli/conversation_summaries.db`（SQLite + WAL）
  - 表 `conversation_summaries` 含 `conversation_id`、`title`、`preview`、`step_count`、`last_modified_time`、`workspace_uris`、`status`、`source`、`agent_name`、`parent_conversation_id`、`not_fully_idle`、`killed`、`last_user_input_time`。
- **在线锁目录**：`~/.gemini/antigravity-cli/presence/<conversationId>.lock`（空锁文件，用于进程占用标识）。

## 5. `⏳ T1.1` 真机隔离探针必测清单（实施前先取实证）

在临时 `HOME` + 独立 tmux socket（`tmux -L cc-moss-agy-probe`）上用真实 `agy` 实测并记录原始输出到 `notes/agy-probe.md`：

1. **Hook 触发实证（P1）**：`SessionStart`（新建 / `--conversation` 恢复 / `/clear` / `/fork`）实际发出的 stdin JSON、`PreInvocation` 在同一轮多步调用时是否会多次触发（以及 `invocationNum == 1` 判别新用户输入）、`Stop` 的实际时机与 stdout 要求。
2. **进程 PID 与环境变量（P2）**：`agy` 执行 hook 子进程时的环境与父进程树（是否有 `AGY_PID`；`ppid` 到 `antigravity` 主进程的层级；是否继承 `TMUX` / `TMUX_PANE` / `CC_MOSS_*`）。
3. **无头模式识别（P3）**：`agy -p "..."` 是否触发 `hooks.json`、其进程 argv 与环境变量特征（确保 100% 过滤不入库）。
4. **正常退出 vs 中断判定（P4）**：`/exit` 退出 vs `SIGKILL` 杀进程时，tmux pane exit status、`presence/*.lock` 持锁状态与 `conversation_summaries.db` 字段的变化。
5. **Moss 沙箱与隔离实证（P5）**：`agy --sandbox --settings <moss.json>` 在管家模式下：`read_file`/`write_file` deny 规则、`PreToolUse` guard 拦截工具名（`run_command` / `read_file` / `write_file` / `edit_file` / `mcp__*`）、是否会加载用户全局 MCP/hooks（如何像 Claude `--strict-mcp-config` 那样隔离或收敛）、首次运行是否弹信任提示或登录提示。
6. **提问拦截可行性（P6）**：`agy` 调用 `ask_question` 时是否触发 `PreToolUse`，以及能否支持外部 `ask` 接管或仅做 `waiting` 状态通知。
