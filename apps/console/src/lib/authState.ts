import { useSyncExternalStore } from 'react'

export const CONSOLE_AUTH_EXPIRED_TITLE = '会话已过期'
export const CONSOLE_AUTH_EXPIRED_MESSAGE = '当前会话已过期，重新打开控制台链接即可继续'

const CONSOLE_AUTH_MESSAGE_PATTERNS: readonly RegExp[] = [
  /^authentication required$/i,
  /^missing token parameter$/i,
  /^invalid web console token$/i,
  /^access denied$/i,
  /^unauthorized$/i,
  /^unauthenticated$/i,
  /\bsession\s+expired\b/i,
  /\btoken\s+expired\b/i,
  /登录(?:态)?已过期/,
  /请重新登录/,
  /当前会话已过期/,
]

let authExpired = false
const authListeners = new Set<() => void>()

function emitAuthState(): void {
  for (const listener of authListeners) {
    try {
      listener()
    } catch {
      // Isolate subscriber errors
    }
  }
}

export function getAuthExpired(): boolean {
  return authExpired
}

export function markAuthExpired(): void {
  if (authExpired) return
  authExpired = true
  emitAuthState()
}

export function clearAuthExpired(): void {
  if (!authExpired) return
  authExpired = false
  emitAuthState()
}

export function subscribeAuthExpired(listener: () => void): () => void {
  authListeners.add(listener)
  return () => {
    authListeners.delete(listener)
  }
}

/**
 * Returns true when at least one mounted UI surface (e.g. App root) is subscribed to render
 * the inline auth-expired ErrorState, preventing duplicate header toasts.
 */
export function hasAuthErrorUiSubscribers(): boolean {
  return authListeners.size > 0
}

export function useAuthExpired(): boolean {
  return useSyncExternalStore(subscribeAuthExpired, getAuthExpired, () => false)
}

function readRawMessage(err: unknown): string {
  if (err instanceof Error) return err.message.trim()
  if (typeof err === 'string') return err.trim()
  if (err && typeof err === 'object') {
    const rec = err as { message?: unknown; error?: unknown }
    if (typeof rec.message === 'string' && rec.message.trim()) return rec.message.trim()
    if (typeof rec.error === 'string' && rec.error.trim()) return rec.error.trim()
  }
  return ''
}

function readRawStatus(err: unknown): number | null {
  if (!err || typeof err !== 'object') return null
  const rec = err as { status?: unknown; statusCode?: unknown }
  const raw = rec.status ?? rec.statusCode
  return typeof raw === 'number' && Number.isFinite(raw) ? raw : null
}

/**
 * Classifies both structured 401 errors and raw localhost console auth messages
 * (e.g. backend `"Authentication required"`) as auth-expired.
 */
export function isConsoleAuthError(err: unknown): boolean {
  if (readRawStatus(err) === 401) return true
  if (
    err instanceof Error &&
    (err.name === 'SessionExpiredError' || err.name === 'UnauthorizedError')
  ) {
    return true
  }
  const msg = readRawMessage(err)
  if (!msg) return false
  return CONSOLE_AUTH_MESSAGE_PATTERNS.some((re) => re.test(msg))
}
