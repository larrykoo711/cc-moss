import {
  RiArrowRightSLine,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiErrorWarningFill,
  RiFileTextLine,
  RiFireFill,
  RiKanbanView2,
  RiMoonClearLine,
  RiPlayCircleFill,
  RiRefreshLine,
  RiShieldCheckLine,
  RiShieldLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
  RiTimeFill,
  RiTimeLine,
} from '@remixicon/react'
import { useEffect, useMemo, useState } from 'react'
import {
  Bar,
  BarChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts'
import { AgentIcon } from '../../components/AgentIcon'
import { usePageChrome } from '../../components/HeaderSlotContext'
import {
  DetailSheet,
  MetricSparkCard,
  MossTooltip,
  StatusPill,
  useDashboardRefresh,
} from '../../components/larry-ui'
import type { OverviewResponse, OverviewSignal } from '../../lib/types'
import { planeDisplayLabel } from '../Audit/AuditDetailSheet'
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

interface TooltipPayloadEntry {
  name?: string
  value?: number
  color?: string
  dataKey?: string
}

interface MossChartTooltipProps {
  active?: boolean
  label?: string
  payload?: readonly TooltipPayloadEntry[]
}

const SERIES_LABEL: Record<string, string> = {
  done: '任务交差',
  channel: '群聊隔离',
  blocked: '安全拦截',
}

/**
 * Module-level Recharts Tooltip component (NEVER inline arrow function).
 */
function MossChartTooltip({ active, label, payload }: Readonly<MossChartTooltipProps>) {
  if (!active || !payload || payload.length === 0) return null
  return (
    <div className="rounded-[10px] border border-border bg-popover px-3 py-2 text-xs text-popover-foreground shadow-[var(--shadow-md)]">
      <div className="mb-1.5 font-mono text-[11px] font-semibold text-foreground">{label}</div>
      <div className="space-y-1">
        {payload.map((entry) => {
          const key = String(entry.dataKey ?? entry.name ?? '')
          return (
            <div key={key} className="flex items-center justify-between gap-4">
              <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                <span
                  aria-hidden="true"
                  className="size-2 rounded-[2px]"
                  style={{ backgroundColor: entry.color }}
                />
                <span>{SERIES_LABEL[key] ?? entry.name}</span>
              </span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {entry.value ?? 0}
              </span>
            </div>
          )
        })}
      </div>
    </div>
  )
}

function CloneStatusGlyph({ status, label }: Readonly<{ status: string; label: string }>) {
  if (status === 'waiting') {
    return (
      <MossTooltip content={label || '等待确认'}>
        <span aria-label={label || '等待确认'} className="inline-flex shrink-0 text-amber">
          <RiErrorWarningFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (status === 'running') {
    return (
      <MossTooltip content={label || '推进中'}>
        <span aria-label={label || '推进中'} className="inline-flex shrink-0 text-moss">
          <RiPlayCircleFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (status === 'warm_pool') {
    return (
      <MossTooltip content={`群聊隔离温池 · ${label}`}>
        <span className="inline-flex shrink-0 items-center gap-0.5 font-mono text-[11px] font-medium text-moss-ink tabular-nums">
          <RiFireFill className="size-3.5" aria-hidden="true" />
          <span>{label.replace(/^剩\s*/, '')}</span>
        </span>
      </MossTooltip>
    )
  }
  return (
    <MossTooltip content={label || '空闲'}>
      <span aria-label={label || '空闲'} className="inline-flex shrink-0 text-subtle/75">
        <RiMoonClearLine className="size-3.5" aria-hidden="true" />
      </span>
    </MossTooltip>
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
  const [nowPct, setNowPct] = useState<number>(() => {
    const d = new Date()
    return ((d.getHours() * 60 + d.getMinutes()) / 1440) * 100
  })

  useEffect(() => {
    const timer = window.setInterval(() => {
      const d = new Date()
      setNowPct(((d.getHours() * 60 + d.getMinutes()) / 1440) * 100)
    }, 60_000)
    return () => window.clearInterval(timer)
  }, [])

  const rhythmMax = useMemo(() => {
    if (!data?.rhythm_24h?.length) return 1
    return Math.max(...data.rhythm_24h, 1)
  }, [data?.rhythm_24h])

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

  return (
    <div className="space-y-4">
      {/* 4 MetricSparkCards with crisp semantic icons (zero filler status badges) */}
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
          label="记忆缓存"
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

          {/* 7-Day Activity Stacked BarChart + 24h Rhythm Rail */}
          <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
                <RiTimeLine className="size-4 text-primary" aria-hidden="true" />
                <span>近 7 天活跃</span>
              </h3>
              <div className="flex flex-wrap items-center gap-3 text-[11.5px] text-muted-foreground">
                <span className="inline-flex items-center gap-1.5">
                  <span className="size-2 rounded-[2px] bg-moss" aria-hidden="true" />
                  <span>任务交差</span>
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <span className="size-2 rounded-[2px] bg-primary" aria-hidden="true" />
                  <span>群聊隔离</span>
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <span className="size-2 rounded-[2px] bg-crimson" aria-hidden="true" />
                  <span>安全拦截</span>
                </span>
              </div>
            </div>

            <div className="h-[192px] w-full">
              <ResponsiveContainer width="100%" height="100%">
                <BarChart
                  data={data.trend_7d}
                  margin={{ top: 8, right: 6, left: -24, bottom: 0 }}
                  barCategoryGap="26%"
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
                    cursor={{ fill: 'var(--primary-soft)' }}
                    content={<MossChartTooltip />}
                  />
                  <Bar
                    dataKey="done"
                    stackId="activity"
                    fill="var(--moss)"
                    radius={[0, 0, 4, 4]}
                    maxBarSize={32}
                  />
                  <Bar
                    dataKey="channel"
                    stackId="activity"
                    fill="var(--primary)"
                    fillOpacity={0.88}
                    maxBarSize={32}
                  />
                  <Bar
                    dataKey="blocked"
                    stackId="activity"
                    fill="var(--crimson)"
                    radius={[4, 4, 0, 0]}
                    maxBarSize={32}
                  />
                </BarChart>
              </ResponsiveContainer>
            </div>

            {/* 24h Circadian Rhythm Rail */}
            <div className="mt-4 space-y-2 border-t border-border pt-3.5">
              <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-muted-foreground">
                <span className="inline-flex items-center gap-1.5">
                  <RiMoonClearLine className="size-3.5 text-subtle" aria-hidden="true" />
                  <span>24h 节律 · 23:00–08:00 夜间静默</span>
                </span>
                <span className="font-mono text-[11px] text-foreground">09:00 晨报 · 18:30 晚报</span>
              </div>

              <div className="relative overflow-hidden rounded-[8px] border border-border bg-surface-stage px-1.5 py-2">
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-y-0 left-0 w-[33.33%] bg-foreground/10"
                />
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-y-0 right-0 w-[4.17%] bg-foreground/10"
                />

                <div className="relative z-10 grid h-7 grid-cols-24 items-end gap-1">
                  {Array.from({ length: 24 }).map((_, hour) => {
                    const count = data.rhythm_24h[hour] ?? 0
                    const heightPct = count > 0 ? Math.max(18, Math.round((count / rhythmMax) * 100)) : 8
                    const isQuiet = hour < 8 || hour >= 23
                    return (
                      <div
                        key={hour}
                        className="flex h-full items-end"
                        aria-label={`${String(hour).padStart(2, '0')}:00 活跃 ${count}`}
                      >
                        <span
                          className={[
                            'block w-full rounded-[2px]',
                            count === 0
                              ? 'bg-border-control/45'
                              : isQuiet
                                ? 'bg-amber/80'
                                : 'bg-primary/85',
                          ].join(' ')}
                          style={{ height: `${heightPct}%` }}
                        />
                      </div>
                    )
                  })}
                </div>

                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-y-0 z-20 w-[2px] bg-primary"
                  style={{ left: `${Math.min(99, Math.max(1, nowPct))}%` }}
                />
              </div>

              <div className="flex items-center justify-between font-mono text-[10.5px] text-subtle tabular-nums">
                <span>00:00</span>
                <span>06:00</span>
                <span>12:00</span>
                <span>18:00</span>
                <span>24:00</span>
              </div>
            </div>
          </div>
        </div>

        {/* Right 1/3 Rail */}
        <div className="space-y-4">
          {/* Busy-Only Working Sessions (compact 1-line strip when all sessions are idle) */}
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

              <div className="divide-y divide-border">
                {data.clones.map((clone) => (
                  <button
                    key={clone.slot}
                    type="button"
                    onClick={() => {
                      const target =
                        data.signals.find((s) =>
                          clone.agent === 'channel' ? s.id === 'plane-b' : s.id === 'plane-c',
                        ) ?? data.signals[0]
                      if (target) setSelectedStation(target)
                    }}
                    className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-1.5 py-2.5 text-left transition-colors hover:bg-primary-soft/70"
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
                ))}
              </div>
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

            <div className="divide-y divide-border">
              {data.recent_audit.length === 0 ? (
                <div className="py-5 text-center text-xs text-muted-foreground">
                  近期无安全事件
                </div>
              ) : (
                data.recent_audit.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => onNavigate(`/audit?id=${encodeURIComponent(item.id)}`)}
                    className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-1.5 py-2.5 text-left transition-colors hover:bg-primary-soft/70"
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

            <div className="divide-y divide-border">
              {data.recent_deliverables.length === 0 ? (
                <div className="py-5 text-center text-xs text-muted-foreground">
                  今日尚无新交付成品
                </div>
              ) : (
                data.recent_deliverables.map((del) => (
                  <button
                    key={del.id}
                    type="button"
                    onClick={() => onNavigate('/todos?view=gallery')}
                    className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-1.5 py-2.5 text-left transition-colors hover:bg-primary-soft/70"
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
                ))
              )}
            </div>
          </div>
        </div>
      </section>

      {/* Station DetailSheet */}
      <DetailSheet
        open={selectedStation !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedStation(null)
        }}
        title={selectedStation?.name ?? ''}
        description={selectedStation ? `最近心跳：${selectedStation.time}` : undefined}
        badges={
          selectedStation && (
            <>
              <StatusPill
                tone={
                  selectedStation.health === 'err'
                    ? 'crimson'
                    : selectedStation.health === 'warn'
                      ? 'amber'
                      : 'moss'
                }
                dot
              >
                {selectedStation.health === 'err'
                  ? '异常'
                  : selectedStation.health === 'warn'
                    ? '待关注'
                    : '在线健康'}
              </StatusPill>
              {selectedStation.badge && (
                <StatusPill tone="amber">{selectedStation.badge}</StatusPill>
              )}
            </>
          )
        }
        footer={
          selectedStation && (
            <>
              <button
                type="button"
                onClick={() => {
                  const target = selectedStation.target_hub === 'audit' ? '/audit' : '/todos'
                  setSelectedStation(null)
                  onNavigate(target)
                }}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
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
        {selectedStation && (
          <>
            <div className="rounded-[var(--r-control)] border border-border bg-surface-stage/70 p-3.5 text-[13px] leading-relaxed text-foreground">
              {selectedStation.summary}
            </div>
            <div className="overflow-hidden rounded-[var(--r-control)] border border-border text-xs">
              <div className="grid grid-cols-[108px_minmax(0,1fr)] gap-3 border-b border-border px-3.5 py-2.5">
                <span className="text-muted-foreground">站点标识</span>
                <span className="font-mono text-foreground">{selectedStation.id}</span>
              </div>
              <div className="grid grid-cols-[108px_minmax(0,1fr)] gap-3 border-b border-border px-3.5 py-2.5">
                <span className="text-muted-foreground">汇入枢纽</span>
                <span className="text-foreground">
                  {selectedStation.target_hub === 'audit' ? '安全审计（只读）' : '任务与成品'}
                </span>
              </div>
              <div className="grid grid-cols-[108px_minmax(0,1fr)] gap-3 px-3.5 py-2.5">
                <span className="text-muted-foreground">审批通道</span>
                <span className="font-medium text-moss-ink">仅 Slack Owner（Web 零审批）</span>
              </div>
            </div>
          </>
        )}
      </DetailSheet>
    </div>
  )
}
