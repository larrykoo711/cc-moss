# 现状缺口诊断、`FROM_YOU` 安全实证与代码锚点校准

> 返回决策台：[../playground.html#overview](../playground.html#overview) · 权威规格：[../DESIGN.md](../DESIGN.md)
> 核验基线：`cc-moss` `main (3778d53)` · 核实日期：`2026-12-15`

## 1. 生产核心失血点与 14 项现状盘点

Round 1（`T8.1`–`T8.6`）已完成组织树、双引擎注入、Slack 保密防线、Web 拓扑与分层历史，但底层积木仍未接通统一可靠总线。三档现状判定如下：

| # | 能力模块 | 现状判定 | 实测现状与缺口诊断 | 实测代码锚点 |
|---|---|---|---|---|
| 1 | **组织树 & 拓扑画布** | ✅ 已实现生效 | `team_members`/`team_links` + 双引擎注入 + Web 拓扑画布已上线，可直接作为 Round 2 权限与路由真相源。 | `crates/moss-core/src/team.rs:4` |
| 2 | **`moss say` 身份隔离** | ❌ 安全缺口（P0） | 子会话调 `cc-moss moss say` 无调用方身份校验，直接写入 `chat::FROM_YOU` 与 `user-say.txt` 并清零 Brain 作用域，必须立即封堵。 | `crates/cc-moss/src/cmd/moss.rs:2209,2243` |
| 3 | **子会话回执回流 DM** | ⚠️ 未接通 | `active-slack-target.json` 读写已存在，但 `act.rs` 回调未继承 `origin_channel`/`origin_thread`，导致回执滞留本地对话。 | `crates/moss-core/src/moss/progress.rs:35` · `crates/cc-moss/src/cmd/act.rs:1173` |
| 4 | **DM 错位引用 / CJK / `NO_REPLY`** | ⚠️ 部分缺失 | `build_quote_prefix` 未覆盖顶层 DM 错位回帖；缺少代码块/URL 安全的 `normalize_cjk_bold` 与三层 `NO_REPLY` 变体统一清洗。 | `crates/cc-moss/src/cmd/slack.rs:7924` · `crates/moss-core/src/slack/format.rs:316` |
| 5 | **内置技能热叠加 & `%learn`** | ❌ 完全缺失 | 发版启动对账全量覆盖内置技能，无 `moss-slack-chat`、无 `skill-overrides/` 热叠加层，缺 `%learn` 1-Tap 提案与回滚闭环。 | `crates/moss-core/src/moss/guard.rs:83` · `api_audit_skills.rs` |
| 6 | **跨会话消息投递** | ⚠️ 盲发无门禁 | `cc-moss send` 直接 `paste_text + Enter` 裸敲 tmux，无持久化队列、无弹窗/busy/人类输入保护、无屏幕回读校验。 | `crates/cc-moss/src/cmd/send.rs:17,120` |
| 7 | **上级打断 & Compact 监控** | ⚠️ 仅 Moss 内部 | `Escape` 中止原语仅写死在 Moss 内部对话/worker 路径；缺少面向全舰队的祖先专属 `interrupt` 与 `compact` 90s 卡死看门狗。 | `crates/cc-moss/src/cmd/moss_talk.rs:983` · `crates/cc-moss/src/cmd/moss_worker.rs:1275` |
| 8 | **下级异常 & 上下文 Hook** | ❌ 完全缺失 | 已有 `hook.rs` 事件入口与 `PatrolEngine::eval_stuck`，但未按 `parent_slot_id` 路由上级，且 `Slot` 缺 `context_usage` 采集。 | `crates/cc-moss/src/cmd/hook.rs:33` · `crates/moss-core/src/moss/proactive.rs:858` |
| 9 | **舰队 Cron & 一次性定时** | ⚠️ 仅周期 Slack | `CronJob` 仅支持 5 字段周期发 Slack；会话内临时定时重启即丢且阻塞 runtime 升级；缺少 `Once`、`Session` 目标与 1-Tap 提案。 | `crates/moss-core/src/moss/proactive.rs:1252` |
| 10 | **Step-Up 批准后自动续跑** | ❌ 流程断点（P0） | 被 Taint 拦截的回合在 Owner 数秒内点击 Slack 批准后，若被拦回合尚未退出（`turn_taint.turn_id` 仍一致）或缺少 `origin` 路由上下文，`handle_step_up_interaction` 未稳定唤醒 Moss 续跑，导致被拦 `moss act` 静默丢失。 | `crates/cc-moss/src/cmd/slack.rs:12594,12644` |
| 11 | **Slack Canvas / Huddle 入站解析** | ⚠️ 原始 HTML / 路径暴露 | 转发 Canvas / Huddle AI 笔记（`filetype=quip` / `application/vnd.slack-docs`）因缺有效 `name` 退化为 `<file_id>-attachment.bin`（含原始 `<div class="quip-canvas-content">` HTML 与 `@U...` ID），且 `BOOTSTRAP` 引导直接透传私有 `moss/media-inbox/` 路径给下级会话。 | `crates/cc-moss/src/cmd/slack.rs:9234,9279` · `crates/moss-core/src/slack/files.rs:51,744` · `BOOTSTRAP.md.tmpl:28` |
| 12 | **旧版提醒子集缩减防重发** | ⚠️ 字符串精确比对 | `runtime-update-notified.json` 按完整列表字符串去重；当旧版会话从 `{A,B,C}` 缩减为子集 `{A}` 时字符串变化，24h 冷却失效导致数分钟内重复弹窗。 | `crates/cc-moss/src/cmd/proactive.rs:1787,1850-1865` |
| 13 | **长工具回合 60s 硬超时与硬编码兜底** | ⚠️ 超时拦腰截断 | 批量重启等耗时 >60s 回合触发硬超时截断，且兜底文案硬编码 `"Moss 收到了（没能取回回复，去终端看）。"`，未读取实际人格名。 | `crates/cc-moss/src/cmd/moss_talk.rs:414` |
| 14 | **`active-slack-target` 超时残留串线** | ⚠️ 跨线程污染 | 回合超时后若未清空 `active-slack-target.json` 且 `progress --say` 未核对 `msg_id`，后续日报/新回调会串线发入不相关的旧线程。 | `crates/cc-moss/src/cmd/moss_talk.rs:1018,1086` · `crates/cc-moss/src/cmd/progress.rs:387` |

---

## 2. 安全漏洞实证：`cc-moss moss say` 伪造 `FROM_YOU` 与授权台账污染

实测代码：`crates/cc-moss/src/cmd/moss.rs:2209–2258`（`pub fn say(json: bool, text: &str)`）。

### 缺陷链路
1. **无调用者身份甄别**：函数入口仅检查文本非空、无控制字符、Moss 已启用与 Daemon 运行中，完全未检测 `CC_MOSS_SLOT_ID` / `TMUX_PANE` / `CC_MOSS_ROLE` 等子会话上下文。
2. **无条件伪造 Owner 身份（Line 2243 & 2256）**：
   - 构造 `inbox::Message` 时写死 `from: chat::FROM_YOU.to_string()`；
   - 写入 `chat.jsonl` 时写死 `chat::Line::message(&message.id, &message.at, chat::FROM_YOU, text)`。
3. **污染高信任授权台账与清零作用域（Line 2251–2252）**：
   - 无条件调用 `super::act::record_user_say(&state(), &message.id)`，将子会话发出的消息 ID 登记进 `<state>/daemon/user-say.txt`（该文件原本专门用于防止 `chat.jsonl` 伪造 Owner 同意确认）；
   - 无条件调用 `super::brain::clear_active_scope(&state())`，清空当前 Slack 频道的 Brain 作用域上限。

### 危害定级
任何本地子会话（包括受非信任内容污染的 worker）只要调用 `cc-moss moss say`，即可在 Moss 侧伪装成真 Owner 亲自下达的指令，同时把该消息 ID 写入受信任的 `user-say.txt` 授权台账，造成**信任边界击穿与授权语义混淆**。

### 修复硬标准（`T8.10`）
- 仅当调用方确认为**真 Owner 终端**（无 Agent slot / role 上下文）时，才允许标 `chat::FROM_YOU`、写 `user-say.txt` 与清作用域；
- 所有子会话调用统一改标 `from: session:<name>` + `KIND_CALLBACK`，绝不写 `user-say.txt`、绝不调用 `clear_active_scope`，并补充专门的回归单测锁死该不变量。

---

## 3. 15 处精确代码锚点校准（`main · 23c56fc`）

以下路径与行号均已在当前工作区核实，供写 Task Spec 与代码评审直接定位：

| # | 模块 / 符号 | 实测文件与行号 | 校准判定 | Round 2 改动落点 |
|---|---|---|---|---|
| 1 | `cmd/moss.rs::say` | `crates/cc-moss/src/cmd/moss.rs:2209,2243` | ❌ 安全必修 | 封堵子会话写 `FROM_YOU`/`user-say.txt` 与清作用域（`T8.10`） |
| 2 | `cmd/send.rs::run` | `crates/cc-moss/src/cmd/send.rs:17,120` | ✅ 精确命中 | 默认改走 Per-Slot 收件箱 + `SlotCourier`，保留 `--raw-immediate`（`T8.13`） |
| 3 | `cmd/act.rs::run` | `crates/cc-moss/src/cmd/act.rs:1173` | ✅ 精确命中 | 继承 `active-slack-target.json` 自动回流 Owner DM + 去重（`T8.10`） |
| 4 | `moss/progress.rs` | `crates/moss-core/src/moss/progress.rs:35,156` | ✅ 精确命中 | 复用 `ACTIVE_TARGET_FILE` 原子读写作为回流锚点（`T8.10`） |
| 5 | `cmd/slack.rs::build_quote_prefix` | `crates/cc-moss/src/cmd/slack.rs:7924,8172` | ✅ 精确命中 | 维护 `latest_dm_inbound_ts` 补齐 DM 错位自动引用（`T8.10`） |
| 6 | `slack/format.rs` | `crates/moss-core/src/slack/format.rs:316,1017` | ✅ 精确命中 | 新增代码块/URL 安全 `normalize_cjk_bold`（`T8.10`） |
| 7 | `markers::parse` / `is_no_reply` | `markers.rs:306` · `snapshot.rs:361` · `proactive.rs:221` | ✅ 精确命中 | 三层统一清洗 `NO_REPLY` 及反引号/标点变体（`T8.10`） |
| 8 | `Escape` 中止原语 | `cmd/moss_talk.rs:983` · `cmd/moss_worker.rs:1275` | ✅ 精确命中 | 抽取共用安全中止状态机服务 `cc-moss interrupt`（`T8.14`） |
| 9 | `cmd/hook.rs` / `eval_stuck` | `crates/cc-moss/src/cmd/hook.rs:33` · `proactive.rs:858` | ✅ 精确命中 | 接入 7 类下级异常与 50/70/85% `ContextPressure` 路由（`T8.15`） |
| 10 | `transcript.rs` / `CronJob` | `transcript.rs:885` · `proactive.rs:1252` | ✅ 精确命中 | 采集 `usage`/错误流；扩展 `Once` 一次性定时与 `Session` 目标（`T8.15`/`T8.16`） |
| 11 | `handle_step_up_interaction` / 续跑唤醒 | `crates/cc-moss/src/cmd/slack.rs:12594,12644` | ❌ P0 断点 | 批准后入队高优 `KIND_STEP_UP_RESUME`（带 `req_id`/`action_summary`/原 `turn_id`/`origin_*`，对已批准 `action_digest` 免 Taint）消除竞态丢单（`T8.10`） |
| 12 | `download_inbound_attachments` / `files.rs` | `crates/cc-moss/src/cmd/slack.rs:9234,9279` · `crates/moss-core/src/slack/files.rs:51,744` | ⚠️ 需解析增强 | 识别 `quip`/`application/vnd.slack-docs` 转干净 Markdown、经 `ContextCache` 还原 `@U...`、存 `<file_id>-<clean-title>.md` 并改用摘要或受控 handoff dropbox（`T8.10`） |
| 13 | `outdated_summary_fingerprint` | `crates/cc-moss/src/cmd/proactive.rs:1787,1850-1865` | ⚠️ 子集误重发 | 改为持久化已通知 `(slot_id, version)` 集合，子集缩减不重发（`T8.10`） |
| 14 | `moss_talk` 超时兜底文案 | `crates/cc-moss/src/cmd/moss_talk.rs:414` | ⚠️ 硬编码/60s 截断 | 活跃工具执行自动续期；兜底读取人格名并去掉「去终端看」（`T8.10`） |
| 15 | `clear_active_target` / `progress.rs` | `crates/cc-moss/src/cmd/moss_talk.rs:1018,1086` · `crates/cc-moss/src/cmd/progress.rs:387` | ⚠️ 超时串线 | 回合结束/超时强制清 `active-slack-target.json`，`progress --say` 校验 `msg_id`（`T8.10`） |
