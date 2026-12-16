// @larry-ui-source: components/hooks/focus-recovery-model.ts
/**
 * Framework-free focus recovery calculations for list deletion, tab close,
 * and roving keyboard navigation.
 */

export type RovingOrientation = 'horizontal' | 'vertical' | 'both'

/**
 * Given the previous list of item keys, the removed key(s), and the next list,
 * compute the survivor key that should receive focus (next sibling, or previous
 * sibling when the last item was removed, or null when empty).
 */
export function resolveSurvivorFocusKey(
  previousKeys: readonly string[],
  nextKeys: readonly string[],
  focusedKey: string | null,
): string | null {
  if (!focusedKey) return null
  if (nextKeys.includes(focusedKey)) return focusedKey
  if (nextKeys.length === 0) return null

  const oldIndex = previousKeys.indexOf(focusedKey)
  if (oldIndex === -1) return nextKeys[0] ?? null

  const nextSet = new Set(nextKeys)
  for (let i = oldIndex + 1; i < previousKeys.length; i++) {
    const candidate = previousKeys[i]
    if (candidate !== undefined && nextSet.has(candidate)) return candidate
  }
  for (let i = oldIndex - 1; i >= 0; i--) {
    const candidate = previousKeys[i]
    if (candidate !== undefined && nextSet.has(candidate)) return candidate
  }
  return nextKeys[0] ?? null
}

/**
 * Compute next focus index for roving keyboard navigation.
 * Returns null if the key is not a roving navigation key.
 */
export function computeRovingIndex(
  key: string,
  currentIndex: number,
  count: number,
  orientation: RovingOrientation = 'vertical',
  loop = true,
): number | null {
  if (count <= 0) return null

  const isNext =
    (orientation !== 'horizontal' && key === 'ArrowDown') ||
    (orientation !== 'vertical' && key === 'ArrowRight')
  const isPrev =
    (orientation !== 'horizontal' && key === 'ArrowUp') ||
    (orientation !== 'vertical' && key === 'ArrowLeft')

  if (isNext) {
    if (currentIndex < 0) return 0
    if (currentIndex + 1 < count) return currentIndex + 1
    return loop ? 0 : count - 1
  }
  if (isPrev) {
    if (currentIndex < 0) return count - 1
    if (currentIndex - 1 >= 0) return currentIndex - 1
    return loop ? count - 1 : 0
  }
  if (key === 'Home') return 0
  if (key === 'End') return count - 1
  return null
}

/**
 * Clamp a scroll progress ratio to [0, 1].
 */
export function computeScrollProgress(
  scrollTop: number,
  scrollHeight: number,
  clientHeight: number,
): number {
  const maxScroll = scrollHeight - clientHeight
  if (maxScroll <= 0) return 0
  const raw = scrollTop / maxScroll
  if (raw <= 0) return 0
  if (raw >= 1) return 1
  return Number(raw.toFixed(4))
}

interface FocusableLike {
  focus: (options?: { preventScroll?: boolean }) => void
}

function isFocusableLike(value: unknown): value is FocusableLike {
  return typeof value === 'object' && value !== null && typeof (value as FocusableLike).focus === 'function'
}

/**
 * Focus handler for non-input Radix Popover.Content / Dialog.Content overlays.
 * Prevents Radix FocusScope from auto-focusing the first child interactive control
 * (which causes spurious focus rings and immediate Tooltip popups on icon buttons),
 * while still moving keyboard focus into the overlay container so Tab & Escape work cleanly.
 */
export function focusPopoverContainerOnOpen(event: Event): void {
  event.preventDefault()
  const target = event.currentTarget ?? event.target
  if (isFocusableLike(target)) {
    target.focus({ preventScroll: true })
  }
}

/**
 * Drop-in spread props for non-input Radix `<Popover.Content {...NON_INPUT_POPOVER_FOCUS_PROPS}>`.
 */
export const NON_INPUT_POPOVER_FOCUS_PROPS = {
  tabIndex: -1,
  onOpenAutoFocus: focusPopoverContainerOnOpen,
} as const
