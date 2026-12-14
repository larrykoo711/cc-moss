// @larry-ui-source: components/console/boardui-charts-suite.tsx
import {
  Area,
  AreaChart,
  Bar,
  BarChart,
  CartesianGrid,
  ComposedChart,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
  type RectangleProps,
} from 'recharts'
import { useId, useMemo, useState } from 'react'
import {
  BoardRechartsTooltip,
  CHART_CROSSHAIR_CURSOR,
  CHART_HOVER_DIM_OPACITY,
  CHART_OUTLINE_RESET_CLASS,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  ChartGlowDot,
  ChartSpotlightBar,
  parseChartTooltipIndex,
  resolveChartActiveColor,
} from './data-display-primitives'

/* -------------------------------------------------------------------------- */
/* Shared BoardUI Period Pill Controls                                        */
/* -------------------------------------------------------------------------- */

function PeriodPills<T extends string>({
  value,
  options,
  onChange,
}: Readonly<{
  value: T
  options: readonly T[]
  onChange: (next: T) => void
}>) {
  return (
    <div className="inline-flex items-center rounded-lg bg-muted/80 p-0.5 text-[11px]">
      {options.map((opt) => (
        <button
          key={opt}
          type="button"
          aria-pressed={value === opt}
          onClick={() => onChange(opt)}
          className={`min-h-8 min-w-8 cursor-pointer rounded-md border border-transparent px-2.5 font-medium transition-[background-color,border-color,color,box-shadow,opacity,transform] sm:h-7 sm:min-h-0 sm:min-w-0 ${
            value === opt
              ? 'bg-card text-foreground shadow-2xs'
              : 'text-muted-foreground hover:text-foreground'
          }`}
        >
          {opt}
        </button>
      ))}
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 1. RevenueChartCard — 12-Month Area vs Dashed Prior Year + Hover Readout   */
/* -------------------------------------------------------------------------- */

export interface PeriodComparisonDatum {
  label: string
  current: number
  previous: number
}

const DEFAULT_REVENUE_12M: readonly PeriodComparisonDatum[] = [
  { label: 'Jan', current: 9840, previous: 8210 },
  { label: 'Feb', current: 10420, previous: 8660 },
  { label: 'Mar', current: 11380, previous: 9650 },
  { label: 'Apr', current: 10960, previous: 9940 },
  { label: 'May', current: 12210, previous: 10580 },
  { label: 'Jun', current: 12740, previous: 10920 },
  { label: 'Jul', current: 13980, previous: 11460 },
  { label: 'Aug', current: 13420, previous: 11830 },
  { label: 'Sep', current: 14210, previous: 12090 },
  { label: 'Oct', current: 14690, previous: 12380 },
  { label: 'Nov', current: 14860, previous: 12260 },
  { label: 'Dec', current: 15640, previous: 12620 },
]

export interface RevenueChartCardProps {
  title?: string
  hoverPrefix?: string
  data?: readonly PeriodComparisonDatum[]
  currentLabel?: string
  previousLabel?: string
  color?: string
  formatValue?: (v: number) => string
  formatTick?: (v: number) => string
  height?: number
  className?: string
}

export function RevenueChartCard({
  title = 'Annual Revenue',
  hoverPrefix = 'Revenue',
  data = DEFAULT_REVENUE_12M,
  currentLabel = 'This year',
  previousLabel = 'Last year',
  color = 'var(--chart-2)',
  formatValue = (v: number) => `$${v.toLocaleString()}`,
  formatTick = (v: number) => `$${Math.round(v / 1000)}k`,
  height = 195,
  className,
}: Readonly<RevenueChartCardProps>) {
  const gradId = useId()
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const totalCur = useMemo(() => data.reduce((a, d) => a + d.current, 0), [data])
  const totalPrev = useMemo(() => data.reduce((a, d) => a + d.previous, 0), [data])
  const active = hoverIdx !== null ? data[hoverIdx] ?? null : null
  const shownCur = active ? active.current : totalCur
  const shownPrev = active ? active.previous : totalPrev
  const pctNum = shownPrev > 0 ? ((shownCur - shownPrev) / shownPrev) * 100 : 0
  const pctText = `${pctNum >= 0 ? '+' : ''}${pctNum.toFixed(1)}%`
  const activeStroke = resolveChartActiveColor(color)

  return (
    <div data-slot="revenue-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <div className="text-[11px] font-medium text-muted-foreground">
            {active ? `${hoverPrefix} · ${active.label}` : title}
          </div>
          <div className="mt-0.5 flex items-baseline gap-2">
            <span className="font-mono text-2xl font-semibold tracking-tight tabular-nums text-foreground">
              {formatValue(shownCur)}
            </span>
            <span
              className={`rounded-full px-2 py-0.5 font-mono text-[10.5px] font-semibold tabular-nums ${
                pctNum < 0 ? 'bg-destructive/12 text-destructive' : 'bg-chart-2/20 text-success'
              }`}
            >
              {pctText}
            </span>
          </div>
          <div className="mt-0.5 text-[11px] tabular-nums text-muted-foreground">
            vs {formatValue(shownPrev)} prior period
          </div>
        </div>
        <div className="flex items-center gap-3 text-[11px] text-muted-foreground">
          <span className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: color }} />
            {currentLabel}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className="h-0.5 w-3 border-t border-dashed border-chart-cursor" />
            {previousLabel}
          </span>
        </div>
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <ComposedChart
            data={[...data]}
            margin={{ top: 8, right: 6, left: -14, bottom: 0 }}
            onMouseMove={(st) => {
              setHoverIdx(parseChartTooltipIndex(st?.activeTooltipIndex, data.length))
            }}
            onMouseLeave={() => setHoverIdx(null)}
          >
            <defs>
              <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor={color} stopOpacity={0.34} />
                <stop offset="100%" stopColor={color} stopOpacity={0.02} />
              </linearGradient>
            </defs>
            <CartesianGrid strokeDasharray="3 3" vertical={false} stroke="var(--border)" />
            <XAxis dataKey="label" axisLine={false} tickLine={false} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            <YAxis axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} tickFormatter={(v: number) => formatTick(v)} />
            <Tooltip
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              cursor={CHART_CROSSHAIR_CURSOR}
              content={<BoardRechartsTooltip formatValue={(v) => formatValue(Number(v))} />}
            />
            <Line
              // chart-exception: BoardUI reference card smooth curve aesthetic
              type="monotone"
              dataKey="previous"
              name={previousLabel}
              stroke="var(--chart-cursor)"
              strokeWidth={1.75}
              strokeDasharray="4 4"
              dot={false}
              activeDot={{ r: 3, fill: 'var(--chart-neutral)', stroke: 'var(--card)', strokeWidth: 1.5 }}
              isAnimationActive={false}
            />
            <Area
              // chart-exception: BoardUI reference card smooth curve aesthetic
              type="monotone"
              dataKey="current"
              name={currentLabel}
              stroke={activeStroke}
              strokeWidth={2.25}
              fill={`url(#${gradId})`}
              activeDot={(props) => <ChartGlowDot cx={props.cx} cy={props.cy} color={color} />}
              isAnimationActive={false}
            />
          </ComposedChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 2. OrdersChartCard — 12-Month YoY Spotlight Bars + Live Hover Headline     */
/* -------------------------------------------------------------------------- */

const DEFAULT_ORDERS_12M: readonly PeriodComparisonDatum[] = [
  { label: 'Jan', current: 1680, previous: 1410 },
  { label: 'Feb', current: 1740, previous: 1480 },
  { label: 'Mar', current: 1920, previous: 1650 },
  { label: 'Apr', current: 1850, previous: 1620 },
  { label: 'May', current: 2040, previous: 1710 },
  { label: 'Jun', current: 2110, previous: 1760 },
  { label: 'Jul', current: 2290, previous: 1840 },
  { label: 'Aug', current: 2180, previous: 1890 },
  { label: 'Sep', current: 2320, previous: 1930 },
  { label: 'Oct', current: 2410, previous: 1970 },
  { label: 'Nov', current: 2360, previous: 1860 },
  { label: 'Dec', current: 2540, previous: 2020 },
]

export interface OrdersChartCardProps {
  title?: string
  hoverPrefix?: string
  data?: readonly PeriodComparisonDatum[]
  currentLabel?: string
  previousLabel?: string
  color?: string
  formatValue?: (v: number) => string
  height?: number
  className?: string
}

export function OrdersChartCard({
  title = 'Total Orders',
  hoverPrefix = 'Orders',
  data = DEFAULT_ORDERS_12M,
  currentLabel = 'This year',
  previousLabel = 'Last year',
  color = 'var(--chart-6)',
  formatValue = (v: number) => v.toLocaleString(),
  height = 195,
  className,
}: Readonly<OrdersChartCardProps>) {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const totalCur = useMemo(() => data.reduce((a, d) => a + d.current, 0), [data])
  const totalPrev = useMemo(() => data.reduce((a, d) => a + d.previous, 0), [data])
  const active = hoverIdx !== null ? data[hoverIdx] ?? null : null
  const shownCur = active ? active.current : totalCur
  const shownPrev = active ? active.previous : totalPrev
  const pctNum = shownPrev > 0 ? ((shownCur - shownPrev) / shownPrev) * 100 : 0
  const pctText = `${pctNum >= 0 ? '+' : ''}${pctNum.toFixed(1)}%`

  return (
    <div data-slot="orders-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <div className="text-[11px] font-medium text-muted-foreground">
            {active ? `${hoverPrefix} · ${active.label}` : title}
          </div>
          <div className="mt-0.5 flex items-baseline gap-2">
            <span className="font-mono text-2xl font-semibold tracking-tight tabular-nums text-foreground">
              {formatValue(shownCur)}
            </span>
            <span
              className={`rounded-full px-2 py-0.5 font-mono text-[10.5px] font-semibold tabular-nums ${
                pctNum < 0 ? 'bg-destructive/12 text-destructive' : 'bg-chart-6/15 text-chart-6'
              }`}
            >
              {pctText}
            </span>
          </div>
          <div className="mt-0.5 text-[11px] tabular-nums text-muted-foreground">
            vs {formatValue(shownPrev)} {previousLabel.toLowerCase()}
          </div>
        </div>
        <div className="flex items-center gap-3 text-[11px] text-muted-foreground">
          <span className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-xs" style={{ backgroundColor: color }} />
            {currentLabel}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2 rounded-xs bg-chart-track" />
            {previousLabel}
          </span>
        </div>
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <BarChart
            data={[...data]}
            barGap={3}
            margin={{ top: 8, right: 4, left: -16, bottom: 0 }}
            onMouseMove={(st) => {
              setHoverIdx(parseChartTooltipIndex(st?.activeTooltipIndex, data.length))
            }}
            onMouseLeave={() => setHoverIdx(null)}
          >
            <CartesianGrid strokeDasharray="3 3" vertical={false} stroke="var(--border)" />
            <XAxis dataKey="label" axisLine={false} tickLine={false} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            <YAxis axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} />
            <Tooltip
              cursor={false}
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              content={<BoardRechartsTooltip formatValue={(v) => formatValue(Number(v))} />}
            />
            <Bar
              dataKey="previous"
              name={previousLabel}
              fill="var(--chart-track)"
              maxBarSize={12}
              isAnimationActive={false}
              shape={(shapeProps: unknown) => (
                <ChartSpotlightBar
                  {...(shapeProps as RectangleProps & { index?: number })}
                  color="var(--chart-track)"
                  activeColor="var(--chart-neutral)"
                  hoveredIndex={hoverIdx}
                  maxRadius={4}
                />
              )}
            />
            <Bar
              dataKey="current"
              name={currentLabel}
              fill={color}
              maxBarSize={12}
              isAnimationActive={false}
              shape={(shapeProps: unknown) => (
                <ChartSpotlightBar
                  {...(shapeProps as RectangleProps & { index?: number })}
                  color={color}
                  hoveredIndex={hoverIdx}
                  maxRadius={4}
                />
              )}
            />
          </BarChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 3. EarningsChartCard — Multi-Hue Bars + Spotlight Hover + Series Isolate   */
/* -------------------------------------------------------------------------- */

export interface BoardChartSeriesDef {
  key: string
  label: string
  color: string
  activeColor?: string
  total?: string
}

const DEFAULT_EARNINGS_SERIES: readonly BoardChartSeriesDef[] = [
  { key: 'net', label: 'Net', color: 'var(--chart-7)' },
  { key: 'payout', label: 'Payout', color: 'var(--chart-4)' },
  { key: 'fees', label: 'Fees', color: 'var(--chart-5)' },
]

const DEFAULT_EARNINGS_DATA: readonly Record<string, string | number>[] = [
  { month: 'Jan', net: 4200, payout: 3400, fees: 620 },
  { month: 'Feb', net: 4950, payout: 3980, fees: 690 },
  { month: 'Mar', net: 4680, payout: 3720, fees: 640 },
  { month: 'Apr', net: 5640, payout: 4480, fees: 760 },
  { month: 'May', net: 6280, payout: 4920, fees: 830 },
  { month: 'Jun', net: 7120, payout: 5580, fees: 910 },
]

export interface EarningsChartCardProps {
  title?: string
  hoverPrefix?: string
  deltaText?: string
  data?: readonly Record<string, string | number>[]
  series?: readonly BoardChartSeriesDef[]
  xKey?: string
  primaryKey?: string
  defaultMode?: 'Grouped' | 'Stacked'
  formatValue?: (v: number) => string
  formatTick?: (v: number) => string
  height?: number
  className?: string
}

export function EarningsChartCard({
  title = 'Net Earnings (H1)',
  hoverPrefix = 'Net Earnings',
  deltaText = '+22.8%',
  data = DEFAULT_EARNINGS_DATA,
  series = DEFAULT_EARNINGS_SERIES,
  xKey = 'month',
  primaryKey,
  defaultMode = 'Grouped',
  formatValue = (v: number) => `$${v.toLocaleString()}`,
  formatTick = (v: number) => `$${(v / 1000).toFixed(0)}k`,
  height = 195,
  className,
}: Readonly<EarningsChartCardProps>) {
  const [stacked, setStacked] = useState<'Grouped' | 'Stacked'>(defaultMode)
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const [focusKey, setFocusKey] = useState<string | null>(null)

  const headlineKey = primaryKey ?? series[0]?.key ?? 'net'
  const plotted = useMemo<Record<string, string | number>[]>(() => {
    const topKey = series[series.length - 1]?.key ?? ''
    return data.map((row) => ({ ...row, __top: topKey }))
  }, [data, series])

  const totalPrimary = useMemo(
    () => data.reduce((a, d) => a + (typeof d[headlineKey] === 'number' ? (d[headlineKey] as number) : 0), 0),
    [data, headlineKey],
  )
  const active = hoverIdx !== null ? plotted[hoverIdx] ?? null : null
  const activeVal = active && typeof active[headlineKey] === 'number' ? (active[headlineKey] as number) : totalPrimary

  return (
    <div data-slot="earnings-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <div className="text-[11px] font-medium text-muted-foreground">
            {active ? `${hoverPrefix} · ${String(active[xKey] ?? '')}` : title}
          </div>
          <div className="mt-0.5 flex items-baseline gap-2">
            <span className="font-mono text-2xl font-semibold tabular-nums text-foreground">
              {formatValue(activeVal)}
            </span>
            {deltaText && (
              <span
                className={`rounded-full px-2 py-0.5 font-mono text-[10.5px] font-semibold tabular-nums ${
                  deltaText.trim().startsWith('-')
                    ? 'bg-destructive/12 text-destructive'
                    : 'bg-chart-7/18 text-success'
                }`}
              >
                {deltaText}
              </span>
            )}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1 text-[11px]">
            {series.map((s) => {
              const isFocus = focusKey === s.key
              const isDim = focusKey !== null && !isFocus
              return (
                <button
                  key={s.key}
                  type="button"
                  aria-pressed={isFocus}
                  onMouseEnter={() => setFocusKey(s.key)}
                  onMouseLeave={() => setFocusKey(null)}
                  onFocus={() => setFocusKey(s.key)}
                  onBlur={() => setFocusKey(null)}
                  onClick={() => setFocusKey((prev) => (prev === s.key ? null : s.key))}
                  style={{ opacity: isDim ? 0.4 : 1 }}
                  className={`inline-flex min-h-8 cursor-pointer items-center gap-1 rounded-md px-1.5 py-0.5 text-muted-foreground transition-[background-color,border-color,color,box-shadow,opacity,transform] hover:bg-accent hover:text-foreground sm:min-h-0 ${
                    isFocus ? 'bg-accent text-foreground' : ''
                  }`}
                >
                  <span aria-hidden="true" className="size-2 rounded-xs" style={{ backgroundColor: s.color }} />
                  <span>{s.label}</span>
                </button>
              )
            })}
          </div>
          <PeriodPills value={stacked} options={['Grouped', 'Stacked']} onChange={setStacked} />
        </div>
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <BarChart
            data={plotted}
            barGap={4}
            margin={{ top: 8, right: 4, left: -14, bottom: 0 }}
            onMouseMove={(st) => {
              setHoverIdx(parseChartTooltipIndex(st?.activeTooltipIndex, plotted.length))
            }}
            onMouseLeave={() => setHoverIdx(null)}
          >
            <CartesianGrid strokeDasharray="3 3" vertical={false} stroke="var(--border)" />
            <XAxis dataKey={xKey} axisLine={false} tickLine={false} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            <YAxis axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} tickFormatter={(v: number) => formatTick(v)} />
            <Tooltip
              cursor={false}
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              content={
                <BoardRechartsTooltip
                  formatValue={(v) => formatValue(Number(v))}
                  showTotal={stacked === 'Stacked'}
                  focusedKey={focusKey}
                />
              }
            />
            {series.map((s) => (
              <Bar
                key={s.key}
                dataKey={s.key}
                name={s.label}
                stackId={stacked === 'Stacked' ? 'e' : undefined}
                fill={s.color}
                maxBarSize={18}
                isAnimationActive={false}
                shape={(shapeProps: unknown) => (
                  <ChartSpotlightBar
                    {...(shapeProps as RectangleProps & { index?: number; payload?: Record<string, unknown> })}
                    color={s.color}
                    hoveredIndex={hoverIdx}
                    stacked={stacked === 'Stacked'}
                    seriesKey={s.key}
                    seriesDimmed={focusKey !== null && focusKey !== s.key}
                    maxRadius={5}
                  />
                )}
              />
            ))}
          </BarChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 4. AreaChartCard — Multi-Hue Series + Hover/Click Isolation                */
/* -------------------------------------------------------------------------- */

const DEFAULT_AREA_SERIES: readonly BoardChartSeriesDef[] = [
  { key: 'web', label: 'Web', total: '2.52K', color: 'var(--chart-6)', activeColor: 'var(--chart-6-active)' },
  { key: 'mobile', label: 'Mobile', total: '1.66K', color: 'var(--chart-1)', activeColor: 'var(--chart-1-active)' },
  { key: 'api', label: 'API', total: '1.31K', color: 'var(--chart-5)', activeColor: 'var(--chart-5-active)' },
]

const DEFAULT_AREA_DATA: readonly Record<string, string | number>[] = [
  { month: 'Jan', web: 310, mobile: 195, api: 145 },
  { month: 'Feb', web: 365, mobile: 228, api: 172 },
  { month: 'Mar', web: 392, mobile: 254, api: 196 },
  { month: 'Apr', web: 448, mobile: 288, api: 224 },
  { month: 'May', web: 486, mobile: 326, api: 262 },
  { month: 'Jun', web: 524, mobile: 368, api: 312 },
]

export interface AreaChartCardProps {
  data?: readonly Record<string, string | number>[]
  series?: readonly BoardChartSeriesDef[]
  xKey?: string
  defaultMode?: 'Stacked' | 'Overlap'
  formatValue?: (v: number) => string
  height?: number
  className?: string
}

export function AreaChartCard({
  data = DEFAULT_AREA_DATA,
  series = DEFAULT_AREA_SERIES,
  xKey = 'month',
  defaultMode = 'Stacked',
  formatValue = (v: number) => `${v.toLocaleString()} req`,
  height = 195,
  className,
}: Readonly<AreaChartCardProps>) {
  const uid = useId()
  const [mode, setMode] = useState<'Stacked' | 'Overlap'>(defaultMode)
  const [lockedKey, setLockedKey] = useState<string | null>(null)
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const focusKey = hoveredKey ?? lockedKey

  const seriesTotals = useMemo(
    () =>
      Object.fromEntries(
        series.map((s) => {
          if (s.total) return [s.key, s.total]
          const sum = data.reduce((acc, row) => acc + (typeof row[s.key] === 'number' ? (row[s.key] as number) : 0), 0)
          return [s.key, sum >= 1000 ? `${(sum / 1000).toFixed(2)}K` : sum.toLocaleString()]
        }),
      ),
    [data, series],
  )

  return (
    <div data-slot="area-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          {series.map((s) => {
            const active = focusKey === s.key
            const dimmed = focusKey !== null && !active
            return (
              <button
                key={s.key}
                type="button"
                aria-pressed={lockedKey === s.key}
                onMouseEnter={() => setHoveredKey(s.key)}
                onMouseLeave={() => setHoveredKey(null)}
                onClick={() => setLockedKey((prev) => (prev === s.key ? null : s.key))}
                className={`min-h-8 cursor-pointer rounded-lg border px-2.5 py-1 text-left transition-[background-color,border-color,color,box-shadow,opacity,transform] sm:min-h-0 ${
                  active
                    ? 'border-border-control bg-muted/75 shadow-2xs'
                    : 'border-transparent bg-muted/40 hover:bg-muted/70'
                }`}
                style={{ opacity: dimmed ? 0.38 : 1 }}
              >
                <div className="flex items-center gap-1.5 text-[10.5px] text-muted-foreground">
                  <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: s.color }} />
                  <span>{s.label}</span>
                </div>
                <div className="font-mono text-xs font-semibold tabular-nums text-foreground">
                  {seriesTotals[s.key]}
                </div>
              </button>
            )
          })}
        </div>
        <PeriodPills value={mode} options={['Stacked', 'Overlap']} onChange={setMode} />
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <AreaChart data={[...data]} margin={{ top: 8, right: 6, left: -16, bottom: 0 }}>
            <defs>
              {series.map((s) => (
                <linearGradient key={s.key} id={`${uid}-${s.key}`} x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stopColor={s.color} stopOpacity={0.34} />
                  <stop offset="100%" stopColor={s.color} stopOpacity={0.02} />
                </linearGradient>
              ))}
            </defs>
            <CartesianGrid strokeDasharray="3 3" vertical={false} stroke="var(--border)" />
            <XAxis dataKey={xKey} axisLine={false} tickLine={false} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            <YAxis axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} />
            <Tooltip
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              cursor={CHART_CROSSHAIR_CURSOR}
              content={
                <BoardRechartsTooltip
                  formatValue={(v) => formatValue(Number(v))}
                  showTotal={mode === 'Stacked'}
                  focusedKey={focusKey}
                />
              }
            />
            {series.map((s) => {
              const dimmed = focusKey !== null && focusKey !== s.key
              const strokeCol = s.activeColor ?? resolveChartActiveColor(s.color)
              return (
                <Area
                  key={s.key}
                  // chart-exception: BoardUI reference card smooth curve aesthetic
                  type="monotone"
                  dataKey={s.key}
                  name={s.label}
                  stackId={mode === 'Stacked' ? '1' : undefined}
                  stroke={strokeCol}
                  strokeWidth={dimmed ? 1.2 : 2.15}
                  strokeOpacity={dimmed ? 0.2 : 1}
                  fill={`url(#${uid}-${s.key})`}
                  fillOpacity={dimmed ? 0.1 : 1}
                  isAnimationActive={false}
                  activeDot={(props) =>
                    dimmed ? (
                      <g />
                    ) : (
                      <ChartGlowDot cx={props.cx} cy={props.cy} color={s.color} />
                    )
                  }
                />
              )
            })}
          </AreaChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 5. LineChartCard — Vibrant Multi-Hue Lines + Legend Hover Isolation        */
/* -------------------------------------------------------------------------- */

const DEFAULT_LINE_SERIES: readonly BoardChartSeriesDef[] = [
  { key: 'direct', label: 'Direct', color: 'var(--chart-6)' },
  { key: 'organic', label: 'Organic', color: 'var(--chart-3)' },
  { key: 'referral', label: 'Referral', color: 'var(--chart-2)' },
]

const DEFAULT_LINE_DATA: readonly Record<string, string | number>[] = [
  { d: 'Mon', direct: 420, organic: 310, referral: 185 },
  { d: 'Tue', direct: 510, organic: 365, referral: 224 },
  { d: 'Wed', direct: 485, organic: 412, referral: 248 },
  { d: 'Thu', direct: 615, organic: 458, referral: 295 },
  { d: 'Fri', direct: 690, organic: 518, referral: 332 },
  { d: 'Sat', direct: 638, organic: 472, referral: 304 },
  { d: 'Sun', direct: 745, organic: 556, referral: 378 },
]

export interface LineChartCardProps {
  data?: readonly Record<string, string | number>[]
  series?: readonly BoardChartSeriesDef[]
  xKey?: string
  unitLabel?: string
  formatValue?: (v: number) => string
  height?: number
  className?: string
}

export function LineChartCard({
  data = DEFAULT_LINE_DATA,
  series = DEFAULT_LINE_SERIES,
  xKey = 'd',
  unitLabel = 'sessions',
  formatValue = (v: number) => v.toLocaleString(),
  height = 195,
  className,
}: Readonly<LineChartCardProps>) {
  const [lockedKey, setLockedKey] = useState<string | null>(null)
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const focusKey = hoveredKey ?? lockedKey

  const grandTotal = useMemo(
    () =>
      data.reduce(
        (acc, row) =>
          acc +
          series.reduce((sAcc, s) => sAcc + (typeof row[s.key] === 'number' ? (row[s.key] as number) : 0), 0),
        0,
      ),
    [data, series],
  )
  const activeRow = hoverIdx !== null ? data[hoverIdx] ?? null : null
  const headlineTotal = activeRow
    ? series.reduce((acc, s) => acc + (typeof activeRow[s.key] === 'number' ? (activeRow[s.key] as number) : 0), 0)
    : grandTotal

  return (
    <div data-slot="line-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-baseline gap-2">
          <span className="font-mono text-lg font-semibold tabular-nums text-foreground">
            {formatValue(headlineTotal)}
            {unitLabel ? ` ${unitLabel}` : ''}
          </span>
          {activeRow && (
            <span className="font-mono text-[11px] text-muted-foreground">
              {String(activeRow[xKey] ?? '')}
            </span>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
          {series.map((s) => {
            const active = focusKey === s.key
            const dimmed = focusKey !== null && !active
            return (
              <button
                key={s.key}
                type="button"
                aria-pressed={lockedKey === s.key}
                onMouseEnter={() => setHoveredKey(s.key)}
                onMouseLeave={() => setHoveredKey(null)}
                onClick={() => setLockedKey((prev) => (prev === s.key ? null : s.key))}
                style={{ opacity: dimmed ? 0.38 : 1 }}
                className={`inline-flex min-h-8 cursor-pointer items-center gap-1.5 rounded-md px-2 py-0.5 text-muted-foreground transition-[background-color,border-color,color,box-shadow,opacity,transform] hover:bg-accent hover:text-foreground sm:min-h-0 ${
                  active ? 'bg-accent text-foreground' : ''
                }`}
              >
                <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: s.color }} />
                <span>{s.label}</span>
              </button>
            )
          })}
        </div>
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <LineChart
            data={[...data]}
            margin={{ top: 8, right: 8, left: -16, bottom: 0 }}
            onMouseMove={(st) => {
              setHoverIdx(parseChartTooltipIndex(st?.activeTooltipIndex, data.length))
            }}
            onMouseLeave={() => setHoverIdx(null)}
          >
            <CartesianGrid strokeDasharray="3 3" vertical={false} stroke="var(--border)" />
            <XAxis dataKey={xKey} axisLine={false} tickLine={false} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            <YAxis axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} />
            <Tooltip
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              cursor={CHART_CROSSHAIR_CURSOR}
              content={<BoardRechartsTooltip formatValue={(v) => formatValue(Number(v))} focusedKey={focusKey} showTotal />}
            />
            {series.map((s) => {
              const dimmed = focusKey !== null && focusKey !== s.key
              return (
                <Line
                  key={s.key}
                  // chart-exception: BoardUI reference card smooth curve aesthetic
                  type="monotone"
                  dataKey={s.key}
                  name={s.label}
                  stroke={s.color}
                  strokeWidth={dimmed ? 1.25 : 2.3}
                  strokeOpacity={dimmed ? 0.18 : 1}
                  dot={false}
                  isAnimationActive={false}
                  activeDot={(props) =>
                    dimmed ? (
                      <g />
                    ) : (
                      <ChartGlowDot cx={props.cx} cy={props.cy} color={s.color} />
                    )
                  }
                />
              )
            })}
          </LineChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 6. ComboChartCard — Spotlight Bars + Pulsing Line + Series Isolation       */
/* -------------------------------------------------------------------------- */

export interface ComboChartDatum {
  label: string
  bar: number
  line: number
}

const DEFAULT_COMBO_DATA: readonly ComboChartDatum[] = [
  { label: 'Jan', bar: 820, line: 3.1 },
  { label: 'Feb', bar: 960, line: 3.5 },
  { label: 'Mar', bar: 1120, line: 3.4 },
  { label: 'Apr', bar: 1280, line: 4.0 },
  { label: 'May', bar: 1410, line: 4.3 },
  { label: 'Jun', bar: 1580, line: 4.7 },
]

export interface ComboChartCardProps {
  data?: readonly ComboChartDatum[]
  barLabel?: string
  lineLabel?: string
  barColor?: string
  lineColor?: string
  formatBarValue?: (v: number) => string
  formatLineValue?: (v: number) => string
  height?: number
  className?: string
}

export function ComboChartCard({
  data = DEFAULT_COMBO_DATA,
  barLabel = 'Volume',
  lineLabel = 'Conversion %',
  barColor = 'var(--chart-4)',
  lineColor = 'var(--chart-3)',
  formatBarValue = (v: number) => v.toLocaleString(),
  formatLineValue = (v: number) => `${v}%`,
  height = 195,
  className,
}: Readonly<ComboChartCardProps>) {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const [focusSeries, setFocusSeries] = useState<'bar' | 'line' | null>(null)
  const active = hoverIdx !== null ? data[hoverIdx] ?? null : null
  const peakLine = useMemo(() => Math.max(...data.map((d) => d.line), 0), [data])
  const lineStroke = resolveChartActiveColor(lineColor)

  return (
    <div data-slot="combo-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            aria-pressed={focusSeries === 'bar'}
            onMouseEnter={() => setFocusSeries('bar')}
            onMouseLeave={() => setFocusSeries(null)}
            onFocus={() => setFocusSeries('bar')}
            onBlur={() => setFocusSeries(null)}
            onClick={() => setFocusSeries((prev) => (prev === 'bar' ? null : 'bar'))}
            style={{ opacity: focusSeries === 'line' ? 0.4 : 1 }}
            className={`inline-flex min-h-8 cursor-pointer items-center gap-1.5 rounded-md px-2 py-0.5 font-medium transition-[background-color,border-color,color,box-shadow,opacity,transform] hover:bg-accent sm:min-h-0 ${
              focusSeries === 'bar' ? 'bg-accent text-foreground' : 'text-foreground'
            }`}
          >
            <span aria-hidden="true" className="size-2.5 rounded-xs" style={{ backgroundColor: barColor }} />
            <span>{barLabel}</span>
          </button>
          <button
            type="button"
            aria-pressed={focusSeries === 'line'}
            onMouseEnter={() => setFocusSeries('line')}
            onMouseLeave={() => setFocusSeries(null)}
            onFocus={() => setFocusSeries('line')}
            onBlur={() => setFocusSeries(null)}
            onClick={() => setFocusSeries((prev) => (prev === 'line' ? null : 'line'))}
            style={{ opacity: focusSeries === 'bar' ? 0.4 : 1 }}
            className={`inline-flex min-h-8 cursor-pointer items-center gap-1.5 rounded-md px-2 py-0.5 font-medium transition-[background-color,border-color,color,box-shadow,opacity,transform] hover:bg-accent sm:min-h-0 ${
              focusSeries === 'line' ? 'bg-accent text-foreground' : 'text-foreground'
            }`}
          >
            <span aria-hidden="true" className="h-0.5 w-3 rounded-full" style={{ backgroundColor: lineColor }} />
            <span>{lineLabel}</span>
          </button>
        </div>
        <span className="inline-flex items-center gap-1.5 rounded-full bg-muted px-2 py-0.5 font-mono text-[11px] font-semibold tabular-nums text-foreground">
          <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: lineColor }} />
          <span>
            {active ? `${active.label} · ${formatLineValue(active.line)}` : `Peak ${formatLineValue(peakLine)}`}
          </span>
        </span>
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <ComposedChart
            data={[...data]}
            margin={{ top: 8, right: 6, left: -16, bottom: 0 }}
            onMouseMove={(st) => {
              setHoverIdx(parseChartTooltipIndex(st?.activeTooltipIndex, data.length))
            }}
            onMouseLeave={() => setHoverIdx(null)}
          >
            <CartesianGrid strokeDasharray="3 3" vertical={false} stroke="var(--border)" />
            <XAxis dataKey="label" axisLine={false} tickLine={false} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            <YAxis yAxisId="vol" axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} />
            <YAxis yAxisId="rate" orientation="right" axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} tickFormatter={(v: number) => formatLineValue(v)} />
            <Tooltip
              cursor={false}
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              content={
                <BoardRechartsTooltip
                  formatValue={(v, _name, dataKey) =>
                    dataKey === 'line' ? formatLineValue(Number(v)) : formatBarValue(Number(v))
                  }
                  focusedKey={focusSeries}
                />
              }
            />
            <Bar
              yAxisId="vol"
              dataKey="bar"
              name={barLabel}
              fill={barColor}
              maxBarSize={24}
              isAnimationActive={false}
              shape={(shapeProps: unknown) => (
                <ChartSpotlightBar
                  {...(shapeProps as RectangleProps & { index?: number })}
                  color={barColor}
                  hoveredIndex={hoverIdx}
                  seriesDimmed={focusSeries === 'line'}
                  maxRadius={6}
                />
              )}
            />
            <Line
              yAxisId="rate"
              // chart-exception: BoardUI reference card smooth curve aesthetic
              type="monotone"
              dataKey="line"
              name={lineLabel}
              stroke={lineStroke}
              strokeWidth={focusSeries === 'bar' ? 1.4 : 2.4}
              strokeOpacity={focusSeries === 'bar' ? 0.24 : 1}
              dot={{ r: 3.5, fill: 'var(--card)', stroke: lineStroke, strokeWidth: 2 }}
              isAnimationActive={false}
              activeDot={(props) => <ChartGlowDot cx={props.cx} cy={props.cy} color={lineColor} />}
            />
          </ComposedChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 7. FunnelChartCard — Centered Multi-Hue Conversion Funnel + Hover Isolate  */
/* -------------------------------------------------------------------------- */

export interface FunnelStageDatum {
  label: string
  count: number
  color?: string
}

const DEFAULT_FUNNEL_STAGES: readonly FunnelStageDatum[] = [
  { label: 'Visits', count: 14200, color: 'var(--chart-6)' },
  { label: 'Signups', count: 6840, color: 'var(--chart-4)' },
  { label: 'Activated', count: 3920, color: 'var(--chart-1)' },
  { label: 'Converted', count: 2140, color: 'var(--chart-7)' },
]

export function FunnelChartCard({
  stages = DEFAULT_FUNNEL_STAGES,
  formatValue = (v: number) => v.toLocaleString(),
  className,
}: Readonly<{
  stages?: readonly FunnelStageDatum[]
  formatValue?: (v: number) => string
  className?: string
}>) {
  const [hovered, setHovered] = useState<string | null>(null)
  const max = Math.max(stages[0]?.count ?? 1, 1)

  return (
    <div data-slot="funnel-chart-card" className={`space-y-2.5 ${className ?? ''}`}>
      {stages.map((stage, i) => {
        const pctOfMax = Math.round((stage.count / max) * 100)
        const prev = i > 0 ? stages[i - 1]!.count : null
        const stepRate = prev && prev > 0 ? Math.round((stage.count / prev) * 100) : 100
        const color = stage.color ?? CHART_PALETTE_SEQUENCE[i % CHART_PALETTE_SEQUENCE.length]!
        const isActive = hovered === stage.label
        const dimmed = hovered !== null && !isActive
        return (
          <button
            key={stage.label}
            type="button"
            aria-pressed={isActive}
            onMouseEnter={() => setHovered(stage.label)}
            onMouseLeave={() => setHovered(null)}
            onFocus={() => setHovered(stage.label)}
            onBlur={() => setHovered(null)}
            onClick={() => setHovered((prev) => (prev === stage.label ? null : stage.label))}
            className="block w-full cursor-pointer space-y-1 text-left transition-opacity duration-150"
            style={{ opacity: dimmed ? CHART_HOVER_DIM_OPACITY + 0.08 : 1 }}
          >
            <div className="flex items-center justify-between text-xs">
              <span className="flex items-center gap-1.5 font-medium text-foreground">
                <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: color }} />
                {stage.label}
              </span>
              <span className="flex items-center gap-2 font-mono tabular-nums">
                <span className="font-semibold text-foreground">{formatValue(stage.count)}</span>
                <span className="rounded-md bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                  {i === 0 ? '100%' : `${stepRate}% step`}
                </span>
              </span>
            </div>
            <div className="flex h-7 w-full items-center justify-center rounded-lg bg-chart-track/60 px-1">
              <div
                className="h-5 rounded-md transition-[width,background-color,opacity,transform] duration-200 motion-reduce:transform-none"
                style={{
                  width: `${Math.max(16, pctOfMax)}%`,
                  backgroundColor: isActive ? resolveChartActiveColor(color) : color,
                  transform: isActive ? 'scaleY(1.08)' : undefined,
                }}
              />
            </div>
          </button>
        )
      })}
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 8. StageBarsCard — Multi-Hue Pipeline Stage Bars + Live Hover Readout      */
/* -------------------------------------------------------------------------- */

export interface StageBarDatum {
  label: string
  value: number
  pct?: number
  color?: string
}

const DEFAULT_PIPELINE_STAGES: readonly StageBarDatum[] = [
  { label: 'Discovery', value: 48200, pct: 100, color: 'var(--chart-6)' },
  { label: 'Qualified', value: 36900, pct: 77, color: 'var(--chart-4)' },
  { label: 'Proposal', value: 24400, pct: 51, color: 'var(--chart-5)' },
  { label: 'Negotiation', value: 16800, pct: 35, color: 'var(--chart-10)' },
  { label: 'Closed Won', value: 12100, pct: 25, color: 'var(--chart-7)' },
]

export function StageBarsCard({
  title = 'Pipeline Value',
  hoverPrefix = 'Pipeline',
  stages = DEFAULT_PIPELINE_STAGES,
  formatValue = (v: number) => `$${(v / 1000).toFixed(1)}K`,
  className,
}: Readonly<{
  title?: string
  hoverPrefix?: string
  stages?: readonly StageBarDatum[]
  formatValue?: (v: number) => string
  className?: string
}>) {
  const [hovered, setHovered] = useState<string | null>(null)
  const totalValue = useMemo(() => stages.reduce((acc, s) => acc + s.value, 0), [stages])
  const maxValue = useMemo(() => Math.max(...stages.map((s) => s.value), 1), [stages])
  const activeStage = stages.find((s) => s.label === hovered) ?? null

  return (
    <div data-slot="stage-bars-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex items-baseline justify-between">
        <span className="text-xs font-medium text-muted-foreground">
          {activeStage ? `${hoverPrefix} · ${activeStage.label}` : title}
        </span>
        <span className="font-mono text-lg font-semibold tabular-nums text-foreground">
          {formatValue(activeStage ? activeStage.value : totalValue)}
        </span>
      </div>
      <div className="space-y-2.5">
        {stages.map((row, idx) => {
          const pct = row.pct ?? Math.round((row.value / maxValue) * 100)
          const color = row.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!
          const isActive = hovered === row.label
          const dimmed = hovered !== null && !isActive
          return (
            <button
              key={row.label}
              type="button"
              aria-pressed={isActive}
              onMouseEnter={() => setHovered(row.label)}
              onMouseLeave={() => setHovered(null)}
              onFocus={() => setHovered(row.label)}
              onBlur={() => setHovered(null)}
              onClick={() => setHovered((prev) => (prev === row.label ? null : row.label))}
              className="block w-full cursor-pointer space-y-1 text-left transition-opacity duration-150"
              style={{ opacity: dimmed ? CHART_HOVER_DIM_OPACITY + 0.08 : 1 }}
            >
              <div className="flex items-center justify-between text-xs">
                <span className="flex items-center gap-1.5 font-medium text-foreground">
                  <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: color }} />
                  {row.label}
                </span>
                <span className="font-mono tabular-nums text-muted-foreground">
                  <strong className="font-semibold text-foreground">{formatValue(row.value)}</strong> · {pct}%
                </span>
              </div>
              <div className="h-2.5 w-full overflow-hidden rounded-full bg-chart-track">
                <div
                  className="h-full rounded-full transition-[width,background-color,opacity] duration-200"
                  style={{
                    width: `${pct}%`,
                    backgroundColor: isActive ? resolveChartActiveColor(color) : color,
                  }}
                />
              </div>
            </button>
          )
        })}
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 9. BarListCard — Soft Multi-Hue Inline Share Bars + Sibling Spotlight      */
/* -------------------------------------------------------------------------- */

export interface BarListRowDatum {
  name: string
  count: number
  color?: string
}

const DEFAULT_BAR_LIST_SETS: Readonly<Record<string, readonly BarListRowDatum[]>> = {
  Endpoints: [
    { name: '/v1/responses', count: 48200, color: 'var(--chart-6)' },
    { name: '/v1/chat/completions', count: 34900, color: 'var(--chart-1)' },
    { name: '/v1/images/generations', count: 21400, color: 'var(--chart-3)' },
    { name: '/v1/embeddings', count: 14800, color: 'var(--chart-5)' },
    { name: '/v1/audio/speech', count: 8900, color: 'var(--chart-10)' },
  ],
  Regions: [
    { name: 'us-east-1', count: 52100, color: 'var(--chart-6)' },
    { name: 'eu-central-1', count: 31800, color: 'var(--chart-7)' },
    { name: 'ap-northeast-1', count: 26400, color: 'var(--chart-4)' },
    { name: 'us-west-2', count: 16200, color: 'var(--chart-9)' },
    { name: 'ap-southeast-1', count: 9400, color: 'var(--chart-8)' },
  ],
}

export function BarListCard({
  title = 'Top Traffic',
  tabs,
  items,
  formatValue = (v: number) => `${(v / 1000).toFixed(1)}K`,
  className,
}: Readonly<{
  title?: string
  tabs?: Readonly<Record<string, readonly BarListRowDatum[]>>
  items?: readonly BarListRowDatum[]
  formatValue?: (v: number) => string
  className?: string
}>) {
  const effectiveTabs = items ? undefined : (tabs ?? DEFAULT_BAR_LIST_SETS)
  const tabKeys = useMemo(() => (effectiveTabs ? Object.keys(effectiveTabs) : []), [effectiveTabs])
  const [tab, setTab] = useState<string>(tabKeys[0] ?? 'Endpoints')
  const [hoveredName, setHoveredName] = useState<string | null>(null)

  const rows = items ?? (effectiveTabs?.[tab] ?? effectiveTabs?.[tabKeys[0] ?? ''] ?? [])
  const max = Math.max(...rows.map((r) => r.count), 1)
  const total = Math.max(rows.reduce((a, r) => a + r.count, 0), 1)

  return (
    <div data-slot="bar-list-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-muted-foreground">{title}</span>
        {tabKeys.length > 1 && (
          <PeriodPills
            value={tab}
            options={tabKeys}
            onChange={(next) => {
              setTab(next)
              setHoveredName(null)
            }}
          />
        )}
      </div>

      <div className="space-y-1.5">
        {rows.map((row, idx) => {
          const pct = Math.max(12, Math.round((row.count / max) * 100))
          const sharePct = ((row.count / total) * 100).toFixed(1)
          const color = row.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!
          const isActive = hoveredName === row.name
          const dimmed = hoveredName !== null && !isActive
          return (
            <button
              key={row.name}
              type="button"
              aria-pressed={isActive}
              onMouseEnter={() => setHoveredName(row.name)}
              onMouseLeave={() => setHoveredName(null)}
              onFocus={() => setHoveredName(row.name)}
              onBlur={() => setHoveredName(null)}
              onClick={() => setHoveredName((prev) => (prev === row.name ? null : row.name))}
              style={{ opacity: dimmed ? 0.42 : 1 }}
              className="relative flex h-9 w-full cursor-pointer items-center justify-between overflow-hidden rounded-lg px-3 text-left text-xs transition-opacity duration-150"
            >
              <div
                className="pointer-events-none absolute inset-y-0 left-0 rounded-lg transition-[width,background-color,opacity] duration-200"
                style={{
                  width: `${pct}%`,
                  backgroundColor: color,
                  opacity: isActive ? 0.3 : 0.18,
                }}
              />
              <span className="relative flex min-w-0 items-center gap-2 truncate font-medium text-foreground">
                <span aria-hidden="true" className="size-2 shrink-0 rounded-full" style={{ backgroundColor: color }} />
                <span className="truncate font-mono text-[11.5px]">{row.name}</span>
              </span>
              <span className="relative flex shrink-0 items-baseline gap-1.5 font-mono tabular-nums">
                <span className="font-semibold text-foreground">{formatValue(row.count)}</span>
                <span className="text-[10.5px] text-muted-foreground">{sharePct}%</span>
              </span>
            </button>
          )
        })}
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 10. SankeyChartCard — 5-Hue Pill Nodes, Curved Ribbons & Path Isolation    */
/* -------------------------------------------------------------------------- */

export interface SankeyLinkDatum {
  id: string
  from: string
  to: string
  value: number
  y1: number
  y2: number
  h: number
  color: string
}

const DEFAULT_SANKEY_LINKS: readonly SankeyLinkDatum[] = [
  { id: 'l1', from: 'Organic', to: 'Free Trial', value: 42, y1: 22, y2: 20, h: 30, color: 'var(--chart-6)' },
  { id: 'l2', from: 'Organic', to: 'Docs', value: 18, y1: 58, y2: 102, h: 16, color: 'var(--chart-1)' },
  { id: 'l3', from: 'Referral', to: 'Free Trial', value: 24, y1: 96, y2: 56, h: 20, color: 'var(--chart-5)' },
  { id: 'l4', from: 'Referral', to: 'Sales', value: 16, y1: 124, y2: 146, h: 18, color: 'var(--chart-10)' },
]

export function SankeyChartCard({
  title = 'Acquisition Flow',
  hint = 'Hover ribbon to isolate',
  links = DEFAULT_SANKEY_LINKS,
  className,
}: Readonly<{
  title?: string
  hint?: string
  links?: readonly SankeyLinkDatum[]
  className?: string
}>) {
  const [hovered, setHovered] = useState<string | null>(null)
  const activeLink = links.find((l) => l.id === hovered) ?? null

  const { leftNodes, rightNodes } = useMemo(() => {
    const buildNodes = (side: 'from' | 'to') => {
      const map = new Map<
        string,
        { label: string; total: number; minY: number; maxY: number; color: string }
      >()
      for (const l of links) {
        const key = side === 'from' ? l.from : l.to
        const top = side === 'from' ? l.y1 : l.y2
        const bottom = top + l.h
        const existing = map.get(key)
        if (!existing) {
          map.set(key, { label: key, total: l.value, minY: top, maxY: bottom, color: l.color })
        } else {
          existing.total += l.value
          existing.minY = Math.min(existing.minY, top)
          existing.maxY = Math.max(existing.maxY, bottom)
        }
      }
      return Array.from(map.values()).map((n) => {
        const y = Math.max(4, n.minY - 6)
        const height = Math.max(30, n.maxY - y + 6)
        return { ...n, y, height }
      })
    }
    return {
      leftNodes: buildNodes('from'),
      rightNodes: buildNodes('to'),
    }
  }, [links])

  const nodeOpacity = (label: string) =>
    !activeLink || activeLink.from === label || activeLink.to === label ? 1 : 0.32

  return (
    <div data-slot="sankey-chart-card" className={`space-y-2.5 ${className ?? ''}`}>
      <div className="flex items-center justify-between text-xs">
        <span className="font-medium text-muted-foreground">{title}</span>
        <span className="font-mono text-[11px] font-semibold tabular-nums text-foreground">
          {activeLink ? `${activeLink.from} → ${activeLink.to} · ${activeLink.value}%` : hint}
        </span>
      </div>

      <svg
        role="img"
        aria-label={title}
        viewBox="0 0 420 184"
        className="h-[184px] w-full overflow-visible"
      >
        {links.map((link) => {
          const dimmed = hovered !== null && hovered !== link.id
          const d = `M 92 ${link.y1 + link.h / 2} C 192 ${link.y1 + link.h / 2}, 220 ${link.y2 + link.h / 2}, 318 ${link.y2 + link.h / 2}`
          return (
            <path
              key={link.id}
              d={d}
              tabIndex={0}
              role="button"
              aria-label={`${link.from} to ${link.to}: ${link.value}%`}
              aria-pressed={hovered === link.id}
              fill="none"
              stroke={link.color}
              strokeWidth={link.h}
              strokeOpacity={dimmed ? 0.1 : hovered === link.id ? 0.68 : 0.36}
              onMouseEnter={() => setHovered(link.id)}
              onMouseLeave={() => setHovered(null)}
              onFocus={() => setHovered(link.id)}
              onBlur={() => setHovered(null)}
              onClick={() => setHovered((prev) => (prev === link.id ? null : link.id))}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault()
                  setHovered((prev) => (prev === link.id ? null : link.id))
                }
              }}
              className="cursor-pointer transition-[stroke-opacity] duration-150 focus-visible:outline-none"
            />
          )
        })}

        {/* Dynamically computed source nodes */}
        {leftNodes.map((node) => {
          const compact = node.height < 42
          return (
            <g
              key={`from-${node.label}`}
              style={{ opacity: nodeOpacity(node.label), transition: 'opacity 150ms ease-out' }}
            >
              <rect
                x="4"
                y={node.y}
                width="88"
                height={node.height}
                rx="9"
                fill="var(--card)"
                stroke="var(--border)"
                strokeWidth="1"
              />
              <rect
                x="9"
                y={node.y + 6}
                width="4"
                height={Math.max(12, node.height - 12)}
                rx="2"
                fill={node.color}
              />
              {compact ? (
                <text
                  x="19"
                  y={node.y + node.height / 2 + 4}
                  fill="var(--foreground)"
                  fontSize="10.5"
                  fontWeight="600"
                >
                  {node.label} · {node.total}%
                </text>
              ) : (
                <>
                  <text
                    x="19"
                    y={node.y + node.height / 2 - 2}
                    fill="var(--foreground)"
                    fontSize="11"
                    fontWeight="600"
                  >
                    {node.label}
                  </text>
                  <text
                    x="19"
                    y={node.y + node.height / 2 + 13}
                    fill="var(--muted-foreground)"
                    fontSize="10"
                    style={{ fontVariantNumeric: 'tabular-nums' }}
                  >
                    {node.total}%
                  </text>
                </>
              )}
            </g>
          )
        })}

        {/* Dynamically computed target nodes */}
        {rightNodes.map((node) => {
          const compact = node.height < 42
          return (
            <g
              key={`to-${node.label}`}
              style={{ opacity: nodeOpacity(node.label), transition: 'opacity 150ms ease-out' }}
            >
              <rect
                x="318"
                y={node.y}
                width="98"
                height={node.height}
                rx="9"
                fill="var(--card)"
                stroke="var(--border)"
                strokeWidth="1"
              />
              <rect
                x="323"
                y={node.y + 6}
                width="4"
                height={Math.max(12, node.height - 12)}
                rx="2"
                fill={node.color}
              />
              {compact ? (
                <text
                  x="333"
                  y={node.y + node.height / 2 + 4}
                  fill="var(--foreground)"
                  fontSize="10.5"
                  fontWeight="600"
                  style={{ fontVariantNumeric: 'tabular-nums' }}
                >
                  {node.label} · {node.total}%
                </text>
              ) : (
                <>
                  <text
                    x="333"
                    y={node.y + node.height / 2 - 2}
                    fill="var(--foreground)"
                    fontSize="11"
                    fontWeight="600"
                  >
                    {node.label}
                  </text>
                  <text
                    x="333"
                    y={node.y + node.height / 2 + 13}
                    fill="var(--muted-foreground)"
                    fontSize="10"
                    style={{ fontVariantNumeric: 'tabular-nums' }}
                  >
                    {node.total}%
                  </text>
                </>
              )}
            </g>
          )
        })}
      </svg>
    </div>
  )
}
