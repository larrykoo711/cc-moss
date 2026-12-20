import '@xyflow/react/dist/style.css'
import '../../styles/react-flow-theme.css'

import {
  RiAddCircleLine,
  RiAddLine,
  RiCheckLine,
  RiFileCopyLine,
  RiFocus3Line,
  RiInboxArchiveLine,
  RiLock2Line,
  RiMacbookLine,
  RiRefreshLine,
  RiServerLine,
  RiShieldCheckLine,
} from '@remixicon/react'
import {
  Background,
  BackgroundVariant,
  Controls,
  ReactFlow,
  ReactFlowProvider,
  useEdgesState,
  useNodesInitialized,
  useNodesState,
  useReactFlow,
} from '@xyflow/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  ConsoleErrorState,
  formatConsoleError,
  MossTooltip,
  StatusPill,
  useDashboardRefresh,
} from '../../components/larry-ui'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../../larry-ui/hooks/use-focus-recovery'
import { api } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { useMossEvents } from '../../lib/sse'
import type { MeshTopologyResponse } from '../../lib/types'
import {
  buildMeshTopologyGraph,
  computeMeshHudReadiness,
  MESH_LOCAL_NODE_ID,
  meshPeerNodeId,
  reconcileMeshEdgesIncremental,
  reconcileMeshNodesIncremental,
  resolvePeerLinkMeta,
  resolveZoneMeta,
  type MeshFlowEdge,
  type MeshFlowNode,
} from './meshLayout'
import { MeshNodeDrawer } from './MeshNodeDrawer'
import { MESH_EDGE_TYPES, MESH_NODE_TYPES } from './MeshNodes'

export interface MeshTopologyCanvasProps {
  headerCenter?: ReactNode
  refreshSeq?: number
}

// Module-level SWR cache eliminates tab-switch skeleton flicker.
let cachedMeshTopology: MeshTopologyResponse | null = null

const MESH_FIT_OPTIONS = {
  padding: {
    top: '76px',
    right: '56px',
    bottom: '64px',
    left: '56px',
  },
  maxZoom: 1.08,
} as const

const PAIR_GUIDE_STEPS = [
  {
    step: '1',
    label: '在常驻 Mac 上生成配对口令',
    command: 'cc-moss peer pair --host',
  },
  {
    step: '2',
    label: '在当前 Mac 上输入口令完成直连',
    command: 'cc-moss peer pair <目标地址> --zone home',
  },
] as const

function CopyCommandRow({
  step,
  label,
  command,
}: Readonly<{
  step: string
  label: string
  command: string
}>) {
  const [copied, setCopied] = useState(false)

  const handleCopy = useCallback(async () => {
    const ok = await copyWithToast(command, '终端命令')
    if (ok) {
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1600)
    }
  }, [command])

  return (
    <div className="space-y-1.5 py-2.5 first:pt-0 last:pb-0">
      <div className="flex items-center gap-2 text-xs font-medium text-foreground">
        <span className="inline-flex size-5 shrink-0 items-center justify-center rounded-full border border-primary-border bg-primary-soft font-mono text-xs font-semibold text-primary-ink tabular-nums">
          {step}
        </span>
        <span>{label}</span>
      </div>
      <div className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-1.5">
        <code className="min-w-0 flex-1 truncate font-mono text-xs text-foreground">{command}</code>
        <MossTooltip content={copied ? '已复制' : '复制命令'}>
          <button
            type="button"
            aria-label={`复制第 ${step} 步命令`}
            onClick={() => void handleCopy()}
            className="inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-card hover:text-foreground enabled:active:scale-[0.94] motion-reduce:transition-none motion-reduce:active:scale-100"
          >
            {copied ? (
              <RiCheckLine className="size-3.5 text-moss-ink" aria-hidden="true" />
            ) : (
              <RiFileCopyLine className="size-3.5" aria-hidden="true" />
            )}
          </button>
        </MossTooltip>
      </div>
    </div>
  )
}

function ZeroPeersOnboarding({
  data,
  refreshing,
  onRefresh,
}: Readonly<{
  data: MeshTopologyResponse
  refreshing: boolean
  onRefresh: () => void
}>) {
  const isRouter = data.role === 'router'

  return (
    <div
      data-slot="mesh-zero-peers-onboarding"
      className="larry-neural-grid relative flex min-h-0 flex-1 flex-col items-center justify-center overflow-auto rounded-[var(--r-panel)] border border-border bg-surface-stage px-6 py-10 shadow-[var(--shadow-card)]"
    >
      {/* Top-right refresh shortcut */}
      <div className="absolute top-3 right-3 z-10 flex items-center gap-1 rounded-[var(--r-control)] border border-border bg-card/90 p-1 shadow-[var(--shadow-sm)] backdrop-blur-md">
        <MossTooltip content="刷新连接状态">
          <button
            type="button"
            aria-label="刷新连接状态"
            disabled={refreshing}
            onClick={onRefresh}
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.95] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none motion-reduce:active:scale-100"
          >
            <RiRefreshLine
              className={[
                'size-4',
                refreshing && 'animate-spin motion-reduce:animate-none',
              ]
                .filter(Boolean)
                .join(' ')}
              aria-hidden="true"
            />
          </button>
        </MossTooltip>
      </div>

      <div className="flex w-full max-w-[560px] flex-col items-center gap-6">
        {/* Visual Pairing Bridge Preview */}
        <div className="flex w-full flex-col items-center justify-center gap-4 sm:flex-row sm:gap-0">
          {/* Local Node Preview */}
          <div className="flex w-[224px] shrink-0 items-center gap-3 rounded-[var(--r-panel)] border border-primary-border bg-card px-3.5 py-3 shadow-[var(--shadow-card)]">
            <div className="relative shrink-0">
              <span
                className={[
                  'inline-flex size-9 items-center justify-center rounded-xl border',
                  isRouter
                    ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                    : 'border-primary-border bg-primary-soft text-primary-ink',
                ].join(' ')}
              >
                {isRouter ? (
                  <RiServerLine className="size-4.5" aria-hidden="true" />
                ) : (
                  <RiMacbookLine className="size-4.5" aria-hidden="true" />
                )}
              </span>
              <span
                aria-hidden="true"
                className="dot-live absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full border-[1.5px] border-card bg-moss motion-reduce:animate-none"
              />
            </div>
            <div className="min-w-0 flex-1">
              <div className="truncate text-[13.5px] font-semibold text-foreground">
                {data.device_id}
              </div>
              <div className="mt-1 flex items-center gap-1.5">
                <StatusPill tone={isRouter ? 'indigo' : 'primary'} size="xs">
                  {isRouter ? '常驻中枢' : '便携主控'}
                </StatusPill>
              </div>
            </div>
          </div>

          {/* Animated Dashed Encrypted Bridge */}
          <div
            aria-hidden="true"
            className="relative flex h-10 w-10 shrink-0 items-center justify-center sm:h-10 sm:w-24"
          >
            <svg
              viewBox="0 0 96 24"
              className="hidden h-6 w-24 overflow-visible sm:block"
            >
              <line
                x1="4"
                y1="12"
                x2="92"
                y2="12"
                stroke="var(--border-control)"
                strokeWidth="1.75"
                strokeDasharray="5 5"
                className="mesh-edge-flow motion-reduce:animate-none"
              />
            </svg>
            <span className="absolute inline-flex size-7 items-center justify-center rounded-full border border-border bg-card text-muted-foreground shadow-[var(--shadow-sm)]">
              <RiLock2Line className="size-3.5" />
            </span>
          </div>

          {/* Ghost Peer Node */}
          <div className="flex w-[224px] shrink-0 items-center gap-3 rounded-[var(--r-panel)] border border-dashed border-border-control bg-card/65 px-3.5 py-3">
            <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-xl border border-dashed border-border-control bg-surface-stage text-muted-foreground">
              <RiAddLine className="size-4.5" aria-hidden="true" />
            </span>
            <div className="min-w-0 flex-1">
              <div className="truncate text-[13.5px] font-medium text-muted-foreground">
                另一台 Mac
              </div>
              <div className="mt-0.5 text-xs text-muted-foreground">等待加密配对</div>
            </div>
          </div>
        </div>

        {/* Single-line Human Headline */}
        <p className="m-0 text-center text-[14px] font-medium text-foreground">
          连接你的另一台 Mac，会话与看门狗就能跨机互通
        </p>

        {/* Compact 2-Step Copyable Guide */}
        <div className="w-full max-w-[440px] divide-y divide-border/75 rounded-[var(--r-panel)] border border-border bg-card px-4 py-3.5 shadow-[var(--shadow-card)]">
          {PAIR_GUIDE_STEPS.map((item) => (
            <CopyCommandRow
              key={item.step}
              step={item.step}
              label={item.label}
              command={item.command}
            />
          ))}
        </div>

        <div className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
          <RiShieldCheckLine className="size-3.5 shrink-0 text-moss-ink" aria-hidden="true" />
          <span>密钥由终端在本地协商并写入钥匙串，不经控制台暴露</span>
        </div>
      </div>
    </div>
  )
}

function MeshTopologyCanvasInner({
  data,
  refreshing,
  onRefresh,
  onRefreshTopology,
}: Readonly<{
  data: MeshTopologyResponse
  refreshing: boolean
  onRefresh: () => Promise<void> | void
  onRefreshTopology: () => Promise<void> | void
}>) {
  const { fitView } = useReactFlow()
  const nodesInitialized = useNodesInitialized()

  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null)
  const [pendingFocusNodeId, setPendingFocusNodeId] = useState<string | null>(null)
  const [viewportReady, setViewportReady] = useState(false)
  const [pairGuideOpen, setPairGuideOpen] = useState(false)

  const built = useMemo(() => buildMeshTopologyGraph(data), [data])

  const [nodes, setNodes, onNodesChange] = useNodesState<MeshFlowNode>(built.nodes)
  const [edges, setEdges, onEdgesChange] = useEdgesState<MeshFlowEdge>(built.edges)

  useEffect(() => {
    setNodes((prev) => reconcileMeshNodesIncremental(prev, built.nodes, false))
    setEdges((prev) => reconcileMeshEdgesIncremental(prev, built.edges))
  }, [built.nodes, built.edges, setNodes, setEdges])

  // Clear stale selection if a peer disappeared on reload
  useEffect(() => {
    if (!selectedNodeId) return
    if (selectedNodeId === MESH_LOCAL_NODE_ID) return
    if (selectedNodeId.startsWith('mesh-peer:')) {
      const peerName = selectedNodeId.slice('mesh-peer:'.length)
      if (!data.peers.some((p) => p.peer === peerName)) {
        setSelectedNodeId(null)
      }
    }
  }, [selectedNodeId, data.peers])

  // Zero-flash initial viewport fit
  const didInitialFitRef = useRef(false)
  useEffect(() => {
    if (didInitialFitRef.current) return
    if (!nodesInitialized && nodes.length > 0) return
    let innerRaf: number | null = null
    const outerRaf = window.requestAnimationFrame(() => {
      didInitialFitRef.current = true
      void fitView({ ...MESH_FIT_OPTIONS, duration: 0 })
      innerRaf = window.requestAnimationFrame(() => {
        setViewportReady(true)
      })
    })
    return () => {
      window.cancelAnimationFrame(outerRaf)
      if (innerRaf !== null) window.cancelAnimationFrame(innerRaf)
    }
  }, [nodesInitialized, nodes.length, fitView])

  useEffect(() => {
    if (viewportReady) return
    const timer = window.setTimeout(() => setViewportReady(true), 260)
    return () => window.clearTimeout(timer)
  }, [viewportReady])

  // Debounced auto-refit when window or sidebar resizes
  const canvasFrameRef = useRef<HTMLDivElement | null>(null)
  const lastSizeRef = useRef<{ w: number; h: number } | null>(null)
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
      const prev = lastSizeRef.current
      if (!prev) {
        lastSizeRef.current = { w: nextW, h: nextH }
        return
      }
      if (Math.abs(nextW - prev.w) < 16 && Math.abs(nextH - prev.h) < 16) return
      if (timer !== null) window.clearTimeout(timer)
      timer = window.setTimeout(() => {
        timer = null
        lastSizeRef.current = { w: nextW, h: nextH }
        void fitView({ ...MESH_FIT_OPTIONS, duration: 240 })
      }, 300)
    })
    ro.observe(el)
    return () => {
      ro.disconnect()
      if (timer !== null) window.clearTimeout(timer)
    }
  }, [viewportReady, fitView])

  // Focus node requested from Spotlight
  useEffect(() => {
    if (!pendingFocusNodeId || !viewportReady || !nodesInitialized) return
    if (!nodes.some((n) => n.id === pendingFocusNodeId)) return
    const raf = window.requestAnimationFrame(() => {
      try {
        void fitView({
          nodes: [{ id: pendingFocusNodeId }],
          padding: 0.75,
          duration: 280,
          maxZoom: 1.15,
        })
      } catch {
        // Ignore transient viewport errors during unmount
      }
      setPendingFocusNodeId((curr) => (curr === pendingFocusNodeId ? null : curr))
    })
    return () => window.cancelAnimationFrame(raf)
  }, [pendingFocusNodeId, nodes, nodesInitialized, viewportReady, fitView])

  const handleFitView = useCallback(() => {
    setNodes((prev) => reconcileMeshNodesIncremental(prev, built.nodes, true))
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(() => {
        void fitView({ ...MESH_FIT_OPTIONS, duration: 280 })
      })
    })
  }, [built.nodes, setNodes, fitView])

  const searchItems = useMemo<PageSearchItem[]>(() => {
    const items: PageSearchItem[] = [
      {
        id: 'mesh-local',
        title: data.device_id,
        subtitle: data.role === 'router' ? '本机 · 常驻中枢' : '本机 · 便携主控',
        group: 'mesh',
        badge: '本机',
        keywords: [data.device_id, data.role, 'local', '本机'],
        icon:
          data.role === 'router' ? (
            <RiServerLine className="size-4" aria-hidden="true" />
          ) : (
            <RiMacbookLine className="size-4" aria-hidden="true" />
          ),
        onSelect: () => {
          setSelectedNodeId(MESH_LOCAL_NODE_ID)
          setPendingFocusNodeId(MESH_LOCAL_NODE_ID)
        },
      },
    ]

    for (const peer of data.peers) {
      const linkMeta = resolvePeerLinkMeta(peer)
      const zoneMeta = resolveZoneMeta(peer.zone, 0, true)
      items.push({
        id: `mesh-peer:${peer.peer}`,
        title: peer.peer,
        subtitle: [peer.zone ? zoneMeta.displayName : null, linkMeta.channelLabel]
          .filter(Boolean)
          .join(' · '),
        group: 'mesh',
        badge: typeof peer.rtt_ms === 'number' ? `${peer.rtt_ms}ms` : linkMeta.shortLabel,
        keywords: [
          peer.peer,
          peer.zone ?? '',
          peer.role_hint,
          linkMeta.shortLabel,
          peer.telemetry?.moss_name ?? '',
        ].filter(Boolean),
        icon:
          peer.role_hint === 'router' ? (
            <RiServerLine className="size-4" aria-hidden="true" />
          ) : (
            <RiMacbookLine className="size-4" aria-hidden="true" />
          ),
        onSelect: () => {
          const targetId = meshPeerNodeId(peer.peer)
          setSelectedNodeId(targetId)
          setPendingFocusNodeId(targetId)
        },
      })
    }
    return items
  }, [data.device_id, data.role, data.peers])

  usePageSearch({
    placeholder: '定位互联设备或分区…',
    items: searchItems,
    groupLabels: { mesh: '互联设备' },
  })

  const showCrossZoneLock = !data.allow_cross_zone_relay && data.zones.length >= 2
  const hudReadiness = useMemo(() => computeMeshHudReadiness(data), [data])

  return (
    <div
      ref={canvasFrameRef}
      data-slot="mesh-topology-canvas"
      className="moss-team-flow relative flex min-h-[320px] flex-1 flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-surface-stage shadow-[var(--shadow-card)]"
    >
      {/* Floating Minimal Top-Left KPI Pill Bar */}
      <div
        data-slot="mesh-kpi-bar"
        className="pointer-events-auto absolute top-3 left-3 z-20 flex max-w-[calc(100%-9.5rem)] flex-wrap items-center gap-x-2.5 gap-y-1.5 rounded-full border border-border/90 bg-card/92 px-3.5 py-1.5 text-xs text-muted-foreground shadow-[var(--shadow-sm)] backdrop-blur-md"
      >
        {data.stats.zone_count > 0 && (
          <>
            <span className="font-mono tabular-nums">
              <strong className="font-semibold text-foreground">{data.stats.zone_count}</strong> 分区
            </span>
            <span aria-hidden="true" className="h-3.5 w-px bg-border" />
          </>
        )}

        <span
          data-slot="mesh-hud-readiness"
          className="inline-flex items-center gap-1.5 font-mono tabular-nums"
        >
          <span
            aria-hidden="true"
            className={[
              'size-2 shrink-0 rounded-full',
              hudReadiness.dotTone === 'moss'
                ? 'dot-live bg-moss motion-reduce:animate-none'
                : hudReadiness.dotTone === 'amber'
                  ? 'dot-live bg-amber motion-reduce:animate-none'
                  : 'bg-subtle',
            ].join(' ')}
          />
          {hudReadiness.standbyCount > 0 ? (
            <span>
              <strong className="font-semibold text-foreground">{hudReadiness.connectedCount}</strong>{' '}
              直连 ·{' '}
              <strong className="font-semibold text-foreground">{hudReadiness.standbyCount}</strong>{' '}
              热备
            </span>
          ) : (
            <span>
              <strong className="font-semibold text-foreground">{hudReadiness.connectedCount}</strong>/
              {hudReadiness.totalPeers} 在线
            </span>
          )}
        </span>

        {typeof data.stats.avg_rtt_ms === 'number' && (
          <>
            <span aria-hidden="true" className="h-3.5 w-px bg-border" />
            <span className="font-mono tabular-nums">
              均值 <strong className="font-semibold text-foreground">{data.stats.avg_rtt_ms}ms</strong>
            </span>
          </>
        )}

        {data.stats.outbox_total > 0 && (
          <>
            <span aria-hidden="true" className="h-3.5 w-px bg-border" />
            <span className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 font-mono text-xs font-semibold text-amber-ink tabular-nums">
              <RiInboxArchiveLine className="size-3 shrink-0" aria-hidden="true" />
              <span>{data.stats.outbox_total} 待发</span>
            </span>
          </>
        )}

        {showCrossZoneLock && (
          <>
            <span aria-hidden="true" className="hidden h-3.5 w-px bg-border sm:inline-block" />
            <MossTooltip content="本机直连各区中枢，分区之间互不转发">
              <span className="hidden cursor-default items-center gap-1 font-medium text-foreground sm:inline-flex">
                <RiLock2Line className="size-3.5 text-moss-ink" aria-hidden="true" />
                <span>跨区隔离</span>
              </span>
            </MossTooltip>
          </>
        )}
      </div>

      {/* Floating Minimal Top-Right Icon Toolbar */}
      <div
        data-slot="mesh-toolbar"
        className="pointer-events-auto absolute top-3 right-3 z-20 flex items-center gap-1 rounded-[var(--r-control)] border border-border/90 bg-card/92 p-1 shadow-[var(--shadow-sm)] backdrop-blur-md"
      >
        <MossTooltip content="适应画布">
          <button
            type="button"
            data-slot="mesh-fit-btn"
            aria-label="适应画布"
            onClick={handleFitView}
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.95] motion-reduce:transition-none motion-reduce:active:scale-100"
          >
            <RiFocus3Line className="size-4" aria-hidden="true" />
          </button>
        </MossTooltip>

        <MossTooltip content="刷新拓扑">
          <button
            type="button"
            data-slot="mesh-refresh-btn"
            aria-label="刷新拓扑"
            disabled={refreshing}
            onClick={() => void onRefresh()}
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.95] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none motion-reduce:active:scale-100"
          >
            <RiRefreshLine
              className={[
                'size-4',
                refreshing && 'animate-spin motion-reduce:animate-none',
              ]
                .filter(Boolean)
                .join(' ')}
              aria-hidden="true"
            />
          </button>
        </MossTooltip>

        <PopoverPrimitive.Root open={pairGuideOpen} onOpenChange={setPairGuideOpen}>
          <PopoverPrimitive.Trigger asChild>
            <MossTooltip content="配对新 Mac" disabled={pairGuideOpen}>
              <button
                type="button"
                data-slot="mesh-pair-guide-btn"
                aria-label="配对新 Mac 指引"
                className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.95] motion-reduce:transition-none motion-reduce:active:scale-100"
              >
                <RiAddCircleLine className="size-4" aria-hidden="true" />
              </button>
            </MossTooltip>
          </PopoverPrimitive.Trigger>
          <PopoverPrimitive.Portal>
            <PopoverPrimitive.Content
              {...NON_INPUT_POPOVER_FOCUS_PROPS}
              side="bottom"
              align="end"
              sideOffset={8}
              collisionPadding={12}
              data-slot="mesh-pair-guide-popover"
              className="console-popover-surface z-50 w-[348px] max-w-[calc(100vw-2rem)] rounded-[var(--r-popover)] border border-border bg-popover p-4 text-xs text-popover-foreground shadow-[var(--shadow-md)] outline-none"
            >
              <div className="mb-3 flex items-center justify-between gap-2">
                <span className="text-[13.5px] font-semibold text-foreground">配对新 Mac</span>
                <StatusPill tone="moss" size="xs">
                  <RiLock2Line className="size-3" aria-hidden="true" />
                  <span>本地协商</span>
                </StatusPill>
              </div>
              <div className="divide-y divide-border/75">
                {PAIR_GUIDE_STEPS.map((item) => (
                  <CopyCommandRow
                    key={item.step}
                    step={item.step}
                    label={item.label}
                    command={item.command}
                  />
                ))}
              </div>
              <p className="mt-3 mb-0 border-t border-border/75 pt-2.5 text-xs leading-relaxed text-muted-foreground">
                密钥由终端在本地安全协商并存入钥匙串，控制台不接触明文。
              </p>
            </PopoverPrimitive.Content>
          </PopoverPrimitive.Portal>
        </PopoverPrimitive.Root>
      </div>

      {/* Interactive React Flow Topology Surface */}
      <div
        className={[
          'h-full w-full flex-1 transition-opacity duration-150 motion-reduce:transition-none',
          viewportReady ? 'opacity-100' : 'opacity-0',
        ].join(' ')}
      >
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={MESH_NODE_TYPES}
          edgeTypes={MESH_EDGE_TYPES}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onNodeClick={(_event, node) => {
            if (node.type === 'meshPeer' || node.type === 'meshLocal') {
              setSelectedNodeId(node.id)
            }
          }}
          onPaneClick={() => setSelectedNodeId(null)}
          nodesDraggable
          nodesConnectable={false}
          elementsSelectable
          fitViewOptions={MESH_FIT_OPTIONS}
          minZoom={0.35}
          maxZoom={1.6}
          proOptions={{ hideAttribution: true }}
        >
          <Background variant={BackgroundVariant.Dots} gap={20} size={1.15} />
          <Controls showInteractive={false} position="bottom-left" />
        </ReactFlow>
      </div>

      {/* Slide-in Node Inspector Drawer */}
      <MeshNodeDrawer
        open={selectedNodeId !== null}
        nodeId={selectedNodeId}
        data={data}
        onClose={() => setSelectedNodeId(null)}
        onRefresh={onRefresh}
        onRefreshTopology={onRefreshTopology}
      />
    </div>
  )
}

export function MeshTopologyCanvas({
  headerCenter,
  refreshSeq = 0,
}: Readonly<MeshTopologyCanvasProps>) {
  usePageChrome({
    layoutMode: 'fixed',
    contentMaxWidth: 'full',
    contentPadding: 'compact',
    center: headerCenter,
  })

  const [data, setData] = useState<MeshTopologyResponse | null>(() => cachedMeshTopology)
  const [loading, setLoading] = useState(() => cachedMeshTopology === null)
  const [refreshing, setRefreshing] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const abortRef = useRef<AbortController | null>(null)
  const sseTimerRef = useRef<number | null>(null)

  const loadTopology = useCallback(async (options?: { silent?: boolean }) => {
    const silent = options?.silent ?? false
    abortRef.current?.abort()
    const controller = new AbortController()
    abortRef.current = controller

    if (!silent) {
      if (cachedMeshTopology === null) setLoading(true)
      setRefreshing(true)
      setError(null)
    }

    try {
      const res = await api.getMeshTopology(controller.signal)
      if (controller.signal.aborted) return
      cachedMeshTopology = res
      setData(res)
      setError(null)
    } catch (err) {
      if (controller.signal.aborted) return
      if (!silent) {
        setError(formatConsoleError(err, '加载设备互联拓扑失败'))
      }
    } finally {
      if (abortRef.current === controller) {
        abortRef.current = null
      }
      if (!controller.signal.aborted) {
        setLoading(false)
        setRefreshing(false)
      }
    }
  }, [])

  useEffect(() => {
    void loadTopology({ silent: cachedMeshTopology !== null })
    return () => {
      abortRef.current?.abort()
      if (sseTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(sseTimerRef.current)
        sseTimerRef.current = null
      }
    }
  }, [loadTopology])

  const prevRefreshSeqRef = useRef(refreshSeq)
  useEffect(() => {
    if (prevRefreshSeqRef.current !== refreshSeq) {
      prevRefreshSeqRef.current = refreshSeq
      void loadTopology({ silent: true })
    }
  }, [refreshSeq, loadTopology])

  useMossEvents((event) => {
    if (event.kind !== 'mesh') return
    if (typeof window === 'undefined') return
    if (sseTimerRef.current !== null) {
      window.clearTimeout(sseTimerRef.current)
    }
    sseTimerRef.current = window.setTimeout(() => {
      sseTimerRef.current = null
      void loadTopology({ silent: true })
    }, 150)
  })

  const handleGlobalRefresh = useCallback(async () => {
    await loadTopology({ silent: false })
  }, [loadTopology])

  const handleSilentRefresh = useCallback(async () => {
    await loadTopology({ silent: true })
  }, [loadTopology])

  useDashboardRefresh(handleGlobalRefresh, { mode: 'auto', label: '刷新设备互联拓扑' })

  if (error && !data) {
    return (
      <ConsoleErrorState
        variant="page"
        title="无法加载设备互联拓扑"
        error={error}
        retrying={loading}
        onRetry={() => void loadTopology({ silent: false })}
      />
    )
  }

  if (loading && !data) {
    return (
      <div
        aria-busy="true"
        aria-label="设备互联拓扑加载中"
        className="relative flex min-h-0 flex-1 overflow-hidden rounded-[var(--r-panel)] border border-border bg-card"
      >
        <div className="larry-shimmer size-full opacity-55" />
        <div className="larry-shimmer absolute top-3 left-3 h-8 w-56 rounded-full" />
      </div>
    )
  }

  if (!data) return null

  if (data.peers.length === 0) {
    return (
      <ZeroPeersOnboarding
        data={data}
        refreshing={refreshing}
        onRefresh={() => void loadTopology({ silent: false })}
      />
    )
  }

  return (
    <ReactFlowProvider>
      <MeshTopologyCanvasInner
        data={data}
        refreshing={refreshing}
        onRefresh={handleGlobalRefresh}
        onRefreshTopology={handleSilentRefresh}
      />
    </ReactFlowProvider>
  )
}
