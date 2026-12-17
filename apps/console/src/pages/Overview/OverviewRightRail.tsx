import { RiArrowRightSLine, RiKanbanView2, RiPulseLine } from '@remixicon/react'
import { useMemo, useState } from 'react'
import { ErrorBoundary } from '../../components/ErrorBoundary'
import {
  ActivityRings,
  CHART_PALETTE_SEQUENCE,
  DonutChart,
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
    const taskValueText = total > 0 ? `${counts.done}/${total}` : '清空'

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
    const memValueText = `${rawMem.toFixed(0)}%`

    const score = Math.round((donePct + passPct + memPct) / 3)

    const ringItems: RingMetaItem[] = [
      {
        id: 'tasks',
        label: '任务完成',
        percent: donePct,
        valueText: taskValueText,
        color: RING_COLORS.tasks,
        href: '/todos',
      },
      {
        id: 'security',
        label: '安全放行',
        percent: passPct,
        valueText: `${passPct}%`,
        color: RING_COLORS.security,
        href: '/audit',
      },
      {
        id: 'memory',
        label: '记忆命中',
        percent: memPct,
        valueText: memValueText,
        color: RING_COLORS.memory,
        href: '/knowledge',
      },
    ]

    const slices: ShareSlice[] = [
      { key: 'done', label: '已交差', value: counts.done, color: TODO_COLORS.done },
      { key: 'review', label: '待过目', value: counts.review, color: TODO_COLORS.review },
      { key: 'doing', label: '正在追', value: counts.doing, color: TODO_COLORS.doing },
      { key: 'backlog', label: '待办', value: counts.backlog, color: TODO_COLORS.backlog },
    ]

    const tiles = [
      { key: 'backlog', label: '待办', value: counts.backlog, color: TODO_COLORS.backlog },
      { key: 'doing', label: '正在追', value: counts.doing, color: TODO_COLORS.doing },
      { key: 'review', label: '待过目', value: counts.review, color: TODO_COLORS.review },
      { key: 'done', label: '已交差', value: counts.done, color: TODO_COLORS.done },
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
        {/* Card 1: 3-Layer Activity Rings Gauge with Bidirectional Legend Spotlight */}
        <section
          aria-label="运行环"
          data-slot="overview-activity-rings"
          className="@container rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5"
        >
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
              <RiPulseLine className="size-4 text-primary" aria-hidden="true" />
              <span>运行环</span>
            </h3>
            <StatusPill tone={scoreTone} size="xs" dot mono>
              {avgScore}%
            </StatusPill>
          </div>

          <div className="flex flex-col items-center gap-4 @[340px]:flex-row @[340px]:items-center">
            <ActivityRings
              variant="full"
              palette="chart"
              size={168}
              interactive
              hoveredIndex={hoveredRing}
              onHoverIndexChange={setHoveredRing}
              items={rings}
              centerReadout={{ value: `${avgScore}%`, label: '综合态' }}
              ariaLabel={`运行环综合态 ${avgScore}%`}
            />

            <ul className="m-0 w-full min-w-0 flex-1 list-none space-y-1.5 p-0">
              {rings.map((ring, idx) => {
                const isActive = hoveredRing === idx
                const isDimmed = hoveredRing !== null && !isActive
                return (
                  <li key={ring.id}>
                    <button
                      type="button"
                      onMouseEnter={() => setHoveredRing(idx)}
                      onMouseLeave={() => setHoveredRing(null)}
                      onFocus={() => setHoveredRing(idx)}
                      onBlur={() => setHoveredRing(null)}
                      onClick={() => onNavigate(ring.href)}
                      style={{ opacity: isDimmed ? 0.42 : 1 }}
                      className={[
                        'group flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-2 text-left transition-[background-color,border-color,opacity] duration-150',
                        isActive
                          ? 'border-primary-border/70 bg-muted/75'
                          : 'border-border/70 bg-surface-stage/60 hover:border-border-control hover:bg-muted/55',
                      ].join(' ')}
                    >
                      <span className="flex min-w-0 items-center gap-2">
                        <span
                          aria-hidden="true"
                          className={[
                            'size-2.5 shrink-0 rounded-full transition-transform duration-150 motion-reduce:scale-100',
                            isActive ? 'scale-115' : '',
                          ].join(' ')}
                          style={{ backgroundColor: ring.color }}
                        />
                        <span className="truncate text-xs font-medium text-foreground">
                          {ring.label}
                        </span>
                      </span>

                      <span className="inline-flex shrink-0 items-center gap-1 font-mono text-xs font-semibold text-foreground tabular-nums">
                        <span>{ring.valueText}</span>
                        <RiArrowRightSLine
                          className="size-3.5 text-muted-foreground transition-colors group-hover:text-primary"
                          aria-hidden="true"
                        />
                      </span>
                    </button>
                  </li>
                )
              })}
            </ul>
          </div>
        </section>

        {/* Card 2: Fleet Task Distribution DonutChart + 4-Tile Numeric Readout */}
        <section
          aria-label="任务分布"
          data-slot="fleet-task-distribution"
          className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5"
        >
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-2 text-[14px] font-semibold text-foreground">
              <RiKanbanView2 className="size-4 text-primary" aria-hidden="true" />
              <span>任务分布</span>
            </h3>
            <button
              type="button"
              onClick={() => onNavigate('/todos')}
              className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
            >
              <span>看板</span>
              <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
            </button>
          </div>

          <DonutChart
            data={todoSlices}
            centerLabel="任务总计"
            centerValue={String(todoTotal)}
            centerSub={todoCounts.total > 0 ? `完成 ${taskPct}%` : undefined}
            formatValue={formatTaskCount}
            height={156}
            className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
          />

          <div className="mt-3 grid grid-cols-4 gap-1.5 border-t border-border pt-3">
            {todoTiles.map((tile) => (
              <button
                key={tile.key}
                type="button"
                onClick={() => onNavigate('/todos')}
                className="flex cursor-pointer flex-col items-start rounded-[var(--r-control-sm)] border border-border/70 bg-surface-stage/70 px-2 py-1.5 text-left transition-colors hover:border-primary-border/60 hover:bg-primary-soft/45"
              >
                <span className="inline-flex items-center gap-1 text-[10.5px] text-muted-foreground">
                  <span
                    className="size-1.5 shrink-0 rounded-full"
                    style={{ backgroundColor: tile.color }}
                    aria-hidden="true"
                  />
                  <span className="truncate">{tile.label}</span>
                </span>
                <span className="mt-0.5 font-mono text-sm font-bold text-foreground tabular-nums">
                  {tile.value}
                </span>
              </button>
            ))}
          </div>
        </section>
      </div>
    </ErrorBoundary>
  )
}
