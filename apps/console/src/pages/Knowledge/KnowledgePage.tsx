import {
  RiBookOpenLine,
  RiCloseLine,
  RiDatabase2Line,
  RiEyeLine,
  RiPriceTag3Line,
  RiShieldKeyholeLine,
  RiUserHeartLine,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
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
import type { KnowledgeMemoryResponse, KnowledgePersonaResponse } from '../../lib/types'
import { isNonEmptyString, isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { MemoryMasonry } from './MemoryMasonry'
import { PersonaMasonry } from './PersonaMasonry'

type KnowledgeTab = 'memory' | 'persona'

const isKnowledgeTab = isOneOf<KnowledgeTab>(['memory', 'persona'])

export interface KnowledgePageProps {
  botName?: string
}

function KnowledgeIndexPopover({
  budgets,
}: Readonly<{ budgets: KnowledgeMemoryResponse['budgets'] }>) {
  const [open, setOpen] = useState(false)
  const contentRef = useRef<HTMLDivElement>(null)

  const memPct = Math.min(
    100,
    Math.round((budgets.memory_chars / Math.max(1, budgets.memory_max)) * 100),
  )
  const userPct = Math.min(
    100,
    Math.round((budgets.user_chars / Math.max(1, budgets.user_max)) * 100),
  )

  return (
    <PopoverPrimitive.Root open={open} onOpenChange={setOpen}>
      <MossTooltip side="bottom" content="索引与记忆配额" disabled={open}>
        <PopoverPrimitive.Trigger asChild>
          <button
            type="button"
            aria-label={`记忆索引 ${budgets.indexed_docs} 篇，点击查看配额详情`}
            className="hidden h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card px-2 font-mono text-[11px] font-medium text-muted-foreground tabular-nums transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink xl:inline-flex"
          >
            <RiDatabase2Line className="size-3.5 text-moss" aria-hidden="true" />
            <span>{budgets.indexed_docs}</span>
          </button>
        </PopoverPrimitive.Trigger>
      </MossTooltip>

      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          ref={contentRef}
          tabIndex={-1}
          onOpenAutoFocus={(e) => {
            e.preventDefault()
            contentRef.current?.focus({ preventScroll: true })
          }}
          align="end"
          sideOffset={8}
          className="console-popover-surface z-50 w-68 rounded-[var(--r-panel)] border border-border bg-popover p-3.5 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-semibold text-foreground">记忆索引与配额</span>
            <StatusPill tone="moss" size="xs" mono>
              命中 {budgets.cache_hit_pct.toFixed(1)}%
            </StatusPill>
          </div>

          <div className="mt-3 space-y-2.5">
            <div className="flex items-center justify-between text-xs">
              <span className="text-muted-foreground">已索引文档</span>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {budgets.indexed_docs} 篇
              </span>
            </div>

            <div className="space-y-1">
              <div className="flex items-center justify-between text-[11.5px]">
                <span className="font-mono font-medium text-foreground">MEMORY.md</span>
                <span className="font-mono text-muted-foreground tabular-nums">
                  {budgets.memory_chars.toLocaleString()} / {budgets.memory_max.toLocaleString()} ({memPct}%)
                </span>
              </div>
              <div className="h-1.5 overflow-hidden rounded-full bg-secondary">
                <div
                  className="h-full w-full origin-left rounded-full bg-primary transition-transform duration-300"
                  style={{ transform: `scaleX(${memPct / 100})` }}
                />
              </div>
            </div>

            <div className="space-y-1">
              <div className="flex items-center justify-between text-[11.5px]">
                <span className="font-mono font-medium text-foreground">USER.md</span>
                <span className="font-mono text-muted-foreground tabular-nums">
                  {budgets.user_chars.toLocaleString()} / {budgets.user_max.toLocaleString()} ({userPct}%)
                </span>
              </div>
              <div className="h-1.5 overflow-hidden rounded-full bg-secondary">
                <div
                  className="h-full w-full origin-left rounded-full bg-moss transition-transform duration-300"
                  style={{ transform: `scaleX(${userPct / 100})` }}
                />
              </div>
            </div>

            <div className="flex items-center justify-between border-t border-border pt-2 text-[11px] text-subtle">
              <span>时间衰减半衰期</span>
              <span className="font-mono tabular-nums">{budgets.half_life_days} 天</span>
            </div>
          </div>
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  )
}

export function KnowledgePage({ botName = 'Moss' }: Readonly<KnowledgePageProps>) {
  const [tab, setTab] = usePersistedState<KnowledgeTab>('knowledge.tab', 'memory', {
    validate: isKnowledgeTab,
  })
  const [memoryCount, setMemoryCount] = useState<number>(0)
  const [scope, setScope] = usePersistedState<string>('knowledge.memory.scope', 'owner', {
    validate: isNonEmptyString,
  })
  const [category, setCategory] = usePersistedState<string>('knowledge.memory.category', '全部', {
    validate: isNonEmptyString,
  })
  const [query, setQuery] = useState<string>('')
  const [categories, setCategories] = useState<string[]>(['全部'])
  const [availableChannels, setAvailableChannels] = useState<
    KnowledgeMemoryResponse['available_channels']
  >([])
  const [budgets, setBudgets] = useState<KnowledgeMemoryResponse['budgets'] | null>(null)

  const [persona, setPersona] = useState<KnowledgePersonaResponse | null>(null)
  const [personaLoading, setPersonaLoading] = useState<boolean>(true)
  const [personaError, setPersonaError] = useState<string | null>(null)
  const [refreshTick, setRefreshTick] = useState<number>(0)

  const searchInput = useComposedInput(query, setQuery, { debounceMs: 200 })

  const loadPersona = useCallback(async (signal?: AbortSignal) => {
    setPersonaLoading(true)
    setPersonaError(null)
    try {
      const res = await api.getKnowledgePersona(signal)
      if (!signal?.aborted) {
        setPersona(res)
      }
    } catch (err) {
      if (signal?.aborted) return
      setPersonaError(err instanceof Error ? err.message : '加载人格档案失败')
    } finally {
      if (!signal?.aborted) {
        setPersonaLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    void loadPersona(controller.signal)
    return () => controller.abort()
  }, [loadPersona, refreshTick])

  const handleRefresh = useCallback(() => {
    setRefreshTick((t) => t + 1)
  }, [])

  const handleGlobalRefresh = useCallback(async () => {
    setRefreshTick((t) => t + 1)
    await loadPersona()
  }, [loadPersona])

  useDashboardRefresh(handleGlobalRefresh, { mode: 'manual', label: '刷新知识与人格' })

  const handleMemoryMeta = useCallback(
    (meta: {
      count: number
      categories: string[]
      availableChannels: KnowledgeMemoryResponse['available_channels']
      budgets: KnowledgeMemoryResponse['budgets'] | null
    }) => {
      setMemoryCount(meta.count)
      setCategories(meta.categories)
      if (meta.availableChannels.length > 0) {
        setAvailableChannels(meta.availableChannels)
      }
      if (meta.budgets) {
        setBudgets(meta.budgets)
      }
    },
    [],
  )

  const hasMemoryFilters =
    scope !== 'owner' ||
    category !== '全部' ||
    query.trim() !== '' ||
    searchInput.draft.trim() !== ''

  const handleResetFilters = useCallback(() => {
    setScope('owner')
    setCategory('全部')
    searchInput.clear()
    setQuery('')
  }, [setScope, setCategory, searchInput])

  const tabs: readonly AdaptiveTabItem<KnowledgeTab>[] = useMemo(
    () => [
      {
        value: 'memory',
        label: '记忆图谱',
        count: memoryCount,
        icon: RiBookOpenLine,
      },
      {
        value: 'persona',
        label: '人格',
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

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="知识视图切换"
        items={tabs}
        value={tab}
        onChange={setTab}
      />
    ),
    [tabs, tab],
  )

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        {tab === 'memory' && (
          <>
            {availableChannels.length > 0 && (
              <div
                role="radiogroup"
                aria-label="切换记忆检索视角"
                className="hidden items-center gap-0.5 rounded-[var(--r-control-sm)] border border-border-control/70 bg-secondary p-[2px] md:inline-flex"
              >
                <MossTooltip side="bottom" content="Owner 完整视角">
                  <button
                    type="button"
                    role="radio"
                    aria-checked={scope === 'owner'}
                    onClick={() => setScope('owner')}
                    className={[
                      'inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[4px] px-2 text-xs transition-colors',
                      scope === 'owner'
                        ? 'bg-primary font-semibold text-primary-foreground shadow-xs'
                        : 'font-medium text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground',
                    ].join(' ')}
                  >
                    <RiEyeLine className="size-3.5" aria-hidden="true" />
                    <span>Owner</span>
                  </button>
                </MossTooltip>
                {availableChannels.slice(0, 2).map((ch) => {
                  const targetScope = `channel:${ch.id}`
                  const active = scope === targetScope
                  return (
                    <MossTooltip key={ch.id} side="bottom" content={`模拟 ${ch.name} 群聊隔离视角`}>
                      <button
                        type="button"
                        role="radio"
                        aria-checked={active}
                        onClick={() => setScope(targetScope)}
                        className={[
                          'inline-flex h-6.5 max-w-[110px] cursor-pointer items-center gap-1 rounded-[4px] px-2 text-xs transition-colors',
                          active
                            ? 'bg-moss font-semibold text-primary-foreground shadow-xs'
                            : 'font-medium text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground',
                        ].join(' ')}
                      >
                        <RiShieldKeyholeLine className="size-3 shrink-0" aria-hidden="true" />
                        <span className="truncate">{ch.name}</span>
                      </button>
                    </MossTooltip>
                  )
                })}
              </div>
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

            <HeaderSearch
              mobileIconOnly
              value={searchInput.draft}
              onChange={searchInput.setValue}
              onSubmit={searchInput.commitNow}
              placeholder="搜索记忆…"
              className="w-auto md:w-48 lg:w-56"
            />

            {hasMemoryFilters && (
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

            {budgets && <KnowledgeIndexPopover budgets={budgets} />}
          </>
        )}
      </div>
    ),
    [
      tab,
      availableChannels,
      scope,
      setScope,
      category,
      setCategory,
      categoryOptions,
      searchInput,
      hasMemoryFilters,
      handleResetFilters,
      budgets,
    ],
  )

  usePageChrome({
    center: headerCenter,
    right: tab === 'memory' ? headerRight : undefined,
    layoutMode: 'scroll',
    contentMaxWidth: 'full',
    contentPadding: 'comfortable',
  })

  return (
    <SwapStage activeKey={tab} slot="knowledge-tab-stage">
      {tab === 'memory' ? (
        <MemoryMasonry
          botName={botName}
          scope={scope}
          category={category}
          query={query}
          refreshTick={refreshTick}
          onResetFilters={handleResetFilters}
          onMetaChange={handleMemoryMeta}
          onDocSaved={handleRefresh}
        />
      ) : (
        <PersonaMasonry
          botName={botName}
          cards={persona?.cards ?? []}
          loading={personaLoading}
          error={personaError}
          onDocSaved={handleRefresh}
        />
      )}
    </SwapStage>
  )
}
