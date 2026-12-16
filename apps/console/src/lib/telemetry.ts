export interface ClientDebugEvent {
  level: 'error' | 'warn'
  event: string
  reason: string
  route?: string
  duration_ms?: number
  data?: Record<string, unknown>
}

export interface ClientTelemetryConfig {
  getCsrfToken?: () => string | null
  isDisabled?: () => boolean
  getRoute?: () => string | undefined
  fetchImpl?: typeof fetch
  now?: () => number
}

export const CLIENT_EVENT_ENDPOINT = '/api/v1/debug/client-event'
export const TELEMETRY_DEDUPE_WINDOW_MS = 30_000
export const TELEMETRY_RATE_WINDOW_MS = 60_000
export const TELEMETRY_MAX_EVENTS_PER_WINDOW = 15

const MAX_DEDUPE_ENTRIES = 200
const MAX_EVENT_NAME_LEN = 128
const MAX_REASON_LEN = 512
const MAX_ROUTE_LEN = 256
const MAX_DATA_DEPTH = 3
const MAX_DATA_KEYS = 24
const MAX_DATA_STRING_LEN = 512

const SENSITIVE_KEY_RE = /(?:token|secret|password|passwd|authorization|cookie|csrf|api[_-]?key|credential)/i

const BENIGN_ERROR_MESSAGES = new Set([
  'ResizeObserver loop limit exceeded',
  'ResizeObserver loop completed with undelivered notifications.',
])

let config: ClientTelemetryConfig = {}
const dedupeMap = new Map<string, number>()
const sentTimestamps: number[] = []
let installedCleanup: (() => void) | null = null

function clampString(value: string, maxLen: number): string {
  if (value.length <= maxLen) return value
  return `${value.slice(0, Math.max(0, maxLen - 1))}…`
}

function getDefaultRoute(): string | undefined {
  if (typeof window === 'undefined' || !window.location) return undefined
  const hash = window.location.hash
  if (hash && hash !== '#') {
    const cleaned = (hash.replace(/^#/, '').split('?')[0] ?? '').trim() || '/'
    return cleaned.startsWith('/') ? cleaned : `/${cleaned}`
  }
  const pathname = (window.location.pathname ?? '/').split('?')[0] ?? '/'
  return pathname || '/'
}

/**
 * Returns true if the URL or path targets the telemetry ingestion endpoint itself,
 * preventing infinite error-reporting recursion.
 */
export function isTelemetryEndpoint(input: string): boolean {
  if (!input) return false
  const normalized = input.trim()
  if (!normalized) return false
  const idx = normalized.indexOf(CLIENT_EVENT_ENDPOINT)
  if (idx !== -1) {
    const nextChar = normalized[idx + CLIENT_EVENT_ENDPOINT.length]
    if (nextChar === undefined || !/[A-Za-z0-9_-]/.test(nextChar)) {
      return true
    }
  }
  return false
}

/**
 * Defense-in-depth client-side secret redaction before sending any diagnostic payload
 * to the local daemon.
 */
export function redactSensitiveText(input: string): string {
  if (!input) return ''
  let out = input

  // Authorization Bearer tokens
  out = out.replace(/\b(Bearer\s+)[A-Za-z0-9._~+/=-]{6,}/gi, '$1[REDACTED]')

  // OpenAI / Anthropic / Stripe style sk-* secret keys (including sk-ant-*, sk-proj-*)
  out = out.replace(/\bsk-[A-Za-z0-9_-]{8,}\b/g, '[REDACTED]')

  // Slack bot/user/app tokens (xoxb-, xoxp-, xoxa-, xoxr-, xoxs-, xoxo-, xapp-)
  out = out.replace(/\b(?:xox[aboprs]|xapp)-[A-Za-z0-9-]{8,}\b/g, '[REDACTED]')

  // GitHub tokens (ghp_, gho_, ghu_, ghs_, ghr_)
  out = out.replace(/\bgh[pousr]_[A-Za-z0-9]{12,}\b/g, '[REDACTED]')

  // URL basic auth credentials: scheme://user:pass@host
  out = out.replace(/([a-z][a-z0-9+.-]*:\/\/[^/\s:@]+:)([^/\s@]+)(@)/gi, '$1[REDACTED]$3')

  // Sensitive query parameters: ?token=... / &api_key=... / &csrf=...
  out = out.replace(
    /([?&](?:token|access_token|auth|api_key|apikey|key|secret|csrf|password)=)([^&#\s]+)/gi,
    '$1[REDACTED]',
  )

  // Key-value secret assignments in text: api_key=..., token: "..."
  out = out.replace(
    /(\b(?:api[_-]?key|access[_-]?token|auth[_-]?token|csrf[_-]?token|secret|password)["']?\s*[:=]\s*["']?)([^\s"',;}{]+)/gi,
    '$1[REDACTED]',
  )

  return out
}

export function sanitizeErrorReason(err: unknown, fallback = 'unknown_error'): string {
  let raw = ''
  if (err instanceof Error) {
    raw = err.message?.trim() || err.name || ''
  } else if (typeof err === 'string') {
    raw = err.trim()
  } else if (err && typeof err === 'object' && 'message' in err) {
    const maybeMessage = (err as { message?: unknown }).message
    if (typeof maybeMessage === 'string') {
      raw = maybeMessage.trim()
    }
  }
  const singleLine = raw.replace(/\s+/g, ' ').trim()
  const redacted = redactSensitiveText(singleLine)
  return clampString(redacted || fallback, MAX_REASON_LEN)
}

function sanitizeValue(value: unknown, depth: number): unknown {
  if (value === null || value === undefined) return value
  if (typeof value === 'boolean') return value
  if (typeof value === 'number') return Number.isFinite(value) ? value : undefined
  if (typeof value === 'string') {
    return clampString(redactSensitiveText(value), MAX_DATA_STRING_LEN)
  }
  if (depth >= MAX_DATA_DEPTH) return undefined
  if (Array.isArray(value)) {
    return value
      .slice(0, 12)
      .map((item) => sanitizeValue(item, depth + 1))
      .filter((item) => item !== undefined)
  }
  if (typeof value === 'object') {
    const out: Record<string, unknown> = {}
    let count = 0
    for (const [key, entry] of Object.entries(value as Record<string, unknown>)) {
      if (count >= MAX_DATA_KEYS) break
      if (SENSITIVE_KEY_RE.test(key)) {
        out[key] = '[REDACTED]'
        count += 1
        continue
      }
      const clean = sanitizeValue(entry, depth + 1)
      if (clean !== undefined) {
        out[key] = clean
        count += 1
      }
    }
    return out
  }
  return undefined
}

function sanitizeData(data: Record<string, unknown>): Record<string, unknown> | undefined {
  const sanitized = sanitizeValue(data, 0)
  if (!sanitized || typeof sanitized !== 'object' || Array.isArray(sanitized)) {
    return undefined
  }
  const record = sanitized as Record<string, unknown>
  return Object.keys(record).length > 0 ? record : undefined
}

function containsSelfEndpoint(event: ClientDebugEvent): boolean {
  if (isTelemetryEndpoint(event.reason)) return true
  if (event.route && isTelemetryEndpoint(event.route)) return true
  if (event.data) {
    const pathVal = event.data.path
    const urlVal = event.data.url
    if (typeof pathVal === 'string' && isTelemetryEndpoint(pathVal)) return true
    if (typeof urlVal === 'string' && isTelemetryEndpoint(urlVal)) return true
  }
  return false
}

function pruneWindows(nowMs: number): void {
  for (const [key, ts] of dedupeMap.entries()) {
    if (nowMs - ts >= TELEMETRY_DEDUPE_WINDOW_MS) {
      dedupeMap.delete(key)
    }
  }
  while (sentTimestamps.length > 0 && nowMs - sentTimestamps[0]! >= TELEMETRY_RATE_WINDOW_MS) {
    sentTimestamps.shift()
  }
}

function safeCall<T>(fn: (() => T) | undefined): T | undefined {
  if (!fn) return undefined
  try {
    return fn()
  } catch {
    return undefined
  }
}

export function configureClientTelemetry(options: ClientTelemetryConfig): void {
  config = { ...config, ...options }
}

/**
 * Resets internal telemetry windows and configuration (intended for unit tests).
 */
export function resetClientTelemetryForTests(): void {
  if (installedCleanup) {
    installedCleanup()
    installedCleanup = null
  }
  dedupeMap.clear()
  sentTimestamps.length = 0
  config = {}
}

/**
 * Best-effort, fire-and-forget diagnostic reporter to `POST /api/v1/debug/client-event`.
 * Returns `true` if the event passed dedupe/rate-limit gates and was dispatched.
 */
export function reportClientEvent(input: ClientDebugEvent): boolean {
  if (safeCall(config.isDisabled) === true) {
    return false
  }
  if (containsSelfEndpoint(input)) {
    return false
  }

  const eventName = clampString(redactSensitiveText(input.event.trim()), MAX_EVENT_NAME_LEN)
  const reason = clampString(redactSensitiveText(input.reason.trim()), MAX_REASON_LEN)
  if (!eventName || !reason) {
    return false
  }

  const nowMs = safeCall(config.now) ?? Date.now()
  pruneWindows(nowMs)

  const dedupeKey = `${eventName}\u0000${reason}`
  const prevTs = dedupeMap.get(dedupeKey)
  if (prevTs !== undefined && nowMs - prevTs < TELEMETRY_DEDUPE_WINDOW_MS) {
    return false
  }

  if (sentTimestamps.length >= TELEMETRY_MAX_EVENTS_PER_WINDOW) {
    return false
  }

  const fetchFn =
    config.fetchImpl ?? (typeof globalThis.fetch === 'function' ? globalThis.fetch : undefined)
  if (!fetchFn) {
    return false
  }

  if (dedupeMap.size >= MAX_DEDUPE_ENTRIES) {
    const oldestKey = dedupeMap.keys().next().value
    if (oldestKey !== undefined) {
      dedupeMap.delete(oldestKey)
    }
  }
  dedupeMap.set(dedupeKey, nowMs)
  sentTimestamps.push(nowMs)

  const rawRoute =
    input.route !== undefined ? input.route : (safeCall(config.getRoute) ?? getDefaultRoute())
  const cleanRoute = rawRoute
    ? clampString(redactSensitiveText((rawRoute.split('?')[0] ?? '').trim()), MAX_ROUTE_LEN)
    : undefined

  const payload: ClientDebugEvent = {
    level: input.level === 'warn' ? 'warn' : 'error',
    event: eventName,
    reason,
  }
  if (cleanRoute) {
    payload.route = cleanRoute
  }
  if (
    typeof input.duration_ms === 'number' &&
    Number.isFinite(input.duration_ms) &&
    input.duration_ms >= 0
  ) {
    payload.duration_ms = Math.round(input.duration_ms)
  }
  if (input.data) {
    const cleanData = sanitizeData(input.data)
    if (cleanData) {
      payload.data = cleanData
    }
  }

  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
    Accept: 'application/json',
  }
  const csrf = safeCall(config.getCsrfToken)
  if (csrf) {
    headers['X-Moss-CSRF'] = csrf
  }

  try {
    const pending = fetchFn(CLIENT_EVENT_ENDPOINT, {
      method: 'POST',
      credentials: 'same-origin',
      keepalive: true,
      headers,
      body: JSON.stringify(payload),
    })
    Promise.resolve(pending).catch(() => {
      // Best-effort telemetry: swallow transport failures silently.
    })
  } catch {
    // Best-effort telemetry: never throw into caller code.
  }

  return true
}

function isAbortLike(err: unknown): boolean {
  if (!err || typeof err !== 'object') return false
  const name = (err as { name?: unknown }).name
  return name === 'AbortError'
}

function sanitizeFilename(filename: string | undefined): string | undefined {
  if (!filename) return undefined
  const stripped = filename.split('?')[0]?.split('#')[0] ?? ''
  if (!stripped) return undefined
  const redacted = redactSensitiveText(stripped)
  return clampString(redacted, 160)
}

/**
 * Installs global `window.error` and `window.unhandledrejection` passive listeners once.
 * Safe to call repeatedly (idempotent); returns a cleanup callback.
 */
export function installClientTelemetry(options?: ClientTelemetryConfig): () => void {
  if (options) {
    configureClientTelemetry(options)
  }
  if (installedCleanup) {
    return installedCleanup
  }
  if (typeof window === 'undefined' || typeof window.addEventListener !== 'function') {
    return () => {}
  }

  const onWindowError = (ev: ErrorEvent): void => {
    const rawMsg = ev.message?.trim() ?? ''
    if (!rawMsg && !ev.error) return
    if (BENIGN_ERROR_MESSAGES.has(rawMsg)) return
    if (isAbortLike(ev.error)) return

    const filename = sanitizeFilename(ev.filename)
    const data: Record<string, unknown> = {}
    if (filename) data.filename = filename
    if (typeof ev.lineno === 'number' && ev.lineno > 0) data.lineno = ev.lineno
    if (typeof ev.colno === 'number' && ev.colno > 0) data.colno = ev.colno

    reportClientEvent({
      level: 'error',
      event: 'window_error',
      reason: sanitizeErrorReason(ev.error ?? rawMsg, 'window_error'),
      ...(Object.keys(data).length > 0 ? { data } : {}),
    })
  }

  const onUnhandledRejection = (ev: PromiseRejectionEvent): void => {
    if (isAbortLike(ev.reason)) return
    reportClientEvent({
      level: 'error',
      event: 'unhandled_rejection',
      reason: sanitizeErrorReason(ev.reason, 'unhandled_rejection'),
    })
  }

  window.addEventListener('error', onWindowError)
  window.addEventListener('unhandledrejection', onUnhandledRejection)

  const cleanup = (): void => {
    window.removeEventListener('error', onWindowError)
    window.removeEventListener('unhandledrejection', onUnhandledRejection)
    if (installedCleanup === cleanup) {
      installedCleanup = null
    }
  }
  installedCleanup = cleanup
  return cleanup
}
