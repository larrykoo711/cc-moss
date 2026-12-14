// @larry-ui-source: components/console/chart-primitives.tsx
import type { ReactNode } from 'react'
import { Rectangle, type RectangleProps } from 'recharts'

/* -------------------------------------------------------------------------- */
/* Unified BoardUI Chart Palette Sequence & Active-Tone Resolver              */
/* -------------------------------------------------------------------------- */

/**
 * Canonical 12-hue chart color sequence decoupled from UI theme accents.
 * Automatically tracks `html[data-chart-palette="boardui-apple" | "traditional-mineral" |
 * "editorial-anthropic" | "material-vivid" | "okabe-ito"]` across Light & Dark modes.
 *
 * Ordered for maximum perceptual separation between adjacent slices/series:
 * Blue -> Teal -> Rose -> Lime -> Violet -> Orange -> Sky -> Emerald -> Indigo -> Amber -> Coral -> Cyan.
 */
export const CHART_PALETTE_SEQUENCE = [
  'var(--chart-6)',
  'var(--chart-1)',
  'var(--chart-3)',
  'var(--chart-2)',
  'var(--chart-5)',
  'var(--chart-10)',
  'var(--chart-4)',
  'var(--chart-7)',
  'var(--chart-9)',
  'var(--chart-8)',
  'var(--chart-11)',
  'var(--chart-12)',
] as const

/** Neutral slate/zinc fill for remainder ("Other") buckets, prior-period bars, and background tracks. */
export const CHART_NEUTRAL_TOKEN = 'var(--chart-neutral)'
export const CHART_TRACK_TOKEN = 'var(--chart-track)'
export const CHART_CURSOR_TOKEN = 'var(--chart-cursor)'

/**
 * Shared BoardUI hover dimming opacity for non-focused sibling bars, slices, ribbons, and series.
 * Keeps context legible while creating unmistakable visual spotlight on the active datum.
 */
export const CHART_HOVER_DIM_OPACITY = 0.28

/** Standard BoardUI dashed vertical crosshair cursor for Line / Area / Composed charts. */
export const CHART_CROSSHAIR_CURSOR = {
  stroke: 'var(--chart-cursor)',
  strokeWidth: 1,
  strokeDasharray: '3 3',
} as const

/** Standard subtle horizontal gridline config across all Recharts views. */
export const CHART_GRID_STROKE = 'var(--border)'

/**
 * Shared Recharts `<Tooltip>` motion contract:
 * - Smooth GPU-composited `translate3d` glide between adjacent bars/points (`180ms`)
 * - Respects `prefers-reduced-motion` automatically (`isAnimationActive: 'auto'`)
 * - Always pair with a stable React element in `content={<... />}` (NEVER an inline arrow function,
 *   which causes Recharts v3 `React.createElement(fn)` to unmount/remount and flicker on bar switch).
 */
export const CHART_TOOLTIP_MOTION = {
  isAnimationActive: 'auto',
  animationDuration: 180,
  animationEasing: 'ease-out',
  useTranslate3d: true,
  allowEscapeViewBox: { x: false, y: true },
  wrapperStyle: { zIndex: 40, pointerEvents: 'none' },
} as const

/** Stable empty tooltip element for sparklines that render hover readouts in the card header/footer. */
export function NullChartTooltip() {
  return null
}

/**
 * Maps any `var(--chart-N)` token to its paired hover-emphasis shade `var(--chart-N-active)`
 * defined in `tokens-chart-palettes.css`. Passes custom colors/tokens through unchanged.
 */
export function resolveChartActiveColor(color: string): string {
  const m = color.match(/^var\((--chart-\d+)(?:,\s*[^)]+)?\)$/)
  if (m) return `var(${m[1]}-active, ${color})`
  return color
}

/** Pick the Nth chart token (wrapping cleanly across all 12 calibrated hues). */
export function getChartSeriesColor(index: number): string {
  return CHART_PALETTE_SEQUENCE[((index % CHART_PALETTE_SEQUENCE.length) + CHART_PALETTE_SEQUENCE.length) % CHART_PALETTE_SEQUENCE.length]!
}

/**
 * Safely parse Recharts v3 `activeTooltipIndex` (which is frequently returned as a
 * numeric string like `"3"` rather than a `number`) into a validated integer index or `null`.
 */
export function parseChartTooltipIndex(
  raw: number | string | null | undefined,
  maxLength?: number,
): number | null {
  if (raw === null || raw === undefined) return null
  const n =
    typeof raw === 'number'
      ? raw
      : typeof raw === 'string' && raw.trim() !== ''
        ? Number(raw)
        : Number.NaN
  if (!Number.isInteger(n) || n < 0) return null
  if (maxLength !== undefined && n >= maxLength) return null
  return n
}

/* -------------------------------------------------------------------------- */
/* Unified BoardUI Frosted Glass Chart Tooltip (`ChartTooltipCard`)           */
/* -------------------------------------------------------------------------- */

export interface ChartTooltipRow {
  key?: string
  label: string
  value: ReactNode
  color?: string
  /** Optional subtle muted suffix (e.g. `42.1%` or `+12.4%`). */
  meta?: ReactNode
  /** Dim non-focused rows when series isolation is active. */
  dimmed?: boolean
}

export interface ChartTooltipCardProps {
  /** Header label (date, category, time bucket). */
  title?: ReactNode
  /** Optional right-aligned header tag (e.g. `UTC+8`, `YoY`). */
  titleMeta?: ReactNode
  rows: readonly ChartTooltipRow[]
  /** Optional bottom summary row separated by a hairline border (e.g. stacked Total). */
  footer?: {
    label: string
    value: ReactNode
  }
  className?: string
}

/**
 * Single canonical BoardUI frosted-glass chart tooltip used across ALL LarryUI charts:
 * - Translucent `bg-popover/92 backdrop-blur-md` with crisp hairline border & elevated shadow
 * - Smooth spring micro-entrance (`larry-chart-tooltip`)
 * - Colored circular series swatches + right-aligned `font-mono tabular-nums` figures
 * - Optional summary footer row for stacked/multi-series totals
 */
export function ChartTooltipCard({
  title,
  titleMeta,
  rows,
  footer,
  className,
}: Readonly<ChartTooltipCardProps>) {
  if (rows.length === 0) return null

  return (
    <div
      data-slot="chart-tooltip"
      className={`larry-chart-tooltip pointer-events-none min-w-[164px] max-w-[260px] rounded-[var(--r-popover,12px)] border border-border/85 bg-popover/94 px-3 py-2 text-xs text-popover-foreground shadow-lg backdrop-blur-md ${className ?? ''}`}
    >
      {title !== undefined && title !== '' && (
        <div className="mb-1.5 flex items-center justify-between gap-3 border-b border-border/60 pb-1">
          <span className="font-mono text-[11px] font-medium text-foreground">{title}</span>
          {titleMeta && (
            <span className="font-mono text-[10px] text-muted-foreground">{titleMeta}</span>
          )}
        </div>
      )}
      <div className="space-y-1">
        {rows.map((row, idx) => (
          <div
            key={row.key ?? `${row.label}-${idx}`}
            className="flex items-center justify-between gap-4 transition-opacity duration-150"
            style={{ opacity: row.dimmed ? 0.42 : 1 }}
          >
            <span className="flex min-w-0 items-center gap-1.5 whitespace-nowrap text-[11px] text-muted-foreground">
              {row.color && (
                <span
                  aria-hidden
                  className="size-2 shrink-0 rounded-full ring-1 ring-foreground/10"
                  style={{ backgroundColor: row.color }}
                />
              )}
              <span className="truncate">{row.label}</span>
            </span>
            <span className="flex shrink-0 items-baseline gap-1.5 font-mono text-[11.5px] font-semibold tabular-nums text-foreground">
              <span>{row.value}</span>
              {row.meta && (
                <span className="text-[10px] font-normal text-muted-foreground">{row.meta}</span>
              )}
            </span>
          </div>
        ))}
      </div>
      {footer && (
        <div className="mt-1.5 flex items-center justify-between gap-4 border-t border-border/60 pt-1 text-[11px]">
          <span className="font-medium text-muted-foreground">{footer.label}</span>
          <span className="font-mono font-semibold tabular-nums text-foreground">
            {footer.value}
          </span>
        </div>
      )}
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* Recharts Tooltip Adapter (`BoardRechartsTooltip`)                          */
/* -------------------------------------------------------------------------- */

export interface RechartsTooltipPayloadItem {
  name?: string | number
  dataKey?: string | number
  value?: number | string | null
  color?: string
  fill?: string
  stroke?: string
}

/**
 * Drop-in Recharts `<Tooltip content={<BoardRechartsTooltip ... />} />` adapter
 * built directly on `ChartTooltipCard` for zero tooltip fragmentation across charts.
 */
export function BoardRechartsTooltip({
  active,
  payload,
  label,
  formatLabel,
  formatValue,
  filterZero = false,
  showTotal = false,
  totalLabel = 'Total',
  focusedKey,
}: Readonly<{
  active?: boolean
  payload?: readonly RechartsTooltipPayloadItem[]
  label?: string | number
  formatLabel?: (label: string | number) => string
  formatValue?: (val: number | string, name?: string, dataKey?: string) => string
  filterZero?: boolean
  showTotal?: boolean
  totalLabel?: string
  focusedKey?: string | null
}>) {
  if (!active || !payload || payload.length === 0) return null

  const filtered = filterZero
    ? payload.filter((entry) => typeof entry.value === 'number' && entry.value > 0)
    : payload

  if (filtered.length === 0) return null

  const rows: ChartTooltipRow[] = filtered.map((entry, idx) => {
    const nameStr = entry.name !== undefined ? String(entry.name) : String(entry.dataKey ?? idx)
    const keyStr = entry.dataKey !== undefined ? String(entry.dataKey) : nameStr
    const swatch = entry.color ?? entry.stroke ?? entry.fill ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]
    const rawVal = entry.value ?? '—'
    const formatted =
      formatValue && entry.value !== undefined && entry.value !== null
        ? formatValue(entry.value, nameStr, keyStr)
        : typeof entry.value === 'number'
          ? entry.value.toLocaleString()
          : String(rawVal)

    return {
      key: `${keyStr}-${idx}`,
      label: nameStr,
      value: formatted,
      color: swatch,
      dimmed: focusedKey != null && focusedKey !== keyStr && focusedKey !== nameStr,
    }
  })

  let footer: ChartTooltipCardProps['footer']
  if (showTotal && filtered.length > 1) {
    const sum = filtered.reduce((acc, item) => acc + (typeof item.value === 'number' ? item.value : 0), 0)
    if (Number.isFinite(sum) && sum > 0) {
      footer = {
        label: totalLabel,
        value: formatValue ? formatValue(sum, totalLabel) : sum.toLocaleString(),
      }
    }
  }

  const headerTitle =
    label !== undefined && label !== ''
      ? formatLabel
        ? formatLabel(label)
        : label
      : undefined

  return <ChartTooltipCard title={headerTitle} rows={rows} footer={footer} />
}

/* -------------------------------------------------------------------------- */
/* Unified BoardUI Dual-Ring Glowing Active Dot (`ChartGlowDot`)              */
/* -------------------------------------------------------------------------- */

/**
 * BoardUI signature active-point halo for Line / Area / Composed charts:
 * - Soft translucent outer pulse halo (`r = radius + 4.5`, `opacity = 0.22`)
 * - Crisp core dot (`r = radius`) with `var(--card)` knockout stroke ring
 */
export function ChartGlowDot({
  cx,
  cy,
  color,
  radius = 4,
  pulse = true,
}: Readonly<{
  cx?: number
  cy?: number
  color: string
  radius?: number
  pulse?: boolean
}>) {
  if (cx === undefined || cy === undefined || !Number.isFinite(cx) || !Number.isFinite(cy)) {
    return null
  }
  const activeFill = resolveChartActiveColor(color)
  return (
    <g pointerEvents="none">
      <circle
        cx={cx}
        cy={cy}
        r={radius + 4.5}
        fill={activeFill}
        fillOpacity={0.22}
        className={pulse ? 'larry-chart-halo-pulse' : undefined}
      />
      <circle
        cx={cx}
        cy={cy}
        r={radius}
        fill={activeFill}
        stroke="var(--card)"
        strokeWidth={2}
      />
    </g>
  )
}

/* -------------------------------------------------------------------------- */
/* Unified BoardUI Spotlight Bar Shape (`ChartSpotlightBar`)                  */
/* -------------------------------------------------------------------------- */

/**
 * Canonical BoardUI spotlight bar `<Rectangle>` shape:
 * - Zero grey full-column cursor backdrop (`cursor={false}` on `<Tooltip />`)
 * - Non-hovered bars softly dim to `CHART_HOVER_DIM_OPACITY` (`0.28`)
 * - Active hovered bar automatically upgrades `var(--chart-N)` -> `var(--chart-N-active)`
 *   with crisp subtle lift (`150ms var(--ease-spring-soft)`)
 * - Optional series-level dimming (`seriesDimmed`) for interactive legend isolation
 * - Top segment adaptive corner radius `Math.min(maxRadius, w / 2, h)`
 */
export function ChartSpotlightBar({
  color,
  activeColor,
  hoveredIndex,
  stacked = false,
  seriesKey,
  seriesDimmed = false,
  baseOpacity = 1,
  maxRadius = 6,
  index,
  payload,
  ...props
}: RectangleProps & {
  color: string
  activeColor?: string
  hoveredIndex: number | null
  stacked?: boolean
  seriesKey?: string
  seriesDimmed?: boolean
  baseOpacity?: number
  maxRadius?: number
  index?: number
  payload?: Record<string, unknown>
}) {
  const w = Number(props.width ?? 0)
  const h = Number(props.height ?? 0)
  if (h <= 0 || w <= 0) return null

  const isTopSegment = !stacked || !seriesKey || payload?.__top === seriesKey
  const r = isTopSegment ? Math.min(maxRadius, w / 2, h) : 0
  const isColDimmed = hoveredIndex !== null && index !== hoveredIndex
  const isActive = hoveredIndex !== null && index === hoveredIndex && !seriesDimmed
  const resolvedFill = isActive ? (activeColor ?? resolveChartActiveColor(color)) : color
  const opacity = seriesDimmed
    ? 0.16
    : isColDimmed
      ? CHART_HOVER_DIM_OPACITY
      : baseOpacity

  return (
    <Rectangle
      {...props}
      fill={resolvedFill}
      fillOpacity={opacity}
      radius={r > 0 ? [r, r, 0, 0] : [0, 0, 0, 0]}
      style={{
        transition:
          'fill 150ms var(--ease-spring-soft), fill-opacity 150ms var(--ease-spring-soft)',
      }}
    />
  )
}
