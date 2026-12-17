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
  BoardRechartsTooltip,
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
  '24h': '24h',
  '7d': '7d',
  '30d': '30d',
}

const HEALTH_GAUGE_TICKS = [0, 25, 50, 75, 100] as const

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

function semicirclePointAt(
  cx: number,
  cy: number,
  radius: number,
  percent: number,
): { x: number; y: number } {
  const clamped = Math.min(100, Math.max(0, Number.isFinite(percent) ? percent : 0))
  const angleRad = Math.PI * (1 - clamped / 100)
  return {
    x: Number((cx + radius * Math.cos(angleRad)).toFixed(2)),
    y: Number((cy - radius * Math.sin(angleRad)).toFixed(2)),
  }
}

/**
 * Security Health 180-deg gauge with correct health polarity:
 * Rose (0%, risky) -> Amber (50%, caution) -> Calm Emerald (100%, healthy).
 */
function SecurityHealthGauge({
  percent,
  displayText,
}: Readonly<{
  percent: number | null
  displayText: string
}>) {
  const gradId = useId().replaceAll(':', '')
  const width = 204
  const strokeWidth = 14
  const radius = 82
  const cx = width / 2
  const cy = 96
  const height = 108

  const xStart = Number((cx - radius).toFixed(2))
  const xEnd = Number((cx + radius).toFixed(2))
  const arcPath = `M ${xStart} ${cy} A ${radius} ${radius} 0 0 1 ${xEnd} ${cy}`
  const arcLength = Number((Math.PI * radius).toFixed(2))
  const clamped = percent === null ? 0 : Math.min(100, Math.max(0, percent))
  const dashOffset = Number((arcLength * (1 - clamped / 100)).toFixed(2))
  const endPt = semicirclePointAt(cx, cy, radius, clamped)

  const bandColor =
    percent === null
      ? 'var(--border-control)'
      : clamped >= 85
        ? 'var(--status-ok)'
        : clamped >= 65
          ? 'var(--status-warn)'
          : 'var(--status-err)'

  const valueTextClass =
    percent === null
      ? 'text-muted-foreground'
      : clamped >= 85
        ? 'text-moss-ink'
        : clamped >= 65
          ? 'text-amber-ink'
          : 'text-crimson-ink'

  return (
    <div className="inline-flex flex-col items-center select-none">
      <div className="relative inline-flex flex-col items-center">
        <svg
          width={width}
          height={height}
          viewBox={`0 0 ${width} ${height}`}
          role="meter"
          aria-label={`安全健康放行率 ${displayText}`}
          aria-valuenow={percent === null ? undefined : Math.round(clamped)}
          aria-valuemin={0}
          aria-valuemax={100}
          className="h-auto max-w-full overflow-visible"
        >
          <defs>
            <linearGradient id={gradId} x1="0%" y1="50%" x2="100%" y2="50%">
              <stop offset="0%" stopColor="var(--status-err)" />
              <stop offset="48%" stopColor="var(--status-warn)" />
              <stop offset="100%" stopColor="var(--status-ok)" />
            </linearGradient>
          </defs>

          {/* Subtle perimeter scale ticks */}
          <g aria-hidden="true" className="text-muted-foreground/40">
            {HEALTH_GAUGE_TICKS.map((tick) => {
              const inner = semicirclePointAt(cx, cy, radius - strokeWidth / 2 - 5, tick)
              const outer = semicirclePointAt(cx, cy, radius - strokeWidth / 2 - 1.5, tick)
              return (
                <line
                  key={tick}
                  x1={inner.x}
                  y1={inner.y}
                  x2={outer.x}
                  y2={outer.y}
                  stroke="currentColor"
                  strokeWidth={1.25}
                  strokeLinecap="round"
                />
              )
            })}
          </g>

          {/* Calm continuous background track */}
          <path
            d={arcPath}
            fill="none"
            stroke="var(--chart-track)"
            strokeWidth={strokeWidth}
            strokeLinecap="round"
          />

          {/* Health progress arc (Rose -> Amber -> Calm Emerald) */}
          {percent !== null && clamped > 0 && (
            <path
              d={arcPath}
              fill="none"
              stroke={`url(#${gradId})`}
              strokeWidth={strokeWidth}
              strokeLinecap="round"
              strokeDasharray={arcLength}
              strokeDashoffset={dashOffset}
              className="transition-[stroke-dashoffset] duration-300 ease-out motion-reduce:transition-none"
            />
          )}

          {/* Crisp endpoint indicator dot in resolved band color */}
          {percent !== null && clamped > 0 && (
            <circle
              cx={endPt.x}
              cy={endPt.y}
              r={5.5}
              fill={bandColor}
              stroke="var(--card)"
              strokeWidth={2.5}
            />
          )}
        </svg>

        {/* Centered readout tucked inside semicircular arch */}
        <div className="pointer-events-none -mt-11 flex flex-col items-center text-center">
          <span
            className={cn(
              'font-mono text-[26px] leading-none font-bold tracking-tight tabular-nums',
              valueTextClass,
            )}
          >
            {displayText}
          </span>
          <span className="mt-1 text-[11px] font-medium text-muted-foreground">放行率</span>
        </div>
      </div>

      <div
        style={{ width }}
        className="mt-1 flex items-center justify-between px-1.5 font-mono text-[10px] text-muted-foreground/75 tabular-nums"
      >
        <span>0%</span>
        <span>100%</span>
      </div>
    </div>
  )
}

function AuditSparkline({
  data,
  mode,
  color,
  calmZeroLabel,
}: Readonly<{
  data: readonly number[]
  mode: 'bar' | 'area'
  color: string
  calmZeroLabel?: string
}>) {
  const gradId = useId().replaceAll(':', '')
  const width = 112
  const height = 36
  const allZero = data.length === 0 || data.every((v) => v <= 0)

  if (allZero) {
    return (
      <div className="flex h-[36px] w-[112px] shrink-0 flex-col items-end justify-end gap-1">
        {calmZeroLabel && (
          <span className="text-[10.5px] font-medium leading-none text-muted-foreground">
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
        fill="none"
        stroke={color}
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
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
      chartColor: 'var(--status-info)',
      bgClass: 'border-indigo-border/55 bg-indigo-soft/75 text-indigo-ink',
      icon: RiHomeSmile2Line,
    }
  }
  if (plane === 'Plane B') {
    return {
      shortLabel: '群聊',
      chartColor: 'var(--status-ok)',
      bgClass: 'border-moss-border/60 bg-moss-soft/80 text-moss-ink',
      icon: RiHashtag,
    }
  }
  if (plane === 'Plane C') {
    return {
      shortLabel: '终端',
      chartColor: 'var(--chart-4)',
      bgClass: 'border-primary-border/55 bg-primary-soft/75 text-primary-ink',
      icon: RiTerminalBoxLine,
    }
  }
  return {
    shortLabel: '控制台',
    chartColor: 'var(--status-slate)',
    bgClass: 'border-border/80 bg-muted/70 text-muted-foreground',
    icon: RiWindowLine,
  }
}

/**
 * Executive Bento Audit Overview Board (fits 1440x1080 cleanly):
 * - Row 1: 4 Crisp KPI Spark Cards (Total, Pass Rate, Denied, Pending — calm flat baseline on 0)
 * - Row 2: 8-col Harmonized Stacked Trend BarChart + 4-col Outcome DonutChart & Telemetry Strip
 * - Row 3: 5-col Correct-Polarity Security Health Gauge + 7-col Single-Representation Sources Bento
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
    const pendingLen = Math.max(5, rawTrend.length)
    const pendingSpark: number[] =
      pending > 0
        ? Array.from({ length: pendingLen }, (_, idx) => (idx === pendingLen - 1 ? pending : 0))
        : []

    const rawPlanes =
      data?.planes && data.planes.length > 0
        ? data.planes
        : [
            { plane: 'Plane A', label: '主会话', count: allCount, pct: allCount > 0 ? 100 : 0 },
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
        bgClass: meta.bgClass,
        icon: meta.icon,
      }
    })

    const outcomeSlices: ShareSlice[] = [
      { key: 'allowed', label: '放行', value: allowed, color: 'var(--status-ok)' },
      { key: 'denied', label: '拦截', value: denied, color: 'var(--status-err)' },
      { key: 'slack_pending', label: '待批', value: pending, color: 'var(--status-warn)' },
    ]

    const deliveryCount =
      byId.get('delivery') ??
      Math.max(0, allCount - securityCount - isolationCount - patrolCount - pending)
    const rawCategories = [
      { key: 'delivery' as AuditViewFilter, label: '交付', count: deliveryCount, color: 'var(--status-ok)' },
      { key: 'isolation' as AuditViewFilter, label: '隔离', count: isolationCount, color: 'var(--status-info)' },
      { key: 'security' as AuditViewFilter, label: '拦截', count: securityCount, color: 'var(--status-err)' },
      { key: 'patrol' as AuditViewFilter, label: '巡检', count: patrolCount, color: 'var(--status-slate)' },
      { key: 'slack_pending' as AuditViewFilter, label: '待批', count: pending, color: 'var(--status-warn)' },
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
      categoryTotal,
    }
  }, [data])

  if (error && !data) {
    return (
      <div className="rounded-2xl border border-crimson-border bg-crimson-soft p-5 text-xs text-crimson-ink">
        <div className="font-semibold">加载审计总览失败</div>
        <p className="mt-1 opacity-90">{error}</p>
        <button
          type="button"
          onClick={() => setLocalReload((n) => n + 1)}
          className="mt-3 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2.5 py-1 text-xs font-semibold text-crimson-ink transition-colors duration-200 hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重试</span>
        </button>
      </div>
    )
  }

  if (loading && !data) {
    return (
      <div className="space-y-3.5">
        <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 xl:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[96px] rounded-2xl" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-3.5 xl:grid-cols-12">
          <div className="larry-shimmer h-[276px] rounded-2xl xl:col-span-8" />
          <div className="larry-shimmer h-[276px] rounded-2xl xl:col-span-4" />
        </div>
        <div className="grid grid-cols-1 gap-3.5 xl:grid-cols-12">
          <div className="larry-shimmer h-[256px] rounded-2xl xl:col-span-5" />
          <div className="larry-shimmer h-[256px] rounded-2xl xl:col-span-7" />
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
      tooltip: `高危拦截 ${derived.securityCount} · 群聊隔离 ${derived.isolationCount}`,
      onClick: () => onDrillDown('security', { result: 'denied' }),
    },
    {
      id: 'audit-pending',
      label: '待批',
      value: derived.pending,
      icon: <RiTimeLine className="size-4" aria-hidden="true" />,
      tone: derived.pending > 0 ? 'amber' : 'neutral',
      hasAlert: derived.pending > 0,
      valueClass: derived.pending > 0 ? 'text-amber-ink' : 'text-foreground',
      spark: derived.pendingSpark,
      sparkMode: 'bar',
      sparkColor: 'var(--status-warn)',
      calmZeroLabel: derived.pending === 0 ? '平静' : undefined,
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
      valueClass: 'text-foreground',
      iconClass: 'text-moss-ink',
      hoverClass: 'hover:border-moss-border hover:bg-moss-soft/50',
      onClick: () => onDrillDown('all', { result: 'allowed' }),
    },
    {
      id: 'denied',
      label: '拦截',
      value: derived.denied,
      icon: RiForbid2Line,
      valueClass: derived.denied > 0 ? 'text-crimson-ink' : 'text-foreground',
      iconClass: derived.denied > 0 ? 'text-crimson-ink' : 'text-muted-foreground',
      hoverClass: 'hover:border-crimson-border hover:bg-crimson-soft/50',
      onClick: () => onDrillDown('security', { result: 'denied' }),
    },
    {
      id: 'pending',
      label: '待批',
      value: derived.pending,
      icon: RiTimeLine,
      valueClass: derived.pending > 0 ? 'text-amber-ink' : 'text-foreground',
      iconClass: derived.pending > 0 ? 'text-amber-ink' : 'text-muted-foreground',
      hoverClass: 'hover:border-amber-border hover:bg-amber-soft/50',
      onClick: () => onDrillDown('slack_pending', { result: 'slack_pending' }),
    },
  ] as const

  return (
    <div data-slot="audit-overview-board" className="space-y-3.5">
      {error && (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-crimson-border bg-crimson-soft px-3.5 py-2 text-xs text-crimson-ink"
        >
          <span>刷新审计总览失败：{error}</span>
          <button
            type="button"
            onClick={() => setLocalReload((n) => n + 1)}
            className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2 py-0.5 text-[11px] font-semibold text-crimson-ink transition-colors duration-200 hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )}

      {/* Row 1: 4 Crisp Executive KPI Spark Cards (clean elevated card surface, calm baseline on zero) */}
      <section aria-label="核心审计指标" className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 xl:grid-cols-4">
        {kpiCards.map((card, idx) => (
          <MossTooltip key={card.id} content={card.tooltip}>
            <button
              type="button"
              data-slot="metric-spark-card"
              onClick={card.onClick}
              style={{ '--stagger-ms': `${idx * 35}ms` } as CSSProperties}
              className="group larry-board-card-enter flex w-full cursor-pointer flex-col justify-between gap-2.5 rounded-2xl border border-border bg-card px-4 py-3.5 text-left shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control motion-reduce:animate-none"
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
                        className={cn('size-1.5 shrink-0 rounded-full', KPI_DOT_TONE_CLASS[card.tone])}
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
                <AuditSparkline
                  data={card.spark}
                  mode={card.sparkMode}
                  color={card.sparkColor}
                  calmZeroLabel={card.calmZeroLabel}
                />
              </div>
            </button>
          </MossTooltip>
        ))}
      </section>

      <ErrorBoundary compact resetKey={range} title="审计图表渲染异常">
        <div className="space-y-3.5">
          {/* Row 2: 8-Col Harmonized Stacked Trend BarChart + 4-Col Outcome DonutChart */}
          <section className="grid grid-cols-1 gap-3.5 xl:grid-cols-12">
            <div
              style={{ '--stagger-ms': '140ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control motion-reduce:animate-none xl:col-span-8"
            >
              <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <RiBarChartBoxLine className="size-4 text-indigo" aria-hidden="true" />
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
                        className={cn(
                          'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] px-1.5 py-0.5 transition-[opacity,background-color,color] duration-150',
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

              <div className={`h-[208px] min-h-[208px] w-full shrink-0 ${CHART_OUTLINE_RESET_CLASS}`}>
                <ResponsiveContainer width="100%" height={208}>
                  <BarChart
                    data={derived.trend}
                    margin={{ top: 6, right: 6, left: -24, bottom: 0 }}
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
                      fill="var(--status-ok)"
                      maxBarSize={30}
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
                      maxBarSize={30}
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
                      maxBarSize={30}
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

            <div
              style={{ '--stagger-ms': '180ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control motion-reduce:animate-none xl:col-span-4"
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
                height={146}
                className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
              />

              <div className="grid grid-cols-3 gap-1.5 border-t border-border/70 pt-2.5">
                <MossTooltip content={`日志体积 · ${formatBytes(data.health.audit_bytes)}`}>
                  <div className="flex items-center justify-center gap-1 rounded-lg bg-surface-stage px-1.5 py-1.5 font-mono text-[11px] font-semibold text-foreground tabular-nums">
                    <RiDatabase2Line className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                    <span className="truncate">{formatBytes(data.health.audit_bytes)}</span>
                  </div>
                </MossTooltip>

                <MossTooltip content={`轮转归档 · ${data.health.rotated_files} 份`}>
                  <div className="flex items-center justify-center gap-1 rounded-lg bg-surface-stage px-1.5 py-1.5 font-mono text-[11px] font-semibold text-foreground tabular-nums">
                    <RiHistoryLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                    <span>{data.health.rotated_files}</span>
                  </div>
                </MossTooltip>

                <MossTooltip
                  content={`守护连续在线 · ${formatCompactUptime(data.health.daemon_uptime_sec)}`}
                >
                  <div className="flex items-center justify-center gap-1 rounded-lg bg-surface-stage px-1.5 py-1.5 font-mono text-[11px] font-semibold text-moss-ink tabular-nums">
                    <RiPulseLine className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
                    <span className="truncate">
                      {formatCompactUptime(data.health.daemon_uptime_sec)}
                    </span>
                  </div>
                </MossTooltip>
              </div>
            </div>
          </section>

          {/* Row 3: 5-Col Correct-Polarity Security Health Gauge + 7-Col Single-Representation Sources */}
          <section className="grid grid-cols-1 gap-3.5 xl:grid-cols-12">
            {/* Left 5 cols: Correct-Polarity Security Health Gauge + 3 Actionable Outcome Tiles */}
            <div
              style={{ '--stagger-ms': '210ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control motion-reduce:animate-none xl:col-span-5"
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
                    mono
                  >
                    {derived.pending > 0 ? `${derived.pending} 待批` : `${derived.denied} 拦截`}
                  </StatusPill>
                )}
              </div>

              <div className="flex flex-1 items-center justify-center py-0.5">
                <SecurityHealthGauge
                  percent={derived.passRatePct}
                  displayText={passRateDisplay}
                />
              </div>

              <div className="grid grid-cols-3 gap-2 border-t border-border/70 pt-3">
                {healthTiles.map((tile) => {
                  const Icon = tile.icon
                  return (
                    <MossTooltip key={tile.id} content={`查看 ${tile.label} 记录 · ${tile.value} 条`}>
                      <button
                        type="button"
                        aria-label={`${tile.label} ${tile.value}`}
                        onClick={tile.onClick}
                        className={cn(
                          'flex cursor-pointer items-center justify-between gap-1.5 rounded-xl border border-border/75 bg-surface-stage/60 px-2.5 py-2 transition-colors duration-200',
                          tile.hoverClass,
                        )}
                      >
                        <span className="inline-flex min-w-0 items-center gap-1.5 text-[11.5px] font-medium text-muted-foreground">
                          <Icon className={cn('size-3.5 shrink-0', tile.iconClass)} aria-hidden="true" />
                          <span className="truncate">{tile.label}</span>
                        </span>
                        <span
                          className={cn(
                            'font-mono text-sm leading-none font-bold tabular-nums',
                            tile.valueClass,
                          )}
                        >
                          {tile.value}
                        </span>
                      </button>
                    </MossTooltip>
                  )
                })}
              </div>
            </div>

            {/* Right 7 cols: Single-Representation Sources Bento (1 Proportion Bar + 2x2 Source Tiles) */}
            <div
              style={{ '--stagger-ms': '240ms' } as CSSProperties}
              className="larry-board-card-enter flex flex-col justify-between gap-3.5 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control motion-reduce:animate-none xl:col-span-7"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <RiStackLine className="size-4 text-indigo" aria-hidden="true" />
                  <h3 className="m-0 text-[14px] font-semibold text-foreground">来源分布</h3>
                  <span className="rounded-[var(--r-micro)] bg-surface-stage px-1.5 py-0.5 font-mono text-[10.5px] font-medium text-muted-foreground tabular-nums">
                    共 {derived.planeTotal} 条
                  </span>
                </div>

                <MossTooltip content="查看审计明细">
                  <button
                    type="button"
                    aria-label="查看审计明细"
                    onClick={() => onDrillDown('all')}
                    className="inline-flex size-7 cursor-pointer items-center justify-center rounded-lg border border-transparent text-muted-foreground transition-colors duration-200 hover:border-border-control hover:bg-muted/70 hover:text-foreground"
                  >
                    <RiArrowRightUpLine className="size-4" aria-hidden="true" />
                  </button>
                </MossTooltip>
              </div>

              {/* Single Clean Horizontal Segmented Source Proportion Bar */}
              <div className="flex h-2.5 w-full gap-0.5 overflow-hidden rounded-full bg-muted">
                {derived.planeTotal > 0 ? (
                  derived.planes
                    .filter((p) => p.count > 0)
                    .map((p, idx) => (
                      <MossTooltip
                        key={p.plane}
                        content={`${planeDisplayLabel(p.plane)} · ${p.count} 条 (${p.pct}%)`}
                      >
                        <button
                          type="button"
                          aria-label={`${p.shortLabel} ${p.count}，占比 ${p.pct}%`}
                          onClick={() =>
                            onDrillDown('all', {
                              plane: p.plane as AuditDrillOptions['plane'],
                            })
                          }
                          style={
                            {
                              '--stagger-ms': `${240 + idx * 40}ms`,
                              flexGrow: p.count,
                              backgroundColor: p.chartColor,
                            } as CSSProperties
                          }
                          className="larry-bar-grow h-full min-w-[8px] cursor-pointer transition-opacity duration-150 first:rounded-l-full last:rounded-r-full hover:opacity-80 motion-reduce:animate-none"
                        />
                      </MossTooltip>
                    ))
                ) : (
                  <div className="h-full w-full bg-muted" />
                )}
              </div>

              {/* 2x2 Clean Bento Source Tiles */}
              <div className="grid flex-1 grid-cols-2 gap-2.5">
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
                        className="flex cursor-pointer flex-col justify-between gap-2.5 rounded-xl border border-border/75 bg-surface-stage/55 px-3 py-2.5 text-left transition-colors duration-200 hover:border-border-control hover:bg-muted/60"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="inline-flex min-w-0 items-center gap-2">
                            <span
                              className={cn(
                                'inline-flex size-6 shrink-0 items-center justify-center rounded-md border',
                                p.bgClass,
                              )}
                            >
                              <Icon className="size-3.5" aria-hidden="true" />
                            </span>
                            <span className="truncate text-xs font-medium text-foreground">
                              {p.shortLabel}
                            </span>
                          </span>
                          <span className="shrink-0 font-mono text-[11px] font-medium text-muted-foreground tabular-nums">
                            {p.pct}%
                          </span>
                        </div>

                        <div className="flex items-center justify-between gap-3">
                          <span className="font-mono text-lg leading-none font-semibold text-foreground tabular-nums">
                            {p.count}
                          </span>
                          <span className="h-1.5 flex-1 overflow-hidden rounded-full bg-muted">
                            <span
                              className="larry-bar-grow block h-full rounded-full motion-reduce:animate-none"
                              style={
                                {
                                  '--stagger-ms': `${260 + idx * 40}ms`,
                                  width: `${p.count > 0 ? Math.max(8, p.pct) : 0}%`,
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

              {/* Compact Category Drill-Down Chips */}
              <div className="flex flex-wrap items-center justify-between gap-1.5 border-t border-border/70 pt-2.5">
                <span className="text-[11px] font-medium text-muted-foreground">按分类钻取</span>
                <div className="flex flex-wrap items-center gap-1">
                  {derived.categories.map((seg) => (
                    <MossTooltip key={seg.key} content={`${seg.label} · ${seg.count} 条 (${seg.pct}%)`}>
                      <button
                        type="button"
                        onClick={() => onDrillDown(seg.key)}
                        className="inline-flex cursor-pointer items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors duration-200 hover:bg-muted hover:text-foreground"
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
