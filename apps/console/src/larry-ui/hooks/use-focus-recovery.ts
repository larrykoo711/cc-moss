// @larry-ui-source: components/hooks/use-focus-recovery.ts
import { useCallback, useEffect, useRef, type KeyboardEvent, type RefObject } from 'react'
import {
  computeRovingIndex,
  resolveSurvivorFocusKey,
  type RovingOrientation,
} from './focus-recovery-model'

export {
  NON_INPUT_POPOVER_FOCUS_PROPS,
  computeRovingIndex,
  focusPopoverContainerOnOpen,
  resolveSurvivorFocusKey,
  type RovingOrientation,
} from './focus-recovery-model'

/**
 * Restore focus to a previously active element (or explicit fallback ref) when
 * a conditional panel/drawer/inline editor closes without dropping focus onto <body>.
 */
export function useFocusRecovery(
  active: boolean,
  fallbackRef?: RefObject<HTMLElement | null>,
): void {
  const previousFocusRef = useRef<HTMLElement | null>(null)
  const wasActiveRef = useRef(active)

  useEffect(() => {
    if (active && !wasActiveRef.current) {
      const el = document.activeElement
      previousFocusRef.current = el instanceof HTMLElement ? el : null
    } else if (!active && wasActiveRef.current) {
      const target =
        previousFocusRef.current && previousFocusRef.current.isConnected
          ? previousFocusRef.current
          : fallbackRef?.current ?? null
      if (target) {
        queueMicrotask(() => {
          if (target.isConnected) target.focus({ preventScroll: true })
        })
      }
      previousFocusRef.current = null
    }
    wasActiveRef.current = active
  }, [active, fallbackRef])
}

/**
 * Keep keyboard focus anchored inside a dynamic list (tabs, conversation rows,
 * queue items) when the currently focused item is removed.
 */
export function useListFocusRecovery(
  keys: readonly string[],
  getElement: (key: string) => HTMLElement | null | undefined,
  fallbackRef?: RefObject<HTMLElement | null>,
): void {
  const prevKeysRef = useRef<readonly string[]>(keys)
  const focusedKeyRef = useRef<string | null>(null)

  useEffect(() => {
    function trackFocus() {
      const activeEl = document.activeElement
      if (!(activeEl instanceof HTMLElement)) {
        focusedKeyRef.current = null
        return
      }
      for (const k of prevKeysRef.current) {
        const el = getElement(k)
        if (el && (el === activeEl || el.contains(activeEl))) {
          focusedKeyRef.current = k
          return
        }
      }
      focusedKeyRef.current = null
    }

    document.addEventListener('focusin', trackFocus, true)
    return () => document.removeEventListener('focusin', trackFocus, true)
  }, [getElement])

  useEffect(() => {
    const prev = prevKeysRef.current
    const focused = focusedKeyRef.current
    if (focused && !keys.includes(focused)) {
      const survivor = resolveSurvivorFocusKey(prev, keys, focused)
      const target = survivor ? getElement(survivor) : fallbackRef?.current
      if (target) {
        queueMicrotask(() => {
          if (target.isConnected) target.focus({ preventScroll: true })
        })
      }
      focusedKeyRef.current = survivor
    }
    prevKeysRef.current = keys
  }, [keys, getElement, fallbackRef])
}

export interface UseRovingFocusOptions {
  orientation?: RovingOrientation
  loop?: boolean
  selector?: string
}

/**
 * Attach Arrow/Home/End roving keyboard navigation to a container ref.
 */
export function useRovingFocus<T extends HTMLElement = HTMLElement>(
  containerRef: RefObject<T | null>,
  options?: UseRovingFocusOptions,
): (event: KeyboardEvent<T>) => void {
  const orientation = options?.orientation ?? 'vertical'
  const loop = options?.loop ?? true
  const selector =
    options?.selector ??
    '[data-roving-item]:not([disabled]):not([aria-disabled="true"]), [role="tab"]:not([disabled]), [role="option"]:not([aria-disabled="true"])'

  return useCallback(
    (event: KeyboardEvent<T>) => {
      const root = containerRef.current
      if (!root) return
      const items = Array.from(root.querySelectorAll<HTMLElement>(selector))
      if (items.length === 0) return

      const currentIndex = items.findIndex(
        (el) => el === document.activeElement || el.contains(document.activeElement),
      )
      const nextIndex = computeRovingIndex(
        event.key,
        currentIndex,
        items.length,
        orientation,
        loop,
      )
      if (nextIndex === null) return

      event.preventDefault()
      items[nextIndex]?.focus()
    },
    [containerRef, loop, orientation, selector],
  )
}
