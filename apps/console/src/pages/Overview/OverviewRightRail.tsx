import {
  RiArrowRightSLine,
  RiArrowRightUpLine,
  RiCheckDoubleLine,
  RiDatabase2Line,
  RiEyeLine,
  RiInbox2Line,
  RiKanbanView2,
  RiPlayCircleLine,
  RiPulseLine,
  RiShieldCheckLine,
} from '@remixicon/react'
import { useMemo, useState, type CSSProperties } from 'react'
import { ErrorBoundary } from '../../components/ErrorBoundary'
import { MossTooltip, StatusPill } from '../../components/larry-ui'
import type { OverviewResponse } from '../../lib/types'

export interface OverviewRightRailProps {
  data: OverviewResponse
  onNavigate: (href: string) => void
}

interface RingMetaItem {
  id: string
  label: string
  percent: number
  valueText: string
  color: string
  href: string
  tooltip: string
  icon: typeof RiKanbanView2
}

interface TodoTileSpec {
  key: 'backlog' | 'doing' | 'review' | 'done'
  label: string
  value: number
  color: string
  icon: typeof RiInbox2Line
}

const RING_COLORS = {
  tasks: 'var(--status-ok)',
  security: 'var(--status-info)',
  memory: 'var(--brand-accent)',
} as const

const TODO_COLORS = {
  backlog: 'var(--status-slate)',
  doing: 'var(--status-info)',
  review: 'var(--status-warn)',
  done: 'var(--status-ok)',
} as const

const RING_SIZE = 156
const RING_STROKE = 7.2
const RING_RADII = [63, 51.5, 40] as const

interface DialTick {
  x1: number
  y1: number
  x2: number
  y2: number
  major: boolean
}

const DIAL_TICKS: readonly DialTick[] = Array.from({ length: 60 }, (_, idx) => {
  const cx = RING_SIZE / 2
  const cy = RING_SIZE / 2
  const major = idx % 5 === 0
  const rInner = major ? 70.5 : 72
  const rOuter = major ? 75.5 : 74.8
  const rad = ((idx * 6 - 90) * Math.PI) / 180
  const cos = Math.cos(rad)
  const sin = Math.sin(rad)
  return {
    x1: Number((cx + rInner * cos).toFixed(2)),
    y1: Number((cy + rInner * sin).toFixed(2)),
    x2: Number((cx + rOuter * cos).toFixed(2)),
    y2: Number((cy + rOuter * sin).toFixed(2)),
    major,
  }
})

function OrbitalReadyEmblem() {
  return (
    <svg
      viewBox="0 0 44 44"
      className="size-[44px] shrink-0 overflow-visible"
      aria-hidden="true"
    >
      <circle
        cx="22"
        cy="22"
        r="20"
        fill="var(--status-ok)"
        fillOpacity="0.09"
        className="larry-core-aura"
      />
      <g className="larry-orbit-cw">
        <circle cx="22" cy="22" r="19.5" fill="transparent" />
        <circle
          cx="22"
          cy="22"
          r="19"
          fill="none"
          stroke="var(--status-ok)"
          strokeOpacity="0.45"
          strokeWidth="1.2"
          strokeDasharray="2.5 3.5"
        />
      </g>
      <g className="larry-orbit-ccw">
        <circle cx="22" cy="22" r="14.5" fill="transparent" />
        <circle
          cx="22"
          cy="22"
          r="14.2"
          fill="none"
          stroke="var(--status-ok)"
          strokeOpacity="0.68"
          strokeWidth="1.45"
          strokeLinecap="round"
          strokeDasharray="19 25 12 33"
        />
        <circle cx="22" cy="7.8" r="1.7" fill="var(--status-ok)" />
      </g>
      <path
        d="M 22 13.8 L 28.4 16.5 V 21.6 C 28.4 25.8 25.6 28.7 22 30.1 C 18.4 28.7 15.6 25.8 15.6 21.6 V 16.5 Z"
        fill="var(--card)"
        stroke="var(--status-ok)"
        strokeWidth="1.45"
        strokeLinejoin="round"
      />
      <path
        d="M 19.2 21.8 L 21.2 23.8 L 25 19.8"
        fill="none"
        stroke="var(--status-ok)"
        strokeWidth="1.75"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function CenteredActivityRings({
  rings,
  avgScore,
  hoveredIndex,
  onHoverChange,
}: Readonly<{
  rings: readonly RingMetaItem[]
  avgScore: number
  hoveredIndex: number | null
  onHoverChange: (index: number | null) => void
}>) {
  const cx = RING_SIZE / 2
  const cy = RING_SIZE / 2
  const activeRing =
    hoveredIndex !== null && hoveredIndex >= 0 && hoveredIndex < rings.length
      ? rings[hoveredIndex]!
      : null

  return (
    <div
      data-slot="activity-rings"
      className="relative inline-flex shrink-0 items-center justify-center select-none"
      onPointerLeave={() => onHoverChange(null)}
    >
      <svg
        width={RING_SIZE}
        height={RING_SIZE}
        viewBox={`0 0 ${RING_SIZE} ${RING_SIZE}`}
        role="img"
        aria-label={`运行环综合得分 ${avgScore}%`}
        className="shrink-0 overflow-visible"
      >
        {/* 60-tick precision radial cockpit dial */}
        <g aria-hidden="true">
          {DIAL_TICKS.map((tick, idx) => (
            <line
              key={idx}
              x1={tick.x1}
              y1={tick.y1}
              x2={tick.x2}
              y2={tick.y2}
              stroke={tick.major ? 'var(--border-control)' : 'var(--border)'}
              strokeOpacity={tick.major ? 0.72 : 0.65}
              strokeWidth={tick.major ? 1.2 : 0.85}
              strokeLinecap="round"
            />
          ))}
        </g>

        {/* Subtle inner orbital hairline framing the numeric readout */}
        <circle
          cx={cx}
          cy={cy}
          r={31.5}
          fill="none"
          stroke="var(--border-control)"
          strokeOpacity={0.42}
          strokeWidth={1}
          strokeDasharray="2 3.5"
          className="larry-orbit-slow"
        />

        {rings.map((ring, idx) => {
          const radius = RING_RADII[idx] ?? 40
          const clamped = Math.max(0, Math.min(100, ring.percent))
          const circumference = Number((2 * Math.PI * radius).toFixed(2))
          const dashOffset = Number((circumference * (1 - clamped / 100)).toFixed(2))
          const isDimmed = hoveredIndex !== null && hoveredIndex !== idx
          const endDeg = clamped >= 100 ? -90 : (clamped / 100) * 360 - 90
          const endRad = (endDeg * Math.PI) / 180
          const beaconX = Number((cx + radius * Math.cos(endRad)).toFixed(2))
          const beaconY = Number((cy + radius * Math.sin(endRad)).toFixed(2))

          return (
            <g
              key={ring.id}
              data-slot="activity-ring-layer"
              style={{ opacity: isDimmed ? 0.24 : 1 }}
              onPointerEnter={() => onHoverChange(idx)}
              className="cursor-pointer transition-opacity duration-200 motion-reduce:transition-none"
            >
              <circle
                cx={cx}
                cy={cy}
                r={radius}
                fill="none"
                stroke={ring.color}
                strokeOpacity={0.14}
                strokeWidth={RING_STROKE}
              />
              {clamped > 0 && (
                <>
                  <circle
                    cx={cx}
                    cy={cy}
                    r={radius}
                    fill="none"
                    stroke={ring.color}
                    strokeWidth={RING_STROKE}
                    strokeLinecap="round"
                    strokeDasharray={circumference}
                    strokeDashoffset={dashOffset}
                    transform={`rotate(-90 ${cx} ${cy})`}
                    className="larry-ring-draw transition-[stroke-dashoffset] duration-300 ease-out motion-reduce:transition-none"
                    style={
                      {
                        '--ring-circ': String(circumference),
                        '--ring-target': String(dashOffset),
                        animationDelay: `${idx * 90}ms`,
                      } as CSSProperties
                    }
                  />
                  {/* Glowing endpoint beacon dot */}
                  <circle
                    cx={beaconX}
                    cy={beaconY}
                    r={5.1}
                    fill={ring.color}
                    fillOpacity={0.28}
                    className="larry-synapse-pulse"
                    style={{ animationDelay: `${(idx * 0.65).toFixed(2)}s` }}
                  />
                  <circle
                    cx={beaconX}
                    cy={beaconY}
                    r={2.5}
                    fill="var(--card)"
                    stroke={ring.color}
                    strokeWidth={1.75}
                  />
                </>
              )}
            </g>
          )
        })}
      </svg>

      {/* Center readout seated inside the inner hole */}
      <div
        data-slot="activity-ring-hero-readout"
        data-readout-placement="inside"
        className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center text-center"
      >
        <span className="font-mono text-[22px] leading-none font-semibold tracking-tight text-foreground tabular-nums">
          {activeRing ? activeRing.valueText : `${avgScore}%`}
        </span>
        <span className="mt-1 text-[10.5px] leading-none font-medium text-muted-foreground">
          {activeRing ? activeRing.label : '综合'}
        </span>
      </div>
    </div>
  )
}

export function OverviewRightRail({ data, onNavigate }: Readonly<OverviewRightRailProps>) {
  const [hoveredRing, setHoveredRing] = useState<number | null>(null)
  const [hoveredTaskKey, setHoveredTaskKey] = useState<TodoTileSpec['key'] | null>(null)

  const { todoTotal, taskPct, avgScore, rings, todoTiles, activeSegments } = useMemo(() => {
    const counts = data.todo_counts ?? {
      backlog: 0,
      doing: data.kpis.todos_doing.value,
      review: 0,
      done: Math.max(0, data.hubs.tasks_total - data.kpis.todos_doing.value),
      total: data.hubs.tasks_total,
    }
    const total = Math.max(0, counts.total)
    const donePct = total > 0 ? Math.round((counts.done / total) * 100) : 100

    let totalDone = 0
    let totalBlocked = 0
    for (const pt of data.trend_7d) {
      totalDone += pt.done + pt.channel
      totalBlocked += pt.blocked
    }
    const passPct =
      totalDone + totalBlocked > 0
        ? Math.round((totalDone / (totalDone + totalBlocked)) * 100)
        : 100

    const rawMem = Number.isFinite(data.kpis.memory_health.cache_hit_pct)
      ? data.kpis.memory_health.cache_hit_pct
      : 0
    const memPct = Math.max(0, Math.min(100, Math.round(rawMem)))

    const score = Math.round((donePct + passPct + memPct) / 3)

    const ringItems: RingMetaItem[] = [
      {
        id: 'tasks',
        label: '任务',
        percent: donePct,
        valueText: `${donePct}%`,
        color: RING_COLORS.tasks,
        href: '/work?tab=todos',
        tooltip: total > 0 ? `任务完成 ${counts.done}/${total}` : '任务队列已清空',
        icon: RiKanbanView2,
      },
      {
        id: 'security',
        label: '放行',
        percent: passPct,
        valueText: `${passPct}%`,
        color: RING_COLORS.security,
        href: '/status?tab=audit',
        tooltip: `7 日安全放行率 ${passPct}%`,
        icon: RiShieldCheckLine,
      },
      {
        id: 'memory',
        label: '记忆',
        percent: memPct,
        valueText: `${memPct}%`,
        color: RING_COLORS.memory,
        href: '/memory',
        tooltip: `记忆覆盖率 ${rawMem.toFixed(1)}%`,
        icon: RiDatabase2Line,
      },
    ]

    const tiles: TodoTileSpec[] = [
      {
        key: 'backlog',
        label: '待安排',
        value: counts.backlog,
        color: TODO_COLORS.backlog,
        icon: RiInbox2Line,
      },
      {
        key: 'doing',
        label: '正在追',
        value: counts.doing,
        color: TODO_COLORS.doing,
        icon: RiPlayCircleLine,
      },
      {
        key: 'review',
        label: '待过目',
        value: counts.review,
        color: TODO_COLORS.review,
        icon: RiEyeLine,
      },
      {
        key: 'done',
        label: '已交差',
        value: counts.done,
        color: TODO_COLORS.done,
        icon: RiCheckDoubleLine,
      },
    ]

    // Order segments from completed -> review -> doing -> backlog on the stacked bar
    const orderedKeys: readonly TodoTileSpec['key'][] = ['done', 'review', 'doing', 'backlog']
    const segments = orderedKeys
      .map((k) => tiles.find((t) => t.key === k)!)
      .filter((t) => t.value > 0)

    return {
      todoTotal: total,
      taskPct: donePct,
      avgScore: score,
      rings: ringItems,
      todoTiles: tiles,
      activeSegments: segments,
    }
  }, [data])

  const scoreTone = avgScore >= 80 ? 'moss' : avgScore >= 60 ? 'amber' : 'crimson'

  return (
    <ErrorBoundary compact title="运行图表渲染异常">
      <div className="space-y-4">
        {/* Card 1: Harmonious 3-Layer Activity Rings with Centered Score */}
        <section
          aria-label="运行环"
          data-slot="overview-activity-rings"
          style={{ '--stagger-ms': '90ms' } as CSSProperties}
          className="@container larry-board-card-enter rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] motion-reduce:animate-none"
        >
          <div className="mb-4 flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
              <RiPulseLine className="size-4 text-primary" aria-hidden="true" />
              <span>运行环</span>
            </h3>
            <StatusPill tone={scoreTone} size="xs" dot mono>
              {avgScore >= 80 ? '健康' : avgScore >= 60 ? '关注' : '异常'}
            </StatusPill>
          </div>

          <div className="flex flex-col items-center gap-4 @[320px]:flex-row @[320px]:items-center">
            <CenteredActivityRings
              rings={rings}
              avgScore={avgScore}
              hoveredIndex={hoveredRing}
              onHoverChange={setHoveredRing}
            />

            <ul className="m-0 w-full min-w-0 flex-1 list-none space-y-2 p-0">
              {rings.map((ring, idx) => {
                const Icon = ring.icon
                const isActive = hoveredRing === idx
                const isDimmed = hoveredRing !== null && !isActive
                return (
                  <li key={ring.id}>
                    <MossTooltip content={ring.tooltip}>
                      <button
                        type="button"
                        onMouseEnter={() => setHoveredRing(idx)}
                        onMouseLeave={() => setHoveredRing(null)}
                        onFocus={() => setHoveredRing(idx)}
                        onBlur={() => setHoveredRing(null)}
                        onClick={() => onNavigate(ring.href)}
                        style={{ opacity: isDimmed ? 0.45 : 1 }}
                        className={[
                          'group flex w-full cursor-pointer items-center justify-between gap-2 rounded-xl border px-3 py-2 text-left transition-[border-color,background-color,opacity] duration-200',
                          isActive
                            ? 'border-border-control bg-muted/65'
                            : 'border-border/70 bg-muted/25 hover:border-border-control hover:bg-muted/50',
                        ].join(' ')}
                      >
                        <span className="flex min-w-0 items-center gap-2">
                          <span
                            aria-hidden="true"
                            className="size-2 shrink-0 rounded-full"
                            style={{ backgroundColor: ring.color }}
                          />
                          <Icon
                            className={[
                              'size-3.5 shrink-0 transition-colors duration-200',
                              isActive ? 'text-foreground' : 'text-muted-foreground',
                            ].join(' ')}
                            aria-hidden="true"
                          />
                          <span className="truncate text-xs font-medium text-foreground">
                            {ring.label}
                          </span>
                        </span>

                        <span className="inline-flex shrink-0 items-center gap-1 font-mono text-xs font-semibold text-foreground tabular-nums">
                          <span>{ring.valueText}</span>
                          <RiArrowRightSLine
                            className="size-3.5 text-muted-foreground transition-colors duration-200 group-hover:text-foreground"
                            aria-hidden="true"
                          />
                        </span>
                      </button>
                    </MossTooltip>
                  </li>
                )
              })}
            </ul>
          </div>
        </section>

        {/* Card 2: Task Distribution Stacked Bar / Clean Zero-Queue State + 2x2 Tiles */}
        <section
          aria-label="任务分布"
          data-slot="fleet-task-distribution"
          style={{ '--stagger-ms': '140ms' } as CSSProperties}
          className="larry-board-card-enter rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] sm:p-5 motion-reduce:animate-none"
        >
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
              <RiKanbanView2 className="size-4 text-primary" aria-hidden="true" />
              <span>任务分布</span>
            </h3>
            <MossTooltip content="打开任务看板">
              <button
                type="button"
                aria-label="打开任务看板"
                onClick={() => onNavigate('/work?tab=todos')}
                className="inline-flex size-7 cursor-pointer items-center justify-center rounded-lg border border-transparent text-muted-foreground transition-colors duration-200 hover:border-border-control hover:bg-muted/60 hover:text-foreground"
              >
                <RiArrowRightUpLine className="size-4" aria-hidden="true" />
              </button>
            </MossTooltip>
          </div>

          {todoTotal === 0 ? (
            <div
              data-slot="task-distribution-clear"
              className="larry-neural-grid relative overflow-hidden rounded-xl border border-status-teal-border/45 bg-surface-stage/55 px-3.5 py-2.5"
            >
              <div
                aria-hidden="true"
                className="pointer-events-none absolute inset-0"
                style={{
                  background:
                    'radial-gradient(circle at 18% 50%, color-mix(in srgb, var(--status-ok) 12%, transparent) 0%, transparent 62%)',
                }}
              />
              <div className="relative flex items-center justify-between gap-2.5">
                <div className="flex min-w-0 items-center gap-3">
                  <OrbitalReadyEmblem />
                  <div className="min-w-0">
                    <div className="text-xs font-semibold text-foreground">队列清空</div>
                    <div className="mt-0.5 text-[11px] text-muted-foreground">
                      当前无积压 · 随时待命
                    </div>
                  </div>
                </div>
                <StatusPill tone="moss" size="xs" dot mono>
                  0 项
                </StatusPill>
              </div>
              {/* 4-lane calm readiness baseline */}
              <div aria-hidden="true" className="relative mt-2.5 grid grid-cols-4 gap-1.5">
                {todoTiles.map((tile) => (
                  <span
                    key={tile.key}
                    className="block h-1 rounded-full"
                    style={{
                      backgroundColor: tile.color,
                      opacity: tile.key === 'done' ? 0.55 : 0.22,
                    }}
                  />
                ))}
              </div>
            </div>
          ) : (
            <div className="space-y-2.5">
              <div className="flex items-baseline justify-between gap-2">
                <span className="font-mono text-xs text-muted-foreground tabular-nums">
                  共 <strong className="font-semibold text-foreground">{todoTotal}</strong> 项任务
                </span>
                <span className="font-mono text-xs font-semibold text-status-teal tabular-nums">
                  完成率 {taskPct}%
                </span>
              </div>

              <div
                role="img"
                aria-label={`任务分布共 ${todoTotal} 项，完成率 ${taskPct}%`}
                className="flex h-2.5 w-full gap-[2px] overflow-hidden rounded-full bg-muted"
              >
                {activeSegments.map((seg) => {
                  const pct = (seg.value / todoTotal) * 100
                  const isDimmed = hoveredTaskKey !== null && hoveredTaskKey !== seg.key
                  return (
                    <MossTooltip
                      key={seg.key}
                      content={`${seg.label} · ${seg.value} 项 (${Math.round(pct)}%)`}
                    >
                      <span
                        onMouseEnter={() => setHoveredTaskKey(seg.key)}
                        onMouseLeave={() => setHoveredTaskKey(null)}
                        style={{
                          width: `${pct}%`,
                          backgroundColor: seg.color,
                          opacity: isDimmed ? 0.3 : 1,
                        }}
                        className="block h-full first:rounded-l-full last:rounded-r-full transition-opacity duration-200"
                      />
                    </MossTooltip>
                  )
                })}
              </div>
            </div>
          )}

          <div className="mt-3 grid grid-cols-2 gap-2">
            {todoTiles.map((tile) => {
              const Icon = tile.icon
              const isActive = hoveredTaskKey === tile.key
              const pct = todoTotal > 0 ? Math.round((tile.value / todoTotal) * 100) : null
              return (
                <MossTooltip key={tile.key} content={`${tile.label} · ${tile.value} 项`}>
                  <button
                    type="button"
                    aria-label={`${tile.label} ${tile.value}`}
                    onMouseEnter={() => setHoveredTaskKey(tile.key)}
                    onMouseLeave={() => setHoveredTaskKey(null)}
                    onFocus={() => setHoveredTaskKey(tile.key)}
                    onBlur={() => setHoveredTaskKey(null)}
                    onClick={() => onNavigate('/work?tab=todos')}
                    className={[
                      'group flex cursor-pointer items-center justify-between gap-2 rounded-xl border px-3 py-2 text-left transition-colors duration-200',
                      isActive
                        ? 'border-border-control bg-muted/65'
                        : 'border-border/70 bg-muted/25 hover:border-border-control hover:bg-muted/50',
                    ].join(' ')}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <span
                        className="size-2 shrink-0 rounded-full"
                        style={{ backgroundColor: tile.color }}
                        aria-hidden="true"
                      />
                      <Icon
                        className="size-3.5 shrink-0 text-muted-foreground transition-colors duration-200 group-hover:text-foreground"
                        aria-hidden="true"
                      />
                      <span className="truncate text-xs font-medium text-muted-foreground transition-colors duration-200 group-hover:text-foreground">
                        {tile.label}
                      </span>
                    </span>
                    <span className="inline-flex shrink-0 items-baseline gap-1 font-mono tabular-nums">
                      <span className="text-[14px] leading-none font-semibold text-foreground">
                        {tile.value}
                      </span>
                      {pct !== null && (
                        <span className="text-[10px] text-muted-foreground">{pct}%</span>
                      )}
                    </span>
                  </button>
                </MossTooltip>
              )
            })}
          </div>
        </section>
      </div>
    </ErrorBoundary>
  )
}
