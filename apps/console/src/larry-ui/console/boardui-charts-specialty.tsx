// @larry-ui-source: components/console/boardui-charts-specialty.tsx
import {
  Bar,
  BarChart,
  CartesianGrid,
  Cell,
  PolarAngleAxis,
  PolarGrid,
  Radar,
  RadarChart,
  RadialBar,
  RadialBarChart,
  ReferenceLine,
  ResponsiveContainer,
  Scatter,
  ScatterChart,
  Tooltip,
  XAxis,
  YAxis,
  ZAxis,
  type RectangleProps,
} from 'recharts'
import { useMemo, useRef, useState } from 'react'
import {
  BoardRechartsTooltip,
  CHART_CROSSHAIR_CURSOR,
  CHART_OUTLINE_RESET_CLASS,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  ChartSpotlightBar,
  parseChartTooltipIndex,
  resolveChartActiveColor,
} from './data-display-primitives'
import { ActivityHeatmap, type HeatmapDay } from './lightweight-charts'

/* -------------------------------------------------------------------------- */
/* 11. ActivityRingsCard — Apple Watch Concentric Goal Rings (Pink/Lime/Sky)  */
/* -------------------------------------------------------------------------- */

export interface ActivityRingDatum {
  id: string
  label: string
  value: string
  pct: number
  color?: string
}

const DEFAULT_ACTIVITY_RINGS: readonly ActivityRingDatum[] = [
  { id: 'move', label: 'Move', value: '1,592 kcal', pct: 86, color: 'var(--chart-3)' },
  { id: 'exercise', label: 'Exercise', value: '1h 45m', pct: 74, color: 'var(--chart-2)' },
  { id: 'run', label: 'Run', value: '5.2 km', pct: 64, color: 'var(--chart-4)' },
]

export function ActivityRingsCard({
  rings = DEFAULT_ACTIVITY_RINGS,
  className,
}: Readonly<{
  rings?: readonly ActivityRingDatum[]
  className?: string
}>) {
  const [focused, setFocused] = useState<string | null>(null)
  const resolved = useMemo(
    () =>
      rings.slice(0, 3).map((r, idx) => ({
        ...r,
        radius: 66 - idx * 18,
        color: r.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!,
      })),
    [rings],
  )
  const focusedRing = resolved.find((r) => r.id === focused)

  return (
    <div data-slot="activity-rings-card" className={`space-y-4 ${className ?? ''}`}>
      <div className="grid grid-cols-3 gap-2">
        {resolved.map((ring) => {
          const active = focused === ring.id
          const dimmed = focused !== null && !active
          return (
            <button
              key={ring.id}
              type="button"
              aria-pressed={active}
              onMouseEnter={() => setFocused(ring.id)}
              onMouseLeave={() => setFocused(null)}
              onFocus={() => setFocused(ring.id)}
              onBlur={() => setFocused(null)}
              onClick={() => setFocused((prev) => (prev === ring.id ? null : ring.id))}
              style={{ opacity: dimmed ? 0.45 : 1 }}
              className={`cursor-pointer rounded-xl border p-2.5 text-left transition-[background-color,border-color,color,box-shadow,opacity,transform] ${
                active
                  ? 'border-border-control bg-muted/80 shadow-2xs'
                  : 'border-border/75 bg-muted/45 hover:bg-muted/70'
              }`}
            >
              <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                <span aria-hidden="true" className="size-2.5 rounded-full" style={{ backgroundColor: ring.color }} />
                <span className="truncate">{ring.label}</span>
              </div>
              <div className="mt-1 truncate font-mono text-xs font-semibold tabular-nums text-foreground">
                {ring.value}
              </div>
            </button>
          )
        })}
      </div>

      <div className="relative flex items-center justify-center py-1">
        <svg aria-hidden="true" viewBox="0 0 176 176" className="size-[172px] -rotate-90">
          {resolved.map((ring) => {
            const circ = 2 * Math.PI * ring.radius
            const dash = (Math.min(100, Math.max(0, ring.pct)) / 100) * circ
            const active = focused === ring.id
            const dimmed = focused !== null && !active
            return (
              <g
                key={ring.id}
                onMouseEnter={() => setFocused(ring.id)}
                onMouseLeave={() => setFocused(null)}
                className="cursor-pointer transition-opacity duration-150"
                style={{ opacity: dimmed ? 0.22 : 1 }}
              >
                <circle
                  cx="88"
                  cy="88"
                  r={ring.radius}
                  fill="none"
                  stroke={ring.color}
                  strokeOpacity={0.18}
                  strokeWidth={active ? 14.5 : 13}
                  style={{ transition: 'stroke-width 150ms var(--ease-spring-soft)' }}
                />
                <circle
                  cx="88"
                  cy="88"
                  r={ring.radius}
                  fill="none"
                  stroke={ring.color}
                  strokeWidth={active ? 14.5 : 13}
                  strokeLinecap="round"
                  strokeDasharray={`${dash} ${circ}`}
                  style={{ transition: 'stroke-width 150ms var(--ease-spring-soft)' }}
                />
              </g>
            )
          })}
        </svg>
        {focusedRing ? (
          <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center">
            <span className="font-mono text-sm font-bold tabular-nums text-foreground">
              {focusedRing.pct}%
            </span>
            <span className="text-[10px] font-medium text-muted-foreground">
              {focusedRing.label}
            </span>
          </div>
        ) : null}
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 12. RadarChartCard — Vibrant Two-Series Polygon Radar + Hover Isolation    */
/* -------------------------------------------------------------------------- */

const DEFAULT_RADAR_DATA: readonly Record<string, string | number>[] = [
  { axis: 'Speed', current: 88, baseline: 68 },
  { axis: 'Quality', current: 94, baseline: 79 },
  { axis: 'Uptime', current: 99, baseline: 91 },
  { axis: 'Cost', current: 82, baseline: 70 },
  { axis: 'Safety', current: 91, baseline: 75 },
  { axis: 'UX', current: 95, baseline: 81 },
]

const DEFAULT_RADAR_SERIES = [
  { key: 'current', label: 'Current', color: 'var(--chart-6)' },
  { key: 'baseline', label: 'Baseline', color: 'var(--chart-3)' },
] as const

export function RadarChartCard({
  data = DEFAULT_RADAR_DATA,
  series = DEFAULT_RADAR_SERIES,
  axisKey = 'axis',
  height = 215,
  className,
}: Readonly<{
  data?: readonly Record<string, string | number>[]
  series?: readonly { key: string; label: string; color: string }[]
  axisKey?: string
  height?: number
  className?: string
}>) {
  const [focusKey, setFocusKey] = useState<string | null>(null)
  const activeKey = focusKey ?? series[0]?.key ?? 'current'
  const avgVal = useMemo(() => {
    const nums = data
      .map((d) => d[activeKey])
      .filter((v): v is number => typeof v === 'number' && Number.isFinite(v))
    return nums.length > 0 ? nums.reduce((a, b) => a + b, 0) / nums.length : 0
  }, [data, activeKey])

  return (
    <div data-slot="radar-chart-card" className={`space-y-2.5 ${className ?? ''}`}>
      <div className="flex items-center justify-between text-xs">
        <div className="flex items-center gap-1.5">
          {series.map((s) => {
            const active = focusKey === s.key
            const dimmed = focusKey !== null && !active
            return (
              <button
                key={s.key}
                type="button"
                aria-pressed={active}
                onMouseEnter={() => setFocusKey(s.key)}
                onMouseLeave={() => setFocusKey(null)}
                onFocus={() => setFocusKey(s.key)}
                onBlur={() => setFocusKey(null)}
                onClick={() => setFocusKey((prev) => (prev === s.key ? null : s.key))}
                style={{ opacity: dimmed ? 0.38 : 1 }}
                className={`inline-flex min-h-8 cursor-pointer items-center gap-1.5 rounded-md px-2 py-0.5 text-[11px] font-medium transition-[background-color,border-color,color,box-shadow,opacity,transform] hover:bg-accent sm:min-h-0 ${
                  active ? 'bg-accent text-foreground' : 'text-foreground'
                }`}
              >
                <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: s.color }} />
                <span>{s.label}</span>
              </button>
            )
          })}
        </div>
        <span className="rounded-full bg-chart-6/15 px-2 py-0.5 font-mono text-[11px] font-semibold tabular-nums text-chart-6">
          {avgVal.toFixed(1)} avg
        </span>
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <RadarChart data={[...data]} outerRadius="74%">
            <PolarGrid stroke="var(--border)" />
            <PolarAngleAxis dataKey={axisKey} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            {series.map((s, idx) => {
              const dimmed = focusKey !== null && focusKey !== s.key
              const active = focusKey === s.key
              return (
                <Radar
                  key={s.key}
                  name={s.label}
                  dataKey={s.key}
                  stroke={resolveChartActiveColor(s.color)}
                  fill={s.color}
                  fillOpacity={dimmed ? 0.05 : active ? 0.36 : idx === 0 ? 0.28 : 0.18}
                  strokeOpacity={dimmed ? 0.22 : 1}
                  strokeWidth={active ? 2.5 : idx === 0 ? 2 : 1.75}
                  isAnimationActive={false}
                />
              )
            })}
            <Tooltip {...CHART_TOOLTIP_MOTION} content={<BoardRechartsTooltip focusedKey={focusKey} />} />
          </RadarChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 13. RadialChartCard — Multi-Hue Rings + Ring-Level Spotlight Isolation     */
/* -------------------------------------------------------------------------- */

export interface RadialRingDatum {
  name: string
  value: number
  fill?: string
}

const DEFAULT_RADIAL_DATA: readonly RadialRingDatum[] = [
  { name: 'Edge', value: 46, fill: 'var(--chart-10)' },
  { name: 'Storage', value: 62, fill: 'var(--chart-5)' },
  { name: 'Memory', value: 76, fill: 'var(--chart-1)' },
  { name: 'Compute', value: 89, fill: 'var(--chart-6)' },
]

export function RadialChartCard({
  data = DEFAULT_RADIAL_DATA,
  defaultHalf = false,
  unit = '%',
  height = 215,
  className,
}: Readonly<{
  data?: readonly RadialRingDatum[]
  defaultHalf?: boolean
  unit?: string
  height?: number
  className?: string
}>) {
  const [half, setHalf] = useState(defaultHalf)
  const [hovered, setHovered] = useState<string | null>(null)
  const normalized = useMemo(
    () =>
      data.map((d, idx) => ({
        ...d,
        fill: d.fill ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!,
      })),
    [data],
  )
  const activeEntry =
    normalized.find((d) => d.name === hovered) ?? normalized[normalized.length - 1]!

  return (
    <div data-slot="radial-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex flex-wrap items-center gap-1.5">
          {[...normalized].reverse().map((d) => {
            const active = activeEntry?.name === d.name
            const dimmed = hovered !== null && hovered !== d.name
            return (
              <button
                key={d.name}
                type="button"
                aria-pressed={hovered === d.name}
                onMouseEnter={() => setHovered(d.name)}
                onMouseLeave={() => setHovered(null)}
                onFocus={() => setHovered(d.name)}
                onBlur={() => setHovered(null)}
                onClick={() => setHovered((prev) => (prev === d.name ? null : d.name))}
                style={{ opacity: dimmed ? 0.4 : 1 }}
                className={`inline-flex min-h-8 cursor-pointer items-center gap-1.5 rounded-md px-2 py-0.5 text-[11px] transition-[background-color,border-color,color,box-shadow,opacity,transform] sm:min-h-0 ${
                  active ? 'bg-muted font-medium text-foreground' : 'text-muted-foreground hover:bg-accent'
                }`}
              >
                <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: d.fill }} />
                <span>{d.name}</span>
              </button>
            )
          })}
        </div>
        <button
          type="button"
          aria-pressed={half}
          onClick={() => setHalf((v) => !v)}
          className="min-h-8 cursor-pointer rounded-md border border-transparent bg-muted/80 px-2.5 text-[11px] font-medium text-foreground hover:bg-accent sm:h-7 sm:min-h-0"
        >
          {half ? 'Half Gauge' : 'Full Rings'}
        </button>
      </div>

      <div className={`relative ${CHART_OUTLINE_RESET_CLASS}`} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <RadialBarChart
            cx="50%"
            cy={half ? '76%' : '50%'}
            innerRadius="34%"
            outerRadius="96%"
            barSize={11}
            data={normalized}
            startAngle={half ? 180 : 90}
            endAngle={half ? 0 : -270}
          >
            <RadialBar
              background={{ fill: 'var(--chart-track)' }}
              dataKey="value"
              cornerRadius={8}
              isAnimationActive={false}
              onMouseEnter={(entry: { name?: string }) => {
                if (entry?.name) setHovered(entry.name)
              }}
              onMouseLeave={() => setHovered(null)}
            >
              {normalized.map((entry) => {
                const dimmed = hovered !== null && hovered !== entry.name
                return (
                  <Cell
                    key={entry.name}
                    fill={entry.fill}
                    fillOpacity={dimmed ? 0.22 : 1}
                    style={{ transition: 'fill-opacity 150ms var(--ease-spring-soft)', cursor: 'pointer' }}
                  />
                )
              })}
            </RadialBar>
            <Tooltip
              {...CHART_TOOLTIP_MOTION}
              content={<BoardRechartsTooltip formatValue={(v) => `${v}${unit}`} />}
            />
          </RadialBarChart>
        </ResponsiveContainer>

        {activeEntry && (
          <div
            className={`pointer-events-none absolute inset-x-0 flex flex-col items-center justify-center ${
              half ? 'bottom-5' : 'inset-y-0'
            }`}
          >
            <span className="font-mono text-xl font-bold tabular-nums text-foreground">
              {activeEntry.value}
              {unit}
            </span>
            <span className="text-[10.5px] font-medium text-muted-foreground">
              {activeEntry.name}
            </span>
          </div>
        )}
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 14. ScatterChartCard — Vibrant Cluster Series + True Hover Isolation       */
/* -------------------------------------------------------------------------- */

export interface ScatterGroupDatum {
  key: string
  data: readonly { x: number; y: number; z?: number }[]
  color?: string
}

const DEFAULT_SCATTER_GROUPS: readonly ScatterGroupDatum[] = [
  {
    key: 'Flagship',
    color: 'var(--chart-6)',
    data: [
      { x: 18, y: 84, z: 180 },
      { x: 24, y: 92, z: 240 },
      { x: 31, y: 78, z: 140 },
      { x: 42, y: 95, z: 290 },
      { x: 52, y: 88, z: 210 },
    ],
  },
  {
    key: 'Balanced',
    color: 'var(--chart-3)',
    data: [
      { x: 36, y: 54, z: 160 },
      { x: 48, y: 62, z: 220 },
      { x: 64, y: 49, z: 190 },
      { x: 74, y: 71, z: 260 },
      { x: 86, y: 64, z: 175 },
    ],
  },
  {
    key: 'Fast',
    color: 'var(--chart-7)',
    data: [
      { x: 22, y: 38, z: 150 },
      { x: 58, y: 34, z: 210 },
      { x: 78, y: 42, z: 240 },
      { x: 92, y: 52, z: 200 },
    ],
  },
]

export function ScatterChartCard({
  title = 'Latency vs Quality',
  groups = DEFAULT_SCATTER_GROUPS,
  xLabel = 'Latency',
  xUnit = 'ms',
  yLabel = 'Score',
  height = 205,
  className,
}: Readonly<{
  title?: string
  groups?: readonly ScatterGroupDatum[]
  xLabel?: string
  xUnit?: string
  yLabel?: string
  height?: number
  className?: string
}>) {
  const [focusGroup, setFocusGroup] = useState<string | null>(null)
  const resolved = useMemo(
    () =>
      groups.map((g, idx) => ({
        ...g,
        color: g.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!,
      })),
    [groups],
  )

  return (
    <div data-slot="scatter-chart-card" className={`space-y-2.5 ${className ?? ''}`}>
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <span className="font-medium text-muted-foreground">{title}</span>
        <div className="flex items-center gap-1 text-[11px]">
          {resolved.map((g) => {
            const active = focusGroup === g.key
            const dimmed = focusGroup !== null && !active
            return (
              <button
                key={g.key}
                type="button"
                aria-pressed={active}
                onMouseEnter={() => setFocusGroup(g.key)}
                onMouseLeave={() => setFocusGroup(null)}
                onFocus={() => setFocusGroup(g.key)}
                onBlur={() => setFocusGroup(null)}
                onClick={() => setFocusGroup((prev) => (prev === g.key ? null : g.key))}
                style={{ opacity: dimmed ? 0.38 : 1 }}
                className={`inline-flex min-h-8 cursor-pointer items-center gap-1.5 rounded-md px-2 py-0.5 text-muted-foreground transition-[background-color,border-color,color,box-shadow,opacity,transform] hover:bg-accent hover:text-foreground sm:min-h-0 ${
                  active ? 'bg-accent text-foreground' : ''
                }`}
              >
                <span aria-hidden="true" className="size-2 rounded-full" style={{ backgroundColor: g.color }} />
                <span>{g.key}</span>
              </button>
            )
          })}
        </div>
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <ScatterChart margin={{ top: 8, right: 10, left: -16, bottom: 0 }}>
            <CartesianGrid strokeDasharray="3 3" stroke="var(--border)" />
            <XAxis type="number" dataKey="x" name={xLabel} unit={xUnit} axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} />
            <YAxis type="number" dataKey="y" name={yLabel} axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} />
            <ZAxis type="number" dataKey="z" range={[48, 170]} />
            <Tooltip
              {...CHART_TOOLTIP_MOTION}
              cursor={CHART_CROSSHAIR_CURSOR}
              content={<BoardRechartsTooltip />}
            />
            {resolved.map((g) => {
              const dimmed = focusGroup !== null && focusGroup !== g.key
              const active = focusGroup === g.key
              return (
                <Scatter
                  key={g.key}
                  name={g.key}
                  data={[...g.data]}
                  fill={g.color}
                  fillOpacity={dimmed ? 0.14 : active ? 0.94 : 0.78}
                  stroke={active ? 'var(--card)' : 'none'}
                  strokeWidth={active ? 1.5 : 0}
                  isAnimationActive={false}
                  onMouseEnter={() => setFocusGroup(g.key)}
                  onMouseLeave={() => setFocusGroup(null)}
                  style={{ cursor: 'pointer', transition: 'fill-opacity 150ms var(--ease-spring-soft)' }}
                />
              )
            })}
          </ScatterChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 15. HeatmapChartCard — Dense Traffic Matrix + Row/Cell Focus Dimming       */
/* -------------------------------------------------------------------------- */

const DEFAULT_DAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri'] as const
const DEFAULT_SLOTS = ['00', '03', '06', '09', '12', '15', '18', '21'] as const

export function HeatmapChartCard({
  title = 'Peak Traffic Matrix',
  rows = DEFAULT_DAYS,
  cols = DEFAULT_SLOTS,
  values,
  unit = 'req/s',
  color = 'var(--chart-6)',
  className,
}: Readonly<{
  title?: string
  rows?: readonly string[]
  cols?: readonly string[]
  values?: readonly (readonly number[])[]
  unit?: string
  color?: string
  className?: string
}>) {
  const [hoverCell, setHoverCell] = useState<{ day: string; slot: string; val: number } | null>(null)
  const [rovingPos, setRovingPos] = useState<[number, number]>([0, 0])
  const cellRefs = useRef<Map<string, HTMLDivElement>>(new Map())
  const activeColor = resolveChartActiveColor(color)

  const matrix = useMemo(() => {
    if (values) return values
    return rows.map((_r, rIdx) => cols.map((_c, cIdx) => 16 + ((rIdx * 17 + cIdx * 23 + 11) % 84)))
  }, [values, rows, cols])

  const maxVal = useMemo(() => Math.max(...matrix.flat(), 1), [matrix])

  const moveFocus = (nextR: number, nextC: number) => {
    const r = Math.max(0, Math.min(rows.length - 1, nextR))
    const c = Math.max(0, Math.min(cols.length - 1, nextC))
    setRovingPos([r, c])
    const node = cellRefs.current.get(`${r}-${c}`)
    node?.focus()
  }

  return (
    <div data-slot="heatmap-chart-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex items-center justify-between text-xs">
        <span className="font-mono font-semibold tabular-nums text-foreground">
          {hoverCell ? `${hoverCell.day} ${hoverCell.slot}:00 · ${hoverCell.val} ${unit}` : title}
        </span>
        <div className="flex items-center gap-1 text-[10px] text-muted-foreground">
          <span>Less</span>
          {[0.14, 0.34, 0.56, 0.78, 1].map((op) => (
            <span
              key={op}
              aria-hidden="true"
              className="size-2.5 rounded-[3px]"
              style={{ backgroundColor: color, opacity: op }}
            />
          ))}
          <span>More</span>
        </div>
      </div>

      <div className="overflow-x-auto overscroll-x-contain">
        <div role="grid" aria-label={title} className="space-y-1.5">
          {rows.map((day, rIdx) => (
            <div
              key={day}
              role="row"
              className="grid items-center gap-1.5"
              style={{ gridTemplateColumns: `30px repeat(${cols.length}, minmax(0, 1fr))` }}
            >
              <span
                role="rowheader"
                className={`text-[10.5px] transition-colors ${
                  hoverCell?.day === day ? 'font-semibold text-foreground' : 'text-muted-foreground'
                }`}
              >
                {day}
              </span>
              {cols.map((slot, cIdx) => {
                const val = matrix[rIdx]?.[cIdx] ?? 0
                const baseOp = Math.max(0.14, val / maxVal)
                const active = hoverCell?.day === day && hoverCell?.slot === slot
                const related = hoverCell?.day === day || hoverCell?.slot === slot
                const op = hoverCell && !active ? baseOp * (related ? 0.72 : 0.45) : baseOp
                const isRoving = rovingPos[0] === rIdx && rovingPos[1] === cIdx
                return (
                  <div
                    key={slot}
                    ref={(el) => {
                      const key = `${rIdx}-${cIdx}`
                      if (el) cellRefs.current.set(key, el)
                      else cellRefs.current.delete(key)
                    }}
                    role="gridcell"
                    tabIndex={isRoving ? 0 : -1}
                    aria-label={`${day} ${slot}:00 ${val} ${unit}`}
                    aria-selected={active}
                    onMouseEnter={() => setHoverCell({ day, slot, val })}
                    onMouseLeave={() => setHoverCell(null)}
                    onFocus={() => {
                      setRovingPos([rIdx, cIdx])
                      setHoverCell({ day, slot, val })
                    }}
                    onBlur={() => setHoverCell(null)}
                    onClick={() => {
                      setRovingPos([rIdx, cIdx])
                      setHoverCell((prev) =>
                        prev?.day === day && prev?.slot === slot ? null : { day, slot, val },
                      )
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'ArrowRight') {
                        e.preventDefault()
                        moveFocus(rIdx, cIdx + 1)
                      } else if (e.key === 'ArrowLeft') {
                        e.preventDefault()
                        moveFocus(rIdx, cIdx - 1)
                      } else if (e.key === 'ArrowDown') {
                        e.preventDefault()
                        moveFocus(rIdx + 1, cIdx)
                      } else if (e.key === 'ArrowUp') {
                        e.preventDefault()
                        moveFocus(rIdx - 1, cIdx)
                      } else if (e.key === 'Home') {
                        e.preventDefault()
                        moveFocus(rIdx, 0)
                      } else if (e.key === 'End') {
                        e.preventDefault()
                        moveFocus(rIdx, cols.length - 1)
                      } else if (e.key === 'Enter' || e.key === ' ') {
                        e.preventDefault()
                        setHoverCell((prev) =>
                          prev?.day === day && prev?.slot === slot ? null : { day, slot, val },
                        )
                      }
                    }}
                    className={`h-6.5 cursor-pointer rounded-md border border-transparent transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 delay-0 motion-reduce:scale-100 ${
                      active
                        ? 'scale-105 ring-2 ring-foreground/55 ring-offset-1 ring-offset-card'
                        : 'hover:scale-105 hover:delay-[90ms] focus-visible:delay-0'
                    }`}
                    style={{
                      backgroundColor: active ? activeColor : color,
                      opacity: active ? 1 : op,
                    }}
                  />
                )
              })}
            </div>
          ))}
          <div
            role="row"
            className="grid gap-1.5 text-center font-mono text-[10px] tabular-nums"
            style={{ gridTemplateColumns: `30px repeat(${cols.length}, minmax(0, 1fr))` }}
          >
            <span />
            {cols.map((s) => (
              <span
                key={s}
                role="columnheader"
                className={hoverCell?.slot === s ? 'font-semibold text-foreground' : 'text-muted-foreground'}
              >
                {s}h
              </span>
            ))}
          </div>
        </div>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 16. ContributionsCard — BoardUI Alias Delegating to ActivityHeatmap        */
/* -------------------------------------------------------------------------- */

export interface ContributionCell {
  dateLabel: string
  count: number
}

const DEFAULT_CONTRIB_START_UTC = Date.UTC(2026, 5, 7) // Sunday 2026-06-07
const DEFAULT_WEEK_COUNT = 26
const ISO_DATE_RE = /^\d{4}-\d{2}-\d{2}$/
const EMPTY_HEATMAP_DAYS: readonly HeatmapDay[] = []

function buildDefaultContributionDays(): HeatmapDay[] {
  const out: HeatmapDay[] = []
  for (let w = 0; w < DEFAULT_WEEK_COUNT; w++) {
    for (let d = 0; d < 7; d++) {
      const idx = w * 7 + d
      const dt = new Date(DEFAULT_CONTRIB_START_UTC + idx * 86_400_000)
      const wave = Math.sin(idx * 0.37) + Math.cos(w * 0.65)
      const raw = (idx * 7 + w * 3 + d * 5) % 16
      const count = wave < -0.65 && raw % 3 === 0 ? 0 : raw
      out.push({ date: dt.toISOString().slice(0, 10), count })
    }
  }
  return out
}

function normalizeContributionsInput(
  weeks?: readonly (readonly ContributionCell[])[],
): {
  days: readonly HeatmapDay[]
  rawWeeks?: (HeatmapDay | null)[][]
  total: number
  isIso: boolean
} {
  if (!weeks || weeks.length === 0) {
    const defaults = buildDefaultContributionDays()
    const total = defaults.reduce((sum, day) => sum + day.count, 0)
    return { days: defaults, total, isIso: true }
  }

  let hasAnyCell = false
  let allIso = true
  let total = 0

  for (const col of weeks) {
    for (const cell of col) {
      hasAnyCell = true
      total += cell.count
      if (!ISO_DATE_RE.test(cell.dateLabel)) {
        allIso = false
      }
    }
  }

  if (!hasAnyCell) {
    return { days: EMPTY_HEATMAP_DAYS, total: 0, isIso: true }
  }

  if (allIso) {
    const days: HeatmapDay[] = []
    for (const col of weeks) {
      for (const cell of col) {
        days.push({ date: cell.dateLabel, count: cell.count })
      }
    }
    return { days, total, isIso: true }
  }

  // Non-ISO legacy `weeks`: preserve exact week/day slots without fabricating calendar dates.
  const rawWeeks: (HeatmapDay | null)[][] = weeks.map((col, wIdx) => {
    const slotCol: (HeatmapDay | null)[] = []
    for (let dIdx = 0; dIdx < 7; dIdx++) {
      const cell = col[dIdx]
      if (!cell) {
        slotCol.push(null)
      } else {
        const key = cell.dateLabel.trim() || `w${wIdx + 1}-d${dIdx + 1}`
        slotCol.push({
          date: key,
          count: cell.count,
          label: cell.dateLabel,
        })
      }
    }
    return slotCol
  })

  return { days: EMPTY_HEATMAP_DAYS, rawWeeks, total, isIso: false }
}

/**
 * BoardUI-compatible contribution heatmap adapter delegating to the unified
 * `ActivityHeatmap` kernel (single calendar-aligned matrix, shared hover tooltip,
 * range selection, and semantic 12-color tokens).
 */
export function ContributionsCard({
  weeks,
  months,
  unitLabel = 'contributions',
  color = 'var(--chart-7)',
  locale,
  showSummary = false,
  onSelectRange,
  onClearRange,
  className,
}: Readonly<{
  weeks?: readonly (readonly ContributionCell[])[]
  /** Fallback month axis labels used when `weeks` contains non-ISO `dateLabel` entries. */
  months?: readonly string[]
  unitLabel?: string
  color?: string
  locale?: 'zh' | 'en'
  showSummary?: boolean
  onSelectRange?: (startDate: string, endDate: string) => void
  onClearRange?: () => void
  className?: string
}>) {
  const normalized = useMemo(() => normalizeContributionsInput(weeks), [weeks])
  const showMonths = normalized.isIso ? true : Boolean(months && months.length > 0)

  return (
    <ActivityHeatmap
      days={normalized.days}
      rawWeeks={normalized.rawWeeks}
      monthLabelsOverride={normalized.isIso ? undefined : months}
      showMonthLabels={showMonths}
      title={`${normalized.total.toLocaleString()} ${unitLabel}`}
      unit={unitLabel}
      color={color}
      locale={locale}
      showSummary={showSummary}
      framed={false}
      dataSlot="contributions-card"
      onSelectRange={onSelectRange}
      onClearRange={onClearRange}
      className={className}
    />
  )
}

/* -------------------------------------------------------------------------- */
/* 17. SleepScoreCard — Multi-Hue Segmented Score Ring + Breakdown Tiles      */
/* -------------------------------------------------------------------------- */

export interface ScoreRingFactor {
  id: string
  label: string
  val: string
  pct: number
  color?: string
}

const DEFAULT_SLEEP_FACTORS: readonly ScoreRingFactor[] = [
  { id: 'dur', label: 'Duration', val: '7h 48m', pct: 34, color: 'var(--chart-6)' },
  { id: 'deep', label: 'Deep', val: '1h 52m', pct: 26, color: 'var(--chart-9)' },
  { id: 'rem', label: 'REM', val: '2h 04m', pct: 24, color: 'var(--chart-5)' },
  { id: 'eff', label: 'Efficiency', val: '94%', pct: 16, color: 'var(--chart-1)' },
]

export function SleepScoreCard({
  title = 'Sleep Score',
  score = 88,
  factors = DEFAULT_SLEEP_FACTORS,
  className,
}: Readonly<{
  title?: string
  score?: string | number
  factors?: readonly ScoreRingFactor[]
  className?: string
}>) {
  const [hovered, setHovered] = useState<string | null>(null)
  const radius = 56
  const circ = 2 * Math.PI * radius
  let acc = 0
  const resolved = useMemo(
    () =>
      factors.map((f, idx) => ({
        ...f,
        color: f.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!,
      })),
    [factors],
  )
  const activeFactor = resolved.find((f) => f.id === hovered)

  return (
    <div data-slot="sleep-score-card" className={`grid grid-cols-1 items-center gap-4 sm:grid-cols-2 ${className ?? ''}`}>
      <div className="relative mx-auto flex size-[152px] items-center justify-center">
        <svg aria-hidden="true" viewBox="0 0 144 144" className="size-full -rotate-90">
          {resolved.map((f) => {
            const len = Math.max(4, (f.pct / 100) * circ - 6)
            const offset = -acc
            acc += (f.pct / 100) * circ
            const active = hovered === f.id
            const dimmed = hovered !== null && !active
            return (
              <circle
                key={f.id}
                cx="72"
                cy="72"
                r={radius}
                fill="none"
                stroke={f.color}
                strokeWidth={active ? 14 : 12}
                strokeLinecap="round"
                strokeDasharray={`${len} ${circ}`}
                strokeDashoffset={offset}
                onMouseEnter={() => setHovered(f.id)}
                onMouseLeave={() => setHovered(null)}
                className="cursor-pointer transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150"
                style={{ opacity: dimmed ? 0.22 : 1 }}
              />
            )
          })}
        </svg>
        <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center">
          <span className="font-mono text-2xl font-bold tabular-nums text-foreground">
            {activeFactor ? activeFactor.val : score}
          </span>
          <span className="text-[10.5px] text-muted-foreground">
            {activeFactor ? activeFactor.label : title}
          </span>
        </div>
      </div>

      <div className="space-y-2">
        {resolved.map((f) => {
          const active = hovered === f.id
          const dimmed = hovered !== null && !active
          return (
            <button
              key={f.id}
              type="button"
              aria-pressed={active}
              onMouseEnter={() => setHovered(f.id)}
              onMouseLeave={() => setHovered(null)}
              onFocus={() => setHovered(f.id)}
              onBlur={() => setHovered(null)}
              onClick={() => setHovered((prev) => (prev === f.id ? null : f.id))}
              style={{ opacity: dimmed ? 0.48 : 1 }}
              className={`flex w-full cursor-pointer items-center justify-between rounded-lg border px-2.5 py-2 text-left text-xs transition-[background-color,border-color,color,box-shadow,opacity,transform] ${
                active
                  ? 'border-border-control bg-muted/75 shadow-2xs'
                  : 'border-border/70 bg-muted/45 hover:bg-muted/70'
              }`}
            >
              <span className="flex items-center gap-2 text-muted-foreground">
                <span aria-hidden="true" className="size-2.5 rounded-full" style={{ backgroundColor: f.color }} />
                <span className={active ? 'font-medium text-foreground' : ''}>{f.label}</span>
              </span>
              <span className="font-mono font-semibold tabular-nums text-foreground">{f.val}</span>
            </button>
          )
        })}
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 18. StepsCard — Spotlight Daily Goal Bars + Reference Line + Period Toggle */
/* -------------------------------------------------------------------------- */

export interface GoalBarDatum {
  day: string
  steps: number
}

const DEFAULT_STEPS_WEEKS: Readonly<Record<string, readonly GoalBarDatum[]>> = {
  This: [
    { day: 'Mon', steps: 8420 },
    { day: 'Tue', steps: 11240 },
    { day: 'Wed', steps: 9650 },
    { day: 'Thu', steps: 12810 },
    { day: 'Fri', steps: 10430 },
    { day: 'Sat', steps: 14120 },
    { day: 'Sun', steps: 9180 },
  ],
  Last: [
    { day: 'Mon', steps: 7120 },
    { day: 'Tue', steps: 9400 },
    { day: 'Wed', steps: 10200 },
    { day: 'Thu', steps: 8900 },
    { day: 'Fri', steps: 11100 },
    { day: 'Sat', steps: 12450 },
    { day: 'Sun', steps: 8600 },
  ],
}

export function StepsCard({
  title = 'Daily Avg Steps',
  hoverPrefix = 'Steps',
  goal = 10000,
  goalLabel = '/ 10k goal',
  weeks = DEFAULT_STEPS_WEEKS,
  height = 180,
  className,
}: Readonly<{
  title?: string
  hoverPrefix?: string
  goal?: number
  goalLabel?: string
  weeks?: Readonly<Record<string, readonly GoalBarDatum[]>>
  height?: number
  className?: string
}>) {
  const weekKeys = useMemo(() => Object.keys(weeks), [weeks])
  const [week, setWeek] = useState<string>(weekKeys[0] ?? 'This')
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const rows = weeks[week] ?? weeks[weekKeys[0] ?? ''] ?? []
  const avg = rows.length > 0 ? Math.round(rows.reduce((a, r) => a + r.steps, 0) / rows.length) : 0
  const active = hoverIdx !== null ? rows[hoverIdx] ?? null : null

  return (
    <div data-slot="steps-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex items-start justify-between gap-2">
        <div>
          <div className="text-[11px] font-medium text-muted-foreground">
            {active ? `${hoverPrefix} · ${active.day}` : title}
          </div>
          <div className="mt-0.5 flex items-baseline gap-2">
            <span className="font-mono text-2xl font-semibold tabular-nums text-foreground">
              {(active ? active.steps : avg).toLocaleString()}
            </span>
            <span className="text-[11px] text-muted-foreground">{goalLabel}</span>
          </div>
        </div>
        {weekKeys.length > 1 && (
          <div className="inline-flex rounded-lg bg-muted/80 p-0.5 text-[11px]">
            {weekKeys.map((w) => (
              <button
                key={w}
                type="button"
                aria-pressed={week === w}
                onClick={() => {
                  setWeek(w)
                  setHoverIdx(null)
                }}
                className={`min-h-8 min-w-8 cursor-pointer rounded-md border border-transparent px-2.5 font-medium transition-colors sm:h-7 sm:min-h-0 sm:min-w-0 ${
                  week === w
                    ? 'bg-card text-foreground shadow-2xs'
                    : 'text-muted-foreground hover:text-foreground'
                }`}
              >
                {w}
              </button>
            ))}
          </div>
        )}
      </div>

      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <BarChart
            data={[...rows]}
            margin={{ top: 8, right: 4, left: -16, bottom: 0 }}
            onMouseMove={(st) => {
              setHoverIdx(parseChartTooltipIndex(st?.activeTooltipIndex, rows.length))
            }}
            onMouseLeave={() => setHoverIdx(null)}
          >
            <XAxis dataKey="day" axisLine={false} tickLine={false} tick={{ fontSize: 11, fill: 'var(--muted-foreground)' }} />
            <YAxis axisLine={false} tickLine={false} tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }} tickFormatter={(v: number) => `${Math.round(v / 1000)}k`} />
            <ReferenceLine y={goal} stroke="var(--chart-cursor)" strokeDasharray="4 4" />
            <Tooltip
              cursor={false}
              offset={14}
              {...CHART_TOOLTIP_MOTION}
              content={<BoardRechartsTooltip formatValue={(v) => Number(v).toLocaleString()} />}
            />
            <Bar
              dataKey="steps"
              name={hoverPrefix}
              maxBarSize={26}
              isAnimationActive={false}
              shape={(shapeProps: unknown) => {
                const p = shapeProps as RectangleProps & { index?: number; payload?: { steps?: number } }
                const metGoal = (p.payload?.steps ?? 0) >= goal
                return (
                  <ChartSpotlightBar
                    {...p}
                    color={metGoal ? 'var(--chart-2)' : 'var(--chart-track)'}
                    activeColor={metGoal ? 'var(--chart-2-active)' : 'var(--chart-4)'}
                    hoveredIndex={hoverIdx}
                    maxRadius={6}
                  />
                )
              }}
            />
          </BarChart>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 19. MostActiveDaysCard — Calendar with Per-Day Mini 3-Ring Hover Preview   */
/* -------------------------------------------------------------------------- */

export interface ActiveDayDatum {
  day: number
  move: number
  exercise: number
  run: number
}

export function MostActiveDaysCard({
  monthLabel = 'December',
  days: daysProp,
  defaultSelectedDay = 14,
  className,
}: Readonly<{
  monthLabel?: string
  days?: readonly ActiveDayDatum[]
  defaultSelectedDay?: number
  className?: string
}>) {
  const [selectedDay, setSelectedDay] = useState(defaultSelectedDay)
  const [hoveredDay, setHoveredDay] = useState<number | null>(null)
  const days = useMemo(
    () =>
      daysProp ??
      Array.from({ length: 28 }, (_, i) => ({
        day: i + 1,
        move: 38 + ((i * 19 + 11) % 62),
        exercise: 30 + ((i * 23 + 7) % 68),
        run: 24 + ((i * 17 + 13) % 72),
      })),
    [daysProp],
  )
  const displayDay = hoveredDay ?? selectedDay
  const picked = days.find((d) => d.day === displayDay) ?? days[0]!

  return (
    <div data-slot="most-active-days-card" className={`space-y-3 ${className ?? ''}`}>
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <span className="font-semibold text-foreground">{monthLabel}</span>
        <div className="flex items-center gap-2 font-mono text-[10.5px] tabular-nums">
          <span className="text-muted-foreground">Day {picked.day}</span>
          <span className="inline-flex items-center gap-1 text-foreground">
            <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: 'var(--chart-3)' }} />
            M {picked.move}%
          </span>
          <span className="inline-flex items-center gap-1 text-foreground">
            <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: 'var(--chart-2)' }} />
            E {picked.exercise}%
          </span>
          <span className="inline-flex items-center gap-1 text-foreground">
            <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: 'var(--chart-4)' }} />
            R {picked.run}%
          </span>
        </div>
      </div>

      <div className="grid grid-cols-7 gap-1.5">
        {['M', 'T', 'W', 'T', 'F', 'S', 'S'].map((d, i) => (
          <div key={i} className="text-center text-[10px] font-medium text-muted-foreground">
            {d}
          </div>
        ))}
        {days.map((d) => {
          const selected = d.day === selectedDay
          const previewed = d.day === hoveredDay
          const dimmed = hoveredDay !== null && hoveredDay !== d.day && !selected
          const c1 = 2 * Math.PI * 10
          const c2 = 2 * Math.PI * 7
          const c3 = 2 * Math.PI * 4
          return (
            <button
              key={d.day}
              type="button"
              aria-label={`Day ${d.day}: Move ${d.move}%, Exercise ${d.exercise}%, Run ${d.run}%`}
              aria-pressed={selected}
              onMouseEnter={() => setHoveredDay(d.day)}
              onMouseLeave={() => setHoveredDay(null)}
              onFocus={() => setHoveredDay(d.day)}
              onBlur={() => setHoveredDay(null)}
              onClick={() => setSelectedDay(d.day)}
              style={{ opacity: dimmed ? 0.52 : 1 }}
              className={`flex min-h-9 min-w-8 cursor-pointer flex-col items-center justify-center rounded-lg border border-transparent py-1 transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 motion-reduce:scale-100 ${
                selected
                  ? 'bg-accent ring-1 ring-primary/40 shadow-2xs'
                  : previewed
                    ? 'scale-105 bg-muted/75'
                    : 'hover:bg-muted/65'
              }`}
            >
              <svg aria-hidden="true" viewBox="0 0 26 26" className="size-6.5 -rotate-90">
                <circle cx="13" cy="13" r="10" fill="none" stroke="var(--chart-3)" strokeOpacity="0.18" strokeWidth="2.1" />
                <circle cx="13" cy="13" r="10" fill="none" stroke="var(--chart-3)" strokeWidth="2.1" strokeLinecap="round" strokeDasharray={`${(d.move / 100) * c1} ${c1}`} />
                <circle cx="13" cy="13" r="7" fill="none" stroke="var(--chart-2)" strokeOpacity="0.18" strokeWidth="2.1" />
                <circle cx="13" cy="13" r="7" fill="none" stroke="var(--chart-2)" strokeWidth="2.1" strokeLinecap="round" strokeDasharray={`${(d.exercise / 100) * c2} ${c2}`} />
                <circle cx="13" cy="13" r="4" fill="none" stroke="var(--chart-4)" strokeOpacity="0.18" strokeWidth="2.1" />
                <circle cx="13" cy="13" r="4" fill="none" stroke="var(--chart-4)" strokeWidth="2.1" strokeLinecap="round" strokeDasharray={`${(d.run / 100) * c3} ${c3}`} />
              </svg>
              <span className="mt-0.5 font-mono text-[9.5px] tabular-nums text-muted-foreground">
                {d.day}
              </span>
            </button>
          )
        })}
      </div>
    </div>
  )
}
