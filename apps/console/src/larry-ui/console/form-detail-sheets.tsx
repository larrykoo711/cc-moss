// @larry-ui-source: components/console/form-detail-sheets.tsx
import { RiAlertLine, RiArrowLeftLine, RiCheckLine, RiCloseLine } from '@remixicon/react'
import { Dialog } from 'radix-ui'
import {
  cloneElement,
  Fragment,
  isValidElement,
  useId,
  type FormEvent,
  type ReactNode,
} from 'react'
import { isComposingKey } from '../hooks/use-composed-input'
import { RowActionsMenu, type RowAction } from './data-table'
import {
  DRAWER_FOOTER_CLASS,
  DRAWER_SURFACE_CLASS,
  DRAWER_WIDTH,
  type DrawerWidthTier,
} from './drawer-standards'

export type FieldErrors = Record<string, string | undefined>

export interface SideSheetStep {
  key: string
  label: string
}

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export interface SideSheetProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  /** Subtitle/description rendered below title (accessible `Dialog.Description`). */
  description?: ReactNode
  /** Optional status/category badge tucked next to title. */
  badge?: ReactNode
  /** Optional overflow actions menu (`⋯`) mounted in header beside Close button. */
  headerActions?: readonly RowAction[]
  /** Optional back handler when stacked over a parent sheet. */
  onBack?: () => void
  widthTier?: DrawerWidthTier
  widthClassName?: string
  /** When true, outside click is guarded and an unsaved pill shows in the header. */
  dirty?: boolean
  /** Submitting / pending lock preventing accidental close. */
  submitting?: boolean
  /** Form submission handler. When supplied, wraps body + footer in `<form>` with left-aligned submit/cancel controls. */
  onSubmit?: () => void | Promise<void>
  submitLabel?: string
  submittingLabel?: string
  cancelLabel?: string
  submitDisabled?: boolean
  /** Multi-step wizard configuration; automatically renders numbered step bar + Prev/Next/Submit controls. */
  steps?: readonly SideSheetStep[]
  step?: number
  onStepChange?: (nextStep: number) => void
  allowJumpAhead?: boolean
  /** Optional step validation hook before advancing; return `false` to stay on current step. */
  onNext?: () => boolean | void
  nextLabel?: string
  prevLabel?: string
  /** Top-level inline error rendered in the trailing right slot of the left-aligned footer. */
  error?: string | null
  /** Additional left-aligned footer nodes (e.g. secondary links or reset actions). */
  footerExtra?: ReactNode
  /** Fully custom footer content (used for read-only detail sheets without `onSubmit`). */
  footer?: ReactNode
  dataSlot?: string
  children: ReactNode
}

/**
 * Unified right-hand SideSheet covering Detail, Form, and Multi-Step Wizard drawers via composable props:
 * - Pass `badge` / `headerActions` / `footer` for read-only inspection (`DetailSheet`)
 * - Pass `onSubmit` / `dirty` / `error` for validated forms (`FormSheet`)
 * - Pass `steps` / `step` / `onStepChange` for multi-step wizards (`StepSheet`)
 * - Strictly enforces `h-dvh` safe height + left-aligned F-pattern footer (`DRAWER_FOOTER_CLASS`).
 */
export function SideSheet({
  open,
  onOpenChange,
  title,
  description,
  badge,
  headerActions,
  onBack,
  widthTier,
  widthClassName,
  dirty = false,
  submitting = false,
  onSubmit,
  submitLabel = '保存更改',
  submittingLabel = '保存中…',
  cancelLabel = '取消',
  submitDisabled = false,
  steps,
  step = 0,
  onStepChange,
  allowJumpAhead = false,
  onNext,
  nextLabel = '下一步',
  prevLabel = '上一步',
  error,
  footerExtra,
  footer,
  dataSlot = 'side-sheet',
  children,
}: Readonly<SideSheetProps>) {
  const isWizard = Boolean(steps && steps.length > 0)
  const isForm = Boolean(onSubmit || isWizard)
  const isLastStep = !isWizard || step >= (steps?.length ?? 1) - 1
  const resolvedTier: DrawerWidthTier = widthTier ?? (isForm ? 'form' : 'detail')

  function handleOpenChange(next: boolean) {
    if (submitting) return
    onOpenChange(next)
  }

  function handleFormSubmit(e: FormEvent) {
    e.preventDefault()
    if (submitting || submitDisabled) return
    if (isWizard && !isLastStep) {
      if (onNext && onNext() === false) return
      onStepChange?.(step + 1)
      return
    }
    if (onSubmit) void onSubmit()
  }

  const headerContent = (
    <div
      data-slot={`${dataSlot}-header`}
      className="flex shrink-0 flex-col gap-3 border-b border-border px-4 py-3.5 sm:px-5"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <div className="flex flex-wrap items-center gap-1.5">
            {onBack && (
              <button
                type="button"
                aria-label="返回上一级"
                disabled={submitting}
                onClick={onBack}
                className="touch-target-44 -ml-1 inline-flex size-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiArrowLeftLine className="size-4" aria-hidden="true" />
              </button>
            )}
            <Dialog.Title className="truncate text-sm font-semibold text-foreground">
              {title}
            </Dialog.Title>
            {badge}
            {dirty && (
              <span className="rounded bg-warning-bg px-1.5 py-0.5 text-[10px] font-medium text-warning-foreground">
                未保存
              </span>
            )}
          </div>
          {description ? (
            <Dialog.Description className="text-xs text-muted-foreground">
              {description}
            </Dialog.Description>
          ) : (
            <Dialog.Description className="sr-only">{title}</Dialog.Description>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {headerActions && headerActions.length > 0 && (
            <RowActionsMenu actions={headerActions} label="更多操作" />
          )}
          <Dialog.Close asChild>
            <button
              type="button"
              aria-label="关闭抽屉"
              disabled={submitting}
              className="touch-target-44 inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
            >
              <RiCloseLine className="size-4" aria-hidden="true" />
            </button>
          </Dialog.Close>
        </div>
      </div>

      {isWizard && steps && (
        <ol
          data-slot="step-indicator"
          aria-label="配置步骤"
          className="flex flex-wrap items-center gap-x-1.5 gap-y-2 text-[11.5px]"
        >
          {steps.map((item, idx) => {
            const state = idx < step ? 'done' : idx === step ? 'active' : 'todo'
            const canJump = !submitting && Boolean(onStepChange) && (idx < step || (allowJumpAhead && idx !== step))
            const bullet = (
              <span
                className={joinClass(
                  'inline-flex size-4.5 shrink-0 items-center justify-center rounded-full font-mono text-[10px] tabular-nums transition-colors',
                  state === 'todo'
                    ? 'bg-secondary text-muted-foreground'
                    : 'bg-primary text-primary-foreground',
                )}
              >
                {state === 'done' ? <RiCheckLine className="size-3" aria-hidden /> : idx + 1}
              </span>
            )
            return (
              <Fragment key={item.key}>
                {idx > 0 && (
                  <span
                    aria-hidden
                    className={joinClass(
                      'h-px w-3 shrink-0 sm:w-4',
                      idx <= step ? 'bg-primary/50' : 'bg-border',
                    )}
                  />
                )}
                <li
                  data-state={state}
                  aria-current={state === 'active' ? 'step' : undefined}
                  className={joinClass(
                    'flex items-center',
                    state === 'active' ? 'font-medium text-foreground' : 'text-muted-foreground',
                  )}
                >
                  {canJump ? (
                    <button
                      type="button"
                      onClick={() => onStepChange?.(idx)}
                      className="flex min-h-7 cursor-pointer items-center gap-1.5 rounded-sm outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/40"
                    >
                      {bullet}
                      <span>{item.label}</span>
                    </button>
                  ) : (
                    <span className="flex min-h-7 items-center gap-1.5">
                      {bullet}
                      <span>{item.label}</span>
                    </span>
                  )}
                </li>
              </Fragment>
            )
          })}
        </ol>
      )}
    </div>
  )

  const bodyContent = (
    <div className="scrollbar-slim min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain px-4 py-4 sm:px-5">
      {children}
    </div>
  )

  const footerContent = isForm ? (
    <div data-slot={`${dataSlot}-footer`} className={DRAWER_FOOTER_CLASS}>
      <button
        type="submit"
        disabled={submitting || submitDisabled}
        className="inline-flex h-8 cursor-pointer items-center justify-center rounded-lg bg-primary px-3.5 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-45"
      >
        {isWizard && !isLastStep ? nextLabel : submitting ? submittingLabel : submitLabel}
      </button>
      {isWizard && step > 0 && onStepChange && (
        <button
          type="button"
          disabled={submitting}
          onClick={() => onStepChange(step - 1)}
          className="inline-flex h-8 cursor-pointer items-center justify-center rounded-lg border border-border bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-45"
        >
          {prevLabel}
        </button>
      )}
      <button
        type="button"
        disabled={submitting}
        onClick={() => handleOpenChange(false)}
        className="inline-flex h-8 cursor-pointer items-center justify-center rounded-lg border border-border bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-45"
      >
        {cancelLabel}
      </button>
      {footerExtra}
      <div
        role="alert"
        aria-live="assertive"
        className="ml-auto flex items-center gap-1 text-xs font-medium text-destructive"
      >
        {error ? (
          <>
            <RiAlertLine className="size-3.5 shrink-0" aria-hidden="true" />
            <span>{error}</span>
          </>
        ) : null}
      </div>
    </div>
  ) : footer ? (
    <div data-slot={`${dataSlot}-footer`} className={DRAWER_FOOTER_CLASS}>
      {footer}
    </div>
  ) : null

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-black/50 backdrop-blur-[1px]" />
        <Dialog.Content
          data-slot={dataSlot}
          data-dirty={dirty ? 'true' : undefined}
          onInteractOutside={(e) => {
            if (dirty || submitting) e.preventDefault()
          }}
          onEscapeKeyDown={(e) => {
            if (submitting || dirty || isComposingKey(e)) e.preventDefault()
          }}
          className={joinClass(
            'larry-drawer-right fixed inset-y-0 right-0 z-50 flex flex-col border-l border-border bg-card text-foreground shadow-xl outline-none',
            DRAWER_SURFACE_CLASS,
            widthClassName ?? DRAWER_WIDTH[resolvedTier],
          )}
        >
          {isForm ? (
            <form onSubmit={handleFormSubmit} className="flex h-full min-h-0 flex-col" noValidate>
              {headerContent}
              {bodyContent}
              {footerContent}
            </form>
          ) : (
            <>
              {headerContent}
              {bodyContent}
              {footerContent}
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

export interface FormSheetProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description?: string
  submitLabel?: string
  submittingLabel?: string
  cancelLabel?: string
  submitting?: boolean
  submitDisabled?: boolean
  /** When true, outside click / Escape requires explicit cancel or confirm. */
  dirty?: boolean
  /** Top-level form error displayed in the trailing right slot of the left-aligned footer. */
  error?: string | null
  onSubmit: () => void | Promise<void>
  widthTier?: DrawerWidthTier
  widthClassName?: string
  /** Optional back handler when stacked over a parent detail sheet. */
  onBack?: () => void
  footerExtra?: ReactNode
  children: ReactNode
}

/** Form preset over unified `SideSheet` (`widthTier="form"`, left-aligned submit/cancel footer). */
export function FormSheet(props: Readonly<FormSheetProps>) {
  return <SideSheet {...props} widthTier={props.widthTier ?? 'form'} dataSlot="form-sheet" />
}

/** Label + control + hint/error wrapper that auto-links id, aria-invalid, and aria-describedby. */
export function Field({
  label,
  hint,
  error,
  required = false,
  htmlFor,
  children,
  className,
}: Readonly<{
  label: string
  hint?: ReactNode
  error?: string
  required?: boolean
  htmlFor?: string
  children: ReactNode
  className?: string
}>) {
  const autoId = useId()
  const childEl = isValidElement<Record<string, unknown>>(children) ? children : null
  const childId =
    typeof childEl?.props.id === 'string' && childEl.props.id ? childEl.props.id : undefined
  const id = htmlFor ?? childId ?? autoId
  const errorId = error ? `${id}-error` : undefined
  const hintId = !error && hint ? `${id}-hint` : undefined
  const describedBy = errorId ?? hintId

  const isDirectControl =
    childEl !== null &&
    childEl.type !== Fragment &&
    (typeof childEl.type !== 'string' ||
      childEl.type === 'input' ||
      childEl.type === 'textarea' ||
      childEl.type === 'select')

  const renderedChildren = isDirectControl
    ? cloneElement(childEl, {
        ...(childId ? {} : { id }),
        ...(required && childEl.props['aria-required'] === undefined
          ? { 'aria-required': true }
          : {}),
        ...(error && childEl.props['aria-invalid'] === undefined ? { 'aria-invalid': true } : {}),
        ...(describedBy && childEl.props['aria-describedby'] === undefined
          ? { 'aria-describedby': describedBy }
          : {}),
      })
    : children

  return (
    <div
      data-slot="field"
      data-invalid={error ? 'true' : undefined}
      className={joinClass('flex flex-col gap-1', className)}
    >
      <label htmlFor={id} className="text-xs font-medium text-foreground">
        {label}
        {required && (
          <span aria-hidden="true" className="ml-0.5 text-destructive">
            *
          </span>
        )}
      </label>
      {renderedChildren}
      {error ? (
        <p id={errorId} role="alert" data-slot="field-error" className="text-[11px] text-destructive">
          {error}
        </p>
      ) : (
        hint && (
          <p id={hintId} className="text-[11px] text-muted-foreground">
            {hint}
          </p>
        )
      )}
    </div>
  )
}

/** Two-column paired field grid collapsing to 1 column on narrow mobile viewports. */
export function FieldRow({
  children,
  className,
}: Readonly<{
  children: ReactNode
  className?: string
}>) {
  return (
    <div
      data-slot="field-row"
      className={joinClass('grid grid-cols-1 gap-3 sm:grid-cols-2', className)}
    >
      {children}
    </div>
  )
}

export interface DetailSheetProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  subtitle?: ReactNode
  badge?: ReactNode
  headerActions?: readonly RowAction[]
  footer?: ReactNode
  widthTier?: DrawerWidthTier
  widthClassName?: string
  children: ReactNode
}

/** Read-only detail preset over unified `SideSheet` (`widthTier="detail"`, overflow actions menu). */
export function DetailSheet({ subtitle, ...rest }: Readonly<DetailSheetProps>) {
  return (
    <SideSheet
      {...rest}
      description={subtitle}
      widthTier={rest.widthTier ?? 'detail'}
      dataSlot="detail-sheet"
    />
  )
}
