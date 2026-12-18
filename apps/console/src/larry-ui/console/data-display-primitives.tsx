// @larry-ui-source: components/console/data-display-primitives.tsx
import {
  RiCloseLine,
  RiExternalLinkLine,
  RiFullscreenLine,
  RiInformationLine,
} from '@remixicon/react'
import { Dialog, Tooltip } from 'radix-ui'
import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from 'react'
import { type RectangleProps } from 'recharts'
import { AdaptiveTabSwitch } from './adaptive-tab-switch'
import {
  BoardRechartsTooltip,
  CHART_CROSSHAIR_CURSOR,
  CHART_CURSOR_TOKEN,
  CHART_GRID_STROKE,
  CHART_HOVER_DIM_OPACITY,
  CHART_NEUTRAL_TOKEN,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  CHART_TRACK_TOKEN,
  ChartGlowDot,
  ChartSpotlightBar,
  ChartTooltipCard,
  NullChartTooltip,
  getChartSeriesColor,
  parseChartTooltipIndex,
  resolveChartActiveColor,
  type ChartTooltipCardProps,
  type ChartTooltipRow,
  type RechartsTooltipPayloadItem,
} from './chart-primitives'
import type { SegmentedOption } from './filter-bar-patterns'

export {
  BoardRechartsTooltip,
  CHART_CROSSHAIR_CURSOR,
  CHART_CURSOR_TOKEN,
  CHART_GRID_STROKE,
  CHART_HOVER_DIM_OPACITY,
  CHART_NEUTRAL_TOKEN,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  CHART_TRACK_TOKEN,
  ChartGlowDot,
  ChartSpotlightBar,
  ChartTooltipCard,
  NullChartTooltip,
  getChartSeriesColor,
  parseChartTooltipIndex,
  resolveChartActiveColor,
  type ChartTooltipCardProps,
  type ChartTooltipRow,
  type RechartsTooltipPayloadItem,
}

export type ResponsiveBreakpoint = 'sm' | 'md' | 'lg' | 'xl' | '2xl'

export interface AdaptiveBarLayout {
  maxBarSize: number
  barCategoryGap: string
}

export interface AdaptiveSparklinePoint {
  label: string
  v: number | null
}

export type AdaptiveSparklineVariant = 'area' | 'bar' | 'line'

export interface DataLegendStatItem {
  label: string
  value: string
  tone?: 'default' | 'critical' | 'accent'
}

export interface NumericSeriesStats {
  latest: number | null
  avg: number | null
  min: number | null
  max: number | null
  p95: number | null
}

/** Shared chart SVG focus-ring suppression + pointer affordance on interactive chart marks. */
export const CHART_OUTLINE_RESET_CLASS =
  '[&_.recharts-layer]:outline-none [&_.recharts-surface]:outline-none [&_.recharts-wrapper]:outline-none [&_svg:focus:not(:focus-visible)]:outline-none [&_.recharts-bar-rectangle]:cursor-pointer [&_.recharts-pie-sector]:cursor-pointer [&_.recharts-scatter-symbol]:cursor-pointer'

/** Shared hover-reveal inspect button class (visible on hover, keyboard focus, or touch devices). */
export const HOVER_INSPECT_BUTTON_CLASS =
  'inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-0 transition-[opacity,background-color,color] duration-150 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] hover:bg-accent hover:text-foreground focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100'

/** Shared tactile card hover elevation class for interactive metric & health cards. */
export const INTERACTIVE_CARD_HOVER_CLASS =
  'transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 hover:border-foreground/30 hover:bg-muted/20 hover:shadow-sm'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

/**
 * Compute adaptive bar width and category gap based on bucket count `n`
 * so 7d charts never look skinny and 30d+ charts never crowd together.
 */
export function computeAdaptiveBarLayout(bucketCount: number): AdaptiveBarLayout {
  if (bucketCount <= 3) return { maxBarSize: 72, barCategoryGap: '26%' }
  if (bucketCount <= 8) return { maxBarSize: 60, barCategoryGap: '22%' }
  if (bucketCount <= 15) return { maxBarSize: 44, barCategoryGap: '20%' }
  if (bucketCount <= 31) return { maxBarSize: 30, barCategoryGap: '18%' }
  return { maxBarSize: 18, barCategoryGap: '14%' }
}

/** Compute standard Grafana legend stats (`latest / avg / min / max / p95`) from numeric values. */
export function computeNumericSeriesStats(
  values: ReadonlyArray<number | null | undefined>,
): NumericSeriesStats {
  const nums = values.filter((v): v is number => typeof v === 'number' && Number.isFinite(v))
  if (nums.length === 0) {
    return { latest: null, avg: null, min: null, max: null, p95: null }
  }
  const sorted = [...nums].sort((a, b) => a - b)
  const sum = nums.reduce((acc, x) => acc + x, 0)
  const p95Idx = Math.min(sorted.length - 1, Math.floor(sorted.length * 0.95))
  return {
    latest: nums[nums.length - 1]!,
    avg: sum / nums.length,
    min: sorted[0]!,
    max: sorted[sorted.length - 1]!,
    p95: sorted[p95Idx]!,
  }
}

/**
 * Unified BoardUI spotlight bar `<Rectangle>` shape:
 * - Zero grey full-column cursor backdrop (`cursor={false} offset={14}` on `<Tooltip />`)
 * - Non-hovered bars softly dim to `CHART_HOVER_DIM_OPACITY` (`0.28`)
 * - Active hovered bar upgrades `var(--chart-N)` -> `var(--chart-N-active)` with `150ms var(--ease-spring-soft)`
 * - Top segment adaptive corner radius `Math.min(6, w / 2, h)` (flush `[0,0,0,0]` for lower stacked segments)
 */
export function SpotlightBarShape(
  props: RectangleProps & {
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
  },
) {
  return <ChartSpotlightBar {...props} />
}

/**
 * Responsive Segmented Switch delegating directly to unified `AdaptiveTabSwitch(variant="segmented")`:
 * - Shares the same sliding spring thumb + container-aware dropdown / mobile bottom sheet engine
 * - Preserves `collapseBelow` breakpoint prop while preventing toolbar wrapping or squeezing.
 */
export function ResponsiveSegmented<T extends string>({
  value,
  onChange,
  options,
  label,
  collapseBelow = 'lg',
  prefixIcon,
  className,
}: Readonly<{
  value: T
  onChange: (value: T) => void
  options: readonly SegmentedOption<T>[]
  label: string
  collapseBelow?: ResponsiveBreakpoint
  prefixIcon?: ReactNode
  triggerClassName?: string
  className?: string
}>) {
  const items = useMemo(
    () =>
      options.map((opt) => ({
        value: opt.value,
        label: opt.label,
      })),
    [options],
  )
  return (
    <div
      className={joinClass('inline-flex items-center', className)}
      data-slot="responsive-segmented"
    >
      <AdaptiveTabSwitch
        value={value}
        onChange={onChange}
        items={items}
        label={label}
        variant="segmented"
        size="sm"
        collapseStrategy={collapseBelow}
        triggerPrefixIcon={prefixIcon}
        align="end"
      />
    </div>
  )
}

/**
 * Sticky translucent frosted-glass control bar (`bg-background/80 backdrop-blur-md border-b border-border/50`).
 * Anchors view/dimension filters on the left and time range + actions on the right.
 */
export function StickyControlBar({
  left,
  right,
  className,
}: Readonly<{
  left: ReactNode
  right?: ReactNode
  className?: string
}>) {
  return (
    <div
      data-slot="sticky-control-bar"
      className={joinClass(
        'sticky top-0 z-20 flex flex-wrap items-center justify-between gap-2 border-b border-border/50 bg-background/80 py-2 backdrop-blur-md',
        className,
      )}
    >
      <div className="flex min-w-0 flex-wrap items-center gap-2">{left}</div>
      {right && <div className="ml-auto flex shrink-0 flex-wrap items-center gap-2">{right}</div>}
    </div>
  )
}

function defaultCompactSparkValue(v: number): string {
  if (v > 0 && v < 1) return v.toFixed(1)
  if (v >= 1_000_000_000) return `${(v / 1_000_000_000).toFixed(1)}B`
  if (v >= 1_000_000) return `${(v / 1_000_000).toFixed(1)}M`
  if (v >= 1_000) return `${(v / 1_000).toFixed(1)}K`
  return Math.round(v).toLocaleString('en-US')
}

function compactAdaptiveBuckets(
  points: readonly AdaptiveSparklinePoint[],
  maxBuckets: number,
): Array<{ label: string; v: number }> {
  const clean = points.map((p) => ({
    label: p.label,
    v: p.v !== null && Number.isFinite(p.v) ? Math.max(0, p.v) : 0,
  }))
  if (clean.length <= maxBuckets) return clean
  const groupSize = Math.ceil(clean.length / maxBuckets)
  const out: Array<{ label: string; v: number }> = []
  for (let i = 0; i < clean.length; i += groupSize) {
    const slice = clean.slice(i, i + groupSize)
    const first = slice[0]!
    const last = slice[slice.length - 1]!
    out.push({
      label: slice.length > 1 ? `${first.label} ~ ${last.label}` : first.label,
      v: slice.reduce((acc, p) => acc + p.v, 0),
    })
  }
  return out
}

/**
 * Universal auto-sizing responsive SVG sparkline (`flex-1 min-w-[96px]` + `ResizeObserver`, zero distortion):
 * - Supports `variant="area"` (continuous gradient trend), `variant="bar"` (adaptive full-width downsampling
 *   spotlight bars with zero awkward whitespace), and `variant="line"` (clean curve without fill).
 * - Window peak highlight: dashed drop-line + glow halo (`area`/`line`) or peak spotlight (`bar`) + bilingual
 *   top-right peak readout (`padTop=18`).
 * - Interactive hover scrubbing (`cursor-crosshair`): crosshair/spotlight dimming + live `label · value` pill.
 */
export function AdaptiveSparkline({
  points,
  variant = 'area',
  stroke = 'var(--chart-1)',
  threshold,
  height = 56,
  maxBuckets = 16,
  peakLabel,
  ariaLabel,
  formatValue = defaultCompactSparkValue,
  onHoverChange,
  className,
}: Readonly<{
  points: readonly AdaptiveSparklinePoint[]
  variant?: AdaptiveSparklineVariant
  stroke?: string
  threshold?: number
  height?: number
  maxBuckets?: number
  peakLabel?: string
  ariaLabel?: string
  formatValue?: (v: number) => string
  onHoverChange?: (point: { label: string; value: number } | null) => void
  className?: string
}>) {
  const uid = useId().replace(/:/g, '')
  const hostRef = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(200)
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const gradId = `ad-spark-${uid}`

  const isZh =
    typeof document !== 'undefined' &&
    document.documentElement.lang.toLowerCase().startsWith('zh')
  const resolvedPeakLabel = peakLabel ?? (isZh ? '峰' : 'Peak')

  useEffect(() => {
    const el = hostRef.current
    if (!el) return
    const update = () => {
      const w = Math.floor(el.getBoundingClientRect().width)
      if (w > 40) setWidth(w)
    }
    update()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(update)
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  const valid = useMemo(() => {
    const out: Array<{ idx: number; label: string; v: number }> = []
    points.forEach((p, idx) => {
      if (p.v !== null && Number.isFinite(p.v)) out.push({ idx, label: p.label, v: p.v })
    })
    return out
  }, [points])

  if (valid.length < 2) return null

  /* ---- Adaptive Full-Width Spotlight Bar Variant ---- */
  if (variant === 'bar') {
    const padX = 4
    const padTop = 18
    const padBottom = 4
    const plotW = Math.max(24, width - padX * 2)
    const plotH = Math.max(12, height - padTop - padBottom)
    const widthSafeCap = Math.max(6, Math.floor(plotW / 10))
    const effectiveCap = Math.min(maxBuckets, widthSafeCap)
    const bars = compactAdaptiveBuckets(points, effectiveCap)
    const n = bars.length
    if (n === 0) return null

    const maxV = Math.max(...bars.map((b) => b.v), 0)
    const safeMax = maxV > 0 ? maxV : 1
    let peakIdx = 0
    for (let i = 1; i < n; i++) {
      if (bars[i]!.v > bars[peakIdx]!.v) peakIdx = i
    }
    const peakBar = bars[peakIdx]!
    const hasDistinctPeak = maxV > 0
    const peakOverThreshold =
      threshold !== undefined &&
      ((threshold === 0 && peakBar.v > 0) || (threshold > 0 && peakBar.v >= threshold))
    const peakColor = peakOverThreshold ? 'var(--destructive)' : stroke

    const baseGap = n <= 8 ? Math.max(4, Math.min(8, plotW * 0.028)) : Math.max(2.5, Math.min(5, plotW / (n * 5)))
    const barW = Math.max(3, Math.min(34, (plotW - (n - 1) * baseGap) / n))
    const gap =
      n > 1
        ? Math.min(12, Math.max(baseGap, (plotW - n * barW) / (n - 1)))
        : 0
    const usedW = n * barW + (n - 1) * gap
    const startX = padX + Math.max(0, (plotW - usedW) / 2)

    const barRects = bars.map((bar, i) => {
      const h = bar.v > 0 ? Math.max(3, (bar.v / safeMax) * plotH) : 1.5
      const x = startX + i * (barW + gap)
      const y = height - padBottom - h
      return { ...bar, idx: i, x, y, w: barW, h, cx: x + barW / 2 }
    })

    const hoveredBar = hoverIdx !== null ? barRects[hoverIdx] ?? null : null
    const latestBar = barRects[barRects.length - 1]!
    const barSummary =
      ariaLabel ??
      (isZh
        ? `趋势图：共 ${barRects.length} 项，最新 ${latestBar.label} ${formatValue(latestBar.v)}，峰值 ${peakBar.label} ${formatValue(peakBar.v)}`
        : `Sparkline chart: ${barRects.length} points, latest ${latestBar.label} ${formatValue(latestBar.v)}, peak ${peakBar.label} ${formatValue(peakBar.v)}`)

    function selectBar(idx: number) {
      const clamped = Math.max(0, Math.min(barRects.length - 1, idx))
      setHoverIdx(clamped)
      const hit = barRects[clamped]
      if (hit) onHoverChange?.({ label: hit.label, value: hit.v })
    }

    function handleBarMove(e: PointerEvent<HTMLDivElement>) {
      const rect = hostRef.current?.getBoundingClientRect()
      if (!rect || !barRects.length) return
      const relX = e.clientX - rect.left
      let best = 0
      let bestDist = Infinity
      for (let i = 0; i < barRects.length; i++) {
        const d = Math.abs(barRects[i]!.cx - relX)
        if (d < bestDist) {
          bestDist = d
          best = i
        }
      }
      selectBar(best)
    }

    function handleBarLeave() {
      setHoverIdx(null)
      onHoverChange?.(null)
    }

    function handleBarKeyDown(e: KeyboardEvent<HTMLDivElement>) {
      if (!barRects.length) return
      if (e.key === 'ArrowRight') {
        e.preventDefault()
        selectBar(hoverIdx === null ? 0 : hoverIdx + 1)
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault()
        selectBar(hoverIdx === null ? barRects.length - 1 : hoverIdx - 1)
      } else if (e.key === 'Home') {
        e.preventDefault()
        selectBar(0)
      } else if (e.key === 'End') {
        e.preventDefault()
        selectBar(barRects.length - 1)
      } else if (e.key === 'Escape') {
        handleBarLeave()
      }
    }

    return (
      <div
        ref={hostRef}
        tabIndex={0}
        role="group"
        aria-roledescription={isZh ? '交互式趋势图' : 'interactive sparkline'}
        aria-label={barSummary}
        onPointerDown={handleBarMove}
        onPointerMove={handleBarMove}
        onPointerLeave={handleBarLeave}
        onPointerCancel={handleBarLeave}
        onKeyDown={handleBarKeyDown}
        onBlur={handleBarLeave}
        style={{ height }}
        className={joinClass(
          'relative min-w-[96px] flex-1 cursor-crosshair rounded-md outline-none select-none focus-visible:ring-2 focus-visible:ring-ring',
          className,
        )}
        data-slot="overview-sparkline"
        data-variant="bar"
      >
        <span role="status" aria-live="polite" className="sr-only">
          {hoveredBar ? `${hoveredBar.label}: ${formatValue(hoveredBar.v)}` : ''}
        </span>
        {hoveredBar ? (
          <span
            data-slot="sparkline-hover-readout"
            className="larry-chart-tooltip pointer-events-none absolute top-0 right-0 inline-flex items-center gap-1 rounded-md border border-border/85 bg-popover/94 px-1.5 py-px font-mono text-[10px] leading-4 font-medium tabular-nums text-popover-foreground shadow-sm backdrop-blur-md"
          >
            <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: resolveChartActiveColor(stroke) }} />
            <span className="text-muted-foreground">{hoveredBar.label}</span>
            <span>{formatValue(hoveredBar.v)}</span>
          </span>
        ) : hasDistinctPeak ? (
          <span
            data-slot="sparkline-peak-readout"
            className={joinClass(
              'pointer-events-none absolute top-0 right-0 inline-flex items-center gap-1 rounded bg-card/85 px-1 font-mono text-[10px] leading-4 font-medium tabular-nums',
              peakOverThreshold ? 'text-destructive' : 'text-foreground',
            )}
          >
            <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: peakColor }} />
            {resolvedPeakLabel} {formatValue(peakBar.v)}
          </span>
        ) : null}

        <svg
          width={width}
          height={height}
          viewBox={`0 0 ${width} ${height}`}
          role="img"
          aria-label={barSummary}
          className="block size-full overflow-visible"
        >
          <line
            x1={padX}
            y1={height - padBottom}
            x2={width - padX}
            y2={height - padBottom}
            stroke="var(--border)"
            strokeWidth={1}
            strokeOpacity={0.75}
          />
          {barRects.map((bar) => {
            const isHovered = hoverIdx === bar.idx
            const isDimmed = hoverIdx !== null && !isHovered
            const isPeak = bar.idx === peakIdx && hasDistinctPeak
            const r = Math.min(4, bar.w / 2, bar.h / 2)
            const baseFill = isPeak && peakColor !== stroke ? peakColor : stroke
            const fill = isHovered ? resolveChartActiveColor(baseFill) : baseFill
            return (
              <rect
                key={`${bar.label}-${bar.idx}`}
                x={bar.x}
                y={bar.y}
                width={bar.w}
                height={bar.h}
                rx={r}
                ry={r}
                fill={fill}
                fillOpacity={isDimmed ? CHART_HOVER_DIM_OPACITY : isHovered || isPeak ? 1 : 0.8}
                style={{
                  transition:
                    'fill 150ms var(--ease-spring-soft), fill-opacity 150ms var(--ease-spring-soft)',
                }}
              />
            )
          })}
        </svg>
      </div>
    )
  }

  /* ---- Adaptive Full-Width Area / Line Variant ---- */
  const padX = 6
  const padTop = 18
  const padBottom = 5
  const plotW = Math.max(20, width - padX * 2)
  const plotH = Math.max(12, height - padTop - padBottom)

  const minV = Math.min(...valid.map((p) => p.v))
  const maxV = Math.max(...valid.map((p) => p.v))
  const flat = Math.abs(maxV - minV) < 1e-6
  const lo = flat ? Math.max(0, minV - 1) : Math.max(0, minV - (maxV - minV) * 0.12)
  const hi = flat ? maxV + 1 : maxV + (maxV - minV) * 0.12
  const span = Math.max(1e-6, hi - lo)
  const maxIdx = Math.max(1, points.length - 1)

  const coords = valid.map((p) => ({
    ...p,
    x: padX + (p.idx / maxIdx) * plotW,
    y: flat ? padTop + plotH * 0.55 : padTop + (1 - (p.v - lo) / span) * plotH,
  }))

  let peak = coords[0]!
  for (const c of coords) {
    if (c.v > peak.v) peak = c
  }
  const latest = coords[coords.length - 1]!
  const hovered = hoverIdx !== null ? coords[hoverIdx] ?? null : null
  const hasDistinctPeak = !flat && peak.v > 0
  const peakOverThreshold =
    threshold !== undefined &&
    ((threshold === 0 && peak.v > 0) || (threshold > 0 && peak.v >= threshold))
  const peakColor = peakOverThreshold ? 'var(--destructive)' : 'var(--chart-3)'

  const lineD = coords.map((c, i) => `${i === 0 ? 'M' : 'L'}${c.x.toFixed(1)},${c.y.toFixed(1)}`).join(' ')
  const areaD = `${lineD} L${latest.x.toFixed(1)},${(height - padBottom).toFixed(1)} L${coords[0]!.x.toFixed(1)},${(height - padBottom).toFixed(1)} Z`

  const lineSummary =
    ariaLabel ??
    (isZh
      ? `趋势图：共 ${coords.length} 个数据点，最新 ${latest.label} ${formatValue(latest.v)}，峰值 ${peak.label} ${formatValue(peak.v)}`
      : `Sparkline chart: ${coords.length} points, latest ${latest.label} ${formatValue(latest.v)}, peak ${peak.label} ${formatValue(peak.v)}`)

  function selectPoint(idx: number) {
    const clamped = Math.max(0, Math.min(coords.length - 1, idx))
    setHoverIdx(clamped)
    const hit = coords[clamped]
    if (hit) onHoverChange?.({ label: hit.label, value: hit.v })
  }

  function handleMove(e: PointerEvent<HTMLDivElement>) {
    const rect = hostRef.current?.getBoundingClientRect()
    if (!rect || !coords.length) return
    const relX = e.clientX - rect.left
    let best = 0
    let bestDist = Infinity
    for (let i = 0; i < coords.length; i++) {
      const d = Math.abs(coords[i]!.x - relX)
      if (d < bestDist) {
        bestDist = d
        best = i
      }
    }
    selectPoint(best)
  }

  function handleLeave() {
    setHoverIdx(null)
    onHoverChange?.(null)
  }

  function handleKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    if (!coords.length) return
    if (e.key === 'ArrowRight') {
      e.preventDefault()
      selectPoint(hoverIdx === null ? 0 : hoverIdx + 1)
    } else if (e.key === 'ArrowLeft') {
      e.preventDefault()
      selectPoint(hoverIdx === null ? coords.length - 1 : hoverIdx - 1)
    } else if (e.key === 'Home') {
      e.preventDefault()
      selectPoint(0)
    } else if (e.key === 'End') {
      e.preventDefault()
      selectPoint(coords.length - 1)
    } else if (e.key === 'Escape') {
      handleLeave()
    }
  }

  return (
    <div
      ref={hostRef}
      tabIndex={0}
      role="group"
      aria-roledescription={isZh ? '交互式趋势图' : 'interactive sparkline'}
      aria-label={lineSummary}
      onPointerDown={handleMove}
      onPointerMove={handleMove}
      onPointerLeave={handleLeave}
      onPointerCancel={handleLeave}
      onKeyDown={handleKeyDown}
      onBlur={handleLeave}
      style={{ height }}
      className={joinClass(
        'relative min-w-[96px] flex-1 cursor-crosshair rounded-md outline-none select-none focus-visible:ring-2 focus-visible:ring-ring',
        className,
      )}
      data-slot="overview-sparkline"
      data-variant={variant}
    >
      <span role="status" aria-live="polite" className="sr-only">
        {hovered ? `${hovered.label}: ${formatValue(hovered.v)}` : ''}
      </span>
      {hovered ? (
        <span
          data-slot="sparkline-hover-readout"
          className="larry-chart-tooltip pointer-events-none absolute top-0 right-0 inline-flex items-center gap-1 rounded-md border border-border/85 bg-popover/94 px-1.5 py-px font-mono text-[10px] leading-4 font-medium tabular-nums text-popover-foreground shadow-sm backdrop-blur-md"
        >
          <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: resolveChartActiveColor(stroke) }} />
          <span className="text-muted-foreground">{hovered.label}</span>
          <span>{formatValue(hovered.v)}</span>
        </span>
      ) : hasDistinctPeak ? (
        <span
          data-slot="sparkline-peak-readout"
          className={joinClass(
            'pointer-events-none absolute top-0 right-0 inline-flex items-center gap-1 rounded bg-card/85 px-1 font-mono text-[10px] leading-4 font-medium tabular-nums',
            peakOverThreshold ? 'text-destructive' : 'text-foreground',
          )}
        >
          <span aria-hidden="true" className="size-1.5 rounded-full" style={{ backgroundColor: peakColor }} />
          {resolvedPeakLabel} {formatValue(peak.v)}
        </span>
      ) : null}

      <svg
        width={width}
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        role="img"
        aria-label={lineSummary}
        className="block size-full overflow-visible"
      >
        {variant === 'area' && (
          <>
            <defs>
              <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor={stroke} stopOpacity={hovered ? 0.3 : 0.22} />
                <stop offset="100%" stopColor={stroke} stopOpacity={0.01} />
              </linearGradient>
            </defs>
            <path d={areaD} fill={`url(#${gradId})`} className="transition-opacity duration-150" />
          </>
        )}
        <path
          d={lineD}
          fill="none"
          stroke={stroke}
          strokeWidth={hovered ? 2.1 : 1.75}
          strokeLinejoin="round"
          strokeLinecap="round"
          className="transition-[stroke-width] duration-150"
        />
        {hasDistinctPeak && (
          <g opacity={hovered ? 0.55 : 1}>
            <line
              x1={peak.x}
              y1={peak.y}
              x2={peak.x}
              y2={height - padBottom}
              stroke={peakColor}
              strokeWidth={1}
              strokeDasharray="2 2"
              strokeOpacity={0.45}
            />
            <circle cx={peak.x} cy={peak.y} r={5.5} fill={peakColor} fillOpacity={0.22} />
            <circle cx={peak.x} cy={peak.y} r={2.8} fill={peakColor} stroke="var(--card)" strokeWidth={1.2} />
          </g>
        )}
        {hovered ? (
          <g>
            <line
              x1={hovered.x}
              y1={padTop - 2}
              x2={hovered.x}
              y2={height - padBottom}
              stroke="var(--chart-cursor)"
              strokeWidth={1}
              strokeDasharray="2.5 2.5"
            />
            <ChartGlowDot cx={hovered.x} cy={hovered.y} color={stroke} radius={3.2} />
          </g>
        ) : (
          <circle cx={latest.x} cy={latest.y} r={2.2} fill={stroke} stroke="var(--card)" strokeWidth={1} />
        )}
      </svg>
    </div>
  )
}

/**
 * Single-line de-noised Grafana-grade panel header:
 * - Left: concise title + optional `(i)` tooltip + optional inline metric/badge
 * - Right: optional peak readout + optional extra action + hover-reveal `RiFullscreenLine` inspect button
 */
export function DataPanelHeader({
  title,
  info,
  inlineMetric,
  peakText,
  extra,
  onInspect,
  inspectLabel,
  className,
}: Readonly<{
  title: ReactNode
  info?: string
  inlineMetric?: ReactNode
  peakText?: string | null
  extra?: ReactNode
  onInspect?: () => void
  inspectLabel?: string
  className?: string
}>) {
  return (
    <figcaption
      data-slot="data-panel-header"
      className={joinClass(
        'mb-2 flex min-h-7 items-center justify-between gap-2 text-sm',
        className,
      )}
    >
      <div className="flex min-w-0 items-baseline gap-2">
        <span className="inline-flex min-w-0 items-center gap-1.5">
          <span className="truncate font-medium text-foreground">{title}</span>
          {info && (
            <Tooltip.Provider delayDuration={450}>
              <Tooltip.Root>
                <Tooltip.Trigger asChild>
                  <button
                    type="button"
                    data-compact-target=""
                    aria-label={typeof title === 'string' ? `${title}说明` : '指标说明'}
                    className="inline-flex size-6 shrink-0 cursor-help items-center justify-center rounded-full text-muted-foreground/75 transition-colors hover:bg-accent/70 hover:text-foreground"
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
        {inlineMetric}
      </div>

      <div className="flex shrink-0 items-center gap-2">
        {peakText && (
          <span className="font-mono text-xs tabular-nums text-muted-foreground">{peakText}</span>
        )}
        {extra}
        {onInspect && (
          <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
            <Tooltip.Root>
              <Tooltip.Trigger asChild>
                <button
                  type="button"
                  data-slot="panel-inspect-trigger"
                  onClick={onInspect}
                  aria-label={inspectLabel ?? '放大查看详情'}
                  className={HOVER_INSPECT_BUTTON_CLASS}
                >
                  <RiFullscreenLine className="size-3.5" aria-hidden="true" />
                </button>
              </Tooltip.Trigger>
              <Tooltip.Portal>
                <Tooltip.Content
                  side="top"
                  sideOffset={6}
                  className="z-50 max-w-xs break-words [overflow-wrap:anywhere] rounded-md border border-border bg-popover px-2 py-1 text-[11px] text-popover-foreground shadow-md"
                >
                  {inspectLabel ?? '放大查看详情'}
                </Tooltip.Content>
              </Tooltip.Portal>
            </Tooltip.Root>
          </Tooltip.Provider>
        )}
      </div>
    </figcaption>
  )
}

/** Grafana-grade horizontal Legend Stats Bar (Current / Avg / Min / Peak / P95 / Threshold). */
export function DataLegendStatsBar({
  items,
  className,
}: Readonly<{
  items: readonly DataLegendStatItem[]
  className?: string
}>) {
  if (items.length === 0) return null
  return (
    <div
      data-slot="legend-stats-bar"
      className={joinClass(
        'grid grid-cols-3 gap-2 rounded-lg border border-border bg-muted/35 px-3 py-2 sm:grid-cols-6',
        className,
      )}
    >
      {items.map((item) => (
        <div key={item.label} className="min-w-0">
          <div className="text-[10.5px] text-muted-foreground">{item.label}</div>
          <div
            className={joinClass(
              'mt-0.5 truncate font-mono text-xs font-semibold tabular-nums',
              item.tone === 'critical'
                ? 'text-destructive'
                : item.tone === 'accent'
                  ? 'text-brand-accent'
                  : 'text-foreground',
            )}
          >
            {item.value}
          </div>
        </div>
      ))}
    </div>
  )
}

/**
 * Universal Grafana Panel Inspect Modal (`max-w-5xl`, Radix Dialog, `Esc` closes):
 * Reusable across Bar Charts, Composed Charts, Monitor Charts, KPI Cards, and Ranking Tables.
 */
export function DataPanelInspectModal({
  open,
  onOpenChange,
  title,
  badge,
  subtitle,
  headerControls,
  externalHref,
  externalLabel = '原生平台',
  onExternalAction,
  stats,
  dataSlot = 'data-panel-inspect-modal',
  children,
}: Readonly<{
  open: boolean
  onOpenChange: (open: boolean) => void
  title: ReactNode
  /** Optional inline resource/context badge rendered next to `title`. */
  badge?: ReactNode
  subtitle?: string
  headerControls?: ReactNode
  externalHref?: string
  externalLabel?: string
  onExternalAction?: () => void
  stats?: readonly DataLegendStatItem[]
  dataSlot?: string
  children: ReactNode
}>) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-black/45 backdrop-blur-xs" />
        <Dialog.Content
          data-slot={dataSlot}
          aria-describedby={undefined}
          className="larry-dialog-surface fixed top-1/2 left-1/2 z-50 flex max-h-[90dvh] w-[calc(100%-2rem)] max-w-5xl -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-[var(--r-panel,16px)] border border-border bg-card text-card-foreground shadow-2xl outline-none"
        >
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-5 py-3.5">
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <Dialog.Title className="truncate text-sm font-semibold text-foreground sm:text-base">
                  {title}
                </Dialog.Title>
                {badge}
              </div>
              {subtitle && (
                <p className="mt-0.5 truncate text-xs text-muted-foreground">{subtitle}</p>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {headerControls}
              {(externalHref || onExternalAction) &&
                (onExternalAction ? (
                  <button
                    type="button"
                    onClick={onExternalAction}
                    className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-border bg-background px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    <span>{externalLabel}</span>
                    <RiExternalLinkLine className="size-3.5" aria-hidden />
                  </button>
                ) : (
                  <a
                    href={externalHref}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-border bg-background px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    <span>{externalLabel}</span>
                    <RiExternalLinkLine className="size-3.5" aria-hidden="true" />
                    <span className="sr-only"> (opens in new tab)</span>
                  </a>
                ))}
              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label="关闭放大视图"
                  className="inline-flex size-8 cursor-pointer items-center justify-center rounded-lg border border-border bg-background text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                >
                  <RiCloseLine className="size-4" aria-hidden="true" />
                </button>
              </Dialog.Close>
            </div>
          </div>

          <div className="min-h-0 flex-1 space-y-3 overflow-y-auto overscroll-contain p-5">
            {stats && stats.length > 0 && <DataLegendStatsBar items={stats} />}
            {children}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
