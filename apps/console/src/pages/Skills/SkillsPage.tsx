import {
  RiAlertFill,
  RiArrowUpCircleLine,
  RiArrowUpLine,
  RiCheckDoubleLine,
  RiCloseLine,
  RiCpuLine,
  RiErrorWarningFill,
  RiGitBranchLine,
  RiGlobalLine,
  RiHistoryLine,
  RiLoader4Line,
  RiLockLine,
  RiRadarLine,
  RiRefreshLine,
  RiShieldCheckFill,
  RiShieldCheckLine,
  RiShieldFlashFill,
  RiShieldStarLine,
  RiSparkling2Fill,
  RiSparkling2Line,
} from '@remixicon/react'
import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  ActivityRings,
  AdaptiveTabSwitch,
  CHART_PALETTE_SEQUENCE,
  createMossTableColumns,
  DataTable,
  DonutChart,
  FacetedFilter,
  MossTooltip,
  PopConfirm,
  useDashboardRefresh,
  type ActivityRingItem,
  type AdaptiveTabItem,
  type FacetedFilterOption,
  type GateBarTone,
  type ShareSlice,
} from '../../components/larry-ui'
import { api, isDemoMode } from '../../lib/api'
import { cn } from '../../lib/cn'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type { SkillItem, SkillsResponse, SkillViewFilter } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'

export interface SkillsPageProps {
  headerCenter?: ReactNode
  onSkillsCountChange?: (total: number) => void
}

type SkillSearchScope = 'name' | 'desc' | 'path'
type SkillGuardFilter = 'ALL' | 'safe' | 'caution' | 'dangerous'

function formatSkillCount(v: number): string {
  return `${Math.round(v)}`
}

function staggerStyle(ms: number): CSSProperties {
  return { '--stagger-ms': `${ms}ms` } as CSSProperties
}

const EMPTY_COUNTS: SkillsResponse['counts'] = {
  all: 0,
  global: 0,
  user: 0,
  builtin: 0,
  pending: 0,
  quarantine: 0,
}

const GUARD_FILTER_OPTIONS: readonly FacetedFilterOption<SkillGuardFilter>[] = [
  { value: 'ALL', label: '全部安全分级' },
  { value: 'safe', label: '安全', dotColor: 'var(--moss)' },
  { value: 'caution', label: '留意', dotColor: 'var(--amber)' },
  { value: 'dangerous', label: '高危', dotColor: 'var(--crimson)' },
]

const columnHelper = createMossTableColumns<SkillItem>()

function cleanDescription(raw: string): string {
  const trimmed = raw.trim()
  if (!trimmed || trimmed === '>' || trimmed === '|' || trimmed === '>-' || trimmed === '|-') {
    return '—'
  }
  return trimmed
}

function isActionableSkill(item: SkillItem): boolean {
  return Boolean(item.update_available || item.consistency_status === 'version_drift')
}

function isQuarantinedSkill(item: SkillItem): boolean {
  return item.status === 'quarantine' || item.track === 'quarantine' || item.guard === 'dangerous'
}

function InlineSkillUpgradeButton({ item }: Readonly<{ item: SkillItem }>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [dispatching, setDispatching] = useState(false)
  const cooldown = useActionCooldown(`skills:single-upgrade:${item.name}`, 60)

  const handleConfirm = useCallback(async () => {
    if (dispatching || cooldown.active) return
    if (!guardAction(`更新技能 ${item.name}`)) return
    setDispatching(true)
    const pending = notify.loading(`我去更新「${item.name}」…`, {
      id: `moss-skill-upgrade-${item.name}`,
    })
    try {
      await api.dispatchSkillUpgrade([item.name])
      cooldown.trigger()
      pending.settle.success(`我开始更新「${item.name}」了`, {
        description: '核查改动后安全更新，结果发你 Slack。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error(`暂时没能更新「${item.name}」`, {
        description: err instanceof Error ? err.message : '稍后再试',
      })
      throw err
    } finally {
      setDispatching(false)
    }
  }, [dispatching, cooldown, guardAction, item.name])

  const isDrift = item.consistency_status === 'version_drift'
  const buttonTip = isFrozen
    ? freezeTooltip
    : isDrift
      ? '版本漂移 · 点击对齐更新'
      : '有新版本 · 点击更新'

  return (
    <PopConfirm
      side="bottom"
      align="end"
      title={`更新「${item.name}」？`}
      description="我核查改动后安全更新。"
      confirmLabel="开始更新"
      confirmingLabel="开始中…"
      onConfirm={handleConfirm}
      trigger={
        <MossTooltip content={buttonTip}>
          <span className="inline-flex">
            <button
              type="button"
              data-slot={`skill-inline-upgrade-${item.name}`}
              aria-label={`更新 ${item.name}`}
              disabled={dispatching || cooldown.active || isFrozen}
              onClick={(e) => e.stopPropagation()}
              className={cn(
                'inline-flex h-5.5 cursor-pointer items-center gap-0.5 rounded-full border px-1.5 text-[10.5px] font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-55',
                isDrift
                  ? 'border-crimson-border bg-crimson-soft text-crimson-ink hover:bg-crimson hover:text-primary-foreground'
                  : 'border-amber-border bg-amber-soft text-amber-ink hover:bg-amber hover:text-primary-foreground',
              )}
            >
              {dispatching ? (
                <RiLoader4Line className="size-3 shrink-0 animate-spin" aria-hidden="true" />
              ) : (
                <RiArrowUpLine className="size-3 shrink-0" aria-hidden="true" />
              )}
              <span className="font-mono tabular-nums">
                {dispatching ? '中…' : cooldown.active ? `${cooldown.remainingSec}s` : '更新'}
              </span>
            </button>
          </span>
        </MossTooltip>
      }
    />
  )
}

function SkillSourceIcons({ item }: Readonly<{ item: SkillItem }>) {
  const target = (item.target ?? '').toLowerCase()
  const tip = `${item.track_label} · ${item.target || item.path}`

  if (item.track === 'global') {
    const hasClaude = target.includes('claude')
    const hasGemini = target.includes('gemini') || target.includes('agy')
    return (
      <MossTooltip content={tip}>
        <span aria-label={tip} className="inline-flex items-center gap-1">
          <span className="inline-flex size-5.5 items-center justify-center rounded-[6px] border border-indigo-border/60 bg-indigo-soft/75 text-indigo-ink">
            <RiGlobalLine className="size-3.5" aria-hidden="true" />
          </span>
          {hasClaude && <AgentIcon agent="claude" size="xs" showTooltip={false} />}
          {hasGemini && <AgentIcon agent="agy" size="xs" showTooltip={false} />}
        </span>
      </MossTooltip>
    )
  }

  if (item.track === 'user') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-5.5 items-center justify-center rounded-[6px] border border-primary-border/60 bg-primary-soft text-primary-ink"
        >
          <RiSparkling2Line className="size-3.5" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }

  if (item.track === 'quarantine') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-5.5 items-center justify-center rounded-[6px] border border-crimson-border/65 bg-crimson-soft text-crimson-ink"
        >
          <RiLockLine className="size-3.5" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }

  return (
    <MossTooltip content={tip}>
      <span
        aria-label={tip}
        className="inline-flex size-5.5 items-center justify-center rounded-[6px] border border-border bg-surface-stage text-muted-foreground"
      >
        <RiCpuLine className="size-3.5" aria-hidden="true" />
      </span>
    </MossTooltip>
  )
}

function SkillStatusDot({ item }: Readonly<{ item: SkillItem }>) {
  const isQuarantine = item.status === 'quarantine' || item.track === 'quarantine'
  const isDrift = item.consistency_status === 'version_drift'
  const isAttention =
    item.status === 'pending' || item.status === 'outdated' || Boolean(item.update_available)
  const isBuiltin = item.track === 'builtin'
  const tipParts = [item.status_label]
  if (isDrift) tipParts.push('版本漂移')
  else if (item.update_available) tipParts.push('有更新')
  if (item.version) tipParts.push(item.version)
  const tip = tipParts.join(' · ')

  const dotClass =
    isQuarantine || isDrift
      ? 'bg-crimson'
      : isAttention
        ? 'bg-amber'
        : isBuiltin
          ? 'bg-muted-foreground/55'
          : 'bg-moss'
  const shouldPing = isQuarantine || isDrift || isAttention

  return (
    <MossTooltip content={tip}>
      <span
        aria-label={tip}
        className="relative inline-flex size-2 shrink-0 items-center justify-center"
      >
        {shouldPing && (
          <span
            aria-hidden="true"
            className={cn(
              'larry-dot-ping motion-reduce:animate-none absolute inset-0 rounded-full',
              dotClass,
            )}
          />
        )}
        <span aria-hidden="true" className={cn('relative size-2 rounded-full', dotClass)} />
      </span>
    </MossTooltip>
  )
}

function SkillSecurityIcons({ item }: Readonly<{ item: SkillItem }>) {
  const isDangerous = item.guard === 'dangerous'
  const isCaution = item.guard === 'caution'
  const lower = item.linter.toLowerCase()
  const isBlock = lower.includes('阻断') || lower.includes('error') || lower.includes('fail')
  const isWarn =
    !isBlock &&
    (lower.includes('oversized') ||
      lower.includes('warn') ||
      (lower.includes('告警') && !lower.startsWith('0')))
  const warnMatch = item.linter.match(/(\d+)/)
  const warnNum = warnMatch ? warnMatch[1] : null

  const safetyTip = isDangerous
    ? `${item.guard_label} · 高危`
    : isCaution
      ? `${item.guard_label} · 留意`
      : `${item.guard_label} · 安全`

  return (
    <div className="inline-flex items-center justify-center gap-2">
      <MossTooltip content={safetyTip}>
        <span
          aria-label={safetyTip}
          className={cn(
            'inline-flex items-center justify-center',
            isDangerous ? 'text-crimson' : isCaution ? 'text-amber' : 'text-moss',
          )}
        >
          {isDangerous || isCaution ? (
            <RiShieldFlashFill className="size-4" aria-hidden="true" />
          ) : (
            <RiShieldCheckFill className="size-4" aria-hidden="true" />
          )}
        </span>
      </MossTooltip>

      <MossTooltip content={`体检：${item.linter}`}>
        {isBlock ? (
          <span
            aria-label={item.linter}
            className="inline-flex items-center justify-center text-crimson"
          >
            <RiErrorWarningFill className="size-3.5" aria-hidden="true" />
          </span>
        ) : isWarn ? (
          <span
            aria-label={item.linter}
            className="inline-flex items-center gap-0.5 font-mono text-[11px] font-semibold text-amber tabular-nums"
          >
            <RiAlertFill className="size-3.5 shrink-0" aria-hidden="true" />
            {warnNum && <span>{warnNum}</span>}
          </span>
        ) : (
          <span
            aria-label={item.linter}
            className="inline-flex items-center justify-center text-moss/75"
          >
            <RiCheckDoubleLine className="size-3.5" aria-hidden="true" />
          </span>
        )}
      </MossTooltip>
    </div>
  )
}

function filterDemoItems(
  items: readonly SkillItem[],
  view: SkillViewFilter,
  guard: SkillGuardFilter,
  scope: SkillSearchScope,
  query: string,
): SkillItem[] {
  const q = query.trim().toLowerCase()
  return items.filter((item) => {
    if (view === 'global' && item.track !== 'global') return false
    if (view === 'user' && item.track !== 'user') return false
    if (view === 'builtin' && item.track !== 'builtin') return false
    if (view === 'pending' && item.status !== 'pending') return false
    if (view === 'quarantine' && item.track !== 'quarantine' && item.status !== 'quarantine') {
      return false
    }
    if (guard !== 'ALL' && item.guard !== guard) return false
    if (q) {
      const target =
        scope === 'name'
          ? item.name
          : scope === 'desc'
            ? item.description
            : item.path
      if (!target.toLowerCase().includes(q)) return false
    }
    return true
  })
}

const isSkillViewFilter = isOneOf<SkillViewFilter>([
  'all',
  'global',
  'user',
  'builtin',
  'pending',
  'quarantine',
])
const isSkillGuardFilter = isOneOf<SkillGuardFilter>(['ALL', 'safe', 'caution', 'dangerous'])
const isSkillSearchScope = isOneOf<SkillSearchScope>(['name', 'desc', 'path'])

const EMPTY_SKILL_ITEMS: readonly SkillItem[] = []

let cachedSkillsData: SkillsResponse | null = null
let cachedFleetItems: SkillItem[] | null = null

export function SkillsPage({ headerCenter, onSkillsCountChange }: Readonly<SkillsPageProps>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [view, setView] = usePersistedState<SkillViewFilter>('skills.view', 'all', {
    validate: isSkillViewFilter,
  })
  const [guard, setGuard] = usePersistedState<SkillGuardFilter>('skills.guard', 'ALL', {
    validate: isSkillGuardFilter,
  })
  const [scope, setScope] = usePersistedState<SkillSearchScope>('skills.scope', 'name', {
    validate: isSkillSearchScope,
  })
  const [actionableOnly, setActionableOnly] = useState(false)
  const [query, setQuery] = useState('')
  const [hoveredHealthRing, setHoveredHealthRing] = useState<number | null>(null)

  const [data, setData] = useState<SkillsResponse | null>(() => cachedSkillsData)
  const [fleetItems, setFleetItems] = useState<SkillItem[] | null>(() => cachedFleetItems)
  const [loading, setLoading] = useState(() => cachedSkillsData === null)
  const [checkingUpdates, setCheckingUpdates] = useState(false)
  const [dispatchingUpgrade, setDispatchingUpgrade] = useState(false)
  const checkCooldown = useActionCooldown('skills:check-updates', 30)
  const upgradeCooldown = useActionCooldown('skills:dispatch-upgrade', 60)
  const [error, setError] = useState<string | null>(null)

  const loadSkills = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!silent && cachedSkillsData === null) setLoading(true)
      setError(null)
      try {
        const res = await api.getSkills(
          {
            view,
            guard: guard === 'ALL' ? undefined : guard,
            scope,
            q: query.trim() || undefined,
          },
          signal,
        )
        if (!signal?.aborted) {
          cachedSkillsData = res
          setData(res)
          if (view === 'all' && guard === 'ALL' && !query.trim()) {
            cachedFleetItems = res.items
            setFleetItems(res.items)
          }
          onSkillsCountChange?.(res.counts.all)
        }
      } catch (err: unknown) {
        if (signal?.aborted) return
        setError(err instanceof Error ? err.message : '加载技能列表失败')
      } finally {
        if (!signal?.aborted) {
          setLoading(false)
        }
      }
    },
    [view, guard, scope, query, onSkillsCountChange],
  )

  useEffect(() => {
    const controller = new AbortController()
    void loadSkills(controller.signal, cachedSkillsData !== null)
    return () => controller.abort()
  }, [loadSkills])

  // Populate fleet-wide snapshot once if the page opens with persisted filters active
  useEffect(() => {
    if (fleetItems !== null) return
    if (view === 'all' && guard === 'ALL' && !query.trim()) return
    const controller = new AbortController()
    api
      .getSkills({ view: 'all' }, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) {
          cachedFleetItems = res.items
          setFleetItems(res.items)
        }
      })
      .catch(() => {
        // Non-fatal fallback to current items
      })
    return () => controller.abort()
  }, [fleetItems, view, guard, query])

  useDashboardRefresh(() => loadSkills(undefined, true), { mode: 'manual', label: '刷新技能列表' })

  const counts = data?.counts ?? EMPTY_COUNTS

  const visibleItems = useMemo(() => {
    const raw = data?.items ?? []
    const base = isDemoMode() ? filterDemoItems(raw, view, guard, scope, query) : raw
    if (actionableOnly) {
      return base.filter(isActionableSkill)
    }
    return base
  }, [data?.items, view, guard, scope, query, actionableOnly])

  const viewTabs = useMemo<readonly AdaptiveTabItem<SkillViewFilter>[]>(
    () => [
      { value: 'all', label: '全部', count: counts.all },
      { value: 'global', label: '全局', count: counts.global },
      { value: 'user', label: '自学习', count: counts.user },
      { value: 'builtin', label: '内置', count: counts.builtin },
      { value: 'pending', label: '待批', count: counts.pending },
      { value: 'quarantine', label: '隔离', count: counts.quarantine },
    ],
    [counts],
  )

  const hasActiveFilters =
    view !== 'all' || guard !== 'ALL' || query.trim() !== '' || scope !== 'name' || actionableOnly

  const handleResetFilters = useCallback(() => {
    setView('all')
    setGuard('ALL')
    setScope('name')
    setActionableOnly(false)
    setQuery('')
  }, [setView, setGuard, setScope])

  const handleViewChange = useCallback(
    (nextView: SkillViewFilter) => {
      setActionableOnly(false)
      setView(nextView)
    },
    [setView],
  )

  const pageSearchItems = useMemo<PageSearchItem[]>(
    () =>
      (data?.items ?? []).map((item) => ({
        id: `skill:${item.id}`,
        title: item.name,
        subtitle: item.description || item.path,
        group: 'skills',
        badge: item.override_active
          ? '已自定义'
          : item.update_available
            ? '有更新'
            : item.consistency_status === 'version_drift'
              ? '版本漂移'
              : item.track_label,
        metaText: item.version || undefined,
        keywords: [item.track_label, item.path, item.description, item.source_repo ?? ''].filter(
          Boolean,
        ),
        icon: <RiSparkling2Fill className="size-4" aria-hidden="true" />,
        onSelect: () => setQuery(item.name),
      })),
    [data?.items],
  )

  usePageSearch({
    placeholder: '搜索技能…',
    query,
    onQueryChange: setQuery,
    items: pageSearchItems,
    groupLabels: { skills: '技能库' },
  })

  const handleRefresh = useCallback(() => {
    void loadSkills(undefined, true)
  }, [loadSkills])

  const handleCheckUpdates = useCallback(async () => {
    if (checkingUpdates || checkCooldown.active) return
    if (!guardAction('检查技能更新')) return
    setCheckingUpdates(true)
    const pending = notify.loading('我去核查上游技能版本…', {
      id: 'moss-skills-check',
    })
    try {
      const res = await api.checkSkillUpdates()
      const foundActionable = res.updates_available > 0 || res.drift > 0
      if (foundActionable) {
        pending.settle.warning('发现可更新技能', { description: res.message })
      } else {
        checkCooldown.trigger()
        pending.settle.success('技能版本均已对齐', { description: res.message })
      }
      await loadSkills(undefined, true)
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('检查技能更新失败', {
        description: err instanceof Error ? err.message : '稍后再试',
      })
    } finally {
      setCheckingUpdates(false)
    }
  }, [checkingUpdates, checkCooldown, guardAction, loadSkills])

  const handleDispatchUpgrade = useCallback(async () => {
    if (dispatchingUpgrade || upgradeCooldown.active) return
    if (!guardAction('更新技能')) return
    setDispatchingUpgrade(true)
    const pending = notify.loading('我去准备更新技能…', {
      id: 'moss-skills-upgrade',
    })
    try {
      await api.dispatchSkillUpgrade()
      upgradeCooldown.trigger()
      pending.settle.success('我开始更新技能了', {
        description: '核查改动后逐一更新，结果发你 Slack。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('暂时没能开始更新', {
        description: err instanceof Error ? err.message : '稍后再试',
      })
      throw err
    } finally {
      setDispatchingUpgrade(false)
    }
  }, [dispatchingUpgrade, upgradeCooldown, guardAction])

  const updatesAvailableCount = counts.updates_available ?? 0
  const driftCount = counts.drift ?? 0
  const actionableTotal = updatesAvailableCount + driftCount

  const snapshotItems = fleetItems ?? data?.items ?? EMPTY_SKILL_ITEMS

  const analytics = useMemo(() => {
    let safe = 0
    let caution = 0
    let dangerous = 0
    let customCount = 0

    for (const item of snapshotItems) {
      if (item.guard === 'dangerous') dangerous += 1
      else if (item.guard === 'caution') caution += 1
      else safe += 1

      if (item.override_active || item.track === 'user') {
        customCount += 1
      }
    }

    const totalSnapshot = snapshotItems.length
    const denom = Math.max(1, totalSnapshot)
    const safePct = totalSnapshot > 0 ? Math.round((safe / denom) * 100) : 100
    const alignedTotal = Math.max(counts.all, totalSnapshot)
    const alignedCount = Math.max(0, alignedTotal - actionableTotal)
    const alignedPct =
      alignedTotal > 0 ? Math.round((alignedCount / Math.max(1, alignedTotal)) * 100) : 100
    const customPct = totalSnapshot > 0 ? Math.round((customCount / denom) * 100) : 0

    const healthRings: ActivityRingItem[] = [
      {
        id: 'safe',
        label: '安全',
        percent: safePct,
        valueText: `${safe}/${totalSnapshot}`,
        color: CHART_PALETTE_SEQUENCE[1],
      },
      {
        id: 'aligned',
        label: '对齐',
        percent: alignedPct,
        valueText: `${alignedCount}/${alignedTotal}`,
        color: actionableTotal > 0 ? 'var(--amber)' : CHART_PALETTE_SEQUENCE[0],
      },
      {
        id: 'custom',
        label: '定制',
        percent: customPct,
        valueText: `${customCount}/${totalSnapshot}`,
        color: CHART_PALETTE_SEQUENCE[4],
      },
    ]

    const trackRows: {
      key: SkillViewFilter
      label: string
      value: number
      color: string
      icon: typeof RiGlobalLine
    }[] = [
      {
        key: 'global',
        label: '全局',
        value: counts.global,
        color: CHART_PALETTE_SEQUENCE[0],
        icon: RiGlobalLine,
      },
      {
        key: 'user',
        label: '自学习',
        value: counts.user,
        color: CHART_PALETTE_SEQUENCE[4],
        icon: RiSparkling2Line,
      },
      {
        key: 'builtin',
        label: '内置',
        value: counts.builtin,
        color: CHART_PALETTE_SEQUENCE[1],
        icon: RiCpuLine,
      },
      {
        key: 'quarantine',
        label: '隔离',
        value: counts.quarantine,
        color: CHART_PALETTE_SEQUENCE[2],
        icon: RiLockLine,
      },
    ]

    const guardRows: { key: SkillGuardFilter; label: string; value: number; color: string }[] = [
      { key: 'safe', label: '安全', value: safe, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'caution', label: '留意', value: caution, color: CHART_PALETTE_SEQUENCE[5] },
      { key: 'dangerous', label: '高危', value: dangerous, color: CHART_PALETTE_SEQUENCE[2] },
    ]

    const trackTotal = Math.max(
      1,
      trackRows.reduce((sum, r) => sum + r.value, 0),
    )
    const guardTotal = Math.max(1, safe + caution + dangerous)

    return {
      safePct,
      healthRings,
      trackRows,
      trackSlices: trackRows as ShareSlice[],
      trackTotal,
      guardRows,
      guardSlices: guardRows as ShareSlice[],
      guardTotal,
    }
  }, [snapshotItems, counts, actionableTotal])

  const viewTabsElement = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="技能分类切换"
        items={viewTabs}
        value={view}
        onChange={handleViewChange}
      />
    ),
    [viewTabs, view, handleViewChange],
  )

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        <FacetedFilter
          compact="lit"
          align="end"
          label="安全分级"
          ariaLabel="安全分级筛选"
          value={guard}
          allValue="ALL"
          onChange={setGuard}
          options={GUARD_FILTER_OPTIONS}
          icon={<RiShieldCheckLine className="size-3.5 shrink-0" aria-hidden="true" />}
        />

        {hasActiveFilters && (
          <MossTooltip side="bottom" content="重置筛选">
            <button
              type="button"
              aria-label="重置筛选"
              onClick={handleResetFilters}
              className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiCloseLine className="size-3.5" aria-hidden="true" />
            </button>
          </MossTooltip>
        )}

        {actionableTotal > 0 ? (
          <PopConfirm
            side="bottom"
            align="end"
            title={`更新这 ${actionableTotal} 项技能？`}
            description="我核查改动后逐一更新，结果发你 Slack。"
            confirmLabel="开始更新"
            confirmingLabel="开始中…"
            onConfirm={handleDispatchUpgrade}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="skills-primary-action-btn"
                    aria-label={`更新 ${actionableTotal} 项技能`}
                    disabled={dispatchingUpgrade || upgradeCooldown.active || isFrozen}
                    className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-2.5 text-xs font-semibold text-primary-foreground shadow-xs transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px]"
                  >
                    {dispatchingUpgrade ? (
                      <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                    ) : (
                      <RiSparkling2Fill className="size-3.5 shrink-0" aria-hidden="true" />
                    )}
                    <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                      {dispatchingUpgrade
                        ? '开始中…'
                        : upgradeCooldown.active
                          ? `更新中 · ${upgradeCooldown.remainingSec}s`
                          : `更新 ${actionableTotal} 项`}
                    </span>
                  </button>
                </span>
              </MossTooltip>
            }
          />
        ) : (
          <MossTooltip
            disabled={!isFrozen && !checkCooldown.active}
            content={
              isFrozen
                ? freezeTooltip
                : checkCooldown.active
                  ? `${checkCooldown.remainingSec}s 后可再查`
                  : ''
            }
          >
            <span className="inline-flex">
              <button
                type="button"
                data-slot="skills-primary-action-btn"
                aria-label="检查技能更新"
                disabled={checkingUpdates || checkCooldown.active || upgradeCooldown.active || isFrozen}
                onClick={() => void handleCheckUpdates()}
                className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-semibold text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px]"
              >
                {checkingUpdates ? (
                  <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                ) : (
                  <RiArrowUpCircleLine className="size-3.5 shrink-0" aria-hidden="true" />
                )}
                <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                  {checkingUpdates
                    ? '检查中…'
                    : upgradeCooldown.active
                      ? `更新中 · ${upgradeCooldown.remainingSec}s`
                      : checkCooldown.active
                        ? `已检查 ${checkCooldown.remainingSec}s`
                        : '检查更新'}
                </span>
              </button>
            </span>
          </MossTooltip>
        )}
      </div>
    ),
    [
      isFrozen,
      freezeTooltip,
      guard,
      setGuard,
      hasActiveFilters,
      checkingUpdates,
      dispatchingUpgrade,
      checkCooldown.active,
      checkCooldown.remainingSec,
      upgradeCooldown.active,
      upgradeCooldown.remainingSec,
      actionableTotal,
      handleResetFilters,
      handleCheckUpdates,
      handleDispatchUpgrade,
    ],
  )

  usePageChrome({
    center: headerCenter ?? viewTabsElement,
    right: headerRight,
    layoutMode: 'fixed',
    contentMaxWidth: 'full',
    contentPadding: 'compact',
  })

  const columns = useMemo(
    () => [
      columnHelper.accessor('name', {
        header: '技能',
        cell: (info) => {
          const item = info.row.original
          const showInlineUpgrade = isActionableSkill(item) && !isQuarantinedSkill(item)
          return (
            <div className="inline-flex items-center gap-2.5">
              <SkillStatusDot item={item} />
              <div className="inline-flex flex-wrap items-center gap-1.5">
                <strong className="font-mono text-[12.5px] font-semibold text-foreground">
                  {info.getValue()}
                </strong>
                {item.version && (
                  <span className="font-mono text-[10.5px] text-subtle">{item.version}</span>
                )}
                {item.override_active && (
                  <MossTooltip content="本地已自定义">
                    <span
                      data-slot="skill-override-badge"
                      aria-label="本地已自定义"
                      className="inline-flex size-4.5 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink"
                    >
                      <RiSparkling2Line className="size-2.5" aria-hidden="true" />
                    </span>
                  </MossTooltip>
                )}
                {showInlineUpgrade && <InlineSkillUpgradeButton item={item} />}
                {item.source_repo && (
                  <MossTooltip content={item.source_repo}>
                    <span
                      aria-label={item.source_repo}
                      className="inline-flex items-center text-subtle"
                    >
                      <RiGitBranchLine className="size-3" aria-hidden="true" />
                    </span>
                  </MossTooltip>
                )}
              </div>
            </div>
          )
        },
      }),
      columnHelper.accessor('track', {
        header: '来源',
        meta: { align: 'center' },
        cell: (info) => <SkillSourceIcons item={info.row.original} />,
      }),
      columnHelper.accessor('guard', {
        header: '安全',
        meta: { align: 'center' },
        cell: (info) => <SkillSecurityIcons item={info.row.original} />,
      }),
      columnHelper.accessor('description', {
        header: '说明',
        enableSorting: false,
        cell: (info) => {
          const text = cleanDescription(info.getValue())
          return (
            <span className="block max-w-[460px] truncate text-muted-foreground">
              {text}
            </span>
          )
        },
      }),
      columnHelper.accessor('updated_label', {
        header: '更新',
        meta: {
          align: 'right',
          numeric: true,
          headerClassName: 'pr-4',
          cellClassName: 'pr-4',
        },
        cell: (info) => {
          const snaps = info.row.original.snapshot_count
          return (
            <div className="inline-flex items-center justify-end gap-2 font-mono text-[11.5px] text-subtle tabular-nums">
              {snaps > 0 && (
                <MossTooltip content={`${snaps} 份快照`}>
                  <span className="inline-flex items-center gap-0.5 text-muted-foreground">
                    <RiHistoryLine className="size-3" aria-hidden="true" />
                    <span>{snaps}</span>
                  </span>
                </MossTooltip>
              )}
              <span>{info.getValue()}</span>
            </div>
          )
        },
      }),
    ],
    [],
  )

  const getRowGateTone = useCallback((row: SkillItem): GateBarTone => {
    if (isQuarantinedSkill(row)) return 'crimson'
    if (row.status === 'pending' || row.status === 'outdated' || isActionableSkill(row)) {
      return 'amber'
    }
    return null
  }, [])

  const handleHealthRingClick = useCallback(
    (ringId: string | undefined) => {
      if (ringId === 'safe') {
        setActionableOnly(false)
        setGuard((curr) => (curr === 'safe' ? 'ALL' : 'safe'))
      } else if (ringId === 'aligned') {
        if (actionableTotal > 0) {
          setView('all')
          setGuard('ALL')
          setActionableOnly((curr) => !curr)
        } else {
          handleResetFilters()
        }
      } else if (ringId === 'custom') {
        setActionableOnly(false)
        setView((curr) => (curr === 'user' ? 'all' : 'user'))
      }
    },
    [actionableTotal, handleResetFilters, setGuard, setView],
  )

  if (loading && !data) {
    return (
      <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
        <div className="grid shrink-0 grid-cols-1 gap-3 lg:grid-cols-12">
          <div className="larry-shimmer h-[154px] rounded-[var(--r-card)] lg:col-span-4" />
          <div className="larry-shimmer h-[154px] rounded-[var(--r-card)] lg:col-span-4" />
          <div className="larry-shimmer h-[154px] rounded-[var(--r-card)] lg:col-span-4" />
        </div>
        <div className="larry-shimmer min-h-[260px] flex-1 rounded-[var(--r-card)]" />
      </div>
    )
  }

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
      {/* Top Row: 3 Visual Analytics Chart Cards */}
      {data && (
        <section
          aria-label="技能指标"
          data-slot="skills-visual-charts"
          className="grid shrink-0 grid-cols-1 items-stretch gap-3 lg:grid-cols-12"
        >
          {/* Card 1: Skills Health ActivityRings (360-deg Full Rings) */}
          <div
            style={staggerStyle(0)}
            className="larry-board-card-enter flex flex-col justify-between rounded-[var(--r-card)] border border-border bg-card p-3 shadow-[var(--shadow-card)] lg:col-span-4"
          >
            <div className="mb-1.5 flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <RiShieldStarLine
                  className="larry-icon-breathe motion-reduce:animate-none size-4 text-moss"
                  aria-hidden="true"
                />
                <h2 className="m-0 text-[13px] font-semibold text-foreground">健康</h2>
              </div>
              {actionableTotal > 0 && (
                <button
                  type="button"
                  onClick={() => handleHealthRingClick('aligned')}
                  aria-pressed={actionableOnly}
                  aria-label={`筛选 ${actionableTotal} 项可更新技能`}
                  className={cn(
                    'inline-flex cursor-pointer items-center gap-0.5 rounded-full border px-2 py-0.5 font-mono text-[10.5px] font-semibold tabular-nums transition-colors',
                    actionableOnly
                      ? 'border-amber bg-amber text-primary-foreground'
                      : 'border-amber-border bg-amber-soft text-amber-ink hover:bg-amber hover:text-primary-foreground',
                  )}
                >
                  <RiArrowUpLine className="size-3 shrink-0" aria-hidden="true" />
                  <span>{actionableTotal}</span>
                </button>
              )}
            </div>

            <div className="flex flex-1 items-center gap-3">
              <div className="shrink-0">
                <ActivityRings
                  items={analytics.healthRings}
                  variant="full"
                  palette="cool"
                  size={122}
                  interactive
                  hoveredIndex={hoveredHealthRing}
                  onHoverIndexChange={setHoveredHealthRing}
                  centerReadout={{ value: `${analytics.safePct}%`, label: '安全' }}
                  ariaLabel={`技能安全率 ${analytics.safePct}%`}
                  className="[&_[data-slot=activity-ring-hero-readout]]:mt-1 [&_[data-slot=activity-ring-hero-readout]]:flex-row [&_[data-slot=activity-ring-hero-readout]]:items-baseline [&_[data-slot=activity-ring-hero-readout]]:gap-1.5 [&_[data-slot=activity-ring-hero-readout]>span:first-child]:text-sm [&_[data-slot=activity-ring-hero-readout]>span:nth-child(2)]:mt-0 [&_[data-slot=activity-ring-hero-readout]>span:nth-child(2)]:text-[11px]"
                />
              </div>

              <div className="min-w-0 flex-1 space-y-1">
                {analytics.healthRings.map((ring, idx) => {
                  const isHovered = hoveredHealthRing === idx
                  const isDimmed = hoveredHealthRing !== null && !isHovered
                  const isFiltered =
                    (ring.id === 'safe' && guard === 'safe') ||
                    (ring.id === 'aligned' && actionableOnly) ||
                    (ring.id === 'custom' && view === 'user')
                  return (
                    <button
                      key={ring.id ?? ring.label}
                      type="button"
                      aria-pressed={isFiltered}
                      onMouseEnter={() => setHoveredHealthRing(idx)}
                      onMouseLeave={() => setHoveredHealthRing(null)}
                      onFocus={() => setHoveredHealthRing(idx)}
                      onBlur={() => setHoveredHealthRing(null)}
                      onClick={() => handleHealthRingClick(ring.id)}
                      className={cn(
                        'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2 py-1 text-left text-xs transition-colors',
                        isFiltered
                          ? 'border-primary-border bg-primary-soft/65 text-foreground'
                          : isHovered
                            ? 'border-border bg-surface-stage text-foreground'
                            : 'border-transparent bg-surface-stage/50 text-foreground',
                        isDimmed && 'opacity-45',
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-2">
                        <span
                          className="size-2 shrink-0 rounded-full"
                          style={{ backgroundColor: ring.color }}
                          aria-hidden="true"
                        />
                        <span className="truncate text-[11.5px] font-medium">{ring.label}</span>
                      </span>
                      <span className="shrink-0 font-mono text-[11px] font-semibold tabular-nums text-muted-foreground">
                        {ring.valueText}
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>
          </div>

          {/* Card 2: Source Track Distribution DonutChart with Filter Sync */}
          <div
            style={staggerStyle(55)}
            className="larry-board-card-enter flex flex-col justify-between rounded-[var(--r-card)] border border-border bg-card p-3 shadow-[var(--shadow-card)] lg:col-span-4"
          >
            <div className="mb-1.5 flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <RiGitBranchLine className="size-4 text-primary" aria-hidden="true" />
                <h2 className="m-0 text-[13px] font-semibold text-foreground">来源</h2>
              </div>
              {view !== 'all' && (
                <button
                  type="button"
                  onClick={() => handleViewChange('all')}
                  aria-label="重置来源筛选"
                  className="inline-flex size-5 cursor-pointer items-center justify-center rounded-full border border-border bg-surface-stage text-muted-foreground transition-colors hover:border-primary-border hover:text-primary-ink"
                >
                  <RiCloseLine className="size-3" aria-hidden="true" />
                </button>
              )}
            </div>

            <div className="flex flex-1 items-center gap-3">
              <div className="w-[120px] shrink-0">
                <DonutChart
                  data={analytics.trackSlices}
                  centerLabel="来源"
                  centerValue={String(counts.all)}
                  formatValue={formatSkillCount}
                  height={120}
                  className="border-0 bg-transparent p-0 shadow-none hover:border-transparent [&>div]:grid-cols-1 [&>div>ul]:hidden"
                />
              </div>

              <div className="min-w-0 flex-1 space-y-0.5">
                {analytics.trackRows.map((row) => {
                  const active = view === row.key
                  const pct = Math.round((row.value / analytics.trackTotal) * 100)
                  const TrackIcon = row.icon
                  return (
                    <button
                      key={row.key}
                      type="button"
                      aria-pressed={active}
                      onClick={() => handleViewChange(active ? 'all' : row.key)}
                      className={cn(
                        'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2 py-1 text-left text-xs transition-colors',
                        active
                          ? 'border-primary-border bg-primary-soft/65 text-foreground'
                          : 'border-transparent hover:bg-surface-stage',
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-1.5">
                        <TrackIcon
                          className="size-3.5 shrink-0"
                          style={{ color: row.color }}
                          aria-hidden="true"
                        />
                        <span className="truncate text-[11.5px] font-medium text-foreground">
                          {row.label}
                        </span>
                      </span>
                      <span className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
                        <strong className="font-semibold text-foreground">{row.value}</strong> ·{' '}
                        {pct}%
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>
          </div>

          {/* Card 3: Security Guard Distribution DonutChart with Filter Sync */}
          <div
            style={staggerStyle(110)}
            className="larry-board-card-enter flex flex-col justify-between rounded-[var(--r-card)] border border-border bg-card p-3 shadow-[var(--shadow-card)] lg:col-span-4"
          >
            <div className="mb-1.5 flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <RiRadarLine className="size-4 text-moss" aria-hidden="true" />
                <h2 className="m-0 text-[13px] font-semibold text-foreground">安全</h2>
              </div>
              {guard !== 'ALL' && (
                <button
                  type="button"
                  onClick={() => setGuard('ALL')}
                  aria-label="重置安全筛选"
                  className="inline-flex size-5 cursor-pointer items-center justify-center rounded-full border border-border bg-surface-stage text-muted-foreground transition-colors hover:border-primary-border hover:text-primary-ink"
                >
                  <RiCloseLine className="size-3" aria-hidden="true" />
                </button>
              )}
            </div>

            <div className="flex flex-1 items-center gap-3">
              <div className="w-[120px] shrink-0">
                <DonutChart
                  data={analytics.guardSlices}
                  centerLabel="安全"
                  centerValue={`${analytics.safePct}%`}
                  formatValue={formatSkillCount}
                  height={120}
                  className="border-0 bg-transparent p-0 shadow-none hover:border-transparent [&>div]:grid-cols-1 [&>div>ul]:hidden"
                />
              </div>

              <div className="min-w-0 flex-1 space-y-1">
                {analytics.guardRows.map((row) => {
                  const active = guard === row.key
                  const pct = Math.round((row.value / analytics.guardTotal) * 100)
                  const activeTone =
                    row.key === 'dangerous'
                      ? 'border-crimson-border bg-crimson-soft/65'
                      : row.key === 'caution'
                        ? 'border-amber-border bg-amber-soft/65'
                        : 'border-moss-border bg-moss-soft/65'
                  return (
                    <button
                      key={row.key}
                      type="button"
                      aria-pressed={active}
                      onClick={() => setGuard(active ? 'ALL' : row.key)}
                      className={cn(
                        'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2 py-1.5 text-left text-xs transition-colors',
                        active
                          ? activeTone
                          : 'border-transparent hover:bg-surface-stage',
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-1.5">
                        <span
                          className="size-2 shrink-0 rounded-full"
                          style={{ backgroundColor: row.color }}
                          aria-hidden="true"
                        />
                        <span className="truncate text-[11.5px] font-medium text-foreground">
                          {row.label}
                        </span>
                      </span>
                      <span className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
                        <strong className="font-semibold text-foreground">{row.value}</strong> ·{' '}
                        {pct}%
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>
          </div>
        </section>
      )}

      {headerCenter && (
        <div
          data-slot="skills-track-toolbar"
          className="flex shrink-0 items-center justify-between gap-2"
        >
          <div className="min-w-0 flex-1">
            <AdaptiveTabSwitch
              size="sm"
              variant="segmented"
              label="技能分类切换"
              items={viewTabs}
              value={view}
              onChange={handleViewChange}
            />
          </div>
          <span className="shrink-0 font-mono text-[11px] text-muted-foreground tabular-nums">
            {visibleItems.length === counts.all
              ? `共 ${counts.all} 项`
              : `${visibleItems.length} / ${counts.all} 项`}
          </span>
        </div>
      )}

      {error && data && (
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3.5 py-2 text-xs text-crimson-ink">
          <span>刷新技能列表失败：{error}</span>
          <button
            type="button"
            onClick={handleRefresh}
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )}

      {error && !data ? (
        <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-5 text-xs text-crimson-ink">
          <div className="font-semibold">技能列表加载失败</div>
          <p className="mt-1 mb-0 opacity-90">{error}</p>
          <button
            type="button"
            onClick={handleRefresh}
            className="mt-3 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-3 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      ) : (
        <DataTable
          fillHeight
          data={visibleItems}
          columns={columns}
          getRowId={(row) => row.id}
          getRowGateTone={getRowGateTone}
          loading={loading}
          defaultPageSize={20}
          ariaLabel="技能列表"
          emptyTitle="暂无匹配技能"
          emptyDescription="清空筛选试试"
          footerHint={`共 ${visibleItems.length} 项`}
        />
      )}
    </div>
  )
}
