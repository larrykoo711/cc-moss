import type { DaemonNetworkPhase, DaemonNetworkStatus } from './types'

export type { DaemonNetworkPhase, DaemonNetworkStatus }

export type EffectiveNetworkPhase =
  | 'online'
  | 'offline_hibernating'
  | 'recovering'
  | 'daemon_unreachable'
  | 'settling'

export type NetworkSignalSource = 'online' | 'daemon' | 'browser' | 'daemon_unreachable' | 'settling'

/** Post-recovery cooldown freeze window (5 seconds) preventing duplicate clicks during reconnect flaps. */
export const RECOVERY_SETTLE_WINDOW_MS = 5_000

/** Consecutive network fetch failures before declaring local daemon unreachable. */
export const DAEMON_FAILURE_THRESHOLD = 2

/** Calm recovery probing backoff schedule while offline/frozen (5s -> 7.5s -> 10s). */
export const OFFLINE_PROBE_BACKOFF_MS = [5_000, 7_500, 10_000] as const

/** Fixed Sonner toast dedupe ID so rapid clicks while frozen NEVER spam toasts. */
export const FREEZE_TOAST_ID = 'moss-network-freeze-guard'

export const DEFAULT_DAEMON_NETWORK_STATUS: Readonly<DaemonNetworkStatus> = {
  schema: 1,
  phase: 'online',
  since_ms: 0,
  updated_at_ms: 0,
  reason: null,
  offline_count: 0,
  last_recovery_at_ms: null,
}

export interface NetworkFreezeSnapshot {
  /** Unified phase combining daemon status, browser online state, daemon reachability, and 5s settle cooldown. */
  phase: EffectiveNetworkPhase
  /** Underlying signal currently driving the phase. */
  source: NetworkSignalSource
  /** True whenever mutating actions must be frozen (offline, recovering, unreachable, or 5s settling cooldown). */
  isFrozen: boolean
  /** True when actively offline or local daemon unreachable (triggers calm recovery probing & pauses background polling). */
  isOffline: boolean
  /** True while daemon is actively running recovery choreography. */
  isRecovering: boolean
  /** True during the 5-second post-recovery cooldown window before unfreezing controls. */
  isSettling: boolean
  /** Browser `navigator.onLine` snapshot. */
  browserOnline: boolean
  /** True when consecutive local API network failures reached threshold. */
  daemonUnreachable: boolean
  /** Consecutive network fetch failures. */
  consecutiveFetchFailures: number
  /** Latest normalized daemon network status from `/api/v1/overview`. */
  daemonStatus: DaemonNetworkStatus
  /** Epoch ms when the current outage began (if offline/unreachable), else null. */
  offlineSinceMs: number | null
  /** Epoch ms when the 5s post-recovery cooldown completes (if settling), else null. */
  settlingUntilMs: number | null
  /** Remaining whole seconds in the 5s post-recovery cooldown (`0` when not settling). */
  countdownSecs: number
  /** Optional sanitized reason from daemon. */
  reason: string | null
}

export type FreezeToastNotifier = (title: string, description: string, dedupeId: string) => void

export class NetworkFrozenError extends Error {
  readonly status = 503
  readonly code = 'network_frozen'
  readonly phase: EffectiveNetworkPhase
  readonly countdownSecs: number

  constructor(phase: EffectiveNetworkPhase, message: string, countdownSecs = 0) {
    super(message)
    this.name = 'NetworkFrozenError'
    this.phase = phase
    this.countdownSecs = countdownSecs
  }
}

export function isNetworkFrozenError(err: unknown): err is NetworkFrozenError {
  if (err instanceof NetworkFrozenError) return true
  if (typeof err === 'object' && err !== null) {
    const rec = err as { code?: unknown; name?: unknown }
    return rec.code === 'network_frozen' || rec.name === 'NetworkFrozenError'
  }
  return false
}

export function normalizeDaemonNetworkStatus(
  raw: Partial<DaemonNetworkStatus> | null | undefined,
): DaemonNetworkStatus {
  if (!raw || typeof raw !== 'object') {
    return { ...DEFAULT_DAEMON_NETWORK_STATUS }
  }
  const phase: DaemonNetworkPhase =
    raw.phase === 'offline_hibernating' || raw.phase === 'recovering' ? raw.phase : 'online'
  const sinceMs =
    typeof raw.since_ms === 'number' && Number.isFinite(raw.since_ms) && raw.since_ms >= 0
      ? Math.floor(raw.since_ms)
      : 0
  const updatedAtMs =
    typeof raw.updated_at_ms === 'number' &&
    Number.isFinite(raw.updated_at_ms) &&
    raw.updated_at_ms >= 0
      ? Math.floor(raw.updated_at_ms)
      : 0
  const offlineCount =
    typeof raw.offline_count === 'number' &&
    Number.isFinite(raw.offline_count) &&
    raw.offline_count >= 0
      ? Math.floor(raw.offline_count)
      : 0
  const lastRecoveryAtMs =
    typeof raw.last_recovery_at_ms === 'number' &&
    Number.isFinite(raw.last_recovery_at_ms) &&
    raw.last_recovery_at_ms > 0
      ? Math.floor(raw.last_recovery_at_ms)
      : null
  const reason = typeof raw.reason === 'string' && raw.reason.trim() ? raw.reason.trim() : null

  return {
    schema: typeof raw.schema === 'number' && Number.isFinite(raw.schema) ? raw.schema : 1,
    phase,
    since_ms: sinceMs,
    updated_at_ms: updatedAtMs,
    reason,
    offline_count: offlineCount,
    last_recovery_at_ms: lastRecoveryAtMs,
  }
}

export function computeOfflineProbeDelayMs(attempt: number): number {
  const safeIdx = Math.max(0, Math.min(Math.floor(attempt), OFFLINE_PROBE_BACKOFF_MS.length - 1))
  return OFFLINE_PROBE_BACKOFF_MS[safeIdx] ?? 10_000
}

export function formatOfflineDuration(offlineSinceMs: number | null, nowMs: number): string {
  if (offlineSinceMs === null || !Number.isFinite(offlineSinceMs) || offlineSinceMs <= 0) {
    return ''
  }
  const elapsedSec = Math.max(0, Math.floor((nowMs - offlineSinceMs) / 1000))
  if (elapsedSec < 60) {
    return `${elapsedSec} 秒`
  }
  const mins = Math.floor(elapsedSec / 60)
  const secs = elapsedSec % 60
  if (mins < 60) {
    return secs > 0 ? `${mins} 分 ${secs} 秒` : `${mins} 分钟`
  }
  const hours = Math.floor(mins / 60)
  const remMins = mins % 60
  return remMins > 0 ? `${hours} 小时 ${remMins} 分` : `${hours} 小时`
}

export function getFreezeTooltip(snapshot: Pick<NetworkFreezeSnapshot, 'phase' | 'countdownSecs'>): string {
  switch (snapshot.phase) {
    case 'offline_hibernating':
      return '网络离线休眠中 · 写操作已冻结以防重复触发'
    case 'daemon_unreachable':
      return '本地守护进程暂不可达 · 写操作已冻结以防重复触发'
    case 'recovering':
      return '网络正在自动恢复与重连 · 操作暂时冻结'
    case 'settling':
      return `网络刚恢复 · 冷却保护中（${Math.max(1, snapshot.countdownSecs)}s）`
    default:
      return ''
  }
}

export function getFreezeToastContent(
  snapshot: Pick<NetworkFreezeSnapshot, 'phase' | 'countdownSecs'>,
  actionLabel?: string,
): { title: string; description: string } {
  const prefix = actionLabel ? `「${actionLabel}」` : '当前写操作'
  switch (snapshot.phase) {
    case 'offline_hibernating':
      return {
        title: '网络离线，写操作已冻结',
        description: `${prefix}已暂停提交以防重复触发，恢复联网后将自动解冻（只读浏览仍可用）。`,
      }
    case 'daemon_unreachable':
      return {
        title: '本地服务暂不可达，写操作已冻结',
        description: `${prefix}已暂停提交，正在等待本地守护进程恢复连接。`,
      }
    case 'recovering':
      return {
        title: '网络正在恢复，操作暂时冻结',
        description: `正在执行自动恢复与重连，请稍候再执行${prefix}。`,
      }
    case 'settling': {
      const secs = Math.max(1, snapshot.countdownSecs)
      return {
        title: `网络刚恢复，冷却保护中（${secs}s）`,
        description: `防抖保护窗口结束后将自动恢复操作，避免重连抖动导致重复提交。`,
      }
    }
    default:
      return {
        title: '网络已就绪',
        description: '',
      }
  }
}

export interface NetworkStateControllerOptions {
  now?: () => number
  initialBrowserOnline?: boolean
  failureThreshold?: number
  settleWindowMs?: number
}

export type NetworkStateListener = (snapshot: NetworkFreezeSnapshot) => void

export class NetworkStateController {
  private readonly nowFn: () => number
  private readonly failureThreshold: number
  private readonly settleWindowMs: number

  private daemonStatus: DaemonNetworkStatus = { ...DEFAULT_DAEMON_NETWORK_STATUS }
  private browserOnline: boolean
  private browserOfflineSinceMs: number | null = null
  private consecutiveFetchFailures = 0
  private daemonUnreachable = false
  private daemonUnreachableSinceMs: number | null = null
  private prevRawUnhealthy = false
  private settlingUntilMs: number | null = null
  private lastAppliedDaemonRecoveryMs: number | null = null

  private snapshot: NetworkFreezeSnapshot
  private notifier: FreezeToastNotifier | null = null
  private readonly listeners = new Set<NetworkStateListener>()

  constructor(options: NetworkStateControllerOptions = {}) {
    this.nowFn = options.now ?? (() => Date.now())
    this.failureThreshold = Math.max(1, options.failureThreshold ?? DAEMON_FAILURE_THRESHOLD)
    this.settleWindowMs = Math.max(0, options.settleWindowMs ?? RECOVERY_SETTLE_WINDOW_MS)
    this.browserOnline =
      options.initialBrowserOnline ??
      (typeof navigator === 'undefined' ? true : navigator.onLine !== false)
    if (!this.browserOnline) {
      this.browserOfflineSinceMs = this.nowFn()
      this.prevRawUnhealthy = true
    }
    this.snapshot = this.computeSnapshot(this.nowFn())
  }

  getSnapshot(): NetworkFreezeSnapshot {
    return this.snapshot
  }

  subscribe(listener: NetworkStateListener): () => void {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  registerNotifier(notifier: FreezeToastNotifier | null): void {
    this.notifier = notifier
  }

  setBrowserOnline(online: boolean, atMs?: number): NetworkFreezeSnapshot {
    const now = atMs ?? this.nowFn()
    if (this.browserOnline === online) {
      return this.tick(now)
    }
    this.browserOnline = online
    if (!online) {
      this.browserOfflineSinceMs = now
    } else {
      this.browserOfflineSinceMs = null
    }
    return this.reconcile(now)
  }

  updateDaemonStatus(
    raw: Partial<DaemonNetworkStatus> | null | undefined,
    atMs?: number,
  ): NetworkFreezeSnapshot {
    const now = atMs ?? this.nowFn()
    const normalized = normalizeDaemonNetworkStatus(raw)
    this.daemonStatus = normalized

    // If daemon reports recent recovery within the 5s settle window (even after a tab reload),
    // honor the remaining cooldown window.
    if (
      normalized.phase === 'online' &&
      normalized.last_recovery_at_ms !== null &&
      normalized.last_recovery_at_ms !== this.lastAppliedDaemonRecoveryMs
    ) {
      const recoveryAt = normalized.last_recovery_at_ms
      const elapsed = now - recoveryAt
      if (elapsed >= -5_000 && elapsed < this.settleWindowMs) {
        this.lastAppliedDaemonRecoveryMs = recoveryAt
        const targetEnd = Math.min(now + this.settleWindowMs, recoveryAt + this.settleWindowMs)
        if (targetEnd > now) {
          this.settlingUntilMs = Math.max(this.settlingUntilMs ?? 0, targetEnd)
        }
      }
    }

    return this.reconcile(now)
  }

  recordFetchSuccess(atMs?: number): NetworkFreezeSnapshot {
    const now = atMs ?? this.nowFn()
    const changed = this.consecutiveFetchFailures > 0 || this.daemonUnreachable
    this.consecutiveFetchFailures = 0
    this.daemonUnreachable = false
    this.daemonUnreachableSinceMs = null
    if (!changed) {
      return this.tick(now)
    }
    return this.reconcile(now)
  }

  recordFetchNetworkError(atMs?: number): NetworkFreezeSnapshot {
    const now = atMs ?? this.nowFn()
    this.consecutiveFetchFailures += 1
    if (this.consecutiveFetchFailures >= this.failureThreshold && !this.daemonUnreachable) {
      this.daemonUnreachable = true
      this.daemonUnreachableSinceMs = now
    }
    return this.reconcile(now)
  }

  /**
   * Advance clock-driven transitions (specifically settling countdown -> unfrozen).
   * Safe to call every second while frozen.
   */
  tick(atMs?: number): NetworkFreezeSnapshot {
    const now = atMs ?? this.nowFn()
    return this.reconcile(now)
  }

  /**
   * Check whether a mutating API call is allowed right now.
   * When frozen, emits a single deduplicated calm toast (via registered notifier)
   * and returns `{ allowed: false, error }`.
   */
  guardMutation(
    actionLabel?: string,
    atMs?: number,
  ): { allowed: true } | { allowed: false; error: NetworkFrozenError } {
    const snap = this.tick(atMs)
    if (!snap.isFrozen) {
      return { allowed: true }
    }
    const toastCopy = getFreezeToastContent(snap, actionLabel)
    this.notifier?.(toastCopy.title, toastCopy.description, FREEZE_TOAST_ID)
    const error = new NetworkFrozenError(
      snap.phase,
      toastCopy.description || toastCopy.title,
      snap.countdownSecs,
    )
    return { allowed: false, error }
  }

  assertMutationAllowed(actionLabel?: string, atMs?: number): void {
    const verdict = this.guardMutation(actionLabel, atMs)
    if (!verdict.allowed) {
      throw verdict.error
    }
  }

  resetForTests(options?: { browserOnline?: boolean; atMs?: number }): void {
    const now = options?.atMs ?? this.nowFn()
    this.daemonStatus = { ...DEFAULT_DAEMON_NETWORK_STATUS }
    this.browserOnline = options?.browserOnline ?? true
    this.browserOfflineSinceMs = this.browserOnline ? null : now
    this.consecutiveFetchFailures = 0
    this.daemonUnreachable = false
    this.daemonUnreachableSinceMs = null
    this.prevRawUnhealthy = !this.browserOnline
    this.settlingUntilMs = null
    this.lastAppliedDaemonRecoveryMs = null
    this.snapshot = this.computeSnapshot(now)
  }

  private reconcile(now: number): NetworkFreezeSnapshot {
    const rawUnhealthy =
      !this.browserOnline ||
      this.daemonUnreachable ||
      this.daemonStatus.phase === 'offline_hibernating' ||
      this.daemonStatus.phase === 'recovering'

    if (rawUnhealthy) {
      // Any drop back to offline/recovering cancels any stale settle timer and marks unhealthy
      this.settlingUntilMs = null
      this.prevRawUnhealthy = true
    } else if (this.prevRawUnhealthy) {
      // Transitioned from unhealthy -> online: start 5s cooldown freeze window
      this.prevRawUnhealthy = false
      if (this.settleWindowMs > 0) {
        this.settlingUntilMs = Math.max(this.settlingUntilMs ?? 0, now + this.settleWindowMs)
      }
    }

    if (this.settlingUntilMs !== null && now >= this.settlingUntilMs) {
      this.settlingUntilMs = null
    }

    const next = this.computeSnapshot(now)
    if (!snapshotsEqual(this.snapshot, next)) {
      this.snapshot = next
      for (const listener of this.listeners) {
        try {
          listener(next)
        } catch {
          // Isolate subscriber errors
        }
      }
    }
    return this.snapshot
  }

  private computeSnapshot(now: number): NetworkFreezeSnapshot {
    let phase: EffectiveNetworkPhase = 'online'
    let source: NetworkSignalSource = 'online'
    let offlineSinceMs: number | null = null

    if (!this.browserOnline) {
      phase = 'offline_hibernating'
      source = 'browser'
      offlineSinceMs = this.pickOfflineSinceMs()
    } else if (this.daemonUnreachable) {
      phase = 'daemon_unreachable'
      source = 'daemon_unreachable'
      offlineSinceMs = this.daemonUnreachableSinceMs
    } else if (this.daemonStatus.phase === 'offline_hibernating') {
      phase = 'offline_hibernating'
      source = 'daemon'
      offlineSinceMs = this.pickOfflineSinceMs()
    } else if (this.daemonStatus.phase === 'recovering') {
      phase = 'recovering'
      source = 'daemon'
      offlineSinceMs = this.daemonStatus.since_ms > 0 ? this.daemonStatus.since_ms : null
    } else if (this.settlingUntilMs !== null && now < this.settlingUntilMs) {
      phase = 'settling'
      source = 'settling'
    }

    const isSettling = phase === 'settling'
    const settlingRemainingMs =
      isSettling && this.settlingUntilMs !== null ? Math.max(0, this.settlingUntilMs - now) : 0
    const countdownSecs = isSettling ? Math.max(1, Math.ceil(settlingRemainingMs / 1000)) : 0

    return {
      phase,
      source,
      isFrozen: phase !== 'online',
      isOffline: phase === 'offline_hibernating' || phase === 'daemon_unreachable',
      isRecovering: phase === 'recovering',
      isSettling,
      browserOnline: this.browserOnline,
      daemonUnreachable: this.daemonUnreachable,
      consecutiveFetchFailures: this.consecutiveFetchFailures,
      daemonStatus: this.daemonStatus,
      offlineSinceMs,
      settlingUntilMs: isSettling ? this.settlingUntilMs : null,
      countdownSecs,
      reason: this.daemonStatus.reason,
    }
  }

  private pickOfflineSinceMs(): number | null {
    const daemonSince =
      this.daemonStatus.phase === 'offline_hibernating' && this.daemonStatus.since_ms > 0
        ? this.daemonStatus.since_ms
        : null
    const browserSince = this.browserOfflineSinceMs
    if (daemonSince !== null && browserSince !== null) {
      return Math.min(daemonSince, browserSince)
    }
    return daemonSince ?? browserSince
  }
}

function snapshotsEqual(a: NetworkFreezeSnapshot, b: NetworkFreezeSnapshot): boolean {
  return (
    a.phase === b.phase &&
    a.source === b.source &&
    a.isFrozen === b.isFrozen &&
    a.isOffline === b.isOffline &&
    a.isRecovering === b.isRecovering &&
    a.isSettling === b.isSettling &&
    a.browserOnline === b.browserOnline &&
    a.daemonUnreachable === b.daemonUnreachable &&
    a.consecutiveFetchFailures === b.consecutiveFetchFailures &&
    a.offlineSinceMs === b.offlineSinceMs &&
    a.settlingUntilMs === b.settlingUntilMs &&
    a.countdownSecs === b.countdownSecs &&
    a.reason === b.reason &&
    a.daemonStatus.phase === b.daemonStatus.phase &&
    a.daemonStatus.since_ms === b.daemonStatus.since_ms &&
    a.daemonStatus.updated_at_ms === b.daemonStatus.updated_at_ms &&
    a.daemonStatus.offline_count === b.daemonStatus.offline_count &&
    a.daemonStatus.last_recovery_at_ms === b.daemonStatus.last_recovery_at_ms
  )
}

/** Shared singleton network state store wired into `api.ts` and `NetworkProvider`. */
export const networkState = new NetworkStateController()
