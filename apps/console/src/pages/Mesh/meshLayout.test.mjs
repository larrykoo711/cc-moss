import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import {
  buildMeshTopologyGraph,
  computeMeshHudReadiness,
  extractPeerCardTelemetry,
  formatShortAppVersion,
  formatZoneReadinessLabel,
  hasPeerTelemetry,
  MESH_LOCAL_NODE_ID,
  MESH_NODE_DIMENSIONS,
  meshPeerNodeId,
  meshZoneNodeId,
  reconcileMeshNodesIncremental,
  resolvePeerRouteInfo,
} from './meshLayout.ts'

const here = dirname(fileURLToPath(import.meta.url))

function boxOf(node) {
  const fallback =
    node.type === 'meshLocal'
      ? MESH_NODE_DIMENSIONS.meshLocal
      : node.type === 'meshIsolationWall'
        ? MESH_NODE_DIMENSIONS.meshIsolationWall
        : MESH_NODE_DIMENSIONS.meshPeer
  const w = node.width ?? node.style?.width ?? node.initialWidth ?? fallback.width
  const h = node.height ?? node.style?.height ?? node.initialHeight ?? fallback.height
  return {
    x1: node.position.x,
    y1: node.position.y,
    x2: node.position.x + w,
    y2: node.position.y + h,
    cx: node.position.x + w / 2,
    cy: node.position.y + h / 2,
    w,
    h,
  }
}

function boxesOverlap(a, b) {
  return a.x1 < b.x2 && a.x2 > b.x1 && a.y1 < b.y2 && a.y2 > b.y1
}

function makePeer(overrides = {}) {
  return {
    peer: 'peer-a',
    zone: 'home',
    role_hint: 'router',
    is_primary_hub: false,
    state: 'ws_connected',
    peer_node_state: 'ready',
    ws_configured: true,
    psk_configured: true,
    rtt_ms: 12,
    rtt_history_ms: [14, 13, 12],
    last_seen_ms: 1_750_000_000_000,
    last_error: null,
    outbox_depth: 0,
    via_hub: null,
    hop_count: 1,
    allow_inbound: true,
    allow_outbound: true,
    ...overrides,
  }
}

function makeDualZoneSedTopology(overrides = {}) {
  return {
    schema: 1,
    device_id: 'laptop-main',
    role: 'sed',
    listen_addr: null,
    allow_cross_zone_relay: false,
    local_node_state: 'ready',
    uds_active: true,
    updated_at_ms: 1_750_000_000_000,
    zones: [
      { name: 'home', hubs: ['home-hub'], allow_intra_zone_failover: true },
      { name: 'office', hubs: ['office-hub-1', 'office-hub-2'], allow_intra_zone_failover: true },
    ],
    peers: [
      makePeer({ peer: 'home-hub', zone: 'home', is_primary_hub: true, rtt_ms: 9 }),
      makePeer({
        peer: 'home-mini',
        zone: 'home',
        role_hint: 'sed',
        state: 'ws_sleeping',
        peer_node_state: 'sleeping',
        ws_configured: false,
        psk_configured: false,
        rtt_ms: 14,
        outbox_depth: 2,
        via_hub: 'home-hub',
        hop_count: 2,
      }),
      makePeer({ peer: 'office-hub-1', zone: 'office', is_primary_hub: true, rtt_ms: 21 }),
      makePeer({
        peer: 'office-hub-2',
        zone: 'office',
        is_primary_hub: false,
        state: 'standby',
        rtt_ms: 27,
      }),
    ],
    edges: [
      {
        source: 'laptop-main',
        target: 'home-hub',
        zone: 'home',
        kind: 'direct_ws',
        state: 'active',
        rtt_ms: 9,
        hop_count: 1,
      },
      {
        source: 'home-hub',
        target: 'home-mini',
        zone: 'home',
        kind: 'multi_hop',
        state: 'sleeping',
        rtt_ms: 14,
        hop_count: 2,
      },
      {
        source: 'laptop-main',
        target: 'office-hub-1',
        zone: 'office',
        kind: 'direct_ws',
        state: 'active',
        rtt_ms: 21,
        hop_count: 1,
      },
      {
        source: 'laptop-main',
        target: 'office-hub-2',
        zone: 'office',
        kind: 'standby_failover',
        state: 'standby',
        rtt_ms: 27,
        hop_count: 1,
      },
    ],
    recent_events: [],
    stats: {
      zone_count: 2,
      peer_count: 4,
      connected_count: 2,
      standby_count: 1,
      sleeping_count: 1,
      outbox_total: 2,
      avg_rtt_ms: 18,
    },
    ...overrides,
  }
}

test('SED dual-zone layout emits 2 zone swimlanes and a centered isolation wall when allow_cross_zone_relay is false', () => {
  const graph = buildMeshTopologyGraph(makeDualZoneSedTopology())

  const localNode = graph.nodes.find((n) => n.id === MESH_LOCAL_NODE_ID)
  const zoneNodes = graph.nodes.filter((n) => n.type === 'meshZone')
  const wallNodes = graph.nodes.filter((n) => n.type === 'meshIsolationWall')
  const peerNodes = graph.nodes.filter((n) => n.type === 'meshPeer')

  assert.ok(localNode, 'must emit local SED node')
  assert.equal(zoneNodes.length, 2, 'must emit 2 zone swimlane containers')
  assert.equal(wallNodes.length, 1, 'must emit 1 centered isolation wall between isolated zones')
  assert.equal(peerNodes.length, 4, 'must emit all 4 peer nodes')

  const localBox = boxOf(localNode)
  assert.equal(localBox.cx, 0, 'local controller must be horizontally centered at x = 0')
  assert.equal(localBox.y1, 0, 'local controller must sit at y = 0')

  const homeZone = graph.nodes.find((n) => n.id === meshZoneNodeId('home'))
  const officeZone = graph.nodes.find((n) => n.id === meshZoneNodeId('office'))
  assert.ok(homeZone && officeZone)

  const homeBox = boxOf(homeZone)
  const officeBox = boxOf(officeZone)
  const wallBox = boxOf(wallNodes[0])

  assert.ok(homeBox.x2 < officeBox.x1, 'home zone must sit to the left of office zone')
  assert.equal(homeBox.y1, officeBox.y1, 'adjacent zone swimlanes must top-align cleanly')
  assert.ok(
    wallBox.h >= Math.max(homeBox.h, officeBox.h),
    'isolation wall must span at least the tallest adjacent zone swimlane',
  )
  assert.ok(
    wallBox.x1 >= homeBox.x2 && wallBox.x2 <= officeBox.x1,
    'isolation wall must sit strictly in the gap between home and office zones',
  )

  // Every peer must sit cleanly inside its own zone container
  for (const pNode of peerNodes) {
    const pBox = boxOf(pNode)
    const zoneId = meshZoneNodeId(pNode.data.peer.zone)
    const zBox = boxOf(graph.nodes.find((n) => n.id === zoneId))
    assert.ok(
      pBox.x1 >= zBox.x1 && pBox.x2 <= zBox.x2 && pBox.y1 >= zBox.y1 && pBox.y2 <= zBox.y2,
      `peer ${pNode.data.peer.peer} must lie strictly inside ${zoneId}`,
    )
  }

  // Zero bounding-box overlap among interactive cards (local + all peers)
  const interactive = [localNode, ...peerNodes]
  for (let i = 0; i < interactive.length; i++) {
    for (let j = i + 1; j < interactive.length; j++) {
      assert.equal(
        boxesOverlap(boxOf(interactive[i]), boxOf(interactive[j])),
        false,
        `nodes ${interactive[i].id} and ${interactive[j].id} must not overlap`,
      )
    }
  }

  // Multi-hop child home-mini must sit beneath its via_hub home-hub
  const hubBox = boxOf(graph.nodes.find((n) => n.id === meshPeerNodeId('home-hub')))
  const miniBox = boxOf(graph.nodes.find((n) => n.id === meshPeerNodeId('home-mini')))
  assert.ok(miniBox.y1 > hubBox.y2, 'multi-hop peer must sit vertically beneath its via_hub')
})

test('SED dual-zone layout omits isolation wall when allow_cross_zone_relay is true', () => {
  const graph = buildMeshTopologyGraph(makeDualZoneSedTopology({ allow_cross_zone_relay: true }))
  const zoneNodes = graph.nodes.filter((n) => n.type === 'meshZone')
  const wallNodes = graph.nodes.filter((n) => n.type === 'meshIsolationWall')

  assert.equal(zoneNodes.length, 2)
  assert.equal(wallNodes.length, 0, 'must not emit isolation wall when cross-zone relay is allowed')
})

test('SED 3-zone layout distributes all 3 zones evenly with isolation walls between adjacent zones', () => {
  const topo = makeDualZoneSedTopology({
    zones: [
      { name: 'home', hubs: ['home-hub'], allow_intra_zone_failover: true },
      { name: 'office', hubs: ['office-hub-1'], allow_intra_zone_failover: true },
      { name: 'lab', hubs: ['lab-hub'], allow_intra_zone_failover: false },
    ],
    peers: [
      makePeer({ peer: 'home-hub', zone: 'home', is_primary_hub: true }),
      makePeer({ peer: 'office-hub-1', zone: 'office', is_primary_hub: true }),
      makePeer({ peer: 'lab-hub', zone: 'lab', is_primary_hub: true }),
    ],
    edges: [
      { source: 'laptop-main', target: 'home-hub', zone: 'home', kind: 'direct_ws', state: 'active', rtt_ms: 8, hop_count: 1 },
      { source: 'laptop-main', target: 'office-hub-1', zone: 'office', kind: 'direct_ws', state: 'active', rtt_ms: 19, hop_count: 1 },
      { source: 'laptop-main', target: 'lab-hub', zone: 'lab', kind: 'direct_ws', state: 'active', rtt_ms: 33, hop_count: 1 },
    ],
  })

  const graph = buildMeshTopologyGraph(topo)
  const zoneNodes = graph.nodes.filter((n) => n.type === 'meshZone')
  const wallNodes = graph.nodes.filter((n) => n.type === 'meshIsolationWall')

  assert.equal(zoneNodes.length, 3)
  assert.equal(wallNodes.length, 2, 'must emit isolation wall between each adjacent zone pair')
  assert.deepEqual(
    zoneNodes.map((z) => z.data.zoneKey),
    ['home', 'office', 'lab'],
  )
})

test('Router perspective centers local Hub and arranges only same-zone peers symmetrically with backbone_ws edges', () => {
  const routerTopo = {
    schema: 1,
    device_id: 'office-hub-1',
    role: 'router',
    listen_addr: '0.0.0.0:17430',
    allow_cross_zone_relay: false,
    local_node_state: 'ready',
    uds_active: true,
    updated_at_ms: 1_750_000_000_000,
    zones: [{ name: 'office', hubs: ['office-hub-1', 'office-hub-2'], allow_intra_zone_failover: true }],
    peers: [
      makePeer({ peer: 'laptop-main', zone: 'office', role_hint: 'sed', rtt_ms: 18 }),
      makePeer({ peer: 'macbook-dev', zone: 'office', role_hint: 'sed', rtt_ms: 24 }),
      makePeer({ peer: 'office-hub-2', zone: 'office', role_hint: 'router', rtt_ms: 4 }),
    ],
    edges: [
      { source: 'office-hub-1', target: 'laptop-main', zone: 'office', kind: 'direct_ws', state: 'active', rtt_ms: 18, hop_count: 1 },
      { source: 'office-hub-1', target: 'macbook-dev', zone: 'office', kind: 'direct_ws', state: 'active', rtt_ms: 24, hop_count: 1 },
      { source: 'office-hub-1', target: 'office-hub-2', zone: 'office', kind: 'backbone_ws', state: 'active', rtt_ms: 4, hop_count: 1 },
    ],
    recent_events: [],
    stats: {
      zone_count: 1,
      peer_count: 3,
      connected_count: 3,
      standby_count: 0,
      sleeping_count: 0,
      outbox_total: 0,
      avg_rtt_ms: 15,
    },
  }

  const graph = buildMeshTopologyGraph(routerTopo)

  const localNode = graph.nodes.find((n) => n.id === MESH_LOCAL_NODE_ID)
  const wallNodes = graph.nodes.filter((n) => n.type === 'meshIsolationWall')
  const peerNodes = graph.nodes.filter((n) => n.type === 'meshPeer')

  assert.ok(localNode)
  assert.equal(wallNodes.length, 0, 'Router perspective must never emit cross-zone isolation walls')
  assert.equal(peerNodes.length, 3, 'Router perspective must strictly display only peers in response')
  assert.equal(boxOf(localNode).cx, 0, 'local Hub must be centered at x = 0')
  assert.equal(localNode.data.zoneLabel, '工作 · Office')

  const sedBox = boxOf(graph.nodes.find((n) => n.id === meshPeerNodeId('laptop-main')))
  const backboneBox = boxOf(graph.nodes.find((n) => n.id === meshPeerNodeId('office-hub-2')))
  assert.ok(sedBox.cx < 0, 'SED controller must sit on left wing of Hub')
  assert.ok(backboneBox.cx > 0, 'same-zone backbone Router must sit on right wing of Hub')

  const sedEdge = graph.edges.find((e) => e.target === meshPeerNodeId('laptop-main'))
  const backboneEdge = graph.edges.find((e) => e.target === meshPeerNodeId('office-hub-2'))
  assert.equal(sedEdge?.sourceHandle, 'left')
  assert.equal(sedEdge?.targetHandle, 'right')
  assert.equal(backboneEdge?.sourceHandle, 'right')
  assert.equal(backboneEdge?.targetHandle, 'left')
  assert.equal(backboneEdge?.data.tone, 'indigo')
  assert.equal(backboneEdge?.data.animatedFlow, true)
  assert.ok(backboneEdge?.data.label.includes('区内骨干'))

  // Zero overlap between local Hub and peers
  const interactive = [localNode, ...peerNodes]
  for (let i = 0; i < interactive.length; i++) {
    for (let j = i + 1; j < interactive.length; j++) {
      assert.equal(boxesOverlap(boxOf(interactive[i]), boxOf(interactive[j])), false)
    }
  }
})

test('Edge mapping cleanly models direct_ws, backbone_ws, standby_failover, multi_hop, ssh_fallback, sleeping, and degraded', () => {
  const topo = {
    schema: 1,
    device_id: 'laptop-main',
    role: 'sed',
    listen_addr: null,
    allow_cross_zone_relay: false,
    local_node_state: 'ready',
    uds_active: true,
    updated_at_ms: 1_750_000_000_000,
    zones: [{ name: 'home', hubs: ['hub-a'], allow_intra_zone_failover: true }],
    peers: [
      makePeer({ peer: 'hub-a', zone: 'home', is_primary_hub: true, rtt_ms: 8 }),
      makePeer({ peer: 'hub-b', zone: 'home', state: 'standby', rtt_ms: 15 }),
      makePeer({ peer: 'mini-active', zone: 'home', role_hint: 'sed', via_hub: 'hub-a', hop_count: 2, rtt_ms: 11 }),
      makePeer({ peer: 'mini-sleep', zone: 'home', role_hint: 'sed', state: 'ws_sleeping', via_hub: 'hub-a', hop_count: 2 }),
      makePeer({ peer: 'box-ssh', zone: 'home', role_hint: 'sed', state: 'ssh_only', ws_configured: false, rtt_ms: null }),
      makePeer({ peer: 'box-deg', zone: 'home', role_hint: 'sed', state: 'ws_reconnecting', rtt_ms: null }),
    ],
    edges: [
      { source: 'laptop-main', target: 'hub-a', zone: 'home', kind: 'direct_ws', state: 'active', rtt_ms: 8, hop_count: 1 },
      { source: 'laptop-main', target: 'hub-b', zone: 'home', kind: 'standby_failover', state: 'standby', rtt_ms: 15, hop_count: 1 },
      { source: 'hub-a', target: 'mini-active', zone: 'home', kind: 'multi_hop', state: 'active', rtt_ms: 11, hop_count: 2 },
      { source: 'hub-a', target: 'mini-sleep', zone: 'home', kind: 'multi_hop', state: 'sleeping', rtt_ms: null, hop_count: 2 },
      { source: 'laptop-main', target: 'box-ssh', zone: 'home', kind: 'ssh_fallback', state: 'standby', rtt_ms: null, hop_count: 1 },
      { source: 'laptop-main', target: 'box-deg', zone: 'home', kind: 'direct_ws', state: 'degraded', rtt_ms: null, hop_count: 1 },
    ],
    recent_events: [],
    stats: {
      zone_count: 1,
      peer_count: 6,
      connected_count: 2,
      standby_count: 1,
      sleeping_count: 1,
      outbox_total: 0,
      avg_rtt_ms: 11,
    },
  }

  const graph = buildMeshTopologyGraph(topo)
  const edgeTo = (peer) => graph.edges.find((e) => e.target === meshPeerNodeId(peer))

  const direct = edgeTo('hub-a')
  assert.equal(direct?.data.animatedFlow, true)
  assert.equal(direct?.data.dashed, false)
  assert.equal(direct?.data.label, '8ms')

  const standby = edgeTo('hub-b')
  assert.equal(standby?.data.animatedFlow, false)
  assert.equal(standby?.data.dashed, true)
  assert.equal(standby?.data.label, '2s 接管')

  const hopActive = edgeTo('mini-active')
  assert.equal(hopActive?.source, meshPeerNodeId('hub-a'))
  assert.equal(hopActive?.data.animatedFlow, true)
  assert.ok(hopActive?.data.label.startsWith('经由 hub-a'))

  const hopSleep = edgeTo('mini-sleep')
  assert.equal(hopSleep?.data.animatedFlow, false)
  assert.equal(hopSleep?.data.dashed, true)
  assert.equal(hopSleep?.data.label, '休眠代收')

  const ssh = edgeTo('box-ssh')
  assert.equal(ssh?.data.dashed, true)
  assert.equal(ssh?.data.label, 'SSH 备用')

  const degraded = edgeTo('box-deg')
  assert.equal(degraded?.data.dashed, true)
  assert.equal(degraded?.data.tone, 'warn')
  assert.equal(degraded?.data.label, '重连中')
})

test('reconcileMeshNodesIncremental preserves dragged peer positions and resets on forceRelayout', () => {
  const initial = buildMeshTopologyGraph(makeDualZoneSedTopology())
  const dragged = initial.nodes.map((n) =>
    n.id === meshPeerNodeId('home-hub') ? { ...n, position: { x: 999, y: 777 } } : n,
  )

  const updatedTopo = makeDualZoneSedTopology()
  updatedTopo.peers[0].rtt_ms = 5
  const next = buildMeshTopologyGraph(updatedTopo)

  const reconciled = reconcileMeshNodesIncremental(dragged, next.nodes, false)
  const kept = reconciled.find((n) => n.id === meshPeerNodeId('home-hub'))
  assert.deepEqual(kept?.position, { x: 999, y: 777 })
  assert.equal(kept?.data.peer.rtt_ms, 5)

  const reset = reconcileMeshNodesIncremental(dragged, next.nodes, true)
  const resetHub = reset.find((n) => n.id === meshPeerNodeId('home-hub'))
  assert.notDeepEqual(resetHub?.position, { x: 999, y: 777 })
})

test('Static UI hygiene gates pass on all pages/Mesh/*.{ts,tsx} files', () => {
  const files = readdirSync(here).filter((f) => f.endsWith('.ts') || f.endsWith('.tsx'))
  assert.ok(files.length >= 4, 'expected meshLayout.ts, MeshNodes.tsx, MeshNodeDrawer.tsx, MeshTopologyCanvas.tsx')

  for (const filename of files) {
    const src = readFileSync(resolve(here, filename), 'utf8')
    assert.ok(!/#[0-9a-fA-F]{3,8}\b/.test(src), `${filename} must not use hardcoded hex colors`)
    assert.ok(!/\btransition-all\b/.test(src), `${filename} must not use transition-all`)
    assert.ok(!/<[a-z][^>]*\btitle=/.test(src), `${filename} must not use native title=`)
    assert.ok(!/text-\[(?:9|10|11)px\]/.test(src), `${filename} must not use 9-11px micro-text`)
    assert.ok(!/\bdisabled:pointer-events-none\b/.test(src), `${filename} must not use disabled:pointer-events-none`)
    assert.ok(!/<select(?:\s|>|$)/.test(src), `${filename} must not use native <select>`)
    assert.ok(
      !/from\s+['"](?:lucide-react|framer-motion|motion)/.test(src),
      `${filename} must not import blacklisted UI libraries`,
    )
  }

  const drawerSrc = readFileSync(resolve(here, 'MeshNodeDrawer.tsx'), 'utf8')
  assert.ok(drawerSrc.includes('useNetworkFreeze'), 'MeshNodeDrawer must guard actions with useNetworkFreeze')
  assert.ok(drawerSrc.includes('peer.outbox_depth > 0'), 'Flush button must only appear when outbox_depth > 0')
  assert.ok(!drawerSrc.includes('ev.message'), 'MeshNodeDrawer activity list must never dump raw message body')

  const canvasSrc = readFileSync(resolve(here, 'MeshTopologyCanvas.tsx'), 'utf8')
  assert.ok(canvasSrc.includes('cachedMeshTopology'), 'MeshTopologyCanvas must keep module-level SWR cache')
  assert.ok(canvasSrc.includes("event.kind !== 'mesh'"), 'MeshTopologyCanvas must subscribe to mesh SSE events')
  assert.ok(canvasSrc.includes('useDashboardRefresh'), 'MeshTopologyCanvas must integrate useDashboardRefresh')
  assert.ok(canvasSrc.includes("layoutMode: 'fixed'"), 'MeshTopologyCanvas must set fixed layoutMode')
  assert.ok(canvasSrc.includes('center: headerCenter'), 'MeshTopologyCanvas must forward headerCenter')
})

test('Standby hub readiness counts show clear direct + standby HUD and zone ready counts without false failure', () => {
  // Healthy 3-peer topology: 2 connected + 1 standby -> all 3 ready (green dot, "2 直连 · 1 热备")
  const allReadyTopo = makeDualZoneSedTopology({
    peers: [
      makePeer({ peer: 'home-hub', zone: 'home', is_primary_hub: true, state: 'ws_connected', rtt_ms: 9 }),
      makePeer({ peer: 'office-hub-1', zone: 'office', is_primary_hub: true, state: 'ws_connected', rtt_ms: 21 }),
      makePeer({ peer: 'office-hub-2', zone: 'office', is_primary_hub: false, state: 'standby', rtt_ms: 27 }),
    ],
    edges: [
      { source: 'laptop-main', target: 'home-hub', zone: 'home', kind: 'direct_ws', state: 'active', rtt_ms: 9, hop_count: 1 },
      { source: 'laptop-main', target: 'office-hub-1', zone: 'office', kind: 'direct_ws', state: 'active', rtt_ms: 21, hop_count: 1 },
      { source: 'laptop-main', target: 'office-hub-2', zone: 'office', kind: 'standby_failover', state: 'standby', rtt_ms: 27, hop_count: 1 },
    ],
    stats: {
      zone_count: 2,
      peer_count: 3,
      connected_count: 2,
      standby_count: 1,
      sleeping_count: 0,
      outbox_total: 0,
      avg_rtt_ms: 15,
    },
  })

  const hudHealthy = computeMeshHudReadiness(allReadyTopo)
  assert.equal(hudHealthy.readyCount, 3)
  assert.equal(hudHealthy.hasDegraded, false)
  assert.equal(hudHealthy.dotTone, 'moss')
  assert.equal(hudHealthy.label, '2 直连 · 1 热备')

  const graph = buildMeshTopologyGraph(allReadyTopo)
  const officeZone = graph.nodes.find((n) => n.id === meshZoneNodeId('office'))
  const homeZone = graph.nodes.find((n) => n.id === meshZoneNodeId('home'))
  assert.equal(officeZone?.data.connectedCount, 1)
  assert.equal(officeZone?.data.standbyCount, 1)
  assert.equal(officeZone?.data.readyCount, 2)
  assert.equal(formatZoneReadinessLabel(officeZone?.data), '2/2 就绪')
  assert.equal(homeZone?.data.standbyCount, 0)
  assert.equal(formatZoneReadinessLabel(homeZone?.data), '1/1 在线')

  // Degraded peer with standby present -> amber dot
  const degradedTopo = makeDualZoneSedTopology({
    peers: [
      makePeer({ peer: 'home-hub', zone: 'home', is_primary_hub: true, state: 'ws_reconnecting', rtt_ms: null }),
      makePeer({ peer: 'office-hub-1', zone: 'office', is_primary_hub: true, state: 'ws_connected', rtt_ms: 21 }),
      makePeer({ peer: 'office-hub-2', zone: 'office', is_primary_hub: false, state: 'standby', rtt_ms: 27 }),
    ],
    edges: [
      { source: 'laptop-main', target: 'home-hub', zone: 'home', kind: 'direct_ws', state: 'degraded', rtt_ms: null, hop_count: 1 },
      { source: 'laptop-main', target: 'office-hub-1', zone: 'office', kind: 'direct_ws', state: 'active', rtt_ms: 21, hop_count: 1 },
      { source: 'laptop-main', target: 'office-hub-2', zone: 'office', kind: 'standby_failover', state: 'standby', rtt_ms: 27, hop_count: 1 },
    ],
    stats: {
      zone_count: 2,
      peer_count: 3,
      connected_count: 1,
      standby_count: 1,
      sleeping_count: 0,
      outbox_total: 0,
      avg_rtt_ms: 21,
    },
  })
  const hudDegraded = computeMeshHudReadiness(degradedTopo)
  assert.equal(hudDegraded.hasDegraded, true)
  assert.equal(hudDegraded.dotTone, 'amber')
  assert.equal(hudDegraded.label, '1 直连 · 1 热备')

  // Zero standby peers keeps classic "{connected}/{total} 在线" copy
  const noStandbyTopo = makeDualZoneSedTopology({
    peers: [
      makePeer({ peer: 'home-hub', zone: 'home', is_primary_hub: true, state: 'ws_connected', rtt_ms: 9 }),
      makePeer({ peer: 'office-hub-1', zone: 'office', is_primary_hub: true, state: 'ws_connected', rtt_ms: 21 }),
    ],
    edges: [
      { source: 'laptop-main', target: 'home-hub', zone: 'home', kind: 'direct_ws', state: 'active', rtt_ms: 9, hop_count: 1 },
      { source: 'laptop-main', target: 'office-hub-1', zone: 'office', kind: 'direct_ws', state: 'active', rtt_ms: 21, hop_count: 1 },
    ],
    stats: {
      zone_count: 2,
      peer_count: 2,
      connected_count: 2,
      standby_count: 0,
      sleeping_count: 0,
      outbox_total: 0,
      avg_rtt_ms: 15,
    },
  })
  const hudClassic = computeMeshHudReadiness(noStandbyTopo)
  assert.equal(hudClassic.dotTone, 'moss')
  assert.equal(hudClassic.label, '2/2 在线')
})

test('Peer telemetry helpers and multi-hop routes handle present, partial, and absent payloads cleanly', () => {
  // Absent / empty telemetry -> zero clutter
  assert.equal(hasPeerTelemetry(undefined), false)
  assert.equal(hasPeerTelemetry(null), false)
  assert.equal(hasPeerTelemetry({}), false)
  assert.equal(extractPeerCardTelemetry(undefined), null)
  assert.equal(extractPeerCardTelemetry({ slack_connected: false }), null)
  assert.equal(hasPeerTelemetry({ slack_connected: false }), true)

  // Version formatting strips duplicate "v" and build metadata
  assert.equal(formatShortAppVersion('0.4.1-dev.81'), 'v0.4.1-dev.81')
  assert.equal(formatShortAppVersion('v0.4.1'), 'v0.4.1')
  assert.equal(formatShortAppVersion('0.4.1-dev.81+abc123'), 'v0.4.1-dev.81')
  assert.equal(formatShortAppVersion('  '), null)

  // Host telemetry summary
  const hostSummary = extractPeerCardTelemetry({
    app_version: '0.4.1-dev.81',
    moss_name: 'Moss-A',
    host_mode: true,
    running_sessions: 3,
    slack_connected: true,
  })
  assert.deepEqual(hostSummary, {
    mossName: 'Moss-A',
    isHostMode: true,
    sessionsLabel: '3 会话',
    versionLabel: 'v0.4.1-dev.81',
  })

  // Host without custom moss_name defaults label to "Moss"; steward without name omits mossName
  assert.equal(extractPeerCardTelemetry({ host_mode: true })?.mossName, 'Moss')
  assert.equal(
    extractPeerCardTelemetry({ host_mode: false, running_sessions: 2, app_version: '0.4.1' })?.mossName,
    null,
  )

  // Multi-hop route resolution merges peer.via_hub and topology.routes cleanly
  const directRoute = resolvePeerRouteInfo(makePeer({ peer: 'home-hub', via_hub: null, hop_count: 1 }))
  assert.equal(directRoute.isMultiHop, false)
  assert.equal(directRoute.label, '直连（1 跳）')

  const peerViaHub = resolvePeerRouteInfo(
    makePeer({ peer: 'home-mini', via_hub: 'home-hub', hop_count: 2 }),
  )
  assert.equal(peerViaHub.isMultiHop, true)
  assert.equal(peerViaHub.viaHub, 'home-hub')
  assert.equal(peerViaHub.hopCount, 2)
  assert.equal(peerViaHub.label, '经由 home-hub（2 跳）')

  const routeTableHop = resolvePeerRouteInfo(
    makePeer({ peer: 'office-leaf', via_hub: null, hop_count: 1 }),
    [
      {
        device_id: 'office-leaf',
        zone: 'office',
        via_hub: 'office-hub-1',
        hop_count: 2,
        node_state: 'ready',
        rtt_ms: 34,
      },
    ],
  )
  assert.equal(routeTableHop.isMultiHop, true)
  assert.equal(routeTableHop.viaHub, 'office-hub-1')
  assert.equal(routeTableHop.label, '经由 office-hub-1（2 跳）')

  // Layout expands card & zone heights cleanly when telemetry is present with zero overlaps
  const telemetryTopo = makeDualZoneSedTopology({
    peers: [
      makePeer({
        peer: 'home-hub',
        zone: 'home',
        is_primary_hub: true,
        rtt_ms: 9,
        telemetry: {
          app_version: '0.4.1-dev.81',
          moss_name: 'Moss-Home',
          host_mode: true,
          running_sessions: 4,
          slack_connected: true,
        },
      }),
      makePeer({
        peer: 'home-mini',
        zone: 'home',
        role_hint: 'sed',
        via_hub: null,
        hop_count: 1,
        telemetry: {
          app_version: '0.4.1-dev.81',
          host_mode: false,
          running_sessions: 1,
        },
      }),
      makePeer({ peer: 'office-hub-1', zone: 'office', is_primary_hub: true, rtt_ms: 21 }),
      makePeer({ peer: 'office-hub-2', zone: 'office', state: 'standby', rtt_ms: 27 }),
    ],
    routes: [
      {
        device_id: 'home-mini',
        zone: 'home',
        via_hub: 'home-hub',
        hop_count: 2,
        node_state: 'ready',
        rtt_ms: 14,
      },
    ],
  })

  const graph = buildMeshTopologyGraph(telemetryTopo)
  const hubNode = graph.nodes.find((n) => n.id === meshPeerNodeId('home-hub'))
  const miniNode = graph.nodes.find((n) => n.id === meshPeerNodeId('home-mini'))
  const officeHubNode = graph.nodes.find((n) => n.id === meshPeerNodeId('office-hub-1'))
  const homeZone = graph.nodes.find((n) => n.id === meshZoneNodeId('home'))

  assert.equal(hubNode?.initialHeight, MESH_NODE_DIMENSIONS.meshPeerWithTelemetry.height)
  assert.equal(miniNode?.initialHeight, MESH_NODE_DIMENSIONS.meshPeerWithTelemetry.height)
  assert.equal(officeHubNode?.initialHeight, MESH_NODE_DIMENSIONS.meshPeer.height)

  const hubBox = boxOf(hubNode)
  const miniBox = boxOf(miniNode)
  const homeZoneBox = boxOf(homeZone)
  assert.ok(miniBox.y1 > hubBox.y2, 'route-table multi-hop child must sit strictly beneath via_hub')
  assert.ok(miniBox.y2 <= homeZoneBox.y2, 'taller telemetry peer must remain strictly inside zone container')
  assert.equal(boxesOverlap(hubBox, miniBox), false)
})
