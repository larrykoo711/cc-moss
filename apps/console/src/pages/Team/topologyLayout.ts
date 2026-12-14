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

export interface MossManagerBadgeInfo {
  name: string
  avatarUrl: string | null
  hasAvatar: boolean
}

export interface SessionAgentNodeData extends Record<string, unknown> {
  kind: 'session'
  session: TeamSessionNode
  parentLabel: string
  /** True when enrolled and directly managed by moss-kube (not under another local Leader). */
  directManagedByMoss: boolean
  /** moss-kube identity used to render the top-right direct-report avatar badge. */
  mossManager: MossManagerBadgeInfo | null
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
  /** Base accent CSS variable (used with color-mix for tray tint, header, border & MiniMap). */
  accent: string
  /** High-contrast foreground text CSS variable for badges & count pills. */
  ink: string
  /** High-contrast foreground CSS variable for icon inside solid accent badge tile. */
  badgeFg: string
  /** Calibrated tray surface tint CSS variable. */
  surface: string
  /** Calibrated tray border CSS variable. */
  border: string
  /** Muted MiniMap fill so containers stay low-contrast and architectural. */
  minimapFill: string
  /** Muted MiniMap border. */
  minimapStroke: string
}

const SQUAD_THEME_PALETTE: readonly SquadTheme[] = [
  {
    id: 'indigo',
    accent: 'var(--squad-indigo-accent)',
    ink: 'var(--squad-indigo-ink)',
    badgeFg: 'var(--squad-indigo-badge-fg)',
    surface: 'var(--squad-indigo-surface)',
    border: 'var(--squad-indigo-border)',
    minimapFill: 'color-mix(in oklab, var(--squad-indigo-accent) 12%, var(--card))',
    minimapStroke: 'color-mix(in oklab, var(--squad-indigo-accent) 36%, var(--border))',
  },
  {
    id: 'amber',
    accent: 'var(--squad-amber-accent)',
    ink: 'var(--squad-amber-ink)',
    badgeFg: 'var(--squad-amber-badge-fg)',
    surface: 'var(--squad-amber-surface)',
    border: 'var(--squad-amber-border)',
    minimapFill: 'color-mix(in oklab, var(--squad-amber-accent) 12%, var(--card))',
    minimapStroke: 'color-mix(in oklab, var(--squad-amber-accent) 36%, var(--border))',
  },
  {
    id: 'teal',
    accent: 'var(--squad-teal-accent)',
    ink: 'var(--squad-teal-ink)',
    badgeFg: 'var(--squad-teal-badge-fg)',
    surface: 'var(--squad-teal-surface)',
    border: 'var(--squad-teal-border)',
    minimapFill: 'color-mix(in oklab, var(--squad-teal-accent) 12%, var(--card))',
    minimapStroke: 'color-mix(in oklab, var(--squad-teal-accent) 36%, var(--border))',
  },
  {
    id: 'violet',
    accent: 'var(--squad-violet-accent)',
    ink: 'var(--squad-violet-ink)',
    badgeFg: 'var(--squad-violet-badge-fg)',
    surface: 'var(--squad-violet-surface)',
    border: 'var(--squad-violet-border)',
    minimapFill: 'color-mix(in oklab, var(--squad-violet-accent) 12%, var(--card))',
    minimapStroke: 'color-mix(in oklab, var(--squad-violet-accent) 36%, var(--border))',
  },
  {
    id: 'sky',
    accent: 'var(--squad-sky-accent)',
    ink: 'var(--squad-sky-ink)',
    badgeFg: 'var(--squad-sky-badge-fg)',
    surface: 'var(--squad-sky-surface)',
    border: 'var(--squad-sky-border)',
    minimapFill: 'color-mix(in oklab, var(--squad-sky-accent) 12%, var(--card))',
    minimapStroke: 'color-mix(in oklab, var(--squad-sky-accent) 36%, var(--border))',
  },
  {
    id: 'rose',
    accent: 'var(--squad-rose-accent)',
    ink: 'var(--squad-rose-ink)',
    badgeFg: 'var(--squad-rose-badge-fg)',
    surface: 'var(--squad-rose-surface)',
    border: 'var(--squad-rose-border)',
    minimapFill: 'color-mix(in oklab, var(--squad-rose-accent) 12%, var(--card))',
    minimapStroke: 'color-mix(in oklab, var(--squad-rose-accent) 36%, var(--border))',
  },
]

export function normalizeSquadKey(groupName: string): string {
  return groupName.trim().toLowerCase()
}

export function makeSquadFleetId(normalizedKey: string): string {
  return `direct-fleet:${encodeURIComponent(normalizedKey)}`
}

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

export type SlackGroupVariant = 'channels' | 'humans' | 'agents'

export interface SlackGroupNodeData extends Record<string, unknown> {
  kind: 'slackGroup'
  variant: SlackGroupVariant
  title: string
  subtitle: string
  count: number
  activeCount?: number
  highlighted: boolean
  dimmed: boolean
}

export type TopologyNodeData =
  | OwnerNodeData
  | MossKubeNodeData
  | SessionAgentNodeData
  | DirectFleetNodeData
  | OrphanPoolNodeData
  | SlackGroupNodeData
  | SlackChannelNodeData
  | SlackColleagueNodeData

export type TopologyNode = Node<TopologyNodeData>

export const SLACK_CHANNELS_GROUP_ID = 'slack-channels-group'
export const SLACK_HUMANS_GROUP_ID = 'slack-humans-group'
export const SLACK_AGENTS_GROUP_ID = 'slack-agents-group'

export const NODE_DIMENSIONS = {
  owner: { width: 240, height: 78 },
  moss: { width: 280, height: 112 },
  session: { width: 280, height: 158 },
  directFleet: { width: 320, height: 52 },
  orphanPool: { width: 320, height: 54 },
  slackGroup: { width: 272, height: 44 },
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
  /** Show Slack Topic / channels group frame (defaults to true). */
  showSlackTopics?: boolean
  /** Show followed human & agent colleague group frames (defaults to false). */
  showColleagues?: boolean
  /** Optional normalized `team_group` keys to filter local squads (empty = show all). */
  selectedSquads?: readonly string[]
  searchQuery: string
  enrollingSlotIds: ReadonlySet<string>
  onQuickEnroll: (slotId: string) => void
  nowMs?: number
}

/**
 * Adaptive 2–4 column grid picker for wrapped org-tree subordinates and squad grids:
 * - 1..4: fits cleanly in 1 balanced row (1, 2, 3, 4)
 * - 5, 6, 9: wraps cleanly into 3 columns (3+2, 3+3, 3+3+3 — no single-card orphan tails)
 * - 7, 8, 10+: caps at 4 columns (4+3, 4+4, 4+4+2...) so horizontal canvas width stays compact
 */
export function pickAdaptiveGridCols(count: number): number {
  if (count <= 1) return 1
  if (count === 2) return 2
  if (count === 3) return 3
  if (count === 4) return 4
  if (count === 5 || count === 6 || count === 9) return 3
  return 4
}

export const FLEET_CONTAINER_HEADER_H = 52
export const FLEET_CONTAINER_HEADER_GAP = 18
export const FLEET_CONTAINER_PAD_X = 26
export const FLEET_CONTAINER_PAD_BOTTOM = 24
export const FLEET_CONTAINER_MIN_W = 460

/**
 * Recalculates a `directFleet` container's position & dimensions after a child session card
 * is dragged inside it, shifting child relative offsets cleanly if a card was dragged past
 * the top/left padding so the container always wraps all members with zero clipping.
 */
export function fitFleetContainerToChildren(
  nodes: TopologyNode[],
  fleetId: string,
): TopologyNode[] {
  const fleet = nodes.find((n) => n.id === fleetId && n.type === 'directFleet')
  if (!fleet) return nodes
  const children = nodes.filter((n) => n.parentId === fleetId)
  if (children.length === 0) return nodes

  const cardW = NODE_DIMENSIONS.session.width
  const cardH = NODE_DIMENSIONS.session.height
  const minChildTop = FLEET_CONTAINER_HEADER_H + FLEET_CONTAINER_HEADER_GAP

  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  for (const c of children) {
    const w = c.width ?? c.initialWidth ?? cardW
    const h = c.height ?? c.initialHeight ?? cardH
    minX = Math.min(minX, c.position.x)
    minY = Math.min(minY, c.position.y)
    maxX = Math.max(maxX, c.position.x + w)
    maxY = Math.max(maxY, c.position.y + h)
  }

  const shiftX = minX - FLEET_CONTAINER_PAD_X
  const shiftY = minY - minChildTop
  const innerW = maxX - minX
  const nextW = Math.max(FLEET_CONTAINER_MIN_W, Math.round(innerW + FLEET_CONTAINER_PAD_X * 2))
  const nextH = Math.round(minChildTop + (maxY - minY) + FLEET_CONTAINER_PAD_BOTTOM)
  const nextFleetX = Math.round(fleet.position.x + shiftX)
  const nextFleetY = Math.round(fleet.position.y + shiftY)

  const unchanged =
    shiftX === 0 &&
    shiftY === 0 &&
    fleet.width === nextW &&
    fleet.height === nextH
  if (unchanged) return nodes

  return nodes.map((n) => {
    if (n.id === fleetId) {
      return {
        ...n,
        position: { x: nextFleetX, y: nextFleetY },
        width: nextW,
        height: nextH,
        initialWidth: nextW,
        initialHeight: nextH,
        style: { ...(n.style ?? {}), width: nextW, height: nextH },
      }
    }
    if (n.parentId === fleetId) {
      return {
        ...n,
        position: {
          x: Math.round(n.position.x - shiftX),
          y: Math.round(n.position.y - shiftY),
        },
      }
    }
    return n
  })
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
const SLACK_GROUP_GAP_Y = 28
const SLACK_GROUP_GAP_X = 36
const SLACK_GROUP_HEADER_H = 44
const SLACK_GROUP_PAD_X = 18
const SLACK_GROUP_HEADER_GAP = 14
const SLACK_GROUP_PAD_BOTTOM = 18
const SLACK_CARD_GAP_X = 16
const SLACK_CARD_GAP_Y = 14

/**
 * Hybrid Dagre TB + Compact Grid + Right-Wing Grouped Slack layout builder:
 * 1. Core vertical tree (`Owner -> moss-kube -> managed squads -> orphan pool`) is laid out
 *    first, tracking the true rightmost X (`maxLocalRightX`) across every fleet and orphan container.
 * 2. External Slack collaboration is organized into up to three clean React Flow parent group frames:
 *    - `slack-channels-group` (Slack 群组 / Topics, toggled by `showSlackTopics`, default ON)
 *    - `slack-humans-group` (已关注真人同事, toggled by `showColleagues`, default OFF)
 *    - `slack-agents-group` (已关注 Agent 同事, toggled by `showColleagues`, default OFF)
 * 3. In combined view, right-wing Slack group frames are placed strictly to the right of
 *    `maxLocalRightX + SLACK_WING_GAP_X` with a horizontal top-corridor edge from `moss-kube`,
 *    guaranteeing ZERO overlap with session fleets or hierarchy edges. When no Slack groups are
 *    visible, right wing takes 0 width so the session tree centers cleanly.
 */
export function buildTopologyGraph({
  data,
  scope,
  activeOnly,
  showSlackTopics = true,
  showColleagues = false,
  selectedSquads,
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
  const sessionBySlot = new Map<string, TeamSessionNode>()
  for (const s of data.nodes) {
    sessionBySlot.set(s.slot_id, s)
  }

  const selectedSquadSet = new Set(
    (selectedSquads ?? []).map(normalizeSquadKey).filter(Boolean),
  )
  const hasSquadFilter = selectedSquadSet.size > 0
  const defaultSquadKey = normalizeSquadKey(`${data.moss_kube.name || 'moss-kube'} 直属`)

  const visibleMap = new Map<string, TeamSessionNode>()
  if (includeLocal) {
    const baseVisible = activeOnly
      ? data.nodes.filter((n) => isSessionRecentlyActive(n, nowMs))
      : data.nodes
    for (const s of baseVisible) {
      if (hasSquadFilter) {
        if (!s.enrolled) continue
        const key = normalizeSquadKey(s.team_group?.trim() || defaultSquadKey)
        if (!selectedSquadSet.has(key)) continue
      }
      visibleMap.set(s.slot_id, s)
    }
    // Preserve enrolled ancestors of visible enrolled sessions when activeOnly (and not cross-squad filtered)
    if (activeOnly && !hasSquadFilter) {
      const queue = [...visibleMap.values()]
      while (queue.length > 0) {
        const cur = queue.pop()!
        if (!cur.enrolled || !cur.parent_slot_id || cur.parent_slot_id === cur.slot_id) continue
        if (visibleMap.has(cur.parent_slot_id)) continue
        const ancestor = sessionBySlot.get(cur.parent_slot_id)
        if (ancestor && ancestor.enrolled) {
          visibleMap.set(ancestor.slot_id, ancestor)
          queue.push(ancestor)
        }
      }
    }
  }
  const visibleSessions = [...visibleMap.values()]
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

  // Stable deterministic ordering (role rank -> normalized group -> name -> slot_id)
  // so transient busy/status flips NEVER shuffle card positions.
  const sortSessions = (list: TeamSessionNode[]): TeamSessionNode[] =>
    [...list].sort((a, b) => {
      const rCmp = roleOrder(a.org_role) - roleOrder(b.org_role)
      if (rCmp !== 0) return rCmp
      const gCmp = (a.team_group ?? '')
        .trim()
        .toLowerCase()
        .localeCompare((b.team_group ?? '').trim().toLowerCase())
      if (gCmp !== 0) return gCmp
      const nCmp = a.name.localeCompare(b.name)
      if (nCmp !== 0) return nCmp
      return a.slot_id.localeCompare(b.slot_id)
    })

  const managedSessions = sortSessions(visibleSessions.filter((s) => s.enrolled))
  const unmanagedSessions = sortSessions(visibleSessions.filter((s) => !s.enrolled))
  const managedSlotSet = new Set(managedSessions.map((s) => s.slot_id))

  const makeSessionNodeData = (session: TeamSessionNode, id: string): SessionAgentNodeData => {
    const rawParent =
      session.enrolled && session.parent_slot_id && session.parent_slot_id !== session.slot_id
        ? sessionBySlot.get(session.parent_slot_id) ?? null
        : null
    const parentSession = rawParent && rawParent.enrolled ? rawParent : null
    const directManagedByMoss = session.enrolled && !parentSession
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
      directManagedByMoss,
      mossManager: directManagedByMoss
        ? {
            name: data.moss_kube.name || 'Moss',
            avatarUrl: data.moss_kube.avatar_url ?? null,
            hasAvatar: Boolean(data.moss_kube.has_avatar),
          }
        : null,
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
      initialWidth: dim.width,
      initialHeight: dim.height,
      data: n.data,
    }
  })

  const ownerPos = nodePosById.get('owner') ?? { x: 0, y: 0 }
  const mossPos = nodePosById.get('moss-kube') ?? { x: 0, y: 150 }
  const anchorCenterX = mossPos.x + NODE_DIMENSIONS.moss.width / 2
  const mossBottomY = mossPos.y + NODE_DIMENSIONS.moss.height
  let cursorY = mossBottomY
  let maxLocalRightX = Math.max(
    ownerPos.x + NODE_DIMENSIONS.owner.width,
    mossPos.x + NODE_DIMENSIONS.moss.width,
  )

  // Unified Project-Squad Layer under moss-kube:
  // ALL enrolled sessions (including leaders with nested subordinate trees AND direct leaves)
  // are grouped by `team_group` into cohesive Project Squad containers arranged horizontally
  // under moss-kube. Each squad renders its internal pyramid tree(s) cleanly above any
  // same-group direct leaves, with ZERO edges slicing across cards!
  if (includeLocal && managedSessions.length > 0) {
    const FLEET_HEADER_H = FLEET_CONTAINER_HEADER_H
    const FLEET_PAD_X = FLEET_CONTAINER_PAD_X
    const FLEET_PAD_BOTTOM = FLEET_CONTAINER_PAD_BOTTOM
    const FLEET_HEADER_GAP = FLEET_CONTAINER_HEADER_GAP
    const TREE_TO_LEAF_GAP = 48
    const TREE_RANK_GAP_Y = 66
    const TREE_WRAP_GAP_Y = 44
    const TREE_SUBTREE_GAP_X = 44
    const TREE_MAX_ROW_W = 1280
    const SQUAD_GAP_X = 44
    const SQUAD_GAP_Y = 42
    const MAX_ROW_WIDTH = 2480
    const cardW = NODE_DIMENSIONS.session.width
    const cardH = NODE_DIMENSIONS.session.height

    const defaultSquadName = `${data.moss_kube.name || 'moss-kube'} 直属`
    const groupOf = (s: TeamSessionNode): string => s.team_group?.trim() || defaultSquadName

    // Case-insensitive grouping preserving first-seen display label (matches TeamPickers.tsx)
    const groupsMap = new Map<string, { displayName: string; members: TeamSessionNode[] }>()
    for (const s of managedSessions) {
      const displayName = groupOf(s)
      const normalizedKey = normalizeSquadKey(displayName)
      const entry = groupsMap.get(normalizedKey)
      if (entry) entry.members.push(s)
      else groupsMap.set(normalizedKey, { displayName, members: [s] })
    }

    interface BuiltSquadPlacement {
      session: TeamSessionNode
      relX: number
      relY: number
    }

    interface BuiltSquad {
      normalizedKey: string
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
      wrappedChildRowBySlot: Map<string, number>
      internalEdges: Array<{ sourceSlot: string; targetSlot: string; child: TeamSessionNode }>
    }

    const crossSquadEdges: Array<{ sourceSlot: string; targetSlot: string; child: TeamSessionNode }> = []
    const crossSquadChildSlots = new Set<string>()

    const squads: BuiltSquad[] = [...groupsMap.entries()]
      .map(([normalizedKey, { displayName: groupName, members: rawMembers }]) => {
        const members = sortSessions(rawMembers)
        const squadSlotSet = new Set(members.map((m) => m.slot_id))
        const isSingle = members.length === 1

        // Identify in-group hierarchy edges vs cross-squad edges (managed/enrolled parents ONLY, no self-loops)
        const inGroupParent = new Map<string, string>()
        const hasInGroupChild = new Set<string>()
        const internalEdges: BuiltSquad['internalEdges'] = []

        for (const m of members) {
          if (
            m.parent_slot_id &&
            m.parent_slot_id !== m.slot_id &&
            managedSlotSet.has(m.parent_slot_id)
          ) {
            if (squadSlotSet.has(m.parent_slot_id)) {
              inGroupParent.set(m.slot_id, m.parent_slot_id)
              hasInGroupChild.add(m.parent_slot_id)
              internalEdges.push({ sourceSlot: m.parent_slot_id, targetSlot: m.slot_id, child: m })
            } else {
              crossSquadChildSlots.add(m.slot_id)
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
            normalizedKey,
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
            wrappedChildRowBySlot: new Map(),
            internalEdges,
          }
        }

        // 1. Lay out internal pyramid tree(s) with a Smart Wrapped Org-Tree algorithm:
        //    - Direct leaf subordinates wrap cleanly into 2–4 balanced columns (`pickAdaptiveGridCols`)
        //      instead of stretching infinitely across a single horizontal line.
        //    - Multi-level branch subtrees arrange side-by-side and wrap cleanly if exceeding TREE_MAX_ROW_W.
        //    - Zero overlap guaranteed mathematically by bounding-box composition.
        const treeCoords = new Map<string, { x: number; y: number }>()
        const wrappedChildRowBySlot = new Map<string, number>()
        let treeW = 0
        let treeH = 0
        if (treeMembers.length > 0) {
          const childrenByParent = new Map<string, TeamSessionNode[]>()
          for (const tm of treeMembers) {
            const p = inGroupParent.get(tm.slot_id)
            if (p) {
              const list = childrenByParent.get(p) ?? []
              list.push(tm)
              childrenByParent.set(p, list)
            }
          }
          const roots = treeMembers.filter((tm) => !inGroupParent.has(tm.slot_id))
          const visitedTree = new Set<string>()

          interface SubtreeBox {
            w: number
            h: number
            coords: Array<{ slotId: string; x: number; y: number }>
          }

          const layoutSubtree = (root: TeamSessionNode): SubtreeBox => {
            visitedTree.add(root.slot_id)
            const directChildren = (childrenByParent.get(root.slot_id) ?? []).filter(
              (c) => !visitedTree.has(c.slot_id),
            )
            if (directChildren.length === 0) {
              return { w: cardW, h: cardH, coords: [{ slotId: root.slot_id, x: 0, y: 0 }] }
            }

            const branchChildren = directChildren.filter(
              (c) => (childrenByParent.get(c.slot_id)?.length ?? 0) > 0,
            )
            const leafChildren = directChildren.filter(
              (c) => (childrenByParent.get(c.slot_id)?.length ?? 0) === 0,
            )

            // Layout nested branch subtrees (wrapping into balanced rows if wide)
            let branchesW = 0
            let branchesH = 0
            const branchCoords: Array<{ slotId: string; x: number; y: number }> = []
            if (branchChildren.length > 0) {
              const boxes = branchChildren.map((bc) => layoutSubtree(bc))
              const rows: SubtreeBox[][] = []
              let curRow: SubtreeBox[] = []
              let curW = 0
              for (const b of boxes) {
                const addW = curRow.length === 0 ? b.w : TREE_SUBTREE_GAP_X + b.w
                if (curRow.length > 0 && curW + addW > TREE_MAX_ROW_W) {
                  rows.push(curRow)
                  curRow = [b]
                  curW = b.w
                } else {
                  curRow.push(b)
                  curW += addW
                }
              }
              if (curRow.length > 0) rows.push(curRow)

              const rowWidths = rows.map(
                (r) => r.reduce((s, b) => s + b.w, 0) + Math.max(0, r.length - 1) * TREE_SUBTREE_GAP_X,
              )
              branchesW = Math.max(...rowWidths)
              let yCur = 0
              rows.forEach((r, rIdx) => {
                const rW = rowWidths[rIdx]!
                let xCur = Math.round((branchesW - rW) / 2)
                let rH = 0
                for (const b of r) {
                  for (const pt of b.coords) {
                    branchCoords.push({ slotId: pt.slotId, x: xCur + pt.x, y: yCur + pt.y })
                  }
                  xCur += b.w + TREE_SUBTREE_GAP_X
                  rH = Math.max(rH, b.h)
                }
                yCur += rH + (rIdx < rows.length - 1 ? TREE_WRAP_GAP_Y : 0)
              })
              branchesH = yCur
            }

            // Layout direct leaf subordinates in a smart 2–4 column wrapped grid
            let leavesW = 0
            let leavesH = 0
            const leafCoords: Array<{ slotId: string; x: number; y: number }> = []
            if (leafChildren.length > 0) {
              const cols = pickAdaptiveGridCols(leafChildren.length)
              const totalRows = Math.ceil(leafChildren.length / cols)
              leavesW = cols * cardW + (cols - 1) * GRID_GAP_X
              leavesH = totalRows * cardH + (totalRows - 1) * TREE_WRAP_GAP_Y
              for (let r = 0; r < totalRows; r++) {
                const rowSlice = leafChildren.slice(r * cols, (r + 1) * cols)
                const rowW = rowSlice.length * cardW + (rowSlice.length - 1) * GRID_GAP_X
                const rowStartX = Math.round((leavesW - rowW) / 2)
                const rowY = r * (cardH + TREE_WRAP_GAP_Y)
                rowSlice.forEach((child, cIdx) => {
                  visitedTree.add(child.slot_id)
                  wrappedChildRowBySlot.set(child.slot_id, r)
                  leafCoords.push({
                    slotId: child.slot_id,
                    x: rowStartX + cIdx * (cardW + GRID_GAP_X),
                    y: rowY,
                  })
                })
              }
            }

            const totalW = Math.max(cardW, branchesW, leavesW)
            const coords: Array<{ slotId: string; x: number; y: number }> = [
              { slotId: root.slot_id, x: Math.round((totalW - cardW) / 2), y: 0 },
            ]
            let yCursor = cardH + TREE_RANK_GAP_Y
            if (branchCoords.length > 0) {
              const bx = Math.round((totalW - branchesW) / 2)
              for (const pt of branchCoords) {
                coords.push({ slotId: pt.slotId, x: bx + pt.x, y: yCursor + pt.y })
              }
              yCursor += branchesH + (leafCoords.length > 0 ? TREE_WRAP_GAP_Y : 0)
            }
            if (leafCoords.length > 0) {
              const lx = Math.round((totalW - leavesW) / 2)
              for (const pt of leafCoords) {
                coords.push({ slotId: pt.slotId, x: lx + pt.x, y: yCursor + pt.y })
              }
              yCursor += leavesH
            }
            return { w: totalW, h: yCursor, coords }
          }

          const rootBoxes = roots.map((r) => layoutSubtree(r))
          // Safety net for any cycle/disconnected node not reached from roots
          for (const tm of treeMembers) {
            if (!visitedTree.has(tm.slot_id)) {
              rootBoxes.push(layoutSubtree(tm))
            }
          }

          // Wrap multiple independent leader roots inside the same squad cleanly
          const rootRows: SubtreeBox[][] = []
          let curRow: SubtreeBox[] = []
          let curW = 0
          for (const rb of rootBoxes) {
            const addW = curRow.length === 0 ? rb.w : TREE_SUBTREE_GAP_X + rb.w
            if (curRow.length > 0 && curW + addW > TREE_MAX_ROW_W) {
              rootRows.push(curRow)
              curRow = [rb]
              curW = rb.w
            } else {
              curRow.push(rb)
              curW += addW
            }
          }
          if (curRow.length > 0) rootRows.push(curRow)

          const rowWidths = rootRows.map(
            (r) => r.reduce((s, b) => s + b.w, 0) + Math.max(0, r.length - 1) * TREE_SUBTREE_GAP_X,
          )
          treeW = Math.max(cardW, ...rowWidths)
          let yCur = 0
          rootRows.forEach((r, rIdx) => {
            const rW = rowWidths[rIdx]!
            let xCur = Math.round((treeW - rW) / 2)
            let rH = 0
            for (const b of r) {
              for (const pt of b.coords) {
                treeCoords.set(pt.slotId, { x: xCur + pt.x, y: yCur + pt.y })
              }
              xCur += b.w + TREE_SUBTREE_GAP_X
              rH = Math.max(rH, b.h)
            }
            yCur += rH + (rIdx < rootRows.length - 1 ? TREE_WRAP_GAP_Y : 0)
          })
          treeH = Math.max(cardH, yCur)
        }

        // 2. Lay out same-group direct leaf members in a balanced 2–4 column grid below tree(s)
        let leafW = 0
        let leafH = 0
        let leafCols = 1
        if (leafMembers.length > 0) {
          leafCols = pickAdaptiveGridCols(leafMembers.length)
          if (treeW > 0) {
            const fitCols = Math.max(
              2,
              Math.min(4, Math.floor((treeW + GRID_GAP_X) / (cardW + GRID_GAP_X))),
            )
            leafCols = Math.min(leafMembers.length, Math.max(leafCols, fitCols))
            leafCols = Math.min(4, leafCols)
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
        // Guarantee comfortable header breathing room for narrow 2-member vertical squads
        const boxW = Math.max(FLEET_CONTAINER_MIN_W, innerW + FLEET_PAD_X * 2)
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

        const leafStartY = treeStartY + (treeH > 0 ? treeH + TREE_TO_LEAF_GAP : 0)
        const totalLeafRows = leafMembers.length > 0 ? Math.ceil(leafMembers.length / leafCols) : 0
        for (let r = 0; r < totalLeafRows; r++) {
          const rowSlice = leafMembers.slice(r * leafCols, (r + 1) * leafCols)
          const rowW = rowSlice.length * cardW + (rowSlice.length - 1) * GRID_GAP_X
          const rowStartX = Math.round((boxW - rowW) / 2)
          rowSlice.forEach((lm, col) => {
            placements.push({
              session: lm,
              relX: rowStartX + col * (cardW + GRID_GAP_X),
              relY: leafStartY + r * (cardH + GRID_GAP_Y),
            })
          })
        }

        return {
          normalizedKey,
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
          wrappedChildRowBySlot,
          internalEdges,
        }
      })
      // Stable deterministic squad ordering (member count -> normalized squad name; never volatile busyCount)
      .sort((a, b) => {
        if (b.members.length !== a.members.length) return b.members.length - a.members.length
        return a.normalizedKey.localeCompare(b.normalizedKey)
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

    let rowTopY = cursorY + SECTION_GAP_Y + 14
    let squadThemeCursor = 0
    for (const row of squadRows) {
      const totalRowW =
        row.reduce((sum, sq) => sum + sq.boxW, 0) + Math.max(0, row.length - 1) * SQUAD_GAP_X

      let xCursor = Math.round(anchorCenterX - totalRowW / 2)
      let rowMaxH = 0

      for (const sq of row) {
        maxLocalRightX = Math.max(maxLocalRightX, xCursor + sq.boxW)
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
            initialWidth: cardW,
            initialHeight: cardH,
            data: makeSessionNodeData(session, id),
          })
          // Avoid drawing a conflicting moss-kube edge when the session already has a visible cross-squad parent
          if (!crossSquadChildSlots.has(session.slot_id)) {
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
          }
        } else {
          const fleetId = makeSquadFleetId(sq.normalizedKey)
          nodePosById.set(fleetId, { x: xCursor, y: rowTopY })

          // Pre-build child session data so container `dimmed` is order-independent
          let squadHasMatch = hasQuery && sq.groupName.toLowerCase().includes(q)
          const childNodes: TopologyNode[] = sq.placements.map((p) => {
            const id = sessionNodeId(p.session.slot_id)
            const childData = makeSessionNodeData(p.session, id)
            if (childData.highlighted) squadHasMatch = true
            nodePosById.set(id, { x: xCursor + p.relX, y: rowTopY + p.relY })
            return {
              id,
              type: 'session',
              parentId: fleetId,
              zIndex: 10,
              position: { x: p.relX, y: p.relY },
              initialWidth: cardW,
              initialHeight: cardH,
              data: childData,
            }
          })

          nodes.push({
            id: fleetId,
            type: 'directFleet',
            position: { x: xCursor, y: rowTopY },
            width: sq.boxW,
            height: sq.boxH,
            initialWidth: sq.boxW,
            initialHeight: sq.boxH,
            style: { width: sq.boxW, height: sq.boxH },
            zIndex: 0,
            draggable: true,
            dragHandle: '.moss-fleet-drag-handle',
            selectable: true,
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
              dimmed: hasQuery && !squadHasMatch,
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

          nodes.push(...childNodes)

          for (const edge of sq.internalEdges) {
            const srcId = sessionNodeId(edge.sourceSlot)
            const dstId = sessionNodeId(edge.targetSlot)
            const isBusy = edge.child.status === 'running' && edge.child.busy
            const wrappedRow = sq.wrappedChildRowBySlot.get(edge.targetSlot) ?? 0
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
              pathOptions: { borderRadius: 12, offset: wrappedRow > 0 ? 18 : 26 },
              zIndex: wrappedRow > 0 ? 5 : 15,
              animated: isBusy,
              style: {
                stroke: strokeColor,
                strokeWidth: isBusy ? 2 : 1.5,
                opacity: wrappedRow > 0 ? 0.78 : 1,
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

    const poolX = Math.round(anchorCenterX - boxW / 2)
    const poolY = cursorY + SECTION_GAP_Y
    maxLocalRightX = Math.max(maxLocalRightX, poolX + boxW)
    const poolRunning = unmanagedSessions.filter((s) => s.status === 'running').length
    const poolId = 'orphan-pool'
    nodePosById.set(poolId, { x: poolX, y: poolY })

    const innerStartX = Math.round((boxW - gridW) / 2)
    const innerStartY = ORPHAN_HEADER_H + ORPHAN_HEADER_GAP
    let poolHasMatch = false
    const poolChildNodes: TopologyNode[] = unmanagedSessions.map((session, idx) => {
      const col = idx % cols
      const row = Math.floor(idx / cols)
      const relX = innerStartX + col * (cardW + GRID_GAP_X)
      const relY = innerStartY + row * (cardH + GRID_GAP_Y)
      const id = sessionNodeId(session.slot_id)
      const childData = makeSessionNodeData(session, id)
      if (childData.highlighted) poolHasMatch = true
      nodePosById.set(id, { x: poolX + relX, y: poolY + relY })
      return {
        id,
        type: 'session',
        parentId: poolId,
        extent: 'parent',
        zIndex: 10,
        position: { x: relX, y: relY },
        initialWidth: cardW,
        initialHeight: cardH,
        data: childData,
      }
    })

    nodes.push({
      id: poolId,
      type: 'orphanPool',
      position: { x: poolX, y: poolY },
      width: boxW,
      height: boxH,
      initialWidth: boxW,
      initialHeight: boxH,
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
        dimmed: hasQuery && !poolHasMatch,
      },
    })
    nodes.push(...poolChildNodes)
    cursorY = poolY + boxH
  }

  // Grouped Right-Wing (or Bottom in slack-only view) Slack Collaboration Frames:
  //   1. `slack-channels-group` — Slack 群组 / Topics (when showSlackTopics && channels > 0)
  //   2. `slack-humans-group`   — Followed human colleagues (when showColleagues && humans > 0)
  //   3. `slack-agents-group`   — Followed agent colleagues (when showColleagues && agents > 0)
  // Positioned strictly to the right of `maxLocalRightX + SLACK_WING_GAP_X` so it NEVER overlaps
  // any local session fleet, single session card, orphan pool, or reporting edge.
  if (includeSlack) {
    const visibleChannels = showSlackTopics ? data.slack_channels : []
    const followedColleagues = showColleagues
      ? data.slack_colleagues.filter((c) => !c.is_owner && Boolean(c.followed))
      : []
    const followedHumans = followedColleagues.filter((c) => c.member_kind !== 'agent')
    const followedAgents = followedColleagues.filter((c) => c.member_kind === 'agent')

    interface BuiltSlackGroupChild {
      id: string
      type: 'slackChannel' | 'slackColleague'
      width: number
      height: number
      relX: number
      relY: number
      data: SlackChannelNodeData | SlackColleagueNodeData
      highlighted: boolean
    }

    interface BuiltSlackGroup {
      id: string
      variant: SlackGroupVariant
      title: string
      subtitle: string
      count: number
      activeCount?: number
      accentStroke: string
      animated: boolean
      naturalW: number
      boxH: number
      gridW: number
      children: BuiltSlackGroupChild[]
      headerMatched: boolean
    }

    const builtGroups: BuiltSlackGroup[] = []

    if (visibleChannels.length > 0) {
      const cardW = NODE_DIMENSIONS.slackChannel.width
      const cardH = NODE_DIMENSIONS.slackChannel.height
      const cols = visibleChannels.length <= 3 ? 1 : 2
      const rows = Math.ceil(visibleChannels.length / cols)
      const gridW = cols * cardW + (cols - 1) * SLACK_CARD_GAP_X
      const gridH = rows * cardH + (rows - 1) * SLACK_CARD_GAP_Y
      const naturalW = Math.max(272, gridW + SLACK_GROUP_PAD_X * 2)
      const boxH = SLACK_GROUP_HEADER_H + SLACK_GROUP_HEADER_GAP + gridH + SLACK_GROUP_PAD_BOTTOM
      const activeCount = visibleChannels.filter((c) => c.worker_active).length

      const children: BuiltSlackGroupChild[] = visibleChannels.map((ch, idx) => {
        const chId = channelNodeId(ch.channel_id)
        const col = idx % cols
        const row = Math.floor(idx / cols)
        const matched = checkMatch(chId, [ch.name, ch.channel_id, 'slack', '群组', 'topic', '守口如瓶'])
        return {
          id: chId,
          type: 'slackChannel',
          width: cardW,
          height: cardH,
          relX: col * (cardW + SLACK_CARD_GAP_X),
          relY: SLACK_GROUP_HEADER_H + SLACK_GROUP_HEADER_GAP + row * (cardH + SLACK_CARD_GAP_Y),
          highlighted: matched,
          data: {
            kind: 'slackChannel',
            channel: ch,
            colleagueCount: ch.bound_colleague_ids.length,
            highlighted: matched,
            dimmed: hasQuery && !matched,
          },
        }
      })

      builtGroups.push({
        id: SLACK_CHANNELS_GROUP_ID,
        variant: 'channels',
        title: 'Slack 群组',
        subtitle: 'Plane B 隔离 · 守口如瓶',
        count: visibleChannels.length,
        activeCount,
        accentStroke: 'var(--indigo)',
        animated: activeCount > 0,
        naturalW,
        boxH,
        gridW,
        children,
        headerMatched: hasQuery && ('slack 群组 topic'.includes(q) || q.includes('群组')),
      })
    }

    const buildColleagueGroup = (
      id: string,
      variant: 'humans' | 'agents',
      title: string,
      subtitle: string,
      list: TeamSlackColleague[],
      accentStroke: string,
    ): BuiltSlackGroup => {
      const cardW = NODE_DIMENSIONS.slackColleague.width
      const cardH = NODE_DIMENSIONS.slackColleague.height
      const cols = list.length <= 3 ? 1 : 2
      const rows = Math.ceil(list.length / cols)
      const gridW = cols * cardW + (cols - 1) * SLACK_CARD_GAP_X
      const gridH = rows * cardH + (rows - 1) * SLACK_CARD_GAP_Y
      const naturalW = Math.max(256, gridW + SLACK_GROUP_PAD_X * 2)
      const boxH = SLACK_GROUP_HEADER_H + SLACK_GROUP_HEADER_GAP + gridH + SLACK_GROUP_PAD_BOTTOM

      const children: BuiltSlackGroupChild[] = list.map((colleague, idx) => {
        const colId = colleagueNodeId(colleague.uid)
        const col = idx % cols
        const row = Math.floor(idx / cols)
        const matched = checkMatch(colId, [
          colleague.name,
          colleague.uid,
          colleague.member_kind,
          colleague.member_kind === 'agent' ? 'agent' : '真人',
          '关注同事',
          ...colleague.channels,
        ])
        return {
          id: colId,
          type: 'slackColleague',
          width: cardW,
          height: cardH,
          relX: col * (cardW + SLACK_CARD_GAP_X),
          relY: SLACK_GROUP_HEADER_H + SLACK_GROUP_HEADER_GAP + row * (cardH + SLACK_CARD_GAP_Y),
          highlighted: matched,
          data: {
            kind: 'slackColleague',
            colleague,
            highlighted: matched,
            dimmed: hasQuery && !matched,
          },
        }
      })

      return {
        id,
        variant,
        title,
        subtitle,
        count: list.length,
        accentStroke,
        animated: false,
        naturalW,
        boxH,
        gridW,
        children,
        headerMatched: hasQuery && `${title} ${subtitle}`.toLowerCase().includes(q),
      }
    }

    if (followedHumans.length > 0) {
      builtGroups.push(
        buildColleagueGroup(
          SLACK_HUMANS_GROUP_ID,
          'humans',
          '关注同事',
          '真人协作者',
          followedHumans,
          'var(--moss)',
        ),
      )
    }

    if (followedAgents.length > 0) {
      builtGroups.push(
        buildColleagueGroup(
          SLACK_AGENTS_GROUP_ID,
          'agents',
          'Agent 同事',
          '外部协同 Agent',
          followedAgents,
          'var(--squad-violet-accent)',
        ),
      )
    }

    if (builtGroups.length > 0) {
      const placeInRightWing = includeLocal && visibleSessions.length > 0

      if (placeInRightWing) {
        const unifiedW = Math.max(...builtGroups.map((grp) => grp.naturalW))
        const wingX = Math.round(maxLocalRightX + SLACK_WING_GAP_X)
        // Align first group's header center with moss-kube right-handle Y so the connector
        // runs purely horizontally through the open corridor above all session squads.
        let groupY = Math.round(
          mossPos.y + NODE_DIMENSIONS.moss.height / 2 - SLACK_GROUP_HEADER_H / 2,
        )

        builtGroups.forEach((grp, idx) => {
          const innerStartX = Math.round((unifiedW - grp.gridW) / 2)
          const groupHasMatch = grp.headerMatched || grp.children.some((c) => c.highlighted)
          nodePosById.set(grp.id, { x: wingX, y: groupY })

          nodes.push({
            id: grp.id,
            type: 'slackGroup',
            position: { x: wingX, y: groupY },
            width: unifiedW,
            height: grp.boxH,
            initialWidth: unifiedW,
            initialHeight: grp.boxH,
            style: { width: unifiedW, height: grp.boxH },
            zIndex: 0,
            draggable: false,
            selectable: false,
            data: {
              kind: 'slackGroup',
              variant: grp.variant,
              title: grp.title,
              subtitle: grp.subtitle,
              count: grp.count,
              activeCount: grp.activeCount,
              highlighted: false,
              dimmed: hasQuery && !groupHasMatch,
            },
          })

          for (const child of grp.children) {
            const relX = innerStartX + child.relX
            const relY = child.relY
            nodePosById.set(child.id, { x: wingX + relX, y: groupY + relY })
            nodes.push({
              id: child.id,
              type: child.type,
              parentId: grp.id,
              extent: 'parent',
              zIndex: 10,
              position: { x: relX, y: relY },
              initialWidth: child.width,
              initialHeight: child.height,
              data: child.data,
            })
          }

          if (idx === 0) {
            structuralEdges.push({
              id: `edge:moss->${grp.id}`,
              source: 'moss-kube',
              target: grp.id,
              sourceHandle: 'slack-right',
              targetHandle: 'left',
              type: 'smoothstep',
              pathOptions: { borderRadius: 12, offset: 24 },
              animated: grp.animated,
              style: {
                stroke: grp.accentStroke,
                strokeWidth: grp.animated ? 1.8 : 1.5,
                strokeDasharray: '5 4',
              },
              markerEnd: {
                type: MarkerType.ArrowClosed,
                color: grp.accentStroke,
                width: 13,
                height: 13,
              },
            } as Edge)
          } else {
            const prevGrp = builtGroups[idx - 1]!
            structuralEdges.push({
              id: `edge:${prevGrp.id}->${grp.id}`,
              source: prevGrp.id,
              target: grp.id,
              sourceHandle: 'bottom',
              targetHandle: 'top',
              type: 'smoothstep',
              animated: grp.animated,
              style: {
                stroke: grp.accentStroke,
                strokeWidth: 1.4,
                strokeDasharray: '4 4',
                opacity: 0.8,
              },
              markerEnd: {
                type: MarkerType.ArrowClosed,
                color: grp.accentStroke,
                width: 12,
                height: 12,
              },
            })
          }

          groupY += grp.boxH + SLACK_GROUP_GAP_Y
        })
      } else {
        // Slack-only view or zero local sessions: lay out Slack group frames horizontally below moss-kube
        const totalW =
          builtGroups.reduce((sum, grp) => sum + grp.naturalW, 0) +
          Math.max(0, builtGroups.length - 1) * SLACK_GROUP_GAP_X
        let xCursor = Math.round(anchorCenterX - totalW / 2)
        const rowY = cursorY + SECTION_GAP_Y

        for (const grp of builtGroups) {
          const boxW = grp.naturalW
          const innerStartX = Math.round((boxW - grp.gridW) / 2)
          const groupHasMatch = grp.headerMatched || grp.children.some((c) => c.highlighted)
          nodePosById.set(grp.id, { x: xCursor, y: rowY })

          nodes.push({
            id: grp.id,
            type: 'slackGroup',
            position: { x: xCursor, y: rowY },
            width: boxW,
            height: grp.boxH,
            initialWidth: boxW,
            initialHeight: grp.boxH,
            style: { width: boxW, height: grp.boxH },
            zIndex: 0,
            draggable: false,
            selectable: false,
            data: {
              kind: 'slackGroup',
              variant: grp.variant,
              title: grp.title,
              subtitle: grp.subtitle,
              count: grp.count,
              activeCount: grp.activeCount,
              highlighted: false,
              dimmed: hasQuery && !groupHasMatch,
            },
          })

          for (const child of grp.children) {
            const relX = innerStartX + child.relX
            const relY = child.relY
            nodePosById.set(child.id, { x: xCursor + relX, y: rowY + relY })
            nodes.push({
              id: child.id,
              type: child.type,
              parentId: grp.id,
              extent: 'parent',
              zIndex: 10,
              position: { x: relX, y: relY },
              initialWidth: child.width,
              initialHeight: child.height,
              data: child.data,
            })
          }

          structuralEdges.push({
            id: `edge:moss->${grp.id}`,
            source: 'moss-kube',
            target: grp.id,
            sourceHandle: 'bottom',
            targetHandle: 'top',
            type: 'smoothstep',
            pathOptions: { borderRadius: 14, offset: 24 },
            animated: grp.animated,
            style: {
              stroke: grp.accentStroke,
              strokeWidth: grp.animated ? 1.8 : 1.5,
              strokeDasharray: '5 4',
            },
            markerEnd: {
              type: MarkerType.ArrowClosed,
              color: grp.accentStroke,
              width: 13,
              height: 13,
            },
          } as Edge)

          xCursor += boxW + SLACK_GROUP_GAP_X
        }
      }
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
    edges: [...structuralEdges, ...peerEdges],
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

export function nodeDataFingerprint(data: TopologyNode['data']): string {
  switch (data.kind) {
    case 'owner':
      return `o|${data.owner.uid}|${data.owner.name}|${data.owner.avatar_url ?? ''}|${data.highlighted}|${data.dimmed}`
    case 'moss':
      return `m|${data.moss.name}|${data.moss.running}|${data.moss.mode}|${data.moss.active_workers}|${data.stats.managed}|${data.stats.unmanaged}|${data.stats.active}|${data.highlighted}|${data.dimmed}`
    case 'session': {
      const s = data.session
      const t = s.active_tasks
      return [
        's',
        s.slot_id,
        s.name,
        s.agent,
        s.status,
        s.busy ? 1 : 0,
        s.attention ?? '',
        s.enrolled ? 1 : 0,
        s.parent_slot_id ?? '',
        s.org_role ?? '',
        s.team_group ?? '',
        s.org_rev,
        s.injected_rev,
        s.prompt_synced ? 1 : 0,
        s.peer_count,
        s.subordinate_count,
        t?.background ?? 0,
        t?.cron ?? 0,
        t?.subagent ?? 0,
        data.parentLabel,
        data.directManagedByMoss ? 1 : 0,
        data.mossManager?.hasAvatar ? 1 : 0,
        data.mossManager?.avatarUrl ?? '',
        data.enrolling ? 1 : 0,
        data.highlighted ? 1 : 0,
        data.dimmed ? 1 : 0,
      ].join('|')
    }
    case 'directFleet':
      return `f|${data.squadTitle}|${data.squadTheme?.id ?? ''}|${data.count}|${data.leaderCount}|${data.busyCount}|${data.runningCount}|${data.attentionCount}|${data.interruptedCount}|${data.dimmed}`
    case 'orphanPool':
      return `p|${data.count}|${data.totalUnmanaged}|${data.runningCount}|${data.dimmed}`
    case 'slackGroup':
      return `sg|${data.variant}|${data.title}|${data.count}|${data.activeCount ?? 0}|${data.dimmed}`
    case 'slackChannel':
      return `ch|${data.channel.channel_id}|${data.channel.name}|${data.channel.worker_active}|${data.colleagueCount}|${data.highlighted}|${data.dimmed}`
    case 'slackColleague':
      return `co|${data.colleague.uid}|${data.colleague.name}|${data.colleague.member_kind}|${data.colleague.followed ? 1 : 0}|${data.colleague.dm_locked}|${data.highlighted}|${data.dimmed}`
  }
}

export function edgeFingerprint(e: Edge): string {
  return `${e.id}|${e.source}|${e.target}|${e.sourceHandle ?? ''}|${e.targetHandle ?? ''}|${e.animated ? 1 : 0}|${String(e.style?.stroke ?? '')}|${String(e.style?.strokeWidth ?? '')}|${String(e.label ?? '')}`
}

/**
 * Computes a structural signature of the topology graph covering membership, container bounds,
 * hierarchy (parent_slot_id), squad grouping, and role rank so in-squad reparenting triggers
 * relayout while pure status/busy/task ticks preserve user drag positions.
 */
export function computeStructuralSignature(nodes: readonly TopologyNode[]): string {
  const parts: string[] = []
  for (const n of nodes) {
    if (n.data.kind === 'session') {
      const s = n.data.session
      parts.push(
        `s|${n.id}|${n.parentId ?? ''}|${s.enrolled ? 1 : 0}|${s.parent_slot_id ?? ''}|${normalizeSquadKey(s.team_group ?? '')}|${(s.org_role ?? '').trim().toLowerCase()}`,
      )
    } else {
      parts.push(`c|${n.id}|${n.parentId ?? ''}|${n.width ?? ''}|${n.height ?? ''}`)
    }
  }
  parts.sort()
  return parts.join('\n')
}

export function reconcileNodesIncremental(
  prev: TopologyNode[],
  next: TopologyNode[],
  forceRelayout: boolean,
): TopologyNode[] {
  const prevById = new Map<string, TopologyNode>()
  for (const n of prev) prevById.set(n.id, n)

  // Layout changed when node set, container containment/size, or org hierarchy/squad structure changed.
  const layoutChanged =
    forceRelayout ||
    prev.length !== next.length ||
    computeStructuralSignature(prev) !== computeStructuralSignature(next)

  let anyDiff = prev.length !== next.length
  const out: TopologyNode[] = next.map((n, idx) => {
    const p = prevById.get(n.id)
    if (!p) {
      anyDiff = true
      return { ...n, position: { ...n.position } }
    }
    const sameCallback =
      p.data.kind === 'session' && n.data.kind === 'session'
        ? p.data.onQuickEnroll === n.data.onQuickEnroll
        : true
    const sameData = sameCallback && nodeDataFingerprint(p.data) === nodeDataFingerprint(n.data)
    if (!layoutChanged && sameData && prev[idx] === p) {
      return p
    }
    if (!layoutChanged) {
      // Preserve user's drag position & selection when only status/data/callbacks changed!
      anyDiff = true
      return {
        ...p,
        data: sameData ? p.data : n.data,
      }
    }
    const samePos = p.position.x === n.position.x && p.position.y === n.position.y
    const sameParent = p.parentId === n.parentId
    const sameSize = p.width === n.width && p.height === n.height
    if (sameData && samePos && sameParent && sameSize && prev[idx] === p) {
      return p
    }
    anyDiff = true
    return {
      ...n,
      position: { ...n.position },
      selected: p.selected,
      data: sameData ? p.data : n.data,
    }
  })

  return anyDiff ? out : prev
}

export function reconcileEdgesIncremental(prev: Edge[], next: Edge[]): Edge[] {
  if (prev.length === next.length) {
    let allSame = true
    for (let i = 0; i < next.length; i++) {
      if (edgeFingerprint(prev[i]!) !== edgeFingerprint(next[i]!)) {
        allSame = false
        break
      }
    }
    if (allSame) return prev
  }
  const prevById = new Map<string, Edge>()
  for (const e of prev) prevById.set(e.id, e)
  return next.map((e) => {
    const p = prevById.get(e.id)
    if (p && edgeFingerprint(p) === edgeFingerprint(e)) return p
    return e
  })
}
