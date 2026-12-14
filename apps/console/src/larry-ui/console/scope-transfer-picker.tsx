// @larry-ui-source: components/console/scope-transfer-picker.tsx
import {
  RiArrowLeftLine,
  RiArrowRightLine,
  RiBuilding2Line,
  RiCheckLine,
  RiCloseLine,
  RiCloudLine,
  RiLockLine,
  RiSearchLine,
} from '@remixicon/react'
import { useId, useMemo, useState } from 'react'
import { isComposingKey, useComposedInput } from '../hooks/use-composed-input'
import { FacetedFilterPill, FilterResetButton } from './filter-bar-patterns'

export type TransferCloudProvider = 'azure' | 'gcp' | 'aws'

export interface TransferScopeItem {
  id: string
  displayName: string
  externalScopeId: string
  cloud: TransferCloudProvider
  tenantId: string
  tenantName: string
  customerId: string | null
  customerName: string | null
  /** Optional inline micro-badge next to subscription name (e.g. deployment count). */
  badgeText?: string | null
  /** Optional trailing metadata shown on the left pane (e.g. customer owner pill). */
  leftMeta?: string | null
  /** Optional trailing metadata shown on the right pane (e.g. deployment count or 7d USD spend). */
  rightMeta?: string | null
  /** Optional extra searchable terms (e.g. resource/account names). */
  searchText?: string
  /** When set, item stays visible for context in the left pane but cannot be selected or moved. */
  disabledReason?: string | null
}

export interface ScopeTransferPickerProps {
  scopes: readonly TransferScopeItem[]
  selectedIds: readonly string[]
  onChange: (nextIds: string[]) => void
  /** Optional heading label above the transfer grid (set null to omit header row). */
  heading?: string | null
  required?: boolean
  leftTitle?: string
  rightTitle?: string
  /** Column header for optional left trailing metadata; omit/null to hide the metadata column. */
  leftMetaLabel?: string | null
  /** Column header for optional right trailing metadata; omit/null to hide the metadata column. */
  rightMetaLabel?: string | null
  /** Show the Customer faceted filter on the left pane (default true). */
  showCustomerFilter?: boolean
  /** Optional subtle footer hint rendered at the bottom of the left pane. */
  leftFooterHint?: string | null
  emptyLeftHint?: string
  emptyRightHint?: string
  /** Optional one-click shortcut to include all scopes belonging to the focused customer. */
  focusCustomerId?: string | null
  focusCustomerName?: string | null
  /** Stretch both panes to fill the parent flex container height (e.g. full-height FormSheet). */
  fillHeight?: boolean
  /** Outer dual-pane grid height class when `fillHeight` is false (default `md:h-[440px]`). */
  gridHeightClass?: string
  className?: string
}

const UNASSIGNED_CUSTOMER = '__unassigned__'

const NATURAL_COLLATOR = new Intl.Collator('zh-CN', {
  numeric: true,
  sensitivity: 'base',
})

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function compareScopesNatural(a: TransferScopeItem, b: TransferScopeItem): number {
  const aDisabled = a.disabledReason ? 1 : 0
  const bDisabled = b.disabledReason ? 1 : 0
  if (aDisabled !== bDisabled) return aDisabled - bDisabled
  const t = NATURAL_COLLATOR.compare(a.tenantName, b.tenantName)
  if (t !== 0) return t
  return NATURAL_COLLATOR.compare(a.displayName, b.displayName)
}

function CloudBrandGlyph({ cloud, size = 13 }: Readonly<{ cloud: TransferCloudProvider; size?: number }>) {
  if (cloud === 'azure') {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden className="shrink-0">
        <path d="M13.05 4.24L6.56 18.05a.8.8 0 0 1-.73.46H2.72a.6.6 0 0 1-.55-.84L8.8 4.24a1.1 1.1 0 0 1 .99-.62h2.71a.6.6 0 0 1 .55.62z" fill="#0078D4" /> {/* token-exception: official Azure brand SVG */}
        <path d="M14.37 10.12l3.82 9.48a.6.6 0 0 1-.55.83H9.18a.6.6 0 0 1-.48-.95l4.38-5.94-2.16-5.2a.6.6 0 0 1 .56-.83h1.68a1.1 1.1 0 0 1 1.02.68l.19 1.93z" fill="#50E6FF" /> {/* token-exception: official Azure brand SVG */}
      </svg>
    )
  }
  if (cloud === 'aws') {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden className="shrink-0">
        <path d="M6.8 14.4c-2.5 0-4.3-1.6-4.3-3.9 0-2 1.4-3.6 3.3-3.9C6.4 4.5 8.4 3 10.8 3c2.8 0 5.1 2.1 5.3 4.8 1.9.3 3.4 1.9 3.4 3.8 0 2.1-1.7 3.8-3.9 3.8H6.8z" fill="#FF9900" fillOpacity="0.18" stroke="#FF9900" strokeWidth="1.6" /> {/* token-exception: official AWS brand SVG */}
        <path d="M5.5 18.2c3.8 2.2 9.1 2.3 13 .2" stroke="#FF9900" strokeWidth="1.8" strokeLinecap="round" /> {/* token-exception: official AWS brand SVG */}
        <path d="M17.2 17.3l2.1.6-.7 2.1" stroke="#FF9900" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" /> {/* token-exception: official AWS brand SVG */}
      </svg>
    )
  }
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden className="shrink-0">
      <path d="M12.2 5.2a5.2 5.2 0 0 1 4.9 3.4l-2.3 1.3a2.6 2.6 0 0 0-4.7-.5L7.8 8.1a5.2 5.2 0 0 1 4.4-2.9z" fill="#EA4335" /> {/* token-exception: official GCP brand SVG */}
      <path d="M17.1 8.6a4.5 4.5 0 0 1 3.7 4.4 4.5 4.5 0 0 1-4.5 4.5h-4.1v-2.6h4.1a1.9 1.9 0 0 0 .2-3.8l.6-2.5z" fill="#4285F4" /> {/* token-exception: official GCP brand SVG */}
      <path d="M7.8 8.1l2.3 1.3a2.6 2.6 0 0 0-.2 2.4l-2.3 1.3A5.2 5.2 0 0 1 7.8 8.1z" fill="#FBBC05" /> {/* token-exception: official GCP brand SVG */}
      <path d="M7.6 13.1l2.3-1.3a2.6 2.6 0 0 0 2.3 1.5v2.6H7.4a4.2 4.2 0 0 1-4.2-4.2c0-1.6.9-3 2.3-3.7l2.1 5.1z" fill="#34A853" /> {/* token-exception: official GCP brand SVG */}
    </svg>
  )
}

function ScopeCheckbox({
  id,
  checked,
  indeterminate = false,
  disabled = false,
  onChange,
  ariaLabel,
  ariaDescribedBy,
}: Readonly<{
  id?: string
  checked: boolean
  indeterminate?: boolean
  disabled?: boolean
  onChange: (next: boolean) => void
  ariaLabel: string
  ariaDescribedBy?: string
}>) {
  return (
    <button
      id={id}
      type="button"
      role="checkbox"
      aria-checked={indeterminate ? 'mixed' : checked}
      aria-label={ariaLabel}
      aria-describedby={ariaDescribedBy}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation()
        if (!disabled) onChange(!checked)
      }}
      className={joinClass(
        'inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring',
        disabled
          ? 'cursor-not-allowed border-border bg-muted/60 opacity-50'
          : checked || indeterminate
            ? 'cursor-pointer border-primary bg-primary text-brand-mark'
            : 'cursor-pointer border-input bg-background hover:border-foreground/45',
      )}
    >
      {indeterminate ? (
        <span className="h-0.5 w-2 rounded-full bg-brand-mark" aria-hidden="true" />
      ) : checked ? (
        <RiCheckLine className="size-3 text-brand-mark" aria-hidden="true" />
      ) : null}
    </button>
  )
}

function PaneSearchInput({
  value,
  onChange,
  placeholder,
  ariaLabel,
}: Readonly<{
  value: string
  onChange: (next: string) => void
  placeholder: string
  ariaLabel?: string
}>) {
  const { draft, clear, inputProps } = useComposedInput(value, onChange)

  return (
    <div
      data-focus-shell=""
      className="relative flex h-9 min-w-0 flex-1 items-center rounded-md border border-border-control bg-input-surface px-2 transition-[border-color,box-shadow] focus-within:border-primary focus-within:ring-2 focus-within:ring-ring/20 sm:h-7"
    >
      <RiSearchLine className="mr-1.5 size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <input
        data-plain-input=""
        type="text"
        {...inputProps}
        onKeyDown={(e) => {
          if (isComposingKey(e)) return
          if (e.key === 'Escape' && draft) {
            e.preventDefault()
            e.stopPropagation()
            clear()
          }
        }}
        aria-label={ariaLabel ?? placeholder}
        placeholder={placeholder}
        className="w-full min-w-0 bg-transparent text-base text-foreground outline-none placeholder:text-muted-foreground md:text-xs"
      />
      {draft && (
        <button
          type="button"
          onClick={clear}
          aria-label="清除搜索"
          className="touch-target-44 ml-1 inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <RiCloseLine className="size-3" aria-hidden="true" />
        </button>
      )}
    </div>
  )
}

/**
 * Symmetric dual-pane Transfer Picker aligned 1:1 with Rax Console production standards:
 * - Optional top summary `(selected / total)` + one-click customer batch add shortcut
 * - Single-row left toolbar combining search + cross-filtered `compact="lit"` Tenant & Customer facets + icon-only reset
 * - Fixed non-scrolling opaque column headers (zero scroll bleed-through) with optional left/right metadata columns
 * - Stable scrollbar gutter with trailing padding so scrollbars never clip row transfer controls
 * - Natural `zh-CN` sorting with locked/disabled scopes anchored to bottom with lock icon and reason
 * - Clean center rail with only the two functional batch-transfer triggers (horizontal on mobile, vertical on md+)
 */
export function ScopeTransferPicker({
  scopes,
  selectedIds,
  onChange,
  heading = '选择生效订阅范围',
  required = true,
  leftTitle = '可选订阅',
  rightTitle = '已选范围',
  leftMetaLabel = null,
  rightMetaLabel = null,
  showCustomerFilter = true,
  leftFooterHint = null,
  emptyLeftHint,
  emptyRightHint = '从左侧勾选或点击「→」移入右侧',
  focusCustomerId,
  focusCustomerName,
  fillHeight = false,
  gridHeightClass = 'md:h-[440px]',
  className,
}: Readonly<ScopeTransferPickerProps>) {
  const pickerId = useId()
  const [leftQuery, setLeftQuery] = useState('')
  const [rightQuery, setRightQuery] = useState('')
  const [tenantFilter, setTenantFilter] = useState<string[]>([])
  const [customerFilter, setCustomerFilter] = useState<string[]>([])
  const [leftChecked, setLeftChecked] = useState<string[]>([])
  const [rightChecked, setRightChecked] = useState<string[]>([])

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds])
  const leftCheckedSet = useMemo(() => new Set(leftChecked), [leftChecked])
  const rightCheckedSet = useMemo(() => new Set(rightChecked), [rightChecked])
  const scopeMap = useMemo(() => new Map(scopes.map((s) => [s.id, s])), [scopes])

  const matchQuery = (s: TransferScopeItem, q: string) => {
    if (!q) return true
    const hay = `${s.displayName} ${s.externalScopeId} ${s.tenantName} ${s.customerName ?? ''} ${s.searchText ?? ''}`.toLowerCase()
    return hay.includes(q)
  }

  const normLeftQ = leftQuery.trim().toLowerCase()
  const normRightQ = rightQuery.trim().toLowerCase()

  const availablePool = useMemo(
    () => scopes.filter((s) => !selectedSet.has(s.id)).sort(compareScopesNatural),
    [scopes, selectedSet],
  )

  const tenantOptions = useMemo(() => {
    const counts = new Map<string, { label: string; count: number }>()
    for (const s of availablePool) {
      if (!matchQuery(s, normLeftQ)) continue
      const custKey = s.customerId ?? UNASSIGNED_CUSTOMER
      if (customerFilter.length > 0 && !customerFilter.includes(custKey)) continue
      const cur = counts.get(s.tenantId)
      if (cur) cur.count += 1
      else counts.set(s.tenantId, { label: s.tenantName, count: 1 })
    }
    for (const tid of tenantFilter) {
      if (!counts.has(tid)) {
        const ref = scopes.find((s) => s.tenantId === tid)
        if (ref) counts.set(tid, { label: ref.tenantName, count: 0 })
      }
    }
    return [...counts.entries()]
      .map(([value, info]) => ({ value, label: info.label, count: info.count }))
      .sort((a, b) => NATURAL_COLLATOR.compare(a.label, b.label))
  }, [availablePool, normLeftQ, customerFilter, tenantFilter, scopes])

  const customerOptions = useMemo(() => {
    if (!showCustomerFilter) return []
    const counts = new Map<string, { label: string; count: number }>()
    for (const s of availablePool) {
      if (!matchQuery(s, normLeftQ)) continue
      if (tenantFilter.length > 0 && !tenantFilter.includes(s.tenantId)) continue
      const custKey = s.customerId ?? UNASSIGNED_CUSTOMER
      const custLabel = s.customerName ?? '未分配客户'
      const cur = counts.get(custKey)
      if (cur) cur.count += 1
      else counts.set(custKey, { label: custLabel, count: 1 })
    }
    for (const cid of customerFilter) {
      if (!counts.has(cid)) {
        const ref = scopes.find((s) => (s.customerId ?? UNASSIGNED_CUSTOMER) === cid)
        counts.set(cid, { label: ref?.customerName ?? '未分配客户', count: 0 })
      }
    }
    return [...counts.entries()]
      .map(([value, info]) => ({ value, label: info.label, count: info.count }))
      .sort((a, b) => {
        if (a.value === UNASSIGNED_CUSTOMER) return 1
        if (b.value === UNASSIGNED_CUSTOMER) return -1
        return NATURAL_COLLATOR.compare(a.label, b.label)
      })
  }, [availablePool, normLeftQ, tenantFilter, customerFilter, scopes, showCustomerFilter])

  const showTenantFacet = tenantOptions.length > 0 || tenantFilter.length > 0
  const showCustomerFacet = showCustomerFilter && (customerOptions.length > 0 || customerFilter.length > 0)

  const leftRows = useMemo(
    () =>
      availablePool.filter((s) => {
        if (!matchQuery(s, normLeftQ)) return false
        if (tenantFilter.length > 0 && !tenantFilter.includes(s.tenantId)) return false
        const custKey = s.customerId ?? UNASSIGNED_CUSTOMER
        if (customerFilter.length > 0 && !customerFilter.includes(custKey)) return false
        return true
      }),
    [availablePool, normLeftQ, tenantFilter, customerFilter],
  )

  const selectableLeftRows = useMemo(() => leftRows.filter((s) => !s.disabledReason), [leftRows])

  const selectedRowsAll = useMemo(
    () =>
      selectedIds
        .map((id) => scopeMap.get(id))
        .filter((s): s is TransferScopeItem => Boolean(s))
        .sort(compareScopesNatural),
    [selectedIds, scopeMap],
  )

  const rightRows = useMemo(
    () => selectedRowsAll.filter((s) => matchQuery(s, normRightQ)),
    [selectedRowsAll, normRightQ],
  )

  const focusCustomerAvailableCount = useMemo(
    () =>
      focusCustomerId
        ? availablePool.filter((s) => !s.disabledReason && s.customerId === focusCustomerId).length
        : 0,
    [availablePool, focusCustomerId],
  )

  const leftSelectableIds = useMemo(() => new Set(selectableLeftRows.map((r) => r.id)), [selectableLeftRows])
  const rightVisibleIds = useMemo(() => new Set(rightRows.map((r) => r.id)), [rightRows])

  const effectiveLeftChecked = useMemo(
    () => leftChecked.filter((id) => leftSelectableIds.has(id)),
    [leftChecked, leftSelectableIds],
  )
  const effectiveRightChecked = useMemo(
    () => rightChecked.filter((id) => rightVisibleIds.has(id)),
    [rightChecked, rightVisibleIds],
  )

  const allLeftChecked = selectableLeftRows.length > 0 && effectiveLeftChecked.length === selectableLeftRows.length
  const someLeftChecked = effectiveLeftChecked.length > 0 && !allLeftChecked
  const allRightChecked = rightRows.length > 0 && effectiveRightChecked.length === rightRows.length
  const someRightChecked = effectiveRightChecked.length > 0 && !allRightChecked

  const hasLeftFilters = Boolean(normLeftQ || tenantFilter.length > 0 || customerFilter.length > 0)
  const hasLeftMetaCol = Boolean(leftMetaLabel)
  const hasRightMetaCol = Boolean(rightMetaLabel)

  function moveToSelected(ids: readonly string[]) {
    const allowed = ids.filter((id) => !scopeMap.get(id)?.disabledReason)
    if (allowed.length === 0) return
    const merged = new Set([...selectedIds, ...allowed])
    onChange([...merged])
    setLeftChecked((prev) => prev.filter((id) => !merged.has(id)))
  }

  function moveToAvailable(ids: readonly string[]) {
    if (ids.length === 0) return
    const drop = new Set(ids)
    onChange(selectedIds.filter((id) => !drop.has(id)))
    setRightChecked((prev) => prev.filter((id) => !drop.has(id)))
  }

  function toggleLeftCheck(id: string) {
    if (scopeMap.get(id)?.disabledReason) return
    setLeftChecked((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]))
  }

  function toggleRightCheck(id: string) {
    setRightChecked((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]))
  }

  return (
    <div
      data-slot="scope-transfer-picker"
      className={joinClass('flex flex-col gap-2.5', fillHeight && 'min-h-0 flex-1', className)}
    >
      {/* Top summary & quick customer shortcut */}
      {heading !== null && (
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 text-xs">
          <span className="font-medium text-foreground">
            {heading}{' '}
            <span
              role="status"
              aria-live="polite"
              aria-atomic="true"
              className="font-mono text-[11px] tabular-nums text-muted-foreground"
            >
              (已选 {selectedIds.length} / 总计 {scopes.length})
            </span>
            {required && <span className="ml-1 text-destructive">*</span>}
          </span>
          {focusCustomerId && focusCustomerAvailableCount > 0 && (
            <button
              type="button"
              className="cursor-pointer text-[11px] font-medium text-brand-accent hover:underline"
              onClick={() => {
                const ids = availablePool
                  .filter((s) => !s.disabledReason && s.customerId === focusCustomerId)
                  .map((s) => s.id)
                moveToSelected(ids)
              }}
            >
              + 一键加入 {focusCustomerName} 全部订阅 ({focusCustomerAvailableCount})
            </button>
          )}
        </div>
      )}

      {/* Dual-Pane Transfer Grid */}
      <div
        className={joinClass(
          'grid grid-cols-1 gap-3 md:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)]',
          fillHeight ? 'min-h-0 flex-1' : gridHeightClass,
        )}
      >
        {/* LEFT PANE: Available Pool */}
        <section
          aria-label={leftTitle}
          className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden rounded-lg border border-border bg-card max-md:h-[320px]"
        >
          {/* Pane Header */}
          <div className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-border bg-muted/45 px-3 text-xs">
            <button
              type="button"
              role="checkbox"
              aria-checked={someLeftChecked ? 'mixed' : allLeftChecked}
              aria-label={`全选${leftTitle}`}
              disabled={selectableLeftRows.length === 0}
              onClick={() => {
                if (selectableLeftRows.length === 0) return
                setLeftChecked(allLeftChecked ? [] : selectableLeftRows.map((r) => r.id))
              }}
              className="flex cursor-pointer items-center gap-2.5 rounded-md font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed"
            >
              <span
                aria-hidden="true"
                className={joinClass(
                  'inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors',
                  selectableLeftRows.length === 0
                    ? 'border-border bg-muted/60 opacity-50'
                    : allLeftChecked || someLeftChecked
                      ? 'border-primary bg-primary text-brand-mark'
                      : 'border-input bg-background',
                )}
              >
                {someLeftChecked ? (
                  <span className="h-0.5 w-2 rounded-full bg-brand-mark" />
                ) : allLeftChecked ? (
                  <RiCheckLine className="size-3 text-brand-mark" />
                ) : null}
              </span>
              <span className="text-foreground">{leftTitle}</span>
              <span className="rounded border border-transparent bg-background px-1.5 py-0.5 font-mono text-[11px] tabular-nums text-muted-foreground ring-1 ring-border/70">
                {effectiveLeftChecked.length > 0
                  ? `${effectiveLeftChecked.length}/${selectableLeftRows.length}`
                  : selectableLeftRows.length}
              </span>
            </button>
            {selectableLeftRows.length > 0 && (
              <button
                type="button"
                className="inline-flex h-6 cursor-pointer items-center gap-1 rounded px-2 text-[11px] font-medium text-brand-accent transition-colors hover:bg-accent"
                onClick={() => moveToSelected(selectableLeftRows.map((r) => r.id))}
              >
                <span>全部移入</span>
                <RiArrowRightLine className="size-3" aria-hidden="true" />
              </button>
            )}
          </div>

          {/* Search & Compact Lit Icon Facets on a Single Non-Wrapping Row */}
          <div className="flex h-11 shrink-0 flex-nowrap items-center gap-1.5 border-b border-border bg-card px-2.5">
            <PaneSearchInput
              value={leftQuery}
              onChange={setLeftQuery}
              placeholder={showCustomerFacet ? '搜索订阅、租户、客户或 ID…' : '搜索订阅、租户或 ID…'}
            />
            {showTenantFacet && (
              <FacetedFilterPill
                title="租户"
                icon={RiCloudLine}
                compact="lit"
                options={tenantOptions}
                selected={tenantFilter}
                onChange={setTenantFilter}
              />
            )}
            {showCustomerFacet && (
              <FacetedFilterPill
                title="客户"
                icon={RiBuilding2Line}
                compact="lit"
                options={customerOptions}
                selected={customerFilter}
                onChange={setCustomerFilter}
              />
            )}
            {hasLeftFilters && (
              <FilterResetButton
                onClick={() => {
                  setLeftQuery('')
                  setTenantFilter([])
                  setCustomerFilter([])
                }}
              />
            )}
          </div>

          {/* Non-scrolling Opaque Column Header (zero scroll bleed-through) */}
          <div className="flex h-8 shrink-0 items-center gap-2.5 border-b border-border bg-muted/35 pr-5 pl-3 text-[11px] font-medium text-muted-foreground">
            <span className="w-4 shrink-0" aria-hidden="true" />
            <span className="min-w-0 flex-1">订阅 / 所属租户</span>
            {hasLeftMetaCol && <span className="w-20 shrink-0 text-right">{leftMetaLabel}</span>}
            <span className="w-7 shrink-0 text-center">操作</span>
          </div>

          {/* Scrollable List with Stable Scrollbar Gutter */}
          <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain [scrollbar-gutter:stable]">
            {leftRows.length === 0 ? (
              <div className="flex h-full min-h-[120px] flex-col items-center justify-center gap-1 px-4 text-center text-xs text-muted-foreground">
                <span>
                  {availablePool.length === 0 ? (emptyLeftHint ?? '所有可分配订阅均已移入右侧') : '当前筛选无匹配订阅'}
                </span>
              </div>
            ) : (
              <ul className="divide-y divide-border/60">
                {leftRows.map((s) => {
                  const disabled = Boolean(s.disabledReason)
                  const checked = !disabled && leftCheckedSet.has(s.id)
                  const rowCheckId = `${pickerId}-left-${s.id}`
                  const disabledReasonId = disabled ? `${pickerId}-reason-${s.id}` : undefined
                  return (
                    <li
                      key={s.id}
                      className={joinClass(
                        'group/row flex items-center gap-2.5 py-2 pr-3 pl-3 text-xs transition-colors duration-150',
                        disabled
                          ? 'bg-muted/20 opacity-55'
                          : checked
                            ? 'bg-primary/[0.07] hover:bg-primary/[0.11]'
                            : 'hover:bg-muted/70',
                      )}
                    >
                      <ScopeCheckbox
                        id={rowCheckId}
                        checked={checked}
                        disabled={disabled}
                        onChange={() => toggleLeftCheck(s.id)}
                        ariaLabel={`勾选 ${s.displayName}`}
                        ariaDescribedBy={disabledReasonId}
                      />
                      <label
                        htmlFor={rowCheckId}
                        className={joinClass(
                          'min-w-0 flex-1',
                          disabled ? 'cursor-not-allowed' : 'cursor-pointer',
                        )}
                        onDoubleClick={() => !disabled && moveToSelected([s.id])}
                      >
                        <div className="flex items-center gap-1.5">
                          <CloudBrandGlyph cloud={s.cloud} size={13} />
                          <span className="truncate font-medium text-foreground" title={s.displayName}>
                            {s.displayName}
                          </span>
                          {s.badgeText && (
                            <span className="shrink-0 rounded border border-transparent bg-muted px-1.5 py-0.25 font-mono text-[10px] tabular-nums text-muted-foreground">
                              {s.badgeText}
                            </span>
                          )}
                        </div>
                        <div
                          className="mt-0.5 truncate font-mono text-[10.5px] text-muted-foreground"
                          title={`${s.tenantName} · ${s.externalScopeId}`}
                        >
                          {s.tenantName} · {s.externalScopeId.slice(0, 8)}
                        </div>
                        {disabled && s.disabledReason && (
                          <div
                            id={disabledReasonId}
                            className="mt-0.5 truncate text-[10.5px] text-muted-foreground/90"
                          >
                            {s.disabledReason}
                          </div>
                        )}
                      </label>

                      {hasLeftMetaCol && (
                        <div className="w-20 shrink-0 text-right">
                          {s.leftMeta ? (
                            <span
                              className="inline-block max-w-full truncate rounded border border-transparent bg-muted/80 px-1.5 py-0.5 text-[10.5px] text-muted-foreground"
                              title={s.leftMeta}
                            >
                              {s.leftMeta}
                            </span>
                          ) : (
                            <span className="text-[10.5px] text-muted-foreground/50">未分配</span>
                          )}
                        </div>
                      )}

                      <div className="flex w-7 shrink-0 items-center justify-center">
                        {disabled ? (
                          <span
                            aria-hidden="true"
                            className="inline-flex size-7 items-center justify-center text-muted-foreground/75"
                          >
                            <RiLockLine className="size-3.5" aria-hidden="true" />
                          </span>
                        ) : (
                          <button
                            type="button"
                            aria-label={`将 ${s.displayName} 移入右侧`}
                            onClick={() => moveToSelected([s.id])}
                            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md border border-transparent text-muted-foreground transition-colors duration-150 delay-0 group-hover/row:bg-background group-hover/row:text-foreground group-hover/row:ring-1 group-hover/row:ring-border group-hover/row:delay-[120ms] group-focus-within/row:delay-0 hover:bg-primary hover:text-primary-foreground hover:ring-0 hover:delay-0 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
                          >
                            <RiArrowRightLine className="size-3.5" aria-hidden="true" />
                          </button>
                        )}
                      </div>
                    </li>
                  )
                })}
              </ul>
            )}
          </div>

          {leftFooterHint && (
            <div className="shrink-0 border-t border-border bg-muted/30 px-3 py-1.5 text-[11px] text-muted-foreground">
              {leftFooterHint}
            </div>
          )}
        </section>

        {/* CENTER TRANSFER RAIL: Functional batch triggers only */}
        <div className="flex items-center justify-center gap-2 md:w-10 md:flex-col">
          <button
            type="button"
            disabled={effectiveLeftChecked.length === 0}
            aria-label="将左侧勾选订阅批量移入右侧"
            onClick={() => moveToSelected(effectiveLeftChecked)}
            className={joinClass(
              'inline-flex h-8 min-w-9 items-center justify-center gap-1 rounded-md border px-2 text-xs font-medium transition-colors',
              effectiveLeftChecked.length > 0
                ? 'cursor-pointer border-primary bg-primary text-primary-foreground hover:bg-primary-hover'
                : 'cursor-not-allowed border-border bg-card text-muted-foreground opacity-45',
            )}
          >
            {effectiveLeftChecked.length > 0 && (
              <span className="font-mono text-[11px] tabular-nums">{effectiveLeftChecked.length}</span>
            )}
            <RiArrowRightLine className="size-4 max-md:rotate-90" aria-hidden="true" />
          </button>
          <button
            type="button"
            disabled={effectiveRightChecked.length === 0}
            aria-label="将右侧勾选订阅批量移回左侧"
            onClick={() => moveToAvailable(effectiveRightChecked)}
            className={joinClass(
              'inline-flex h-8 min-w-9 items-center justify-center gap-1 rounded-md border px-2 text-xs font-medium transition-colors',
              effectiveRightChecked.length > 0
                ? 'cursor-pointer border-primary bg-primary text-primary-foreground hover:bg-primary-hover'
                : 'cursor-not-allowed border-border bg-card text-muted-foreground opacity-45',
            )}
          >
            <RiArrowLeftLine className="size-4 max-md:rotate-90" aria-hidden="true" />
            {effectiveRightChecked.length > 0 && (
              <span className="font-mono text-[11px] tabular-nums">{effectiveRightChecked.length}</span>
            )}
          </button>
        </div>

        {/* RIGHT PANE: Selected Pool */}
        <section
          aria-label={rightTitle}
          className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden rounded-lg border border-border bg-card max-md:h-[320px]"
        >
          {/* Pane Header */}
          <div className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-border bg-muted/45 px-3 text-xs">
            <button
              type="button"
              role="checkbox"
              aria-checked={someRightChecked ? 'mixed' : allRightChecked}
              aria-label={`全选${rightTitle}`}
              disabled={rightRows.length === 0}
              onClick={() => {
                if (rightRows.length === 0) return
                setRightChecked(allRightChecked ? [] : rightRows.map((r) => r.id))
              }}
              className="flex cursor-pointer items-center gap-2.5 rounded-md font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed"
            >
              <span
                aria-hidden="true"
                className={joinClass(
                  'inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors',
                  rightRows.length === 0
                    ? 'border-border bg-muted/60 opacity-50'
                    : allRightChecked || someRightChecked
                      ? 'border-primary bg-primary text-brand-mark'
                      : 'border-input bg-background',
                )}
              >
                {someRightChecked ? (
                  <span className="h-0.5 w-2 rounded-full bg-brand-mark" />
                ) : allRightChecked ? (
                  <RiCheckLine className="size-3 text-brand-mark" />
                ) : null}
              </span>
              <span className="text-foreground">{rightTitle}</span>
              <span className="rounded border border-transparent bg-primary/10 px-1.5 py-0.5 font-mono text-[11px] font-medium tabular-nums text-primary">
                {effectiveRightChecked.length > 0
                  ? `${effectiveRightChecked.length}/${selectedIds.length}`
                  : selectedIds.length}
              </span>
            </button>
            {selectedIds.length > 0 && (
              <button
                type="button"
                className="inline-flex h-6 cursor-pointer items-center gap-1 rounded px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-destructive/10 hover:text-destructive"
                onClick={() => {
                  onChange([])
                  setRightChecked([])
                }}
              >
                <RiArrowLeftLine className="size-3" aria-hidden="true" />
                <span>全部移出</span>
              </button>
            )}
          </div>

          {/* Search Bar (matches left h-11 single-row toolbar for crisp horizontal alignment) */}
          <div className="flex h-11 shrink-0 items-center gap-1.5 border-b border-border bg-card px-2.5">
            <PaneSearchInput
              value={rightQuery}
              onChange={setRightQuery}
              placeholder="在已选订阅中筛选…"
            />
          </div>

          {/* Non-scrolling Opaque Column Header (zero scroll bleed-through) */}
          <div className="flex h-8 shrink-0 items-center gap-2.5 border-b border-border bg-muted/35 pr-5 pl-3 text-[11px] font-medium text-muted-foreground">
            <span className="w-4 shrink-0" aria-hidden="true" />
            <span className="min-w-0 flex-1">已选订阅 / 所属租户</span>
            {hasRightMetaCol && <span className="w-20 shrink-0 text-right">{rightMetaLabel}</span>}
            <span className="w-7 shrink-0 text-center">操作</span>
          </div>

          {/* Scrollable List with Stable Scrollbar Gutter */}
          <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain [scrollbar-gutter:stable]">
            {rightRows.length === 0 ? (
              <div className="flex h-full min-h-[120px] flex-col items-center justify-center gap-1 px-4 text-center text-xs text-muted-foreground">
                <span>{selectedIds.length === 0 ? emptyRightHint : '无匹配的已选订阅'}</span>
              </div>
            ) : (
              <ul className="divide-y divide-border/60">
                {rightRows.map((s) => {
                  const checked = rightCheckedSet.has(s.id)
                  const rowCheckId = `${pickerId}-right-${s.id}`
                  return (
                    <li
                      key={s.id}
                      className={joinClass(
                        'group/row flex items-center gap-2.5 py-2 pr-3 pl-3 text-xs transition-colors duration-150',
                        checked ? 'bg-primary/[0.07] hover:bg-primary/[0.11]' : 'hover:bg-muted/70',
                      )}
                    >
                      <ScopeCheckbox
                        id={rowCheckId}
                        checked={checked}
                        onChange={() => toggleRightCheck(s.id)}
                        ariaLabel={`勾选 ${s.displayName}`}
                      />
                      <label
                        htmlFor={rowCheckId}
                        className="min-w-0 flex-1 cursor-pointer"
                        onDoubleClick={() => moveToAvailable([s.id])}
                      >
                        <div className="flex items-center gap-1.5">
                          <CloudBrandGlyph cloud={s.cloud} size={13} />
                          <span className="truncate font-medium text-foreground" title={s.displayName}>
                            {s.displayName}
                          </span>
                        </div>
                        <div
                          className="mt-0.5 truncate font-mono text-[10.5px] text-muted-foreground"
                          title={`${s.tenantName} · ${s.externalScopeId}`}
                        >
                          {s.tenantName} · {s.externalScopeId.slice(0, 8)}
                        </div>
                      </label>

                      {hasRightMetaCol && (
                        <div className="w-20 shrink-0 truncate text-right font-mono text-[11px] tabular-nums text-muted-foreground">
                          {s.rightMeta ?? '—'}
                        </div>
                      )}

                      <div className="flex w-7 shrink-0 items-center justify-center">
                        <button
                          type="button"
                          aria-label={`将 ${s.displayName} 移回左侧`}
                          onClick={() => moveToAvailable([s.id])}
                          className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md border border-transparent text-muted-foreground transition-colors duration-150 delay-0 group-hover/row:bg-background group-hover/row:text-foreground group-hover/row:ring-1 group-hover/row:ring-border group-hover/row:delay-[120ms] group-focus-within/row:delay-0 hover:bg-destructive hover:text-destructive-foreground hover:ring-0 hover:delay-0 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
                        >
                          <RiArrowLeftLine className="size-3.5" aria-hidden="true" />
                        </button>
                      </div>
                    </li>
                  )
                })}
              </ul>
            )}
          </div>
        </section>
      </div>
    </div>
  )
}
