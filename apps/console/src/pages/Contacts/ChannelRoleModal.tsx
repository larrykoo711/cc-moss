import {
  RiAddLine,
  RiCloseLine,
  RiDragMove2Line,
  RiErrorWarningLine,
  RiEyeLine,
  RiGroupLine,
  RiLock2Line,
  RiSearchLine,
  RiTeamLine,
  RiVipCrownFill,
} from '@remixicon/react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { useEffect, useMemo, useRef, useState, type DragEvent } from 'react'
import { MossTooltip, StatusPill, useComposedInput } from '../../components/larry-ui'
import type {
  ChannelMemberInfo,
  ChannelRolesInput,
  ContactChannel,
  ContactColleague,
} from '../../lib/types'
import { MemberAvatar, MemberProfileTooltip } from './MemberAvatar'

type DropZone = 'member' | 'reviewer' | 'pool'

export interface ChannelRoleModalProps {
  channel: ContactChannel | null
  colleagues: readonly ContactColleague[]
  ownerUid?: string | null
  open: boolean
  onOpenChange: (open: boolean) => void
  onSave: (channelId: string, payload: ChannelRolesInput) => Promise<void>
}

function buildFallbackMember(
  uid: string,
  colleaguesMap: ReadonlyMap<string, ContactColleague>,
): ChannelMemberInfo {
  const match = colleaguesMap.get(uid)
  if (match) {
    return {
      uid: match.uid,
      name: match.name,
      username: match.username ?? null,
      initials: match.initials,
      member_kind: match.member_kind === 'agent' ? 'agent' : 'human',
      is_owner: Boolean(match.is_owner),
      role: match.role,
      has_avatar: Boolean(match.has_avatar),
      avatar_url: match.avatar_url ?? null,
    }
  }
  const clean = uid.replace(/[^a-zA-Z0-9]/g, '').slice(-2).toUpperCase() || '??'
  return {
    uid,
    name: uid,
    username: null,
    initials: clean,
    member_kind: 'human',
    is_owner: false,
    role: '频道成员',
    has_avatar: false,
    avatar_url: null,
  }
}

export function ChannelRoleModal({
  channel,
  colleagues,
  ownerUid,
  open,
  onOpenChange,
  onSave,
}: Readonly<ChannelRoleModalProps>) {
  const [members, setMembers] = useState<string[]>([])
  const [reviewers, setReviewers] = useState<string[]>([])
  const [draggingUid, setDraggingUid] = useState<string | null>(null)
  const [activeDropZone, setActiveDropZone] = useState<DropZone | null>(null)
  const [saving, setSaving] = useState(false)
  const [poolQuery, setPoolQuery] = useState('')
  const contentRef = useRef<HTMLDivElement>(null)
  const poolSearch = useComposedInput(poolQuery, setPoolQuery, { debounceMs: 120 })

  const colleaguesMap = useMemo(() => {
    const map = new Map<string, ContactColleague>()
    for (const c of colleagues) map.set(c.uid, c)
    return map
  }, [colleagues])

  // Sync draft state whenever channel or open changes
  useEffect(() => {
    if (!open || !channel) return
    const initialMembers = Array.from(new Set(channel.role_members ?? []))
    const memberSet = new Set(initialMembers)
    const initialReviewers = Array.from(
      new Set((channel.role_reviewers ?? []).filter((uid) => !memberSet.has(uid))),
    )
    setMembers(initialMembers)
    setReviewers(initialReviewers)
    setDraggingUid(null)
    setActiveDropZone(null)
    setSaving(false)
    setPoolQuery('')
    poolSearch.clear()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, channel?.id])

  const ownerInfo = useMemo<ChannelMemberInfo | null>(() => {
    if (!channel) return null
    const fromChannel = (channel.channel_members ?? []).find(
      (m) => m.is_owner || (ownerUid && m.uid === ownerUid),
    )
    if (fromChannel) return fromChannel
    if (channel.owner_in_channel === false) return null
    const fromColleagues = colleagues.find((c) => c.is_owner || (ownerUid && c.uid === ownerUid))
    if (!fromColleagues) return null
    return buildFallbackMember(fromColleagues.uid, colleaguesMap)
  }, [channel, ownerUid, colleagues, colleaguesMap])

  const resolvedOwnerUid = ownerInfo?.uid ?? ownerUid ?? null

  const memberLookup = useMemo(() => {
    const map = new Map<string, ChannelMemberInfo>()
    for (const m of channel?.channel_members ?? []) {
      map.set(m.uid, m)
    }
    return map
  }, [channel?.channel_members])

  const resolveMember = (uid: string): ChannelMemberInfo =>
    memberLookup.get(uid) ?? buildFallbackMember(uid, colleaguesMap)

  const nonOwnerChannelMembers = useMemo(() => {
    if (!channel) return []
    const list = (channel.channel_members ?? []).filter(
      (m) => !m.is_owner && m.uid !== resolvedOwnerUid,
    )
    // Stable sort: humans first, then agents, alphabetically by name
    return [...list].sort((a, b) => {
      if (a.member_kind !== b.member_kind) {
        return a.member_kind === 'human' ? -1 : 1
      }
      return a.name.localeCompare(b.name, 'zh-Hans-CN')
    })
  }, [channel, resolvedOwnerUid])

  const memberSet = useMemo(() => new Set(members), [members])
  const reviewerSet = useMemo(() => new Set(reviewers), [reviewers])

  const unassignedMembers = useMemo(() => {
    const q = poolQuery.trim().toLowerCase()
    return nonOwnerChannelMembers.filter((m) => {
      if (memberSet.has(m.uid) || reviewerSet.has(m.uid)) return false
      if (!q) return true
      return [m.name, m.username ?? '', m.role].join(' ').toLowerCase().includes(q)
    })
  }, [nonOwnerChannelMembers, memberSet, reviewerSet, poolQuery])

  const totalUnassignedCount = useMemo(
    () => nonOwnerChannelMembers.filter((m) => !memberSet.has(m.uid) && !reviewerSet.has(m.uid)).length,
    [nonOwnerChannelMembers, memberSet, reviewerSet],
  )

  const isDirty = useMemo(() => {
    if (!channel) return false
    const origM = new Set(channel.role_members ?? [])
    const origR = new Set(channel.role_reviewers ?? [])
    if (origM.size !== members.length || origR.size !== reviewers.length) return true
    for (const uid of members) if (!origM.has(uid)) return true
    for (const uid of reviewers) if (!origR.has(uid)) return true
    return false
  }, [channel, members, reviewers])

  const moveUidToZone = (uid: string, target: DropZone) => {
    if (!uid || uid === resolvedOwnerUid) return
    if (target === 'member') {
      setReviewers((prev) => prev.filter((id) => id !== uid))
      setMembers((prev) => (prev.includes(uid) ? prev : [...prev, uid]))
    } else if (target === 'reviewer') {
      setMembers((prev) => prev.filter((id) => id !== uid))
      setReviewers((prev) => (prev.includes(uid) ? prev : [...prev, uid]))
    } else {
      setMembers((prev) => prev.filter((id) => id !== uid))
      setReviewers((prev) => prev.filter((id) => id !== uid))
    }
  }

  const handleDragStart = (e: DragEvent<HTMLElement>, uid: string) => {
    e.dataTransfer.setData('text/plain', uid)
    e.dataTransfer.effectAllowed = 'move'
    setDraggingUid(uid)
  }

  const handleDragEnd = () => {
    setDraggingUid(null)
    setActiveDropZone(null)
  }

  const handleZoneDragOver = (e: DragEvent<HTMLElement>, zone: DropZone) => {
    e.preventDefault()
    e.dataTransfer.dropEffect = 'move'
    if (activeDropZone !== zone) setActiveDropZone(zone)
  }

  const handleZoneDragLeave = (e: DragEvent<HTMLElement>, zone: DropZone) => {
    const next = e.relatedTarget as Node | null
    if (next && e.currentTarget.contains(next)) return
    if (activeDropZone === zone) setActiveDropZone(null)
  }

  const handleZoneDrop = (e: DragEvent<HTMLElement>, zone: DropZone) => {
    e.preventDefault()
    const uid = e.dataTransfer.getData('text/plain') || draggingUid
    if (uid) {
      moveUidToZone(uid, zone)
    }
    setDraggingUid(null)
    setActiveDropZone(null)
  }

  const handleSubmit = async () => {
    if (!channel || saving) return
    setSaving(true)
    try {
      await onSave(channel.id, { members, reviewers })
      onOpenChange(false)
    } finally {
      setSaving(false)
    }
  }

  if (!channel) return null

  const ownerMissing = channel.owner_in_channel === false

  return (
    <DialogPrimitive.Root open={open} onOpenChange={onOpenChange}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay
          data-slot="channel-role-modal-overlay"
          className="larry-overlay-backdrop fixed inset-0 z-50 bg-[var(--mask-bg)] backdrop-blur-[4px]"
        />
        <DialogPrimitive.Content
          ref={contentRef}
          tabIndex={-1}
          onOpenAutoFocus={(e) => {
            e.preventDefault()
            contentRef.current?.focus({ preventScroll: true })
          }}
          data-slot="channel-role-modal"
          className="fixed top-1/2 left-1/2 z-50 flex max-h-[88dvh] w-[min(94vw,760px)] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-[var(--r-panel)] border border-border-control bg-card text-foreground shadow-[var(--shadow-md)] outline-none"
        >
          {/* Modal Header */}
          <div className="flex shrink-0 items-start justify-between gap-3 border-b border-border bg-card px-5 py-4">
            <div className="min-w-0 flex-1 space-y-1">
              <div className="flex flex-wrap items-center gap-2">
                <DialogPrimitive.Title className="font-brand flex min-w-0 items-center gap-1.5 text-[16px] leading-snug font-semibold tracking-[-0.02em] text-foreground">
                  <span className="truncate">{channel.name}</span>
                  {channel.is_private && (
                    <RiLock2Line
                      className="size-3.5 shrink-0 text-muted-foreground"
                      aria-hidden="true"
                    />
                  )}
                </DialogPrimitive.Title>
                <span className="text-xs font-medium text-muted-foreground">· 频道对话权限配置</span>
              </div>
              <DialogPrimitive.Description className="m-0 text-xs leading-relaxed text-muted-foreground">
                Owner 默认主控，未分配成员保持静默。
              </DialogPrimitive.Description>
            </div>

            <div className="flex shrink-0 items-center gap-2">
              {ownerMissing ? (
                <StatusPill tone="amber" size="xs">
                  <RiErrorWarningLine className="size-3" aria-hidden="true" />
                  <span>Owner 未在群</span>
                </StatusPill>
              ) : ownerInfo ? (
                <MemberProfileTooltip member={ownerInfo} caption="Owner · 频道默认主控者" side="bottom">
                  <div className="inline-flex items-center gap-1.5 rounded-full border border-primary-border/70 bg-primary-soft/75 py-0.5 pr-2.5 pl-1">
                    <MemberAvatar member={ownerInfo} size="xs" showKindBadge={false} />
                    <RiVipCrownFill className="size-3 text-primary" aria-hidden="true" />
                    <span className="max-w-[96px] truncate text-xs font-semibold text-primary-ink">
                      {ownerInfo.name}
                    </span>
                  </div>
                </MemberProfileTooltip>
              ) : null}

              <DialogPrimitive.Close asChild>
                <button
                  type="button"
                  aria-label="关闭弹窗"
                  className="inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                >
                  <RiCloseLine className="size-4" aria-hidden="true" />
                </button>
              </DialogPrimitive.Close>
            </div>
          </div>

          {/* Modal Body — Strictly 3 Zones */}
          <div className="scrollbar-slim flex-1 space-y-4 overflow-y-auto overscroll-contain bg-background/50 p-5">
            {/* Top Row: 2 Equal Side-by-Side Drop Zones */}
            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              {/* Zone 1: Member Collaborators */}
              <section
                data-slot="role-dropzone-member"
                data-drop-active={activeDropZone === 'member' ? 'true' : undefined}
                onDragOver={(e) => handleZoneDragOver(e, 'member')}
                onDragLeave={(e) => handleZoneDragLeave(e, 'member')}
                onDrop={(e) => handleZoneDrop(e, 'member')}
                className={[
                  'flex min-h-[168px] flex-col rounded-[var(--r-card)] border p-3.5 transition-[border-color,background-color,box-shadow] duration-150',
                  activeDropZone === 'member'
                    ? 'border-moss bg-moss-soft/85 ring-2 ring-moss/35'
                    : 'border-moss-border/75 bg-card shadow-[var(--shadow-sm)]',
                ].join(' ')}
              >
                <div className="mb-2.5 flex items-start justify-between gap-2">
                  <div className="min-w-0 space-y-0.5">
                    <div className="flex items-center gap-1.5">
                      <span className="inline-flex size-5 items-center justify-center rounded-[var(--r-micro)] bg-moss-soft text-moss-ink">
                        <RiTeamLine className="size-3.5" aria-hidden="true" />
                      </span>
                      <span className="text-[13px] font-semibold text-foreground">
                        Member · 协作者
                      </span>
                    </div>
                    <p className="m-0 text-xs leading-snug text-muted-foreground">
                      协作处理业务事项
                    </p>
                  </div>
                  <StatusPill tone="moss" size="xs" mono>
                    {members.length}
                  </StatusPill>
                </div>

                {members.length === 0 ? (
                  <div
                    className={[
                      'flex flex-1 flex-col items-center justify-center rounded-[var(--r-control)] border border-dashed px-3 py-5 text-center transition-colors',
                      activeDropZone === 'member'
                        ? 'border-moss bg-moss-soft/60 text-moss-ink'
                        : 'border-moss-border/60 bg-moss-soft/20 text-muted-foreground',
                    ].join(' ')}
                  >
                    <RiDragMove2Line className="mb-1 size-4 opacity-70" aria-hidden="true" />
                    <span className="text-xs">拖拽下方成员头像至此</span>
                  </div>
                ) : (
                  <div className="flex flex-1 flex-wrap content-start gap-2 pt-0.5">
                    {members.map((uid) => {
                      const info = resolveMember(uid)
                      const isDraggingThis = draggingUid === uid
                      return (
                        <div
                          key={uid}
                          draggable
                          onDragStart={(e) => handleDragStart(e, uid)}
                          onDragEnd={handleDragEnd}
                          data-slot="role-assigned-chip"
                          className={[
                            'group relative inline-flex cursor-grab items-center gap-1.5 rounded-full border border-moss-border/75 bg-moss-soft/55 py-1 pr-2 pl-1 transition-[opacity,border-color,background-color] duration-150 hover:border-moss hover:bg-moss-soft active:cursor-grabbing',
                            isDraggingThis && 'opacity-45',
                          ]
                            .filter(Boolean)
                            .join(' ')}
                        >
                          <MemberProfileTooltip
                            member={info}
                            caption="当前角色：Member · 协作者"
                            disabled={draggingUid !== null}
                          >
                            <span className="inline-flex items-center gap-1.5">
                              <MemberAvatar member={info} size="xs" />
                              <span className="max-w-[92px] truncate text-xs font-medium text-foreground">
                                {info.name}
                              </span>
                            </span>
                          </MemberProfileTooltip>
                          <MossTooltip content={`移出 Member (${info.name})`} disabled={draggingUid !== null}>
                            <button
                              type="button"
                              aria-label={`将 ${info.name} 移出 Member`}
                              onClick={() => moveUidToZone(uid, 'pool')}
                              className="inline-flex size-4.5 shrink-0 cursor-pointer items-center justify-center rounded-full text-moss-ink/70 opacity-65 transition-[opacity,background-color,color] delay-0 duration-150 group-hover:opacity-100 group-hover:delay-[120ms] hover:bg-card hover:text-foreground focus-visible:opacity-100"
                            >
                              <RiCloseLine className="size-3" aria-hidden="true" />
                            </button>
                          </MossTooltip>
                        </div>
                      )
                    })}
                  </div>
                )}
              </section>

              {/* Zone 2: Reviewer Read-Only */}
              <section
                data-slot="role-dropzone-reviewer"
                data-drop-active={activeDropZone === 'reviewer' ? 'true' : undefined}
                onDragOver={(e) => handleZoneDragOver(e, 'reviewer')}
                onDragLeave={(e) => handleZoneDragLeave(e, 'reviewer')}
                onDrop={(e) => handleZoneDrop(e, 'reviewer')}
                className={[
                  'flex min-h-[168px] flex-col rounded-[var(--r-card)] border p-3.5 transition-[border-color,background-color,box-shadow] duration-150',
                  activeDropZone === 'reviewer'
                    ? 'border-indigo bg-indigo-soft/85 ring-2 ring-indigo/35'
                    : 'border-indigo-border/75 bg-card shadow-[var(--shadow-sm)]',
                ].join(' ')}
              >
                <div className="mb-2.5 flex items-start justify-between gap-2">
                  <div className="min-w-0 space-y-0.5">
                    <div className="flex items-center gap-1.5">
                      <span className="inline-flex size-5 items-center justify-center rounded-[var(--r-micro)] bg-indigo-soft text-indigo-ink">
                        <RiEyeLine className="size-3.5" aria-hidden="true" />
                      </span>
                      <span className="text-[13px] font-semibold text-foreground">
                        Reviewer · 只读查阅
                      </span>
                    </div>
                    <p className="m-0 text-xs leading-snug text-muted-foreground">
                      仅查阅，不修改
                    </p>
                  </div>
                  <StatusPill tone="indigo" size="xs" mono>
                    {reviewers.length}
                  </StatusPill>
                </div>

                {reviewers.length === 0 ? (
                  <div
                    className={[
                      'flex flex-1 flex-col items-center justify-center rounded-[var(--r-control)] border border-dashed px-3 py-5 text-center transition-colors',
                      activeDropZone === 'reviewer'
                        ? 'border-indigo bg-indigo-soft/60 text-indigo-ink'
                        : 'border-indigo-border/60 bg-indigo-soft/20 text-muted-foreground',
                    ].join(' ')}
                  >
                    <RiDragMove2Line className="mb-1 size-4 opacity-70" aria-hidden="true" />
                    <span className="text-xs">拖拽下方成员头像至此</span>
                  </div>
                ) : (
                  <div className="flex flex-1 flex-wrap content-start gap-2 pt-0.5">
                    {reviewers.map((uid) => {
                      const info = resolveMember(uid)
                      const isDraggingThis = draggingUid === uid
                      return (
                        <div
                          key={uid}
                          draggable
                          onDragStart={(e) => handleDragStart(e, uid)}
                          onDragEnd={handleDragEnd}
                          data-slot="role-assigned-chip"
                          className={[
                            'group relative inline-flex cursor-grab items-center gap-1.5 rounded-full border border-indigo-border/75 bg-indigo-soft/55 py-1 pr-2 pl-1 transition-[opacity,border-color,background-color] duration-150 hover:border-indigo hover:bg-indigo-soft active:cursor-grabbing',
                            isDraggingThis && 'opacity-45',
                          ]
                            .filter(Boolean)
                            .join(' ')}
                        >
                          <MemberProfileTooltip
                            member={info}
                            caption="当前角色：Reviewer · 只读查阅"
                            disabled={draggingUid !== null}
                          >
                            <span className="inline-flex items-center gap-1.5">
                              <MemberAvatar member={info} size="xs" />
                              <span className="max-w-[92px] truncate text-xs font-medium text-foreground">
                                {info.name}
                              </span>
                            </span>
                          </MemberProfileTooltip>
                          <MossTooltip content={`移出 Reviewer (${info.name})`} disabled={draggingUid !== null}>
                            <button
                              type="button"
                              aria-label={`将 ${info.name} 移出 Reviewer`}
                              onClick={() => moveUidToZone(uid, 'pool')}
                              className="inline-flex size-4.5 shrink-0 cursor-pointer items-center justify-center rounded-full text-indigo-ink/70 opacity-65 transition-[opacity,background-color,color] delay-0 duration-150 group-hover:opacity-100 group-hover:delay-[120ms] hover:bg-card hover:text-foreground focus-visible:opacity-100"
                            >
                              <RiCloseLine className="size-3" aria-hidden="true" />
                            </button>
                          </MossTooltip>
                        </div>
                      )
                    })}
                  </div>
                )}
              </section>
            </div>

            {/* Bottom Zone: All Unassigned Channel Members */}
            <section
              data-slot="role-dropzone-pool"
              data-drop-active={activeDropZone === 'pool' ? 'true' : undefined}
              onDragOver={(e) => handleZoneDragOver(e, 'pool')}
              onDragLeave={(e) => handleZoneDragLeave(e, 'pool')}
              onDrop={(e) => handleZoneDrop(e, 'pool')}
              className={[
                'rounded-[var(--r-card)] border p-3.5 transition-[border-color,background-color,box-shadow] duration-150',
                activeDropZone === 'pool'
                  ? 'border-primary bg-primary-soft/45 ring-2 ring-primary/25'
                  : 'border-border bg-card shadow-[var(--shadow-sm)]',
              ].join(' ')}
            >
              <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <span className="inline-flex size-5 items-center justify-center rounded-[var(--r-micro)] bg-muted text-muted-foreground">
                    <RiGroupLine className="size-3.5" aria-hidden="true" />
                  </span>
                  <span className="text-[13px] font-semibold text-foreground">频道全部成员</span>
                  <span className="rounded-full bg-muted px-2 py-0.5 font-mono text-xs text-muted-foreground tabular-nums">
                    待分配 {totalUnassignedCount} / {nonOwnerChannelMembers.length}
                  </span>
                </div>

                {nonOwnerChannelMembers.length > 12 ? (
                  <div
                    data-focus-shell=""
                    className="flex h-7.5 w-48 items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border-control bg-input-surface px-2"
                  >
                    <RiSearchLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                    <input
                      data-plain-input=""
                      type="search"
                      aria-label="筛选频道成员"
                      placeholder="筛选成员…"
                      {...poolSearch.inputProps}
                      className="w-full bg-transparent text-xs text-foreground outline-none placeholder:text-muted-foreground"
                    />
                  </div>
                ) : (
                  <span className="text-xs text-muted-foreground">
                    拖到上方授权，拖回取消
                  </span>
                )}
              </div>

              {nonOwnerChannelMembers.length === 0 ? (
                <div className="rounded-[var(--r-control)] border border-dashed border-border-control bg-surface-stage/50 px-4 py-6 text-center text-xs text-muted-foreground">
                  暂无其他频道成员，等待 Slack 频道成员同步或邀请同事加入该频道
                </div>
              ) : unassignedMembers.length === 0 ? (
                <div className="rounded-[var(--r-control)] border border-dashed border-border bg-surface-stage/40 px-4 py-5 text-center text-xs text-muted-foreground">
                  {poolQuery.trim()
                    ? '没有匹配的待分配成员'
                    : '频道内其他成员均已分配角色 · 拖回此处可移出角色'}
                </div>
              ) : (
                <div className="grid grid-cols-3 gap-2 sm:grid-cols-4 md:grid-cols-6">
                  {unassignedMembers.map((member, idx) => {
                    const isDraggingThis = draggingUid === member.uid
                    return (
                      <div
                        key={member.uid}
                        draggable
                        onDragStart={(e) => handleDragStart(e, member.uid)}
                        onDragEnd={handleDragEnd}
                        data-slot="role-pool-member"
                        className={[
                          'group relative flex cursor-grab flex-col items-center gap-1.5 rounded-[var(--r-control)] border border-border/80 bg-surface-stage/45 px-2 py-2.5 text-center transition-[border-color,background-color,opacity,transform] duration-150 hover:border-primary-border hover:bg-card active:cursor-grabbing',
                          isDraggingThis && 'scale-95 opacity-45',
                        ]
                          .filter(Boolean)
                          .join(' ')}
                      >
                        <MemberProfileTooltip
                          member={member}
                          caption="未分配 · 频道内默认静默"
                          disabled={draggingUid !== null}
                        >
                          <span className="flex flex-col items-center gap-1.5">
                            <MemberAvatar member={member} size="md" idx={idx} />
                            <span className="w-full max-w-[88px] truncate text-xs font-medium text-foreground">
                              {member.name}
                            </span>
                          </span>
                        </MemberProfileTooltip>

                        {/* Hover / Focus / Touch quick-assign fallback buttons */}
                        <div className="flex items-center gap-1 opacity-0 transition-opacity delay-0 duration-150 group-focus-within:opacity-100 group-hover:opacity-100 group-hover:delay-[120ms] [@media(hover:none)]:opacity-100">
                          <MossTooltip content={`设为 Member (${member.name})`} disabled={draggingUid !== null}>
                            <button
                              type="button"
                              aria-label={`将 ${member.name} 设为 Member`}
                              onClick={() => moveUidToZone(member.uid, 'member')}
                              className="inline-flex h-6 cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] border border-moss-border bg-moss-soft px-2 font-mono text-xs font-semibold text-moss-ink transition-[background-color,color,transform] duration-150 hover:bg-moss hover:text-primary-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                            >
                              <RiAddLine className="size-3" aria-hidden="true" />
                              <span>M</span>
                            </button>
                          </MossTooltip>
                          <MossTooltip content={`设为 Reviewer (${member.name})`} disabled={draggingUid !== null}>
                            <button
                              type="button"
                              aria-label={`将 ${member.name} 设为 Reviewer`}
                              onClick={() => moveUidToZone(member.uid, 'reviewer')}
                              className="inline-flex h-6 cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] border border-indigo-border bg-indigo-soft px-2 font-mono text-xs font-semibold text-indigo-ink transition-[background-color,color,transform] duration-150 hover:bg-indigo hover:text-primary-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                            >
                              <RiAddLine className="size-3" aria-hidden="true" />
                              <span>R</span>
                            </button>
                          </MossTooltip>
                        </div>
                      </div>
                    )
                  })}
                </div>
              )}
            </section>
          </div>

          {/* Modal Footer */}
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-t border-border bg-card px-5 py-3.5">
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              <span className="font-mono tabular-nums">
                Member <strong className="font-semibold text-moss-ink">{members.length}</strong> 人 ·
                Reviewer <strong className="font-semibold text-indigo-ink">{reviewers.length}</strong> 人
              </span>
              {isDirty && (
                <span className="rounded-full bg-amber-soft px-2 py-0.5 text-xs font-medium text-amber-ink">
                  未保存
                </span>
              )}
            </div>

            <div className="flex items-center gap-2">
              <DialogPrimitive.Close asChild>
                <button
                  type="button"
                  disabled={saving}
                  className="inline-flex h-8.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border-control bg-card px-3.5 text-xs font-medium text-foreground transition-[background-color,transform] duration-150 hover:bg-surface-stage enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
                >
                  取消
                </button>
              </DialogPrimitive.Close>
              <button
                type="button"
                disabled={saving}
                onClick={() => void handleSubmit()}
                className="inline-flex h-8.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] bg-primary px-4 text-xs font-semibold text-primary-foreground shadow-2xs transition-[background-color,transform] duration-150 hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55"
              >
                {saving ? '保存中…' : '保存配置'}
              </button>
            </div>
          </div>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  )
}
