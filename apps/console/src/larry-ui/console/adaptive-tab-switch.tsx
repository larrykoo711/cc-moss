// @larry-ui-source: components/console/adaptive-tab-switch.tsx
import { RiArrowDownSLine, RiCheckLine, RiCloseLine } from '@remixicon/react'
import { Dialog, Popover, Tooltip } from 'radix-ui'
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentType,
  type KeyboardEvent,
  type ReactNode,
} from 'react'

export type AdaptiveTabVariant = 'pill-tabs' | 'segmented'
export type AdaptiveTabSize = 'sm' | 'md' | 'lg'
export type AdaptiveCollapseStrategy = 'auto' | 'sm' | 'md' | 'lg' | 'xl' | '2xl' | 'never'

const COLLAPSE_BREAKPOINT_PX: Record<'sm' | 'md' | 'lg' | 'xl' | '2xl', number> = {
  sm: 640,
  md: 768,
  lg: 1024,
  xl: 1280,
  '2xl': 1536,
}

/** Subpixel rounding tolerance (px) before auto-collapsing on wide flex bars. */
const COLLAPSE_TOLERANCE_PX = 2

export interface AdaptiveTabItem<T extends string = string> {
  value: T
  label: string
  icon?: ComponentType<{ className?: string; 'aria-hidden'?: boolean | 'true' | 'false' }>
  /** Optional count badge rendered inside both expanded pills and collapsed trigger/menu. */
  count?: number | string
  disabled?: boolean
  /** Reason shown in tooltip (expanded) or inline subtitle (collapsed dropdown/sheet) when disabled. */
  disabledHint?: string
}

export interface AdaptiveTabLayoutInfo {
  collapsed: boolean
  availableWidth: number
  neededWidth: number
}

export interface AdaptiveTabSwitchProps<T extends string = string> {
  value: T
  onChange: (value: T) => void
  items: readonly AdaptiveTabItem<T>[]
  /** Accessible name for tablist / radiogroup and collapsed trigger/sheet header. */
  label: string
  /** `pill-tabs` = sliding ink pill with brand-mark text (role="tablist"); `segmented` = sliding card thumb (role="radiogroup"). */
  variant?: AdaptiveTabVariant
  /** Height tier strictly matched between expanded track and collapsed trigger (`deltaH = 0px`). */
  size?: AdaptiveTabSize
  /** Minimum extra room (px) required before re-expanding from collapsed state (default 16px, prevents threshold flicker). */
  hysteresisPx?: number
  /**
   * Collapse strategy: `'auto'` (container ResizeObserver), breakpoint (`'sm'..'2xl'`), or `'never'` (always expanded).
   * When placed on the right side of a flex header/toolbar, prefer `'lg'` or `'md'` paired with `align="end"`,
   * and avoid wrapping `collapseStrategy="auto"` inside `w-fit shrink-0`.
   */
  collapseStrategy?: AdaptiveCollapseStrategy
  /** Optional viewport width fallback below which the control always stays collapsed. */
  forceCollapseBelowPx?: number
  /** Optional leading icon rendered inside the collapsed dropdown trigger button. */
  triggerPrefixIcon?: ReactNode
  /** On mobile (`< 640px`), switch collapsed menu from Popover to auto-height Bottom Sheet when `items.length >= mobileSheetThreshold` (default 5). */
  mobileSheetThreshold?: number
  /** Accessible label for the mobile bottom sheet close button. */
  closeLabel?: string
  /** Alignment of the desktop/tablet collapsed dropdown popover. */
  align?: 'start' | 'center' | 'end'
  disabled?: boolean
  /** Optional callback firing whenever measured widths or collapsed state changes. */
  onLayoutChange?: (info: AdaptiveTabLayoutInfo) => void
  className?: string
}

const SIZE_TOKENS: Record<
  AdaptiveTabSize,
  {
    height: string
    trackPad: string
    inset: string
    btn: string
    trigger: string
    icon: string
    count: string
  }
> = {
  sm: {
    height: 'h-8',
    trackPad: 'p-1',
    inset: 'inset-y-1',
    btn: 'h-6 px-2.5 text-xs gap-1.5',
    trigger: 'h-8 px-2.5 text-xs gap-1.5',
    icon: 'size-3.5',
    count: 'px-1.5 text-[10px] leading-4',
  },
  md: {
    height: 'h-9',
    trackPad: 'p-1',
    inset: 'inset-y-1',
    btn: 'h-7 px-3 text-[13px] gap-1.5',
    trigger: 'h-9 px-3 text-[13px] gap-2',
    icon: 'size-3.5',
    count: 'px-1.5 text-[10.5px] leading-4',
  },
  lg: {
    height: 'h-10',
    trackPad: 'p-1.5',
    inset: 'inset-y-1.5',
    btn: 'h-7 px-3.5 text-sm gap-2',
    trigger: 'h-10 px-3.5 text-sm gap-2',
    icon: 'size-4',
    count: 'px-1.5 text-[11px] leading-[18px]',
  },
}

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function useIsSmallViewport(): boolean {
  const [small, setSmall] = useState(false)
  useEffect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return
    const mq = window.matchMedia('(max-width: 639.98px)')
    const sync = () => setSmall(mq.matches)
    sync()
    mq.addEventListener('change', sync)
    return () => mq.removeEventListener('change', sync)
  }, [])
  return small
}

/**
 * Container-width-driven adaptive Tab Switch (`expanded ↔ collapsed dropdown`):
 * - Uses `ResizeObserver` on the host container + an offscreen invisible clone (`aria-hidden`)
 *   to measure the exact pixel width `neededWidth` of the expanded strip (including icons & count badges).
 * - Collapses when `availableWidth < neededWidth` and re-expands only when
 *   `availableWidth >= neededWidth + hysteresisPx` (default `16px`) to eliminate threshold flicker.
 * - Preserves strict `deltaH = 0px` height parity across `sm` (32px), `md` (36px), and `lg` (40px).
 * - Supports `pill-tabs` (`role="tablist"`, sliding ink pill) and `segmented` (`role="radiogroup"`, sliding card thumb),
 *   plus automatic mobile Bottom Sheet (`!h-auto max-h-[75dvh]`) when `< 640px` and `items.length >= 5`.
 */
export function AdaptiveTabSwitch<T extends string = string>({
  value,
  onChange,
  items,
  label,
  variant = 'pill-tabs',
  size = 'sm',
  hysteresisPx = 16,
  collapseStrategy = 'auto',
  forceCollapseBelowPx,
  triggerPrefixIcon,
  mobileSheetThreshold = 5,
  closeLabel,
  align = 'start',
  disabled = false,
  onLayoutChange,
  className,
}: Readonly<AdaptiveTabSwitchProps<T>>) {
  const hostRef = useRef<HTMLDivElement>(null)
  const measureRef = useRef<HTMLDivElement>(null)
  const trackRef = useRef<HTMLDivElement>(null)
  const itemRefs = useRef<Record<string, HTMLButtonElement | null>>({})
  const menuItemRefs = useRef<Record<string, HTMLButtonElement | null>>({})
  const isSmallViewport = useIsSmallViewport()

  const isNeverCollapse = collapseStrategy === 'never'
  const isBreakpointCollapse = collapseStrategy !== 'auto' && collapseStrategy !== 'never'
  const isIntrinsicWidth = isNeverCollapse || isBreakpointCollapse

  const resolvedForcePx =
    forceCollapseBelowPx ??
    (isBreakpointCollapse ? COLLAPSE_BREAKPOINT_PX[collapseStrategy] : undefined)

  const [collapsed, setCollapsed] = useState(false)
  const [open, setOpen] = useState(false)
  const [indicator, setIndicator] = useState<{ left: number; width: number; animate: boolean } | null>(
    null,
  )
  const collapsedRef = useRef(false)
  const itemsSig = items.map((it) => it.value).join('\0')
  const prevItemsSigRef = useRef(itemsSig)
  const prevValueRef = useRef(value)
  const prevCollapsedRef = useRef(collapsed)

  const sz = SIZE_TOKENS[size]
  const activeItem = items.find((item) => item.value === value) ?? items[0]
  const useMobileSheet = isSmallViewport && items.length >= mobileSheetThreshold

  const evaluateWidth = useCallback(() => {
    if (isNeverCollapse) {
      if (collapsedRef.current) {
        collapsedRef.current = false
        setCollapsed(false)
        setOpen(false)
      }
      return
    }

    if (isBreakpointCollapse) {
      const vw =
        typeof window !== 'undefined'
          ? Math.min(window.innerWidth, document.documentElement?.clientWidth || window.innerWidth)
          : Number.POSITIVE_INFINITY
      const mqMatches =
        resolvedForcePx !== undefined &&
        typeof window !== 'undefined' &&
        typeof window.matchMedia === 'function'
          ? window.matchMedia(`(max-width: ${resolvedForcePx - 0.02}px)`).matches
          : false
      const next =
        resolvedForcePx !== undefined && (mqMatches || vw < resolvedForcePx)
      if (next !== collapsedRef.current) {
        collapsedRef.current = next
        setCollapsed(next)
        if (!next) setOpen(false)
      }
      onLayoutChange?.({
        collapsed: next,
        availableWidth: Number.isFinite(vw) ? vw : 0,
        neededWidth: resolvedForcePx ?? 0,
      })
      return
    }

    const host = hostRef.current
    const measurer = measureRef.current
    if (!host || !measurer) return

    const available = Math.floor(host.getBoundingClientRect().width)
    const needed = Math.ceil(Math.max(measurer.getBoundingClientRect().width, measurer.scrollWidth))
    if (available <= 0 || needed <= 0) return

    const forcedByViewport =
      resolvedForcePx !== undefined &&
      typeof window !== 'undefined' &&
      window.innerWidth < resolvedForcePx

    const prev = collapsedRef.current
    const next = forcedByViewport
      ? true
      : prev
        ? available < needed + hysteresisPx
        : available + COLLAPSE_TOLERANCE_PX < needed

    if (next !== prev) {
      collapsedRef.current = next
      setCollapsed(next)
      if (!next) setOpen(false)
    }
    onLayoutChange?.({ collapsed: next, availableWidth: available, neededWidth: needed })
  }, [isNeverCollapse, isBreakpointCollapse, resolvedForcePx, hysteresisPx, onLayoutChange])

  useLayoutEffect(() => {
    if (isNeverCollapse) {
      evaluateWidth()
      return
    }
    if (isBreakpointCollapse) {
      evaluateWidth()
      if (typeof window === 'undefined') return
      window.addEventListener('resize', evaluateWidth)
      const mq =
        resolvedForcePx !== undefined && typeof window.matchMedia === 'function'
          ? window.matchMedia(`(max-width: ${resolvedForcePx - 0.02}px)`)
          : null
      mq?.addEventListener('change', evaluateWidth)
      return () => {
        window.removeEventListener('resize', evaluateWidth)
        mq?.removeEventListener('change', evaluateWidth)
      }
    }
    const host = hostRef.current
    const measurer = measureRef.current
    if (!host || !measurer) return
    evaluateWidth()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(evaluateWidth)
    ro.observe(host)
    ro.observe(measurer)
    if (resolvedForcePx !== undefined && typeof window !== 'undefined') {
      window.addEventListener('resize', evaluateWidth)
      return () => {
        ro.disconnect()
        window.removeEventListener('resize', evaluateWidth)
      }
    }
    return () => ro.disconnect()
  }, [evaluateWidth, items, size, variant, isNeverCollapse, isBreakpointCollapse, resolvedForcePx])

  // Measure active sliding pill / thumb whenever expanded, value, or items change.
  // Only animate smoothly when `value` changes within the same item set; snap cleanly
  // on initial mount, uncollapse, or item-list structural change to prevent bounce-back.
  useLayoutEffect(() => {
    if (collapsed) {
      prevCollapsedRef.current = true
      return
    }
    const track = trackRef.current
    if (!track) return

    const sameItemSet = prevItemsSigRef.current === itemsSig
    const valueChanged = prevValueRef.current !== value
    const wasCollapsed = prevCollapsedRef.current
    prevItemsSigRef.current = itemsSig
    prevValueRef.current = value
    prevCollapsedRef.current = false

    const shouldAnimate = sameItemSet && valueChanged && !wasCollapsed

    const measureIndicator = (animate: boolean) => {
      const activeEl = track.querySelector<HTMLElement>('[data-active="true"]')
      if (!activeEl) {
        setIndicator((prev) => (prev === null ? prev : null))
        return
      }
      const nextLeft = activeEl.offsetLeft
      const nextWidth = activeEl.offsetWidth
      setIndicator((prev) => {
        if (prev && prev.left === nextLeft && prev.width === nextWidth && prev.animate === animate) {
          return prev
        }
        return { left: nextLeft, width: nextWidth, animate: Boolean(prev) && animate }
      })
    }

    measureIndicator(shouldAnimate)
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(() => measureIndicator(false))
    ro.observe(track)
    return () => ro.disconnect()
  }, [collapsed, value, itemsSig, size, variant])

  function handleKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    if (disabled) return
    const enabled = items.filter((it) => !it.disabled)
    if (enabled.length === 0) return
    const curIdx = enabled.findIndex((it) => it.value === value)
    let nextIdx = -1
    if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
      nextIdx = curIdx >= 0 ? (curIdx + 1) % enabled.length : 0
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
      nextIdx = curIdx >= 0 ? (curIdx - 1 + enabled.length) % enabled.length : enabled.length - 1
    } else if (e.key === 'Home') {
      nextIdx = 0
    } else if (e.key === 'End') {
      nextIdx = enabled.length - 1
    }
    if (nextIdx >= 0) {
      e.preventDefault()
      const target = enabled[nextIdx]
      if (target) {
        onChange(target.value)
        itemRefs.current[target.value]?.focus()
      }
    }
  }

  function handleMenuKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    if (disabled) return
    const enabled = items.filter((it) => !it.disabled)
    if (enabled.length === 0) return
    const focusedIdx = enabled.findIndex((it) => menuItemRefs.current[it.value] === document.activeElement)
    const baseIdx = focusedIdx >= 0 ? focusedIdx : enabled.findIndex((it) => it.value === value)
    let nextIdx = -1
    if (e.key === 'ArrowDown') {
      nextIdx = baseIdx >= 0 ? (baseIdx + 1) % enabled.length : 0
    } else if (e.key === 'ArrowUp') {
      nextIdx = baseIdx >= 0 ? (baseIdx - 1 + enabled.length) % enabled.length : enabled.length - 1
    } else if (e.key === 'Home') {
      nextIdx = 0
    } else if (e.key === 'End') {
      nextIdx = enabled.length - 1
    }
    if (nextIdx >= 0) {
      e.preventDefault()
      const target = enabled[nextIdx]
      if (target) menuItemRefs.current[target.value]?.focus()
    }
  }

  function renderCountBadge(
    count: number | string | undefined,
    active: boolean,
    mode: 'expanded' | 'trigger' | 'menu',
  ) {
    if (count === undefined) return null
    const toneClass =
      mode === 'expanded' && active && variant === 'pill-tabs'
        ? 'bg-brand-mark/20 text-brand-mark'
        : mode === 'menu' && active
          ? 'bg-brand-accent/12 text-brand-accent'
          : 'bg-foreground/8 text-muted-foreground'
    return (
      <span
        className={joinClass(
          'inline-flex shrink-0 items-center justify-center rounded-full font-mono font-medium tabular-nums',
          sz.count,
          toneClass,
        )}
      >
        {count}
      </span>
    )
  }

  function renderMenuItems() {
    return (
      <div
        role="listbox"
        aria-label={label}
        onKeyDown={handleMenuKeyDown}
        className="space-y-0.5"
      >
        {items.map((item) => {
          const active = item.value === value
          const Icon = item.icon
          const itemDisabled = disabled || Boolean(item.disabled)
          return (
            <button
              key={item.value}
              ref={(el) => {
                menuItemRefs.current[item.value] = el
              }}
              type="button"
              role="option"
              aria-selected={active}
              disabled={itemDisabled}
              onClick={() => {
                if (itemDisabled) return
                onChange(item.value)
                setOpen(false)
              }}
              className={joinClass(
                'flex w-full items-center justify-between gap-2.5 rounded-[var(--r-control-sm,6px)] px-2.5 text-left text-xs transition-colors outline-none focus-visible:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none disabled:cursor-not-allowed',
                useMobileSheet ? 'min-h-11 py-2' : 'min-h-8 py-1.5',
                active ? 'bg-accent font-medium text-foreground' : 'text-foreground',
                itemDisabled
                  ? 'cursor-not-allowed opacity-50'
                  : active
                    ? 'cursor-pointer'
                    : 'cursor-pointer hover:bg-accent hover:text-accent-foreground',
              )}
            >
              <span className="flex min-w-0 items-center gap-2">
                {Icon && (
                  <Icon
                    aria-hidden="true"
                    className={joinClass(
                      sz.icon,
                      'shrink-0',
                      active ? 'text-brand-accent' : 'text-muted-foreground',
                    )}
                  />
                )}
                <span className="min-w-0">
                  <span className="block truncate">{item.label}</span>
                  {itemDisabled && item.disabledHint && (
                    <span className="block truncate text-[10.5px] font-normal text-muted-foreground">
                      {item.disabledHint}
                    </span>
                  )}
                </span>
              </span>

              <span className="flex shrink-0 items-center gap-1.5">
                {renderCountBadge(item.count, active, 'menu')}
                <span className="inline-flex size-4 items-center justify-center">
                  {active && <RiCheckLine className="size-3.5 text-brand-accent" aria-hidden="true" />}
                </span>
              </span>
            </button>
          )
        })}
      </div>
    )
  }

  const ActiveIcon = activeItem?.icon
  const collapsedTrigger = (
    <button
      type="button"
      data-slot="adaptive-tab-trigger"
      aria-label={activeItem ? `${label}: ${activeItem.label}` : label}
      aria-expanded={open}
      aria-haspopup={useMobileSheet ? 'dialog' : 'listbox'}
      disabled={disabled}
      className={joinClass(
        'inline-flex min-w-[68px] max-w-full shrink-0 cursor-pointer items-center justify-between rounded-lg border border-border bg-card font-medium text-foreground shadow-2xs transition-colors outline-none enabled:hover:border-[var(--dl-control-hover-border,var(--border-control))] enabled:hover:bg-accent enabled:hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50',
        sz.trigger,
      )}
    >
      <span className="inline-flex min-w-0 items-center gap-1.5">
        {triggerPrefixIcon}
        {variant === 'pill-tabs' && !triggerPrefixIcon && (
          <span
            aria-hidden="true"
            className="size-1.5 shrink-0 rounded-full bg-brand-accent"
          />
        )}
        {ActiveIcon && (
          <ActiveIcon
            aria-hidden="true"
            className={joinClass(sz.icon, 'shrink-0 text-muted-foreground')}
          />
        )}
        <span className="truncate">{activeItem?.label ?? label}</span>
      </span>
      <span
        data-slot="adaptive-tab-trigger-end"
        className="inline-flex shrink-0 items-center gap-1"
      >
        {renderCountBadge(activeItem?.count, true, 'trigger')}
        <RiArrowDownSLine
          aria-hidden="true"
          className={joinClass(
            'size-3.5 shrink-0 text-muted-foreground transition-transform duration-150 motion-reduce:transition-none',
            open && 'rotate-180',
          )}
        />
      </span>
    </button>
  )

  return (
    <div
      ref={hostRef}
      data-slot="adaptive-tab-switch"
      data-variant={variant}
      data-size={size}
      data-collapsed={collapsed ? 'true' : 'false'}
      className={joinClass(
        isIntrinsicWidth
          ? 'relative inline-flex w-fit max-w-full shrink-0 items-center'
          : 'relative flex w-full min-w-0 items-center',
        className,
      )}
    >
      {/* Clipped invisible clone matching expanded geometry 1:1 for exact ResizeObserver measurement without inflating ancestor scrollWidth */}
      {!isIntrinsicWidth && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 overflow-hidden"
        >
          <div
            ref={measureRef}
            className={joinClass(
              'pointer-events-none invisible absolute top-0 left-0 inline-flex w-max shrink-0 items-center gap-1 rounded-[10px]',
              sz.height,
              sz.trackPad,
            )}
          >
            {items.map((item) => {
              const Icon = item.icon
              return (
                <span
                  key={item.value}
                  className={joinClass('inline-flex items-center rounded-md font-medium whitespace-nowrap', sz.btn)}
                >
                  {Icon && <Icon aria-hidden="true" className={joinClass(sz.icon, 'shrink-0')} />}
                  <span>{item.label}</span>
                  {renderCountBadge(item.count, false, 'expanded')}
                </span>
              )
            })}
          </div>
        </div>
      )}

      {collapsed ? (
        useMobileSheet ? (
          <Dialog.Root open={open} onOpenChange={setOpen}>
            <Dialog.Trigger asChild>{collapsedTrigger}</Dialog.Trigger>
            <Dialog.Portal>
              <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-black/45" />
              <Dialog.Content
                data-slot="sheet-content"
                data-sheet-side="bottom"
                aria-describedby={undefined}
                className="larry-drawer-bottom fixed inset-x-0 bottom-0 z-50 flex !h-auto max-h-[75dvh] flex-col rounded-t-2xl border-t border-border bg-card text-card-foreground shadow-2xl outline-none"
              >
                <div className="flex justify-center pt-2.5 pb-1">
                  <span aria-hidden="true" className="h-1 w-9 rounded-full bg-border" />
                </div>
                <div className="flex items-center justify-between gap-2 border-b border-border/70 px-4 pb-2.5">
                  <Dialog.Title className="truncate text-sm font-semibold text-foreground">
                    {label}
                  </Dialog.Title>
                  <Dialog.Close asChild>
                    <button
                      type="button"
                      aria-label={closeLabel ?? '关闭选项列表'}
                      className="inline-flex size-8 cursor-pointer items-center justify-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground"
                    >
                      <RiCloseLine className="size-4" aria-hidden="true" />
                    </button>
                  </Dialog.Close>
                </div>
                <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-3 py-2 pb-[max(0.875rem,env(safe-area-inset-bottom))]">
                  {renderMenuItems()}
                </div>
              </Dialog.Content>
            </Dialog.Portal>
          </Dialog.Root>
        ) : (
          <Popover.Root open={open} onOpenChange={setOpen}>
            <Popover.Trigger asChild>{collapsedTrigger}</Popover.Trigger>
            <Popover.Portal>
              <Popover.Content
                align={align}
                sideOffset={6}
                tabIndex={-1}
                onOpenAutoFocus={(event) => {
                  event.preventDefault()
                  const target = event.currentTarget ?? event.target
                  if (target instanceof HTMLElement) {
                    target.focus({ preventScroll: true })
                  }
                }}
                data-slot="adaptive-tab-popover"
                data-instant-open="true"
                className="console-popover-surface z-50 max-h-[60dvh] min-w-[12rem] origin-[var(--radix-popover-content-transform-origin)] overflow-y-auto overscroll-contain rounded-[var(--r-popover,14px)] border border-border bg-popover p-1.5 text-popover-foreground shadow-lg outline-none"
              >
                {renderMenuItems()}
              </Popover.Content>
            </Popover.Portal>
          </Popover.Root>
        )
      ) : (
        <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
          <div
            ref={trackRef}
            role={variant === 'pill-tabs' ? 'tablist' : 'radiogroup'}
            aria-label={label}
            aria-disabled={disabled || undefined}
            data-slot={variant === 'pill-tabs' ? 'pill-tabs' : 'segmented'}
            onKeyDown={handleKeyDown}
            className={joinClass(
              'relative inline-flex w-fit shrink-0 items-center gap-1 bg-secondary',
              size === 'lg' ? 'rounded-xl' : 'rounded-[10px]',
              sz.height,
              sz.trackPad,
              disabled && 'opacity-50',
            )}
          >
            {indicator && (
              <span
                aria-hidden="true"
                data-slot={variant === 'pill-tabs' ? 'pill-indicator' : 'segmented-thumb'}
                className={joinClass(
                  'pointer-events-none absolute left-0 rounded-md border border-transparent motion-reduce:transition-none',
                  indicator.animate
                    ? 'transition-[transform,width] duration-150 ease-out'
                    : 'transition-none',
                  sz.inset,
                  variant === 'pill-tabs' ? 'bg-primary' : 'bg-card shadow-xs',
                )}
                style={{
                  width: indicator.width,
                  transform: `translate3d(${indicator.left}px, 0, 0)`,
                }}
              />
            )}

            {items.map((item) => {
              const active = item.value === value
              const Icon = item.icon
              const itemDisabled = disabled || Boolean(item.disabled)

              const btn = (
                <button
                  key={item.value}
                  ref={(el) => {
                    itemRefs.current[item.value] = el
                  }}
                  type="button"
                  role={variant === 'pill-tabs' ? 'tab' : 'radio'}
                  aria-selected={variant === 'pill-tabs' ? active : undefined}
                  aria-checked={variant === 'segmented' ? active : undefined}
                  data-active={active ? 'true' : 'false'}
                  data-no-press=""
                  tabIndex={active ? 0 : -1}
                  disabled={itemDisabled}
                  onClick={(event) => {
                    if (itemDisabled) return
                    if (event.detail > 0) event.currentTarget.blur()
                    onChange(item.value)
                  }}
                  className={joinClass(
                    'relative z-10 inline-flex cursor-pointer items-center rounded-md font-medium whitespace-nowrap transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50',
                    sz.btn,
                    active
                      ? variant === 'pill-tabs'
                        ? 'text-brand-mark'
                        : 'text-foreground'
                      : variant === 'segmented'
                        ? 'text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground'
                        : 'text-muted-foreground hover:text-foreground',
                  )}
                >
                  {Icon && <Icon aria-hidden="true" className={joinClass(sz.icon, 'shrink-0')} />}
                  <span>{item.label}</span>
                  {renderCountBadge(item.count, active, 'expanded')}
                </button>
              )

              if (itemDisabled && item.disabledHint) {
                return (
                  <Tooltip.Root key={item.value}>
                    <Tooltip.Trigger asChild>
                      <span
                        data-slot="pill-tab-disabled"
                        tabIndex={0}
                        className="relative z-10 inline-flex cursor-not-allowed rounded-md focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
                      >
                        {btn}
                      </span>
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                      <Tooltip.Content
                        side="bottom"
                        sideOffset={6}
                        className="console-popover-surface z-50 max-w-xs origin-[var(--radix-tooltip-content-transform-origin)] break-words [overflow-wrap:anywhere] rounded-md border border-border bg-popover px-2.5 py-1 text-xs text-popover-foreground shadow-md"
                      >
                        {item.disabledHint}
                      </Tooltip.Content>
                    </Tooltip.Portal>
                  </Tooltip.Root>
                )
              }

              return btn
            })}
          </div>
        </Tooltip.Provider>
      )}
    </div>
  )
}
