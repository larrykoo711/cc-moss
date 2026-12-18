// @larry-ui-source: components/console/confirm-overlays.tsx
import { RiAlertLine, RiCloseLine } from '@remixicon/react'
import { Dialog, Popover } from 'radix-ui'
import {
  useEffect,
  useId,
  useRef,
  useState,
  type PointerEvent,
  type ReactNode,
  type RefObject,
} from 'react'
import { createPortal } from 'react-dom'
import { isComposingKey, useComposingKeyGuard } from '../hooks/use-composed-input'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

/**
 * Shared async confirmation runner:
 * - Sets pending=true while running
 * - Closes overlay on resolve
 * - Absorbs rejection so the dialog/bubble stays open for retry
 */
export async function runConfirm(
  onConfirm: () => void | Promise<void>,
  hooks: { setPending: (pending: boolean) => void; close: () => void },
): Promise<boolean> {
  hooks.setPending(true)
  try {
    await onConfirm()
    hooks.setPending(false)
    hooks.close()
    return true
  } catch {
    hooks.setPending(false)
    return false
  }
}

/** Shared Cancel + Primary/Destructive action button pair reused by ConfirmDialog and PopConfirmPanel. */
function ConfirmActionButtons({
  cancelLabel,
  confirmLabel,
  confirmingLabel,
  destructive,
  pending,
  confirmDisabled,
  compact = false,
  cancelRef,
  onCancel,
  onConfirm,
}: Readonly<{
  cancelLabel: string
  confirmLabel: string
  confirmingLabel: string
  destructive: boolean
  pending: boolean
  confirmDisabled: boolean
  compact?: boolean
  cancelRef?: RefObject<HTMLButtonElement | null>
  onCancel: () => void
  onConfirm: () => void
}>) {
  return (
    <div className={joinClass('flex items-center justify-end', compact ? 'mt-1 gap-1.5' : 'mt-5 gap-2')}>
      <button
        ref={cancelRef}
        type="button"
        disabled={pending}
        onClick={onCancel}
        className={joinClass(
          'inline-flex cursor-pointer items-center justify-center border border-border bg-card font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-45',
          compact ? 'h-7 rounded-md px-2.5 text-[11.5px]' : 'h-8 rounded-lg px-3 text-xs',
        )}
      >
        {cancelLabel}
      </button>
      <button
        type="button"
        disabled={pending || confirmDisabled}
        onClick={onConfirm}
        className={joinClass(
          'inline-flex cursor-pointer items-center justify-center font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-45',
          compact ? 'h-7 rounded-md px-2.5 text-[11.5px]' : 'h-8 rounded-lg px-3.5 text-xs',
          destructive
            ? 'bg-destructive text-destructive-foreground hover:bg-destructive/90'
            : 'bg-primary text-primary-foreground hover:bg-primary-hover',
        )}
      >
        {pending ? confirmingLabel : confirmLabel}
      </button>
    </div>
  )
}

export interface ConfirmDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description?: ReactNode
  confirmLabel?: string
  confirmingLabel?: string
  cancelLabel?: string
  destructive?: boolean
  confirmDisabled?: boolean
  /** Optional exact keyword typing guard for high-risk actions (replaces separate DestructiveConfirm). */
  confirmKeyword?: string
  /** Optional custom helper text rendered above the keyword confirmation input. */
  keywordHint?: ReactNode
  onConfirm: () => void | Promise<void>
  children?: ReactNode
}

/**
 * Unified async ConfirmDialog supporting standard, destructive, and exact-keyword typing confirmation
 * via composable props (`destructive`, `confirmKeyword`, `keywordHint`).
 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  confirmingLabel,
  cancelLabel = '取消',
  destructive = false,
  confirmDisabled = false,
  confirmKeyword,
  keywordHint,
  onConfirm,
  children,
}: Readonly<ConfirmDialogProps>) {
  const [pending, setPending] = useState(false)
  const pendingRef = useRef(false)
  const [typed, setTyped] = useState('')
  const keywordInputId = useId()
  const cancelRef = useRef<HTMLButtonElement | null>(null)
  const ime = useComposingKeyGuard()

  function updatePending(next: boolean) {
    pendingRef.current = next
    setPending(next)
  }

  useEffect(() => {
    if (!open) setTyped('')
  }, [open])

  const hasKeyword = Boolean(confirmKeyword)
  const keywordMatched = !hasKeyword || typed.trim() === confirmKeyword
  const effectiveDestructive = destructive || hasKeyword
  const resolvedConfirmLabel = confirmLabel ?? (hasKeyword ? '永久删除' : '确认')
  const resolvedConfirmingLabel = confirmingLabel ?? (hasKeyword ? '删除中…' : '处理中…')

  function handleOpenChange(next: boolean, force = false) {
    if ((pendingRef.current || pending) && !force) return
    onOpenChange(next)
  }

  function triggerConfirm() {
    if (pendingRef.current) return
    void runConfirm(onConfirm, {
      setPending: updatePending,
      close: () => handleOpenChange(false, true),
    })
  }

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-black/60 backdrop-blur-[1px]" />
        <Dialog.Content
          data-slot="confirm-dialog"
          role={effectiveDestructive ? 'alertdialog' : undefined}
          onOpenAutoFocus={(e) => {
            if (effectiveDestructive && !hasKeyword && cancelRef.current) {
              e.preventDefault()
              cancelRef.current.focus()
            }
          }}
          onInteractOutside={(e) => {
            if (pendingRef.current || pending) e.preventDefault()
          }}
          onEscapeKeyDown={(e) => {
            if (pendingRef.current || pending || isComposingKey(e)) e.preventDefault()
          }}
          className="larry-dialog-surface fixed top-1/2 left-1/2 z-50 max-h-[calc(100dvh-2rem)] w-[min(420px,calc(100%-2rem))] -translate-x-1/2 -translate-y-1/2 overflow-y-auto overscroll-contain rounded-xl border border-border bg-card p-5 text-foreground shadow-xl outline-none"
        >
          <div className="flex items-start justify-between gap-3">
            <div className="flex items-start gap-2.5">
              {effectiveDestructive && (
                <span className="mt-0.5 inline-flex size-7 shrink-0 items-center justify-center rounded-lg bg-destructive/12 text-destructive">
                  <RiAlertLine className="size-4" aria-hidden="true" />
                </span>
              )}
              <div className="space-y-1">
                <Dialog.Title className="text-sm font-semibold text-foreground">
                  {title}
                </Dialog.Title>
                {description ? (
                  <Dialog.Description className="text-xs leading-relaxed text-muted-foreground">
                    {description}
                  </Dialog.Description>
                ) : (
                  <Dialog.Description className="sr-only">{title}</Dialog.Description>
                )}
              </div>
            </div>
            <Dialog.Close asChild>
              <button
                type="button"
                aria-label="关闭确认框"
                disabled={pending}
                className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiCloseLine className="size-4" aria-hidden="true" />
              </button>
            </Dialog.Close>
          </div>

          {hasKeyword && confirmKeyword && (
            <div className="mt-3.5 space-y-1.5">
              <label htmlFor={keywordInputId} className="block text-xs text-muted-foreground">
                {keywordHint ?? (
                  <>
                    请输入{' '}
                    <code className="rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-[11px] font-semibold text-foreground">
                      {confirmKeyword}
                    </code>{' '}
                    以确认操作
                  </>
                )}
              </label>
              <input
                id={keywordInputId}
                type="text"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                onCompositionStart={ime.onCompositionStart}
                onCompositionEnd={ime.onCompositionEnd}
                onKeyDown={(e) => {
                  if (
                    e.key === 'Enter' &&
                    !ime.isGuardedKey(e) &&
                    keywordMatched &&
                    !pending &&
                    !confirmDisabled
                  ) {
                    e.preventDefault()
                    triggerConfirm()
                  }
                }}
                placeholder={confirmKeyword}
                aria-label={`输入 ${confirmKeyword} 以确认`}
                autoComplete="off"
                spellCheck={false}
                className="h-8.5 w-full rounded-lg border border-border-control bg-input-surface px-3 font-mono text-base text-foreground outline-none focus-visible:border-destructive focus-visible:ring-2 focus-visible:ring-destructive/25 sm:text-xs"
              />
            </div>
          )}

          {children && <div className="mt-3.5">{children}</div>}

          <ConfirmActionButtons
            cancelLabel={cancelLabel}
            confirmLabel={resolvedConfirmLabel}
            confirmingLabel={resolvedConfirmingLabel}
            destructive={effectiveDestructive}
            pending={pending}
            confirmDisabled={confirmDisabled || !keywordMatched}
            cancelRef={cancelRef}
            onCancel={() => handleOpenChange(false)}
            onConfirm={triggerConfirm}
          />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

/** High-risk destructive confirm preset delegating directly to unified `ConfirmDialog` (`confirmKeyword`). */
export function DestructiveConfirm({
  keyword,
  ...rest
}: Readonly<{
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description?: ReactNode
  keyword: string
  keywordHint?: string
  confirmLabel?: string
  confirmingLabel?: string
  onConfirm: () => void | Promise<void>
}>) {
  return <ConfirmDialog {...rest} destructive confirmKeyword={keyword} />
}

export interface PopConfirmCopy {
  title: string
  description?: ReactNode
  confirmLabel?: string
  confirmingLabel?: string
  cancelLabel?: string
  destructive?: boolean
  confirmDisabled?: boolean
}

export function PopConfirmPanel({
  title,
  description,
  confirmLabel = '确认',
  confirmingLabel = '处理中…',
  cancelLabel = '取消',
  destructive = false,
  confirmDisabled = false,
  pending,
  onCancel,
  onConfirm,
  children,
}: Readonly<
  PopConfirmCopy & {
    pending: boolean
    onCancel: () => void
    onConfirm: () => void
    children?: ReactNode
  }
>) {
  return (
    <div
      data-slot="pop-confirm"
      data-pending={pending ? 'true' : undefined}
      role="group"
      aria-label={title}
      className="flex flex-col gap-2"
    >
      <p className="text-xs font-semibold text-foreground">{title}</p>
      {description && (
        <div className="text-[11.5px] leading-relaxed text-muted-foreground">{description}</div>
      )}
      {children}
      <ConfirmActionButtons
        cancelLabel={cancelLabel}
        confirmLabel={confirmLabel}
        confirmingLabel={confirmingLabel}
        destructive={destructive}
        pending={pending}
        confirmDisabled={confirmDisabled}
        compact
        onCancel={onCancel}
        onConfirm={onConfirm}
      />
    </div>
  )
}

/**
 * Scoped mask that dims only the enclosing [role="dialog"] when opened inside a drawer,
 * preventing double-backdrop darkening of the underlying page.
 */
function PopConfirmMask({
  from,
  onDismiss,
}: Readonly<{
  from: HTMLElement | null
  onDismiss: () => void
}>) {
  if (typeof document === 'undefined') return null
  const host = from?.closest<HTMLElement>('[role="dialog"]') ?? null
  const dismiss = (event: PointerEvent<HTMLDivElement>) => {
    event.preventDefault()
    event.stopPropagation()
    onDismiss()
  }
  return host
    ? createPortal(
        <div
          data-slot="pop-confirm-mask"
          aria-hidden
          className="absolute inset-0 z-10 cursor-pointer bg-black/15"
          onPointerDown={dismiss}
        />,
        host,
      )
    : createPortal(
        <div
          data-slot="pop-confirm-mask"
          aria-hidden
          className="fixed inset-0 z-[49] cursor-pointer bg-black/20"
          onPointerDown={dismiss}
        />,
        document.body,
      )
}

/**
 * Inline confirmation popover anchored directly to the action control so the user
 * never loses sight of the target row or drawer field.
 */
export function PopConfirm({
  trigger,
  open: openProp,
  onOpenChange,
  onConfirm,
  side = 'bottom',
  align = 'end',
  mask = false,
  className,
  triggerWrapperClassName,
  children,
  ...copy
}: Readonly<
  PopConfirmCopy & {
    trigger: ReactNode
    open?: boolean
    onOpenChange?: (open: boolean) => void
    onConfirm: () => void | Promise<void>
    side?: 'top' | 'right' | 'bottom' | 'left'
    align?: 'start' | 'center' | 'end'
    mask?: boolean
    className?: string
    /** Optional className forwarded to the trigger wrapper `<span>` (e.g. `'ml-auto'` inside Flex footers). */
    triggerWrapperClassName?: string
    children?: ReactNode
  }
>) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false)
  const [pending, setPending] = useState(false)
  const pendingRef = useRef(false)
  const triggerWrapRef = useRef<HTMLSpanElement | null>(null)
  const isControlled = openProp !== undefined
  const open = isControlled ? openProp : uncontrolledOpen

  function updatePending(next: boolean) {
    pendingRef.current = next
    setPending(next)
  }

  function setOpen(next: boolean, force = false) {
    if ((pendingRef.current || pending) && !force) return
    if (next && !force) {
      const buttons = triggerWrapRef.current?.querySelectorAll('button')
      if (buttons && buttons.length === 1 && buttons[0]?.disabled) {
        return
      }
    }
    if (!isControlled) setUncontrolledOpen(next)
    onOpenChange?.(next)
  }

  function handleConfirm() {
    if (pendingRef.current) return
    void runConfirm(onConfirm, {
      setPending: updatePending,
      close: () => setOpen(false, true),
    })
  }

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <span ref={triggerWrapRef} className={joinClass('inline-flex', triggerWrapperClassName)}>
        <Popover.Trigger asChild>{trigger}</Popover.Trigger>
      </span>
      {mask && open && (
        <PopConfirmMask from={triggerWrapRef.current} onDismiss={() => setOpen(false)} />
      )}
      <Popover.Portal>
        <Popover.Content
          side={side}
          align={align}
          sideOffset={8}
          collisionPadding={12}
          tabIndex={-1}
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            const target = event.currentTarget ?? event.target
            if (target instanceof HTMLElement) {
              target.focus({ preventScroll: true })
            }
          }}
          data-instant-open="true"
          onInteractOutside={(e) => {
            if (pendingRef.current || pending) e.preventDefault()
          }}
          onEscapeKeyDown={(e) => {
            if (pendingRef.current || pending || isComposingKey(e)) e.preventDefault()
          }}
          className={joinClass(
            'console-popover-surface relative z-[55] w-[268px] max-w-[calc(100vw-2rem)] rounded-xl border border-border bg-popover p-3.5 text-popover-foreground shadow-lg outline-none',
            className,
          )}
        >
          <Popover.Arrow asChild width={14} height={7}>
            <svg
              viewBox="0 0 14 7"
              aria-hidden="true"
              data-slot="pop-confirm-arrow"
              className="block overflow-visible"
            >
              <polygon points="0,-0.5 14,-0.5 14,1 7,7 0,1" className="fill-popover" />
              <polyline
                points="0,0.5 7,6.8 14,0.5"
                fill="none"
                className="stroke-border"
                strokeWidth={1}
                strokeLinejoin="round"
              />
            </svg>
          </Popover.Arrow>
          <PopConfirmPanel
            {...copy}
            pending={pending}
            onCancel={() => setOpen(false)}
            onConfirm={handleConfirm}
          >
            {children}
          </PopConfirmPanel>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}
