import { Tooltip as TooltipPrimitive } from 'radix-ui'
import type { ReactNode } from 'react'

export function MossTooltipProvider({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <TooltipPrimitive.Provider delayDuration={450} skipDelayDuration={120}>
      {children}
    </TooltipPrimitive.Provider>
  )
}

export interface MossTooltipProps {
  content: ReactNode
  children: ReactNode
  side?: 'top' | 'right' | 'bottom' | 'left'
  align?: 'start' | 'center' | 'end'
  sideOffset?: number
  disabled?: boolean
}

export function MossTooltip({
  content,
  children,
  side = 'top',
  align = 'center',
  sideOffset = 6,
  disabled = false,
}: Readonly<MossTooltipProps>) {
  if (disabled || content === null || content === undefined || content === '') {
    return <>{children}</>
  }

  return (
    <TooltipPrimitive.Root>
      <TooltipPrimitive.Trigger asChild>{children}</TooltipPrimitive.Trigger>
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
