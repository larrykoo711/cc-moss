// @larry-ui-source: components/console/display-feedback-kit.tsx
import {
  RiBarChartBoxLine,
  RiCheckLine,
  RiErrorWarningLine,
  RiFileCopyLine,
  RiInboxLine,
  RiLock2Line,
  RiRefreshLine,
  RiWifiOffLine,
} from '@remixicon/react'
import { Tooltip } from 'radix-ui'
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FocusEvent as ReactFocusEvent,
  type ReactElement,
  type ReactNode,
} from 'react'
import { useCopy } from '../hooks/use-copy'
import { usePrefersReducedMotion } from '../hooks/use-media-query'
import { DASH } from './format-smart-units'
import { computeUndoCountdown } from './notify'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

/** Label-value pair row for detail sheets and summary cards. */
export function KeyValue({
  label,
  value,
  mono = false,
  align = 'between',
  className,
}: Readonly<{
  label: string
  value: ReactNode
  mono?: boolean
  align?: 'between' | 'stack'
  className?: string
}>) {
  const rendered =
    value === null || value === undefined || value === '' ? (
      <span className="text-muted-foreground">{DASH}</span>
    ) : (
      value
    )
  if (align === 'stack') {
    return (
      <div data-slot="key-value" className={joinClass('flex flex-col gap-0.5', className)}>
        <dt className="text-[11px] font-medium text-muted-foreground">{label}</dt>
        <dd
          className={joinClass(
            'text-xs text-foreground break-words',
            mono && 'font-mono tabular-nums',
          )}
        >
          {rendered}
        </dd>
      </div>
    )
  }
  return (
    <div
      data-slot="key-value"
      className={joinClass('flex items-baseline justify-between gap-4 py-1 text-xs', className)}
    >
      <dt className="shrink-0 text-muted-foreground">{label}</dt>
      <dd
        className={joinClass(
          'min-w-0 text-right text-foreground break-words',
          mono && 'font-mono tabular-nums',
        )}
      >
        {rendered}
      </dd>
    </div>
  )
}

export type CopyButtonVariant = 'outline' | 'ghost' | 'primary'
export type CopyButtonSize = 'xs' | 'sm' | 'md'

/**
 * Unified copy button powered by `useCopy`:
 * - Supports `'outline' | 'ghost' | 'primary'` variants & `'xs' | 'sm' | 'md'` sizes
 * - Supports `iconOnly` (with Tier-3 450ms Radix Tooltip, zero native `title=`) and `revealOnGroupHover`
 * - Fixed min-width in labeled mode prevents layout jitter when toggling to copied state.
 */
export function CopyButton({
  value,
  label = '复制',
  copiedLabel = '已复制',
  ariaLabel,
  iconOnly = false,
  variant = 'outline',
  size = 'sm',
  revealOnGroupHover = false,
  onCopied,
  onError,
  className,
}: Readonly<{
  value: string | (() => string)
  label?: string
  copiedLabel?: string
  ariaLabel?: string
  iconOnly?: boolean
  variant?: CopyButtonVariant
  size?: CopyButtonSize
  revealOnGroupHover?: boolean
  onCopied?: () => void
  onError?: (err: unknown) => void
  className?: string
}>) {
  const { copied, copy } = useCopy(value, { onCopied, onError })
  const activeLabel = copied ? copiedLabel : label

  const sizeClass = iconOnly
    ? size === 'xs'
      ? 'size-6 rounded'
      : size === 'md'
        ? 'size-8 rounded-lg'
        : 'size-7 rounded-md'
    : size === 'xs'
      ? 'h-6 min-w-[56px] rounded px-1.5 text-[11px]'
      : size === 'md'
        ? 'h-8 min-w-[74px] rounded-lg px-2.5 text-xs'
        : 'h-7 min-w-[68px] rounded-md px-2 text-xs'

  const variantClass =
    variant === 'ghost'
      ? 'border-transparent bg-transparent text-muted-foreground hover:bg-accent hover:text-foreground'
      : variant === 'primary'
        ? 'border-transparent bg-primary text-primary-foreground hover:bg-primary-hover'
        : 'border-border bg-card text-foreground hover:bg-accent'

  const iconSize = size === 'xs' ? 'size-3' : 'size-3.5'

  const button = (
    <button
      type="button"
      data-slot="copy-button"
      aria-label={ariaLabel ?? (iconOnly ? activeLabel : undefined)}
      onClick={(e) => {
        e.stopPropagation()
        void copy()
      }}
      className={joinClass(
        'inline-flex shrink-0 cursor-pointer items-center justify-center gap-1.5 border font-medium transition-[background-color,border-color,color,opacity,transform] duration-150',
        sizeClass,
        variantClass,
        revealOnGroupHover &&
          'opacity-0 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] group-focus-within:opacity-100 group-focus-within:delay-0 [@media(hover:none)]:opacity-75',
        copied && (variant === 'primary' ? 'opacity-100' : 'border-success/40 text-success opacity-100'),
        className,
      )}
    >
      {/* Dual-icon DOM cross-fade (scale 0.25 -> 1, opacity 0 -> 1, blur 4px -> 0) */}
      <span
        className={joinClass('larry-icon-swap shrink-0', iconSize)}
        aria-hidden="true"
      >
        <span
          className={joinClass(
            'larry-icon-swap-item',
            variant === 'primary' ? 'text-primary-foreground/85' : 'text-muted-foreground',
          )}
          data-active={copied ? 'false' : 'true'}
        >
          <RiFileCopyLine className={iconSize} aria-hidden="true" />
        </span>
        <span
          className="larry-icon-swap-item"
          data-active={copied ? 'true' : 'false'}
        >
          <RiCheckLine className={iconSize} aria-hidden="true" />
        </span>
      </span>
      {!iconOnly && <span>{activeLabel}</span>}
    </button>
  )

  const srStatus = (
    <span role="status" aria-live="polite" className="sr-only">
      {copied ? copiedLabel : ''}
    </span>
  )

  if (!iconOnly) {
    return (
      <>
        {button}
        {srStatus}
      </>
    )
  }

  return (
    <>
      <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
        <Tooltip.Root>
          <Tooltip.Trigger asChild>{button}</Tooltip.Trigger>
          <Tooltip.Portal>
            <Tooltip.Content
              sideOffset={6}
              className="z-50 max-w-[220px] origin-[var(--radix-tooltip-content-transform-origin)] rounded-md border border-border bg-popover px-2 py-1 text-[11px] text-popover-foreground shadow-sm break-words [overflow-wrap:anywhere]"
            >
              {activeLabel}
            </Tooltip.Content>
          </Tooltip.Portal>
        </Tooltip.Root>
      </Tooltip.Provider>
      {srStatus}
    </>
  )
}

export type StateFallbackKind =
  | 'empty'
  | 'loading'
  | 'error'
  | 'no-permission'
  | '404'
  | '403'
  | '500'
  | 'offline'

export type ErrorPageKind = '404' | '403' | '500' | 'offline'

const FALLBACK_DEFAULTS: Record<
  Exclude<StateFallbackKind, 'loading'>,
  { code?: string; title: string; description?: string; destructive?: boolean }
> = {
  empty: {
    title: '暂无数据',
  },
  error: {
    title: '加载失败，请重试',
    destructive: true,
  },
  'no-permission': {
    title: '当前角色无权查看该维度统计',
  },
  '404': {
    code: '404',
    title: '页面不存在',
    description: '请求的资源可能已移动或已被移除，请检查地址后重试。',
    destructive: true,
  },
  '403': {
    code: '403',
    title: '无访问权限',
    description: '当前账号缺少访问该工作区的角色权限，请联系管理员授权。',
    destructive: true,
  },
  '500': {
    code: '500',
    title: '服务暂时不可用',
    description: '后端服务返回异常响应，请稍后重试或复制排查信息。',
    destructive: true,
  },
  offline: {
    code: 'OFFLINE',
    title: '网络连接已断开',
    description: '检测到当前处于离线状态，恢复联网后将自动重新同步。',
    destructive: true,
  },
}

/**
 * Unified state fallback primitive covering EmptyState, ErrorPage, and ChartPlaceholder:
 * - `state`: `'empty' | 'loading' | 'error' | 'no-permission' | '404' | '403' | '500' | 'offline'`
 * - `layout`: `'card'` (dashed empty surface), `'page'` (solid card with status code), `'chart'` (fixed-height zero-CLS panel)
 */
export function StateFallback({
  state,
  layout = 'card',
  title,
  description,
  icon,
  height,
  compact = false,
  announce,
  onRetry,
  retryLabel,
  action,
  dataSlot = 'state-fallback',
  className,
}: Readonly<{
  state: StateFallbackKind
  layout?: 'card' | 'page' | 'chart'
  title?: string
  description?: string
  icon?: ReactNode
  height?: number
  compact?: boolean
  announce?: boolean
  onRetry?: () => void
  retryLabel?: string
  action?: ReactNode
  dataSlot?: string
  className?: string
}>) {
  if (state === 'loading') {
    return (
      <div
        data-slot={dataSlot}
        data-state="loading"
        role="status"
        aria-busy="true"
        aria-label={title ?? 'Loading'}
        style={height ? { height } : undefined}
        className={joinClass(
          'flex items-end gap-2 rounded-xl border border-border bg-card p-4',
          !height && 'h-48',
          className,
        )}
      >
        {[42, 68, 54, 84, 60, 74, 48, 66].map((h, i) => (
          <div
            key={i}
            aria-hidden="true"
            className="larry-shimmer flex-1 rounded-t-md"
            style={{ height: `${h}%` }}
          />
        ))}
      </div>
    )
  }

  const defaults = FALLBACK_DEFAULTS[state]
  const resolvedTitle = title ?? defaults.title
  const resolvedDesc = description ?? (layout === 'page' ? defaults.description : undefined)
  const isErrorTone = Boolean(defaults.destructive)

  const DefaultIcon =
    state === '403' || state === 'no-permission'
      ? RiLock2Line
      : state === 'offline'
        ? RiWifiOffLine
        : isErrorTone
          ? RiErrorWarningLine
          : layout === 'chart'
            ? RiBarChartBoxLine
            : RiInboxLine

  if (layout === 'chart') {
    const shouldAlert = isErrorTone && announce !== false
    return (
      <div
        data-slot={dataSlot}
        data-state={state}
        role={shouldAlert ? 'alert' : undefined}
        style={height ? { height } : undefined}
        className={joinClass(
          'flex flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-border bg-card/60 px-4 text-center',
          className,
        )}
      >
        {icon ?? (
          <DefaultIcon
            className={joinClass('size-5', isErrorTone ? 'text-destructive' : 'text-muted-foreground/70')}
            aria-hidden="true"
          />
        )}
        <p className="text-xs text-muted-foreground">{resolvedTitle}</p>
        {onRetry && (
          <button
            type="button"
            onClick={onRetry}
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-md border border-border bg-card px-2.5 text-xs font-medium text-foreground hover:bg-accent"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>{retryLabel ?? '重试'}</span>
          </button>
        )}
        {action}
      </div>
    )
  }

  if (layout === 'page') {
    const isAlert = isErrorTone && announce === true
    return (
      <div
        data-slot={dataSlot}
        data-kind={state}
        role={isAlert ? 'alert' : 'region'}
        aria-label={isAlert ? undefined : resolvedTitle}
        className={joinClass(
          'flex flex-col items-center justify-center rounded-xl border border-border bg-card px-6 py-10 text-center',
          className,
        )}
      >
        <div className="mb-3 flex size-10 items-center justify-center rounded-full bg-destructive/10 text-destructive">
          {icon ?? <DefaultIcon className="size-5" aria-hidden="true" />}
        </div>
        {defaults.code && (
          <span className="font-mono text-[11px] font-semibold tracking-wider text-muted-foreground">
            {defaults.code}
          </span>
        )}
        <h3 className="mt-1 text-sm font-semibold text-foreground">{resolvedTitle}</h3>
        {resolvedDesc && (
          <p className="mt-1 max-w-md text-xs leading-relaxed text-muted-foreground">
            {resolvedDesc}
          </p>
        )}
        {(onRetry || action) && (
          <div className="mt-4 flex flex-wrap items-center justify-center gap-2">
            {onRetry && (
              <button
                type="button"
                onClick={onRetry}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary-hover"
              >
                <RiRefreshLine className="size-3.5" aria-hidden="true" />
                <span>{retryLabel ?? '重新加载'}</span>
              </button>
            )}
            {action}
          </div>
        )}
      </div>
    )
  }

  const shouldAlertCard = isErrorTone && announce !== false
  return (
    <div
      data-slot={dataSlot}
      role={shouldAlertCard ? 'alert' : undefined}
      className={joinClass(
        'flex flex-col items-center justify-center rounded-xl border border-dashed border-border bg-card/50 text-center',
        compact ? 'px-4 py-7' : 'px-6 py-12',
        className,
      )}
    >
      <div className="mb-2 flex size-9 items-center justify-center rounded-lg bg-muted text-muted-foreground">
        {icon ?? <DefaultIcon className="size-4.5" aria-hidden="true" />}
      </div>
      <p className="text-[13px] font-medium text-foreground">{resolvedTitle}</p>
      {resolvedDesc && (
        <p className="mt-1 max-w-sm text-xs leading-relaxed text-muted-foreground">
          {resolvedDesc}
        </p>
      )}
      {action && <div className="mt-3">{action}</div>}
    </div>
  )
}

/** Empty state preset delegating directly to unified `StateFallback(state="empty")`. */
export function EmptyState({
  title,
  description,
  icon,
  action,
  compact = false,
  className,
}: Readonly<{
  title: string
  description?: string
  icon?: ReactNode
  action?: ReactNode
  compact?: boolean
  className?: string
}>) {
  return (
    <StateFallback
      state="empty"
      layout="card"
      title={title}
      description={description}
      icon={icon}
      action={action}
      compact={compact}
      dataSlot="empty-state"
      className={className}
    />
  )
}

/** Error page preset delegating directly to unified `StateFallback(layout="page")`. */
export function ErrorPage({
  kind = '500',
  title,
  description,
  announce,
  onRetry,
  retryLabel,
  action,
  className,
}: Readonly<{
  kind?: ErrorPageKind
  title?: string
  description?: string
  announce?: boolean
  onRetry?: () => void
  retryLabel?: string
  action?: ReactNode
  className?: string
}>) {
  return (
    <StateFallback
      state={kind}
      layout="page"
      title={title}
      description={description}
      announce={announce}
      onRetry={onRetry}
      retryLabel={retryLabel}
      action={action}
      dataSlot="error-page"
      className={className}
    />
  )
}

/** Shape-matched shimmer skeleton for high-density tables. */
export function TableSkeleton({
  rows = 5,
  columns = 4,
  className,
}: Readonly<{
  rows?: number
  columns?: number
  className?: string
}>) {
  return (
    <div
      data-slot="table-skeleton"
      role="status"
      aria-busy="true"
      aria-label="Loading table"
      className={joinClass('overflow-hidden rounded-xl border border-border bg-card', className)}
    >
      <div
        aria-hidden="true"
        className="grid gap-3 border-b border-border bg-muted/40 px-4 py-2.5"
        style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
      >
        {Array.from({ length: columns }).map((_, idx) => (
          <div key={idx} className="larry-shimmer h-3 w-1/2 rounded" />
        ))}
      </div>
      <div aria-hidden="true" className="divide-y divide-border/75">
        {Array.from({ length: rows }).map((_, rIdx) => (
          <div
            key={rIdx}
            className="grid items-center gap-3 px-4 py-3"
            style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
          >
            {Array.from({ length: columns }).map((__, cIdx) => (
              <div
                key={cIdx}
                className="larry-shimmer h-3.5 rounded"
                style={{ width: cIdx === 0 ? '82%' : `${54 + ((rIdx + cIdx) % 3) * 14}%` }}
              />
            ))}
          </div>
        ))}
      </div>
    </div>
  )
}

/** Lightweight collapsible JSON inspector with one-click copy. */
export function JsonBlock({
  value,
  title = 'JSON',
  maxLines = 18,
  className,
}: Readonly<{
  value: unknown
  title?: string
  maxLines?: number
  className?: string
}>) {
  const [expanded, setExpanded] = useState(false)
  const formatted = useMemo(() => {
    if (typeof value === 'string') return value
    try {
      return JSON.stringify(value, null, 2)
    } catch {
      return String(value)
    }
  }, [value])

  const lines = useMemo(() => formatted.split('\n'), [formatted])
  const collapsible = lines.length > maxLines
  const shown = collapsible && !expanded ? lines.slice(0, maxLines).join('\n') : formatted

  return (
    <div
      data-slot="json-block"
      className={joinClass('overflow-hidden rounded-xl border border-border bg-card', className)}
    >
      <div className="flex items-center justify-between gap-2 border-b border-border bg-muted/40 px-3 py-1.5">
        <span className="font-mono text-[11px] font-medium tabular-nums text-muted-foreground">
          {title} · {lines.length} lines
        </span>
        <div className="flex items-center gap-1.5">
          {collapsible && (
            <button
              type="button"
              aria-expanded={expanded}
              onClick={() => setExpanded((v) => !v)}
              className="h-6 cursor-pointer rounded px-2 text-[11px] font-medium tabular-nums text-muted-foreground hover:bg-accent hover:text-foreground"
            >
              {expanded ? '收起' : `展开全部 (${lines.length})`}
            </button>
          )}
          <CopyButton value={formatted} iconOnly />
        </div>
      </div>
      <pre className="scrollbar-slim overflow-x-auto overscroll-x-contain p-3 font-mono text-[11.5px] leading-5 text-foreground">
        <code>{shown}</code>
      </pre>
    </div>
  )
}

/**
 * Effective-vs-baseline diff renderer:
 * - inherited: plain mono
 * - overridden: gold effective value + struck-through baseline + Radix Tooltip
 * - unset with baseline: dimmed baseline + ↓ inheritance marker
 * - absent: em-dash (never 0)
 */
export function DiffValue<T>({
  value,
  baseline,
  override,
  format,
  align = 'right',
  className,
}: Readonly<{
  value: T | null | undefined
  baseline?: T | null | undefined
  override: boolean
  format: (v: T) => string
  align?: 'left' | 'right'
  className?: string
}>) {
  if (value == null && baseline == null) {
    return (
      <span
        data-slot="diff-value"
        data-empty=""
        className={joinClass('font-mono text-xs tabular-nums text-muted-foreground', className)}
      >
        {DASH}
      </span>
    )
  }

  if (value == null && !override) {
    const baseText = format(baseline as T)
    return (
      <Tooltip.Provider delayDuration={450}>
        <Tooltip.Root>
          <Tooltip.Trigger asChild>
            <span
              tabIndex={0}
              data-slot="diff-value"
              data-inherited=""
              className={joinClass(
                'inline-flex cursor-help items-baseline gap-0.5 rounded font-mono text-xs tabular-nums text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring',
                align === 'right' ? 'justify-end' : 'justify-start',
                className,
              )}
            >
              <span>{baseText}</span>
              <span aria-hidden className="text-[10px]">
                ↓
              </span>
            </span>
          </Tooltip.Trigger>
          <Tooltip.Portal>
            <Tooltip.Content
              sideOffset={6}
              className="z-50 max-w-[240px] origin-[var(--radix-tooltip-content-transform-origin)] rounded-md border border-border bg-popover px-2.5 py-1.5 font-mono text-[11px] text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
            >
              未设，继承基准：{baseText}
            </Tooltip.Content>
          </Tooltip.Portal>
        </Tooltip.Root>
      </Tooltip.Provider>
    )
  }

  const shown = value == null ? DASH : format(value)
  if (!override) {
    return (
      <span
        data-slot="diff-value"
        className={joinClass('font-mono text-xs tabular-nums text-foreground', className)}
      >
        {shown}
      </span>
    )
  }

  const baseText = baseline == null ? '未设' : format(baseline)
  return (
    <Tooltip.Provider delayDuration={450}>
      <Tooltip.Root>
        <Tooltip.Trigger asChild>
          <span
            tabIndex={0}
            data-slot="diff-value"
            data-override=""
            className={joinClass(
              'inline-flex cursor-help items-baseline gap-1 rounded font-mono text-xs tabular-nums outline-none focus-visible:ring-2 focus-visible:ring-ring',
              align === 'right' ? 'justify-end' : 'justify-start',
              className,
            )}
          >
            <span className="font-medium text-warning-foreground">{shown}</span>
            <span
              data-slot="diff-baseline"
              className="text-[10px] text-muted-foreground line-through"
            >
              {baseText}
            </span>
          </span>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content
            sideOffset={6}
            className="z-50 max-w-[240px] origin-[var(--radix-tooltip-content-transform-origin)] rounded-md border border-border bg-popover px-2.5 py-1.5 font-mono text-[11px] whitespace-pre-line text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
          >
            {`基准：${baseText}\n覆盖：${shown}`}
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </Tooltip.Provider>
  )
}

/* -------------------------------------------------------------------------- */
/* UndoToast + showUndoToast (Live Countdown, Hover/Focus Pause, Single-Lock) */
/* -------------------------------------------------------------------------- */

export interface UndoToastSecondaryAction {
  label: string
  onClick: () => void | Promise<void>
}

export interface UndoToastProps {
  /** Primary status message (e.g. "Moved to trash" / "Archived 3 items"). */
  message: ReactNode
  /** Optional concise secondary line below the message. */
  description?: ReactNode
  /** Countdown window in ms before auto-dismissing (defaults to `5000`). */
  durationMs?: number
  /** Undo button accessible & visible label (defaults to the localized Undo label, without countdown digits). */
  undoLabel?: string
  /** Callback invoked at most once when the user clicks the Undo button. */
  onUndo: () => void | Promise<void>
  /** Optional secondary compact action beside the Undo button (e.g. "Always route here"). */
  secondaryAction?: UndoToastSecondaryAction
  /** Dismiss handler invoked when countdown expires or after an action completes. */
  onDismiss?: () => void
  /** Dismiss immediately after `onUndo` resolves (defaults to `true`). */
  dismissOnUndo?: boolean
  /** Optional leading icon override (`null` hides the default check glyph). */
  icon?: ReactNode | null
  className?: string
}

/**
 * Compact reversible-action toast with:
 * - Right-aligned `tabular-nums` live seconds readout (`5s -> 1s`) separated from the Undo button's accessible name
 * - GPU-composited `2.5px` linear shrinking bottom progress bar (`bg-primary`)
 * - Automatic hover (`onMouseEnter`) and keyboard-focus (`onFocusCapture`) pause with exact millisecond resume
 * - Single-execution async-safe lock preventing duplicate undo invocations on rapid double-clicks
 */
export function UndoToast({
  message,
  description,
  durationMs = 5000,
  undoLabel = '撤销',
  onUndo,
  secondaryAction,
  onDismiss,
  dismissOnUndo = true,
  icon,
  className,
}: Readonly<UndoToastProps>) {
  const safeDuration = Math.max(500, durationMs)
  const reducedMotion = usePrefersReducedMotion()
  const [seconds, setSeconds] = useState<number>(() =>
    computeUndoCountdown(safeDuration, safeDuration).seconds,
  )
  const [paused, setPaused] = useState(false)
  const [busy, setBusy] = useState(false)

  const barRef = useRef<HTMLDivElement | null>(null)
  const remainingRef = useRef<number>(safeDuration)
  const startedAtRef = useRef<number>(0)
  const hoveredRef = useRef(false)
  const focusedRef = useRef(false)
  const lockedRef = useRef(false)
  const dismissRef = useRef(onDismiss)
  dismissRef.current = onDismiss

  const syncPaused = useCallback(() => {
    const nextPaused = hoveredRef.current || focusedRef.current
    setPaused(nextPaused)
  }, [])

  useEffect(() => {
    if (lockedRef.current) return

    const bar = barRef.current
    if (paused) {
      if (startedAtRef.current > 0) {
        const elapsed = Date.now() - startedAtRef.current
        remainingRef.current = Math.max(0, remainingRef.current - elapsed)
        startedAtRef.current = 0
      }
      const snap = computeUndoCountdown(remainingRef.current, safeDuration)
      setSeconds(snap.seconds)
      if (bar) {
        bar.style.transition = 'none'
        bar.style.transform = `scaleX(${snap.ratio})`
      }
      return
    }

    const rem = remainingRef.current
    if (rem <= 0) {
      lockedRef.current = true
      dismissRef.current?.()
      return
    }

    startedAtRef.current = Date.now()
    const initialSnap = computeUndoCountdown(rem, safeDuration)
    setSeconds(initialSnap.seconds)

    let rafId: number | null = null
    if (bar) {
      if (reducedMotion) {
        bar.style.transition = 'none'
        bar.style.transform = `scaleX(${initialSnap.ratio})`
      } else {
        bar.style.transition = 'none'
        bar.style.transform = `scaleX(${initialSnap.ratio})`
        if (typeof requestAnimationFrame === 'function') {
          rafId = requestAnimationFrame(() => {
            rafId = null
            if (!barRef.current || lockedRef.current) return
            barRef.current.style.transition = `transform ${rem}ms linear`
            barRef.current.style.transform = 'scaleX(0)'
          })
        }
      }
    }

    const tick = window.setInterval(() => {
      if (lockedRef.current || startedAtRef.current <= 0) return
      const currentRem = Math.max(0, remainingRef.current - (Date.now() - startedAtRef.current))
      const snap = computeUndoCountdown(currentRem, safeDuration)
      setSeconds((prev) => (prev === snap.seconds ? prev : snap.seconds))
      if (reducedMotion && barRef.current) {
        barRef.current.style.transform = `scaleX(${snap.ratio})`
      }
    }, 150)

    const expireTimer = window.setTimeout(() => {
      if (lockedRef.current) return
      remainingRef.current = 0
      startedAtRef.current = 0
      setSeconds(0)
      lockedRef.current = true
      dismissRef.current?.()
    }, rem)

    return () => {
      if (rafId !== null && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(rafId)
      }
      window.clearInterval(tick)
      window.clearTimeout(expireTimer)
      if (startedAtRef.current > 0 && !lockedRef.current) {
        remainingRef.current = Math.max(
          0,
          remainingRef.current - (Date.now() - startedAtRef.current),
        )
        startedAtRef.current = 0
      }
    }
  }, [paused, safeDuration, reducedMotion])

  const handleRunLocked = useCallback(
    async (action: () => void | Promise<void>, shouldDismiss: boolean) => {
      if (lockedRef.current) return
      lockedRef.current = true
      setBusy(true)
      try {
        await action()
      } finally {
        if (shouldDismiss) dismissRef.current?.()
      }
    },
    [],
  )

  const handleBlurCapture = (e: ReactFocusEvent<HTMLDivElement>) => {
    const nextTarget = e.relatedTarget
    if (nextTarget instanceof Node && e.currentTarget.contains(nextTarget)) return
    focusedRef.current = false
    syncPaused()
  }

  return (
    <div
      role="status"
      aria-live="polite"
      data-slot="undo-toast"
      data-paused={paused ? 'true' : 'false'}
      onMouseEnter={() => {
        hoveredRef.current = true
        syncPaused()
      }}
      onMouseLeave={() => {
        hoveredRef.current = false
        syncPaused()
      }}
      onFocusCapture={() => {
        focusedRef.current = true
        syncPaused()
      }}
      onBlurCapture={handleBlurCapture}
      className={joinClass(
        'relative flex w-full min-w-[280px] max-w-[440px] items-center gap-2.5 overflow-hidden rounded-[var(--r-popover,10px)] border border-border bg-popover px-3.5 py-2.5 text-popover-foreground shadow-lg',
        className,
      )}
    >
      {icon !== null && (
        <span
          aria-hidden="true"
          className="inline-flex size-5 shrink-0 items-center justify-center rounded-full bg-brand-accent-bg text-brand-accent-text"
        >
          {icon ?? <RiCheckLine className="size-3.5" aria-hidden="true" />}
        </span>
      )}

      <div className="min-w-0 flex-1">
        <div className="truncate text-xs font-medium text-popover-foreground">{message}</div>
        {description && (
          <div className="mt-0.5 truncate text-[11px] text-muted-foreground">{description}</div>
        )}
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        <span
          aria-hidden="true"
          data-slot="undo-toast-countdown"
          className="min-w-[1.5rem] text-right font-mono text-[11px] tabular-nums text-muted-foreground"
        >
          {seconds}s
        </span>

        {secondaryAction && (
          <button
            type="button"
            disabled={busy}
            data-slot="undo-toast-secondary"
            onClick={() => void handleRunLocked(secondaryAction.onClick, true)}
            className="inline-flex h-7 shrink-0 cursor-pointer items-center rounded-[var(--r-control-sm,6px)] border border-border bg-card px-2 text-[11px] font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-55"
          >
            {secondaryAction.label}
          </button>
        )}

        <button
          type="button"
          disabled={busy}
          data-slot="undo-toast-action"
          onClick={() => void handleRunLocked(onUndo, dismissOnUndo)}
          className="inline-flex h-7 shrink-0 cursor-pointer items-center rounded-[var(--r-control-sm,6px)] bg-primary px-2.5 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55"
        >
          {undoLabel}
        </button>
      </div>

      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 bottom-0 h-[2.5px] overflow-hidden bg-muted/60"
      >
        <div
          ref={barRef}
          data-slot="undo-toast-progress"
          className="h-full w-full origin-left bg-primary"
          style={{ transform: 'scaleX(1)' }}
        />
      </div>
    </div>
  )
}

export interface SonnerCustomToastLike {
  custom: (
    renderer: (id: string | number) => ReactElement,
    opts?: Record<string, unknown>,
  ) => string | number
  dismiss: (id?: string | number) => void
}

export interface ShowUndoToastOptions extends Omit<UndoToastProps, 'onDismiss'> {
  /** Optional dedupe toast ID forwarded to Sonner. */
  id?: string | number
  /** Extra Sonner `toast.custom` options (e.g. `position`). */
  toastOptions?: Record<string, unknown>
}

/**
 * Convenience Sonner adapter that mounts `<UndoToast />` with `duration: Infinity` so
 * hover/focus pause stays strictly synchronized between the visual bar, countdown seconds,
 * and auto-dismiss timer.
 */
export function showUndoToast(
  toastImpl: SonnerCustomToastLike,
  options: Readonly<ShowUndoToastOptions>,
): string | number {
  const { id, toastOptions, ...undoProps } = options
  return toastImpl.custom(
    (toastId) => (
      <UndoToast {...undoProps} onDismiss={() => toastImpl.dismiss(toastId)} />
    ),
    {
      ...toastOptions,
      ...(id !== undefined ? { id } : {}),
      duration: Infinity,
    },
  )
}

export {
  ErrorState,
  ErrorStateIllustration,
  FriendlyErrorState,
  type ErrorStateProps,
  type ErrorStateVariant,
  type FriendlyErrorStateProps,
} from './error-state'
export {
  extractErrorMessage,
  extractRefCode,
  formatActionError,
  isAuthExpiredError,
  isNotFoundError,
  isPermissionDeniedError,
  isTransientFetchError,
  isUnsafeTechnicalMessage,
  parseFriendlyError,
  type ErrorStateKind,
  type ErrorStateLocale,
  type ParseFriendlyErrorOptions,
  type ParsedFriendlyError,
} from './error-sanitizer'
