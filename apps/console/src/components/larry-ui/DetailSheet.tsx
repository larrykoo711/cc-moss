import { RiCloseLine } from '@remixicon/react'
import { Dialog } from 'radix-ui'
import { useRef, type ReactNode } from 'react'

export type DetailSheetSize = 'form' | 'detail' | 'wide' | 'split'

export interface DetailSheetProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: ReactNode
  description?: ReactNode
  leadingIcon?: ReactNode
  eyebrow?: ReactNode
  badges?: ReactNode
  headerExtra?: ReactNode
  footer?: ReactNode
  size?: DetailSheetSize
  children: ReactNode
}

const SIZE_CLASS: Record<DetailSheetSize, string> = {
  form: 'sm:max-w-[440px]',
  detail: 'sm:max-w-[560px]',
  wide: 'sm:max-w-[780px]',
  split: 'sm:max-w-[min(94vw,1220px)]',
}

/**
 * Radix Dialog right slide-over sheet following larry-ui drawer standards:
 * - Full dynamic height (`h-dvh`), `overscroll-contain` body, `Esc` to close
 * - Strictly left-aligned footer (`justify-start`) with safe-area padding
 */
export function DetailSheet({
  open,
  onOpenChange,
  title,
  description,
  leadingIcon,
  eyebrow,
  badges,
  headerExtra,
  footer,
  size = 'detail',
  children,
}: Readonly<DetailSheetProps>) {
  const contentRef = useRef<HTMLDivElement>(null)

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay
          data-slot="detail-sheet-overlay"
          className="larry-overlay-backdrop fixed inset-0 z-50 bg-[var(--mask-bg)] backdrop-blur-[4px]"
        />
        <Dialog.Content
          ref={contentRef}
          tabIndex={-1}
          onOpenAutoFocus={(e) => {
            e.preventDefault()
            contentRef.current?.focus({ preventScroll: true })
          }}
          data-slot="detail-sheet"
          data-size={size}
          className={[
            // motion-exception: split-editor drawer widens max-width on user toggle while content reflows cleanly
            'larry-drawer-right fixed inset-y-0 right-0 z-50 flex h-dvh w-full max-w-full flex-col border-l border-border bg-background text-foreground shadow-[var(--shadow-drawer)] outline-none transition-[max-width] duration-200 ease-out motion-reduce:transition-none',
            SIZE_CLASS[size],
          ].join(' ')}
        >
          <div className="flex shrink-0 flex-col gap-2 border-b border-border bg-card px-5 py-3.5">
            <div className="flex items-center justify-between gap-3">
              <div className="flex min-w-0 flex-1 items-center gap-3">
                {leadingIcon && <div className="shrink-0">{leadingIcon}</div>}
                <div className="min-w-0 flex-1 space-y-0.5">
                  {eyebrow && (
                    <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                      {eyebrow}
                    </div>
                  )}
                  <Dialog.Title className="font-brand flex items-center gap-2 text-[16px] font-semibold leading-snug tracking-[-0.02em] text-foreground">
                    {title}
                  </Dialog.Title>
                  {description ? (
                    <Dialog.Description asChild={typeof description !== 'string'}>
                      {typeof description === 'string' ? (
                        <p className="m-0 text-xs leading-relaxed text-muted-foreground">
                          {description}
                        </p>
                      ) : (
                        <div className="text-xs leading-relaxed text-muted-foreground">
                          {description}
                        </div>
                      )}
                    </Dialog.Description>
                  ) : (
                    <Dialog.Description className="sr-only">
                      {typeof title === 'string' ? title : '详情抽屉'}
                    </Dialog.Description>
                  )}
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-2">
                {headerExtra}
                {headerExtra && <span className="h-4 w-px bg-border" aria-hidden="true" />}
                <Dialog.Close asChild>
                  <button
                    type="button"
                    aria-label="关闭抽屉"
                    className="touch-target-44 inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                  >
                    <RiCloseLine className="size-4" aria-hidden="true" />
                  </button>
                </Dialog.Close>
              </div>
            </div>

            {badges && <div className="flex flex-wrap items-center gap-1.5">{badges}</div>}
          </div>

          <div className="scrollbar-slim flex-1 space-y-5 overflow-y-auto overscroll-contain px-5 py-5">
            {children}
          </div>

          {footer && (
            <div
              data-slot="detail-sheet-footer"
              className="flex shrink-0 flex-wrap items-center justify-start gap-2 border-t border-border bg-card px-5 py-3 pb-[max(0.75rem,env(safe-area-inset-bottom))]"
            >
              {footer}
            </div>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
