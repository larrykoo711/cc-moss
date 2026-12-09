# Moss-Kube Embedded Web Console — REST & SSE API Contract (SSOT)

> Single source of truth for `T5.2` (Rust `tiny_http` server) and `T5.3`–`T8.1` (`apps/console/` React frontend).
> Every response is UTF-8 JSON (`application/json; charset=utf-8`) except `/api/v1/identity/avatar`, `/api/v1/files/media`, `/api/v1/audit/export`, and `/api/v1/events` (SSE).
>
> **Security Invariants**:
> - Bound ONLY to `127.0.0.1:<port>` (default `17420`).
> - Auth: `GET /auth?token=<hex>` → sets `HttpOnly; SameSite=Strict; Path=/` cookie `moss_session=<sid>` + `302 /`.
> - CSRF: `GET /api/v1/auth/session` returns `{ authenticated: true, csrf_token: "<hex>", port: 17420 }`. All `POST`/`PATCH`/`DELETE` requests MUST send `X-Moss-CSRF: <csrf_token>` and matching `Origin`/`Host`.
> - **ZERO Web Approval Routes**: No approve/deny endpoint exists anywhere in `/api/v1/*`.

---

## 1. Auth & Identity

- `GET /api/v1/auth/session`
  ```json
  { "authenticated": true, "csrf_token": "...", "port": 17420, "approval_channel": "slack_owner_only" }
  ```
- `GET /api/v1/identity`
  ```json
  {
    "name": "Moss",
    "avatar_url": "/api/v1/identity/avatar",
    "has_avatar": true,
    "synced_from_slack": true,
    "online": true,
    "slack_team": "Workspace",
    "bot_user_id": "U000BOT"
  }
  ```
- `GET /api/v1/identity/avatar` → binary image (`image/png` | `image/jpeg` | `image/webp`) cached at `<state>/daemon/bot-avatar.*`, or `404` when absent (UI falls back to Warm Moss rounded-square mascot icon).

---

## 2. 01 概览 (`Overview`)

- `GET /api/v1/overview`
  ```json
  {
    "updated_at": "2026-12-07T17:38:00Z",
    "verdict": {
      "level": "ok | warn | critical",
      "headline": "小莫运转平稳 · 2 项动作已推送 Slack 等 Owner 批复",
      "detail": "线路 5/5 连通 · 2 个工程分身推进中 · 今日交付 3 份成品"
    },
    "kpis": {
      "active_clones": { "value": 4, "badge": "健康", "meta_left": "2 AGY · 2 Claude", "meta_right": "含 1 个群聊温池", "spark": [2,3,3,4,4,3,4] },
      "todos_doing": { "value": 2, "badge": "看板", "meta_left": "待过目 1 · 已交差 2", "meta_right": "共 7 项", "spark": [1,2,3,2,4,3,2] },
      "slack_pending": { "value": 2, "badge": "268s", "earliest_step_up_sec": 268, "meta_left": "仅在 Slack 审批", "meta_right": "1 Step-Up · 1 Ask", "spark": [0,1,0,2,1,2,2] },
      "memory_health": { "cache_hit_pct": 91.4, "badge": "0-Token 巡检绿", "memory_pct": 65, "user_pct": 49, "spark": [84,86,88,90,91,91,91] }
    },
    "signals": [
      { "id": "slack", "name": "Slack Socket Mode", "health": "ok | warn | err", "time": "实时在线", "summary": "17/17 权限 · 0 丢包", "badge": null, "target_hub": "tasks" },
      { "id": "plane-a", "name": "Plane A · 小莫主脑", "health": "ok | warn", "time": "18 秒前", "summary": "AGY · 1 项 Step-Up 待 Slack 批复", "badge": "待批", "target_hub": "audit" },
      { "id": "plane-b", "name": "Plane B · 群聊隔离池", "health": "ok", "time": "3 分钟前", "summary": "1 个温池 · 7m 剩余", "badge": null, "target_hub": "tasks" },
      { "id": "plane-c", "name": "Plane C · 托管分身", "health": "ok | warn", "time": "刚刚", "summary": "2 运行中", "badge": null, "target_hub": "tasks" },
      { "id": "patrol", "name": "0-Token 巡检 & 作息", "health": "ok", "time": "12 秒前", "summary": "夜间 23:00–08:00 静默", "badge": null, "target_hub": "audit" }
    ],
    "hubs": {
      "tasks_total": 7,
      "deliverables_today": 3,
      "audit_total": 10,
      "slack_pending_total": 2
    },
    "trend_7d": [
      { "day": "12-01", "done": 3, "channel": 4, "blocked": 1 }
    ],
    "rhythm_24h": [0,0,0,0,0,0,0,1,3,5,6,4,3,5,7,6,8,5,3,2,1,1,0,0],
    "clones": [
      { "slot": "api-gateway", "agent": "agy | claude | channel", "subtitle": "TD-102 · 修复网关重试 · 6m", "status": "running | waiting | warm_pool | idle", "status_label": "推进中" }
    ],
    "recent_audit": [
      { "id": "aud-1", "title": "本地代码补丁写入被拦截", "at": "17:36:12", "plane": "Plane A", "result": "slack_pending | denied | allowed", "result_label": "Slack 待批" }
    ],
    "recent_deliverables": [
      { "id": "del-1", "name": "pr-284-audit.html", "kind": "html | md | canvas | image", "at": "16:58", "summary": "3 行摘要 + 首屏 PNG 预览" }
    ]
  }
  ```

---

## 3. 02 任务 (`Todos`, `Deliverables`, `Inbox`)

- `GET /api/v1/todos` → `{ items: TodoItem[], counts: { backlog, doing, review, done, total } }`
- `POST /api/v1/todos` (CSRF) body: `{ title, description?, priority?: "P0"|"P1"|"P2", column?: "backlog"|"doing"|"review"|"done", source?, tags?: string[], steps?: { text: string, done?: boolean }[] }` → `201` `TodoItem`
- `PATCH /api/v1/todos/:id` (CSRF) body: partial `{ title, description, priority, column, tags, steps, agent, session_slot, artifact_paths, order }` → `200` `TodoItem`
- `POST /api/v1/todos/:id/move` (CSRF) body: `{ column: "backlog"|"doing"|"review"|"done", order?: number }` → `200` `TodoItem`
- `DELETE /api/v1/todos/:id` (CSRF) → `200` `{ deleted: true, id }`
- `TodoItem` shape:
  ```json
  {
    "id": "TD-101",
    "column": "doing",
    "priority": "P0",
    "title": "...",
    "description": "...",
    "source": "Owner 私聊",
    "tags": ["security"],
    "steps": [{ "text": "...", "done": true }],
    "agent": "agy",
    "session_slot": "api-gateway",
    "artifact_paths": ["20261207/report.html"],
    "created_at": "2026-12-07T08:00:00Z",
    "updated_at": "2026-12-07T09:00:00Z",
    "completed_at": null,
    "order": 0
  }
  ```
- `GET /api/v1/deliverables` → `{ items: [{ id, filename, rel_path, kind, channel, summary, size_bytes, created_at, preview_url, download_url }] }`
- `GET /api/v1/inbox` → `{ used_bytes, quota_bytes: 524288000, items: [{ id, filename, rel_path, mime, size_bytes, received_at, scope, preview_url }] }`
- `GET /api/v1/files/media?scope=outbox|inbox&path=<rel_path>` → jailed file stream (`realpath` verified).

---

## 4. 03 知识 (`Knowledge`: Memory Atlas + Persona)

- `GET /api/v1/knowledge/memory?scope=owner|channel:<cid>&category=...&q=...`
  ```json
  {
    "scope": "owner",
    "available_channels": [{ "id": "C001", "name": "#eng-release" }],
    "budgets": {
      "memory_chars": 1430, "memory_max": 2200,
      "user_chars": 674, "user_max": 1375,
      "cache_hit_pct": 91.4, "indexed_docs": 24, "half_life_days": 30
    },
    "categories": ["全部", "长期记忆", "主人偏好", "团队决策", "知识库", "工作日志"],
    "cards": [
      {
        "id": "mem-1",
        "category": "长期记忆",
        "title": "MEMORY.md · 跨项目发布节奏",
        "rel_path": "MEMORY.md",
        "scope": "owner | shared | channel",
        "locked": false,
        "body": "...",
        "tags": ["release"],
        "freshness_pct": 94,
        "updated_at": "2026-12-07T09:00:00Z"
      }
    ]
  }
  ```
  *Security rule*: When `scope=channel:<cid>`, ANY card whose effective scope is private to Owner MUST be returned with `"locked": true, "body": null` (never transmit private body text over the wire).
- `GET /api/v1/knowledge/persona`
  ```json
  {
    "cards": [
      {
        "id": "p-identity",
        "kind": "IDENTITY.md | SOUL.md | moss-voice | channel-role | SECURITY.md | workspace-index",
        "badge": "核心身份",
        "tone": "primary | moss | amber | neutral | crimson",
        "readonly": true,
        "title": "...",
        "body": "...",
        "meta": "...",
        "examples": [{ "bad": "...", "good": "..." }],
        "entries": [{ "name": "memory/", "count": 6, "note": "分层记忆" }]
      }
    ]
  }
  ```

---

## 5. 04 通讯 (`Contacts`: Pure Colleagues + Channels/Topic)

- `GET /api/v1/contacts`
  ```json
  {
    "colleagues": [
      {
        "uid": "U001",
        "name": "Alex Chen",
        "initials": "AC",
        "role": "后端架构",
        "primary_channel": "#eng-release",
        "last_seen": "12 分钟前",
        "activity_7d": [2,4,3,5,6,4,7],
        "has_private_notes": true,
        "public_summary": "关注发布稳定性与回滚手册"
      }
    ],
    "channels": [
      {
        "id": "C001",
        "name": "#eng-release",
        "topic": "每周版本发布窗口...",
        "purpose": "跨端发布协调...",
        "member_count": 14,
        "warm_pool": { "active": true, "remaining_min": 7 },
        "role_mask": "工程搭档 · 结论先行，附实测数字"
      }
    ]
  }
  ```
- `POST /api/v1/contacts/:uid/reveal-notes` (CSRF) → appends `audit.jsonl` record (`action: "reveal_private_notes"`) and returns `{ uid, private_notes: "..." }`.

---

## 6. 05 审计 (`Audit` — Strictly Read-Only)

- `GET /api/v1/audit?view=all|security|isolation|patrol|delivery|slack_pending&plane=ALL|Plane A|Plane B|Plane C|Daemon&result=ALL|allowed|denied|slack_pending&scope=actor|action|target&q=...&page=0&page_size=20`
  ```json
  {
    "counts": { "all": 10, "security": 3, "slack_pending": 2, "isolation": 2, "patrol": 2, "delivery": 2 },
    "total": 10,
    "page": 0,
    "page_size": 20,
    "rows": [
      {
        "id": "aud-9012",
        "at": "2026-12-07 17:36:12",
        "actor": "小莫主脑",
        "actor_type": "主脑",
        "plane": "Plane A",
        "severity": "high | warn | info",
        "category": "security | isolation | patrol | delivery | slack_pending",
        "category_label": "Step-Up 拦截",
        "action": "本地代码补丁写入被拦截",
        "target": "api-gateway / git apply",
        "result": "slack_pending | denied | allowed",
        "result_label": "Slack 待批",
        "step_up_remaining_sec": 268,
        "channel": "Owner DM",
        "slot": "api-gateway",
        "explanation": "人话事件解读...",
        "kv": [{ "k": "动作", "v": "git apply" }],
        "raw": { "schema": 1 }
      }
    ]
  }
  ```
- `GET /api/v1/audit/board?range=24h|7d|30d` → `{ range, verdict, kpis: [{ id, label, value, tone, drill_view }], trend, top_actors: [{ actor, count, pct }], health: { audit_bytes, rotated_files, daemon_uptime_sec, step_up_pending } }`
- `GET /api/v1/audit/export` → `text/plain` sanitized JSONL download (zero secrets/tokens).

---

## 7. 06 技能 (`Skills` — Machine-Wide Global + User + Built-in)

- `GET /api/v1/skills?view=all|global|user|builtin|pending|quarantine&guard=ALL|safe|dangerous&scope=name|desc|path&q=...`
  ```json
  {
    "counts": { "all": 10, "global": 4, "user": 3, "builtin": 2, "pending": 1, "quarantine": 1 },
    "items": [
      {
        "id": "user:release-checklist",
        "name": "release-checklist",
        "track": "global | user | builtin | quarantine",
        "track_label": "自学习 · skills-user/",
        "target": "Moss 专属",
        "version": "v1.1",
        "status": "active | pending | outdated | quarantine | builtin",
        "status_label": "已生效",
        "linter": "0 告警",
        "guard": "safe | dangerous",
        "guard_label": "Safe",
        "description": "...",
        "path": "~/.local/state/cc-moss/moss/skills-user/release-checklist/SKILL.md",
        "updated_label": "2 天前",
        "snapshot_count": 2
      }
    ]
  }
  ```
- `GET /api/v1/skills/:id` → `{ item, body_markdown, linter_findings: string[], guard_findings: string[], snapshots: [{ id, created_at }], pending_proposal?: { id, summary, diff_preview, status: "pending_in_slack" } }`
- `POST /api/v1/skills/sync-builtin` (CSRF) → `{ synced: true, message: "...", updated_paths: string[] }`

---

## 8. 侧栏底角 3 项专属运行开关 & SSE

- `GET /api/v1/switches`
  ```json
  {
    "cron_jobs": [
      { "id": "morning-brief", "name": "早安巡检摘要", "schedule": "0 9 * * *", "enabled": true }
    ],
    "slack_join_intro": true,
    "token_meta": { "path_display": "<state>/daemon/web-token", "mode": "0600", "agent_blocked": true },
    "macos_owned_note": "其余 24 项客户端、引擎与 Slack 配置由 macOS cc-moss › 设置统一管理"
  }
  ```
- `PATCH /api/v1/switches` (CSRF) body: `{ slack_join_intro?: boolean, cron_toggles?: { id: string, enabled: boolean }[] }` → `200` updated switches snapshot. Rejects any unknown/macOS-owned key with `400`.
- `POST /api/v1/switches/rotate-token` (CSRF) → atomically rotates `web-token` & issues fresh `Set-Cookie: moss_session=...`, returning `{ rotated: true, csrf_token: "<new>" }`.
- `GET /api/v1/events` → `text/event-stream`, emits `event: pulse` / `event: state` JSON snapshots with `data: {"kind":"overview|todos|audit","step_up_pending":N,"earliest_step_up_sec":S,"ts":...}`.
