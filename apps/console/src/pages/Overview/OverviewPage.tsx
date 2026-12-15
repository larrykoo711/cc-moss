import {
  RiAlertLine,
  RiArrowRightSLine,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiFileTextLine,
  RiFireFill,
  RiKanbanView2,
  RiMoonClearLine,
  RiPauseCircleLine,
  RiPulseLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiShieldLine,
  RiSparkling2Line,
  RiStethoscopeLine,
  RiTerminalBoxLine,
  RiTimeFill,
  RiTimeLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  Bar,
  BarChart,
  CartesianGrid,
  ReferenceArea,
  ReferenceLine,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts'
import { AgentIcon } from '../../components/AgentIcon'
import { ErrorBoundary } from '../../components/ErrorBoundary'
import { usePageChrome } from '../../components/HeaderSlotContext'
import {
  BoardRechartsTooltip,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  DetailSheet,
  MetricSparkCard,
  MossTooltip,
  PopConfirm,
  SpotlightBarShape,
  StatusPill,
  useDashboardRefresh,
} from '../../components/larry-ui'
import { parseChartTooltipIndex } from '../../larry-ui/console/chart-primitives'
import { CHART_OUTLINE_RESET_CLASS } from '../../larry-ui/console/data-display-primitives'
import { api } from '../../lib/api'
import { notify } from '../../lib/notify'
import { useActionCooldown } from '../../lib/useActionCooldown'
import type {
  AuditRow,
  OverviewClone,
  OverviewRecentAudit,
  OverviewResponse,
  OverviewSignal,
  SignalHealth,
} from '../../lib/types'
import { AuditDetailSheet, planeDisplayLabel } from '../Audit/AuditDetailSheet'
import { MossSignalMap } from './MossSignalMap'

export interface OverviewPageProps {
  data: OverviewResponse | null
  loading: boolean
  error: string | null
  stepUpSec: number | null
  livePendingCount?: number
  onRefresh: () => void | Promise<unknown>
  onNavigate: (href: string) => void
}

const TREND_SERIES = [
  { key: 'done', label: '任务交差', color: CHART_PALETTE_SEQUENCE[1] },
  { key: 'channel', label: '群聊隔离', color: CHART_PALETTE_SEQUENCE[0] },
  { key: 'blocked', label: '安全拦截', color: CHART_PALETTE_SEQUENCE[2] },
] as const

type TrendSeriesKey = (typeof TREND_SERIES)[number]['key']

const RHYTHM_TICKS = ['00:00', '06:00', '12:00', '18:00', '23:00']
const AUDIT_ROW_CACHE_TTL_MS = 60_000
const AUDIT_ROW_CACHE_MAX_ENTRIES = 50

function formatTrendCountValue(val: number | string): string {
  return `${val} 次`
}

function formatRhythmHourLabel(label: string | number): string {
  const raw = String(label)
  const hourNum = Number.parseInt(raw.slice(0, 2), 10)
  if (Number.isNaN(hourNum)) return raw
  const hh = String(hourNum).padStart(2, '0')
  const isQuiet = hourNum < 8 || hourNum >= 23
  return isQuiet ? `${hh}:00–${hh}:59 · 夜间静默` : `${hh}:00–${hh}:59`
}

function formatRhythmCountValue(val: number | string): string {
  return `${val} 次活跃`
}

function healthBannerMeta(health: SignalHealth): {
  title: string
  tone: 'moss' | 'amber' | 'crimson' | 'neutral'
  boxClass: string
  iconClass: string
} {
  if (health === 'err') {
    return {
      title: '节点运行异常',
      tone: 'crimson',
      boxClass: 'border-crimson-border bg-crimson-soft text-crimson-ink',
      iconClass: 'text-crimson',
    }
  }
  if (health === 'warn') {
    return {
      title: '节点待关注',
      tone: 'amber',
      boxClass: 'border-amber-border bg-amber-soft text-amber-ink',
      iconClass: 'text-amber',
    }
  }
  if (health === 'off') {
    return {
      title: '节点未启用',
      tone: 'neutral',
      boxClass: 'border-border bg-surface-stage text-muted-foreground',
      iconClass: 'text-subtle',
    }
  }
  return {
    title: '节点在线健康',
    tone: 'moss',
    boxClass: 'border-moss-border bg-moss-soft text-moss-ink',
    iconClass: 'text-moss',
  }
}

function HealthToneIcon({ health, className }: Readonly<{ health: SignalHealth; className?: string }>) {
  if (health === 'err') return <RiCloseCircleFill className={className} aria-hidden="true" />
  if (health === 'warn') return <RiAlertLine className={className} aria-hidden="true" />
  if (health === 'off') return <RiPauseCircleLine className={className} aria-hidden="true" />
  return <RiCheckboxCircleFill className={className} aria-hidden="true" />
}

function matchStationClones(station: OverviewSignal, clones: readonly OverviewClone[]): OverviewClone[] {
  if (station.id === 'plane-b') {
    return clones.filter((c) => c.agent === 'channel' || c.status === 'warm_pool')
  }
  if (station.id === 'plane-c') {
    return clones.filter((c) => c.agent !== 'channel' && c.status !== 'warm_pool')
  }
  return []
}

function matchStationAudits(
  station: OverviewSignal,
  audits: readonly OverviewRecentAudit[],
): OverviewRecentAudit[] {
  const id = station.id.toLowerCase()
  const filtered = audits.filter((item) => {
    const plane = item.plane.toLowerCase()
    if (id === 'slack') return item.result === 'slack_pending' || plane.includes('slack') || plane.includes('a')
    if (id === 'plane-a') return plane.includes('a') || item.result === 'slack_pending'
    if (id === 'patrol') return plane.includes('patrol') || plane.includes('daemon')
    if (id === 'audit') return true
    return plane.includes(id)
  })
  return (filtered.length > 0 ? filtered : audits).slice(0, 4)
}

function CloneStatusGlyph({ status, label }: Readonly<{ status: string; label: string }>) {
  if (status === 'waiting') {
    return (
      <StatusPill tone="amber" size="xs" dot pulse>
        {label || '等你确认'}
      </StatusPill>
    )
  }
  if (status === 'running') {
    return (
      <StatusPill tone="primary" size="xs" dot pulse>
        {label || '忙碌'}
      </StatusPill>
    )
  }
  if (status === 'warm_pool') {
    return (
      <MossTooltip content={`群聊隔离温池 · ${label}`}>
        <StatusPill tone="moss" size="xs" dot mono>
          <RiFireFill className="size-2.5" aria-hidden="true" />
          <span>{label.replace(/^剩\s*/, '')}</span>
        </StatusPill>
      </MossTooltip>
    )
  }
  return (
    <StatusPill tone="neutral" size="xs" dot>
      {label || '待命'}
    </StatusPill>
  )
}

function AuditStatusGlyph({ result, label }: Readonly<{ result: string; label: string }>) {
  if (result === 'denied') {
    return (
      <MossTooltip content={label || '已拦截'}>
        <span aria-label={label || '已拦截'} className="inline-flex shrink-0 text-crimson">
          <RiCloseCircleFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (result === 'slack_pending') {
    return (
      <MossTooltip content={label || 'Slack 待批'}>
        <span aria-label={label || 'Slack 待批'} className="inline-flex shrink-0 text-amber">
          <RiTimeFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  return (
    <MossTooltip content={label || '已放行'}>
      <span aria-label={label || '已放行'} className="inline-flex shrink-0 text-moss">
        <RiCheckboxCircleFill className="size-4" aria-hidden="true" />
      </span>
    </MossTooltip>
  )
}

function buildOptimisticAuditRow(item: OverviewRecentAudit): AuditRow {
  return {
    id: item.id,
    at: item.at,
    actor: planeDisplayLabel(item.plane),
    actor_type: '',
    plane: item.plane,
    severity:
      item.result === 'denied' ? 'high' : item.result === 'slack_pending' ? 'warn' : 'info',
    category: 'security',
    category_label: '安全动态',
    action: item.title,
    target: '—',
    result: item.result,
    result_label: item.result_label,
    channel: planeDisplayLabel(item.plane),
    slot: '—',
    explanation: '正在加载完整审计上下文…',
    kv: [],
    raw: { id: item.id, at: item.at, plane: item.plane, title: item.title, result: item.result },
  }
}

export function OverviewPage({
  data,
  loading,
  error,
  stepUpSec,
  livePendingCount,
  onRefresh,
  onNavigate,
}: Readonly<OverviewPageProps>) {
  usePageChrome({ layoutMode: 'scroll', contentMaxWidth: 'full', contentPadding: 'comfortable' })
  useDashboardRefresh(() => onRefresh(), { mode: 'auto', label: '刷新运行概览' })

  const [selectedStation, setSelectedStation] = useState<OverviewSignal | null>(null)
  const [selectedAuditRow, setSelectedAuditRow] = useState<AuditRow | null>(null)
  const auditRowCacheRef = useRef<Map<string, { row: AuditRow; fetchedAt: number }>>(new Map())
  const auditFetchAbortRef = useRef<AbortController | null>(null)
  const diagnoseCooldown = useActionCooldown(
    `overview-diagnose:${selectedStation?.id ?? 'none'}`,
    45,
  )
  const [trendHoveredIndex, setTrendHoveredIndex] = useState<number | null>(null)
  const [hoveredSeries, setHoveredSeries] = useState<TrendSeriesKey | null>(null)
  const [pinnedSeries, setPinnedSeries] = useState<TrendSeriesKey | null>(null)
  const focusedSeries = hoveredSeries ?? pinnedSeries
  const [rhythmHoveredIndex, setRhythmHoveredIndex] = useState<number | null>(null)
  const [currentHourTick, setCurrentHourTick] = useState<string>(
    () => `${String(new Date().getHours()).padStart(2, '0')}:00`,
  )

  useEffect(() => {
    const timer = window.setInterval(() => {
      setCurrentHourTick(`${String(new Date().getHours()).padStart(2, '0')}:00`)
    }, 60_000)
    return () => window.clearInterval(timer)
  }, [])

  // Pre-compute top visible stacked segment per day for SpotlightBarShape adaptive top corners
  const trendChartData = useMemo(() => {
    const raw = data?.trend_7d ?? []
    return raw.map((pt) => {
      const top: TrendSeriesKey =
        pt.blocked > 0 ? 'blocked' : pt.channel > 0 ? 'channel' : 'done'
      return {
        ...pt,
        __top: top,
      }
    })
  }, [data?.trend_7d])

  const rhythmChartData = useMemo(() => {
    const arr = data?.rhythm_24h ?? []
    return Array.from({ length: 24 }, (_, hour) => ({
      hour: `${String(hour).padStart(2, '0')}:00`,
      count: arr[hour] ?? 0,
      isQuiet: hour < 8 || hour >= 23,
    }))
  }, [data?.rhythm_24h])

  useEffect(() => {
    return () => {
      auditFetchAbortRef.current?.abort()
    }
  }, [])

  const handleOpenAuditInline = useCallback((item: OverviewRecentAudit) => {
    const cache = auditRowCacheRef.current
    const cached = cache.get(item.id)
    const now = Date.now()
    if (cached) {
      if (now - cached.fetchedAt <= AUDIT_ROW_CACHE_TTL_MS) {
        // Refresh LRU position so active entries stay warm.
        cache.delete(item.id)
        cache.set(item.id, cached)
        setSelectedAuditRow(cached.row)
        return
      }
      cache.delete(item.id)
    }
    setSelectedAuditRow(buildOptimisticAuditRow(item))
    auditFetchAbortRef.current?.abort()
    const ctrl = new AbortController()
    auditFetchAbortRef.current = ctrl
    void api
      .getAuditById(item.id, ctrl.signal)
      .then((full) => {
        if (ctrl.signal.aborted || !full) return
        const fetchedAt = Date.now()
        // Prune expired entries first, then enforce max-entry LRU cap.
        for (const [key, entry] of cache) {
          if (fetchedAt - entry.fetchedAt > AUDIT_ROW_CACHE_TTL_MS) {
            cache.delete(key)
          }
        }
        cache.delete(item.id)
        while (cache.size >= AUDIT_ROW_CACHE_MAX_ENTRIES) {
          const oldestKey = cache.keys().next().value
          if (oldestKey === undefined) break
          cache.delete(oldestKey)
        }
        cache.set(item.id, { row: full, fetchedAt })
        setSelectedAuditRow((curr) => (curr && curr.id === item.id ? full : curr))
      })
      .catch(() => {
        // Keep optimistic summary row if full fetch is unavailable.
      })
  }, [])

  const handleDiagnoseStation = useCallback(async (station: OverviewSignal) => {
    try {
      const res = await api.dispatchOverviewDiagnose(station.id, station.name)
      diagnoseCooldown.trigger()
      notify.success(`已派发「${station.name}」诊断任务`, {
        description: res.message || `已交由 ${res.bot_name || '分身'} 检查节点状态并回报结论`,
      })
    } catch (err) {
      notify.error('派发节点诊断失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
      throw err
    }
  }, [diagnoseCooldown])

  if (error && !data) {
    return (
      <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-6 text-sm text-crimson-ink">
        <div className="font-semibold">无法连接本地控制台后端</div>
        <p className="mt-1.5 text-xs opacity-90">{error}</p>
        <button
          type="button"
          onClick={onRefresh}
          className="mt-4 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-card px-3 py-1.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重新加载</span>
        </button>
      </div>
    )
  }

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-28 rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-3">
          <div className="larry-shimmer h-80 rounded-[var(--r-card)] xl:col-span-2" />
          <div className="larry-shimmer h-80 rounded-[var(--r-card)]" />
        </div>
      </div>
    )
  }

  if (!data) return null

  const effectivePendingCount = livePendingCount ?? data.kpis.slack_pending.value
  const livePendingBadge =
    effectivePendingCount > 0 && stepUpSec !== null && stepUpSec > 0
      ? `${stepUpSec}s`
      : effectivePendingCount > 0
        ? data.kpis.slack_pending.badge
        : undefined
  const memoryAlertBadge =
    data.kpis.memory_health.badge === '配额告警' ? '配额告警' : undefined

  const todoCounts = data.todo_counts
  const todoTotal = todoCounts ? Math.max(0, todoCounts.total) : 0
  const todoDonePct =
    todoCounts && todoTotal > 0 ? Math.round((todoCounts.done / todoTotal) * 100) : 0

  const stationBanner = selectedStation ? healthBannerMeta(selectedStation.health) : null
  const stationIsAlert =
    selectedStation !== null &&
    (selectedStation.health === 'warn' || selectedStation.health === 'err')
  const stationIsPlaneClones =
    selectedStation !== null &&
    (selectedStation.id === 'plane-b' || selectedStation.id === 'plane-c')
  const stationClones =
    selectedStation && stationIsPlaneClones ? matchStationClones(selectedStation, data.clones) : []
  const stationAudits =
    selectedStation && !stationIsPlaneClones
      ? matchStationAudits(selectedStation, data.recent_audit)
      : []

  return (
    <div className="space-y-4">
      {/* 4 MetricSparkCards with crisp semantic icons */}
      <section aria-label="核心运行指标" className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <MetricSparkCard
          label="在忙会话"
          icon={<RiTerminalBoxLine className="size-3.5" />}
          iconTone="moss"
          value={data.kpis.active_clones.value}
          spark={data.kpis.active_clones.spark}
          sparkMode="bar"
          sparkColor="var(--moss)"
          metaLeft={data.kpis.active_clones.meta_left}
          metaRight={data.kpis.active_clones.meta_right}
          onClick={() => onNavigate('/todos')}
        />

        <MetricSparkCard
          label="进行中任务"
          icon={<RiKanbanView2 className="size-3.5" />}
          iconTone="primary"
          value={data.kpis.todos_doing.value}
          spark={data.kpis.todos_doing.spark}
          sparkMode="bar"
          sparkColor="var(--primary)"
          metaLeft={data.kpis.todos_doing.meta_left}
          metaRight={data.kpis.todos_doing.meta_right}
          onClick={() => onNavigate('/todos')}
        />

        <MetricSparkCard
          label="Slack 待批"
          icon={<RiShieldCheckLine className="size-3.5" />}
          iconTone={
            data.slack_enabled === false
              ? 'neutral'
              : effectivePendingCount > 0
                ? 'amber'
                : 'moss'
          }
          value={effectivePendingCount}
          badge={
            data.slack_enabled === false && effectivePendingCount === 0
              ? '未接入'
              : livePendingBadge
          }
          badgeTone={
            data.slack_enabled === false && effectivePendingCount === 0 ? 'neutral' : 'amber'
          }
          badgeMono={data.slack_enabled !== false || effectivePendingCount > 0}
          alert={effectivePendingCount > 0}
          valueTone={effectivePendingCount > 0 ? 'amber' : 'default'}
          spark={data.kpis.slack_pending.spark}
          sparkMode="bar"
          sparkColor={data.slack_enabled === false ? 'var(--border-control)' : 'var(--amber)'}
          metaLeft={data.kpis.slack_pending.meta_left}
          metaRight={data.kpis.slack_pending.meta_right}
          onClick={() => onNavigate('/audit?view=slack_pending')}
        />

        <MetricSparkCard
          label="索引覆盖率"
          icon={<RiSparkling2Line className="size-3.5" />}
          iconTone="moss"
          value={`${data.kpis.memory_health.cache_hit_pct.toFixed(1)}%`}
          badge={memoryAlertBadge}
          badgeTone="amber"
          spark={data.kpis.memory_health.spark}
          sparkMode="area"
          sparkColor="var(--moss)"
          metaLeft={`MEMORY ${data.kpis.memory_health.memory_pct}%`}
          metaRight={`USER ${data.kpis.memory_health.user_pct}%`}
          onClick={() => onNavigate('/knowledge')}
        />
      </section>

      {/* 2:1 Asymmetric Main Stage */}
      <section className="grid grid-cols-1 items-start gap-4 xl:grid-cols-3">
        {/* Left 2/3 Column */}
        <div className="space-y-4 xl:col-span-2">
          <MossSignalMap
            signals={data.signals}
            hubs={data.hubs}
            onSelectStation={setSelectedStation}
            onNavigateHub={(hub) => onNavigate(hub === 'tasks' ? '/todos' : '/audit')}
          />

          {/* 7-Day Activity Stacked BarChart + Interactive 24h Rhythm BarChart */}
          <ErrorBoundary compact title="活跃图表渲染异常">
            <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                <RiTimeLine className="size-4 text-primary" aria-hidden="true" />
                <span>近 7 天活跃</span>
              </h3>
              <div className="flex flex-wrap items-center gap-1.5 text-[11.5px] text-muted-foreground">
                {TREND_SERIES.map((series) => {
                  const isPinned = pinnedSeries === series.key
                  const isActive = focusedSeries === series.key
                  const isDimmed = focusedSeries !== null && !isActive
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
                      style={{ opacity: isDimmed ? 0.42 : 1 }}
                      className={[
                        'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] px-1.5 py-0.5 transition-[background-color,opacity,color] duration-150',
                        isActive ? 'bg-muted text-foreground font-medium' : 'hover:bg-muted/60',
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

            <div className={`h-[196px] w-full ${CHART_OUTLINE_RESET_CLASS}`}>
              <ResponsiveContainer width="100%" height="100%">
                <BarChart
                  data={trendChartData}
                  margin={{ top: 8, right: 6, left: -24, bottom: 0 }}
                  barCategoryGap="26%"
                  onMouseMove={(state) => {
                    const idx = parseChartTooltipIndex(
                      state?.activeTooltipIndex,
                      trendChartData.length,
                    )
                    setTrendHoveredIndex(idx)
                  }}
                  onMouseLeave={() => setTrendHoveredIndex(null)}
                >
                  <CartesianGrid
                    vertical={false}
                    stroke="var(--border)"
                    strokeDasharray="3 3"
                  />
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
                        formatValue={formatTrendCountValue}
                        showTotal
                        totalLabel="当日合计"
                        focusedKey={focusedSeries}
                      />
                    }
                  />
                  <Bar
                    dataKey="done"
                    name="任务交差"
                    stackId="activity"
                    fill={CHART_PALETTE_SEQUENCE[1]}
                    maxBarSize={32}
                    isAnimationActive={false}
                    shape={
                      <SpotlightBarShape
                        color={CHART_PALETTE_SEQUENCE[1]}
                        hoveredIndex={trendHoveredIndex}
                        stacked
                        seriesKey="done"
                        seriesDimmed={focusedSeries !== null && focusedSeries !== 'done'}
                      />
                    }
                  />
                  <Bar
                    dataKey="channel"
                    name="群聊隔离"
                    stackId="activity"
                    fill={CHART_PALETTE_SEQUENCE[0]}
                    maxBarSize={32}
                    isAnimationActive={false}
                    shape={
                      <SpotlightBarShape
                        color={CHART_PALETTE_SEQUENCE[0]}
                        hoveredIndex={trendHoveredIndex}
                        stacked
                        seriesKey="channel"
                        seriesDimmed={focusedSeries !== null && focusedSeries !== 'channel'}
                      />
                    }
                  />
                  <Bar
                    dataKey="blocked"
                    name="安全拦截"
                    stackId="activity"
                    fill={CHART_PALETTE_SEQUENCE[2]}
                    maxBarSize={32}
                    isAnimationActive={false}
                    shape={
                      <SpotlightBarShape
                        color={CHART_PALETTE_SEQUENCE[2]}
                        hoveredIndex={trendHoveredIndex}
                        stacked
                        seriesKey="blocked"
                        seriesDimmed={focusedSeries !== null && focusedSeries !== 'blocked'}
                      />
                    }
                  />
                </BarChart>
              </ResponsiveContainer>
            </div>

            {/* Interactive 24h Circadian Rhythm Recharts BarChart */}
            <div className="mt-4 space-y-2 border-t border-border pt-3.5">
              <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-muted-foreground">
                <span className="inline-flex items-center gap-1.5">
                  <RiMoonClearLine className="size-3.5 text-subtle" aria-hidden="true" />
                  <span>24h 节律 · 23:00–08:00 夜间静默</span>
                </span>
                <span className="font-mono text-[11px] text-foreground">09:00 晨报 · 18:30 晚报</span>
              </div>

              <div
                className={`h-[88px] w-full rounded-[8px] border border-border bg-surface-stage px-1.5 pt-2 pb-0.5 ${CHART_OUTLINE_RESET_CLASS}`}
              >
                <ResponsiveContainer width="100%" height="100%">
                  <BarChart
                    data={rhythmChartData}
                    margin={{ top: 4, right: 6, left: 6, bottom: 0 }}
                    barCategoryGap="22%"
                    onMouseMove={(state) => {
                      const idx = parseChartTooltipIndex(
                        state?.activeTooltipIndex,
                        rhythmChartData.length,
                      )
                      setRhythmHoveredIndex(idx)
                    }}
                    onMouseLeave={() => setRhythmHoveredIndex(null)}
                  >
                    <ReferenceArea
                      x1="00:00"
                      x2="07:00"
                      fill="var(--foreground)"
                      fillOpacity={0.05}
                      ifOverflow="extendDomain"
                    />
                    <ReferenceArea
                      x1="23:00"
                      x2="23:00"
                      fill="var(--foreground)"
                      fillOpacity={0.05}
                      ifOverflow="extendDomain"
                    />
                    <ReferenceLine
                      x={currentHourTick}
                      stroke="var(--primary)"
                      strokeWidth={1.5}
                      strokeDasharray="2 2"
                    />
                    <XAxis
                      dataKey="hour"
                      ticks={RHYTHM_TICKS}
                      axisLine={false}
                      tickLine={false}
                      interval={0}
                      tick={{ fill: 'var(--subtle)', fontSize: 10 }}
                    />
                    <Tooltip
                      cursor={false}
                      offset={12}
                      {...CHART_TOOLTIP_MOTION}
                      content={
                        <BoardRechartsTooltip
                          formatLabel={formatRhythmHourLabel}
                          formatValue={formatRhythmCountValue}
                        />
                      }
                    />
                    <Bar
                      dataKey="count"
                      name="节律活跃"
                      fill={CHART_PALETTE_SEQUENCE[5]}
                      maxBarSize={14}
                      isAnimationActive={false}
                      shape={
                        <SpotlightBarShape
                          color={CHART_PALETTE_SEQUENCE[5]}
                          hoveredIndex={rhythmHoveredIndex}
                          maxRadius={4}
                        />
                      }
                    />
                  </BarChart>
                </ResponsiveContainer>
              </div>
            </div>
            </div>
          </ErrorBoundary>
        </div>

        {/* Right 1/3 Rail */}
        <div className="space-y-4">
          {/* Busy-Only Working Sessions */}
          {data.clones.length === 0 ? (
            <div className="flex items-center justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card px-4 py-3 shadow-[var(--shadow-card)]">
              <div className="flex items-center gap-2 text-[13px] font-semibold text-foreground">
                <RiTerminalBoxLine className="size-4 text-moss" aria-hidden="true" />
                <span>在忙会话</span>
              </div>
              <span className="text-xs text-muted-foreground">当前全部空闲待命</span>
            </div>
          ) : (
            <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
              <div className="mb-2.5 flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
                  <RiTerminalBoxLine className="size-4 text-moss" aria-hidden="true" />
                  <span>在忙会话</span>
                </h3>
                <StatusPill tone="moss" size="xs" dot mono>
                  {data.clones.length}
                </StatusPill>
              </div>

              <div>
                {data.clones.map((clone) => (
                  <div
                    key={clone.slot}
                    className="border-b border-border/70 py-1 first:pt-0 last:border-b-0 last:pb-0"
                  >
                    <button
                      type="button"
                      onClick={() => {
                        const target =
                          data.signals.find((s) =>
                            clone.agent === 'channel' ? s.id === 'plane-b' : s.id === 'plane-c',
                          ) ?? data.signals[0]
                        if (target) setSelectedStation(target)
                      }}
                      className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-2 py-2 text-left transition-colors hover:bg-primary-soft/70"
                    >
                      <div className="flex min-w-0 items-center gap-2.5">
                        <AgentIcon agent={clone.agent} size="sm" />
                        <div className="min-w-0">
                          <div className="truncate font-mono text-[13px] font-semibold text-foreground">
                            {clone.slot}
                          </div>
                          <div className="mt-0.5 truncate text-[11.5px] text-muted-foreground">
                            {clone.subtitle}
                          </div>
                        </div>
                      </div>
                      <CloneStatusGlyph status={clone.status} label={clone.status_label} />
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}

          {/* Compact Fleet Task Distribution Visual Bar */}
          {todoCounts && (
            <div
              data-slot="fleet-task-distribution"
              className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]"
            >
              <div className="mb-2.5 flex items-center justify-between gap-2">
                <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
                  <RiKanbanView2 className="size-4 text-primary" aria-hidden="true" />
                  <span>任务分布</span>
                </h3>
                <button
                  type="button"
                  onClick={() => onNavigate('/todos')}
                  className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
                >
                  <span>看板</span>
                  <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
                </button>
              </div>

              <button
                type="button"
                aria-label={`任务分布共 ${todoTotal} 项，已完成 ${todoDonePct}%，点击前往任务看板`}
                onClick={() => onNavigate('/todos')}
                className="group block w-full cursor-pointer space-y-2.5 rounded-[var(--r-control-sm)] p-1 text-left transition-colors hover:bg-surface-stage/80"
              >
                <div className="flex h-2.5 w-full overflow-hidden rounded-full bg-secondary">
                  {todoTotal > 0 ? (
                    <>
                      {todoCounts.done > 0 && (
                        <div
                          className="h-full"
                          style={{
                            flexGrow: todoCounts.done,
                            backgroundColor: CHART_PALETTE_SEQUENCE[1],
                          }}
                        />
                      )}
                      {todoCounts.review > 0 && (
                        <div
                          className="h-full"
                          style={{
                            flexGrow: todoCounts.review,
                            backgroundColor: CHART_PALETTE_SEQUENCE[5],
                          }}
                        />
                      )}
                      {todoCounts.doing > 0 && (
                        <div
                          className="h-full"
                          style={{
                            flexGrow: todoCounts.doing,
                            backgroundColor: CHART_PALETTE_SEQUENCE[0],
                          }}
                        />
                      )}
                      {todoCounts.backlog > 0 && (
                        <div
                          className="h-full bg-border-control/75"
                          style={{ flexGrow: todoCounts.backlog }}
                        />
                      )}
                    </>
                  ) : (
                    <div className="h-full w-full bg-secondary" />
                  )}
                </div>

                <div className="grid grid-cols-4 gap-1.5 text-[11px]">
                  <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                    <span className="inline-flex items-center gap-1 text-muted-foreground">
                      <span className="size-1.5 rounded-full bg-border-control" aria-hidden="true" />
                      <span>待办</span>
                    </span>
                    <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                      {todoCounts.backlog}
                    </span>
                  </div>
                  <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                    <span className="inline-flex items-center gap-1 text-muted-foreground">
                      <span
                        className="size-1.5 rounded-full"
                        style={{ backgroundColor: CHART_PALETTE_SEQUENCE[0] }}
                        aria-hidden="true"
                      />
                      <span>正在追</span>
                    </span>
                    <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                      {todoCounts.doing}
                    </span>
                  </div>
                  <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                    <span className="inline-flex items-center gap-1 text-muted-foreground">
                      <span
                        className="size-1.5 rounded-full"
                        style={{ backgroundColor: CHART_PALETTE_SEQUENCE[5] }}
                        aria-hidden="true"
                      />
                      <span>待过目</span>
                    </span>
                    <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                      {todoCounts.review}
                    </span>
                  </div>
                  <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                    <span className="inline-flex items-center gap-1 text-muted-foreground">
                      <span
                        className="size-1.5 rounded-full"
                        style={{ backgroundColor: CHART_PALETTE_SEQUENCE[1] }}
                        aria-hidden="true"
                      />
                      <span>已交差</span>
                    </span>
                    <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                      {todoCounts.done}
                    </span>
                  </div>
                </div>
              </button>
            </div>
          )}

          {/* Recent Security & Approvals */}
          <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
            <div className="mb-2.5 flex items-center justify-between gap-2">
              <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
                <RiShieldLine className="size-4 text-amber" aria-hidden="true" />
                <span>安全动态</span>
              </h3>
              <button
                type="button"
                onClick={() => onNavigate('/audit')}
                className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
              >
                <span>全部</span>
                <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
              </button>
            </div>

            <div>
              {data.recent_audit.length === 0 ? (
                <div className="py-5 text-center text-xs text-muted-foreground">
                  近期无安全事件
                </div>
              ) : (
                data.recent_audit.map((item) => (
                  <div
                    key={item.id}
                    className="border-b border-border/70 py-1 first:pt-0 last:border-b-0 last:pb-0"
                  >
                    <button
                      type="button"
                      data-slot="overview-audit-row"
                      onClick={() => handleOpenAuditInline(item)}
                      className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-2 py-2 text-left transition-colors hover:bg-primary-soft/70"
                    >
                      <div className="min-w-0">
                        <div className="truncate text-[12.5px] font-semibold text-foreground">
                          {item.title}
                        </div>
                        <div className="mt-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
                          {item.at} · {planeDisplayLabel(item.plane)}
                        </div>
                      </div>
                      <AuditStatusGlyph result={item.result} label={item.result_label} />
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>

          {/* Recent Deliverables */}
          <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
            <div className="mb-2.5 flex items-center justify-between gap-2">
              <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
                <RiFileTextLine className="size-4 text-primary" aria-hidden="true" />
                <span>最近交付</span>
              </h3>
              <button
                type="button"
                onClick={() => onNavigate('/todos?view=gallery')}
                className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
              >
                <span>画廊</span>
                <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
              </button>
            </div>

            <div>
              {data.recent_deliverables.length === 0 ? (
                <div className="py-5 text-center text-xs text-muted-foreground">
                  今日尚无新交付成品
                </div>
              ) : (
                data.recent_deliverables.map((del) => (
                  <div
                    key={del.id}
                    className="border-b border-border/70 py-1 first:pt-0 last:border-b-0 last:pb-0"
                  >
                    <button
                      type="button"
                      onClick={() => onNavigate('/todos?view=gallery')}
                      className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-2 py-2 text-left transition-colors hover:bg-primary-soft/70"
                    >
                      <div className="min-w-0">
                        <div className="truncate font-mono text-[12.5px] font-semibold text-foreground">
                          {del.name}
                        </div>
                        <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
                          {del.at} · {del.summary}
                        </div>
                      </div>
                      <MossTooltip content="已送达">
                        <span aria-label="已送达" className="inline-flex shrink-0 text-moss">
                          <RiCheckboxCircleFill className="size-4" aria-hidden="true" />
                        </span>
                      </MossTooltip>
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      </section>

      {/* Upgraded Visual Station DetailSheet */}
      <DetailSheet
        open={selectedStation !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedStation(null)
        }}
        title={selectedStation?.name ?? ''}
        description={selectedStation ? `最近心跳：${selectedStation.time}` : undefined}
        badges={
          selectedStation &&
          stationBanner && (
            <>
              <StatusPill tone={stationBanner.tone} dot>
                {stationBanner.title}
              </StatusPill>
              {selectedStation.badge && (
                <StatusPill tone={selectedStation.health === 'err' ? 'crimson' : 'amber'}>
                  {selectedStation.badge}
                </StatusPill>
              )}
            </>
          )
        }
        footer={
          selectedStation && (
            <>
              <PopConfirm
                mask
                align="start"
                side="top"
                title={`让分身诊断「${selectedStation.name}」？`}
                description="将向分身派发只读状态巡检任务，收集节点最近心跳、错误日志与会话上下文并汇总排查建议。"
                confirmLabel="立即诊断"
                confirmingLabel="派发中…"
                onConfirm={() => handleDiagnoseStation(selectedStation)}
                trigger={
                  <button
                    type="button"
                    data-slot="station-diagnose-btn"
                    disabled={diagnoseCooldown.active}
                    className={[
                      'inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] px-3.5 text-xs font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-55',
                      stationIsAlert
                        ? 'bg-primary text-primary-foreground shadow-[var(--shadow-sm)] hover:bg-primary-hover'
                        : 'border border-border bg-card text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                    ].join(' ')}
                  >
                    <RiStethoscopeLine className="size-3.5" aria-hidden="true" />
                    <span className="font-mono tabular-nums">
                      {diagnoseCooldown.active
                        ? `已派发 ${diagnoseCooldown.remainingSec}s`
                        : '让分身诊断此节点'}
                    </span>
                  </button>
                }
              />

              <button
                type="button"
                onClick={() => {
                  const target = selectedStation.target_hub === 'audit' ? '/audit' : '/todos'
                  setSelectedStation(null)
                  onNavigate(target)
                }}
                className={[
                  'inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] px-3.5 text-xs font-semibold transition-colors',
                  stationIsAlert
                    ? 'border border-border bg-card text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink'
                    : 'bg-primary text-primary-foreground hover:bg-primary-hover',
                ].join(' ')}
              >
                <span>
                  {selectedStation.target_hub === 'audit' ? '前往安全审计' : '前往任务看板'}
                </span>
                <RiArrowRightSLine className="size-4" aria-hidden="true" />
              </button>

              <button
                type="button"
                onClick={() => setSelectedStation(null)}
                className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] px-3 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
              >
                关闭
              </button>
            </>
          )
        }
      >
        {selectedStation && stationBanner && (
          <div className="space-y-4">
            {/* Visual Health Status Banner */}
            <div
              data-slot="station-health-banner"
              className={['rounded-[var(--r-card)] border p-4', stationBanner.boxClass].join(' ')}
            >
              <div className="flex items-start gap-3">
                <span className="mt-0.5 inline-flex size-8 shrink-0 items-center justify-center rounded-[var(--r-control)] bg-card/85 shadow-2xs">
                  <HealthToneIcon
                    health={selectedStation.health}
                    className={`size-4.5 ${stationBanner.iconClass}`}
                  />
                </span>
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-[13px] font-semibold">{stationBanner.title}</span>
                    <span className="inline-flex items-center gap-1 font-mono text-[11px] opacity-85 tabular-nums">
                      <RiPulseLine className="size-3" aria-hidden="true" />
                      <span>{selectedStation.time}</span>
                    </span>
                  </div>
                  <p className="m-0 text-xs leading-relaxed opacity-95">{selectedStation.summary}</p>
                </div>
              </div>
            </div>

            {/* Compact Metadata Strip */}
            <div
              data-slot="station-meta-strip"
              className="flex flex-wrap items-center gap-2 rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5"
            >
              <span className="inline-flex items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2 py-0.5 font-mono text-[11px] text-foreground">
                <span className="text-muted-foreground">ID</span>
                <span>{selectedStation.id}</span>
              </span>
              <StatusPill
                tone={selectedStation.target_hub === 'audit' ? 'indigo' : 'primary'}
                size="xs"
              >
                <span>
                  汇入：{selectedStation.target_hub === 'audit' ? '安全审计（只读）' : '任务与成品'}
                </span>
              </StatusPill>
              <StatusPill tone="moss" size="xs">
                <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
                <span>仅 Slack Owner 审批</span>
              </StatusPill>
            </div>

            {/* Live Context Visual Chips / Mini-Timeline */}
            {stationIsPlaneClones ? (
              <section className="space-y-2">
                <div className="flex items-center justify-between text-xs">
                  <span className="font-semibold text-foreground">关联活跃会话</span>
                  <StatusPill tone="neutral" size="xs" mono>
                    {stationClones.length} 个
                  </StatusPill>
                </div>
                {stationClones.length === 0 ? (
                  <div className="rounded-[var(--r-control)] border border-dashed border-border bg-surface-stage/60 px-3.5 py-4 text-center text-xs text-muted-foreground">
                    该平面当前无活跃会话，处于空闲待命状态。
                  </div>
                ) : (
                  <div className="space-y-2">
                    {stationClones.map((clone) => (
                      <div
                        key={clone.slot}
                        className="flex items-center justify-between gap-2.5 rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5"
                      >
                        <div className="flex min-w-0 items-center gap-2.5">
                          <AgentIcon agent={clone.agent} size="sm" />
                          <div className="min-w-0">
                            <div className="truncate font-mono text-xs font-semibold text-foreground">
                              {clone.slot}
                            </div>
                            <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
                              {clone.subtitle}
                            </div>
                          </div>
                        </div>
                        <CloneStatusGlyph status={clone.status} label={clone.status_label} />
                      </div>
                    ))}
                  </div>
                )}
              </section>
            ) : (
              <section className="space-y-2">
                <div className="flex items-center justify-between text-xs">
                  <span className="font-semibold text-foreground">近期关联动态</span>
                  <StatusPill tone="neutral" size="xs" mono>
                    {stationAudits.length} 条
                  </StatusPill>
                </div>
                {stationAudits.length === 0 ? (
                  <div className="rounded-[var(--r-control)] border border-dashed border-border bg-surface-stage/60 px-3.5 py-4 text-center text-xs text-muted-foreground">
                    暂无关联的近期审计与巡检事件。
                  </div>
                ) : (
                  <div className="divide-y divide-border overflow-hidden rounded-[var(--r-control)] border border-border bg-card">
                    {stationAudits.map((item) => (
                      <button
                        key={item.id}
                        type="button"
                        onClick={() => {
                          setSelectedStation(null)
                          handleOpenAuditInline(item)
                        }}
                        className="flex w-full cursor-pointer items-center justify-between gap-2.5 px-3 py-2.5 text-left transition-colors hover:bg-primary-soft/60"
                      >
                        <div className="min-w-0">
                          <div className="truncate text-xs font-semibold text-foreground">
                            {item.title}
                          </div>
                          <div className="mt-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
                            {item.at} · {planeDisplayLabel(item.plane)}
                          </div>
                        </div>
                        <AuditStatusGlyph result={item.result} label={item.result_label} />
                      </button>
                    ))}
                  </div>
                )}
              </section>
            )}
          </div>
        )}
      </DetailSheet>
      {/* In-place AuditDetailSheet opened directly from Overview with zero route flash */}
      <AuditDetailSheet
        row={selectedAuditRow}
        open={selectedAuditRow !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedAuditRow(null)
        }}
        liveRemainingSec={
          selectedAuditRow?.result === 'slack_pending' ? stepUpSec : undefined
        }
        onOpenFullAudit={() => {
          const targetId = selectedAuditRow?.id
          setSelectedAuditRow(null)
          onNavigate(targetId ? `/audit?id=${encodeURIComponent(targetId)}` : '/audit')
        }}
      />
    </div>
  )
}
