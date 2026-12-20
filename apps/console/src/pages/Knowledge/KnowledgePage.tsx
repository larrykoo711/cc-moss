import {
  RiBookOpenLine,
  RiCloseLine,
  RiEyeLine,
  RiPriceTag3Line,
  RiShieldKeyholeLine,
  RiUserHeartLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useCapabilities } from '../../components/CapabilitiesContext'
import { CapabilityGate } from '../../components/CapabilityGate'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { usePageSearch } from '../../components/PageSearchContext'
import {
  AdaptiveTabSwitch,
  FacetedFilter,
  MossTooltip,
  SwapStage,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import type {
  IdentityInfo,
  KnowledgeMemoryResponse,
  KnowledgePersonaResponse,
} from '../../lib/types'
import { isNonEmptyString, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { MemoryMasonry } from './MemoryMasonry'
import { PersonaMasonry } from './PersonaMasonry'

export type KnowledgeTab = 'memory' | 'persona'

const isKnowledgeTab = isOneOf<KnowledgeTab>(['memory', 'persona'])

// Module-level SWR caches prevent route-switch flicker and header badge jumps
let cachedKnowledgePersona: KnowledgePersonaResponse | null = null
let cachedMemoryMeta: {
  count: number
  categories: string[]
  channels: KnowledgeMemoryResponse['available_channels']
} | null = null

export interface KnowledgePageProps {
  botName?: string
  identity?: IdentityInfo | null
  initialTab?: KnowledgeTab
  onTabChange?: (tab: KnowledgeTab) => void
  onRefreshIdentity?: (signal?: AbortSignal) => Promise<void> | void
}

export function KnowledgePage({
  botName = 'Moss',
  identity: identityProp,
  initialTab,
  onTabChange,
  onRefreshIdentity,
}: Readonly<KnowledgePageProps>) {
  const caps = useCapabilities()
  const [persistedTab, setPersistedTab] = usePersistedState<KnowledgeTab>('knowledge.tab', 'memory', {
    validate: isKnowledgeTab,
  })
  const [tab, setTab] = useState<KnowledgeTab>(initialTab ?? persistedTab)

  useEffect(() => {
    if (initialTab !== undefined) {
      setTab(initialTab)
      setPersistedTab(initialTab)
    }
  }, [initialTab, setPersistedTab])

  const handleTabChange = useCallback(
    (next: KnowledgeTab) => {
      setTab(next)
      setPersistedTab(next)
      onTabChange?.(next)
    },
    [onTabChange, setPersistedTab],
  )
  const [memoryCount, setMemoryCount] = useState<number>(() => cachedMemoryMeta?.count ?? 0)
  const [scope, setScope] = usePersistedState<string>('knowledge.memory.scope', 'owner', {
    validate: isNonEmptyString,
  })
  const [category, setCategory] = usePersistedState<string>('knowledge.memory.category', '全部', {
    validate: isNonEmptyString,
  })
  const [query, setQuery] = useState<string>('')
  const [categories, setCategories] = useState<string[]>(
    () => cachedMemoryMeta?.categories ?? ['全部'],
  )
  const [availableChannels, setAvailableChannels] = useState<
    KnowledgeMemoryResponse['available_channels']
  >(() => cachedMemoryMeta?.channels ?? [])

  const [fetchedIdentity, setFetchedIdentity] = useState<IdentityInfo | null>(null)
  const [persona, setPersona] = useState<KnowledgePersonaResponse | null>(
    () => cachedKnowledgePersona,
  )
  const [personaLoading, setPersonaLoading] = useState<boolean>(
    () => cachedKnowledgePersona === null,
  )
  const [personaError, setPersonaError] = useState<string | null>(null)
  const [memoryRefreshTick, setMemoryRefreshTick] = useState<number>(0)
  const personaAbortRef = useRef<AbortController | null>(null)
  const identityAbortRef = useRef<AbortController | null>(null)

  const loadIdentity = useCallback(
    async (signal?: AbortSignal) => {
      if (identityProp !== undefined) return
      identityAbortRef.current?.abort()
      const controller = signal ? null : new AbortController()
      if (controller) identityAbortRef.current = controller
      const effectiveSignal = signal ?? controller?.signal
      try {
        const res = await api.getIdentity(effectiveSignal)
        if (!effectiveSignal?.aborted) {
          setFetchedIdentity(res)
        }
      } catch {
        // Non-fatal: fallback gracefully to botName and identity_drift
      } finally {
        if (controller && identityAbortRef.current === controller) {
          identityAbortRef.current = null
        }
      }
    },
    [identityProp],
  )

  const loadPersona = useCallback(
    async (signal?: AbortSignal, options?: { silent?: boolean }) => {
      const silent = options?.silent ?? cachedKnowledgePersona !== null
      personaAbortRef.current?.abort()
      const controller = signal ? null : new AbortController()
      if (controller) personaAbortRef.current = controller
      const effectiveSignal = signal ?? controller?.signal

      if (!silent) {
        setPersonaLoading(true)
        setPersonaError(null)
      }
      try {
        const res = await api.getKnowledgePersona(effectiveSignal)
        if (!effectiveSignal?.aborted) {
          cachedKnowledgePersona = res
          setPersona(res)
          setPersonaError(null)
        }
      } catch (err) {
        if (effectiveSignal?.aborted) return
        if (!silent) {
          setPersonaError(err instanceof Error ? err.message : '加载人格档案失败')
        }
      } finally {
        if (controller && personaAbortRef.current === controller) {
          personaAbortRef.current = null
        }
        if (!effectiveSignal?.aborted) {
          setPersonaLoading(false)
        }
      }
    },
    [],
  )

  // Fetch persona on mount; revalidate silently when cached (skipped when host_mode is off)
  useEffect(() => {
    if (!caps.host_mode) return
    const controller = new AbortController()
    void loadPersona(controller.signal, { silent: cachedKnowledgePersona !== null })
    if (identityProp === undefined) {
      void loadIdentity(controller.signal)
    }
    return () => {
      controller.abort()
      personaAbortRef.current?.abort()
      identityAbortRef.current?.abort()
    }
  }, [caps.host_mode, loadPersona, loadIdentity, identityProp])

  const handleMemoryDocSaved = useCallback(() => {
    setMemoryRefreshTick((t) => t + 1)
  }, [])

  const handlePersonaDocSaved = useCallback(() => {
    void loadPersona(undefined, { silent: cachedKnowledgePersona !== null })
  }, [loadPersona])

  const handleGlobalRefresh = useCallback(async () => {
    if (!caps.host_mode) return
    setMemoryRefreshTick((t) => t + 1)
    const refreshId = onRefreshIdentity ? onRefreshIdentity() : loadIdentity()
    await Promise.all([
      loadPersona(undefined, { silent: cachedKnowledgePersona !== null }),
      refreshId,
    ])
  }, [caps.host_mode, loadPersona, loadIdentity, onRefreshIdentity])

  useDashboardRefresh(handleGlobalRefresh, { mode: 'manual', label: '刷新记忆与人设' })

  const handleMemoryMeta = useCallback(
    (meta: {
      count: number
      categories: string[]
      availableChannels: KnowledgeMemoryResponse['available_channels']
      budgets: KnowledgeMemoryResponse['budgets'] | null
    }) => {
      setMemoryCount(meta.count)
      setCategories(meta.categories)
      const nextChannels =
        meta.availableChannels.length > 0
          ? meta.availableChannels
          : (cachedMemoryMeta?.channels ?? [])
      if (meta.availableChannels.length > 0) {
        setAvailableChannels(meta.availableChannels)
      }
      cachedMemoryMeta = {
        count: meta.count,
        categories: meta.categories,
        channels: nextChannels,
      }
    },
    [],
  )

  const hasMemoryFilters =
    scope !== 'owner' || category !== '全部' || query.trim() !== ''

  const handleResetFilters = useCallback(() => {
    setScope('owner')
    setCategory('全部')
    setQuery('')
  }, [setScope, setCategory])

  usePageSearch({
    placeholder: tab === 'memory' ? '搜索记忆文档…' : '搜索记忆与人设…',
    query: tab === 'memory' ? query : '',
    onQueryChange: tab === 'memory' ? setQuery : undefined,
  })

  const tabs: readonly AdaptiveTabItem<KnowledgeTab>[] = useMemo(
    () => [
      {
        value: 'memory',
        label: '记忆',
        count: memoryCount,
        icon: RiBookOpenLine,
      },
      {
        value: 'persona',
        label: '人设',
        count: persona?.cards.length ?? 0,
        icon: RiUserHeartLine,
      },
    ],
    [memoryCount, persona?.cards.length],
  )

  const categoryOptions: readonly FacetedFilterOption<string>[] = useMemo(
    () => categories.map((cat) => ({ value: cat, label: cat })),
    [categories],
  )

  const scopeItems: readonly AdaptiveTabItem<string>[] = useMemo(() => {
    if (availableChannels.length === 0) return []
    return [
      { value: 'owner', label: 'Owner', icon: RiEyeLine },
      ...availableChannels.slice(0, 2).map((ch) => ({
        value: `channel:${ch.id}`,
        label: ch.name,
        icon: RiShieldKeyholeLine,
      })),
    ]
  }, [availableChannels])

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="记忆视图切换"
        items={tabs}
        value={tab}
        onChange={handleTabChange}
      />
    ),
    [tabs, tab, handleTabChange],
  )

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        {tab === 'memory' && (
          <>
            {scopeItems.length > 0 && (
              <>
                <div className="hidden w-fit shrink-0 sm:block">
                  <AdaptiveTabSwitch
                    size="sm"
                    variant="segmented"
                    collapseStrategy="md"
                    align="end"
                    label="切换记忆检索视角"
                    items={scopeItems}
                    value={scope}
                    onChange={setScope}
                    className="w-fit"
                  />
                </div>
                <div className="sm:hidden">
                  <FacetedFilter
                    compact="lit"
                    align="end"
                    label="检索视角"
                    ariaLabel="切换记忆检索视角"
                    value={scope}
                    allValue="owner"
                    onChange={setScope}
                    options={scopeItems.map((it) => ({ value: it.value, label: it.label }))}
                    icon={<RiEyeLine className="size-3.5 shrink-0" aria-hidden="true" />}
                  />
                </div>
              </>
            )}

            <FacetedFilter
              compact="lit"
              align="end"
              label="分类"
              value={category}
              allValue="全部"
              onChange={setCategory}
              options={categoryOptions}
              icon={<RiPriceTag3Line className="size-3.5 shrink-0" aria-hidden="true" />}
            />

            {hasMemoryFilters && (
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
          </>
        )}
      </div>
    ),
    [
      tab,
      scopeItems,
      scope,
      setScope,
      category,
      setCategory,
      categoryOptions,
      hasMemoryFilters,
      handleResetFilters,
    ],
  )

  usePageChrome({
    center: caps.host_mode ? headerCenter : undefined,
    right: caps.host_mode && tab === 'memory' ? headerRight : undefined,
    layoutMode: 'scroll',
    contentMaxWidth: 'full',
    contentPadding: 'comfortable',
  })

  if (!caps.host_mode) {
    return <CapabilityGate capability="host_mode" feature="memory" />
  }

  const resolvedIdentity = identityProp ?? fetchedIdentity

  return (
    <SwapStage activeKey={tab} slot="knowledge-tab-stage">
      {tab === 'memory' ? (
        <MemoryMasonry
          botName={resolvedIdentity?.name || botName}
          scope={scope}
          category={category}
          query={query}
          refreshTick={memoryRefreshTick}
          onResetFilters={handleResetFilters}
          onMetaChange={handleMemoryMeta}
          onDocSaved={handleMemoryDocSaved}
        />
      ) : (
        <PersonaMasonry
          botName={resolvedIdentity?.name || botName}
          identity={resolvedIdentity}
          identityDrift={persona?.identity_drift ?? null}
          cards={persona?.cards ?? []}
          loading={personaLoading}
          error={personaError}
          onDocSaved={handlePersonaDocSaved}
          onPersonaSynced={() => void handleGlobalRefresh()}
          onRetry={() => void loadPersona(undefined, { silent: false })}
        />
      )}
    </SwapStage>
  )
}
