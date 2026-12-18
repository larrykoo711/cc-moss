import { useEffect, useRef, useSyncExternalStore } from 'react'
import { isDemoMode } from './api'
import {
  clearAuthExpired,
  CONSOLE_AUTH_EXPIRED_MESSAGE,
  CONSOLE_AUTH_EXPIRED_TITLE,
  hasAuthErrorUiSubscribers,
  markAuthExpired,
} from './authState'
import { notify } from './notify'
import { reportClientEvent } from './telemetry'
import type {
  MossEventKind,
  MossPulseEvent,
  MossSseEventType,
  MossSseStatus,
} from './types'

export type { MossEventKind, MossPulseEvent, MossSseEventType, MossSseStatus }

export const SSE_ENDPOINT = '/api/v1/events'
export const SSE_BACKOFF_DELAYS_MS = [1000, 2000, 5000, 15000] as const

export type MossEventListener = (event: MossPulseEvent) => void
export type MossStatusListener = (status: MossSseStatus) => void

export function parseMossPulsePayload(
  raw: string,
  eventType: MossSseEventType,
): MossPulseEvent | null {
  const trimmed = raw.trim()
  if (!trimmed) return null

  let parsed: unknown
  try {
    parsed = JSON.parse(trimmed)
  } catch {
    return null
  }

  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    return null
  }

  const record = parsed as Record<string, unknown>
  const event: MossPulseEvent = { eventType }

  if (typeof record.kind === 'string' && record.kind.trim().length > 0) {
    event.kind = record.kind.trim()
  }

  if (
    typeof record.slack_pending_total === 'number' &&
    Number.isFinite(record.slack_pending_total)
  ) {
    event.slack_pending_total = Math.max(0, Math.floor(record.slack_pending_total))
  }

  if (typeof record.step_up_pending === 'number' && Number.isFinite(record.step_up_pending)) {
    event.step_up_pending = Math.max(0, Math.floor(record.step_up_pending))
  }

  if (record.earliest_step_up_sec === null) {
    event.earliest_step_up_sec = null
  } else if (
    typeof record.earliest_step_up_sec === 'number' &&
    Number.isFinite(record.earliest_step_up_sec)
  ) {
    event.earliest_step_up_sec = Math.max(0, Math.floor(record.earliest_step_up_sec))
  }

  if (typeof record.ts === 'string' || typeof record.ts === 'number') {
    event.ts = record.ts
  }

  return event
}

function isBrowserOffline(): boolean {
  return typeof navigator !== 'undefined' && navigator.onLine === false
}

class MossSseClient {
  private source: EventSource | null = null
  private reconnectTimer: number | null = null
  private attempt = 0
  private holders = 0
  private status: MossSseStatus = isDemoMode() ? 'demo' : 'offline'
  private lastEvent: MossPulseEvent | null = null
  private lastOpenAtMs = 0
  private hasConnected = false
  private connectedAtMs = 0
  private sessionExpired = false
  private authExpiredNotified = false
  private pageUnloading = false
  private authProbeGeneration = 0
  private authProbeAbort: AbortController | null = null

  private readonly eventListeners = new Set<MossEventListener>()
  private readonly statusListeners = new Set<MossStatusListener>()

  private boundPulseHandler: ((ev: Event) => void) | null = null
  private boundStateHandler: ((ev: Event) => void) | null = null
  private boundOnlineHandler: (() => void) | null = null
  private boundOfflineHandler: (() => void) | null = null
  private boundPageHideHandler: (() => void) | null = null
  private boundBeforeUnloadHandler: (() => void) | null = null
  private boundPageShowHandler: ((ev: PageTransitionEvent) => void) | null = null

  getStatus(): MossSseStatus {
    return this.status
  }

  getLastEvent(): MossPulseEvent | null {
    return this.lastEvent
  }

  subscribeEvents(listener: MossEventListener): () => void {
    this.eventListeners.add(listener)
    return () => {
      this.eventListeners.delete(listener)
    }
  }

  subscribeStatus(listener: MossStatusListener): () => void {
    this.statusListeners.add(listener)
    return () => {
      this.statusListeners.delete(listener)
    }
  }

  acquire(): () => void {
    this.holders += 1
    if (this.holders === 1) {
      this.start()
    }

    let released = false
    return () => {
      if (released) return
      released = true
      this.holders = Math.max(0, this.holders - 1)
      if (this.holders === 0) {
        this.stop()
      }
    }
  }

  reconnect(): void {
    if (this.holders <= 0) return
    if (isDemoMode()) {
      this.setStatus('demo')
      return
    }
    if (
      typeof EventSource !== 'undefined' &&
      this.source &&
      this.source.readyState === EventSource.CONNECTING &&
      Date.now() - this.lastOpenAtMs < 100
    ) {
      return
    }
    this.cancelAuthProbe()
    this.pageUnloading = false
    this.sessionExpired = false
    this.authExpiredNotified = false
    this.clearReconnectTimer()
    this.closeSource()
    this.attempt = 0
    this.openSource()
  }

  private setStatus(next: MossSseStatus): void {
    if (this.status === next) return
    this.status = next
    for (const listener of this.statusListeners) {
      try {
        listener(next)
      } catch {
        // Isolate subscriber errors
      }
    }
  }

  private emitEvent(event: MossPulseEvent): void {
    this.lastEvent = event
    for (const listener of this.eventListeners) {
      try {
        listener(event)
      } catch {
        // Isolate subscriber errors
      }
    }
  }

  private start(): void {
    if (isDemoMode()) {
      this.setStatus('demo')
      return
    }
    if (typeof window === 'undefined' || typeof EventSource === 'undefined') {
      this.setStatus('offline')
      return
    }

    this.pageUnloading = false
    this.attachNetworkListeners()
    this.attempt = 0
    this.openSource()
  }

  private stop(): void {
    this.cancelAuthProbe()
    this.clearReconnectTimer()
    this.closeSource()
    this.detachNetworkListeners()
    this.attempt = 0
    this.hasConnected = false
    this.connectedAtMs = 0
    this.pageUnloading = false
    this.sessionExpired = false
    this.authExpiredNotified = false
    if (!isDemoMode()) {
      this.setStatus('offline')
    }
  }

  private cancelAuthProbe(): void {
    this.authProbeGeneration += 1
    this.authProbeAbort?.abort()
    this.authProbeAbort = null
  }

  private attachNetworkListeners(): void {
    if (typeof window === 'undefined') return
    if (!this.boundOnlineHandler) {
      this.boundOnlineHandler = () => {
        if (this.holders <= 0 || isDemoMode() || this.sessionExpired || this.pageUnloading) return
        this.cancelAuthProbe()
        this.clearReconnectTimer()
        this.closeSource()
        this.attempt = 0
        this.openSource()
      }
      window.addEventListener('online', this.boundOnlineHandler)
    }
    if (!this.boundOfflineHandler) {
      this.boundOfflineHandler = () => {
        if (this.holders <= 0 || isDemoMode()) return
        this.cancelAuthProbe()
        this.clearReconnectTimer()
        this.closeSource()
        this.setStatus('offline')
      }
      window.addEventListener('offline', this.boundOfflineHandler)
    }
    if (!this.boundPageHideHandler) {
      this.boundPageHideHandler = () => {
        this.pageUnloading = true
        this.cancelAuthProbe()
        this.clearReconnectTimer()
        this.closeSource()
      }
      window.addEventListener('pagehide', this.boundPageHideHandler)
    }
    if (!this.boundBeforeUnloadHandler) {
      this.boundBeforeUnloadHandler = () => {
        this.pageUnloading = true
        this.cancelAuthProbe()
        this.clearReconnectTimer()
        this.closeSource()
      }
      window.addEventListener('beforeunload', this.boundBeforeUnloadHandler)
    }
    if (!this.boundPageShowHandler) {
      this.boundPageShowHandler = (ev: PageTransitionEvent) => {
        if (!this.pageUnloading && !ev.persisted) return
        this.pageUnloading = false
        if (this.holders <= 0 || isDemoMode() || this.sessionExpired || this.source) return
        this.attempt = 0
        this.openSource()
      }
      window.addEventListener('pageshow', this.boundPageShowHandler)
    }
  }

  private detachNetworkListeners(): void {
    if (typeof window === 'undefined') return
    if (this.boundOnlineHandler) {
      window.removeEventListener('online', this.boundOnlineHandler)
      this.boundOnlineHandler = null
    }
    if (this.boundOfflineHandler) {
      window.removeEventListener('offline', this.boundOfflineHandler)
      this.boundOfflineHandler = null
    }
    if (this.boundPageHideHandler) {
      window.removeEventListener('pagehide', this.boundPageHideHandler)
      this.boundPageHideHandler = null
    }
    if (this.boundBeforeUnloadHandler) {
      window.removeEventListener('beforeunload', this.boundBeforeUnloadHandler)
      this.boundBeforeUnloadHandler = null
    }
    if (this.boundPageShowHandler) {
      window.removeEventListener('pageshow', this.boundPageShowHandler)
      this.boundPageShowHandler = null
    }
  }

  private clearReconnectTimer(): void {
    if (this.reconnectTimer !== null && typeof window !== 'undefined') {
      window.clearTimeout(this.reconnectTimer)
      this.reconnectTimer = null
    }
  }

  private closeSource(): void {
    const es = this.source
    if (!es) return
    if (this.boundPulseHandler) {
      es.removeEventListener('pulse', this.boundPulseHandler)
      this.boundPulseHandler = null
    }
    if (this.boundStateHandler) {
      es.removeEventListener('state', this.boundStateHandler)
      this.boundStateHandler = null
    }
    es.onopen = null
    es.onmessage = null
    es.onerror = null
    es.close()
    this.source = null
  }

  private handleIncoming(raw: string, eventType: MossSseEventType): void {
    this.attempt = 0
    this.hasConnected = true
    if (this.connectedAtMs === 0) {
      this.connectedAtMs = Date.now()
    }
    this.clearReconnectTimer()
    this.setStatus('connected')

    const parsed = parseMossPulsePayload(raw, eventType)
    if (parsed) {
      this.emitEvent(parsed)
    }
  }

  private openSource(): void {
    if (this.holders <= 0 || isDemoMode() || this.sessionExpired || this.pageUnloading) return
    if (typeof window === 'undefined' || typeof EventSource === 'undefined') {
      this.setStatus('offline')
      return
    }
    if (isBrowserOffline()) {
      this.setStatus('offline')
      return
    }
    if (this.source && this.source.readyState !== EventSource.CLOSED) {
      return
    }

    this.closeSource()
    this.setStatus('reconnecting')
    this.lastOpenAtMs = Date.now()

    let es: EventSource
    try {
      es = new EventSource(SSE_ENDPOINT)
    } catch {
      this.scheduleReconnect()
      return
    }

    this.source = es

    es.onopen = () => {
      if (this.source !== es) return
      this.attempt = 0
      this.hasConnected = true
      this.connectedAtMs = Date.now()
      this.sessionExpired = false
      this.authExpiredNotified = false
      clearAuthExpired()
      this.clearReconnectTimer()
      this.setStatus('connected')
    }

    const onPulse = (ev: Event) => {
      if (this.source !== es) return
      const msg = ev as MessageEvent<string>
      if (typeof msg.data === 'string') {
        this.handleIncoming(msg.data, 'pulse')
      }
    }

    const onState = (ev: Event) => {
      if (this.source !== es) return
      const msg = ev as MessageEvent<string>
      if (typeof msg.data === 'string') {
        this.handleIncoming(msg.data, 'state')
      }
    }

    this.boundPulseHandler = onPulse
    this.boundStateHandler = onState
    es.addEventListener('pulse', onPulse)
    es.addEventListener('state', onState)

    es.onmessage = (ev: MessageEvent<string>) => {
      if (this.source !== es) return
      if (typeof ev.data === 'string') {
        this.handleIncoming(ev.data, 'message')
      }
    }

    es.onerror = () => {
      if (this.source !== es) return
      if (this.pageUnloading) {
        this.closeSource()
        return
      }
      const wasConnected = this.status === 'connected'
      this.closeSource()
      void this.probeSessionOrReconnect(wasConnected)
    }
  }

  private async probeSessionOrReconnect(wasConnected = false): Promise<void> {
    if (this.holders <= 0 || isDemoMode() || this.pageUnloading) return
    if (isBrowserOffline()) {
      this.setStatus('offline')
      return
    }

    const probeGen = ++this.authProbeGeneration
    this.authProbeAbort?.abort()
    const controller = new AbortController()
    this.authProbeAbort = controller

    try {
      const res = await fetch('/api/v1/auth/session', {
        method: 'GET',
        credentials: 'same-origin',
        headers: { Accept: 'application/json' },
        signal: controller.signal,
      })
      if (
        controller.signal.aborted ||
        probeGen !== this.authProbeGeneration ||
        this.holders <= 0 ||
        this.pageUnloading ||
        isDemoMode()
      ) {
        return
      }
      if (res.status === 401) {
        this.clearReconnectTimer()
        this.sessionExpired = true
        this.setStatus('offline')
        markAuthExpired()
        // When App root renders the inline auth-expired ErrorState, skip popping a
        // duplicate error toast over the header.
        if (!this.authExpiredNotified && !hasAuthErrorUiSubscribers()) {
          this.authExpiredNotified = true
          notify.error(CONSOLE_AUTH_EXPIRED_TITLE, {
            id: 'moss-sse-auth-expired',
            description: CONSOLE_AUTH_EXPIRED_MESSAGE,
            duration: 8000,
          })
        }
        return
      }
    } catch {
      if (
        controller.signal.aborted ||
        probeGen !== this.authProbeGeneration ||
        this.holders <= 0 ||
        isDemoMode()
      ) {
        return
      }
      // Transient network / daemon restart error — proceed to jittered backoff reconnect
    } finally {
      if (this.authProbeAbort === controller) {
        this.authProbeAbort = null
      }
    }

    this.scheduleReconnect(wasConnected)
  }

  private scheduleReconnect(wasConnected = false): void {
    if (this.holders <= 0 || isDemoMode() || this.sessionExpired || this.pageUnloading) return
    if (typeof window === 'undefined') return

    const delayIdx = Math.min(this.attempt, SSE_BACKOFF_DELAYS_MS.length - 1)
    const baseDelayMs = SSE_BACKOFF_DELAYS_MS[delayIdx]!
    // Add ±20% random jitter to prevent synchronized reconnect storms
    const jitterFactor = 0.8 + Math.random() * 0.4
    const delayMs = Math.max(250, Math.round(baseDelayMs * jitterFactor))
    const nextAttempt = this.attempt + 1
    this.attempt = nextAttempt

    if (!isBrowserOffline() && (wasConnected || nextAttempt >= 2)) {
      const connectedDurationMs =
        wasConnected && this.connectedAtMs > 0 ? Math.max(0, Date.now() - this.connectedAtMs) : undefined
      this.connectedAtMs = 0
      reportClientEvent({
        level: 'warn',
        event: 'sse_disconnected',
        reason: wasConnected ? 'SSE stream dropped unexpectedly' : 'SSE repeated reconnect backoff',
        ...(connectedDurationMs !== undefined ? { duration_ms: connectedDurationMs } : {}),
        data: {
          attempt: nextAttempt,
          next_delay_ms: delayMs,
          had_connected: this.hasConnected,
        },
      })
    } else if (wasConnected) {
      this.connectedAtMs = 0
    }

    if (isBrowserOffline() || nextAttempt > SSE_BACKOFF_DELAYS_MS.length) {
      this.setStatus('offline')
    } else {
      this.setStatus('reconnecting')
    }

    this.clearReconnectTimer()
    this.reconnectTimer = window.setTimeout(() => {
      this.reconnectTimer = null
      if (this.holders <= 0 || isDemoMode() || this.sessionExpired || this.pageUnloading) return
      this.openSource()
    }, delayMs)
  }
}

const sharedClient = new MossSseClient()

/**
 * Subscribe to typed SSE pulse/state events on the shared pub/sub bus.
 */
export function subscribeMossEvents(listener: MossEventListener): () => void {
  return sharedClient.subscribeEvents(listener)
}

/**
 * Subscribe to live SSE connection status changes.
 */
export function subscribeMossSseStatus(listener: MossStatusListener): () => void {
  return sharedClient.subscribeStatus(listener)
}

/**
 * Snapshot current SSE connection status.
 */
export function getMossSseStatus(): MossSseStatus {
  return sharedClient.getStatus()
}

/**
 * Acquire the single shared SSE stream (cleanly released via returned cleanup).
 */
export function acquireMossEvents(): () => void {
  return sharedClient.acquire()
}

/**
 * Force-reconnect the shared SSE stream with reset backoff (e.g. after web-token rotation).
 */
export function reconnectMossEvents(): void {
  sharedClient.reconnect()
}

/**
 * React hook returning live SSE connection status (`connected | reconnecting | offline | demo`).
 */
export function useMossSseStatus(): MossSseStatus {
  return useSyncExternalStore(
    subscribeMossSseStatus,
    getMossSseStatus,
    () => (isDemoMode() ? 'demo' : 'offline'),
  )
}

/**
 * Mount the single shared SSE stream at App root; tears down cleanly on unmount.
 */
export function useMossEventStream(): {
  status: MossSseStatus
  reconnect: () => void
} {
  const status = useMossSseStatus()

  useEffect(() => {
    return acquireMossEvents()
  }, [])

  return {
    status,
    reconnect: reconnectMossEvents,
  }
}

export interface UseMossEventsOptions {
  /** Optional list of event `kind` values to match (when omitted, all events pass). */
  kinds?: readonly MossEventKind[]
  /** Disable subscription without unmounting. */
  enabled?: boolean
}

/**
 * Snapshot the most recent SSE pulse event without subscribing to React state updates.
 */
export function getLastMossEvent(): MossPulseEvent | null {
  return sharedClient.getLastEvent()
}

/**
 * React hook subscribing to typed SSE pulse events on the shared event bus.
 * Runs purely via subscription ref without storing pulse state so SSE heartbeats
 * never trigger unnecessary re-renders in the caller (e.g. root App).
 */
export function useMossEvents(
  onEvent?: MossEventListener,
  options?: UseMossEventsOptions,
): void {
  const handlerRef = useRef<MossEventListener | undefined>(onEvent)
  handlerRef.current = onEvent

  const kindsKey = options?.kinds?.join('\u0000') ?? ''
  const enabled = options?.enabled ?? true

  useEffect(() => {
    if (!enabled) return
    const allowedKinds = kindsKey ? new Set(kindsKey.split('\u0000')) : null

    return subscribeMossEvents((event) => {
      if (allowedKinds && (!event.kind || !allowedKinds.has(event.kind))) {
        return
      }
      handlerRef.current?.(event)
    })
  }, [enabled, kindsKey])
}
