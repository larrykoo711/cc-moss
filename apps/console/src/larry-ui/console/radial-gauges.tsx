// @larry-ui-source: components/console/radial-gauges.tsx
import { Popover } from 'radix-ui'
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../hooks/use-focus-recovery'
import {
  ACTIVITY_RING_DIM_OPACITY,
  ACTIVITY_RING_GRADIENT_STOPS,
  ACTIVITY_RING_MAX_LAYERS,
  ACTIVITY_RING_NEAR_THRESHOLD,
  ACTIVITY_RING_TRIPPED_THRESHOLD,
  canShowActivityRingCenterReadout,
  computeActivityRingDash,
  computeActivityRingGeometry,
  computeActivityRingTileMetrics,
  computeSemicircleArcs,
  resolveActivityRingColor,
  resolveActivityRingStatus,
  semicirclePointAt,
  type ActivityRingItem,
  type ActivityRingPalette,
  type ActivityRingStatus,
  type ActivityRingVariant,
} from './radial-gauges-model'

export {
  ACTIVITY_RING_CHART_TOKENS,
  ACTIVITY_RING_COOL_TOKENS,
  ACTIVITY_RING_DIM_OPACITY,
  ACTIVITY_RING_GRADIENT_STOPS,
  ACTIVITY_RING_MAX_LAYERS,
  ACTIVITY_RING_MIN_CENTER_HOLE_PX,
  ACTIVITY_RING_NEAR_THRESHOLD,
  ACTIVITY_RING_TRIPPED_THRESHOLD,
  ACTIVITY_RING_WARM_TOKENS,
  SEMICIRCLE_GAUGE_STOP_TOKENS,
  canShowActivityRingCenterReadout,
  computeActivityRingDash,
  computeActivityRingGeometry,
  computeActivityRingTileMetrics,
  computeSemicircleArcs,
  normalizeGaugePercent,
  resolveActivityRingColor,
  resolveActivityRingStatus,
  semicirclePointAt,
  type ActivityRingDash,
  type ActivityRingGeometry,
  type ActivityRingItem,
  type ActivityRingPalette,
  type ActivityRingStatus,
  type ActivityRingStatusTileMetrics,
  type ActivityRingVariant,
  type SemicircleArcSpec,
  type SemicircleGaugePalette,
  type SemicircleGaugeSegment,
} from './radial-gauges-model'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function renderSeamlessPopoverArrow() {
  return (
    <Popover.Arrow asChild width={14} height={7}>
      <svg
        viewBox="0 0 14 7"
        aria-hidden="true"
        data-slot="radial-popover-arrow"
        className="block overflow-visible"
      >
        <polygon points="0,-0.5 14,-0.5 14,1 7,7 0,1" className="fill-popover" />
        <polyline
          points="0,0.5 7,6.8 14,0.5"
          fill="none"
          className="stroke-border"
          strokeWidth={1}
          strokeLinejoin="round"
        />
      </svg>
    </Popover.Arrow>
  )
}

/* -------------------------------------------------------------------------- */
/* 1. ActivityRings — Unified Full Ring (360°) & Half Gauge (180°) Primitive  */
/* -------------------------------------------------------------------------- */

export interface ActivityRingCenterContext {
  activeIndex: number | null
  activeItem: ActivityRingItem | null
  variant: ActivityRingVariant
  innerHoleDiameter: number
}

export interface ActivityRingsProps {
  /** 0 to 5 concentric layers ordered outer -> inner. Empty renders a calibrated empty placeholder. */
  items: readonly ActivityRingItem[]
  /** Display shape following BoardUI convention: `'full'` (360-degree ring, default) or `'half'` (180-degree gauge). */
  variant?: ActivityRingVariant
  /** Semantic palette family: `'cool'`, `'warm'`, `'rainbow'`, `'chart'`, `'status'`, or `'custom'`. */
  palette?: ActivityRingPalette
  /** Outer diameter/width in px (e.g. `32`/`34` micro table cells, `86`/`92` popovers & drawers, `160-260` hero gauges). */
  size?: number
  /** Optional explicit stroke width override in px (defaults to adaptive 1-5 layer geometry). */
  strokeWidth?: number
  /** Enable ring-level hover spotlight (dims inactive layers to 0.24) & center % readout when geometry allows. */
  interactive?: boolean
  /** Controlled active layer index for bidirectional legend <-> ring spotlight synchronization. */
  hoveredIndex?: number | null
  onHoverIndexChange?: (index: number | null) => void
  /** Override per-layer tinted track opacity (defaults to CSS token `--ring-track-opacity`, 0.16 light / 0.22 dark). */
  trackOpacity?: number
  /** Apply multi-stop OKLCH gradient fill on single-layer Half Gauge (defaults true for `'rainbow'` & `'status'`). */
  gradient?: boolean
  /** Show subtle 0/25/50/75/100% perimeter scale ticks on single-layer Half Gauge (`size >= 120`). */
  showTicks?: boolean
  /** Show high-contrast endpoint dot marker on single-layer Half Gauge (`size >= 120`). */
  showIndicatorDot?: boolean
  /** Show min/max labels beneath arc endpoints on single-layer Half Gauge (`size >= 120`). */
  showScaleLabels?: boolean
  /** Optional scale bounds for `showScaleLabels` / `role="meter"` (defaults `0..100`). */
  min?: number
  max?: number
  /** Optional unit suffix for scale labels & readout (default `'%'`). */
  unit?: string
  /** Optional always-visible center readout inside hero gauges (`size >= 120`). */
  centerReadout?: {
    icon?: ReactNode
    value?: string
    label?: string
    sublabel?: string
  }
  /** Suppress built-in SVG hover % readout & hero readout when rendering an external center overlay. */
  hideCenterReadout?: boolean
  /** Custom center overlay rendered inside the Full Ring hole or Half Gauge arch (auto-suppresses built-in SVG hover readout). */
  renderCenter?: (ctx: ActivityRingCenterContext) => ReactNode
  /** Render pulsing concentric skeleton rings/arcs with identical footprint (0px CLS). */
  loading?: boolean
  /** Number of concentric skeleton layers when `loading` is true (default `2` for micro, `3` for large). */
  skeletonLayers?: 1 | 2 | 3
  /** Softly desaturate and dim arcs (used for paused / inactive quota states). */
  muted?: boolean
  /**
   * Optional Squircle Status Tile framing calibrated across Full Ring / Half Gauge and all size tiers:
   * - `'auto'`: derives `ok` / `near` (>=85%) / `tripped` (>=100%) / `empty` from `items`.
   * - explicit `'ok' | 'near' | 'tripped' | 'paused' | 'empty'`.
   * Omit to render the bare ring/gauge without a status tile wrapper.
   */
  status?: ActivityRingStatus | 'auto'
  /** Threshold for `'near'` warning state when `status="auto"` (default `85`). */
  nearThreshold?: number
  /** Threshold for `'tripped'` alert state when `status="auto"` (default `100`). */
  trippedThreshold?: number
  /** Accessible label for screen readers. Omit when rendered purely decoratively inside a labeled trigger. */
  ariaLabel?: string
  className?: string
}

function ActivityRingStatusTile({
  status,
  size,
  variant,
  loading = false,
  dimension,
  className,
  children,
}: Readonly<{
  status: ActivityRingStatus
  size: number
  variant: ActivityRingVariant
  loading?: boolean
  dimension?: 'primary' | 'secondary'
  className?: string
  children: ReactNode
}>) {
  const metrics = computeActivityRingTileMetrics(size, variant)
  const showAlert =
    !loading && (status === 'tripped' || status === 'near' || status === 'paused')

  const tileTone =
    showAlert && status === 'tripped'
      ? 'bg-destructive/[0.08] ring-1 ring-inset ring-destructive/32'
      : showAlert && status === 'near'
        ? 'bg-warning-bg/85 ring-1 ring-inset ring-warning-border/80'
        : showAlert && status === 'paused'
          ? 'bg-muted/65 ring-1 ring-inset ring-border'
          : ''

  const dotTone =
    status === 'tripped'
      ? 'bg-destructive'
      : status === 'near'
        ? 'bg-warning'
        : 'bg-muted-foreground/85'

  return (
    <span
      data-slot={dimension ? 'ring-mini-slot' : 'activity-ring-tile'}
      data-ring-dimension={dimension}
      data-ring-variant={variant}
      data-tile-tier={metrics.tier}
      data-ring-status={loading ? 'loading' : status}
      style={{
        paddingTop: metrics.paddingTop,
        paddingRight: metrics.paddingRight,
        paddingBottom: metrics.paddingBottom,
        paddingLeft: metrics.paddingLeft,
        borderRadius: metrics.borderRadius,
      }}
      className={joinClass(
        'relative inline-flex shrink-0 items-center justify-center transition-[background-color,box-shadow] duration-150 motion-reduce:transition-none',
        tileTone,
        className,
      )}
    >
      {children}
      {showAlert && (
        <span
          aria-hidden="true"
          data-slot="ring-status-tile-dot"
          data-ring-status={status}
          style={{
            width: metrics.dotSize,
            height: metrics.dotSize,
            top: metrics.dotInset,
            right: metrics.dotInset,
          }}
          className={joinClass('pointer-events-none absolute rounded-full', dotTone)}
        />
      )}
    </span>
  )
}

const SKELETON_ARC_PERCENTS = [72, 54, 38] as const
const HALF_GAUGE_TICKS = [0, 25, 50, 75, 100] as const

/**
 * Unified 1-5 layer Activity Rings & Half Gauge primitive (BoardUI-aligned `variant="full" | "half"`):
 * - Full Ring (`variant="full"`): Apple-calibrated 360-degree concentric rings (`34px` micro / `92px` large).
 * - Half Gauge (`variant="half"`): 180-degree concentric arcs or single-arc perceptual rainbow gauge (`34px` to `260px`).
 * - Built-in size-calibrated Squircle Status Tile (`status`), geometric center readout gate, 0.24 bidirectional
 *   hover spotlight, zero-CLS `loading` skeleton, calibrated `empty` ghost placeholder, and `muted` paused state.
 */
export function ActivityRings(props: Readonly<ActivityRingsProps>) {
  const {
    status,
    nearThreshold,
    trippedThreshold,
    items,
    size = 92,
    variant = 'full',
    loading = false,
    muted = false,
    className,
    ...rest
  } = props

  if (status !== undefined) {
    const resolvedTileStatus: ActivityRingStatus = loading
      ? 'ok'
      : resolveActivityRingStatus(items, {
          explicit: status === 'auto' ? undefined : status,
          nearThreshold,
          trippedThreshold,
        })
    return (
      <ActivityRingStatusTile
        status={resolvedTileStatus}
        size={size}
        variant={variant}
        loading={loading}
        className={className}
      >
        <ActivityRingsGraphic
          {...rest}
          items={items}
          size={size}
          variant={variant}
          loading={loading}
          muted={muted || (!loading && resolvedTileStatus === 'paused')}
        />
      </ActivityRingStatusTile>
    )
  }

  return (
    <ActivityRingsGraphic
      {...rest}
      items={items}
      size={size}
      variant={variant}
      loading={loading}
      muted={muted}
      className={className}
    />
  )
}

function ActivityRingsGraphic({
  items,
  variant = 'full',
  palette = 'cool',
  size = 92,
  strokeWidth,
  interactive = false,
  hoveredIndex,
  onHoverIndexChange,
  trackOpacity,
  gradient,
  showTicks = false,
  showIndicatorDot = false,
  showScaleLabels = false,
  min = 0,
  max = 100,
  unit = '%',
  centerReadout,
  hideCenterReadout = false,
  renderCenter,
  loading = false,
  skeletonLayers,
  muted = false,
  ariaLabel,
  className,
}: Readonly<Omit<ActivityRingsProps, 'status' | 'nearThreshold' | 'trippedThreshold'>>) {
  const gradId = useId()
  const [internalHover, setInternalHover] = useState<number | null>(null)
  const activeHover = hoveredIndex !== undefined ? hoveredIndex : internalHover

  const setHover = useCallback(
    (next: number | null) => {
      if (hoveredIndex === undefined) setInternalHover(next)
      onHoverIndexChange?.(next)
    },
    [hoveredIndex, onHoverIndexChange],
  )

  const clampedItems = useMemo(() => items.slice(0, ACTIVITY_RING_MAX_LAYERS), [items])
  const resolvedSkeletonCount = skeletonLayers ?? (size <= 40 ? 2 : 3)
  const fullGeom = useMemo(
    () =>
      computeActivityRingGeometry(
        size,
        loading ? resolvedSkeletonCount : clampedItems.length,
      ),
    [size, loading, resolvedSkeletonCount, clampedItems.length],
  )

  const halfPercents = useMemo(() => {
    if (loading) {
      return SKELETON_ARC_PERCENTS.slice(0, resolvedSkeletonCount)
    }
    if (clampedItems.length === 0) return [100]
    return clampedItems.map((it) => it.percent)
  }, [loading, resolvedSkeletonCount, clampedItems])

  const halfGeom = useMemo(
    () =>
      computeSemicircleArcs({
        width: size,
        strokeWidth,
        percents: halfPercents,
      }),
    [size, strokeWidth, halfPercents],
  )

  const activeItem =
    !loading &&
    activeHover !== null &&
    activeHover >= 0 &&
    activeHover < clampedItems.length
      ? clampedItems[activeHover]
      : null
  const suppressBuiltInHoverText = Boolean(hideCenterReadout || centerReadout || renderCenter)

  /* --------------------------- HALF GAUGE (180°) --------------------------- */
  if (variant === 'half') {
    const isMicro = halfGeom.width <= 44
    const isHero = halfGeom.width >= 120
    const isSingle = clampedItems.length === 1
    const useGradient =
      !loading &&
      isSingle &&
      (gradient ?? (palette === 'rainbow' || palette === 'status'))
    const gradientStops =
      ACTIVITY_RING_GRADIENT_STOPS[palette === 'custom' ? 'rainbow' : palette]
    const canShowHalfCenter =
      !loading &&
      !suppressBuiltInHoverText &&
      clampedItems.length > 0 &&
      interactive &&
      clampedItems.length <= 2 &&
      halfGeom.innerHoleDiameter >= 34

    if (loading) {
      return (
        <div
          data-slot="activity-rings"
          data-variant="half"
          data-state="loading"
          data-loading="true"
          data-layers={resolvedSkeletonCount}
          data-size={halfGeom.width}
          role={ariaLabel ? 'status' : undefined}
          aria-busy="true"
          aria-label={ariaLabel}
          aria-hidden={ariaLabel ? undefined : true}
          className={joinClass(
            'inline-flex shrink-0 flex-col items-center select-none animate-pulse motion-reduce:animate-none',
            className,
          )}
        >
          <svg
            width={halfGeom.width}
            height={halfGeom.height}
            viewBox={`0 0 ${halfGeom.width} ${halfGeom.height}`}
            className="h-auto max-w-full overflow-visible"
          >
            {halfGeom.arcs.map((arc, idx) => (
              <g key={idx} data-slot="activity-ring-skeleton-layer">
                <path
                  d={arc.path}
                  fill="none"
                  stroke="var(--chart-track)"
                  strokeWidth={halfGeom.strokeWidth}
                  strokeLinecap="round"
                />
                <path
                  d={arc.path}
                  fill="none"
                  stroke="var(--border-control)"
                  strokeOpacity={0.5}
                  strokeWidth={halfGeom.strokeWidth}
                  strokeLinecap="round"
                  strokeDasharray={arc.arcLength}
                  strokeDashoffset={arc.dashOffset}
                />
              </g>
            ))}
          </svg>
          {isHero && centerReadout && (
            <div className="pointer-events-none -mt-10 flex flex-col items-center gap-1.5">
              <span className="h-6 w-14 rounded-md bg-muted" />
              <span className="h-3 w-20 rounded bg-muted/80" />
            </div>
          )}
        </div>
      )
    }

    if (clampedItems.length === 0) {
      const emptyArc = halfGeom.arcs[0]!
      const dashHalf = isMicro ? 3.5 : isHero ? 8 : 5.5
      const trackW = isMicro ? 3.2 : isHero ? Math.min(halfGeom.strokeWidth, 14) : 7
      return (
        <div
          data-slot="activity-rings"
          data-variant="half"
          data-state="empty"
          data-layers="0"
          data-size={halfGeom.width}
          className={joinClass('inline-flex shrink-0 flex-col items-center select-none', className)}
        >
          <svg
            width={halfGeom.width}
            height={halfGeom.height}
            viewBox={`0 0 ${halfGeom.width} ${halfGeom.height}`}
            role={ariaLabel ? 'img' : undefined}
            aria-label={ariaLabel}
            aria-hidden={ariaLabel ? undefined : true}
            className="h-auto max-w-full overflow-visible"
          >
            {/* Calm continuous smooth track + precision hairline guide (never chunky rounded dashes) */}
            <path
              d={emptyArc.path}
              fill="none"
              stroke="var(--chart-track)"
              strokeOpacity={0.92}
              strokeWidth={trackW}
              strokeLinecap="round"
            />
            <path
              d={emptyArc.path}
              fill="none"
              stroke="var(--border-control)"
              strokeOpacity={0.45}
              strokeWidth={isMicro ? 0.9 : 1.15}
              strokeDasharray={isMicro ? '2.5 2.5' : '3 4'}
              strokeLinecap="butt"
            />
            {!centerReadout && (
              <line
                x1={halfGeom.cx - dashHalf}
                y1={halfGeom.cy - (isMicro ? 2.5 : 5)}
                x2={halfGeom.cx + dashHalf}
                y2={halfGeom.cy - (isMicro ? 2.5 : 5)}
                stroke="var(--muted-foreground)"
                strokeOpacity={0.52}
                strokeWidth={isMicro ? 1.4 : 1.75}
                strokeLinecap="round"
              />
            )}
          </svg>
          {isHero && centerReadout && (
            <div
              data-slot="activity-ring-hero-readout"
              data-readout-placement="inside"
              className="pointer-events-none -mt-11 flex flex-col items-center text-center"
            >
              <span className="font-mono text-2xl leading-none font-bold text-muted-foreground">
                —
              </span>
              {centerReadout.label && (
                <span className="mt-1 text-xs font-medium text-muted-foreground">
                  {centerReadout.label}
                </span>
              )}
              {centerReadout.sublabel && (
                <span className="mt-0.5 text-[11px] text-muted-foreground/75">
                  {centerReadout.sublabel}
                </span>
              )}
            </div>
          )}
        </div>
      )
    }

    const singleArc = halfGeom.arcs[0]!
    const singleVal = clampedItems[0]!.percent
    const heroPrimaryText = activeItem
      ? activeItem.valueText ?? `${Math.round(Math.max(0, activeItem.percent))}${unit}`
      : centerReadout?.value ??
        (isSingle
          ? `${Math.round(Math.max(0, singleVal))}${unit}`
          : `${Math.round(
              clampedItems.reduce((sum, it) => sum + Math.max(0, it.percent), 0) /
                clampedItems.length,
            )}${unit}`)
    const heroLabelText = activeItem ? activeItem.label : centerReadout?.label

    return (
      <div
        data-slot="activity-rings"
        data-variant="half"
        data-layers={clampedItems.length}
        data-size={halfGeom.width}
        data-center-hole={Math.round(halfGeom.innerHoleDiameter)}
        data-can-show-center={canShowHalfCenter ? 'true' : 'false'}
        onPointerLeave={interactive ? () => setHover(null) : undefined}
        className={joinClass(
          'inline-flex max-w-full shrink-0 flex-col items-center select-none',
          muted && 'opacity-45 saturate-25',
          className,
        )}
      >
        <div className="relative inline-flex items-end justify-center">
          <svg
            width={halfGeom.width}
            height={halfGeom.height}
            viewBox={`0 0 ${halfGeom.width} ${halfGeom.height}`}
            role={isSingle && isHero ? 'meter' : ariaLabel ? 'img' : undefined}
            aria-label={ariaLabel ?? centerReadout?.label}
            aria-valuenow={isSingle && isHero ? Math.round(singleVal) : undefined}
            aria-valuemin={isSingle && isHero ? min : undefined}
            aria-valuemax={isSingle && isHero ? max : undefined}
            aria-hidden={!(isSingle && isHero) && !ariaLabel ? true : undefined}
            className="h-auto max-w-full overflow-visible"
          >
          {useGradient && (
            <defs>
              <linearGradient id={gradId} x1="0%" y1="50%" x2="100%" y2="50%">
                {gradientStops.map((stopColor, idx) => (
                  <stop
                    key={`${stopColor}-${idx}`}
                    offset={`${Math.round((idx / Math.max(1, gradientStops.length - 1)) * 100)}%`}
                    stopColor={stopColor}
                  />
                ))}
              </linearGradient>
            </defs>
          )}

          {isSingle && isHero && showTicks && (
            <g aria-hidden="true" className="text-muted-foreground/45">
              {HALF_GAUGE_TICKS.map((pct) => {
                const innerPt = semicirclePointAt(
                  halfGeom.cx,
                  halfGeom.cy,
                  singleArc.radius - halfGeom.strokeWidth / 2 - 5,
                  pct,
                )
                const outerPt = semicirclePointAt(
                  halfGeom.cx,
                  halfGeom.cy,
                  singleArc.radius - halfGeom.strokeWidth / 2 - 1.5,
                  pct,
                )
                return (
                  <line
                    key={pct}
                    x1={innerPt.x}
                    y1={innerPt.y}
                    x2={outerPt.x}
                    y2={outerPt.y}
                    stroke="currentColor"
                    strokeWidth={1.25}
                    strokeLinecap="round"
                  />
                )
              })}
            </g>
          )}

          {halfGeom.arcs.map((arc, idx) => {
            const item = clampedItems[idx]!
            const color = resolveActivityRingColor(palette, idx, item.color)
            const dimmed = activeHover !== null && activeHover !== idx
            const isActive = activeHover === idx
            const key = item.id ?? `${item.label}-${idx}`
            const strokePaint = useGradient ? `url(#${gradId})` : color

            return (
              <g
                key={`${key}-${clampedItems.length}`}
                data-slot="activity-ring-layer"
                data-ring-index={idx}
                data-percent={Math.round(arc.clampedPercent)}
                data-active={isActive ? 'true' : 'false'}
                data-dimmed={dimmed ? 'true' : 'false'}
                style={{ opacity: dimmed ? ACTIVITY_RING_DIM_OPACITY : 1 }}
                onPointerEnter={interactive ? () => setHover(idx) : undefined}
                className={joinClass(
                  'transition-opacity duration-150 motion-reduce:transition-none',
                  interactive && 'cursor-pointer',
                )}
              >
                <path
                  d={arc.path}
                  fill="none"
                  stroke={useGradient ? 'var(--chart-track)' : color}
                  strokeOpacity={useGradient ? 1 : (trackOpacity ?? 'var(--ring-track-opacity, 0.16)')}
                  strokeWidth={halfGeom.strokeWidth}
                  strokeLinecap="round"
                />
                {arc.clampedPercent > 0 && (
                  <path
                    data-slot="activity-ring-progress"
                    d={arc.path}
                    fill="none"
                    stroke={strokePaint}
                    strokeWidth={halfGeom.strokeWidth}
                    strokeLinecap="round"
                    strokeDasharray={arc.arcLength}
                    strokeDashoffset={arc.dashOffset}
                    className="transition-[stroke-dashoffset] duration-300 ease-out motion-reduce:transition-none"
                  />
                )}
                {isSingle && isHero && showIndicatorDot && arc.clampedPercent > 0 && (
                  <circle
                    cx={arc.endPoint.x}
                    cy={arc.endPoint.y}
                    r={Math.max(4.5, halfGeom.strokeWidth * 0.36)}
                    className="fill-card stroke-foreground transition-[cx,cy] duration-300 ease-out motion-reduce:transition-none"
                    strokeWidth={2.25}
                  />
                )}
              </g>
            )
          })}

          {!suppressBuiltInHoverText && canShowHalfCenter && activeItem && (
            <g data-slot="activity-ring-center-readout" className="pointer-events-none">
              <text
                x={halfGeom.cx}
                y={halfGeom.cy - 2}
                dominantBaseline="auto"
                textAnchor="middle"
                fontSize={halfGeom.innerHoleDiameter >= 52 ? 15 : 12.5}
                fontWeight={700}
                className="fill-foreground font-mono tabular-nums"
              >
                {`${Math.round(Math.max(0, activeItem.percent))}%`}
              </text>
            </g>
          )}
        </svg>

          {!hideCenterReadout && renderCenter && (
            <div
              data-slot="activity-ring-custom-center"
              className="pointer-events-none absolute inset-x-0 bottom-0 flex flex-col items-center justify-end text-center"
            >
              {renderCenter({
                activeIndex: activeHover,
                activeItem,
                variant: 'half',
                innerHoleDiameter: halfGeom.innerHoleDiameter,
              })}
            </div>
          )}
        </div>

        {!hideCenterReadout && !renderCenter && isHero && centerReadout && (() => {
          const canTuckHalf = halfGeom.innerHoleDiameter >= 96
          return (
            <div
              data-slot="activity-ring-hero-readout"
              data-readout-placement={canTuckHalf ? 'inside' : 'below'}
              className={joinClass(
                'pointer-events-none flex flex-col items-center text-center',
                canTuckHalf ? '-mt-12' : 'mt-2.5',
              )}
            >
              {centerReadout.icon ? (
                <span className="mb-1 inline-flex items-center justify-center">
                  {centerReadout.icon}
                </span>
              ) : null}
              <span className="font-mono text-2xl leading-none font-bold tracking-tight tabular-nums text-foreground">
                {heroPrimaryText}
              </span>
              {heroLabelText && (
                <span className="mt-1 text-xs font-medium text-muted-foreground">
                  {heroLabelText}
                </span>
              )}
              {centerReadout.sublabel && !activeItem && (
                <span className="mt-0.5 text-[11px] text-muted-foreground/80">
                  {centerReadout.sublabel}
                </span>
              )}
            </div>
          )
        })()}

        {isSingle && isHero && showScaleLabels && (
          <div
            style={{ width: halfGeom.width }}
            className="mt-1 flex max-w-full items-center justify-between px-2 font-mono text-[10.5px] tabular-nums text-muted-foreground"
          >
            <span>
              {min}
              {unit}
            </span>
            <span>
              {max}
              {unit}
            </span>
          </div>
        )}
      </div>
    )
  }

  /* --------------------------- FULL RING (360°) --------------------------- */
  const cx = fullGeom.size / 2
  const cy = fullGeom.size / 2
  const effectiveStroke = strokeWidth ?? fullGeom.strokeWidth
  const canShowCenter =
    !loading && !suppressBuiltInHoverText && canShowActivityRingCenterReadout(fullGeom, interactive)

  if (loading) {
    return (
      <svg
        data-slot="activity-rings"
        data-variant="full"
        data-state="loading"
        data-loading="true"
        data-layers={resolvedSkeletonCount}
        data-size={fullGeom.size}
        width={fullGeom.size}
        height={fullGeom.size}
        viewBox={`0 0 ${fullGeom.size} ${fullGeom.size}`}
        role={ariaLabel ? 'status' : undefined}
        aria-busy="true"
        aria-label={ariaLabel}
        aria-hidden={ariaLabel ? undefined : true}
        className={joinClass(
          'shrink-0 overflow-visible animate-pulse motion-reduce:animate-none',
          className,
        )}
      >
        {fullGeom.radii.map((radius, idx) => {
          const pct = SKELETON_ARC_PERCENTS[idx % SKELETON_ARC_PERCENTS.length]!
          const { circumference, dashOffset } = computeActivityRingDash(radius, pct)
          return (
            <g key={idx} data-slot="activity-ring-skeleton-layer">
              <circle
                cx={cx}
                cy={cy}
                r={radius}
                fill="none"
                stroke="var(--chart-track)"
                strokeWidth={effectiveStroke}
              />
              <circle
                cx={cx}
                cy={cy}
                r={radius}
                fill="none"
                stroke="var(--border-control)"
                strokeOpacity={0.55}
                strokeWidth={effectiveStroke}
                strokeLinecap="round"
                strokeDasharray={circumference}
                strokeDashoffset={dashOffset}
                transform={`rotate(${-90 + idx * 42} ${cx} ${cy})`}
              />
            </g>
          )
        })}
      </svg>
    )
  }

  if (clampedItems.length === 0) {
    const isMicro = fullGeom.size <= 40
    const isHeroEmpty = fullGeom.size >= 120
    const emptyTwoRing = computeActivityRingGeometry(fullGeom.size, isMicro ? 1 : 2)
    const outerR = isMicro ? Math.max(4, fullGeom.size / 2 - 3.4) : emptyTwoRing.radii[0]!
    const innerR = isMicro ? 0 : (emptyTwoRing.radii[1] ?? 0)
    const emptyStroke = isMicro ? 3.2 : Math.min(emptyTwoRing.strokeWidth * 0.72, 9.5)
    const dashHalf = isMicro ? Math.max(3, fullGeom.size * 0.11) : Math.max(5.5, fullGeom.size * 0.085)

    const emptySvg = (
      <svg
        data-slot="activity-rings"
        data-variant="full"
        data-state="empty"
        data-layers="0"
        data-size={fullGeom.size}
        width={fullGeom.size}
        height={fullGeom.size}
        viewBox={`0 0 ${fullGeom.size} ${fullGeom.size}`}
        role={ariaLabel ? 'img' : undefined}
        aria-label={ariaLabel}
        aria-hidden={ariaLabel ? undefined : true}
        className={joinClass('shrink-0 overflow-visible select-none', !isHeroEmpty && className)}
      >
        {/* Sleek smooth continuous concentric tracks (Apple/Linear style — zero bumpy gear dashes) */}
        <circle
          cx={cx}
          cy={cy}
          r={outerR}
          fill="none"
          stroke="var(--chart-track)"
          strokeOpacity={0.92}
          strokeWidth={emptyStroke}
        />
        {!isMicro && innerR >= 10 && (
          <circle
            cx={cx}
            cy={cy}
            r={innerR}
            fill="none"
            stroke="var(--chart-track)"
            strokeOpacity={0.55}
            strokeWidth={emptyStroke}
          />
        )}
        {/* Delicate 1px precision hairline guide */}
        <circle
          cx={cx}
          cy={cy}
          r={outerR}
          fill="none"
          stroke="var(--border-control)"
          strokeOpacity={0.42}
          strokeWidth={isMicro ? 0.9 : 1.1}
          strokeDasharray={isMicro ? '2.5 2.5' : '3 4'}
          strokeLinecap="butt"
        />
        {!(isHeroEmpty && centerReadout) && (
          <line
            x1={cx - dashHalf}
            y1={cy}
            x2={cx + dashHalf}
            y2={cy}
            stroke="var(--muted-foreground)"
            strokeOpacity={0.52}
            strokeWidth={isMicro ? 1.4 : 1.75}
            strokeLinecap="round"
          />
        )}
      </svg>
    )

    if (isHeroEmpty && centerReadout) {
      return (
        <div
          className={joinClass(
            'relative inline-flex shrink-0 flex-col items-center justify-center',
            className,
          )}
        >
          {emptySvg}
          <div
            data-slot="activity-ring-hero-readout"
            data-readout-placement="inside"
            className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center px-4 text-center"
          >
            <span className="font-mono text-2xl leading-none font-bold text-muted-foreground">
              —
            </span>
            {centerReadout.label && (
              <span className="mt-1 text-xs font-medium text-muted-foreground">
                {centerReadout.label}
              </span>
            )}
            {centerReadout.sublabel && (
              <span className="mt-0.5 text-[11px] text-muted-foreground/75">
                {centerReadout.sublabel}
              </span>
            )}
          </div>
        </div>
      )
    }

    return emptySvg
  }

  const isHeroFull = fullGeom.size >= 120
  const canEmbedFullHeroReadout = isHeroFull && fullGeom.innerHoleDiameter >= 112
  const fullCenterValue = activeItem
    ? activeItem.valueText ?? `${Math.round(Math.max(0, activeItem.percent))}${unit}`
    : centerReadout?.value ??
      (clampedItems.length === 1
        ? `${Math.round(Math.max(0, clampedItems[0]!.percent))}${unit}`
        : `${Math.round(
            clampedItems.reduce((sum, it) => sum + Math.max(0, it.percent), 0) /
              clampedItems.length,
          )}${unit}`)
  const fullCenterLabel = activeItem ? activeItem.label : centerReadout?.label

  return (
    <div
      className={joinClass(
        'inline-flex shrink-0 flex-col items-center justify-center',
        className,
      )}
    >
      <div className="relative inline-flex items-center justify-center">
        <svg
          data-slot="activity-rings"
          data-variant="full"
          data-layers={clampedItems.length}
          data-size={fullGeom.size}
          data-center-hole={Math.round(fullGeom.innerHoleDiameter)}
          data-can-show-center={canShowCenter ? 'true' : 'false'}
          width={fullGeom.size}
          height={fullGeom.size}
          viewBox={`0 0 ${fullGeom.size} ${fullGeom.size}`}
          role={ariaLabel ? 'img' : undefined}
          aria-label={ariaLabel}
          aria-hidden={ariaLabel ? undefined : true}
          onPointerLeave={interactive ? () => setHover(null) : undefined}
          className={joinClass(
            'shrink-0 overflow-visible select-none',
            muted && 'opacity-45 saturate-25',
          )}
        >
          {clampedItems.map((item, idx) => {
            const radius = fullGeom.radii[idx]!
            const color = resolveActivityRingColor(palette, idx, item.color)
            const { circumference, dashOffset, clampedPercent } = computeActivityRingDash(
              radius,
              item.percent,
            )
            const dimmed = activeHover !== null && activeHover !== idx
            const isActive = activeHover === idx
            const key = item.id ?? `${item.label}-${idx}`

            return (
              <g
                key={`${key}-${clampedItems.length}`}
                data-slot="activity-ring-layer"
                data-ring-index={idx}
                data-percent={Math.round(clampedPercent)}
                data-active={isActive ? 'true' : 'false'}
                data-dimmed={dimmed ? 'true' : 'false'}
                style={{ opacity: dimmed ? ACTIVITY_RING_DIM_OPACITY : 1 }}
                onPointerEnter={interactive ? () => setHover(idx) : undefined}
                className={joinClass(
                  'transition-opacity duration-150 motion-reduce:transition-none',
                  interactive && 'cursor-pointer',
                )}
              >
                <circle
                  cx={cx}
                  cy={cy}
                  r={radius}
                  fill="none"
                  stroke={color}
                  strokeOpacity={trackOpacity ?? 'var(--ring-track-opacity, 0.16)'}
                  strokeWidth={effectiveStroke}
                />
                {clampedPercent > 0 && (
                  <circle
                    data-slot="activity-ring-progress"
                    cx={cx}
                    cy={cy}
                    r={radius}
                    fill="none"
                    stroke={color}
                    strokeWidth={effectiveStroke}
                    strokeLinecap="round"
                    strokeDasharray={circumference}
                    strokeDashoffset={dashOffset}
                    transform={`rotate(-90 ${cx} ${cy})`}
                    className="transition-[stroke-dashoffset] duration-300 ease-out motion-reduce:transition-none"
                  />
                )}
              </g>
            )
          })}

          {!suppressBuiltInHoverText && canShowCenter && activeItem && (
            <g data-slot="activity-ring-center-readout" className="pointer-events-none">
              <text
                x={cx}
                y={cy}
                dominantBaseline="central"
                textAnchor="middle"
                fontSize={fullGeom.centerFontSize}
                fontWeight={700}
                className="fill-foreground font-mono tabular-nums"
              >
                {`${Math.round(Math.max(0, activeItem.percent))}%`}
              </text>
            </g>
          )}
        </svg>

        {!hideCenterReadout && renderCenter && (
          <div
            data-slot="activity-ring-custom-center"
            className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center text-center"
          >
            {renderCenter({
              activeIndex: activeHover,
              activeItem,
              variant: 'full',
              innerHoleDiameter: fullGeom.innerHoleDiameter,
            })}
          </div>
        )}

        {!hideCenterReadout && !renderCenter && isHeroFull && centerReadout && canEmbedFullHeroReadout && (
          <div
            data-slot="activity-ring-hero-readout"
            data-readout-placement="inside"
            className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center px-5 text-center"
          >
            {centerReadout.icon ? (
              <span className="mb-1 inline-flex items-center justify-center">
                {centerReadout.icon}
              </span>
            ) : null}
            <span className="font-mono text-2xl leading-none font-bold tracking-tight tabular-nums text-foreground">
              {fullCenterValue}
            </span>
            {fullCenterLabel && (
              <span className="mt-1 text-xs font-medium text-muted-foreground">
                {fullCenterLabel}
              </span>
            )}
            {centerReadout.sublabel && !activeItem && (
              <span className="mt-0.5 text-[11px] text-muted-foreground/80">
                {centerReadout.sublabel}
              </span>
            )}
          </div>
        )}
      </div>

      {!hideCenterReadout && !renderCenter && isHeroFull && centerReadout && !canEmbedFullHeroReadout && (
        <div
          data-slot="activity-ring-hero-readout"
          data-readout-placement="below"
          className="mt-3 flex flex-col items-center text-center"
        >
          {centerReadout.icon ? (
            <span className="mb-1 inline-flex items-center justify-center">
              {centerReadout.icon}
            </span>
          ) : null}
          <span className="font-mono text-2xl leading-none font-bold tracking-tight tabular-nums text-foreground">
            {fullCenterValue}
          </span>
          {fullCenterLabel && (
            <span className="mt-1 text-xs font-medium text-muted-foreground">
              {fullCenterLabel}
            </span>
          )}
          {centerReadout.sublabel && !activeItem && (
            <span className="mt-0.5 text-[11px] text-muted-foreground/80">
              {centerReadout.sublabel}
            </span>
          )}
        </div>
      )}
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 2. ActivityRingsColumn & DualActivityRingsPanel (Popover / Drawer Detail)  */
/* -------------------------------------------------------------------------- */

export interface ActivityRingsStatusLabels {
  ok?: string
  near?: string
  tripped?: string
  paused?: string
  empty?: string
}

const DEFAULT_RING_STATUS_LABELS: Required<ActivityRingsStatusLabels> = {
  ok: '正常',
  near: '接近上限',
  tripped: '已熔断',
  paused: '已暂停',
  empty: '未配置',
}

function renderRingStatusBadge(
  status: ActivityRingStatus,
  labels?: ActivityRingsStatusLabels,
): ReactNode {
  const merged = { ...DEFAULT_RING_STATUS_LABELS, ...labels }
  if (status === 'empty') {
    return (
      <span
        data-slot="activity-rings-status-badge"
        data-ring-status="empty"
        className="inline-flex shrink-0 items-center rounded-full bg-muted px-2 py-0.5 text-[11px] leading-tight font-medium text-muted-foreground"
      >
        {merged.empty}
      </span>
    )
  }
  if (status === 'paused') {
    return (
      <span
        data-slot="activity-rings-status-badge"
        data-ring-status="paused"
        className="inline-flex shrink-0 items-center gap-1 rounded-full border border-border bg-muted px-2 py-0.5 text-[11px] leading-tight font-medium text-muted-foreground"
      >
        <svg viewBox="0 0 8 8" aria-hidden="true" className="size-2 shrink-0 fill-current">
          <rect x="1.2" y="1" width="1.9" height="6" rx="0.6" />
          <rect x="4.9" y="1" width="1.9" height="6" rx="0.6" />
        </svg>
        {merged.paused}
      </span>
    )
  }
  if (status === 'tripped') {
    return (
      <span
        data-slot="activity-rings-status-badge"
        data-ring-status="tripped"
        className="inline-flex shrink-0 items-center gap-1 rounded-full bg-destructive/12 px-2 py-0.5 text-[11px] leading-tight font-medium text-destructive"
      >
        <span aria-hidden="true" className="size-1.5 rounded-full bg-destructive" />
        {merged.tripped}
      </span>
    )
  }
  if (status === 'near') {
    return (
      <span
        data-slot="activity-rings-status-badge"
        data-ring-status="near"
        className="inline-flex shrink-0 items-center gap-1 rounded-full border border-warning-border/70 bg-warning-bg px-2 py-0.5 text-[11px] leading-tight font-medium text-warning-foreground"
      >
        <span aria-hidden="true" className="size-1.5 rounded-full bg-gold-700" />
        {merged.near}
      </span>
    )
  }
  return (
    <span
      data-slot="activity-rings-status-badge"
      data-ring-status="ok"
      className="inline-flex shrink-0 items-center gap-1 rounded-full bg-success/12 px-2 py-0.5 text-[11px] leading-tight font-medium text-success"
    >
      <span aria-hidden="true" className="size-1.5 rounded-full bg-success" />
      {merged.ok}
    </span>
  )
}

function resolveSubCardToneClass(status: ActivityRingStatus, framed: boolean): string {
  if (!framed) return ''
  if (status === 'tripped') {
    return 'rounded-[var(--r-card,12px)] border border-destructive/45 bg-destructive/[0.05] p-3'
  }
  if (status === 'near') {
    return 'rounded-[var(--r-card,12px)] border border-warning-border/80 bg-warning-bg/65 p-3'
  }
  if (status === 'paused') {
    return 'rounded-[var(--r-card,12px)] border border-dashed border-border bg-muted/30 p-3'
  }
  return 'rounded-[var(--r-card,12px)] border border-border bg-muted/35 p-3'
}

export interface ActivityRingsGroupConfig {
  title: string
  /** Optional concise note; avoid redundant outer-to-inner window lists since the legend already explains each ring. */
  subtitle?: string
  items: readonly ActivityRingItem[]
  palette?: ActivityRingPalette
  /** Display shape for this group (inherits parent `variant` when omitted). */
  variant?: ActivityRingVariant
  /** Concise empty state title when `items` is empty. */
  emptyText?: string
  /** Optional secondary quiet description beneath `emptyText` (e.g. unlimited cap note). */
  emptyDescription?: string
  /** Optional subtle action element rendered in empty state (e.g. configure button). */
  emptyAction?: ReactNode
  /** Render zero-CLS pulsing skeleton for this dimension sub-card. */
  loading?: boolean
  /** Number of skeleton legend rows shown when `loading` is true (default `3`). */
  skeletonRows?: number
  /** Mark this quota dimension as paused / temporarily disabled. */
  paused?: boolean
  /** Explicit per-dimension status override; auto-derived from `items` (`>=100%` tripped, `>=85%` near, else ok). */
  status?: ActivityRingStatus
  /** Threshold for `'near'` warning state (default `85`). */
  nearThreshold?: number
  /** Threshold for `'tripped'` alert state (default `100`). */
  trippedThreshold?: number
  /** Localized labels for auto-rendered per-card status badges. */
  statusLabels?: ActivityRingsStatusLabels
  /** Custom trailing status badge override for this dimension sub-card. */
  statusBadge?: ReactNode
}

export interface ActivityRingsColumnProps extends ActivityRingsGroupConfig {
  /** Ring/Gauge diameter or width (default `92`). */
  size?: number
  /**
   * Layout orientation:
   * - `'auto'` (default): container-query responsive — stacks below 272px, switches to side-by-side row at `>=272px`.
   * - `'row'`: ring left + legend right.
   * - `'stack'`: centered ring on top + full-width legend below (ideal for 2-col popovers & narrow cards).
   */
  layout?: 'auto' | 'row' | 'stack'
  /** Render framed sub-card with status-tinted border/surface when near or tripped (default `false`; `true` inside DualActivityRingsPanel). */
  framed?: boolean
  /** Auto-render status badge in the top-right corner when `headerTrailing` is not set (default `false`; `true` inside DualActivityRingsPanel). */
  showStatusBadge?: boolean
  /** Optional trailing element shown top-right (overrides auto status badge, e.g. micro preview badge on stage cards). */
  headerTrailing?: ReactNode
  className?: string
}

/**
 * Interactive single-family Activity Rings block supporting Full Ring & Half Gauge,
 * bidirectional ring <-> legend spotlight, card-level status ownership, zero-CLS skeleton, and balanced empty state.
 */
export function ActivityRingsColumn({
  title,
  subtitle,
  items,
  palette = 'cool',
  variant = 'full',
  emptyText = '暂未设置',
  emptyDescription,
  emptyAction,
  loading = false,
  skeletonRows = 3,
  paused = false,
  status: explicitStatus,
  nearThreshold,
  trippedThreshold,
  statusLabels,
  statusBadge,
  size = 92,
  layout = 'auto',
  framed = false,
  showStatusBadge = false,
  headerTrailing,
  className,
}: Readonly<ActivityRingsColumnProps>) {
  const [hoveredIndex, setHoveredIndex] = useState<number | null>(null)
  const clampedItems = useMemo(() => items.slice(0, ACTIVITY_RING_MAX_LAYERS), [items])
  const effectiveNear = nearThreshold ?? ACTIVITY_RING_NEAR_THRESHOLD
  const effectiveTripped = trippedThreshold ?? ACTIVITY_RING_TRIPPED_THRESHOLD
  const resolvedStatus = useMemo(
    () =>
      resolveActivityRingStatus(clampedItems, {
        explicit: explicitStatus,
        paused,
        nearThreshold: effectiveNear,
        trippedThreshold: effectiveTripped,
      }),
    [clampedItems, explicitStatus, paused, effectiveNear, effectiveTripped],
  )

  const trailingNode = loading ? (
    showStatusBadge ? (
      <span
        aria-hidden="true"
        data-slot="activity-rings-status-skeleton"
        className="h-4.5 w-11 shrink-0 rounded-full bg-muted animate-pulse motion-reduce:animate-none"
      />
    ) : null
  ) : (
    headerTrailing ??
    statusBadge ??
    (showStatusBadge ? renderRingStatusBadge(resolvedStatus, statusLabels) : null)
  )

  const bodyLayoutClass =
    layout === 'stack'
      ? 'flex-col'
      : layout === 'row'
        ? 'flex-row'
        : 'flex-col @[272px]:flex-row'

  const safeSkeletonRows = Math.max(1, Math.min(5, skeletonRows))

  return (
    <div
      data-slot="activity-rings-column"
      data-variant={variant}
      data-ring-status={loading ? 'loading' : resolvedStatus}
      data-loading={loading ? 'true' : undefined}
      aria-busy={loading || undefined}
      onPointerLeave={() => setHoveredIndex(null)}
      className={joinClass(
        '@container flex min-w-0 flex-col gap-2.5',
        resolveSubCardToneClass(loading ? 'ok' : resolvedStatus, framed),
        className,
      )}
    >
      <div className="flex items-center justify-between gap-2">
        <div className="min-w-0">
          <p className="truncate text-xs font-semibold text-foreground">{title}</p>
          {subtitle && (
            <p className="truncate text-[11px] text-muted-foreground">{subtitle}</p>
          )}
        </div>
        {trailingNode}
      </div>

      {loading ? (
        <div
          data-slot="activity-rings-skeleton-body"
          className={joinClass('flex flex-1 items-center gap-3.5', bodyLayoutClass)}
        >
          <ActivityRings items={[]} variant={variant} loading size={size} />
          <div className="flex min-w-0 flex-1 flex-col justify-center gap-2 self-stretch">
            {Array.from({ length: safeSkeletonRows }).map((_, idx) => (
              <div
                key={idx}
                className="flex items-center justify-between gap-3 px-1.5 py-0.5 animate-pulse motion-reduce:animate-none"
              >
                <span className="inline-flex items-center gap-1.5">
                  <span className="size-2 shrink-0 rounded-full bg-muted-foreground/25" />
                  <span
                    className={joinClass(
                      'h-3 rounded bg-muted',
                      idx % 2 === 0 ? 'w-10' : 'w-8',
                    )}
                  />
                </span>
                <span
                  className={joinClass(
                    'h-3 rounded bg-muted/90',
                    idx === 0 ? 'w-16' : 'w-14',
                  )}
                />
              </div>
            ))}
          </div>
        </div>
      ) : clampedItems.length === 0 ? (
        <div
          data-slot="activity-rings-empty"
          className={joinClass(
            'flex flex-1 flex-col items-center justify-center gap-2 py-4 text-center',
            layout === 'row' && 'flex-row justify-start gap-4 px-2 py-3 text-left',
          )}
        >
          <ActivityRings
            items={[]}
            variant={variant}
            palette={palette}
            size={Math.min(size, 74)}
          />
          <div className="flex flex-col gap-0.5">
            <span className="text-xs font-medium text-muted-foreground">{emptyText}</span>
            {emptyDescription && (
              <span className="text-[11px] text-muted-foreground/75">{emptyDescription}</span>
            )}
            {emptyAction && <div className="mt-1.5">{emptyAction}</div>}
          </div>
        </div>
      ) : (
        <div className={joinClass('flex items-center gap-3.5', bodyLayoutClass)}>
          <ActivityRings
            items={clampedItems}
            variant={variant}
            palette={palette}
            size={size}
            interactive
            muted={resolvedStatus === 'paused'}
            hoveredIndex={hoveredIndex}
            onHoverIndexChange={setHoveredIndex}
          />
          <ul
            data-slot="activity-rings-legend"
            className="flex min-w-0 flex-1 flex-col gap-1 self-stretch justify-center"
          >
            {clampedItems.map((item, idx) => {
              const color = resolveActivityRingColor(palette, idx, item.color)
              const active = hoveredIndex === idx
              const dimmed = hoveredIndex !== null && hoveredIndex !== idx
              const key = item.id ?? `${item.label}-${idx}`
              const displayVal = item.valueText ?? `${Math.round(Math.max(0, item.percent))}%`
              const rowTripped = resolvedStatus !== 'paused' && item.percent >= effectiveTripped
              const rowNear =
                resolvedStatus !== 'paused' && !rowTripped && item.percent >= effectiveNear

              return (
                <li key={key}>
                  <button
                    type="button"
                    data-slot="activity-rings-legend-row"
                    data-ring-index={idx}
                    data-active={active ? 'true' : 'false'}
                    data-dimmed={dimmed ? 'true' : 'false'}
                    onPointerEnter={() => setHoveredIndex(idx)}
                    onFocus={() => setHoveredIndex(idx)}
                    onBlur={() => setHoveredIndex(null)}
                    style={{ opacity: dimmed ? ACTIVITY_RING_DIM_OPACITY : 1 }}
                    className={joinClass(
                      'flex w-full cursor-pointer items-center justify-between gap-2 rounded-md px-1.5 py-1 text-left text-xs transition-[background-color,opacity] duration-150 motion-reduce:transition-none focus-visible:ring-2 focus-visible:ring-focus-halo focus-visible:outline-none',
                      active ? 'bg-accent/80 text-foreground' : 'text-foreground hover:bg-accent/55',
                    )}
                  >
                    <span className="inline-flex min-w-0 items-center gap-1.5">
                      <span
                        aria-hidden="true"
                        className={joinClass(
                          'size-2 shrink-0 rounded-full',
                          resolvedStatus === 'paused' && 'opacity-50 saturate-25',
                        )}
                        style={{ backgroundColor: color }}
                      />
                      <span className="truncate font-medium">{item.label}</span>
                    </span>
                    <span
                      className={joinClass(
                        'shrink-0 font-mono text-[11px] tabular-nums',
                        rowTripped
                          ? 'font-semibold text-destructive'
                          : rowNear
                            ? 'font-semibold text-warning-foreground'
                            : 'text-muted-foreground',
                      )}
                    >
                      {displayVal}
                    </span>
                  </button>
                </li>
              )
            })}
          </ul>
        </div>
      )}
    </div>
  )
}

export interface DualActivityRingsPanelProps {
  primary: ActivityRingsGroupConfig
  secondary: ActivityRingsGroupConfig
  /** Display shape for both sub-cards: `'full'` (360-degree rings, default) or `'half'` (180-degree gauges). */
  variant?: ActivityRingVariant
  /** Diameter/width of each large interactive ring or half gauge (default `92`). */
  ringSize?: number
  /** Column layout orientation (default `'auto'` container-query responsive). */
  layout?: 'auto' | 'row' | 'stack'
  /** Render each dimension as an independent status-aware sub-card (default `true`). */
  framed?: boolean
  /** Auto-render per-dimension status badges in each sub-card's top-right corner (default `true`). */
  showStatusBadge?: boolean
  /** Show synchronized pulsing skeletons for both sub-cards (per-group `loading` overrides). */
  loading?: boolean
  /** Number of skeleton legend rows when `loading` is true (default `3`). */
  skeletonRows?: number
  /** Shared localized labels for per-card status badges (can also be set per group). */
  statusLabels?: ActivityRingsStatusLabels
  className?: string
}

/**
 * Dual concentric Activity Rings panel for Drawer quota tabs and Popover details:
 * pairs Cool (left) and Warm (right) sub-cards in either Full Ring or Half Gauge mode,
 * assigning status styling directly to the triggering dimension sub-card.
 */
export function DualActivityRingsPanel({
  primary,
  secondary,
  variant = 'full',
  ringSize = 92,
  layout = 'auto',
  framed = true,
  showStatusBadge = true,
  loading = false,
  skeletonRows = 3,
  statusLabels,
  className,
}: Readonly<DualActivityRingsPanelProps>) {
  return (
    <div
      data-slot="dual-activity-rings-panel"
      data-variant={variant}
      data-loading={loading ? 'true' : undefined}
      className={joinClass('grid grid-cols-1 gap-3 sm:grid-cols-2', className)}
    >
      <ActivityRingsColumn
        {...primary}
        variant={primary.variant ?? variant}
        palette={primary.palette ?? 'cool'}
        statusLabels={primary.statusLabels ?? statusLabels}
        loading={primary.loading ?? loading}
        skeletonRows={primary.skeletonRows ?? skeletonRows}
        size={ringSize}
        layout={layout}
        framed={framed}
        showStatusBadge={showStatusBadge}
      />
      <ActivityRingsColumn
        {...secondary}
        variant={secondary.variant ?? variant}
        palette={secondary.palette ?? 'warm'}
        statusLabels={secondary.statusLabels ?? statusLabels}
        loading={secondary.loading ?? loading}
        skeletonRows={secondary.skeletonRows ?? skeletonRows}
        size={ringSize}
        layout={layout}
        framed={framed}
        showStatusBadge={showStatusBadge}
      />
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 3. DualActivityRingsCell — Table Micro Rings + Safe-Bridge Hover Popover   */
/* -------------------------------------------------------------------------- */

export interface DualActivityRingsCellProps {
  /** Accessible label for the dual-ring trigger button (never uses native `title=`). */
  ariaLabel: string
  /** Display shape for trigger & popover rings: `'full'` (360-degree, default) or `'half'` (180-degree). */
  variant?: ActivityRingVariant
  /** Optional header title shown inside the hover popover. */
  popoverTitle?: string
  /** Optional monospace slug/subtitle shown under popover title. */
  popoverSubtitle?: string
  /** Optional trailing slot in popover header (status badges belong on individual dimension sub-cards by default). */
  statusBadge?: ReactNode
  /** Shared localized labels for per-dimension sub-card status badges. */
  statusLabels?: ActivityRingsStatusLabels
  primary: ActivityRingsGroupConfig
  secondary: ActivityRingsGroupConfig
  /** Micro trigger ring diameter/width in table cells (default `34`, recommended `32` or `34`). */
  triggerRingSize?: number
  /** Large interactive ring/gauge diameter inside the popover (default `86`). */
  popoverRingSize?: number
  /** Column layout inside the hover popover (default `'stack'` so legends never truncate). */
  popoverLayout?: 'auto' | 'row' | 'stack'
  /** Show the calibrated Squircle Status Tile on alerted micro rings (default `true`). */
  showStatusTile?: boolean
  /** Render pulsing skeleton micro rings in the table cell (disables popover until loaded). */
  loading?: boolean
  /** Keep micro rings interactive while rendering skeleton sub-cards inside the popover (for lazy detail fetch). */
  popoverLoading?: boolean
  /** Hover-intent enter delay in ms (default `120`). */
  enterDelayMs?: number
  /** Leave grace delay in ms before auto-closing when unpinned (default `200`). */
  leaveDelayMs?: number
  align?: 'start' | 'center' | 'end'
  side?: 'top' | 'bottom'
  className?: string
}

function renderMicroRingSlot(
  config: ActivityRingsGroupConfig,
  fallbackPalette: ActivityRingPalette,
  fallbackVariant: ActivityRingVariant,
  size: number,
  dimension: 'primary' | 'secondary',
  showStatusTile: boolean,
  loading = false,
) {
  const effectiveLoading = loading || Boolean(config.loading)
  const effectiveVariant = config.variant ?? fallbackVariant
  const status: ActivityRingStatus = effectiveLoading
    ? 'ok'
    : resolveActivityRingStatus(config.items, {
        explicit: config.status,
        paused: config.paused,
        nearThreshold: config.nearThreshold,
        trippedThreshold: config.trippedThreshold,
      })

  const ringNode = (
    <ActivityRingsGraphic
      items={config.items}
      variant={effectiveVariant}
      palette={config.palette ?? fallbackPalette}
      size={size}
      loading={effectiveLoading}
      muted={!effectiveLoading && status === 'paused'}
    />
  )

  if (!showStatusTile) {
    return (
      <span
        data-slot="ring-mini-slot"
        data-ring-dimension={dimension}
        data-ring-variant={effectiveVariant}
        data-ring-status={effectiveLoading ? 'loading' : status}
        className="relative inline-flex items-center justify-center p-0.5"
      >
        {ringNode}
      </span>
    )
  }

  return (
    <ActivityRingStatusTile
      status={status}
      size={size}
      variant={effectiveVariant}
      loading={effectiveLoading}
      dimension={dimension}
    >
      {ringNode}
    </ActivityRingStatusTile>
  )
}

/**
 * Restrained table quota cell + safe-bridge hover popover:
 * - Renders ONLY pure dual micro rings/gauges (`32-34px`) in the table cell (zero text, strictly zero native `title=`).
 * - Supports BoardUI-aligned `variant="full" | "half"` and the unified calibrated Squircle Status Tile.
 * - Hover opens a `pointer-events: auto` Radix Popover with an explicit hover bridge covering the trigger-to-popover
 *   gap and diagonal path, placing status badges directly on the corresponding dimension sub-cards.
 */
export function DualActivityRingsCell({
  ariaLabel,
  variant = 'full',
  popoverTitle,
  popoverSubtitle,
  statusBadge,
  statusLabels,
  primary,
  secondary,
  triggerRingSize = 34,
  popoverRingSize = 86,
  popoverLayout = 'stack',
  showStatusTile = true,
  loading = false,
  popoverLoading = false,
  enterDelayMs = 120,
  leaveDelayMs = 200,
  align = 'center',
  side = 'bottom',
  className,
}: Readonly<DualActivityRingsCellProps>) {
  const [open, setOpen] = useState(false)
  const [pinned, setPinned] = useState(false)
  const enterTimerRef = useRef<number | null>(null)
  const leaveTimerRef = useRef<number | null>(null)
  const triggerRef = useRef<HTMLButtonElement | null>(null)

  const clearTimers = useCallback(() => {
    if (enterTimerRef.current !== null) {
      window.clearTimeout(enterTimerRef.current)
      enterTimerRef.current = null
    }
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current)
      leaveTimerRef.current = null
    }
  }, [])

  useEffect(() => clearTimers, [clearTimers])

  const scheduleOpen = useCallback(() => {
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current)
      leaveTimerRef.current = null
    }
    if (open) return
    if (enterTimerRef.current !== null) return
    enterTimerRef.current = window.setTimeout(() => {
      enterTimerRef.current = null
      setOpen(true)
    }, enterDelayMs)
  }, [enterDelayMs, open])

  const scheduleClose = useCallback(() => {
    if (enterTimerRef.current !== null) {
      window.clearTimeout(enterTimerRef.current)
      enterTimerRef.current = null
    }
    if (pinned) return
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current)
    }
    leaveTimerRef.current = window.setTimeout(() => {
      leaveTimerRef.current = null
      setOpen(false)
    }, leaveDelayMs)
  }, [leaveDelayMs, pinned])

  const cancelClose = useCallback(() => {
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current)
      leaveTimerRef.current = null
    }
  }, [])

  if (loading) {
    return (
      <span
        data-slot="dual-rings-trigger"
        data-variant={variant}
        data-loading="true"
        role="status"
        aria-busy="true"
        aria-label={ariaLabel}
        className={joinClass(
          'touch-target-44 inline-flex cursor-wait items-center gap-1.5 rounded-lg p-1',
          className,
        )}
      >
        {renderMicroRingSlot(primary, 'cool', variant, triggerRingSize, 'primary', showStatusTile, true)}
        {renderMicroRingSlot(secondary, 'warm', variant, triggerRingSize, 'secondary', showStatusTile, true)}
      </span>
    )
  }

  return (
    <Popover.Root
      open={open}
      onOpenChange={(nextOpen) => {
        clearTimers()
        setOpen(nextOpen)
        if (!nextOpen) setPinned(false)
      }}
    >
      <Popover.Trigger asChild>
        <button
          ref={triggerRef}
          type="button"
          data-slot="dual-rings-trigger"
          data-variant={variant}
          aria-label={ariaLabel}
          aria-expanded={open}
          onPointerEnter={(e) => {
            if (e.pointerType === 'mouse') scheduleOpen()
          }}
          onPointerLeave={(e) => {
            if (e.pointerType === 'mouse') scheduleClose()
          }}
          onClick={(e) => {
            e.stopPropagation()
            clearTimers()
            if (open && pinned) {
              setPinned(false)
              setOpen(false)
            } else {
              setPinned(true)
              setOpen(true)
            }
          }}
          className={joinClass(
            'touch-target-44 inline-flex cursor-pointer items-center gap-1.5 rounded-lg p-1 outline-none transition-colors hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-focus-halo disabled:cursor-not-allowed disabled:opacity-40',
            className,
          )}
        >
          {renderMicroRingSlot(primary, 'cool', variant, triggerRingSize, 'primary', showStatusTile)}
          {renderMicroRingSlot(secondary, 'warm', variant, triggerRingSize, 'secondary', showStatusTile)}
        </button>
      </Popover.Trigger>

      <Popover.Portal>
        <Popover.Content
          data-slot="dual-rings-popover"
          side={side}
          align={align}
          sideOffset={8}
          collisionPadding={12}
          {...NON_INPUT_POPOVER_FOCUS_PROPS}
          onPointerEnter={cancelClose}
          onPointerLeave={(e) => {
            if (e.pointerType === 'mouse') scheduleClose()
          }}
          onPointerDownOutside={(event) => {
            if (triggerRef.current?.contains(event.target as Node)) {
              event.preventDefault()
            }
          }}
          className="console-popover-surface pointer-events-auto relative z-50 w-[min(500px,calc(100vw-2rem))] rounded-[var(--r-popover,14px)] border border-border bg-popover p-4 text-popover-foreground shadow-xl outline-none"
        >
          <span
            aria-hidden="true"
            data-slot="dual-rings-hover-bridge"
            onPointerEnter={cancelClose}
            className="pointer-events-auto absolute -inset-x-4 -top-4 h-5"
          />
          <span
            aria-hidden="true"
            onPointerEnter={cancelClose}
            className="pointer-events-auto absolute -inset-x-4 -bottom-4 h-5"
          />
          {renderSeamlessPopoverArrow()}

          {(popoverTitle || popoverSubtitle || statusBadge) && (
            <div className="mb-3 flex items-baseline justify-between gap-3 border-b border-border/70 pb-2.5">
              <div className="flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-0.5">
                {popoverTitle && (
                  <p className="truncate text-xs font-semibold text-foreground">{popoverTitle}</p>
                )}
                {popoverSubtitle && (
                  <p className="truncate font-mono text-[11px] text-muted-foreground">
                    {popoverSubtitle}
                  </p>
                )}
              </div>
              {statusBadge && <div className="shrink-0">{statusBadge}</div>}
            </div>
          )}

          <DualActivityRingsPanel
            primary={primary}
            secondary={secondary}
            variant={variant}
            ringSize={popoverRingSize}
            layout={popoverLayout}
            loading={popoverLoading}
            statusLabels={statusLabels}
          />
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}
