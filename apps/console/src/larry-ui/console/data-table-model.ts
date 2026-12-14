// @larry-ui-source: components/console/data-table-model.ts
/**
 * Pure domain helpers and types for the upgraded TanStack Table v9 DataTable:
 * - 3-tier responsive breakpoints (mobile < 640 / tablet 640-859 / desktop >= 860 container width)
 * - Horizontal-scroll-first mobile view resolution with opt-in card fallback
 * - 5 efficient pagination modes x 3 footer styles (`standard` / `split` / `compact`, zero page-number buttons)
 * - Column priority visibility merging & stale-key localStorage sanitization
 * - Automatic destructive action grouping, 3-way scroll seam flags, and row roving focus
 */

export interface ColumnFilterEntry {
  id: string
  value: unknown
}

/** Order-insensitive equality check for TanStack Table `ColumnFiltersState`. */
export function sameColumnFilters(
  a: readonly ColumnFilterEntry[],
  b: readonly ColumnFilterEntry[],
): boolean {
  if (a.length !== b.length) return false
  const mapA = new Map<string, unknown>(a.map((entry) => [entry.id, entry.value]))
  for (const entry of b) {
    if (!mapA.has(entry.id)) return false
    const va = mapA.get(entry.id)
    const vb = entry.value
    if (Array.isArray(va) && Array.isArray(vb)) {
      if (va.length !== vb.length) return false
      const sortedA = [...va].map(String).sort()
      const sortedB = [...vb].map(String).sort()
      if (sortedA.some((v, idx) => v !== sortedB[idx])) return false
    } else if (!Object.is(va, vb)) {
      return false
    }
  }
  return true
}

export type DataTableDensity = 'compact' | 'default' | 'comfortable'
export type DataTableBreakpoint = 'mobile' | 'tablet' | 'desktop'
export type DataTableResponsivePriority = 'always' | 'tablet' | 'desktop'
export type DataTableMobileView = 'auto' | 'scroll' | 'cards'
export type DataTablePaginationVariant = 'standard' | 'split' | 'compact'
export type DataTableCardRole = 'title' | 'subtitle' | 'badge' | 'metric' | 'meta'

export type RowStatusTone =
  | 'neutral'
  | 'success'
  | 'warning'
  | 'danger'
  | 'muted'
  | 'archived'

export type RowStackTone = 'success' | 'warning' | 'danger' | 'muted' | 'accent'

export interface RowStackSegment {
  key: string
  label: string
  tone: RowStackTone
  hatched?: boolean
}

export interface DataTableColumnMeta {
  /** Human-readable name used in the Columns menu and mobile cards when `header` is JSX. */
  label?: string
  /** Shared horizontal alignment applied consistently to both `<th>` and `<td>`. */
  align?: 'left' | 'right' | 'center'
  /** Numeric/metric column shorthand: right-aligned monospace tabular numerals. */
  numeric?: boolean
  /** Optional header `(i)` tooltip copy (rendered with Radix Tooltip, never native title=). */
  tooltip?: string
  /** Marks instant-commit inline-edit columns with a lightning indicator. */
  immediate?: boolean
  /** Pin column to the left or right viewport edge inside the scroll container. */
  sticky?: 'left' | 'right'
  /** Responsive visibility priority: `'desktop'` hides below 860px container width, `'tablet'` hides below 640px. */
  responsivePriority?: DataTableResponsivePriority
  /** Filter-only column: never rendered in table or columns menu. */
  hidden?: boolean
  /** Cell & header extra classes (aligned with dense-table standard). */
  className?: string
  headerClassName?: string
  /** Semantic slot hint when rendering auto-synthesized mobile cards. */
  cardRole?: DataTableCardRole
  /** Exclude column from auto-synthesized mobile cards. */
  hideOnCard?: boolean
}

export interface CursorTotalState {
  status: 'pending' | 'ready' | 'timed_out' | 'busy' | 'failed'
  count?: number
  reason?: string
}

export type DataTablePaginationConfig =
  | {
      mode: 'client'
      variant?: DataTablePaginationVariant
      pageSize?: number
      pageSizeOptions?: readonly number[]
      unit?: string
    }
  | {
      mode: 'offset'
      variant?: DataTablePaginationVariant
      pageIndex: number
      pageSize: number
      total: number
      /** Display `N+` and disable Last button when backend caps total count. */
      totalIsLowerBound?: boolean
      /** Optional explicit next-page flag (allows signaling end-of-stream when `totalIsLowerBound` is true). */
      hasNext?: boolean
      /** Hide Last button for sequential keyset-backed server endpoints. */
      sequential?: boolean
      pageSizeOptions?: readonly number[]
      unit?: string
      onPageChange: (nextPageIndex: number) => void
      onPageSizeChange?: (nextPageSize: number) => void
    }
  | {
      mode: 'cursor'
      variant?: DataTablePaginationVariant
      hasPrev: boolean
      hasNext: boolean
      pageSize?: number
      pageSizeOptions?: readonly number[]
      /** Number of rows currently displayed on this cursor page. */
      pageRowCount?: number
      summary?: string
      /** Optional async total count state (e.g. background COUNT query on log streams). */
      totalState?: CursorTotalState
      unit?: string
      onPrev: () => void
      onNext: () => void
      onFirst?: () => void
      onLast?: () => void
      onPageSizeChange?: (nextPageSize: number) => void
    }
  | {
      mode: 'load-more'
      /** Initial number of visible rows (default 10 per dense-table Top-N standard). */
      initialCount?: number
      /** Rows revealed per click (default 10). */
      step?: number
      /** Optional external server total (defaults to filtered row count). */
      total?: number
      /** Controlled visible count for server-driven load-more lists. */
      visibleCount?: number
      hasMore?: boolean
      loadingMore?: boolean
      unit?: string
      onLoadMore?: () => void
      onCollapse?: () => void
    }
  | {
      mode: 'summary-only'
      total?: number
      summary?: string
      unit?: string
    }

export interface PageWindowMetrics {
  pageIndex: number
  page: number
  pageCount: number
  from: number
  to: number
  canPrev: boolean
  canNext: boolean
  canLast: boolean
  totalLabel: string
}

/**
 * Resolve 3-tier responsive breakpoint from table container width:
 * - `desktop`: `>= 860px` (covers >= 1180px desktop screens even inside sidebar + card padding)
 * - `tablet`: `640px - 859px` (covers 768px - 1024px iPad viewports & preview frames)
 * - `mobile`: `< 640px` (covers phones & narrow drawers/split panes)
 */
export function resolveTableBreakpoint(widthPx: number): DataTableBreakpoint {
  if (!Number.isFinite(widthPx) || widthPx >= 860) return 'desktop'
  if (widthPx >= 640) return 'tablet'
  return 'mobile'
}

/**
 * Resolve effective mobile layout mode:
 * - Desktop / Tablet always render `'table'`.
 * - Mobile defaults to horizontal-scroll table (`'scroll'`) unless `renderMobileCard` is provided
 *   or `mobileView="cards"` is explicitly requested.
 */
export function resolveEffectiveMobileView(options: {
  breakpoint: DataTableBreakpoint
  mobileView: DataTableMobileView
  hasRenderMobileCard: boolean
}): 'table' | 'scroll' | 'cards' {
  if (options.breakpoint !== 'mobile') return 'table'
  if (options.mobileView === 'cards') return 'cards'
  if (options.mobileView === 'scroll') return 'scroll'
  return options.hasRenderMobileCard ? 'cards' : 'scroll'
}

/** Compute normalized page range, total count display, and navigation guards. */
export function computePageWindow(options: {
  pageIndex: number
  pageSize: number
  total: number
  totalIsLowerBound?: boolean
  sequential?: boolean
  hasNext?: boolean
}): PageWindowMetrics {
  const safeSize = Math.max(1, Math.floor(options.pageSize))
  const safeTotal = Math.max(0, Math.floor(options.total))
  const pageCount = Math.max(1, Math.ceil(safeTotal / safeSize))
  const normalizedIdx = Math.max(0, Math.floor(options.pageIndex))
  const clampedIdx =
    safeTotal === 0
      ? 0
      : options.totalIsLowerBound
        ? normalizedIdx
        : Math.min(normalizedIdx, pageCount - 1)
  const page = clampedIdx + 1
  const from = safeTotal === 0 ? 0 : clampedIdx * safeSize + 1
  const to =
    safeTotal === 0
      ? 0
      : options.totalIsLowerBound
        ? options.hasNext === false && from <= safeTotal
          ? Math.min(page * safeSize, safeTotal)
          : page * safeSize
        : Math.min(page * safeSize, safeTotal)
  const canPrev = clampedIdx > 0
  const canNext =
    typeof options.hasNext === 'boolean'
      ? safeTotal > 0 && options.hasNext
      : options.totalIsLowerBound
        ? safeTotal > 0
        : clampedIdx < pageCount - 1
  const canLast =
    !options.sequential &&
    !options.totalIsLowerBound &&
    canNext &&
    clampedIdx < pageCount - 1
  const totalLabel =
    options.totalIsLowerBound && safeTotal > 0
      ? `${safeTotal.toLocaleString()}+`
      : safeTotal.toLocaleString()

  return {
    pageIndex: clampedIdx,
    page,
    pageCount,
    from,
    to,
    canPrev,
    canNext,
    canLast,
    totalLabel,
  }
}

/** Format page count denominator for pagination indicators (handles `0` and lower-bound `N+`). */
export function formatPageCountLabel(options: {
  page: number
  pageCount: number
  total: number
  totalIsLowerBound?: boolean
}): string {
  const safeTotal = Math.max(0, Math.floor(options.total))
  if (safeTotal === 0) return '0'
  if (options.totalIsLowerBound) {
    return `${Math.max(options.pageCount, options.page)}+`
  }
  return String(options.pageCount)
}

/** Validate persisted column visibility against live column IDs so schema renames never corrupt state. */
export function sanitizeColumnVisibility(
  stored: Record<string, unknown> | null | undefined,
  validColumnIds: readonly string[],
): Record<string, boolean> {
  if (!stored || typeof stored !== 'object') return {}
  const validSet = new Set(validColumnIds)
  const clean: Record<string, boolean> = {}
  for (const [key, val] of Object.entries(stored)) {
    if (validSet.has(key) && typeof val === 'boolean') {
      clean[key] = val
    }
  }
  return clean
}

export interface ColumnVisibilityRuleInput {
  id: string
  hidden?: boolean
  responsivePriority?: DataTableResponsivePriority
}

/**
 * Layer forced-hidden filter columns, responsive breakpoint priorities, and explicit user overrides.
 * Returns the merged visibility map plus how many columns were auto-hidden by the current breakpoint.
 */
export function resolveEffectiveColumnVisibility(options: {
  columns: readonly ColumnVisibilityRuleInput[]
  userVisibility: Readonly<Record<string, boolean>>
  breakpoint: DataTableBreakpoint
}): { visibility: Record<string, boolean>; autoHiddenCount: number } {
  const visibility: Record<string, boolean> = {}
  let autoHiddenCount = 0

  for (const col of options.columns) {
    if (col.hidden) {
      visibility[col.id] = false
      continue
    }

    const explicit = options.userVisibility[col.id]
    if (typeof explicit === 'boolean') {
      visibility[col.id] = explicit
      continue
    }

    const priority = col.responsivePriority ?? 'always'
    const autoHidden =
      (options.breakpoint === 'tablet' && priority === 'desktop') ||
      (options.breakpoint === 'mobile' && (priority === 'desktop' || priority === 'tablet'))

    if (autoHidden) {
      visibility[col.id] = false
      autoHiddenCount += 1
    } else {
      visibility[col.id] = true
    }
  }

  return { visibility, autoHiddenCount }
}

/** Compute dynamic 4-way scroll seam shadow/fade flags (top header, bottom fade, left pinned, right pinned). */
export function computeScrollSeams(metrics: {
  scrollTop: number
  scrollLeft: number
  scrollWidth: number
  clientWidth: number
  scrollHeight?: number
  clientHeight?: number
}): { top: boolean; bottom: boolean; left: boolean; right: boolean } {
  const maxScrollLeft = Math.max(0, metrics.scrollWidth - metrics.clientWidth)
  const maxScrollTop =
    metrics.scrollHeight !== undefined && metrics.clientHeight !== undefined
      ? Math.max(0, metrics.scrollHeight - metrics.clientHeight)
      : 0
  return {
    top: metrics.scrollTop > 2,
    bottom: maxScrollTop > 2 && metrics.scrollTop < maxScrollTop - 2,
    left: metrics.scrollLeft > 2,
    right: maxScrollLeft > 2 && metrics.scrollLeft < maxScrollLeft - 2,
  }
}

/** Determine whether active filters diverge from baseline defaults (separates empty vs filtered-empty). */
export function isTableFiltered(options: {
  globalFilter?: string
  columnFilters?: readonly ColumnFilterEntry[]
  defaultColumnFilters?: readonly ColumnFilterEntry[]
  activeFilterCount?: number
}): boolean {
  if ((options.globalFilter ?? '').trim().length > 0) return true
  if ((options.activeFilterCount ?? 0) > 0) return true
  return !sameColumnFilters(options.columnFilters ?? [], options.defaultColumnFilters ?? [])
}

/** Normalize row actions: automatically inserts a separator before the first destructive item. */
export function resolveActionEntries<T extends { destructive?: boolean; separatorBefore?: boolean }>(
  actions: readonly T[],
): Array<{ action: T; separatorBefore: boolean }> {
  return actions.map((action, idx) => ({
    action,
    separatorBefore:
      Boolean(action.separatorBefore) ||
      (idx > 0 && Boolean(action.destructive) && !actions[idx - 1]?.destructive),
  }))
}

/** Roving keyboard focus index helper for clickable table rows. */
export function nextRowRovingIndex(
  key: string,
  currentIndex: number,
  rowCount: number,
): number | null {
  if (rowCount <= 0) return null
  if (key === 'ArrowDown') return Math.min(rowCount - 1, currentIndex + 1)
  if (key === 'ArrowUp') return Math.max(0, currentIndex - 1)
  if (key === 'Home') return 0
  if (key === 'End') return rowCount - 1
  return null
}
