/**
 * Pure domain helpers for AutoRefreshCountdown & HeaderRefresh:
 * deterministic 9-state machine (including exponential backoff & error circuit breaker),
 * zero-jitter countdown & freshness formatters, circular ring progress calculation,
 * failure normalization (thrown Error + TanStack Query `{ isError: true }` / `{ ok: false }`),
 * background-tab catch-up rules, and safe localStorage preference persistence.
 */

export const REFRESH_DEFAULT_S = 300
export const REFRESH_MAX_COUNT = 2016
export const REFRESH_WARNING_THRESHOLD = 10
export const REFRESH_MAX_CONSECUTIVE_ERRORS = 3
export const REFRESH_BACKOFF_MULTIPLIER = 2
export const REFRESH_MAX_BACKOFF_S = 300
export const REFRESH_REQUEST_TIMEOUT_MS = 30_000
export const DEFAULT_REFRESH_INTERVALS: readonly number[] = [10, 30, 60, REFRESH_DEFAULT_S]

export type AutoRefreshVariant = 'split' | 'pill' | 'minimal'
export type AutoRefreshSize = 'sm' | 'md'
export type AutoRefreshQuotaDisplay = 'auto' | 'always' | 'never'

export type AutoRefreshStatus =
  | 'active'
  | 'refreshing'
  | 'paused-hidden'
  | 'offline'
  | 'backoff'
  | 'error'
  | 'warning'
  | 'capped'
  | 'off'

export interface AutoRefreshErrorMeta {
  consecutiveErrors: number
  maxConsecutiveErrors: number
  circuitOpen: boolean
  nextDelaySec: number | null
  message: string
}

export interface PersistedRefreshPrefs {
  enabled: boolean
  intervalSec: number
  pauseWhenHidden: boolean
}

export interface AutoRefreshLabels {
  refreshNow: string
  settingsAria: string
  popoverTitle: string
  offOption: string
  statusActive: string
  statusRefreshing: string
  statusPausedHidden: string
  statusOffline: string
  statusBackoff: string
  statusError: string
  statusWarning: string
  statusCapped: string
  statusOff: string
  cappedShort: string
  offlineShort: string
  errorShort: string
  lastUpdated: string
  neverUpdated: string
  nextRefresh: string
  nextRetry: string
  quotaLabel: string
  quotaRemaining: (remaining: number) => string
  failureCounter: (count: number, max: number) => string
  resetAndResume: string
  retryAndResume: string
  pauseWhenHiddenLabel: string
  pauseWhenHiddenHint: string
  manualModeHint: string
  timeoutError: string
  unknownError: string
}

export const ZH_AUTO_REFRESH_LABELS: Readonly<AutoRefreshLabels> = {
  refreshNow: '立即刷新',
  settingsAria: '自动刷新设置',
  popoverTitle: '自动刷新',
  offOption: '关闭',
  statusActive: '实时轮询中',
  statusRefreshing: '正在刷新…',
  statusPausedHidden: '切后台挂起',
  statusOffline: '网络已断开',
  statusBackoff: '异常退避重试中',
  statusError: '连续失败已熔断',
  statusWarning: '临近轮询上限',
  statusCapped: '已达上限熔断',
  statusOff: '手动模式',
  cappedShort: '已熔断',
  offlineShort: '离线',
  errorShort: '异常暂停',
  lastUpdated: '上次更新',
  neverUpdated: '尚未刷新',
  nextRefresh: '下次刷新',
  nextRetry: '退避重试',
  quotaLabel: '轮询额度',
  quotaRemaining: (n) => `剩余 ${n} 次`,
  failureCounter: (count, max) => `连续失败 ${count}/${max} 次`,
  resetAndResume: '重置并继续',
  retryAndResume: '重试并恢复',
  pauseWhenHiddenLabel: '切后台 / 断网自动暂停',
  pauseWhenHiddenHint: '回到前台若已超周期将自动补刷',
  manualModeHint: '已关闭自动轮询，点击左侧按钮手动刷新',
  timeoutError: '刷新请求超时',
  unknownError: '刷新请求失败',
}

export const EN_AUTO_REFRESH_LABELS: Readonly<AutoRefreshLabels> = {
  refreshNow: 'Refresh now',
  settingsAria: 'Auto-refresh settings',
  popoverTitle: 'Auto Refresh',
  offOption: 'Off',
  statusActive: 'Live polling',
  statusRefreshing: 'Refreshing…',
  statusPausedHidden: 'Paused in background',
  statusOffline: 'Offline',
  statusBackoff: 'Retrying with backoff',
  statusError: 'Paused on errors',
  statusWarning: 'Approaching cap',
  statusCapped: 'Cap reached',
  statusOff: 'Manual',
  cappedShort: 'Capped',
  offlineShort: 'Offline',
  errorShort: 'Error',
  lastUpdated: 'Updated',
  neverUpdated: 'Not yet',
  nextRefresh: 'Next in',
  nextRetry: 'Retry in',
  quotaLabel: 'Poll budget',
  quotaRemaining: (n) => `${n} left`,
  failureCounter: (count, max) => `${count}/${max} failed`,
  resetAndResume: 'Reset & resume',
  retryAndResume: 'Retry & resume',
  pauseWhenHiddenLabel: 'Pause in background / offline',
  pauseWhenHiddenHint: 'Auto catch-up on return if overdue',
  manualModeHint: 'Polling paused; click left button to refresh manually',
  timeoutError: 'Refresh request timed out',
  unknownError: 'Refresh request failed',
}

/** Clamp interval seconds safely to >= 1s so a zero/NaN config can never create a tight loop. */
export function sanitizeIntervalSec(sec: number, fallback = 30): number {
  if (!Number.isFinite(sec) || sec < 1) {
    return Number.isFinite(fallback) && fallback >= 1 ? Math.round(fallback) : 30
  }
  return Math.max(1, Math.round(sec))
}

/** Clamp max auto-poll count safely to a finite integer >= 1 so NaN/0 can never bypass the hard cap. */
export function sanitizeMaxCount(maxCount: number, fallback = REFRESH_MAX_COUNT): number {
  if (!Number.isFinite(maxCount) || maxCount < 1) {
    return Number.isFinite(fallback) && fallback >= 1 ? Math.floor(fallback) : REFRESH_MAX_COUNT
  }
  return Math.max(1, Math.floor(maxCount))
}

/** Sanitize selectable interval presets: positive integers, deduplicated, preserving order. */
export function sanitizeIntervals(intervals: readonly number[]): number[] {
  const seen = new Set<number>()
  const out: number[] = []
  for (const raw of intervals) {
    if (!Number.isFinite(raw) || raw < 1) continue
    const val = Math.round(raw)
    if (!seen.has(val)) {
      seen.add(val)
      out.push(val)
    }
  }
  return out.length > 0 ? out : [...DEFAULT_REFRESH_INTERVALS]
}

/**
 * Compute bounded exponential backoff delay in seconds after `consecutiveErrors` failures.
 * Never shrinks below `baseIntervalSec`, and caps cleanly at `max(baseIntervalSec, maxBackoffSec)`.
 */
export function computeBackoffDelaySec(
  baseIntervalSec: number,
  consecutiveErrors: number,
  options?: {
    multiplier?: number
    maxBackoffSec?: number
  },
): number {
  const base = sanitizeIntervalSec(baseIntervalSec)
  const failures = Math.max(0, Math.floor(consecutiveErrors))
  if (failures === 0) return base
  const rawMult = options?.multiplier ?? REFRESH_BACKOFF_MULTIPLIER
  const mult = Number.isFinite(rawMult) && rawMult >= 1 ? rawMult : REFRESH_BACKOFF_MULTIPLIER
  const rawCap = options?.maxBackoffSec ?? REFRESH_MAX_BACKOFF_S
  const cap = Math.max(base, sanitizeIntervalSec(rawCap, REFRESH_MAX_BACKOFF_S))
  const scaled = Math.round(base * mult ** Math.min(failures, 10))
  return Math.max(base, Math.min(cap, scaled))
}

/** Extract a concise human-readable error message from any unknown thrown value. */
export function formatRefreshErrorMessage(err: unknown, fallback = 'Refresh failed'): string {
  if (err instanceof Error && err.message.trim()) return err.message.trim()
  if (typeof err === 'string' && err.trim()) return err.trim()
  if (err && typeof err === 'object' && 'message' in err) {
    const msg = (err as { message?: unknown }).message
    if (typeof msg === 'string' && msg.trim()) return msg.trim()
  }
  return fallback
}

/**
 * Inspect a resolved `onRefresh()` return value for soft-error conventions:
 * - `false`
 * - `{ ok: false, error?, status?, statusText?, message? }` (including Fetch `Response`)
 * - `{ isError: true, error? }` (TanStack Query `refetch()` result without `throwOnError`)
 * - `{ status: 'error', error | isError | fetchStatus }` (avoids false positives on plain domain payloads)
 * - `{ status: 'rejected', reason }` / `{ status: 'fulfilled', value }` (`Promise.allSettled`)
 * - Arrays of results (`Promise.all([q1.refetch(), q2.refetch()])`, `Promise.allSettled(...)`)
 */
export function extractRefreshFailure(
  result: unknown,
  fallbackMessage = 'Refresh failed',
  depth = 0,
): { failed: false } | { failed: true; error: unknown; message: string } {
  if (result === false) {
    return { failed: true, error: new Error(fallbackMessage), message: fallbackMessage }
  }
  if (Array.isArray(result)) {
    if (depth >= 4) return { failed: false }
    for (const item of result) {
      const inner = extractRefreshFailure(item, fallbackMessage, depth + 1)
      if (inner.failed) return inner
    }
    return { failed: false }
  }
  if (result && typeof result === 'object') {
    const rec = result as Record<string, unknown>

    if (rec.status === 'rejected' && 'reason' in rec) {
      const err = rec.reason ?? new Error(fallbackMessage)
      return {
        failed: true,
        error: err,
        message: formatRefreshErrorMessage(err, fallbackMessage),
      }
    }

    if (rec.status === 'fulfilled' && 'value' in rec && depth < 4) {
      return extractRefreshFailure(rec.value, fallbackMessage, depth + 1)
    }

    if (rec.isError === true) {
      const err = rec.error ?? new Error(fallbackMessage)
      return {
        failed: true,
        error: err,
        message: formatRefreshErrorMessage(err, fallbackMessage),
      }
    }

    if (rec.ok === false) {
      if (rec.error !== undefined && rec.error !== null) {
        return {
          failed: true,
          error: rec.error,
          message: formatRefreshErrorMessage(rec.error, fallbackMessage),
        }
      }
      const status = typeof rec.status === 'number' && Number.isFinite(rec.status) ? rec.status : null
      const statusText = typeof rec.statusText === 'string' ? rec.statusText.trim() : ''
      const msgField = typeof rec.message === 'string' ? rec.message.trim() : ''
      let message = fallbackMessage
      if (status !== null && statusText) {
        message = msgField ? `HTTP ${status} ${statusText}: ${msgField}` : `HTTP ${status} ${statusText}`
      } else if (status !== null) {
        message = msgField ? `HTTP ${status}: ${msgField}` : `HTTP ${status}`
      } else if (msgField) {
        message = msgField
      } else if (statusText) {
        message = statusText
      }
      return {
        failed: true,
        error: new Error(message),
        message,
      }
    }

    if (rec.status === 'error') {
      const hasQueryErrorMeta =
        ('error' in rec && rec.error !== undefined && rec.error !== null) ||
        typeof rec.fetchStatus === 'string' ||
        typeof rec.isError === 'boolean'
      if (hasQueryErrorMeta) {
        const err = rec.error ?? new Error(fallbackMessage)
        return {
          failed: true,
          error: err,
          message: formatRefreshErrorMessage(err, fallbackMessage),
        }
      }
    }
  }
  return { failed: false }
}

/** Format an interval option cleanly (`10s`, `30s`, `1m`, `5m`, `1h`). */
export function formatIntervalLabel(sec: number): string {
  const safe = Math.max(1, Math.round(sec))
  if (safe >= 3600 && safe % 3600 === 0) return `${safe / 3600}h`
  if (safe >= 60 && safe % 60 === 0) return `${safe / 60}m`
  return `${safe}s`
}

/**
 * Format remaining seconds compactly without layout thrash:
 * `< 60s` renders `28s`, `>= 60s` renders `4:57` (never unreadable `297s`).
 */
export function formatCountdown(remainingSec: number): string {
  const safe = Math.max(0, Math.ceil(remainingSec))
  if (safe < 60) return `${safe}s`
  const mins = Math.floor(safe / 60)
  const secs = safe % 60
  return `${mins}:${String(secs).padStart(2, '0')}`
}

/** Format elapsed seconds since the last successful refresh. */
export function formatRelativeAge(ageSec: number, isZh: boolean): string {
  const safe = Math.max(0, Math.floor(ageSec))
  if (safe < 3) return isZh ? '刚刚' : 'just now'
  if (safe < 60) return isZh ? `${safe}s 前` : `${safe}s ago`
  const mins = Math.floor(safe / 60)
  if (mins < 60) return isZh ? `${mins}m 前` : `${mins}m ago`
  const hrs = Math.floor(mins / 60)
  return isZh ? `${hrs}h 前` : `${hrs}h ago`
}

/** Format local HH:MM:SS clock readout. */
export function formatClockTime(ms: number): string {
  const d = new Date(ms)
  const hh = String(d.getHours()).padStart(2, '0')
  const mm = String(d.getMinutes()).padStart(2, '0')
  const ss = String(d.getSeconds()).padStart(2, '0')
  return `${hh}:${mm}:${ss}`
}

/** Compute remaining fraction in `0..1` for the micro circular countdown ring. */
export function computeRingProgress(remainingSec: number, cycleSec: number): number {
  if (!Number.isFinite(cycleSec) || cycleSec <= 0) return 0
  if (!Number.isFinite(remainingSec)) return 0
  return Math.max(0, Math.min(1, remainingSec / cycleSec))
}

/** Derive the canonical UI status from live operational and error flags. */
export function deriveRefreshStatus(options: {
  enabled: boolean
  refreshing: boolean
  capped: boolean
  errorTripped?: boolean
  consecutiveErrors?: number
  isHidden: boolean
  pauseWhenHidden: boolean
  isOnline: boolean
  pauseWhenOffline: boolean
  count: number
  maxCount: number
  warningThreshold?: number
}): AutoRefreshStatus {
  if (options.refreshing) return 'refreshing'
  if (options.errorTripped) return 'error'
  if (options.capped) return 'capped'
  if (!options.enabled) return 'off'
  if (!options.isOnline && options.pauseWhenOffline) return 'offline'
  if (options.isHidden && options.pauseWhenHidden) return 'paused-hidden'
  if ((options.consecutiveErrors ?? 0) > 0) return 'backoff'
  const warn = options.warningThreshold ?? REFRESH_WARNING_THRESHOLD
  const safeMax = sanitizeMaxCount(options.maxCount)
  const remainingQuota = Math.max(0, safeMax - options.count)
  if (remainingQuota <= warn) return 'warning'
  return 'active'
}

/**
 * Determine whether returning from a hidden tab should trigger an immediate catch-up refresh.
 * Never auto-fires when circuit-broken (`errorTripped`), capped, or offline (when `pauseWhenOffline`),
 * and respects the active backoff delay.
 */
export function shouldCatchUpOnReturn(options: {
  enabled: boolean
  capped: boolean
  errorTripped?: boolean
  pauseWhenHidden: boolean
  refreshOnReturn: boolean
  isOnline?: boolean
  pauseWhenOffline?: boolean
  hiddenAtMs: number | null
  nowMs: number
  intervalSec: number
}): boolean {
  if (
    !options.enabled ||
    options.capped ||
    options.errorTripped ||
    !options.pauseWhenHidden ||
    !options.refreshOnReturn
  ) {
    return false
  }
  if (options.isOnline === false && options.pauseWhenOffline !== false) {
    return false
  }
  if (options.hiddenAtMs === null) return false
  const elapsedMs = options.nowMs - options.hiddenAtMs
  return elapsedMs >= sanitizeIntervalSec(options.intervalSec) * 1000
}

/** Safely load persisted refresh preferences from localStorage (SSR and private-mode safe). */
export function loadPersistedRefreshPrefs(
  storageKey: string | undefined,
  validIntervals: readonly number[],
  storage?: Pick<Storage, 'getItem'> | null,
): Partial<PersistedRefreshPrefs> | null {
  if (!storageKey) return null
  const store = storage ?? (typeof window !== 'undefined' ? window.localStorage : null)
  if (!store) return null
  try {
    const raw = store.getItem(storageKey)
    if (!raw) return null
    const parsed = JSON.parse(raw) as Partial<PersistedRefreshPrefs>
    const out: Partial<PersistedRefreshPrefs> = {}
    if (typeof parsed.enabled === 'boolean') out.enabled = parsed.enabled
    if (typeof parsed.intervalSec === 'number' && validIntervals.includes(parsed.intervalSec)) {
      out.intervalSec = parsed.intervalSec
    }
    if (typeof parsed.pauseWhenHidden === 'boolean') out.pauseWhenHidden = parsed.pauseWhenHidden
    return Object.keys(out).length > 0 ? out : null
  } catch {
    return null
  }
}

/** Safely persist refresh preferences into localStorage. */
export function savePersistedRefreshPrefs(
  storageKey: string | undefined,
  prefs: PersistedRefreshPrefs,
  storage?: Pick<Storage, 'setItem'> | null,
): void {
  if (!storageKey) return
  const store = storage ?? (typeof window !== 'undefined' ? window.localStorage : null)
  if (!store) return
  try {
    store.setItem(storageKey, JSON.stringify(prefs))
  } catch {
    // Ignore storage quota or private-mode security errors
  }
}
