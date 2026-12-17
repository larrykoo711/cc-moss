import {
  RiArrowUpCircleLine,
  RiHardDrive2Line,
  RiLoader4Line,
  RiPulseLine,
  RiRadarLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
  RiToolsLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { CcMossIcon } from '../../components/CcMossIcon'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  ActivityRings,
  CHART_PALETTE_SEQUENCE,
  DonutChart,
  MossTooltip,
  PopConfirm,
  StatusPill,
  useDashboardRefresh,
  type ActivityRingItem,
  type ShareSlice,
  type StatusPillTone,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { cn } from '../../lib/cn'
import { formatClockTime } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type { RuntimeItem, RuntimeWatchResponse, WatchModuleStatus } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'

interface WatchPageProps {
  botName: string
  onAlertCountChange?: (count: number) => void
}

function statusToTone(status: string): StatusPillTone {
  if (
    status === 'alert' ||
    status === 'unlinked_sessions' ||
    status === 'missing' ||
    status === 'urgent' ||
    status === 'broken'
  ) {
    return 'crimson'
  }
  if (
    status === 'warn' ||
    status === 'update_available' ||
    status === 'outdated_sessions' ||
    status === 'outdated' ||
    status === 'incomplete'
  ) {
    return 'amber'
  }
  if (status === 'idle' || status === 'not_installed' || status === 'unknown') {
    return 'neutral'
  }
  return 'moss'
}

function hookLabel(raw: string): string {
  switch (raw) {
    case 'current':
    case 'ok':
      return '正常'
    case 'outdated':
      return '待更新'
    case 'incomplete':
      return '不完整'
    case 'broken':
      return '异常'
    case 'not_installed':
      return '未安装'
    default:
      return raw
  }
}

function watchStatusLabel(status: string): string {
  if (status === 'ok') return '正常'
  if (status === 'warn') return '需关注'
  if (status === 'alert') return '告警'
  return '待机'
}

function watchShortLabel(mod: WatchModuleStatus): string {
  switch (mod.id) {
    case 'session_lifecycle':
      return '会话'
    case 'runtime_binary':
      return '运行时'
    case 'env_hygiene':
      return '环境与权限'
    case 'disk_resource':
      return '磁盘空间'
    case 'quota_skills':
      return '技能'
    default:
      return mod.label
  }
}

function runtimeShortLabel(item: RuntimeItem): string {
  if (item.id === 'agy') return 'Antigravity'
  if (item.id === 'claude') return 'Claude Code'
  if (item.id === 'cc-moss') return 'cc-moss'
  if (item.id === 'tmux') return 'tmux'
  return item.label
}

function runtimeShortStatus(item: RuntimeItem): string {
  if (!item.installed || item.status === 'missing') return '未安装'
  if (item.unlinked_sessions > 0) return '失效'
  if (item.update_available) return '有新版本'
  if (item.stale_sessions > 0) return '旧版'
  return '正常'
}

function formatLocalClock(iso?: string | null): string {
  return formatClockTime(iso, { seconds: true, emptyFallback: '--:--:--' })
}

function formatGibValue(v: number): string {
  return `${v.toFixed(1)} GiB`
}

/** Extract a concise visual headline figure for each Watch KPI tile. */
function deriveWatchHeadline(
  mod: WatchModuleStatus,
  data: RuntimeWatchResponse,
): { value: string; unit: string; caption: string } {
  if (mod.id === 'session_lifecycle') {
    const trackedMatch = mod.summary.match(/跟踪\s*(\d+)/)
    if (trackedMatch) {
      const nudgeMatch = mod.summary.match(/提醒\s*(\d+)/)
      const archiveMatch = mod.summary.match(/归档\s*(\d+)/)
      const caption =
        nudgeMatch && archiveMatch
          ? `提醒 ${nudgeMatch[1]} · 归档 ${archiveMatch[1]}`
          : '运行正常'
      return {
        value: trackedMatch[1]!,
        unit: '活跃',
        caption,
      }
    }
    return { value: watchStatusLabel(mod.status), unit: '', caption: '待机中' }
  }

  if (mod.id === 'runtime_binary') {
    const installed = data.runtimes.filter((r) => r.installed).length
    const unlinked = data.runtimes.reduce((acc, r) => acc + r.unlinked_sessions, 0)
    const updates = data.runtimes.filter((r) => r.update_available).length
    if (unlinked > 0) {
      return { value: String(unlinked), unit: '失效', caption: '存在旧版进程' }
    }
    if (updates > 0) {
      return {
        value: String(updates),
        unit: '可升级',
        caption: `${installed}/${data.runtimes.length} 已就绪`,
      }
    }
    return { value: `${installed}/${data.runtimes.length}`, unit: '一致', caption: '版本对齐' }
  }

  if (mod.id === 'env_hygiene') {
    const issueCount = data.hygiene.issues.length
    const passed = Math.max(0, 5 - issueCount)
    return {
      value: `${passed}/5`,
      unit: issueCount === 0 ? '对齐' : '待修',
      caption: issueCount === 0 ? '全部正常' : `${issueCount} 项待修复`,
    }
  }

  if (mod.id === 'disk_resource') {
    return {
      value: data.disk.avail_gib.toFixed(1),
      unit: 'GiB',
      caption: `已用 ${data.disk.used_pct}%`,
    }
  }

  if (mod.id === 'quota_skills') {
    const clockMatch = mod.summary.match(/(\d{2}:\d{2})/)
    return {
      value: mod.status === 'ok' ? '平稳' : watchStatusLabel(mod.status),
      unit: '',
      caption: clockMatch ? `核查 ${clockMatch[1]}` : '监听中',
    }
  }

  return { value: watchStatusLabel(mod.status), unit: '', caption: '正常' }
}

function RuntimeBrandTile({ id }: Readonly<{ id: string }>) {
  if (id === 'claude') return <AgentIcon agent="claude" size="sm" showTooltip={false} />
  if (id === 'agy') return <AgentIcon agent="agy" size="sm" showTooltip={false} />
  if (id === 'cc-moss') {
    return (
      <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] border border-primary-border/50 bg-primary-soft/65">
        <CcMossIcon className="block size-4 shrink-0" />
      </span>
    )
  }
  return (
    <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] border border-border bg-surface-stage text-muted-foreground">
      <RiTerminalBoxLine className="size-4" aria-hidden="true" />
    </span>
  )
}

const WATCH_BOX_TONE_CLASS: Record<StatusPillTone, string> = {
  crimson: 'border-crimson-border bg-crimson-soft text-crimson-ink',
  amber: 'border-amber-border bg-amber-soft text-amber-ink',
  neutral: 'border-border bg-surface-stage text-muted-foreground',
  moss: 'border-moss-border/70 bg-moss-soft/75 text-moss-ink',
  primary: 'border-primary-border bg-primary-soft text-primary-ink',
  indigo: 'border-indigo-border bg-indigo-soft text-indigo-ink',
}

const WATCH_STATION_ICONS: Record<string, typeof RiPulseLine> = {
  session_lifecycle: RiPulseLine,
  runtime_binary: RiTerminalBoxLine,
  env_hygiene: RiShieldCheckLine,
  disk_resource: RiHardDrive2Line,
}

function WatchStationIcon({ id, status }: Readonly<{ id: string; status: string }>) {
  const tone = statusToTone(status)
  const boxTone = WATCH_BOX_TONE_CLASS[tone]
  const Icon = WATCH_STATION_ICONS[id] ?? RiSparkling2Line

  return (
    <span
      className={cn(
        'inline-flex size-6 shrink-0 items-center justify-center rounded-[7px] border',
        boxTone,
      )}
    >
      <Icon className="size-3.5" aria-hidden="true" />
    </span>
  )
}

interface HygienePillItem {
  id: string
  label: string
  statusText: string
  icon: typeof RiShieldCheckLine
  ok: boolean
  alert?: boolean
}

type WatchSnapshot = RuntimeWatchResponse & { disable_agy_autoupdater?: boolean }

let cachedWatchSnapshot: WatchSnapshot | null = null

export function WatchPage({ onAlertCountChange }: Readonly<WatchPageProps>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [data, setData] = useState<WatchSnapshot | null>(() => cachedWatchSnapshot)
  const [loading, setLoading] = useState(() => cachedWatchSnapshot === null)
  const [checking, setChecking] = useState(false)
  const [reconciling, setReconciling] = useState(false)
  const [dispatchingTarget, setDispatchingTarget] = useState<string | null>(null)
  const [hoveredHealthRing, setHoveredHealthRing] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)
  const abortRef = useRef<AbortController | null>(null)

  const checkCooldown = useActionCooldown('watch:check-updates', 30)
  const reconcileCooldown = useActionCooldown('watch:reconcile', 30)
  const upgradeAllCooldown = useActionCooldown('watch:upgrade:all', 60)
  const upgradeClaudeCooldown = useActionCooldown('watch:upgrade:claude', 60)
  const upgradeAgyCooldown = useActionCooldown('watch:upgrade:agy', 60)

  const loadWatch = useCallback(
    async (silent = false) => {
      abortRef.current?.abort()
      const controller = new AbortController()
      abortRef.current = controller
      if (!silent && cachedWatchSnapshot === null) setLoading(true)
      try {
        const res = await api.getRuntimeWatch(controller.signal)
        if (!controller.signal.aborted) {
          cachedWatchSnapshot = res
          setData(res)
          setError(null)
          onAlertCountChange?.(res.alert_count)
        }
      } catch (err) {
        if (!controller.signal.aborted) {
          setError(err instanceof Error ? err.message : '加载巡检状态失败')
        }
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    },
    [onAlertCountChange],
  )

  useEffect(() => {
    void loadWatch(cachedWatchSnapshot !== null)
    return () => abortRef.current?.abort()
  }, [loadWatch])

  useDashboardRefresh(() => loadWatch(true), { mode: 'auto', label: '刷新运行巡检' })

  const watchSearchItems = useMemo<PageSearchItem[]>(() => {
    const items: PageSearchItem[] = []
    for (const mod of data?.watches ?? []) {
      items.push({
        id: `watch:${mod.id}`,
        title: watchShortLabel(mod),
        subtitle: mod.summary,
        group: 'watch',
        badge: watchStatusLabel(mod.status),
        keywords: [mod.id, mod.label, mod.summary].filter(Boolean),
        icon: <RiRadarLine className="size-4" aria-hidden="true" />,
        onSelect: () => {
          document
            .querySelector(`[data-slot="watch-station-${mod.id}"]`)
            ?.scrollIntoView({ behavior: 'smooth', block: 'center' })
        },
      })
    }
    return items
  }, [data?.watches])

  usePageSearch({
    placeholder: '搜索巡检项…',
    items: watchSearchItems,
    groupLabels: { watch: '巡检' },
  })

  const handleCheckUpdates = useCallback(async () => {
    if (checking || checkCooldown.active) return
    if (!guardAction('检查上游版本')) return
    setChecking(true)
    const pending = notify.loading('我去核查上游版本…', { id: 'moss-watch-check' })
    try {
      const res = await api.checkRuntimeWatch()
      cachedWatchSnapshot = res
      setData(res)
      onAlertCountChange?.(res.alert_count)
      const foundUpgradeable = res.runtimes.some(
        (r) => r.update_available || r.unlinked_sessions > 0,
      )
      if (!foundUpgradeable) {
        checkCooldown.trigger()
      }
      pending.settle.success('上游版本查完了', {
        description: res.message,
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('检查更新失败', {
        description: err instanceof Error ? err.message : undefined,
      })
    } finally {
      setChecking(false)
    }
  }, [checking, checkCooldown, guardAction, onAlertCountChange])

  const handleReconcile = useCallback(async () => {
    if (reconciling || reconcileCooldown.active) return
    if (!guardAction('修复环境配置')) return
    setReconciling(true)
    const pending = notify.loading('我去校准本机环境…', { id: 'moss-watch-reconcile' })
    try {
      const res = await api.reconcileRuntimeEnv()
      reconcileCooldown.trigger()
      pending.settle.success('本机环境校准好了', { description: res.message })
      await loadWatch(true)
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('没能校准本机环境', {
        description: err instanceof Error ? err.message : undefined,
      })
      throw err
    } finally {
      setReconciling(false)
    }
  }, [reconciling, reconcileCooldown, guardAction, loadWatch])

  const handleDispatchUpgrade = useCallback(
    async (target: 'all' | 'claude' | 'agy' = 'all') => {
      if (dispatchingTarget !== null) return
      if (!guardAction('升级运行时')) return
      setDispatchingTarget(target)
      const pending = notify.loading('我去准备升级运行时…', {
        id: `moss-watch-upgrade-${target}`,
      })
      try {
        await api.dispatchRuntimeUpgrade(target)
        if (target === 'all') {
          upgradeAllCooldown.trigger()
          upgradeClaudeCooldown.trigger()
          upgradeAgyCooldown.trigger()
        } else if (target === 'claude') {
          upgradeClaudeCooldown.trigger()
        } else {
          upgradeAgyCooldown.trigger()
        }
        const targetLabel =
          target === 'claude' ? 'Claude Code' : target === 'agy' ? 'Antigravity' : '运行时'
        pending.settle.success(
          target === 'all' ? '我开始平滑升级运行时了' : `我开始升级 ${targetLabel} 了`,
          {
            description: '验完签名后平滑切换，结果发你 Slack。',
          },
        )
      } catch (err) {
        if (isNetworkFrozenError(err)) {
          pending.dismiss()
          return
        }
        pending.settle.error('暂时没能开始升级', {
          description: err instanceof Error ? err.message : undefined,
        })
        throw err
      } finally {
        setDispatchingTarget(null)
      }
    },
    [
      dispatchingTarget,
      guardAction,
      upgradeAllCooldown,
      upgradeClaudeCooldown,
      upgradeAgyCooldown,
    ],
  )

  const hygieneIssueCount = data?.hygiene.issues.length ?? 0
  const hygieneNeedsAction = hygieneIssueCount > 0
  const upgradeableRuntimes = useMemo(
    () => (data?.runtimes ?? []).filter((r) => r.update_available || r.unlinked_sessions > 0),
    [data?.runtimes],
  )
  const anyUpgradeable = upgradeableRuntimes.length > 0

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        {hygieneNeedsAction && (
          <PopConfirm
            side="bottom"
            align="end"
            title={`修复这 ${hygieneIssueCount} 项环境？`}
            description="我校准本机插件和快捷方式，不影响会话。"
            confirmLabel="开始修复"
            confirmingLabel="修复中…"
            onConfirm={handleReconcile}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="watch-reconcile-btn"
                    aria-label="修复环境配置"
                    disabled={reconciling || reconcileCooldown.active || isFrozen}
                    className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-amber-border bg-amber-soft px-2.5 text-xs font-semibold text-amber-ink transition-colors hover:bg-amber hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[104px]"
                  >
                    {reconciling ? (
                      <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                    ) : (
                      <RiToolsLine className="size-3.5 shrink-0" aria-hidden="true" />
                    )}
                    <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                      {reconciling
                        ? '修复中…'
                        : reconcileCooldown.active
                          ? `已修复 · ${reconcileCooldown.remainingSec}s`
                          : `修复 ${hygieneIssueCount} 项`}
                    </span>
                  </button>
                </span>
              </MossTooltip>
            }
          />
        )}

        {anyUpgradeable ? (
          <PopConfirm
            side="bottom"
            align="end"
            title="平滑升级运行时？"
            description="我验完签名后在空闲会话切换，不打断干活。"
            confirmLabel="开始升级"
            confirmingLabel="开始中…"
            onConfirm={() => handleDispatchUpgrade('all')}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="watch-primary-action-btn"
                    aria-label="升级运行时"
                    disabled={dispatchingTarget !== null || upgradeAllCooldown.active || isFrozen}
                    className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-primary bg-primary px-2.5 text-xs font-semibold text-primary-foreground shadow-2xs transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px]"
                  >
                    {dispatchingTarget === 'all' ? (
                      <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                    ) : (
                      <RiArrowUpCircleLine className="size-3.5 shrink-0" aria-hidden="true" />
                    )}
                    <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                      {dispatchingTarget === 'all'
                        ? '开始中…'
                        : upgradeAllCooldown.active
                          ? `升级中 · ${upgradeAllCooldown.remainingSec}s`
                          : '升级运行时'}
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
                data-slot="watch-primary-action-btn"
                aria-label="检查更新"
                disabled={checking || checkCooldown.active || upgradeAllCooldown.active || isFrozen}
                onClick={() => void handleCheckUpdates()}
                className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-2.5 text-xs font-semibold text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px]"
              >
                <RiRefreshLine
                  className={cn(
                    'size-3.5 shrink-0 text-muted-foreground',
                    checking && 'animate-spin',
                  )}
                  aria-hidden="true"
                />
                <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                  {checking
                    ? '检查中…'
                    : upgradeAllCooldown.active
                      ? `升级中 · ${upgradeAllCooldown.remainingSec}s`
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
      checking,
      reconciling,
      dispatchingTarget,
      checkCooldown.active,
      checkCooldown.remainingSec,
      reconcileCooldown.active,
      reconcileCooldown.remainingSec,
      upgradeAllCooldown.active,
      upgradeAllCooldown.remainingSec,
      hygieneNeedsAction,
      hygieneIssueCount,
      anyUpgradeable,
      handleCheckUpdates,
      handleReconcile,
      handleDispatchUpgrade,
    ],
  )

  usePageChrome(
    useMemo(
      () => ({
        layoutMode: 'scroll',
        contentMaxWidth: 'full',
        contentPadding: 'comfortable',
        right: headerRight,
      }),
      [headerRight],
    ),
  )

  const diskMetrics = useMemo(() => {
    if (!data) {
      return {
        usedGib: 0,
        availGib: 0,
        totalGib: 0,
        availPct: 0,
        usedColor: CHART_PALETTE_SEQUENCE[0],
        availColor: CHART_PALETTE_SEQUENCE[1],
        slices: [] as ShareSlice[],
      }
    }
    const total = Math.max(data.disk.total_gib, data.disk.avail_gib, 1)
    const avail = Math.max(0, data.disk.avail_gib)
    const used = Math.max(0, total - avail)
    const availPct = Math.max(0, Math.min(100, Math.round(100 - data.disk.used_pct)))
    const usedColor =
      data.disk.level === 'alert' || data.disk.level === 'urgent'
        ? 'var(--crimson)'
        : data.disk.level === 'warn'
          ? 'var(--amber)'
          : CHART_PALETTE_SEQUENCE[0]
    const availColor = CHART_PALETTE_SEQUENCE[1]
    return {
      usedGib: used,
      availGib: avail,
      totalGib: data.disk.total_gib,
      availPct,
      usedColor,
      availColor,
      slices: [
        { key: 'used', label: '已用', value: Number(used.toFixed(1)), color: usedColor },
        { key: 'avail', label: '可用', value: Number(avail.toFixed(1)), color: availColor },
      ] as ShareSlice[],
    }
  }, [data])

  const healthModel = useMemo(() => {
    if (!data) {
      return {
        healthyWatches: 0,
        totalWatches: 5,
        alignedHygiene: 0,
        totalHygiene: 5,
        overallHealthPct: 0,
        rings: [] as ActivityRingItem[],
        hygienePills: [] as HygienePillItem[],
      }
    }
    const totalWatches = Math.max(1, data.watches.length)
    const healthyWatches = data.watches.filter((w) => w.status === 'ok').length
    const watchPct = Math.round((healthyWatches / totalWatches) * 100)

    const totalHygiene = 5
    const alignedHygiene = Math.max(0, totalHygiene - data.hygiene.issues.length)
    const hygienePct = Math.round((alignedHygiene / totalHygiene) * 100)

    const diskAvailPct = diskMetrics.availPct
    const diskHealthScore =
      data.disk.level === 'ok'
        ? 100
        : data.disk.level === 'warn'
          ? Math.max(40, Math.min(75, diskAvailPct * 2))
          : Math.min(35, diskAvailPct)
    const overallHealthPct = Math.round((watchPct + hygienePct + diskHealthScore) / 3)

    const rings: ActivityRingItem[] = [
      {
        id: 'watches',
        label: '巡检',
        percent: watchPct,
        valueText: `${healthyWatches}/${totalWatches}`,
        color: healthyWatches === totalWatches ? CHART_PALETTE_SEQUENCE[1] : 'var(--amber)',
      },
      {
        id: 'hygiene',
        label: '环境',
        percent: hygienePct,
        valueText: `${alignedHygiene}/${totalHygiene}`,
        color: alignedHygiene === totalHygiene ? CHART_PALETTE_SEQUENCE[0] : 'var(--amber)',
      },
      {
        id: 'disk',
        label: '磁盘余量',
        percent: diskAvailPct,
        valueText: `${data.disk.avail_gib.toFixed(1)}G`,
        color:
          data.disk.level === 'alert' || data.disk.level === 'urgent'
            ? 'var(--crimson)'
            : data.disk.level === 'warn'
              ? 'var(--amber)'
              : CHART_PALETTE_SEQUENCE[6],
      },
    ]

    const hygienePills: HygienePillItem[] = [
      {
        id: 'claude-hooks',
        label: 'Claude 插件',
        statusText: hookLabel(data.hygiene.claude_hooks),
        icon: RiSparkling2Line,
        ok: data.hygiene.claude_hooks === 'current' || data.hygiene.claude_hooks === 'ok',
        alert: data.hygiene.claude_hooks === 'broken',
      },
      {
        id: 'agy-hooks',
        label: 'AGY 插件',
        statusText: hookLabel(data.hygiene.agy_hooks),
        icon: RiSparkling2Line,
        ok:
          data.hygiene.agy_hooks === 'current' ||
          data.hygiene.agy_hooks === 'ok' ||
          data.hygiene.agy_hooks === 'not_installed',
        alert: data.hygiene.agy_hooks === 'broken',
      },
      {
        id: 'toolkit',
        label: '工具套件',
        statusText: data.hygiene.toolkit_healthy ? '正常' : data.hygiene.toolkit_detail,
        icon: RiToolsLine,
        ok: data.hygiene.toolkit_healthy,
      },
      {
        id: 'alias',
        label: '命令快捷方式',
        statusText: data.hygiene.t_alias_ok ? '正常' : data.hygiene.t_alias_detail,
        icon: RiTerminalBoxLine,
        ok: data.hygiene.t_alias_ok,
      },
      {
        id: 'tcc',
        label: '文档权限',
        statusText: data.hygiene.tcc_documents_ok ? '允许' : data.hygiene.tcc_detail,
        icon: RiShieldCheckLine,
        ok: data.hygiene.tcc_documents_ok,
        alert: !data.hygiene.tcc_documents_ok,
      },
    ]

    return {
      healthyWatches,
      totalWatches,
      alignedHygiene,
      totalHygiene,
      overallHealthPct,
      rings,
      hygienePills,
    }
  }, [data, diskMetrics.availPct])

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
          {Array.from({ length: 5 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[112px] rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-[316px] rounded-[var(--r-card)] xl:col-span-4" />
          <div className="larry-shimmer h-[316px] rounded-[var(--r-card)] xl:col-span-4" />
          <div className="larry-shimmer h-[316px] rounded-[var(--r-card)] xl:col-span-4" />
        </div>
      </div>
    )
  }

  if (error && !data) {
    return (
      <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-6 text-sm text-crimson-ink">
        <div className="font-semibold">无法加载运行巡检快照</div>
        <p className="mt-1 text-xs opacity-90">{error}</p>
        <button
          type="button"
          onClick={() => void loadWatch()}
          className="mt-4 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-card px-3 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重试</span>
        </button>
      </div>
    )
  }

  if (!data) return null

  const installedRuntimes = data.runtimes.filter((r) => r.installed).length
  const diskTone = statusToTone(data.disk.level)

  return (
    <div className="space-y-4 pb-6">
      {/* Row 1: 5 Calm Visual KPI Tiles */}
      <section aria-label="巡检指标" className="space-y-2">
        <div className="flex items-center justify-between gap-2 px-0.5">
          <div className="flex items-center gap-2">
            <RiRadarLine className="size-4 text-moss" aria-hidden="true" />
            <h2 className="m-0 text-[13.5px] font-semibold text-foreground">巡检</h2>
            <StatusPill tone={data.alert_count > 0 ? 'amber' : 'moss'} size="xs" dot>
              {healthModel.healthyWatches}/{healthModel.totalWatches} 正常
            </StatusPill>
          </div>
          <span className="font-mono text-[11.5px] text-muted-foreground tabular-nums">
            {formatLocalClock(data.updated_at)}
          </span>
        </div>

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
          {data.watches.map((mod) => {
            const tone = statusToTone(mod.status)
            const headline = deriveWatchHeadline(mod, data)
            return (
              <div
                key={mod.id}
                data-slot={`watch-station-${mod.id}`}
                className={cn(
                  'flex min-h-[112px] flex-col justify-between rounded-[var(--r-card)] border bg-card p-3.5 shadow-[var(--shadow-card)]',
                  tone === 'crimson'
                    ? 'border-crimson-border/80'
                    : tone === 'amber'
                      ? 'border-amber-border/80'
                      : 'border-border',
                )}
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-2">
                    <WatchStationIcon id={mod.id} status={mod.status} />
                    <span className="truncate text-[12px] font-semibold text-foreground">
                      {watchShortLabel(mod)}
                    </span>
                  </div>
                  <StatusPill tone={tone} size="xs" dot pulse={tone === 'crimson'}>
                    {watchStatusLabel(mod.status)}
                  </StatusPill>
                </div>

                <div className="mt-3 flex items-baseline gap-1">
                  <span className="font-mono text-[22px] font-bold leading-none tracking-tight text-foreground tabular-nums">
                    {headline.value}
                  </span>
                  {headline.unit && (
                    <span className="text-[11.5px] font-medium text-muted-foreground">
                      {headline.unit}
                    </span>
                  )}
                </div>

                <div className="mt-1.5 truncate text-[11px] text-muted-foreground">
                  {headline.caption}
                </div>
              </div>
            )
          })}
        </div>
      </section>

      {/* Row 2: 3-Column Visual Board — System Health + Disk Space + Runtimes */}
      <section className="grid grid-cols-1 items-stretch gap-4 xl:grid-cols-12">
        {/* Column 1: System Health 180-deg Semicircle Gauge + Compact 5-Pill Hygiene Bar */}
        <div className="flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] xl:col-span-4">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
              <h2 className="m-0 text-[14px] font-semibold text-foreground">系统健康</h2>
            </div>
            <StatusPill tone={hygieneNeedsAction ? 'amber' : 'moss'} size="xs" dot>
              {hygieneNeedsAction ? `${hygieneIssueCount} 项待修` : `${healthModel.alignedHygiene}/5 环境`}
            </StatusPill>
          </div>

          <div className="flex flex-col items-center justify-center py-1">
            <ActivityRings
              items={healthModel.rings}
              variant="half"
              palette="cool"
              size={212}
              interactive
              hoveredIndex={hoveredHealthRing}
              onHoverIndexChange={setHoveredHealthRing}
              centerReadout={{
                value: `${healthModel.overallHealthPct}%`,
                label: '健康度',
              }}
              ariaLabel={`系统健康度 ${healthModel.overallHealthPct}%`}
            />

            <div className="mt-3 flex flex-wrap items-center justify-center gap-x-3.5 gap-y-1">
              {healthModel.rings.map((ring, idx) => {
                const isActive = hoveredHealthRing === idx
                const isDimmed = hoveredHealthRing !== null && !isActive
                return (
                  <button
                    key={ring.id ?? ring.label}
                    type="button"
                    onMouseEnter={() => setHoveredHealthRing(idx)}
                    onMouseLeave={() => setHoveredHealthRing(null)}
                    onFocus={() => setHoveredHealthRing(idx)}
                    onBlur={() => setHoveredHealthRing(null)}
                    className={cn(
                      'inline-flex cursor-pointer items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[11px] transition-opacity duration-150',
                      isActive ? 'bg-surface-stage text-foreground' : 'text-muted-foreground',
                      isDimmed && 'opacity-40',
                    )}
                  >
                    <span
                      className="size-2 shrink-0 rounded-full"
                      style={{ backgroundColor: ring.color }}
                      aria-hidden="true"
                    />
                    <span>{ring.label}</span>
                    <span className="font-mono font-semibold text-foreground tabular-nums">
                      {ring.valueText}
                    </span>
                  </button>
                )
              })}
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5 border-t border-border/75 pt-3">
            {healthModel.hygienePills.map((pill) => {
              const Icon = pill.icon
              return (
                <MossTooltip key={pill.id} content={`${pill.label} · ${pill.statusText}`}>
                  <span
                    className={cn(
                      'inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium',
                      pill.alert
                        ? 'border-crimson-border/80 bg-crimson-soft/55 text-crimson-ink'
                        : pill.ok
                          ? 'border-border/80 bg-surface-stage/75 text-foreground'
                          : 'border-amber-border/80 bg-amber-soft/60 text-amber-ink',
                    )}
                  >
                    <Icon className="size-3 shrink-0 opacity-70" aria-hidden="true" />
                    <span>{pill.label}</span>
                    <span
                      className={cn(
                        'size-1.5 shrink-0 rounded-full',
                        pill.alert ? 'bg-crimson' : pill.ok ? 'bg-moss' : 'bg-amber',
                      )}
                      aria-hidden="true"
                    />
                  </span>
                </MossTooltip>
              )
            })}
          </div>
        </div>

        {/* Column 2: Disk Capacity DonutChart + 2-Row Tabular Stats */}
        <div className="flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] xl:col-span-4">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <RiHardDrive2Line className="size-4 text-indigo" aria-hidden="true" />
              <h2 className="m-0 text-[14px] font-semibold text-foreground">磁盘空间</h2>
            </div>
            <StatusPill tone={diskTone} size="xs" mono>
              已用 {data.disk.used_pct}%
            </StatusPill>
          </div>

          <div className="flex flex-1 items-center justify-center">
            <DonutChart
              data={diskMetrics.slices}
              centerLabel="可用"
              centerValue={`${data.disk.avail_gib.toFixed(1)}G`}
              centerSub={`${diskMetrics.availPct}%`}
              formatValue={formatGibValue}
              height={176}
              className="w-full border-0 bg-transparent p-0 shadow-none hover:border-transparent [&>div]:grid-cols-1 [&>div>ul]:hidden"
            />
          </div>

          <div className="space-y-2 border-t border-border/75 pt-3">
            <div className="grid grid-cols-2 gap-2">
              <div className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage/75 px-2.5 py-1.5 text-[11.5px]">
                <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                  <span
                    className="size-2 shrink-0 rounded-full"
                    style={{ backgroundColor: diskMetrics.usedColor }}
                    aria-hidden="true"
                  />
                  <span>已用</span>
                </span>
                <span className="font-mono font-semibold text-foreground tabular-nums">
                  {diskMetrics.usedGib.toFixed(1)} GiB
                </span>
              </div>
              <div className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage/75 px-2.5 py-1.5 text-[11.5px]">
                <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                  <span
                    className="size-2 shrink-0 rounded-full"
                    style={{ backgroundColor: diskMetrics.availColor }}
                    aria-hidden="true"
                  />
                  <span>可用</span>
                </span>
                <span className="font-mono font-semibold text-foreground tabular-nums">
                  {diskMetrics.availGib.toFixed(1)} GiB
                </span>
              </div>
            </div>

            <div className="flex items-center justify-between px-1 text-[11.5px] text-muted-foreground">
              <span>总计</span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {diskMetrics.totalGib.toFixed(1)} GiB
              </span>
            </div>
          </div>
        </div>

        {/* Column 3: Runtimes 2x2 Visual Status Tiles */}
        <div className="flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] xl:col-span-4">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <RiTerminalBoxLine className="size-4 text-primary" aria-hidden="true" />
              <h2 className="m-0 text-[14px] font-semibold text-foreground">运行时</h2>
            </div>
            <StatusPill tone={anyUpgradeable ? 'amber' : 'neutral'} size="xs" mono>
              {installedRuntimes}/{data.runtimes.length}
            </StatusPill>
          </div>

          <div className="grid flex-1 grid-cols-2 content-start gap-2.5">
            {data.runtimes.map((item: RuntimeItem) => {
              const tone = statusToTone(item.status)
              const shortName = runtimeShortLabel(item)
              const canUpgrade =
                (item.id === 'claude' || item.id === 'agy') &&
                (item.update_available || item.unlinked_sessions > 0)
              const itemCooldown =
                item.id === 'claude'
                  ? upgradeClaudeCooldown
                  : item.id === 'agy'
                    ? upgradeAgyCooldown
                    : null
              const isDispatching = dispatchingTarget === item.id || dispatchingTarget === 'all'

              return (
                <div
                  key={item.id}
                  data-slot={`watch-runtime-tile-${item.id}`}
                  className={cn(
                    'flex min-h-[116px] flex-col justify-between rounded-[var(--r-control)] border p-3',
                    tone === 'crimson'
                      ? 'border-crimson-border/80 bg-crimson-soft/35'
                      : tone === 'amber'
                        ? 'border-amber-border/80 bg-amber-soft/35'
                        : 'border-border/80 bg-surface-stage/55',
                  )}
                >
                  <div className="flex items-center justify-between gap-1.5">
                    <RuntimeBrandTile id={item.id} />
                    <StatusPill tone={tone} size="xs" dot pulse={tone === 'crimson'}>
                      {runtimeShortStatus(item)}
                    </StatusPill>
                  </div>

                  <div className="mt-2.5 min-w-0">
                    <div className="truncate text-[12.5px] font-semibold text-foreground">
                      {shortName}
                    </div>
                    <div className="mt-0.5 flex flex-wrap items-baseline gap-1 font-mono text-[11px] tabular-nums">
                      <span className="truncate text-muted-foreground">
                        {item.version ?? '未安装'}
                      </span>
                      {item.update_available && item.latest_version && (
                        <span className="font-semibold text-amber-ink">
                          → {item.latest_version}
                        </span>
                      )}
                    </div>
                  </div>

                  {canUpgrade && itemCooldown && (
                    <div className="mt-2">
                      <PopConfirm
                        side="bottom"
                        align="end"
                        title={`升级 ${shortName}？`}
                        description="我验完签名后平滑切换，不打断干活。"
                        confirmLabel="开始升级"
                        confirmingLabel="开始中…"
                        onConfirm={() => handleDispatchUpgrade(item.id as 'claude' | 'agy')}
                        trigger={
                          <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                            <span className="inline-flex w-full">
                              <button
                                type="button"
                                data-slot={`watch-upgrade-${item.id}-btn`}
                                aria-label={`升级 ${shortName}`}
                                disabled={isDispatching || itemCooldown.active || isFrozen}
                                className="inline-flex h-7 w-full cursor-pointer items-center justify-center gap-1 rounded-[var(--r-control-sm)] border border-primary-border bg-primary-soft px-2 text-[11px] font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
                              >
                                {isDispatching ? (
                                  <RiLoader4Line
                                    className="size-3 shrink-0 animate-spin"
                                    aria-hidden="true"
                                  />
                                ) : (
                                  <RiArrowUpCircleLine
                                    className="size-3 shrink-0"
                                    aria-hidden="true"
                                  />
                                )}
                                <span className="whitespace-nowrap font-mono tabular-nums">
                                  {isDispatching
                                    ? '开始中…'
                                    : itemCooldown.active
                                      ? `${itemCooldown.remainingSec}s`
                                      : '升级'}
                                </span>
                              </button>
                            </span>
                          </MossTooltip>
                        }
                      />
                    </div>
                  )}
                </div>
              )
            })}
          </div>
        </div>
      </section>
    </div>
  )
}
