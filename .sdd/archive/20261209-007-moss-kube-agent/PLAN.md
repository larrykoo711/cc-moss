# PLAN — 007-moss-kube-agent：主人 Agent（`moss-kube`）数字人员工架构升级与内嵌管理台（8 Phase × 21 Task）

## 配套文档

| 文档 | 用途 |
|---|---|
| `DESIGN-moss-kube-agent.md` ⭐ | 权威架构设计（三平面数据流、Capability Map C1–C8、代码锚点账本、开放问题 Q1–Q3） |
| `notes/benchmark-and-human-voice.md` ⭐ | OpenClaw / Hermes Agent / tmux 参考架构三家对标、`find-skills` 9 大沟通技能蒸馏、Slack 2026 渲染实测 |
| `CLAUDE.md` | 冷启动档案导航中枢 |
| `playground.html` | 交互式 TODO 编排看板与架构评审页（`#kanban` 泳道/分列视图 + Step TODO 抽屉） |

## 铁律

- **规划先行，未获用户明示「开始」前不进入 S3/S4 实施**；每个任务实施前先写 spec 入 `tasks/draft/` 并通过 `sdd-gate.sh`（G3）再移入 `todo/`
- 实施分支落 `feature/007-moss-kube-agent`，每个模块完成即 pathspec commit，S6 无损 squash 合入 `main`
- 合入候选 L2 绿：`cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test --all`；触及 macOS 改动必跑 `apps/macos/scripts/swift.sh test`
- 隔离环境红线：全部测试走临时 `HOME`、独立 tmux socket（`tmux -L cc-moss-test`）、mock Keychain 与本地 loopback mock Slack API，严禁碰真实会话、Keychain 或生产工作区
- 公开仓红线：正文、示例与测试严禁出现真实主机名、内网 IP、个人邮箱、真实工作区/用户/应用 ID 与任何 Token

## 总览（按用户价值纵切分 Phase）

| Phase | 主题 | Task | 仓 | 价值 |
|---|---|---|---|---|
| **P1** | MVP：双平面物理隔离 + Slack 组织/Topic 感知 + 人味表达与原生排版（零重授权） | T1.1–T1.4 | cc-moss | Owner 私信与公司群物理隔离绝不串台；复用现有 14 项权限自动认全同事花名册、频道 Topic、线程前 20 条与专属角色；1.5s 突发合并 + `:eyes:`/思考态 + Block Kit `markdown`/`table` + 有人味儿的 `moss-voice` 表达 |
| **P2** | Slack 富产物交付（Canvas / `.md` / `.html`+`.png`）与双向附件管线 | T2.1–T2.2 | cc-moss | 增补 `files:write`/`files:read`/`canvases:write`（含 `missing_scope` 优雅降级）；长报告自动走「3 行人话摘要 + Canvas/`.md`」，交互网页走「3 行摘要 + `.png` 预览图 + `.html` 附件」，同时支持读取用户发来的图与文档 |
| **P3** | 缓存友好分层记忆 + `skills-user/` 闭环自进化 + 安全自重启升级 | T3.1–T3.3 | cc-moss | 三层 Prompt Cache 冻结快照省成本 + 压缩前静默 `memoryFlush` 不失忆；硬锁系统骨架 + 持久化 `skills-user/` 纠偏学习审批闭环；`restart-sentinel` 后台排空安全自升级并原线程报平安 |
| **P4** | 主动工作引擎（Rust 0-Token 巡检 + Heartbeat/Cron）+ 多会话总管 + 纵深安全收口 | T4.1–T4.3 | cc-moss | Rust 确定性巡检替代二号 LLM 管家（完结推/两轮指纹/额度探针/2h 归档）；夜间静默 Heartbeat 与早晚报 Cron；主脑重活分流不卡死；不可信内容加壳 + Step-Up 300s Fail-Closed 审批 + macOS 设置项 + 重型评审 |
| **P5** | 内嵌 Web 控制台底座 + 数字员工标准 Todos 看板 + 工作台核心 | T5.1–T5.3 | cc-moss | 新增 `<home>/todos/` 4 列任务看板（`backlog/doing/review/done`）与 `moss todo` CLI；daemon 内嵌纯同步本地 Web 服务（`127.0.0.1:17420`，CSPRNG 令牌 + 防 DNS Rebinding/CSRF）；基于 `larry-design` & `larry-ui` 落地总览、Todos 看板与会话中心 |
| **P6** | 大脑与资产管理工作区（空间文件 / 记忆与知识 / 通讯录与频道） | T6.1–T6.2 | cc-moss | 完整浏览 `<home>/` 空间与 `outbox/`/`media-inbox/`（`MediaLightbox`）；4 支柱 FTS5 衰减检索、`CallerScope` 视角预览、`MEMORY/USER` 预算条、`PromptSnapshot` 查看器；通讯录（`Private Notes` `SecretReveal` + 审计）、频道 Topic 与 `roles/` 编辑器 |
| **P7** | 三轨本领观察 + 24h 节律巡检接通 + 纯只读全链路安全审计台 | T7.1–T7.2 | cc-moss | 三轨技能观察（含提案 Slack 待批态与历史快照透视）、24h 作息表盘与 0-Token 巡检实况；纯只读安全审计台（零 Web 审批按钮：只读追踪 Slack 待批态/300s 倒计时、`taint`、`grants`、`audit.jsonl`、`daemon.log`） |
| **P8** | 数字人专属开关 + 实时 SSE 脉搏 + 静态编译内嵌与 `v0.4.0` 发版收口 | T8.1–T8.2 | cc-moss | 仅补齐 macOS 未覆盖的数字人专属开关（Cron 启停 / `join_intro` / 令牌刷新，绝不重复 24 项客户端设置）；SSE 实时浮岛脉搏；`rust-embed` 单二进制内嵌 + `larry-ui` 四合一门禁 + 3 视口 E2E + 双路 R1 + 全量文档与 `v0.4.0` 收尾 |

## 依赖图

```text
P1 (MVP, 零重授权)
  T1.1 双平面隔离路由 & FIFO Lane ──┬──► T1.2 组织花名册 / 频道 Topic / 线程前 20 条感知
                                     ├──► T1.3 1.5s 突发合并 + 防编造思考态 + Block Kit 排版
  T1.4 有人味儿沟通体系 (SOUL v2 + moss-voice)
                                     │
P2 (富产物交付)                       ▼
  T2.1 3 步 UploadExternal + Outbox/Inbox ──► T2.2 长内容智能路由 (Canvas / .md / .html+.png)
                                                ▲ (消费 T1.3 + T1.4 摘要与排版规范)

P3 (记忆 & 自进化)
  T3.1 三层 Prompt Cache 冻结快照 + memoryFlush + 时间衰减
  T3.2 持久化 skills-user/ + Linter/安全扫 + Slack 审批闭环 (依赖 T1.3 Block Kit 按钮)
  T3.3 restart-sentinel 安全自重启/自升级并原线程回调 (依赖 T1.1 路由锚点)

P4 (数字员工终态 · 已完成)
  T4.1 Rust 0-Token 巡检 + Heartbeat/Cron + home_channel (依赖 T1.1, T1.3)
  T4.2 多会话总管重活分流 + 单调降权子任务 (依赖 T1.1, T4.1)
  T4.3 不可信加壳 + Step-Up 审批 + NEEDS_GRANT + macOS 设置与重型评审 (依赖 T2.1, T3.2, T4.1, T4.2)
                                     │
P5 (内嵌控制台 & Todos 看板)           ▼
  T5.1 <home>/todos/ 看板存储 + CLI + 巡检/温池状态快照 ──► T5.2 同步内嵌 HTTP/SSE 服务 (127.0.0.1:17420) + 认证/全量 API
                                                                │
                                                                ▼ (经 3 方向视觉比选板用户拍板后启动前端)
                                                            T5.3 apps/console/ larry-ui 脚手架 + 总览/Todos/会话中心
                                                                │
P6 & P7 (并行工作区模块)                      ┌─────────────────┼─────────────────┬─────────────────┐
                                              ▼                 ▼                 ▼                 ▼
                                         T6.1 空间/交付/媒体 T6.2 记忆/通讯录/角色 T7.1 技能/主动值守  T7.2 四合一审批/审计
                                              └─────────────────┴─────────────────┴─────────────────┘
                                                                │
P8 (设置、实时推送与发版收口)                                    ▼
                                         T8.1 Read-First 设置中心 (31 键) + 实时 SSE / ActivityIsland
                                                                │
                                                                ▼
                                         T8.2 静态内嵌单二进制 + larry-ui 四合一/E2E + 双路 R1 + 文档与 v0.4.0 收尾
```

- **关键路径（Phase 5–8）**：`T5.1 → T5.2 → T5.3 → (T6.1 ∥ T6.2 ∥ T7.1 ∥ T7.2) → T8.1 → T8.2`
- **并行窗口**：
  - **Wave 1–4（P1–P4）**：✅ 已全部完成（12/12 Done，双路 R1 PASS + 全量 L3 绿）；
  - **Wave 5（P5 底座）**：先完成 3 方向视觉比选板拍板；同步推进 `T5.1`（Todos 存储/CLI/快照）→ `T5.2`（内嵌 HTTP/SSE 服务与全量 API）→ `T5.3`（`apps/console/` 脚手架 + 工作台 3 模块）；
  - **Wave 6（P6 ∥ P7 四路并行）**：`T5.3` 绿后按功能域四路零冲突并行推进 `T6.1`（空间/交付/媒体）∥ `T6.2`（记忆/通讯录/角色）∥ `T7.1`（三轨技能/主动值守）∥ `T7.2`（四合一审批/全链路审计）；
  - **Wave 7（P8 收口）**：`T8.1`（Read-First 设置 + 实时 SSE）→ `T8.2`（静态编译内嵌 + `larry-ui` 静态门禁 & 3 视口 E2E + 双路 R1 重型评审 + 中英文档/站点 + `v0.4.0` 收尾）。

## 任务

**T1.1 双平面会话路由（Owner 主脑 vs 频道隔离 Worker）与 Per-Session 串行 Lane**【cc-moss】：在 `moss-core/src/slack/routing.rs` 实现单一 `ChatKey`（`slack:<team>:<channel>[:<thread_ts>]`）构造/解析器与 `TurnOrigin`（`User` vs `Internal`，内部轮次无白名单 `[[say:<chatKey>]]` 硬静音防独白外泄）；在 `cmd/slack.rs` 与 `cmd/moss_talk.rs` 将 Owner DM / 桌面面板与白名单频道拆分为物理隔离的双执行平面（频道 Worker 独立隔离上下文 + 10m 温池回收，物理无法读取 `USER.md` / `## Private Notes`）；落地 Per-`sessionKey` 串行 FIFO Lane 与 Owner 前台 15s 有界插队；支持白名单频道同一线程内后续追问免重复 `@` 及线程内 `!stop`/`!approve`/`!deny` 命令兜底。验收：单测与 mock Slack e2e 证明 Owner 私信后立即发频道 `@` 绝不共享上下文或泄露 `Private Notes`、内部轮次无 `[[say:]]` 静默、同线程免 `@` 续聊与 `!approve` 生效，L2 全绿。

- 文件：`crates/moss-core/src/slack/{routing,policy,mod}.rs`、`crates/cc-moss/src/cmd/{slack,moss_talk,moss}.rs`、`crates/cc-moss/tests/slack_dual_plane_e2e.rs`
- 依赖：—
- commit：`feat(moss-kube): split owner-main and channel-worker planes with per-session lanes`

**T1.2 Slack 组织花名册 / 频道 Topic / 线程前文自动感知（零重授权）**【cc-moss】：在 `moss-core/src/slack/api.rs` 扩展 `SlackApi` 补齐 `users_list`、`conversations_list`、`conversations_info`、`conversations_replies`（全部复用现有 14 项 OAuth 权限，零重授权）；在 `moss-core/src/brain/` 新增 `channels/<channel_id>.md` 频道元数据缓存（`#name`、`topic`、`purpose`、成员数）并实现 `users.list` 周期同步 + 懒加载 `users.info` 无损更新 `contacts/<uid>.md`（保留人工与私密备注，严守「先响应、后建档」不阻塞首响）；改造 `frame_slack_prompt` 自动装配 `#频道名 + Topic/Purpose + roles/<channel_id>.md + 首次进线程近 20 条历史`；支持新拉入白名单频道可选发送简短入群介绍（`join_intro`）。验收：mock Slack 集成测试覆盖全员名录无损合并、频道 Topic 更新同步、中途 `@` 拉回线程前 20 条与 `roles/<cid>.md` 自动注入，L2 全绿。

- 文件：`crates/moss-core/src/slack/api.rs`、`crates/moss-core/src/brain/{mod,channels,contacts,store}.rs`、`crates/cc-moss/src/cmd/slack.rs`、`crates/cc-moss/tests/slack_context_e2e.rs`
- 依赖：T1.1
- commit：`feat(slack,brain): sync workspace roster, channel topic/roles and thread history`

**T1.3 Slack 1.5s 突发合并、防编造思考态与原生 Block Kit 排版引擎**【cc-moss】：在 `cmd/slack.rs` 新增按 `ChatKey` 分桶的 1.5s 突发消息合并窗口（同人连发文本/截图合并为一轮，单队列上限 20 并显式提示丢弃）；在 `SlackApi` 补齐 `reactions_add`、`reactions_remove` 与 `assistant_threads_set_status`（复用现有 `reactions:write` + `assistant:write`），实现 1s 秒挂 `:eyes:` + 基于真实事件快照的防编造阶段状态条（`思考中 → 已派给 <session> → 整理交付中`），回复前在收尾路径严格先清状态再发正文杜绝孤儿；新增 `moss-core/src/slack/format.rs` 优先使用 Slack Block Kit `type: "markdown"`（≤12K 累计上限）与单张 `type: "table"`（≤100×20），并保留围栏安全分片与 legacy `mrkdwn` 降级；把 `[[buttons:]]`/`[[sessions:]]`/`[[confirm:]]` 自动转译为原生交互按钮。验收：单测覆盖代码块/表格/超长分片与标记转译，mock e2e 验证突发合并、先清 `:eyes:` 再发正文及按钮回调，L2 全绿。

- 文件：`crates/moss-core/src/slack/{api,format,blockkit,mod}.rs`、`crates/cc-moss/src/cmd/slack.rs`、`crates/cc-moss/tests/slack_format_e2e.rs`
- 依赖：T1.1
- commit：`feat(slack): add burst merge, truthful status indicator and native Block Kit formatter`

**T1.4 「有人味儿」数字员工沟通体系（`SOUL.md` v2 + `moss-voice` 内置技能）**【cc-moss】：基于 `find-skills` 精选的 9 项高星人类沟通技能（`humanizer-zh`、`blader/humanizer`、`vercel-labs/writing-guidelines`、`softaworks/professional-communication`、`bencium/adaptive-communication`、`refoundai/written-communication`、`slackapi/slack-messaging`、`wshobson/team-communication-protocols`、`hermes-agent@humanizer`），升级 `templates/moss/SOUL.md` v2 并新增托管技能 `templates/moss/skills/moss-voice/SKILL.md`；固化 6 条核心人味法则（零客服腔/拍马屁、首行结论与 5 秒扫读、静默语境共情不装心理医生、去机械排版与 AI 高频词、按 Owner DM / 团队频道 / 事故更新切换声调、发前 1 秒「哪句一眼像 AI」自检）；规范 `[[silent]]`/`[[react:<emoji>]]` 沉默权与「长内容先给 3 行摘要再交付文件」对话习惯；在 `AGENTS.md` 与 `cmd/moss.rs` 托管布局清单注册 `moss-voice`。验收：布局单测确认 `moss-voice/SKILL.md` 自动部署且不覆写已有用户 `SOUL.md`，模板无私有信息与中英混杂空话，L2 全绿。

- 文件：`crates/cc-moss/templates/moss/{SOUL,AGENTS}.md`、`crates/cc-moss/templates/moss/skills/moss-voice/SKILL.md`、`crates/cc-moss/src/cmd/moss.rs`
- 依赖：—
- commit：`feat(moss-kube): add human-voice communication skill and upgrade SOUL template`

**T2.1 Slack 现代 3 步文件上传管线 + 原子 Outbox + 双向附件读取**【cc-moss】：更新 `moss-core/src/slack/manifest.rs` 与绑定向导增补 `files:write`、`files:read` 与 `canvases:write`（文档明确旧 App 一键 Reinstall 即可，未重装时捕获 `missing_scope` 优雅降级不崩溃）；在 `SlackApi` 实现退市替代方案 3 步外传（`files.getUploadURLExternal` → 无 Bearer 原始二进制 POST → `files.completeUploadExternal`，强制单 `channel_id` + 父 `thread_ts`，规避 `initial_comment` 与 `blocks` 互斥陷阱）；落地 `<state>/moss/outbox/.staging → 原子 mv → manifest.jsonl → results.jsonl` 监听投递（含 `realpath` 防穿越与白名单校验）；入站用户附件按异步流下载到 `<state>/moss/inbox/`（10MB 单文件上限、500MB `mtime` LRU 清理、`basename` 消毒）。验收：mock HTTP 测试验证外部上传请求不含 `Authorization` 头、3 步时序与 `missing_scope` 降级、symlink 越界拦截与 LRU 清理，L2 全绿。

- 文件：`crates/moss-core/src/slack/{manifest,api,files}.rs`、`crates/moss-core/src/moss/home.rs`、`crates/cc-moss/src/cmd/slack.rs`、`crates/cc-moss/tests/slack_files_e2e.rs`
- 依赖：T1.1, T1.3
- commit：`feat(slack): implement 3-step external file upload, atomic outbox and inbound media inbox`

**T2.2 长内容智能产物交付路由（3 行摘要 + Canvas / `.md` / `.html`+`.png` 预览）**【cc-moss】：新增 `moss-core/src/slack/delivery.rs` 实现 `DeliveryPlanner` 自动分流：短消息（`<800` 字）直发口语回复、中长结构（`800–2500` 字）走 Block Kit `markdown`/`table`、长文档（`>2000` 字）走「3 行人话摘要 + Slack Canvas（`canvases.create` → `canvases.access.set` + Markdown AST 清洗：`h4–h6→h3`、表≤300 格、禁嵌套引用列表；命中 `free_teams_cannot_create_standalone_canvases` 或缺权限自动降级上传 `.md` 附件）」、交互式 `.html` 产物走「3 行摘要 + 可选无头截图/光栅化 `.png` 首屏预览图 + `.html` 附件」、严禁裸传 `.svg`（自动转 `.png`）；新增 `cc-moss moss deliver <file> --channel <id> --thread <ts> --teaser "..."` CLI 原语并写入 `moss-voice` 技能指引。验收：单测覆盖 5 类路由分支、Canvas Markdown 清洗、Free 套餐自动降级 `.md` 与 `.svg` 拦截转换，mock e2e 全绿。

- 文件：`crates/moss-core/src/slack/{delivery,api,canvas}.rs`、`crates/cc-moss/src/cmd/{moss,slack}.rs`、`crates/cc-moss/templates/moss/skills/moss-voice/SKILL.md`、`crates/cc-moss/tests/slack_delivery_e2e.rs`
- 依赖：T1.3, T1.4, T2.1
- commit：`feat(moss-kube): add smart deliverable router for Canvas, Markdown and HTML+PNG previews`

**T3.1 三层 Prompt 缓存冻结快照 + 压缩前 `memoryFlush` + FTS5 时间衰减**【cc-moss】：在 `moss-core/src/brain/` 定义有界策展记忆契约（`MEMORY.md` 上限 2200 字符、`USER.md` 上限 1375 字符，超限显式报错背压拒绝静默截断，迫使 Agent 先归并再写）；构建三层 Prompt 组装规范（Stable `SECURITY/SOUL/IDENTITY` → Context `AGENTS` + 频道 Topic/Role → Volatile 有界冻结快照，会话中写入立即落盘但保留当前快照保护 Prefix Cache）；在 `cmd/moss_talk.rs` 监测上下文水位，触发 `/compact` 或轮换前自动注入静默 `NO_REPLY` `memoryFlush` 落盘当日关键决策与进展；在 `brain/index.rs` 为 FTS5 召回叠加 30 天半衰期时间衰减加权。验收：单测覆盖字符上限背压、冻结快照不破前缀、时间衰减排序变化与静默 `memoryFlush` 零外发，L2 全绿。

- 文件：`crates/moss-core/src/brain/{mod,index,snapshot,store}.rs`、`crates/cc-moss/src/cmd/{brain,moss_talk}.rs`、`crates/moss-core/tests/brain.rs`
- 依赖：—
- commit：`feat(brain): add 3-tier cache-friendly snapshots, pre-compaction flush and temporal decay`

**T3.2 持久化自进化技能库（`skills-user/`）+ 纠偏学习审批闭环**【cc-moss】：在 `moss-core/src/moss/home.rs` 严格保持系统骨架只读（`SECURITY.md`/`AGENTS.md`/`.agents/`/hooks/scripts），同时将 `skills-user/` 加入 `USER_DIRS`（升级永不清空，支持 L0 名称+简介索引 → L1 全文 → L2 参考文件渐进披露）；新增 `moss-core/src/skills_user.rs` 实现 `propose`/`patch`/`list`/`rollback`、内置 **Advisory Linter**（告警超长正文 `oversized-body`、流水账化 `incident-log-shape`、引用蔓延 `references-sprawl`）与静态 **`skills_guard`** 安全扫描（拦截提示词注入、凭据爬取与外部 webhook 外泄，判定 `Dangerous` 自动隔离）；新增 `cc-moss moss skill ...` CLI 并对接 Slack Block Kit Diff 审批卡（仅 Owner 可点「批准生效」，写前自动存 `.snapshots/`）。验收：单测与变异测试验证骨架写拦截、Linter 三类告警、`skills_guard` 隔离恶意技能、Owner 批准后落盘且跨 `lay_out_for` 保留，L2 全绿。

- 文件：`crates/moss-core/src/{skills_user,moss/home,lib}.rs`、`crates/cc-moss/src/cmd/{moss,slack}.rs`、`crates/cc-moss/tests/skills_user_e2e.rs`
- 依赖：T1.3, T3.1
- commit：`feat(moss-kube): add persistent skills-user hub with linter, security guard and Slack approval`

**T3.3 `restart-sentinel` 安全自重启与软件自升级闭环**【cc-moss】：新增 `moss-core/src/daemon/sentinel.rs` 定义 `restart-sentinel.json`（原子写入发起方 `channel_id`、`thread_ts`、`reason`、`from_version`、`requested_at` 及连续重启防抖时间戳，规避 macOS `launchd` crash-loop 卸载）；新增 `cc-moss moss restart --handoff` 与 `cc-moss upgrade --schedule`（严禁主脑直接自杀进程，改为向守护进程投递安全交接请求）；在 `cmd/daemon.rs` 收到交接信号后执行 `drain_timeout` 排空在途回复且绝不误杀其他托管会话，完成后重启/刷新并走 Fresh Start + Guided Boot Re-orientation，自动把新版本号与健康自检结果精准回传至**原 Slack 线程**并删除哨兵文件。验收：隔离集成测试验证哨兵原子读写、连续重启防抖、重启后原线程回执投递与不误杀伴随会话，L2 全绿。

- 文件：`crates/moss-core/src/daemon/{sentinel,mod}.rs`、`crates/cc-moss/src/cmd/{daemon,moss,update,slack}.rs`、`crates/cc-moss/tests/restart_sentinel_e2e.rs`
- 依赖：T1.1
- commit：`feat(daemon,slack): add restart-sentinel handoff for safe self-restart and self-upgrade`

**T4.1 Rust 确定性 0-Token 巡检引擎 + `HEARTBEAT.md` + 隔离 Cron（`home_channel`）**【cc-moss】：在 Rust 守护进程新增 `crates/cc-moss/src/cmd/proactive.rs` 实现 4 条 0-Token 确定性巡检（5s 会话完结事件推送并过滤子代理假空闲、5m 两轮 pane SHA-256 指纹卡死判定防误报、定时只读额度探针防额度耗尽失声、2h 闲置会话离线归档且永不删目录）；实现双轨主动唤醒——`HEARTBEAT.md`（按本地 `activeHours` 夜间休眠、空清单 0 调用、无异常返回 `HEARTBEAT_OK` 静默吞掉）与 `cron/jobs.json` 隔离定时任务（零历史干净上下文 + `[SILENT]` 静音守卫 + 投递去重 + `--no-agent` 零成本脚本模式 + 30 分钟语义去重防刷屏）；在 `[slack]` 配置新增 `home_channel_id` 专收上线/告警/重启与运维日报，隔离业务频道噪音。验收：单测与隔离 e2e 验证两轮指纹防误报、空清单零唤醒、`[SILENT]` 静音、`--no-agent` 零模型投递与 30 分钟去重，L2 全绿。

- 文件：`crates/moss-core/src/{config,proactive,lib}.rs`、`crates/cc-moss/src/cmd/{proactive,daemon,slack}.rs`、`crates/cc-moss/tests/proactive_e2e.rs`
- 依赖：T1.1, T1.3
- commit：`feat(moss-kube): add deterministic Rust patrol, HEARTBEAT and isolated Cron engine`

**T4.2 多会话总管调度（主脑重活分流 + 单调降权子任务）**【cc-moss】：在 `AGENTS.md` 与 `cmd/moss.rs` 建立任务分级路由规范（L0/L1 <60s 轻量直答；L2/L3 >60s 编码、深研或大报告由主脑通过 `cc-moss moss act new/send/restore` 派给托管 `agy`/`claude` 会话执行，并与 T4.1 完结事件推送联动在原 Slack 线程汇报进展，确保 `moss-kube` 主脑永不阻塞失聪）；对轻量只读内部子任务落地单调降权契约（严格不提权，硬禁用写长期记忆、外发 Slack、注册 Cron 与递归委派，触达步数上限显式返回 `truncated: true`）。验收：单测与隔离 e2e 覆盖重活派发→阶段状态更新→终态自动回传原线程，以及子任务越权调用硬拒绝与截断标记，L2 全绿。

- 文件：`crates/moss-core/src/moss/{act,guard}.rs`、`crates/cc-moss/src/cmd/{act,moss,slack}.rs`、`crates/cc-moss/templates/moss/AGENTS.md`、`crates/cc-moss/tests/orchestrator_e2e.rs`
- 依赖：T1.1, T4.1
- commit：`feat(moss-kube): add multi-session heavy-task offloading and monotone-privilege subtasks`

**T4.3 纵深安全加固（加壳 + Step-Up 审批 + `NEEDS_GRANT`）+ macOS 设置面板与重型评审**【cc-moss】：新增 `moss-core/src/slack/untrusted.rs` 对全部频道消息、入站附件与外部内容强制包 `<<<EXTERNAL_UNTRUSTED_CONTENT id="...">>>` 边界壳；实现单轮 **Step-Up 审批状态机**（本轮一旦入栈不可信内容，后续敏感写盘/Shell/外发全部强制升级为 Owner Slack Block Kit 按钮确认，300s 超时 Fail-Closed 自动拒绝，支持 `!approve`/`!deny`）；落地 `grants/<slot_id>.json` 会话动态临时授权（工作会话不可自写授权文件、归档即销毁）；在 `apps/macos` 设置 › Slack 新增 `home_channel`、夜间静默时段、`skills-user/` 审批与文件权限状态展示（遵循 `.sdd/design-voice.md`）；执行整迭代安全/架构重型评审（R1）并跑通全量 L3 与 Swift 单测。验收：安全单测与变异测试覆盖不可信内容触发 Step-Up、300s 超时拒绝、子会话自提权拒绝与零明文凭据泄漏，Rust L3 + `swift.sh test` 全绿。

- 文件：`crates/moss-core/src/slack/{untrusted,policy,blockkit}.rs`、`crates/moss-core/src/moss/grants.rs`、`crates/cc-moss/src/cmd/{slack,act}.rs`、`apps/macos/Sources/CCMoss/{SlackSettings*,Localizable*}.swift`、`.sdd/007-moss-kube-agent/reports/*`
- 依赖：T2.1, T3.2, T4.1, T4.2
- commit：`feat(security,macos): add untrusted framing, step-up approvals, session grants and settings UI`

**T5.1 数字员工标准 Todos 看板存储（`<home>/todos/`）+ CLI + 运行快照**【cc-moss】：在 `moss-core/src/todos.rs` 实现标准 4 列看板存储（`backlog|doing|review|done`、优先级 `P0|P1|P2`、标签、来源、子任务 checklist、双向关联 `slot_id`/`delegation_id`/`outbox` 交付物、`flock` 原子读写与 `events.jsonl` 变更流），将 `todos/` 纳入 `moss/home.rs` `USER_DIRS` 确保升级与切换后端零丢失且禁止 Plane B Worker / Subtask 越权写改；新增 `cc-moss moss todo {add,ls,show,move,update,link,archive}` CLI 并更新 `templates/moss/AGENTS.md` 让主脑接重活自动建卡并随委托进度流转；在 `cmd/proactive.rs` 与 `cmd/slack.rs` 持久化 `<state>/daemon/patrol-status.json` 与 `workers-status.json` 供控制台无侵入直读。验收：单测与隔离 CLI e2e 覆盖四态流转、并发原子写、委托关联、Worker 写拒绝与快照落盘，L2 全绿。

- 文件：`crates/moss-core/src/{todos,moss/home,moss/guard,lib}.rs`、`crates/cc-moss/src/cmd/{moss_todo,moss,proactive,slack}.rs`、`crates/cc-moss/templates/moss/AGENTS.md`、`crates/cc-moss/tests/todos_cli_e2e.rs`
- 依赖：T4.3
- commit：`feat(todos,daemon): add persistent digital-employee todos board, CLI and patrol/worker snapshots`

**T5.2 同步内嵌 HTTP/SSE 观察台服务（`127.0.0.1:17420`）+ 零信任本地认证与只读/开关 API**【cc-moss】：在 `moss-core/src/config.rs` 新增 `[web]` 配置节（`enabled = true`、`port = 17420`、`bind = "127.0.0.1"`）；在 `crates/cc-moss/src/cmd/web/` 基于纯同步 `tiny_http` + 独立 SSE 推送线程（零 Tokio、零运行时 Node）实现随 `moss.enabled && web.enabled` 自动启停的本地服务；落地零信任本地鉴权（每启动生成 256-bit CSPRNG 令牌写 `<state>/daemon/web-token` `0o600` 位于 `guard.rs` & Seatbelt 全树禁读区，`#token=` 兑换 `HttpOnly; SameSite=Strict` Cookie，`Host` 白名单防 DNS Rebinding，`Origin`/`X-Moss-CSRF` 校验少量开关写接口，严禁吐明文 Keychain 凭据，且**物理不注册任何审批放行路由——审批仅走 Slack Owner 单一权威通道**）；同步缓存 Slack App Bot 头像与显示名供 `/api/v1/identity` 展示、扫描全机 `~/.claude/skills` 与 `~/.gemini/skills` 供全局技能表聚合、提供覆盖 6 视角的只读观测/审计 API + `/api/v1/events` SSE 推送及 `cc-moss moss web [--open|--url|--rotate-token]` 与 macOS 菜单入口。验收：隔离安全集成测试覆盖 DNS Rebinding 拒绝、缺 CSRF 拒绝、未授权 401、Agent 读取 `web-token` 拒绝、无审批写路由、零明文密钥与 REST/SSE 契约，L2 全绿。

- 文件：`crates/moss-core/src/config.rs`、`crates/cc-moss/Cargo.toml`、`crates/cc-moss/src/cmd/{web/mod,web/auth,web/api,web/sse,daemon,moss,slack}.rs`、`apps/macos/Sources/CCMoss/*`、`crates/cc-moss/tests/web_console_e2e.rs`
- 依赖：T5.1
- commit：`feat(web): embed pure-sync local HTTP/SSE console server with zero-trust auth and full API`

**T5.3 `apps/console/` `larry-ui` 暖纸观察台脚手架 + 01 概览大盘 + 02 精致任务看板**【cc-moss】：严格按 `DESIGN-console-ux.md`（Direction B · Warm Moss Studio，左上角同步 Slack App 头像与名字且下方不展示引擎/模式标签，零聊天框/零 Web 审批/零重复 macOS 设置）与 `larry-ui` 单引擎搭建 `apps/console/`（React 19 + Vite + Tailwind v4 + `radix-ui` + `@remixicon/react` + `@tanstack/react-table` + `recharts` + `sonner`，零黑名单包与零 `transition-all`）；实现 6 视角极简侧栏壳体（`概览 / 任务 / 知识 / 通讯 / 审计 / 技能`）、暖纸/暖咖暗色双模与 `DetailSheet`；交付 **01 概览（默认首页数字人大盘）**（Verdict 状态横幅 + 4 张带 Sparkline 的 `MetricSparkCard` + 2:1 主舞台含 45° 地铁式 `MossSignalMap` 双 Hub 线路、7 天堆叠活跃图/24h 节律与右栏活体分身/成品/拦截速览）与 **02 任务（Todos）**（专业工具栏 `FacetedFilter`/密度切换 + 4 列精致拖拽看板含优先级左色边、分段子任务条、AGY/Claude 分身胶囊、交付物芯片与旗舰级 `DetailSheet`）。验收：前端 `typecheck`/`build` 绿、拖拽换列与双视角明暗 E2E 零溢出。

- 文件：`apps/console/{package.json,vite.config.ts,src/App.tsx,src/components/shell/*,src/pages/{Overview,Todos,Sessions}/*}`
- 依赖：T5.2
- commit：`feat(console): scaffold larry-ui web console with overview, 4-col todos kanban and sessions`

**T6.1 02 成品画廊 & 资料箱 Lightbox + 03 知识 › 人格 Card 瀑布流**【cc-moss】：完善 **02 任务看板** 内的「成品画廊（`outbox/` 解析 `results.jsonl` 缩略图卡与预览）」与「资料箱（`media-inbox/` + `MediaLightbox` + 500MB 水位环）」；在 **03 知识（Knowledge）** 交付 **人格（Persona）3 列 Card 瀑布流（Masonry）**——将 `IDENTITY.md`、`SOUL.md` 说话原则、`moss-voice` 正反例对比、各白名单频道角色面具（`roles/<cid>.md`）、只读安全骨架（`SECURITY.md` 🔒）与 `<home>/` 书架索引以错落杂志卡片优雅呈现，点击在 `DetailSheet` 中只读或受控查看。验收：后端防路径穿越与只读骨架拦截单测绿，前端覆盖成品画廊、Lightbox 与人格瀑布流响应式布局。

- 文件：`apps/console/src/pages/Workspace/*`、`apps/console/src/components/MediaLightbox.tsx`、`crates/cc-moss/src/cmd/web/api_workspace.rs`
- 依赖：T5.3
- commit：`feat(console): add workspace explorer, outbox deliverables tracker and media lightbox`

**T6.2 03 知识 › 记忆图谱 Card 瀑布流（含换位视角镜）+ 04 通讯（同事名片与群组 Topic）**【cc-moss】：在 **03 知识（Knowledge）** 交付 **记忆图谱（Memory Atlas）3 列 Card 瀑布流（Masonry）**——顶部紧凑条展示 `MEMORY.md`（2200 字）/`USER.md`（1375 字）容量条、`3-Tier Cache` 命中率、分类过滤与签名控件**「换位视角镜（`CallerScope`）」**（切至指定群视角时全部私密卡片在瀑布流中瞬间雾化上锁），卡片底部带 30 天衰减鲜活度光条与标签；交付纯净 **04 通讯（Contacts & Channels）**——仅包含「同事名片墙」（头像色环、7 天互动柱、磨砂隐私备注 `SecretReveal` 拆封写审计）与「群组名片墙」（`#频道名`、实时同步的 Topic/Purpose、温池状态灯与该群角色面具）。验收：后端 `CallerScope` 预览与拆封审计单测绿，前端覆盖瀑布流雾化上锁、隐私信封拆封与群组 Topic 展示。

- 文件：`apps/console/src/pages/Knowledge/*`、`apps/console/src/pages/Contacts/*`、`crates/cc-moss/src/cmd/web/api_knowledge_contacts.rs`
- 依赖：T5.3
- commit：`feat(console): add knowledge memory masonry with perspective lens and pure contacts/channels view`

**T7.1 06 技能（LarryUI TanStack Table 全局 Skills 管理）+ 24h 节律与巡检接通**【cc-moss】：交付独立 **06 技能（Skills）** 页面，严格采用 **LarryUI `DataTable`（TanStack Table v9）** 统一管理全机所有技能——覆盖 ① `skills-user/` 自学习技能（含 `.proposals/` Slack 待批态、`.snapshots/`、`.quarantine/` 检疫舱）、② 5 个小莫内置托管技能、③ 本机全局 `~/.claude/skills` 与 `~/.gemini/skills`（含 `cc-moss-toolkit` 五态体检）；提供上方带计数 `PillTabs`、`ScopedSearch`、`FacetedFilter`（来源/状态/安全分级）、4px 门控条、分页、一键同步内置技能及行点击 **`SkillDetail` `DetailSheet`**（L0/L1/L2 渐进全文、Linter/安检报告、快照历史、提案只读 Diff）；同步接通 **01 概览** 的真实 `patrol-status.json` 巡检状态与 24h 节律轨道。验收：后端全机技能发现与安全扫描单测绿，前端覆盖全局技能表筛选/分页/`SkillDetail` 抽屉与同步动作。

- 文件：`apps/console/src/pages/Skills/*`、`apps/console/src/pages/Automation/*`、`crates/cc-moss/src/cmd/web/api_skills_auto.rs`
- 依赖：T5.3
- commit：`feat(console): add 3-track skills hub and automation patrol/heartbeat/cron center`

**T7.2 05 审计（LarryUI TanStack Table v9 + 审计总览 Board，纯只读）**【cc-moss】：严格复刻 `larry-ui` `DataTable`（TanStack Table v9）与生产审计页最佳实践交付 **05 审计（Audit）**（全程只读、零审批按钮）：① **审计记录（默认）**——卡上方带计数 `PillTabs`（全部/安全拦截/群聊隔离/巡检归档/技能与交付/Slack 待批追踪）、单行 `toolbarLeft`（`ScopedSearch` + `FacetedFilter` 时间窗/平面/分级/结果）+ `toolbarRight`（列显隐/只读导出）、单行高密度不折行表格（支持卡片内横滚、左侧 4px 门控色条、语义徽章与 `DataTablePagination`）、点击任意行打开 `AuditDetail` `DetailSheet`（严重级/分类/结果徽章 + `CopyPromptButton` + 「事件解读」人话卡片 + `KeyValueList` + 按需展开原始 `audit.jsonl` JSON）；② **审计总览（Board）**——一句话 Verdict + `24h/7d/30d` 切换 + 5 张可钻取 KPI `MetricCard` + 堆叠柱状趋势图 + 最活跃/按平面占比条 + 最近拦截与记录健康卡。验收：审计接口严格只读无审批写路由、分面筛选/分页/`AuditDetail` 抽屉与脱敏单测 E2E 全绿。

- 文件：`apps/console/src/pages/Governance/*`、`crates/cc-moss/src/cmd/web/api_governance.rs`
- 依赖：T5.3
- commit：`feat(console): add 4-in-1 approval inbox and full audit/taint/sentinel diagnostics`

**T8.1 侧栏底角专属运行开关（零重复 macOS 设置）+ 实时 SSE 脉搏**【cc-moss】：严格遵守三端单一真相源边界（24 项已在 macOS `cc-moss` 设置中管理的配置绝不重复建编辑表单），在侧栏底角轻量「运行开关」抽屉补齐仅限 macOS 未覆盖的数字人专属开关——`cron/jobs.json` 定时习惯启停、`slack.join_intro` 入群介绍开关、`web-token` 本地令牌一键刷新与只读钥匙串锁定态（零明文密钥）；接入 `/api/v1/events` SSE 持久流（指数退避重连），驱动顶部只读「Slack 待批」实时倒计时浮岛与 `sonner` 轻提示。验收：去重开关读写回环单测绿、确认不暴露重复的客户端基础设置表单、SSE 断线重连与实时脉搏 E2E 通过。

- 文件：`apps/console/src/pages/Settings/*`、`apps/console/src/lib/sse.ts`、`apps/console/src/components/ActivityIsland.tsx`、`crates/cc-moss/src/cmd/web/api_settings.rs`
- 依赖：T6.1, T6.2, T7.1, T7.2
- commit：`feat(console): add read-first 31-key settings center and real-time SSE activity island`

**T8.2 静态资源单二进制内嵌 + `larry-ui` 四合一验收 + 双路 R1 评审与 `v0.4.0` 发布收尾**【cc-moss】：通过 `rust-embed` 与构建脚本将 `apps/console/dist` 编译内嵌进 `cc-moss` 单二进制（保留 `CC_MOSS_WEB_DEV_DIR` 覆盖，零运行时 Node 依赖）；跑通 `larry-ui` 四合一静态门禁（零 `transition-all` / 零双悬停 / 零黑名单依赖 / Token 合规）与 3 视口（`1440×900`、`768×1024`、`390×844`）明暗双模真实浏览器 E2E 验收；执行双路独立 R1 重型评审（红队 Web/本地提权/DNS-Rebinding/CSRF/XSS 安全审计 ∥ 架构可靠性与 `larry-ui` 工艺审计）；同步中英文档（`README*.md`、`docs/guide*.md`、`site/`、`CHANGELOG.md`），跑通全量 L3（Rust + `zsh -n` + Swift + Console 构建测试 + 公开仓隐私扫描 0 命中）。验收：单二进制离线启动控制台秒开、四合一门禁与 3 视口 E2E 全绿、双路 R1 零 P0/P1、全量 L3 与隐私扫描 0 命中。

- 文件：`crates/cc-moss/{Cargo.toml,build.rs,src/cmd/web/assets.rs}`、`apps/console/scripts/lint-ui.mjs`、`README*.md`、`docs/guide*.md`、`site/*`、`CHANGELOG.md`、`.sdd/007-moss-kube-agent/reports/*`
- 依赖：T8.1
- commit：`feat(release): embed console bundle, pass larry-ui & R1 gates and prep v0.4.0 docs`

## Kanban

| Task | 仓 | 依赖 | 状态 | SDD | 验收锚点 |
|---|---|---|---|---|---|
| **T1.1** 双平面会话路由（Owner 主脑 vs 频道隔离 Worker）与串行 Lane | cc-moss | — | ✅ Done | — | Owner DM 与频道物理分窗零串台 + `TurnOrigin` 内部静音 + 同线程免 `@` 与 `!cmd` e2e 绿 |
| **T1.2** Slack 组织花名册 / 频道 Topic / 线程前文自动感知（零重授权） | cc-moss | T1.1 | ✅ Done | — | 4 读 API 零重授权 + `contacts/` 无损同步 + `channels/` Topic/`roles/` + 近 20 条注入绿 |
| **T1.3** 1.5s 突发合并、防编造思考态与原生 Block Kit 排版引擎 | cc-moss | T1.1 | ✅ Done | — | 突发合并 + 先清 `:eyes:`/状态条再发正文 + `markdown`/`table` 原生块与按钮转译 e2e 绿 |
| **T1.4** 「有人味儿」数字员工沟通体系（`SOUL.md` v2 + `moss-voice`） | cc-moss | — | ✅ Done | — | 蒸馏 Top 9 沟通技能为 `moss-voice` + `SOUL.md` v2 + 沉默权与发前自检，不覆写用户人设 |
| **T2.1** Slack 现代 3 步文件上传管线 + 原子 Outbox + 双向附件读取 | cc-moss | T1.1,T1.3 | ✅ Done | — | 3 步外传无 Bearer 头 + `missing_scope` 降级 + Outbox `realpath` 校验 + Inbox 10MB/500MB LRU |
| **T2.2** 长内容智能产物交付路由（3 行摘要 + Canvas / `.md` / `.html`+`.png`） | cc-moss | T1.3,T1.4,T2.1 | ✅ Done | — | 5 类形态自动分流 + Canvas 清洗与 Free 降级 `.md` + `.html` 配 `.png` 预览 + 禁裸 `.svg` 绿 |
| **T3.1** 三层 Prompt 缓存冻结快照 + 压缩前 `memoryFlush` + FTS5 时间衰减 | cc-moss | — | ✅ Done | — | 有界 `MEMORY/USER.md` 报错背压 + 会话冻结快照 + 静默 `memoryFlush` + 30 天时间衰减绿 |
| **T3.2** 持久化自进化技能库（`skills-user/`）+ 纠偏学习审批闭环 | cc-moss | T1.3,T3.1 | ✅ Done | — | 骨架硬锁 + `skills-user/` 升级保留 + Linter/`skills_guard` 拦截 + Owner Diff 按钮审批绿 |
| **T3.3** `restart-sentinel` 安全自重启与软件自升级闭环 | cc-moss | T1.1 | ✅ Done | — | `restart-sentinel.json` + 排空不误杀会话 + `launchd` 防抖 + 重启后原线程回传版本自检绿 |
| **T4.1** Rust 确定性 0-Token 巡检 + `HEARTBEAT.md` + 隔离 Cron（`home_channel`） | cc-moss | T1.1,T1.3 | ✅ Done | — | 5s 完结推 + 两轮指纹 + 额度探针 + 2h 归档 + 夜间静默 + `--no-agent` 与 30m 去重绿 |
| **T4.2** 多会话总管调度（主脑重活分流 + 单调降权子任务） | cc-moss | T1.1,T4.1 | ✅ Done | — | >60s 重活派 `agy`/`claude` 会话自动回传 + 子任务硬禁提权/外发/写记忆 + `truncated` 标记绿 |
| **T4.3** 纵深安全加固（加壳 + Step-Up + `NEEDS_GRANT`）+ macOS UI 与重型评审 | cc-moss | T2.1,T3.2,T4.1,T4.2 | ✅ Done | — | 不可信加壳触发 Step-Up + 300s Fail-Closed + 会话零落盘授权 + 设置页 + R1 重型评审 & L3 绿 |
| **T5.1** 数字员工标准 Todos 看板存储（`<home>/todos/`）+ CLI + 运行快照 | cc-moss | T4.3 | ✅ Done | — | 4 列状态机 + `flock` 原子写 + `moss todo` CLI + 委托/交付关联 + Worker 禁写 + 巡检/温池快照绿 |
| **T5.2** 同步内嵌 HTTP/SSE 观察台服务（`127.0.0.1:17420`）+ 零信任认证与 API | cc-moss | T5.1 | ✅ Done | — | 零 Tokio 同步服务 + `web-token` (`0o600` Agent 禁读) + 无审批写路由 + DNS Rebinding/CSRF 防护绿 |
| **T5.3** `apps/console/` `larry-ui` 暖纸观察台脚手架 + 01 概览大盘 + 02 精致任务看板 | cc-moss | T5.2 | ✅ Done | — | 同步 Slack 头像名 + Verdict/4 Spark/45° `MossSignalMap` + 4 列拖拽看板（过滤/密度/分段条/DetailSheet）绿 |
| **T6.1** 02 成品画廊 & 资料箱 Lightbox + 03 知识 › 人格 Card 瀑布流 | cc-moss | T5.3 | ✅ Done | — | `outbox/` 缩略图画廊 + `MediaLightbox` 500MB 环 + 人格 3 列 Card 瀑布流（SOUL/语料对比/面具/骨架）绿 |
| **T6.2** 03 知识 › 记忆图谱 Card 瀑布流（含换位视角镜）+ 04 通讯（同事名片与群组 Topic） | cc-moss | T5.3 | ✅ Done | — | 记忆图谱 3 列 Card 瀑布流 + 「换位视角镜」雾化上锁 + 纯净同事名片（磨砂信封）与群组 Topic 名片墙绿 |
| **T7.1** 06 技能（LarryUI TanStack Table 全局 Skills 管理）+ 24h 节律与巡检接通 | cc-moss | T5.3 | ✅ Done | — | TanStack Table 纳管全机 skills（自学习/内置/全局 `~/.claude`&`~/.gemini`）+ `SkillDetail` + 真实巡检绿 |
| **T7.2** 05 审计（LarryUI TanStack Table v9 + 审计总览 Board，纯只读） | cc-moss | T5.3 | ✅ Done | — | `LarryUI DataTable`（PillTabs/ScopedSearch/FacetedFilter/4px 门控条/分页/AuditDetail 抽屉）+ Board 绿 |
| **T8.1** 侧栏底角专属运行开关（零重复 macOS 设置）+ 实时 SSE 脉搏 | cc-moss | T6.1,T6.2,T7.1,T7.2 | ✅ Done | — | 仅 Cron/`join_intro`/令牌刷新抽屉（不重复 24 项客户端设置）+ 零明文 + SSE 断线重连与实时浮岛绿 |
| **T8.2** 静态单二进制内嵌 + `larry-ui` 四合一/E2E + 双路 R1 与 `v0.4.0` 收尾 | cc-moss | T8.1 | ✅ Done | — | `rust-embed` 单二进制离线秒开 + 4 合一门禁 + 3 视口明暗 E2E + 双路 R1 零 P0/P1 + 文档与 L3 绿 |

## 日志

<!-- SKIP-GATE / AMEND / DISTILL / E2E / REPORT / RETRO 行追加在这里；空是健康态 -->
- G0 2026-12-06: 立项完成；完成 OpenClaw、Hermes Agent 与本地 tmux 数字员工参考架构三路调研，并通过 `find-skills` 提炼 9 项人类沟通技能与实测 Slack 2026 文件/Canvas 渲染边界，建档 `.sdd/007-moss-kube-agent/`。
- S2-PLAN 2026-12-06: 输出 `4 Phase × 12 Task` TODO 编排（含人味表达 `T1.4` 与 Slack 富产物交付 `T2.1`–`T2.2`）与 `playground.html`（`gen_kanban.py --check` 绿）；保持规划态，待用户拍板 Q1–Q3 并明示「开始」后进入 S3/S4。
- G1-APPROVED 2026-12-06: 用户明示批准按阶段实施（`with larry-sdd and agent team`）；默认推荐拍板 Q1=A（按需短会话 + 10m 温池）、Q2=A（Manifest 一次加齐 `files:write`/`files:read`/`canvases:write`，Free 自动降级 `.md`）、Q3=A（优先实施 `007-moss-kube-agent`）；切 `feature/007-moss-kube-agent` 启动 Phase 1（S3/S4）。
- G3-PASS 2026-12-06: Phase 1 全部 4 份 Spec（`T1.1`–`T1.4`）通过 `sdd-gate.sh`（exit 0）；启动 Wave 1 并行团队实施 `T1.1` ∥ `T1.4`。
- P1-COMPLETE 2026-12-06: Phase 1（MVP，`T1.1`–`T1.4`）全部完成，独立对抗式安全审查检出的 4 项 P0（`brain` 写/Upsert 越权、`CC_MOSS_BRAIN_SCOPE` 环境变量可伪造、Worker 借 `moss profile` 改写 Plane A、AGY 沙箱漏封父目录资产）与 8 项 P1（含 2 项复核残余边界）全部修复清零；零新增 OAuth scope（精确保持 14 项）；全仓 L2（`fmt` / `clippy -D warnings` / `cargo test --all`）全绿。解锁 Phase 2（`T2.1` Ready）。
- G3-P2-PASS 2026-12-06: Phase 2 全部 2 份 Spec（`T2.1`、`T2.2`）通过 `sdd-gate.sh`（exit 0）；启动 Wave 2A 并行团队实施 `T2.1`（3 步外传/原子 Outbox/入站附件）∥ `T2.2` Stage 1（Canvas AST 清洗 + `DeliveryPlanner` 智能路由核）。
- P2-COMPLETE 2026-12-06: Phase 2（Slack 富产物交付，`T2.1`–`T2.2`）全部完成，Manifest 增补 `files:write`/`files:read`/`canvases:write`（17 项权限，含 `missing_scope` 与 Free 套餐 `.md` 自动降级），落地 3 步无 Bearer 外传、原子 Outbox、双平面隔离 `media-inbox/`、Canvas AST 清洗 + `canvases.access.set`、`DeliveryPlanner` 5 路路由与 `cc-moss moss deliver` CLI；独立对抗式安全审查检出的 2 项 P0（Steward OwnerMain 越界外泄与 `.svg` 规范化绕过）及 4 项 P1 全部修复并复核 PASS（ZERO P0/P1）；全仓 L2 全绿。解锁 Phase 3（`T3.1` / `T3.3` Ready）。
- G3-P3-PASS 2026-12-07: Phase 3 全部 3 份 Spec（`T3.1`–`T3.3`）通过 `sdd-gate.sh`（exit 0）；启动 Wave 3A 三路并行团队实施 `T3.1`（三层缓存快照/`memoryFlush`/时间衰减）∥ `T3.3`（`restart-sentinel` 安全自重启）∥ `T3.2` Stage 1（`skills-user/` 核 + Linter/`skills_guard` + Diff 审批卡渲染）。
- P3-COMPLETE 2026-12-07: Phase 3（记忆缓存、`skills-user/` 自进化与 `restart-sentinel` 安全自重启，`T3.1`–`T3.3`，commit `540c0fd`）全部完成，落地 `MEMORY.md`/`USER.md` 字符上限背压、三层 Prompt Cache 冻结快照（物理隔绝非 Owner）、30 天半衰期 FTS5 时间衰减与静默 `memoryFlush`；持久化 `skills-user/` 技能库（升级与 Claude↔AGY 切换永不清空、Worker 硬隔离）、L0/L1/L2 渐进披露、Advisory Linter + `skills_guard` 自动隔离与 `flock` + SHA-256 绑定 Slack Diff 审批闭环；`O_NOFOLLOW` `restart-sentinel` 防抖自重启/自升级与原线程脱敏回执；独立对抗式安全审查（3 轮）检出的全部 P0/P1（含 `excludedCommands` 原始命令校验与 `without_heredoc_bodies` 单调 fail-closed 简单头行扫描器）清零并复核 PASS，全仓 L2（1,560 passed / 0 failed）全绿。解锁 Phase 4（`T4.1` Ready）。
- G3-P4-PASS 2026-12-07: Phase 4 全部 3 份 Spec（`T4.1`–`T4.3`，含 `T4.3` UI 对标卡与完成定义）通过 `sdd-gate.sh`（exit 0）；启动 Wave 4A 三路并行团队实施 `T4.1` 核心巡检/Cron ∥ `T4.2` 编排/单调降权子任务核 ∥ `T4.3` 不可信加壳/Step-Up/Session Grants 核。
- R1-PASS 2026-12-07: 双路独立只读 R1 重型评审（红队安全审计 ∥ 架构可靠性与 macOS `design-voice` 审计）经 3 轮对抗核验均正式签发 **PASS（ZERO remaining P0/P1）**，评审记录归档至 `reports/phase4-r1-review.md`。
- P4-COMPLETE 2026-12-07: Phase 4（`T4.1`–`T4.3`，commit `e9648f0`）及整个 **`007-moss-kube-agent`（4 Phase × 12 Task，12/12 Done）** 全部完成。落地独立后台 Rust 0-Token 巡检引擎（5s 防抖完结推含真实 Claude/AGY 子代理检测、5m 两轮 Pane SHA-256 防误报卡死检测、额度探针、2h 离线归档永不删目录）、`HEARTBEAT.md` + 夜间静默与隔离 Cron（进程组/mpsc `--no-agent`、`[SILENT]`、中文 bigram 30m 语义去重、`home_channel_id`）、重活委托账本（`slot_id`+`session_ids`+`tmux_pane_id` 关联与终态原线程回执）与单调降权 `moss-subtask`、CSPRNG 不可信加壳与同形字中和、分平面派发期 `Courier::step_with_hook` 污点 + 300s Fail-Closed Step-Up 审批、全终态自动销毁的 `grants/<slot_id>.json`（`NEEDS_GRANT`）及遵循 `design-voice.md` 与 17 权限清单对齐的 macOS 设置 › Slack UI。全量 L3 绿（Rust `fmt` / `clippy -D warnings` / 1,630 passed + `zsh -n` + Swift 1,049 passed）。
- ROADMAP-EXTEND 2026-12-07: 用户定调不另拆 `008`，直接在 `007-moss-kube-agent` 延续扩展 **Phase 5–8（`T5.1`–`T8.2`，总盘子 8 Phase × 21 Task）**，交付内嵌在 `cc-moss daemon` 的 **Moss-Kube Web 管理控制台（4 域 × 10 模块，基于 `larry-design` & `larry-ui`）** 与 **数字员工标准 Todos 看板（`backlog/doing/review/done`）**；按用户批准的方案 A：先修 `005`/`007` 3 处小漂移（`eb14a99`），完成 Phase 5–8 编排并产出 3 方向可交互视觉比选板在 Agent Chrome 供用户拍板后再启动编码。
- UX-LOCK 2026-12-07: 用户定调终版 V6 架构（`DESIGN-console-ux.md`）：**Direction B · Warm Moss Studio** + 左上角严格同步 **Slack App Avatar 与显示名**（下方不放 `AGY/主人` 标签）+ 三条红线（零聊天 / 零 Web 审批 / 零重复 24 项 macOS 设置），定型为 **6 视角**——① **概览**（默认首页数字人大盘：Verdict + 4 `MetricSparkCard` + 45° `MossSignalMap` 双 Hub + 7 天趋势/24h 节律）；② **任务**（4 列拖拽精致看板 + 成品画廊 + 资料箱）；③ **知识**（`记忆图谱` 与 `人格` 双 Card 瀑布流 + 换位视角镜）；④ **通讯**（仅同事名片与群组 Topic 名片）；⑤ **审计**（`LarryUI` TanStack Table v9 + 审计总览 Board，纯只读）；⑥ **技能**（`LarryUI` TanStack Table v9 统一管理全机全局 Skills：`skills-user/` + 小莫托管 + `~/.claude/skills` & `~/.gemini/skills` + `cc-moss-toolkit`）。同期按方式 1 将 `005-agy-support` 归档至 `.sdd/archive/20261207-005-agy-support/`（`abd74de`）。
- UX-APPROVED 2026-12-07: 用户正式拍板 V6 原型并追加壳层定标：「没问题，就按这个方案实施。sidebar 采用 浮岛内嵌画布 实施起来的精细度应该会更好」→ 锁定 `larry-ui` `ConsoleShell` **`inset` 浮岛内嵌画布**壳层，进入 Phase 5 S3 Spec 化与实施。
- G3-P5-PASS 2026-12-07: Phase 5 全部 3 份 Spec（`T5.1`–`T5.3`，含 `T5.3` UI 浮岛内嵌画布对标卡与完成定义）通过 `sdd-gate.sh`（exit 0）并固化 REST/SSE 契约 `notes/web-api-contract.md`；启动 Wave 5A 并行团队实施 `T5.1`（Rust Todos 存储 + CLI + 巡检/温池快照）∥ `T5.3`（`apps/console/` `larry-ui` `ConsoleShell variant="inset"` 脚手架 + 01 概览 + 02 任务看板）。
- R1-P5-8-PASS 2026-12-07: Phase 5–8 双路独立只读 R1 重型评审（红队 Web/本地提权安全审计 ∥ 架构可靠性与 `larry-ui` 工艺审计）首轮检出的 2 项 P0（`cc-moss moss web` 运行时角色/CWD 守卫缺失、CI/Release `pnpm/action-setup` 缺版本声明）、8 项 P1（非 ASCII 媒体文件名 RFC 5987 + `sandbox` CSP、SSE `auth_epoch` 轮换断连与释放槽位、macOS `parseLoopbackConsoleURL` 反斜杠/userinfo 防护、公开仓路径去硬编码、HTTP 4 线程有界工作池 + `server.unblock()` 瞬时关机、SSE 待批统一口径与 60s 空转节流、`DataTable` 分页钳位）及全部高价值 P2（严格 `script-src 'self'` CSP 外链 `theme-init.js`、`CORP`/`COOP`、`debug_assertions` 门控、键盘无障碍与日常化文案）均已修复并通过二轮复核签发 **PASS（ZERO remaining P0/P1）**，归档至 `reports/phase5-8-r1-review.md`。
- E2E: 2026-12-07 实机单二进制（`rust-embed`，无 `CC_MOSS_WEB_DEV_DIR`）`pnpm --dir apps/console test:smoke` 覆盖 3 视口（`1440×900`/`768×1024`/`390×844`）× 明暗双模 × 6 路由（36 态）全绿：`shellVariant: "inset"`, `brandArea: "Moss"`, 零横向溢出、零控制台报错、零 Web 审批钮、换位视角镜真实红字私密锁、私密备注拆封入审计与全局 Skills 扫描全部实测通过；Rust `web_console_e2e` 15/15 绿。
- DISTILL: 2026-12-07 沉淀 4 条持久工程约束：① `tiny_http` Header 仅接受纯 ASCII，非 ASCII 文件名一律走 ASCII fallback + RFC 5987 `filename*=UTF-8''`；② 本地回环 Web 控制台同时加 `CORP`/`COOP: same-origin`、`script-src 'self'` 与 `auth_epoch` SSE 即时吊销；③ 所有 Owner 专属 CLI（含 `moss web`）必须在入口调用 fail-closed 角色/CWD 拒止守卫；④ 守护进程高频状态快照按语义指纹差异落盘（空转 ≥60s 节流），避免空载 `fsync` 与 SSE 重拉风暴。
- REPORT: 2026-12-07 `007-moss-kube-agent` 全 8 Phase × 21 Task（`T1.1`–`T8.2`）**21/21 全部完成**（含 Phase 5–8 Todos 持久化看板、`tiny_http`+`rust-embed` 纯同步零 Tokio 单二进制控制台、Slack 头像同步、`larry-ui` `ConsoleShell variant="inset"` 6 页 Warm Moss Studio 控制台与双语文档同步）；全量 L3（Rust `fmt` / `clippy -D warnings` / 1,671 passed + `zsh -n` + Console 41 文件 7 项门禁/Oxc AST 0 违规/3 视口单二进制 E2E + macOS Swift 1,052 passed + 官网 77 passed + 零 Tokio 与隐私扫描）全绿。
- SECURITY-AUDIT: 2026-12-08 完成全分支双路深度 Code Review + `/larry-security`（`osv-scanner 2.7.0`、`gitleaks 8.30.1`、`pnpm audit --registry=https://registry.npmjs.org`）+ GitHub Dependabot 治理（报告归档至 `reports/full-branch-review-and-security-audit.md`）：清零全部 5 项 P0（`<state>/asks/` 三层围栏拼写、Plane B AGY 热 worker 读隔离、开机 `<30s` `Instant` 下溢 panic、`serde_json`/`rustix`/`rusqlite` 安全升级、`site/pnpm-workspace.yaml` 占位符）+ 19 项跨端 P1 + 全部高价值 P2，吸收 Dependabot PR `#87`/`#88`/`#97` 并补齐 `.github/dependabot.yml` 的 `/apps/console` 与发布包前端许可证清单；复扫 670 依赖包 OSV **0 漏洞**、官方 npmjs audit **0 漏洞**、生产代码 secret **0 命中**、Rust **1,685 passed**、Swift **1,053 passed**、Site **77 passed**、单二进制 3 视口 E2E **全绿**。
- POST-MERGE-ITERATION: 2026-12-09 完成 007 主干落地后的三批体验深化与三路深审加固（详见 `reports/slack-macos-review-20261209.md`）：① Console UX 打磨与 3 级 Caution 技能审计/Slack 品牌锁定；② Slack 原生 Agent 轮播 `loading_messages`、30m 超时与 3m 交互卡顿恢复卡 + 带外 `turn-abort.json`、`moss progress` CLI、`chat.jsonl` 与 LLM 提示解耦及 6 条/2h 线程回填；③ macOS 面板休眠、FSEvents 分通道、默认 10 条并置底、纯 `.pointerStyle` 光标修复、可视化 `moss-kube` Host 状态卡片与底部常驻终端引导、Owner DM 活跃 Assistant 线程路由，及全量 3 项 P0 + 15 项 P1 + 8 项 P2 安全/并发/生命周期修复、单测、测试占位令牌拼接清理与双语指南同步（收口发版单元提交 `8843312`）。全量验证绿：Rust `fmt`/`clippy -D warnings`/1,737 passed + Swift 1,076 passed + Console 54 文件 8 项 UI 门禁/构建 + 官网 77 passed + `gitleaks` 0 命中 + 0 PII。
- STAGE-CLEAN: 2026-12-09 commits=[cc-moss:23→1+1] review=[fixed:26 held:0] artifacts=0 kanban=ok（无损收敛为主干发版单元 `8843312` + SDD 档案提交 `4930a28`；本地备份 ref 已复核并清理；`tasks/done/` 21 份 spec 107 项验收条目全勾选并过 `stage_clean_check.sh`）
- ARCHIVE: 2026-12-09 补修 Linux CI 三处小项（`f16a9f4` `install.rs` 平台 `dead_code` 与 `katex >=0.18.2` 覆盖、`24a7a93` 分页 mock 按 `Content-Length` 完整读取、`ed0e3d9` `agy_e2e` Linux `ETXTBSY` 重试），GitHub Actions CI `48265072403`（7/7 全绿：Linux/macOS Rust 测试、`fmt+clippy`、`MSRV`、macOS App、Console、Homebrew）与 Site 全绿；沉淀 `LESSONS.md`，清理本地备份 ref 与历史分支，正式归档至 `.sdd/archive/20261209-007-moss-kube-agent/`。

## 推进节奏

1. **Wave 1–4（P1–P4 · ✅ 12/12 已完成）**：双平面隔离、Slack 感知、人味沟通、富产物交付、三层记忆、`skills-user/` 自进化、`restart-sentinel`、0-Token 巡检、多会话总管与纵深安全全部落地并通过双路 R1 + L3。
2. **Wave 5（P5 视觉拍板 + 底座 · ✅ 3/3 已完成）**：3 方向视觉比选板经用户拍板 → `T5.1`（`<home>/todos/` 看板存储 + CLI + 巡检/温池快照）→ `T5.2`（内嵌纯同步 HTTP/SSE 服务 + 零信任鉴权 + 全量 API）→ `T5.3`（`apps/console/` `larry-ui` 脚手架 + 总览/Todos/会话中心）。
3. **Wave 6（P6 ∥ P7 四路并行 · ✅ 4/4 已完成）**：`T6.1`（成品画廊/资料箱 Lightbox + 人格瀑布流）∥ `T6.2`（记忆图谱瀑布流/换位视角镜 + 同事/群组名片）∥ `T7.1`（三轨全局技能表 + 主动巡检）∥ `T7.2`（纯只读审计记录表 + 审计总览 Board）。
4. **Wave 7（P8 实时推送、内嵌单二进制与收口 · ✅ 2/2 已完成）**：`T8.1`（专属运行开关 + 实时 SSE 脉搏）→ `T8.2`（`rust-embed` 单二进制内嵌 + UI 静态门禁/3 视口 E2E + 双路 R1 + 全量安全审计 + post-merge Slack/macOS 打磨与 stage-clean 收口）。

## 开放问题

无（Phase 1–8 全部 21 项任务及 post-merge 体验/安全加固均已拍板落地并验收通过）。

## 已定调（防翻案）

- 2026-12-06 用户定调：主人 Agent 模式正式命名为 **`moss-kube agent`**。
- 2026-12-06 用户定调：定位授权设备数字人员工，强调**有人味儿的人类沟通**（从 `find-skills` 社区高星技能吸收）与 **Slack 长内容富产物交付**（`.md` / `.html`+`.png` / Canvas）。
- 2026-12-06 用户拍板启动（G1-APPROVED）：采用 Q1=A（频道 Worker 按需短会话 + 10m 温池）、Q2=A（P2 一次加齐 `files:write`/`files:read`/`canvases:write` 且 Free 降级 `.md`）、Q3=A（优先按阶段实施 `007-moss-kube-agent`），以 `larry-sdd` + 并行 Agent Team 推进。
- 2026-12-07 用户定调：内嵌 Web 管理控制台与数字员工标准 Todos 看板（`backlog/doing/review/done`）直接作为 `007-moss-kube-agent` 的 **Phase 5–8** 演进，不单拆 `008`；采用 **方案 A**；UI/UX 严格走 **`larry-design` & `larry-ui`** 单引擎。
- 2026-12-07 用户拍板：**视觉方向锁定 Direction B · Warm Moss Studio**，采用 `ConsoleShell variant="inset"` 浮岛内嵌画布，严守三条红线：① 零聊天对话；② 一切审批与决策仅走 Slack Owner 单一通道，Web 仅做只读审计；③ 绝不重复 macOS `cc-moss` 客户端设置中已有的 24 项配置，仅保留 macOS 未覆盖的数字人专属运行开关。
- 2026-12-08/09 用户定调：Slack 长任务采用原生 Agent `loading_messages` + 拟人化同事分工口吻（杜绝写死机械等待话术）+ 30m 上限与 3m 交互卡顿恢复卡 / 带外 `turn-abort.json`；`chat.jsonl` 展示与 LLM prompt 解耦，线程回填限近 6 条 / 2h 且按 Moss epoch 持久化。
- 2026-12-09 用户定调：macOS 面板非前台/非对话页休眠 + 分通道 FSEvents + 默认 10 条并置底；Host 模式客户端不渲染复杂对话，居中展示可视化 `moss-kube` 状态卡片并底部常驻「在终端中打开」引导；Owner DM 主动推送统一路由至活跃 Assistant 线程。
