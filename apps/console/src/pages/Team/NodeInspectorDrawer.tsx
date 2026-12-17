import {
  RiAlertLine,
  RiArrowRightUpLine,
  RiArrowUpLine,
  RiCheckDoubleLine,
  RiFileCopyLine,
  RiFlashlightFill,
  RiFolder3Line,
  RiGitBranchLine,
  RiLogoutBoxRLine,
  RiOrganizationChart,
  RiRefreshLine,
  RiSaveLine,
  RiTerminalLine,
  RiTimeLine,
  RiTimerFlashLine,
  RiUserAddLine,
  RiWifiOffLine,
} from '@remixicon/react'
import { useEffect, useMemo, useState } from 'react'
import { AgentIcon, agentDisplayName } from '../../components/AgentIcon'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { DetailSheet, MossTooltip, PopConfirm, StatusPill } from '../../components/larry-ui'
import { copyWithToast } from '../../lib/clipboard'
import { cn } from '../../lib/cn'
import { formatCompactDuration } from '../../lib/format'
import type {
  TeamSessionNode,
  TeamSlackChannel,
  TeamSlackColleague,
  TeamTopologyResponse,
} from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { isBoolean, usePersistedState } from '../../lib/usePersistedState'
import { NodeInspectorContextSection } from './NodeInspectorContextSection'
import {
  MossKubeInspectorSheet,
  OrphanPoolInspectorSheet,
  OwnerInspectorSheet,
  SlackChannelInspectorSheet,
  SlackColleagueInspectorSheet,
} from './NodeInspectorOtherDrawers'
import { NodeInspectorRelations } from './NodeInspectorRelations'
import { getRoleVisual } from './roleMeta'
import { sessionStatusMeta, sortSessionsByStatus } from './sessionStatus'
import {
  buildProjectGroupOptions,
  GroupPicker,
  RolePillSwitch,
  SessionPicker,
  type SessionPickerOption,
} from './TeamPickers'
import { collectDescendantSlots, getPeerLinksForSlot, sessionNodeId } from './topologyLayout'

export interface NodeInspectorDrawerProps {
  open: boolean
  nodeId: string | null
  data: TeamTopologyResponse
  mutating: boolean
  onClose: () => void
  onSelectNode: (nodeId: string) => void
  onEnroll: (slotId: string) => Promise<void>
  onEnrollSelected: (slotIds: string[]) => Promise<boolean>
  onUnenroll: (slotId: string) => Promise<void>
  onUpdateMember: (payload: {
    slot_id: string
    parent_slot_id?: string | null
    org_role?: string | null
    team_group?: string | null
  }) => Promise<void>
  onAddLink: (payload: {
    from_slot_id: string
    to_slot_id: string
    kind?: 'peer' | 'collaborates_with'
    note?: string | null
  }) => Promise<boolean>
  onRemoveLink: (fromSlotId: string, toSlotId: string) => Promise<void>
  onSyncCharter: (slotId: string) => Promise<void>
  onToggleStopMute?: (slotId: string, muted: boolean) => Promise<void>
}

const MOSS_PARENT_VALUE = 'moss'

function resolveSessionAvatarClass(
  isBusy: boolean,
  isAttention: boolean,
  isInterrupted: boolean,
  isLeader: boolean,
): string {
  if (isBusy) return 'border-primary-border bg-primary-soft/85'
  if (isAttention) return 'border-amber-border bg-amber-soft/90'
  if (isInterrupted) return 'border-crimson-border bg-crimson-soft/80'
  if (isLeader) return 'border-indigo-border bg-indigo-soft/80'
  return 'border-border-control bg-surface-stage'
}

function resolveSessionStatusDotClass(
  isBusy: boolean,
  isAttention: boolean,
  isInterrupted: boolean,
): string {
  if (isBusy) return 'dot-live bg-primary'
  if (isAttention) return 'dot-live bg-amber'
  if (isInterrupted) return 'bg-crimson'
  return 'dot-live bg-moss'
}

function resolveCharterSyncHint(session: TeamSessionNode): string {
  if (session.status !== 'running') {
    return '当前会话未运行，恢复或下次对话时将自动注入最新任命书。'
  }
  if (session.busy) {
    return '当前会话正在忙碌，待本轮结束后的下一轮对话将自动注入。'
  }
  if (session.attention) {
    return '当前会话正在等待人工确认，避免打断；确认后下轮将自动注入。'
  }
  return '当前会话空闲待命，点击右侧按钮可立即唤醒并同步最新组织任命书。'
}

export function NodeInspectorDrawer({
  open,
  nodeId,
  data,
  mutating: mutatingProp,
  onClose,
  onSelectNode,
  onEnroll,
  onEnrollSelected,
  onUnenroll,
  onUpdateMember,
  onAddLink,
  onRemoveLink,
  onSyncCharter,
  onToggleStopMute,
}: Readonly<NodeInspectorDrawerProps>) {
  const { isFrozen } = useNetworkFreeze()
  const mutating = mutatingProp || isFrozen
  const sessionBySlot = useMemo(() => {
    const map = new Map<string, TeamSessionNode>()
    for (const n of data.nodes) map.set(n.slot_id, n)
    return map
  }, [data.nodes])

  const channelById = useMemo(() => {
    const map = new Map<string, TeamSlackChannel>()
    for (const c of data.slack_channels) map.set(c.channel_id, c)
    return map
  }, [data.slack_channels])

  const colleagueByUid = useMemo(() => {
    const map = new Map<string, TeamSlackColleague>()
    for (const c of data.slack_colleagues) map.set(c.uid, c)
    return map
  }, [data.slack_colleagues])

  const selectedSession = useMemo(() => {
    if (!nodeId?.startsWith('session:')) return null
    return sessionBySlot.get(nodeId.slice('session:'.length)) ?? null
  }, [nodeId, sessionBySlot])

  const selectedChannel = useMemo(() => {
    if (!nodeId?.startsWith('channel:')) return null
    return channelById.get(nodeId.slice('channel:'.length)) ?? null
  }, [nodeId, channelById])

  const selectedColleague = useMemo(() => {
    if (!nodeId?.startsWith('colleague:')) return null
    return colleagueByUid.get(nodeId.slice('colleague:'.length)) ?? null
  }, [nodeId, colleagueByUid])

  const [roleDraft, setRoleDraft] = useState('')
  const [groupDraft, setGroupDraft] = useState('')
  const [parentDraft, setParentDraft] = useState<string>(MOSS_PARENT_VALUE)
  const [newPeerSlot, setNewPeerSlot] = useState<string>('')
  const [newPeerNote, setNewPeerNote] = useState('')
  const [mossShowDisconnected, setMossShowDisconnected] = usePersistedState<boolean>(
    'team.inspector.mossShowDisconnected',
    false,
    { validate: isBoolean },
  )
  const [orphanCheckedIds, setOrphanCheckedIds] = useState<Set<string>>(() => new Set())
  const [orphanShowInactive, setOrphanShowInactive] = usePersistedState<boolean>(
    'team.inspector.orphanShowInactive',
    false,
    { validate: isBoolean },
  )
  const syncCharterCooldown = useActionCooldown(
    `team:sync-charter:${selectedSession?.slot_id ?? 'none'}`,
    30,
  )

  useEffect(() => {
    if (nodeId === 'orphan-pool') {
      setOrphanCheckedIds(new Set())
    }
  }, [nodeId])

  useEffect(() => {
    if (!selectedSession) return
    setRoleDraft(selectedSession.org_role ?? '')
    setGroupDraft(selectedSession.team_group ?? '')
    setParentDraft(
      !selectedSession.parent_slot_id || selectedSession.parent_slot_id === MOSS_PARENT_VALUE
        ? MOSS_PARENT_VALUE
        : selectedSession.parent_slot_id,
    )
    setNewPeerSlot('')
    setNewPeerNote('')
  }, [
    selectedSession?.slot_id,
    selectedSession?.org_role,
    selectedSession?.team_group,
    selectedSession?.parent_slot_id,
  ])

  const parentOptions = useMemo<SessionPickerOption[]>(() => {
    if (!selectedSession) return []
    const blocked = collectDescendantSlots(data.nodes, selectedSession.slot_id)
    const mossLabel = `${data.moss_kube.name} (moss-kube 直属)`
    const opts: SessionPickerOption[] = [
      {
        value: MOSS_PARENT_VALUE,
        label: mossLabel,
        kind: 'moss',
        mossBackend: data.moss_kube.backend,
        mossRunning: data.moss_kube.running,
        subtitle: '本机组织主脑 · 直属管理',
        searchText: `${mossLabel} moss moss-kube 主脑 直属`,
      },
    ]
    const candidates = sortSessionsByStatus(
      data.nodes.filter((n) => n.enrolled && !blocked.has(n.slot_id)),
    )
    for (const n of candidates) {
      const subParts = [n.org_role, n.team_group].filter(Boolean)
      opts.push({
        value: n.slot_id,
        label: n.name,
        kind: 'session',
        session: n,
        subtitle: subParts.length > 0 ? subParts.join(' · ') : undefined,
        searchText: [n.name, n.org_role, n.team_group, n.agent, agentDisplayName(n.agent), n.slot_id]
          .filter(Boolean)
          .join(' '),
      })
    }
    return opts
  }, [data.nodes, data.moss_kube.name, data.moss_kube.backend, data.moss_kube.running, selectedSession])

  const projectGroupOptions = useMemo(
    () => buildProjectGroupOptions(data.nodes),
    [data.nodes],
  )

  const peerEntries = useMemo(() => {
    if (!selectedSession) return []
    return getPeerLinksForSlot(data.links, selectedSession.slot_id)
      .map((entry) => ({
        ...entry,
        peer: sessionBySlot.get(entry.peerSlotId) ?? null,
      }))
      .filter((entry) => entry.peer !== null)
  }, [data.links, selectedSession, sessionBySlot])

  const siblingPeers = useMemo(() => {
    if (!selectedSession || !selectedSession.enrolled) return []
    const explicitSet = new Set(peerEntries.map((e) => e.peerSlotId))
    const myParent = selectedSession.parent_slot_id || MOSS_PARENT_VALUE
    return sortSessionsByStatus(
      data.nodes.filter(
        (n) =>
          n.enrolled &&
          n.slot_id !== selectedSession.slot_id &&
          !explicitSet.has(n.slot_id) &&
          (n.parent_slot_id || MOSS_PARENT_VALUE) === myParent,
      ),
    )
  }, [data.nodes, peerEntries, selectedSession])

  const availablePeerOptions = useMemo<SessionPickerOption[]>(() => {
    if (!selectedSession) return []
    const linked = new Set(peerEntries.map((e) => e.peerSlotId))
    linked.add(selectedSession.slot_id)
    return sortSessionsByStatus(
      data.nodes.filter((n) => n.enrolled && !linked.has(n.slot_id)),
    ).map((n) => {
      const subParts = [n.org_role, n.team_group].filter(Boolean)
      return {
        value: n.slot_id,
        label: n.name,
        kind: 'session' as const,
        session: n,
        subtitle: subParts.length > 0 ? subParts.join(' · ') : undefined,
        searchText: [n.name, n.org_role, n.team_group, n.agent, agentDisplayName(n.agent), n.slot_id]
          .filter(Boolean)
          .join(' '),
      }
    })
  }, [data.nodes, peerEntries, selectedSession])

  const directSubordinates = useMemo(() => {
    if (!selectedSession) return []
    return sortSessionsByStatus(
      data.nodes.filter((n) => n.enrolled && n.parent_slot_id === selectedSession.slot_id),
    )
  }, [data.nodes, selectedSession])

  if (!open || !nodeId) {
    return (
      <DetailSheet open={false} onOpenChange={(v) => !v && onClose()} title="节点详情">
        <div />
      </DetailSheet>
    )
  }

  // 1. Session Node Inspector
  if (selectedSession) {
    const statusInfo = sessionStatusMeta(selectedSession)
    const roleVisual = getRoleVisual(selectedSession.org_role)
    const isAttention = selectedSession.status === 'running' && Boolean(selectedSession.attention)
    const isBusy = selectedSession.status === 'running' && selectedSession.busy && !isAttention
    const isInterrupted = selectedSession.status === 'interrupted' || selectedSession.status === 'closed'
    const shortSlotId =
      selectedSession.slot_id.length > 14
        ? `${selectedSession.slot_id.slice(0, 8)}…${selectedSession.slot_id.slice(-4)}`
        : selectedSession.slot_id
    const parentSession =
      selectedSession.enrolled && selectedSession.parent_slot_id
        ? sessionBySlot.get(selectedSession.parent_slot_id) ?? null
        : null
    const parentStatus = parentSession ? sessionStatusMeta(parentSession) : null
    const currentParentValue = selectedSession.parent_slot_id || MOSS_PARENT_VALUE
    const hasMetaChanges =
      roleDraft.trim() !== (selectedSession.org_role ?? '') ||
      groupDraft.trim() !== (selectedSession.team_group ?? '') ||
      parentDraft !== currentParentValue

    const attachCmd = `cc-moss attach ${selectedSession.name}`
    const avatarTileClass = resolveSessionAvatarClass(
      isBusy,
      isAttention,
      isInterrupted,
      roleVisual?.key === 'leader',
    )

    const statusBadge = (() => {
      if (isBusy) {
        return (
          <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-primary-border bg-primary px-2 py-0.5 text-[10.5px] font-semibold text-primary-foreground shadow-xs">
            <span className="moss-eq" aria-hidden="true">
              <span />
              <span />
              <span />
            </span>
            <span>忙碌</span>
          </span>
        )
      }
      if (isAttention) {
        return (
          <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 text-[10.5px] font-semibold text-amber-ink shadow-xs">
            <RiAlertLine className="size-3" aria-hidden="true" />
            <span>待确认</span>
          </span>
        )
      }
      if (isInterrupted) {
        return (
          <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-crimson-border bg-crimson-soft px-2 py-0.5 text-[10.5px] font-semibold text-crimson-ink">
            <RiWifiOffLine className="size-3" aria-hidden="true" />
            <span>{statusInfo.label}</span>
          </span>
        )
      }
      return (
        <StatusPill tone="moss" size="xs" dot>
          待命
        </StatusPill>
      )
    })()

    return (
      <DetailSheet
        open={open}
        onOpenChange={(v) => !v && onClose()}
        size="detail"
        leadingIcon={
          <div className="relative">
            <span
              className={cn(
                'inline-flex size-10 items-center justify-center rounded-[11px] border shadow-[var(--shadow-sm)]',
                avatarTileClass,
              )}
            >
              <AgentIcon agent={selectedSession.agent} size="sm" showTooltip={false} />
            </span>
            {roleVisual && roleVisual.emblemBg && (
              <span
                aria-label={`角色：${roleVisual.label}`}
                style={{ backgroundColor: roleVisual.emblemBg, color: roleVisual.emblemFg }}
                className="absolute -top-1 -right-1 inline-flex size-4.5 items-center justify-center rounded-full border-[1.5px] border-card shadow-xs"
              >
                {roleVisual.renderIcon('size-2.5')}
              </span>
            )}
          </div>
        }
        title={
          <span className="flex min-w-0 items-center gap-2">
            <span className="truncate">{selectedSession.name}</span>
            {statusBadge}
          </span>
        }
        description={
          <div className="mt-0.5 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-[11.5px] text-muted-foreground">
            <span className="font-medium text-foreground/80">
              {agentDisplayName(selectedSession.agent)}
            </span>
            {selectedSession.team_group && (
              <>
                <span className="opacity-45">·</span>
                <span className="inline-flex items-center gap-1 font-mono text-[11px]">
                  <RiFolder3Line className="size-3 text-moss" aria-hidden="true" />
                  <span>{selectedSession.team_group}</span>
                </span>
              </>
            )}
            <span className="opacity-45">·</span>
            <MossTooltip content={`点击复制完整 ID：${selectedSession.slot_id}`}>
              <button
                type="button"
                aria-label={`复制完整会话 ID：${selectedSession.slot_id}`}
                onClick={() =>
                  void copyWithToast(selectedSession.slot_id, '会话 ID', {
                    detail: selectedSession.slot_id,
                  })
                }
                className="inline-flex cursor-pointer items-center gap-1 rounded-[4px] px-1 py-0.2 font-mono text-[10.5px] text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
              >
                <span>{shortSlotId}</span>
                <RiFileCopyLine className="size-2.5 opacity-65" aria-hidden="true" />
              </button>
            </MossTooltip>
          </div>
        }
        badges={
          <>
            {roleVisual && (
              <span
                className={cn(
                  'inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10.5px] font-semibold',
                  roleVisual.chipClass,
                )}
              >
                {roleVisual.renderIcon('size-3 shrink-0')}
                <span>{roleVisual.label}</span>
              </span>
            )}
            {selectedSession.enrolled ? (
              selectedSession.prompt_synced ? (
                <span className="inline-flex items-center gap-1 rounded-full border border-moss-border/75 bg-moss-soft/80 px-2 py-0.5 font-mono text-[10.5px] font-medium text-moss-ink tabular-nums">
                  <RiCheckDoubleLine className="size-3 shrink-0" aria-hidden="true" />
                  <span>
                    已入编 · rev {selectedSession.org_rev}/{selectedSession.injected_rev}
                  </span>
                </span>
              ) : (
                <span className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 font-mono text-[10.5px] font-semibold text-amber-ink tabular-nums">
                  <RiTimeLine className="size-3 shrink-0" aria-hidden="true" />
                  <span>
                    待同步 · rev {selectedSession.org_rev}/{selectedSession.injected_rev}
                  </span>
                </span>
              )
            ) : (
              <StatusPill tone="amber" size="xs">
                游离会话 · 未入编
              </StatusPill>
            )}
          </>
        }
        footer={
          <>
            {selectedSession.enrolled ? (
              <PopConfirm
                mask
                destructive
                side="top"
                align="start"
                title={`移出「${selectedSession.name}」？`}
                description="移出编队后该会话将恢复为游离态，断开组织上下级关系与自动任命书同步，后续可随时重新收编。"
                confirmLabel="确认移出"
                confirmingLabel="移出中…"
                onConfirm={() => onUnenroll(selectedSession.slot_id)}
                trigger={
                  <button
                    type="button"
                    disabled={mutating}
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-crimson-soft px-3 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson hover:text-destructive-foreground disabled:cursor-not-allowed disabled:opacity-55"
                  >
                    <RiLogoutBoxRLine className="size-3.5" aria-hidden="true" />
                    <span>移出编队</span>
                  </button>
                }
              />
            ) : (
              <button
                type="button"
                disabled={mutating}
                onClick={() => void onEnroll(selectedSession.slot_id)}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-3 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55"
              >
                <RiUserAddLine className="size-3.5" aria-hidden="true" />
                <span>收编入队</span>
              </button>
            )}

            <button
              type="button"
              onClick={() => void copyWithToast(attachCmd, '命令', { detail: attachCmd })}
              className="inline-flex h-8 min-w-0 max-w-full cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 font-mono text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiTerminalLine className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
              <span className="min-w-0 truncate">{attachCmd}</span>
              <RiFileCopyLine className="size-3 shrink-0 opacity-60" aria-hidden="true" />
            </button>
          </>
        }
      >
        {/* Runtime & Active Tasks Strip */}
        <section
          aria-label="运行态与活跃任务"
          data-slot="session-runtime-tasks-strip"
          className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3 shadow-[var(--shadow-sm)]"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="inline-flex min-w-0 items-center gap-2">
              <span
                aria-hidden="true"
                className={cn(
                  'size-2 shrink-0 rounded-full',
                  resolveSessionStatusDotClass(isBusy, isAttention, isInterrupted),
                )}
              />
              <AgentIcon agent={selectedSession.agent} size="xs" showTooltip={false} />
              <span className="truncate text-xs font-semibold text-foreground">
                {agentDisplayName(selectedSession.agent)} · {statusInfo.label}
              </span>
            </div>

            <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-border bg-surface-stage px-2 py-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
              <RiTimeLine className="size-3 text-subtle" aria-hidden="true" />
              <span>空闲 {formatCompactDuration(selectedSession.idle_for_secs)}</span>
            </span>
          </div>

          <div className="grid grid-cols-3 gap-2">
            <div
              className={cn(
                'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-1.5',
                (selectedSession.active_tasks?.background ?? 0) > 0
                  ? 'border-primary-border/70 bg-primary-soft/65 text-primary-ink'
                  : 'border-border/80 bg-surface-stage text-muted-foreground',
              )}
            >
              <span className="inline-flex items-center gap-1 text-[11px] font-medium">
                <RiFlashlightFill className="size-3 shrink-0" aria-hidden="true" />
                <span>后台</span>
              </span>
              <span className="font-mono text-xs font-bold tabular-nums">
                {selectedSession.active_tasks?.background ?? 0}
              </span>
            </div>

            <div
              className={cn(
                'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-1.5',
                (selectedSession.active_tasks?.subagent ?? 0) > 0
                  ? 'border-indigo-border/70 bg-indigo-soft/65 text-indigo-ink'
                  : 'border-border/80 bg-surface-stage text-muted-foreground',
              )}
            >
              <span className="inline-flex items-center gap-1 text-[11px] font-medium">
                <RiGitBranchLine className="size-3 shrink-0" aria-hidden="true" />
                <span>子代理</span>
              </span>
              <span className="font-mono text-xs font-bold tabular-nums">
                {selectedSession.active_tasks?.subagent ?? 0}
              </span>
            </div>

            <div
              className={cn(
                'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-1.5',
                (selectedSession.active_tasks?.cron ?? 0) > 0
                  ? 'border-moss-border/70 bg-moss-soft/65 text-moss-ink'
                  : 'border-border/80 bg-surface-stage text-muted-foreground',
              )}
            >
              <span className="inline-flex items-center gap-1 text-[11px] font-medium">
                <RiTimerFlashLine className="size-3 shrink-0" aria-hidden="true" />
                <span>定时</span>
              </span>
              <span className="font-mono text-xs font-bold tabular-nums">
                {selectedSession.active_tasks?.cron ?? 0}
              </span>
            </div>
          </div>
        </section>

        {/* Context Window Meter & Per-Slot Stop Mute Switch (T8.15) */}
        <NodeInspectorContextSection
          slotId={selectedSession.slot_id}
          sessionName={selectedSession.name}
          enrolled={selectedSession.enrolled}
          contextUsage={selectedSession.context_usage}
          stopNotifyMuted={Boolean(selectedSession.stop_notify_muted)}
          mutating={mutating}
          onToggleStopMute={onToggleStopMute}
        />

        {/* Charter Pending Sync Callout */}
        {selectedSession.enrolled && !selectedSession.prompt_synced && (
          <div className="flex items-start justify-between gap-3 rounded-[var(--r-control)] border border-amber-border bg-amber-soft/75 px-3.5 py-2.5 text-xs text-amber-ink">
            <div className="min-w-0 space-y-0.5">
              <div className="font-semibold">
                组织关系已生效 · 会话上下文待同步（rev {selectedSession.org_rev} /{' '}
                {selectedSession.injected_rev}）
              </div>
              <p className="m-0 text-[11px] opacity-90">
                {resolveCharterSyncHint(selectedSession)}
              </p>
            </div>
            {selectedSession.status === 'running' &&
              !selectedSession.busy &&
              !selectedSession.attention && (
                <button
                  type="button"
                  disabled={mutating || syncCharterCooldown.active}
                  onClick={() => {
                    if (syncCharterCooldown.active) return
                    syncCharterCooldown.trigger()
                    void onSyncCharter(selectedSession.slot_id)
                  }}
                  className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-amber-border bg-card px-2.5 text-[11px] font-semibold text-amber-ink transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-55"
                >
                  <RiRefreshLine className="size-3" aria-hidden="true" />
                  <span className="font-mono tabular-nums">
                    {syncCharterCooldown.active
                      ? `已同步 ${syncCharterCooldown.remainingSec}s`
                      : '立即同步'}
                  </span>
                </button>
              )}
          </div>
        )}

        {/* Attention Callout */}
        {isAttention && selectedSession.attention && (
          <div className="rounded-[var(--r-control)] border border-amber-border bg-amber-soft px-3.5 py-2.5 text-xs text-amber-ink">
            <div className="font-semibold">等待确认</div>
            <p className="mt-0.5 mb-0 opacity-90">{selectedSession.attention}</p>
          </div>
        )}

        {/* Organization Placement Card */}
        <section className="space-y-3.5 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="m-0 inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
              <RiOrganizationChart className="size-3.5 text-primary" aria-hidden="true" />
              <span>组织定位与归属</span>
            </h3>
            <div className="flex items-center gap-1.5">
              {hasMetaChanges && selectedSession.enrolled && (
                <StatusPill tone="amber" size="xs">
                  未保存
                </StatusPill>
              )}
              {selectedSession.enrolled && (
                <button
                  type="button"
                  onClick={() =>
                    onSelectNode(parentSession ? sessionNodeId(parentSession.slot_id) : 'moss-kube')
                  }
                  className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2 py-0.5 text-[11px] font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
                >
                  <RiArrowUpLine className="size-3 text-subtle" aria-hidden="true" />
                  <span className="max-w-[120px] truncate">
                    {parentSession ? parentSession.name : data.moss_kube.name}
                  </span>
                  {parentStatus && (
                    <StatusPill tone={parentStatus.tone} size="xs" dot pulse={parentStatus.pulse}>
                      {parentStatus.label}
                    </StatusPill>
                  )}
                  <RiArrowRightUpLine className="size-3 opacity-70" aria-hidden="true" />
                </button>
              )}
            </div>
          </div>

          {selectedSession.enrolled ? (
            <>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <label className="text-[11px] font-medium text-muted-foreground">直属上级</label>
                  <span className="text-[10.5px] text-subtle">支持搜索 · 自动防环路</span>
                </div>
                <SessionPicker
                  ariaLabel="选择直属上级"
                  value={parentDraft}
                  onValueChange={setParentDraft}
                  options={parentOptions}
                  disabled={mutating}
                />
              </div>

              <div className="space-y-1.5">
                <label className="block text-[11px] font-medium text-muted-foreground">
                  角色定位
                </label>
                <RolePillSwitch
                  value={roleDraft}
                  onValueChange={setRoleDraft}
                  disabled={mutating}
                />
              </div>

              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <label className="text-[11px] font-medium text-muted-foreground">
                    工作小组 / 项目编队
                  </label>
                  <span className="text-[10.5px] text-subtle">自动排除 worktree</span>
                </div>
                <GroupPicker
                  ariaLabel="选择工作小组"
                  value={groupDraft}
                  onValueChange={setGroupDraft}
                  options={projectGroupOptions}
                  disabled={mutating}
                />
              </div>

              <div className="flex items-center justify-between gap-2 border-t border-border/75 pt-3">
                <span className="text-[11px] text-muted-foreground">
                  {hasMetaChanges
                    ? '保存后组织关系即时生效，空闲会话将自动同步任命书'
                    : '调整上级、角色或小组后点击保存生效'}
                </span>
                <div className="flex shrink-0 items-center gap-1.5">
                  {hasMetaChanges && (
                    <button
                      type="button"
                      disabled={mutating}
                      onClick={() => {
                        setRoleDraft(selectedSession.org_role ?? '')
                        setGroupDraft(selectedSession.team_group ?? '')
                        setParentDraft(
                          !selectedSession.parent_slot_id ||
                            selectedSession.parent_slot_id === MOSS_PARENT_VALUE
                            ? MOSS_PARENT_VALUE
                            : selectedSession.parent_slot_id,
                        )
                      }}
                      className="inline-flex h-8 cursor-pointer items-center rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:cursor-not-allowed disabled:opacity-45"
                    >
                      重置
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={!hasMetaChanges || mutating}
                    onClick={() =>
                      void onUpdateMember({
                        slot_id: selectedSession.slot_id,
                        parent_slot_id:
                          parentDraft === MOSS_PARENT_VALUE ? MOSS_PARENT_VALUE : parentDraft,
                        org_role: roleDraft.trim(),
                        team_group: groupDraft.trim(),
                      })
                    }
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-3 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    <RiSaveLine className="size-3.5" aria-hidden="true" />
                    <span>保存配置</span>
                  </button>
                </div>
              </div>
            </>
          ) : (
            <p className="m-0 text-xs text-muted-foreground">
              当前为游离会话，尚未纳入组织树。仅 Owner 或 {data.moss_kube.name}{' '}
              可收编游离会话；点击底部「收编入队」后将直属 {data.moss_kube.name}{' '}
              并实时同步组织任命书。
            </p>
          )}
        </section>

        {/* Peer Collaborators & Direct Subordinates */}
        <NodeInspectorRelations
          session={selectedSession}
          peerEntries={peerEntries}
          siblingPeers={siblingPeers}
          availablePeerOptions={availablePeerOptions}
          directSubordinates={directSubordinates}
          newPeerSlot={newPeerSlot}
          newPeerNote={newPeerNote}
          mutating={mutating}
          onNewPeerSlotChange={setNewPeerSlot}
          onNewPeerNoteChange={setNewPeerNote}
          onSelectNode={onSelectNode}
          onAddLink={onAddLink}
          onRemoveLink={onRemoveLink}
        />

        {/* Prompt Sync & Runtime Metadata */}
        <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5 text-xs">
          <h3 className="m-0 text-xs font-semibold text-foreground">运行上下文与 Prompt 注入</h3>
          <div className="rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-2 text-[11.5px]">
            <div className="text-[10.5px] text-muted-foreground">Prompt 注入版本</div>
            <div className="mt-0.5 font-mono font-semibold text-foreground tabular-nums">
              rev {selectedSession.org_rev} / injected {selectedSession.injected_rev}
            </div>
          </div>
          <div className="flex items-start gap-1.5 rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-2 font-mono text-[11px] text-muted-foreground">
            <RiFolder3Line className="mt-0.5 size-3.5 shrink-0 text-subtle" aria-hidden="true" />
            <span className="break-all">{selectedSession.cwd}</span>
          </div>
        </section>
      </DetailSheet>
    )
  }

  // 2. Orphan Pool Selective Batch Adoption Drawer
  if (nodeId === 'orphan-pool') {
    return (
      <OrphanPoolInspectorSheet
        open={open}
        data={data}
        mutating={mutating}
        orphanCheckedIds={orphanCheckedIds}
        orphanShowInactive={orphanShowInactive}
        onClose={onClose}
        onSelectNode={onSelectNode}
        onToggleOrphan={(slotId) => {
          setOrphanCheckedIds((prev) => {
            const next = new Set(prev)
            if (next.has(slotId)) next.delete(slotId)
            else next.add(slotId)
            return next
          })
        }}
        onClearChecked={() => setOrphanCheckedIds(new Set())}
        onToggleShowInactive={() => setOrphanShowInactive((v) => !v)}
        onConfirmSelected={async (selectedIds) => {
          if (selectedIds.length === 0) return
          const ok = await onEnrollSelected(selectedIds)
          if (ok) setOrphanCheckedIds(new Set())
        }}
      />
    )
  }

  // 3. Moss-Kube Node Inspector
  if (nodeId === 'moss-kube') {
    return (
      <MossKubeInspectorSheet
        open={open}
        data={data}
        mutating={mutating}
        mossShowDisconnected={mossShowDisconnected}
        onClose={onClose}
        onSelectNode={onSelectNode}
        onEnroll={onEnroll}
        onToggleShowDisconnected={() => setMossShowDisconnected((v) => !v)}
      />
    )
  }

  // 4. Owner Node Inspector
  if (nodeId === 'owner') {
    return <OwnerInspectorSheet open={open} data={data} onClose={onClose} />
  }

  // 5. Slack Channel Node Inspector
  if (selectedChannel) {
    return (
      <SlackChannelInspectorSheet
        open={open}
        channel={selectedChannel}
        colleagueByUid={colleagueByUid}
        onClose={onClose}
        onSelectNode={onSelectNode}
      />
    )
  }

  // 6. Slack Colleague Node Inspector
  if (selectedColleague) {
    return (
      <SlackColleagueInspectorSheet
        open={open}
        colleague={selectedColleague}
        channels={data.slack_channels}
        onClose={onClose}
        onSelectNode={onSelectNode}
      />
    )
  }

  return (
    <DetailSheet open={false} onOpenChange={(v) => !v && onClose()} title="节点详情">
      <div />
    </DetailSheet>
  )
}
