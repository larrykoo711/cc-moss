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

