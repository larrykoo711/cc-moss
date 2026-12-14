// @larry-ui-source: components/console/data-table-pagination.tsx
/**
 * High-efficiency Sequential / Cursor Pagination & Footer bar for DataTable:
 * - Modes: `client` | `offset` | `cursor` | `load-more` | `summary-only`
 * - Visual variants: `standard` (default) | `split` (bilateral left First/Prev & right Next/Last) | `compact`
 * - Deliberately omits inefficient random page-number arrays (`1 2 3 ... N`) for large datasets
 * - Automatically switches to ergonomic bilateral `split` layout on narrow screens (`breakpoint === 'mobile'`)
 * - Built with Radix Select & Radix Tooltip (zero native `<select>`, zero native `title=`)
 */

import {
  RiArrowDownSLine,
  RiArrowLeftDoubleLine,
  RiArrowLeftSLine,
  RiArrowRightDoubleLine,
  RiArrowRightSLine,
  RiArrowUpSLine,
  RiCheckLine,
  RiInformationLine,
  RiLoader4Line,
} from '@remixicon/react'
import { Select, Tooltip } from 'radix-ui'
import type { ReactNode } from 'react'
import {
  computePageWindow,
  formatPageCountLabel,
  type CursorTotalState,
  type DataTableBreakpoint,
  type DataTablePaginationVariant,
} from './data-table-model'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export interface PageSizePickerProps {
  value: number
  options: readonly number[]
  unit: string
  isZh: boolean
  compact?: boolean
  disabled?: boolean
  onChange: (nextSize: number) => void
}

function PageSizePicker({
  value,
  options,
  unit,
  isZh,
  compact = false,
  disabled = false,
  onChange,
}: Readonly<PageSizePickerProps>) {
  if (options.length <= 1) return null
  return (
    <Select.Root
      value={String(value)}
      disabled={disabled}
      onValueChange={(v) => onChange(Number(v))}
    >
      <Select.Trigger
        data-slot="pagination-size"
        aria-label={isZh ? '每页行数' : 'Rows per page'}
        className={joinClass(
          'inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card font-mono text-xs tabular-nums text-foreground outline-none transition-colors enabled:hover:border-[var(--dl-control-hover-border,var(--border-control))] enabled:hover:bg-accent enabled:hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-45',
          compact
            ? 'h-7 px-2 [@media(pointer:coarse)]:h-9'
            : 'h-8 px-2.5 [@media(pointer:coarse)]:h-10',
        )}
      >
        <Select.Value />
        <Select.Icon asChild>
          <RiArrowDownSLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
        </Select.Icon>
      </Select.Trigger>
      <Select.Portal>
        <Select.Content
          position="popper"
          sideOffset={4}
          collisionPadding={12}
          className="console-popover-surface z-[60] min-w-[104px] overflow-hidden rounded-[var(--r-popover,14px)] border border-border bg-popover p-1 text-xs text-popover-foreground shadow-lg"
        >
          <Select.Viewport>
            {options.map((n) => (
              <Select.Item
                key={n}
                value={String(n)}
                className="flex cursor-pointer items-center justify-between gap-2 rounded-[6px] px-2 py-1.5 font-mono text-xs tabular-nums outline-none select-none data-[highlighted]:bg-accent data-[highlighted]:text-accent-foreground"
              >
                <Select.ItemText>
                  {isZh ? `${n} ${unit}/页` : `${n} / page`}
                </Select.ItemText>
                <Select.ItemIndicator>
                  <RiCheckLine className="size-3.5 text-brand-accent" aria-hidden="true" />
                </Select.ItemIndicator>
              </Select.Item>
            ))}
          </Select.Viewport>
        </Select.Content>
      </Select.Portal>
    </Select.Root>
  )
}

function NavIconButton({
  slot,
  label,
  disabled,
  compact = false,
  onClick,
  children,
}: Readonly<{
  slot: string
  label: string
  disabled: boolean
  compact?: boolean
  onClick: () => void
  children: ReactNode
}>) {
  return (
    <button
      type="button"
      data-slot={`pagination-${slot}`}
      disabled={disabled}
      onClick={onClick}
      aria-label={label}
      className={joinClass(
        'inline-flex shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-foreground outline-none transition-colors enabled:hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-40',
        compact
          ? 'size-7 [@media(pointer:coarse)]:size-9'
          : 'size-8 max-sm:size-9 [@media(pointer:coarse)]:size-10',
      )}
    >
      {children}
    </button>
  )
}

function CursorTotalBadge({
  state,
  unit,
  isZh,
}: Readonly<{
  state: CursorTotalState
  unit: string
  isZh: boolean
}>) {
  if (state.status === 'pending') {
    return (
      <span className="inline-flex items-center gap-1 text-[11px] text-muted-foreground">
        <RiLoader4Line className="size-3 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        <span>{isZh ? '统计总数中…' : 'Counting…'}</span>
      </span>
    )
  }

  if (state.status === 'ready' && typeof state.count === 'number') {
    return (
      <span className="font-mono tabular-nums text-foreground">
        {isZh ? `共 ${state.count.toLocaleString()} ${unit}` : `${state.count.toLocaleString()} total`}
      </span>
    )
  }

  const label =
    state.status === 'timed_out'
      ? isZh
        ? '总数超时'
        : 'Count timed out'
      : state.status === 'busy'
        ? isZh
          ? '统计繁忙'
          : 'Count busy'
        : isZh
          ? '总数不可用'
          : 'Count unavailable'

  const reason = state.reason ?? (isZh ? '当前结果集过大，未计算精确总数' : 'Dataset too large for exact count')

  return (
    <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
      <Tooltip.Root>
        <Tooltip.Trigger asChild>
          <button
            type="button"
            className="inline-flex cursor-help items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            <span>{label}</span>
            <RiInformationLine className="size-3" aria-hidden="true" />
          </button>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content
            sideOffset={6}
            className="console-popover-surface z-50 max-w-xs rounded-lg border border-border bg-popover px-2.5 py-1.5 text-[11px] text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
          >
            {reason}
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </Tooltip.Provider>
  )
}

export interface SequentialPagerFooterProps {
  variant: DataTablePaginationVariant
  pageIndex: number
  pageSize: number
  total: number
  totalIsLowerBound?: boolean
  hasNext?: boolean
  sequential?: boolean
  pageSizeOptions?: readonly number[]
  unit: string
  isZh: boolean
  breakpoint: DataTableBreakpoint
  disabled?: boolean
  footerStart?: ReactNode
  onPageChange: (nextPageIndex: number) => void
  onPageSizeChange?: (nextPageSize: number) => void
}

export function DataTableSequentialFooter({
  variant,
  pageIndex,
  pageSize,
  total,
  totalIsLowerBound = false,
  hasNext,
  sequential = false,
  pageSizeOptions,
  unit,
  isZh,
  breakpoint,
  disabled = false,
  footerStart,
  onPageChange,
  onPageSizeChange,
}: Readonly<SequentialPagerFooterProps>) {
  const win = computePageWindow({
    pageIndex,
    pageSize,
    total,
    totalIsLowerBound,
    sequential,
    hasNext,
  })
  const safeTotal = Math.max(0, Math.floor(total))
  const isEmpty = safeTotal === 0
  const isMobile = breakpoint === 'mobile'
  const showLastBtn = !sequential && !totalIsLowerBound
  const effectiveVariant: DataTablePaginationVariant =
    variant === 'compact' ? 'compact' : variant === 'split' || isMobile ? 'split' : 'standard'

  const pageDisplay = isEmpty ? 0 : win.page
  const pageCountLabel = formatPageCountLabel({
    page: win.page,
    pageCount: win.pageCount,
    total: safeTotal,
    totalIsLowerBound,
  })

  const rangeText = isEmpty
    ? isZh
      ? `共 0 ${unit}`
      : `0 ${unit}`
    : isZh
      ? `${win.from}–${win.to} / 共 ${win.totalLabel} ${unit}`
      : `${win.from}–${win.to} of ${win.totalLabel}`

  // Bilateral split layout: Left [First | Prev] — Center [Page / Range] — Right [Size? | Next | Last]
  if (effectiveVariant === 'split') {
    const showDesktopPicker = !isMobile && Boolean(pageSizeOptions && onPageSizeChange)
    return (
      <div
        data-slot="data-table-pagination"
        data-variant="split"
        className="flex items-center justify-between gap-2 border-t border-border bg-muted/20 px-3 py-2 text-xs text-muted-foreground"
      >
        <div className="flex shrink-0 items-center gap-1" data-slot="pagination-left">
          <NavIconButton
            slot="first"
            label={isZh ? '首页' : 'First page'}
            disabled={disabled || !win.canPrev}
            onClick={() => onPageChange(0)}
          >
            <RiArrowLeftDoubleLine className="size-4" aria-hidden="true" />
          </NavIconButton>
          <NavIconButton
            slot="prev"
            label={isZh ? '上一页' : 'Previous page'}
            disabled={disabled || !win.canPrev}
            onClick={() => onPageChange(win.pageIndex - 1)}
          >
            <RiArrowLeftSLine className="size-4" aria-hidden="true" />
          </NavIconButton>
        </div>

        <div className="flex min-w-0 flex-col items-center justify-center text-center leading-tight">
          <span
            data-slot="pagination-page"
            className="font-mono text-xs font-semibold tabular-nums text-foreground"
          >
            {pageDisplay} / {pageCountLabel}
          </span>
          <span
            data-slot="pagination-range"
            className="mt-0.5 max-w-full truncate font-mono text-[10.5px] tabular-nums text-muted-foreground"
          >
            {footerStart ?? rangeText}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5" data-slot="pagination-right">
          {showDesktopPicker && pageSizeOptions && onPageSizeChange && (
            <PageSizePicker
              value={pageSize}
              options={pageSizeOptions}
              unit={unit}
              isZh={isZh}
              disabled={disabled}
              onChange={onPageSizeChange}
            />
          )}
          <div className="flex items-center gap-1">
            <NavIconButton
              slot="next"
              label={isZh ? '下一页' : 'Next page'}
              disabled={disabled || !win.canNext}
              onClick={() => onPageChange(win.pageIndex + 1)}
            >
              <RiArrowRightSLine className="size-4" aria-hidden="true" />
            </NavIconButton>
            {showLastBtn && (
              <NavIconButton
                slot="last"
                label={isZh ? '最后一页' : 'Last page'}
                disabled={disabled || !win.canLast}
                onClick={() => onPageChange(win.pageCount - 1)}
              >
                <RiArrowRightDoubleLine className="size-4" aria-hidden="true" />
              </NavIconButton>
            )}
          </div>
        </div>
      </div>
    )
  }

  if (effectiveVariant === 'compact') {
    return (
      <div
        data-slot="data-table-pagination"
        data-variant="compact"
        className="flex items-center justify-between gap-2 border-t border-border bg-muted/20 px-3 py-1.5 text-xs text-muted-foreground"
      >
        <span data-slot="pagination-range" className="truncate font-mono text-[11px] tabular-nums">
          {footerStart ?? rangeText}
        </span>

        <div className="flex shrink-0 items-center gap-1">
          <NavIconButton
            slot="prev"
            label={isZh ? '上一页' : 'Previous page'}
            disabled={disabled || !win.canPrev}
            compact
            onClick={() => onPageChange(win.pageIndex - 1)}
          >
            <RiArrowLeftSLine className="size-3.5" aria-hidden="true" />
          </NavIconButton>
          <span
            data-slot="pagination-page"
            className="min-w-[3.2rem] text-center font-mono text-[11px] font-medium tabular-nums text-foreground"
          >
            {pageDisplay}/{pageCountLabel}
          </span>
          <NavIconButton
            slot="next"
            label={isZh ? '下一页' : 'Next page'}
            disabled={disabled || !win.canNext}
            compact
            onClick={() => onPageChange(win.pageIndex + 1)}
          >
            <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
          </NavIconButton>
        </div>
      </div>
    )
  }

  // Default: `standard` desktop/tablet console pagination footer (zero page-number array)
  return (
    <div
      data-slot="data-table-pagination"
      data-variant="standard"
      className="flex items-center justify-between gap-2 border-t border-border bg-muted/20 px-3.5 py-2 text-xs text-muted-foreground"
    >
      <span data-slot="pagination-range" className="truncate font-mono tabular-nums">
        {footerStart ?? rangeText}
      </span>

      <div className="flex shrink-0 items-center gap-1.5">
        {pageSizeOptions && onPageSizeChange && (
          <PageSizePicker
            value={pageSize}
            options={pageSizeOptions}
            unit={unit}
            isZh={isZh}
            disabled={disabled}
            onChange={onPageSizeChange}
          />
        )}

        <span
          data-slot="pagination-page"
          className="min-w-[3.5rem] text-center font-mono text-xs font-medium tabular-nums text-foreground"
        >
          {pageDisplay} / {pageCountLabel}
        </span>

        <div className="flex items-center gap-1">
          <NavIconButton
            slot="first"
            label={isZh ? '首页' : 'First page'}
            disabled={disabled || !win.canPrev}
            onClick={() => onPageChange(0)}
          >
            <RiArrowLeftDoubleLine className="size-4" aria-hidden="true" />
          </NavIconButton>
          <NavIconButton
            slot="prev"
            label={isZh ? '上一页' : 'Previous page'}
            disabled={disabled || !win.canPrev}
            onClick={() => onPageChange(win.pageIndex - 1)}
          >
            <RiArrowLeftSLine className="size-4" aria-hidden="true" />
          </NavIconButton>
          <NavIconButton
            slot="next"
            label={isZh ? '下一页' : 'Next page'}
            disabled={disabled || !win.canNext}
            onClick={() => onPageChange(win.pageIndex + 1)}
          >
            <RiArrowRightSLine className="size-4" aria-hidden="true" />
          </NavIconButton>
          {showLastBtn && (
            <NavIconButton
              slot="last"
              label={isZh ? '最后一页' : 'Last page'}
              disabled={disabled || !win.canLast}
              onClick={() => onPageChange(win.pageCount - 1)}
            >
              <RiArrowRightDoubleLine className="size-4" aria-hidden="true" />
            </NavIconButton>
          )}
        </div>
      </div>
    </div>
  )
}

export function DataTableCursorFooter({
  variant = 'standard',
  hasPrev,
  hasNext,
  pageSize,
  pageSizeOptions,
  pageRowCount,
  summary,
  totalState,
  unit,
  isZh,
  breakpoint,
  disabled = false,
  onPrev,
  onNext,
  onFirst,
  onLast,
  onPageSizeChange,
}: Readonly<{
  variant?: DataTablePaginationVariant
  hasPrev: boolean
  hasNext: boolean
  pageSize?: number
  pageSizeOptions?: readonly number[]
  pageRowCount: number
  summary?: string
  totalState?: CursorTotalState
  unit: string
  isZh: boolean
  breakpoint: DataTableBreakpoint
  disabled?: boolean
  onPrev: () => void
  onNext: () => void
  onFirst?: () => void
  onLast?: () => void
  onPageSizeChange?: (nextPageSize: number) => void
}>) {
  const isMobile = breakpoint === 'mobile'
  const effectiveVariant: DataTablePaginationVariant =
    variant === 'compact' ? 'compact' : variant === 'split' || isMobile ? 'split' : 'standard'
  const summaryLabel =
    summary ?? (isZh ? `本页 ${pageRowCount} ${unit}` : `${pageRowCount} ${unit}`)

  if (effectiveVariant === 'split') {
    const showDesktopPicker =
      !isMobile && pageSize != null && Boolean(pageSizeOptions && onPageSizeChange)
    return (
      <div
        data-slot="data-table-pagination"
        data-variant="cursor-split"
        className="flex items-center justify-between gap-2 border-t border-border bg-muted/20 px-3 py-2 text-xs text-muted-foreground"
      >
        <div className="flex shrink-0 items-center gap-1" data-slot="pagination-left">
          {onFirst && (
            <NavIconButton
              slot="first"
              label={isZh ? '首页' : 'First page'}
              disabled={disabled || !hasPrev}
              onClick={onFirst}
            >
              <RiArrowLeftDoubleLine className="size-4" aria-hidden="true" />
            </NavIconButton>
          )}
          <NavIconButton
            slot="prev"
            label={isZh ? '上一页' : 'Previous page'}
            disabled={disabled || !hasPrev}
            onClick={onPrev}
          >
            <RiArrowLeftSLine className="size-4" aria-hidden="true" />
          </NavIconButton>
        </div>

        <div className="flex min-w-0 flex-col items-center justify-center text-center leading-tight">
          <span className="max-w-full truncate font-mono text-xs font-medium tabular-nums text-foreground">
            {summaryLabel}
          </span>
          {totalState && (
            <div className="mt-0.5 max-w-full">
              <CursorTotalBadge state={totalState} unit={unit} isZh={isZh} />
            </div>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1.5" data-slot="pagination-right">
          {showDesktopPicker && pageSize != null && pageSizeOptions && onPageSizeChange && (
            <PageSizePicker
              value={pageSize}
              options={pageSizeOptions}
              unit={unit}
              isZh={isZh}
              disabled={disabled}
              onChange={onPageSizeChange}
            />
          )}
          <div className="flex items-center gap-1">
            <NavIconButton
              slot="next"
              label={isZh ? '下一页' : 'Next page'}
              disabled={disabled || !hasNext}
              onClick={onNext}
            >
              <RiArrowRightSLine className="size-4" aria-hidden="true" />
            </NavIconButton>
            {onLast && (
              <NavIconButton
                slot="last"
                label={isZh ? '最后一页' : 'Last page'}
                disabled={disabled || !hasNext}
                onClick={onLast}
              >
                <RiArrowRightDoubleLine className="size-4" aria-hidden="true" />
              </NavIconButton>
            )}
          </div>
        </div>
      </div>
    )
  }

  if (effectiveVariant === 'compact') {
    return (
      <div
        data-slot="data-table-pagination"
        data-variant="cursor-compact"
        className="flex items-center justify-between gap-2 border-t border-border bg-muted/20 px-3 py-1.5 text-xs text-muted-foreground"
      >
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="truncate font-mono text-[11px] tabular-nums">{summaryLabel}</span>
          {totalState && (
            <>
              <span aria-hidden="true" className="shrink-0 text-border">
                ·
              </span>
              <span className="shrink-0">
                <CursorTotalBadge state={totalState} unit={unit} isZh={isZh} />
              </span>
            </>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <NavIconButton
            slot="prev"
            label={isZh ? '上一页' : 'Previous page'}
            disabled={disabled || !hasPrev}
            compact
            onClick={onPrev}
          >
            <RiArrowLeftSLine className="size-3.5" aria-hidden="true" />
          </NavIconButton>
          <NavIconButton
            slot="next"
            label={isZh ? '下一页' : 'Next page'}
            disabled={disabled || !hasNext}
            compact
            onClick={onNext}
          >
            <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
          </NavIconButton>
        </div>
      </div>
    )
  }

  return (
    <div
      data-slot="data-table-pagination"
      data-variant="cursor"
      className="flex items-center justify-between gap-2 border-t border-border bg-muted/20 px-3.5 py-2 text-xs text-muted-foreground"
    >
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <span className="font-mono tabular-nums">{summaryLabel}</span>
        {totalState && (
          <>
            <span aria-hidden="true" className="text-border">
              ·
            </span>
            <CursorTotalBadge state={totalState} unit={unit} isZh={isZh} />
          </>
        )}
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        {pageSize != null && pageSizeOptions && onPageSizeChange && (
          <PageSizePicker
            value={pageSize}
            options={pageSizeOptions}
            unit={unit}
            isZh={isZh}
            disabled={disabled}
            onChange={onPageSizeChange}
          />
        )}

        <div className="flex items-center gap-1">
          {onFirst && (
            <NavIconButton
              slot="first"
              label={isZh ? '首页' : 'First page'}
              disabled={disabled || !hasPrev}
              onClick={onFirst}
            >
              <RiArrowLeftDoubleLine className="size-4" aria-hidden="true" />
            </NavIconButton>
          )}
          <NavIconButton
            slot="prev"
            label={isZh ? '上一页' : 'Previous page'}
            disabled={disabled || !hasPrev}
            onClick={onPrev}
          >
            <RiArrowLeftSLine className="size-4" aria-hidden="true" />
          </NavIconButton>
          <NavIconButton
            slot="next"
            label={isZh ? '下一页' : 'Next page'}
            disabled={disabled || !hasNext}
            onClick={onNext}
          >
            <RiArrowRightSLine className="size-4" aria-hidden="true" />
          </NavIconButton>
          {onLast && (
            <NavIconButton
              slot="last"
              label={isZh ? '最后一页' : 'Last page'}
              disabled={disabled || !hasNext}
              onClick={onLast}
            >
              <RiArrowRightDoubleLine className="size-4" aria-hidden="true" />
            </NavIconButton>
          )}
        </div>
      </div>
    </div>
  )
}

export function DataTableLoadMoreFooter({
  shownCount,
  totalCount,
  initialCount,
  step,
  hasMore,
  loadingMore = false,
  disabled = false,
  unit,
  isZh,
  onLoadMore,
  onCollapse,
}: Readonly<{
  shownCount: number
  totalCount?: number
  initialCount: number
  step: number
  hasMore: boolean
  loadingMore?: boolean
  disabled?: boolean
  unit: string
  isZh: boolean
  onLoadMore: () => void
  onCollapse?: () => void
}>) {
  const canCollapse = Boolean(onCollapse) && shownCount > initialCount
  const hasKnownTotal =
    totalCount != null && (!hasMore || totalCount > shownCount)
  const remaining = hasKnownTotal ? Math.max(0, totalCount - shownCount) : 0
  const nextBatch = remaining > 0 ? Math.min(step, remaining) : step
  const rangeText = hasKnownTotal
    ? isZh
      ? `已展示 ${shownCount.toLocaleString()} / ${totalCount.toLocaleString()} ${unit}`
      : `Showing ${shownCount.toLocaleString()} of ${totalCount.toLocaleString()}`
    : isZh
      ? `已展示 ${shownCount.toLocaleString()} ${unit}`
      : `Showing ${shownCount.toLocaleString()}`

  return (
    <div
      data-slot="data-table-pagination"
      data-variant="load-more"
      className="flex flex-wrap items-center justify-between gap-2 border-t border-border bg-muted/20 px-3.5 py-2 text-xs text-muted-foreground"
    >
      <span data-slot="pagination-range" className="font-mono tabular-nums">
        {rangeText}
      </span>

      <div className="flex items-center gap-1.5">
        {hasMore && (
          <button
            type="button"
            data-slot="pagination-load-more"
            disabled={disabled || loadingMore}
            onClick={onLoadMore}
            className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-foreground outline-none transition-colors enabled:hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 max-sm:h-9 [@media(pointer:coarse)]:h-10"
          >
            {loadingMore ? (
              <RiLoader4Line className="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            ) : (
              <RiArrowDownSLine className="size-3.5" aria-hidden="true" />
            )}
            <span>{isZh ? `查看更多 (+${nextBatch})` : `Show more (+${nextBatch})`}</span>
          </button>
        )}
        {canCollapse && (
          <button
            type="button"
            data-slot="pagination-collapse"
            disabled={disabled || loadingMore}
            onClick={onCollapse}
            className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-transparent px-2.5 text-xs font-medium text-muted-foreground outline-none transition-colors enabled:hover:bg-accent enabled:hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-45 max-sm:h-9 [@media(pointer:coarse)]:h-10"
          >
            <RiArrowUpSLine className="size-3.5" aria-hidden="true" />
            <span>{isZh ? `收起至 ${initialCount}` : `Collapse to ${initialCount}`}</span>
          </button>
        )}
      </div>
    </div>
  )
}

export function DataTableSummaryFooter({
  count,
  summary,
  unit,
  isZh,
  footerEnd,
}: Readonly<{
  count: number
  summary?: string
  unit: string
  isZh: boolean
  footerEnd?: ReactNode
}>) {
  return (
    <div
      data-slot="data-table-pagination"
      data-variant="summary-only"
      className="flex flex-wrap items-center justify-between gap-2 border-t border-border bg-muted/20 px-3.5 py-2 text-xs text-muted-foreground"
    >
      <span className="font-mono tabular-nums">
        {summary ?? (isZh ? `共 ${count.toLocaleString()} ${unit}` : `${count.toLocaleString()} rows`)}
      </span>
      {footerEnd && <div className="flex items-center gap-2">{footerEnd}</div>}
    </div>
  )
}
