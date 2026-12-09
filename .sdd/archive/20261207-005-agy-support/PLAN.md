# PLAN — 005-agy-support：Google `agy` 支持、Moss 双后端/双模式与 Slack OAuth Agent + 真人级大脑（6 Phase × 12 Task）

## 配套文档

| 文档 | 用途 |
|---|---|
| `DESIGN-agy-support.md` ⭐ | 权威设计（G1 2026-12-01 已批；A1–A6、Q1=A、Q2=A、`larry-design` 图标专项、Slack OAuth 方案 A + 独立设置页） |
| `notes/drivers-evidence.md` | 立项依据、三层权限墙实证与 S0 复发检查 |
| `notes/agy-facts.md` | `agy` v1.5.20 实测与官方文档事实（含 T1.1 探针清单） |
| `notes/current-state-baseline.md` | 现有 `cc-moss` 三档基线盘点 |
| `notes/code-anchors-verified.md` | 代码锚点核实表（2026-12-01） |
| `diagrams/architecture-multi-agent-moss.html` | 多 Agent、Moss 双后端/双模式与 Slack OAuth Agent 架构图 |
| `diagrams/sequence-moss-switch.html` | Moss 后端/模式互斥切换与自动重启时序图 |

## 铁律

- 每个任务先写 spec 入 `tasks/draft/` 并通过 `sdd-gate.sh`（G3）再移入 `todo/` 开工；实施全程落 `feature/005-agy-support`（或子分支合回），S6 无损 squash 合入 `main`
- 合入候选 L2 绿：`cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test --all`；App 改动跑 `apps/macos/scripts/swift.sh test`；站点改动跑 `pnpm -s build && pnpm -s test`
- 隔离环境红线：所有探针、单测、e2e 只用独立 tmux socket 与临时 `HOME` / `CC_MOSS_STATE_DIR`，绝不碰用户真实 `~/.claude`、`~/.gemini`、真实钥匙串/Slack 工作区与运行中的 tmux server
- 公开仓红线：提交前必跑私有词表扫描与脱敏检查；正文不出现主机名、内网 IP、个人账号、私有仓名与凭据
- 文案遵循 `.sdd/design-voice.md`；UI 与图标专项遵循 `larry-design` 工作流；README 与 guide 中英同步
- 宿主事实见 `.sdd/config.md`

## 总览（分 Stage 推进）

| Phase | Stage 主题 | Task | 仓 | 价值 |
|---|---|---|---|---|
| **P1** | Stage 1（MVP）：`agy` 会话端到端支持 | T1.1–T1.3 | cc-moss | 真机探针固化 `agy` 契约；终端 CLI 完整支持创建、查看、恢复、搜索、选择 `claude` + `agy` 混合会话 |
| **P2** | Stage 2：守护进程 Moss 双后端严格互斥切换 | T2.1 | cc-moss | Moss 可在 `claude` / `agy` 间切换并自动重启，零双活冲突且共用记忆与对话记录 |
| **P3** | Stage 3：管家/主人双模式 + 排障增强 + TCC 护栏 | T3.1–T3.2 | cc-moss | 管家模式补齐 `moss inspect` 与扩展 `moss act`；支持切换主人模式（常规操作免确认写审计）并落地 TCC 探测与防污染 |
| **P4** | Stage 4：`larry-design` 图标专项与 macOS App 多 Agent / Moss 适配 | T4.1–T4.2 | cc-moss | 精细设计 Claude/AGY 矢量图标；面板区分双 Agent、新建可选；设置页可配默认 Agent、切 Moss 后端（提示自动重启）与切管家/主人模式 |
| **P5** | Stage 5：Slack OAuth Agent、在场路由、独立设置页与 Moss 真人级大脑 | T5.1–T5.3 | cc-moss | 自建 Slack App OAuth + Keychain + Socket Mode 直连；独立「设置 › Slack」窗格；为 Moss 配备全生命周期个人档案、分层作用域记忆、专属知识库与通讯录 |
| **P6** | Stage 6：收口评审、文档同步与发版 | T6.1 | cc-moss | 中英文档与官网同步、整迭代安全/架构重型评审（R1）、`picomatch` 复查、全量 L3 与正式发版 |

## 依赖图

```text
P1 (MVP)  T1.1 agy 探针 ──► T1.2 moss-core 多 Agent ──► T1.3 CLI 全链路 agy
                                                              │
                                           ┌──────────────────┴──────────────────┐
                                           ▼                                     ▼
P2        T2.1 守护进程 Moss 双后端互斥 ◄──┘                              T4.1 larry-design 图标 + App 多 Agent 与通用设置
                   │                                                             │
                   ▼                                                             │
P3        T3.1 moss inspect 与扩展 moss act                                      │
                   │                                                             │
                   ▼                                                             │
          T3.2 管家/主人双模式与 TCC 护栏 ───────────────────┬───────────────────┼──► T4.2 App Moss 设置与对话页
                                                             ▼                   │            │
P5                                                 T5.1 Slack OAuth + Socket Mode│            │
                                                             │                   │            │
                                                             └───────────────────┴────────────▼
                                                                             T5.2 在场路由 + 独立「设置 › Slack」窗格
                                                                                              │
                                                                                              ▼
P6                                                                           T6.1 文档、重型评审（R1）与发版
```

- **关键路径**：`T1.1 → T1.2 → T1.3 → T2.1 → T3.1 → T3.2 → T5.1 → T5.2 → T6.1`
- **并行窗口**：
  - `T1.3`（Stage 1 MVP）完成后，`T2.1 → T3.1 → T3.2`（Rust 守护进程线）与 `T4.1`（`larry-design` 图标专项 + Swift App 线）并行；
  - `T3.2` 完成后，`T5.1`（Rust Slack OAuth / Socket Mode 守护端）与 `T4.2`（Swift 设置 › Moss 与对话页）并行，在 `T5.2` 汇合。
- **阶段验收节奏**：P1 完成即达终端 MVP 验收点；P2/P3 完成本机 CLI 验收双后端与双模式；P4 完成桌面端双 Agent + 图标验收；P5 完成真实 Slack 工作区收发与在场切换验收；P6 收口发版。

## 任务

**T1.1 `agy` 真机隔离探针**【cc-moss】：在临时 HOME 与独立 tmux socket 上实测 `agy` `SessionStart`/`PreInvocation`/`PostToolUse`/`Stop`/`PreToolUse` 实际 JSON 与 stdout 要求；实测 hook 进程环境变量与 `ppid` 到 `antigravity` 主进程的层级；实测 `-p`/`--print` 无头过滤与 `/exit` vs `SIGKILL` 下的退出信号（`presence/*.lock`、`conversation_summaries.db`、pane 状态）；实测 `agy --sandbox --settings` 的权限边界、`trustedWorkspaces` 与 `ask_question` 拦截可行性；产出 `notes/agy-probe.md` 固化全部协议契约。验收：六项探针（P1–P6）全部附原始实证输出并给出明确选型结论，测试结束无残留进程、未触碰真实 `~/.gemini` 与默认 tmux。

- 文件：`.sdd/005-agy-support/notes/agy-probe.md`
- 依赖：—
- commit：`docs(sdd): record isolated agy hook and sandbox probe`

**T1.2 `moss-core` 多 Agent 抽象与 `agy` 底座**【cc-moss】：在 `agent/mod.rs` 引入 `AgentKind` 与 `agent/agy.rs`（`AgyAgent` 解析 camelCase hooks）；新增 `hooks_json.rs` 实现 `~/.gemini/config/hooks.json` 的独立命名键 `"cc-moss"` 增量合并与卸载；扩展 `config.rs` 新增 `sessions.default_agent`、`moss.agent`、`moss.mode`、`[agy]` 与 `[slack]` 配置结构并接入 `KEYS`/`check_setting`/`get_setting`/`set_in_text`；打通 `event.rs` 与 `registry.rs` 写入真实 `slot.agent`（消除硬编码 `'claude'`，保持 `SCHEMA_VERSION = 2` 兼容）；扩展 `transcript.rs` 与 `search.rs` 按 `agent` 分发解析 `agy` `transcript.jsonl` 并接入 FTS5 脱敏索引；在 `working_directory.rs` `USER_CONFIG` 增加 `.gemini` 保护，并扩展 `launch_args.rs` 支持 `--agent` 与 `agy` 无头识别。验收：`cargo test -p moss-core` 全绿，覆盖 `AgyAgent` 状态机、`hooks_json` 幂等合并/卸载、`agy` transcript 解析与搜索、配置向后兼容与 `.gemini` 目录保护，且不破坏任何既有 Claude 单测。

- 文件：`crates/moss-core/src/{agent/mod,agent/agy,hooks_json,config,event,registry,transcript,search,working_directory,launch_args,provider}.rs` 及对应 tests
- 依赖：T1.1
- commit：`feat(core): add multi-agent abstraction and agy support`

**T1.3 CLI 全链路 `agy` 会话支持**【cc-moss】：扩展 `main.rs` pre-clap `hook` 路由支持 `--agent claude|agy`（兼容历史无 `--agent` 钩子，AGY 模式恒输出合法 JSON `{}` 且 exit 0，保 p95 < 30ms）；扩展 `cmd/setup.rs`、`cmd/install.rs`、`cmd/doctor.rs` 检测并安装/卸载/体检 `agy` hooks 与二进制；新增 `launch::agy_bin()` 与 `process_identity::TrustedAgy`；升级 `new.rs` 支持 `--agent` 与 `sessions.default_agent`（默认 bypass、`--safe` 单次普通模式，用 tmux/env 绑定新建 `agy` 会话名）；升级 `restore.rs`/`restart.rs`/`adopt.rs`/`attach.rs` 按 `slot.agent` 分派（`agy --conversation <id>`，跳过 Claude 专属 provider 预检）；升级 `reconcile.rs` 按 `slot.agent` 分治（严禁 `claude agents` 误杀活 `agy` 会话，并认领未登记交互 `agy` 会话）；更新 `ls.rs` 表格与 `pick/` 展示 agent 标识。验收：隔离 tmux + 假 `agy` 端到端测试覆盖 `setup → new --agent agy → hook → ls → pick → kill-server → restore → find` 全链路，且与假 `claude` 混合并行时互不误伤，L2 全绿。

- 文件：`crates/cc-moss/src/{main,reconcile}.rs`、`crates/cc-moss/src/cmd/{hook,setup,install,doctor,launch,new,restore,restart,adopt,attach,ls,find,process_identity}.rs`、`crates/cc-moss/src/pick/*`、`crates/cc-moss/tests/fixtures/fake-agy`、e2e 测试
- 依赖：T1.2
- commit：`feat(cli): end-to-end agy session management and reconcile`

**T2.1 守护进程 Moss 双后端严格互斥与 `agy` 运行时**【cc-moss】：扩展 `moss/mod.rs` 的 `Stored` 与 `Report` 输出 `agent` 与 `mode`；在 `moss/home.rs` 实现按后端互斥铺家（`claude` 写 `CLAUDE.md` + `.claude/` 并清 `.agents/`，`agy` 写 `AGENTS.md` + `.agents/{hooks.json,settings.json,skills/}` 并清 `.claude/`，全链路保持 `O_NOFOLLOW`/`lstat` 防逃逸，共享人设/日记/记忆/`chat.jsonl`）；在 `cmd/moss.rs` `Looker` 实现 `(agent, mode)` 漂移检测与原子切换状态机（停旧 pane → 确证 `Dead` 与旧 PID 退出 → 关闭旧槽位 `switched` → 重铺家 → 拉起新后端；停旧未确证绝不启新）；适配 `moss/inbox.rs`、`reply.rs`、`slash.rs`、`account.rs` 与 `cmd/moss_talk.rs` 支持 `agy` TUI 收信、回传、阻塞识别与命令；新增 `cc-moss moss switch <claude|agy>` 并兼容 `config set moss.agent`。验收：隔离 tmux e2e 验证 `claude → agy → claude` 双向切换自动重启、零双活并存、停旧超时保护、聊天记录与 `journal/` 无损延续，L2 全绿。

- 文件：`crates/moss-core/src/moss/{mod,home,keeper,inbox,reply,slash,account}.rs`、`crates/cc-moss/src/cmd/{moss,moss_talk,daemon,doctor}.rs`、`crates/cc-moss/templates/moss/*`、e2e 测试
- 依赖：T1.3
- commit：`feat(moss): mutually exclusive claude and agy daemon switching`

**T3.1 受控只读诊断 `moss inspect` 与扩展 `moss act`**【cc-moss】：新增 `cc-moss moss inspect <session> [--json]`（经守护进程采集脱敏快照：完整状态、进程绑定、近 10 条事件、`api_failure`/`provider_restart` 详情、脱敏后 tmux 窗格末 30 行屏显与近期日志错误）；扩展 `cmd/act.rs` 新增低危动作 `unarchive`/`note`/`restart-cancel` 与中高危动作 `restart`/`adopt`/`send`/`new`（统一入 `audit.jsonl`）；同步更新 `moss-sessions` 与 `moss-doctor` 托管 skills（双后端共用，遇故障先调 `moss inspect`，彻底修正 `find` 引导文案不再提示 `! cc-moss find`）。验收：单测与隔离 e2e 覆盖 `moss inspect` 脱敏（凭据不外泄）及全部新增 `moss act` 动作的权限校验、审计落盘与双后端调用，L2 全绿。

- 文件：`crates/moss-core/src/moss/{act,home}.rs`、`crates/cc-moss/src/cmd/{act,moss,checkup}.rs`、`crates/cc-moss/templates/moss/skills/{moss-sessions,moss-doctor}/SKILL.md`、tests
- 依赖：T2.1
- commit：`feat(moss): add moss inspect and expand daemon-brokered actions`

**T3.2 管家/主人双模式护栏与 macOS TCC 护栏**【cc-moss】：扩展 `moss/guard.rs` 与双后端配置生成器实现 `steward`（管家默认：强 OS 沙箱 + 严工具白名单 + `moss act` 高危必点按钮）与 `host`（主人模式：解除工作区沙箱，开放文件/Shell/网络/MCP 与任意目录，保留防自毁/防伪造对话底线护栏；常规托管操作免确认直跑写 `audit.jsonl`，仅 `purge` 保留确认）；实现 `moss.mode` 切换自动重启与一键退回管家模式；新增真实受保护目录 `readdir` TCC 探针并暴露于 `doctor` 与 `moss status --json`（`tcc` 字段）；守护进程在自身缺 TCC 且默认 tmux 未运行时拒绝首次拉起默认 tmux server 并返回可操作引导。验收：双模式安全单测与变异测试（底线护栏在 `host` 模式下仍拦截伪造 `chat.jsonl`/`moss say`/改托管配置；`steward` 拦截越界与未知工具）；TCC 探针与防污染护栏单测全绿，L2 全绿。

- 文件：`crates/moss-core/src/moss/{guard,mod}.rs`、`crates/cc-moss/src/cmd/{moss,act,doctor,daemon,working_directory}.rs`、`crates/cc-moss/templates/moss/{CLAUDE,SECURITY}.md`、tests
- 依赖：T3.1
- commit：`feat(moss): steward and host modes with macOS TCC guardrails`

**T4.1 `larry-design` 图标专项与 macOS App 多 Agent / 通用设置**【cc-moss】：按 `larry-design` 流程先产出 Claude Code、Google Antigravity (`agy`) 与 Slack 设置图标的 3 套视觉方向对比板（覆盖 12/14/16/22pt 明暗双主题，遵守 `.sdd/design-voice.md` 配色与克制原则），经用户拍板后转为 Swift 矢量资产；`MossKit/Snapshot.swift` 解码 `agent`（缺省回退 `"claude"` 兼容旧 CLI）；`NewSession.swift` 支持传 `--agent`；`RowActions.swift` 按 `session.agent` 门控 Claude 专属动作；`Components.swift` 在会话行渲染精雕的 `Claude`/`AGY` 矢量图标（保持 `WorkingRing` 零空闲 CPU）；`SessionForms.swift` 新建表单默认预选 `sessions.default_agent` 并支持单次切换；`SettingsView.swift`（General）新增「新会话默认用」设置项。验收：图标对比板经用户选定；`apps/macos/scripts/swift.sh test` 全绿；中英明暗离屏渲染覆盖混合会话行、新建表单与通用设置页。

- 文件：`apps/macos/Sources/MossKit/{Snapshot,NewSession,RowActions,PermissionMode}.swift`、`apps/macos/Sources/CCMoss/{AgentIcons,Components,SessionForms,SettingsView,PanelView,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/*`
- 依赖：T1.3
- commit：`feat(app): multi-agent icons, sessions and default agent setting`

**T4.2 macOS App 设置 › Moss 双后端/双模式切换与对话页适配**【cc-moss】：`MossStatus.swift` 解码 `agent`/`mode`/`tcc`；`MossCommand.swift` 按当前后端返回对应可用 slash 命令；`MossSettings.swift` 新增「Moss 使用的助手」（`Claude Code`/`Antigravity`，配矢量图标，未安装提示，切换时弹出「将自动重启 Moss，记忆和对话保留」确认并显示重启中状态）与「权限模式」（`管家模式`/`主人模式`，切主人模式弹二次风险确认卡片并展示 TCC 检测结果与「打开系统设置」直达按钮）；`MossPage.swift` 顶栏展示当前后端与模式标签及切换过渡态。验收：`apps/macos/scripts/swift.sh test` 全绿；离屏渲染与 `--click` 探针覆盖后端切换确认、主人模式风险确认、TCC 缺权提示与 Moss 对话页（中英明暗）。

- 文件：`apps/macos/Sources/MossKit/{MossStatus,MossCommand}.swift`、`apps/macos/Sources/CCMoss/{MossSettings,MossPage,MossModel,Render,Localizable*}.swift`、`apps/macos/Tests/MossKitTests/*`
- 依赖：T3.2、T4.1
- commit：`feat(app): Moss backend switch, steward/host mode and TCC guide`

**T5.1 Slack OAuth Agent 接入与 Socket Mode 守护通道（CLI + Daemon）**【cc-moss】：在 `moss-core/src/slack/` 实现自建 Slack App 预填 Manifest（含 AI Agent / Assistant 能力与最小 Bot scopes）、OAuth 授权安装与 `auth.test` 校验、macOS Keychain 安全存双 Token（`xoxb-` / `xapp-`，零明文落盘、零日志输出）；实现轻量 Rust Socket Mode 客户端（`apps.connections.open`、`hello`、3 秒内 `ack`、`event_id` 去重、`disconnect` 无缝刷新重连、429 `Retry-After` 退避与唤醒重连）及 Web API 发消息/线程/更新卡片；实现 Fail-Closed 安全校验（`slack.owner_user_id`、`slack.allow_dm` 私信开关、`slack.allowed_user_ids` 成员白名单、`slack.allowed_channels` 频道白名单、过滤 `bot_id`/回声）；实现与管家/主人模式联动（`slack.allow_host_commands` 独立二级总闸，仅限 Owner 生效，支持 Slack 一键熔断暂停或切回管家模式）；提供 `cc-moss slack setup|status|test|disconnect` CLI。验收：录制信封与注入 HTTP/WebSocket 单测全绿（覆盖 ack/去重/重连/白名单拒外人/DM 关闭拒私信/非 Owner 拒主人指令/Token 脱敏），真实开发工作区 @Moss 与 Owner DM 端到端收发验证通过，L2 全绿。

- 文件：`crates/moss-core/src/slack/*`、`crates/cc-moss/src/cmd/{slack,daemon,moss}.rs`、tests
- 依赖：T3.2
- commit：`feat(slack): OAuth Slack App setup, Keychain tokens and Socket Mode daemon`

**T5.2 macOS 在场检测、桌面↔Slack 双向路由与独立「设置 › Slack」窗格**【cc-moss】：实现免 TCC macOS 在场检测状态机（`CGEventSource` 空闲秒数 + `CGSessionCopyCurrentDictionary` 锁屏 + `NSWorkspace` 休眠/唤醒，默认 `<2m` 在场 / `≥10m` 或锁屏离开 + 回到在场 3–5 秒防抖）；打通桌面与 Slack 双向路由（在场走小莫/面板，离开或锁屏自动将等待中的 `ask` 与重要提醒转推 Slack Block Kit 按钮/复选/线程回复，双端先答者胜并自动撤回另一端卡片，Slack 侧 `chat.update` 锁定结果；小莫菜单提供一键「回到桌面」）；在 App 设置窗口新增独立 **「Slack」** 侧栏菜单页（遵循 `.sdd/design-voice.md` 与 `larry-design`）：连接状态与 OAuth 授权向导、**Bot Owner Slack 用户 ID**（自动识别 + 手动编辑校验）、**允许私信（DM）开关**、允许成员/频道白名单管理、提醒目标、在场自动路由与离开阈值、允许在 Slack 答题开关、**允许从 Slack 使用主人模式**二级总闸与自定义人设/一键暂停。验收：Rust 在场状态机与路由单测 + Swift 设置页与向导测试全绿；中英明暗离屏渲染与 `--click` 探针覆盖独立 Slack 设置页全部控件与向导步骤；真机模拟离开/锁屏验证 `ask` 转推 Slack、Slack 点按钮后会话继续且桌面卡片自动撤回。

- 文件：`crates/moss-core/src/presence.rs`、`crates/cc-moss/src/cmd/{slack,ask,daemon}.rs`、`apps/macos/Sources/MossKit/{SlackConfig,AlertRouter}.swift`、`apps/macos/Sources/CCMoss/{SlackSettings,SlackWizard,SettingsView,PetMenu,Localizable*}.swift`、tests
- 依赖：T5.1、T4.2
- commit：`feat(slack): presence routing, Block Kit answers and Slack settings pane`

**T5.3 Moss 真人级大脑（个人档案、分层记忆、知识库与通讯录）**【cc-moss】：在 `<state>/moss/` 建立跨 Claude/AGY 共享的完整大脑目录与数据结构（`IDENTITY/SOUL/USER` + `roles/<channel_id>.md` 分频道角色 + `decisions/` 决策台账、`journal/` + `threads/<channel_id>/<root_ts>.md` 稳定 ID 线程归档 + `memory/` 长期语义记忆、`knowledge/<topic>/` 专属知识库、`contacts/<user_id>.md` 通讯录），并在 `moss/home.rs` 明确保护大脑目录在切换后端时永不被删；基于 SQLite FTS5 建立 `brain.db` 增量检索索引，强制按 `scope`（`owner-private` vs `channel:<id>`）做确定性作用域隔离（杜绝跨群泄密与第三方频道读取私人备注/私有档案，所有检索结果标静态数据防提示注入）；实现每日记忆整理沉淀任务与受控 `cc-moss moss brain <profile|memory|knowledge|contacts|context> ...` CLI 及托管 `moss-brain` skill；在 App 设置 › Moss / Slack 补充大脑总览、在 Finder 打开与知识库/通讯录作用域管理入口。验收：Rust 单元测试覆盖跨作用域隔离防泄密（外部频道读 `owner-private` 必拒）、稳定 ID 线程归档防频道改名丢失、FTS5 检索与脱敏、切换 Claude/AGY 后端后大脑数据 100% 完整保留，以及受控外部消息禁止改写 `SOUL`/`IDENTITY` 变异必红；L2 与 Swift 测试全绿。

- 文件：`crates/moss-core/src/moss/brain/*`、`crates/moss-core/src/moss/home.rs`、`crates/cc-moss/src/cmd/brain.rs`、`crates/cc-moss/templates/moss/skills/moss-brain/SKILL.md`、`apps/macos/Sources/CCMoss/{MossSettings,SlackSettings}.swift`、tests
- 依赖：T5.1、T5.2
- commit：`feat(moss): persona lifecycle, scoped memory, knowledge base and contacts brain`

**T6.1 文档同步、重型评审（R1）与发版收尾**【cc-moss】：中英同步更新 `README.md` / `README.en.md`、`docs/guide.md` / `docs/guide.en.md`、`site/`（产品页、FAQ、隐私说明与 `changelog.json`）；执行整迭代多维度独立评审（安全维度必含：`.agents` symlink 防护、`host` 模式底线与审计、双后端零双活互斥、TCC 防污染、Slack OAuth/Keychain/Owner & DM & 频道白名单审计、大脑 `owner-private` 跨群防泄密审计、公开仓私有词与 gitleaks 扫描）；修复全部 Critical/Important 发现并跑全量 L3（Rust + Swift + site）；同步复查 `picomatch` 豁免到期项（2026-12-18 前）；经用户最终授权后执行无损 squash 集成与发版。验收：L3 全绿、隐私/安全扫描 0 命中、交付报告四桶与 `E2E/DISTILL/REPORT` 齐备。

- 文件：`README*.md`、`docs/guide*.md`、`CHANGELOG.md`、`site/*`、`.sdd/005-agy-support/reports/*`
- 依赖：T5.3
- commit：`docs: multi-agent agy, Moss modes and Slack OAuth agent`

## Kanban

| Task | 仓 | 依赖 | 状态 | SDD | 验收锚点 |
|---|---|---|---|---|---|
| **T1.1** `agy` 真机隔离探针 | cc-moss | — | ✅ Done | — | P1–P6 六项探针原始实证入 `notes/agy-probe.md`，零污染真实环境 |
| **T1.2** `moss-core` 多 Agent 抽象与 `agy` 底座 | cc-moss | T1.1 | ✅ Done | — | `AgyAgent`/`hooks_json`/transcript/search/config/`.gemini` 保护单测全绿 |
| **T1.3** CLI 全链路 `agy` 会话支持 | cc-moss | T1.2 | ✅ Done | — | 假 `agy` + 假 `claude` 混合 e2e（setup/new/hook/ls/pick/restore/reconcile/find）全绿 |
| **T2.1** 守护进程 Moss 双后端严格互斥与 `agy` 运行时 | cc-moss | T1.3 | ✅ Done | — | `claude ↔ agy` 自动重启零双活、停旧超时保护、记忆/聊天无损延续 e2e 绿 |
| **T3.1** 受控只读诊断 `moss inspect` 与扩展 `moss act` | cc-moss | T2.1 | ✅ Done | — | `inspect` 脱敏快照 + 7 项新 `act` 动作与审计/双后端 skills 全绿 |
| **T3.2** 管家/主人双模式护栏与 macOS TCC 护栏 | cc-moss | T3.1 | ✅ Done | — | `steward`/`host` 底线护栏变异必红 + `readdir` TCC 探针与默认 tmux 防污染绿 |
| **T4.1** `larry-design` 图标专项与 App 多 Agent / 通用设置 | cc-moss | T1.3 | ✅ Done | — | 图标多方案比选定稿 + Swift 测试绿 + 混合会话行/新建/默认 Agent 离屏验收 |
| **T4.2** macOS App 设置 › Moss 切换与对话页适配 | cc-moss | T3.2,T4.1 | ✅ Done | — | Swift 测试全绿 + 后端重启提示/主人模式二次确认/TCC 引导离屏与点击探针绿 |
| **T5.1** Slack OAuth Agent 接入与 Socket Mode 守护通道 | cc-moss | T3.2 | ✅ Done | — | OAuth/Keychain/Socket Mode/Owner+DM+频道白名单单测 + 开发工作区收发验收 |
| **T5.2** 在场路由、Block Kit 答题与独立「设置 › Slack」窗格 | cc-moss | T5.1,T4.2 | ✅ Done | — | 在场状态机 + Block Kit 双端同步撤回 + 独立 Slack 设置页全部开关离屏与真机绿 |
| **T5.3** Moss 真人级大脑（个人档案、分层记忆、知识库与通讯录） | cc-moss | T5.1,T5.2 | ✅ Done | — | 四件套目录与 `brain.db` 作用域隔离防串群泄密 + 切后端零丢失 + 禁改人设变异必红 |
| **T6.1** 文档同步、重型评审（R1）与发版收尾 | cc-moss | T5.3 | ✅ Done | — | 中英文档与站点绿 + 安全/架构重型评审修复 + 全量 L3 与隐私扫描 0 命中 |

## 日志

<!-- SKIP-GATE / AMEND / DISTILL / E2E / REPORT / RETRO 行追加在这里；空是健康态 -->
- G0 2026-12-01: 立项完成；`001`–`004` 归档提交 `b0f562e`，`design-voice.md` 提升至 `.sdd/design-voice.md`；驱动证据与 S0 复发检查入 `notes/drivers-evidence.md`。
- G1 2026-12-01: 设计批准 approved-by=user（`DESIGN-agy-support.md`、A1–A6、Q1=A、Q2=A、Capability Map 与两张 archify 架构/时序图；全部升级在 `005` 内分 Stage 推进）。
- G1-AMEND 2026-12-01: 经用户审阅 `playground.html` 后补充两项并批准：① `T4.1` 增加 `larry-design` 图标专项（Claude / AGY / Slack 图标多方案比选）；② 并入 Stage 5（`T5.1` Slack App OAuth Agent + Keychain + Socket Mode 本机直连，方案 A + Bot 身份；`T5.2` macOS 在场检测、Block Kit 双向路由与独立「设置 › Slack」窗格，含 Bot Owner User ID、允许私信 DM 开关、频道/成员白名单、远程主人模式总闸），原 Stage 5 收尾顺延为 Stage 6（`T6.1`）。
- G2 2026-12-01: 编排批准 approved-by=user（「没问题，可以开工了 with agent-team」）；Stage 5 Slack 接入与对话设计可借鉴本机已有 Slack agent 实践经验（仅提炼通用协议与防坑经验，不写入任何私有仓/工作区/账号信息）。
- ROADMAP 2026-12-01: 用户明确指示不拆到 `006`，将 Moss 真人级大脑（全生命周期个人档案、分层作用域记忆、专属知识库与通讯录）直接并入 `005` Stage 5 作为 **`T5.3`** 实现（总计 6 Phase × 12 Task）。
- STATUS 2026-12-07: 12/12 任务与 R1/R2/真机 E2E 全部完成（含 `b8ef430` AGY effort 恢复修复与 `new`/`restore`/`restart` SSH 环境变量清理对齐）；`feature/005-agy-support` 已线性承接于 `feature/007-moss-kube-agent`，按方式 1 归档至 `.sdd/archive/20261207-005-agy-support/`。
- E2E 2026-12-05: 完成隔离 L3（Rust 1,360 passed / Swift 1,028 passed / Site 77 passed / 0 vulnerabilities / 私有词扫描 0 命中）与真机 Steward/Host E2E（见 `reports/real-device-e2e-steward-host.md`）。
- DISTILL 2026-12-07: 固化多 Agent 抽象不变量（`agy` `PreToolUse` 0 字节 stdout、重启剥离 `SSH_*` 与冲突 `--effort`、Moss 双后端严格互斥锁、Slack Keychain + Fail-Closed 门禁与 `brain.db` SQL 作用域硬隔离）至 `crates/moss-core` 与下游 `007-moss-kube-agent`。
- REPORT 2026-12-07: 完成 = Stage 1–6 全部 12/12 任务（`T1.1`–`T6.1`，见 `reports/delivery.md`、`reports/security-arch-review-r1.md`、`reports/r2-review-and-cleanup.md`）；新独立 = `006-rex-ghostty-craft`（Rex/Ghostty 工艺与 `HostBackend`）与 `007-moss-kube-agent`（数字员工双平面隔离、人味沟通、富产物交付、主动巡检与内嵌 Web 控制台）；分支 `feature/005-agy-support` 代码已完整线性承接于 `feature/007-moss-kube-agent`，随 `007` 整链合入 `main`。

## 推进节奏

1. **Stage 1（P1 MVP）**：`T1.1`（隔离探针）→ `T1.2`（`moss-core`）→ `T1.3`（CLI 全链路）。完成即达终端 MVP 验收点。
2. **并行波 A（Stage 2/3 ∥ Stage 4a）**：`T1.3` 绿后，Rust 线推进 `T2.1 → T3.1 → T3.2`，设计与 Swift 线并行推进 `T4.1`（`larry-design` 图标专项 + App 多 Agent）。
3. **并行波 B（Stage 4b ∥ Stage 5a）**：`T3.2` 绿后，`T4.2`（设置 › Moss）与 `T5.1`（Slack OAuth + Socket Mode 守护端）并行。
4. **汇合收尾（Stage 5b → Stage 6）**：`T5.2`（在场路由 + 独立「设置 › Slack」窗格）→ 真机验收 → `T6.1` 文档、重型评审（R1）与发版。

## 开放问题

- 无未决设计问题；如 `T1.1` 探针发现 `agy` 提问拦截（`ask_question`）支持或不支持外部代答，按 A3 就地固化到 `T1.2`/`T1.3` spec 中。

## 已定调（防翻案）

- 2026-12-01 用户拍板：Q1 = A（主人模式常规托管操作免确认直跑并写审计，仅 `purge` 保留确认）
- 2026-12-01 用户拍板：Q2 = A（`new --agent agy` 默认 bypass、`--safe` 单次普通模式，可配置 `[agy] permission_mode`）
- 2026-12-01 用户拍板：Moss 后端 `claude` / `agy` 严格二选一互斥、共用家目录、设置页切换提示后自动重启；`sessions.default_agent` 加入设置页；管家/主人双模式可切换
- 2026-12-01 用户拍板：Claude / AGY / Slack UI 图标走 `larry-design` 专项设计；Slack OAuth Agent 选方案 A（自建 App + OAuth + Keychain + Socket Mode 本机直连）+ Bot 身份，并设独立「设置 › Slack」菜单页（含 Bot Owner ID、允许私信 DM 开关、白名单与远程总闸）
- 2026-12-01 用户拍板：整个升级（含 `001`–`004` 归档）统一在 `005-agy-support` 内分 6 个 Stage 推进
