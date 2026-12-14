// @larry-ui-source: components/console/interactive-bar-chart.tsx
import { RiInformationLine } from '@remixicon/react'
import { Tooltip } from 'radix-ui'
import { useId, useMemo, useState, type ReactNode } from 'react'
import {
  Bar,
  BarChart,
  CartesianGrid,
  LabelList,
  Rectangle,
  ReferenceLine,
  ResponsiveContainer,
  Tooltip as RechartsTooltip,
  XAxis,
  YAxis,
  type LabelProps,
  type RectangleProps,
} from 'recharts'
import {
  CHART_HOVER_DIM_OPACITY,
  CHART_OUTLINE_RESET_CLASS,
  CHART_TOOLTIP_MOTION,
  ChartTooltipCard,
  DataPanelHeader,
  DataPanelInspectModal,
  SpotlightBarShape,
  computeAdaptiveBarLayout,
  computeNumericSeriesStats,
  parseChartTooltipIndex,
  resolveChartActiveColor,
  type AdaptiveBarLayout,
  type RechartsTooltipPayloadItem,
} from './data-display-primitives'

export { SpotlightBarShape, computeAdaptiveBarLayout, type AdaptiveBarLayout }

export interface DualBarTrendDatum {
  /** ISO YYYY-MM-DD or MM/DD label. */
  date: string
  /** Settled authoritative value (solid fill). */
  official: number
  /** Provisional unsettled estimate (45-degree diagonal hatch + dashed outline). */
  unsettled: number
}

/**
 * Format sub-daily (`5m` / `1h`) or daily (`1d`) timestamp ticks:
 * - `1d` stays locked to canonical UTC billing days (`MM/DD`).
 * - Sub-daily series spanning > 48h always preserve `MM/DD HH:mm` so Recharts auto-thinning never drops day context.
 */
export function formatSmartTimestampTick(
  tsMs: number,
  allTsMs: readonly number[],
  granularity: '5m' | '1h' | '1d',
): string {
  const d = new Date(tsMs)
  const mm = String(d.getUTCMonth() + 1).padStart(2, '0')
  const dd = String(d.getUTCDate()).padStart(2, '0')
  if (granularity === '1d') return `${mm}/${dd}`

  const hh = String(d.getHours()).padStart(2, '0')
  const min = String(d.getMinutes()).padStart(2, '0')
  const firstTs = allTsMs[0] ?? tsMs
  const lastTs = allTsMs[allTsMs.length - 1] ?? tsMs
  if (lastTs - firstTs > 48 * 3600_000) {
    return `${String(d.getMonth() + 1).padStart(2, '0')}/${String(d.getDate()).padStart(2, '0')} ${hh}:${min}`
  }
  return `${hh}:${min}`
}

/**
 * 60%-transparent frosted pill label rendered above a dashed average ReferenceLine
 * so underlying bars stay legible while the average readout remains sharp.
 */
export function AvgReferenceLabel({
  viewBox,
  text,
  align = 'right',
}: Readonly<{
  viewBox?: { x?: number; y?: number; width?: number }
  text: string
  align?: 'left' | 'right'
}>) {
  const x = Number(viewBox?.x ?? 0)
  const y = Number(viewBox?.y ?? 0)
  const w = Number(viewBox?.width ?? 0)
  if (!Number.isFinite(y) || w <= 0) return null
  const pillW = Math.max(52, text.length * 6.2 + 12)
  const px = align === 'left' ? x + 4 : x + w - pillW - 2
  const py = y - 16
  return (
    <g pointerEvents="none">
      <rect
        x={px}
        y={py}
        width={pillW}
        height={14}
        rx={4}
        fill="var(--card)"
        fillOpacity={0.4}
        stroke="var(--border)"
        strokeOpacity={0.7}
        strokeWidth={0.75}
      />
      <text
        x={px + pillW / 2}
        y={py + 10}
        textAnchor="middle"
        fill="var(--muted-foreground)"
        fillOpacity={0.85}
        fontSize={9.5}
        fontWeight={500}
        style={{ fontVariantNumeric: 'tabular-nums' }}
      >
        {text}
      </text>
    </g>
  )
}

/** Uniform chart header title pairing concise text with an inline `(i)` tooltip trigger for granularity and caveats. */
export function ChartTitleWithInfo({
  title,
  info,
  className,
}: Readonly<{
  title: string
  info?: string
  className?: string
}>) {
  return (
    <span className={`inline-flex min-w-0 items-center gap-1.5 ${className ?? ''}`}>
      <span className="truncate font-medium text-foreground">{title}</span>
      {info && (
        <Tooltip.Provider delayDuration={450}>
          <Tooltip.Root>
            <Tooltip.Trigger asChild>
              <button
                type="button"
                aria-label={`${title}说明`}
                className="inline-flex size-4 shrink-0 cursor-help items-center justify-center rounded-full text-muted-foreground/75 transition-colors hover:text-foreground"
              >
                <RiInformationLine className="size-3.5" aria-hidden="true" />
              </button>
            </Tooltip.Trigger>
            <Tooltip.Portal>
              <Tooltip.Content
                sideOffset={6}
                className="z-50 max-w-xs origin-[var(--radix-tooltip-content-transform-origin)] rounded-[var(--r-popover,10px)] border border-border bg-popover px-2.5 py-1.5 text-xs leading-relaxed font-normal break-words [overflow-wrap:anywhere] text-popover-foreground shadow-md"
              >
                {info}
              </Tooltip.Content>
            </Tooltip.Portal>
          </Tooltip.Root>
        </Tooltip.Provider>
      )}
    </span>
  )
}

function HatchedSpotlightBarShape({
  color,
  patternId,
  hoveredIndex,
  seriesDimmed = false,
  stacked,
  seriesKey,
  index,
  payload,
  ...props
}: RectangleProps & {
  color: string
  patternId: string
  hoveredIndex: number | null
  seriesDimmed?: boolean
  stacked: boolean
  seriesKey: string
  index?: number
  payload?: Record<string, unknown>
}) {
  const x = Number(props.x ?? 0)
  const y = Number(props.y ?? 0)
  const w = Number(props.width ?? 0)
  const h = Number(props.height ?? 0)
  if (h <= 0 || w <= 0) return null

  const hasLowerStacked = stacked && payload?.__bottom !== seriesKey
  const isTopSegment = !stacked || payload?.__top === seriesKey
  const r = isTopSegment ? Math.min(6, w / 2, h) : 0
  const isColDimmed = hoveredIndex !== null && index !== hoveredIndex
  const isActive = hoveredIndex !== null && index === hoveredIndex && !seriesDimmed
  const activeColor = resolveChartActiveColor(color)
  const groupOpacity = seriesDimmed ? 0.16 : isColDimmed ? CHART_HOVER_DIM_OPACITY : 1

  // Inset dashed stroke by strokeW / 2 so its outer edge stays strictly flush with [x, x + w]
  // and aligns seamlessly with any solid stacked bar directly underneath (zero 0.5px overhang).
  const strokeW = isActive ? 1.4 : 1
  const inset = strokeW / 2
  const sx = x + inset
  const sy = y + inset
  const sw = Math.max(0, w - strokeW)
  const sh = hasLowerStacked ? Math.max(0, h - inset) : Math.max(0, h - strokeW)
  const sr = isTopSegment ? Math.max(0, Math.min(r - inset, sw / 2, sh)) : 0

  const openBottomPath = [
    `M ${sx} ${y + h}`,
    `L ${sx} ${sy + sr}`,
    `Q ${sx} ${sy} ${sx + sr} ${sy}`,
    `L ${sx + sw - sr} ${sy}`,
    `Q ${sx + sw} ${sy} ${sx + sw} ${sy + sr}`,
    `L ${sx + sw} ${y + h}`,
  ].join(' ')

  return (
    <g
      style={{
        opacity: groupOpacity,
        transition: 'opacity 150ms var(--ease-spring-soft)',
      }}
    >
      <Rectangle
        {...props}
        fill={isActive ? activeColor : color}
        fillOpacity={isActive ? 0.3 : 0.18}
        radius={r > 0 ? [r, r, 0, 0] : [0, 0, 0, 0]}
      />
      <Rectangle
        x={x}
        y={y}
        width={w}
        height={h}
        radius={r > 0 ? [r, r, 0, 0] : [0, 0, 0, 0]}
        fill={`url(#${patternId})`}
        stroke="none"
        pointerEvents="none"
      />
      {hasLowerStacked ? (
        <path
          d={openBottomPath}
          fill="none"
          stroke={color}
          strokeWidth={strokeW}
          strokeDasharray="3 2"
          strokeLinecap="butt"
          pointerEvents="none"
        />
      ) : (
        <Rectangle
          x={sx}
          y={sy}
          width={sw}
          height={sh}
          radius={sr > 0 ? [sr, sr, 0, 0] : [0, 0, 0, 0]}
          fill="none"
          stroke={color}
          strokeWidth={strokeW}
          strokeDasharray="3 2"
          strokeLinecap="butt"
          pointerEvents="none"
        />
      )}
    </g>
  )
}

function BarTopValueLabel({
  index,
  viewBox,
  value,
  peakIndex,
  totalCount,
  showAllDirect,
  formatValue,
}: LabelProps & {
  peakIndex: number
  totalCount: number
  showAllDirect: boolean
  formatValue: (v: number) => string
}) {
  if (typeof value !== 'number' || value <= 0 || !viewBox || !('width' in viewBox)) return null
  const x = Number(viewBox.x ?? 0)
  const y = Number(viewBox.y ?? 0)
  const w = Number(viewBox.width ?? 0)
  const isPeak = index === peakIndex

  if (isPeak) {
    const label = `峰值 ${formatValue(value)}`
    const pillW = Math.max(52, label.length * 6.4 + 12)
    let cx = x + w / 2
    if (totalCount > 2 && index === totalCount - 1) cx = Math.min(cx, x + w - pillW / 2 + 6)
    else if (totalCount > 2 && index === 0) cx = Math.max(cx, x + pillW / 2 - 6)
    return (
      <g pointerEvents="none">
        <rect
          x={cx - pillW / 2}
          y={y - 22}
          width={pillW}
          height={16}
          rx={8}
          fill="var(--card)"
          fillOpacity={0.94}
          stroke="var(--chart-1, var(--primary))"
          strokeOpacity={0.55}
          strokeWidth={0.9}
        />
        <text
          x={cx}
          y={y - 11}
          textAnchor="middle"
          fill="var(--foreground)"
          fontSize={9.5}
          fontWeight={600}
          style={{ fontVariantNumeric: 'tabular-nums' }}
        >
          {label}
        </text>
      </g>
    )
  }

  if (!showAllDirect || w < 22) return null
  return (
    <text
      x={x + w / 2}
      y={y - 5}
      textAnchor="middle"
      fill="var(--muted-foreground)"
      fontSize={10}
      fontWeight={500}
      pointerEvents="none"
      style={{ fontVariantNumeric: 'tabular-nums' }}
    >
      {formatValue(value)}
    </text>
  )
}

function BarTrendTooltipContent({
  active,
  payload,
  label,
  series,
  formatValue,
  focusSeries,
}: Readonly<{
  active?: boolean
  payload?: readonly RechartsTooltipPayloadItem[]
  label?: string | number
  series: readonly BarTrendSeries[]
  formatValue: (v: number) => string
  focusSeries: string | null
}>) {
  if (!active || !payload || payload.length === 0) return null
  const visible = payload.filter((entry) => Number(entry.value ?? 0) > 0)
  if (visible.length === 0) return null
  const sum = visible.reduce((acc, e) => acc + Number(e.value ?? 0), 0)
  return (
    <ChartTooltipCard
      title={label !== undefined ? String(label) : undefined}
      rows={visible.map((entry) => {
        const def = series.find((s) => s.key === entry.dataKey)
        return {
          key: String(entry.dataKey),
          label: def?.label ?? String(entry.name ?? entry.dataKey),
          value: formatValue(Number(entry.value ?? 0)),
          color: def?.color ?? String(entry.color ?? 'var(--chart-1)'),
          dimmed: focusSeries !== null && focusSeries !== String(entry.dataKey),
        }
      })}
      footer={visible.length > 1 ? { label: '合计', value: formatValue(sum) } : undefined}
    />
  )
}

function defaultFormatUsd(v: number): string {
  if (v >= 1_000_000) return `$${(v / 1_000_000).toFixed(2)}M`
  if (v >= 1_000) return `$${(v / 1_000).toFixed(1)}K`
  return `$${v.toFixed(0)}`
}

export interface BarTrendSeries {
  key: string
  label: string
  color: string
  /** `'solid'` (default) or `'hatched'` (45° diagonal hatch + dashed outline with flush stacked corner stitching). */
  pattern?: 'solid' | 'hatched'
}

export interface BarTrendChartProps {
  title: string
  info?: string
  data: ReadonlyArray<Record<string, string | number>>
  series: readonly BarTrendSeries[]
  stacked?: boolean
  legend?: boolean
  /** Allow clicking legend pills to toggle series visibility (with single-series anti-empty guard). */
  toggleableLegend?: boolean
  formatValue?: (v: number) => string
  action?: ReactNode
  /** Enable Grafana-style hover-reveal fullscreen Inspect Modal with legend stats bar (default true). */
  inspectable?: boolean
  heightClassName?: string
  dataSlot?: string
  className?: string
}

/**
 * Unified spotlight bar chart covering both multi-series trends and dual-track settled/provisional billing:
 * - BoardUI spotlight hover (`cursor={false} offset={14}`, `parseChartTooltipIndex`, dim `0.28`, `--chart-N-active`)
 * - Per-series `pattern: 'solid' | 'hatched'` with automatic flush stacked corner stitching
 * - Interactive legend supporting both hover series isolation and optional click visibility toggling (`toggleableLegend`)
 * - Adaptive bar widths (`<=3: 72, <=8: 60, <=15: 44, <=31: 30, >31: 18`), peak pill, 60%-transparent `AvgReferenceLabel`,
 *   and Grafana fullscreen `DataPanelInspectModal`.
 */
export function BarTrendChart({
  title,
  info,
  data,
  series,
  stacked = false,
  legend = false,
  toggleableLegend = false,
  formatValue = defaultFormatUsd,
  action,
  inspectable = true,
  heightClassName = 'h-60',
  dataSlot = 'bar-trend-chart',
  className,
}: Readonly<BarTrendChartProps>) {
  const uid = useId().replace(/[^a-zA-Z0-9-]/g, '')
  const [hoveredIndex, setHoveredIndex] = useState<number | null>(null)
  const [focusSeries, setFocusSeries] = useState<string | null>(null)
  const [hiddenKeys, setHiddenKeys] = useState<Record<string, boolean>>({})
  const [inspectOpen, setInspectOpen] = useState(false)

  const visibleSeries = useMemo(
    () => (toggleableLegend ? series.filter((s) => !hiddenKeys[s.key]) : series),
    [series, hiddenKeys, toggleableLegend],
  )

  function toggleSeriesKey(key: string) {
    if (!toggleableLegend) {
      setFocusSeries((prev) => (prev === key ? null : key))
      return
    }
    setHiddenKeys((prev) => {
      const next = { ...prev, [key]: !prev[key] }
      const remaining = series.filter((s) => !next[s.key]).length
      if (remaining === 0) return {}
      return next
    })
  }

  const { plotted, avgValue, peakIndex } = useMemo(() => {
    let sum = 0
    let maxVal = 0
    let maxIdx = -1
    const keys = visibleSeries.map((s) => s.key)
    const rows = data.map((row, idx) => {
      let total = 0
      let bottomKey = ''
      let topKey = keys[keys.length - 1] ?? ''
      for (const k of keys) {
        const n = typeof row[k] === 'number' ? Math.max(0, row[k] as number) : 0
        total += n
        if (n > 0) {
          if (!bottomKey) bottomKey = k
          topKey = k
        }
      }
      sum += total
      if (total > maxVal) {
        maxVal = total
        maxIdx = idx
      }
      return { ...row, __total: total, __bottom: bottomKey, __top: topKey }
    })
    return {
      plotted: rows,
      avgValue: rows.length > 0 && sum > 0 ? sum / rows.length : 0,
      peakIndex: maxVal > 0 ? maxIdx : -1,
    }
  }, [data, visibleSeries])

  const barLayout = useMemo(() => computeAdaptiveBarLayout(plotted.length), [plotted.length])
  const showAllDirect = plotted.length <= 10
  const firstTotal = plotted[0]?.__total ?? 0
  const lastTotal = plotted[plotted.length - 1]?.__total ?? 0
  const avgLabelAlign: 'left' | 'right' =
    Math.abs(firstTotal - avgValue) >= Math.abs(lastTotal - avgValue) ? 'left' : 'right'

  const stats = useMemo(
    () => computeNumericSeriesStats(plotted.map((p) => p.__total)),
    [plotted],
  )
  const legendStatItems = useMemo(
    () => [
      { label: '最新', value: stats.latest !== null ? formatValue(stats.latest) : '—' },
      { label: '均值', value: stats.avg !== null ? formatValue(stats.avg) : '—' },
      { label: '最小', value: stats.min !== null ? formatValue(stats.min) : '—' },
      { label: '峰值', value: stats.max !== null ? formatValue(stats.max) : '—', tone: 'accent' as const },
      { label: 'P95', value: stats.p95 !== null ? formatValue(stats.p95) : '—' },
      { label: '周期桶数', value: `${plotted.length}` },
    ],
    [stats, formatValue, plotted.length],
  )

  const hatchedSeries = useMemo(
    () => series.filter((s) => s.pattern === 'hatched'),
    [series],
  )

  function renderTrendPlot(bodyHeightClass: string) {
    return (
      <div
        data-slot="chart-body"
        className={`w-full min-w-0 shrink-0 ${CHART_OUTLINE_RESET_CLASS} ${bodyHeightClass}`}
      >
        <ResponsiveContainer width="100%" height="100%" minHeight={220}>
          <BarChart
            data={plotted}
            margin={{ top: 26, right: 16, bottom: 0, left: 0 }}
            barCategoryGap={barLayout.barCategoryGap}
            onMouseMove={(state) => {
              const idx = parseChartTooltipIndex(state?.activeTooltipIndex, plotted.length)
              setHoveredIndex((prev) => (prev === idx ? prev : idx))
            }}
            onMouseLeave={() => setHoveredIndex(null)}
          >
            {hatchedSeries.length > 0 && (
              <defs>
                {hatchedSeries.map((s) => (
                  <pattern
                    key={s.key}
                    id={`larry-hatch-${uid}-${s.key}`}
                    width={7}
                    height={7}
                    patternUnits="userSpaceOnUse"
                    patternTransform="rotate(45)"
                  >
                    <line
                      x1="0"
                      y1="0"
                      x2="0"
                      y2="7"
                      stroke={s.color}
                      strokeWidth={1.6}
                      strokeOpacity={0.55}
                    />
                  </pattern>
                ))}
              </defs>
            )}
            <CartesianGrid vertical={false} strokeDasharray="3 3" stroke="var(--border)" />
            <XAxis
              dataKey="date"
              tickLine={false}
              axisLine={false}
              minTickGap={18}
              tick={{ fill: 'var(--muted-foreground)', fontSize: 11 }}
            />
            <YAxis
              domain={[0, 'auto']}
              padding={{ top: 24 }}
              tickLine={false}
              axisLine={false}
              width={56}
              tickFormatter={(v) => formatValue(Number(v))}
              tick={{ fill: 'var(--muted-foreground)', fontSize: 11 }}
            />
            <RechartsTooltip
              cursor={false}
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              content={
                <BarTrendTooltipContent
                  series={series}
                  formatValue={formatValue}
                  focusSeries={focusSeries}
                />
              }
            />
            {visibleSeries.map((s) => (
              <Bar
                key={s.key}
                dataKey={s.key}
                name={s.label}
                stackId={stacked ? 'stack' : undefined}
                fill={s.color}
                maxBarSize={barLayout.maxBarSize}
                shape={
                  s.pattern === 'hatched' ? (
                    <HatchedSpotlightBarShape
                      color={s.color}
                      patternId={`larry-hatch-${uid}-${s.key}`}
                      hoveredIndex={hoveredIndex}
                      seriesDimmed={focusSeries !== null && focusSeries !== s.key}
                      stacked={stacked}
                      seriesKey={s.key}
                    />
                  ) : (
                    <SpotlightBarShape
                      color={s.color}
                      hoveredIndex={hoveredIndex}
                      stacked={stacked}
                      seriesKey={s.key}
                      seriesDimmed={focusSeries !== null && focusSeries !== s.key}
                    />
                  )
                }
                isAnimationActive={false}
              >
                <LabelList
                  dataKey={(row: Record<string, unknown>) =>
                    stacked
                      ? row.__top === s.key
                        ? (row.__total as number)
                        : null
                      : (row[s.key] as number)
                  }
                  content={
                    <BarTopValueLabel
                      peakIndex={peakIndex}
                      totalCount={plotted.length}
                      showAllDirect={showAllDirect}
                      formatValue={formatValue}
                    />
                  }
                />
              </Bar>
            ))}
            {avgValue > 0 && (
              <ReferenceLine
                y={avgValue}
                stroke="var(--muted-foreground)"
                strokeDasharray="4 4"
                strokeOpacity={0.6}
                label={<AvgReferenceLabel text={`均值 ${formatValue(avgValue)}`} align={avgLabelAlign} />}
              />
            )}
          </BarChart>
        </ResponsiveContainer>
      </div>
    )
  }

  return (
    <>
      <figure
        data-slot={dataSlot}
        className={`group flex flex-col rounded-[var(--r-card,12px)] border border-border bg-card p-3.5 transition-colors hover:border-foreground/20 ${className ?? ''}`}
      >
        <DataPanelHeader
          title={title}
          info={info}
          peakText={stats.max !== null ? `峰值 ${formatValue(stats.max)}` : null}
          extra={action}
          onInspect={inspectable ? () => setInspectOpen(true) : undefined}
          inspectLabel={`放大查看 ${title}`}
        />

        {renderTrendPlot(heightClassName)}

        {(legend || toggleableLegend) && series.length > 1 && (
          <div className="flex flex-wrap items-center justify-center gap-2 pt-2 text-xs text-muted-foreground">
            {series.map((s) => {
              const hidden = toggleableLegend && Boolean(hiddenKeys[s.key])
              const active = !hidden && focusSeries === s.key
              const dimmed = !hidden && focusSeries !== null && !active
              const legendPatId = `larry-lg-hatch-${uid}-${s.key}`
              return (
                <button
                  key={s.key}
                  type="button"
                  aria-pressed={toggleableLegend ? !hidden : active}
                  onMouseEnter={() => !hidden && setFocusSeries(s.key)}
                  onMouseLeave={() => setFocusSeries(null)}
                  onClick={() => toggleSeriesKey(s.key)}
                  style={{ opacity: dimmed ? 0.38 : 1 }}
                  className={`inline-flex cursor-pointer items-center gap-1.5 rounded-full px-2.5 py-1 text-xs transition-[background-color,border-color,color,box-shadow,opacity,transform] select-none ${
                    hidden
                      ? 'text-muted-foreground/55 line-through hover:bg-muted/50'
                      : active
                        ? 'bg-accent font-medium text-foreground'
                        : 'font-medium text-foreground hover:bg-muted/70'
                  }`}
                >
                  {s.pattern === 'hatched' ? (
                    <svg
                      aria-hidden
                      className={`h-2.5 w-3.5 shrink-0 transition-opacity ${hidden ? 'opacity-35' : ''}`}
                      viewBox="0 0 14 10"
                    >
                      <defs>
                        <pattern
                          id={legendPatId}
                          width={5}
                          height={5}
                          patternUnits="userSpaceOnUse"
                          patternTransform="rotate(45)"
                        >
                          <line x1="0" y1="0" x2="0" y2="5" stroke={s.color} strokeWidth={1.5} strokeOpacity={0.7} />
                        </pattern>
                      </defs>
                      <rect x="0.5" y="0.5" width="13" height="9" rx="2" fill={s.color} fillOpacity={0.22} />
                      <rect
                        x="0.5"
                        y="0.5"
                        width="13"
                        height="9"
                        rx="2"
                        fill={`url(#${legendPatId})`}
                        stroke={s.color}
                        strokeWidth="1"
                        strokeDasharray="2.5 1.5"
                      />
                    </svg>
                  ) : (
                    <span
                      aria-hidden
                      className={`inline-block h-2.5 w-3.5 rounded-[2px] transition-opacity ${hidden ? 'opacity-35' : ''}`}
                      style={{ backgroundColor: s.color }}
                    />
                  )}
                  <span>{s.label}</span>
                </button>
              )
            })}
          </div>
        )}
      </figure>

      {inspectable && (
        <DataPanelInspectModal
          open={inspectOpen}
          onOpenChange={setInspectOpen}
          title={title}
          subtitle={info}
          stats={legendStatItems}
        >
          {renderTrendPlot('h-[360px]')}
        </DataPanelInspectModal>
      )}
    </>
  )
}

export interface InteractiveBarChartProps {
  title: string
  info?: string
  data: readonly DualBarTrendDatum[]
  officialLabel?: string
  unsettledLabel?: string
  formatValue?: (v: number) => string
  action?: ReactNode
  /** Enable Grafana-style hover-reveal fullscreen Inspect Modal with legend stats bar (default true). */
  inspectable?: boolean
  heightClassName?: string
  className?: string
}

/**
 * Dual-track settled + hatched-provisional bar preset delegating directly to unified `BarTrendChart`
 * (zero duplicated Recharts boilerplate, full flush corner stitching & toggleable legend).
 */
export function InteractiveBarChart({
  data,
  officialLabel = '已结算',
  unsettledLabel = '预估在途',
  ...rest
}: Readonly<InteractiveBarChartProps>) {
  const series = useMemo<readonly BarTrendSeries[]>(
    () => [
      { key: 'official', label: officialLabel, color: 'var(--chart-1)', pattern: 'solid' },
      { key: 'unsettled', label: unsettledLabel, color: 'var(--chart-2)', pattern: 'hatched' },
    ],
    [officialLabel, unsettledLabel],
  )
  const rows = useMemo(
    () => data.map((d) => ({ date: d.date, official: d.official, unsettled: d.unsettled })),
    [data],
  )

  return (
    <BarTrendChart
      {...rest}
      data={rows}
      series={series}
      stacked
      legend
      toggleableLegend
      dataSlot="chart-frame"
    />
  )
}
