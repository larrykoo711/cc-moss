import {
  RiAddLine,
  RiAlertLine,
  RiArrowDownLine,
  RiArrowLeftRightLine,
  RiArrowRightUpLine,
  RiArrowUpLine,
  RiCheckDoubleLine,
  RiCheckLine,
  RiDeleteBin6Line,
  RiFileCopyLine,
  RiFlashlightFill,
  RiFolder3Line,
  RiGitBranchLine,
  RiHashtag,
  RiLock2Line,
  RiLogoutBoxRLine,
  RiOrganizationChart,
  RiRefreshLine,
  RiRobot2Line,
  RiSaveLine,
  RiShieldCheckLine,
  RiStarFill,
  RiTerminalLine,
  RiTimeLine,
  RiTimerFlashLine,
  RiUserAddLine,
  RiUserLine,
  RiVipCrownFill,
  RiWifiOffLine,
} from '@remixicon/react'
import { useEffect, useMemo, useState } from 'react'
import { AgentIcon, agentDisplayName } from '../../components/AgentIcon'
import { CcMossIcon } from '../../components/CcMossIcon'
import { notify } from '../../lib/notify'
import {
  DetailSheet,
  MossTooltip,
  PopConfirm,
  StatusPill,
} from '../../components/larry-ui'
import type {
  TeamSessionNode,
  TeamSlackChannel,
  TeamSlackColleague,
  TeamTopologyResponse,
} from '../../lib/types'
import { isBoolean, usePersistedState } from '../../lib/usePersistedState'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { getRoleVisual } from './roleMeta'
import { sessionStatusMeta, sortSessionsByStatus } from './sessionStatus'
import {
  buildProjectGroupOptions,
  GroupPicker,
  RolePillSwitch,
  SessionPicker,
  type SessionPickerOption,
} from './TeamPickers'
import {
  channelNodeId,
  colleagueNodeId,
  collectDescendantSlots,
  getPeerLinksForSlot,
  isSessionRecentlyActive,
  sessionNodeId,
} from './topologyLayout'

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
}

const MOSS_PARENT_VALUE = 'moss'

function formatIdleSecs(secs: number | null): string {
  if (secs === null || secs === undefined) return '—'
  if (secs < 60) return `${secs}s`
  const min = Math.floor(secs / 60)
  if (min < 60) return `${min}m`
  const hr = Math.floor(min / 60)
  return `${hr}h ${min % 60}m`
}

function copyText(text: string, successMessage: string) {
  if (!navigator.clipboard) {
    notify.error('当前浏览器不支持剪贴板 API')
    return
  }
  const subject = successMessage.replace(/^已复制\s*/, '') || '内容'
  void navigator.clipboard.writeText(text).then(
    () => notify.copied(subject),
    () => notify.error('复制失败', { description: '请检查浏览器剪贴板权限' }),
  )
}

export function NodeInspectorDrawer({
  open,
  nodeId,
  data,
  mutating,
  onClose,
  onSelectNode,
  onEnroll,
  onEnrollSelected,
  onUnenroll,
  onUpdateMember,
  onAddLink,
  onRemoveLink,
  onSyncCharter,
}: Readonly<NodeInspectorDrawerProps>) {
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

    const avatarTileClass = isBusy
      ? 'border-primary-border bg-primary-soft/85'
      : isAttention
        ? 'border-amber-border bg-amber-soft/90'
        : isInterrupted
          ? 'border-crimson-border bg-crimson-soft/80'
          : roleVisual?.key === 'leader'
            ? 'border-indigo-border bg-indigo-soft/80'
            : 'border-border-control bg-surface-stage'

    return (
      <DetailSheet
        open={open}
        onOpenChange={(v) => !v && onClose()}
        size="detail"
        leadingIcon={
          <div className="relative">
            <span
              className={[
                'inline-flex size-10 items-center justify-center rounded-[11px] border shadow-[var(--shadow-sm)]',
                avatarTileClass,
              ].join(' ')}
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
            {isBusy ? (
              <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-primary-border bg-primary px-2 py-0.5 text-[10.5px] font-semibold text-primary-foreground shadow-xs">
                <span className="moss-eq" aria-hidden="true">
                  <span />
                  <span />
                  <span />
                </span>
                <span>忙碌</span>
              </span>
            ) : isAttention ? (
              <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 text-[10.5px] font-semibold text-amber-ink shadow-xs">
                <RiAlertLine className="size-3" aria-hidden="true" />
                <span>待确认</span>
              </span>
            ) : isInterrupted ? (
              <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-crimson-border bg-crimson-soft px-2 py-0.5 text-[10.5px] font-semibold text-crimson-ink">
                <RiWifiOffLine className="size-3" aria-hidden="true" />
                <span>{statusInfo.label}</span>
              </span>
            ) : (
              <StatusPill tone="moss" size="xs" dot>
                待命
              </StatusPill>
            )}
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
                onClick={() => copyText(selectedSession.slot_id, `已复制会话 ID：${selectedSession.slot_id}`)}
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
                className={[
                  'inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10.5px] font-semibold',
                  roleVisual.chipClass,
                ].join(' ')}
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
              onClick={() => copyText(attachCmd, `已复制命令：${attachCmd}`)}
              className="inline-flex h-8 min-w-0 max-w-full cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 font-mono text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiTerminalLine className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
              <span className="min-w-0 truncate">{attachCmd}</span>
              <RiFileCopyLine className="size-3 shrink-0 opacity-60" aria-hidden="true" />
            </button>
          </>
        }
      >
        {/* Visual Runtime & Active Tasks Strip */}
        <section
          aria-label="运行态与活跃任务"
          data-slot="session-runtime-tasks-strip"
          className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3 shadow-[var(--shadow-sm)]"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="inline-flex min-w-0 items-center gap-2">
              <span
                aria-hidden="true"
                className={[
                  'size-2 shrink-0 rounded-full',
                  isBusy
                    ? 'dot-live bg-primary'
                    : isAttention
                      ? 'dot-live bg-amber'
                      : isInterrupted
                        ? 'bg-crimson'
                        : 'dot-live bg-moss',
                ].join(' ')}
              />
              <AgentIcon agent={selectedSession.agent} size="xs" showTooltip={false} />
              <span className="truncate text-xs font-semibold text-foreground">
                {agentDisplayName(selectedSession.agent)} · {statusInfo.label}
              </span>
            </div>

            <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-border bg-surface-stage px-2 py-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
              <RiTimeLine className="size-3 text-subtle" aria-hidden="true" />
              <span>空闲 {formatIdleSecs(selectedSession.idle_for_secs)}</span>
            </span>
          </div>

          <div className="grid grid-cols-3 gap-2">
            <div
              className={[
                'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-1.5',
                (selectedSession.active_tasks?.background ?? 0) > 0
                  ? 'border-primary-border/70 bg-primary-soft/65 text-primary-ink'
                  : 'border-border/80 bg-surface-stage text-muted-foreground',
              ].join(' ')}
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
              className={[
                'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-1.5',
                (selectedSession.active_tasks?.subagent ?? 0) > 0
                  ? 'border-indigo-border/70 bg-indigo-soft/65 text-indigo-ink'
                  : 'border-border/80 bg-surface-stage text-muted-foreground',
              ].join(' ')}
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
              className={[
                'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border px-2.5 py-1.5',
                (selectedSession.active_tasks?.cron ?? 0) > 0
                  ? 'border-moss-border/70 bg-moss-soft/65 text-moss-ink'
                  : 'border-border/80 bg-surface-stage text-muted-foreground',
              ].join(' ')}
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

        {/* Charter Pending Sync Callout */}
        {selectedSession.enrolled && !selectedSession.prompt_synced && (
          <div className="flex items-start justify-between gap-3 rounded-[var(--r-control)] border border-amber-border bg-amber-soft/75 px-3.5 py-2.5 text-xs text-amber-ink">
            <div className="min-w-0 space-y-0.5">
              <div className="font-semibold">
                组织关系已生效 · 会话上下文待同步（rev {selectedSession.org_rev} / {selectedSession.injected_rev}）
              </div>
              <p className="m-0 text-[11px] opacity-90">
                {selectedSession.status !== 'running'
                  ? '当前会话未运行，恢复或下次对话时将自动注入最新任命书。'
                  : selectedSession.busy
                    ? '当前会话正在忙碌，待本轮结束后的下一轮对话将自动注入。'
                    : selectedSession.attention
                      ? '当前会话正在等待人工确认，避免打断；确认后下轮将自动注入。'
                      : '当前会话空闲待命，点击右侧按钮可立即唤醒并同步最新组织任命书。'}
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

        {/* Unified Organization Placement Card: Superior + Role Pill Switch + Project Group */}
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
              {/* 1. Direct Superior (Searchable Session Picker with Agent Icon + Live Status) */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <label className="text-[11px] font-medium text-muted-foreground">
                    直属上级
                  </label>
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

              {/* 2. Role Positioning (Segmented Pill Switch) */}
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

              {/* 3. Work Group / Project Squad (Searchable Dropdown with Session Counts, Excluding Worktrees) */}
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

              {/* Unified Save / Reset Footer */}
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
              当前为游离会话，尚未纳入组织树。仅 Owner 或 {data.moss_kube.name} 可收编游离会话；点击底部「收编入队」后将直属 {data.moss_kube.name} 并实时同步组织任命书。
            </p>
          )}
        </section>

        {/* Section 3: Peer Collaborators */}
        <section className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="m-0 inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
              <RiArrowLeftRightLine className="size-3.5 text-indigo" aria-hidden="true" />
              <span>平级协作者 ({peerEntries.length + siblingPeers.length})</span>
            </h3>
          </div>

          {peerEntries.length === 0 && siblingPeers.length === 0 ? (
            <p className="m-0 text-xs text-muted-foreground">暂无平级协作关系。</p>
          ) : (
            <div className="space-y-1.5">
              {peerEntries.map(({ peerSlotId, link, peer }) => {
                const peerStatus = sessionStatusMeta(peer!)
                return (
                  <div
                    key={`${link.from_slot_id}:${link.to_slot_id}`}
                    className={[
                      'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2',
                      !peerStatus.live && 'opacity-70',
                    ]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    <button
                      type="button"
                      onClick={() => onSelectNode(sessionNodeId(peerSlotId))}
                      className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left transition-colors hover:text-primary-ink"
                    >
                      <AgentIcon agent={peer!.agent} size="xs" showTooltip={false} />
                      <div className="min-w-0">
                        <div className="truncate text-xs font-semibold text-foreground">
                          {peer!.name}
                        </div>
                        {link.note && (
                          <div className="truncate text-[11px] text-muted-foreground">
                            {link.note}
                          </div>
                        )}
                      </div>
                    </button>
                    <StatusPill tone={peerStatus.tone} size="xs" dot pulse={peerStatus.pulse}>
                      {peerStatus.label}
                    </StatusPill>
                    <PopConfirm
                      mask
                      destructive
                      side="left"
                      align="end"
                      title={`移除与「${peer!.name}」的平级协作？`}
                      description="移除后双方将断开显式平级协作连线（同上级自动平级互通不受影响）。"
                      confirmLabel="确认移除"
                      confirmingLabel="移除中…"
                      onConfirm={() => onRemoveLink(link.from_slot_id, link.to_slot_id)}
                      trigger={
                        <button
                          type="button"
                          aria-label={`移除与 ${peer!.name} 的平级协作`}
                          disabled={mutating}
                          className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-crimson-soft hover:text-crimson-ink disabled:cursor-not-allowed disabled:opacity-45"
                        >
                          <RiDeleteBin6Line className="size-3.5" aria-hidden="true" />
                        </button>
                      }
                    />
                  </div>
                )
              })}
              {siblingPeers.map((peer) => {
                const peerStatus = sessionStatusMeta(peer)
                return (
                  <div
                    key={`sibling:${peer.slot_id}`}
                    className={[
                      'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border/75 bg-surface-stage/60 px-2.5 py-2',
                      !peerStatus.live && 'opacity-70',
                    ]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    <button
                      type="button"
                      onClick={() => onSelectNode(sessionNodeId(peer.slot_id))}
                      className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left transition-colors hover:text-primary-ink"
                    >
                      <AgentIcon agent={peer.agent} size="xs" showTooltip={false} />
                      <div className="min-w-0">
                        <div className="truncate text-xs font-semibold text-foreground">
                          {peer.name}
                        </div>
                        <div className="truncate text-[11px] text-muted-foreground">
                          同上级自动平级互通{peer.team_group ? ` · ${peer.team_group}` : ''}
                        </div>
                      </div>
                    </button>
                    <StatusPill tone={peerStatus.tone} size="xs" dot pulse={peerStatus.pulse}>
                      {peerStatus.label}
                    </StatusPill>
                  </div>
                )
              })}
            </div>
          )}

          {selectedSession.enrolled && availablePeerOptions.length > 0 && (
            <div className="space-y-2 border-t border-border pt-2.5">
              <div className="text-[11px] font-medium text-muted-foreground">添加平级协作</div>
              <div className="space-y-2">
                <SessionPicker
                  ariaLabel="选择平级协作会话"
                  value={newPeerSlot}
                  onValueChange={setNewPeerSlot}
                  options={availablePeerOptions}
                  placeholder="搜索并选择平级协作者…"
                  disabled={mutating}
                />
                <input
                  type="text"
                  aria-label="协作备注（可选）"
                  value={newPeerNote}
                  disabled={mutating}
                  onChange={(e) => setNewPeerNote(e.target.value)}
                  placeholder="协作备注（可选）"
                  className="h-8.5 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 text-xs text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
                />
              </div>
              <button
                type="button"
                disabled={!newPeerSlot || mutating}
                onClick={() => {
                  if (!newPeerSlot) return
                  void onAddLink({
                    from_slot_id: selectedSession.slot_id,
                    to_slot_id: newPeerSlot,
                    kind: 'collaborates_with',
                    note: newPeerNote.trim() || null,
                  }).then((ok) => {
                    if (ok) {
                      setNewPeerSlot('')
                      setNewPeerNote('')
                    }
                  })
                }}
                className="inline-flex h-7.5 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-indigo-border bg-indigo-soft px-2.5 text-xs font-semibold text-indigo-ink transition-colors hover:bg-indigo hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RiAddLine className="size-3.5" aria-hidden="true" />
                <span>建立平级协作</span>
              </button>
            </div>
          )}
        </section>

        {/* Section 4: Direct Subordinates */}
        <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <h3 className="m-0 inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
            <RiArrowDownLine className="size-3.5 text-moss" aria-hidden="true" />
            <span>直属下级会话 ({directSubordinates.length})</span>
          </h3>
          {directSubordinates.length === 0 ? (
            <p className="m-0 text-xs text-muted-foreground">当前没有下级会话。</p>
          ) : (
            <div className="space-y-1.5">
              {directSubordinates.map((sub) => {
                const subTone = sessionStatusMeta(sub)
                return (
                  <button
                    key={sub.slot_id}
                    type="button"
                    onClick={() => onSelectNode(sessionNodeId(sub.slot_id))}
                    className={[
                      'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2 text-left transition-colors hover:border-primary-border hover:bg-primary-soft/50',
                      !subTone.live && 'opacity-70',
                    ]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <AgentIcon agent={sub.agent} size="xs" showTooltip={false} />
                      <span className="truncate text-xs font-semibold text-foreground">
                        {sub.name}
                      </span>
                      {sub.org_role && (
                        <span className="rounded-[var(--r-chip)] bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                          {sub.org_role}
                        </span>
                      )}
                    </span>
                    <StatusPill tone={subTone.tone} size="xs" dot pulse={subTone.pulse}>
                      {subTone.label}
                    </StatusPill>
                  </button>
                )
              })}
            </div>
          )}
        </section>

        {/* Section 5: Prompt Sync & Runtime Metadata */}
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

  // 1b. Orphan Pool Selective Batch Adoption Drawer (safe, explicit checkbox selection)
  if (nodeId === 'orphan-pool') {
    const allOrphans = sortSessionsByStatus(data.nodes.filter((n) => !n.enrolled))
    const activeOrphans = allOrphans.filter((s) => isSessionRecentlyActive(s))
    const shownOrphans = orphanShowInactive ? allOrphans : activeOrphans
    const hiddenInactiveCount = allOrphans.length - activeOrphans.length
    const shownIds = new Set(shownOrphans.map((s) => s.slot_id))
    const selectedIds = Array.from(orphanCheckedIds).filter((id) => shownIds.has(id))

    const toggleOrphan = (slotId: string) => {
      setOrphanCheckedIds((prev) => {
        const next = new Set(prev)
        if (next.has(slotId)) next.delete(slotId)
        else next.add(slotId)
        return next
      })
    }

    const handleConfirmSelected = async () => {
      if (selectedIds.length === 0) return
      const ok = await onEnrollSelected(selectedIds)
      if (ok) {
        setOrphanCheckedIds(new Set())
      }
    }

    return (
      <DetailSheet
        open={open}
        onOpenChange={(v) => !v && onClose()}
        size="detail"
        leadingIcon={
          <span className="inline-flex size-8 items-center justify-center rounded-lg border border-amber-border bg-amber-soft text-amber-ink">
            <RiUserAddLine className="size-4" aria-hidden="true" />
          </span>
        }
        eyebrow={<span>游离态 · 脱离组织管控</span>}
        title="游离待收编编队"
        badges={
          <>
            <StatusPill tone="amber" size="xs" mono>
              共 {allOrphans.length} 个游离
            </StatusPill>
            <StatusPill tone="moss" size="xs" mono>
              近 3 天活跃 {activeOrphans.length}
            </StatusPill>
          </>
        }
        footer={
          <>
            <button
              type="button"
              disabled={mutating || selectedIds.length === 0}
              onClick={() => void handleConfirmSelected()}
              className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-45"
            >
              <RiUserAddLine className="size-3.5" aria-hidden="true" />
              <span>
                {selectedIds.length > 0 ? `收编已选 (${selectedIds.length})` : '请先勾选会话'}
              </span>
            </button>
            {selectedIds.length > 0 && (
              <button
                type="button"
                disabled={mutating}
                onClick={() => setOrphanCheckedIds(new Set())}
                className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground disabled:cursor-not-allowed disabled:opacity-55"
              >
                清空勾选
              </button>
            )}
          </>
        }
      >
        <div className="rounded-[var(--r-card)] border border-dashed border-amber-border bg-amber-soft/35 p-3 text-xs text-muted-foreground">
          勾选需要纳入 <strong className="text-foreground">{data.moss_kube.name || 'Moss'}</strong>{' '}
          组织架构的会话后再执行收编；未勾选的会话将继续保持游离隔离，不会注入组织上下文。
        </div>

        {hiddenInactiveCount > 0 && (
          <div className="flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-surface-stage px-3 py-2 text-xs">
            <span className="text-muted-foreground">
              {orphanShowInactive ? (
                <>
                  已显示全部游离会话（含 <strong className="font-mono text-foreground">{hiddenInactiveCount}</strong> 个超 3 天不活跃）
                </>
              ) : (
                <>
                  仅显示近 3 天活跃游离会话（已折叠 <strong className="font-mono text-foreground">{hiddenInactiveCount}</strong> 个不活跃）
                </>
              )}
            </span>
            <button
              type="button"
              onClick={() => setOrphanShowInactive((v) => !v)}
              className="inline-flex shrink-0 cursor-pointer items-center rounded-full border border-border bg-card px-2.5 py-0.5 text-[11px] font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              {orphanShowInactive ? '仅看近 3 天' : `显示全部 (${allOrphans.length})`}
            </button>
          </div>
        )}

        <section className="space-y-1.5">
          {shownOrphans.length === 0 ? (
            <div className="rounded-[var(--r-card)] border border-border bg-card p-6 text-center text-xs text-muted-foreground">
              当前筛选范围内没有游离待收编会话。
            </div>
          ) : (
            shownOrphans.map((s) => {
              const checked = orphanCheckedIds.has(s.slot_id)
              const st = sessionStatusMeta(s)
              return (
                <div
                  key={s.slot_id}
                  className={[
                    'flex items-center justify-between gap-2 rounded-[var(--r-card)] border px-2.5 py-2 transition-colors',
                    checked
                      ? 'border-primary bg-primary-soft/55'
                      : 'border-border bg-card hover:border-primary-border',
                  ].join(' ')}
                >
                  <button
                    type="button"
                    role="checkbox"
                    aria-checked={checked}
                    aria-label={`选择 ${s.name}`}
                    onClick={() => toggleOrphan(s.slot_id)}
                    className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 rounded-[var(--r-control-sm)] px-0.5 py-0.5 text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                  >
                    <span
                      aria-hidden="true"
                      className={[
                        'inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors',
                        checked
                          ? 'border-primary bg-primary text-primary-foreground'
                          : 'border-border-control bg-input-surface',
                      ].join(' ')}
                    >
                      {checked && <RiCheckLine className="size-3" aria-hidden="true" />}
                    </span>

                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <AgentIcon agent={s.agent} size="xs" showTooltip={false} />
                        <span className="truncate text-xs font-semibold text-foreground">
                          {s.name}
                        </span>
                      </div>
                      <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[10.5px] text-muted-foreground">
                        {s.team_group && (
                          <span className="rounded-[var(--r-chip)] bg-muted px-1.5 py-0.2 font-mono">
                            {s.team_group}
                          </span>
                        )}
                        {s.active_tasks && s.active_tasks.cron > 0 && (
                          <span className="inline-flex items-center gap-0.5 rounded-[var(--r-chip)] bg-moss-soft px-1.5 py-0.2 font-mono text-moss-ink">
                            <RiTimerFlashLine className="size-2.5" aria-hidden="true" />
                            定时 {s.active_tasks.cron}
                          </span>
                        )}
                        {s.active_tasks && s.active_tasks.background > 0 && (
                          <span className="inline-flex items-center gap-0.5 rounded-[var(--r-chip)] bg-primary-soft px-1.5 py-0.2 font-mono text-primary-ink">
                            <RiFlashlightFill className="size-2.5" aria-hidden="true" />
                            后台 {s.active_tasks.background}
                          </span>
                        )}
                      </div>
                    </div>
                  </button>

                  <div className="flex shrink-0 items-center gap-1.5">
                    <StatusPill tone={st.tone} size="xs" dot pulse={st.pulse}>
                      {st.label}
                    </StatusPill>
                    <MossTooltip content="查看单个会话详情">
                      <button
                        type="button"
                        aria-label={`查看 ${s.name} 详情`}
                        onClick={() => onSelectNode(sessionNodeId(s.slot_id))}
                        className="inline-flex size-6 cursor-pointer items-center justify-center rounded-md border border-border bg-surface-stage text-muted-foreground transition-colors hover:border-primary-border hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                      >
                        <RiArrowRightUpLine className="size-3.5" aria-hidden="true" />
                      </button>
                    </MossTooltip>
                  </div>
                </div>
              )
            })
          )}
        </section>
      </DetailSheet>
    )
  }

  // 2. Moss-Kube Node Inspector
  if (nodeId === 'moss-kube') {
    const allDirectReports = sortSessionsByStatus(
      data.nodes.filter((n) => n.enrolled && !n.parent_slot_id),
    )
    const allOrphans = sortSessionsByStatus(data.nodes.filter((n) => !n.enrolled))
    const disconnectedCount = data.nodes.filter((n) => !sessionStatusMeta(n).live).length
    const liveDirectReports = allDirectReports.filter((s) => sessionStatusMeta(s).live)
    const liveOrphans = allOrphans.filter((s) => sessionStatusMeta(s).live)
    const directReports = mossShowDisconnected ? allDirectReports : liveDirectReports
    const orphans = mossShowDisconnected ? allOrphans : liveOrphans
    const hiddenOrphans = allOrphans.length - liveOrphans.length

    return (
      <DetailSheet
        open={open}
        onOpenChange={(v) => !v && onClose()}
        size="detail"
        leadingIcon={<CcMossIcon className="size-8" />}
        eyebrow={<span>L1 · 本机数字人中枢</span>}
        title={data.moss_kube.name || 'Moss'}
        badges={
          <>
            <StatusPill tone={data.moss_kube.running ? 'moss' : 'neutral'} size="xs" dot pulse={data.moss_kube.running}>
              {data.moss_kube.running ? '在线运行' : '未运行'}
            </StatusPill>
            <StatusPill tone={data.host_mode ? 'primary' : 'neutral'} size="xs">
              {data.moss_kube.mode === 'host' ? '主人模式 (Host)' : '管家模式 (Steward)'}
            </StatusPill>
            <StatusPill tone="indigo" size="xs">
              {agentDisplayName(data.moss_kube.backend)}
            </StatusPill>
          </>
        }
      >
        <section className="grid grid-cols-3 gap-2.5">
          <div className="rounded-[var(--r-card)] border border-border bg-card p-3">
            <div className="text-[11px] text-muted-foreground">已入编会话</div>
            <div className="mt-1 font-mono text-lg font-bold text-foreground tabular-nums">
              {data.stats.managed}
            </div>
          </div>
          <div className="rounded-[var(--r-card)] border border-border bg-card p-3">
            <div className="text-[11px] text-muted-foreground">运行中 / 游离</div>
            <div className="mt-1 font-mono text-lg font-bold text-amber-ink tabular-nums">
              {liveOrphans.length}
              <span className="text-xs font-medium text-muted-foreground"> / {data.stats.unmanaged}</span>
            </div>
          </div>
          <div className="rounded-[var(--r-card)] border border-border bg-card p-3">
            <div className="text-[11px] text-muted-foreground">近 3 天活跃</div>
            <div className="mt-1 font-mono text-lg font-bold text-moss-ink tabular-nums">
              {data.stats.active ?? data.stats.running}
            </div>
          </div>
        </section>

        <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5 text-xs">
          <div className="flex items-center gap-1.5 font-semibold text-foreground">
            <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
            <span>安全与协同边界</span>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage px-3 py-2">
            <span className="text-muted-foreground">Slack 私信策略</span>
            <StatusPill tone="amber" size="xs">
              <RiLock2Line className="size-2.5" aria-hidden="true" />
              <span>仅 Owner 私信 · 非 Owner 礼貌导流群组</span>
            </StatusPill>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage px-3 py-2">
            <span className="text-muted-foreground">历史会话自动收编</span>
            <StatusPill tone={data.auto_enroll ? 'moss' : 'neutral'} size="xs">
              {data.auto_enroll ? '已开启' : '手动收编（默认）'}
            </StatusPill>
          </div>
        </section>

        {/* Session Status Visibility Toggle */}
        {disconnectedCount > 0 && (
          <div className="flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-surface-stage px-3 py-2 text-xs">
            <span className="text-muted-foreground">
              {mossShowDisconnected ? (
                <>
                  当前展示全部会话（含 <strong className="font-mono text-foreground">{disconnectedCount}</strong> 个已中断/关闭）
                </>
              ) : (
                <>
                  仅展示运行中会话（已隐藏 <strong className="font-mono text-foreground">{disconnectedCount}</strong> 个已中断/关闭）
                </>
              )}
            </span>
            <button
              type="button"
              onClick={() => setMossShowDisconnected((v) => !v)}
              className="inline-flex shrink-0 cursor-pointer items-center rounded-full border border-border bg-card px-2.5 py-0.5 text-[11px] font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              {mossShowDisconnected ? '隐藏已中断' : `显示全部 (${data.nodes.length})`}
            </button>
          </div>
        )}

        <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="m-0 text-xs font-semibold text-foreground">
              直属会话 ({directReports.length}
              {!mossShowDisconnected && allDirectReports.length > directReports.length
                ? ` / ${allDirectReports.length}`
                : ''}
              )
            </h3>
          </div>
          {directReports.length === 0 ? (
            <p className="m-0 text-xs text-muted-foreground">
              {allDirectReports.length > 0
                ? '直属已入编会话当前均处于中断/关闭状态。'
                : '暂无直属已入编会话。'}
            </p>
          ) : (
            <div className="space-y-1.5">
              {directReports.map((s) => {
                const st = sessionStatusMeta(s)
                return (
                  <button
                    key={s.slot_id}
                    type="button"
                    onClick={() => onSelectNode(sessionNodeId(s.slot_id))}
                    className={[
                      'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2 text-left transition-colors hover:border-primary-border hover:bg-primary-soft/50',
                      !st.live && 'opacity-65',
                    ]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <AgentIcon agent={s.agent} size="xs" showTooltip={false} />
                      <span className="truncate text-xs font-semibold text-foreground">{s.name}</span>
                    </span>
                    <span className="flex shrink-0 items-center gap-1.5">
                      <StatusPill tone={st.tone} size="xs" dot pulse={st.pulse}>
                        {st.label}
                      </StatusPill>
                      <RiArrowRightUpLine className="size-3.5 text-subtle" aria-hidden="true" />
                    </span>
                  </button>
                )
              })}
            </div>
          )}
        </section>

        {allOrphans.length > 0 && (
          <section className="space-y-2 rounded-[var(--r-card)] border border-dashed border-amber-border bg-amber-soft/35 p-3.5">
            <div className="flex items-center justify-between gap-2">
              <h3 className="m-0 text-xs font-semibold text-amber-ink">
                游离待收编会话 ({orphans.length}
                {!mossShowDisconnected && hiddenOrphans > 0 ? ` / ${allOrphans.length}` : ''})
              </h3>
              {!mossShowDisconnected && hiddenOrphans > 0 && (
                <button
                  type="button"
                  onClick={() => setMossShowDisconnected(true)}
                  className="cursor-pointer text-[11px] font-medium text-amber-ink underline-offset-2 hover:underline"
                >
                  +{hiddenOrphans} 个已中断
                </button>
              )}
            </div>
            {orphans.length === 0 ? (
              <p className="m-0 text-xs text-muted-foreground">
                没有运行中的游离会话（其余 {hiddenOrphans} 个已中断）。
              </p>
            ) : (
              <div className="space-y-1.5">
                {orphans.map((s) => {
                  const st = sessionStatusMeta(s)
                  return (
                    <div
                      key={s.slot_id}
                      className={[
                        'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-amber-border/70 bg-card px-2.5 py-1.5',
                        !st.live && 'opacity-65',
                      ]
                        .filter(Boolean)
                        .join(' ')}
                    >
                      <button
                        type="button"
                        onClick={() => onSelectNode(sessionNodeId(s.slot_id))}
                        className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left"
                      >
                        <AgentIcon agent={s.agent} size="xs" showTooltip={false} />
                        <span className="truncate text-xs font-semibold text-foreground">{s.name}</span>
                      </button>
                      <span className="flex shrink-0 items-center gap-1.5">
                        <StatusPill tone={st.tone} size="xs" dot pulse={st.pulse}>
                          {st.label}
                        </StatusPill>
                        <button
                          type="button"
                          disabled={mutating}
                          onClick={() => void onEnroll(s.slot_id)}
                          className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-full border border-primary-border bg-primary-soft px-2.5 text-[11px] font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <RiUserAddLine className="size-3" aria-hidden="true" />
                          <span>收编</span>
                        </button>
                      </span>
                    </div>
                  )
                })}
              </div>
            )}
          </section>
        )}
      </DetailSheet>
    )
  }

  // 3. Owner Node Inspector
  if (nodeId === 'owner') {
    return (
      <DetailSheet
        open={open}
        onOpenChange={(v) => !v && onClose()}
        size="form"
        eyebrow={<span>L0 · 最高权限与唯一审批人</span>}
        title={data.owner.name || 'Owner'}
        badges={
          <StatusPill tone="primary" size="xs">
            <RiVipCrownFill className="size-2.5" aria-hidden="true" />
            <span>Slack Owner</span>
          </StatusPill>
        }
      >
        <section className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3.5 text-xs">
          <div className="flex items-center justify-between">
            <span className="text-muted-foreground">Slack UID</span>
            <span className="font-mono font-semibold text-foreground">{data.owner.uid || '未绑定'}</span>
          </div>
          <div className="flex items-center justify-between">
            <span className="text-muted-foreground">私信权限</span>
            <StatusPill tone="moss" size="xs">
              唯一允许私信直连 Moss
            </StatusPill>
          </div>
          <p className="m-0 border-t border-border pt-2.5 leading-relaxed text-muted-foreground">
            Owner 私信（Plane A）享有完整透明度与 Step-Up 审批权；其他同事私信会被自动礼貌婉拒并引导至授权群组协作。
          </p>
        </section>
      </DetailSheet>
    )
  }

  // 4. Slack Channel Node Inspector
  if (selectedChannel) {
    const members = selectedChannel.bound_colleague_ids
      .map((uid) => colleagueByUid.get(uid))
      .filter((c): c is TeamSlackColleague => Boolean(c))

    return (
      <DetailSheet
        open={open}
        onOpenChange={(v) => !v && onClose()}
        size="detail"
        eyebrow={
          <>
            <span>Slack 授权群组</span>
            <span>·</span>
            <span className="font-mono">{selectedChannel.channel_id}</span>
          </>
        }
        title={selectedChannel.name}
        badges={
          <>
            <StatusPill tone="indigo" size="xs">
              <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
              <span>守口如瓶 · 防套话保密</span>
            </StatusPill>
            <StatusPill tone={selectedChannel.worker_active ? 'moss' : 'neutral'} size="xs" dot pulse={selectedChannel.worker_active}>
              {selectedChannel.worker_active ? 'Plane B 隔离温池运行中' : 'Plane B 按需待命'}
            </StatusPill>
          </>
        }
      >
        <section className="space-y-2 rounded-[var(--r-card)] border border-indigo-border/70 bg-indigo-soft/45 p-3.5 text-xs text-foreground">
          <div className="inline-flex items-center gap-1.5 font-semibold text-indigo-ink">
            <RiLock2Line className="size-3.5" aria-hidden="true" />
            <span>Plane B 双层保密防线</span>
          </div>
          <p className="m-0 leading-relaxed text-muted-foreground">
            该群组严格隔离于 Owner 私有记忆；Prompt 层强制防套话与保密边界，代码出站层自动清洗本机绝对路径、ULID 会话槽位与内网 IP。
          </p>
        </section>

        <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <h3 className="m-0 text-xs font-semibold text-foreground">
            关联群组成员 ({members.length})
          </h3>
          {members.length === 0 ? (
            <p className="m-0 text-xs text-muted-foreground">暂无关联成员。</p>
          ) : (
            <div className="space-y-1.5">
              {members.map((m) => (
                <button
                  key={m.uid}
                  type="button"
                  onClick={() => onSelectNode(m.is_owner ? 'owner' : colleagueNodeId(m.uid))}
                  className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2 text-left transition-colors hover:border-indigo-border hover:bg-indigo-soft/40"
                >
                  <span className="flex min-w-0 items-center gap-2">
                    {m.member_kind === 'agent' ? (
                      <RiRobot2Line className="size-3.5 text-indigo" aria-hidden="true" />
                    ) : (
                      <RiUserLine className="size-3.5 text-moss" aria-hidden="true" />
                    )}
                    <span className="truncate text-xs font-semibold text-foreground">{m.name}</span>
                  </span>
                  <StatusPill tone={m.member_kind === 'agent' ? 'indigo' : 'moss'} size="xs">
                    {m.is_owner ? 'Owner' : m.member_kind === 'agent' ? 'Agent' : '真人'}
                  </StatusPill>
                </button>
              ))}
            </div>
          )}
        </section>
      </DetailSheet>
    )
  }

  // 5. Slack Colleague Node Inspector
  if (selectedColleague) {
    const isAgent = selectedColleague.member_kind === 'agent'
    return (
      <DetailSheet
        open={open}
        onOpenChange={(v) => !v && onClose()}
        size="form"
        eyebrow={
          <>
            <span>Slack 协作成员</span>
            <span>·</span>
            <span className="font-mono">{selectedColleague.uid}</span>
          </>
        }
        title={selectedColleague.name}
        badges={
          <>
            <StatusPill tone={isAgent ? 'indigo' : 'moss'} size="xs">
              {isAgent ? (
                <RiRobot2Line className="size-2.5" aria-hidden="true" />
              ) : (
                <RiUserLine className="size-2.5" aria-hidden="true" />
              )}
              <span>{isAgent ? 'Agent 同事' : '真人同事'}</span>
            </StatusPill>
            {selectedColleague.followed && (
              <StatusPill tone="amber" size="xs">
                <RiStarFill className="size-2.5" aria-hidden="true" />
                <span>已关注</span>
              </StatusPill>
            )}
            {selectedColleague.dm_locked && (
              <StatusPill tone="amber" size="xs">
                <RiLock2Line className="size-2.5" aria-hidden="true" />
                <span>私信已锁定 · 仅群组协作</span>
              </StatusPill>
            )}
          </>
        }
      >
        <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <h3 className="m-0 text-xs font-semibold text-foreground">协作群组</h3>
          {selectedColleague.channels.length === 0 ? (
            <p className="m-0 text-xs text-muted-foreground">暂未绑定群组。</p>
          ) : (
            <div className="flex flex-wrap gap-1.5">
              {selectedColleague.channels.map((chName) => {
                const matchedCh = data.slack_channels.find((c) => c.name === chName)
                return matchedCh ? (
                  <button
                    key={chName}
                    type="button"
                    onClick={() => onSelectNode(channelNodeId(matchedCh.channel_id))}
                    className="inline-flex cursor-pointer items-center gap-1 rounded-full border border-indigo-border bg-indigo-soft px-2.5 py-1 text-xs font-medium text-indigo-ink transition-colors hover:bg-indigo hover:text-primary-foreground"
                  >
                    <RiHashtag className="size-3" aria-hidden="true" />
                    <span>{chName.replace(/^#/, '')}</span>
                  </button>
                ) : (
                  <span
                    key={chName}
                    className="inline-flex items-center gap-1 rounded-full border border-border bg-surface-stage px-2.5 py-1 text-xs text-muted-foreground"
                  >
                    {chName}
                  </span>
                )
              })}
            </div>
          )}
        </section>
      </DetailSheet>
    )
  }

  return (
    <DetailSheet open={false} onOpenChange={(v) => !v && onClose()} title="节点详情">
      <div />
    </DetailSheet>
  )
}
