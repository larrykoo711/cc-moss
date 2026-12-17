import {
  RiAddLine,
  RiCheckLine,
  RiCloseLine,
  RiErrorWarningLine,
  RiEyeLine,
  RiEyeOffLine,
  RiGroupLine,
  RiHashtag,
  RiIdCardLine,
  RiLock2Line,
  RiPriceTag3Line,
  RiRefreshLine,
  RiShieldCheckLine,
  RiSlackLine,
  RiStarFill,
  RiStarLine,
  RiTeamLine,
  RiTimeLine,
  RiTranslate2,
  RiVipCrownFill,
} from '@remixicon/react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { useEffect, useMemo, useRef, useState } from 'react'
import { MossTooltip, StatusPill } from '../../components/larry-ui'
import { api } from '../../lib/api'
import { copyToClipboard, copyWithToast } from '../../lib/clipboard'
import { cn } from '../../lib/cn'
import { formatRelativeTime } from '../../lib/format'
import { notify } from '../../lib/notify'
import type {
  ChannelMemberInfo,
  ChannelRolesInput,
  ContactColleague,
  ContactsResponse,
} from '../../lib/types'
import { isOneOf } from '../../lib/usePersistedState'
import { ChannelRoleModal } from './ChannelRoleModal'
import {
  ContactProfileDrawer,
  computeLiveLocalTime,
  formatLanguageLabel,
  formatLocalPeriodMeta,
  formatMbtiConfidenceLabel,
  formatPresenceMeta,
  isInferredMbti,
} from './ContactProfileDrawer'
import { getMbtiMeta } from './mbtiCatalog'
import { MemberAvatar, MemberProfileTooltip } from './MemberAvatar'

export type ContactsTab = 'colleagues' | 'channels'
export type ContactsKindFilter = 'all' | 'human' | 'agent'

export const isContactsTab = isOneOf<ContactsTab>(['colleagues', 'channels'])
export const isContactsKindFilter = isOneOf<ContactsKindFilter>(['all', 'human', 'agent'])

function formatPrimaryChannel(channel: string | null | undefined): string | null {
  const trimmed = (channel ?? '').trim()
  if (!trimmed || trimmed === '-' || trimmed === '—') return null
  return trimmed
}

function formatLastSeen(raw: string): string {
  return formatRelativeTime(raw, {
    style: 'compact',
    emptyFallback: '—',
    fallbackAfterDays: 1,
    fallbackFormat: 'timestamp',
  })
}

function resolveChannelMember(
  uid: string,
  channelMembersMap: ReadonlyMap<string, ChannelMemberInfo>,
  colleaguesMap: ReadonlyMap<string, ContactColleague>,
): ChannelMemberInfo {
  const direct = channelMembersMap.get(uid)
  if (direct) return direct
  const col = colleaguesMap.get(uid)
  if (col) {
    return {
      uid: col.uid,
      name: col.name,
      username: col.username ?? null,
      initials: col.initials,
      member_kind: col.member_kind === 'agent' ? 'agent' : 'human',
      is_owner: Boolean(col.is_owner),
      role: col.role,
      has_avatar: Boolean(col.has_avatar),
      avatar_url: col.avatar_url ?? null,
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

export interface ContactsDirectoryViewProps {
  tab: ContactsTab
  botName?: string
  data: ContactsResponse | null
  loading: boolean
  error: string | null
  kindFilter: ContactsKindFilter
  followedOnly?: boolean
  joinedOnly?: boolean
  query: string
  onReload: (options?: { manual?: boolean }) => Promise<void>
  onResetFilters: () => void
  onToggleFollow?: (person: ContactColleague, nextFollowed: boolean) => Promise<void> | void
  onSaveChannelRoles?: (channelId: string, payload: ChannelRolesInput) => Promise<void>
  followingUids?: ReadonlySet<string>
  sealEpoch?: number
}

/**
 * Redesigned Contacts & Channels directory view used by TeamPage (Tabs 2 & 3).
 */
export function ContactsDirectoryView({
  tab,
  botName = 'Moss',
  data,
  loading,
  error,
  kindFilter,
  followedOnly = false,
  joinedOnly = true,
  query,
  onReload,
  onResetFilters,
  onToggleFollow,
  onSaveChannelRoles,
  followingUids,
  sealEpoch = 0,
}: Readonly<ContactsDirectoryViewProps>) {
  const [copiedUid, setCopiedUid] = useState<string | null>(null)
  const [noteModalPerson, setNoteModalPerson] = useState<ContactColleague | null>(null)
  const [revealedNotes, setRevealedNotes] = useState<Record<string, string>>({})
  const [revealingUids, setRevealingUids] = useState<Set<string>>(() => new Set())
  const [roleModalChannelId, setRoleModalChannelId] = useState<string | null>(null)
  const [editingProfileUid, setEditingProfileUid] = useState<string | null>(null)
  const [profileOverrides, setProfileOverrides] = useState<Record<string, ContactColleague>>({})
  const [clockNowMs, setClockNowMs] = useState(() => Date.now())

  const mountedRef = useRef(true)
  const sealEpochRef = useRef(sealEpoch)
  const copyTimerRef = useRef<number | null>(null)
  const noteModalContentRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      if (copyTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(copyTimerRef.current)
      }
    }
  }, [])

  useEffect(() => {
    if (sealEpochRef.current !== sealEpoch) {
      sealEpochRef.current = sealEpoch
      setRevealedNotes({})
      setNoteModalPerson(null)
    }
  }, [sealEpoch])

  useEffect(() => {
    if (!data) return
    setProfileOverrides({})
    const validUids = new Set(
      data.colleagues.filter((c) => c.has_private_notes).map((c) => c.uid),
    )
    setRevealedNotes((prev) => {
      const keys = Object.keys(prev)
      if (keys.every((k) => validUids.has(k))) return prev
      const next: Record<string, string> = {}
      for (const k of keys) {
        if (validUids.has(k)) next[k] = prev[k]!
      }
      return next
    })
  }, [data])

  useEffect(() => {
    if (tab !== 'colleagues' || typeof window === 'undefined') return
    setClockNowMs(Date.now())
    const timer = window.setInterval(() => {
      setClockNowMs(Date.now())
    }, 30_000)
    return () => window.clearInterval(timer)
  }, [tab])

  const colleagues = useMemo(() => {
    const raw = data?.colleagues ?? []
    if (Object.keys(profileOverrides).length === 0) return raw
    return raw.map((item) => profileOverrides[item.uid] ?? item)
  }, [data?.colleagues, profileOverrides])
  const channels = useMemo(() => data?.channels ?? [], [data?.channels])

  const colleaguesMap = useMemo(() => {
    const map = new Map<string, ContactColleague>()
    for (const c of colleagues) map.set(c.uid, c)
    return map
  }, [colleagues])

  const globalOwner = useMemo<ChannelMemberInfo | null>(() => {
    const match = colleagues.find(
      (c) => c.is_owner || (data?.owner_uid && c.uid === data.owner_uid),
    )
    if (!match) return null
    return {
      uid: match.uid,
      name: match.name,
      username: match.username ?? null,
      initials: match.initials,
      member_kind: match.member_kind === 'agent' ? 'agent' : 'human',
      is_owner: true,
      role: match.role,
      has_avatar: Boolean(match.has_avatar),
      avatar_url: match.avatar_url ?? null,
    }
  }, [colleagues, data?.owner_uid])

  const filteredColleagues = useMemo(() => {
    const q = query.trim().toLowerCase()
    return colleagues.filter((p) => {
      if (followedOnly && (p.is_owner || !p.followed)) return false
      const kind = p.member_kind === 'agent' ? 'agent' : 'human'
      if (kindFilter !== 'all' && kind !== kindFilter) return false
      if (!q) return true
      return [
        p.name,
        p.username ?? '',
        p.uid,
        p.slack_team ?? '',
        p.role,
        p.primary_channel,
        p.public_summary,
        p.language ?? '',
        p.timezone ?? '',
        p.mbti ?? '',
        p.status_text ?? '',
        ...(p.tags ?? []),
        kind === 'agent' ? 'agent 机器人' : 'human 真人',
      ]
        .join(' ')
        .toLowerCase()
        .includes(q)
    })
  }, [colleagues, kindFilter, followedOnly, query])

  const filteredChannels = useMemo(() => {
    const q = query.trim().toLowerCase()
    return channels.filter((c) => {
      if (joinedOnly && c.is_member === false) return false
      if (!q) return true
      const memberNames = (c.channel_members ?? []).map((m) => m.name).join(' ')
      return [c.name, c.topic, c.purpose, c.role_mask, memberNames]
        .join(' ')
        .toLowerCase()
        .includes(q)
    })
  }, [channels, joinedOnly, query])

  const activeRoleModalChannel = useMemo(
    () => (roleModalChannelId ? channels.find((c) => c.id === roleModalChannelId) ?? null : null),
    [channels, roleModalChannelId],
  )

  const activeProfilePerson = useMemo(
    () => (editingProfileUid ? colleagues.find((c) => c.uid === editingProfileUid) ?? null : null),
    [colleagues, editingProfileUid],
  )

  const handleProfileSaved = (updated: ContactColleague) => {
    setProfileOverrides((prev) => ({
      ...prev,
      [updated.uid]: updated,
    }))
    void onReload({ manual: false })
  }

  const handleCopyUserId = (person: ContactColleague) => {
    void copyToClipboard(person.uid).then((ok) => {
      if (!ok) {
        notify.error('复制失败', { description: '请检查浏览器剪贴板权限' })
        return
      }
      setCopiedUid(person.uid)
      if (copyTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(copyTimerRef.current)
      }
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedUid((curr) => (curr === person.uid ? null : curr))
      }, 1600)
      notify.copied(`${person.name} 的 User ID`, person.uid)
    })
  }

  const handleCopyHandle = (person: ContactColleague) => {
    if (!person.username) return
    void copyWithToast(`@${person.username}`, `@${person.username}`)
  }

  const handleOpenPrivateNotes = async (person: ContactColleague) => {
    setNoteModalPerson(person)
    if (Object.prototype.hasOwnProperty.call(revealedNotes, person.uid)) return

    const startEpoch = sealEpochRef.current
    setRevealingUids((prev) => {
      if (prev.has(person.uid)) return prev
      const next = new Set(prev)
      next.add(person.uid)
      return next
    })
    try {
      const res = await api.revealContactNotes(person.uid)
      if (!mountedRef.current || sealEpochRef.current !== startEpoch) return
      setRevealedNotes((prev) => ({
        ...prev,
        [person.uid]: res.private_notes || '（该同事暂未记录具体私密备注）',
      }))
      notify.success(`已拆封 ${person.name} 的私密备注`, {
        description: '本次查看记录已写入 audit.jsonl',
      })
    } catch (err) {
      if (!mountedRef.current) return
      notify.error('拆封私密备注失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
    } finally {
      if (mountedRef.current) {
        setRevealingUids((prev) => {
          if (!prev.has(person.uid)) return prev
          const next = new Set(prev)
          next.delete(person.uid)
          return next
        })
      }
    }
  }

  const handleResealNotes = (person: ContactColleague) => {
    setRevealedNotes((prev) => {
      const next = { ...prev }
      delete next[person.uid]
      return next
    })
    setNoteModalPerson(null)
    notify.info(`已重新封存 ${person.name} 的私密备注`)
  }

  const handleSaveRolesInternal = async (channelId: string, payload: ChannelRolesInput) => {
    if (onSaveChannelRoles) {
      await onSaveChannelRoles(channelId, payload)
      return
    }
    await api.setChannelRoles(channelId, payload)
    await onReload({ manual: false })
  }

  if (error && !data) {
    return (
      <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-5 text-xs text-crimson-ink">
        <div className="font-semibold">通讯名片加载失败</div>
        <p className="mt-1 opacity-90">{error}</p>
        <button
          type="button"
          onClick={() => void onReload({ manual: true })}
          className="mt-3 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-3 py-1.5 font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重试</span>
        </button>
      </div>
    )
  }

  if (loading && !data) {
    return (
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
        {Array.from({ length: 8 }).map((_, i) => (
          <div key={i} className="larry-shimmer h-32 rounded-[var(--r-card)]" />
        ))}
      </div>
    )
  }

  const slackDisconnected = data?.slack_enabled === false

  const renderColleaguesTab = () => {
    if (filteredColleagues.length === 0) {
      const canReset = kindFilter !== 'all' || followedOnly || query.trim() !== ''
      return (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--dl-card-shadow)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink">
            {slackDisconnected ? (
              <RiSlackLine className="size-5" aria-hidden="true" />
            ) : (
              <RiTeamLine className="size-5" aria-hidden="true" />
            )}
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">
            {slackDisconnected && colleagues.length === 0
              ? '尚未接入 Slack'
              : colleagues.length === 0
                ? '暂无同事名片'
                : '没有匹配的同事'}
          </h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            {slackDisconnected && colleagues.length === 0
              ? '请先在桌面端 cc-moss › 设置 › Slack 完成连接，接入后将自动同步同事名片、头像与身份。'
              : colleagues.length === 0
                ? '待 Slack 互动后自动同步归档同事名片。'
                : '可尝试清空搜索词或切换筛选条件。'}
          </p>
          {canReset && (
            <MossTooltip content="重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={onResetFilters}
                className="mt-4 inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>
      )
    }

    return (
      <div
        data-slot="contacts-colleagues-wall"
        className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4"
      >
        {filteredColleagues.map((person, idx) => {
          const isAgent = person.member_kind === 'agent'
          const isFollowed = !person.is_owner && Boolean(person.followed)
          const isTogglingFollow = followingUids?.has(person.uid) ?? false
          const isCopied = copiedUid === person.uid
          const primaryChannel = formatPrimaryChannel(person.primary_channel)
          const cleanRole = person.role?.trim()
          const subtitle =
            (cleanRole && cleanRole !== '团队成员' ? cleanRole : null) ||
            person.public_summary?.trim() ||
            (isAgent ? 'Slack 协作 Agent' : '工作区成员')
          const presenceMeta = formatPresenceMeta(person.presence)
          const statusLine = [person.status_emoji, person.status_text].filter(Boolean).join(' ')
          const presenceTooltip = statusLine
            ? `Slack 状态：${presenceMeta.label} · ${statusLine}`
            : `Slack 状态：${presenceMeta.label}`
          const langLabel = formatLanguageLabel(person.language)
          const localTime =
            computeLiveLocalTime(person.tz_offset_secs, person.timezone, clockNowMs) ??
            person.local_time ??
            null
          const periodMeta = localTime ? formatLocalPeriodMeta(localTime.period) : null
          const PeriodIcon = periodMeta?.icon ?? null
          const mbtiInferred = isInferredMbti(person.mbti_confidence)
          const mbtiMeta = person.mbti ? getMbtiMeta(person.mbti) : null
          const MbtiIcon = mbtiMeta?.icon ?? null
          const mbtiTooltip = person.mbti
            ? [
                `MBTI ${person.mbti}${mbtiMeta ? ` · ${mbtiMeta.archetype}` : ''}（${formatMbtiConfidenceLabel(person.mbti_confidence)}）`,
                mbtiMeta?.trait,
                person.mbti_notes?.trim(),
              ]
                .filter(Boolean)
                .join(' · ')
            : ''
          const customTags = person.tags ?? []
          const visibleTags = customTags.slice(0, 3)
          const overflowTags = customTags.slice(3)

          return (
            <article
              key={person.uid}
              data-slot="colleague-card"
              data-owner={person.is_owner ? 'true' : undefined}
              data-followed={isFollowed ? 'true' : undefined}
              data-member-kind={isAgent ? 'agent' : 'human'}
              data-presence={person.presence ?? 'unknown'}
              className={cn(
                'group relative flex flex-col gap-3 rounded-[var(--r-card)] border bg-card p-4 shadow-[var(--dl-card-shadow)] transition-[border-color,box-shadow] duration-150 hover:border-primary-border/85 hover:shadow-[var(--dl-card-hover-shadow)]',
                person.is_owner
                  ? 'border-primary-border/70'
                  : isFollowed
                    ? 'border-amber-border/70'
                    : 'border-border/85',
              )}
            >
              {/* Main Identity Row */}
              <div className="flex items-start justify-between gap-2.5">
                <div className="flex min-w-0 flex-1 items-center gap-3">
                  <MossTooltip content={presenceTooltip}>
                    <span className="relative inline-flex shrink-0">
                      <MemberAvatar
                        member={person}
                        size="md"
                        idx={idx}
                        ringClassName={
                          person.is_owner
                            ? 'ring-2 ring-primary/45 ring-offset-1 ring-offset-card'
                            : undefined
                        }
                      />
                      <span
                        data-slot="colleague-presence-dot"
                        data-presence={person.presence ?? 'unknown'}
                        aria-label={presenceTooltip}
                        className={cn(
                          'pointer-events-none absolute -top-0.5 -right-0.5 size-2.5 rounded-full ring-2',
                          presenceMeta.dotClass,
                        )}
                      />
                    </span>
                  </MossTooltip>

                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-[14px] leading-snug font-semibold tracking-[-0.01em] text-foreground">
                        {person.name}
                      </span>
                    </div>

                    <div className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[11px] leading-tight text-muted-foreground">
                      {person.username ? (
                        <MossTooltip content={`点击复制 @${person.username}`}>
                          <button
                            type="button"
                            onClick={() => handleCopyHandle(person)}
                            className="inline-flex max-w-[120px] shrink-0 cursor-pointer items-center truncate rounded-[var(--r-micro)] font-mono text-[11px] text-muted-foreground transition-colors hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                          >
                            <span className="truncate">@{person.username}</span>
                          </button>
                        </MossTooltip>
                      ) : null}
                      {person.username && (
                        <span aria-hidden="true" className="opacity-35">
                          ·
                        </span>
                      )}
                      <span className="truncate text-[11.5px] text-muted-foreground">
                        {subtitle}
                      </span>
                    </div>
                  </div>
                </div>

                {/* Top-Right Micro-Action Cluster */}
                <div className="flex shrink-0 items-center gap-1">
                  <MossTooltip content="编辑同事画像、时区与标签">
                    <button
                      type="button"
                      data-slot="colleague-edit-profile-btn"
                      aria-label={`编辑 ${person.name} 的标签与画像`}
                      onClick={() => setEditingProfileUid(person.uid)}
                      className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-transparent bg-transparent text-muted-foreground opacity-0 delay-0 transition-[opacity,background-color,border-color,color] duration-150 group-focus-within:opacity-100 group-hover:opacity-100 group-hover:delay-[120ms] hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 [@media(hover:none)]:opacity-100"
                    >
                      <RiPriceTag3Line className="size-3.5" aria-hidden="true" />
                    </button>
                  </MossTooltip>

                  <MossTooltip content={isCopied ? '已复制 User ID' : '复制 User ID'}>
                    <button
                      type="button"
                      data-slot="colleague-copy-id-btn"
                      aria-label={`复制 ${person.name} 的 User ID`}
                      onClick={() => handleCopyUserId(person)}
                      className={cn(
                        'inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[opacity,background-color,border-color,color] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                        isCopied
                          ? 'border-moss-border bg-moss-soft text-moss-ink opacity-100'
                          : 'border-transparent bg-transparent text-muted-foreground opacity-0 delay-0 group-focus-within:opacity-100 group-hover:opacity-100 group-hover:delay-[120ms] hover:border-border hover:bg-surface-stage hover:text-foreground [@media(hover:none)]:opacity-100',
                      )}
                    >
                      {isCopied ? (
                        <RiCheckLine className="size-3.5" aria-hidden="true" />
                      ) : (
                        <RiIdCardLine className="size-3.5" aria-hidden="true" />
                      )}
                    </button>
                  </MossTooltip>

                  {person.is_owner ? (
                    <MossTooltip content="唯一 Owner · 拥有最高管理与审批权限">
                      <span>
                        <StatusPill tone="primary" size="xs">
                          <RiVipCrownFill className="size-2.5" aria-hidden="true" />
                          <span>Owner</span>
                        </StatusPill>
                      </span>
                    </MossTooltip>
                  ) : onToggleFollow ? (
                    <MossTooltip
                      content={
                        isFollowed
                          ? '取消关注（不再在拓扑图中显示）'
                          : '关注同事（在拓扑图中显示）'
                      }
                    >
                      <button
                        type="button"
                        data-slot="colleague-follow-btn"
                        aria-pressed={isFollowed}
                        aria-label={isFollowed ? `取消关注 ${person.name}` : `关注 ${person.name}`}
                        disabled={isTogglingFollow}
                        onClick={() => void onToggleFollow(person, !isFollowed)}
                        className={cn(
                          'inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[opacity,background-color,border-color,color] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-50',
                          isFollowed
                            ? 'border-amber-border/80 bg-amber-soft text-amber opacity-100 hover:border-amber'
                            : 'border-transparent bg-transparent text-muted-foreground/70 opacity-45 delay-0 group-focus-within:opacity-100 group-hover:opacity-100 group-hover:delay-[120ms] hover:border-amber-border/70 hover:bg-amber-soft/60 hover:text-amber [@media(hover:none)]:opacity-100',
                        )}
                      >
                        {isFollowed ? (
                          <RiStarFill className="size-3.5" aria-hidden="true" />
                        ) : (
                          <RiStarLine className="size-3.5" aria-hidden="true" />
                        )}
                      </button>
                    </MossTooltip>
                  ) : null}
                </div>
              </div>

              {/* Single Calm Metadata Strip: Live Clock, Language, MBTI Monogram */}
              <div
                data-slot="colleague-profile-tags"
                className="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-[11px]"
              >
                {/* Live Local Clock + Time-of-Day Icon */}
                {localTime && periodMeta && PeriodIcon ? (
                  <MossTooltip
                    content={`${person.timezone ?? localTime.offset_label} · ${localTime.offset_label} · ${periodMeta.label}（点击编辑画像）`}
                  >
                    <button
                      type="button"
                      data-slot="colleague-localtime-pill"
                      data-period={localTime.period}
                      onClick={() => setEditingProfileUid(person.uid)}
                      className="inline-flex h-5.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1 text-foreground transition-colors hover:bg-surface-stage focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                    >
                      <PeriodIcon
                        aria-hidden="true"
                        className={cn('size-3 shrink-0', periodMeta.iconTextClass)}
                      />
                      <span className="font-mono text-[11.5px] font-medium tabular-nums">
                        {localTime.hhmm}
                      </span>
                    </button>
                  </MossTooltip>
                ) : person.timezone ? (
                  <MossTooltip content={`所在时区：${person.timezone}（点击编辑）`}>
                    <button
                      type="button"
                      data-slot="colleague-localtime-pill"
                      onClick={() => setEditingProfileUid(person.uid)}
                      className="inline-flex h-5.5 max-w-[120px] cursor-pointer items-center gap-1 truncate rounded-[var(--r-micro)] px-1 font-mono text-[10.5px] text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                    >
                      <RiTimeLine className="size-3 shrink-0 opacity-75" aria-hidden="true" />
                      <span className="truncate">{person.timezone}</span>
                    </button>
                  </MossTooltip>
                ) : (
                  <MossTooltip content="尚未设置所在时区，点击快速补充">
                    <button
                      type="button"
                      data-slot="colleague-missing-timezone"
                      onClick={() => setEditingProfileUid(person.uid)}
                      className="inline-flex h-5.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1 text-[10.5px] font-medium text-amber-ink transition-colors hover:bg-amber-soft/65 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber/35"
                    >
                      <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                      <span>待补时区</span>
                    </button>
                  </MossTooltip>
                )}

                <span aria-hidden="true" className="text-border-control">
                  ·
                </span>

                {/* Language Pill with Translate Icon */}
                {langLabel ? (
                  <MossTooltip content={`沟通语言：${langLabel}（点击编辑）`}>
                    <button
                      type="button"
                      data-slot="colleague-language-pill"
                      onClick={() => setEditingProfileUid(person.uid)}
                      className="inline-flex h-5.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] bg-surface-stage px-1.5 text-[10.5px] font-medium text-foreground/85 transition-colors hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                    >
                      <RiTranslate2 className="size-3 shrink-0 opacity-70" aria-hidden="true" />
                      <span>{langLabel}</span>
                    </button>
                  </MossTooltip>
                ) : (
                  <MossTooltip content="尚未设置沟通语言，点击快速补充">
                    <button
                      type="button"
                      data-slot="colleague-missing-language"
                      onClick={() => setEditingProfileUid(person.uid)}
                      className="inline-flex h-5.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1 text-[10.5px] font-medium text-amber-ink transition-colors hover:bg-amber-soft/65 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber/35"
                    >
                      <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                      <span>待补语言</span>
                    </button>
                  </MossTooltip>
                )}

                {/* MBTI Individual Color + Icon Pill (when set) */}
                {person.mbti && mbtiMeta && MbtiIcon && (
                  <>
                    <span aria-hidden="true" className="text-border-control">
                      ·
                    </span>
                    <MossTooltip content={mbtiTooltip}>
                      <button
                        type="button"
                        data-slot="colleague-mbti-pill"
                        data-inferred={mbtiInferred ? 'true' : 'false'}
                        onClick={() => setEditingProfileUid(person.uid)}
                        className={cn(
                          'inline-flex h-5.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border px-1.5 font-mono text-[10.5px] font-semibold tracking-[0.03em] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                          mbtiMeta.pillClass,
                          mbtiInferred && 'border-dashed opacity-85',
                        )}
                      >
                        <MbtiIcon className="size-3 shrink-0" aria-hidden="true" />
                        <span>{person.mbti}</span>
                      </button>
                    </MossTooltip>
                  </>
                )}
              </div>

              {/* Clean Custom Tags Preview (capped at 3 + overflow pill) */}
              {customTags.length > 0 && (
                <div className="flex flex-wrap items-center gap-1">
                  {visibleTags.map((tag) => (
                    <button
                      key={tag}
                      type="button"
                      data-slot="colleague-custom-tag"
                      onClick={() => setEditingProfileUid(person.uid)}
                      className="inline-flex h-5 max-w-[108px] cursor-pointer items-center truncate rounded-full border border-border/75 bg-surface-stage/70 px-2 text-[10.5px] text-muted-foreground transition-colors hover:border-primary-border hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                    >
                      <span className="truncate">{tag}</span>
                    </button>
                  ))}
                  {overflowTags.length > 0 && (
                    <MossTooltip content={`更多标签：${overflowTags.join(' · ')}`}>
                      <button
                        type="button"
                        data-slot="colleague-custom-tag-more"
                        onClick={() => setEditingProfileUid(person.uid)}
                        className="inline-flex h-5 cursor-pointer items-center rounded-full border border-border/75 bg-muted/80 px-1.5 font-mono text-[10px] font-medium text-muted-foreground tabular-nums transition-colors hover:border-primary-border hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                      >
                        +{overflowTags.length}
                      </button>
                    </MossTooltip>
                  )}
                </div>
              )}

              {/* Subtle 1-Line Footer */}
              <div className="mt-auto flex items-center justify-between gap-2 border-t border-border/55 pt-2.5 text-[11px] text-muted-foreground">
                <div className="flex min-w-0 items-center gap-2">
                  <MossTooltip content={`最近互动：${person.last_seen}`}>
                    <span className="inline-flex shrink-0 items-center gap-1 font-mono text-[10.5px] text-subtle tabular-nums">
                      <RiTimeLine className="size-3" aria-hidden="true" />
                      <span>{formatLastSeen(person.last_seen)}</span>
                    </span>
                  </MossTooltip>
                  {primaryChannel && (
                    <span className="truncate font-mono text-[10.5px] text-subtle/85">
                      {primaryChannel}
                    </span>
                  )}
                </div>

                {person.has_private_notes && (
                  <MossTooltip content="拆封查看私密备注（默认不入 DOM，查看将计入审计）">
                    <button
                      type="button"
                      data-slot="colleague-private-note-btn"
                      onClick={() => void handleOpenPrivateNotes(person)}
                      className="inline-flex h-5.5 shrink-0 cursor-pointer items-center gap-1 rounded-full border border-amber-border/80 bg-amber-soft/75 px-2 text-[10.5px] font-semibold text-amber-ink transition-colors hover:border-amber hover:bg-amber-soft focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber/35"
                    >
                      <RiLock2Line className="size-2.5 shrink-0" aria-hidden="true" />
                      <span>拆封</span>
                    </button>
                  </MossTooltip>
                )}
              </div>
            </article>
          )
        })}
      </div>
    )
  }

  const renderChannelsTab = () => {
    if (filteredChannels.length === 0) {
      const canReset = query.trim() !== '' || !joinedOnly
      return (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--dl-card-shadow)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
            <RiHashtag className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">
            {slackDisconnected && channels.length === 0
              ? '尚未接入 Slack'
              : channels.length === 0
                ? '暂无工作区群组'
                : joinedOnly && query.trim() === ''
                  ? '暂无已加入的群组'
                  : '没有匹配的群组'}
          </h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            {slackDisconnected && channels.length === 0
              ? '请先在桌面端 cc-moss › 设置 › Slack 完成连接，接入后将同步群组频道、成员与角色权限。'
              : channels.length === 0
                ? `请在 Slack 邀请 ${botName} 加入群组后自动同步。`
                : joinedOnly && query.trim() === ''
                  ? `当前已开启「仅看已加入的群组」；可关闭筛选查看全部工作区群组，或在 Slack 邀请 ${botName} 入群。`
                  : '可尝试清空搜索词或切换筛选条件重新查看。'}
          </p>
          {canReset && (
            <MossTooltip content="重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={onResetFilters}
                className="mt-4 inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>
      )
    }

    return (
      <div
        data-slot="contacts-channels-wall"
        className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3"
      >
        {filteredChannels.map((ch) => {
          const isJoined = ch.is_member !== false
          const ownerMissing = isJoined && ch.owner_in_channel === false
          const channelMembersMap = new Map<string, ChannelMemberInfo>()
          for (const m of ch.channel_members ?? []) {
            channelMembersMap.set(m.uid, m)
          }

          const ownerInChannel: ChannelMemberInfo | null = ownerMissing
            ? null
            : (ch.channel_members ?? []).find(
                (m) => m.is_owner || (data?.owner_uid && m.uid === data.owner_uid),
              ) ?? globalOwner

          const memberInfos = (ch.role_members ?? []).map((uid) =>
            resolveChannelMember(uid, channelMembersMap, colleaguesMap),
          )
          const reviewerInfos = (ch.role_reviewers ?? []).map((uid) =>
            resolveChannelMember(uid, channelMembersMap, colleaguesMap),
          )

          const topicText = ch.topic?.trim() || ''
          const purposeText = ch.purpose?.trim() || ''
          const summaryText = topicText || purposeText

          return (
            <article
              key={ch.id}
              data-slot="channel-topic-card"
              data-joined={isJoined ? 'true' : 'false'}
              data-active={ch.channel_active ? 'true' : 'false'}
              className={[
                'larry-craft-card flex flex-col gap-3 p-4',
                !isJoined && 'border-dashed opacity-70',
                ownerMissing && 'border-amber-border/75',
              ]
                .filter(Boolean)
                .join(' ')}
            >
              {/* Card Header: Channel Name + Live State on Left, Owner Avatar + Member Count on Right */}
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0 flex-1 space-y-1.5">
                  <div className="flex items-center gap-1.5">
                    <strong className="truncate text-[14.5px] leading-snug font-semibold text-foreground">
                      {ch.name}
                    </strong>
                    {ch.is_private && (
                      <MossTooltip content="私有频道">
                        <span className="inline-flex shrink-0 text-muted-foreground">
                          <RiLock2Line className="size-3.5" aria-hidden="true" />
                        </span>
                      </MossTooltip>
                    )}
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    {!isJoined ? (
                      <StatusPill tone="neutral" size="xs">
                        未入群
                      </StatusPill>
                    ) : ownerMissing ? (
                      <MossTooltip content="Owner 尚未加入该群组，Bot 在群内将保持绝对静默">
                        <span>
                          <StatusPill tone="amber" size="xs">
                            <RiErrorWarningLine className="size-2.5" aria-hidden="true" />
                            <span>Owner 未在群 · 绝对静默</span>
                          </StatusPill>
                        </span>
                      </MossTooltip>
                    ) : ch.warm_pool.active ? (
                      <MossTooltip
                        content={`隔离温池运行中 · 剩余 ${ch.warm_pool.remaining_min} 分钟`}
                      >
                        <span>
                          <StatusPill tone="moss" size="xs" dot pulse>
                            活跃中 · {ch.warm_pool.remaining_min}m
                          </StatusPill>
                        </span>
                      </MossTooltip>
                    ) : (
                      <MossTooltip content="按需待命 · 收到授权成员消息时自动唤醒">
                        <span>
                          <StatusPill tone="neutral" size="xs">
                            待命
                          </StatusPill>
                        </span>
                      </MossTooltip>
                    )}
                  </div>
                </div>

                {/* Right: Dedicated Owner Spot + Member Count */}
                <div className="flex shrink-0 flex-col items-end gap-1.5">
                  <div className="flex items-center gap-2">
                    {ownerMissing ? (
                      <MossTooltip content="邀请 Owner 入群后即可激活本群协作">
                        <span>
                          <StatusPill tone="amber" size="xs">
                            Owner 未入群
                          </StatusPill>
                        </span>
                      </MossTooltip>
                    ) : ownerInChannel ? (
                      <MemberProfileTooltip
                        member={ownerInChannel}
                        caption="Owner · 频道主控者"
                        side="top"
                      >
                        <span className="inline-flex cursor-default items-center">
                          <MemberAvatar
                            member={ownerInChannel}
                            size="xs"
                            ringClassName="ring-1 ring-primary/45 ring-offset-1 ring-offset-card"
                          />
                        </span>
                      </MemberProfileTooltip>
                    ) : null}

                    <MossTooltip content={`频道总成员 ${ch.member_count} 人`}>
                      <span className="inline-flex items-center gap-1 font-mono text-[11px] text-subtle tabular-nums">
                        <RiGroupLine className="size-3.5" aria-hidden="true" />
                        <span>{ch.member_count} 人</span>
                      </span>
                    </MossTooltip>
                  </div>
                </div>
              </div>

              {/* Concise 1-2 Line Topic / Purpose (Zero Giant Empty Box) */}
              {summaryText ? (
                <p className="m-0 line-clamp-2 text-xs leading-relaxed text-muted-foreground">
                  {summaryText}
                </p>
              ) : (
                <p className="m-0 truncate text-[11.5px] text-subtle/75">暂无频道说明</p>
              )}

              {/* Role Rows or Not-Joined Banner */}
              {!isJoined ? (
                <div className="mt-auto flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-dashed border-border-control bg-surface-stage/60 px-3 py-2.5 text-xs text-muted-foreground">
                  <span className="inline-flex items-center gap-1.5">
                    <RiSlackLine className="size-3.5 shrink-0 opacity-75" aria-hidden="true" />
                    <span>Bot 尚未加入此群组</span>
                  </span>
                  <span className="text-[11px] text-subtle">邀请入群后可配权限</span>
                </div>
              ) : (
                <div className="mt-auto space-y-2">
                  {/* Role Row 1: Member Collaborators */}
                  <div
                    data-slot="channel-role-row-member"
                    className="group/role flex flex-col gap-2 rounded-[var(--r-control)] border border-moss-border/55 bg-moss-soft/35 px-3 py-2 transition-colors hover:border-moss-border hover:bg-moss-soft/65"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold text-moss-ink">
                        <RiTeamLine className="size-3.5 shrink-0" aria-hidden="true" />
                        <span>Member</span>
                        <span className="font-normal text-muted-foreground">· 协作者</span>
                      </span>
                      <span className="font-mono text-[10.5px] text-moss-ink/85 tabular-nums">
                        {memberInfos.length}
                      </span>
                    </div>

                    <div className="flex flex-wrap items-center gap-1.5">
                      {memberInfos.map((m, i) => (
                        <MemberProfileTooltip
                          key={m.uid}
                          member={m}
                          caption="Member · 可协作处理工作事项"
                        >
                          <span className="inline-flex cursor-default">
                            <MemberAvatar member={m} size="xs" idx={i} />
                          </span>
                        </MemberProfileTooltip>
                      ))}

                      <MossTooltip content={`配置 ${ch.name} 频道角色`}>
                        <button
                          type="button"
                          data-slot="channel-role-add-member-btn"
                          aria-label={`配置 ${ch.name} 的 Member 协作者`}
                          onClick={() => setRoleModalChannelId(ch.id)}
                          className={[
                            'inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-full border border-dashed border-moss-border text-moss-ink transition-[opacity,border-color,background-color] duration-150 hover:border-moss hover:bg-moss-soft',
                            memberInfos.length > 0
                              ? 'opacity-0 delay-0 group-focus-within/role:opacity-100 group-hover/role:opacity-100 group-hover/role:delay-[120ms] [@media(hover:none)]:opacity-100'
                              : 'opacity-70 delay-0 group-hover/role:opacity-100 group-hover/role:delay-[120ms]',
                          ].join(' ')}
                        >
                          <RiAddLine className="size-3.5" aria-hidden="true" />
                        </button>
                      </MossTooltip>

                      {memberInfos.length === 0 && (
                        <span className="text-[11px] text-muted-foreground/80">添加协作者</span>
                      )}
                    </div>
                  </div>

                  {/* Role Row 2: Reviewer Read-Only */}
                  <div
                    data-slot="channel-role-row-reviewer"
                    className="group/role flex flex-col gap-2 rounded-[var(--r-control)] border border-indigo-border/55 bg-indigo-soft/35 px-3 py-2 transition-colors hover:border-indigo-border hover:bg-indigo-soft/65"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold text-indigo-ink">
                        <RiEyeLine className="size-3.5 shrink-0" aria-hidden="true" />
                        <span>Reviewer</span>
                        <span className="font-normal text-muted-foreground">· 只读查阅</span>
                      </span>
                      <span className="font-mono text-[10.5px] text-indigo-ink/85 tabular-nums">
                        {reviewerInfos.length}
                      </span>
                    </div>

                    <div className="flex flex-wrap items-center gap-1.5">
                      {reviewerInfos.map((m, i) => (
                        <MemberProfileTooltip
                          key={m.uid}
                          member={m}
                          caption="Reviewer · 仅只读查阅沟通"
                        >
                          <span className="inline-flex cursor-default">
                            <MemberAvatar member={m} size="xs" idx={i} />
                          </span>
                        </MemberProfileTooltip>
                      ))}

                      <MossTooltip content={`配置 ${ch.name} 频道角色`}>
                        <button
                          type="button"
                          data-slot="channel-role-add-reviewer-btn"
                          aria-label={`配置 ${ch.name} 的 Reviewer 只读查阅成员`}
                          onClick={() => setRoleModalChannelId(ch.id)}
                          className={[
                            'inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-full border border-dashed border-indigo-border text-indigo-ink transition-[opacity,border-color,background-color] duration-150 hover:border-indigo hover:bg-indigo-soft',
                            reviewerInfos.length > 0
                              ? 'opacity-0 delay-0 group-focus-within/role:opacity-100 group-hover/role:opacity-100 group-hover/role:delay-[120ms] [@media(hover:none)]:opacity-100'
                              : 'opacity-70 delay-0 group-hover/role:opacity-100 group-hover/role:delay-[120ms]',
                          ].join(' ')}
                        >
                          <RiAddLine className="size-3.5" aria-hidden="true" />
                        </button>
                      </MossTooltip>

                      {reviewerInfos.length === 0 && (
                        <span className="text-[11px] text-muted-foreground/80">添加只读成员</span>
                      )}
                    </div>
                  </div>
                </div>
              )}
            </article>
          )
        })}
      </div>
    )
  }

  const activeNoteText = noteModalPerson ? revealedNotes[noteModalPerson.uid] ?? null : null
  const activeNoteLoading = noteModalPerson ? revealingUids.has(noteModalPerson.uid) : false

  return (
    <div className="space-y-3.5">
      {slackDisconnected && (colleagues.length > 0 || channels.length > 0) && (
        <div
          role="status"
          data-slot="contacts-slack-off-banner"
          className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-card px-3.5 py-2 text-xs text-muted-foreground shadow-[var(--dl-card-shadow)]"
        >
          <span className="inline-flex items-center gap-2">
            <RiSlackLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
            <span>
              当前未接入 Slack，以下展示历史本地归档只读副本；在桌面端{' '}
              <strong className="font-medium text-foreground">cc-moss › 设置 › Slack</strong>{' '}
              接入后自动恢复成员、头像与频道同步。
            </span>
          </span>
          <StatusPill tone="neutral" size="xs">
            未接入
          </StatusPill>
        </div>
      )}

      {tab === 'colleagues' ? renderColleaguesTab() : renderChannelsTab()}

      {/* Private Notes Reveal Modal (DOM-absent until clicked, audited to audit.jsonl) */}
      <DialogPrimitive.Root
        open={Boolean(noteModalPerson)}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setNoteModalPerson(null)
        }}
      >
        <DialogPrimitive.Portal>
          <DialogPrimitive.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-[var(--mask-bg)] backdrop-blur-[4px]" />
          <DialogPrimitive.Content
            ref={noteModalContentRef}
            tabIndex={-1}
            onOpenAutoFocus={(e) => {
              e.preventDefault()
              noteModalContentRef.current?.focus({ preventScroll: true })
            }}
            data-slot="private-notes-modal"
            className="fixed top-1/2 left-1/2 z-50 w-[min(92vw,480px)] -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-[var(--r-panel)] border border-border-control bg-card text-foreground shadow-[var(--shadow-md)] outline-none"
          >
            {noteModalPerson && (
              <>
                <div className="flex items-center justify-between gap-3 border-b border-border px-4 py-3">
                  <div className="flex min-w-0 items-center gap-2.5">
                    <MemberAvatar member={noteModalPerson} size="sm" />
                    <div className="min-w-0">
                      <DialogPrimitive.Title className="truncate text-sm font-semibold text-foreground">
                        {noteModalPerson.name} · 私密备注
                      </DialogPrimitive.Title>
                      <DialogPrimitive.Description className="m-0 text-[11px] text-muted-foreground">
                        本次拆封查看已自动记入 audit.jsonl
                      </DialogPrimitive.Description>
                    </div>
                  </div>
                  <DialogPrimitive.Close asChild>
                    <button
                      type="button"
                      aria-label="关闭私密备注弹窗"
                      className="inline-flex size-7.5 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
                    >
                      <RiCloseLine className="size-4" aria-hidden="true" />
                    </button>
                  </DialogPrimitive.Close>
                </div>

                <div className="max-h-72 overflow-y-auto overscroll-contain bg-background/50 p-4">
                  {activeNoteLoading ? (
                    <div className="larry-shimmer h-20 rounded-[var(--r-control)]" />
                  ) : (
                    <div
                      data-slot="private-notes-revealed"
                      className="space-y-2 rounded-[var(--r-control)] border border-amber-border bg-amber-soft/75 p-3.5 text-xs"
                    >
                      <div className="inline-flex items-center gap-1.5 font-semibold text-amber-ink">
                        <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
                        <span>Owner 专属私密备注</span>
                      </div>
                      <p className="m-0 leading-relaxed whitespace-pre-wrap text-foreground">
                        {activeNoteText ?? '正在加载私密备注…'}
                      </p>
                    </div>
                  )}
                </div>

                <div className="flex items-center justify-end gap-2 border-t border-border bg-card px-4 py-2.5">
                  <button
                    type="button"
                    onClick={() => handleResealNotes(noteModalPerson)}
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-amber-border bg-amber-soft px-3 text-xs font-semibold text-amber-ink transition-colors hover:border-amber"
                  >
                    <RiEyeOffLine className="size-3.5" aria-hidden="true" />
                    <span>重新封存</span>
                  </button>
                  <DialogPrimitive.Close asChild>
                    <button
                      type="button"
                      className="inline-flex h-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border-control bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-surface-stage"
                    >
                      关闭
                    </button>
                  </DialogPrimitive.Close>
                </div>
              </>
            )}
          </DialogPrimitive.Content>
        </DialogPrimitive.Portal>
      </DialogPrimitive.Root>

      {/* Channel Role Drag-and-Drop Modal */}
      <ChannelRoleModal
        channel={activeRoleModalChannel}
        colleagues={colleagues}
        ownerUid={data?.owner_uid}
        open={Boolean(activeRoleModalChannel)}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setRoleModalChannelId(null)
        }}
        onSave={handleSaveRolesInternal}
      />

      {/* Colleague Profile & Tags Drawer */}
      <ContactProfileDrawer
        person={activeProfilePerson}
        open={Boolean(activeProfilePerson)}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setEditingProfileUid(null)
        }}
        onSaved={handleProfileSaved}
        onOpenPrivateNotes={(target) => {
          setEditingProfileUid(null)
          void handleOpenPrivateNotes(target)
        }}
      />
    </div>
  )
}
