import {
  RiAddLine,
  RiAttachment2,
  RiCheckboxBlankLine,
  RiCheckboxFill,
  RiDeleteBinLine,
  RiExternalLinkLine,
  RiSparkling2Line,
} from '@remixicon/react'
import { useEffect, useState } from 'react'
import { AgentIcon, agentDisplayName } from '../../components/AgentIcon'
import { useNetworkFreeze } from '../../components/NetworkContext'
import {
  DetailSheet,
  MossTooltip,
  PopConfirm,
  StatusPill,
  useComposingKeyGuard,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type { TodoColumn, TodoItem, TodoStep } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { TODO_COLUMN_LABEL } from './KanbanBoard'

export interface TodoDetailSheetProps {
  botName?: string
  todo: TodoItem | null
  open: boolean
  onOpenChange: (open: boolean) => void
  onMove: (id: string, column: TodoColumn) => Promise<void>
  onUpdateSteps: (id: string, steps: TodoStep[]) => Promise<void>
  onDelete: (id: string) => Promise<void>
  onNavigate?: (href: string) => void
}

type DispatchMode = 'advance' | 'decompose'

const COLUMN_OPTIONS: readonly { id: TodoColumn; label: string }[] = [
  { id: 'backlog', label: TODO_COLUMN_LABEL.backlog },
  { id: 'doing', label: TODO_COLUMN_LABEL.doing },
  { id: 'review', label: TODO_COLUMN_LABEL.review },
  { id: 'done', label: TODO_COLUMN_LABEL.done },
]

function basename(path: string): string {
  const parts = path.split('/')
  return parts[parts.length - 1] || path
}

function SubtaskProgressHeader({
  steps,
  column,
}: Readonly<{
  steps: readonly TodoStep[]
  column: TodoColumn
}>) {
  const total = steps.length
  const doneCount = steps.filter((s) => s.done).length
  const pct = total > 0 ? Math.round((doneCount / total) * 100) : 0
  const isComplete = total > 0 && doneCount === total

  const size = 44
  const strokeWidth = 4.5
  const radius = (size - strokeWidth) / 2
  const circumference = 2 * Math.PI * radius
  const dashOffset = circumference * (1 - pct / 100)
  const strokeColor = isComplete ? 'var(--moss)' : 'var(--primary)'

  return (
    <div className="flex items-center gap-3.5 rounded-[var(--r-control)] border border-border bg-card p-3 shadow-[var(--shadow-sm)]">
      <div className="relative size-11 shrink-0">
        <svg
          width={size}
          height={size}
          viewBox={`0 0 ${size} ${size}`}
          role="img"
          aria-label={`子步骤完成率 ${pct}%`}
          className="block -rotate-90"
        >
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke="var(--surface-stage)"
            strokeWidth={strokeWidth}
          />
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke={strokeColor}
            strokeWidth={strokeWidth}
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={dashOffset}
            className="transition-[stroke-dashoffset] duration-300"
          />
        </svg>
        <div className="absolute inset-0 flex items-center justify-center">
          <span className="font-mono text-[10.5px] font-bold text-foreground tabular-nums">
            {pct}%
          </span>
        </div>
      </div>

      <div className="min-w-0 flex-1 space-y-2">
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="font-semibold text-foreground">
            {isComplete ? '全部子步骤已完成' : '子步骤执行进度'}
          </span>
          <span className="font-mono text-[11.5px] font-semibold text-muted-foreground tabular-nums">
            {doneCount} / {total}
          </span>
        </div>

        <div className="flex items-center gap-1" aria-hidden="true">
          {steps.map((step, sIdx) => (
            <span
              key={sIdx}
              className={[
                'h-1.5 flex-1 rounded-full transition-colors',
                step.done
                  ? 'bg-moss'
                  : !step.done && sIdx === doneCount && column === 'doing'
                    ? 'bg-primary'
                    : 'bg-surface-stage',
              ].join(' ')}
            />
          ))}
        </div>
      </div>
    </div>
  )
}

export function TodoDetailSheet({
  botName = 'Moss',
  todo,
  open,
  onOpenChange,
  onMove,
  onUpdateSteps,
  onDelete,
  onNavigate,
}: Readonly<TodoDetailSheetProps>) {
  const [newStepText, setNewStepText] = useState('')
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [busy, setBusy] = useState(false)
  const [dispatchMode, setDispatchMode] = useState<DispatchMode>('advance')
  const ime = useComposingKeyGuard()
  const dispatchCooldown = useActionCooldown(`todos:dispatch-item:${todo?.id ?? 'none'}`, 30)

  useEffect(() => {
    setNewStepText('')
    if (todo) {
      setDispatchMode(todo.steps.length === 0 ? 'decompose' : 'advance')
    }
  }, [todo?.id, todo?.steps.length, open])

  if (!todo) {
    return (
      <DetailSheet open={false} onOpenChange={onOpenChange} title="">
        <div />
      </DetailSheet>
    )
  }

  const doneCount = todo.steps.filter((s) => s.done).length
  const canDispatch = todo.column !== 'done'

  const handleToggleStep = async (index: number) => {
    const nextSteps = todo.steps.map((step, i) =>
      i === index ? { ...step, done: !step.done } : step,
    )
    setBusy(true)
    try {
      await onUpdateSteps(todo.id, nextSteps)
    } catch {
      // Error toast & rollback handled by TodosPage
    } finally {
      setBusy(false)
    }
  }

  const handleAddStep = async () => {
    const text = newStepText.trim()
    if (!text) return
    setBusy(true)
    try {
      await onUpdateSteps(todo.id, [...todo.steps, { text, done: false }])
      setNewStepText('')
    } catch {
      // Keep newStepText intact on failure; error toast handled by TodosPage
    } finally {
      setBusy(false)
    }
  }

  const handleMoveColumn = async (targetColumn: TodoColumn) => {
    setBusy(true)
    try {
      await onMove(todo.id, targetColumn)
    } catch {
      // Error toast & rollback handled by TodosPage
    } finally {
      setBusy(false)
    }
  }

  const handleDeleteConfirm = async () => {
    setBusy(true)
    try {
      await onDelete(todo.id)
      onOpenChange(false)
    } catch {
      // Error toast & rollback handled by TodosPage; keep sheet open
      throw new Error('delete_failed')
    } finally {
      setBusy(false)
    }
  }

  const handleDispatchToAgent = async () => {
    if (dispatchCooldown.active) return
    if (!guardAction('交给分身处理')) return
    const modeLabel = dispatchMode === 'decompose' ? '拆解步骤' : '推进进度'
    const toastHandle = notify.loading(`正在请 ${botName} ${modeLabel}…`, {
      id: `todo-dispatch-${todo.id}`,
      description: `${todo.id} · ${todo.title}`,
    })
    try {
      const ack = await api.dispatchTodoItem(todo.id, dispatchMode)
      dispatchCooldown.trigger()
      const targetBot = ack.bot_name ?? botName
      toastHandle.settle.success(`已交给 ${targetBot} 处理`, {
        description:
          dispatchMode === 'decompose'
            ? '正在结合背景拆解可执行步骤，完成后会自动更新任务板。'
            : '正在往前推进这项任务，进展会同步更新到任务板。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        toastHandle.dismiss()
        return
      }
      toastHandle.settle.error(`暂时没能交给 ${botName}`, {
        description: err instanceof Error ? err.message : '请确认分身在线后重试',
      })
      throw err
    }
  }

  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="detail"
      eyebrow={
        <>
          <span className="font-mono font-semibold text-muted-foreground">{todo.id}</span>
          <StatusPill
            tone={
              todo.priority === 'P0'
                ? 'crimson'
                : todo.priority === 'P1'
                  ? 'primary'
                  : 'neutral'
            }
            size="xs"
          >
            {todo.priority}
          </StatusPill>
          <StatusPill tone="neutral" size="xs">
            {todo.source}
          </StatusPill>
        </>
      }
      title={todo.title}
      headerExtra={
        canDispatch ? (
          <PopConfirm
            side="bottom"
            align="end"
            mask
            title={`请 ${botName} ${dispatchMode === 'decompose' ? '拆解' : '推进'}这项任务？`}
            description={`${botName} 会结合任务背景帮你细化可执行步骤或继续往前推进。`}
            confirmLabel={dispatchMode === 'decompose' ? '开始拆解' : '开始推进'}
            confirmingLabel="通知中…"
            onConfirm={handleDispatchToAgent}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    disabled={busy || dispatchCooldown.active || isFrozen}
                    aria-label={todo.steps.length === 0 ? '请它拆解任务' : '请它推进任务'}
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary-border bg-primary-soft px-2.5 text-xs font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RiSparkling2Line className="size-3.5" aria-hidden="true" />
                    <span className="hidden font-mono tabular-nums sm:inline">
                      {dispatchCooldown.active
                        ? `推进中 · ${dispatchCooldown.remainingSec}s`
                        : todo.steps.length === 0
                          ? '请它拆解'
                          : '请它推进'}
                    </span>
                  </button>
                </span>
              </MossTooltip>
            }
          >
            <div className="grid grid-cols-2 gap-1.5 pt-0.5">
              {(
                [
                  ['advance', '推进执行'],
                  ['decompose', '拆解步骤'],
                ] as const
              ).map(([mode, label]) => {
                const active = dispatchMode === mode
                return (
                  <button
                    key={mode}
                    type="button"
                    onClick={() => setDispatchMode(mode)}
                    className={[
                      'inline-flex h-7 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border text-[11.5px] font-medium transition-colors',
                      active
                        ? 'border-primary bg-primary-soft font-semibold text-primary-ink'
                        : 'border-border bg-card text-muted-foreground hover:text-foreground',
                    ].join(' ')}
                  >
                    {label}
                  </button>
                )
              })}
            </div>
          </PopConfirm>
        ) : undefined
      }
      footer={
        <>
          <button
            type="button"
            onClick={() => onOpenChange(false)}
            className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
          >
            完成
          </button>

          <PopConfirm
            side="top"
            align="end"
            mask
            destructive
            triggerWrapperClassName="ml-auto"
            title="删除这项任务？"
            description={`将从任务板移除「${todo.title}」，已经产出的成品文件会安全保留在空间里。`}
            confirmLabel="确认删除"
            confirmingLabel="删除中…"
            onConfirm={handleDeleteConfirm}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    disabled={busy || isFrozen}
                    className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3 text-xs font-semibold text-crimson-ink transition-opacity hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RiDeleteBinLine className="size-3.5" aria-hidden="true" />
                    <span>删除任务</span>
                  </button>
                </span>
              </MossTooltip>
            }
          />
        </>
      }
    >
      {/* Description */}
      {todo.description ? (
        <div className="rounded-[var(--r-control)] border border-border bg-card p-3.5 text-[13px] leading-relaxed text-foreground shadow-[var(--shadow-sm)]">
          {todo.description}
        </div>
      ) : (
        <div className="text-xs text-subtle">暂无补充说明</div>
      )}

      {/* Quick Column Mover */}
      <section className="space-y-2">
        <div className="text-xs font-semibold text-muted-foreground">状态列（快捷流转）</div>
        <div className="flex flex-wrap gap-2">
          {COLUMN_OPTIONS.map((opt) => {
            const active = todo.column === opt.id
            return (
              <button
                key={opt.id}
                type="button"
                disabled={busy || active || isFrozen}
                onClick={() => void handleMoveColumn(opt.id)}
                className={[
                  'inline-flex h-8 cursor-pointer items-center rounded-[var(--r-control-sm)] border px-3 text-xs font-semibold transition-colors disabled:cursor-not-allowed',
                  active
                    ? 'border-primary bg-primary text-primary-foreground'
                    : 'border-border bg-card text-foreground hover:border-border-control hover:bg-surface-stage disabled:opacity-55',
                ].join(' ')}
              >
                {opt.label}
              </button>
            )
          })}
        </div>
      </section>

      {/* Interactive Subtasks with Visual Progress Ring + Segmented Bar */}
      <section className="space-y-2.5">
        <div className="flex items-center justify-between text-xs">
          <span className="font-semibold text-muted-foreground">子步骤进展</span>
          <span className="font-mono text-muted-foreground tabular-nums">
            {doneCount} / {todo.steps.length}
          </span>
        </div>

        {todo.steps.length > 0 && (
          <SubtaskProgressHeader steps={todo.steps} column={todo.column} />
        )}

        <div className="overflow-hidden rounded-[var(--r-control)] border border-border bg-card">
          {todo.steps.length === 0 ? (
            <div className="px-3.5 py-3 text-xs text-subtle">
              尚无子步骤，可在下方快速添加，或点击右上角「请它拆解」。
            </div>
          ) : (
            <div className="divide-y divide-border">
              {todo.steps.map((step, idx) => (
                <button
                  key={`${idx}-${step.text}`}
                  type="button"
                  disabled={busy}
                  onClick={() => void handleToggleStep(idx)}
                  className="flex w-full cursor-pointer items-center gap-2.5 px-3.5 py-2.5 text-left text-[13px] transition-colors hover:bg-surface-stage/70 disabled:cursor-not-allowed disabled:opacity-60"
                >
                  {step.done ? (
                    <RiCheckboxFill className="size-4 shrink-0 text-moss" aria-hidden="true" />
                  ) : (
                    <RiCheckboxBlankLine
                      className="size-4 shrink-0 text-subtle"
                      aria-hidden="true"
                    />
                  )}
                  <span
                    className={
                      step.done ? 'text-muted-foreground line-through' : 'text-foreground'
                    }
                  >
                    {step.text}
                  </span>
                </button>
              ))}
            </div>
          )}

          {/* Add step bar (IME-safe) */}
          <div className="border-t border-border bg-surface-stage/55 p-2.5">
            <div
              data-focus-shell=""
              className="flex items-center gap-2 rounded-[var(--r-control-sm)] border border-border-control bg-input-surface py-1 pr-1 pl-2.5"
            >
              <input
                data-plain-input=""
                type="text"
                aria-label="新增子步骤"
                value={newStepText}
                onChange={(e) => setNewStepText(e.target.value)}
                onCompositionStart={ime.onCompositionStart}
                onCompositionEnd={ime.onCompositionEnd}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !ime.isGuardedKey(e)) {
                    e.preventDefault()
                    void handleAddStep()
                  }
                }}
                placeholder="新增子步骤，按回车保存…"
                className="min-w-0 flex-1 bg-transparent text-xs text-foreground outline-none placeholder:text-subtle"
              />
              <button
                type="button"
                disabled={busy || !newStepText.trim()}
                onClick={() => void handleAddStep()}
                aria-label="添加子步骤"
                className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-border-control disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RiAddLine className="size-3.5" aria-hidden="true" />
                <span>添加</span>
              </button>
            </div>
          </div>
        </div>
      </section>

      {/* Tags */}
      {todo.tags.length > 0 && (
        <section className="space-y-1.5">
          <div className="text-xs font-semibold text-muted-foreground">标签</div>
          <div className="flex flex-wrap gap-1.5">
            {todo.tags.map((tg) => (
              <span
                key={tg}
                className="rounded-[5px] border border-border bg-surface-stage px-2 py-0.5 text-xs text-muted-foreground"
              >
                {tg}
              </span>
            ))}
          </div>
        </section>
      )}

      {/* Linked Session */}
      {(todo.agent || todo.session_slot) && (
        <section className="rounded-[var(--r-control)] border border-border bg-card p-3.5 shadow-[var(--shadow-sm)]">
          <div className="flex items-center justify-between gap-2 text-xs">
            <span className="inline-flex items-center gap-2 font-semibold text-foreground">
              <AgentIcon agent={todo.agent} size="sm" />
              <span>工作会话</span>
            </span>
            <StatusPill tone="moss" size="xs" dot pulse>
              {agentDisplayName(todo.agent)}
            </StatusPill>
          </div>
          <div className="mt-2 font-mono text-xs text-muted-foreground">
            slot = {todo.session_slot ?? 'unassigned'}
          </div>
        </section>
      )}

      {/* Linked Deliverables */}
      {todo.artifact_paths.length > 0 && (
        <section className="space-y-2">
          <div className="flex items-center justify-between gap-2">
            <div className="text-xs font-semibold text-muted-foreground">关联交付成品</div>
            {onNavigate && (
              <button
                type="button"
                onClick={() => {
                  onOpenChange(false)
                  onNavigate('/space?folder=gallery')
                }}
                className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1.5 py-0.5 text-[11px] font-medium text-primary-ink transition-colors hover:bg-primary-soft"
              >
                <span>在空间画廊查看</span>
                <RiExternalLinkLine className="size-3" aria-hidden="true" />
              </button>
            )}
          </div>
          <div className="space-y-2">
            {todo.artifact_paths.map((relPath) => {
              const url = `/api/v1/files/media?scope=outbox&path=${encodeURIComponent(relPath)}`
              return (
                <div
                  key={relPath}
                  className="flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-primary-border bg-primary-soft px-3.5 py-2.5 text-xs"
                >
                  <span className="inline-flex min-w-0 items-center gap-1.5 font-mono font-semibold text-primary-ink">
                    <RiAttachment2 className="size-3.5 shrink-0" aria-hidden="true" />
                    <span className="truncate">{basename(relPath)}</span>
                  </span>
                  <a
                    href={url}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-primary-border bg-card px-2 py-1 text-[11px] font-semibold text-primary-ink transition-colors hover:bg-card-soft"
                  >
                    <span>查看原件</span>
                    <RiExternalLinkLine className="size-3" aria-hidden="true" />
                  </a>
                </div>
              )
            })}
          </div>
        </section>
      )}
    </DetailSheet>
  )
}
