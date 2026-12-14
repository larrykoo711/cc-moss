// @larry-ui-source: components/hooks/use-media-query.ts
import { useSyncExternalStore } from 'react'

/**
 * Breakpoint media queries strictly aligned with Tailwind v4 (`sm` = 640px, `md` = 768px, `lg` = 1024px).
 * Never use `max-width: 768px` (which conflicts with Tailwind `md:` at the exact 768px pixel).
 */
export const BREAKPOINTS = {
  compact: '(max-width: 639.98px)',
  mobile: '(max-width: 767.98px)',
  tablet: '(min-width: 768px) and (max-width: 1023.98px)',
  tabletOrBelow: '(max-width: 1023.98px)',
  coarsePointer: '(pointer: coarse)',
  fineHover: '(hover: hover) and (pointer: fine)',
  reducedMotion: '(prefers-reduced-motion: reduce)',
} as const

function subscribeMediaQuery(query: string, onChange: () => void): () => void {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return () => {}
  }
  const mql = window.matchMedia(query)
  mql.addEventListener('change', onChange)
  return () => mql.removeEventListener('change', onChange)
}

function getMediaQuerySnapshot(query: string): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false
  }
  return window.matchMedia(query).matches
}

/**
 * SSR-safe reactive CSS media query hook powered by `useSyncExternalStore`.
 * Produces zero hydration flash and zero double-render mount effects.
 */
export function useMediaQuery(query: string, serverFallback = false): boolean {
  return useSyncExternalStore(
    (onChange) => subscribeMediaQuery(query, onChange),
    () => getMediaQuerySnapshot(query),
    () => serverFallback,
  )
}

/** True on compact phone viewports (< 640px, strictly matching Tailwind `< sm`). */
export function useIsCompact(): boolean {
  return useMediaQuery(BREAKPOINTS.compact, false)
}

/** True on phones (< 768px, strictly matching Tailwind `< md`). */
export function useIsMobile(): boolean {
  return useMediaQuery(BREAKPOINTS.mobile, false)
}

/** True on iPad portrait / narrow tablet (768px - 1023.98px). */
export function useIsTablet(): boolean {
  return useMediaQuery(BREAKPOINTS.tablet, false)
}

/** True on phones and portrait tablets (< 1024px, strictly matching Tailwind `< lg`). */
export function useIsTabletOrBelow(): boolean {
  return useMediaQuery(BREAKPOINTS.tabletOrBelow, false)
}

/** True on touch-primary devices (phones and iPads) where hover is unavailable. */
export function useCoarsePointer(): boolean {
  return useMediaQuery(BREAKPOINTS.coarsePointer, false)
}

/** True when user has enabled OS-level reduced motion preference. */
export function usePrefersReducedMotion(): boolean {
  return useMediaQuery(BREAKPOINTS.reducedMotion, false)
}
