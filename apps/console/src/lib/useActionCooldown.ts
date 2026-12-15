import { useCallback, useEffect, useMemo, useState } from 'react'

const STORAGE_PREFIX = 'cc-moss:cooldown:v1:'

function readRemainingSec(storageKey: string): number {
  if (typeof window === 'undefined') return 0
  try {
    const raw = window.localStorage.getItem(storageKey)
    if (!raw) return 0
    const expiresAt = Number(raw)
    if (!Number.isFinite(expiresAt)) return 0
    const diff = Math.ceil((expiresAt - Date.now()) / 1000)
    if (diff <= 0) {
      window.localStorage.removeItem(storageKey)
      return 0
    }
    return diff
  } catch {
    return 0
  }
}

function writeExpiresAt(storageKey: string, durationSec: number): void {
  if (typeof window === 'undefined' || durationSec <= 0) return
  try {
    const expiresAt = Date.now() + durationSec * 1000
    window.localStorage.setItem(storageKey, String(expiresAt))
  } catch {
    // Ignore storage quota or private mode failures.
  }
}

export interface ActionCooldownState {
  /** True while the cooldown window is active. */
  active: boolean
  /** Remaining whole seconds (>= 0). */
  remainingSec: number
  /** Starts or restarts the cooldown timer (defaults to the hook's cooldownSec). */
  trigger: (overrideSec?: number) => void
  /** Clears an active cooldown early. */
  reset: () => void
}

/**
 * Persistent client-side cooldown timer backed by localStorage.
 * Prevents repeated rapid clicks on heavy sync / agent-dispatch / reconcile actions,
 * surviving page reloads and tab switches.
 */
export function useActionCooldown(key: string, cooldownSec: number): ActionCooldownState {
  const storageKey = `${STORAGE_PREFIX}${key}`
  const [remainingSec, setRemainingSec] = useState<number>(() => readRemainingSec(storageKey))

  useEffect(() => {
    setRemainingSec(readRemainingSec(storageKey))
  }, [storageKey])

  const active = remainingSec > 0

  useEffect(() => {
    if (!active) return
    const timer = window.setInterval(() => {
      const next = readRemainingSec(storageKey)
      setRemainingSec((prev) => (prev === next ? prev : next))
    }, 500)
    return () => window.clearInterval(timer)
  }, [active, storageKey])

  const trigger = useCallback(
    (overrideSec?: number) => {
      const dur = Math.max(1, Math.round(overrideSec ?? cooldownSec))
      writeExpiresAt(storageKey, dur)
      setRemainingSec(dur)
    },
    [storageKey, cooldownSec],
  )

  const reset = useCallback(() => {
    try {
      window.localStorage.removeItem(storageKey)
    } catch {
      // Ignore storage errors.
    }
    setRemainingSec(0)
  }, [storageKey])

  return useMemo(
    () => ({
      active,
      remainingSec,
      trigger,
      reset,
    }),
    [active, remainingSec, trigger, reset],
  )
}
