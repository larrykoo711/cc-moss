import {
  RiArrowUpCircleLine,
  RiCheckLine,
  RiCpuLine,
  RiErrorWarningLine,
  RiHardDrive2Line,
  RiPulseLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
  RiTimeLine,
  RiToolsLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { toast } from 'sonner'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useDashboardRefresh } from '../../components/larry-ui'
import { api } from '../../lib/api'
import type { RuntimeItem, RuntimeWatchResponse, WatchModuleStatus } from '../../lib/types'

interface WatchPageProps {
  botName: string
  onAlertCountChange?: (count: number) => void
}

function statusPillClasses(status: string): string {
  if (status === 'alert' || status === 'unlinked_sessions' || status === 'missing' || status === 'urgent') {
    return 'border-crimson/35 bg-crimson/10 text-crimson'
  }
  if (status === 'warn' || status === 'update_available' || status === 'outdated_sessions') {
    return 'border-amber/35 bg-amber/10 text-amber'
  }
  if (status === 'idle') {
    return 'border-border bg-muted text-muted-foreground'
  }
  return 'border-moss/30 bg-moss/10 text-moss'
}

function statusDotClasses(status: string): string {
  if (status === 'alert' || status === 'unlinked_sessions' || status === 'missing' || status === 'urgent') {
    return 'bg-crimson'
  }
  if (status === 'warn' || status === 'update_available' || status === 'outdated_sessions') {
    return 'bg-amber'
  }
  if (status === 'idle') {
    return 'bg-muted-foreground/50'
  }
  return 'bg-moss'
}

function formatShortTime(iso?: string | null): string {
  if (!iso) return '未记录'
  return iso.replace('T', ' ').slice(0, 19)
}

function policyLabel(mode: string): string {
  if (mode === 'window') return '维护窗半自动（0 忙碌 & 0 内存 cron）'
  if (mode === 'off') return '仅手动升级'
  return '主动检测 + Slack 确认'
}

function WatchCard({ mod }: { mod: WatchModuleStatus }) {
  const Icon =
    mod.id === 'session_lifecycle'
      ? RiPulseLine
      : mod.id === 'runtime_binary'
        ? RiTerminalBoxLine
        : mod.id === 'env_hygiene'
          ? RiShieldCheckLine
          : mod.id === 'disk_resource'
            ? RiHardDrive2Line
            : RiSparkling2Line

  return (
    <div className="flex flex-col justify-between gap-2.5 rounded-[var(--r-card)] border border-border bg-card p-4 transition-colors hover:border-border-control">
      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <div className="flex size-8 shrink-0 items-center justify-center rounded-[var(--r-control)] border border-border bg-surface-stage text-foreground">
            <Icon className="size-4" aria-hidden="true" />
          </div>
          <div className="min-w-0">
            <div className="truncate text-[13px] font-semibold text-foreground">{mod.label}</div>
            <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
              <RiTimeLine className="size-3 shrink-0" aria-hidden="true" />
              <span className="font-mono">{mod.cadence}</span>
            </div>
          </div>
        </div>
        <span
          className={[
            'inline-flex shrink-0 items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium',
            statusPillClasses(mod.status),
          ].join(' ')}
        >
          <span className={['size-1.5 rounded-full', statusDotClasses(mod.status)].join(' ')} />
          {mod.status === 'ok'
            ? '正常'
            : mod.status === 'warn'
              ? '需关注'
              : mod.status === 'alert'
                ? '告警'
                : '待机'}
        </span>
      </div>

      <p className="m-0 text-[12.5px] leading-relaxed text-foreground">{mod.summary}</p>
      {mod.detail && <p className="m-0 text-[11.5px] leading-snug text-muted-foreground">{mod.detail}</p>}

      <div className="flex items-center justify-between border-t border-border/60 pt-2 text-[11px] text-muted-foreground">
        <span>0-Token 确定性巡检</span>
        <span className="font-mono tabular-nums">{formatShortTime(mod.last_run_at)}</span>
      </div>
    </div>
  )
}

function RuntimeCard({
  item,
  dispatching,
  onDispatchUpgrade,
}: {
  item: RuntimeItem
  dispatching: boolean
  onDispatchUpgrade: (target: 'claude' | 'agy') => void
}) {
  const canDispatch = item.id === 'claude' || item.id === 'agy'
  return (
    <div className="flex flex-col justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card p-4 transition-colors hover:border-border-control">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="text-[14px] font-semibold text-foreground">{item.label}</span>
            {item.codesign_ok === true && (
              <span className="inline-flex items-center gap-0.5 rounded-full border border-moss/30 bg-moss/10 px-1.5 py-0.5 text-[10px] font-medium text-moss">
                <RiCheckLine className="size-3" aria-hidden="true" />
                签名正常
              </span>
            )}
            {item.codesign_ok === false && (
              <span className="inline-flex items-center gap-0.5 rounded-full border border-crimson/35 bg-crimson/10 px-1.5 py-0.5 text-[10px] font-medium text-crimson">
                <RiErrorWarningLine className="size-3" aria-hidden="true" />
                签名异常
              </span>
            )}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-2 font-mono text-[12px] text-muted-foreground">
            <span className="text-foreground">{item.version ?? '未安装'}</span>
            {item.latest_version && item.latest_version !== item.version && (
              <span className="rounded bg-amber/15 px-1.5 py-0.5 text-[11px] font-medium text-amber">
                最新 {item.latest_version}
              </span>
            )}
          </div>
        </div>
        <span
          className={[
            'inline-flex shrink-0 items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium',
            statusPillClasses(item.status),
          ].join(' ')}
        >
          <span className={['size-1.5 rounded-full', statusDotClasses(item.status)].join(' ')} />
          {item.status_label}
        </span>
      </div>

      {item.path && (
        <div
          className="truncate rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-1.5 font-mono text-[11px] text-muted-foreground"
          title={item.path}
        >
          {item.path}
        </div>
      )}

      {(item.stale_sessions > 0 || item.unlinked_sessions > 0 || item.cron_protected_sessions > 0) && (
        <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
          {item.unlinked_sessions > 0 && (
            <span className="rounded-full border border-crimson/35 bg-crimson/10 px-2 py-0.5 font-medium text-crimson">
              已删除二进制 {item.unlinked_sessions}
            </span>
          )}
          {item.stale_sessions > 0 && (
            <span className="rounded-full border border-amber/35 bg-amber/10 px-2 py-0.5 font-medium text-amber">
              旧版会话 {item.stale_sessions}
            </span>
          )}
          {item.cron_protected_sessions > 0 && (
            <span className="rounded-full border border-border bg-muted px-2 py-0.5 text-muted-foreground">
              内存 cron 保护 {item.cron_protected_sessions}
            </span>
          )}
        </div>
      )}

      {item.repair_hint && (
        <p className="m-0 text-[12px] leading-relaxed text-muted-foreground">{item.repair_hint}</p>
      )}

      {canDispatch && (
        <div className="flex items-center justify-end border-t border-border/60 pt-2.5">
          <button
            type="button"
            disabled={dispatching}
            onClick={() => onDispatchUpgrade(item.id as 'claude' | 'agy')}
            className={[
              'inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-[11.5px] font-medium transition-colors disabled:opacity-50',
              item.update_available || item.unlinked_sessions > 0
                ? 'border-brand/40 bg-brand/10 text-brand hover:bg-brand/15'
                : 'border-border bg-surface-stage text-foreground hover:border-border-control',
            ].join(' ')}
          >
            <RiArrowUpCircleLine className="size-3.5" aria-hidden="true" />
            <span>派发 %runtime-upgrade {item.id}</span>
          </button>
        </div>
      )}
    </div>
  )
}

export function WatchPage({ botName, onAlertCountChange }: WatchPageProps) {
  const [data, setData] = useState<RuntimeWatchResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [checking, setChecking] = useState(false)
  const [reconciling, setReconciling] = useState(false)
  const [dispatching, setDispatching] = useState(false)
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

  useDashboardRefresh(() => loadWatch(true))

  const handleCheckUpdates = useCallback(async () => {
    setChecking(true)
    try {
      const res = await api.checkRuntimeWatch()
      setData(res)
      onAlertCountChange?.(res.alert_count)
      toast.success(res.message ?? '已完成上游版本与环境复检')
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '检查更新失败')
    } finally {
      setChecking(false)
    }
  }, [onAlertCountChange])

  const handleReconcile = useCallback(async () => {
    setReconciling(true)
    try {
      const res = await api.reconcileRuntimeEnv()
      toast.success(res.message)
      await loadWatch(true)
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '环境对账失败')
    } finally {
      setReconciling(false)
    }
  }, [loadWatch])

  const handleDispatchUpgrade = useCallback(
    async (target: 'all' | 'claude' | 'agy' = 'all') => {
      setDispatching(true)
      try {
        const res = await api.dispatchRuntimeUpgrade(target)
        toast.success(res.message || `已向 ${botName} 派发 ${res.command}`)
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '派发升级指令失败')
      } finally {
        setDispatching(false)
      }
    },
    [botName],
  )

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        <button
          type="button"
          disabled={checking}
          onClick={() => void handleCheckUpdates()}
          className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-2.5 text-[12px] font-medium text-foreground transition-colors hover:border-border-control disabled:opacity-50"
        >
          <RiRefreshLine
            className={['size-3.5 text-muted-foreground', checking ? 'animate-spin' : ''].join(' ')}
            aria-hidden="true"
          />
          <span>检查更新</span>
        </button>
        <button
          type="button"
          disabled={reconciling}
          onClick={() => void handleReconcile()}
          className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-2.5 text-[12px] font-medium text-foreground transition-colors hover:border-border-control disabled:opacity-50"
        >
          <RiToolsLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>一键对账</span>
        </button>
        <button
          type="button"
          disabled={dispatching}
          onClick={() => void handleDispatchUpgrade('all')}
          className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-brand/40 bg-brand/10 px-2.5 text-[12px] font-medium text-brand transition-colors hover:bg-brand/15 disabled:opacity-50"
        >
          <RiArrowUpCircleLine className="size-3.5" aria-hidden="true" />
          <span>派发升级</span>
        </button>
      </div>
    ),
    [checking, reconciling, dispatching, handleCheckUpdates, handleReconcile, handleDispatchUpgrade],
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
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-4">
        {[0, 1, 2, 3].map((k) => (
          <div
            key={k}
            className="h-36 animate-pulse rounded-[var(--r-card)] border border-border bg-card"
          />
        ))}
      </div>
    )
  }

  if (error && !data) {
    return (
      <div className="rounded-[var(--r-card)] border border-crimson/35 bg-crimson/5 p-5 text-[13px] text-crimson">
        {error}
      </div>
    )
  }

  if (!data) return null

  return (
    <div className="flex flex-col gap-6 pb-8">
      {/* Governance Strategy Banner */}
      <section className="flex flex-wrap items-center justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card px-4 py-3">
        <div className="flex flex-wrap items-center gap-3">
          <div className="flex size-9 items-center justify-center rounded-[var(--r-control)] border border-border bg-surface-stage text-brand">
            <RiCpuLine className="size-4.5" aria-hidden="true" />
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2 text-[13.5px] font-semibold text-foreground">
              <span>运行时版本治理与 5-Watch 巡检总线</span>
              <span className="rounded-full border border-border bg-surface-stage px-2 py-0.5 text-[11px] font-medium text-muted-foreground">
                {policyLabel(data.auto_upgrade)}
              </span>
            </div>
            <div className="mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[12px] text-muted-foreground">
              <span>维护窗：{data.maintenance_window ?? '未配置'}</span>
              <span>·</span>
              <span>仅在 0 忙碌会话 &amp; 0 会话内存 cron 时触发自动升级（持久化 moss cron 不阻塞）</span>
              <span>·</span>
              <span>上次上游核查：{formatShortTime(data.checked_at)}</span>
            </div>
          </div>
        </div>
        <span
          className={[
            'inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[12px] font-medium',
            data.alert_count > 0
              ? 'border-amber/35 bg-amber/10 text-amber'
              : 'border-moss/30 bg-moss/10 text-moss',
          ].join(' ')}
        >
          <span
            className={[
              'size-1.5 rounded-full',
              data.alert_count > 0 ? 'bg-amber' : 'bg-moss',
            ].join(' ')}
          />
          {data.alert_count > 0 ? `${data.alert_count} 项巡检待关注` : '全链路巡检绿灯'}
        </span>
      </section>

      {/* Runtime Inventory */}
      <section className="flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <h2 className="m-0 text-[13px] font-semibold uppercase tracking-wide text-muted-foreground">
            本机运行时版本与二进制健康（{data.runtimes.length}）
          </h2>
          <span className="text-[11.5px] text-muted-foreground">
            支持 CLI <code className="font-mono">cc-moss runtime check / upgrade</code> 与 Slack{' '}
            <code className="font-mono">%runtime-upgrade</code>
          </span>
        </div>
        <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2 xl:grid-cols-4">
          {data.runtimes.map((item) => (
            <RuntimeCard
              key={item.id}
              item={item}
              dispatching={dispatching}
              onDispatchUpgrade={(t) => void handleDispatchUpgrade(t)}
            />
          ))}
        </div>
      </section>

      {/* 5-Watch Patrol Bus */}
      <section className="flex flex-col gap-3">
        <h2 className="m-0 text-[13px] font-semibold uppercase tracking-wide text-muted-foreground">
          Moss 后台 5-Watch 0-Token 巡检总线
        </h2>
        <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2 xl:grid-cols-3">
          {data.watches.map((mod) => (
            <WatchCard key={mod.id} mod={mod} />
          ))}
        </div>
      </section>

      {/* Disk + Env Hygiene Detail Row */}
      <section className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <div className="flex flex-col gap-3 rounded-[var(--r-card)] border border-border bg-card p-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-[13.5px] font-semibold text-foreground">
              <RiHardDrive2Line className="size-4 text-muted-foreground" aria-hidden="true" />
              <span>磁盘空间与缓存预警</span>
            </div>
            <span
              className={[
                'rounded-full border px-2 py-0.5 text-[11px] font-medium',
                statusPillClasses(data.disk.level),
              ].join(' ')}
            >
              剩余 {data.disk.avail_gib.toFixed(1)} GiB
            </span>
          </div>
          <div className="h-2.5 w-full overflow-hidden rounded-full bg-surface-stage">
            <div
              className={[
                'h-full rounded-full transition-[width] duration-300',
                data.disk.level === 'urgent'
                  ? 'bg-crimson'
                  : data.disk.level === 'warn'
                    ? 'bg-amber'
                    : 'bg-moss',
              ].join(' ')}
              style={{ width: `${Math.min(100, Math.max(4, data.disk.used_pct))}%` }}
            />
          </div>
          <p className="m-0 text-[12.5px] text-foreground">{data.disk.summary}</p>
          {data.disk.hint && (
            <p className="m-0 text-[12px] text-muted-foreground">{data.disk.hint}</p>
          )}
        </div>

        <div className="flex flex-col gap-3 rounded-[var(--r-card)] border border-border bg-card p-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-[13.5px] font-semibold text-foreground">
              <RiShieldCheckLine className="size-4 text-muted-foreground" aria-hidden="true" />
              <span>环境卫生与权限对账</span>
            </div>
            <span
              className={[
                'rounded-full border px-2 py-0.5 text-[11px] font-medium',
                statusPillClasses(data.hygiene.status),
              ].join(' ')}
            >
              {data.hygiene.issues.length === 0
                ? '全部对齐'
                : `${data.hygiene.issues.length} 项待修复`}
            </span>
          </div>
          <div className="grid grid-cols-2 gap-2 text-[12px]">
            <div className="rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-2">
              <div className="text-[11px] text-muted-foreground">Claude Hooks</div>
              <div className="mt-0.5 font-mono text-foreground">{data.hygiene.claude_hooks}</div>
            </div>
            <div className="rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-2">
              <div className="text-[11px] text-muted-foreground">AGY Hooks</div>
              <div className="mt-0.5 font-mono text-foreground">{data.hygiene.agy_hooks}</div>
            </div>
            <div className="rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-2">
              <div className="text-[11px] text-muted-foreground">单源 Toolkit</div>
              <div className="mt-0.5 text-foreground">{data.hygiene.toolkit_detail}</div>
            </div>
            <div className="rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-2">
              <div className="text-[11px] text-muted-foreground">~/Documents TCC</div>
              <div className="mt-0.5 text-foreground">{data.hygiene.tcc_detail}</div>
            </div>
          </div>
          {data.hygiene.issues.length > 0 && (
            <ul className="m-0 list-disc space-y-1 pl-4 text-[12px] text-amber">
              {data.hygiene.issues.map((issue) => (
                <li key={issue}>{issue}</li>
              ))}
            </ul>
          )}
        </div>
      </section>
    </div>
  )
}
