// @larry-ui-source: components/console/lightweight-charts.tsx
import { RiAlertLine, RiCalendarLine, RiCloseLine } from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import {
  CHART_HOVER_DIM_OPACITY,
  CHART_PALETTE_SEQUENCE,
  resolveChartActiveColor,
} from './data-display-primitives'
import { fmtCompactCount } from './format-smart-units'

export interface HorizontalBarItem {
  key: string
  label: string
  value: number
  hint?: string
  color?: string
}

/**
 * Lightweight horizontal ranked bar chart aligned with BoardUI chart standards:
 * - Calibrated multi-hue `--chart-*` palette on `--chart-track` rails
 * - Hover spotlight dimming (active row lifts to `--chart-N-active`, siblings soften to 0.36)
 */
export function HBarChart({
  items,
  formatValue = (v: number) => fmtCompactCount(v),
  className,
}: Readonly<{
  items: readonly HorizontalBarItem[]
  formatValue?: (v: number) => string
  className?: string
}>) {
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const max = Math.max(...items.map((i) => i.value), 1)

  return (
    <div
      data-slot="h-bar-chart"
      className={`space-y-2 rounded-xl border border-border bg-card p-4 transition-colors hover:border-foreground/20 ${className ?? ''}`}
    >
      {items.map((item, idx) => {
        const pct = Math.max(2, (item.value / max) * 100)
        const baseColor = item.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!
        const isActive = hoveredKey === item.key
        const isDimmed = hoveredKey !== null && !isActive
        return (
          <button
            key={item.key}
            type="button"
            aria-pressed={isActive}
            onMouseEnter={() => setHoveredKey(item.key)}
            onMouseLeave={() => setHoveredKey(null)}
            onFocus={() => setHoveredKey(item.key)}
            onBlur={() => setHoveredKey(null)}
            onClick={() => setHoveredKey((prev) => (prev === item.key ? null : item.key))}
            style={{ opacity: isDimmed ? CHART_HOVER_DIM_OPACITY + 0.08 : 1 }}
            className="block w-full cursor-pointer space-y-1 rounded-lg px-1.5 py-1 text-left transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 hover:bg-muted/45"
          >
            <div className="flex items-baseline justify-between gap-2 text-xs">
              <span className="flex min-w-0 items-center gap-1.5 font-medium text-foreground">
                <span
                  aria-hidden="true"
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: isActive ? resolveChartActiveColor(baseColor) : baseColor }}
                />
                <span title={item.label} className="truncate">
                  {item.label}
                </span>
              </span>
              <span className="shrink-0 font-mono text-[11.5px] tabular-nums text-muted-foreground">
                <strong className="font-semibold text-foreground">{formatValue(item.value)}</strong>
                {item.hint ? ` · ${item.hint}` : ''}
              </span>
            </div>
            <div className="h-2 w-full overflow-hidden rounded-full bg-chart-track">
              <div
                className="h-full rounded-full transition-[width,background-color,opacity] duration-200"
                style={{
                  width: `${pct}%`,
                  backgroundColor: isActive ? resolveChartActiveColor(baseColor) : baseColor,
                }}
              />
            </div>
          </button>
        )
      })}
    </div>
  )
}

export interface FunnelStep {
  key: string
  label: string
  count: number
  color?: string
}

const FUNNEL_PALETTE = [
  'var(--chart-6)',
  'var(--chart-4)',
  'var(--chart-1)',
  'var(--chart-7)',
  'var(--chart-5)',
  'var(--chart-10)',
] as const

/**
 * Conversion funnel bar with progressive BoardUI multi-hue ramp, hover spotlight isolation,
 * and automatic statistical low-sample warning (< 30).
 */
export function FunnelBar({
  steps,
  lowSampleThreshold = 30,
  className,
}: Readonly<{
  steps: readonly FunnelStep[]
  lowSampleThreshold?: number
  className?: string
}>) {
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const top = Math.max(steps[0]?.count ?? 0, 1)
  const lowSample = (steps[0]?.count ?? 0) < lowSampleThreshold

  return (
    <div
      data-slot="funnel-bar"
      className={`space-y-2 rounded-xl border border-border bg-card p-4 transition-colors hover:border-foreground/20 ${className ?? ''}`}
    >
      {lowSample && (
        <div className="mb-1 flex items-center gap-1.5 rounded-lg border border-warning-border bg-warning-bg px-2.5 py-1.5 text-[11px] font-medium text-warning-foreground">
          <RiAlertLine className="size-3.5 shrink-0" aria-hidden />
          <span>样本量低于 {lowSampleThreshold}，转化率存在统计波动</span>
        </div>
      )}

      {steps.map((step, idx) => {
        const pctOfTop = Math.min(100, (step.count / top) * 100)
        const prev = idx > 0 ? steps[idx - 1]!.count : step.count
        const stepConv = prev > 0 ? ((step.count / prev) * 100).toFixed(1) : '0.0'
        const baseColor = step.color ?? FUNNEL_PALETTE[idx % FUNNEL_PALETTE.length]!
        const isActive = hoveredKey === step.key
        const isDimmed = hoveredKey !== null && !isActive
        return (
          <button
            key={step.key}
            type="button"
            aria-pressed={isActive}
            onMouseEnter={() => setHoveredKey(step.key)}
            onMouseLeave={() => setHoveredKey(null)}
            onFocus={() => setHoveredKey(step.key)}
            onBlur={() => setHoveredKey(null)}
            onClick={() => setHoveredKey((prev) => (prev === step.key ? null : step.key))}
            style={{ opacity: isDimmed ? CHART_HOVER_DIM_OPACITY + 0.08 : 1 }}
            className="block w-full cursor-pointer space-y-1 rounded-lg px-1.5 py-1 text-left transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 hover:bg-muted/45"
          >
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="flex items-center gap-1.5 font-medium text-foreground">
                <span
                  aria-hidden="true"
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: isActive ? resolveChartActiveColor(baseColor) : baseColor }}
                />
                <span>
                  {idx + 1}. {step.label}
                </span>
              </span>
              <span className="font-mono text-[11.5px] tabular-nums text-muted-foreground">
                <strong className="font-semibold text-foreground">{step.count.toLocaleString()}</strong>
                {idx > 0 && (
                  <span className="ml-1.5 rounded bg-muted px-1 py-0.5 text-[10.5px] text-foreground">
                    {stepConv}%
                  </span>
                )}
              </span>
            </div>
            <div className="h-2.5 w-full overflow-hidden rounded-full bg-chart-track">
              <div
                className="h-full rounded-full transition-[width,background-color,opacity] duration-200"
                style={{
                  width: `${Math.max(2, pctOfTop)}%`,
                  backgroundColor: isActive ? resolveChartActiveColor(baseColor) : baseColor,
                }}
              />
            </div>
          </button>
        )
      })}
    </div>
  )
}

export interface ProgressSegment {
  key: string
  label: string
  value: number
  /** Optional pre-formatted display string overriding `formatValue(value)`. */
  formattedValue?: string
  color?: string
}

/**
 * Unified stacked proportional segment bar with bidirectional BoardUI segment <-> legend hover spotlight:
 * - Covers quota breakdown (`ProgressSegments`), latency breakdown (`LatencyTimeline`), and token meters (`SegmentedMeter`)
 * - Optional header row (`title` + `badge` + `totalLabel`) dynamically previews hovered segment value & share %
 * - Supports `legendLayout: 'inline' | 'grid'` and `displayMode: 'percent' | 'value' | 'both'`
 */
export function ProgressSegments({
  segments,
  title,
  totalLabel,
  badge,
  formatValue,
  displayMode = 'percent',
  legendLayout = 'inline',
  barHeight = 'md',
  dataSlot = 'progress-segments',
  className,
}: Readonly<{
  segments: readonly ProgressSegment[]
  title?: ReactNode
  totalLabel?: ReactNode
  badge?: ReactNode
  formatValue?: (v: number) => string
  displayMode?: 'percent' | 'value' | 'both'
  legendLayout?: 'inline' | 'grid'
  barHeight?: 'sm' | 'md'
  dataSlot?: string
  className?: string
}>) {
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const visible = segments.filter((s) => s.value > 0)
  const sum = visible.reduce((acc, s) => acc + Math.max(0, s.value), 0)
  const total = Math.max(sum, 1)

  const activeSeg = hoveredKey ? (visible.find((s) => s.key === hoveredKey) ?? null) : null
  const activeShare =
    activeSeg ? `${((Math.max(0, activeSeg.value) / total) * 100).toFixed(1)}%` : null
  const activeFormatted = activeSeg
    ? (activeSeg.formattedValue ?? (formatValue ? formatValue(activeSeg.value) : activeShare))
    : null

  return (
    <div data-slot={dataSlot} className={`space-y-2 ${className ?? ''}`}>
      {(title != null || totalLabel != null || badge != null) && (
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="truncate font-medium text-foreground">
            {activeSeg ? (
              <>
                {title ? <span className="text-muted-foreground">{title} · </span> : null}
                <span>{activeSeg.label}</span>
              </>
            ) : (
              title
            )}
          </span>
          <div className="flex shrink-0 items-center gap-1.5">
            {badge && !activeSeg && (
              <span className="inline-flex h-4.5 items-center rounded-full bg-brand-accent-bg px-1.5 font-mono text-[10.5px] font-medium tabular-nums text-brand-accent-text">
                {badge}
              </span>
            )}
            <span className="font-mono font-semibold tabular-nums text-foreground">
              {activeSeg
                ? activeFormatted && activeFormatted !== activeShare
                  ? `${activeFormatted} (${activeShare})`
                  : activeShare
                : (totalLabel ?? (formatValue ? formatValue(sum) : null))}
            </span>
          </div>
        </div>
      )}

      <div
        role="meter"
        aria-label={typeof title === 'string' ? title : 'Distribution segments'}
        aria-valuenow={sum}
        aria-valuemin={0}
        aria-valuemax={total}
        className={`flex w-full gap-0.5 overflow-hidden rounded-full bg-chart-track ${
          barHeight === 'sm' ? 'h-2' : 'h-2.5'
        }`}
      >
        {visible.length > 0 ? (
          visible.map((seg, idx) => {
            const pct = (Math.max(0, seg.value) / total) * 100
            const baseColor = seg.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!
            const isActive = hoveredKey === seg.key
            const isDimmed = hoveredKey !== null && !isActive
            return (
              <span
                key={seg.key}
                onMouseEnter={() => setHoveredKey(seg.key)}
                onMouseLeave={() => setHoveredKey(null)}
                style={{
                  width: `${Math.max(1.5, pct)}%`,
                  backgroundColor: isActive ? resolveChartActiveColor(baseColor) : baseColor,
                  opacity: isDimmed ? CHART_HOVER_DIM_OPACITY : 1,
                }}
                className="h-full min-w-[4px] cursor-pointer first:rounded-l-full last:rounded-r-full transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150"
              />
            )
          })
        ) : (
          <span className="size-full rounded-full bg-chart-track" />
        )}
      </div>

      {visible.length > 0 && (
        <div
          className={
            legendLayout === 'grid'
              ? 'grid grid-cols-2 gap-x-3 gap-y-1 pt-0.5 text-[11.5px] leading-4 text-muted-foreground'
              : 'flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px] text-muted-foreground'
          }
        >
          {visible.map((seg, idx) => {
            const pct = `${((Math.max(0, seg.value) / total) * 100).toFixed(1)}%`
            const valText = seg.formattedValue ?? (formatValue ? formatValue(seg.value) : String(seg.value))
            const readout =
              displayMode === 'value'
                ? valText
                : displayMode === 'both'
                  ? `${valText} · ${pct}`
                  : pct
            const baseColor = seg.color ?? CHART_PALETTE_SEQUENCE[idx % CHART_PALETTE_SEQUENCE.length]!
            const isActive = hoveredKey === seg.key
            const isDimmed = hoveredKey !== null && !isActive
            return (
              <button
                key={seg.key}
                type="button"
                aria-pressed={isActive}
                onMouseEnter={() => setHoveredKey(seg.key)}
                onMouseLeave={() => setHoveredKey(null)}
                onFocus={() => setHoveredKey(seg.key)}
                onBlur={() => setHoveredKey(null)}
                onClick={() => setHoveredKey((prev) => (prev === seg.key ? null : seg.key))}
                style={{ opacity: isDimmed ? 0.42 : 1 }}
                className={`cursor-pointer rounded-md px-1.5 py-0.5 text-left transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 ${
                  legendLayout === 'grid'
                    ? 'flex min-w-0 items-center justify-between gap-1.5'
                    : 'inline-flex items-center gap-1.5'
                } ${isActive ? 'bg-muted/80 text-foreground' : 'hover:bg-muted/50'}`}
              >
                <span className="flex min-w-0 items-center gap-1.5">
                  <span
                    className="size-2 shrink-0 rounded-full"
                    style={{ backgroundColor: isActive ? resolveChartActiveColor(baseColor) : baseColor }}
                    aria-hidden="true"
                  />
                  <span className="truncate font-medium text-foreground">{seg.label}</span>
                </span>
                <span className="shrink-0 font-mono tabular-nums text-foreground/85">{readout}</span>
              </button>
            )
          })}
        </div>
      )}
    </div>
  )
}

export interface MilestoneNode {
  key: string
  label: string
  at: string
  status: 'done' | 'active' | 'pending'
}

/** Compact step milestone strip for rollout / deployment stages. */
export function MilestoneTimeline({
  nodes,
  className,
}: Readonly<{
  nodes: readonly MilestoneNode[]
  className?: string
}>) {
  const desktopCols =
    nodes.length === 5
      ? 'sm:grid-cols-5'
      : nodes.length === 3
        ? 'sm:grid-cols-3'
        : nodes.length === 2
          ? 'sm:grid-cols-2'
          : 'sm:grid-cols-4'

  return (
    <ol
      data-slot="milestone-timeline"
      className={`grid grid-cols-1 gap-2 ${desktopCols} ${className ?? ''}`}
    >
      {nodes.map((node) => (
        <li
          key={node.key}
          aria-current={node.status === 'active' ? 'step' : undefined}
          className={`rounded-lg border p-2.5 text-xs transition-colors ${
            node.status === 'active'
              ? 'border-brand-accent/50 bg-brand-accent-bg/50'
              : 'border-border bg-card hover:border-foreground/20'
          }`}
        >
          <div className="flex items-center gap-1.5">
            <span
              className={`size-2 rounded-full ${
                node.status === 'done'
                  ? 'bg-success'
                  : node.status === 'active'
                    ? 'bg-brand-accent'
                    : 'bg-muted-foreground/40'
              }`}
              aria-hidden="true"
            />
            <span className="sr-only">
              {node.status === 'done'
                ? 'Completed: '
                : node.status === 'active'
                  ? 'Current step: '
                  : 'Pending: '}
            </span>
            <span className="font-medium text-foreground">{node.label}</span>
          </div>
          <div className="mt-1 font-mono text-[10.5px] tabular-nums text-muted-foreground">
            {node.at}
          </div>
        </li>
      ))}
    </ol>
  )
}

export interface HeatmapDay {
  date: string
  count: number
  /** Optional display label (e.g. `"Jul 12"`) surfaced in hover readouts and tooltips. */
  label?: string
}

export type HeatmapTone = 'chart-7' | 'chart-1' | 'chart-4' | 'chart-5' | 'brand'

const HEATMAP_OPACITY = [1, 0.28, 0.52, 0.76, 1] as const

const HEATMAP_TONE_VARS: Record<HeatmapTone, { base: string; active: string }> = {
  'chart-7': { base: 'var(--chart-7)', active: 'var(--chart-7-active)' },
  'chart-1': { base: 'var(--chart-1)', active: 'var(--chart-1-active)' },
  'chart-4': { base: 'var(--chart-4)', active: 'var(--chart-4-active)' },
  'chart-5': { base: 'var(--chart-5)', active: 'var(--chart-5-active)' },
  brand: { base: 'var(--brand-accent)', active: 'var(--primary)' },
}

const MONTH_LABELS_ZH = ['1月', '2月', '3月', '4月', '5月', '6月', '7月', '8月', '9月', '10月', '11月', '12月'] as const
const MONTH_LABELS_EN = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'] as const
const WEEKDAY_LABELS_ZH = ['', '一', '', '三', '', '五', ''] as const
const WEEKDAY_LABELS_EN = ['', 'Mon', '', 'Wed', '', 'Fri', ''] as const

function intensityBucket(count: number, max: number): number {
  if (count <= 0) return 0
  if (max <= 0) return 1
  const ratio = count / max
  if (ratio <= 0.25) return 1
  if (ratio <= 0.5) return 2
  if (ratio <= 0.75) return 3
  return 4
}

function parseUtcDate(iso: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso)
  if (!m) return null
  const d = new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])))
  return Number.isNaN(d.getTime()) ? null : d
}

function detectDocumentZh(): boolean {
  if (typeof document === 'undefined') return true
  const lang = document.documentElement.lang?.toLowerCase() ?? ''
  return lang === '' || lang.startsWith('zh')
}

/**
 * Zero-CLS activity calendar heatmap aligned with GitHub & BoardUI `ContributionsCard`:
 * - Real Sunday-first calendar week alignment with month & weekday axis labels
 * - Calibrated semantic chart/brand ramp (`chart-7`, `chart-1`, `chart-4`, `chart-5`, `brand`)
 * - Live hover readout, click-to-select date range + summary bar, skeleton & empty states
 */
export function ActivityHeatmap({
  days,
  rawWeeks,
  monthLabelsOverride,
  title,
  unit,
  tone = 'chart-7',
  color,
  locale,
  size = 'auto',
  showMonthLabels = true,
  showWeekdayLabels = true,
  showSummary = true,
  framed = true,
  dataSlot = 'activity-heatmap',
  loading = false,
  loadingWeeks,
  emptyLabel,
  onSelectRange,
  onClearRange,
  className,
}: Readonly<{
  days: readonly HeatmapDay[]
  /** Optional pre-bucketed week columns (7 slots/week) for non-ISO legacy adapters. */
  rawWeeks?: readonly (readonly (HeatmapDay | null)[])[]
  /** Optional explicit month labels when rendering non-ISO `rawWeeks`. */
  monthLabelsOverride?: readonly string[]
  title?: string
  unit?: string
  tone?: HeatmapTone
  /** Optional semantic color token override (e.g. `var(--chart-7)`), superseding `tone`. */
  color?: string
  locale?: 'zh' | 'en'
  size?: 'auto' | 'sm' | 'md'
  showMonthLabels?: boolean
  showWeekdayLabels?: boolean
  showSummary?: boolean
  /** Render the outer card frame (default `true`; set `false` when nested inside a card shell). */
  framed?: boolean
  /** Optional `data-slot` override for semantic compatibility adapters. */
  dataSlot?: string
  loading?: boolean
  loadingWeeks?: number
  emptyLabel?: string
  onSelectRange?: (startDate: string, endDate: string) => void
  onClearRange?: () => void
  className?: string
}>) {
  const isZh = locale ? locale === 'zh' : detectDocumentZh()
  const resolvedUnit = unit ?? (isZh ? '次' : 'reqs')
  const toneVars = color
    ? { base: color, active: resolveChartActiveColor(color) }
    : HEATMAP_TONE_VARS[tone]

  const [anchorDate, setAnchorDate] = useState<string | null>(null)
  const [selectedRange, setSelectedRange] = useState<[string, string] | null>(null)
  const [hoveredInfo, setHoveredInfo] = useState<{
    day: HeatmapDay
    x: number
    y: number
    containerWidth: number
  } | null>(null)
  const [tooltipVisible, setTooltipVisible] = useState(false)
  const [rovingKey, setRovingKey] = useState<string | null>(null)

  const wrapperRef = useRef<HTMLDivElement>(null)
  const cellRefs = useRef<Map<string, HTMLButtonElement>>(new Map())
  const openTimerRef = useRef<number | undefined>(undefined)
  const leaveTimerRef = useRef<number | undefined>(undefined)
  const lastTooltipActiveAtRef = useRef<number>(0)
  const hasSelectionRef = useRef(false)
  const onClearRangeRef = useRef(onClearRange)

  hasSelectionRef.current = anchorDate !== null || selectedRange !== null
  onClearRangeRef.current = onClearRange

  const clearHoverTimers = useCallback(() => {
    if (openTimerRef.current !== undefined) {
      window.clearTimeout(openTimerRef.current)
      openTimerRef.current = undefined
    }
    if (leaveTimerRef.current !== undefined) {
      window.clearTimeout(leaveTimerRef.current)
      leaveTimerRef.current = undefined
    }
  }, [])

  useEffect(() => {
    return () => clearHoverTimers()
  }, [clearHoverTimers])

  const {
    weeks,
    monthLabels,
    hasAnyMonthLabel,
    orderedDays,
    orderByDate,
    stats,
    firstValidKey,
    totalDaysCount,
    windowSignature,
  } = useMemo(() => {
    const emptyResult = {
      weeks: [] as (HeatmapDay | null)[][],
      monthLabels: [] as (string | null)[],
      hasAnyMonthLabel: false,
      orderedDays: [] as HeatmapDay[],
      orderByDate: new Map<string, number>(),
      stats: { total: 0, activeDays: 0, longestStreak: 0, maxCount: 0, peakDate: '' },
      firstValidKey: null as string | null,
      totalDaysCount: 0,
      windowSignature: 'empty',
    }

    const builtWeeks: (HeatmapDay | null)[][] = []
    let labels: (string | null)[] = []

    if (rawWeeks && rawWeeks.length > 0) {
      for (const col of rawWeeks) {
        const weekCol: (HeatmapDay | null)[] = []
        for (let d = 0; d < 7; d++) {
          weekCol.push(col[d] ?? null)
        }
        builtWeeks.push(weekCol)
      }
      labels = Array.from<null>({ length: builtWeeks.length }).fill(null)
      if (monthLabelsOverride && monthLabelsOverride.length > 0 && builtWeeks.length > 0) {
        const count = monthLabelsOverride.length
        monthLabelsOverride.forEach((mLabel, idx) => {
          const targetCol = Math.min(
            builtWeeks.length - 1,
            Math.floor((idx * builtWeeks.length) / count),
          )
          if (!labels[targetCol]) labels[targetCol] = mLabel
        })
      }
    } else if (days.length === 0) {
      return emptyResult
    } else {
      const parsedIso = days
        .map((day) => ({ day, utc: parseUtcDate(day.date) }))
        .filter((entry): entry is { day: HeatmapDay; utc: Date } => entry.utc !== null)

      const allValidIso = parsedIso.length === days.length
      const padded: (HeatmapDay | null)[] = []

      if (allValidIso) {
        const byMs = new Map<number, HeatmapDay>()
        for (const entry of parsedIso) {
          byMs.set(entry.utc.getTime(), entry.day)
        }
        const sortedMs = [...byMs.keys()].sort((a, b) => a - b)
        const firstMs = sortedMs[0]!
        const lastMs = sortedMs[sortedMs.length - 1]!
        const span = Math.round((lastMs - firstMs) / 86_400_000)
        const leadingPad = new Date(firstMs).getUTCDay()
        for (let i = 0; i < leadingPad; i++) padded.push(null)

        if (span >= 0 && span <= 3700) {
          for (let offset = 0; offset <= span; offset++) {
            const ms = firstMs + offset * 86_400_000
            padded.push(byMs.get(ms) ?? null)
          }
        } else {
          for (const ms of sortedMs) {
            padded.push(byMs.get(ms) ?? null)
          }
        }
      } else {
        for (const d of days) padded.push(d)
      }

      const trailingPad = (7 - (padded.length % 7)) % 7
      for (let i = 0; i < trailingPad; i++) padded.push(null)

      for (let i = 0; i < padded.length; i += 7) {
        builtWeeks.push(padded.slice(i, i + 7))
      }

      const months = isZh ? MONTH_LABELS_ZH : MONTH_LABELS_EN
      labels = Array.from<null>({ length: builtWeeks.length }).fill(null)
      if (allValidIso) {
        let lastMonthKey = ''
        let lastLabelCol = -4
        builtWeeks.forEach((col, wIdx) => {
          const sample = col.find((c): c is HeatmapDay => c !== null)
          if (!sample) return
          const parsed = parseUtcDate(sample.date)
          if (!parsed) return
          const mKey = `${parsed.getUTCFullYear()}-${parsed.getUTCMonth()}`
          if (mKey !== lastMonthKey) {
            lastMonthKey = mKey
            const hasRightRoom = wIdx < builtWeeks.length - 2 || builtWeeks.length <= 4
            if (wIdx - lastLabelCol >= 3 && hasRightRoom) {
              labels[wIdx] = months[parsed.getUTCMonth()] ?? null
              lastLabelCol = wIdx
            }
          }
        })
      }
    }

    const ordered: HeatmapDay[] = []
    const orderMap = new Map<string, number>()
    let total = 0
    let activeDays = 0
    let longestStreak = 0
    let currentStreak = 0
    let maxCount = 0
    let peakDate = ''
    let firstKey: string | null = null

    for (let w = 0; w < builtWeeks.length; w++) {
      const col = builtWeeks[w]!
      for (let row = 0; row < 7; row++) {
        const d = col[row]
        if (!d) {
          // Sparse calendar gaps or empty week slots break consecutive streaks
          if (ordered.length > 0) currentStreak = 0
          continue
        }
        if (!firstKey) firstKey = `${w}-${row}`
        orderMap.set(d.date, ordered.length)
        ordered.push(d)
        total += d.count
        if (d.count > 0) {
          activeDays += 1
          currentStreak += 1
          if (currentStreak > longestStreak) longestStreak = currentStreak
        } else {
          currentStreak = 0
        }
        if (d.count > maxCount) {
          maxCount = d.count
          peakDate = d.label ?? d.date
        }
      }
    }

    if (ordered.length === 0) return emptyResult

    const firstDateKey = ordered[0]!.date
    const lastDateKey = ordered[ordered.length - 1]!.date
    const sig = rawWeeks
      ? `raw:${firstDateKey}|${lastDateKey}|${builtWeeks.length}`
      : `iso:${firstDateKey}|${lastDateKey}`

    return {
      weeks: builtWeeks,
      monthLabels: labels,
      hasAnyMonthLabel: labels.some((l) => l !== null),
      orderedDays: ordered,
      orderByDate: orderMap,
      stats: { total, activeDays, longestStreak, maxCount, peakDate },
      firstValidKey: firstKey,
      totalDaysCount: ordered.length,
      windowSignature: sig,
    }
  }, [days, rawWeeks, monthLabelsOverride, isZh])

  const prevWindowSigRef = useRef<string>(windowSignature)

  useEffect(() => {
    if (prevWindowSigRef.current === windowSignature) return
    prevWindowSigRef.current = windowSignature
    const hadSelection = hasSelectionRef.current
    clearHoverTimers()
    setAnchorDate(null)
    setSelectedRange(null)
    setHoveredInfo(null)
    setTooltipVisible(false)
    setRovingKey(firstValidKey)
    if (hadSelection) {
      onClearRangeRef.current?.()
    }
  }, [windowSignature, firstValidKey, clearHoverTimers])

  const rangeBounds = useMemo(() => {
    if (!selectedRange) return null
    const startIdx = orderByDate.get(selectedRange[0])
    const endIdx = orderByDate.get(selectedRange[1])
    if (startIdx === undefined || endIdx === undefined) return null
    return startIdx <= endIdx ? [startIdx, endIdx] as const : [endIdx, startIdx] as const
  }, [selectedRange, orderByDate])

  const rangeSummary = useMemo(() => {
    if (!rangeBounds) return null
    const [startIdx, endIdx] = rangeBounds
    let count = 0
    let sum = 0
    let active = 0
    for (let i = startIdx; i <= endIdx; i++) {
      const d = orderedDays[i]
      if (!d) continue
      count += 1
      sum += d.count
      if (d.count > 0) active += 1
    }
    return {
      daysCount: count,
      sum,
      active,
      avg: count > 0 ? Math.round(sum / count) : 0,
    }
  }, [orderedDays, rangeBounds])

  const effectiveWeeksCount = loading
    ? (loadingWeeks ?? (totalDaysCount > 0 ? Math.min(53, Math.max(12, Math.ceil(totalDaysCount / 7))) : 26))
    : weeks.length
  const compact = size === 'sm' || (size === 'auto' && effectiveWeeksCount > 26)
  const minCellPx = compact ? 11 : 14
  const maxCellPx = compact ? 16 : 18
  const gapPx = compact ? 3 : 4
  const cellRadiusClass = compact ? 'rounded-[3px]' : 'rounded-[4px]'
  const gapClass = compact ? 'gap-[3px]' : 'gap-1'
  const weekdayTrackPx = showWeekdayLabels ? 30 : 0
  const gridMaxWidth =
    effectiveWeeksCount * maxCellPx + Math.max(0, effectiveWeeksCount - 1) * gapPx
  const gridMinWidth =
    effectiveWeeksCount * minCellPx + Math.max(0, effectiveWeeksCount - 1) * gapPx
  const weekdayLabels = isZh ? WEEKDAY_LABELS_ZH : WEEKDAY_LABELS_EN

  function moveFocus(startW: number, startD: number, dw: number, dd: number) {
    if (weeks.length === 0) return
    let w = startW + dw
    let d = startD + dd
    while (w >= 0 && w < weeks.length && d >= 0 && d < 7) {
      if (weeks[w]?.[d]) {
        const key = `${w}-${d}`
        setRovingKey(key)
        cellRefs.current.get(key)?.focus()
        return
      }
      w += dw
      d += dd
    }
  }

  function focusEdge(row: number, fromEnd: boolean) {
    if (weeks.length === 0) return
    const step = fromEnd ? -1 : 1
    for (let w = fromEnd ? weeks.length - 1 : 0; w >= 0 && w < weeks.length; w += step) {
      if (weeks[w]?.[row]) {
        const key = `${w}-${row}`
        setRovingKey(key)
        cellRefs.current.get(key)?.focus()
        return
      }
    }
  }

  function handleDayClick(date: string) {
    if (!anchorDate) {
      setAnchorDate(date)
      setSelectedRange([date, date])
      onSelectRange?.(date, date)
      return
    }
    const anchorIdx = orderByDate.get(anchorDate)
    const targetIdx = orderByDate.get(date)
    const isForward =
      anchorIdx !== undefined && targetIdx !== undefined
        ? anchorIdx <= targetIdx
        : anchorDate <= date
    const [start, end] = isForward ? [anchorDate, date] : [date, anchorDate]
    setAnchorDate(null)
    setSelectedRange([start, end])
    onSelectRange?.(start, end)
  }

  function handleClearSelection() {
    setAnchorDate(null)
    setSelectedRange(null)
    onClearRange?.()
  }

  const showCellHover = useCallback(
    (day: HeatmapDay, target: HTMLButtonElement, immediate = false) => {
      if (leaveTimerRef.current !== undefined) {
        window.clearTimeout(leaveTimerRef.current)
        leaveTimerRef.current = undefined
      }
      const wrapper = wrapperRef.current
      if (wrapper) {
        const wr = wrapper.getBoundingClientRect()
        const cr = target.getBoundingClientRect()
        setHoveredInfo({
          day,
          x: cr.left - wr.left + cr.width / 2,
          y: cr.top - wr.top,
          containerWidth: wr.width,
        })
      } else {
        setHoveredInfo({ day, x: 0, y: 0, containerWidth: 0 })
      }

      const withinSkipDelay = Date.now() - lastTooltipActiveAtRef.current <= 120
      if (immediate || tooltipVisible || withinSkipDelay) {
        if (openTimerRef.current !== undefined) {
          window.clearTimeout(openTimerRef.current)
          openTimerRef.current = undefined
        }
        setTooltipVisible(true)
        lastTooltipActiveAtRef.current = Date.now()
        return
      }

      if (openTimerRef.current !== undefined) {
        window.clearTimeout(openTimerRef.current)
      }
      openTimerRef.current = window.setTimeout(() => {
        openTimerRef.current = undefined
        setTooltipVisible(true)
        lastTooltipActiveAtRef.current = Date.now()
      }, 450)
    },
    [tooltipVisible],
  )

  const scheduleCellLeave = useCallback(() => {
    if (openTimerRef.current !== undefined) {
      window.clearTimeout(openTimerRef.current)
      openTimerRef.current = undefined
    }
    if (leaveTimerRef.current !== undefined) {
      window.clearTimeout(leaveTimerRef.current)
    }
    leaveTimerRef.current = window.setTimeout(() => {
      leaveTimerRef.current = undefined
      if (tooltipVisible) lastTooltipActiveAtRef.current = Date.now()
      setHoveredInfo(null)
      setTooltipVisible(false)
    }, 60)
  }, [tooltipVisible])

  const clearHoverImmediately = useCallback(() => {
    clearHoverTimers()
    if (tooltipVisible) lastTooltipActiveAtRef.current = Date.now()
    setHoveredInfo(null)
    setTooltipVisible(false)
  }, [clearHoverTimers, tooltipVisible])

  const hoveredDay = hoveredInfo?.day ?? null
  const maxCount = Math.max(stats.maxCount, 1)
  const activeRovingKey = rovingKey ?? firstValidKey

  const headerPrimaryText = loading
    ? title ?? (isZh ? '加载活跃热力图…' : 'Loading activity heatmap…')
    : hoveredDay
      ? `${hoveredDay.label ?? hoveredDay.date} · ${hoveredDay.count.toLocaleString()} ${resolvedUnit}`
      : anchorDate
        ? isZh
          ? `起点 ${anchorDate} · 再点一天完成框选（Esc 取消）`
          : `Start ${anchorDate} · click another day (Esc to cancel)`
        : selectedRange && rangeSummary
          ? isZh
            ? `${selectedRange[0]} ~ ${selectedRange[1]} · ${rangeSummary.daysCount} 天合计 ${rangeSummary.sum.toLocaleString()} ${resolvedUnit}`
            : `${selectedRange[0]} – ${selectedRange[1]} · ${rangeSummary.sum.toLocaleString()} ${resolvedUnit} (${rangeSummary.daysCount}d)`
          : title ?? (isZh ? `${totalDaysCount} 天活跃热力图` : `${totalDaysCount}-Day Activity Heatmap`)

  const liveAnnouncement = selectedRange && rangeSummary
    ? isZh
      ? `已框选 ${selectedRange[0]} 至 ${selectedRange[1]}，共 ${rangeSummary.daysCount} 天，合计 ${rangeSummary.sum.toLocaleString()} ${resolvedUnit}`
      : `Selected ${selectedRange[0]} to ${selectedRange[1]}, ${rangeSummary.daysCount} days, total ${rangeSummary.sum.toLocaleString()} ${resolvedUnit}`
    : ''

  const tooltipLeftPx =
    hoveredInfo && hoveredInfo.containerWidth > 0
      ? Math.min(
          Math.max(hoveredInfo.x, 76),
          Math.max(76, hoveredInfo.containerWidth - 76),
        )
      : 0

  return (
    <div
      ref={wrapperRef}
      data-slot={dataSlot}
      className={`relative ${
        framed
          ? 'rounded-[var(--r-card,12px)] border border-border bg-card p-4 transition-colors hover:border-foreground/20'
          : ''
      } ${className ?? ''}`.trim()}
    >
      <span role="status" aria-live="polite" className="sr-only">
        {liveAnnouncement}
      </span>

      <div className="mb-3 flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <span className="truncate font-mono font-semibold tabular-nums text-foreground">
            {headerPrimaryText}
          </span>
          {selectedRange && !loading && (
            <button
              type="button"
              onClick={handleClearSelection}
              className="inline-flex min-h-6 cursor-pointer items-center gap-1 rounded-md border border-border bg-muted/60 px-2 py-0.5 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              <RiCloseLine aria-hidden="true" className="size-3" />
              {isZh ? '清除选区' : 'Clear'}
            </button>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-1.5 text-[10.5px] text-muted-foreground">
          <span>{isZh ? '少' : 'Less'}</span>
          <span aria-hidden="true" className="size-2.5 rounded-[3px] bg-chart-track" />
          {[0.28, 0.52, 0.76, 1].map((op) => (
            <span
              key={op}
              aria-hidden="true"
              className="size-2.5 rounded-[3px]"
              style={{ backgroundColor: toneVars.base, opacity: op }}
            />
          ))}
          <span>{isZh ? '多' : 'More'}</span>
        </div>
      </div>

      {!loading && totalDaysCount === 0 ? (
        <div
          role="status"
          className="flex flex-col items-center justify-center gap-2 rounded-lg border border-dashed border-border bg-muted/35 px-4 py-8 text-center"
        >
          <RiCalendarLine aria-hidden="true" className="size-5 text-muted-foreground/70" />
          <p className="text-xs font-medium text-muted-foreground">
            {emptyLabel ?? (isZh ? '当前时间窗口暂无活跃记录' : 'No activity recorded in this window')}
          </p>
        </div>
      ) : (
        <div
          className="overflow-x-auto overscroll-x-contain pb-1"
          onScroll={clearHoverImmediately}
        >
          <div
            className="flex w-full flex-col"
            style={{
              minWidth: `${gridMinWidth + weekdayTrackPx}px`,
              maxWidth: `${gridMaxWidth + weekdayTrackPx}px`,
            }}
          >
            {showMonthLabels && (loading || hasAnyMonthLabel) && (
              <div
                aria-hidden="true"
                className={`mb-1.5 grid ${gapClass} ${showWeekdayLabels ? 'pl-[30px]' : ''}`}
                style={{
                  gridTemplateColumns: `repeat(${effectiveWeeksCount}, minmax(${minCellPx}px, 1fr))`,
                }}
              >
                {(loading ? Array.from({ length: effectiveWeeksCount }) : weeks).map((_, wIdx) => {
                  const label = !loading ? monthLabels[wIdx] : null
                  return (
                    <div key={wIdx} className="relative h-3.5 min-w-0">
                      {label && (
                        <span className="absolute top-0 left-0 whitespace-nowrap font-mono text-[10px] leading-none text-muted-foreground">
                          {label}
                        </span>
                      )}
                    </div>
                  )
                })}
              </div>
            )}

            <div className="flex items-stretch">
              {showWeekdayLabels && (
                <div
                  aria-hidden="true"
                  className={`mr-1.5 grid w-6 shrink-0 grid-rows-7 ${gapClass}`}
                >
                  {weekdayLabels.map((label, idx) => (
                    <span
                      key={idx}
                      className="flex items-center justify-end pr-0.5 font-mono text-[9.5px] leading-none text-muted-foreground"
                    >
                      {label}
                    </span>
                  ))}
                </div>
              )}

              <div
                role={loading ? 'status' : 'grid'}
                aria-busy={loading || undefined}
                aria-multiselectable={loading ? undefined : true}
                aria-label={
                  loading
                    ? isZh
                      ? '活跃热力图加载中'
                      : 'Loading activity heatmap'
                    : title ?? (isZh ? `${totalDaysCount} 天活跃热力图` : `${totalDaysCount} day activity heatmap`)
                }
                onMouseLeave={clearHoverImmediately}
                className={`grid flex-1 ${gapClass}`}
                style={{
                  gridTemplateColumns: `repeat(${effectiveWeeksCount}, minmax(${minCellPx}px, 1fr))`,
                }}
              >
                {(loading ? Array.from({ length: effectiveWeeksCount }) : weeks).map((week, wIdx) => (
                  <div
                    key={wIdx}
                    role={loading ? undefined : 'row'}
                    className={`grid grid-rows-7 ${gapClass}`}
                  >
                    {(loading ? Array.from({ length: 7 }) : (week as (HeatmapDay | null)[])).map((day, dIdx) => {
                      if (loading) {
                        return (
                          <span
                            key={dIdx}
                            aria-hidden="true"
                            className={`larry-shimmer aspect-square w-full ${cellRadiusClass}`}
                          />
                        )
                      }
                      const d = day as HeatmapDay | null
                      if (!d) {
                        return (
                          <span
                            key={`pad-${wIdx}-${dIdx}`}
                            aria-hidden="true"
                            className={`pointer-events-none aspect-square w-full opacity-0 ${cellRadiusClass}`}
                          />
                        )
                      }
                      const bucket = intensityBucket(d.count, maxCount)
                      const isHovered = hoveredDay?.date === d.date
                      const dayIdx = orderByDate.get(d.date)
                      const inRange =
                        rangeBounds !== null &&
                        dayIdx !== undefined &&
                        dayIdx >= rangeBounds[0] &&
                        dayIdx <= rangeBounds[1]
                      const baseOpacity = bucket === 0 ? 1 : HEATMAP_OPACITY[bucket]!
                      const cellKey = `${wIdx}-${dIdx}`
                      const isRoving = activeRovingKey === cellKey
                      return (
                        <button
                          key={`${cellKey}-${d.date}`}
                          ref={(el) => {
                            if (el) cellRefs.current.set(cellKey, el)
                            else cellRefs.current.delete(cellKey)
                          }}
                          type="button"
                          role="gridcell"
                          tabIndex={isRoving ? 0 : -1}
                          aria-label={`${d.label ?? d.date}: ${d.count.toLocaleString()} ${resolvedUnit}`}
                          aria-selected={inRange}
                          onMouseEnter={(e) => showCellHover(d, e.currentTarget, false)}
                          onMouseLeave={scheduleCellLeave}
                          onFocus={(e) => {
                            setRovingKey(cellKey)
                            showCellHover(d, e.currentTarget, true)
                          }}
                          onBlur={scheduleCellLeave}
                          onClick={() => {
                            setRovingKey(cellKey)
                            handleDayClick(d.date)
                          }}
                          onKeyDown={(e) => {
                            if (e.key === 'ArrowRight') {
                              e.preventDefault()
                              moveFocus(wIdx, dIdx, 1, 0)
                            } else if (e.key === 'ArrowLeft') {
                              e.preventDefault()
                              moveFocus(wIdx, dIdx, -1, 0)
                            } else if (e.key === 'ArrowDown') {
                              e.preventDefault()
                              moveFocus(wIdx, dIdx, 0, 1)
                            } else if (e.key === 'ArrowUp') {
                              e.preventDefault()
                              moveFocus(wIdx, dIdx, 0, -1)
                            } else if (e.key === 'Home') {
                              e.preventDefault()
                              focusEdge(dIdx, false)
                            } else if (e.key === 'End') {
                              e.preventDefault()
                              focusEdge(dIdx, true)
                            } else if (
                              e.key === 'Escape' &&
                              (anchorDate !== null || selectedRange !== null)
                            ) {
                              e.preventDefault()
                              handleClearSelection()
                            }
                          }}
                          style={{
                            backgroundColor:
                              bucket === 0
                                ? 'var(--chart-track)'
                                : isHovered
                                  ? toneVars.active
                                  : toneVars.base,
                            opacity: hoveredDay && !isHovered ? baseOpacity * 0.72 : baseOpacity,
                          }}
                          className={`aspect-square w-full cursor-pointer border border-transparent ${cellRadiusClass} transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 delay-0 motion-reduce:scale-100 ${
                            isHovered
                              ? 'scale-115 ring-2 ring-foreground/55 ring-offset-1 ring-offset-card'
                              : inRange
                                ? 'ring-[1.5px] ring-foreground ring-offset-1 ring-offset-card hover:scale-115 hover:delay-[90ms] focus-visible:delay-0'
                                : 'hover:scale-115 hover:delay-[90ms] focus-visible:delay-0'
                          }`}
                        />
                      )
                    })}
                  </div>
                ))}
              </div>
            </div>
          </div>
        </div>
      )}

      {tooltipVisible && hoveredInfo && (
        <div
          role="tooltip"
          style={{
            left: `${tooltipLeftPx}px`,
            top: `${Math.max(8, hoveredInfo.y - 6)}px`,
          }}
          className="larry-chart-tooltip pointer-events-none absolute z-50 max-w-[220px] -translate-x-1/2 -translate-y-full rounded-lg border border-border/85 bg-popover/94 px-2.5 py-1.5 font-mono text-[11px] tabular-nums whitespace-nowrap text-popover-foreground shadow-lg backdrop-blur-md break-words [overflow-wrap:anywhere]"
        >
          <span className="text-muted-foreground">
            {hoveredInfo.day.label ?? hoveredInfo.day.date}
          </span>
          <span className="mx-1.5 text-border">·</span>
          <span className="font-semibold text-foreground">
            {hoveredInfo.day.count.toLocaleString()} {resolvedUnit}
          </span>
        </div>
      )}

      {showSummary && !loading && totalDaysCount > 0 && (
        <div className="mt-3 flex flex-wrap items-center justify-between gap-x-4 gap-y-1.5 border-t border-border/60 pt-2.5 text-[11px] text-muted-foreground">
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
            <span>
              {isZh ? '总计 ' : 'Total '}
              <strong className="font-mono font-semibold tabular-nums text-foreground">
                {stats.total.toLocaleString()}
              </strong>{' '}
              {resolvedUnit}
            </span>
            <span>
              {isZh ? '活跃 ' : 'Active '}
              <strong className="font-mono font-semibold tabular-nums text-foreground">
                {stats.activeDays}/{totalDaysCount}
              </strong>
              {isZh ? ' 天' : 'd'}
            </span>
            <span>
              {isZh ? '最长连续 ' : 'Streak '}
              <strong className="font-mono font-semibold tabular-nums text-foreground">
                {stats.longestStreak}
              </strong>
              {isZh ? ' 天' : 'd'}
            </span>
            {stats.maxCount > 0 && (
              <span>
                {isZh ? '峰值 ' : 'Peak '}
                <strong className="font-mono font-semibold tabular-nums text-foreground">
                  {stats.maxCount.toLocaleString()}
                </strong>
                <span className="ml-1 font-mono text-[10.5px] tabular-nums opacity-75">
                  ({stats.peakDate})
                </span>
              </span>
            )}
          </div>
          <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground/80">
            {selectedRange && rangeSummary
              ? isZh
                ? `选区日均 ${rangeSummary.avg.toLocaleString()} ${resolvedUnit}`
                : `Range avg ${rangeSummary.avg.toLocaleString()} ${resolvedUnit}/d`
              : isZh
                ? '点击任意两天框选区间'
                : 'Click two dates to select range'}
          </span>
        </div>
      )}
    </div>
  )
}
