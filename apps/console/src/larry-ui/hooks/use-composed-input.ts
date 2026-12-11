// @larry-ui-source: components/hooks/use-composed-input.ts
import { useCallback, useEffect, useRef, useState } from 'react'
import { isComposingKey, type ComposingKeyEvent } from './ime'

export { isComposingKey, type ComposingKeyEvent }

/**
 * Guards Enter/Escape handlers against Safari's post-compositionend race where
 * the confirming Enter keydown fires milliseconds after compositionend.
 */
export function useComposingKeyGuard(graceMs = 80) {
  const composingRef = useRef(false)
  const lastEndAtRef = useRef(0)

  const onCompositionStart = useCallback(() => {
    composingRef.current = true
  }, [])

  const onCompositionEnd = useCallback(() => {
    composingRef.current = false
    lastEndAtRef.current = typeof performance !== 'undefined' ? performance.now() : Date.now()
  }, [])

  const isGuardedKey = useCallback(
    (event: ComposingKeyEvent): boolean => {
      if (composingRef.current || isComposingKey(event)) return true
      const now = typeof performance !== 'undefined' ? performance.now() : Date.now()
      return now - lastEndAtRef.current <= graceMs
    },
    [graceMs],
  )

  return {
    isComposingRef: composingRef,
    onCompositionStart,
    onCompositionEnd,
    isGuardedKey,
  }
}

export interface UseComposedInputOptions {
  /** Optional debounce window in milliseconds for non-IME typing (default 0 = immediate). */
  debounceMs?: number
}

/**
 * Unified IME-safe controlled search/filter input hook.
 * Splits local `draft` from committed `value`, suppresses mid-composition updates,
 * deduplicates Safari's duplicate post-composition `onChange`, and supports optional debouncing.
 */
export function useComposedInput(
  value: string,
  onCommit: (next: string) => void,
  options: UseComposedInputOptions = {},
) {
  const { debounceMs = 0 } = options
  const [draft, setDraft] = useState(value)
  const composingRef = useRef(false)
  const lastCommittedRef = useRef(value)
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const onCommitRef = useRef(onCommit)
  onCommitRef.current = onCommit

  useEffect(() => {
    if (!composingRef.current && value !== lastCommittedRef.current) {
      lastCommittedRef.current = value
      setDraft(value)
    }
  }, [value])

  const cancelPending = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current)
      timerRef.current = null
    }
  }, [])

  useEffect(() => cancelPending, [cancelPending])

  const commitNow = useCallback(
    (next: string) => {
      cancelPending()
      if (next === lastCommittedRef.current) return
      lastCommittedRef.current = next
      onCommitRef.current(next)
    },
    [cancelPending],
  )

  const scheduleCommit = useCallback(
    (next: string) => {
      cancelPending()
      if (debounceMs <= 0) {
        commitNow(next)
        return
      }
      timerRef.current = setTimeout(() => {
        timerRef.current = null
        commitNow(next)
      }, debounceMs)
    },
    [cancelPending, commitNow, debounceMs],
  )

  const onChange = useCallback(
    (event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      const next = event.target.value
      setDraft(next)
      const nativeComposing =
        (event.nativeEvent as InputEvent | undefined)?.isComposing ?? false
      if (composingRef.current || nativeComposing) return
      scheduleCommit(next)
    },
    [scheduleCommit],
  )

  const onCompositionStart = useCallback(() => {
    composingRef.current = true
    cancelPending()
  }, [cancelPending])

  const onCompositionEnd = useCallback(
    (event: React.CompositionEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      composingRef.current = false
      const next = event.currentTarget.value
      setDraft(next)
      scheduleCommit(next)
    },
    [scheduleCommit],
  )

  const clear = useCallback(() => {
    composingRef.current = false
    setDraft('')
    commitNow('')
  }, [commitNow])

  return {
    draft,
    setDraft,
    commitNow,
    clear,
    inputProps: {
      value: draft,
      onChange,
      onCompositionStart,
      onCompositionEnd,
    },
  }
}
