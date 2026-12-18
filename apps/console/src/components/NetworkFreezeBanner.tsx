import {
  RiLoader4Line,
  RiRefreshLine,
  RiShieldCheckLine,
  RiWifiOffLine,
} from '@remixicon/react'
import { cn } from '../lib/cn'
import { useNetworkFreeze } from './NetworkContext'
import { MossTooltip } from './larry-ui'

/**
 * Global slim non-modal freeze banner mounted directly below the ConsoleShell header
 * ONLY when `isFrozen` is true (offline_hibernating / daemon_unreachable / recovering / settling).
 * Zero layout jump on the header, works seamlessly across both scroll and fixed-height routes.
 */
export function NetworkFreezeBanner() {
  const {
    phase,
    isFrozen,
    isOffline,
    isRecovering,
    isSettling,
    countdownSecs,
    offlineDurationText,
    probing,
    probeCooldownSec,
    probeNetwork,
  } = useNetworkFreeze()

  if (!isFrozen) return null

  const isAmberTone = isOffline
  const bannerText =
    phase === 'daemon_unreachable'
      ? '本地守护进程暂不可达 · 写操作已冻结以防重复触发（只读浏览仍可用）'
      : phase === 'offline_hibernating'
        ? '网络离线 · cc-moss 已自动休眠待命，写操作已冻结以防重复触发（只读浏览仍可用）'
        : isRecovering
          ? '网络已恢复 · 正在执行自动恢复与重连，操作暂时冻结…'
          : `网络刚恢复 · 冷却保护中（${Math.max(1, countdownSecs)}s），即将恢复操作`

  const probeDisabled = probing || probeCooldownSec > 0
  const probeTooltip = probing
    ? '正在检测网络连通性…'
    : probeCooldownSec > 0
      ? `请 ${probeCooldownSec} 秒后再检测`
      : '立即检测网络与本地服务状态'

  return (
    <div
      role="status"
      aria-live="polite"
      data-slot="network-freeze-banner"
      data-phase={phase}
      className={cn(
        'relative z-20 flex shrink-0 flex-wrap items-center justify-between gap-2 border-b px-3.5 py-2 text-xs md:px-5',
        isAmberTone
          ? 'border-amber-border bg-amber-soft text-amber-ink'
          : 'border-indigo-border bg-indigo-soft text-indigo-ink',
      )}
    >
      <div className="flex min-w-0 flex-1 items-center gap-2">
        {isOffline ? (
          <RiWifiOffLine className="size-3.5 shrink-0" aria-hidden="true" />
        ) : isRecovering ? (
          <RiLoader4Line className="size-3.5 shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        ) : (
          <RiShieldCheckLine className="size-3.5 shrink-0" aria-hidden="true" />
        )}

        <span className="min-w-0 leading-snug font-medium">{bannerText}</span>

        {isOffline && offlineDurationText && (
          <span
            data-slot="network-offline-duration"
            className="hidden shrink-0 rounded-full border border-amber-border/80 bg-card/70 px-2 py-0.5 font-mono text-xs font-semibold tabular-nums sm:inline-flex"
          >
            已离线 {offlineDurationText}
          </span>
        )}

        {isSettling && (
          <span
            data-slot="network-settling-countdown"
            className="inline-flex shrink-0 items-center gap-1 rounded-full border border-indigo-border/80 bg-card/75 px-2 py-0.5 font-mono text-xs font-semibold tabular-nums"
          >
            <span className="dot-live bg-indigo" aria-hidden="true" />
            <span>{Math.max(1, countdownSecs)}s</span>
          </span>
        )}
      </div>

      {isOffline && (
        <MossTooltip side="bottom" align="end" content={probeTooltip}>
          <button
            type="button"
            data-slot="network-probe-btn"
            aria-label="检测网络"
            disabled={probeDisabled}
            onClick={() => void probeNetwork()}
            className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-amber-border bg-card/85 px-2.5 text-xs font-semibold text-amber-ink transition-[background-color,border-color,color,transform] duration-150 ease-out hover:bg-card enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
          >
            <RiRefreshLine
              className={cn('size-3.5 shrink-0', probing && 'animate-spin motion-reduce:animate-none')}
              aria-hidden="true"
            />
            <span className="font-mono tabular-nums">
              {probing ? '检测中…' : probeCooldownSec > 0 ? `检测 (${probeCooldownSec}s)` : '检测网络'}
            </span>
          </button>
        </MossTooltip>
      )}
    </div>
  )
}
