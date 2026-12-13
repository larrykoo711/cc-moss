import assert from 'node:assert/strict'
import test from 'node:test'
import { sessionStatusMeta } from './sessionStatus.ts'
import {
  buildTopologyGraph,
  makeSquadFleetId,
  NODE_DIMENSIONS,
  normalizeSquadKey,
  reconcileNodesIncremental,
  sessionNodeId,
} from './topologyLayout.ts'

const NOW_MS = 1_750_000_000_000

function makeSession(overrides = {}) {
  const slotId = overrides.slot_id ?? 'slot-1'
  return {
    slot_id: slotId,
    session_id: overrides.session_id ?? `sess-${slotId}`,
    name: overrides.name ?? slotId,
    agent: overrides.agent ?? 'claude',
    cwd: overrides.cwd ?? '/workspace/project',
    status: overrides.status ?? 'running',
    busy: overrides.busy ?? false,
    attention: overrides.attention ?? null,
    enrolled: overrides.enrolled ?? true,
    parent_slot_id: overrides.parent_slot_id ?? null,
    org_role: overrides.org_role ?? null,
    team_group: overrides.team_group ?? null,
    org_rev: overrides.org_rev ?? 1,
    injected_rev: overrides.injected_rev ?? 1,
    prompt_synced: overrides.prompt_synced ?? true,
    subordinate_count: overrides.subordinate_count ?? 0,
    peer_count: overrides.peer_count ?? 0,
    idle_for_secs: overrides.idle_for_secs ?? 10,
    last_active_at_ms: overrides.last_active_at_ms ?? NOW_MS - 60_000,
    ...overrides,
  }
}

function makeTopology(overrides = {}) {
  const nodes = overrides.nodes ?? []
  const slackChannels = overrides.slack_channels ?? []
  const slackColleagues = overrides.slack_colleagues ?? []
  return {
    host_mode: true,
    auto_enroll: false,
    dm_policy: 'owner_only_deflect',
    owner: {
      uid: 'U_OWNER',
      name: 'Owner',
      initials: 'OW',
      avatar_url: null,
      has_avatar: false,
    },
    moss_kube: {
      name: 'Moss',
      avatar_url: null,
      has_avatar: false,
      backend: 'claude',
      mode: 'host',
      running: true,
      slack_team: 'DemoTeam',
      active_workers: 1,
    },
    nodes,
    links: overrides.links ?? [],
    slack_channels: slackChannels,
    slack_colleagues: slackColleagues,
    stats: {
      total: nodes.length,
      managed: nodes.filter((n) => n.enrolled).length,
      unmanaged: nodes.filter((n) => !n.enrolled).length,
      active: nodes.length,
      running: nodes.filter((n) => n.status === 'running').length,
      busy: nodes.filter((n) => n.status === 'running' && n.busy).length,
      waiting: 0,
      interrupted: nodes.filter((n) => n.status === 'interrupted').length,
      slack_humans: slackColleagues.filter((c) => c.member_kind === 'human').length,
      slack_agents: slackColleagues.filter((c) => c.member_kind === 'agent').length,
      channels: slackChannels.length,
    },
    ...overrides,
  }
}

function nodeBox(node) {
  const w = node.width ?? node.initialWidth ?? NODE_DIMENSIONS[node.type]?.width ?? 0
  const h = node.height ?? node.initialHeight ?? NODE_DIMENSIONS[node.type]?.height ?? 0
  return {
    x1: node.position.x,
    y1: node.position.y,
    x2: node.position.x + w,
    y2: node.position.y + h,
  }
}

function boxesOverlap(a, b) {
  return a.x1 < b.x2 && a.x2 > b.x1 && a.y1 < b.y2 && a.y2 > b.y1
}

test('non-ASCII / Chinese & case-insensitive squad slugs never collide', () => {
  assert.notEqual(
    makeSquadFleetId(normalizeSquadKey('后端组')),
    makeSquadFleetId(normalizeSquadKey('前端组')),
  )
  assert.equal(
    makeSquadFleetId(normalizeSquadKey('Core')),
    makeSquadFleetId(normalizeSquadKey('core')),
  )
  assert.notEqual(
    makeSquadFleetId(normalizeSquadKey('A B')),
    makeSquadFleetId(normalizeSquadKey('a-b')),
  )

  const data = makeTopology({
    nodes: [
      makeSession({ slot_id: 'b1', name: 'api-1', team_group: '后端组' }),
      makeSession({ slot_id: 'b2', name: 'api-2', team_group: '后端组' }),
      makeSession({ slot_id: 'f1', name: 'web-1', team_group: '前端组' }),
      makeSession({ slot_id: 'f2', name: 'web-2', team_group: '前端组' }),
      makeSession({ slot_id: 'c1', name: 'core-1', team_group: 'Core' }),
      makeSession({ slot_id: 'c2', name: 'core-2', team_group: 'core' }),
    ],
  })

  const graph = buildTopologyGraph({
    data,
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const fleetNodes = graph.nodes.filter((n) => n.type === 'directFleet')
  assert.equal(fleetNodes.length, 3, 'Core and core merge into one squad; 后端组 and 前端组 stay distinct')
  const ids = new Set(fleetNodes.map((n) => n.id))
  assert.equal(ids.size, 3, 'all directFleet IDs must be unique')
})

test('first-run managedSessions=[] + unmanagedSessions>0 + Slack right-wing has ZERO overlap', () => {
  const data = makeTopology({
    nodes: [
      makeSession({ slot_id: 'o1', name: 'orphan-1', enrolled: false }),
      makeSession({ slot_id: 'o2', name: 'orphan-2', enrolled: false }),
      makeSession({ slot_id: 'o3', name: 'orphan-3', enrolled: false }),
      makeSession({ slot_id: 'o4', name: 'orphan-4', enrolled: false }),
    ],
    slack_channels: [
      {
        channel_id: 'C1',
        name: '#ops',
        worker_active: true,
        confidentiality: 'strict',
        bound_colleague_ids: ['U1', 'U2'],
      },
      {
        channel_id: 'C2',
        name: '#dev',
        worker_active: false,
        confidentiality: 'strict',
        bound_colleague_ids: ['U3'],
      },
    ],
    slack_colleagues: [
      { uid: 'U1', name: 'Alice', initials: 'AL', member_kind: 'human', is_owner: false, is_whitelisted: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#ops'] },
      { uid: 'U2', name: 'Bob', initials: 'BO', member_kind: 'agent', is_owner: false, is_whitelisted: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#ops'] },
      { uid: 'U3', name: 'Carol', initials: 'CA', member_kind: 'human', is_owner: false, is_whitelisted: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#dev'] },
    ],
  })

  const graph = buildTopologyGraph({
    data,
    scope: 'all',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const orphanPool = graph.nodes.find((n) => n.id === 'orphan-pool')
  assert.ok(orphanPool, 'orphan-pool must exist')
  const orphanBox = nodeBox(orphanPool)

  const slackNodes = graph.nodes.filter(
    (n) => n.type === 'slackChannel' || n.type === 'slackColleague',
  )
  assert.equal(slackNodes.length, 5)
  for (const sNode of slackNodes) {
    assert.equal(
      boxesOverlap(orphanBox, nodeBox(sNode)),
      false,
      `orphan-pool must not overlap Slack node ${sNode.id}`,
    )
  }

  // Multi-channel Slack right-wing stacks vertically (same X, non-overlapping Y)
  const channels = graph.nodes.filter((n) => n.type === 'slackChannel')
  assert.equal(channels.length, 2)
  assert.equal(channels[0].position.x, channels[1].position.x)
  assert.ok(
    channels[1].position.y > channels[0].position.y + NODE_DIMENSIONS.slackChannel.height,
    'second Slack channel should stack below first channel block',
  )
})

test('single-member squad with visible cross-squad parent has only 1 parent edge (no dual moss-kube edge)', () => {
  const data = makeTopology({
    nodes: [
      makeSession({ slot_id: 'lead', name: 'lead-a', org_role: 'leader', team_group: 'Alpha' }),
      makeSession({ slot_id: 'peer-a', name: 'worker-a', org_role: 'worker', team_group: 'Alpha', parent_slot_id: 'lead' }),
      makeSession({ slot_id: 'solo', name: 'solo-b', org_role: 'worker', team_group: 'Beta', parent_slot_id: 'lead' }),
    ],
  })

  const graph = buildTopologyGraph({
    data,
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const soloId = sessionNodeId('solo')
  const incoming = graph.edges.filter((e) => e.target === soloId)
  assert.equal(incoming.length, 1, 'solo session should have exactly 1 incoming parent edge')
  assert.equal(incoming[0].source, sessionNodeId('lead'))
})

test('search dimmed flags on containers are order-independent', () => {
  const data = makeTopology({
    nodes: [
      makeSession({ slot_id: 'a1', name: 'alpha-one', team_group: 'Alpha' }),
      makeSession({ slot_id: 'a2', name: 'alpha-two', team_group: 'Alpha' }),
      makeSession({ slot_id: 'z1', name: 'zeta-match', team_group: 'Zeta' }),
      makeSession({ slot_id: 'z2', name: 'zeta-other', team_group: 'Zeta' }),
    ],
  })

  const graph = buildTopologyGraph({
    data,
    scope: 'local',
    activeOnly: false,
    searchQuery: 'zeta-match',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const alphaFleet = graph.nodes.find((n) => n.id === makeSquadFleetId('alpha'))
  const zetaFleet = graph.nodes.find((n) => n.id === makeSquadFleetId('zeta'))
  assert.ok(alphaFleet && zetaFleet)
  assert.equal(alphaFleet.data.dimmed, true, 'Squad #1 without match must be dimmed')
  assert.equal(zetaFleet.data.dimmed, false, 'Squad #2 containing match must NOT be dimmed')
})

test('activeOnly preserves enrolled ancestors and prevents busy jitter from shuffling positions', () => {
  const oldTs = NOW_MS - 10 * 24 * 60 * 60 * 1000
  const baseNodes = [
    makeSession({ slot_id: 'lead', name: 'lead', org_role: 'leader', team_group: 'Core', last_active_at_ms: oldTs, busy: false }),
    makeSession({ slot_id: 'w1', name: 'worker-a', org_role: 'worker', team_group: 'Core', parent_slot_id: 'lead', last_active_at_ms: NOW_MS - 1000, busy: false }),
    makeSession({ slot_id: 'w2', name: 'worker-b', org_role: 'worker', team_group: 'Core', parent_slot_id: 'lead', last_active_at_ms: NOW_MS - 1000, busy: false }),
  ]

  const g1 = buildTopologyGraph({
    data: makeTopology({ nodes: baseNodes }),
    scope: 'local',
    activeOnly: true,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  assert.ok(
    g1.nodes.some((n) => n.id === sessionNodeId('lead')),
    'inactive enrolled ancestor of active worker must be preserved in activeOnly view',
  )

  // Flip worker-b to busy=true: positions must stay identical!
  const flippedNodes = baseNodes.map((n) => (n.slot_id === 'w2' ? { ...n, busy: true } : n))
  const g2 = buildTopologyGraph({
    data: makeTopology({ nodes: flippedNodes }),
    scope: 'local',
    activeOnly: true,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const pos1 = new Map(g1.nodes.map((n) => [n.id, n.position]))
  const pos2 = new Map(g2.nodes.map((n) => [n.id, n.position]))
  assert.deepEqual(pos2.get(sessionNodeId('w1')), pos1.get(sessionNodeId('w1')))
  assert.deepEqual(pos2.get(sessionNodeId('w2')), pos1.get(sessionNodeId('w2')))
})

test('reconcileNodesIncremental detects in-squad reparenting and preserves drag on pure status ticks', () => {
  const initialData = makeTopology({
    nodes: [
      makeSession({ slot_id: 'l1', name: 'leader-1', org_role: 'leader', team_group: 'Core' }),
      makeSession({ slot_id: 'l2', name: 'leader-2', org_role: 'leader', team_group: 'Core' }),
      makeSession({ slot_id: 'w1', name: 'worker-1', org_role: 'worker', team_group: 'Core', parent_slot_id: 'l1' }),
    ],
  })

  const cb1 = () => {}
  const cb2 = () => {}

  const g1 = buildTopologyGraph({
    data: initialData,
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: cb1,
    nowMs: NOW_MS,
  })

  // Simulate user dragging worker-1 to a custom position
  const dragged = g1.nodes.map((n) =>
    n.id === sessionNodeId('w1') ? { ...n, position: { x: 999, y: 888 } } : n,
  )

  // 1. Pure status tick (busy flips + new callback reference): drag position MUST be preserved AND callback updated
  const statusTickData = makeTopology({
    nodes: initialData.nodes.map((n) => (n.slot_id === 'w1' ? { ...n, busy: true } : n)),
  })
  const gStatus = buildTopologyGraph({
    data: statusTickData,
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: cb2,
    nowMs: NOW_MS,
  })
  const afterTick = reconcileNodesIncremental(dragged, gStatus.nodes, false)
  const w1AfterTick = afterTick.find((n) => n.id === sessionNodeId('w1'))
  assert.deepEqual(w1AfterTick.position, { x: 999, y: 888 }, 'drag position must survive pure status tick')
  assert.equal(w1AfterTick.data.session.busy, true)
  assert.equal(w1AfterTick.data.onQuickEnroll, cb2, 'callback ref must stay fresh')

  // 2. In-squad reparenting (w1 moves from l1 -> l2 within same Core squad): MUST trigger relayout!
  const reparentData = makeTopology({
    nodes: initialData.nodes.map((n) =>
      n.slot_id === 'w1' ? { ...n, parent_slot_id: 'l2' } : n,
    ),
  })
  const gReparent = buildTopologyGraph({
    data: reparentData,
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: cb2,
    nowMs: NOW_MS,
  })
  const afterReparent = reconcileNodesIncremental(afterTick, gReparent.nodes, false)
  const w1AfterReparent = afterReparent.find((n) => n.id === sessionNodeId('w1'))
  const w1BuiltReparent = gReparent.nodes.find((n) => n.id === sessionNodeId('w1'))
  assert.deepEqual(
    w1AfterReparent.position,
    w1BuiltReparent.position,
    'in-squad reparenting must reset stale drag coordinates to freshly laid-out position',
  )
  assert.notDeepEqual(w1AfterReparent.position, { x: 999, y: 888 })
})

test('sessionStatusMeta gates attention on running status', () => {
  const interruptedWithAttention = makeSession({
    status: 'interrupted',
    attention: 'stale approval prompt',
  })
  const meta = sessionStatusMeta(interruptedWithAttention)
  assert.equal(meta.label, '已中断')
  assert.equal(meta.live, false)
  assert.equal(meta.pulse, false)

  const runningWithAttention = makeSession({
    status: 'running',
    attention: 'need approval',
  })
  const liveMeta = sessionStatusMeta(runningWithAttention)
  assert.equal(liveMeta.label, '等你确认')
  assert.equal(liveMeta.live, true)
})
