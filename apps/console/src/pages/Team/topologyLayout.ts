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
  readOnly?: boolean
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

export function makeSubTeamGroupId(leaderSlotId: string): string {
  return `sub-team:${leaderSlotId}`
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

export interface SubTeamGroupNodeData extends Record<string, unknown> {
  kind: 'subTeamGroup'
  leaderSlotId: string
  leaderName: string
  squadTheme: SquadTheme
  count: number
  busyCount: number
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
  | SubTeamGroupNodeData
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
  session: { width: 288, height: 144 },
  directFleet: { width: 320, height: 52 },
  subTeamGroup: { width: 320, height: 30 },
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
  readOnly?: boolean
  nowMs?: number
}

/**
 * Adaptive column grid picker for wrapped org-tree subordinates and squad grids:
 * - Multi-squad default (`maxCols = 4`):
 *   1..4 -> 1 row; 5, 6, 9 -> 3 cols (3+2, 3+3, 3+3+3); 7, 8, 10+ -> 4 cols.
 * - Solo-squad expanded (`maxCols = 5`):
 *   1..5 -> 1 row (full horizontal viewport); 6 -> 3 cols (3+3); 7..8 -> 4 cols; 9+ -> 5 cols.
 */
export function pickAdaptiveGridCols(count: number, maxCols: number = 4): number {
  if (count <= 1) return 1
  if (maxCols >= 5) {
    if (count <= 5) return count
    if (count === 6) return 3
    if (count === 7 || count === 8) return 4
    return 5
  }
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

export const SUB_TEAM_HEADER_H = 30
export const SUB_TEAM_HEADER_GAP = 12
export const SUB_TEAM_PAD_X = 16
export const SUB_TEAM_PAD_BOTTOM = 16
export const SUB_TEAM_ROW_GAP_Y = 24

function resolveNodeDim(node: TopologyNode): { width: number; height: number } {
  const fallback =
    node.type === 'subTeamGroup'
      ? NODE_DIMENSIONS.subTeamGroup
      : node.type === 'directFleet'
        ? NODE_DIMENSIONS.directFleet
        : node.type === 'orphanPool'
          ? NODE_DIMENSIONS.orphanPool
          : node.type === 'slackGroup'
            ? NODE_DIMENSIONS.slackGroup
            : node.type === 'slackChannel'
              ? NODE_DIMENSIONS.slackChannel
              : node.type === 'slackColleague'
                ? NODE_DIMENSIONS.slackColleague
                : node.type === 'owner'
                  ? NODE_DIMENSIONS.owner
                  : node.type === 'moss'
                    ? NODE_DIMENSIONS.moss
                    : NODE_DIMENSIONS.session
  const styleW = typeof node.style?.width === 'number' ? node.style.width : undefined
  const styleH = typeof node.style?.height === 'number' ? node.style.height : undefined
  return {
    width: node.width ?? styleW ?? node.initialWidth ?? fallback.width,
    height: node.height ?? styleH ?? node.initialHeight ?? fallback.height,
  }
}

/**
 * Resolves bounding-box overlaps among a subset of peer nodes (either siblings sharing a
 * container `parentId`, or top-level workspace containers) using minimum-penetration axis
 * separation while keeping `anchorId` (the node the user explicitly moved) pinned in place.
 */
function resolvePeerBoxOverlaps(
  nodes: TopologyNode[],
  peerIds: ReadonlySet<string>,
  anchorId: string,
  gapX: number,
  gapY: number,
  minTopY?: number,
): TopologyNode[] {
  if (peerIds.size < 2) return nodes

  const working = new Map<string, { x: number; y: number; w: number; h: number }>()
  const orderedIds: string[] = []
  for (const n of nodes) {
    if (!peerIds.has(n.id)) continue
    const { width, height } = resolveNodeDim(n)
    working.set(n.id, { x: n.position.x, y: n.position.y, w: width, h: height })
    orderedIds.push(n.id)
  }

  let movedAny = false
  const MAX_PASSES = 18
  for (let pass = 0; pass < MAX_PASSES; pass++) {
    let passMoved = false
    for (let i = 0; i < orderedIds.length; i++) {
      const idA = orderedIds[i]!
      const a = working.get(idA)!
      for (let j = i + 1; j < orderedIds.length; j++) {
        const idB = orderedIds[j]!
        const b = working.get(idB)!

        const overlapX = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x) + gapX
        const overlapY = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y) + gapY
        if (overlapX <= 0 || overlapY <= 0) continue

        passMoved = true
        movedAny = true

        const aIsAnchor = idA === anchorId
        const bIsAnchor = idB === anchorId
        const aCx = a.x + a.w / 2
        const aCy = a.y + a.h / 2
        const bCx = b.x + b.w / 2
        const bCy = b.y + b.h / 2

        if (overlapX <= overlapY) {
          const dir = bCx >= aCx ? 1 : -1
          if (aIsAnchor) {
            b.x = Math.round(b.x + dir * overlapX)
          } else if (bIsAnchor) {
            a.x = Math.round(a.x - dir * overlapX)
          } else {
            const half = Math.ceil(overlapX / 2)
            a.x = Math.round(a.x - dir * half)
            b.x = Math.round(b.x + dir * (overlapX - half))
          }
        } else {
          const dir = bCy >= aCy ? 1 : -1
          if (aIsAnchor) {
            b.y = Math.round(b.y + dir * overlapY)
          } else if (bIsAnchor) {
            a.y = Math.round(a.y - dir * overlapY)
          } else {
            const half = Math.ceil(overlapY / 2)
            a.y = Math.round(a.y - dir * half)
            b.y = Math.round(b.y + dir * (overlapY - half))
          }
        }

        if (minTopY !== undefined) {
          if (a.y < minTopY && !aIsAnchor) a.y = minTopY
          if (b.y < minTopY && !bIsAnchor) b.y = minTopY
        }
      }
    }
    if (!passMoved) break
  }

  if (!movedAny) return nodes
  return nodes.map((n) => {
    const pos = working.get(n.id)
    if (!pos) return n
    if (pos.x === n.position.x && pos.y === n.position.y) return n
    return {
      ...n,
      position: { x: pos.x, y: pos.y },
    }
  })
}

const TOP_LEVEL_WORKSPACE_TYPES = new Set([
  'directFleet',
  'session',
  'orphanPool',
  'slackGroup',
])

const TOP_LEVEL_GAP_X = 56
const TOP_LEVEL_GAP_Y = 48

/**
 * Recalculates a `directFleet` (or nested `subTeamGroup` + its enclosing `directFleet`)
 * position & dimensions after a child session card is dragged inside it, resolving any
 * sibling overlaps inside the container and pushing apart overlapping sibling top-level
 * workspaces so expanding a squad never collides with neighboring squads.
 */
export function fitFleetContainerToChildren(
  nodes: TopologyNode[],
  containerId: string,
  draggedChildId?: string,
): TopologyNode[] {
  const container = nodes.find(
    (n) => n.id === containerId && (n.type === 'directFleet' || n.type === 'subTeamGroup'),
  )
  if (!container) return nodes

  const isSubTeam = container.type === 'subTeamGroup'
  let workingNodes = nodes

  // 1. Resolve sibling overlaps inside this container before measuring bounds.
  if (draggedChildId) {
    const siblingIds = new Set(
      workingNodes.filter((n) => n.parentId === containerId).map((n) => n.id),
    )
    if (siblingIds.has(draggedChildId) && siblingIds.size > 1) {
      workingNodes = resolvePeerBoxOverlaps(
        workingNodes,
        siblingIds,
        draggedChildId,
        GRID_GAP_X,
        isSubTeam ? SUB_TEAM_ROW_GAP_Y : GRID_GAP_Y,
      )
    }
  }

  const freshContainer = workingNodes.find((n) => n.id === containerId)
  if (!freshContainer) return workingNodes
  const children = workingNodes.filter((n) => n.parentId === containerId)
  if (children.length === 0) return workingNodes

  const padX = isSubTeam ? SUB_TEAM_PAD_X : FLEET_CONTAINER_PAD_X
  const padBottom = isSubTeam ? SUB_TEAM_PAD_BOTTOM : FLEET_CONTAINER_PAD_BOTTOM
  const minChildTop = isSubTeam
    ? SUB_TEAM_HEADER_H + SUB_TEAM_HEADER_GAP
    : FLEET_CONTAINER_HEADER_H + FLEET_CONTAINER_HEADER_GAP
  const minW = isSubTeam ? NODE_DIMENSIONS.subTeamGroup.width : FLEET_CONTAINER_MIN_W

  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  for (const c of children) {
    const { width: w, height: h } = resolveNodeDim(c)
    minX = Math.min(minX, c.position.x)
    minY = Math.min(minY, c.position.y)
    maxX = Math.max(maxX, c.position.x + w)
    maxY = Math.max(maxY, c.position.y + h)
  }

  const shiftX = minX - padX
  const shiftY = minY - minChildTop
  const innerW = maxX - minX
  const nextW = Math.max(minW, Math.round(innerW + padX * 2))
  const nextH = Math.round(minChildTop + (maxY - minY) + padBottom)
  const nextContainerX = Math.round(freshContainer.position.x + shiftX)
  const nextContainerY = Math.round(freshContainer.position.y + shiftY)

  const unchanged =
    shiftX === 0 &&
    shiftY === 0 &&
    freshContainer.width === nextW &&
    freshContainer.height === nextH

  let nextNodes = unchanged
    ? workingNodes
    : workingNodes.map((n) => {
        if (n.id === containerId) {
          return {
            ...n,
            position: { x: nextContainerX, y: nextContainerY },
            width: nextW,
            height: nextH,
            initialWidth: nextW,
            initialHeight: nextH,
            style: { ...(n.style ?? {}), width: nextW, height: nextH },
          }
        }
        if (n.parentId === containerId) {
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

  // 2. If we resized a nested subTeamGroup, propagate upward to its enclosing directFleet
  //    (treating the subTeamGroup as the moved anchor so siblings inside the fleet stay clear).
  if (isSubTeam && freshContainer.parentId) {
    return fitFleetContainerToChildren(nextNodes, freshContainer.parentId, containerId)
  }

  // 3. After resizing a top-level directFleet, resolve any overlap with neighboring top-level
  //    workspaces (sibling squads, standalone sessions, orphan pool, Slack groups).
  const topPeers = new Set(
    nextNodes
      .filter((n) => !n.parentId && n.type !== undefined && TOP_LEVEL_WORKSPACE_TYPES.has(n.type))
      .map((n) => n.id),
  )
  if (topPeers.has(containerId) && topPeers.size > 1) {
    const moss = nextNodes.find((n) => n.id === 'moss-kube')
    const minTopY = moss
      ? Math.round(moss.position.y + resolveNodeDim(moss).height + 48)
      : undefined
    nextNodes = resolvePeerBoxOverlaps(
      nextNodes,
      topPeers,
      containerId,
      TOP_LEVEL_GAP_X,
      TOP_LEVEL_GAP_Y,
      minTopY,
    )
  }

  return nextNodes
}

/**
 * Unified post-drag settlement entrypoint called from React Flow's `onNodeDragStop`:
 * - Dragging a card or sub-team inside a container resolves sibling overlaps, refits all
 *   ancestor containers, and pushes apart any overlapping top-level sibling workspaces.
 * - Dragging a top-level squad container or standalone card pushes apart overlapping
 *   top-level sibling workspaces with clean clearance.
 */
export function settleTopologyAfterDrag(
  nodes: TopologyNode[],
  draggedNodeId: string,
): TopologyNode[] {
  const dragged = nodes.find((n) => n.id === draggedNodeId)
  if (!dragged) return nodes

  if (
    dragged.parentId &&
    (dragged.parentId.startsWith('direct-fleet:') || dragged.parentId.startsWith('sub-team:'))
  ) {
    return fitFleetContainerToChildren(nodes, dragged.parentId, dragged.id)
  }

  if (!dragged.parentId && dragged.type && TOP_LEVEL_WORKSPACE_TYPES.has(dragged.type)) {
    const topPeers = new Set(
      nodes
        .filter((n) => !n.parentId && n.type !== undefined && TOP_LEVEL_WORKSPACE_TYPES.has(n.type))
        .map((n) => n.id),
    )
    if (topPeers.size > 1) {
      const moss = nodes.find((n) => n.id === 'moss-kube')
      const minTopY = moss
        ? Math.round(moss.position.y + resolveNodeDim(moss).height + 48)
        : undefined
      return resolvePeerBoxOverlaps(
        nodes,
        topPeers,
        dragged.id,
        TOP_LEVEL_GAP_X,
        TOP_LEVEL_GAP_Y,
        minTopY,
      )
    }
  }

  return nodes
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
 *    - `slack-channels-group` (Slack Topics / channels, toggled by `showSlackTopics`, default ON)
 *    - `slack-humans-group` (followed human colleagues, toggled by `showColleagues`, default OFF)
 *    - `slack-agents-group` (followed agent colleagues, toggled by `showColleagues`, default OFF)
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
  readOnly = false,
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
      readOnly,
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
    const SQUAD_GAP_X = 44
    const SQUAD_GAP_Y = 42
    const MAX_ROW_WIDTH = 2680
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

    const isSoloSquadMode = groupsMap.size === 1
    const adaptiveMaxCols = isSoloSquadMode ? 5 : 4
    const TREE_MAX_ROW_W = isSoloSquadMode ? 1650 : 1280

    // Pre-detect tall squads (>= 6 members or internal reporting trees) so peer flat 4-member
    // squads can fold into balanced 2x2 grids instead of ultra-wide 4x1 ribbons.
    const tallSquadKeys = new Set<string>()
    for (const [key, { members: rawMembers }] of groupsMap.entries()) {
      if (rawMembers.length >= 6) {
        tallSquadKeys.add(key)
        continue
      }
      const slotSet = new Set(rawMembers.map((m) => m.slot_id))
      const hasTree = rawMembers.some(
        (m) =>
          Boolean(m.parent_slot_id) &&
          m.parent_slot_id !== m.slot_id &&
          slotSet.has(m.parent_slot_id!) &&
          managedSlotSet.has(m.parent_slot_id!),
      )
      if (hasTree) tallSquadKeys.add(key)
    }

    interface BuiltSquadPlacement {
      session: TeamSessionNode
      relX: number
      relY: number
    }

    interface BuiltSubTeamMember {
      session: TeamSessionNode
      relX: number
      relY: number
    }

    interface BuiltSubTeamGroup {
      id: string
      leaderSlotId: string
      leaderName: string
      x: number
      y: number
      width: number
      height: number
      members: BuiltSubTeamMember[]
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
      subTeamGroups: BuiltSubTeamGroup[]
      subTeamWrappedChildSlots: Set<string>
      internalEdges: Array<{ sourceSlot: string; targetSlot: string; child: TeamSessionNode }>
    }

    const crossSquadEdges: Array<{ sourceSlot: string; targetSlot: string; child: TeamSessionNode }> = []
    const crossSquadChildSlots = new Set<string>()

    const squads: BuiltSquad[] = [...groupsMap.entries()]
      .map(([normalizedKey, { displayName: groupName, members: rawMembers }]) => {
        const members = sortSessions(rawMembers)
        const squadSlotSet = new Set(members.map((m) => m.slot_id))
        const isSingle = members.length === 1
        const hasOtherTallSquad =
          tallSquadKeys.size > (tallSquadKeys.has(normalizedKey) ? 1 : 0)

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
            subTeamGroups: [],
            subTeamWrappedChildSlots: new Set<string>(),
            internalEdges,
          }
        }

        // 1. Lay out internal pyramid tree(s) with a Smart Wrapped Org-Tree algorithm:
        //    - Direct leaf subordinates fit on 1 row up to `adaptiveMaxCols` (4 multi-squad, 5 solo-squad)
        //      with direct 1-to-N reporting edges.
        //    - Whenever direct leaf subordinates wrap onto >= 2 rows (`leafChildren.length > cols`),
        //      wrap them inside a nested `subTeamGroup` container with ONE single reporting edge from
        //      leader -> subTeamGroup so zero edges cross row-1 cards.
        //    - Multi-level branch subtrees arrange side-by-side and wrap cleanly if exceeding TREE_MAX_ROW_W.
        //    - Zero overlap guaranteed mathematically by bounding-box composition.
        const treeCoords = new Map<string, { x: number; y: number }>()
        const treeSubTeamGroups: BuiltSubTeamGroup[] = []
        const subTeamWrappedChildSlots = new Set<string>()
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
            subTeamGroups: BuiltSubTeamGroup[]
          }

          const layoutSubtree = (root: TeamSessionNode): SubtreeBox => {
            visitedTree.add(root.slot_id)
            const directChildren = (childrenByParent.get(root.slot_id) ?? []).filter(
              (c) => !visitedTree.has(c.slot_id),
            )
            if (directChildren.length === 0) {
              return {
                w: cardW,
                h: cardH,
                coords: [{ slotId: root.slot_id, x: 0, y: 0 }],
                subTeamGroups: [],
              }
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
            const branchSubTeamGroups: BuiltSubTeamGroup[] = []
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
                  for (const stg of b.subTeamGroups) {
                    branchSubTeamGroups.push({ ...stg, x: xCur + stg.x, y: yCur + stg.y })
                  }
                  xCur += b.w + TREE_SUBTREE_GAP_X
                  rH = Math.max(rH, b.h)
                }
                yCur += rH + (rIdx < rows.length - 1 ? TREE_WRAP_GAP_Y : 0)
              })
              branchesH = yCur
            }

            // Layout direct leaf subordinates:
            // - Single row (leafChildren.length <= cols): direct sibling cards under leader
            // - Multi-row (leafChildren.length > cols): nested `subTeamGroup` wrapper with 1 clean edge
            let leavesW = 0
            let leavesH = 0
            const leafCoords: Array<{ slotId: string; x: number; y: number }> = []
            let leafSubTeamGroup: BuiltSubTeamGroup | null = null
            if (leafChildren.length > 0) {
              const cols = pickAdaptiveGridCols(leafChildren.length, adaptiveMaxCols)
              const totalRows = Math.ceil(leafChildren.length / cols)
              if (totalRows >= 2) {
                const gridW = cols * cardW + (cols - 1) * GRID_GAP_X
                const gridH = totalRows * cardH + (totalRows - 1) * SUB_TEAM_ROW_GAP_Y
                const groupW = gridW + SUB_TEAM_PAD_X * 2
                const groupH = SUB_TEAM_HEADER_H + SUB_TEAM_HEADER_GAP + gridH + SUB_TEAM_PAD_BOTTOM
                leavesW = groupW
                leavesH = groupH
                const groupMembers: BuiltSubTeamMember[] = []
                for (let r = 0; r < totalRows; r++) {
                  const rowSlice = leafChildren.slice(r * cols, (r + 1) * cols)
                  const rowW = rowSlice.length * cardW + (rowSlice.length - 1) * GRID_GAP_X
                  const rowStartX = Math.round((groupW - rowW) / 2)
                  const rowY = SUB_TEAM_HEADER_H + SUB_TEAM_HEADER_GAP + r * (cardH + SUB_TEAM_ROW_GAP_Y)
                  rowSlice.forEach((child, cIdx) => {
                    visitedTree.add(child.slot_id)
                    subTeamWrappedChildSlots.add(child.slot_id)
                    groupMembers.push({
                      session: child,
                      relX: rowStartX + cIdx * (cardW + GRID_GAP_X),
                      relY: rowY,
                    })
                  })
                }
                leafSubTeamGroup = {
                  id: makeSubTeamGroupId(root.slot_id),
                  leaderSlotId: root.slot_id,
                  leaderName: root.name,
                  x: 0,
                  y: 0,
                  width: groupW,
                  height: groupH,
                  members: groupMembers,
                }
              } else {
                leavesW = leafChildren.length * cardW + (leafChildren.length - 1) * GRID_GAP_X
                leavesH = cardH
                leafChildren.forEach((child, cIdx) => {
                  visitedTree.add(child.slot_id)
                  leafCoords.push({
                    slotId: child.slot_id,
                    x: cIdx * (cardW + GRID_GAP_X),
                    y: 0,
                  })
                })
              }
            }

            const hasBranches = branchCoords.length > 0 || branchSubTeamGroups.length > 0
            const hasLeaves = leafCoords.length > 0 || leafSubTeamGroup !== null
            const sideBySide =
              hasBranches && hasLeaves && branchesW + TREE_SUBTREE_GAP_X + leavesW <= TREE_MAX_ROW_W

            const totalW = sideBySide
              ? Math.max(cardW, branchesW + TREE_SUBTREE_GAP_X + leavesW)
              : Math.max(cardW, branchesW, leavesW)
            const coords: Array<{ slotId: string; x: number; y: number }> = [
              { slotId: root.slot_id, x: Math.round((totalW - cardW) / 2), y: 0 },
            ]
            const outSubTeamGroups: BuiltSubTeamGroup[] = []
            let yCursor = cardH + TREE_RANK_GAP_Y

            if (sideBySide) {
              const combinedW = branchesW + TREE_SUBTREE_GAP_X + leavesW
              const bx = Math.round((totalW - combinedW) / 2)
              const lx = bx + branchesW + TREE_SUBTREE_GAP_X
              for (const pt of branchCoords) {
                coords.push({ slotId: pt.slotId, x: bx + pt.x, y: yCursor + pt.y })
              }
              for (const stg of branchSubTeamGroups) {
                outSubTeamGroups.push({ ...stg, x: bx + stg.x, y: yCursor + stg.y })
              }
              for (const pt of leafCoords) {
                coords.push({ slotId: pt.slotId, x: lx + pt.x, y: yCursor + pt.y })
              }
              if (leafSubTeamGroup) {
                outSubTeamGroups.push({
                  ...leafSubTeamGroup,
                  x: lx + leafSubTeamGroup.x,
                  y: yCursor + leafSubTeamGroup.y,
                })
              }
              yCursor += Math.max(branchesH, leavesH)
            } else {
              if (hasBranches) {
                const bx = Math.round((totalW - branchesW) / 2)
                for (const pt of branchCoords) {
                  coords.push({ slotId: pt.slotId, x: bx + pt.x, y: yCursor + pt.y })
                }
                for (const stg of branchSubTeamGroups) {
                  outSubTeamGroups.push({ ...stg, x: bx + stg.x, y: yCursor + stg.y })
                }
                yCursor += branchesH + (hasLeaves ? TREE_WRAP_GAP_Y : 0)
              }
              if (hasLeaves) {
                const lx = Math.round((totalW - leavesW) / 2)
                for (const pt of leafCoords) {
                  coords.push({ slotId: pt.slotId, x: lx + pt.x, y: yCursor + pt.y })
                }
                if (leafSubTeamGroup) {
                  outSubTeamGroups.push({
                    ...leafSubTeamGroup,
                    x: lx + leafSubTeamGroup.x,
                    y: yCursor + leafSubTeamGroup.y,
                  })
                }
                yCursor += leavesH
              }
            }
            return { w: totalW, h: yCursor, coords, subTeamGroups: outSubTeamGroups }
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
              for (const stg of b.subTeamGroups) {
                treeSubTeamGroups.push({ ...stg, x: xCur + stg.x, y: yCur + stg.y })
              }
              xCur += b.w + TREE_SUBTREE_GAP_X
              rH = Math.max(rH, b.h)
            }
            yCur += rH + (rIdx < rootRows.length - 1 ? TREE_WRAP_GAP_Y : 0)
          })
          treeH = Math.max(cardH, yCur)
        }

        // 2. Lay out same-group direct leaf members in a balanced grid below tree(s).
        //    In multi-squad mode, fold flat 4-member squads into a balanced 2x2 grid when a
        //    sibling squad is tall (>= 6 members or internal trees) to eliminate skinny ribbons.
        let leafW = 0
        let leafH = 0
        let leafCols = 1
        if (leafMembers.length > 0) {
          leafCols = pickAdaptiveGridCols(leafMembers.length, adaptiveMaxCols)
          if (
            !isSoloSquadMode &&
            treeMembers.length === 0 &&
            leafMembers.length === 4 &&
            hasOtherTallSquad
          ) {
            leafCols = 2
          } else if (treeW > 0) {
            const fitCols = Math.max(
              2,
              Math.min(adaptiveMaxCols, Math.floor((treeW + GRID_GAP_X) / (cardW + GRID_GAP_X))),
            )
            leafCols = Math.min(leafMembers.length, Math.max(leafCols, fitCols))
            leafCols = Math.min(adaptiveMaxCols, leafCols)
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
          if (subTeamWrappedChildSlots.has(tm.slot_id)) continue
          const c = treeCoords.get(tm.slot_id)
          if (!c) continue
          placements.push({
            session: tm,
            relX: treeStartX + c.x,
            relY: treeStartY + c.y,
          })
        }

        const subTeamGroups: BuiltSubTeamGroup[] = treeSubTeamGroups.map((stg) => ({
          ...stg,
          x: treeStartX + stg.x,
          y: treeStartY + stg.y,
        }))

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
          subTeamGroups,
          subTeamWrappedChildSlots,
          internalEdges,
        }
      })
      // Stable deterministic squad ordering (member count -> normalized squad name; never volatile busyCount)
      .sort((a, b) => {
        if (b.members.length !== a.members.length) return b.members.length - a.members.length
        return a.normalizedKey.localeCompare(b.normalizedKey)
      })

    // Assign deterministic squad themes by sorted squad index before 2D placement
    const squadThemes = squads.map((_, idx) => pickSquadTheme(idx))

    // Balanced 2D shortest-column masonry placement:
    // - Row 1 seeds up to MAX_ROW_WIDTH side-by-side so 2 squads + 2-3 standalone cards sit
    //   cleanly on Row 1 with direct non-crossing top edges from moss-kube.
    // - When 4+ squads genuinely wrap, each overflowing item is placed into the column minimizing
    //   resulting bottomY (packing consecutive single cards onto a shared column shelf when space
    //   permits), eliminating giant empty voids while guaranteeing zero bounding-box overlap.
    interface MasonryShelfRow {
      items: Array<{ sq: BuiltSquad; theme: SquadTheme }>
      width: number
      height: number
      yOffset: number
    }
    interface MasonryColumn {
      colW: number
      bottomY: number
      rows: MasonryShelfRow[]
    }

    const columns: MasonryColumn[] = []
    let row1Width = 0
    let seedIdx = 0
    while (seedIdx < squads.length) {
      const sq = squads[seedIdx]!
      const addedW = columns.length === 0 ? sq.boxW : SQUAD_GAP_X + sq.boxW
      if (columns.length > 0 && row1Width + addedW > MAX_ROW_WIDTH) break
      columns.push({
        colW: sq.boxW,
        bottomY: sq.boxH,
        rows: [
          {
            items: [{ sq, theme: squadThemes[seedIdx]! }],
            width: sq.boxW,
            height: sq.boxH,
            yOffset: 0,
          },
        ],
      })
      row1Width += addedW
      seedIdx++
    }

    for (let i = seedIdx; i < squads.length; i++) {
      const sq = squads[i]!
      const theme = squadThemes[i]!
      let bestColIdx = 0
      let bestShareShelf = false
      let bestEndY = Infinity
      let bestNoWiden = false

      for (let cIdx = 0; cIdx < columns.length; cIdx++) {
        const col = columns[cIdx]!
        const lastRow = col.rows[col.rows.length - 1]!
        const canShareShelf =
          sq.isSingle &&
          lastRow.items.every((it) => it.sq.isSingle) &&
          lastRow.width + SQUAD_GAP_X + sq.boxW <= col.colW

        const candidateEndY = canShareShelf
          ? lastRow.yOffset + Math.max(lastRow.height, sq.boxH)
          : col.bottomY + SQUAD_GAP_Y + sq.boxH
        const candidateNoWiden = sq.boxW <= col.colW

        if (
          candidateEndY < bestEndY ||
          (candidateEndY === bestEndY && candidateNoWiden && !bestNoWiden)
        ) {
          bestEndY = candidateEndY
          bestColIdx = cIdx
          bestShareShelf = canShareShelf
          bestNoWiden = candidateNoWiden
        }
      }

      const targetCol = columns[bestColIdx]!
      if (bestShareShelf) {
        const lastRow = targetCol.rows[targetCol.rows.length - 1]!
        lastRow.items.push({ sq, theme })
        lastRow.width += SQUAD_GAP_X + sq.boxW
        lastRow.height = Math.max(lastRow.height, sq.boxH)
        targetCol.bottomY = Math.max(targetCol.bottomY, lastRow.yOffset + lastRow.height)
      } else {
        const yOffset = targetCol.bottomY + SQUAD_GAP_Y
        targetCol.rows.push({
          items: [{ sq, theme }],
          width: sq.boxW,
          height: sq.boxH,
          yOffset,
        })
        targetCol.colW = Math.max(targetCol.colW, sq.boxW)
        targetCol.bottomY = yOffset + sq.boxH
      }
    }

    const baseTopY = cursorY + SECTION_GAP_Y + 14
    const totalColumnsW =
      columns.reduce((sum, col) => sum + col.colW, 0) +
      Math.max(0, columns.length - 1) * SQUAD_GAP_X
    let colX = Math.round(anchorCenterX - totalColumnsW / 2)
    let maxColBottomY = 0

    for (const col of columns) {
      maxLocalRightX = Math.max(maxLocalRightX, colX + col.colW)
      maxColBottomY = Math.max(maxColBottomY, col.bottomY)

      for (const shelfRow of col.rows) {
        let xCursor = colX + Math.round((col.colW - shelfRow.width) / 2)
        const itemTopY = baseTopY + shelfRow.yOffset

        for (const { sq, theme: squadTheme } of shelfRow.items) {
          maxLocalRightX = Math.max(maxLocalRightX, xCursor + sq.boxW)
          const anyBusy = sq.busyCount > 0

          if (sq.isSingle) {
            const session = sq.members[0]!
            const id = sessionNodeId(session.slot_id)
            nodePosById.set(id, { x: xCursor, y: itemTopY })
            nodes.push({
              id,
              type: 'session',
              zIndex: 10,
              position: { x: xCursor, y: itemTopY },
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
            nodePosById.set(fleetId, { x: xCursor, y: itemTopY })

            // Pre-build all child session & subTeamGroup nodes so container `dimmed` is order-independent
            let squadHasMatch = hasQuery && sq.groupName.toLowerCase().includes(q)
            const directChildNodes: TopologyNode[] = sq.placements.map((p) => {
              const id = sessionNodeId(p.session.slot_id)
              const childData = makeSessionNodeData(p.session, id)
              if (childData.highlighted) squadHasMatch = true
              nodePosById.set(id, { x: xCursor + p.relX, y: itemTopY + p.relY })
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

            const subTeamNodeBundles: Array<{
              groupNode: TopologyNode
              memberNodes: TopologyNode[]
              stg: BuiltSubTeamGroup
              busyCount: number
              interruptedCount: number
            }> = sq.subTeamGroups.map((stg) => {
              let groupHasMatch = hasQuery && stg.leaderName.toLowerCase().includes(q)
              let stgBusyCount = 0
              let stgAttentionCount = 0
              let stgInterruptedCount = 0

              const memberNodes: TopologyNode[] = stg.members.map((m) => {
                const id = sessionNodeId(m.session.slot_id)
                const childData = makeSessionNodeData(m.session, id)
                if (childData.highlighted) groupHasMatch = true
                if (m.session.status === 'running' && m.session.busy) stgBusyCount++
                if (m.session.status === 'running' && Boolean(m.session.attention)) stgAttentionCount++
                if (m.session.status === 'interrupted') stgInterruptedCount++
                nodePosById.set(id, {
                  x: xCursor + stg.x + m.relX,
                  y: itemTopY + stg.y + m.relY,
                })
                return {
                  id,
                  type: 'session',
                  parentId: stg.id,
                  zIndex: 10,
                  position: { x: m.relX, y: m.relY },
                  initialWidth: cardW,
                  initialHeight: cardH,
                  data: childData,
                }
              })

              if (groupHasMatch) squadHasMatch = true
              nodePosById.set(stg.id, { x: xCursor + stg.x, y: itemTopY + stg.y })

              const groupNode: TopologyNode = {
                id: stg.id,
                type: 'subTeamGroup',
                parentId: fleetId,
                position: { x: stg.x, y: stg.y },
                width: stg.width,
                height: stg.height,
                initialWidth: stg.width,
                initialHeight: stg.height,
                style: { width: stg.width, height: stg.height },
                zIndex: 4,
                draggable: true,
                selectable: false,
                data: {
                  kind: 'subTeamGroup',
                  leaderSlotId: stg.leaderSlotId,
                  leaderName: stg.leaderName,
                  squadTheme,
                  count: stg.members.length,
                  busyCount: stgBusyCount,
                  attentionCount: stgAttentionCount,
                  interruptedCount: stgInterruptedCount,
                  highlighted: false,
                  dimmed: hasQuery && !groupHasMatch,
                },
              }

              return {
                groupNode,
                memberNodes,
                stg,
                busyCount: stgBusyCount,
                interruptedCount: stgInterruptedCount,
              }
            })

            // Strict parent-before-child ordering: directFleet -> direct sessions -> subTeamGroup -> member sessions
            nodes.push({
              id: fleetId,
              type: 'directFleet',
              position: { x: xCursor, y: itemTopY },
              width: sq.boxW,
              height: sq.boxH,
              initialWidth: sq.boxW,
              initialHeight: sq.boxH,
              style: { width: sq.boxW, height: sq.boxH },
              zIndex: 0,
              draggable: true,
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

            nodes.push(...directChildNodes)

            for (const bundle of subTeamNodeBundles) {
              nodes.push(bundle.groupNode)
              nodes.push(...bundle.memberNodes)

              const srcId = sessionNodeId(bundle.stg.leaderSlotId)
              const isBusy = bundle.busyCount > 0
              const allInterrupted =
                bundle.stg.members.length > 0 &&
                bundle.interruptedCount === bundle.stg.members.length
              const strokeColor = isBusy
                ? 'var(--primary)'
                : allInterrupted
                  ? 'var(--crimson)'
                  : 'var(--moss)'
              structuralEdges.push({
                id: `edge:${srcId}->${bundle.stg.id}`,
                source: srcId,
                target: bundle.stg.id,
                sourceHandle: 'bottom',
                targetHandle: 'top',
                type: 'smoothstep',
                pathOptions: { borderRadius: 12, offset: 22 },
                zIndex: 15,
                animated: isBusy,
                style: {
                  stroke: strokeColor,
                  strokeWidth: isBusy ? 2 : 1.7,
                },
                markerEnd: {
                  type: MarkerType.ArrowClosed,
                  color: strokeColor,
                  width: 13,
                  height: 13,
                },
              } as Edge)
            }

            for (const edge of sq.internalEdges) {
              // Wrapped multi-row leaf subordinates are connected via a single leader -> subTeamGroup edge
              if (sq.subTeamWrappedChildSlots.has(edge.targetSlot)) continue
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
                  strokeWidth: isBusy ? 2 : 1.5,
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
        }
      }

      colX += col.colW + SQUAD_GAP_X
    }
    cursorY = baseTopY + maxColBottomY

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
      draggable: true,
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
  //   1. `slack-channels-group` — Slack Topics / channels (when showSlackTopics && channels > 0)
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
            draggable: true,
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
            draggable: true,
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
          fontSize: 12,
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
    case 'subTeamGroup':
      return `stg|${data.leaderSlotId}|${data.leaderName}|${data.squadTheme?.id ?? ''}|${data.count}|${data.busyCount}|${data.attentionCount}|${data.interruptedCount}|${data.dimmed}`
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
      parts.push(`c|${n.id}|${n.parentId ?? ''}`)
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
