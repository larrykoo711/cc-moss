import type {
  AgyAccountsResponse,
  AgyQuotaRefreshResponse,
  AuditBoardResponse,
  AuditResponse,
  AuthSession,
  ChannelMemberInfo,
  ChannelRolesInput,
  ChannelRolesResponse,
  ConsoleCapabilities,
  ContactColleague,
  ContactLocalTime,
  ContactMbtiConfidence,
  ContactProfileUpdateInput,
  ContactProfileUpdateResponse,
  ContactRequiredTag,
  ContactsResponse,
  CreateTodoInput,
  DeliverablesResponse,
  DreamConfig,
  DreamConfigUpdatePayload,
  DreamEligibility,
  DreamModuleId,
  DreamModuleSummary,
  DreamPayload,
  DreamReport,
  DreamRunRequest,
  DreamRunResponse,
  DreamState,
  IdentityInfo,
  InboxResponse,
  KnowledgeMemoryResponse,
  KnowledgePersonaResponse,
  MeshFlushResponse,
  MeshPeerNode,
  MeshPingResponse,
  MeshRecentEvent,
  MeshRouteEdge,
  MeshTopologyResponse,
  MeshZoneSummary,
  OverviewResponse,
  PatchSwitchesInput,
  PatchTodoInput,
  PersonaDialsInfo,
  PersonaDialsValues,
  PersonaPresetOption,
  QuotaHibernationStatus,
  RuntimeWatchResponse,
  SkillDetailResponse,
  SkillsResponse,
  SpaceTextChunkResponse,
  SwitchesResponse,
  TeamAddLinkInput,
  TeamEnrollInput,
  TeamPeerLink,
  TeamSessionNode,
  TeamSlackChannel,
  TeamSlackColleague,
  TeamTopologyResponse,
  TeamUpdateMemberInput,
  TodoColumn,
  TodoItem,
  TodosResponse,
  UpdatePersonaDialsInput,
  UpdatePersonaDialsResponse,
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

const DEMO_PERSONA_DEFAULTS: PersonaDialsValues = {
  honesty: 80,
  humor: 35,
  warmth: 75,
  brevity: 70,
}

const DEMO_PERSONA_PRESETS: PersonaPresetOption[] = [
  {
    id: 'infj_a',
    label: '温柔笃定搭档',
    archetype: 'INFJ-A',
    summary: '大白话、懂情绪、抓重点、真话有分寸',
    honesty: 80,
    humor: 35,
    warmth: 75,
    brevity: 70,
  },
  {
    id: 'tars',
    label: '极客搭档',
    archetype: 'INTJ-A',
    summary: '高密度直给、带点冷幽默、效率优先',
    honesty: 90,
    humor: 55,
    warmth: 45,
    brevity: 85,
  },
  {
    id: 'oncall',
    label: '冷静值班官',
    archetype: 'ISTJ-A',
    summary: '纯运维值守、零闲聊、短句直达要点',
    honesty: 95,
    humor: 5,
    warmth: 35,
    brevity: 90,
  },
  {
    id: 'enfp_a',
    label: '活力共创伙伴',
    archetype: 'ENFP-A',
    summary: '高情绪价值、脑暴活跃、爱接梗互动',
    honesty: 75,
    humor: 75,
    warmth: 90,
    brevity: 55,
  },
]

let demoPersonaDials: PersonaDialsValues = { ...DEMO_PERSONA_DEFAULTS }

function clampDial(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.max(0, Math.min(100, Math.round(value)))
}

function buildDemoPersonaDials(values: PersonaDialsValues): PersonaDialsInfo {
  const clamped: PersonaDialsValues = {
    honesty: clampDial(values.honesty),
    humor: clampDial(values.humor),
    warmth: clampDial(values.warmth),
    brevity: clampDial(values.brevity),
  }
  const matched =
    DEMO_PERSONA_PRESETS.find(
      (p) =>
        p.honesty === clamped.honesty &&
        p.humor === clamped.humor &&
        p.warmth === clamped.warmth &&
        p.brevity === clamped.brevity,
    )?.id ?? null
  return {
    ...clamped,
    preset: matched,
    defaults: { ...DEMO_PERSONA_DEFAULTS },
    presets: DEMO_PERSONA_PRESETS.map((p) => ({ ...p })),
  }
}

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

const DEMO_NOW_MS = Date.now()
const DEMO_HOUR_MS = 3_600_000
const DEMO_HIBERNATE_SINCE_MS = DEMO_NOW_MS - 28 * 60_000
const DEMO_GEMINI_RESET_MS = DEMO_NOW_MS + 1 * DEMO_HOUR_MS + 12 * 60_000 + 8_000
const DEMO_CLAUDE_RESET_MS = DEMO_NOW_MS + 3 * DEMO_HOUR_MS + 44 * 60_000 + 35_000

function getDemoQueryScenario(): string | null {
  if (typeof window === 'undefined') return null
  return new URLSearchParams(window.location.search).get('demo')
}

function isQuotaHibernateDemoScenario(): boolean {
  return getDemoQueryScenario() === 'quota-hibernate'
}

function resolveDemoCapabilities(): ConsoleCapabilities {
  const scenario = getDemoQueryScenario()
  if (scenario === 'steward') {
    return {
      daemon: true,
      moss_enabled: true,
      moss_mode: 'steward',
      host_mode: false,
      slack_enabled: false,
      slack_connected: false,
      mesh_configured: true,
      mesh_role: 'sed',
      agy_installed: true,
    }
  }
  if (scenario === 'host-no-slack') {
    return {
      daemon: true,
      moss_enabled: true,
      moss_mode: 'host',
      host_mode: true,
      slack_enabled: false,
      slack_connected: false,
      mesh_configured: true,
      mesh_role: 'router',
      agy_installed: true,
    }
  }
  return {
    daemon: true,
    moss_enabled: true,
    moss_mode: 'host',
    host_mode: true,
    slack_enabled: true,
    slack_connected: true,
    mesh_configured: true,
    mesh_role: 'sed',
    agy_installed: true,
  }
}

let demoMeshPeers: MeshPeerNode[] = [
  {
    peer: 'home-hub',
    zone: 'home',
    role_hint: 'router',
    is_primary_hub: true,
    state: 'ws_connected',
    peer_node_state: 'ready',
    ws_configured: true,
    psk_configured: true,
    rtt_ms: 9,
    rtt_history_ms: [11, 10, 9, 8, 9],
    last_seen_ms: DEMO_NOW_MS - 12_000,
    last_error: null,
    outbox_depth: 0,
    via_hub: null,
    hop_count: 1,
    allow_inbound: true,
    allow_outbound: true,
  },
  {
    peer: 'home-mini',
    zone: 'home',
    role_hint: 'sed',
    is_primary_hub: false,
    state: 'ws_sleeping',
    peer_node_state: 'sleeping',
    ws_configured: false,
    psk_configured: false,
    rtt_ms: 14,
    rtt_history_ms: [16, 15, 14],
    last_seen_ms: DEMO_NOW_MS - 18 * 60_000,
    last_error: null,
    outbox_depth: 2,
    via_hub: 'home-hub',
    hop_count: 2,
    allow_inbound: true,
    allow_outbound: true,
  },
  {
    peer: 'office-hub-1',
    zone: 'office',
    role_hint: 'router',
    is_primary_hub: true,
    state: 'ws_connected',
    peer_node_state: 'ready',
    ws_configured: true,
    psk_configured: true,
    rtt_ms: 21,
    rtt_history_ms: [24, 22, 20, 22, 21],
    last_seen_ms: DEMO_NOW_MS - 8_000,
    last_error: null,
    outbox_depth: 0,
    via_hub: null,
    hop_count: 1,
    allow_inbound: true,
    allow_outbound: true,
  },
  {
    peer: 'office-hub-2',
    zone: 'office',
    role_hint: 'router',
    is_primary_hub: false,
    state: 'standby',
    peer_node_state: 'ready',
    ws_configured: true,
    psk_configured: true,
    rtt_ms: 27,
    rtt_history_ms: [29, 28, 27],
    last_seen_ms: DEMO_NOW_MS - 15_000,
    last_error: null,
    outbox_depth: 0,
    via_hub: null,
    hop_count: 1,
    allow_inbound: true,
    allow_outbound: true,
  },
]

let demoMeshEvents: MeshRecentEvent[] = [
  {
    id: 'mesh-ev-1',
    at: new Date(DEMO_NOW_MS - 90_000).toISOString(),
    direction: 'out',
    peer: 'office-hub-1',
    slot: 'release-bot',
    transport: 'ws',
    outcome: 'accepted',
    message: '已通过全双工 WS 投递 1 条跨机任务回执（21ms）',
  },
  {
    id: 'mesh-ev-2',
    at: new Date(DEMO_NOW_MS - 18 * 60_000).toISOString(),
    direction: 'out',
    peer: 'home-mini',
    slot: 'moss',
    transport: 'queued',
    outcome: 'queued',
    message: '节点进入休眠，home-hub 已在父级队列暂存 2 条消息',
  },
  {
    id: 'mesh-ev-3',
    at: new Date(DEMO_NOW_MS - 42 * 60_000).toISOString(),
    direction: 'in',
    peer: 'office-hub-2',
    slot: 'moss',
    transport: 'ws',
    outcome: 'accepted',
    message: '办公区热备中枢握手通过，保持隔离热备待命',
  },
]

function buildDemoMeshTopology(): MeshTopologyResponse {
  const nowMs = Date.now()
  const peers = demoMeshPeers.map((p) => ({
    ...p,
    rtt_history_ms: [...p.rtt_history_ms],
  }))

  const zones: MeshZoneSummary[] = [
    {
      name: 'home',
      hubs: ['home-hub'],
      allow_intra_zone_failover: true,
    },
    {
      name: 'office',
      hubs: ['office-hub-1', 'office-hub-2'],
      allow_intra_zone_failover: true,
    },
  ]

  const edges: MeshRouteEdge[] = [
    {
      source: 'laptop-main',
      target: 'home-hub',
      zone: 'home',
      kind: 'direct_ws',
      state: peers.find((p) => p.peer === 'home-hub')?.state === 'ws_connected' ? 'active' : 'degraded',
      rtt_ms: peers.find((p) => p.peer === 'home-hub')?.rtt_ms ?? 9,
      hop_count: 1,
    },
    {
      source: 'home-hub',
      target: 'home-mini',
      zone: 'home',
      kind: 'multi_hop',
      state: peers.find((p) => p.peer === 'home-mini')?.state === 'ws_sleeping' ? 'sleeping' : 'active',
      rtt_ms: peers.find((p) => p.peer === 'home-mini')?.rtt_ms ?? 14,
      hop_count: 2,
    },
    {
      source: 'laptop-main',
      target: 'office-hub-1',
      zone: 'office',
      kind: 'direct_ws',
      state: peers.find((p) => p.peer === 'office-hub-1')?.state === 'ws_connected' ? 'active' : 'degraded',
      rtt_ms: peers.find((p) => p.peer === 'office-hub-1')?.rtt_ms ?? 21,
      hop_count: 1,
    },
    {
      source: 'laptop-main',
      target: 'office-hub-2',
      zone: 'office',
      kind: 'standby_failover',
      state: 'standby',
      rtt_ms: peers.find((p) => p.peer === 'office-hub-2')?.rtt_ms ?? 27,
      hop_count: 1,
    },
  ]

  const rttSamples = peers.map((p) => p.rtt_ms).filter((v): v is number => typeof v === 'number')
  const avgRtt =
    rttSamples.length > 0
      ? Math.round(rttSamples.reduce((sum, v) => sum + v, 0) / rttSamples.length)
      : null

  return {
    schema: 1,
    device_id: 'laptop-main',
    role: 'sed',
    listen_addr: null,
    allow_cross_zone_relay: false,
    local_node_state: 'ready',
    uds_active: true,
    updated_at_ms: nowMs,
    zones,
    peers,
    edges,
    recent_events: demoMeshEvents.map((ev) => ({ ...ev })),
    stats: {
      zone_count: zones.length,
      peer_count: peers.length,
      connected_count: peers.filter((p) => p.state === 'ws_connected').length,
      standby_count: peers.filter((p) => p.state === 'standby').length,
      sleeping_count: peers.filter((p) => p.state === 'ws_sleeping').length,
      outbox_total: peers.reduce((sum, p) => sum + p.outbox_depth, 0),
      avg_rtt_ms: avgRtt,
    },
  }
}

export function buildDemoQuotaHibernation(
  active: boolean,
  nowMs = Date.now(),
): QuotaHibernationStatus {
  if (!active) {
    return {
      schema: 1,
      active: false,
      since_ms: 0,
      updated_at_ms: nowMs,
      reason: null,
      email_masked: null,
      plan_tier: null,
      gemini_reset_at_ms: null,
      claude_reset_at_ms: null,
      earliest_reset_at_ms: null,
      paused_sessions: 0,
      last_woke_at_ms: null,
    }
  }
  return {
    schema: 1,
    active: true,
    since_ms: DEMO_HIBERNATE_SINCE_MS,
    updated_at_ms: nowMs,
    reason: 'all_model_families_exhausted',
    email_masked: 'l*****11@example.com',
    plan_tier: 'Google AI Ultra',
    gemini_reset_at_ms: DEMO_GEMINI_RESET_MS,
    claude_reset_at_ms: DEMO_CLAUDE_RESET_MS,
    earliest_reset_at_ms: DEMO_GEMINI_RESET_MS,
    paused_sessions: 3,
    last_woke_at_ms: null,
  }
}

const DEMO_DREAM_HOUR_MS = 3_600_000

const DEFAULT_DEMO_DREAM_CONFIG: DreamConfig = {
  enabled: true,
  window_start_hour: 2,
  window_end_hour: 6,
  min_idle_mins: 25,
  min_interval_hours: 20,
  deliver_digest: true,
  modules: {
    memory_space: true,
    slack_voice: true,
    colleagues: true,
    fleet_ops: true,
  },
}

let demoDreamConfig: DreamConfig = {
  ...DEFAULT_DEMO_DREAM_CONFIG,
  modules: { ...DEFAULT_DEMO_DREAM_CONFIG.modules },
}

let demoDreamRuns: DreamReport[] = [
  {
    run_id: 'dream-20261217-0318',
    started_at_ms: DEMO_NOW_MS - 6 * DEMO_DREAM_HOUR_MS,
    finished_at_ms: DEMO_NOW_MS - 6 * DEMO_DREAM_HOUR_MS + 42_000,
    trigger: 'scheduled',
    mode: 'hybrid',
    status: 'completed',
    dry_run: false,
    modules: [
      {
        module: 'memory_space',
        enabled: true,
        findings_count: 2,
        actions_count: 2,
        summary: '归并 2 条重复的网关排障笔记，清理 3 份过期临时草稿并完成索引校准。',
        highlights: ['记忆核心占用率从 68% 降至 61%', '清理 14 天前已合入的临时交付草稿'],
      },
      {
        module: 'slack_voice',
        enabled: true,
        findings_count: 1,
        actions_count: 0,
        summary: '抽检近 24 小时 18 条回复，语气与隐私边界全部达标，发现 1 处长列表可更精简。',
        highlights: ['零内部路径或工具名泄漏'],
      },
      {
        module: 'colleagues',
        enabled: true,
        findings_count: 1,
        actions_count: 1,
        summary: '为 1 位新协作同事补齐了时区与偏好语言标签，温和微调了 1 条沟通风格备注。',
        highlights: ['核心协作同事语言/时区补全率达到 100%'],
      },
      {
        module: 'fleet_ops',
        enabled: true,
        findings_count: 0,
        actions_count: 0,
        summary: '机队会话与 5 项巡检整体平稳，近 24 小时无重复异常告警。',
      },
    ],
    actions_applied: [
      '归并 2 条重复的网关超时排障记忆并刷新本地检索索引',
      '清理 3 份过期临时草稿，释放空间缓存',
      '补齐 1 位活跃同事的语言与时区标签',
    ],
    proposals_created: ['将「网关退避重试 3 步检查」沉淀为可复用自学习技能草稿'],
    digest_markdown: [
      '昨晚趁空闲顺手把我这边整理了一下：',
      '- **记忆与空间整理**：归并了 2 条重复的网关排障笔记，清理了 3 份过期临时草稿，索引保持紧凑。',
      '- **Slack 表达复盘**：抽检近 24 小时 18 条回复，结论先行和隐私边界都很稳，下次遇到长清单我会再压短一点。',
      '- **同事画像演进**：帮 1 位常协作同事补齐了语言与时区标签，方便跨时区安排沟通。',
      '- **待你拍板的进化建议**（1 项）：把这周反复用到的「网关退避重试 3 步检查」整理成一条轻量技能草稿，等你抽空看一眼。',
    ].join('\n'),
    digest_delivered: true,
  },
  {
    run_id: 'dream-20261216-0912',
    started_at_ms: DEMO_NOW_MS - 30 * DEMO_DREAM_HOUR_MS,
    finished_at_ms: DEMO_NOW_MS - 30 * DEMO_DREAM_HOUR_MS + 3_200,
    trigger: 'manual',
    mode: 'deterministic_only',
    status: 'completed',
    dry_run: false,
    modules: [
      {
        module: 'memory_space',
        enabled: true,
        findings_count: 1,
        actions_count: 1,
        summary: '完成本地记忆索引体检并清理 1 份过期缓存。',
      },
      {
        module: 'slack_voice',
        enabled: true,
        findings_count: 0,
        actions_count: 0,
        summary: '近 24 小时回复表达干净简洁，未发现偏离。',
      },
      {
        module: 'colleagues',
        enabled: true,
        findings_count: 0,
        actions_count: 0,
        summary: '同事基础档案完整，暂无待补字段。',
      },
      {
        module: 'fleet_ops',
        enabled: true,
        findings_count: 1,
        actions_count: 0,
        summary: '记录到 1 次短时会话卡顿，已自动恢复无需人工介入。',
      },
    ],
    actions_applied: ['清理 1 份过期索引缓存并校验空间健康度'],
    proposals_created: [],
    digest_markdown:
      '刚手动快扫了一圈记忆、表达、同事档案和机队健康度：清理了 1 份过期缓存，记录到 1 次已自愈的会话短时卡顿，整体一切正常。',
    digest_delivered: false,
  },
]

let demoDreamState: DreamState = {
  last_run_at_ms: demoDreamRuns[0]!.started_at_ms,
  last_run_id: demoDreamRuns[0]!.run_id,
  last_status: 'completed',
  last_trigger: 'scheduled',
  consecutive_failures: 0,
  total_runs: 14,
  pending_digest_run_id: null,
}

function clampDemoInt(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min
  return Math.max(min, Math.min(max, Math.round(value)))
}

function isDemoHourInWindow(hour: number, start: number, end: number): boolean {
  if (start === end) return true
  if (start < end) return hour >= start && hour < end
  return hour >= start || hour < end
}

function computeDemoDreamEligibility(cfg: DreamConfig, state: DreamState): DreamEligibility {
  if (!cfg.enabled) {
    return { eligible: false, reason: 'dream_disabled', next_eligible_at_ms: null }
  }
  const now = Date.now()
  const localHour = new Date(now).getHours()
  if (!isDemoHourInWindow(localHour, cfg.window_start_hour, cfg.window_end_hour)) {
    const hh = (n: number) => String(n).padStart(2, '0')
    return {
      eligible: false,
      reason: `outside_window_${hh(cfg.window_start_hour)}:00-${hh(cfg.window_end_hour)}:00`,
      next_eligible_at_ms: null,
    }
  }
  if (state.last_run_at_ms !== null) {
    const nextAt = state.last_run_at_ms + cfg.min_interval_hours * DEMO_DREAM_HOUR_MS
    if (now < nextAt) {
      return { eligible: false, reason: 'interval_not_elapsed', next_eligible_at_ms: nextAt }
    }
  }
  return { eligible: true, reason: 'ready', next_eligible_at_ms: null }
}

function cloneDreamReport(r: DreamReport): DreamReport {
  return {
    ...r,
    modules: r.modules.map((m) => ({
      ...m,
      ...(m.highlights ? { highlights: [...m.highlights] } : {}),
    })),
    actions_applied: [...r.actions_applied],
    proposals_created: [...r.proposals_created],
  }
}

let demoTeamNodes: TeamSessionNode[] = [
  {
    slot_id: '01JMT001GATEWAY',
    session_id: 'ses-gateway-01',
    name: 'api-gateway',
    agent: 'claude',
    cwd: '~/workspace/api-gateway',
    status: 'running',
    busy: true,
    attention: null,
    enrolled: true,
    parent_slot_id: null,
    org_role: 'leader',
    team_group: 'core-gateway',
    org_rev: 4,
    injected_rev: 4,
    prompt_synced: true,
    subordinate_count: 2,
    peer_count: 1,
    idle_for_secs: 0,
    last_active_at_ms: DEMO_NOW_MS - 12_000,
  },
  {
    slot_id: '01JMT002RETRY',
    session_id: 'ses-retry-02',
    name: 'gateway-retry',
    agent: 'agy',
    cwd: '~/workspace/api-gateway',
    status: 'running',
    busy: true,
    attention: null,
    enrolled: true,
    parent_slot_id: '01JMT001GATEWAY',
    org_role: 'worker',
    team_group: 'core-gateway',
    org_rev: 2,
    injected_rev: 2,
    prompt_synced: true,
    subordinate_count: 0,
    peer_count: 1,
    idle_for_secs: 0,
    last_active_at_ms: DEMO_NOW_MS - 25_000,
  },
  {
    slot_id: '01JMT003TESTS',
    session_id: 'ses-tests-03',
    name: 'gateway-tests',
    agent: 'claude',
    cwd: '~/workspace/api-gateway',
    status: 'running',
    busy: false,
    attention: null,
    enrolled: true,
    parent_slot_id: '01JMT001GATEWAY',
    org_role: 'reviewer',
    team_group: 'core-gateway',
    org_rev: 2,
    injected_rev: 2,
    prompt_synced: true,
    subordinate_count: 0,
    peer_count: 1,
    idle_for_secs: 185,
    last_active_at_ms: DEMO_NOW_MS - 185_000,
  },
  {
    slot_id: '01JMT004DIGEST',
    session_id: 'ses-digest-04',
    name: 'ops-digest',
    agent: 'claude',
    cwd: '~/workspace/ops-metrics',
    status: 'running',
    busy: false,
    attention: '等你确认晚报发布窗口',
    enrolled: true,
    parent_slot_id: null,
    org_role: 'watchdog',
    team_group: 'ops-sre',
    org_rev: 3,
    injected_rev: 2,
    prompt_synced: false,
    subordinate_count: 0,
    peer_count: 1,
    idle_for_secs: 42,
    last_active_at_ms: DEMO_NOW_MS - 42_000,
  },
  {
    slot_id: '01JMT005AUDIT',
    session_id: 'ses-audit-05',
    name: 'sec-audit',
    agent: 'agy',
    cwd: '~/workspace/security-review',
    status: 'interrupted',
    busy: false,
    attention: null,
    enrolled: true,
    parent_slot_id: null,
    org_role: 'reviewer',
    team_group: 'security',
    org_rev: 1,
    injected_rev: 1,
    prompt_synced: true,
    subordinate_count: 0,
    peer_count: 0,
    idle_for_secs: 1420,
    last_active_at_ms: DEMO_NOW_MS - 1_420_000,
  },
  {
    slot_id: '01JMT006LEGACY',
    session_id: 'ses-legacy-06',
    name: 'legacy-hotfix',
    agent: 'claude',
    cwd: '~/workspace/docs-site',
    status: 'running',
    busy: false,
    attention: null,
    enrolled: false,
    parent_slot_id: null,
    org_role: null,
    team_group: 'docs-site',
    org_rev: 0,
    injected_rev: 0,
    prompt_synced: false,
    subordinate_count: 0,
    peer_count: 0,
    idle_for_secs: 310,
    last_active_at_ms: DEMO_NOW_MS - 310_000,
  },
]

let demoTeamLinks: TeamPeerLink[] = [
  {
    from_slot_id: '01JMT001GATEWAY',
    to_slot_id: '01JMT004DIGEST',
    kind: 'collaborates_with',
    note: '同步网关指标与发布窗口',
    created_at_ms: DEMO_NOW_MS - 3_600_000,
  },
  {
    from_slot_id: '01JMT002RETRY',
    to_slot_id: '01JMT003TESTS',
    kind: 'peer',
    note: '补丁与回归用例联动',
    created_at_ms: DEMO_NOW_MS - 1_800_000,
  },
]

const DEMO_SLACK_CHANNELS: TeamSlackChannel[] = [
  {
    channel_id: 'C001',
    name: '#eng-release',
    worker_active: true,
    confidentiality: 'strict',
    bound_colleague_ids: ['U001', 'U002', 'U003'],
  },
  {
    channel_id: 'C002',
    name: '#ops-alerts',
    worker_active: false,
    confidentiality: 'strict',
    bound_colleague_ids: ['U001', 'U004'],
  },
]

let demoSlackColleagues: TeamSlackColleague[] = [
  {
    uid: 'U001',
    name: 'Alex Chen',
    initials: 'AC',
    member_kind: 'human',
    is_owner: true,
    is_whitelisted: true,
    followed: false,
    dm_locked: false,
    avatar_url: null,
    has_avatar: false,
    channels: ['#eng-release', '#ops-alerts'],
  },
  {
    uid: 'U002',
    name: 'Maya Lin',
    initials: 'ML',
    member_kind: 'human',
    is_owner: false,
    is_whitelisted: true,
    followed: true,
    dm_locked: true,
    avatar_url: null,
    has_avatar: false,
    channels: ['#eng-release'],
  },
  {
    uid: 'U003',
    name: 'Release-Bot',
    initials: 'RB',
    member_kind: 'agent',
    is_owner: false,
    is_whitelisted: true,
    followed: true,
    dm_locked: true,
    avatar_url: null,
    has_avatar: false,
    channels: ['#eng-release'],
  },
  {
    uid: 'U004',
    name: 'Sam Wu',
    initials: 'SW',
    member_kind: 'human',
    is_owner: false,
    is_whitelisted: false,
    followed: false,
    dm_locked: true,
    avatar_url: null,
    has_avatar: false,
    channels: ['#ops-alerts'],
  },
]

const demoFollowedSet = new Set<string>(['U002', 'U003'])

const DEMO_KNOWN_TZ_OFFSETS: Readonly<Record<string, number>> = {
  UTC: 0,
  'Etc/UTC': 0,
  GMT: 0,
  'Europe/London': 0,
  'Europe/Paris': 3600,
  'Europe/Berlin': 3600,
  'Europe/Amsterdam': 3600,
  'Europe/Zurich': 3600,
  'Europe/Helsinki': 2 * 3600,
  'Europe/Athens': 2 * 3600,
  'Europe/Moscow': 3 * 3600,
  'Asia/Riyadh': 3 * 3600,
  'Asia/Dubai': 4 * 3600,
  'Asia/Kolkata': 5 * 3600 + 1800,
  'Asia/Calcutta': 5 * 3600 + 1800,
  'Asia/Bangkok': 7 * 3600,
  'Asia/Ho_Chi_Minh': 7 * 3600,
  'Asia/Jakarta': 7 * 3600,
  'Asia/Shanghai': 8 * 3600,
  'Asia/Chongqing': 8 * 3600,
  'Asia/Hong_Kong': 8 * 3600,
  'Asia/Taipei': 8 * 3600,
  'Asia/Singapore': 8 * 3600,
  'Asia/Kuala_Lumpur': 8 * 3600,
  'Asia/Manila': 8 * 3600,
  'Australia/Perth': 8 * 3600,
  'Asia/Tokyo': 9 * 3600,
  'Asia/Seoul': 9 * 3600,
  'Australia/Sydney': 10 * 3600,
  'Australia/Melbourne': 10 * 3600,
  'Pacific/Auckland': 12 * 3600,
  'America/Los_Angeles': -8 * 3600,
  'America/Vancouver': -8 * 3600,
  'US/Pacific': -8 * 3600,
  'America/Denver': -7 * 3600,
  'US/Mountain': -7 * 3600,
  'America/Chicago': -6 * 3600,
  'US/Central': -6 * 3600,
  'America/New_York': -5 * 3600,
  'America/Toronto': -5 * 3600,
  'US/Eastern': -5 * 3600,
  'America/Sao_Paulo': -3 * 3600,
}

function inferDemoTzOffsetSecs(tz: string | null | undefined): number | null {
  if (!tz) return null
  const trimmed = tz.trim()
  if (!trimmed) return null
  if (Object.prototype.hasOwnProperty.call(DEMO_KNOWN_TZ_OFFSETS, trimmed)) {
    return DEMO_KNOWN_TZ_OFFSETS[trimmed]!
  }
  const upper = trimmed.toUpperCase()
  const rest = upper.startsWith('UTC')
    ? upper.slice(3)
    : upper.startsWith('GMT')
      ? upper.slice(3)
      : null
  if (rest === null) return null
  if (rest === '') return 0
  const m = /^([+-])(\d{1,2})(?::(\d{2}))?$/.exec(rest)
  if (!m) return null
  const sign = m[1] === '-' ? -1 : 1
  const hours = Number.parseInt(m[2]!, 10)
  const mins = m[3] ? Number.parseInt(m[3], 10) : 0
  if (hours > 14 || mins > 59) return null
  return sign * (hours * 3600 + mins * 60)
}

function formatDemoUtcOffset(offsetSecs: number): string {
  if (offsetSecs === 0) return 'UTC'
  const sign = offsetSecs >= 0 ? '+' : '-'
  const abs = Math.abs(offsetSecs)
  const h = Math.floor(abs / 3600)
  const m = Math.floor((abs % 3600) / 60)
  return m === 0 ? `UTC${sign}${h}` : `UTC${sign}${h}:${String(m).padStart(2, '0')}`
}

function computeDemoLocalTime(
  tzOffsetSecs: number | null | undefined,
  timezone: string | null | undefined,
  nowUnixSecs = Math.floor(Date.now() / 1000),
): ContactLocalTime | null {
  const offset = tzOffsetSecs ?? inferDemoTzOffsetSecs(timezone)
  if (offset === null || offset === undefined) return null
  const secsInDay = (((nowUnixSecs + offset) % 86400) + 86400) % 86400
  const hour = Math.floor(secsInDay / 3600)
  const minute = Math.floor((secsInDay % 3600) / 60)
  const minsTotal = hour * 60 + minute
  const period =
    minsTotal >= 9 * 60 && minsTotal < 19 * 60
      ? 'working'
      : minsTotal >= 19 * 60 && minsTotal < 22 * 60 + 30
        ? 'evening'
        : 'off_hours'
  return {
    hhmm: `${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`,
    offset_label: formatDemoUtcOffset(offset),
    period,
    hour,
  }
}

function normalizeDemoLanguage(raw: string): string | null {
  const trimmed = raw.trim()
  if (!trimmed || trimmed.length > 24) return null
  const lower = trimmed.toLowerCase()
  const map: Record<string, string> = {
    zh: 'zh',
    'zh-cn': 'zh',
    zh_cn: 'zh',
    chinese: 'zh',
    中文: 'zh',
    简体中文: 'zh',
    'zh-tw': 'zh-TW',
    zh_tw: 'zh-TW',
    'zh-hk': 'zh-TW',
    繁体中文: 'zh-TW',
    繁體: 'zh-TW',
    en: 'en',
    'en-us': 'en',
    'en-gb': 'en',
    english: 'en',
    英文: 'en',
    英语: 'en',
    ja: 'ja',
    jp: 'ja',
    japanese: 'ja',
    日本語: 'ja',
    日文: 'ja',
    日语: 'ja',
    ko: 'ko',
    kr: 'ko',
    korean: 'ko',
    한국어: 'ko',
    韩文: 'ko',
    韩语: 'ko',
    fr: 'fr',
    french: 'fr',
    法语: 'fr',
    de: 'de',
    german: 'de',
    德语: 'de',
    es: 'es',
    spanish: 'es',
    西班牙语: 'es',
  }
  if (map[lower]) return map[lower]!
  return /^[a-zA-Z0-9_-]+$/.test(trimmed) ? trimmed : null
}

function normalizeDemoMbti(raw: string): string | null {
  const up = raw.trim().toUpperCase().replaceAll('_', '-')
  if (!up) return null
  const match = /^([IE][NS][FT][JP])(?:-(A|T))?$/.exec(up)
  if (!match) return null
  return match[2] ? `${match[1]}-${match[2]}` : match[1]!
}

function normalizeDemoTags(tags: readonly string[]): string[] {
  const out: string[] = []
  for (const raw of tags) {
    const cleaned = raw.replace(/[\r\n,]/g, ' ').trim().slice(0, 32).trim()
    if (!cleaned) continue
    if (!out.some((item) => item.toLowerCase() === cleaned.toLowerCase())) {
      out.push(cleaned)
      if (out.length >= 16) break
    }
  }
  return out
}

function computeMissingRequiredTags(
  language: string | null | undefined,
  timezone: string | null | undefined,
): ContactRequiredTag[] {
  const missing: ContactRequiredTag[] = []
  if (!language?.trim()) missing.push('language')
  if (!timezone?.trim()) missing.push('timezone')
  return missing
}

const DEMO_COLLEAGUE_SEED: ContactColleague[] = [
  {
    uid: 'U001',
    name: 'Alex Chen',
    username: 'alex.chen',
    slack_team: 'demo-workspace',
    member_kind: 'human',
    is_owner: true,
    is_whitelisted: true,
    followed: false,
    dm_locked: false,
    has_avatar: false,
    avatar_url: null,
    initials: 'AC',
    role: '后端架构',
    primary_channel: '#eng-release',
    last_seen: '12 分钟前',
    activity_7d: [2, 4, 3, 5, 6, 4, 7],
    has_private_notes: true,
    public_summary: '关注发布稳定性与回滚手册',
    language: 'zh',
    timezone: 'Asia/Shanghai',
    tz_offset_secs: 8 * 3600,
    presence: 'active',
    presence_updated_at: '2026-12-17T04:50:00Z',
    status_emoji: ':laptop:',
    status_text: '深度架构评审中',
    mbti: 'INTJ-A',
    mbti_confidence: 'confirmed',
    mbti_notes: '偏爱结论先行、直接列出权衡项与实测数据',
    tags: ['决策人', '开发', 'backend'],
  },
  {
    uid: 'U002',
    name: 'Maya Lin',
    username: 'maya.lin',
    slack_team: 'demo-workspace',
    member_kind: 'human',
    is_owner: false,
    is_whitelisted: true,
    followed: true,
    dm_locked: true,
    has_avatar: false,
    avatar_url: null,
    initials: 'ML',
    role: '设计负责人',
    primary_channel: '#eng-release',
    last_seen: '1 小时前',
    activity_7d: [1, 3, 5, 4, 3, 6, 5],
    has_private_notes: true,
    public_summary: '关注原型还原度与视觉一致性',
    language: 'zh',
    timezone: 'Asia/Tokyo',
    tz_offset_secs: 9 * 3600,
    presence: 'active',
    presence_updated_at: '2026-12-17T04:42:00Z',
    status_emoji: ':art:',
    status_text: '视觉走查中',
    mbti: 'INFJ-A',
    mbti_confidence: 'high',
    mbti_notes: '重视交互语义与细节一致性，沟通细腻',
    tags: ['设计', 'design-system'],
  },
  {
    uid: 'U003',
    name: 'Release-Bot',
    username: 'release.bot',
    slack_team: 'demo-workspace',
    member_kind: 'agent',
    is_owner: false,
    is_whitelisted: true,
    followed: true,
    dm_locked: true,
    has_avatar: false,
    avatar_url: null,
    initials: 'RB',
    role: '发布协作 Agent',
    primary_channel: '#eng-release',
    last_seen: '28 分钟前',
    activity_7d: [3, 2, 4, 4, 5, 3, 6],
    has_private_notes: false,
    public_summary: '在 #eng-release 协助同步构建产物与回归检查状态',
    language: 'en',
    timezone: 'UTC',
    tz_offset_secs: 0,
    presence: 'active',
    presence_updated_at: '2026-12-17T04:52:00Z',
    status_emoji: null,
    status_text: null,
    mbti: null,
    mbti_confidence: null,
    mbti_notes: null,
    tags: ['agent:worker', 'release'],
  },
  {
    uid: 'U004',
    name: 'Sam Wu',
    username: 'sam.wu',
    slack_team: 'demo-workspace',
    member_kind: 'human',
    is_owner: false,
    is_whitelisted: false,
    followed: false,
    dm_locked: true,
    has_avatar: false,
    avatar_url: null,
    initials: 'SW',
    role: '值班 SRE',
    primary_channel: '#ops-alerts',
    last_seen: '3 小时前',
    activity_7d: [0, 1, 2, 1, 3, 2, 2],
    has_private_notes: false,
    public_summary: '负责夜间告警分诊与故障升级协调',
    language: 'en',
    timezone: 'America/Los_Angeles',
    tz_offset_secs: -8 * 3600,
    presence: 'away',
    presence_updated_at: '2026-12-17T03:10:00Z',
    status_emoji: ':crescent_moon:',
    status_text: '值班轮休中',
    mbti: 'ISTJ-T',
    mbti_confidence: 'medium',
    mbti_notes: '回复简短偏清单式，关注确定性恢复步骤',
    tags: ['sre', 'oncall'],
  },
  {
    uid: 'U005',
    name: 'Elena Ross',
    username: 'elena.ross',
    slack_team: 'demo-workspace',
    member_kind: 'human',
    is_owner: false,
    is_whitelisted: true,
    followed: false,
    dm_locked: true,
    has_avatar: false,
    avatar_url: null,
    initials: 'ER',
    role: '产品经理',
    primary_channel: '#eng-release',
    last_seen: '45 分钟前',
    activity_7d: [2, 2, 4, 3, 4, 2, 5],
    has_private_notes: false,
    public_summary: '负责迭代优先级排期与发布验收同步',
    language: 'en',
    timezone: 'America/New_York',
    tz_offset_secs: -5 * 3600,
    presence: 'active',
    presence_updated_at: '2026-12-17T04:40:00Z',
    status_emoji: null,
    status_text: null,
    mbti: 'ENFP-A',
    mbti_confidence: 'low',
    mbti_notes: '初步互动观察：发散快，偏好可视化原型对齐',
    tags: ['产品', 'roadmap'],
  },
  {
    uid: 'U006',
    name: 'QA-Sentinel',
    username: 'qa.sentinel',
    slack_team: 'demo-workspace',
    member_kind: 'agent',
    is_owner: false,
    is_whitelisted: false,
    followed: false,
    dm_locked: true,
    has_avatar: false,
    avatar_url: null,
    initials: 'QS',
    role: '回归巡检 Agent',
    primary_channel: '#ops-alerts',
    last_seen: '2 小时前',
    activity_7d: [1, 1, 2, 3, 2, 3, 4],
    has_private_notes: false,
    public_summary: '自动汇总端到端回归测试与接口稳定性基线',
    language: 'zh',
    timezone: null,
    tz_offset_secs: null,
    presence: 'active',
    presence_updated_at: '2026-12-17T04:15:00Z',
    status_emoji: null,
    status_text: null,
    mbti: null,
    mbti_confidence: null,
    mbti_notes: null,
    tags: ['agent:watcher', 'qa'],
  },
  {
    uid: 'U007',
    name: 'Devon Park',
    username: 'devon.park',
    slack_team: 'demo-workspace',
    member_kind: 'human',
    is_owner: false,
    is_whitelisted: false,
    followed: false,
    dm_locked: true,
    has_avatar: false,
    avatar_url: null,
    initials: 'DP',
    role: '前端工程师',
    primary_channel: '#eng-release',
    last_seen: '4 小时前',
    activity_7d: [1, 2, 1, 2, 2, 1, 3],
    has_private_notes: false,
    public_summary: '负责控制台组件库、交互性能与无障碍适配',
    language: null,
    timezone: null,
    tz_offset_secs: null,
    presence: 'offline',
    presence_updated_at: null,
    status_emoji: null,
    status_text: null,
    mbti: null,
    mbti_confidence: null,
    mbti_notes: null,
    tags: ['开发', 'frontend'],
  },
  {
    uid: 'U008',
    name: 'Noah Kim',
    username: 'noah.kim',
    slack_team: 'demo-workspace',
    member_kind: 'human',
    is_owner: false,
    is_whitelisted: false,
    followed: false,
    dm_locked: true,
    has_avatar: false,
    avatar_url: null,
    initials: 'NK',
    role: '安全工程师',
    primary_channel: '#ops-alerts',
    last_seen: '昨天',
    activity_7d: [0, 1, 1, 0, 2, 1, 1],
    has_private_notes: false,
    public_summary: '负责依赖安全审计、权限最小化与出站脱敏复核',
    language: 'ko',
    timezone: 'Asia/Seoul',
    tz_offset_secs: 9 * 3600,
    presence: 'away',
    presence_updated_at: '2026-12-16T14:20:00Z',
    status_emoji: null,
    status_text: null,
    mbti: 'INTP-A',
    mbti_confidence: 'confirmed',
    mbti_notes: '关注威胁模型与边界条件，偏好精确规范',
    tags: ['security', 'audit'],
  },
]

let demoColleagues: ContactColleague[] = DEMO_COLLEAGUE_SEED.map((c) => ({
  ...c,
  activity_7d: [...c.activity_7d],
  tags: [...(c.tags ?? [])],
}))

function hydrateDemoColleague(c: ContactColleague): ContactColleague {
  const tzOffset = c.tz_offset_secs ?? inferDemoTzOffsetSecs(c.timezone)
  const localTime = computeDemoLocalTime(tzOffset, c.timezone)
  return {
    ...c,
    followed: c.is_owner ? false : demoFollowedSet.has(c.uid),
    activity_7d: [...c.activity_7d],
    tz_offset_secs: tzOffset,
    local_time: localTime,
    tags: [...(c.tags ?? [])],
    missing_required_tags: computeMissingRequiredTags(c.language, c.timezone),
  }
}

const DEMO_CHANNEL_ROLES: Record<string, { members: string[]; reviewers: string[] }> = {
  C001: { members: ['U002', 'U003'], reviewers: ['U005'] },
  C002: { members: ['U004'], reviewers: ['U006'] },
  C003: { members: ['U002'], reviewers: [] },
  C004: { members: [], reviewers: [] },
}

const DEMO_CHANNEL_MEMBER_POOL: Record<string, ChannelMemberInfo> = {
  U001: {
    uid: 'U001',
    name: 'Alex Chen',
    username: 'alex.chen',
    initials: 'AC',
    member_kind: 'human',
    is_owner: true,
    role: '后端架构',
    has_avatar: false,
    avatar_url: null,
  },
  U002: {
    uid: 'U002',
    name: 'Maya Lin',
    username: 'maya.lin',
    initials: 'ML',
    member_kind: 'human',
    is_owner: false,
    role: '设计负责人',
    has_avatar: false,
    avatar_url: null,
  },
  U003: {
    uid: 'U003',
    name: 'Release-Bot',
    username: 'release.bot',
    initials: 'RB',
    member_kind: 'agent',
    is_owner: false,
    role: '发布协作 Agent',
    has_avatar: false,
    avatar_url: null,
  },
  U004: {
    uid: 'U004',
    name: 'Sam Wu',
    username: 'sam.wu',
    initials: 'SW',
    member_kind: 'human',
    is_owner: false,
    role: '值班 SRE',
    has_avatar: false,
    avatar_url: null,
  },
  U005: {
    uid: 'U005',
    name: 'Elena Ross',
    username: 'elena.ross',
    initials: 'ER',
    member_kind: 'human',
    is_owner: false,
    role: '产品经理',
    has_avatar: false,
    avatar_url: null,
  },
  U006: {
    uid: 'U006',
    name: 'QA-Sentinel',
    username: 'qa.sentinel',
    initials: 'QS',
    member_kind: 'agent',
    is_owner: false,
    role: '回归巡检 Agent',
    has_avatar: false,
    avatar_url: null,
  },
  U007: {
    uid: 'U007',
    name: 'Devon Park',
    username: 'devon.park',
    initials: 'DP',
    member_kind: 'human',
    is_owner: false,
    role: '前端工程师',
    has_avatar: false,
    avatar_url: null,
  },
  U008: {
    uid: 'U008',
    name: 'Noah Kim',
    username: 'noah.kim',
    initials: 'NK',
    member_kind: 'human',
    is_owner: false,
    role: '安全工程师',
    has_avatar: false,
    avatar_url: null,
  },
}

function demoMembersByIds(ids: readonly string[]): ChannelMemberInfo[] {
  return ids
    .map((id) => DEMO_CHANNEL_MEMBER_POOL[id])
    .filter((m): m is ChannelMemberInfo => Boolean(m))
    .map((m) => ({ ...m }))
}

function recomputeDemoTeamTopology(): TeamTopologyResponse {
  const nodes = demoTeamNodes.map((n) => {
    const subordinate_count = demoTeamNodes.filter(
      (c) => c.enrolled && c.parent_slot_id === n.slot_id,
    ).length
    const peer_count = demoTeamLinks.filter(
      (l) => l.from_slot_id === n.slot_id || l.to_slot_id === n.slot_id,
    ).length
    return {
      ...n,
      subordinate_count,
      peer_count,
      prompt_synced: n.enrolled && n.org_rev > 0 && n.injected_rev >= n.org_rev,
    }
  })

  const managed = nodes.filter((n) => n.enrolled).length
  const unmanaged = nodes.length - managed
  const activeCutoff = Date.now() - 3 * 24 * 60 * 60 * 1000
  const active = nodes.filter(
    (n) =>
      (n.last_active_at_ms > 0 && n.last_active_at_ms >= activeCutoff) ||
      (n.status === 'running' && (n.busy || Boolean(n.attention))),
  ).length
  const running = nodes.filter((n) => n.status === 'running').length
  const busy = nodes.filter((n) => n.status === 'running' && n.busy).length
  const waiting = nodes.filter(
    (n) => n.status === 'running' && (!n.busy || Boolean(n.attention)),
  ).length
  const interrupted = nodes.filter((n) => n.status === 'interrupted').length
  const slack_humans = demoSlackColleagues.filter((c) => c.member_kind === 'human').length
  const slack_agents = demoSlackColleagues.filter((c) => c.member_kind === 'agent').length

  return {
    host_mode: true,
    auto_enroll: false,
    dm_policy: 'owner_only_deflect',
    owner: {
      uid: 'U001',
      name: 'Alex Chen',
      initials: 'AC',
      avatar_url: null,
      has_avatar: false,
    },
    moss_kube: {
      name: 'Moss',
      avatar_url: '/api/v1/identity/avatar',
      has_avatar: false,
      backend: 'claude',
      mode: 'host',
      running: true,
      slack_team: 'demo-workspace',
      active_workers: busy,
    },
    nodes,
    links: demoTeamLinks.map((l) => ({ ...l })),
    slack_channels: DEMO_SLACK_CHANNELS.map((c) => ({
      ...c,
      bound_colleague_ids: [...c.bound_colleague_ids],
    })),
    slack_colleagues: demoSlackColleagues.map((c) => ({
      ...c,
      followed: !c.is_owner && demoFollowedSet.has(c.uid),
      channels: [...c.channels],
    })),
    stats: {
      total: nodes.length,
      managed,
      unmanaged,
      active,
      running,
      busy,
      waiting,
      interrupted,
      slack_humans,
      slack_agents,
      channels: DEMO_SLACK_CHANNELS.length,
    },
  }
}

function wouldCreateDemoCycle(slotId: string, nextParent: string | null): boolean {
  if (!nextParent) return false
  if (nextParent === slotId) return true
  let cursor: string | null = nextParent
  const seen = new Set<string>([slotId])
  while (cursor) {
    if (seen.has(cursor)) return true
    seen.add(cursor)
    const found = demoTeamNodes.find((n) => n.slot_id === cursor)
    cursor = found?.parent_slot_id ?? null
  }
  return false
}

function computeCounts(items: TodoItem[]) {
  const backlog = items.filter((t) => t.column === 'backlog').length
  const doing = items.filter((t) => t.column === 'doing').length
  const review = items.filter((t) => t.column === 'review').length
  const done = items.filter((t) => t.column === 'done').length
  return { backlog, doing, review, done, total: items.length }
}

const DEMO_TEXT_ENCODER = new TextEncoder()
const DEMO_TEXT_DECODER = new TextDecoder('utf-8')
const DEMO_BINARY_EXT_RE =
  /\.(png|jpe?g|webp|gif|avif|bmp|ico|pdf|zip|gz|tar|mp4|mov|webm|mp3|wav|m4a|bin)$/i

function buildDemoSvgDataUri(title: string, subtitle: string, metric: string): string {
  const svg = [
    '<svg xmlns="http://www.w3.org/2000/svg" width="960" height="560" viewBox="0 0 960 560">',
    '<rect width="960" height="560" rx="20" fill="rgb(248 249 251)"/>',
    '<rect x="36" y="36" width="888" height="488" rx="16" fill="rgb(255 255 255)" stroke="rgb(229 231 235)" stroke-width="2"/>',
    `<text x="72" y="106" font-family="-apple-system,BlinkMacSystemFont,sans-serif" font-size="26" font-weight="700" fill="rgb(24 24 27)">${title}</text>`,
    `<text x="72" y="142" font-family="-apple-system,BlinkMacSystemFont,sans-serif" font-size="16" fill="rgb(113 113 122)">${subtitle}</text>`,
    `<text x="72" y="210" font-family="ui-monospace,SFMono-Regular,monospace" font-size="44" font-weight="700" fill="rgb(13 148 136)">${metric}</text>`,
    '<path d="M72 420 L210 385 L348 398 L486 332 L624 345 L762 288 L880 264" fill="none" stroke="rgb(13 148 136)" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>',
    '<path d="M72 452 L210 436 L348 442 L486 410 L624 416 L762 392 L880 380" fill="none" stroke="rgb(99 102 241)" stroke-width="3" stroke-dasharray="8 8" stroke-linecap="round"/>',
    '</svg>',
  ].join('')
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`
}

const DEMO_SPACE_LARGE_LOG: string = (() => {
  const lines: string[] = [
    '# Gateway Retry Trace (Simulated Multi-Chunk Log)',
    '# Scope: media-inbox/20261207/gateway-trace.log',
  ]
  for (let i = 1; i <= 1650; i += 1) {
    const seq = String(i).padStart(4, '0')
    const min = String(Math.floor(i / 60) % 60).padStart(2, '0')
    const sec = String(i % 60).padStart(2, '0')
    const latency = 24 + ((i * 17) % 68)
    const level = i % 37 === 0 ? 'WARN' : 'INFO'
    const msg =
      level === 'WARN'
        ? `upstream=edge-pool-b status=503 retry_attempt=2/3 backoff_ms=420 jitter_pct=+14 trace_id=tr-${seq}`
        : `upstream=edge-pool-a status=200 route=/api/v1/sessions latency_ms=${latency} p95_ok=true trace_id=tr-${seq}`
    lines.push(`2026-12-07T08:${min}:${sec}Z ${level} gateway::router ${msg}`)
  }
  return lines.join('\n')
})()

const DEMO_SPACE_TEXT_FILES: Readonly<Record<string, string>> = {
  'outbox:20261206/scope-report.md': [
    '# Slack 17 项权限与无损降级自检报告',
    '',
    '本次巡检覆盖 **17 项 Bot Token 权限**、私聊审批链路与 Free 工作区 Canvas 降级上传，核心结论全部通过。',
    '',
    '## 巡检摘要',
    '',
    '| 检查项 | 状态 | 说明 |',
    '| --- | --- | --- |',
    '| `files:write` 上传附件 | 通过 | Free 工作区自动回退 `.md` 交付件 |',
    '| `chat:write` 线程回复 | 通过 | 线程内回传 3 行结论与交付链接 |',
    '| `users:read` 成员解析 | 通过 | 仅缓存公开昵称与时区元数据 |',
    '| 跨频道隔离门禁 | 通过 | 零私有路径与敏感凭据外泄 |',
    '',
    '## 检查清单',
    '',
    '- [x] 验证 `socket_mode` 断线重连后 3 秒内恢复订阅',
    '- [x] 验证 Free 工作区调用 Canvas API 时自动回退为 Markdown 附件',
    '- [x] 核对 `outbox/` 与 `media-inbox/` 路径越界拦截测试',
    '',
    '## 降级调度示例（TypeScript）',
    '',
    '```typescript',
    'export interface DeliveryPlan {',
    '  channel: string',
    '  preferCanvas: boolean',
    '  fallbackExt: ".md" | ".html"',
    '}',
    '',
    'export function resolveDeliveryMode(isPaidWorkspace: boolean, bytes: number): DeliveryPlan {',
    '  const preferCanvas = isPaidWorkspace && bytes <= 64_000',
    '  return {',
    '    channel: "#eng-release",',
    '    preferCanvas,',
    '    fallbackExt: preferCanvas ? ".html" : ".md",',
    '  }',
    '}',
    '```',
    '',
    '## Rust 侧 UTF-8 分块校验',
    '',
    '```rust',
    'pub fn clamp_chunk_window(max_bytes: usize) -> usize {',
    '    max_bytes.clamp(4 * 1024, 256 * 1024)',
    '}',
    '```',
    '',
    '> 备注：所有交付文件均保留在本地 `outbox/`，Web 控制台仅按需分段拉取文本预览。',
  ].join('\n'),

  'outbox:20261207/pr-284-audit.html': [
    '<!doctype html>',
    '<html lang="zh-CN">',
    '<head>',
    '  <meta charset="utf-8" />',
    '  <title>PR #284 依赖安全复核报告</title>',
    '  <style>',
    '    body { margin: 0; padding: 28px; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; background: oklch(0.985 0.004 80); color: oklch(0.24 0.01 250); line-height: 1.6; }',
    '    header { border-bottom: 1px solid oklch(0.9 0.008 80); padding-bottom: 14px; margin-bottom: 18px; }',
    '    h1 { margin: 0 0 6px; font-size: 18px; }',
    '    p { margin: 0 0 12px; color: oklch(0.48 0.01 250); font-size: 13px; }',
    '    .pill { display: inline-block; padding: 2px 10px; border-radius: 999px; background: oklch(0.94 0.04 150); color: oklch(0.42 0.1 150); font-size: 12px; font-weight: 600; }',
    '    .grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; margin: 16px 0; }',
    '    .card { background: oklch(1 0 0); border: 1px solid oklch(0.9 0.008 80); border-radius: 10px; padding: 14px; }',
    '    .label { font-size: 12px; color: oklch(0.5 0.01 250); }',
    '    .value { font-size: 20px; font-weight: 700; margin-top: 4px; }',
    '  </style>',
    '</head>',
    '<body>',
    '  <header>',
    '    <span class="pill">PASS · 0 高危残留</span>',
    '    <h1>PR #284 传递依赖安全复核报告</h1>',
    '    <p>已完成 SCA 扫描、锁文件比对与全量回归测试，所有门禁均为绿色。</p>',
    '  </header>',
    '  <section class="grid">',
    '    <div class="card"><div class="label">高危漏洞</div><div class="value">0</div></div>',
    '    <div class="card"><div class="label">更新依赖包</div><div class="value">4</div></div>',
    '    <div class="card"><div class="label">回归通过率</div><div class="value">100%</div></div>',
    '  </section>',
    '</body>',
    '</html>',
  ].join('\n'),

  'outbox:20261207/retry-backoff.rs': [
    '//! Exponential retry backoff with bounded jitter for gateway upstream calls.',
    '',
    'use std::time::Duration;',
    '',
    '#[derive(Debug, Clone, Copy, PartialEq, Eq)]',
    'pub struct RetryPolicy {',
    '    pub max_attempts: u32,',
    '    pub base_delay_ms: u64,',
    '    pub max_delay_ms: u64,',
    '}',
    '',
    'impl Default for RetryPolicy {',
    '    fn default() -> Self {',
    '        Self {',
    '            max_attempts: 3,',
    '            base_delay_ms: 200,',
    '            max_delay_ms: 1_600,',
    '        }',
    '    }',
    '}',
    '',
    'impl RetryPolicy {',
    '    /// Computes deterministic bounded backoff with ±20% jitter factor (`jitter_unit` in `-1.0..=1.0`).',
    '    pub fn next_delay(&self, attempt: u32, jitter_unit: f64) -> Option<Duration> {',
    '        if attempt == 0 || attempt > self.max_attempts {',
    '            return None;',
    '        }',
    '        let shift = attempt.saturating_sub(1).min(8);',
    '        let raw = self.base_delay_ms.saturating_mul(1_u64 << shift);',
    '        let capped = raw.min(self.max_delay_ms) as f64;',
    '        let jitter = jitter_unit.clamp(-1.0, 1.0) * 0.2;',
    '        let millis = (capped * (1.0 + jitter)).round().max(50.0) as u64;',
    '        Some(Duration::from_millis(millis))',
    '    }',
    '}',
  ].join('\n'),

  'inbox:20261207/gateway-trace.log': DEMO_SPACE_LARGE_LOG,

  'inbox:20261207/config-schema.ts': [
    'export interface SpacePreviewConfig {',
    '  initialChunkBytes: number',
    '  loadMoreChunkBytes: number',
    '  maxCachedFiles: number',
    '  highlightMaxChars: number',
    '}',
    '',
    'export const DEFAULT_SPACE_PREVIEW_CONFIG: Readonly<SpacePreviewConfig> = {',
    '  initialChunkBytes: 64 * 1024,',
    '  loadMoreChunkBytes: 128 * 1024,',
    '  maxCachedFiles: 24,',
    '  highlightMaxChars: 180_000,',
    '}',
    '',
    'export function clampChunkSize(requested?: number): number {',
    '  if (!requested || !Number.isFinite(requested)) {',
    '    return DEFAULT_SPACE_PREVIEW_CONFIG.initialChunkBytes',
    '  }',
    '  return Math.max(4 * 1024, Math.min(256 * 1024, Math.floor(requested)))',
    '}',
  ].join('\n'),

  'inbox:20261207/service-policy.json': JSON.stringify(
    {
      schema_version: 2,
      gateway: {
        retry_max_attempts: 3,
        base_backoff_ms: 200,
        jitter_ratio: 0.2,
        circuit_breaker_threshold: 5,
      },
      preview: {
        chunk_default_bytes: 65536,
        chunk_max_bytes: 262144,
        sandbox_html: true,
      },
      channels: ['#eng-release', '#ops-alerts'],
    },
    null,
    2,
  ),
}

function sliceDemoUtf8Chunk(
  fullText: string,
  requestedOffset = 0,
  requestedMaxBytes = 65_536,
): SpaceTextChunkResponse {
  const bytes = DEMO_TEXT_ENCODER.encode(fullText)
  const totalBytes = bytes.length
  const maxBytes = Math.max(4096, Math.min(262_144, Math.floor(requestedMaxBytes || 65_536)))
  const start = Math.max(0, Math.min(totalBytes, Math.floor(requestedOffset || 0)))

  if (start >= totalBytes) {
    return {
      content: '',
      offset: start,
      bytes_read: 0,
      next_offset: totalBytes,
      total_bytes: totalBytes,
      has_more: false,
      is_binary: false,
    }
  }

  let end = Math.min(totalBytes, start + maxBytes)
  // Step back if `end` lands in the middle of a multi-byte UTF-8 continuation sequence (10xxxxxx).
  while (end > start && end < totalBytes && (bytes[end]! & 0b1100_0000) === 0b1000_0000) {
    end -= 1
  }
  const chunkSlice = bytes.subarray(start, end)
  return {
    content: DEMO_TEXT_DECODER.decode(chunkSlice),
    offset: start,
    bytes_read: end - start,
    next_offset: end,
    total_bytes: totalBytes,
    has_more: end < totalBytes,
    is_binary: false,
  }
}

const DEMO_CHART_IMAGE_URI = buildDemoSvgDataUri(
  'Weekly Core API Latency (P95)',
  '7-day comparison across edge pools after retry jitter rollout',
  '42 ms (-18%)',
)

const DEMO_REDLINE_IMAGE_URI = buildDemoSvgDataUri(
  'Space Preview Drawer Spec v2',
  'Markdown + Shiki Code + Chunked Large-File Reading Sheet',
  '100% CSP Safe',
)

const DEMO_LARGE_LOG_BYTES = DEMO_TEXT_ENCODER.encode(DEMO_SPACE_LARGE_LOG).length

export const demoApi = {
  getSession(): AuthSession {
    return {
      authenticated: true,
      csrf_token: 'demo-local-csrf-token',
      port: 17420,
      approval_channel: 'slack_owner_only',
      capabilities: resolveDemoCapabilities(),
    }
  },

  getIdentity(): IdentityInfo {
    const caps = resolveDemoCapabilities()
    return {
      name: caps.host_mode ? 'Moss' : 'laptop-main',
      avatar_url: '/api/v1/identity/avatar',
      has_avatar: false,
      synced_from_slack: caps.slack_enabled,
      online: caps.slack_connected,
      slack_team: caps.slack_enabled ? 'Demo Workspace' : '',
      bot_user_id: caps.slack_enabled ? 'U000BOT' : '',
      capabilities: caps,
    }
  },

  getOverview(): OverviewResponse {
    const counts = computeCounts(demoTodos)
    const nowMs = Date.now()
    const quotaHibernate = isQuotaHibernateDemoScenario()
    const caps = resolveDemoCapabilities()
    return {
      updated_at: new Date(nowMs).toISOString(),
      capabilities: caps,
      slack_enabled: caps.slack_enabled,
      slack_connected: caps.slack_connected,
      network: {
        schema: 1,
        phase: 'online',
        since_ms: nowMs,
        updated_at_ms: nowMs,
        reason: null,
        offline_count: 0,
        last_recovery_at_ms: null,
      },
      ...(quotaHibernate
        ? { quota_hibernation: buildDemoQuotaHibernation(true, nowMs) }
        : {}),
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
          size_bytes: DEMO_TEXT_ENCODER.encode(
            DEMO_SPACE_TEXT_FILES['outbox:20261207/pr-284-audit.html']!,
          ).length,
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
          size_bytes: DEMO_TEXT_ENCODER.encode(
            DEMO_SPACE_TEXT_FILES['outbox:20261206/scope-report.md']!,
          ).length,
          created_at: '2026-12-06T12:20:00Z',
          preview_url: '/api/v1/files/media?scope=outbox&path=20261206/scope-report.md',
          download_url: '/api/v1/files/media?scope=outbox&path=20261206/scope-report.md',
        },
        {
          id: 'del-4',
          filename: 'retry-backoff.rs',
          rel_path: '20261207/retry-backoff.rs',
          kind: 'file',
          channel: '#eng-release',
          summary: '网关指数退避重试与 ±20% 抖动实现模块。',
          size_bytes: DEMO_TEXT_ENCODER.encode(
            DEMO_SPACE_TEXT_FILES['outbox:20261207/retry-backoff.rs']!,
          ).length,
          created_at: '2026-12-07T08:25:00Z',
          preview_url: '/api/v1/files/media?scope=outbox&path=20261207/retry-backoff.rs',
          download_url: '/api/v1/files/media?scope=outbox&path=20261207/retry-backoff.rs',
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
          preview_url: DEMO_CHART_IMAGE_URI,
          download_url: DEMO_CHART_IMAGE_URI,
          width: 960,
          height: 560,
        },
        {
          id: 'del-5',
          filename: 'release-checklist.pdf',
          rel_path: '20261207/release-checklist.pdf',
          kind: 'file',
          channel: 'Owner DM',
          summary: '版本发布前检查清单与回归签收文档（PDF）。',
          size_bytes: 94_200,
          created_at: '2026-12-07T07:15:00Z',
          preview_url: '/api/v1/files/media?scope=outbox&path=20261207/release-checklist.pdf',
          download_url: '/api/v1/files/media?scope=outbox&path=20261207/release-checklist.pdf',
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
          size_bytes: DEMO_LARGE_LOG_BYTES,
          received_at: '2026-12-07T08:12:00Z',
          scope: 'channel:#eng-release',
          preview_url: '/api/v1/files/media?scope=inbox&path=20261207/gateway-trace.log',
        },
        {
          id: 'in-3',
          filename: 'config-schema.ts',
          rel_path: '20261207/config-schema.ts',
          mime: 'text/typescript',
          size_bytes: DEMO_TEXT_ENCODER.encode(
            DEMO_SPACE_TEXT_FILES['inbox:20261207/config-schema.ts']!,
          ).length,
          received_at: '2026-12-07T07:50:00Z',
          scope: 'owner',
          preview_url: '/api/v1/files/media?scope=inbox&path=20261207/config-schema.ts',
        },
        {
          id: 'in-4',
          filename: 'service-policy.json',
          rel_path: '20261207/service-policy.json',
          mime: 'application/json',
          size_bytes: DEMO_TEXT_ENCODER.encode(
            DEMO_SPACE_TEXT_FILES['inbox:20261207/service-policy.json']!,
          ).length,
          received_at: '2026-12-07T07:20:00Z',
          scope: 'channel:#ops-alerts',
          preview_url: '/api/v1/files/media?scope=inbox&path=20261207/service-policy.json',
        },
        {
          id: 'in-2',
          filename: 'ui-redline-v2.png',
          rel_path: '20261207/ui-redline-v2.png',
          mime: 'image/png',
          size_bytes: 612000,
          received_at: '2026-12-07T06:40:00Z',
          scope: 'owner',
          preview_url: DEMO_REDLINE_IMAGE_URI,
          width: 960,
          height: 560,
        },
      ],
    }
  },

  getFileTextChunk(
    scope: 'outbox' | 'inbox',
    path: string,
    options?: { offset?: number; maxBytes?: number },
  ): SpaceTextChunkResponse {
    const cleanPath = path.replaceAll('\\', '/').replace(/^\/+/, '')
    if (DEMO_BINARY_EXT_RE.test(cleanPath)) {
      return {
        content: '',
        offset: 0,
        bytes_read: 0,
        next_offset: 0,
        total_bytes: 0,
        has_more: false,
        is_binary: true,
      }
    }
    const key = `${scope}:${cleanPath}`
    const fullText =
      DEMO_SPACE_TEXT_FILES[key] ??
      `# ${cleanPath.split('/').pop() ?? cleanPath}\n\nDemo text preview for ${scope}/${cleanPath}.\n`
    return sliceDemoUtf8Chunk(fullText, options?.offset ?? 0, options?.maxBytes ?? 65_536)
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
      dials: buildDemoPersonaDials(demoPersonaDials),
    }
  },

  updatePersonaDials(input: UpdatePersonaDialsInput): UpdatePersonaDialsResponse {
    let next: PersonaDialsValues = { ...demoPersonaDials }
    if (input.reset) {
      next = { ...DEMO_PERSONA_DEFAULTS }
    } else if (typeof input.preset === 'string' && input.preset.trim().length > 0) {
      const norm = input.preset.trim().toLowerCase().replaceAll('-', '_')
      const found = DEMO_PERSONA_PRESETS.find(
        (p) => p.id === norm || p.archetype.toLowerCase().replaceAll('-', '_') === norm,
      )
      if (found) {
        next = {
          honesty: found.honesty,
          humor: found.humor,
          warmth: found.warmth,
          brevity: found.brevity,
        }
      }
    }
    if (typeof input.honesty === 'number') next.honesty = clampDial(input.honesty)
    if (typeof input.humor === 'number') next.humor = clampDial(input.humor)
    if (typeof input.warmth === 'number') next.warmth = clampDial(input.warmth)
    if (typeof input.brevity === 'number') next.brevity = clampDial(input.brevity)
    demoPersonaDials = next
    return {
      ok: true,
      dials: buildDemoPersonaDials(demoPersonaDials),
    }
  },

  getContacts(): ContactsResponse {
    const rolesFor = (cid: string) => {
      const entry = DEMO_CHANNEL_ROLES[cid] ?? { members: [], reviewers: [] }
      return {
        role_members: [...entry.members],
        role_reviewers: [...entry.reviewers],
      }
    }

    return {
      owner_uid: 'U001',
      slack_enabled: true,
      slack_connected: true,
      slack_team: 'demo-workspace',
      dm_policy: 'owner_only_deflect',
      colleagues: demoColleagues.map(hydrateDemoColleague),
      channels: [
        {
          id: 'C001',
          name: '#eng-release',
          topic: '每周版本发布窗口与回归门禁同步',
          purpose: '跨端发布协调与回滚记录',
          is_private: false,
          member_count: 7,
          is_member: true,
          owner_in_channel: true,
          channel_active: true,
          ...rolesFor('C001'),
          channel_members: demoMembersByIds(['U001', 'U002', 'U003', 'U004', 'U005', 'U006', 'U007']),
          warm_pool: { active: true, remaining_min: 7 },
          role_mask: '工程搭档 · 结论先行，附实测数字',
        },
        {
          id: 'C002',
          name: '#ops-alerts',
          topic: '告警聚合与值班处置追踪',
          purpose: '值班排障协作',
          is_private: true,
          member_count: 5,
          is_member: true,
          owner_in_channel: true,
          channel_active: true,
          ...rolesFor('C002'),
          channel_members: demoMembersByIds(['U001', 'U004', 'U006', 'U008']),
          warm_pool: { active: false, remaining_min: 0 },
          role_mask: '巡检助手 · 仅同步实测证据',
        },
        {
          id: 'C003',
          name: '#design-review',
          topic: '每周视觉走查与组件规范评审',
          purpose: '设计稿评审与走查反馈',
          is_private: true,
          member_count: 4,
          is_member: true,
          owner_in_channel: false,
          channel_active: false,
          ...rolesFor('C003'),
          channel_members: demoMembersByIds(['U002', 'U005', 'U007']),
          warm_pool: { active: false, remaining_min: 0 },
          role_mask: '默认面具',
        },
        {
          id: 'C004',
          name: '#general-announcements',
          topic: '全员公告与月度里程碑同步',
          purpose: '工作区只读广播频道',
          is_private: false,
          member_count: 24,
          is_member: false,
          owner_in_channel: true,
          channel_active: false,
          ...rolesFor('C004'),
          channel_members: demoMembersByIds(['U001', 'U002', 'U005', 'U007', 'U008']),
          warm_pool: { active: false, remaining_min: 0 },
          role_mask: '默认面具',
        },
      ],
    }
  },

  setChannelRoles(cid: string, payload: ChannelRolesInput): ChannelRolesResponse {
    const members = Array.from(new Set(payload.members.filter(Boolean)))
    const memberSet = new Set(members)
    const reviewers = Array.from(new Set(payload.reviewers.filter((uid) => Boolean(uid) && !memberSet.has(uid))))
    DEMO_CHANNEL_ROLES[cid] = { members, reviewers }
    return { ok: true, channel_id: cid, members, reviewers }
  },

  setContactFollow(
    uid: string,
    followed: boolean,
  ): { ok: boolean; uid: string; followed: boolean } {
    if (followed) demoFollowedSet.add(uid)
    else demoFollowedSet.delete(uid)
    demoSlackColleagues = demoSlackColleagues.map((c) =>
      c.uid === uid && !c.is_owner ? { ...c, followed } : c,
    )
    return { ok: true, uid, followed }
  },

  updateContactProfile(
    uid: string,
    input: ContactProfileUpdateInput,
  ): ContactProfileUpdateResponse {
    const idx = demoColleagues.findIndex((c) => c.uid === uid)
    if (idx < 0) {
      throw new Error(`contact \`${uid}\` not found`)
    }
    const existing = demoColleagues[idx]!
    let nextLanguage = existing.language ?? null
    if (input.language !== undefined && input.language.trim() !== '') {
      const norm = normalizeDemoLanguage(input.language)
      if (!norm) throw new Error(`无效的语言标签：${input.language}`)
      nextLanguage = norm
    }

    let nextTimezone = existing.timezone ?? null
    let nextTzOffset = existing.tz_offset_secs ?? null
    if (input.timezone !== undefined && input.timezone.trim() !== '') {
      nextTimezone = input.timezone.trim()
      nextTzOffset = inferDemoTzOffsetSecs(nextTimezone)
    }

    let nextMbti = existing.mbti ?? null
    let nextMbtiConf = existing.mbti_confidence ?? null
    let nextMbtiNotes = existing.mbti_notes ?? null
    if (Object.prototype.hasOwnProperty.call(input, 'mbti')) {
      if (input.mbti === null || input.mbti === undefined || input.mbti.trim() === '') {
        nextMbti = null
        nextMbtiConf = null
        nextMbtiNotes = null
      } else {
        const norm = normalizeDemoMbti(input.mbti)
        if (!norm) throw new Error(`无效的 MBTI 类型：${input.mbti}`)
        nextMbti = norm
        const validConf: readonly ContactMbtiConfidence[] = ['low', 'medium', 'high', 'confirmed']
        if (input.mbti_confidence && validConf.includes(input.mbti_confidence)) {
          nextMbtiConf = input.mbti_confidence
        } else {
          nextMbtiConf = 'confirmed'
        }
        if (input.mbti_notes !== undefined) {
          nextMbtiNotes = input.mbti_notes.trim() || null
        }
      }
    } else {
      if (input.mbti_confidence) {
        nextMbtiConf = input.mbti_confidence
      }
      if (input.mbti_notes !== undefined) {
        nextMbtiNotes = input.mbti_notes.trim() || null
      }
    }

    const nextTags =
      input.tags !== undefined ? normalizeDemoTags(input.tags) : [...(existing.tags ?? [])]
    const nextRole =
      input.role !== undefined && input.role.trim() !== '' ? input.role.trim() : existing.role
    const nextNotes =
      input.notes !== undefined && input.notes.trim() !== ''
        ? input.notes.trim()
        : existing.public_summary

    const updated: ContactColleague = {
      ...existing,
      language: nextLanguage,
      timezone: nextTimezone,
      tz_offset_secs: nextTzOffset,
      mbti: nextMbti,
      mbti_confidence: nextMbtiConf,
      mbti_notes: nextMbtiNotes,
      tags: nextTags,
      role: nextRole,
      public_summary: nextNotes,
    }
    demoColleagues = demoColleagues.map((c, i) => (i === idx ? updated : c))
    return {
      ok: true,
      contact: hydrateDemoColleague(updated),
    }
  },

  teamTopology(): TeamTopologyResponse {
    return recomputeDemoTeamTopology()
  },

  teamEnroll(payload: TeamEnrollInput): TeamTopologyResponse {
    const now = Date.now()
    if (!payload.slot_id) throw new Error('slot_id is required')
    const parent =
      payload.parent_slot_id && payload.parent_slot_id !== 'moss' ? payload.parent_slot_id : null
    if (wouldCreateDemoCycle(payload.slot_id, parent)) {
      throw new Error('上级关系不能形成循环引用')
    }
    demoTeamNodes = demoTeamNodes.map((n) =>
      n.slot_id === payload.slot_id
        ? {
            ...n,
            enrolled: true,
            parent_slot_id: parent,
            org_role: payload.org_role !== undefined ? payload.org_role : n.org_role ?? 'worker',
            team_group: payload.team_group !== undefined ? payload.team_group : n.team_group,
            org_rev: Math.max(1, n.org_rev + 1),
            last_active_at_ms: now,
          }
        : n,
    )
    return recomputeDemoTeamTopology()
  },

  teamUnenroll(slotId: string): TeamTopologyResponse {
    demoTeamNodes = demoTeamNodes.map((n) => {
      if (n.slot_id === slotId) {
        return {
          ...n,
          enrolled: false,
          parent_slot_id: null,
          org_rev: n.org_rev + 1,
        }
      }
      if (n.parent_slot_id === slotId) {
        return { ...n, parent_slot_id: null, org_rev: n.org_rev + 1 }
      }
      return n
    })
    demoTeamLinks = demoTeamLinks.filter(
      (l) => l.from_slot_id !== slotId && l.to_slot_id !== slotId,
    )
    return recomputeDemoTeamTopology()
  },

  teamUpdateMember(payload: TeamUpdateMemberInput): TeamTopologyResponse {
    const parent =
      payload.parent_slot_id && payload.parent_slot_id !== 'moss' ? payload.parent_slot_id : null
    if (payload.parent_slot_id !== undefined && wouldCreateDemoCycle(payload.slot_id, parent)) {
      throw new Error('上级关系不能形成循环引用')
    }
    demoTeamNodes = demoTeamNodes.map((n) =>
      n.slot_id === payload.slot_id
        ? {
            ...n,
            parent_slot_id: payload.parent_slot_id !== undefined ? parent : n.parent_slot_id,
            org_role: payload.org_role !== undefined ? payload.org_role : n.org_role,
            team_group: payload.team_group !== undefined ? payload.team_group : n.team_group,
            org_rev: n.org_rev + 1,
          }
        : n,
    )
    return recomputeDemoTeamTopology()
  },

  teamSync(slotId: string): { ok: boolean; synced: boolean; sync_status: string; message: string } {
    demoTeamNodes = demoTeamNodes.map((n) =>
      n.slot_id === slotId ? { ...n, injected_rev: n.org_rev, prompt_synced: true } : n,
    )
    return {
      ok: true,
      synced: true,
      sync_status: 'synced',
      message: '已即时推送组织同步，目标会话将立即加载最新任命书',
    }
  },

  teamAddLink(payload: TeamAddLinkInput): TeamTopologyResponse {
    if (payload.from_slot_id === payload.to_slot_id) {
      throw new Error('不能与自身建立平级协作')
    }
    const exists = demoTeamLinks.some(
      (l) =>
        (l.from_slot_id === payload.from_slot_id && l.to_slot_id === payload.to_slot_id) ||
        (l.from_slot_id === payload.to_slot_id && l.to_slot_id === payload.from_slot_id),
    )
    if (!exists) {
      demoTeamLinks = [
        ...demoTeamLinks,
        {
          from_slot_id: payload.from_slot_id,
          to_slot_id: payload.to_slot_id,
          kind: payload.kind ?? 'peer',
          note: payload.note?.trim() || null,
          created_at_ms: Date.now(),
        },
      ]
    }
    return recomputeDemoTeamTopology()
  },

  teamRemoveLink(fromSlotId: string, toSlotId: string): TeamTopologyResponse {
    demoTeamLinks = demoTeamLinks.filter(
      (l) =>
        !(
          (l.from_slot_id === fromSlotId && l.to_slot_id === toSlotId) ||
          (l.from_slot_id === toSlotId && l.to_slot_id === fromSlotId)
        ),
    )
    return recomputeDemoTeamTopology()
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
      trend: [
        { day: '12/13', channel: 1, done: 1, blocked: 0 },
        { day: '12/14', channel: 1, done: 2, blocked: 1 },
        { day: '12/15', channel: 0, done: 1, blocked: 0 },
        { day: '12/16', channel: 2, done: 1, blocked: 1 },
        { day: '12/17', channel: 1, done: 2, blocked: 0 },
        { day: '12/18', channel: 1, done: 2, blocked: 1 },
        { day: '12/19', channel: 2, done: 1, blocked: 0 },
      ],
      planes: [
        { plane: 'Plane A', label: '主会话', count: 5, pct: 50 },
        { plane: 'Plane B', label: '群聊', count: 2, pct: 20 },
        { plane: 'Plane C', label: '终端', count: 2, pct: 20 },
        { plane: 'Daemon', label: '控制台', count: 1, pct: 10 },
      ],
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
      counts: {
        all: 4,
        global: 1,
        user: 1,
        builtin: 1,
        pending: 1,
        quarantine: 0,
        updates_available: 0,
        drift: 0,
      },
      updates_checked_at: null,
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

  getAgyAccounts(): AgyAccountsResponse {
    const now = Date.now()
    const HOUR = 3_600_000
    if (isQuotaHibernateDemoScenario()) {
      const hibernation = buildDemoQuotaHibernation(true, now)
      return {
        active_login: {
          email_masked: 'l*****11@example.com',
          plan_tier: 'Google AI Ultra',
          detected_at_ms: DEMO_HIBERNATE_SINCE_MS - 3 * HOUR,
          auth_method: 'consumer',
        },
        accounts: [
          {
            account_key: 'sha256-9a7c2f01d4e8',
            email_masked: 'l*****11@example.com',
            plan_tier: 'Google AI Ultra',
            is_active_login: true,
            observed_at_ms: now - 30_000,
            buckets: {
              gemini_5h: {
                remaining_fraction: 0,
                reset_at_ms: DEMO_GEMINI_RESET_MS,
                exhausted: true,
              },
              gemini_weekly: {
                remaining_fraction: 0,
                reset_at_ms: DEMO_NOW_MS + 42 * HOUR,
                exhausted: true,
              },
              claude_5h: {
                remaining_fraction: 0,
                reset_at_ms: DEMO_CLAUDE_RESET_MS,
                exhausted: true,
              },
              claude_weekly: {
                remaining_fraction: 0,
                reset_at_ms: DEMO_NOW_MS + 66 * HOUR,
                exhausted: true,
              },
            },
            sessions: [
              {
                name: 'api-gateway',
                model: 'Gemini 4 Neon',
                model_family: 'gemini',
                source: 'tmux',
                stale_account: false,
              },
              {
                name: 'ops-digest',
                model: 'Claude Opus 5.5',
                model_family: 'claude',
                source: 'tmux',
                stale_account: false,
              },
              {
                name: 'sec-audit',
                model: 'Gemini 4 Neon',
                model_family: 'gemini',
                source: 'tmux',
                stale_account: false,
              },
            ],
          },
        ],
        migration: { pending: 0, queued: 0, asked_at_ms: null },
        recent_failovers: [
          {
            session: 'ops-digest',
            from: 'Gemini 4 Neon',
            to: 'Claude Opus 5.5',
            at_ms: DEMO_HIBERNATE_SINCE_MS - 12 * 60_000,
          },
        ],
        tap_installed: true,
        hibernation,
      }
    }
    return {
      active_login: {
        email_masked: 'a*****ce@example.com',
        plan_tier: 'Google AI Ultra',
        detected_at_ms: now - 2 * HOUR,
        auth_method: 'consumer',
      },
      accounts: [
        {
          account_key: 'sha256-3f9a1c0b7d2e',
          email_masked: 'a*****ce@example.com',
          plan_tier: 'Google AI Ultra',
          is_active_login: true,
          observed_at_ms: now - 4 * 60_000,
          buckets: {
            gemini_5h: { remaining_fraction: 1, reset_at_ms: now + 5 * HOUR, exhausted: false },
            gemini_weekly: { remaining_fraction: 1, reset_at_ms: now + 7 * 24 * HOUR, exhausted: false },
            claude_5h: { remaining_fraction: 1, reset_at_ms: null, exhausted: false },
            claude_weekly: { remaining_fraction: 1, reset_at_ms: null, exhausted: false },
          },
          sessions: [
            { name: 'em-leader', model: 'Gemini 4 Neon', model_family: 'gemini', source: 'tmux', stale_account: false },
          ],
        },
        {
          account_key: 'sha256-8be04d61a7c3',
          email_masked: 'b*****ob@example.com',
          plan_tier: 'Google AI Pro',
          is_active_login: false,
          observed_at_ms: now - 26 * 60_000,
          buckets: {
            gemini_5h: { remaining_fraction: 0.34, reset_at_ms: now + 2 * HOUR + 18 * 60_000, exhausted: false },
            gemini_weekly: { remaining_fraction: 0, reset_at_ms: now + 51 * HOUR + 18 * 60_000, exhausted: true },
            claude_5h: { remaining_fraction: 0.62, reset_at_ms: now + 3 * HOUR + 40 * 60_000, exhausted: false },
            claude_weekly: { remaining_fraction: 0.58, reset_at_ms: now + 4 * 24 * HOUR, exhausted: false },
          },
          sessions: [
            { name: 'em-leader2', model: 'Claude Opus 5.5', model_family: 'claude', source: 'tmux', stale_account: true },
            { name: 'em-watchdog', model: 'Claude Opus 5.5', model_family: 'claude', source: 'tmux', stale_account: true },
            { name: 'docs-site', model: 'Gemini 4 Neon', model_family: 'gemini', source: 'terminal', stale_account: true },
          ],
        },
      ],
      migration: { pending: 3, queued: 0, asked_at_ms: null },
      recent_failovers: [
        { session: 'em-watchdog', from: 'Gemini 4 Neon', to: 'Claude Opus 5.5', at_ms: now - 40 * 60_000 },
      ],
      tap_installed: true,
      hibernation: buildDemoQuotaHibernation(false, now),
    }
  },

  refreshAgyQuota(): AgyQuotaRefreshResponse {
    const now = Date.now()
    const accounts = demoApi.getAgyAccounts()
    const hibernation = accounts.hibernation ?? buildDemoQuotaHibernation(false, now)
    return {
      schema: 1,
      probed: true,
      hibernation,
      accounts,
    }
  },

  getRuntimeWatch(): RuntimeWatchResponse {
    const now = new Date().toISOString()
    return {
      updated_at: now,
      checked_at: now,
      auto_upgrade: 'autonomous',
      maintenance_window: '03:00-05:00',
      disable_claude_autoupdater: false,
      disable_agy_autoupdater: true,
      alert_count: 0,
      runtimes: [
        {
          id: 'cc-moss',
          label: 'cc-moss',
          installed: true,
          path: '/usr/local/bin/cc-moss',
          version: 'v0.4.1-dev.35',
          latest_version: 'v0.4.1-dev.35',
          status: 'ok',
          status_label: '最新',
          update_available: false,
          stale_sessions: 0,
          unlinked_sessions: 0,
          cron_protected_sessions: 0,
        },
        {
          id: 'claude',
          label: 'Claude Code',
          installed: true,
          path: '/Users/demo/.local/bin/claude',
          version: 'v2.1.40',
          latest_version: 'v2.1.40',
          status: 'ok',
          status_label: '正常',
          update_available: false,
          stale_sessions: 0,
          unlinked_sessions: 0,
          cron_protected_sessions: 0,
          codesign_ok: true,
        },
        {
          id: 'agy',
          label: 'Antigravity (agy)',
          installed: true,
          path: '/usr/local/bin/agy',
          version: 'v1.5.30',
          latest_version: 'v1.5.30',
          status: 'ok',
          status_label: '正常',
          update_available: false,
          stale_sessions: 0,
          unlinked_sessions: 0,
          cron_protected_sessions: 0,
          codesign_ok: true,
        },
        {
          id: 'tmux',
          label: 'tmux',
          installed: true,
          path: '/opt/homebrew/bin/tmux',
          version: 'v3.5a',
          status: 'ok',
          status_label: '正常',
          update_available: false,
          stale_sessions: 0,
          unlinked_sessions: 0,
          cron_protected_sessions: 0,
        },
      ],
      disk: {
        avail_gib: 64.2,
        total_gib: 460.4,
        used_pct: 86,
        level: 'ok',
        summary: '根卷剩余 64.2 GiB / 460 GiB（已用 86%）',
      },
      hygiene: {
        claude_hooks: 'ok',
        agy_hooks: 'ok',
        toolkit_healthy: true,
        toolkit_detail: '全部已单源同步',
        t_alias_ok: true,
        t_alias_detail: '软链正常',
        tcc_documents_ok: true,
        tcc_detail: '允许访问 ~/Documents',
        status: 'ok',
        issues: [],
      },
      watches: [
        {
          id: 'session_lifecycle',
          label: '会话生命周期巡检',
          cadence: '5s',
          status: 'ok',
          last_run_at: now,
          summary: '跟踪 4 个会话 · 提醒 2 次 · 自动归档 0 次',
          detail: '5s 回合完成去抖 · 5m 卡死检测 · 2h 离线自动归档',
        },
        {
          id: 'runtime_binary',
          label: '运行时二进制与版本巡检',
          cadence: '60s / 6h',
          status: 'ok',
          last_run_at: now,
          summary: '全部运行时版本与会话二进制一致',
          detail: '升级策略：自主静默维护 · 维护窗：03:00-05:00',
        },
        {
          id: 'env_hygiene',
          label: '环境卫生与权限巡检',
          cadence: '10m',
          status: 'ok',
          last_run_at: now,
          summary: 'Hooks、t 别名、单源 skills.json 与 ~/Documents TCC 全部正常',
        },
        {
          id: 'disk_resource',
          label: '磁盘与资源预警巡检',
          cadence: '10m',
          status: 'ok',
          last_run_at: now,
          summary: '根卷剩余 64.2 GiB / 460 GiB（已用 86%）',
        },
        {
          id: 'quota_skills',
          label: '配额限流与技能更新巡检',
          cadence: '5m / 24h',
          status: 'ok',
          last_run_at: now,
          summary: 'API 限流监听中 · 每日自动核查第三方技能',
        },
      ],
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

  getDream(): DreamPayload {
    const config: DreamConfig = {
      ...demoDreamConfig,
      modules: { ...demoDreamConfig.modules },
    }
    const state: DreamState = { ...demoDreamState }
    const recentRuns = demoDreamRuns.slice(0, 10).map(cloneDreamReport)
    return {
      host_mode_enabled: true,
      config,
      state,
      eligibility: computeDemoDreamEligibility(config, state),
      latest_report: recentRuns[0] ? cloneDreamReport(recentRuns[0]) : null,
      recent_runs: recentRuns,
    }
  },

  updateDreamConfig(patch: DreamConfigUpdatePayload): DreamPayload {
    const nextModules = {
      ...demoDreamConfig.modules,
      ...(typeof patch.modules?.memory_space === 'boolean'
        ? { memory_space: patch.modules.memory_space }
        : {}),
      ...(typeof patch.modules?.slack_voice === 'boolean'
        ? { slack_voice: patch.modules.slack_voice }
        : {}),
      ...(typeof patch.modules?.colleagues === 'boolean'
        ? { colleagues: patch.modules.colleagues }
        : {}),
      ...(typeof patch.modules?.fleet_ops === 'boolean'
        ? { fleet_ops: patch.modules.fleet_ops }
        : {}),
    }
    demoDreamConfig = {
      enabled: typeof patch.enabled === 'boolean' ? patch.enabled : demoDreamConfig.enabled,
      window_start_hour:
        typeof patch.window_start_hour === 'number'
          ? clampDemoInt(patch.window_start_hour, 0, 23)
          : demoDreamConfig.window_start_hour,
      window_end_hour:
        typeof patch.window_end_hour === 'number'
          ? clampDemoInt(patch.window_end_hour, 0, 23)
          : demoDreamConfig.window_end_hour,
      min_idle_mins:
        typeof patch.min_idle_mins === 'number'
          ? clampDemoInt(patch.min_idle_mins, 5, 720)
          : demoDreamConfig.min_idle_mins,
      min_interval_hours:
        typeof patch.min_interval_hours === 'number'
          ? clampDemoInt(patch.min_interval_hours, 1, 168)
          : demoDreamConfig.min_interval_hours,
      deliver_digest:
        typeof patch.deliver_digest === 'boolean'
          ? patch.deliver_digest
          : demoDreamConfig.deliver_digest,
      modules: nextModules,
    }
    return demoApi.getDream()
  },

  runDream(req: DreamRunRequest = {}): DreamRunResponse {
    const now = Date.now()
    const noLlm = req.no_llm ?? true
    const dryRun = req.dry_run ?? false
    const allModules: DreamModuleId[] = ['memory_space', 'slack_voice', 'colleagues', 'fleet_ops']
    const selectedModules = req.module ? [req.module] : allModules

    const moduleSummaries: DreamModuleSummary[] = selectedModules.map((mod) => {
      const enabled = req.module ? true : demoDreamConfig.modules[mod]
      if (!enabled) {
        return {
          module: mod,
          enabled: false,
          findings_count: 0,
          actions_count: 0,
          summary: '该模块当前已暂停，本次跳过。',
        }
      }
      switch (mod) {
        case 'memory_space':
          return {
            module: mod,
            enabled: true,
            findings_count: 1,
            actions_count: dryRun ? 0 : 1,
            summary: dryRun
              ? '演练检查发现 1 份过期缓存可清理（未写入改动）。'
              : '完成记忆去重扫描并清理 1 份过期缓存。',
          }
        case 'slack_voice':
          return {
            module: mod,
            enabled: true,
            findings_count: 0,
            actions_count: 0,
            summary: '抽检近期回复语气与边界，表达自然简洁，零泄漏。',
          }
        case 'colleagues':
          return {
            module: mod,
            enabled: true,
            findings_count: 1,
            actions_count: 0,
            summary: '识别到 1 位新互动同事待补充时区偏好。',
          }
        case 'fleet_ops':
          return {
            module: mod,
            enabled: true,
            findings_count: 0,
            actions_count: 0,
            summary: '所有受管会话与巡检指标运行正常。',
          }
      }
    })

    const actionsApplied =
      !dryRun && moduleSummaries.some((m) => m.module === 'memory_space' && m.enabled)
        ? ['清理 1 份过期空间缓存并校验检索索引']
        : []

    const report: DreamReport = {
      run_id: `dream-manual-${now}`,
      started_at_ms: now,
      finished_at_ms: now + (noLlm ? 1_400 : 18_500),
      trigger: 'manual',
      mode: noLlm ? 'deterministic_only' : 'hybrid',
      status: 'completed',
      dry_run: dryRun,
      modules: moduleSummaries,
      actions_applied: actionsApplied,
      proposals_created: [],
      digest_markdown: dryRun
        ? '本次为只读演练扫描：发现 1 份可清理的过期缓存与 1 位待补充时区的同事，未对工作区做任何改动。'
        : '刚刚手动整理了一圈：清理了 1 份过期空间缓存并校验检索索引，表达与机队状态都很稳，另有 1 位新协作同事可后续补齐时区标签。',
      digest_delivered: false,
    }

    if (!dryRun) {
      demoDreamRuns = [report, ...demoDreamRuns].slice(0, 10)
      demoDreamState = {
        ...demoDreamState,
        last_run_at_ms: report.started_at_ms,
        last_run_id: report.run_id,
        last_status: report.status,
        last_trigger: report.trigger,
        consecutive_failures: 0,
        total_runs: demoDreamState.total_runs + 1,
      }
    }

    return {
      report: cloneDreamReport(report),
      dream: demoApi.getDream(),
    }
  },

  getMeshTopology(): MeshTopologyResponse {
    return buildDemoMeshTopology()
  },

  pingMeshPeer(peer: string): MeshPingResponse {
    const nowMs = Date.now()
    const target = demoMeshPeers.find((p) => p.peer === peer)
    const rttMs = target ? (target.zone === 'home' ? 10 : 22) : 18
    if (target) {
      target.rtt_ms = rttMs
      target.rtt_history_ms = [...target.rtt_history_ms.slice(-7), rttMs]
      target.last_seen_ms = nowMs
      if (target.state === 'ws_reconnecting') {
        target.state = 'ws_connected'
      }
    }
    return {
      ok: Boolean(target),
      peer,
      rtt_ms: target ? rttMs : null,
      zone: target?.zone ?? null,
      peer_state: target?.peer_node_state ?? null,
      transport: target ? (target.state === 'ssh_only' ? 'ssh' : 'ws') : 'offline',
      reason: target ? null : `未找到互联节点 ${peer}`,
    }
  },

  flushMeshOutbox(peer?: string): MeshFlushResponse {
    const nowMs = Date.now()
    let delivered = 0
    for (const item of demoMeshPeers) {
      if (peer && item.peer !== peer) continue
      delivered += item.outbox_depth
      item.outbox_depth = 0
    }
    const buffered = demoMeshPeers.reduce((sum, item) => sum + item.outbox_depth, 0)
    if (delivered > 0) {
      const flushEvent: MeshRecentEvent = {
        id: `mesh-ev-flush-${nowMs}`,
        at: new Date(nowMs).toISOString(),
        direction: 'out',
        peer: peer ?? 'all',
        slot: 'moss',
        transport: 'ws',
        outcome: 'accepted',
        message: `已投递并清空 ${delivered} 条暂存消息`,
      }
      demoMeshEvents = [flushEvent, ...demoMeshEvents].slice(0, 20)
    }
    return {
      ok: true,
      delivered,
      buffered,
      reason: null,
    }
  },
}
