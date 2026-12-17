import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from 'react'
import { cn } from '../lib/cn'
import {
  computeOfflineProbeDelayMs,
  formatOfflineDuration,
  getFreezeTooltip,
  networkState,
  type DaemonNetworkStatus,
  type NetworkFreezeSnapshot,
} from '../lib/networkState'
import { useActionCooldown } from '../lib/useActionCooldown'

export interface NetworkFreezeContextValue extends NetworkFreezeSnapshot {
  /** Human-readable elapsed outage duration (e.g. "1m 12s"), empty when online/settling. */
  offlineDurationText: string
  /** Concise tooltip explaining why mutating controls are disabled while frozen. */
  freezeTooltip: string
  /** True while a manual network connectivity probe is in flight. */
  probing: boolean
  /** Remaining cooldown seconds for manual network probe button (0 when ready). */
  probeCooldownSec: number
  /** Rate-limited manual network reachability probe. */
  probeNetwork: () => Promise<void>
  /**
   * Guard helper for imperative handlers: returns `true` if allowed, or triggers
   * the single deduplicated calm freeze toast and returns `false` when frozen.
   */
  guardAction: (actionLabel?: string) => boolean
}

const DEFAULT_CONTEXT_VALUE: NetworkFreezeContextValue = {
  ...networkState.getSnapshot(),
  offlineDurationText: '',
  freezeTooltip: '',
  probing: false,
  probeCooldownSec: 0,
  probeNetwork: async () => {},
  guardAction: () => true,
}

const NetworkFreezeContext = createContext<NetworkFreezeContextValue>(DEFAULT_CONTEXT_VALUE)

const subscribeStore = (cb: () => void) => networkState.subscribe(cb)
const getStoreSnapshot = () => networkState.getSnapshot()

export interface NetworkProviderProps {
  /** Latest daemon network payload from `/api/v1/overview`. */
  daemonNetwork?: DaemonNetworkStatus | null
  /** Calm probe callback (typically silent `loadOverview({ silent: true })`). */
  onProbe: () => Promise<void>
  /** Called once when the freeze window (including 5s settling cooldown) finishes. */
  onUnfrozen?: () => void
  children: ReactNode
}

export function NetworkProvider({
  daemonNetwork,
  onProbe,
  onUnfrozen,
  children,
}: Readonly<NetworkProviderProps>) {
  const snapshot = useSyncExternalStore(subscribeStore, getStoreSnapshot, getStoreSnapshot)
  const [nowMs, setNowMs] = useState<number>(() => Date.now())
  const [probing, setProbing] = useState(false)
  const probeCooldown = useActionCooldown('network:manual-probe', 5)

  const onProbeRef = useRef(onProbe)
  onProbeRef.current = onProbe
  const onUnfrozenRef = useRef(onUnfrozen)
  onUnfrozenRef.current = onUnfrozen
  const probingRef = useRef(false)
  const prevFrozenRef = useRef(snapshot.isFrozen)

  // Signal (a): sync daemon overview.network into store
  useEffect(() => {
    if (daemonNetwork) {
      networkState.updateDaemonStatus(daemonNetwork)
    }
  }, [daemonNetwork])

  // Signal (b): browser navigator.onLine + online/offline window events
  useEffect(() => {
    if (typeof window === 'undefined') return
    if (typeof navigator !== 'undefined') {
      networkState.setBrowserOnline(navigator.onLine !== false)
    }

    const handleOffline = () => {
      networkState.setBrowserOnline(false)
      setNowMs(Date.now())
    }
    const handleOnline = () => {
      networkState.setBrowserOnline(true)
      setNowMs(Date.now())
      // Immediate recovery probe when browser regains connectivity
      void onProbeRef.current()
    }

    window.addEventListener('offline', handleOffline)
    window.addEventListener('online', handleOnline)
    return () => {
      window.removeEventListener('offline', handleOffline)
      window.removeEventListener('online', handleOnline)
    }
  }, [])

  // 1-second clock tick ONLY while frozen (drives offline duration + 5s settling countdown)
  useEffect(() => {
    if (!snapshot.isFrozen || typeof window === 'undefined') return
    setNowMs(Date.now())
    const timer = window.setInterval(() => {
      const now = Date.now()
      setNowMs(now)
      networkState.tick(now)
    }, 1000)
    return () => window.clearInterval(timer)
  }, [snapshot.isFrozen])

  // Calm recovery probing (5s -> 7.5s -> 10s backoff) while offline/recovering/unreachable
  const shouldCalmProbe = snapshot.isOffline || snapshot.isRecovering
  useEffect(() => {
    if (!shouldCalmProbe || typeof window === 'undefined') return
    let cancelled = false
    let attempt = 0
    let timerId: number | null = null

    const scheduleNext = () => {
      if (cancelled) return
      const delayMs = computeOfflineProbeDelayMs(attempt)
      timerId = window.setTimeout(async () => {
        if (cancelled) return
        // Skip probing if browser itself reports offline (wait for browser `online` event)
        if (typeof navigator !== 'undefined' && navigator.onLine === false) {
          scheduleNext()
          return
        }
        attempt += 1
        try {
          await onProbeRef.current()
        } catch {
          // Swallow transient probe failures; state machine tracks failures cleanly
        }
        scheduleNext()
      }, delayMs)
    }

    scheduleNext()
    return () => {
      cancelled = true
      if (timerId !== null) {
        window.clearTimeout(timerId)
      }
    }
  }, [shouldCalmProbe])

  // Notify shell once freeze window (including 5s settling cooldown) finishes
  useEffect(() => {
    const wasFrozen = prevFrozenRef.current
    prevFrozenRef.current = snapshot.isFrozen
    if (wasFrozen && !snapshot.isFrozen) {
      onUnfrozenRef.current?.()
    }
  }, [snapshot.isFrozen])

  const probeNetwork = useCallback(async () => {
    if (probingRef.current || probeCooldown.active) return
    probingRef.current = true
    setProbing(true)
    probeCooldown.trigger()
    try {
      if (typeof navigator !== 'undefined') {
        networkState.setBrowserOnline(navigator.onLine !== false)
      }
      await onProbeRef.current()
    } finally {
      probingRef.current = false
      setProbing(false)
      setNowMs(Date.now())
    }
  }, [probeCooldown])

  const guardAction = useCallback((actionLabel?: string): boolean => {
    const verdict = networkState.guardMutation(actionLabel)
    return verdict.allowed
  }, [])

  const value = useMemo<NetworkFreezeContextValue>(() => {
    const offlineDurationText = snapshot.isOffline
      ? formatOfflineDuration(snapshot.offlineSinceMs, nowMs)
      : ''
    return {
      ...snapshot,
      offlineDurationText,
      freezeTooltip: getFreezeTooltip(snapshot),
      probing,
      probeCooldownSec: probeCooldown.remainingSec,
      probeNetwork,
      guardAction,
    }
  }, [snapshot, nowMs, probing, probeCooldown.remainingSec, probeNetwork, guardAction])

  return (
    <NetworkFreezeContext.Provider value={value}>{children}</NetworkFreezeContext.Provider>
  )
}

export function useNetworkFreeze(): NetworkFreezeContextValue {
  return useContext(NetworkFreezeContext)
}

export interface FreezeActionBoundaryProps {
  /** Optional human label shown in deduplicated toast if triggered while frozen. */
  actionLabel?: string
  /** Render inline wrapper (`span`) instead of block (`div`). */
  inline?: boolean
  className?: string
  children: ReactNode | ((freeze: NetworkFreezeContextValue) => ReactNode)
}

/**
 * Declarative action freeze boundary for mutating/network-dependent control groups.
 * Exposes live freeze state via render-prop or marks the wrapper `data-network-frozen="true"`
 * and intercepts bubbling clicks while frozen with a single deduplicated calm toast.
 */
export function FreezeActionBoundary({
  actionLabel,
  inline = false,
  className,
  children,
}: Readonly<FreezeActionBoundaryProps>) {
  const freeze = useNetworkFreeze()
  const content = typeof children === 'function' ? children(freeze) : children
  const Tag = inline ? 'span' : 'div'

  return (
    <Tag
      data-slot="freeze-action-boundary"
      data-network-frozen={freeze.isFrozen ? 'true' : undefined}
      aria-disabled={freeze.isFrozen || undefined}
      onClickCapture={(e) => {
        if (!freeze.isFrozen) return
        e.preventDefault()
        e.stopPropagation()
        freeze.guardAction(actionLabel)
      }}
      className={cn(
        inline ? 'inline-flex items-center' : 'contents',
        freeze.isFrozen && 'opacity-75',
        className,
      )}
    >
      {content}
    </Tag>
  )
}
