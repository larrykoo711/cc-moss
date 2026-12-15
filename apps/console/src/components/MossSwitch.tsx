import { Switch as SwitchPrimitive } from 'radix-ui'

export interface MossSwitchProps {
  checked: boolean
  disabled?: boolean
  ariaLabel: string
  onCheckedChange: (next: boolean) => void
}

/**
 * Shared accessible Radix Switch control styled with Warm Moss tokens.
 */
export function MossSwitch({
  checked,
  disabled,
  ariaLabel,
  onCheckedChange,
}: Readonly<MossSwitchProps>) {
  return (
    <SwitchPrimitive.Root
      checked={checked}
      disabled={disabled}
      aria-label={ariaLabel}
      onCheckedChange={onCheckedChange}
      className="inline-flex h-[22px] w-[38px] shrink-0 cursor-pointer items-center rounded-full border border-transparent p-[2px] transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40 disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-moss data-[state=unchecked]:bg-border-control"
    >
      <SwitchPrimitive.Thumb className="block size-[16px] rounded-full bg-card shadow-xs transition-transform duration-150 data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0" />
    </SwitchPrimitive.Root>
  )
}
