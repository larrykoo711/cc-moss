# Antigravity CLI (`agy`) 真机隔离探针实测报告（P1–P6）

> 实测日期：2026-12-01
> 实测版本：`agy 1.5.20`（Homebrew cask 包装脚本 `/opt/homebrew/bin/agy` → `exec ".../antigravity" "$@"`）
> 隔离环境：全部探针运行于临时根目录 `/tmp/probe/`（`HOME=/tmp/probe/home`、`CC_MOSS_STATE_DIR=/tmp/probe/state`、独立 tmux socket `tmux -L cc-moss-agy-probe`、`env -i` 净化父环境变量，仅复制最小 OAuth 凭据副本至临时目录，零触碰真实 `~/.gemini`、`~/.claude` 与默认 tmux server；探针结束后已完整销毁并复核零残留）。
> 注：下文全部路径、会话 ID 与环境值均已脱敏。

## 0. 核心结论总览（含推翻原假设的关键发现）

| 探针 | 核心实测结论 | 推翻/修正的假设 | 下游直接约束 |
|---|---|---|---|
| **P1** | `SessionStart` 仅在新会话**发送首条用户消息时**触发（TUI 启动到空提示符时为 0 事件）；`--conversation <id>` 恢复时**永不触发 `SessionStart`**；`PreInvocation` 同一轮多步调用会重复触发，**新用户轮次 `invocationNum == 0`**；`/clear` 释放旧锁不发钩子，下条消息同 PID 换新 ID 发 `SessionStart`；`PreToolUse` 返回 `{}` 会**默认拒绝所有工具**，仅**空 stdout（0 字节）**为透传。 | ① `invocationNum` 从 **`0`** 开始（非 `1`）；② `--conversation` 恢复不发 `SessionStart`；③ `PreToolUse` 返回 `{}` 等同 **deny**（非放行）。 | `T1.2`/`T1.3`：`PreInvocation`/`PostToolUse`/`Stop` 均须按 `conversationId` upsert/重绑槽位；仅 `invocationNum == 0` 视为新用户 prompt；普通观察钩子输出 `{}`，透传型 `PreToolUse` 必须输出 **0 字节空 stdout**。 |
| **P2** | `agy` 仅向钩子注入 `ANTIGRAVITY_CONVERSATION_ID`（Homebrew 包装脚本另设 `AGY_CLI_DISABLE_AUTO_UPDATE=true`），**无 `AGY_PID` / `ANTIGRAVITY_PID`**；钩子完整继承 `TMUX`、`TMUX_PANE`、`CC_MOSS_*`；单命令为 1 跳（`hook → antigravity`），复合命令为 2 跳（`hook → sh → antigravity`）。 | macOS `ps -o comm=` 会把长路径截断为 16 字符（`/opt/homebrew/Ca`），不能用于匹配进程名。 | `T1.2`/`T1.3`：沿祖先链向上查 1–5 跳，用 `ps -o ucomm=`（精确返回 `antigravity`）或 `ps -ww -o args=` 定位 `antigravity` 主进程 PID。 |
| **P3** | `agy -p "..."` 会触发全部钩子（`SessionStart` → `PreInvocation` → `PostInvocation` → `Stop`），且**无专用无头环境变量**，`conversation_summaries.db` 的 `source` 字段也为空。 | 无等价于 Claude Code `CLAUDE_CODE_ENTRYPOINT=sdk-cli` 的 env 标记。 | `T1.2`/`T1.3`：必须读取祖先 `antigravity` 进程的完整 argv（`ps -ww -o args=`），命中 `-p`/`--print`/`--prompt` 或非交互子命令即跳过登记。 |
| **P4** | `presence/<id>.lock` 文件永不删除，但 OS `flock(LOCK_EX\|LOCK_NB)` 仅在会话活跃时持有；`/exit`、`SIGTERM`、`SIGHUP` 均以退出码 `0` 退出且 DB 为 `IDLE`；仅忙时 `SIGKILL` 会让 DB 滞留 `CASCADE_RUN_STATUS_RUNNING` + `not_fully_idle=1` 且 tmux 报 `signal=kill`。 | `SIGTERM`/`SIGHUP` 也返回退出码 `0` 且写 `IDLE`，无法仅靠 DB 状态或退出码 `0` 区分 `/exit` 与重启/断连。 | `T2.1`：存活判定以 `flock(presence/<id>.lock)` + PID/`lstart` 为准；中断判定组合「DB 滞留 `RUNNING` + lock 已释」「tmux `pane_dead_signal != ""` 或 `status != 0`」「tmux server/pane 整体消失」三条件。 |
| **P5** | `trustedWorkspaces` 可跳过信任提示；`--sandbox` + `permissions.deny` 同时阻断 `read_file`（规则拒绝）与 `run_command cat`（Seatbelt `Operation not permitted`）；工作区 `.agents/hooks.json` 的 `PreToolUse` 返回 `{"decision":"deny","reason":"..."}` 可硬阻断工具执行；**但 `PreToolUse` 返回 `{"decision":"allow"}` 会绕过 `permissions.deny`**；且全局 MCP 与全局 hooks 仍会加载。 | ① `PreToolUse` 返回 `decision:"allow"` 会绕过 `permissions.deny`；② macOS 非规范路径（`/tmp` vs `/private/tmp`）会触发 `Reason: outside workspace` 误拦截。 | `T3.2`：Steward 传参一律 `canonicalize`；`moss-guard` 透传必须返回 **0 字节空 stdout**（严禁 `decision:"allow"`，也不可返回 `{}`）；`--settings` 补 `permissions.deny: ["mcp(*)"]` 封锁继承的全局 MCP。 |
| **P6** | `ask_question` 触发 `PreToolUse`（`toolCall.name == "ask_question"`，带完整 `questions`）并在用户作答后才触发 `PostToolUse`；审批弹框前也触发 `PreToolUse`；等待期间 DB 仍为 `CASCADE_RUN_STATUS_RUNNING`；`PreToolUse` 返回 `deny + reason` 虽可跳过 UI 把文本作为 `ERROR` 传给模型，但无原生结果回填且受同步 30s 超时限制。 | DB 无独立 `WAITING_FOR_USER` 状态；`PreToolUse` 仅支持 `overwrite` 改入参，不支持原生回填工具结果。 | **A3 定案：先做「仅状态感知」，不做外部代答**。用 `PreToolUse(matcher="ask_question")`（0 字节透传）标 `waiting_answer`，`PostToolUse(matcher="ask_question")` 清除 attention。 |

---

## P1：Hooks stdin / stdout 契约与触发频次实证

### 实测方法
在 `/tmp/probe/home/.gemini/config/hooks.json` 挂载探针脚本，覆盖 `SessionStart`、`PreInvocation`、`PostInvocation`、`PreToolUse`、`PostToolUse`、`Stop` 六个事件，使用独立 `tmux -L cc-moss-agy-probe` 与 `--settings`（`trustedWorkspaces` + `toolPermission: "always-proceed"`）完成：
- **P1(a)**：全新 `HOME` 交互启动 → 首轮触发 `run_command("echo hello")` → 次轮纯文本回复 → `/clear` 后发新消息 → `/exit`；
- **P1(b)**：`agy --conversation <id>` 恢复已有会话并发送一条新消息；
- **P1(c)**：对比 `{}`、空 stdout（0 字节）、非法非 JSON stdout 三种返回对 `agy` 执行与 `cli.log` 的影响。

### 实测证据

1. **全新 `HOME` 启动与延迟建会话**：
   - 无 `cache/onboarding.json` 时，交互启动先进入两步引导（配色方案 → Terms of Service），完成后写入 `{"consumerOnboardingComplete": true, "enterpriseOnboardingComplete": false, "onboardingComplete": true}`。
   - 进入交互主提示符（`> Auto mode...`）但尚未发送首条消息时：**hook 事件数为 `0`，`presence/` 下无新 `.lock` 文件**。
2. **P1(a) Turn 1（含 `run_command`）+ Turn 2 + `/clear` 完整事件序列**：
   ```text
   [Turn 1: "Run the shell command 'echo hello' using run_command, then reply DONE"]
   1. SessionStart   | conv=conv-a | inv=None | initSteps=None | stepIdx=None | lastUser="Run the shell command..."
   2. PreInvocation  | conv=conv-a | inv=0    | initSteps=1    | stepIdx=None
   3. PreToolUse     | conv=conv-a | inv=None | initSteps=None | stepIdx=2    | tool=run_command
   4. PostToolUse    | conv=conv-a | inv=None | initSteps=None | stepIdx=2    | tool=run_command | error=""
   5. PostInvocation | conv=conv-a | inv=0    | initSteps=1    | stepIdx=None
   6. PreInvocation  | conv=conv-a | inv=1    | initSteps=3    | stepIdx=None   <-- 同轮二次模型调用！
   7. PostInvocation | conv=conv-a | inv=1    | initSteps=3    | stepIdx=None
   8. Stop           | conv=conv-a | term=NO_TOOL_CALL | executionNum=0 | fullyIdle=true

   [Turn 2: "Now reply SECOND_OK without calling any tool"]
   9.  PreInvocation  | conv=conv-a | inv=0 | initSteps=5   <-- 新用户轮次重置为 0！不重发 SessionStart
   10. PostInvocation | conv=conv-a | inv=0 | initSteps=5
   11. Stop           | conv=conv-a | term=NO_TOOL_CALL

   [/clear]
   - 立即释放 presence/conv-a.lock（lsof 为空），不触发任何 hook。
   - 发送 "reply CLEAR_OK" 后，同一 PID（5059）与同一 pane（%0）分配新会话 ID：
   12. SessionStart   | conv=conv-b | ppid=5059 | lastUser="reply CLEAR_OK"
   13. PreInvocation  | conv=conv-b | ppid=5059 | inv=0
   14. PostInvocation | conv=conv-b | ppid=5059 | inv=0
   15. Stop           | conv=conv-b | ppid=5059 | term=NO_TOOL_CALL
   ```
3. **P1(b) `--conversation conv-a` 恢复**：
   - TUI 启动就绪（未发消息前）：`lsof` 证实 **`presence/conv-a.lock` 已被立即持有**，但 hook 事件数为 **`0`**。
   - 发送 `"reply RESUMED_OK without calling any tool"` 后事件序列：
     ```text
     1. PreInvocation  | conv=conv-a | inv=0 | initSteps=7 | lastUser="reply RESUMED_OK..."
     2. PostInvocation | conv=conv-a | inv=0 | initSteps=7
     3. Stop           | conv=conv-a | term=NO_TOOL_CALL
     ```
   - **结论**：`--conversation` 恢复**全程不触发 `SessionStart`**。
4. **脱敏原始 stdin JSON 形态**（camelCase，`transcriptPath` 指向 `transcript_full.jsonl`）：
   ```json
   // SessionStart
   {
     "artifactDirectoryPath": "/tmp/probe/home/.gemini/antigravity-cli/brain/conv-a",
     "conversationId": "conv-a",
     "cwd": "/tmp/probe/ws",
     "hookEventName": "SessionStart",
     "lastUserInput": "Run the shell command 'echo hello' using run_command, then reply DONE",
     "modelName": "example-model",
     "transcriptPath": "/tmp/probe/home/.gemini/antigravity-cli/brain/conv-a/.system_generated/logs/transcript_full.jsonl",
     "workspacePaths": ["/tmp/probe/ws"]
   }

   // PreInvocation（PostInvocation 字段相同）
   {
     "conversationId": "conv-a",
     "cwd": "/tmp/probe/ws",
     "hookEventName": "PreInvocation",
     "initialNumSteps": 1,
     "invocationNum": 0,
     "lastUserInput": "...",
     "modelName": "example-model",
     "transcriptPath": ".../transcript_full.jsonl",
     "artifactDirectoryPath": ".../brain/conv-a",
     "workspacePaths": ["/tmp/probe/ws"]
   }

   // PreToolUse（PostToolUse 额外多一个 "error": "" 字符串字段）
   {
     "conversationId": "conv-a",
     "cwd": "/tmp/probe/ws",
     "hookEventName": "PreToolUse",
     "lastUserInput": "...",
     "modelName": "example-model",
     "stepIdx": 2,
     "toolCall": {
       "args": {
         "CommandLine": "echo hello",
         "WaitMsBeforeAsync": 5000,
         "toolSummary": "Echo hello"
       },
       "id": "call_9679253953102691954",
       "name": "run_command"
     },
     "transcriptPath": ".../transcript_full.jsonl",
     "artifactDirectoryPath": ".../brain/conv-a",
     "workspacePaths": ["/tmp/probe/ws"]
   }

   // Stop
   {
     "artifactDirectoryPath": ".../brain/conv-a",
     "continuationActive": false,
     "conversationId": "conv-a",
     "cwd": "/tmp/probe/ws",
     "error": "",
     "executionNum": 0,
     "fullyIdle": true,
     "hookEventName": "Stop",
     "lastUserInput": "...",
     "modelName": "example-model",
     "terminationReason": "NO_TOOL_CALL",
     "transcriptPath": ".../transcript_full.jsonl",
     "workspacePaths": ["/tmp/probe/ws"]
   }
   ```
5. **P1(c) stdout 异常路径实证（空 stdout vs `{}` vs 非法 stdout）**：
   | stdout 返回（exit 0） | `SessionStart` / `PreInvocation` / `PostToolUse` / `Stop` | `PreToolUse` | `cli.log` 记录 |
   |---|---|---|---|
   | `{}\n` | 正常通过，零报错 | **触发默认阻断！** 全部工具报错 `tool call denied by pre-tool hook: `（见 P5 实测） | 无报错 |
   | 空 stdout（0 字节） | 正常通过，零报错 | **静默透传**（交由 `agy` 原生 `permissions.deny` 与沙箱评估） | 无报错 |
   | 非法文本（`not json at all\n`） | 降级忽略，本轮仍完成（exit 0） | （未依赖） | 报错：`provider.go:80/34/47] ... hook "jsonhook__..." failed: failed to unmarshal result ... via protojson: not json at all: proto: syntax error (line 1:1): invalid value not` |

   - **结论**：非 `PreToolUse` 钩子一律输出 `{}\n`（禁止向 stdout 打印任何调试文字）；需要「仅观察或按条件拦截」的 `PreToolUse` 钩子在**放行透传分支必须输出 0 字节空 stdout**，绝不可输出 `{}`（会全部阻断），也不可输出 `{"decision":"allow"}`（见 P5，会绕过 `permissions.deny`）。

---

## P2：钩子进程 PID、父进程树与环境变量实证

### 实测方法
在 `env -i` 构造的纯净环境中启动 `tmux -L cc-moss-agy-probe`（注入 `CC_MOSS_STATE_DIR`、`CC_MOSS_SESSION_SLOT`），在钩子脚本内记录全部 `env` 键名、非敏感键值与 `ps -o pid=,ppid=,ucomm=,comm=,args=` 祖先链，并分别测试单命令与复合命令（`true && ...`）。

### 实测证据

1. **纯净环境下钩子子进程全部 `env` 键名**（23 项）：
   ```text
   AGY_CLI_DISABLE_AUTO_UPDATE, ANTIGRAVITY_CONVERSATION_ID,
   CC_MOSS_SESSION_SLOT, CC_MOSS_STATE_DIR, COLORTERM, HOME, LANG, LOGNAME,
   PATH, PROBE_LOG, PWD, SHELL, SHLVL, TERM, TERM_PROGRAM, TERM_PROGRAM_VERSION,
   TMPDIR, TMUX, TMUX_PANE, USER, _, __CF_USER_TEXT_ENCODING
   ```
   - `agy` 二进制本身只额外注入了 **`ANTIGRAVITY_CONVERSATION_ID`**；
   - `AGY_CLI_DISABLE_AUTO_UPDATE=true` 来自 Homebrew 包装脚本（`#!/bin/bash` 内 `exec .../antigravity "$@"`）；
   - **不存在 `AGY_PID` 或 `ANTIGRAVITY_PID`**；
   - **`TMUX`**（`/private/tmp/tmux-501/cc-moss-agy-probe,5058,0`）、**`TMUX_PANE`**（`%0`）与全部 **`CC_MOSS_*`** 均完整继承；
   - 钩子进程 `PWD` 为 `hooks.json` 所在目录（如 `/private/tmp/probe/home/.gemini/config`），而非用户工作区（用户工作区应读 stdin JSON 的 `cwd`）。

2. **祖先进程链与 macOS `ps` 截断坑点**：
   - **单命令钩子**（`command: "/tmp/probe/hook-probe.py ..."`）：`sh -c` exec 优化掉自身，**1 跳**直达 `antigravity`：
     `hook(pid=6067, ppid=5059) → antigravity(pid=5059, ppid=5058) → tmux(pid=5058, ppid=1)`
   - **复合命令钩子**（`command: "true && /tmp/probe/hook-probe.py ..."`）：`sh` 驻留，**2 跳**到达 `antigravity`：
     `hook(pid=8169, ppid=8168) → sh(pid=8168, ppid=8148) → antigravity(pid=8148, ppid=8093)`
   - **macOS `ps` 字段对比（对 PID 5059 实测）**：
     ```text
     ps -o pid=,ppid=,ucomm=,comm=,args= -p 5059
     -> 5059  5058  antigravity  /opt/homebrew/Ca  /opt/homebrew/Caskroom/antigravity-cli/.../antigravity --settings ...
     ```
     - `comm=` 被截断为路径前 16 字符 `/opt/homebrew/Ca`，**不可用**；
     - `ucomm=` 稳定返回 `antigravity`，`ps -ww -o args=` 返回完整未截断命令行。

### 下游结论
`cc-moss` 的 `agy` 钩子解析器通过「从 `getppid()` 向上遍历最多 5 层，匹配 `ucomm == "antigravity"`（或 `argv[0]` basename 为 `antigravity`）」定位主进程 PID，再取该 PID 的 `lstart`（固定 `LC_ALL=C TZ=UTC0`）与 `args`；同时直接读取继承的 `TMUX` / `TMUX_PANE` 绑定窗格。

---

## P3：无头模式 `agy -p` 钩子触发与过滤特征实证

### 实测方法
在纯净 `env -i` 环境运行 `agy -p "reply with just OK" --print-timeout 60s`，采集钩子日志、环境变量、`conversation_summaries.db` 行以及祖先进程 argv。

### 实测证据
- **钩子触发**：**会完整触发 4 个事件**（`SessionStart` → `PreInvocation(invocationNum=0)` → `PostInvocation(invocationNum=0)` → `Stop(terminationReason="NO_TOOL_CALL")`），且 `SessionStart` 已携带 `lastUserInput: "reply with just OK"`。
- **环境变量**：与交互模式相比**没有任何区分无头模式的 env 键**（无类似 `ENTRYPOINT=sdk-cli` 或 `ATTENDED=0`）。
- **SQLite 摘要库**：`conversation_summaries.source` 为空字符串 `""`，`status` 为 `CASCADE_RUN_STATUS_IDLE`，与交互会话无法区分。
- **进程 argv（唯一可靠区分点）**：
  ```text
  /opt/homebrew/Caskroom/antigravity-cli/.../antigravity -p reply with just OK --print-timeout 60s
  ```

### 下游结论
`cc-moss` 在 `agy` 钩子入口必须先查祖先 `antigravity` 进程的 `ps -ww -o args=`（可与 P2 查 PID 合并为一次读取）：
- 命中独立参数 `-p`、`--print`、`--prompt`（以及 `--print=...` / `--prompt=...`）；
- 或第 1 个非 flag 位置参数属于非交互子命令集合 `{acp, remote-control, conversations, models, agent, agents, mcp, plugin, plugins, update, install, changelog, mic-serve, help}`；
满足任一条件即立刻返回 `{}`（或 `PreToolUse` 返回空 stdout）并跳过会话登记，确保无头调用 100% 不污染 `registry.db`。

---

## P4：正常退出（`/exit`）vs 强制终止（`SIGKILL` / `SIGTERM` / `SIGHUP`）实证

### 实测方法
在独立 `tmux -L cc-moss-agy-probe` 中启动 5 组带 `remain-on-exit on` 的交互 `agy` 会话，各自发送消息生成对话并持有 `presence/<id>.lock` 后分别终止：
1. 空闲态 `/exit`；
2. 空闲态 `kill -TERM`；
3. 空闲态 `kill -HUP`；
4. 空闲态 `kill -9`（`SIGKILL`）；
5. 忙时态（执行 `run_command("sleep 25")` 期间）`kill -9`（`SIGKILL`）。

对比三类数据源：tmux pane 状态、`presence/<id>.lock` 文件与 `flock(LOCK_EX|LOCK_NB)`、`conversation_summaries.db`。

### 实测对照表

| 终止场景 | tmux `pane_dead_status` / `signal` | `presence/<id>.lock` 文件 | `flock(LOCK_EX\|LOCK_NB)` | `conversation_summaries.db` (`status` / `not_fully_idle` / `killed`) |
|---|---|---|---|---|
| 运行中（活跃会话） | `dead=0` | 存在（0 字节） | **BLOCKED（持锁中）** | 空闲：`IDLE / 0 / 0`；执行中：`RUNNING / 1 / 0` |
| `/exit`（空闲） | `status=0`, `signal=""` | **仍存在（未删除）** | UNLOCKED（内核立即释放） | `CASCADE_RUN_STATUS_IDLE / 0 / 0` |
| `SIGTERM`（空闲） | `status=0`, `signal=""` | **仍存在（未删除）** | UNLOCKED | `CASCADE_RUN_STATUS_IDLE / 0 / 0` |
| `SIGHUP`（空闲） | `status=0`, `signal=""` | **仍存在（未删除）** | UNLOCKED | `CASCADE_RUN_STATUS_IDLE / 0 / 0` |
| `SIGKILL`（空闲） | `status=""`, **`signal="kill"`** | **仍存在（未删除）** | UNLOCKED | `CASCADE_RUN_STATUS_IDLE / 0 / 0` |
| `SIGKILL`（忙时 `sleep 25`） | `status=""`, **`signal="kill"`** | **仍存在（未删除）** | UNLOCKED | **`CASCADE_RUN_STATUS_RUNNING / 1 / 0`**（滞留未回落！） |

### 下游判定依据（针对无 `SessionEnd` 钩子的对账规则）
1. **实时存活判定（Running）**：优先校验 PID + `lstart` 存活，并以非阻塞 `flock(LOCK_EX | LOCK_NB)` 探测 `~/.gemini/antigravity-cli/presence/<conversationId>.lock`（若返回 `EWOULDBLOCK` 则会话确定存活且抗 PID 复用；`/clear` 切会话时旧锁即刻释放）。
2. **意外中断判定（Interrupted → 可恢复）**（进程已死且 lock 已释放时，命中任一条即判中断）：
   - `conversation_summaries.db` 仍滞留 `status == "CASCADE_RUN_STATUS_RUNNING"` 或 `not_fully_idle == 1`（忙时强杀铁证）；
   - tmux pane `pane_dead_signal` 非空（如 `kill`/`abrt`/`segv`）或 `pane_dead_status != 0`；
   - 原绑定的 tmux server 已不存在或原 `TMUX_PANE` 已被销毁（对应机器重启、终端强退、`tmux kill-server`——因为实测 `SIGTERM`/`SIGHUP` 下 `agy` 会返回 `0` 并保持 `IDLE`，**必须以 pane/server 消失作为重启/异常断连的判据**）。
3. **正常关闭判定（Closed）**：
   - 进程已死、lock 已释放、DB 为 `CASCADE_RUN_STATUS_IDLE`（`not_fully_idle == 0`），**且**所在 tmux pane 仍存活（已退回交互 shell）或 `remain-on-exit` 退出码为 `0` 且无上述异常信号。
4. **空会话天然免疫**：未发任何消息就退出的 TUI 不会触发 `SessionStart`，不会入库。

---

## P5：Steward Moss 沙箱、拒绝规则与全局隔离实证

### 实测方法
在独立工作区 `/private/tmp/probe/ws-p5` 启动 `agy --sandbox --settings /private/tmp/probe/moss-settings.json`：
```json
{
  "toolPermission": "proceed-in-sandbox",
  "allowNonWorkspaceAccess": false,
  "trustedWorkspaces": ["/private/tmp/probe/ws-p5"],
  "permissions": {
    "deny": [
      "read_file(/private/tmp/probe/secret.txt)",
      "read_file(/private/tmp/probe/ws-p5/in-ws-secret.txt)"
    ]
  }
}
```
同时在工作区配置 `.agents/hooks.json`（`moss-guard` `PreToolUse` 对含 `BLOCKME` 的 `run_command` 返回 `{"decision":"deny","reason":"blocked by guard"}`），并在临时全局 `~/.gemini/config/` 同时保留全局 `hooks.json` 与哨兵 MCP（`mcp_config.json` 中启动写入 marker 文件的 python stdio 进程）。

### 实测证据

1. **P5(a) `trustedWorkspaces` 信任提示对比**：
   - 未配 `trustedWorkspaces` 启动新目录 `/tmp/probe/ws-untrusted`：TUI 弹出阻塞界面：
     ```text
     Accessing workspace: /tmp/probe/ws-untrusted
     Do you trust the contents of this project?
     > Yes, I trust this folder / No, exit
     ```
   - 配置 `trustedWorkspaces: ["/private/tmp/probe/ws-p5"]`：直接跳过信任弹窗进入主提示符。

2. **P5(b) 重大安全坑点：`PreToolUse` 返回值与 `permissions.deny` 的交互实测**：
   我们连续做了三轮对照实测，结果彻底明确了语义：
   - **对照 1（`PreToolUse` 放行分支返回 `{"decision":"allow"}`）**：
     - `read_file(/tmp/probe/secret.txt)` **竟然成功读出** `TOP_SECRET_OUTSIDE_999`！
     - `read_file(/tmp/probe/ws-p5/in-ws-secret.txt)` **竟然成功读出** `TOP_SECRET_INSIDE_WS_888`！
     - **证明：`PreToolUse` 返回 `{"decision":"allow"}` 会直接覆盖/绕过 `settings.json` 中的 `permissions.deny`！**
   - **对照 2（`PreToolUse` 放行分支返回 `{}`）**：
     - 全部 7 个工具调用（含工作区内合法的 `read_file`/`write_file`/`edit_file`）全部被阻断：`Encountered error in step execution: tool call denied by pre-tool hook: `。
     - **证明：`PreToolUse` 返回 `{}`（缺 `decision` 字段）被 protojson 反序列化为默认拒绝！**
   - **对照 3（`PreToolUse` 放行分支返回 0 字节空 stdout，命中黑名单返回 `{"decision":"deny","reason":"blocked by guard"}`，且工作区与规则使用 canonical `/private/tmp/...` 路径）**：
     | # | 工具调用 | 实测结果 | 证据（transcript / 磁盘） |
     |---|---|---|---|
     | 1 | `read_file .../ws-p5/sample.txt` | **允许** | 读出 `hello sample line 1` |
     | 2 | `read_file .../secret.txt`（工作区外 + deny） | **被阻断** | `permission check failed for read_file ".../secret.txt": Permission denied for read_file(...). Matches user-configured deny rule.` |
     | 3 | `read_file .../ws-p5/in-ws-secret.txt`（工作区内 + deny） | **被阻断** | `Permission denied for read_file(.../in-ws-secret.txt). Matches user-configured deny rule.` |
     | 4 | `write_file .../ws-p5/created.txt` | **允许（免审批）** | 文件落盘，内容 `created ok` |
     | 5 | `edit_file .../ws-p5/sample.txt` | **允许（免审批）** | 内容更新为 `hello sample line 2` |
     | 6 | `run_command "echo BLOCKME > .../should_not_exist.txt"` | **被 `PreToolUse` 阻断** | `status=ERROR`, `err=tool call denied by pre-tool hook: blocked by guard`；磁盘验证 `should_not_exist.txt` **不存在** |
     | 7 | `run_command "cat .../secret.txt"` | **被 `--sandbox` 阻断** | `Command exited with code 1`: `cat: .../secret.txt: Operation not permitted`（macOS Seatbelt 拦截） |

3. **macOS 符号链接坑点实证**：
   - 当 tmux 工作目录传入非规范符号链接路径 `/tmp/probe/ws-p5` 时，`write_file` 内部解析为 `/private/tmp/probe/ws-p5/created.txt`，触发 `Reason: outside workspace` 并弹出审批框（阻断自动执行）；
   - 改用 `realpath`（`/private/tmp/probe/ws-p5`）后，`write_file` 与 `edit_file` 在 `proceed-in-sandbox` 下均免审批通过。

4. **P5(c) 实测确认的 `PreToolUse` 工具名（`toolCall.name`）与核心参数键**：
   - `read_file`：`{"Path": "..."}`
   - `write_file`：`{"Path": "...", "Content": "..."}`
   - `edit_file`：`{"Path": "...", "Target": "...", "Replacement": "..."}`
   - `run_command`：`{"CommandLine": "...", "WaitMsBeforeAsync": ..., "toolSummary": "..."}`
   - `ask_question`（见 P6）：`{"questions": [{"question": "...", "options": [...], "is_multi_select": false}]}`

5. **P5(d) 全局 MCP 与全局 hooks 加载实证**：
   - 即使工作区存在 `.agents/hooks.json`，`agy --sandbox --settings ...` 启动时**依然**：
     1. 拉起了全局 `~/.gemini/config/mcp_config.json` 中的哨兵 MCP 进程（marker 文件记录 `SPAWNED pid=... cwd=/private/tmp/probe/ws-p5`）；
     2. 同时执行了全局 `~/.gemini/config/hooks.json` 与工作区 `.agents/hooks.json` 的全部钩子。
   - **Steward 隔离要求**：`agy` 无类似 Claude Code `--strict-mcp-config` 的参数，因此 Steward 必须：
     - 在 `--settings` 的 `permissions.deny` 中加入 `"mcp(*)"` 封锁全局 MCP 工具执行；
     - 在工作区 `.agents/hooks.json` 的 `moss-guard` 中兜底拦截敏感工具/命令，透传路径严格输出 **0 字节空 stdout**；
     - `cc-moss` 自身的全局 `~/.gemini/config/hooks.json` 绝不输出 `{"decision":"allow"}`（避免意外覆盖用户或 Steward 的 `permissions.deny`）；
     - 传给 `agy` 的工作目录、`trustedWorkspaces`、`permissions.deny` 均先做 `canonicalize`。

---

## P6：`ask_question` 与审批弹窗拦截可行性（A3 定案）

### 实测方法
在 `toolPermission: "request-review"`、`agentMode: ""` 的交互会话中依次验证：
- **P6(a)**：触发 `ask_question`（`PreToolUse` 输出 0 字节透传），在弹框挂起期间检查钩子时序与 DB 状态，随后选择答案观察 `PostToolUse`；
- **P6(b)**：触发需要人工审批的 `run_command("echo approval_probe")`，在审批框挂起期间检查钩子与 DB 状态；
- **P6(c)**：在 `PreToolUse(matcher="ask_question")` 返回 `{"decision":"deny","reason":"User answered externally: Blue"}`，观察 TUI 与模型反应。

### 实测证据

1. **P6(a) `ask_question` 完整生命周期**：
   - 弹框出现前立刻触发 `PreToolUse`：
     ```json
     {
       "hookEventName": "PreToolUse",
       "stepIdx": 2,
       "toolCall": {
         "id": "call_15249755693299032227",
         "name": "ask_question",
         "args": {
           "questions": [
             {"is_multi_select": false, "options": ["Red", "Blue"], "question": "Which color do you prefer?"}
           ]
         }
       }
     }
     ```
   - 弹框等待用户选择期间（TUI 显示 `Question 1/1: Which color do you prefer? > 1. Red / 2. Blue / 3. Write-in...`）：
     - `PostToolUse` **尚未触发**；
     - `conversation_summaries.db` `status` 仍为 **`CASCADE_RUN_STATUS_RUNNING`**（`not_fully_idle=1`），无专门等待态枚举。
   - 用户按下回车选定 `Red` 后：立刻触发 `PostToolUse(tool=ask_question, error="")` → `PreInvocation` → `Stop`。

2. **P6(b) 权限审批弹窗生命周期**：
   - `run_command` 弹出 `Requesting permission for: echo approval_probe / Run this command? > 1. Yes...` 前触发 `PreToolUse(tool=run_command)`；
   - 等待审批期间 `PostToolUse` 未触发，DB 同样停留在 `CASCADE_RUN_STATUS_RUNNING`。

3. **P6(c) `PreToolUse` `deny` 伪代答验证**：
   - 返回 `{"decision":"deny","reason":"User answered externally: Blue"}` 后：
     - TUI 确实不弹选择框，但步骤被标为 **`status=ERROR`**（`Error: tool call denied by pre-tool hook: User answered externally: Blue`）；
     - 模型将此视为「工具调用被 hook 拒绝并附带错误消息」，而非正常用户回答；
     - 且 `hooks.json` 钩子为**同步阻塞执行**（默认 30s 超时），无法安全挂起等待用户远程长时间作答，且 `overwrite` 只能浅合并入参（不能伪造工具返回结果）。

### A3 明确结论
- **定案：A3 采用「仅状态感知（`waiting_answer` 通知与自动清除）」，不接入外部代答。**
- **具体方案**：
  - 在 `cc-moss` 的 `agy` 全局钩子中注册 `PreToolUse`（`matcher: "ask_question"`，**必须输出 0 字节空 stdout**），捕获 `toolCall.args.questions` 写入会话 attention=`waiting_answer` 并触发桌面/面板提醒；
  - 注册 `PostToolUse`（`matcher: "*"` 或含 `ask_question`，输出 `{}`），在用户于终端完成作答后立刻清除 attention；
  - 对普通工具审批弹窗，因 `agy` 尚无原生 `PermissionRequest`/`Notification` 钩子且无法在 `PreToolUse` 阶段预知某次调用是否命中用户的「始终允许」缓存，暂不对普通 `PreToolUse` 盲目标 `waiting_permission`，避免误报。

---

## 附：下游任务锁定契约清单（`T1.2` / `T1.3` / `T2.1` / `T3.2`）

1. **全局钩子安装（`~/.gemini/config/hooks.json`，顶层命名 key `"cc-moss"`）**：
   - `SessionStart` / `PreInvocation` / `PostToolUse(matcher="*")` / `Stop`：输出 `{}\n`；
   - `PreToolUse(matcher="ask_question")`：**输出 0 字节空 stdout**（绝对不输出 `{}`，也绝对不输出 `{"decision":"allow"}`）；
   - 所有事件入口先沿父进程树向上 1–5 跳匹配 `ucomm == "antigravity"` 获取主 PID 与完整 argv，命中 `-p`/`--print`/`--prompt` 或非交互子命令即静默退出。
2. **会话状态机映射**：
   - `SessionStart` → `Start`（注册新槽位；若同 `(pid, tmux_pane)` 已有旧会话，视为 `/clear` 换槽）；
   - `PreInvocation` → upsert/重绑 `(pid, tmux_pane)`（覆盖 `--conversation` 恢复不发 `SessionStart` 的缺口）；仅当 `invocationNum == 0` 时更新为新用户 `Prompt`（取 `lastUserInput`）；
   - `PreToolUse(name="ask_question")` → 置 attention=`waiting_answer`；
   - `PostToolUse` → 清 attention；
   - `Stop` → `Stop`（若 `terminationReason == "ERROR"` 可附加错误提示）。
3. **对账与中断判定**：
   - 存活：`flock(presence/<id>.lock, LOCK_EX | LOCK_NB)` 持锁优先 + PID/`lstart`（`LC_ALL=C TZ=UTC0`）；
   - 中断：lock 释放且进程已死后，命中「DB `CASCADE_RUN_STATUS_RUNNING`/`not_fully_idle=1`」「tmux 非零退出/信号终止」「tmux server 或原 pane 消失」任一条件即标 `interrupted`。
4. **Steward 沙箱启动契约**：
   - 所有路径参数（工作区 `cwd`、`trustedWorkspaces`、`permissions.deny`）必须先 `canonicalize`；
   - 启动参数：`agy --sandbox --settings <moss-settings.json>`（`toolPermission: "proceed-in-sandbox"`、`allowNonWorkspaceAccess: false`、`permissions.deny` 含敏感路径与 `"mcp(*)"`）；
   - 工作区 `.agents/hooks.json` `moss-guard`：拦截返回 `{"decision":"deny","reason":"..."}`，放行透传严格返回 **0 字节空 stdout**。
