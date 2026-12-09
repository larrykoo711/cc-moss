import { useRef, type ReactNode } from 'react'

export interface SwapStageProps {
  /** Key representing the currently visible sub-view (e.g. active tab id). */
  activeKey: string
  children: ReactNode
  className?: string
  slot?: string
}

/**
 * Lightweight zero-flash sub-view settle stage (official `larry-ui` `.larry-swap-in`).
 *
 * - Skips animation on initial mount so first render is instant (no mount jitter).
 * - On subsequent `activeKey` switches, settles the incoming view over 130ms
 *   from opacity 0.38 + 4px translateY (never dips to opacity 0).
 * - Uses `animation-fill-mode: backwards` in CSS so no permanent transform stacking
 *   context lingers after the 130ms transition completes.
 */
export function SwapStage({ activeKey, children, className, slot }: Readonly<SwapStageProps>) {
  const initialKeyRef = useRef(activeKey)
  const hasSwappedRef = useRef(false)
  if (activeKey !== initialKeyRef.current) {
    hasSwappedRef.current = true
  }

  const classes = [hasSwappedRef.current ? 'larry-swap-in' : '', className ?? '']
    .filter(Boolean)
    .join(' ')

  return (
    <div
      key={activeKey}
      data-slot={slot ?? 'swap-stage'}
      data-swap-key={activeKey}
      className={classes || undefined}
    >
      {children}
    </div>
  )
}
