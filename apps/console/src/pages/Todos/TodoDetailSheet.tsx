import {
  RiAddLine,
  RiAttachment2,
  RiCheckboxBlankLine,
  RiCheckboxFill,
  RiDeleteBinLine,
  RiExternalLinkLine,
} from '@remixicon/react'
import { useEffect, useState } from 'react'
import { AgentIcon, agentDisplayName } from '../../components/AgentIcon'
import { DetailSheet, StatusPill, useComposingKeyGuard } from '../../components/larry-ui'
import type { TodoColumn, TodoItem, TodoStep } from '../../lib/types'

export interface TodoDetailSheetProps {
  todo: TodoItem | null
  open: boolean
  onOpenChange: (open: boolean) => void
  onMove: (id: string, column: TodoColumn) => Promise<void>
  onUpdateSteps: (id: string, steps: TodoStep[]) => Promise<void>
  onDelete: (id: string) => Promise<void>
}

const COLUMN_OPTIONS: readonly { id: TodoColumn; label: string }[] = [
  { id: 'backlog', label: '待安排' },
  { id: 'doing', label: '正在做' },
  { id: 'review', label: '待过目' },
  { id: 'done', label: '已交差' },
]

function basename(path: string): string {
  const parts = path.split('/')
  return parts[parts.length - 1] || path
}

export function TodoDetailSheet({
  todo,
  open,
  onOpenChange,
  onMove,
  onUpdateSteps,
  onDelete,
}: Readonly<TodoDetailSheetProps>) {
  const [newStepText, setNewStepText] = useState('')
  const [busy, setBusy] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const ime = useComposingKeyGuard()

  useEffect(() => {
    setNewStepText('')
    setConfirmDelete(false)
  }, [todo?.id, open])

  if (!todo) {
    return (
      <DetailSheet open={false} onOpenChange={onOpenChange} title="">
        <div />
      </DetailSheet>
    )
  }

  const doneCount = todo.steps.filter((s) => s.done).length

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
    } finally {
      setBusy(false)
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
      footer={
        <>
          {confirmDelete ? (
            <>
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleDeleteConfirm()}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-crimson px-3.5 text-xs font-semibold text-destructive-foreground transition-opacity hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RiDeleteBinLine className="size-3.5" aria-hidden="true" />
                <span>确认删除此任务</span>
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => setConfirmDelete(false)}
                className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] border border-border bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-surface-stage disabled:cursor-not-allowed disabled:opacity-50"
              >
                取消
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                onClick={() => onOpenChange(false)}
                className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
              >
                完成
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => setConfirmDelete(true)}
                className="ml-auto inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3 text-xs font-semibold text-crimson-ink transition-opacity hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RiDeleteBinLine className="size-3.5" aria-hidden="true" />
                <span>删除任务</span>
              </button>
            </>
          )}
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
                disabled={busy || active}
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

      {/* Interactive Subtasks */}
      <section className="space-y-2">
        <div className="flex items-center justify-between text-xs">
          <span className="font-semibold text-muted-foreground">子步骤进展</span>
          <span className="font-mono text-muted-foreground tabular-nums">
            {doneCount} / {todo.steps.length}
          </span>
        </div>

        <div className="overflow-hidden rounded-[var(--r-control)] border border-border bg-card">
          {todo.steps.length === 0 ? (
            <div className="px-3.5 py-3 text-xs text-subtle">尚无子步骤，可在下方快速添加</div>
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
          <div className="flex items-center gap-2 border-t border-border bg-surface-stage/55 px-3 py-2">
            <input
              type="text"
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
              className="min-w-0 flex-1 bg-transparent text-xs text-foreground placeholder:text-subtle"
            />
            <button
              type="button"
              disabled={busy || !newStepText.trim()}
              onClick={() => void handleAddStep()}
              aria-label="添加子步骤"
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-border-control disabled:cursor-not-allowed disabled:opacity-45"
            >
              <RiAddLine className="size-3.5" aria-hidden="true" />
              <span>添加</span>
            </button>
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
          <div className="text-xs font-semibold text-muted-foreground">关联交付成品</div>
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
