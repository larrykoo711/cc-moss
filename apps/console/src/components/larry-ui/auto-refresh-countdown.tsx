import { joinClass } from '../../lib/cn'
import {
  RiArrowDownSLine,
  RiCheckLine,
  RiErrorWarningLine,
  RiRefreshLine,
  RiRestartLine,
  RiWifiOffLine,
} from '@remixicon/react'
import { Popover } from 'radix-ui'
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import {
  computeBackoffDelaySec,
  computeRingProgress,
  DEFAULT_REFRESH_INTERVALS,
  deriveRefreshStatus,
  EN_AUTO_REFRESH_LABELS,
  extractRefreshFailure,
  formatClockTime,
  formatCountdown,
  formatIntervalLabel,
  formatRefreshErrorMessage,
  formatRelativeAge,
  loadPersistedRefreshPrefs,
  REFRESH_BACKOFF_MULTIPLIER,
  REFRESH_DEFAULT_S,
  REFRESH_MAX_BACKOFF_S,
  REFRESH_MAX_CONSECUTIVE_ERRORS,
  REFRESH_MAX_COUNT,
  REFRESH_REQUEST_TIMEOUT_MS,
  REFRESH_WARNING_THRESHOLD,
  sanitizeIntervals,
  sanitizeIntervalSec,
  sanitizeMaxCount,
  savePersistedRefreshPrefs,
  shouldCatchUpOnReturn,
  ZH_AUTO_REFRESH_LABELS,
  type AutoRefreshErrorMeta,
  type AutoRefreshLabels,
  type AutoRefreshQuotaDisplay,
  type AutoRefreshSize,
  type AutoRefreshStatus,
  type AutoRefreshVariant,
} from './auto-refresh-model'
import { MossTooltip } from './Tooltip'

export * from './auto-refresh-model'

export type RefreshControlMode = 'auto' | 'manual'
type RefreshFn = () => unknown | Promise<unknown>

/**
 * Minimum visible visual feedback duration (ms) for fast 127.0.0.1 loopback APIs.
 * Never delays data rendering — only ensures the top `NavProgress` beam and spin icon
 * visibly sweep across the header so clicks never feel unresponsive.
 */
const MIN_REFRESH_VISUAL_MS = 420
const DONE_CHECK_FLASH_MS = 900

interface DashboardRefreshContextValue {
  hasHandler: boolean
  mode: RefreshControlMode
  label: string | null
  register: (
    fn: RefreshFn,
    options?: { mode?: RefreshControlMode; label?: string },
  ) => () => void
  trigger: (options?: { timeoutMs?: number; manual?: boolean }) => Promise<unknown>
  refreshing: boolean
  justDone: boolean
  lastRefreshedAtMs: number | null
}

const DashboardRefreshContext = createContext<DashboardRefreshContextValue | null>(null)

function detectDocumentZh(): boolean {
  if (typeof document === 'undefined') return true
  const lang = document.documentElement.lang?.toLowerCase() ?? ''
  if (!lang) return true
  return lang.startsWith('zh')
}

const RING_RADIUS = 5.5
const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS

function CountdownRing({
  progress,
  status,
}: Readonly<{
  progress: number
  status: AutoRefreshStatus
}>) {
  const clamped = Math.max(0, Math.min(1, progress))
  const prevProgressRef = useRef(clamped)
  const isReset = clamped > prevProgressRef.current
  useEffect(() => {
    prevProgressRef.current = clamped
  }, [clamped])

  const dashOffset = RING_CIRCUMFERENCE * (1 - clamped)
  const toneClass =
    status === 'warning' || status === 'backoff'
      ? 'text-warning'
      : status === 'capped' || status === 'error'
        ? 'text-destructive'
        : status === 'paused-hidden' || status === 'offline'
          ? 'text-muted-foreground'
          : 'text-brand-accent'

  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 16 16"
      className={joinClass('size-3.5 shrink-0 -rotate-90', toneClass)}
    >
      <circle
        cx="8"
        cy="8"
        r={RING_RADIUS}
        fill="none"
        stroke="currentColor"
        strokeOpacity="0.2"
        strokeWidth="1.75"
      />
      <circle
        cx="8"
        cy="8"
        r={RING_RADIUS}
        fill="none"
        stroke="currentColor"
        strokeWidth="1.75"
        strokeLinecap="round"
        strokeDasharray={RING_CIRCUMFERENCE}
        strokeDashoffset={dashOffset}
        className={joinClass(
          isReset
            ? 'transition-none'
            : 'transition-[stroke-dashoffset] duration-1000 ease-linear motion-reduce:transition-none',
        )}
      />
    </svg>
  )
}

/**
 * Shell-level provider pairing page-specific reload handlers with a single header refresh control
 * and the global top `NavProgress` bar.
 * - Live operational pages register `{ mode: 'auto' }` -> Header renders `AutoRefreshCountdown` split capsule.
 * - Low-frequency / editor pages register `{ mode: 'manual' }` -> Header renders unified `RefreshActionButton`.
 */
export function DashboardRefreshProvider({ children }: Readonly<{ children: ReactNode }>) {
  const handlerRef = useRef<RefreshFn | null>(null)
  const mountedRef = useRef(true)
  const inFlightSeqRef = useRef(0)
  const minVisualTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const doneFlashTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const [hasHandler, setHasHandler] = useState(false)
  const [mode, setMode] = useState<RefreshControlMode>('auto')
  const [label, setLabel] = useState<string | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  const [justDone, setJustDone] = useState(false)
  const [lastRefreshedAtMs, setLastRefreshedAtMs] = useState<number | null>(null)

  const clearTimers = useCallback(() => {
    if (minVisualTimerRef.current !== null) {
      clearTimeout(minVisualTimerRef.current)
      minVisualTimerRef.current = null
    }
    if (doneFlashTimerRef.current !== null) {
      clearTimeout(doneFlashTimerRef.current)
      doneFlashTimerRef.current = null
    }
  }, [])

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      clearTimers()
    }
  }, [clearTimers])

  const register = useCallback(
    (fn: RefreshFn, options?: { mode?: RefreshControlMode; label?: string }) => {
      clearTimers()
      handlerRef.current = fn
      setHasHandler(true)
      setMode(options?.mode ?? 'auto')
      setLabel(options?.label ?? null)
      setJustDone(false)
      return () => {
        if (handlerRef.current === fn) {
          clearTimers()
          handlerRef.current = null
          inFlightSeqRef.current += 1
          setHasHandler(false)
          setRefreshing(false)
          setJustDone(false)
        }
      }
    },
    [clearTimers],
  )

  const trigger = useCallback(
    async (options?: { timeoutMs?: number; manual?: boolean }) => {
      const fn = handlerRef.current
      if (!fn) return undefined
      const seq = ++inFlightSeqRef.current
      const startedAt = Date.now()
      const isManual = options?.manual ?? false

      clearTimers()
      setJustDone(false)
      setRefreshing(true)

      const rawTimeout = options?.timeoutMs ?? REFRESH_REQUEST_TIMEOUT_MS
      const timeoutMs = Number.isFinite(rawTimeout) && rawTimeout > 0 ? rawTimeout : 0
      let timeoutId: number | undefined
      let succeeded = false

      try {
        const rawPromise = Promise.resolve().then(() => fn())
        let result: unknown
        if (timeoutMs > 0) {
          rawPromise.catch(() => {})
          result = await Promise.race([
            rawPromise,
            new Promise<never>((_, reject) => {
              timeoutId = window.setTimeout(() => {
                reject(
                  new Error(
                    detectDocumentZh()
                      ? ZH_AUTO_REFRESH_LABELS.timeoutError
                      : EN_AUTO_REFRESH_LABELS.timeoutError,
                  ),
                )
              }, timeoutMs)
            }),
          ])
        } else {
          result = await rawPromise
        }
        const failure = extractRefreshFailure(result)
        if (failure.failed) {
          throw failure.error instanceof Error ? failure.error : new Error(failure.message)
        }
        succeeded = true
        if (mountedRef.current && seq === inFlightSeqRef.current) {
          setLastRefreshedAtMs(Date.now())
        }
        return result
      } finally {
        if (timeoutId !== undefined) window.clearTimeout(timeoutId)
        if (mountedRef.current && seq === inFlightSeqRef.current) {
          const elapsed = Date.now() - startedAt
          const remainMs = Math.max(0, MIN_REFRESH_VISUAL_MS - elapsed)
          const finishVisual = () => {
            if (!mountedRef.current || seq !== inFlightSeqRef.current) return
            setRefreshing(false)
            if (succeeded && isManual) {
              setJustDone(true)
              doneFlashTimerRef.current = setTimeout(() => {
                doneFlashTimerRef.current = null
                if (mountedRef.current && seq === inFlightSeqRef.current) {
                  setJustDone(false)
                }
              }, DONE_CHECK_FLASH_MS)
            }
          }
          if (remainMs > 0) {
            minVisualTimerRef.current = setTimeout(() => {
              minVisualTimerRef.current = null
              finishVisual()
            }, remainMs)
          } else {
            finishVisual()
          }
        }
      }
    },
    [clearTimers],
  )

  const contextValue = useMemo<DashboardRefreshContextValue>(
    () => ({
      hasHandler,
      mode,
      label,
      register,
      trigger,
      refreshing,
      justDone,
      lastRefreshedAtMs,
    }),
    [hasHandler, mode, label, register, trigger, refreshing, justDone, lastRefreshedAtMs],
  )

  return (
    <DashboardRefreshContext.Provider value={contextValue}>
      {children}
    </DashboardRefreshContext.Provider>
  )
}

/** Register the active page's reload callback with the global header refresh bar & NavProgress. */
export function useDashboardRefresh(
  onRefresh: RefreshFn,
  options?: { mode?: RefreshControlMode; label?: string },
) {
  const ctx = useContext(DashboardRefreshContext)
  const register = ctx?.register
  const latestRef = useRef(onRefresh)
  latestRef.current = onRefresh
  const mode = options?.mode ?? 'auto'
  const label = options?.label

  useEffect(() => {
    if (!register) return
    return register(() => latestRef.current(), { mode, label })
  }, [register, mode, label])
}

/** Observe global refresh activity (used by ConsoleShell's top NavProgress loading beam). */
export function useDashboardRefreshState() {
  const ctx = useContext(DashboardRefreshContext)
  return {
    hasHandler: ctx?.hasHandler ?? false,
    mode: ctx?.mode ?? 'auto',
    refreshing: ctx?.refreshing ?? false,
    lastRefreshedAtMs: ctx?.lastRefreshedAtMs ?? null,
  }
}

export interface RefreshActionButtonProps {
  onRefresh: () => void
  refreshing?: boolean
  justDone?: boolean
  size?: AutoRefreshSize
  label?: string
  className?: string
}

/** Manual refresh icon button that spins cleanly and flashes a subtle green check on completion. */
export function RefreshActionButton({
  onRefresh,
  refreshing = false,
  justDone = false,
  size = 'md',
  label,
  className,
}: Readonly<RefreshActionButtonProps>) {
  const ariaLabel = label ?? (detectDocumentZh() ? '立即刷新' : 'Refresh now')
  const tipContent = refreshing ? '正在刷新…' : justDone ? '已刷新至最新' : ariaLabel
  return (
    <MossTooltip side="bottom" content={tipContent}>
      <button
        type="button"
        data-slot="refresh-button"
        onClick={onRefresh}
        disabled={refreshing}
        aria-label={ariaLabel}
        className={joinClass(
          'inline-flex shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border bg-card transition-[color,background-color,border-color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-65',
          justDone && !refreshing
            ? 'border-moss-border bg-moss-soft text-moss-ink'
            : 'border-border text-muted-foreground enabled:hover:border-primary-border enabled:hover:bg-primary-soft enabled:hover:text-primary-ink',
          size === 'sm' ? 'size-7' : 'size-8',
          className,
        )}
      >
        {justDone && !refreshing ? (
          <RiCheckLine className="size-3.5" aria-hidden="true" />
        ) : (
          <RiRefreshLine
            className={joinClass('size-3.5', refreshing && 'animate-spin motion-reduce:animate-none')}
            aria-hidden="true"
          />
        )}
      </button>
    </MossTooltip>
  )
}

export interface AutoRefreshCountdownProps {
  onRefresh: (options?: { manual?: boolean }) => unknown | Promise<unknown>
  intervals?: readonly number[]
  defaultInterval?: number
  defaultEnabled?: boolean
  maxCount?: number
  warningThreshold?: number
  maxConsecutiveErrors?: number
  backoffMultiplier?: number
  maxBackoffSec?: number
  requestTimeoutMs?: number
  refreshing?: boolean
  justDone?: boolean
  variant?: AutoRefreshVariant
  size?: AutoRefreshSize
  showQuota?: AutoRefreshQuotaDisplay
  pauseWhenHidden?: boolean
  pauseWhenOffline?: boolean
  /** External offline/hibernating signal (e.g. daemon network freeze) that pauses auto-polling cleanly. */
  externalOffline?: boolean
  refreshOnReturn?: boolean
  storageKey?: string
  lastRefreshedAt?: number | Date | null
  locale?: 'zh' | 'en'
  labels?: Partial<AutoRefreshLabels>
  onMaxReached?: (maxCount: number) => void
  onError?: (error: unknown, meta: AutoRefreshErrorMeta) => void
  className?: string
}

/**
 * Official larry-ui unified header Auto-Refresh Countdown control:
 * - Split capsule (`[ ⟳ | ○ 30s ▾ ]`) with 14px circular SVG ring and zero layout jitter
 * - Exception-safe anti-loop guard (backoff + error circuit breaker + background/offline auto-pause)
 * - Tailored for Taobao Commerce warm hover & crisp visual confirmation on fast loopback APIs
 */
export function AutoRefreshCountdown({
  onRefresh,
  intervals = DEFAULT_REFRESH_INTERVALS,
  defaultInterval = REFRESH_DEFAULT_S,
  defaultEnabled = true,
  maxCount = REFRESH_MAX_COUNT,
  warningThreshold = REFRESH_WARNING_THRESHOLD,
  maxConsecutiveErrors = REFRESH_MAX_CONSECUTIVE_ERRORS,
  backoffMultiplier = REFRESH_BACKOFF_MULTIPLIER,
  maxBackoffSec = REFRESH_MAX_BACKOFF_S,
  requestTimeoutMs = REFRESH_REQUEST_TIMEOUT_MS,
  refreshing = false,
  justDone = false,
  variant = 'split',
  size = 'md',
  showQuota = 'auto',
  pauseWhenHidden: defaultPauseWhenHidden = true,
  pauseWhenOffline = true,
  externalOffline = false,
  refreshOnReturn = true,
  storageKey,
  lastRefreshedAt,
  locale,
  labels: labelOverrides,
  onMaxReached,
  onError,
  className,
}: Readonly<AutoRefreshCountdownProps>) {
  const isZh = locale ? locale === 'zh' : detectDocumentZh()
  const labels = useMemo<AutoRefreshLabels>(
    () => ({ ...(isZh ? ZH_AUTO_REFRESH_LABELS : EN_AUTO_REFRESH_LABELS), ...labelOverrides }),
    [isZh, labelOverrides],
  )

  const safeIntervals = useMemo(() => sanitizeIntervals(intervals), [intervals])
  const safeDefault = sanitizeIntervalSec(defaultInterval, safeIntervals[0] ?? 30)
  const fallbackInterval = safeIntervals.includes(safeDefault)
    ? safeDefault
    : (safeIntervals[0] ?? 30)
  const safeMaxCount = sanitizeMaxCount(maxCount, REFRESH_MAX_COUNT)
  const safeMaxErrors =
    Number.isFinite(maxConsecutiveErrors) && maxConsecutiveErrors >= 1
      ? Math.floor(maxConsecutiveErrors)
      : REFRESH_MAX_CONSECUTIVE_ERRORS

  const [enabled, setEnabled] = useState<boolean>(defaultEnabled)
  const [intervalSec, setIntervalSec] = useState<number>(fallbackInterval)
  const [activeDelaySec, setActiveDelaySec] = useState<number>(fallbackInterval)
  const [pauseHidden, setPauseHidden] = useState<boolean>(defaultPauseWhenHidden)
  const [remaining, setRemaining] = useState<number>(fallbackInterval)
  const [count, setCount] = useState<number>(0)
  const [capped, setCapped] = useState<boolean>(false)
  const [consecutiveErrors, setConsecutiveErrors] = useState<number>(0)
  const [errorTripped, setErrorTripped] = useState<boolean>(false)
  const [lastError, setLastError] = useState<string | null>(null)
  const [menuOpen, setMenuOpen] = useState<boolean>(false)
  const [isHidden, setIsHidden] = useState<boolean>(false)
  const [isOnline, setIsOnline] = useState<boolean>(true)
  const [internalLastRefreshedMs, setInternalLastRefreshedMs] = useState<number | null>(null)
  const [internalRefreshing, setInternalRefreshing] = useState<boolean>(false)
  const [timedOutStaleExternal, setTimedOutStaleExternal] = useState<boolean>(false)
  const [nowMs, setNowMs] = useState<number | null>(null)
  const [hydratedKey, setHydratedKey] = useState<string | null>(null)

  const effectiveExternalRefreshing = refreshing && !timedOutStaleExternal
  const isRefreshing = internalRefreshing || effectiveExternalRefreshing

  const mountedRef = useRef(true)
  const requestSeqRef = useRef(0)
  const hydratedKeyRef = useRef<string | null>(null)
  const prevStorageKeyRef = useRef<string | undefined>(storageKey)
  const safeIntervalsRef = useRef(safeIntervals)
  const fallbackIntervalRef = useRef(fallbackInterval)
  const defaultEnabledRef = useRef(defaultEnabled)
  const defaultPauseHiddenRef = useRef(defaultPauseWhenHidden)
  const externalRefreshingRef = useRef(refreshing)
  const timedOutStaleExternalRef = useRef(timedOutStaleExternal)
  const remainingRef = useRef(remaining)
  const intervalRef = useRef(intervalSec)
  const activeDelayRef = useRef(activeDelaySec)
  const countRef = useRef(0)
  const enabledRef = useRef(enabled)
  const cappedRef = useRef(capped)
  const consecutiveErrorsRef = useRef(0)
  const errorTrippedRef = useRef(false)
  const refreshingRef = useRef(isRefreshing)
  const isHiddenRef = useRef(isHidden)
  const pauseHiddenRef = useRef(pauseHidden)
  const isOnlineRef = useRef(isOnline)
  const externalOfflineRef = useRef(externalOffline)
  const pauseOfflineRef = useRef(pauseWhenOffline)
  const refreshOnReturnRef = useRef(refreshOnReturn)
  const hiddenAtMsRef = useRef<number | null>(null)
  const maxCountRef = useRef(safeMaxCount)
  const maxErrorsRef = useRef(safeMaxErrors)
  const backoffMultRef = useRef(backoffMultiplier)
  const maxBackoffRef = useRef(maxBackoffSec)
  const requestTimeoutRef = useRef(requestTimeoutMs)
  const labelsRef = useRef(labels)
  const onRefreshRef = useRef(onRefresh)
  const onMaxReachedRef = useRef(onMaxReached)
  const onErrorRef = useRef(onError)

  hydratedKeyRef.current = hydratedKey
  safeIntervalsRef.current = safeIntervals
  fallbackIntervalRef.current = fallbackInterval
  defaultEnabledRef.current = defaultEnabled
  defaultPauseHiddenRef.current = defaultPauseWhenHidden
  externalRefreshingRef.current = refreshing
  timedOutStaleExternalRef.current = timedOutStaleExternal
  intervalRef.current = intervalSec
  activeDelayRef.current = activeDelaySec
  enabledRef.current = enabled
  cappedRef.current = capped
  consecutiveErrorsRef.current = consecutiveErrors
  errorTrippedRef.current = errorTripped
  refreshingRef.current = isRefreshing
  isHiddenRef.current = isHidden
  pauseHiddenRef.current = pauseHidden
  isOnlineRef.current = isOnline
  externalOfflineRef.current = externalOffline
  pauseOfflineRef.current = pauseWhenOffline
  refreshOnReturnRef.current = refreshOnReturn
  maxCountRef.current = safeMaxCount
  maxErrorsRef.current = safeMaxErrors
  backoffMultRef.current = backoffMultiplier
  maxBackoffRef.current = maxBackoffSec
  requestTimeoutRef.current = requestTimeoutMs
  labelsRef.current = labels
  onRefreshRef.current = onRefresh
  onMaxReachedRef.current = onMaxReached
  onErrorRef.current = onError

  useEffect(() => {
    mountedRef.current = true
    setNowMs(Date.now())
    return () => {
      mountedRef.current = false
    }
  }, [])

  useEffect(() => {
    if (!refreshing && timedOutStaleExternalRef.current) {
      timedOutStaleExternalRef.current = false
      setTimedOutStaleExternal(false)
    }
  }, [refreshing])

  useEffect(() => {
    const keyChanged = prevStorageKeyRef.current !== storageKey
    prevStorageKeyRef.current = storageKey

    if (!storageKey) {
      if (keyChanged) {
        requestSeqRef.current += 1
        refreshingRef.current = false
        setInternalRefreshing(false)
      }
      hydratedKeyRef.current = null
      setHydratedKey(null)
      return
    }

    const persisted = loadPersistedRefreshPrefs(storageKey, safeIntervalsRef.current)
    const nextInterval = sanitizeIntervalSec(persisted?.intervalSec ?? fallbackIntervalRef.current)
    const nextEnabled = persisted?.enabled ?? defaultEnabledRef.current
    const nextPauseHidden = persisted?.pauseWhenHidden ?? defaultPauseHiddenRef.current

    if (keyChanged) {
      requestSeqRef.current += 1
      refreshingRef.current = false
      setInternalRefreshing(false)
      countRef.current = 0
      setCount(0)
      cappedRef.current = false
      setCapped(false)
      consecutiveErrorsRef.current = 0
      setConsecutiveErrors(0)
      errorTrippedRef.current = false
      setErrorTripped(false)
      setLastError(null)
    }

    if (persisted || keyChanged) {
      enabledRef.current = nextEnabled
      setEnabled(nextEnabled)
      intervalRef.current = nextInterval
      setIntervalSec(nextInterval)
      activeDelayRef.current = nextInterval
      setActiveDelaySec(nextInterval)
      remainingRef.current = nextInterval
      setRemaining(nextInterval)
      pauseHiddenRef.current = nextPauseHidden
      setPauseHidden(nextPauseHidden)
    }

    setHydratedKey(storageKey)
  }, [storageKey])

  useEffect(() => {
    if (!storageKey || hydratedKey !== storageKey) return
    savePersistedRefreshPrefs(storageKey, {
      enabled: enabled || capped || errorTripped,
      intervalSec,
      pauseWhenHidden: pauseHidden,
    })
  }, [storageKey, hydratedKey, enabled, capped, errorTripped, intervalSec, pauseHidden])

  const runRefreshRequest = useCallback(async (source: 'auto' | 'manual' | 'recover') => {
    if (refreshingRef.current) return
    const seq = ++requestSeqRef.current
    const wasErrorTripped = errorTrippedRef.current
    const wasCapped = cappedRef.current
    const shouldResumeOnSuccess = source === 'recover' || wasErrorTripped || wasCapped

    refreshingRef.current = true
    setInternalRefreshing(true)

    let timeoutId: number | undefined
    let didTimeout = false
    try {
      const rawPromise = Promise.resolve().then(() =>
        onRefreshRef.current({ manual: source !== 'auto' }),
      )
      const timeoutMs = requestTimeoutRef.current
      let result: unknown
      if (timeoutMs > 0) {
        rawPromise.catch(() => {})
        result = await Promise.race([
          rawPromise,
          new Promise<never>((_, reject) => {
            timeoutId = window.setTimeout(() => {
              didTimeout = true
              reject(new Error(labelsRef.current.timeoutError))
            }, timeoutMs)
          }),
        ])
      } else {
        result = await rawPromise
      }

      const failure = extractRefreshFailure(result, labelsRef.current.unknownError)
      if (failure.failed) {
        throw failure.error instanceof Error ? failure.error : new Error(failure.message)
      }

      if (!mountedRef.current || seq !== requestSeqRef.current) return

      const doneAt = Date.now()
      const baseSec = sanitizeIntervalSec(intervalRef.current)

      consecutiveErrorsRef.current = 0
      setConsecutiveErrors(0)
      errorTrippedRef.current = false
      setErrorTripped(false)
      setLastError(null)

      activeDelayRef.current = baseSec
      setActiveDelaySec(baseSec)
      remainingRef.current = baseSec
      setRemaining(baseSec)

      setInternalLastRefreshedMs(doneAt)
      setNowMs(doneAt)

      if (wasCapped) {
        countRef.current = 0
        setCount(0)
        cappedRef.current = false
        setCapped(false)
      }

      if (shouldResumeOnSuccess) {
        enabledRef.current = true
        setEnabled(true)
      }

      if (source === 'auto') {
        countRef.current += 1
        setCount(countRef.current)
        if (countRef.current >= maxCountRef.current) {
          cappedRef.current = true
          setCapped(true)
          enabledRef.current = false
          setEnabled(false)
          onMaxReachedRef.current?.(maxCountRef.current)
        }
      }
    } catch (err) {
      if (!mountedRef.current || seq !== requestSeqRef.current) return

      if (didTimeout && externalRefreshingRef.current) {
        timedOutStaleExternalRef.current = true
        setTimedOutStaleExternal(true)
      }

      const message = formatRefreshErrorMessage(err, labelsRef.current.unknownError)
      const maxErr = maxErrorsRef.current
      const baseSec = sanitizeIntervalSec(intervalRef.current)
      const nextErrors = Math.min(maxErr, consecutiveErrorsRef.current + 1)

      setLastError(message)
      consecutiveErrorsRef.current = nextErrors
      setConsecutiveErrors(nextErrors)

      const isPollingContext = enabledRef.current || wasErrorTripped || source === 'recover'
      const shouldTrip = isPollingContext && (nextErrors >= maxErr || wasErrorTripped)

      if (shouldTrip) {
        errorTrippedRef.current = true
        setErrorTripped(true)
        enabledRef.current = false
        setEnabled(false)
        activeDelayRef.current = baseSec
        setActiveDelaySec(baseSec)
        remainingRef.current = baseSec
        setRemaining(baseSec)
        onErrorRef.current?.(err, {
          consecutiveErrors: nextErrors,
          maxConsecutiveErrors: maxErr,
          circuitOpen: true,
          nextDelaySec: null,
          message,
        })
      } else if (enabledRef.current) {
        const nextDelay = computeBackoffDelaySec(baseSec, nextErrors, {
          multiplier: backoffMultRef.current,
          maxBackoffSec: maxBackoffRef.current,
        })
        activeDelayRef.current = nextDelay
        setActiveDelaySec(nextDelay)
        remainingRef.current = nextDelay
        setRemaining(nextDelay)
        onErrorRef.current?.(err, {
          consecutiveErrors: nextErrors,
          maxConsecutiveErrors: maxErr,
          circuitOpen: false,
          nextDelaySec: nextDelay,
          message,
        })
      } else {
        onErrorRef.current?.(err, {
          consecutiveErrors: nextErrors,
          maxConsecutiveErrors: maxErr,
          circuitOpen: false,
          nextDelaySec: null,
          message,
        })
      }
    } finally {
      if (timeoutId !== undefined) window.clearTimeout(timeoutId)
      if (seq === requestSeqRef.current) {
        refreshingRef.current = false
        if (mountedRef.current) {
          setInternalRefreshing(false)
        }
      }
    }
  }, [])

  useEffect(() => {
    if (typeof document === 'undefined' || typeof window === 'undefined') return

    const initialHidden = Boolean(document.hidden)
    isHiddenRef.current = initialHidden
    setIsHidden(initialHidden)
    if (initialHidden && hiddenAtMsRef.current === null) {
      hiddenAtMsRef.current = Date.now()
    }

    const initialOnline = typeof navigator === 'undefined' || navigator.onLine !== false
    isOnlineRef.current = initialOnline
    setIsOnline(initialOnline)

    const onVisibilityChange = () => {
      const hidden = Boolean(document.hidden)
      isHiddenRef.current = hidden
      setIsHidden(hidden)
      if (hidden) {
        hiddenAtMsRef.current = Date.now()
        return
      }
      const hiddenAt = hiddenAtMsRef.current
      hiddenAtMsRef.current = null
      if (
        shouldCatchUpOnReturn({
          enabled: enabledRef.current,
          capped: cappedRef.current,
          errorTripped: errorTrippedRef.current,
          pauseWhenHidden: pauseHiddenRef.current,
          refreshOnReturn: refreshOnReturnRef.current,
          isOnline: isOnlineRef.current && !externalOfflineRef.current,
          pauseWhenOffline: pauseOfflineRef.current,
          hiddenAtMs: hiddenAt,
          nowMs: Date.now(),
          intervalSec: activeDelayRef.current,
        })
      ) {
        void runRefreshRequest('auto')
      }
    }

    const onOnline = () => {
      isOnlineRef.current = true
      setIsOnline(true)
    }
    const onOffline = () => {
      isOnlineRef.current = false
      setIsOnline(false)
    }

    document.addEventListener('visibilitychange', onVisibilityChange)
    window.addEventListener('online', onOnline)
    window.addEventListener('offline', onOffline)
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange)
      window.removeEventListener('online', onOnline)
      window.removeEventListener('offline', onOffline)
    }
  }, [runRefreshRequest])

  useEffect(() => {
    if (!enabled || capped || errorTripped) return
    const id = window.setInterval(() => {
      if (refreshingRef.current) return
      if (errorTrippedRef.current || cappedRef.current || !enabledRef.current) return
      if (isHiddenRef.current && pauseHiddenRef.current) return
      if ((!isOnlineRef.current || externalOfflineRef.current) && pauseOfflineRef.current) return

      const next = remainingRef.current - 1
      if (next > 0) {
        remainingRef.current = next
        setRemaining(next)
        return
      }
      void runRefreshRequest('auto')
    }, 1000)
    return () => window.clearInterval(id)
  }, [enabled, capped, errorTripped, runRefreshRequest])

  useEffect(() => {
    if (!menuOpen) return
    setNowMs(Date.now())
    const id = window.setInterval(() => setNowMs(Date.now()), 1000)
    return () => window.clearInterval(id)
  }, [menuOpen])

  function handleSelectInterval(sec: number | null) {
    requestSeqRef.current += 1
    refreshingRef.current = false
    setInternalRefreshing(false)

    if (sec === null) {
      enabledRef.current = false
      setEnabled(false)
      cappedRef.current = false
      setCapped(false)
      errorTrippedRef.current = false
      setErrorTripped(false)
      consecutiveErrorsRef.current = 0
      setConsecutiveErrors(0)
      setLastError(null)
      return
    }
    const safeSec = sanitizeIntervalSec(sec)
    intervalRef.current = safeSec
    setIntervalSec(safeSec)
    activeDelayRef.current = safeSec
    setActiveDelaySec(safeSec)
    remainingRef.current = safeSec
    setRemaining(safeSec)
    if (cappedRef.current) {
      countRef.current = 0
      setCount(0)
      cappedRef.current = false
      setCapped(false)
    }
    if (errorTrippedRef.current || consecutiveErrorsRef.current > 0) {
      consecutiveErrorsRef.current = 0
      setConsecutiveErrors(0)
      errorTrippedRef.current = false
      setErrorTripped(false)
      setLastError(null)
    }
    enabledRef.current = true
    setEnabled(true)
  }

  function handleManualRefresh() {
    void runRefreshRequest('manual')
  }

  function handleRecoverAndResume() {
    void runRefreshRequest('recover')
  }

  const status = deriveRefreshStatus({
    enabled,
    refreshing: isRefreshing,
    capped,
    errorTripped,
    consecutiveErrors,
    isHidden,
    pauseWhenHidden: pauseHidden,
    isOnline: isOnline && !externalOffline,
    pauseWhenOffline,
    count,
    maxCount: safeMaxCount,
    warningThreshold,
  })

  const remainingQuota = Math.max(0, safeMaxCount - count)
  const quotaPct = Math.min(100, Math.round((count / Math.max(1, safeMaxCount)) * 100))
  const errorPct = Math.min(100, Math.round((consecutiveErrors / safeMaxErrors) * 100))
  const ringProgress = computeRingProgress(remaining, activeDelaySec)

  const resolvedLastMs =
    lastRefreshedAt !== undefined
      ? lastRefreshedAt instanceof Date
        ? lastRefreshedAt.getTime()
        : lastRefreshedAt
      : internalLastRefreshedMs
  const relativeAgeSec =
    resolvedLastMs !== null && nowMs !== null ? Math.max(0, (nowMs - resolvedLastMs) / 1000) : 0

  const showTriggerBackoffBadge = status === 'backoff' && consecutiveErrors > 0
  const showTriggerQuota =
    !showTriggerBackoffBadge &&
    ((showQuota === 'always' && enabled && !capped && !errorTripped) ||
      (showQuota === 'auto' && status === 'warning'))

  const statusLabelMap: Readonly<Record<AutoRefreshStatus, string>> = {
    active: labels.statusActive,
    refreshing: labels.statusRefreshing,
    'paused-hidden': labels.statusPausedHidden,
    offline: labels.statusOffline,
    backoff: labels.statusBackoff,
    error: labels.statusError,
    warning: labels.statusWarning,
    capped: labels.statusCapped,
    off: labels.statusOff,
  }

  const statusDotClass =
    status === 'active' || status === 'refreshing'
      ? 'bg-success'
      : status === 'warning' || status === 'backoff'
        ? 'bg-warning'
        : status === 'capped' || status === 'error' || status === 'offline'
          ? 'bg-destructive'
          : 'bg-muted-foreground/60'

  const heightClass = size === 'sm' ? 'h-7' : 'h-8'
  const iconBtnWidthClass = size === 'sm' ? 'w-7' : 'w-8'

  const shellToneClass =
    status === 'capped' || status === 'error'
      ? 'border-destructive/40 bg-destructive/8 text-destructive'
      : status === 'warning' || status === 'backoff'
        ? 'border-warning-border bg-warning-bg/70 text-warning-foreground'
        : 'border-border bg-card text-foreground shadow-2xs'

  const popoverContent = (
    <Popover.Portal>
      <Popover.Content
        align="end"
        sideOffset={6}
        collisionPadding={12}
        tabIndex={-1}
        onOpenAutoFocus={(event) => {
          event.preventDefault()
          const target = event.currentTarget ?? event.target
          if (target instanceof HTMLElement) {
            target.focus({ preventScroll: true })
          }
        }}
        data-slot="auto-refresh-popover"
        className="console-popover-surface z-50 max-h-[calc(100dvh-5rem)] w-64 space-y-3 overflow-y-auto overscroll-contain rounded-[var(--r-popover)] border border-border bg-popover p-3 text-xs text-popover-foreground shadow-[var(--shadow-md)] outline-none"
      >
        {/* Row 1: Live Status + Instant Refresh Action */}
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-1.5">
            <span
              aria-hidden="true"
              className={joinClass(
                'size-2 shrink-0 rounded-full',
                statusDotClass,
                (status === 'active' || status === 'backoff') &&
                  'animate-pulse motion-reduce:animate-none',
              )}
            />
            <span className="truncate font-semibold text-foreground">{statusLabelMap[status]}</span>
          </div>
          <button
            type="button"
            disabled={isRefreshing}
            onClick={handleManualRefresh}
            className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card px-2 text-xs font-medium text-foreground outline-none transition-[color,background-color,border-color,transform] duration-150 ease-out enabled:hover:border-primary-border enabled:hover:bg-primary-soft enabled:hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RiRefreshLine
              className={joinClass('size-3', isRefreshing && 'animate-spin motion-reduce:animate-none')}
              aria-hidden="true"
            />
            <span>{labels.refreshNow}</span>
          </button>
        </div>

        {/* Optional Error Callout */}
        {lastError && (
          <div
            role="alert"
            data-slot="auto-refresh-error"
            className={joinClass(
              'rounded-[var(--r-control-sm)] border px-2.5 py-2 text-xs leading-snug',
              errorTripped
                ? 'border-destructive/30 bg-destructive/8 text-destructive'
                : 'border-warning-border bg-warning-bg/70 text-warning-foreground',
            )}
          >
            <div className="line-clamp-2 break-words font-medium">{lastError}</div>
          </div>
        )}

        {/* Row 2: Data Freshness Timestamp */}
        <div className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-1.5 text-xs">
          <span className="text-muted-foreground">{labels.lastUpdated}</span>
          <span className="font-mono tabular-nums text-foreground">
            {resolvedLastMs
              ? `${formatClockTime(resolvedLastMs)} · ${formatRelativeAge(relativeAgeSec, isZh)}`
              : labels.neverUpdated}
          </span>
        </div>

        {/* Row 3: Off + Interval Presets Segmented Grid */}
        <div
          role="group"
          aria-label={labels.popoverTitle}
          className="grid gap-1"
          style={{
            gridTemplateColumns: `repeat(${Math.min(safeIntervals.length + 1, 6)}, minmax(0, 1fr))`,
          }}
        >
          <button
            type="button"
            aria-pressed={!enabled && !capped && !errorTripped}
            onClick={() => handleSelectInterval(null)}
            className={joinClass(
              'h-7 cursor-pointer rounded-[var(--r-control-sm)] border text-xs font-medium outline-none transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:ring-2 focus-visible:ring-ring/50',
              !enabled && !capped && !errorTripped
                ? 'border-primary bg-primary text-primary-foreground'
                : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
            )}
          >
            {labels.offOption}
          </button>
          {safeIntervals.map((sec) => {
            const activeOpt = enabled && !capped && !errorTripped && sec === intervalSec
            return (
              <button
                key={sec}
                type="button"
                aria-pressed={activeOpt}
                onClick={() => handleSelectInterval(sec)}
                className={joinClass(
                  'h-7 cursor-pointer rounded-[var(--r-control-sm)] border font-mono text-xs font-medium tabular-nums outline-none transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:ring-2 focus-visible:ring-ring/50',
                  activeOpt
                    ? 'border-primary bg-primary text-primary-foreground'
                    : 'border-border bg-card text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                )}
              >
                {formatIntervalLabel(sec)}
              </button>
            )
          })}
        </div>

        {/* Row 4: Error Circuit Breaker / Backoff / Poll Quota */}
        <div className="space-y-1.5 border-t border-border/70 pt-2.5">
          {errorTripped ? (
            <div className="flex items-center justify-between gap-2">
              <span className="font-mono text-xs font-medium tabular-nums text-destructive">
                {labels.failureCounter(consecutiveErrors, safeMaxErrors)}
              </span>
              <button
                type="button"
                disabled={isRefreshing}
                onClick={handleRecoverAndResume}
                className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2 text-xs font-medium text-primary-foreground outline-none transition-[opacity,transform] duration-150 ease-out enabled:hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RiRestartLine className="size-3" aria-hidden="true" />
                <span>{labels.retryAndResume}</span>
              </button>
            </div>
          ) : capped ? (
            <div className="flex items-center justify-between gap-2">
              <span className="font-mono text-xs font-medium tabular-nums text-destructive">
                {count}/{safeMaxCount} · {labels.statusCapped}
              </span>
              <button
                type="button"
                disabled={isRefreshing}
                onClick={handleRecoverAndResume}
                className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2 text-xs font-medium text-primary-foreground outline-none transition-[opacity,transform] duration-150 ease-out enabled:hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RiRestartLine className="size-3" aria-hidden="true" />
                <span>{labels.resetAndResume}</span>
              </button>
            </div>
          ) : status === 'backoff' ? (
            <>
              <div className="flex items-center justify-between gap-2 text-xs tabular-nums">
                <span className="text-muted-foreground">
                  {labels.nextRetry}{' '}
                  <strong className="font-mono font-semibold text-warning-foreground">
                    {formatCountdown(remaining)}
                  </strong>
                </span>
                <span className="font-mono font-semibold text-warning-foreground">
                  {labels.failureCounter(consecutiveErrors, safeMaxErrors)}
                </span>
              </div>
              <div className="h-1 w-full overflow-hidden rounded-full bg-muted">
                <div
                  className="h-full w-full origin-left rounded-full bg-warning transition-transform duration-300 motion-reduce:transition-none"
                  style={{ transform: `scaleX(${Math.max(12, errorPct) / 100})` }}
                />
              </div>
            </>
          ) : enabled ? (
            <>
              <div className="flex items-center justify-between gap-2 text-xs tabular-nums">
                <span className="text-muted-foreground">
                  {labels.nextRefresh}{' '}
                  <strong className="font-mono font-semibold text-foreground">
                    {formatCountdown(remaining)}
                  </strong>
                </span>
                <span
                  className={joinClass(
                    'font-mono',
                    status === 'warning'
                      ? 'font-semibold text-warning-foreground'
                      : 'text-muted-foreground',
                  )}
                >
                  {count}/{safeMaxCount} · {labels.quotaRemaining(remainingQuota)}
                </span>
              </div>
              <div className="h-1 w-full overflow-hidden rounded-full bg-muted">
                <div
                  className={joinClass(
                    'h-full w-full origin-left rounded-full transition-transform duration-300 motion-reduce:transition-none',
                    status === 'warning' ? 'bg-warning' : 'bg-brand-accent/70',
                  )}
                  style={{ transform: `scaleX(${Math.max(count > 0 ? 4 : 0, quotaPct) / 100})` }}
                />
              </div>
            </>
          ) : (
            <p className="m-0 text-xs text-muted-foreground">{labels.manualModeHint}</p>
          )}
        </div>

        {/* Row 5: Smart Background / Offline Auto-Pause Switch */}
        <div className="flex items-center justify-between gap-2 border-t border-border/70 pt-2.5">
          <div className="min-w-0">
            <div className="text-xs font-medium text-foreground">{labels.pauseWhenHiddenLabel}</div>
            {refreshOnReturn && pauseHidden && (
              <div className="text-xs text-muted-foreground">{labels.pauseWhenHiddenHint}</div>
            )}
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={pauseHidden}
            aria-label={labels.pauseWhenHiddenLabel}
            onClick={() => setPauseHidden((v) => !v)}
            className={joinClass(
              'relative inline-flex h-4.5 w-8 shrink-0 cursor-pointer items-center rounded-full outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50',
              pauseHidden ? 'bg-brand-accent' : 'bg-muted-foreground/30',
            )}
          >
            <span
              className={joinClass(
                'inline-block size-3.5 rounded-full bg-card shadow-2xs transition-transform',
                pauseHidden ? 'translate-x-4' : 'translate-x-0.5',
              )}
            />
          </button>
        </div>
      </Popover.Content>
    </Popover.Portal>
  )

  if (variant === 'pill') {
    return (
      <Popover.Root open={menuOpen} onOpenChange={setMenuOpen}>
        <Popover.Trigger asChild>
          <button
            type="button"
            data-slot="auto-refresh"
            data-variant="pill"
            data-status={status}
            data-enabled={enabled ? '' : undefined}
            aria-label={labels.settingsAria}
            aria-expanded={menuOpen}
            className={joinClass(
              'inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-xs transition-[color,background-color,border-color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100',
              heightClass,
              shellToneClass,
              className,
            )}
          >
            {status === 'refreshing' ? (
              <RiRefreshLine
                className="size-3.5 shrink-0 animate-spin text-brand-accent motion-reduce:animate-none"
                aria-hidden="true"
              />
            ) : justDone ? (
              <RiCheckLine className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
            ) : status === 'error' || status === 'capped' ? (
              <RiErrorWarningLine className="size-3.5 shrink-0 text-destructive" aria-hidden="true" />
            ) : status === 'offline' ? (
              <RiWifiOffLine className="size-3.5 shrink-0 text-destructive" aria-hidden="true" />
            ) : enabled ? (
              <CountdownRing progress={ringProgress} status={status} />
            ) : (
              <RiRefreshLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
            )}

            {status === 'error' ? (
              <span className="text-xs font-medium">{labels.errorShort}</span>
            ) : status === 'capped' ? (
              <span className="text-xs font-medium">{labels.cappedShort}</span>
            ) : status === 'offline' ? (
              <span className="text-xs font-medium">{labels.offlineShort}</span>
            ) : enabled ? (
              <span className="min-w-[3.4ch] text-right font-mono text-xs font-medium tabular-nums">
                {formatCountdown(remaining)}
              </span>
            ) : (
              <span className="text-xs text-muted-foreground">{labels.offOption}</span>
            )}

            {showTriggerBackoffBadge && (
              <span
                data-slot="auto-refresh-backoff-badge"
                className="rounded-full bg-warning/20 px-1.5 py-0.5 font-mono text-xs leading-none font-semibold tabular-nums text-warning-foreground"
              >
                {consecutiveErrors}/{safeMaxErrors}
              </span>
            )}

            {showTriggerQuota && (
              <span
                className={joinClass(
                  'rounded-full px-1.5 py-0.5 font-mono text-xs leading-none tabular-nums',
                  status === 'warning'
                    ? 'bg-warning/20 font-semibold text-warning-foreground'
                    : 'bg-muted text-muted-foreground',
                )}
              >
                {showQuota === 'always' ? `${count}/${safeMaxCount}` : remainingQuota}
              </span>
            )}

            <RiArrowDownSLine
              className={joinClass(
                'size-3.5 shrink-0 text-muted-foreground transition-transform duration-150',
                menuOpen && 'rotate-180',
              )}
              aria-hidden="true"
            />
          </button>
        </Popover.Trigger>
        {popoverContent}
      </Popover.Root>
    )
  }

  return (
    <div
      data-slot="auto-refresh-group"
      data-variant={variant}
      data-status={status}
      className={joinClass(
        'inline-flex shrink-0 items-stretch rounded-full border transition-colors',
        heightClass,
        shellToneClass,
        className,
      )}
    >
      {/* Left segment: immediate manual refresh with spin + green check confirmation */}
      <MossTooltip
        side="bottom"
        content={isRefreshing ? '正在刷新…' : justDone ? '已刷新至最新' : labels.refreshNow}
      >
        <button
          type="button"
          data-slot="refresh-button"
          onClick={handleManualRefresh}
          disabled={isRefreshing}
          aria-label={labels.refreshNow}
          className={joinClass(
            'relative inline-flex shrink-0 cursor-pointer items-center justify-center rounded-full sm:rounded-l-full sm:rounded-r-none outline-none transition-[color,background-color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:z-10 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-65',
            justDone && !isRefreshing
              ? 'bg-moss-soft text-moss-ink'
              : 'text-muted-foreground enabled:hover:bg-primary-soft enabled:hover:text-primary-ink',
            iconBtnWidthClass,
          )}
        >
          {justDone && !isRefreshing ? (
            <RiCheckLine className="size-3.5" aria-hidden="true" />
          ) : (
            <RiRefreshLine
              className={joinClass(
                'size-3.5',
                isRefreshing && 'animate-spin text-primary motion-reduce:animate-none',
              )}
              aria-hidden="true"
            />
          )}
        </button>
      </MossTooltip>

      <span aria-hidden="true" className="hidden w-px self-stretch bg-border/80 sm:inline-block" />

      {/* Right segment: circular countdown ring + fixed-width countdown + interval popover */}
      <Popover.Root open={menuOpen} onOpenChange={setMenuOpen}>
        <Popover.Trigger asChild>
          <MossTooltip side="bottom" content={labels.settingsAria} disabled={menuOpen}>
            <button
              type="button"
              data-slot="auto-refresh"
              data-status={status}
              data-enabled={enabled ? '' : undefined}
              aria-label={labels.settingsAria}
              aria-expanded={menuOpen}
              className={joinClass(
                'relative hidden shrink-0 cursor-pointer items-center gap-1.5 rounded-r-full text-xs outline-none transition-[color,background-color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:z-10 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring/50 sm:inline-flex',
                enabled || status === 'error' || status === 'capped' || status === 'offline'
                  ? 'pr-2.5 pl-2'
                  : 'px-2 text-muted-foreground',
              )}
            >
              {status === 'error' ? (
                <>
                  <RiErrorWarningLine className="size-3.5 shrink-0 text-destructive" aria-hidden="true" />
                  <span className="max-sm:hidden text-xs font-medium">{labels.errorShort}</span>
                </>
              ) : status === 'capped' ? (
                <>
                  <RiErrorWarningLine className="size-3.5 shrink-0 text-destructive" aria-hidden="true" />
                  <span className="max-sm:hidden text-xs font-medium">{labels.cappedShort}</span>
                </>
              ) : status === 'offline' ? (
                <>
                  <RiWifiOffLine className="size-3.5 shrink-0 text-destructive" aria-hidden="true" />
                  <span className="max-sm:hidden text-xs font-medium">{labels.offlineShort}</span>
                </>
              ) : enabled ? (
                <>
                  <CountdownRing progress={ringProgress} status={status} />
                  <span className="max-sm:hidden min-w-[3.2ch] text-right font-mono text-xs font-medium tabular-nums text-foreground">
                    {formatCountdown(remaining)}
                  </span>
                  {showTriggerBackoffBadge && (
                    <span
                      data-slot="auto-refresh-backoff-badge"
                      className="max-sm:hidden rounded-full bg-warning/20 px-1.5 py-0.5 font-mono text-xs leading-none font-semibold tabular-nums text-warning-foreground"
                    >
                      {consecutiveErrors}/{safeMaxErrors}
                    </span>
                  )}
                  {showTriggerQuota && (
                    <span
                      data-slot="auto-refresh-quota"
                      className={joinClass(
                        'max-sm:hidden rounded-full px-1.5 py-0.5 font-mono text-xs leading-none tabular-nums',
                        status === 'warning'
                          ? 'bg-warning/20 font-semibold text-warning-foreground'
                          : 'bg-muted text-muted-foreground',
                      )}
                    >
                      {showQuota === 'always' ? `${count}/${safeMaxCount}` : remainingQuota}
                    </span>
                  )}
                </>
              ) : null}

              <RiArrowDownSLine
                className={joinClass(
                  'size-3.5 shrink-0 text-muted-foreground transition-transform duration-150',
                  menuOpen && 'rotate-180',
                )}
                aria-hidden="true"
              />
            </button>
          </MossTooltip>
        </Popover.Trigger>
        {popoverContent}
      </Popover.Root>
    </div>
  )
}

export interface HeaderRefreshProps {
  intervals?: readonly number[]
  defaultInterval?: number
  defaultEnabled?: boolean
  maxCount?: number
  maxConsecutiveErrors?: number
  backoffMultiplier?: number
  maxBackoffSec?: number
  requestTimeoutMs?: number
  variant?: AutoRefreshVariant
  size?: AutoRefreshSize
  storageKey?: string
  externalOffline?: boolean
  onError?: (error: unknown, meta: AutoRefreshErrorMeta) => void
  className?: string
}

/**
 * Shell header refresh slot:
 * - On live-polling routes (`mode === 'auto'`: Overview, Todos, Audit), renders the full
 *   `AutoRefreshCountdown` split capsule (`[ ⟳ | ○ 30s ▾ ]`).
 * - On low-frequency / editor routes (`mode === 'manual'`: Knowledge, Contacts, Skills),
 *   renders the unified `RefreshActionButton` wired to the same global `NavProgress` beam.
 */
export function HeaderRefresh({
  intervals = DEFAULT_REFRESH_INTERVALS,
  defaultInterval = 30,
  defaultEnabled = true,
  maxCount,
  maxConsecutiveErrors,
  backoffMultiplier,
  maxBackoffSec,
  requestTimeoutMs,
  variant = 'split',
  size = 'md',
  storageKey = 'cc-moss:auto-refresh',
  externalOffline = false,
  onError,
  className,
}: Readonly<HeaderRefreshProps> = {}) {
  const ctx = useContext(DashboardRefreshContext)
  const trigger = ctx?.trigger
  const handleAutoRefresh = useCallback(
    (opts?: { manual?: boolean }) =>
      trigger?.({ timeoutMs: requestTimeoutMs, manual: opts?.manual ?? false }),
    [trigger, requestTimeoutMs],
  )
  const handleManualOnlyRefresh = useCallback(() => {
    void trigger?.({ timeoutMs: requestTimeoutMs, manual: true })
  }, [trigger, requestTimeoutMs])

  if (!ctx || !ctx.hasHandler) return null

  if (ctx.mode === 'manual') {
    return (
      <div
        className={joinClass('flex shrink-0 items-center', className)}
        data-slot="header-refresh"
        data-mode="manual"
      >
        <RefreshActionButton
          onRefresh={handleManualOnlyRefresh}
          refreshing={ctx.refreshing}
          justDone={ctx.justDone}
          size={size}
          label={ctx.label ?? '刷新当前页'}
        />
      </div>
    )
  }

  return (
    <div
      className={joinClass('flex shrink-0 items-center', className)}
      data-slot="header-refresh"
      data-mode="auto"
    >
      <AutoRefreshCountdown
        onRefresh={handleAutoRefresh}
        refreshing={ctx.refreshing}
        justDone={ctx.justDone}
        lastRefreshedAt={ctx.lastRefreshedAtMs}
        intervals={intervals}
        defaultInterval={defaultInterval}
        defaultEnabled={defaultEnabled}
        maxCount={maxCount}
        maxConsecutiveErrors={maxConsecutiveErrors}
        backoffMultiplier={backoffMultiplier}
        maxBackoffSec={maxBackoffSec}
        requestTimeoutMs={requestTimeoutMs}
        variant={variant}
        size={size}
        storageKey={storageKey}
        externalOffline={externalOffline}
        onError={onError}
      />
    </div>
  )
}
