import '@xyflow/react/dist/style.css'
import '../../styles/react-flow-theme.css'

import {
  RiCloseLine,
  RiFocus3Line,
  RiLayoutGridLine,
  RiPlayCircleLine,
  RiSearchLine,
  RiUserAddLine,
} from '@remixicon/react'
import {
  Background,
  BackgroundVariant,
  Controls,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useEdgesState,
  useNodesState,
  useReactFlow,
  type Edge,
  type Node,
} from '@xyflow/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  AdaptiveTabSwitch,
  MossTooltip,
  StatusPill,
  useComposedInput,
  type AdaptiveTabItem,
} from '../../components/larry-ui'
import type { TeamTopologyResponse } from '../../lib/types'
import { NodeInspectorDrawer } from './NodeInspectorDrawer'
import {
  buildTopologyGraph,
  type TopologyNode,
  type TopologyScope,
} from './topologyLayout'
import { TOPOLOGY_NODE_TYPES } from './TopologyNodes'

export interface OrgTopologyCanvasProps {
  data: TeamTopologyResponse
  mutating: boolean
  enrollingSlotIds: ReadonlySet<string>
  onEnroll: (slotId: string) => Promise<void>
  onEnrollAllUnmanaged: () => Promise<void>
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
}

const SCOPE_ITEMS: readonly AdaptiveTabItem<TopologyScope>[] = [
  { value: 'all', label: '全部拓扑' },
  { value: 'local', label: '仅本机编队' },
  { value: 'slack', label: '含 Slack 协作网' },
]

function miniMapNodeColor(node: Node): string {
  switch (node.type) {
    case 'owner':
      return '#ff5000'
    case 'moss':
      return '#1b7713'
    case 'orphanPool':
      return '#d46b08'
    case 'slackChannel':
    case 'slackColleague':
      return '#3b5bdb'
    case 'session': {
      const data = node.data as { session?: { enrolled?: boolean; status?: string; busy?: boolean } }
      if (!data.session?.enrolled) return '#d46b08'
      if (data.session?.status === 'interrupted') return '#cf2920'
      if (data.session?.busy) return '#ff5000'
      return '#1b7713'
    }
    default:
      return '#8c8c8c'
  }
}

function OrgTopologyCanvasInner({
  data,
  mutating,
  enrollingSlotIds,
  onEnroll,
  onEnrollAllUnmanaged,
  onUnenroll,
  onUpdateMember,
  onAddLink,
  onRemoveLink,
}: Readonly<OrgTopologyCanvasProps>) {
  const { fitView } = useReactFlow()
  const [scope, setScope] = useState<TopologyScope>('all')
  const [runningOnly, setRunningOnly] = useState(true)
  const [searchQuery, setSearchQuery] = useState('')
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null)
  const [layoutVersion, setLayoutVersion] = useState(0)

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
        runningOnly,
        searchQuery,
        enrollingSlotIds,
        onQuickEnroll: handleQuickEnroll,
      }),
    [data, scope, runningOnly, searchQuery, enrollingSlotIds, handleQuickEnroll],
  )

  const [nodes, setNodes, onNodesChange] = useNodesState<TopologyNode>(built.nodes)
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>(built.edges)

  const prevStructureKeyRef = useRef<string>('')
  const structureKey = useMemo(() => {
    const ids = built.nodes.map((n) => n.id).join('|')
    return `${scope}:${runningOnly}:${layoutVersion}:${ids}`
  }, [built.nodes, scope, runningOnly, layoutVersion])

  useEffect(() => {
    setNodes(built.nodes)
    setEdges(built.edges)
  }, [built.nodes, built.edges, setNodes, setEdges])

  // Auto-fit when graph structure / scope / manual relayout changes
  useEffect(() => {
    if (prevStructureKeyRef.current === structureKey) return
    prevStructureKeyRef.current = structureKey
    const raf = window.requestAnimationFrame(() => {
      void fitView({ padding: 0.16, duration: 280, maxZoom: 1.1 })
    })
    return () => window.cancelAnimationFrame(raf)
  }, [structureKey, fitView])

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
    setLayoutVersion((v) => v + 1)
  }, [])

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
      {/* Top Canvas Toolbar */}
      <div
        data-slot="team-topology-toolbar"
        className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card px-3 py-2 shadow-[var(--shadow-card)]"
      >
        <div className="flex flex-wrap items-center gap-2">
          <AdaptiveTabSwitch
            size="sm"
            variant="segmented"
            collapseStrategy="never"
            label="拓扑范围切换"
            items={SCOPE_ITEMS}
            value={scope}
            onChange={setScope}
            className="w-fit"
          />

          <button
            type="button"
            aria-pressed={runningOnly}
            onClick={() => setRunningOnly((v) => !v)}
            className={[
              'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium transition-colors',
              runningOnly
                ? 'border-moss-border bg-moss-soft text-moss-ink'
                : 'border-border bg-surface-stage text-muted-foreground hover:border-primary-border hover:text-foreground',
            ].join(' ')}
          >
            <RiPlayCircleLine className="size-3.5" aria-hidden="true" />
            <span>仅运行中</span>
          </button>

          <div className="relative flex items-center">
            <RiSearchLine
              className="pointer-events-none absolute left-2.5 size-3.5 text-subtle"
              aria-hidden="true"
            />
            <input
              type="search"
              aria-label="搜索拓扑节点"
              placeholder="定位会话、角色、群组…"
              {...searchInput.inputProps}
              className="h-8 w-44 rounded-[var(--r-control-sm)] border border-border bg-background pr-6 pl-7.5 text-xs text-foreground placeholder:text-subtle transition-colors focus-visible:border-primary focus-visible:outline-none lg:w-52 [&::-webkit-search-cancel-button]:hidden"
            />
            {searchInput.draft && (
              <button
                type="button"
                aria-label="清空节点搜索"
                onClick={() => searchInput.clear()}
                className="absolute right-1 inline-flex size-5 cursor-pointer items-center justify-center rounded-full text-subtle transition-colors hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            )}
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {data.stats.unmanaged > 0 && (
            <button
              type="button"
              disabled={mutating}
              onClick={() => void onEnrollAllUnmanaged()}
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary-border bg-primary-soft px-2.5 text-xs font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
            >
              <RiUserAddLine className="size-3.5" aria-hidden="true" />
              <span>一键收编全部游离 ({data.stats.unmanaged})</span>
            </button>
          )}

          <MossTooltip content="按 Dagre 层级树重新自动排版">
            <button
              type="button"
              onClick={handleRelayout}
              className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiLayoutGridLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
              <span>整理布局</span>
            </button>
          </MossTooltip>

          <MossTooltip content="缩放并居中以完整显示所有节点">
            <button
              type="button"
              onClick={handleFitView}
              className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiFocus3Line className="size-3.5 text-muted-foreground" aria-hidden="true" />
              <span>适应画布</span>
            </button>
          </MossTooltip>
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
              className="h-0 w-4 border-t-[1.5px] border-dotted border-amber"
              aria-hidden="true"
            />
            <span>游离待收编</span>
          </span>
        </div>
      </div>

      {/* Full-bleed Interactive React Flow Canvas */}
      <div
        data-slot="team-topology-canvas-frame"
        className="moss-team-flow relative min-h-[440px] flex-1 overflow-hidden rounded-[var(--r-panel)] border border-border bg-surface-stage shadow-[var(--shadow-card)]"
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
          fitView
          fitViewOptions={{ padding: 0.16, maxZoom: 1.1 }}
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
            nodeStrokeWidth={2}
            className="!h-[108px] !w-[168px]"
          />
        </ReactFlow>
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
        onUnenroll={onUnenroll}
        onUpdateMember={onUpdateMember}
        onAddLink={onAddLink}
        onRemoveLink={onRemoveLink}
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
