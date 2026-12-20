import {
  RiAlertLine,
  RiArrowUpCircleLine,
  RiArrowUpLine,
  RiCheckDoubleLine,
  RiCheckLine,
  RiCloseLine,
  RiCpuLine,
  RiErrorWarningFill,
  RiFileCopyLine,
  RiGitBranchLine,
  RiGlobalLine,
  RiHistoryLine,
  RiLoader4Line,
  RiLockLine,
  RiRefreshLine,
  RiShieldCheckFill,
  RiShieldCheckLine,
  RiShieldFlashFill,
  RiShieldFlashLine,
  RiShieldStarLine,
  RiSparkling2Fill,
  RiSparkling2Line,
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
import { useCapabilities } from '../../components/CapabilitiesContext'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  AdaptiveTabSwitch,
  ConsoleErrorState,
  createMossTableColumns,
  DataTable,
  FacetedFilter,
  formatConsoleError,
  MossTooltip,
  PopConfirm,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
  type GateBarTone,
} from '../../components/larry-ui'
import { api, isDemoMode } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { cn } from '../../lib/cn'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type { SkillItem, SkillsResponse, SkillViewFilter } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'

export interface SkillsPageProps {
  headerCenter?: ReactNode
  onSkillsCountChange?: (total: number) => void
}

type SkillSearchScope = 'name' | 'desc' | 'path'
type SkillGuardFilter = 'ALL' | 'safe' | 'caution' | 'dangerous'

function staggerStyle(ms: number): CSSProperties {
  return { '--stagger-ms': `${ms}ms` } as CSSProperties
}

const EMPTY_COUNTS: SkillsResponse['counts'] = {
  all: 0,
  global: 0,
  user: 0,
  builtin: 0,
  pending: 0,
  quarantine: 0,
}

const GUARD_FILTER_OPTIONS: readonly FacetedFilterOption<SkillGuardFilter>[] = [
  { value: 'ALL', label: '全部安全分级' },
  { value: 'safe', label: '安全', dotColor: 'var(--status-ok)' },
  { value: 'caution', label: '留意', dotColor: 'var(--status-warn)' },
  { value: 'dangerous', label: '高危', dotColor: 'var(--status-err)' },
]

interface SafetyRingSegment {
  key: string
  value: number
  color: string
}

const SAFETY_BEZEL_TICKS_36 = Array.from({ length: 36 }, (_, idx) => {
  const isMajor = idx % 3 === 0
  const angle = (idx * 10 - 90) * (Math.PI / 180)
  const cx = 58
  const cy = 58
  const rOuter = 54.5
  const rInner = isMajor ? 50 : 51.8
  return {
    idx,
    isMajor,
    x1: Number((cx + rInner * Math.cos(angle)).toFixed(2)),
    y1: Number((cy + rInner * Math.sin(angle)).toFixed(2)),
    x2: Number((cx + rOuter * Math.cos(angle)).toFixed(2)),
    y2: Number((cy + rOuter * Math.sin(angle)).toFixed(2)),
  }
})

/** Crisp 14x14 micro SVG status emblems (shield-check / alert-ring / flame-guard) for Security Tier tiles. */
function SecurityTierGlyph({ tier }: Readonly<{ tier: SkillGuardFilter }>) {
  if (tier === 'safe') {
    return (
      <svg
        width={14}
        height={14}
        viewBox="0 0 16 16"
        fill="none"
        aria-hidden="true"
        className="size-3.5 shrink-0"
      >
        <path
          d="M8 1.75L13 3.75V7.7C13 10.95 10.85 13.55 8 14.5C5.15 13.55 3 10.95 3 7.7V3.75L8 1.75Z"
          stroke="currentColor"
          strokeWidth={1.45}
          strokeLinejoin="round"
        />
        <path
          d="M5.75 8.15L7.3 9.7L10.35 6.45"
          stroke="currentColor"
          strokeWidth={1.5}
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    )
  }
  if (tier === 'caution') {
    return (
      <svg
        width={14}
        height={14}
        viewBox="0 0 16 16"
        fill="none"
        aria-hidden="true"
        className="size-3.5 shrink-0"
      >
        <circle cx={8} cy={8} r={6.1} stroke="currentColor" strokeWidth={1.35} strokeOpacity={0.9} />
        <circle
          cx={8}
          cy={8}
          r={4.1}
          stroke="currentColor"
          strokeWidth={0.85}
          strokeOpacity={0.35}
          strokeDasharray="2 2"
        />
        <path d="M8 4.9V8.35" stroke="currentColor" strokeWidth={1.55} strokeLinecap="round" />
        <circle cx={8} cy={10.8} r={0.9} fill="currentColor" />
      </svg>
    )
  }
  return (
    <svg
      width={14}
      height={14}
      viewBox="0 0 16 16"
      fill="none"
      aria-hidden="true"
      className="size-3.5 shrink-0"
    >
      <path
        d="M8 1.75L13 3.75V7.7C13 10.95 10.85 13.55 8 14.5C5.15 13.55 3 10.95 3 7.7V3.75L8 1.75Z"
        stroke="currentColor"
        strokeWidth={1.35}
        strokeLinejoin="round"
        strokeOpacity={0.85}
      />
      <path
        d="M8.15 4.8C8.95 6 9.85 6.85 9.85 8.2C9.85 9.35 9.02 10.25 8 10.25C6.98 10.25 6.15 9.35 6.15 8.2C6.15 7.5 6.5 6.9 6.95 6.4C6.95 7.05 7.35 7.45 7.7 7.5C7.6 6.55 7.75 5.55 8.15 4.8Z"
        fill="currentColor"
        fillOpacity={0.85}
      />
    </svg>
  )
}

function SafetyCenteredRing({
  safePct,
  segments,
  total,
}: Readonly<{
  safePct: number
  segments: readonly SafetyRingSegment[]
  total: number
}>) {
  const auraId = `skills-safety-aura-${useId().replaceAll(':', '')}`
  const size = 116
  const cx = size / 2
  const cy = size / 2
  const radius = 42
  const strokeWidth = 7.5
  const circumference = 2 * Math.PI * radius
  const denom = Math.max(1, total)

  const auraColor =
    safePct >= 85
      ? 'var(--status-ok)'
      : safePct >= 65
        ? 'var(--status-warn)'
        : 'var(--status-err)'

  let offsetAcc = 0
  const arcs = segments
    .filter((s) => s.value > 0)
    .map((seg) => {
      const fraction = seg.value / denom
      const length = fraction * circumference
      const startOffset = offsetAcc
      offsetAcc += length
      return {
        ...seg,
        length,
        startOffset,
      }
    })

  return (
    <div
      data-slot="skills-safety-ring"
      className="relative inline-flex shrink-0 items-center justify-center select-none"
    >
      <svg
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
        role="img"
        aria-label={`技能安全度 ${safePct}%`}
        className="shrink-0 overflow-visible"
      >
        <defs>
          <radialGradient id={auraId} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor={auraColor} stopOpacity={0.2} />
            <stop offset="65%" stopColor={auraColor} stopOpacity={0.06} />
            <stop offset="100%" stopColor={auraColor} stopOpacity={0} />
          </radialGradient>
        </defs>

        {/* Subtle ambient emerald/amber core halo */}
        <circle
          cx={cx}
          cy={cy}
          r={33}
          fill={`url(#${auraId})`}
          className="larry-core-aura motion-reduce:animate-none"
        />

        {/* Delicate outer orbital hairline */}
        <circle
          cx={cx}
          cy={cy}
          r={56.2}
          fill="none"
          stroke="var(--border-control)"
          strokeOpacity={0.38}
          strokeWidth={0.85}
          strokeDasharray="2 5"
          className="larry-orbit-cw motion-reduce:animate-none"
        />

        {/* Precision 36-tick outer instrument ring */}
        <g aria-hidden="true" className="text-muted-foreground">
          {SAFETY_BEZEL_TICKS_36.map((tick) => (
            <line
              key={tick.idx}
              x1={tick.x1}
              y1={tick.y1}
              x2={tick.x2}
              y2={tick.y2}
              stroke="currentColor"
              strokeWidth={tick.isMajor ? 1.15 : 0.8}
              strokeOpacity={tick.isMajor ? 0.45 : 0.2}
              strokeLinecap="round"
            />
          ))}
        </g>

        <circle
          cx={cx}
          cy={cy}
          r={radius}
          fill="none"
          stroke="var(--chart-track)"
          strokeWidth={strokeWidth}
        />
        {arcs.map((arc, idx) => (
          <circle
            key={arc.key}
            cx={cx}
            cy={cy}
            r={radius}
            fill="none"
            stroke={arc.color}
            strokeWidth={strokeWidth}
            strokeLinecap={arcs.length === 1 ? 'round' : 'butt'}
            strokeDasharray={`${arc.length.toFixed(2)} ${circumference.toFixed(2)}`}
            strokeDashoffset={(-arc.startOffset).toFixed(2)}
            transform={`rotate(-90 ${cx} ${cy})`}
            style={
              {
                '--ring-circ': arc.length.toFixed(2),
                '--ring-target': (-arc.startOffset).toFixed(2),
                animationDelay: `${idx * 80}ms`,
              } as CSSProperties
            }
            className="larry-ring-draw transition-[stroke-dasharray,stroke-dashoffset] duration-300 ease-out motion-reduce:transition-none"
          />
        ))}
      </svg>

      <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center text-center">
        <span className="font-mono text-[20px] leading-none font-semibold tracking-tight text-foreground tabular-nums">
          {safePct}%
        </span>
        <span className="mt-1 text-xs leading-none font-medium text-muted-foreground">安全</span>
      </div>
    </div>
  )
}

type SkillAgentTag = 'claude' | 'agy'

interface DisplaySkillItem extends SkillItem {
  mergedAgents: readonly SkillAgentTag[]
  mergedTargets: readonly string[]
}

function extractSkillAgents(item: SkillItem): SkillAgentTag[] {
  const out = new Set<SkillAgentTag>()
  const agent = (item.agent ?? '').toLowerCase()
  const target = (item.target ?? '').toLowerCase()
  if (agent === 'claude' || target.includes('claude')) out.add('claude')
  if (agent === 'agy' || target.includes('gemini') || target.includes('agy')) out.add('agy')
  return Array.from(out)
}

/**
 * Deduplicates visually identical global skill rows (e.g. bundled `cc-moss-toolkit`
 * emitted once per agent when Claude & AGY share `~/.claude/skills/`) while combining
 * their agent badges and target paths cleanly. Distinct statuses or tracks stay separate.
 */
function dedupeSkillItems(items: readonly SkillItem[]): DisplaySkillItem[] {
  const result: DisplaySkillItem[] = []
  const globalIndexByKey = new Map<string, number>()

  for (const item of items) {
    const agents = extractSkillAgents(item)
    const targets = item.target ? [item.target] : []

    if (item.track === 'global') {
      const dedupeKey = `${item.track}::${item.name}::${item.version}::${item.status}::${item.guard}`
      const existingIdx = globalIndexByKey.get(dedupeKey)
      if (existingIdx !== undefined) {
        const prev = result[existingIdx]!
        const mergedAgents = Array.from(new Set<SkillAgentTag>([...prev.mergedAgents, ...agents]))
        const mergedTargets = Array.from(new Set<string>([...prev.mergedTargets, ...targets]))
        result[existingIdx] = {
          ...prev,
          mergedAgents,
          mergedTargets,
          snapshot_count: Math.max(prev.snapshot_count, item.snapshot_count),
          description: prev.description || item.description,
        }
        continue
      }
      globalIndexByKey.set(dedupeKey, result.length)
    }

    result.push({
      ...item,
      mergedAgents: agents,
      mergedTargets: targets,
    })
  }

  return result
}

const columnHelper = createMossTableColumns<DisplaySkillItem>()

function cleanDescription(raw: string): string {
  const trimmed = raw.trim()
  if (!trimmed || trimmed === '>' || trimmed === '|' || trimmed === '>-' || trimmed === '|-') {
    return '—'
  }
  return trimmed
}

function isActionableSkill(item: SkillItem): boolean {
  return Boolean(item.update_available || item.consistency_status === 'version_drift')
}

function isQuarantinedSkill(item: SkillItem): boolean {
  return item.status === 'quarantine' || item.track === 'quarantine' || item.guard === 'dangerous'
}

function InlineSkillUpgradeButton({ item }: Readonly<{ item: SkillItem }>) {
  const caps = useCapabilities()
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [dispatching, setDispatching] = useState(false)
  const [copied, setCopied] = useState(false)
  const copyTimerRef = useRef<number | null>(null)
  const cooldown = useActionCooldown(`skills:single-upgrade:${item.name}`, 60)

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current)
    }
  }, [])

  const handleCopyFallback = useCallback(async () => {
    const cmd = `cc-moss skills update ${item.name}`
    const ok = await copyWithToast(cmd, '技能升级命令', { detail: cmd })
    if (ok) {
      setCopied(true)
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current)
      copyTimerRef.current = window.setTimeout(() => setCopied(false), 1800)
    }
  }, [item.name])

  const handleConfirm = useCallback(async () => {
    if (dispatching || cooldown.active) return
    if (!guardAction(`更新技能 ${item.name}`)) return
    setDispatching(true)
    const pending = notify.loading(`我去更新「${item.name}」…`, {
      id: `moss-skill-upgrade-${item.name}`,
    })
    try {
      await api.dispatchSkillUpgrade([item.name])
      cooldown.trigger()
      pending.settle.success(`我开始更新「${item.name}」了`, {
        description: '核查改动后安全更新，结果发你 Slack。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error(`暂时没能更新「${item.name}」`, {
        description: formatConsoleError(err, '稍后再试'),
      })
      throw err
    } finally {
      setDispatching(false)
    }
  }, [dispatching, cooldown, guardAction, item.name])

  const isDrift = item.consistency_status === 'version_drift'

  if (!caps.host_mode) {
    const fallbackCmd = `cc-moss skills update ${item.name}`
    return (
      <MossTooltip content={copied ? '已复制升级命令' : `复制命令 · ${fallbackCmd}`}>
        <button
          type="button"
          data-slot={`skill-copy-upgrade-${item.name}`}
          aria-label={`复制更新命令 ${fallbackCmd}`}
          onClick={(e) => {
            e.stopPropagation()
            void handleCopyFallback()
          }}
          className={cn(
            'inline-flex h-6 cursor-pointer items-center gap-1 rounded-full border px-2 text-xs font-semibold transition-[background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
            isDrift
              ? 'border-crimson-border bg-crimson-soft text-crimson-ink hover:bg-crimson hover:text-primary-foreground'
              : 'border-amber-border bg-amber-soft text-amber-ink hover:bg-amber hover:text-primary-foreground',
          )}
        >
          {copied ? (
            <RiCheckLine className="size-3 shrink-0" aria-hidden="true" />
          ) : (
            <RiFileCopyLine className="size-3 shrink-0" aria-hidden="true" />
          )}
          <span>{copied ? '已复制' : '复制命令'}</span>
        </button>
      </MossTooltip>
    )
  }

  const buttonTip = isFrozen
    ? freezeTooltip
    : isDrift
      ? '版本漂移 · 点击对齐更新'
      : '有新版本 · 点击更新'

  return (
    <PopConfirm
      side="bottom"
      align="end"
      title={`更新「${item.name}」？`}
      description="我核查改动后安全更新。"
      confirmLabel="开始更新"
      confirmingLabel="开始中…"
      onConfirm={handleConfirm}
      trigger={
        <MossTooltip content={buttonTip}>
          <span className="inline-flex">
            <button
              type="button"
              data-slot={`skill-inline-upgrade-${item.name}`}
              aria-label={`更新 ${item.name}`}
              disabled={dispatching || cooldown.active || isFrozen}
              onClick={(e) => e.stopPropagation()}
              className={cn(
                'inline-flex h-6 cursor-pointer items-center gap-0.5 rounded-full border px-2 text-xs font-semibold transition-[background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-55 motion-reduce:active:scale-100',
                isDrift
                  ? 'border-crimson-border bg-crimson-soft text-crimson-ink hover:bg-crimson hover:text-primary-foreground'
                  : 'border-amber-border bg-amber-soft text-amber-ink hover:bg-amber hover:text-primary-foreground',
              )}
            >
              {dispatching ? (
                <RiLoader4Line className="size-3 shrink-0 animate-spin" aria-hidden="true" />
              ) : (
                <RiArrowUpLine className="size-3 shrink-0" aria-hidden="true" />
              )}
              <span className="font-mono tabular-nums">
                {dispatching ? '中…' : cooldown.active ? `${cooldown.remainingSec}s` : '更新'}
              </span>
            </button>
          </span>
        </MossTooltip>
      }
    />
  )
}

function SkillSourceCell({ item }: Readonly<{ item: DisplaySkillItem }>) {
  const targetDetail =
    item.mergedTargets.length > 0 ? item.mergedTargets.join(' · ') : item.target || item.path
  const tip = `${item.track_label} · ${targetDetail}`

  if (item.track === 'global') {
    const hasClaude = item.mergedAgents.includes('claude')
    const hasAgy = item.mergedAgents.includes('agy')
    return (
      <MossTooltip content={tip}>
        <span aria-label={tip} className="inline-flex items-center gap-1.5">
          <span className="inline-flex items-center gap-1 rounded-md border border-status-indigo-border/55 bg-status-indigo-bg px-1.5 py-0.5 text-xs font-medium text-status-indigo">
            <RiGlobalLine className="size-3.5 shrink-0" aria-hidden="true" />
            <span>全局</span>
          </span>
          {hasClaude && <AgentIcon agent="claude" size="xs" showTooltip={false} />}
          {hasAgy && <AgentIcon agent="agy" size="xs" showTooltip={false} />}
        </span>
      </MossTooltip>
    )
  }

  if (item.track === 'user') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex items-center gap-1 rounded-md border border-primary-border/55 bg-primary-soft px-1.5 py-0.5 text-xs font-medium text-primary-ink"
        >
          <RiSparkling2Line className="size-3.5 shrink-0" aria-hidden="true" />
          <span>自学习</span>
        </span>
      </MossTooltip>
    )
  }

  if (item.track === 'quarantine') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex items-center gap-1 rounded-md border border-crimson-border/65 bg-crimson-soft px-1.5 py-0.5 text-xs font-medium text-crimson-ink"
        >
          <RiLockLine className="size-3.5 shrink-0" aria-hidden="true" />
          <span>隔离</span>
        </span>
      </MossTooltip>
    )
  }

  return (
    <MossTooltip content={tip}>
      <span
        aria-label={tip}
        className="inline-flex items-center gap-1 rounded-md border border-border bg-surface-stage px-1.5 py-0.5 text-xs font-medium text-muted-foreground"
      >
        <RiCpuLine className="size-3.5 shrink-0" aria-hidden="true" />
        <span>内置</span>
      </span>
    </MossTooltip>
  )
}

function SkillStatusDot({ item }: Readonly<{ item: SkillItem }>) {
  const isQuarantine = item.status === 'quarantine' || item.track === 'quarantine'
  const isDrift = item.consistency_status === 'version_drift'
  const isAttention =
    item.status === 'pending' || item.status === 'outdated' || Boolean(item.update_available)
  const isBuiltin = item.track === 'builtin'
  const tipParts = [item.status_label]
  if (isDrift) tipParts.push('版本漂移')
  else if (item.update_available) tipParts.push('有更新')
  if (item.version) tipParts.push(item.version)
  const tip = tipParts.join(' · ')

  const dotClass =
    isQuarantine || isDrift
      ? 'bg-crimson'
      : isAttention
        ? 'bg-amber'
        : isBuiltin
          ? 'bg-muted-foreground/55'
          : 'bg-moss'
  const shouldPing = isQuarantine || isDrift || isAttention

  return (
    <MossTooltip content={tip}>
      <span
        aria-label={tip}
        className="relative inline-flex size-2 shrink-0 items-center justify-center"
      >
        {shouldPing && (
          <span
            aria-hidden="true"
            className={cn(
              'larry-dot-ping motion-reduce:animate-none absolute inset-0 rounded-full',
              dotClass,
            )}
          />
        )}
        <span aria-hidden="true" className={cn('relative size-2 rounded-full', dotClass)} />
      </span>
    </MossTooltip>
  )
}

function SkillSecurityIcons({ item }: Readonly<{ item: SkillItem }>) {
  const isDangerous = item.guard === 'dangerous' || item.status === 'quarantine' || item.track === 'quarantine'
  const isCaution = !isDangerous && item.guard === 'caution'
  const lower = item.linter.toLowerCase()
  const isBlock = lower.includes('阻断') || lower.includes('error') || lower.includes('fail')
  const isWarn =
    !isBlock &&
    (lower.includes('oversized') ||
      lower.includes('warn') ||
      (lower.includes('告警') && !lower.startsWith('0')))
  const warnMatch = item.linter.match(/(\d+)/)
  const warnNum = warnMatch ? warnMatch[1] : null

  const safetyTip = isDangerous
    ? `${item.guard_label} · 高危`
    : isCaution
      ? `${item.guard_label} · 留意`
      : `${item.guard_label} · 安全`

  return (
    <div className="inline-flex items-center justify-center gap-2">
      <MossTooltip content={safetyTip}>
        <span
          aria-label={safetyTip}
          className={cn(
            'inline-flex items-center justify-center',
            isDangerous ? 'text-crimson' : isCaution ? 'text-warning' : 'text-status-teal',
          )}
        >
          {isDangerous ? (
            <RiShieldFlashFill className="size-4" aria-hidden="true" />
          ) : isCaution ? (
            <RiShieldFlashLine className="size-4" aria-hidden="true" />
          ) : (
            <RiShieldCheckFill className="size-4" aria-hidden="true" />
          )}
        </span>
      </MossTooltip>

      <MossTooltip content={`体检：${item.linter}`}>
        {isBlock ? (
          <span
            aria-label={item.linter}
            className="inline-flex items-center gap-0.5 rounded-full border border-crimson-border/75 bg-crimson-soft px-1.5 py-0.5 text-xs font-medium text-crimson-ink"
          >
            <RiErrorWarningFill className="size-3 shrink-0" aria-hidden="true" />
          </span>
        ) : isWarn ? (
          <span
            aria-label={item.linter}
            className="inline-flex items-center gap-0.5 rounded-full border border-warning-border/85 bg-warning-bg px-1.5 py-0.5 font-mono text-xs font-medium text-warning-foreground tabular-nums"
          >
            <RiAlertLine className="size-3 shrink-0" aria-hidden="true" />
            {warnNum && <span>{warnNum}</span>}
          </span>
        ) : (
          <span
            aria-label={item.linter}
            className="inline-flex items-center justify-center text-status-teal/75"
          >
            <RiCheckDoubleLine className="size-3.5" aria-hidden="true" />
          </span>
        )}
      </MossTooltip>
    </div>
  )
}

function filterDemoItems(
  items: readonly SkillItem[],
  view: SkillViewFilter,
  guard: SkillGuardFilter,
  scope: SkillSearchScope,
  query: string,
): SkillItem[] {
  const q = query.trim().toLowerCase()
  return items.filter((item) => {
    if (view === 'global' && item.track !== 'global') return false
    if (view === 'user' && item.track !== 'user') return false
    if (view === 'builtin' && item.track !== 'builtin') return false
    if (view === 'pending' && item.status !== 'pending') return false
    if (view === 'quarantine' && item.track !== 'quarantine' && item.status !== 'quarantine') {
      return false
    }
    if (guard !== 'ALL' && item.guard !== guard) return false
    if (q) {
      const target =
        scope === 'name'
          ? item.name
          : scope === 'desc'
            ? item.description
            : item.path
      if (!target.toLowerCase().includes(q)) return false
    }
    return true
  })
}

const isSkillViewFilter = isOneOf<SkillViewFilter>([
  'all',
  'global',
  'user',
  'builtin',
  'pending',
  'quarantine',
])
const isSkillGuardFilter = isOneOf<SkillGuardFilter>(['ALL', 'safe', 'caution', 'dangerous'])
const isSkillSearchScope = isOneOf<SkillSearchScope>(['name', 'desc', 'path'])

const EMPTY_SKILL_ITEMS: readonly SkillItem[] = []

let cachedSkillsData: SkillsResponse | null = null
let cachedFleetItems: SkillItem[] | null = null

export function SkillsPage({ headerCenter, onSkillsCountChange }: Readonly<SkillsPageProps>) {
  const caps = useCapabilities()
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [bulkUpgradeCopied, setBulkUpgradeCopied] = useState(false)
  const bulkCopyTimerRef = useRef<number | null>(null)
  const [view, setView] = usePersistedState<SkillViewFilter>('skills.view', 'all', {
    validate: isSkillViewFilter,
  })
  const [guard, setGuard] = usePersistedState<SkillGuardFilter>('skills.guard', 'ALL', {
    validate: isSkillGuardFilter,
  })
  const [scope, setScope] = usePersistedState<SkillSearchScope>('skills.scope', 'name', {
    validate: isSkillSearchScope,
  })
  const [actionableOnly, setActionableOnly] = useState(false)
  const [query, setQuery] = useState('')

  const [data, setData] = useState<SkillsResponse | null>(() => cachedSkillsData)
  const [fleetItems, setFleetItems] = useState<SkillItem[] | null>(() => cachedFleetItems)
  const [loading, setLoading] = useState(() => cachedSkillsData === null)
  const [checkingUpdates, setCheckingUpdates] = useState(false)
  const [dispatchingUpgrade, setDispatchingUpgrade] = useState(false)
  const checkCooldown = useActionCooldown('skills:check-updates', 30)
  const upgradeCooldown = useActionCooldown('skills:dispatch-upgrade', 60)
  const [error, setError] = useState<string | null>(null)

  const loadSkills = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!silent && cachedSkillsData === null) setLoading(true)
      setError(null)
      try {
        const res = await api.getSkills(
          {
            view,
            guard: guard === 'ALL' ? undefined : guard,
            scope,
            q: query.trim() || undefined,
          },
          signal,
        )
        if (!signal?.aborted) {
          cachedSkillsData = res
          setData(res)
          if (view === 'all' && guard === 'ALL' && !query.trim()) {
            cachedFleetItems = res.items
            setFleetItems(res.items)
          }
          onSkillsCountChange?.(res.counts.all)
        }
      } catch (err: unknown) {
        if (signal?.aborted) return
        setError(formatConsoleError(err, '加载技能列表失败'))
      } finally {
        if (!signal?.aborted) {
          setLoading(false)
        }
      }
    },
    [view, guard, scope, query, onSkillsCountChange],
  )

  useEffect(() => {
    const controller = new AbortController()
    void loadSkills(controller.signal, cachedSkillsData !== null)
    return () => controller.abort()
  }, [loadSkills])

  // Populate fleet-wide snapshot once if the page opens with persisted filters active
  useEffect(() => {
    if (fleetItems !== null) return
    if (view === 'all' && guard === 'ALL' && !query.trim()) return
    const controller = new AbortController()
    api
      .getSkills({ view: 'all' }, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) {
          cachedFleetItems = res.items
          setFleetItems(res.items)
        }
      })
      .catch(() => {
        // Non-fatal fallback to current items
      })
    return () => controller.abort()
  }, [fleetItems, view, guard, query])

  useDashboardRefresh(() => loadSkills(undefined, true), { mode: 'manual', label: '刷新技能列表' })

  const rawCounts = data?.counts ?? EMPTY_COUNTS
  const snapshotRawItems = fleetItems ?? data?.items ?? EMPTY_SKILL_ITEMS
  const dedupedSnapshotItems = useMemo(
    () => dedupeSkillItems(snapshotRawItems),
    [snapshotRawItems],
  )
  const dedupeDelta = Math.max(0, snapshotRawItems.length - dedupedSnapshotItems.length)

  const counts = useMemo<SkillsResponse['counts']>(
    () => ({
      ...rawCounts,
      all: Math.max(0, rawCounts.all - dedupeDelta),
      global: Math.max(0, rawCounts.global - dedupeDelta),
    }),
    [rawCounts, dedupeDelta],
  )

  const visibleItems = useMemo<DisplaySkillItem[]>(() => {
    const raw = data?.items ?? []
    const base = isDemoMode() ? filterDemoItems(raw, view, guard, scope, query) : raw
    const deduped = dedupeSkillItems(base)
    if (actionableOnly) {
      return deduped.filter(isActionableSkill)
    }
    return deduped
  }, [data?.items, view, guard, scope, query, actionableOnly])

  const viewTabs = useMemo<readonly AdaptiveTabItem<SkillViewFilter>[]>(
    () => [
      { value: 'all', label: '全部', count: counts.all },
      { value: 'global', label: '全局', count: counts.global },
      { value: 'user', label: '自学习', count: counts.user },
      { value: 'builtin', label: '内置', count: counts.builtin },
      { value: 'pending', label: '待批', count: counts.pending },
      { value: 'quarantine', label: '隔离', count: counts.quarantine },
    ],
    [counts],
  )

  const hasActiveFilters =
    view !== 'all' || guard !== 'ALL' || query.trim() !== '' || scope !== 'name' || actionableOnly

  const handleResetFilters = useCallback(() => {
    setView('all')
    setGuard('ALL')
    setScope('name')
    setActionableOnly(false)
    setQuery('')
  }, [setView, setGuard, setScope])

  const handleViewChange = useCallback(
    (nextView: SkillViewFilter) => {
      setActionableOnly(false)
      setView(nextView)
    },
    [setView],
  )

  const pageSearchItems = useMemo<PageSearchItem[]>(
    () =>
      (data?.items ?? []).map((item) => ({
        id: `skill:${item.id}`,
        title: item.name,
        subtitle: item.description || item.path,
        group: 'skills',
        badge: item.override_active
          ? '已自定义'
          : item.update_available
            ? '有更新'
            : item.consistency_status === 'version_drift'
              ? '版本漂移'
              : item.track_label,
        metaText: item.version || undefined,
        keywords: [item.track_label, item.path, item.description, item.source_repo ?? ''].filter(
          Boolean,
        ),
        icon: <RiSparkling2Fill className="size-4" aria-hidden="true" />,
        onSelect: () => setQuery(item.name),
      })),
    [data?.items],
  )

  usePageSearch({
    placeholder: '搜索技能…',
    query,
    onQueryChange: setQuery,
    items: pageSearchItems,
    groupLabels: { skills: '技能库' },
  })

  const handleRefresh = useCallback(() => {
    void loadSkills(undefined, true)
  }, [loadSkills])

  const handleCheckUpdates = useCallback(async () => {
    if (checkingUpdates || checkCooldown.active) return
    if (!guardAction('检查技能更新')) return
    setCheckingUpdates(true)
    const pending = notify.loading('我去核查上游技能版本…', {
      id: 'moss-skills-check',
    })
    try {
      const res = await api.checkSkillUpdates()
      const foundActionable = res.updates_available > 0 || res.drift > 0
      if (foundActionable) {
        pending.settle.warning('发现可更新技能', { description: res.message })
      } else {
        checkCooldown.trigger()
        pending.settle.success('技能版本均已对齐', { description: res.message })
      }
      await loadSkills(undefined, true)
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('检查技能更新失败', {
        description: formatConsoleError(err, '稍后再试'),
      })
    } finally {
      setCheckingUpdates(false)
    }
  }, [checkingUpdates, checkCooldown, guardAction, loadSkills])

  const handleDispatchUpgrade = useCallback(async () => {
    if (dispatchingUpgrade || upgradeCooldown.active) return
    if (!guardAction('更新技能')) return
    setDispatchingUpgrade(true)
    const pending = notify.loading('我去准备更新技能…', {
      id: 'moss-skills-upgrade',
    })
    try {
      await api.dispatchSkillUpgrade()
      upgradeCooldown.trigger()
      pending.settle.success('我开始更新技能了', {
        description: '核查改动后逐一更新，结果发你 Slack。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('暂时没能开始更新', {
        description: formatConsoleError(err, '稍后再试'),
      })
      throw err
    } finally {
      setDispatchingUpgrade(false)
    }
  }, [dispatchingUpgrade, upgradeCooldown, guardAction])

  useEffect(() => {
    return () => {
      if (bulkCopyTimerRef.current !== null) window.clearTimeout(bulkCopyTimerRef.current)
    }
  }, [])

  const handleCopyBulkUpgrade = useCallback(async () => {
    const cmd = 'cc-moss skills update'
    const ok = await copyWithToast(cmd, '技能升级命令', { detail: cmd })
    if (ok) {
      setBulkUpgradeCopied(true)
      if (bulkCopyTimerRef.current !== null) window.clearTimeout(bulkCopyTimerRef.current)
      bulkCopyTimerRef.current = window.setTimeout(() => setBulkUpgradeCopied(false), 1800)
    }
  }, [])

  const updatesAvailableCount = counts.updates_available ?? 0
  const driftCount = counts.drift ?? 0
  const actionableTotal = updatesAvailableCount + driftCount

  const analytics = useMemo(() => {
    let safe = 0
    let caution = 0
    let dangerous = 0
    let customCount = 0

    for (const item of dedupedSnapshotItems) {
      if (item.guard === 'dangerous') dangerous += 1
      else if (item.guard === 'caution') caution += 1
      else safe += 1

      if (item.override_active || item.track === 'user') {
        customCount += 1
      }
    }

    const totalSnapshot = dedupedSnapshotItems.length
    const denom = Math.max(1, totalSnapshot)
    const safePct = totalSnapshot > 0 ? Math.round((safe / denom) * 100) : 100
    const alignedTotal = Math.max(counts.all, totalSnapshot)
    const alignedCount = Math.max(0, alignedTotal - actionableTotal)

    const ringSegments: SafetyRingSegment[] = [
      { key: 'safe', value: safe, color: 'var(--status-ok)' },
      { key: 'caution', value: caution, color: 'var(--status-warn)' },
      { key: 'dangerous', value: dangerous, color: 'var(--status-err)' },
    ]

    const trackRows: {
      key: SkillViewFilter
      label: string
      value: number
      color: string
      icon: typeof RiGlobalLine
    }[] = [
      {
        key: 'global',
        label: '全局',
        value: counts.global,
        color: 'var(--status-info)',
        icon: RiGlobalLine,
      },
      {
        key: 'builtin',
        label: '内置',
        value: counts.builtin,
        color: 'var(--status-ok)',
        icon: RiCpuLine,
      },
      {
        key: 'user',
        label: '自学习',
        value: counts.user,
        color: 'var(--brand-accent)',
        icon: RiSparkling2Line,
      },
      {
        key: 'quarantine',
        label: '隔离',
        value: counts.quarantine,
        color: 'var(--status-err)',
        icon: RiLockLine,
      },
    ]

    const guardRows: { key: SkillGuardFilter; label: string; value: number; color: string }[] = [
      { key: 'safe', label: '安全', value: safe, color: 'var(--status-ok)' },
      { key: 'caution', label: '留意', value: caution, color: 'var(--status-warn)' },
      { key: 'dangerous', label: '高危', value: dangerous, color: 'var(--status-err)' },
    ]

    const trackTotal = Math.max(
      1,
      trackRows.reduce((sum, r) => sum + r.value, 0),
    )
    const guardTotal = Math.max(1, safe + caution + dangerous)

    return {
      safePct,
      totalSnapshot,
      alignedCount,
      alignedTotal,
      customCount,
      ringSegments,
      trackRows,
      trackTotal,
      guardRows,
      guardTotal,
    }
  }, [dedupedSnapshotItems, counts, actionableTotal])

  const viewTabsElement = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="技能分类切换"
        items={viewTabs}
        value={view}
        onChange={handleViewChange}
      />
    ),
    [viewTabs, view, handleViewChange],
  )

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        <FacetedFilter
          compact="lit"
          align="end"
          label="安全分级"
          ariaLabel="安全分级筛选"
          value={guard}
          allValue="ALL"
          onChange={setGuard}
          options={GUARD_FILTER_OPTIONS}
          icon={<RiShieldCheckLine className="size-3.5 shrink-0" aria-hidden="true" />}
        />

        {hasActiveFilters && (
          <MossTooltip side="bottom" content="重置筛选">
            <button
              type="button"
              aria-label="重置筛选"
              onClick={handleResetFilters}
              className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiCloseLine className="size-3.5" aria-hidden="true" />
            </button>
          </MossTooltip>
        )}

        {actionableTotal > 0 && caps.host_mode ? (
          <PopConfirm
            side="bottom"
            align="end"
            title={`更新这 ${actionableTotal} 项技能？`}
            description="我核查改动后逐一更新，结果发你 Slack。"
            confirmLabel="开始更新"
            confirmingLabel="开始中…"
            onConfirm={handleDispatchUpgrade}
            trigger={
              <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                <span className="inline-flex">
                  <button
                    type="button"
                    data-slot="skills-primary-action-btn"
                    aria-label={`更新 ${actionableTotal} 项技能`}
                    disabled={dispatchingUpgrade || upgradeCooldown.active || isFrozen}
                    className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-2.5 text-xs font-semibold text-primary-foreground shadow-xs transition-[background-color,transform] duration-150 ease-out hover:bg-primary-hover enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px] motion-reduce:active:scale-100"
                  >
                    {dispatchingUpgrade ? (
                      <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                    ) : (
                      <RiSparkling2Fill className="size-3.5 shrink-0" aria-hidden="true" />
                    )}
                    <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                      {dispatchingUpgrade
                        ? '开始中…'
                        : upgradeCooldown.active
                          ? `更新中 · ${upgradeCooldown.remainingSec}s`
                          : `更新 ${actionableTotal} 项`}
                    </span>
                  </button>
                </span>
              </MossTooltip>
            }
          />
        ) : actionableTotal > 0 ? (
          <MossTooltip
            content={
              bulkUpgradeCopied ? '已复制升级命令' : '复制命令 · cc-moss skills update'
            }
          >
            <button
              type="button"
              data-slot="skills-copy-upgrade-btn"
              aria-label="复制技能升级命令 cc-moss skills update"
              onClick={() => void handleCopyBulkUpgrade()}
              className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-amber-border bg-amber-soft px-2.5 text-xs font-semibold text-amber-ink transition-[background-color,color,transform] duration-150 ease-out hover:bg-amber hover:text-primary-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              {bulkUpgradeCopied ? (
                <RiCheckLine className="size-3.5 shrink-0" aria-hidden="true" />
              ) : (
                <RiFileCopyLine className="size-3.5 shrink-0" aria-hidden="true" />
              )}
              <span className="hidden whitespace-nowrap sm:inline">
                {bulkUpgradeCopied ? '已复制命令' : `复制升级命令 (${actionableTotal})`}
              </span>
            </button>
          </MossTooltip>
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
                data-slot="skills-primary-action-btn"
                aria-label="检查技能更新"
                disabled={checkingUpdates || checkCooldown.active || upgradeCooldown.active || isFrozen}
                onClick={() => void handleCheckUpdates()}
                className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-semibold text-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-55 sm:min-w-[116px] motion-reduce:active:scale-100"
              >
                {checkingUpdates ? (
                  <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                ) : (
                  <RiArrowUpCircleLine className="size-3.5 shrink-0" aria-hidden="true" />
                )}
                <span className="hidden whitespace-nowrap font-mono tabular-nums sm:inline">
                  {checkingUpdates
                    ? '检查中…'
                    : upgradeCooldown.active
                      ? `更新中 · ${upgradeCooldown.remainingSec}s`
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
      caps.host_mode,
      isFrozen,
      freezeTooltip,
      guard,
      setGuard,
      hasActiveFilters,
      checkingUpdates,
      dispatchingUpgrade,
      bulkUpgradeCopied,
      checkCooldown.active,
      checkCooldown.remainingSec,
      upgradeCooldown.active,
      upgradeCooldown.remainingSec,
      actionableTotal,
      handleResetFilters,
      handleCheckUpdates,
      handleDispatchUpgrade,
      handleCopyBulkUpgrade,
    ],
  )

  usePageChrome({
    center: headerCenter ?? viewTabsElement,
    right: headerRight,
    layoutMode: 'fixed',
    contentMaxWidth: 'full',
    contentPadding: 'compact',
  })

  const columns = useMemo(
    () => [
      columnHelper.accessor('name', {
        header: '技能',
        cell: (info) => {
          const item = info.row.original
          const showInlineUpgrade = isActionableSkill(item) && !isQuarantinedSkill(item)
          return (
            <div className="inline-flex items-center gap-2.5">
              <SkillStatusDot item={item} />
              <div className="inline-flex flex-wrap items-center gap-1.5">
                <strong className="font-mono text-[12.5px] font-semibold text-foreground">
                  {info.getValue()}
                </strong>
                {item.version && (
                  <span className="font-mono text-xs text-subtle">{item.version}</span>
                )}
                {item.override_active && (
                  <MossTooltip content="本地已自定义">
                    <span
                      data-slot="skill-override-badge"
                      aria-label="本地已自定义"
                      className="inline-flex size-4.5 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink"
                    >
                      <RiSparkling2Line className="size-2.5" aria-hidden="true" />
                    </span>
                  </MossTooltip>
                )}
                {showInlineUpgrade && <InlineSkillUpgradeButton item={item} />}
                {item.source_repo && (
                  <MossTooltip content={item.source_repo}>
                    <span
                      aria-label={item.source_repo}
                      className="inline-flex items-center text-subtle"
                    >
                      <RiGitBranchLine className="size-3" aria-hidden="true" />
                    </span>
                  </MossTooltip>
                )}
              </div>
            </div>
          )
        },
      }),
      columnHelper.accessor('track', {
        header: '来源',
        cell: (info) => <SkillSourceCell item={info.row.original} />,
      }),
      columnHelper.accessor('guard', {
        header: '安全',
        meta: { align: 'center' },
        cell: (info) => <SkillSecurityIcons item={info.row.original} />,
      }),
      columnHelper.accessor('description', {
        header: '说明',
        enableSorting: false,
        cell: (info) => {
          const text = cleanDescription(info.getValue())
          return (
            <span className="block max-w-[460px] truncate text-muted-foreground">
              {text}
            </span>
          )
        },
      }),
      columnHelper.accessor('updated_label', {
        header: '更新',
        meta: {
          align: 'right',
          numeric: true,
          headerClassName: 'pr-4',
          cellClassName: 'pr-4',
        },
        cell: (info) => {
          const snaps = info.row.original.snapshot_count
          return (
            <div className="inline-flex items-center justify-end gap-2 font-mono text-xs text-subtle tabular-nums">
              {snaps > 0 && (
                <MossTooltip content={`${snaps} 份快照`}>
                  <span className="inline-flex items-center gap-0.5 text-muted-foreground">
                    <RiHistoryLine className="size-3" aria-hidden="true" />
                    <span>{snaps}</span>
                  </span>
                </MossTooltip>
              )}
              <span>{info.getValue()}</span>
            </div>
          )
        },
      }),
    ],
    [],
  )

  const getRowGateTone = useCallback((row: DisplaySkillItem): GateBarTone => {
    if (isQuarantinedSkill(row)) return 'crimson'
    if (row.status === 'pending' || row.status === 'outdated' || isActionableSkill(row)) {
      return 'amber'
    }
    return null
  }, [])

  const handleToggleActionable = useCallback(() => {
    if (actionableTotal > 0) {
      setView('all')
      setGuard('ALL')
      setActionableOnly((curr) => !curr)
    } else {
      handleResetFilters()
    }
  }, [actionableTotal, handleResetFilters, setGuard, setView])

  if (loading && !data) {
    return (
      <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
        <div className="grid shrink-0 grid-cols-1 gap-3 lg:grid-cols-12">
          <div className="larry-shimmer h-[152px] rounded-2xl lg:col-span-6" />
          <div className="larry-shimmer h-[152px] rounded-2xl lg:col-span-6" />
        </div>
        <div className="larry-shimmer min-h-[260px] flex-1 rounded-2xl" />
      </div>
    )
  }

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
      {/* Top Row: Clean 2-Column Compact Summary Bar (zero redundant cards, zero nested colored boxes) */}
      {data && (
        <section
          aria-label="技能指标"
          data-slot="skills-visual-charts"
          className="grid shrink-0 grid-cols-1 items-stretch gap-3 lg:grid-cols-12"
        >
          {/* Left (6 cols): Unified Safety Overview (Ring + clean 3-stat inline divider strip) */}
          <div
            style={staggerStyle(0)}
            className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] motion-reduce:animate-none lg:col-span-6"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <RiShieldStarLine className="size-4 text-status-teal" aria-hidden="true" />
                <h2 className="m-0 text-[13.5px] font-semibold text-foreground">安全概览</h2>
              </div>
              <div className="flex items-center gap-2">
                {guard !== 'ALL' && (
                  <button
                    type="button"
                    onClick={() => setGuard('ALL')}
                    aria-label="重置安全筛选"
                    className="inline-flex size-6 cursor-pointer items-center justify-center rounded-full border border-border bg-surface-stage text-muted-foreground transition-[border-color,color,transform] duration-150 ease-out hover:border-border-control hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                  >
                    <RiCloseLine className="size-3.5" aria-hidden="true" />
                  </button>
                )}
                {actionableTotal > 0 ? (
                  <button
                    type="button"
                    onClick={handleToggleActionable}
                    aria-pressed={actionableOnly}
                    aria-label={`筛选 ${actionableTotal} 项可更新技能`}
                    className={cn(
                      'inline-flex cursor-pointer items-center gap-0.5 rounded-full border px-2 py-0.5 font-mono text-xs font-semibold tabular-nums transition-[border-color,background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                      actionableOnly
                        ? 'border-warning bg-warning text-primary-foreground'
                        : 'border-warning-border bg-warning-bg text-warning-foreground hover:border-warning',
                    )}
                  >
                    <RiArrowUpLine className="size-3.5 shrink-0" aria-hidden="true" />
                    <span>{actionableTotal} 待更新</span>
                  </button>
                ) : (
                  <span className="font-mono text-xs text-muted-foreground tabular-nums">
                    共 {counts.all} 项
                  </span>
                )}
              </div>
            </div>

            <div className="flex flex-1 flex-col items-center gap-4 sm:flex-row">
              <SafetyCenteredRing
                safePct={analytics.safePct}
                segments={analytics.ringSegments}
                total={analytics.totalSnapshot}
              />

              <div className="grid w-full min-w-0 flex-1 grid-cols-3 divide-x divide-border/70">
                {analytics.guardRows.map((row) => {
                  const active = guard === row.key
                  const pct = Math.round((row.value / analytics.guardTotal) * 100)
                  const isSafe = row.key === 'safe'
                  const isCaution = row.key === 'caution'
                  const isDangerActive = row.key === 'dangerous' && row.value > 0

                  const labelClass = isSafe
                    ? 'text-status-teal'
                    : isCaution
                      ? 'text-warning-foreground'
                      : isDangerActive
                        ? 'text-crimson-ink'
                        : 'text-muted-foreground'

                  return (
                    <button
                      key={row.key}
                      type="button"
                      aria-pressed={active}
                      onClick={() => {
                        setActionableOnly(false)
                        setGuard(active ? 'ALL' : row.key)
                      }}
                      className={cn(
                        'flex cursor-pointer flex-col gap-1.5 rounded-lg px-3 py-2 text-left transition-[background-color,transform] duration-150 ease-out first:pl-2 last:pr-2 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                        active ? 'bg-primary-soft/65' : 'hover:bg-muted/50',
                      )}
                    >
                      <span className={cn('inline-flex items-center gap-1.5 text-xs font-medium', labelClass)}>
                        <SecurityTierGlyph tier={row.key} />
                        <span>{row.label}</span>
                      </span>
                      <span className="font-mono text-xl leading-none font-semibold text-foreground tabular-nums">
                        {row.value}
                      </span>
                      <span className="font-mono text-xs text-muted-foreground tabular-nums">
                        {pct}%
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>
          </div>

          {/* Right (6 cols): Source Composition Bar + Clean 4-Stat Inline Divider Strip */}
          <div
            style={staggerStyle(55)}
            className="larry-board-card-enter flex flex-col justify-between gap-3 rounded-2xl border border-border bg-card p-4 shadow-[var(--shadow-card)] motion-reduce:animate-none lg:col-span-6"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <RiGitBranchLine className="size-4 text-status-indigo" aria-hidden="true" />
                <h2 className="m-0 text-[13.5px] font-semibold text-foreground">来源构成</h2>
              </div>
              <div className="flex items-center gap-2">
                {view !== 'all' ? (
                  <button
                    type="button"
                    onClick={() => handleViewChange('all')}
                    aria-label="重置来源筛选"
                    className="inline-flex size-6 cursor-pointer items-center justify-center rounded-full border border-border bg-surface-stage text-muted-foreground transition-[border-color,color,transform] duration-150 ease-out hover:border-border-control hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                  >
                    <RiCloseLine className="size-3.5" aria-hidden="true" />
                  </button>
                ) : (
                  <span className="font-mono text-xs text-muted-foreground tabular-nums">
                    对齐 {analytics.alignedCount}/{analytics.alignedTotal}
                    {analytics.customCount > 0 ? ` · 定制 ${analytics.customCount}` : ''}
                  </span>
                )}
              </div>
            </div>

            <div className="flex flex-1 flex-col justify-between gap-3.5">
              <div
                role="img"
                aria-label="技能来源占比"
                className="flex h-2.5 w-full gap-[2px] overflow-hidden rounded-full bg-muted"
              >
                {analytics.trackRows
                  .filter((r) => r.value > 0)
                  .map((row, idx) => {
                    const pct = (row.value / analytics.trackTotal) * 100
                    const isDimmed = view !== 'all' && view !== row.key
                    return (
                      <MossTooltip
                        key={row.key}
                        content={`${row.label} · ${row.value} 项 (${Math.round(pct)}%)`}
                      >
                        <span
                          style={{
                            width: `${pct}%`,
                            backgroundColor: row.color,
                            opacity: isDimmed ? 0.28 : 1,
                            ...staggerStyle(90 + idx * 45),
                          }}
                          className="larry-bar-grow block h-full origin-left first:rounded-l-full last:rounded-r-full transition-opacity duration-200 motion-reduce:animate-none"
                        />
                      </MossTooltip>
                    )
                  })}
              </div>

              <div className="grid grid-cols-2 border-t border-border/65 pt-2 sm:grid-cols-4 sm:border-t-0 sm:pt-0 sm:divide-x sm:divide-border/70">
                {analytics.trackRows.map((row, idx) => {
                  const active = view === row.key
                  return (
                    <button
                      key={row.key}
                      type="button"
                      aria-pressed={active}
                      onClick={() => handleViewChange(active ? 'all' : row.key)}
                      className={cn(
                        'flex cursor-pointer flex-col gap-1 rounded-lg px-2.5 py-2 text-left transition-[background-color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                        idx % 2 === 0 && 'max-sm:border-r max-sm:border-border/60',
                        idx >= 2 && 'max-sm:border-t max-sm:border-border/60',
                        active ? 'bg-primary-soft/65 text-foreground' : 'hover:bg-muted/50',
                      )}
                    >
                      <span className="inline-flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                        <span
                          className="size-2 shrink-0 rounded-full"
                          style={{ backgroundColor: row.color }}
                          aria-hidden="true"
                        />
                        <span className="truncate">{row.label}</span>
                      </span>
                      <span className="font-mono text-xl leading-none font-semibold text-foreground tabular-nums">
                        {row.value}
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>
          </div>
        </section>
      )}

      {headerCenter && (
        <div
          data-slot="skills-track-toolbar"
          className="flex shrink-0 items-center justify-between gap-2"
        >
          <div className="min-w-0 flex-1">
            <AdaptiveTabSwitch
              size="sm"
              variant="segmented"
              label="技能分类切换"
              items={viewTabs}
              value={view}
              onChange={handleViewChange}
            />
          </div>
          <span className="shrink-0 font-mono text-xs text-muted-foreground tabular-nums">
            {visibleItems.length === counts.all
              ? `共 ${counts.all} 项`
              : `${visibleItems.length} / ${counts.all} 项`}
          </span>
        </div>
      )}

      {error && data && (
        <div
          role="alert"
          className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-card px-3.5 py-2 text-xs text-foreground shadow-[var(--shadow-sm)]"
        >
          <span className="text-muted-foreground">刷新技能列表失败：{error}</span>
          <button
            type="button"
            onClick={handleRefresh}
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2.5 text-xs font-semibold text-foreground transition-[border-color,background-color,transform] duration-150 ease-out hover:border-border-control hover:bg-muted enabled:active:scale-[0.96] motion-reduce:active:scale-100"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )}

      {error && !data ? (
        <ConsoleErrorState
          variant="container"
          title="技能列表加载失败"
          error={error}
          retrying={loading}
          onRetry={handleRefresh}
        />
      ) : (
        <DataTable
          fillHeight
          data={visibleItems}
          columns={columns}
          getRowId={(row) => row.id}
          getRowGateTone={getRowGateTone}
          loading={loading}
          defaultPageSize={20}
          ariaLabel="技能列表"
          emptyTitle="暂无匹配技能"
          emptyDescription="清空筛选试试"
          footerHint={`共 ${visibleItems.length} 项`}
        />
      )}
    </div>
  )
}
