import {
  RiAccountCircleLine,
  RiArrowLeftRightLine,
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
  StatusPill,
  type ActivityRingItem,
  type StatusPillTone,
} from '../../components/larry-ui'
import {
  QUOTA_FAMILY_LABEL,
  QUOTA_METER_SPECS,
  bucketCaption,
  formatLiveCountdown,
  formatResetCountdown,
  isBucketExhausted,
  isClaudeFallbackOnly,
  isQuotaHibernating,
  quotaPercent,
  quotaTone,
  quotaToneVar,
  sortAccounts,
  type QuotaFamily,
  type QuotaTone,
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

function staggerStyle(ms: number): CSSProperties {
  return { '--stagger-ms': `${ms}ms` } as CSSProperties
}

function toneInkClass(tone: QuotaTone): string {
  if (tone === 'ok') return 'text-moss-ink'
  if (tone === 'warn') return 'text-amber-ink'
  return 'text-crimson-ink'
}

function resolveFamilyHealth(
  buckets: readonly (AgyQuotaBucket | undefined)[],
): { label: string; tone: StatusPillTone } {
  const present = buckets.filter((b): b is AgyQuotaBucket => Boolean(b))
  if (present.length === 0) return { label: '暂无', tone: 'neutral' }
  if (present.some((b) => isBucketExhausted(b))) return { label: '已用完', tone: 'crimson' }
  const tones = present.map((b) => quotaTone(b))
  if (tones.includes('err')) return { label: '紧张', tone: 'crimson' }
  if (tones.includes('warn')) return { label: '偏低', tone: 'amber' }
  return { label: '充足', tone: 'moss' }
}

function formatObservedAge(observedAtMs: number | null | undefined, nowMs: number): string {
  if (!observedAtMs || !Number.isFinite(observedAtMs) || observedAtMs <= 0) {
    return '暂无读数'
  }
  return formatRelativeTime(observedAtMs, { nowMs })
}

/**
 * Borderless family quota column pairing a native larry-ui ActivityRings dial
 * (outer = 5h, inner = weekly) with bidirectional spotlight metric rows.
 */
function FamilyQuotaColumn({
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
    () => QUOTA_METER_SPECS.filter((s) => s.family === family),
    [family],
  )
  const buckets = useMemo(() => specs.map((s) => account.buckets[s.key]), [specs, account.buckets])
  const hasAnyBucket = buckets.some(Boolean)
  const familyHealth = useMemo(() => resolveFamilyHealth(buckets), [buckets])

  const ringItems = useMemo<readonly ActivityRingItem[]>(() => {
    if (!hasAnyBucket) return []
    return specs.map((spec, idx) => {
      const bucket = buckets[idx]
      const missing = !bucket
      const pct = quotaPercent(bucket)
      const tone = quotaTone(bucket)
      return {
        id: spec.key,
        label: `${QUOTA_FAMILY_LABEL[family]} ${spec.label}`,
        percent: missing ? 0 : pct,
        valueText: missing ? '—' : `${pct}%`,
        color: missing ? 'var(--border-control)' : quotaToneVar(tone),
      }
    })
  }, [hasAnyBucket, specs, buckets, family])

  return (
    <div
      data-slot={`watch-agy-family-${family}`}
      onPointerLeave={() => setHoveredIdx(null)}
      className="flex min-w-0 flex-col gap-3"
    >
      {/* Family Title Row */}
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <AgentIcon agent={family === 'claude' ? 'claude' : 'agy'} size="xs" showTooltip={false} />
          <span className="text-[13px] font-semibold text-foreground">
            {QUOTA_FAMILY_LABEL[family]}
          </span>
          {family === 'claude' && fallbackOnly && (
            <span className="shrink-0 rounded-full border border-amber-border/70 bg-amber-soft px-2 py-0.5 text-xs font-semibold text-amber-ink">
              临时兜底
            </span>
          )}
        </div>
        <StatusPill tone={familyHealth.tone} size="xs" dot>
          {familyHealth.label}
        </StatusPill>
      </div>

      {/* Concentric ActivityRings + Borderless 5h / Weekly Telemetry Rows */}
      <div className="flex items-center gap-4">
        <ActivityRings
          items={ringItems}
          variant="full"
          palette="custom"
          size={92}
          strokeWidth={8.5}
          interactive={hasAnyBucket}
          hoveredIndex={hoveredIdx}
          onHoverIndexChange={setHoveredIdx}
          ariaLabel={`${QUOTA_FAMILY_LABEL[family]} 额度环`}
        />

        <div className="flex min-w-0 flex-1 flex-col divide-y divide-border/60">
          {specs.map((spec, idx) => {
            const bucket = buckets[idx]
            const missing = !bucket
            const pct = quotaPercent(bucket)
            const tone = quotaTone(bucket)
            const exhausted = isBucketExhausted(bucket)
            const fullCaption = missing ? '暂无读数' : bucketCaption(bucket, nowMs)
            const resetEta = bucket ? formatResetCountdown(bucket.reset_at_ms, nowMs) : null
            const compactCaption = missing
              ? '暂无读数'
              : resetEta
                ? `${resetEta} 后重置`
                : exhausted
                  ? '已用完'
                  : pct >= 100
                    ? '余量满'
                    : '—'
            const isActive = hoveredIdx === idx
            const isDimmed = hoveredIdx !== null && hoveredIdx !== idx
            const dotColor = missing ? 'var(--border-control)' : quotaToneVar(tone)

            return (
              <MossTooltip
                key={spec.key}
                content={
                  missing
                    ? `${QUOTA_FAMILY_LABEL[family]} ${spec.label} · 暂无读数`
                    : `${QUOTA_FAMILY_LABEL[family]} ${spec.label} · 剩 ${pct}% · ${fullCaption}`
                }
              >
                <div
                  onPointerEnter={() => setHoveredIdx(idx)}
                  onPointerLeave={() => setHoveredIdx(null)}
                  style={{ opacity: isDimmed ? 0.42 : 1 }}
                  className={cn(
                    'flex min-w-0 flex-col gap-0.5 rounded-lg px-2 py-2 first:pt-1 last:pb-1 transition-[opacity,background-color] duration-150',
                    isActive ? 'bg-surface-stage/85' : 'hover:bg-surface-stage/55',
                  )}
                >
                  <div className="flex items-baseline justify-between gap-2">
                    <span className="inline-flex min-w-0 items-center gap-1.5 text-xs font-medium text-muted-foreground">
                      <span
                        aria-hidden="true"
                        className="size-2 shrink-0 rounded-full"
                        style={{ backgroundColor: dotColor }}
                      />
                      <span>{spec.label}</span>
                    </span>
                    <span
                      className={cn(
                        'font-mono text-[15px] leading-none font-bold tabular-nums',
                        missing
                          ? 'text-muted-foreground'
                          : exhausted
                            ? toneInkClass('err')
                            : 'text-foreground',
                      )}
                    >
                      {missing ? '—' : `${pct}%`}
                    </span>
                  </div>
                  <span
                    className={cn(
                      'truncate font-mono text-xs leading-tight tabular-nums',
                      exhausted ? `font-medium ${toneInkClass('err')}` : 'text-muted-foreground',
                    )}
                  >
                    {compactCaption}
                  </span>
                </div>
              </MossTooltip>
            )
          })}
        </div>
      </div>
    </div>
  )
}

function AccountSection({
  account,
  nowMs,
}: Readonly<{ account: AgyAccount; nowMs: number }>) {
  const fallbackOnly = isClaudeFallbackOnly(account)
  const staleCount = account.sessions.filter((s) => s.stale_account).length
  const totalSessions = account.sessions.length
  const observedText = formatObservedAge(account.observed_at_ms, nowMs)

  return (
    <div
      data-slot={`watch-agy-account-${account.account_key}`}
      className="flex min-w-0 flex-col gap-3.5 py-4 first:pt-0 last:pb-0"
    >
      {/* Account Identity Header */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
          <AgentIcon agent="agy" size="sm" showTooltip={false} />
          <span className="max-w-full truncate font-mono text-[13px] font-semibold text-foreground">
            {account.email_masked}
          </span>
          {account.plan_tier && (
            <span className="shrink-0 rounded-full bg-surface-stage px-2 py-0.5 text-xs font-medium text-muted-foreground">
              {account.plan_tier}
            </span>
          )}
          {account.is_active_login && (
            <StatusPill tone="moss" size="xs" dot pulse>
              当前登录
            </StatusPill>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-2.5 text-xs text-muted-foreground">
          {totalSessions > 0 && (
            <MossTooltip
              content={
                staleCount > 0
                  ? `${totalSessions} 个活跃会话，其中 ${staleCount} 个待切换到当前账号`
                  : `${totalSessions} 个活跃会话使用此账号`
              }
            >
              <span
                className={cn(
                  'inline-flex items-center gap-1 font-mono font-medium tabular-nums',
                  staleCount > 0 ? 'text-amber-ink' : 'text-muted-foreground',
                )}
              >
                <span>{totalSessions} 会话</span>
                {staleCount > 0 && <span>· {staleCount} 待切</span>}
              </span>
            </MossTooltip>
          )}
          <span className="font-mono tabular-nums">{observedText}</span>
        </div>
      </div>

      {/* Side-by-Side Borderless Gemini & Claude ActivityRings Columns */}
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2 sm:gap-0 sm:divide-x sm:divide-border/60">
        {FAMILIES.map((family, idx) => (
          <div key={family} className={cn(idx === 0 ? 'sm:pr-6' : 'sm:pl-6')}>
            <FamilyQuotaColumn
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
  const sleeping = isQuotaHibernating(hibernation)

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
        : '立即探测账号最新额度'

  const wakeCountdown = sleeping
    ? formatLiveCountdown(hibernation?.earliest_reset_at_ms, effectiveNowMs)
    : null

  return (
    <section
      aria-label="账号与额度"
      data-slot="watch-agy-accounts"
      style={staggerStyle(220)}
      className={cn(
        'larry-board-card-enter flex flex-col gap-4 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)]',
        className,
      )}
    >
      {/* Clean Header: Title + Compact Status Pills + Live Refresh Quota CTA */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/65 pb-3.5">
        <div className="flex flex-wrap items-center gap-2">
          <RiAccountCircleLine className="size-4 text-primary" aria-hidden="true" />
          <h2 className="m-0 text-[14px] font-semibold text-foreground">账号与额度</h2>
          <span className="font-mono text-xs text-muted-foreground tabular-nums">
            {accounts.length}
          </span>
          {sleeping && wakeCountdown && (
            <MossTooltip content="全部模型额度已耗尽，自动休眠待命直到重置或换号">
              <span
                data-slot="watch-agy-sleep-pill"
                className="inline-flex items-center gap-1 rounded-full border border-indigo-border bg-indigo-soft px-2 py-0.5 font-mono text-xs font-semibold text-indigo-ink tabular-nums"
              >
                <RiMoonClearFill className="size-3 shrink-0" aria-hidden="true" />
                <span>休眠中 · {wakeCountdown}</span>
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
            <MossTooltip content="存在旧账号会话，空闲时可运行 cc-moss agy migrate --yes 切换">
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
                className="inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-medium text-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-indigo-border hover:bg-indigo-soft/50 hover:text-indigo-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-55 motion-reduce:active:scale-100"
              >
                <RiRefreshLine
                  className={cn('size-3.5 shrink-0', isBusy && 'animate-spin')}
                  aria-hidden="true"
                />
                <span className="font-mono tabular-nums">
                  {isBusy
                    ? '刷新中…'
                    : cooldown.active
                      ? `${cooldown.remainingSec}s`
                      : '刷新额度'}
                </span>
              </button>
            </MossTooltip>
          )}
        </div>
      </div>

      {accounts.length > 0 ? (
        <div className="divide-y divide-border/70">
          {accounts.map((account) => (
            <AccountSection key={account.account_key} account={account} nowMs={effectiveNowMs} />
          ))}
        </div>
      ) : (
        <div className="py-5 text-center text-xs text-muted-foreground">还没采到账号额度</div>
      )}
    </section>
  )
}
