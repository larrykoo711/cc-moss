// @larry-ui-source: components/console/notify.ts
/**
 * Standardized Sonner toast facade supporting:
 * - Uniform durations (error 8s so users can read actionable copy; action toasts persist until dismissed)
 * - In-place loading -> settle.success / settle.error replacement via dedupe ID
 * - Optional action buttons and promise tracking
 *
 * Pair with `<Toaster position="bottom-right" />` when `ActivityIsland` is mounted.
 */

export interface NotifyAction {
  label: string
  onClick: () => void
}

export interface NotifyOptions {
  id?: string | number
  description?: string
  duration?: number
  action?: NotifyAction
}

export interface SonnerLikeToast {
  success: (msg: string, opts?: Record<string, unknown>) => string | number
  error: (msg: string, opts?: Record<string, unknown>) => string | number
  warning: (msg: string, opts?: Record<string, unknown>) => string | number
  info: (msg: string, opts?: Record<string, unknown>) => string | number
  loading: (msg: string, opts?: Record<string, unknown>) => string | number
  dismiss: (id?: string | number) => void
  promise?: <T>(
    promise: Promise<T>,
    data: { loading: string; success: string | ((v: T) => string); error: string | ((e: unknown) => string) },
  ) => unknown
}

export interface UndoCountdownSnapshot {
  /** Whole remaining seconds rounded up for user display (e.g. 5 -> 1, 0 when expired). */
  seconds: number
  /** Normalized remaining progress fraction clamped to [0, 1]. */
  ratio: number
  /** True when the countdown has reached zero. */
  expired: boolean
}

/** Pure countdown calculation helper shared by UndoToast and unit tests. */
export function computeUndoCountdown(
  remainingMs: number,
  durationMs: number,
): UndoCountdownSnapshot {
  const safeDuration = Math.max(1, durationMs)
  const clamped = Math.max(0, Math.min(safeDuration, remainingMs))
  return {
    seconds: clamped <= 0 ? 0 : Math.ceil(clamped / 1000),
    ratio: clamped / safeDuration,
    expired: clamped <= 0,
  }
}

export function createNotify(toastImpl: SonnerLikeToast) {
  return {
    success(message: string, opts?: NotifyOptions) {
      return toastImpl.success(message, { duration: opts?.action ? Infinity : 3000, ...opts })
    },
    error(message: string, opts?: NotifyOptions) {
      return toastImpl.error(message, { duration: opts?.action ? Infinity : 8000, ...opts })
    },
    warning(message: string, opts?: NotifyOptions) {
      return toastImpl.warning(message, { duration: opts?.action ? Infinity : 4500, ...opts })
    },
    info(message: string, opts?: NotifyOptions) {
      return toastImpl.info(message, { duration: opts?.action ? Infinity : 3500, ...opts })
    },
    loading(message: string, opts?: NotifyOptions) {
      const id = toastImpl.loading(message, opts ? { ...opts } : undefined)
      return {
        id,
        settle: {
          success(doneMessage: string, doneOpts?: NotifyOptions) {
            return toastImpl.success(doneMessage, {
              id,
              duration: doneOpts?.action ? Infinity : 3000,
              ...doneOpts,
            })
          },
          error(errMessage: string, errOpts?: NotifyOptions) {
            return toastImpl.error(errMessage, {
              id,
              duration: errOpts?.action ? Infinity : 8000,
              ...errOpts,
            })
          },
        },
        dismiss() {
          toastImpl.dismiss(id)
        },
      }
    },
    promise<T>(
      promise: Promise<T>,
      labels: {
        loading: string
        success: string | ((value: T) => string)
        error: string | ((err: unknown) => string)
      },
    ) {
      if (toastImpl.promise) {
        return toastImpl.promise(promise, labels)
      }
      const handle = this.loading(labels.loading)
      return promise
        .then((val) => {
          const text = typeof labels.success === 'function' ? labels.success(val) : labels.success
          handle.settle.success(text)
          return val
        })
        .catch((err) => {
          const text = typeof labels.error === 'function' ? labels.error(err) : labels.error
          handle.settle.error(text)
          throw err
        })
    },
    dismiss(id?: string | number) {
      toastImpl.dismiss(id)
    },
  }
}
