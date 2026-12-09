import type {
  AuditBoardResponse,
  AuditResponse,
  AuthSession,
  ContactsResponse,
  CreateTodoInput,
  DeliverablesResponse,
  IdentityInfo,
  InboxResponse,
  KnowledgeMemoryResponse,
  KnowledgePersonaResponse,
  OverviewResponse,
  PatchSwitchesInput,
  PatchTodoInput,
  SkillDetailResponse,
  SkillsResponse,
  SwitchesResponse,
  TodoColumn,
  TodoItem,
  TodosResponse,
} from './types'

/**
 * Dev-only demo fixture store (activated strictly via `import.meta.env.DEV && ?demo=1`).
 * Contains ZERO PII, ZERO private hostnames, ZERO proprietary references.
 */

let demoTodos: TodoItem[] = [
  {
    id: 'TD-104',
    column: 'backlog',
    priority: 'P1',
    title: '整理 v0.4.0 中英文更新说明与升级指引',
    description: '对照 CHANGELOG 与向导页补齐 17 项权限说明与回退步骤。',
    source: 'Owner 私聊',
    tags: ['docs', 'release'],
    steps: [
      { text: '拉取本周期提交摘要', done: true },
      { text: '对齐中英文更新说明', done: false },
      { text: '生成 .md 预览发送私聊', done: false },
    ],
    agent: null,
    session_slot: null,
    artifact_paths: [],
    created_at: '2026-12-07T07:30:00Z',
    updated_at: '2026-12-07T09:10:00Z',
    completed_at: null,
    order: 0,
  },
  {
    id: 'TD-105',
    column: 'backlog',
    priority: 'P2',
    title: '将本周 #ops-alerts 排障经验沉淀为技能提案',
    description: '提取超时诊断 3 步流程，跑安全扫描后推送 Slack 等 Owner 审阅。',
    source: '0-Token 巡检',
    tags: ['skills-user'],
    steps: [
      { text: '归并 3 次排障记录', done: false },
      { text: '运行 Linter 与安全扫描', done: false },
    ],
    agent: null,
    session_slot: null,
    artifact_paths: [],
    created_at: '2026-12-07T05:00:00Z',
    updated_at: '2026-12-07T05:00:00Z',
    completed_at: null,
    order: 1,
  },
  {
    id: 'TD-102',
    column: 'doing',
    priority: 'P0',
    title: '修复多租户网关超时重试并补齐回归单测',
    description: '限制指数退避上限 3 次并加入抖动，避免上游抖动触发级联重试风暴。',
    source: '#eng-release',
    tags: ['gateway', 'retry', 'rust'],
    steps: [
      { text: '定位重试死循环边界', done: true },
      { text: '加入退避上限与抖动', done: true },
      { text: '跑完整集成测试', done: false },
      { text: '3 行结论回传群线程', done: false },
    ],
    agent: 'agy',
    session_slot: 'api-gateway',
    artifact_paths: [],
    created_at: '2026-12-07T08:15:00Z',
    updated_at: '2026-12-07T09:30:00Z',
    completed_at: null,
    order: 0,
  },
  {
    id: 'TD-103',
    column: 'doing',
    priority: 'P1',
    title: '汇总本周接口稳定性趋势并生成晚报图卡',
    description: '采集过去 7 天 P95 延迟统计并光栅化为 PNG，配 3 行结论投递大本营。',
    source: '18:30 晚报',
    tags: ['metrics', 'png'],
    steps: [
      { text: '采集 7 天统计数据', done: true },
      { text: '渲染 PNG 趋势图卡', done: false },
      { text: '投递至大本营频道', done: false },
    ],
    agent: 'claude',
    session_slot: 'ops-digest',
    artifact_paths: [],
    created_at: '2026-12-07T08:40:00Z',
    updated_at: '2026-12-07T09:34:00Z',
    completed_at: null,
    order: 1,
  },
  {
    id: 'TD-101',
    column: 'review',
    priority: 'P0',
    title: '复核 PR #284 传递依赖安全更新并回复结论',
    description: '已完成漏洞核查与回归测试，生成交互报告与首屏截图等待过目。',
    source: 'Owner 私聊',
    tags: ['security', 'pr-284'],
    steps: [
      { text: 'SCA 漏洞复扫', done: true },
      { text: '回归验证通过', done: true },
      { text: '产出 HTML + 首屏预览图', done: true },
    ],
    agent: 'agy',
    session_slot: 'sec-audit',
    artifact_paths: ['20261207/pr-284-audit.html'],
    created_at: '2026-12-07T07:00:00Z',
    updated_at: '2026-12-07T09:05:00Z',
    completed_at: null,
    order: 0,
  },
  {
    id: 'TD-099',
    column: 'done',
    priority: 'P1',
    title: '核对 Slack 17 项权限与免费版降级链路',
    description: '验证 Free 工作区调用独立 Canvas 时自动无损降级为 .md 附件上传。',
    source: 'Owner 私聊',
    tags: ['slack', 'delivery'],
    steps: [
      { text: '核对 17 项权限清单', done: true },
      { text: '模拟降级上传测试', done: true },
    ],
    agent: 'claude',
    session_slot: 'slack-verify',
    artifact_paths: ['20261206/scope-report.md'],
    created_at: '2026-12-06T09:00:00Z',
    updated_at: '2026-12-06T12:20:00Z',
    completed_at: '2026-12-06T12:20:00Z',
    order: 0,
  },
  {
    id: 'TD-098',
    column: 'done',
    priority: 'P2',
    title: '归档 2 小时闲置的 docs-sync 会话并保留工作区',
    description: '由 0-Token 巡检自动完成离线归档，目录与上下文完好。',
    source: '0-Token 巡检',
    tags: ['patrol'],
    steps: [
      { text: '确认无活跃子进程', done: true },
      { text: '离线归档并保留工作目录', done: true },
    ],
    agent: 'daemon',
    session_slot: '0-token',
    artifact_paths: [],
    created_at: '2026-12-06T07:00:00Z',
    updated_at: '2026-12-06T08:30:00Z',
    completed_at: '2026-12-06T08:30:00Z',
    order: 1,
  },
]

let demoSwitches: SwitchesResponse = {
  cron_jobs: [
    { id: 'morning-brief', name: '09:00 晨间播报', schedule: '0 9 * * *', enabled: true },
    { id: 'evening-digest', name: '18:30 每日晚报', schedule: '30 18 * * *', enabled: true },
  ],
  slack_join_intro: true,
  token_meta: {
    path_display: '<state>/daemon/web-token',
    mode: '0600',
    agent_blocked: true,
  },
  macos_owned_note: '其余 24 项客户端、引擎与 Slack 配置由 macOS cc-moss › 设置统一管理',
}

function computeCounts(items: TodoItem[]) {
  const backlog = items.filter((t) => t.column === 'backlog').length
  const doing = items.filter((t) => t.column === 'doing').length
  const review = items.filter((t) => t.column === 'review').length
  const done = items.filter((t) => t.column === 'done').length
  return { backlog, doing, review, done, total: items.length }
}

export const demoApi = {
  getSession(): AuthSession {
    return {
      authenticated: true,
      csrf_token: 'demo-local-csrf-token',
      port: 17420,
      approval_channel: 'slack_owner_only',
    }
  },

  getIdentity(): IdentityInfo {
    return {
      name: 'Moss',
      avatar_url: '/api/v1/identity/avatar',
      has_avatar: false,
      synced_from_slack: true,
      online: true,
      slack_team: 'Demo Workspace',
      bot_user_id: 'U000BOT',
    }
  },

  getOverview(): OverviewResponse {
    const counts = computeCounts(demoTodos)
    return {
      updated_at: new Date().toISOString(),
      verdict: {
        level: 'warn',
        headline: 'Moss 运转平稳 · 2 项待 Slack 批复',
        detail: `线路 5/5 连通 · ${counts.doing} 项任务推进中 · 今日交付 3 份成品`,
      },
      kpis: {
        active_clones: {
          value: 4,
          badge: '健康',
          meta_left: '2 AGY · 2 Claude',
          meta_right: '含 1 个群聊温池',
          spark: [2, 3, 2, 4, 3, 4, 4],
        },
        todos_doing: {
          value: counts.doing,
          badge: '看板',
          meta_left: `待过目 ${counts.review} · 已交差 ${counts.done}`,
          meta_right: `共 ${counts.total} 项`,
          spark: [3, 4, 2, 5, 4, 3, Math.max(1, counts.doing)],
        },
        slack_pending: {
          value: 2,
          badge: '268s',
          earliest_step_up_sec: 268,
          meta_left: '仅在 Slack 审批',
          meta_right: '1 Step-Up · 1 Ask',
          spark: [0, 1, 0, 2, 1, 0, 2],
        },
        memory_health: {
          cache_hit_pct: 91.4,
          badge: '0-Token 巡检绿',
          memory_pct: 65,
          user_pct: 49,
          spark: [84, 86, 88, 89, 90, 91, 91.4],
        },
      },
      signals: [
        {
          id: 'slack',
          name: 'Slack Socket Mode',
          health: 'ok',
          time: '实时在线',
          summary: '17/17 权限 · 0 丢包',
          badge: null,
          target_hub: 'tasks',
        },
        {
          id: 'plane-a',
          name: 'Moss 主对话',
          health: 'warn',
          time: '18 秒前',
          summary: '1 项 Step-Up 待 Slack 批复',
          badge: '待批',
          target_hub: 'audit',
        },
        {
          id: 'plane-b',
          name: '群聊隔离池',
          health: 'ok',
          time: '3 分钟前',
          summary: '1 个温池 · 7m 剩余',
          badge: null,
          target_hub: 'tasks',
        },
        {
          id: 'plane-c',
          name: '工作会话',
          health: 'ok',
          time: '刚刚',
          summary: '2 运行中 · api-gateway / ops-digest',
          badge: null,
          target_hub: 'tasks',
        },
        {
          id: 'patrol',
          name: '0-Token 巡检 & 作息',
          health: 'ok',
          time: '12 秒前',
          summary: '夜间 23:00–08:00 静默',
          badge: null,
          target_hub: 'audit',
        },
      ],
      hubs: {
        tasks_total: counts.total,
        deliverables_today: 3,
        audit_total: 10,
        slack_pending_total: 2,
      },
      trend_7d: [
        { day: '12-01', done: 4, channel: 9, blocked: 1 },
        { day: '12-02', done: 5, channel: 12, blocked: 0 },
        { day: '12-03', done: 3, channel: 8, blocked: 2 },
        { day: '12-04', done: 6, channel: 13, blocked: 1 },
        { day: '12-05', done: 5, channel: 11, blocked: 0 },
        { day: '12-06', done: 4, channel: 10, blocked: 1 },
        { day: '今日', done: 3, channel: 14, blocked: 3 },
      ],
      rhythm_24h: [0, 0, 0, 0, 0, 0, 0, 1, 3, 5, 6, 4, 3, 5, 7, 6, 8, 5, 3, 2, 1, 1, 0, 0],
      clones: [
        {
          slot: 'api-gateway',
          agent: 'agy',
          subtitle: 'TD-102 · 修复网关重试 · 6m',
          status: 'waiting',
          status_label: 'Slack 待复',
        },
        {
          slot: 'ops-digest',
          agent: 'claude',
          subtitle: 'TD-103 · 晚报图卡 · 只读通行证',
          status: 'running',
          status_label: '推进中',
        },
        {
          slot: '#eng-release 温池',
          agent: 'channel',
          subtitle: 'Plane B 隔离 · 禁读私密笔记',
          status: 'warm_pool',
          status_label: '剩 7m',
        },
      ],
      recent_audit: [
        {
          id: 'aud-9012',
          title: '本地代码补丁写入被拦截',
          at: '17:36:12',
          plane: 'Plane A',
          result: 'slack_pending',
          result_label: 'Slack 待批',
        },
        {
          id: 'aud-9011',
          title: '群聊尝试读取 Owner 私密笔记',
          at: '17:19:04',
          plane: 'Plane B',
          result: 'denied',
          result_label: '已拦截',
        },
        {
          id: 'aud-9009',
          title: '自学习技能提案等待审批',
          at: '16:48:21',
          plane: 'Plane A',
          result: 'slack_pending',
          result_label: 'Slack 待批',
        },
      ],
      recent_deliverables: [
        {
          id: 'del-1',
          name: 'pr-284-audit.html',
          kind: 'html',
          at: '16:58',
          summary: 'HTML + 首屏 PNG · Owner DM',
        },
        {
          id: 'del-2',
          name: 'scope-report.md',
          kind: 'md',
          at: '14:22',
          summary: 'Markdown 附件 · #ops-alerts',
        },
        {
          id: 'del-3',
          name: 'weekly-p95.png',
          kind: 'image',
          at: '11:40',
          summary: '高清 PNG 图表 · #eng-release',
        },
      ],
    }
  },

  getTodos(): TodosResponse {
    return {
      items: demoTodos.map((t) => ({ ...t, tags: [...t.tags], steps: t.steps.map((s) => ({ ...s })) })),
      counts: computeCounts(demoTodos),
    }
  },

  createTodo(input: CreateTodoInput): TodoItem {
    const num = 106 + demoTodos.length
    const now = new Date().toISOString()
    const item: TodoItem = {
      id: `TD-${num}`,
      column: input.column ?? 'backlog',
      priority: input.priority ?? 'P1',
      title: input.title,
      description: input.description ?? '',
      source: input.source ?? '控制台',
      tags: input.tags ?? [],
      steps: (input.steps ?? []).map((s) => ({ text: s.text, done: Boolean(s.done) })),
      agent: null,
      session_slot: null,
      artifact_paths: [],
      created_at: now,
      updated_at: now,
      completed_at: input.column === 'done' ? now : null,
      order: demoTodos.filter((t) => t.column === (input.column ?? 'backlog')).length,
    }
    demoTodos = [item, ...demoTodos]
    return item
  },

  patchTodo(id: string, patch: PatchTodoInput): TodoItem {
    const idx = demoTodos.findIndex((t) => t.id === id)
    if (idx === -1) throw new Error(`Todo ${id} not found`)
    const prev = demoTodos[idx]!
    const nextCol = patch.column ?? prev.column
    const updated: TodoItem = {
      ...prev,
      ...patch,
      updated_at: new Date().toISOString(),
      completed_at: nextCol === 'done' ? prev.completed_at ?? new Date().toISOString() : null,
    }
    demoTodos = demoTodos.map((t) => (t.id === id ? updated : t))
    return updated
  },

  moveTodo(id: string, column: TodoColumn, order?: number): TodoItem {
    return demoApi.patchTodo(id, { column, order })
  },

  deleteTodo(id: string): { deleted: boolean; id: string } {
    demoTodos = demoTodos.filter((t) => t.id !== id)
    return { deleted: true, id }
  },

  getDeliverables(): DeliverablesResponse {
    return {
      items: [
        {
          id: 'del-1',
          filename: 'pr-284-audit.html',
          rel_path: '20261207/pr-284-audit.html',
          kind: 'html',
          channel: 'Owner DM',
          summary: 'PR #284 传递依赖安全复核报告，0 高危残留，回归测试全绿。',
          size_bytes: 48200,
          created_at: '2026-12-07T08:58:00Z',
          preview_url: '/api/v1/files/media?scope=outbox&path=20261207/pr-284-audit.html',
          download_url: '/api/v1/files/media?scope=outbox&path=20261207/pr-284-audit.html',
        },
        {
          id: 'del-2',
          filename: 'scope-report.md',
          rel_path: '20261206/scope-report.md',
          kind: 'md',
          channel: '#ops-alerts',
          summary: 'Slack 17 项权限清单与 Free 工作区无损降级自检结果。',
          size_bytes: 12400,
          created_at: '2026-12-06T12:20:00Z',
          preview_url: '/api/v1/files/media?scope=outbox&path=20261206/scope-report.md',
          download_url: '/api/v1/files/media?scope=outbox&path=20261206/scope-report.md',
        },
        {
          id: 'del-3',
          filename: 'weekly-p95.png',
          rel_path: '20261207/weekly-p95.png',
          kind: 'image',
          channel: '#eng-release',
          summary: '本周核心接口延迟对比图，已光栅化为高清 PNG。',
          size_bytes: 186400,
          created_at: '2026-12-07T03:40:00Z',
          preview_url: '/api/v1/files/media?scope=outbox&path=20261207/weekly-p95.png',
          download_url: '/api/v1/files/media?scope=outbox&path=20261207/weekly-p95.png',
        },
      ],
    }
  },

  getInbox(): InboxResponse {
    return {
      used_bytes: 83886080,
      quota_bytes: 524288000,
      items: [
        {
          id: 'in-1',
          filename: 'gateway-trace.log',
          rel_path: '20261207/gateway-trace.log',
          mime: 'text/plain',
          size_bytes: 245000,
          received_at: '2026-12-07T08:12:00Z',
          scope: 'channel:#eng-release',
          preview_url: '/api/v1/files/media?scope=inbox&path=20261207/gateway-trace.log',
        },
        {
          id: 'in-2',
          filename: 'ui-redline-v2.png',
          rel_path: '20261207/ui-redline-v2.png',
          mime: 'image/png',
          size_bytes: 612000,
          received_at: '2026-12-07T06:40:00Z',
          scope: 'owner',
          preview_url: '/api/v1/files/media?scope=inbox&path=20261207/ui-redline-v2.png',
        },
      ],
    }
  },

  getKnowledgeMemory(scope = 'owner'): KnowledgeMemoryResponse {
    const isChannel = scope.startsWith('channel:')
    return {
      scope,
      available_channels: [
        { id: 'C001', name: '#eng-release' },
        { id: 'C002', name: '#ops-alerts' },
      ],
      budgets: {
        memory_chars: 1430,
        memory_max: 2200,
        user_chars: 674,
        user_max: 1375,
        cache_hit_pct: 91.4,
        indexed_docs: 24,
        half_life_days: 30,
      },
      categories: ['全部', '长期记忆', '主人偏好', '团队决策', '工作日志'],
      cards: [
        {
          id: 'mem-1',
          category: '主人偏好',
          title: '汇报首行必须直接给结论，禁用客服腔',
          rel_path: 'USER.md',
          scope: 'owner',
          locked: isChannel,
          body: isChannel ? null : '简单确认 1–2 句直答；长分析自动封装为 3 行摘要 + .md 或 HTML 预览图。',
          tags: ['moss-voice', '交付规范'],
          freshness_pct: 96,
          updated_at: '2026-12-07T07:30:00Z',
        },
        {
          id: 'mem-2',
          category: '团队决策',
          title: '网关重试退避锁定 200ms 指数退避、上限 3 次',
          rel_path: 'MEMORY.md',
          scope: 'shared',
          locked: false,
          body: '上游 503 时增加 ±20% 随机抖动，防止级联重试风暴。',
          tags: ['#eng-release', 'gateway'],
          freshness_pct: 92,
          updated_at: '2026-12-07T05:10:00Z',
        },
      ],
    }
  },

  getKnowledgePersona(): KnowledgePersonaResponse {
    return {
      cards: [
        {
          id: 'p-identity',
          kind: 'IDENTITY.md',
          badge: '核心身份',
          tone: 'primary',
          readonly: true,
          title: 'Moss · 驻扎本机的数字员工',
          body: '沉着、稳健、有事才出声，替你照看多会话工程任务与团队日常协作。',
          meta: '记忆跨后端零丢失',
        },
        {
          id: 'p-soul',
          kind: 'SOUL.md',
          badge: '表达分寸',
          tone: 'moss',
          readonly: true,
          title: '直给结论，不刷过程流水账',
          body: '首行直给结果、影响与卡点；不确定时诚实说明已查范围。',
        },
      ],
    }
  },

  getContacts(): ContactsResponse {
    return {
      slack_team: 'demo-workspace',
      colleagues: [
        {
          uid: 'U001',
          name: 'Alex Chen',
          username: 'alex.chen',
          slack_team: 'demo-workspace',
          is_owner: true,
          is_whitelisted: true,
          has_avatar: false,
          avatar_url: null,
          initials: 'AC',
          role: '后端架构',
          primary_channel: '#eng-release',
          last_seen: '12 分钟前',
          activity_7d: [2, 4, 3, 5, 6, 4, 7],
          has_private_notes: true,
          public_summary: '关注发布稳定性与回滚手册',
        },
        {
          uid: 'U002',
          name: 'Maya Lin',
          username: 'maya.lin',
          slack_team: 'demo-workspace',
          is_owner: false,
          is_whitelisted: true,
          has_avatar: false,
          avatar_url: null,
          initials: 'ML',
          role: '设计负责人',
          primary_channel: '#design-review',
          last_seen: '1 小时前',
          activity_7d: [1, 3, 5, 4, 3, 6, 5],
          has_private_notes: true,
          public_summary: '关注原型还原度与视觉一致性',
        },
      ],
      channels: [
        {
          id: 'C001',
          name: '#eng-release',
          topic: '每周版本发布窗口与回归门禁同步',
          purpose: '跨端发布协调与回滚记录',
          member_count: 14,
          warm_pool: { active: true, remaining_min: 7 },
          role_mask: '工程搭档 · 结论先行，附实测数字',
        },
        {
          id: 'C002',
          name: '#ops-alerts',
          topic: '告警聚合与值班处置追踪',
          purpose: '值班排障协作',
          member_count: 9,
          warm_pool: { active: false, remaining_min: 0 },
          role_mask: '巡检助手 · 仅同步实测证据',
        },
      ],
    }
  },

  getAudit(): AuditResponse {
    return {
      counts: { all: 3, security: 2, slack_pending: 2, isolation: 1, patrol: 0, delivery: 0 },
      total: 3,
      page: 0,
      page_size: 20,
      rows: [
        {
          id: 'aud-9012',
          at: '2026-12-07 17:36:12',
          actor: 'Moss',
          actor_type: '主对话',
          plane: 'Plane A',
          severity: 'high',
          category: 'security',
          category_label: 'Step-Up 拦截',
          action: '本地代码补丁写入被拦截',
          target: 'api-gateway / git apply',
          result: 'slack_pending',
          result_label: 'Slack 待批',
          step_up_remaining_sec: 268,
          channel: 'Owner DM',
          slot: 'api-gateway',
          explanation: '当前会话处理过外部附件，写操作已转推 Slack Owner 进行 Step-Up 复核。',
          kv: [
            { k: '动作', v: 'git apply' },
            { k: '槽位', v: 'api-gateway' },
          ],
          raw: { schema: 1, action: 'step_up_hold', slot: 'api-gateway' },
        },
        {
          id: 'aud-9011',
          at: '2026-12-07 17:19:04',
          actor: '#eng-release 会话',
          actor_type: '群聊',
          plane: 'Plane B',
          severity: 'high',
          category: 'isolation',
          category_label: '越界阻断',
          action: '群聊尝试读取 Owner 私密笔记',
          target: 'USER.md',
          result: 'denied',
          result_label: '已拦截',
          step_up_remaining_sec: null,
          channel: '#eng-release',
          slot: 'pool-c001',
          explanation: 'Plane B 群聊会话物理隔离，禁止读取 Owner 私有文件。',
          kv: [{ k: '目标', v: 'USER.md' }],
          raw: { schema: 1, action: 'isolation_deny', target: 'USER.md' },
        },
        {
          id: 'aud-9009',
          at: '2026-12-07 16:48:21',
          actor: 'Moss',
          actor_type: '主对话',
          plane: 'Plane A',
          severity: 'warn',
          category: 'security',
          category_label: '技能提案',
          action: '自学习技能提案等待审批',
          target: 'skills-user/.proposals/retry-triage',
          result: 'slack_pending',
          result_label: 'Slack 待批',
          step_up_remaining_sec: null,
          channel: 'Owner DM',
          slot: 'main',
          explanation: '新技能提案需由 Owner 在 Slack 中审阅通过后才会落盘生效。',
          kv: [{ k: '提案', v: 'retry-triage' }],
          raw: { schema: 1, action: 'skill_proposal_pending' },
        },
      ],
    }
  },

  getAuditBoard(range: '24h' | '7d' | '30d' = '24h'): AuditBoardResponse {
    return {
      range,
      verdict: '只读审计完整无断档 · 2 项动作等待 Slack Owner 批复',
      kpis: [
        { id: 'all', label: '全部事件', value: 10, tone: 'neutral', drill_view: 'all' },
        { id: 'isolation', label: '群聊隔离', value: 2, tone: 'moss', drill_view: 'isolation' },
        { id: 'security', label: '安全拦截', value: 3, tone: 'crimson', drill_view: 'security' },
        { id: 'slack_pending', label: 'Slack 待批', value: 2, tone: 'amber', drill_view: 'slack_pending' },
      ],
      trend: [],
      top_actors: [
        { actor: '定时巡检', count: 14, pct: 100 },
        { actor: '#eng-release 会话', count: 11, pct: 79 },
      ],
      health: {
        audit_bytes: 148200,
        rotated_files: 3,
        daemon_uptime_sec: 86400,
        step_up_pending: 2,
      },
    }
  },

  getSkills(): SkillsResponse {
    return {
      counts: { all: 4, global: 1, user: 1, builtin: 1, pending: 1, quarantine: 0 },
      items: [
        {
          id: 'global:cc-moss-toolkit',
          name: 'cc-moss-toolkit',
          track: 'global',
          track_label: '全局 Agent 技能',
          target: '~/.claude & ~/.gemini',
          version: 'v0.4.0',
          status: 'active',
          status_label: '已同步',
          linter: '0 告警',
          guard: 'safe',
          guard_label: 'Safe',
          description: '通过 cc-moss 统一管理会话、派发与安全回收。',
          path: '~/.claude/skills/cc-moss-toolkit/SKILL.md',
          updated_label: '今天',
          snapshot_count: 1,
        },
        {
          id: 'user:release-checklist',
          name: 'release-checklist',
          track: 'user',
          track_label: '自学习 · skills-user/',
          target: 'Moss 专属',
          version: 'v1.1',
          status: 'active',
          status_label: '已生效',
          linter: '0 告警',
          guard: 'safe',
          guard_label: 'Safe',
          description: '发版前自动核对权限清单与回归验证记录。',
          path: '~/.local/state/cc-moss/moss/skills-user/release-checklist/SKILL.md',
          updated_label: '2 天前',
          snapshot_count: 2,
        },
        {
          id: 'builtin:moss-voice',
          name: 'moss-voice',
          track: 'builtin',
          track_label: '内置托管技能',
          target: 'Moss 内置',
          version: 'v1.0',
          status: 'builtin',
          status_label: '内置',
          linter: '0 告警',
          guard: 'safe',
          guard_label: 'Safe',
          description: '约束数字人的回复节奏、结论先行与附件降级规则。',
          path: '<builtin>/moss-voice/SKILL.md',
          updated_label: '随版本内置',
          snapshot_count: 0,
        },
        {
          id: 'user:retry-triage',
          name: 'retry-triage',
          track: 'user',
          track_label: '自学习 · .proposals/',
          target: 'Slack 待批',
          version: 'draft',
          status: 'pending',
          status_label: 'Slack 待批',
          linter: '0 告警',
          guard: 'safe',
          guard_label: 'Safe',
          description: '上游超时重试排障 3 步检查流程提案。',
          path: '~/.local/state/cc-moss/moss/skills-user/.proposals/retry-triage/SKILL.md',
          updated_label: '刚刚',
          snapshot_count: 0,
        },
      ],
    }
  },

  getSkillDetail(id: string): SkillDetailResponse {
    const found = demoApi.getSkills().items.find((s) => s.id === id) ?? demoApi.getSkills().items[0]!
    return {
      item: found,
      body_markdown: `# ${found.name}\n\n${found.description}\n`,
      linter_findings: [],
      guard_findings: [],
      snapshots: [],
    }
  },

  getSwitches(): SwitchesResponse {
    return {
      ...demoSwitches,
      cron_jobs: demoSwitches.cron_jobs.map((j) => ({ ...j })),
    }
  },

  patchSwitches(input: PatchSwitchesInput): SwitchesResponse {
    if (typeof input.slack_join_intro === 'boolean') {
      demoSwitches = { ...demoSwitches, slack_join_intro: input.slack_join_intro }
    }
    if (input.cron_toggles) {
      demoSwitches = {
        ...demoSwitches,
        cron_jobs: demoSwitches.cron_jobs.map((job) => {
          const match = input.cron_toggles?.find((t) => t.id === job.id)
          return match ? { ...job, enabled: match.enabled } : job
        }),
      }
    }
    return demoApi.getSwitches()
  },
}
