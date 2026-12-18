// @larry-ui-source: components/console/filter-bar-patterns.tsx
import {
  RiCheckLine,
  RiCloseLine,
  RiFilter3Line,
  RiSearchLine,
  type RemixiconComponentType,
} from '@remixicon/react'
import { Command } from 'cmdk'
import { Popover, Tooltip } from 'radix-ui'
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from 'react'
import { isComposingKey } from '../hooks/use-composed-input'

/**
 * Standard mobile two-row toolbar alignment helper:
 * - Row 1 (`first-child`): full-width faceted filter strip
 * - Row 2 (`last-child`): full-width split bar (`justify-between` with top divider) anchoring
 *   the date range trigger on the left and grouped action buttons on the right.
 */
export const MOBILE_TWO_ROW_TOOLBAR_CLASS =
  'max-sm:[&>div:first-child]:w-full max-sm:[&>div:last-child]:ml-0 max-sm:[&>div:last-child]:w-full max-sm:[&>div:last-child]:justify-between max-sm:[&>div:last-child]:border-t max-sm:[&>div:last-child]:border-border/60 max-sm:[&>div:last-child]:pt-2'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export interface SharedFiltersState {
  customerIds: string[]
  tenantIds: string[]
  scopeIds: string[]
  preset: string
}

export interface SharedFiltersContextValue extends SharedFiltersState {
  setCustomerIds: (next: string[] | ((prev: string[]) => string[])) => void
  setTenantIds: (next: string[] | ((prev: string[]) => string[])) => void
  setScopeIds: (next: string[] | ((prev: string[]) => string[])) => void
  setPreset: (preset: string) => void
  resetEntityFilters: () => void
}

const SharedFiltersContext = createContext<SharedFiltersContextValue | null>(null)

function normalizeIds(raw: unknown): string[] {
  if (!Array.isArray(raw)) return []
  return [...new Set(raw.filter((x): x is string => typeof x === 'string' && x.trim().length > 0))]
}

/**
 * Cross-page filter store keeping entity and window selections intact across console routes.
 * Hydrates from `sessionStorage` strictly after mount so SSR and initial client markup match.
 */
export function SharedFiltersProvider({
  storageKey = 'console.shared_filters.v1',
  defaultPreset = '7d',
  children,
}: Readonly<{
  storageKey?: string
  defaultPreset?: string
  children: ReactNode
}>) {
  const [state, setState] = useState<SharedFiltersState>({
    customerIds: [],
    tenantIds: [],
    scopeIds: [],
    preset: defaultPreset,
  })
  const [hydrated, setHydrated] = useState(false)

  useEffect(() => {
    try {
      const raw = window.sessionStorage.getItem(storageKey)
      if (raw) {
        const parsed = JSON.parse(raw) as Partial<SharedFiltersState>
        setState({
          customerIds: normalizeIds(parsed.customerIds),
          tenantIds: normalizeIds(parsed.tenantIds),
          scopeIds: normalizeIds(parsed.scopeIds),
          preset: typeof parsed.preset === 'string' && parsed.preset ? parsed.preset : defaultPreset,
        })
      }
    } catch {
      // Ignore storage access errors in private browsing.
    }
    setHydrated(true)
  }, [storageKey, defaultPreset])

  useEffect(() => {
    if (!hydrated) return
    try {
      window.sessionStorage.setItem(storageKey, JSON.stringify(state))
    } catch {
      // Ignore quota failures.
    }
  }, [hydrated, storageKey, state])

  const setCustomerIds = useCallback((next: string[] | ((prev: string[]) => string[])) => {
    setState((prev) => ({
      ...prev,
      customerIds: normalizeIds(typeof next === 'function' ? next(prev.customerIds) : next),
    }))
  }, [])

  const setTenantIds = useCallback((next: string[] | ((prev: string[]) => string[])) => {
    setState((prev) => ({
      ...prev,
      tenantIds: normalizeIds(typeof next === 'function' ? next(prev.tenantIds) : next),
    }))
  }, [])

  const setScopeIds = useCallback((next: string[] | ((prev: string[]) => string[])) => {
    setState((prev) => ({
      ...prev,
      scopeIds: normalizeIds(typeof next === 'function' ? next(prev.scopeIds) : next),
    }))
  }, [])

  const setPreset = useCallback((preset: string) => {
    setState((prev) => ({ ...prev, preset }))
  }, [])

  const resetEntityFilters = useCallback(() => {
    setState((prev) => ({ ...prev, customerIds: [], tenantIds: [], scopeIds: [] }))
  }, [])

  const value = useMemo<SharedFiltersContextValue>(
    () => ({
      ...state,
      setCustomerIds,
      setTenantIds,
      setScopeIds,
      setPreset,
      resetEntityFilters,
    }),
    [state, setCustomerIds, setTenantIds, setScopeIds, setPreset, resetEntityFilters],
  )

  return <SharedFiltersContext.Provider value={value}>{children}</SharedFiltersContext.Provider>
}

export function useSharedFilters(): SharedFiltersContextValue {
  const ctx = useContext(SharedFiltersContext)
  if (!ctx) throw new Error('useSharedFilters must be used inside SharedFiltersProvider')
  return ctx
}

export interface FacetOption {
  value: string
  label: string
  count?: number
  /** Optional semantic color dot (`size-2 rounded-full`) rendered before the label in both dropdown items and selected trigger pills. */
  dotClassName?: string
  /** Optional Tag/StatusBadge surface className (e.g. `STATUS_PALETTES[color].className`) applied to both dropdown items and selected trigger pills. */
  badgeClassName?: string
  /** Optional custom leading element (icon or colored priority marker such as `!` / `!!`) synced across dropdown items and selected trigger pills. */
  leading?: ReactNode
  /** Optional label text color className. */
  labelClassName?: string
}

export type FacetedFilterSize = 'sm' | 'md'
export type FacetedFilterVariant = 'dashed' | 'pill'

export interface FacetedFilterPillProps {
  title: string
  options: readonly FacetOption[]
  selected: readonly string[]
  onChange: (next: string[]) => void
  /** Radio semantics: never allows more than one value at a time. */
  single?: boolean
  /** `true` = icon + count; `'lit'` = square ink-lit icon while selected (`28px` for `sm`, `32px` for `md`). */
  compact?: boolean | 'lit'
  /** Trigger height density: `'sm'` (`28px` / `h-7`) for compact filter strips or `'md'` (`32px` / `h-8`, default). */
  size?: FacetedFilterSize
  /** Visual chrome: `'dashed'` (default dashed-border button) or `'pill'` (solid-border rounded-full capsule). */
  variant?: FacetedFilterVariant
  /** Horizontal alignment of the Popover panel relative to the trigger (`'end'` for right-aligned headers). */
  align?: 'start' | 'center' | 'end'
  /**
   * Optional Tooltip content for the trigger button (automatically suppressed while Popover is open).
   * Defaults to a concise filter summary in `compact` / `'lit'` modes; pass `false` to opt out.
   */
  tooltip?: ReactNode | false
  /** Side of the trigger on which the built-in Tooltip opens. Defaults to `'bottom'`. */
  tooltipSide?: 'top' | 'bottom' | 'left' | 'right'
  minWidth?: string
  maxWidth?: string
  icon?: RemixiconComponentType
  className?: string
}

/**
 * Production faceted filter backed by Radix `Popover` (Portal + collision flip) and `cmdk` `Command`:
 * - Dashed flat trigger with Ink primary checkbox + `--brand-mark` check glyph
 * - Supports multi-select, `single` radio mode, `align` positioning, and `compact` / `'lit'` icon modes
 * - Compact modes include a built-in open-gated Radix Tooltip (zero conflict when Popover opens)
 * - Portaled above any parent card or overflow container so option lists never clip
 */
export function FacetedFilterPill({
  title,
  options,
  selected,
  onChange,
  single = false,
  compact = false,
  size = 'md',
  variant = 'dashed',
  align = 'start',
  tooltip,
  tooltipSide = 'bottom',
  minWidth = '13rem',
  maxWidth = '22rem',
  icon: Icon = RiFilter3Line,
  className,
}: Readonly<FacetedFilterPillProps>) {
  const [open, setOpen] = useState(false)
  const [tipOpen, setTipOpen] = useState(false)
  const selectedSet = useMemo(() => new Set(selected), [selected])
  const selectedOptions = useMemo(
    () => options.filter((o) => selectedSet.has(o.value)),
    [options, selectedSet],
  )
  const selectedLabels = useMemo(
    () => selectedOptions.map((o) => o.label),
    [selectedOptions],
  )
  const lit = compact === 'lit' && selectedLabels.length > 0

  function toggleValue(val: string) {
    if (single) {
      onChange(selectedSet.has(val) ? [] : [val])
      return
    }
    if (selectedSet.has(val)) onChange(selected.filter((v) => v !== val))
    else onChange([...selected, val])
  }

  const hasSelected = selectedLabels.length > 0
  const isZh =
    typeof document === 'undefined' ||
    document.documentElement.lang.toLowerCase().startsWith('zh')

  const defaultCompactTooltip = useMemo(() => {
    if (!hasSelected) return isZh ? `按${title}筛选` : `Filter by ${title}`
    if (selectedLabels.length <= 3) {
      return isZh
        ? `${title}：${selectedLabels.join('、')}`
        : `${title}: ${selectedLabels.join(', ')}`
    }
    return isZh
      ? `${title}：已选 ${selectedLabels.length} 项`
      : `${title}: ${selectedLabels.length} selected`
  }, [hasSelected, isZh, selectedLabels, title])

  const resolvedTooltip: ReactNode | null =
    tooltip === false
      ? null
      : tooltip !== undefined
        ? tooltip
        : compact
          ? defaultCompactTooltip
          : null

  const isPill = variant === 'pill'
  const isSmall = size === 'sm'

  const triggerButton = (
    <button
      type="button"
      data-slot="faceted-filter"
      data-size={size}
      data-variant={variant}
      data-compact={compact ? '' : undefined}
      data-lit={lit ? '' : undefined}
      data-active={hasSelected ? 'true' : undefined}
      data-open={open ? '1' : undefined}
      onPointerDown={() => setTipOpen(false)}
      aria-label={
        hasSelected
          ? isZh
            ? `按${title}筛选（已选 ${selectedLabels.length}）`
            : `Filter by ${title} (${selectedLabels.length} selected)`
          : isZh
            ? `按${title}筛选`
            : `Filter by ${title}`
      }
      className={joinClass(
        'inline-flex shrink-0 cursor-pointer items-center justify-center border text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1',
        isSmall ? 'h-7 gap-1' : 'h-8 gap-1.5',
        isPill
          ? 'rounded-full border-solid'
          : 'rounded-[var(--r-control-sm,8px)] border-dashed',
        compact === 'lit'
          ? isSmall
            ? 'w-7 px-0'
            : 'w-8 px-0'
          : compact
            ? isSmall
              ? 'px-1.5'
              : 'px-2'
            : isSmall && !isPill
              ? 'px-2'
              : 'px-2.5',
        lit
          ? 'border-primary bg-primary text-primary-foreground hover:bg-primary-hover'
          : hasSelected
            ? 'border-brand-accent/45 bg-brand-accent-bg text-foreground hover:border-[var(--dl-control-hover-border,var(--brand-accent))] hover:bg-accent hover:text-accent-foreground'
            : isPill
              ? 'border-border bg-card text-muted-foreground hover:border-[var(--dl-control-hover-border,var(--border-control))] hover:bg-accent hover:text-foreground'
              : 'border-input bg-card text-foreground hover:border-[var(--dl-control-hover-border,var(--border-control))] hover:bg-accent hover:text-accent-foreground',
        className,
      )}
    >
      <Icon
        aria-hidden="true"
        className={joinClass(
          'size-3.5 shrink-0',
          lit
            ? 'text-primary-foreground'
            : hasSelected
              ? 'text-brand-accent-text'
              : 'text-muted-foreground',
        )}
      />
      {!compact && <span className="whitespace-nowrap">{title}</span>}
      {hasSelected && compact !== 'lit' && (
        <>
          {!compact && <span className="mx-0.5 hidden h-3.5 w-px bg-border sm:inline" aria-hidden />}
          {/* Mobile (<sm) and compact mode: ONLY numeric count badge, never text chips */}
          <span
            data-slot="faceted-filter-mobile-count"
            className={joinClass(
              'inline-flex h-4 min-w-4 items-center justify-center rounded border border-transparent bg-primary px-1 font-mono text-[10px] leading-none font-semibold tabular-nums text-primary-foreground',
              !compact && 'sm:hidden',
            )}
          >
            {selectedLabels.length}
          </span>
          {/* Desktop (sm+): show up to 2 selected labels (with semantic dot/badge/leading) or numeric summary */}
          {!compact &&
            (selectedOptions.length <= 2 ? (
              selectedOptions.map((opt) => (
                <span
                  key={opt.value}
                  data-slot="faceted-filter-selected-pill"
                  className={joinClass(
                    'hidden items-center gap-1 border px-1.5 py-0.5 text-[10.5px] leading-none font-medium sm:inline-flex',
                    isPill ? 'rounded-full' : 'rounded-[var(--r-micro,4px)]',
                    opt.badgeClassName ??
                      'border-transparent bg-card text-foreground ring-1 ring-border/80',
                  )}
                >
                  {opt.dotClassName && (
                    <span
                      aria-hidden="true"
                      className={joinClass('size-1.5 shrink-0 rounded-full', opt.dotClassName)}
                    />
                  )}
                  {opt.leading && (
                    <span className="inline-flex shrink-0 items-center">{opt.leading}</span>
                  )}
                  <span className={opt.labelClassName}>{opt.label}</span>
                </span>
              ))
            ) : (
              <span
                className={joinClass(
                  'hidden border border-transparent bg-card px-1.5 py-0.5 font-mono text-[10.5px] leading-none font-medium tabular-nums text-foreground ring-1 ring-border/80 sm:inline-flex',
                  isPill ? 'rounded-full' : 'rounded-[var(--r-micro,4px)]',
                )}
              >
                {isZh ? `已选 ${selectedLabels.length}` : `${selectedLabels.length} selected`}
              </span>
            ))}
        </>
      )}
    </button>
  )

  return (
    <Popover.Root
      modal
      open={open}
      onOpenChange={(next) => {
        setOpen(next)
        if (next) setTipOpen(false)
      }}
    >
      {resolvedTooltip !== null ? (
        <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
          <Tooltip.Root
            open={open ? false : tipOpen}
            onOpenChange={(next) => setTipOpen(open ? false : next)}
          >
            <Tooltip.Trigger asChild>
              <Popover.Trigger asChild>{triggerButton}</Popover.Trigger>
            </Tooltip.Trigger>
            <Tooltip.Portal>
              <Tooltip.Content
                side={tooltipSide}
                sideOffset={6}
                className="console-popover-surface z-50 max-w-xs rounded-lg border border-border bg-popover px-2.5 py-1.5 text-[11px] text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
              >
                {resolvedTooltip}
              </Tooltip.Content>
            </Tooltip.Portal>
          </Tooltip.Root>
        </Tooltip.Provider>
      ) : (
        <Popover.Trigger asChild>{triggerButton}</Popover.Trigger>
      )}

      <Popover.Portal>
        <Popover.Content
          data-slot="popover-content"
          data-instant-open="true"
          align={align}
          sideOffset={6}
          style={{ minWidth, maxWidth: `min(${maxWidth}, calc(100dvw - 1rem))` }}
          className="console-popover-surface z-50 max-w-[calc(100dvw-1rem)] origin-[var(--radix-popover-content-transform-origin)] overflow-hidden rounded-[var(--r-popover,14px)] border border-border bg-popover p-0 text-xs text-popover-foreground shadow-lg outline-none"
        >
          <Command className="flex flex-col">
            <div className="flex h-9.5 items-center gap-2 border-b border-border/75 px-3">
              <RiSearchLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
              <Command.Input
                data-plain-input=""
                aria-label={isZh ? `筛选 ${title}` : `Filter ${title}`}
                placeholder={isZh ? `筛选 ${title}…` : `Filter ${title}…`}
                onKeyDown={(e) => {
                  if (isComposingKey(e)) e.stopPropagation()
                }}
                className="h-full w-full border-0 bg-transparent text-base text-foreground shadow-none outline-none placeholder:text-muted-foreground focus:outline-none focus-visible:shadow-none focus-visible:ring-0 sm:text-xs"
              />
            </div>

            <Command.List className="max-h-60 overflow-y-auto overscroll-contain p-1.5">
              <Command.Empty className="py-5 text-center text-xs text-muted-foreground">
                {isZh ? '无匹配项' : 'No matches'}
              </Command.Empty>
              <Command.Group>
                {options.map((opt) => {
                  const checked = selectedSet.has(opt.value)
                  return (
                    <Command.Item
                      key={opt.value}
                      value={`${opt.label} ${opt.value}`}
                      onSelect={() => toggleValue(opt.value)}
                      className="flex cursor-pointer items-center gap-2 rounded-[max(4px,calc(var(--r-popover,14px)-6px))] border border-transparent px-2 py-1.5 text-xs text-foreground outline-none select-none data-[selected=true]:bg-accent data-[selected=true]:text-accent-foreground"
                    >
                      <span
                        className={joinClass(
                          'inline-flex size-4 shrink-0 items-center justify-center border transition-colors',
                          single ? 'rounded-full' : 'rounded-[4px]',
                          checked
                            ? 'border-primary bg-primary text-primary-foreground'
                            : 'border-border-control bg-card',
                        )}
                      >
                        {checked && <RiCheckLine className="size-3 text-primary-foreground" aria-hidden />}
                      </span>
                      {opt.badgeClassName ? (
                        <span className="min-w-0 flex-1">
                          <span
                            data-slot="faceted-option-badge"
                            className={joinClass(
                              'inline-flex max-w-full items-center gap-1.5 border px-1.5 py-0.5 text-[11px] leading-none font-medium',
                              isPill ? 'rounded-full' : 'rounded-[var(--r-micro,4px)]',
                              opt.badgeClassName,
                            )}
                          >
                            {opt.dotClassName && (
                              <span
                                aria-hidden="true"
                                className={joinClass('size-1.5 shrink-0 rounded-full', opt.dotClassName)}
                              />
                            )}
                            {opt.leading && (
                              <span className="inline-flex shrink-0 items-center">{opt.leading}</span>
                            )}
                            <span className={joinClass('truncate', opt.labelClassName)}>
                              {opt.label}
                            </span>
                          </span>
                        </span>
                      ) : (
                        <>
                          {opt.dotClassName && (
                            <span
                              aria-hidden="true"
                              data-slot="faceted-option-dot"
                              className={joinClass('size-2 shrink-0 rounded-full', opt.dotClassName)}
                            />
                          )}
                          {opt.leading && (
                            <span
                              data-slot="faceted-option-leading"
                              className="inline-flex shrink-0 items-center"
                            >
                              {opt.leading}
                            </span>
                          )}
                          <span className={joinClass('min-w-0 flex-1 truncate', opt.labelClassName)}>
                            {opt.label}
                          </span>
                        </>
                      )}
                      {opt.count !== undefined && (
                        <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
                          {opt.count}
                        </span>
                      )}
                    </Command.Item>
                  )
                })}
              </Command.Group>
            </Command.List>

            {selected.length > 0 && (
              <div className="border-t border-border/75 p-1.5">
                <button
                  type="button"
                  onClick={() => onChange([])}
                  className="w-full cursor-pointer rounded-[var(--r-control-sm,8px)] py-1.5 text-center text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                >
                  {isZh ? '清除已选' : 'Clear selection'}
                </button>
              </div>
            )}
          </Command>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}

export interface FilterResetButtonProps {
  onClick: () => void
  label?: string
  className?: string
}

/**
 * Canonical icon-only filter reset button:
 * Console toolbars never render a visible text label next to the clear icon so mobile rows stay compact.
 */
export function FilterResetButton({
  onClick,
  label = '重置筛选',
  className,
}: Readonly<FilterResetButtonProps>) {
  return (
    <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
      <Tooltip.Root>
        <Tooltip.Trigger asChild>
          <button
            type="button"
            data-slot="filter-reset-btn"
            aria-label={label}
            onClick={onClick}
            className={joinClass(
              'inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground',
              className,
            )}
          >
            <RiCloseLine className="size-3.5" aria-hidden />
          </button>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content
            side="bottom"
            sideOffset={6}
            className="console-popover-surface z-50 max-w-xs rounded-lg border border-border bg-popover px-2.5 py-1.5 text-[11px] text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
          >
            {label}
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </Tooltip.Provider>
  )
}

export interface SegmentedOption<T extends string> {
  value: T
  label: string
}

/**
 * 2-4 option segmented control with a smooth 200ms ease-out sliding thumb.
 * Shrinks to fit content by default (`w-fit self-start`).
 */
export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
  className,
}: Readonly<{
  options: readonly SegmentedOption<T>[]
  value: T
  onChange: (next: T) => void
  ariaLabel?: string
  className?: string
}>) {
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([])
  const activeIndex = Math.max(
    0,
    options.findIndex((o) => o.value === value),
  )

  function handleKeyDown(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    if (options.length === 0) return
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
      nextIndex = (index + 1) % options.length
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
      nextIndex = (index - 1 + options.length) % options.length
    } else if (event.key === 'Home') {
      nextIndex = 0
    } else if (event.key === 'End') {
      nextIndex = options.length - 1
    }
    if (nextIndex === null) return
    event.preventDefault()
    const targetOpt = options[nextIndex]
    if (!targetOpt) return
    onChange(targetOpt.value)
    itemRefs.current[nextIndex]?.focus()
  }

  return (
    <div
      data-slot="segmented-control-shell"
      className={joinClass(
        'inline-flex max-w-full overflow-x-auto overscroll-x-contain rounded-lg border border-border/70 bg-secondary/80 p-0.5 select-none [scrollbar-width:none] [&::-webkit-scrollbar]:hidden',
        className,
      )}
    >
      <div
        role="radiogroup"
        aria-label={ariaLabel}
        data-slot="segmented-control"
        className="relative inline-grid w-fit shrink-0 items-center"
        style={{ gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` }}
      >
        <span
          aria-hidden
          className="pointer-events-none absolute top-0 bottom-0 left-0 rounded-[5px] border border-transparent bg-card shadow-2xs ring-1 ring-border/60 transition-transform duration-200 ease-[var(--ease-spring-soft)] motion-reduce:transition-none dark:bg-background"
          style={{
            width: `calc(100% / ${options.length})`,
            transform: `translateX(${activeIndex * 100}%)`,
          }}
        />
        {options.map((opt, idx) => {
          const active = opt.value === value
          return (
            <button
              key={opt.value}
              ref={(node) => {
                itemRefs.current[idx] = node
              }}
              type="button"
              role="radio"
              aria-checked={active}
              tabIndex={idx === activeIndex ? 0 : -1}
              onClick={() => onChange(opt.value)}
              onKeyDown={(e) => handleKeyDown(e, idx)}
              className={joinClass(
                'relative z-10 h-7 cursor-pointer rounded-[5px] px-2.5 text-xs font-medium whitespace-nowrap transition-colors sm:px-3',
                active ? 'text-foreground' : 'text-muted-foreground hover:text-foreground',
              )}
            >
              {opt.label}
            </button>
          )
        })}
      </div>
    </div>
  )
}

export { sameColumnFilters, type ColumnFilterEntry } from './column-filters'

export {
  ScopeTransferPicker,
  type ScopeTransferPickerProps,
  type TransferCloudProvider,
  type TransferScopeItem,
} from './scope-transfer-picker'
