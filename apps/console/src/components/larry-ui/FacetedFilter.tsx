import { RiCheckLine, RiCloseLine, RiFilter3Line, RiSearchLine } from '@remixicon/react'
import { Command } from 'cmdk'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useRef, useState, type ReactNode } from 'react'
import { isComposingKey } from '../../larry-ui/hooks/ime'
import { MossTooltip } from './Tooltip'

export interface FacetedFilterOption<T extends string = string> {
  value: T
  label: string
  dotColor?: string
  icon?: ReactNode
  count?: number
}

export interface FacetedFilterProps<T extends string = string> {
  label: string
  value: T
  allValue: T
  onChange: (next: T) => void
  options: readonly FacetedFilterOption<T>[]
  icon?: ReactNode
  /**
   * - `false` (default): dashed pill trigger with active label badge (table toolbars).
   * - `'lit'`: compact icon-only square button for Global Header toolbars with lit primary indicator.
   */
  compact?: boolean | 'lit'
  /** Force showing the `cmdk` search box (defaults to auto when `options.length >= 7`). */
  searchable?: boolean
  align?: 'start' | 'center' | 'end'
  ariaLabel?: string
  className?: string
}

/**
 * LarryUI FacetedFilterPill built on Radix Popover + `cmdk` Command:
 * - Zero native `<select>`, full keyboard navigation, optional IME-safe command search
 * - Guards `onOpenAutoFocus` when non-searchable so no spurious focus outline or tooltip flashes
 * - Supports `compact="lit"` Taobao Promo Orange active indicator in compact Header toolbars
 */
export function FacetedFilter<T extends string = string>({
  label,
  value,
  allValue,
  onChange,
  options,
  icon,
  compact = false,
  searchable,
  align = 'start',
  ariaLabel,
  className,
}: Readonly<FacetedFilterProps<T>>) {
  const [open, setOpen] = useState(false)
  const contentRef = useRef<HTMLDivElement>(null)
  const isActive = value !== allValue
  const selectedOpt = options.find((o) => o.value === value)
  const isCompact = compact === true || compact === 'lit'
  const showSearch = searchable ?? options.length >= 7

  const triggerNode = isCompact ? (
    <PopoverPrimitive.Trigger asChild>
      <button
        type="button"
        data-slot="faceted-filter-trigger"
        data-active={isActive ? 'true' : undefined}
        data-lit={compact === 'lit' && isActive ? 'true' : undefined}
        aria-label={ariaLabel ?? (isActive && selectedOpt ? `${label}：${selectedOpt.label}` : label)}
        className={[
          'relative inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
          isActive
            ? 'border-primary bg-primary text-primary-foreground shadow-2xs hover:bg-primary-hover'
            : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
          className,
        ]
          .filter(Boolean)
          .join(' ')}
      >
        {icon ?? <RiFilter3Line className="size-3.5 shrink-0" aria-hidden="true" />}
        {isActive && compact !== 'lit' && (
          <span
            aria-hidden="true"
            className="absolute -top-1 -right-1 inline-flex size-4 items-center justify-center rounded-full border border-card bg-primary font-mono text-xs leading-none font-bold text-primary-foreground"
          >
            1
          </span>
        )}
      </button>
    </PopoverPrimitive.Trigger>
  ) : (
    <PopoverPrimitive.Trigger asChild>
      <button
        type="button"
        data-slot="faceted-filter-trigger"
        data-active={isActive ? 'true' : undefined}
        aria-label={ariaLabel ?? (isActive && selectedOpt ? `${label}：${selectedOpt.label}` : `${label}筛选`)}
        className={[
          'inline-flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium whitespace-nowrap transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
          isActive
            ? 'border-primary-border bg-primary-soft text-primary-ink hover:border-primary/50'
            : 'border-dashed border-border-control bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft/75 hover:text-primary-ink',
          className,
        ]
          .filter(Boolean)
          .join(' ')}
      >
        {icon ?? <RiFilter3Line className="size-3.5 shrink-0 opacity-80" aria-hidden="true" />}
        <span>{label}</span>
        {isActive && selectedOpt && (
          <span
            data-slot="faceted-filter-count"
            className="inline-flex h-4.5 min-w-4.5 items-center justify-center gap-1 rounded-[var(--r-micro)] bg-primary px-1 font-mono text-xs leading-none font-semibold tabular-nums text-primary-foreground"
          >
            {selectedOpt.dotColor && (
              <span
                aria-hidden="true"
                className="size-1.5 rounded-full ring-1 ring-primary-foreground/60"
                style={{ backgroundColor: selectedOpt.dotColor }}
              />
            )}
            1
          </span>
        )}
      </button>
    </PopoverPrimitive.Trigger>
  )

  return (
    <PopoverPrimitive.Root open={open} onOpenChange={setOpen}>
      <MossTooltip
        side="bottom"
        content={isActive && selectedOpt ? `${label}：${selectedOpt.label}` : `按${label}筛选`}
        disabled={open}
      >
        {triggerNode}
      </MossTooltip>

      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          ref={contentRef}
          tabIndex={-1}
          onOpenAutoFocus={(e) => {
            if (!showSearch) {
              e.preventDefault()
              contentRef.current?.focus({ preventScroll: true })
            }
          }}
          align={align}
          sideOffset={6}
          data-instant-open="true"
          className="console-popover-surface z-50 w-52 max-w-[calc(100dvw-1rem)] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-0 text-xs text-popover-foreground shadow-[var(--shadow-md)] outline-none"
        >
          <Command className="flex flex-col">
            {showSearch ? (
              <div className="flex h-9 items-center gap-2 border-b border-border/80 px-2.5">
                <RiSearchLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <Command.Input
                  data-plain-input=""
                  aria-label={`筛选 ${label}`}
                  placeholder={`筛选${label}…`}
                  onKeyDown={(e) => {
                    if (isComposingKey(e)) e.stopPropagation()
                  }}
                  className="h-full w-full border-0 bg-transparent text-xs text-foreground shadow-none outline-none placeholder:text-muted-foreground"
                />
                {isActive && (
                  <MossTooltip side="top" content="重置筛选">
                    <button
                      type="button"
                      aria-label="重置筛选"
                      onClick={() => {
                        onChange(allValue)
                        setOpen(false)
                      }}
                      className="inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                    >
                      <RiCloseLine className="size-3.5" aria-hidden="true" />
                    </button>
                  </MossTooltip>
                )}
              </div>
            ) : (
              <div className="flex items-center justify-between gap-2 border-b border-border/60 px-2.5 py-1.5">
                <span className="text-xs font-semibold tracking-wide text-muted-foreground">
                  {label}
                </span>
                {isActive && (
                  <MossTooltip side="top" content="重置筛选">
                    <button
                      type="button"
                      aria-label="重置筛选"
                      onClick={() => {
                        onChange(allValue)
                        setOpen(false)
                      }}
                      className="inline-flex size-5.5 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                    >
                      <RiCloseLine className="size-3.5" aria-hidden="true" />
                    </button>
                  </MossTooltip>
                )}
              </div>
            )}

            <Command.List className="max-h-60 overflow-y-auto overscroll-contain p-1">
              <Command.Empty className="py-4 text-center text-xs text-muted-foreground">
                无匹配项
              </Command.Empty>
              <Command.Group>
                {options.map((opt) => {
                  const selected = value === opt.value
                  return (
                    <Command.Item
                      key={opt.value}
                      value={`${opt.label} ${opt.value}`}
                      onSelect={() => {
                        onChange(opt.value)
                        setOpen(false)
                      }}
                      className={[
                        'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] px-2 py-1.5 text-left text-xs transition-colors outline-none data-[selected=true]:bg-primary-soft/80 data-[selected=true]:text-primary-ink',
                        selected
                          ? 'bg-primary-soft font-semibold text-primary-ink data-[selected=true]:bg-primary-soft'
                          : 'font-medium text-popover-foreground',
                      ].join(' ')}
                    >
                      <span className="inline-flex min-w-0 items-center gap-2">
                        {opt.dotColor ? (
                          <span
                            aria-hidden="true"
                            className="size-2 shrink-0 rounded-full"
                            style={{ backgroundColor: opt.dotColor }}
                          />
                        ) : (
                          opt.icon
                        )}
                        <span className="truncate">{opt.label}</span>
                      </span>
                      <span className="inline-flex shrink-0 items-center gap-1.5">
                        {opt.count !== undefined && (
                          <span className="font-mono text-xs text-muted-foreground tabular-nums">
                            {opt.count}
                          </span>
                        )}
                        {selected && (
                          <RiCheckLine className="size-3.5 text-primary" aria-hidden="true" />
                        )}
                      </span>
                    </Command.Item>
                  )
                })}
              </Command.Group>
            </Command.List>
          </Command>
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  )
}
