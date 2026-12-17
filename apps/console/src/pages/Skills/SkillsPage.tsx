import {
  RiAlertFill,
  RiArrowDownSLine,
  RiArrowUpCircleLine,
  RiArrowUpSLine,
  RiBox3Line,
  RiCheckboxCircleFill,
  RiCheckDoubleLine,
  RiCloseLine,
  RiErrorWarningFill,
  RiFolder3Line,
  RiForbid2Fill,
  RiGitBranchLine,
  RiHistoryLine,
  RiLoader4Line,
  RiLock2Line,
  RiPieChart2Line,
  RiRefreshLine,
  RiShieldCheckFill,
  RiShieldCheckLine,
  RiShieldFlashFill,
  RiSpam3Fill,
  RiSparkling2Fill,
  RiTimeFill,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useState } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import {
  AdaptiveTabSwitch,
  CHART_PALETTE_SEQUENCE,
  createMossTableColumns,
  DataTable,
  DonutChart,
  FacetedFilter,
  MossTooltip,
  PopConfirm,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
  type GateBarTone,
} from '../../components/larry-ui'
import { api, isDemoMode } from '../../lib/api'
import type { SkillItem, SkillsResponse, SkillViewFilter } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { isBoolean, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { SkillDetailSheet } from './SkillDetailSheet'

export interface SkillsPageProps {
  onSkillsCountChange?: (total: number) => void
}

type SkillSearchScope = 'name' | 'desc' | 'path'
type SkillGuardFilter = 'ALL' | 'safe' | 'caution' | 'dangerous'
type SkillDonutDimension = 'guard' | 'track'

const DONUT_DIMENSION_TABS: readonly AdaptiveTabItem<SkillDonutDimension>[] = [
  { value: 'guard', label: '安全门禁' },
  { value: 'track', label: '来源轨道' },
]

function formatSkillCount(v: number): string {
  return `${Math.round(v)}`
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
  { value: 'safe', label: 'Safe（通过）', dotColor: 'var(--moss)' },
  { value: 'caution', label: 'Caution（提示）', dotColor: 'var(--amber)' },
  { value: 'dangerous', label: 'Dangerous（高危）', dotColor: 'var(--crimson)' },
]

const columnHelper = createMossTableColumns<SkillItem>()

function cleanDescription(raw: string): string {
  const trimmed = raw.trim()
  if (!trimmed || trimmed === '>' || trimmed === '|' || trimmed === '>-' || trimmed === '|-') {
    return '—'
  }
  return trimmed
}

function SkillSourceIcons({ item }: Readonly<{ item: SkillItem }>) {
  const target = (item.target ?? '').toLowerCase()
  const tip = `${item.track_label} · ${item.target || item.path}`

  if (item.track === 'global') {
    const hasClaude = target.includes('claude')
    const hasGemini = target.includes('gemini') || target.includes('agy')
    if (hasClaude || hasGemini) {
      return (
        <MossTooltip content={tip}>
          <span aria-label={tip} className="inline-flex items-center gap-1">
            {hasClaude && <AgentIcon agent="claude" size="xs" showTooltip={false} />}
            {hasGemini && <AgentIcon agent="agy" size="xs" showTooltip={false} />}
          </span>
        </MossTooltip>
      )
    }
  }

  if (item.track === 'user') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-5 items-center justify-center rounded-[5px] border border-primary-border/60 bg-primary-soft text-primary-ink"
        >
          <RiSparkling2Fill className="size-3" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }

  if (item.track === 'quarantine') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-5 items-center justify-center rounded-[5px] border border-crimson-border/60 bg-crimson-soft text-crimson-ink"
        >
          <RiSpam3Fill className="size-3" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }

  return (
    <MossTooltip content={tip}>
      <span
        aria-label={tip}
        className="inline-flex size-5 items-center justify-center rounded-[5px] border border-border bg-surface-stage text-muted-foreground"
      >
        <RiBox3Line className="size-3" aria-hidden="true" />
      </span>
    </MossTooltip>
  )
}

function SkillStatusIcon({ item }: Readonly<{ item: SkillItem }>) {
  const tip = `${item.status_label}${item.version ? ` · ${item.version}` : ''}`
  if (item.status === 'quarantine') {
    return (
      <MossTooltip content={tip}>
        <span aria-label={tip} className="inline-flex items-center justify-center text-crimson">
          <RiForbid2Fill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (item.status === 'pending') {
    return (
      <MossTooltip content={tip}>
        <span aria-label={tip} className="inline-flex items-center justify-center text-amber">
          <RiTimeFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (item.status === 'outdated') {
    return (
      <MossTooltip content={tip}>
        <span aria-label={tip} className="inline-flex items-center justify-center text-amber">
          <RiRefreshLine className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (item.track === 'builtin') {
    return (
      <MossTooltip content={tip}>
        <span aria-label={tip} className="inline-flex items-center justify-center text-subtle">
          <RiLock2Line className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  return (
    <MossTooltip content={tip}>
      <span aria-label={tip} className="inline-flex items-center justify-center text-moss">
        <RiCheckboxCircleFill className="size-4" aria-hidden="true" />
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
    ? `${item.guard_label} · 触发高危特征扫描`
    : isCaution
      ? `${item.guard_label} · 含高权限 / 外网 / 配置提示`
      : `${item.guard_label} · 安全扫描通过`

  return (
    <div className="inline-flex items-center justify-center gap-2">
      <MossTooltip content={safetyTip}>
        <span
          aria-label={safetyTip}
          className={[
            'inline-flex items-center justify-center',
            isDangerous ? 'text-crimson' : isCaution ? 'text-amber' : 'text-moss',
          ].join(' ')}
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
const isSkillDonutDimension = isOneOf<SkillDonutDimension>(['guard', 'track'])

const EMPTY_SKILL_ITEMS: readonly SkillItem[] = []

function isActionableSkill(item: SkillItem): boolean {
  return Boolean(item.update_available || item.consistency_status === 'version_drift')
}

export function SkillsPage({ onSkillsCountChange }: Readonly<SkillsPageProps>) {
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
  const [stripCollapsed, setStripCollapsed] = usePersistedState<boolean>(
    'skills.visualStripCollapsed',
    false,
    { validate: isBoolean },
  )
  const [donutDim, setDonutDim] = usePersistedState<SkillDonutDimension>(
    'skills.visualStripDim',
    'guard',
    { validate: isSkillDonutDimension },
  )
  const [actionableOnly, setActionableOnly] = useState(false)
  const [query, setQuery] = useState('')

  const [data, setData] = useState<SkillsResponse | null>(null)
  const [fleetItems, setFleetItems] = useState<SkillItem[] | null>(null)
  const [loading, setLoading] = useState(true)
  const [checkingUpdates, setCheckingUpdates] = useState(false)
  const [dispatchingUpgrade, setDispatchingUpgrade] = useState(false)
  const checkCooldown = useActionCooldown('skills:check-updates', 30)
  const upgradeCooldown = useActionCooldown('skills:dispatch-upgrade', 60)
  const [error, setError] = useState<string | null>(null)
  const [reloadNonce, setReloadNonce] = useState(0)

  const [selectedSkill, setSelectedSkill] = useState<SkillItem | null>(null)

  const loadSkills = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!silent) setLoading(true)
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
          setData(res)
          if (view === 'all' && guard === 'ALL' && !query.trim()) {
            setFleetItems(res.items)
          }
          setReloadNonce((n) => n + 1)
          onSkillsCountChange?.(res.counts.all)
        }
      } catch (err: unknown) {
        if (signal?.aborted) return
        setError(err instanceof Error ? err.message : '加载技能列表失败')
      } finally {
        if (!signal?.aborted && !silent) {
          setLoading(false)
        }
      }
    },
    [view, guard, scope, query, onSkillsCountChange],
  )

  useEffect(() => {
    const controller = new AbortController()
    void loadSkills(controller.signal)
    return () => controller.abort()
  }, [loadSkills])

  // Populate fleet-wide snapshot once if the user opened the page with persisted filters active
  useEffect(() => {
    if (fleetItems !== null) return
    if (view === 'all' && guard === 'ALL' && !query.trim()) return
    const controller = new AbortController()
    api
      .getSkills({ view: 'all' }, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) {
          setFleetItems(res.items)
        }
      })
      .catch(() => {
        // Non-fatal: falls back to current filtered items
      })
    return () => controller.abort()
  }, [fleetItems, view, guard, query])

  useDashboardRefresh(() => loadSkills(), { mode: 'manual', label: '刷新技能列表' })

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
    guard !== 'ALL' || query.trim() !== '' || scope !== 'name' || actionableOnly

  const handleResetFilters = useCallback(() => {
    setGuard('ALL')
    setScope('name')
    setActionableOnly(false)
    setQuery('')
  }, [setGuard, setScope])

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
          ? '已覆写'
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
        onSelect: () => setSelectedSkill(item),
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
    const pending = notify.loading('正在核查第三方技能上游版本…', {
      id: 'moss-skills-check',
      description: '比对本地锁定版本与上游最新提交',
    })
    try {
      const res = await api.checkSkillUpdates()
      const foundActionable = res.updates_available > 0 || res.drift > 0
      if (foundActionable) {
        pending.settle.warning('检测到技能可更新或版本漂移', { description: res.message })
      } else {
        checkCooldown.trigger()
        pending.settle.success('第三方技能版本均已对齐', { description: res.message })
      }
      await loadSkills(undefined, true)
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('检查第三方技能更新失败', {
        description: err instanceof Error ? err.message : '请检查网络连接后重试',
      })
    } finally {
      setCheckingUpdates(false)
    }
  }, [checkingUpdates, checkCooldown, guardAction, loadSkills])

  const handleDispatchUpgrade = useCallback(async () => {
    if (dispatchingUpgrade || upgradeCooldown.active) return
    if (!guardAction('派发技能升级')) return
    setDispatchingUpgrade(true)
    const pending = notify.loading('正在派发技能升级指令…', {
      id: 'moss-skills-upgrade',
    })
    try {
      const res = await api.dispatchSkillUpgrade()
      upgradeCooldown.trigger()
      pending.settle.success(res.message || '已派发技能升级指令给 Moss', {
        description: `指令：${res.command}`,
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('派发技能升级指令失败', {
        description: err instanceof Error ? err.message : '请确认 Moss 会话在线',
      })
      throw err
    } finally {
      setDispatchingUpgrade(false)
    }
  }, [dispatchingUpgrade, upgradeCooldown, guardAction])

  const updatesAvailableCount = counts.updates_available ?? 0
  const driftCount = counts.drift ?? 0
  const actionableTotal = updatesAvailableCount + driftCount
  const pendingAndQuarantineTotal = counts.pending + counts.quarantine

  const snapshotItems = fleetItems ?? data?.items ?? EMPTY_SKILL_ITEMS

  const actionableSkills = useMemo(() => {
    const seen = new Set<string>()
    const list: SkillItem[] = []
    for (const item of snapshotItems) {
      if (isActionableSkill(item)) {
        if (!seen.has(item.name)) {
          seen.add(item.name)
          list.push(item)
        }
      }
    }
    return list
  }, [snapshotItems])

  const guardDistribution = useMemo(() => {
    let safe = 0
    let caution = 0
    let dangerous = 0
    for (const item of snapshotItems) {
      if (item.guard === 'dangerous') dangerous += 1
      else if (item.guard === 'caution') caution += 1
      else safe += 1
    }
    return [
      { key: 'safe', label: 'Safe（通过）', value: safe, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'caution', label: 'Caution（提示）', value: caution, color: CHART_PALETTE_SEQUENCE[5] },
      { key: 'dangerous', label: 'Dangerous（高危）', value: dangerous, color: CHART_PALETTE_SEQUENCE[2] },
    ]
  }, [snapshotItems])

  const trackDistribution = useMemo(
    () => [
      { key: 'global', label: '全局共享', value: counts.global, color: CHART_PALETTE_SEQUENCE[0] },
      { key: 'user', label: '自学习', value: counts.user, color: CHART_PALETTE_SEQUENCE[4] },
      { key: 'builtin', label: '内置托管', value: counts.builtin, color: CHART_PALETTE_SEQUENCE[1] },
      { key: 'quarantine', label: '隔离检疫', value: counts.quarantine, color: CHART_PALETTE_SEQUENCE[2] },
    ],
    [counts.global, counts.user, counts.builtin, counts.quarantine],
  )

  const activeDonutData = donutDim === 'guard' ? guardDistribution : trackDistribution
  const activeDonutCenterLabel = donutDim === 'guard' ? '安全门禁' : '来源轨道'

  const headerCenter = useMemo(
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
        <MossTooltip
          side="bottom"
          content={
            <div className="space-y-1 text-left">
              <div className="font-semibold">技能扫描目录与来源</div>
              <div className="space-y-0.5 font-mono text-[11px] opacity-90">
                <div>~/.claude/skills</div>
                <div>~/.gemini/config/skills.json (单源共享)</div>
                <div>~/.agents/.skill-lock.json (第三方锁定)</div>
                <div>skills-user/</div>
                <div>builtin (托管内置)</div>
              </div>
            </div>
          }
        >
          <span
            tabIndex={0}
            aria-label="技能扫描目录"
            className="hidden size-8 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground sm:inline-flex"
          >
            <RiFolder3Line className="size-3.5" aria-hidden="true" />
          </span>
        </MossTooltip>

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

        {/* Unified fixed-width stateful action: Check Updates when clean -> Upgrade N when actionable */}
        {actionableTotal > 0 ? (
          <PopConfirm
            side="bottom"
            align="end"
            className="w-[320px] max-w-[calc(100vw-2rem)]"
            title={`派发 %skills-upgrade 升级 ${actionableTotal} 项技能？`}
            description={
              <div className="space-y-2">
                <p className="m-0">
                  将向 Agent 派发 <code className="font-mono text-foreground">%skills-upgrade</code>
                  ，执行差异安全预检、单源收敛升级并在 Slack 私信汇报结果（内置技能随重启自动对齐）。
                </p>
                {actionableSkills.length > 0 && (
                  <ul className="m-0 max-h-32 space-y-1 overflow-y-auto overscroll-contain rounded-[var(--r-micro)] border border-border bg-surface-stage/80 p-2 pl-2">
                    {actionableSkills.slice(0, 5).map((item) => {
                      const delta =
                        item.installed_commit &&
                        item.latest_commit &&
                        item.installed_commit !== item.latest_commit
                          ? `@${item.installed_commit} → @${item.latest_commit}`
                          : item.consistency_status === 'version_drift'
                            ? '版本不一致'
                            : item.expected_version
                              ? `→ v${item.expected_version}`
                              : '有新版本'
                      return (
                        <li
                          key={item.id}
                          className="flex list-none items-center justify-between gap-2 text-[11px]"
                        >
                          <span className="min-w-0 truncate font-mono font-medium text-foreground">
                            {item.name}
                          </span>
                          <span
                            className={
                              item.consistency_status === 'version_drift'
                                ? 'shrink-0 font-mono text-[10.5px] text-crimson-ink tabular-nums'
                                : 'shrink-0 font-mono text-[10.5px] text-amber-ink tabular-nums'
                            }
                          >
                            {delta}
                          </span>
                        </li>
                      )
                    })}
                    {actionableSkills.length > 5 && (
                      <li className="list-none pt-0.5 text-[10.5px] text-subtle">
                        … 其余还有 {actionableSkills.length - 5} 项待处理
                      </li>
                    )}
                  </ul>
                )}
                <div className="flex items-center justify-between gap-2 pt-0.5 text-[10.5px] text-subtle">
                  <span className="font-mono tabular-nums">
                    {data?.updates_checked_at
                      ? `上次核查 ${data.updates_checked_at.replace('T', ' ').slice(5, 16)}`
                      : '尚未核查上游'}
                  </span>
                  <button
                    type="button"
                    disabled={checkingUpdates || checkCooldown.active || isFrozen}
                    onClick={() => void handleCheckUpdates()}
                    className="inline-flex cursor-pointer items-center gap-1 font-medium text-muted-foreground transition-colors hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RiRefreshLine
                      className={['size-3', checkingUpdates && 'animate-spin']
                        .filter(Boolean)
                        .join(' ')}
                      aria-hidden="true"
                    />
                    <span>
                      {checkingUpdates
                        ? '核查中…'
                        : checkCooldown.active
                          ? `已核查 ${checkCooldown.remainingSec}s`
                          : '重新核查'}
                    </span>
                  </button>
                </div>
              </div>
            }
            confirmLabel="确认派发"
            confirmingLabel="派发中…"
            onConfirm={handleDispatchUpgrade}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="skills-primary-action-btn"
                    aria-label={`升级 ${actionableTotal} 项技能`}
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
                        ? '派发中…'
                        : upgradeCooldown.active
                          ? `已派发 ${upgradeCooldown.remainingSec}s`
                          : `升级 ${actionableTotal} 项`}
                    </span>
                  </button>
                </span>
              </MossTooltip>
            }
          />
        ) : (
          <MossTooltip
            content={
              isFrozen
                ? freezeTooltip
                : checkCooldown.active
                  ? `上游版本已核查，请 ${checkCooldown.remainingSec} 秒后再试`
                  : '核查第三方技能上游更新（内置托管技能随重启自动对齐）'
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
                      ? `已派发 ${upgradeCooldown.remainingSec}s`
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
      actionableSkills,
      data?.updates_checked_at,
      handleResetFilters,
      handleCheckUpdates,
      handleDispatchUpgrade,
    ],
  )

  usePageChrome({
    center: headerCenter,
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
          return (
            <div className="inline-flex items-center gap-2">
              <SkillStatusIcon item={item} />
              <div className="inline-flex flex-wrap items-center gap-1.5">
                <strong className="font-mono text-[12.5px] font-semibold text-foreground">
                  {info.getValue()}
                </strong>
                {item.version && (
                  <span className="font-mono text-[10.5px] text-subtle">{item.version}</span>
                )}
                {item.override_active && (
                  <MossTooltip
                    content={
                      item.override_updated_at
                        ? `存在 L1 热叠加覆写规则（更新于 ${item.override_updated_at.replace('T', ' ').slice(0, 16)}），优先于内置底座生效`
                        : '存在 L1 热叠加覆写规则，优先于内置底座生效'
                    }
                  >
                    <span
                      data-slot="skill-override-badge"
                      className="inline-flex items-center rounded-full border border-primary-border bg-primary-soft px-1.5 py-0.5 text-[10px] font-semibold leading-none text-primary-ink"
                    >
                      已覆写
                    </span>
                  </MossTooltip>
                )}
                {item.consistency_status === 'version_drift' ? (
                  <MossTooltip content={item.consistency_detail || '多端或同源仓库版本不一致'}>
                    <span className="inline-flex items-center rounded-full border border-crimson-border bg-crimson-soft px-1.5 py-0.5 text-[10px] font-semibold leading-none text-crimson-ink">
                      版本不一致
                    </span>
                  </MossTooltip>
                ) : item.update_available ? (
                  <MossTooltip
                    content={
                      item.consistency_detail ||
                      (item.latest_commit
                        ? `上游有新版本：@${item.latest_commit}`
                        : item.expected_version
                          ? `可升级至 v${item.expected_version}`
                          : '上游有新版本')
                    }
                  >
                    <span className="inline-flex items-center gap-0.5 rounded-full border border-amber-border bg-amber-soft px-1.5 py-0.5 text-[10px] font-semibold leading-none text-amber-ink">
                      <RiArrowUpCircleLine className="size-2.5 shrink-0" aria-hidden="true" />
                      <span>有新版本</span>
                    </span>
                  </MossTooltip>
                ) : null}
                {item.source_repo && (
                  <MossTooltip
                    content={`第三方来源：${item.source_repo}${item.installed_commit ? ` @${item.installed_commit}` : ''}`}
                  >
                    <span
                      aria-label={`第三方来源：${item.source_repo}`}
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
        header: '安全 · 体检',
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
                <MossTooltip content={`${snaps} 份历史快照`}>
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
    if (row.status === 'quarantine' || row.track === 'quarantine' || row.guard === 'dangerous') {
      return 'crimson'
    }
    if (
      row.status === 'pending' ||
      row.status === 'outdated' ||
      row.update_available ||
      row.consistency_status === 'version_drift'
    ) {
      return 'amber'
    }
    return null
  }, [])

  const handleTileTotalClick = useCallback(() => {
    setView('all')
    setGuard('ALL')
    setActionableOnly(false)
  }, [setView, setGuard])

  const handleTileActionableClick = useCallback(() => {
    if (actionableOnly) {
      setActionableOnly(false)
      return
    }
    setView('all')
    setGuard('ALL')
    setActionableOnly(true)
  }, [actionableOnly, setView, setGuard])

  const handleTilePendingQuarantineClick = useCallback(() => {
    setActionableOnly(false)
    setGuard('ALL')
    if (view === 'pending') {
      setView(counts.quarantine > 0 ? 'quarantine' : 'all')
    } else if (view === 'quarantine') {
      setView('all')
    } else if (counts.pending > 0) {
      setView('pending')
    } else if (counts.quarantine > 0) {
      setView('quarantine')
    } else {
      setView('pending')
    }
  }, [view, counts.pending, counts.quarantine, setView, setGuard])

  const isTotalTileActive = view === 'all' && guard === 'ALL' && !actionableOnly
  const isPendingQuarantineTileActive = view === 'pending' || view === 'quarantine'

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
      {/* Collapsible Fleet Skills Visual Strip */}
      {data && (
        <section
          aria-label="技能库态势概览"
          data-slot="fleet-skills-visual-strip"
          className="shrink-0 rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]"
        >
          <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                <RiPieChart2Line className="size-3.5 text-primary" aria-hidden="true" />
                <span>技能态势概览</span>
              </span>

              {stripCollapsed && (
                <div className="flex flex-wrap items-center gap-1.5 text-[11px] font-mono tabular-nums">
                  <span className="rounded-full border border-border bg-surface-stage px-2 py-0.5 text-foreground">
                    已安装 {counts.all}
                  </span>
                  <span
                    className={
                      actionableTotal > 0
                        ? 'rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 text-amber-ink'
                        : 'rounded-full border border-border bg-surface-stage px-2 py-0.5 text-muted-foreground'
                    }
                  >
                    可升级/漂移 {actionableTotal}
                  </span>
                  <span
                    className={
                      pendingAndQuarantineTotal > 0
                        ? 'rounded-full border border-crimson-border bg-crimson-soft px-2 py-0.5 text-crimson-ink'
                        : 'rounded-full border border-border bg-surface-stage px-2 py-0.5 text-muted-foreground'
                    }
                  >
                    待批/隔离 {pendingAndQuarantineTotal}
                  </span>
                </div>
              )}

              {actionableOnly && (
                <span className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 text-[11px] font-semibold text-amber-ink">
                  <span>仅看可升级 / 漂移</span>
                  <button
                    type="button"
                    aria-label="清除可升级筛选"
                    onClick={() => setActionableOnly(false)}
                    className="inline-flex size-3.5 cursor-pointer items-center justify-center rounded-full hover:bg-amber/20"
                  >
                    <RiCloseLine className="size-3" aria-hidden="true" />
                  </button>
                </span>
              )}
            </div>

            <div className="flex shrink-0 items-center gap-2">
              {!stripCollapsed && (
                <AdaptiveTabSwitch
                  size="sm"
                  variant="segmented"
                  collapseStrategy="never"
                  label="技能分布维度切换"
                  items={DONUT_DIMENSION_TABS}
                  value={donutDim}
                  onChange={setDonutDim}
                  className="w-fit"
                />
              )}
              <button
                type="button"
                aria-expanded={!stripCollapsed}
                onClick={() => setStripCollapsed((c) => !c)}
                className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <span>{stripCollapsed ? '展开态势' : '收起'}</span>
                {stripCollapsed ? (
                  <RiArrowDownSLine className="size-3.5" aria-hidden="true" />
                ) : (
                  <RiArrowUpSLine className="size-3.5" aria-hidden="true" />
                )}
              </button>
            </div>
          </div>

          {!stripCollapsed && (
            <div className="grid grid-cols-1 items-center gap-3 border-t border-border/80 px-3.5 py-3 lg:grid-cols-12">
              <div className="lg:col-span-5">
                <DonutChart
                  data={activeDonutData}
                  centerLabel={activeDonutCenterLabel}
                  formatValue={formatSkillCount}
                  height={138}
                  className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
                />
              </div>

              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3 lg:col-span-7">
                <button
                  type="button"
                  data-slot="skills-tile-total"
                  aria-pressed={isTotalTileActive}
                  onClick={handleTileTotalClick}
                  className={[
                    'flex cursor-pointer flex-col justify-between gap-2 rounded-[var(--r-control)] border p-3 text-left transition-colors',
                    isTotalTileActive
                      ? 'border-primary-border bg-primary-soft/55'
                      : 'border-border bg-surface-stage/70 hover:border-primary-border/70 hover:bg-primary-soft/35',
                  ].join(' ')}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11.5px] font-medium text-muted-foreground">
                      已安装技能总量
                    </span>
                    <span className="inline-flex size-6 items-center justify-center rounded-[var(--r-micro)] border border-primary-border/60 bg-primary-soft text-primary-ink">
                      <RiSparkling2Fill className="size-3.5" aria-hidden="true" />
                    </span>
                  </div>
                  <div className="font-mono text-2xl font-bold leading-none text-foreground tabular-nums">
                    {counts.all}
                  </div>
                  <div className="truncate font-mono text-[10.5px] text-subtle tabular-nums">
                    全局 {counts.global} · 自学 {counts.user} · 内置 {counts.builtin}
                  </div>
                </button>

                <button
                  type="button"
                  data-slot="skills-tile-actionable"
                  aria-pressed={actionableOnly}
                  onClick={handleTileActionableClick}
                  className={[
                    'flex cursor-pointer flex-col justify-between gap-2 rounded-[var(--r-control)] border p-3 text-left transition-colors',
                    actionableOnly
                      ? 'border-amber-border bg-amber-soft/80'
                      : 'border-border bg-surface-stage/70 hover:border-amber-border/70 hover:bg-amber-soft/35',
                  ].join(' ')}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11.5px] font-medium text-muted-foreground">
                      可升级 / 漂移数
                    </span>
                    <span
                      className={[
                        'inline-flex size-6 items-center justify-center rounded-[var(--r-micro)] border',
                        actionableTotal > 0
                          ? 'border-amber-border bg-amber-soft text-amber-ink'
                          : 'border-moss-border/60 bg-moss-soft text-moss-ink',
                      ].join(' ')}
                    >
                      <RiArrowUpCircleLine className="size-3.5" aria-hidden="true" />
                    </span>
                  </div>
                  <div
                    className={[
                      'font-mono text-2xl font-bold leading-none tabular-nums',
                      actionableTotal > 0 ? 'text-amber-ink' : 'text-foreground',
                    ].join(' ')}
                  >
                    {actionableTotal}
                  </div>
                  <div className="truncate font-mono text-[10.5px] text-subtle tabular-nums">
                    新版 {updatesAvailableCount} · 漂移 {driftCount}
                  </div>
                </button>

                <button
                  type="button"
                  data-slot="skills-tile-pending-quarantine"
                  aria-pressed={isPendingQuarantineTileActive}
                  onClick={handleTilePendingQuarantineClick}
                  className={[
                    'flex cursor-pointer flex-col justify-between gap-2 rounded-[var(--r-control)] border p-3 text-left transition-colors',
                    isPendingQuarantineTileActive
                      ? 'border-crimson-border bg-crimson-soft/75'
                      : 'border-border bg-surface-stage/70 hover:border-crimson-border/70 hover:bg-crimson-soft/35',
                  ].join(' ')}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11.5px] font-medium text-muted-foreground">
                      待审批 / 隔离数
                    </span>
                    <span
                      className={[
                        'inline-flex size-6 items-center justify-center rounded-[var(--r-micro)] border',
                        pendingAndQuarantineTotal > 0
                          ? 'border-crimson-border bg-crimson-soft text-crimson-ink'
                          : 'border-moss-border/60 bg-moss-soft text-moss-ink',
                      ].join(' ')}
                    >
                      <RiShieldFlashFill className="size-3.5" aria-hidden="true" />
                    </span>
                  </div>
                  <div
                    className={[
                      'font-mono text-2xl font-bold leading-none tabular-nums',
                      counts.quarantine > 0
                        ? 'text-crimson-ink'
                        : counts.pending > 0
                          ? 'text-amber-ink'
                          : 'text-foreground',
                    ].join(' ')}
                  >
                    {pendingAndQuarantineTotal}
                  </div>
                  <div className="truncate font-mono text-[10.5px] text-subtle tabular-nums">
                    待批 {counts.pending} · 隔离 {counts.quarantine}
                  </div>
                </button>
              </div>
            </div>
          )}
        </section>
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
          selectedRowId={selectedSkill?.id ?? null}
          onRowClick={setSelectedSkill}
          loading={loading}
          defaultPageSize={20}
          ariaLabel="全局与内置技能列表"
          emptyTitle="未找到匹配的技能"
          emptyDescription="尝试清空搜索词或切换来源标签"
          footerHint={`共 ${visibleItems.length} 项`}
        />
      )}

      <SkillDetailSheet
        skill={selectedSkill}
        open={selectedSkill !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedSkill(null)
        }}
        onOverrideReset={() => {
          setSelectedSkill((prev) =>
            prev
              ? {
                  ...prev,
                  override_active: false,
                  override_content: null,
                  override_updated_at: null,
                }
              : null,
          )
          void loadSkills(undefined, true)
        }}
        refreshKey={reloadNonce}
      />
    </div>
  )
}
