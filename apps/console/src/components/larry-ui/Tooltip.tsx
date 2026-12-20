import { Tooltip as TooltipPrimitive } from 'radix-ui'
import { useEffect, useState, type HTMLAttributes, type ReactNode, type Ref } from 'react'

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
  const [open, setOpen] = useState(false)
  const isSuppressed = disabled || content === null || content === undefined || content === ''
  const effectiveOpen = isSuppressed ? false : open

  useEffect(() => {
    if (isSuppressed && open) {
      setOpen(false)
    }
  }, [isSuppressed, open])

  // Always keep `<TooltipPrimitive.Root>` + `<TooltipPrimitive.Trigger asChild>` mounted
  // so toggling `disabled` (e.g. `disabled={popoverOpen}`) never unmounts/remounts the
  // wrapped trigger button or detaches a parent Radix `Popover.Trigger` anchor ref.
  return (
    <TooltipPrimitive.Root
      open={effectiveOpen}
      onOpenChange={(next) => {
        setOpen(isSuppressed ? false : next)
      }}
    >
      <TooltipPrimitive.Trigger asChild ref={ref as Ref<HTMLButtonElement>} {...triggerProps}>
        {children}
      </TooltipPrimitive.Trigger>
      {!isSuppressed && (
        <TooltipPrimitive.Portal>
          <TooltipPrimitive.Content
            side={side}
            align={align}
            sideOffset={sideOffset}
            className="larry-popover-surface z-50 max-w-xs rounded-[var(--r-control-sm)] border border-border/30 bg-foreground px-2.5 py-1.5 text-xs leading-snug font-medium break-words [overflow-wrap:anywhere] text-background shadow-[var(--shadow-md)] select-none"
          >
            {content}
          </TooltipPrimitive.Content>
        </TooltipPrimitive.Portal>
      )}
    </TooltipPrimitive.Root>
  )
}
