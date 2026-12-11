import { RiArrowDownSLine, RiCheckLine } from '@remixicon/react'
import { Select as SelectPrimitive } from 'radix-ui'
import type { ReactNode } from 'react'

export interface SelectMenuOption<T extends string = string> {
  value: T
  label: string
  hint?: string
  icon?: ReactNode
}

export interface SelectMenuProps<T extends string = string> {
  value: T
  onValueChange: (next: T) => void
  options: readonly SelectMenuOption<T>[]
  ariaLabel: string
  id?: string
  placeholder?: string
  variant?: 'default' | 'embedded'
  size?: 'sm' | 'md'
  disabled?: boolean
  className?: string
}

/**
 * LarryUI Radix Select primitive replacing native HTML `<select>` controls.
 */
export function SelectMenu<T extends string = string>({
  value,
  onValueChange,
  options,
  ariaLabel,
  id,
  placeholder,
  variant = 'default',
  size = 'sm',
  disabled = false,
  className,
}: Readonly<SelectMenuProps<T>>) {
  const triggerClass =
    variant === 'embedded'
      ? 'inline-flex h-full shrink-0 cursor-pointer items-center gap-1 border-r border-border bg-surface-stage/75 px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-primary-soft/75 hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/40 disabled:cursor-not-allowed disabled:opacity-50'
      : [
          'inline-flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control)] border border-border-control bg-input-surface text-foreground shadow-[var(--shadow-sm)] transition-colors hover:border-primary-border hover:bg-primary-soft/35 focus-visible:border-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25 disabled:cursor-not-allowed disabled:opacity-50',
          size === 'sm' ? 'h-8 px-2.5 text-xs font-medium' : 'h-9 px-3 text-[13px]',
        ].join(' ')

  return (
    <SelectPrimitive.Root
      value={value}
      onValueChange={(v) => onValueChange(v as T)}
      disabled={disabled}
    >
      <SelectPrimitive.Trigger
        id={id}
        aria-label={ariaLabel}
        data-slot="moss-select-trigger"
        className={[triggerClass, className].filter(Boolean).join(' ')}
      >
        <SelectPrimitive.Value placeholder={placeholder} />
        <SelectPrimitive.Icon asChild>
          <RiArrowDownSLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        </SelectPrimitive.Icon>
      </SelectPrimitive.Trigger>

      <SelectPrimitive.Portal>
        <SelectPrimitive.Content
          position="popper"
          sideOffset={4}
          align="start"
          className="console-popover-surface larry-popover-surface z-50 min-w-[var(--radix-select-trigger-width)] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]"
        >
          <SelectPrimitive.Viewport className="max-h-64 overflow-y-auto overscroll-contain">
            {options.map((opt) => (
              <SelectPrimitive.Item
                key={opt.value}
                value={opt.value}
                className="relative flex cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] py-1.5 pr-7 pl-2.5 text-xs font-medium text-popover-foreground outline-none select-none data-[disabled]:pointer-events-none data-[disabled]:opacity-40 data-[highlighted]:bg-primary-soft/80 data-[highlighted]:text-primary-ink data-[state=checked]:text-primary-ink"
              >
                <span className="inline-flex min-w-0 items-center gap-1.5">
                  {opt.icon}
                  <SelectPrimitive.ItemText>{opt.label}</SelectPrimitive.ItemText>
                  {opt.hint && (
                    <span className="text-[11px] font-normal text-muted-foreground">{opt.hint}</span>
                  )}
                </span>
                <SelectPrimitive.ItemIndicator className="absolute right-2 inline-flex items-center text-primary">
                  <RiCheckLine className="size-3.5" aria-hidden="true" />
                </SelectPrimitive.ItemIndicator>
              </SelectPrimitive.Item>
            ))}
          </SelectPrimitive.Viewport>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    </SelectPrimitive.Root>
  )
}
