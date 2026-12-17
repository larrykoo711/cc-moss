import {
  RiArrowRightSLine,
  RiArrowUpCircleLine,
  RiCheckLine,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiErrorWarningFill,
  RiFileCopyLine,
  RiHardDrive2Line,
  RiLoader4Line,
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
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  DetailSheet,
  DonutChart,
  MossTooltip,
  PopConfirm,
  StatusPill,
  useDashboardRefresh,
  type ShareSlice,
  type StatusPillTone,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { cn } from '../../lib/cn'
import { formatClockTime, formatRelativeTime } from '../../lib/format'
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

function watchShortLabel(mod: WatchModuleStatus): string {
  switch (mod.id) {
    case 'session_lifecycle':
      return '会话生命周期'
    case 'runtime_binary':
      return '运行时与版本'
    case 'env_hygiene':
      return '环境卫生权限'
    case 'disk_resource':
      return '根卷与资源'
    case 'quota_skills':
      return '配额与技能'
    default:
      return mod.label
  }
}

function policyShortLabel(mode: string): string {
  if (mode === 'window') return '维护窗半自动'
  if (mode === 'off') return '仅手动'
  return '主动通知'
}

function formatLocalClock(iso?: string | null): string {
  return formatClockTime(iso, { seconds: true, emptyFallback: '未记录' })
}

function formatCheckedRelative(iso?: string | null): string {
  return formatRelativeTime(iso, { emptyFallback: '尚未核查', invalidFallback: '刚刚' })
}

function shortenPath(raw?: string | null): string {
  if (!raw) return ''
  return raw.replace(/^\/Users\/[^/]+/, '~')
}

function formatGibValue(v: number): string {
  return `${v.toFixed(1)} GiB`
}

/** Extract a concise visual headline figure for each Watch module tile. */
function deriveWatchHeadline(
  mod: WatchModuleStatus,
  data: RuntimeWatchResponse,
): { value: string; unit: string; caption: string } {
  if (mod.id === 'session_lifecycle') {
    const trackedMatch = mod.summary.match(/跟踪\s*(\d+)/)
    if (trackedMatch) {
      return {
        value: trackedMatch[1]!,
        unit: '会话',
        caption: mod.summary.replace(/^跟踪\s*\d+\s*个会话\s*[·•]?\s*/, '') || '生命周期监测中',
      }
    }
    return { value: watchStatusLabel(mod.status), unit: '', caption: mod.summary }
  }

  if (mod.id === 'runtime_binary') {
    const installed = data.runtimes.filter((r) => r.installed).length
    const unlinked = data.runtimes.reduce((acc, r) => acc + r.unlinked_sessions, 0)
    const updates = data.runtimes.filter((r) => r.update_available).length
    if (unlinked > 0) {
      return { value: String(unlinked), unit: '失效进程', caption: '存在已删除旧版二进制' }
    }
    if (updates > 0) {
      return { value: String(updates), unit: '项可升', caption: `${installed}/${data.runtimes.length} 工具已就绪` }
    }
    return { value: `${installed}/${data.runtimes.length}`, unit: '一致', caption: '零二进制漂移' }
  }

  if (mod.id === 'env_hygiene') {
    const issueCount = data.hygiene.issues.length
    const passed = Math.max(0, 5 - issueCount)
    return {
      value: `${passed}/5`,
      unit: issueCount === 0 ? '对齐' : '待修',
      caption: issueCount === 0 ? 'Hooks / 软链 / 权限正常' : `${issueCount} 项配置待修复`,
    }
  }

  if (mod.id === 'disk_resource') {
    return {
      value: data.disk.avail_gib.toFixed(1),
      unit: 'GiB',
      caption: `根卷已用 ${data.disk.used_pct}%`,
    }
  }

  if (mod.id === 'quota_skills') {
    const clockMatch = mod.summary.match(/(\d{2}:\d{2})/)
    return {
      value: mod.status === 'ok' ? '平稳' : watchStatusLabel(mod.status),
      unit: '',
      caption: clockMatch ? `技能核查 ${clockMatch[1]}` : '限流与技能监听中',
    }
  }

  return { value: watchStatusLabel(mod.status), unit: '', caption: mod.summary }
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
        'inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] border',
        boxTone,
      )}
    >
      <Icon className="size-3.5" aria-hidden="true" />
    </span>
  )
}

function resolveHygieneSurfaceClass(alert: boolean, ok: boolean): string {
  if (alert) return 'border-crimson-border/80 bg-crimson-soft/45'
  if (ok) return 'border-border/75 bg-surface-stage/65'
  return 'border-amber-border/80 bg-amber-soft/45'
}

function resolveHygieneValueClass(alert: boolean, ok: boolean): string {
  if (alert) return 'text-crimson-ink'
  if (ok) return 'text-muted-foreground'
  return 'text-amber-ink'
}

function HygieneTile({
  label,
  value,
  ok,
  alert = false,
  fullWidth = false,
}: Readonly<{
  label: string
  value: string
  ok: boolean
  alert?: boolean
  fullWidth?: boolean
}>) {
  return (
    <MossTooltip content={`${label}：${value}`}>
      <div
        className={cn(
          'flex items-center justify-between gap-2 rounded-[var(--r-control)] border px-3 py-2.5 transition-colors',
          resolveHygieneSurfaceClass(alert, ok),
          fullWidth && 'sm:col-span-2',
        )}
      >
        <div className="flex min-w-0 items-center gap-2">
          {alert ? (
            <RiCloseCircleFill className="size-4 shrink-0 text-crimson" aria-hidden="true" />
          ) : ok ? (
            <RiCheckboxCircleFill className="size-4 shrink-0 text-moss" aria-hidden="true" />
          ) : (
            <RiErrorWarningFill className="size-4 shrink-0 text-amber" aria-hidden="true" />
          )}
          <span className="truncate text-[12.5px] font-medium text-foreground">{label}</span>
        </div>
        <span className={cn('shrink-0 text-[11.5px] font-medium', resolveHygieneValueClass(alert, ok))}>
          {value}
        </span>
      </div>
    </MossTooltip>
  )
}

type WatchSnapshot = RuntimeWatchResponse & { disable_agy_autoupdater?: boolean }

let cachedWatchSnapshot: WatchSnapshot | null = null

export function WatchPage({ botName, onAlertCountChange }: Readonly<WatchPageProps>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [data, setData] = useState<WatchSnapshot | null>(() => cachedWatchSnapshot)
  const [loading, setLoading] = useState(() => cachedWatchSnapshot === null)
  const [checking, setChecking] = useState(false)
  const [reconciling, setReconciling] = useState(false)
  const [dispatchingTarget, setDispatchingTarget] = useState<string | null>(null)
  const [selectedWatch, setSelectedWatch] = useState<WatchModuleStatus | null>(null)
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
    if (checking || checkCooldown.active) return
    if (!guardAction('检查上游版本')) return
    setChecking(true)
    const pending = notify.loading('正在核查上游版本与巡检状态…', { id: 'moss-watch-check' })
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
      pending.settle.success('已完成上游版本复检', {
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
    const pending = notify.loading('正在修复本机环境配置…', { id: 'moss-watch-reconcile' })
    try {
      const res = await api.reconcileRuntimeEnv()
      reconcileCooldown.trigger()
      pending.settle.success('本机环境配置已修复', { description: res.message })
      await loadWatch(true)
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('修复环境配置失败', {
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
      const pending = notify.loading(`正在通知 ${botName} 开始升级…`, {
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
          target === 'claude' ? 'Claude Code' : target === 'agy' ? 'AGY' : '运行时'
        pending.settle.success(`已通知 ${botName} 开始升级`, {
          description: `正在核验 ${targetLabel} 安全签名并平滑升级，结果稍后在 Slack 私信同步。`,
        })
      } catch (err) {
        if (isNetworkFrozenError(err)) {
          pending.dismiss()
          return
        }
        pending.settle.error('暂时没能安排升级', {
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
      botName,
      upgradeAllCooldown,
      upgradeClaudeCooldown,
      upgradeAgyCooldown,
    ],
  )

  const handleCopyPath = useCallback((path: string, label: string) => {
    void copyWithToast(path, `${label} 路径`, { detail: shortenPath(path) })
  }, [])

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
        {/* Contextual environment repair button: ONLY shown when hygiene issues actually exist (daemon auto-heals on boot & patrol) */}
        {hygieneNeedsAction && (
          <PopConfirm
            side="bottom"
            align="end"
            title={`修复这 ${hygieneIssueCount} 项环境配置？`}
            description="自动校准本机工具链、命令快捷方式与插件配置，不会影响正在运行的会话。"
            confirmLabel="开始修复"
            confirmingLabel="修复中…"
            onConfirm={handleReconcile}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="watch-reconcile-btn"
                    aria-label="一键修复环境配置"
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

        {/* Unified fixed-width stateful runtime button: Check Updates when clean -> Upgrade Runtimes when actionable */}
        {anyUpgradeable ? (
          <PopConfirm
            side="bottom"
            align="end"
            className="w-[300px] max-w-[calc(100vw-2rem)]"
            title={`请 ${botName} 平滑升级运行时？`}
            description={
              <div className="space-y-2">
                <p className="m-0">
                  会自动核验官方签名，并只在空闲会话上安静重启，不会打断正在进行的工作与定时提醒。
                </p>
                <ul className="m-0 space-y-1 rounded-[var(--r-micro)] border border-border bg-surface-stage/80 p-2 pl-2">
                  {upgradeableRuntimes.map((rt) => (
                    <li
                      key={rt.id}
                      className="flex list-none items-center justify-between gap-2 text-[11px]"
                    >
                      <span className="font-medium text-foreground">{rt.label}</span>
                      <span className="font-mono text-[10.5px] text-amber-ink tabular-nums">
                        {rt.unlinked_sessions > 0
                          ? `${rt.unlinked_sessions} 个失效进程`
                          : rt.latest_version
                            ? `→ ${rt.latest_version}`
                            : '可升级'}
                      </span>
                    </li>
                  ))}
                </ul>
                <div className="flex items-center justify-between gap-2 pt-0.5 text-[10.5px] text-subtle">
                  <span>核查于 {formatCheckedRelative(data?.checked_at)}</span>
                  <button
                    type="button"
                    disabled={checking || checkCooldown.active || isFrozen}
                    onClick={() => void handleCheckUpdates()}
                    className="inline-flex cursor-pointer items-center gap-1 font-medium text-muted-foreground transition-colors hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RiRefreshLine
                      className={['size-3', checking && 'animate-spin'].filter(Boolean).join(' ')}
                      aria-hidden="true"
                    />
                    <span>
                      {checking
                        ? '核查中…'
                        : checkCooldown.active
                          ? `已核查 ${checkCooldown.remainingSec}s`
                          : '重新核查'}
                    </span>
                  </button>
                </div>
              </div>
            }
            confirmLabel="开始升级"
            confirmingLabel="通知中…"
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
                        ? '通知中…'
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
            content={
              isFrozen
                ? freezeTooltip
                : checkCooldown.active
                  ? `复检冷却中，请 ${checkCooldown.remainingSec} 秒后再试`
                  : '实时核查上游 Claude / AGY 版本与本机巡检快照'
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
                  className={['size-3.5 shrink-0 text-muted-foreground', checking && 'animate-spin']
                    .filter(Boolean)
                    .join(' ')}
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
      upgradeableRuntimes,
      data?.checked_at,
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

  const diskSlices = useMemo<ShareSlice[]>(() => {
    if (!data) return []
    const total = Math.max(data.disk.total_gib, data.disk.avail_gib, 1)
    const avail = Math.max(0, data.disk.avail_gib)
    const used = Math.max(0, total - avail)
    const usedColor =
      data.disk.level === 'alert' || data.disk.level === 'urgent'
        ? 'var(--crimson)'
        : data.disk.level === 'warn'
          ? 'var(--amber)'
          : 'var(--indigo)'
    return [
      { key: 'used', label: '已用空间', value: Number(used.toFixed(1)), color: usedColor },
      { key: 'avail', label: '剩余可用', value: Number(avail.toFixed(1)), color: 'var(--moss)' },
    ]
  }, [data])

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
          {Array.from({ length: 5 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-28 rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-96 rounded-[var(--r-card)] xl:col-span-7" />
          <div className="larry-shimmer h-96 rounded-[var(--r-card)] xl:col-span-5" />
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

  const healthyWatches = data.watches.filter((w) => w.status === 'ok').length
  const installedRuntimes = data.runtimes.filter((r) => r.installed).length
  const diskTone = statusToTone(data.disk.level)
  const diskAvailPct = Math.max(0, 100 - data.disk.used_pct)

  return (
    <div className="space-y-4 pb-6">
      {/* Row 1: 5-Watch 0-Token Interactive Telemetry Rail (replaces duplicated KPI + bottom list) */}
      <section aria-label="5-Watch 0-Token 巡检态势" className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2 px-0.5">
          <div className="flex items-center gap-2">
            <RiRadarLine className="size-4 text-moss" aria-hidden="true" />
            <h2 className="m-0 text-[13.5px] font-semibold text-foreground">
              0-Token 巡检态势
            </h2>
            <StatusPill tone={data.alert_count > 0 ? 'amber' : 'moss'} size="xs" dot>
              {healthyWatches}/{data.watches.length} 绿灯
            </StatusPill>
          </div>
          <div className="flex items-center gap-2 text-[11.5px] text-muted-foreground">
            <span>最近采样</span>
            <span className="font-mono text-foreground tabular-nums">
              {formatLocalClock(data.updated_at)}
            </span>
          </div>
        </div>

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
          {data.watches.map((mod) => {
            const tone = statusToTone(mod.status)
            const headline = deriveWatchHeadline(mod, data)
            return (
              <button
                key={mod.id}
                type="button"
                data-slot={`watch-station-${mod.id}`}
                onClick={() => setSelectedWatch(mod)}
                className={[
                  'group flex min-h-[116px] cursor-pointer flex-col justify-between rounded-[var(--r-card)] border bg-card p-3.5 text-left shadow-[var(--shadow-card)] transition-colors',
                  tone === 'crimson'
                    ? 'border-crimson-border/80 hover:border-crimson'
                    : tone === 'amber'
                      ? 'border-amber-border/80 hover:border-amber'
                      : 'border-border hover:border-primary-border',
                ].join(' ')}
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <WatchStationIcon id={mod.id} status={mod.status} />
                    <span className="rounded-md border border-border/80 bg-surface-stage px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground tabular-nums">
                      {mod.cadence}
                    </span>
                  </div>
                  <StatusPill tone={tone} size="xs" dot pulse={tone === 'crimson'}>
                    {watchStatusLabel(mod.status)}
                  </StatusPill>
                </div>

                <div className="mt-2.5">
                  <div className="text-[11.5px] font-medium text-muted-foreground">
                    {watchShortLabel(mod)}
                  </div>
                  <div className="mt-0.5 flex items-baseline gap-1">
                    <span className="font-mono text-[20px] font-bold leading-none tracking-tight text-foreground tabular-nums">
                      {headline.value}
                    </span>
                    {headline.unit && (
                      <span className="text-[11.5px] font-medium text-muted-foreground">
                        {headline.unit}
                      </span>
                    )}
                  </div>
                </div>

                <div className="mt-2 flex items-center justify-between gap-1.5 text-[11px] text-muted-foreground">
                  <span className="truncate">{headline.caption}</span>
                  <RiArrowRightSLine
                    className="size-3.5 shrink-0 opacity-60 transition-[transform,opacity,color] delay-0 group-hover:translate-x-0.5 group-hover:delay-[120ms] group-hover:text-foreground group-hover:opacity-100"
                    aria-hidden="true"
                  />
                </div>
              </button>
            )
          })}
        </div>
      </section>

      {/* Row 2: Balanced 7:5 Main Visual Stage — Runtime Fleet Matrix (Left) + Disk Donut & Hygiene Grid (Right) */}
      <section className="grid grid-cols-1 items-stretch gap-4 xl:grid-cols-12">
        {/* Left 7/12: Fleet Runtime & Binary Consistency Matrix */}
        <div className="flex flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)] xl:col-span-7">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/75 px-4 py-3">
            <div className="flex items-center gap-2">
              <RiTerminalBoxLine className="size-4 text-primary" aria-hidden="true" />
              <h2 className="m-0 text-[14px] font-semibold text-foreground">本机运行时与一致性</h2>
              <StatusPill tone="neutral" size="xs" mono>
                {installedRuntimes}/{data.runtimes.length}
              </StatusPill>
            </div>
            <div className="flex items-center gap-2 text-[11.5px] text-muted-foreground">
              <span>上游核查</span>
              <span className="font-mono text-foreground">{formatCheckedRelative(data.checked_at)}</span>
            </div>
          </div>

          <div className="flex-1">
            {data.runtimes.map((item: RuntimeItem) => {
              const tone = statusToTone(item.status)
              const canUpgrade = item.id === 'claude' || item.id === 'agy'
              const itemCooldown =
                item.id === 'claude'
                  ? upgradeClaudeCooldown
                  : item.id === 'agy'
                    ? upgradeAgyCooldown
                    : null
              const isDispatching = dispatchingTarget === item.id || dispatchingTarget === 'all'
              const shortPath = shortenPath(item.path)

              return (
                <div
                  key={item.id}
                  className="border-b border-border/65 px-4 py-3 last:border-b-0 transition-colors hover:bg-surface-stage/45"
                >
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    {/* Brand Tile + Version + Codesign + Click-to-Copy Path */}
                    <div className="flex min-w-0 flex-1 items-center gap-3">
                      <RuntimeBrandTile id={item.id} />
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-[13.5px] font-semibold text-foreground">
                            {item.label}
                          </span>
                          <span className="rounded-md bg-surface-stage px-1.5 py-0.5 font-mono text-[11.5px] font-semibold text-foreground tabular-nums">
                            {item.version ?? '未安装'}
                          </span>
                          {item.update_available && item.latest_version && (
                            <StatusPill tone="amber" size="xs" mono>
                              → {item.latest_version}
                            </StatusPill>
                          )}
                          {item.codesign_ok === true && (
                            <MossTooltip content="macOS codesign --verify --strict 校验通过">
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
                          <div className="mt-1 flex items-center gap-1.5">
                            <span className="truncate font-mono text-[11px] text-muted-foreground">
                              {shortPath}
                            </span>
                            <MossTooltip content={`复制完整路径：${item.path}`}>
                              <button
                                type="button"
                                aria-label={`复制 ${item.label} 路径`}
                                onClick={() => handleCopyPath(item.path!, item.label)}
                                className="inline-flex size-8 -my-1.5 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground"
                              >
                                <RiFileCopyLine className="size-3.5" aria-hidden="true" />
                              </button>
                            </MossTooltip>
                          </div>
                        )}
                      </div>
                    </div>

                    {/* Right: Session Drift Signals + Status Pill + PopConfirm Upgrade */}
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
                        <MossTooltip content="含会话内存 cron，自动重启默认跳过保护">
                          <StatusPill tone="neutral" size="xs" mono>
                            cron {item.cron_protected_sessions}
                          </StatusPill>
                        </MossTooltip>
                      )}

                      <StatusPill tone={tone} size="sm" dot pulse={tone === 'crimson'}>
                        {item.status_label}
                      </StatusPill>

                      {canUpgrade && itemCooldown && (
                        <PopConfirm
                          side="bottom"
                          align="end"
                          title={`请 ${botName} 升级 ${item.label}？`}
                          description="核验安全签名后平滑切换至新版本，不会打断正在进行的会话。"
                          confirmLabel="开始升级"
                          confirmingLabel="通知中…"
                          onConfirm={() => handleDispatchUpgrade(item.id as 'claude' | 'agy')}
                          trigger={
                            <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                              <span className="inline-flex">
                                <button
                                  type="button"
                                  data-slot={`watch-upgrade-${item.id}-btn`}
                                  aria-label={`升级 ${item.label}`}
                                  disabled={isDispatching || itemCooldown.active || isFrozen}
                                  className={[
                                    'inline-flex h-8 min-w-[94px] cursor-pointer items-center justify-center gap-1 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-55',
                                    item.update_available || item.unlinked_sessions > 0
                                      ? 'border-primary-border bg-primary-soft text-primary-ink hover:bg-primary hover:text-primary-foreground'
                                      : 'border-border bg-surface-stage text-muted-foreground hover:border-border-control hover:text-foreground',
                                  ].join(' ')}
                                >
                                  {isDispatching ? (
                                    <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                                  ) : (
                                    <RiArrowUpCircleLine className="size-3.5 shrink-0" aria-hidden="true" />
                                  )}
                                  <span className="whitespace-nowrap font-mono tabular-nums">
                                    {isDispatching
                                      ? '通知中…'
                                      : itemCooldown.active
                                        ? `升级中 · ${itemCooldown.remainingSec}s`
                                        : '升级'}
                                  </span>
                                </button>
                              </span>
                            </MossTooltip>
                          }
                        />
                      )}
                    </div>
                  </div>

                  {item.repair_hint && (
                    <div className="mt-2 ml-10 rounded-[var(--r-control-sm)] border border-amber-border/60 bg-amber-soft/55 px-2.5 py-1.5 text-[11.5px] leading-relaxed text-amber-ink">
                      {item.repair_hint}
                    </div>
                  )}
                </div>
              )
            })}
          </div>

          {/* Compact Upgrade Governance & Guardrails Footer Bar */}
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border/70 bg-surface-stage/45 px-4 py-2.5 text-[11px] text-muted-foreground">
            <div className="flex flex-wrap items-center gap-2">
              <span className="inline-flex items-center gap-1 font-medium text-foreground">
                <RiTimeLine className="size-3.5 text-amber" aria-hidden="true" />
                <span>{policyShortLabel(data.auto_upgrade)}</span>
              </span>
              <span aria-hidden="true">·</span>
              <span className="font-mono tabular-nums">
                维护窗 {data.maintenance_window ?? '03:00-05:00'}
              </span>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="rounded-md border border-border/75 bg-card px-2 py-0.5">
                自升门禁：0 忙 &amp; 0 cron
              </span>
              <span className="rounded-md border border-border/75 bg-card px-2 py-0.5">
                Claude 自升抑制：{data.disable_claude_autoupdater ? '已开启' : '默认'}
              </span>
              {typeof data.disable_agy_autoupdater === 'boolean' && (
                <span className="rounded-md border border-border/75 bg-card px-2 py-0.5">
                  AGY 自升抑制：{data.disable_agy_autoupdater ? '已开启' : '默认'}
                </span>
              )}
            </div>
          </div>
        </div>

        {/* Right 5/12: Visual Disk Capacity Donut + 5-Tile Environment Hygiene Grid */}
        <div className="flex flex-col gap-4 xl:col-span-5">
          {/* Card A: Visual Root Disk Capacity Donut */}
          <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
            <div className="mb-3 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <RiHardDrive2Line className="size-4 text-indigo" aria-hidden="true" />
                <h2 className="m-0 text-[14px] font-semibold text-foreground">根卷容量态势</h2>
              </div>
              <StatusPill tone={diskTone} size="xs" mono>
                已用 {data.disk.used_pct}% · 总 {Math.round(data.disk.total_gib)} GiB
              </StatusPill>
            </div>

            <DonutChart
              data={diskSlices}
              centerLabel="可用余量"
              centerValue={`${data.disk.avail_gib.toFixed(1)}G`}
              centerSub={`剩余 ${diskAvailPct}%`}
              formatValue={formatGibValue}
              height={146}
              className="border-0 bg-transparent p-0 shadow-none hover:border-transparent"
            />

            {data.disk.hint && (
              <div className="mt-2.5 rounded-[var(--r-control-sm)] border border-amber-border/70 bg-amber-soft/55 px-2.5 py-1.5 text-[11.5px] text-amber-ink">
                {data.disk.hint}
              </div>
            )}
          </div>

          {/* Card B: 5-Item Environment Hygiene & TCC Visual Matrix */}
          <div className="flex flex-1 flex-col justify-between rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
            <div>
              <div className="mb-3 flex items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
                  <h2 className="m-0 text-[14px] font-semibold text-foreground">本机环境与权限状态</h2>
                </div>
                <StatusPill tone={statusToTone(data.hygiene.status)} size="xs" dot>
                  {data.hygiene.issues.length === 0
                    ? '5/5 已对齐'
                    : `${data.hygiene.issues.length} 项待修复`}
                </StatusPill>
              </div>

              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <HygieneTile
                  label="Claude Hooks"
                  value={hookLabel(data.hygiene.claude_hooks)}
                  ok={data.hygiene.claude_hooks === 'current' || data.hygiene.claude_hooks === 'ok'}
                  alert={data.hygiene.claude_hooks === 'broken'}
                />
                <HygieneTile
                  label="AGY Hooks"
                  value={hookLabel(data.hygiene.agy_hooks)}
                  ok={
                    data.hygiene.agy_hooks === 'current' ||
                    data.hygiene.agy_hooks === 'ok' ||
                    data.hygiene.agy_hooks === 'not_installed'
                  }
                  alert={data.hygiene.agy_hooks === 'broken'}
                />
                <HygieneTile
                  label="单源 Toolkit"
                  value={data.hygiene.toolkit_healthy ? '已同步' : data.hygiene.toolkit_detail}
                  ok={data.hygiene.toolkit_healthy}
                />
                <HygieneTile
                  label="t 别名软链"
                  value={data.hygiene.t_alias_ok ? '正常' : data.hygiene.t_alias_detail}
                  ok={data.hygiene.t_alias_ok}
                />
                <HygieneTile
                  label="macOS ~/Documents TCC"
                  value={data.hygiene.tcc_documents_ok ? '允许访问' : data.hygiene.tcc_detail}
                  ok={data.hygiene.tcc_documents_ok}
                  alert={!data.hygiene.tcc_documents_ok}
                  fullWidth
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
          </div>
        </div>
      </section>

      {/* Upgraded Visual Watch Station DetailSheet */}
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
        footer={
          selectedWatch &&
          (selectedWatch.id === 'env_hygiene' ? (
            <PopConfirm
              mask
              side="top"
              align="end"
              title={
                hygieneIssueCount > 0
                  ? `修复这 ${hygieneIssueCount} 项环境配置？`
                  : '修复本机环境配置？'
              }
              description="自动校准本机工具链、命令快捷方式与插件配置，不会影响正在运行的会话。"
              confirmLabel="开始修复"
              confirmingLabel="修复中…"
              onConfirm={handleReconcile}
              trigger={
                <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                  <span className="inline-flex">
                    <button
                      type="button"
                      disabled={reconciling || reconcileCooldown.active || isFrozen}
                      className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55"
                    >
                      <RiToolsLine className="size-3.5" aria-hidden="true" />
                      <span className="font-mono tabular-nums">
                        {reconciling
                          ? '修复中…'
                          : reconcileCooldown.active
                            ? `已修复 · ${reconcileCooldown.remainingSec}s`
                            : '一键修复'}
                      </span>
                    </button>
                  </span>
                </MossTooltip>
              }
            />
          ) : selectedWatch.id === 'runtime_binary' ? (
            <PopConfirm
              mask
              side="top"
              align="end"
              title={`请 ${botName} 平滑升级运行时？`}
              description="会自动核验官方签名，并只在空闲会话上安静重启，不会打断正在进行的工作与定时提醒。"
              confirmLabel="开始升级"
              confirmingLabel="通知中…"
              onConfirm={() => handleDispatchUpgrade('all')}
              trigger={
                <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                  <span className="inline-flex">
                    <button
                      type="button"
                      disabled={dispatchingTarget !== null || upgradeAllCooldown.active || isFrozen}
                      className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55"
                    >
                      <RiArrowUpCircleLine className="size-3.5" aria-hidden="true" />
                      <span className="font-mono tabular-nums">
                        {dispatchingTarget !== null
                          ? '通知中…'
                          : upgradeAllCooldown.active
                            ? `升级中 · ${upgradeAllCooldown.remainingSec}s`
                            : '开始升级'}
                      </span>
                    </button>
                  </span>
                </MossTooltip>
              }
            />
          ) : null)
        }
        size="form"
      >
        {selectedWatch && (
          <div className="space-y-4">
            {/* Compact 3-Tile Telemetry Strip */}
            <div className="grid grid-cols-3 gap-2">
              <div className="rounded-[var(--r-control)] border border-border bg-surface-stage/75 p-2.5">
                <div className="text-[10.5px] font-medium text-muted-foreground">巡检周期</div>
                <div className="mt-1 font-mono text-sm font-bold text-foreground tabular-nums">
                  {selectedWatch.cadence}
                </div>
              </div>
              <div className="rounded-[var(--r-control)] border border-border bg-surface-stage/75 p-2.5">
                <div className="text-[10.5px] font-medium text-muted-foreground">最近采样</div>
                <div className="mt-1 font-mono text-sm font-bold text-foreground tabular-nums">
                  {formatLocalClock(selectedWatch.last_run_at)}
                </div>
              </div>
              <div className="rounded-[var(--r-control)] border border-border bg-surface-stage/75 p-2.5">
                <div className="text-[10.5px] font-medium text-muted-foreground">推理消耗</div>
                <div className="mt-1 font-mono text-sm font-bold text-moss-ink tabular-nums">
                  0 Token
                </div>
              </div>
            </div>

            <div className="space-y-1.5">
              <div className="text-xs font-semibold text-muted-foreground">巡检摘要</div>
              <div className="rounded-[var(--r-control)] border border-border bg-card p-3 text-[13px] leading-relaxed text-foreground">
                {selectedWatch.summary}
              </div>
            </div>

            {selectedWatch.detail && (
              <div className="space-y-1.5">
                <div className="text-xs font-semibold text-muted-foreground">策略与明细</div>
                <div className="rounded-[var(--r-control)] border border-border bg-surface-stage/55 p-3 text-[12.5px] leading-relaxed text-muted-foreground">
                  {selectedWatch.detail}
                </div>
              </div>
            )}
          </div>
        )}
      </DetailSheet>
    </div>
  )
}
