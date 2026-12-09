/**
 * Official larry-ui View Transitions helper (CSS-First, Zero Framer Motion) with:
 * - Path-only gating (query/hash edits never trigger full-page transitions)
 * - Automatic `prefers-reduced-motion: reduce` bypass
 * - Scoped `data-vt-active` + directional `data-nav-dir` lifecycle (zero permanent stacking context)
 * - Monotonic sequence guard + safe `AbortError`/`InvalidStateError` swallowing on rapid clicks
 */

export type NavTransitionDirection = 'forward' | 'backward' | 'fade'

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

export interface ViewTransitionLike {
  ready: Promise<unknown>
  finished: Promise<unknown>
}

export interface DocumentWithViewTransition {
  startViewTransition?: (update: () => void | Promise<void>) => ViewTransitionLike
  documentElement?: HTMLElement
}

export interface RunViewTransitionOptions {
  doc?: DocumentWithViewTransition | null
  reducedMotion?: boolean
}

export type ViewTransitionOutcome = 'native' | 'reduced' | 'unsupported'

let activeTransitionSeq = 0

/**
 * Runs a DOM/state update inside `document.startViewTransition` when supported and permitted.
 * Never throws on skipped-transition `AbortError`; rethrows genuine update errors.
 */
export async function runViewTransition(
  update: () => void | Promise<void>,
  options: RunViewTransitionOptions = {},
): Promise<boolean> {
  const outcome = await runDirectionalViewTransition('fade', update, options)
  return outcome === 'native'
}

/**
 * Directional scoped View Transition for ConsoleShell `<main data-slot="page-content">`.
 * Sets `data-vt-active="true"` and `data-nav-dir` on `<html>` strictly for the transition
 * window so `<main>` never retains a permanent `view-transition-name` stacking context at rest.
 */
export async function runDirectionalViewTransition(
  direction: NavTransitionDirection,
  update: () => void | Promise<void>,
  options: RunViewTransitionOptions = {},
): Promise<ViewTransitionOutcome> {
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

  if (reduced) {
    await update()
    return 'reduced'
  }

  if (!doc || typeof doc.startViewTransition !== 'function') {
    await update()
    return 'unsupported'
  }

  const seq = ++activeTransitionSeq
  const root = doc.documentElement
  if (root) {
    root.dataset.vtActive = 'true'
    root.dataset.navDir = direction
  }

  let updateError: unknown = null
  const transition = doc.startViewTransition(async () => {
    try {
      await update()
    } catch (err) {
      updateError = err
      throw err
    }
  })

  try {
    await transition.finished
  } catch (err) {
    if (updateError !== null) throw updateError
    if (!isTransitionAbortError(err)) throw err
  } finally {
    if (root && activeTransitionSeq === seq) {
      delete root.dataset.vtActive
      delete root.dataset.navDir
    }
  }
  return 'native'
}
