import {
  RiArrowUpCircleLine,
  RiArrowUpLine,
  RiCheckLine,
  RiCpuLine,
  RiFileCopyLine,
  RiFolderShield2Line,
  RiHardDrive2Line,
  RiLoader4Line,
  RiPulseLine,
  RiRadarLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiTerminalBoxLine,
  RiTerminalLine,
  RiTimeLine,
  RiToolsLine,
} from '@remixicon/react'
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { CcMossIcon } from '../../components/CcMossIcon'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import { MossTooltip, PopConfirm, useDashboardRefresh } from '../../components/larry-ui'
import { api } from '../../lib/api'
import { cn } from '../../lib/cn'
import { formatRelativeTime } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import { activeAccount, quotaToneVar, tightestBucket, QUOTA_FAMILY_LABEL } from '../../lib/agyQuota'
import type {
  AgyAccountsResponse,
  AgyQuotaRefreshResponse,
  RuntimeItem,
  RuntimeWatchResponse,
  WatchModuleStatus,
} from '../../lib/types'
import { AgyAccountsCard } from './AgyAccountsCard'
import { useActionCooldown } from '../../lib/useActionCooldown'

export interface WatchPageProps {
  botName?: string
  headerCenter?: ReactNode
  quotaRefreshing?: boolean
  onRefreshQuota?: () => Promise<AgyQuotaRefreshResponse | void>
  onAlertCountChange?: (count: number) => void
}

type VisualTone = 'moss' | 'amber' | 'crimson' | 'neutral'

interface HealthRingDatum {
  id: string
  label: string
  percent: number
  valueText: string
  color: string
}

interface HygieneDockItem {
  id: string
  caption: string
  tooltipTitle: string
  statusText: string
  kind: 'claude' | 'agy' | 'toolkit' | 'alias' | 'tcc'
  ok: boolean
  alert?: boolean
}

interface MaintenanceWindowSpan {
  leftPct: number
  widthPct: number
}

const TIMELINE_TICKS = ['00:00', '06:00', '12:00', '18:00', '24:00'] as const
const TIMELINE_HOUR_GUIDES = Array.from({ length: 23 }, (_, idx) => idx + 1)

const HEALTH_BEZEL_TICKS = Array.from({ length: 48 }, (_, idx) => {
  const isMajor = idx % 4 === 0
  const angle = (idx * 7.5 - 90) * (Math.PI / 180)
  const cx = 88
  const cy = 88
  const rOuter = 84.5
  const rInner = isMajor ? 79 : 81.2
  return {
    idx,
    isMajor,
    x1: Number((cx + rInner * Math.cos(angle)).toFixed(2)),
    y1: Number((cy + rInner * Math.sin(angle)).toFixed(2)),
    x2: Number((cx + rOuter * Math.cos(angle)).toFixed(2)),
    y2: Number((cy + rOuter * Math.sin(angle)).toFixed(2)),
  }
})

const DISK_MINI_TICKS = Array.from({ length: 12 }, (_, idx) => {
  const angle = (idx * 30 - 90) * (Math.PI / 180)
  const cx = 22
  const cy = 22
  return {
    idx,
    x1: Number((cx + 11.4 * Math.cos(angle)).toFixed(2)),
    y1: Number((cy + 11.4 * Math.sin(angle)).toFixed(2)),
    x2: Number((cx + 12.8 * Math.cos(angle)).toFixed(2)),
    y2: Number((cy + 12.8 * Math.sin(angle)).toFixed(2)),
  }
})

const SYNAPSE_NODE_COORDS = [
  { x: 10, y: 22 },
  { x: 27, y: 12 },
  { x: 44, y: 21 },
  { x: 61, y: 11 },
  { x: 78, y: 18 },
] as const

const SYNAPSE_BRIDGE_PATH = SYNAPSE_NODE_COORDS.map((p, idx) =>
  `${idx === 0 ? 'M' : 'L'} ${p.x} ${p.y}`,
).join(' ')

function staggerStyle(ms: number): CSSProperties {
  return { '--stagger-ms': `${ms}ms` } as CSSProperties
}

function statusToTone(status: string): VisualTone {
  if (
    status === 'alert' ||
    status === 'unlinked_sessions' ||
    status === 'missing' ||
    status === 'urgent' ||
    status === 'broken'
  ) {
    return 'crimson'
  }
  if (
    status === 'warn' ||
    status === 'update_available' ||
    status === 'outdated_sessions' ||
    status === 'outdated' ||
    status === 'incomplete'
  ) {
    return 'amber'
  }
  if (status === 'idle' || status === 'not_installed' || status === 'unknown') {
    return 'neutral'
  }
  return 'moss'
}

function runtimeTone(item: RuntimeItem): VisualTone {
  if (!item.installed || item.status === 'missing') return 'neutral'
  if (item.unlinked_sessions > 0) return 'crimson'
  if (item.update_available || item.stale_sessions > 0) return 'amber'
  return statusToTone(item.status)
}

function hookLabel(raw: string): string {
  switch (raw) {
    case 'current':
    case 'ok':
      return '正常'
    case 'outdated':
      return '待更新'
    case 'incomplete':
      return '不完整'
    case 'broken':
      return '异常'
    case 'not_installed':
      return '未安装'
    default:
      return raw
  }
}

function watchStatusLabel(status: string): string {
  if (status === 'ok') return '正常'
  if (status === 'warn') return '需关注'
  if (status === 'alert') return '告警'
  return '待机'
}

function watchShortLabel(mod: WatchModuleStatus): string {
  switch (mod.id) {
    case 'session_lifecycle':
      return '会话'
    case 'runtime_binary':
      return '运行时'
    case 'env_hygiene':
      return '环境'
    case 'disk_resource':
      return '磁盘'
    case 'quota_skills':
      return '技能'
    default:
      return mod.label
  }
}

function runtimeShortLabel(item: RuntimeItem): string {
  if (item.id === 'agy') return 'Antigravity'
  if (item.id === 'claude') return 'Claude Code'
  if (item.id === 'cc-moss') return 'cc-moss'
  if (item.id === 'tmux') return 'tmux'
  return item.label
}

function runtimeMicroLabel(item: RuntimeItem): string {
  if (item.id === 'agy') return 'AGY'
  if (item.id === 'claude') return 'Claude'
  if (item.id === 'cc-moss') return 'cc-moss'
  if (item.id === 'tmux') return 'tmux'
  return item.label
}

/** Shorten shared dot-delimited prefix for compact inline version diffs (e.g. v2.1.348 -> 351). */
function formatCompactVersionDiff(
  current: string,
  latest: string,
): { display: string; full: string } {
  const full = `${current} → ${latest}`
  const currParts = current.split('.')
  const nextParts = latest.split('.')
  if (
    currParts.length === nextParts.length &&
    currParts.length >= 2 &&
    currParts.slice(0, -1).join('.') === nextParts.slice(0, -1).join('.')
  ) {
    return {
      display: `${current} → ${nextParts[nextParts.length - 1]}`,
      full,
    }
  }
  return { display: full, full }
}

/** Parse maintenance window strings like "03:00-05:00" into 24h percentage spans. */
function parseMaintenanceWindow(raw?: string | null): {
  label: string
  spans: readonly MaintenanceWindowSpan[]
} {
  const fallbackLabel = '03:00–05:00'
  const fallbackSpans: readonly MaintenanceWindowSpan[] = [{ leftPct: (3 / 24) * 100, widthPct: (2 / 24) * 100 }]
  if (!raw || !raw.trim()) {
    return { label: fallbackLabel, spans: fallbackSpans }
  }
  const match = raw.trim().match(/^(\d{1,2}):(\d{2})\s*[-–~]\s*(\d{1,2}):(\d{2})$/)
  if (!match) {
    return { label: raw.trim(), spans: fallbackSpans }
  }
  const sh = Math.min(24, Math.max(0, Number(match[1])))
  const sm = Math.min(59, Math.max(0, Number(match[2])))
  const eh = Math.min(24, Math.max(0, Number(match[3])))
  const em = Math.min(59, Math.max(0, Number(match[4])))
  const pad = (n: number) => String(n).padStart(2, '0')
  const label = `${pad(sh)}:${pad(sm)}–${pad(eh)}:${pad(em)}`
  const startMin = sh * 60 + sm
  const endMin = eh * 60 + em
  const totalMin = 24 * 60

  if (endMin > startMin) {
    return {
      label,
      spans: [
        {
          leftPct: (startMin / totalMin) * 100,
          widthPct: Math.max(4, ((endMin - startMin) / totalMin) * 100),
        },
      ],
    }
  }
  if (endMin < startMin) {
    return {
      label,
      spans: [
        { leftPct: (startMin / totalMin) * 100, widthPct: ((totalMin - startMin) / totalMin) * 100 },
        { leftPct: 0, widthPct: Math.max(2, (endMin / totalMin) * 100) },
      ],
    }
  }
  return { label, spans: fallbackSpans }
}

function autoUpgradeGateMeta(
  mode: string,
  disableClaude: boolean,
  disableAgy?: boolean,
): { label: string; detail: string } {
  const suppressed = [disableClaude ? 'Claude' : null, disableAgy ? 'AGY' : null].filter(Boolean)
  const suffix = suppressed.length > 0 ? ` · 已抑制 ${suppressed.join('/')} 自升` : ''
  if (mode === 'window') {
    return { label: '空闲放行', detail: `维护窗内 0 忙碌会话自动平滑升级${suffix}` }
  }
  if (mode === 'off') {
    return { label: '仅手动', detail: `关闭自动升级，由手动触发执行${suffix}` }
  }
  return { label: 'Slack 确认', detail: `检测到新版本后推送 Slack 确认${suffix}` }
}

function toneDotBgClass(tone: VisualTone): string {
  if (tone === 'crimson') return 'bg-crimson'
  if (tone === 'amber') return 'bg-amber'
  if (tone === 'moss') return 'bg-moss'
  return 'bg-muted-foreground/55'
}

function toneIconTintClass(tone: VisualTone): string {
  if (tone === 'crimson') return 'text-crimson-ink'
  if (tone === 'amber') return 'text-amber-ink'
  if (tone === 'moss') return 'text-moss-ink'
  return 'text-muted-foreground'
}

/** Crisp 36x36 brand icon tile without overlapping corner status dots. */
function RuntimeBrandGlyph({ item }: Readonly<{ item: RuntimeItem }>) {
  const inner =
    item.id === 'claude' ? (
      <AgentIcon agent="claude" size="sm" showTooltip={false} />
    ) : item.id === 'agy' ? (
      <AgentIcon agent="agy" size="sm" showTooltip={false} />
    ) : item.id === 'cc-moss' ? (
      <CcMossIcon className="block size-5 shrink-0" />
    ) : (
      <RiTerminalBoxLine className="size-4.5 text-foreground/80" aria-hidden="true" />
    )

  return (
    <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-xl border border-border/80 bg-card shadow-2xs">
      {inner}
    </span>
  )
}

function HygieneDockGlyph({ kind }: Readonly<{ kind: HygieneDockItem['kind'] }>) {
  if (kind === 'claude') return <AgentIcon agent="claude" size="sm" showTooltip={false} />
  if (kind === 'agy') return <AgentIcon agent="agy" size="sm" showTooltip={false} />
  const Icon =
    kind === 'toolkit' ? RiToolsLine : kind === 'alias' ? RiTerminalLine : RiFolderShield2Line
  return (
    <span className="inline-flex size-5.5 shrink-0 items-center justify-center rounded-[6px] border border-border/80 bg-card text-foreground/80">
      <Icon className="size-3.5" aria-hidden="true" />
    </span>
  )
}

/** Compact 18x18 brand mark for the 2x2 runtime status pill grid in KPI Card 4. */
function RuntimeMicroGlyph({ item }: Readonly<{ item: RuntimeItem }>) {
  if (item.id === 'claude') return <AgentIcon agent="claude" size="xs" showTooltip={false} />
  if (item.id === 'agy') return <AgentIcon agent="agy" size="xs" showTooltip={false} />
  if (item.id === 'cc-moss') {
    return (
      <span className="inline-flex size-4.5 shrink-0 items-center justify-center rounded-[5px] border border-border/75 bg-card">
        <CcMossIcon className="block size-3 shrink-0" />
      </span>
    )
  }
  return (
    <span className="inline-flex size-4.5 shrink-0 items-center justify-center rounded-[5px] border border-border/75 bg-surface-stage text-foreground/80">
      <RiTerminalBoxLine className="size-3" aria-hidden="true" />
    </span>
  )
}

/** Crisp 88x36 live telemetry pulse waveform for the Active Sessions KPI card. */
function SessionPulseWaveform({
  runningCount,
  tone,
}: Readonly<{
  runningCount: number
  tone: VisualTone
}>) {
  const gradId = `watch-pulse-${useId().replaceAll(':', '')}`
  const isIdle = runningCount <= 0
  const strokeColor = isIdle
    ? 'var(--status-slate)'
    : tone === 'crimson'
      ? 'var(--status-err)'
      : tone === 'amber'
        ? 'var(--status-warn)'
        : 'var(--status-ok)'

  const wavePath = isIdle
    ? 'M 2 24 L 34 24 L 39 21 L 44 26 L 49 24 L 82 24'
    : 'M 2 25 L 14 25 L 19 21 L 24 27 L 31 9 L 38 29 L 44 18 L 50 25 L 61 25 L 67 14 L 73 25 L 82 20'
  const areaPath = `${wavePath} L 82 35 L 2 35 Z`
  const tipY = isIdle ? 24 : 20

  return (
    <svg
      width={88}
      height={36}
      viewBox="0 0 88 36"
      aria-hidden="true"
      className="h-9 w-[88px] shrink-0 overflow-visible"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={strokeColor} stopOpacity={isIdle ? 0.12 : 0.24} />
          <stop offset="100%" stopColor={strokeColor} stopOpacity={0} />
        </linearGradient>
      </defs>
      <line
        x1={2}
        y1={25}
        x2={84}
        y2={25}
        stroke="var(--border)"
        strokeWidth={1}
        strokeDasharray="2 3"
      />
      <path d={areaPath} fill={`url(#${gradId})`} />
      <path
        d={wavePath}
        pathLength={100}
        fill="none"
        stroke={strokeColor}
        strokeWidth={1.85}
        strokeLinecap="round"
        strokeLinejoin="round"
        strokeDasharray={100}
        style={{ '--ring-circ': '100', '--ring-target': '0' } as CSSProperties}
        className="larry-ring-draw motion-reduce:animate-none"
      />
      {!isIdle && (
        <circle
          cx={82}
          cy={tipY}
          r={5.5}
          fill={strokeColor}
          fillOpacity={0.22}
          className="larry-synapse-pulse motion-reduce:animate-none"
        />
      )}
      <circle
        cx={82}
        cy={tipY}
        r={2.75}
        fill={strokeColor}
        stroke="var(--card)"
        strokeWidth={1.4}
      />
    </svg>
  )
}

/** 5-node connected SVG synapse chain visualizing the 5 environment hooks in real time. */
function HygieneSynapseChain({ items }: Readonly<{ items: readonly HygieneDockItem[] }>) {
  const hasAlert = items.some((item) => item.alert)
  const hasWarn = items.some((item) => !item.ok)
  const bridgeColor = hasAlert
    ? 'var(--status-err)'
    : hasWarn
      ? 'var(--status-warn)'
      : 'var(--status-ok)'

  return (
    <svg
      width={88}
      height={36}
      viewBox="0 0 88 36"
      aria-hidden="true"
      className="h-9 w-[88px] shrink-0 overflow-visible"
    >
      {SYNAPSE_NODE_COORDS.map((pt, idx) => (
        <line
          key={idx}
          x1={pt.x}
          y1={pt.y + 4}
          x2={pt.x}
          y2={33}
          stroke="var(--border)"
          strokeWidth={0.9}
          strokeDasharray="1.5 2"
        />
      ))}
      <path
        d={SYNAPSE_BRIDGE_PATH}
        fill="none"
        stroke="var(--border-control)"
        strokeWidth={1.35}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d={SYNAPSE_BRIDGE_PATH}
        pathLength={100}
        fill="none"
        stroke={bridgeColor}
        strokeOpacity={0.55}
        strokeWidth={1.35}
        strokeLinecap="round"
        strokeLinejoin="round"
        strokeDasharray={100}
        style={{ '--ring-circ': '100', '--ring-target': '0' } as CSSProperties}
        className="larry-ring-draw motion-reduce:animate-none"
      />
      {SYNAPSE_NODE_COORDS.map((pt, idx) => {
        const hook = items[idx]
        const nodeColor = hook?.alert
          ? 'var(--status-err)'
          : hook && !hook.ok
            ? 'var(--status-warn)'
            : 'var(--status-ok)'
        return (
          <g key={hook?.id ?? idx}>
            <circle
              cx={pt.x}
              cy={pt.y}
              r={6}
              fill={nodeColor}
              fillOpacity={0.2}
              style={{ animationDelay: `${idx * 220}ms` }}
              className="larry-synapse-pulse motion-reduce:animate-none"
            />
            <circle
              cx={pt.x}
              cy={pt.y}
              r={3.2}
              fill={nodeColor}
              stroke="var(--card)"
              strokeWidth={1.4}
            />
          </g>
        )
      })}
    </svg>
  )
}

/** Precision 44x44 radial mini capacity arc for the Available Disk KPI card. */
function DiskMiniCapacityArc({
  usedPct,
  usedColor,
}: Readonly<{
  usedPct: number
  usedColor: string
}>) {
  const size = 44
  const cx = 22
  const cy = 22
  const r = 16.5
  const strokeWidth = 3.8
  const clamped = Math.max(0, Math.min(100, usedPct))
  const circumference = Number((2 * Math.PI * r).toFixed(2))
  const dashOffset = Number((circumference * (1 - clamped / 100)).toFixed(2))

  return (
    <div className="relative inline-flex size-11 shrink-0 items-center justify-center select-none">
      <svg
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
        aria-hidden="true"
        className="shrink-0 overflow-visible"
      >
        <g className="text-muted-foreground/30">
          {DISK_MINI_TICKS.map((tick) => (
            <line
              key={tick.idx}
              x1={tick.x1}
              y1={tick.y1}
              x2={tick.x2}
              y2={tick.y2}
              stroke="currentColor"
              strokeWidth={0.9}
              strokeLinecap="round"
            />
          ))}
        </g>
        <circle
          cx={cx}
          cy={cy}
          r={r}
          fill="none"
          stroke="var(--chart-track)"
          strokeWidth={strokeWidth}
        />
        {clamped > 0 && (
          <circle
            cx={cx}
            cy={cy}
            r={r}
            fill="none"
            stroke={usedColor}
            strokeWidth={strokeWidth}
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={dashOffset}
            transform={`rotate(-90 ${cx} ${cy})`}
            style={
              {
                '--ring-circ': String(circumference),
                '--ring-target': String(dashOffset),
              } as CSSProperties
            }
            className="larry-ring-draw transition-[stroke-dashoffset] duration-300 ease-out motion-reduce:transition-none"
          />
        )}
      </svg>
      <span className="pointer-events-none absolute inset-0 flex items-center justify-center font-mono text-[9.5px] leading-none font-semibold text-foreground tabular-nums">
        {Math.round(clamped)}%
      </span>
    </div>
  )
}

/** Precision 48-tick cockpit concentric 3-ring health dial with ambient aura & glowing live endpoints. */
function HealthConcentricRings({
  rings,
  overallPct,
  hoveredIndex,
  onHoverIndexChange,
}: Readonly<{
  rings: readonly HealthRingDatum[]
  overallPct: number
  hoveredIndex: number | null
  onHoverIndexChange: (idx: number | null) => void
}>) {
  const auraId = `watch-aura-${useId().replaceAll(':', '')}`
  const size = 176
  const cx = size / 2
  const cy = size / 2
  const strokeWidth = 8.5
  const radii = [71, 58, 45] as const

  const activeRing =
    hoveredIndex !== null && hoveredIndex >= 0 && hoveredIndex < rings.length
      ? rings[hoveredIndex]
      : null

  const centerPrimary = activeRing ? activeRing.valueText : `${overallPct}%`
  const centerLabel = activeRing ? activeRing.label : '综合健康'
  const auraColor = activeRing
    ? activeRing.color
    : overallPct >= 85
      ? 'var(--status-ok)'
      : overallPct >= 65
        ? 'var(--status-warn)'
        : 'var(--status-err)'

  return (
    <div
      className="relative inline-flex shrink-0 items-center justify-center select-none"
      onPointerLeave={() => onHoverIndexChange(null)}
    >
      <svg
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
        role="img"
        aria-label={`系统健康度 ${overallPct}%`}
        className="shrink-0 overflow-visible"
      >
        <defs>
          <radialGradient id={auraId} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor={auraColor} stopOpacity={0.22} />
            <stop offset="62%" stopColor={auraColor} stopOpacity={0.07} />
            <stop offset="100%" stopColor={auraColor} stopOpacity={0} />
          </radialGradient>
        </defs>

        {/* Subtle ambient aura breathing behind the central readout */}
        <circle
          cx={cx}
          cy={cy}
          r={38}
          fill={`url(#${auraId})`}
          className="larry-core-aura motion-reduce:animate-none"
        />

        {/* Ultra-fine outer orbital hairline */}
        <circle
          cx={cx}
          cy={cy}
          r={86.5}
          fill="none"
          stroke="var(--border-control)"
          strokeOpacity={0.45}
          strokeWidth={0.9}
          strokeDasharray="2 5"
          className="larry-orbit-cw motion-reduce:animate-none"
        />

        {/* Precision 48-tick cockpit dial bezel */}
        <g aria-hidden="true" className="text-muted-foreground">
          {HEALTH_BEZEL_TICKS.map((tick) => (
            <line
              key={tick.idx}
              x1={tick.x1}
              y1={tick.y1}
              x2={tick.x2}
              y2={tick.y2}
              stroke="currentColor"
              strokeWidth={tick.isMajor ? 1.2 : 0.8}
              strokeOpacity={tick.isMajor ? 0.44 : 0.2}
              strokeLinecap="round"
            />
          ))}
        </g>

        {rings.slice(0, 3).map((ring, idx) => {
          const r = radii[idx]!
          const clamped = Math.max(0, Math.min(100, ring.percent))
          const circumference = Number((2 * Math.PI * r).toFixed(2))
          const dashOffset = Number((circumference * (1 - clamped / 100)).toFixed(2))
          const isDimmed = hoveredIndex !== null && hoveredIndex !== idx
          const endAngle = (clamped / 100) * 2 * Math.PI - Math.PI / 2
          const endX = Number((cx + r * Math.cos(endAngle)).toFixed(2))
          const endY = Number((cy + r * Math.sin(endAngle)).toFixed(2))

          return (
            <g
              key={ring.id}
              style={{ opacity: isDimmed ? 0.24 : 1 }}
              onPointerEnter={() => onHoverIndexChange(idx)}
              className="cursor-pointer transition-opacity duration-150 motion-reduce:transition-none"
            >
              <circle
                cx={cx}
                cy={cy}
                r={r}
                fill="none"
                stroke={ring.color}
                strokeOpacity={0.14}
                strokeWidth={strokeWidth}
              />
              {clamped > 0 && (
                <>
                  <circle
                    cx={cx}
                    cy={cy}
                    r={r}
                    fill="none"
                    stroke={ring.color}
                    strokeWidth={strokeWidth}
                    strokeLinecap="round"
                    strokeDasharray={circumference}
                    strokeDashoffset={dashOffset}
                    transform={`rotate(-90 ${cx} ${cy})`}
                    style={
                      {
                        '--ring-circ': String(circumference),
                        '--ring-target': String(dashOffset),
                        animationDelay: `${idx * 90}ms`,
                      } as CSSProperties
                    }
                    className="larry-ring-draw transition-[stroke-dashoffset] duration-300 ease-out motion-reduce:transition-none"
                  />
                  {/* Glowing live endpoint beacon on each active telemetry arc */}
                  <circle
                    cx={endX}
                    cy={endY}
                    r={5.8}
                    fill={ring.color}
                    fillOpacity={0.28}
                    style={{ animationDelay: `${idx * 260}ms` }}
                    className="larry-synapse-pulse motion-reduce:animate-none"
                  />
                  <circle
                    cx={endX}
                    cy={endY}
                    r={3.1}
                    fill={ring.color}
                    stroke="var(--card)"
                    strokeWidth={1.45}
                  />
                </>
              )}
            </g>
          )
        })}
      </svg>

      <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center text-center">
        <span className="font-mono text-[24px] leading-none font-bold tracking-tight text-foreground tabular-nums">
          {centerPrimary}
        </span>
        <span className="mt-1 text-[11px] font-medium text-muted-foreground">{centerLabel}</span>
      </div>
    </div>
  )
}

type WatchSnapshot = RuntimeWatchResponse & { disable_agy_autoupdater?: boolean }

let cachedWatchSnapshot: WatchSnapshot | null = null
let cachedAgyAccounts: AgyAccountsResponse | null = null

export function WatchPage({
  headerCenter,
  quotaRefreshing = false,
  onRefreshQuota,
  onAlertCountChange,
}: Readonly<WatchPageProps>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [data, setData] = useState<WatchSnapshot | null>(() => cachedWatchSnapshot)
  const [loading, setLoading] = useState(() => cachedWatchSnapshot === null)
  const [checking, setChecking] = useState(false)
  const [reconciling, setReconciling] = useState(false)
  const [dispatchingTarget, setDispatchingTarget] = useState<string | null>(null)
  const [hoveredHealthRing, setHoveredHealthRing] = useState<number | null>(null)
  const [copiedRuntimeId, setCopiedRuntimeId] = useState<string | null>(null)
  const [nowDate, setNowDate] = useState(() => new Date())
  const [error, setError] = useState<string | null>(null)
  const [agyAccounts, setAgyAccounts] = useState<AgyAccountsResponse | null>(
    () => cachedAgyAccounts,
  )
  const abortRef = useRef<AbortController | null>(null)
  const copyTimerRef = useRef<number | null>(null)

  const checkCooldown = useActionCooldown('watch:check-updates', 30)
  const reconcileCooldown = useActionCooldown('watch:reconcile', 30)
  const upgradeAllCooldown = useActionCooldown('watch:upgrade:all', 60)
  const upgradeClaudeCooldown = useActionCooldown('watch:upgrade:claude', 60)
  const upgradeAgyCooldown = useActionCooldown('watch:upgrade:agy', 60)

  useEffect(() => {
    const timer = window.setInterval(() => {
      setNowDate(new Date())
    }, 60_000)
    return () => {
      window.clearInterval(timer)
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current)
      }
    }
  }, [])

  const loadWatch = useCallback(
    async (silent = false) => {
      abortRef.current?.abort()
      const controller = new AbortController()
      abortRef.current = controller
      if (!silent && cachedWatchSnapshot === null) setLoading(true)
      void api
        .getAgyAccounts(controller.signal)
        .then((res) => {
          if (controller.signal.aborted) return
          cachedAgyAccounts = res
          setAgyAccounts(res)
        })
        .catch(() => {
          // Keep the last good accounts snapshot; the card is auxiliary.
        })
      try {
        const res = await api.getRuntimeWatch(controller.signal)
        if (!controller.signal.aborted) {
          cachedWatchSnapshot = res
          setData(res)
          setError(null)
          onAlertCountChange?.(res.alert_count)
        }
      } catch (err) {
        if (!controller.signal.aborted) {
          setError(err instanceof Error ? err.message : '加载巡检状态失败')
        }
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    },
    [onAlertCountChange],
  )

  useEffect(() => {
    void loadWatch(cachedWatchSnapshot !== null)
    return () => abortRef.current?.abort()
  }, [loadWatch])

  useDashboardRefresh(() => loadWatch(true), { mode: 'auto', label: '刷新运行巡检' })

  const handleRefreshQuota = useCallback(async (): Promise<AgyQuotaRefreshResponse | void> => {
    const res = onRefreshQuota ? await onRefreshQuota() : await api.refreshAgyQuota()
    if (res?.accounts) {
      cachedAgyAccounts = res.accounts
      setAgyAccounts(res.accounts)
    }
    return res
  }, [onRefreshQuota])

  const handleCopyPath = useCallback(async (runtimeId: string, path: string, label: string) => {
    try {
      await navigator.clipboard.writeText(path)
      setCopiedRuntimeId(runtimeId)
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current)
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedRuntimeId((prev) => (prev === runtimeId ? null : prev))
      }, 1800)
      notify.success(`已复制 ${label} 路径`, { description: path, id: `moss-copy-${runtimeId}` })
    } catch {
      notify.error('无法访问剪贴板', { description: path, id: `moss-copy-${runtimeId}` })
    }
  }, [])

  const watchSearchItems = useMemo<PageSearchItem[]>(() => {
    const items: PageSearchItem[] = []
    for (const mod of data?.watches ?? []) {
      items.push({
        id: `watch:${mod.id}`,
        title: watchShortLabel(mod),
        subtitle: mod.summary,
        group: 'watch',
        badge: watchStatusLabel(mod.status),
        keywords: [mod.id, mod.label, mod.summary].filter(Boolean),
        icon: <RiRadarLine className="size-4" aria-hidden="true" />,
        onSelect: () => {
          const target =
            document.querySelector(`[data-slot="watch-station-${mod.id}"]`) ??
            document.querySelector('[data-slot="watch-health-card"]')
          target?.scrollIntoView({ behavior: 'smooth', block: 'center' })
        },
      })
    }
    return items
  }, [data?.watches])

  usePageSearch({
    placeholder: '搜索巡检项…',
    items: watchSearchItems,
    groupLabels: { watch: '巡检' },
  })

  const handleCheckUpdates = useCallback(async () => {
    if (checking || checkCooldown.active) return
    if (!guardAction('检查上游版本')) return
    setChecking(true)
    const pending = notify.loading('我去核查上游版本…', { id: 'moss-watch-check' })
    try {
      const res = await api.checkRuntimeWatch()
      cachedWatchSnapshot = res
      setData(res)
      onAlertCountChange?.(res.alert_count)
      const foundUpgradeable = res.runtimes.some(
        (r) => r.update_available || r.unlinked_sessions > 0,
      )
      if (!foundUpgradeable) {
        checkCooldown.trigger()
      }
      pending.settle.success('上游版本查完了', {
        description: res.message,
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('检查更新失败', {
        description: err instanceof Error ? err.message : undefined,
      })
    } finally {
      setChecking(false)
    }
  }, [checking, checkCooldown, guardAction, onAlertCountChange])

  const handleReconcile = useCallback(async () => {
    if (reconciling || reconcileCooldown.active) return
    if (!guardAction('修复环境配置')) return
    setReconciling(true)
    const pending = notify.loading('我去校准本机环境…', { id: 'moss-watch-reconcile' })
    try {
      const res = await api.reconcileRuntimeEnv()
      reconcileCooldown.trigger()
      pending.settle.success('本机环境校准好了', { description: res.message })
      await loadWatch(true)
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('没能校准本机环境', {
        description: err instanceof Error ? err.message : undefined,
      })
      throw err
    } finally {
      setReconciling(false)
    }
  }, [reconciling, reconcileCooldown, guardAction, loadWatch])

  const handleDispatchUpgrade = useCallback(
    async (target: 'all' | 'claude' | 'agy' = 'all') => {
      if (dispatchingTarget !== null) return
      if (!guardAction('升级运行时')) return
      setDispatchingTarget(target)
      const pending = notify.loading('我去准备升级运行时…', {
        id: `moss-watch-upgrade-${target}`,
      })
      try {
        await api.dispatchRuntimeUpgrade(target)
        if (target === 'all') {
          upgradeAllCooldown.trigger()
          upgradeClaudeCooldown.trigger()
          upgradeAgyCooldown.trigger()
        } else if (target === 'claude') {
          upgradeClaudeCooldown.trigger()
        } else {
          upgradeAgyCooldown.trigger()
        }
        const targetLabel =
          target === 'claude' ? 'Claude Code' : target === 'agy' ? 'Antigravity' : '运行时'
        pending.settle.success(
          target === 'all' ? '我开始平滑升级运行时了' : `我开始升级 ${targetLabel} 了`,
          {
            description: '验完签名后平滑切换，结果发你 Slack。',
          },
        )
      } catch (err) {
        if (isNetworkFrozenError(err)) {
          pending.dismiss()
          return
        }
        pending.settle.error('暂时没能开始升级', {
          description: err instanceof Error ? err.message : undefined,
        })
        throw err
      } finally {
        setDispatchingTarget(null)
      }
    },
    [
      dispatchingTarget,
      guardAction,
      upgradeAllCooldown,
      upgradeClaudeCooldown,
      upgradeAgyCooldown,
    ],
  )

  const hygieneIssueCount = data?.hygiene.issues.length ?? 0
  const hygieneNeedsAction = hygieneIssueCount > 0
  const upgradeableRuntimes = useMemo(
    () => (data?.runtimes ?? []).filter((r) => r.update_available || r.unlinked_sessions > 0),
    [data?.runtimes],
  )
  const anyUpgradeable = upgradeableRuntimes.length > 0

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        {hygieneNeedsAction && (
          <PopConfirm
            side="bottom"
            align="end"
            title={`修复这 ${hygieneIssueCount} 项环境？`}
            description="我校准本机插件和快捷方式，不影响会话。"
            confirmLabel="开始修复"
            confirmingLabel="修复中…"
            onConfirm={handleReconcile}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="watch-reconcile-btn"
                    aria-label="修复环境配置"
                    disabled={reconciling || reconcileCooldown.active || isFrozen}
                    className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-amber-border bg-amber-soft px-2.5 text-xs font-semibold text-amber-ink transition-colors duration-200 hover:bg-amber hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[104px]"
                  >
                    {reconciling ? (
                      <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                    ) : (
                      <RiToolsLine className="size-3.5 shrink-0" aria-hidden="true" />
                    )}
                    <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                      {reconciling
                        ? '修复中…'
                        : reconcileCooldown.active
                          ? `已修复 · ${reconcileCooldown.remainingSec}s`
                          : `修复 ${hygieneIssueCount} 项`}
                    </span>
                  </button>
                </span>
              </MossTooltip>
            }
          />
        )}

        {anyUpgradeable ? (
          <PopConfirm
            side="bottom"
            align="end"
            title="平滑升级运行时？"
            description="我验完签名后在空闲会话切换，不打断干活。"
            confirmLabel="开始升级"
            confirmingLabel="开始中…"
            onConfirm={() => handleDispatchUpgrade('all')}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="watch-primary-action-btn"
                    aria-label="升级运行时"
                    disabled={dispatchingTarget !== null || upgradeAllCooldown.active || isFrozen}
                    className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-primary bg-primary px-2.5 text-xs font-semibold text-primary-foreground shadow-2xs transition-colors duration-200 hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px]"
                  >
                    {dispatchingTarget === 'all' ? (
                      <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                    ) : (
                      <RiArrowUpCircleLine className="size-3.5 shrink-0" aria-hidden="true" />
                    )}
                    <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                      {dispatchingTarget === 'all'
                        ? '开始中…'
                        : upgradeAllCooldown.active
                          ? `升级中 · ${upgradeAllCooldown.remainingSec}s`
                          : '升级运行时'}
                    </span>
                  </button>
                </span>
              </MossTooltip>
            }
          />
        ) : (
          <MossTooltip
            disabled={!isFrozen && !checkCooldown.active}
            content={
              isFrozen
                ? freezeTooltip
                : checkCooldown.active
                  ? `${checkCooldown.remainingSec}s 后可再查`
                  : ''
            }
          >
            <span className="inline-flex">
              <button
                type="button"
                data-slot="watch-primary-action-btn"
                aria-label="检查更新"
                disabled={checking || checkCooldown.active || upgradeAllCooldown.active || isFrozen}
                onClick={() => void handleCheckUpdates()}
                className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-2.5 text-xs font-semibold text-foreground transition-colors duration-200 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px]"
              >
                <RiRefreshLine
                  className={cn(
                    'size-3.5 shrink-0 text-muted-foreground',
                    checking && 'animate-spin',
                  )}
                  aria-hidden="true"
                />
                <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                  {checking
                    ? '检查中…'
                    : upgradeAllCooldown.active
                      ? `升级中 · ${upgradeAllCooldown.remainingSec}s`
                      : checkCooldown.active
                        ? `已检查 ${checkCooldown.remainingSec}s`
                        : '检查更新'}
                </span>
              </button>
            </span>
          </MossTooltip>
        )}
      </div>
    ),
    [
      isFrozen,
      freezeTooltip,
      checking,
      reconciling,
      dispatchingTarget,
      checkCooldown.active,
      checkCooldown.remainingSec,
      reconcileCooldown.active,
      reconcileCooldown.remainingSec,
      upgradeAllCooldown.active,
      upgradeAllCooldown.remainingSec,
      hygieneNeedsAction,
      hygieneIssueCount,
      anyUpgradeable,
      handleCheckUpdates,
      handleReconcile,
      handleDispatchUpgrade,
    ],
  )

  usePageChrome(
    useMemo(
      () => ({
        center: headerCenter,
        right: headerRight,
        layoutMode: 'scroll',
        contentMaxWidth: 'full',
        contentPadding: 'comfortable',
      }),
      [headerCenter, headerRight],
    ),
  )

  const diskMetrics = useMemo(() => {
    if (!data) {
      return {
        usedGib: 0,
        availGib: 0,
        totalGib: 0,
        availPct: 0,
        usedPctClamped: 0,
        usedColor: 'var(--status-info)',
        availColor: 'var(--status-ok)',
      }
    }
    const total = Math.max(data.disk.total_gib, data.disk.avail_gib, 1)
    const avail = Math.max(0, data.disk.avail_gib)
    const used = Math.max(0, total - avail)
    const availPct = Math.max(0, Math.min(100, Math.round(100 - data.disk.used_pct)))
    const usedPctClamped = Math.max(2, Math.min(98, data.disk.used_pct))
    const usedColor =
      data.disk.level === 'alert' || data.disk.level === 'urgent'
        ? 'var(--status-err)'
        : data.disk.level === 'warn'
          ? 'var(--status-warn)'
          : 'var(--status-info)'
    return {
      usedGib: used,
      availGib: avail,
      totalGib: data.disk.total_gib,
      availPct,
      usedPctClamped,
      usedColor,
      availColor: 'var(--status-ok)',
    }
  }, [data])

  const model = useMemo(() => {
    if (!data) {
      return {
        healthyWatches: 0,
        totalWatches: 5,
        alignedHygiene: 0,
        totalHygiene: 5,
        overallHealthPct: 0,
        runningSessions: 0,
        healthySessions: 0,
        issueSessions: 0,
        nudgedCount: null as number | null,
        archivedCount: null as number | null,
        sessionWatch: null as WatchModuleStatus | null,
        installedRuntimes: 0,
        upToDateRuntimes: 0,
        totalRuntimes: 0,
        upgradeableCount: 0,
        unlinkedCount: 0,
        firstUpgradeableLabel: null as string | null,
        rings: [] as HealthRingDatum[],
        hygieneDock: [] as HygieneDockItem[],
      }
    }

    const totalWatches = Math.max(1, data.watches.length)
    const healthyWatches = data.watches.filter((w) => w.status === 'ok').length
    const watchPct = Math.round((healthyWatches / totalWatches) * 100)

    const sessionWatch = data.watches.find((w) => w.id === 'session_lifecycle') ?? null
    const trackedMatch = sessionWatch?.summary.match(/跟踪\s*(\d+)/)
    const nudgedMatch = sessionWatch?.summary.match(/提醒\s*(\d+)/)
    const archivedMatch = sessionWatch?.summary.match(/自动归档\s*(\d+)/)
    const runningSessions = trackedMatch ? Number(trackedMatch[1]) : 0
    const nudgedCount = nudgedMatch ? Number(nudgedMatch[1]) : null
    const archivedCount = archivedMatch ? Number(archivedMatch[1]) : null

    const totalRuntimes = data.runtimes.length
    const installedRuntimes = data.runtimes.filter((r) => r.installed).length
    const unlinkedCount = data.runtimes.reduce((acc, r) => acc + r.unlinked_sessions, 0)
    const staleCount = data.runtimes.reduce((acc, r) => acc + r.stale_sessions, 0)
    const upgradeableList = data.runtimes.filter((r) => r.update_available || r.unlinked_sessions > 0)
    const upgradeableCount = data.runtimes.filter((r) => r.update_available).length
    const upToDateRuntimes = data.runtimes.filter(
      (r) => r.installed && !r.update_available && r.unlinked_sessions === 0,
    ).length
    const firstUpgradeableLabel =
      upgradeableList.length > 0 ? runtimeShortLabel(upgradeableList[0]!) : null

    const issueSessions = unlinkedCount + staleCount
    const healthySessions = Math.max(0, runningSessions - issueSessions)

    const totalHygiene = 5
    const alignedHygiene = Math.max(0, totalHygiene - data.hygiene.issues.length)
    const hygienePct = Math.round((alignedHygiene / totalHygiene) * 100)

    const diskAvailPct = diskMetrics.availPct
    const diskHealthScore =
      data.disk.level === 'ok'
        ? 100
        : data.disk.level === 'warn'
          ? Math.max(40, Math.min(75, diskAvailPct * 2))
          : Math.min(35, diskAvailPct)
    const overallHealthPct = Math.round((watchPct + hygienePct + diskHealthScore) / 3)

    const rings: HealthRingDatum[] = [
      {
        id: 'watches',
        label: '巡检',
        percent: watchPct,
        valueText: `${healthyWatches}/${totalWatches}`,
        color: healthyWatches === totalWatches ? 'var(--status-ok)' : 'var(--status-warn)',
      },
      {
        id: 'hygiene',
        label: '环境',
        percent: hygienePct,
        valueText: `${alignedHygiene}/${totalHygiene}`,
        color: alignedHygiene === totalHygiene ? 'var(--status-info)' : 'var(--status-warn)',
      },
      {
        id: 'disk',
        label: '磁盘余量',
        percent: Math.max(8, diskAvailPct),
        valueText: `${data.disk.avail_gib.toFixed(1)}G`,
        color:
          data.disk.level === 'alert' || data.disk.level === 'urgent'
            ? 'var(--status-err)'
            : data.disk.level === 'warn'
              ? 'var(--status-warn)'
              : 'var(--chart-4)',
      },
    ]

    const hygieneDock: HygieneDockItem[] = [
      {
        id: 'claude-hooks',
        caption: 'Claude',
        tooltipTitle: 'Claude 插件',
        statusText: hookLabel(data.hygiene.claude_hooks),
        kind: 'claude',
        ok: data.hygiene.claude_hooks === 'current' || data.hygiene.claude_hooks === 'ok',
        alert: data.hygiene.claude_hooks === 'broken',
      },
      {
        id: 'agy-hooks',
        caption: 'AGY',
        tooltipTitle: 'AGY 插件',
        statusText: hookLabel(data.hygiene.agy_hooks),
        kind: 'agy',
        ok:
          data.hygiene.agy_hooks === 'current' ||
          data.hygiene.agy_hooks === 'ok' ||
          data.hygiene.agy_hooks === 'not_installed',
        alert: data.hygiene.agy_hooks === 'broken',
      },
      {
        id: 'toolkit',
        caption: '套件',
        tooltipTitle: '工具套件',
        statusText: data.hygiene.toolkit_healthy ? '正常' : data.hygiene.toolkit_detail,
        kind: 'toolkit',
        ok: data.hygiene.toolkit_healthy,
      },
      {
        id: 'alias',
        caption: '快捷',
        tooltipTitle: '命令快捷方式',
        statusText: data.hygiene.t_alias_ok ? '正常' : data.hygiene.t_alias_detail,
        kind: 'alias',
        ok: data.hygiene.t_alias_ok,
      },
      {
        id: 'tcc',
        caption: '权限',
        tooltipTitle: '文档权限',
        statusText: data.hygiene.tcc_documents_ok ? '允许' : data.hygiene.tcc_detail,
        kind: 'tcc',
        ok: data.hygiene.tcc_documents_ok,
        alert: !data.hygiene.tcc_documents_ok,
      },
    ]

    return {
      healthyWatches,
      totalWatches,
      alignedHygiene,
      totalHygiene,
      overallHealthPct,
      runningSessions,
      healthySessions,
      issueSessions,
      nudgedCount,
      archivedCount,
      sessionWatch,
      installedRuntimes,
      upToDateRuntimes,
      totalRuntimes,
      upgradeableCount,
      unlinkedCount,
      firstUpgradeableLabel,
      rings,
      hygieneDock,
    }
  }, [data, diskMetrics.availPct])

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[126px] rounded-2xl" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          <div className="larry-shimmer h-[328px] rounded-2xl lg:col-span-5" />
          <div className="larry-shimmer h-[328px] rounded-2xl lg:col-span-7" />
        </div>
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          <div className="larry-shimmer h-[216px] rounded-2xl lg:col-span-7" />
          <div className="larry-shimmer h-[216px] rounded-2xl lg:col-span-5" />
        </div>
      </div>
    )
  }

  if (error && !data) {
    return (
      <div className="rounded-2xl border border-crimson-border bg-crimson-soft p-6 text-sm text-crimson-ink">
        <div className="font-semibold">无法加载运行巡检快照</div>
        <p className="mt-1 text-xs opacity-90">{error}</p>
        <button
          type="button"
          onClick={() => void loadWatch()}
          className="mt-4 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-card px-3 text-xs font-semibold text-crimson-ink transition-colors duration-200 hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重试</span>
        </button>
      </div>
    )
  }

  if (!data) return null

  const sessionTone = statusToTone(model.sessionWatch?.status ?? 'ok')
  const runtimeStripTone: VisualTone =
    model.unlinkedCount > 0 ? 'crimson' : model.upgradeableCount > 0 ? 'amber' : 'moss'
  const healthTone: VisualTone =
    model.overallHealthPct >= 85 ? 'moss' : model.overallHealthPct >= 65 ? 'amber' : 'crimson'
  const diskTone = statusToTone(data.disk.level)

  const activeSessionRatio =
    model.runningSessions > 0
      ? Math.max(12, Math.round((model.healthySessions / model.runningSessions) * 100))
      : 0

  const windowSpec = parseMaintenanceWindow(data.maintenance_window)
  const nowHours = nowDate.getHours() + nowDate.getMinutes() / 60
  const nowMarkerPct = Math.max(1, Math.min(99, (nowHours / 24) * 100))
  const nowClockStr = `${String(nowDate.getHours()).padStart(2, '0')}:${String(nowDate.getMinutes()).padStart(2, '0')}`
  const gateMeta = autoUpgradeGateMeta(
    data.auto_upgrade,
    data.disable_claude_autoupdater,
    data.disable_agy_autoupdater,
  )
  const lastCheckLabel = formatRelativeTime(data.checked_at ?? data.updated_at)
  const agyTightest = tightestBucket(activeAccount(agyAccounts))

  const patrolQuickMetric = (mod: WatchModuleStatus): string => {
    switch (mod.id) {
      case 'session_lifecycle':
        return `${model.runningSessions} 活跃`
      case 'runtime_binary':
        if (model.unlinkedCount > 0) return `${model.unlinkedCount} 异常`
        if (model.upgradeableCount > 0) return `${model.upgradeableCount} 可升`
        return '全部最新'
      case 'env_hygiene':
        return `${model.alignedHygiene}/${model.totalHygiene}`
      case 'disk_resource':
        return `${data.disk.avail_gib.toFixed(1)}G`
      case 'quota_skills':
        return mod.status === 'ok' ? '平稳' : watchStatusLabel(mod.status)
      default:
        return watchStatusLabel(mod.status)
    }
  }

  return (
    <div className="space-y-4 pb-6">
      {/* Row 1: 4 Crisp Executive KPI Bento Cards */}
      <section aria-label="核心运行指标" className="grid grid-cols-2 gap-4 lg:grid-cols-4">
        {/* KPI 1: Active Sessions */}
        <div
          style={staggerStyle(0)}
          className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2.5">
              <span className="inline-flex size-8 shrink-0 items-center justify-center rounded-lg bg-muted/60">
                <RiPulseLine className={cn('size-4', toneIconTintClass(sessionTone))} aria-hidden="true" />
              </span>
              <span className="truncate text-xs font-medium text-muted-foreground">活跃会话</span>
            </div>
            {model.runningSessions > 0 && (
              <span
                aria-hidden="true"
                className="relative inline-flex size-2 shrink-0 items-center justify-center"
              >
                <span className="larry-dot-ping absolute inline-flex size-full rounded-full bg-moss motion-reduce:hidden" />
                <span className="relative inline-flex size-2 rounded-full bg-moss" />
              </span>
            )}
          </div>

          <div className="flex items-end justify-between gap-2">
            <div className="font-mono text-[28px] leading-none font-semibold tracking-tight text-foreground tabular-nums">
              {model.runningSessions}
            </div>
            <SessionPulseWaveform runningCount={model.runningSessions} tone={sessionTone} />
          </div>

          <div className="space-y-2">
            <MossTooltip content={model.sessionWatch?.summary ?? '会话生命周期监听中'}>
              <div
                aria-label={model.sessionWatch?.summary ?? `活跃会话 ${model.runningSessions}`}
                className="flex h-1.5 w-full items-center gap-0.5 overflow-hidden rounded-full bg-muted"
              >
                {model.runningSessions > 0 && (
                  <span
                    style={{
                      width: `${activeSessionRatio}%`,
                      backgroundColor:
                        sessionTone === 'crimson'
                          ? 'var(--status-err)'
                          : sessionTone === 'amber'
                            ? 'var(--status-warn)'
                            : 'var(--status-ok)',
                      ...staggerStyle(90),
                    }}
                    className="larry-bar-grow h-full rounded-full motion-reduce:animate-none"
                  />
                )}
                {model.issueSessions > 0 && (
                  <span
                    style={{
                      backgroundColor: 'var(--status-warn)',
                      ...staggerStyle(140),
                    }}
                    className="larry-bar-grow h-full flex-1 rounded-full motion-reduce:animate-none"
                  />
                )}
              </div>
            </MossTooltip>
            <div className="flex items-center justify-between text-[11.5px] text-muted-foreground tabular-nums">
              <span>
                运行 <strong className="font-mono font-medium text-foreground">{model.healthySessions}</strong> · 中断{' '}
                <strong
                  className={cn(
                    'font-mono font-medium',
                    model.issueSessions > 0 ? 'text-amber-ink' : 'text-foreground',
                  )}
                >
                  {model.issueSessions}
                </strong>
              </span>
            </div>
          </div>
        </div>

        {/* KPI 2: Runtime Health */}
        <div
          style={staggerStyle(40)}
          className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2.5">
              <span className="inline-flex size-8 shrink-0 items-center justify-center rounded-lg bg-muted/60">
                <RiShieldCheckLine
                  className={cn('size-4', toneIconTintClass(healthTone))}
                  aria-hidden="true"
                />
              </span>
              <span className="truncate text-xs font-medium text-muted-foreground">运行健康</span>
            </div>
          </div>

          <div className="flex items-end justify-between gap-2">
            <div
              className={cn(
                'font-mono text-[28px] leading-none font-semibold tracking-tight tabular-nums',
                healthTone === 'crimson'
                  ? 'text-crimson-ink'
                  : healthTone === 'amber'
                    ? 'text-amber-ink'
                    : 'text-foreground',
              )}
            >
              {model.overallHealthPct}%
            </div>
            <HygieneSynapseChain items={model.hygieneDock} />
          </div>

          <div className="space-y-2">
            <div className="flex items-center gap-1.5">
              {model.hygieneDock.map((item, idx) => (
                <MossTooltip key={item.id} content={`${item.tooltipTitle} · ${item.statusText}`}>
                  <span
                    aria-label={`${item.tooltipTitle} ${item.statusText}`}
                    style={{
                      backgroundColor: item.alert
                        ? 'var(--status-err)'
                        : item.ok
                          ? 'var(--status-ok)'
                          : 'var(--status-warn)',
                      ...staggerStyle(110 + idx * 35),
                    }}
                    className="larry-bar-grow h-1.5 flex-1 rounded-full motion-reduce:animate-none"
                  />
                </MossTooltip>
              ))}
            </div>
            <div className="text-[11.5px] text-muted-foreground tabular-nums">
              环境{' '}
              <strong className="font-mono font-medium text-foreground">
                {model.alignedHygiene}/{model.totalHygiene}
              </strong>{' '}
              对齐
            </div>
          </div>
        </div>

        {/* KPI 3: Available Disk */}
        <div
          style={staggerStyle(80)}
          className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2.5">
              <span className="inline-flex size-8 shrink-0 items-center justify-center rounded-lg bg-muted/60">
                <RiHardDrive2Line
                  className={cn('size-4', toneIconTintClass(diskTone))}
                  aria-hidden="true"
                />
              </span>
              <span className="truncate text-xs font-medium text-muted-foreground">可用磁盘</span>
            </div>
          </div>

          <div className="flex items-end justify-between gap-2">
            <div
              className={cn(
                'font-mono text-[28px] leading-none font-semibold tracking-tight tabular-nums',
                diskTone === 'crimson'
                  ? 'text-crimson-ink'
                  : diskTone === 'amber'
                    ? 'text-amber-ink'
                    : 'text-foreground',
              )}
            >
              {data.disk.avail_gib.toFixed(1)}G
            </div>
            <DiskMiniCapacityArc usedPct={data.disk.used_pct} usedColor={diskMetrics.usedColor} />
          </div>

          <div className="space-y-2">
            <MossTooltip
              content={`已用 ${data.disk.used_pct}% · 可用 ${data.disk.avail_gib.toFixed(1)} GiB / ${data.disk.total_gib.toFixed(1)} GiB`}
            >
              <div
                aria-label={`磁盘已用 ${data.disk.used_pct}%`}
                className="flex h-1.5 w-full overflow-hidden rounded-full bg-muted"
              >
                <span
                  style={{
                    width: `${diskMetrics.usedPctClamped}%`,
                    backgroundColor: diskMetrics.usedColor,
                    ...staggerStyle(140),
                  }}
                  className="larry-bar-grow h-full rounded-full motion-reduce:animate-none"
                />
              </div>
            </MossTooltip>
            <div className="text-[11.5px] text-muted-foreground tabular-nums">
              已用 <strong className="font-mono font-medium text-foreground">{data.disk.used_pct}%</strong> · 共{' '}
              <strong className="font-mono font-medium text-foreground">
                {Math.round(data.disk.total_gib)}G
              </strong>
            </div>
          </div>
        </div>

        {/* KPI 4: Core Runtimes */}
        <div
          style={staggerStyle(120)}
          className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] transition-colors duration-200 hover:border-border-control"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2.5">
              <span className="inline-flex size-8 shrink-0 items-center justify-center rounded-lg bg-muted/60">
                <RiCpuLine
                  className={cn('size-4', toneIconTintClass(runtimeStripTone))}
                  aria-hidden="true"
                />
              </span>
              <span className="truncate text-xs font-medium text-muted-foreground">运行时</span>
            </div>
            <span
              className={cn(
                'truncate text-[11px] font-medium tabular-nums',
                model.unlinkedCount > 0
                  ? 'text-crimson-ink'
                  : model.firstUpgradeableLabel
                    ? 'text-amber-ink'
                    : 'text-moss-ink',
              )}
            >
              {model.unlinkedCount > 0
                ? `${model.unlinkedCount} 异常`
                : model.firstUpgradeableLabel
                  ? `${model.firstUpgradeableLabel} 可升`
                  : '全部最新'}
            </span>
          </div>

          <div className="grid grid-cols-2 gap-1.5">
            {data.runtimes.slice(0, 4).map((rt) => {
              const rtTone = runtimeTone(rt)
              const tipVer =
                rt.update_available && rt.latest_version
                  ? `${rt.version ?? '—'} → ${rt.latest_version}`
                  : (rt.version ?? '未安装')
              const isLiveOk = rt.installed && rtTone === 'moss'
              return (
                <MossTooltip key={rt.id} content={`${runtimeShortLabel(rt)} · ${tipVer}`}>
                  <div
                    aria-label={`${runtimeShortLabel(rt)} ${tipVer}`}
                    className={cn(
                      'flex h-8 min-w-0 items-center justify-between gap-1.5 rounded-lg border px-2 transition-colors duration-200',
                      rtTone === 'crimson'
                        ? 'border-crimson-border/75 bg-crimson-soft/45 text-crimson-ink'
                        : rtTone === 'amber'
                          ? 'border-amber-border/80 bg-amber-soft/50 text-amber-ink'
                          : 'border-border/80 bg-surface-stage/70 text-foreground',
                    )}
                  >
                    <span className="flex min-w-0 items-center gap-1.5">
                      <RuntimeMicroGlyph item={rt} />
                      <span className="truncate font-mono text-[11px] font-medium leading-none">
                        {runtimeMicroLabel(rt)}
                      </span>
                    </span>
                    <span
                      aria-hidden="true"
                      className="relative inline-flex size-2 shrink-0 items-center justify-center"
                    >
                      {isLiveOk && (
                        <span className="larry-dot-ping absolute inline-flex size-full rounded-full bg-moss motion-reduce:hidden" />
                      )}
                      <span
                        className={cn(
                          'relative inline-flex size-1.5 rounded-full',
                          toneDotBgClass(rtTone),
                        )}
                      />
                    </span>
                  </div>
                </MossTooltip>
              )
            })}
          </div>
        </div>
      </section>

      {/* Row 2: 12-Column Main Bento — Health & Environment (5 cols) + Runtime Matrix (7 cols) */}
      <section className="grid grid-cols-1 items-stretch gap-4 lg:grid-cols-12">
        {/* Left (5 cols): Health Overview + 5-Item Environment Alignment Dock */}
        <div
          data-slot="watch-health-card"
          style={staggerStyle(150)}
          className="larry-board-card-enter flex flex-col justify-between gap-5 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] lg:col-span-5"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
              <h2 className="m-0 text-[14px] font-semibold text-foreground">健康态势</h2>
            </div>
            <span
              className={cn(
                'inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium tabular-nums',
                hygieneNeedsAction
                  ? 'border-amber-border bg-amber-soft text-amber-ink'
                  : 'border-moss-border/75 bg-moss-soft text-moss-ink',
              )}
            >
              <span
                aria-hidden="true"
                className={cn('size-1.5 rounded-full', hygieneNeedsAction ? 'bg-amber' : 'bg-moss')}
              />
              <span>
                {hygieneNeedsAction
                  ? `${hygieneIssueCount} 项需关注`
                  : `${model.alignedHygiene}/${model.totalHygiene} 对齐`}
              </span>
            </span>
          </div>

          <div className="flex flex-col items-center gap-5 sm:flex-row">
            <HealthConcentricRings
              rings={model.rings}
              overallPct={model.overallHealthPct}
              hoveredIndex={hoveredHealthRing}
              onHoverIndexChange={setHoveredHealthRing}
            />

            <div className="w-full min-w-0 flex-1 space-y-2">
              {model.rings.map((ring, idx) => {
                const isActive = hoveredHealthRing === idx
                const isDimmed = hoveredHealthRing !== null && !isActive
                return (
                  <button
                    key={ring.id}
                    type="button"
                    onMouseEnter={() => setHoveredHealthRing(idx)}
                    onMouseLeave={() => setHoveredHealthRing(null)}
                    onFocus={() => setHoveredHealthRing(idx)}
                    onBlur={() => setHoveredHealthRing(null)}
                    style={{ opacity: isDimmed ? 0.42 : 1 }}
                    className={cn(
                      'flex w-full cursor-pointer flex-col gap-1.5 rounded-xl border px-3 py-2 text-left transition-[opacity,background-color,border-color] duration-200',
                      isActive
                        ? 'border-border-control bg-muted/65'
                        : 'border-border/60 bg-surface-stage/55',
                    )}
                  >
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <span className="inline-flex min-w-0 items-center gap-2 text-muted-foreground">
                        <span
                          aria-hidden="true"
                          className="size-2 shrink-0 rounded-full"
                          style={{ backgroundColor: ring.color }}
                        />
                        <span className="truncate font-medium text-foreground/90">{ring.label}</span>
                      </span>
                      <span className="shrink-0 font-mono text-xs font-semibold text-foreground tabular-nums">
                        {ring.valueText}
                      </span>
                    </div>
                    <div className="h-1 w-full overflow-hidden rounded-full bg-muted">
                      <span
                        className="larry-bar-grow block h-full rounded-full motion-reduce:animate-none"
                        style={{
                          width: `${Math.max(6, Math.min(100, ring.percent))}%`,
                          backgroundColor: ring.color,
                          ...staggerStyle(180 + idx * 40),
                        }}
                      />
                    </div>
                  </button>
                )
              })}
            </div>
          </div>

          {/* 5-Item Environment Alignment Dock (clean inline status dots beside labels) */}
          <div className="grid grid-cols-5 gap-2 border-t border-border/60 pt-4">
            {model.hygieneDock.map((item) => {
              const itemTone: VisualTone = item.alert ? 'crimson' : item.ok ? 'moss' : 'amber'
              return (
                <MossTooltip key={item.id} content={`${item.tooltipTitle} · ${item.statusText}`}>
                  <div
                    aria-label={`${item.tooltipTitle} ${item.statusText}`}
                    className={cn(
                      'flex flex-col items-center justify-center gap-1.5 rounded-xl border px-1.5 py-2.5 transition-colors duration-200',
                      item.alert
                        ? 'border-crimson-border/75 bg-crimson-soft/30'
                        : item.ok
                          ? 'border-border/75 bg-surface-stage/55'
                          : 'border-amber-border/75 bg-amber-soft/30',
                    )}
                  >
                    <HygieneDockGlyph kind={item.kind} />
                    <span className="inline-flex max-w-full items-center justify-center gap-1">
                      <span
                        aria-hidden="true"
                        className={cn('size-1.5 shrink-0 rounded-full', toneDotBgClass(itemTone))}
                      />
                      <span className="truncate text-[11px] font-medium leading-none text-foreground/85">
                        {item.caption}
                      </span>
                    </span>
                  </div>
                </MossTooltip>
              )
            })}
          </div>
        </div>

        {/* Right (7 cols): Tight Balanced 2x2 Runtime & Version Matrix */}
        <div
          style={staggerStyle(200)}
          className="larry-board-card-enter flex flex-col gap-4 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] lg:col-span-7"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <RiCpuLine className="size-4 text-primary" aria-hidden="true" />
              <h2 className="m-0 text-[14px] font-semibold text-foreground">运行时</h2>
            </div>
            <span className="font-mono text-xs text-muted-foreground tabular-nums">
              {model.installedRuntimes}/{model.totalRuntimes} 就绪
            </span>
          </div>

          <div className="grid flex-1 grid-cols-1 gap-3 sm:grid-cols-2">
            {data.runtimes.map((item: RuntimeItem) => {
              const tone = runtimeTone(item)
              const shortName = runtimeShortLabel(item)
              const needsUpgrade = item.update_available || item.unlinked_sessions > 0
              const canUpgrade = (item.id === 'claude' || item.id === 'agy') && needsUpgrade
              const itemCooldown =
                item.id === 'claude'
                  ? upgradeClaudeCooldown
                  : item.id === 'agy'
                    ? upgradeAgyCooldown
                    : null
              const isDispatching = dispatchingTarget === item.id || dispatchingTarget === 'all'
              const versionDiff =
                item.update_available && item.version && item.latest_version
                  ? formatCompactVersionDiff(item.version, item.latest_version)
                  : null
              const isCopied = copiedRuntimeId === item.id

              return (
                <div
                  key={item.id}
                  data-slot={`watch-runtime-tile-${item.id}`}
                  className={cn(
                    'group relative flex flex-col justify-between gap-3 overflow-hidden rounded-xl border p-4 transition-colors duration-200',
                    tone === 'crimson'
                      ? 'border-crimson-border/80 bg-crimson-soft/20'
                      : needsUpgrade
                        ? 'border-amber-border/85 bg-amber-soft/20'
                        : 'border-border/80 bg-surface-stage/45 hover:border-border-control',
                  )}
                >
                  {needsUpgrade && (
                    <>
                      <span
                        aria-hidden="true"
                        className="larry-neural-grid pointer-events-none absolute inset-0 opacity-45"
                      />
                      <span
                        aria-hidden="true"
                        style={{
                          background: `radial-gradient(circle at top right, ${
                            tone === 'crimson' ? 'var(--status-err)' : 'var(--status-warn)'
                          }, transparent 70%)`,
                        }}
                        className="pointer-events-none absolute -top-6 -right-6 size-28 opacity-18"
                      />
                    </>
                  )}

                  {/* Top Row: Brand Icon + Name/Version + Status or Action */}
                  <div className="relative z-10 flex items-start justify-between gap-2.5">
                    <div className="flex min-w-0 items-center gap-3">
                      <RuntimeBrandGlyph item={item} />
                      <div className="min-w-0">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <span className="truncate text-[13.5px] font-semibold text-foreground">
                            {shortName}
                          </span>
                          {item.id === 'agy' && agyTightest && (
                            <MossTooltip
                              content={`当前账号最紧：${QUOTA_FAMILY_LABEL[agyTightest.spec.family]} ${agyTightest.spec.label} 剩 ${agyTightest.percent}%`}
                            >
                              <span
                                aria-label={`当前账号最紧额度 ${agyTightest.percent}%`}
                                className="inline-flex shrink-0 items-center gap-1 rounded-full border border-border/75 bg-card px-1.5 py-px font-mono text-[10.5px] font-semibold text-foreground/85 tabular-nums"
                              >
                                <span
                                  aria-hidden="true"
                                  className="size-1.5 rounded-full"
                                  style={{ backgroundColor: quotaToneVar(agyTightest.tone) }}
                                />
                                {agyTightest.percent}%
                              </span>
                            </MossTooltip>
                          )}
                        </div>
                        <div className="mt-0.5 truncate font-mono text-xs text-muted-foreground tabular-nums">
                          {item.version ?? '未安装'}
                        </div>
                      </div>
                    </div>

                    {canUpgrade && itemCooldown ? (
                      <PopConfirm
                        side="bottom"
                        align="end"
                        title={`升级 ${shortName}？`}
                        description="我验完签名后平滑切换，不打断干活。"
                        confirmLabel="开始升级"
                        confirmingLabel="开始中…"
                        onConfirm={() => handleDispatchUpgrade(item.id as 'claude' | 'agy')}
                        trigger={
                          <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                            <span className="inline-flex shrink-0">
                              <button
                                type="button"
                                data-slot={`watch-upgrade-${item.id}-btn`}
                                aria-label={`升级 ${shortName}`}
                                disabled={isDispatching || itemCooldown.active || isFrozen}
                                className="inline-flex h-7 cursor-pointer items-center justify-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2.5 text-[11.5px] font-semibold text-amber-ink transition-colors duration-200 hover:bg-amber hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
                              >
                                {isDispatching ? (
                                  <RiLoader4Line
                                    className="size-3 shrink-0 animate-spin"
                                    aria-hidden="true"
                                  />
                                ) : (
                                  <RiArrowUpLine
                                    className="size-3 shrink-0"
                                    aria-hidden="true"
                                  />
                                )}
                                <span className="whitespace-nowrap font-mono tabular-nums">
                                  {isDispatching
                                    ? '中…'
                                    : itemCooldown.active
                                      ? `${itemCooldown.remainingSec}s`
                                      : '升级'}
                                </span>
                              </button>
                            </span>
                          </MossTooltip>
                        }
                      />
                    ) : (
                      <span
                        className={cn(
                          'inline-flex shrink-0 items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium',
                          !item.installed
                            ? 'border-border bg-muted text-muted-foreground'
                            : tone === 'crimson'
                              ? 'border-crimson-border/70 bg-crimson-soft text-crimson-ink'
                              : tone === 'amber'
                                ? 'border-amber-border/75 bg-amber-soft text-amber-ink'
                                : 'border-moss-border/65 bg-moss-soft/80 text-moss-ink',
                        )}
                      >
                        <span
                          aria-hidden="true"
                          className="relative inline-flex size-2 shrink-0 items-center justify-center"
                        >
                          {item.installed && tone === 'moss' && (
                            <span className="larry-dot-ping absolute inline-flex size-full rounded-full bg-moss motion-reduce:hidden" />
                          )}
                          <span
                            className={cn(
                              'relative inline-flex size-1.5 rounded-full',
                              toneDotBgClass(tone),
                            )}
                          />
                        </span>
                        <span>
                          {!item.installed
                            ? '未安装'
                            : tone === 'crimson'
                              ? '待切换'
                              : tone === 'amber'
                                ? '可升级'
                                : '已最新'}
                        </span>
                      </span>
                    )}
                  </div>

                  {/* Bottom Metadata Row: Version Delta / Codesign Badge + Copy Path */}
                  <div className="relative z-10 flex items-center justify-between gap-2 border-t border-border/50 pt-2.5 text-[11.5px]">
                    <div className="min-w-0 flex-1">
                      {versionDiff ? (
                        <MossTooltip content={`${shortName} · ${versionDiff.full}`}>
                          <span className="inline-flex max-w-full items-center gap-1 truncate rounded-md bg-amber-soft/75 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-amber-ink tabular-nums">
                            {versionDiff.display}
                          </span>
                        </MossTooltip>
                      ) : item.unlinked_sessions > 0 ? (
                        <span className="truncate font-medium text-crimson-ink tabular-nums">
                          {item.unlinked_sessions} 个待切换会话
                        </span>
                      ) : item.codesign_ok === true ? (
                        <span className="inline-flex items-center gap-1 text-moss-ink">
                          <RiShieldCheckLine className="size-3.5 shrink-0" aria-hidden="true" />
                          <span className="font-medium">已签名</span>
                        </span>
                      ) : item.codesign_ok === false ? (
                        <span className="font-medium text-amber-ink">签名待核验</span>
                      ) : item.path ? (
                        <span className="block truncate font-mono text-[11px] text-muted-foreground">
                          {item.path}
                        </span>
                      ) : (
                        <span className="text-muted-foreground">{item.status_label || '运行正常'}</span>
                      )}
                    </div>

                    {item.path && (
                      <MossTooltip content={isCopied ? '已复制路径' : `复制路径 · ${item.path}`}>
                        <button
                          type="button"
                          aria-label={`复制 ${shortName} 路径`}
                          onClick={() => void handleCopyPath(item.id, item.path!, shortName)}
                          className={cn(
                            'inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-md transition-[opacity,color,background-color] duration-150 delay-0 group-hover:delay-[120ms] hover:delay-[90ms] hover:bg-muted focus-visible:opacity-100',
                            isCopied
                              ? 'opacity-100 text-moss-ink'
                              : 'opacity-55 text-muted-foreground group-hover:opacity-100 hover:text-foreground',
                          )}
                        >
                          {isCopied ? (
                            <RiCheckLine className="size-3.5" aria-hidden="true" />
                          ) : (
                            <RiFileCopyLine className="size-3.5" aria-hidden="true" />
                          )}
                        </button>
                      </MossTooltip>
                    )}
                  </div>
                </div>
              )
            })}
          </div>
        </div>
      </section>

      {/* Row 2.5: agy accounts & quota (hidden when the daemon predates the endpoint) */}
      {agyAccounts && (
        <AgyAccountsCard
          data={agyAccounts}
          nowMs={nowDate.getTime()}
          refreshingQuota={quotaRefreshing}
          onRefreshQuota={handleRefreshQuota}
        />
      )}

      {/* Row 3: 12-Column Telemetry Bento — Storage + Patrol Strip (7 cols) & Maintenance Window (5 cols) */}
      <section className="grid grid-cols-1 items-stretch gap-4 lg:grid-cols-12">
        {/* Left (7 cols): Horizontal Proportional Storage Bar + 5-Domain Patrol Strip */}
        <div
          style={staggerStyle(240)}
          className="larry-board-card-enter flex flex-col justify-between gap-4 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] lg:col-span-7"
        >
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <RiHardDrive2Line className="size-4 text-indigo" aria-hidden="true" />
                <h2 className="m-0 text-[14px] font-semibold text-foreground">磁盘存储与巡检</h2>
              </div>
              <span className="font-mono text-xs text-muted-foreground tabular-nums">
                总计 {Math.round(data.disk.total_gib)}G
              </span>
            </div>

            <MossTooltip
              content={`已用 ${diskMetrics.usedGib.toFixed(1)} GiB (${data.disk.used_pct}%) · 可用 ${diskMetrics.availGib.toFixed(1)} GiB (${diskMetrics.availPct}%)`}
            >
              <div
                aria-label={`磁盘已用 ${data.disk.used_pct}%，可用 ${diskMetrics.availGib.toFixed(1)} GiB`}
                className="relative flex h-3 w-full items-center gap-0.5 overflow-hidden rounded-full bg-muted"
              >
                <span
                  style={{
                    width: `${diskMetrics.usedPctClamped}%`,
                    backgroundColor: diskMetrics.usedColor,
                    ...staggerStyle(260),
                  }}
                  className="larry-bar-grow h-full rounded-l-full motion-reduce:animate-none"
                />
                <span
                  style={{
                    backgroundColor: diskMetrics.availColor,
                    ...staggerStyle(310),
                  }}
                  className="larry-bar-grow h-full flex-1 rounded-r-full opacity-75 motion-reduce:animate-none"
                />
                {/* Subtle low-disk threshold cue at 92% */}
                <span
                  aria-hidden="true"
                  style={{ left: '92%' }}
                  className="pointer-events-none absolute inset-y-0 w-px bg-card/90"
                />
              </div>
            </MossTooltip>

            <div className="flex flex-wrap items-center justify-between gap-3 text-xs tabular-nums">
              <span className="inline-flex items-center gap-2 text-muted-foreground">
                <span
                  aria-hidden="true"
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: diskMetrics.usedColor }}
                />
                <span>已用</span>
                <strong className="font-mono font-semibold text-foreground">
                  {diskMetrics.usedGib.toFixed(1)}G · {data.disk.used_pct}%
                </strong>
              </span>
              <span className="inline-flex items-center gap-2 text-muted-foreground">
                <span
                  aria-hidden="true"
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: diskMetrics.availColor }}
                />
                <span>可用</span>
                <strong
                  className={cn(
                    'font-mono font-semibold',
                    diskTone === 'crimson'
                      ? 'text-crimson-ink'
                      : diskTone === 'amber'
                        ? 'text-amber-ink'
                        : 'text-foreground',
                  )}
                >
                  {diskMetrics.availGib.toFixed(1)}G · {diskMetrics.availPct}%
                </strong>
              </span>
            </div>
          </div>

          {/* 5-Domain Patrol Strip */}
          <div className="space-y-2.5 border-t border-border/60 pt-4">
            <div className="flex items-center justify-between text-xs text-muted-foreground">
              <span className="inline-flex items-center gap-1.5 font-medium">
                <RiRadarLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>后台巡检域</span>
              </span>
              <span className="font-mono text-[11.5px] tabular-nums">
                {model.healthyWatches}/{model.totalWatches} 正常
              </span>
            </div>

            <div className="grid grid-cols-2 gap-2 sm:grid-cols-5">
              {data.watches.map((mod) => {
                const modTone = statusToTone(mod.status)
                const shortTitle = watchShortLabel(mod)
                const quickVal = patrolQuickMetric(mod)
                return (
                  <MossTooltip
                    key={mod.id}
                    content={`${mod.label}（${mod.cadence}）· ${mod.summary}`}
                  >
                    <div
                      data-slot={`watch-station-${mod.id}`}
                      aria-label={`${shortTitle} ${quickVal}`}
                      className={cn(
                        'flex flex-col gap-1 rounded-xl border px-2.5 py-2 transition-colors duration-200',
                        modTone === 'crimson'
                          ? 'border-crimson-border/75 bg-crimson-soft/25'
                          : modTone === 'amber'
                            ? 'border-amber-border/75 bg-amber-soft/25'
                            : 'border-border/75 bg-surface-stage/55',
                      )}
                    >
                      <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
                        <span
                          aria-hidden="true"
                          className={cn('size-1.5 shrink-0 rounded-full', toneDotBgClass(modTone))}
                        />
                        <span className="truncate">{shortTitle}</span>
                      </span>
                      <span
                        className={cn(
                          'truncate font-mono text-xs font-semibold tabular-nums',
                          modTone === 'crimson'
                            ? 'text-crimson-ink'
                            : modTone === 'amber'
                              ? 'text-amber-ink'
                              : 'text-foreground',
                        )}
                      >
                        {quickVal}
                      </span>
                    </div>
                  </MossTooltip>
                )
              })}
            </div>
          </div>
        </div>

        {/* Right (5 cols): 24h Maintenance Window Strip + 2x2 Background Rhythm Stats */}
        <div
          style={staggerStyle(280)}
          className="larry-board-card-enter flex flex-col justify-between gap-4 rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] lg:col-span-5"
        >
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <RiTimeLine className="size-4 text-primary" aria-hidden="true" />
                <h2 className="m-0 text-[14px] font-semibold text-foreground">维护窗与节律</h2>
              </div>
              <span className="inline-flex items-center rounded-full border border-primary-border/65 bg-primary-soft px-2.5 py-0.5 font-mono text-[11px] font-semibold text-primary-ink tabular-nums">
                {windowSpec.label}
              </span>
            </div>

            {/* 24h Precision Flight-Instrument Maintenance Track */}
            <div className="space-y-1.5">
              <MossTooltip content={`计划维护窗 ${windowSpec.label} · 当前本机时间 ${nowClockStr}`}>
                <div
                  aria-label={`24 小时维护窗 ${windowSpec.label}，当前时间 ${nowClockStr}`}
                  className="relative h-8 w-full overflow-hidden rounded-xl border border-border/75 bg-muted/50"
                >
                  {/* Soft shaded night zones (00:00-06:00 & 22:00-24:00) */}
                  <span
                    aria-hidden="true"
                    style={{
                      left: '0%',
                      width: '25%',
                      backgroundColor: 'color-mix(in oklab, var(--foreground) 5%, transparent)',
                    }}
                    className="pointer-events-none absolute inset-y-0"
                  />
                  <span
                    aria-hidden="true"
                    style={{
                      left: '91.67%',
                      width: '8.33%',
                      backgroundColor: 'color-mix(in oklab, var(--foreground) 5%, transparent)',
                    }}
                    className="pointer-events-none absolute inset-y-0"
                  />

                  {/* Calibrated 1h minor & 6h major instrument ticks */}
                  {TIMELINE_HOUR_GUIDES.map((hour) => {
                    const isMajor = hour % 6 === 0
                    return (
                      <span
                        key={hour}
                        aria-hidden="true"
                        style={{ left: `${(hour / 24) * 100}%` }}
                        className={cn(
                          'pointer-events-none absolute w-px',
                          isMajor
                            ? 'inset-y-1.5 bg-border/85'
                            : 'bottom-0 h-1.5 bg-border/55',
                        )}
                      />
                    )
                  })}

                  {/* Highlighted Maintenance Window Band(s) */}
                  {windowSpec.spans.map((span, idx) => (
                    <span
                      key={idx}
                      aria-hidden="true"
                      style={{
                        left: `${span.leftPct}%`,
                        width: `${span.widthPct}%`,
                      }}
                      className="larry-neural-grid absolute inset-y-1 overflow-hidden rounded-lg border border-primary-border/85 bg-primary-soft"
                    >
                      <span className="absolute inset-x-0 top-0 h-[2px] bg-primary/70" />
                    </span>
                  ))}

                  {/* Live Current-Hour Needle with Glowing Pulsing Beacon */}
                  <span
                    aria-hidden="true"
                    style={{ left: `${nowMarkerPct}%` }}
                    className="pointer-events-none absolute inset-y-0.5 flex -translate-x-1/2 flex-col items-center"
                  >
                    <span className="relative inline-flex size-2.5 items-center justify-center">
                      <span className="larry-dot-ping absolute inline-flex size-full rounded-full bg-primary motion-reduce:hidden" />
                      <span className="relative inline-flex size-1.5 rounded-full bg-primary ring-2 ring-card" />
                    </span>
                    <span className="w-[1.5px] flex-1 rounded-full bg-primary/80" />
                  </span>
                </div>
              </MossTooltip>

              <div className="flex items-center justify-between font-mono text-[10.5px] text-muted-foreground tabular-nums">
                {TIMELINE_TICKS.map((tick) => (
                  <span key={tick}>{tick}</span>
                ))}
              </div>
            </div>
          </div>

          {/* Compact 2x2 Bottom Stat Pills */}
          <div className="grid grid-cols-2 gap-2.5 border-t border-border/60 pt-3.5">
            <div className="flex items-center justify-between gap-2 rounded-xl border border-border/70 bg-surface-stage/55 px-3 py-2 text-xs">
              <span className="text-muted-foreground">主动提醒</span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {model.nudgedCount !== null ? `${model.nudgedCount} 次` : '监听中'}
              </span>
            </div>

            <div className="flex items-center justify-between gap-2 rounded-xl border border-border/70 bg-surface-stage/55 px-3 py-2 text-xs">
              <span className="text-muted-foreground">自动归档</span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {model.archivedCount !== null ? `${model.archivedCount} 次` : '0 次'}
              </span>
            </div>

            <MossTooltip content={gateMeta.detail}>
              <div className="flex items-center justify-between gap-2 rounded-xl border border-border/70 bg-surface-stage/55 px-3 py-2 text-xs">
                <span className="text-muted-foreground">自升门禁</span>
                <span className="truncate font-medium text-foreground">{gateMeta.label}</span>
              </div>
            </MossTooltip>

            <MossTooltip content={data.checked_at ? `上次核查：${data.checked_at}` : '等待首次上游核查'}>
              <div className="flex items-center justify-between gap-2 rounded-xl border border-border/70 bg-surface-stage/55 px-3 py-2 text-xs">
                <span className="text-muted-foreground">更新核查</span>
                <span className="truncate font-mono font-semibold text-foreground tabular-nums">
                  {lastCheckLabel}
                </span>
              </div>
            </MossTooltip>
          </div>
        </div>
      </section>
    </div>
  )
}
