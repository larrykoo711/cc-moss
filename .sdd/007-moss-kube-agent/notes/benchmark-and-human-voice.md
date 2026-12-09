# 007-moss-kube-agent 调研底座：三家架构对标 × 人类沟通技能 × Slack 2026 实测渲染

> 核实日期：2026-12-06｜全部条目均经官方文档、源码或实测核验，且已脱敏，不含私有凭据或账号信息。

---

## 1. 三家参考系统横向对标（OpenClaw × Hermes Agent × 本地参考架构）

| 能力维度 | OpenClaw | Hermes Agent | 本地 tmux 数字员工参考架构（17 轮实战） | `moss-kube` 收敛决策 |
|---|---|---|---|---|
| **Slack 通道与交互** | Socket Mode、原生流式、`assistant.threads.setStatus`、表格转块/代码、线程回溯 20 条、`joinIntro` | Socket Mode、线程续聊免重复 `@`、`!command` 线程兜底、`home_channel`、Block Kit `markdown` | 1.5s 突发消息合并、8 级防编造阶段 Loading、原子 Outbox + 回执、`[[say:]]` 内部防泄漏 | **全吸收**：Socket Mode + 1.5s 突发合并 + `:eyes:`/思考态 + 原生 `markdown`/`table` + 线程免 `@` + `!cmd` + `home_channel` |
| **会话与隐私隔离** | `sessionKey` 分离 DM/频道/线程；硬禁 `MEMORY.md` 进入群聊；Per-Session FIFO Lane + 有界插队 | 平台+线程独立 session；SQLite `state.db` 统一账本 | 单 Main 共享对话窗（官方自标为进 Slack 的最大隐私短板） | **双平面物理隔离**：Owner 主脑与频道 Worker 独立窗口 + 独立 SQL Scope，物理根绝私密串台 |
| **记忆与缓存** | Markdown 3 层 + 混合检索（30 天时间衰减）+ 压缩前静默 `memoryFlush` | 三层 Prompt Cache + 有界冻结快照（`MEMORY.md` 2200 字 / `USER.md` 1375 字）+ FTS5 `session_search` | 5 层纯文件 + 原生 `/remember`，未落地 SQLite/FTS | **保留 4 支柱 FTS5**，叠加三层 Prompt Cache 冻结快照 + 压缩前 `memoryFlush` + 时间衰减 |
| **自学习与自升级** | 7 级 Skills + `restart-sentinel.json` 跨重启唤醒原线程 | `skill_manage` 闭环自建/patch + Advisory Linter（反流水账）+ `skills_guard` 安全隔离扫描 | 系统骨架硬锁（禁改 hooks/scripts）+ `.snapshots/` + Fresh Start 重启自检 | **三合为一**：硬锁骨架 + 新增 `skills-user/`（L0/L1/L2 + Linter + Guard + Owner 审批卡）+ Sentinel 安全自重启 |
| **主动巡检与定时** | `HEARTBEAT.md`（`HEARTBEAT_OK` + 夜间 `activeHours`）vs 隔离 Cron（`announce`） | 隔离 Cron + `[SILENT]` 静音守卫 + `--no-agent` 零成本脚本探针 + 预算限流 | 实证 LLM `/loop` 5 天执行 0 次、二号常驻 LLM Steward 卡死 18 天；转代码层 5s 完结推 + 5m `/usage` 零 Token 探针 | **Rust 确定性降维**：高频巡检/指纹卡死/额度探针全归 Rust（0 Token）；低频用 `HEARTBEAT.md` + 隔离 Cron |
| **多会话与安全** | 5 层 subagent 树 + Docker/Podman 容器沙箱 + `EXTERNAL_UNTRUSTED_CONTENT` 加壳 + Slack 按钮审批 | 单调降权 `delegate_task` + Step-Up 审批 + 300s Fail-Closed（注意 `.env` 与 Docker 跳审批隐患） | Main 禁自跑重活（防卡死 1h+），重活派持久 tmux 会话 + `NEEDS_GRANT` 零落盘授权 | **跳过容器群与二号 LLM**：复用 `cc-moss` 既有 `agy`/`claude` 托管会话；全凭据放 macOS Keychain + 加壳 + Step-Up 300s 拒 |

---

## 2. `find-skills` 人类沟通技能精选与「有人味儿」法则

通过 `npx skills find` 检索 `skills.sh` 生态并逐一核实安装量与规则正文：

| Skill（`owner/repo@skill`） | 安装量 | 核心长板 | `moss-kube` 吸收方式 |
|---|---|---|---|
| `vercel-labs/agent-skills@writing-guidelines` | 150.1K | 主动语态、直接称呼、去废词、克制加粗、短句 | 提炼进 `moss-voice` 核心法则 |
| `op7418/humanizer-zh@humanizer-zh`（本机已装） | 62.1K | 中文 31 条去 AI 腔检查点 + 事实/不确定性铁律 | 直接作为中文去 AI 腔基准 |
| `blader/humanizer@humanizer` | 15.8K | 24+ 英文 AI 腔痕迹（假对比/强三段/破折号滥用/客服腔） | 提炼进 `moss-voice` 英文法则 |
| `wshobson/agents@team-communication-protocols` | 10.5K | 团队协作礼仪、禁止往群里倒原始 JSON/长日志 | 写入频道交付与多会话回报纪律 |
| `slackapi/slack-skills-plugin@slack-messaging` | 5.9K | Slack 官方消息礼仪、emoji 代替水话、线程规范 | 作为 Slack 表面表达规范基准 |
| `anthropics/knowledge-work-plugins@slack-messaging` | 4.2K | 职场 Slack 留白、≥3 项再用列表、匹配频道温度 | 与 `slackapi` 合并提炼 |
| `softaworks/agent-toolkit@professional-communication` | 4.2K | 5 秒扫读法则、What-Why-How、No Hello | 写入汇报与异步回复结构 |
| `bencium/bencium-marketplace@adaptive-communication` | 3.7K | 静默识别用户语境（指令/试探/烦躁）而不装心理医生 | 写入 `SOUL.md` v2 语境自适应规则 |
| `refoundai/lenny-skills@written-communication` | 2.3K | 结论先行（金字塔原理）、SCR（现状→卡点→方案） | 写入事故与决策汇报模板 |
| `nousresearch/hermes-agent@humanizer` | 1.4K | “Add Soul” + 发前 1 秒自问「哪句一眼像 AI？」 | 作为出站前最后一道自检规则 |

> **上下文预算策略**：不在系统提示里堆砌 9 份完整外部 Skill，而是将上述精粹蒸馏为约 45 行的托管技能 **`moss-voice/SKILL.md` + `SOUL.md` v2**（默认生效）；同时支持用户按需用 `npx skills add` 在 `skills-user/` 安装原版长文润色技能。

### 蒸馏后的 6 条「有人味儿」铁律
1. **零客服腔与零拍马屁**：禁「好问题！」「很高兴为您效劳」「您说得非常对」「希望能帮到您」「总而言之」。直接答或直接做。
2. **首行即结论（5 秒扫读）**：第一句给结果、状态或待拍板项，绝不把「我先查了 A 再查了 B」的工具流水账堆在结论前。
3. **静默感知语境，不装心理医生**：给指令就直给解法；探索性想法给 2 条路径 + 权衡；吐槽卡壳先 1 句自然共情再动手——绝不说「我注意到你现在很焦虑」。
4. **反机械排版与伪深度**：拒绝「不仅 X 更是 Y」、拒绝硬凑三段式、拒绝破折号刷屏、拒绝空洞动词（「赋能/抓手/里程碑」）、拒绝无证据夸大。
5. **用 Slack 原生社交动作降噪**：收到先挂 `:eyes:`、完成挂 `:white_check_mark:`、无事可说返回 `[[silent]]`，不发「收到，我马上去看！」类水气泡。
6. **发前 1 秒自检**：发送任何非平凡回复前自问一句「哪句话一眼像 AI 生成的？」——直接删掉它。

---

## 3. Slack 2025/2026 真实渲染能力与富产物交付实测事实

### 3.1 现代 3 步文件上传 API（`files.upload` 已正式退市）
- 旧接口 `files.upload` 已于 **2025-11-12 正式下线**，必须走新版 3 步外传流程：
  1. `POST /api/files.getUploadURLExternal`（`filename`、`length`、`snippet_type?`）→ 拿 `upload_url` + `file_id`。
  2. `POST <upload_url>`（原始二进制 body，**严禁携带 Slack `Authorization: Bearer` 头**）→ `200 OK`。
  3. `POST /api/files.completeUploadExternal`（`files: [{id, title}]`、`channel_id` 单频道、`thread_ts` 父消息 ts、`initial_comment` 或 `blocks`——**注意两者互斥，传了 `initial_comment` 会静默忽略 `blocks`！**）。
- **所需 OAuth 权限**：`files:write`（上传分享，且 Bot 须在目标频道内）、`files:read`（读取用户发来的图片/文档）、`canvases:write`（可选，用于原生 Canvas）。

### 3.2 各格式在 Slack Desktop & Mobile 的真实渲染表现

| 格式 / 通道 | 线程内原生渲染 | 桌面端查看器 / 移动端 | 工程关键陷阱（必须规避） |
|---|---|---|---|
| **Block Kit `type: "markdown"`** | **原生渲染标准 Markdown**（`**bold**`、`#` 标题、链接、清单、代码块、管道表），累计上限 **12,000 字符** | 桌面 + 移动端均原生美观 | 所有 `#`/`##`/`###` 渲染同字号；`block_id` 不保留；仅需现有 `chat:write`（**零重授权**） |
| **Block Kit `type: "table"`** | 原生结构化数据表格（每条消息最多 **1 张**，上限 **100 行 × 20 列 / 10,000 字符**） | 桌面 + 移动端对齐清晰 | 超出 1 张表拆消息或进 Canvas；仅需现有 `chat:write` |
| **Slack Canvas**（`canvases.create`） | 线程贴 Canvas 卡片链接，原生渲染 `h1–h3`、交互勾选框、Callout、≤300 格表格（上限 **1 MiB**） | 桌面 + 移动端原生体验最佳 | ① Free 套餐调独立 `canvases.create` 报 `free_teams_cannot_create_standalone_canvases`（需自动降级为 `.md` 上传）；② Paid 套餐新建后默认仅 Bot 可见，**必须再调 `canvases.access.set` 授权**；③ 不支持 `h4–h6`、不支持嵌套列表进引用、不渲染 Mermaid |
| **`.md` 文件附件** | 线程内紧凑文件卡 | 桌面端内置 Markdown 预览；移动端常退化为纯文本 | 零门槛通用兜底（Free 套餐或无 `canvases:write` 时首选），Mermaid 仍为源码 |
| **`.html` 文件附件** | **仅显示代码片段/文件卡，绝不内联执行 JS/HTML**（Slack XSS 防护） | 点击下载后在本地浏览器打开交互 | **绝不能只丢一个 `.html`**：必须配 **3 行摘要 + 自动光栅化 `.png` 预览图 + `.html` 附件**，让用户线程里一眼看效果、点开下载可交互 |
| **`.png` / `.pdf`** | `.png` **全尺寸内联展示**；`.pdf` 文档缩略卡 | 桌面全屏看图/翻页；移动原生缩放与 PDF 预览 | 图表、架构图、Mermaid、网页预览一律转 `.png`；多页排版报告可用 `.pdf` |
| **`.svg`** | **灰色未知文件卡，无缩略图**（XSS 风险拦截） | 无预览 | **严禁直接上传 `.svg`**，入 Outbox 前自动光栅化为 `.png` |

### 3.3 `moss-kube` 智能交付决策矩阵（`DeliveryPlanner`）

| 交付物类型 / 长度 | 主交付通道 | 降级 / 伴随产物 |
|---|---|---|
| 确认收到 / 轻信号 | Emoji 反应（`:eyes:` / `:white_check_mark:`） | 无文本水话 |
| 短回复（`< ~800` 字） | 人类口语对话（`chat.postMessage`，带代码/链接走 `markdown` block） | — |
| 中等结构化状态 / 分诊（`800–2500` 字） | Block Kit `markdown` block + 可选 1 张 `table` block + `actions` 按钮 | 超 12K 自动按围栏安全分片 |
| 长报告 / 调研 / Diff / Spec（`> ~2000` 字） | **3 行人话摘要** + **Slack Canvas**（先清洗 `h4→h3`、表≤300 格、调 `canvases.access.set`） | Free 套餐或无 `canvases:write` 自动降级上传 **`.md` 文件**；无 `files:write` 降级分片 + 1 行补权提示 |
| 架构图 / 图表 / Mermaid / 静态报告 | **1–2 行结论** + **`.png`（或 `.pdf`）附件** | `.svg` / Mermaid 自动光栅化为 `.png` |
| 交互式 HTML 报告 / Playground / 看板 | **3 行人话摘要** + **内联 `.png` 首屏预览图** + **`.html` 下载附件** | 无截图能力时降级 3 行摘要 + `.html` + 引导下载浏览器打开 |
