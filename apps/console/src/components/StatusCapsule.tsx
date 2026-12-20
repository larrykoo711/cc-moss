import {
  RiArrowRightSLine,
  RiChatPrivateLine,
  RiEqualizerLine,
  RiErrorWarningFill,
  RiFileCheckLine,
  RiGlobalLine,
  RiHeartPulseLine,
  RiKanbanView2,
  RiLoader4Line,
  RiMoonClearFill,
  RiMoonClearLine,
  RiNodeTree,
  RiPulseLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiShieldFlashLine,
  RiSlackLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
  RiTimeLine,
  RiWifiOffLine,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { formatLiveCountdown, isQuotaHibernating } from '../lib/agyQuota'
import { filterSignalsByCapabilities } from '../lib/capabilities'
import { formatClockTime } from '../lib/format'
import type { MossSseStatus, OverviewResponse, SignalHealth } from '../lib/types'
import { useCapabilities } from './CapabilitiesContext'
import { useNetworkFreeze } from './NetworkContext'
import { MossTooltip, StatusPill, type StatusPillTone } from './larry-ui'

export interface StatusCapsuleProps {
  botName: string
  overview: OverviewResponse | null
  sseStatus: MossSseStatus
  slackPendingCount: number
  stepUpSec: number | null
  port: number
  loading?: boolean
  onRefresh: () => void
  onOpenSwitches: () => void
  onNavigate: (href: string) => void
}

const SSE_META: Record<
  MossSseStatus,
  { label: string; tone: StatusPillTone; pulse: boolean }
> = {
  connected: { label: 'SSE 实时', tone: 'moss', pulse: true },
  reconnecting: { label: '重连中', tone: 'amber', pulse: true },
  offline: { label: '已离线', tone: 'crimson', pulse: false },
  demo: { label: '演示数据', tone: 'neutral', pulse: false },
}

function formatClock(iso?: string): string {
  return formatClockTime(iso, { seconds: false, emptyFallback: '—' })
}

function stationMiniIcon(id: string): ReactNode {
  if (id === 'slack') return <RiSlackLine className="size-3.5" aria-hidden="true" />
  if (id === 'mesh') return <RiNodeTree className="size-3.5" aria-hidden="true" />
  if (id === 'plane-a') return <RiSparkling2Line className="size-3.5" aria-hidden="true" />
  if (id === 'plane-b') return <RiChatPrivateLine className="size-3.5" aria-hidden="true" />
  if (id === 'plane-c') return <RiTerminalBoxLine className="size-3.5" aria-hidden="true" />
  return <RiPulseLine className="size-3.5" aria-hidden="true" />
}

function stationToneClass(health: SignalHealth): string {
  if (health === 'err') return 'border-crimson-border bg-crimson-soft text-crimson-ink'
  if (health === 'warn') return 'border-amber-border bg-amber-soft text-amber-ink'
  if (health === 'off') return 'border-border bg-surface-stage text-subtle opacity-65'
  return 'border-moss-border/70 bg-moss-soft/80 text-moss-ink'
}

/**
 * Icon-first Global Header Status Capsule (visible across every route).
 * - Guards `onOpenAutoFocus` on Popover.Content so opening NEVER auto-focuses the
 *   refresh button or flashes its tooltip without pointer hover.
 * - Compact metric tiles replace multi-line verbose prose inside the popover.
 */
export function StatusCapsule({
  botName,
  overview,
  sseStatus,
  slackPendingCount,
  stepUpSec,
  port,
  loading = false,
  onRefresh,
  onOpenSwitches,
  onNavigate,
}: Readonly<StatusCapsuleProps>) {
  const [open, setOpen] = useState(false)
  const contentRef = useRef<HTMLDivElement>(null)
  const caps = useCapabilities()
  const network = useNetworkFreeze()
  const quotaHibernation = overview?.quota_hibernation ?? null
  const isQuotaSleeping = !network.isFrozen && isQuotaHibernating(quotaHibernation)
  const [nowMs, setNowMs] = useState(() => Date.now())

  useEffect(() => {
    if (!isQuotaSleeping) return
    setNowMs(Date.now())
    const timer = window.setInterval(() => {
      setNowMs(Date.now())
    }, 1000)
    return () => window.clearInterval(timer)
  }, [isQuotaSleeping])

  const quotaWakeCountdown = isQuotaSleeping
    ? formatLiveCountdown(quotaHibernation?.earliest_reset_at_ms, nowMs)
    : null

  const rawSignals = overview?.signals ?? []
  const signals = filterSignalsByCapabilities(rawSignals, caps)
  const activeSignals = signals.filter((s) => s.health !== 'off')
  const okSignals = activeSignals.filter((s) => s.health === 'ok').length
  const totalSignals = activeSignals.length || signals.length || (caps.host_mode ? 5 : 1)
  const slackEnabled = caps.slack_enabled && overview?.slack_enabled !== false
  const effectiveSlackPending = slackEnabled ? slackPendingCount : 0
  const effectiveStepUpSec = slackEnabled ? stepUpSec : null
  const doingCount = overview?.kpis.todos_doing.value ?? 0
  const activeSessionsCount = overview?.kpis.active_clones.value ?? 0
  const deliverablesToday = overview?.hubs.deliverables_today ?? 0

  const hasFilteredErr = activeSignals.some((s) => s.health === 'err')
  const hasFilteredWarn = activeSignals.some((s) => s.health === 'warn')
  const verdictLevel = hasFilteredErr
    ? 'critical'
    : hasFilteredWarn
      ? 'warn'
      : caps.host_mode && slackEnabled
        ? (overview?.verdict.level ?? 'ok')
        : 'ok'
  const isNetworkOffline = network.isOffline
  const isNetworkRecovering = network.isRecovering || network.isSettling
  const isCritical = !network.isFrozen && (sseStatus === 'offline' || verdictLevel === 'critical')
  const isReconnecting = !isCritical && !network.isFrozen && sseStatus === 'reconnecting'
  const isPending =
    !isCritical && !isReconnecting && !network.isFrozen && effectiveSlackPending > 0
  const isWarn = !isCritical && (isReconnecting || isPending || verdictLevel === 'warn')

  const capsuleToneClass = isNetworkOffline
    ? 'border-amber-border bg-amber-soft text-amber-ink hover:border-amber'
    : isNetworkRecovering
      ? 'border-indigo-border bg-indigo-soft text-indigo-ink hover:border-indigo'
      : isQuotaSleeping
        ? 'border-indigo-border bg-indigo-soft text-indigo-ink hover:border-indigo'
        : isCritical
          ? 'border-crimson-border bg-crimson-soft text-crimson-ink hover:border-crimson'
          : isWarn
            ? 'border-amber-border bg-amber-soft text-amber-ink hover:border-amber'
            : 'border-moss-border/75 bg-moss-soft/85 text-moss-ink hover:border-moss-border hover:bg-moss-soft'

  const dotColor = isNetworkOffline
    ? 'var(--amber)'
    : isNetworkRecovering || isQuotaSleeping
      ? 'var(--indigo)'
      : isCritical
        ? 'var(--crimson)'
        : isWarn
          ? 'var(--amber)'
          : 'var(--moss)'

  const shouldPulse =
    isNetworkRecovering ||
    isQuotaSleeping ||
    sseStatus === 'connected' ||
    sseStatus === 'reconnecting' ||
    isPending

  const sseMeta = SSE_META[sseStatus]
  const networkPillLabel =
    network.phase === 'daemon_unreachable'
      ? '服务离线'
      : network.phase === 'offline_hibernating'
        ? '离线休眠'
        : network.isRecovering
          ? '恢复中'
          : network.isSettling
            ? `冷却 ${Math.max(1, network.countdownSecs)}s`
            : null

  const tooltipSummary = isNetworkOffline
    ? network.phase === 'daemon_unreachable'
      ? `本地守护进程暂不可达${network.offlineDurationText ? ` · 已持续 ${network.offlineDurationText}` : ''} · 写操作已冻结`
      : `网络离线休眠中${network.offlineDurationText ? ` · 已离线 ${network.offlineDurationText}` : ''} · 写操作已冻结`
    : network.isRecovering
      ? '网络已恢复 · 正在自动恢复与重连，操作暂时冻结'
      : network.isSettling
        ? `网络刚恢复 · 冷却保护中（${Math.max(1, network.countdownSecs)}s）`
        : isQuotaSleeping
          ? `${botName} 额度休眠中 · 预计苏醒 ${quotaWakeCountdown ?? '等待中'}`
          : isCritical
            ? `${botName} 异常 · 点击排查`
            : isReconnecting
              ? `${botName} 实时通道重连中…`
              : isPending
                ? `${effectiveSlackPending} 项待 Slack Owner 批复${effectiveStepUpSec ? ` · 剩 ${effectiveStepUpSec}s` : ''}`
                : `${botName} 正常 · 线路 ${okSignals}/${totalSignals} · ${sseMeta.label}`

  return (
    <PopoverPrimitive.Root open={open} onOpenChange={setOpen}>
      <PopoverPrimitive.Trigger asChild>
        <MossTooltip side="bottom" align="end" content={tooltipSummary} disabled={open}>
          <button
            type="button"
            data-slot="global-status-capsule"
            aria-label={tooltipSummary}
            className={[
              'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-full border px-2 text-xs font-semibold transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100 sm:px-2.5',
              capsuleToneClass,
            ].join(' ')}
          >
            {isNetworkOffline ? (
              <RiWifiOffLine className="size-3.5 shrink-0" aria-hidden="true" />
            ) : isNetworkRecovering ? (
              <span
                aria-hidden="true"
                className="dot-live"
                style={{ backgroundColor: dotColor }}
              />
            ) : isQuotaSleeping ? (
              <RiMoonClearLine className="size-3.5 shrink-0" aria-hidden="true" />
            ) : isCritical ? (
              <RiErrorWarningFill className="size-3.5 shrink-0" aria-hidden="true" />
            ) : isReconnecting ? (
              <RiLoader4Line className="size-3.5 shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            ) : isPending ? (
              <RiShieldFlashLine className="size-3.5 shrink-0" aria-hidden="true" />
            ) : (
              <>
                <span
                  aria-hidden="true"
                  className={shouldPulse ? 'dot-live' : 'inline-block size-[7px] shrink-0 rounded-full'}
                  style={{ backgroundColor: dotColor }}
                />
                <RiHeartPulseLine className="hidden size-3.5 shrink-0 sm:inline-block" aria-hidden="true" />
              </>
            )}

            {networkPillLabel ? (
              <span className="whitespace-nowrap font-mono text-xs tabular-nums">
                {networkPillLabel}
              </span>
            ) : isQuotaSleeping ? (
              <span className="inline-flex items-center gap-1 whitespace-nowrap font-mono text-xs tabular-nums">
                <span>休眠中</span>
                {quotaWakeCountdown && (
                  <span className="hidden text-xs opacity-85 sm:inline">
                    · {quotaWakeCountdown}
                  </span>
                )}
              </span>
            ) : isCritical ? (
              <span className="whitespace-nowrap">异常</span>
            ) : isReconnecting ? (
              <span className="whitespace-nowrap">重连</span>
            ) : isPending ? (
              <span className="inline-flex items-center gap-1 font-mono tabular-nums">
                <span>{effectiveSlackPending}</span>
                {effectiveStepUpSec !== null && effectiveStepUpSec > 0 && (
                  <span className="hidden text-xs opacity-80 sm:inline">· {effectiveStepUpSec}s</span>
                )}
              </span>
            ) : (
              <span className="font-mono text-xs tabular-nums">
                {okSignals}/{totalSignals}
              </span>
            )}
          </button>
        </MossTooltip>
      </PopoverPrimitive.Trigger>

      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          ref={contentRef}
          tabIndex={-1}
          onOpenAutoFocus={(e) => {
            e.preventDefault()
            contentRef.current?.focus({ preventScroll: true })
          }}
          align="end"
          sideOffset={8}
          className="console-popover-surface z-50 max-h-[calc(100dvh-5rem)] w-76 overflow-y-auto overscroll-contain rounded-[var(--r-panel)] border border-border bg-popover p-3.5 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
        >
          {/* Top Row: Identity + SSE Pill + Refresh */}
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <span
                aria-hidden="true"
                className={shouldPulse ? 'dot-live' : 'inline-block size-2 shrink-0 rounded-full'}
                style={{ backgroundColor: dotColor }}
              />
              <span className="truncate font-brand text-[13.5px] font-bold text-foreground">
                {botName}
              </span>
            </div>
            <div className="flex shrink-0 items-center gap-1.5">
              {networkPillLabel ? (
                <StatusPill
                  tone={isNetworkOffline ? 'amber' : 'indigo'}
                  size="xs"
                  dot
                  pulse={isNetworkRecovering}
                >
                  {networkPillLabel}
                </StatusPill>
              ) : isQuotaSleeping ? (
                <StatusPill tone="indigo" size="xs" dot pulse>
                  休眠中
                </StatusPill>
              ) : (
                <StatusPill tone={sseMeta.tone} size="xs" dot pulse={sseMeta.pulse}>
                  {sseMeta.label}
                </StatusPill>
              )}
              <MossTooltip side="bottom" content="刷新状态">
                <button
                  type="button"
                  aria-label="刷新运行状态"
                  onClick={onRefresh}
                  className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border border-border bg-card-soft text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiRefreshLine
                    className={['size-3.5', loading && 'animate-spin motion-reduce:animate-none'].filter(Boolean).join(' ')}
                    aria-hidden="true"
                  />
                </button>
              </MossTooltip>
            </div>
          </div>

          {/* Visual Station Icon Strip */}
          {signals.length > 0 && (
            <div
              className="mt-3 grid gap-1.5"
              style={{ gridTemplateColumns: `repeat(${Math.min(5, signals.length)}, minmax(0, 1fr))` }}
            >
              {signals.map((sig) => (
                <MossTooltip
                  key={sig.id}
                  side="top"
                  content={`${sig.name} · ${sig.summary}`}
                >
                  <div
                    className={[
                      'flex h-8 items-center justify-center rounded-[var(--r-control-sm)] border transition-colors',
                      stationToneClass(sig.health),
                    ].join(' ')}
                  >
                    {stationMiniIcon(sig.id)}
                  </div>
                </MossTooltip>
              ))}
            </div>
          )}

          {/* Quota Hibernation Strip inside Popover */}
          {isQuotaSleeping && quotaHibernation && (
            <div
              data-slot="status-capsule-hibernate"
              className="mt-2.5 flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-indigo-border/80 bg-indigo-soft/80 px-2.5 py-2 text-xs text-indigo-ink"
            >
              <span className="inline-flex min-w-0 items-center gap-1.5 font-semibold">
                <RiMoonClearFill className="size-3.5 shrink-0" aria-hidden="true" />
                <span className="truncate">预计苏醒</span>
              </span>
              <span className="shrink-0 font-mono text-xs font-bold text-foreground tabular-nums">
                {quotaWakeCountdown}
              </span>
            </div>
          )}

          {/* Compact Metric Strip (adapts cleanly to host vs steward capabilities) */}
          {caps.host_mode ? (
            <div className="mt-2.5 grid grid-cols-3 gap-1.5">
              <div className="flex flex-col items-center justify-center rounded-[var(--r-control-sm)] bg-surface-stage px-2 py-2">
                <div className="flex items-center gap-1 font-mono text-[13px] font-bold text-foreground tabular-nums">
                  <RiHeartPulseLine className="size-3.5 text-moss" aria-hidden="true" />
                  <span>
                    {okSignals}/{totalSignals}
                  </span>
                </div>
                <span className="mt-0.5 text-xs text-muted-foreground">线路正常</span>
              </div>
              <div className="flex flex-col items-center justify-center rounded-[var(--r-control-sm)] bg-surface-stage px-2 py-2">
                <div className="flex items-center gap-1 font-mono text-[13px] font-bold text-foreground tabular-nums">
                  <RiKanbanView2 className="size-3.5 text-primary" aria-hidden="true" />
                  <span>{doingCount}</span>
                </div>
                <span className="mt-0.5 text-xs text-muted-foreground">推进中</span>
              </div>
              <div className="flex flex-col items-center justify-center rounded-[var(--r-control-sm)] bg-surface-stage px-2 py-2">
                <div className="flex items-center gap-1 font-mono text-[13px] font-bold text-foreground tabular-nums">
                  <RiFileCheckLine className="size-3.5 text-indigo" aria-hidden="true" />
                  <span>{deliverablesToday}</span>
                </div>
                <span className="mt-0.5 text-xs text-muted-foreground">今日交付</span>
              </div>
            </div>
          ) : (
            <div className="mt-2.5 grid grid-cols-2 gap-1.5">
              <div className="flex flex-col items-center justify-center rounded-[var(--r-control-sm)] bg-surface-stage px-2 py-2">
                <div className="flex items-center gap-1 font-mono text-[13px] font-bold text-foreground tabular-nums">
                  <RiHeartPulseLine className="size-3.5 text-moss" aria-hidden="true" />
                  <span>
                    {okSignals}/{totalSignals}
                  </span>
                </div>
                <span className="mt-0.5 text-xs text-muted-foreground">线路正常</span>
              </div>
              <div className="flex flex-col items-center justify-center rounded-[var(--r-control-sm)] bg-surface-stage px-2 py-2">
                <div className="flex items-center gap-1 font-mono text-[13px] font-bold text-foreground tabular-nums">
                  <RiTerminalBoxLine className="size-3.5 text-primary" aria-hidden="true" />
                  <span>{activeSessionsCount}</span>
                </div>
                <span className="mt-0.5 text-xs text-muted-foreground">活跃会话</span>
              </div>
            </div>
          )}

          {/* Compact Key-Value Telemetry */}
          <div className="mt-2.5 divide-y divide-border overflow-hidden rounded-[var(--r-control)] border border-border text-xs">
            <div className="flex items-center justify-between gap-2 px-2.5 py-1.5">
              <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                <RiTimeLine className="size-3.5 text-subtle" aria-hidden="true" />
                <span>更新</span>
              </span>
              <span className="font-mono text-foreground tabular-nums">
                {formatClock(overview?.updated_at)}
              </span>
            </div>
            <div className="flex items-center justify-between gap-2 px-2.5 py-1.5">
              <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                <RiGlobalLine className="size-3.5 text-subtle" aria-hidden="true" />
                <span>本地</span>
              </span>
              <span className="font-mono text-foreground tabular-nums">127.0.0.1:{port}</span>
            </div>
            {slackEnabled ? (
              <div className="flex items-center justify-between gap-2 px-2.5 py-1.5">
                <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                  <RiSlackLine className="size-3.5 text-subtle" aria-hidden="true" />
                  <span>审批</span>
                </span>
                <span className="inline-flex items-center gap-1 font-medium text-moss-ink">
                  <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
                  <span>仅 Slack Owner</span>
                </span>
              </div>
            ) : (
              <div className="flex items-center justify-between gap-2 px-2.5 py-1.5">
                <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                  <RiShieldCheckLine className="size-3.5 text-subtle" aria-hidden="true" />
                  <span>模式</span>
                </span>
                <span className="font-medium text-foreground">
                  {caps.host_mode ? '本地主理人' : caps.mesh_role === 'router' ? '常驻中枢' : '管家模式'}
                </span>
              </div>
            )}
          </div>

          {/* Quick Actions */}
          <div className="mt-3 flex items-center gap-2">
            {effectiveSlackPending > 0 && (
              <button
                type="button"
                onClick={() => {
                  setOpen(false)
                  onNavigate('/status?tab=audit&view=slack_pending')
                }}
                className="inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-1 rounded-[var(--r-control-sm)] border border-amber-border bg-amber-soft px-2.5 text-xs font-semibold text-amber-ink transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-amber enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <span>待批 {effectiveSlackPending}</span>
                <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                setOpen(false)
                onOpenSwitches()
              }}
              className="inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiEqualizerLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
              <span>运行开关</span>
            </button>
          </div>
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  )
}
