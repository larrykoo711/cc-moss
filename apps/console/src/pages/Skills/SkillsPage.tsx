import {
  RiAlertFill,
  RiArrowUpCircleLine,
  RiBox3Line,
  RiCheckboxCircleFill,
  RiCheckDoubleLine,
  RiCloseLine,
  RiDownloadCloud2Line,
  RiErrorWarningFill,
  RiFolder3Line,
  RiForbid2Fill,
  RiGitBranchLine,
  RiHistoryLine,
  RiLoader4Line,
  RiLock2Line,
  RiRefreshLine,
  RiShieldCheckFill,
  RiShieldCheckLine,
  RiShieldFlashFill,
  RiSpam3Fill,
  RiSparkling2Fill,
  RiTimeFill,
} from '@remixicon/react'
import { HoverCard as HoverCardPrimitive } from 'radix-ui'
import { useCallback, useEffect, useMemo, useState } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import { notify } from '../../lib/notify'
import {
  AdaptiveTabSwitch,
  createMossTableColumns,
  DataTable,
  FacetedFilter,
  MossTooltip,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
  type GateBarTone,
} from '../../components/larry-ui'
import { api, isDemoMode } from '../../lib/api'
import type { SkillItem, SkillsResponse, SkillViewFilter } from '../../lib/types'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { SkillDetailSheet } from './SkillDetailSheet'

export interface SkillsPageProps {
  onSkillsCountChange?: (total: number) => void
}

type SkillSearchScope = 'name' | 'desc' | 'path'
type SkillGuardFilter = 'ALL' | 'safe' | 'caution' | 'dangerous'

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

export function SkillsPage({ onSkillsCountChange }: Readonly<SkillsPageProps>) {
  const [view, setView] = usePersistedState<SkillViewFilter>('skills.view', 'all', {
    validate: isSkillViewFilter,
  })
  const [guard, setGuard] = usePersistedState<SkillGuardFilter>('skills.guard', 'ALL', {
    validate: isSkillGuardFilter,
  })
  const [scope, setScope] = usePersistedState<SkillSearchScope>('skills.scope', 'name', {
    validate: isSkillSearchScope,
  })
  const [query, setQuery] = useState('')

  const [data, setData] = useState<SkillsResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [syncing, setSyncing] = useState(false)
  const [checkingUpdates, setCheckingUpdates] = useState(false)
  const [dispatchingUpgrade, setDispatchingUpgrade] = useState(false)
  const [upgradeCardOpen, setUpgradeCardOpen] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [reloadNonce, setReloadNonce] = useState(0)

  const [selectedSkill, setSelectedSkill] = useState<SkillItem | null>(null)

  const loadSkills = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true)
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
          setReloadNonce((n) => n + 1)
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
    void loadSkills(controller.signal)
    return () => controller.abort()
  }, [loadSkills])

  useDashboardRefresh(() => loadSkills(), { mode: 'manual', label: '刷新技能列表' })

  const counts = data?.counts ?? EMPTY_COUNTS

  const visibleItems = useMemo(() => {
    const raw = data?.items ?? []
    if (isDemoMode()) {
      return filterDemoItems(raw, view, guard, scope, query)
    }
    return raw
  }, [data?.items, view, guard, scope, query])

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

  const hasActiveFilters = guard !== 'ALL' || query.trim() !== '' || scope !== 'name'

  const handleResetFilters = useCallback(() => {
    setGuard('ALL')
    setScope('name')
    setQuery('')
  }, [])

  const pageSearchItems = useMemo<PageSearchItem[]>(
    () =>
      (data?.items ?? []).map((item) => ({
        id: `skill:${item.id}`,
        title: item.name,
        subtitle: item.description || item.path,
        group: 'skills',
        badge: item.update_available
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
    void loadSkills()
  }, [loadSkills])

  const handleSyncBuiltin = useCallback(async () => {
    setSyncing(true)
    const pending = notify.loading('正在同步内置与全局技能…', {
      id: 'moss-skills-sync',
      description: '对账 ~/.claude/skills 与 skills.json 单源索引',
    })
    try {
      const res = await api.syncBuiltinSkills()
      const description =
        res.updated_paths.length > 0
          ? `已更新 ${res.updated_paths.length} 处路径`
          : '全部路径均已是最新单源状态'
      pending.settle.success(res.message || '内置与全局技能已同步对齐', { description })
      await loadSkills()
    } catch (err) {
      pending.settle.error('同步内置技能失败', {
        description: err instanceof Error ? err.message : '请检查本机目录权限',
      })
    } finally {
      setSyncing(false)
    }
  }, [loadSkills])

  const handleCheckUpdates = useCallback(async () => {
    setCheckingUpdates(true)
    const pending = notify.loading('正在核查第三方技能上游版本…', {
      id: 'moss-skills-check',
      description: '比对本地锁定版本与上游最新提交',
    })
    try {
      const res = await api.checkSkillUpdates()
      if (res.updates_available > 0 || res.drift > 0) {
        pending.settle.warning('检测到技能可更新或版本漂移', { description: res.message })
      } else {
        pending.settle.success('第三方技能版本均已对齐', { description: res.message })
      }
      await loadSkills()
    } catch (err) {
      pending.settle.error('检查第三方技能更新失败', {
        description: err instanceof Error ? err.message : '请检查网络连接后重试',
      })
    } finally {
      setCheckingUpdates(false)
    }
  }, [loadSkills])

  const handleDispatchUpgrade = useCallback(async () => {
    setDispatchingUpgrade(true)
    const pending = notify.loading('正在派发技能升级指令…', {
      id: 'moss-skills-upgrade',
    })
    try {
      const res = await api.dispatchSkillUpgrade()
      pending.settle.success(res.message || '已派发技能升级指令给 Moss', {
        description: `指令：${res.command}`,
      })
      setUpgradeCardOpen(false)
    } catch (err) {
      pending.settle.error('派发技能升级指令失败', {
        description: err instanceof Error ? err.message : '请确认 Moss 会话在线',
      })
    } finally {
      setDispatchingUpgrade(false)
    }
  }, [])

  const updatesAvailableCount = counts.updates_available ?? 0
  const driftCount = counts.drift ?? 0
  const actionableSkills = useMemo(() => {
    const items = data?.items ?? []
    const seen = new Set<string>()
    const list: SkillItem[] = []
    for (const item of items) {
      if (item.update_available || item.consistency_status === 'version_drift') {
        if (!seen.has(item.name)) {
          seen.add(item.name)
          list.push(item)
        }
      }
    }
    return list
  }, [data?.items])

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="技能分类切换"
        items={viewTabs}
        value={view}
        onChange={setView}
      />
    ),
    [viewTabs, view],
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

        <HoverCardPrimitive.Root
          open={upgradeCardOpen}
          onOpenChange={setUpgradeCardOpen}
          openDelay={160}
          closeDelay={240}
        >
          <HoverCardPrimitive.Trigger asChild>
            <button
              type="button"
              data-slot="check-skill-updates-btn"
              aria-label="检查更新"
              disabled={checkingUpdates}
              onClick={() => void handleCheckUpdates()}
              className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-semibold text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-55"
            >
              {checkingUpdates ? (
                <RiLoader4Line className="size-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <RiArrowUpCircleLine className="size-3.5 shrink-0" aria-hidden="true" />
              )}
              <span className="hidden sm:inline">{checkingUpdates ? '检查中…' : '检查更新'}</span>
              {updatesAvailableCount > 0 && !checkingUpdates && (
                <span className="inline-flex h-4 min-w-4 items-center justify-center rounded-full bg-amber px-1 font-mono text-[10px] font-bold text-white tabular-nums">
                  {updatesAvailableCount}
                </span>
              )}
            </button>
          </HoverCardPrimitive.Trigger>

          <HoverCardPrimitive.Portal>
            <HoverCardPrimitive.Content
              side="bottom"
              align="end"
              sideOffset={8}
              data-slot="skill-upgrade-hover-card"
              className="larry-popover-surface z-50 w-80 rounded-[var(--r-card)] border border-border-control bg-card p-3.5 text-xs text-foreground shadow-[var(--shadow-lg)]"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="font-semibold text-foreground">
                    {updatesAvailableCount > 0 || driftCount > 0
                      ? '发现可升级 / 待对齐技能'
                      : '上游技能版本已同步'}
                  </div>
                  <div className="mt-0.5 text-[11px] text-muted-foreground">
                    {data?.updates_checked_at
                      ? `上次检查：${data.updates_checked_at.replace('T', ' ').slice(0, 19)}`
                      : '点击「检查更新」拉取上游最新提交'}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  {updatesAvailableCount > 0 && (
                    <span className="inline-flex items-center rounded-full border border-amber-border bg-amber-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-amber-ink tabular-nums">
                      {updatesAvailableCount} 新版
                    </span>
                  )}
                  {driftCount > 0 && (
                    <span className="inline-flex items-center rounded-full border border-crimson-border bg-crimson-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-crimson-ink tabular-nums">
                      {driftCount} 漂移
                    </span>
                  )}
                </div>
              </div>

              {actionableSkills.length > 0 && (
                <ul className="mt-2.5 mb-0 max-h-40 space-y-1 overflow-auto rounded-[var(--r-control-sm)] border border-border bg-surface-stage/70 p-2 pl-2">
                  {actionableSkills.slice(0, 6).map((item) => {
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
                          className={[
                            'shrink-0 font-mono text-[10.5px] tabular-nums',
                            item.consistency_status === 'version_drift'
                              ? 'text-crimson-ink'
                              : 'text-amber-ink',
                          ].join(' ')}
                        >
                          {delta}
                        </span>
                      </li>
                    )
                  })}
                  {actionableSkills.length > 6 && (
                    <li className="list-none pt-0.5 text-[10.5px] text-subtle">
                      … 其余还有 {actionableSkills.length - 6} 项待处理
                    </li>
                  )}
                </ul>
              )}

              <div className="mt-3 space-y-1.5 border-t border-border/80 pt-2.5">
                <button
                  type="button"
                  data-slot="dispatch-skill-upgrade-btn"
                  disabled={dispatchingUpgrade}
                  onClick={() => void handleDispatchUpgrade()}
                  className={[
                    'inline-flex h-8 w-full cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] px-3 text-xs font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-55',
                    updatesAvailableCount > 0 || driftCount > 0
                      ? 'bg-primary text-primary-foreground shadow-xs hover:bg-primary/90'
                      : 'border border-border bg-surface-stage text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                  ].join(' ')}
                >
                  {dispatchingUpgrade ? (
                    <RiLoader4Line className="size-3.5 animate-spin" aria-hidden="true" />
                  ) : (
                    <RiSparkling2Fill className="size-3.5 shrink-0" aria-hidden="true" />
                  )}
                  <span>
                    {dispatchingUpgrade
                      ? '正在派发升级指令…'
                      : updatesAvailableCount > 0 || driftCount > 0
                        ? `一键升级（派发 %skills-upgrade）`
                        : '让 Moss 巡检并升级技能'}
                  </span>
                </button>
                <p className="m-0 text-[10.5px] leading-snug text-muted-foreground">
                  发送 <code className="font-mono text-foreground">%skills-upgrade</code> 给
                  kube-agent 执行差异安全预检、单源收敛升级，并在 Slack 私信汇报结果。
                </p>
              </div>
            </HoverCardPrimitive.Content>
          </HoverCardPrimitive.Portal>
        </HoverCardPrimitive.Root>

        <MossTooltip side="bottom" content={syncing ? '正在同步内置托管技能…' : '同步内置托管技能（对齐最新版本）'}>
          <button
            type="button"
            data-slot="sync-builtin-skills-btn"
            aria-label="同步内置技能"
            disabled={syncing}
            onClick={() => void handleSyncBuiltin()}
            className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary-border bg-primary-soft px-2.5 text-xs font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
          >
            {syncing ? (
              <RiLoader4Line className="size-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <RiDownloadCloud2Line className="size-3.5 shrink-0" aria-hidden="true" />
            )}
            <span className="hidden sm:inline">{syncing ? '同步中…' : '同步内置'}</span>
          </button>
        </MossTooltip>
      </div>
    ),
    [
      guard,
      hasActiveFilters,
      syncing,
      checkingUpdates,
      dispatchingUpgrade,
      upgradeCardOpen,
      updatesAvailableCount,
      driftCount,
      actionableSkills,
      data?.updates_checked_at,
      handleResetFilters,
      handleCheckUpdates,
      handleDispatchUpgrade,
      handleSyncBuiltin,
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

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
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
        refreshKey={reloadNonce}
      />
    </div>
  )
}
