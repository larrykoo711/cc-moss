import { RiAccountCircleLine, RiArrowLeftRightLine, RiTerminalLine } from '@remixicon/react'
import type { CSSProperties } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { MossTooltip } from '../../components/larry-ui'
import {
  QUOTA_FAMILY_LABEL,
  QUOTA_METER_SPECS,
  bucketCaption,
  isBucketExhausted,
  isClaudeFallbackOnly,
  quotaPercent,
  quotaTone,
  quotaToneVar,
  sortAccounts,
  type QuotaFamily,
  type QuotaMeterSpec,
  type QuotaTone,
} from '../../lib/agyQuota'
import { cn } from '../../lib/cn'
import { formatRelativeTime } from '../../lib/format'
import type { AgyAccount, AgyAccountSession, AgyAccountsResponse, AgyQuotaBucket } from '../../lib/types'

const RING_R = 17
const FAMILIES: readonly QuotaFamily[] = ['gemini', 'claude']

function staggerStyle(ms: number): CSSProperties {
  return { '--stagger-ms': `${ms}ms` } as CSSProperties
}

function toneInkClass(tone: QuotaTone): string {
  if (tone === 'ok') return 'text-moss-ink'
  if (tone === 'warn') return 'text-amber-ink'
  return 'text-crimson-ink'
}

function QuotaRingMeter({
  spec,
  bucket,
  nowMs,
  delayMs,
}: Readonly<{ spec: QuotaMeterSpec; bucket: AgyQuotaBucket | undefined; nowMs: number; delayMs: number }>) {
  const missing = !bucket
  const pct = quotaPercent(bucket)
  const tone = quotaTone(bucket)
  const exhausted = isBucketExhausted(bucket)
  const caption = bucketCaption(bucket, nowMs)
  const target = 100 - pct
  const familyLabel = QUOTA_FAMILY_LABEL[spec.family]

  return (
    <MossTooltip content={missing ? `${familyLabel} ${spec.label} · 暂无读数` : `${familyLabel} ${spec.label} · 剩 ${pct}% · ${caption}`}>
      <div
        aria-label={missing ? `${familyLabel} ${spec.label} 暂无读数` : `${familyLabel} ${spec.label} 剩余 ${pct}%，${caption}`}
        className="flex min-w-[76px] shrink-0 flex-col items-center gap-1 px-0.5"
      >
        <span className="relative inline-flex size-11 items-center justify-center">
          <svg viewBox="0 0 44 44" className="absolute inset-0 size-full" aria-hidden="true">
            <circle cx={22} cy={22} r={RING_R} fill="none" stroke="var(--chart-track)" strokeWidth={3.5} />
            {!missing && pct > 0 && (
              <circle
                cx={22}
                cy={22}
                r={RING_R}
                fill="none"
                pathLength={100}
                stroke={quotaToneVar(tone)}
                strokeWidth={3.5}
                strokeLinecap="round"
                strokeDasharray={100}
                strokeDashoffset={target}
                transform="rotate(-90 22 22)"
                style={
                  {
                    '--ring-circ': '100',
                    '--ring-target': String(target),
                    animationDelay: `${delayMs}ms`,
                  } as CSSProperties
                }
                className="larry-ring-draw transition-[stroke-dashoffset] duration-300 ease-out motion-reduce:animate-none motion-reduce:transition-none"
              />
            )}
          </svg>
          <span
            className={cn(
              'relative font-mono text-[11.5px] font-semibold leading-none tabular-nums',
              missing ? 'text-muted-foreground' : exhausted ? 'text-crimson-ink' : 'text-foreground',
            )}
          >
            {missing ? '—' : `${pct}`}
          </span>
        </span>
        <span className="text-[11px] font-medium leading-none text-foreground/85">{spec.label}</span>
        <span
          className={cn(
            'whitespace-nowrap text-center text-[10.5px] leading-tight tabular-nums',
            exhausted ? `font-medium ${toneInkClass('err')}` : 'text-muted-foreground',
          )}
        >
          {missing ? '暂无' : caption}
        </span>
      </div>
    </MossTooltip>
  )
}

function SessionChip({ session }: Readonly<{ session: AgyAccountSession }>) {
  const brand = session.model_family === 'claude' ? 'claude' : 'agy'
  const isTerminal = session.source === 'terminal'
  const tip = [session.model ?? '模型未知', isTerminal ? '终端' : 'tmux', session.stale_account ? '待切换账号' : null]
    .filter(Boolean)
    .join(' · ')
  return (
    <MossTooltip content={tip}>
      <span
        aria-label={`${session.name} ${tip}`}
        className={cn(
          'inline-flex h-6 max-w-[220px] items-center gap-1.5 rounded-full border px-2 text-[11px]',
          session.stale_account
            ? 'border-amber-border/80 bg-amber-soft/60 text-amber-ink'
            : 'border-border/75 bg-card text-foreground/85',
        )}
      >
        <AgentIcon agent={brand} size="xs" showTooltip={false} />
        <span className="truncate font-mono font-medium">{session.name}</span>
        {isTerminal && <RiTerminalLine className="size-3 shrink-0 opacity-70" aria-hidden="true" />}
        {session.stale_account && <span className="shrink-0 font-medium">待切换账号</span>}
      </span>
    </MossTooltip>
  )
}

function AccountPanel({
  account,
  nowMs,
  index,
}: Readonly<{ account: AgyAccount; nowMs: number; index: number }>) {
  const fallbackOnly = isClaudeFallbackOnly(account)
  const staleCount = account.sessions.filter((s) => s.stale_account).length

  return (
    <div
      data-slot={`watch-agy-account-${account.account_key}`}
      className={cn(
        'flex min-w-0 flex-col gap-3.5 rounded-xl border p-4 transition-colors duration-200',
        account.is_active_login
          ? 'border-moss-border/60 bg-moss-soft/15'
          : 'border-border/80 bg-surface-stage/45 hover:border-border-control',
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
          <AgentIcon agent="agy" size="sm" showTooltip={false} />
          <span className="max-w-full truncate font-mono text-[13px] font-semibold text-foreground">
            {account.email_masked}
          </span>
          {account.plan_tier && (
            <span className="shrink-0 rounded-full border border-border/75 bg-card px-2 py-0.5 text-[10.5px] font-medium text-muted-foreground">
              {account.plan_tier}
            </span>
          )}
          {account.is_active_login && (
            <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-moss-border/65 bg-moss-soft/80 px-2 py-0.5 text-[10.5px] font-medium text-moss-ink">
              <span aria-hidden="true" className="relative inline-flex size-1.5 items-center justify-center">
                <span className="larry-dot-ping absolute inline-flex size-full rounded-full bg-moss motion-reduce:hidden" />
                <span className="relative inline-flex size-1.5 rounded-full bg-moss" />
              </span>
              当前登录
            </span>
          )}
        </div>
        <span className="shrink-0 pt-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
          {formatRelativeTime(account.observed_at_ms, { nowMs })}
        </span>
      </div>

      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        {FAMILIES.map((family, fIdx) => (
          <div
            key={family}
            className={cn('flex flex-col gap-2', fIdx > 0 && 'sm:border-l sm:border-border/60 sm:pl-4')}
          >
            <div className="flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
              <AgentIcon agent={family === 'claude' ? 'claude' : 'agy'} size="xs" showTooltip={false} />
              <span>{QUOTA_FAMILY_LABEL[family]}</span>
              {family === 'claude' && fallbackOnly && (
                <span className="rounded-md bg-muted/70 px-1.5 py-px text-[10px] font-medium text-muted-foreground">
                  临时兜底
                </span>
              )}
            </div>
            <div className="flex items-start gap-1">
              {QUOTA_METER_SPECS.filter((s) => s.family === family).map((spec, sIdx) => (
                <QuotaRingMeter
                  key={spec.key}
                  spec={spec}
                  bucket={account.buckets[spec.key]}
                  nowMs={nowMs}
                  delayMs={260 + index * 60 + (fIdx * 2 + sIdx) * 40}
                />
              ))}
            </div>
          </div>
        ))}
      </div>

      {account.sessions.length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5 border-t border-border/50 pt-3">
          <span className="mr-1 font-mono text-[11px] text-muted-foreground tabular-nums">
            {account.sessions.length} 会话{staleCount > 0 ? ` · ${staleCount} 待切` : ''}
          </span>
          {account.sessions.map((s) => (
            <SessionChip key={`${s.source}:${s.name}`} session={s} />
          ))}
        </div>
      )}
    </div>
  )
}

export function AgyAccountsCard({
  data,
  nowMs,
  className,
}: Readonly<{ data: AgyAccountsResponse; nowMs: number; className?: string }>) {
  const accounts = sortAccounts(data.accounts)
  const pending = data.migration.pending
  const lastFailover = data.recent_failovers[0]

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
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <RiAccountCircleLine className="size-4 text-primary" aria-hidden="true" />
          <h2 className="m-0 text-[14px] font-semibold text-foreground">账号与额度</h2>
          <span className="font-mono text-xs text-muted-foreground tabular-nums">{accounts.length}</span>
        </div>
        <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-[11.5px]">
          {lastFailover && (
            <MossTooltip content={`${lastFailover.session} · ${formatRelativeTime(lastFailover.at_ms, { nowMs })}`}>
              <span className="inline-flex min-w-0 items-center gap-1 text-muted-foreground">
                <RiArrowLeftRightLine className="size-3.5 shrink-0" aria-hidden="true" />
                <span className="truncate">
                  {lastFailover.from} → {lastFailover.to}
                </span>
              </span>
            </MossTooltip>
          )}
          {pending > 0 && (
            <span className="font-medium text-amber-ink">
              {pending} 个会话还在旧账号上，跟我说一声，空闲时我逐个切过去
            </span>
          )}
          {!data.tap_installed && <span className="text-muted-foreground">额度采集未启用</span>}
        </div>
      </div>

      {accounts.length > 0 ? (
        <div className={cn('grid grid-cols-1 gap-3', accounts.length > 1 && 'lg:grid-cols-2')}>
          {accounts.map((account, idx) => (
            <AccountPanel key={account.account_key} account={account} nowMs={nowMs} index={idx} />
          ))}
        </div>
      ) : (
        <div className="rounded-xl border border-dashed border-border/80 px-4 py-5 text-center text-xs text-muted-foreground">
          还没采到账号额度
        </div>
      )}
    </section>
  )
}
