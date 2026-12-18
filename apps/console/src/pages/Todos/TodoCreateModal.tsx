import {
  RiAddLine,
  RiCloseLine,
  RiEditLine,
  RiSendPlane2Line,
  RiSparkling2Line,
} from '@remixicon/react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { useMemo, useRef, type FormEvent } from 'react'
import {
  AdaptiveTabSwitch,
  useComposingKeyGuard,
  type AdaptiveTabItem,
} from '../../components/larry-ui'
import { cn } from '../../lib/cn'
import type { TodoPriority } from '../../lib/types'

export type CreateModalMode = 'moss' | 'manual'

const PRIORITY_QUICK_OPTIONS: readonly { value: TodoPriority; label: string }[] = [
  { value: 'P0', label: 'P0 紧急' },
  { value: 'P1', label: 'P1 重要' },
  { value: 'P2', label: 'P2 常规' },
]

export interface TodoCreateModalProps {
  open: boolean
  botName: string
  createMode: CreateModalMode
  dispatchPrompt: string
  title: string
  priority: TodoPriority
  creating: boolean
  dispatchCooldownActive: boolean
  dispatchCooldownSec: number
  onOpenChange: (open: boolean) => void
  onModeChange: (next: CreateModalMode) => void
  onDispatchPromptChange: (next: string) => void
  onTitleChange: (next: string) => void
  onPriorityChange: (next: TodoPriority) => void
  onSubmit: (e?: FormEvent) => Promise<void>
}

export function TodoCreateModal({
  open,
  createMode,
  dispatchPrompt,
  title,
  priority,
  creating,
  dispatchCooldownActive,
  dispatchCooldownSec,
  onOpenChange,
  onModeChange,
  onDispatchPromptChange,
  onTitleChange,
  onPriorityChange,
  onSubmit,
}: Readonly<TodoCreateModalProps>) {
  const modalInputRef = useRef<HTMLTextAreaElement | null>(null)
  const manualTitleRef = useRef<HTMLInputElement | null>(null)
  const ime = useComposingKeyGuard()

  const createModeTabs = useMemo<readonly AdaptiveTabItem<CreateModalMode>[]>(
    () => [
      { value: 'moss', label: '交给我来办', icon: RiSparkling2Line },
      { value: 'manual', label: '手动记一条', icon: RiEditLine },
    ],
    [],
  )

  const submitDisabled =
    creating ||
    (createMode === 'moss'
      ? !dispatchPrompt.trim() || dispatchCooldownActive
      : !title.trim())

  let mossButtonLabel = '交给我来办'
  if (creating) mossButtonLabel = '接手中…'
  else if (dispatchCooldownActive) mossButtonLabel = `已接手 ${dispatchCooldownSec}s`

  return (
    <DialogPrimitive.Root open={open} onOpenChange={onOpenChange}>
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
                  onModeChange(next)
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
                {createMode === 'moss' ? '交给我来办' : '手动记一条任务'}
              </DialogPrimitive.Title>
              <DialogPrimitive.Description className="sr-only">
                说一句要办的事交给我拆解，或手动记一条。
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

          <form
            id="new-todo-form"
            onSubmit={(e) => void onSubmit(e)}
            className="space-y-3 bg-background/60 p-4"
          >
            {createMode === 'moss' ? (
              <>
                <label htmlFor="todo-dispatch-prompt" className="sr-only">
                  交给我来办的任务
                </label>
                <textarea
                  ref={modalInputRef}
                  id="todo-dispatch-prompt"
                  rows={4}
                  value={dispatchPrompt}
                  onChange={(e) => onDispatchPromptChange(e.target.value)}
                  onCompositionStart={ime.onCompositionStart}
                  onCompositionEnd={ime.onCompositionEnd}
                  onKeyDown={(e) => {
                    if (
                      e.key === 'Enter' &&
                      (e.metaKey || e.ctrlKey) &&
                      !ime.isGuardedKey(e)
                    ) {
                      e.preventDefault()
                      void onSubmit()
                    }
                  }}
                  placeholder={'直接说要办什么，我帮你拆解步骤并排进看板…\n例如：排查测试节点的 Slack 同步延迟，补回归单测并给结论'}
                  className="w-full resize-none rounded-[var(--r-control)] border border-border-control bg-input-surface px-3.5 py-2.5 text-[13.5px] leading-relaxed text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none"
                />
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
                  onChange={(e) => onTitleChange(e.target.value)}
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
                        onClick={() => onPriorityChange(opt.value)}
                        className={cn(
                          'inline-flex h-7 cursor-pointer items-center rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium transition-colors',
                          active
                            ? 'border-primary-border bg-primary-soft text-primary-ink'
                            : 'border-border-control bg-card text-muted-foreground hover:text-foreground',
                        )}
                      >
                        {opt.label}
                      </button>
                    )
                  })}
                </div>
              </div>
            )}

            <div className="flex items-center justify-between gap-2 pt-1">
              <span className="hidden font-mono text-xs text-subtle sm:inline">
                {createMode === 'moss' ? '⌘↵ 交给我' : '↵ 回车保存'}
              </span>
              <div className="ml-auto flex items-center gap-2">
                <button
                  type="button"
                  disabled={creating}
                  onClick={() => onOpenChange(false)}
                  className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] px-3 text-xs font-medium text-muted-foreground transition-[background-color,color,transform] duration-150 hover:bg-muted hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  取消
                </button>
                <button
                  type="submit"
                  disabled={submitDisabled}
                  className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-[background-color,transform] duration-150 hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  {createMode === 'moss' ? (
                    <>
                      <RiSendPlane2Line className="size-3.5" aria-hidden="true" />
                      <span className="font-mono tabular-nums">{mossButtonLabel}</span>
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
  )
}
