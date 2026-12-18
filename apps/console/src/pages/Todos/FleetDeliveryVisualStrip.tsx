import { RiCloseLine } from '@remixicon/react'
import { useMemo, useState } from 'react'
import {
  Bar,
  BarChart,
  ResponsiveContainer,
  Tooltip as RechartsTooltip,
  XAxis,
  YAxis,
  type RectangleProps,
} from 'recharts'
import {
  BoardRechartsTooltip,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  MossTooltip,
  SpotlightBarShape,
} from '../../components/larry-ui'
import { cn } from '../../lib/cn'
import type { TodoColumn, TodoItem, TodoPriority } from '../../lib/types'
import { TODO_COLUMN_LABEL } from './KanbanBoard'

const formatTaskCount = (v: number | string) => `${Number(v)} 项`

interface StageBarDatum {
  stage: string
  count: number
  color: string
}

function StageSpotlightBarShape(
  props: RectangleProps & {
    hoveredIndex: number | null
    index?: number
    payload?: StageBarDatum
  },
) {
  const { payload, ...rest } = props
  const barColor = payload?.color ?? CHART_PALETTE_SEQUENCE[0]
  return <SpotlightBarShape {...rest} color={barColor} maxRadius={5} />
}

const PRIORITY_BAR_SPECS: readonly [TodoPriority, string, string][] = [
  ['P0', '紧急', CHART_PALETTE_SEQUENCE[2]],
  ['P1', '重要', CHART_PALETTE_SEQUENCE[5]],
  ['P2', '常规', CHART_PALETTE_SEQUENCE[0]],
]

export interface FleetDeliveryVisualStripProps {
  todos: readonly TodoItem[]
  priorityFilter: 'ALL' | TodoPriority
  onSelectPriority: (next: 'ALL' | TodoPriority) => void
  onCollapse: () => void
}

export function FleetDeliveryVisualStrip({
  todos,
  priorityFilter,
  onSelectPriority,
  onCollapse,
}: Readonly<FleetDeliveryVisualStripProps>) {
  const [hoveredStageIdx, setHoveredStageIdx] = useState<number | null>(null)

  const stats = useMemo(() => {
    const colCounts: Record<TodoColumn, number> = {
      backlog: 0,
      doing: 0,
      review: 0,
      done: 0,
    }
    const prioCounts: Record<TodoPriority, number> = { P0: 0, P1: 0, P2: 0 }
    let totalSteps = 0
    let doneSteps = 0
    let withArtifacts = 0

    for (const todo of todos) {
      colCounts[todo.column] += 1
      prioCounts[todo.priority] += 1
      totalSteps += todo.steps.length
      doneSteps += todo.steps.filter((s) => s.done).length
      if (todo.artifact_paths.length > 0) withArtifacts += 1
    }

    const stageData: StageBarDatum[] = [
      { stage: TODO_COLUMN_LABEL.backlog, count: colCounts.backlog, color: CHART_PALETTE_SEQUENCE[0] },
      { stage: TODO_COLUMN_LABEL.doing, count: colCounts.doing, color: CHART_PALETTE_SEQUENCE[5] },
      { stage: TODO_COLUMN_LABEL.review, count: colCounts.review, color: CHART_PALETTE_SEQUENCE[9] },
      { stage: TODO_COLUMN_LABEL.done, count: colCounts.done, color: CHART_PALETTE_SEQUENCE[1] },
    ]

    const stepPct = totalSteps > 0 ? Math.round((doneSteps / totalSteps) * 100) : 0
    return {
      stageData,
      prioCounts,
      totalSteps,
      doneSteps,
      stepPct,
      withArtifacts,
      activeCount: todos.length - colCounts.done,
    }
  }, [todos])

  const ringSize = 48
  const ringStroke = 4.5
  const ringRadius = (ringSize - ringStroke) / 2
  const ringCircumference = 2 * Math.PI * ringRadius
  const ringOffset = ringCircumference * (1 - stats.stepPct / 100)

  return (
    <div
      data-slot="fleet-delivery-strip"
      className="relative grid shrink-0 grid-cols-1 gap-2.5 rounded-[var(--r-card)] border border-border bg-card px-3.5 py-2.5 shadow-[var(--shadow-card)] lg:grid-cols-[1.35fr_1fr_1fr]"
    >
      {/* Stage Distribution Bar Chart */}
      <div className="flex min-w-0 items-center gap-3 lg:border-r lg:border-border/80 lg:pr-3">
        <div className="shrink-0 space-y-0.5">
          <div className="text-xs font-semibold text-muted-foreground">阶段分布</div>
          <div className="font-mono text-base font-bold text-foreground tabular-nums">
            {todos.length}
            <span className="ml-1 text-xs font-normal text-muted-foreground">项</span>
          </div>
          <div className="font-mono text-xs text-subtle tabular-nums">
            活跃 {stats.activeCount}
          </div>
        </div>

        <div className="h-[62px] min-w-0 flex-1 [&_.recharts-bar-rectangle]:cursor-pointer [&_.recharts-layer]:outline-none [&_.recharts-surface]:outline-none [&_.recharts-wrapper]:outline-none [&_svg:focus:not(:focus-visible)]:outline-none">
          <ResponsiveContainer width="100%" height="100%">
            <BarChart
              data={stats.stageData}
              margin={{ top: 4, right: 6, left: 6, bottom: 0 }}
              barCategoryGap="24%"
              onMouseMove={(state) => {
                const raw = state?.activeTooltipIndex
                const parsed =
                  typeof raw === 'number'
                    ? raw
                    : typeof raw === 'string'
                      ? Number(raw)
                      : Number.NaN
                setHoveredStageIdx(Number.isInteger(parsed) && parsed >= 0 ? parsed : null)
              }}
              onMouseLeave={() => setHoveredStageIdx(null)}
            >
              <XAxis
                dataKey="stage"
                axisLine={false}
                tickLine={false}
                tick={{ fontSize: 12, fill: 'var(--muted-foreground)' }}
                height={20}
              />
              <YAxis hide allowDecimals={false} />
              <RechartsTooltip
                cursor={false}
                offset={14}
                {...CHART_TOOLTIP_MOTION}
                content={<BoardRechartsTooltip formatValue={formatTaskCount} />}
              />
              <Bar
                dataKey="count"
                name="任务数"
                fill={CHART_PALETTE_SEQUENCE[0]}
                isAnimationActive={false}
                shape={<StageSpotlightBarShape hoveredIndex={hoveredStageIdx} />}
              />
            </BarChart>
          </ResponsiveContainer>
        </div>
      </div>

      {/* Priority Breakdown & Quick Filter */}
      <div className="flex min-w-0 flex-col justify-center gap-2 lg:border-r lg:border-border/80 lg:pr-3">
        <div className="flex items-center justify-between text-xs">
          <span className="font-semibold text-muted-foreground">优先级配比</span>
          <span className="font-mono text-xs text-subtle">点击筛选</span>
        </div>

        <div className="flex h-2 w-full overflow-hidden rounded-full bg-surface-stage">
          {PRIORITY_BAR_SPECS.map(([prio, , color]) => {
            const count = stats.prioCounts[prio]
            if (count <= 0 || todos.length <= 0) return null
            return (
              <div
                key={prio}
                style={{ width: `${(count / todos.length) * 100}%`, backgroundColor: color }}
                className="h-full border-r border-card/80 last:border-r-0"
              />
            )
          })}
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {PRIORITY_BAR_SPECS.map(([prio, label, color]) => {
            const active = priorityFilter === prio
            return (
              <button
                key={prio}
                type="button"
                onClick={() => onSelectPriority(active ? 'ALL' : prio)}
                className={cn(
                  'inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border px-2 text-xs font-medium transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                  active
                    ? 'border-primary-border bg-primary-soft font-semibold text-primary-ink'
                    : 'border-border bg-surface-stage/60 text-muted-foreground hover:border-border-control hover:text-foreground',
                )}
              >
                <span
                  aria-hidden="true"
                  className="size-1.5 shrink-0 rounded-full"
                  style={{ backgroundColor: color }}
                />
                <span>
                  {prio} {label}
                </span>
                <span className="font-mono font-semibold tabular-nums">
                  {stats.prioCounts[prio]}
                </span>
              </button>
            )
          })}
        </div>
      </div>

      {/* Subtask Completion Rate + Strip Collapse */}
      <div className="flex min-w-0 items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <div className="relative size-12 shrink-0">
            <svg
              width={ringSize}
              height={ringSize}
              viewBox={`0 0 ${ringSize} ${ringSize}`}
              role="img"
              aria-label={
                stats.totalSteps > 0 ? `全部子步骤完成率 ${stats.stepPct}%` : '暂无子步骤'
              }
              className="block -rotate-90"
            >
              <circle
                cx={ringSize / 2}
                cy={ringSize / 2}
                r={ringRadius}
                fill="none"
                stroke="var(--surface-stage)"
                strokeWidth={ringStroke}
              />
              <circle
                cx={ringSize / 2}
                cy={ringSize / 2}
                r={ringRadius}
                fill="none"
                stroke={stats.stepPct >= 100 ? 'var(--moss)' : CHART_PALETTE_SEQUENCE[1]}
                strokeWidth={ringStroke}
                strokeLinecap="round"
                strokeDasharray={ringCircumference}
                strokeDashoffset={ringOffset}
                className="transition-[stroke-dashoffset] duration-300"
              />
            </svg>
            <div className="absolute inset-0 flex items-center justify-center">
              <span className="font-mono text-xs font-bold text-foreground tabular-nums">
                {stats.totalSteps > 0 ? `${stats.stepPct}%` : '—'}
              </span>
            </div>
          </div>

          <div className="min-w-0 space-y-0.5">
            <div className="text-xs font-semibold text-muted-foreground">子步骤完成率</div>
            <div className="font-mono text-xs font-semibold text-foreground tabular-nums">
              {stats.totalSteps > 0 ? `${stats.doneSteps} / ${stats.totalSteps} 步` : '暂无拆解步骤'}
            </div>
            <div className="text-xs text-subtle">
              含交付成品{' '}
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {stats.withArtifacts}
              </span>{' '}
              项
            </div>
          </div>
        </div>

        <MossTooltip side="left" content="收起交付概览条，释放看板空间">
          <button
            type="button"
            aria-label="收起交付概览条"
            onClick={onCollapse}
            className="inline-flex size-7.5 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 hover:bg-surface-stage hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
          >
            <RiCloseLine className="size-3.5" aria-hidden="true" />
          </button>
        </MossTooltip>
      </div>
    </div>
  )
}
