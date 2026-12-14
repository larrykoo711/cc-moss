import {
  RiArrowDownSLine,
  RiArrowLeftSLine,
  RiArrowRightSLine,
  RiAttachment2,
  RiCheckLine,
  RiExpandLeftRightLine,
  RiFlag2Fill,
} from '@remixicon/react'
import { useCallback, useEffect, useState, type DragEvent } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { isComposingKey, MossTooltip, StatusPill, useMediaQuery } from '../../components/larry-ui'
import type { TodoColumn, TodoItem } from '../../lib/types'

export interface KanbanBoardProps {
  items: readonly TodoItem[]
  compact: boolean
  onSelectTodo: (todo: TodoItem) => void
  onMoveTodo: (id: string, targetColumn: TodoColumn) => void
}

interface ColumnDef {
  id: TodoColumn
  label: string
  barColor: string
}

export const TODO_COLUMN_LABEL: Record<TodoColumn, string> = {
  backlog: '待安排',
  doing: '正在追',
  review: '待过目',
  done: '已交差',
}

const COLUMNS: readonly ColumnDef[] = [
  { id: 'backlog', label: TODO_COLUMN_LABEL.backlog, barColor: 'var(--subtle)' },
  { id: 'doing', label: TODO_COLUMN_LABEL.doing, barColor: 'var(--primary)' },
  { id: 'review', label: TODO_COLUMN_LABEL.review, barColor: 'var(--amber)' },
  { id: 'done', label: TODO_COLUMN_LABEL.done, barColor: 'var(--moss)' },
]

type CollapsedMap = Record<TodoColumn, boolean>

const STORAGE_KEY_DESKTOP = 'cc-moss.todos.collapsed_lanes.desktop.v1'
const STORAGE_KEY_MOBILE = 'cc-moss.todos.collapsed_lanes.mobile.v1'

const DEFAULT_DESKTOP_COLLAPSED: CollapsedMap = {
  backlog: false,
  doing: false,
  review: false,
  done: false,
}

const DEFAULT_MOBILE_COLLAPSED: CollapsedMap = {
  backlog: true,
  doing: false,
  review: true,
  done: true,
}

function loadCollapsedState(isMobile: boolean): CollapsedMap {
  const fallback = isMobile ? DEFAULT_MOBILE_COLLAPSED : DEFAULT_DESKTOP_COLLAPSED
  if (typeof window === 'undefined') return fallback
  try {
    const raw = window.localStorage.getItem(isMobile ? STORAGE_KEY_MOBILE : STORAGE_KEY_DESKTOP)
    if (!raw) return fallback
    const parsed = JSON.parse(raw) as Partial<CollapsedMap>
    return {
      backlog: typeof parsed.backlog === 'boolean' ? parsed.backlog : fallback.backlog,
      doing: typeof parsed.doing === 'boolean' ? parsed.doing : fallback.doing,
      review: typeof parsed.review === 'boolean' ? parsed.review : fallback.review,
      done: typeof parsed.done === 'boolean' ? parsed.done : fallback.done,
    }
  } catch {
    return fallback
  }
}

function saveCollapsedState(isMobile: boolean, next: CollapsedMap): void {
  try {
    window.localStorage.setItem(
      isMobile ? STORAGE_KEY_MOBILE : STORAGE_KEY_DESKTOP,
      JSON.stringify(next),
    )
  } catch {
    // Ignore storage quota errors in restricted browsing contexts.
  }
}

function ColumnIcon({ column }: Readonly<{ column: TodoColumn }>) {
  if (column === 'backlog') {
    return (
      <svg width="15" height="15" viewBox="0 0 16 16" aria-hidden="true" className="shrink-0">
        <circle
          cx="8"
          cy="8"
          r="5.8"
          fill="none"
          stroke="var(--subtle)"
          strokeWidth="1.6"
          strokeDasharray="3 2"
        />
      </svg>
    )
  }
  if (column === 'doing') {
    return (
      <svg width="15" height="15" viewBox="0 0 16 16" aria-hidden="true" className="shrink-0">
        <circle cx="8" cy="8" r="5.8" fill="none" stroke="var(--primary)" strokeWidth="1.7" />
        <path d="M8 2.2 A5.8 5.8 0 0 1 13.8 8 L8 8 Z" fill="var(--primary)" />
      </svg>
    )
  }
  if (column === 'review') {
    return (
      <svg width="15" height="15" viewBox="0 0 16 16" aria-hidden="true" className="shrink-0">
        <rect
          x="3.6"
          y="3.6"
          width="8.8"
          height="8.8"
          rx="1.8"
          transform="rotate(45 8 8)"
          fill="var(--amber-soft)"
          stroke="var(--amber)"
          strokeWidth="1.6"
        />
      </svg>
    )
  }
  return (
    <span
      aria-hidden="true"
      className="inline-flex size-[15px] shrink-0 items-center justify-center rounded-full bg-moss text-success-foreground"
    >
      <RiCheckLine className="size-3" />
    </span>
  )
}

function formatShortAge(iso: string): string {
  const ts = Date.parse(iso)
  if (Number.isNaN(ts)) return ''
  const diffMin = Math.max(0, Math.round((Date.now() - ts) / 60_000))
  if (diffMin < 1) return '刚刚'
  if (diffMin < 60) return `${diffMin}m`
  const diffHr = Math.round(diffMin / 60)
  if (diffHr < 24) return `${diffHr}h`
  return `${Math.round(diffHr / 24)}d`
}

function basename(path: string): string {
  const parts = path.split('/')
  return parts[parts.length - 1] || path
}

function priorityRailClass(todo: TodoItem): string {
  if (todo.column === 'done') return 'border-l-moss opacity-90'
  if (todo.priority === 'P0') return 'border-l-crimson'
  if (todo.priority === 'P1') return 'border-l-primary'
  return 'border-l-transparent'
}

/**
 * Full-viewport 4-column Studio Kanban board:
 * - Desktop (`>=768px`): horizontal flex layout where collapsed lanes shrink to a slim 48px vertical rail
 *   (`w-12 shrink-0 h-full`), immediately expanding remaining open lanes (`flex-1 min-w-[240px]`).
 * - Mobile (`<768px`): vertical accordion collapse.
 * - Drag-over & drop works seamlessly on both expanded lanes and collapsed vertical rails.
 */
export function KanbanBoard({
  items,
  compact,
  onSelectTodo,
  onMoveTodo,
}: Readonly<KanbanBoardProps>) {
  const isSmallScreen = useMediaQuery('(max-width: 767px)')
  const [draggingId, setDraggingId] = useState<string | null>(null)
  const [dragOverCol, setDragOverCol] = useState<TodoColumn | null>(null)
  const [collapsed, setCollapsed] = useState<CollapsedMap>(() => loadCollapsedState(isSmallScreen))

  useEffect(() => {
    setCollapsed(loadCollapsedState(isSmallScreen))
  }, [isSmallScreen])

  const toggleLane = useCallback(
    (colId: TodoColumn) => {
      setCollapsed((prev) => {
        const next: CollapsedMap = { ...prev, [colId]: !prev[colId] }
        saveCollapsedState(isSmallScreen, next)
        return next
      })
    },
    [isSmallScreen],
  )

  const expandAllDesktop = useCallback(() => {
    const next: CollapsedMap = { ...DEFAULT_DESKTOP_COLLAPSED }
    setCollapsed(next)
    saveCollapsedState(false, next)
  }, [])

  const handleDragStart = (e: DragEvent<HTMLElement>, id: string) => {
    setDraggingId(id)
    e.dataTransfer.setData('text/plain', id)
    e.dataTransfer.effectAllowed = 'move'
  }

  const handleDragEnd = () => {
    setDraggingId(null)
    setDragOverCol(null)
  }

  const handleDragOver = (e: DragEvent<HTMLDivElement>, col: TodoColumn) => {
    if (!draggingId) return
    const dragged = items.find((t) => t.id === draggingId)
    if (!dragged || dragged.column === col) {
      if (dragOverCol === col) {
        setDragOverCol(null)
      }
      return
    }
    e.preventDefault()
    e.dataTransfer.dropEffect = 'move'
    if (dragOverCol !== col) {
      setDragOverCol(col)
    }
  }

  const handleDrop = (e: DragEvent<HTMLDivElement>, targetCol: TodoColumn) => {
    if (!draggingId) return
    const droppedId = draggingId
    setDraggingId(null)
    setDragOverCol(null)
    const existing = items.find((t) => t.id === droppedId)
    if (!existing || existing.column === targetCol) return
    e.preventDefault()
    onMoveTodo(droppedId, targetCol)
  }

  const allCollapsedDesktop = !isSmallScreen && COLUMNS.every((c) => collapsed[c.id])

  return (
    <div
      data-slot="kanban-board"
      className="flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto overscroll-contain md:flex-row md:items-stretch md:gap-3 md:overflow-x-auto md:overflow-y-hidden"
    >
      {COLUMNS.map((col) => {
        const colItems = items.filter((t) => t.column === col.id)
        const ratio = items.length > 0 ? Math.round((colItems.length / items.length) * 100) : 0
        const isOver = dragOverCol === col.id
        const isCollapsed = collapsed[col.id]
        const isDesktopRail = !isSmallScreen && isCollapsed

        return (
          <div
            key={col.id}
            data-slot="kanban-column"
            data-column={col.id}
            data-collapsed={isCollapsed ? 'true' : 'false'}
            onDragOver={(e) => handleDragOver(e, col.id)}
            onDragLeave={(e) => {
              if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                setDragOverCol((curr) => (curr === col.id ? null : curr))
              }
            }}
            onDrop={(e) => handleDrop(e, col.id)}
            className={[
              'flex flex-col overflow-hidden rounded-[14px] border transition-[border-color,background-color] duration-150',
              isDesktopRail
                ? 'h-full w-12 shrink-0'
                : isCollapsed
                  ? 'h-fit min-h-0'
                  : 'min-h-[180px] md:h-full md:min-h-0 md:min-w-[240px] md:flex-1',
              isOver
                ? 'border-primary bg-primary-soft ring-2 ring-primary/25'
                : isCollapsed
                  ? 'border-border bg-card shadow-[var(--shadow-card)]'
                  : 'border-border bg-surface-stage shadow-[var(--shadow-sm)]',
            ].join(' ')}
          >
            {isDesktopRail ? (
              <MossTooltip side="right" content={`展开「${col.label}」(${colItems.length})`}>
                <button
                  type="button"
                  aria-expanded={false}
                  aria-label={`展开「${col.label}」泳道（${colItems.length} 项）`}
                  onClick={() => toggleLane(col.id)}
                  className="flex h-full w-full cursor-pointer flex-col items-center justify-between gap-2.5 px-1.5 py-3 text-center transition-colors hover:bg-surface-stage/80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/40"
                >
                  <div className="flex flex-col items-center gap-2">
                    <RiArrowRightSLine
                      aria-hidden="true"
                      className="size-4 shrink-0 text-muted-foreground"
                    />
                    <ColumnIcon column={col.id} />
                  </div>

                  <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2.5">
                    <span className="[writing-mode:vertical-rl] text-[12.5px] font-semibold tracking-widest text-foreground select-none">
                      {col.label}
                    </span>
                    <span
                      aria-hidden="true"
                      className="min-h-4 w-[3px] flex-1 max-h-14 rounded-full"
                      style={{
                        backgroundColor: col.barColor,
                        opacity: colItems.length > 0 ? 0.85 : 0.25,
                      }}
                    />
                  </div>

                  <StatusPill
                    tone={col.id === 'doing' && colItems.length > 0 ? 'primary' : 'neutral'}
                    size="xs"
                    mono
                  >
                    {colItems.length}
                  </StatusPill>
                </button>
              </MossTooltip>
            ) : (
              <>
                {/* Pinned Collapsible Column Header */}
                <MossTooltip
                  side="top"
                  disabled={isSmallScreen}
                  content={`收起「${col.label}」为窄栏`}
                >
                  <button
                    type="button"
                    aria-expanded={!isCollapsed}
                    aria-label={`${isCollapsed ? '展开' : '收起'}「${col.label}」泳道`}
                    onClick={() => toggleLane(col.id)}
                    className="w-full shrink-0 cursor-pointer space-y-2 px-3 pt-2.5 pb-2 text-left transition-colors hover:bg-card/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/35"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2 text-[13px] font-semibold text-foreground">
                        {isSmallScreen ? (
                          <RiArrowDownSLine
                            aria-hidden="true"
                            className={[
                              'size-4 shrink-0 text-muted-foreground transition-transform duration-150',
                              isCollapsed && '-rotate-90',
                            ]
                              .filter(Boolean)
                              .join(' ')}
                          />
                        ) : (
                          <RiArrowLeftSLine
                            aria-hidden="true"
                            className="size-4 shrink-0 text-muted-foreground"
                          />
                        )}
                        <ColumnIcon column={col.id} />
                        <span className="truncate">{col.label}</span>
                      </div>
                      <StatusPill
                        tone={col.id === 'doing' && colItems.length > 0 ? 'primary' : 'neutral'}
                        size="xs"
                        mono
                      >
                        {colItems.length}
                      </StatusPill>
                    </div>

                    {/* WIP Accent Rail */}
                    <div className="h-[2.5px] overflow-hidden rounded-full bg-border">
                      <div
                        className="h-full w-full origin-left rounded-full transition-transform duration-200"
                        style={{
                          transform: `scaleX(${(colItems.length > 0 ? Math.max(14, ratio) : 0) / 100})`,
                          backgroundColor: col.barColor,
                        }}
                      />
                    </div>
                  </button>
                </MossTooltip>

                {/* Independently Scrollable Card Viewport */}
                {!isCollapsed && (
                  <div className="scrollbar-slim flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto overscroll-contain px-2.5 pb-2.5">
                    {colItems.length === 0 ? (
                      <div className="flex min-h-[120px] flex-1 items-center justify-center rounded-[var(--r-card)] border border-dashed border-border-control/70 p-4 text-center text-xs text-subtle">
                        拖入任务至此列
                      </div>
                    ) : (
                      colItems.map((todo) => {
                        const totalSteps = todo.steps.length
                        const doneSteps = todo.steps.filter((s) => s.done).length
                        const firstArtifact = todo.artifact_paths[0]
                        const age = formatShortAge(todo.updated_at || todo.created_at)
                        const isDragging = draggingId === todo.id

                        return (
                          <article
                            key={todo.id}
                            data-slot="kanban-card"
                            data-todo-id={todo.id}
                            role="button"
                            tabIndex={0}
                            draggable
                            onDragStart={(e) => handleDragStart(e, todo.id)}
                            onDragEnd={handleDragEnd}
                            onClick={() => onSelectTodo(todo)}
                            onKeyDown={(e) => {
                              if (e.target !== e.currentTarget || isComposingKey(e)) return
                              if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault()
                                onSelectTodo(todo)
                              }
                            }}
                            className={[
                              'group flex shrink-0 cursor-grab flex-col gap-2 rounded-[var(--r-card)] border border-border border-l-[3px] bg-card p-3 shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform,opacity] duration-150 delay-0 hover:-translate-y-0.5 hover:border-border-control hover:shadow-[var(--shadow-hover)] hover:delay-[90ms] focus-visible:border-primary active:cursor-grabbing',
                              priorityRailClass(todo),
                              isDragging && 'opacity-45',
                            ]
                              .filter(Boolean)
                              .join(' ')}
                          >
                            {/* Meta Top Row */}
                            <div className="flex items-center justify-between gap-2 text-[11px] text-subtle">
                              <span className="inline-flex items-center gap-1.5">
                                <MossTooltip
                                  content={
                                    todo.priority === 'P0'
                                      ? 'P0 紧急'
                                      : todo.priority === 'P1'
                                        ? 'P1 重要'
                                        : 'P2 常规'
                                  }
                                >
                                  <span
                                    aria-label={todo.priority}
                                    className={[
                                      'inline-flex items-center',
                                      todo.priority === 'P0'
                                        ? 'text-crimson'
                                        : todo.priority === 'P1'
                                          ? 'text-primary'
                                          : 'text-subtle',
                                    ].join(' ')}
                                  >
                                    <RiFlag2Fill className="size-3.5" aria-hidden="true" />
                                  </span>
                                </MossTooltip>
                                <span className="font-mono font-semibold text-muted-foreground">
                                  {todo.id}
                                </span>
                              </span>
                              <span className="truncate">
                                {todo.source}
                                {age ? ` · ${age}` : ''}
                              </span>
                            </div>

                            {/* Title & Description */}
                            <div className="text-[13.5px] font-semibold leading-snug text-foreground">
                              {todo.title}
                            </div>
                            {!compact && todo.description && (
                              <p className="m-0 line-clamp-2 text-xs leading-relaxed text-muted-foreground">
                                {todo.description}
                              </p>
                            )}

                            {/* Tags */}
                            {todo.tags.length > 0 && (
                              <div className="flex flex-wrap gap-1.5">
                                {todo.tags.map((tag) => (
                                  <span
                                    key={tag}
                                    className="rounded-[4px] border border-border bg-background px-1.5 py-0.5 text-[10.5px] text-muted-foreground"
                                  >
                                    {tag}
                                  </span>
                                ))}
                              </div>
                            )}

                            {/* Segmented Subtask Progress Bar */}
                            {totalSteps > 0 && (
                              <div className="flex items-center gap-2">
                                <div className="flex flex-1 gap-1" aria-hidden="true">
                                  {todo.steps.map((step, sIdx) => (
                                    <span
                                      key={sIdx}
                                      className={[
                                        'h-1 flex-1 rounded-full',
                                        step.done
                                          ? 'bg-moss'
                                          : !step.done &&
                                              sIdx === doneSteps &&
                                              todo.column === 'doing'
                                            ? 'bg-primary'
                                            : 'bg-surface-stage',
                                      ].join(' ')}
                                    />
                                  ))}
                                </div>
                                <span className="font-mono text-[10.5px] text-muted-foreground tabular-nums">
                                  {doneSteps}/{totalSteps}
                                </span>
                              </div>
                            )}

                            {/* Footer: Agent Icon Chip + Deliverable Chip */}
                            <div className="flex flex-wrap items-center justify-between gap-1.5 border-t border-border pt-2">
                              {todo.session_slot || todo.agent ? (
                                <span className="inline-flex min-w-0 items-center gap-1.5 text-[11px] font-medium text-foreground">
                                  <AgentIcon agent={todo.agent} size="xs" />
                                  <span className="truncate font-mono text-muted-foreground">
                                    {todo.session_slot || '运行中'}
                                  </span>
                                </span>
                              ) : (
                                <span className="text-[11px] text-subtle">待指派</span>
                              )}

                              {firstArtifact && (
                                <span className="inline-flex max-w-full items-center gap-1 rounded-[var(--r-micro)] border border-primary-border bg-primary-soft px-2 py-0.5 font-mono text-[10.5px] font-semibold text-primary-ink">
                                  <RiAttachment2 className="size-3 shrink-0" aria-hidden="true" />
                                  <span className="truncate">{basename(firstArtifact)}</span>
                                </span>
                              )}
                            </div>
                          </article>
                        )
                      })
                    )}
                  </div>
                )}
              </>
            )}
          </div>
        )
      })}

      {/* All-collapsed desktop recovery affordance */}
      {allCollapsedDesktop && (
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 rounded-[14px] border border-dashed border-border-control bg-card/60 p-6 text-center">
          <p className="m-0 text-xs text-muted-foreground">
            全部 4 条泳道已收起为窄栏，点击左侧任意窄栏或一键展开全部列。
          </p>
          <button
            type="button"
            onClick={expandAllDesktop}
            className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
          >
            <RiExpandLeftRightLine className="size-3.5" aria-hidden="true" />
            <span>全部展开</span>
          </button>
        </div>
      )}
    </div>
  )
}
