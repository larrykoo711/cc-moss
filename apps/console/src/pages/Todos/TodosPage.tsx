import {
  RiAddLine,
  RiAttachment2,
  RiBarChartHorizontalLine,
  RiCheckboxCircleLine,
  RiCloseLine,
  RiFilter3Line,
  RiFlagLine,
  RiKanbanView2,
  RiLayoutGridLine,
  RiLayoutRowLine,
  RiRefreshLine,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  ConsoleErrorState,
  FacetedFilter,
  formatConsoleError,
  MossTooltip,
  useDashboardRefresh,
  type FacetedFilterOption,
} from '../../components/larry-ui'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../../larry-ui/hooks/use-focus-recovery'
import { api } from '../../lib/api'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import { useMossEvents } from '../../lib/sse'
import type { TodoColumn, TodoItem, TodoPriority, TodoStep } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { isBoolean, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { FleetDeliveryVisualStrip } from './FleetDeliveryVisualStrip'
import { KanbanBoard, TODO_COLUMN_LABEL } from './KanbanBoard'
import { TodoCreateModal, type CreateModalMode } from './TodoCreateModal'
import { TodoDetailSheet } from './TodoDetailSheet'

export interface TodosPageProps {
  botName?: string
  headerCenter?: ReactNode
  refreshSeq?: number
  onTodosCountChange?: (activeCount: number) => void
  onNavigate?: (href: string) => void
}

const PRIORITY_FILTER_OPTIONS: readonly FacetedFilterOption<'ALL' | TodoPriority>[] = [
  { value: 'ALL', label: '全部优先级' },
  { value: 'P0', label: 'P0 紧急', dotColor: 'var(--crimson)' },
  { value: 'P1', label: 'P1 重要', dotColor: 'var(--primary)' },
  { value: 'P2', label: 'P2 常规', dotColor: 'var(--subtle)' },
]

const isTodoPriorityFilter = isOneOf<'ALL' | TodoPriority>(['ALL', 'P0', 'P1', 'P2'])

const KANBAN_SKELETON_COLUMNS: readonly (readonly string[])[] = [
  ['h-24', 'h-20', 'h-28'],
  ['h-28', 'h-24'],
  ['h-20', 'h-28', 'h-24'],
  ['h-24', 'h-20'],
]

// Module-level SWR cache eliminates route-switch skeleton flicker
let cachedTodosSnapshot: TodoItem[] | null = null

export function TodosPage({
  botName = 'Moss',
  headerCenter,
  refreshSeq = 0,
  onTodosCountChange,
  onNavigate,
}: Readonly<TodosPageProps>) {
  const { isFrozen, freezeTooltip } = useNetworkFreeze()
  const [todos, setTodos] = useState<TodoItem[]>(() => cachedTodosSnapshot ?? [])
  const [loading, setLoading] = useState(() => cachedTodosSnapshot === null)
  const [error, setError] = useState<string | null>(null)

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

  const prevRefreshSeqRef = useRef(refreshSeq)
  const todosRef = useRef<TodoItem[]>(todos)
  todosRef.current = todos
  const hasLoadedTodosRef = useRef(cachedTodosSnapshot !== null)
  const pendingMutationsRef = useRef(0)
  const mutationEpochRef = useRef(0)
  const deferredSilentRefreshRef = useRef(false)
  const loadAbortRef = useRef<AbortController | null>(null)

  const applyTodos = useCallback(
    (updater: TodoItem[] | ((curr: TodoItem[]) => TodoItem[])) => {
      const base = cachedTodosSnapshot ?? todosRef.current
      const next = typeof updater === 'function' ? updater(base) : updater
      cachedTodosSnapshot = next
      todosRef.current = next
      setTodos(next)
    },
    [],
  )

  useEffect(() => {
    if (!hasLoadedTodosRef.current) return
    onTodosCountChange?.(todos.filter((t) => t.column !== 'done').length)
  }, [todos, onTodosCountChange])

  const loadAll = useCallback(
    async (options?: { silent?: boolean }) => {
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
        const todosRes = await api.getTodos(controller.signal)
        if (controller.signal.aborted) return

        if (pendingMutationsRef.current === 0 && mutationEpochRef.current === startEpoch) {
          hasLoadedTodosRef.current = true
          applyTodos(todosRes.items)
        }
        setError(null)
      } catch (err) {
        if (controller.signal.aborted) return
        if (!silent) {
          setError(err instanceof Error ? err.message : '加载任务数据失败')
        }
      } finally {
        if (loadAbortRef.current === controller) {
          loadAbortRef.current = null
        }
        if (!controller.signal.aborted) {
          setLoading(false)
        }
      }
    },
    [applyTodos],
  )

  useEffect(() => {
    void loadAll({ silent: cachedTodosSnapshot !== null })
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
          setSelectedTodoId(todo.id)
        },
      })),
    [todos],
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

      applyTodos((curr) =>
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
        applyTodos((curr) => curr.map((t) => (t.id === id ? updated : t)))
        notify.success(`已移至「${TODO_COLUMN_LABEL[targetColumn]}」`)
      } catch (err) {
        applyTodos((curr) =>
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
        if (!isNetworkFrozenError(err)) {
          notify.error('移动任务失败', {
            description: err instanceof Error ? err.message : '已自动回滚至原列',
          })
        }
      } finally {
        pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
        flushDeferredRefresh()
      }
    },
    [applyTodos, flushDeferredRefresh],
  )

  const handleUpdateSteps = useCallback(
    async (id: string, steps: TodoStep[]) => {
      const prevItem = todosRef.current.find((t) => t.id === id)
      if (!prevItem) return
      const prevSteps = prevItem.steps

      applyTodos((curr) => curr.map((t) => (t.id === id ? { ...t, steps } : t)))

      pendingMutationsRef.current += 1
      mutationEpochRef.current += 1
      try {
        const updated = await api.patchTodo(id, { steps })
        applyTodos((curr) => curr.map((t) => (t.id === id ? updated : t)))
      } catch (err) {
        applyTodos((curr) => curr.map((t) => (t.id === id ? { ...t, steps: prevSteps } : t)))
        if (!isNetworkFrozenError(err)) {
          notify.error('更新子步骤失败', {
            description: err instanceof Error ? err.message : '变更已回滚',
          })
        }
        throw err
      } finally {
        pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
        flushDeferredRefresh()
      }
    },
    [applyTodos, flushDeferredRefresh],
  )

  const handleDeleteTodo = useCallback(
    async (id: string) => {
      const prevIndex = todosRef.current.findIndex((t) => t.id === id)
      const prevItem = prevIndex >= 0 ? todosRef.current[prevIndex] : undefined
      if (!prevItem) return

      applyTodos((curr) => curr.filter((t) => t.id !== id))

      pendingMutationsRef.current += 1
      mutationEpochRef.current += 1
      try {
        await api.deleteTodo(id)
        notify.success('已删除任务')
      } catch (err) {
        applyTodos((curr) => {
          if (curr.some((t) => t.id === id)) return curr
          const next = [...curr]
          const insertAt = Math.min(Math.max(0, prevIndex), next.length)
          next.splice(insertAt, 0, prevItem)
          return next
        })
        if (!isNetworkFrozenError(err)) {
          notify.error('删除任务失败', {
            description: err instanceof Error ? err.message : '任务已恢复',
          })
        }
        throw err
      } finally {
        pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
        flushDeferredRefresh()
      }
    },
    [applyTodos, flushDeferredRefresh],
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
        notify.warning('先告诉我你要办什么')
        return
      }
      setCreating(true)
      const pending = notify.loading('我接一下这项任务…', { id: 'moss-todo-dispatch' })
      try {
        await api.dispatchTodoToMoss(trimmedPrompt)
        dispatchCooldown.trigger()
        setDispatchPrompt('')
        setCreateOpen(false)
        pending.settle.success('好，这项任务我接手了', {
          description: '拆好后会同步到看板。',
        })
      } catch (err) {
        if (isNetworkFrozenError(err)) {
          pending.dismiss()
        } else {
          pending.settle.error('暂时没能接手', {
            description: err instanceof Error ? err.message : '稍后再试',
          })
        }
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
      applyTodos((curr) => (curr.some((t) => t.id === created.id) ? curr : [created, ...curr]))
      setTitle('')
      setPriority('P1')
      setCreateOpen(false)
      notify.success('已新建待安排任务', { description: `${created.id} · ${trimmed}` })
    } catch (err) {
      if (!isNetworkFrozenError(err)) {
        notify.error('新建任务失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
      }
    } finally {
      pendingMutationsRef.current = Math.max(0, pendingMutationsRef.current - 1)
      setCreating(false)
      flushDeferredRefresh()
    }
  }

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
                'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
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
                'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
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
                'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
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
                className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>

        {/* Mobile grouped filter & view options popover */}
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
              {...NON_INPUT_POPOVER_FOCUS_PROPS}
              align="end"
              sideOffset={6}
              className="console-popover-surface z-50 w-56 space-y-3 rounded-[var(--r-popover)] border border-border bg-popover p-3 text-xs text-popover-foreground shadow-[var(--shadow-md)] outline-none"
            >
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-semibold text-muted-foreground">优先级筛选</span>
                  {activeKanbanFilters > 0 && (
                    <MossTooltip side="top" content="重置筛选">
                      <button
                        type="button"
                        aria-label="重置筛选"
                        onClick={handleResetKanbanFilters}
                        className="inline-flex size-6 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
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
                          'inline-flex h-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border px-2 text-xs transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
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
                    'flex w-full cursor-pointer items-center justify-between rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left text-xs transition-colors enabled:active:scale-[0.98] motion-reduce:active:scale-100',
                    onlyWithArtifacts
                      ? 'border-primary bg-primary-soft font-semibold text-primary-ink'
                      : 'border-border bg-card text-foreground hover:bg-surface-stage',
                  ].join(' ')}
                >
                  <span className="inline-flex items-center gap-1.5 font-medium">
                    <RiAttachment2 className="size-3.5" aria-hidden="true" />
                    <span>仅看有成品</span>
                  </span>
                  <span className="text-xs">{onlyWithArtifacts ? '已开' : '关'}</span>
                </button>
                <button
                  type="button"
                  aria-pressed={showVisualStrip}
                  onClick={() => setShowVisualStrip((v) => !v)}
                  className={[
                    'flex w-full cursor-pointer items-center justify-between rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left text-xs transition-colors enabled:active:scale-[0.98] motion-reduce:active:scale-100',
                    showVisualStrip
                      ? 'border-primary bg-primary-soft font-semibold text-primary-ink'
                      : 'border-border bg-card text-foreground hover:bg-surface-stage',
                  ].join(' ')}
                >
                  <span className="inline-flex items-center gap-1.5 font-medium">
                    <RiBarChartHorizontalLine className="size-3.5" aria-hidden="true" />
                    <span>交付概览条</span>
                  </span>
                  <span className="text-xs">{showVisualStrip ? '显示' : '隐藏'}</span>
                </button>
                <button
                  type="button"
                  aria-pressed={compact}
                  onClick={() => setCompact((v) => !v)}
                  className={[
                    'flex w-full cursor-pointer items-center justify-between rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left text-xs transition-colors enabled:active:scale-[0.98] motion-reduce:active:scale-100',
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
                  <span className="text-xs">{compact ? '已开' : '关'}</span>
                </button>
              </div>
            </PopoverPrimitive.Content>
          </PopoverPrimitive.Portal>
        </PopoverPrimitive.Root>

        <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
          <span className="inline-flex">
            <button
              type="button"
              aria-label="新建任务"
              disabled={isFrozen}
              onClick={() => setCreateOpen(true)}
              className="inline-flex h-8 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2.5 text-xs font-semibold text-primary-foreground transition-[background-color,transform] duration-150 hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
            >
              <RiAddLine className="size-3.5" aria-hidden="true" />
              <span className="hidden sm:inline">新建任务</span>
            </button>
          </span>
        </MossTooltip>
      </div>
    ),
    [
      isFrozen,
      freezeTooltip,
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
    layoutMode: 'fixed',
    contentMaxWidth: 'full',
    contentPadding: 'compact',
  })
  useDashboardRefresh(() => loadAll({ silent: cachedTodosSnapshot !== null }), {
    mode: 'auto',
    label: '刷新任务看板',
  })

  const hasActiveFilter =
    priorityFilter !== 'ALL' || onlyWithArtifacts || searchQuery.trim() !== ''
  const isAllEmpty = !loading && !error && todos.length === 0 && !hasActiveFilter

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      {error && todos.length === 0 ? (
        <ConsoleErrorState
          variant="container"
          title="任务暂时没加载出来"
          error={error}
          onRetry={() => void loadAll()}
          className="flex-1"
        />
      ) : (
        <>
          {error && todos.length > 0 && (
            <div
              role="alert"
              className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-amber-border/80 bg-amber-soft/60 px-3.5 py-2 text-xs text-amber-ink"
            >
              <span>刷新失败，已保留当前列表：{formatConsoleError(error, '请稍后再试')}</span>
              <button
                type="button"
                onClick={() => void loadAll()}
                className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-amber-border bg-card px-2.5 text-xs font-semibold text-amber-ink transition-[background-color,transform] duration-150 hover:bg-amber-soft enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiRefreshLine className="size-3.5" aria-hidden="true" />
                <span>重试</span>
              </button>
            </div>
          )}

          {loading && todos.length === 0 ? (
            <div
              aria-busy="true"
              aria-label="任务看板加载中"
              className="grid min-h-0 flex-1 grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4"
            >
              {KANBAN_SKELETON_COLUMNS.map((cardHeights, colIdx) => (
                <div
                  key={colIdx}
                  className="flex min-h-[360px] flex-col gap-2.5 rounded-[var(--r-panel)] border border-border/70 bg-surface-stage/60 p-3"
                >
                  <div className="flex items-center justify-between gap-2 pb-1">
                    <div className="larry-shimmer h-6 w-24 rounded-[var(--r-control-sm)]" />
                    <div className="larry-shimmer h-5 w-7 rounded-full" />
                  </div>
                  <div className="flex flex-1 flex-col gap-2.5">
                    {cardHeights.map((heightClass, cardIdx) => (
                      <div
                        key={cardIdx}
                        className={`larry-shimmer ${heightClass} rounded-[var(--r-card)]`}
                      />
                    ))}
                  </div>
                </div>
              ))}
            </div>
          ) : isAllEmpty ? (
            <div
              data-slot="todos-empty-stage"
              className="flex min-h-0 flex-1 flex-col items-center justify-center rounded-[var(--r-panel)] border border-border/80 bg-card/75 px-6 py-16 text-center shadow-[var(--shadow-card)]"
            >
              <span
                aria-hidden="true"
                className="mb-4 inline-flex size-12 items-center justify-center rounded-2xl border border-primary-border/60 bg-primary-soft/75 text-primary-ink shadow-2xs"
              >
                <RiCheckboxCircleLine className="size-6" />
              </span>
              <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">
                手头任务都清完了
              </h2>
              <div className="mt-5">
                <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                  <span className="inline-flex">
                    <button
                      type="button"
                      disabled={isFrozen}
                      onClick={() => setCreateOpen(true)}
                      className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-[background-color,transform] duration-150 hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
                    >
                      <RiAddLine className="size-4" aria-hidden="true" />
                      <span>新建任务</span>
                    </button>
                  </span>
                </MossTooltip>
              </div>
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
      )}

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
        onNavigate={onNavigate}
      />

      {/* Minimal Centered Task Dispatch Modal */}
      <TodoCreateModal
        open={createOpen}
        botName={botName}
        createMode={createMode}
        dispatchPrompt={dispatchPrompt}
        title={title}
        priority={priority}
        creating={creating}
        dispatchCooldownActive={dispatchCooldown.active}
        dispatchCooldownSec={dispatchCooldown.remainingSec}
        onOpenChange={setCreateOpen}
        onModeChange={setCreateMode}
        onDispatchPromptChange={setDispatchPrompt}
        onTitleChange={setTitle}
        onPriorityChange={setPriority}
        onSubmit={handleCreateSubmit}
      />
    </div>
  )
}
