// @larry-ui-source: components/hooks/use-scroll-fade.ts
import { useCallback, useRef, type Ref, type RefCallback } from 'react'
import {
  FADE_PX,
  HIDDEN_SCROLLBAR,
  fadeEdges,
  fadeMask,
  type FadeAxis,
  type FadeEdge,
} from './scroll-fade-model'

export { FADE_PX, HIDDEN_SCROLLBAR, fadeEdges, fadeMask, type FadeAxis, type FadeEdge }

export interface ScrollFadeOptions {
  axis?: FadeAxis | 'auto'
  fadePx?: number
}

function detectAxis(el: HTMLElement, requested: FadeAxis | 'auto'): FadeAxis {
  if (requested !== 'auto') return requested
  const overflowX = el.scrollWidth - el.clientWidth
  const overflowY = el.scrollHeight - el.clientHeight
  return overflowX > overflowY ? 'x' : 'y'
}

/**
 * Imperatively attaches dynamic scroll-edge fade masks to any scrollable element.
 * Sets `data-fade="none|start|end|both"` and updates `maskImage` / `webkitMaskImage`.
 */
export function attachScrollFade(
  el: HTMLElement,
  options: ScrollFadeOptions = {},
): () => void {
  const { axis: requestedAxis = 'auto', fadePx = FADE_PX } = options

  let lastAxis: FadeAxis | null = null
  let lastEdge: FadeEdge | null = null

  const update = () => {
    const axis = detectAxis(el, requestedAxis)
    const edge =
      axis === 'x'
        ? fadeEdges(el.scrollLeft, el.clientWidth, el.scrollWidth)
        : fadeEdges(el.scrollTop, el.clientHeight, el.scrollHeight)

    if (axis === lastAxis && edge === lastEdge) return
    lastAxis = axis
    lastEdge = edge

    el.dataset.fade = edge
    const mask = fadeMask(edge, axis, fadePx)
    el.style.maskImage = mask
    el.style.webkitMaskImage = mask
  }

  update()
  el.addEventListener('scroll', update, { passive: true })

  let ro: ResizeObserver | null = null
  if (typeof ResizeObserver !== 'undefined') {
    ro = new ResizeObserver(update)
    ro.observe(el)
  }

  let mo: MutationObserver | null = null
  let moRafId = 0
  const scheduleUpdate = () => {
    if (typeof requestAnimationFrame === 'undefined') {
      update()
      return
    }
    if (moRafId !== 0) return
    moRafId = requestAnimationFrame(() => {
      moRafId = 0
      update()
    })
  }
  if (typeof MutationObserver !== 'undefined') {
    mo = new MutationObserver(scheduleUpdate)
    mo.observe(el, { childList: true, subtree: true, characterData: true })
  }

  return () => {
    el.removeEventListener('scroll', update)
    if (moRafId !== 0 && typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(moRafId)
      moRafId = 0
    }
    ro?.disconnect()
    mo?.disconnect()
    el.style.maskImage = ''
    el.style.webkitMaskImage = ''
    delete el.dataset.fade
  }
}

function assignRef<T>(ref: Ref<T> | undefined, value: T | null): void {
  if (!ref) return
  if (typeof ref === 'function') {
    ref(value)
  } else {
    ;(ref as { current: T | null }).current = value
  }
}

/**
 * React callback-ref hook applying automatic 24px transparent scroll-edge fade masks.
 * Safely forwards an optional external ref and cleans up all observers on unmount.
 */
export function useScrollFade<T extends HTMLElement = HTMLDivElement>(
  forwardedRef?: Ref<T>,
  options?: ScrollFadeOptions,
): RefCallback<T> {
  const cleanupRef = useRef<(() => void) | null>(null)
  const axis = options?.axis ?? 'auto'
  const fadePx = options?.fadePx ?? FADE_PX

  return useCallback(
    (node: T | null) => {
      cleanupRef.current?.()
      cleanupRef.current = null
      assignRef(forwardedRef, node)
      if (node) {
        cleanupRef.current = attachScrollFade(node, { axis, fadePx })
      }
    },
    [axis, fadePx, forwardedRef],
  )
}
