import {
  RiArrowDownSLine,
  RiArrowRightSLine,
  RiArrowUpSLine,
  RiCheckLine,
  RiFileCopyLine,
  RiMoonClearFill,
  RiMoonClearLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiSwapLine,
  RiTerminalLine,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../larry-ui/hooks/use-focus-recovery'
import {
  computeResetArcPercent,
  formatLiveCountdown,
  formatResetCountdown,
  formatSleepElapsed,
  isQuotaHibernating,
} from '../lib/agyQuota'
import { cn } from '../lib/cn'
import { isNetworkFrozenError } from '../lib/networkState'
import { notify } from '../lib/notify'
import type { AgyQuotaRefreshResponse, QuotaHibernationStatus } from '../lib/types'
import { useActionCooldown } from '../lib/useActionCooldown'
import { AgentIcon } from './AgentIcon'
import { CcMossIcon } from './CcMossIcon'
import { useNetworkFreeze } from './NetworkContext'
import {
  ActivityRings,
  formatConsoleError,
  MossTooltip,
  StatusPill,
  type ActivityRingItem,
} from './larry-ui'

export interface QuotaHibernateStageProps {
  hibernation: QuotaHibernationStatus
  variant: 'hero' | 'banner'
  botName?: string
  refreshing?: boolean
  onRefreshQuota: () => Promise<AgyQuotaRefreshResponse | void>
  onNavigate?: (href: string) => void
  className?: string
}

const SWITCH_COMMANDS = [
  { id: 'login', step: '01', cmd: 'agy login', label: '登录新账号' },
  { id: 'migrate', step: '02', cmd: 'cc-moss agy migrate --yes', label: '迁移会话并唤醒' },
] as const

const DIAL_BEZEL_TICKS = Array.from({ length: 48 }, (_, idx) => {
  const isMajor = idx % 4 === 0
  const rad = ((idx * 7.5 - 90) * Math.PI) / 180
  const cx = 104
  const cy = 104
  const rInner = isMajor ? 95 : 97.5
  const rOuter = 101
  return {
    idx,
    isMajor,
    x1: Number((cx + rInner * Math.cos(rad)).toFixed(2)),
    y1: Number((cy + rInner * Math.sin(rad)).toFixed(2)),
    x2: Number((cx + rOuter * Math.cos(rad)).toFixed(2)),
    y2: Number((cy + rOuter * Math.sin(rad)).toFixed(2)),
  }
})

/**
 * Animated Sleeping AI Cortex SVG centerpiece (100% GPU transform & opacity).
 */
function SleepingCortexGraphic() {
  const uid = useId().replaceAll(':', '')
  const auraId = `sleep-aura-${uid}`
  const moonGradId = `sleep-moon-${uid}`

  return (
    <div
      data-slot="quota-hibernate-cortex"
      aria-hidden="true"
      className="relative flex size-[176px] shrink-0 items-center justify-center select-none"
    >
      <svg
        width={176}
        height={176}
        viewBox="0 0 176 176"
        className="size-full overflow-visible"
      >
        <defs>
          <radialGradient id={auraId} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="var(--indigo)" stopOpacity="0.28" />
            <stop offset="56%" stopColor="var(--status-info)" stopOpacity="0.1" />
            <stop offset="100%" stopColor="var(--indigo)" stopOpacity="0" />
          </radialGradient>
          <linearGradient id={moonGradId} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="var(--indigo)" />
            <stop offset="100%" stopColor="var(--status-info)" />
          </linearGradient>
        </defs>

        {/* Soft nocturnal breathing aura */}
        <circle
          cx={88}
          cy={88}
          r={76}
          fill={`url(#${auraId})`}
          className="larry-sleep-breathe motion-reduce:animate-none"
        />

        {/* Outer dormant neural orbital track with 3 slow nodes */}
        <g className="larry-sleep-orbit-cw motion-reduce:animate-none">
          <circle cx={88} cy={88} r={72} fill="transparent" />
          <circle
            cx={88}
            cy={88}
            r={69}
            fill="none"
            stroke="var(--indigo)"
            strokeOpacity={0.28}
            strokeWidth={1.2}
            strokeDasharray="3 6"
          />
          <circle cx={88} cy={19} r={3.2} fill="var(--indigo)" fillOpacity={0.78} />
          <circle cx={148} cy={122} r={2.4} fill="var(--status-info)" fillOpacity={0.62} />
          <circle cx={28} cy={122} r={2.4} fill="var(--amber)" fillOpacity={0.58} />
        </g>

        {/* Inner counter-rotating calm twilight arcs */}
        <g className="larry-sleep-orbit-ccw motion-reduce:animate-none">
          <circle cx={88} cy={88} r={54} fill="transparent" />
          <circle
            cx={88}
            cy={88}
            r={53}
            fill="none"
            stroke="var(--indigo)"
            strokeOpacity={0.44}
            strokeWidth={1.7}
            strokeLinecap="round"
            strokeDasharray="58 275"
          />
          <circle
            cx={88}
            cy={88}
            r={53}
            fill="none"
            stroke="var(--status-info)"
            strokeOpacity={0.34}
            strokeWidth={1.5}
            strokeLinecap="round"
            strokeDasharray="34 299"
            strokeDashoffset={166}
          />
          <circle
            cx={88}
            cy={35}
            r={2.8}
            fill="var(--card)"
            stroke="var(--indigo)"
            strokeWidth={1.6}
          />
        </g>

        {/* Frosted pedestal housing Moss core + crescent */}
        <circle
          cx={88}
          cy={88}
          r={36}
          fill="var(--card)"
          stroke="var(--indigo-border)"
          strokeWidth={1.4}
        />
        <circle
          cx={88}
          cy={88}
          r={31}
          fill="var(--indigo)"
          fillOpacity={0.07}
        />

        {/* Subtle levitating crescent moon halo at upper-left of core */}
        <g className="larry-sleep-moon-float motion-reduce:animate-none">
          <path
            d="M 67.5 64.5 A 9.5 9.5 0 1 0 79.5 76.5 A 7.4 7.4 0 1 1 67.5 64.5 Z"
            fill={`url(#${moonGradId})`}
            fillOpacity={0.92}
          />
          <circle cx={60} cy={76} r={1.4} fill="var(--indigo)" fillOpacity={0.65} />
          <circle cx={75} cy={58} r={1.1} fill="var(--status-info)" fillOpacity={0.7} />
        </g>

        {/* Staggered floating Zzz glyphs (GPU transform & opacity only) */}
        <g className="font-mono font-bold" fill="var(--indigo)">
          <text
            x={116}
            y={64}
            fontSize={12}
            className="larry-sleep-zzz motion-reduce:animate-none"
            style={{ animationDelay: '0s' }}
          >
            Z
          </text>
          <text
            x={128}
            y={50}
            fontSize={15}
            className="larry-sleep-zzz motion-reduce:animate-none"
            style={{ animationDelay: '1.35s' }}
          >
            Z
          </text>
          <text
            x={142}
            y={35}
            fontSize={18}
            className="larry-sleep-zzz motion-reduce:animate-none"
            style={{ animationDelay: '2.7s' }}
          >
            z
          </text>
        </g>
      </svg>

      {/* Seated Moss core emblem with calm sleeping tint */}
      <span className="pointer-events-none absolute top-1/2 left-1/2 flex size-10 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border border-indigo-border/70 bg-card shadow-[var(--shadow-sm)]">
        <CcMossIcon className="block size-6 shrink-0 opacity-85 select-none" />
      </span>
    </div>
  )
}

/**
 * Dual concentric radial countdown gauge built on native larry-ui ActivityRings.
 */
function HibernateCountdownDial({
  hibernation,
  nowMs,
}: Readonly<{
  hibernation: QuotaHibernationStatus
  nowMs: number
}>) {
  const [hoveredRing, setHoveredRing] = useState<number | null>(null)

  const geminiPct = computeResetArcPercent(
    hibernation.since_ms,
    hibernation.gemini_reset_at_ms,
    nowMs,
  )
  const claudePct = computeResetArcPercent(
    hibernation.since_ms,
    hibernation.claude_reset_at_ms,
    nowMs,
  )

  const earliestCountdown = formatLiveCountdown(hibernation.earliest_reset_at_ms, nowMs)
  const geminiCountdown = formatLiveCountdown(hibernation.gemini_reset_at_ms, nowMs)
  const claudeCountdown = formatLiveCountdown(hibernation.claude_reset_at_ms, nowMs)
  const geminiShort = formatResetCountdown(hibernation.gemini_reset_at_ms, nowMs)
  const claudeShort = formatResetCountdown(hibernation.claude_reset_at_ms, nowMs)

  const ringItems = useMemo<readonly ActivityRingItem[]>(
    () => [
      {
        id: 'gemini-reset',
        label: 'Gemini 苏醒进度',
        percent: Math.max(geminiPct, hibernation.gemini_reset_at_ms ? 6 : 0),
        valueText: geminiCountdown,
        color: 'var(--indigo)',
      },
      {
        id: 'claude-reset',
        label: 'Claude 苏醒进度',
        percent: Math.max(claudePct, hibernation.claude_reset_at_ms ? 6 : 0),
        valueText: claudeCountdown,
        color: 'var(--amber)',
      },
    ],
    [
      geminiPct,
      claudePct,
      geminiCountdown,
      claudeCountdown,
      hibernation.gemini_reset_at_ms,
      hibernation.claude_reset_at_ms,
    ],
  )

  const centerPrimary =
    hoveredRing === 0
      ? geminiCountdown
      : hoveredRing === 1
        ? claudeCountdown
        : earliestCountdown
  const centerLabel =
    hoveredRing === 0 ? 'Gemini 重置' : hoveredRing === 1 ? 'Claude 重置' : '预计苏醒'

  return (
    <div
      data-slot="quota-hibernate-dial"
      className="flex flex-col items-center gap-2.5 select-none"
      onPointerLeave={() => setHoveredRing(null)}
    >
      <div className="relative flex size-[208px] items-center justify-center">
        {/* Precision 48-tick subtle cockpit bezel framing ActivityRings */}
        <svg
          width={208}
          height={208}
          viewBox="0 0 208 208"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 size-full overflow-visible text-indigo-ink"
        >
          {DIAL_BEZEL_TICKS.map((tick) => (
            <line
              key={tick.idx}
              x1={tick.x1}
              y1={tick.y1}
              x2={tick.x2}
              y2={tick.y2}
              stroke="currentColor"
              strokeWidth={tick.isMajor ? 1.2 : 0.8}
              strokeOpacity={tick.isMajor ? 0.36 : 0.16}
              strokeLinecap="round"
            />
          ))}
        </svg>

        <ActivityRings
          items={ringItems}
          variant="full"
          palette="custom"
          size={180}
          strokeWidth={8.5}
          interactive={false}
          hoveredIndex={hoveredRing}
          ariaLabel={`预计苏醒倒计时 ${earliestCountdown}`}
        />

        {/* Crisp center countdown readout seated inside open ring core */}
        <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center px-6 text-center">
          <span className="text-xs font-medium tracking-wide text-muted-foreground">
            {centerLabel}
          </span>
          <span
            data-slot="quota-hibernate-countdown"
            className="mt-1 font-mono text-[19px] leading-none font-bold tracking-tight text-foreground tabular-nums"
          >
            {centerPrimary}
          </span>
        </div>
      </div>

      {/* Interactive Gemini / Claude concentric legend chips */}
      <div className="grid w-full max-w-[236px] grid-cols-2 gap-1.5">
        <button
          type="button"
          onMouseEnter={() => setHoveredRing(0)}
          onMouseLeave={() => setHoveredRing(null)}
          onFocus={() => setHoveredRing(0)}
          onBlur={() => setHoveredRing(null)}
          className={cn(
            'flex cursor-pointer flex-col gap-0.5 rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left transition-[background-color,border-color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
            hoveredRing === 0
              ? 'border-indigo-border bg-indigo-soft/80'
              : 'border-border/75 bg-surface-stage/65 hover:border-indigo-border/70',
          )}
        >
          <span className="flex items-center justify-between gap-1 text-xs font-semibold text-foreground">
            <span className="inline-flex items-center gap-1.5">
              <span className="size-2 shrink-0 rounded-full bg-indigo" aria-hidden="true" />
              <span>Gemini</span>
            </span>
            <span className="font-mono text-xs text-crimson-ink tabular-nums">0%</span>
          </span>
          <span className="font-mono text-xs text-muted-foreground tabular-nums">
            {geminiShort ? `${geminiShort} 后` : geminiCountdown}
          </span>
        </button>

        <button
          type="button"
          onMouseEnter={() => setHoveredRing(1)}
          onMouseLeave={() => setHoveredRing(null)}
          onFocus={() => setHoveredRing(1)}
          onBlur={() => setHoveredRing(null)}
          className={cn(
            'flex cursor-pointer flex-col gap-0.5 rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-left transition-[background-color,border-color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
            hoveredRing === 1
              ? 'border-amber-border bg-amber-soft/80'
              : 'border-border/75 bg-surface-stage/65 hover:border-amber-border/70',
          )}
        >
          <span className="flex items-center justify-between gap-1 text-xs font-semibold text-foreground">
            <span className="inline-flex items-center gap-1.5">
              <span className="size-2 shrink-0 rounded-full bg-amber" aria-hidden="true" />
              <span>Claude</span>
            </span>
            <span className="font-mono text-xs text-crimson-ink tabular-nums">0%</span>
          </span>
          <span className="font-mono text-xs text-muted-foreground tabular-nums">
            {claudeShort ? `${claudeShort} 后` : claudeCountdown}
          </span>
        </button>
      </div>
    </div>
  )
}

/**
 * Graphical interactive quota-limit auto-hibernation stage.
 * - `hero`: centerpiece card on Overview with sleeping AI cortex, dual countdown rings,
 *   first-person status pills, live quota probe CTA, and switch-account command popover.
 * - `banner`: slim interactive bar below header on non-Overview routes.
 */
export function QuotaHibernateStage({
  hibernation,
  variant,
  refreshing = false,
  onRefreshQuota,
  onNavigate,
  className,
}: Readonly<QuotaHibernateStageProps>) {
  const network = useNetworkFreeze()
  const cooldown = useActionCooldown('agy:quota-refresh', 10)
  const [nowMs, setNowMs] = useState(() => Date.now())
  const [collapsed, setCollapsed] = useState(false)
  const [localRefreshing, setLocalRefreshing] = useState(false)
  const [switchOpen, setSwitchOpen] = useState(false)
  const [copiedCmdId, setCopiedCmdId] = useState<string | null>(null)
  const copyTimerRef = useRef<number | null>(null)

  const active = isQuotaHibernating(hibernation)

  useEffect(() => {
    if (!active) return
    const timer = window.setInterval(() => {
      setNowMs(Date.now())
    }, 1000)
    return () => {
      window.clearInterval(timer)
    }
  }, [active])

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current)
      }
    }
  }, [])

  const isBusy = refreshing || localRefreshing
  const probeDisabled = network.isFrozen || isBusy || cooldown.active

  const handleProbe = useCallback(async () => {
    if (probeDisabled) return
    if (!network.guardAction('检测额度')) return
    setLocalRefreshing(true)
    try {
      const res = await onRefreshQuota()
      cooldown.trigger(10)
      if (res && !res.hibernation.active) {
        notify.success('额度已恢复，我已苏醒', {
          id: 'moss-quota-probe',
        })
      } else {
        notify.info('额度仍未重置，继续休眠待命', {
          id: 'moss-quota-probe',
        })
      }
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('检测额度失败', {
        id: 'moss-quota-probe',
        description: formatConsoleError(err, '稍后再试试'),
      })
    } finally {
      setLocalRefreshing(false)
    }
  }, [probeDisabled, network, onRefreshQuota, cooldown])

  const handleCopyCommand = useCallback(async (id: string, cmd: string) => {
    try {
      await navigator.clipboard.writeText(cmd)
      setCopiedCmdId(id)
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current)
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedCmdId((prev) => (prev === id ? null : prev))
      }, 1800)
      notify.success('已复制唤醒命令', {
        id: `moss-quota-copy-${id}`,
        description: cmd,
      })
    } catch {
      notify.error('无法访问剪贴板', {
        id: `moss-quota-copy-${id}`,
        description: cmd,
      })
    }
  }, [])

  if (!active) return null

  const earliestCountdown = formatLiveCountdown(hibernation.earliest_reset_at_ms, nowMs)
  const sleepElapsed = formatSleepElapsed(hibernation.since_ms, nowMs)
  const probeTooltip = network.isFrozen
    ? network.freezeTooltip
    : isBusy
      ? '正在探测最新额度…'
      : cooldown.active
        ? `请 ${cooldown.remainingSec} 秒后再检测`
        : '立即探测账号额度，恢复后自动苏醒'

  /* ── Slim Interactive Banner (non-Overview routes) ──────────────────────── */
  if (variant === 'banner') {
    if (network.isFrozen) return null

    return (
      <div
        role="status"
        aria-live="polite"
        data-slot="quota-hibernate-banner"
        className={cn(
          'relative z-20 flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-indigo-border bg-indigo-soft px-3.5 py-2 text-xs text-indigo-ink md:px-5',
          className,
        )}
      >
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1.5 font-semibold">
            <RiMoonClearFill
              className="larry-sleep-moon-float size-3.5 shrink-0 motion-reduce:animate-none"
              aria-hidden="true"
            />
            <span>额度耗尽 · 休眠待命中</span>
          </span>

          <span
            data-slot="quota-hibernate-banner-countdown"
            className="inline-flex shrink-0 items-center gap-1 rounded-full border border-indigo-border/80 bg-card/85 px-2 py-0.5 font-mono text-xs font-semibold text-foreground tabular-nums"
          >
            <span className="text-muted-foreground">预计苏醒</span>
            <span>{earliestCountdown}</span>
          </span>

          {hibernation.paused_sessions > 0 && (
            <span className="hidden shrink-0 items-center gap-1 rounded-full border border-indigo-border/60 bg-card/60 px-2 py-0.5 font-mono text-xs font-medium tabular-nums sm:inline-flex">
              <RiShieldCheckLine className="size-3.5 shrink-0" aria-hidden="true" />
              <span>{hibernation.paused_sessions} 会话保护中</span>
            </span>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <MossTooltip side="bottom" align="end" content={probeTooltip}>
            <button
              type="button"
              data-slot="quota-banner-refresh-btn"
              aria-label="检测额度"
              disabled={probeDisabled}
              onClick={() => void handleProbe()}
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-indigo-border bg-card/90 px-2.5 text-xs font-semibold text-indigo-ink transition-[background-color,border-color,color,transform] duration-150 ease-out hover:bg-card enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
            >
              <RiRefreshLine
                className={cn('size-3.5 shrink-0', isBusy && 'animate-spin motion-reduce:animate-none')}
                aria-hidden="true"
              />
              <span className="font-mono tabular-nums">
                {isBusy
                  ? '检测中…'
                  : cooldown.active
                    ? `检测 (${cooldown.remainingSec}s)`
                    : '检测额度'}
              </span>
            </button>
          </MossTooltip>

          {onNavigate && (
            <button
              type="button"
              data-slot="quota-banner-jump-btn"
              onClick={() => onNavigate('/')}
              className="inline-flex h-7 cursor-pointer items-center gap-0.5 rounded-[var(--r-control-sm)] border border-indigo-border/75 bg-indigo/10 px-2 text-xs font-semibold text-indigo-ink transition-[background-color,border-color,color,transform] duration-150 ease-out hover:bg-card enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <span>查看休眠页</span>
              <RiArrowRightSLine className="size-3.5 shrink-0" aria-hidden="true" />
            </button>
          )}
        </div>
      </div>
    )
  }

  /* ── Collapsed Hero Strip (Read-Only Browse Mode) ───────────────────────── */
  if (collapsed) {
    return (
      <section
        aria-label="额度休眠待命"
        data-slot="quota-hibernate-stage"
        data-variant="hero"
        data-collapsed="true"
        className={cn(
          'relative overflow-hidden rounded-[var(--r-panel)] border border-indigo-border/85 bg-card px-4 py-3 shadow-[var(--shadow-card)] sm:px-5',
          className,
        )}
      >
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0"
          style={{
            background:
              'linear-gradient(90deg, color-mix(in oklab, var(--indigo) 10%, transparent) 0%, transparent 48%, color-mix(in oklab, var(--status-info) 6%, transparent) 100%)',
          }}
        />
        <div className="relative flex flex-wrap items-center justify-between gap-2.5">
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-lg border border-indigo-border/80 bg-indigo-soft text-indigo-ink">
              <RiMoonClearFill className="size-4" aria-hidden="true" />
            </span>
            <span className="font-brand text-[14px] font-bold text-foreground">
              我进入休眠待命了
            </span>
            <span className="inline-flex items-center gap-1 rounded-full border border-indigo-border/70 bg-indigo-soft/80 px-2.5 py-0.5 font-mono text-xs font-semibold text-indigo-ink tabular-nums">
              <span>预计苏醒</span>
              <span>{earliestCountdown}</span>
            </span>
            {hibernation.email_masked && (
              <span className="hidden font-mono text-xs text-muted-foreground sm:inline">
                {hibernation.email_masked}
              </span>
            )}
          </div>

          <div className="flex shrink-0 items-center gap-2">
            <MossTooltip side="bottom" align="end" content={probeTooltip}>
              <button
                type="button"
                data-slot="quota-hibernate-refresh-btn"
                aria-label="立即检测额度"
                disabled={probeDisabled}
                onClick={() => void handleProbe()}
                className="inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-indigo-border bg-indigo-soft px-2.5 text-xs font-semibold text-indigo-ink transition-[background-color,border-color,color,transform] duration-150 ease-out hover:bg-card enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
              >
                <RiRefreshLine
                  className={cn('size-3.5 shrink-0', isBusy && 'animate-spin motion-reduce:animate-none')}
                  aria-hidden="true"
                />
                <span className="font-mono tabular-nums">
                  {isBusy
                    ? '检测中…'
                    : cooldown.active
                      ? `${cooldown.remainingSec}s`
                      : '立即检测额度'}
                </span>
              </button>
            </MossTooltip>

            <button
              type="button"
              data-slot="quota-hibernate-toggle-btn"
              onClick={() => setCollapsed(false)}
              className="inline-flex h-7.5 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-indigo-border hover:text-indigo-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <span>展开休眠视图</span>
              <RiArrowDownSLine className="size-3.5 shrink-0" aria-hidden="true" />
            </button>
          </div>
        </div>
      </section>
    )
  }

  /* ── Expanded Hero Graphical Centerpiece ────────────────────────────────── */
  return (
    <section
      aria-label="额度休眠待命"
      data-slot="quota-hibernate-stage"
      data-variant="hero"
      data-collapsed="false"
      className={cn(
        'larry-board-card-enter relative overflow-hidden rounded-[var(--r-panel)] border border-indigo-border/80 bg-card shadow-[var(--shadow-card)] motion-reduce:animate-none',
        className,
      )}
    >
      {/* Top indigo sheen hairline */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 top-0 h-px bg-gradient-to-r from-transparent via-indigo/65 to-transparent"
      />

      {/* Atmospheric nocturnal glass gradient + dot matrix */}
      <div
        aria-hidden="true"
        className="larry-neural-grid pointer-events-none absolute inset-0 opacity-75"
      />
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0"
        style={{
          background:
            'radial-gradient(ellipse 56% 78% at 14% 48%, color-mix(in oklab, var(--indigo) 14%, transparent) 0%, transparent 70%), radial-gradient(ellipse 46% 68% at 88% 52%, color-mix(in oklab, var(--amber) 9%, transparent) 0%, color-mix(in oklab, var(--indigo) 6%, transparent) 48%, transparent 76%)',
        }}
      />

      {/* Collapse button pinned cleanly at top-right */}
      <div className="relative flex justify-end px-4 pt-3 sm:absolute sm:top-3.5 sm:right-4 sm:z-10 sm:p-0">
        <button
          type="button"
          data-slot="quota-hibernate-toggle-btn"
          onClick={() => setCollapsed(true)}
          className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full border border-border/80 bg-card/85 px-2.5 text-xs font-medium text-muted-foreground backdrop-blur-xs transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-indigo-border hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <span>只读浏览</span>
          <RiArrowUpSLine className="size-3.5 shrink-0" aria-hidden="true" />
        </button>
      </div>

      {/* 3-Zone Graphical Stage: Sleeping Cortex | First-Person Identity & CTAs | Concentric Countdown */}
      <div className="relative grid grid-cols-1 items-center gap-5 px-4 pt-2 pb-5 sm:px-6 sm:py-6 lg:grid-cols-[188px_minmax(0,1fr)_240px] lg:gap-7">
        {/* Zone 1: Animated Sleeping AI Cortex */}
        <div className="flex justify-center">
          <SleepingCortexGraphic />
        </div>

        {/* Zone 2: First-Person Voice Header, Crisp Icon Pills & Action Bar */}
        <div className="flex min-w-0 flex-col items-center text-center lg:items-start lg:text-left">
          <div className="flex flex-wrap items-center justify-center gap-2 lg:justify-start">
            <StatusPill tone="indigo" size="xs" dot pulse>
              额度休眠中
            </StatusPill>
            {sleepElapsed && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/80 bg-card/85 px-2 py-0.5 font-mono text-xs font-medium text-muted-foreground tabular-nums">
                <RiMoonClearLine className="size-3.5 text-indigo-ink" aria-hidden="true" />
                <span>已休眠 {sleepElapsed}</span>
              </span>
            )}
          </div>

          <h2 className="m-0 mt-2.5 font-brand text-[21px] leading-tight font-bold tracking-[-0.028em] text-foreground sm:text-[24px]">
            我进入休眠待命了
          </h2>

          {/* Icon-first telemetry chips (zero prose paragraphs) */}
          <div className="mt-3.5 flex max-w-full flex-wrap items-center justify-center gap-2 lg:justify-start">
            {hibernation.email_masked && (
              <span className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-border/85 bg-card/90 px-2.5 py-1 text-xs shadow-[var(--shadow-sm)]">
                <AgentIcon agent="agy" size="xs" showTooltip={false} />
                <span className="truncate font-mono font-semibold text-foreground">
                  {hibernation.email_masked}
                </span>
                {hibernation.plan_tier && (
                  <span className="shrink-0 rounded-full bg-surface-stage px-1.5 py-px text-xs font-medium text-muted-foreground">
                    {hibernation.plan_tier}
                  </span>
                )}
              </span>
            )}

            <span className="inline-flex items-center gap-1.5 rounded-full border border-indigo-border/75 bg-indigo-soft/80 px-2.5 py-1 text-xs font-medium text-indigo-ink">
              <RiShieldCheckLine className="size-3.5 shrink-0" aria-hidden="true" />
              <span>已冻结派单</span>
              {hibernation.paused_sessions > 0 && (
                <span className="font-mono font-semibold tabular-nums">
                  · {hibernation.paused_sessions} 会话保护中
                </span>
              )}
            </span>
          </div>

          {/* Interactive Action Bar */}
          <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5 lg:justify-start">
            <MossTooltip side="bottom" content={probeTooltip}>
              <button
                type="button"
                data-slot="quota-hibernate-refresh-btn"
                aria-label="立即检测额度"
                disabled={probeDisabled}
                onClick={() => void handleProbe()}
                className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-indigo-border bg-indigo-soft px-3.5 text-xs font-semibold text-indigo-ink shadow-[var(--shadow-sm)] transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-indigo hover:bg-card enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus disabled:cursor-not-allowed disabled:opacity-55"
              >
                <RiRefreshLine
                  className={cn('size-3.5 shrink-0', isBusy && 'animate-spin motion-reduce:animate-none')}
                  aria-hidden="true"
                />
                <span className="font-mono tabular-nums">
                  {isBusy
                    ? '检测中…'
                    : cooldown.active
                      ? `冷却 ${cooldown.remainingSec}s`
                      : '立即检测额度'}
                </span>
              </button>
            </MossTooltip>

            <PopoverPrimitive.Root open={switchOpen} onOpenChange={setSwitchOpen}>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  data-slot="quota-hibernate-switch-trigger"
                  aria-label="换新账号唤醒"
                  className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-3.5 text-xs font-semibold text-foreground shadow-[var(--shadow-sm)] transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-indigo-border hover:bg-indigo-soft/45 hover:text-indigo-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus data-[state=open]:border-indigo-border data-[state=open]:bg-indigo-soft/60 data-[state=open]:text-indigo-ink"
                >
                  <RiSwapLine className="size-3.5 shrink-0 text-indigo-ink" aria-hidden="true" />
                  <span>换新账号唤醒</span>
                </button>
              </PopoverPrimitive.Trigger>

              <PopoverPrimitive.Portal>
                <PopoverPrimitive.Content
                  {...NON_INPUT_POPOVER_FOCUS_PROPS}
                  data-slot="quota-hibernate-switch-popover"
                  align="start"
                  sideOffset={8}
                  collisionPadding={12}
                  className="console-popover-surface z-50 max-h-[calc(100dvh-5rem)] w-[312px] max-w-[calc(100dvw-1.5rem)] overflow-y-auto overscroll-contain rounded-[var(--r-panel)] border border-border bg-popover p-3.5 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="inline-flex items-center gap-1.5 text-[12.5px] font-semibold text-foreground">
                      <RiSparkling2Line
                        className="size-3.5 text-indigo-ink"
                        aria-hidden="true"
                      />
                      <span>终端换号唤醒</span>
                    </span>
                    <span className="font-mono text-xs text-muted-foreground">2 步</span>
                  </div>

                  <div className="mt-2.5 space-y-2">
                    {SWITCH_COMMANDS.map((item) => {
                      const isCopied = copiedCmdId === item.id
                      return (
                        <div
                          key={item.id}
                          className="flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-border/80 bg-surface-stage/80 px-2.5 py-2"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                              <span className="font-mono text-indigo-ink">{item.step}</span>
                              <span>{item.label}</span>
                            </div>
                            <div className="mt-0.5 flex items-center gap-1.5 font-mono text-xs font-semibold text-foreground">
                              <RiTerminalLine
                                className="size-3 shrink-0 text-subtle"
                                aria-hidden="true"
                              />
                              <code className="truncate">{item.cmd}</code>
                            </div>
                          </div>

                          <MossTooltip content={isCopied ? '已复制' : `复制 ${item.cmd}`}>
                            <button
                              type="button"
                              aria-label={`复制命令 ${item.cmd}`}
                              onClick={() => void handleCopyCommand(item.id, item.cmd)}
                              className={cn(
                                'inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                                isCopied
                                  ? 'border-moss-border bg-moss-soft text-moss-ink'
                                  : 'border-border bg-card text-muted-foreground hover:border-indigo-border hover:text-indigo-ink',
                              )}
                            >
                              {isCopied ? (
                                <RiCheckLine className="size-3.5" aria-hidden="true" />
                              ) : (
                                <RiFileCopyLine className="size-3.5" aria-hidden="true" />
                              )}
                            </button>
                          </MossTooltip>
                        </div>
                      )
                    })}
                  </div>
                </PopoverPrimitive.Content>
              </PopoverPrimitive.Portal>
            </PopoverPrimitive.Root>
          </div>
        </div>

        {/* Zone 3: Dual Concentric Radial Countdown Gauge */}
        <div className="flex justify-center">
          <HibernateCountdownDial hibernation={hibernation} nowMs={nowMs} />
        </div>
      </div>
    </section>
  )
}
