// @larry-ui-source: components/hooks/scroll-fade-model.ts
/**
 * Framework-free pure geometry & CSS mask-image model for scroll-edge fade indicators.
 */

export type FadeAxis = 'x' | 'y'
export type FadeEdge = 'none' | 'start' | 'end' | 'both'

/** Default gradient fade depth in pixels at each overflowing edge. */
export const FADE_PX = 24

/** Utility class that hides native scrollbars while preserving scroll interaction. */
export const HIDDEN_SCROLLBAR =
  '[scrollbar-width:none] [&::-webkit-scrollbar]:hidden'

/** Pure edge state computation for a scrollable box along one axis. */
export function fadeEdges(
  scrollPos: number,
  clientSize: number,
  scrollSize: number,
  tolerance = 1,
): FadeEdge {
  if (scrollSize <= clientSize + tolerance) return 'none'
  const atStart = scrollPos <= tolerance
  const atEnd = scrollPos + clientSize >= scrollSize - tolerance
  if (atStart && atEnd) return 'none'
  if (atStart) return 'end'
  if (atEnd) return 'start'
  return 'both'
}

/** Pure CSS mask-image string for the computed fade edge along an axis. */
export function fadeMask(
  edge: FadeEdge,
  axis: FadeAxis = 'y',
  fadePx = FADE_PX,
): string {
  if (edge === 'none') return ''
  const dir = axis === 'x' ? 'to right' : 'to bottom'
  const startStop =
    edge === 'start' || edge === 'both' ? `transparent, black ${fadePx}px` : 'black 0%'
  const endStop =
    edge === 'end' || edge === 'both'
      ? `black calc(100% - ${fadePx}px), transparent`
      : 'black 100%'
  return `linear-gradient(${dir}, ${startStop}, ${endStop})`
}
