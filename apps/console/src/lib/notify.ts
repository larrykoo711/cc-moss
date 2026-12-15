import { toast } from 'sonner'
import {
  createNotify,
  type NotifyAction,
  type NotifyOptions,
} from '../larry-ui/console/notify'

export type { NotifyAction, NotifyOptions }

const baseNotify = createNotify(toast)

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
 * Standardized larry-ui Sonner toast facade built on `createNotify`:
 * - Calibrated durations per severity (copied 2.2s, success 3s, info 3.5s, warning 4.5s, error 8s, action Infinity)
 * - In-place `loading(...) -> settle.{success,warning,info,error}` replacement via dedupe ID
 */
export const notify = {
  ...baseNotify,

  copied(subject: string, description?: string) {
    return baseNotify.success(`已复制 ${subject}`, { duration: 2200, description })
  },

  loading(title: string, opts?: NotifyOptions) {
    const handle = baseNotify.loading(title, { ...opts, duration: Infinity })
    const { id } = handle
    return {
      id,
      settle: {
        ...handle.settle,
        warning(warnTitle: string, warnOpts?: NotifyOptions) {
          return toast.warning(warnTitle, buildSonnerOptions(4500, { ...warnOpts, id }))
        },
        info(infoTitle: string, infoOpts?: NotifyOptions) {
          return toast.info(infoTitle, buildSonnerOptions(3500, { ...infoOpts, id }))
        },
      },
      dismiss: handle.dismiss,
    }
  },
}
