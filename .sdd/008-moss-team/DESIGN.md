# 008 · `moss-team` 组织架构与协作拓扑设计文档

> 状态：已拍板，执行中（2026-12-11）
> 目标版本：`0.4.1-dev.10`（合并 `moss-kube` 组织树、双引擎 Prompt 注入、Slack 群组保密防线与 Web 控制台「团队」画布）

## 1. 背景与目标

在 `cc-moss` 开启主人模式（Host Mode / `moss-kube`）并接入 Slack 后，本机所有编码会话（Claude Code / Antigravity）与 Slack 同事/群组共同构成一个数字人团队。现网痛点：
1. 本机会话之间默认彼此孤立，缺少统一的层级归属（谁派的活、上级是谁、平级协作者是谁、下级是谁）。
2. 新建会话缺少组织定位注入，历史/外部会话（游离会话）缺乏无重启收编机制。
3. Slack 私信与群组需要硬边界：非 Owner 禁止私信直连 Moss；群组内沟通需严格保密、防套话。
4. Web 控制台原「通讯」页只有扁平的通讯录和群组列表，缺乏直观的组织架构拓扑画布。

## 2. 已拍板核心决策

| 决策项 | 定案 |
| --- | --- |
| 模块命名 | **`moss-team`**（与 `moss-kube` / `moss-guard` / `moss-doctor` 保持开源主仓命名一致；CLI 为 `cc-moss team ...`） |
| 历史/游离会话收编 | `cc-moss new` 新建会话自动入编；已有/游离会话展示在画布「游离待收编」区并支持一键收编（另提供 `team.auto_enroll` 配置开关，默认 `false`） |
| 非 Owner Slack 私信 | **礼貌固定话术婉拒并引导去群组沟通**（带每用户冷却防刷，永不进入 OwnerMain 或生成私信 worker，零内部信息泄露） |
| 拓扑画布技术栈 | **`@xyflow/react` v12 + `@dagrejs/dagre`**（原生 React 19 + Tailwind v4、MIT 开源、60fps 平移缩放 + MiniMap + 自定义卡片节点） |

## 3. 数据模型（`registry.db` 原地平滑扩展，保持 `SCHEMA_VERSION = 2`）

```sql
CREATE TABLE IF NOT EXISTS team_members (
    slot_id       TEXT PRIMARY KEY,
    parent_slot_id TEXT,                 -- NULL 或 "moss" 表示直属 moss-kube，或指向上级 session 的 slot_id
    org_role      TEXT,                  -- 角色定位（如 leader / worker / watchdog / reviewer 或自定义短标签）
    team_group    TEXT,                  -- 所属小组/项目（默认工作区目录名）
    enrolled      INTEGER NOT NULL DEFAULT 1, -- 1 = managed（已入编）, 0 = unmanaged（游离）
    org_rev       INTEGER NOT NULL DEFAULT 1, -- 组织关系/定位每次变更自增
    injected_rev  INTEGER NOT NULL DEFAULT 0, -- 已成功注入到会话上下文的 rev
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS team_links (
    from_slot_id  TEXT NOT NULL,
    to_slot_id    TEXT NOT NULL,
    kind          TEXT NOT NULL DEFAULT 'peer', -- peer | collaborates_with
    note          TEXT,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (from_slot_id, to_slot_id, kind)
);
```

关键不变量：
- `team_set_parent` 必须做**环路检测**（禁止自己指向自己或形成 `A → B → A` 环）。
- 仅在 `cc-moss` 写操作时更新 `team_members`/`team_links`，读取走 `Registry::open_read_only` 安全无锁。
- 拓扑树层级：
  - **L0**：Slack Owner（真人老板）
  - **L1**：`moss-kube`（本机主人模式数字人）
  - **L1.5 旁路**：Slack 群组与同事（区分 `human` 与 `agent`，全部通过群组协作，私信锁定）
  - **L2+**：已入编本地 Session 树（含多级子会话），以及「游离待收编」区

## 4. 双引擎 System Prompt / 组织上下文注入

- **新建会话（`cc-moss new`）**：
  - 新增可选参数：`--parent <slot|moss>`、`--role <role>`、`--group <group>`、`--peer <slot>`。
  - 自动探测调用者会话（`CC_MOSS_SLOT_ID` / `TMUX_PANE`）；若由某会话发起，自动挂到该会话名下成为下级，否则在主人模式下自动直属 `moss-kube`。
  - 启动环境注入 `CC_MOSS_TEAM_PARENT` / `CC_MOSS_TEAM_ROLE` / `CC_MOSS_TEAM_GROUP` / `CC_MOSS_TEAM_ENROLLED=1`。
- **Hook 精准单次注入（支持新建 + 历史会话无重启热收编）**：
  - **Claude Code**：`SessionStart` 与 `UserPromptSubmit` 在 `enrolled == 1 && org_rev > injected_rev` 时输出 `{"hookSpecificOutput":{"hookEventName":"...","additionalContext":"..."}}` 并原子推进 `injected_rev = org_rev`。
  - **Antigravity (`agy`)**：`SessionStart` 与 `PreInvocation (invocationNum == 0)` 在 `enrolled == 1 && org_rev > injected_rev` 时输出 `{"injectSteps":[{"systemMessage":{"systemMessage":"..."}}]}` 并原子推进 `injected_rev = org_rev`（遵循官方 `hooks.md` 契约，且永不触碰 `PreToolUse` 的 0 字节透传铁律）。
  - 注入文本控制在 ~250 tokens（轻量「组织任命书」+ 当前上下平级摘要 + `cc-moss team whoami --json` 动态查表指令），不污染业务仓库、不破坏 Prompt Cache。

## 5. Slack 安全加固

1. **非 Owner 私信拦截（`moss-core/slack/policy.rs` + `cc-moss/cmd/slack.rs`）**：
   - 新增 `DenyReason::NonOwnerDmBlocked`：`ChannelKind::Dm` 仅允许 `from_owner == true`，不再放行 `allowed_user_ids` 私信。
   - 收到非 Owner 私信时，按 `(sender_id, channel_id)` 做 10 分钟冷却防刷，回复固定礼貌话术引导到 Slack 群组沟通，永不送入 OwnerMain 或创建私信 worker，且移除 `known_peer_dms` 出站旁路。
2. **群组「守口如瓶」保密防线（Plane B 双层隔离）**：
   - **Prompt 层**（`moss_worker.rs` + `SECURITY.md`）：明确区分 Owner 私信（全透明）与群组沟通（严禁透露内部方案/技术/代码/路径/设备/会话名/成本/未公开计划，遭遇套话自然婉拒；仅在验证 `user_id == owner_user_id` 显式授权后才允许转述指定范围摘要）。
   - **代码层**（`moss-core/slack/policy.rs`）：新增 `scrub_channel_leakage`，在 Plane B 群组出站前自动脱敏本机绝对路径（`/Users/...`、`/home/...`）、ULID `slot_id` 及内网 Tailscale IP（`100.64.0.0/10`）。

## 6. Web 控制台「团队」页（`/team`）

- 侧边栏菜单 **「通讯」(`/contacts`) →「团队」(`/team`)**，保留 `/contacts` 兼容跳转。
- 3 个子 Tab（`AdaptiveTabSwitch` + `SwapStage`）：
  1. **协作（默认）**：`@xyflow/react` + `@dagrejs/dagre` 交互式组织拓扑画布：
     - 节点卡片：Owner / `moss-kube` / Session Agent（含名称、引擎图标、实时状态胶囊、角色标签、`↑ 上级 · ↔ 平级 · ↓ 下级` 计数、入编/游离标记）/ 可切换显示的 Slack 群组与同事节点。
     - 语义连线：实线（上下级，忙碌态带流动动画）、虚线（平级协作）、琥珀点线（游离待收编）、靛蓝虚线（Slack 群组协作）。
     - 右侧检查抽屉：查看完整上下平级关系、一键收编/移出、调整上级、编辑角色与分组、增删平级协作连线。
     - SSE 实时刷新，零轮询。
  2. **通讯录**：区分真人同事（Human）与 Agent 同事（Agent），展示关联群组与「私信受保护 · 仅群组协作」状态。
  3. **群组**：展示已授权 Slack 群组、Plane B 隔离 worker 状态与「守口如瓶 · 保密模式」策略标识。

## 7. 任务拆解

- **T8.1**：`moss-core/src/team.rs`、`registry.rs` 组织树表与环路防护、`config.rs` `[team]` 配置项 + 完整单测。
- **T8.2**：`cc-moss/src/cmd/team.rs` CLI、`new.rs` 自动归属与传参、`hook.rs` Claude/AGY 双引擎组织 Prompt 注入 + 集成测试。
- **T8.3**：Slack 非 Owner 私信礼貌婉拒门禁 + Plane B 群组「守口如瓶」Prompt 与出站脱敏清洗 + 安全测试。
- **T8.4**：Web 控制台 `/api/v1/team/*` API + 前端「团队」页（协作拓扑画布 / 通讯录 / 群组）+ 类型检查、lint、生产构建与全量验证。
- **T8.5（Slack 分层历史 · L1 增强）**：
  - `moss-core/src/slack/api.rs` 新增 `conversations_history(bot_token, channel_id, limit, oldest, latest)`（支持 `conversations.history` 游标与时间窗）。
  - `moss-core/src/slack/context.rs` 升级线程回填为**头尾锚定**（必保首帖 `root message` 1 条 + 最近 8 条、窗口放宽至 24h、中间超长标注「已省略 K 条」，保留去重与总字符预算封顶 ≤ 3,500 字）。
  - 群主时间线顶层被 `@Moss` 且近期未回填时，自动做 L1 浅窗回填（`limit=12, oldest=2h`，过滤系统噪音/表情后保留最近 6–8 条、≤ 2,500 字、绝不翻页、全量 `redact_text` + `untrusted` 包装）。
- **T8.6（Slack 分层历史 · L2 频道锁死深查 CLI）**：
  - 新增只读子命令 `cc-moss slack history [--channel <cid>] [--thread <ts>] [--since <dur>] [--before <ts>] [--limit <1..=30>] [--query <kw>] [--json]`。
  - **频道硬锁**：Plane B 群组 worker（`CC_MOSS_WORKER_CHANNEL`）只能查询自身绑定频道，传其他 `channel_id` 直接 fail-closed 拒绝；`moss-guard` 放行 Plane B 只读调用自身频道历史，禁止越权跨群/读 Owner 私信。
  - 硬上限：单次 ≤ 30 条、总输出 ≤ 8,000 字符、附件仅吐元信息（名/类型/大小）、强制 `redact_text` + `wrap_untrusted_content` 包装，并在 Plane B 指令中引导长讨论结束后将公共结论记入本群 `memory/` 供 L0 复命。
  - 补齐 `api.rs` / `context.rs` / `guard.rs` / `slack.rs` 单元测试与集成测试。

---

# Round 2 · 舰队进化与可靠通信底座（`0.4.1-dev.43` → `dev.45`）

> **状态**：设计评审中（待 Owner 在 [playground.html](playground.html#decisions) 拍板 D1–D6 后分波施工）
> **前置基线**：Round 1 (`T8.1`–`T8.6`) 已全量上线；Wave 1 (`0.4.1-dev.43`) 全量 P0 安全/稳定性/Slack/macOS/Web 修复与线上 6 项高频 Bug 修复已进入 `Review` 收口。
> **开源仓脱敏铁律**：本文件随公共仓库发布，全篇零 PII、零真实主机名/人名/私仓名/频道 ID，统一使用 `host-a` / `bot-a` / `leader-a` / `worker-a` / `C0TEAM001` / `D0OWNER01` 占位。

## 8. 行业标杆对标与取舍

| 参照系统 | 核心借鉴机制 | 落到 `cc-moss` 的工程设计 |
|---|---|---|
| **Anthropic Agent Teams** | ① Mailbox 邮箱解耦替代盲敲终端；② 上级直接 Interrupt / Steer 改派；③ `TeammateIdle` / `TaskCompleted` 生命周期 Hook 驱动协作。 | Per-Slot 持久化收件箱 + `SlotCourier`、祖先专属 `cc-moss interrupt`、7 类下级异常与 `ContextPressure` Hook 路由至 `parent_slot_id`。 |
| **OpenClaw** | ① `queue` / `steer` / `interrupt` 三级投递语义分离；② 组织 Allowlist 与深度边界防越权；③ Cron + Heartbeat + Memory 三层常驻引擎。 | 基于 `team_members` / `team_links` 的严格上下级权限校验（平级/下级严禁越权打断）；Cron 扩展支持 Session 目标与一次性定时器。 |
| **Hermes Agent** | ① 从真实纠偏/报错闭环提炼 `agentskills.io` Markdown 技能并渐进加载；② 分层记忆防失忆与上下文膨胀。 | 升级 `%learn` 支持回溯上下文自动提炼，沉淀进受治理的三层技能/人格体系（`USER.md` / `skill-overrides/` / `skills-user/`）。 |
| **AGY 内置 `/learn`** | 审视当前会话纠偏与排障过程，自动沉淀持久化规则。 | 不直接透传（仅限单端且绕开 `guard.rs` 写散落目录）；升级 `cc-moss` 的 **`%learn`** 在 Claude & AGY 双端统一提供上下文自动复盘 + 1-Tap Diff 审批 + **`cc-moss` 本体自升级工单桥接**。 |

## 9. 四大支柱架构设计

核心原则：只建**一套共享的持久化投递与控制管道（Per-Slot Inbox + `SlotCourier` + `Interrupt` 原语）**，同时承接「上下级可靠 `send`/打断」「7 类下级异常与 50% 上下文 Hook 上报」「Daemon 持久化 Cron 定时唤醒」三条链路。

### 9.1 支柱一：Slack 体验 + 三层技能治理 + 升级版 `%learn`

#### 三层技能与规范治理
| 层级 | 文件位置 | 写入权限 | 升级 / 发版行为 | 优先级 |
|---|---|---|---|---|
| **L0 · 内置只读底座** | `.agents/skills/moss-*/SKILL.md`<br>`.claude/skills/moss-*/SKILL.md` | 仅 `cc-moss` 二进制（`guard.rs` 硬拦截） | 随发版启动自动对账覆盖，保障全网安全红线与 CLI 契约一致 | 基线 |
| **L1 · 内置技能热叠加层** | `<moss_home>/skill-overrides/<builtin>.md` | 仅 Owner：① 终端高权限 CLI `cc-moss moss skill override <name> --from <file>`（`refuse_any_agent_role`）；② Slack `%learn` 1-Tap 卡片审批由 Daemon 原子写入 | 秒级热生效；写入前自动存 `.snapshots/`；**发版绝不覆盖**；支持一键 `reset` | 覆盖 L0 同项 |
| **L2 · 个人人格 & 自进化技能** | `USER.md` / `SOUL.md` / `IDENTITY.md`<br>`skills-user/<name>/SKILL.md` | Moss 写草稿到 `drafts/` → 提案 → **Owner 1-Tap 审批**由 Daemon 写入 | 秒级热生效；自动 `.snapshots/` 快照；**发版绝不覆盖** | 最高 |

- **新增第 7 个内置技能 `moss-slack-chat`**：落盘 `crates/cc-moss/templates/moss/skills/moss-slack-chat/SKILL.md`（纳入 `cmd/moss.rs`、`BOOTSTRAP.md.tmpl`、启动自动对账、`api_audit_skills.rs` 及单测），明确叠加层优先、结论先行、禁止管道黑话与 26 位 ULID、简短确认优先 `moss react`、禁止 GFM 表格与贴标点粗体、群聊三角色边界与 `%learn`/`%skills-upgrade`/`%runtime-upgrade` 引导。
- **Web 控制台 Skills 页**：内置技能存在叠加层时显示「已覆写」标签、可预览叠加内容并支持一键「恢复默认」。

#### 升级版 `%learn`（双端统一复盘 + 1-Tap 卡片 + `cc-moss` 自升级桥接）
- 唯一触发入口：仅由 Owner 在 Slack 发送 **`%learn [可选描述]`**（支持裸发 `%learn`，自动回溯最近 5–10 轮对话与纠偏/报错提炼教训，Claude & AGY 双端统一）。
- 提案统一存 `<state>/daemon/evolve-proposals/<ulid>.json`（含 `content_sha256`、`unified_diff` 与字符预算），按 4 类智能分流推送 1-Tap Slack 卡片：
  1. **沟通偏好 / 人设** → `USER.md` / `SOUL.md`（`应用生效` / `仅记入记忆` / `放弃`）
  2. **内置技能微调** → `skill-overrides/<builtin>.md`（秒级热生效，发版不覆盖）
  3. **可复用工作流** → `skills-user/<name>/SKILL.md`（复用既有 Skill Diff 审批卡片）
  4. **诊断为 `cc-moss` 本体代码缺口（产品自升级桥接）** → 存入 `<moss_home>/upgrade-ideas/<ulid>.md`，卡片提供 **`记入升级清单`** / **`热叠加先止血 + 派给指定开发会话`**（经支柱二可靠投递，绝不自动乱派） / **`忽略`**。
- 补齐 Owner 回滚命令：`cc-moss moss profile rollback <user|soul|identity>`、`cc-moss moss skill override reset <builtin>`。

#### Slack 投递体验与审批闭环 9 项硬修复
1. **子会话回执自动回流 Owner Slack DM**：`act.rs` 自动从 `active-slack-target.json` 继承 `origin_channel`/`origin_thread`；新增 `KIND_CALLBACK` + `route_owner_dm: true`；若本回合已发过 `progress --say` 自动去重。
2. **DM 错位自动引用（Auto-Quote）**：维护 `latest_dm_inbound_ts`；顶层 DM 回复发出前若 `source_ts < latest_dm_inbound_ts`，自动 `build_quote_prefix` 引用原消息。
3. **`NO_REPLY` 三层彻底清洗**：`markers::parse`、`is_no_reply`、`is_heartbeat_ok_or_silent` 统一清洗（含反引号/标点变体）为 `text=""` + `silent=true`。
4. **CJK 粗体边界规范化**：`format.rs` 新增代码块/URL 安全的 `normalize_cjk_bold`，修复 `**中文（括号）**：` 在 CommonMark 与 legacy `mrkdwn` 下的解析破损。
5. **Step-Up 批准后自动续跑唤醒（P0 流程闭环）**：修复 Owner 在数秒内批准 Step-Up 卡片后（尤其在被拦回合尚未退出、`turn_taint` 仍命中同一 `turn_id` 竞态窗口下）被拦 `moss act` 静默丢失的问题；`handle_step_up_interaction` 批准后由 Daemon 稳定入队高优系统续跑回合（`KIND_STEP_UP_RESUME`，对已批准 `action_digest` 免 Taint），完整携带 `req_id`、`action_summary`、原 `turn_id` 与 `origin_channel`/`origin_thread_ts`，确保 Moss 立即续跑完成并回执。
6. **Slack Canvas / Huddle AI 笔记入站解析与受控转交**：识别 `filetype=quip` / `mimetype=application/vnd.slack-docs` 及 Canvas HTML，提取干净 Markdown 并通过 `ContextCache` 将 `<control><a>@U...</a></control>` 解析为真实显示名，按可读文件名 `<file_id>-<clean-title>.md` 落盘（杜绝 `<file_id>-attachment.bin`）；向下级会话转交入站文档时，传递结构化摘要或暂存至受控 handoff dropbox，严禁直接暴露 Moss 私有 `moss/media-inbox/` 路径。
7. **旧版会话提醒子集缩减防重发**：`runtime-update-notified.json` 改存「已提醒 `(slot_id, binary_version)` 集合」而非完整拼接字符串；仅当出现新的未提醒旧版会话或满 24h 才再次提醒，纯子集减少（如重启 2/3 后仅剩 1 个在忙会话）绝不重复刷屏。
8. **长工具回合超时续期 + 人格名兜底文案**：`moss_talk.rs` 检测到回合仍在活跃执行 `act restart` 等长耗时工具时不 60s 拦腰硬截断（自动续期）；若确需超时兜底，动态读取当前人格名（杜绝硬编码 `"Moss"`）且取消「去终端看」文案，改为「仍在后台处理中，完成后同步你」。
9. **`active-slack-target.json` 强制清理防跨线程串线**：回合结束或超时立即清空 `active-slack-target.json`，且 `progress --say` 校验 `msg_id` 匹配当前活跃回合才允许复用 `thread_ts`，杜绝把后续日报/新任务串线发进不相关的旧线程。

### 9.2 支柱二：Per-Slot 持久化消息总线 + 上级打断控制

#### Per-Slot 持久化收件箱 + 统一 `SlotCourier`
- **存储路径**：`<state>/inboxes/<slot_id>/<ulid>.json`（`0o600`、`O_NOFOLLOW`、`flock` 原子写；单槽上限 50 条，默认 24h TTL）。
- **投递信封**：自动携带来源身份与组织关系（`superior` / `peer` / `subordinate` / `owner`）：
  ```text
  [cc-moss msg #8A2F · from leader-a (superior) · 11:24]
  <消息正文>
  ```
- **投递前 4 道门禁（同槽严格串行）**：
  1. `status == Running`（`Interrupted` 留队待恢复；`Closed`/`Archived` 立即返回 `target_closed`）；
  2. 无活跃 Ask/Permission 弹窗（`slot.attention.is_none()`，绝不误敲 `Enter` 确认弹窗）；
  3. 非 `busy` / 不在活跃输出 turn 中；
  4. 输入框干净（检测到人类正在输入则退让等待，绝不暴力 `C-u` 清人输入；仅无人值守 Moss 托管面板保留 `C-u` 清理）。
- **投递确认与 CLI**：`paste-buffer` + 屏幕回读校验 + 指数退避重试（2s → 5s → 15s，最多 5 次）；`cc-moss send <target> -- <msg>` 默认走可靠入队（支持 `--priority urgent|normal`、`--wait-delivered [TIMEOUT]`、`--json`，保留 `--raw-immediate` 应急）；`cc-moss send moss` 强制走收件箱；新增 `cc-moss msg status <msg_id> --json` 与 `cc-moss inbox list [<slot>] --json`。
- **安全洞硬修（`moss say` `FROM_YOU` 伪造封堵）**：子会话调 `cc-moss moss say`（`cmd/moss.rs:2209`）严禁写 `user-say.txt`、严禁伪造 `from: "you"`，统一改标 `from: session:<name>` + `KIND_CALLBACK`；`FROM_YOU` 仅允许真 Owner 终端直写。

#### 上级打断运行中下级（`cc-moss interrupt` / `send --interrupt`）与 `compact` 看门狗
- **严格祖先权限红线**：仅允许 **Owner 终端**、**Moss（Host 或经审批）**、或 **目标在 `team_members` 中的直属/跨级祖先（Superior）** 调用；平级/下级/非直系分支调用一律 `forbidden`。
- **安全中断状态机**（复用 `moss_talk.rs:983-1010` & `moss_worker.rs:1275-1304` 已验证的 `Escape` 机制）：
  1. 暂停目标槽收件箱低优普通消息；
  2. 发送 `Escape` 中止当前模型生成/工具循环（1.5s 仍 `busy` 补发第 2 次；仅显式 `--abort-shell` 补发单次 `C-c`，绝不杀 Agent 主进程）；
  3. 有界等待（默认 8s）至目标回落 `idle` 且输入框可用；
  4. 若带 `--then <new_directive>`，以最高优先级信封 `[cc-moss INTERRUPT from <superior>]` 注入新指令并做回读确认；
  5. 返回 `{ interrupted, aborted_ms, delivered_msg_id }`（超时明确返回 `still_busy_after_timeout`）。
- **`cc-moss compact <child> [--focus "<重点>"]`**：受同一祖先权限门禁保护，经 `SlotCourier` 触发 `/compact` 并启动 **90 秒 Compact 卡死看门狗**，超时立刻报上级 `CompactHung` 以便直接转 `team handoff`。

### 9.3 支柱三：7 类下级异常 & 50%/70%/85% `ContextPressure` Hook 路由器

Daemon 统一监听 `hook.rs`、`ask_hook.rs`、Transcript 增量解析与 `PatrolEngine`，查 `team_members.parent_slot_id` 经支柱二向直属上级入队结构化事件：

| # | 事件类型 | 双端检测源（Claude + AGY） | 冷却 / 去重 | 上级标准处置 |
|---|---|---|---|---|
| 1 | `NeedsYou` | `ask_hook` / `slots.attention` | 按 `ask_id` 去重（每弹窗 1 次） | `inspect` → 代指示或升级 Owner |
| 2 | `SessionEnd` / `Interrupted` | `hook.rs` + PID 活检 | 按 `slot_id + ended_at` 去重 | `restore` 恢复或 `team handoff` |
| 3 | `Stuck`（忙碌 >5m 无新输出） | `PatrolEngine::eval_stuck` | 15m 冷却（上级卡/离线自动越级） | `inspect` → `interrupt` 或 `restart` |
| 4 | `ApiOrAuthError` | Transcript 错误解析（`transcript.rs:885` + AGY 日志） | 同类错误 10m 冷却 | 暂停派活 / 切换模型 / 报 Owner |
| 5 | `ToolDeniedLoop`（2m 内 ≥3 次拒） | `PostToolUseFailure` / `guard` 审计 | 10m 冷却 | `interrupt` 纠偏或调整授权 |
| 6 | **`ContextPressure`（50/70/85%）** | Claude JSONL 最新 assistant `usage` / AGY token 元数据 → 写 `Slot.context_usage`（同步拓扑卡片） | 每档阈值仅 1 次，`compact`/`handoff` 后清零 | **上级按任务完整性决策（绝不盲目自动 compact）**：收尾中继续 / 里程碑处 `compact --focus` / 跨大阶段或脏上下文直接 `team handoff` |
| 7 | `Stop`（实质工作完成） | `Stop` Hook（仅限「有上级活跃派单 **或** 单轮忙碌 ≥30s」） | 10s 防抖合并 + 单会话静音开关 | 验收成果 / 派发下一步 |

- **越级兜底**：`NeedsYou` / `SessionEnd` / `Stuck` / `ContextPressure(85%)` 发出后若直属上级自身处于 `Interrupted` / `Stuck` 超过 5 分钟，自动越级上报给更上一级直至 Moss / Owner。

### 9.4 支柱四：统一舰队 Cron & 一次性定时器

- 扩展 `<moss_home>/cron/jobs.json`（完全向后兼容旧 5 字段配置），替代重启即丢且阻塞 runtime 升级的会话内存 cron：
  - `trigger`：`Recurring { schedule }`（5 字段 POSIX）或 `Once { run_at_ms }`（`--after 15m` / `--at "HH:MM"`，触发后自动完结并在 24h 后清理）。
  - `target`：`Slack { channel_id }` 或 `Session { slot_id }`（经支柱二 `SlotCourier` 投递唤醒 Moss 或任意 Leader）。
  - `mode`：`Agent { prompt }` 或 `NoAgent { command }`（`NoAgent` 严守红线，**仅 Owner 终端/Web 控制台可建**）。
- 受控自建：`cc-moss moss cron propose --name ... --schedule/--after ... --target moss|<slot> --prompt "..."` → 存 `<state>/daemon/cron-proposals/` → 推 1-Tap Slack 审批卡片（展示规则、未来 3 次触发时间、目标与正文）。
- Web 控制台巡检/定时页补全 **新建 / 编辑 / 立即试跑 / 暂停 / 删除** CRUD。

## 10. 数据模型、文件布局与 Non-Goals

### 10.1 Schema 与文件布局变更
- **`registry.db`（原地平滑扩展，保持 `SCHEMA_VERSION = 2`）**：`slots` 表新增 `context_usage_json TEXT`（列不存在时启动自动 `ALTER TABLE slots ADD COLUMN`，零破坏、可向前回退）。
  ```json
  { "used_tokens": 108400, "window_tokens": 200000, "pct": 54, "tier_notified": 50, "updated_at_ms": 1765768800000 }
  ```
- **持久化文件目录（全部 `0o600`、`O_NOFOLLOW`、`flock` 原子写）**：
  - `<state>/inboxes/<slot_id>/<ulid>.json` — Per-Slot 持久化消息信封（单槽上限 50 条，24h TTL）
  - `<state>/daemon/evolve-proposals/<ulid>.json` — `%learn` 4 类进化提案（含 `content_sha256` & Unified Diff）
  - `<state>/daemon/cron-proposals/<ulid>.json` — `moss cron propose` 待审提案
  - `<moss_home>/skill-overrides/<builtin>.md` — L1 内置技能热叠加层（发版绝不覆盖）
  - `<moss_home>/upgrade-ideas/<ulid>.md` — `%learn` 诊断出的 `cc-moss` 自升级工单池
  - `<moss_home>/cron/jobs.json` — 新增可选 `trigger` / `target` 字段（缺失时默认 `Recurring` + `Slack`，100% 兼容旧版）

### 10.2 迁移与回滚路径
- 升级零停机：二进制更新后 Daemon 自动创建新目录与可选列；旧版 `jobs.json` 无损解析。
- 任意能力可独立回滚：`cc-moss moss skill override reset <builtin>` 清 L1 叠加；`cc-moss moss profile rollback` 回退 `.snapshots/`；`cc-moss send --raw-immediate` 保留紧急直发逃生舱。

### 10.3 明确不做（Non-Goals）
- **不直接透传 AGY 内置 `/learn`**：避免单端分裂与绕过 `guard.rs` 写入非受控规则目录。
- **不做 50%/70%/85% 盲目自动 `/compact`**：上下级按任务完整性决定继续、`compact` 还是 `handoff`，避免任务做到 95% 被腰斩丢失关键上下文。
- **不开放平级/下级 `interrupt` 权限**：严防同级 Agent 互相打断形成死锁或权限反转。
- **不允许 Agent 创建或修改 `NoAgent` shell cron**：保持既有零信任边界，所有 shell 定时任务仍仅限 Owner 终端或控制台。
- **不引入外部消息中间件（Redis/NATS/Broker 进程）**：继续坚持单二进制 + 本地文件/SQLite 零外部依赖原则。

## 11. 待 Owner 拍板项（D1–D6）

> 完整交互比选与一键导出决策结论见 [playground.html#decisions](playground.html#decisions)。

| 编号 | 决策项 | 推荐默认（Option A） | 备选方案（Option B） |
|---|---|---|---|
| **D1** | 已入编本地子会话回调 Taint 边界 | 外部全量 Taint；本机 `enrolled=true` 子会话回调豁免只读 `inspect`/`find` 与内部 `send`，破坏性/外发/改配置仍 Step-Up | 保持现状：子会话自由文本回调连只读 `inspect` 与内部 `send` 也需 Step-Up |
| **D2** | Moss 一次性延迟复查（`Once --after 5m..24h`）审批策略 | 周期 Cron 一律 1-Tap；一次性 `Agent` 复查（≤5 个、仅限自己/直属下级）Host 模式自动放行 + 审计日志，Steward 模式 1-Tap | 无论周期还是一次性，一律走 Slack 1-Tap 审批 |
| **D3** | 下级 `Stop` 上报非 Moss Leader 防刷屏 | 前 6 类异常全开；`Stop` 仅在「有上级活跃派单 **或** 单轮忙碌 ≥30s」+ 10s 防抖上报，支持单会话静音 | 仅开前 6 类异常与 `ContextPressure`，`Stop` 完全不自动报 |
| **D4** | `%learn` 诊断 `cc-moss` 代码缺口自升级桥接 | 1-Tap 卡片提供「记入升级清单」+「热叠加先止血 + 派给绑定开发会话」（绝不自动乱派）+「忽略」 | `%learn` 仅管理本机人格/技能/热叠加层，不派发源码升级工单 |
| **D5** | `ContextPressure` 预警档位与默认行为 | **50% / 70% / 85%** 分级报上级，由上级结合任务进度决定继续 / `compact` / `handoff`，绝不盲目自动 compact | **60% / 80%** 报上级，90% 自动强制执行 `/compact` |
| **D6** | 施工与发版节奏 | 先发 Wave 1 (`dev.43`) 止血，再依次交付 Wave 2 (`dev.44`) 与 Wave 3 (`dev.45`) | 暂不单独发 Wave 1，连做完 Wave 2 + Wave 3 后统一签名发一版 |


