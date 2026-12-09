# DESIGN — 007-moss-kube-agent：将 `moss-kube` 升级为授权设备的数字人员工

> 核实日期：2026-12-07｜基线：`cc-moss` `feature/007-moss-kube-agent`（Phase 1–4 12/12 Done + 双路 R1 PASS）｜调研底座见 [notes/benchmark-and-human-voice.md](notes/benchmark-and-human-voice.md)

---

## 1. 目标与核心定位

把 `cc-moss` 的主人 Agent 模式正式命名为 **`moss-kube agent`**，定位为驻扎在授权 Mac 上的**数字人员工**：
1. **物理不串台**：Owner 私聊主脑与团队频道协作物理分离，绝不把老板私人笔记带进公司群。
2. **懂团队与场合**：零重授权补齐 Slack 组织花名册、频道 `Topic/Purpose`、`roles/<channel_id>.md` 与线程前 20 条上下文。
3. **有人味儿 + 富产物交付**：吸收 `find-skills` 社区 Top 9 人类沟通技能，像高信任老搭档说话；长内容自动走「3 行摘要 + Slack Canvas / `.md` / `.html`+`.png`」交付。
4. **能安全成长与自升级**：三层 Prompt Cache 冻结记忆 + 持久化 `skills-user/` 闭环学习（Linter + 安全扫描 + Owner 审批）+ `restart-sentinel` 后台排空自重启。
5. **主动值守但不臃肿**：高频巡检全归 Rust 确定性 0-Token 状态机，重活派给 `cc-moss` 托管的 `agy`/`claude` 会话，凭据全放 macOS Keychain + 不可信加壳 + Step-Up 300s Fail-Closed。

---

## 2. 三平面总架构（ASCII 数据流）

```text
                       Slack Workspace (Socket Mode WSS, 零公网暴露)
                                            │
            ┌───────────────────────────────┴───────────────────────────────┐
            ▼ Inbound (1.5s 突发合并 / 线程免@ / !cmd / 附件→inbox/)          ▲ Outbound (mrkdwn·BlockKit / 3步Upload / Canvas)
┌───────────────────────────────────────────────────────────────────────────┴──────────────────┐
│                     cc-moss Rust Daemon (编译态确定性内核 · 持有 macOS Keychain)                 │
│                                                                                              │
│  ① 8 规则 Fail-Closed 门禁 + 外部内容加壳 <<<EXTERNAL_UNTRUSTED_CONTENT>>> + Step-Up 状态机      │
│  ② 组织/频道缓存同步: users.list→contacts/ · conversations.info→channels/ · replies(20)       │
│  ③ Per-Session FIFO Lane (Owner 前台 15s 有界插队) + TurnOrigin (user vs internal 防泄密)      │
│  ④ 0-Token 巡检状态机: 5s 完结推 · 5m 两轮指纹防误报 · /usage 额度探针 · 2h 闲置离线归档         │
│  ⑤ 调度与自启: HEARTBEAT.md (夜间休眠) · 隔离 Cron (home_channel) · restart-sentinel.json      │
└───────────────────────────┬───────────────────────────────┬──────────────────────────────────┘
                            │                               │
          ┌─────────────────▼─────────────────┐   ┌─────────▼────────────────────────┐
          │ 平面 A：Owner 主脑 (常驻 moss-kube) │   │ 平面 B：频道隔离 Worker (按需独立窗)  │
          │ • 入口：Owner DM / 面板 / 内部汇报  │   │ • 入口：白名单频道 @moss & 同线程续聊  │
          │ • 记忆：完整 4 支柱 + Private Notes │   │ • 记忆：仅 shared + channel:<cid>    │
          │ • 表达：moss-voice + DeliveryRouter│   │ • 注入：#频道名 + Topic + roles/     │
          │ • 进化：skills-user/ 提案 (需审批)  │   │ • 权限：L0–L1，越界转 Owner 按钮审批  │
          └─────────────────┬─────────────────┘   └──────────────────────────────────┘
                            │ L2/L3 重活 (>60s / 改代码 / 出报告) 严禁主脑自阻塞
                            ▼
          ┌──────────────────────────────────────────────────────────────────────────┐
          │ 平面 C：cc-moss 托管执行会话池 (agy / claude 持久 tmux 会话 + NEEDS_GRANT)  │
          │ • 保留模型/effort 精确恢复 · 不可自我提权 · 终态事件 5s 推送回主脑聚合汇报    │
          └──────────────────────────────────────────────────────────────────────────┘
```

---

## 3. 能力地图（Capability Map C1–C8）

| 能力 | 当前 `005` 现状 | `moss-kube` 目标设计 | 对应任务 |
|---|---|---|---|
| **C1 · 双平面隐私隔离** | ⚠️ SQL 软隔离，但 DM 与频道共用同一常驻对话窗，存在上下文串台风险 | Owner 主脑与频道 Worker 物理分窗 + `chatKey` 统一寻址 + `TurnOrigin` 内部静音门禁 + Per-Session FIFO Lane | **T1.1** |
| **C2 · 组织/频道/Topic 感知** | ❌ 仅 7 个 Slack API；不认识同事、无频道名/Topic、无线程历史、`roles/` 未注入 | 零重授权补齐 `users.list` / `conversations.{list,info,replies}`；先响应后建档；自动注入 Topic + `roles/<cid>.md` + 近 20 条 | **T1.2** |
| **C3 · 流式体验与 Block Kit** | ❌ 纯文本裸发（`blocks: None`），无 `:eyes:`、无思考态、无突发合并、无按钮转译 | 1.5s 突发合并 + 1s `:eyes:` + `assistant.threads.setStatus` 防编造阶段探针 + 原生 `markdown`/`table` + 按钮转译 | **T1.3** |
| **C4 · 有人味儿沟通体系** | ⚠️ `SOUL.md` 面向小浮窗 1–5 行，缺去 AI 腔、语境自适应与频道声调纪律 | 蒸馏 Top 9 `skills.sh` 技能为 `SOUL.md` v2 + `moss-voice/SKILL.md`（零客服腔、5 秒扫读、静默共情、发前 1 秒自检） | **T1.4** |
| **C5 · 富产物交付（MD/HTML/Canvas）** | ❌ Manifest 无 `files:write`/`files:read`，无附件上传/下载，长回复刷屏 | 3 步 `UploadExternal` + 原子 Outbox + 异步 `inbox/` 下载；`DeliveryPlanner` 按形态路由 Canvas / `.md` / `.html`+`.png`（禁裸 `.svg`） | **T2.1, T2.2** |
| **C6 · 缓存友好记忆与自进化** | ⚠️ 4 支柱 FTS5 已有，但 `.agents/` 升级被清空、无纠偏闭环、自重启会中途自杀 | 三层 Prompt Cache 冻结快照 + 压缩前 `memoryFlush` + 时间衰减；`skills-user/`（Linter + Guard + 审批卡）；`restart-sentinel` | **T3.1–T3.3** |
| **C7 · 主动工作引擎与多会话总管** | ❌ 被动响应，无巡检/早晚报/重活分流机制 | Rust 0-Token 巡检（完结推/两轮指纹/额度探针/2h 归档）+ `HEARTBEAT.md` + 隔离 Cron（`home_channel`）+ 重活派托管会话 | **T4.1, T4.2** |
| **C8 · 纵深安全与分级治理** | ✅ Keychain + Fail-Closed 门禁 + Host 总闸已立 | 补齐不可信加壳 + Step-Up 300s Fail-Closed 按钮审批 + `NEEDS_GRANT` 零落盘临时授权 + macOS 设置项 + 重型评审 | **T4.3** |

---

## 4. 代码锚点核验账本（核实日期：2026-12-06）

| 锚点文件 | 当前真实状态（实读核验） | `007` 演进落点 |
|---|---|---|
| `crates/moss-core/src/slack/manifest.rs` | 14 bot scopes / 7 bot events；含 `users:read`、`channels:read`、`channels:history`、`reactions:write`、`assistant:write`；**不含** `files:write`、`files:read`、`canvases:write` | P1 零改动；T2.1 增补 `files:write`/`files:read`（+ 可选 `canvases:write`） |
| `crates/moss-core/src/slack/api.rs` | `SlackApi` trait 仅 7 方法（`auth_test` / `apps_connections_open` / `conversations_open` / `users_info` / `chat_post_message` / `chat_update` / `views_open`） | T1.2 加 4 读接口；T1.3 加 `reactions_add/remove` + `assistant_set_status`；T2.1/T2.2 加 3 步外传与 Canvas 接口 |
| `crates/cc-moss/src/cmd/slack.rs` | `handle_socket_frame`（L800）仅接 `message`/`app_mention`；`record_slack_inbound_to_brain`（L965）仅给 Owner 填姓名；`frame_slack_prompt`（L1018）未注入 Topic/`roles/`；`flush_moss_replies`（L1058）发纯文本 `blocks: None` | T1.1 拆双平面路由 + FIFO Lane；T1.2 补组织/Topic/线程注入；T1.3 补突发合并/状态条/Block Kit；T2.1 接 Outbox/Inbox |
| `crates/moss-core/src/moss/home.rs` | `USER_DIRS`（L34）含 7 个 Brain 目录；`lay_out_for`（L118）清空 `.agents/` / `.claude/` 非托管文件 | T3.2 保留骨架硬锁，新增 `Kind::User` 的 `skills-user/` 与 `channels/`、`outbox/`、`inbox/` |
| `crates/moss-core/src/brain/{mod,index,contacts,store}.rs` | 4 支柱 + SQLite FTS5 + SQL `CallerScope` 硬隔离已实现；缺时间衰减、频道元数据缓存与冻结快照导出 | T1.2 扩 `channels/` 与联系人群同步；T3.1 扩 30 天时间衰减与有界快照 |
| `crates/cc-moss/templates/moss/{AGENTS,SOUL,SECURITY}.md` & `skills/` | `SOUL.md` 偏面板 1–5 行短泡；无 `moss-voice`；无 `skills-user/` 加载指令 | T1.4 升级 `SOUL.md` v2 + 新增 `moss-voice/SKILL.md`；T3.2 增 L0 索引注入 |
| `crates/cc-moss/src/cmd/daemon.rs` | 主循环（L116）调度 `moss.tick`、`tidy`、`provider`、`keep_awake`、`boot_recovery`、`slack_worker` | T3.3 接 `restart-sentinel.json` 排空重启与原线程回调；T4.1 挂 Rust 确定性巡检与 Cron/Heartbeat 节拍器 |
| `apps/macos/Sources/CCMoss/SlackSettings*` | 已支持连接、Owner、允许私信/频道、离席转发与远程主人模式 | T4.3 补齐 `home_channel`、夜间静默时段、`skills-user/` 审批与文件权限状态展示 |

---

## 5. 开放问题与默认推荐（待用户拍板）

| 编号 | 决策点 | 选项 | 推荐默认值 |
|---|---|---|---|
| **Q1** | 频道隔离 Worker 运行形态（T1.1） | **A**：按需短会话（收到频道 `@` 拉起隔离上下文，空闲 10m 回收，省内存零常驻）<br>**B**：按活跃频道保活常驻池（首响更快但多占内存） | **A（按需短会话 + 10m 温池）**：兼顾低内存与连聊线程首响 |
| **Q2** | Slack Canvas 权限策略（T2.1–T2.2） | **A**：Manifest 默认加入 `files:write` + `files:read` + `canvases:write`（Paid 走 Canvas，Free 自动降级 `.md`）<br>**B**：只加 `files:write` + `files:read`，长文一律交付 `.md` 附件 | **A**：一次重装同时解锁 Canvas 与文件上传，代码自动探测 Free 套餐无缝降级 `.md` |
| **Q3** | 实施顺位与 `006-rex-ghostty-craft` 的关系 | **A**：先推 `007-moss-kube-agent` P1+P2（立竿见影用上数字员工），再回头做 `006`<br>**B**：先完成 `006` 再做 `007` | **A**：你当前已在日常重度使用 Slack × Moss，先做 `007` P1–P2 收益最高 |

---

## 6. 第二阶段演进（Phase 5–8 · M9）：内嵌 Web 管理控制台 & 数字员工标准 Todos 看板

> 演进契机（2026-12-07 用户定调）：`moss-kube` 数字员工在全生命周期内积累了大量运行资产（会话、空间文件、4 支柱记忆、通讯录、技能库、主动巡检/Cron、审批与审计日志、31 项配置），且需要专属的**数字员工标准 Todos 任务看板（`backlog / doing / review / done`）**。开启 `moss-kube` 后，应由 `cc-moss daemon` 原生内嵌轻量本地 Web 管理后台，供人类随时可视化管理、审批与调优；UI/UX 严格基于 **`larry-design` & `larry-ui`** 单引擎打造，作为 `007-moss-kube-agent` 的 Phase 5–8 延续交付（不单拆 `008`）。

### 6.1 行业对标与架构选型（OpenClaw Control UI / Hermes Dashboard → `cc-moss` 原生同步架构）

| 维度 | OpenClaw Control UI | Hermes Dashboard | **`moss-kube` Embedded Console（本设计）** |
|---|---|---|---|
| **服务形态** | 网关内置 Vite+Lit（`127.0.0.1:18789`） | 独立 FastAPI+React（`127.0.0.1:9119`） | **内嵌在 `cc-moss daemon` 的纯同步 Rust HTTP/SSE 服务（`127.0.0.1:17420`）**，零 Tokio、零运行时 Node 依赖 |
| **前端打包** | 预编译静态产物随包分发 | 静态 dist 挂载 | `apps/console/` 预编译后通过 `rust-embed` 打入 `cc-moss` 单二进制；开发期支持 `CC_MOSS_WEB_DEV_DIR` 热加载 |
| **本地鉴权** | Token URL strip + WS 鉴权 | 本地 Token | 每次 daemon 启动生成 256-bit CSPRNG 令牌存 `<state>/daemon/web-token`（`0o600`，`guard.rs` & Seatbelt 全树禁读）；`#token=` 前端秒剥换 `HttpOnly; SameSite=Strict` Cookie + `Host` 白名单防 DNS Rebinding + `Origin`/`X-Moss-CSRF` 校验 |
| **实时能力** | WebSocket RPC | 轮询 + SSE | 轻量独立线程 SSE (`/api/v1/events`) 推送审批、看板变更、巡检与委托终态（预留复用 `006 T2.1` `kqueue` 事件底座） |
| **UI 引擎** | Lit 自定义样式 | 标准 React | **`larry-design` + `larry-ui` 单引擎**（React 19 + Vite + Tailwind v4 + `radix-ui` + `@remixicon/react` + `@tanstack/react-table` + `sonner` + `recharts`），严禁 `framer-motion`/`lucide-react`/`monaco-editor`/`photoswipe`/`transition-all` |

### 6.2 6 视角旗舰观察与治理架构（零聊天 · 零审批 · 零重复设置）

> 2026-12-07 终版定调：三端各司其职——**macOS 客户端**管 24 项主机与基础设置，**Slack** 管对话与一切 Owner 审批，**Web 控制台**左上角严格对齐已连接的 **Slack App 头像与名称**（下方不显示技术模式标签），采用 **Direction B · Warm Moss Studio** + **`larry-ui` 旗舰组件库**，提供 6 个单一职责视角：

```text
moss-kube Embedded Console · Warm Moss Studio (127.0.0.1:17420 · 左上角同步 Slack App Avatar & Name)
├── 01. 概览 Overview   — 默认首页数字人大盘：Verdict 横幅 · 4 张 MetricSparkCard · 2:1 舞台 (45° MossSignalMap 双 Hub + 7 天趋势/24h 节律 + 活跃分身/拦截/成品)
├── 02. 任务 Todos ⭐   — 专业工具栏 (FacetedFilter/密度) · 4 列拖拽看板 (左色边/标签/分段子任务/AGY·Claude 胶囊/交付物芯片/DetailSheet) · 成品画廊 · 资料箱
├── 03. 知识 Knowledge  — 「记忆图谱」3 列 Card 瀑布流 (容量条/换位视角镜雾化上锁/鲜活光条) + 「人格」3 列 Card 瀑布流 (IDENTITY/SOUL/语料对照/面具/骨架)
├── 04. 通讯 Contacts   — 纯净双名片墙：同事名片 (磨砂隐私备注 SecretReveal) + 群组名片 (频道 #name / Topic / Purpose / 角色面具 / 温池态)
├── 05. 审计 Audit      — LarryUI TanStack Table v9 最佳实践：「审计记录」高密度单行表 (PillTabs/ScopedSearch/FacetedFilter/4px 门控条/AuditDetail) + 「审计总览」Board
└── 06. 技能 Skills     — LarryUI TanStack Table v9 全局 Skills 管理：统一纳管 skills-user/ + 小莫内置托管 + 全局 ~/.claude/skills & ~/.gemini/skills + 检疫与提案只读态
    (侧栏底角轻量抽屉收纳仅 macOS 未覆盖的 3 项专属开关：Cron 启停 / slack.join_intro / 本地令牌刷新)
```

### 6.3 新增后端数据结构（能力地图 C9–C10）

| 能力 | 存储路径 / 载体 | 核心不变量 | 对应任务 |
|---|---|---|---|
| **C9 · 数字员工 Todos 看板** | `<home>/todos/tasks.json` + `<home>/todos/events.jsonl`（纳入 `USER_DIRS`） | 4 列标准状态机（`backlog\|doing\|review\|done`）、`flock` 原子写、支持 CLI (`cc-moss moss todo`) 与 Web 双向同步；可绑定 `slot_id` / `delegation_id` / `outbox` 交付物；升级与 Claude↔AGY 切换永不清空；Plane B Worker / Subtask 只读禁改 Owner 任务 | **T5.1, T5.3** |
| **C10 · 嵌入式 Web 观察与审计台** | `<state>/daemon/{web-token,patrol-status.json,workers-status.json}` + `[web]` 配置节 | 严格仅绑定 `127.0.0.1`；`<state>/daemon/` 全树对 Agent 不可读（`guard.rs` + Seatbelt）；任意 HTTP 接口永不返回明文 Keychain 凭据；**物理不暴露任何审批放行路由（Step-Up / Ask / Skill 批准仅走 Slack Owner 单一权威通道）**；`Host`/`Origin`/`X-Moss-CSRF` 防 DNS Rebinding 与 CSRF | **T5.2, T6.1–T8.2** |

### 6.4 视觉与未来数字人体验定调（已拍板：Direction B · Warm Moss Studio）

- **2026-12-07 用户拍板**：锁定 **Direction B · Warm Moss Studio**（暖纸底 `#F9F7F4` + `#D97757` Mo 陶土橙 + `#2F7D57` 苔藓绿 + 暖咖暗色双模），并明确核心体验升级方向——**彻底告别「大片文字 + 传统 CRUD 表格」，打造具有丰富可视化与拟人化交互/文案的「未来数字人工作室」**。
- **详细交互、可视化组件与拟人文案规范**：独立成篇见 [DESIGN-console-ux.md](DESIGN-console-ux.md)（含 10 大模块逐一视觉重构：活体状态环、三平面 SVG 拓扑星图、便签任务桌、双环记忆容量表、换位视角镜、磨砂隐私信封、本领卡组装备台、24h 昼夜作息表盘、300s 倒计时实体签批单、故事时间线与 Read-First 5 卡设置）。
- **交互式高保真原型**：见 [diagrams/console-digital-human-prototype.html](diagrams/console-digital-human-prototype.html)（经 Agent Chrome 演示确认后作为 `T5.3`–`T8.1` 前端 Spec `## 对标卡` 唯一视觉基准）。
