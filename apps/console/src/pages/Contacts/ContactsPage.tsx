import {
  RiCheckboxCircleFill,
  RiCloseLine,
  RiEyeLine,
  RiEyeOffLine,
  RiFileCopyLine,
  RiFireFill,
  RiGroupLine,
  RiHashtag,
  RiInformationLine,
  RiLock2Line,
  RiMoonClearLine,
  RiRefreshLine,
  RiRobot2Line,
  RiShieldCheckLine,
  RiShieldUserLine,
  RiSlackLine,
  RiStarFill,
  RiStarLine,
  RiTeamLine,
  RiTimeLine,
  RiUserLine,
  RiUserSmileLine,
  RiVipCrownFill,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { toast } from 'sonner'
import { usePageChrome } from '../../components/HeaderSlotContext'
import {
  AdaptiveTabSwitch,
  FacetedFilter,
  HeaderSearch,
  MossTooltip,
  StatusPill,
  SwapStage,
  useComposedInput,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import type { ContactColleague, ContactsResponse } from '../../lib/types'
import { isBoolean, isOneOf, usePersistedState } from '../../lib/usePersistedState'

export type ContactsTab = 'colleagues' | 'channels'
export type ContactsAccessFilter = 'all' | 'owner' | 'whitelisted' | 'roster'
export type ContactsKindFilter = 'all' | 'human' | 'agent'

export const isContactsTab = isOneOf<ContactsTab>(['colleagues', 'channels'])
export const isContactsAccessFilter = isOneOf<ContactsAccessFilter>([
  'all',
  'owner',
  'whitelisted',
  'roster',
])
export const isContactsKindFilter = isOneOf<ContactsKindFilter>(['all', 'human', 'agent'])

const AVATAR_RING_CLASSES = [
  'bg-primary-soft text-primary-ink ring-1 ring-inset ring-primary-border',
  'bg-moss-soft text-moss-ink ring-1 ring-inset ring-moss-border',
  'bg-amber-soft text-amber-ink ring-1 ring-inset ring-amber-border',
  'bg-indigo-soft text-indigo-ink ring-1 ring-inset ring-indigo-border',
] as const

function formatPrimaryChannel(channel: string | null | undefined): string | null {
  const trimmed = (channel ?? '').trim()
  if (!trimmed || trimmed === '-' || trimmed === '—') return null
  return trimmed
}

function formatLastSeen(raw: string): string {
  const trimmed = raw.trim()
  if (!trimmed) return '—'
  const ts = Date.parse(trimmed)
  if (Number.isNaN(ts)) return trimmed
  const diffMin = Math.max(0, Math.round((Date.now() - ts) / 60_000))
  if (diffMin < 1) return '刚刚'
  if (diffMin < 60) return `${diffMin}m`
  const diffHr = Math.round(diffMin / 60)
  if (diffHr < 24) return `${diffHr}h`
  const d = new Date(ts)
  const mm = String(d.getMonth() + 1).padStart(2, '0')
  const dd = String(d.getDate()).padStart(2, '0')
  const hh = String(d.getHours()).padStart(2, '0')
  const min = String(d.getMinutes()).padStart(2, '0')
  return `${mm}-${dd} ${hh}:${min}`
}

function avatarRingFor(uid: string, idx: number): string {
  let hash = idx
  for (let i = 0; i < uid.length; i++) {
    hash = (hash * 31 + uid.charCodeAt(i)) | 0
  }
  return AVATAR_RING_CLASSES[Math.abs(hash) % AVATAR_RING_CLASSES.length]!
}

function ColleagueAvatar({
  person,
  idx,
}: Readonly<{ person: ContactColleague; idx: number }>) {
  const [imgBroken, setImgBroken] = useState(false)
  const showImage = Boolean(person.has_avatar && person.avatar_url && !imgBroken)

  const outerRingClass = person.is_owner
    ? 'ring-2 ring-primary/65 ring-offset-2 ring-offset-card'
    : person.is_whitelisted
      ? 'ring-2 ring-moss/55 ring-offset-2 ring-offset-card'
      : ''

  return (
    <div className="relative shrink-0">
      {showImage ? (
        <img
          src={person.avatar_url!}
          alt={`${person.name} 头像`}
          loading="lazy"
          onError={() => setImgBroken(true)}
          className={[
            'larry-media-frame size-11 rounded-full object-cover',
            outerRingClass,
          ]
            .filter(Boolean)
            .join(' ')}
        />
      ) : (
        <span
          className={[
            'inline-flex size-11 items-center justify-center rounded-full font-mono text-xs font-bold',
            avatarRingFor(person.uid, idx),
            outerRingClass,
          ]
            .filter(Boolean)
            .join(' ')}
        >
          {person.initials}
        </span>
      )}

      {person.is_owner ? (
        <MossTooltip content="Slack Owner · 最高权限与唯一审批人">
          <span
            aria-label="Owner"
            className="absolute -right-0.5 -bottom-0.5 inline-flex size-4.5 items-center justify-center rounded-full border-[1.5px] border-card bg-primary text-primary-foreground shadow-2xs"
          >
            <RiVipCrownFill className="size-2.5" aria-hidden="true" />
          </span>
        </MossTooltip>
      ) : person.is_whitelisted ? (
        <MossTooltip content="白名单授权成员 · 允许在授权群组内协作">
          <span
            aria-label="白名单成员"
            className="absolute -right-0.5 -bottom-0.5 inline-flex size-4.5 items-center justify-center rounded-full border-[1.5px] border-card bg-moss text-success-foreground shadow-2xs"
          >
            <RiCheckboxCircleFill className="size-2.5" aria-hidden="true" />
          </span>
        </MossTooltip>
      ) : null}
    </div>
  )
}

function ActivitySparkline7d({ values }: Readonly<{ values: readonly number[] }>) {
  const safeVals = values.length > 0 ? values.slice(-7) : [0, 0, 0, 0, 0, 0, 0]
  const max = Math.max(...safeVals, 1)
  return (
    <MossTooltip content="近 7 天互动活跃趋势">
      <div
        role="img"
        aria-label="近 7 天互动活跃柱"
        className="flex h-6 shrink-0 items-end gap-[3px]"
      >
        {safeVals.map((v, i) => {
          const pct = v <= 0 ? 14 : Math.max(22, Math.round((v / max) * 100))
          const isLatest = i === safeVals.length - 1
          return (
            <span
              key={i}
              className={[
                'w-[4px] rounded-[2px]',
                v <= 0 ? 'bg-border' : isLatest ? 'bg-primary' : 'bg-primary/55',
              ].join(' ')}
              style={{ height: `${pct}%` }}
            />
          )
        })}
      </div>
    </MossTooltip>
  )
}

export interface ContactsDirectoryViewProps {
  tab: ContactsTab
  botName?: string
  data: ContactsResponse | null
  loading: boolean
  error: string | null
  accessFilter: ContactsAccessFilter
  kindFilter: ContactsKindFilter
  followedOnly?: boolean
  query: string
  onReload: (options?: { manual?: boolean }) => Promise<void>
  onResetFilters: () => void
  onKindFilterChange?: (next: ContactsKindFilter) => void
  onFollowedOnlyChange?: (next: boolean) => void
  onToggleFollow?: (person: ContactColleague, nextFollowed: boolean) => Promise<void> | void
  followingUids?: ReadonlySet<string>
  sealEpoch?: number
}

/**
 * Reusable upgraded Contacts & Channels directory view used by TeamPage (Tabs 2 & 3)
 * and standalone ContactsPage.
 */
export function ContactsDirectoryView({
  tab,
  botName = 'Moss',
  data,
  loading,
  error,
  accessFilter,
  kindFilter,
  followedOnly = false,
  query,
  onReload,
  onResetFilters,
  onKindFilterChange,
  onFollowedOnlyChange,
  onToggleFollow,
  followingUids,
  sealEpoch = 0,
}: Readonly<ContactsDirectoryViewProps>) {
  const [revealedNotes, setRevealedNotes] = useState<Record<string, string>>({})
  const [revealingUids, setRevealingUids] = useState<Set<string>>(() => new Set())
  const mountedRef = useRef(true)
  const sealEpochRef = useRef(sealEpoch)

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
    }
  }, [])

  useEffect(() => {
    if (sealEpochRef.current !== sealEpoch) {
      sealEpochRef.current = sealEpoch
      setRevealedNotes({})
    }
  }, [sealEpoch])

  useEffect(() => {
    if (!data) return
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

  const colleagues = useMemo(() => data?.colleagues ?? [], [data?.colleagues])
  const channels = useMemo(() => data?.channels ?? [], [data?.channels])
  const workspaceName = data?.slack_team ?? null

  const kindCounts = useMemo(() => {
    let human = 0
    let agent = 0
    let followed = 0
    for (const c of colleagues) {
      if (c.member_kind === 'agent') agent += 1
      else human += 1
      if (!c.is_owner && Boolean(c.followed)) followed += 1
    }
    return { all: colleagues.length, human, agent, followed }
  }, [colleagues])

  const filteredColleagues = useMemo(() => {
    const q = query.trim().toLowerCase()
    return colleagues.filter((p) => {
      if (followedOnly && (p.is_owner || !p.followed)) return false
      if (accessFilter === 'owner' && !p.is_owner) return false
      if (accessFilter === 'whitelisted' && !p.is_whitelisted) return false
      if (accessFilter === 'roster' && p.is_whitelisted) return false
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
        kind === 'agent' ? 'agent 机器人' : 'human 真人',
      ]
        .join(' ')
        .toLowerCase()
        .includes(q)
    })
  }, [colleagues, accessFilter, kindFilter, followedOnly, query])

  const filteredChannels = useMemo(() => {
    const q = query.trim().toLowerCase()
    if (!q) return channels
    return channels.filter((c) =>
      [c.name, c.topic, c.purpose, c.role_mask].join(' ').toLowerCase().includes(q),
    )
  }, [channels, query])

  const handleCopySlackId = (person: ContactColleague) => {
    const label = person.username ? `@${person.username} (${person.uid})` : person.uid
    if (navigator.clipboard) {
      void navigator.clipboard.writeText(person.uid).then(
        () => toast.success(`已复制 Slack ID：${label}`),
        () => toast.error('复制失败'),
      )
    }
  }

  const handleRevealNotes = async (person: ContactColleague) => {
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
      toast.success(`已拆封 ${person.name} 的私密备注，本次查看已记入 audit.jsonl`)
    } catch (err) {
      if (!mountedRef.current) return
      toast.error(err instanceof Error ? err.message : '拆封私密备注失败')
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
    toast.info(`已重新封存 ${person.name} 的私密备注`)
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
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
        {Array.from({ length: 6 }).map((_, i) => (
          <div key={i} className="larry-shimmer h-48 rounded-[var(--r-panel)]" />
        ))}
      </div>
    )
  }

  const slackDisconnected = data?.slack_enabled === false

  const renderColleaguesTab = () => (
    <div className="space-y-3.5">
      {/* Human vs Agent Quick Filter Bar + Followed Filter + DM Policy Banner */}
      {colleagues.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-2">
            {onKindFilterChange && (
              <div
                role="group"
                aria-label="按成员类型筛选"
                className="inline-flex items-center gap-1 rounded-[var(--r-control)] border border-border bg-card p-1 shadow-[var(--shadow-sm)]"
              >
                {(
                  [
                    { value: 'all', label: '全部成员', count: kindCounts.all },
                    { value: 'human', label: '真人同事', count: kindCounts.human },
                    { value: 'agent', label: 'Agent 同事', count: kindCounts.agent },
                  ] as const
                ).map((opt) => {
                  const active = kindFilter === opt.value
                  return (
                    <button
                      key={opt.value}
                      type="button"
                      aria-pressed={active}
                      onClick={() => onKindFilterChange(opt.value)}
                      className={[
                        'inline-flex h-6.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] px-2.5 text-xs font-medium transition-colors',
                        active
                          ? 'bg-primary text-primary-foreground shadow-2xs'
                          : 'text-muted-foreground hover:bg-primary-soft/75 hover:text-primary-ink',
                      ].join(' ')}
                    >
                      {opt.value === 'human' && <RiUserLine className="size-3" aria-hidden="true" />}
                      {opt.value === 'agent' && <RiRobot2Line className="size-3" aria-hidden="true" />}
                      <span>{opt.label}</span>
                      <span
                        className={[
                          'rounded-full px-1.5 font-mono text-[10px] tabular-nums',
                          active
                            ? 'bg-primary-foreground/20 text-primary-foreground'
                            : 'bg-muted text-muted-foreground',
                        ].join(' ')}
                      >
                        {opt.count}
                      </span>
                    </button>
                  )
                })}
              </div>
            )}

            {onFollowedOnlyChange && (
              <MossTooltip content="仅查看已关注同事（会在团队协作拓扑图中展示）">
                <button
                  type="button"
                  data-slot="contacts-followed-filter"
                  aria-pressed={followedOnly}
                  onClick={() => onFollowedOnlyChange(!followedOnly)}
                  className={[
                    'inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border px-2.5 text-xs font-medium shadow-[var(--shadow-sm)] transition-colors',
                    followedOnly
                      ? 'border-amber-border bg-amber-soft text-amber-ink'
                      : 'border-border bg-card text-muted-foreground hover:border-amber-border hover:bg-amber-soft/50 hover:text-amber-ink',
                  ].join(' ')}
                >
                  {followedOnly ? (
                    <RiStarFill className="size-3.5 text-amber" aria-hidden="true" />
                  ) : (
                    <RiStarLine className="size-3.5" aria-hidden="true" />
                  )}
                  <span>已关注</span>
                  <span
                    className={[
                      'rounded-full px-1.5 font-mono text-[10px] tabular-nums',
                      followedOnly
                        ? 'bg-card text-amber-ink'
                        : 'bg-muted text-muted-foreground',
                    ].join(' ')}
                  >
                    {kindCounts.followed}
                  </span>
                </button>
              </MossTooltip>
            )}
          </div>

          <StatusPill tone="amber" size="xs">
            <RiShieldCheckLine className="size-3" aria-hidden="true" />
            <span>非 Owner 私信已锁定 · 自动导流至授权群组协作</span>
          </StatusPill>
        </div>
      )}

      {filteredColleagues.length === 0 ? (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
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
              ? '请先在桌面端 cc-moss › 设置 › Slack 完成连接，接入后将自动同步同事名片、头像、Owner 与白名单标识。'
              : colleagues.length === 0
                ? '待 Slack 互动后自动同步归档同事名片。'
                : '可尝试清空搜索词或切换权限/成员类型筛选条件。'}
          </p>
          {(accessFilter !== 'all' || kindFilter !== 'all' || followedOnly || query.trim() !== '') && (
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
      ) : (
        <div
          data-slot="contacts-colleagues-wall"
          className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4"
        >
          {filteredColleagues.map((person, idx) => {
            const revealed = Object.prototype.hasOwnProperty.call(revealedNotes, person.uid)
            const noteText = revealed ? revealedNotes[person.uid] : null
            const isRevealing = revealingUids.has(person.uid)
            const primaryChannel = formatPrimaryChannel(person.primary_channel)
            const cleanRole = person.role?.trim()
            const roleLine = [
              cleanRole && cleanRole !== '团队成员' ? cleanRole : null,
              primaryChannel,
            ]
              .filter(Boolean)
              .join(' · ')
            const slackTeam = person.slack_team || workspaceName
            const isAgent = person.member_kind === 'agent'
            const isDmLocked = person.dm_locked ?? !person.is_owner
            const isFollowed = !person.is_owner && Boolean(person.followed)
            const isTogglingFollow = followingUids?.has(person.uid) ?? false

            return (
              <article
                key={person.uid}
                data-slot="colleague-card"
                data-owner={person.is_owner ? 'true' : undefined}
                data-whitelisted={person.is_whitelisted ? 'true' : undefined}
                data-followed={isFollowed ? 'true' : undefined}
                data-member-kind={isAgent ? 'agent' : 'human'}
                className={[
                  'larry-craft-card flex flex-col gap-3 p-4',
                  person.is_owner && 'border-primary-border/75',
                  isFollowed && 'border-amber-border/75',
                ]
                  .filter(Boolean)
                  .join(' ')}
              >
                {/* Header: Real Slack Avatar + Name / Owner & Kind Badges + Sparkline */}
                <div className="flex items-start justify-between gap-3">
                  <div className="flex min-w-0 items-center gap-3">
                    <ColleagueAvatar person={person} idx={idx} />
                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="truncate text-[14.5px] font-semibold text-foreground">
                          {person.name}
                        </span>
                        <StatusPill tone={isAgent ? 'indigo' : 'moss'} size="xs">
                          {isAgent ? (
                            <RiRobot2Line className="size-2.5" aria-hidden="true" />
                          ) : (
                            <RiUserLine className="size-2.5" aria-hidden="true" />
                          )}
                          <span>{isAgent ? 'Agent' : '真人'}</span>
                        </StatusPill>
                        {person.is_owner ? (
                          <MossTooltip content="唯一 Owner · 拥有最高管理与审批权限">
                            <span>
                              <StatusPill tone="primary" size="xs">
                                <RiVipCrownFill className="size-2.5" aria-hidden="true" />
                                <span>Owner</span>
                              </StatusPill>
                            </span>
                          </MossTooltip>
                        ) : person.is_whitelisted ? (
                          <MossTooltip content="已列入 Slack 白名单，可在授权群组内协作">
                            <span>
                              <StatusPill tone="neutral" size="xs">
                                <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
                                <span>白名单</span>
                              </StatusPill>
                            </span>
                          </MossTooltip>
                        ) : null}
                      </div>

                      {/* Slack Account Identity Row */}
                      <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-muted-foreground">
                        <MossTooltip
                          content={`点击复制 Slack 用户 ID (${person.uid})${slackTeam ? ` · 工作区 ${slackTeam}` : ''}`}
                        >
                          <button
                            type="button"
                            onClick={() => handleCopySlackId(person)}
                            className="inline-flex max-w-full cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-[10.5px] text-foreground/85 transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
                          >
                            <RiSlackLine className="size-3 shrink-0 text-primary" aria-hidden="true" />
                            <span className="truncate">
                              {person.username ? `@${person.username}` : person.uid}
                            </span>
                            <RiFileCopyLine className="size-2.5 shrink-0 opacity-55" aria-hidden="true" />
                          </button>
                        </MossTooltip>
                        {slackTeam && (
                          <span className="truncate rounded-[var(--r-micro)] bg-muted/80 px-1.5 py-0.5 text-[10.5px] text-muted-foreground">
                            {slackTeam}
                          </span>
                        )}
                      </div>
                    </div>
                  </div>

                  <div className="flex shrink-0 flex-col items-end gap-1.5">
                    {!person.is_owner && onToggleFollow && (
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
                          className={[
                            'inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-full border px-2 text-[11px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-55',
                            isFollowed
                              ? 'border-amber-border bg-amber-soft text-amber-ink hover:border-amber'
                              : 'border-border bg-surface-stage text-muted-foreground hover:border-amber-border hover:bg-amber-soft/60 hover:text-amber-ink',
                          ].join(' ')}
                        >
                          {isFollowed ? (
                            <RiStarFill className="size-3 shrink-0 text-amber" aria-hidden="true" />
                          ) : (
                            <RiStarLine className="size-3 shrink-0" aria-hidden="true" />
                          )}
                          <span>{isFollowed ? '已关注' : '关注'}</span>
                        </button>
                      </MossTooltip>
                    )}
                    <ActivitySparkline7d values={person.activity_7d} />
                  </div>
                </div>

                {/* DM Protection Shield Badge for Non-Owner Colleagues */}
                {isDmLocked && (
                  <div className="flex items-center">
                    <MossTooltip content="非 Owner 私信将被礼貌婉拒并引导至授权群组协作，绝不泄露内部状态">
                      <span>
                        <StatusPill tone="amber" size="xs">
                          <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
                          <span>私信已锁定 · 仅群组协作</span>
                        </StatusPill>
                      </span>
                    </MossTooltip>
                  </div>
                )}

                {/* Public Summary & Role / Last Seen */}
                <div className="space-y-2">
                  <p className="m-0 line-clamp-3 text-xs leading-relaxed text-muted-foreground">
                    {person.public_summary || roleLine || '已从 Slack 工作区同步身份档案'}
                  </p>
                  <div className="flex items-center justify-between gap-2 text-[11px] text-subtle">
                    <span className="truncate font-mono text-[10.5px]">
                      {roleLine || person.uid}
                    </span>
                    <MossTooltip content={`最近互动：${person.last_seen}`}>
                      <span className="inline-flex shrink-0 items-center gap-1 font-mono tabular-nums">
                        <RiTimeLine className="size-3" aria-hidden="true" />
                        <span>{formatLastSeen(person.last_seen)}</span>
                      </span>
                    </MossTooltip>
                  </div>
                </div>

                {/* DOM-Absent Private Notes Envelope */}
                <div className="mt-auto pt-1">
                  {!person.has_private_notes ? (
                    <div className="flex items-center justify-between rounded-[var(--r-control)] border border-border bg-surface-stage/70 px-3 py-2 text-[11.5px] text-subtle">
                      <span className="inline-flex items-center gap-1.5">
                        <RiLock2Line className="size-3.5 opacity-60" aria-hidden="true" />
                        <span>无私密备注</span>
                      </span>
                      <span className="font-mono text-[10px] opacity-75">
                        {person.is_owner ? 'Owner' : person.is_whitelisted ? '授权群组' : '仅归档'}
                      </span>
                    </div>
                  ) : revealed && noteText !== null ? (
                    <div
                      data-slot="private-notes-revealed"
                      className="space-y-2 rounded-[var(--r-control)] border border-amber-border bg-amber-soft/75 p-3 text-xs"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <MossTooltip content="本次拆封已自动写入 audit.jsonl">
                          <span className="inline-flex items-center gap-1 font-semibold text-amber-ink">
                            <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
                            <span>私密备注</span>
                          </span>
                        </MossTooltip>
                        <MossTooltip content="重新封存">
                          <button
                            type="button"
                            aria-label="重新封存私密备注"
                            onClick={() => handleResealNotes(person)}
                            className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-amber-border bg-card px-2 text-[11px] font-semibold text-amber-ink transition-colors hover:bg-amber-soft"
                          >
                            <RiEyeOffLine className="size-3" aria-hidden="true" />
                            <span>封存</span>
                          </button>
                        </MossTooltip>
                      </div>
                      <p className="m-0 leading-relaxed whitespace-pre-wrap text-foreground">
                        {noteText}
                      </p>
                    </div>
                  ) : (
                    <div
                      data-slot="private-notes-sealed"
                      className="flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-dashed border-border-control bg-surface-stage/70 px-3 py-2"
                    >
                      <MossTooltip content="私密备注默认不入 DOM，拆封查看会记入审计">
                        <span className="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-muted-foreground">
                          <RiLock2Line className="size-3.5 text-moss" aria-hidden="true" />
                          <span>已封存</span>
                        </span>
                      </MossTooltip>
                      <MossTooltip content="拆封查看私密备注（自动计入审计）">
                        <button
                          type="button"
                          disabled={isRevealing}
                          onClick={() => void handleRevealNotes(person)}
                          className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-primary-border bg-primary-soft px-2.5 text-[11px] font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
                        >
                          <RiEyeLine className="size-3" aria-hidden="true" />
                          <span>{isRevealing ? '拆封中…' : '拆封'}</span>
                        </button>
                      </MossTooltip>
                    </div>
                  )}
                </div>
              </article>
            )
          })}
        </div>
      )}
    </div>
  )

  const renderChannelsTab = () => {
    if (filteredChannels.length === 0) {
      return (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
            <RiHashtag className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">
            {slackDisconnected && channels.length === 0
              ? '尚未接入 Slack'
              : channels.length === 0
                ? '暂无白名单群组频道'
                : '没有匹配的频道'}
          </h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            {slackDisconnected && channels.length === 0
              ? '请先在桌面端 cc-moss › 设置 › Slack 完成连接并配置白名单频道，接入后将同步频道 Topic、角色面具与隔离温池状态。'
              : channels.length === 0
                ? `请在 Slack 邀请 ${botName} 入群或于桌面端配置频道白名单。`
                : '可尝试清空搜索词重新查看。'}
          </p>
        </div>
      )
    }

    return (
      <div
        data-slot="contacts-channels-wall"
        className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4"
      >
        {filteredChannels.map((ch) => (
          <article
            key={ch.id}
            data-slot="channel-topic-card"
            className="larry-craft-card flex flex-col gap-3 p-4"
          >
            {/* Channel Name + Plane B Warm-Pool State */}
            <div className="flex items-center justify-between gap-2">
              <strong className="truncate text-[14.5px] font-semibold text-foreground">
                {ch.name}
              </strong>
              {ch.warm_pool.active ? (
                <MossTooltip content={`Plane B 隔离温池运行中 · 剩余 ${ch.warm_pool.remaining_min} 分钟`}>
                  <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-moss-border bg-moss-soft px-2 py-0.5 font-mono text-[11px] font-semibold text-moss-ink tabular-nums">
                    <RiFireFill className="size-3" aria-hidden="true" />
                    <span>{ch.warm_pool.remaining_min}m</span>
                  </span>
                </MossTooltip>
              ) : (
                <MossTooltip content="Plane B 按需待命（收到群消息时自动启动隔离温池）">
                  <span
                    aria-label="按需待命"
                    className="inline-flex size-6 shrink-0 items-center justify-center rounded-full border border-border bg-surface-stage text-subtle"
                  >
                    <RiMoonClearLine className="size-3.5" aria-hidden="true" />
                  </span>
                </MossTooltip>
              )}
            </div>

            {/* Confidentiality & Plane B Isolation Badges */}
            <div className="flex flex-wrap items-center gap-1.5">
              <MossTooltip content="Prompt 严格防套话 + 代码出站层脱敏清洗本机路径、ULID 与内网 IP">
                <span>
                  <StatusPill tone="indigo" size="xs">
                    <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
                    <span>守口如瓶 · 防套话保密</span>
                  </StatusPill>
                </span>
              </MossTooltip>
              <StatusPill tone={ch.warm_pool.active ? 'moss' : 'neutral'} size="xs" dot={ch.warm_pool.active} pulse={ch.warm_pool.active}>
                {ch.warm_pool.active ? 'Plane B 隔离运行' : 'Plane B 待命'}
              </StatusPill>
            </div>

            {/* Framed TOPIC Highlight Box */}
            <div className="rounded-[var(--r-control)] border border-primary-border/50 bg-surface-stage/60 p-3">
              <div className="mb-1 text-[10px] font-bold tracking-wider text-primary-ink uppercase">
                TOPIC
              </div>
              <div className="text-[12.5px] leading-relaxed text-foreground">
                {ch.topic || '暂未设置频道 Topic'}
              </div>
            </div>

            {/* Purpose */}
            <p className="m-0 flex-1 text-xs leading-relaxed text-muted-foreground">
              {ch.purpose || '暂未填写群用途'}
            </p>

            {/* Bottom Bar: Channel Role Mask + Member Count Icon */}
            <div className="flex items-center justify-between gap-2 border-t border-border pt-2.5 text-[11.5px] text-muted-foreground">
              <MossTooltip content="频道面具角色">
                <span className="inline-flex min-w-0 items-center gap-1.5">
                  <RiUserSmileLine className="size-3.5 shrink-0 text-indigo" aria-hidden="true" />
                  <span className="truncate">{ch.role_mask || '默认面具'}</span>
                </span>
              </MossTooltip>
              <MossTooltip content={`频道成员 ${ch.member_count} 人`}>
                <span className="inline-flex shrink-0 items-center gap-1 font-mono text-subtle tabular-nums">
                  <RiGroupLine className="size-3.5" aria-hidden="true" />
                  <span>{ch.member_count}</span>
                </span>
              </MossTooltip>
            </div>
          </article>
        ))}
      </div>
    )
  }

  return (
    <div className="space-y-3.5">
      {slackDisconnected && (colleagues.length > 0 || channels.length > 0) && (
        <div
          role="status"
          data-slot="contacts-slack-off-banner"
          className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-card px-3.5 py-2 text-xs text-muted-foreground shadow-[var(--shadow-card)]"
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
    </div>
  )
}

export interface ContactsPageProps {
  botName?: string
}

/**
 * Legacy standalone ContactsPage kept intact for backwards compatibility;
 * primary navigation now uses TeamPage (`/team`).
 */
export function ContactsPage({ botName = 'Moss' }: Readonly<ContactsPageProps>) {
  const [tab, setTab] = usePersistedState<ContactsTab>('contacts.tab', 'colleagues', {
    validate: isContactsTab,
  })
  const [accessFilter, setAccessFilter] = usePersistedState<ContactsAccessFilter>(
    'team.contacts.accessFilter',
    'all',
    { validate: isContactsAccessFilter },
  )
  const [kindFilter, setKindFilter] = usePersistedState<ContactsKindFilter>(
    'team.contacts.kindFilter',
    'all',
    { validate: isContactsKindFilter },
  )
  const [followedOnly, setFollowedOnly] = usePersistedState<boolean>(
    'team.contacts.followedOnly',
    false,
    { validate: isBoolean },
  )
  const [query, setQuery] = useState('')
  const [data, setData] = useState<ContactsResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [sealEpoch, setSealEpoch] = useState(0)
  const [followingUids, setFollowingUids] = useState<Set<string>>(() => new Set())

  const mountedRef = useRef(true)
  const loadAbortRef = useRef<AbortController | null>(null)
  const searchInput = useComposedInput(query, setQuery, { debounceMs: 180 })

  const load = useCallback(async (options?: { manual?: boolean }) => {
    const manual = options?.manual ?? false
    loadAbortRef.current?.abort()
    const controller = new AbortController()
    loadAbortRef.current = controller

    if (manual) {
      setSealEpoch((e) => e + 1)
    }

    setLoading(true)
    setError(null)
    try {
      const res = await api.getContacts(controller.signal)
      if (controller.signal.aborted || !mountedRef.current) return
      setData(res)
    } catch (err) {
      if (controller.signal.aborted || !mountedRef.current) return
      setError(err instanceof Error ? err.message : '加载通讯名片失败')
    } finally {
      if (loadAbortRef.current === controller) {
        loadAbortRef.current = null
      }
      if (!controller.signal.aborted && mountedRef.current) {
        setLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    mountedRef.current = true
    void load()
    return () => {
      mountedRef.current = false
      loadAbortRef.current?.abort()
    }
  }, [load])

  const colleagues = useMemo(() => data?.colleagues ?? [], [data?.colleagues])
  const channels = useMemo(() => data?.channels ?? [], [data?.channels])
  const workspaceName = data?.slack_team ?? null

  const accessCounts = useMemo(() => {
    let owner = 0
    let whitelisted = 0
    let roster = 0
    for (const c of colleagues) {
      if (c.is_owner) owner += 1
      if (c.is_whitelisted) whitelisted += 1
      else roster += 1
    }
    return { all: colleagues.length, owner, whitelisted, roster }
  }, [colleagues])

  const accessOptions: readonly FacetedFilterOption<ContactsAccessFilter>[] = useMemo(
    () => [
      { value: 'all', label: '全部成员', count: accessCounts.all },
      { value: 'owner', label: 'Owner', dotColor: 'var(--primary)', count: accessCounts.owner },
      {
        value: 'whitelisted',
        label: '白名单授权',
        dotColor: 'var(--moss)',
        count: accessCounts.whitelisted,
      },
      {
        value: 'roster',
        label: '仅工作区归档',
        dotColor: 'var(--subtle)',
        count: accessCounts.roster,
      },
    ],
    [accessCounts],
  )

  const tabs: readonly AdaptiveTabItem<ContactsTab>[] = useMemo(
    () => [
      { value: 'colleagues', label: '同事名片', count: colleagues.length, icon: RiTeamLine },
      { value: 'channels', label: '群组频道', count: channels.length, icon: RiHashtag },
    ],
    [colleagues.length, channels.length],
  )

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="通讯子视图切换"
        items={tabs}
        value={tab}
        onChange={setTab}
      />
    ),
    [tabs, tab],
  )

  const handleToggleFollow = useCallback(
    async (person: ContactColleague, nextFollowed: boolean) => {
      const prevFollowed = Boolean(person.followed)
      setFollowingUids((prev) => {
        const next = new Set(prev)
        next.add(person.uid)
        return next
      })
      setData((prev) =>
        prev
          ? {
              ...prev,
              colleagues: prev.colleagues.map((c) =>
                c.uid === person.uid ? { ...c, followed: nextFollowed } : c,
              ),
            }
          : prev,
      )
      try {
        const res = await api.setContactFollow(person.uid, nextFollowed)
        if (!mountedRef.current) return
        setData((prev) =>
          prev
            ? {
                ...prev,
                colleagues: prev.colleagues.map((c) =>
                  c.uid === person.uid ? { ...c, followed: res.followed } : c,
                ),
              }
            : prev,
        )
        toast.success(res.followed ? `已关注 ${person.name}` : `已取消关注 ${person.name}`)
      } catch (err) {
        if (!mountedRef.current) return
        setData((prev) =>
          prev
            ? {
                ...prev,
                colleagues: prev.colleagues.map((c) =>
                  c.uid === person.uid ? { ...c, followed: prevFollowed } : c,
                ),
              }
            : prev,
        )
        toast.error(err instanceof Error ? err.message : '更新关注状态失败')
      } finally {
        if (mountedRef.current) {
          setFollowingUids((prev) => {
            if (!prev.has(person.uid)) return prev
            const next = new Set(prev)
            next.delete(person.uid)
            return next
          })
        }
      }
    },
    [],
  )

  const hasActiveFilters =
    (tab === 'colleagues' && (accessFilter !== 'all' || kindFilter !== 'all' || followedOnly)) ||
    query.trim() !== '' ||
    searchInput.draft.trim() !== ''

  const handleResetFilters = useCallback(() => {
    setAccessFilter('all')
    setKindFilter('all')
    setFollowedOnly(false)
    searchInput.clear()
    setQuery('')
  }, [setAccessFilter, setKindFilter, setFollowedOnly, searchInput])

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        {tab === 'colleagues' && (
          <FacetedFilter
            compact="lit"
            align="end"
            label="权限"
            value={accessFilter}
            allValue="all"
            onChange={setAccessFilter}
            options={accessOptions}
            icon={<RiShieldUserLine className="size-3.5 shrink-0" aria-hidden="true" />}
          />
        )}

        <HeaderSearch
          mobileIconOnly
          value={searchInput.draft}
          onChange={searchInput.setValue}
          onSubmit={searchInput.commitNow}
          placeholder={tab === 'colleagues' ? '搜索姓名、@账号、ID…' : '搜索频道、Topic…'}
          className="w-auto md:w-48 lg:w-56"
        />

        {hasActiveFilters && (
          <MossTooltip side="bottom" content="重置筛选">
            <button
              type="button"
              aria-label="重置筛选"
              onClick={handleResetFilters}
              className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiCloseLine className="size-3.5" aria-hidden="true" />
            </button>
          </MossTooltip>
        )}

        <MossTooltip
          side="bottom"
          content={
            tab === 'colleagues'
              ? `自动同步 Slack${workspaceName ? ` (${workspaceName})` : ''} 成员头像与身份；非 Owner 私信已锁定，私密备注默认封存不入 DOM。`
              : '实时同步白名单频道的 Topic、群用途、Plane B 隔离温池状态与守口如瓶保密边界。'
          }
        >
          <span
            tabIndex={0}
            aria-label="通讯说明"
            className="hidden size-8 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground sm:inline-flex"
          >
            <RiInformationLine className="size-3.5" aria-hidden="true" />
          </span>
        </MossTooltip>
      </div>
    ),
    [
      tab,
      accessFilter,
      setAccessFilter,
      accessOptions,
      searchInput,
      hasActiveFilters,
      handleResetFilters,
      workspaceName,
    ],
  )

  usePageChrome({
    center: headerCenter,
    right: headerRight,
    layoutMode: 'scroll',
    contentMaxWidth: 'full',
    contentPadding: 'comfortable',
  })
  useDashboardRefresh(() => load({ manual: true }), { mode: 'manual', label: '刷新通讯名片' })

  return (
    <SwapStage activeKey={tab} slot="contacts-tab-stage" className="space-y-3.5">
      <ContactsDirectoryView
        tab={tab}
        botName={botName}
        data={data}
        loading={loading}
        error={error}
        accessFilter={accessFilter}
        kindFilter={kindFilter}
        followedOnly={followedOnly}
        query={query}
        onReload={load}
        onResetFilters={handleResetFilters}
        onKindFilterChange={setKindFilter}
        onFollowedOnlyChange={setFollowedOnly}
        onToggleFollow={handleToggleFollow}
        followingUids={followingUids}
        sealEpoch={sealEpoch}
      />
    </SwapStage>
  )
}
