import { RiMoonClearLine, RiTimeLine } from '@remixicon/react'
import { useEffect, useMemo, useState } from 'react'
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
import { ErrorBoundary } from '../../components/ErrorBoundary'
import {
  BoardRechartsTooltip,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  SpotlightBarShape,
} from '../../components/larry-ui'
import { parseChartTooltipIndex } from '../../larry-ui/console/chart-primitives'
import { CHART_OUTLINE_RESET_CLASS } from '../../larry-ui/console/data-display-primitives'
import { cn } from '../../lib/cn'
import type { OverviewResponse } from '../../lib/types'

const TREND_SERIES = [
  { key: 'done', label: '任务交差', color: CHART_PALETTE_SEQUENCE[1] },
  { key: 'channel', label: '群聊隔离', color: CHART_PALETTE_SEQUENCE[0] },
  { key: 'blocked', label: '安全拦截', color: CHART_PALETTE_SEQUENCE[2] },
] as const

type TrendSeriesKey = (typeof TREND_SERIES)[number]['key']

const RHYTHM_TICKS = ['00:00', '06:00', '12:00', '18:00', '23:00']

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

function resolveTopStackSeries(pt: { blocked: number; channel: number }): TrendSeriesKey {
  if (pt.blocked > 0) return 'blocked'
  if (pt.channel > 0) return 'channel'
  return 'done'
}

export interface OverviewActivityChartsProps {
  trend7d: OverviewResponse['trend_7d']
  rhythm24h: OverviewResponse['rhythm_24h']
}

export function OverviewActivityCharts({
  trend7d,
  rhythm24h,
}: Readonly<OverviewActivityChartsProps>) {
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

  const trendChartData = useMemo(
    () =>
      trend7d.map((pt) => ({
        ...pt,
        __top: resolveTopStackSeries(pt),
      })),
    [trend7d],
  )

  const rhythmChartData = useMemo(
    () =>
      Array.from({ length: 24 }, (_, hour) => ({
        hour: `${String(hour).padStart(2, '0')}:00`,
        count: rhythm24h[hour] ?? 0,
        isQuiet: hour < 8 || hour >= 23,
      })),
    [rhythm24h],
  )

  return (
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
                  className={cn(
                    'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] px-1.5 py-0.5 transition-[background-color,opacity,color] duration-150',
                    isActive ? 'bg-muted text-foreground font-medium' : 'hover:bg-muted/60',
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

        <div className={cn('h-[196px] w-full', CHART_OUTLINE_RESET_CLASS)}>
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

        {/* 24h Circadian Rhythm Recharts BarChart */}
        <div className="mt-4 space-y-2 border-t border-border pt-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-muted-foreground">
            <span className="inline-flex items-center gap-1.5">
              <RiMoonClearLine className="size-3.5 text-subtle" aria-hidden="true" />
              <span>24h 节律 · 23:00–08:00 夜间静默</span>
            </span>
            <span className="font-mono text-[11px] text-foreground">09:00 晨报 · 18:30 晚报</span>
          </div>

          <div
            className={cn(
              'h-[88px] w-full rounded-[8px] border border-border bg-surface-stage px-1.5 pt-2 pb-0.5',
              CHART_OUTLINE_RESET_CLASS,
            )}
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
  )
}
