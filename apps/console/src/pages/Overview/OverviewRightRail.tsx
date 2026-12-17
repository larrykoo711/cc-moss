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
import {
  ActivityRings,
  CHART_PALETTE_SEQUENCE,
  DonutChart,
  MossTooltip,
  StatusPill,
  type ActivityRingItem,
  type ShareSlice,
} from '../../components/larry-ui'
import type { OverviewResponse } from '../../lib/types'

export interface OverviewRightRailProps {
  data: OverviewResponse
  onNavigate: (href: string) => void
}

interface RingMetaItem extends ActivityRingItem {
  id: string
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
  live: boolean
}

const RING_COLORS = {
  tasks: CHART_PALETTE_SEQUENCE[6],
  security: CHART_PALETTE_SEQUENCE[3],
  memory: CHART_PALETTE_SEQUENCE[4],
} as const

const TODO_COLORS = {
  backlog: CHART_PALETTE_SEQUENCE[4],
  doing: CHART_PALETTE_SEQUENCE[0],
  review: CHART_PALETTE_SEQUENCE[5],
  done: CHART_PALETTE_SEQUENCE[1],
} as const

const formatTaskCount = (v: number) => `${Math.round(v).toLocaleString()}`

export function OverviewRightRail({ data, onNavigate }: Readonly<OverviewRightRailProps>) {
  const [hoveredRing, setHoveredRing] = useState<number | null>(null)

  const { todoCounts, todoTotal, taskPct, avgScore, rings, todoSlices, todoTiles } = useMemo(() => {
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
        tooltip: total > 0 ? `任务完成 ${counts.done}/${total}` : '任务清空',
        icon: RiKanbanView2,
      },
      {
        id: 'security',
        label: '放行',
        percent: passPct,
        valueText: `${passPct}%`,
        color: RING_COLORS.security,
        href: '/status?tab=audit',
        tooltip: `7日安全放行率 ${passPct}%`,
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

    const slices: ShareSlice[] = [
      { key: 'done', label: '完成', value: counts.done, color: TODO_COLORS.done },
      { key: 'review', label: '过目', value: counts.review, color: TODO_COLORS.review },
      { key: 'doing', label: '进行', value: counts.doing, color: TODO_COLORS.doing },
      { key: 'backlog', label: '待办', value: counts.backlog, color: TODO_COLORS.backlog },
    ]

    const tiles: TodoTileSpec[] = [
      {
        key: 'backlog',
        label: '待办',
        value: counts.backlog,
        color: TODO_COLORS.backlog,
        icon: RiInbox2Line,
        live: false,
      },
      {
        key: 'doing',
        label: '进行',
        value: counts.doing,
        color: TODO_COLORS.doing,
        icon: RiPlayCircleLine,
        live: counts.doing > 0,
      },
      {
        key: 'review',
        label: '过目',
        value: counts.review,
        color: TODO_COLORS.review,
        icon: RiEyeLine,
        live: false,
      },
      {
        key: 'done',
        label: '完成',
        value: counts.done,
        color: TODO_COLORS.done,
        icon: RiCheckDoubleLine,
        live: false,
      },
    ]

    return {
      todoCounts: counts,
      todoTotal: total,
      taskPct: donePct,
      avgScore: score,
      rings: ringItems,
      todoSlices: slices,
      todoTiles: tiles,
    }
  }, [data])

  const scoreTone = avgScore >= 80 ? 'moss' : avgScore >= 60 ? 'amber' : 'crimson'

  return (
    <ErrorBoundary compact title="运行图表渲染异常">
      <div className="space-y-4">
        {/* Card 1: 3-Layer Activity Rings with Semantic Icon Legend Spotlight */}
        <section
          aria-label="运行环"
          data-slot="overview-activity-rings"
          style={{ '--stagger-ms': '90ms' } as CSSProperties}
          className="@container larry-board-card-enter rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/50 motion-reduce:animate-none md:p-5"
        >
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
              <RiPulseLine
                className="size-4 text-primary larry-icon-breathe motion-reduce:animate-none"
                aria-hidden="true"
              />
              <span>运行环</span>
            </h3>
            <StatusPill tone={scoreTone} size="xs" dot pulse={avgScore < 80} mono>
              {avgScore}%
            </StatusPill>
          </div>

          <div className="flex flex-col items-center gap-4 @[340px]:flex-row @[340px]:items-center">
            <ActivityRings
              variant="full"
              palette="chart"
              size={172}
              interactive
              hoveredIndex={hoveredRing}
              onHoverIndexChange={setHoveredRing}
              items={rings}
              centerReadout={{ value: `${avgScore}%` }}
              ariaLabel={`运行环综合得分 ${avgScore}%`}
            />

            <ul className="m-0 w-full min-w-0 flex-1 list-none space-y-1.5 p-0">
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
                        style={{ opacity: isDimmed ? 0.42 : 1 }}
                        className={[
                          'group flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-2 text-left transition-[transform,background-color,border-color,opacity] duration-150 motion-reduce:transform-none',
                          isActive
                            ? 'translate-x-0.5 border-primary-border/70 bg-muted/75'
                            : 'border-border/70 bg-surface-stage/60 hover:border-border-control hover:bg-muted/55',
                        ].join(' ')}
                      >
                        <span className="flex min-w-0 items-center gap-2">
                          <span
                            aria-hidden="true"
                            className={[
                              'size-2 shrink-0 rounded-full transition-transform duration-150 motion-reduce:scale-100',
                              isActive ? 'scale-125' : '',
                            ].join(' ')}
                            style={{ backgroundColor: ring.color }}
                          />
                          <Icon
                            className={[
                              'size-3.5 shrink-0 transition-colors',
                              isActive ? 'text-foreground' : 'text-muted-foreground',
                            ].join(' ')}
                            aria-hidden="true"
                          />
                          <span className="truncate text-xs font-medium text-foreground">
                            {ring.label}
                          </span>
                        </span>

                        <span className="inline-flex shrink-0 items-center gap-0.5 font-mono text-xs font-semibold text-foreground tabular-nums">
                          <span>{ring.valueText}</span>
                          <RiArrowRightSLine
                            className="size-3.5 text-muted-foreground transition-[transform,color] duration-150 delay-0 group-hover:delay-[90ms] group-hover:translate-x-0.5 group-hover:text-primary motion-reduce:transform-none"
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

        {/* Card 2: Task Distribution DonutChart + Pure Icon & Numeral 4-Tile Strip */}
        <section
          aria-label="任务分布"
          data-slot="fleet-task-distribution"
          style={{ '--stagger-ms': '140ms' } as CSSProperties}
          className="larry-board-card-enter rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/50 motion-reduce:animate-none md:p-5"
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
                className="group inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-transparent text-muted-foreground transition-[background-color,border-color,color] duration-150 hover:border-primary-border/50 hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiArrowRightUpLine
                  className="size-4 transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:translate-x-0.5 group-hover:-translate-y-0.5 motion-reduce:transform-none"
                  aria-hidden="true"
                />
              </button>
            </MossTooltip>
          </div>

          <DonutChart
            data={todoSlices}
            centerLabel="总计"
            centerValue={String(todoTotal)}
            centerSub={todoCounts.total > 0 ? `${taskPct}%` : undefined}
            formatValue={formatTaskCount}
            height={156}
            className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
          />

          <div className="mt-3 grid grid-cols-4 gap-1.5 border-t border-border pt-3">
            {todoTiles.map((tile) => {
              const Icon = tile.icon
              return (
                <MossTooltip key={tile.key} content={`${tile.label} · ${tile.value}`}>
                  <button
                    type="button"
                    aria-label={`${tile.label} ${tile.value}`}
                    onClick={() => onNavigate('/work?tab=todos')}
                    className="group flex cursor-pointer flex-col items-center gap-1 rounded-[var(--r-control-sm)] border border-border/70 bg-surface-stage/70 px-1.5 py-2 text-center transition-[transform,border-color,background-color] duration-150 delay-0 hover:delay-[90ms] hover:-translate-y-0.5 hover:border-primary-border/60 hover:bg-primary-soft/45 motion-reduce:transform-none"
                  >
                    <span className="inline-flex items-center gap-1.5">
                      <span
                        className={[
                          'size-1.5 shrink-0 rounded-full',
                          tile.live && 'dot-live motion-reduce:animate-none',
                        ]
                          .filter(Boolean)
                          .join(' ')}
                        style={{ backgroundColor: tile.color }}
                        aria-hidden="true"
                      />
                      <Icon
                        className="size-3.5 text-muted-foreground transition-colors group-hover:text-foreground"
                        aria-hidden="true"
                      />
                    </span>
                    <span className="font-mono text-[15px] leading-none font-bold text-foreground tabular-nums">
                      {tile.value}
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
