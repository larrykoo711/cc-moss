// @larry-ui-source: components/console/format-smart-units.ts
/**
 * Smart K / M / B / T unit, currency, percentage, latency, duration, and ID formatters.
 * Includes rollover boundaries so rounding never produces "1000.00K" or "1000.00M",
 * and uses explicit unit suffixes (`fmtLatencyMs` vs `fmtDurationSeconds`) to prevent unit bugs.
 */

export const DASH = '—'

const UNIT_TIERS = [
  { threshold: 1e12, rollover: 999.995e9, suffix: 'T' },
  { threshold: 1e9, rollover: 999.995e6, suffix: 'B' },
  { threshold: 1e6, rollover: 999.995e3, suffix: 'M' },
  { threshold: 1e3, rollover: 999.995, suffix: 'K' },
] as const

function trimTrailingZeros(text: string): string {
  return text.replace(/\.0+$|(\.\d*[1-9])0+$/, '$1')
}

function formatScaled(abs: number, divisor: number, maxDecimals: number): string {
  const scaled = abs / divisor
  const decimals = scaled >= 100 ? Math.min(1, maxDecimals) : maxDecimals
  return trimTrailingZeros(scaled.toFixed(decimals))
}

/** Wrap any nullable display value with a consistent empty placeholder (`—` by default). */
export function withEmpty(
  value: string | number | null | undefined,
  emptyText = DASH,
): string {
  if (value === null || value === undefined || value === '') return emptyText
  return String(value)
}

/** Format an integer with US grouping separators (`1,234,567`). */
export function fmtInt(value: number | null | undefined, emptyText = DASH): string {
  if (value == null || !Number.isFinite(value)) return emptyText
  return Math.round(value).toLocaleString('en-US')
}

/** Format large token/request counts with automatic K / M / B / T scaling. */
export function fmtTokens(value: number | null | undefined, maxDecimals = 2): string {
  if (value == null || !Number.isFinite(value)) return DASH
  const sign = value < 0 ? '-' : ''
  const abs = Math.abs(value)
  for (const tier of UNIT_TIERS) {
    if (abs >= tier.rollover) {
      return `${sign}${formatScaled(abs, tier.threshold, maxDecimals)}${tier.suffix}`
    }
  }
  return `${sign}${Math.round(abs).toLocaleString('en-US')}`
}

/** Alias for general compact counts (requests, rows, events). */
export const fmtCompactCount = fmtTokens

/**
 * Format a percentage value.
 * Pass `isRatio = true` when input is `0..1` (e.g. `0.982` -> `"98.2%"`);
 * otherwise input is already in `0..100` (e.g. `98.2` -> `"98.2%"`).
 */
export function fmtPercent(
  value: number | null | undefined,
  options: { decimals?: number; isRatio?: boolean; signed?: boolean } = {},
): string {
  if (value == null || !Number.isFinite(value)) return DASH
  const { decimals = 1, isRatio = false, signed = false } = options
  const pct = isRatio ? value * 100 : value
  const prefix = signed && pct > 0 ? '+' : ''
  return `${prefix}${trimTrailingZeros(pct.toFixed(decimals))}%`
}

/** Format sub-second and multi-second latencies from milliseconds (`42ms`, `1.28s`, `2m 15s`). */
export function fmtLatencyMs(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return DASH
  if (ms < 1000) return `${Math.round(ms)}ms`
  const seconds = ms / 1000
  if (seconds < 60) return `${trimTrailingZeros(seconds.toFixed(seconds < 10 ? 2 : 1))}s`
  return fmtDurationSeconds(seconds)
}

/** Format human durations from seconds (`45s`, `3m 12s`, `2h 15m`, `1d 4h`). */
export function fmtDurationSeconds(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return DASH
  const total = Math.round(seconds)
  if (total < 60) return `${total}s`
  const days = Math.floor(total / 86_400)
  const hours = Math.floor((total % 86_400) / 3_600)
  const mins = Math.floor((total % 3_600) / 60)
  const secs = total % 60
  if (days > 0) return hours > 0 ? `${days}d ${hours}h` : `${days}d`
  if (hours > 0) return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`
  return secs > 0 ? `${mins}m ${secs}s` : `${mins}m`
}

/** Middle-truncate long opaque identifiers (UUID/ULID/API keys) for dense tables. */
export function fmtId(
  id: string | null | undefined,
  options: { head?: number; tail?: number } = {},
): string {
  if (!id) return DASH
  const { head = 6, tail = 4 } = options
  if (id.length <= head + tail + 1) return id
  return `${id.slice(0, head)}…${id.slice(-tail)}`
}

/** Format USD values cleanly for KPIs, tables, and alert summaries (e.g. $10.24K, $1.45M). */
export function fmtUsdSmart(
  value: number | null | undefined,
  options: { signed?: boolean } = {},
): string {
  if (value == null || !Number.isFinite(value)) return DASH
  const { signed = false } = options
  const sign = value < 0 ? '-' : signed && value > 0 ? '+' : ''
  const abs = Math.abs(value)
  for (const tier of UNIT_TIERS) {
    if (abs >= tier.rollover) {
      return `${sign}$${formatScaled(abs, tier.threshold, 2)}${tier.suffix}`
    }
  }
  if (abs === 0) return '$0'
  if (abs < 0.01) return `${sign}$${abs.toFixed(4)}`
  return `${sign}$${trimTrailingZeros(abs.toFixed(2))}`
}

/** Format exact USD values with commas and optional fixed cents / explicit sign. */
export function formatUsdExact(
  value: number | null | undefined,
  options: { alwaysCents?: boolean; signed?: boolean } = {},
): string {
  if (value == null || !Number.isFinite(value)) return DASH
  const { alwaysCents = true, signed = false } = options
  const sign = value < 0 ? '-' : signed && value > 0 ? '+' : ''
  const abs = Math.abs(value)
  const formatted = abs.toLocaleString('en-US', {
    minimumFractionDigits: alwaysCents ? 2 : abs % 1 === 0 ? 0 : 2,
    maximumFractionDigits: 2,
  })
  return `${sign}$${formatted}`
}

/** Parse shorthand USD inputs such as "5k", "100K", "1.5M", "$2,500", "-12.5k". */
export function parseCompactUsd(raw: string): number | null {
  const cleaned = raw.trim().replace(/[$,_\s]/g, '')
  if (!cleaned) return null
  const match = /^([+-]?\d+(?:\.\d+)?)([kKmMbBtT])?$/.exec(cleaned)
  if (!match) return null
  const base = Number(match[1])
  if (!Number.isFinite(base)) return null
  const suffix = match[2]?.toUpperCase()
  const mult =
    suffix === 'K' ? 1e3 : suffix === 'M' ? 1e6 : suffix === 'B' ? 1e9 : suffix === 'T' ? 1e12 : 1
  return base * mult
}

/** Return both exact formatted USD and compact K/M/B preview for SmartMoneyInput. */
export function formatUsdDual(raw: string): {
  numeric: number | null
  exact: string
  compact: string | null
} {
  const numeric = parseCompactUsd(raw)
  if (numeric == null) return { numeric: null, exact: '', compact: null }
  const exact = formatUsdExact(numeric, { alwaysCents: false })
  const compact = Math.abs(numeric) >= 1_000 ? fmtUsdSmart(numeric) : null
  return { numeric, exact, compact }
}
