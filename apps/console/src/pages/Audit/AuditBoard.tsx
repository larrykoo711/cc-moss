import {
  RiArrowRightSLine,
  RiBarChartBoxLine,
  RiChatPrivateLine,
  RiCheckboxCircleFill,
  RiCheckboxCircleLine,
  RiCloseCircleFill,
  RiDatabase2Line,
  RiErrorWarningFill,
  RiFileList3Line,
  RiHistoryLine,
  RiLock2Fill,
  RiLock2Line,
  RiPieChart2Line,
  RiPulseLine,
  RiRefreshLine,
  RiSendPlane2Line,
  RiShieldCheckLine,
  RiShieldFlashFill,
  RiShieldFlashLine,
  RiSparkling2Line,
  RiStackLine,
  RiTerminalBoxLine,
  RiTimeFill,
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
import {
  BoardRechartsTooltip,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  DonutChart,
  MetricSparkCard,
  MossTooltip,
  RankingBarTable,
  SpotlightBarShape,
  StatusPill,
  type RankingBarRow,
} from '../../components/larry-ui'
import { parseChartTooltipIndex } from '../../larry-ui/console/chart-primitives'
import { CHART_OUTLINE_RESET_CLASS } from '../../larry-ui/console/data-display-primitives'
import type { RankingBarColumn } from '../../larry-ui/console/ranking-bar-table'
import { api } from '../../lib/api'
import { useMossEvents } from '../../lib/sse'
import type { AuditBoardResponse, AuditRow, AuditViewFilter } from '../../lib/types'
import { planeDisplayLabel } from './AuditDetailSheet'

export type AuditBoardRange = '24h' | '7d' | '30d'

const AUDIT_BOARD_CACHE_TTL_MS = 15_000
const auditBoardCache = new Map<
  AuditBoardRange,
  { data: AuditBoardResponse; fetchedAt: number }
>()

export function readCachedAuditBoard(range: AuditBoardRange): AuditBoardResponse | null {
  const entry = auditBoardCache.get(range)
  if (!entry) return null
  if (Date.now() - entry.fetchedAt > AUDIT_BOARD_CACHE_TTL_MS) return null
  return entry.data
}

export async function prefetchAuditBoard(range: AuditBoardRange): Promise<void> {
  if (readCachedAuditBoard(range)) return
  try {
    const res = await api.getAuditBoard(range)
    auditBoardCache.set(range, { data: res, fetchedAt: Date.now() })
  } catch {
    // Non-fatal: AuditBoard will load and surface any real error on mount.
  }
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
  onSelectRow: (row: AuditRow) => void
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
  '24h': '近 24 小时审计活动',
  '7d': '近 7 天审计活动',
  '30d': '近 30 天审计活动',
}

const formatAuditCount = (v: number | string) => `${Number(v).toLocaleString()} 条`
const formatDonutCount = (v: number) => `${Math.round(v).toLocaleString()}`

const ACTOR_RANKING_COLUMNS: readonly RankingBarColumn[] = [
  {
    key: 'count',
    label: '事件',
    width: 'w-16',
    format: (v) => (v === null ? '—' : v.toLocaleString()),
  },
  {
    key: 'pct',
    label: '占比',
    width: 'w-14',
    format: (v) => (v === null ? '—' : `${v}%`),
  },
]

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  const kb = bytes / 1024
  if (kb < 1024) return `${kb.toFixed(1)} KB`
  return `${(kb / 1024).toFixed(2)} MB`
}

function formatCompactUptime(sec: number): string {
  if (!Number.isFinite(sec) || sec <= 0) return '刚启动'
  const days = Math.floor(sec / 86400)
  const hours = Math.floor((sec % 86400) / 3600)
  const mins = Math.floor((sec % 3600) / 60)
  if (days > 0) return `${days}d ${hours}h`
  if (hours > 0) return `${hours}h ${mins}m`
  return `${Math.max(1, mins)}m`
}

function formatCompactTime(raw: string): string {
  const m = raw.match(/^\d{4}-(\d{2}-\d{2})[ T](\d{2}:\d{2})/)
  if (m) return `${m[1]} ${m[2]}`
  return raw
}

function cleanActorName(raw: string): string {
  return raw.replace(/\s*主脑$/, '').trim() || raw
}

function planeStyle(plane: string): {
  color: string
  bgClass: string
  icon: typeof RiSparkling2Line
} {
  if (plane === 'Plane A') {
    return {
      color: 'var(--primary)',
      bgClass: 'border-primary-border/60 bg-primary-soft text-primary-ink',
      icon: RiSparkling2Line,
    }
  }
  if (plane === 'Plane B') {
    return {
      color: 'var(--moss)',
      bgClass: 'border-moss-border/60 bg-moss-soft text-moss-ink',
      icon: RiChatPrivateLine,
    }
  }
  if (plane === 'Plane C') {
    return {
      color: 'var(--indigo)',
      bgClass: 'border-indigo-border/60 bg-indigo-soft text-indigo-ink',
      icon: RiTerminalBoxLine,
    }
  }
  return {
    color: 'var(--subtle)',
    bgClass: 'border-border bg-surface-stage text-muted-foreground',
    icon: RiPulseLine,
  }
}

function AlertRowGlyph({ row }: Readonly<{ row: AuditRow }>) {
  if (row.category === 'isolation') {
    return (
      <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-moss-border/60 bg-moss-soft text-moss-ink">
        <RiLock2Fill className="size-3.5" aria-hidden="true" />
      </span>
    )
  }
  if (row.result === 'denied' || row.severity === 'high' || row.category === 'security') {
    return (
      <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-crimson-border/60 bg-crimson-soft text-crimson-ink">
        <RiShieldFlashFill className="size-3.5" aria-hidden="true" />
      </span>
    )
  }
  if (row.result === 'slack_pending' || row.severity === 'warn') {
    return (
      <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-amber-border/60 bg-amber-soft text-amber-ink">
        <RiErrorWarningFill className="size-3.5" aria-hidden="true" />
      </span>
    )
  }
  if (row.category === 'patrol') {
    return (
      <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-surface-stage text-muted-foreground">
        <RiPulseLine className="size-3.5" aria-hidden="true" />
      </span>
    )
  }
  return (
    <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-primary-border/40 bg-primary-soft/60 text-primary">
      <RiSendPlane2Line className="size-3.5" aria-hidden="true" />
    </span>
  )
}

function AlertResultIcon({ result, label }: Readonly<{ result: string; label: string }>) {
  if (result === 'denied') {
    return (
      <MossTooltip content={label || '已拦截'}>
        <span aria-label="已拦截" className="inline-flex shrink-0 text-crimson">
          <RiCloseCircleFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (result === 'slack_pending') {
    return (
      <MossTooltip content={label || 'Slack 待批'}>
        <span aria-label="Slack 待批" className="inline-flex shrink-0 text-amber">
          <RiTimeFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  return (
    <MossTooltip content={label || '已放行'}>
      <span aria-label="已放行" className="inline-flex shrink-0 text-moss">
        <RiCheckboxCircleFill className="size-4" aria-hidden="true" />
      </span>
    </MossTooltip>
  )
}

/**
 * C-End Taobao Commerce Audit Overview:
 * - Zero legacy verdict banners or floating toolbar rows (range/export/refresh live in Global Header)
 * - Row 1: 4 MetricSparkCards (Events, Pass Rate, Blocks & Isolation, Pending & Patrol)
 * - Row 2: 8-col Stacked Trend BarChart + 4-col Security Posture Donut & Compact Health Strip
 * - Row 3: 5-col Source Ratio & Top Actors + 7-col Interactive Recent Alerts Feed
 */
export function AuditBoard({
  range,
  refreshSeq = 0,
  refreshHandlerRef,
  onLoadingChange,
  onDrillDown,
  onSelectRow,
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
          auditBoardCache.set(range, { data: res, fetchedAt: Date.now() })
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

    const trendSum = totalSpark.reduce((a, b) => a + b, 0)
    const peakPoint = rawTrend.reduce<{ day: string; total: number }>(
      (best, p) => {
        const t = p.channel + p.done + p.blocked
        return t > best.total ? { day: p.day, total: t } : best
      },
      { day: '—', total: 0 },
    )

    const planes =
      data?.planes && data.planes.length > 0
        ? data.planes
        : [
            { plane: 'Plane A', label: '主对话', count: allCount, pct: allCount > 0 ? 100 : 0 },
            { plane: 'Plane B', label: '群聊隔离', count: isolationCount, pct: 0 },
            { plane: 'Plane C', label: '工作会话', count: 0, pct: 0 },
            { plane: 'Daemon', label: '后台服务', count: patrolCount, pct: 0 },
          ]

    // Normalize actor share percentages safely in case demo/legacy data returns >100% sum
    const rawActors = data?.top_actors ?? []
    const actorSum = rawActors.reduce((acc, a) => acc + a.count, 0)
    const topActors = rawActors.map((a) => ({
      ...a,
      actor: cleanActorName(a.actor),
      pct: actorSum > 0 ? Math.round((a.count / actorSum) * 100) : a.pct,
    }))

    const outcomeSlices = [
      { key: 'allowed', label: '已放行', value: allowed, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'denied', label: '已拦截', value: denied, color: CHART_PALETTE_SEQUENCE[2] },
      { key: 'slack_pending', label: 'Slack 待批', value: pending, color: CHART_PALETTE_SEQUENCE[5] },
    ]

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
      trendSum,
      peakPoint,
      planes,
      topActors,
      outcomeSlices,
      recentAlerts: data?.recent_alerts ?? [],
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
          <div className="larry-shimmer h-[260px] rounded-[var(--r-card)] xl:col-span-5" />
          <div className="larry-shimmer h-[260px] rounded-[var(--r-card)] xl:col-span-7" />
        </div>
      </div>
    )
  }

  if (!data) return null

  const totalBlockedAndIso = derived.securityCount + derived.isolationCount
  const passRateDisplay =
    derived.passRatePct === null
      ? '—'
      : Number.isInteger(derived.passRatePct)
        ? `${derived.passRatePct}%`
        : `${derived.passRatePct.toFixed(1)}%`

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

      {/* Row 1: 4 Taobao Commerce MetricSparkCards (1:1 visual harmony with Overview) */}
      <section aria-label="核心审计指标" className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <MetricSparkCard
          label="审计事件"
          icon={<RiFileList3Line className="size-3.5" />}
          iconTone="primary"
          value={derived.allCount}
          spark={derived.totalSpark}
          sparkMode="bar"
          sparkColor="var(--primary)"
          metaLeft={`已放行 ${derived.allowed}`}
          metaRight={RANGE_LABELS[range]}
          onClick={() => onDrillDown('all')}
        />

        <MetricSparkCard
          label="安全放行率"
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
          label="拦截与隔离"
          icon={<RiShieldFlashLine className="size-3.5" />}
          iconTone={totalBlockedAndIso > 0 ? 'crimson' : 'moss'}
          value={totalBlockedAndIso}
          badge={totalBlockedAndIso > 0 ? '需留意' : undefined}
          badgeTone="crimson"
          spark={derived.blockedSpark}
          sparkMode="bar"
          sparkColor={totalBlockedAndIso > 0 ? 'var(--crimson)' : 'var(--border-control)'}
          metaLeft={`安全拦截 ${derived.securityCount}`}
          metaRight={`群聊隔离 ${derived.isolationCount}`}
          onClick={() => onDrillDown('security')}
        />

        <MetricSparkCard
          label={derived.pending > 0 ? 'Slack 待批' : '后台巡检'}
          icon={derived.pending > 0 ? <RiTimeLine className="size-3.5" /> : <RiPulseLine className="size-3.5" />}
          iconTone={derived.pending > 0 ? 'amber' : 'indigo'}
          value={derived.pending > 0 ? derived.pending : derived.patrolCount}
          badge={derived.pending > 0 ? '待批复' : undefined}
          badgeTone="amber"
          spark={derived.totalSpark}
          sparkMode="area"
          sparkColor={derived.pending > 0 ? 'var(--amber)' : 'var(--indigo)'}
          metaLeft={`待批 ${derived.pending}`}
          metaRight={`巡检 ${derived.patrolCount}`}
          onClick={() => onDrillDown(derived.pending > 0 ? 'slack_pending' : 'patrol')}
        />
      </section>

      {/* Row 2: 8-Col Stacked Trend Chart + 4-Col Outcome Posture Donut & Health Strip */}
      <section className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        {/* Left 8 cols: Stacked Activity Trend */}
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

        {/* Right 4 cols: Outcome Donut + Quick Drill + Compact Health Footer */}
        <div className="flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5 xl:col-span-4">
          <div className="flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
              <RiPieChart2Line className="size-4 text-moss" aria-hidden="true" />
              <span>防护态势</span>
            </h3>
            <MossTooltip content="单一审批权威：仅 Slack Owner 生效，Web 控制台严格只读并自动脱敏">
              <span className="inline-flex items-center gap-1 rounded-full border border-moss-border/70 bg-moss-soft px-2 py-0.5 text-[11px] font-medium text-moss-ink">
                <RiLock2Line className="size-3" aria-hidden="true" />
                <span>纯只读</span>
              </span>
            </MossTooltip>
          </div>

          <DonutChart
            data={derived.outcomeSlices}
            centerLabel={`放行率 ${passRateDisplay}`}
            formatValue={formatDonutCount}
            height={148}
            className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
          />

          <div className="grid grid-cols-3 gap-1.5">
            <button
              type="button"
              onClick={() => onDrillDown('all', { result: 'allowed' })}
              className="flex cursor-pointer items-center justify-between gap-1 rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/70 px-2 py-1 text-[11px] transition-colors hover:border-moss-border hover:bg-moss-soft/60"
            >
              <span className="truncate text-muted-foreground">已放行</span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {derived.allowed}
              </span>
            </button>
            <button
              type="button"
              onClick={() => onDrillDown('all', { result: 'denied' })}
              className="flex cursor-pointer items-center justify-between gap-1 rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/70 px-2 py-1 text-[11px] transition-colors hover:border-crimson-border hover:bg-crimson-soft/60"
            >
              <span className="truncate text-muted-foreground">已拦截</span>
              <span className="font-mono font-semibold text-crimson-ink tabular-nums">
                {derived.denied}
              </span>
            </button>
            <button
              type="button"
              onClick={() => onDrillDown('slack_pending', { result: 'slack_pending' })}
              className="flex cursor-pointer items-center justify-between gap-1 rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/70 px-2 py-1 text-[11px] transition-colors hover:border-amber-border hover:bg-amber-soft/60"
            >
              <span className="truncate text-muted-foreground">待批复</span>
              <span className="font-mono font-semibold text-amber-ink tabular-nums">
                {derived.pending}
              </span>
            </button>
          </div>

          {/* Compact 3-Metric Audit Log Health Strip */}
          <div className="grid grid-cols-3 gap-1.5 border-t border-border pt-3">
            <MossTooltip content="当前 audit.jsonl 日志文件体积">
              <div className="flex flex-col items-center rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-1.5 text-center">
                <span className="inline-flex items-center gap-1 font-mono text-[11.5px] font-semibold text-foreground tabular-nums">
                  <RiDatabase2Line className="size-3 text-subtle" aria-hidden="true" />
                  <span>{formatBytes(data.health.audit_bytes)}</span>
                </span>
                <span className="mt-0.5 text-[10px] text-subtle">日志体积</span>
              </div>
            </MossTooltip>

            <MossTooltip content="已轮转归档的 audit.jsonl.1 份数">
              <div className="flex flex-col items-center rounded-[var(--r-control-sm)] bg-surface-stage px-1.5 py-1.5 text-center">
                <span className="inline-flex items-center gap-1 font-mono text-[11.5px] font-semibold text-foreground tabular-nums">
                  <RiHistoryLine className="size-3 text-subtle" aria-hidden="true" />
                  <span>{data.health.rotated_files} 份</span>
                </span>
                <span className="mt-0.5 text-[10px] text-subtle">轮转归档</span>
              </div>
            </MossTooltip>

            <MossTooltip content="本地守护进程连续运行时长">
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

      {/* Row 3: 5-Col Source & Actor Breakdown + 7-Col Interactive Recent Alerts Feed */}
      <section className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        {/* Left 5 cols: Source Ratio Bar + Top Actors */}
        <div className="flex flex-col gap-4 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5 xl:col-span-5">
          {/* Source Distribution */}
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                <RiStackLine className="size-4 text-primary" aria-hidden="true" />
                <span>来源分布</span>
              </h3>
              <span className="font-mono text-[11px] text-subtle tabular-nums">
                共 {derived.allCount} 条
              </span>
            </div>

            {/* Stacked Horizontal Ratio Bar */}
            <div className="flex h-2 w-full overflow-hidden rounded-full bg-secondary">
              {derived.allCount > 0 ? (
                derived.planes
                  .filter((p) => p.count > 0)
                  .map((p) => {
                    const st = planeStyle(p.plane)
                    const widthPct = Math.max(4, (p.count / derived.allCount) * 100)
                    return (
                      <MossTooltip key={p.plane} content={`${p.label}：${p.count} 条 (${p.pct}%)`}>
                        <div
                          className="h-full first:rounded-l-full last:rounded-r-full"
                          style={{ width: `${widthPct}%`, backgroundColor: st.color }}
                        />
                      </MossTooltip>
                    )
                  })
              ) : (
                <div className="h-full w-full bg-secondary" />
              )}
            </div>

            {/* 2x2 Clickable Source Tiles */}
            <div className="grid grid-cols-2 gap-2">
              {derived.planes.map((p) => {
                const st = planeStyle(p.plane)
                const Icon = st.icon
                return (
                  <button
                    key={p.plane}
                    type="button"
                    onClick={() =>
                      onDrillDown('all', {
                        plane: p.plane as AuditDrillOptions['plane'],
                      })
                    }
                    className="flex cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border/70 bg-surface-stage/80 px-2.5 py-2 text-left transition-colors hover:border-primary-border/60 hover:bg-primary-soft/40"
                  >
                    <span className="inline-flex min-w-0 items-center gap-2">
                      <span
                        className={[
                          'inline-flex size-6 shrink-0 items-center justify-center rounded-[5px] border',
                          st.bgClass,
                        ].join(' ')}
                      >
                        <Icon className="size-3.5" aria-hidden="true" />
                      </span>
                      <span className="truncate text-xs font-medium text-foreground">{p.label}</span>
                    </span>
                    <span className="shrink-0 font-mono text-xs font-semibold text-foreground tabular-nums">
                      {p.count}
                    </span>
                  </button>
                )
              })}
            </div>
          </div>

          {/* Top Actors (larry-ui RankingBarTable with row-click drilldown) */}
          <div className="border-t border-border pt-3.5">
            {derived.topActors.length === 0 ? (
              <div className="py-4 text-center text-xs text-muted-foreground">
                当前窗口暂无操作记录
              </div>
            ) : (
              <RankingBarTable
                title="活跃操作者"
                subtitle={`${RANGE_LABELS[range]}内审计事件排行，点击行下钻对应操作记录`}
                labelHeader="操作者"
                shareKey="count"
                podium
                totals={false}
                initialVisibleCount={6}
                columns={ACTOR_RANKING_COLUMNS}
                rows={derived.topActors.map((item): RankingBarRow => {
                  const st = planeStyle(item.plane ?? 'Plane A')
                  const Icon = st.icon
                  return {
                    key: item.actor,
                    label: item.actor,
                    count: item.count,
                    pct: item.pct,
                    plane: item.plane,
                    icon: (
                      <span
                        className={[
                          'inline-flex size-5 shrink-0 items-center justify-center rounded-[5px] border',
                          st.bgClass,
                        ].join(' ')}
                      >
                        <Icon className="size-3" aria-hidden="true" />
                      </span>
                    ),
                  }
                })}
                onRowClick={(row) => {
                  const rowPlane =
                    typeof row.plane === 'string'
                      ? (row.plane as AuditDrillOptions['plane'])
                      : undefined
                  onDrillDown('all', {
                    plane: rowPlane,
                    actor: row.label,
                  })
                }}
                className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
              />
            )}
          </div>
        </div>

        {/* Right 7 cols: Interactive High-Priority & Recent Events Feed */}
        <div className="flex flex-col rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5 xl:col-span-7">
          <div className="mb-3 flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <RiShieldCheckLine className="size-4 text-primary" aria-hidden="true" />
              <h3 className="m-0 text-[14px] font-semibold text-foreground">重点关注与近期动态</h3>
              {derived.denied + derived.pending > 0 && (
                <StatusPill
                  tone={derived.pending > 0 ? 'amber' : 'crimson'}
                  size="xs"
                  mono
                >
                  {derived.denied + derived.pending} 项告警
                </StatusPill>
              )}
            </div>

            <button
              type="button"
              onClick={() => onDrillDown('all')}
              className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-2 py-1 text-xs font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
            >
              <span>全部记录</span>
              <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
            </button>
          </div>

          {derived.recentAlerts.length === 0 ? (
            <div className="flex flex-1 flex-col items-center justify-center gap-2 rounded-[var(--r-control)] bg-surface-stage/70 px-4 py-10 text-center">
              <span className="inline-flex size-9 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
                <RiShieldCheckLine className="size-4.5" aria-hidden="true" />
              </span>
              <div className="text-xs font-semibold text-foreground">当前窗口安全平稳</div>
              <p className="m-0 text-[11.5px] text-muted-foreground">
                未出现高危拦截或越界访问，可切换 30 天窗口或进入审计记录查看完整历史。
              </p>
            </div>
          ) : (
            <div>
              {derived.recentAlerts.map((row) => (
                <div
                  key={row.id}
                  className="border-b border-border/70 py-1 first:pt-0 last:border-b-0 last:pb-0"
                >
                  <button
                    type="button"
                    onClick={() => onSelectRow(row)}
                    className="group flex w-full cursor-pointer items-center gap-3 rounded-[var(--r-control-sm)] px-2 py-2 text-left transition-colors hover:bg-primary-soft/70"
                  >
                    <AlertRowGlyph row={row} />

                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-[13px] font-semibold text-foreground group-hover:text-primary-ink">
                          {row.action}
                        </span>
                      </div>
                      <div className="mt-0.5 flex items-center gap-1.5 truncate text-[11.5px] text-muted-foreground">
                        <span className="font-medium text-foreground/80">
                          {cleanActorName(row.actor)}
                        </span>
                        <span aria-hidden="true">·</span>
                        <span>{planeDisplayLabel(row.plane)}</span>
                        {row.target && (
                          <>
                            <span aria-hidden="true">·</span>
                            <span className="truncate font-mono text-[11px] text-subtle">
                              {row.target}
                            </span>
                          </>
                        )}
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-2.5">
                      <span className="hidden font-mono text-[11px] text-subtle tabular-nums sm:inline">
                        {formatCompactTime(row.at)}
                      </span>
                      <AlertResultIcon result={row.result} label={row.result_label} />
                    </div>
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </section>
    </div>
  )
}
