import { useSyncExternalStore } from 'react'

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

export function useMediaQuery(query: string, serverFallback = false): boolean {
  return useSyncExternalStore(
    (onChange) => subscribeMediaQuery(query, onChange),
    () => getMediaQuerySnapshot(query),
    () => serverFallback,
  )
}

export function useIsMobile(): boolean {
  return useMediaQuery(BREAKPOINTS.mobile, false)
}

export function usePrefersReducedMotion(): boolean {
  return useMediaQuery(BREAKPOINTS.reducedMotion, false)
}
