import {
  RiArrowRightUpLine,
  RiChatPrivateLine,
  RiKanbanView2,
  RiPulseLine,
  RiRadioButtonLine,
  RiShieldCheckLine,
  RiSlackLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
} from '@remixicon/react'
import type { CSSProperties, ReactNode } from 'react'
import { StatusPill } from '../../components/larry-ui'
import type { OverviewResponse, OverviewSignal, SignalHealth } from '../../lib/types'

export interface MossSignalMapProps {
  signals: readonly OverviewSignal[]
  hubs: OverviewResponse['hubs']
  onSelectStation: (station: OverviewSignal) => void
  onNavigateHub: (hub: 'tasks' | 'audit') => void
}

function strokeForHealth(health: SignalHealth): string {
  if (health === 'err') return 'var(--crimson)'
  if (health === 'warn') return 'var(--amber)'
  if (health === 'off') return 'var(--border)'
  return 'var(--border-control)'
}

function dotColorForHealth(health: SignalHealth): string {
  if (health === 'err') return 'var(--crimson)'
  if (health === 'warn') return 'var(--amber)'
  if (health === 'off') return 'var(--border-control)'
  return 'var(--moss)'
}

function stationIcon(id: string): ReactNode {
  if (id === 'slack') return <RiSlackLine className="size-3.5" aria-hidden="true" />
  if (id === 'plane-a') return <RiSparkling2Line className="size-3.5" aria-hidden="true" />
  if (id === 'plane-b') return <RiChatPrivateLine className="size-3.5" aria-hidden="true" />
  if (id === 'plane-c') return <RiTerminalBoxLine className="size-3.5" aria-hidden="true" />
  return <RiPulseLine className="size-3.5" aria-hidden="true" />
}

function stationIconBoxClass(health: SignalHealth): string {
  if (health === 'err') return 'border-crimson-border bg-crimson-soft text-crimson-ink'
  if (health === 'warn') return 'border-amber-border bg-amber-soft text-amber-ink'
  if (health === 'off') return 'border-border bg-surface-stage text-subtle opacity-65'
  return 'border-border bg-surface-stage text-muted-foreground'
}

/**
 * 45° Metro SignalMap connecting 5 live stations into 2 operational hubs.
 */
export function MossSignalMap({
  signals,
  hubs,
  onSelectStation,
  onNavigateHub,
}: Readonly<MossSignalMapProps>) {
  const rowHeight = 48
  const topOffset = 8
  const count = Math.max(signals.length, 1)
  const svgHeight = topOffset * 2 + rowHeight * count
  const trunkY = topOffset + ((count - 1) * rowHeight) / 2 + rowHeight / 2
  const bendX = 24
  const maxDy = Math.max(
    ...signals.map((_, idx) => Math.abs(trunkY - (topOffset + idx * rowHeight + rowHeight / 2))),
    0,
  )
  const mergeX = bendX + maxDy + 18
  const svgWidth = mergeX + 24
  const activeSignals = signals.filter((s) => s.health !== 'off')
  const hasWarn = activeSignals.some((s) => s.health === 'warn' || s.health === 'err')
  const okCount = activeSignals.filter((s) => s.health === 'ok').length
  const activeCount = activeSignals.length || signals.length

  return (
    <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5">
      <div className="mb-3 flex items-center justify-between gap-2">
        <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
          <RiRadioButtonLine className="size-4 text-primary" aria-hidden="true" />
          <span>信号线路</span>
        </h3>
        <StatusPill tone={hasWarn ? 'amber' : 'moss'} size="xs" dot mono>
          {okCount}/{activeCount} 正常
        </StatusPill>
      </div>

      <div className="flex flex-col gap-4 md:flex-row md:items-stretch md:gap-0">
        {/* Left: 5 Live Stations */}
        <ol className="m-0 flex list-none flex-col py-2 md:w-[272px] md:shrink-0">
          {signals.map((station) => (
            <li key={station.id} className="h-[48px]">
              <button
                type="button"
                onClick={() => onSelectStation(station)}
                className="flex h-full w-full cursor-pointer items-center gap-2.5 rounded-[var(--r-control)] px-2 text-left transition-colors duration-150 hover:bg-primary-soft/75"
              >
                <span
                  aria-hidden="true"
                  className={[
                    'relative inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] border',
                    stationIconBoxClass(station.health),
                  ].join(' ')}
                >
                  {stationIcon(station.id)}
                  <span
                    className="absolute -right-0.5 -bottom-0.5 size-2 rounded-full border-[1.5px] border-card"
                    style={{ backgroundColor: dotColorForHealth(station.health) }}
                  />
                </span>
                <span className="min-w-0 flex-1 leading-tight">
                  <span className="flex items-center gap-1.5 text-[13px] font-semibold text-foreground">
                    <span className="truncate">{station.name}</span>
                    {station.badge && (
                      <StatusPill
                        tone={
                          station.health === 'err'
                            ? 'crimson'
                            : station.health === 'off'
                              ? 'neutral'
                              : 'amber'
                        }
                        size="xs"
                      >
                        {station.badge}
                      </StatusPill>
                    )}
                  </span>
                  <span className="mt-0.5 block truncate text-[11.5px] text-muted-foreground">
                    {station.summary}
                  </span>
                </span>
              </button>
            </li>
          ))}
        </ol>

        {/* Right: 45° SVG Routing Trunk + Dual Hubs */}
        <div
          className="flex flex-1 items-center md:min-h-[var(--signal-h)]"
          style={{ '--signal-h': `${svgHeight}px` } as CSSProperties}
        >
          <div className="hidden h-[var(--signal-h)] min-w-[64px] flex-1 md:block">
            <svg
              className="pointer-events-none block h-full w-full"
              viewBox={`0 0 ${svgWidth} ${svgHeight}`}
              preserveAspectRatio="none"
              aria-hidden="true"
            >
              {signals.map((station, idx) => {
                const y = topOffset + idx * rowHeight + rowHeight / 2
                const dy = trunkY - y
                const d = `M 0 ${y} H ${bendX} l ${Math.abs(dy)} ${dy} H ${mergeX}`
                const isAlert = station.health === 'warn' || station.health === 'err'
                const isOff = station.health === 'off'
                return (
                  <path
                    key={station.id}
                    d={d}
                    fill="none"
                    stroke={strokeForHealth(station.health)}
                    strokeWidth={isAlert ? 2.5 : isOff ? 1.25 : 1.75}
                    strokeDasharray={isOff ? '4 4' : undefined}
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                )
              })}
              <path
                d={`M ${mergeX} ${trunkY} H ${svgWidth}`}
                fill="none"
                stroke={hasWarn ? 'var(--amber)' : 'var(--moss)'}
                strokeWidth="2.6"
                vectorEffect="non-scaling-stroke"
              />
              <circle
                cx={mergeX}
                cy={trunkY}
                r="3.5"
                fill={hasWarn ? 'var(--amber)' : 'var(--moss)'}
              />
            </svg>
          </div>

          <div className="grid w-full shrink-0 grid-cols-2 gap-3 md:flex md:w-auto md:items-center md:gap-3.5 md:pr-1">
            <button
              type="button"
              onClick={() => onNavigateHub('tasks')}
              className="group flex min-w-[122px] cursor-pointer flex-col items-center gap-1 rounded-[12px] border border-border-control bg-card px-4 py-3 text-center shadow-[var(--shadow-card)] transition-[transform,border-color,box-shadow] duration-150 delay-0 hover:-translate-y-0.5 hover:delay-[90ms] hover:border-primary hover:shadow-[var(--shadow-hover)]"
            >
              <span className="inline-flex items-center gap-1 text-xs font-semibold text-foreground">
                <RiKanbanView2 className="size-3.5 text-primary" aria-hidden="true" />
                <span>任务与成品</span>
                <RiArrowRightUpLine
                  className="size-3.5 text-muted-foreground transition-colors group-hover:text-primary"
                  aria-hidden="true"
                />
              </span>
              <span className="font-mono text-[24px] font-bold leading-tight text-foreground tabular-nums">
                {hubs.tasks_total}
              </span>
              <span className="text-[11px] text-muted-foreground">
                今日交付 {hubs.deliverables_today}
              </span>
            </button>

            <button
              type="button"
              onClick={() => onNavigateHub('audit')}
              className={[
                'group flex min-w-[122px] cursor-pointer flex-col items-center gap-1 rounded-[12px] border bg-card px-4 py-3 text-center shadow-[var(--shadow-card)] transition-[transform,border-color,box-shadow] duration-150 delay-0 hover:-translate-y-0.5 hover:delay-[90ms] hover:border-primary hover:shadow-[var(--shadow-hover)]',
                hubs.slack_pending_total > 0 ? 'border-amber' : 'border-border-control',
              ].join(' ')}
            >
              <span className="inline-flex items-center gap-1 text-xs font-semibold text-foreground">
                <RiShieldCheckLine
                  className={[
                    'size-3.5',
                    hubs.slack_pending_total > 0 ? 'text-amber' : 'text-moss',
                  ].join(' ')}
                  aria-hidden="true"
                />
                <span>安全审计</span>
                <RiArrowRightUpLine
                  className="size-3.5 text-muted-foreground transition-colors group-hover:text-primary"
                  aria-hidden="true"
                />
              </span>
              <span className="font-mono text-[24px] font-bold leading-tight text-foreground tabular-nums">
                {hubs.audit_total}
              </span>
              <span
                className={[
                  'text-[11px]',
                  hubs.slack_pending_total > 0
                    ? 'font-semibold text-amber-ink'
                    : 'text-muted-foreground',
                ].join(' ')}
              >
                {hubs.slack_pending_total > 0
                  ? `${hubs.slack_pending_total} 项待批`
                  : '全部放行'}
              </span>
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}
