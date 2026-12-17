import {
  RiArrowRightUpLine,
  RiCheckboxCircleLine,
  RiFlashlightLine,
  RiKanbanView2,
  RiPulseLine,
  RiRadarLine,
  RiShieldCheckLine,
  RiSlackLine,
  RiTeamLine,
  RiTerminalBoxLine,
  RiTimeLine,
} from '@remixicon/react'
import {
  useEffect,
  useId,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { CcMossIcon } from '../../components/CcMossIcon'
import { MossTooltip, StatusPill } from '../../components/larry-ui'
import type { OverviewResponse, OverviewSignal, SignalHealth } from '../../lib/types'

export interface MossSignalMapProps {
  signals: readonly OverviewSignal[]
  hubs: OverviewResponse['hubs']
  passRatePct?: number
  onSelectStation: (station: OverviewSignal) => void
  onNavigateHub: (hub: 'tasks' | 'audit') => void
}

function usePrefersReducedMotion(): boolean {
  const [reduced, setReduced] = useState(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches
  })

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return
    const mql = window.matchMedia('(prefers-reduced-motion: reduce)')
    const onChange = (event: MediaQueryListEvent) => setReduced(event.matches)
    mql.addEventListener('change', onChange)
    return () => mql.removeEventListener('change', onChange)
  }, [])

  return reduced
}

function strokeForHealth(health: SignalHealth, highlighted: boolean): string {
  if (highlighted) return 'var(--brand-accent)'
  if (health === 'err') return 'var(--status-err)'
  if (health === 'warn') return 'var(--status-warn)'
  if (health === 'off') return 'var(--border-control)'
  return 'var(--status-ok)'
}

function dotClassForHealth(health: SignalHealth): string {
  if (health === 'err') return 'bg-crimson'
  if (health === 'warn') return 'bg-warning'
  if (health === 'off') return 'bg-muted-foreground/45'
  return 'bg-status-teal'
}

function counterToneForHealth(health: SignalHealth): string {
  if (health === 'err') return 'text-crimson-ink'
  if (health === 'warn') return 'text-warning-foreground'
  if (health === 'off') return 'text-muted-foreground'
  return 'text-foreground'
}

function stationIcon(id: string): ReactNode {
  if (id === 'slack') return <RiSlackLine className="size-3.5" aria-hidden="true" />
  if (id === 'plane-a') return <CcMossIcon className="block size-4 shrink-0 select-none" />
  if (id === 'plane-b') return <RiTeamLine className="size-3.5" aria-hidden="true" />
  if (id === 'plane-c') return <RiTerminalBoxLine className="size-3.5" aria-hidden="true" />
  if (id === 'patrol') return <RiRadarLine className="size-3.5" aria-hidden="true" />
  return <RiPulseLine className="size-3.5" aria-hidden="true" />
}

function stationShortName(station: OverviewSignal): string {
  if (station.id === 'slack') return 'Slack'
  if (station.id === 'plane-a') return '主对话'
  if (station.id === 'plane-b') return '群聊池'
  if (station.id === 'plane-c') return '工作台'
  if (station.id === 'patrol') return '巡检'
  return station.name.slice(0, 4)
}

function resolveStationCounter(station: OverviewSignal): { label: string; numeric: number } {
  if (station.health === 'off') return { label: '—', numeric: 0 }
  const cleaned = station.summary
    .replace(/\d{1,2}:\d{2}/g, ' ')
    .replace(/\b0-Token\b/gi, ' ')
  const match = cleaned.match(/\d+/)
  if (match) {
    const val = Number.parseInt(match[0], 10)
    return { label: match[0], numeric: Number.isFinite(val) ? val : 0 }
  }
  if (station.id === 'slack' || station.id === 'plane-a') {
    const okVal = station.health === 'ok' ? 1 : 0
    return { label: String(okVal), numeric: okVal }
  }
  return { label: '0', numeric: 0 }
}

function stationIconBoxClass(health: SignalHealth): string {
  if (health === 'err') return 'border-crimson-border bg-crimson-soft text-crimson-ink'
  if (health === 'warn') return 'border-warning-border bg-warning-bg text-warning-foreground'
  if (health === 'off') return 'border-border bg-muted/60 text-muted-foreground opacity-65'
  return 'border-status-teal-border/45 bg-status-teal-bg/55 text-status-teal'
}

/** Compact orbital readiness emblem inside the right-hand Tasks outcome card. */
function TaskReadinessRing({ active, tasksTotal }: Readonly<{ active: boolean; tasksTotal: number }>) {
  const isClear = tasksTotal === 0
  const ringColor = isClear ? 'var(--status-ok)' : 'var(--status-info)'
  const radius = 14
  const circ = Number((2 * Math.PI * radius).toFixed(2))
  const targetOffset = isClear ? 0 : Number((circ * 0.24).toFixed(2))

  return (
    <svg
      viewBox="0 0 44 44"
      className="size-[44px] shrink-0 overflow-visible"
      aria-hidden="true"
    >
      <circle
        cx="22"
        cy="22"
        r="19.5"
        fill="none"
        stroke={ringColor}
        strokeOpacity={active ? 0.52 : 0.3}
        strokeWidth="1.15"
        strokeDasharray="3 3.5"
        className="larry-orbit-cw"
      />
      <circle
        cx="22"
        cy="22"
        r={radius}
        fill="none"
        stroke={ringColor}
        strokeOpacity="0.16"
        strokeWidth="2.8"
      />
      <circle
        cx="22"
        cy="22"
        r={radius}
        fill="none"
        stroke={ringColor}
        strokeWidth="2.8"
        strokeLinecap="round"
        strokeDasharray={circ}
        strokeDashoffset={targetOffset}
        transform="rotate(-90 22 22)"
        className="larry-ring-draw"
        style={
          {
            '--ring-circ': String(circ),
            '--ring-target': String(targetOffset),
          } as CSSProperties
        }
      />
      {isClear ? (
        <path
          d="M 18.2 22.2 L 20.8 24.7 L 26.2 19.3"
          fill="none"
          stroke="var(--status-ok)"
          strokeWidth="1.9"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      ) : (
        <>
          <circle
            cx="22"
            cy="22"
            r="5"
            fill={ringColor}
            fillOpacity="0.22"
            className="larry-synapse-pulse"
          />
          <circle cx="22" cy="22" r="2.6" fill={ringColor} />
        </>
      )}
    </svg>
  )
}

/** 7-bar micro-activity histogram + radial pass-rate arc inside the Audit outcome card. */
function AuditTelemetryMicro({
  auditTotal,
  passRatePct,
  hasPending,
}: Readonly<{
  auditTotal: number
  passRatePct: number
  hasPending: boolean
}>) {
  const accent = hasPending ? 'var(--status-warn)' : 'var(--status-ok)'
  const clampedPass = Math.max(0, Math.min(100, passRatePct))
  const seed = Math.max(1, auditTotal)
  const barRatios =
    auditTotal > 0
      ? [0.42, 0.66, 0.54, 0.82, 0.7, 0.9, 0.78].map((base, idx) => {
          const jitter = ((seed * (idx + 3)) % 17) / 100
          return Math.min(1, Math.max(0.28, base - 0.08 + jitter))
        })
      : [0.16, 0.16, 0.16, 0.16, 0.16, 0.16, 0.16]

  const arcRadius = 11.5
  const arcCirc = Number((2 * Math.PI * arcRadius).toFixed(2))
  const arcOffset = Number((arcCirc * (1 - clampedPass / 100)).toFixed(2))

  return (
    <svg
      viewBox="0 0 78 34"
      className="h-[34px] w-[78px] shrink-0 overflow-visible"
      aria-hidden="true"
    >
      {/* 7-bar micro-activity histogram */}
      {barRatios.map((ratio, idx) => {
        const x = 1 + idx * 6.2
        const h = auditTotal > 0 ? Math.max(5, Math.round(ratio * 24)) : 3
        const y = 30 - h
        const isLast = idx === barRatios.length - 1
        return (
          <rect
            key={idx}
            x={Number(x.toFixed(1))}
            y={y}
            width="4.2"
            height={h}
            rx="1.6"
            fill={auditTotal > 0 ? accent : 'var(--border)'}
            fillOpacity={auditTotal > 0 ? (isLast ? 0.95 : 0.38 + idx * 0.08) : 0.75}
          />
        )
      })}

      {/* Mini pass-rate orbital arc */}
      <circle
        cx="62"
        cy="17"
        r={arcRadius}
        fill="none"
        stroke={accent}
        strokeOpacity="0.16"
        strokeWidth="2.6"
      />
      <circle
        cx="62"
        cy="17"
        r={arcRadius}
        fill="none"
        stroke={accent}
        strokeWidth="2.6"
        strokeLinecap="round"
        strokeDasharray={arcCirc}
        strokeDashoffset={arcOffset}
        transform="rotate(-90 62 17)"
        className="larry-ring-draw"
        style={
          {
            '--ring-circ': String(arcCirc),
            '--ring-target': String(arcOffset),
          } as CSSProperties
        }
      />
      <circle
        cx="62"
        cy="17"
        r="2.4"
        fill={accent}
        className="larry-synapse-pulse"
      />
    </svg>
  )
}

const TILE_HEIGHT = 48
const TILE_GAP = 10
const DEFAULT_STAGE_WIDTH = 240

/**
 * Living AI Neural Cortex Hub connecting sensory signal channels through an
 * animated central Moss brain orb into compact Tasks & Audit outcome cards.
 */
export function MossSignalMap({
  signals,
  hubs,
  passRatePct,
  onSelectStation,
  onNavigateHub,
}: Readonly<MossSignalMapProps>) {
  const uid = useId().replaceAll(':', '')
  const coreAuraId = `moss-core-aura-${uid}`
  const reducedMotion = usePrefersReducedMotion()

  const stageRef = useRef<HTMLDivElement | null>(null)
  const count = Math.max(signals.length, 1)
  const baseSvgHeight = count * TILE_HEIGHT + Math.max(0, count - 1) * TILE_GAP
  const [stageSize, setStageSize] = useState({ width: DEFAULT_STAGE_WIDTH, height: baseSvgHeight })
  const [hoveredStationId, setHoveredStationId] = useState<string | null>(null)
  const [hoveredHub, setHoveredHub] = useState<'tasks' | 'audit' | null>(null)

  useEffect(() => {
    const el = stageRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const update = () => {
      const rect = el.getBoundingClientRect()
      const nextW = Math.round(rect.width)
      const nextH = Math.round(rect.height)
      setStageSize((prev) => {
        const w = nextW >= 140 ? nextW : prev.width
        const h = nextH >= baseSvgHeight ? nextH : baseSvgHeight
        return prev.width === w && prev.height === h ? prev : { width: w, height: h }
      })
    }
    update()
    const observer = new ResizeObserver(update)
    observer.observe(el)
    return () => observer.disconnect()
  }, [baseSvgHeight])

  const stageWidth = stageSize.width
  const svgHeight = Math.max(baseSvgHeight, stageSize.height)
  const effectiveTileGap =
    count > 1 ? Math.max(TILE_GAP, (svgHeight - count * TILE_HEIGHT) / (count - 1)) : 0
  const centerX = Number((stageWidth / 2).toFixed(1))
  const centerY = Number((svgHeight / 2).toFixed(1))
  const topOutY = Number(((svgHeight - 12) / 4).toFixed(1))
  const botOutY = Number((svgHeight - topOutY).toFixed(1))

  const stationCounters = signals.map((s) => resolveStationCounter(s))
  const maxStationNumeric = Math.max(1, ...stationCounters.map((c) => c.numeric))

  const activeSignals = signals.filter((s) => s.health !== 'off')
  const hasWarn = activeSignals.some((s) => s.health === 'warn' || s.health === 'err')
  const okCount = activeSignals.filter((s) => s.health === 'ok').length
  const activeCount = activeSignals.length || signals.length

  const hoveredStation = hoveredStationId
    ? (signals.find((s) => s.id === hoveredStationId) ?? null)
    : null
  const activeHubTarget = hoveredHub ?? hoveredStation?.target_hub ?? null

  const tasksBranchActive = activeHubTarget === 'tasks'
  const auditBranchActive = activeHubTarget === 'audit'
  const hasPendingAudit = hubs.slack_pending_total > 0
  const effectivePassRate = Math.max(0, Math.min(100, Math.round(passRatePct ?? 100)))
  const blockRate = Math.max(0, 100 - effectivePassRate)

  const leftC1X = Number((stageWidth * 0.28).toFixed(1))
  const leftC2X = Number((stageWidth * 0.22).toFixed(1))
  const rightC1X = Number((stageWidth * 0.78).toFixed(1))
  const rightC2X = Number((stageWidth * 0.72).toFixed(1))

  const tasksPathD = `M ${centerX} ${centerY} C ${rightC1X} ${centerY}, ${rightC2X} ${topOutY}, ${stageWidth} ${topOutY}`
  const auditPathD = `M ${centerX} ${centerY} C ${rightC1X} ${centerY}, ${rightC2X} ${botOutY}, ${stageWidth} ${botOutY}`

  const tasksWireColor = tasksBranchActive
    ? 'var(--brand-accent)'
    : hubs.tasks_total > 0
      ? 'var(--status-info)'
      : 'var(--status-ok)'
  const auditWireColor = auditBranchActive
    ? hasPendingAudit
      ? 'var(--status-warn)'
      : 'var(--brand-accent)'
    : hasPendingAudit
      ? 'var(--status-warn)'
      : 'var(--status-ok)'

  return (
    <section
      aria-label="信号线路"
      data-slot="moss-signal-map"
      style={{ '--stagger-ms': '70ms' } as CSSProperties}
      className="larry-board-card-enter rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] sm:p-5 motion-reduce:animate-none"
    >
      <div className="mb-3.5 flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
            <RiRadarLine className="size-4 text-primary" aria-hidden="true" />
            <span>信号线路</span>
          </h3>
          <span className="hidden text-[11px] text-muted-foreground sm:inline">
            神经感知 · 实时路由
          </span>
        </div>
        <StatusPill tone={hasWarn ? 'amber' : 'moss'} size="xs" dot mono>
          {okCount}/{activeCount} 在线
        </StatusPill>
      </div>

      {/* Atmospheric telemetry stage with dot-matrix grid and central cortex aura */}
      <div className="larry-neural-grid relative overflow-hidden rounded-xl border border-border/60 bg-surface-stage/45 p-3.5 sm:p-4">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0"
          style={{
            background:
              'radial-gradient(circle at 50% 50%, color-mix(in srgb, var(--brand-accent) 11%, transparent) 0%, color-mix(in srgb, var(--status-ok) 5%, transparent) 42%, transparent 72%)',
          }}
        />

        <div className="relative grid grid-cols-1 gap-4 md:grid-cols-[minmax(158px,215px)_minmax(156px,1fr)_minmax(204px,265px)] md:items-stretch md:gap-0">
          {/* Left column: 5 tight sensory input pills */}
          <ol className="m-0 flex list-none flex-col justify-between gap-2.5 p-0">
            {signals.map((station, idx) => {
              const shortName = stationShortName(station)
              const { label: counter, numeric: numericCount } = stationCounters[idx]!
              const isOff = station.health === 'off'
              const isWarn = station.health === 'warn'
              const isErr = station.health === 'err'
              const isHovered =
                hoveredStationId === station.id ||
                (hoveredHub !== null && station.target_hub === hoveredHub)
              const isDimmed =
                (hoveredStationId !== null && hoveredStationId !== station.id) ||
                (hoveredHub !== null && station.target_hub !== hoveredHub)
              const tip = [station.name, station.summary, station.time].filter(Boolean).join(' · ')
              const barRatio = isOff
                ? 0
                : numericCount > 0
                  ? Math.max(0.24, Math.min(1, numericCount / maxStationNumeric))
                  : 0.16
              const barColor = strokeForHealth(station.health, isHovered)

              return (
                <li key={station.id} className="h-[48px]">
                  <MossTooltip content={tip}>
                    <button
                      type="button"
                      aria-label={`${shortName} ${counter}`}
                      onMouseEnter={() => setHoveredStationId(station.id)}
                      onMouseLeave={() => setHoveredStationId(null)}
                      onFocus={() => setHoveredStationId(station.id)}
                      onBlur={() => setHoveredStationId(null)}
                      onClick={() => onSelectStation(station)}
                      style={{ opacity: isDimmed ? 0.44 : 1 }}
                      className={[
                        'group relative flex h-full w-full cursor-pointer items-center justify-between gap-2 rounded-xl border bg-card/95 px-3 py-2 text-left shadow-[var(--shadow-sm)] transition-[border-color,background-color,box-shadow,opacity] duration-200',
                        isHovered
                          ? 'border-primary-border bg-primary-soft/45'
                          : isErr
                            ? 'border-crimson-border/75 bg-crimson-soft/40 hover:border-crimson-border'
                            : isWarn
                              ? 'border-warning-border bg-warning-bg/45 hover:border-warning'
                              : 'border-border/80 hover:border-border-control hover:bg-card',
                      ].join(' ')}
                    >
                      <span className="flex min-w-0 flex-1 items-center gap-2.5">
                        <span
                          aria-hidden="true"
                          className={[
                            'inline-flex size-[26px] shrink-0 items-center justify-center rounded-lg border transition-colors duration-200',
                            stationIconBoxClass(station.health),
                          ].join(' ')}
                        >
                          {stationIcon(station.id)}
                        </span>
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-[12px] leading-tight font-semibold text-foreground">
                            {shortName}
                          </span>
                          {/* Live micro-throughput bar */}
                          <span
                            aria-hidden="true"
                            className="mt-1 block h-[3px] w-full max-w-[82px] overflow-hidden rounded-full bg-muted"
                          >
                            <span
                              className="block h-full w-full origin-left rounded-full transition-transform duration-300 ease-out motion-reduce:transition-none"
                              style={{
                                transform: `scaleX(${barRatio.toFixed(2)})`,
                                backgroundColor: barColor,
                                opacity: numericCount > 0 || isHovered ? 0.92 : 0.48,
                              }}
                            />
                          </span>
                        </span>
                      </span>

                      <span className="inline-flex shrink-0 items-center gap-1.5">
                        <span
                          aria-hidden="true"
                          className={[
                            'size-1.5 shrink-0 rounded-full',
                            dotClassForHealth(station.health),
                            !isOff && (numericCount > 0 || isWarn) ? 'dot-live' : '',
                          ].join(' ')}
                        />
                        <span
                          className={[
                            'min-w-[1.25rem] text-right font-mono text-[15px] leading-none font-semibold tabular-nums',
                            counterToneForHealth(station.health),
                          ].join(' ')}
                        >
                          {counter}
                        </span>
                      </span>

                      {/* Right-edge terminal port dot */}
                      <span
                        aria-hidden="true"
                        className="pointer-events-none absolute top-1/2 -right-[4px] hidden size-[7px] -translate-y-1/2 rounded-full border-[1.5px] border-card md:block"
                        style={{ backgroundColor: barColor }}
                      />
                    </button>
                  </MossTooltip>
                </li>
              )
            })}
          </ol>

          {/* Center stage: Living AI Cortex Orb + dual-layer Bezier synaptic pathways */}
          <div
            ref={stageRef}
            className="relative hidden min-h-[270px] items-center justify-center md:flex"
            style={{ minHeight: `${baseSvgHeight}px` }}
          >
            <svg
              className="pointer-events-none absolute inset-0 block h-full w-full overflow-visible"
              viewBox={`0 0 ${stageWidth} ${svgHeight}`}
              aria-hidden="true"
            >
              <defs>
                <radialGradient id={coreAuraId} cx="50%" cy="50%" r="50%">
                  <stop offset="0%" stopColor="var(--brand-accent)" stopOpacity="0.24" />
                  <stop offset="55%" stopColor="var(--status-ok)" stopOpacity="0.1" />
                  <stop offset="100%" stopColor="var(--brand-accent)" stopOpacity="0" />
                </radialGradient>
              </defs>

              {/* Left sensory Bezier pathways flowing into the central AI Cortex */}
              {signals.map((station, idx) => {
                const y = Number((idx * (TILE_HEIGHT + effectiveTileGap) + TILE_HEIGHT / 2).toFixed(1))
                const pathD = `M 0 ${y} C ${leftC1X} ${y}, ${leftC2X} ${centerY}, ${centerX} ${centerY}`
                const isOff = station.health === 'off'
                const isAlert = station.health === 'warn' || station.health === 'err'
                const numericCount = stationCounters[idx]!.numeric
                const isHighlighted =
                  hoveredStationId === station.id ||
                  (hoveredHub !== null && station.target_hub === hoveredHub)
                const isDimmed =
                  (hoveredStationId !== null && hoveredStationId !== station.id) ||
                  (hoveredHub !== null && station.target_hub !== hoveredHub)
                const wireColor = strokeForHealth(station.health, isHighlighted)
                const isVivid = isHighlighted || numericCount > 0 || isAlert
                const dashClass = isHighlighted
                  ? 'larry-neural-dash-fast'
                  : isVivid
                    ? 'larry-neural-dash'
                    : 'larry-neural-dash-slow'
                const photonDur = isVivid ? 2.3 + idx * 0.28 : 3.5 + idx * 0.25
                const photonDelay = idx * 0.55

                return (
                  <g
                    key={station.id}
                    style={{ opacity: isDimmed ? 0.16 : 1 }}
                    className="transition-opacity duration-200"
                  >
                    {/* Base synaptic Bezier hairline */}
                    <path
                      d={pathD}
                      fill="none"
                      stroke={wireColor}
                      strokeOpacity={isHighlighted ? 0.85 : isAlert ? 0.65 : isOff ? 0.26 : 0.34}
                      strokeWidth={isHighlighted ? 2.2 : 1.5}
                      strokeDasharray={isOff ? '3 4' : undefined}
                      strokeLinecap="round"
                    />

                    {/* Flowing dashed energy rail */}
                    {!isOff && (
                      <path
                        d={pathD}
                        fill="none"
                        stroke={wireColor}
                        strokeOpacity={isHighlighted ? 0.95 : isVivid ? 0.75 : 0.36}
                        strokeWidth={isHighlighted ? 2.2 : isVivid ? 1.8 : 1.4}
                        strokeDasharray={isVivid ? '6 12' : '4 14'}
                        strokeLinecap="round"
                        className={dashClass}
                      />
                    )}

                    {/* Travelling photon data-packet orb */}
                    {!reducedMotion && !isOff && (
                      <g className="larry-neural-photon">
                        <circle
                          r={isVivid ? 6 : 4.2}
                          fill={wireColor}
                          fillOpacity={isVivid ? 0.24 : 0.15}
                        />
                        <circle
                          r={isVivid ? 2.8 : 2}
                          fill={wireColor}
                          fillOpacity={isVivid ? 0.96 : 0.72}
                        />
                        <animateMotion
                          dur={`${photonDur.toFixed(2)}s`}
                          begin={`${photonDelay.toFixed(2)}s`}
                          repeatCount="indefinite"
                          path={pathD}
                        />
                      </g>
                    )}
                  </g>
                )
              })}

              {/* Right motor Bezier pathway: Central Cortex -> Tasks */}
              <g
                style={{ opacity: activeHubTarget === 'audit' ? 0.18 : 1 }}
                className="transition-opacity duration-200"
              >
                <path
                  d={tasksPathD}
                  fill="none"
                  stroke={tasksWireColor}
                  strokeOpacity={tasksBranchActive ? 0.88 : 0.38}
                  strokeWidth={tasksBranchActive ? 2.2 : 1.5}
                  strokeLinecap="round"
                />
                <path
                  d={tasksPathD}
                  fill="none"
                  stroke={tasksWireColor}
                  strokeOpacity={tasksBranchActive ? 0.95 : 0.62}
                  strokeWidth={tasksBranchActive ? 2.2 : 1.7}
                  strokeDasharray="6 12"
                  strokeLinecap="round"
                  className={tasksBranchActive ? 'larry-neural-dash-fast' : 'larry-neural-dash'}
                />
                {!reducedMotion && (
                  <g className="larry-neural-photon">
                    <circle r="6" fill={tasksWireColor} fillOpacity="0.22" />
                    <circle r="2.8" fill={tasksWireColor} fillOpacity="0.95" />
                    <animateMotion dur="2.7s" begin="0.3s" repeatCount="indefinite" path={tasksPathD} />
                  </g>
                )}
              </g>

              {/* Right motor Bezier pathway: Central Cortex -> Audit */}
              <g
                style={{ opacity: activeHubTarget === 'tasks' ? 0.18 : 1 }}
                className="transition-opacity duration-200"
              >
                <path
                  d={auditPathD}
                  fill="none"
                  stroke={auditWireColor}
                  strokeOpacity={auditBranchActive ? 0.88 : hasPendingAudit ? 0.68 : 0.42}
                  strokeWidth={auditBranchActive ? 2.2 : 1.5}
                  strokeLinecap="round"
                />
                <path
                  d={auditPathD}
                  fill="none"
                  stroke={auditWireColor}
                  strokeOpacity={auditBranchActive ? 0.95 : 0.72}
                  strokeWidth={auditBranchActive ? 2.2 : 1.75}
                  strokeDasharray="6 12"
                  strokeLinecap="round"
                  className={auditBranchActive ? 'larry-neural-dash-fast' : 'larry-neural-dash'}
                />
                {!reducedMotion && (
                  <g className="larry-neural-photon">
                    <circle r="6.2" fill={auditWireColor} fillOpacity="0.24" />
                    <circle r="2.9" fill={auditWireColor} fillOpacity="0.96" />
                    <animateMotion dur="2.45s" begin="1.15s" repeatCount="indefinite" path={auditPathD} />
                  </g>
                )}
              </g>

              {/* Central Living AI Cortex Orb (82x82 precision SVG centerpiece) */}
              <g>
                {/* Breathing ambient radial aura */}
                <circle
                  cx={centerX}
                  cy={centerY}
                  r="46"
                  fill={`url(#${coreAuraId})`}
                  className="larry-core-aura"
                />

                {/* Outer rotating telemetry ring with 4 cardinal ticks */}
                <g className="larry-orbit-cw">
                  <circle cx={centerX} cy={centerY} r="41" fill="transparent" />
                  <circle
                    cx={centerX}
                    cy={centerY}
                    r="38"
                    fill="none"
                    stroke="var(--brand-accent)"
                    strokeOpacity="0.38"
                    strokeWidth="1.2"
                    strokeDasharray="2.5 5"
                  />
                  <line
                    x1={centerX}
                    y1={centerY - 41}
                    x2={centerX}
                    y2={centerY - 36.5}
                    stroke="var(--brand-accent)"
                    strokeOpacity="0.65"
                    strokeWidth="1.3"
                    strokeLinecap="round"
                  />
                  <line
                    x1={centerX}
                    y1={centerY + 36.5}
                    x2={centerX}
                    y2={centerY + 41}
                    stroke="var(--brand-accent)"
                    strokeOpacity="0.65"
                    strokeWidth="1.3"
                    strokeLinecap="round"
                  />
                  <line
                    x1={centerX - 41}
                    y1={centerY}
                    x2={centerX - 36.5}
                    y2={centerY}
                    stroke="var(--status-ok)"
                    strokeOpacity="0.65"
                    strokeWidth="1.3"
                    strokeLinecap="round"
                  />
                  <line
                    x1={centerX + 36.5}
                    y1={centerY}
                    x2={centerX + 41}
                    y2={centerY}
                    stroke="var(--status-ok)"
                    strokeOpacity="0.65"
                    strokeWidth="1.3"
                    strokeLinecap="round"
                  />
                </g>

                {/* Counter-rotating segmented inner neural arcs */}
                <g className="larry-orbit-ccw">
                  <circle cx={centerX} cy={centerY} r="31.5" fill="transparent" />
                  <circle
                    cx={centerX}
                    cy={centerY}
                    r="30"
                    fill="none"
                    stroke="var(--status-ok)"
                    strokeOpacity="0.72"
                    strokeWidth="1.9"
                    strokeLinecap="round"
                    strokeDasharray="46 143"
                  />
                  <circle
                    cx={centerX}
                    cy={centerY}
                    r="30"
                    fill="none"
                    stroke="var(--brand-accent)"
                    strokeOpacity="0.72"
                    strokeWidth="1.9"
                    strokeLinecap="round"
                    strokeDasharray="46 143"
                    strokeDashoffset="94.5"
                  />
                  <circle cx={centerX} cy={centerY - 30} r="2.2" fill="var(--status-ok)" />
                  <circle cx={centerX} cy={centerY + 30} r="2.2" fill="var(--brand-accent)" />
                </g>

                {/* Elevated circular core pedestal */}
                <circle
                  cx={centerX}
                  cy={centerY}
                  r="23"
                  fill="var(--card)"
                  stroke="var(--border-control)"
                  strokeWidth="1.2"
                />
              </g>
            </svg>

            {/* Centered Moss emblem seated inside the Cortex pedestal */}
            <span
              aria-hidden="true"
              className="pointer-events-none absolute top-1/2 left-1/2 flex size-[42px] -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-card shadow-[var(--shadow-sm)]"
            >
              <CcMossIcon className="block size-6 shrink-0 select-none" />
            </span>

            {/* Crisp status micro-pill tucked cleanly below the Brain Core */}
            <span
              data-slot="neural-cortex-badge"
              style={{ top: `${Math.round(centerY + 46)}px` }}
              className="pointer-events-none absolute left-1/2 -translate-x-1/2 rounded-full border border-border/85 bg-card/95 px-2.5 py-0.5 font-mono text-[10px] font-medium whitespace-nowrap text-muted-foreground shadow-[var(--shadow-sm)] tabular-nums"
            >
              神经中枢 · {okCount}/{activeCount}
            </span>
          </div>

          {/* Right column: 2 rich, compact, zero-void outcome cards */}
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 md:flex md:flex-col md:justify-between">
            {/* Output Card 1: Tasks Execution Hub */}
            <MossTooltip
              content={`任务总计 ${hubs.tasks_total} · 今日交付 ${hubs.deliverables_today}`}
            >
              <button
                type="button"
                aria-label={`任务 ${hubs.tasks_total}`}
                onMouseEnter={() => setHoveredHub('tasks')}
                onMouseLeave={() => setHoveredHub(null)}
                onFocus={() => setHoveredHub('tasks')}
                onBlur={() => setHoveredHub(null)}
                onClick={() => onNavigateHub('tasks')}
                className={[
                  'group relative flex flex-1 cursor-pointer flex-col justify-between gap-2 rounded-xl border bg-card/95 p-3 text-left shadow-[var(--shadow-sm)] transition-[border-color,background-color,box-shadow] duration-200 hover:shadow-[var(--shadow-hover)]',
                  tasksBranchActive
                    ? 'border-status-indigo-border bg-status-indigo-bg/30'
                    : 'border-border/85 hover:border-border-control hover:bg-card',
                ].join(' ')}
              >
                {/* Left terminal port dot */}
                <span
                  aria-hidden="true"
                  className="pointer-events-none absolute top-1/2 -left-[4px] hidden size-[7px] -translate-y-1/2 rounded-full border-[1.5px] border-card md:block"
                  style={{ backgroundColor: tasksWireColor }}
                />

                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex min-w-0 items-center gap-2 text-xs font-semibold text-foreground">
                    <span className="inline-flex size-[26px] shrink-0 items-center justify-center rounded-lg border border-status-indigo-border/60 bg-status-indigo-bg text-status-indigo">
                      <RiKanbanView2 className="size-3.5" aria-hidden="true" />
                    </span>
                    <span className="truncate">任务</span>
                  </span>
                  <span className="inline-flex shrink-0 items-center gap-1.5">
                    {hubs.tasks_total === 0 ? (
                      <span className="inline-flex items-center gap-1 rounded-full border border-status-teal-border/50 bg-status-teal-bg/80 px-2 py-0.5 text-[10px] font-medium text-status-teal">
                        <RiCheckboxCircleLine className="size-2.5 shrink-0" aria-hidden="true" />
                        <span>全部清空</span>
                      </span>
                    ) : (
                      <span className="inline-flex items-center gap-1 rounded-full border border-status-indigo-border/55 bg-status-indigo-bg/80 px-2 py-0.5 text-[10px] font-medium text-status-indigo">
                        <RiFlashlightLine className="size-2.5 shrink-0" aria-hidden="true" />
                        <span>运行中</span>
                      </span>
                    )}
                    <RiArrowRightUpLine
                      className="size-3.5 text-muted-foreground transition-colors duration-200 group-hover:text-foreground"
                      aria-hidden="true"
                    />
                  </span>
                </div>

                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono text-[28px] leading-none font-semibold tracking-tight text-foreground tabular-nums">
                    {hubs.tasks_total}
                  </span>
                  <TaskReadinessRing active={tasksBranchActive} tasksTotal={hubs.tasks_total} />
                </div>

                <div className="flex items-center justify-between gap-2 border-t border-border/50 pt-2 font-mono text-[10.5px] text-muted-foreground tabular-nums">
                  <span>今日新增 +{hubs.deliverables_today}</span>
                  <span>{hubs.tasks_total === 0 ? '队列状态 畅通' : '执行中枢 活跃'}</span>
                </div>
              </button>
            </MossTooltip>

            {/* Output Card 2: Security Audit Guardrail */}
            <MossTooltip
              content={
                hasPendingAudit
                  ? `安全审计 ${hubs.audit_total} · ${hubs.slack_pending_total} 项待批`
                  : `安全审计 ${hubs.audit_total} · 放行率 ${effectivePassRate}%`
              }
            >
              <button
                type="button"
                aria-label={`审计 ${hubs.audit_total}`}
                onMouseEnter={() => setHoveredHub('audit')}
                onMouseLeave={() => setHoveredHub(null)}
                onFocus={() => setHoveredHub('audit')}
                onBlur={() => setHoveredHub(null)}
                onClick={() => onNavigateHub('audit')}
                className={[
                  'group relative flex flex-1 cursor-pointer flex-col justify-between gap-2 rounded-xl border bg-card/95 p-3 text-left shadow-[var(--shadow-sm)] transition-[border-color,background-color,box-shadow] duration-200 hover:shadow-[var(--shadow-hover)]',
                  hasPendingAudit
                    ? 'border-warning-border bg-warning-bg/50 hover:border-warning'
                    : auditBranchActive
                      ? 'border-status-teal-border bg-status-teal-bg/30'
                      : 'border-border/85 hover:border-border-control hover:bg-card',
                ].join(' ')}
              >
                {/* Left terminal port dot */}
                <span
                  aria-hidden="true"
                  className="pointer-events-none absolute top-1/2 -left-[4px] hidden size-[7px] -translate-y-1/2 rounded-full border-[1.5px] border-card md:block"
                  style={{ backgroundColor: auditWireColor }}
                />

                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex min-w-0 items-center gap-2 text-xs font-semibold text-foreground">
                    <span
                      className={[
                        'inline-flex size-[26px] shrink-0 items-center justify-center rounded-lg border',
                        hasPendingAudit
                          ? 'border-warning-border bg-warning-bg text-warning-foreground'
                          : 'border-status-teal-border/60 bg-status-teal-bg text-status-teal',
                      ].join(' ')}
                    >
                      <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
                    </span>
                    <span className="truncate">审计</span>
                  </span>
                  <span className="inline-flex shrink-0 items-center gap-1.5">
                    {hasPendingAudit ? (
                      <span className="inline-flex items-center gap-1 rounded-full border border-warning-border bg-warning-bg px-2 py-0.5 font-mono text-[10px] font-medium text-warning-foreground tabular-nums">
                        <RiTimeLine className="size-2.5 shrink-0" aria-hidden="true" />
                        <span>{hubs.slack_pending_total} 项待批</span>
                      </span>
                    ) : (
                      <span className="inline-flex items-center gap-1 rounded-full border border-status-teal-border/50 bg-status-teal-bg/80 px-2 py-0.5 font-mono text-[10px] font-medium text-status-teal tabular-nums">
                        <RiCheckboxCircleLine className="size-2.5 shrink-0" aria-hidden="true" />
                        <span>放行率 {effectivePassRate}%</span>
                      </span>
                    )}
                    <RiArrowRightUpLine
                      className="size-3.5 text-muted-foreground transition-colors duration-200 group-hover:text-foreground"
                      aria-hidden="true"
                    />
                  </span>
                </div>

                <div className="flex items-center justify-between gap-2">
                  <span
                    className={[
                      'font-mono text-[28px] leading-none font-semibold tracking-tight tabular-nums',
                      hasPendingAudit ? 'text-warning-foreground' : 'text-foreground',
                    ].join(' ')}
                  >
                    {hubs.audit_total}
                  </span>
                  <AuditTelemetryMicro
                    auditTotal={hubs.audit_total}
                    passRatePct={effectivePassRate}
                    hasPending={hasPendingAudit}
                  />
                </div>

                {/* Bottom pass/block ratio hairline bar */}
                <div className="space-y-1 border-t border-border/50 pt-2">
                  <div
                    aria-hidden="true"
                    className="flex h-1.5 w-full overflow-hidden rounded-full bg-muted"
                  >
                    <span
                      className="block h-full first:rounded-l-full last:rounded-r-full"
                      style={{
                        width: `${effectivePassRate}%`,
                        backgroundColor: 'var(--status-ok)',
                      }}
                    />
                    {blockRate > 0 && (
                      <span
                        className="block h-full last:rounded-r-full"
                        style={{
                          width: `${blockRate}%`,
                          backgroundColor: hasPendingAudit
                            ? 'var(--status-warn)'
                            : 'var(--status-err)',
                        }}
                      />
                    )}
                  </div>
                  <div className="flex items-center justify-between font-mono text-[10px] leading-none text-muted-foreground tabular-nums">
                    <span>放行 {effectivePassRate}%</span>
                    <span>
                      {hasPendingAudit ? `待批 ${hubs.slack_pending_total}` : `拦截 ${blockRate}%`}
                    </span>
                  </div>
                </div>
              </button>
            </MossTooltip>
          </div>
        </div>
      </div>
    </section>
  )
}
