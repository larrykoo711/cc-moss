import type {
  AgyAccount,
  AgyAccountsResponse,
  AgyQuotaBucket,
  QuotaHibernationStatus,
} from './types'

export type QuotaTone = 'ok' | 'warn' | 'err'
export type QuotaFamily = 'gemini' | 'claude'
export type QuotaWindow = '5h' | 'weekly'

export interface QuotaMeterSpec {
  key: string
  family: QuotaFamily
  window: QuotaWindow
  label: string
}

/** Gemini first, Claude (small third-party pool) second. */
export const QUOTA_METER_SPECS: readonly QuotaMeterSpec[] = [
  { key: 'gemini_5h', family: 'gemini', window: '5h', label: '5h' },
  { key: 'gemini_weekly', family: 'gemini', window: 'weekly', label: '本周' },
  { key: 'claude_5h', family: 'claude', window: '5h', label: '5h' },
  { key: 'claude_weekly', family: 'claude', window: 'weekly', label: '本周' },
]

export const QUOTA_FAMILY_LABEL: Record<QuotaFamily, string> = {
  gemini: 'Gemini',
  claude: 'Claude',
}

const EXHAUSTED_EPSILON = 0.0001

export function isBucketExhausted(bucket: AgyQuotaBucket | null | undefined): boolean {
  if (!bucket) return false
  if (bucket.exhausted) return true
  return Number.isFinite(bucket.remaining_fraction) && bucket.remaining_fraction <= EXHAUSTED_EPSILON
}

/** Remaining percent (0..100), rounded; never shows 0 while some quota is still left. */
export function quotaPercent(bucket: AgyQuotaBucket | null | undefined): number {
  if (!bucket || isBucketExhausted(bucket)) return 0
  const raw = Number.isFinite(bucket.remaining_fraction) ? bucket.remaining_fraction : 0
  const pct = Math.round(Math.max(0, Math.min(1, raw)) * 100)
  return pct === 0 ? 1 : pct
}

/** >50 ok, 20..50 warn, <20 (or exhausted) err. */
export function quotaTone(bucket: AgyQuotaBucket | null | undefined): QuotaTone {
  if (!bucket || isBucketExhausted(bucket)) return 'err'
  const pct = quotaPercent(bucket)
  if (pct > 50) return 'ok'
  if (pct >= 20) return 'warn'
  return 'err'
}

export function quotaToneVar(tone: QuotaTone): string {
  if (tone === 'ok') return 'var(--status-ok)'
  if (tone === 'warn') return 'var(--status-warn)'
  return 'var(--status-err)'
}

/** Compact countdown: `2d 3h` / `3h 12m` / `12m` / `<1m`; null when unknown. */
export function formatResetCountdown(
  resetAtMs: number | null | undefined,
  nowMs: number,
): string | null {
  if (resetAtMs === null || resetAtMs === undefined || !Number.isFinite(resetAtMs) || resetAtMs <= 0) {
    return null
  }
  const diff = resetAtMs - nowMs
  if (diff <= 60_000) return '<1m'
  const totalMin = Math.floor(diff / 60_000)
  const days = Math.floor(totalMin / 1440)
  const hours = Math.floor((totalMin % 1440) / 60)
  const mins = totalMin % 60
  if (days > 0) return hours > 0 ? `${days}d ${hours}h` : `${days}d`
  if (hours > 0) return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`
  return `${mins}m`
}

/** Caption under a meter: exhausted shows when it resets, otherwise the countdown. */
export function bucketCaption(bucket: AgyQuotaBucket | null | undefined, nowMs: number): string {
  if (!bucket) return '—'
  const countdown = formatResetCountdown(bucket.reset_at_ms, nowMs)
  if (isBucketExhausted(bucket)) {
    return countdown ? `已用完 · ${countdown} 后重置` : '已用完'
  }
  return countdown ? `${countdown} 后重置` : '—'
}

export function familyBuckets(account: AgyAccount, family: QuotaFamily): AgyQuotaBucket[] {
  return QUOTA_METER_SPECS.filter((s) => s.family === family)
    .map((s) => account.buckets[s.key])
    .filter((b): b is AgyQuotaBucket => Boolean(b))
}

export function isFamilyExhausted(account: AgyAccount, family: QuotaFamily): boolean {
  return familyBuckets(account, family).some((b) => isBucketExhausted(b))
}

export function isFamilyAvailable(account: AgyAccount, family: QuotaFamily): boolean {
  const buckets = familyBuckets(account, family)
  return buckets.length > 0 && buckets.every((b) => !isBucketExhausted(b))
}

/** Claude is the only pool left: Gemini is out but Claude still has quota. */
export function isClaudeFallbackOnly(account: AgyAccount): boolean {
  return isFamilyExhausted(account, 'gemini') && isFamilyAvailable(account, 'claude')
}

export interface TightestBucket {
  spec: QuotaMeterSpec
  bucket: AgyQuotaBucket
  percent: number
  tone: QuotaTone
}

/** The lowest remaining bucket of an account (exhausted wins). */
export function tightestBucket(account: AgyAccount | null | undefined): TightestBucket | null {
  if (!account) return null
  let best: TightestBucket | null = null
  for (const spec of QUOTA_METER_SPECS) {
    const bucket = account.buckets[spec.key]
    if (!bucket) continue
    const percent = quotaPercent(bucket)
    if (!best || percent < best.percent) {
      best = { spec, bucket, percent, tone: quotaTone(bucket) }
    }
  }
  return best
}

export function activeAccount(data: AgyAccountsResponse | null | undefined): AgyAccount | null {
  return data?.accounts.find((a) => a.is_active_login) ?? null
}

/** Active login first, then accounts that still host sessions, then the rest. */
export function sortAccounts(accounts: readonly AgyAccount[]): AgyAccount[] {
  return [...accounts].sort((a, b) => {
    if (a.is_active_login !== b.is_active_login) return a.is_active_login ? -1 : 1
    if (a.sessions.length !== b.sessions.length) return b.sessions.length - a.sessions.length
    return b.observed_at_ms - a.observed_at_ms
  })
}

const DEFAULT_RESET_WINDOW_MS = 5 * 3_600_000

/** True when quota-limit auto-hibernation is currently active. */
export function isQuotaHibernating(h?: QuotaHibernationStatus | null): boolean {
  return Boolean(h && h.active === true)
}

/**
 * Live ticking countdown label for quota wake ETA:
 * - null / non-positive: waiting label
 * - <= 0 remaining: resetting-soon label
 * - >= 24h: compact day/hour label
 * - < 24h: 'HH:MM:SS'
 */
export function formatLiveCountdown(targetMs: number | null | undefined, nowMs: number): string {
  if (
    targetMs === null ||
    targetMs === undefined ||
    !Number.isFinite(targetMs) ||
    targetMs <= 0
  ) {
    return '等待中'
  }
  const diffMs = targetMs - nowMs
  if (diffMs <= 0) return '即将重置'

  const totalSec = Math.floor(diffMs / 1000)
  if (totalSec <= 0) return '即将重置'

  if (totalSec >= 86_400) {
    const days = Math.floor(totalSec / 86_400)
    const hours = Math.floor((totalSec % 86_400) / 3600)
    return hours > 0 ? `${days}天 ${hours}时` : `${days}天`
  }

  const hh = String(Math.floor(totalSec / 3600)).padStart(2, '0')
  const mm = String(Math.floor((totalSec % 3600) / 60)).padStart(2, '0')
  const ss = String(totalSec % 60).padStart(2, '0')
  return `${hh}:${mm}:${ss}`
}

/**
 * Elapsed progress percentage (0..100) from hibernation start (`sinceMs`) toward `targetMs`.
 * Falls back to a standard 5h window when `sinceMs` is unavailable or invalid.
 */
export function computeResetArcPercent(
  sinceMs: number,
  targetMs: number | null | undefined,
  nowMs: number,
): number {
  if (
    targetMs === null ||
    targetMs === undefined ||
    !Number.isFinite(targetMs) ||
    targetMs <= 0
  ) {
    return 0
  }
  if (nowMs >= targetMs) return 100

  const hasValidSpan = Number.isFinite(sinceMs) && sinceMs > 0 && sinceMs < targetMs
  const startMs = hasValidSpan ? sinceMs : targetMs - DEFAULT_RESET_WINDOW_MS
  const spanMs = targetMs - startMs
  if (spanMs <= 0) return 100

  const elapsedMs = Math.max(0, nowMs - startMs)
  const pct = Math.round((elapsedMs / spanMs) * 100)
  return Math.max(0, Math.min(100, pct))
}

/** Concise elapsed hibernation duration label (e.g. '28m', '1h 12m', '<1m'). */
export function formatSleepElapsed(sinceMs: number | null | undefined, nowMs: number): string | null {
  if (sinceMs === null || sinceMs === undefined || !Number.isFinite(sinceMs) || sinceMs <= 0) {
    return null
  }
  const diffMs = Math.max(0, nowMs - sinceMs)
  if (diffMs < 60_000) return '<1m'
  const totalMin = Math.floor(diffMs / 60_000)
  const days = Math.floor(totalMin / 1440)
  const hours = Math.floor((totalMin % 1440) / 60)
  const mins = totalMin % 60
  if (days > 0) return hours > 0 ? `${days}d ${hours}h` : `${days}d`
  if (hours > 0) return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`
  return `${mins}m`
}
