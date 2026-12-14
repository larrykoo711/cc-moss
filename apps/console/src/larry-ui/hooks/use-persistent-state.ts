// @larry-ui-source: components/hooks/use-persistent-state.ts
import { useCallback, useEffect, useRef, useState } from 'react'

export interface UsePersistentStateOptions<T> {
  storage?: 'local' | 'session'
  /**
   * When true (default), initializes with `initialValue` during SSR and first client render,
   * then hydrates from storage inside `useEffect` to prevent React hydration mismatches.
   */
  ssrSafe?: boolean
  /** Optional runtime guard rejecting corrupted or schema-drifted persisted payloads. */
  validate?: (candidate: unknown) => candidate is T
}

function getStorage(kind: 'local' | 'session'): Storage | null {
  if (typeof window === 'undefined') return null
  try {
    return kind === 'session' ? window.sessionStorage : window.localStorage
  } catch {
    return null
  }
}

function readStoredValue<T>(
  key: string,
  kind: 'local' | 'session',
  fallback: T,
  validate?: (candidate: unknown) => candidate is T,
): T {
  const store = getStorage(kind)
  if (!store) return fallback
  try {
    const raw = store.getItem(key)
    if (raw === null) return fallback
    const parsed: unknown = JSON.parse(raw)
    if (validate && !validate(parsed)) return fallback
    return parsed as T
  } catch {
    return fallback
  }
}

/**
 * SSR-safe persistent state hook backed by `localStorage` or `sessionStorage`.
 * All storage access is wrapped in `try/catch` for Safari private-mode and quota safety.
 */
export function usePersistentState<T>(
  key: string,
  initialValue: T,
  options: UsePersistentStateOptions<T> = {},
) {
  const { storage = 'local', ssrSafe = true, validate } = options
  const initialRef = useRef(initialValue)
  initialRef.current = initialValue
  const validateRef = useRef(validate)
  validateRef.current = validate

  const [value, setValueState] = useState<T>(() =>
    ssrSafe
      ? initialValue
      : readStoredValue(key, storage, initialValue, validate),
  )
  const [hydrated, setHydrated] = useState(!ssrSafe)

  useEffect(() => {
    const stored = readStoredValue(key, storage, initialRef.current, validateRef.current)
    setValueState(stored)
    setHydrated(true)
  }, [key, storage])

  const setValue = useCallback(
    (next: T | ((prev: T) => T)) => {
      setValueState((prev) => {
        const resolved = typeof next === 'function' ? (next as (p: T) => T)(prev) : next
        const store = getStorage(storage)
        if (store) {
          try {
            store.setItem(key, JSON.stringify(resolved))
          } catch {
            // Ignore quota / private-mode write failures
          }
        }
        return resolved
      })
    },
    [key, storage],
  )

  const reset = useCallback(() => {
    setValueState(initialRef.current)
    const store = getStorage(storage)
    if (store) {
      try {
        store.removeItem(key)
      } catch {
        // Ignore storage errors
      }
    }
  }, [key, storage])

  return [value, setValue, { hydrated, reset }] as const
}
