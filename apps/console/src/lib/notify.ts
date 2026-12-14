import { toast } from 'sonner'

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

function buildSonnerOptions(defaultDuration: number, opts?: NotifyOptions) {
  const duration = opts?.duration ?? (opts?.action ? Infinity : defaultDuration)
  return {
    ...(opts?.id !== undefined ? { id: opts.id } : {}),
    ...(opts?.description ? { description: opts.description } : {}),
    ...(opts?.action ? { action: opts.action } : {}),
    duration,
  }
}

/**
 * Standardized larry-ui Sonner toast facade:
 * - Calibrated durations per severity (copied 2.2s, success 3.2s, info 3.6s, warning 4.8s, error 7.5s, action Infinity)
 * - In-place `loading(...) -> settle.success / settle.error` replacement via dedupe ID
 * - Consistent concise title + optional description hierarchy across every console surface
 */
export const notify = {
  success(title: string, opts?: NotifyOptions) {
    return toast.success(title, buildSonnerOptions(3200, opts))
  },

  error(title: string, opts?: NotifyOptions) {
    return toast.error(title, buildSonnerOptions(7500, opts))
  },

  warning(title: string, opts?: NotifyOptions) {
    return toast.warning(title, buildSonnerOptions(4800, opts))
  },

  info(title: string, opts?: NotifyOptions) {
    return toast.info(title, buildSonnerOptions(3600, opts))
  },

  copied(subject: string, description?: string) {
    return toast.success(`已复制 ${subject}`, buildSonnerOptions(2200, { description }))
  },

  loading(title: string, opts?: NotifyOptions) {
    const id = toast.loading(title, {
      ...(opts?.id !== undefined ? { id: opts.id } : {}),
      ...(opts?.description ? { description: opts.description } : {}),
      duration: Infinity,
    })
    return {
      id,
      settle: {
        success(doneTitle: string, doneOpts?: NotifyOptions) {
          return toast.success(doneTitle, buildSonnerOptions(3200, { ...doneOpts, id }))
        },
        warning(warnTitle: string, warnOpts?: NotifyOptions) {
          return toast.warning(warnTitle, buildSonnerOptions(4800, { ...warnOpts, id }))
        },
        info(infoTitle: string, infoOpts?: NotifyOptions) {
          return toast.info(infoTitle, buildSonnerOptions(3600, { ...infoOpts, id }))
        },
        error(errTitle: string, errOpts?: NotifyOptions) {
          return toast.error(errTitle, buildSonnerOptions(7500, { ...errOpts, id }))
        },
      },
      dismiss() {
        toast.dismiss(id)
      },
    }
  },

  dismiss(id?: string | number) {
    toast.dismiss(id)
  },
}
