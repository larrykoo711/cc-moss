// @larry-ui-source: components/console/ranking-bar-table.tsx
import { RiArrowDownSLine, RiMedalFill } from '@remixicon/react'
import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react'
import { isComposingKey } from '../hooks/use-composed-input'
import { DataPanelHeader, DataPanelInspectModal } from './data-display-primitives'

export interface RankingBarRow {
  key: string
  label: string
  icon?: ReactNode
  [key: string]: unknown
}

export interface RankingBarColumn {
  key: string
  label: string
  format: (value: number | null) => ReactNode
  /** Fixed Tailwind width class (defaults to `w-20`) so long labels truncate last. */
  width?: string
  /** Hide this column below `sm` (mobile) so the ranking fits without sideways scroll. */
  hideOnMobile?: boolean
}

export interface RankingBarTableProps {
  title: string
  subtitle?: string
  rows: readonly RankingBarRow[]
  columns: readonly RankingBarColumn[]
  /** Numeric key driving the proportional background share bar behind each row label. */
  shareKey: string
  labelHeader?: string
  /** Key of the remainder row (pinned last and shaded neutral grey). */
  otherKey?: string
  /** Render gold/silver/bronze medals for Top 3 ranks. */
  podium?: boolean
  /** Render a totals summary footer row. */
  totals?: boolean
  /** Collapse list to N initial rows with a soft bottom fade mask and expand button. */
  initialVisibleCount?: number
  /** Enable Grafana-style hover-reveal fullscreen Inspect Modal showing the complete table (default true). */
  inspectable?: boolean
  onRowClick?: (row: RankingBarRow) => void
  className?: string
}

const FADE_MASK: CSSProperties = {
  maskImage: 'linear-gradient(to top, transparent 0.5rem, black 3.5rem)',
  WebkitMaskImage: 'linear-gradient(to top, transparent 0.5rem, black 3.5rem)',
}

const MEDAL_TONES = [
  'text-[var(--rank-gold)]',
  'text-[var(--rank-silver)]',
  'text-[var(--rank-bronze)]',
] as const

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function getNumeric(row: RankingBarRow, key: string): number | null {
  const val = row[key]
  return typeof val === 'number' && Number.isFinite(val) ? val : null
}

/**
 * Ranking share table with proportional inline bars:
 * - Rank column `#` (optional Top-3 podium medals)
 * - Label column backed by proportional inline share bar (`shareOfMax`)
 * - Fixed-width right-aligned `tabular-nums` metric columns with responsive mobile column shedding
 * - Optional collapse-with-fade-mask (`initialVisibleCount`) and totals row
 */
export function RankingBarTable({
  title,
  subtitle,
  rows,
  columns,
  shareKey,
  labelHeader,
  otherKey,
  podium = false,
  totals = true,
  initialVisibleCount,
  inspectable = true,
  onRowClick,
  className,
}: Readonly<RankingBarTableProps>) {
  const [expanded, setExpanded] = useState(false)
  const [inspectOpen, setInspectOpen] = useState(false)
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const hoverTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const clearHoverTimer = () => {
    if (hoverTimerRef.current !== null) {
      clearTimeout(hoverTimerRef.current)
      hoverTimerRef.current = null
    }
  }

  useEffect(() => clearHoverTimer, [])

  const scheduleRowHover = (key: string) => {
    clearHoverTimer()
    if (hoveredKey !== null) {
      setHoveredKey(key)
      return
    }
    hoverTimerRef.current = setTimeout(() => {
      hoverTimerRef.current = null
      setHoveredKey(key)
    }, 60)
  }

  const clearRowHover = () => {
    clearHoverTimer()
    setHoveredKey(null)
  }

  const ordered = otherKey
    ? [...rows.filter((r) => r.key !== otherKey), ...rows.filter((r) => r.key === otherKey)]
    : rows

  const canCollapse =
    typeof initialVisibleCount === 'number' &&
    initialVisibleCount > 0 &&
    ordered.length > initialVisibleCount
  const visibleRows = canCollapse && !expanded ? ordered.slice(0, initialVisibleCount) : ordered

  const maxShare = ordered.reduce((acc, r) => Math.max(acc, getNumeric(r, shareKey) ?? 0), 0)

  const sums = totals
    ? Object.fromEntries(
        columns.map((col) => {
          let total = 0
          let hasAny = false
          for (const row of ordered) {
            const v = getNumeric(row, col.key)
            if (v !== null) {
              total += v
              hasAny = true
            }
          }
          return [col.key, hasAny ? total : null]
        }),
      )
    : null

  function renderTable(list: readonly RankingBarRow[], masked: boolean, showAllColumns = false) {
    return (
      <div className="overflow-x-auto overscroll-x-contain">
        <table
          className="w-full table-fixed border-collapse text-xs"
          style={masked ? FADE_MASK : undefined}
        >
          <thead>
            <tr className="border-b border-border text-[11px] text-muted-foreground">
              <th scope="col" className="w-8 px-1.5 py-2 text-right font-medium whitespace-nowrap">
                #
              </th>
              <th scope="col" className="px-2 py-2 text-left font-medium">
                {labelHeader ?? title}
              </th>
              {columns.map((col) => (
                <th
                  key={col.key}
                  scope="col"
                  className={joinClass(
                    col.width ?? 'w-20',
                    'px-2 py-2 text-right font-medium whitespace-nowrap',
                    !showAllColumns && col.hideOnMobile && 'max-sm:hidden',
                  )}
                >
                  {col.label}
                </th>
              ))}
            </tr>
          </thead>

          <tbody>
            {list.map((row, idx) => {
              const rank = idx + 1
              const isOther = otherKey !== undefined && row.key === otherKey
              const shareVal = getNumeric(row, shareKey) ?? 0
              const pct = maxShare > 0 ? Math.max(2, Math.round((shareVal / maxShare) * 100)) : 0
              const isHovered = hoveredKey === row.key
              const isDimmed = hoveredKey !== null && !isHovered
              return (
                <tr
                  key={row.key}
                  tabIndex={onRowClick ? 0 : undefined}
                  onMouseEnter={() => scheduleRowHover(row.key)}
                  onMouseLeave={clearRowHover}
                  onFocus={() => {
                    clearHoverTimer()
                    setHoveredKey(row.key)
                  }}
                  onBlur={clearRowHover}
                  onClick={onRowClick ? () => onRowClick(row) : undefined}
                  onKeyDown={
                    onRowClick
                      ? (e: ReactKeyboardEvent<HTMLTableRowElement>) => {
                          if (e.target !== e.currentTarget || isComposingKey(e)) return
                          if (e.key === 'Enter' || e.key === ' ') {
                            e.preventDefault()
                            onRowClick(row)
                          }
                        }
                      : undefined
                  }
                  style={{ opacity: isDimmed ? 0.56 : 1 }}
                  className={joinClass(
                    'transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150',
                    onRowClick
                      ? 'cursor-pointer hover:bg-accent/55 focus-visible:outline-2 focus-visible:outline-transparent focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring'
                      : 'hover:bg-muted/35',
                  )}
                >
                  <td className="w-8 px-1.5 py-1 text-right font-mono tabular-nums text-muted-foreground">
                    {podium && !isOther && rank <= 3 ? (
                      <span className={joinClass('inline-flex align-middle', MEDAL_TONES[rank - 1])}>
                        <RiMedalFill className="size-3.5" aria-hidden="true" />
                        <span className="sr-only">第 {rank} 名</span>
                      </span>
                    ) : isOther ? (
                      '—'
                    ) : (
                      rank
                    )}
                  </td>

                  <td className="px-1.5 py-0.5">
                    <div className="relative flex items-center gap-1.5 overflow-hidden rounded-md px-2 py-1">
                      <span
                        aria-hidden="true"
                        className="pointer-events-none absolute inset-y-0 left-0 rounded-md transition-[width,background-color,opacity] duration-150"
                        style={{
                          width: `${pct}%`,
                          backgroundColor: isOther
                            ? 'var(--chart-track)'
                            : isHovered
                              ? 'color-mix(in srgb, var(--chart-6-active, var(--chart-6)) 26%, transparent)'
                              : 'color-mix(in srgb, var(--chart-6, var(--primary)) 16%, transparent)',
                        }}
                      />
                      {row.icon && (
                        <span aria-hidden="true" className="relative z-10 shrink-0">
                          {row.icon}
                        </span>
                      )}
                      <span
                        title={row.label}
                        className={joinClass(
                          'relative z-10 truncate font-medium',
                          isOther ? 'text-muted-foreground' : 'text-foreground',
                        )}
                      >
                        {row.label}
                      </span>
                    </div>
                  </td>

                  {columns.map((col) => (
                    <td
                      key={col.key}
                      className={joinClass(
                        col.width ?? 'w-20',
                        'px-2 py-1 text-right font-mono tabular-nums text-foreground whitespace-nowrap',
                        !showAllColumns && col.hideOnMobile && 'max-sm:hidden',
                      )}
                    >
                      {col.format(getNumeric(row, col.key))}
                    </td>
                  ))}
                </tr>
              )
            })}
          </tbody>

          {sums && (
            <tfoot>
              <tr className="border-t border-border font-medium text-foreground">
                <td className="px-1.5 py-2" />
                <td className="px-3 py-2 text-[11px] text-muted-foreground">合计</td>
                {columns.map((col) => (
                  <td
                    key={col.key}
                    className={joinClass(
                      col.width ?? 'w-20',
                      'px-2 py-2 text-right font-mono tabular-nums whitespace-nowrap',
                      !showAllColumns && col.hideOnMobile && 'max-sm:hidden',
                    )}
                  >
                    {col.format(sums[col.key] ?? null)}
                  </td>
                ))}
              </tr>
            </tfoot>
          )}
        </table>
      </div>
    )
  }

  return (
    <>
      <div
        data-slot="ranking-table"
        className={joinClass(
          'group flex flex-col rounded-xl border border-border bg-card p-4 text-card-foreground transition-colors hover:border-foreground/20',
          className,
        )}
      >
        <DataPanelHeader
          title={title}
          info={subtitle}
          peakText={`${ordered.length} 项`}
          onInspect={inspectable ? () => setInspectOpen(true) : undefined}
          inspectLabel={`放大查看完整 ${title}`}
          className="mb-2.5"
        />

        <div className="relative">
          {renderTable(visibleRows, canCollapse && !expanded)}

          {canCollapse && (
            <div className="mt-1 flex justify-center">
              <button
                type="button"
                aria-expanded={expanded}
                onClick={() => setExpanded((e) => !e)}
                className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-full border border-border bg-card px-2.5 text-[11px] font-medium text-muted-foreground shadow-2xs transition-colors hover:bg-accent hover:text-foreground"
              >
                <span>{expanded ? '收起' : `展开全部 ${ordered.length} 项`}</span>
                <RiArrowDownSLine
                  aria-hidden="true"
                  className={joinClass('size-3.5 transition-transform', expanded && 'rotate-180')}
                />
              </button>
            </div>
          )}
        </div>
      </div>

      {inspectable && (
        <DataPanelInspectModal
          open={inspectOpen}
          onOpenChange={setInspectOpen}
          title={title}
          subtitle={subtitle}
        >
          {renderTable(ordered, false, true)}
        </DataPanelInspectModal>
      )}
    </>
  )
}
