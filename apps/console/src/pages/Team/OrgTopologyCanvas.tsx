import '@xyflow/react/dist/style.css'
import '../../styles/react-flow-theme.css'

import {
  RiCloseLine,
  RiFocus3Line,
  RiFolder3Line,
  RiGroupLine,
  RiHashtag,
  RiLayoutGridLine,
  RiPulseLine,
  RiQuestionLine,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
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
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import { notify } from '../../lib/notify'
import {
  AdaptiveTabSwitch,
  FacetedFilter,
  MossTooltip,
  StatusPill,
  type AdaptiveTabItem,
  type FacetedFilterOption,
} from '../../components/larry-ui'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../../larry-ui/hooks/use-focus-recovery'
import type { TeamTopologyResponse } from '../../lib/types'
import { isBoolean, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { NodeInspectorDrawer } from './NodeInspectorDrawer'
import {
  buildTopologyGraph,
  isSessionRecentlyActive,
  normalizeSquadKey,
  reconcileEdgesIncremental,
  reconcileNodesIncremental,
  settleTopologyAfterDrag,
  type TopologyNode,
  type TopologyScope,
} from './topologyLayout'
import { TOPOLOGY_NODE_TYPES } from './TopologyNodes'

export interface OrgTopologyCanvasProps {
  data: TeamTopologyResponse
  mutating: boolean
  readOnly?: boolean
  slackEnabled?: boolean
  enrollingSlotIds: ReadonlySet<string>
  onEnroll: (slotId: string) => Promise<void>
  onEnrollSelected: (slotIds: string[]) => Promise<boolean>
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
  }) => Promise<boolean>
  onRemoveLink: (fromSlotId: string, toSlotId: string) => Promise<void>
  onSyncCharter: (slotId: string) => Promise<void>
  onToggleStopMute?: (slotId: string, muted: boolean) => Promise<void>
}

const SCOPE_ITEMS: readonly AdaptiveTabItem<TopologyScope>[] = [
  { value: 'all', label: '全部' },
  { value: 'local', label: '本机编队' },
  { value: 'slack', label: 'Slack 协作' },
]

const TOPOLOGY_FIT_PADDING = {
  top: '44px',
  right: '60px',
  bottom: '120px',
  left: '60px',
} as const

const TOPOLOGY_FIT_OPTIONS = {
  padding: TOPOLOGY_FIT_PADDING,
  maxZoom: 1.06,
} as const

const isTopologyScope = isOneOf<TopologyScope>(['all', 'local', 'slack'])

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
    case 'subTeamGroup':
      return 'color-mix(in oklab, var(--muted-foreground) 8%, transparent)'
    case 'orphanPool':
      return 'color-mix(in oklab, var(--amber) 12%, var(--card))'
    case 'slackGroup': {
      const data = node.data as { variant?: string }
      if (data.variant === 'humans') return 'color-mix(in oklab, var(--moss) 12%, var(--card))'
      if (data.variant === 'agents') return 'color-mix(in oklab, var(--squad-violet-accent) 12%, var(--card))'
      return 'color-mix(in oklab, var(--indigo) 12%, var(--card))'
    }
    case 'slackChannel':
    case 'slackColleague':
      return 'color-mix(in oklab, var(--indigo) 38%, var(--card))'
    case 'session': {
      const data = node.data as {
        session?: { enrolled?: boolean; status?: string; busy?: boolean; attention?: string | null }
      }
      if (!data.session?.enrolled) return 'color-mix(in oklab, var(--amber) 45%, var(--card))'
      if (data.session?.status === 'interrupted') return 'color-mix(in oklab, var(--crimson) 48%, var(--card))'
      if (data.session?.status === 'running' && data.session?.attention) {
        return 'color-mix(in oklab, var(--amber) 65%, var(--card))'
      }
      if (data.session?.status === 'running' && data.session?.busy) {
        return 'color-mix(in oklab, var(--primary) 68%, var(--card))'
      }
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
    case 'slackGroup': {
      const data = node.data as { variant?: string }
      if (data.variant === 'humans') return 'var(--moss-border)'
      if (data.variant === 'agents') return 'var(--squad-violet-border)'
      return 'var(--indigo-border)'
    }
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

function OrgTopologyCanvasInner({
  data,
  mutating,
  readOnly = false,
  slackEnabled = true,
  enrollingSlotIds,
  onEnroll,
  onEnrollSelected,
  onUnenroll,
  onUpdateMember,
  onAddLink,
  onRemoveLink,
  onSyncCharter,
  onToggleStopMute,
}: Readonly<OrgTopologyCanvasProps>) {
  const { fitView } = useReactFlow()
  const nodesInitialized = useNodesInitialized()
  const [scope, setScope] = usePersistedState<TopologyScope>('team.topology.scope', 'all', {
    validate: isTopologyScope,
  })
  const [activeOnly, setActiveOnly] = usePersistedState<boolean>('team.topology.activeOnly', true, {
    validate: isBoolean,
  })
  const [showSlackTopics, setShowSlackTopics] = usePersistedState<boolean>(
    'team.topology.showSlackTopics',
    true,
    { validate: isBoolean },
  )
  const [showColleagues, setShowColleagues] = usePersistedState<boolean>(
    'team.topology.showColleagues',
    false,
    { validate: isBoolean },
  )
  const [squadFilter, setSquadFilter] = usePersistedState<string>(
    'team.topology.squadFilter',
    'all',
    { validate: (v): v is string => typeof v === 'string' && v.length > 0 },
  )
  const [searchQuery, setSearchQuery] = useState('')
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null)
  const [pendingFocusNodeId, setPendingFocusNodeId] = useState<string | null>(null)
  const [layoutVersion, setLayoutVersion] = useState(0)
  const [viewportReady, setViewportReady] = useState(false)

  const handleQuickEnroll = useCallback(
    (slotId: string) => {
      void onEnroll(slotId)
    },
    [onEnroll],
  )

  const squadOptions: readonly FacetedFilterOption<string>[] = useMemo(() => {
    const defaultLabel = `${data.moss_kube.name || 'moss-kube'} 直属`
    const counts = new Map<string, { label: string; count: number }>()
    for (const s of data.nodes) {
      if (!s.enrolled) continue
      const label = s.team_group?.trim() || defaultLabel
      const key = normalizeSquadKey(label)
      const prev = counts.get(key)
      if (prev) prev.count += 1
      else counts.set(key, { label, count: 1 })
    }
    const sorted = [...counts.entries()].sort((a, b) => {
      if (b[1].count !== a[1].count) return b[1].count - a[1].count
      return a[0].localeCompare(b[0])
    })
    return [
      { value: 'all', label: '全部编队', count: data.stats.managed },
      ...sorted.map(([key, info]) => ({
        value: key,
        label: info.count >= 2 ? `${info.label} 编队` : info.label,
        count: info.count,
      })),
    ]
  }, [data.nodes, data.moss_kube.name, data.stats.managed])

  const effectiveSquadFilter = useMemo(
    () => (squadOptions.some((o) => o.value === squadFilter) ? squadFilter : 'all'),
    [squadOptions, squadFilter],
  )

  const selectedSquads = useMemo(
    () => (effectiveSquadFilter === 'all' ? undefined : [effectiveSquadFilter]),
    [effectiveSquadFilter],
  )

  const effectiveScope: TopologyScope = slackEnabled ? scope : 'local'
  const effectiveShowSlackTopics = slackEnabled ? showSlackTopics : false
  const effectiveShowColleagues = slackEnabled ? showColleagues : false

  const built = useMemo(
    () =>
      buildTopologyGraph({
        data,
        scope: effectiveScope,
        activeOnly,
        showSlackTopics: effectiveShowSlackTopics,
        showColleagues: effectiveShowColleagues,
        selectedSquads,
        searchQuery,
        enrollingSlotIds,
        onQuickEnroll: handleQuickEnroll,
        readOnly,
      }),
    [
      data,
      effectiveScope,
      activeOnly,
      effectiveShowSlackTopics,
      effectiveShowColleagues,
      selectedSquads,
      searchQuery,
      enrollingSlotIds,
      handleQuickEnroll,
      readOnly,
    ],
  )

  const followedColleagueCount = useMemo(
    () => data.slack_colleagues.filter((c) => !c.is_owner && Boolean(c.followed)).length,
    [data.slack_colleagues],
  )

  const hasNonDefaultFilters =
    scope !== 'all' ||
    !activeOnly ||
    !showSlackTopics ||
    showColleagues ||
    effectiveSquadFilter !== 'all' ||
    searchQuery.trim() !== ''

  const handleResetTopologyFilters = useCallback(() => {
    setScope('all')
    setActiveOnly(true)
    setShowSlackTopics(true)
    setShowColleagues(false)
    setSquadFilter('all')
    setSearchQuery('')
  }, [setScope, setActiveOnly, setShowSlackTopics, setShowColleagues, setSquadFilter])

  const handleToggleSlackTopics = useCallback(() => {
    if (scope === 'local') {
      setScope('all')
      setShowSlackTopics(true)
      return
    }
    setShowSlackTopics((v) => !v)
  }, [scope, setScope, setShowSlackTopics])

  const handleToggleColleagues = useCallback(() => {
    if (scope === 'local') {
      setScope('all')
      setShowColleagues(true)
      return
    }
    setShowColleagues((v) => !v)
  }, [scope, setScope, setShowColleagues])

  const visibleSessionCount = useMemo(
    () => built.nodes.filter((n) => n.type === 'session').length,
    [built.nodes],
  )
  const activeFilterHidAll =
    activeOnly && scope !== 'slack' && data.nodes.length > 0 && visibleSessionCount === 0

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
  // Mark didInitialFitRef inside the rAF callback so StrictMode / early cleanup never swallows the fit.
  const didInitialFitRef = useRef(false)
  useEffect(() => {
    if (didInitialFitRef.current) return
    if (!nodesInitialized && nodes.length > 0) return
    let innerRaf: number | null = null
    const outerRaf = window.requestAnimationFrame(() => {
      didInitialFitRef.current = true
      void fitView({ ...TOPOLOGY_FIT_OPTIONS, duration: 0 })
      innerRaf = window.requestAnimationFrame(() => {
        setViewportReady(true)
      })
    })
    return () => {
      window.cancelAnimationFrame(outerRaf)
      if (innerRaf !== null) window.cancelAnimationFrame(innerRaf)
    }
  }, [nodesInitialized, nodes.length, fitView])

  // Fallback reveal guard in case canvas mounts with 0 measurable nodes
  useEffect(() => {
    if (viewportReady) return
    const timer = window.setTimeout(() => setViewportReady(true), 260)
    return () => window.clearTimeout(timer)
  }, [viewportReady])

  // Smooth fit ONLY when the user explicitly toggles scope / activeOnly / Slack layer filter (NOT on SSE/auto-refresh!)
  // Wait for React Flow nodesInitialized + next frame so newly un-hidden sessions/groups are measured first.
  const filterKey = `${scope}:${activeOnly}:${showSlackTopics}:${showColleagues}:${effectiveSquadFilter}`
  const prevFilterKeyRef = useRef(filterKey)
  const pendingFilterFitRef = useRef(false)
  useEffect(() => {
    if (prevFilterKeyRef.current !== filterKey) {
      prevFilterKeyRef.current = filterKey
      // Yield full-graph refit when Spotlight/drawer already requested focusing a specific node.
      if (viewportReady && pendingFocusNodeId === null) {
        pendingFilterFitRef.current = true
      }
    }
    if (!pendingFilterFitRef.current || !viewportReady || pendingFocusNodeId !== null) return
    if (!nodesInitialized && nodes.length > 0) return
    let innerRaf: number | null = null
    const outerRaf = window.requestAnimationFrame(() => {
      innerRaf = window.requestAnimationFrame(() => {
        pendingFilterFitRef.current = false
        void fitView({ ...TOPOLOGY_FIT_OPTIONS, duration: 220 })
      })
    })
    return () => {
      window.cancelAnimationFrame(outerRaf)
      if (innerRaf !== null) window.cancelAnimationFrame(innerRaf)
    }
  }, [filterKey, viewportReady, nodesInitialized, nodes.length, pendingFocusNodeId, fitView])

  // Debounced auto-refit when browser window or sidebar resizes (never fires mid-resize).
  const canvasFrameRef = useRef<HTMLDivElement | null>(null)
  const lastCanvasSizeRef = useRef<{ w: number; h: number } | null>(null)
  useEffect(() => {
    const el = canvasFrameRef.current
    if (!viewportReady || !el || typeof ResizeObserver === 'undefined') return
    let timer: number | null = null
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect
      if (!rect) return
      const nextW = Math.round(rect.width)
      const nextH = Math.round(rect.height)
      if (nextW < 100 || nextH < 100) return
      const prev = lastCanvasSizeRef.current
      if (!prev) {
        lastCanvasSizeRef.current = { w: nextW, h: nextH }
        return
      }
      if (Math.abs(nextW - prev.w) < 16 && Math.abs(nextH - prev.h) < 16) return
      if (timer !== null) window.clearTimeout(timer)
      timer = window.setTimeout(() => {
        timer = null
        lastCanvasSizeRef.current = { w: nextW, h: nextH }
        void fitView({ ...TOPOLOGY_FIT_OPTIONS, duration: 260 })
      }, 320)
    })
    ro.observe(el)
    return () => {
      ro.disconnect()
      if (timer !== null) window.clearTimeout(timer)
    }
  }, [viewportReady, fitView])

  // Focus a node selected from Spotlight or the inspector once layout & React Flow measurement settle.
  useEffect(() => {
    if (!pendingFocusNodeId || !viewportReady) return
    const nodePresent = nodes.some((n) => n.id === pendingFocusNodeId)
    if (!nodePresent || !nodesInitialized) {
      // Guard against stale requests if the node never mounts after filter changes.
      const fallbackTimer = window.setTimeout(() => {
        setPendingFocusNodeId((curr) => (curr === pendingFocusNodeId ? null : curr))
      }, 650)
      return () => window.clearTimeout(fallbackTimer)
    }
    let innerRaf: number | null = null
    const outerRaf = window.requestAnimationFrame(() => {
      innerRaf = window.requestAnimationFrame(() => {
        pendingFilterFitRef.current = false
        try {
          void fitView({
            nodes: [{ id: pendingFocusNodeId }],
            padding: 0.65,
            duration: 320,
            maxZoom: 1.12,
          })
        } catch {
          // Ignore transient React Flow viewport errors during teardown.
        }
        setPendingFocusNodeId((curr) => (curr === pendingFocusNodeId ? null : curr))
      })
    })
    return () => {
      window.cancelAnimationFrame(outerRaf)
      if (innerRaf !== null) window.cancelAnimationFrame(innerRaf)
    }
  }, [pendingFocusNodeId, nodes, nodesInitialized, viewportReady, fitView])

  // Center on first search match when query changes and the node is measured in React Flow.
  const firstMatchId = built.matchedNodeIds[0] ?? null
  useEffect(() => {
    if (!firstMatchId || !searchQuery.trim() || !viewportReady || !nodesInitialized) return
    if (pendingFocusNodeId !== null) return
    if (!nodes.some((n) => n.id === firstMatchId)) return
    const raf = window.requestAnimationFrame(() => {
      try {
        void fitView({
          nodes: [{ id: firstMatchId }],
          padding: 0.6,
          duration: 320,
          maxZoom: 1.12,
        })
      } catch {
        // Ignore transient React Flow viewport errors during teardown.
      }
    })
    return () => window.cancelAnimationFrame(raf)
  }, [firstMatchId, searchQuery, viewportReady, nodesInitialized, nodes, pendingFocusNodeId, fitView])

  const handleRelayout = useCallback(() => {
    setNodes(built.nodes.map((n) => ({ ...n, position: { ...n.position } })))
    setEdges(built.edges)
    setLayoutVersion((v) => v + 1)
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(() => {
        void fitView({ ...TOPOLOGY_FIT_OPTIONS, duration: 280 })
      })
    })
    notify.success('已重新整理拓扑布局')
  }, [built.nodes, built.edges, setNodes, setEdges, fitView])

  const handleFitView = useCallback(() => {
    void fitView({ ...TOPOLOGY_FIT_OPTIONS, duration: 280 })
  }, [fitView])

  const handleSelectNode = useCallback((nextId: string) => {
    pendingFilterFitRef.current = false
    setSelectedNodeId(nextId)
    setPendingFocusNodeId(nextId)
  }, [])

  const topologySearchItems = useMemo<PageSearchItem[]>(() => {
    const items: PageSearchItem[] = []
    for (const s of data.nodes) {
      items.push({
        id: `topo-session:${s.slot_id}`,
        title: s.name || s.slot_id,
        subtitle: [s.org_role, s.team_group, s.agent].filter(Boolean).join(' · ') || s.slot_id,
        group: 'sessions',
        badge: s.busy ? '忙碌' : s.status === 'running' ? '待命' : '离线',
        keywords: [s.name, s.slot_id, s.org_role ?? '', s.team_group ?? '', s.agent ?? ''].filter(
          Boolean,
        ),
        icon: <RiPulseLine className="size-4" aria-hidden="true" />,
        onSelect: () => {
          if (scope === 'slack') setScope('all')
          if (activeOnly && !isSessionRecentlyActive(s)) setActiveOnly(false)
          if (effectiveSquadFilter !== 'all') setSquadFilter('all')
          handleSelectNode(`session:${s.slot_id}`)
        },
      })
    }
    for (const opt of squadOptions) {
      if (opt.value === 'all') continue
      items.push({
        id: `topo-squad:${opt.value}`,
        title: opt.label,
        subtitle: `筛选并聚焦此工作空间编队（${opt.count ?? 0} 个会话）`,
        group: 'squads',
        badge: `${opt.count ?? 0} 人`,
        keywords: [opt.label, opt.value],
        icon: <RiFolder3Line className="size-4" aria-hidden="true" />,
        onSelect: () => {
          if (scope === 'slack') setScope('all')
          setSquadFilter(opt.value)
        },
      })
    }
    for (const ch of data.slack_channels) {
      items.push({
        id: `topo-channel:${ch.channel_id}`,
        title: `#${ch.name}`,
        subtitle: ch.worker_active ? 'Slack 群组 · Worker 活跃' : 'Slack 群组协作节点',
        group: 'channels',
        badge: '群组',
        keywords: [ch.name, ch.channel_id].filter(Boolean),
        icon: <RiHashtag className="size-4" aria-hidden="true" />,
        onSelect: () => {
          if (scope === 'local') setScope('all')
          if (!showSlackTopics) setShowSlackTopics(true)
          handleSelectNode(`channel:${ch.channel_id}`)
        },
      })
    }
    return items
  }, [
    data.nodes,
    data.slack_channels,
    squadOptions,
    scope,
    activeOnly,
    effectiveSquadFilter,
    showSlackTopics,
    setScope,
    setActiveOnly,
    setSquadFilter,
    setShowSlackTopics,
    handleSelectNode,
  ])

  usePageSearch({
    placeholder: '定位会话、编队、群组…',
    query: searchQuery,
    onQueryChange: setSearchQuery,
    items: topologySearchItems,
    groupLabels: {
      sessions: '会话节点',
      squads: '工作空间编队',
      channels: 'Slack 群组',
    },
  })

  return (
    <div
      data-slot="team-topology-stage"
      className="flex min-h-0 flex-1 flex-col gap-2.5"
    >
      {/* Single Consolidated Compact Control Strip (Scope + Filters + Essential Summary + Legend Popover + Canvas Actions) */}
      <div
        data-slot="team-topology-toolbar"
        className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card px-3 py-2 shadow-[var(--shadow-card)] xl:flex-nowrap"
      >
        <div className="flex min-w-0 flex-wrap items-center gap-2 xl:flex-nowrap">
          {slackEnabled && (
            <AdaptiveTabSwitch
              size="sm"
              variant="segmented"
              collapseStrategy="md"
              label="拓扑范围切换"
              items={SCOPE_ITEMS}
              value={scope}
              onChange={setScope}
              className="!w-fit shrink-0 max-w-full"
            />
          )}

          {readOnly && (
            <StatusPill tone="neutral" size="xs" dot>
              只读视图 · 本机会话
            </StatusPill>
          )}

          <MossTooltip content="仅展示最近 3 天内有消息交互，或正在忙碌/含后台与定时任务的活跃会话">
            <button
              type="button"
              aria-pressed={activeOnly}
              onClick={() => setActiveOnly((v) => !v)}
              className={[
                'inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border px-2.5 text-xs transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                activeOnly
                  ? 'border-moss bg-moss font-semibold text-primary-foreground shadow-2xs'
                  : 'border-border bg-card font-medium text-muted-foreground hover:border-moss-border hover:bg-moss-soft/50 hover:text-moss-ink',
              ].join(' ')}
            >
              <RiPulseLine className="size-3.5 shrink-0" aria-hidden="true" />
              <span>活跃中</span>
            </button>
          </MossTooltip>

          {/* Compact Icon-Only Layer & Squad Filters (Lit / Dim) */}
          <div className="flex shrink-0 items-center gap-1">
            {squadOptions.length > 1 && (
              <FacetedFilter
                compact="lit"
                align="start"
                label="项目编队筛选"
                value={effectiveSquadFilter}
                allValue="all"
                onChange={(next) => {
                  if (scope === 'slack' && next !== 'all') setScope('all')
                  setSquadFilter(next)
                }}
                options={squadOptions}
                icon={<RiFolder3Line className="size-3.5 shrink-0" aria-hidden="true" />}
              />
            )}

            {slackEnabled && (
              <>
                <MossTooltip
                  content={
                    showSlackTopics && scope !== 'local'
                      ? `隐藏 Slack 群组（共 ${data.slack_channels.length} 个）`
                      : `显示 Slack 群组（共 ${data.slack_channels.length} 个）`
                  }
                >
                  <button
                    type="button"
                    data-slot="topology-toggle-slack-topics"
                    aria-label="切换显示 Slack 群组"
                    aria-pressed={showSlackTopics && scope !== 'local'}
                    onClick={handleToggleSlackTopics}
                    className={[
                      'inline-flex size-8.5 shrink-0 cursor-pointer items-center justify-center rounded-lg border transition-[background-color,border-color,color,opacity,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                      showSlackTopics && scope !== 'local'
                        ? 'border-indigo bg-indigo text-primary-foreground shadow-2xs'
                        : 'border-border bg-card text-muted-foreground opacity-70 delay-0 hover:border-indigo-border hover:bg-indigo-soft/60 hover:text-indigo-ink hover:opacity-100 hover:delay-[90ms]',
                    ].join(' ')}
                  >
                    <RiHashtag className="size-3.5" aria-hidden="true" />
                  </button>
                </MossTooltip>

                <MossTooltip
                  content={
                    showColleagues && scope !== 'local'
                      ? `隐藏关注同事（已关注 ${followedColleagueCount} 人）`
                      : `显示关注同事（已关注 ${followedColleagueCount} 人，可在通讯录中关注）`
                  }
                >
                  <button
                    type="button"
                    data-slot="topology-toggle-colleagues"
                    aria-label="切换显示关注同事"
                    aria-pressed={showColleagues && scope !== 'local'}
                    onClick={handleToggleColleagues}
                    className={[
                      'inline-flex size-8.5 shrink-0 cursor-pointer items-center justify-center rounded-lg border transition-[background-color,border-color,color,opacity,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                      showColleagues && scope !== 'local'
                        ? 'border-moss bg-moss text-primary-foreground shadow-2xs'
                        : 'border-border bg-card text-muted-foreground opacity-70 delay-0 hover:border-moss-border hover:bg-moss-soft/60 hover:text-moss-ink hover:opacity-100 hover:delay-[90ms]',
                    ].join(' ')}
                  >
                    <RiGroupLine className="size-3.5" aria-hidden="true" />
                  </button>
                </MossTooltip>
              </>
            )}

            {hasNonDefaultFilters && (
              <MossTooltip content="重置筛选">
                <button
                  type="button"
                  data-slot="topology-reset-filters"
                  aria-label="重置筛选"
                  onClick={handleResetTopologyFilters}
                  className="inline-flex size-8.5 shrink-0 cursor-pointer items-center justify-center rounded-lg border border-border bg-surface-stage text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiCloseLine className="size-3.5" aria-hidden="true" />
                </button>
              </MossTooltip>
            )}
          </div>

          {/* Calm Inline Essential Summary Cues (only non-zero / key states) */}
          <span aria-hidden="true" className="hidden h-4 w-px bg-border lg:inline-block" />
          <div
            data-slot="team-topology-summary"
            className="hidden shrink-0 items-center gap-1.5 whitespace-nowrap text-xs text-muted-foreground lg:flex"
          >
            {readOnly ? (
              <span className="font-mono tabular-nums">
                本机 <strong className="font-semibold text-foreground">{data.stats.total}</strong> 会话 · 开启主人模式后可编排编队
              </span>
            ) : (
              <>
                <span className="font-mono tabular-nums">
                  已入编 <strong className="font-semibold text-foreground">{data.stats.managed}</strong>
                </span>
                {data.stats.unmanaged > 0 && (
                  <>
                    <span aria-hidden="true" className="text-border-control">
                      ·
                    </span>
                    <MossTooltip content="点击打开游离会话收编清单">
                      <button
                        type="button"
                        onClick={() => handleSelectNode('orphan-pool')}
                        className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-full border border-amber-border/80 bg-amber-soft/75 px-2.5 font-mono text-xs font-semibold text-amber-ink tabular-nums transition-[background-color,border-color,transform] duration-150 hover:border-amber hover:bg-amber-soft enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                      >
                        <span>游离 {data.stats.unmanaged}</span>
                      </button>
                    </MossTooltip>
                  </>
                )}
              </>
            )}
            {data.stats.busy > 0 && (
              <>
                <span aria-hidden="true" className="text-border-control">
                  ·
                </span>
                <StatusPill tone="primary" size="xs" mono dot pulse>
                  忙碌 {data.stats.busy}
                </StatusPill>
              </>
            )}
            {data.stats.interrupted > 0 && (
              <>
                <span aria-hidden="true" className="text-border-control">
                  ·
                </span>
                <StatusPill tone="crimson" size="xs" mono dot>
                  已中断 {data.stats.interrupted}
                </StatusPill>
              </>
            )}
          </div>
        </div>

        <div className="flex shrink-0 items-center justify-end gap-1.5">
          {/* Collapsible Legend Popover */}
          <PopoverPrimitive.Root>
            <PopoverPrimitive.Trigger asChild>
              <MossTooltip content="图例说明">
                <button
                  type="button"
                  data-slot="topology-legend-trigger"
                  aria-label="拓扑图例说明"
                  className="inline-flex size-8.5 shrink-0 cursor-pointer items-center justify-center rounded-lg border border-border bg-surface-stage text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiQuestionLine className="size-4" aria-hidden="true" />
                </button>
              </MossTooltip>
            </PopoverPrimitive.Trigger>
            <PopoverPrimitive.Portal>
              <PopoverPrimitive.Content
                {...NON_INPUT_POPOVER_FOCUS_PROPS}
                side="bottom"
                align="end"
                sideOffset={6}
                collisionPadding={12}
                data-slot="topology-legend-popover"
                className="console-popover-surface z-50 w-60 space-y-2.5 rounded-[var(--r-popover)] border border-border bg-popover p-3 text-xs text-popover-foreground shadow-[var(--shadow-md)] outline-none"
              >
                <div className="font-semibold text-foreground">连线与区域图例</div>
                <div className="space-y-2 text-muted-foreground">
                  <div className="flex items-center gap-2">
                    <span className="h-[2px] w-4 shrink-0 rounded-full bg-primary" aria-hidden="true" />
                    <span>上下级汇报</span>
                  </div>
                  <div className="flex items-center gap-2">
                    <span
                      className="h-0 w-4 shrink-0 border-t-[1.5px] border-dashed border-indigo"
                      aria-hidden="true"
                    />
                    <span>平级 / Slack 协作</span>
                  </div>
                  <div className="flex items-center gap-2">
                    <span
                      className="h-3 w-4 shrink-0 rounded-[3px] border border-dashed border-amber bg-amber-soft/45"
                      aria-hidden="true"
                    />
                    <span>游离待收编区</span>
                  </div>
                </div>
              </PopoverPrimitive.Content>
            </PopoverPrimitive.Portal>
          </PopoverPrimitive.Root>

          <MossTooltip content="重置手动拖拽位置并按层级树重新自动排版">
            <button
              type="button"
              aria-label="整理布局"
              onClick={handleRelayout}
              className="inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-lg border border-border bg-surface-stage px-2.5 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiLayoutGridLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>整理布局</span>
            </button>
          </MossTooltip>

          <MossTooltip content="缩放并居中以完整显示所有节点">
            <button
              type="button"
              aria-label="适应画布"
              onClick={handleFitView}
              className="inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-lg border border-border bg-surface-stage px-2.5 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiFocus3Line className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>适应画布</span>
            </button>
          </MossTooltip>
        </div>
      </div>

      {/* Full-bleed Interactive React Flow Canvas */}
      <div
        ref={canvasFrameRef}
        data-slot="team-topology-canvas-frame"
        className="moss-team-flow relative min-h-[260px] flex-1 overflow-hidden rounded-[var(--r-panel)] border border-border bg-surface-stage shadow-[var(--shadow-card)]"
      >
        {activeFilterHidAll && (
          <div
            data-slot="team-topology-empty-active-banner"
            className="pointer-events-auto absolute top-3 left-1/2 z-20 flex max-w-[calc(100%-1.5rem)] -translate-x-1/2 flex-wrap items-center justify-center gap-2 rounded-full border border-border-control bg-card/95 px-3.5 py-1.5 text-xs text-muted-foreground shadow-[var(--shadow-md)] backdrop-blur-sm"
          >
            <span>
              当前已隐藏 <strong className="font-mono text-foreground">{data.nodes.length}</strong> 个历史非活跃会话
            </span>
            <button
              type="button"
              onClick={() => setActiveOnly(false)}
              className="inline-flex h-7 cursor-pointer items-center rounded-full border border-primary-border bg-primary-soft px-2.5 text-xs font-semibold text-primary-ink transition-[background-color,color,transform] duration-150 hover:bg-primary hover:text-primary-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              显示全部会话
            </button>
          </div>
        )}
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
            onNodeDragStop={(_event, node) => {
              setNodes((prev) => settleTopologyAfterDrag(prev, node.id))
            }}
            onNodeClick={(_event, node) => setSelectedNodeId(node.id)}
            onPaneClick={() => setSelectedNodeId(null)}
            nodesDraggable
            nodesConnectable={false}
            elementsSelectable
            fitViewOptions={TOPOLOGY_FIT_OPTIONS}
            minZoom={0.22}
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
        readOnly={readOnly}
        onClose={() => setSelectedNodeId(null)}
        onSelectNode={handleSelectNode}
        onEnroll={onEnroll}
        onEnrollSelected={onEnrollSelected}
        onUnenroll={onUnenroll}
        onUpdateMember={onUpdateMember}
        onAddLink={onAddLink}
        onRemoveLink={onRemoveLink}
        onSyncCharter={onSyncCharter}
        onToggleStopMute={onToggleStopMute}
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
