// @larry-ui-source: components/console/drawer-standards.ts
/**
 * Unified right-hand drawer width tiers and left-aligned footer contract for Console apps.
 *
 * - `form`   (576px): single-column FormSheets (UUID / email / secret inputs without clipping)
 * - `detail` (672px): structured DetailSheets & StepSheets (KPI strips, previews, metadata cards)
 * - `table`  (920px): wide drawers embedding a TanStack DataTable or dual-pane transfer picker
 *
 * Mobile (< 640px) always expands to full viewport width (`w-full max-w-full`) and uses
 * dynamic viewport height (`h-dvh`) so iOS Safari's collapsible bottom toolbar never hides the footer.
 *
 * Footer alignment rule (Right-Side Drawers):
 * - Confirmation actions are strictly **left-aligned** (`justify-start`, aligned with form inputs)
 *   in F-pattern priority order: `[Primary CTA] [Prev (optional)] [Cancel]`.
 * - Optional inline error or auxiliary hint occupies the trailing right slot (`ml-auto`).
 */
export const DRAWER_WIDTH = {
  form: 'sm:max-w-xl',
  detail: 'sm:max-w-2xl',
  table: 'sm:max-w-[920px]',
} as const

export type DrawerWidthTier = keyof typeof DRAWER_WIDTH

/** Base surface classes for right-hand SheetContent with full mobile safe-height support. */
export const DRAWER_SURFACE_CLASS = 'w-full max-w-full h-dvh gap-0 p-0'

/** Footer padding preserving iOS home-indicator safe area on mobile. */
export const DRAWER_FOOTER_SAFE_CLASS =
  'pb-[max(0.75rem,env(safe-area-inset-bottom))]'

/**
 * Standard left-aligned right-side drawer footer container (`[Primary CTA] [Secondary] [Cancel]` on the left,
 * optional error/meta pushed right via `ml-auto`).
 */
export const DRAWER_FOOTER_CLASS =
  'bg-muted/40 mt-0 flex shrink-0 flex-row flex-wrap items-center justify-start gap-2 border-t border-border px-4 py-3 sm:px-5 pb-[max(0.75rem,env(safe-area-inset-bottom))]'
