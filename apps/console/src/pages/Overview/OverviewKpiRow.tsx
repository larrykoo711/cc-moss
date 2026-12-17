import {
  RiDatabase2Line,
  RiKanbanView2,
  RiPulseLine,
  RiShieldCheckLine,
  RiSlackLine,
} from '@remixicon/react'
import { useId, type CSSProperties, type ReactNode } from 'react'
import { MossTooltip, StatusPill } from '../../components/larry-ui'
import type { OverviewResponse } from '../../lib/types'

export interface OverviewKpiRowProps {
  data: OverviewResponse
  stepUpSec: number | null
  livePendingCount?: number
  onNavigate: (href: string) => void
}

type KpiTone = 'primary' | 'moss' | 'amber' | 'neutral'

const ICON_TONE_CLASS: Record<KpiTone, string> = {
  primary: 'border-primary-border/60 bg-primary-soft text-primary-ink',
  moss: 'border-moss-border/60 bg-moss-soft text-moss-ink',
  amber: 'border-amber-border/70 bg-amber-soft text-amber-ink',
  neutral: 'border-border bg-surface-stage text-muted-foreground',
}

const DOT_TONE_CLASS: Record<KpiTone, string> = {
  primary: 'bg-primary',
  moss: 'bg-moss',
  amber: 'bg-amber',
  neutral: 'bg-subtle',
}

function buildSmoothCurvePath(pts: readonly (readonly [number, number])[]): string {
  if (pts.length === 0) return ''
  if (pts.length === 1) return `M ${pts[0]![0]} ${pts[0]![1]}`
  let path = `M ${pts[0]![0]} ${pts[0]![1]}`
  for (let i = 1; i < pts.length; i++) {
    const prev = pts[i - 1]!
    const curr = pts[i]!
    const midX = Number(((prev[0] + curr[0]) / 2).toFixed(1))
    path += ` C ${midX} ${prev[1]}, ${midX} ${curr[1]}, ${curr[0]} ${curr[1]}`
  }
  return path
}

function VividSparkline({
  data,
  mode,
  color,
  live,
}: Readonly<{
  data: readonly number[]
  mode: 'bar' | 'area'
  color: string
  live: boolean
}>) {
  const gradId = useId().replaceAll(':', '')
  if (!data.length) return null

  const width = 124
  const height = 42
  const allZero = data.every((v) => v <= 0)
  const max = Math.max(...data, 1)
  const min = mode === 'area' ? Math.min(...data) * 0.88 : 0
  const span = Math.max(max - min, 1)

  if (mode === 'bar') {
    const gap = 3.5
    const barW = Math.max(4.5, (width - gap * (data.length - 1)) / data.length)
    return (
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-[42px] w-[116px] shrink-0 overflow-visible sm:w-[124px]"
        aria-hidden="true"
      >
        {data.map((v, i) => {
          const isLast = i === data.length - 1
          const norm = allZero ? 0.1 : Math.max(0.14, (v - min) / span)
          const h = Math.round(norm * (height - 4))
          const x = Number((i * (barW + gap)).toFixed(1))
          const y = height - h
          const barOpacity = allZero
            ? 0.22
            : isLast
              ? 1
              : 0.36 + (i / Math.max(data.length - 1, 1)) * 0.42
          return (
            <rect
              key={i}
              x={x}
              y={y}
              width={Number(barW.toFixed(1))}
              height={h}
              rx={3}
              fill={color}
              opacity={barOpacity}
              className="transition-opacity duration-150 group-hover:opacity-100"
            />
          )
        })}
      </svg>
    )
  }

  const pts = data.map((v, i) => {
    const x = data.length === 1 ? width - 4 : 2 + (i / (data.length - 1)) * (width - 6)
    const y = allZero ? height - 6 : height - 5 - ((v - min) / span) * (height - 12)
    return [Number(x.toFixed(1)), Number(y.toFixed(1))] as const
  })

  const linePath = buildSmoothCurvePath(pts)
  const first = pts[0]!
  const last = pts[pts.length - 1]!
  const areaPath = `${linePath} L ${last[0]} ${height} L ${first[0]} ${height} Z`

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="h-[42px] w-[116px] shrink-0 overflow-visible sm:w-[124px]"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.32" />
          <stop offset="100%" stopColor={color} stopOpacity="0.02" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill={`url(#${gradId})`} />
      <path
        d={linePath}
        fill="none"
        stroke={color}
        strokeWidth="2.2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      {live && !allZero && (
        <circle
          cx={last[0]}
          cy={last[1]}
          r="6.5"
          fill={color}
          opacity="0.22"
          className="dot-live motion-reduce:animate-none"
        />
      )}
      <circle
        cx={last[0]}
        cy={last[1]}
        r="3"
        fill={color}
        stroke="var(--card)"
        strokeWidth="1.5"
      />
    </svg>
  )
}

interface OverviewKpiCardSpec {
  id: string
  label: string
  value: ReactNode
  icon: ReactNode
  tone: KpiTone
  live: boolean
  alert: boolean
  spark: readonly number[]
  sparkMode: 'bar' | 'area'
  sparkColor: string
  trailing?: ReactNode
  tooltip?: string
  href: string
}

function joinTooltipParts(...parts: Array<string | null | undefined>): string | undefined {
  const clean = parts.map((p) => p?.trim()).filter((p): p is string => Boolean(p))
  return clean.length > 0 ? clean.join(' · ') : undefined
}

export function OverviewKpiRow({
  data,
  stepUpSec,
  livePendingCount,
  onNavigate,
}: Readonly<OverviewKpiRowProps>) {
  const effectivePendingCount = livePendingCount ?? data.kpis.slack_pending.value
  const slackOff = data.slack_enabled === false && effectivePendingCount === 0
  const pendingAlert = effectivePendingCount > 0
  const memoryAlert = data.kpis.memory_health.badge === '配额告警'

  const slackTone: KpiTone = slackOff ? 'neutral' : pendingAlert ? 'amber' : 'moss'

  const cards: readonly OverviewKpiCardSpec[] = [
    {
      id: 'active-clones',
      label: '在忙会话',
      value: data.kpis.active_clones.value,
      icon: <RiPulseLine className="size-4" aria-hidden="true" />,
      tone: 'moss',
      live: data.kpis.active_clones.value > 0,
      alert: false,
      spark: data.kpis.active_clones.spark,
      sparkMode: 'bar',
      sparkColor: 'var(--moss)',
      tooltip: joinTooltipParts(
        data.kpis.active_clones.meta_left,
        data.kpis.active_clones.meta_right,
      ),
      href: '/work?tab=todos',
    },
    {
      id: 'todos-doing',
      label: '进行中',
      value: data.kpis.todos_doing.value,
      icon: <RiKanbanView2 className="size-4" aria-hidden="true" />,
      tone: 'primary',
      live: data.kpis.todos_doing.value > 0,
      alert: false,
      spark: data.kpis.todos_doing.spark,
      sparkMode: 'bar',
      sparkColor: 'var(--primary)',
      tooltip: joinTooltipParts(
        data.kpis.todos_doing.meta_left,
        data.kpis.todos_doing.meta_right,
      ),
      href: '/work?tab=todos',
    },
    {
      id: 'slack-pending',
      label: 'Slack 待批',
      value: effectivePendingCount,
      icon: <RiShieldCheckLine className="size-4" aria-hidden="true" />,
      tone: slackTone,
      live: pendingAlert,
      alert: pendingAlert,
      spark: data.kpis.slack_pending.spark,
      sparkMode: 'bar',
      sparkColor: pendingAlert
        ? 'var(--amber)'
        : slackOff
          ? 'var(--border-control)'
          : 'var(--moss)',
      trailing:
        pendingAlert && stepUpSec !== null && stepUpSec > 0 ? (
          <StatusPill tone="amber" size="xs" dot pulse mono>
            {stepUpSec}s
          </StatusPill>
        ) : slackOff ? (
          <RiSlackLine className="size-3.5 text-subtle/60" aria-hidden="true" />
        ) : undefined,
      tooltip: slackOff
        ? 'Slack 未接入'
        : joinTooltipParts(
            data.kpis.slack_pending.meta_left,
            data.kpis.slack_pending.meta_right,
          ),
      href: '/status?tab=audit&view=slack_pending',
    },
    {
      id: 'memory-health',
      label: '记忆覆盖',
      value: `${data.kpis.memory_health.cache_hit_pct.toFixed(1)}%`,
      icon: <RiDatabase2Line className="size-4" aria-hidden="true" />,
      tone: memoryAlert ? 'amber' : 'moss',
      live: memoryAlert || data.kpis.memory_health.cache_hit_pct > 0,
      alert: memoryAlert,
      spark: data.kpis.memory_health.spark,
      sparkMode: 'area',
      sparkColor: memoryAlert ? 'var(--amber)' : 'var(--moss)',
      trailing: memoryAlert ? (
        <StatusPill tone="amber" size="xs" dot pulse>
          配额
        </StatusPill>
      ) : undefined,
      tooltip: `MEMORY ${data.kpis.memory_health.memory_pct}% · USER ${data.kpis.memory_health.user_pct}%`,
      href: '/memory',
    },
  ]

  return (
    <section
      aria-label="核心运行指标"
      className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4"
    >
      {cards.map((card, idx) => (
        <MossTooltip key={card.id} content={card.tooltip}>
          <button
            type="button"
            data-slot="metric-spark-card"
            onClick={() => onNavigate(card.href)}
            style={{ '--stagger-ms': `${idx * 35}ms` } as CSSProperties}
            className={[
              'group larry-board-card-enter flex w-full cursor-pointer flex-col justify-between gap-3 rounded-[var(--r-card)] border px-4 py-3.5 text-left shadow-[var(--shadow-card)] transition-[transform,border-color,box-shadow] duration-150 delay-0 hover:delay-[90ms] hover:-translate-y-0.5 hover:border-primary-border/60 hover:shadow-[var(--shadow-hover)] motion-reduce:animate-none motion-reduce:transform-none',
              card.alert
                ? 'larry-alert-glow border-amber-border bg-gradient-to-b from-amber-soft/90 via-card to-card'
                : 'border-border bg-card',
            ].join(' ')}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex min-w-0 items-center gap-2.5">
                <span
                  aria-hidden="true"
                  className={[
                    'relative inline-flex size-8 shrink-0 items-center justify-center rounded-[9px] border transition-transform duration-150 delay-0 group-hover:delay-[90ms] group-hover:scale-105 motion-reduce:transform-none',
                    ICON_TONE_CLASS[card.tone],
                    card.alert && 'larry-icon-breathe motion-reduce:animate-none',
                  ]
                    .filter(Boolean)
                    .join(' ')}
                >
                  {card.icon}
                  {card.live && (
                    <span className="absolute -top-0.5 -right-0.5 flex size-2.5 items-center justify-center">
                      {card.alert && (
                        <span
                          className={[
                            'larry-dot-ping absolute inline-flex size-full rounded-full motion-reduce:hidden',
                            DOT_TONE_CLASS[card.tone],
                          ].join(' ')}
                        />
                      )}
                      <span
                        className={[
                          'relative inline-flex size-2 rounded-full border-[1.5px] border-card',
                          DOT_TONE_CLASS[card.tone],
                          !card.alert && 'dot-live motion-reduce:animate-none',
                        ]
                          .filter(Boolean)
                          .join(' ')}
                      />
                    </span>
                  )}
                </span>
                <span className="truncate text-xs font-medium text-muted-foreground transition-colors group-hover:text-foreground">
                  {card.label}
                </span>
              </span>
              {card.trailing}
            </div>

            <div className="flex items-end justify-between gap-2">
              <span
                className={[
                  'font-mono text-[28px] leading-none font-bold tracking-[-0.03em] tabular-nums',
                  card.alert ? 'text-amber-ink' : 'text-foreground',
                ].join(' ')}
              >
                {card.value}
              </span>
              <VividSparkline
                data={card.spark}
                mode={card.sparkMode}
                color={card.sparkColor}
                live={card.live}
              />
            </div>
          </button>
        </MossTooltip>
      ))}
    </section>
  )
}
