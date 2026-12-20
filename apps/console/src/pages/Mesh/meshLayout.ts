import type { Edge, Node } from '@xyflow/react'
import type {
  MeshNodeReadiness,
  MeshPeerLinkState,
  MeshPeerNode,
  MeshPeerTelemetry,
  MeshRole,
  MeshRouteEdge,
  MeshRouteEdgeKind,
  MeshRouteEdgeState,
  MeshRouteEntry,
  MeshTopologyResponse,
  MeshZoneSummary,
} from '../../lib/types'

export const MESH_LOCAL_NODE_ID = 'mesh-local'

export function meshPeerNodeId(peer: string): string {
  return `mesh-peer:${peer}`
}

export function meshZoneNodeId(zoneKey: string): string {
  return `mesh-zone:${zoneKey}`
}

export function meshIsolationWallId(index: number): string {
  return `mesh-isolation:${index}`
}

export type MeshZoneTone = 'warm' | 'indigo' | 'teal' | 'violet' | 'sky' | 'neutral'
export type MeshZoneIconKind = 'home' | 'office' | 'global'

export interface MeshZoneVisualMeta {
  key: string
  displayName: string
  iconKind: MeshZoneIconKind
  tone: MeshZoneTone
}

export const MESH_NODE_DIMENSIONS = {
  meshLocal: { width: 268, height: 112 },
  meshPeer: { width: 252, height: 106 },
  meshPeerWithTelemetry: { width: 252, height: 130 },
  meshIsolationWall: { width: 120, height: 280 },
} as const

const PEER_W = MESH_NODE_DIMENSIONS.meshPeer.width
const PEER_H = MESH_NODE_DIMENSIONS.meshPeer.height
const PEER_TELEMETRY_H = MESH_NODE_DIMENSIONS.meshPeerWithTelemetry.height
const LOCAL_W = MESH_NODE_DIMENSIONS.meshLocal.width
const LOCAL_H = MESH_NODE_DIMENSIONS.meshLocal.height
const WALL_W = MESH_NODE_DIMENSIONS.meshIsolationWall.width

const ZONE_PAD_X = 28
const ZONE_HEADER_H = 56
const ZONE_PAD_BOTTOM = 28
const PEER_COL_GAP = 26
const PEER_ROW_GAP = 68
const SED_LOCAL_TO_ZONES_GAP = 94
const ISOLATED_ZONE_GAP = 148
const OPEN_ZONE_GAP = 56

const ROUTER_WING_GAP_X = 144
const ROUTER_ROW_GAP_Y = 30
const ROUTER_HOP_GAP_X = 112
const ROUTER_ZONE_PAD_X = 36
const ROUTER_ZONE_PAD_TOP = 60
const ROUTER_ZONE_PAD_BOTTOM = 32

const EXTRA_ZONE_TONES: readonly MeshZoneTone[] = ['teal', 'violet', 'sky', 'warm', 'indigo']

export function resolveZoneMeta(
  rawZone: string | null | undefined,
  fallbackIndex = 0,
  soleUnzoned = false,
): MeshZoneVisualMeta {
  const trimmed = rawZone?.trim() ?? ''
  const lower = trimmed.toLowerCase()
  if (!trimmed) {
    return {
      key: '__unzoned__',
      displayName: soleUnzoned ? '直连设备' : '未分区',
      iconKind: 'global',
      tone: 'neutral',
    }
  }
  if (lower === 'home' || lower === 'personal') {
    return {
      key: trimmed,
      displayName: '个人 · Home',
      iconKind: 'home',
      tone: 'warm',
    }
  }
  if (lower === 'office' || lower === 'work') {
    return {
      key: trimmed,
      displayName: '工作 · Office',
      iconKind: 'office',
      tone: 'indigo',
    }
  }
  const formatted = trimmed.charAt(0).toUpperCase() + trimmed.slice(1)
  return {
    key: trimmed,
    displayName: formatted,
    iconKind: 'global',
    tone: EXTRA_ZONE_TONES[fallbackIndex % EXTRA_ZONE_TONES.length] ?? 'teal',
  }
}

export interface MeshPeerLinkMeta {
  shortLabel: string
  channelLabel: string
  tone: 'moss' | 'indigo' | 'amber' | 'neutral'
  pulse: boolean
}

export function resolvePeerLinkMeta(peer: MeshPeerNode): MeshPeerLinkMeta {
  switch (peer.state) {
    case 'ws_connected':
      return {
        shortLabel: peer.via_hub ? '经由中枢' : '直连',
        channelLabel: peer.via_hub ? `中枢转发 (${peer.via_hub})` : 'WebSocket 直连',
        tone: 'moss',
        pulse: true,
      }
    case 'standby':
      return {
        shortLabel: '热备',
        channelLabel: '热备待命',
        tone: 'indigo',
        pulse: false,
      }
    case 'ws_sleeping':
      return {
        shortLabel: '休眠中',
        channelLabel: '休眠代收',
        tone: 'indigo',
        pulse: false,
      }
    case 'ssh_only':
      return {
        shortLabel: 'SSH',
        channelLabel: 'SSH 备用',
        tone: 'neutral',
        pulse: false,
      }
    case 'ws_reconnecting':
    default:
      return {
        shortLabel: '重连中',
        channelLabel: '重连中',
        tone: 'amber',
        pulse: true,
      }
  }
}

export function resolveReadinessLabel(state: MeshNodeReadiness): string {
  switch (state) {
    case 'ready':
      return '就绪'
    case 'restoring':
      return '恢复中'
    case 'sleeping':
      return '休眠中'
    default:
      return '就绪'
  }
}

export function formatShortAppVersion(raw?: string | null): string | null {
  const trimmed = raw?.trim()
  if (!trimmed) return null
  const withoutMeta = trimmed.split(/[+\s]/)[0] ?? trimmed
  const clean = withoutMeta.replace(/^v/i, '')
  if (!clean) return null
  return `v${clean}`
}

export function hasPeerTelemetry(telemetry?: MeshPeerTelemetry | null): boolean {
  if (!telemetry) return false
  return Boolean(
    formatShortAppVersion(telemetry.app_version) ||
      telemetry.moss_name?.trim() ||
      typeof telemetry.host_mode === 'boolean' ||
      (typeof telemetry.running_sessions === 'number' &&
        Number.isFinite(telemetry.running_sessions)) ||
      typeof telemetry.slack_connected === 'boolean',
  )
}

export interface PeerCardTelemetrySummary {
  mossName: string | null
  isHostMode: boolean
  sessionsLabel: string | null
  versionLabel: string | null
}

export function extractPeerCardTelemetry(
  telemetry?: MeshPeerTelemetry | null,
): PeerCardTelemetrySummary | null {
  if (!telemetry) return null
  const trimmedMoss = telemetry.moss_name?.trim() || null
  const isHostMode = telemetry.host_mode === true
  const mossName = trimmedMoss ?? (isHostMode ? 'Moss' : null)
  const sessionsLabel =
    typeof telemetry.running_sessions === 'number' && Number.isFinite(telemetry.running_sessions)
      ? `${Math.max(0, Math.floor(telemetry.running_sessions))} 会话`
      : null
  const versionLabel = formatShortAppVersion(telemetry.app_version)

  if (!mossName && !sessionsLabel && !versionLabel) return null
  return {
    mossName,
    isHostMode,
    sessionsLabel,
    versionLabel,
  }
}

export function peerCardHeight(peer: Pick<MeshPeerNode, 'telemetry'>): number {
  return extractPeerCardTelemetry(peer.telemetry) ? PEER_TELEMETRY_H : PEER_H
}

export function formatZoneReadinessLabel(zone: {
  connectedCount: number
  standbyCount: number
  readyCount: number
  peerCount: number
}): string {
  if (zone.standbyCount > 0) {
    return `${zone.readyCount}/${zone.peerCount} 就绪`
  }
  return `${zone.connectedCount}/${zone.peerCount} 在线`
}

export interface MeshHudReadiness {
  connectedCount: number
  standbyCount: number
  readyCount: number
  totalPeers: number
  hasDegraded: boolean
  dotTone: 'moss' | 'amber' | 'neutral'
  label: string
}

export function computeMeshHudReadiness(
  data: Pick<MeshTopologyResponse, 'peers' | 'edges' | 'stats'>,
): MeshHudReadiness {
  const connectedCount = data.stats.connected_count
  const standbyCount = data.stats.standby_count
  const totalPeers = data.stats.peer_count
  const readyCount = connectedCount + standbyCount
  const hasDegraded =
    data.peers.some((p) => p.state === 'ws_reconnecting') ||
    data.edges.some((e) => e.state === 'degraded')

  const dotTone: 'moss' | 'amber' | 'neutral' = hasDegraded
    ? 'amber'
    : readyCount > 0
      ? 'moss'
      : 'neutral'

  const label =
    standbyCount > 0
      ? `${connectedCount} 直连 · ${standbyCount} 热备`
      : `${connectedCount}/${totalPeers} 在线`

  return {
    connectedCount,
    standbyCount,
    readyCount,
    totalPeers,
    hasDegraded,
    dotTone,
    label,
  }
}

export interface ResolvedPeerRoute {
  viaHub: string | null
  hopCount: number
  isMultiHop: boolean
  label: string
}

export function resolvePeerRouteInfo(
  peer: Pick<MeshPeerNode, 'peer' | 'via_hub' | 'hop_count'>,
  routes?: readonly MeshRouteEntry[] | null,
): ResolvedPeerRoute {
  const matchedRoute = routes?.find((r) => r.device_id === peer.peer) ?? null
  const viaHub = peer.via_hub?.trim() || matchedRoute?.via_hub?.trim() || null
  const rawHop = Math.max(peer.hop_count || 1, matchedRoute?.hop_count ?? 1)
  const hopCount = viaHub && rawHop < 2 ? 2 : rawHop
  const isMultiHop = hopCount >= 2 && Boolean(viaHub)
  const label = isMultiHop
    ? `经由 ${viaHub}（${hopCount} 跳）`
    : hopCount >= 2
      ? `多跳（${hopCount} 跳）`
      : '直连（1 跳）'

  return { viaHub, hopCount, isMultiHop, label }
}

export interface MeshLocalNodeData extends Record<string, unknown> {
  kind: 'meshLocal'
  deviceId: string
  role: MeshRole
  listenAddr: string | null
  allowCrossZoneRelay: boolean
  localNodeState: MeshNodeReadiness
  udsActive: boolean
  zoneLabel: string | null
  zoneIconKind: MeshZoneIconKind | null
  stats: MeshTopologyResponse['stats']
}

export interface MeshPeerNodeData extends Record<string, unknown> {
  kind: 'meshPeer'
  peer: MeshPeerNode
  zoneMeta: MeshZoneVisualMeta
}

export interface MeshZoneNodeData extends Record<string, unknown> {
  kind: 'meshZone'
  zoneKey: string
  displayName: string
  iconKind: MeshZoneIconKind
  tone: MeshZoneTone
  peerCount: number
  connectedCount: number
  standbyCount: number
  readyCount: number
  allowIntraZoneFailover: boolean
  hubCount: number
}

export interface MeshIsolationWallNodeData extends Record<string, unknown> {
  kind: 'meshIsolationWall'
  leftZoneLabel: string
  rightZoneLabel: string
  height: number
}

export type MeshNodeData =
  | MeshLocalNodeData
  | MeshPeerNodeData
  | MeshZoneNodeData
  | MeshIsolationWallNodeData

export type MeshFlowNode = Node<MeshNodeData>

export type MeshLinkEdgeTone = 'ok' | 'indigo' | 'standby' | 'sleeping' | 'warn' | 'slate'

export interface MeshLinkEdgeData extends Record<string, unknown> {
  kind: MeshRouteEdgeKind
  state: MeshRouteEdgeState
  zone: string | null
  rttMs: number | null
  hopCount: number
  sourcePeer: string
  targetPeer: string
  label: string
  tone: MeshLinkEdgeTone
  dashed: boolean
  animatedFlow: boolean
}

export type MeshFlowEdge = Edge<MeshLinkEdgeData>

export interface BuiltMeshGraph {
  nodes: MeshFlowNode[]
  edges: MeshFlowEdge[]
}

function zoneSortWeight(name: string): number {
  const lower = name.trim().toLowerCase()
  if (lower === 'home' || lower === 'personal') return 0
  if (lower === 'office' || lower === 'work') return 1
  if (!lower) return 99
  return 10
}

function compareZoneNames(a: string, b: string): number {
  const wa = zoneSortWeight(a)
  const wb = zoneSortWeight(b)
  if (wa !== wb) return wa - wb
  return a.localeCompare(b)
}

function peerStateSortRank(state: MeshPeerLinkState): number {
  switch (state) {
    case 'ws_connected':
      return 0
    case 'standby':
      return 1
    case 'ws_sleeping':
      return 2
    case 'ws_reconnecting':
      return 3
    case 'ssh_only':
      return 4
    default:
      return 5
  }
}

function sortPeersDeterministic(peers: readonly MeshPeerNode[]): MeshPeerNode[] {
  return [...peers].sort((a, b) => {
    if (a.is_primary_hub !== b.is_primary_hub) return a.is_primary_hub ? -1 : 1
    const sa = peerStateSortRank(a.state)
    const sb = peerStateSortRank(b.state)
    if (sa !== sb) return sa - sb
    if (a.role_hint !== b.role_hint) return a.role_hint === 'router' ? -1 : 1
    return a.peer.localeCompare(b.peer)
  })
}

interface PlacedPeerLocal {
  peer: MeshPeerNode
  relX: number
  relY: number
  height: number
}

interface ComputedZoneColumn {
  zoneKey: string
  meta: MeshZoneVisualMeta
  summary: MeshZoneSummary | null
  peers: MeshPeerNode[]
  placements: PlacedPeerLocal[]
  width: number
  contentHeight: number
}

function layoutZonePeersTopDown(
  zoneKey: string,
  meta: MeshZoneVisualMeta,
  summary: MeshZoneSummary | null,
  peers: readonly MeshPeerNode[],
  routes?: readonly MeshRouteEntry[] | null,
): ComputedZoneColumn {
  const peerByName = new Map<string, MeshPeerNode>()
  for (const p of peers) peerByName.set(p.peer, p)

  const roots: MeshPeerNode[] = []
  const childrenByParent = new Map<string, MeshPeerNode[]>()

  for (const p of peers) {
    const viaHub = resolvePeerRouteInfo(p, routes).viaHub
    if (viaHub && peerByName.has(viaHub) && viaHub !== p.peer) {
      const list = childrenByParent.get(viaHub) ?? []
      list.push(p)
      childrenByParent.set(viaHub, list)
    } else {
      roots.push(p)
    }
  }

  const orderedRoots = sortPeersDeterministic(roots)
  for (const [parent, children] of childrenByParent.entries()) {
    childrenByParent.set(parent, sortPeersDeterministic(children))
  }

  // Recursive subtree span measurement so multi-hop children align directly below their via_hub.
  const visited = new Set<string>()
  const spanCache = new Map<string, number>()

  function measureSpan(peerName: string): number {
    if (spanCache.has(peerName)) return spanCache.get(peerName)!
    if (visited.has(peerName)) return 1
    visited.add(peerName)
    const kids = (childrenByParent.get(peerName) ?? []).filter((c) => !visited.has(c.peer))
    const span = kids.length === 0 ? 1 : kids.reduce((sum, c) => sum + measureSpan(c.peer), 0)
    spanCache.set(peerName, span)
    return span
  }

  for (const r of orderedRoots) {
    measureSpan(r.peer)
  }

  const rawPlacements: { peer: MeshPeerNode; relX: number; depth: number; height: number }[] = []
  const maxHeightByDepth = new Map<number, number>()
  const placedNames = new Set<string>()
  let maxDepth = 0

  function placeSubtree(peer: MeshPeerNode, colStart: number, depth: number): number {
    if (placedNames.has(peer.peer)) return 0
    placedNames.add(peer.peer)
    maxDepth = Math.max(maxDepth, depth)

    const span = spanCache.get(peer.peer) ?? 1
    const kids = (childrenByParent.get(peer.peer) ?? []).filter((c) => !placedNames.has(c.peer))
    const blockW = span * PEER_W + Math.max(0, span - 1) * PEER_COL_GAP
    const blockLeft = ZONE_PAD_X + colStart * (PEER_W + PEER_COL_GAP)
    const relX = blockLeft + Math.round((blockW - PEER_W) / 2)
    const cardH = peerCardHeight(peer)
    maxHeightByDepth.set(depth, Math.max(maxHeightByDepth.get(depth) ?? 0, cardH))

    rawPlacements.push({ peer, relX, depth, height: cardH })

    let childCol = colStart
    for (const child of kids) {
      const childSpan = placeSubtree(child, childCol, depth + 1)
      childCol += Math.max(1, childSpan)
    }
    return span
  }

  let cursorCol = 0
  for (const root of orderedRoots) {
    const used = placeSubtree(root, cursorCol, 0)
    cursorCol += Math.max(1, used)
  }

  // Defensive fallback if any cyclic via_hub existed.
  for (const p of peers) {
    if (!placedNames.has(p.peer)) {
      placeSubtree(p, cursorCol, 0)
      cursorCol += 1
    }
  }

  const totalCols = Math.max(1, cursorCol)
  const innerWidth = totalCols * PEER_W + Math.max(0, totalCols - 1) * PEER_COL_GAP
  const width = innerWidth + ZONE_PAD_X * 2
  const rows = peers.length === 0 ? 1 : maxDepth + 1
  const depthTopY: number[] = []
  let cursorY = ZONE_HEADER_H
  for (let d = 0; d < rows; d++) {
    depthTopY[d] = cursorY
    const rowH = maxHeightByDepth.get(d) ?? PEER_H
    cursorY += rowH + (d < rows - 1 ? PEER_ROW_GAP : 0)
  }
  const placements: PlacedPeerLocal[] = rawPlacements.map((item) => ({
    peer: item.peer,
    relX: item.relX,
    relY: depthTopY[item.depth] ?? ZONE_HEADER_H,
    height: item.height,
  }))
  const contentHeight = cursorY + ZONE_PAD_BOTTOM

  return {
    zoneKey,
    meta,
    summary,
    peers: [...peers],
    placements,
    width,
    contentHeight,
  }
}

function buildLinkEdgeData(edge: MeshRouteEdge): MeshLinkEdgeData {
  const rttLabel = typeof edge.rtt_ms === 'number' ? `${edge.rtt_ms}ms` : null

  if (edge.state === 'sleeping') {
    return {
      kind: edge.kind,
      state: edge.state,
      zone: edge.zone,
      rttMs: edge.rtt_ms,
      hopCount: edge.hop_count,
      sourcePeer: edge.source,
      targetPeer: edge.target,
      label: '休眠代收',
      tone: 'sleeping',
      dashed: true,
      animatedFlow: false,
    }
  }

  if (edge.kind === 'standby_failover' || edge.state === 'standby') {
    return {
      kind: edge.kind,
      state: edge.state,
      zone: edge.zone,
      rttMs: edge.rtt_ms,
      hopCount: edge.hop_count,
      sourcePeer: edge.source,
      targetPeer: edge.target,
      label: edge.kind === 'ssh_fallback' ? 'SSH 备用' : '2s 接管',
      tone: edge.kind === 'ssh_fallback' ? 'slate' : 'standby',
      dashed: true,
      animatedFlow: false,
    }
  }

  if (edge.kind === 'ssh_fallback') {
    return {
      kind: edge.kind,
      state: edge.state,
      zone: edge.zone,
      rttMs: edge.rtt_ms,
      hopCount: edge.hop_count,
      sourcePeer: edge.source,
      targetPeer: edge.target,
      label: edge.state === 'degraded' ? '重连中' : 'SSH 备用',
      tone: edge.state === 'degraded' ? 'warn' : 'slate',
      dashed: true,
      animatedFlow: false,
    }
  }

  if (edge.state === 'degraded') {
    return {
      kind: edge.kind,
      state: edge.state,
      zone: edge.zone,
      rttMs: edge.rtt_ms,
      hopCount: edge.hop_count,
      sourcePeer: edge.source,
      targetPeer: edge.target,
      label: '重连中',
      tone: 'warn',
      dashed: true,
      animatedFlow: false,
    }
  }

  if (edge.kind === 'backbone_ws') {
    return {
      kind: edge.kind,
      state: edge.state,
      zone: edge.zone,
      rttMs: edge.rtt_ms,
      hopCount: edge.hop_count,
      sourcePeer: edge.source,
      targetPeer: edge.target,
      label: rttLabel ? `区内骨干 · ${rttLabel}` : '区内骨干',
      tone: 'indigo',
      dashed: false,
      animatedFlow: true,
    }
  }

  if (edge.kind === 'multi_hop') {
    return {
      kind: edge.kind,
      state: edge.state,
      zone: edge.zone,
      rttMs: edge.rtt_ms,
      hopCount: edge.hop_count,
      sourcePeer: edge.source,
      targetPeer: edge.target,
      label: rttLabel ? `经由 ${edge.source} · ${rttLabel}` : `经由 ${edge.source}`,
      tone: 'ok',
      dashed: false,
      animatedFlow: true,
    }
  }

  return {
    kind: edge.kind,
    state: edge.state,
    zone: edge.zone,
    rttMs: edge.rtt_ms,
    hopCount: edge.hop_count,
    sourcePeer: edge.source,
    targetPeer: edge.target,
    label: rttLabel ?? 'WS 直连',
    tone: 'ok',
    dashed: false,
    animatedFlow: true,
  }
}

function resolveNodeCenter(node: MeshFlowNode): { cx: number; cy: number } {
  const w =
    node.width ??
    node.initialWidth ??
    (typeof node.style?.width === 'number' ? node.style.width : undefined) ??
    (node.type === 'meshLocal' ? LOCAL_W : PEER_W)
  const h =
    node.height ??
    node.initialHeight ??
    (typeof node.style?.height === 'number' ? node.style.height : undefined) ??
    (node.type === 'meshLocal' ? LOCAL_H : PEER_H)
  return {
    cx: node.position.x + w / 2,
    cy: node.position.y + h / 2,
  }
}

function buildEdges(
  data: MeshTopologyResponse,
  nodes: readonly MeshFlowNode[],
  perspective: MeshRole,
): MeshFlowEdge[] {
  const nodeById = new Map<string, MeshFlowNode>()
  for (const n of nodes) nodeById.set(n.id, n)

  const seenEdgeIds = new Set<string>()
  const edges: MeshFlowEdge[] = []

  for (const raw of data.edges) {
    const sourceId = raw.source === data.device_id ? MESH_LOCAL_NODE_ID : meshPeerNodeId(raw.source)
    const targetId = raw.target === data.device_id ? MESH_LOCAL_NODE_ID : meshPeerNodeId(raw.target)
    const srcNode = nodeById.get(sourceId)
    const tgtNode = nodeById.get(targetId)
    if (!srcNode || !tgtNode || sourceId === targetId) continue

    const edgeId = `mesh-edge:${raw.source}->${raw.target}:${raw.kind}`
    if (seenEdgeIds.has(edgeId)) continue
    seenEdgeIds.add(edgeId)

    let sourceHandle: string
    let targetHandle: string

    if (perspective === 'sed') {
      sourceHandle = 'bottom'
      targetHandle = 'top'
    } else {
      const sc = resolveNodeCenter(srcNode)
      const tc = resolveNodeCenter(tgtNode)
      if (tc.cx < sc.cx - 32) {
        sourceHandle = 'left'
        targetHandle = 'right'
      } else if (tc.cx > sc.cx + 32) {
        sourceHandle = 'right'
        targetHandle = 'left'
      } else if (tc.cy >= sc.cy) {
        sourceHandle = 'bottom'
        targetHandle = 'top'
      } else {
        sourceHandle = 'top'
        targetHandle = 'bottom'
      }
    }

    const edgeData = buildLinkEdgeData(raw)

    edges.push({
      id: edgeId,
      source: sourceId,
      target: targetId,
      sourceHandle,
      targetHandle,
      type: 'meshLink',
      animated: false,
      selectable: false,
      focusable: false,
      data: edgeData,
    })
  }

  return edges
}

function buildSedPerspectiveGraph(data: MeshTopologyResponse): BuiltMeshGraph {
  const nodes: MeshFlowNode[] = []

  // Group peers by zone name, preserving declared zones.
  const zoneSummaryMap = new Map<string, MeshZoneSummary>()
  for (const z of data.zones) {
    zoneSummaryMap.set(z.name, z)
  }

  const peersByZone = new Map<string, MeshPeerNode[]>()
  for (const z of data.zones) {
    peersByZone.set(z.name, [])
  }
  for (const p of data.peers) {
    const key = p.zone?.trim() ? p.zone.trim() : '__unzoned__'
    const bucket = peersByZone.get(key) ?? []
    bucket.push(p)
    peersByZone.set(key, bucket)
  }

  // Drop empty unzoned bucket; keep declared zones that have peers or declared hubs.
  const activeZoneKeys = [...peersByZone.keys()]
    .filter((key) => {
      const peers = peersByZone.get(key) ?? []
      if (peers.length > 0) return true
      const z = zoneSummaryMap.get(key)
      return Boolean(z && z.hubs.length > 0 && data.peers.length > 0)
    })
    .sort((a, b) => compareZoneNames(a === '__unzoned__' ? '' : a, b === '__unzoned__' ? '' : b))

  const soleUnzoned = activeZoneKeys.length === 1 && activeZoneKeys[0] === '__unzoned__'

  let customToneIdx = 0
  const columns: ComputedZoneColumn[] = activeZoneKeys.map((key) => {
    const rawName = key === '__unzoned__' ? null : key
    const meta = resolveZoneMeta(rawName, customToneIdx, soleUnzoned)
    if (meta.iconKind === 'global' && rawName) {
      customToneIdx += 1
    }
    return layoutZonePeersTopDown(
      key,
      meta,
      zoneSummaryMap.get(key) ?? null,
      peersByZone.get(key) ?? [],
      data.routes,
    )
  })

  // Center the local portable controller prominently at x center = 0, y = 0.
  nodes.push({
    id: MESH_LOCAL_NODE_ID,
    type: 'meshLocal',
    position: { x: -Math.round(LOCAL_W / 2), y: 0 },
    initialWidth: LOCAL_W,
    initialHeight: LOCAL_H,
    zIndex: 20,
    draggable: true,
    selectable: true,
    data: {
      kind: 'meshLocal',
      deviceId: data.device_id,
      role: data.role,
      listenAddr: data.listen_addr,
      allowCrossZoneRelay: data.allow_cross_zone_relay,
      localNodeState: data.local_node_state,
      udsActive: data.uds_active,
      zoneLabel: null,
      zoneIconKind: null,
      stats: data.stats,
    },
  })

  if (columns.length > 0) {
    const namedZoneCount = columns.filter((c) => c.zoneKey !== '__unzoned__').length
    const showIsolationWall = !data.allow_cross_zone_relay && namedZoneCount >= 2
    const gapBetweenZones = showIsolationWall ? ISOLATED_ZONE_GAP : OPEN_ZONE_GAP
    const uniformZoneHeight = Math.max(...columns.map((c) => c.contentHeight))
    const totalRowWidth =
      columns.reduce((sum, c) => sum + c.width, 0) +
      Math.max(0, columns.length - 1) * gapBetweenZones
    const zonesTopY = LOCAL_H + SED_LOCAL_TO_ZONES_GAP

    let cursorX = -Math.round(totalRowWidth / 2)

    for (let i = 0; i < columns.length; i++) {
      const col = columns[i]!
      const connectedInZone = col.peers.filter((p) => p.state === 'ws_connected').length
      const standbyInZone = col.peers.filter((p) => p.state === 'standby').length
      const readyInZone = connectedInZone + standbyInZone

      // Background zone swimlane container (non-interactive backdrop)
      nodes.push({
        id: meshZoneNodeId(col.zoneKey),
        type: 'meshZone',
        position: { x: cursorX, y: zonesTopY },
        initialWidth: col.width,
        initialHeight: col.contentHeight,
        style: {
          width: col.width,
          height: col.contentHeight,
          pointerEvents: 'none',
        },
        zIndex: -10,
        draggable: false,
        selectable: false,
        focusable: false,
        data: {
          kind: 'meshZone',
          zoneKey: col.zoneKey,
          displayName: col.meta.displayName,
          iconKind: col.meta.iconKind,
          tone: col.meta.tone,
          peerCount: col.peers.length,
          connectedCount: connectedInZone,
          standbyCount: standbyInZone,
          readyCount: readyInZone,
          allowIntraZoneFailover: col.summary?.allow_intra_zone_failover ?? false,
          hubCount: col.summary?.hubs.length ?? col.peers.filter((p) => p.role_hint === 'router').length,
        },
      })

      // Peer cards positioned cleanly inside the zone bounds
      for (const placed of col.placements) {
        nodes.push({
          id: meshPeerNodeId(placed.peer.peer),
          type: 'meshPeer',
          position: {
            x: cursorX + placed.relX,
            y: zonesTopY + placed.relY,
          },
          initialWidth: PEER_W,
          initialHeight: placed.height,
          zIndex: 10,
          draggable: true,
          selectable: true,
          data: {
            kind: 'meshPeer',
            peer: placed.peer,
            zoneMeta: col.meta,
          },
        })
      }

      // Emit isolation barrier strictly centered between adjacent isolated zones
      if (showIsolationWall && i < columns.length - 1) {
        const nextCol = columns[i + 1]!
        if (col.zoneKey !== '__unzoned__' && nextCol.zoneKey !== '__unzoned__') {
          const gapCenterX = cursorX + col.width + Math.round(gapBetweenZones / 2)
          nodes.push({
            id: meshIsolationWallId(i),
            type: 'meshIsolationWall',
            position: {
              x: gapCenterX - Math.round(WALL_W / 2),
              y: zonesTopY,
            },
            initialWidth: WALL_W,
            initialHeight: uniformZoneHeight,
            style: {
              width: WALL_W,
              height: uniformZoneHeight,
              pointerEvents: 'none',
            },
            zIndex: 0,
            draggable: false,
            selectable: false,
            focusable: false,
            data: {
              kind: 'meshIsolationWall',
              leftZoneLabel: col.meta.displayName,
              rightZoneLabel: nextCol.meta.displayName,
              height: uniformZoneHeight,
            },
          })
        }
      }

      cursorX += col.width + gapBetweenZones
    }
  }

  const edges = buildEdges(data, nodes, 'sed')
  return { nodes, edges }
}

function buildRouterPerspectiveGraph(data: MeshTopologyResponse): BuiltMeshGraph {
  const nodes: MeshFlowNode[] = []

  // Infer router's own zone strictly from response metadata (zero cross-zone assumptions)
  const localZoneName =
    data.zones[0]?.name ?? data.peers.find((p) => p.zone?.trim())?.zone?.trim() ?? null
  const localZoneMeta = localZoneName ? resolveZoneMeta(localZoneName, 0, false) : null

  const peerByName = new Map<string, MeshPeerNode>()
  for (const p of data.peers) peerByName.set(p.peer, p)

  const directPeers: MeshPeerNode[] = []
  const multiHopByHub = new Map<string, MeshPeerNode[]>()

  for (const p of data.peers) {
    const viaHub = resolvePeerRouteInfo(p, data.routes).viaHub
    if (viaHub && peerByName.has(viaHub) && viaHub !== p.peer) {
      const list = multiHopByHub.get(viaHub) ?? []
      list.push(p)
      multiHopByHub.set(viaHub, list)
    } else {
      directPeers.push(p)
    }
  }

  // Partition direct peers into Left wing (SED controllers) and Right wing (same-zone backbone Routers).
  let leftWing = sortPeersDeterministic(directPeers.filter((p) => p.role_hint !== 'router'))
  let rightWing = sortPeersDeterministic(directPeers.filter((p) => p.role_hint === 'router'))

  // Keep layout symmetric when all peers share a single role and there are >= 2 direct peers.
  if (leftWing.length === 0 && rightWing.length >= 2) {
    const mid = Math.ceil(rightWing.length / 2)
    leftWing = rightWing.slice(0, mid)
    rightWing = rightWing.slice(mid)
  } else if (rightWing.length === 0 && leftWing.length >= 2) {
    const mid = Math.ceil(leftWing.length / 2)
    rightWing = leftWing.slice(mid)
    leftWing = leftWing.slice(0, mid)
  }

  const localX = -Math.round(LOCAL_W / 2)
  const localY = 0
  const localCenterY = localY + Math.round(LOCAL_H / 2)

  const peerPositions: { peer: MeshPeerNode; x: number; y: number; height: number }[] = []

  function placeWing(wing: readonly MeshPeerNode[], direction: -1 | 1): void {
    if (wing.length === 0) return
    const heights = wing.map((p) => peerCardHeight(p))
    const totalH =
      heights.reduce((sum, h) => sum + h, 0) + Math.max(0, wing.length - 1) * ROUTER_ROW_GAP_Y
    let cursorY = localCenterY - Math.round(totalH / 2)
    const wingX =
      direction < 0
        ? localX - ROUTER_WING_GAP_X - PEER_W
        : localX + LOCAL_W + ROUTER_WING_GAP_X

    wing.forEach((peer, idx) => {
      const pH = heights[idx]!
      const py = cursorY
      cursorY += pH + ROUTER_ROW_GAP_Y
      peerPositions.push({ peer, x: wingX, y: py, height: pH })

      // Place any multi-hop leaf peers one step outward from their via_hub.
      const kids = sortPeersDeterministic(multiHopByHub.get(peer.peer) ?? [])
      if (kids.length > 0) {
        const kidHeights = kids.map((c) => peerCardHeight(c))
        const kidsTotalH =
          kidHeights.reduce((sum, h) => sum + h, 0) +
          Math.max(0, kids.length - 1) * ROUTER_ROW_GAP_Y
        let kidCursorY = py + Math.round(pH / 2) - Math.round(kidsTotalH / 2)
        const kidX =
          direction < 0
            ? wingX - ROUTER_HOP_GAP_X - PEER_W
            : wingX + PEER_W + ROUTER_HOP_GAP_X
        kids.forEach((child, cIdx) => {
          const cH = kidHeights[cIdx]!
          peerPositions.push({
            peer: child,
            x: kidX,
            y: kidCursorY,
            height: cH,
          })
          kidCursorY += cH + ROUTER_ROW_GAP_Y
        })
      }
    })
  }

  placeWing(leftWing, -1)
  placeWing(rightWing, 1)

  // Compute bounding box for optional same-zone backdrop container
  if (localZoneMeta && data.peers.length > 0) {
    let minX = localX
    let maxX = localX + LOCAL_W
    let minY = localY
    let maxY = localY + LOCAL_H

    for (const pp of peerPositions) {
      minX = Math.min(minX, pp.x)
      maxX = Math.max(maxX, pp.x + PEER_W)
      minY = Math.min(minY, pp.y)
      maxY = Math.max(maxY, pp.y + pp.height)
    }

    const zoneX = minX - ROUTER_ZONE_PAD_X
    const zoneY = minY - ROUTER_ZONE_PAD_TOP
    const zoneW = maxX - minX + ROUTER_ZONE_PAD_X * 2
    const zoneH = maxY - minY + ROUTER_ZONE_PAD_TOP + ROUTER_ZONE_PAD_BOTTOM
    const summary = data.zones.find((z) => z.name === localZoneName) ?? null
    const connectedInZone = data.peers.filter((p) => p.state === 'ws_connected').length
    const standbyInZone = data.peers.filter((p) => p.state === 'standby').length
    const readyInZone = connectedInZone + standbyInZone

    nodes.push({
      id: meshZoneNodeId(localZoneMeta.key),
      type: 'meshZone',
      position: { x: zoneX, y: zoneY },
      initialWidth: zoneW,
      initialHeight: zoneH,
      style: {
        width: zoneW,
        height: zoneH,
        pointerEvents: 'none',
      },
      zIndex: -10,
      draggable: false,
      selectable: false,
      focusable: false,
      data: {
        kind: 'meshZone',
        zoneKey: localZoneMeta.key,
        displayName: localZoneMeta.displayName,
        iconKind: localZoneMeta.iconKind,
        tone: localZoneMeta.tone,
        peerCount: data.peers.length,
        connectedCount: connectedInZone,
        standbyCount: standbyInZone,
        readyCount: readyInZone,
        allowIntraZoneFailover: summary?.allow_intra_zone_failover ?? false,
        hubCount:
          (summary?.hubs.length ?? 0) ||
          data.peers.filter((p) => p.role_hint === 'router').length + 1,
      },
    })
  }

  // Emit local Router Hub centered at (localX, localY)
  nodes.push({
    id: MESH_LOCAL_NODE_ID,
    type: 'meshLocal',
    position: { x: localX, y: localY },
    initialWidth: LOCAL_W,
    initialHeight: LOCAL_H,
    zIndex: 20,
    draggable: true,
    selectable: true,
    data: {
      kind: 'meshLocal',
      deviceId: data.device_id,
      role: data.role,
      listenAddr: data.listen_addr,
      allowCrossZoneRelay: data.allow_cross_zone_relay,
      localNodeState: data.local_node_state,
      udsActive: data.uds_active,
      zoneLabel: localZoneMeta?.displayName ?? null,
      zoneIconKind: localZoneMeta?.iconKind ?? null,
      stats: data.stats,
    },
  })

  // Emit peer cards
  for (const pp of peerPositions) {
    const peerZoneMeta = resolveZoneMeta(pp.peer.zone ?? localZoneName, 0, true)
    nodes.push({
      id: meshPeerNodeId(pp.peer.peer),
      type: 'meshPeer',
      position: { x: pp.x, y: pp.y },
      initialWidth: PEER_W,
      initialHeight: pp.height,
      zIndex: 10,
      draggable: true,
      selectable: true,
      data: {
        kind: 'meshPeer',
        peer: pp.peer,
        zoneMeta: peerZoneMeta,
      },
    })
  }

  const edges = buildEdges(data, nodes, 'router')
  return { nodes, edges }
}

/**
 * Pure deterministic layout engine translating `MeshTopologyResponse` into React Flow nodes & edges.
 * - Perspective A (`sed`): Centered portable controller above isolated Zone Swimlanes + Isolation Barrier.
 * - Perspective B (`router`): Centered always-on Hub flanked symmetrically by same-zone peers.
 */
export function buildMeshTopologyGraph(data: MeshTopologyResponse): BuiltMeshGraph {
  if (data.role === 'router') {
    return buildRouterPerspectiveGraph(data)
  }
  return buildSedPerspectiveGraph(data)
}

/**
 * Reconciles fresh layout nodes against current React Flow nodes without resetting
 * user-dragged peer/local positions during background SSE refreshes.
 */
export function reconcileMeshNodesIncremental(
  prev: readonly MeshFlowNode[],
  next: readonly MeshFlowNode[],
  forceRelayout = false,
): MeshFlowNode[] {
  if (forceRelayout || prev.length === 0) {
    return next.map((n) => ({ ...n, position: { ...n.position } }))
  }
  const prevById = new Map<string, MeshFlowNode>()
  for (const n of prev) prevById.set(n.id, n)

  // If the structural set or dimensions of zone containers or walls changed, reset cleanly.
  const prevStructKey = prev
    .filter((n) => n.type === 'meshZone' || n.type === 'meshIsolationWall')
    .map((n) => `${n.id}:${n.position.x}:${n.position.y}:${n.initialWidth ?? ''}:${n.initialHeight ?? ''}`)
    .join('|')
  const nextStructKey = next
    .filter((n) => n.type === 'meshZone' || n.type === 'meshIsolationWall')
    .map((n) => `${n.id}:${n.position.x}:${n.position.y}:${n.initialWidth ?? ''}:${n.initialHeight ?? ''}`)
    .join('|')
  if (prevStructKey !== nextStructKey) {
    return next.map((n) => ({ ...n, position: { ...n.position } }))
  }

  return next.map((n) => {
    const existing = prevById.get(n.id)
    if (!existing) return { ...n, position: { ...n.position } }
    const preservePosition = n.type === 'meshLocal' || n.type === 'meshPeer'
    return {
      ...n,
      selected: existing.selected,
      position: preservePosition ? { ...existing.position } : { ...n.position },
    }
  })
}

export function reconcileMeshEdgesIncremental(
  _prev: readonly MeshFlowEdge[],
  next: readonly MeshFlowEdge[],
): MeshFlowEdge[] {
  return next.map((e) => ({ ...e }))
}
