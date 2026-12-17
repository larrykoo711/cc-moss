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

type KpiTone = 'teal' | 'indigo' | 'amber' | 'neutral'

const ICON_TONE_CLASS: Record<KpiTone, string> = {
  teal: 'border-status-teal-border/60 bg-status-teal-bg text-status-teal',
  indigo: 'border-status-indigo-border/60 bg-status-indigo-bg text-status-indigo',
  amber: 'border-warning-border bg-warning-bg text-warning-foreground',
  neutral: 'border-border bg-surface-stage text-muted-foreground',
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

function ZeroStateBaseline({ label }: Readonly<{ label: string }>) {
  return (
    <div
      data-slot="kpi-zero-baseline"
      className="flex w-[104px] shrink-0 flex-col items-end justify-end gap-1.5 pb-0.5 sm:w-[116px]"
    >
      <span className="text-[11px] leading-none font-medium text-muted-foreground">{label}</span>
      <span className="block h-[3px] w-full rounded-full bg-muted" aria-hidden="true" />
    </div>
  )
}

function CoverageMeter({
  pct,
  color,
  label,
}: Readonly<{
  pct: number
  color: string
  label: string
}>) {
  const clamped = Math.max(0, Math.min(100, pct))
  return (
    <div
      data-slot="kpi-coverage-meter"
      className="flex w-[104px] shrink-0 flex-col items-end justify-end gap-1.5 pb-0.5 sm:w-[116px]"
    >
      <span className="text-[11px] leading-none font-medium text-muted-foreground">{label}</span>
      <span
        className="block h-1.5 w-full overflow-hidden rounded-full bg-muted"
        aria-hidden="true"
      >
        <span
          className="block h-full origin-left rounded-full transition-transform duration-300 motion-reduce:transition-none"
          style={{
            width: '100%',
            transform: `scaleX(${(clamped / 100).toFixed(3)})`,
            backgroundColor: color,
          }}
        />
      </span>
    </div>
  )
}

function KpiSparkline({
  data,
  mode,
  color,
  numericValue,
  zeroLabel,
  flatLabel,
}: Readonly<{
  data: readonly number[]
  mode: 'bar' | 'area'
  color: string
  numericValue: number
  zeroLabel: string
  flatLabel?: string
}>) {
  const gradId = useId().replaceAll(':', '')
  const hasSeries = data.length > 0
  const allZero = !hasSeries || data.every((v) => v <= 0)

  // Honest zero-state representation: never render misleading bars or dashes when value is 0
  if (numericValue <= 0 || allZero) {
    return <ZeroStateBaseline label={zeroLabel} />
  }

  const max = Math.max(...data)
  const min = Math.min(...data)

  // Flat constant series on coverage gauges renders a crisp horizontal meter instead of a floating dot
  if (mode === 'area' && max - min < 1) {
    return (
      <CoverageMeter
        pct={numericValue}
        color={color}
        label={flatLabel ?? '运行平稳'}
      />
    )
  }

  const width = 112
  const height = 34

  if (mode === 'bar') {
    const gap = 3.5
    const barW = Math.max(4.5, (width - gap * (data.length - 1)) / data.length)
    const span = Math.max(max, 1)
    return (
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-[34px] w-[104px] shrink-0 overflow-visible sm:w-[112px]"
        aria-hidden="true"
      >
        {data.map((v, i) => {
          const x = Number((i * (barW + gap)).toFixed(1))
          const isPositive = v > 0
          const isLast = i === data.length - 1
          if (!isPositive) {
            return (
              <rect
                key={i}
                x={x}
                y={height - 2.5}
                width={Number(barW.toFixed(1))}
                height={2.5}
                rx={1.25}
                fill="var(--border)"
                opacity={0.75}
              />
            )
          }
          const norm = Math.max(0.18, v / span)
          const h = Math.max(4, Math.round(norm * (height - 2)))
          const y = height - h
          const barOpacity = isLast
            ? 0.96
            : 0.34 + (i / Math.max(data.length - 1, 1)) * 0.42
          return (
            <rect
              key={i}
              x={x}
              y={y}
              width={Number(barW.toFixed(1))}
              height={h}
              rx={2.5}
              fill={color}
              opacity={barOpacity}
              className="transition-opacity duration-200 group-hover:opacity-100"
            />
          )
        })}
      </svg>
    )
  }

  const floor = Math.max(0, min * 0.92)
  const span = Math.max(max - floor, 1)
  const pts = data.map((v, i) => {
    const x = data.length === 1 ? width - 3 : 2 + (i / (data.length - 1)) * (width - 5)
    const y = height - 4 - ((v - floor) / span) * (height - 9)
    return [Number(x.toFixed(1)), Number(y.toFixed(1))] as const
  })

  const linePath = buildSmoothCurvePath(pts)
  const first = pts[0]!
  const last = pts[pts.length - 1]!
  const areaPath = `${linePath} L ${last[0]} ${height} L ${first[0]} ${height} Z`

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="h-[34px] w-[104px] shrink-0 overflow-visible sm:w-[112px]"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.2" />
          <stop offset="100%" stopColor={color} stopOpacity="0.01" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill={`url(#${gradId})`} />
      <path
        d={linePath}
        fill="none"
        stroke={color}
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <circle
        cx={last[0]}
        cy={last[1]}
        r="2.6"
        fill={color}
        stroke="var(--card)"
        strokeWidth="1.4"
      />
    </svg>
  )
}

interface OverviewKpiCardSpec {
  id: string
  label: string
  value: ReactNode
  numericValue: number
  icon: ReactNode
  tone: KpiTone
  alert: boolean
  spark: readonly number[]
  sparkMode: 'bar' | 'area'
  sparkColor: string
  zeroLabel: string
  flatLabel?: string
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

  const slackTone: KpiTone = slackOff ? 'neutral' : pendingAlert ? 'amber' : 'teal'

  const cards: readonly OverviewKpiCardSpec[] = [
    {
      id: 'active-clones',
      label: '在忙会话',
      value: data.kpis.active_clones.value,
      numericValue: data.kpis.active_clones.value,
      icon: <RiPulseLine className="size-4" aria-hidden="true" />,
      tone: 'teal',
      alert: false,
      spark: data.kpis.active_clones.spark,
      sparkMode: 'bar',
      sparkColor: 'var(--status-ok)',
      zeroLabel: '空闲待命',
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
      numericValue: data.kpis.todos_doing.value,
      icon: <RiKanbanView2 className="size-4" aria-hidden="true" />,
      tone: 'indigo',
      alert: false,
      spark: data.kpis.todos_doing.spark,
      sparkMode: 'bar',
      sparkColor: 'var(--status-info)',
      zeroLabel: '全部清空',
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
      numericValue: effectivePendingCount,
      icon: <RiShieldCheckLine className="size-4" aria-hidden="true" />,
      tone: slackTone,
      alert: pendingAlert,
      spark: data.kpis.slack_pending.spark,
      sparkMode: 'bar',
      sparkColor: pendingAlert ? 'var(--status-warn)' : 'var(--status-ok)',
      zeroLabel: slackOff ? '未接入' : '无待批',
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
      numericValue: data.kpis.memory_health.cache_hit_pct,
      icon: <RiDatabase2Line className="size-4" aria-hidden="true" />,
      tone: memoryAlert ? 'amber' : 'teal',
      alert: memoryAlert,
      spark: data.kpis.memory_health.spark,
      sparkMode: 'area',
      sparkColor: memoryAlert ? 'var(--status-warn)' : 'var(--status-ok)',
      zeroLabel: '待索引',
      flatLabel: memoryAlert ? '空间偏满' : '索引完备',
      trailing: memoryAlert ? (
        <StatusPill tone="amber" size="xs" dot>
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
              'group larry-board-card-enter flex w-full cursor-pointer flex-col justify-between gap-3.5 rounded-2xl border p-4 text-left shadow-[var(--shadow-card)] transition-[border-color,background-color,box-shadow] duration-200 hover:shadow-[var(--shadow-hover)] motion-reduce:animate-none',
              card.alert
                ? 'border-warning-border bg-warning-bg/45 hover:border-warning'
                : 'border-border bg-card hover:border-border-control',
            ].join(' ')}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex min-w-0 items-center gap-2.5">
                <span
                  aria-hidden="true"
                  className={[
                    'inline-flex size-8 shrink-0 items-center justify-center rounded-lg border transition-colors duration-200',
                    ICON_TONE_CLASS[card.tone],
                  ].join(' ')}
                >
                  {card.icon}
                </span>
                <span className="truncate text-xs font-medium text-muted-foreground transition-colors duration-200 group-hover:text-foreground">
                  {card.label}
                </span>
              </span>
              {card.trailing}
            </div>

            <div className="flex items-end justify-between gap-3">
              <span
                className={[
                  'font-mono text-[28px] leading-none font-semibold tracking-tight tabular-nums',
                  card.alert ? 'text-warning-foreground' : 'text-foreground',
                ].join(' ')}
              >
                {card.value}
              </span>
              <KpiSparkline
                data={card.spark}
                mode={card.sparkMode}
                color={card.sparkColor}
                numericValue={card.numericValue}
                zeroLabel={card.zeroLabel}
                flatLabel={card.flatLabel}
              />
            </div>
          </button>
        </MossTooltip>
      ))}
    </section>
  )
}
