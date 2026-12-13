import '@xyflow/react/dist/style.css'
import '../../styles/react-flow-theme.css'

import {
  RiFocus3Line,
  RiLayoutGridLine,
  RiPulseLine,
} from '@remixicon/react'
import {
  Background,
  BackgroundVariant,
  Controls,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useEdgesState,
  useNodesInitialized,
  useNodesState,
  useReactFlow,
  type Edge,
  type Node,
} from '@xyflow/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { toast } from 'sonner'
import {
  AdaptiveTabSwitch,
  HeaderSearch,
  MossTooltip,
  StatusPill,
  useComposedInput,
  type AdaptiveTabItem,
} from '../../components/larry-ui'
import type { TeamTopologyResponse } from '../../lib/types'
import { NodeInspectorDrawer } from './NodeInspectorDrawer'
import {
  buildTopologyGraph,
  isSessionRecentlyActive,
  type TopologyNode,
  type TopologyScope,
} from './topologyLayout'
import { TOPOLOGY_NODE_TYPES } from './TopologyNodes'

export interface OrgTopologyCanvasProps {
  data: TeamTopologyResponse
  mutating: boolean
  enrollingSlotIds: ReadonlySet<string>
  onEnroll: (slotId: string) => Promise<void>
  onEnrollSelected: (slotIds: string[]) => Promise<void>
  onUnenroll: (slotId: string) => Promise<void>
  onUpdateMember: (payload: {
    slot_id: string
    parent_slot_id?: string | null
    org_role?: string | null
    team_group?: string | null
  }) => Promise<void>
  onAddLink: (payload: {
    from_slot_id: string
    to_slot_id: string
    kind?: 'peer' | 'collaborates_with'
    note?: string | null
  }) => Promise<void>
  onRemoveLink: (fromSlotId: string, toSlotId: string) => Promise<void>
  onSyncCharter: (slotId: string) => Promise<void>
}

const SCOPE_ITEMS: readonly AdaptiveTabItem<TopologyScope>[] = [
  { value: 'all', label: '全部拓扑' },
  { value: 'local', label: '仅本机编队' },
  { value: 'slack', label: '含 Slack 协作网' },
]

function miniMapNodeColor(node: Node): string {
  switch (node.type) {
    case 'owner':
      return 'color-mix(in oklab, var(--primary) 55%, var(--card))'
    case 'moss':
      return 'color-mix(in oklab, var(--moss) 55%, var(--card))'
    case 'directFleet': {
      const data = node.data as { squadTheme?: { minimapFill?: string } }
      return data.squadTheme?.minimapFill ?? 'color-mix(in oklab, var(--muted-foreground) 12%, var(--card))'
    }
    case 'orphanPool':
      return 'color-mix(in oklab, var(--amber) 12%, var(--card))'
    case 'slackChannel':
    case 'slackColleague':
      return 'color-mix(in oklab, var(--indigo) 38%, var(--card))'
    case 'session': {
      const data = node.data as {
        session?: { enrolled?: boolean; status?: string; busy?: boolean; attention?: string | null }
      }
      if (!data.session?.enrolled) return 'color-mix(in oklab, var(--amber) 45%, var(--card))'
      if (data.session?.status === 'interrupted') return 'color-mix(in oklab, var(--crimson) 48%, var(--card))'
      if (data.session?.attention) return 'color-mix(in oklab, var(--amber) 65%, var(--card))'
      if (data.session?.busy) return 'color-mix(in oklab, var(--primary) 68%, var(--card))'
      return 'color-mix(in oklab, var(--foreground) 18%, var(--card))'
    }
    default:
      return 'color-mix(in oklab, var(--muted-foreground) 22%, var(--card))'
  }
}

function miniMapNodeStrokeColor(node: Node): string {
  switch (node.type) {
    case 'directFleet': {
      const data = node.data as { squadTheme?: { minimapStroke?: string } }
      return data.squadTheme?.minimapStroke ?? 'var(--border-control)'
    }
    case 'orphanPool':
      return 'var(--amber-border)'
    case 'session': {
      const data = node.data as { session?: { busy?: boolean; status?: string } }
      if (data.session?.busy) return 'var(--primary)'
      if (data.session?.status === 'interrupted') return 'var(--crimson-border)'
      return 'var(--border-control)'
    }
    default:
      return 'transparent'
  }
}

function nodeDataFingerprint(data: TopologyNode['data']): string {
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
        data.enrolling ? 1 : 0,
        data.highlighted ? 1 : 0,
        data.dimmed ? 1 : 0,
      ].join('|')
    }
    case 'directFleet':
      return `f|${data.squadTitle}|${data.squadTheme?.id ?? ''}|${data.count}|${data.leaderCount}|${data.busyCount}|${data.runningCount}|${data.attentionCount}|${data.interruptedCount}|${data.dimmed}`
    case 'orphanPool':
      return `p|${data.count}|${data.totalUnmanaged}|${data.runningCount}|${data.dimmed}`
    case 'slackChannel':
      return `ch|${data.channel.channel_id}|${data.channel.name}|${data.channel.worker_active}|${data.colleagueCount}|${data.highlighted}|${data.dimmed}`
    case 'slackColleague':
      return `co|${data.colleague.uid}|${data.colleague.name}|${data.colleague.member_kind}|${data.colleague.dm_locked}|${data.highlighted}|${data.dimmed}`
  }
}

function edgeFingerprint(e: Edge): string {
  return `${e.id}|${e.source}|${e.target}|${e.sourceHandle ?? ''}|${e.targetHandle ?? ''}|${e.animated ? 1 : 0}|${String(e.style?.stroke ?? '')}|${String(e.style?.strokeWidth ?? '')}|${String(e.label ?? '')}`
}

function reconcileNodesIncremental(
  prev: TopologyNode[],
  next: TopologyNode[],
  forceRelayout: boolean,
): TopologyNode[] {
  const prevById = new Map<string, TopologyNode>()
  for (const n of prev) prevById.set(n.id, n)

  // Layout changed when node set, parent containment, or container box size changed.
  const layoutChanged =
    forceRelayout ||
    prev.length !== next.length ||
    next.some((n) => {
      const p = prevById.get(n.id)
      if (!p) return true
      return p.parentId !== n.parentId || p.width !== n.width || p.height !== n.height
    })

  let anyDiff = prev.length !== next.length
  const out: TopologyNode[] = next.map((n, idx) => {
    const p = prevById.get(n.id)
    if (!p) {
      anyDiff = true
      return { ...n, position: { ...n.position } }
    }
    const sameData = nodeDataFingerprint(p.data) === nodeDataFingerprint(n.data)
    if (!layoutChanged && sameData && prev[idx] === p) {
      return p
    }
    if (!layoutChanged) {
      // Preserve user's drag position & selection when only status/data changed!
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

function reconcileEdgesIncremental(prev: Edge[], next: Edge[]): Edge[] {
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

function OrgTopologyCanvasInner({
  data,
  mutating,
  enrollingSlotIds,
  onEnroll,
  onEnrollSelected,
  onUnenroll,
  onUpdateMember,
  onAddLink,
  onRemoveLink,
  onSyncCharter,
}: Readonly<OrgTopologyCanvasProps>) {
  const { fitView } = useReactFlow()
  const nodesInitialized = useNodesInitialized()
  const [scope, setScope] = useState<TopologyScope>('all')
  const [activeOnly, setActiveOnly] = useState(true)
  const [searchQuery, setSearchQuery] = useState('')
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null)
  const [layoutVersion, setLayoutVersion] = useState(0)
  const [viewportReady, setViewportReady] = useState(false)

  const searchInput = useComposedInput(searchQuery, setSearchQuery, { debounceMs: 160 })

  const handleQuickEnroll = useCallback(
    (slotId: string) => {
      void onEnroll(slotId)
    },
    [onEnroll],
  )

  const built = useMemo(
    () =>
      buildTopologyGraph({
        data,
        scope,
        activeOnly,
        searchQuery,
        enrollingSlotIds,
        onQuickEnroll: handleQuickEnroll,
      }),
    [data, scope, activeOnly, searchQuery, enrollingSlotIds, handleQuickEnroll],
  )

  const activeCount = useMemo(
    () => data.stats.active ?? data.nodes.filter((n) => isSessionRecentlyActive(n)).length,
    [data.stats.active, data.nodes],
  )

  const [nodes, setNodes, onNodesChange] = useNodesState<TopologyNode>(built.nodes)
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>(built.edges)

  const lastRelayoutVersionRef = useRef(0)
  useEffect(() => {
    const forceRelayout = layoutVersion !== lastRelayoutVersionRef.current
    lastRelayoutVersionRef.current = layoutVersion
    setNodes((prev) => reconcileNodesIncremental(prev, built.nodes, forceRelayout))
    setEdges((prev) => reconcileEdgesIncremental(prev, built.edges))
  }, [built.nodes, built.edges, layoutVersion, setNodes, setEdges])

  // Zero-flash initial viewport fit: wait until React Flow measures nodes, fit synchronously
  // with duration=0 BEFORE revealing the canvas (opacity 0 -> 1), eliminating the 100%-zoom flash!
  const didInitialFitRef = useRef(false)
  useEffect(() => {
    if (didInitialFitRef.current) return
    if (!nodesInitialized && nodes.length > 0) return
    didInitialFitRef.current = true
    const raf = window.requestAnimationFrame(() => {
      void fitView({ padding: 0.14, duration: 0, maxZoom: 1.08 })
      window.requestAnimationFrame(() => {
        setViewportReady(true)
      })
    })
    return () => window.cancelAnimationFrame(raf)
  }, [nodesInitialized, nodes.length, fitView])

  // Fallback reveal guard in case canvas mounts with 0 measurable nodes
  useEffect(() => {
    if (viewportReady) return
    const timer = window.setTimeout(() => setViewportReady(true), 260)
    return () => window.clearTimeout(timer)
  }, [viewportReady])

  // Smooth fit ONLY when the user explicitly toggles scope / activeOnly filter (NOT on SSE/auto-refresh!)
  const filterKey = `${scope}:${activeOnly}`
  const prevFilterKeyRef = useRef(filterKey)
  useEffect(() => {
    if (prevFilterKeyRef.current === filterKey) return
    prevFilterKeyRef.current = filterKey
    if (!viewportReady) return
    const raf = window.requestAnimationFrame(() => {
      void fitView({ padding: 0.14, duration: 220, maxZoom: 1.08 })
    })
    return () => window.cancelAnimationFrame(raf)
  }, [filterKey, viewportReady, fitView])

  // Center on first search match when query changes
  const firstMatchId = built.matchedNodeIds[0] ?? null
  useEffect(() => {
    if (!firstMatchId || !searchQuery.trim()) return
    const raf = window.requestAnimationFrame(() => {
      void fitView({
        nodes: [{ id: firstMatchId }],
        padding: 0.6,
        duration: 320,
        maxZoom: 1.12,
      })
    })
    return () => window.cancelAnimationFrame(raf)
  }, [firstMatchId, searchQuery, fitView])

  const handleRelayout = useCallback(() => {
    setNodes(built.nodes.map((n) => ({ ...n, position: { ...n.position } })))
    setEdges(built.edges)
    setLayoutVersion((v) => v + 1)
    window.requestAnimationFrame(() => {
      void fitView({ padding: 0.16, duration: 280, maxZoom: 1.1 })
    })
    toast.success('已重新整理拓扑布局')
  }, [built.nodes, built.edges, setNodes, setEdges, fitView])

  const handleFitView = useCallback(() => {
    void fitView({ padding: 0.16, duration: 280, maxZoom: 1.15 })
  }, [fitView])

  const handleSelectNode = useCallback(
    (nextId: string) => {
      setSelectedNodeId(nextId)
      const existsInCanvas = built.nodes.some((n) => n.id === nextId)
      if (existsInCanvas) {
        window.requestAnimationFrame(() => {
          void fitView({
            nodes: [{ id: nextId }],
            padding: 0.65,
            duration: 320,
            maxZoom: 1.12,
          })
        })
      }
    },
    [built.nodes, fitView],
  )

  return (
    <div
      data-slot="team-topology-stage"
      className="flex min-h-[560px] h-[calc(100vh-146px)] flex-1 flex-col gap-2.5"
    >
      {/* Top Canvas Toolbar — single-row on xl+, clean zero-overlap two-row on narrow/mobile */}
      <div
        data-slot="team-topology-toolbar"
        className="flex flex-col gap-2 rounded-[var(--r-card)] border border-border bg-card px-3 py-2 shadow-[var(--shadow-card)] xl:flex-row xl:items-center xl:justify-between"
      >
        <div className="flex min-w-0 items-center justify-between gap-2 xl:shrink-0 xl:justify-start">
          <AdaptiveTabSwitch
            size="sm"
            variant="segmented"
            collapseStrategy="md"
            label="拓扑范围切换"
            items={SCOPE_ITEMS}
            value={scope}
            onChange={setScope}
            className="w-fit min-w-0 max-w-full"
          />

          <MossTooltip content="仅展示最近 3 天内有消息交互，或正在忙碌/含后台与定时任务的活跃会话">
            <button
              type="button"
              aria-pressed={activeOnly}
              onClick={() => setActiveOnly((v) => !v)}
              className={[
                'inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border px-2.5 text-xs font-medium transition-colors',
                activeOnly
                  ? 'border-moss-border bg-moss-soft text-moss-ink'
                  : 'border-border bg-surface-stage text-muted-foreground hover:border-primary-border hover:text-foreground',
              ].join(' ')}
            >
              <RiPulseLine className="size-3.5 shrink-0" aria-hidden="true" />
              <span>活跃中</span>
            </button>
          </MossTooltip>
        </div>

        <div className="flex min-w-0 flex-1 items-center justify-between gap-2">
          <HeaderSearch
            value={searchInput.draft}
            onChange={searchInput.setValue}
            onSubmit={searchInput.commitNow}
            placeholder="定位会话、角色、群组…"
            className="min-w-0 flex-1 xl:max-w-[260px]"
          />

          <div className="flex shrink-0 items-center gap-1.5">
            <MossTooltip content="重置手动拖拽位置并按层级树重新自动排版">
              <button
                type="button"
                aria-label="整理布局"
                onClick={handleRelayout}
                className="inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-lg border border-border bg-surface-stage px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiLayoutGridLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span className="hidden xl:inline">整理布局</span>
              </button>
            </MossTooltip>

            <MossTooltip content="缩放并居中以完整显示所有节点">
              <button
                type="button"
                aria-label="适应画布"
                onClick={handleFitView}
                className="inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-lg border border-border bg-surface-stage px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiFocus3Line className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span className="hidden xl:inline">适应画布</span>
              </button>
            </MossTooltip>
          </div>
        </div>
      </div>

      {/* Compact KPI Strip */}
      <div
        data-slot="team-topology-kpi-strip"
        className="flex flex-wrap items-center justify-between gap-2 px-0.5 text-[11.5px]"
      >
        <div className="flex flex-wrap items-center gap-1.5">
          <StatusPill tone="moss" size="xs" mono>
            已入编 {data.stats.managed}
          </StatusPill>
          <StatusPill tone={data.stats.unmanaged > 0 ? 'amber' : 'neutral'} size="xs" mono>
            游离 {data.stats.unmanaged}
          </StatusPill>
          <StatusPill tone="neutral" size="xs" mono>
            活跃 {activeCount}
          </StatusPill>
          <StatusPill tone="neutral" size="xs" mono>
            运行中 {data.stats.running}
          </StatusPill>
          <StatusPill tone={data.stats.busy > 0 ? 'primary' : 'neutral'} size="xs" mono dot={data.stats.busy > 0} pulse={data.stats.busy > 0}>
            忙碌 {data.stats.busy}
          </StatusPill>
          {data.stats.interrupted > 0 && (
            <StatusPill tone="crimson" size="xs" mono dot>
              已中断 {data.stats.interrupted}
            </StatusPill>
          )}
          <StatusPill tone="indigo" size="xs" mono>
            Slack 同事 {data.stats.slack_humans + data.stats.slack_agents}
          </StatusPill>
        </div>

        {/* Semantic Edge Legend */}
        <div className="hidden items-center gap-3 text-[11px] text-muted-foreground md:flex">
          <span className="inline-flex items-center gap-1.5">
            <span className="h-[2px] w-4 rounded-full bg-primary" aria-hidden="true" />
            <span>上下级汇报</span>
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-0 w-4 border-t-[1.5px] border-dashed border-indigo"
              aria-hidden="true"
            />
            <span>平级 / Slack 协作</span>
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-3 w-4 rounded-[3px] border border-dashed border-amber bg-amber-soft/45"
              aria-hidden="true"
            />
            <span>游离待收编区</span>
          </span>
        </div>
      </div>

      {/* Full-bleed Interactive React Flow Canvas */}
      <div
        data-slot="team-topology-canvas-frame"
        className="moss-team-flow relative min-h-[440px] flex-1 overflow-hidden rounded-[var(--r-panel)] border border-border bg-surface-stage shadow-[var(--shadow-card)]"
      >
        <div
          className={[
            'h-full w-full transition-opacity duration-150',
            viewportReady ? 'opacity-100' : 'opacity-0',
          ].join(' ')}
        >
          <ReactFlow
            nodes={nodes}
            edges={edges}
            nodeTypes={TOPOLOGY_NODE_TYPES}
            onNodesChange={onNodesChange}
            onEdgesChange={onEdgesChange}
            onNodeClick={(_event, node) => setSelectedNodeId(node.id)}
            onPaneClick={() => setSelectedNodeId(null)}
            nodesDraggable
            nodesConnectable={false}
            elementsSelectable
            minZoom={0.32}
            maxZoom={1.65}
            proOptions={{ hideAttribution: true }}
          >
            <Background variant={BackgroundVariant.Dots} gap={20} size={1.15} />
            <Controls showInteractive={false} position="bottom-left" />
            <MiniMap
              pannable
              zoomable
              position="bottom-right"
              nodeColor={miniMapNodeColor}
              nodeStrokeColor={miniMapNodeStrokeColor}
              nodeStrokeWidth={1.5}
              nodeBorderRadius={4}
              className="!h-[98px] !w-[158px]"
            />
          </ReactFlow>
        </div>
      </div>

      {/* Node Inspector Slide-in Drawer */}
      <NodeInspectorDrawer
        open={selectedNodeId !== null}
        nodeId={selectedNodeId}
        data={data}
        mutating={mutating}
        onClose={() => setSelectedNodeId(null)}
        onSelectNode={handleSelectNode}
        onEnroll={onEnroll}
        onEnrollSelected={onEnrollSelected}
        onUnenroll={onUnenroll}
        onUpdateMember={onUpdateMember}
        onAddLink={onAddLink}
        onRemoveLink={onRemoveLink}
        onSyncCharter={onSyncCharter}
      />
    </div>
  )
}

export function OrgTopologyCanvas(props: Readonly<OrgTopologyCanvasProps>) {
  return (
    <ReactFlowProvider>
      <OrgTopologyCanvasInner {...props} />
    </ReactFlowProvider>
  )
}
