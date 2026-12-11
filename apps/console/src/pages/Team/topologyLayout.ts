import dagre from '@dagrejs/dagre'
import { MarkerType, type Edge, type Node } from '@xyflow/react'
import type {
  TeamPeerLink,
  TeamSessionNode,
  TeamSlackChannel,
  TeamSlackColleague,
  TeamTopologyResponse,
} from '../../lib/types'

export type TopologyScope = 'all' | 'local' | 'slack'

export interface OwnerNodeData extends Record<string, unknown> {
  kind: 'owner'
  owner: TeamTopologyResponse['owner']
  dmPolicy: TeamTopologyResponse['dm_policy']
  highlighted: boolean
  dimmed: boolean
}

export interface MossKubeNodeData extends Record<string, unknown> {
  kind: 'moss'
  moss: TeamTopologyResponse['moss_kube']
  hostMode: boolean
  autoEnroll: boolean
  stats: TeamTopologyResponse['stats']
  highlighted: boolean
  dimmed: boolean
}

export interface SessionAgentNodeData extends Record<string, unknown> {
  kind: 'session'
  session: TeamSessionNode
  parentLabel: string
  enrolling: boolean
  onQuickEnroll: (slotId: string) => void
  highlighted: boolean
  dimmed: boolean
}

export const ACTIVE_WINDOW_MS = 3 * 24 * 60 * 60 * 1000

export function hasSessionActiveTasks(session: TeamSessionNode): boolean {
  const t = session.active_tasks
  return Boolean(t && (t.background > 0 || t.cron > 0 || t.subagent > 0))
}

export function isSessionRecentlyActive(session: TeamSessionNode, nowMs: number = Date.now()): boolean {
  if (session.last_active_at_ms > 0 && nowMs - session.last_active_at_ms <= ACTIVE_WINDOW_MS) {
    return true
  }
  return (
    session.status === 'running' &&
    (session.busy || Boolean(session.attention) || hasSessionActiveTasks(session))
  )
}

export interface DirectFleetNodeData extends Record<string, unknown> {
  kind: 'directFleet'
  managerName: string
  count: number
  busyCount: number
  runningCount: number
  highlighted: boolean
  dimmed: boolean
}

export interface OrphanPoolNodeData extends Record<string, unknown> {
  kind: 'orphanPool'
  count: number
  totalUnmanaged: number
  runningCount: number
  highlighted: boolean
  dimmed: boolean
}

export interface SlackChannelNodeData extends Record<string, unknown> {
  kind: 'slackChannel'
  channel: TeamSlackChannel
  colleagueCount: number
  highlighted: boolean
  dimmed: boolean
}

export interface SlackColleagueNodeData extends Record<string, unknown> {
  kind: 'slackColleague'
  colleague: TeamSlackColleague
  highlighted: boolean
  dimmed: boolean
}

export type TopologyNodeData =
  | OwnerNodeData
  | MossKubeNodeData
  | SessionAgentNodeData
  | DirectFleetNodeData
  | OrphanPoolNodeData
  | SlackChannelNodeData
  | SlackColleagueNodeData

export type TopologyNode = Node<TopologyNodeData>

export const NODE_DIMENSIONS = {
  owner: { width: 240, height: 78 },
  moss: { width: 280, height: 112 },
  session: { width: 274, height: 152 },
  directFleet: { width: 320, height: 50 },
  orphanPool: { width: 320, height: 54 },
  slackChannel: { width: 236, height: 96 },
  slackColleague: { width: 216, height: 78 },
} as const

function freshDim(kind: TopologyNodeData['kind']): { width: number; height: number } {
  const d = NODE_DIMENSIONS[kind]
  return { width: d.width, height: d.height }
}

export interface BuildTopologyGraphOptions {
  data: TeamTopologyResponse
  scope: TopologyScope
  activeOnly: boolean
  searchQuery: string
  enrollingSlotIds: ReadonlySet<string>
  onQuickEnroll: (slotId: string) => void
  nowMs?: number
}

export interface BuiltTopologyGraph {
  nodes: TopologyNode[]
  edges: Edge[]
  matchedNodeIds: string[]
}

export function sessionNodeId(slotId: string): string {
  return `session:${slotId}`
}

export function channelNodeId(channelId: string): string {
  return `channel:${channelId}`
}

export function colleagueNodeId(uid: string): string {
  return `colleague:${uid}`
}

const GRID_COLUMNS = 4
const GRID_GAP_X = 26
const GRID_GAP_Y = 22
const SECTION_GAP_Y = 52
const SLACK_WING_GAP_X = 110
const SLACK_CHANNEL_GAP_X = 28
const SLACK_COLLEAGUE_GAP_Y = 18

/**
 * Hybrid Dagre TB + Compact Grid + Right-Wing Slack layout builder:
 * 1. Core vertical tree (`Owner -> moss-kube -> managed hierarchy`) is laid out via
 *    `@dagrejs/dagre` (ALWAYS passing fresh dimension objects per node so Dagre never
 *    mutates shared constants).
 * 2. External Slack collaboration (`slack_channels -> slack_colleagues`) sits cleanly
 *    as a right-hand wing off `moss-kube` (`slack-right` -> `left`) when local sessions
 *    are shown (or directly below `moss-kube` in `slack`-only view), guaranteeing ZERO
 *    edge crossings between Slack and local sessions!
 * 3. Direct flat leaves (>4) and unmanaged/orphan sessions render in tidy 4-column
 *    grids centered under `moss-kube` so 15–30+ sessions stay crisp and legible.
 */
export function buildTopologyGraph({
  data,
  scope,
  activeOnly,
  searchQuery,
  enrollingSlotIds,
  onQuickEnroll,
  nowMs = Date.now(),
}: BuildTopologyGraphOptions): BuiltTopologyGraph {
  const q = searchQuery.trim().toLowerCase()
  const hasQuery = q.length > 0

  const includeLocal = scope === 'all' || scope === 'local'
  const includeSlack = scope === 'all' || scope === 'slack'

  const g = new dagre.graphlib.Graph({ compound: false })
  g.setDefaultEdgeLabel(() => ({}))
  g.setGraph({
    rankdir: 'TB',
    nodesep: 38,
    ranksep: 60,
    edgesep: 22,
    marginx: 28,
    marginy: 24,
  })

  const dagreNodes: Array<{ id: string; type: TopologyNodeData['kind']; data: TopologyNodeData }> =
    []
  const structuralEdges: Edge[] = []
  const matchedNodeIds: string[] = []

  const checkMatch = (id: string, haystacks: Array<string | null | undefined>): boolean => {
    if (!hasQuery) return false
    const ok = haystacks.some((h) => (h ?? '').toLowerCase().includes(q))
    if (ok) matchedNodeIds.push(id)
    return ok
  }

  // L0: Owner
  const ownerMatched = checkMatch('owner', [data.owner.name, data.owner.uid, 'owner', '老板', '决策者'])
  dagreNodes.push({
    id: 'owner',
    type: 'owner',
    data: {
      kind: 'owner',
      owner: data.owner,
      dmPolicy: data.dm_policy,
      highlighted: ownerMatched,
      dimmed: hasQuery && !ownerMatched,
    },
  })
  g.setNode('owner', freshDim('owner'))

  // L1: Moss-Kube
  const mossMatched = checkMatch('moss-kube', [
    data.moss_kube.name,
    'moss-kube',
    data.moss_kube.backend,
    data.moss_kube.slack_team,
  ])
  dagreNodes.push({
    id: 'moss-kube',
    type: 'moss',
    data: {
      kind: 'moss',
      moss: data.moss_kube,
      hostMode: data.host_mode,
      autoEnroll: data.auto_enroll,
      stats: data.stats,
      highlighted: mossMatched,
      dimmed: hasQuery && !mossMatched,
    },
  })
  g.setNode('moss-kube', freshDim('moss'))

  g.setEdge('owner', 'moss-kube')
  structuralEdges.push({
    id: 'edge:owner->moss-kube',
    source: 'owner',
    target: 'moss-kube',
    sourceHandle: 'bottom',
    targetHandle: 'top',
    type: 'smoothstep',
    animated: data.moss_kube.running && data.moss_kube.active_workers > 0,
    style: {
      stroke: 'var(--primary)',
      strokeWidth: 2,
    },
    markerEnd: {
      type: MarkerType.ArrowClosed,
      color: 'var(--primary)',
      width: 15,
      height: 15,
    },
  })

  // Partition local sessions: managed (enrolled) vs unmanaged (orphan pool)
  const visibleSessions = includeLocal
    ? data.nodes.filter((n) => (activeOnly ? isSessionRecentlyActive(n, nowMs) : true))
    : []

  const sessionBySlot = new Map<string, TeamSessionNode>()
  for (const s of data.nodes) {
    sessionBySlot.set(s.slot_id, s)
  }
  const visibleSlotSet = new Set(visibleSessions.map((s) => s.slot_id))

  const sortSessions = (list: TeamSessionNode[]): TeamSessionNode[] =>
    [...list].sort((a, b) => {
      if ((a.status === 'running') !== (b.status === 'running')) {
        return a.status === 'running' ? -1 : 1
      }
      if (a.busy !== b.busy) return a.busy ? -1 : 1
      const gCmp = (a.team_group ?? '').localeCompare(b.team_group ?? '')
      if (gCmp !== 0) return gCmp
      return a.name.localeCompare(b.name)
    })

  const managedSessions = sortSessions(visibleSessions.filter((s) => s.enrolled))
  const unmanagedSessions = sortSessions(visibleSessions.filter((s) => !s.enrolled))

  const hasVisibleChild = new Set<string>()
  for (const s of managedSessions) {
    if (s.parent_slot_id && visibleSlotSet.has(s.parent_slot_id)) {
      hasVisibleChild.add(s.parent_slot_id)
    }
  }

  const directMossLeaves = managedSessions.filter((s) => {
    const parentVisible = s.parent_slot_id !== null && visibleSlotSet.has(s.parent_slot_id)
    return !parentVisible && !hasVisibleChild.has(s.slot_id)
  })
  const wrapManagedLeaves = directMossLeaves.length > GRID_COLUMNS
  const wrappedManagedSet = new Set(wrapManagedLeaves ? directMossLeaves.map((s) => s.slot_id) : [])

  const makeSessionNodeData = (session: TeamSessionNode, id: string): SessionAgentNodeData => {
    const parentSession =
      session.enrolled && session.parent_slot_id
        ? sessionBySlot.get(session.parent_slot_id) ?? null
        : null
    const parentLabel = !session.enrolled
      ? '游离未归属'
      : parentSession
        ? parentSession.name
        : data.moss_kube.name

    const matched = checkMatch(id, [
      session.name,
      session.slot_id,
      session.session_id,
      session.org_role,
      session.team_group,
      session.agent,
      session.cwd,
      parentLabel,
    ])
    return {
      kind: 'session',
      session,
      parentLabel,
      enrolling: enrollingSlotIds.has(session.slot_id),
      onQuickEnroll,
      highlighted: matched,
      dimmed: hasQuery && !matched,
    }
  }

  // Place hierarchical managed sessions in Dagre
  for (const session of managedSessions) {
    if (wrappedManagedSet.has(session.slot_id)) continue
    const id = sessionNodeId(session.slot_id)
    dagreNodes.push({
      id,
      type: 'session',
      data: makeSessionNodeData(session, id),
    })
    g.setNode(id, freshDim('session'))

    const parentVisible =
      session.parent_slot_id !== null && visibleSlotSet.has(session.parent_slot_id)
    const sourceId = parentVisible ? sessionNodeId(session.parent_slot_id!) : 'moss-kube'
    g.setEdge(sourceId, id)

    const isBusy = session.status === 'running' && session.busy
    const strokeColor = isBusy
      ? 'var(--primary)'
      : session.status === 'interrupted'
        ? 'var(--crimson)'
        : 'var(--border-control)'

    structuralEdges.push({
      id: `edge:${sourceId}->${id}`,
      source: sourceId,
      target: id,
      sourceHandle: 'bottom',
      targetHandle: 'top',
      type: 'smoothstep',
      animated: isBusy,
      style: {
        stroke: strokeColor,
        strokeWidth: isBusy ? 2 : 1.5,
      },
      markerEnd: {
        type: MarkerType.ArrowClosed,
        color: strokeColor,
        width: 14,
        height: 14,
      },
    })
  }

  // Compute Dagre coordinates for core vertical org tree
  dagre.layout(g)

  const nodePosById = new Map<string, { x: number; y: number }>()
  const nodes: TopologyNode[] = dagreNodes.map((n) => {
    const dim = NODE_DIMENSIONS[n.type]
    const pos = g.node(n.id) as { x?: number; y?: number } | undefined
    const x = Math.round((pos?.x ?? 0) - dim.width / 2)
    const y = Math.round((pos?.y ?? 0) - dim.height / 2)
    nodePosById.set(n.id, { x, y })
    return {
      id: n.id,
      type: n.type,
      position: { x, y },
      data: n.data,
    }
  })

  const mossPos = nodePosById.get('moss-kube') ?? { x: 0, y: 150 }
  const anchorCenterX = mossPos.x + NODE_DIMENSIONS.moss.width / 2
  let cursorY = mossPos.y + NODE_DIMENSIONS.moss.height
  let coreMaxX = mossPos.x + NODE_DIMENSIONS.moss.width
  for (const n of nodes) {
    const dim = NODE_DIMENSIONS[n.data.kind]
    cursorY = Math.max(cursorY, n.position.y + dim.height)
    coreMaxX = Math.max(coreMaxX, n.position.x + dim.width)
  }

  // Wrapped direct managed leaves under moss-kube (when >4 direct enrolled leaves):
  // Wrap all rows inside ONE solid "直属已入编编队" group frame linked directly from moss-kube
  // so Row 2+ never look detached and zero overlapping edges cut across Row 1 cards.
  if (wrapManagedLeaves && directMossLeaves.length > 0) {
    const FLEET_HEADER_H = 50
    const FLEET_PAD_X = 22
    const FLEET_PAD_BOTTOM = 22
    const FLEET_HEADER_GAP = 14

    const cols = Math.min(GRID_COLUMNS, directMossLeaves.length)
    const rows = Math.ceil(directMossLeaves.length / cols)
    const cardW = NODE_DIMENSIONS.session.width
    const cardH = NODE_DIMENSIONS.session.height
    const gridW = cols * cardW + (cols - 1) * GRID_GAP_X
    const gridH = rows * cardH + (rows - 1) * GRID_GAP_Y
    const boxW = Math.max(420, gridW + FLEET_PAD_X * 2)
    const boxH = FLEET_HEADER_H + FLEET_HEADER_GAP + gridH + FLEET_PAD_BOTTOM

    const fleetY = cursorY + SECTION_GAP_Y
    const fleetX = Math.round(anchorCenterX - boxW / 2)
    const fleetId = 'direct-fleet'
    const busyCount = directMossLeaves.filter((s) => s.status === 'running' && s.busy).length
    const runningCount = directMossLeaves.filter((s) => s.status === 'running').length
    const anyBusy = busyCount > 0

    nodePosById.set(fleetId, { x: fleetX, y: fleetY })
    nodes.push({
      id: fleetId,
      type: 'directFleet',
      position: { x: fleetX, y: fleetY },
      width: boxW,
      height: boxH,
      style: { width: boxW, height: boxH },
      zIndex: 0,
      draggable: false,
      selectable: false,
      data: {
        kind: 'directFleet',
        managerName: data.moss_kube.name || 'moss-kube',
        count: directMossLeaves.length,
        busyCount,
        runningCount,
        highlighted: false,
        dimmed: hasQuery && matchedNodeIds.length > 0,
      },
    })

    structuralEdges.push({
      id: `edge:moss-kube->${fleetId}`,
      source: 'moss-kube',
      target: fleetId,
      sourceHandle: 'bottom',
      targetHandle: 'top',
      type: 'smoothstep',
      animated: anyBusy,
      style: {
        stroke: anyBusy ? 'var(--primary)' : 'var(--moss)',
        strokeWidth: anyBusy ? 2 : 1.6,
      },
      markerEnd: {
        type: MarkerType.ArrowClosed,
        color: anyBusy ? 'var(--primary)' : 'var(--moss)',
        width: 14,
        height: 14,
      },
    })

    const innerStartX = Math.round((boxW - gridW) / 2)
    const innerStartY = FLEET_HEADER_H + FLEET_HEADER_GAP
    directMossLeaves.forEach((session, idx) => {
      const col = idx % cols
      const row = Math.floor(idx / cols)
      const relX = innerStartX + col * (cardW + GRID_GAP_X)
      const relY = innerStartY + row * (cardH + GRID_GAP_Y)
      const id = sessionNodeId(session.slot_id)
      nodePosById.set(id, { x: fleetX + relX, y: fleetY + relY })
      nodes.push({
        id,
        type: 'session',
        parentId: fleetId,
        extent: 'parent',
        zIndex: 10,
        position: { x: relX, y: relY },
        data: makeSessionNodeData(session, id),
      })
    })
    cursorY = fleetY + boxH
  }

  // Unmanaged / Orphan Pool Zone: ONE large dashed container box wrapping all stray sessions
  // with ZERO edge from moss-kube (stray sessions are outside the managed org tree!).
  if (includeLocal && unmanagedSessions.length > 0) {
    const ORPHAN_HEADER_H = 54
    const ORPHAN_PAD_X = 22
    const ORPHAN_PAD_BOTTOM = 22
    const ORPHAN_HEADER_GAP = 14

    const cols = Math.min(GRID_COLUMNS, unmanagedSessions.length)
    const rows = Math.ceil(unmanagedSessions.length / cols)
    const cardW = NODE_DIMENSIONS.session.width
    const cardH = NODE_DIMENSIONS.session.height
    const gridW = cols * cardW + (cols - 1) * GRID_GAP_X
    const gridH = rows * cardH + (rows - 1) * GRID_GAP_Y
    const boxW = Math.max(420, gridW + ORPHAN_PAD_X * 2)
    const boxH = ORPHAN_HEADER_H + ORPHAN_HEADER_GAP + gridH + ORPHAN_PAD_BOTTOM

    const poolY = cursorY + SECTION_GAP_Y
    const poolX = Math.round(anchorCenterX - boxW / 2)
    const poolRunning = unmanagedSessions.filter((s) => s.status === 'running').length
    const poolId = 'orphan-pool'
    nodePosById.set(poolId, { x: poolX, y: poolY })
    nodes.push({
      id: poolId,
      type: 'orphanPool',
      position: { x: poolX, y: poolY },
      width: boxW,
      height: boxH,
      style: { width: boxW, height: boxH },
      zIndex: 0,
      draggable: false,
      selectable: true,
      data: {
        kind: 'orphanPool',
        count: unmanagedSessions.length,
        totalUnmanaged: data.stats.unmanaged,
        runningCount: poolRunning,
        highlighted: false,
        dimmed: hasQuery && matchedNodeIds.length > 0,
      },
    })

    const innerStartX = Math.round((boxW - gridW) / 2)
    const innerStartY = ORPHAN_HEADER_H + ORPHAN_HEADER_GAP
    unmanagedSessions.forEach((session, idx) => {
      const col = idx % cols
      const row = Math.floor(idx / cols)
      const relX = innerStartX + col * (cardW + GRID_GAP_X)
      const relY = innerStartY + row * (cardH + GRID_GAP_Y)
      const id = sessionNodeId(session.slot_id)
      nodePosById.set(id, { x: poolX + relX, y: poolY + relY })
      nodes.push({
        id,
        type: 'session',
        parentId: poolId,
        extent: 'parent',
        zIndex: 10,
        position: { x: relX, y: relY },
        data: makeSessionNodeData(session, id),
      })
    })
    cursorY = poolY + boxH
  }

  // Slack Collaboration Wing: placed cleanly to the RIGHT of moss-kube when local sessions
  // are visible (zero edge crossings!), or centered directly beneath moss-kube in `slack`-only mode.
  const extraSlackEdges: Edge[] = []
  if (includeSlack) {
    const colleagueByUid = new Map<string, TeamSlackColleague>()
    for (const col of data.slack_colleagues) {
      colleagueByUid.set(col.uid, col)
    }

    const nonOwnerColleagues = data.slack_colleagues.filter((c) => !c.is_owner)
    const effectiveChannels: TeamSlackChannel[] =
      data.slack_channels.length > 0
        ? data.slack_channels
        : nonOwnerColleagues.length > 0
          ? [
              {
                channel_id: 'slack-hub',
                name: 'Slack 群组协作网',
                worker_active: false,
                confidentiality: 'strict',
                bound_colleague_ids: nonOwnerColleagues.slice(0, 6).map((c) => c.uid),
              },
            ]
          : []

    if (effectiveChannels.length > 0) {
      const chW = NODE_DIMENSIONS.slackChannel.width
      const chH = NODE_DIMENSIONS.slackChannel.height
      const colW = NODE_DIMENSIONS.slackColleague.width
      const colH = NODE_DIMENSIONS.slackColleague.height
      const isRightWing = includeLocal && visibleSessions.length > 0

      const wingStartX = isRightWing
        ? coreMaxX + SLACK_WING_GAP_X
        : Math.round(
            anchorCenterX -
              (effectiveChannels.length * chW +
                Math.max(0, effectiveChannels.length - 1) * SLACK_CHANNEL_GAP_X) /
                2,
          )
      const wingStartY = isRightWing ? mossPos.y - 54 : cursorY + SECTION_GAP_Y

      const placedColleagues = new Set<string>()
      effectiveChannels.forEach((ch, chIdx) => {
        const chId = channelNodeId(ch.channel_id)
        const chX = wingStartX + chIdx * (chW + SLACK_CHANNEL_GAP_X)
        const chY = wingStartY
        const matched = checkMatch(chId, [ch.name, ch.channel_id, 'slack', '群组', '守口如瓶'])
        nodePosById.set(chId, { x: chX, y: chY })
        nodes.push({
          id: chId,
          type: 'slackChannel',
          position: { x: chX, y: chY },
          data: {
            kind: 'slackChannel',
            channel: ch,
            colleagueCount: ch.bound_colleague_ids.length,
            highlighted: matched,
            dimmed: hasQuery && !matched,
          },
        })

        structuralEdges.push({
          id: `edge:moss->${chId}`,
          source: 'moss-kube',
          target: chId,
          sourceHandle: isRightWing ? 'slack-right' : 'bottom',
          targetHandle: isRightWing ? 'left' : 'top',
          type: 'smoothstep',
          animated: ch.worker_active,
          style: {
            stroke: 'var(--indigo)',
            strokeWidth: ch.worker_active ? 1.8 : 1.4,
            strokeDasharray: '5 4',
          },
          markerEnd: {
            type: MarkerType.ArrowClosed,
            color: 'var(--indigo)',
            width: 13,
            height: 13,
          },
        })

        let colRow = 0
        for (const uid of ch.bound_colleague_ids) {
          const colleague = colleagueByUid.get(uid)
          if (!colleague || colleague.is_owner) continue
          const colId = colleagueNodeId(colleague.uid)

          if (!placedColleagues.has(colId)) {
            placedColleagues.add(colId)
            const colX = chX + Math.round((chW - colW) / 2)
            const colY = chY + chH + 28 + colRow * (colH + SLACK_COLLEAGUE_GAP_Y)
            colRow += 1
            const colMatched = checkMatch(colId, [
              colleague.name,
              colleague.uid,
              colleague.member_kind,
              colleague.member_kind === 'agent' ? 'agent' : '真人',
              ...colleague.channels,
            ])
            nodePosById.set(colId, { x: colX, y: colY })
            nodes.push({
              id: colId,
              type: 'slackColleague',
              position: { x: colX, y: colY },
              data: {
                kind: 'slackColleague',
                colleague,
                highlighted: colMatched,
                dimmed: hasQuery && !colMatched,
              },
            })
            structuralEdges.push({
              id: `edge:${chId}->${colId}`,
              source: chId,
              target: colId,
              sourceHandle: 'bottom',
              targetHandle: 'top',
              type: 'smoothstep',
              style: {
                stroke: 'var(--indigo)',
                strokeWidth: 1.25,
                strokeDasharray: '4 4',
                opacity: 0.72,
              },
            })
          } else {
            extraSlackEdges.push({
              id: `edge:secondary:${chId}->${colId}`,
              source: chId,
              target: colId,
              sourceHandle: 'bottom',
              targetHandle: 'top',
              type: 'smoothstep',
              style: {
                stroke: 'var(--indigo)',
                strokeWidth: 1.1,
                strokeDasharray: '3 5',
                opacity: 0.45,
              },
            })
          }
        }
      })
    }
  }

  // Lateral peer collaboration links (excluded from Dagre so hierarchy stays crisp)
  const peerEdges: Edge[] = []
  if (includeLocal) {
    const seenPairs = new Set<string>()
    for (const link of data.links) {
      if (!visibleSlotSet.has(link.from_slot_id) || !visibleSlotSet.has(link.to_slot_id)) {
        continue
      }
      const pairKey = [link.from_slot_id, link.to_slot_id].sort().join('::')
      if (seenPairs.has(pairKey)) continue
      seenPairs.add(pairKey)

      const fromId = sessionNodeId(link.from_slot_id)
      const toId = sessionNodeId(link.to_slot_id)
      const fromPos = nodePosById.get(fromId)
      const toPos = nodePosById.get(toId)
      const leftToRight = !fromPos || !toPos || fromPos.x <= toPos.x

      peerEdges.push({
        id: `peer:${link.from_slot_id}<->${link.to_slot_id}`,
        source: leftToRight ? fromId : toId,
        target: leftToRight ? toId : fromId,
        sourceHandle: 'peer-right',
        targetHandle: 'peer-left',
        type: 'default',
        label: link.note ? link.note : link.kind === 'collaborates_with' ? '协作' : '平级',
        labelStyle: {
          fill: 'var(--indigo-ink)',
          fontSize: 10,
          fontWeight: 600,
        },
        labelBgStyle: {
          fill: 'var(--indigo-soft)',
          stroke: 'var(--indigo-border)',
          strokeWidth: 1,
        },
        labelBgPadding: [6, 2],
        labelBgBorderRadius: 6,
        style: {
          stroke: 'var(--indigo)',
          strokeWidth: 1.6,
          strokeDasharray: '6 4',
        },
      })
    }
  }

  return {
    nodes,
    edges: [...structuralEdges, ...extraSlackEdges, ...peerEdges],
    matchedNodeIds,
  }
}

export function collectDescendantSlots(
  nodes: readonly TeamSessionNode[],
  rootSlotId: string,
): Set<string> {
  const blocked = new Set<string>([rootSlotId])
  let changed = true
  while (changed) {
    changed = false
    for (const n of nodes) {
      if (n.parent_slot_id && blocked.has(n.parent_slot_id) && !blocked.has(n.slot_id)) {
        blocked.add(n.slot_id)
        changed = true
      }
    }
  }
  return blocked
}

export function getPeerLinksForSlot(
  links: readonly TeamPeerLink[],
  slotId: string,
): Array<{ peerSlotId: string; link: TeamPeerLink }> {
  const out: Array<{ peerSlotId: string; link: TeamPeerLink }> = []
  for (const link of links) {
    if (link.from_slot_id === slotId) {
      out.push({ peerSlotId: link.to_slot_id, link })
    } else if (link.to_slot_id === slotId) {
      out.push({ peerSlotId: link.from_slot_id, link })
    }
  }
  return out
}
