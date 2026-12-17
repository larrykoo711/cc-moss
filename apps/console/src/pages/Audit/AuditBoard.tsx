import {
  RiArrowRightUpLine,
  RiBarChartBoxLine,
  RiCheckboxCircleLine,
  RiDatabase2Line,
  RiForbid2Line,
  RiHashtag,
  RiHistoryLine,
  RiHomeSmile2Line,
  RiLock2Line,
  RiPieChart2Line,
  RiPulseLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiShieldFlashLine,
  RiStackLine,
  RiTerminalBoxLine,
  RiTimeLine,
  RiWindowLine,
} from '@remixicon/react'
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type MutableRefObject,
  type ReactNode,
} from 'react'
import {
  Bar,
  BarChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts'
import { ErrorBoundary } from '../../components/ErrorBoundary'
import {
  ActivityRings,
  BoardRechartsTooltip,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  DonutChart,
  MossTooltip,
  SpotlightBarShape,
  StatusPill,
  type ShareSlice,
} from '../../components/larry-ui'
import { parseChartTooltipIndex } from '../../larry-ui/console/chart-primitives'
import { CHART_OUTLINE_RESET_CLASS } from '../../larry-ui/console/data-display-primitives'
import { api } from '../../lib/api'
import {
  readCachedAuditBoard,
  writeCachedAuditBoard,
  type AuditBoardRange,
} from '../../lib/auditPrefetch'
import { formatBytes as formatByteSize, formatCompactDuration } from '../../lib/format'
import { useMossEvents } from '../../lib/sse'
import type { AuditBoardResponse, AuditViewFilter } from '../../lib/types'

export type { AuditBoardRange }
export { prefetchAuditBoard, readCachedAuditBoard } from '../../lib/auditPrefetch'

export function planeDisplayLabel(plane: string): string {
  if (plane === 'Plane A') return '主对话'
  if (plane === 'Plane B') return '群聊隔离'
  if (plane === 'Plane C') return '工作会话'
  if (plane === 'Daemon') return '后台服务'
  return plane || '主对话'
}

export interface AuditDrillOptions {
  plane?: 'ALL' | 'Plane A' | 'Plane B' | 'Plane C' | 'Daemon'
  result?: 'ALL' | 'allowed' | 'denied' | 'slack_pending'
  actor?: string
}

export interface AuditBoardProps {
  range: AuditBoardRange
  refreshSeq?: number
  refreshHandlerRef?: MutableRefObject<(() => Promise<void>) | null>
  onLoadingChange?: (loading: boolean) => void
  onDrillDown: (view: AuditViewFilter, opts?: AuditDrillOptions) => void
}

type AuditKpiTone = 'primary' | 'moss' | 'crimson' | 'amber' | 'indigo' | 'neutral'

const KPI_ICON_TONE_CLASS: Record<AuditKpiTone, string> = {
  primary: 'border-primary-border/60 bg-primary-soft text-primary-ink',
  moss: 'border-moss-border/60 bg-moss-soft text-moss-ink',
  crimson: 'border-crimson-border/70 bg-crimson-soft text-crimson-ink',
  amber: 'border-amber-border/70 bg-amber-soft text-amber-ink',
  indigo: 'border-indigo-border/60 bg-indigo-soft text-indigo-ink',
  neutral: 'border-border bg-surface-stage text-muted-foreground',
}

const KPI_DOT_TONE_CLASS: Record<AuditKpiTone, string> = {
  primary: 'bg-primary',
  moss: 'bg-moss',
  crimson: 'bg-crimson',
  amber: 'bg-amber',
  indigo: 'bg-indigo',
  neutral: 'bg-subtle',
}

const TREND_SERIES = [
  { key: 'done', label: '交付', color: CHART_PALETTE_SEQUENCE[1] },
  { key: 'channel', label: '放行', color: CHART_PALETTE_SEQUENCE[0] },
  { key: 'blocked', label: '拦截', color: CHART_PALETTE_SEQUENCE[2] },
] as const

const RANGE_LABELS: Record<AuditBoardRange, string> = {
  '24h': '24h',
  '7d': '7d',
  '30d': '30d',
}

const formatAuditCount = (v: number | string) => `${Number(v).toLocaleString()} 条`
const formatDonutCount = (v: number) => `${Math.round(v).toLocaleString()}`

function formatBytes(bytes: number): string {
  return formatByteSize(bytes, { kbDecimals: 1, mbDecimals: 2 })
}

function formatCompactUptime(sec: number): string {
  return formatCompactDuration(sec, { zeroLabel: '刚启动', showDays: true })
}

function buildSmoothCurvePath(pts: readonly (readonly [number, number])[]): string {
  if (pts.length === 0) return ''
  if (pts.length === 1) return `M ${pts[0]![0]} ${pts[0]![1]}`
  let path = `M ${pts[0]![0]} ${pts[0]![1]}`
  for (let i = 1; i < pts.length; i++) {
    const prev = pts[i - 1]!
    const curr = pts[i]!
    const midX = Number(((prev[0] + curr[0]) / 2).toFixed(1))
    path += ` C ${midX} ${prev[1]}, ${midX} ${curr[1]}, ${curr[0]} ${curr[1]}`
  }
  return path
}

function AuditSparkline({
  data,
  mode,
  color,
  live,
}: Readonly<{
  data: readonly number[]
  mode: 'bar' | 'area'
  color: string
  live: boolean
}>) {
  const gradId = useId().replaceAll(':', '')
  if (!data.length) return null

  const width = 124
  const height = 42
  const allZero = data.every((v) => v <= 0)
  const max = Math.max(...data, 1)
  const min = mode === 'area' ? Math.min(...data) * 0.88 : 0
  const span = Math.max(max - min, 1)

  if (mode === 'bar') {
    const gap = 3.5
    const barW = Math.max(4.5, (width - gap * (data.length - 1)) / data.length)
    return (
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-[42px] w-[116px] shrink-0 overflow-visible sm:w-[124px]"
        aria-hidden="true"
      >
        {data.map((v, i) => {
          const isLast = i === data.length - 1
          const norm = allZero ? 0.1 : Math.max(0.14, (v - min) / span)
          const h = Math.round(norm * (height - 4))
          const x = Number((i * (barW + gap)).toFixed(1))
          const y = height - h
          const barOpacity = allZero
            ? 0.22
            : isLast
              ? 1
              : 0.36 + (i / Math.max(data.length - 1, 1)) * 0.42
          return (
            <rect
              key={i}
              x={x}
              y={y}
              width={Number(barW.toFixed(1))}
              height={h}
              rx={3}
              fill={color}
              opacity={barOpacity}
              className="transition-opacity duration-150 group-hover:opacity-100"
            />
          )
        })}
      </svg>
    )
  }

  const pts = data.map((v, i) => {
    const x = data.length === 1 ? width - 4 : 2 + (i / (data.length - 1)) * (width - 6)
    const y = allZero ? height - 6 : height - 5 - ((v - min) / span) * (height - 12)
    return [Number(x.toFixed(1)), Number(y.toFixed(1))] as const
  })

  const linePath = buildSmoothCurvePath(pts)
  const first = pts[0]!
  const last = pts[pts.length - 1]!
  const areaPath = `${linePath} L ${last[0]} ${height} L ${first[0]} ${height} Z`

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="h-[42px] w-[116px] shrink-0 overflow-visible sm:w-[124px]"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.32" />
          <stop offset="100%" stopColor={color} stopOpacity="0.02" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill={`url(#${gradId})`} />
      <path
        d={linePath}
        fill="none"
        stroke={color}
        strokeWidth="2.2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      {live && !allZero && (
        <circle
          cx={last[0]}
          cy={last[1]}
          r="6.5"
          fill={color}
          opacity="0.22"
          className="dot-live motion-reduce:animate-none"
        />
      )}
      <circle
        cx={last[0]}
        cy={last[1]}
        r="3"
        fill={color}
        stroke="var(--card)"
        strokeWidth="1.5"
      />
    </svg>
  )
}

interface AuditKpiSpec {
  id: string
  label: string
  value: ReactNode
  icon: ReactNode
  tone: AuditKpiTone
  beacon: boolean
  alertTone?: 'amber' | 'crimson'
  spark: readonly number[]
  sparkMode: 'bar' | 'area'
  sparkColor: string
  tooltip: string
  onClick: () => void
}

function planeVisualMeta(plane: string): {
  shortLabel: string
  chartColor: string
  bgClass: string
  icon: typeof RiHomeSmile2Line
} {
  if (plane === 'Plane A') {
    return {
      shortLabel: '主会话',
      chartColor: CHART_PALETTE_SEQUENCE[0],
      bgClass: 'border-primary-border/60 bg-primary-soft text-primary-ink',
      icon: RiHomeSmile2Line,
    }
  }
  if (plane === 'Plane B') {
    return {
      shortLabel: '群聊',
      chartColor: CHART_PALETTE_SEQUENCE[1],
      bgClass: 'border-moss-border/60 bg-moss-soft text-moss-ink',
      icon: RiHashtag,
    }
  }
  if (plane === 'Plane C') {
    return {
      shortLabel: '终端',
      chartColor: CHART_PALETTE_SEQUENCE[4],
      bgClass: 'border-indigo-border/60 bg-indigo-soft text-indigo-ink',
      icon: RiTerminalBoxLine,
    }
  }
  return {
    shortLabel: '控制台',
    chartColor: CHART_PALETTE_SEQUENCE[5],
    bgClass: 'border-border bg-surface-stage text-muted-foreground',
    icon: RiWindowLine,
  }
}

/**
 * Chart-first Audit Overview Board:
 * - Row 1: 4 Iconic KPI Spark Cards (Total, Pass Rate, Denied, Pending)
 * - Row 2: 8-col Stacked Trend BarChart + 4-col Outcome DonutChart & Telemetry Strip
 * - Row 3: 5-col Security Health 180-deg Gauge + 7-col Source Donut, Icon Plane Grid & Category Bar
 */
export function AuditBoard({
  range,
  refreshSeq = 0,
  refreshHandlerRef,
  onLoadingChange,
  onDrillDown,
}: Readonly<AuditBoardProps>) {
  const [data, setData] = useState<AuditBoardResponse | null>(() => readCachedAuditBoard(range))
  const [loading, setLoading] = useState(() => readCachedAuditBoard(range) === null)
  const [error, setError] = useState<string | null>(null)
  const [localReload, setLocalReload] = useState(0)
  const [hoveredBarIndex, setHoveredBarIndex] = useState<number | null>(null)
  const [hoveredSeries, setHoveredSeries] = useState<string | null>(null)
  const [pinnedSeries, setPinnedSeries] = useState<string | null>(null)
  const focusedSeries = hoveredSeries ?? pinnedSeries

  const silentAbortRef = useRef<AbortController | null>(null)
  const prevRefreshSeqRef = useRef(refreshSeq)
  const hasCachedInitialRef = useRef(data !== null)

  const loadBoard = useCallback(
    async (signal?: AbortSignal, options?: { silent?: boolean }) => {
      const silent = options?.silent ?? false
      if (!silent) {
        setLoading(true)
        onLoadingChange?.(true)
        setError(null)
      }
      try {
        const res = await api.getAuditBoard(range, signal)
        if (!signal?.aborted) {
          writeCachedAuditBoard(range, res)
          setData(res)
          setError(null)
        }
      } catch (err) {
        if (signal?.aborted) return
        if (!silent) {
          setError(err instanceof Error ? err.message : '加载审计总览失败')
        }
      } finally {
        if (!signal?.aborted && !silent) {
          setLoading(false)
          onLoadingChange?.(false)
        }
      }
    },
    [range, onLoadingChange],
  )

  const triggerSilentRefresh = useCallback(() => {
    silentAbortRef.current?.abort()
    const controller = new AbortController()
    silentAbortRef.current = controller
    void loadBoard(controller.signal, { silent: true })
  }, [loadBoard])

  useEffect(() => {
    const controller = new AbortController()
    const cached = hasCachedInitialRef.current
    hasCachedInitialRef.current = false
    void loadBoard(controller.signal, { silent: cached })
    return () => {
      controller.abort()
      silentAbortRef.current?.abort()
    }
  }, [loadBoard, localReload])

  useEffect(() => {
    if (!refreshHandlerRef) return
    refreshHandlerRef.current = () => loadBoard(undefined, { silent: false })
    return () => {
      refreshHandlerRef.current = null
    }
  }, [refreshHandlerRef, loadBoard])

  useEffect(() => {
    if (prevRefreshSeqRef.current === refreshSeq) return
    prevRefreshSeqRef.current = refreshSeq
    void loadBoard(undefined, { silent: false })
  }, [refreshSeq, loadBoard])

  useMossEvents(
    () => {
      triggerSilentRefresh()
    },
    { kinds: ['audit', 'step_up'] },
  )

  const derived = useMemo(() => {
    const byId = new Map<string, number>()
    for (const k of data?.kpis ?? []) {
      byId.set(k.id, Number(k.value) || 0)
    }
    const allCount = byId.get('all') ?? 0
    const securityCount = byId.get('security') ?? 0
    const slackPending = byId.get('slack_pending') ?? data?.health.step_up_pending ?? 0
    const isolationCount = byId.get('isolation') ?? 0
    const patrolCount = byId.get('patrol') ?? 0

    const allowed =
      data?.outcomes?.allowed ?? Math.max(0, allCount - securityCount - slackPending)
    const denied = data?.outcomes?.denied ?? securityCount
    const pending = data?.outcomes?.slack_pending ?? slackPending
    const totalOutcomes = allCount > 0 ? allCount : allowed + denied + pending
    const passRatePct: number | null =
      totalOutcomes === 0
        ? null
        : (data?.outcomes?.pass_rate_pct ?? Math.round((allowed / totalOutcomes) * 1000) / 10)

    const rawTrend = data?.trend ?? []
    const trend = rawTrend.map((p) => ({
      ...p,
      __top: p.blocked > 0 ? 'blocked' : p.channel > 0 ? 'channel' : 'done',
    }))
    const totalSpark = rawTrend.map((p) => p.channel + p.done + p.blocked)
    const allowedSpark = rawTrend.map((p) => p.channel + p.done)
    const blockedSpark = rawTrend.map((p) => p.blocked)

    const rawPlanes =
      data?.planes && data.planes.length > 0
        ? data.planes
        : [
            { plane: 'Plane A', label: '主会话', count: allCount, pct: allCount > 0 ? 100 : 0 },
            { plane: 'Plane B', label: '群聊', count: isolationCount, pct: 0 },
            { plane: 'Plane C', label: '终端', count: 0, pct: 0 },
            { plane: 'Daemon', label: '控制台', count: patrolCount, pct: 0 },
          ]

    const planeTotal = rawPlanes.reduce((sum, p) => sum + Math.max(0, p.count), 0)
    const planes = rawPlanes.map((p) => {
      const meta = planeVisualMeta(p.plane)
      const count = Math.max(0, p.count)
      const pct = planeTotal > 0 ? Math.round((count / planeTotal) * 100) : 0
      return {
        plane: p.plane,
        shortLabel: meta.shortLabel,
        count,
        pct,
        chartColor: meta.chartColor,
        bgClass: meta.bgClass,
        icon: meta.icon,
      }
    })

    const planeSlices: ShareSlice[] = planes.map((p) => ({
      key: p.plane,
      label: p.shortLabel,
      value: p.count,
      color: p.chartColor,
    }))

    const outcomeSlices: ShareSlice[] = [
      { key: 'allowed', label: '放行', value: allowed, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'denied', label: '拦截', value: denied, color: CHART_PALETTE_SEQUENCE[2] },
      { key: 'slack_pending', label: '待批', value: pending, color: CHART_PALETTE_SEQUENCE[5] },
    ]

    const deliveryCount =
      byId.get('delivery') ??
      Math.max(0, allCount - securityCount - isolationCount - patrolCount - pending)
    const rawCategories = [
      { key: 'delivery' as AuditViewFilter, label: '交付', count: deliveryCount, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'isolation' as AuditViewFilter, label: '隔离', count: isolationCount, color: CHART_PALETTE_SEQUENCE[0] },
      { key: 'security' as AuditViewFilter, label: '拦截', count: securityCount, color: CHART_PALETTE_SEQUENCE[2] },
      { key: 'patrol' as AuditViewFilter, label: '巡检', count: patrolCount, color: CHART_PALETTE_SEQUENCE[4] },
      { key: 'slack_pending' as AuditViewFilter, label: '待批', count: pending, color: CHART_PALETTE_SEQUENCE[5] },
    ]
    const categoryTotal = rawCategories.reduce((sum, c) => sum + Math.max(0, c.count), 0)
    const categories = rawCategories
      .map((c) => ({
        ...c,
        count: Math.max(0, c.count),
        pct: categoryTotal > 0 ? Math.round((Math.max(0, c.count) / categoryTotal) * 100) : 0,
      }))
      .sort((a, b) => b.count - a.count)

    return {
      allCount,
      securityCount,
      isolationCount,
      patrolCount,
      allowed,
      denied,
      pending,
      passRatePct,
      totalSpark,
      allowedSpark,
      blockedSpark,
      trend,
      planes,
      planeTotal,
      planeSlices,
      outcomeSlices,
      categories,
      categoryTotal,
    }
  }, [data])

  if (error && !data) {
    return (
      <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-5 text-xs text-crimson-ink">
        <div className="font-semibold">加载审计总览失败</div>
        <p className="mt-1 opacity-90">{error}</p>
        <button
          type="button"
          onClick={() => setLocalReload((n) => n + 1)}
          className="mt-3 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2.5 py-1 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重试</span>
        </button>
      </div>
    )
  }

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[106px] rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-[288px] rounded-[var(--r-card)] xl:col-span-8" />
          <div className="larry-shimmer h-[288px] rounded-[var(--r-card)] xl:col-span-4" />
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-[272px] rounded-[var(--r-card)] xl:col-span-5" />
          <div className="larry-shimmer h-[272px] rounded-[var(--r-card)] xl:col-span-7" />
        </div>
      </div>
    )
  }

  if (!data) return null

  const passRateDisplay =
    derived.passRatePct === null
      ? '—'
      : Number.isInteger(derived.passRatePct)
        ? `${derived.passRatePct}%`
        : `${derived.passRatePct.toFixed(1)}%`

  const hasAlertBeacon = derived.pending > 0 || derived.denied > 0

  const kpiCards: readonly AuditKpiSpec[] = [
    {
      id: 'audit-total',
      label: '总量',
      value: derived.allCount,
      icon: <RiShieldFlashLine className="size-4" aria-hidden="true" />,
      tone: 'primary',
      beacon: false,
      spark: derived.totalSpark,
      sparkMode: 'bar',
      sparkColor: 'var(--primary)',
      tooltip: `${RANGE_LABELS[range]} · 事件总量 ${derived.allCount} · 放行 ${derived.allowed}`,
      onClick: () => onDrillDown('all'),
    },
    {
      id: 'audit-allowed',
      label: '放行',
      value: passRateDisplay,
      icon: <RiCheckboxCircleLine className="size-4" aria-hidden="true" />,
      tone: 'moss',
      beacon: false,
      spark: derived.allowedSpark,
      sparkMode: 'area',
      sparkColor: 'var(--moss)',
      tooltip: `放行 ${derived.allowed} · 拦截 ${derived.denied}`,
      onClick: () => onDrillDown('all', { result: 'allowed' }),
    },
    {
      id: 'audit-denied',
      label: '拦截',
      value: derived.denied,
      icon: <RiForbid2Line className="size-4" aria-hidden="true" />,
      tone: derived.denied > 0 ? 'crimson' : 'neutral',
      beacon: derived.denied > 0,
      alertTone: derived.denied > 0 ? 'crimson' : undefined,
      spark: derived.blockedSpark,
      sparkMode: 'bar',
      sparkColor: derived.denied > 0 ? 'var(--crimson)' : 'var(--border-control)',
      tooltip: `高危拦截 ${derived.securityCount} · 群聊隔离 ${derived.isolationCount}`,
      onClick: () => onDrillDown('security', { result: 'denied' }),
    },
    {
      id: 'audit-pending',
      label: '待批',
      value: derived.pending,
      icon: <RiTimeLine className="size-4" aria-hidden="true" />,
      tone: derived.pending > 0 ? 'amber' : 'indigo',
      beacon: derived.pending > 0,
      alertTone: derived.pending > 0 ? 'amber' : undefined,
      spark: derived.totalSpark,
      sparkMode: 'area',
      sparkColor: derived.pending > 0 ? 'var(--amber)' : 'var(--indigo)',
      tooltip: `Slack 待批 ${derived.pending} · 后台巡检 ${derived.patrolCount}`,
      onClick: () => onDrillDown(derived.pending > 0 ? 'slack_pending' : 'patrol'),
    },
  ]

  const healthTiles = [
    {
      id: 'allowed',
      label: '放行',
      value: derived.allowed,
      icon: RiCheckboxCircleLine,
      color: CHART_PALETTE_SEQUENCE[1],
      beacon: false,
      valueClass: 'text-foreground',
      iconClass: 'text-moss',
      hoverClass: 'hover:border-moss-border hover:bg-moss-soft/60',
      onClick: () => onDrillDown('all', { result: 'allowed' }),
    },
    {
      id: 'denied',
      label: '拦截',
      value: derived.denied,
      icon: RiForbid2Line,
      color: CHART_PALETTE_SEQUENCE[2],
      beacon: derived.denied > 0,
      valueClass: derived.denied > 0 ? 'text-crimson-ink' : 'text-foreground',
      iconClass: derived.denied > 0 ? 'text-crimson' : 'text-muted-foreground',
      hoverClass: 'hover:border-crimson-border hover:bg-crimson-soft/60',
      onClick: () => onDrillDown('security', { result: 'denied' }),
    },
    {
      id: 'pending',
      label: '待批',
      value: derived.pending,
      icon: RiTimeLine,
      color: CHART_PALETTE_SEQUENCE[5],
      beacon: derived.pending > 0,
      valueClass: derived.pending > 0 ? 'text-amber-ink' : 'text-foreground',
      iconClass: derived.pending > 0 ? 'text-amber' : 'text-muted-foreground',
      hoverClass: 'hover:border-amber-border hover:bg-amber-soft/60',
      onClick: () => onDrillDown('slack_pending', { result: 'slack_pending' }),
    },
  ] as const

  return (
    <div data-slot="audit-overview-board" className="space-y-4">
      {error && (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3.5 py-2 text-xs text-crimson-ink"
        >
          <span>刷新审计总览失败：{error}</span>
          <button
            type="button"
            onClick={() => setLocalReload((n) => n + 1)}
            className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2 py-0.5 text-[11px] font-semibold text-crimson-ink"
          >
            <RiRefreshLine className="size-3" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )}

      {/* Row 1: 4 Visual KPI Spark Cards (Zero Verbose Captions or Repeated Badges) */}
      <section aria-label="核心审计指标" className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {kpiCards.map((card, idx) => (
          <MossTooltip key={card.id} content={card.tooltip}>
            <button
              type="button"
              data-slot="metric-spark-card"
              onClick={card.onClick}
              style={{ '--stagger-ms': `${idx * 35}ms` } as CSSProperties}
              className={[
                'group larry-board-card-enter flex w-full cursor-pointer flex-col justify-between gap-3 rounded-[var(--r-card)] border px-4 py-3.5 text-left shadow-[var(--shadow-card)] transition-[transform,border-color,box-shadow] duration-150 delay-0 hover:delay-[90ms] hover:-translate-y-0.5 hover:border-primary-border/60 hover:shadow-[var(--shadow-hover)] motion-reduce:animate-none motion-reduce:transform-none',
                card.alertTone === 'amber'
                  ? 'larry-alert-glow border-amber-border bg-gradient-to-b from-amber-soft/90 via-card to-card'
                  : card.alertTone === 'crimson'
                    ? 'border-crimson-border bg-gradient-to-b from-crimson-soft/80 via-card to-card'
                    : 'border-border bg-card',
              ].join(' ')}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex min-w-0 items-center gap-2.5">
                  <span
                    aria-hidden="true"
                    className={[
                      'relative inline-flex size-8 shrink-0 items-center justify-center rounded-[9px] border transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:scale-105 motion-reduce:transform-none',
                      KPI_ICON_TONE_CLASS[card.tone],
                      card.beacon && 'larry-icon-breathe motion-reduce:animate-none',
                    ]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    {card.icon}
                    {card.beacon && (
                      <span className="absolute -top-0.5 -right-0.5 flex size-2.5 items-center justify-center">
                        <span
                          className={[
                            'larry-dot-ping absolute inline-flex size-full rounded-full motion-reduce:hidden',
                            KPI_DOT_TONE_CLASS[card.tone],
                          ].join(' ')}
                        />
                        <span
                          className={[
                            'relative inline-flex size-2 rounded-full border-[1.5px] border-card',
                            KPI_DOT_TONE_CLASS[card.tone],
                          ].join(' ')}
                        />
                      </span>
                    )}
                  </span>
                  <span className="truncate text-xs font-medium text-muted-foreground transition-colors group-hover:text-foreground">
                    {card.label}
                  </span>
                </span>
              </div>

              <div className="flex items-end justify-between gap-2">
                <span
                  className={[
                    'font-mono text-[28px] leading-none font-bold tracking-[-0.03em] tabular-nums',
                    card.alertTone === 'crimson'
                      ? 'text-crimson-ink'
                      : card.alertTone === 'amber'
                        ? 'text-amber-ink'
                        : 'text-foreground',
                  ].join(' ')}
                >
                  {card.value}
                </span>
                <AuditSparkline
                  data={card.spark}
                  mode={card.sparkMode}
                  color={card.sparkColor}
                  live={card.beacon}
                />
              </div>
            </button>
          </MossTooltip>
        ))}
      </section>

      <ErrorBoundary compact resetKey={range} title="审计图表渲染异常">
        <div className="space-y-4">
          {/* Row 2: 8-Col Stacked Trend BarChart + 4-Col Outcome DonutChart */}
          <section className="grid grid-cols-1 gap-4 xl:grid-cols-12">
            <div
              style={{ '--stagger-ms': '140ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/50 motion-reduce:animate-none md:p-5 xl:col-span-8"
            >
              <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <RiBarChartBoxLine className="size-4 text-primary" aria-hidden="true" />
                  <h3 className="m-0 text-[14px] font-semibold text-foreground">趋势</h3>
                  <span className="rounded-[var(--r-micro)] bg-surface-stage px-1.5 py-0.5 font-mono text-[10.5px] font-medium text-muted-foreground tabular-nums">
                    {RANGE_LABELS[range]}
                  </span>
                </div>

                <div className="flex flex-wrap items-center gap-1.5 text-[11.5px]">
                  {TREND_SERIES.map((series) => {
                    const isPinned = pinnedSeries === series.key
                    const isFocused = focusedSeries === series.key
                    const isDimmed = focusedSeries !== null && !isFocused
                    return (
                      <button
                        key={series.key}
                        type="button"
                        aria-pressed={isPinned}
                        onMouseEnter={() => setHoveredSeries(series.key)}
                        onMouseLeave={() => setHoveredSeries(null)}
                        onFocus={() => setHoveredSeries(series.key)}
                        onBlur={() => setHoveredSeries(null)}
                        onClick={() =>
                          setPinnedSeries((prev) => (prev === series.key ? null : series.key))
                        }
                        style={{ opacity: isDimmed ? 0.45 : 1 }}
                        className={[
                          'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] px-1.5 py-0.5 transition-[opacity,background-color,color] duration-150',
                          isFocused
                            ? 'bg-muted font-medium text-foreground'
                            : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground',
                        ].join(' ')}
                      >
                        <span
                          className="size-2 rounded-[2px]"
                          style={{ backgroundColor: series.color }}
                          aria-hidden="true"
                        />
                        <span>{series.label}</span>
                      </button>
                    )
                  })}
                </div>
              </div>

              <div className={`h-[220px] min-h-[220px] w-full shrink-0 ${CHART_OUTLINE_RESET_CLASS}`}>
                <ResponsiveContainer width="100%" height={220}>
                  <BarChart
                    data={derived.trend}
                    margin={{ top: 8, right: 6, left: -24, bottom: 0 }}
                    barCategoryGap="26%"
                    onMouseMove={(state) => {
                      const idx = parseChartTooltipIndex(
                        state?.activeTooltipIndex,
                        derived.trend.length,
                      )
                      setHoveredBarIndex(idx)
                    }}
                    onMouseLeave={() => setHoveredBarIndex(null)}
                  >
                    <CartesianGrid vertical={false} stroke="var(--border)" strokeDasharray="3 3" />
                    <XAxis
                      dataKey="day"
                      axisLine={false}
                      tickLine={false}
                      tick={{ fill: 'var(--muted-foreground)', fontSize: 11 }}
                    />
                    <YAxis
                      axisLine={false}
                      tickLine={false}
                      allowDecimals={false}
                      tick={{ fill: 'var(--subtle)', fontSize: 11 }}
                    />
                    <Tooltip
                      cursor={false}
                      offset={14}
                      {...CHART_TOOLTIP_MOTION}
                      content={
                        <BoardRechartsTooltip
                          formatValue={formatAuditCount}
                          showTotal
                          totalLabel="总计"
                          focusedKey={focusedSeries}
                        />
                      }
                    />
                    <Bar
                      dataKey="done"
                      name="交付"
                      stackId="audit-trend"
                      fill={CHART_PALETTE_SEQUENCE[1]}
                      maxBarSize={32}
                      isAnimationActive={false}
                      shape={
                        <SpotlightBarShape
                          color={CHART_PALETTE_SEQUENCE[1]}
                          hoveredIndex={hoveredBarIndex}
                          stacked
                          seriesKey="done"
                          seriesDimmed={focusedSeries !== null && focusedSeries !== 'done'}
                        />
                      }
                    />
                    <Bar
                      dataKey="channel"
                      name="放行"
                      stackId="audit-trend"
                      fill={CHART_PALETTE_SEQUENCE[0]}
                      maxBarSize={32}
                      isAnimationActive={false}
                      shape={
                        <SpotlightBarShape
                          color={CHART_PALETTE_SEQUENCE[0]}
                          hoveredIndex={hoveredBarIndex}
                          stacked
                          seriesKey="channel"
                          seriesDimmed={focusedSeries !== null && focusedSeries !== 'channel'}
                        />
                      }
                    />
                    <Bar
                      dataKey="blocked"
                      name="拦截"
                      stackId="audit-trend"
                      fill={CHART_PALETTE_SEQUENCE[2]}
                      maxBarSize={32}
                      isAnimationActive={false}
                      shape={
                        <SpotlightBarShape
                          color={CHART_PALETTE_SEQUENCE[2]}
                          hoveredIndex={hoveredBarIndex}
                          stacked
                          seriesKey="blocked"
                          seriesDimmed={focusedSeries !== null && focusedSeries !== 'blocked'}
                        />
                      }
                    />
                  </BarChart>
                </ResponsiveContainer>
              </div>
            </div>

            <div
              style={{ '--stagger-ms': '180ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/50 motion-reduce:animate-none md:p-5 xl:col-span-4"
            >
              <div className="flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                  <RiPieChart2Line className="size-4 text-moss" aria-hidden="true" />
                  <span>结果分布</span>
                </h3>
                <MossTooltip content="只读审计日志">
                  <span
                    aria-label="只读审计日志"
                    className="inline-flex size-6 items-center justify-center rounded-[var(--r-micro)] bg-surface-stage text-subtle"
                  >
                    <RiLock2Line className="size-3.5" aria-hidden="true" />
                  </span>
                </MossTooltip>
              </div>

              <DonutChart
                data={derived.outcomeSlices}
                centerLabel="总计"
                centerValue={String(derived.allCount)}
                centerSub={passRateDisplay}
                formatValue={formatDonutCount}
                height={156}
                className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
              />

              <div className="grid grid-cols-3 gap-1.5 border-t border-border pt-3">
                <MossTooltip content={`日志体积 · ${formatBytes(data.health.audit_bytes)}`}>
                  <div className="flex items-center justify-center gap-1 rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-2 font-mono text-[11.5px] font-semibold text-foreground tabular-nums">
                    <RiDatabase2Line className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                    <span className="truncate">{formatBytes(data.health.audit_bytes)}</span>
                  </div>
                </MossTooltip>

                <MossTooltip content={`轮转归档 · ${data.health.rotated_files} 份`}>
                  <div className="flex items-center justify-center gap-1 rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-2 font-mono text-[11.5px] font-semibold text-foreground tabular-nums">
                    <RiHistoryLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                    <span>{data.health.rotated_files}</span>
                  </div>
                </MossTooltip>

                <MossTooltip
                  content={`守护连续在线 · ${formatCompactUptime(data.health.daemon_uptime_sec)}`}
                >
                  <div className="flex items-center justify-center gap-1 rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-2 font-mono text-[11.5px] font-semibold text-moss-ink tabular-nums">
                    <RiPulseLine
                      className="size-3.5 shrink-0 text-moss larry-icon-breathe motion-reduce:animate-none"
                      aria-hidden="true"
                    />
                    <span className="truncate">
                      {formatCompactUptime(data.health.daemon_uptime_sec)}
                    </span>
                  </div>
                </MossTooltip>
              </div>
            </div>
          </section>

          {/* Row 3: 5-Col Security Health Half Gauge + 7-Col Source Planes & Category Bar */}
          <section className="grid grid-cols-1 gap-4 xl:grid-cols-12">
            {/* Left 5 cols: Hero 180-deg Security Health Gauge + 3 Pure Icon & Count Tiles */}
            <div
              style={{ '--stagger-ms': '220ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col justify-between gap-4 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/50 motion-reduce:animate-none md:p-5 xl:col-span-5"
            >
              <div className="flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                  <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
                  <span>安全健康</span>
                </h3>
                {hasAlertBeacon && (
                  <StatusPill
                    tone={derived.pending > 0 ? 'amber' : 'crimson'}
                    size="xs"
                    dot
                    pulse
                    mono
                  >
                    {derived.pending > 0 ? derived.pending : derived.denied}
                  </StatusPill>
                )}
              </div>

              <div className="flex flex-1 items-center justify-center py-1">
                <ActivityRings
                  variant="half"
                  palette="status"
                  size={224}
                  showTicks
                  showIndicatorDot
                  interactive
                  items={
                    derived.passRatePct === null
                      ? []
                      : [
                          {
                            id: 'audit-pass-rate',
                            label: '放行率',
                            percent: derived.passRatePct,
                            valueText: passRateDisplay,
                          },
                        ]
                  }
                  centerReadout={{ value: passRateDisplay }}
                  ariaLabel={`安全健康放行率 ${passRateDisplay}`}
                />
              </div>

              <div className="grid grid-cols-3 gap-2 border-t border-border pt-3">
                {healthTiles.map((tile) => {
                  const Icon = tile.icon
                  return (
                    <MossTooltip key={tile.id} content={`${tile.label} · ${tile.value}`}>
                      <button
                        type="button"
                        aria-label={`${tile.label} ${tile.value}`}
                        onClick={tile.onClick}
                        className={[
                          'group flex cursor-pointer flex-col items-center gap-1 rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/70 px-2 py-2 text-center transition-[transform,border-color,background-color] duration-150 delay-0 hover:delay-[90ms] hover:-translate-y-0.5 motion-reduce:transform-none',
                          tile.hoverClass,
                        ].join(' ')}
                      >
                        <span className="inline-flex items-center gap-1.5">
                          <Icon className={`size-4 ${tile.iconClass}`} aria-hidden="true" />
                          {tile.beacon && (
                            <span
                              className="dot-live size-1.5 rounded-full motion-reduce:animate-none"
                              style={{ backgroundColor: tile.color }}
                              aria-hidden="true"
                            />
                          )}
                        </span>
                        <span
                          className={`font-mono text-base leading-none font-bold tabular-nums ${tile.valueClass}`}
                        >
                          {tile.value}
                        </span>
                      </button>
                    </MossTooltip>
                  )
                })}
              </div>
            </div>

            {/* Right 7 cols: Source Donut + 4 Icon-First Plane Tiles + Color-Coded Category Bar */}
            <div
              style={{ '--stagger-ms': '260ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col justify-between gap-4 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/50 motion-reduce:animate-none md:p-5 xl:col-span-7"
            >
              <div className="flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                  <RiStackLine className="size-4 text-primary" aria-hidden="true" />
                  <span>来源分布</span>
                </h3>
                <MossTooltip content="查看审计明细">
                  <button
                    type="button"
                    aria-label="查看审计明细"
                    onClick={() => onDrillDown('all')}
                    className="group inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-transparent text-muted-foreground transition-[background-color,border-color,color] duration-150 hover:border-primary-border/50 hover:bg-primary-soft hover:text-primary-ink"
                  >
                    <RiArrowRightUpLine
                      className="size-4 transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:translate-x-0.5 group-hover:-translate-y-0.5 motion-reduce:transform-none"
                      aria-hidden="true"
                    />
                  </button>
                </MossTooltip>
              </div>

              <div className="grid grid-cols-1 items-center gap-4 lg:grid-cols-12">
                <div className="lg:col-span-7">
                  <DonutChart
                    data={derived.planeSlices}
                    centerLabel="来源"
                    centerValue={String(derived.planeTotal)}
                    formatValue={formatDonutCount}
                    height={152}
                    className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
                  />
                </div>

                <div className="grid grid-cols-2 gap-2 lg:col-span-5">
                  {derived.planes.map((p, idx) => {
                    const Icon = p.icon
                    return (
                      <MossTooltip
                        key={p.plane}
                        content={`${planeDisplayLabel(p.plane)} · ${p.count} (${p.pct}%)`}
                      >
                        <button
                          type="button"
                          aria-label={`${p.shortLabel} ${p.count}，占比 ${p.pct}%`}
                          onClick={() =>
                            onDrillDown('all', {
                              plane: p.plane as AuditDrillOptions['plane'],
                            })
                          }
                          className="group flex cursor-pointer flex-col gap-2 rounded-[var(--r-control-sm)] border border-border/75 bg-surface-stage/75 px-2.5 py-2.5 text-left transition-[transform,border-color,background-color] duration-150 delay-0 hover:delay-[90ms] hover:-translate-y-0.5 hover:border-primary-border/65 hover:bg-primary-soft/45 motion-reduce:transform-none"
                        >
                          <div className="flex items-center justify-between gap-1">
                            <span className="inline-flex min-w-0 items-center gap-1.5">
                              <span
                                className={[
                                  'inline-flex size-6 shrink-0 items-center justify-center rounded-[6px] border transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:scale-105 motion-reduce:transform-none',
                                  p.bgClass,
                                ].join(' ')}
                              >
                                <Icon className="size-3.5" aria-hidden="true" />
                              </span>
                              <span className="truncate text-xs font-medium text-foreground">
                                {p.shortLabel}
                              </span>
                            </span>
                            <span className="shrink-0 font-mono text-[10.5px] text-muted-foreground tabular-nums">
                              {p.pct}%
                            </span>
                          </div>

                          <div className="flex items-center justify-between gap-2">
                            <span className="font-mono text-lg leading-none font-bold text-foreground tabular-nums">
                              {p.count}
                            </span>
                            <span className="h-1.5 w-11 shrink-0 overflow-hidden rounded-full bg-secondary">
                              <span
                                className="larry-bar-grow block h-full rounded-full motion-reduce:animate-none"
                                style={
                                  {
                                    '--stagger-ms': `${260 + idx * 45}ms`,
                                    width: `${Math.max(p.count > 0 ? 14 : 0, p.pct)}%`,
                                    backgroundColor: p.chartColor,
                                  } as CSSProperties
                                }
                              />
                            </span>
                          </div>
                        </button>
                      </MossTooltip>
                    )
                  })}
                </div>
              </div>

              {/* Clean Color-Coded Category Bar with Hover Tooltips */}
              <div className="space-y-2 border-t border-border pt-3">
                <div className="flex h-3 w-full gap-0.5 overflow-hidden rounded-full bg-secondary">
                  {derived.categoryTotal > 0 ? (
                    derived.categories
                      .filter((seg) => seg.count > 0)
                      .map((seg, idx) => (
                        <MossTooltip
                          key={seg.key}
                          content={`${seg.label} · ${seg.count} (${seg.pct}%)`}
                        >
                          <button
                            type="button"
                            aria-label={`${seg.label} ${seg.count}，占比 ${seg.pct}%`}
                            onClick={() => onDrillDown(seg.key)}
                            style={
                              {
                                '--stagger-ms': `${300 + idx * 40}ms`,
                                flexGrow: seg.count,
                                backgroundColor: seg.color,
                              } as CSSProperties
                            }
                            className="larry-bar-grow h-full min-w-[8px] cursor-pointer transition-opacity duration-150 first:rounded-l-full last:rounded-r-full hover:opacity-80 motion-reduce:animate-none"
                          />
                        </MossTooltip>
                      ))
                  ) : (
                    <div className="h-full w-full bg-secondary" />
                  )}
                </div>

                <div className="flex flex-wrap items-center justify-end gap-2">
                  {derived.categories.map((seg) => (
                    <MossTooltip key={seg.key} content={`${seg.label} · ${seg.count} (${seg.pct}%)`}>
                      <button
                        type="button"
                        onClick={() => onDrillDown(seg.key)}
                        className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
                      >
                        <span
                          className="size-1.5 shrink-0 rounded-full"
                          style={{ backgroundColor: seg.color }}
                          aria-hidden="true"
                        />
                        <span>{seg.label}</span>
                        <span className="font-mono font-semibold text-foreground tabular-nums">
                          {seg.count}
                        </span>
                      </button>
                    </MossTooltip>
                  ))}
                </div>
              </div>
            </div>
          </section>
        </div>
      </ErrorBoundary>
    </div>
  )
}
