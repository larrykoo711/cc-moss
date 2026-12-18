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

const CORNER_TINT_COLOR: Record<KpiTone, string> = {
  teal: 'var(--status-ok)',
  indigo: 'var(--status-info)',
  amber: 'var(--status-warn)',
  neutral: 'var(--muted-foreground)',
}

const IDLE_ECG_WAVE_PATH = [
  'M 0 28',
  'C 12 28, 18 28, 26 28',
  'C 31 28, 34 22, 38 22',
  'C 42 22, 44 33, 47 33',
  'C 51 33, 55 11, 59 11',
  'C 63 11, 66 34, 70 34',
  'C 74 34, 77 25, 82 25',
  'C 88 25, 94 28, 104 28',
  'C 116 28, 122 28, 130 28',
  'C 135 28, 138 22, 142 22',
  'C 146 22, 148 33, 151 33',
  'C 155 33, 159 11, 163 11',
  'C 167 11, 170 34, 174 34',
  'C 178 34, 181 25, 186 25',
  'C 192 25, 198 28, 208 28',
].join(' ')

const IDLE_ECG_AREA_PATH = `${IDLE_ECG_WAVE_PATH} L 208 44 L 0 44 Z`

const CONSTELLATION_NODES: readonly (readonly [number, number])[] = [
  [12, 29],
  [26, 14],
  [42, 27],
  [56, 10],
  [70, 25],
  [84, 13],
  [95, 24],
]

const CONSTELLATION_EDGES: readonly (readonly [number, number])[] = [
  [0, 1],
  [0, 2],
  [1, 2],
  [1, 3],
  [2, 3],
  [2, 4],
  [3, 4],
  [3, 5],
  [4, 5],
  [4, 6],
  [5, 6],
]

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

/**
 * Card 1 visualizer: dynamic sparkline bars + peak line when active, or
 * silky breathing neural ECG monitor when idle.
 */
function NeuralOscilloscopeVisual({
  spark,
  activeCount,
  color,
}: Readonly<{
  spark: readonly number[]
  activeCount: number
  color: string
}>) {
  const uid = useId().replaceAll(':', '')
  const clipId = `ecg-clip-${uid}`
  const gradId = `ecg-grad-${uid}`
  const barGradId = `ecg-bar-${uid}`
  const hasActiveSeries = activeCount > 0 && spark.length > 0 && spark.some((v) => v > 0)

  if (hasActiveSeries) {
    const width = 104
    const height = 44
    const gap = 3.5
    const barW = Math.max(4.5, (width - 8 - gap * (spark.length - 1)) / spark.length)
    const maxVal = Math.max(...spark, 1)
    const pts = spark.map((v, i) => {
      const x = Number((4 + i * (barW + gap) + barW / 2).toFixed(1))
      const norm = v > 0 ? Math.max(0.18, v / maxVal) : 0.06
      const y = Number((height - 5 - norm * (height - 14)).toFixed(1))
      return [x, y] as const
    })
    const curvePath = buildSmoothCurvePath(pts)
    const last = pts[pts.length - 1]!

    return (
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-[40px] w-[88px] shrink-0 overflow-visible 2xl:h-[44px] 2xl:w-[104px]"
        aria-hidden="true"
      >
        <defs>
          <linearGradient id={barGradId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor={color} stopOpacity="0.62" />
            <stop offset="100%" stopColor={color} stopOpacity="0.1" />
          </linearGradient>
        </defs>
        <line
          x1="2"
          y1="14"
          x2="102"
          y2="14"
          stroke="var(--border)"
          strokeOpacity="0.55"
          strokeDasharray="2 3"
        />
        <line
          x1="2"
          y1="28"
          x2="102"
          y2="28"
          stroke="var(--border)"
          strokeOpacity="0.55"
          strokeDasharray="2 3"
        />
        {spark.map((v, i) => {
          const x = Number((4 + i * (barW + gap)).toFixed(1))
          const norm = v > 0 ? Math.max(0.18, v / maxVal) : 0.08
          const h = Math.max(4, Math.round(norm * (height - 14)))
          const y = height - 4 - h
          return (
            <rect
              key={i}
              x={x}
              y={y}
              width={Number(barW.toFixed(1))}
              height={h}
              rx={2.2}
              fill={`url(#${barGradId})`}
            />
          )
        })}
        <path
          d={curvePath}
          fill="none"
          stroke={color}
          strokeWidth="1.65"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <circle
          cx={last[0]}
          cy={last[1]}
          r="5.5"
          fill={color}
          fillOpacity="0.24"
          className="larry-synapse-pulse"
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

  return (
    <svg
      viewBox="0 0 104 44"
      className="h-[40px] w-[88px] shrink-0 overflow-hidden 2xl:h-[44px] 2xl:w-[104px]"
      aria-hidden="true"
    >
      <defs>
        <clipPath id={clipId}>
          <rect x="0" y="0" width="104" height="44" rx="6" />
        </clipPath>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.26" />
          <stop offset="100%" stopColor={color} stopOpacity="0.01" />
        </linearGradient>
      </defs>
      <line
        x1="2"
        y1="14"
        x2="102"
        y2="14"
        stroke="var(--border)"
        strokeOpacity="0.55"
        strokeDasharray="2 3"
      />
      <line
        x1="2"
        y1="28"
        x2="102"
        y2="28"
        stroke="var(--border)"
        strokeOpacity="0.65"
        strokeDasharray="2 3"
      />
      <g clipPath={`url(#${clipId})`}>
        <g
          className="larry-wave-scroll"
          style={{ '--wave-shift': '-104px' } as CSSProperties}
        >
          <path d={IDLE_ECG_AREA_PATH} fill={`url(#${gradId})`} />
          <path
            d={IDLE_ECG_WAVE_PATH}
            fill="none"
            stroke={color}
            strokeWidth="1.7"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </g>
      </g>
      <line
        x1="96"
        y1="8"
        x2="96"
        y2="38"
        stroke={color}
        strokeOpacity="0.24"
        strokeWidth="1"
        strokeDasharray="2 2"
      />
      <circle
        cx="96"
        cy="28"
        r="5.2"
        fill={color}
        fillOpacity="0.22"
        className="larry-synapse-pulse"
      />
      <circle cx="96" cy="28" r="2.3" fill={color} stroke="var(--card)" strokeWidth="1.3" />
    </svg>
  )
}

/**
 * Card 2 visualizer: counter-rotating concentric orbital conduit with
 * lateral pipeline readiness segments.
 */
function OrbitalConduitVisual({
  doingCount,
  todoCounts,
  color,
}: Readonly<{
  doingCount: number
  todoCounts?: OverviewResponse['todo_counts']
  color: string
}>) {
  const total = todoCounts?.total ?? 0
  const laneWidths =
    total > 0 && todoCounts
      ? [
          Math.max(4, Math.round((todoCounts.backlog / total) * 24)),
          Math.max(4, Math.round((todoCounts.doing / total) * 24)),
          Math.max(4, Math.round((todoCounts.review / total) * 24)),
          Math.max(4, Math.round((todoCounts.done / total) * 24)),
        ]
      : [11, 18, 14, 22]

  return (
    <svg
      viewBox="0 0 92 46"
      className="h-[42px] w-[84px] shrink-0 overflow-visible 2xl:h-[46px] 2xl:w-[92px]"
      aria-hidden="true"
    >
      {/* Left micro pipeline readiness segments */}
      {laneWidths.map((w, idx) => {
        const y = 9 + idx * 8.5
        const segColor =
          idx === 3 ? 'var(--status-ok)' : idx === 1 ? color : 'var(--muted-foreground)'
        const segOpacity = total > 0 ? 0.78 : idx === 3 ? 0.65 : 0.34
        return (
          <g key={idx}>
            <rect
              x="2"
              y={y}
              width="26"
              height="3.2"
              rx="1.6"
              fill="var(--border)"
              fillOpacity="0.7"
            />
            <rect
              x="2"
              y={y}
              width={w}
              height="3.2"
              rx="1.6"
              fill={segColor}
              fillOpacity={segOpacity}
            />
          </g>
        )
      })}

      {/* Hairline conduit connector */}
      <line
        x1="31"
        y1="23"
        x2="43"
        y2="23"
        stroke={color}
        strokeOpacity="0.32"
        strokeWidth="1"
        strokeDasharray="2 2"
      />

      {/* Concentric orbital reticle centered at (64, 23) */}
      <circle
        cx="64"
        cy="23"
        r="20"
        fill={color}
        fillOpacity="0.08"
        className="larry-core-aura"
      />
      <circle
        cx="64"
        cy="23"
        r="19"
        fill="none"
        stroke={color}
        strokeOpacity="0.34"
        strokeWidth="1.2"
        strokeDasharray="3.5 3.5"
        className="larry-orbit-cw"
      />
      <g className="larry-orbit-ccw">
        <circle cx="64" cy="23" r="14.5" fill="transparent" />
        <circle
          cx="64"
          cy="23"
          r="13.8"
          fill="none"
          stroke={color}
          strokeOpacity="0.72"
          strokeWidth="1.7"
          strokeLinecap="round"
          strokeDasharray="20 14 10 43"
        />
        <circle cx="64" cy="9.2" r="1.9" fill={color} />
      </g>
      <circle
        cx="64"
        cy="23"
        r="8.5"
        fill="var(--card)"
        stroke="var(--border-control)"
        strokeOpacity="0.7"
        strokeWidth="1"
      />
      {doingCount > 0 ? (
        <>
          <circle
            cx="64"
            cy="23"
            r="5.2"
            fill={color}
            fillOpacity="0.24"
            className="larry-synapse-pulse"
          />
          <circle cx="64" cy="23" r="2.6" fill={color} />
        </>
      ) : (
        <path
          d="M 60.6 23.2 L 62.9 25.4 L 67.6 20.5"
          fill="none"
          stroke="var(--status-ok)"
          strokeWidth="1.75"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      )}
    </svg>
  )
}

/**
 * Card 3 visualizer: sweeping guardian shield radar with concentric rings
 * and precision shield core beacon.
 */
function GuardianRadarVisual({
  pendingAlert,
  slackOff,
  color,
}: Readonly<{
  pendingAlert: boolean
  slackOff: boolean
  color: string
}>) {
  const uid = useId().replaceAll(':', '')
  const sweepGradId = `radar-sweep-${uid}`

  return (
    <svg
      viewBox="0 0 92 46"
      className="h-[42px] w-[84px] shrink-0 overflow-visible 2xl:h-[46px] 2xl:w-[92px]"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={sweepGradId} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.34" />
          <stop offset="100%" stopColor={color} stopOpacity="0.02" />
        </linearGradient>
      </defs>

      {/* Left flank perimeter telemetry ticks */}
      <line
        x1="4"
        y1="23"
        x2="34"
        y2="23"
        stroke="var(--border)"
        strokeOpacity="0.6"
        strokeWidth="1"
        strokeDasharray="2 3"
      />
      {[10, 16, 22, 28].map((x, idx) => {
        const h = idx === 1 ? 10 : idx === 2 ? 14 : 7
        return (
          <rect
            key={x}
            x={x}
            y={23 - h / 2}
            width="2.4"
            height={h}
            rx="1.2"
            fill={color}
            fillOpacity={slackOff ? 0.2 : 0.34 + idx * 0.1}
          />
        )
      })}

      {/* Radar scope centered at (58, 23) */}
      <line
        x1="36"
        y1="23"
        x2="80"
        y2="23"
        stroke="var(--border)"
        strokeOpacity="0.55"
        strokeWidth="0.9"
      />
      <line
        x1="58"
        y1="2"
        x2="58"
        y2="44"
        stroke="var(--border)"
        strokeOpacity="0.55"
        strokeWidth="0.9"
      />
      <circle
        cx="58"
        cy="23"
        r="20"
        fill="none"
        stroke={color}
        strokeOpacity={slackOff ? 0.22 : 0.34}
        strokeWidth="1.15"
        strokeDasharray="3 3"
      />
      <circle
        cx="58"
        cy="23"
        r="13.5"
        fill="none"
        stroke={color}
        strokeOpacity={slackOff ? 0.18 : 0.28}
        strokeWidth="1"
      />

      {/* Smooth 360-degree radar sweep sector */}
      {!slackOff && (
        <g className="larry-radar-sweep">
          <circle cx="58" cy="23" r="20" fill="transparent" />
          <path d="M 58 23 L 58 3 A 20 20 0 0 1 75.3 13 Z" fill={`url(#${sweepGradId})`} />
          <line
            x1="58"
            y1="23"
            x2="58"
            y2="3"
            stroke={color}
            strokeOpacity="0.78"
            strokeWidth="1.25"
            strokeLinecap="round"
          />
        </g>
      )}

      {/* Alert target ping when approvals are waiting */}
      {pendingAlert && (
        <g>
          <circle
            cx="71"
            cy="14"
            r="4.5"
            fill={color}
            fillOpacity="0.28"
            className="larry-synapse-pulse"
          />
          <circle cx="71" cy="14" r="2" fill={color} />
        </g>
      )}

      {/* Precision geometric shield core */}
      <path
        d="M 58 15.6 L 64.2 18.2 V 23.1 C 64.2 27.1 61.5 29.8 58 31.1 C 54.5 29.8 51.8 27.1 51.8 23.1 V 18.2 Z"
        fill="var(--card)"
        stroke={color}
        strokeWidth="1.45"
        strokeLinejoin="round"
      />
      <circle
        cx="58"
        cy="23.2"
        r="2.3"
        fill={color}
        className={slackOff ? undefined : 'larry-synapse-pulse'}
      />
    </svg>
  )
}

/**
 * Card 4 visualizer: 7-node interconnected neural synaptic constellation over a
 * subtle rising coverage area and bottom index meter.
 */
function NeuralConstellationVisual({
  cacheHitPct,
  color,
}: Readonly<{
  cacheHitPct: number
  color: string
}>) {
  const uid = useId().replaceAll(':', '')
  const areaGradId = `constellation-area-${uid}`
  const clampedPct = Math.max(0, Math.min(100, cacheHitPct))
  const barWidth = Number(((clampedPct / 100) * 96).toFixed(1))

  return (
    <svg
      viewBox="0 0 104 46"
      className="h-[42px] w-[88px] shrink-0 overflow-visible 2xl:h-[46px] 2xl:w-[104px]"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={areaGradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.2" />
          <stop offset="100%" stopColor={color} stopOpacity="0.01" />
        </linearGradient>
      </defs>

      {/* Subtle rising memory coverage curve */}
      <path
        d="M 4 36 C 24 34, 42 27, 62 22 C 78 18, 90 15, 100 13 L 100 39 L 4 39 Z"
        fill={`url(#${areaGradId})`}
      />
      <path
        d="M 4 36 C 24 34, 42 27, 62 22 C 78 18, 90 15, 100 13"
        fill="none"
        stroke={color}
        strokeOpacity="0.42"
        strokeWidth="1.2"
        strokeLinecap="round"
      />

      {/* Delicate neural synapse edges */}
      {CONSTELLATION_EDGES.map(([a, b], idx) => {
        const na = CONSTELLATION_NODES[a]!
        const nb = CONSTELLATION_NODES[b]!
        return (
          <line
            key={idx}
            x1={na[0]}
            y1={na[1]}
            x2={nb[0]}
            y2={nb[1]}
            stroke={color}
            strokeOpacity="0.28"
            strokeWidth="1"
          />
        )
      })}

      {/* 7 staggered pulsing cortical nodes */}
      {CONSTELLATION_NODES.map(([nx, ny], idx) => (
        <g key={idx}>
          <circle
            cx={nx}
            cy={ny}
            r="4.4"
            fill={color}
            fillOpacity="0.22"
            className="larry-synapse-pulse"
            style={{ animationDelay: `${(idx * 0.42).toFixed(2)}s` }}
          />
          <circle
            cx={nx}
            cy={ny}
            r="2.1"
            fill={color}
            stroke="var(--card)"
            strokeWidth="0.95"
          />
        </g>
      ))}

      {/* Quantitative coverage hairline bar */}
      <rect x="4" y="42" width="96" height="2.6" rx="1.3" fill="var(--border)" fillOpacity="0.7" />
      <rect x="4" y="42" width={barWidth} height="2.6" rx="1.3" fill={color} fillOpacity="0.88" />
    </svg>
  )
}

interface OverviewKpiCardSpec {
  id: string
  label: string
  value: ReactNode
  subline: string
  icon: ReactNode
  tone: KpiTone
  alert: boolean
  pill: ReactNode
  visual: ReactNode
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
  const activeClones = data.kpis.active_clones.value
  const totalClones = data.clones.length
  const idleClones = Math.max(0, totalClones - activeClones)

  const doingCount = data.kpis.todos_doing.value
  const doneToday = data.hubs.deliverables_today
  const todoTotal = data.todo_counts?.total ?? data.hubs.tasks_total
  const doneTotal = data.todo_counts?.done ?? Math.max(0, todoTotal - doingCount)

  const effectivePendingCount = livePendingCount ?? data.kpis.slack_pending.value
  const slackOff = data.slack_enabled === false && effectivePendingCount === 0
  const pendingAlert = effectivePendingCount > 0

  const cacheHitPct = data.kpis.memory_health.cache_hit_pct
  const memoryAlert = data.kpis.memory_health.badge === '配额告警'

  const slackTone: KpiTone = slackOff ? 'neutral' : pendingAlert ? 'amber' : 'teal'

  const clonesSubline =
    activeClones > 0
      ? data.kpis.active_clones.meta_left || `共 ${totalClones} 会话 · ${activeClones} 活跃`
      : totalClones > 0
        ? `共 ${totalClones} 会话 · ${idleClones} 空闲待命`
        : '空闲待命 · 随时响应'

  const doingSubline =
    doingCount > 0
      ? `共 ${todoTotal} 项 · 已交差 ${doneTotal}`
      : doneToday > 0
        ? `今日已完成 ${doneToday} 项`
        : doneTotal > 0
          ? `已交差 ${doneTotal} 项 · 随时可接`
          : '随时可接新任务'

  const pendingSubline = pendingAlert
    ? `${effectivePendingCount} 条等待确认`
    : slackOff
      ? '本地独立运行'
      : '全通道免打扰守护'

  const memorySubline = memoryAlert
    ? `MEMORY ${data.kpis.memory_health.memory_pct}% · 偏满`
    : '已索引 · 实时同步'

  const cards: readonly OverviewKpiCardSpec[] = [
    {
      id: 'active-clones',
      label: '在忙会话',
      value: activeClones,
      subline: clonesSubline,
      icon: <RiPulseLine className="size-3.5" aria-hidden="true" />,
      tone: 'teal',
      alert: false,
      pill: (
        <StatusPill tone="moss" size="xs" dot pulse={activeClones > 0}>
          {activeClones > 0 ? '运行中' : '待命中'}
        </StatusPill>
      ),
      visual: (
        <NeuralOscilloscopeVisual
          spark={data.kpis.active_clones.spark}
          activeCount={activeClones}
          color="var(--status-ok)"
        />
      ),
      tooltip: joinTooltipParts(
        data.kpis.active_clones.meta_left,
        data.kpis.active_clones.meta_right,
      ),
      href: '/work?tab=todos',
    },
    {
      id: 'todos-doing',
      label: '进行中',
      value: doingCount,
      subline: doingSubline,
      icon: <RiKanbanView2 className="size-3.5" aria-hidden="true" />,
      tone: 'indigo',
      alert: false,
      pill: (
        <StatusPill tone={doingCount > 0 ? 'indigo' : 'moss'} size="xs" dot>
          {doingCount > 0 ? '处理中' : '队列畅通'}
        </StatusPill>
      ),
      visual: (
        <OrbitalConduitVisual
          doingCount={doingCount}
          todoCounts={data.todo_counts}
          color="var(--status-info)"
        />
      ),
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
      subline: pendingSubline,
      icon: <RiShieldCheckLine className="size-3.5" aria-hidden="true" />,
      tone: slackTone,
      alert: pendingAlert,
      pill:
        pendingAlert && stepUpSec !== null && stepUpSec > 0 ? (
          <StatusPill tone="amber" size="xs" dot pulse mono>
            {stepUpSec}s
          </StatusPill>
        ) : pendingAlert ? (
          <StatusPill tone="amber" size="xs" dot pulse>
            待你拍板
          </StatusPill>
        ) : slackOff ? (
          <span className="inline-flex items-center gap-1 rounded-full border border-border bg-surface-stage px-2 py-0.5 text-xs font-medium text-muted-foreground">
            <RiSlackLine className="size-3 shrink-0" aria-hidden="true" />
            <span>未接入</span>
          </span>
        ) : (
          <StatusPill tone="moss" size="xs" dot>
            守护正常
          </StatusPill>
        ),
      visual: (
        <GuardianRadarVisual
          pendingAlert={pendingAlert}
          slackOff={slackOff}
          color={
            slackOff
              ? 'var(--muted-foreground)'
              : pendingAlert
                ? 'var(--status-warn)'
                : 'var(--status-ok)'
          }
        />
      ),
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
      value: `${cacheHitPct.toFixed(1)}%`,
      subline: memorySubline,
      icon: <RiDatabase2Line className="size-3.5" aria-hidden="true" />,
      tone: memoryAlert ? 'amber' : 'teal',
      alert: memoryAlert,
      pill: (
        <StatusPill tone={memoryAlert ? 'amber' : 'moss'} size="xs" dot>
          {memoryAlert ? '配额偏满' : '索引完备'}
        </StatusPill>
      ),
      visual: (
        <NeuralConstellationVisual
          cacheHitPct={cacheHitPct}
          color={memoryAlert ? 'var(--status-warn)' : 'var(--status-ok)'}
        />
      ),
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
              'group larry-board-card-enter relative flex w-full cursor-pointer flex-col justify-between gap-3 overflow-hidden rounded-2xl border p-4 text-left shadow-[var(--shadow-card)] transition-[border-color,background-color,box-shadow,transform] duration-150 ease-out hover:shadow-[var(--shadow-hover)] enabled:active:scale-[0.98] motion-reduce:animate-none motion-reduce:active:scale-100',
              card.alert
                ? 'border-warning-border bg-warning-bg/45 hover:border-warning'
                : 'border-border/90 bg-card hover:border-border-control',
            ].join(' ')}
          >
            {/* Soft corner ambient tint that warms subtly on hover */}
            <span
              aria-hidden="true"
              className="pointer-events-none absolute -top-12 -right-12 size-36 rounded-full opacity-60 transition-opacity duration-300 delay-0 group-hover:opacity-100 group-hover:delay-[120ms]"
              style={{
                background: `radial-gradient(circle, color-mix(in srgb, ${CORNER_TINT_COLOR[card.tone]} 14%, transparent) 0%, transparent 70%)`,
              }}
            />

            <div className="relative flex items-center justify-between gap-2">
              <span className="inline-flex min-w-0 items-center gap-2">
                <span
                  aria-hidden="true"
                  className={[
                    'inline-flex size-[30px] shrink-0 items-center justify-center rounded-lg border transition-colors duration-200',
                    ICON_TONE_CLASS[card.tone],
                  ].join(' ')}
                >
                  {card.icon}
                </span>
                <span className="truncate text-xs font-medium text-muted-foreground transition-colors duration-200 group-hover:text-foreground">
                  {card.label}
                </span>
              </span>
              <span className="shrink-0">{card.pill}</span>
            </div>

            <div className="relative flex items-end justify-between gap-2">
              <div className="min-w-0 flex-1">
                <div
                  className={[
                    'font-mono text-[26px] leading-none font-semibold tracking-tight tabular-nums 2xl:text-[30px]',
                    card.alert ? 'text-warning-foreground' : 'text-foreground',
                  ].join(' ')}
                >
                  {card.value}
                </div>
                <div className="mt-1.5 truncate text-xs leading-tight text-muted-foreground">
                  {card.subline}
                </div>
              </div>
              {card.visual}
            </div>
          </button>
        </MossTooltip>
      ))}
    </section>
  )
}
