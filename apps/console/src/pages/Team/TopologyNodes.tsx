import {
  RiAlertLine,
  RiArrowDownLine,
  RiArrowRightSLine,
  RiArrowUpLine,
  RiCheckDoubleLine,
  RiDraggable,
  RiFireFill,
  RiFlashlightFill,
  RiFolder3Fill,
  RiGitBranchLine,
  RiGroupLine,
  RiHashtag,
  RiLock2Line,
  RiMoonClearLine,
  RiNodeTree,
  RiRobot2Line,
  RiShieldCheckLine,
  RiTimeLine,
  RiTimerFlashLine,
  RiUserAddLine,
  RiUserLine,
  RiVipCrownFill,
  RiWifiOffLine,
} from '@remixicon/react'
import {
  Handle,
  Position,
  useViewportStore,
  type NodeProps,
  type NodeTypes,
} from '@xyflow/react'
import { memo, useState, type CSSProperties } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { CcMossIcon } from '../../components/CcMossIcon'
import { MossTooltip, StatusPill, useIsTabletOrBelow } from '../../components/larry-ui'
import { cn } from '../../lib/cn'
import { formatTokenCount } from '../../lib/format'
import { resolveContextUsageVisual } from './NodeInspectorContextSection'
import { getRoleVisual } from './roleMeta'
import { sessionStatusMeta } from './sessionStatus'
import type {
  DirectFleetNodeData,
  MossKubeNodeData,
  OrphanPoolNodeData,
  OwnerNodeData,
  SessionAgentNodeData,
  SlackChannelNodeData,
  SlackColleagueNodeData,
  SlackGroupNodeData,
  SubTeamGroupNodeData,
} from './topologyLayout'

export const OwnerNode = memo(function OwnerNode({
  data,
  selected,
}: NodeProps & { data: OwnerNodeData }) {
  const [imgBroken, setImgBroken] = useState(false)
  const { owner, highlighted, dimmed } = data
  const showAvatar = Boolean(owner.has_avatar && owner.avatar_url && !imgBroken)

  return (
    <div
      data-slot="topology-owner-node"
      className={[
        'w-[240px] cursor-pointer rounded-[var(--r-card)] border bg-card px-3.5 py-2.5 shadow-[var(--shadow-card)] transition-[transform,box-shadow,border-color,opacity] duration-150',
        selected || highlighted
          ? 'border-primary ring-2 ring-primary/25 shadow-[var(--shadow-hover)]'
          : 'border-primary-border/80 hover:border-primary',
        dimmed && 'opacity-35',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      <div className="flex items-center gap-3">
        <div className="relative shrink-0">
          {showAvatar ? (
            <img
              src={owner.avatar_url!}
              alt={owner.name}
              onError={() => setImgBroken(true)}
              className="size-10 rounded-full border border-primary-border object-cover"
            />
          ) : (
            <span className="inline-flex size-10 items-center justify-center rounded-full border border-primary-border bg-primary-soft font-mono text-xs font-bold text-primary-ink">
              {owner.initials || 'OW'}
            </span>
          )}
          <span
            aria-label="Owner"
            className="absolute -right-0.5 -bottom-0.5 inline-flex size-4.5 items-center justify-center rounded-full border-[1.5px] border-card bg-primary text-primary-foreground"
          >
            <RiVipCrownFill className="size-2.5" aria-hidden="true" />
          </span>
        </div>

        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="truncate text-[13.5px] font-semibold text-foreground">
              {owner.name || 'Owner'}
            </span>
          </div>
          <div className="mt-1 flex items-center gap-1.5">
            <StatusPill tone="primary" size="xs">
              <RiVipCrownFill className="size-2.5" aria-hidden="true" />
              <span>Owner · 决策者</span>
            </StatusPill>
          </div>
        </div>
      </div>

      <Handle type="source" position={Position.Bottom} id="bottom" />
    </div>
  )
})

export const MossKubeNode = memo(function MossKubeNode({
  data,
  selected,
}: NodeProps & { data: MossKubeNodeData }) {
  const [imgBroken, setImgBroken] = useState(false)
  const { moss, hostMode, stats, highlighted, dimmed } = data
  const showAvatar = Boolean(moss.has_avatar && moss.avatar_url && !imgBroken)

  return (
    <div
      data-slot="topology-moss-node"
      className={[
        'w-[280px] cursor-pointer rounded-[var(--r-panel)] border bg-card px-3.5 py-3 shadow-[var(--shadow-card)] transition-[transform,box-shadow,border-color,opacity] duration-150',
        selected || highlighted
          ? 'border-primary ring-2 ring-primary/25 shadow-[var(--shadow-hover)]'
          : 'border-border-control hover:border-primary-border',
        dimmed && 'opacity-35',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      <Handle type="target" position={Position.Top} id="top" />

      <div className="flex items-start justify-between gap-2.5">
        <div className="flex min-w-0 items-center gap-2.5">
          <div className="relative shrink-0">
            {showAvatar ? (
              <img
                src={moss.avatar_url!}
                alt={moss.name}
                onError={() => setImgBroken(true)}
                className="size-9 rounded-[9px] border border-border object-cover"
              />
            ) : (
              <CcMossIcon className="block size-9 shrink-0" />
            )}
            <span
              aria-label={moss.running ? '在线' : '离线'}
              className={[
                'absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full border-[1.5px] border-card',
                moss.running ? 'bg-moss' : 'bg-subtle',
              ].join(' ')}
            />
          </div>

          <div className="min-w-0">
            <div className="flex items-center gap-1.5">
              <span className="truncate font-brand text-[14px] font-bold tracking-[-0.02em] text-foreground">
                {moss.name || 'Moss'}
              </span>
              <AgentIcon agent={moss.backend} size="xs" showTooltip={false} />
            </div>
            <div className="mt-0.5 flex flex-wrap items-center gap-1">
              <StatusPill tone={hostMode ? 'moss' : 'neutral'} size="xs" dot pulse={moss.running}>
                <span>{moss.mode === 'host' ? '主人模式' : '管家模式'}</span>
              </StatusPill>
            </div>
          </div>
        </div>
      </div>

      <div className="mt-2.5 flex items-center justify-between gap-2 border-t border-border pt-2 text-xs text-muted-foreground">
        <span className="font-mono tabular-nums">
          已入编 <strong className="font-semibold text-foreground">{stats.managed}</strong>
          {stats.unmanaged > 0 && (
            <span className="ml-1.5 text-amber-ink">· 游离 {stats.unmanaged}</span>
          )}
        </span>
        <span className="font-mono tabular-nums">
          活跃 <strong className="font-semibold text-foreground">{stats.active ?? stats.running}</strong>
        </span>
      </div>

      <Handle type="source" position={Position.Bottom} id="bottom" />
      <Handle type="source" position={Position.Right} id="slack-right" />
    </div>
  )
})

type SessionVisualState = 'orphan' | 'interrupted' | 'attention' | 'busy' | 'idle'

function resolveSessionVisualState(flags: {
  isOrphan: boolean
  isInterrupted: boolean
  isClosed: boolean
  isAttention: boolean
  isBusy: boolean
}): SessionVisualState {
  if (flags.isOrphan) return 'orphan'
  if (flags.isInterrupted || flags.isClosed) return 'interrupted'
  if (flags.isAttention) return 'attention'
  if (flags.isBusy) return 'busy'
  return 'idle'
}

const RAIL_COLOR_BY_STATE: Record<SessionVisualState, string> = {
  busy: 'var(--primary)',
  attention: 'var(--amber)',
  interrupted: 'var(--crimson)',
  orphan: 'var(--amber)',
  idle: 'var(--moss)',
}

function resolveSessionAgentTileClass(
  isBusy: boolean,
  isAttention: boolean,
  isInterrupted: boolean,
  isLeader: boolean,
): string {
  if (isBusy) return 'border-primary-border bg-primary-soft/80'
  if (isAttention) return 'border-amber-border bg-amber-soft/90'
  if (isInterrupted) return 'border-crimson-border bg-crimson-soft/75'
  if (isLeader) return 'border-indigo-border bg-indigo-soft/80'
  return 'border-border bg-surface-stage'
}

export const SessionAgentNode = memo(function SessionAgentNode({
  data,
  selected,
}: NodeProps & { data: SessionAgentNodeData }) {
  const [mossAvatarBroken, setMossAvatarBroken] = useState(false)
  const isCompactViewport = useIsTabletOrBelow()
  const isZoomedEnoughForInlineBtn = useViewportStore((s) => s.transform[2] >= 0.95)
  const {
    session,
    parentLabel,
    directManagedByMoss,
    mossManager,
    enrolling,
    onQuickEnroll,
    readOnly = false,
    highlighted,
    dimmed,
  } = data
  const showInlineEnrollButton = !readOnly && isZoomedEnoughForInlineBtn && !isCompactViewport
  const showMossAvatar = Boolean(
    directManagedByMoss && mossManager?.hasAvatar && mossManager.avatarUrl && !mossAvatarBroken,
  )
  const statusInfo = sessionStatusMeta(session)
  const roleVisual = getRoleVisual(session.org_role)
  const isLeader = roleVisual?.key === 'leader'
  const isOrphan = !session.enrolled
  const isInterrupted = session.status === 'interrupted'
  const isClosed = session.status === 'closed'
  const isAttention = session.status === 'running' && Boolean(session.attention)
  const isBusy = session.status === 'running' && session.busy && !isAttention

  const visualState = resolveSessionVisualState({
    isOrphan,
    isInterrupted,
    isClosed,
    isAttention,
    isBusy,
  })
  const railColor = RAIL_COLOR_BY_STATE[visualState]
  const isSelectedOrHit = Boolean(selected || highlighted)

  const cardSurfaceStyle: CSSProperties = (() => {
    const selectedShadow = `0 0 0 3.5px color-mix(in oklab, ${railColor} 24%, transparent), 0 10px 24px -8px color-mix(in oklab, ${railColor} 34%, rgb(17 19 24 / 0.16))`
    if (isSelectedOrHit) {
      return {
        backgroundColor: `color-mix(in oklab, ${railColor} 6.5%, var(--card))`,
        borderColor: railColor,
        boxShadow: selectedShadow,
      }
    }
    switch (visualState) {
      case 'busy':
        return {
          backgroundColor: 'color-mix(in oklab, var(--primary) 5.5%, var(--card))',
          borderColor: 'color-mix(in oklab, var(--primary) 42%, var(--border))',
          boxShadow:
            '0 3px 12px -4px color-mix(in oklab, var(--primary) 24%, transparent), 0 0 0 1px color-mix(in oklab, var(--primary) 8%, transparent)',
        }
      case 'attention':
        return {
          backgroundColor: 'color-mix(in oklab, var(--amber) 7%, var(--card))',
          borderColor: 'color-mix(in oklab, var(--amber) 55%, var(--border))',
          boxShadow: '0 3px 12px -4px color-mix(in oklab, var(--amber) 28%, transparent)',
        }
      case 'interrupted':
        return {
          backgroundColor: 'color-mix(in oklab, var(--crimson) 4.5%, var(--surface-stage))',
          borderColor: 'var(--crimson-border)',
        }
      case 'orphan':
        return {
          backgroundColor: 'color-mix(in oklab, var(--amber) 5.5%, var(--card))',
          borderColor: 'var(--amber-border)',
        }
      default:
        return {
          backgroundColor: 'var(--card)',
          borderColor: 'var(--border-control)',
        }
    }
  })()

  const activeTaskPills = (() => {
    const t = session.active_tasks
    if (!t) return []
    const list: Array<{
      key: string
      tooltip: string
      count: number
      className: string
      icon: 'bg' | 'cron' | 'sub'
    }> = []
    if (t.background > 0) {
      list.push({
        key: 'bg',
        tooltip: `${t.background} 个后台任务运行中`,
        count: t.background,
        className: 'border-primary-border bg-primary-soft text-primary-ink',
        icon: 'bg',
      })
    }
    if (t.cron > 0) {
      list.push({
        key: 'cron',
        tooltip: `${t.cron} 个定时任务运行中`,
        count: t.cron,
        className: 'border-moss-border bg-moss-soft text-moss-ink',
        icon: 'cron',
      })
    }
    if (t.subagent > 0) {
      list.push({
        key: 'sub',
        tooltip: `${t.subagent} 个子任务运行中`,
        count: t.subagent,
        className: 'border-indigo-border bg-indigo-soft text-indigo-ink',
        icon: 'sub',
      })
    }
    return list
  })()
  const contextUsage = session.context_usage ?? null
  const contextPct = contextUsage ? Math.max(0, Math.min(100, Math.round(contextUsage.pct))) : null
  const contextVisual = contextPct !== null ? resolveContextUsageVisual(contextPct) : null
  const hasTasks = activeTaskPills.length > 0
  const hasDirectMedallion = Boolean(directManagedByMoss && mossManager)

  return (
    <div
      data-slot="topology-session-node"
      data-enrolled={session.enrolled ? 'true' : 'false'}
      data-direct-managed={directManagedByMoss ? 'true' : 'false'}
      data-visual-state={visualState}
      style={cardSurfaceStyle}
      className={[
        'group relative flex min-h-[144px] w-[288px] cursor-pointer flex-col rounded-[var(--r-card)] pl-4 pr-3 py-2.5 shadow-[var(--shadow-card)] transition-[transform,box-shadow,border-color,background-color,opacity] duration-150',
        isSelectedOrHit ? 'border-[1.5px] -translate-y-[1px]' : 'border hover:shadow-[var(--shadow-hover)]',
        isOrphan || isInterrupted ? 'border-dashed' : 'border-solid',
        (isInterrupted || isClosed) && !isSelectedOrHit && 'opacity-82 saturate-[0.82]',
        dimmed && 'opacity-30',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      {/* Top-right direct-report medallion showing moss-kube Slack avatar */}
      {hasDirectMedallion && mossManager && (
        <MossTooltip content={`${mossManager.name} 直管会话`} side="top" align="end">
          <span
            data-slot="topology-direct-moss-badge"
            aria-label={`${mossManager.name} 直管会话`}
            className="pointer-events-auto absolute -top-2.5 -right-2.5 z-20 inline-flex size-6 items-center justify-center overflow-hidden rounded-full border border-moss-border bg-card shadow-sm ring-2 ring-card"
          >
            {showMossAvatar ? (
              <img
                src={mossManager.avatarUrl!}
                alt={mossManager.name}
                onError={() => setMossAvatarBroken(true)}
                className="size-full rounded-full object-cover"
              />
            ) : (
              <CcMossIcon className="block size-5 shrink-0" />
            )}
          </span>
        </MossTooltip>
      )}

      {/* Left semantic status rail with GPU micro-motion for busy / attention */}
      <span
        aria-hidden="true"
        style={{ backgroundColor: railColor }}
        className={[
          'pointer-events-none absolute inset-y-0 left-0 overflow-hidden rounded-l-[calc(var(--r-card)-1.5px)]',
          isSelectedOrHit ? 'w-[5px]' : 'w-[4px]',
          isAttention && 'moss-attention-pulse',
        ]
          .filter(Boolean)
          .join(' ')}
      >
        {isBusy && <span className="moss-busy-rail-glow" />}
      </span>

      <Handle type="target" position={Position.Top} id="top" />
      <Handle type="target" position={Position.Left} id="peer-left" />
      <Handle type="source" position={Position.Right} id="peer-right" />

      {/* Row 1: Agent Icon (with role emblem) + Full-Width Session Title */}
      <div className={cn('flex items-center gap-2', hasDirectMedallion && 'pr-3.5')}>
        <div className="relative shrink-0">
          <span
            className={cn(
              'inline-flex size-7 items-center justify-center rounded-[7px] border',
              resolveSessionAgentTileClass(isBusy, isAttention, isInterrupted, isLeader),
            )}
          >
            <AgentIcon agent={session.agent} size="xs" showTooltip={false} />
          </span>
          {roleVisual && roleVisual.emblemBg && (
            <span
              aria-hidden="true"
              style={{ backgroundColor: roleVisual.emblemBg, color: roleVisual.emblemFg }}
              className="absolute -top-1.5 -right-1.5 inline-flex size-4 items-center justify-center rounded-full border border-card shadow-xs"
            >
              {roleVisual.renderIcon('size-2.5')}
            </span>
          )}
        </div>

        <MossTooltip content={session.name} side="top" align="start">
          <div className="min-w-0 flex-1 truncate text-[13px] font-semibold leading-snug tracking-[-0.01em] text-foreground">
            {session.name}
          </div>
        </MossTooltip>
      </div>

      {/* Row 2: Role Chip + Team Group (left) & Compact Live Status Badge (right) */}
      <div className="mt-1.5 flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          {roleVisual && (
            <span
              className={cn(
                'inline-flex shrink-0 items-center gap-0.5 rounded-[var(--r-chip)] border px-1.5 py-0.5 text-xs font-semibold leading-none',
                roleVisual.chipClass,
              )}
            >
              {roleVisual.renderIcon('size-3 shrink-0')}
              <span>{roleVisual.label}</span>
            </span>
          )}
          {session.team_group ? (
            <MossTooltip content={`编队：${session.team_group}`} side="top" align="start">
              <span className="min-w-0 truncate font-mono text-xs text-muted-foreground/85">
                {session.team_group}
              </span>
            </MossTooltip>
          ) : (
            isOrphan &&
            !roleVisual && (
              <span className="truncate font-mono text-xs text-amber-ink/85">游离会话</span>
            )
          )}
        </div>

        <div className="shrink-0">
          {isBusy ? (
            <span className="inline-flex items-center gap-1.5 rounded-full border border-primary-border bg-primary px-2 py-0.5 text-xs font-semibold leading-tight text-primary-foreground shadow-xs">
              <span className="moss-eq" aria-hidden="true">
                <span />
                <span />
                <span />
              </span>
              <span>忙碌</span>
            </span>
          ) : isAttention ? (
            <span className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber px-2 py-0.5 text-xs font-semibold leading-tight text-primary-foreground shadow-xs">
              <RiAlertLine className="size-3 moss-task-live-icon" aria-hidden="true" />
              <span>待确认</span>
            </span>
          ) : isInterrupted || isClosed ? (
            <span className="inline-flex items-center gap-1 rounded-full border border-crimson-border bg-crimson-soft px-2 py-0.5 text-xs font-semibold leading-tight text-crimson-ink">
              <RiWifiOffLine className="size-3" aria-hidden="true" />
              <span>{statusInfo.label}</span>
            </span>
          ) : (
            <StatusPill tone="moss" size="xs" dot>
              待命
            </StatusPill>
          )}
        </div>
      </div>

      {/* Row 3: Compact Icon-First Telemetry Strip (Enrollment + Context + Active Tasks) */}
      <div className="mt-2 flex flex-nowrap items-center gap-1.5 overflow-hidden">
        {isOrphan ? (
          showInlineEnrollButton ? (
            <button
              type="button"
              disabled={enrolling}
              aria-label={`收编 ${session.name}`}
              onClick={(e) => {
                e.stopPropagation()
                onQuickEnroll(session.slot_id)
              }}
              className="nodrag nopan inline-flex min-h-[34px] min-w-[76px] shrink-0 cursor-pointer items-center justify-center gap-1 whitespace-nowrap rounded-full border border-amber-border bg-card px-2.5 text-xs font-semibold text-amber-ink transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
            >
              <RiUserAddLine className="size-3 shrink-0" aria-hidden="true" />
              <span>{enrolling ? '收编中…' : '收编入队'}</span>
            </button>
          ) : readOnly ? (
            <span
              data-slot="topology-readonly-session-badge"
              className="inline-flex h-6 shrink-0 items-center gap-1 whitespace-nowrap rounded-full border border-border bg-surface-stage px-2 text-xs font-medium text-muted-foreground"
            >
              <span>独立会话</span>
            </span>
          ) : (
            <span
              data-slot="topology-orphan-badge"
              className="inline-flex h-6 shrink-0 items-center gap-1 whitespace-nowrap rounded-full border border-amber-border bg-card px-2 text-xs font-semibold text-amber-ink"
            >
              <RiUserAddLine className="size-3 shrink-0" aria-hidden="true" />
              <span>{enrolling ? '收编中…' : '待收编'}</span>
            </span>
          )
        ) : session.prompt_synced ? (
          <MossTooltip content="已加入团队 · 协作分工已同步" side="top" align="start">
            <span
              aria-label="已加入团队，协作分工已同步"
              className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-[var(--r-chip)] border border-moss-border/70 bg-moss-soft/75 text-moss-ink"
            >
              <RiCheckDoubleLine className="size-3 shrink-0" aria-hidden="true" />
            </span>
          </MossTooltip>
        ) : (
          <MossTooltip
            content="团队关系已生效；该会话尚未同步最新分工，点开详情可「立即同步」"
            side="top"
            align="start"
          >
            <span className="inline-flex h-6 shrink-0 items-center gap-0.5 whitespace-nowrap rounded-[var(--r-chip)] border border-amber-border bg-amber-soft px-1.5 text-xs font-semibold text-amber-ink">
              <RiTimeLine className="size-3 shrink-0" aria-hidden="true" />
              <span>待同步</span>
            </span>
          </MossTooltip>
        )}

        {contextUsage && contextVisual && contextPct !== null && (
          <MossTooltip
            content={`上下文窗口：${formatTokenCount(contextUsage.used_tokens)} / ${formatTokenCount(contextUsage.window_tokens)} (${contextPct}%)`}
            side="top"
          >
            <span
              data-slot="topology-session-context-pill"
              data-context-level={contextVisual.level}
              className={cn(
                'inline-flex h-6 shrink-0 items-center gap-1 whitespace-nowrap rounded-[var(--r-chip)] border px-1.5 font-mono text-xs font-semibold tabular-nums',
                contextVisual.pillClass,
              )}
            >
              <span
                aria-hidden="true"
                className={cn('size-1.5 shrink-0 rounded-full', contextVisual.barClass)}
              />
              <span>ctx {contextPct}%</span>
            </span>
          </MossTooltip>
        )}

        {hasTasks && (
          <div
            data-slot="topology-session-active-tasks"
            className="inline-flex min-w-0 flex-nowrap items-center gap-1 overflow-hidden"
          >
            {activeTaskPills.map((pill) => (
              <MossTooltip key={pill.key} content={pill.tooltip} side="top">
                <span
                  aria-label={pill.tooltip}
                  className={cn(
                    'inline-flex h-6 shrink-0 items-center gap-1 whitespace-nowrap rounded-[var(--r-chip)] border px-1.5 font-mono text-xs font-semibold tabular-nums',
                    pill.className,
                  )}
                >
                  {pill.icon === 'bg' ? (
                    <RiFlashlightFill className="size-3 shrink-0 moss-task-live-icon" aria-hidden="true" />
                  ) : pill.icon === 'cron' ? (
                    <RiTimerFlashLine className="size-3 shrink-0 moss-task-live-icon" aria-hidden="true" />
                  ) : (
                    <RiGitBranchLine className="size-3 shrink-0" aria-hidden="true" />
                  )}
                  <span>{pill.count}</span>
                </span>
              </MossTooltip>
            ))}
          </div>
        )}
      </div>

      {/* Attention Callout Banner (when waiting for owner approval / answer) */}
      {isAttention && session.attention && (
        <MossTooltip content={session.attention} side="top" align="start">
          <div className="mt-1.5 flex items-center gap-1.5 rounded-[var(--r-micro)] border border-amber-border bg-amber-soft px-2 py-0.5 text-xs font-semibold text-amber-ink">
            <RiAlertLine className="size-3 shrink-0" aria-hidden="true" />
            <span className="truncate">{session.attention}</span>
          </div>
        </MossTooltip>
      )}

      {/* Row 4: Compact Relation Footer — Generous Parent Label + Icon/Count Micro-Badges */}
      <div className="mt-auto flex items-center justify-between gap-2 border-t border-border/75 pt-2 text-xs text-muted-foreground">
        <MossTooltip content={`汇报上级：${parentLabel}`} side="bottom" align="start">
          <span className="inline-flex min-w-0 flex-1 items-center gap-1 truncate">
            <RiArrowUpLine className="size-3 shrink-0 text-subtle" aria-hidden="true" />
            <span className="truncate font-medium">{parentLabel}</span>
          </span>
        </MossTooltip>

        <div className="inline-flex shrink-0 items-center gap-1 font-mono tabular-nums">
          <MossTooltip content={`${session.peer_count} 个平级协作者`} side="bottom" align="end">
            <span
              aria-label={`${session.peer_count} 个平级协作者`}
              className={cn(
                'inline-flex h-5 items-center gap-1 rounded-[var(--r-chip)] border px-1.5 text-xs font-semibold leading-none',
                session.peer_count > 0
                  ? 'border-indigo-border/80 bg-indigo-soft/80 text-indigo-ink'
                  : 'border-border/75 bg-surface-stage/75 text-subtle',
              )}
            >
              <RiGroupLine className="size-3 shrink-0" aria-hidden="true" />
              <span>{session.peer_count}</span>
            </span>
          </MossTooltip>
          <MossTooltip content={`${session.subordinate_count} 个下级会话`} side="bottom" align="end">
            <span
              aria-label={`${session.subordinate_count} 个下级会话`}
              className={cn(
                'inline-flex h-5 items-center gap-1 rounded-[var(--r-chip)] border px-1.5 text-xs font-semibold leading-none',
                session.subordinate_count > 0
                  ? 'border-moss-border/80 bg-moss-soft/80 text-moss-ink'
                  : 'border-border/75 bg-surface-stage/75 text-subtle',
              )}
            >
              <RiNodeTree className="size-3 shrink-0" aria-hidden="true" />
              <span>{session.subordinate_count}</span>
            </span>
          </MossTooltip>
        </div>
      </div>

      <Handle type="source" position={Position.Bottom} id="bottom" />
    </div>
  )
})

export const SlackChannelNode = memo(function SlackChannelNode({
  data,
  selected,
}: NodeProps & { data: SlackChannelNodeData }) {
  const { channel, colleagueCount, highlighted, dimmed } = data

  return (
    <div
      data-slot="topology-slack-channel-node"
      className={[
        'w-[236px] cursor-pointer rounded-[var(--r-card)] border bg-card px-3 py-2.5 shadow-[var(--shadow-card)] transition-[transform,box-shadow,border-color,opacity] duration-150',
        selected || highlighted
          ? 'border-indigo ring-2 ring-indigo/25 shadow-[var(--shadow-hover)]'
          : 'border-indigo-border/75 hover:border-indigo',
        dimmed && 'opacity-35',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      <Handle type="target" position={Position.Top} id="top" />
      <Handle type="target" position={Position.Left} id="left" />

      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="inline-flex size-5.5 shrink-0 items-center justify-center rounded-[6px] border border-indigo-border bg-indigo-soft text-indigo-ink">
            <RiHashtag className="size-3.5" aria-hidden="true" />
          </span>
          <span className="truncate text-[13px] font-semibold text-foreground">
            {channel.name.replace(/^#/, '')}
          </span>
        </div>

        {channel.worker_active ? (
          <StatusPill tone="moss" size="xs" dot pulse>
            <RiFireFill className="size-2.5" aria-hidden="true" />
            <span>在线</span>
          </StatusPill>
        ) : (
          <StatusPill tone="neutral" size="xs">
            <RiMoonClearLine className="size-2.5" aria-hidden="true" />
            <span>待命</span>
          </StatusPill>
        )}
      </div>

      <div className="mt-2 flex items-center justify-between gap-1.5 border-t border-border/80 pt-2">
        <StatusPill tone="indigo" size="xs">
          <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
          <span>守口如瓶</span>
        </StatusPill>
        <span className="font-mono text-xs text-muted-foreground tabular-nums">
          {colleagueCount} 位成员
        </span>
      </div>

      <Handle type="source" position={Position.Bottom} id="bottom" />
    </div>
  )
})

export const SlackColleagueNode = memo(function SlackColleagueNode({
  data,
  selected,
}: NodeProps & { data: SlackColleagueNodeData }) {
  const [imgBroken, setImgBroken] = useState(false)
  const { colleague, highlighted, dimmed } = data
  const showAvatar = Boolean(colleague.has_avatar && colleague.avatar_url && !imgBroken)
  const isAgent = colleague.member_kind === 'agent'

  return (
    <div
      data-slot="topology-slack-colleague-node"
      className={[
        'w-[216px] cursor-pointer rounded-[var(--r-card)] border bg-card px-3 py-2 shadow-[var(--shadow-card)] transition-[transform,box-shadow,border-color,opacity] duration-150',
        selected || highlighted
          ? 'border-indigo ring-2 ring-indigo/25 shadow-[var(--shadow-hover)]'
          : 'border-border hover:border-indigo-border',
        dimmed && 'opacity-35',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      <Handle type="target" position={Position.Top} id="top" />

      <div className="flex items-center gap-2.5">
        {showAvatar ? (
          <img
            src={colleague.avatar_url!}
            alt={colleague.name}
            onError={() => setImgBroken(true)}
            className="size-8 shrink-0 rounded-full border border-border object-cover"
          />
        ) : (
          <span
            className={[
              'inline-flex size-8 shrink-0 items-center justify-center rounded-full border font-mono text-xs font-bold',
              isAgent
                ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                : 'border-moss-border bg-moss-soft text-moss-ink',
            ].join(' ')}
          >
            {colleague.initials}
          </span>
        )}

        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="truncate text-[12.5px] font-semibold text-foreground">
              {colleague.name}
            </span>
            <span
              className={[
                'inline-flex shrink-0 items-center gap-0.5 rounded-[var(--r-chip)] border px-1.5 py-0.2 text-xs font-semibold',
                isAgent
                  ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                  : 'border-moss-border bg-moss-soft text-moss-ink',
              ].join(' ')}
            >
              {isAgent ? (
                <RiRobot2Line className="size-3" aria-hidden="true" />
              ) : (
                <RiUserLine className="size-3" aria-hidden="true" />
              )}
              <span>{isAgent ? 'Agent' : '真人'}</span>
            </span>
          </div>

          {colleague.dm_locked && (
            <div className="mt-1 inline-flex items-center gap-1 text-xs text-muted-foreground">
              <RiLock2Line className="size-3 text-amber" aria-hidden="true" />
              <span>仅群组协作</span>
            </div>
          )}
        </div>
      </div>
    </div>
  )
})

export const DirectFleetNode = memo(function DirectFleetNode({
  data,
  selected,
}: NodeProps & { data: DirectFleetNodeData }) {
  const {
    squadTitle,
    squadTheme,
    count,
    leaderCount,
    busyCount,
    runningCount,
    attentionCount,
    interruptedCount,
    dimmed,
  } = data

  const accent = squadTheme?.accent ?? 'var(--moss)'
  const trayStyle: CSSProperties = {
    backgroundColor:
      squadTheme?.surface ?? `color-mix(in oklab, ${accent} 5.5%, var(--surface-stage))`,
    borderColor: selected
      ? accent
      : (squadTheme?.border ?? `color-mix(in oklab, ${accent} 34%, var(--border))`),
    boxShadow: selected
      ? `0 0 0 3px color-mix(in oklab, ${accent} 22%, transparent), 0 10px 28px -10px color-mix(in oklab, ${accent} 34%, rgb(17 19 24 / 0.18)), inset 0 1px 0 var(--glass-highlight)`
      : `0 6px 24px -10px color-mix(in oklab, ${accent} 22%, rgb(17 19 24 / 0.14)), inset 0 1px 0 var(--glass-highlight)`,
  }
  const headerStyle: CSSProperties = {
    backgroundColor: `color-mix(in oklab, ${accent} 11%, var(--card))`,
    borderBottomColor: `color-mix(in oklab, ${accent} 24%, var(--border))`,
  }
  const badgeStyle: CSSProperties = {
    backgroundColor: accent,
    color: squadTheme?.badgeFg ?? 'var(--card)',
  }
  const countPillStyle: CSSProperties = {
    borderColor: `color-mix(in oklab, ${accent} 32%, var(--border))`,
    color: squadTheme?.ink ?? 'var(--foreground)',
  }

  return (
    <div
      data-slot="topology-direct-fleet-node"
      data-squad-theme={squadTheme?.id ?? 'moss'}
      style={trayStyle}
      className={[
        'relative h-full w-full cursor-grab overflow-hidden rounded-[var(--r-panel)] border-[1.5px] transition-opacity duration-150 active:cursor-grabbing',
        dimmed && 'opacity-30',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      {/* Top 3px Squad Identity Accent Bar */}
      <span
        aria-hidden="true"
        style={{ backgroundColor: accent }}
        className="pointer-events-none absolute inset-x-0 top-0 h-[3px]"
      />

      <Handle
        id="top"
        type="target"
        position={Position.Top}
        style={{ backgroundColor: accent }}
        className="!size-2 !border-card"
      />

      <div
        style={headerStyle}
        className="moss-fleet-drag-handle flex h-[52px] cursor-grab items-center justify-between gap-2 border-b px-3.5 pt-[2px] active:cursor-grabbing"
      >
        <div className="flex min-w-[112px] flex-1 items-center gap-2">
          <RiDraggable className="size-3.5 shrink-0 text-muted-foreground/65" aria-hidden="true" />
          <span
            style={badgeStyle}
            className="inline-flex size-6.5 shrink-0 items-center justify-center rounded-[7px] shadow-xs"
          >
            <RiFolder3Fill className="size-3.5" aria-hidden="true" />
          </span>
          <div className="flex min-w-0 items-center gap-1.5 text-[13px] font-bold tracking-[-0.01em] text-foreground">
            <span className="truncate">{squadTitle}</span>
            <span
              style={countPillStyle}
              className="inline-flex shrink-0 items-center rounded-full border bg-card px-1.5 py-0.2 font-mono text-xs font-bold tabular-nums shadow-2xs"
            >
              {count}
            </span>
          </div>
        </div>
        <div className="flex shrink-0 flex-wrap items-center justify-end gap-1 text-xs font-medium tabular-nums text-muted-foreground">
          {leaderCount > 0 && (
            <span className="inline-flex items-center gap-0.5 whitespace-nowrap rounded-full border border-indigo-border/75 bg-card/90 px-1.5 py-0.5 text-indigo-ink shadow-2xs">
              <RiVipCrownFill className="size-2.5 shrink-0" aria-hidden="true" />
              <span>Leader {leaderCount}</span>
            </span>
          )}
          {attentionCount > 0 && (
            <span className="inline-flex items-center gap-0.5 whitespace-nowrap rounded-full border border-amber-border bg-amber-soft px-1.5 py-0.5 font-semibold text-amber-ink">
              <RiAlertLine className="size-2.5 shrink-0" aria-hidden="true" />
              <span>待确认 {attentionCount}</span>
            </span>
          )}
          {busyCount > 0 && (
            <span className="inline-flex items-center gap-1 whitespace-nowrap rounded-full border border-primary-border bg-primary-soft px-1.5 py-0.5 font-semibold text-primary-ink">
              <span className="moss-eq" aria-hidden="true">
                <span />
                <span />
                <span />
              </span>
              <span>忙碌 {busyCount}</span>
            </span>
          )}
          {interruptedCount > 0 && (
            <span className="inline-flex items-center gap-0.5 whitespace-nowrap rounded-full border border-crimson-border bg-crimson-soft px-1.5 py-0.5 font-semibold text-crimson-ink">
              <RiWifiOffLine className="size-2.5 shrink-0" aria-hidden="true" />
              <span>断开 {interruptedCount}</span>
            </span>
          )}
          <span className="inline-flex items-center gap-1 whitespace-nowrap rounded-full border border-border-control bg-card/90 px-1.5 py-0.5 text-foreground shadow-2xs">
            <span className="size-1.5 rounded-full bg-moss" />
            <span>运行 {runningCount}</span>
          </span>
        </div>
      </div>
    </div>
  )
})

export const SubTeamGroupNode = memo(function SubTeamGroupNode({
  data,
}: NodeProps & { data: SubTeamGroupNodeData }) {
  const {
    leaderName,
    squadTheme,
    count,
    busyCount,
    attentionCount,
    interruptedCount,
    dimmed,
  } = data

  const accent = squadTheme?.accent ?? 'var(--moss)'
  const containerStyle: CSSProperties = {
    backgroundColor: `color-mix(in oklab, ${accent} 4%, var(--card))`,
    borderColor: `color-mix(in oklab, ${accent} 32%, var(--border))`,
  }
  const headerStyle: CSSProperties = {
    backgroundColor: `color-mix(in oklab, ${accent} 8.5%, var(--card))`,
    borderBottomColor: `color-mix(in oklab, ${accent} 22%, var(--border))`,
  }
  const countPillStyle: CSSProperties = {
    borderColor: `color-mix(in oklab, ${accent} 30%, var(--border))`,
    color: squadTheme?.ink ?? 'var(--foreground)',
  }

  return (
    <div
      data-slot="topology-sub-team-group-node"
      data-squad-theme={squadTheme?.id ?? 'moss'}
      style={containerStyle}
      className={[
        'relative h-full w-full cursor-grab overflow-hidden rounded-xl border border-dashed transition-opacity duration-150 active:cursor-grabbing',
        dimmed && 'opacity-30',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      <Handle
        id="top"
        type="target"
        position={Position.Top}
        style={{ backgroundColor: accent }}
        className="!size-2 !border-card"
      />

      <div
        style={headerStyle}
        className="flex h-[30px] items-center justify-between gap-2 border-b border-dashed px-3"
      >
        <div className="flex min-w-0 items-center gap-1.5">
          <RiArrowDownLine
            className="size-3 shrink-0"
            style={{ color: accent }}
            aria-hidden="true"
          />
          <span className="truncate text-xs font-semibold tracking-[-0.01em] text-foreground/85">
            {leaderName} 直属执行组
          </span>
          <span
            style={countPillStyle}
            className="inline-flex shrink-0 items-center rounded-full border bg-card px-1.5 py-0.2 font-mono text-xs font-bold tabular-nums"
          >
            {count}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1 text-xs font-semibold tabular-nums">
          {attentionCount > 0 && (
            <span className="inline-flex items-center gap-0.5 whitespace-nowrap rounded-full border border-amber-border bg-amber-soft px-1.5 py-0.2 text-amber-ink">
              <RiAlertLine className="size-2.5 shrink-0" aria-hidden="true" />
              <span>待确认 {attentionCount}</span>
            </span>
          )}
          {busyCount > 0 && (
            <span className="inline-flex items-center gap-1 whitespace-nowrap rounded-full border border-primary-border bg-primary-soft px-1.5 py-0.2 text-primary-ink">
              <span className="moss-eq" aria-hidden="true">
                <span />
                <span />
                <span />
              </span>
              <span>忙碌 {busyCount}</span>
            </span>
          )}
          {interruptedCount > 0 && (
            <span className="inline-flex items-center gap-0.5 whitespace-nowrap rounded-full border border-crimson-border bg-crimson-soft px-1.5 py-0.2 text-crimson-ink">
              <RiWifiOffLine className="size-2.5 shrink-0" aria-hidden="true" />
              <span>断开 {interruptedCount}</span>
            </span>
          )}
        </div>
      </div>
    </div>
  )
})

export const OrphanPoolNode = memo(function OrphanPoolNode({
  data,
  selected,
}: NodeProps & { data: OrphanPoolNodeData }) {
  const { count, totalUnmanaged, dimmed } = data
  return (
    <div
      data-slot="topology-orphan-pool-node"
      className={[
        'h-full w-full cursor-pointer rounded-[var(--r-panel)] border-[1.5px] border-dashed bg-amber-soft/20 transition-[border-color,box-shadow,opacity] duration-150',
        selected
          ? 'border-amber ring-2 ring-amber/20 shadow-[var(--shadow-hover)]'
          : 'border-amber-border hover:border-amber',
        dimmed && 'opacity-35',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      <div className="flex h-[54px] cursor-grab items-center justify-between gap-3 rounded-t-[var(--r-panel)] border-b border-dashed border-amber-border/80 bg-amber-soft/45 px-4 active:cursor-grabbing">
        <div className="flex min-w-0 items-center gap-2">
          <RiDraggable className="size-3.5 shrink-0 text-amber-ink/55" aria-hidden="true" />
          <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-md border border-amber-border bg-card text-amber-ink">
            <RiUserAddLine className="size-3.5" aria-hidden="true" />
          </span>
          <div className="min-w-0">
            <div className="flex items-center gap-2 text-[12.5px] font-semibold text-amber-ink">
              <span>游离待收编编队</span>
              <span className="inline-flex items-center rounded-full border border-amber-border bg-card px-2 py-0.2 font-mono text-xs font-semibold tabular-nums text-amber-ink">
                {count < totalUnmanaged ? `${count} / ${totalUnmanaged}` : `${count}`}
              </span>
            </div>
            <div className="truncate text-xs text-muted-foreground">
              点此勾选批量收编
            </div>
          </div>
        </div>
        <span className="inline-flex shrink-0 items-center gap-0.5 rounded-full border border-amber-border bg-card px-2.5 py-1 text-xs font-semibold text-amber-ink shadow-xs">
          <span>选择收编</span>
          <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
        </span>
      </div>
    </div>
  )
})

export const SlackGroupNode = memo(function SlackGroupNode({
  data,
}: NodeProps & { data: SlackGroupNodeData }) {
  const { variant, title, subtitle, count, activeCount, dimmed } = data

  const theme =
    variant === 'channels'
      ? {
          accent: 'var(--indigo)',
          surface: 'color-mix(in oklab, var(--indigo) 5.5%, var(--surface-stage))',
          border: 'color-mix(in oklab, var(--indigo) 34%, var(--border))',
          headerBg: 'color-mix(in oklab, var(--indigo) 10%, var(--card))',
          headerBorder: 'color-mix(in oklab, var(--indigo) 22%, var(--border))',
          badgeClass: 'border-indigo-border bg-indigo-soft text-indigo-ink',
          pillClass: 'border-indigo-border bg-card text-indigo-ink',
          icon: <RiHashtag className="size-3.5" aria-hidden="true" />,
        }
      : variant === 'humans'
        ? {
            accent: 'var(--moss)',
            surface: 'color-mix(in oklab, var(--moss) 5%, var(--surface-stage))',
            border: 'color-mix(in oklab, var(--moss) 34%, var(--border))',
            headerBg: 'color-mix(in oklab, var(--moss) 9.5%, var(--card))',
            headerBorder: 'color-mix(in oklab, var(--moss) 22%, var(--border))',
            badgeClass: 'border-moss-border bg-moss-soft text-moss-ink',
            pillClass: 'border-moss-border bg-card text-moss-ink',
            icon: <RiGroupLine className="size-3.5" aria-hidden="true" />,
          }
        : {
            accent: 'var(--squad-violet-accent)',
            surface: 'var(--squad-violet-surface)',
            border: 'var(--squad-violet-border)',
            headerBg: 'color-mix(in oklab, var(--squad-violet-accent) 10%, var(--card))',
            headerBorder: 'color-mix(in oklab, var(--squad-violet-accent) 22%, var(--border))',
            badgeClass: 'border-indigo-border bg-indigo-soft text-indigo-ink',
            pillClass: 'border-border-control bg-card text-foreground',
            icon: <RiRobot2Line className="size-3.5" aria-hidden="true" />,
          }

  return (
    <div
      data-slot="topology-slack-group-node"
      data-slack-group={variant}
      style={{
        backgroundColor: theme.surface,
        borderColor: theme.border,
      }}
      className={[
        'relative h-full w-full overflow-hidden rounded-[var(--r-panel)] border-[1.5px] border-dashed transition-opacity duration-150',
        dimmed && 'opacity-30',
      ]
        .filter(Boolean)
        .join(' ')}
    >
      <Handle
        id="left"
        type="target"
        position={Position.Left}
        style={{ top: 22, backgroundColor: theme.accent }}
        className="!size-2 !border-card"
      />
      <Handle
        id="top"
        type="target"
        position={Position.Top}
        style={{ backgroundColor: theme.accent }}
        className="!size-2 !border-card"
      />

      <div
        style={{
          backgroundColor: theme.headerBg,
          borderBottomColor: theme.headerBorder,
        }}
        className="flex h-[44px] cursor-grab items-center justify-between gap-2 border-b border-dashed px-3 active:cursor-grabbing"
      >
        <div className="flex min-w-0 items-center gap-2">
          <RiDraggable className="size-3.5 shrink-0 text-muted-foreground/65" aria-hidden="true" />
          <span
            className={[
              'inline-flex size-6 shrink-0 items-center justify-center rounded-[6px] border',
              theme.badgeClass,
            ].join(' ')}
          >
            {theme.icon}
          </span>
          <div className="flex min-w-0 items-center gap-1.5">
            <span className="truncate text-[12.5px] font-bold tracking-[-0.01em] text-foreground">
              {title}
            </span>
            <span
              className={[
                'inline-flex shrink-0 items-center rounded-full border px-1.5 py-0.2 font-mono text-xs font-bold tabular-nums',
                theme.pillClass,
              ].join(' ')}
            >
              {count}
            </span>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1 text-xs text-muted-foreground">
          {variant === 'channels' && typeof activeCount === 'number' && activeCount > 0 ? (
            <StatusPill tone="moss" size="xs" dot pulse>
              活跃 {activeCount}
            </StatusPill>
          ) : (
            <span className="truncate text-xs text-muted-foreground">{subtitle}</span>
          )}
        </div>
      </div>

      <Handle
        id="bottom"
        type="source"
        position={Position.Bottom}
        style={{ backgroundColor: theme.accent }}
        className="!size-2 !border-card"
      />
    </div>
  )
})

export const TOPOLOGY_NODE_TYPES: NodeTypes = {
  owner: OwnerNode as NodeTypes['owner'],
  moss: MossKubeNode as NodeTypes['moss'],
  session: SessionAgentNode as NodeTypes['session'],
  directFleet: DirectFleetNode as NodeTypes['directFleet'],
  subTeamGroup: SubTeamGroupNode as NodeTypes['subTeamGroup'],
  orphanPool: OrphanPoolNode as NodeTypes['orphanPool'],
  slackGroup: SlackGroupNode as NodeTypes['slackGroup'],
  slackChannel: SlackChannelNode as NodeTypes['slackChannel'],
  slackColleague: SlackColleagueNode as NodeTypes['slackColleague'],
}
