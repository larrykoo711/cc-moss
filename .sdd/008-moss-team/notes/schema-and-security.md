# 数据模型、原子文件布局、迁移与安全不变量

> 返回决策台：[../playground.html#docs](../playground.html#docs) · 权威规格：[../DESIGN.md](../DESIGN.md)
> 核心原则：**单二进制 + 本地 SQLite / 原子文件**，零外部消息中间件。

## 1. SQLite `registry.db` Schema（保持 `SCHEMA_VERSION = 2` 原地扩展）

### 1.1 已有组织树表（Round 1 已上线）
```sql
CREATE TABLE IF NOT EXISTS team_members (
    slot_id        TEXT PRIMARY KEY,
    parent_slot_id TEXT,                      -- NULL 或 "moss" 表示直属 moss-kube，或指向上级 slot_id
    org_role       TEXT,                      -- leader / worker / watchdog / reviewer 等
    team_group     TEXT,                      -- 所属小组/项目（默认工作区目录名）
    enrolled       INTEGER NOT NULL DEFAULT 1,-- 1 = managed（已入编）, 0 = unmanaged（游离）
    org_rev        INTEGER NOT NULL DEFAULT 1,-- 组织关系变更自增版本号
    injected_rev   INTEGER NOT NULL DEFAULT 0,-- 已注入到会话上下文的版本号
    updated_at_ms  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS team_links (
    from_slot_id   TEXT NOT NULL,
    to_slot_id     TEXT NOT NULL,
    kind           TEXT NOT NULL DEFAULT 'peer', -- peer | collaborates_with
    note           TEXT,
    created_at_ms  INTEGER NOT NULL,
    PRIMARY KEY (from_slot_id, to_slot_id, kind)
);
```

### 1.2 Round 2 增量列（零破坏原地兼容）
`slots` 表新增可选列 `context_usage_json TEXT`（Daemon 启动时检测到列缺失自动 `ALTER TABLE slots ADD COLUMN context_usage_json TEXT`，可向前回退）：

```json
{
  "used_tokens": 108400,
  "window_tokens": 200000,
  "pct": 54,
  "tier_notified": 50,
  "updated_at_ms": 1765768800000
}
```

- 采集源：Claude JSONL 最新 assistant `usage` / Antigravity token 元数据。
- 阈值规则：`50%` / `70%` / `85%` 每档仅触发 1 次通知，`compact` 或 `handoff` 后自动清零 `tier_notified`。
- 前端同步：经 `/api/v1/team/*` 与 SSE 实时渲染到 Web 拓扑画布节点卡片。

---

## 2. 6 类原子持久化文件布局

全部目录与文件严格遵循 **`0o600` 权限 + `O_NOFOLLOW` 防符号链接穿越 + `flock` 并发锁 + 临时文件 `fsync` 原子重命名**：

| # | 路径 | 用途 | 写入主体与上限策略 |
|---|---|---|---|
| 1 | `<state>/inboxes/<slot_id>/<ulid>.json` | Per-Slot 持久化消息信封（服务 `send` / Hook / Cron / 派单） | Daemon / CLI 原子入队；单槽上限 **50 条**，默认 **24h TTL**，消费后归档/清理 |
| 2 | `<state>/daemon/evolve-proposals/<ulid>.json` | `%learn` 4 类进化提案（含 `content_sha256`、Unified Diff、字符预算） | 仅 Daemon 写入与消费；Owner 1-Tap 审批前强制复验 `content_sha256` |
| 3 | `<state>/daemon/cron-proposals/<ulid>.json` | `cc-moss moss cron propose` 待审定时提案 | 仅 Daemon 写入；Owner 1-Tap 批准后原子合入 `cron/jobs.json` |
| 4 | `<moss_home>/skill-overrides/<builtin>.md` | L1 内置技能热叠加层（覆盖 L0 同项、秒级生效） | 仅 Owner CLI（`refuse_any_agent_role`）或 1-Tap Daemon 写；`guard.rs` 硬拦截 Agent 写；**发版绝不覆盖** |
| 5 | `<moss_home>/upgrade-ideas/<ulid>.md` | `%learn` 诊断出的 `cc-moss` 本体代码缺口工单池 | 仅 Daemon 写入；Web 控制台可见，仅经 Owner 确认后可选派发绑定开发会话 |
| 6 | `<moss_home>/cron/jobs.json` | 统一舰队 Cron（`Recurring`/`Once` × `Slack`/`Session` × `Agent`/`NoAgent`） | `trigger`/`target` 缺省自动回落旧版 `Recurring + Slack`，**100% 向后兼容**；`Once` 触发后 24h 自动清理 |

### 扩展后 `cron/jobs.json` 兼容示例
```json
{
  "id": "job-ci-check",
  "name": "延迟复查 CI 回归",
  "trigger": { "kind": "once", "run_at_ms": 1765772400000 },
  "target":  { "kind": "session", "slot_id": "01JEXAMPLE0000000000000001" },
  "mode":    { "kind": "agent", "prompt": "复查 main 最新构建并汇总根因" }
}
```

### Per-Slot 消息信封投递格式
```text
[cc-moss msg #8A2F · from leader-a (superior) · 11:24]
先暂停当前重构，切回修复 CI 回归后再继续。
```

---

## 3. 迁移与回滚路径

- **零停机平滑升级**：
  1. 新二进制启动后自动检测并补建 `slots.context_usage_json` 与新目录；
  2. 旧版 5 字段 `cron/jobs.json` 无损解析为 `Recurring + Slack`；
  3. 已有 `team_members`/`team_links` 零迁移成本直接驱动权限与 Hook 路由。
- **单点独立回滚**：
  - L1 叠加层异常：`cc-moss moss skill override reset <builtin>` 一键恢复 L0 默认；
  - L2 人格文件回退：`cc-moss moss profile rollback <user|soul|identity>` 从 `.snapshots/` 秒级恢复；
  - 总线应急逃生舱：`cc-moss send --raw-immediate` 保留直发逃生能力；
  - Hook 防噪退避：单会话静音开关 + 按事件类型冷却窗口。

---

## 4. 安全不变量与明确不做（Non-Goals）

### 安全不变量（不可妥协）
1. **`FROM_YOU` 与 `user-say.txt` 零伪造**：严格仅限真 Owner 终端直写；子会话 / Web / Slack 任何路径绝不可伪造 `from: "you"` 或清空 Brain 作用域。
2. **祖先专属打断链**：`cc-moss interrupt` 与 `cc-moss compact` 严格校验 `team_members` 祖先链（Owner 终端 / Moss / 直系祖先），平级、下级或非直系分支一律返回 `forbidden`。
3. **L0 / L1 写保护隔离**：Agent 进程对 `.agents/skills/moss-*` 与 `<moss_home>/skill-overrides/` 的任何直接写操作均由 `guard.rs` 硬拦截。
4. **`NoAgent` Shell Cron 锁死 Owner**：所有直接执行 shell 命令的定时任务仅允许 Owner 在终端或 Web 控制台创建，永不向 Agent 开放。
5. **弹窗零误触**：`SlotCourier` 在 `slot.attention.is_some()` 或检测到人类输入框草稿时强制等待退让，绝不盲敲 `Enter` 或暴力 `C-u`。
6. **隔离测试红线**：全部集成测试运行于临时 `HOME`、隔离 tmux socket（`tmux -L cc-moss-test`）与本地 mock Slack API，绝不触碰真实会话。

### 明确不做（Non-Goals）
- ❌ **不直接透传 AGY 内置 `/learn`**：避免单端分裂与绕开 `guard.rs` 写入散落目录。
- ❌ **不做 50%/70%/85% 盲目自动 `/compact`**：由上级按任务完整性决策继续、`compact` 或 `handoff`，避免任务做到 95% 被腰斩。
- ❌ **不开放平级/下级 `interrupt` 权限**：防止同级互相打断引发死锁或权限反转。
- ❌ **不允许 Agent 创建或修改 `NoAgent` shell cron**：守住既有零信任边界。
- ❌ **不引入外部消息中间件（Redis/NATS/Broker）**：保持单二进制零外部运维复杂度。
