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
  onSelectStation: (station: OverviewSignal) => void
  onNavigateHub: (hub: 'tasks' | 'audit') => void
}

function strokeForHealth(health: SignalHealth, highlighted: boolean): string {
  if (health === 'err') return 'var(--crimson)'
  if (health === 'warn') return 'var(--amber)'
  if (health === 'off') return 'var(--border)'
  return highlighted ? 'var(--primary)' : 'var(--moss)'
}

function dotClassForHealth(health: SignalHealth): string {
  if (health === 'err') return 'bg-crimson'
  if (health === 'warn') return 'bg-amber'
  if (health === 'off') return 'bg-subtle/60'
  return 'bg-moss'
}

function counterToneForHealth(health: SignalHealth): string {
  if (health === 'err') return 'text-crimson-ink'
  if (health === 'warn') return 'text-amber-ink'
  if (health === 'off') return 'text-subtle'
  return 'text-foreground'
}

function stationIcon(id: string): ReactNode {
  if (id === 'slack') return <RiSlackLine className="size-4" aria-hidden="true" />
  if (id === 'plane-a') return <CcMossIcon className="block size-4.5 shrink-0 select-none" />
  if (id === 'plane-b') return <RiTeamLine className="size-4" aria-hidden="true" />
  if (id === 'plane-c') return <RiTerminalBoxLine className="size-4" aria-hidden="true" />
  if (id === 'patrol') return <RiRadarLine className="size-4" aria-hidden="true" />
  return <RiPulseLine className="size-4" aria-hidden="true" />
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
  if (health === 'warn') return 'border-amber-border bg-amber-soft text-amber-ink'
  if (health === 'off') return 'border-border bg-surface-stage text-subtle opacity-60'
  return 'border-border bg-surface-stage text-foreground'
}

/**
 * Iconic 45-degree metro signal topology connecting live runtime nodes to dual operational hubs.
 */
export function MossSignalMap({
  signals,
  hubs,
  onSelectStation,
  onNavigateHub,
}: Readonly<MossSignalMapProps>) {
  const [hoveredStationId, setHoveredStationId] = useState<string | null>(null)

  const rowHeight = 46
  const topOffset = 6
  const count = Math.max(signals.length, 1)
  const svgHeight = topOffset * 2 + rowHeight * count
  const trunkY = topOffset + ((count - 1) * rowHeight) / 2 + rowHeight / 2
  const bendX = 32
  const maxDy = Math.max(
    ...signals.map((_, idx) => Math.abs(trunkY - (topOffset + idx * rowHeight + rowHeight / 2))),
    0,
  )
  const mergeX = bendX + maxDy + 24
  const svgWidth = mergeX + 44
  const activeSignals = signals.filter((s) => s.health !== 'off')
  const hasWarn = activeSignals.some((s) => s.health === 'warn' || s.health === 'err')
  const okCount = activeSignals.filter((s) => s.health === 'ok').length
  const activeCount = activeSignals.length || signals.length
  const trunkColor = hasWarn ? 'var(--amber)' : 'var(--moss)'

  return (
    <section
      aria-label="信号线路"
      data-slot="moss-signal-map"
      style={{ '--stagger-ms': '70ms' } as CSSProperties}
      className="larry-board-card-enter rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/50 motion-reduce:animate-none md:p-5"
    >
      <div className="mb-3 flex items-center justify-between gap-2">
        <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
          <RiRadarLine
            className="size-4 text-primary larry-icon-breathe motion-reduce:animate-none"
            aria-hidden="true"
          />
          <span>信号线路</span>
        </h3>
        <StatusPill tone={hasWarn ? 'amber' : 'moss'} size="xs" dot pulse={hasWarn} mono>
          {okCount}/{activeCount}
        </StatusPill>
      </div>

      <div className="flex flex-col gap-4 md:flex-row md:items-stretch md:gap-0">
        {/* Left: Compact Iconic Station Nodes (Zero Multi-Line Captions) */}
        <ol className="m-0 flex list-none flex-col py-1.5 md:w-[216px] md:shrink-0">
          {signals.map((station) => {
            const shortName = stationShortName(station)
            const counter = resolveStationCounter(station)
            const isAlert = station.health === 'warn' || station.health === 'err'
            const isOk = station.health === 'ok'
            const isHovered = hoveredStationId === station.id
            const isDimmed = hoveredStationId !== null && !isHovered
            const tip = [station.name, station.summary, station.time].filter(Boolean).join(' · ')

            return (
              <li key={station.id} className="h-[46px] py-0.5">
                <MossTooltip content={tip}>
                  <button
                    type="button"
                    aria-label={`${shortName} ${counter}`}
                    onMouseEnter={() => setHoveredStationId(station.id)}
                    onMouseLeave={() => setHoveredStationId(null)}
                    onFocus={() => setHoveredStationId(station.id)}
                    onBlur={() => setHoveredStationId(null)}
                    onClick={() => onSelectStation(station)}
                    style={{ opacity: isDimmed ? 0.5 : 1 }}
                    className={[
                      'group flex h-full w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control)] border px-2.5 text-left transition-[transform,background-color,border-color,opacity] duration-150 motion-reduce:transform-none',
                      isHovered
                        ? 'translate-x-0.5 border-primary-border/65 bg-primary-soft/65'
                        : isAlert
                          ? 'border-amber-border/60 bg-amber-soft/35 hover:border-amber-border'
                          : 'border-transparent bg-surface-stage/55 hover:border-border-control hover:bg-primary-soft/45',
                    ].join(' ')}
                  >
                    <span className="flex min-w-0 items-center gap-2.5">
                      <span
                        aria-hidden="true"
                        className={[
                          'relative inline-flex size-7.5 shrink-0 items-center justify-center rounded-[8px] border transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:scale-105 motion-reduce:transform-none',
                          stationIconBoxClass(station.health),
                        ].join(' ')}
                      >
                        {stationIcon(station.id)}
                        <span className="absolute -right-0.5 -bottom-0.5 flex size-2.5 items-center justify-center">
                          {isAlert && (
                            <span
                              className={[
                                'larry-dot-ping absolute inline-flex size-full rounded-full motion-reduce:hidden',
                                dotClassForHealth(station.health),
                              ].join(' ')}
                            />
                          )}
                          <span
                            className={[
                              'relative inline-flex size-2 rounded-full border-[1.5px] border-card',
                              dotClassForHealth(station.health),
                              isOk && 'dot-live motion-reduce:animate-none',
                            ]
                              .filter(Boolean)
                              .join(' ')}
                          />
                        </span>
                      </span>
                      <span className="truncate text-[13px] font-semibold text-foreground">
                        {shortName}
                      </span>
                    </span>

                    <span
                      className={[
                        'shrink-0 font-mono text-[17px] leading-none font-bold tabular-nums',
                        counterToneForHealth(station.health),
                      ].join(' ')}
                    >
                      {counter}
                    </span>
                  </button>
                </MossTooltip>
              </li>
            )
          })}
        </ol>

        {/* Right: Alive 45-Degree SVG Routing Bus + Dual Iconic Hubs */}
        <div
          className="flex flex-1 items-center md:min-h-[var(--signal-h)]"
          style={{ '--signal-h': `${svgHeight}px` } as CSSProperties}
        >
          <div className="hidden h-[var(--signal-h)] min-w-[68px] flex-1 md:block">
            <svg
              className="pointer-events-none block h-full w-full"
              viewBox={`0 0 ${svgWidth} ${svgHeight}`}
              preserveAspectRatio="none"
              aria-hidden="true"
            >
              {signals.map((station, idx) => {
                const y = topOffset + idx * rowHeight + rowHeight / 2
                const dy = trunkY - y
                const d = `M 3 ${y} H ${bendX} l ${Math.abs(dy)} ${dy} H ${mergeX}`
                const isAlert = station.health === 'warn' || station.health === 'err'
                const isOff = station.health === 'off'
                const isHighlighted = hoveredStationId === station.id
                const isDimmed = hoveredStationId !== null && !isHighlighted
                const strokeColor = strokeForHealth(station.health, isHighlighted)

                return (
                  <g
                    key={station.id}
                    style={{ opacity: isDimmed ? 0.25 : 1 }}
                    className="transition-opacity duration-150"
                  >
                    <path
                      d={d}
                      fill="none"
                      stroke={strokeColor}
                      strokeOpacity={isOff ? 0.55 : isAlert || isHighlighted ? 0.95 : 0.48}
                      strokeWidth={isHighlighted ? 2.6 : isAlert ? 2.25 : isOff ? 1.25 : 1.65}
                      strokeDasharray={isOff ? '4 4' : undefined}
                      strokeLinejoin="round"
                      vectorEffect="non-scaling-stroke"
                    />
                    {!isOff && (
                      <path
                        d={d}
                        fill="none"
                        stroke={strokeColor}
                        strokeOpacity={isAlert || isHighlighted ? 0.85 : 0.55}
                        strokeWidth={isAlert || isHighlighted ? 2.4 : 1.8}
                        strokeDasharray="2 10"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                        vectorEffect="non-scaling-stroke"
                        className="dot-live motion-reduce:hidden"
                      />
                    )}
                    <circle
                      cx={3}
                      cy={y}
                      r={isHighlighted || isAlert ? 3 : 2.2}
                      fill={isOff ? 'var(--border-control)' : strokeColor}
                      className={isAlert ? 'dot-live motion-reduce:animate-none' : undefined}
                    />
                  </g>
                )
              })}

              {/* Unified Output Trunk + Directional Arrowhead */}
              <path
                d={`M ${mergeX} ${trunkY} H ${svgWidth - 5}`}
                fill="none"
                stroke={trunkColor}
                strokeWidth="2.5"
                strokeLinecap="round"
                vectorEffect="non-scaling-stroke"
              />
              <path
                d={`M ${svgWidth - 9} ${trunkY - 4} L ${svgWidth - 3} ${trunkY} L ${svgWidth - 9} ${trunkY + 4}`}
                fill="none"
                stroke={trunkColor}
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                vectorEffect="non-scaling-stroke"
              />
              <circle
                cx={mergeX}
                cy={trunkY}
                r="7.5"
                fill={trunkColor}
                opacity="0.22"
                className="dot-live motion-reduce:hidden"
              />
              <circle cx={mergeX} cy={trunkY} r="3.6" fill={trunkColor} />
            </svg>
          </div>

          <div className="grid w-full shrink-0 grid-cols-2 gap-3 md:flex md:w-auto md:items-center md:gap-3 md:pr-1">
            <MossTooltip content={`任务总计 ${hubs.tasks_total} · 今日交付 ${hubs.deliverables_today}`}>
              <button
                type="button"
                aria-label={`任务 ${hubs.tasks_total}`}
                onClick={() => onNavigateHub('tasks')}
                className="group flex min-w-[118px] cursor-pointer flex-col items-center gap-1.5 rounded-[12px] border border-border-control bg-card px-4 py-3 text-center shadow-[var(--shadow-card)] transition-[transform,border-color,box-shadow] duration-150 delay-0 hover:delay-[90ms] hover:-translate-y-0.5 hover:border-primary hover:shadow-[var(--shadow-hover)] motion-reduce:transform-none"
              >
                <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                  <span className="relative inline-flex size-6 items-center justify-center rounded-[7px] border border-primary-border/60 bg-primary-soft text-primary-ink transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:scale-105 motion-reduce:transform-none">
                    <RiKanbanView2 className="size-3.5" aria-hidden="true" />
                    {hubs.deliverables_today > 0 && (
                      <span className="dot-live absolute -top-0.5 -right-0.5 size-2 rounded-full border-[1.5px] border-card bg-moss motion-reduce:animate-none" />
                    )}
                  </span>
                  <span>任务</span>
                  <RiArrowRightUpLine
                    className="size-3.5 text-muted-foreground transition-[transform,color] duration-150 delay-0 group-hover:delay-[90ms] group-hover:translate-x-0.5 group-hover:-translate-y-0.5 group-hover:text-primary motion-reduce:transform-none"
                    aria-hidden="true"
                  />
                </span>
                <span className="font-mono text-[26px] leading-none font-bold text-foreground tabular-nums">
                  {hubs.tasks_total}
                </span>
                <span className="inline-flex items-center gap-0.5 rounded-full bg-moss-soft px-2 py-0.5 font-mono text-[10.5px] font-semibold text-moss-ink tabular-nums">
                  <RiFlashlightLine className="size-3" aria-hidden="true" />
                  <span>+{hubs.deliverables_today}</span>
                </span>
              </button>
            </MossTooltip>

            <MossTooltip
              content={
                hubs.slack_pending_total > 0
                  ? `安全审计 ${hubs.audit_total} · ${hubs.slack_pending_total} 项待批`
                  : `安全审计 ${hubs.audit_total} · 无待批`
              }
            >
              <button
                type="button"
                aria-label={`审计 ${hubs.audit_total}`}
                onClick={() => onNavigateHub('audit')}
                className={[
                  'group flex min-w-[118px] cursor-pointer flex-col items-center gap-1.5 rounded-[12px] border bg-card px-4 py-3 text-center shadow-[var(--shadow-card)] transition-[transform,border-color,box-shadow] duration-150 delay-0 hover:delay-[90ms] hover:-translate-y-0.5 hover:border-primary hover:shadow-[var(--shadow-hover)] motion-reduce:transform-none',
                  hubs.slack_pending_total > 0
                    ? 'larry-alert-glow border-amber-border bg-gradient-to-b from-amber-soft/75 via-card to-card'
                    : 'border-border-control',
                ].join(' ')}
              >
                <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                  <span
                    className={[
                      'relative inline-flex size-6 items-center justify-center rounded-[7px] border transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:scale-105 motion-reduce:transform-none',
                      hubs.slack_pending_total > 0
                        ? 'border-amber-border bg-amber-soft text-amber-ink'
                        : 'border-moss-border/60 bg-moss-soft text-moss-ink',
                    ].join(' ')}
                  >
                    <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
                    {hubs.slack_pending_total > 0 && (
                      <span className="absolute -top-0.5 -right-0.5 flex size-2.5 items-center justify-center">
                        <span className="larry-dot-ping absolute inline-flex size-full rounded-full bg-amber motion-reduce:hidden" />
                        <span className="relative inline-flex size-2 rounded-full border-[1.5px] border-card bg-amber" />
                      </span>
                    )}
                  </span>
                  <span>审计</span>
                  <RiArrowRightUpLine
                    className="size-3.5 text-muted-foreground transition-[transform,color] duration-150 delay-0 group-hover:delay-[90ms] group-hover:translate-x-0.5 group-hover:-translate-y-0.5 group-hover:text-primary motion-reduce:transform-none"
                    aria-hidden="true"
                  />
                </span>
                <span className="font-mono text-[26px] leading-none font-bold text-foreground tabular-nums">
                  {hubs.audit_total}
                </span>
                {hubs.slack_pending_total > 0 ? (
                  <span className="inline-flex items-center gap-0.5 rounded-full border border-amber-border/70 bg-amber-soft px-2 py-0.5 font-mono text-[10.5px] font-semibold text-amber-ink tabular-nums">
                    <RiTimeLine className="size-3" aria-hidden="true" />
                    <span>{hubs.slack_pending_total}</span>
                  </span>
                ) : (
                  <span className="inline-flex size-5 items-center justify-center rounded-full bg-moss-soft text-moss-ink">
                    <RiCheckboxCircleLine className="size-3.5" aria-hidden="true" />
                  </span>
                )}
              </button>
            </MossTooltip>
          </div>
        </div>
      </div>
    </section>
  )
}
