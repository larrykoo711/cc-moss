import {
  RiAccountCircleLine,
  RiArrowDownSLine,
  RiArrowLeftRightLine,
  RiErrorWarningLine,
  RiMoonClearFill,
  RiRefreshLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useState, type CSSProperties } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { useNetworkFreeze } from '../../components/NetworkContext'
import {
  ActivityRings,
  formatConsoleError,
  MossTooltip,
  type ActivityRingItem,
} from '../../components/larry-ui'
import {
  QUOTA_FAMILY_LABEL,
  QUOTA_METER_SPECS,
  bucketCaption,
  familyBuckets,
  formatLiveCountdown,
  formatResetCountdown,
  isBucketExhausted,
  isClaudeFallbackOnly,
  isQuotaHibernating,
  quotaPercent,
  sortAccounts,
  type QuotaFamily,
  type QuotaWindow,
} from '../../lib/agyQuota'
import { cn } from '../../lib/cn'
import { formatRelativeTime } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type {
  AgyAccount,
  AgyAccountsResponse,
  AgyQuotaBucket,
  AgyQuotaRefreshResponse,
} from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'

const FAMILIES: readonly QuotaFamily[] = ['gemini', 'claude']

const WINDOW_SHORT_LABEL: Record<QuotaWindow, string> = {
  '5h': '5h',
  weekly: '7d',
}

function staggerStyle(ms: number): CSSProperties {
  return { '--stagger-ms': `${ms}ms` } as CSSProperties
}

/**
 * Brand-calibrated dual-hue Apple OKLCH arc color:
 * - Gemini (cool family): outer 7d (weekly) = Sapphire (`--ring-cool-5`), inner 5h = Aqua (`--ring-cool-4`)
 * - Claude (warm family): outer 7d (weekly) = Terracotta (`--ring-warm-2`), inner 5h = Gold (`--ring-warm-3`)
 * - Overrides strictly to semantic warning/error only when remaining quota is critically low (<25% / <15%).
 */
function resolveQuotaArcColor(
  family: QuotaFamily,
  window: QuotaWindow,
  bucket: AgyQuotaBucket | undefined,
): string {
  if (!bucket) return 'var(--border-control)'
  if (isBucketExhausted(bucket)) return 'var(--status-err)'
  const pct = quotaPercent(bucket)
  if (pct < 15) return 'var(--status-err)'
  if (pct < 25) return 'var(--status-warn)'
  if (family === 'gemini') {
    return window === 'weekly' ? 'var(--ring-cool-5)' : 'var(--ring-cool-4)'
  }
  return window === 'weekly' ? 'var(--ring-warm-2)' : 'var(--ring-warm-3)'
}

function compactPlanTier(tier: string | null | undefined): string | null {
  if (!tier) return null
  const trimmed = tier.trim()
  if (!trimmed) return null
  return trimmed.replace(/^Google\s+AI\s+/i, '')
}

function accountHasAnyReading(account: AgyAccount): boolean {
  return QUOTA_METER_SPECS.some((spec) => Boolean(account.buckets[spec.key]))
}

/**
 * Centered 180-degree concentric Half-Gauge cluster for a single model family:
 * - Icon-first identity (`AgentIcon` nestled inside the arch; zero redundant brand text labels).
 * - Dual-hue concentric arcs (outer = 7d weekly, inner = 5h) with bidirectional hover spotlight.
 * - Tightly paired 7d / 5h telemetry strip right beneath the arch (zero blank horizontal chasm).
 */
function FamilyHalfGauge({
  account,
  family,
  nowMs,
  fallbackOnly,
}: Readonly<{
  account: AgyAccount
  family: QuotaFamily
  nowMs: number
  fallbackOnly: boolean
}>) {
  const [hoveredIdx, setHoveredIdx] = useState<number | null>(null)
  const specs = useMemo(
    () =>
      QUOTA_METER_SPECS.filter((s) => s.family === family).sort((a, b) =>
        a.window === b.window ? 0 : a.window === 'weekly' ? -1 : 1,
      ),
    [family],
  )
  const buckets = useMemo(() => specs.map((s) => account.buckets[s.key]), [specs, account.buckets])
  const hasAnyBucket = buckets.some(Boolean)
  const familyName = QUOTA_FAMILY_LABEL[family]

  const ringItems = useMemo<readonly ActivityRingItem[]>(() => {
    if (!hasAnyBucket) return []
    return specs.map((spec, idx) => {
      const bucket = buckets[idx]
      const missing = !bucket
      const pct = quotaPercent(bucket)
      return {
        id: spec.key,
        label: WINDOW_SHORT_LABEL[spec.window],
        percent: missing ? 0 : pct,
        valueText: missing ? '—' : `${pct}%`,
        color: resolveQuotaArcColor(family, spec.window, bucket),
      }
    })
  }, [hasAnyBucket, specs, buckets, family])

  // Default hero readout focuses the tightest (lowest remaining) bucket so real bottlenecks
  // jump out immediately; hovering either arc or chip smoothly spotlights that exact window.
  const defaultFocusIdx = useMemo(() => {
    let bestIdx = 0
    let bestPct = Number.POSITIVE_INFINITY
    for (let i = 0; i < specs.length; i += 1) {
      const bucket = buckets[i]
      if (!bucket) continue
      const pct = quotaPercent(bucket)
      if (pct < bestPct) {
        bestPct = pct
        bestIdx = i
      }
    }
    return bestIdx
  }, [specs, buckets])

  const focusIdx = hoveredIdx ?? defaultFocusIdx
  const focusBucket = buckets[focusIdx]
  const focusMissing = !focusBucket
  const focusPct = quotaPercent(focusBucket)
  const focusExhausted = isBucketExhausted(focusBucket)
  const focusLow = !focusMissing && !focusExhausted && focusPct < 25

  return (
    <div
      data-slot={`watch-agy-family-${family}`}
      onPointerLeave={() => setHoveredIdx(null)}
      className="flex min-w-0 flex-col items-center gap-2.5 py-1"
    >
      {/* 180-degree Concentric Half Gauge with Brand Icon + Hero % Nested Inside Arch */}
      <div className="relative flex flex-col items-center">
        <ActivityRings
          items={ringItems}
          variant="half"
          palette="custom"
          size={212}
          strokeWidth={11}
          interactive={hasAnyBucket}
          hideCenterReadout
          hoveredIndex={hoveredIdx}
          onHoverIndexChange={setHoveredIdx}
          ariaLabel={`${familyName} 额度`}
        />

        {/* Centered Arch Readout: Icon + Hero Percentage */}
        <div
          data-slot={`watch-agy-arch-center-${family}`}
          className="pointer-events-none absolute inset-x-0 bottom-2.5 flex flex-col items-center gap-1"
        >
          <div className="pointer-events-auto inline-flex items-center gap-1">
            <MossTooltip
              content={
                family === 'claude' && fallbackOnly
                  ? `${familyName} 额度 · 临时兜底中`
                  : `${familyName} 额度`
              }
            >
              <span className="inline-flex">
                <AgentIcon
                  agent={family === 'claude' ? 'claude' : 'agy'}
                  size="sm"
                  showTooltip={false}
                />
              </span>
            </MossTooltip>
            {family === 'claude' && fallbackOnly && (
              <span className="rounded-full border border-amber-border/75 bg-amber-soft px-1.5 py-0.5 text-xs leading-none font-semibold text-amber-ink">
                兜底
              </span>
            )}
          </div>

          <span
            className={cn(
              'font-mono text-[26px] leading-none font-bold tracking-[-0.03em] tabular-nums transition-colors duration-150',
              focusMissing
                ? 'text-muted-foreground'
                : focusExhausted
                  ? 'text-crimson-ink'
                  : focusLow
                    ? 'text-amber-ink'
                    : 'text-foreground',
            )}
          >
            {focusMissing ? '—' : `${focusPct}%`}
          </span>
        </div>
      </div>

      {/* Compact Bidirectional 7d / 5h Telemetry Strip */}
      <div className="flex flex-wrap items-center justify-center gap-2">
        {specs.map((spec, idx) => {
          const bucket = buckets[idx]
          const missing = !bucket
          const pct = quotaPercent(bucket)
          const exhausted = isBucketExhausted(bucket)
          const arcColor = resolveQuotaArcColor(family, spec.window, bucket)
          const resetEta = bucket ? formatResetCountdown(bucket.reset_at_ms, nowMs) : null
          const fullCaption = missing ? '未采集' : bucketCaption(bucket, nowMs)
          const isActive = hoveredIdx === idx
          const isDimmed = hoveredIdx !== null && hoveredIdx !== idx
          const isBottleneck =
            hoveredIdx === null && hasAnyBucket && idx === defaultFocusIdx && (exhausted || pct < 50)

          return (
            <MossTooltip
              key={spec.key}
              content={
                missing
                  ? `${familyName} ${spec.label} · 暂未采集`
                  : `${familyName} ${spec.label} · 剩 ${pct}% · ${fullCaption}`
              }
            >
              <button
                type="button"
                aria-label={`${familyName} ${spec.label} ${missing ? '暂无' : `${pct}%`}`}
                onPointerEnter={() => setHoveredIdx(idx)}
                onPointerLeave={() => setHoveredIdx(null)}
                onFocus={() => setHoveredIdx(idx)}
                onBlur={() => setHoveredIdx(null)}
                style={{ opacity: isDimmed ? 0.36 : 1 }}
                className={cn(
                  'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 font-mono text-xs tabular-nums transition-[opacity,background-color,border-color] duration-150 outline-none focus-visible:ring-2 focus-visible:ring-brand-focus',
                  isActive
                    ? 'border-border-control bg-surface-stage text-foreground'
                    : isBottleneck
                      ? 'border-amber-border/70 bg-amber-soft/45 text-foreground'
                      : 'border-border/75 bg-card-soft/75 text-foreground hover:border-border-control hover:bg-surface-stage/80',
                )}
              >
                <span
                  aria-hidden="true"
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: arcColor }}
                />
                <span className="font-sans text-muted-foreground">
                  {WINDOW_SHORT_LABEL[spec.window]}
                </span>
                <span
                  className={cn(
                    'font-semibold',
                    missing
                      ? 'text-muted-foreground'
                      : exhausted
                        ? 'text-crimson-ink'
                        : 'text-foreground',
                  )}
                >
                  {missing ? '—' : `${pct}%`}
                </span>
                {resetEta && (
                  <>
                    <span aria-hidden="true" className="text-border-control">
                      ·
                    </span>
                    <span className="text-muted-foreground/85">{resetEta}</span>
                  </>
                )}
              </button>
            </MossTooltip>
          )
        })}
      </div>
    </div>
  )
}

function ActiveAccountSection({
  account,
  nowMs,
}: Readonly<{ account: AgyAccount; nowMs: number }>) {
  const fallbackOnly = isClaudeFallbackOnly(account)
  const staleCount = account.sessions.filter((s) => s.stale_account).length
  const totalSessions = account.sessions.length
  const tierShort = compactPlanTier(account.plan_tier)
  const observedText =
    account.observed_at_ms > 0 ? formatRelativeTime(account.observed_at_ms, { nowMs }) : null

  return (
    <div
      data-slot={`watch-agy-account-${account.account_key}`}
      className="flex min-w-0 flex-col gap-3 py-4 first:pt-1 last:pb-1"
    >
      {/* Crisp Single-Line Identity Bar (No duplicate Gemini icon) */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <span
            aria-hidden="true"
            className={cn(
              'size-2 shrink-0 rounded-full',
              account.is_active_login ? 'bg-moss' : 'bg-border-control',
            )}
          />
          <span className="max-w-full truncate font-mono text-[13px] font-semibold text-foreground">
            {account.email_masked}
          </span>
          {tierShort && (
            <span className="shrink-0 rounded-full bg-surface-stage px-2 py-0.5 text-xs font-medium text-muted-foreground">
              {tierShort}
            </span>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-2 font-mono text-xs text-muted-foreground tabular-nums">
          {totalSessions > 0 && (
            <MossTooltip
              content={
                staleCount > 0
                  ? `${totalSessions} 个活跃会话，其中 ${staleCount} 个待切换到当前账号`
                  : `${totalSessions} 个活跃会话`
              }
            >
              <span className={cn(staleCount > 0 && 'font-medium text-amber-ink')}>
                {totalSessions} 会话{staleCount > 0 ? ` · ${staleCount} 待切` : ''}
              </span>
            </MossTooltip>
          )}
          {observedText && (
            <>
              {totalSessions > 0 && (
                <span aria-hidden="true" className="text-border-control">
                  ·
                </span>
              )}
              <span>{observedText}</span>
            </>
          )}
        </div>
      </div>

      {/* Balanced Dual 180-Degree Concentric Half-Gauge Stage */}
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2 sm:gap-0 sm:divide-x sm:divide-border/55">
        {FAMILIES.map((family) => (
          <div key={family} className="flex justify-center sm:px-4">
            <FamilyHalfGauge
              account={account}
              family={family}
              nowMs={nowMs}
              fallbackOnly={fallbackOnly}
            />
          </div>
        ))}
      </div>
    </div>
  )
}

function familyMinPercent(account: AgyAccount, family: QuotaFamily): number | null {
  const buckets = familyBuckets(account, family)
  if (buckets.length === 0) return null
  let min = Number.POSITIVE_INFINITY
  for (const b of buckets) {
    const p = quotaPercent(b)
    if (p < min) min = p
  }
  return Number.isFinite(min) ? min : null
}

/**
 * Compact 1-line muted strip for inactive/logged-out accounts so only the
 * active signed-in account owns the hero dual-gauge focal point. Historical
 * quota readings remain accessible on demand via click-to-expand with clearly
 * desaturated snapshot styling.
 */
function DormantAccountRow({
  account,
  nowMs,
}: Readonly<{ account: AgyAccount; nowMs: number }>) {
  const [expanded, setExpanded] = useState(false)
  const hasReading = accountHasAnyReading(account)
  const staleCount = account.sessions.filter((s) => s.stale_account).length
  const totalSessions = account.sessions.length
  const tierShort = compactPlanTier(account.plan_tier)
  const observedText =
    account.observed_at_ms > 0 ? formatRelativeTime(account.observed_at_ms, { nowMs }) : null
  const geminiPct = hasReading ? familyMinPercent(account, 'gemini') : null
  const claudePct = hasReading ? familyMinPercent(account, 'claude') : null
  const summaryParts = [
    geminiPct !== null ? `Gemini ${geminiPct}%` : null,
    claudePct !== null ? `Claude ${claudePct}%` : null,
  ].filter((part): part is string => Boolean(part))
  const fallbackOnly = isClaudeFallbackOnly(account)

  const headerContent = (
    <>
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <span aria-hidden="true" className="size-1.5 shrink-0 rounded-full bg-border-control" />
        <span className="truncate font-mono text-xs text-muted-foreground">
          {account.email_masked}
        </span>
        {tierShort && (
          <span className="shrink-0 rounded-full bg-surface-stage px-2 py-0.5 text-xs text-muted-foreground/85">
            {tierShort}
          </span>
        )}
        <span
          data-slot="watch-agy-dormant-badge"
          className="shrink-0 rounded-full border border-border/75 bg-surface-stage px-2 py-0.5 text-xs text-muted-foreground"
        >
          已登出
        </span>
      </div>

      <div className="flex shrink-0 flex-wrap items-center gap-2 font-mono text-xs text-muted-foreground/85 tabular-nums">
        {staleCount > 0 ? (
          <span className="rounded-full border border-amber-border/75 bg-amber-soft px-2 py-0.5 font-semibold text-amber-ink">
            {staleCount} 待切
          </span>
        ) : totalSessions > 0 ? (
          <span>{totalSessions} 会话</span>
        ) : null}
        {summaryParts.length > 0 && (
          <span className="hidden sm:inline">{summaryParts.join(' · ')}</span>
        )}
        {observedText && (
          <>
            {(summaryParts.length > 0 || staleCount > 0 || totalSessions > 0) && (
              <span aria-hidden="true" className="hidden text-border-control sm:inline">
                ·
              </span>
            )}
            <span>{observedText}</span>
          </>
        )}
        {hasReading && (
          <RiArrowDownSLine
            aria-hidden="true"
            className={cn(
              'size-4 shrink-0 text-muted-foreground/75 transition-transform duration-150 motion-reduce:transition-none',
              expanded && 'rotate-180',
            )}
          />
        )}
      </div>
    </>
  )

  return (
    <div
      data-slot={`watch-agy-account-${account.account_key}`}
      data-dormant="true"
      className="py-1.5 first:pt-1 last:pb-0"
    >
      {hasReading ? (
        <button
          type="button"
          aria-expanded={expanded}
          onClick={() => setExpanded((prev) => !prev)}
          className="flex w-full cursor-pointer flex-wrap items-center justify-between gap-2 rounded-[var(--r-control-sm)] px-1.5 py-1.5 text-left transition-colors duration-150 hover:bg-surface-stage/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus"
        >
          {headerContent}
        </button>
      ) : (
        <MossTooltip
          content={
            staleCount > 0
              ? `旧账号尚有 ${staleCount} 个会话待切换，非当前登录态不采集额度`
              : '非当前登录账号，切换登录后自动采集额度'
          }
        >
          <div className="flex flex-wrap items-center justify-between gap-2 px-1.5 py-1.5">
            {headerContent}
          </div>
        </MossTooltip>
      )}

      {expanded && hasReading && (
        <div
          data-slot="watch-agy-dormant-snapshot"
          className="mt-2 grid grid-cols-1 gap-5 pb-2 opacity-60 grayscale-[55%] transition-opacity duration-150 hover:opacity-80 sm:grid-cols-2 sm:gap-0 sm:divide-x sm:divide-border/55"
        >
          {FAMILIES.map((family) => (
            <div key={family} className="flex justify-center sm:px-4">
              <FamilyHalfGauge
                account={account}
                family={family}
                nowMs={nowMs}
                fallbackOnly={fallbackOnly}
              />
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

export interface AgyAccountsCardProps {
  data: AgyAccountsResponse
  nowMs: number
  refreshingQuota?: boolean
  onRefreshQuota?: () => Promise<AgyQuotaRefreshResponse | void>
  className?: string
}

export function AgyAccountsCard({
  data,
  nowMs,
  refreshingQuota = false,
  onRefreshQuota,
  className,
}: Readonly<AgyAccountsCardProps>) {
  const network = useNetworkFreeze()
  const cooldown = useActionCooldown('agy:quota-refresh', 10)
  const [localRefreshing, setLocalRefreshing] = useState(false)
  const [liveNowMs, setLiveNowMs] = useState(nowMs)

  const hibernation = data.hibernation
  const isLoggedOut = Boolean(data?.logged_out) && !data?.active_login
  const sleeping = !isLoggedOut && isQuotaHibernating(hibernation)
  const lastKnownEmail = data.last_known_email_masked?.trim() || null
  const loggedOutNotice = lastKnownEmail
    ? `Antigravity 已退出登录（原账号 ${lastKnownEmail}），请在终端重新登录。`
    : 'Antigravity 当前已退出登录，请在终端重新登录。'

  useEffect(() => {
    setLiveNowMs(nowMs)
  }, [nowMs])

  useEffect(() => {
    if (!sleeping) return
    const timer = window.setInterval(() => {
      setLiveNowMs(Date.now())
    }, 1000)
    return () => window.clearInterval(timer)
  }, [sleeping])

  const effectiveNowMs = sleeping ? liveNowMs : nowMs
  const accounts = sortAccounts(data.accounts)
  const { activeAccounts, dormantAccounts } = useMemo(() => {
    const active: AgyAccount[] = []
    const dormant: AgyAccount[] = []
    for (const acc of accounts) {
      if (acc.is_active_login) {
        active.push(acc)
      } else {
        dormant.push(acc)
      }
    }
    return { activeAccounts: active, dormantAccounts: dormant }
  }, [accounts])

  const pending = data.migration.pending
  const lastFailover = data.recent_failovers[0]
  const isBusy = refreshingQuota || localRefreshing
  const refreshDisabled = network.isFrozen || isBusy || cooldown.active

  const handleRefresh = useCallback(async () => {
    if (!onRefreshQuota || refreshDisabled) return
    if (!network.guardAction('刷新额度')) return
    setLocalRefreshing(true)
    try {
      const res = await onRefreshQuota()
      cooldown.trigger(10)
      if (res && isQuotaHibernating(res.hibernation)) {
        notify.info('额度仍未重置，继续休眠待命', { id: 'moss-quota-probe' })
      } else {
        notify.success('已刷新最新账号额度', { id: 'moss-quota-probe' })
      }
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('刷新额度失败', {
        id: 'moss-quota-probe',
        description: formatConsoleError(err, '稍后再试试'),
      })
    } finally {
      setLocalRefreshing(false)
    }
  }, [onRefreshQuota, refreshDisabled, network, cooldown])

  const refreshTooltip = network.isFrozen
    ? network.freezeTooltip
    : isBusy
      ? '正在探测最新额度…'
      : cooldown.active
        ? `请 ${cooldown.remainingSec} 秒后再刷新`
        : '刷新账号额度'

  const wakeCountdown = sleeping
    ? formatLiveCountdown(hibernation?.earliest_reset_at_ms, effectiveNowMs)
    : null
  const loggedOutAtText =
    isLoggedOut && data.logged_out_at_ms && data.logged_out_at_ms > 0
      ? formatRelativeTime(data.logged_out_at_ms, { nowMs: effectiveNowMs })
      : null

  return (
    <section
      aria-label="账号与额度"
      data-slot="watch-agy-accounts"
      style={staggerStyle(220)}
      className={cn(
        'larry-board-card-enter flex flex-col gap-3 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)]',
        className,
      )}
    >
      {/* Clean Header */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/65 pb-3">
        <div className="flex flex-wrap items-center gap-2">
          <RiAccountCircleLine className="size-4 text-primary" aria-hidden="true" />
          <h2 className="m-0 text-[14px] font-semibold text-foreground">账号与额度</h2>
          <span className="font-mono text-xs text-muted-foreground tabular-nums">
            {accounts.length}
          </span>
          {isLoggedOut && (
            <span
              data-slot="watch-agy-logged-out-pill"
              className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 text-xs font-semibold text-amber-ink"
            >
              <RiErrorWarningLine className="size-3 shrink-0" aria-hidden="true" />
              <span>已退出登录</span>
            </span>
          )}
          {sleeping && wakeCountdown && (
            <MossTooltip content="全部模型额度已耗尽，自动休眠待命直到重置或换号">
              <span
                data-slot="watch-agy-sleep-pill"
                className="inline-flex items-center gap-1 rounded-full border border-indigo-border bg-indigo-soft px-2 py-0.5 font-mono text-xs font-semibold text-indigo-ink tabular-nums"
              >
                <RiMoonClearFill className="size-3 shrink-0" aria-hidden="true" />
                <span>休眠 · {wakeCountdown}</span>
              </span>
            </MossTooltip>
          )}
        </div>

        <div className="flex min-w-0 flex-wrap items-center gap-2 text-xs">
          {lastFailover && (
            <MossTooltip
              content={`${lastFailover.session} · ${formatRelativeTime(lastFailover.at_ms, { nowMs: effectiveNowMs })}`}
            >
              <span className="hidden min-w-0 items-center gap-1 rounded-full bg-surface-stage px-2 py-0.5 text-muted-foreground sm:inline-flex">
                <RiArrowLeftRightLine className="size-3 shrink-0" aria-hidden="true" />
                <span className="truncate font-mono text-xs">
                  {lastFailover.from} → {lastFailover.to}
                </span>
              </span>
            </MossTooltip>
          )}

          {pending > 0 && (
            <MossTooltip content="存在旧账号会话，空闲时可切到当前账号">
              <span
                data-slot="watch-agy-pending-pill"
                className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 font-mono text-xs font-semibold text-amber-ink tabular-nums"
              >
                {pending} 待切
              </span>
            </MossTooltip>
          )}

          {!data.tap_installed && (
            <span className="rounded-full bg-surface-stage px-2 py-0.5 text-xs text-muted-foreground">
              采集未启用
            </span>
          )}

          {onRefreshQuota && (
            <MossTooltip side="bottom" align="end" content={refreshTooltip}>
              <button
                type="button"
                data-slot="agy-quota-refresh-btn"
                aria-label="刷新额度"
                disabled={refreshDisabled}
                onClick={() => void handleRefresh()}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-medium text-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-indigo-border hover:bg-indigo-soft/50 hover:text-indigo-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-55 motion-reduce:active:scale-100"
              >
                <RiRefreshLine
                  className={cn('size-3.5 shrink-0', isBusy && 'animate-spin')}
                  aria-hidden="true"
                />
                <span className="font-mono tabular-nums">
                  {isBusy ? '探测中…' : cooldown.active ? `${cooldown.remainingSec}s` : '刷新'}
                </span>
              </button>
            </MossTooltip>
          )}
        </div>
      </div>

      {isLoggedOut && (
        <div
          role="status"
          data-slot="watch-agy-logged-out-banner"
          className="flex items-center gap-2 rounded-[var(--r-control)] border border-amber-border/75 bg-amber-soft/55 px-3 py-2 text-xs text-amber-ink"
        >
          <RiErrorWarningLine className="size-3.5 shrink-0" aria-hidden="true" />
          <span className="min-w-0 leading-relaxed">{loggedOutNotice}</span>
          {loggedOutAtText && (
            <span className="ml-auto shrink-0 font-mono text-xs text-amber-ink/80 tabular-nums">
              {loggedOutAtText}
            </span>
          )}
        </div>
      )}

      {accounts.length > 0 ? (
        <div className="divide-y divide-border/65">
          {activeAccounts.map((account) => (
            <ActiveAccountSection
              key={account.account_key}
              account={account}
              nowMs={effectiveNowMs}
            />
          ))}
          {dormantAccounts.map((account) => (
            <DormantAccountRow
              key={account.account_key}
              account={account}
              nowMs={effectiveNowMs}
            />
          ))}
        </div>
      ) : !isLoggedOut ? (
        <div className="py-5 text-center text-xs text-muted-foreground">还没采到账号额度</div>
      ) : null}
    </section>
  )
}
