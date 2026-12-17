import {
  RiArrowUpCircleLine,
  RiArrowUpLine,
  RiCpuLine,
  RiFolderShield2Line,
  RiHardDrive2Line,
  RiLoader4Line,
  RiPulseLine,
  RiRadarLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiTerminalBoxLine,
  RiTerminalLine,
  RiToolsLine,
} from '@remixicon/react'
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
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
  useDashboardRefresh,
  type ActivityRingItem,
  type ShareSlice,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { cn } from '../../lib/cn'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type { RuntimeItem, RuntimeWatchResponse, WatchModuleStatus } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'

export interface WatchPageProps {
  botName?: string
  headerCenter?: ReactNode
  onAlertCountChange?: (count: number) => void
}

type VisualTone = 'moss' | 'amber' | 'crimson' | 'neutral'

const EQUALIZER_BARS = [
  { heightPct: 46, delayMs: 0, durSec: 1.7 },
  { heightPct: 78, delayMs: 180, durSec: 1.5 },
  { heightPct: 100, delayMs: 90, durSec: 1.9 },
  { heightPct: 60, delayMs: 280, durSec: 1.6 },
  { heightPct: 88, delayMs: 140, durSec: 2.0 },
  { heightPct: 50, delayMs: 360, durSec: 1.55 },
  { heightPct: 94, delayMs: 60, durSec: 1.85 },
  { heightPct: 68, delayMs: 220, durSec: 1.65 },
  { heightPct: 82, delayMs: 310, durSec: 1.75 },
  { heightPct: 54, delayMs: 120, durSec: 1.95 },
] as const

function staggerStyle(ms: number): CSSProperties {
  return { '--stagger-ms': `${ms}ms` } as CSSProperties
}

function eqBarStyle(heightPct: number, delayMs: number, durSec: number): CSSProperties {
  return {
    height: `${heightPct}%`,
    '--eq-delay': `${delayMs}ms`,
    '--eq-dur': `${durSec}s`,
  } as CSSProperties
}

function statusToTone(status: string): VisualTone {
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

function runtimeTone(item: RuntimeItem): VisualTone {
  if (!item.installed || item.status === 'missing') return 'neutral'
  if (item.unlinked_sessions > 0) return 'crimson'
  if (item.update_available || item.stale_sessions > 0) return 'amber'
  return statusToTone(item.status)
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
      return '环境'
    case 'disk_resource':
      return '磁盘'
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

function formatGibValue(v: number): string {
  return `${v.toFixed(1)} GiB`
}

/** Shorten shared dot-delimited prefix for compact inline version diffs (e.g. 2.1.348 -> 351). */
function formatCompactVersionDiff(
  current: string,
  latest: string,
): { display: string; full: string } {
  const full = `${current} → ${latest}`
  const currParts = current.split('.')
  const nextParts = latest.split('.')
  if (
    currParts.length === nextParts.length &&
    currParts.length >= 2 &&
    currParts.slice(0, -1).join('.') === nextParts.slice(0, -1).join('.')
  ) {
    return {
      display: `${current} → ${nextParts[nextParts.length - 1]}`,
      full,
    }
  }
  return { display: full, full }
}

const KPI_ICON_TONE_CLASS: Record<VisualTone, string> = {
  crimson: 'border-crimson-border/80 bg-crimson-soft text-crimson-ink',
  amber: 'border-amber-border/80 bg-amber-soft text-amber-ink',
  neutral: 'border-border bg-surface-stage text-muted-foreground',
  moss: 'border-moss-border/75 bg-moss-soft/80 text-moss-ink',
}

function LiveStatusDot({
  tone,
  size = 'sm',
  pulse = false,
  ringClass = 'ring-card',
  className,
}: Readonly<{
  tone: VisualTone
  size?: 'xs' | 'sm'
  pulse?: boolean
  ringClass?: string
  className?: string
}>) {
  const dotBg =
    tone === 'crimson'
      ? 'bg-crimson'
      : tone === 'amber'
        ? 'bg-amber'
        : tone === 'moss'
          ? 'bg-moss'
          : 'bg-muted-foreground/55'
  const dim = size === 'xs' ? 'size-1.5' : 'size-2'
  const shouldPing = pulse || tone === 'amber' || tone === 'crimson'

  return (
    <span
      aria-hidden="true"
      className={cn('pointer-events-none relative inline-flex shrink-0', dim, className)}
    >
      {shouldPing && (
        <span
          className={cn(
            'larry-dot-ping motion-reduce:animate-none absolute inset-0 rounded-full',
            dotBg,
          )}
        />
      )}
      <span
        className={cn(
          'relative inline-flex rounded-full ring-2',
          dim,
          dotBg,
          ringClass,
          tone === 'moss' && !shouldPing && 'larry-dot-breathe motion-reduce:animate-none',
        )}
      />
    </span>
  )
}

function KpiIconTile({
  icon: Icon,
  tone,
  breathe = false,
}: Readonly<{
  icon: typeof RiPulseLine
  tone: VisualTone
  breathe?: boolean
}>) {
  return (
    <span
      className={cn(
        'relative inline-flex size-7.5 shrink-0 items-center justify-center rounded-[8px] border',
        KPI_ICON_TONE_CLASS[tone],
      )}
    >
      <Icon
        className={cn('size-4', breathe && 'larry-icon-breathe motion-reduce:animate-none')}
        aria-hidden="true"
      />
      <LiveStatusDot
        tone={tone}
        size="sm"
        pulse={tone === 'amber' || tone === 'crimson'}
        className="absolute -top-0.5 -right-0.5"
      />
    </span>
  )
}

function RuntimeMiniPip({ item }: Readonly<{ item: RuntimeItem }>) {
  const tone = runtimeTone(item)
  const name = runtimeShortLabel(item)
  const versionInfo = item.update_available && item.latest_version
    ? `${item.version ?? '—'} → ${item.latest_version}`
    : (item.version ?? '未安装')

  const glyph =
    item.id === 'claude' ? (
      <AgentIcon agent="claude" size="xs" showTooltip={false} />
    ) : item.id === 'agy' ? (
      <AgentIcon agent="agy" size="xs" showTooltip={false} />
    ) : item.id === 'cc-moss' ? (
      <span className="inline-flex size-4.5 items-center justify-center rounded-[5px] border border-primary-border/50 bg-primary-soft/70">
        <CcMossIcon className="block size-3 shrink-0" />
      </span>
    ) : (
      <span className="inline-flex size-4.5 items-center justify-center rounded-[5px] border border-border bg-surface-stage text-muted-foreground">
        <RiTerminalBoxLine className="size-3" aria-hidden="true" />
      </span>
    )

  return (
    <MossTooltip content={`${name} · ${versionInfo}`}>
      <span
        aria-label={`${name} ${versionInfo}`}
        className={cn(
          'relative inline-flex size-6 items-center justify-center rounded-[7px] border bg-card',
          tone === 'crimson'
            ? 'border-crimson-border/80'
            : tone === 'amber'
              ? 'border-amber-border/85'
              : 'border-border/75',
        )}
      >
        {glyph}
        <LiveStatusDot
          tone={tone}
          size="xs"
          pulse={tone === 'amber' || tone === 'crimson'}
          className="absolute -top-0.5 -right-0.5"
        />
      </span>
    </MossTooltip>
  )
}

function RuntimeBrandTile({ item }: Readonly<{ item: RuntimeItem }>) {
  const tone = runtimeTone(item)
  const inner =
    item.id === 'claude' ? (
      <AgentIcon agent="claude" size="sm" showTooltip={false} />
    ) : item.id === 'agy' ? (
      <AgentIcon agent="agy" size="sm" showTooltip={false} />
    ) : item.id === 'cc-moss' ? (
      <span className="inline-flex size-5.5 shrink-0 items-center justify-center rounded-[6px] border border-primary-border/50 bg-primary-soft/65">
        <CcMossIcon className="block size-3.5 shrink-0" />
      </span>
    ) : (
      <span className="inline-flex size-5.5 shrink-0 items-center justify-center rounded-[6px] border border-border bg-surface-stage text-foreground/80">
        <RiTerminalBoxLine className="size-3.5" aria-hidden="true" />
      </span>
    )

  return (
    <span
      className={cn(
        'relative inline-flex size-8.5 shrink-0 items-center justify-center rounded-[9px] border bg-card shadow-2xs',
        tone === 'crimson'
          ? 'border-crimson-border/80'
          : tone === 'amber'
            ? 'border-amber-border/85'
            : 'border-border/80',
      )}
    >
      {inner}
      <LiveStatusDot
        tone={tone}
        size="sm"
        pulse={tone === 'amber' || tone === 'crimson'}
        className="absolute -top-0.5 -right-0.5"
      />
    </span>
  )
}

interface HygieneDockItem {
  id: string
  caption: string
  tooltipTitle: string
  statusText: string
  kind: 'claude' | 'agy' | 'toolkit' | 'alias' | 'tcc'
  ok: boolean
  alert?: boolean
}

function HygieneDockGlyph({ kind }: Readonly<{ kind: HygieneDockItem['kind'] }>) {
  if (kind === 'claude') return <AgentIcon agent="claude" size="sm" showTooltip={false} />
  if (kind === 'agy') return <AgentIcon agent="agy" size="sm" showTooltip={false} />
  const Icon =
    kind === 'toolkit' ? RiToolsLine : kind === 'alias' ? RiTerminalLine : RiFolderShield2Line
  return (
    <span className="inline-flex size-5.5 shrink-0 items-center justify-center rounded-[6px] border border-border/85 bg-card text-foreground/80">
      <Icon className="size-3.5" aria-hidden="true" />
    </span>
  )
}

type WatchSnapshot = RuntimeWatchResponse & { disable_agy_autoupdater?: boolean }

let cachedWatchSnapshot: WatchSnapshot | null = null

export function WatchPage({ headerCenter, onAlertCountChange }: Readonly<WatchPageProps>) {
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
          const target =
            document.querySelector(`[data-slot="watch-station-${mod.id}"]`) ??
            document.querySelector('[data-slot="watch-health-card"]')
          target?.scrollIntoView({ behavior: 'smooth', block: 'center' })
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
        center: headerCenter,
        right: headerRight,
        layoutMode: 'scroll',
        contentMaxWidth: 'full',
        contentPadding: 'comfortable',
      }),
      [headerCenter, headerRight],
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
        runningSessions: 0,
        sessionWatch: null as WatchModuleStatus | null,
        upToDateRuntimes: 0,
        totalRuntimes: 0,
        upgradeableCount: 0,
        unlinkedCount: 0,
        rings: [] as ActivityRingItem[],
        hygieneDock: [] as HygieneDockItem[],
      }
    }
    const totalWatches = Math.max(1, data.watches.length)
    const healthyWatches = data.watches.filter((w) => w.status === 'ok').length
    const watchPct = Math.round((healthyWatches / totalWatches) * 100)

    const sessionWatch = data.watches.find((w) => w.id === 'session_lifecycle') ?? null
    const trackedMatch = sessionWatch?.summary.match(/跟踪\s*(\d+)/)
    const runningSessions = trackedMatch ? Number(trackedMatch[1]) : 0

    const totalRuntimes = data.runtimes.length
    const unlinkedCount = data.runtimes.reduce((acc, r) => acc + r.unlinked_sessions, 0)
    const upgradeableCount = data.runtimes.filter((r) => r.update_available).length
    const upToDateRuntimes = data.runtimes.filter(
      (r) => r.installed && !r.update_available && r.unlinked_sessions === 0,
    ).length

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
        label: '余量',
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

    const hygieneDock: HygieneDockItem[] = [
      {
        id: 'claude-hooks',
        caption: 'Claude',
        tooltipTitle: 'Claude 插件',
        statusText: hookLabel(data.hygiene.claude_hooks),
        kind: 'claude',
        ok: data.hygiene.claude_hooks === 'current' || data.hygiene.claude_hooks === 'ok',
        alert: data.hygiene.claude_hooks === 'broken',
      },
      {
        id: 'agy-hooks',
        caption: 'AGY',
        tooltipTitle: 'AGY 插件',
        statusText: hookLabel(data.hygiene.agy_hooks),
        kind: 'agy',
        ok:
          data.hygiene.agy_hooks === 'current' ||
          data.hygiene.agy_hooks === 'ok' ||
          data.hygiene.agy_hooks === 'not_installed',
        alert: data.hygiene.agy_hooks === 'broken',
      },
      {
        id: 'toolkit',
        caption: '套件',
        tooltipTitle: '工具套件',
        statusText: data.hygiene.toolkit_healthy ? '正常' : data.hygiene.toolkit_detail,
        kind: 'toolkit',
        ok: data.hygiene.toolkit_healthy,
      },
      {
        id: 'alias',
        caption: '快捷',
        tooltipTitle: '命令快捷方式',
        statusText: data.hygiene.t_alias_ok ? '正常' : data.hygiene.t_alias_detail,
        kind: 'alias',
        ok: data.hygiene.t_alias_ok,
      },
      {
        id: 'tcc',
        caption: '权限',
        tooltipTitle: '文档权限',
        statusText: data.hygiene.tcc_documents_ok ? '允许' : data.hygiene.tcc_detail,
        kind: 'tcc',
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
      runningSessions,
      sessionWatch,
      upToDateRuntimes,
      totalRuntimes,
      upgradeableCount,
      unlinkedCount,
      rings,
      hygieneDock,
    }
  }, [data, diskMetrics.availPct])

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[84px] rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-[348px] rounded-[var(--r-card)] xl:col-span-4" />
          <div className="larry-shimmer h-[348px] rounded-[var(--r-card)] xl:col-span-4" />
          <div className="larry-shimmer h-[348px] rounded-[var(--r-card)] xl:col-span-4" />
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

  const sessionTone = statusToTone(healthModel.sessionWatch?.status ?? 'ok')
  const runtimeStripTone: VisualTone =
    healthModel.unlinkedCount > 0
      ? 'crimson'
      : healthModel.upgradeableCount > 0
        ? 'amber'
        : 'moss'
  const envTone: VisualTone = hygieneNeedsAction
    ? statusToTone(data.hygiene.status === 'ok' ? 'warn' : data.hygiene.status)
    : 'moss'
  const diskTone = statusToTone(data.disk.level)
  const diskUsedPctClamped = Math.max(2, Math.min(98, data.disk.used_pct))

  return (
    <div className="space-y-4 pb-6">
      {/* Row 1: 4-Column Visual Micro-Chart Rail (icon + big numeral + live micro-graphic) */}
      <section aria-label="核心指标" className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        {/* KPI 1: Sessions with live animated equalizer micro-graphic */}
        <div
          data-slot="watch-station-session_lifecycle"
          style={staggerStyle(0)}
          className={cn(
            'larry-board-card-enter flex min-h-[84px] flex-col justify-between rounded-[var(--r-card)] border bg-card px-3.5 py-3 shadow-[var(--shadow-card)]',
            sessionTone === 'crimson'
              ? 'border-crimson-border/80'
              : sessionTone === 'amber'
                ? 'border-amber-border/80'
                : 'border-border',
          )}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <KpiIconTile
                icon={RiPulseLine}
                tone={sessionTone}
                breathe={healthModel.runningSessions > 0}
              />
              <span className="truncate text-[12px] font-medium text-muted-foreground">会话</span>
            </div>
            <span className="font-mono text-[22px] font-bold leading-none tracking-tight text-foreground tabular-nums">
              {healthModel.runningSessions}
            </span>
          </div>

          <MossTooltip content={healthModel.sessionWatch?.summary ?? '会话监听中'}>
            <div
              aria-label={healthModel.sessionWatch?.summary ?? `活跃会话 ${healthModel.runningSessions}`}
              className="mt-3 flex h-3.5 items-end gap-1"
            >
              {EQUALIZER_BARS.map((bar, idx) => (
                <span
                  key={idx}
                  style={
                    healthModel.runningSessions > 0
                      ? eqBarStyle(bar.heightPct, bar.delayMs, bar.durSec)
                      : { height: '24%' }
                  }
                  className={cn(
                    'flex-1 rounded-full',
                    healthModel.runningSessions > 0
                      ? cn(
                          'larry-eq-bar motion-reduce:animate-none',
                          sessionTone === 'crimson'
                            ? 'bg-crimson/80'
                            : sessionTone === 'amber'
                              ? 'bg-amber/80'
                              : 'bg-moss/80',
                        )
                      : 'bg-border/90',
                  )}
                />
              ))}
            </div>
          </MossTooltip>
        </div>

        {/* KPI 2: Runtimes with 4 real brand-status pips */}
        <div
          data-slot="watch-station-runtime_binary"
          style={staggerStyle(45)}
          className={cn(
            'larry-board-card-enter flex min-h-[84px] flex-col justify-between rounded-[var(--r-card)] border bg-card px-3.5 py-3 shadow-[var(--shadow-card)]',
            runtimeStripTone === 'crimson'
              ? 'border-crimson-border/80'
              : runtimeStripTone === 'amber'
                ? 'border-amber-border/80'
                : 'border-border',
          )}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <KpiIconTile icon={RiTerminalBoxLine} tone={runtimeStripTone} />
              <span className="truncate text-[12px] font-medium text-muted-foreground">运行时</span>
            </div>
            <span
              className={cn(
                'font-mono text-[22px] font-bold leading-none tracking-tight tabular-nums',
                runtimeStripTone === 'crimson'
                  ? 'text-crimson-ink'
                  : runtimeStripTone === 'amber'
                    ? 'text-amber-ink'
                    : 'text-foreground',
              )}
            >
              {healthModel.unlinkedCount > 0
                ? `${healthModel.unlinkedCount} !`
                : healthModel.upgradeableCount > 0
                  ? `${healthModel.upgradeableCount} ↑`
                  : `${healthModel.upToDateRuntimes}/${healthModel.totalRuntimes}`}
            </span>
          </div>

          <div className="mt-2.5 flex items-center gap-2">
            {data.runtimes.map((rt) => (
              <RuntimeMiniPip key={rt.id} item={rt} />
            ))}
          </div>
        </div>

        {/* KPI 3: Environment hygiene with 5 segmented progress ticks */}
        <div
          data-slot="watch-station-env_hygiene"
          style={staggerStyle(90)}
          className={cn(
            'larry-board-card-enter flex min-h-[84px] flex-col justify-between rounded-[var(--r-card)] border bg-card px-3.5 py-3 shadow-[var(--shadow-card)]',
            envTone === 'crimson'
              ? 'border-crimson-border/80'
              : envTone === 'amber'
                ? 'border-amber-border/80'
                : 'border-border',
          )}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <KpiIconTile icon={RiShieldCheckLine} tone={envTone} />
              <span className="truncate text-[12px] font-medium text-muted-foreground">环境</span>
            </div>
            <span
              className={cn(
                'font-mono text-[22px] font-bold leading-none tracking-tight tabular-nums',
                envTone === 'crimson'
                  ? 'text-crimson-ink'
                  : envTone === 'amber'
                    ? 'text-amber-ink'
                    : 'text-foreground',
              )}
            >
              {healthModel.alignedHygiene}/{healthModel.totalHygiene}
            </span>
          </div>

          <div className="mt-3.5 flex items-center gap-1.5">
            {healthModel.hygieneDock.map((item, idx) => (
              <MossTooltip key={item.id} content={`${item.tooltipTitle} · ${item.statusText}`}>
                <span
                  aria-label={`${item.tooltipTitle} ${item.statusText}`}
                  style={staggerStyle(120 + idx * 45)}
                  className={cn(
                    'larry-bar-grow motion-reduce:animate-none h-2 flex-1 rounded-full',
                    item.alert
                      ? 'bg-crimson animate-pulse'
                      : item.ok
                        ? 'bg-moss'
                        : 'bg-amber animate-pulse',
                  )}
                />
              </MossTooltip>
            ))}
          </div>
        </div>

        {/* KPI 4: Disk free space with slim dual-segment horizontal capacity bar */}
        <div
          data-slot="watch-station-disk_resource"
          style={staggerStyle(135)}
          className={cn(
            'larry-board-card-enter flex min-h-[84px] flex-col justify-between rounded-[var(--r-card)] border bg-card px-3.5 py-3 shadow-[var(--shadow-card)]',
            diskTone === 'crimson'
              ? 'border-crimson-border/80'
              : diskTone === 'amber'
                ? 'border-amber-border/80'
                : 'border-border',
          )}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <KpiIconTile icon={RiHardDrive2Line} tone={diskTone} />
              <span className="truncate text-[12px] font-medium text-muted-foreground">磁盘</span>
            </div>
            <span
              className={cn(
                'font-mono text-[22px] font-bold leading-none tracking-tight tabular-nums',
                diskTone === 'crimson'
                  ? 'text-crimson-ink'
                  : diskTone === 'amber'
                    ? 'text-amber-ink'
                    : 'text-foreground',
              )}
            >
              {data.disk.avail_gib.toFixed(1)}G
            </span>
          </div>

          <MossTooltip
            content={`已用 ${data.disk.used_pct}% · 可用 ${data.disk.avail_gib.toFixed(1)} GiB / ${data.disk.total_gib.toFixed(1)} GiB`}
          >
            <div
              aria-label={`磁盘已用 ${data.disk.used_pct}%`}
              className="mt-3.5 flex h-2 w-full items-center gap-0.5 overflow-hidden rounded-full bg-surface-stage"
            >
              <span
                style={{
                  width: `${diskUsedPctClamped}%`,
                  backgroundColor: diskMetrics.usedColor,
                  ...staggerStyle(160),
                }}
                className="larry-bar-grow motion-reduce:animate-none h-full rounded-l-full"
              />
              <span
                style={{
                  backgroundColor: diskMetrics.availColor,
                  ...staggerStyle(220),
                }}
                className="larry-bar-grow motion-reduce:animate-none h-full flex-1 rounded-r-full opacity-80"
              />
            </div>
          </MossTooltip>
        </div>
      </section>

      {/* Row 2: 3-Column Visual Board — Health + Disk + Runtimes */}
      <section className="grid grid-cols-1 items-stretch gap-4 xl:grid-cols-12">
        {/* Card 1: Health 180-deg Half Gauge + 5-Icon Brand Status Dock */}
        <div
          data-slot="watch-health-card"
          style={staggerStyle(160)}
          className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] xl:col-span-4"
        >
          <div className="flex items-center gap-2">
            <RiShieldCheckLine
              className="larry-icon-breathe motion-reduce:animate-none size-4 text-moss"
              aria-hidden="true"
            />
            <h2 className="m-0 text-[13.5px] font-semibold text-foreground">健康</h2>
          </div>

          <div className="flex flex-1 flex-col items-center justify-center py-1">
            <ActivityRings
              items={healthModel.rings}
              variant="half"
              palette="cool"
              size={224}
              interactive
              showTicks
              showIndicatorDot
              hoveredIndex={hoveredHealthRing}
              onHoverIndexChange={setHoveredHealthRing}
              centerReadout={{
                value: `${healthModel.overallHealthPct}%`,
                label: '健康',
              }}
              ariaLabel={`系统健康度 ${healthModel.overallHealthPct}%`}
            />

            <div className="mt-2.5 flex flex-wrap items-center justify-center gap-x-3 gap-y-1">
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

          {/* 5 equal-width squircle brand status tiles in one clean row */}
          <div className="grid grid-cols-5 gap-2 border-t border-border/60 pt-3.5">
            {healthModel.hygieneDock.map((item) => {
              const itemTone: VisualTone = item.alert ? 'crimson' : item.ok ? 'moss' : 'amber'
              return (
                <MossTooltip key={item.id} content={`${item.tooltipTitle} · ${item.statusText}`}>
                  <div
                    aria-label={`${item.tooltipTitle} ${item.statusText}`}
                    className={cn(
                      'relative flex flex-col items-center justify-center gap-1.5 rounded-[10px] border px-1 py-2 transition-colors',
                      item.alert
                        ? 'border-crimson-border/80 bg-crimson-soft/35'
                        : item.ok
                          ? 'border-border/75 bg-surface-stage/55'
                          : 'border-amber-border/80 bg-amber-soft/35',
                    )}
                  >
                    <LiveStatusDot
                      tone={itemTone}
                      size="xs"
                      pulse={!item.ok}
                      ringClass="ring-surface-stage"
                      className="absolute top-1.5 right-1.5"
                    />
                    <HygieneDockGlyph kind={item.kind} />
                    <span className="max-w-full truncate text-[10.5px] font-medium leading-none text-muted-foreground">
                      {item.caption}
                    </span>
                  </div>
                </MossTooltip>
              )
            })}
          </div>
        </div>

        {/* Card 2: Disk Capacity DonutChart + Compact 2-Tile Visual Metric Pair */}
        <div
          style={staggerStyle(210)}
          className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] xl:col-span-4"
        >
          <div className="flex items-center gap-2">
            <RiHardDrive2Line className="size-4 text-indigo" aria-hidden="true" />
            <h2 className="m-0 text-[13.5px] font-semibold text-foreground">磁盘</h2>
          </div>

          <div className="flex flex-1 items-center justify-center">
            <DonutChart
              data={diskMetrics.slices}
              centerLabel="可用"
              centerValue={`${data.disk.avail_gib.toFixed(1)}G`}
              centerSub={`${diskMetrics.availPct}%`}
              formatValue={formatGibValue}
              height={196}
              className="w-full border-0 bg-transparent p-0 shadow-none hover:border-transparent [&>div]:grid-cols-1 [&>div>ul]:hidden"
            />
          </div>

          <div className="grid grid-cols-2 gap-2.5 border-t border-border/60 pt-3.5">
            <div className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage/70 px-3 py-2 text-[11.5px]">
              <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                <span
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: diskMetrics.usedColor }}
                  aria-hidden="true"
                />
                <span>已用</span>
              </span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {diskMetrics.usedGib.toFixed(1)}G
              </span>
            </div>
            <div className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage/70 px-3 py-2 text-[11.5px]">
              <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                <span
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: diskMetrics.availColor }}
                  aria-hidden="true"
                />
                <span>可用</span>
              </span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {diskMetrics.availGib.toFixed(1)}G
              </span>
            </div>
          </div>
        </div>

        {/* Card 3: Runtimes Compact 2x2 Brand-Icon Grid */}
        <div
          style={staggerStyle(260)}
          className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] xl:col-span-4"
        >
          <div className="flex items-center gap-2">
            <RiCpuLine className="size-4 text-primary" aria-hidden="true" />
            <h2 className="m-0 text-[13.5px] font-semibold text-foreground">运行时</h2>
          </div>

          <div className="grid flex-1 grid-cols-2 auto-rows-fr gap-2.5">
            {data.runtimes.map((item: RuntimeItem) => {
              const tone = runtimeTone(item)
              const shortName = runtimeShortLabel(item)
              const needsUpgrade = item.update_available || item.unlinked_sessions > 0
              const canUpgrade = (item.id === 'claude' || item.id === 'agy') && needsUpgrade
              const itemCooldown =
                item.id === 'claude'
                  ? upgradeClaudeCooldown
                  : item.id === 'agy'
                    ? upgradeAgyCooldown
                    : null
              const isDispatching = dispatchingTarget === item.id || dispatchingTarget === 'all'
              const versionDiff =
                item.update_available && item.version && item.latest_version
                  ? formatCompactVersionDiff(item.version, item.latest_version)
                  : null
              const versionTooltip = versionDiff
                ? `${shortName} · ${versionDiff.full}`
                : `${shortName} · ${item.version ?? '未安装'}`

              return (
                <div
                  key={item.id}
                  data-slot={`watch-runtime-tile-${item.id}`}
                  className={cn(
                    'flex flex-col justify-between rounded-[var(--r-control)] border p-3.5 transition-colors',
                    tone === 'crimson'
                      ? 'border-crimson-border/80 bg-crimson-soft/30'
                      : needsUpgrade
                        ? 'larry-alert-glow border-amber-border/75 bg-amber-soft/25'
                        : 'border-border/80 bg-surface-stage/45',
                  )}
                >
                  <div className="flex items-start justify-between gap-2">
                    <RuntimeBrandTile item={item} />

                    {canUpgrade && itemCooldown && (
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
                            <span className="inline-flex">
                              <button
                                type="button"
                                data-slot={`watch-upgrade-${item.id}-btn`}
                                aria-label={`升级 ${shortName}`}
                                disabled={isDispatching || itemCooldown.active || isFrozen}
                                className="inline-flex h-6.5 cursor-pointer items-center justify-center gap-0.5 rounded-full border border-amber-border bg-amber-soft px-2 text-[11px] font-semibold text-amber-ink transition-colors hover:bg-amber hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
                              >
                                {isDispatching ? (
                                  <RiLoader4Line
                                    className="size-3 shrink-0 animate-spin"
                                    aria-hidden="true"
                                  />
                                ) : (
                                  <RiArrowUpLine
                                    className="size-3 shrink-0"
                                    aria-hidden="true"
                                  />
                                )}
                                <span className="whitespace-nowrap font-mono tabular-nums">
                                  {isDispatching
                                    ? '中…'
                                    : itemCooldown.active
                                      ? `${itemCooldown.remainingSec}s`
                                      : '升级'}
                                </span>
                              </button>
                            </span>
                          </MossTooltip>
                        }
                      />
                    )}
                  </div>

                  <div className="mt-3 min-w-0">
                    <div className="truncate text-[13px] font-semibold text-foreground">
                      {shortName}
                    </div>
                    <MossTooltip content={versionTooltip}>
                      <div className="mt-0.5 truncate font-mono text-[11px] leading-tight tabular-nums">
                        {versionDiff ? (
                          <span className="font-semibold text-amber-ink">
                            {versionDiff.display}
                          </span>
                        ) : (
                          <span className="text-muted-foreground">
                            {item.version ?? '未安装'}
                          </span>
                        )}
                      </div>
                    </MossTooltip>
                  </div>
                </div>
              )
            })}
          </div>
        </div>
      </section>
    </div>
  )
}
