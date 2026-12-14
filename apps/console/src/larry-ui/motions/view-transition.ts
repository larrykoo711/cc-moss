// @larry-ui-source: components/motions/view-transition.ts
/**
 * Framework-free View Transitions helper with:
 * - Path-only gating (query/hash edits never trigger full-page transitions)
 * - Automatic `prefers-reduced-motion: reduce` bypass
 * - Safe `AbortError` / `InvalidStateError` swallowing when rapid back/forward cancels transitions
 */

export function shouldAnimatePathChange(fromUrl: string, toUrl: string): boolean {
  try {
    const a = new URL(fromUrl, 'https://example.invalid')
    const b = new URL(toUrl, 'https://example.invalid')
    return a.pathname !== b.pathname
  } catch {
    return fromUrl.split(/[?#]/)[0] !== toUrl.split(/[?#]/)[0]
  }
}

export function isTransitionAbortError(err: unknown): boolean {
  if (!err || typeof err !== 'object') return false
  const name = (err as { name?: string }).name
  const msg = String((err as { message?: string }).message ?? '')
  return (
    name === 'AbortError' ||
    name === 'InvalidStateError' ||
    /transition.*skip|view transition/i.test(msg)
  )
}

export type DirectionalTransitionType = 'larry-forward' | 'larry-back' | (string & {})

export interface ViewTransitionLike {
  ready: Promise<unknown>
  finished: Promise<unknown>
  skipTransition?: () => void
}

export interface ViewTransitionStartOptions {
  update: () => void | Promise<void>
  types?: readonly string[]
}

export interface DocumentWithViewTransition {
  activeViewTransition?: ViewTransitionLike | null
  startViewTransition?: (
    updateOrOptions: (() => void | Promise<void>) | ViewTransitionStartOptions,
  ) => ViewTransitionLike
}

export interface RunViewTransitionOptions {
  doc?: DocumentWithViewTransition | null
  reducedMotion?: boolean
  /**
   * Optional CSS View Transitions Level 2 active types (e.g. `['larry-forward']` or `['larry-back']`).
   * Pairs with `motion-surfaces.css` on-demand stage rules (`html:active-view-transition-type(...)`)
   * so no permanent `view-transition-name` stacking context lingers at rest.
   */
  types?: readonly DirectionalTransitionType[]
}

/**
 * Runs a DOM/state update inside `document.startViewTransition` when supported and permitted.
 * Supports Level 2 `{ update, types }` with automatic fallback to callback-only signatures.
 * Never throws on skipped-transition `AbortError`; rethrows genuine update errors.
 */
export async function runViewTransition(
  update: () => void | Promise<void>,
  options: RunViewTransitionOptions = {},
): Promise<boolean> {
  const doc =
    options.doc !== undefined
      ? options.doc
      : typeof document !== 'undefined'
        ? (document as unknown as DocumentWithViewTransition)
        : null

  const reduced =
    options.reducedMotion !== undefined
      ? options.reducedMotion
      : typeof window !== 'undefined' &&
        (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false)

  if (!doc || typeof doc.startViewTransition !== 'function' || reduced) {
    await update()
    return false
  }

  let updateError: unknown = null
  const wrappedUpdate = async () => {
    try {
      await update()
    } catch (err) {
      updateError = err
      throw err
    }
  }

  let transition: ViewTransitionLike
  if (options.types && options.types.length > 0) {
    try {
      transition = doc.startViewTransition({
        update: wrappedUpdate,
        types: [...options.types],
      })
    } catch (err) {
      if (err instanceof TypeError) {
        transition = doc.startViewTransition(wrappedUpdate)
      } else {
        throw err
      }
    }
  } else {
    transition = doc.startViewTransition(wrappedUpdate)
  }

  try {
    await transition.finished
  } catch (err) {
    if (updateError !== null) throw updateError
    if (!isTransitionAbortError(err)) throw err
  }
  return true
}

/**
 * Safely cancels any in-flight `document.activeViewTransition` (for example when a route loader
 * throws into a full-page `RouteError` / `<ErrorState variant="page" />` mid-transition).
 * Pre-attaches no-op rejection handlers on `.ready` and `.finished` before invoking
 * `skipTransition()` so skipped `AbortError`s never surface as unhandled rejections.
 */
export function skipActiveViewTransition(
  doc?: DocumentWithViewTransition | null,
): boolean {
  const target =
    doc !== undefined
      ? doc
      : typeof document !== 'undefined'
        ? (document as unknown as DocumentWithViewTransition)
        : null

  const active = target?.activeViewTransition
  if (!active || typeof active.skipTransition !== 'function') {
    return false
  }

  try {
    if (active.ready && typeof active.ready.catch === 'function') {
      void active.ready.catch(() => {})
    }
    if (active.finished && typeof active.finished.catch === 'function') {
      void active.finished.catch(() => {})
    }
    active.skipTransition()
    return true
  } catch {
    return false
  }
}
