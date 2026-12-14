import assert from 'node:assert/strict'
import test from 'node:test'
import { sessionStatusMeta } from './sessionStatus.ts'
import {
  buildTopologyGraph,
  channelNodeId,
  colleagueNodeId,
  fitFleetContainerToChildren,
  makeSquadFleetId,
  makeSubTeamGroupId,
  NODE_DIMENSIONS,
  normalizeSquadKey,
  pickAdaptiveGridCols,
  reconcileNodesIncremental,
  sessionNodeId,
  settleTopologyAfterDrag,
  SLACK_AGENTS_GROUP_ID,
  SLACK_CHANNELS_GROUP_ID,
  SLACK_HUMANS_GROUP_ID,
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

function absNodeBox(node, nodeById) {
  let x = node.position.x
  let y = node.position.y
  let parentId = node.parentId
  while (parentId) {
    const parent = nodeById.get(parentId)
    if (!parent) break
    x += parent.position.x
    y += parent.position.y
    parentId = parent.parentId
  }
  const w = node.width ?? node.initialWidth ?? NODE_DIMENSIONS[node.type]?.width ?? 0
  const h = node.height ?? node.initialHeight ?? NODE_DIMENSIONS[node.type]?.height ?? 0
  return { x1: x, y1: y, x2: x + w, y2: y + h }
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

test('first-run managedSessions=[] + unmanagedSessions>0 + grouped Slack right-wing has ZERO overlap', () => {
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
      { uid: 'U1', name: 'Alice', initials: 'AL', member_kind: 'human', is_owner: false, is_whitelisted: true, followed: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#ops'] },
      { uid: 'U2', name: 'Bob-Bot', initials: 'BB', member_kind: 'agent', is_owner: false, is_whitelisted: true, followed: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#ops'] },
      { uid: 'U3', name: 'Carol', initials: 'CA', member_kind: 'human', is_owner: false, is_whitelisted: true, followed: false, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#dev'] },
    ],
  })

  const graph = buildTopologyGraph({
    data,
    scope: 'all',
    activeOnly: false,
    showSlackTopics: true,
    showColleagues: true,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const orphanPool = graph.nodes.find((n) => n.id === 'orphan-pool')
  assert.ok(orphanPool, 'orphan-pool must exist')
  const orphanBox = nodeBox(orphanPool)

  const channelsGroup = graph.nodes.find((n) => n.id === SLACK_CHANNELS_GROUP_ID)
  const humansGroup = graph.nodes.find((n) => n.id === SLACK_HUMANS_GROUP_ID)
  const agentsGroup = graph.nodes.find((n) => n.id === SLACK_AGENTS_GROUP_ID)
  assert.ok(channelsGroup, 'slack-channels-group must exist')
  assert.ok(humansGroup, 'slack-humans-group must exist')
  assert.ok(agentsGroup, 'slack-agents-group must exist')

  const groupBoxes = [channelsGroup, humansGroup, agentsGroup].map((g) => ({
    id: g.id,
    box: nodeBox(g),
  }))

  // All Slack group frames sit strictly to the right of orphan-pool with ZERO overlap
  for (const { id, box } of groupBoxes) {
    assert.equal(boxesOverlap(orphanBox, box), false, `orphan-pool must not overlap ${id}`)
    assert.ok(box.x1 > orphanBox.x2, `${id} must sit strictly right of orphan-pool`)
  }

  // Group frames stack cleanly vertically with identical X and non-overlapping Y
  assert.equal(groupBoxes[0].box.x1, groupBoxes[1].box.x1)
  assert.equal(groupBoxes[1].box.x1, groupBoxes[2].box.x1)
  assert.ok(groupBoxes[1].box.y1 > groupBoxes[0].box.y2, 'humans group stacks below channels group')
  assert.ok(groupBoxes[2].box.y1 > groupBoxes[1].box.y2, 'agents group stacks below humans group')

  // Unfollowed colleague Carol (U3) must NOT be rendered
  assert.equal(graph.nodes.some((n) => n.id === colleagueNodeId('U3')), false)
  assert.equal(graph.nodes.find((n) => n.id === colleagueNodeId('U1'))?.parentId, SLACK_HUMANS_GROUP_ID)
  assert.equal(graph.nodes.find((n) => n.id === colleagueNodeId('U2'))?.parentId, SLACK_AGENTS_GROUP_ID)
  assert.equal(graph.nodes.find((n) => n.id === channelNodeId('C1'))?.parentId, SLACK_CHANNELS_GROUP_ID)
  assert.equal(graph.nodes.find((n) => n.id === channelNodeId('C2'))?.parentId, SLACK_CHANNELS_GROUP_ID)
})

test('grouped Slack channels frame has ZERO overlap against wide multi-squad session fleets', () => {
  const data = makeTopology({
    nodes: [
      makeSession({ slot_id: 'a1', name: 'lead-a', org_role: 'leader', team_group: 'Alpha' }),
      makeSession({ slot_id: 'a2', name: 'w-a1', org_role: 'worker', team_group: 'Alpha', parent_slot_id: 'a1' }),
      makeSession({ slot_id: 'a3', name: 'w-a2', org_role: 'worker', team_group: 'Alpha', parent_slot_id: 'a1' }),
      makeSession({ slot_id: 'b1', name: 'lead-b', org_role: 'leader', team_group: 'Beta' }),
      makeSession({ slot_id: 'b2', name: 'w-b1', org_role: 'worker', team_group: 'Beta', parent_slot_id: 'b1' }),
      makeSession({ slot_id: 'c1', name: 'solo-c', org_role: 'worker', team_group: 'Gamma' }),
    ],
    slack_channels: [
      { channel_id: 'C1', name: '#eng-release', worker_active: true, confidentiality: 'strict', bound_colleague_ids: ['U1'] },
      { channel_id: 'C2', name: '#ops-alerts', worker_active: false, confidentiality: 'strict', bound_colleague_ids: [] },
    ],
    slack_colleagues: [
      { uid: 'U_OWNER', name: 'Owner', initials: 'OW', member_kind: 'human', is_owner: true, is_whitelisted: true, followed: true, dm_locked: false, avatar_url: null, has_avatar: false, channels: ['#eng-release'] },
      { uid: 'U1', name: 'Maya', initials: 'MY', member_kind: 'human', is_owner: false, is_whitelisted: true, followed: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#eng-release'] },
    ],
  })

  const graph = buildTopologyGraph({
    data,
    scope: 'all',
    activeOnly: false,
    showSlackTopics: true,
    showColleagues: true,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const localTopNodes = graph.nodes.filter(
    (n) => !n.parentId && (n.type === 'directFleet' || n.type === 'session' || n.type === 'orphanPool' || n.type === 'moss' || n.type === 'owner'),
  )
  const slackGroups = graph.nodes.filter((n) => n.type === 'slackGroup')
  assert.equal(slackGroups.length, 2, 'channels + followed humans groups (owner is excluded, 0 followed agents)')

  for (const sg of slackGroups) {
    const sgBox = nodeBox(sg)
    for (const ln of localTopNodes) {
      const lBox = nodeBox(ln)
      assert.equal(boxesOverlap(lBox, sgBox), false, `Slack group ${sg.id} must not overlap ${ln.id}`)
      assert.ok(sgBox.x1 > lBox.x2, `Slack group ${sg.id} must sit strictly right of ${ln.id}`)
    }
  }

  // Owner must never appear as a SlackColleagueNode even if followed=true
  assert.equal(graph.nodes.some((n) => n.id === colleagueNodeId('U_OWNER')), false)
})

test('showSlackTopics (default true) & showColleagues (default false) visibility toggles work accurately', () => {
  const data = makeTopology({
    nodes: [makeSession({ slot_id: 's1', name: 'solo', team_group: 'Core' })],
    slack_channels: [
      { channel_id: 'C1', name: '#eng', worker_active: false, confidentiality: 'strict', bound_colleague_ids: ['U1', 'U2'] },
    ],
    slack_colleagues: [
      { uid: 'U1', name: 'Alice', initials: 'AL', member_kind: 'human', is_owner: false, is_whitelisted: true, followed: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#eng'] },
      { uid: 'U2', name: 'Bot', initials: 'BT', member_kind: 'agent', is_owner: false, is_whitelisted: true, followed: true, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#eng'] },
      { uid: 'U3', name: 'Unfollowed', initials: 'UN', member_kind: 'human', is_owner: false, is_whitelisted: true, followed: false, dm_locked: true, avatar_url: null, has_avatar: false, channels: ['#eng'] },
    ],
  })

  // 1. Defaults: showSlackTopics=true, showColleagues=false
  const gDefault = buildTopologyGraph({
    data,
    scope: 'all',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })
  assert.ok(gDefault.nodes.some((n) => n.id === SLACK_CHANNELS_GROUP_ID), 'channels group visible by default')
  assert.equal(gDefault.nodes.some((n) => n.id === SLACK_HUMANS_GROUP_ID), false, 'humans group hidden by default')
  assert.equal(gDefault.nodes.some((n) => n.id === SLACK_AGENTS_GROUP_ID), false, 'agents group hidden by default')
  assert.equal(gDefault.nodes.some((n) => n.type === 'slackColleague'), false)

  // 2. Both OFF: zero Slack nodes at all
  const gNone = buildTopologyGraph({
    data,
    scope: 'all',
    activeOnly: false,
    showSlackTopics: false,
    showColleagues: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })
  assert.equal(
    gNone.nodes.some((n) => n.type === 'slackGroup' || n.type === 'slackChannel' || n.type === 'slackColleague'),
    false,
    'disabling both toggles removes all Slack nodes so session tree centers cleanly',
  )

  // 3. Only colleagues ON (topics OFF): renders humans + agents groups, hides channels group
  const gColsOnly = buildTopologyGraph({
    data,
    scope: 'all',
    activeOnly: false,
    showSlackTopics: false,
    showColleagues: true,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })
  assert.equal(gColsOnly.nodes.some((n) => n.id === SLACK_CHANNELS_GROUP_ID), false)
  assert.ok(gColsOnly.nodes.some((n) => n.id === SLACK_HUMANS_GROUP_ID))
  assert.ok(gColsOnly.nodes.some((n) => n.id === SLACK_AGENTS_GROUP_ID))
  assert.equal(gColsOnly.nodes.some((n) => n.id === colleagueNodeId('U3')), false, 'unfollowed colleague stays hidden')
  assert.ok(
    gColsOnly.edges.some((e) => e.source === 'moss-kube' && e.target === SLACK_HUMANS_GROUP_ID),
    'moss-kube connects directly to first visible right-wing group',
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

test('wrapped org-tree caps fan-out to 2-4 columns with zero overlaps and draggable squad frames', () => {
  assert.equal(pickAdaptiveGridCols(1), 1)
  assert.equal(pickAdaptiveGridCols(2), 2)
  assert.equal(pickAdaptiveGridCols(3), 3)
  assert.equal(pickAdaptiveGridCols(4), 4)
  assert.equal(pickAdaptiveGridCols(5), 3)
  assert.equal(pickAdaptiveGridCols(6), 3)
  assert.equal(pickAdaptiveGridCols(7), 4)
  assert.equal(pickAdaptiveGridCols(9), 3)
  assert.equal(pickAdaptiveGridCols(10), 4)

  const leader = makeSession({
    slot_id: 'lead-1',
    name: 'lead-1',
    enrolled: true,
    org_role: 'leader',
    team_group: 'alpha-squad',
  })
  const workers = Array.from({ length: 5 }, (_, i) =>
    makeSession({
      slot_id: `w-${i + 1}`,
      name: `w-${i + 1}`,
      enrolled: true,
      parent_slot_id: 'lead-1',
      org_role: 'worker',
      team_group: 'alpha-squad',
    }),
  )
  const solo = makeSession({
    slot_id: 'solo-1',
    name: 'solo-1',
    enrolled: true,
    org_role: 'leader',
    team_group: 'solo-space',
  })

  const built = buildTopologyGraph({
    data: makeTopology({ nodes: [leader, ...workers, solo] }),
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const fleetId = makeSquadFleetId(normalizeSquadKey('alpha-squad'))
  const fleet = built.nodes.find((n) => n.id === fleetId)
  assert.ok(fleet, 'alpha-squad >= 2 gets a squad frame')
  assert.equal(fleet.draggable, true, 'squad frame must be draggable anywhere on the container')
  assert.equal(fleet.dragHandle, undefined, 'squad frame must not restrict dragging to header-only dragHandle')

  // 5 subordinates wrap 3+2 inside a subTeamGroup (compact width < 1050px, NOT ~1570px 1x5 line)
  assert.ok(fleet.width < 1050, `expected wrapped width < 1050, got ${fleet.width}`)

  // Single-session workspace stays standalone card (no squad frame)
  const soloFleet = built.nodes.find((n) => n.id === makeSquadFleetId(normalizeSquadKey('solo-space')))
  assert.equal(soloFleet, undefined, 'single-session workspace must stay standalone card')

  // Multi-row direct subordinates wrap cleanly inside a subTeamGroup with parent-before-child ordering
  const subTeamId = makeSubTeamGroupId('lead-1')
  const subTeam = built.nodes.find((n) => n.id === subTeamId)
  assert.ok(subTeam, '5 wrapped subordinates in multi-squad mode must create a subTeamGroup')
  assert.equal(subTeam.parentId, fleetId)
  assert.equal(subTeam.zIndex, 4)
  assert.equal(subTeam.draggable, true)
  assert.equal(subTeam.selectable, false)

  // Zero overlap across all 6 session cards inside alpha-squad (resolved in absolute coordinates)
  const nodeById = new Map(built.nodes.map((n) => [n.id, n]))
  const alphaSessions = built.nodes.filter(
    (n) => n.type === 'session' && (n.parentId === fleetId || n.parentId === subTeamId),
  )
  assert.equal(alphaSessions.length, 6)
  for (let i = 0; i < alphaSessions.length; i++) {
    for (let j = i + 1; j < alphaSessions.length; j++) {
      const a = alphaSessions[i]
      const b = alphaSessions[j]
      assert.equal(
        boxesOverlap(absNodeBox(a, nodeById), absNodeBox(b, nodeById)),
        false,
        `overlap between ${a.id} and ${b.id}`,
      )
    }
  }

  // selectedSquads filter isolates only the chosen squad
  const filtered = buildTopologyGraph({
    data: makeTopology({ nodes: [leader, ...workers, solo] }),
    scope: 'local',
    activeOnly: false,
    selectedSquads: ['solo-space'],
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })
  const filteredSessions = filtered.nodes.filter((n) => n.type === 'session')
  assert.deepEqual(
    filteredSessions.map((n) => n.id),
    [sessionNodeId('solo-1')],
  )
})

test('fitFleetContainerToChildren expands squad frame cleanly after dragging a child card', () => {
  const s1 = makeSession({ slot_id: 'a1', enrolled: true, team_group: 'drag-team' })
  const s2 = makeSession({ slot_id: 'a2', enrolled: true, team_group: 'drag-team' })
  const built = buildTopologyGraph({
    data: makeTopology({ nodes: [s1, s2] }),
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })
  const fleetId = makeSquadFleetId('drag-team')
  const origFleet = built.nodes.find((n) => n.id === fleetId)
  assert.ok(origFleet)

  // Simulate dragging child a2 300px further right and 180px further down
  const dragged = built.nodes.map((n) =>
    n.id === sessionNodeId('a2')
      ? { ...n, position: { x: n.position.x + 300, y: n.position.y + 180 } }
      : n,
  )
  const fitted = fitFleetContainerToChildren(dragged, fleetId)
  const nextFleet = fitted.find((n) => n.id === fleetId)
  assert.ok(nextFleet)
  assert.ok(nextFleet.width > origFleet.width, 'container width expanded to fit dragged child')
  assert.ok(nextFleet.height > origFleet.height, 'container height expanded to fit dragged child')
})

test('multi-squad 12-member tall squad + 4-member flat squad + 2 standalones align on Row 1 with 2x2 wrap and zero void', () => {
  const alphaNodes = [
    makeSession({ slot_id: 'alpha-l1', name: 'alpha-leader1', org_role: 'leader', team_group: 'alpha-studio' }),
    makeSession({ slot_id: 'alpha-l2', name: 'alpha-leader2', org_role: 'leader', team_group: 'alpha-studio', parent_slot_id: 'alpha-l1' }),
    ...Array.from({ length: 5 }, (_, i) =>
      makeSession({
        slot_id: `alpha-w${i + 1}`,
        name: `alpha-worker-${i + 1}`,
        org_role: 'worker',
        team_group: 'alpha-studio',
        parent_slot_id: 'alpha-l2',
      }),
    ),
    ...Array.from({ length: 5 }, (_, i) =>
      makeSession({
        slot_id: `alpha-d${i + 1}`,
        name: `alpha-direct-${i + 1}`,
        org_role: 'worker',
        team_group: 'alpha-studio',
      }),
    ),
  ]
  const betaNodes = Array.from({ length: 4 }, (_, i) =>
    makeSession({ slot_id: `beta-${i + 1}`, name: `beta-${i + 1}`, org_role: 'worker', team_group: 'beta-studio' }),
  )
  const standalones = [
    makeSession({ slot_id: 'gamma', name: 'gamma-solo-1', org_role: 'leader', team_group: 'gamma-solo-1' }),
    makeSession({ slot_id: 'delta', name: 'delta-solo-2', org_role: 'worker', team_group: 'delta-solo-2' }),
  ]

  const built = buildTopologyGraph({
    data: makeTopology({ nodes: [...alphaNodes, ...betaNodes, ...standalones] }),
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const alphaFleet = built.nodes.find((n) => n.id === makeSquadFleetId('alpha-studio'))
  const betaFleet = built.nodes.find((n) => n.id === makeSquadFleetId('beta-studio'))
  const gammaCard = built.nodes.find((n) => n.id === sessionNodeId('gamma'))
  const deltaCard = built.nodes.find((n) => n.id === sessionNodeId('delta'))
  assert.ok(alphaFleet && betaFleet && gammaCard && deltaCard)

  // Flat 4-member beta-studio wraps into balanced 2x2 grid (~644x436), not skinny 4x1 ribbon (~1268x252)
  assert.equal(betaFleet.width, 644, `expected 2x2 beta-studio width 644, got ${betaFleet.width}`)
  assert.equal(betaFleet.height, 436, `expected 2x2 beta-studio height 436, got ${betaFleet.height}`)

  // All 4 top-level workspaces sit cleanly side-by-side on Row 1 (identical Y)
  assert.equal(betaFleet.position.y, alphaFleet.position.y)
  assert.equal(gammaCard.position.y, alphaFleet.position.y)
  assert.equal(deltaCard.position.y, alphaFleet.position.y)

  // Zero bounding-box overlap across all top-level workspace nodes and all session cards
  const topWorkspaces = [alphaFleet, betaFleet, gammaCard, deltaCard]
  for (let i = 0; i < topWorkspaces.length; i++) {
    for (let j = i + 1; j < topWorkspaces.length; j++) {
      assert.equal(
        boxesOverlap(nodeBox(topWorkspaces[i]), nodeBox(topWorkspaces[j])),
        false,
        `top workspaces ${topWorkspaces[i].id} and ${topWorkspaces[j].id} must not overlap`,
      )
    }
  }

  const nodeById = new Map(built.nodes.map((n) => [n.id, n]))
  const allSessions = built.nodes.filter((n) => n.type === 'session')
  for (let i = 0; i < allSessions.length; i++) {
    for (let j = i + 1; j < allSessions.length; j++) {
      assert.equal(
        boxesOverlap(absNodeBox(allSessions[i], nodeById), absNodeBox(allSessions[j], nodeById)),
        false,
        `session cards ${allSessions[i].id} and ${allSessions[j].id} must not overlap`,
      )
    }
  }
})

test('2D balanced masonry packs overflowing squads under shorter columns with zero overlap and no giant void', () => {
  const tallSquad = [
    makeSession({ slot_id: 't-l1', name: 't-l1', org_role: 'leader', team_group: 'tall-squad' }),
    ...Array.from({ length: 8 }, (_, i) =>
      makeSession({
        slot_id: `t-w${i + 1}`,
        name: `t-w${i + 1}`,
        org_role: 'worker',
        team_group: 'tall-squad',
        parent_slot_id: 't-l1',
      }),
    ),
    ...Array.from({ length: 4 }, (_, i) =>
      makeSession({ slot_id: `t-d${i + 1}`, name: `t-d${i + 1}`, org_role: 'worker', team_group: 'tall-squad' }),
    ),
  ]
  const mediumSquads = ['med-a', 'med-b', 'med-c', 'med-d'].flatMap((grp) =>
    Array.from({ length: 4 }, (_, i) =>
      makeSession({ slot_id: `${grp}-${i + 1}`, name: `${grp}-${i + 1}`, org_role: 'worker', team_group: grp }),
    ),
  )

  const built = buildTopologyGraph({
    data: makeTopology({ nodes: [...tallSquad, ...mediumSquads] }),
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const fleets = built.nodes.filter((n) => n.type === 'directFleet')
  assert.equal(fleets.length, 5)
  const tallFleet = fleets.find((n) => n.id === makeSquadFleetId('tall-squad'))
  const wrappedFleets = fleets.filter((n) => n.position.y > tallFleet.position.y)
  assert.ok(wrappedFleets.length >= 1, 'with 5 squads, at least 1 squad wraps below Row 1')

  // Masonry places overflowing squad directly below a shorter Row-1 column (above tallFleet bottom), NOT below tallFleet
  const tallBottom = tallFleet.position.y + tallFleet.height
  assert.ok(
    wrappedFleets.some((f) => f.position.y < tallBottom),
    `expected wrapped squad to fill shorter column above tallFleet bottom (${tallBottom})`,
  )

  // Mathematically zero bounding-box overlap across all fleet containers
  for (let i = 0; i < fleets.length; i++) {
    for (let j = i + 1; j < fleets.length; j++) {
      assert.equal(
        boxesOverlap(nodeBox(fleets[i]), nodeBox(fleets[j])),
        false,
        `fleet overlap between ${fleets[i].id} and ${fleets[j].id}`,
      )
    }
  }
})

test('solo-squad mode expands 5 direct subordinates into 1 single 5-col row with 5 direct edges and 0 subTeamGroup', () => {
  assert.equal(pickAdaptiveGridCols(5, 5), 5)
  assert.equal(pickAdaptiveGridCols(6, 5), 3)
  assert.equal(pickAdaptiveGridCols(7, 5), 4)
  assert.equal(pickAdaptiveGridCols(9, 5), 5)

  const alphaNodes = [
    makeSession({ slot_id: 'alpha-l2', name: 'alpha-leader2', org_role: 'leader', team_group: 'alpha-studio' }),
    ...Array.from({ length: 5 }, (_, i) =>
      makeSession({
        slot_id: `alpha-w${i + 1}`,
        name: `alpha-worker-${i + 1}`,
        org_role: 'worker',
        team_group: 'alpha-studio',
        parent_slot_id: 'alpha-l2',
      }),
    ),
  ]
  const otherSquad = [
    makeSession({ slot_id: 'other-1', name: 'other-1', team_group: 'other-studio' }),
    makeSession({ slot_id: 'other-2', name: 'other-2', team_group: 'other-studio' }),
  ]

  const built = buildTopologyGraph({
    data: makeTopology({ nodes: [...alphaNodes, ...otherSquad] }),
    scope: 'local',
    activeOnly: false,
    selectedSquads: ['alpha-studio'],
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const subTeams = built.nodes.filter((n) => n.type === 'subTeamGroup')
  assert.equal(subTeams.length, 0, '5 subordinates fit on 1 single 5-col row in solo-squad mode -> 0 subTeamGroup')

  const fleetId = makeSquadFleetId('alpha-studio')
  const workers = built.nodes.filter(
    (n) => n.type === 'session' && n.id !== sessionNodeId('alpha-l2'),
  )
  assert.equal(workers.length, 5)
  for (const w of workers) {
    assert.equal(w.parentId, fleetId, 'single-row workers stay direct children of directFleet')
    assert.equal(w.position.y, workers[0].position.y, 'all 5 workers sit on the exact same single horizontal row')
  }

  const directLeaderEdges = built.edges.filter((e) => e.source === sessionNodeId('alpha-l2'))
  assert.equal(directLeaderEdges.length, 5, '1-to-5 direct reporting edges when all 5 fit on Row 1')
})

test('multi-row direct subordinates wrap into subTeamGroup with 1 clean edge, parent-before-child ordering, and container refit', () => {
  const buildAndAssert = (workerCount, extraNodes, selectedSquads) => {
    const leader = makeSession({
      slot_id: 'lead-x',
      name: 'alpha-leader2',
      org_role: 'leader',
      team_group: 'alpha-studio',
    })
    const workers = Array.from({ length: workerCount }, (_, i) =>
      makeSession({
        slot_id: `wx-${i + 1}`,
        name: `wx-${i + 1}`,
        org_role: 'worker',
        team_group: 'alpha-studio',
        parent_slot_id: 'lead-x',
        busy: i === 0,
      }),
    )

    const built = buildTopologyGraph({
      data: makeTopology({ nodes: [leader, ...workers, ...extraNodes] }),
      scope: 'local',
      activeOnly: false,
      selectedSquads,
      searchQuery: 'wx-3',
      enrollingSlotIds: new Set(),
      onQuickEnroll: () => {},
      nowMs: NOW_MS,
    })

    const fleetId = makeSquadFleetId('alpha-studio')
    const subTeamId = makeSubTeamGroupId('lead-x')
    const fleetIdx = built.nodes.findIndex((n) => n.id === fleetId)
    const subTeamIdx = built.nodes.findIndex((n) => n.id === subTeamId)
    assert.ok(fleetIdx >= 0 && subTeamIdx > fleetIdx, 'directFleet must appear before subTeamGroup')

    const subTeam = built.nodes[subTeamIdx]
    assert.equal(subTeam.type, 'subTeamGroup')
    assert.equal(subTeam.parentId, fleetId)
    assert.equal(subTeam.data.kind, 'subTeamGroup')
    assert.equal(subTeam.data.leaderName, 'alpha-leader2')
    assert.equal(subTeam.data.count, workerCount)
    assert.equal(subTeam.data.busyCount, 1)
    assert.equal(subTeam.data.dimmed, false, 'search match inside subTeamGroup keeps it un-dimmed')
    assert.equal(built.nodes[fleetIdx].data.dimmed, false, 'search match inside subTeamGroup keeps fleet un-dimmed')

    for (const w of workers) {
      const wIdx = built.nodes.findIndex((n) => n.id === sessionNodeId(w.slot_id))
      assert.ok(wIdx > subTeamIdx, `member ${w.slot_id} must appear strictly after subTeamGroup`)
      assert.equal(built.nodes[wIdx].parentId, subTeamId)
    }

    const outgoingFromLeader = built.edges.filter((e) => e.source === sessionNodeId('lead-x'))
    assert.equal(outgoingFromLeader.length, 1, 'leader must emit exactly 1 reporting edge to subTeamGroup')
    assert.equal(outgoingFromLeader[0].target, subTeamId)
    assert.equal(outgoingFromLeader[0].sourceHandle, 'bottom')
    assert.equal(outgoingFromLeader[0].targetHandle, 'top')

    // Zero individual leader -> wrapped worker edges
    const directChildEdges = built.edges.filter(
      (e) => e.source === sessionNodeId('lead-x') && e.target.startsWith('session:wx-'),
    )
    assert.equal(directChildEdges.length, 0)

    // Dragging the last worker past the right & bottom edge refits BOTH subTeamGroup and enclosing directFleet
    const origSubTeam = subTeam
    const origFleet = built.nodes[fleetIdx]
    const lastWorkerId = sessionNodeId(`wx-${workerCount}`)
    const dragged = built.nodes.map((n) =>
      n.id === lastWorkerId
        ? { ...n, position: { x: n.position.x + 500, y: n.position.y + 240 } }
        : n,
    )
    const refitted = fitFleetContainerToChildren(dragged, subTeamId)
    const nextSubTeam = refitted.find((n) => n.id === subTeamId)
    const nextFleet = refitted.find((n) => n.id === fleetId)
    assert.ok(nextSubTeam.width > origSubTeam.width, `expected subTeam width > ${origSubTeam.width}, got ${nextSubTeam.width}`)
    assert.ok(nextSubTeam.height > origSubTeam.height, `expected subTeam height > ${origSubTeam.height}, got ${nextSubTeam.height}`)
    assert.ok(nextFleet.width > origFleet.width, `expected fleet width > ${origFleet.width}, got ${nextFleet.width}`)
    assert.ok(nextFleet.height > origFleet.height, `expected fleet height > ${origFleet.height}, got ${nextFleet.height}`)

    // Pure status tick inside subTeamGroup updates busyCount while preserving user drag positions
    const draggedInBounds = built.nodes.map((n) =>
      n.id === sessionNodeId('wx-2')
        ? { ...n, position: { x: n.position.x + 12, y: n.position.y + 8 } }
        : n,
    )
    const busyTickBuilt = buildTopologyGraph({
      data: makeTopology({
        nodes: [
          leader,
          ...workers.map((w, idx) => (idx === 1 ? { ...w, busy: true } : w)),
          ...extraNodes,
        ],
      }),
      scope: 'local',
      activeOnly: false,
      selectedSquads,
      searchQuery: 'wx-3',
      enrollingSlotIds: new Set(),
      onQuickEnroll: () => {},
      nowMs: NOW_MS,
    })
    const afterTick = reconcileNodesIncremental(draggedInBounds, busyTickBuilt.nodes, false)
    const wx2AfterTick = afterTick.find((n) => n.id === sessionNodeId('wx-2'))
    const subTeamAfterTick = afterTick.find((n) => n.id === subTeamId)
    assert.deepEqual(
      wx2AfterTick.position,
      draggedInBounds.find((n) => n.id === sessionNodeId('wx-2')).position,
      'status tick must preserve in-group card drag position',
    )
    assert.equal(subTeamAfterTick.data.busyCount, 2, 'subTeamGroup busyCount must update on status tick')
  }

  // Case 1: 5 workers in multi-squad mode (3+2 -> subTeamGroup)
  buildAndAssert(
    5,
    [makeSession({ slot_id: 'peer-1', name: 'peer-1', team_group: 'other-studio' })],
    undefined,
  )

  // Case 2: 7 workers in solo-squad mode (4+3 -> subTeamGroup)
  buildAndAssert(7, [], ['alpha-studio'])
})

test('settleTopologyAfterDrag resolves in-group card overlaps, expands containers, pushes sibling squads apart, and preserves drag across status ticks', () => {
  const alphaNodes = [
    makeSession({ slot_id: 'al-lead', name: 'alpha-lead', org_role: 'leader', team_group: 'alpha-studio' }),
    ...Array.from({ length: 5 }, (_, i) =>
      makeSession({
        slot_id: `al-w${i + 1}`,
        name: `alpha-w${i + 1}`,
        org_role: 'worker',
        team_group: 'alpha-studio',
        parent_slot_id: 'al-lead',
      }),
    ),
  ]
  const betaNodes = Array.from({ length: 4 }, (_, i) =>
    makeSession({ slot_id: `bt-${i + 1}`, name: `beta-${i + 1}`, org_role: 'worker', team_group: 'beta-studio' }),
  )

  const built = buildTopologyGraph({
    data: makeTopology({ nodes: [...alphaNodes, ...betaNodes] }),
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })

  const alphaFleetId = makeSquadFleetId('alpha-studio')
  const betaFleetId = makeSquadFleetId('beta-studio')
  const subTeamId = makeSubTeamGroupId('al-lead')
  const alphaFleet = built.nodes.find((n) => n.id === alphaFleetId)
  assert.ok(alphaFleet)
  assert.equal(alphaFleet.draggable, true, 'directFleet must be draggable anywhere on the frame')
  assert.equal(alphaFleet.dragHandle, undefined, 'directFleet must not restrict dragging to header-only dragHandle')

  // Simulate dragging al-w5 right on top of al-w3 AND extending past alpha-studio into beta-studio
  const w3 = built.nodes.find((n) => n.id === sessionNodeId('al-w3'))
  const w5Id = sessionNodeId('al-w5')
  assert.ok(w3)
  const dragged = built.nodes.map((n) =>
    n.id === w5Id
      ? { ...n, position: { x: w3.position.x + 120, y: w3.position.y } }
      : n,
  )

  const settled = settleTopologyAfterDrag(dragged, w5Id)
  const nodeById = new Map(settled.map((n) => [n.id, n]))

  // 1. Zero overlap among sibling cards inside subTeamGroup
  const subMembers = settled.filter((n) => n.parentId === subTeamId)
  for (let i = 0; i < subMembers.length; i++) {
    for (let j = i + 1; j < subMembers.length; j++) {
      assert.equal(
        boxesOverlap(nodeBox(subMembers[i]), nodeBox(subMembers[j])),
        false,
        `in-group cards ${subMembers[i].id} and ${subMembers[j].id} must not overlap after drag`,
      )
    }
  }

  // 2. Zero overlap between expanded alpha-studio and neighboring beta-studio
  const settledAlpha = nodeById.get(alphaFleetId)
  const settledBeta = nodeById.get(betaFleetId)
  assert.ok(settledAlpha && settledBeta)
  assert.equal(
    boxesOverlap(nodeBox(settledAlpha), nodeBox(settledBeta)),
    false,
    'expanding alpha-studio must push beta-studio clear with zero overlap',
  )
  assert.ok(
    settledBeta.position.x >= settledAlpha.position.x + settledAlpha.width + 56,
    'beta-studio must keep >= 56px horizontal breathing room from expanded alpha-studio',
  )

  // 3. Subsequent SSE status tick must preserve resized container & dragged card positions
  const tickBuilt = buildTopologyGraph({
    data: makeTopology({
      nodes: [...alphaNodes.map((n, i) => (i === 1 ? { ...n, busy: true } : n)), ...betaNodes],
    }),
    scope: 'local',
    activeOnly: false,
    searchQuery: '',
    enrollingSlotIds: new Set(),
    onQuickEnroll: () => {},
    nowMs: NOW_MS,
  })
  const afterTick = reconcileNodesIncremental(settled, tickBuilt.nodes, false)
  const alphaAfterTick = afterTick.find((n) => n.id === alphaFleetId)
  const betaAfterTick = afterTick.find((n) => n.id === betaFleetId)
  assert.equal(alphaAfterTick.width, settledAlpha.width, 'status tick must keep resized fleet width')
  assert.deepEqual(betaAfterTick.position, settledBeta.position, 'status tick must keep pushed sibling fleet position')

  // 4. Dragging beta-studio directly onto alpha-studio pushes them cleanly apart with zero overlap
  const draggedFleet = settled.map((n) =>
    n.id === betaFleetId
      ? { ...n, position: { x: settledAlpha.position.x + 80, y: settledAlpha.position.y + 40 } }
      : n,
  )
  const settledFleet = settleTopologyAfterDrag(draggedFleet, betaFleetId)
  const a2 = settledFleet.find((n) => n.id === alphaFleetId)
  const b2 = settledFleet.find((n) => n.id === betaFleetId)
  assert.equal(
    boxesOverlap(nodeBox(a2), nodeBox(b2)),
    false,
    'dragging beta-studio onto alpha-studio must settle with zero overlap',
  )
})
