import { Slot as SlotPrimitive, Tooltip as TooltipPrimitive } from 'radix-ui'
import type { HTMLAttributes, ReactNode, Ref } from 'react'

export function MossTooltipProvider({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <TooltipPrimitive.Provider delayDuration={450} skipDelayDuration={120}>
      {children}
    </TooltipPrimitive.Provider>
  )
}

export interface MossTooltipProps extends Omit<HTMLAttributes<HTMLElement>, 'content'> {
  content: ReactNode
  children: ReactNode
  side?: 'top' | 'right' | 'bottom' | 'left'
  align?: 'start' | 'center' | 'end'
  sideOffset?: number
  disabled?: boolean
  ref?: Ref<HTMLElement>
}

export function MossTooltip({
  content,
  children,
  side = 'top',
  align = 'center',
  sideOffset = 6,
  disabled = false,
  ref,
  ...triggerProps
}: Readonly<MossTooltipProps>) {
  const hasInjectedProps = ref !== undefined || Object.keys(triggerProps).length > 0

  // Preserve Radix `asChild` injected trigger props (e.g. Popover.Trigger onClick/ref/aria)
  // even when the tooltip itself is disabled or empty.
  if (disabled || content === null || content === undefined || content === '') {
    if (!hasInjectedProps) {
      return <>{children}</>
    }
    return (
      <SlotPrimitive.Root ref={ref} {...triggerProps}>
        {children}
      </SlotPrimitive.Root>
    )
  }

  return (
    <TooltipPrimitive.Root>
      <TooltipPrimitive.Trigger asChild ref={ref as Ref<HTMLButtonElement>} {...triggerProps}>
        {children}
      </TooltipPrimitive.Trigger>
      <TooltipPrimitive.Portal>
        <TooltipPrimitive.Content
          side={side}
          align={align}
          sideOffset={sideOffset}
          className="larry-popover-surface z-50 max-w-xs rounded-[var(--r-control-sm)] border border-border/30 bg-foreground px-2.5 py-1.5 text-[11.5px] leading-snug font-medium break-words [overflow-wrap:anywhere] text-background shadow-[var(--shadow-md)] select-none"
        >
          {content}
        </TooltipPrimitive.Content>
      </TooltipPrimitive.Portal>
    </TooltipPrimitive.Root>
  )
}
