import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react'

export const PERSISTED_FILTER_PREFIX = 'moss.console.filter.v1.'

export interface UsePersistedStateOptions<T> {
  /** Runtime type guard to reject corrupted or outdated stored values. */
  validate?: (value: unknown) => value is T
}

export function isBoolean(v: unknown): v is boolean {
  return typeof v === 'boolean'
}

export function isNonEmptyString(v: unknown): v is string {
  return typeof v === 'string' && v.length > 0
}

export function isOneOf<T extends string>(allowed: readonly T[]): (value: unknown) => value is T {
  const set = new Set<string>(allowed)
  return (value: unknown): value is T => typeof value === 'string' && set.has(value)
}

export function readPersistedState<T>(
  key: string,
  defaultValue: T,
  validate?: (value: unknown) => value is T,
): T {
  if (typeof window === 'undefined') return defaultValue
  try {
    const raw = window.localStorage.getItem(`${PERSISTED_FILTER_PREFIX}${key}`)
    if (raw === null) return defaultValue
    const parsed: unknown = JSON.parse(raw)
    if (validate) {
      return validate(parsed) ? parsed : defaultValue
    }
    return parsed as T
  } catch {
    return defaultValue
  }
}

export function writePersistedState<T>(key: string, value: T): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.setItem(`${PERSISTED_FILTER_PREFIX}${key}`, JSON.stringify(value))
  } catch {
    // Ignore storage quota or private-mode security errors
  }
}

/**
 * Persists user-selected filter & view controls in localStorage under
 * `moss.console.filter.v1.<key>` with safe SSR/private-mode handling and
 * optional runtime validation.
 */
export function usePersistedState<T>(
  key: string,
  defaultValue: T,
  options?: UsePersistedStateOptions<T>,
): [T, Dispatch<SetStateAction<T>>] {
  const validateRef = useRef(options?.validate)
  validateRef.current = options?.validate

  const [state, setState] = useState<T>(() =>
    readPersistedState(key, defaultValue, options?.validate),
  )

  const prevKeyRef = useRef(key)
  useEffect(() => {
    if (prevKeyRef.current !== key) {
      prevKeyRef.current = key
      setState(readPersistedState(key, defaultValue, validateRef.current))
    }
  }, [key, defaultValue])

  const setPersistedState: Dispatch<SetStateAction<T>> = useCallback(
    (action) => {
      setState((prev) => {
        const next = typeof action === 'function' ? (action as (p: T) => T)(prev) : action
        writePersistedState(key, next)
        return next
      })
    },
    [key],
  )

  return [state, setPersistedState]
}
