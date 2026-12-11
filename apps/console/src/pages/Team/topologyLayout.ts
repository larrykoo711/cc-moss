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
  | SlackChannelNodeData
  | SlackColleagueNodeData

export type TopologyNode = Node<TopologyNodeData>

export const NODE_DIMENSIONS = {
  owner: { width: 240, height: 78 },
  moss: { width: 280, height: 112 },
  session: { width: 274, height: 142 },
  slackChannel: { width: 236, height: 96 },
  slackColleague: { width: 216, height: 78 },
} as const

export interface BuildTopologyGraphOptions {
  data: TeamTopologyResponse
  scope: TopologyScope
  runningOnly: boolean
  searchQuery: string
  enrollingSlotIds: ReadonlySet<string>
  onQuickEnroll: (slotId: string) => void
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

/**
 * Pure Dagre TB layout builder separating vertical hierarchy edges (laid out by Dagre)
 * from lateral peer collaboration links (rendered horizontally via shortest left/right handles).
 */
export function buildTopologyGraph({
  data,
  scope,
  runningOnly,
  searchQuery,
  enrollingSlotIds,
  onQuickEnroll,
}: BuildTopologyGraphOptions): BuiltTopologyGraph {
  const q = searchQuery.trim().toLowerCase()
  const hasQuery = q.length > 0

  const includeLocal = scope === 'all' || scope === 'local'
  const includeSlack = scope === 'all' || scope === 'slack'

  const g = new dagre.graphlib.Graph({ compound: false })
  g.setDefaultEdgeLabel(() => ({}))
  g.setGraph({
    rankdir: 'TB',
    nodesep: 42,
    ranksep: 72,
    edgesep: 24,
    marginx: 28,
    marginy: 28,
  })

  const rawNodes: Array<{ id: string; type: TopologyNodeData['kind']; data: TopologyNodeData }> = []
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
  rawNodes.push({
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
  g.setNode('owner', NODE_DIMENSIONS.owner)

  // L1: Moss-Kube
  const mossMatched = checkMatch('moss-kube', [
    data.moss_kube.name,
    'moss-kube',
    data.moss_kube.backend,
    data.moss_kube.slack_team,
  ])
  rawNodes.push({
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
  g.setNode('moss-kube', NODE_DIMENSIONS.moss)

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

  // L2+: Local Sessions
  const visibleSessions = includeLocal
    ? data.nodes.filter((n) => (runningOnly ? n.status === 'running' : true))
    : []

  const sessionBySlot = new Map<string, TeamSessionNode>()
  for (const s of data.nodes) {
    sessionBySlot.set(s.slot_id, s)
  }
  const visibleSlotSet = new Set(visibleSessions.map((s) => s.slot_id))

  // Sort deterministically: managed first (by group then name), then unmanaged
  const sortedSessions = [...visibleSessions].sort((a, b) => {
    if (a.enrolled !== b.enrolled) return a.enrolled ? -1 : 1
    const gCmp = (a.team_group ?? '').localeCompare(b.team_group ?? '')
    if (gCmp !== 0) return gCmp
    return a.name.localeCompare(b.name)
  })

  for (const session of sortedSessions) {
    const id = sessionNodeId(session.slot_id)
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

    rawNodes.push({
      id,
      type: 'session',
      data: {
        kind: 'session',
        session,
        parentLabel,
        enrolling: enrollingSlotIds.has(session.slot_id),
        onQuickEnroll,
        highlighted: matched,
        dimmed: hasQuery && !matched,
      },
    })
    g.setNode(id, NODE_DIMENSIONS.session)

    if (session.enrolled) {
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
    } else {
      // Unmanaged / orphan session attached via dotted amber edge
      g.setEdge('moss-kube', id)
      structuralEdges.push({
        id: `edge:orphan->${id}`,
        source: 'moss-kube',
        target: id,
        sourceHandle: 'bottom',
        targetHandle: 'top',
        type: 'smoothstep',
        label: '游离 · 待收编',
        labelStyle: {
          fill: 'var(--amber-ink)',
          fontSize: 10,
          fontWeight: 600,
        },
        labelBgStyle: {
          fill: 'var(--amber-soft)',
          stroke: 'var(--amber-border)',
          strokeWidth: 1,
        },
        labelBgPadding: [6, 3],
        labelBgBorderRadius: 6,
        style: {
          stroke: 'var(--amber)',
          strokeWidth: 1.5,
          strokeDasharray: '3 4',
        },
        markerEnd: {
          type: MarkerType.ArrowClosed,
          color: 'var(--amber)',
          width: 13,
          height: 13,
        },
      })
    }
  }

  // Slack Channels & Colleagues (Side collaboration network)
  const extraSlackEdges: Edge[] = []
  if (includeSlack) {
    const colleagueByUid = new Map<string, TeamSlackColleague>()
    for (const col of data.slack_colleagues) {
      colleagueByUid.set(col.uid, col)
    }

    const placedColleagues = new Set<string>()

    for (const ch of data.slack_channels) {
      const chId = channelNodeId(ch.channel_id)
      const matched = checkMatch(chId, [ch.name, ch.channel_id, 'slack', '群组', '守口如瓶'])
      rawNodes.push({
        id: chId,
        type: 'slackChannel',
        data: {
          kind: 'slackChannel',
          channel: ch,
          colleagueCount: ch.bound_colleague_ids.length,
          highlighted: matched,
          dimmed: hasQuery && !matched,
        },
      })
      g.setNode(chId, NODE_DIMENSIONS.slackChannel)
      g.setEdge('moss-kube', chId)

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
          strokeWidth: ch.worker_active ? 1.8 : 1.35,
          strokeDasharray: '5 4',
        },
        markerEnd: {
          type: MarkerType.ArrowClosed,
          color: 'var(--indigo)',
          width: 13,
          height: 13,
        },
      })

      for (const uid of ch.bound_colleague_ids) {
        const colleague = colleagueByUid.get(uid)
        if (!colleague || colleague.is_owner) continue
        const colId = colleagueNodeId(colleague.uid)

        if (!placedColleagues.has(colId)) {
          placedColleagues.add(colId)
          const colMatched = checkMatch(colId, [
            colleague.name,
            colleague.uid,
            colleague.member_kind,
            colleague.member_kind === 'agent' ? 'agent' : '真人',
            ...colleague.channels,
          ])
          rawNodes.push({
            id: colId,
            type: 'slackColleague',
            data: {
              kind: 'slackColleague',
              colleague,
              highlighted: colMatched,
              dimmed: hasQuery && !colMatched,
            },
          })
          g.setNode(colId, NODE_DIMENSIONS.slackColleague)
          g.setEdge(chId, colId)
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
    }
  }

  // Compute Dagre coordinates
  dagre.layout(g)

  const nodePosById = new Map<string, { x: number; y: number }>()
  const nodes: TopologyNode[] = rawNodes.map((n) => {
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
