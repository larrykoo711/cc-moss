# DESIGN — 005 Google Antigravity (`agy`) 支持、Moss 双后端互斥与管家/主人双模式

> 状态：G1 已批准（2026-12-01，进入 S2 编排）。
> 配套事实：`notes/drivers-evidence.md`、`notes/agy-facts.md`、`notes/current-state-baseline.md`、`notes/code-anchors-verified.md`。
> 配套架构图：`diagrams/architecture-multi-agent-moss.html`、`diagrams/sequence-moss-switch.html`。

---

## §0 已拍板项（防翻案）与假设清单

### 已拍板项（用户 2026-12-01 确认）
1. **旧档案归档**：`001`–`004` 迁入 `.sdd/archive/`，`design-voice.md` 提升至 `.sdd/design-voice.md`（已完成于 `b0f562e`，并随 005 分阶段推进统一合并）。
2. **`agy` 支持范围**：端到端全链路覆盖（hooks 安装与体检、新建/恢复/重开/收编/搜索/选择器/菜单栏 App 展示 + 守护进程 Moss 切换）。
3. **守护进程 Moss 双后端严格互斥**：`claude` 与 `agy` 只能二选一运行，共用 `<state>/moss/` 家目录保留人设/记忆/对话记录；在设置页可切换，因不能热切，**提示后自动重启 Moss**。
4. **新会话默认 Agent 可配**：默认保持 `claude`（向后兼容），在设置页与 `config.toml` 中可切换默认 `claude` / `agy`，CLI 支持 `--agent` 单次覆盖。
5. **Moss 排障增强并入本迭代**：补齐受控只读诊断 `moss inspect` + 扩展 `moss act` + TCC 护栏，且双后端通用。
6. **管家模式 / 主人模式双模式设计**：面向未来 Slack Bot 远程整机托管，Moss 支持在 **管家模式（Steward，受控默认）** 与 **主人模式（Host，完全控制）** 间切换。
7. **主人模式确认策略（Q1 = A）**：常规托管操作（`new` / `restore` / `restart` / `adopt` / `send` / `archive`）免确认直接执行并全写 `audit.jsonl`，仅不可逆删除类（`purge` 删归档进废纸篓）保留确认。
8. **`agy` 新建会话默认权限（Q2 = A）**：与 Claude 保持一致，`cc-moss new --agent agy` 默认带 `--dangerously-skip-permissions`（`--safe` 单次普通模式，可通过 `[agy] permission_mode = "default"` 切回）。
9. **Claude / AGY UI 图标与视觉（`larry-design`）**：按 `larry-design` 工作流（配合 `.sdd/design-voice.md`）专项设计 Claude Code、Google Antigravity (`agy`) 与 Slack 设置图标，先出多方案视觉比选，再落 Swift 矢量资产（12/14/16/22pt 深浅双主题适配）。
10. **Slack App OAuth Agent 接入（并入本迭代 Stage 5）**：
    - **接入方式（A）**：单用户自建 Slack App + 预填 Manifest（含 Slack AI Agent / Assistant 特性）+ OAuth 授权安装 + `xapp-` Socket Mode 由守护进程本机直连（零第三方中转服务器，Token 仅存 macOS Keychain）；
    - **对话身份（A）**：Bot / Slack AI Agent 身份（支持自定义人设名与头像，明确标 `APP` 不冒充真人）；
    - **独立设置菜单项**：App 设置窗口新增独立 **「Slack」** 侧栏页，承载授权接入向导、连接状态、**Bot Owner Slack User ID**、**允许私信（DM）开关**、允许频道/成员白名单、提醒目标、在场自动路由、Block Kit 答题转发与 Slack 主人模式远程指令总闸。
11. **分 Stage 推进**：整个升级（含 `001`–`004` 归档）统一在 `005-agy-support` 内按 6 个 Stage/Phase 分阶段实施与验收。

### 假设清单（G1 已批准，2026-12-01）
- **A1（后端与模式正交）**：`moss.agent`（`claude` | `agy`）与 `moss.mode`（`steward` | `host`）是两个独立配置项，形成 2×2 组合，任意切换都走同一套「停旧确证退出 → 互斥铺家 → 启新」自动重启流程。
- **A2（默认保守安全）**：新安装与老用户升级后默认 `sessions.default_agent = "claude"`、`moss.agent = "claude"`、`moss.mode = "steward"`，零破坏性变更。
- **A3（`agy` `ask` 代答按探针实证定级）**：`agy` 官方 `hooks.json` 无 `PermissionRequest`/`Notification` 钩子；T1.1 真机探针实测 `PreToolUse` 对提问工具的拦截能力，若支持则接入外部代答，若不支持则先做到准确状态/错误感知并在文档诚实说明，不编造黑魔法。
- **A4（主人模式保留防自毁底线）**：即使切到 `host` 模式（解除 OS 工作区沙箱、开放文件工具/网络/MCP/任意目录与会话控制），**仍保留极轻量的防自毁护栏**——禁止 Moss 直接篡改自己的 `chat.jsonl`/`inbox/`/`stop/` 或伪造 `cc-moss moss say` / `hook moss-stop`，确保对话记录与审计日志真实可信。
- **A5（主人模式审计与紧急制动）**：主人模式下所有 `cc-moss` 会话操作照常写入 `audit.jsonl`，并提供一键切换回管家模式 / 暂停开关（`moss.enabled = false` 或 `moss.mode = "steward"`），确保未来接 Slack 时随时可熔断。
- **A6（TCC 分阶段治理）**：005 先落地「真实 `readdir` TCC 探针 + 禁止无 TCC daemon 首次拉起默认 tmux server + 主人模式切换时的系统设置引导」；中长期若持有 Apple Developer ID 证书，由稳定签名的 `CC Moss.app`（`SMAppService`）统一承载 Host 执行上下文，实现跨版本免重复授权。

---

## §1 Capability Map（能力地图）

| Module ID | 职责 | 依赖 | 独立可测价值 |
|---|---|---|---|
| `agy-probe` | 隔离环境实测真 `agy` hooks / PID / headless / 退出信号 / `--sandbox` 与 `--settings` 行为，产出 `notes/agy-probe.md` | — | 锁定全部协议与安全事实，消灭猜测 |
| `multi-agent-core` | `moss-core` 多 Agent 抽象：`AgentKind`（`claude`/`agy`）、`AgyAgent`、`hooks_json` 读写、`agy` transcript 解析与搜索、配置项（`sessions.default_agent` / `moss.agent` / `moss.mode`）、`registry`/`event`/`working_directory`（含 `.gemini` 保护）适配 | `agy-probe` | `moss-core` 单测与状态机测试全覆盖双 Agent |
| `agy-sessions-cli` | CLI 全链路支持 `agy`：`setup`/`install`/`doctor` 管 `hooks.json`、`hook --agent agy`、`new --agent`、`restore`/`restart`/`adopt`/`attach`/`ls`/`find`/`pick`/`reconcile` 按 `slot.agent` 分派、进程身份 `TrustedAgy` | `multi-agent-core` | 终端用户即可完整创建、查看、恢复、搜索 `agy` 与 `claude` 混合会话 |
| `moss-dual-backend` | 守护进程 Moss 双后端严格互斥切换（`claude` XOR `agy`）：`Looker` 漂移检测、停旧确证退出、家目录 `.claude/` ↔ `.agents/` 互斥清理铺设、`agy` Moss 启动/收信/回传/阻塞识别、`moss status` 输出 `agent`/`mode` | `agy-sessions-cli` | CLI 可一键互斥切换 Moss 到 `agy` 或回切 `claude`，零双活冲突且保留记忆 |
| `moss-modes-and-ops` | 管家模式（`steward`）vs 主人模式（`host`）双模式护栏与执行策略；新增 `moss inspect` 受控只读诊断、扩展 `moss act`（`restart`/`restart-cancel`/`adopt`/`unarchive`/`send`/`note`/`dispatch` 预留）；TCC `readdir` 探针与默认 tmux 防污染护栏 | `moss-dual-backend` | 管家模式排障能力大幅补齐；主人模式可接管整机与所有会话，为 `006-slack-host` 备齐底座 |
| `macos-app-multi-agent` | 基于 `larry-design` 完成 Claude / AGY / Slack 矢量图标专项设计；macOS App 适配混合会话列表、新建选 Agent、设置 › 通用默认 Agent、设置 › Moss 后端互斥切换（提示并自动重启）与管家/主人模式切换（二次确认 + TCC 引导） | `moss-modes-and-ops` | 日常桌面端零命令行完成双 Agent 管理、Moss 切后端与切模式，图标精致统一 |
| `slack-oauth-agent` | Slack App OAuth 接入（预填 Manifest + OAuth 授权 + Keychain 存双 Token + Socket Mode 守护直连）；Bot Owner ID / DM 开关 / 允许频道与成员白名单；macOS 在场自动路由 + Block Kit 答题/确认双端同步；独立「设置 › Slack」配置页；**Moss 真人级大脑**（全生命周期个人档案、分层作用域记忆、专属知识库与通讯录，跨 Claude/AGY 共享） | `macos-app-multi-agent` | 人不在电脑前即可通过 Slack 与具备完整个人档案、记忆、知识库与通讯录的 Moss 远程协作并统筹整机与所有会话 |
| `docs-and-release` | 中英文 `README` / `docs/guide` / 官网文案与隐私说明同步、安全与架构重型评审（含 `host` 模式、`.agents` symlink 防护与 Slack OAuth/白名单审计）、`picomatch` 复查与发版收尾 | `slack-oauth-agent` | 对外文档与发版闭环 |

---

## §2 多 Agent 抽象与 `agy` 全链路方案

### 2.1 `AgentKind` 与分层适配器
- 在 `moss-core/src/agent/mod.rs` 引入强类型枚举 `AgentKind { Claude, Agy }`（序列化为 `"claude"` / `"agy"`，未知历史字符串安全回退处理）。
- 将仅负责 `parse_hook` 的旧 `Agent` trait 升级/组合为多维度后端适配：
  - **Hook 解析**：`ClaudeAgent`（snake_case，静默 stdout）vs `AgyAgent`（camelCase，`conversationId`/`transcriptPath`/`lastUserInput`/`terminationReason`，stdout 恒输出合法 JSON `{}`）。
  - **Hook 安装**：`settings_json.rs`（`~/.claude/settings.json`）与新增 `hooks_json.rs`（`~/.gemini/config/hooks.json`，在独立命名键 `"cc-moss"` 下原子合并读写、带备份、`--uninstall` 精准移除）。
  - **二进制与进程识别**：新增 `launch::agy_bin()`（`CC_MOSS_AGY_BIN` → PATH `agy` → 常见安装路径）；`process_identity.rs` 扩展 `EntryIdentity::TrustedAgy`，识别 `antigravity` / `agy` 可执行文件及参数。
  - **Transcript 与搜索**：`transcript.rs` 按 `AgentKind` 分派：
    - `claude`：沿用现有 JSONL 逻辑；
    - `agy`：解析 `brain/<id>/.system_generated/logs/transcript.jsonl`（`USER_INPUT`、`PLANNER_RESPONSE`、`ERROR_MESSAGE`、`status: RUNNING|DONE|ERROR`），同时接入 `search.rs`（`cc-moss find` 统一跨 Claude/AGY 搜索，沿用 `redact_kept` 脱敏）。
  - **Provider 边界**：`provider.rs` 与 `restore_source.rs` 明确限定于 `AgentKind::Claude`；`agy` 会话跳过 Anthropic `LaunchSource` 预检，不误报 `config_source_unknown`。

### 2.2 弥补 `agy` 与 Claude 的 3 个核心协议差异
1. **新建无 `--session-id`**：`cc-moss new --agent agy [name]` 启动 `agy` 时在 tmux 会话上设置 `@cc-moss-name <name>` 与 `@managed-by cc-moss`，并传入环境变量 `CC_MOSS_LAUNCH_NAME=<name>`；`agy` 首次 `SessionStart` 钩子携带其生成的 `conversationId` 到达时，hook 自动按当前 `TMUX_PANE` 绑定名字与槽位。恢复时使用 `agy --conversation <conversationId>`。
2. **无 `SessionEnd` 钩子**：
   - 运行中存活统一靠 `pid + pid_start`（`proc_pidinfo` 内核级查询，零外部 `ps`）；PID 通过 T1.1 探针确认来源（环境变量优先，缺则沿 `ppid` 找 `antigravity` 祖先）。
   - 正常退出 vs 意外中断区分：结合 T1.1 探针结果，优先通过 `conversation_summaries.db` / `presence/*.lock` 与退出状态信号区分正常 `/exit` 与强杀/重启崩溃（证据不足时按 `001` 铁律保守记 `interrupted` 可恢复，绝不丢会话）。
3. **无 `claude agents --json`**：
   - `reconcile.rs` 按 `slot.agent` 分治，严禁用 Claude 列表反向判定 `agy` 槽位死亡；
   - `agy` 侧对账扫描活跃 `antigravity` 进程（过滤 `-p`/`--print`/`acp`/`remote-control` 等无头形态），结合 `~/.gemini/antigravity-cli/presence/*.lock` 与只读 `conversation_summaries.db` 认领未登记交互会话并补全标题/transcript 路径。

### 2.3 配置项与向后兼容
在 `config.toml`（`crates/moss-core/src/config.rs`）新增受 `config get|set` 管理的配置键：
- `sessions.default_agent` = `"claude"` | `"agy"`（默认 `"claude"`）
- `moss.agent` = `"claude"` | `"agy"`（默认 `"claude"`）
- `moss.mode` = `"steward"` | `"host"`（默认 `"steward"`）
- 可选 `[agy]` 段：`default_args: Vec<String>`、`permission_mode: PermissionMode`（`bypass` 映射 `--dangerously-skip-permissions`，`default` 走 `agy` 默认模式）。

---

## §3 守护进程 Moss 双后端严格互斥切换架构

### 3.1 单活不变量（Zero Dual-Moss Invariant）
- **唯一控制者**：单一 `cc-moss daemon` 中的唯一 `Looker` + `Keeper`。
- **唯一运行面**：独占 tmux server `tmux -L cc-moss-moss`、唯一角色标记 `@cc-moss-role=moss`、唯一 `<state>/daemon/moss.json`（扩展 `agent`、`mode` 字段）。
- **唯一家目录**：共用 `<state>/moss/`：
  - **共享资产（切换不丢）**：`IDENTITY.md`、`SOUL.md`、`USER.md`、`journal/`、`memory/`、`chat.jsonl`、`SESSIONS.md`、`sessions.json`、`facts.json`、`actions/`、`inbox/`、`stop/`。
  - **互斥托管资产（每次铺家严格清理对端）**：
    - `moss.agent = "claude"`：写入 `CLAUDE.md` + `.claude/{settings.json,settings.local.json,skills/moss-*}`，**删除 `.agents/` 与 `AGENTS.md`**；
    - `moss.agent = "agy"`：写入 `AGENTS.md` + `.agents/{hooks.json,skills/moss-*,settings.json}`（启动传 `--settings <home>/.agents/settings.json`），**删除 `.claude/` 与 `CLAUDE.md`**。
  - 所有目录操作继续严格遵守 `home.rs` 的 `lstat` + `O_NOFOLLOW` 防 symlink 逃逸不变量。

### 3.2 切换与自动重启状态机（见 `diagrams/sequence-moss-switch.html`）
1. 用户在设置页（或 CLI `cc-moss config set moss.agent agy` / `cc-moss moss switch agy`）更改 `moss.agent` 或 `moss.mode`。
2. App 侧先弹出明确提示：「切换后会自动重启 Moss，记忆和对话记录都会保留」（切主人模式另带风险确认与 TCC 状态提示），用户确认后写入配置并进入「切换中 / 重启中」过渡态。
3. 守护进程 `Looker`（≤1s 配置轮询）检测到 `(running.agent, running.mode) != (desired.agent, desired.mode)`：
   - **Step A（停旧）**：终止 `cc-moss-moss` 上全部 Moss pane，等待 `look(socket).liveness == Dead` 且旧 PID 确证退出（超时则写 `moss-error.txt` 并中止，**绝不启动第二份 Moss**）；
   - **Step B（关旧记录 & 清现场）**：registry 关闭旧 Moss 槽位（`end_reason = "switched"`，不发「断了」事件），清理 `moss-blocked.json`、`waiting`、`input-busy`；
   - **Step C（互斥铺家）**：按新 `(agent, mode)` 生成对应的配置、hooks、guard 与 skills，并清除对端托管目录；
   - **Step D（拉起新后端）**：在 `cc-moss-moss` 上拉起新后端（`claude` 或 `agy`），更新 `moss.json`，向 `chat.jsonl` 写入一条系统切换分隔事件，并投递唤醒 prompt 接续 `SESSIONS.md` 与今日 `journal/`。

---

## §4 守护进程 Moss 双模式架构：管家模式（Steward） vs 主人模式（Host）

### 4.1 为什么必须分双模式（而非一刀切放开或锁死）
- **桌面日常场景（Steward）**：用户人在电脑前，只希望 Moss 管会话、答疑问、做体检与排障，不希望任何来自其他会话名的间接提示注入导致 Moss 越界改项目代码或外传密钥。
- **远程整机托管场景（Host，面向未来 006 Slack Bot）**：用户离开电脑，通过 Slack Bot 把整台 Mac 托管给 Moss——此时 Moss **就是这台电脑的代理人**，必须能直接开启/调度新 `claude`/`agy` 会话、读写任意项目、跑维护脚本、统筹所有会话并主动修复故障。

### 4.2 双模式能力与安全矩阵

| 维度 | 管家模式（`steward`，默认） | 主人模式（`host`，完全控制） |
|---|---|---|
| **Claude 后端配置** | `sandbox.enabled = true`、`allowUnsandboxedCommands = false`、`denyRead` 封锁 `~/.claude` / `~/.gemini` / `<state>`、`permissions.deny = FILE_TOOLS`、`network.allowedDomains = []`、`--strict-mcp-config` | **不启用工作区限制沙箱**，开放文件工具、Shell、联网与用户配置的 MCP；仍保留 `PreToolUse` 底线护栏 |
| **AGY 后端配置** | `--sandbox` + `--settings`：`toolPermission = "proceed-in-sandbox"`、`allowNonWorkspaceAccess = false`、`permissions.deny` 封锁 `~/.claude` / `~/.gemini` / `<state>` + `.agents/hooks.json` 严格 `moss-guard` | `--dangerously-skip-permissions` + `--settings`：`enableTerminalSandbox = false`、`allowNonWorkspaceAccess = true`、`toolPermission = "always-proceed"` + `.agents/hooks.json` 底线护栏 |
| **`moss-guard` 底线** | 严白名单（仅受控 Shell + 无害内置工具） | **仅防自毁与防伪造对话**：禁止改写 `chat.jsonl` / `inbox/` / `stop/` / 托管的 `.claude/` or `.agents/` 控制文件、禁止调用 `cc-moss moss say` 与 `hook moss-stop`；其余全部放行 |
| **会话操作与确认** | 仅通过 `moss inspect` + `moss act`；破坏性/启动类动作必须用户点 `[[confirm:]]` 硬按钮 | 可直接执行 `cc-moss new/restore/restart/adopt/send/ls/find/inspect/act`，全部记录 `audit.jsonl`；提供独立总闸（一键切回管家模式 / 暂停） |
| **面向 006 Slack 的安全锚点** | Slack 仅允许查状态、答 `ask`、点 `[[confirm:]]` 按钮 | Slack 走「允许频道 + 允许用户白名单 + 审计日志 + 紧急熔断命令（`/moss pause` / 切回 `steward`）」 |

### 4.3 macOS TCC 分层架构解法（解决 K7 顽疾）
launchd 拉起的 ad-hoc 签名 CLI 天然没有 `~/Documents` / `~/Desktop` / `~/Downloads` 的 TCC `readdir` 权限。设计分三层解决：
1. **可观测性（005 必做）**：守护进程与 `cc-moss doctor` 用受控 `readdir` 探针检测高频会话根目录（从当前活跃会话 `cwd` 汇总受保护前缀，如 `~/Documents`），在 `moss status --json` 与 `doctor` 中明确输出 `tcc` 状态（`ok` / `denied` / `unknown`），不再与「目录不存在」混淆。
2. **防污染护栏（005 必做）**：当用户默认 tmux server 未运行且目标目录位于 TCC 受保护区时，守护进程代办的 `restore` / `new` 若自身无该目录 TCC 权限，**拒绝代为首次拉起默认 tmux server**，改为明确提示用户在终端启动或授予权限（避免拉出一个全员无 TCC 的残废 tmux server）。
3. **主人模式授权与宿主演进（005 引导 + 后续签名升级）**：
   - **005 阶段**：切到主人模式时，设置页明确展示当前守护进程 TCC 状态并提供一键跳转「系统设置 › 隐私与安全性 › 完全磁盘访问权限」与操作说明；同时允许用户通过 App/终端会话或已授权的稳定路径启动守护进程。
   - **长期根治接口**：在守护进程与 App 间预留 `HostRunner` 抽象——后续一旦引入稳定 Apple Developer ID 签名，由 `CC Moss.app`（`SMAppService` 嵌入 LaunchAgent，同 Team ID 签名）承载守护进程，一次授予完全磁盘访问权限即可永久跨版本生效，派发出的全部子会话自动继承完整 TCC 权限。

---

## §5 Moss 受控诊断与运维能力增强（双后端通用）

即便在默认 **管家模式** 下，也彻底解决「看得见故障却修不了」的痛点：
1. **新增只读诊断代理 `cc-moss moss inspect <session> [--json]`**：
   - 经守护进程在沙箱外采集并脱敏后返回：槽位完整元数据、`agent`、进程存活与 `process_binding` 状态、最近 10 条 `events`、`api_failure` / `provider_restart` 详情、**tmux 窗格最后 30 行屏显摘要（经 `redact_kept` 脱敏）**、以及相关近期 `hook.log` / `daemon.log` 错误片段。
2. **扩展 `cc-moss moss act` 动作集**（全部落 `audit.jsonl`）：
   - 低危可逆（免确认）：`unarchive <session>`、`note <session> <text>`、`restart-cancel <session>`
   - 中高危（管家模式走 `[[confirm:]]` 硬校验；主人模式可免按钮直跑并记录审计）：`restart <session>`、`adopt <session>`、`send <session> <text>`、`new <name> -C <dir> [--agent claude|agy]`（为 006 派发奠基）
3. **同步更新托管 Skills**：
   - 更新 `moss-sessions` / `moss-doctor` 模板（双后端共用），教 Moss 遇故障先调 `moss inspect` 看真实原因再给方案，并彻底修正 `find` 引导（不再教用户敲 `! cc-moss find`）。

---

## §6 macOS 菜单栏 App 与设置页设计（遵循 `.sdd/design-voice.md`）

严格遵循平实、无行话、中英双语、诚实告知原则：
- **设置 › 通用（General）**：
  - 新增「**新会话默认用** / **Default for new sessions**」分段/下拉：`Claude Code` / `Antigravity (agy)`（未检测到 `agy` 时灰置并提示安装）；对应 `sessions.default_agent`。
- **设置 › Moss**：
  - 新增「**Moss 使用的助手** / **Assistant for Moss**」：`Claude Code` / `Antigravity (agy)`（对应 `moss.agent`）。切换时弹出轻量确认：「切换到 Antigravity 会重启 Moss，记忆和对话都会保留。」确认后保存配置，状态栏显示「正在切换并重启 Moss…」，就绪后刷新。
  - 新增「**权限模式** / **Permission mode**」：`管家模式（推荐）`（只管会话，不碰你的项目文件）/ `主人模式（完全控制）`（可自由操作电脑和所有会话，适合远程托管）。切到主人模式时弹出二次确认卡片，并附带 macOS 文件夹/磁盘权限检测状态与「打开系统设置」直达按钮。
- **会话列表 & 新建会话表单**：
  - 每条会话行在紧凑位置显示克制的 Agent 标识（`Claude` / `AGY` 小胶囊或柔和标识，不抢状态色、保持 `WorkingRing` 零 CPU 开销）；
  - 新建会话弹窗预选 `sessions.default_agent`，允许单次切换 `Claude Code` / `Antigravity`；
  - `RowActions` 按 `session.agent` 门控（`agy` 会话隐藏 Claude 专属供应商切换/后台 attach 入口）。
- **Moss 对话页顶栏**：展示当前运行的后端与模式标签（如 `Moss · AGY · 管家` / `Moss · Claude · 主人`），切换中显示柔和过渡提示；快捷 slash 命令按当前后端过滤（Claude 展示 `/usage /status /context /cost`，AGY 展示 `/credits /context /diff /help` 等，以 T1.1 探针为准）。
- **UI 图标专项（`larry-design` 工作流）**：
  - 遵循 `larry-design`「单主导演制（`impeccable` + `.sdd/design-voice.md` 品牌真相优先）」：先产出交互式多方向图标对比板（3 套克制方向，覆盖会话行 12–14pt 胶囊/微标、新建弹窗 16pt 选择器、设置页 22×22pt 圆角方块与 Moss 顶栏标识，明暗双主题并列对照），经用户拍板后再转为 Swift 矢量 `Shape` / PDF 资产；
  - 色彩与视觉纪律：Claude 与 AGY 图标保持高辨识度但低视觉噪点，不抢占会话状态色（橙=等你、红=断了、绿=工作），绝不引入高频重绘动画。

---

## §6.5 Slack App OAuth Agent 接入、在场路由与独立「设置 › Slack」窗格（Stage 5）

### 1. 接入与认证架构（方案 A：自建 App + OAuth + Socket Mode 直连）
- **零第三方服务器中转**：延续开源隐私承诺，不通过任何中心中继服务器转发用户的 Slack 对话。
- **引导与 OAuth 授权流**：
  1. `cc-moss` 内置预填 Slack App Manifest（声明 Socket Mode、Interactivity、AI Agent / Assistant 特性、最小 Bot scopes：`chat:write`、`im:history`、`app_mentions:read`、`channels:history`/`groups:history`（按需）、`chat:write.customize`、`users:read`），生成一键打开链接；
  2. 用户在 Slack 创建并走 OAuth 安装授权拿到 Bot Token（`xoxb-`）与 App-Level Token（`xapp-`，`connections:write`），通过本地安全回调或引导页导入后，立即调 `auth.test` 校验并**存入 macOS Keychain**（`kSecClassGenericPassword`，绝不写入 `config.toml` 或日志）；
  3. 守护进程内置轻量 Rust Socket Mode 客户端（`apps.connections.open` → WebSocket `hello` → 3 秒内 `ack` → 异步处理 → `disconnect` 优雅无缝重连 + `event_id` 去重 + 系统休眠唤醒重连）。

### 2. 安全边界与身份控制（与管家/主人模式联动）
- **Bot 身份（方案 A）**：以 Bot / Slack AI Agent 身份回复（支持自定义人设名与头像，保留 Slack 原生 `APP` 标）。
- **显式身份与受众白名单（Fail-Closed）**：
  - `slack.owner_user_id`：绑定唯一的 Bot Owner Slack User ID（`U...`）；
  - `slack.allow_dm`（默认 `true`，但仅限 Owner，可一键关闭拒绝全部私信）；
  - `slack.allowed_user_ids`（默认仅含 Owner；频道中未在白名单的成员 `@Moss` 一律忽略）；
  - `slack.allowed_channels`（精确频道 ID `C...`/`G...` 白名单；拒绝未授权频道与 `bot_id`/回声循环）；
  - `slack.allow_host_commands`（**独立二级总闸**，默认 `false`）：仅当 `moss.mode == "host"` **且** `slack.allow_host_commands == true` **且** 发送者为 `slack.owner_user_id` 时，才允许通过 Slack 执行主人模式远程指令；同时支持在 Slack 发送紧急熔断指令（如暂停或切回管家模式）。

### 3. macOS 在场检测与双向路由
- 复用 `004` 已调研的免 TCC 方案（`CGEventSource.secondsSinceLastEventType` 空闲秒数 + `CGSessionCopyCurrentDictionary` 锁屏 + `NSWorkspace` 休眠/唤醒通知，默认 `<2m` 在场、`≥10m` 或锁屏/睡眠离开，回到在场需 3–5 秒防抖）。
- 开启在场自动路由后：人在电脑前走面板/小莫，离开或锁屏自动将等待中的 `ask` 与重要提醒转推 Slack（Block Kit 按钮/复选/线程回复）；任一端先答即赢并自动撤回另一端卡片（Slack 侧 `chat.update` 锁定已选状态）。

### 4. 独立「设置 › Slack」菜单项（App 设置窗口新侧栏页）
在 `SettingsView` 新增独立侧栏分组 **「Slack」**（遵循 `.sdd/design-voice.md` 图标与语气规范），分区组织全部配置项：
1. **连接与授权**：当前连接状态（工作区名 / Bot 名 / 在线状态）、一键打开配置向导、重新验证 / 断开并清除钥匙串 Token；
2. **谁能和 Moss 说话（安全）**：**Bot Owner 用户 ID**（支持自动识别与手动填入校验）、**允许私信（DM）开关**、允许的成员白名单、允许响应 `@Moss` 的频道列表；
3. **路由与通知**：提醒发送位置（Owner 私信 / 指定频道）、**在场自动切换开关**与离开判定时长、允许在 Slack 回答会话问题开关；
4. **远程控制与人设**：**允许从 Slack 使用主人模式**二级开关（依赖 `moss.mode == host` 且仅限 Owner）、自定义显示名与人设说明、一键暂停 Slack 通道。

### 5. Moss 真人级大脑（并入 Stage 5 · `T5.3` 实现）
按真人标准为 Moss（尤其是 Slack Bot 分身）在 `<state>/moss/` 配备全套大脑（跨 Claude / AGY 双后端无缝共享，切换后端永不删大脑目录）：
- **全生命周期个人档案**：`IDENTITY.md` / `SOUL.md` / `USER.md` + 分频道角色档案 `roles/<channel_id>.md` + 关键决策台账 `decisions/`；所有修订走受控本地/主人指令并留痕，外部 Slack 消息严禁改写人设与规则。
- **分层作用域记忆体系**：短期日志 `journal/YYYY-MM-DD.md` + 稳定 ID 线程归档 `threads/<channel_id>/<root_ts>.md` + 长期语义记忆 `memory/` + 本地 FTS5 增量索引（`brain.db`）；严格按 `scope`（`owner-private` vs `channel:<id>`）隔离检索，杜绝跨群/跨私信串台泄密，并支持每日定时整理沉淀。
- **专属知识库**：`knowledge/<topic-or-project>/` 静态参考文档/SOP/FAQ 目录 + 增量 FTS5 检索 + 按频道/受众绑定可读范围；检索结果一律标注为静态数据，防间接提示注入。
- **通讯录（Contacts）**：`contacts/<user_id>.md` 以稳定 Slack `U…` ID 为主键记录称呼、角色、沟通偏好与协作摘要；`owner-private` 私人备注永不透传到第三方频道，仅在授权上下文中注入当前交互对象的安全摘要。
- **管理入口**：CLI `cc-moss moss brain <profile|memory|knowledge|contacts> ...` + 托管 skill（`moss-brain`）+ App 设置 › Slack / Moss 中提供大脑档案总览、在 Finder 打开与作用域开关。

---

## §7 风险与验证策略

| 风险 | 规避措施 |
|---|---|
| `agy` 钩子变动或 stdout 格式导致 `agy` 报错 | T1.1 先跑真机探针固化契约；`hook --agent agy` 用 `catch_unwind` 兜底永远输出合法 JSON `{}` 并 exit 0 |
| `reconcile` 误把运行中的 `agy` 标为中断 | `reconcile` 严格按 `slot.agent` 分治，补跨双 Agent 混合场景 e2e 回归测试 |
| 切换 `moss.agent` 时产生双 Moss 并发写 `chat.jsonl` | 停旧未确证 `Dead` + 旧 PID 退出前绝不启动新后端；单测与隔离 tmux e2e 覆盖停旧失败/超时路径 |
| 主人模式权限过大造成误操作或对话篡改 | 默认仍为管家模式；切主人模式必须显式二次确认；底线护栏始终锁定对话文件与托管配置；全部操作进 `audit.jsonl` 且一键切回管家模式 |
| 公开仓泄漏隐私 | 提交前强制扫描私有词表与 gitleaks；所有测试使用合成夹具与临时 HOME |

---

## §8 G1 澄清记录（已全部拍板）

- **2026-12-01 G1 批准**：用户批准 A1–A6、Capability Map（7 模块）及两项拍板：
  - **Q1 = A**：主人模式下常规托管操作免确认直接执行并写审计日志，仅不可逆删除（`purge`）保留确认；
  - **Q2 = A**：`cc-moss new --agent agy` 默认带 `--dangerously-skip-permissions`（`--safe` 单次普通模式，可配置 `[agy] permission_mode = "default"`）；
- **2026-12-01 G1 补充拍板**：
  - **UI 图标设计（已拍板 = 方案 B）**：选用**原版 Fill 单色微标 + 品牌色块**——100% 采用 RemixIcon `claude-fill.svg` / `slack-fill.svg`（Apache-2.0）与 `antigravity.google/favicon.svg` 官方拱翼轮廓（24×24 归一化）；会话行采用纯单色模板微标（零状态色冲突），设置侧栏与新建卡片采用 22×22pt 品牌色块（Claude 暖陶 `#D97757` / AGY 谷歌蓝 `#2675EB` / Slack 深梅紫 `#4A154B`）+ 白色原版剪影。
  - **新建会话助手选择交互**：`+ 新会话` 表单中的「助手」行采用**原生 macOS 左右滑动 Segmented Switch 控件**（统一槽道 + 弹性滑块，与设置页交互语言一致，不用双外框大卡片）。
  - **Slack OAuth Agent 并入本迭代 Stage 5**：接入方式选 **A**（自建 App + OAuth 授权 + Keychain + Socket Mode 本机直连，零中转），对话身份选 **A**（Bot / Slack AI Agent）；App 设置窗口新增独立 **「Slack」** 菜单页，承载 **Owner**（绑定后同时展示 Owner 的用户名与 Slack User ID，如 `@alice · U0123456789`）、允许私信（DM）开关、白名单频道/成员、在场自动路由与远程主人模式总闸。
  - **Moss 真人级大脑（`T5.3`）**：纳入本迭代 Stage 5 实现（不拆 006），提供全生命周期人格档案、分层记忆 + FTS5 索引（严格隔离私密区与频道区）、知识库与通讯录。
  - **T1.1 实测定案（A3）**：`agy` 的 `ask_question` 仅做状态感知（`PreToolUse(matcher="ask_question")` 0 字节透传标 `waiting_answer`，`PostToolUse` 清 attention），不接入外部代答。
  - **2026-12-01 补充定标（主人模式提问全量转 Slack + 原生 Block Kit 选项交互）**：
    - 开启 **主人模式（`moss.mode = "host"`）** 且已绑定 Slack Owner 后，所有会话经由 hooks 捕获的待决问题（权限审批、`AskUserQuestion` 单选 / 多选 / 多题批问）**自动通过 Slack 私信推送给 Owner**（不再受「离开电脑时长」阈值限制）。
    - **原生 Slack Block Kit 交互 UI/UX 规范**：
      - **权限审批**：`header` + `context`（Agent/项目/工具）+ 脱敏命令摘要 + 原生按钮（`style: "primary"` 允许 / `style: "danger"` 拒绝）。
      - **单选提问（2–4 项）**：`section` 展示题干与各选项说明 + 底部一键原生按钮（首推项 `primary`，一键即选）+ `✏️ 自定义回复…`（拉起 Slack 原生 Modal `views.open` 输入自由文本）；**5 项及以上**改用原生 `radio_buttons` + 确认按钮。
      - **多选提问（`multiSelect: true`）**：原生 `checkboxes` 多选列表（含选项标题与副说明）+ `✅ 提交所选` 按钮 + `✏️ 补充说明…`（Modal）。
      - **多题组合提问**：单张卡片内按 `divider` 排布原生 `radio_buttons` / `checkboxes`，底部单按钮一次性提交，避免刷屏。
      - **实时回写防重复**：点击确认（严格校验 `user.id == owner_user_id`）后 3 秒内 ACK，调用 `ask answer` 放行并立即 `chat.update` 将原卡片按钮替换为只读回执（`✅ 已选择：…`）；若已在 Mac 本地作答或超时，同样 `chat.update` 置灰收口为「已在本地处理 / 已过期」。
