// @larry-ui-source: components/console/data-table.tsx
/**
 * Flagship TanStack Table v9 DataTable for LarryUI Console & Portal Apps:
 * - Tree-shaken v9 `tableFeatures` (`useTable`, `createDataTableColumns`, `table.FlexRender`)
 * - Filter area: above-card `viewTabs`, IME-safe debounced search, single-row mobile scroll rail,
 *   removable active filter chips, mobile filter drawer sheet, and `ViewOptions` with column reset
 * - Header area: single-row `stickyHeader` + 3-way dynamic scroll seam shadows, left/right column
 *   pinning, typed `DataTableColumnMeta`, and multi-sort / manual server sort
 * - Rows & Actions: `rowSelection` + contextual bulk action bar, `selectedRowId` + roving keyboard
 *   navigation, `rowStatus` tint, 4px `rowStack` gate bar, `rowLeading`, `renderExpandedRow`,
 *   sticky `<tfoot>` summary row, `disabledReason` Radix tooltip, `quickActions`, and sticky right `...`
 * - Footer: 5 efficient pagination modes (`client` / `offset` / `cursor` / `load-more` / `summary-only`)
 *   x 3 footer styles (`standard` default / bilateral `split` for narrow screens / `compact`), zero
 *   inefficient page-number button arrays
 * - Responsive Pad (640-859px container) & Mobile (<640px container): scroll-first mobile default
 *   with opt-in / custom touch card view, bilateral pagination, and >=40px coarse-pointer hits
 */

import {
  columnFilteringFeature,
  columnVisibilityFeature,
  createColumnHelper,
  createExpandedRowModel,
  createFilteredRowModel,
  createPaginatedRowModel,
  createSortedRowModel,
  filterFn_arrIncludesAll,
  filterFn_arrIncludesSome,
  filterFn_equalsString,
  filterFn_inNumberRange,
  filterFn_includesString,
  globalFilteringFeature,
  metaHelper,
  rowExpandingFeature,
  rowPaginationFeature,
  rowSelectionFeature,
  rowSortingFeature,
  sortFn_alphanumeric,
  sortFn_basic,
  sortFn_datetime,
  sortFn_text,
  tableFeatures,
  useTable,
  type Column,
  type ColumnDef,
  type ColumnFiltersState,
  type ColumnVisibilityState,
  type ExpandedState,
  type OnChangeFn,
  type PaginationState,
  type Row,
  type RowData,
  type RowSelectionState,
  type SortingState,
} from '@tanstack/react-table'
import {
  RiArrowDownSLine,
  RiArrowRightSLine,
  RiArrowUpDownLine,
  RiArrowUpSLine,
  RiCheckLine,
  RiCloseLine,
  RiErrorWarningLine,
  RiEyeLine,
  RiFilter3Line,
  RiFlashlightFill,
  RiInboxLine,
  RiInformationLine,
  RiLayoutRowLine,
  RiMore2Fill,
  RiRefreshLine,
  RiRestartLine,
  RiSearchLine,
} from '@remixicon/react'
import { Dialog, DropdownMenu, Tooltip } from 'radix-ui'
import {
  Fragment,
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from 'react'
import { isComposingKey } from '../hooks/use-composed-input'
import { usePersistentState } from '../hooks/use-persistent-state'
import { useScrollFade } from '../hooks/use-scroll-fade'
import {
  computeScrollSeams,
  isTableFiltered,
  nextRowRovingIndex,
  resolveActionEntries,
  resolveEffectiveColumnVisibility,
  resolveEffectiveMobileView,
  resolveTableBreakpoint,
  sanitizeColumnVisibility,
  type ColumnVisibilityRuleInput,
  type DataTableBreakpoint,
  type DataTableColumnMeta,
  type DataTableDensity,
  type DataTableMobileView,
  type DataTablePaginationConfig,
  type RowStackSegment,
  type RowStackTone,
  type RowStatusTone,
} from './data-table-model'
import {
  DataTableCursorFooter,
  DataTableLoadMoreFooter,
  DataTableSequentialFooter,
  DataTableSummaryFooter,
} from './data-table-pagination'

export * from './data-table-model'
export * from './data-table-pagination'

/** Dense metric/spec column padding constant aligned with dense-table standard. */
export const DENSE = 'px-1.5'

/** Registered TanStack Table v9 feature bundle powering every LarryUI DataTable. */
export const dataTableFeatureSet = tableFeatures({
  rowSortingFeature,
  columnFilteringFeature,
  globalFilteringFeature,
  columnVisibilityFeature,
  rowSelectionFeature,
  rowExpandingFeature,
  rowPaginationFeature,
  sortedRowModel: createSortedRowModel(),
  filteredRowModel: createFilteredRowModel(),
  expandedRowModel: createExpandedRowModel(),
  paginatedRowModel: createPaginatedRowModel(),
  sortFns: {
    alphanumeric: sortFn_alphanumeric,
    text: sortFn_text,
    datetime: sortFn_datetime,
    basic: sortFn_basic,
  },
  filterFns: {
    includesString: filterFn_includesString,
    arrIncludesSome: filterFn_arrIncludesSome,
    arrIncludesAll: filterFn_arrIncludesAll,
    equalsString: filterFn_equalsString,
    inNumberRange: filterFn_inNumberRange,
  },
  columnMeta: metaHelper<DataTableColumnMeta>(),
})

export type DataTableFeatureSet = typeof dataTableFeatureSet
export type VisibilityState = ColumnVisibilityState
export type {
  ColumnFiltersState,
  ColumnVisibilityState,
  ExpandedState,
  PaginationState,
  RowSelectionState,
  SortingState,
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type DataTableColumnDef<TData extends RowData, TValue = any> = ColumnDef<
  DataTableFeatureSet,
  TData,
  TValue
>

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type DataTableColumns<TData extends RowData> = ColumnDef<DataTableFeatureSet, TData, any>[]

export type DataTableColumn<TData extends RowData, TValue = unknown> = Column<
  DataTableFeatureSet,
  TData,
  TValue
>

/** Typed TanStack Table v9 column helper pre-bound to LarryUI's feature set & `DataTableColumnMeta`. */
export function createDataTableColumns<TData extends RowData>() {
  return createColumnHelper<DataTableFeatureSet, TData>()
}

export interface RowAction {
  key: string
  label: string
  icon?: ReactNode
  destructive?: boolean
  disabled?: boolean
  /** Reason surfaced in a Radix Tooltip when disabled so greyed items are never dead ends. */
  disabledReason?: string
  separatorBefore?: boolean
  onSelect: () => void
}

export interface QuickRowAction {
  key: string
  label: string
  icon: ReactNode
  disabled?: boolean
  onSelect: () => void
}

export interface DataTableBulkAction<TData> {
  key: string
  label: string
  icon?: ReactNode
  destructive?: boolean
  disabled?: boolean
  onSelect: (selectedRows: TData[]) => void
}

export interface DataTableFilterChip {
  key: string
  label: string
  value: string
  onRemove: () => void
}

export interface DataTableSearchConfig {
  placeholder?: string
  ariaLabel?: string
  /** Controlled search query; when omitted, binds directly to TanStack `globalFilter`. */
  value?: string
  onChange?: (next: string) => void
  debounceMs?: number
  className?: string
}

export interface DataTableProps<TData extends RowData> {
  data: readonly TData[]
  columns: DataTableColumns<TData>
  getRowId?: (row: TData, index: number) => string
  /** Persist density & validated column visibility under `larry-ui.table.<persistKey>.*`. */
  persistKey?: string
  /** Controlled row density override (use with `onDensityChange` to avoid remounting). */
  density?: DataTableDensity
  onDensityChange?: (next: DataTableDensity) => void
  defaultDensity?: DataTableDensity
  showDensityToggle?: boolean
  showColumnToggle?: boolean
  /** Independent view/status tabs row rendered above the table card (horizontal-scroll safe). */
  viewTabs?: ReactNode
  /** Built-in IME-safe debounced search input inside the toolbar. */
  search?: DataTableSearchConfig
  toolbarStart?: ReactNode
  toolbarEnd?: ReactNode
  /** Removable active filter chips strip displayed beneath the toolbar. */
  activeFilters?: readonly DataTableFilterChip[]
  /** Optional mobile filter drawer content triggered by a touch button below 640px container width. */
  mobileFilterContent?: ReactNode
  /** Active filter badge count for the mobile filter button & filtered-empty detection. */
  activeFilterCount?: number
  /** Callback for the toolbar / filtered-empty / mobile-sheet Reset Filters button. */
  onResetFilters?: () => void
  /** Controlled / initial TanStack sorting state. */
  sorting?: SortingState
  onSortingChange?: OnChangeFn<SortingState>
  initialSorting?: SortingState
  manualSorting?: boolean
  enableSortingRemoval?: boolean
  /** Controlled / initial TanStack column filters & global filter state. */
  columnFilters?: ColumnFiltersState
  onColumnFiltersChange?: OnChangeFn<ColumnFiltersState>
  defaultColumnFilters?: ColumnFiltersState
  globalFilter?: string
  onGlobalFilterChange?: OnChangeFn<string>
  manualFiltering?: boolean
  /** Controlled / initial column visibility. */
  columnVisibility?: ColumnVisibilityState
  onColumnVisibilityChange?: OnChangeFn<ColumnVisibilityState>
  initialColumnVisibility?: ColumnVisibilityState
  /** Opt-in TanStack row selection checkboxes & contextual bulk action bar. */
  enableRowSelection?: boolean | ((row: Row<DataTableFeatureSet, TData>) => boolean)
  rowSelection?: RowSelectionState
  onRowSelectionChange?: OnChangeFn<RowSelectionState>
  bulkActions?: readonly DataTableBulkAction<TData>[]
  /** Active drawer/detail row highlight (`data-state="selected"`). */
  selectedRowId?: string | null
  /** Whole-row semantic tinting driven by lifecycle or runtime state. */
  rowStatus?: (row: TData) => RowStatusTone | undefined
  /** Optional 4px left-edge stacked routing/lifecycle gate bar on the first cell. */
  rowStack?: (row: TData) => readonly RowStackSegment[] | undefined
  /** Optional leading icon/glyph slot prepended before column 0 (e.g. log type icon). */
  rowLeading?: (row: TData) => ReactNode
  /** Optional 1-2 high-frequency inline micro actions (hover-reveal on desktop, always visible on touch). */
  quickActions?: (row: TData) => readonly QuickRowAction[]
  /** Optional collapsed "..." row actions menu. */
  rowActions?: (row: TData) => readonly RowAction[]
  rowActionsLabel?: string
  /** Keep the trailing actions column pinned to the right edge on wide tables (default `true`). */
  pinActionsRight?: boolean
  /** Expandable inline detail drawer row. */
  renderExpandedRow?: (row: TData) => ReactNode
  onRowClick?: (row: TData) => void
  rowClassName?: (row: TData) => string | undefined
  /**
   * Sticky table header & vertical scroll container strategy:
   * - `'page'` (default): grows naturally with the outer page scroll.
   * - `'table'`: caps table body height (`maxHeight ?? '540px'`) with internal vertical scroll & sticky header.
   * - `'fill'`: fills the remaining height of a flex parent (pair with `ConsoleShell contentScroll="locked"`)
   *   so toolbar stays pinned at top, table body scrolls independently with a real sticky header, and
   *   pagination stays anchored flush to the bottom (falls back naturally to page flow on `<640px` mobile).
   */
  stickyHeader?: boolean
  scrollMode?: 'table' | 'page' | 'fill'
  /** Optional max height CSS value (e.g. `'520px'` or `'60vh'`) applied at `>=640px` container width (`scrollMode="table"` defaults to `'540px'`). */
  maxHeight?: string
  /** Remove outer card border/radius when nested inside an existing card shell. */
  bare?: boolean
  /**
   * Mobile (`<640px` container width) display mode:
   * - `'auto'` (default): horizontal-scroll table first; switches to cards automatically when `renderMobileCard` is provided.
   * - `'scroll'`: force horizontal-scroll table with auto-hidden secondary columns & un-stuck col 0.
   * - `'cards'`: render structured touch-friendly mobile cards (custom via `renderMobileCard` or auto-synthesized).
   */
  mobileView?: DataTableMobileView
  /** Optional custom mobile card renderer. */
  renderMobileCard?: (row: TData, helpers: {
    selected: boolean
    expanded: boolean
    toggleSelected: () => void
    toggleExpanded: () => void
    actionsMenu: ReactNode
  }) => ReactNode
  /** Pagination / footer config (5 modes x 3 visual variants). */
  pagination?: DataTablePaginationConfig
  /** Optional custom trailing slot inside summary footer. */
  footerEnd?: ReactNode
  loading?: boolean
  loadingRows?: number
  refreshing?: boolean
  error?: string | null
  onRetry?: () => void
  emptyTitle?: string
  emptyDescription?: string
  emptyAction?: ReactNode
  filteredEmptyTitle?: string
  filteredEmptyDescription?: string
  className?: string
  tableClassName?: string
  ariaLabel?: string
  locale?: 'zh' | 'en'
}

const DENSITY_ROW_HEIGHT: Record<DataTableDensity, string> = {
  compact: 'h-8 py-1 text-xs',
  default: 'h-10 py-1.5 text-[13px]',
  comfortable: 'h-12 py-2.5 text-[13px]',
}

const DENSITY_LABELS_ZH: Record<DataTableDensity, string> = {
  compact: '紧凑 (32px)',
  default: '标准 (40px)',
  comfortable: '宽松 (48px)',
}

const DENSITY_LABELS_EN: Record<DataTableDensity, string> = {
  compact: 'Compact (32px)',
  default: 'Default (40px)',
  comfortable: 'Comfortable (48px)',
}

const ROW_STATUS_TEXT_CLASSES: Record<RowStatusTone, string> = {
  neutral: '',
  success: '',
  warning: 'text-foreground',
  danger: 'text-foreground',
  muted: 'text-muted-foreground [&_svg]:opacity-70',
  archived:
    'text-muted-foreground line-through decoration-muted-foreground/45 [&_svg]:opacity-60',
}

const ROW_STATUS_BG_CLASSES: Record<RowStatusTone, string> = {
  neutral: 'hover:bg-accent/85',
  success: 'hover:bg-accent/85',
  warning: 'bg-warning-bg/75 hover:bg-warning-bg',
  danger: 'bg-destructive/[0.06] hover:bg-destructive/[0.1]',
  muted: 'bg-muted/35 hover:bg-muted/60',
  archived: 'bg-muted/55 hover:bg-muted/75',
}

const SELECTED_ROW_BG_CLASS = 'bg-brand-accent-bg/65 hover:bg-brand-accent-bg'
const SELECTED_CARD_BG_CLASS = 'bg-brand-accent-bg/60'

// Opaque `var(--card)` base with layered `linear-gradient(tint, tint)` guarantees alpha === 1
// across all 10 skins in Light & Dark while matching row tint and hover colors identically.
const STICKY_SURFACE_BASE =
  'bg-card [background-image:linear-gradient(var(--larry-sticky-tint,transparent),var(--larry-sticky-tint,transparent))] group-hover:[background-image:linear-gradient(var(--larry-sticky-hover-tint,var(--larry-sticky-tint,transparent)),var(--larry-sticky-hover-tint,var(--larry-sticky-tint,transparent)))]'

const SELECTED_STICKY_TINT = {
  tint: 'color-mix(in srgb, var(--brand-accent-bg) 65%, transparent)',
  hoverTint: 'var(--brand-accent-bg)',
} as const

const ROW_STATUS_STICKY_TINTS: Record<RowStatusTone, { tint: string; hoverTint: string }> = {
  neutral: {
    tint: 'transparent',
    hoverTint: 'color-mix(in srgb, var(--accent) 85%, transparent)',
  },
  success: {
    tint: 'transparent',
    hoverTint: 'color-mix(in srgb, var(--accent) 85%, transparent)',
  },
  warning: {
    tint: 'color-mix(in srgb, var(--warning-bg) 75%, transparent)',
    hoverTint: 'var(--warning-bg)',
  },
  danger: {
    tint: 'color-mix(in srgb, var(--destructive) 6%, transparent)',
    hoverTint: 'color-mix(in srgb, var(--destructive) 10%, transparent)',
  },
  muted: {
    tint: 'color-mix(in srgb, var(--muted) 35%, transparent)',
    hoverTint: 'color-mix(in srgb, var(--muted) 60%, transparent)',
  },
  archived: {
    tint: 'color-mix(in srgb, var(--muted) 55%, transparent)',
    hoverTint: 'color-mix(in srgb, var(--muted) 75%, transparent)',
  },
}

const ROW_MARKER_DOT_CLASSES: Record<RowStatusTone, string> = {
  neutral: 'bg-muted-foreground/60',
  success: 'bg-success',
  warning: 'bg-warning',
  danger: 'bg-destructive',
  muted: 'bg-muted-foreground/45',
  archived: 'bg-muted-foreground/45',
}

const ROW_MARKER_ICON_CLASSES: Record<RowStatusTone, string> = {
  neutral: 'text-muted-foreground',
  success: 'text-success',
  warning: 'text-warning',
  danger: 'text-destructive',
  muted: 'text-muted-foreground/75',
  archived: 'text-muted-foreground/70',
}

const STACK_TONE_CLASSES: Record<RowStackTone, string> = {
  success: 'bg-success',
  warning: 'bg-gold-700',
  danger: 'bg-destructive',
  muted: 'bg-muted-foreground/45',
  accent: 'bg-brand-accent',
}

const TABLE_HEADER_BG =
  'bg-card [background-image:linear-gradient(color-mix(in_srgb,var(--muted)_48%,transparent),color-mix(in_srgb,var(--muted)_48%,transparent))]'

const DataTableTooltipContext = createContext(false)
const DataTableRowInteractiveContext = createContext(false)

function MaybeTooltipProvider({ children }: Readonly<{ children: ReactNode }>) {
  const hasParentProvider = useContext(DataTableTooltipContext)
  if (hasParentProvider) return <>{children}</>
  return (
    <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
      {children}
    </Tooltip.Provider>
  )
}
const INNER_TOP_RADIUS =
  'rounded-t-[calc(max(0px,var(--radius-card,var(--r-card,12px))-1px))]'
const INNER_BOTTOM_RADIUS =
  'rounded-b-[calc(max(0px,var(--radius-card,var(--r-card,12px))-1px))]'
const INNER_TL_RADIUS =
  'rounded-tl-[calc(max(0px,var(--radius-card,var(--r-card,12px))-1px))]'
const INNER_TR_RADIUS =
  'rounded-tr-[calc(max(0px,var(--radius-card,var(--r-card,12px))-1px))]'
const INNER_BL_RADIUS =
  'rounded-bl-[calc(max(0px,var(--radius-card,var(--r-card,12px))-1px))]'
const INNER_BR_RADIUS =
  'rounded-br-[calc(max(0px,var(--radius-card,var(--r-card,12px))-1px))]'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function getLeafColumnId<TData extends RowData>(col: DataTableColumnDef<TData>): string {
  if ('id' in col && typeof col.id === 'string' && col.id) return col.id
  if ('accessorKey' in col && typeof col.accessorKey === 'string') return col.accessorKey
  return ''
}

function collectLeafColumnRules<TData extends RowData>(
  cols: readonly DataTableColumnDef<TData>[],
  out: ColumnVisibilityRuleInput[] = [],
): ColumnVisibilityRuleInput[] {
  for (const col of cols) {
    if ('columns' in col && Array.isArray(col.columns)) {
      collectLeafColumnRules(col.columns as readonly DataTableColumnDef<TData>[], out)
      continue
    }
    const id = getLeafColumnId(col)
    if (!id) continue
    out.push({
      id,
      hidden: col.meta?.hidden,
      responsivePriority: col.meta?.responsivePriority,
    })
  }
  return out
}

function alignClass(align: 'left' | 'right' | 'center'): string {
  if (align === 'right') return 'text-right'
  if (align === 'center') return 'text-center'
  return 'text-left'
}

/**
 * Canonical row-leading status dot or icon paired with whole-row `rowStatus` styling.
 * Replaces standalone "Status" table columns per LarryUI dense-table standard.
 */
export function DataTableRowStatusMarker({
  tone = 'neutral',
  icon,
  label,
  pulse = false,
  className,
}: Readonly<{
  tone?: RowStatusTone
  /** Optional semantic glyph replacing the default 8px status dot. */
  icon?: ReactNode
  /** Accessible status summary; when set, surfaced via a 450ms Radix Tooltip on hover. */
  label?: string
  /** Subtle live pulse ring for active warning/in-progress states. */
  pulse?: boolean
  className?: string
}>) {
  const inTableRow = useContext(DataTableRowInteractiveContext)
  const focusableStandalone = Boolean(label) && !inTableRow

  const glyph = icon ? (
    <span
      data-slot="row-status-marker"
      data-tone={tone}
      role={focusableStandalone ? 'img' : undefined}
      aria-label={focusableStandalone ? label : undefined}
      aria-hidden={focusableStandalone ? undefined : true}
      tabIndex={focusableStandalone ? 0 : undefined}
      onClick={label ? (e) => e.stopPropagation() : undefined}
      className={joinClass(
        'inline-flex size-4 shrink-0 items-center justify-center rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-ring/50',
        label && 'cursor-help',
        ROW_MARKER_ICON_CLASSES[tone],
        className,
      )}
    >
      {icon}
    </span>
  ) : (
    <span
      data-slot="row-status-marker"
      data-tone={tone}
      role={focusableStandalone ? 'img' : undefined}
      aria-label={focusableStandalone ? label : undefined}
      aria-hidden={focusableStandalone ? undefined : true}
      tabIndex={focusableStandalone ? 0 : undefined}
      onClick={label ? (e) => e.stopPropagation() : undefined}
      className={joinClass(
        'relative inline-flex size-3.5 shrink-0 items-center justify-center rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring/50',
        label && 'cursor-help',
        className,
      )}
    >
      {pulse && (
        <span
          aria-hidden="true"
          className={joinClass(
            'absolute size-2.5 animate-ping rounded-full opacity-45 motion-reduce:hidden',
            ROW_MARKER_DOT_CLASSES[tone],
          )}
        />
      )}
      <span
        aria-hidden="true"
        className={joinClass('relative size-2 rounded-full', ROW_MARKER_DOT_CLASSES[tone])}
      />
    </span>
  )

  if (!label) return glyph

  return (
    <MaybeTooltipProvider>
      <Tooltip.Root>
        <Tooltip.Trigger asChild>{glyph}</Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content
            side="top"
            sideOffset={6}
            className="console-popover-surface z-50 max-w-xs rounded-lg border border-border bg-popover px-2.5 py-1.5 text-[11px] font-normal text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
          >
            {label}
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
      {inTableRow && <span className="sr-only">{label}</span>}
    </MaybeTooltipProvider>
  )
}

function RowCheckbox({
  checked,
  indeterminate = false,
  disabled = false,
  ariaLabel,
  onChange,
}: Readonly<{
  checked: boolean
  indeterminate?: boolean
  disabled?: boolean
  ariaLabel: string
  onChange: () => void
}>) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked ? true : indeterminate ? 'mixed' : false}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation()
        onChange()
      }}
      className={joinClass(
        'inline-flex size-4 cursor-pointer items-center justify-center rounded-[4px] border outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-40',
        checked || indeterminate
          ? 'border-primary bg-primary text-primary-foreground'
          : 'border-input bg-card enabled:hover:border-foreground/50',
      )}
    >
      {checked ? (
        <RiCheckLine className="size-3" aria-hidden="true" />
      ) : indeterminate ? (
        <span className="h-0.5 w-2 rounded-full bg-current" aria-hidden="true" />
      ) : null}
    </button>
  )
}

export function DataTableColumnHeader<TData extends RowData, TValue>({
  column,
  title,
  align,
  tooltip,
  immediate,
  className,
}: Readonly<{
  column: DataTableColumn<TData, TValue>
  title: string
  align?: 'left' | 'right' | 'center'
  tooltip?: string
  immediate?: boolean
  className?: string
}>) {
  const meta = column.columnDef.meta
  const resolvedAlign = align ?? meta?.align ?? (meta?.numeric ? 'right' : 'left')
  const resolvedTooltip = tooltip ?? meta?.tooltip
  const resolvedImmediate = immediate ?? meta?.immediate
  const canSort = column.getCanSort()
  const sorted = column.getIsSorted()
  const sortIdx = column.getSortIndex()

  const labelNode = (
    <span className="inline-flex items-center gap-1">
      {resolvedImmediate && (
        <RiFlashlightFill
          className="size-3 shrink-0 text-warning"
          aria-hidden="true"
        />
      )}
      <span>{title}</span>
    </span>
  )

  const tooltipNode = resolvedTooltip ? (
    <MaybeTooltipProvider>
      <Tooltip.Root>
        <Tooltip.Trigger asChild>
          <span
            role="button"
            tabIndex={0}
            aria-label={resolvedTooltip}
            onClick={(e) => e.stopPropagation()}
            className="inline-flex size-4 shrink-0 cursor-help items-center justify-center rounded text-muted-foreground/80 outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            <RiInformationLine className="size-3" aria-hidden="true" />
          </span>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content
            sideOffset={6}
            className="console-popover-surface z-50 max-w-xs rounded-lg border border-border bg-popover px-2.5 py-1.5 text-[11px] font-normal whitespace-normal text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
          >
            {resolvedTooltip}
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </MaybeTooltipProvider>
  ) : null

  if (!canSort) {
    return (
      <span
        className={joinClass(
          'inline-flex items-center gap-1 text-[11.5px] font-medium text-muted-foreground',
          resolvedAlign === 'right' && 'ml-auto justify-end',
          resolvedAlign === 'center' && 'mx-auto justify-center',
          className,
        )}
      >
        {labelNode}
        {tooltipNode}
      </span>
    )
  }

  return (
    <div
      className={joinClass(
        'inline-flex items-center gap-0.5',
        resolvedAlign === 'right' && 'ml-auto justify-end',
        resolvedAlign === 'center' && 'mx-auto justify-center',
      )}
    >
      <button
        type="button"
        onClick={(e) => column.toggleSorting(undefined, e.shiftKey)}
        className={joinClass(
          'inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 [@media(pointer:coarse)]:min-h-8',
          resolvedAlign === 'right' && '-mr-1.5',
          resolvedAlign === 'left' && '-ml-1.5',
          sorted && 'text-foreground',
          className,
        )}
      >
        {labelNode}
        {sorted === 'asc' ? (
          <RiArrowUpSLine className="size-3.5 shrink-0 text-brand-accent" aria-hidden="true" />
        ) : sorted === 'desc' ? (
          <RiArrowDownSLine className="size-3.5 shrink-0 text-brand-accent" aria-hidden="true" />
        ) : (
          <RiArrowUpDownLine className="size-3.5 shrink-0 opacity-50" aria-hidden="true" />
        )}
        {sorted && sortIdx > 0 && (
          <span className="rounded bg-brand-accent/15 px-1 font-mono text-[9.5px] leading-tight text-brand-accent">
            {sortIdx + 1}
          </span>
        )}
      </button>
      {tooltipNode}
    </div>
  )
}

export function RowActionsMenu({
  actions,
  label = 'Row actions',
  showLabel = false,
  revealOnGroupHover = false,
  className,
}: Readonly<{
  actions: readonly RowAction[]
  label?: string
  /** Render icon + label + caret (e.g. inside a DetailSheet header). */
  showLabel?: boolean
  revealOnGroupHover?: boolean
  className?: string
}>) {
  if (actions.length === 0) return null
  const entries = resolveActionEntries(actions)

  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        {showLabel ? (
          <button
            type="button"
            aria-label={label}
            data-slot="row-actions-trigger"
            onClick={(e) => e.stopPropagation()}
            className={joinClass(
              'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-foreground outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/50 [@media(pointer:coarse)]:h-10',
              className,
            )}
          >
            <RiMore2Fill className="size-3.5" aria-hidden="true" />
            <span>{label}</span>
            <RiArrowDownSLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          </button>
        ) : (
          <button
            type="button"
            aria-label={label}
            data-slot="row-actions-trigger"
            onClick={(e) => e.stopPropagation()}
            className={joinClass(
              'inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground outline-none transition-[opacity,background-color,color] duration-150 hover:bg-accent hover:text-foreground focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring/50 data-[state=open]:bg-accent data-[state=open]:text-foreground data-[state=open]:opacity-100 max-md:size-9 [@media(pointer:coarse)]:size-10',
              revealOnGroupHover &&
                'opacity-0 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] group-focus-within:opacity-100 group-focus-within:delay-0 data-[state=open]:delay-0 [@media(hover:none)]:opacity-100',
              className,
            )}
          >
            <RiMore2Fill className="size-4" aria-hidden="true" />
          </button>
        )}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={4}
          collisionPadding={12}
          data-instant-open="true"
          onClick={(e) => e.stopPropagation()}
          className="console-popover-surface z-[60] min-w-[164px] rounded-[var(--r-popover,14px)] border border-border bg-popover p-1 text-popover-foreground shadow-lg outline-none"
        >
          <MaybeTooltipProvider>
            {entries.map(({ action, separatorBefore }) => {
              const itemNode = (
                <DropdownMenu.Item
                  disabled={action.disabled}
                  onSelect={() => action.onSelect()}
                  className={joinClass(
                    'flex cursor-pointer items-center gap-2 rounded-[6px] border border-transparent px-2 py-1.5 text-xs outline-none select-none data-[disabled]:cursor-not-allowed data-[disabled]:opacity-40 data-[highlighted]:border-border-control [@media(pointer:coarse)]:min-h-10 [@media(pointer:coarse)]:text-[13px]',
                    action.destructive
                      ? 'text-destructive data-[highlighted]:bg-destructive/10'
                      : 'text-foreground data-[highlighted]:bg-accent',
                  )}
                >
                  {action.icon && <span className="shrink-0 opacity-80">{action.icon}</span>}
                  <span className="truncate">{action.label}</span>
                </DropdownMenu.Item>
              )

              return (
                <Fragment key={action.key}>
                  {separatorBefore && (
                    <DropdownMenu.Separator className="my-1 h-px bg-border" />
                  )}
                  {action.disabled && action.disabledReason ? (
                    <Tooltip.Root>
                      <Tooltip.Trigger asChild>
                        <div className="w-full cursor-not-allowed">{itemNode}</div>
                      </Tooltip.Trigger>
                      <Tooltip.Portal>
                        <Tooltip.Content
                          side="left"
                          sideOffset={6}
                          className="console-popover-surface z-[70] max-w-[220px] rounded-lg border border-border bg-popover px-2.5 py-1.5 text-[11px] text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
                        >
                          {action.disabledReason}
                        </Tooltip.Content>
                      </Tooltip.Portal>
                    </Tooltip.Root>
                  ) : (
                    itemNode
                  )}
                </Fragment>
              )
            })}
          </MaybeTooltipProvider>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  )
}

function TableSearchBox({
  value,
  placeholder,
  ariaLabel,
  debounceMs = 200,
  isZh,
  className,
  onChange,
}: Readonly<{
  value: string
  placeholder: string
  ariaLabel: string
  debounceMs?: number
  isZh: boolean
  className?: string
  onChange: (next: string) => void
}>) {
  const [draft, setDraft] = useState(value)
  const composingRef = useRef(false)
  const timerRef = useRef<number | undefined>(undefined)

  useEffect(() => {
    if (composingRef.current) return
    if (timerRef.current !== undefined) {
      window.clearTimeout(timerRef.current)
      timerRef.current = undefined
    }
    setDraft(value)
  }, [value])

  useEffect(() => {
    return () => {
      if (timerRef.current !== undefined) window.clearTimeout(timerRef.current)
    }
  }, [])

  const scheduleCommit = useCallback(
    (next: string) => {
      if (timerRef.current !== undefined) window.clearTimeout(timerRef.current)
      if (debounceMs <= 0) {
        onChange(next)
        return
      }
      timerRef.current = window.setTimeout(() => onChange(next), debounceMs)
    },
    [debounceMs, onChange],
  )

  return (
    <label className={joinClass('relative flex items-center', className)}>
      <RiSearchLine
        className="pointer-events-none absolute left-2.5 size-3.5 text-muted-foreground"
        aria-hidden="true"
      />
      <input
        type="search"
        value={draft}
        aria-label={ariaLabel}
        placeholder={placeholder}
        onCompositionStart={() => {
          composingRef.current = true
        }}
        onCompositionEnd={(e) => {
          composingRef.current = false
          const next = e.currentTarget.value
          setDraft(next)
          scheduleCommit(next)
        }}
        onChange={(e) => {
          const next = e.target.value
          setDraft(next)
          if (!composingRef.current) scheduleCommit(next)
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape' && !isComposingKey(e) && draft) {
            e.preventDefault()
            e.stopPropagation()
            setDraft('')
            if (timerRef.current !== undefined) window.clearTimeout(timerRef.current)
            onChange('')
          }
        }}
        className="h-8 w-44 rounded-[var(--r-control-sm)] border border-border bg-card pr-7 pl-8 text-base text-foreground outline-none transition-colors placeholder:text-muted-foreground focus:border-brand-accent focus:ring-2 focus:ring-ring/35 sm:w-52 sm:text-xs max-md:h-9 [@media(pointer:coarse)]:h-10"
      />
      {draft && (
        <button
          type="button"
          aria-label={isZh ? '清空搜索' : 'Clear search'}
          onClick={() => {
            setDraft('')
            if (timerRef.current !== undefined) window.clearTimeout(timerRef.current)
            onChange('')
          }}
          className="absolute right-1.5 inline-flex size-5 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <RiCloseLine className="size-3.5" aria-hidden="true" />
        </button>
      )}
    </label>
  )
}

export function DataTableActiveFilters({
  chips,
  isZh,
  onReset,
}: Readonly<{
  chips: readonly DataTableFilterChip[]
  isZh: boolean
  onReset?: () => void
}>) {
  if (chips.length === 0) return null
  return (
    <div
      data-slot="data-table-active-filters"
      className="flex shrink-0 flex-wrap items-center gap-1.5 border-b border-border/75 bg-muted/20 px-3.5 py-1.5 text-xs"
    >
      {chips.map((chip) => (
        <span
          key={chip.key}
          className="inline-flex items-center gap-1 rounded-full border border-border bg-card py-0.5 pr-1 pl-2.5 text-[11px] text-foreground"
        >
          <span className="text-muted-foreground">{chip.label}:</span>
          <span className="font-medium">{chip.value}</span>
          <button
            type="button"
            aria-label={isZh ? `移除 ${chip.label}` : `Remove ${chip.label}`}
            onClick={chip.onRemove}
            className="inline-flex size-4 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            <RiCloseLine className="size-3" aria-hidden="true" />
          </button>
        </span>
      ))}
      {onReset && (
        <button
          type="button"
          onClick={onReset}
          className="ml-auto inline-flex h-6 cursor-pointer items-center gap-1 rounded px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
        >
          <RiRestartLine className="size-3" aria-hidden="true" />
          <span>{isZh ? '重置筛选' : 'Reset filters'}</span>
        </button>
      )}
    </div>
  )
}

export function DataTableBulkBar<TData>({
  selectedRows,
  actions,
  isZh,
  onClear,
}: Readonly<{
  selectedRows: TData[]
  actions: readonly DataTableBulkAction<TData>[]
  isZh: boolean
  onClear: () => void
}>) {
  if (selectedRows.length === 0) return null
  return (
    <div
      role="region"
      aria-label={isZh ? '批量操作栏' : 'Bulk actions'}
      data-slot="data-table-bulk-bar"
      className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-brand-accent/25 bg-brand-accent-bg/75 px-3.5 py-2 text-xs"
    >
      <div className="flex items-center gap-2">
        <span className="inline-flex size-5 items-center justify-center rounded-full bg-brand-accent font-mono text-[11px] font-semibold tabular-nums text-primary-foreground">
          {selectedRows.length}
        </span>
        <span className="font-medium text-foreground">
          {isZh ? `已选择 ${selectedRows.length} 项` : `${selectedRows.length} selected`}
        </span>
        <button
          type="button"
          onClick={onClear}
          className="cursor-pointer rounded px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-card/80 hover:text-foreground"
        >
          {isZh ? '取消选择' : 'Clear'}
        </button>
      </div>

      <div className="flex flex-wrap items-center gap-1.5">
        {actions.map((action) => (
          <button
            key={action.key}
            type="button"
            disabled={action.disabled}
            onClick={() => action.onSelect(selectedRows)}
            className={joinClass(
              'inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-45 [@media(pointer:coarse)]:h-9',
              action.destructive
                ? 'border-destructive/35 bg-card text-destructive enabled:hover:bg-destructive/10'
                : 'border-border bg-card text-foreground enabled:hover:bg-accent',
            )}
          >
            {action.icon && <span className="shrink-0">{action.icon}</span>}
            <span>{action.label}</span>
          </button>
        ))}
      </div>
    </div>
  )
}

export function DataTable<TData extends RowData>({
  data,
  columns,
  getRowId,
  persistKey,
  density: controlledDensity,
  onDensityChange,
  defaultDensity = 'default',
  showDensityToggle = true,
  showColumnToggle = true,
  viewTabs,
  search,
  toolbarStart,
  toolbarEnd,
  activeFilters,
  mobileFilterContent,
  activeFilterCount = 0,
  onResetFilters,
  sorting: controlledSorting,
  onSortingChange,
  initialSorting = [],
  manualSorting = false,
  enableSortingRemoval = true,
  columnFilters: controlledColumnFilters,
  onColumnFiltersChange,
  defaultColumnFilters,
  globalFilter: controlledGlobalFilter,
  onGlobalFilterChange,
  manualFiltering = false,
  columnVisibility: controlledVisibility,
  onColumnVisibilityChange,
  initialColumnVisibility,
  enableRowSelection = false,
  rowSelection: controlledRowSelection,
  onRowSelectionChange,
  bulkActions = [],
  selectedRowId,
  rowStatus,
  rowStack,
  rowLeading,
  quickActions,
  rowActions,
  rowActionsLabel,
  pinActionsRight = true,
  renderExpandedRow,
  onRowClick,
  rowClassName,
  stickyHeader = true,
  scrollMode = 'page',
  maxHeight,
  bare = false,
  mobileView = 'auto',
  renderMobileCard,
  pagination,
  footerEnd,
  loading = false,
  loadingRows = 5,
  refreshing = false,
  error = null,
  onRetry,
  emptyTitle,
  emptyDescription,
  emptyAction,
  filteredEmptyTitle,
  filteredEmptyDescription,
  className,
  tableClassName,
  ariaLabel = 'Data table',
  locale,
}: Readonly<DataTableProps<TData>>) {
  const isZh =
    locale != null
      ? locale === 'zh'
      : typeof document !== 'undefined'
        ? document.documentElement.lang.toLowerCase().startsWith('zh')
        : true

  const densityLabels = isZh ? DENSITY_LABELS_ZH : DENSITY_LABELS_EN
  const resolvedActionsLabel = rowActionsLabel ?? (isZh ? '行操作' : 'Row actions')

  const containerRef = useRef<HTMLDivElement>(null)
  const scrollerRef = useRef<HTMLDivElement>(null)
  const actionsHeaderRef = useRef<HTMLTableCellElement>(null)
  const rowRefs = useRef<Array<HTMLTableRowElement | null>>([])
  const viewTabsFadeRef = useScrollFade<HTMLDivElement>(undefined, { axis: 'x', fadePx: 24 })
  const toolbarFiltersFadeRef = useScrollFade<HTMLDivElement>(undefined, { axis: 'x', fadePx: 20 })

  // Initialize deterministically for SSR; the ResizeObserver effect below measures real width post-hydration.
  const [breakpoint, setBreakpoint] = useState<DataTableBreakpoint>('desktop')
  const [seams, setSeams] = useState({ top: false, bottom: false, left: false, right: false })
  const [mobileFilterOpen, setMobileFilterOpen] = useState(false)
  const [rovingRowIdx, setRovingRowIdx] = useState(0)
  const [actionsColWidth, setActionsColWidth] = useState<number>(() => (quickActions ? 72 : 40))

  // Observe container width so responsive Tablet/Mobile layouts also respond inside preview frames
  useEffect(() => {
    const el = containerRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const update = () => {
      const width = el.getBoundingClientRect().width
      if (width > 0) setBreakpoint(resolveTableBreakpoint(width))
    }
    update()
    const observer = new ResizeObserver(update)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])

  const [internalSorting, setInternalSorting] = useState<SortingState>(initialSorting)
  const [internalColumnFilters, setInternalColumnFilters] = useState<ColumnFiltersState>(
    defaultColumnFilters ?? [],
  )
  const [internalGlobalFilter, setInternalGlobalFilter] = useState<string>('')
  const [internalRowSelection, setInternalRowSelection] = useState<RowSelectionState>({})
  const [expanded, setExpanded] = useState<ExpandedState>({})

  const leafRules = useMemo(() => collectLeafColumnRules(columns), [columns])
  const validColumnIds = useMemo(() => leafRules.map((r) => r.id), [leafRules])

  const densityStorageKey = persistKey ? `larry-ui.table.${persistKey}.density` : null
  const visibilityStorageKey = persistKey ? `larry-ui.table.${persistKey}.cols` : null

  const [persistedDensity, setPersistedDensity] = usePersistentState<DataTableDensity>(
    densityStorageKey ?? 'larry-ui.table.__ephemeral.density',
    defaultDensity,
    {
      validate: (v): v is DataTableDensity =>
        v === 'compact' || v === 'default' || v === 'comfortable',
    },
  )
  const [localDensity, setLocalDensity] = useState<DataTableDensity>(defaultDensity)
  const rawDensity =
    controlledDensity ?? (densityStorageKey ? persistedDensity : localDensity)
  const setDensity = useCallback(
    (next: DataTableDensity) => {
      onDensityChange?.(next)
      if (controlledDensity === undefined) {
        if (densityStorageKey) setPersistedDensity(next)
        else setLocalDensity(next)
      }
    },
    [onDensityChange, controlledDensity, densityStorageKey, setPersistedDensity],
  )
  const effectiveDensity: DataTableDensity =
    breakpoint === 'mobile' ? 'comfortable' : rawDensity

  const [persistedVis, setPersistedVis] = usePersistentState<ColumnVisibilityState>(
    visibilityStorageKey ?? 'larry-ui.table.__ephemeral.cols',
    initialColumnVisibility ?? {},
  )
  const [localVis, setLocalVis] = useState<ColumnVisibilityState>(
    () => initialColumnVisibility ?? {},
  )
  const rawUserVis = controlledVisibility ?? (visibilityStorageKey ? persistedVis : localVis)
  const setUserVis: OnChangeFn<ColumnVisibilityState> =
    onColumnVisibilityChange ?? (visibilityStorageKey ? setPersistedVis : setLocalVis)

  const sanitizedUserVis = useMemo(
    () => sanitizeColumnVisibility(rawUserVis, validColumnIds),
    [rawUserVis, validColumnIds],
  )

  const { visibility: effectiveVisibility, autoHiddenCount } = useMemo(
    () =>
      resolveEffectiveColumnVisibility({
        columns: leafRules,
        userVisibility: sanitizedUserVis,
        breakpoint,
      }),
    [leafRules, sanitizedUserVis, breakpoint],
  )

  const clientMode = pagination?.mode === 'client'
  const clientPageSizeProp = clientMode ? (pagination.pageSize ?? 10) : null
  const [clientPagination, setClientPagination] = useState<PaginationState>({
    pageIndex: 0,
    pageSize: clientPageSizeProp ?? 10,
  })
  const prevClientConfigRef = useRef<{ isClient: boolean; pageSize: number | null }>({
    isClient: clientMode,
    pageSize: clientPageSizeProp,
  })

  useEffect(() => {
    const prev = prevClientConfigRef.current
    if (clientMode && (!prev.isClient || prev.pageSize !== clientPageSizeProp)) {
      setClientPagination({ pageIndex: 0, pageSize: clientPageSizeProp ?? 10 })
    }
    prevClientConfigRef.current = { isClient: clientMode, pageSize: clientPageSizeProp }
  }, [clientMode, clientPageSizeProp])

  const effectiveClientPagination = useMemo<PaginationState>(() => {
    if (pagination?.mode !== 'client') return clientPagination
    const opts = pagination.pageSizeOptions
    if (opts && opts.length > 0 && !opts.includes(clientPagination.pageSize)) {
      return { pageIndex: 0, pageSize: pagination.pageSize ?? opts[0] ?? 10 }
    }
    return clientPagination
  }, [pagination, clientPagination])

  const loadMoreInitial = pagination?.mode === 'load-more' ? (pagination.initialCount ?? 10) : 10
  const loadMoreStep = pagination?.mode === 'load-more' ? (pagination.step ?? 10) : 10
  const [clientLoadMoreCount, setClientLoadMoreCount] = useState<number>(loadMoreInitial)

  useEffect(() => {
    setClientLoadMoreCount(loadMoreInitial)
  }, [loadMoreInitial])

  const sorting = controlledSorting ?? internalSorting
  const setSorting = onSortingChange ?? setInternalSorting
  const columnFilters = controlledColumnFilters ?? internalColumnFilters
  const setColumnFilters = onColumnFiltersChange ?? setInternalColumnFilters
  const globalFilter = search?.value ?? controlledGlobalFilter ?? internalGlobalFilter
  const handleGlobalFilterChange = useCallback(
    (next: string) => {
      if (search?.onChange) search.onChange(next)
      else if (onGlobalFilterChange) onGlobalFilterChange(next)
      else setInternalGlobalFilter(next)
    },
    [search, onGlobalFilterChange],
  )
  const rowSelection = controlledRowSelection ?? internalRowSelection
  const setRowSelection = onRowSelectionChange ?? setInternalRowSelection

  const tableData = useMemo(() => [...data], [data])
  const isClientPaged = pagination?.mode === 'client'

  const table = useTable({
    features: dataTableFeatureSet,
    data: tableData,
    columns,
    getRowId: getRowId ? (row, idx) => getRowId(row, idx) : undefined,
    state: {
      sorting,
      columnFilters,
      globalFilter,
      columnVisibility: effectiveVisibility,
      rowSelection,
      expanded,
      ...(isClientPaged ? { pagination: effectiveClientPagination } : {}),
    },
    onSortingChange: setSorting,
    onColumnFiltersChange: setColumnFilters,
    onGlobalFilterChange: (updater) => {
      const next = typeof updater === 'function' ? updater(globalFilter) : updater
      handleGlobalFilterChange(String(next ?? ''))
    },
    onColumnVisibilityChange: (updater) => {
      setUserVis((prev) => {
        const cleanPrev = sanitizeColumnVisibility(prev, validColumnIds)
        const baseline: ColumnVisibilityState = { ...effectiveVisibility, ...cleanPrev }
        const next = typeof updater === 'function' ? updater(baseline) : updater
        const merged: ColumnVisibilityState = { ...cleanPrev }
        const validSet = new Set(validColumnIds)
        for (const [key, val] of Object.entries(next)) {
          if (!validSet.has(key) || typeof val !== 'boolean') continue
          if (baseline[key] !== val) {
            merged[key] = val
          }
        }
        return merged
      })
    },
    onRowSelectionChange: setRowSelection,
    onExpandedChange: setExpanded,
    ...(isClientPaged ? { onPaginationChange: setClientPagination } : {}),
    enableRowSelection,
    getRowCanExpand: () => Boolean(renderExpandedRow),
    manualSorting,
    manualFiltering,
    manualPagination: !isClientPaged,
    sortDescFirst: false,
    enableSortingRemoval,
    enableMultiSort: !manualSorting,
    globalFilterFn: 'includesString',
  })

  const allModelRows = table.getRowModel().rows
  const filteredTotal = table.getFilteredRowModel().rows.length

  const isLoadMore = pagination?.mode === 'load-more'
  const effectiveLoadMoreCount =
    isLoadMore && pagination.visibleCount != null ? pagination.visibleCount : clientLoadMoreCount

  const displayRows = useMemo(() => {
    if (!isLoadMore || pagination.visibleCount != null) return allModelRows
    return allModelRows.slice(0, effectiveLoadMoreCount)
  }, [allModelRows, isLoadMore, pagination, effectiveLoadMoreCount])

  const selectedOriginalRows = useMemo(() => {
    if (!enableRowSelection) return []
    if (isLoadMore) {
      return displayRows.filter((r) => r.getIsSelected()).map((r) => r.original)
    }
    return table.getFilteredSelectedRowModel().rows.map((r) => r.original)
  }, [enableRowSelection, table, rowSelection, data, globalFilter, columnFilters, isLoadMore, displayRows])

  const selectableDisplayRows = useMemo(
    () => (enableRowSelection ? displayRows.filter((r) => r.getCanSelect()) : []),
    [enableRowSelection, displayRows],
  )
  const selectedVisibleCount = useMemo(
    () => selectableDisplayRows.filter((r) => r.getIsSelected()).length,
    [selectableDisplayRows, rowSelection],
  )
  const allPageSelected =
    selectableDisplayRows.length > 0 && selectedVisibleCount === selectableDisplayRows.length
  const somePageSelected = selectedVisibleCount > 0 && !allPageSelected

  const handleToggleAllVisibleRows = useCallback(() => {
    if (selectableDisplayRows.length === 0) return
    if (!isLoadMore) {
      table.toggleAllPageRowsSelected(!allPageSelected)
      return
    }
    setRowSelection((prev) => {
      const next: RowSelectionState = { ...prev }
      for (const r of selectableDisplayRows) {
        if (allPageSelected) delete next[r.id]
        else next[r.id] = true
      }
      return next
    })
  }, [selectableDisplayRows, isLoadMore, table, allPageSelected, setRowSelection])

  const hasActionsCol = Boolean(rowActions || quickActions)
  const visibleLeafCols = table.getVisibleLeafColumns()
  const hasFooterRow = useMemo(
    () => visibleLeafCols.some((col) => col.columnDef.footer !== undefined),
    [visibleLeafCols],
  )

  const totalCols =
    visibleLeafCols.length +
    (enableRowSelection ? 1 : 0) +
    (renderExpandedRow ? 1 : 0) +
    (rowLeading ? 1 : 0) +
    (hasActionsCol ? 1 : 0)

  const hideableColumns = table
    .getAllLeafColumns()
    .filter((col) => col.getCanHide() && !col.columnDef.meta?.hidden)

  const filtered = isTableFiltered({
    globalFilter,
    columnFilters,
    defaultColumnFilters,
    activeFilterCount: activeFilterCount + (activeFilters?.length ?? 0),
  })

  const effectiveView = resolveEffectiveMobileView({
    breakpoint,
    mobileView,
    hasRenderMobileCard: Boolean(renderMobileCard),
  })
  const renderAsCards = effectiveView === 'cards'
  const allowStickyLeft = breakpoint !== 'mobile'
  const allowStickyDataRight = breakpoint !== 'mobile'
  const pinActionsColRight = hasActionsCol && pinActionsRight && breakpoint !== 'mobile'

  const leftStickyColIds = allowStickyLeft
    ? visibleLeafCols
        .filter((col) => col.columnDef.meta?.sticky === 'left')
        .map((col) => col.id)
    : []
  const rightStickyColIds = allowStickyDataRight
    ? visibleLeafCols
        .filter((col) => col.columnDef.meta?.sticky === 'right')
        .map((col) => col.id)
    : []

  const hasLeftStickyDataCol = leftStickyColIds.length > 0
  const hasRightStickyDataCol = rightStickyColIds.length > 0
  const lastLeftStickyColId = leftStickyColIds[leftStickyColIds.length - 1] ?? null
  const firstRightStickyColId = rightStickyColIds[0] ?? null

  const selectionLeftPx = 0
  const expandLeftPx = enableRowSelection ? 40 : 0
  const leadingLeftPx = expandLeftPx + (renderExpandedRow ? 32 : 0)
  const leadingUtilityWidthPx = leadingLeftPx + (rowLeading ? 32 : 0)
  const rightStickyDataOffsetPx = pinActionsColRight ? actionsColWidth : 0

  useEffect(() => {
    if (!pinActionsColRight || renderAsCards) return
    const el = actionsHeaderRef.current
    if (!el) return
    const measure = () => {
      const w = Math.round(el.getBoundingClientRect().width)
      if (w > 0) setActionsColWidth(w)
    }
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [pinActionsColRight, renderAsCards, quickActions, displayRows.length])

  const clampedRovingRowIdx =
    displayRows.length > 0 ? Math.min(rovingRowIdx, displayRows.length - 1) : 0

  // Keep 4-way scroll seam shadows/fades synced with container scroll & resize
  const updateSeams = useCallback(() => {
    const el = scrollerRef.current
    if (!el) return
    const next = computeScrollSeams({
      scrollTop: el.scrollTop,
      scrollLeft: el.scrollLeft,
      scrollWidth: el.scrollWidth,
      clientWidth: el.clientWidth,
      scrollHeight: el.scrollHeight,
      clientHeight: el.clientHeight,
    })
    setSeams((prev) =>
      prev.top === next.top &&
      prev.bottom === next.bottom &&
      prev.left === next.left &&
      prev.right === next.right
        ? prev
        : next,
    )
  }, [])

  useEffect(() => {
    const el = scrollerRef.current
    if (!el) return
    updateSeams()
    el.addEventListener('scroll', updateSeams, { passive: true })
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(updateSeams) : null
    ro?.observe(el)
    return () => {
      el.removeEventListener('scroll', updateSeams)
      ro?.disconnect()
    }
  }, [
    updateSeams,
    displayRows.length,
    effectiveVisibility,
    renderAsCards,
    effectiveDensity,
    scrollMode,
    maxHeight,
    expanded,
  ])

  const handleClearFilters = useCallback(() => {
    handleGlobalFilterChange('')
    setColumnFilters(defaultColumnFilters ?? [])
    onResetFilters?.()
  }, [handleGlobalFilterChange, setColumnFilters, defaultColumnFilters, onResetFilters])

  const hasFilterRow = Boolean(search) || Boolean(toolbarStart)
  const hasMobileFilterTrigger = Boolean(mobileFilterContent) && breakpoint === 'mobile'
  const hasDensityTrigger = showDensityToggle && breakpoint !== 'mobile'
  const hasColumnTrigger = showColumnToggle && hideableColumns.length > 0 && !renderAsCards
  const hasActionRow =
    hasMobileFilterTrigger || Boolean(toolbarEnd) || hasDensityTrigger || hasColumnTrigger
  const hasToolbar = hasFilterRow || hasActionRow

  const hasTopChrome =
    hasToolbar ||
    Boolean(activeFilters && activeFilters.length > 0) ||
    (enableRowSelection && selectedOriginalRows.length > 0) ||
    (Boolean(error) && displayRows.length > 0)

  const hasBottomChrome = Boolean(
    pagination && !loading && !(error && displayRows.length === 0),
  )

  const roundTopTable = !bare && !hasTopChrome
  const roundBottomTable = !bare && !hasBottomChrome

  const isFillScroll = scrollMode === 'fill' && breakpoint !== 'mobile'
  const effectiveMaxHeight =
    breakpoint !== 'mobile'
      ? scrollMode === 'table'
        ? (maxHeight ?? '540px')
        : scrollMode === 'fill'
          ? maxHeight
          : undefined
      : undefined
  const hasInternalVerticalScroll = isFillScroll || Boolean(effectiveMaxHeight)

  const renderCardView = () => {
    if (loading && displayRows.length === 0) {
      return (
        <div className="divide-y divide-border/75">
          {Array.from({ length: loadingRows }).map((_, idx) => (
            <div key={idx} className="space-y-2.5 p-3.5">
              <div className="larry-shimmer h-4 w-2/3 rounded" />
              <div className="grid grid-cols-2 gap-2">
                <div className="larry-shimmer h-3 w-4/5 rounded" />
                <div className="larry-shimmer h-3 w-3/4 rounded" />
              </div>
            </div>
          ))}
        </div>
      )
    }

    if (error && displayRows.length === 0) {
      return (
        <div className="px-4 py-10 text-center">
          <div className="mx-auto flex max-w-sm flex-col items-center gap-2">
            <RiErrorWarningLine className="size-5 text-destructive" aria-hidden="true" />
            <p className="text-xs font-medium text-foreground">{error}</p>
            {onRetry && (
              <button
                type="button"
                onClick={onRetry}
                className="mt-1 inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-foreground hover:bg-accent"
              >
                <RiRefreshLine className="size-3.5" aria-hidden="true" />
                <span>{isZh ? '重试' : 'Retry'}</span>
              </button>
            )}
          </div>
        </div>
      )
    }

    if (displayRows.length === 0) {
      return (
        <div className="px-4 py-12 text-center">
          <div className="mx-auto flex max-w-sm flex-col items-center gap-1.5">
            <RiInboxLine className="size-6 text-muted-foreground/60" aria-hidden="true" />
            <p className="text-[13px] font-medium text-foreground">
              {filtered
                ? filteredEmptyTitle ?? (isZh ? '没有匹配的记录' : 'No matching records')
                : emptyTitle ?? (isZh ? '暂无数据' : 'No records found')}
            </p>
            <p className="text-xs text-muted-foreground">
              {filtered
                ? filteredEmptyDescription ??
                  (isZh ? '尝试调整搜索词或清除筛选条件。' : 'Try adjusting search or clearing filters.')
                : emptyDescription ??
                  (isZh ? '调整筛选条件或新增记录以开始使用。' : 'Adjust your filters or add a new record.')}
            </p>
            {filtered ? (
              <button
                type="button"
                onClick={handleClearFilters}
                className="mt-2 inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-foreground hover:bg-accent"
              >
                <RiRestartLine className="size-3.5" aria-hidden="true" />
                <span>{isZh ? '清空筛选' : 'Clear filters'}</span>
              </button>
            ) : (
              emptyAction && <div className="mt-2">{emptyAction}</div>
            )}
          </div>
        </div>
      )
    }

    return (
      <DataTableRowInteractiveContext.Provider value={true}>
      <div
        data-slot="data-table-cards"
        className={joinClass(
          'divide-y divide-border/75',
          refreshing && 'opacity-70 transition-opacity duration-150',
        )}
      >
        {displayRows.map((row) => {
          const statusTone = rowStatus?.(row.original) ?? 'neutral'
          const stack = rowStack?.(row.original)
          const actions = rowActions?.(row.original) ?? []
          const qActions = quickActions?.(row.original) ?? []
          const isExpanded = row.getIsExpanded()
          const isSelected = row.getIsSelected()
          const isDrawerSelected = selectedRowId != null && row.id === selectedRowId
          const isHighlighted = isDrawerSelected || isSelected
          const clickable = Boolean(onRowClick)

          const actionsMenuNode =
            actions.length > 0 || qActions.length > 0 ? (
              <div
                className="flex shrink-0 items-center gap-0.5"
                onClick={(e) => e.stopPropagation()}
              >
                {qActions.map((qa) => (
                  <button
                    key={qa.key}
                    type="button"
                    disabled={qa.disabled}
                    aria-label={qa.label}
                    onClick={qa.onSelect}
                    className="inline-flex size-9 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground enabled:hover:bg-accent enabled:hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                  >
                    {qa.icon}
                  </button>
                ))}
                {actions.length > 0 && (
                  <RowActionsMenu actions={actions} label={resolvedActionsLabel} />
                )}
              </div>
            ) : null

          if (renderMobileCard) {
            return (
              <div
                key={row.id}
                data-slot="data-table-card"
                data-status={statusTone}
                data-state={isHighlighted ? 'selected' : undefined}
                onClick={clickable ? () => onRowClick?.(row.original) : undefined}
                className={joinClass(
                  'relative p-3.5 transition-colors',
                  ROW_STATUS_TEXT_CLASSES[statusTone],
                  isHighlighted ? SELECTED_CARD_BG_CLASS : ROW_STATUS_BG_CLASSES[statusTone],
                  clickable && 'cursor-pointer active:bg-accent/70',
                  rowClassName?.(row.original),
                )}
              >
                {stack && stack.length > 0 && (
                  <span
                    role="img"
                    aria-label={stack.map((s) => s.label).join(' / ')}
                    data-slot="row-status-stack"
                    className="absolute inset-y-0 left-0 flex w-1 flex-col"
                  >
                    {stack.map((seg) => (
                      <span
                        key={seg.key}
                        className={joinClass(
                          'min-h-0 flex-1',
                          STACK_TONE_CLASSES[seg.tone],
                          seg.hatched && 'opacity-65',
                        )}
                      />
                    ))}
                  </span>
                )}
                {renderMobileCard(row.original, {
                  selected: isSelected,
                  expanded: isExpanded,
                  toggleSelected: () => row.toggleSelected(),
                  toggleExpanded: () => row.toggleExpanded(),
                  actionsMenu: actionsMenuNode,
                })}
                {renderExpandedRow && isExpanded && (
                  <div className="mt-2.5 rounded-lg bg-muted/45 p-2.5 text-xs">
                    {renderExpandedRow(row.original)}
                  </div>
                )}
              </div>
            )
          }

          // Auto-synthesized structured touch card from visible + all non-hidden columns
          const cardCells = row
            .getAllCells()
            .filter(
              (c) => !c.column.columnDef.meta?.hidden && !c.column.columnDef.meta?.hideOnCard,
            )
          const titleCell =
            cardCells.find((c) => c.column.columnDef.meta?.cardRole === 'title') ?? cardCells[0]
          const badgeCell = cardCells.find((c) => c.column.columnDef.meta?.cardRole === 'badge')
          const detailCells = cardCells.filter((c) => c !== titleCell && c !== badgeCell)

          return (
            <div
              key={row.id}
              data-slot="data-table-card"
              data-status={statusTone}
              data-state={isHighlighted ? 'selected' : undefined}
              onClick={clickable ? () => onRowClick?.(row.original) : undefined}
              className={joinClass(
                'relative space-y-2.5 px-3.5 py-3 transition-colors',
                stack && stack.length > 0 && 'pl-4.5',
                ROW_STATUS_TEXT_CLASSES[statusTone],
                isHighlighted ? SELECTED_CARD_BG_CLASS : ROW_STATUS_BG_CLASSES[statusTone],
                clickable && 'cursor-pointer active:bg-accent/70',
                rowClassName?.(row.original),
              )}
            >
              {stack && stack.length > 0 && (
                <span
                  role="img"
                  aria-label={stack.map((s) => s.label).join(' / ')}
                  data-slot="row-status-stack"
                  className="absolute inset-y-0 left-0 flex w-1 flex-col"
                >
                  {stack.map((seg) => (
                    <span
                      key={seg.key}
                      className={joinClass(
                        'min-h-0 flex-1',
                        STACK_TONE_CLASSES[seg.tone],
                        seg.hatched && 'opacity-65',
                      )}
                    />
                  ))}
                </span>
              )}

              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 flex-1 items-center gap-2">
                  {enableRowSelection && (
                    <RowCheckbox
                      checked={isSelected}
                      disabled={!row.getCanSelect()}
                      ariaLabel={isZh ? '选择此行' : 'Select row'}
                      onChange={() => row.toggleSelected()}
                    />
                  )}
                  {rowLeading && <span className="shrink-0">{rowLeading(row.original)}</span>}
                  <div className="min-w-0 flex-1 [&_*]:min-w-0">
                    {titleCell && <table.FlexRender cell={titleCell} />}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  {badgeCell && <table.FlexRender cell={badgeCell} />}
                  {renderExpandedRow && (
                    <button
                      type="button"
                      aria-expanded={isExpanded}
                      aria-label={isExpanded ? (isZh ? '收起' : 'Collapse') : isZh ? '展开' : 'Expand'}
                      onClick={(e) => {
                        e.stopPropagation()
                        row.toggleExpanded()
                      }}
                      className="inline-flex size-9 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground hover:bg-accent hover:text-foreground"
                    >
                      <RiArrowRightSLine
                        className={joinClass(
                          'size-4 transition-transform duration-150',
                          isExpanded && 'rotate-90',
                        )}
                        aria-hidden="true"
                      />
                    </button>
                  )}
                  {actionsMenuNode}
                </div>
              </div>

              {detailCells.length > 0 && (
                <dl className="grid grid-cols-2 gap-x-3 gap-y-1.5 text-xs">
                  {detailCells.map((cell) => {
                    const colMeta = cell.column.columnDef.meta
                    const colLabel =
                      colMeta?.label ??
                      (typeof cell.column.columnDef.header === 'string'
                        ? cell.column.columnDef.header
                        : cell.column.id)
                    return (
                      <div key={cell.id} className="min-w-0 space-y-0.5">
                        <dt className="truncate text-[10.5px] text-muted-foreground">{colLabel}</dt>
                        <dd className="min-w-0 truncate text-left [&>div]:justify-start [&>div]:text-left">
                          <table.FlexRender cell={cell} />
                        </dd>
                      </div>
                    )
                  })}
                </dl>
              )}

              {renderExpandedRow && isExpanded && (
                <div
                  data-slot="data-table-expanded"
                  className="rounded-lg bg-muted/45 px-3 py-2.5 text-xs"
                  onClick={(e) => e.stopPropagation()}
                >
                  {renderExpandedRow(row.original)}
                </div>
              )}
            </div>
          )
        })}
      </div>
      </DataTableRowInteractiveContext.Provider>
    )
  }

  return (
    <DataTableTooltipContext.Provider value={true}>
      <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
    <div
      ref={containerRef}
      data-slot="data-table-root"
      data-breakpoint={breakpoint}
      data-scroll-mode={scrollMode}
      className={joinClass('flex flex-col gap-2.5', isFillScroll && 'min-h-0 flex-1')}
    >
      {viewTabs && (
        <div
          ref={viewTabsFadeRef}
          data-slot="data-table-view-tabs"
          className="scrollbar-none flex shrink-0 items-center gap-1.5 overflow-x-auto overscroll-x-contain py-0.5"
        >
          {viewTabs}
        </div>
      )}

      <div
        data-slot="data-table"
        data-density={effectiveDensity}
        data-mobile-view={effectiveView}
        className={joinClass(
          'flex flex-col isolate',
          isFillScroll && 'min-h-0 flex-1',
          !bare &&
            'overflow-clip rounded-[var(--radius-card,var(--r-card,12px))] border border-border bg-card',
          bare && 'overflow-clip',
          className,
        )}
      >
        {/* Toolbar & Filter Strip */}
        {hasToolbar && (
          <div
            data-slot="data-table-toolbar"
            className={joinClass(
              'flex shrink-0 items-center justify-between gap-2 border-b border-border px-3.5 py-2',
              breakpoint === 'mobile' ? 'flex-col items-stretch gap-2' : 'flex-wrap',
            )}
          >
            {hasFilterRow && (
              <div
                ref={toolbarFiltersFadeRef}
                data-slot="toolbar-filters"
                className={joinClass(
                  'scrollbar-none flex min-w-0 flex-1 items-center gap-2',
                  breakpoint === 'mobile'
                    ? 'w-full flex-nowrap overflow-x-auto overscroll-x-contain *:shrink-0'
                    : 'flex-wrap',
                )}
              >
                {search && (
                  <TableSearchBox
                    value={globalFilter}
                    placeholder={search.placeholder ?? (isZh ? '搜索记录…' : 'Search…')}
                    ariaLabel={search.ariaLabel ?? (isZh ? '搜索表格' : 'Search table')}
                    debounceMs={search.debounceMs}
                    isZh={isZh}
                    className={joinClass(
                      breakpoint === 'mobile' && !toolbarStart && 'w-full [&>input]:w-full',
                      breakpoint === 'mobile' && Boolean(toolbarStart) && 'min-w-[180px] flex-1 [&>input]:w-full',
                      search.className,
                    )}
                    onChange={handleGlobalFilterChange}
                  />
                )}
                {toolbarStart}
              </div>
            )}

            {hasActionRow && (
            <div
              data-slot="toolbar-actions"
              className={joinClass(
                'flex shrink-0 items-center gap-1.5',
                !hasFilterRow && breakpoint !== 'mobile' && 'ml-auto',
                breakpoint === 'mobile' && 'w-full justify-between',
                breakpoint === 'mobile' && hasFilterRow && 'border-t border-border/60 pt-2',
              )}
            >
              {mobileFilterContent && breakpoint === 'mobile' && (
                <Dialog.Root open={mobileFilterOpen} onOpenChange={setMobileFilterOpen}>
                  <Dialog.Trigger asChild>
                    <button
                      type="button"
                      data-slot="mobile-filter-trigger"
                      aria-label={isZh ? '打开筛选条件' : 'Open filters'}
                      className={joinClass(
                        'inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50',
                        activeFilterCount > 0
                          ? 'border-brand-accent/45 bg-brand-accent-bg text-foreground'
                          : 'border-border bg-card text-foreground hover:bg-accent',
                      )}
                    >
                      <RiFilter3Line className="size-3.5" aria-hidden="true" />
                      <span>{isZh ? '筛选' : 'Filter'}</span>
                      {activeFilterCount > 0 && (
                        <span className="inline-flex min-w-4 items-center justify-center rounded-full bg-brand-accent px-1 font-mono text-[10px] leading-4 font-semibold text-primary-foreground">
                          {activeFilterCount}
                        </span>
                      )}
                    </button>
                  </Dialog.Trigger>
                  <Dialog.Portal>
                    <Dialog.Overlay className="fixed inset-0 z-50 bg-black/45 backdrop-blur-[1px]" />
                    <Dialog.Content
                      data-slot="mobile-filter-sheet"
                      className="fixed inset-x-0 bottom-0 z-50 flex max-h-[82dvh] flex-col rounded-t-2xl border-t border-border bg-popover text-popover-foreground shadow-2xl outline-none"
                    >
                      <div className="flex items-center justify-between border-b border-border px-4 py-3">
                        <Dialog.Title className="text-sm font-semibold text-foreground">
                          {isZh ? '筛选条件' : 'Filters'}
                        </Dialog.Title>
                        <Dialog.Close asChild>
                          <button
                            type="button"
                            aria-label={isZh ? '关闭筛选' : 'Close filters'}
                            className="inline-flex size-9 cursor-pointer items-center justify-center rounded-full text-muted-foreground hover:bg-accent hover:text-foreground"
                          >
                            <RiCloseLine className="size-4" aria-hidden="true" />
                          </button>
                        </Dialog.Close>
                      </div>
                      <div className="flex-1 space-y-4 overflow-y-auto overscroll-contain p-4">
                        {mobileFilterContent}
                      </div>
                      <div className="flex items-center gap-2 border-t border-border bg-card px-4 py-3 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
                        {onResetFilters && (
                          <button
                            type="button"
                            onClick={() => {
                              handleClearFilters()
                            }}
                            className="inline-flex h-11 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card text-xs font-medium text-foreground hover:bg-accent"
                          >
                            <RiRestartLine className="size-3.5" aria-hidden="true" />
                            <span>{isZh ? '重置' : 'Reset'}</span>
                          </button>
                        )}
                        <Dialog.Close asChild>
                          <button
                            type="button"
                            className="inline-flex h-11 flex-1 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] bg-primary text-xs font-medium text-primary-foreground hover:opacity-90"
                          >
                            {isZh ? '完成' : 'Done'}
                          </button>
                        </Dialog.Close>
                      </div>
                    </Dialog.Content>
                  </Dialog.Portal>
                </Dialog.Root>
              )}

              {toolbarEnd}

              {showDensityToggle && breakpoint !== 'mobile' && (
                <DropdownMenu.Root>
                  <DropdownMenu.Trigger asChild>
                    <button
                      type="button"
                      aria-label={isZh ? '表格行密度' : 'Table density'}
                      className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-muted-foreground outline-none transition-colors hover:border-[var(--dl-control-hover-border,var(--border-control))] hover:bg-accent hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring/50 [@media(pointer:coarse)]:h-10"
                    >
                      <RiLayoutRowLine className="size-3.5" aria-hidden="true" />
                      <span className="hidden lg:inline">{densityLabels[effectiveDensity].split(' ')[0]}</span>
                    </button>
                  </DropdownMenu.Trigger>
                  <DropdownMenu.Portal>
                    <DropdownMenu.Content
                      align="end"
                      sideOffset={4}
                      collisionPadding={12}
                      data-instant-open="true"
                      className="console-popover-surface z-[60] min-w-[152px] rounded-[var(--r-popover,14px)] border border-border bg-popover p-1 text-popover-foreground shadow-lg outline-none"
                    >
                      {(['compact', 'default', 'comfortable'] as const).map((d) => (
                        <DropdownMenu.Item
                          key={d}
                          onSelect={() => setDensity(d)}
                          className="flex cursor-pointer items-center justify-between gap-2 rounded-[6px] border border-transparent px-2 py-1.5 text-xs outline-none select-none data-[highlighted]:border-[var(--dl-control-hover-border,var(--border-control))] data-[highlighted]:bg-accent data-[highlighted]:text-accent-foreground [@media(pointer:coarse)]:min-h-10"
                        >
                          <span>{densityLabels[d]}</span>
                          {effectiveDensity === d && (
                            <RiCheckLine className="size-3.5 text-brand-accent" aria-hidden="true" />
                          )}
                        </DropdownMenu.Item>
                      ))}
                    </DropdownMenu.Content>
                  </DropdownMenu.Portal>
                </DropdownMenu.Root>
              )}

              {showColumnToggle && hideableColumns.length > 0 && !renderAsCards && (
                <DropdownMenu.Root>
                  <DropdownMenu.Trigger asChild>
                    <button
                      type="button"
                      data-slot="column-visibility-trigger"
                      aria-label={isZh ? '切换显示列' : 'Toggle columns'}
                      className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-muted-foreground outline-none transition-colors hover:border-[var(--dl-control-hover-border,var(--border-control))] hover:bg-accent hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring/50 max-md:h-9 [@media(pointer:coarse)]:h-10"
                    >
                      <RiEyeLine className="size-3.5" aria-hidden="true" />
                      <span className="hidden lg:inline">{isZh ? '列显示' : 'Columns'}</span>
                      {autoHiddenCount > 0 && (
                        <span className="rounded-full bg-brand-accent-bg px-1.5 py-0.5 font-mono text-[10px] leading-none font-semibold text-brand-accent-text">
                          +{autoHiddenCount}
                        </span>
                      )}
                    </button>
                  </DropdownMenu.Trigger>
                  <DropdownMenu.Portal>
                    <DropdownMenu.Content
                      align="end"
                      sideOffset={4}
                      collisionPadding={12}
                      data-instant-open="true"
                      className="console-popover-surface z-[60] min-w-[184px] rounded-[var(--r-popover,14px)] border border-border bg-popover p-1 text-popover-foreground shadow-lg outline-none"
                    >
                      <div className="flex items-center justify-between border-b border-border/70 px-2 py-1.5 text-[11px] font-medium text-muted-foreground">
                        <span>{isZh ? '显示列' : 'Columns'}</span>
                        <button
                          type="button"
                          onClick={() => setUserVis(initialColumnVisibility ?? {})}
                          className="cursor-pointer rounded px-1 py-0.5 text-[10.5px] text-brand-accent-text hover:bg-accent"
                        >
                          {isZh ? '重置' : 'Reset'}
                        </button>
                      </div>
                      <div className="max-h-64 overflow-y-auto py-0.5">
                        {hideableColumns.map((col) => {
                          const visible = col.getIsVisible()
                          const strHeader =
                            typeof col.columnDef.header === 'string'
                              ? col.columnDef.header
                              : undefined
                          const metaLabel = col.columnDef.meta?.label
                          const primary = strHeader ?? metaLabel ?? col.id
                          const alias = metaLabel && metaLabel !== primary ? metaLabel : undefined
                          return (
                            <DropdownMenu.CheckboxItem
                              key={col.id}
                              checked={visible}
                              onCheckedChange={(checked) => col.toggleVisibility(Boolean(checked))}
                              onSelect={(e) => e.preventDefault()}
                              className="flex cursor-pointer items-center justify-between gap-2 rounded-[6px] border border-transparent px-2 py-1.5 text-xs outline-none select-none data-[highlighted]:border-[var(--dl-control-hover-border,var(--border-control))] data-[highlighted]:bg-accent data-[highlighted]:text-accent-foreground [@media(pointer:coarse)]:min-h-10"
                            >
                              <span className="flex min-w-0 items-baseline gap-1.5">
                                <span className="truncate">{primary}</span>
                                {alias && (
                                  <span className="truncate text-[10.5px] text-muted-foreground">
                                    {alias}
                                  </span>
                                )}
                              </span>
                              {visible && (
                                <RiCheckLine
                                  className="size-3.5 shrink-0 text-brand-accent"
                                  aria-hidden="true"
                                />
                              )}
                            </DropdownMenu.CheckboxItem>
                          )
                        })}
                      </div>
                    </DropdownMenu.Content>
                  </DropdownMenu.Portal>
                </DropdownMenu.Root>
              )}
            </div>
            )}
          </div>
        )}

        {/* Active Filter Chips Strip */}
        {activeFilters && activeFilters.length > 0 && (
          <DataTableActiveFilters
            chips={activeFilters}
            isZh={isZh}
            onReset={onResetFilters ? handleClearFilters : undefined}
          />
        )}

        {/* Contextual Bulk Action Bar */}
        {enableRowSelection && selectedOriginalRows.length > 0 && (
          <DataTableBulkBar
            selectedRows={selectedOriginalRows}
            actions={bulkActions}
            isZh={isZh}
            onClear={() => table.resetRowSelection()}
          />
        )}

        {/* Non-destructive Error Banner when stale rows are still readable */}
        {error && displayRows.length > 0 && (
          <div
            role="alert"
            data-slot="data-table-error-banner"
            className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-destructive/25 bg-destructive/8 px-3.5 py-2 text-xs text-destructive"
          >
            <div className="flex min-w-0 items-center gap-2">
              <RiErrorWarningLine className="size-4 shrink-0" aria-hidden="true" />
              <span className="truncate font-medium">{error}</span>
            </div>
            {onRetry && (
              <button
                type="button"
                onClick={onRetry}
                className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-destructive/30 bg-card px-2.5 text-[11px] font-medium text-destructive hover:bg-destructive/10"
              >
                <RiRefreshLine className="size-3" aria-hidden="true" />
                <span>{isZh ? '重试' : 'Retry'}</span>
              </button>
            )}
          </div>
        )}

        {/* Main Content Surface (Refreshing Bar + Scrollable Table OR Mobile Cards) */}
        <div className={joinClass('relative', isFillScroll && 'flex min-h-0 flex-1 flex-col')}>
          <span role="status" aria-live="polite" className="sr-only">
            {refreshing ? (isZh ? '数据刷新中…' : 'Refreshing data…') : ''}
          </span>
          {refreshing && (
            <div
              aria-hidden="true"
              data-slot="data-table-refreshing-bar"
              className="pointer-events-none absolute inset-x-0 top-0 z-30 h-0.5 overflow-hidden bg-brand-accent/15"
            >
              <div className="h-full w-1/3 animate-pulse bg-brand-accent motion-reduce:animate-none" />
            </div>
          )}

          {!renderAsCards && !hasLeftStickyDataCol && seams.left && (
            <div
              aria-hidden="true"
              data-slot="data-table-scroll-fade-left"
              className={joinClass(
                'pointer-events-none absolute inset-y-0 left-0 z-20 w-7 bg-gradient-to-r from-card via-card/75 to-transparent',
                roundTopTable && INNER_TL_RADIUS,
                roundBottomTable && INNER_BL_RADIUS,
              )}
            />
          )}

          {!renderAsCards && !pinActionsColRight && !hasRightStickyDataCol && seams.right && (
            <div
              aria-hidden="true"
              data-slot="data-table-scroll-fade-right"
              className={joinClass(
                'pointer-events-none absolute inset-y-0 right-0 z-20 w-7 bg-gradient-to-l from-card via-card/75 to-transparent',
                roundTopTable && INNER_TR_RADIUS,
                roundBottomTable && INNER_BR_RADIUS,
              )}
            />
          )}

          {!renderAsCards && hasInternalVerticalScroll && seams.bottom && (
            <div
              aria-hidden="true"
              data-slot="data-table-scroll-fade-bottom"
              className={joinClass(
                'pointer-events-none absolute inset-x-0 bottom-0 z-20 h-7 bg-gradient-to-t from-card via-card/75 to-transparent',
                roundBottomTable && INNER_BOTTOM_RADIUS,
              )}
            />
          )}

          {renderAsCards ? (
            isFillScroll ? (
              <div className="scrollbar-slim min-h-0 flex-1 overflow-y-auto overscroll-y-contain">
                {renderCardView()}
              </div>
            ) : (
              renderCardView()
            )
          ) : (
            <div
              ref={scrollerRef}
              data-slot="data-table-scroller"
              data-seam-top={seams.top ? '' : undefined}
              data-seam-bottom={seams.bottom ? '' : undefined}
              data-seam-left={seams.left ? '' : undefined}
              data-seam-right={seams.right ? '' : undefined}
              style={effectiveMaxHeight ? { maxHeight: effectiveMaxHeight } : undefined}
              className={joinClass(
                'scrollbar-slim overflow-x-auto overscroll-x-contain',
                isFillScroll && 'min-h-0 flex-1',
                hasInternalVerticalScroll && 'overflow-y-auto overscroll-y-contain',
                roundTopTable && INNER_TOP_RADIUS,
                roundBottomTable && INNER_BOTTOM_RADIUS,
              )}
            >
              <table
                aria-label={ariaLabel}
                className={joinClass(
                  'w-full border-separate border-spacing-0 text-left',
                  refreshing && 'opacity-70 transition-opacity duration-150',
                  tableClassName,
                )}
              >
                <thead
                  className={joinClass(
                    stickyHeader && 'sticky top-0 z-10',
                    seams.top && 'shadow-xs',
                  )}
                >
                  {(() => {
                    const headerGroups = table.getHeaderGroups()
                    const leafHeaderGroup = headerGroups[headerGroups.length - 1]
                    if (!leafHeaderGroup) return null
                    const firstIsSelection = Boolean(enableRowSelection)
                    const firstIsExpand = !firstIsSelection && Boolean(renderExpandedRow)
                    const firstIsLeading =
                      !firstIsSelection && !firstIsExpand && Boolean(rowLeading)
                    const firstIsDataCol = !firstIsSelection && !firstIsExpand && !firstIsLeading
                    const lastIsActions = hasActionsCol
                    return (
                      <tr key={leafHeaderGroup.id} className={TABLE_HEADER_BG}>
                        {enableRowSelection && (
                          <th
                            data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                            style={
                              hasLeftStickyDataCol ? { left: `${selectionLeftPx}px` } : undefined
                            }
                            className={joinClass(
                              'w-10 min-w-10 max-w-10 border-b border-border px-3 py-2 text-center align-middle',
                              TABLE_HEADER_BG,
                              hasLeftStickyDataCol && 'sticky z-20',
                              roundTopTable && firstIsSelection && INNER_TL_RADIUS,
                            )}
                            aria-label={isZh ? '全选' : 'Select all'}
                          >
                            <RowCheckbox
                              checked={allPageSelected}
                              indeterminate={!allPageSelected && somePageSelected}
                              disabled={selectableDisplayRows.length === 0 || loading}
                              ariaLabel={isZh ? '全选本页' : 'Select all rows'}
                              onChange={handleToggleAllVisibleRows}
                            />
                          </th>
                        )}

                        {renderExpandedRow && (
                          <th
                            data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                            style={hasLeftStickyDataCol ? { left: `${expandLeftPx}px` } : undefined}
                            className={joinClass(
                              'w-8 min-w-8 max-w-8 border-b border-border px-0.5 py-2',
                              TABLE_HEADER_BG,
                              hasLeftStickyDataCol && 'sticky z-20',
                              roundTopTable && firstIsExpand && INNER_TL_RADIUS,
                            )}
                            aria-label={isZh ? '展开' : 'Expand'}
                          />
                        )}

                        {rowLeading && (
                          <th
                            data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                            style={
                              hasLeftStickyDataCol ? { left: `${leadingLeftPx}px` } : undefined
                            }
                            className={joinClass(
                              'w-8 min-w-8 max-w-8 border-b border-border px-1 py-2',
                              TABLE_HEADER_BG,
                              hasLeftStickyDataCol && 'sticky z-20',
                              roundTopTable && firstIsLeading && INNER_TL_RADIUS,
                            )}
                            aria-label={isZh ? '类型' : 'Type'}
                          />
                        )}

                        {leafHeaderGroup.headers.map((header, hIdx) => {
                          const meta = header.column.columnDef.meta
                          const resolvedAlign =
                            meta?.align ?? (meta?.numeric ? 'right' : 'left')
                          const canSort = !header.isPlaceholder && header.column.getCanSort()
                          const sorted = header.column.getIsSorted()
                          const ariaSort = canSort
                            ? sorted === 'asc'
                              ? 'ascending'
                              : sorted === 'desc'
                                ? 'descending'
                                : 'none'
                            : undefined
                          const isStickyLeft = allowStickyLeft && meta?.sticky === 'left'
                          const isStickyRight = allowStickyDataRight && meta?.sticky === 'right'
                          const isLastLeftSticky =
                            isStickyLeft && header.column.id === lastLeftStickyColId
                          const isFirstRightSticky =
                            isStickyRight && header.column.id === firstRightStickyColId
                          const isFirstHeaderCell = firstIsDataCol && hIdx === 0
                          const isLastHeaderCell =
                            !lastIsActions && hIdx === leafHeaderGroup.headers.length - 1
                          const stickyStyle: CSSProperties | undefined = isStickyLeft
                            ? { left: `${leadingUtilityWidthPx}px` }
                            : isStickyRight
                              ? { right: `${rightStickyDataOffsetPx}px` }
                              : undefined
                          return (
                            <th
                              key={header.id}
                              aria-sort={ariaSort}
                              data-sticky={
                                isStickyLeft ? 'left' : isStickyRight ? 'right' : undefined
                              }
                              style={stickyStyle}
                              className={joinClass(
                                'border-b border-border px-3 py-2 text-[11.5px] font-medium whitespace-nowrap text-muted-foreground',
                                TABLE_HEADER_BG,
                                alignClass(resolvedAlign),
                                roundTopTable && isFirstHeaderCell && INNER_TL_RADIUS,
                                roundTopTable && isLastHeaderCell && INNER_TR_RADIUS,
                                isStickyLeft &&
                                  joinClass(
                                    'sticky z-20',
                                    isLastLeftSticky &&
                                      seams.left &&
                                      'border-r border-border shadow-xs',
                                  ),
                                isStickyRight &&
                                  joinClass(
                                    'sticky z-20',
                                    isFirstRightSticky &&
                                      seams.right &&
                                      'border-l border-border shadow-xs',
                                  ),
                                meta?.headerClassName,
                              )}
                            >
                              {header.isPlaceholder ? null : (
                                <table.FlexRender header={header} />
                              )}
                            </th>
                          )
                        })}

                        {hasActionsCol && (
                          <th
                            ref={actionsHeaderRef}
                            data-sticky={pinActionsColRight ? 'right' : undefined}
                            className={joinClass(
                              'w-10 border-b border-border px-2 py-2 text-right',
                              TABLE_HEADER_BG,
                              roundTopTable && lastIsActions && INNER_TR_RADIUS,
                              pinActionsColRight &&
                                joinClass(
                                  'sticky right-0 z-20',
                                  !hasRightStickyDataCol &&
                                    seams.right &&
                                    'border-l border-border shadow-xs',
                                ),
                            )}
                            aria-label={resolvedActionsLabel}
                          />
                        )}
                      </tr>
                    )
                  })()}
                </thead>

                <DataTableRowInteractiveContext.Provider value={true}>
                <tbody
                  aria-busy={loading || undefined}
                  className="[&_tr:not(:last-child)>td]:border-b [&_tr:not(:last-child)>td]:border-border/75"
                >
                  {loading && displayRows.length === 0 ? (
                    Array.from({ length: loadingRows }).map((_, rIdx) => (
                      <tr key={rIdx} className={DENSITY_ROW_HEIGHT[effectiveDensity]}>
                        {Array.from({ length: Math.max(totalCols, 1) }).map((__, cIdx) => (
                          <td key={cIdx} className="px-3 py-2">
                            <div
                              aria-hidden="true"
                              className={joinClass(
                                'larry-shimmer h-3.5 rounded',
                                cIdx % 3 === 0 ? 'w-3/4' : cIdx % 3 === 1 ? 'w-1/2' : 'w-2/3',
                              )}
                            />
                          </td>
                        ))}
                      </tr>
                    ))
                  ) : error && displayRows.length === 0 ? (
                    <tr>
                      <td colSpan={Math.max(totalCols, 1)} className="px-4 py-10 text-center">
                        <div className="mx-auto flex max-w-sm flex-col items-center gap-2">
                          <RiErrorWarningLine className="size-5 text-destructive" aria-hidden="true" />
                          <p className="text-xs font-medium text-foreground">{error}</p>
                          {onRetry && (
                            <button
                              type="button"
                              onClick={onRetry}
                              className="mt-1 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-foreground hover:bg-accent [@media(pointer:coarse)]:h-10"
                            >
                              <RiRefreshLine className="size-3.5" aria-hidden="true" />
                              <span>{isZh ? '重试' : 'Retry'}</span>
                            </button>
                          )}
                        </div>
                      </td>
                    </tr>
                  ) : displayRows.length === 0 ? (
                    <tr>
                      <td colSpan={Math.max(totalCols, 1)} className="px-4 py-12 text-center">
                        <div className="mx-auto flex max-w-sm flex-col items-center gap-1.5">
                          <RiInboxLine
                            className="size-6 text-muted-foreground/60"
                            aria-hidden="true"
                          />
                          <p className="text-[13px] font-medium text-foreground">
                            {filtered
                              ? filteredEmptyTitle ?? (isZh ? '没有匹配的记录' : 'No matching records')
                              : emptyTitle ?? (isZh ? '暂无数据' : 'No records found')}
                          </p>
                          <p className="text-xs text-muted-foreground">
                            {filtered
                              ? filteredEmptyDescription ??
                                (isZh
                                  ? '尝试调整搜索词或清除筛选条件。'
                                  : 'Adjust your search or clear filters to see all rows.')
                              : emptyDescription ??
                                (isZh
                                  ? '调整筛选条件或新增记录以开始使用。'
                                  : 'Adjust your filters or add a new record to get started.')}
                          </p>
                          {filtered ? (
                            <button
                              type="button"
                              onClick={handleClearFilters}
                              className="mt-2 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-foreground hover:bg-accent [@media(pointer:coarse)]:h-10"
                            >
                              <RiRestartLine className="size-3.5" aria-hidden="true" />
                              <span>{isZh ? '清空筛选' : 'Clear filters'}</span>
                            </button>
                          ) : (
                            emptyAction && <div className="mt-2">{emptyAction}</div>
                          )}
                        </div>
                      </td>
                    </tr>
                  ) : (
                    displayRows.map((row, rowIdx) => {
                      const statusTone = rowStatus?.(row.original) ?? 'neutral'
                      const stack = rowStack?.(row.original)
                      const actions = rowActions?.(row.original) ?? []
                      const qActions = quickActions?.(row.original) ?? []
                      const isExpanded = row.getIsExpanded()
                      const isRowSelected = row.getIsSelected()
                      const isDrawerSelected = selectedRowId != null && row.id === selectedRowId
                      const isHighlighted = isDrawerSelected || isRowSelected
                      const clickable = Boolean(onRowClick)
                      const stickyTint = isHighlighted
                        ? SELECTED_STICKY_TINT
                        : ROW_STATUS_STICKY_TINTS[statusTone]
                      const rowTintVars = {
                        '--larry-sticky-tint': stickyTint.tint,
                        '--larry-sticky-hover-tint': stickyTint.hoverTint,
                      } as CSSProperties

                      const stackInSelection = Boolean(enableRowSelection)
                      const stackInExpand = !stackInSelection && Boolean(renderExpandedRow)
                      const stackInLeading = !stackInSelection && !stackInExpand && Boolean(rowLeading)
                      const stackInFirstCell = !stackInSelection && !stackInExpand && !stackInLeading
                      const isLastTableRow =
                        rowIdx === displayRows.length - 1 && !(renderExpandedRow && isExpanded)
                      const roundRowBottom = roundBottomTable && !hasFooterRow && isLastTableRow

                      const stackBarNode =
                        stack && stack.length > 0 ? (
                          <span
                            role="img"
                            aria-label={stack.map((s) => s.label).join(' / ')}
                            data-slot="row-status-stack"
                            className="absolute inset-y-0 left-0 flex w-1 flex-col"
                          >
                            {stack.map((seg) => (
                              <span
                                key={seg.key}
                                className={joinClass(
                                  'min-h-0 flex-1',
                                  STACK_TONE_CLASSES[seg.tone],
                                  seg.hatched && 'opacity-65',
                                )}
                              />
                            ))}
                          </span>
                        ) : null

                      const visibleCells = row.getVisibleCells()

                      return (
                        <Fragment key={row.id}>
                          <tr
                            ref={(el) => {
                              rowRefs.current[rowIdx] = el
                            }}
                            style={rowTintVars}
                            data-slot="data-table-row"
                            data-status={statusTone}
                            data-state={isHighlighted ? 'selected' : undefined}
                            tabIndex={
                              clickable ? (rowIdx === clampedRovingRowIdx ? 0 : -1) : undefined
                            }
                            onFocus={clickable ? () => setRovingRowIdx(rowIdx) : undefined}
                            onClick={clickable ? () => onRowClick?.(row.original) : undefined}
                            onKeyDown={
                              clickable
                                ? (e: ReactKeyboardEvent<HTMLTableRowElement>) => {
                                    if (e.target !== e.currentTarget || isComposingKey(e)) return
                                    if (e.key === 'Enter' || e.key === ' ') {
                                      e.preventDefault()
                                      onRowClick?.(row.original)
                                      return
                                    }
                                    const nextIdx = nextRowRovingIndex(
                                      e.key,
                                      rowIdx,
                                      displayRows.length,
                                    )
                                    if (nextIdx !== null && nextIdx !== rowIdx) {
                                      e.preventDefault()
                                      setRovingRowIdx(nextIdx)
                                      rowRefs.current[nextIdx]?.focus()
                                    }
                                  }
                                : undefined
                            }
                            className={joinClass(
                              'group transition-colors',
                              ROW_STATUS_TEXT_CLASSES[statusTone],
                              isHighlighted
                                ? SELECTED_ROW_BG_CLASS
                                : ROW_STATUS_BG_CLASSES[statusTone],
                              clickable &&
                                'cursor-pointer focus-visible:outline-2 focus-visible:outline-transparent focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring',
                              rowClassName?.(row.original),
                            )}
                          >
                            {enableRowSelection && (
                              <td
                                data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                                style={
                                  hasLeftStickyDataCol
                                    ? { left: `${selectionLeftPx}px` }
                                    : undefined
                                }
                                className={joinClass(
                                  'w-10 min-w-10 max-w-10 px-3 text-center align-middle',
                                  hasLeftStickyDataCol
                                    ? joinClass('sticky z-[2]', STICKY_SURFACE_BASE)
                                    : 'relative',
                                  roundRowBottom && stackInSelection && INNER_BL_RADIUS,
                                )}
                              >
                                {stackInSelection && stackBarNode}
                                <RowCheckbox
                                  checked={isRowSelected}
                                  disabled={!row.getCanSelect()}
                                  ariaLabel={isZh ? '选择此行' : 'Select row'}
                                  onChange={() => row.toggleSelected()}
                                />
                              </td>
                            )}

                            {renderExpandedRow && (
                              <td
                                data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                                style={
                                  hasLeftStickyDataCol ? { left: `${expandLeftPx}px` } : undefined
                                }
                                className={joinClass(
                                  'w-8 min-w-8 max-w-8 px-0.5 text-center align-middle',
                                  hasLeftStickyDataCol
                                    ? joinClass('sticky z-[2]', STICKY_SURFACE_BASE)
                                    : 'relative',
                                  roundRowBottom && stackInExpand && INNER_BL_RADIUS,
                                )}
                              >
                                {stackInExpand && stackBarNode}
                                <button
                                  type="button"
                                  aria-label={
                                    isExpanded
                                      ? isZh
                                        ? '收起行'
                                        : 'Collapse row'
                                      : isZh
                                        ? '展开行'
                                        : 'Expand row'
                                  }
                                  aria-expanded={isExpanded}
                                  onClick={(e) => {
                                    e.stopPropagation()
                                    row.toggleExpanded()
                                  }}
                                  className="inline-flex size-7 cursor-pointer items-center justify-center rounded text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 [@media(pointer:coarse)]:size-8"
                                >
                                  <RiArrowRightSLine
                                    className={joinClass(
                                      'size-3.5 transition-transform duration-150',
                                      isExpanded && 'rotate-90',
                                    )}
                                    aria-hidden="true"
                                  />
                                </button>
                              </td>
                            )}

                            {rowLeading && (
                              <td
                                data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                                style={
                                  hasLeftStickyDataCol
                                    ? { left: `${leadingLeftPx}px` }
                                    : undefined
                                }
                                className={joinClass(
                                  'w-8 min-w-8 max-w-8 px-1 text-center align-middle',
                                  hasLeftStickyDataCol
                                    ? joinClass('sticky z-[2]', STICKY_SURFACE_BASE)
                                    : 'relative',
                                  roundRowBottom && stackInLeading && INNER_BL_RADIUS,
                                )}
                              >
                                {stackInLeading && stackBarNode}
                                {rowLeading(row.original)}
                              </td>
                            )}

                            {visibleCells.map((cell, cellIdx) => {
                              const meta = cell.column.columnDef.meta
                              const resolvedAlign =
                                meta?.align ?? (meta?.numeric ? 'right' : 'left')
                              const isStickyLeft = allowStickyLeft && meta?.sticky === 'left'
                              const isStickyRight = allowStickyDataRight && meta?.sticky === 'right'
                              const isLastLeftSticky =
                                isStickyLeft && cell.column.id === lastLeftStickyColId
                              const isFirstRightSticky =
                                isStickyRight && cell.column.id === firstRightStickyColId
                              const isLastDataCell = cellIdx === visibleCells.length - 1
                              const stickyStyle: CSSProperties | undefined = isStickyLeft
                                ? { left: `${leadingUtilityWidthPx}px` }
                                : isStickyRight
                                  ? { right: `${rightStickyDataOffsetPx}px` }
                                  : undefined
                              return (
                                <td
                                  key={cell.id}
                                  data-sticky={
                                    isStickyLeft ? 'left' : isStickyRight ? 'right' : undefined
                                  }
                                  style={stickyStyle}
                                  className={joinClass(
                                    isStickyLeft || isStickyRight ? 'sticky z-[2]' : 'relative',
                                    'px-3 align-middle [@media(pointer:coarse)]:min-h-11',
                                    DENSITY_ROW_HEIGHT[effectiveDensity],
                                    alignClass(resolvedAlign),
                                    meta?.numeric && 'font-mono tabular-nums',
                                    stackInFirstCell && cellIdx === 0 && stack && stack.length > 0 && 'pl-4',
                                    isLastDataCell && hasActionsCol && 'pr-5',
                                    roundRowBottom && stackInFirstCell && cellIdx === 0 && INNER_BL_RADIUS,
                                    roundRowBottom && !hasActionsCol && isLastDataCell && INNER_BR_RADIUS,
                                    (isStickyLeft || isStickyRight) && STICKY_SURFACE_BASE,
                                    isLastLeftSticky &&
                                      seams.left &&
                                      'border-r border-border shadow-xs',
                                    isFirstRightSticky &&
                                      seams.right &&
                                      'border-l border-border shadow-xs',
                                    meta?.className,
                                  )}
                                >
                                  {stackInFirstCell && cellIdx === 0 && stackBarNode}
                                  <table.FlexRender cell={cell} />
                                </td>
                              )
                            })}

                            {hasActionsCol && (
                              <td
                                data-sticky={pinActionsColRight ? 'right' : undefined}
                                className={joinClass(
                                  'w-10 px-2 text-right align-middle whitespace-nowrap',
                                  roundRowBottom && INNER_BR_RADIUS,
                                  pinActionsColRight &&
                                    joinClass(
                                      'sticky right-0 z-[2]',
                                      STICKY_SURFACE_BASE,
                                      !hasRightStickyDataCol &&
                                        seams.right &&
                                        'border-l border-border shadow-xs',
                                    ),
                                )}
                              >
                                <div
                                  className="inline-flex items-center justify-end gap-0.5"
                                  onClick={(e) => e.stopPropagation()}
                                >
                                  {qActions.map((qa) => (
                                    <button
                                      key={qa.key}
                                      type="button"
                                      disabled={qa.disabled}
                                      aria-label={qa.label}
                                      onClick={qa.onSelect}
                                      className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground opacity-0 outline-none transition-[opacity,background-color,color] duration-150 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] group-focus-within:opacity-100 group-focus-within:delay-0 enabled:hover:bg-accent enabled:hover:text-foreground focus-visible:opacity-100 focus-visible:delay-0 focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-35 max-md:size-9 [@media(hover:none)]:opacity-100 [@media(pointer:coarse)]:size-10"
                                    >
                                      {qa.icon}
                                    </button>
                                  ))}
                                  {actions.length > 0 && (
                                    <RowActionsMenu
                                      actions={actions}
                                      label={resolvedActionsLabel}
                                    />
                                  )}
                                </div>
                              </td>
                            )}
                          </tr>

                          {renderExpandedRow && isExpanded && (
                            <tr data-slot="data-table-expanded" className="bg-muted/35">
                              <td
                                colSpan={Math.max(totalCols, 1)}
                                className={joinClass(
                                  'px-4 py-3',
                                  roundBottomTable &&
                                    !hasFooterRow &&
                                    rowIdx === displayRows.length - 1 &&
                                    INNER_BOTTOM_RADIUS,
                                )}
                              >
                                {renderExpandedRow(row.original)}
                              </td>
                            </tr>
                          )}
                        </Fragment>
                      )
                    })
                  )}
                </tbody>
                </DataTableRowInteractiveContext.Provider>

                {hasFooterRow && !loading && displayRows.length > 0 && (
                  <tfoot
                    data-slot="data-table-tfoot"
                    className={joinClass('sticky bottom-0 z-10 font-medium', TABLE_HEADER_BG)}
                  >
                    {(() => {
                      const footerGroups = table.getFooterGroups()
                      const leafFooter = footerGroups[0]
                      if (!leafFooter) return null
                      const firstIsSelection = Boolean(enableRowSelection)
                      const firstIsExpand = !firstIsSelection && Boolean(renderExpandedRow)
                      const firstIsLeading =
                        !firstIsSelection && !firstIsExpand && Boolean(rowLeading)
                      const firstIsDataCol = !firstIsSelection && !firstIsExpand && !firstIsLeading
                      return (
                        <tr key={leafFooter.id}>
                          {enableRowSelection && (
                            <td
                              data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                              style={
                                hasLeftStickyDataCol ? { left: `${selectionLeftPx}px` } : undefined
                              }
                              className={joinClass(
                                'w-10 min-w-10 max-w-10 border-t border-border px-3 py-2',
                                TABLE_HEADER_BG,
                                hasLeftStickyDataCol && 'sticky z-20',
                                roundBottomTable && firstIsSelection && INNER_BL_RADIUS,
                              )}
                            />
                          )}
                          {renderExpandedRow && (
                            <td
                              data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                              style={
                                hasLeftStickyDataCol ? { left: `${expandLeftPx}px` } : undefined
                              }
                              className={joinClass(
                                'w-8 min-w-8 max-w-8 border-t border-border px-0.5 py-2',
                                TABLE_HEADER_BG,
                                hasLeftStickyDataCol && 'sticky z-20',
                                roundBottomTable && firstIsExpand && INNER_BL_RADIUS,
                              )}
                            />
                          )}
                          {rowLeading && (
                            <td
                              data-sticky={hasLeftStickyDataCol ? 'left' : undefined}
                              style={
                                hasLeftStickyDataCol ? { left: `${leadingLeftPx}px` } : undefined
                              }
                              className={joinClass(
                                'w-8 min-w-8 max-w-8 border-t border-border px-1 py-2',
                                TABLE_HEADER_BG,
                                hasLeftStickyDataCol && 'sticky z-20',
                                roundBottomTable && firstIsLeading && INNER_BL_RADIUS,
                              )}
                            />
                          )}
                          {leafFooter.headers.map((header, fIdx) => {
                            const meta = header.column.columnDef.meta
                            const resolvedAlign =
                              meta?.align ?? (meta?.numeric ? 'right' : 'left')
                            const isStickyLeft = allowStickyLeft && meta?.sticky === 'left'
                            const isStickyRight = allowStickyDataRight && meta?.sticky === 'right'
                            const isLastLeftSticky =
                              isStickyLeft && header.column.id === lastLeftStickyColId
                            const isFirstRightSticky =
                              isStickyRight && header.column.id === firstRightStickyColId
                            const isFirstCell = firstIsDataCol && fIdx === 0
                            const isLastCell =
                              !hasActionsCol && fIdx === leafFooter.headers.length - 1
                            const stickyStyle: CSSProperties | undefined = isStickyLeft
                              ? { left: `${leadingUtilityWidthPx}px` }
                              : isStickyRight
                                ? { right: `${rightStickyDataOffsetPx}px` }
                                : undefined
                            return (
                              <td
                                key={header.id}
                                data-sticky={
                                  isStickyLeft ? 'left' : isStickyRight ? 'right' : undefined
                                }
                                style={stickyStyle}
                                className={joinClass(
                                  'border-t border-border px-3 py-2 text-xs font-semibold text-foreground',
                                  TABLE_HEADER_BG,
                                  alignClass(resolvedAlign),
                                  meta?.numeric && 'font-mono tabular-nums',
                                  roundBottomTable && isFirstCell && INNER_BL_RADIUS,
                                  roundBottomTable && isLastCell && INNER_BR_RADIUS,
                                  isStickyLeft &&
                                    joinClass(
                                      'sticky z-20',
                                      isLastLeftSticky &&
                                        seams.left &&
                                        'border-r border-border shadow-xs',
                                    ),
                                  isStickyRight &&
                                    joinClass(
                                      'sticky z-20',
                                      isFirstRightSticky &&
                                        seams.right &&
                                        'border-l border-border shadow-xs',
                                    ),
                                  meta?.className,
                                )}
                              >
                                {header.isPlaceholder ? null : (
                                  <table.FlexRender footer={header} />
                                )}
                              </td>
                            )
                          })}
                          {hasActionsCol && (
                            <td
                              data-sticky={pinActionsColRight ? 'right' : undefined}
                              className={joinClass(
                                'w-10 border-t border-border px-2 py-2',
                                TABLE_HEADER_BG,
                                roundBottomTable && INNER_BR_RADIUS,
                                pinActionsColRight &&
                                  joinClass(
                                    'sticky right-0 z-20',
                                    !hasRightStickyDataCol &&
                                      seams.right &&
                                      'border-l border-border shadow-xs',
                                  ),
                              )}
                            />
                          )}
                        </tr>
                      )
                    })()}
                  </tfoot>
                )}
              </table>
            </div>
          )}
        </div>

        {/* Multi-Mode, Multi-Style Pagination & Footer (Zero Page-Number Buttons) */}
        {pagination && !loading && !(error && displayRows.length === 0) && (
          <div data-slot="data-table-footer" className="shrink-0">
            {pagination.mode === 'client' && (
              <DataTableSequentialFooter
                variant={pagination.variant ?? 'standard'}
                pageIndex={effectiveClientPagination.pageIndex}
                pageSize={effectiveClientPagination.pageSize}
                total={filteredTotal}
                pageSizeOptions={pagination.pageSizeOptions}
                unit={pagination.unit ?? (isZh ? '条' : 'rows')}
                isZh={isZh}
                breakpoint={breakpoint}
                disabled={refreshing}
                onPageChange={(idx) =>
                  setClientPagination({
                    pageIndex: idx,
                    pageSize: effectiveClientPagination.pageSize,
                  })
                }
                onPageSizeChange={(size) =>
                  setClientPagination({ pageIndex: 0, pageSize: size })
                }
              />
            )}

            {pagination.mode === 'offset' && (
              <DataTableSequentialFooter
                variant={pagination.variant ?? 'standard'}
                pageIndex={pagination.pageIndex}
                pageSize={pagination.pageSize}
                total={pagination.total}
                totalIsLowerBound={pagination.totalIsLowerBound}
                hasNext={pagination.hasNext}
                sequential={pagination.sequential}
                pageSizeOptions={pagination.pageSizeOptions}
                unit={pagination.unit ?? (isZh ? '条' : 'rows')}
                isZh={isZh}
                breakpoint={breakpoint}
                disabled={refreshing}
                onPageChange={pagination.onPageChange}
                onPageSizeChange={pagination.onPageSizeChange}
              />
            )}

            {pagination.mode === 'cursor' && (
              <DataTableCursorFooter
                variant={pagination.variant ?? 'standard'}
                hasPrev={pagination.hasPrev}
                hasNext={pagination.hasNext}
                pageSize={pagination.pageSize}
                pageSizeOptions={pagination.pageSizeOptions}
                pageRowCount={pagination.pageRowCount ?? displayRows.length}
                summary={pagination.summary}
                totalState={pagination.totalState}
                unit={pagination.unit ?? (isZh ? '条' : 'rows')}
                isZh={isZh}
                breakpoint={breakpoint}
                disabled={refreshing}
                onPrev={pagination.onPrev}
                onNext={pagination.onNext}
                onFirst={pagination.onFirst}
                onLast={pagination.onLast}
                onPageSizeChange={pagination.onPageSizeChange}
              />
            )}

            {pagination.mode === 'load-more' && (
              <DataTableLoadMoreFooter
                shownCount={displayRows.length}
                totalCount={
                  pagination.total ??
                  (pagination.hasMore === undefined ? filteredTotal : undefined)
                }
                initialCount={loadMoreInitial}
                step={loadMoreStep}
                hasMore={
                  pagination.hasMore ?? displayRows.length < (pagination.total ?? filteredTotal)
                }
                loadingMore={pagination.loadingMore}
                disabled={refreshing}
                unit={pagination.unit ?? (isZh ? '条' : 'rows')}
                isZh={isZh}
                onLoadMore={() => {
                  if (pagination.onLoadMore) pagination.onLoadMore()
                  else setClientLoadMoreCount((c) => c + loadMoreStep)
                }}
                onCollapse={
                  pagination.onCollapse ??
                  (pagination.visibleCount == null
                    ? () => setClientLoadMoreCount(loadMoreInitial)
                    : undefined)
                }
              />
            )}

            {pagination.mode === 'summary-only' && (
              <DataTableSummaryFooter
                count={pagination.total ?? filteredTotal}
                summary={pagination.summary}
                unit={pagination.unit ?? (isZh ? '条' : 'rows')}
                isZh={isZh}
                footerEnd={footerEnd}
              />
            )}
          </div>
        )}
      </div>
    </div>
      </Tooltip.Provider>
    </DataTableTooltipContext.Provider>
  )
}
