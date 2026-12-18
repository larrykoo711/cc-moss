// @larry-ui-source: components/console/donut-treemap-charts.tsx
import { useMemo, useState } from 'react'
import {
  Cell,
  Pie,
  PieChart,
  ResponsiveContainer,
  Tooltip,
  Treemap,
} from 'recharts'
import {
  CHART_HOVER_DIM_OPACITY,
  CHART_NEUTRAL_TOKEN,
  CHART_OUTLINE_RESET_CLASS,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  ChartTooltipCard,
  resolveChartActiveColor,
} from './data-display-primitives'
import { StateFallback } from './display-feedback-kit'
import { fmtCompactCount } from './format-smart-units'

function DonutTooltipContent({
  active,
  payload,
  total,
  formatValue,
}: Readonly<{
  active?: boolean
  payload?: readonly { payload?: { key: string; label: string; value: number; fill: string } }[]
  total: number
  formatValue: (v: number) => string
}>) {
  if (!active || !payload?.length) return null
  const raw = payload[0]?.payload
  if (!raw) return null
  const pct = total > 0 ? `${((raw.value / total) * 100).toFixed(1)}%` : undefined
  return (
    <ChartTooltipCard
      rows={[
        {
          key: raw.key,
          label: raw.label,
          value: formatValue(raw.value),
          color: raw.fill,
          meta: pct,
        },
      ]}
    />
  )
}

function TreemapTooltipContent({
  active,
  payload,
  total,
  formatValue,
}: Readonly<{
  active?: boolean
  payload?: readonly { payload?: { name?: string; size?: number; fill?: string } }[]
  total: number
  formatValue: (v: number) => string
}>) {
  if (!active || !payload?.length) return null
  const node = payload[0]?.payload
  if (!node?.name || typeof node.size !== 'number') return null
  const pct = total > 0 ? `${((node.size / total) * 100).toFixed(1)}%` : undefined
  return (
    <ChartTooltipCard
      rows={[
        {
          label: node.name,
          value: formatValue(node.size),
          color: node.fill ?? CHART_COLOR_SEQUENCE[0],
          meta: pct,
        },
      ]}
    />
  )
}

export const CHART_COLOR_SEQUENCE = CHART_PALETTE_SEQUENCE

export interface ShareSlice {
  key: string
  label: string
  value: number
  color?: string
}

/**
 * Recharts v3 DonutChart with BoardUI bidirectional hover isolation:
 * - Automatic top-N folding into neutral-tinted "Other" (`--chart-neutral`) when > maxSlices
 * - Hovering or clicking any arc OR legend row spotlights the active slice, dims siblings,
 *   and dynamically updates the center readout to the focused slice's value & share %
 *   without a redundant floating tooltip covering the ring or legend
 */
export function DonutChart({
  data,
  maxSlices = 6,
  otherLabel = '其他',
  centerLabel = '总计',
  centerValue,
  centerSub,
  showTooltip = false,
  formatValue = (v: number) => fmtCompactCount(v),
  height = 220,
  className,
}: Readonly<{
  data: readonly ShareSlice[]
  maxSlices?: number
  otherLabel?: string
  centerLabel?: string
  /** Optional custom resting center readout value (e.g. capacity ring `'76.1 GB'`). */
  centerValue?: string
  /** Optional custom resting center subtitle (e.g. `'of 100 GB'`). */
  centerSub?: string
  /** Opt-in floating Recharts tooltip (disabled by default to prevent triple overlap with center readout & legend). */
  showTooltip?: boolean
  formatValue?: (v: number) => string
  height?: number
  className?: string
}>) {
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const [pinnedKey, setPinnedKey] = useState<string | null>(null)

  const { slices, total } = useMemo(() => {
    const safeMaxSlices = Math.max(1, Math.floor(maxSlices))
    const sorted = data.filter((d) => d.value > 0).sort((a, b) => b.value - a.value)
    const sum = sorted.reduce((acc, d) => acc + d.value, 0)
    let normalized = sorted
    if (sorted.length > safeMaxSlices) {
      const head = sorted.slice(0, safeMaxSlices - 1)
      const tailSum = sorted.slice(safeMaxSlices - 1).reduce((acc, d) => acc + d.value, 0)
      normalized = [
        ...head,
        { key: '__other__', label: otherLabel, value: tailSum, color: CHART_NEUTRAL_TOKEN },
      ]
    }
    return {
      total: sum,
      slices: normalized.map((s, idx) => ({
        ...s,
        fill: s.color ?? CHART_COLOR_SEQUENCE[idx % CHART_COLOR_SEQUENCE.length]!,
      })),
    }
  }, [data, maxSlices, otherLabel])

  if (slices.length === 0) {
    return <ChartPlaceholder state="empty" height={height} className={className} />
  }

  const candidateKey = hoveredKey ?? pinnedKey
  const activeSlice = candidateKey ? (slices.find((s) => s.key === candidateKey) ?? null) : null
  const effectiveActiveKey = activeSlice?.key ?? null
  const activePct =
    activeSlice && total > 0 ? ((activeSlice.value / total) * 100).toFixed(1) : null

  return (
    <div
      data-slot="donut-chart"
      className={`@container rounded-[var(--r-card,12px)] border border-border bg-card p-4 transition-colors hover:border-foreground/20 ${className ?? ''}`}
    >
      <div
        data-slot="donut-chart-layout"
        className="grid grid-cols-1 items-center gap-4 @[360px]:grid-cols-[minmax(0,148px)_1fr] @[480px]:grid-cols-[minmax(0,200px)_1fr]"
      >
        <div
          className={`relative mx-auto w-full max-w-[200px] @[360px]:max-w-[148px] @[480px]:max-w-[200px] ${CHART_OUTLINE_RESET_CLASS}`}
          style={{ height }}
        >
          <ResponsiveContainer width="100%" height="100%">
            <PieChart>
              <Pie
                data={slices}
                dataKey="value"
                nameKey="label"
                innerRadius="62%"
                outerRadius="88%"
                paddingAngle={1.8}
                stroke="var(--card)"
                strokeWidth={2}
                isAnimationActive={false}
                onMouseEnter={(_data, idx) => {
                  const hit = slices[idx]
                  if (hit) setHoveredKey(hit.key)
                }}
                onMouseLeave={() => setHoveredKey(null)}
                onClick={(_data, idx) => {
                  const hit = slices[idx]
                  if (hit) setPinnedKey((prev) => (prev === hit.key ? null : hit.key))
                }}
              >
                {slices.map((entry) => {
                  const isActive = effectiveActiveKey === entry.key
                  const isDimmed = effectiveActiveKey !== null && !isActive
                  return (
                    <Cell
                      key={entry.key}
                      fill={isActive ? resolveChartActiveColor(entry.fill) : entry.fill}
                      fillOpacity={isDimmed ? CHART_HOVER_DIM_OPACITY : 1}
                      style={{
                        cursor: 'pointer',
                        transition:
                          'fill 150ms var(--ease-spring-soft), fill-opacity 150ms var(--ease-spring-soft)',
                      }}
                    />
                  )
                })}
              </Pie>
              {showTooltip ? (
                <Tooltip
                  {...CHART_TOOLTIP_MOTION}
                  content={<DonutTooltipContent total={total} formatValue={formatValue} />}
                />
              ) : null}
            </PieChart>
          </ResponsiveContainer>
          <div
            data-slot="donut-chart-center"
            className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center px-6 text-center"
          >
            <span className="max-w-full truncate text-[11px] text-muted-foreground">
              {activeSlice ? activeSlice.label : centerLabel}
            </span>
            <span className="max-w-full truncate font-mono text-base font-semibold tabular-nums text-foreground">
              {activeSlice ? formatValue(activeSlice.value) : (centerValue ?? formatValue(total))}
            </span>
            {activePct ? (
              <span className="max-w-full truncate font-mono text-[10.5px] font-medium tabular-nums text-muted-foreground">
                {activePct}%
              </span>
            ) : centerSub ? (
              <span className="max-w-full truncate font-mono text-[10.5px] font-medium tabular-nums text-muted-foreground">
                {centerSub}
              </span>
            ) : null}
          </div>
        </div>

        <ul className="min-w-0 space-y-1">
          {slices.map((item) => {
            const pct = total > 0 ? ((item.value / total) * 100).toFixed(1) : '0.0'
            const isPinned = pinnedKey === item.key
            const isActive = effectiveActiveKey === item.key
            const isDimmed = effectiveActiveKey !== null && !isActive
            return (
              <li key={item.key}>
                <button
                  type="button"
                  aria-pressed={isPinned}
                  data-pinned={isPinned ? 'true' : 'false'}
                  onMouseEnter={() => setHoveredKey(item.key)}
                  onMouseLeave={() => setHoveredKey(null)}
                  onFocus={() => setHoveredKey(item.key)}
                  onBlur={() => setHoveredKey(null)}
                  onClick={() => setPinnedKey((prev) => (prev === item.key ? null : item.key))}
                  style={{ opacity: isDimmed ? 0.64 : 1 }}
                  className={`flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg px-2 py-1 text-left text-xs transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 disabled:cursor-not-allowed max-md:min-h-11 ${
                    isActive ? 'bg-muted/75' : 'hover:bg-muted/50'
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <span
                      className={`size-2.5 shrink-0 rounded-full transition-transform duration-150 motion-reduce:scale-100 ${
                        isActive ? 'scale-115' : ''
                      }`}
                      style={{
                        backgroundColor: isActive ? resolveChartActiveColor(item.fill) : item.fill,
                      }}
                      aria-hidden="true"
                    />
                    <span className="truncate font-medium text-foreground">{item.label}</span>
                  </span>
                  <span className="shrink-0 font-mono text-[11.5px] tabular-nums text-muted-foreground">
                    <strong className={isActive ? 'font-semibold text-foreground' : 'font-normal text-foreground/85'}>
                      {formatValue(item.value)}
                    </strong>{' '}
                    · {pct}%
                  </span>
                </button>
              </li>
            )
          })}
        </ul>
      </div>
    </div>
  )
}

interface TreemapTileProps {
  x?: number
  y?: number
  width?: number
  height?: number
  name?: string
  value?: number
  index?: number
  hoveredName: string | null
  onHoverName: (name: string | null) => void
  formatValue: (v: number) => string
}

function CustomTreemapTile({
  x = 0,
  y = 0,
  width = 0,
  height = 0,
  name,
  value = 0,
  index = 0,
  hoveredName,
  onHoverName,
  formatValue,
}: Readonly<TreemapTileProps>) {
  const baseFill = CHART_COLOR_SEQUENCE[index % CHART_COLOR_SEQUENCE.length]!
  const isActive = hoveredName !== null && name === hoveredName
  const isDimmed = hoveredName !== null && !isActive
  const fill = isActive ? resolveChartActiveColor(baseFill) : baseFill
  const showLabel = width > 64 && height > 34
  const showValue = showLabel && height > 48
  const formattedVal = formatValue(value)
  const pillW = Math.min(
    Math.max(48, width - 12),
    Math.max(60, Math.max((name?.length ?? 0) * 6.8, formattedVal.length * 6.4) + 16),
  )
  const pillH = showValue ? 36 : 20
  return (
    <g
      tabIndex={0}
      role="button"
      aria-label={name ? `${name}: ${formattedVal}` : undefined}
      aria-pressed={isActive}
      onMouseEnter={() => name && onHoverName(name)}
      onMouseLeave={() => onHoverName(null)}
      onFocus={() => name && onHoverName(name)}
      onBlur={() => onHoverName(null)}
      onClick={() => name && onHoverName(isActive ? null : name)}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault()
          if (name) onHoverName(isActive ? null : name)
        }
      }}
      className="cursor-pointer"
      style={{ cursor: 'pointer' }}
    >
      <rect
        x={x + 1.5}
        y={y + 1.5}
        width={Math.max(0, width - 3)}
        height={Math.max(0, height - 3)}
        rx={7}
        fill={fill}
        fillOpacity={isDimmed ? 0.34 : isActive ? 1 : 0.88}
        stroke={isActive ? 'var(--foreground)' : 'var(--card)'}
        strokeOpacity={isActive ? 0.35 : 1}
        strokeWidth={isActive ? 1.5 : 2}
        style={{
          transition:
            'fill 150ms var(--ease-spring-soft), fill-opacity 150ms var(--ease-spring-soft)',
        }}
      />
      {showLabel && (
        <>
          <rect
            x={x + 6}
            y={y + 6}
            width={pillW}
            height={pillH}
            rx={4}
            fill="oklch(0 0 0 / 0.45)"
            fillOpacity={isDimmed ? 0.65 : 1}
            pointerEvents="none"
          />
          <text
            x={x + 12}
            y={y + 20}
            fill="white"
            fillOpacity={isDimmed ? 0.72 : 1}
            fontSize={11}
            fontWeight={600}
            pointerEvents="none"
          >
            {name}
          </text>
          {showValue && (
            <text
              x={x + 12}
              y={y + 36}
              fill="white"
              fillOpacity={isDimmed ? 0.6 : 0.92}
              fontSize={10.5}
              fontFamily="var(--font-mono)"
              pointerEvents="none"
              style={{ fontVariantNumeric: 'tabular-nums' }}
            >
              {formattedVal}
            </text>
          )}
        </>
      )}
    </g>
  )
}

/** Recharts v3 TreemapChart with BoardUI spotlight hover dimming & frosted tooltip. */
export function TreemapChart({
  data,
  formatValue = (v: number) => fmtCompactCount(v),
  height = 200,
  className,
}: Readonly<{
  data: readonly ShareSlice[]
  formatValue?: (v: number) => string
  height?: number
  className?: string
}>) {
  const [hoveredName, setHoveredName] = useState<string | null>(null)

  const { chartData, total } = useMemo(() => {
    const clean = data.filter((d) => d.value > 0)
    const sum = clean.reduce((acc, d) => acc + d.value, 0)
    return {
      total: sum,
      chartData: clean.map((d, idx) => ({
        name: d.label,
        size: d.value,
        fill: d.color ?? CHART_COLOR_SEQUENCE[idx % CHART_COLOR_SEQUENCE.length]!,
      })),
    }
  }, [data])

  if (chartData.length === 0) {
    return <ChartPlaceholder state="empty" height={height} className={className} />
  }

  return (
    <div
      data-slot="treemap-chart"
      className={`rounded-[var(--r-card,12px)] border border-border bg-card p-3 transition-colors hover:border-foreground/20 ${className ?? ''}`}
    >
      <div className={CHART_OUTLINE_RESET_CLASS} style={{ height }}>
        <ResponsiveContainer width="100%" height="100%">
          <Treemap
            data={chartData}
            dataKey="size"
            nameKey="name"
            isAnimationActive={false}
            content={
              <CustomTreemapTile
                hoveredName={hoveredName}
                onHoverName={setHoveredName}
                formatValue={formatValue}
              />
            }
          >
            <Tooltip
              {...CHART_TOOLTIP_MOTION}
              content={<TreemapTooltipContent total={total} formatValue={formatValue} />}
            />
          </Treemap>
        </ResponsiveContainer>
      </div>
    </div>
  )
}

export type ChartPlaceholderState = 'loading' | 'empty' | 'error' | 'no-permission'

/** Fixed-height zero-CLS 4-state placeholder delegating directly to unified `StateFallback(layout="chart")`. */
export function ChartPlaceholder({
  state,
  height = 200,
  message,
  onRetry,
  className,
}: Readonly<{
  state: ChartPlaceholderState
  height?: number
  message?: string
  onRetry?: () => void
  className?: string
}>) {
  const defaultTitle =
    state === 'error'
      ? '指标加载失败，请重试'
      : state === 'no-permission'
        ? '当前角色无权查看该维度统计'
        : '选定时间窗内暂无数据'
  return (
    <StateFallback
      state={state}
      layout="chart"
      height={height}
      title={message ?? defaultTitle}
      onRetry={state === 'error' ? onRetry : undefined}
      dataSlot="chart-placeholder"
      className={className}
    />
  )
}
