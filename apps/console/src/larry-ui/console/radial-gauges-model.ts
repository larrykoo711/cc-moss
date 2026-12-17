// @larry-ui-source: components/console/radial-gauges-model.ts
/**
 * Pure geometry and color-token math for unified ActivityRings (Full Ring & Half Gauge).
 * Zero DOM dependencies so every formula is unit-tested directly under Node.
 */

export type ActivityRingPalette = 'cool' | 'warm' | 'rainbow' | 'chart' | 'status' | 'custom'
export type ActivityRingVariant = 'full' | 'half'
export type ActivityRingStatus = 'empty' | 'ok' | 'near' | 'tripped' | 'paused'
export type SemicircleGaugePalette = 'rainbow' | 'cool' | 'warm' | 'status'

export interface ActivityRingStatusTileMetrics {
  tier: 'micro' | 'medium' | 'hero'
  paddingTop: number
  paddingRight: number
  paddingBottom: number
  paddingLeft: number
  borderRadius: number
  dotSize: number
  dotInset: number
}

export interface ActivityRingItem {
  /** Unique stable key (falls back to label + index). */
  id?: string
  /** Window or metric label shown in legend and accessibility text (e.g. "Total", "Monthly", "Daily"). */
  label: string
  /** Percentage 0..100 (values above 100 clamp the arc at 100% while keeping raw display value). */
  percent: number
  /** Formatted metric readout displayed in legend rows (e.g. "7.4k / 10k" or "$312 / $400"). */
  valueText?: string
  /** Optional explicit CSS color or token override (e.g. "var(--chart-4)"). */
  color?: string
}

export interface ActivityRingGeometry {
  size: number
  count: number
  strokeWidth: number
  pitch: number
  startRadius: number
  radii: readonly number[]
  innerRadius: number
  innerHoleDiameter: number
  centerFontSize: number
}

export interface ActivityRingDash {
  circumference: number
  dashOffset: number
  clampedPercent: number
}

export interface SemicircleGaugeSegment {
  id?: string
  label: string
  /** Value 0..100 (or normalized against min/max). */
  percent: number
  valueText?: string
  color?: string
}

export interface SemicircleArcSpec {
  index: number
  radius: number
  path: string
  arcLength: number
  dashOffset: number
  clampedPercent: number
  endPoint: { x: number; y: number }
}

export const ACTIVITY_RING_COOL_TOKENS: readonly string[] = [
  'var(--ring-cool-1)',
  'var(--ring-cool-2)',
  'var(--ring-cool-3)',
  'var(--ring-cool-4)',
  'var(--ring-cool-5)',
]

export const ACTIVITY_RING_WARM_TOKENS: readonly string[] = [
  'var(--ring-warm-1)',
  'var(--ring-warm-2)',
  'var(--ring-warm-3)',
  'var(--ring-warm-4)',
  'var(--ring-warm-5)',
]

export const ACTIVITY_RING_CHART_TOKENS: readonly string[] = [
  'var(--chart-4)',
  'var(--chart-2)',
  'var(--chart-5)',
  'var(--chart-1)',
  'var(--chart-6)',
]

export const SEMICIRCLE_GAUGE_STOP_TOKENS: Record<SemicircleGaugePalette, readonly string[]> = {
  rainbow: [
    'var(--gauge-rainbow-1)',
    'var(--gauge-rainbow-2)',
    'var(--gauge-rainbow-3)',
    'var(--gauge-rainbow-4)',
    'var(--gauge-rainbow-5)',
    'var(--gauge-rainbow-6)',
  ],
  cool: [
    'var(--ring-cool-1)',
    'var(--ring-cool-4)',
    'var(--ring-cool-2)',
    'var(--ring-cool-3)',
    'var(--ring-cool-5)',
  ],
  warm: [
    'var(--ring-warm-3)',
    'var(--ring-warm-2)',
    'var(--ring-warm-5)',
    'var(--ring-warm-1)',
    'var(--ring-warm-4)',
  ],
  status: [
    'var(--status-teal)',
    'var(--status-orange)',
    'var(--status-rose)',
  ],
}

const MICRO_STROKE_BY_COUNT = [5.0, 3.8, 3.0, 2.4, 2.0] as const
const MICRO_PITCH_BY_COUNT = [0, 5.1, 4.1, 3.3, 2.7] as const

const LARGE_STROKE_AT_92_BY_COUNT = [13.5, 10.6, 8.4, 6.8, 5.4] as const
const LARGE_PITCH_AT_92_BY_COUNT = [0, 13.6, 10.8, 8.9, 7.2] as const

export const ACTIVITY_RING_MIN_CENTER_HOLE_PX = 34
export const ACTIVITY_RING_DIM_OPACITY = 0.24
export const ACTIVITY_RING_MAX_LAYERS = 5
export const ACTIVITY_RING_NEAR_THRESHOLD = 85
export const ACTIVITY_RING_TRIPPED_THRESHOLD = 100

/**
 * Compute optically balanced Squircle Status Tile geometry across Full Ring / Half Gauge
 * and all size tiers (micro <=44px, medium 45..119px, hero >=120px) so transitions between
 * ok / near / tripped / paused maintain exact 0px layout alignment.
 */
export function computeActivityRingTileMetrics(
  size: number,
  variant: ActivityRingVariant = 'full',
): ActivityRingStatusTileMetrics {
  const safeSize = Number.isFinite(size) && size > 0 ? size : 92
  if (safeSize <= 44) {
    return variant === 'half'
      ? {
          tier: 'micro',
          paddingTop: 5,
          paddingRight: 4,
          paddingBottom: 4,
          paddingLeft: 4,
          borderRadius: 9,
          dotSize: 5,
          dotInset: 3,
        }
      : {
          tier: 'micro',
          paddingTop: 3,
          paddingRight: 3,
          paddingBottom: 3,
          paddingLeft: 3,
          borderRadius: 9,
          dotSize: 5.5,
          dotInset: 3,
        }
  }
  if (safeSize < 120) {
    return variant === 'half'
      ? {
          tier: 'medium',
          paddingTop: 10,
          paddingRight: 10,
          paddingBottom: 8,
          paddingLeft: 10,
          borderRadius: 14,
          dotSize: 7,
          dotInset: 6,
        }
      : {
          tier: 'medium',
          paddingTop: 8,
          paddingRight: 8,
          paddingBottom: 8,
          paddingLeft: 8,
          borderRadius: 14,
          dotSize: 7,
          dotInset: 6,
        }
  }
  return variant === 'half'
    ? {
        tier: 'hero',
        paddingTop: 16,
        paddingRight: 16,
        paddingBottom: 12,
        paddingLeft: 16,
        borderRadius: 18,
        dotSize: 8,
        dotInset: 10,
      }
    : {
        tier: 'hero',
        paddingTop: 14,
        paddingRight: 14,
        paddingBottom: 14,
        paddingLeft: 14,
        borderRadius: 18,
        dotSize: 8,
        dotInset: 10,
      }
}

/**
 * Derive per-dimension quota health status from a ring group's layer percentages:
 * - explicit: caller override (e.g. `'paused'`, `'tripped'`)
 * - empty: no layers configured
 * - tripped: any layer >= trippedThreshold (default 100%)
 * - near: any layer >= nearThreshold (default 85%)
 * - ok: all layers below nearThreshold
 */
export function resolveActivityRingStatus(
  items: readonly ActivityRingItem[],
  options?: {
    explicit?: ActivityRingStatus
    paused?: boolean
    nearThreshold?: number
    trippedThreshold?: number
  },
): ActivityRingStatus {
  if (options?.explicit) return options.explicit
  if (options?.paused) return 'paused'
  if (items.length === 0) return 'empty'
  const nearThreshold = options?.nearThreshold ?? ACTIVITY_RING_NEAR_THRESHOLD
  const trippedThreshold = options?.trippedThreshold ?? ACTIVITY_RING_TRIPPED_THRESHOLD
  let maxPct = 0
  for (const item of items) {
    const p = Number.isFinite(item.percent) ? item.percent : 0
    if (p > maxPct) maxPct = p
  }
  if (maxPct >= trippedThreshold) return 'tripped'
  if (maxPct >= nearThreshold) return 'near'
  return 'ok'
}

/**
 * Clamp and resolve a palette color token for ring index `idx`.
 */
export const ACTIVITY_RING_GRADIENT_STOPS: Record<
  Exclude<ActivityRingPalette, 'custom'>,
  readonly string[]
> = {
  rainbow: SEMICIRCLE_GAUGE_STOP_TOKENS.rainbow,
  cool: SEMICIRCLE_GAUGE_STOP_TOKENS.cool,
  warm: SEMICIRCLE_GAUGE_STOP_TOKENS.warm,
  status: SEMICIRCLE_GAUGE_STOP_TOKENS.status,
  chart: [
    'var(--chart-4)',
    'var(--chart-1)',
    'var(--chart-2)',
    'var(--chart-8)',
    'var(--chart-10)',
    'var(--chart-3)',
  ],
}

export function resolveActivityRingColor(
  palette: ActivityRingPalette,
  index: number,
  explicitColor?: string,
): string {
  if (explicitColor) return explicitColor
  const list =
    palette === 'warm'
      ? ACTIVITY_RING_WARM_TOKENS
      : palette === 'rainbow'
        ? SEMICIRCLE_GAUGE_STOP_TOKENS.rainbow
        : palette === 'status'
          ? SEMICIRCLE_GAUGE_STOP_TOKENS.status
          : palette === 'chart'
            ? ACTIVITY_RING_CHART_TOKENS
            : ACTIVITY_RING_COOL_TOKENS
  return list[index % list.length]!
}

/**
 * Compute adaptive stroke width, inter-ring pitch, concentric radii, and inner hole clearance.
 * Matches exact Apple-calibrated tables at micro table size (<=40px) and drawer/popover anchor (92px).
 */
export function computeActivityRingGeometry(
  size: number,
  rawCount: number,
): ActivityRingGeometry {
  const safeSize = Number.isFinite(size) && size > 0 ? size : 92
  const count = Math.max(0, Math.min(rawCount, ACTIVITY_RING_MAX_LAYERS))
  const n = Math.max(1, count)
  const slot = (n - 1) as 0 | 1 | 2 | 3 | 4

  let strokeWidth: number
  let pitch: number

  if (safeSize <= 40) {
    strokeWidth = MICRO_STROKE_BY_COUNT[slot]
    pitch = MICRO_PITCH_BY_COUNT[slot]
  } else {
    const scale = safeSize / 92
    strokeWidth = round2(LARGE_STROKE_AT_92_BY_COUNT[slot] * scale)
    pitch = round2(LARGE_PITCH_AT_92_BY_COUNT[slot] * scale)
  }

  const startRadius = Math.max(3.5, safeSize / 2 - strokeWidth / 2 - 1.5)
  const radii: number[] = []
  for (let i = 0; i < count; i += 1) {
    radii.push(round2(Math.max(3.5, startRadius - i * pitch)))
  }

  const innerRadius = count > 0 ? radii[count - 1]! : startRadius
  const innerHoleDiameter = round2(Math.max(0, 2 * (innerRadius - strokeWidth / 2)))
  const centerFontSize = innerHoleDiameter >= 52 ? 15.5 : 12.5

  return {
    size: safeSize,
    count,
    strokeWidth,
    pitch,
    startRadius: round2(startRadius),
    radii,
    innerRadius,
    innerHoleDiameter,
    centerFontSize,
  }
}

/**
 * Center percentage readout gate: ONLY permitted when interactive, layers <= 2,
 * and computed inner hole clear diameter >= 34px.
 */
export function canShowActivityRingCenterReadout(
  geometry: Pick<ActivityRingGeometry, 'count' | 'innerHoleDiameter'>,
  interactive: boolean,
): boolean {
  return (
    interactive &&
    geometry.count > 0 &&
    geometry.count <= 2 &&
    geometry.innerHoleDiameter >= ACTIVITY_RING_MIN_CENTER_HOLE_PX
  )
}

/**
 * Compute SVG stroke-dasharray / stroke-dashoffset for a full 360-degree activity ring.
 */
export function computeActivityRingDash(radius: number, percent: number): ActivityRingDash {
  const safeR = Math.max(0, radius)
  const clampedPercent = Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : 0
  const circumference = round2(2 * Math.PI * safeR)
  const dashOffset = round2(circumference * (1 - clampedPercent / 100))
  return { circumference, dashOffset, clampedPercent }
}

/**
 * Normalize a numeric value against [min, max] into a clamped 0..100 percentage.
 */
export function normalizeGaugePercent(value: number, min = 0, max = 100): number {
  if (!Number.isFinite(value) || !Number.isFinite(min) || !Number.isFinite(max) || max <= min) {
    return 0
  }
  return Math.min(100, Math.max(0, ((value - min) / (max - min)) * 100))
}

/**
 * Compute a point on the upper 180-degree semicircle (left=0% -> top=50% -> right=100%).
 */
export function semicirclePointAt(
  cx: number,
  cy: number,
  radius: number,
  percent: number,
): { x: number; y: number } {
  const clamped = Math.min(100, Math.max(0, Number.isFinite(percent) ? percent : 0))
  const angleRad = Math.PI * (1 - clamped / 100)
  return {
    x: round2(cx + radius * Math.cos(angleRad)),
    y: round2(cy - radius * Math.sin(angleRad)),
  }
}

/**
 * Build exact upper 180-degree SVG path & dash math for Half Gauge mode across all sizes
 * (32-34px micro table cells, 86-92px drawer/popover cards, and 140-280px hero gauges).
 */
export function computeSemicircleArcs(options: {
  width: number
  strokeWidth?: number
  percents: readonly number[]
}): {
  width: number
  height: number
  cx: number
  cy: number
  strokeWidth: number
  pitch: number
  innerHoleDiameter: number
  arcs: readonly SemicircleArcSpec[]
} {
  const safeW = Math.max(24, Number.isFinite(options.width) ? options.width : 220)
  const count = Math.max(1, Math.min(options.percents.length, ACTIVITY_RING_MAX_LAYERS))
  const isCompact = safeW < 120
  let strokeWidth: number
  let pitch: number
  let padX: number
  let padTop: number
  let padBottom: number

  if (isCompact) {
    const ringGeom = computeActivityRingGeometry(safeW, count)
    strokeWidth = round2(options.strokeWidth ?? ringGeom.strokeWidth)
    pitch = count > 1 ? ringGeom.pitch : 0
    const edgePad = safeW <= 44 ? 1.5 : 3
    padX = strokeWidth / 2 + edgePad
    padTop = strokeWidth / 2 + edgePad
    padBottom = Math.max(strokeWidth / 2 + edgePad, safeW <= 44 ? 3.5 : 6)
  } else {
    const scale = safeW / 220
    const defaultStrokes = [18, 14, 11.5, 9.5, 8] as const
    strokeWidth = round2(
      options.strokeWidth ?? defaultStrokes[(count - 1) as 0 | 1 | 2 | 3 | 4] * scale,
    )
    pitch = count > 1 ? round2(strokeWidth + Math.max(4, 5 * scale)) : 0
    padX = strokeWidth / 2 + 8
    padTop = strokeWidth / 2 + 8
    padBottom = Math.max(10, strokeWidth / 2 + 6)
  }

  const outerRadius = Math.max(6, safeW / 2 - padX)
  const cx = round2(safeW / 2)
  const cy = round2(padTop + outerRadius)
  const height = round2(cy + padBottom)

  const arcs: SemicircleArcSpec[] = []
  for (let i = 0; i < count; i += 1) {
    const radius = round2(Math.max(4, outerRadius - i * pitch))
    const clampedPercent = Math.min(
      100,
      Math.max(0, Number.isFinite(options.percents[i]) ? options.percents[i]! : 0),
    )
    const arcLength = round2(Math.PI * radius)
    const dashOffset = round2(arcLength * (1 - clampedPercent / 100))
    const xStart = round2(cx - radius)
    const xEnd = round2(cx + radius)
    const path = `M ${xStart} ${cy} A ${radius} ${radius} 0 0 1 ${xEnd} ${cy}`
    arcs.push({
      index: i,
      radius,
      path,
      arcLength,
      dashOffset,
      clampedPercent,
      endPoint: semicirclePointAt(cx, cy, radius, clampedPercent),
    })
  }

  const innerRadius = arcs[arcs.length - 1]?.radius ?? outerRadius
  const innerHoleDiameter = round2(Math.max(0, 2 * (innerRadius - strokeWidth / 2)))

  return { width: safeW, height, cx, cy, strokeWidth, pitch, innerHoleDiameter, arcs }
}

function round2(n: number): number {
  return Math.round(n * 100) / 100
}
