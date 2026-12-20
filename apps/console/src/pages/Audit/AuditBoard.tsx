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
  RiShieldFlashLine,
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
import { useCapabilities } from '../../components/CapabilitiesContext'
import { ErrorBoundary } from '../../components/ErrorBoundary'
import {
  BoardRechartsTooltip,
  CHART_TOOLTIP_MOTION,
  ConsoleErrorState,
  DonutChart,
  formatConsoleError,
  MossTooltip,
  SpotlightBarShape,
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
import { cn } from '../../lib/cn'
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

type AuditKpiTone = 'info' | 'moss' | 'crimson' | 'amber' | 'neutral'

const KPI_ICON_TONE_CLASS: Record<AuditKpiTone, string> = {
  info: 'border-indigo-border/55 bg-indigo-soft/75 text-indigo-ink',
  moss: 'border-moss-border/60 bg-moss-soft/80 text-moss-ink',
  crimson: 'border-crimson-border/65 bg-crimson-soft/75 text-crimson-ink',
  amber: 'border-amber-border/65 bg-amber-soft/75 text-amber-ink',
  neutral: 'border-border/80 bg-muted/60 text-muted-foreground',
}

const KPI_DOT_TONE_CLASS: Record<AuditKpiTone, string> = {
  info: 'bg-indigo',
  moss: 'bg-moss',
  crimson: 'bg-crimson',
  amber: 'bg-amber',
  neutral: 'bg-subtle',
}

const TREND_SERIES = [
  { key: 'done', label: '交付', color: 'var(--status-ok)' },
  { key: 'channel', label: '放行', color: 'var(--status-info)' },
  { key: 'blocked', label: '拦截', color: 'var(--status-err)' },
] as const

const RANGE_LABELS: Record<AuditBoardRange, string> = {
  '24h': '近 24h',
  '7d': '近 7 天',
  '30d': '近 30 天',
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

/**
 * Animated 88x40 Guardian Shield Radar for the Pending Approval KPI card:
 * smooth radar sweep over concentric hairline rings + calm emerald core when 0, amber beacon when > 0.
 */
function GuardianShieldRadar({ pending }: Readonly<{ pending: number }>) {
  const sweepGradId = `audit-radar-${useId().replaceAll(':', '')}`
  const isAlert = pending > 0
  const radarColor = isAlert ? 'var(--status-warn)' : 'var(--status-ok)'
  const cx = 44
  const cy = 20
  const rOuter = 16.5
  const rInner = 10

  return (
    <svg
      width={88}
      height={40}
      viewBox="0 0 88 40"
      aria-hidden="true"
      className="h-10 w-[88px] shrink-0 overflow-visible"
    >
      <defs>
        <linearGradient id={sweepGradId} x1="0%" y1="0%" x2="100%" y2="85%">
          <stop offset="0%" stopColor={radarColor} stopOpacity={0.38} />
          <stop offset="100%" stopColor={radarColor} stopOpacity={0} />
        </linearGradient>
      </defs>

      <g stroke="var(--border-control)" strokeWidth={1} strokeLinecap="round" opacity={0.65}>
        <line x1={4} y1={cy} x2={22} y2={cy} />
        <line x1={66} y1={cy} x2={84} y2={cy} />
        <line x1={8} y1={cy - 2.5} x2={8} y2={cy + 2.5} />
        <line x1={15} y1={cy - 1.5} x2={15} y2={cy + 1.5} />
        <line x1={73} y1={cy - 1.5} x2={73} y2={cy + 1.5} />
        <line x1={80} y1={cy - 2.5} x2={80} y2={cy + 2.5} />
      </g>

      <circle
        cx={cx}
        cy={cy}
        r={rOuter}
        fill="none"
        stroke={radarColor}
        strokeOpacity={0.28}
        strokeWidth={1}
      />
      <circle
        cx={cx}
        cy={cy}
        r={rInner}
        fill="none"
        stroke={radarColor}
        strokeOpacity={0.18}
        strokeWidth={0.9}
        strokeDasharray="2 2.5"
      />
      <line
        x1={cx - rOuter}
        y1={cy}
        x2={cx + rOuter}
        y2={cy}
        stroke={radarColor}
        strokeOpacity={0.15}
        strokeWidth={0.8}
      />
      <line
        x1={cx}
        y1={cy - rOuter}
        x2={cx}
        y2={cy + rOuter}
        stroke={radarColor}
        strokeOpacity={0.15}
        strokeWidth={0.8}
      />

      <g className="larry-radar-sweep motion-reduce:animate-none">
        <circle cx={cx} cy={cy} r={rOuter} fill="transparent" />
        <path
          d={`M ${cx} ${cy} L ${cx} ${cy - rOuter} A ${rOuter} ${rOuter} 0 0 1 58.95 13.03 Z`}
          fill={`url(#${sweepGradId})`}
        />
        <line
          x1={cx}
          y1={cy}
          x2={cx}
          y2={cy - rOuter}
          stroke={radarColor}
          strokeWidth={1.4}
          strokeLinecap="round"
        />
      </g>

      {isAlert && (
        <circle
          cx={53.5}
          cy={12.5}
          r={2.1}
          fill="var(--status-warn)"
          className="larry-synapse-pulse motion-reduce:animate-none"
        />
      )}

      <circle
        cx={cx}
        cy={cy}
        r={isAlert ? 6.5 : 5.5}
        fill={radarColor}
        fillOpacity={isAlert ? 0.26 : 0.2}
        className="larry-synapse-pulse motion-reduce:animate-none"
      />
      <circle
        cx={cx}
        cy={cy}
        r={isAlert ? 2.8 : 2.5}
        fill={radarColor}
        stroke="var(--card)"
        strokeWidth={1.3}
      />
    </svg>
  )
}

function AuditSparkline({
  data,
  mode,
  color,
  calmZeroLabel,
  calmVariant = 'default',
}: Readonly<{
  data: readonly number[]
  mode: 'bar' | 'area'
  color: string
  calmZeroLabel?: string
  calmVariant?: 'default' | 'shield'
}>) {
  const gradId = useId().replaceAll(':', '')
  const width = 112
  const height = 36
  const allZero = data.length === 0 || data.every((v) => v <= 0)

  if (allZero) {
    if (calmVariant === 'shield') {
      return (
        <div className="flex h-[36px] w-[112px] shrink-0 flex-col items-end justify-end gap-0.5">
          {calmZeroLabel && (
            <span className="inline-flex items-center gap-1 text-xs font-medium leading-none text-moss-ink/85">
              <span className="size-1.5 rounded-full bg-moss" aria-hidden="true" />
              <span>{calmZeroLabel}</span>
            </span>
          )}
          <svg
            viewBox={`0 0 ${width} 18`}
            className="h-[18px] w-full overflow-visible"
            aria-hidden="true"
          >
            <line
              x1={2}
              y1={11}
              x2={width - 6}
              y2={11}
              stroke="var(--border)"
              strokeWidth={1}
              strokeDasharray="2 3"
            />
            <path
              d="M 2 11 L 52 11 L 58 8 L 63 14 L 69 4.5 L 75 13 L 80 11 L 106 11"
              pathLength={100}
              fill="none"
              stroke="var(--status-ok)"
              strokeOpacity={0.75}
              strokeWidth={1.6}
              strokeLinecap="round"
              strokeLinejoin="round"
              strokeDasharray={100}
              style={{ '--ring-circ': '100', '--ring-target': '0' } as CSSProperties}
              className="larry-ring-draw motion-reduce:animate-none"
            />
            <circle
              cx={106}
              cy={11}
              r={4.8}
              fill="var(--status-ok)"
              fillOpacity={0.22}
              className="larry-synapse-pulse motion-reduce:animate-none"
            />
            <circle
              cx={106}
              cy={11}
              r={2.3}
              fill="var(--status-ok)"
              stroke="var(--card)"
              strokeWidth={1.25}
            />
          </svg>
        </div>
      )
    }

    return (
      <div className="flex h-[36px] w-[112px] shrink-0 flex-col items-end justify-end gap-1">
        {calmZeroLabel && (
          <span className="text-xs font-medium leading-none text-muted-foreground">
            {calmZeroLabel}
          </span>
        )}
        <svg viewBox={`0 0 ${width} 10`} className="h-2.5 w-full overflow-visible" aria-hidden="true">
          <line
            x1="2"
            y1="5"
            x2={width - 6}
            y2="5"
            stroke="var(--border-control)"
            strokeWidth="1.6"
            strokeDasharray="3 3"
            strokeLinecap="round"
          />
          <circle cx={width - 3} cy="5" r="2.2" fill="var(--border-control)" />
        </svg>
      </div>
    )
  }

  const max = Math.max(...data, 1)
  const min = mode === 'area' ? Math.min(...data) * 0.88 : 0
  const span = Math.max(max - min, 1)

  if (mode === 'bar') {
    const gap = 3
    const barW = Math.max(4, (width - gap * (data.length - 1)) / data.length)
    return (
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-[36px] w-[108px] shrink-0 overflow-visible sm:w-[112px]"
        aria-hidden="true"
      >
        {data.map((v, i) => {
          const isLast = i === data.length - 1
          const norm = Math.max(0.14, (v - min) / span)
          const h = Math.round(norm * (height - 4))
          const x = Number((i * (barW + gap)).toFixed(1))
          const y = height - h
          const barOpacity = isLast ? 1 : 0.36 + (i / Math.max(data.length - 1, 1)) * 0.42
          return (
            <rect
              key={i}
              x={x}
              y={y}
              width={Number(barW.toFixed(1))}
              height={h}
              rx={2.5}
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
    const y = height - 4 - ((v - min) / span) * (height - 10)
    return [Number(x.toFixed(1)), Number(y.toFixed(1))] as const
  })

  const linePath = buildSmoothCurvePath(pts)
  const first = pts[0]!
  const last = pts[pts.length - 1]!
  const areaPath = `${linePath} L ${last[0]} ${height} L ${first[0]} ${height} Z`

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="h-[36px] w-[108px] shrink-0 overflow-visible sm:w-[112px]"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.26" />
          <stop offset="100%" stopColor={color} stopOpacity="0.01" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill={`url(#${gradId})`} />
      <path
        d={linePath}
        pathLength={100}
        fill="none"
        stroke={color}
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        strokeDasharray={100}
        style={{ '--ring-circ': '100', '--ring-target': '0' } as CSSProperties}
        className="larry-ring-draw motion-reduce:animate-none"
      />
      <circle
        cx={last[0]}
        cy={last[1]}
        r="5.2"
        fill={color}
        fillOpacity="0.22"
        className="larry-synapse-pulse motion-reduce:animate-none"
      />
      <circle
        cx={last[0]}
        cy={last[1]}
        r="2.75"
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
  hasAlert: boolean
  valueClass: string
  spark: readonly number[]
  sparkMode: 'bar' | 'area'
  sparkColor: string
  calmZeroLabel?: string
  calmVariant?: 'default' | 'shield'
  customVisual?: ReactNode
  tooltip: string
  onClick: () => void
}

function planeVisualMeta(plane: string): {
  shortLabel: string
  chartColor: string
  iconClass: string
  icon: typeof RiHomeSmile2Line
} {
  if (plane === 'Plane A') {
    return {
      shortLabel: '主会话',
      chartColor: 'var(--status-info)',
      iconClass: 'text-indigo-ink',
      icon: RiHomeSmile2Line,
    }
  }
  if (plane === 'Plane B') {
    return {
      shortLabel: '群聊',
      chartColor: 'var(--status-ok)',
      iconClass: 'text-moss-ink',
      icon: RiHashtag,
    }
  }
  if (plane === 'Plane C') {
    return {
      shortLabel: '终端',
      chartColor: 'var(--chart-4)',
      iconClass: 'text-primary-ink',
      icon: RiTerminalBoxLine,
    }
  }
  return {
    shortLabel: '控制台',
    chartColor: 'var(--status-slate)',
    iconClass: 'text-muted-foreground',
    icon: RiWindowLine,
  }
}

/**
 * Clean 2-Row Audit Overview Board (zero duplicate pass-rate displays, zero nested card boxes):
 * - Row 1: 4 Crisp KPI Spark Cards (Total, Pass Rate, Denied, Pending)
 * - Row 2: Left main-focus Stacked Trend BarChart (+ hairline telemetry & category links)
 *          + Right unified Outcome DonutChart & borderless 4-row Source progress bars
 */
export function AuditBoard({
  range,
  refreshSeq = 0,
  refreshHandlerRef,
  onLoadingChange,
  onDrillDown,
}: Readonly<AuditBoardProps>) {
  const caps = useCapabilities()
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
          setError(formatConsoleError(err, '加载审计总览失败'))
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
    const pendingLen = Math.max(5, rawTrend.length)
    const pendingSpark: number[] =
      pending > 0
        ? Array.from({ length: pendingLen }, (_, idx) => (idx === pendingLen - 1 ? pending : 0))
        : []

    const rawPlanes =
      data?.planes && data.planes.length > 0
        ? data.planes
        : [
            {
              plane: 'Plane A',
              label: '主会话',
              count: Math.max(0, allCount - patrolCount - isolationCount),
              pct: 0,
            },
            { plane: 'Daemon', label: '控制台', count: patrolCount, pct: 0 },
            { plane: 'Plane C', label: '终端', count: 0, pct: 0 },
            { plane: 'Plane B', label: '群聊', count: isolationCount, pct: 0 },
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
        iconClass: meta.iconClass,
        icon: meta.icon,
      }
    })

    const outcomeSlices: ShareSlice[] = [
      { key: 'allowed', label: '放行', value: allowed, color: 'var(--status-ok)' },
      { key: 'denied', label: '拦截', value: denied, color: 'var(--status-err)' },
      ...(caps.slack_enabled
        ? [{ key: 'slack_pending', label: '待批', value: pending, color: 'var(--status-warn)' }]
        : []),
    ]

    const deliveryCount =
      byId.get('delivery') ??
      Math.max(0, allCount - securityCount - isolationCount - patrolCount - pending)
    const rawCategories = [
      {
        key: 'delivery' as AuditViewFilter,
        label: '交付',
        count: deliveryCount,
        color: 'var(--status-ok)',
      },
      {
        key: 'isolation' as AuditViewFilter,
        label: '隔离',
        count: isolationCount,
        color: 'var(--status-info)',
      },
      {
        key: 'security' as AuditViewFilter,
        label: '拦截',
        count: securityCount,
        color: 'var(--status-err)',
      },
      {
        key: 'patrol' as AuditViewFilter,
        label: '巡检',
        count: patrolCount,
        color: 'var(--status-slate)',
      },
      ...(caps.slack_enabled
        ? [
            {
              key: 'slack_pending' as AuditViewFilter,
              label: '待批',
              count: pending,
              color: 'var(--status-warn)',
            },
          ]
        : []),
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
      pendingSpark,
      trend,
      planes,
      planeTotal,
      outcomeSlices,
      categories,
    }
  }, [data, caps.slack_enabled])

  if (error && !data) {
    return (
      <ConsoleErrorState
        variant="container"
        title="加载审计总览失败"
        error={error}
        retrying={loading}
        onRetry={() => setLocalReload((n) => n + 1)}
      />
    )
  }

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-2 gap-3.5 xl:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[98px] rounded-2xl" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-[364px] rounded-2xl xl:col-span-7" />
          <div className="larry-shimmer h-[364px] rounded-2xl xl:col-span-5" />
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

  const kpiCards: readonly AuditKpiSpec[] = [
    {
      id: 'audit-total',
      label: '总量',
      value: derived.allCount,
      icon: <RiShieldFlashLine className="size-4" aria-hidden="true" />,
      tone: 'info',
      hasAlert: false,
      valueClass: 'text-foreground',
      spark: derived.totalSpark,
      sparkMode: 'bar',
      sparkColor: 'var(--status-info)',
      calmZeroLabel: derived.allCount === 0 ? '平静' : undefined,
      tooltip: `${RANGE_LABELS[range]} · 事件总量 ${derived.allCount} · 放行 ${derived.allowed}`,
      onClick: () => onDrillDown('all'),
    },
    {
      id: 'audit-allowed',
      label: '放行率',
      value: passRateDisplay,
      icon: <RiCheckboxCircleLine className="size-4" aria-hidden="true" />,
      tone: 'moss',
      hasAlert: false,
      valueClass: 'text-foreground',
      spark: derived.allowedSpark,
      sparkMode: 'area',
      sparkColor: 'var(--status-ok)',
      calmZeroLabel: derived.allowed === 0 ? '平静' : undefined,
      tooltip: `放行 ${derived.allowed} · 拦截 ${derived.denied}`,
      onClick: () => onDrillDown('all', { result: 'allowed' }),
    },
    {
      id: 'audit-denied',
      label: '拦截',
      value: derived.denied,
      icon: <RiForbid2Line className="size-4" aria-hidden="true" />,
      tone: derived.denied > 0 ? 'crimson' : 'neutral',
      hasAlert: derived.denied > 0,
      valueClass: derived.denied > 0 ? 'text-crimson-ink' : 'text-foreground',
      spark: derived.denied > 0 ? derived.blockedSpark : [],
      sparkMode: 'bar',
      sparkColor: 'var(--status-err)',
      calmZeroLabel: derived.denied === 0 ? '平静' : undefined,
      calmVariant: 'shield',
      tooltip: `高危拦截 ${derived.securityCount} · 群聊隔离 ${derived.isolationCount}`,
      onClick: () => onDrillDown('security', { result: 'denied' }),
    },
    caps.slack_enabled
      ? {
          id: 'audit-pending',
          label: '待批',
          value: derived.pending,
          icon: <RiTimeLine className="size-4" aria-hidden="true" />,
          tone: derived.pending > 0 ? 'amber' : 'moss',
          hasAlert: derived.pending > 0,
          valueClass: derived.pending > 0 ? 'text-amber-ink' : 'text-foreground',
          spark: derived.pendingSpark,
          sparkMode: 'bar',
          sparkColor: 'var(--status-warn)',
          customVisual: <GuardianShieldRadar pending={derived.pending} />,
          tooltip: `Slack 待批 ${derived.pending} · 后台巡检 ${derived.patrolCount}`,
          onClick: () => onDrillDown(derived.pending > 0 ? 'slack_pending' : 'patrol'),
        }
      : {
          id: 'audit-patrol',
          label: '巡检',
          value: derived.patrolCount,
          icon: <RiPulseLine className="size-4" aria-hidden="true" />,
          tone: 'moss',
          hasAlert: false,
          valueClass: 'text-foreground',
          spark: [],
          sparkMode: 'bar',
          sparkColor: 'var(--status-ok)',
          customVisual: <GuardianShieldRadar pending={0} />,
          tooltip: `后台巡检 ${derived.patrolCount} 次 · 本地守护正常`,
          onClick: () => onDrillDown('patrol'),
        },
  ]

  return (
    <div data-slot="audit-overview-board" className="space-y-4">
      {error && (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-card px-3.5 py-2 text-xs text-foreground shadow-[var(--shadow-sm)]"
        >
          <span className="text-muted-foreground">刷新审计总览失败：{error}</span>
          <button
            type="button"
            onClick={() => setLocalReload((n) => n + 1)}
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2.5 text-xs font-semibold text-foreground transition-[border-color,background-color,transform] duration-150 ease-out hover:border-border-control hover:bg-muted enabled:active:scale-[0.96] motion-reduce:active:scale-100"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )}

      {/* Row 1: 4 Crisp Executive KPI Spark Cards (pass rate displayed once here) */}
      <section aria-label="核心审计指标" className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 xl:grid-cols-4">
        {kpiCards.map((card, idx) => (
          <MossTooltip key={card.id} content={card.tooltip}>
            <button
              type="button"
              data-slot="metric-spark-card"
              onClick={card.onClick}
              style={{ '--stagger-ms': `${idx * 35}ms` } as CSSProperties}
              className="group larry-board-card-enter flex w-full cursor-pointer flex-col justify-between gap-2.5 rounded-2xl border border-border bg-card px-4 py-3.5 text-left shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform] duration-150 ease-out hover:border-border-control hover:shadow-[var(--shadow-hover)] enabled:active:scale-[0.98] motion-reduce:animate-none motion-reduce:active:scale-100"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex min-w-0 items-center gap-2.5">
                  <span
                    aria-hidden="true"
                    className={cn(
                      'inline-flex size-8 shrink-0 items-center justify-center rounded-lg border',
                      KPI_ICON_TONE_CLASS[card.tone],
                    )}
                  >
                    {card.icon}
                  </span>
                  <span className="inline-flex min-w-0 items-center gap-1.5">
                    <span className="truncate text-xs font-medium text-muted-foreground transition-colors duration-200 group-hover:text-foreground">
                      {card.label}
                    </span>
                    {card.hasAlert && (
                      <span
                        aria-hidden="true"
                        className={cn(
                          'size-1.5 shrink-0 rounded-full',
                          KPI_DOT_TONE_CLASS[card.tone],
                        )}
                      />
                    )}
                  </span>
                </span>
              </div>

              <div className="flex items-end justify-between gap-2">
                <span
                  className={cn(
                    'font-mono text-[26px] leading-none font-semibold tracking-[-0.025em] tabular-nums',
                    card.valueClass,
                  )}
                >
                  {card.value}
                </span>
                {card.customVisual ?? (
                  <AuditSparkline
                    data={card.spark}
                    mode={card.sparkMode}
                    color={card.sparkColor}
                    calmZeroLabel={card.calmZeroLabel}
                    calmVariant={card.calmVariant}
                  />
                )}
              </div>
            </button>
          </MossTooltip>
        ))}
      </section>

      <ErrorBoundary compact resetKey={range} title="审计图表渲染异常">
        {/* Row 2: Main Visual Focus Trend BarChart (7 cols) + Unified Outcome & Source Panel (5 cols) */}
        <section className="grid grid-cols-1 items-stretch gap-4 xl:grid-cols-12">
          {/* Left (7 cols): Primary Visual Focus — Trend BarChart + Hairline Telemetry & Category Links */}
          <div
            style={{ '--stagger-ms': '140ms' } as CSSProperties}
            className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control motion-reduce:animate-none xl:col-span-7"
          >
            <div>
              <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <RiBarChartBoxLine className="size-4 text-indigo" aria-hidden="true" />
                  <h3 className="m-0 text-[14px] font-semibold text-foreground">
                    {RANGE_LABELS[range]}趋势
                  </h3>
                </div>

                <div className="flex flex-wrap items-center gap-1.5 text-xs">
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
                        className={cn(
                          'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] px-2 py-0.5 transition-[opacity,background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                          isFocused
                            ? 'bg-muted font-medium text-foreground'
                            : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground',
                        )}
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

              <div className={`h-[244px] min-h-[244px] w-full shrink-0 ${CHART_OUTLINE_RESET_CLASS}`}>
                <ResponsiveContainer width="100%" height={244}>
                  <BarChart
                    data={derived.trend}
                    margin={{ top: 8, right: 6, left: -20, bottom: 0 }}
                    barCategoryGap="28%"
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
                      tick={{ fill: 'var(--muted-foreground)', fontSize: 12 }}
                    />
                    <YAxis
                      axisLine={false}
                      tickLine={false}
                      allowDecimals={false}
                      tick={{ fill: 'var(--subtle)', fontSize: 12 }}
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
                      fill="var(--status-ok)"
                      maxBarSize={32}
                      isAnimationActive={false}
                      shape={
                        <SpotlightBarShape
                          color="var(--status-ok)"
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
                      fill="var(--status-info)"
                      maxBarSize={32}
                      isAnimationActive={false}
                      shape={
                        <SpotlightBarShape
                          color="var(--status-info)"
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
                      fill="var(--status-err)"
                      maxBarSize={32}
                      isAnimationActive={false}
                      shape={
                        <SpotlightBarShape
                          color="var(--status-err)"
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

            {/* Clean Hairline Footer: Read-Only Log Health + Category Drill-Down Links */}
            <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-t border-border/65 pt-3 text-xs">
              <div className="flex flex-wrap items-center gap-3 font-mono text-muted-foreground tabular-nums">
                <MossTooltip content={`日志体积 · ${formatBytes(data.health.audit_bytes)}`}>
                  <span className="inline-flex items-center gap-1">
                    <RiDatabase2Line className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                    <span className="text-foreground">{formatBytes(data.health.audit_bytes)}</span>
                  </span>
                </MossTooltip>
                <MossTooltip content={`轮转归档 · ${data.health.rotated_files} 份`}>
                  <span className="inline-flex items-center gap-1">
                    <RiHistoryLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                    <span className="text-foreground">{data.health.rotated_files} 份</span>
                  </span>
                </MossTooltip>
                <MossTooltip
                  content={`守护连续在线 · ${formatCompactUptime(data.health.daemon_uptime_sec)}`}
                >
                  <span className="inline-flex items-center gap-1 text-moss-ink">
                    <RiPulseLine className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
                    <span>{formatCompactUptime(data.health.daemon_uptime_sec)}</span>
                  </span>
                </MossTooltip>
              </div>

              <div className="flex flex-wrap items-center gap-1">
                {derived.categories.map((seg) => (
                  <MossTooltip
                    key={seg.key}
                    content={`筛选 ${seg.label} · ${seg.count} 条 (${seg.pct}%)`}
                  >
                    <button
                      type="button"
                      onClick={() => onDrillDown(seg.key)}
                      className="inline-flex cursor-pointer items-center gap-1 rounded-md px-1.5 py-0.5 text-xs text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-muted hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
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

          {/* Right (5 cols): Single Unified Panel — Outcome Donut (count-only center) + 4-Row Source Bars */}
          <div
            style={{ '--stagger-ms': '180ms' } as CSSProperties}
            className="larry-board-card-enter flex flex-col justify-between gap-4 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control motion-reduce:animate-none xl:col-span-5"
          >
            <div className="flex items-center justify-between gap-2">
              <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                <RiPieChart2Line className="size-4 text-moss" aria-hidden="true" />
                <span>放行与来源分布</span>
              </h3>
              <div className="flex items-center gap-1">
                <MossTooltip content="只读审计日志">
                  <span
                    aria-label="只读审计日志"
                    className="inline-flex size-7 items-center justify-center rounded-lg text-subtle"
                  >
                    <RiLock2Line className="size-3.5" aria-hidden="true" />
                  </span>
                </MossTooltip>
                <MossTooltip content="查看审计明细">
                  <button
                    type="button"
                    aria-label="查看审计明细"
                    onClick={() => onDrillDown('all')}
                    className="inline-flex size-7 cursor-pointer items-center justify-center rounded-lg border border-transparent text-muted-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-border-control hover:bg-muted/70 hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                  >
                    <RiArrowRightUpLine className="size-4" aria-hidden="true" />
                  </button>
                </MossTooltip>
              </div>
            </div>

            {/* Top: Compact DonutChart (resting center shows total count without repeating pass rate) */}
            <DonutChart
              data={derived.outcomeSlices}
              centerLabel="总计"
              centerValue={String(derived.allCount)}
              formatValue={formatDonutCount}
              height={138}
              className="!border-0 !bg-transparent !p-0 !shadow-none hover:!border-transparent"
            />

            {/* Bottom: Clean Hairline-Separated 4-Row Horizontal Source Bars (ZERO nested bordered cards) */}
            <div className="space-y-1 border-t border-border/65 pt-3.5">
              <div className="mb-1 flex items-center justify-between text-xs text-muted-foreground">
                <span className="font-medium">来源分布</span>
                <span className="font-mono tabular-nums">共 {derived.planeTotal} 条</span>
              </div>

              {derived.planes.map((p, idx) => {
                const Icon = p.icon
                return (
                  <MossTooltip
                    key={p.plane}
                    content={`筛选 ${planeDisplayLabel(p.plane)} · ${p.count} 条 (${p.pct}%)`}
                  >
                    <button
                      type="button"
                      aria-label={`${p.shortLabel} ${p.count}，占比 ${p.pct}%`}
                      onClick={() =>
                        onDrillDown('all', {
                          plane: p.plane as AuditDrillOptions['plane'],
                        })
                      }
                      className="group flex w-full cursor-pointer flex-col gap-1.5 rounded-lg px-2 py-1.5 text-left transition-[background-color,transform] duration-150 ease-out hover:bg-muted/50 enabled:active:scale-[0.98] motion-reduce:active:scale-100"
                    >
                      <div className="flex items-center justify-between gap-2 text-xs">
                        <span className="inline-flex min-w-0 items-center gap-2">
                          <Icon
                            className={cn('size-3.5 shrink-0', p.iconClass)}
                            aria-hidden="true"
                          />
                          <span className="truncate font-medium text-foreground">
                            {p.shortLabel}
                          </span>
                        </span>
                        <span className="shrink-0 font-mono text-xs tabular-nums text-muted-foreground">
                          <strong className="font-semibold text-foreground">{p.count}</strong> ·{' '}
                          {p.pct}%
                        </span>
                      </div>
                      <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                        <span
                          className="larry-bar-grow block h-full rounded-full motion-reduce:animate-none"
                          style={
                            {
                              '--stagger-ms': `${200 + idx * 40}ms`,
                              width: `${p.count > 0 ? Math.max(4, p.pct) : 0}%`,
                              backgroundColor: p.chartColor,
                            } as CSSProperties
                          }
                        />
                      </div>
                    </button>
                  </MossTooltip>
                )
              })}
            </div>
          </div>
        </section>
      </ErrorBoundary>
    </div>
  )
}
