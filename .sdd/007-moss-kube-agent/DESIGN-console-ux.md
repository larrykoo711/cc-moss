# DESIGN-console-ux — Warm Moss Studio：旗舰 6 视角数字人观察与治理台（终版）

> **三端单一真相源与体验铁律（2026-12-07 终版定调 · 用户批准开工）**：
> - **视觉皮肤与壳层**：锁定 **Direction B · Warm Moss Studio**（暖纸 `#F9F7F4` + `#D97757` 陶土橙 + `#2F7D57` 苔藓绿 + 暖咖暗色双模），侧栏与主工作台采用 **`larry-ui` `ConsoleShell` 浮岛内嵌画布（`preset="inset"`）**——外层侧栏落在暖纸底板，主舞台作为独立圆角内嵌画布浮起，精致留白与边框层次分明；技术栈严守 `larry-ui` 单引擎（React 19 + Vite + Tailwind v4 + `radix-ui` + `@remixicon/react` + `@tanstack/react-table` + `recharts` + `sonner`，零黑名单包、零 `transition-all`）。
> - **左上角品牌身份**：**头像与名字严格与已连接的 Slack App Bot 保持一致**（同步自 `auth.test` / `users.info` 并本地缓存头像，离线回退 `IDENTITY.md`）；**头像下方不展示 `AGY / 主人` 等技术标签**，保持干净拟人。
> - **零聊天对话**：对话归 Slack 与 macOS 浮窗。
> - **零 Web 审批**：Step-Up 300s、Ask、`skills-user/` 提案批准全部严格只走 **Slack Owner 单一权威通道**；Web 后端物理不注册审批写接口。
> - **零重复设置**：绝不复刻 macOS `cc-moss` 客户端设置已覆盖的 24 项配置；仅 3 项客户端未覆盖的专属开关（Cron 启停、`slack.join_intro`、本机 `0600` 令牌刷新）收纳于侧栏左下角轻量「运行开关」抽屉，不污染任何主视角。

---

## 1. 终版 6 视角导航与信息架构

| 顺序 | 导航名 | 定位与子视图 | 核心视觉与 `larry-ui` 组件映射 |
|---|---|---|---|
| **01** | **概览**（默认首页） | 数字人大盘 | **Verdict 一句话横幅** + **4 张带 Sparkline 的 `MetricSparkCard`** + **2:1 非对称主舞台**：左区 **45° 地铁式 `MossSignalMap`**（5 条实时信号站汇入「任务与成品」「安全审计」双 Hub）+ **近 7 天活跃堆叠柱图 & 24h 节律轨道**；右区 **活跃分身队列**、**最近安全拦截**与**刚交出的成品** |
| **02** | **任务** | 顶栏切 `看板 \| 成品画廊 \| 资料箱` | 专业工具栏（`FacetedFilter` 优先级/交付物 + 舒适/紧凑密度）+ **4 列精致拖拽看板**（`待安排 / 正在做 / 待过目 / 已交差`：语义图标、WIP 细线、优先级左色边、标签、分段式子任务条、AGY/Claude 分身胶囊、交付物芯片、`DetailSheet`）+ `outbox/` 画廊 + `media-inbox/` `MediaLightbox`（500MB 环） |
| **03** | **知识** | 顶栏切 **`记忆图谱 \| 人格`**，均用 **Card 瀑布流** | **记忆图谱（3 列 Card Masonry）**：`MEMORY`/`USER` 容量条 + `3-Tier Cache` + 分类筛选 + **「换位视角镜」**（切换群视角瞬间雾化上锁私密卡）+ 30 天鲜活光条；<br>**人格（3 列 Card Masonry）**：`IDENTITY.md`、`SOUL.md`、`moss-voice` 正反语料对照、各频道面具、`SECURITY.md`（🔒 只读骨架）与 `<home>/` 书架索引 |
| **04** | **通讯** | **仅包含同事名片与群组名片（Topic）** | 上区：**同事名片墙**（头像色环、角色、7 天互动柱、磨砂隐私备注 `SecretReveal` 拆封写审计）；<br>下区：**群组名片墙**（`#频道名`、实时同步的 **Topic** 与 **Purpose**、温池状态灯与该群角色面具） |
| **05** | **审计** | **LarryUI TanStack Table v9 + 审计总览 Board**（纯只读） | **审计记录（默认）**：带计数 `PillTabs` + `ScopedSearch` + `FacetedFilter`（平面/结果）+ 单行不折行高密度表 + **左侧 4px 门控状态条** + `DataTablePagination` + 行点击 **`AuditDetail` `DetailSheet`**（`复制排查提示` / 「事件解读」 / `KeyValueList` / 脱敏原始 `audit.jsonl`）；<br>**审计总览（Board）**：Verdict + `24h/7d/30d` + 5 张可钻取 KPI 卡 + 最活跃主体占比条 + 记录健康 |
| **06** | **技能** | **LarryUI TanStack Table v9 全局 Skills 管理** | 统一纳管本机全部技能：**自学习 `skills-user/`**（含 `.proposals/` Slack 待批态、`.snapshots/`、`.quarantine/` 检疫舱）+ **小莫内置托管技能** + **全局 Agent 技能（`~/.claude/skills` & `~/.gemini/skills` 含 `cc-moss-toolkit`）**；带计数 `PillTabs` + `ScopedSearch` + `FacetedFilter`（来源/状态/安全分级）+ 4px 门控条 + 分页 + 点击行开 **`SkillDetail` `DetailSheet`**（L0/L1/L2 渐进全文、Linter/安全扫描结果、快照版本、只读 Diff 对比）；工具栏支持一键同步内置技能（`cc-moss skill setup`） |

---

## 2. 配置归属真相表（零重复红线 · 2026-12-07 实码核验）

| 归属端 | 精确范围 | 呈现方式 |
|---|---|---|
| **macOS 客户端独管（24 项）** | `ui.language`, `claude.permission_mode`, `ask.enabled`, `sessions.default_agent`, `moss.backend`, `moss.mode`, `moss.daily_checkup`, `moss.daily_brief`, `moss.search_history`, `host.prevent_sleep`, `host.auto_restore_on_boot`, `slack.enabled`, `slack.owner_user_id`, `slack.allow_dm`, `slack.allowed_user_ids`, `slack.allowed_channel_ids`, `slack.alert_target`, `slack.home_channel_id`, `slack.quiet_hours`, `slack.presence_route`, `slack.away_after_minutes`, `slack.forward_ask`, `slack.allow_host_commands`, `update.check` | Web 控制台绝不重复建编辑开关 |
| **Web 专属轻量开关（3 项 + 令牌）** | `cron/jobs.json` 定时习惯启停、`slack.join_intro`、本机 `0600` `web-token` 刷新 | 收纳在侧栏底角「运行开关」抽屉，不单占一级菜单 |
