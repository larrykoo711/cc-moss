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

export interface SquadTheme {
  id: 'indigo' | 'amber' | 'teal' | 'violet' | 'sky' | 'rose'
  /** Base accent CSS color (used with color-mix for tray tint, header, border & MiniMap). */
  accent: string
  /** High-contrast foreground text color for badges & icon tiles. */
  ink: string
  /** Muted MiniMap fill so containers stay low-contrast and architectural. */
  minimapFill: string
  /** Muted MiniMap border. */
  minimapStroke: string
}

const SQUAD_THEME_PALETTE: readonly SquadTheme[] = [
  {
    id: 'indigo',
    accent: '#4F6EF7',
    ink: '#3651D4',
    minimapFill: 'color-mix(in oklab, #4F6EF7 10%, var(--card))',
    minimapStroke: 'color-mix(in oklab, #4F6EF7 34%, var(--border))',
  },
  {
    id: 'amber',
    accent: '#D97706',
    ink: '#B45309',
    minimapFill: 'color-mix(in oklab, #D97706 10%, var(--card))',
    minimapStroke: 'color-mix(in oklab, #D97706 34%, var(--border))',
  },
  {
    id: 'teal',
    accent: '#0D9488',
    ink: '#0F766E',
    minimapFill: 'color-mix(in oklab, #0D9488 10%, var(--card))',
    minimapStroke: 'color-mix(in oklab, #0D9488 34%, var(--border))',
  },
  {
    id: 'violet',
    accent: '#7C3AED',
    ink: '#6D28D9',
    minimapFill: 'color-mix(in oklab, #7C3AED 10%, var(--card))',
    minimapStroke: 'color-mix(in oklab, #7C3AED 34%, var(--border))',
  },
  {
    id: 'sky',
    accent: '#0284C7',
    ink: '#0369A1',
    minimapFill: 'color-mix(in oklab, #0284C7 10%, var(--card))',
    minimapStroke: 'color-mix(in oklab, #0284C7 34%, var(--border))',
  },
  {
    id: 'rose',
    accent: '#E11D48',
    ink: '#BE123C',
    minimapFill: 'color-mix(in oklab, #E11D48 10%, var(--card))',
    minimapStroke: 'color-mix(in oklab, #E11D48 34%, var(--border))',
  },
]

export function pickSquadTheme(index: number): SquadTheme {
  return SQUAD_THEME_PALETTE[index % SQUAD_THEME_PALETTE.length]!
}

export interface DirectFleetNodeData extends Record<string, unknown> {
  kind: 'directFleet'
  squadTitle: string
  groupName: string
  squadTheme: SquadTheme
  managerName: string
  count: number
  leaderCount: number
  busyCount: number
  runningCount: number
  attentionCount: number
  interruptedCount: number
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
  session: { width: 280, height: 158 },
  directFleet: { width: 320, height: 52 },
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
const GRID_GAP_X = 32
const GRID_GAP_Y = 26
const SECTION_GAP_Y = 72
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

  const roleOrder = (role: string | null): number => {
    switch ((role ?? '').trim().toLowerCase()) {
      case 'leader':
        return 0
      case 'reviewer':
        return 1
      case 'worker':
        return 2
      default:
        return 3
    }
  }

  const sortSessions = (list: TeamSessionNode[]): TeamSessionNode[] =>
    [...list].sort((a, b) => {
      const rCmp = roleOrder(a.org_role) - roleOrder(b.org_role)
      if (rCmp !== 0) return rCmp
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

  // Compute Dagre coordinates for L0 Owner -> L1 moss-kube core spine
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
  const mossBottomY = mossPos.y + NODE_DIMENSIONS.moss.height
  const mossRightX = mossPos.x + NODE_DIMENSIONS.moss.width
  let cursorY = mossBottomY

  // Precompute Slack right-wing bounds so Project Squads below moss-kube NEVER collide
  // with Slack channel/colleague cards placed beside moss-kube.
  const extraSlackEdges: Edge[] = []
  let slackWingRightBottomY = mossBottomY
  let slackWingStartX = mossRightX + SLACK_WING_GAP_X
  const slackColleagueByUid = new Map<string, TeamSlackColleague>()
  for (const col of data.slack_colleagues) {
    slackColleagueByUid.set(col.uid, col)
  }
  const nonOwnerColleagues = data.slack_colleagues.filter((c) => !c.is_owner)
  const effectiveSlackChannels: TeamSlackChannel[] = includeSlack
    ? data.slack_channels.length > 0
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
    : []
  const slackIsRightWing =
    includeSlack && effectiveSlackChannels.length > 0 && includeLocal && visibleSessions.length > 0

  if (slackIsRightWing) {
    const chW = NODE_DIMENSIONS.slackChannel.width
    const chH = NODE_DIMENSIONS.slackChannel.height
    const colW = NODE_DIMENSIONS.slackColleague.width
    const colH = NODE_DIMENSIONS.slackColleague.height
    const wingStartY = mossPos.y - 46
    const placedColleagues = new Set<string>()

    effectiveSlackChannels.forEach((ch, chIdx) => {
      const chId = channelNodeId(ch.channel_id)
      const chX = slackWingStartX + chIdx * (chW + SLACK_CHANNEL_GAP_X)
      const chY = wingStartY
      const matched = checkMatch(chId, [ch.name, ch.channel_id, 'slack', '群组', '守口如瓶'])
      nodePosById.set(chId, { x: chX, y: chY })
      slackWingRightBottomY = Math.max(slackWingRightBottomY, chY + chH)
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
        sourceHandle: 'slack-right',
        targetHandle: 'left',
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
        const colleague = slackColleagueByUid.get(uid)
        if (!colleague || colleague.is_owner) continue
        const colId = colleagueNodeId(colleague.uid)
        if (!placedColleagues.has(colId)) {
          placedColleagues.add(colId)
          const colX = chX + Math.round((chW - colW) / 2)
          const colY = chY + chH + 24 + colRow * (colH + SLACK_COLLEAGUE_GAP_Y)
          colRow += 1
          slackWingRightBottomY = Math.max(slackWingRightBottomY, colY + colH)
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

  // Unified Project-Squad Layer under moss-kube:
  // ALL enrolled sessions (including leaders with nested subordinate trees AND direct leaves)
  // are grouped by `team_group` into cohesive Project Squad containers arranged horizontally
  // under moss-kube. Each squad renders its internal pyramid tree(s) cleanly above any
  // same-group direct leaves, with ZERO edges slicing across cards!
  if (includeLocal && managedSessions.length > 0) {
    const FLEET_HEADER_H = 50
    const FLEET_PAD_X = 26
    const FLEET_PAD_BOTTOM = 24
    const FLEET_HEADER_GAP = 18
    const TREE_TO_LEAF_GAP = 48
    const SQUAD_GAP_X = 44
    const SQUAD_GAP_Y = 38
    const MAX_ROW_WIDTH = 2680
    const cardW = NODE_DIMENSIONS.session.width
    const cardH = NODE_DIMENSIONS.session.height

    const defaultSquadName = `${data.moss_kube.name || 'moss-kube'} 直属`
    const groupOf = (s: TeamSessionNode): string => s.team_group?.trim() || defaultSquadName

    const groupsMap = new Map<string, TeamSessionNode[]>()
    for (const s of managedSessions) {
      const key = groupOf(s)
      const arr = groupsMap.get(key)
      if (arr) arr.push(s)
      else groupsMap.set(key, [s])
    }

    interface BuiltSquadPlacement {
      session: TeamSessionNode
      relX: number
      relY: number
    }

    interface BuiltSquad {
      groupName: string
      members: TeamSessionNode[]
      isSingle: boolean
      boxW: number
      boxH: number
      busyCount: number
      runningCount: number
      leaderCount: number
      attentionCount: number
      interruptedCount: number
      placements: BuiltSquadPlacement[]
      internalEdges: Array<{ sourceSlot: string; targetSlot: string; child: TeamSessionNode }>
    }

    const crossSquadEdges: Array<{ sourceSlot: string; targetSlot: string; child: TeamSessionNode }> = []

    const squads: BuiltSquad[] = [...groupsMap.entries()]
      .map(([groupName, rawMembers]) => {
        const members = sortSessions(rawMembers)
        const squadSlotSet = new Set(members.map((m) => m.slot_id))
        const isSingle = members.length === 1

        // Identify in-group hierarchy edges vs cross-squad edges
        const inGroupParent = new Map<string, string>()
        const hasInGroupChild = new Set<string>()
        const internalEdges: BuiltSquad['internalEdges'] = []

        for (const m of members) {
          if (m.parent_slot_id && visibleSlotSet.has(m.parent_slot_id)) {
            if (squadSlotSet.has(m.parent_slot_id)) {
              inGroupParent.set(m.slot_id, m.parent_slot_id)
              hasInGroupChild.add(m.parent_slot_id)
              internalEdges.push({ sourceSlot: m.parent_slot_id, targetSlot: m.slot_id, child: m })
            } else {
              crossSquadEdges.push({ sourceSlot: m.parent_slot_id, targetSlot: m.slot_id, child: m })
            }
          }
        }

        const treeMembers = members.filter(
          (m) => inGroupParent.has(m.slot_id) || hasInGroupChild.has(m.slot_id),
        )
        const leafMembers = members.filter(
          (m) => !inGroupParent.has(m.slot_id) && !hasInGroupChild.has(m.slot_id),
        )

        const busyCount = members.filter((s) => s.status === 'running' && s.busy).length
        const runningCount = members.filter((s) => s.status === 'running').length
        const leaderCount = members.filter(
          (s) => (s.org_role ?? '').toLowerCase() === 'leader',
        ).length
        const attentionCount = members.filter(
          (s) => s.status === 'running' && Boolean(s.attention),
        ).length
        const interruptedCount = members.filter((s) => s.status === 'interrupted').length

        if (isSingle) {
          return {
            groupName,
            members,
            isSingle: true,
            boxW: cardW,
            boxH: cardH,
            busyCount,
            runningCount,
            leaderCount,
            attentionCount,
            interruptedCount,
            placements: [{ session: members[0]!, relX: 0, relY: 0 }],
            internalEdges,
          }
        }

        // 1. Lay out internal pyramid tree(s) with a local Dagre TB graph
        const treeCoords = new Map<string, { x: number; y: number }>()
        let treeW = 0
        let treeH = 0
        if (treeMembers.length > 0) {
          const sub = new dagre.graphlib.Graph({ compound: false })
          sub.setDefaultEdgeLabel(() => ({}))
          sub.setGraph({
            rankdir: 'TB',
            nodesep: 42,
            ranksep: 74,
            edgesep: 26,
            marginx: 0,
            marginy: 0,
          })
          for (const tm of treeMembers) {
            sub.setNode(tm.slot_id, freshDim('session'))
          }
          for (const edge of internalEdges) {
            sub.setEdge(edge.sourceSlot, edge.targetSlot)
          }
          dagre.layout(sub)

          let minX = Infinity
          let minY = Infinity
          let maxX = -Infinity
          let maxY = -Infinity
          for (const tm of treeMembers) {
            const p = sub.node(tm.slot_id) as { x?: number; y?: number } | undefined
            const x = Math.round((p?.x ?? 0) - cardW / 2)
            const y = Math.round((p?.y ?? 0) - cardH / 2)
            treeCoords.set(tm.slot_id, { x, y })
            minX = Math.min(minX, x)
            minY = Math.min(minY, y)
            maxX = Math.max(maxX, x + cardW)
            maxY = Math.max(maxY, y + cardH)
          }
          for (const tm of treeMembers) {
            const c = treeCoords.get(tm.slot_id)!
            treeCoords.set(tm.slot_id, { x: c.x - minX, y: c.y - minY })
          }
          treeW = Math.max(cardW, maxX - minX)
          treeH = Math.max(cardH, maxY - minY)
        }

        // 2. Lay out same-group direct leaf members in a balanced grid below tree(s)
        let leafW = 0
        let leafH = 0
        let leafCols = 1
        if (leafMembers.length > 0) {
          if (treeW > 0) {
            const fitCols = Math.max(
              2,
              Math.min(4, Math.floor((treeW + GRID_GAP_X) / (cardW + GRID_GAP_X))),
            )
            leafCols = Math.min(leafMembers.length, Math.max(3, fitCols))
          } else {
            leafCols = leafMembers.length <= 4 ? 2 : leafMembers.length <= 9 ? 3 : 4
            leafCols = Math.min(leafCols, leafMembers.length)
          }
          const leafRows = Math.ceil(leafMembers.length / leafCols)
          leafW = leafCols * cardW + (leafCols - 1) * GRID_GAP_X
          leafH = leafRows * cardH + (leafRows - 1) * GRID_GAP_Y
        }

        const innerW = Math.max(treeW, leafW)
        const innerH =
          (treeH > 0 ? treeH : 0) +
          (treeH > 0 && leafH > 0 ? TREE_TO_LEAF_GAP : 0) +
          (leafH > 0 ? leafH : 0)
        const boxW = Math.max(380, innerW + FLEET_PAD_X * 2)
        const boxH = FLEET_HEADER_H + FLEET_HEADER_GAP + innerH + FLEET_PAD_BOTTOM

        const placements: BuiltSquadPlacement[] = []
        const treeStartX = Math.round((boxW - treeW) / 2)
        const treeStartY = FLEET_HEADER_H + FLEET_HEADER_GAP
        for (const tm of treeMembers) {
          const c = treeCoords.get(tm.slot_id)!
          placements.push({
            session: tm,
            relX: treeStartX + c.x,
            relY: treeStartY + c.y,
          })
        }

        const leafStartX = Math.round((boxW - leafW) / 2)
        const leafStartY =
          treeStartY + (treeH > 0 ? treeH + TREE_TO_LEAF_GAP : 0)
        leafMembers.forEach((lm, idx) => {
          const col = idx % leafCols
          const r = Math.floor(idx / leafCols)
          placements.push({
            session: lm,
            relX: leafStartX + col * (cardW + GRID_GAP_X),
            relY: leafStartY + r * (cardH + GRID_GAP_Y),
          })
        })

        return {
          groupName,
          members,
          isSingle: false,
          boxW,
          boxH,
          busyCount,
          runningCount,
          leaderCount,
          attentionCount,
          interruptedCount,
          placements,
          internalEdges,
        }
      })
      .sort((a, b) => {
        if (b.members.length !== a.members.length) return b.members.length - a.members.length
        if (b.busyCount !== a.busyCount) return b.busyCount - a.busyCount
        return a.groupName.localeCompare(b.groupName)
      })

    // Partition squads into balanced horizontal rows
    const squadRows: BuiltSquad[][] = []
    let currentRow: BuiltSquad[] = []
    let currentWidth = 0
    for (const sq of squads) {
      const addedW = currentRow.length === 0 ? sq.boxW : SQUAD_GAP_X + sq.boxW
      if (currentRow.length > 0 && currentWidth + addedW > MAX_ROW_WIDTH) {
        squadRows.push(currentRow)
        currentRow = [sq]
        currentWidth = sq.boxW
      } else {
        currentRow.push(sq)
        currentWidth += addedW
      }
    }
    if (currentRow.length > 0) squadRows.push(currentRow)

    // Ensure the first squad row clears the right-side Slack wing if they overlap horizontally
    const firstRowTotalW =
      squadRows.length > 0
        ? squadRows[0]!.reduce((sum, sq) => sum + sq.boxW, 0) +
          Math.max(0, squadRows[0]!.length - 1) * SQUAD_GAP_X
        : 0
    const firstRowRightX = anchorCenterX + firstRowTotalW / 2
    const minRowTopY =
      slackIsRightWing && firstRowRightX > slackWingStartX - 24
        ? Math.max(cursorY + SECTION_GAP_Y + 14, slackWingRightBottomY + 36)
        : cursorY + SECTION_GAP_Y + 14

    let rowTopY = minRowTopY
    let squadThemeCursor = 0
    for (const row of squadRows) {
      const totalRowW =
        row.reduce((sum, sq) => sum + sq.boxW, 0) + Math.max(0, row.length - 1) * SQUAD_GAP_X
      let xCursor = Math.round(anchorCenterX - totalRowW / 2)
      let rowMaxH = 0

      for (const sq of row) {
        const anyBusy = sq.busyCount > 0
        const squadTheme = pickSquadTheme(squadThemeCursor++)
        if (sq.isSingle) {
          const session = sq.members[0]!
          const id = sessionNodeId(session.slot_id)
          nodePosById.set(id, { x: xCursor, y: rowTopY })
          nodes.push({
            id,
            type: 'session',
            zIndex: 10,
            position: { x: xCursor, y: rowTopY },
            data: makeSessionNodeData(session, id),
          })
          structuralEdges.push({
            id: `edge:moss-kube->${id}`,
            source: 'moss-kube',
            target: id,
            sourceHandle: 'bottom',
            targetHandle: 'top',
            type: 'smoothstep',
            pathOptions: { borderRadius: 14, offset: 28 },
            animated: anyBusy,
            style: {
              stroke: anyBusy ? 'var(--primary)' : squadTheme.accent,
              strokeWidth: anyBusy ? 2 : 1.5,
            },
            markerEnd: {
              type: MarkerType.ArrowClosed,
              color: anyBusy ? 'var(--primary)' : squadTheme.accent,
              width: 13,
              height: 13,
            },
          } as Edge)
        } else {
          const slug = sq.groupName.replace(/[^a-zA-Z0-9_-]+/g, '-').toLowerCase()
          const fleetId = `direct-fleet:${slug}`
          nodePosById.set(fleetId, { x: xCursor, y: rowTopY })
          nodes.push({
            id: fleetId,
            type: 'directFleet',
            position: { x: xCursor, y: rowTopY },
            width: sq.boxW,
            height: sq.boxH,
            style: { width: sq.boxW, height: sq.boxH },
            zIndex: 0,
            draggable: false,
            selectable: false,
            data: {
              kind: 'directFleet',
              squadTitle: `${sq.groupName} 编队`,
              groupName: sq.groupName,
              squadTheme,
              managerName: data.moss_kube.name || 'moss-kube',
              count: sq.members.length,
              leaderCount: sq.leaderCount,
              busyCount: sq.busyCount,
              runningCount: sq.runningCount,
              attentionCount: sq.attentionCount,
              interruptedCount: sq.interruptedCount,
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
            pathOptions: { borderRadius: 14, offset: 28 },
            animated: anyBusy,
            style: {
              stroke: squadTheme.accent,
              strokeWidth: anyBusy ? 2.1 : 1.7,
            },
            markerEnd: {
              type: MarkerType.ArrowClosed,
              color: squadTheme.accent,
              width: 14,
              height: 14,
            },
          } as Edge)

          for (const p of sq.placements) {
            const id = sessionNodeId(p.session.slot_id)
            nodePosById.set(id, { x: xCursor + p.relX, y: rowTopY + p.relY })
            nodes.push({
              id,
              type: 'session',
              parentId: fleetId,
              extent: 'parent',
              zIndex: 10,
              position: { x: p.relX, y: p.relY },
              data: makeSessionNodeData(p.session, id),
            })
          }

          for (const edge of sq.internalEdges) {
            const srcId = sessionNodeId(edge.sourceSlot)
            const dstId = sessionNodeId(edge.targetSlot)
            const isBusy = edge.child.status === 'running' && edge.child.busy
            const strokeColor = isBusy
              ? 'var(--primary)'
              : edge.child.status === 'interrupted'
                ? 'var(--crimson)'
                : 'var(--moss)'
            structuralEdges.push({
              id: `edge:${srcId}->${dstId}`,
              source: srcId,
              target: dstId,
              sourceHandle: 'bottom',
              targetHandle: 'top',
              type: 'smoothstep',
              pathOptions: { borderRadius: 12, offset: 26 },
              zIndex: 15,
              animated: isBusy,
              style: {
                stroke: strokeColor,
                strokeWidth: isBusy ? 2 : 1.6,
              },
              markerEnd: {
                type: MarkerType.ArrowClosed,
                color: strokeColor,
                width: 13,
                height: 13,
              },
            } as Edge)
          }
        }

        xCursor += sq.boxW + SQUAD_GAP_X
        rowMaxH = Math.max(rowMaxH, sq.boxH)
      }
      cursorY = rowTopY + rowMaxH
      rowTopY = cursorY + SQUAD_GAP_Y
    }

    // Cross-squad reporting edges (rare case where a session reports to a leader in another group)
    for (const edge of crossSquadEdges) {
      const srcId = sessionNodeId(edge.sourceSlot)
      const dstId = sessionNodeId(edge.targetSlot)
      structuralEdges.push({
        id: `edge:cross:${srcId}->${dstId}`,
        source: srcId,
        target: dstId,
        sourceHandle: 'bottom',
        targetHandle: 'top',
        type: 'smoothstep',
        zIndex: 16,
        style: {
          stroke: 'var(--primary)',
          strokeWidth: 1.5,
          strokeDasharray: '5 4',
        },
        markerEnd: {
          type: MarkerType.ArrowClosed,
          color: 'var(--primary)',
          width: 13,
          height: 13,
        },
      })
    }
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

  // Slack Collaboration Bottom Placement (ONLY when in `slack`-only scope or no local sessions)
  if (includeSlack && !slackIsRightWing && effectiveSlackChannels.length > 0) {
    const chW = NODE_DIMENSIONS.slackChannel.width
    const chH = NODE_DIMENSIONS.slackChannel.height
    const colW = NODE_DIMENSIONS.slackColleague.width
    const colH = NODE_DIMENSIONS.slackColleague.height
    const wingStartX = Math.round(
      anchorCenterX -
        (effectiveSlackChannels.length * chW +
          Math.max(0, effectiveSlackChannels.length - 1) * SLACK_CHANNEL_GAP_X) /
          2,
    )
    const wingStartY = cursorY + SECTION_GAP_Y
    const placedColleagues = new Set<string>()
    effectiveSlackChannels.forEach((ch, chIdx) => {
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
        sourceHandle: 'bottom',
        targetHandle: 'top',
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
        const colleague = slackColleagueByUid.get(uid)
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

      const fromSession = sessionBySlot.get(link.from_slot_id)
      const toSession = sessionBySlot.get(link.to_slot_id)
      // Avoid drawing a cluttered lateral edge directly on top of a direct parent-child edge
      if (
        fromSession?.parent_slot_id === link.to_slot_id ||
        toSession?.parent_slot_id === link.from_slot_id
      ) {
        continue
      }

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
        type: 'smoothstep',
        pathOptions: { borderRadius: 14, offset: 22 },
        zIndex: 18,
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
      } as Edge)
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
