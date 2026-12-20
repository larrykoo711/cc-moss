import {
  RiChatCheckFill,
  RiChatCheckLine,
  RiCloseLine,
  RiContactsBook2Line,
  RiFilter3Line,
  RiHashtag,
  RiOrganizationChart,
  RiRobot2Line,
  RiStarFill,
  RiStarLine,
  RiUserLine,
} from '@remixicon/react'
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useCapabilities } from '../../components/CapabilitiesContext'
import { CapabilityGate } from '../../components/CapabilityGate'
import { ErrorBoundary } from '../../components/ErrorBoundary'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import {
  AdaptiveTabSwitch,
  ConsoleErrorState,
  FacetedFilter,
  MossTooltip,
  SwapStage,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { useMossEvents } from '../../lib/sse'
import type {
  ChannelRolesInput,
  ContactColleague,
  ContactsResponse,
  TeamTopologyResponse,
} from '../../lib/types'
import { isBoolean, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import {
  ContactsDirectoryView,
  isContactsKindFilter,
  type ContactsKindFilter,
} from '../Contacts/ContactsPage'

const OrgTopologyCanvas = lazy(() =>
  import('./OrgTopologyCanvas').then((m) => ({ default: m.OrgTopologyCanvas })),
)

export type TeamTab = 'org' | 'colleagues' | 'channels'

const isTeamTab = isOneOf<TeamTab>(['org', 'colleagues', 'channels'])

// Module-level SWR caches eliminate route-switch skeleton flicker
let cachedTeamTopology: TeamTopologyResponse | null = null
let cachedTeamContacts: ContactsResponse | null = null

function OrgTopologyCanvasSkeleton() {
  return (
    <div
      aria-busy="true"
      aria-label="团队组织拓扑加载中"
      className="relative flex min-h-0 flex-1 overflow-hidden rounded-[var(--r-panel)] border border-border bg-card"
    >
      <div className="larry-shimmer size-full opacity-55" />
      <div className="larry-shimmer absolute top-3 left-3 h-8 w-52 rounded-[var(--r-control)]" />
    </div>
  )
}

export interface TeamPageProps {
  botName?: string
  initialTab?: TeamTab
  refreshSeq?: number
  onTabChange?: (tab: TeamTab) => void
}

function isTeamTopologyResponse(val: unknown): val is TeamTopologyResponse {
  return (
    typeof val === 'object' &&
    val !== null &&
    'nodes' in val &&
    'stats' in val &&
    Array.isArray((val as TeamTopologyResponse).nodes)
  )
}

function TeamDirectorySearchBridge({
  tab,
  colleagues,
  channels,
  query,
  onQueryChange,
}: Readonly<{
  tab: 'colleagues' | 'channels'
  colleagues: readonly ContactColleague[]
  channels: readonly ContactsResponse['channels'][number][]
  query: string
  onQueryChange: (next: string) => void
}>) {
  const items = useMemo<PageSearchItem[]>(() => {
    if (tab === 'colleagues') {
      return colleagues.map((c) => ({
        id: `colleague:${c.uid}`,
        title: c.name,
        subtitle: [c.username ? `@${c.username}` : '', c.role].filter(Boolean).join(' · ') || c.uid,
        group: 'colleagues',
        badge: c.member_kind === 'agent' ? 'Agent' : c.is_owner ? 'Owner' : '成员',
        keywords: [c.name, c.username ?? '', c.role, c.uid].filter(Boolean),
        icon:
          c.member_kind === 'agent' ? (
            <RiRobot2Line className="size-4" aria-hidden="true" />
          ) : (
            <RiUserLine className="size-4" aria-hidden="true" />
          ),
        onSelect: () => onQueryChange(c.name),
      }))
    }
    return channels.map((ch) => ({
      id: `channel:${ch.id}`,
      title: `#${ch.name}`,
      subtitle: ch.topic || ch.purpose || `${ch.member_count} 位成员`,
      group: 'channels',
      badge: ch.is_member ? '已加入' : '未加入',
      keywords: [ch.name, ch.id, ch.topic, ch.purpose].filter(Boolean),
      icon: <RiHashtag className="size-4" aria-hidden="true" />,
      onSelect: () => onQueryChange(ch.name),
    }))
  }, [tab, colleagues, channels, onQueryChange])

  usePageSearch({
    placeholder: tab === 'colleagues' ? '搜索同事姓名、@账号…' : '搜索 Slack 群组…',
    query,
    onQueryChange,
    items,
    groupLabels: { colleagues: '同事通讯录', channels: 'Slack 群组' },
  })

  return null
}

export function TeamPage({
  botName = 'Moss',
  initialTab,
  refreshSeq = 0,
  onTabChange,
}: Readonly<TeamPageProps>) {
  const caps = useCapabilities()
  const directoryEnabled = caps.host_mode && caps.slack_enabled
  const { isFrozen } = useNetworkFreeze()
  const [persistedTab, setPersistedTab] = usePersistedState<TeamTab>('team.tab', 'org', {
    validate: isTeamTab,
  })
  const [tab, setTab] = useState<TeamTab>(initialTab ?? persistedTab)
  const [topology, setTopology] = useState<TeamTopologyResponse | null>(() => cachedTeamTopology)
  const [topologyLoading, setTopologyLoading] = useState(() => cachedTeamTopology === null)
  const [topologyError, setTopologyError] = useState<string | null>(null)

  const [contacts, setContacts] = useState<ContactsResponse | null>(() => cachedTeamContacts)
  const [contactsLoading, setContactsLoading] = useState(() => cachedTeamContacts === null)
  const [contactsError, setContactsError] = useState<string | null>(null)
  const [sealEpoch, setSealEpoch] = useState(0)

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
  const [joinedOnly, setJoinedOnly] = usePersistedState<boolean>(
    'team.channels.joinedOnly',
    true,
    { validate: isBoolean },
  )
  const [directoryQuery, setDirectoryQuery] = useState('')
  const [followingUids, setFollowingUids] = useState<Set<string>>(() => new Set())

  const [mutating, setMutating] = useState(false)
  const [enrollingSlotIds, setEnrollingSlotIds] = useState<Set<string>>(() => new Set())

  const mountedRef = useRef(true)
  const topologyAbortRef = useRef<AbortController | null>(null)
  const contactsAbortRef = useRef<AbortController | null>(null)
  const sseRefreshTimerRef = useRef<number | null>(null)

  useEffect(() => {
    if (initialTab !== undefined) {
      setTab(initialTab)
      setPersistedTab(initialTab)
    }
  }, [initialTab, setPersistedTab])

  const handleTabChange = useCallback(
    (next: TeamTab) => {
      setTab(next)
      setPersistedTab(next)
      onTabChange?.(next)
    },
    [onTabChange, setPersistedTab],
  )

  const applyTopology = useCallback(
    (
      updater:
        | TeamTopologyResponse
        | null
        | ((prev: TeamTopologyResponse | null) => TeamTopologyResponse | null),
    ) => {
      const next = typeof updater === 'function' ? updater(cachedTeamTopology) : updater
      cachedTeamTopology = next
      if (mountedRef.current) {
        setTopology(next)
      }
    },
    [],
  )

  const applyContacts = useCallback(
    (
      updater:
        | ContactsResponse
        | null
        | ((prev: ContactsResponse | null) => ContactsResponse | null),
    ) => {
      const next = typeof updater === 'function' ? updater(cachedTeamContacts) : updater
      cachedTeamContacts = next
      if (mountedRef.current) {
        setContacts(next)
      }
    },
    [],
  )

  const loadTopology = useCallback(
    async (options?: { silent?: boolean }) => {
      const silent = options?.silent ?? false
      const hasCached = cachedTeamTopology !== null
      topologyAbortRef.current?.abort()
      const controller = new AbortController()
      topologyAbortRef.current = controller

      if (!silent && !hasCached) {
        setTopologyLoading(true)
        setTopologyError(null)
      }
      try {
        const res = await api.teamTopology(controller.signal)
        if (controller.signal.aborted || !mountedRef.current) return
        applyTopology(res)
        setTopologyError(null)
      } catch (err) {
        if (controller.signal.aborted || !mountedRef.current) return
        if (!silent && !hasCached) {
          setTopologyError(err instanceof Error ? err.message : '加载团队协作拓扑失败')
        }
      } finally {
        if (topologyAbortRef.current === controller) {
          topologyAbortRef.current = null
        }
        if (!controller.signal.aborted && mountedRef.current) {
          setTopologyLoading(false)
        }
      }
    },
    [applyTopology],
  )

  const loadContacts = useCallback(
    async (options?: { manual?: boolean; silent?: boolean }) => {
      const manual = options?.manual ?? false
      const silent = options?.silent ?? false
      const hasCached = cachedTeamContacts !== null
      contactsAbortRef.current?.abort()
      const controller = new AbortController()
      contactsAbortRef.current = controller

      if (manual) {
        setSealEpoch((e) => e + 1)
      }
      if (!silent && !hasCached) {
        setContactsLoading(true)
        setContactsError(null)
      }
      try {
        const res = await api.getContacts(controller.signal)
        if (controller.signal.aborted || !mountedRef.current) return
        applyContacts(res)
        setContactsError(null)
      } catch (err) {
        if (controller.signal.aborted || !mountedRef.current) return
        if (!silent && !hasCached) {
          setContactsError(err instanceof Error ? err.message : '加载通讯名片失败')
        }
      } finally {
        if (contactsAbortRef.current === controller) {
          contactsAbortRef.current = null
        }
        if (!controller.signal.aborted && mountedRef.current) {
          setContactsLoading(false)
        }
      }
    },
    [applyContacts],
  )

  useEffect(() => {
    mountedRef.current = true
    void loadTopology({ silent: cachedTeamTopology !== null })
    if (directoryEnabled) {
      void loadContacts({ silent: cachedTeamContacts !== null })
    }
    return () => {
      mountedRef.current = false
      topologyAbortRef.current?.abort()
      contactsAbortRef.current?.abort()
      if (sseRefreshTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(sseRefreshTimerRef.current)
        sseRefreshTimerRef.current = null
      }
    }
  }, [directoryEnabled, loadTopology, loadContacts])

  // SSE reconnect recovery
  useEffect(() => {
    if (refreshSeq <= 0) return
    void loadTopology({ silent: true })
    if (directoryEnabled) {
      void loadContacts({ silent: true })
    }
  }, [refreshSeq, directoryEnabled, loadTopology, loadContacts])

  // Debounced SSE real-time refresh (zero polling, smooth canvas)
  const scheduleSseTopologyRefresh = useCallback(() => {
    if (typeof window === 'undefined') return
    if (sseRefreshTimerRef.current !== null) {
      window.clearTimeout(sseRefreshTimerRef.current)
    }
    sseRefreshTimerRef.current = window.setTimeout(() => {
      sseRefreshTimerRef.current = null
      void loadTopology({ silent: true })
    }, 300)
  }, [loadTopology])

  useMossEvents(
    (event) => {
      if (event.kind === 'team' || event.kind === 'overview') {
        scheduleSseTopologyRefresh()
      }
    },
    { kinds: ['team', 'overview'] },
  )

  const syncAfterMutation = useCallback(
    async (res: TeamTopologyResponse | { ok?: boolean }) => {
      if (isTeamTopologyResponse(res)) {
        applyTopology(res)
      } else {
        await loadTopology({ silent: true })
      }
    },
    [applyTopology, loadTopology],
  )

  const handleEnroll = useCallback(
    async (slotId: string) => {
      setMutating(true)
      setEnrollingSlotIds((prev) => {
        const next = new Set(prev)
        next.add(slotId)
        return next
      })
      try {
        const res = await api.teamEnroll({ slot_id: slotId })
        await syncAfterMutation(res)
        const syncDesc =
          !isTeamTopologyResponse(res) && res.sync_message ? res.sync_message : undefined
        notify.success('已收编入队', { description: syncDesc })
      } catch (err) {
        if (!isNetworkFrozenError(err)) {
          notify.error('收编会话失败', {
            description: err instanceof Error ? err.message : '请稍后重试',
          })
        }
      } finally {
        if (mountedRef.current) {
          setMutating(false)
          setEnrollingSlotIds((prev) => {
            if (!prev.has(slotId)) return prev
            const next = new Set(prev)
            next.delete(slotId)
            return next
          })
        }
      }
    },
    [syncAfterMutation],
  )

  const handleEnrollSelected = useCallback(
    async (slotIds: string[]): Promise<boolean> => {
      if (slotIds.length === 0) return false

      setMutating(true)
      setEnrollingSlotIds(new Set(slotIds))
      const pending = notify.loading(`正在将 ${slotIds.length} 个独立会话加入团队…`, {
        id: 'moss-team-batch-enroll',
      })
      try {
        const results = await Promise.allSettled(
          slotIds.map((slot_id) => api.teamEnroll({ slot_id })),
        )
        const succeeded = results.filter((r) => r.status === 'fulfilled').length
        const failed = results.length - succeeded
        await loadTopology({ silent: true })
        if (failed === 0) {
          pending.settle.success(`已将所选的 ${succeeded} 个会话加入团队`)
          return true
        }
        pending.settle.warning(`部分会话收编失败`, {
          description: `已收编 ${succeeded} 个会话，${failed} 个失败`,
        })
        return false
      } catch (err) {
        pending.settle.error('批量收编失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
        return false
      } finally {
        if (mountedRef.current) {
          setMutating(false)
          setEnrollingSlotIds(new Set())
        }
      }
    },
    [loadTopology],
  )

  const handleUnenroll = useCallback(
    async (slotId: string) => {
      setMutating(true)
      try {
        const res = await api.teamUnenroll(slotId)
        await syncAfterMutation(res)
        notify.info('已移出团队')
      } catch (err) {
        notify.error('移出编队失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [syncAfterMutation],
  )

  const handleUpdateMember = useCallback(
    async (payload: {
      slot_id: string
      parent_slot_id?: string | null
      org_role?: string | null
      team_group?: string | null
    }) => {
      setMutating(true)
      try {
        const res = await api.teamUpdateMember(payload)
        await syncAfterMutation(res)
        const syncDesc =
          !isTeamTopologyResponse(res) &&
          res.sync_status &&
          res.sync_status !== 'already_synced' &&
          res.sync_message
            ? res.sync_message
            : undefined
        notify.success('组织配置已生效', { description: syncDesc })
      } catch (err) {
        notify.error('更新组织配置失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [syncAfterMutation],
  )

  const handleAddLink = useCallback(
    async (payload: {
      from_slot_id: string
      to_slot_id: string
      kind?: 'peer' | 'collaborates_with'
      note?: string | null
    }): Promise<boolean> => {
      setMutating(true)
      try {
        const res = await api.teamAddLink(payload)
        await syncAfterMutation(res)
        notify.success('已建立平级协作连线')
        return true
      } catch (err) {
        notify.error('添加平级协作失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
        return false
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [syncAfterMutation],
  )

  const handleRemoveLink = useCallback(
    async (fromSlotId: string, toSlotId: string) => {
      setMutating(true)
      try {
        const res = await api.teamRemoveLink(fromSlotId, toSlotId)
        await syncAfterMutation(res)
        notify.info('已移除平级协作连线')
      } catch (err) {
        notify.error('移除平级协作失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [syncAfterMutation],
  )

  const handleSyncCharter = useCallback(
    async (slotId: string) => {
      setMutating(true)
      const pending = notify.loading('正在同步团队分工…', { id: `moss-team-sync-${slotId}` })
      try {
        const res = await api.teamSync(slotId, false)
        await loadTopology({ silent: true })
        if (res.synced) {
          pending.settle.success('团队分工已同步', {
            description: res.message ?? '已将最新分工同步给该会话',
          })
          window.setTimeout(() => void loadTopology({ silent: true }), 1800)
        } else {
          pending.settle.info('已排队等待下次同步', {
            description: res.message ?? '当前无法立即同步，将在下次对话时自动生效',
          })
        }
      } catch (err) {
        pending.settle.error('同步团队分工失败', {
          description: err instanceof Error ? err.message : '请确认会话状态后重试',
        })
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [loadTopology],
  )

  const handleToggleStopMute = useCallback(
    async (slotId: string, muted: boolean) => {
      const targetName = topology?.nodes.find((n) => n.slot_id === slotId)?.name ?? slotId
      const applyLocal = (val: boolean) => {
        applyTopology((prev) =>
          prev
            ? {
                ...prev,
                nodes: prev.nodes.map((n) =>
                  n.slot_id === slotId ? { ...n, stop_notify_muted: val } : n,
                ),
              }
            : prev,
        )
      }
      applyLocal(muted)
      setMutating(true)
      try {
        const res = await api.setMemberStopMute(slotId, muted)
        if (!mountedRef.current) return
        applyLocal(res.stop_notify_muted)
        notify.success(
          res.stop_notify_muted
            ? `已静音「${targetName}」的 Stop 完成上报`
            : `已恢复「${targetName}」的 Stop 完成上报`,
        )
      } catch (err) {
        if (!mountedRef.current) return
        applyLocal(!muted)
        notify.error('更新 Stop 静音状态失败', {
          description: err instanceof Error ? err.message : '变更已自动回滚',
        })
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [topology?.nodes, applyTopology],
  )

  const colleagues = useMemo(() => contacts?.colleagues ?? [], [contacts?.colleagues])
  const channels = useMemo(() => contacts?.channels ?? [], [contacts?.channels])

  const kindCounts = useMemo(() => {
    let human = 0
    let agent = 0
    for (const c of colleagues) {
      if (c.member_kind === 'agent') agent += 1
      else human += 1
    }
    return { all: colleagues.length, human, agent }
  }, [colleagues])

  const kindOptions: readonly FacetedFilterOption<ContactsKindFilter>[] = useMemo(
    () => [
      { value: 'all', label: '全部成员', count: kindCounts.all },
      {
        value: 'human',
        label: '真人同事',
        icon: <RiUserLine className="size-3.5 shrink-0 text-moss-ink" aria-hidden="true" />,
        count: kindCounts.human,
      },
      {
        value: 'agent',
        label: 'Agent 同事',
        icon: <RiRobot2Line className="size-3.5 shrink-0 text-indigo-ink" aria-hidden="true" />,
        count: kindCounts.agent,
      },
    ],
    [kindCounts],
  )

  const visibleChannelsCount = useMemo(
    () => (joinedOnly ? channels.filter((c) => c.is_member !== false).length : channels.length),
    [channels, joinedOnly],
  )

  const tabs: readonly AdaptiveTabItem<TeamTab>[] = useMemo(
    () => [
      {
        value: 'org',
        label: '编队',
        count: topology?.stats.total,
        icon: RiOrganizationChart,
      },
      {
        value: 'colleagues',
        label: '同事',
        count: directoryEnabled ? colleagues.length : undefined,
        icon: RiContactsBook2Line,
      },
      {
        value: 'channels',
        label: '群聊',
        count: directoryEnabled ? visibleChannelsCount : undefined,
        icon: RiHashtag,
      },
    ],
    [topology?.stats.total, directoryEnabled, colleagues.length, visibleChannelsCount],
  )

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="伙伴视图切换"
        items={tabs}
        value={tab}
        onChange={handleTabChange}
      />
    ),
    [tabs, tab, handleTabChange],
  )

  const handleToggleFollow = useCallback(
    async (person: ContactColleague, nextFollowed: boolean) => {
      const prevFollowed = Boolean(person.followed)
      setFollowingUids((prev) => {
        const next = new Set(prev)
        next.add(person.uid)
        return next
      })
      const applyFollow = (val: boolean) => {
        applyContacts((prev) =>
          prev
            ? {
                ...prev,
                colleagues: prev.colleagues.map((c) =>
                  c.uid === person.uid ? { ...c, followed: val } : c,
                ),
              }
            : prev,
        )
        applyTopology((prev) =>
          prev
            ? {
                ...prev,
                slack_colleagues: prev.slack_colleagues.map((c) =>
                  c.uid === person.uid ? { ...c, followed: val } : c,
                ),
              }
            : prev,
        )
      }
      applyFollow(nextFollowed)
      try {
        const res = await api.setContactFollow(person.uid, nextFollowed)
        if (!mountedRef.current) return
        applyFollow(res.followed)
        notify.success(res.followed ? `已关注 ${person.name}` : `已取消关注 ${person.name}`)
        void loadTopology({ silent: true })
      } catch (err) {
        if (!mountedRef.current) return
        applyFollow(prevFollowed)
        notify.error('更新关注状态失败', {
          description: err instanceof Error ? err.message : '变更已回滚',
        })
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
    [applyContacts, applyTopology, loadTopology],
  )

  const handleSaveChannelRoles = useCallback(
    async (channelId: string, payload: ChannelRolesInput) => {
      try {
        const res = await api.setChannelRoles(channelId, payload)
        if (!mountedRef.current) return
        applyContacts((prev) =>
          prev
            ? {
                ...prev,
                channels: prev.channels.map((ch) =>
                  ch.id === channelId
                    ? {
                        ...ch,
                        role_members: res.members,
                        role_reviewers: res.reviewers,
                      }
                    : ch,
                ),
              }
            : prev,
        )
        notify.success('频道对话权限已保存')
        void loadTopology({ silent: true })
      } catch (err) {
        notify.error('保存频道权限配置失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
        throw err
      }
    },
    [applyContacts, loadTopology],
  )

  const handleResetFilters = useCallback(() => {
    setKindFilter('all')
    setFollowedOnly(false)
    setJoinedOnly(true)
    setDirectoryQuery('')
  }, [setKindFilter, setFollowedOnly, setJoinedOnly])

  const hasDirectoryFilters =
    (tab === 'colleagues' && (kindFilter !== 'all' || followedOnly)) ||
    (tab === 'channels' && !joinedOnly) ||
    directoryQuery.trim() !== ''

  const headerRight = useMemo(() => {
    if (tab === 'org' || !directoryEnabled) {
      return undefined
    }

    return (
      <div className="flex items-center gap-1.5">
        {tab === 'colleagues' && (
          <>
            <FacetedFilter
              compact="lit"
              align="end"
              label="成员类型"
              value={kindFilter}
              allValue="all"
              onChange={setKindFilter}
              options={kindOptions}
              icon={<RiFilter3Line className="size-3.5 shrink-0" aria-hidden="true" />}
            />

            <MossTooltip
              side="bottom"
              content={followedOnly ? '显示全部成员' : '仅看已关注'}
            >
              <button
                type="button"
                data-slot="contacts-followed-filter"
                aria-pressed={followedOnly}
                aria-label={followedOnly ? '仅看已关注（点击显示全部成员）' : '仅看已关注'}
                onClick={() => setFollowedOnly(!followedOnly)}
                className={[
                  'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                  followedOnly
                    ? 'border-amber bg-amber text-primary-foreground shadow-2xs'
                    : 'border-border bg-card text-muted-foreground hover:border-amber-border hover:bg-amber-soft/50 hover:text-amber-ink',
                ].join(' ')}
              >
                {followedOnly ? (
                  <RiStarFill className="size-3.5" aria-hidden="true" />
                ) : (
                  <RiStarLine className="size-3.5" aria-hidden="true" />
                )}
              </button>
            </MossTooltip>
          </>
        )}

        {tab === 'channels' && (
          <MossTooltip
            side="bottom"
            content={
              joinedOnly ? '仅看已加入的群组（点击查看全部）' : '已显示全部工作区群组'
            }
          >
            <button
              type="button"
              data-slot="channels-joined-filter"
              aria-pressed={joinedOnly}
              aria-label={joinedOnly ? '仅看已加入的群组' : '已显示全部工作区群组'}
              onClick={() => setJoinedOnly(!joinedOnly)}
              className={[
                'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                joinedOnly
                  ? 'border-primary bg-primary text-primary-foreground shadow-2xs hover:bg-primary-hover'
                  : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
              ].join(' ')}
            >
              {joinedOnly ? (
                <RiChatCheckFill className="size-3.5" aria-hidden="true" />
              ) : (
                <RiChatCheckLine className="size-3.5" aria-hidden="true" />
              )}
            </button>
          </MossTooltip>
        )}

        {hasDirectoryFilters && (
          <MossTooltip side="bottom" content="重置筛选">
            <button
              type="button"
              aria-label="重置筛选"
              onClick={handleResetFilters}
              className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiCloseLine className="size-3.5" aria-hidden="true" />
            </button>
          </MossTooltip>
        )}
      </div>
    )
  }, [
    tab,
    directoryEnabled,
    kindFilter,
    setKindFilter,
    kindOptions,
    followedOnly,
    setFollowedOnly,
    joinedOnly,
    setJoinedOnly,
    hasDirectoryFilters,
    handleResetFilters,
  ])

  usePageChrome({
    center: headerCenter,
    right: headerRight,
    layoutMode: tab === 'org' ? 'fixed' : 'scroll',
    contentMaxWidth: 'full',
    contentPadding: tab === 'org' ? 'compact' : 'comfortable',
  })

  useDashboardRefresh(
    async () => {
      if (tab === 'org') {
        await loadTopology({ silent: true })
      } else if (directoryEnabled) {
        await loadContacts({ manual: true })
      }
    },
    {
      mode: tab === 'org' ? 'auto' : 'manual',
      label: tab === 'org' ? '刷新团队拓扑' : '刷新团队通讯录',
    },
  )

  const renderOrgTab = () => {
    if (topologyError && !topology) {
      return (
        <ConsoleErrorState
          variant="container"
          title="编队拓扑暂时没加载出来"
          error={topologyError}
          onRetry={() => void loadTopology()}
          className="flex-1"
        />
      )
    }

    if (topologyLoading && !topology) {
      return <OrgTopologyCanvasSkeleton />
    }

    if (!topology) return null

    return (
      <ErrorBoundary resetKey={tab} title="协作拓扑画布异常">
        <Suspense fallback={<OrgTopologyCanvasSkeleton />}>
          <OrgTopologyCanvas
            data={topology}
            mutating={mutating || isFrozen}
            readOnly={!caps.host_mode}
            slackEnabled={caps.slack_enabled}
            enrollingSlotIds={enrollingSlotIds}
            onEnroll={handleEnroll}
            onEnrollSelected={handleEnrollSelected}
            onUnenroll={handleUnenroll}
            onUpdateMember={handleUpdateMember}
            onAddLink={handleAddLink}
            onRemoveLink={handleRemoveLink}
            onSyncCharter={handleSyncCharter}
            onToggleStopMute={handleToggleStopMute}
          />
        </Suspense>
      </ErrorBoundary>
    )
  }

  return (
    <SwapStage
      activeKey={tab}
      slot="team-tab-stage"
      className={tab === 'org' ? 'flex min-h-0 flex-1 flex-col' : 'space-y-3.5'}
    >
      {tab === 'org' ? (
        renderOrgTab()
      ) : !directoryEnabled ? (
        <CapabilityGate
          capability={caps.host_mode ? 'slack' : 'host_mode'}
          feature="team"
        />
      ) : (
        <>
          <TeamDirectorySearchBridge
            tab={tab}
            colleagues={colleagues}
            channels={channels}
            query={directoryQuery}
            onQueryChange={setDirectoryQuery}
          />
          <ContactsDirectoryView
            tab={tab}
            botName={botName}
            data={contacts}
            loading={contactsLoading}
            error={contactsError}
            kindFilter={kindFilter}
            followedOnly={followedOnly}
            joinedOnly={joinedOnly}
            query={directoryQuery}
            onReload={loadContacts}
            onResetFilters={handleResetFilters}
            onToggleFollow={handleToggleFollow}
            onSaveChannelRoles={handleSaveChannelRoles}
            followingUids={followingUids}
            sealEpoch={sealEpoch}
          />
        </>
      )}
    </SwapStage>
  )
}
