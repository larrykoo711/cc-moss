import {
  RiArrowRightSLine,
  RiBarChartBoxLine,
  RiChatPrivateLine,
  RiCheckboxCircleLine,
  RiDatabase2Line,
  RiFileList3Line,
  RiHistoryLine,
  RiLock2Line,
  RiPieChart2Line,
  RiPulseLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiShieldFlashLine,
  RiSparkling2Line,
  RiStackLine,
  RiTerminalBoxLine,
  RiTimeLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState, type MutableRefObject } from 'react'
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
  MetricSparkCard,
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

const TREND_SERIES = [
  { key: 'done', label: '任务交付', color: CHART_PALETTE_SEQUENCE[1] },
  { key: 'channel', label: '正常放行', color: CHART_PALETTE_SEQUENCE[0] },
  { key: 'blocked', label: '拦截阻断', color: CHART_PALETTE_SEQUENCE[2] },
] as const

const RANGE_LABELS: Record<AuditBoardRange, string> = {
  '24h': '近 24h',
  '7d': '近 7 天',
  '30d': '近 30 天',
}

const ACTIVITY_TITLES: Record<AuditBoardRange, string> = {
  '24h': '近 24 小时审计趋势',
  '7d': '近 7 天审计趋势',
  '30d': '近 30 天审计趋势',
}

const formatAuditCount = (v: number | string) => `${Number(v).toLocaleString()} 条`
const formatDonutCount = (v: number) => `${Math.round(v).toLocaleString()}`

function formatBytes(bytes: number): string {
  return formatByteSize(bytes, { kbDecimals: 1, mbDecimals: 2 })
}

function formatCompactUptime(sec: number): string {
  return formatCompactDuration(sec, { zeroLabel: '刚启动', showDays: true })
}

function planeVisualMeta(plane: string): {
  shortLabel: string
  chartColor: string
  bgClass: string
  icon: typeof RiSparkling2Line
} {
  if (plane === 'Plane A') {
    return {
      shortLabel: '主会话',
      chartColor: CHART_PALETTE_SEQUENCE[0],
      bgClass: 'border-primary-border/60 bg-primary-soft text-primary-ink',
      icon: RiSparkling2Line,
    }
  }
  if (plane === 'Plane B') {
    return {
      shortLabel: '群聊',
      chartColor: CHART_PALETTE_SEQUENCE[1],
      bgClass: 'border-moss-border/60 bg-moss-soft text-moss-ink',
      icon: RiChatPrivateLine,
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
    icon: RiPulseLine,
  }
}

/**
 * Chart-first Audit Overview Board:
 * - Row 1: 4 MetricSparkCards (Total, Pass Rate, Denied, Pending)
 * - Row 2: 8-col Stacked Trend BarChart + 4-col Outcome DonutChart & Health Strip
 * - Row 3: 5-col Security Health Half Gauge + 7-col Source Donut, 2x2 Plane Grid & Category Bar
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

    const peakPoint = rawTrend.reduce<{ day: string; total: number }>(
      (best, p) => {
        const t = p.channel + p.done + p.blocked
        return t > best.total ? { day: p.day, total: t } : best
      },
      { day: '—', total: 0 },
    )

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
      { key: 'allowed', label: '已放行', value: allowed, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'denied', label: '已拦截', value: denied, color: CHART_PALETTE_SEQUENCE[2] },
      { key: 'slack_pending', label: '待确认', value: pending, color: CHART_PALETTE_SEQUENCE[5] },
    ]

    const deliveryCount =
      byId.get('delivery') ??
      Math.max(0, allCount - securityCount - isolationCount - patrolCount - pending)
    const rawCategories = [
      { key: 'delivery' as AuditViewFilter, label: '交付', count: deliveryCount, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'isolation' as AuditViewFilter, label: '隔离', count: isolationCount, color: CHART_PALETTE_SEQUENCE[0] },
      { key: 'security' as AuditViewFilter, label: '拦截', count: securityCount, color: CHART_PALETTE_SEQUENCE[2] },
      { key: 'patrol' as AuditViewFilter, label: '巡检', count: patrolCount, color: CHART_PALETTE_SEQUENCE[4] },
      { key: 'slack_pending' as AuditViewFilter, label: '待确认', count: pending, color: CHART_PALETTE_SEQUENCE[5] },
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
      peakPoint,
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
            <div key={i} className="larry-shimmer h-[112px] rounded-[var(--r-card)]" />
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

  const healthStatusTone =
    derived.pending > 0 ? 'amber' : derived.denied > 0 ? 'crimson' : 'moss'
  const healthStatusLabel =
    derived.pending > 0
      ? `${derived.pending} 待确认`
      : derived.denied > 0
        ? `${derived.denied} 拦截`
        : '全部放行'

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

      {/* Row 1: 4 MetricSparkCards */}
      <section aria-label="核心审计指标" className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <MetricSparkCard
          label="事件总量"
          icon={<RiFileList3Line className="size-3.5" />}
          iconTone="primary"
          value={derived.allCount}
          spark={derived.totalSpark}
          sparkMode="bar"
          sparkColor="var(--primary)"
          metaLeft={`放行 ${derived.allowed}`}
          metaRight={RANGE_LABELS[range]}
          onClick={() => onDrillDown('all')}
        />

        <MetricSparkCard
          label="放行率"
          icon={<RiCheckboxCircleLine className="size-3.5" />}
          iconTone="moss"
          value={passRateDisplay}
          spark={derived.allowedSpark}
          sparkMode="area"
          sparkColor="var(--moss)"
          metaLeft={`放行 ${derived.allowed}`}
          metaRight={`拦截 ${derived.denied}`}
          onClick={() => onDrillDown('all', { result: 'allowed' })}
        />

        <MetricSparkCard
          label="拦截"
          icon={<RiShieldFlashLine className="size-3.5" />}
          iconTone={derived.denied > 0 ? 'crimson' : 'moss'}
          value={derived.denied}
          badge={derived.denied > 0 ? '已阻断' : undefined}
          badgeTone="crimson"
          spark={derived.blockedSpark}
          sparkMode="bar"
          sparkColor={derived.denied > 0 ? 'var(--crimson)' : 'var(--border-control)'}
          metaLeft={`高危 ${derived.securityCount}`}
          metaRight={`隔离 ${derived.isolationCount}`}
          onClick={() => onDrillDown('security', { result: 'denied' })}
        />

        <MetricSparkCard
          label="待确认"
          icon={derived.pending > 0 ? <RiTimeLine className="size-3.5" /> : <RiPulseLine className="size-3.5" />}
          iconTone={derived.pending > 0 ? 'amber' : 'indigo'}
          value={derived.pending}
          badge={derived.pending > 0 ? '待批' : undefined}
          badgeTone="amber"
          spark={derived.totalSpark}
          sparkMode="area"
          sparkColor={derived.pending > 0 ? 'var(--amber)' : 'var(--indigo)'}
          metaLeft={`待批 ${derived.pending}`}
          metaRight={`巡检 ${derived.patrolCount}`}
          onClick={() => onDrillDown(derived.pending > 0 ? 'slack_pending' : 'patrol')}
        />
      </section>

      <ErrorBoundary compact resetKey={range} title="审计图表渲染异常">
        <div className="space-y-4">
          {/* Row 2: 8-Col Stacked Trend BarChart + 4-Col Outcome DonutChart */}
          <section className="grid grid-cols-1 gap-4 xl:grid-cols-12">
            <div className="flex flex-col rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5 xl:col-span-8">
              <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <RiBarChartBoxLine className="size-4 text-primary" aria-hidden="true" />
                  <h3 className="m-0 text-[14px] font-semibold text-foreground">
                    {ACTIVITY_TITLES[range]}
                  </h3>
                  {derived.peakPoint.total > 0 && (
                    <span className="hidden rounded-[var(--r-micro)] bg-primary-soft px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-primary-ink tabular-nums sm:inline-flex">
                      峰值 {derived.peakPoint.day} · {derived.peakPoint.total}
                    </span>
                  )}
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
                      name="任务交付"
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
                      name="正常放行"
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
                      name="拦截阻断"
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

            <div className="flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5 xl:col-span-4">
              <div className="flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                  <RiPieChart2Line className="size-4 text-moss" aria-hidden="true" />
                  <span>结果分布</span>
                </h3>
                <StatusPill tone="neutral" size="xs">
                  <RiLock2Line className="size-2.5" aria-hidden="true" />
                  <span>只读</span>
                </StatusPill>
              </div>

              <DonutChart
                data={derived.outcomeSlices}
                centerLabel="总事件"
                centerValue={String(derived.allCount)}
                centerSub={`放行 ${passRateDisplay}`}
                formatValue={formatDonutCount}
                height={156}
                className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
              />

              <div className="grid grid-cols-3 gap-1.5 border-t border-border pt-3">
                <MossTooltip content="audit.jsonl 文件体积">
                  <div className="flex flex-col items-center rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-1.5 text-center">
                    <span className="inline-flex items-center gap-1 font-mono text-[11.5px] font-semibold text-foreground tabular-nums">
                      <RiDatabase2Line className="size-3 text-subtle" aria-hidden="true" />
                      <span>{formatBytes(data.health.audit_bytes)}</span>
                    </span>
                    <span className="mt-0.5 text-[10px] text-subtle">日志体积</span>
                  </div>
                </MossTooltip>

                <MossTooltip content="已轮转归档份数">
                  <div className="flex flex-col items-center rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-1.5 text-center">
                    <span className="inline-flex items-center gap-1 font-mono text-[11.5px] font-semibold text-foreground tabular-nums">
                      <RiHistoryLine className="size-3 text-subtle" aria-hidden="true" />
                      <span>{data.health.rotated_files} 份</span>
                    </span>
                    <span className="mt-0.5 text-[10px] text-subtle">轮转归档</span>
                  </div>
                </MossTooltip>

                <MossTooltip content="守护进程连续运行时长">
                  <div className="flex flex-col items-center rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-1.5 text-center">
                    <span className="inline-flex items-center gap-1 font-mono text-[11.5px] font-semibold text-moss-ink tabular-nums">
                      <RiPulseLine className="size-3 text-moss" aria-hidden="true" />
                      <span>{formatCompactUptime(data.health.daemon_uptime_sec)}</span>
                    </span>
                    <span className="mt-0.5 text-[10px] text-subtle">守护在线</span>
                  </div>
                </MossTooltip>
              </div>
            </div>
          </section>

          {/* Row 3: 5-Col Security Health Half Gauge + 7-Col Source & Category Visual Breakdown */}
          <section className="grid grid-cols-1 gap-4 xl:grid-cols-12">
            {/* Left 5 cols: Security Health 180-deg Semicircle Gauge + 3 Clickable Tiles */}
            <div className="flex flex-col justify-between gap-4 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5 xl:col-span-5">
              <div className="flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                  <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
                  <span>安全健康度</span>
                </h3>
                <StatusPill tone={healthStatusTone} size="xs" dot mono>
                  {healthStatusLabel}
                </StatusPill>
              </div>

              <div className="flex flex-1 items-center justify-center py-1">
                <ActivityRings
                  variant="half"
                  palette="status"
                  size={220}
                  showTicks
                  showIndicatorDot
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
                  centerReadout={{ value: passRateDisplay, label: '放行率' }}
                  ariaLabel={`安全健康度放行率 ${passRateDisplay}`}
                />
              </div>

              <div className="grid grid-cols-3 gap-2 border-t border-border pt-3">
                <button
                  type="button"
                  onClick={() => onDrillDown('all', { result: 'allowed' })}
                  className="flex cursor-pointer flex-col items-start rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/70 px-2.5 py-2 text-left transition-colors hover:border-moss-border hover:bg-moss-soft/60"
                >
                  <span className="inline-flex items-center gap-1.5 text-[11px] text-muted-foreground">
                    <span
                      className="size-1.5 shrink-0 rounded-full"
                      style={{ backgroundColor: CHART_PALETTE_SEQUENCE[1] }}
                      aria-hidden="true"
                    />
                    <span>已放行</span>
                  </span>
                  <span className="mt-0.5 font-mono text-base font-bold text-foreground tabular-nums">
                    {derived.allowed}
                  </span>
                </button>

                <button
                  type="button"
                  onClick={() => onDrillDown('security', { result: 'denied' })}
                  className="flex cursor-pointer flex-col items-start rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/70 px-2.5 py-2 text-left transition-colors hover:border-crimson-border hover:bg-crimson-soft/60"
                >
                  <span className="inline-flex items-center gap-1.5 text-[11px] text-muted-foreground">
                    <span
                      className="size-1.5 shrink-0 rounded-full"
                      style={{ backgroundColor: CHART_PALETTE_SEQUENCE[2] }}
                      aria-hidden="true"
                    />
                    <span>已拦截</span>
                  </span>
                  <span className="mt-0.5 font-mono text-base font-bold text-crimson-ink tabular-nums">
                    {derived.denied}
                  </span>
                </button>

                <button
                  type="button"
                  onClick={() => onDrillDown('slack_pending', { result: 'slack_pending' })}
                  className="flex cursor-pointer flex-col items-start rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/70 px-2.5 py-2 text-left transition-colors hover:border-amber-border hover:bg-amber-soft/60"
                >
                  <span className="inline-flex items-center gap-1.5 text-[11px] text-muted-foreground">
                    <span
                      className="size-1.5 shrink-0 rounded-full"
                      style={{ backgroundColor: CHART_PALETTE_SEQUENCE[5] }}
                      aria-hidden="true"
                    />
                    <span>待确认</span>
                  </span>
                  <span className="mt-0.5 font-mono text-base font-bold text-amber-ink tabular-nums">
                    {derived.pending}
                  </span>
                </button>
              </div>
            </div>

            {/* Right 7 cols: Source Plane Donut + 2x2 Clickable Grid + Top Category Segmented Bar */}
            <div className="flex flex-col justify-between gap-4 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5 xl:col-span-7">
              <div className="flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                  <RiStackLine className="size-4 text-primary" aria-hidden="true" />
                  <span>来源与分类分布</span>
                </h3>
                <button
                  type="button"
                  onClick={() => onDrillDown('all')}
                  className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
                >
                  <span>明细</span>
                  <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
                </button>
              </div>

              <div className="grid grid-cols-1 items-center gap-4 lg:grid-cols-12">
                <div className="lg:col-span-7">
                  <DonutChart
                    data={derived.planeSlices}
                    centerLabel="来源总计"
                    centerValue={String(derived.planeTotal)}
                    formatValue={formatDonutCount}
                    height={148}
                    className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
                  />
                </div>

                <div className="grid grid-cols-2 gap-2 lg:col-span-5">
                  {derived.planes.map((p) => {
                    const Icon = p.icon
                    return (
                      <button
                        key={p.plane}
                        type="button"
                        onClick={() =>
                          onDrillDown('all', {
                            plane: p.plane as AuditDrillOptions['plane'],
                          })
                        }
                        className="flex cursor-pointer flex-col gap-1.5 rounded-[var(--r-control-sm)] border border-border/75 bg-surface-stage/75 px-2.5 py-2 text-left transition-colors hover:border-primary-border/65 hover:bg-primary-soft/45"
                      >
                        <div className="flex items-center justify-between gap-1">
                          <span className="inline-flex min-w-0 items-center gap-1.5">
                            <span
                              className={[
                                'inline-flex size-5 shrink-0 items-center justify-center rounded-[5px] border',
                                p.bgClass,
                              ].join(' ')}
                            >
                              <Icon className="size-3" aria-hidden="true" />
                            </span>
                            <span className="truncate text-xs font-medium text-foreground">
                              {p.shortLabel}
                            </span>
                          </span>
                          <span className="shrink-0 font-mono text-[10.5px] text-muted-foreground tabular-nums">
                            {p.pct}%
                          </span>
                        </div>

                        <div className="flex items-baseline justify-between gap-1.5">
                          <span className="font-mono text-base font-bold text-foreground tabular-nums">
                            {p.count}
                          </span>
                          <span className="h-1.5 w-10 shrink-0 overflow-hidden rounded-full bg-secondary">
                            <span
                              className="block h-full rounded-full"
                              style={{
                                width: `${Math.max(p.count > 0 ? 12 : 0, p.pct)}%`,
                                backgroundColor: p.chartColor,
                              }}
                            />
                          </span>
                        </div>
                      </button>
                    )
                  })}
                </div>
              </div>

              {/* Horizontal Segmented Bar of Top Categories */}
              <div className="space-y-2 border-t border-border pt-3.5">
                <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px]">
                  <span className="font-semibold text-muted-foreground">分类构成</span>
                  <div className="flex flex-wrap items-center gap-1.5">
                    {derived.categories.map((seg) => (
                      <button
                        key={seg.key}
                        type="button"
                        onClick={() => onDrillDown(seg.key)}
                        className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] bg-surface-stage px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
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
                    ))}
                  </div>
                </div>

                <div className="flex h-2.5 w-full gap-0.5 overflow-hidden rounded-full bg-secondary">
                  {derived.categoryTotal > 0 ? (
                    derived.categories
                      .filter((seg) => seg.count > 0)
                      .map((seg) => (
                        <MossTooltip
                          key={seg.key}
                          content={`${seg.label} · ${seg.count} 条 (${seg.pct}%)`}
                        >
                          <button
                            type="button"
                            aria-label={`${seg.label} ${seg.count} 条，占比 ${seg.pct}%`}
                            onClick={() => onDrillDown(seg.key)}
                            style={{ flexGrow: seg.count, backgroundColor: seg.color }}
                            className="h-full min-w-[6px] cursor-pointer transition-opacity duration-150 first:rounded-l-full last:rounded-r-full hover:opacity-80"
                          />
                        </MossTooltip>
                      ))
                  ) : (
                    <div className="h-full w-full bg-secondary" />
                  )}
                </div>
              </div>
            </div>
          </section>
        </div>
      </ErrorBoundary>
    </div>
  )
}
