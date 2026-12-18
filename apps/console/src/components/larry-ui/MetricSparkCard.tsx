import { useId, type ReactNode } from 'react'
import { StatusPill, type StatusPillTone } from './StatusPill'

export interface MetricSparkCardProps {
  label: string
  value: ReactNode
  icon?: ReactNode
  iconTone?: 'primary' | 'moss' | 'amber' | 'crimson' | 'indigo' | 'neutral'
  badge?: ReactNode
  badgeTone?: StatusPillTone
  badgeMono?: boolean
  spark?: readonly number[]
  sparkMode?: 'bar' | 'area'
  sparkColor?: string
  metaLeft?: ReactNode
  metaRight?: ReactNode
  alert?: boolean
  valueTone?: 'default' | 'amber' | 'crimson' | 'moss' | 'primary'
  onClick?: () => void
  className?: string
}

const VALUE_TONE_CLASS = {
  default: 'text-foreground',
  amber: 'text-amber-ink',
  crimson: 'text-crimson-ink',
  moss: 'text-moss-ink',
  primary: 'text-primary-ink',
} as const

const ICON_TONE_CLASS = {
  primary: 'bg-primary-soft text-primary-ink border-primary-border/50',
  moss: 'bg-moss-soft text-moss-ink border-moss-border/50',
  amber: 'bg-amber-soft text-amber-ink border-amber-border/50',
  crimson: 'bg-crimson-soft text-crimson-ink border-crimson-border/50',
  indigo: 'bg-indigo-soft text-indigo-ink border-indigo-border/50',
  neutral: 'bg-surface-stage text-muted-foreground border-border',
} as const

function AdaptiveSparkline({
  data,
  mode,
  color,
}: Readonly<{
  data: readonly number[]
  mode: 'bar' | 'area'
  color: string
}>) {
  const gradId = useId().replaceAll(':', '')
  if (!data.length) return null

  const width = 112
  const height = 34
  const max = Math.max(...data, 1)
  const min = mode === 'area' ? Math.min(...data) * 0.88 : 0
  const span = Math.max(max - min, 1)

  if (mode === 'bar') {
    const gap = 3
    const barW = Math.max(4, (width - gap * (data.length - 1)) / data.length)
    return (
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-[34px] w-[108px] shrink-0 overflow-visible"
        aria-hidden="true"
      >
        {data.map((v, i) => {
          const norm = Math.max(0.12, (v - min) / span)
          const h = Math.round(norm * (height - 4))
          const x = i * (barW + gap)
          const y = height - h
          const isLast = i === data.length - 1
          return (
            <rect
              key={i}
              x={x}
              y={y}
              width={barW}
              height={h}
              rx={2.5}
              fill={color}
              opacity={isLast ? 1 : 0.42 + (i / data.length) * 0.35}
            />
          )
        })}
      </svg>
    )
  }

  const pts = data.map((v, i) => {
    const x = data.length === 1 ? width : (i / (data.length - 1)) * width
    const y = height - 3 - ((v - min) / span) * (height - 8)
    return [Number(x.toFixed(1)), Number(y.toFixed(1))] as const
  })

  const linePath = pts.map(([x, y], idx) => `${idx === 0 ? 'M' : 'L'} ${x} ${y}`).join(' ')
  const areaPath = `${linePath} L ${width} ${height} L 0 ${height} Z`
  const last = pts[pts.length - 1]!

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="h-[34px] w-[108px] shrink-0 overflow-visible"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.28" />
          <stop offset="100%" stopColor={color} stopOpacity="0.02" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill={`url(#${gradId})`} />
      <path
        d={linePath}
        fill="none"
        stroke={color}
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <circle cx={last[0]} cy={last[1]} r="2.75" fill={color} />
    </svg>
  )
}

export function MetricSparkCard({
  label,
  value,
  icon,
  iconTone = 'neutral',
  badge,
  badgeTone = 'neutral',
  badgeMono = false,
  spark,
  sparkMode = 'bar',
  sparkColor = 'var(--primary)',
  metaLeft,
  metaRight,
  alert = false,
  valueTone = 'default',
  onClick,
  className,
}: Readonly<MetricSparkCardProps>) {
  const content = (
    <>
      <div className="flex items-center justify-between gap-2 text-xs text-muted-foreground">
        <span className="inline-flex min-w-0 items-center gap-2 font-medium">
          {icon && (
            <span
              aria-hidden="true"
              className={[
                'inline-flex size-6 shrink-0 items-center justify-center rounded-[7px] border',
                ICON_TONE_CLASS[iconTone],
              ].join(' ')}
            >
              {icon}
            </span>
          )}
          <span className="truncate">{label}</span>
        </span>
        {badge !== undefined && badge !== null && (
          <StatusPill tone={badgeTone} size="xs" mono={badgeMono}>
            {badge}
          </StatusPill>
        )}
      </div>

      <div className="flex items-end justify-between gap-2 pt-0.5">
        <span
          className={[
            'text-[26px] font-bold leading-none tracking-[-0.03em] tabular-nums',
            VALUE_TONE_CLASS[valueTone],
          ].join(' ')}
        >
          {value}
        </span>
        {spark && spark.length > 0 && (
          <AdaptiveSparkline data={spark} mode={sparkMode} color={sparkColor} />
        )}
      </div>

      {(metaLeft || metaRight) && (
        <div className="flex items-center justify-between gap-2 pt-1 text-xs text-muted-foreground">
          <span className="truncate">{metaLeft}</span>
          <span className="shrink-0 truncate">{metaRight}</span>
        </div>
      )}
    </>
  )

  const baseClass = [
    'flex w-full flex-col gap-1.5 rounded-[var(--r-card)] border p-4 text-left shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform] duration-150',
    alert
      ? 'border-amber-border bg-gradient-to-b from-amber-soft via-card to-card'
      : 'border-border bg-card',
    className,
  ]
    .filter(Boolean)
    .join(' ')

  if (onClick) {
    return (
      <button
        type="button"
        data-slot="metric-spark-card"
        onClick={onClick}
        className={[
          baseClass,
          'cursor-pointer delay-0 hover:delay-[90ms] hover:-translate-y-0.5 hover:border-primary-border hover:shadow-[var(--shadow-hover)] enabled:active:scale-[0.98] motion-reduce:hover:translate-y-0 motion-reduce:active:scale-100',
        ].join(' ')}
      >
        {content}
      </button>
    )
  }

  return (
    <div data-slot="metric-spark-card" className={baseClass}>
      {content}
    </div>
  )
}
