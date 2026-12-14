import {
  RiArrowRightSLine,
  RiArrowUpCircleLine,
  RiCheckLine,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiErrorWarningFill,
  RiFileCopyLine,
  RiHardDrive2Line,
  RiPulseLine,
  RiRadarLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
  RiTimeLine,
  RiToolsLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { CcMossIcon } from '../../components/CcMossIcon'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  DetailSheet,
  MossTooltip,
  StatusPill,
  useDashboardRefresh,
  type StatusPillTone,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { notify } from '../../lib/notify'
import type { RuntimeItem, RuntimeWatchResponse, WatchModuleStatus } from '../../lib/types'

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
      return '已对齐'
    case 'outdated':
      return '已过期'
    case 'incomplete':
      return '不完整'
    case 'broken':
      return '路径损坏'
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

function policyShortLabel(mode: string): string {
  if (mode === 'window') return '维护窗半自动'
  if (mode === 'off') return '仅手动'
  return '主动通知'
}

function policyDetailLabel(mode: string, windowStr?: string | null): string {
  if (mode === 'window') {
    return `维护窗 ${windowStr ?? '03:00-05:00'} · 0 忙碌 & 0 内存 cron`
  }
  if (mode === 'off') return '仅按需手动触发升级'
  return `维护窗 ${windowStr ?? '03:00-05:00'} · Slack 确认后执行`
}

function formatLocalClock(iso?: string | null): string {
  if (!iso) return '未记录'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return iso.replace('T', ' ').slice(11, 19)
  return d.toLocaleTimeString(undefined, {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
}

function formatRelativeTime(iso?: string | null): string {
  if (!iso) return '尚未核查'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return '刚刚'
  const diffSec = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000))
  if (diffSec < 60) return '刚刚'
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)} 分钟前`
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)} 小时前`
  return `${Math.floor(diffSec / 86400)} 天前`
}

function shortenPath(raw?: string | null): string {
  if (!raw) return ''
  return raw.replace(/^\/Users\/[^/]+/, '~')
}

function RuntimeBrandTile({ id }: Readonly<{ id: string }>) {
  if (id === 'claude') return <AgentIcon agent="claude" size="sm" showTooltip={false} />
  if (id === 'agy') return <AgentIcon agent="agy" size="sm" showTooltip={false} />
  if (id === 'cc-moss') {
    return (
      <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-[7px] border border-primary-border/50 bg-primary-soft/65">
        <CcMossIcon className="block size-4 shrink-0" />
      </span>
    )
  }
  return (
    <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-[7px] border border-border bg-surface-stage text-muted-foreground">
      <RiTerminalBoxLine className="size-3.5" aria-hidden="true" />
    </span>
  )
}

function WatchStationIcon({ id, status }: Readonly<{ id: string; status: string }>) {
  const tone = statusToTone(status)
  const boxTone =
    tone === 'crimson'
      ? 'border-crimson-border bg-crimson-soft text-crimson-ink'
      : tone === 'amber'
        ? 'border-amber-border bg-amber-soft text-amber-ink'
        : tone === 'neutral'
          ? 'border-border bg-surface-stage text-muted-foreground'
          : 'border-moss-border/70 bg-moss-soft/75 text-moss-ink'

  const Icon =
    id === 'session_lifecycle'
      ? RiPulseLine
      : id === 'runtime_binary'
        ? RiTerminalBoxLine
        : id === 'env_hygiene'
          ? RiShieldCheckLine
          : id === 'disk_resource'
            ? RiHardDrive2Line
            : RiSparkling2Line

  return (
    <span
      className={[
        'inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border',
        boxTone,
      ].join(' ')}
    >
      <Icon className="size-4" aria-hidden="true" />
    </span>
  )
}

function HygieneCheckRow({
  label,
  value,
  ok,
  alert = false,
}: Readonly<{
  label: string
  value: string
  ok: boolean
  alert?: boolean
}>) {
  return (
    <div className="flex items-center justify-between gap-2.5 rounded-[var(--r-control)] border border-border/75 bg-surface-stage/70 px-3 py-2">
      <div className="flex shrink-0 items-center gap-2">
        {alert ? (
          <RiCloseCircleFill className="size-4 shrink-0 text-crimson" aria-hidden="true" />
        ) : ok ? (
          <RiCheckboxCircleFill className="size-4 shrink-0 text-moss" aria-hidden="true" />
        ) : (
          <RiErrorWarningFill className="size-4 shrink-0 text-amber" aria-hidden="true" />
        )}
        <span className="whitespace-nowrap text-[12.5px] font-medium text-foreground">{label}</span>
      </div>
      <span
        title={value}
        className={[
          'min-w-0 truncate text-right text-[11.5px] font-medium',
          alert ? 'text-crimson-ink' : ok ? 'text-muted-foreground' : 'text-amber-ink',
        ].join(' ')}
      >
        {value}
      </span>
    </div>
  )
}

export function WatchPage({ botName, onAlertCountChange }: Readonly<WatchPageProps>) {
  const [data, setData] = useState<RuntimeWatchResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [checking, setChecking] = useState(false)
  const [reconciling, setReconciling] = useState(false)
  const [dispatchingTarget, setDispatchingTarget] = useState<string | null>(null)
  const [selectedWatch, setSelectedWatch] = useState<WatchModuleStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  const abortRef = useRef<AbortController | null>(null)

  const loadWatch = useCallback(
    async (silent = false) => {
      abortRef.current?.abort()
      const controller = new AbortController()
      abortRef.current = controller
      if (!silent) setLoading(true)
      try {
        const res = await api.getRuntimeWatch(controller.signal)
        if (!controller.signal.aborted) {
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
    void loadWatch()
    return () => abortRef.current?.abort()
  }, [loadWatch])

  useDashboardRefresh(() => loadWatch(true), { mode: 'auto', label: '刷新运行巡检' })

  const watchSearchItems = useMemo<PageSearchItem[]>(() => {
    const items: PageSearchItem[] = []
    for (const mod of data?.watches ?? []) {
      items.push({
        id: `watch:${mod.id}`,
        title: mod.label,
        subtitle: mod.summary,
        group: 'watch',
        badge: watchStatusLabel(mod.status),
        metaText: mod.cadence,
        keywords: [mod.id, mod.label, mod.summary, mod.detail ?? ''].filter(Boolean),
        icon: <RiRadarLine className="size-4" aria-hidden="true" />,
        onSelect: () => setSelectedWatch(mod),
      })
    }
    return items
  }, [data?.watches])

  usePageSearch({
    placeholder: '搜索巡检项或跳转…',
    items: watchSearchItems,
    groupLabels: { watch: '5-Watch 巡检模块' },
  })

  const handleCheckUpdates = useCallback(async () => {
    setChecking(true)
    const pending = notify.loading('正在核查上游版本与巡检状态…')
    try {
      const res = await api.checkRuntimeWatch()
      setData(res)
      onAlertCountChange?.(res.alert_count)
      pending.settle.success('已完成上游版本复检', {
        description: res.message,
      })
    } catch (err) {
      pending.settle.error('检查更新失败', {
        description: err instanceof Error ? err.message : undefined,
      })
    } finally {
      setChecking(false)
    }
  }, [onAlertCountChange])

  const handleReconcile = useCallback(async () => {
    setReconciling(true)
    const pending = notify.loading('正在执行环境对账…')
    try {
      const res = await api.reconcileRuntimeEnv()
      pending.settle.success('环境对账完成', { description: res.message })
      await loadWatch(true)
    } catch (err) {
      pending.settle.error('环境对账失败', {
        description: err instanceof Error ? err.message : undefined,
      })
    } finally {
      setReconciling(false)
    }
  }, [loadWatch])

  const handleDispatchUpgrade = useCallback(
    async (target: 'all' | 'claude' | 'agy' = 'all') => {
      setDispatchingTarget(target)
      const pending = notify.loading(`正在向 ${botName} 派发升级指令…`)
      try {
        const res = await api.dispatchRuntimeUpgrade(target)
        pending.settle.success(`已派发 ${res.command}`, {
          description: res.message || `已交给 ${botName} 执行安全升级与空闲会话重启`,
        })
      } catch (err) {
        pending.settle.error('派发升级指令失败', {
          description: err instanceof Error ? err.message : undefined,
        })
      } finally {
        setDispatchingTarget(null)
      }
    },
    [botName],
  )

  const handleCopyPath = useCallback((path: string, label: string) => {
    void navigator.clipboard?.writeText(path)
    notify.copied(`${label} 路径`, shortenPath(path))
  }, [])

  const hygieneNeedsAction = (data?.hygiene.issues.length ?? 0) > 0
  const anyUpgradeable = (data?.runtimes.some((r) => r.update_available || r.unlinked_sessions > 0) ?? false)

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        <MossTooltip content="实时核查上游 Claude / AGY 版本与本机巡检快照">
          <button
            type="button"
            aria-label="检查更新"
            disabled={checking}
            onClick={() => void handleCheckUpdates()}
            className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-2 text-xs font-medium text-foreground transition-colors hover:border-border-control hover:bg-surface-stage disabled:cursor-not-allowed disabled:opacity-50 sm:px-2.5"
          >
            <RiRefreshLine
              className={['size-3.5 text-muted-foreground', checking && 'animate-spin']
                .filter(Boolean)
                .join(' ')}
              aria-hidden="true"
            />
            <span className="hidden sm:inline">检查更新</span>
          </button>
        </MossTooltip>

        <MossTooltip content="幂等修复 Claude/AGY Hooks、t 别名软链与单源 cc-moss-toolkit">
          <button
            type="button"
            aria-label="一键对账"
            disabled={reconciling}
            onClick={() => void handleReconcile()}
            className={[
              'inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border px-2 text-xs font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 sm:px-2.5',
              hygieneNeedsAction
                ? 'border-amber-border bg-amber-soft text-amber-ink hover:bg-amber hover:text-primary-foreground'
                : 'border-border bg-card text-foreground hover:border-border-control hover:bg-surface-stage',
            ].join(' ')}
          >
            <RiToolsLine className="size-3.5" aria-hidden="true" />
            <span className="hidden sm:inline">一键对账</span>
          </button>
        </MossTooltip>

        <MossTooltip content={`向 ${botName} 派发 %runtime-upgrade，验签并平滑升级空闲会话`}>
          <button
            type="button"
            aria-label="派发升级"
            disabled={dispatchingTarget !== null}
            onClick={() => void handleDispatchUpgrade('all')}
            className={[
              'inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border px-2 text-xs font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-50 sm:px-2.5',
              anyUpgradeable
                ? 'border-primary bg-primary text-primary-foreground shadow-2xs hover:opacity-92'
                : 'border-primary-border bg-primary-soft text-primary-ink hover:bg-primary hover:text-primary-foreground',
            ].join(' ')}
          >
            <RiArrowUpCircleLine className="size-3.5" aria-hidden="true" />
            <span className="hidden sm:inline">派发升级</span>
          </button>
        </MossTooltip>
      </div>
    ),
    [
      checking,
      reconciling,
      dispatchingTarget,
      hygieneNeedsAction,
      anyUpgradeable,
      botName,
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

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-24 rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-80 rounded-[var(--r-card)] xl:col-span-7" />
          <div className="larry-shimmer h-80 rounded-[var(--r-card)] xl:col-span-5" />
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
          className="mt-4 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-card px-3 py-1.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重试</span>
        </button>
      </div>
    )
  }

  if (!data) return null

  const healthyWatches = data.watches.filter((w) => w.status === 'ok').length
  const installedRuntimes = data.runtimes.filter((r) => r.installed).length
  const updateCount = data.runtimes.filter((r) => r.update_available).length
  const unlinkedCount = data.runtimes.reduce((acc, r) => acc + r.unlinked_sessions, 0)
  const staleCount = data.runtimes.reduce((acc, r) => acc + r.stale_sessions, 0)
  const diskTone = statusToTone(data.disk.level)
  const diskBarColor =
    diskTone === 'crimson' ? 'bg-crimson' : diskTone === 'amber' ? 'bg-amber' : 'bg-moss'

  return (
    <div className="space-y-4 pb-6">
      {/* Row 1: 4 Compact Executive KPI Summary Cards */}
      <section aria-label="巡检核心指标" className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {/* KPI 1: Overall Patrol Health */}
        <div className="flex flex-col justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
              <RiRadarLine className="size-3.5 text-moss" aria-hidden="true" />
              <span>巡检总览</span>
            </span>
            <StatusPill
              tone={data.alert_count > 0 ? 'amber' : 'moss'}
              size="xs"
              dot
              pulse={data.alert_count > 0}
            >
              {data.alert_count > 0 ? `${data.alert_count} 项待关注` : '全绿'}
            </StatusPill>
          </div>
          <div className="flex items-baseline gap-1.5">
            <span className="font-mono text-[24px] font-bold leading-none tracking-tight text-foreground tabular-nums">
              {healthyWatches}/{data.watches.length}
            </span>
            <span className="text-xs text-muted-foreground">路巡检正常</span>
          </div>
          <div className="flex items-center justify-between text-[11px] text-muted-foreground">
            <span>0-Token 确定性总线</span>
            <span className="font-mono tabular-nums">{formatLocalClock(data.updated_at)}</span>
          </div>
        </div>

        {/* KPI 2: Local Runtime Fleet */}
        <div className="flex flex-col justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
              <RiTerminalBoxLine className="size-3.5 text-primary" aria-hidden="true" />
              <span>运行时环境</span>
            </span>
            {unlinkedCount > 0 ? (
              <StatusPill tone="crimson" size="xs" dot pulse>
                {unlinkedCount} 已删除
              </StatusPill>
            ) : updateCount > 0 ? (
              <StatusPill tone="amber" size="xs" dot>
                {updateCount} 可升级
              </StatusPill>
            ) : (
              <StatusPill tone="moss" size="xs" dot>
                一致
              </StatusPill>
            )}
          </div>
          <div className="flex items-baseline gap-1.5">
            <span className="font-mono text-[24px] font-bold leading-none tracking-tight text-foreground tabular-nums">
              {installedRuntimes}/{data.runtimes.length}
            </span>
            <span className="text-xs text-muted-foreground">项工具就绪</span>
          </div>
          <div className="flex items-center justify-between text-[11px] text-muted-foreground">
            <span>{staleCount > 0 ? `${staleCount} 个旧版会话` : '零二进制漂移'}</span>
            <span>核查于 {formatRelativeTime(data.checked_at)}</span>
          </div>
        </div>

        {/* KPI 3: Root Disk Headroom */}
        <div className="flex flex-col justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
              <RiHardDrive2Line className="size-3.5 text-indigo" aria-hidden="true" />
              <span>根卷余量</span>
            </span>
            <StatusPill tone={diskTone} size="xs" mono>
              已用 {data.disk.used_pct}%
            </StatusPill>
          </div>
          <div className="flex items-baseline gap-1.5">
            <span className="font-mono text-[24px] font-bold leading-none tracking-tight text-foreground tabular-nums">
              {data.disk.avail_gib.toFixed(1)}
            </span>
            <span className="text-xs text-muted-foreground">
              GiB / {Math.round(data.disk.total_gib)} GiB
            </span>
          </div>
          <div className="h-1.5 w-full overflow-hidden rounded-full bg-surface-stage">
            <div
              className={['h-full w-full origin-left rounded-full transition-transform duration-300', diskBarColor].join(' ')}
              style={{ transform: `scaleX(${Math.min(100, Math.max(4, data.disk.used_pct)) / 100})` }}
            />
          </div>
        </div>

        {/* KPI 4: Upgrade Governance Policy */}
        <div className="flex flex-col justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
              <RiTimeLine className="size-3.5 text-amber" aria-hidden="true" />
              <span>升级治理策略</span>
            </span>
            <StatusPill
              tone={data.auto_upgrade === 'window' ? 'primary' : 'neutral'}
              size="xs"
            >
              {data.auto_upgrade === 'window' ? '半自动' : data.auto_upgrade === 'off' ? '手动' : '仅提醒'}
            </StatusPill>
          </div>
          <div className="truncate text-[17px] font-bold leading-snug tracking-tight text-foreground">
            {policyShortLabel(data.auto_upgrade)}
          </div>
          <div className="truncate text-[11px] text-muted-foreground">
            {policyDetailLabel(data.auto_upgrade, data.maintenance_window)}
          </div>
        </div>
      </section>

      {/* Row 2: Asymmetric 7:5 Main Stage — Runtime Inventory (Left) + Hygiene & Disk (Right) */}
      <section className="grid grid-cols-1 items-start gap-4 xl:grid-cols-12">
        {/* Left 7/12: Compact Dense Runtime Inventory List (ZERO hollow cards!) */}
        <div className="overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)] xl:col-span-7">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/75 px-4 py-3">
            <div className="flex items-center gap-2">
              <h2 className="m-0 text-[14px] font-semibold text-foreground">本机运行时清单</h2>
              <span className="rounded-full bg-surface-stage px-2 py-0.5 font-mono text-[11px] font-medium text-muted-foreground tabular-nums">
                {data.runtimes.length}
              </span>
            </div>
            <span className="text-[11.5px] text-muted-foreground">
              CLI <code className="font-mono text-foreground">cc-moss runtime</code> · Slack{' '}
              <code className="font-mono text-foreground">%runtime-upgrade</code>
            </span>
          </div>

          <div className="divide-y divide-border/65">
            {data.runtimes.map((item: RuntimeItem) => {
              const tone = statusToTone(item.status)
              const canUpgrade = item.id === 'claude' || item.id === 'agy'
              const isDispatching = dispatchingTarget === item.id || dispatchingTarget === 'all'
              const shortPath = shortenPath(item.path)

              return (
                <div
                  key={item.id}
                  className="flex flex-col gap-2 px-4 py-3 transition-colors hover:bg-surface-stage/55"
                >
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    {/* Left: Brand Icon + Title + Version + Codesign + Hover-copy Path */}
                    <div className="flex min-w-0 flex-1 items-center gap-3">
                      <RuntimeBrandTile id={item.id} />
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-[13.5px] font-semibold text-foreground">
                            {item.label}
                          </span>
                          <span className="font-mono text-[12px] font-medium text-foreground tabular-nums">
                            {item.version ?? '未安装'}
                          </span>
                          {item.update_available && item.latest_version && (
                            <StatusPill tone="amber" size="xs" mono>
                              → {item.latest_version}
                            </StatusPill>
                          )}
                          {item.codesign_ok === true && (
                            <MossTooltip content="macOS codesign --verify --strict 通过">
                              <span className="inline-flex items-center gap-0.5 text-[11px] font-medium text-moss-ink">
                                <RiCheckLine className="size-3.5" aria-hidden="true" />
                                <span>已签名</span>
                              </span>
                            </MossTooltip>
                          )}
                          {item.codesign_ok === false && (
                            <StatusPill tone="crimson" size="xs">
                              签名异常
                            </StatusPill>
                          )}
                        </div>

                        {item.path && (
                          <div className="mt-0.5 flex items-center gap-1.5">
                            <MossTooltip content={`点击复制完整路径：${item.path}`}>
                              <button
                                type="button"
                                onClick={() => handleCopyPath(item.path!, item.label)}
                                className="group inline-flex max-w-full cursor-pointer items-center gap-1 truncate font-mono text-[11px] text-muted-foreground transition-colors hover:text-foreground"
                              >
                                <span className="truncate">{shortPath}</span>
                                <RiFileCopyLine
                                  className="size-3 shrink-0 opacity-0 transition-opacity delay-0 group-hover:opacity-100 group-hover:delay-[120ms]"
                                  aria-hidden="true"
                                />
                              </button>
                            </MossTooltip>
                          </div>
                        )}
                      </div>
                    </div>

                    {/* Right: Drift signals + Status Pill + Action */}
                    <div className="flex shrink-0 items-center gap-2">
                      {item.unlinked_sessions > 0 && (
                        <StatusPill tone="crimson" size="xs" mono>
                          已删除 {item.unlinked_sessions}
                        </StatusPill>
                      )}
                      {item.stale_sessions > 0 && item.unlinked_sessions === 0 && (
                        <StatusPill tone="amber" size="xs" mono>
                          旧版 {item.stale_sessions}
                        </StatusPill>
                      )}
                      {item.cron_protected_sessions > 0 && (
                        <MossTooltip content="含会话内存 cron，自动重启会默认跳过保护">
                          <StatusPill tone="neutral" size="xs" mono>
                            cron 保护 {item.cron_protected_sessions}
                          </StatusPill>
                        </MossTooltip>
                      )}

                      <StatusPill
                        tone={tone}
                        size="sm"
                        dot
                        pulse={tone === 'crimson'}
                      >
                        {item.status_label}
                      </StatusPill>

                      {canUpgrade && (
                        <MossTooltip content={`向 ${botName} 派发 %runtime-upgrade ${item.id}`}>
                          <button
                            type="button"
                            disabled={isDispatching}
                            onClick={() => void handleDispatchUpgrade(item.id as 'claude' | 'agy')}
                            className={[
                              'inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border px-2 text-[11.5px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50',
                              item.update_available || item.unlinked_sessions > 0
                                ? 'border-primary-border bg-primary-soft text-primary-ink hover:bg-primary hover:text-primary-foreground'
                                : 'border-border bg-surface-stage text-muted-foreground hover:border-border-control hover:text-foreground',
                            ].join(' ')}
                          >
                            <RiArrowUpCircleLine className="size-3.5" aria-hidden="true" />
                            <span>升级</span>
                          </button>
                        </MossTooltip>
                      )}
                    </div>
                  </div>

                  {/* Inline Repair Callout ONLY when actionable */}
                  {item.repair_hint && (
                    <div className="ml-9 rounded-[var(--r-control-sm)] border border-amber-border/60 bg-amber-soft/55 px-2.5 py-1.5 text-[11.5px] leading-relaxed text-amber-ink">
                      {item.repair_hint}
                    </div>
                  )}
                </div>
              )
            })}
          </div>
        </div>

        {/* Right 5/12: Environment Hygiene Matrix + Storage Thresholds */}
        <div className="space-y-4 xl:col-span-5">
          <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
            <div className="mb-3 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
                <h2 className="m-0 text-[14px] font-semibold text-foreground">环境卫生与权限对账</h2>
              </div>
              <StatusPill tone={statusToTone(data.hygiene.status)} size="xs" dot>
                {data.hygiene.issues.length === 0
                  ? '全部对齐'
                  : `${data.hygiene.issues.length} 项待修复`}
              </StatusPill>
            </div>

            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <HygieneCheckRow
                label="Claude Hooks"
                value={hookLabel(data.hygiene.claude_hooks)}
                ok={data.hygiene.claude_hooks === 'current' || data.hygiene.claude_hooks === 'ok'}
                alert={data.hygiene.claude_hooks === 'broken'}
              />
              <HygieneCheckRow
                label="AGY Hooks"
                value={hookLabel(data.hygiene.agy_hooks)}
                ok={
                  data.hygiene.agy_hooks === 'current' ||
                  data.hygiene.agy_hooks === 'ok' ||
                  data.hygiene.agy_hooks === 'not_installed'
                }
                alert={data.hygiene.agy_hooks === 'broken'}
              />
              <HygieneCheckRow
                label="单源 Toolkit"
                value={data.hygiene.toolkit_healthy ? '单源已同步' : data.hygiene.toolkit_detail}
                ok={data.hygiene.toolkit_healthy}
              />
              <HygieneCheckRow
                label="t 别名软链"
                value={data.hygiene.t_alias_detail}
                ok={data.hygiene.t_alias_ok}
              />
            </div>

            <div className="mt-2">
              <HygieneCheckRow
                label="macOS ~/Documents TCC 权限"
                value={data.hygiene.tcc_detail}
                ok={data.hygiene.tcc_documents_ok}
                alert={!data.hygiene.tcc_documents_ok}
              />
            </div>

            {data.hygiene.issues.length > 0 && (
              <div className="mt-3 rounded-[var(--r-control)] border border-amber-border bg-amber-soft/70 p-2.5">
                <ul className="m-0 list-disc space-y-1 pl-4 text-[11.5px] text-amber-ink">
                  {data.hygiene.issues.map((issue) => (
                    <li key={issue}>{issue}</li>
                  ))}
                </ul>
              </div>
            )}
          </div>

          {/* Storage Details & Safeguards (compact, zero repetition with Watch row) */}
          <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
            <div className="mb-2.5 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <RiHardDrive2Line className="size-4 text-indigo" aria-hidden="true" />
                <h2 className="m-0 text-[14px] font-semibold text-foreground">存储阈值与自升护栏</h2>
              </div>
              <StatusPill tone={diskTone} size="xs" mono>
                剩 {data.disk.avail_gib.toFixed(1)} GiB
              </StatusPill>
            </div>
            <p className="m-0 text-[12px] text-muted-foreground">{data.disk.summary}</p>
            {data.disk.hint && (
              <p className="mt-1.5 m-0 text-[11.5px] text-amber-ink">{data.disk.hint}</p>
            )}
            <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-border/60 pt-2.5 text-[11px] text-muted-foreground">
              <span className="rounded-md bg-surface-stage px-2 py-0.5">
                Claude 自升抑制：{data.disable_claude_autoupdater ? '已开启' : '默认'}
              </span>
              <span className="rounded-md bg-surface-stage px-2 py-0.5">
                自动升级门禁：0 忙碌 &amp; 0 会话内存 cron
              </span>
            </div>
          </div>
        </div>
      </section>

      {/* Row 3: Unified 5-Watch 0-Token Patrol Bus Rail (ZERO 3+2 orphan gap!) */}
      <section className="overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/75 px-4 py-3">
          <div className="flex items-center gap-2">
            <RiRadarLine className="size-4 text-moss" aria-hidden="true" />
            <h2 className="m-0 text-[14px] font-semibold text-foreground">
              Moss 5-Watch 0-Token 巡检总线
            </h2>
            <span className="hidden text-[11.5px] text-muted-foreground sm:inline">
              · 本地确定性轮询，零 LLM Token 消耗
            </span>
          </div>
          <StatusPill tone={data.alert_count > 0 ? 'amber' : 'moss'} size="xs" dot>
            {healthyWatches}/{data.watches.length} 绿灯
          </StatusPill>
        </div>

        <div className="divide-y divide-border/60">
          {data.watches.map((mod) => {
            const tone = statusToTone(mod.status)
            return (
              <button
                key={mod.id}
                type="button"
                onClick={() => setSelectedWatch(mod)}
                className="group flex w-full cursor-pointer items-center justify-between gap-4 px-4 py-3 text-left transition-colors hover:bg-surface-stage/60"
              >
                <div className="flex min-w-0 flex-1 items-center gap-3">
                  <WatchStationIcon id={mod.id} status={mod.status} />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[13px] font-semibold text-foreground">{mod.label}</span>
                      <span className="rounded-md border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-[10.5px] font-medium text-muted-foreground tabular-nums">
                        {mod.cadence}
                      </span>
                    </div>
                    <p className="mt-0.5 m-0 truncate text-[12px] text-muted-foreground">
                      {mod.summary}
                    </p>
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-3">
                  <span className="hidden font-mono text-[11px] text-muted-foreground tabular-nums md:inline">
                    {formatLocalClock(mod.last_run_at)}
                  </span>
                  <StatusPill tone={tone} size="xs" dot pulse={tone === 'crimson'}>
                    {watchStatusLabel(mod.status)}
                  </StatusPill>
                  <RiArrowRightSLine
                    className="size-4 text-muted-foreground/60 transition-transform delay-0 group-hover:translate-x-0.5 group-hover:delay-[90ms] group-hover:text-foreground"
                    aria-hidden="true"
                  />
                </div>
              </button>
            )
          })}
        </div>
      </section>

      {/* Detail Sheet when clicking any Watch Bus Station */}
      <DetailSheet
        open={selectedWatch !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedWatch(null)
        }}
        title={selectedWatch?.label ?? ''}
        description={selectedWatch ? `巡检周期 ${selectedWatch.cadence} · 0-Token 确定性驱动` : undefined}
        leadingIcon={
          selectedWatch ? (
            <WatchStationIcon id={selectedWatch.id} status={selectedWatch.status} />
          ) : undefined
        }
        badges={
          selectedWatch ? (
            <StatusPill tone={statusToTone(selectedWatch.status)} size="xs" dot>
              {watchStatusLabel(selectedWatch.status)}
            </StatusPill>
          ) : undefined
        }
        size="form"
      >
        {selectedWatch && (
          <div className="space-y-4">
            <div className="flex items-center justify-between rounded-[var(--r-control)] border border-border bg-surface-stage p-3">
              <span className="text-xs font-medium text-muted-foreground">当前状态</span>
              <StatusPill tone={statusToTone(selectedWatch.status)} size="sm" dot>
                {watchStatusLabel(selectedWatch.status)}
              </StatusPill>
            </div>
            <div className="space-y-1.5">
              <div className="text-xs font-semibold text-muted-foreground">巡检摘要</div>
              <p className="m-0 rounded-[var(--r-control)] border border-border bg-card p-3 text-[13px] leading-relaxed text-foreground">
                {selectedWatch.summary}
              </p>
            </div>
            {selectedWatch.detail && (
              <div className="space-y-1.5">
                <div className="text-xs font-semibold text-muted-foreground">策略与明细</div>
                <p className="m-0 rounded-[var(--r-control)] border border-border bg-card p-3 text-[12.5px] leading-relaxed text-muted-foreground">
                  {selectedWatch.detail}
                </p>
              </div>
            )}
            <div className="flex items-center justify-between border-t border-border pt-3 text-xs text-muted-foreground">
              <span>最近采样（本地时间）</span>
              <span className="font-mono text-foreground tabular-nums">
                {formatLocalClock(selectedWatch.last_run_at)}
              </span>
            </div>
          </div>
        )}
      </DetailSheet>
    </div>
  )
}
