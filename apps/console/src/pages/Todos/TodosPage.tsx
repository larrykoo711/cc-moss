import {
  RiAddLine,
  RiAttachment2,
  RiBarChartHorizontalLine,
  RiCloseLine,
  RiEditLine,
  RiFilter3Line,
  RiFlagLine,
  RiFolderReceivedLine,
  RiGalleryView2,
  RiKanbanView2,
  RiLayoutGridLine,
  RiLayoutRowLine,
  RiRefreshLine,
  RiSendPlane2Line,
  RiSparkling2Line,
} from '@remixicon/react'
import { Dialog as DialogPrimitive, Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import {
  Bar,
  BarChart,
  ResponsiveContainer,
  Tooltip as RechartsTooltip,
  XAxis,
  YAxis,
  type RectangleProps,
} from 'recharts'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import { notify } from '../../lib/notify'
import {
  AdaptiveTabSwitch,
  BoardRechartsTooltip,
  CHART_PALETTE_SEQUENCE,
  CHART_TOOLTIP_MOTION,
  FacetedFilter,
  MossTooltip,
  SpotlightBarShape,
  SwapStage,
  useComposingKeyGuard,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { useMossEvents } from '../../lib/sse'
import type {
  DeliverableItem,
  InboxResponse,
  TodoColumn,
  TodoItem,
  TodoPriority,
  TodoStep,
} from '../../lib/types'
import { isBoolean, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { InboxPanel } from './InboxPanel'
import { KanbanBoard, TODO_COLUMN_LABEL } from './KanbanBoard'
import { OutboxGallery } from './OutboxGallery'
import { TodoDetailSheet } from './TodoDetailSheet'

export type TodosSubView = 'kanban' | 'gallery' | 'inbox'

export interface TodosPageProps {
  botName?: string
  initialView?: TodosSubView
  refreshSeq?: number
  onTodosCountChange?: (activeCount: number) => void
}

const PRIORITY_FILTER_OPTIONS: readonly FacetedFilterOption<'ALL' | TodoPriority>[] = [
  { value: 'ALL', label: '全部优先级' },
  { value: 'P0', label: 'P0 紧急', dotColor: 'var(--crimson)' },
  { value: 'P1', label: 'P1 重要', dotColor: 'var(--primary)' },
  { value: 'P2', label: 'P2 常规', dotColor: 'var(--subtle)' },
]

const PRIORITY_QUICK_OPTIONS: readonly { value: TodoPriority; label: string }[] = [
  { value: 'P0', label: 'P0 紧急' },
  { value: 'P1', label: 'P1 重要' },
  { value: 'P2', label: 'P2 常规' },
]

type CreateModalMode = 'moss' | 'manual'

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`
  return `${bytes} B`
}

const isTodosSubView = isOneOf<TodosSubView>(['kanban', 'gallery', 'inbox'])
const isTodoPriorityFilter = isOneOf<'ALL' | TodoPriority>(['ALL', 'P0', 'P1', 'P2'])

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

function FleetDeliveryVisualStrip({
  todos,
  priorityFilter,
  onSelectPriority,
  onCollapse,
}: Readonly<{
  todos: readonly TodoItem[]
  priorityFilter: 'ALL' | TodoPriority
  onSelectPriority: (next: 'ALL' | TodoPriority) => void
  onCollapse: () => void
}>) {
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

  const ringSize = 44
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
          <div className="text-[11px] font-semibold text-muted-foreground">阶段分布</div>
          <div className="font-mono text-base font-bold text-foreground tabular-nums">
            {todos.length}
            <span className="ml-1 text-[11px] font-normal text-muted-foreground">项</span>
          </div>
          <div className="font-mono text-[10.5px] text-subtle tabular-nums">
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
                const parsed = typeof raw === 'number' ? raw : typeof raw === 'string' ? Number(raw) : Number.NaN
                setHoveredStageIdx(Number.isInteger(parsed) && parsed >= 0 ? parsed : null)
              }}
              onMouseLeave={() => setHoveredStageIdx(null)}
            >
              <XAxis
                dataKey="stage"
                axisLine={false}
                tickLine={false}
                tick={{ fontSize: 10.5, fill: 'var(--muted-foreground)' }}
                height={18}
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
        <div className="flex items-center justify-between text-[11px]">
          <span className="font-semibold text-muted-foreground">优先级配比</span>
          <span className="font-mono text-[10.5px] text-subtle">点击筛选</span>
        </div>

        <div className="flex h-2 w-full overflow-hidden rounded-full bg-surface-stage">
          {(
            [
              ['P0', CHART_PALETTE_SEQUENCE[2]],
              ['P1', CHART_PALETTE_SEQUENCE[5]],
              ['P2', CHART_PALETTE_SEQUENCE[0]],
            ] as const
          ).map(([prio, color]) => {
            const count = stats.prioCounts[prio]
            if (count <= 0 || todos.length <= 0) return null
            return (
              <div
                key={prio}
                style={{
                  width: `${(count / todos.length) * 100}%`,
                  backgroundColor: color,
                }}
                className="h-full border-r border-card/80 last:border-r-0"
              />
            )
          })}
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              ['P0', '紧急', CHART_PALETTE_SEQUENCE[2]],
              ['P1', '重要', CHART_PALETTE_SEQUENCE[5]],
              ['P2', '常规', CHART_PALETTE_SEQUENCE[0]],
            ] as const
          ).map(([prio, label, color]) => {
            const active = priorityFilter === prio
            return (
              <button
                key={prio}
                type="button"
                onClick={() => onSelectPriority(active ? 'ALL' : prio)}
                className={[
                  'inline-flex h-6 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border px-2 text-[11px] font-medium transition-colors',
                  active
                    ? 'border-primary-border bg-primary-soft font-semibold text-primary-ink'
                    : 'border-border bg-surface-stage/60 text-muted-foreground hover:border-border-control hover:text-foreground',
                ].join(' ')}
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
          <div className="relative size-11 shrink-0">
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
              <span className="font-mono text-[10.5px] font-bold text-foreground tabular-nums">
                {stats.totalSteps > 0 ? `${stats.stepPct}%` : '—'}
              </span>
            </div>
          </div>

          <div className="min-w-0 space-y-0.5">
            <div className="text-[11px] font-semibold text-muted-foreground">子步骤完成率</div>
            <div className="font-mono text-xs font-semibold text-foreground tabular-nums">
              {stats.totalSteps > 0 ? `${stats.doneSteps} / ${stats.totalSteps} 步` : '暂无拆解步骤'}
            </div>
            <div className="text-[10.5px] text-subtle">
              含交付成品 <span className="font-mono font-semibold text-foreground tabular-nums">{stats.withArtifacts}</span> 项
            </div>
          </div>
        </div>

        <MossTooltip side="left" content="收起交付概览条，释放看板空间">
          <button
            type="button"
            aria-label="收起交付概览条"
            onClick={onCollapse}
            className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground"
          >
            <RiCloseLine className="size-3.5" aria-hidden="true" />
          </button>
        </MossTooltip>
      </div>
    </div>
  )
}

export function TodosPage({
  botName = 'Moss',
  initialView,
  refreshSeq = 0,
  onTodosCountChange,
}: Readonly<TodosPageProps>) {
  const [persistedSubView, setPersistedSubView] = usePersistedState<TodosSubView>(
    'todos.subView',
    'kanban',
    { validate: isTodosSubView },
  )
  const [subView, setSubViewState] = useState<TodosSubView>(initialView ?? persistedSubView)
  const [todos, setTodos] = useState<TodoItem[]>([])
  const [deliverables, setDeliverables] = useState<DeliverableItem[]>([])
  const [inbox, setInbox] = useState<InboxResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [deliverablesError, setDeliverablesError] = useState<string | null>(null)
  const [inboxError, setInboxError] = useState<string | null>(null)

  // Kanban filters & density (persisted, rendered as compact icon controls in Global Header)
  const [priorityFilter, setPriorityFilter] = usePersistedState<'ALL' | TodoPriority>(
    'todos.kanban.priority',
    'ALL',
    { validate: isTodoPriorityFilter },
  )
  const [onlyWithArtifacts, setOnlyWithArtifacts] = usePersistedState<boolean>(
    'todos.kanban.onlyWithArtifacts',
    false,
    { validate: isBoolean },
  )
  const [compact, setCompact] = usePersistedState<boolean>('todos.kanban.compact', false, {
    validate: isBoolean,
  })
  const [showVisualStrip, setShowVisualStrip] = usePersistedState<boolean>(
    'todos.kanban.visualStrip',
    true,
    { validate: isBoolean },
  )

  // Drawers & Create Modal
  const [selectedTodoId, setSelectedTodoId] = useState<string | null>(null)
  const [searchQuery, setSearchQuery] = useState('')
  const [createOpen, setCreateOpen] = useState(false)
  const [createMode, setCreateMode] = useState<CreateModalMode>('moss')

  // Minimal modal state (Moss natural-language dispatch + lightweight manual fallback)
  const [dispatchPrompt, setDispatchPrompt] = useState('')
  const [title, setTitle] = useState('')
  const [priority, setPriority] = useState<TodoPriority>('P1')
  const [creating, setCreating] = useState(false)
  const modalInputRef = useRef<HTMLTextAreaElement | null>(null)
  const manualTitleRef = useRef<HTMLInputElement | null>(null)
  const ime = useComposingKeyGuard()

  const setSubView = useCallback(
    (next: TodosSubView) => {
      setSubViewState(next)
      setPersistedSubView(next)
    },
    [setPersistedSubView],
  )

  useEffect(() => {
    if (initialView !== undefined) {
      setSubViewState(initialView)
      setPersistedSubView(initialView)
    }
  }, [initialView, setPersistedSubView])

  const prevRefreshSeqRef = useRef(refreshSeq)
  const todosRef = useRef<TodoItem[]>(todos)
  todosRef.current = todos
  const hasLoadedTodosRef = useRef(false)
  const pendingMutationsRef = useRef(0)
  const mutationEpochRef = useRef(0)
  const deferredSilentRefreshRef = useRef(false)
  const loadAbortRef = useRef<AbortController | null>(null)

  useEffect(() => {
    if (!hasLoadedTodosRef.current) return
    onTodosCountChange?.(todos.filter((t) => t.column !== 'done').length)
  }, [todos, onTodosCountChange])

  const loadAll = useCallback(async (options?: { silent?: boolean }) => {
    const silent = options?.silent ?? false
    if (silent && pendingMutationsRef.current > 0) {
      deferredSilentRefreshRef.current = true
      return
    }

    loadAbortRef.current?.abort()
    const controller = new AbortController()
    loadAbortRef.current = controller
    const startEpoch = mutationEpochRef.current

    if (!silent) {
      setLoading(true)
      setError(null)
    }

    try {
      const [todosRes, delRes, inboxRes] = await Promise.allSettled([
        api.getTodos(controller.signal),
        api.getDeliverables(controller.signal),
        api.getInbox(controller.signal),
      ])

      if (controller.signal.aborted) return

      if (todosRes.status === 'fulfilled') {
        if (pendingMutationsRef.current === 0 && mutationEpochRef.current === startEpoch) {
          hasLoadedTodosRef.current = true
          setTodos(todosRes.value.items)
        }
        setError(null)
      } else if (!silent) {
        const err = todosRes.reason
        setError(err instanceof Error ? err.message : '加载任务数据失败')
      }

      if (delRes.status === 'fulfilled') {
        setDeliverables(delRes.value.items)
        setDeliverablesError(null)
      } else {
        const err = delRes.reason
        setDeliverablesError(err instanceof Error ? err.message : '加载成品画廊失败')
      }

      if (inboxRes.status === 'fulfilled') {
        setInbox(inboxRes.value)
        setInboxError(null)
      } else {
        const err = inboxRes.reason
        setInboxError(err instanceof Error ? err.message : '加载资料箱失败')
      }
    } finally {
      if (loadAbortRef.current === controller) {
        loadAbortRef.current = null
      }
      if (!controller.signal.aborted && !silent) {
        setLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    void loadAll()
    return () => {
      loadAbortRef.current?.abort()
    }
  }, [loadAll])

  useEffect(() => {
    if (prevRefreshSeqRef.current === refreshSeq) return
    prevRefreshSeqRef.current = refreshSeq
    void loadAll({ silent: true })
  }, [refreshSeq, loadAll])

  useMossEvents(
    () => {
      void loadAll({ silent: true })
    },
    { kinds: ['todos'] },
  )

  const flushDeferredRefresh = useCallback(() => {
    if (pendingMutationsRef.current === 0 && deferredSilentRefreshRef.current) {
      deferredSilentRefreshRef.current = false
      void loadAll({ silent: true })
    }
  }, [loadAll])

  const filteredTodos = useMemo(() => {
    const q = searchQuery.trim().toLowerCase()
    return todos.filter((t) => {
      if (priorityFilter !== 'ALL' && t.priority !== priorityFilter) return false
      if (onlyWithArtifacts && t.artifact_paths.length === 0) return false
      if (q) {
        const hay = `${t.id} ${t.title} ${t.description ?? ''} ${t.source ?? ''}`.toLowerCase()
        if (!hay.includes(q)) return false
      }
      return true
    })
  }, [todos, priorityFilter, onlyWithArtifacts, searchQuery])

  const pageSearchItems = useMemo<PageSearchItem[]>(
    () =>
      todos.map((todo) => ({
        id: `todo:${todo.id}`,
        title: todo.title,
        subtitle: todo.description || `${TODO_COLUMN_LABEL[todo.column]} · ${todo.source ?? '看板'}`,
        group: 'todos',
        badge: todo.priority,
        metaText: todo.id,
        keywords: [todo.id, todo.priority, TODO_COLUMN_LABEL[todo.column], todo.source ?? ''].filter(
          Boolean,
        ),
        icon: <RiKanbanView2 className="size-4" aria-hidden="true" />,
        onSelect: () => {
          setSubView('kanban')
          setSelectedTodoId(todo.id)
        },
      })),
    [todos, setSubView],
  )

  usePageSearch({
    placeholder: '搜索任务…',
    query: searchQuery,
    onQueryChange: setSearchQuery,
    items: pageSearchItems,
    groupLabels: { todos: '任务看板' },
  })

  const selectedTodo = useMemo(
    () => todos.find((t) => t.id === selectedTodoId) ?? null,
    [todos, selectedTodoId],
  )

  const handleMoveTodo = useCallback(
    async (id: string, targetColumn: TodoColumn) => {
      const prevItem = todosRef.current.find((t) => t.id === id)
      if (!prevItem || prevItem.column === targetColumn) return

      setTodos((curr) =>
        curr.map((t) =>
          t.id === id
            ? {
                ...t,
                column: targetColumn,
                updated_at: new Date().toISOString(),
              }
            : t,
        ),
      )

      pendingMutationsRef.current += 1
      mutationEpochRef.current += 1
      try {
        const updated = await api.moveTodo(id, targetColumn)
        setTodos((curr) => curr.map((t) => (t.id === id ? updated : t)))
        notify.success(`已移至「${TODO_COLUMN_LABEL[targetColumn]}」`)
      } catch (err) {
        setTodos((curr) =>
          curr.map((t) =>
            t.id === id
              ? {
                  ...t,
                  column: prevItem.column,
                  updated_at: prevItem.updated_at,
                }
              : t,
          ),
        )
        notify.error('移动任务失败', {
          description: err instanceof Error ? err.message : '已自动回滚至原列',
        })
      } finally {
        pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
        flushDeferredRefresh()
      }
    },
    [flushDeferredRefresh],
  )

  const handleUpdateSteps = useCallback(
    async (id: string, steps: TodoStep[]) => {
      const prevItem = todosRef.current.find((t) => t.id === id)
      if (!prevItem) return
      const prevSteps = prevItem.steps

      setTodos((curr) => curr.map((t) => (t.id === id ? { ...t, steps } : t)))

      pendingMutationsRef.current += 1
      mutationEpochRef.current += 1
      try {
        const updated = await api.patchTodo(id, { steps })
        setTodos((curr) => curr.map((t) => (t.id === id ? updated : t)))
      } catch (err) {
        setTodos((curr) => curr.map((t) => (t.id === id ? { ...t, steps: prevSteps } : t)))
        notify.error('更新子步骤失败', {
          description: err instanceof Error ? err.message : '变更已回滚',
        })
        throw err
      } finally {
        pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
        flushDeferredRefresh()
      }
    },
    [flushDeferredRefresh],
  )

  const handleDeleteTodo = useCallback(
    async (id: string) => {
      const prevIndex = todosRef.current.findIndex((t) => t.id === id)
      const prevItem = prevIndex >= 0 ? todosRef.current[prevIndex] : undefined
      if (!prevItem) return

      setTodos((curr) => curr.filter((t) => t.id !== id))

      pendingMutationsRef.current += 1
      mutationEpochRef.current += 1
      try {
        await api.deleteTodo(id)
        notify.success('已删除任务')
      } catch (err) {
        setTodos((curr) => {
          if (curr.some((t) => t.id === id)) return curr
          const next = [...curr]
          const insertAt = Math.min(Math.max(0, prevIndex), next.length)
          next.splice(insertAt, 0, prevItem)
          return next
        })
        notify.error('删除任务失败', {
          description: err instanceof Error ? err.message : '任务已恢复',
        })
        throw err
      } finally {
        pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
        flushDeferredRefresh()
      }
    },
    [flushDeferredRefresh],
  )

  const dispatchCooldown = useActionCooldown('todos:dispatch-moss', 15)

  const handleCreateSubmit = async (e?: FormEvent) => {
    e?.preventDefault()
    if (creating) return

    if (createMode === 'moss') {
      if (dispatchCooldown.active) {
        notify.warning(`请 ${dispatchCooldown.remainingSec} 秒后再派单`)
        return
      }
      const trimmedPrompt = dispatchPrompt.trim()
      if (!trimmedPrompt) {
        notify.warning(`请先告诉 ${botName} 要办什么`)
        return
      }
      setCreating(true)
      const pending = notify.loading(`正在派单给 ${botName}…`, { id: 'moss-todo-dispatch' })
      try {
        await api.dispatchTodoToMoss(trimmedPrompt)
        dispatchCooldown.trigger()
        setDispatchPrompt('')
        setCreateOpen(false)
        pending.settle.success(`已交给 ${botName} 编排`, {
          description: '拆解后的子任务会实时出现在看板中',
        })
      } catch (err) {
        pending.settle.error(`派单给 ${botName} 失败`, {
          description: err instanceof Error ? err.message : '请确认会话在线',
        })
      } finally {
        setCreating(false)
      }
      return
    }

    const trimmed = title.trim()
    if (!trimmed) {
      notify.warning('请先填写任务标题')
      return
    }

    setCreating(true)
    pendingMutationsRef.current += 1
    mutationEpochRef.current += 1
    try {
      const created = await api.createTodo({
        title: trimmed,
        priority,
        column: 'backlog',
        source: '控制台',
      })
      hasLoadedTodosRef.current = true
      setTodos((curr) => (curr.some((t) => t.id === created.id) ? curr : [created, ...curr]))
      setTitle('')
      setPriority('P1')
      setCreateOpen(false)
      notify.success('已新建待安排任务', { description: `${created.id} · ${trimmed}` })
    } catch (err) {
      notify.error('新建任务失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
    } finally {
      pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
      setCreating(false)
      flushDeferredRefresh()
    }
  }

  const createModeTabs = useMemo<readonly AdaptiveTabItem<CreateModalMode>[]>(
    () => [
      { value: 'moss', label: `交给 ${botName} 编排`, icon: RiSparkling2Line },
      { value: 'manual', label: '手动记一条', icon: RiEditLine },
    ],
    [botName],
  )

  const tabs: readonly AdaptiveTabItem<TodosSubView>[] = useMemo(
    () => [
      {
        value: 'kanban',
        label: '看板',
        count: todos.length,
        icon: RiKanbanView2,
      },
      {
        value: 'gallery',
        label: '成品画廊',
        count: deliverables.length,
        icon: RiGalleryView2,
      },
      {
        value: 'inbox',
        label: '资料箱',
        count: inbox ? formatBytes(inbox.used_bytes) : '0 B',
        icon: RiFolderReceivedLine,
      },
    ],
    [todos.length, deliverables.length, inbox],
  )

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="任务子视图"
        items={tabs}
        value={subView}
        onChange={setSubView}
      />
    ),
    [tabs, subView],
  )

  const activeKanbanFilters =
    (priorityFilter !== 'ALL' ? 1 : 0) + (onlyWithArtifacts ? 1 : 0) + (compact ? 1 : 0)

  const handleResetKanbanFilters = useCallback(() => {
    setPriorityFilter('ALL')
    setOnlyWithArtifacts(false)
    setCompact(false)
  }, [setPriorityFilter, setOnlyWithArtifacts, setCompact])

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        {subView === 'kanban' && (
          <>
            {/* Desktop expanded view controls */}
            <div className="hidden items-center gap-1.5 md:flex">
              <FacetedFilter
                compact="lit"
                align="end"
                label="优先级"
                value={priorityFilter}
                allValue="ALL"
                onChange={setPriorityFilter}
                options={PRIORITY_FILTER_OPTIONS}
                icon={<RiFlagLine className="size-3.5 shrink-0" aria-hidden="true" />}
              />

              <MossTooltip side="bottom" content={onlyWithArtifacts ? '取消仅看有成品' : '仅看有成品'}>
                <button
                  type="button"
                  aria-label="仅看有成品"
                  aria-pressed={onlyWithArtifacts}
                  onClick={() => setOnlyWithArtifacts((v) => !v)}
                  className={[
                    'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-colors',
                    onlyWithArtifacts
                      ? 'border-primary bg-primary text-primary-foreground shadow-2xs hover:bg-primary-hover'
                      : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                  ].join(' ')}
                >
                  <RiAttachment2 className="size-3.5" aria-hidden="true" />
                </button>
              </MossTooltip>

              <MossTooltip side="bottom" content={showVisualStrip ? '收起交付概览条' : '展开交付概览条'}>
                <button
                  type="button"
                  aria-label={showVisualStrip ? '收起交付概览条' : '展开交付概览条'}
                  aria-pressed={showVisualStrip}
                  onClick={() => setShowVisualStrip((v) => !v)}
                  className={[
                    'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-colors',
                    showVisualStrip
                      ? 'border-primary-border bg-primary-soft text-primary-ink shadow-2xs'
                      : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                  ].join(' ')}
                >
                  <RiBarChartHorizontalLine className="size-3.5" aria-hidden="true" />
                </button>
              </MossTooltip>

              <MossTooltip side="bottom" content={compact ? '切换舒适视图' : '切换紧凑视图'}>
                <button
                  type="button"
                  aria-label={compact ? '切换舒适视图' : '切换紧凑视图'}
                  aria-pressed={compact}
                  onClick={() => setCompact((v) => !v)}
                  className={[
                    'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-colors',
                    compact
                      ? 'border-primary bg-primary text-primary-foreground shadow-2xs hover:bg-primary-hover'
                      : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                  ].join(' ')}
                >
                  {compact ? (
                    <RiLayoutRowLine className="size-3.5" aria-hidden="true" />
                  ) : (
                    <RiLayoutGridLine className="size-3.5" aria-hidden="true" />
                  )}
                </button>
              </MossTooltip>

              {activeKanbanFilters > 0 && (
                <MossTooltip side="bottom" content="重置筛选">
                  <button
                    type="button"
                    aria-label="重置筛选"
                    onClick={handleResetKanbanFilters}
                    className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
                  >
                    <RiCloseLine className="size-3.5" aria-hidden="true" />
                  </button>
                </MossTooltip>
              )}
            </div>

            {/* Mobile grouped filter & view options popover (keeps header spacious) */}
            <PopoverPrimitive.Root>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  aria-label="看板筛选与视图选项"
                  className={[
                    'relative inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-colors md:hidden',
                    activeKanbanFilters > 0
                      ? 'border-primary-border bg-primary-soft text-primary-ink'
                      : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:text-foreground',
                  ].join(' ')}
                >
                  <RiFilter3Line className="size-3.5" aria-hidden="true" />
                  {activeKanbanFilters > 0 && (
                    <span
                      aria-hidden="true"
                      className="absolute top-1 right-1 size-1.5 rounded-full bg-primary"
                    />
                  )}
                </button>
              </PopoverPrimitive.Trigger>
              <PopoverPrimitive.Portal>
                <PopoverPrimitive.Content
                  tabIndex={-1}
                  align="end"
                  sideOffset={6}
                  onOpenAutoFocus={(e) => e.preventDefault()}
                  onCloseAutoFocus={(e) => e.preventDefault()}
                  className="console-popover-surface z-50 w-56 space-y-3 rounded-[var(--r-popover)] border border-border bg-popover p-3 text-xs text-popover-foreground shadow-[var(--shadow-md)] outline-none"
                >
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[11px] font-semibold text-muted-foreground">优先级筛选</span>
                      {activeKanbanFilters > 0 && (
                        <MossTooltip side="top" content="重置筛选">
                          <button
                            type="button"
                            aria-label="重置筛选"
                            onClick={handleResetKanbanFilters}
                            className="inline-flex size-6 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
                          >
                            <RiCloseLine className="size-3.5" aria-hidden="true" />
                          </button>
                        </MossTooltip>
                      )}
                    </div>
                    <div className="grid grid-cols-2 gap-1.5">
                      {PRIORITY_FILTER_OPTIONS.map((opt) => {
                        const active = priorityFilter === opt.value
                        return (
                          <button
                            key={opt.value}
                            type="button"
                            onClick={() => setPriorityFilter(opt.value)}
                            className={[
                              'inline-flex h-7.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border px-2 text-[11.5px] transition-colors',
                              active
                                ? 'border-primary bg-primary font-semibold text-primary-foreground shadow-2xs'
                                : 'border-border bg-card font-medium text-foreground hover:bg-surface-stage',
                            ].join(' ')}
                          >
                            {opt.label}
                          </button>
                        )
                      })}
                    </div>
                  </div>
                  <div className="space-y-1.5 border-t border-border pt-2.5">
                    <button
                      type="button"
                      aria-pressed={onlyWithArtifacts}
                      onClick={() => setOnlyWithArtifacts((v) => !v)}
                      className={[
                        'flex w-full cursor-pointer items-center justify-between rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left transition-colors',
                        onlyWithArtifacts
                          ? 'border-primary bg-primary-soft font-semibold text-primary-ink'
                          : 'border-border bg-card text-foreground hover:bg-surface-stage',
                      ].join(' ')}
                    >
                      <span className="inline-flex items-center gap-1.5 font-medium">
                        <RiAttachment2 className="size-3.5" aria-hidden="true" />
                        <span>仅看有成品</span>
                      </span>
                      <span className="text-[11px]">{onlyWithArtifacts ? '已开' : '关'}</span>
                    </button>
                    <button
                      type="button"
                      aria-pressed={showVisualStrip}
                      onClick={() => setShowVisualStrip((v) => !v)}
                      className={[
                        'flex w-full cursor-pointer items-center justify-between rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left transition-colors',
                        showVisualStrip
                          ? 'border-primary bg-primary-soft font-semibold text-primary-ink'
                          : 'border-border bg-card text-foreground hover:bg-surface-stage',
                      ].join(' ')}
                    >
                      <span className="inline-flex items-center gap-1.5 font-medium">
                        <RiBarChartHorizontalLine className="size-3.5" aria-hidden="true" />
                        <span>交付概览条</span>
                      </span>
                      <span className="text-[11px]">{showVisualStrip ? '显示' : '隐藏'}</span>
                    </button>
                    <button
                      type="button"
                      aria-pressed={compact}
                      onClick={() => setCompact((v) => !v)}
                      className={[
                        'flex w-full cursor-pointer items-center justify-between rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left transition-colors',
                        compact
                          ? 'border-primary bg-primary-soft font-semibold text-primary-ink'
                          : 'border-border bg-card text-foreground hover:bg-surface-stage',
                      ].join(' ')}
                    >
                      <span className="inline-flex items-center gap-1.5 font-medium">
                        {compact ? (
                          <RiLayoutRowLine className="size-3.5" aria-hidden="true" />
                        ) : (
                          <RiLayoutGridLine className="size-3.5" aria-hidden="true" />
                        )}
                        <span>紧凑卡片视图</span>
                      </span>
                      <span className="text-[11px]">{compact ? '已开' : '关'}</span>
                    </button>
                  </div>
                </PopoverPrimitive.Content>
              </PopoverPrimitive.Portal>
            </PopoverPrimitive.Root>
          </>
        )}

        {subView === 'kanban' && (
          <button
            type="button"
            aria-label="新建任务"
            onClick={() => setCreateOpen(true)}
            className="inline-flex h-8 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
          >
            <RiAddLine className="size-3.5" aria-hidden="true" />
            <span className="hidden sm:inline">新建任务</span>
          </button>
        )}
      </div>
    ),
    [
      subView,
      priorityFilter,
      setPriorityFilter,
      onlyWithArtifacts,
      setOnlyWithArtifacts,
      compact,
      setCompact,
      showVisualStrip,
      setShowVisualStrip,
      activeKanbanFilters,
      handleResetKanbanFilters,
    ],
  )

  usePageChrome({
    center: headerCenter,
    right: headerRight,
    layoutMode: subView === 'kanban' ? 'fixed' : 'scroll',
    contentMaxWidth: 'full',
    contentPadding: subView === 'kanban' ? 'compact' : 'comfortable',
  })
  useDashboardRefresh(() => loadAll(), { mode: 'auto', label: '刷新任务看板' })

  return (
    <div
      className={
        subView === 'kanban' ? 'flex min-h-0 flex-1 flex-col gap-3' : 'space-y-4'
      }
    >
      <SwapStage
        activeKey={subView}
        slot="todos-tab-stage"
        className={
          subView === 'kanban' ? 'flex min-h-0 flex-1 flex-col gap-3' : 'space-y-4'
        }
      >
        {error && todos.length === 0 && subView === 'kanban' ? (
        <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-5 text-xs text-crimson-ink">
          <div className="font-semibold">任务数据加载失败</div>
          <p className="mt-1 opacity-90">{error}</p>
          <button
            type="button"
            onClick={() => void loadAll()}
            className="mt-3 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-3 py-1.5 font-semibold text-crimson-ink"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      ) : subView === 'kanban' ? (
        <>
          {error && todos.length > 0 && (
            <div
              role="alert"
              className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3.5 py-2 text-xs text-crimson-ink"
            >
              <span>刷新任务失败，已保留当前已加载任务：{error}</span>
              <button
                type="button"
                onClick={() => void loadAll()}
                className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2 py-0.5 text-[11px] font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
              >
                <RiRefreshLine className="size-3" aria-hidden="true" />
                <span>重试</span>
              </button>
            </div>
          )}

          {loading && todos.length === 0 ? (
            <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4">
              {Array.from({ length: 4 }).map((_, i) => (
                <div key={i} className="larry-shimmer min-h-[360px] rounded-[14px]" />
              ))}
            </div>
          ) : (
            <>
              {showVisualStrip && todos.length > 0 && (
                <FleetDeliveryVisualStrip
                  todos={todos}
                  priorityFilter={priorityFilter}
                  onSelectPriority={setPriorityFilter}
                  onCollapse={() => setShowVisualStrip(false)}
                />
              )}
              <KanbanBoard
                items={filteredTodos}
                compact={compact}
                onSelectTodo={(todo) => setSelectedTodoId(todo.id)}
                onMoveTodo={(id, col) => void handleMoveTodo(id, col)}
              />
            </>
          )}
        </>
      ) : subView === 'gallery' ? (
        <div className="space-y-3">
          {deliverablesError && (
            <div
              role="alert"
              className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3.5 py-2 text-xs text-crimson-ink"
            >
              <span>
                成品画廊刷新失败{deliverables.length > 0 ? '，已保留已加载条目' : ''}：
                {deliverablesError}
              </span>
              <button
                type="button"
                onClick={() => void loadAll()}
                className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2 py-0.5 text-[11px] font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
              >
                <RiRefreshLine className="size-3" aria-hidden="true" />
                <span>重试</span>
              </button>
            </div>
          )}
          <OutboxGallery botName={botName} items={deliverables} loading={loading} />
        </div>
      ) : (
        <div className="space-y-3">
          {inboxError && (
            <div
              role="alert"
              className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3.5 py-2 text-xs text-crimson-ink"
            >
              <span>
                资料箱刷新失败{inbox ? '，已保留已加载数据' : ''}：{inboxError}
              </span>
              <button
                type="button"
                onClick={() => void loadAll()}
                className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2 py-0.5 text-[11px] font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
              >
                <RiRefreshLine className="size-3" aria-hidden="true" />
                <span>重试</span>
              </button>
            </div>
          )}
          <InboxPanel botName={botName} inbox={inbox} loading={loading} />
        </div>
      )}
      </SwapStage>

      {/* Task Detail Sheet */}
      <TodoDetailSheet
        botName={botName}
        todo={selectedTodo}
        open={selectedTodo !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedTodoId(null)
        }}
        onMove={handleMoveTodo}
        onUpdateSteps={handleUpdateSteps}
        onDelete={handleDeleteTodo}
      />

      {/* Minimal Centered Task Dispatch Modal (Agent-first + lightweight manual toggle) */}
      <DialogPrimitive.Root open={createOpen} onOpenChange={setCreateOpen}>
        <DialogPrimitive.Portal>
          <DialogPrimitive.Overlay
            data-slot="todo-create-overlay"
            className="larry-overlay-backdrop fixed inset-0 z-50 bg-[var(--mask-bg)] backdrop-blur-[4px]"
          />
          <DialogPrimitive.Content
            tabIndex={-1}
            data-slot="todo-create-modal"
            onOpenAutoFocus={(e) => {
              e.preventDefault()
              if (createMode === 'moss') {
                modalInputRef.current?.focus({ preventScroll: true })
              } else {
                manualTitleRef.current?.focus({ preventScroll: true })
              }
            }}
            className="fixed top-1/2 left-1/2 z-50 w-[min(92vw,540px)] -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-[var(--r-panel)] border border-border bg-card text-foreground shadow-[var(--shadow-md)] outline-none"
          >
            {/* Header */}
            <div className="flex items-center justify-between gap-3 border-b border-border px-4 py-3">
              <div className="flex min-w-0 items-center gap-2">
                <AdaptiveTabSwitch
                  size="sm"
                  variant="segmented"
                  collapseStrategy="never"
                  label="任务创建模式"
                  items={createModeTabs}
                  value={createMode}
                  onChange={(next) => {
                    setCreateMode(next)
                    window.setTimeout(() => {
                      if (next === 'moss') {
                        modalInputRef.current?.focus({ preventScroll: true })
                      } else {
                        manualTitleRef.current?.focus({ preventScroll: true })
                      }
                    }, 0)
                  }}
                  className="w-fit"
                />
                <DialogPrimitive.Title className="sr-only">
                  {createMode === 'moss' ? `交给 ${botName} 编排任务` : '手动记一条任务'}
                </DialogPrimitive.Title>
                <DialogPrimitive.Description className="sr-only">
                  输入一句话需求交给 {botName} 自动拆解编排，或切换手动记录标题。
                </DialogPrimitive.Description>
              </div>
              <DialogPrimitive.Close asChild>
                <button
                  type="button"
                  aria-label="关闭弹窗"
                  className="inline-flex size-7.5 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30"
                >
                  <RiCloseLine className="size-4" aria-hidden="true" />
                </button>
              </DialogPrimitive.Close>
            </div>

            {/* Body */}
            <form
              id="new-todo-form"
              onSubmit={(e) => void handleCreateSubmit(e)}
              className="space-y-3 bg-background/60 p-4"
            >
              {createMode === 'moss' ? (
                <>
                  <label htmlFor="todo-dispatch-prompt" className="sr-only">
                    交给 {botName} 编排的任务需求
                  </label>
                  <textarea
                    ref={modalInputRef}
                    id="todo-dispatch-prompt"
                    rows={4}
                    value={dispatchPrompt}
                    onChange={(e) => setDispatchPrompt(e.target.value)}
                    onCompositionStart={ime.onCompositionStart}
                    onCompositionEnd={ime.onCompositionEnd}
                    onKeyDown={(e) => {
                      if (
                        e.key === 'Enter' &&
                        (e.metaKey || e.ctrlKey) &&
                        !ime.isGuardedKey(e)
                      ) {
                        e.preventDefault()
                        void handleCreateSubmit()
                      }
                    }}
                    placeholder={`直接说要办什么，${botName} 会自动拆解标题、优先级、子步骤并排入看板…\n例如：排查测试节点的 Slack 同步延迟，补回归单测并给结论`}
                    className="w-full resize-none rounded-[var(--r-control)] border border-border-control bg-input-surface px-3.5 py-2.5 text-[13.5px] leading-relaxed text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none"
                  />
                  <p className="m-0 text-[11.5px] text-muted-foreground">
                    也可以直接在 Slack 私信发消息给 {botName} 创建任务；看板会通过实时推送自动刷新。
                  </p>
                </>
              ) : (
                <div className="space-y-3">
                  <label htmlFor="todo-title" className="sr-only">
                    任务标题
                  </label>
                  <input
                    ref={manualTitleRef}
                    id="todo-title"
                    type="text"
                    required
                    value={title}
                    onChange={(e) => setTitle(e.target.value)}
                    onCompositionStart={ime.onCompositionStart}
                    onCompositionEnd={ime.onCompositionEnd}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter' && ime.isGuardedKey(e)) {
                        e.preventDefault()
                      }
                    }}
                    placeholder="一句话任务标题，例如：补齐网关重试回归单测"
                    className="w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-3.5 py-2.5 text-[13.5px] text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none"
                  />
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="mr-1 text-xs font-medium text-muted-foreground">优先级</span>
                    {PRIORITY_QUICK_OPTIONS.map((opt) => {
                      const active = priority === opt.value
                      return (
                        <button
                          key={opt.value}
                          type="button"
                          onClick={() => setPriority(opt.value)}
                          className={[
                            'inline-flex h-7 cursor-pointer items-center rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium transition-colors',
                            active
                              ? 'border-primary-border bg-primary-soft text-primary-ink'
                              : 'border-border-control bg-card text-muted-foreground hover:text-foreground',
                          ].join(' ')}
                        >
                          {opt.label}
                        </button>
                      )
                    })}
                  </div>
                </div>
              )}

              {/* Footer */}
              <div className="flex items-center justify-between gap-2 pt-1">
                <span className="hidden font-mono text-[11px] text-subtle sm:inline">
                  {createMode === 'moss' ? `⌘↵ 发送给 ${botName}` : '↵ 回车保存 · 点卡片可补充详情'}
                </span>
                <div className="ml-auto flex items-center gap-2">
                  <button
                    type="button"
                    disabled={creating}
                    onClick={() => setCreateOpen(false)}
                    className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] px-3 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    取消
                  </button>
                  <button
                    type="submit"
                    disabled={
                      creating ||
                      (createMode === 'moss'
                        ? !dispatchPrompt.trim() || dispatchCooldown.active
                        : !title.trim())
                    }
                    className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    {createMode === 'moss' ? (
                      <>
                        <RiSendPlane2Line className="size-3.5" aria-hidden="true" />
                        <span className="font-mono tabular-nums">
                          {creating
                            ? '发送中…'
                            : dispatchCooldown.active
                              ? `已派单 ${dispatchCooldown.remainingSec}s`
                              : `交给 ${botName} 编排`}
                        </span>
                      </>
                    ) : (
                      <>
                        <RiAddLine className="size-3.5" aria-hidden="true" />
                        <span>{creating ? '保存中…' : '记入待安排'}</span>
                      </>
                    )}
                  </button>
                </div>
              </div>
            </form>
          </DialogPrimitive.Content>
        </DialogPrimitive.Portal>
      </DialogPrimitive.Root>
    </div>
  )
}
