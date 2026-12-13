import {
  RiCloseLine,
  RiContactsBook2Line,
  RiHashtag,
  RiInformationLine,
  RiOrganizationChart,
  RiRefreshLine,
  RiShieldUserLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { toast } from 'sonner'
import { usePageChrome } from '../../components/HeaderSlotContext'
import {
  AdaptiveTabSwitch,
  FacetedFilter,
  HeaderSearch,
  MossTooltip,
  SwapStage,
  useComposedInput,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { useMossEvents } from '../../lib/sse'
import type { ContactColleague, ContactsResponse, TeamTopologyResponse } from '../../lib/types'
import { isBoolean, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import {
  ContactsDirectoryView,
  isContactsAccessFilter,
  isContactsKindFilter,
  type ContactsAccessFilter,
  type ContactsKindFilter,
} from '../Contacts/ContactsPage'
import { OrgTopologyCanvas } from './OrgTopologyCanvas'

export type TeamTab = 'org' | 'colleagues' | 'channels'

const isTeamTab = isOneOf<TeamTab>(['org', 'colleagues', 'channels'])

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

export function TeamPage({
  botName = 'Moss',
  initialTab,
  refreshSeq = 0,
  onTabChange,
}: Readonly<TeamPageProps>) {
  const [persistedTab, setPersistedTab] = usePersistedState<TeamTab>('team.tab', 'org', {
    validate: isTeamTab,
  })
  const [tab, setTab] = useState<TeamTab>(initialTab ?? persistedTab)
  const [topology, setTopology] = useState<TeamTopologyResponse | null>(null)
  const [topologyLoading, setTopologyLoading] = useState(true)
  const [topologyError, setTopologyError] = useState<string | null>(null)

  const [contacts, setContacts] = useState<ContactsResponse | null>(null)
  const [contactsLoading, setContactsLoading] = useState(true)
  const [contactsError, setContactsError] = useState<string | null>(null)
  const [sealEpoch, setSealEpoch] = useState(0)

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
  const [directoryQuery, setDirectoryQuery] = useState('')
  const [followingUids, setFollowingUids] = useState<Set<string>>(() => new Set())

  const [mutating, setMutating] = useState(false)
  const [enrollingSlotIds, setEnrollingSlotIds] = useState<Set<string>>(() => new Set())

  const mountedRef = useRef(true)
  const topologyAbortRef = useRef<AbortController | null>(null)
  const contactsAbortRef = useRef<AbortController | null>(null)
  const sseRefreshTimerRef = useRef<number | null>(null)

  const searchInput = useComposedInput(directoryQuery, setDirectoryQuery, { debounceMs: 180 })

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

  const loadTopology = useCallback(async (options?: { silent?: boolean }) => {
    const silent = options?.silent ?? false
    topologyAbortRef.current?.abort()
    const controller = new AbortController()
    topologyAbortRef.current = controller

    if (!silent) {
      setTopologyLoading(true)
      setTopologyError(null)
    }
    try {
      const res = await api.teamTopology(controller.signal)
      if (controller.signal.aborted || !mountedRef.current) return
      setTopology(res)
      setTopologyError(null)
    } catch (err) {
      if (controller.signal.aborted || !mountedRef.current) return
      if (!silent) {
        setTopologyError(err instanceof Error ? err.message : '加载团队协作拓扑失败')
      }
    } finally {
      if (topologyAbortRef.current === controller) {
        topologyAbortRef.current = null
      }
      if (!controller.signal.aborted && mountedRef.current && !silent) {
        setTopologyLoading(false)
      }
    }
  }, [])

  const loadContacts = useCallback(async (options?: { manual?: boolean; silent?: boolean }) => {
    const manual = options?.manual ?? false
    const silent = options?.silent ?? false
    contactsAbortRef.current?.abort()
    const controller = new AbortController()
    contactsAbortRef.current = controller

    if (manual) {
      setSealEpoch((e) => e + 1)
    }
    if (!silent) {
      setContactsLoading(true)
      setContactsError(null)
    }
    try {
      const res = await api.getContacts(controller.signal)
      if (controller.signal.aborted || !mountedRef.current) return
      setContacts(res)
      setContactsError(null)
    } catch (err) {
      if (controller.signal.aborted || !mountedRef.current) return
      if (!silent) {
        setContactsError(err instanceof Error ? err.message : '加载通讯名片失败')
      }
    } finally {
      if (contactsAbortRef.current === controller) {
        contactsAbortRef.current = null
      }
      if (!controller.signal.aborted && mountedRef.current && !silent) {
        setContactsLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    mountedRef.current = true
    void loadTopology()
    void loadContacts()
    return () => {
      mountedRef.current = false
      topologyAbortRef.current?.abort()
      contactsAbortRef.current?.abort()
      if (sseRefreshTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(sseRefreshTimerRef.current)
        sseRefreshTimerRef.current = null
      }
    }
  }, [loadTopology, loadContacts])

  // SSE reconnect recovery
  useEffect(() => {
    if (refreshSeq <= 0) return
    void loadTopology({ silent: true })
    void loadContacts({ silent: true })
  }, [refreshSeq, loadTopology, loadContacts])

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
        if (mountedRef.current) setTopology(res)
      } else {
        await loadTopology({ silent: true })
      }
    },
    [loadTopology],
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
        const syncMsg =
          !isTeamTopologyResponse(res) && res.sync_message ? ` · ${res.sync_message}` : ''
        toast.success(`已收编入队${syncMsg}`)
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '收编会话失败')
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
      try {
        const results = await Promise.allSettled(
          slotIds.map((slot_id) => api.teamEnroll({ slot_id })),
        )
        const succeeded = results.filter((r) => r.status === 'fulfilled').length
        const failed = results.length - succeeded
        await loadTopology({ silent: true })
        if (failed === 0) {
          toast.success(`已收编所选的 ${succeeded} 个游离会话`)
          return true
        }
        toast.warning(`已收编 ${succeeded} 个会话，${failed} 个失败`)
        return false
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '批量收编失败')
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
        toast.info('已移出编队，该会话转为游离状态')
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '移出编队失败')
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
        const syncMsg =
          !isTeamTopologyResponse(res) && res.sync_status && res.sync_status !== 'already_synced' && res.sync_message
            ? ` · ${res.sync_message}`
            : ''
        toast.success(`组织配置已生效${syncMsg}`)
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '更新组织配置失败')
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
        toast.success('已建立平级协作连线')
        return true
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '添加平级协作失败')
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
        toast.info('已移除平级协作连线')
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '移除平级协作失败')
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [syncAfterMutation],
  )

  const handleSyncCharter = useCallback(
    async (slotId: string) => {
      setMutating(true)
      try {
        const res = await api.teamSync(slotId, false)
        await loadTopology({ silent: true })
        if (res.synced) {
          toast.success(res.message ?? '已推送组织同步至目标会话')
          window.setTimeout(() => void loadTopology({ silent: true }), 1800)
        } else {
          toast.info(res.message ?? '当前无法立即同步，将在下次对话时自动加载')
        }
      } catch (err) {
        toast.error(err instanceof Error ? err.message : '同步组织任命书失败')
      } finally {
        if (mountedRef.current) setMutating(false)
      }
    },
    [loadTopology],
  )

  const colleagues = useMemo(() => contacts?.colleagues ?? [], [contacts?.colleagues])
  const channels = useMemo(() => contacts?.channels ?? [], [contacts?.channels])
  const workspaceName = contacts?.slack_team ?? topology?.moss_kube.slack_team ?? null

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

  const tabs: readonly AdaptiveTabItem<TeamTab>[] = useMemo(
    () => [
      {
        value: 'org',
        label: '协作',
        count: topology?.stats.total,
        icon: RiOrganizationChart,
      },
      {
        value: 'colleagues',
        label: '通讯录',
        count: colleagues.length,
        icon: RiContactsBook2Line,
      },
      {
        value: 'channels',
        label: '群组',
        count: channels.length,
        icon: RiHashtag,
      },
    ],
    [topology?.stats.total, colleagues.length, channels.length],
  )

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="团队子视图切换"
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
        setContacts((prev) =>
          prev
            ? {
                ...prev,
                colleagues: prev.colleagues.map((c) =>
                  c.uid === person.uid ? { ...c, followed: val } : c,
                ),
              }
            : prev,
        )
        setTopology((prev) =>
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
        toast.success(
          res.followed
            ? `已关注 ${person.name}（可在协作拓扑中显示）`
            : `已取消关注 ${person.name}`,
        )
        void loadTopology({ silent: true })
      } catch (err) {
        if (!mountedRef.current) return
        applyFollow(prevFollowed)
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
    [loadTopology],
  )

  const handleResetFilters = useCallback(() => {
    setAccessFilter('all')
    setKindFilter('all')
    setFollowedOnly(false)
    searchInput.clear()
    setDirectoryQuery('')
  }, [setAccessFilter, setKindFilter, setFollowedOnly, searchInput])

  const hasDirectoryFilters =
    (tab === 'colleagues' && (accessFilter !== 'all' || kindFilter !== 'all' || followedOnly)) ||
    directoryQuery.trim() !== '' ||
    searchInput.draft.trim() !== ''

  const headerRight = useMemo(() => {
    if (tab === 'org') {
      return (
        <MossTooltip
          side="bottom"
          content="展示 Owner → moss-kube → 本机编队会话及 Slack 协作网；点击任意节点可编辑上下平级关系与收编游离会话。"
        >
          <span
            tabIndex={0}
            aria-label="团队拓扑说明"
            className="inline-flex size-8 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground"
          >
            <RiInformationLine className="size-3.5" aria-hidden="true" />
          </span>
        </MossTooltip>
      )
    }

    return (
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

        {hasDirectoryFilters && (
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
              ? `自动同步 Slack${workspaceName ? ` (${workspaceName})` : ''} 真人/Agent 同事档案；非 Owner 私信已锁定，私密备注默认封存不入 DOM。`
              : '实时同步授权群组的 Topic、Plane B 隔离温池状态与守口如瓶保密策略。'
          }
        >
          <span
            tabIndex={0}
            aria-label="团队说明"
            className="hidden size-8 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground sm:inline-flex"
          >
            <RiInformationLine className="size-3.5" aria-hidden="true" />
          </span>
        </MossTooltip>
      </div>
    )
  }, [
    tab,
    accessFilter,
    setAccessFilter,
    accessOptions,
    searchInput,
    hasDirectoryFilters,
    handleResetFilters,
    workspaceName,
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
      } else {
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
        <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-5 text-xs text-crimson-ink">
          <div className="font-semibold">团队组织拓扑加载失败</div>
          <p className="mt-1 opacity-90">{topologyError}</p>
          <button
            type="button"
            onClick={() => void loadTopology()}
            className="mt-3 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-3 py-1.5 font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )
    }

    if (topologyLoading && !topology) {
      return (
        <div className="flex min-h-0 flex-1 flex-col gap-3">
          <div className="larry-shimmer h-12 rounded-[var(--r-card)]" />
          <div className="larry-shimmer flex-1 rounded-[var(--r-panel)]" />
        </div>
      )
    }

    if (!topology) return null

    return (
      <OrgTopologyCanvas
        data={topology}
        mutating={mutating}
        enrollingSlotIds={enrollingSlotIds}
        onEnroll={handleEnroll}
        onEnrollSelected={handleEnrollSelected}
        onUnenroll={handleUnenroll}
        onUpdateMember={handleUpdateMember}
        onAddLink={handleAddLink}
        onRemoveLink={handleRemoveLink}
        onSyncCharter={handleSyncCharter}
      />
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
      ) : (
        <ContactsDirectoryView
          tab={tab}
          botName={botName}
          data={contacts}
          loading={contactsLoading}
          error={contactsError}
          accessFilter={accessFilter}
          kindFilter={kindFilter}
          followedOnly={followedOnly}
          query={directoryQuery}
          onReload={loadContacts}
          onResetFilters={handleResetFilters}
          onKindFilterChange={setKindFilter}
          onFollowedOnlyChange={setFollowedOnly}
          onToggleFollow={handleToggleFollow}
          followingUids={followingUids}
          sealEpoch={sealEpoch}
        />
      )}
    </SwapStage>
  )
}
