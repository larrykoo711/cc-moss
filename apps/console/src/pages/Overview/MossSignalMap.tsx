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
import { useState, type CSSProperties, type ReactNode } from 'react'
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

function strokeForHealth(health: SignalHealth, highlighted: boolean): string {
  if (highlighted) return 'var(--primary)'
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

function resolveStationCounter(station: OverviewSignal): string {
  if (station.health === 'off') return '—'
  const cleaned = station.summary
    .replace(/\d{1,2}:\d{2}/g, ' ')
    .replace(/\b0-Token\b/gi, ' ')
  const match = cleaned.match(/\d+/)
  if (match) return match[0]
  if (station.id === 'slack' || station.id === 'plane-a') {
    return station.health === 'ok' ? '1' : '0'
  }
  return '0'
}

function stationIconBoxClass(health: SignalHealth): string {
  if (health === 'err') return 'border-crimson-border bg-crimson-soft text-crimson-ink'
  if (health === 'warn') return 'border-warning-border bg-warning-bg text-warning-foreground'
  if (health === 'off') return 'border-border bg-muted/60 text-muted-foreground opacity-65'
  return 'border-border/80 bg-card text-foreground'
}

const TILE_HEIGHT = 44
const TILE_GAP = 8
const SVG_WIDTH = 120

/**
 * Structured 3-column Bento Flow Hub connecting live signal channels through a
 * central Moss convergence rail into dual Tasks & Audit outcome cards.
 */
export function MossSignalMap({
  signals,
  hubs,
  passRatePct,
  onSelectStation,
  onNavigateHub,
}: Readonly<MossSignalMapProps>) {
  const [hoveredStationId, setHoveredStationId] = useState<string | null>(null)
  const [hoveredHub, setHoveredHub] = useState<'tasks' | 'audit' | null>(null)

  const count = Math.max(signals.length, 1)
  const svgHeight = count * TILE_HEIGHT + Math.max(0, count - 1) * TILE_GAP
  const centerX = SVG_WIDTH / 2
  const centerY = svgHeight / 2
  const topOutY = Math.round(svgHeight * 0.24)
  const botOutY = Math.round(svgHeight * 0.76)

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

  return (
    <section
      aria-label="信号线路"
      data-slot="moss-signal-map"
      style={{ '--stagger-ms': '70ms' } as CSSProperties}
      className="larry-board-card-enter rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] motion-reduce:animate-none"
    >
      <div className="mb-4 flex items-center justify-between gap-2">
        <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
          <RiRadarLine className="size-4 text-primary" aria-hidden="true" />
          <span>信号线路</span>
        </h3>
        <StatusPill tone={hasWarn ? 'amber' : 'moss'} size="xs" dot mono>
          {okCount}/{activeCount} 在线
        </StatusPill>
      </div>

      <div className="grid grid-cols-1 gap-4 md:grid-cols-[minmax(0,1.15fr)_minmax(76px,0.55fr)_minmax(0,1fr)] md:items-stretch md:gap-2">
        {/* Left column: 5 compact source channel tiles */}
        <ol className="m-0 flex list-none flex-col justify-between gap-2 p-0">
          {signals.map((station) => {
            const shortName = stationShortName(station)
            const counter = resolveStationCounter(station)
            const isWarn = station.health === 'warn'
            const isErr = station.health === 'err'
            const isHovered =
              hoveredStationId === station.id ||
              (hoveredHub !== null && station.target_hub === hoveredHub)
            const isDimmed =
              (hoveredStationId !== null && hoveredStationId !== station.id) ||
              (hoveredHub !== null && station.target_hub !== hoveredHub)
            const tip = [station.name, station.summary, station.time].filter(Boolean).join(' · ')

            return (
              <li key={station.id} className="h-[44px]">
                <MossTooltip content={tip}>
                  <button
                    type="button"
                    aria-label={`${shortName} ${counter}`}
                    onMouseEnter={() => setHoveredStationId(station.id)}
                    onMouseLeave={() => setHoveredStationId(null)}
                    onFocus={() => setHoveredStationId(station.id)}
                    onBlur={() => setHoveredStationId(null)}
                    onClick={() => onSelectStation(station)}
                    style={{ opacity: isDimmed ? 0.48 : 1 }}
                    className={[
                      'group flex h-full w-full cursor-pointer items-center justify-between gap-2.5 rounded-xl border px-3 text-left transition-[border-color,background-color,opacity] duration-200',
                      isHovered
                        ? 'border-primary-border/75 bg-primary-soft/50'
                        : isErr
                          ? 'border-crimson-border/70 bg-crimson-soft/45 hover:border-crimson-border'
                          : isWarn
                            ? 'border-warning-border bg-warning-bg/50 hover:border-warning'
                            : 'border-border/70 bg-muted/25 hover:border-border-control hover:bg-muted/50',
                    ].join(' ')}
                  >
                    <span className="flex min-w-0 items-center gap-2.5">
                      <span
                        aria-hidden="true"
                        className={[
                          'inline-flex size-6.5 shrink-0 items-center justify-center rounded-lg border transition-colors duration-200',
                          stationIconBoxClass(station.health),
                        ].join(' ')}
                      >
                        {stationIcon(station.id)}
                      </span>
                      <span className="truncate text-[12.5px] font-medium text-foreground">
                        {shortName}
                      </span>
                    </span>

                    <span className="inline-flex shrink-0 items-center gap-2">
                      <span
                        aria-hidden="true"
                        className={[
                          'size-1.5 shrink-0 rounded-full',
                          dotClassForHealth(station.health),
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
                  </button>
                </MossTooltip>
              </li>
            )
          })}
        </ol>

        {/* Center column: smooth Bezier convergence rail + Moss hub emblem */}
        <div
          className="relative hidden items-center justify-center md:flex"
          style={{ minHeight: `${svgHeight}px` }}
        >
          <svg
            className="pointer-events-none block h-full w-full"
            viewBox={`0 0 ${SVG_WIDTH} ${svgHeight}`}
            preserveAspectRatio="none"
            aria-hidden="true"
          >
            {/* Left inputs converging smoothly into center hub */}
            {signals.map((station, idx) => {
              const y = idx * (TILE_HEIGHT + TILE_GAP) + TILE_HEIGHT / 2
              const path = `M 2 ${y} C 32 ${y}, 30 ${centerY}, ${centerX} ${centerY}`
              const isOff = station.health === 'off'
              const isAlert = station.health === 'warn' || station.health === 'err'
              const isHighlighted =
                hoveredStationId === station.id ||
                (hoveredHub !== null && station.target_hub === hoveredHub)
              const isDimmed =
                (hoveredStationId !== null && hoveredStationId !== station.id) ||
                (hoveredHub !== null && station.target_hub !== hoveredHub)
              const stroke = strokeForHealth(station.health, isHighlighted)

              return (
                <g
                  key={station.id}
                  style={{ opacity: isDimmed ? 0.18 : 1 }}
                  className="transition-opacity duration-200"
                >
                  <path
                    d={path}
                    fill="none"
                    stroke={stroke}
                    strokeOpacity={isHighlighted ? 0.9 : isAlert ? 0.72 : isOff ? 0.35 : 0.36}
                    strokeWidth={isHighlighted ? 2 : 1.5}
                    strokeDasharray={isOff ? '3 4' : undefined}
                    strokeLinecap="round"
                    vectorEffect="non-scaling-stroke"
                  />
                  <circle
                    cx={2.5}
                    cy={y}
                    r={isHighlighted ? 2.5 : 1.8}
                    fill={stroke}
                    fillOpacity={isHighlighted ? 0.95 : isOff ? 0.4 : 0.65}
                  />
                </g>
              )
            })}

            {/* Center hub branching smoothly into Tasks (top) and Audit (bottom) */}
            <path
              d={`M ${centerX} ${centerY} C 90 ${centerY}, 88 ${topOutY}, ${SVG_WIDTH - 2} ${topOutY}`}
              fill="none"
              stroke={tasksBranchActive ? 'var(--status-info)' : 'var(--border-control)'}
              strokeOpacity={
                tasksBranchActive ? 0.9 : activeHubTarget === 'audit' ? 0.2 : 0.65
              }
              strokeWidth={tasksBranchActive ? 2 : 1.5}
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
              className="transition-opacity duration-200"
            />
            <circle
              cx={SVG_WIDTH - 2.5}
              cy={topOutY}
              r={tasksBranchActive ? 2.5 : 1.8}
              fill={tasksBranchActive ? 'var(--status-info)' : 'var(--border-control)'}
            />

            <path
              d={`M ${centerX} ${centerY} C 90 ${centerY}, 88 ${botOutY}, ${SVG_WIDTH - 2} ${botOutY}`}
              fill="none"
              stroke={
                auditBranchActive
                  ? hasPendingAudit
                    ? 'var(--status-warn)'
                    : 'var(--status-ok)'
                  : hasPendingAudit
                    ? 'var(--status-warn)'
                    : 'var(--border-control)'
              }
              strokeOpacity={
                auditBranchActive ? 0.9 : activeHubTarget === 'tasks' ? 0.2 : hasPendingAudit ? 0.7 : 0.65
              }
              strokeWidth={auditBranchActive ? 2 : 1.5}
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
              className="transition-opacity duration-200"
            />
            <circle
              cx={SVG_WIDTH - 2.5}
              cy={botOutY}
              r={auditBranchActive ? 2.5 : 1.8}
              fill={
                auditBranchActive
                  ? hasPendingAudit
                    ? 'var(--status-warn)'
                    : 'var(--status-ok)'
                  : hasPendingAudit
                    ? 'var(--status-warn)'
                    : 'var(--border-control)'
              }
            />
          </svg>

          {/* Sleek central Moss convergence node */}
          <span
            aria-hidden="true"
            className="pointer-events-none absolute left-1/2 top-1/2 flex size-8 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border border-border-control bg-card shadow-[var(--shadow-sm)]"
          >
            <CcMossIcon className="block size-4.5 shrink-0 select-none" />
          </span>
        </div>

        {/* Right column: 2 stacked full-height rich outcome cards */}
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 md:flex md:flex-col md:justify-between">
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
                'group flex flex-1 cursor-pointer flex-col justify-between gap-3 rounded-xl border p-3.5 text-left transition-[border-color,background-color,box-shadow] duration-200 hover:shadow-[var(--shadow-sm)]',
                tasksBranchActive
                  ? 'border-status-indigo-border bg-status-indigo-bg/35'
                  : 'border-border bg-surface-stage/55 hover:border-border-control hover:bg-card',
              ].join(' ')}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-2 text-xs font-semibold text-foreground">
                  <span className="inline-flex size-6.5 shrink-0 items-center justify-center rounded-lg border border-status-indigo-border/60 bg-status-indigo-bg text-status-indigo">
                    <RiKanbanView2 className="size-3.5" aria-hidden="true" />
                  </span>
                  <span>任务</span>
                </span>
                <RiArrowRightUpLine
                  className="size-4 text-muted-foreground transition-colors duration-200 group-hover:text-foreground"
                  aria-hidden="true"
                />
              </div>

              <div className="flex items-end justify-between gap-2">
                <span className="font-mono text-[28px] leading-none font-semibold tracking-tight text-foreground tabular-nums">
                  {hubs.tasks_total}
                </span>
                {hubs.deliverables_today > 0 ? (
                  <span className="inline-flex items-center gap-1 rounded-full border border-status-teal-border/60 bg-status-teal-bg px-2 py-0.5 font-mono text-[10.5px] font-medium text-status-teal tabular-nums">
                    <RiFlashlightLine className="size-3 shrink-0" aria-hidden="true" />
                    <span>今日 +{hubs.deliverables_today}</span>
                  </span>
                ) : hubs.tasks_total === 0 ? (
                  <span className="inline-flex items-center gap-1 rounded-full border border-status-teal-border/50 bg-status-teal-bg/75 px-2 py-0.5 text-[10.5px] font-medium text-status-teal">
                    <RiCheckboxCircleLine className="size-3 shrink-0" aria-hidden="true" />
                    <span>全部清空</span>
                  </span>
                ) : (
                  <span className="inline-flex items-center rounded-full border border-border bg-muted/60 px-2 py-0.5 font-mono text-[10.5px] font-medium text-muted-foreground tabular-nums">
                    今日 +0
                  </span>
                )}
              </div>
            </button>
          </MossTooltip>

          <MossTooltip
            content={
              hasPendingAudit
                ? `安全审计 ${hubs.audit_total} · ${hubs.slack_pending_total} 项待批`
                : `安全审计 ${hubs.audit_total} · 无待批`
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
                'group flex flex-1 cursor-pointer flex-col justify-between gap-3 rounded-xl border p-3.5 text-left transition-[border-color,background-color,box-shadow] duration-200 hover:shadow-[var(--shadow-sm)]',
                hasPendingAudit
                  ? 'border-warning-border bg-warning-bg/50 hover:border-warning'
                  : auditBranchActive
                    ? 'border-status-teal-border bg-status-teal-bg/35'
                    : 'border-border bg-surface-stage/55 hover:border-border-control hover:bg-card',
              ].join(' ')}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-2 text-xs font-semibold text-foreground">
                  <span
                    className={[
                      'inline-flex size-6.5 shrink-0 items-center justify-center rounded-lg border',
                      hasPendingAudit
                        ? 'border-warning-border bg-warning-bg text-warning-foreground'
                        : 'border-status-teal-border/60 bg-status-teal-bg text-status-teal',
                    ].join(' ')}
                  >
                    <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
                  </span>
                  <span>审计</span>
                </span>
                <RiArrowRightUpLine
                  className="size-4 text-muted-foreground transition-colors duration-200 group-hover:text-foreground"
                  aria-hidden="true"
                />
              </div>

              <div className="flex items-end justify-between gap-2">
                <span
                  className={[
                    'font-mono text-[28px] leading-none font-semibold tracking-tight tabular-nums',
                    hasPendingAudit ? 'text-warning-foreground' : 'text-foreground',
                  ].join(' ')}
                >
                  {hubs.audit_total}
                </span>
                {hasPendingAudit ? (
                  <span className="inline-flex items-center gap-1 rounded-full border border-warning-border bg-warning-bg px-2 py-0.5 font-mono text-[10.5px] font-medium text-warning-foreground tabular-nums">
                    <RiTimeLine className="size-3 shrink-0" aria-hidden="true" />
                    <span>{hubs.slack_pending_total} 项待批</span>
                  </span>
                ) : (
                  <span className="inline-flex items-center gap-1 rounded-full border border-status-teal-border/50 bg-status-teal-bg/75 px-2 py-0.5 font-mono text-[10.5px] font-medium text-status-teal tabular-nums">
                    <RiCheckboxCircleLine className="size-3 shrink-0" aria-hidden="true" />
                    <span>
                      {passRatePct !== undefined ? `放行率 ${passRatePct}%` : '无待批'}
                    </span>
                  </span>
                )}
              </div>
            </button>
          </MossTooltip>
        </div>
      </div>
    </section>
  )
}
