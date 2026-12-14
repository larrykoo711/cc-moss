// @larry-ui-source: components/console/timeseries-composed-chart.tsx
import { RiArrowDownSLine, RiTableLine } from '@remixicon/react'
import { useId, useMemo, useState, type ReactNode } from 'react'
import {
  Bar,
  CartesianGrid,
  ComposedChart,
  LabelList,
  Line,
  Rectangle,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
  type LabelProps,
  type RectangleProps,
} from 'recharts'
import {
  CHART_HOVER_DIM_OPACITY,
  CHART_OUTLINE_RESET_CLASS,
  CHART_TOOLTIP_MOTION,
  ChartGlowDot,
  ChartTooltipCard,
  DataPanelHeader,
  DataPanelInspectModal,
  computeAdaptiveBarLayout,
  computeNumericSeriesStats,
  parseChartTooltipIndex,
  resolveChartActiveColor,
  type RechartsTooltipPayloadItem,
} from './data-display-primitives'

function TimeseriesTooltipContent({
  active,
  payload,
  label,
  series,
  stacked,
  formatValue,
  formatLineValue,
  hoveredSeries,
}: Readonly<{
  active?: boolean
  payload?: readonly RechartsTooltipPayloadItem[]
  label?: string | number
  series: readonly ComposedSeriesDef[]
  stacked: boolean
  formatValue: (v: number) => string
  formatLineValue?: (v: number) => string
  hoveredSeries: string | null
}>) {
  if (!active || !payload?.length) return null
  const rows = payload
    .map((entry) => {
      const def = series.find((s) => s.key === entry.dataKey)
      if (!def) return null
      const val = Number(entry.value ?? 0)
      const formatted =
        def.kind === 'line' && formatLineValue ? formatLineValue(val) : formatValue(val)
      return {
        key: def.key,
        label: def.label,
        value: formatted,
        color: def.color,
        dimmed: hoveredSeries !== null && hoveredSeries !== def.key,
        isBar: def.kind !== 'line',
        rawVal: val,
      }
    })
    .filter((r): r is NonNullable<typeof r> => r !== null)
  if (rows.length === 0) return null
  const barRows = rows.filter((r) => r.isBar)
  const barTotal = barRows.reduce((acc, r) => acc + r.rawVal, 0)
  return (
    <ChartTooltipCard
      title={label !== undefined ? String(label) : undefined}
      rows={rows}
      footer={
        stacked && barRows.length > 1 ? { label: '合计', value: formatValue(barTotal) } : undefined
      }
    />
  )
}

export interface ComposedSeriesDef {
  key: string
  label: string
  color: string
  /** Marks this series as an overlay line instead of a bar. */
  kind?: 'bar' | 'line'
}

export interface TimeseriesComposedDatum {
  label: string
  [key: string]: string | number | null
}

export interface TimeseriesComposedChartProps {
  title: string
  subtitle?: string
  data: readonly TimeseriesComposedDatum[]
  series: readonly ComposedSeriesDef[]
  stacked?: boolean
  /** Index of the live in-progress bucket (renders diagonal hatch overlay on that column). */
  liveIndex?: number
  /** Show column totals above stacked bars when bar width permits. */
  showTotals?: boolean
  /** Include collapsible accessible Data Table twin underneath the chart. */
  showDataTableToggle?: boolean
  /** Enable Grafana-style hover-reveal fullscreen Inspect Modal with legend stats bar (default true). */
  inspectable?: boolean
  formatValue?: (val: number) => string
  formatLineValue?: (val: number) => string
  height?: number
  action?: ReactNode
  className?: string
}

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function defaultFmt(v: number): string {
  if (v >= 1_000_000) return `${(v / 1_000_000).toFixed(1)}M`
  if (v >= 1_000) return `${(v / 1_000).toFixed(1)}K`
  return String(Math.round(v))
}

function StackedTotalLabel({
  viewBox,
  value,
  fmt,
}: LabelProps & { fmt: (v: number) => string }) {
  if (typeof value !== 'number' || value <= 0 || !viewBox || !('width' in viewBox)) return null
  const x = Number(viewBox.x ?? 0)
  const y = Number(viewBox.y ?? 0)
  const w = Number(viewBox.width ?? 0)
  if (w < 24) return null
  return (
    <text
      x={x + w / 2}
      y={y - 5}
      textAnchor="middle"
      fill="var(--muted-foreground)"
      fontSize={10}
      fontWeight={500}
      style={{ fontVariantNumeric: 'tabular-nums' }}
    >
      {fmt(value)}
    </text>
  )
}

function LiveAwareBarShape({
  liveIndex,
  livePatternId,
  hoveredIndex,
  seriesDimmed = false,
  stacked,
  seriesKey,
  color,
  index,
  payload,
  ...props
}: RectangleProps & {
  liveIndex?: number
  livePatternId: string
  hoveredIndex: number | null
  seriesDimmed?: boolean
  stacked: boolean
  seriesKey: string
  color: string
  index?: number
  payload?: Record<string, unknown>
}) {
  const w = Number(props.width ?? 0)
  const h = Number(props.height ?? 0)
  if (w <= 0 || h <= 0) return null
  const isLive = liveIndex !== undefined && index === liveIndex
  const isTopSegment = !stacked || payload?.__top === seriesKey
  const r = isTopSegment ? Math.min(6, w / 2, h) : 0
  const isColDimmed = hoveredIndex !== null && index !== hoveredIndex
  const isActive = hoveredIndex !== null && index === hoveredIndex && !seriesDimmed
  const baseOpacity = isLive ? 0.68 : 1
  const opacity = seriesDimmed ? 0.16 : isColDimmed ? CHART_HOVER_DIM_OPACITY : baseOpacity
  return (
    <g>
      <Rectangle
        {...props}
        fill={isActive ? resolveChartActiveColor(color) : color}
        radius={r > 0 ? [r, r, 0, 0] : [0, 0, 0, 0]}
        fillOpacity={opacity}
        style={{
          transition:
            'fill 150ms var(--ease-spring-soft), fill-opacity 150ms var(--ease-spring-soft)',
        }}
      />
      {isLive && (
        <Rectangle
          x={props.x}
          y={props.y}
          width={w}
          height={h}
          radius={r > 0 ? [r, r, 0, 0] : [0, 0, 0, 0]}
          fill={`url(#${livePatternId})`}
          fillOpacity={seriesDimmed ? 0.16 : isColDimmed ? CHART_HOVER_DIM_OPACITY : 1}
          pointerEvents="none"
          style={{ transition: 'fill-opacity 150ms var(--ease-spring-soft)' }}
        />
      )}
    </g>
  )
}

/**
 * Multi-series composed bar + overlay trend chart (`TimeseriesComposedChart`):
 * - Stacked or grouped bar series + optional overlay trend line (dual Y-axis aware)
 * - Diagonal hatch overlay on the still-filling `liveIndex` bucket
 * - Interactive clickable legend pills + zero gray hover backdrop
 * - Collapsible accessible Data Table twin underneath for exact numeric inspection
 */
export function TimeseriesComposedChart({
  title,
  subtitle,
  data,
  series,
  stacked = true,
  liveIndex,
  showTotals = true,
  showDataTableToggle = true,
  inspectable = true,
  formatValue = defaultFmt,
  formatLineValue,
  height = 248,
  action,
  className,
}: Readonly<TimeseriesComposedChartProps>) {
  const uid = useId().replace(/[^a-zA-Z0-9-]/g, '')
  const livePatternId = `ts-live-${uid}`
  const [hiddenKeys, setHiddenKeys] = useState<Record<string, boolean>>({})
  const [tableOpen, setTableOpen] = useState(false)
  const [hoveredIndex, setHoveredIndex] = useState<number | null>(null)
  const [hoveredSeries, setHoveredSeries] = useState<string | null>(null)
  const [inspectOpen, setInspectOpen] = useState(false)

  const barSeries = useMemo(
    () => series.filter((s) => s.kind !== 'line' && !hiddenKeys[s.key]),
    [series, hiddenKeys],
  )
  const lineSeries = useMemo(
    () => series.filter((s) => s.kind === 'line' && !hiddenKeys[s.key]),
    [series, hiddenKeys],
  )
  const hasRightAxis = lineSeries.length > 0 && barSeries.length > 0

  const plottedData = useMemo(() => {
    return data.map((row) => {
      let total = 0
      let topKey = barSeries[barSeries.length - 1]?.key ?? ''
      for (const s of barSeries) {
        const v = row[s.key]
        if (typeof v === 'number' && Number.isFinite(v)) {
          total += v
          if (v > 0) topKey = s.key
        }
      }
      return { ...row, __total: total, __top: topKey }
    })
  }, [data, barSeries])

  const barLayout = useMemo(
    () => computeAdaptiveBarLayout(plottedData.length),
    [plottedData.length],
  )

  const stats = useMemo(
    () => computeNumericSeriesStats(plottedData.map((r) => r.__total)),
    [plottedData],
  )
  const legendStats = useMemo(
    () => [
      { label: '最新', value: stats.latest !== null ? formatValue(stats.latest) : '—' },
      { label: '均值', value: stats.avg !== null ? formatValue(stats.avg) : '—' },
      { label: '最小', value: stats.min !== null ? formatValue(stats.min) : '—' },
      { label: '峰值', value: stats.max !== null ? formatValue(stats.max) : '—', tone: 'accent' as const },
      { label: 'P95', value: stats.p95 !== null ? formatValue(stats.p95) : '—' },
      { label: '可见序列', value: `${barSeries.length + lineSeries.length} / ${series.length}` },
    ],
    [stats, formatValue, barSeries.length, lineSeries.length, series.length],
  )

  function toggleSeries(key: string) {
    setHiddenKeys((prev) => {
      const next = { ...prev, [key]: !prev[key] }
      const visibleCount = series.filter((s) => !next[s.key]).length
      if (visibleCount === 0) return prev
      return next
    })
  }

  function renderChartBody(chartHeight: number) {
    return (
      <div
        className={`w-full shrink-0 ${CHART_OUTLINE_RESET_CLASS}`}
        style={{ height: chartHeight }}
      >
        <ResponsiveContainer width="100%" height="100%" minHeight={200}>
          <ComposedChart
            data={plottedData}
            margin={{ top: 18, right: hasRightAxis ? 8 : 6, left: 0, bottom: 2 }}
            barCategoryGap={barLayout.barCategoryGap}
            onMouseMove={(state) => {
              const idx = parseChartTooltipIndex(state?.activeTooltipIndex, plottedData.length)
              setHoveredIndex((prev) => (prev === idx ? prev : idx))
            }}
            onMouseLeave={() => setHoveredIndex(null)}
          >
            <defs>
              <pattern
                id={livePatternId}
                width="6"
                height="6"
                patternUnits="userSpaceOnUse"
                patternTransform="rotate(45)"
              >
                <line x1="0" y1="0" x2="0" y2="6" stroke="var(--card)" strokeOpacity={0.5} strokeWidth="2" />
              </pattern>
            </defs>

            <CartesianGrid vertical={false} stroke="var(--border)" strokeDasharray="3 3" />
            <XAxis
              dataKey="label"
              axisLine={false}
              tickLine={false}
              tick={{ fill: 'var(--muted-foreground)', fontSize: 11 }}
              dy={4}
            />
            <YAxis
              yAxisId="left"
              axisLine={false}
              tickLine={false}
              width={46}
              tickFormatter={(v) => formatValue(Number(v))}
              tick={{ fill: 'var(--muted-foreground)', fontSize: 11 }}
            />
            {hasRightAxis && (
              <YAxis
                yAxisId="right"
                orientation="right"
                axisLine={false}
                tickLine={false}
                width={44}
                tickFormatter={(v) => (formatLineValue ? formatLineValue(Number(v)) : `${v}ms`)}
                tick={{ fill: 'var(--muted-foreground)', fontSize: 11 }}
              />
            )}

            <Tooltip
              cursor={false}
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              content={
                <TimeseriesTooltipContent
                  series={series}
                  stacked={stacked}
                  formatValue={formatValue}
                  formatLineValue={formatLineValue}
                  hoveredSeries={hoveredSeries}
                />
              }
            />

            {barSeries.map((s, idx) => {
              const isTop = idx === barSeries.length - 1
              return (
                <Bar
                  key={s.key}
                  yAxisId="left"
                  dataKey={s.key}
                  stackId={stacked ? 'stack' : undefined}
                  fill={s.color}
                  maxBarSize={barLayout.maxBarSize}
                  isAnimationActive={false}
                  shape={(shapeProps: unknown) => (
                    <LiveAwareBarShape
                      {...(shapeProps as RectangleProps & { index?: number; payload?: Record<string, unknown> })}
                      liveIndex={liveIndex}
                      livePatternId={livePatternId}
                      hoveredIndex={hoveredIndex}
                      seriesDimmed={hoveredSeries !== null && hoveredSeries !== s.key}
                      stacked={stacked}
                      seriesKey={s.key}
                      color={s.color}
                    />
                  )}
                >
                  {stacked && showTotals && isTop && (
                    <LabelList
                      dataKey="__total"
                      position="top"
                      content={(lp) => <StackedTotalLabel {...lp} fmt={formatValue} />}
                    />
                  )}
                </Bar>
              )
            })}

            {lineSeries.map((s) => {
              const dimmed = hoveredSeries !== null && hoveredSeries !== s.key
              return (
                <Line
                  key={s.key}
                  yAxisId={hasRightAxis ? 'right' : 'left'}
                  type="linear"
                  dataKey={s.key}
                  stroke={s.color}
                  strokeWidth={dimmed ? 1.25 : 2.25}
                  strokeOpacity={dimmed ? 0.2 : 1}
                  dot={{ r: 2.8, fill: 'var(--card)', stroke: s.color, strokeWidth: 1.8 }}
                  activeDot={(props) =>
                    dimmed ? (
                      <g />
                    ) : (
                      <ChartGlowDot cx={props.cx} cy={props.cy} color={s.color} />
                    )
                  }
                  isAnimationActive={false}
                />
              )
            })}
          </ComposedChart>
        </ResponsiveContainer>
      </div>
    )
  }

  return (
    <>
      <figure
        data-slot="timeseries-chart"
        className={joinClass(
          'group flex flex-col rounded-xl border border-border bg-card p-4 text-card-foreground transition-colors hover:border-foreground/20',
          className,
        )}
      >
        <DataPanelHeader
          title={title}
          info={subtitle}
          inlineMetric={
            liveIndex !== undefined ? (
              <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground">
                含实时桶
              </span>
            ) : undefined
          }
          peakText={stats.max !== null ? `峰值 ${formatValue(stats.max)}` : null}
          extra={action}
          onInspect={inspectable ? () => setInspectOpen(true) : undefined}
          inspectLabel={`放大查看 ${title}`}
          className="mb-3"
        />

        {renderChartBody(height)}

      {/* Interactive Legend + Optional Accessible Data Table Toggle */}
      <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-border/60 pt-2.5">
        <div className="flex flex-wrap items-center gap-1.5">
          {series.map((s) => {
            const hidden = Boolean(hiddenKeys[s.key])
            const isDim = hoveredSeries !== null && hoveredSeries !== s.key && !hidden
            return (
              <button
                key={s.key}
                type="button"
                aria-pressed={!hidden}
                onMouseEnter={() => !hidden && setHoveredSeries(s.key)}
                onMouseLeave={() => setHoveredSeries(null)}
                onFocus={() => !hidden && setHoveredSeries(s.key)}
                onBlur={() => setHoveredSeries(null)}
                onClick={() => toggleSeries(s.key)}
                style={{ opacity: isDim ? 0.42 : 1 }}
                className={joinClass(
                  'inline-flex h-6 cursor-pointer items-center gap-1.5 rounded-full border px-2 text-[11px] font-medium transition-[background-color,border-color,color,box-shadow,opacity,transform]',
                  hidden
                    ? 'border-border bg-muted/60 text-muted-foreground/60 line-through'
                    : hoveredSeries === s.key
                      ? 'border-border-control bg-accent text-foreground shadow-2xs'
                      : 'border-border bg-card text-foreground hover:bg-accent',
                )}
              >
                <span
                  aria-hidden="true"
                  className={s.kind === 'line' ? 'h-0.5 w-2.5 rounded-full' : 'size-2 rounded-[2px]'}
                  style={{ backgroundColor: s.color, opacity: hidden ? 0.35 : 1 }}
                />
                <span>{s.label}</span>
              </button>
            )
          })}
        </div>

        {showDataTableToggle && (
          <button
            type="button"
            aria-expanded={tableOpen}
            onClick={() => setTableOpen((o) => !o)}
            className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-md px-2 text-[11px] text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            <RiTableLine className="size-3.5" aria-hidden="true" />
            <span>数据表</span>
            <RiArrowDownSLine
              aria-hidden="true"
              className={joinClass('size-3.5 transition-transform', tableOpen && 'rotate-180')}
            />
          </button>
        )}
      </div>

      {showDataTableToggle && tableOpen && (
        <div className="mt-2.5 overflow-x-auto overscroll-x-contain rounded-lg border border-border">
          <table className="w-full border-collapse text-xs">
            <thead>
              <tr className="border-b border-border bg-muted text-left text-[11px] text-muted-foreground">
                <th className="px-3 py-1.5 font-medium">时间桶</th>
                {series.map((s) => (
                  <th key={s.key} className="px-3 py-1.5 text-right font-medium">
                    {s.label}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="divide-y divide-border/60 font-mono tabular-nums">
              {data.map((row) => (
                <tr key={row.label} className="hover:bg-accent/50">
                  <td className="px-3 py-1.5 font-medium text-foreground">{row.label}</td>
                  {series.map((s) => {
                    const v = row[s.key]
                    const num = typeof v === 'number' && Number.isFinite(v) ? v : null
                    return (
                      <td key={s.key} className="px-3 py-1.5 text-right text-muted-foreground">
                        {num === null
                          ? '—'
                          : s.kind === 'line' && formatLineValue
                            ? formatLineValue(num)
                            : formatValue(num)}
                      </td>
                    )
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      </figure>

      {inspectable && (
        <DataPanelInspectModal
          open={inspectOpen}
          onOpenChange={setInspectOpen}
          title={title}
          subtitle={subtitle}
          stats={legendStats}
        >
          {renderChartBody(360)}
          <div className="overflow-x-auto overscroll-x-contain rounded-lg border border-border">
            <table className="w-full border-collapse text-xs">
              <thead>
                <tr className="border-b border-border bg-muted text-left text-[11px] text-muted-foreground">
                  <th className="px-3 py-1.5 font-medium">时间桶</th>
                  {series.map((s) => (
                    <th key={s.key} className="px-3 py-1.5 text-right font-medium">
                      {s.label}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody className="divide-y divide-border/60 font-mono tabular-nums">
                {data.map((row) => (
                  <tr key={row.label} className="hover:bg-accent/50">
                    <td className="px-3 py-1.5 font-medium text-foreground">{row.label}</td>
                    {series.map((s) => {
                      const v = row[s.key]
                      const num = typeof v === 'number' && Number.isFinite(v) ? v : null
                      return (
                        <td key={s.key} className="px-3 py-1.5 text-right text-muted-foreground">
                          {num === null
                            ? '—'
                            : s.kind === 'line' && formatLineValue
                              ? formatLineValue(num)
                              : formatValue(num)}
                        </td>
                      )
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </DataPanelInspectModal>
      )}
    </>
  )
}
