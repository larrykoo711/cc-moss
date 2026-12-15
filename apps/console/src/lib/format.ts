export interface FormatBytesOptions {
  kbDecimals?: number
  mbDecimals?: number
  emptyFallback?: string
}

/**
 * Format a byte size into a concise human-readable unit string (B / KB / MB / GB).
 */
export function formatBytes(
  bytes: number | null | undefined,
  options: FormatBytesOptions = {},
): string {
  const { kbDecimals = 0, mbDecimals = 1, emptyFallback = '0 B' } = options
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes)) {
    return emptyFallback
  }
  if (bytes <= 0) return '0 B'
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`
  }
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(mbDecimals)} MB`
  }
  if (bytes >= 1024) {
    const kb = bytes / 1024
    return kbDecimals > 0 ? `${kb.toFixed(kbDecimals)} KB` : `${Math.round(kb)} KB`
  }
  return `${Math.round(bytes)} B`
}

function parseTimestampMs(input: string | number | Date | null | undefined): number | null {
  if (input === null || input === undefined) return null
  if (input instanceof Date) {
    const ms = input.getTime()
    return Number.isNaN(ms) ? null : ms
  }
  if (typeof input === 'number') {
    return Number.isFinite(input) ? input : null
  }
  const trimmed = input.trim()
  if (!trimmed) return null
  const ms = Date.parse(trimmed)
  return Number.isNaN(ms) ? null : ms
}

/**
 * Format a timestamp as compact `MM-DD HH:mm` in local time.
 */
export function formatShortTimestamp(
  input: string | number | Date | null | undefined,
  fallback = '—',
): string {
  if (typeof input === 'string') {
    const trimmed = input.trim()
    if (!trimmed) return fallback
    // Fast-path plain local timestamps without timezone markers (e.g. "2026-12-10 14:22:05").
    const plainMatch = trimmed.match(/^\d{4}-(\d{2}-\d{2})[ T](\d{2}:\d{2})(?::\d{2})?$/)
    if (plainMatch) {
      return `${plainMatch[1]} ${plainMatch[2]}`
    }
  }
  const ms = parseTimestampMs(input)
  if (ms === null) {
    return typeof input === 'string' && input.trim() ? input.trim() : fallback
  }
  const d = new Date(ms)
  const mm = String(d.getMonth() + 1).padStart(2, '0')
  const dd = String(d.getDate()).padStart(2, '0')
  const hh = String(d.getHours()).padStart(2, '0')
  const min = String(d.getMinutes()).padStart(2, '0')
  return `${mm}-${dd} ${hh}:${min}`
}

export interface FormatRelativeTimeOptions {
  nowMs?: number
  style?: 'long' | 'compact'
  emptyFallback?: string
  invalidFallback?: string
  fallbackAfterDays?: number
  fallbackFormat?: 'timestamp' | 'month-day'
}

/**
 * Format a past timestamp as a concise relative age (just now, minutes, hours, or days ago).
 */
export function formatRelativeTime(
  input: string | number | Date | null | undefined,
  options: FormatRelativeTimeOptions = {},
): string {
  const {
    nowMs = Date.now(),
    style = 'long',
    emptyFallback = '—',
    invalidFallback,
    fallbackAfterDays,
    fallbackFormat = 'timestamp',
  } = options

  if (input === null || input === undefined) return emptyFallback
  if (typeof input === 'string' && !input.trim()) return emptyFallback

  const ms = parseTimestampMs(input)
  if (ms === null) {
    if (invalidFallback !== undefined) return invalidFallback
    return typeof input === 'string' ? input.trim() : emptyFallback
  }

  const diffSec = Math.max(0, Math.floor((nowMs - ms) / 1000))
  if (diffSec < 60) return '刚刚'

  const diffMin = Math.floor(diffSec / 60)
  if (diffMin < 60) {
    return style === 'compact' ? `${diffMin}m` : `${diffMin} 分钟前`
  }

  const diffHr = Math.floor(diffMin / 60)
  if (diffHr < 24) {
    return style === 'compact' ? `${diffHr}h` : `${diffHr} 小时前`
  }

  const diffDay = Math.floor(diffHr / 24)
  if (fallbackAfterDays !== undefined && diffDay >= fallbackAfterDays) {
    if (fallbackFormat === 'month-day') {
      const d = new Date(ms)
      return `${d.getMonth() + 1}-${d.getDate()}`
    }
    return formatShortTimestamp(ms, emptyFallback)
  }

  return style === 'compact' ? `${diffDay}d` : `${diffDay} 天前`
}

export interface FormatClockTimeOptions {
  seconds?: boolean
  emptyFallback?: string
}

/**
 * Format a timestamp or Date as 24-hour local clock time (`HH:mm` or `HH:mm:ss`).
 */
export function formatClockTime(
  input: string | number | Date | null | undefined,
  options: FormatClockTimeOptions = {},
): string {
  const { seconds = true, emptyFallback = '—' } = options
  if (input === null || input === undefined) return emptyFallback
  const ms = parseTimestampMs(input)
  if (ms === null) {
    if (typeof input === 'string' && input.trim()) {
      return input.replace('T', ' ').slice(11, seconds ? 19 : 16) || input
    }
    return emptyFallback
  }
  const d = new Date(ms)
  const hh = String(d.getHours()).padStart(2, '0')
  const mm = String(d.getMinutes()).padStart(2, '0')
  if (!seconds) return `${hh}:${mm}`
  const ss = String(d.getSeconds()).padStart(2, '0')
  return `${hh}:${mm}:${ss}`
}

export interface FormatCompactDurationOptions {
  emptyFallback?: string
  zeroLabel?: string
  showDays?: boolean
}

/**
 * Format a duration in seconds into a compact readable string (`45s`, `12m`, `3h 20m`, `2d 4h`).
 */
export function formatCompactDuration(
  secs: number | null | undefined,
  options: FormatCompactDurationOptions = {},
): string {
  const { emptyFallback = '—', zeroLabel, showDays = false } = options
  if (secs === null || secs === undefined || !Number.isFinite(secs)) return emptyFallback
  if (secs <= 0 && zeroLabel !== undefined) return zeroLabel
  const safe = Math.max(0, Math.floor(secs))
  if (showDays) {
    const days = Math.floor(safe / 86_400)
    const hours = Math.floor((safe % 86_400) / 3600)
    const mins = Math.floor((safe % 3600) / 60)
    if (days > 0) return `${days}d ${hours}h`
    if (hours > 0) return `${hours}h ${mins}m`
    return `${Math.max(1, mins)}m`
  }
  if (safe < 60) return `${safe}s`
  const min = Math.floor(safe / 60)
  if (min < 60) return `${min}m`
  const hr = Math.floor(min / 60)
  return `${hr}h ${min % 60}m`
}

/**
 * Format an LLM token count into compact k/M units (`108k`, `1.0M`, `850`).
 */
export function formatTokenCount(tokens: number): string {
  if (!Number.isFinite(tokens) || tokens <= 0) return '0'
  if (tokens >= 1_000_000) {
    const m = tokens / 1_000_000
    return m >= 10 ? `${Math.round(m)}M` : `${m.toFixed(1)}M`
  }
  if (tokens >= 1_000) {
    const k = tokens / 1_000
    return k >= 10 ? `${Math.round(k)}k` : `${k.toFixed(1)}k`
  }
  return String(Math.round(tokens))
}
