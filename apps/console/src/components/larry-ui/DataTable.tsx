import {
  RiArrowDownSLine,
  RiArrowLeftSLine,
  RiArrowRightSLine,
  RiArrowUpDownLine,
  RiArrowUpSLine,
  RiInboxLine,
} from '@remixicon/react'
import {
  columnVisibilityFeature,
  createColumnHelper,
  createPaginatedRowModel,
  createSortedRowModel,
  metaHelper,
  rowPaginationFeature,
  rowSortingFeature,
  sortFn_alphanumeric,
  sortFn_basic,
  sortFn_datetime,
  sortFn_text,
  tableFeatures,
  useTable,
  type ColumnDef,
  type OnChangeFn,
  type PaginationState,
  type RowData,
  type SortingState,
} from '@tanstack/react-table'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { isComposingKey } from '../../larry-ui/hooks/use-composed-input'

export interface MossTableColumnMeta {
  align?: 'left' | 'right' | 'center'
  numeric?: boolean
  headerClassName?: string
  cellClassName?: string
}

export const mossTableFeatures = tableFeatures({
  columnVisibilityFeature,
  rowSortingFeature,
  rowPaginationFeature,
  sortedRowModel: createSortedRowModel(),
  paginatedRowModel: createPaginatedRowModel(),
  sortFns: {
    alphanumeric: sortFn_alphanumeric,
    text: sortFn_text,
    datetime: sortFn_datetime,
    basic: sortFn_basic,
  },
  columnMeta: metaHelper<MossTableColumnMeta>(),
})

export type MossTableFeatureSet = typeof mossTableFeatures

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type MossTableColumnDef<TData extends RowData, TValue = any> = ColumnDef<
  MossTableFeatureSet,
  TData,
  TValue
>

export function createMossTableColumns<TData extends RowData>() {
  return createColumnHelper<MossTableFeatureSet, TData>()
}

export type GateBarTone = 'crimson' | 'amber' | 'moss' | 'primary' | null

export interface DataTableProps<TData extends RowData> {
  data: readonly TData[]
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  columns: MossTableColumnDef<TData, any>[]
  getRowId?: (row: TData, index: number) => string
  getRowGateTone?: (row: TData) => GateBarTone
  selectedRowId?: string | null
  onRowClick?: (row: TData) => void
  toolbarLeft?: ReactNode
  toolbarRight?: ReactNode
  loading?: boolean
  emptyTitle?: string
  emptyDescription?: string
  footerHint?: ReactNode
  ariaLabel?: string
  /** Optional server-side pagination. When omitted, uses client-side pagination. */
  manualPagination?: {
    page: number
    pageSize: number
    total: number
    onPageChange: (nextPage: number) => void
  }
  /** Optional controlled sorting (required to enable sorting when `manualPagination` is active). */
  sorting?: SortingState
  onSortingChange?: OnChangeFn<SortingState>
  defaultPageSize?: number
  /** Lock card to remaining flex viewport height with pinned toolbar, sticky thead, and pinned pagination footer. */
  fillHeight?: boolean
  className?: string
}

const GATE_BAR_CLASS: Record<Exclude<GateBarTone, null>, string> = {
  crimson: 'bg-crimson',
  amber: 'bg-amber',
  moss: 'bg-moss',
  primary: 'bg-primary',
}

/**
 * Authentic TanStack Table v9 DataTable wrapper for Warm Moss Studio:
 * - Left 4px gate bar support for security/status scanning
 * - Single-row non-wrapping scroll container
 * - Toolbar left/right slots + clean pagination footer
 */
export function DataTable<TData extends RowData>({
  data,
  columns,
  getRowId,
  getRowGateTone,
  selectedRowId,
  onRowClick,
  toolbarLeft,
  toolbarRight,
  loading = false,
  emptyTitle = '暂无记录',
  emptyDescription = '调整筛选条件或稍后刷新重试',
  footerHint,
  ariaLabel = '数据列表',
  manualPagination,
  sorting: controlledSorting,
  onSortingChange,
  defaultPageSize = 10,
  fillHeight = false,
  className,
}: Readonly<DataTableProps<TData>>) {
  const [internalSorting, setInternalSorting] = useState<SortingState>([])
  const [clientPagination, setClientPagination] = useState<PaginationState>({
    pageIndex: 0,
    pageSize: defaultPageSize,
  })

  const tableData = useMemo(() => [...data], [data])
  const isManual = Boolean(manualPagination)
  const sortingEnabled = !isManual || Boolean(onSortingChange)
  const resolvedSorting = controlledSorting ?? internalSorting
  const clientPageSize = Math.max(1, clientPagination.pageSize)
  const clientTotalPages = Math.max(1, Math.ceil(tableData.length / clientPageSize))
  const safePageIndex = Math.min(clientPagination.pageIndex, clientTotalPages - 1)
  const clampedClientPagination = useMemo<PaginationState>(
    () =>
      safePageIndex === clientPagination.pageIndex
        ? clientPagination
        : { ...clientPagination, pageIndex: safePageIndex },
    [clientPagination, safePageIndex],
  )

  useEffect(() => {
    if (isManual) return
    if (clientPagination.pageIndex > clientTotalPages - 1) {
      setClientPagination((prev) => ({
        ...prev,
        pageIndex: Math.max(0, clientTotalPages - 1),
      }))
    }
  }, [isManual, clientPagination.pageIndex, clientTotalPages])

  // Delay shimmer rows by 150ms so fast localhost transitions never flash a skeleton list.
  const [showSkeleton, setShowSkeleton] = useState(false)
  useEffect(() => {
    if (!loading || data.length > 0) {
      setShowSkeleton(false)
      return
    }
    const timer = window.setTimeout(() => setShowSkeleton(true), 150)
    return () => window.clearTimeout(timer)
  }, [loading, data.length])

  const table = useTable({
    features: mossTableFeatures,
    data: tableData,
    columns,
    getRowId: getRowId ? (row, idx) => getRowId(row, idx) : undefined,
    enableSorting: sortingEnabled,
    manualSorting: isManual && Boolean(onSortingChange),
    state: {
      ...(sortingEnabled ? { sorting: resolvedSorting } : {}),
      ...(isManual ? {} : { pagination: clampedClientPagination }),
    },
    ...(sortingEnabled ? { onSortingChange: onSortingChange ?? setInternalSorting } : {}),
    ...(isManual ? {} : { onPaginationChange: setClientPagination }),
    manualPagination: isManual,
  })

  const rows = table.getRowModel().rows
  const pageSize = manualPagination ? manualPagination.pageSize : clientPageSize
  const totalCount = manualPagination ? manualPagination.total : tableData.length
  const totalPages = manualPagination
    ? Math.max(1, Math.ceil(totalCount / Math.max(1, pageSize)))
    : clientTotalPages
  const currentPage = manualPagination
    ? Math.min(Math.max(0, manualPagination.page), totalPages - 1)
    : safePageIndex

  const handlePrevPage = () => {
    const next = Math.max(0, currentPage - 1)
    if (manualPagination) {
      manualPagination.onPageChange(next)
    } else {
      setClientPagination((p) => ({ ...p, pageIndex: next }))
    }
  }

  const handleNextPage = () => {
    const next = Math.min(totalPages - 1, currentPage + 1)
    if (manualPagination) {
      manualPagination.onPageChange(next)
    } else {
      setClientPagination((p) => ({ ...p, pageIndex: next }))
    }
  }

  const hasToolbar = Boolean(toolbarLeft || toolbarRight)

  return (
    <div
      data-slot="moss-data-table"
      data-fill-height={fillHeight ? 'true' : undefined}
      className={[
        'w-full min-w-0 overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]',
        fillHeight && 'flex min-h-0 flex-1 flex-col',
        className,
      ]
        .filter(Boolean)
        .join(' ')}
    >
      {hasToolbar && (
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-border bg-card px-3.5 py-2.5">
          <div className="flex flex-wrap items-center gap-2">{toolbarLeft}</div>
          <div className="flex items-center gap-2">{toolbarRight}</div>
        </div>
      )}

      <div
        className={[
          'scrollbar-slim min-w-0 overscroll-contain',
          fillHeight ? 'min-h-0 flex-1 overflow-auto' : 'overflow-x-auto',
        ].join(' ')}
      >
        <table aria-label={ariaLabel} className="w-full border-collapse text-[12.5px]">
          <thead
            className={
              fillHeight
                ? 'sticky top-0 z-10 bg-surface-stage shadow-[inset_0_-1px_0_var(--border)]'
                : 'bg-surface-stage'
            }
          >
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id} className="border-b border-border">
                {headerGroup.headers.map((header, idx) => {
                  const meta = header.column.columnDef.meta
                  const align = meta?.align ?? (meta?.numeric ? 'right' : 'left')
                  const canSort =
                    sortingEnabled && !header.isPlaceholder && header.column.getCanSort()
                  const sorted = header.column.getIsSorted()

                  return (
                    <th
                      key={header.id}
                      className={[
                        'px-3.5 py-2.5 text-xs font-semibold whitespace-nowrap text-muted-foreground select-none',
                        idx === 0 && 'pl-4',
                        align === 'right' && 'text-right',
                        align === 'center' && 'text-center',
                        align === 'left' && 'text-left',
                        meta?.headerClassName,
                      ]
                        .filter(Boolean)
                        .join(' ')}
                    >
                      {header.isPlaceholder ? null : canSort ? (
                        <button
                          type="button"
                          onClick={header.column.getToggleSortingHandler()}
                          className="inline-flex cursor-pointer items-center gap-1 text-muted-foreground transition-colors hover:text-primary-ink"
                        >
                          <table.FlexRender header={header} />
                          {sorted === 'asc' ? (
                            <RiArrowUpSLine className="size-3.5" aria-hidden="true" />
                          ) : sorted === 'desc' ? (
                            <RiArrowDownSLine className="size-3.5" aria-hidden="true" />
                          ) : (
                            <RiArrowUpDownLine className="size-3 opacity-50" aria-hidden="true" />
                          )}
                        </button>
                      ) : (
                        <table.FlexRender header={header} />
                      )}
                    </th>
                  )
                })}
              </tr>
            ))}
          </thead>

          <tbody>
            {loading && rows.length === 0 ? (
              showSkeleton ? (
                Array.from({ length: 5 }).map((_, rIdx) => (
                  <tr key={rIdx} className="border-b border-border last:border-b-0">
                    {columns.map((_, cIdx) => (
                      <td key={cIdx} className="px-3.5 py-3">
                        <div className="larry-shimmer h-4 w-24 rounded" />
                      </td>
                    ))}
                  </tr>
                ))
              ) : (
                <tr>
                  <td colSpan={Math.max(1, columns.length)} className="h-48" aria-busy="true" />
                </tr>
              )
            ) : rows.length === 0 ? (
              <tr>
                <td colSpan={Math.max(1, columns.length)} className="px-6 py-12 text-center">
                  <div className="mx-auto flex max-w-xs flex-col items-center gap-1.5 text-muted-foreground">
                    <RiInboxLine className="size-6 opacity-60" aria-hidden="true" />
                    <div className="text-[13px] font-semibold text-foreground">{emptyTitle}</div>
                    <div className="text-xs">{emptyDescription}</div>
                  </div>
                </td>
              </tr>
            ) : (
              rows.map((row) => {
                const rowId = row.id
                const selected = selectedRowId != null && selectedRowId === rowId
                const gateTone = getRowGateTone ? getRowGateTone(row.original) : null
                const clickable = Boolean(onRowClick)

                return (
                  <tr
                    key={rowId}
                    data-state={selected ? 'selected' : undefined}
                    tabIndex={clickable ? 0 : undefined}
                    onClick={clickable ? () => onRowClick?.(row.original) : undefined}
                    onKeyDown={
                      clickable
                        ? (e) => {
                            if (e.target !== e.currentTarget || isComposingKey(e)) return
                            if (e.key === 'Enter' || e.key === ' ') {
                              e.preventDefault()
                              onRowClick?.(row.original)
                            }
                          }
                        : undefined
                    }
                    className={[
                      'border-b border-border transition-colors duration-120 last:border-b-0',
                      clickable && 'cursor-pointer hover:bg-primary-soft/65',
                      selected && 'bg-primary-soft',
                    ]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    {row.getVisibleCells().map((cell, cIdx) => {
                      const meta = cell.column.columnDef.meta
                      const align = meta?.align ?? (meta?.numeric ? 'right' : 'left')
                      return (
                        <td
                          key={cell.id}
                          className={[
                            'relative px-3.5 py-2.5 align-middle whitespace-nowrap',
                            cIdx === 0 && 'pl-4',
                            align === 'right' && 'text-right',
                            align === 'center' && 'text-center',
                            meta?.numeric && 'font-mono tabular-nums',
                            meta?.cellClassName,
                          ]
                            .filter(Boolean)
                            .join(' ')}
                        >
                          {cIdx === 0 && gateTone && (
                            <span
                              aria-hidden="true"
                              className={[
                                'absolute top-1 bottom-1 left-0 w-1 rounded-r-sm',
                                GATE_BAR_CLASS[gateTone],
                              ].join(' ')}
                            />
                          )}
                          <table.FlexRender cell={cell} />
                        </td>
                      )
                    })}
                  </tr>
                )
              })
            )}
          </tbody>
        </table>
      </div>

      <div className="flex shrink-0 items-center justify-between gap-2 border-t border-border bg-card-soft px-3 py-2 text-xs text-muted-foreground sm:px-3.5">
        <div className="min-w-0 truncate tabular-nums">
          {footerHint ?? `共 ${totalCount} 条记录`}
        </div>
        <div className="flex shrink-0 items-center gap-1.5 sm:gap-2">
          <span className="font-mono text-xs whitespace-nowrap tabular-nums">
            <span className="hidden sm:inline">第 </span>
            {Math.min(currentPage + 1, totalPages)} / {totalPages}
            <span className="hidden sm:inline"> 页</span>
          </span>
          <button
            type="button"
            disabled={currentPage <= 0}
            onClick={handlePrevPage}
            aria-label="上一页"
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-45 sm:px-2.5"
          >
            <RiArrowLeftSLine className="size-3.5" aria-hidden="true" />
            <span className="hidden sm:inline">上一页</span>
          </button>
          <button
            type="button"
            disabled={currentPage + 1 >= totalPages}
            onClick={handleNextPage}
            aria-label="下一页"
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-45 sm:px-2.5"
          >
            <span className="hidden sm:inline">下一页</span>
            <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
    </div>
  )
}
