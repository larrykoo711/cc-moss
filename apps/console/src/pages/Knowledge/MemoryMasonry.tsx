import {
  RiBookOpenLine,
  RiCloseLine,
  RiEditLine,
  RiFileCopyLine,
  RiFileTextLine,
  RiHashtag,
  RiLock2Line,
  RiSave3Line,
  RiTeamLine,
  RiTimeLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useState, type KeyboardEvent } from 'react'
import { notify } from '../../lib/notify'
import {
  AdaptiveTabSwitch,
  DetailSheet,
  MARKDOWN_MODE_ITEMS,
  MarkdownEditor,
  MarkdownView,
  MossTooltip,
  StatusPill,
  type MarkdownEditorMode,
  type StatusPillTone,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import type { KnowledgeMemoryCard, KnowledgeMemoryResponse } from '../../lib/types'

export interface MemoryMasonryProps {
  botName?: string
  scope: string
  category: string
  query: string
  refreshTick: number
  onResetFilters?: () => void
  onMetaChange?: (meta: {
    count: number
    categories: string[]
    availableChannels: KnowledgeMemoryResponse['available_channels']
    budgets: KnowledgeMemoryResponse['budgets'] | null
  }) => void
  onDocSaved?: () => void
}

function formatUpdatedAt(iso: string): string {
  const ts = Date.parse(iso)
  if (Number.isNaN(ts)) return iso
  const diffMin = Math.max(0, Math.round((Date.now() - ts) / 60_000))
  if (diffMin < 1) return '刚刚'
  if (diffMin < 60) return `${diffMin}m`
  const diffHr = Math.round(diffMin / 60)
  if (diffHr < 24) return `${diffHr}h`
  const diffDay = Math.round(diffHr / 24)
  if (diffDay < 30) return `${diffDay}d`
  const d = new Date(ts)
  return `${d.getMonth() + 1}-${d.getDate()}`
}

function scopeBadgeMeta(scope: string): { label: string; tone: StatusPillTone } {
  if (scope === 'owner') return { label: 'Owner 私密', tone: 'primary' }
  if (scope === 'shared') return { label: '团队共享', tone: 'moss' }
  if (scope.startsWith('channel')) return { label: '频道专属', tone: 'indigo' }
  return { label: scope || '共享', tone: 'neutral' }
}

function ScopeIconGlyph({ scope }: Readonly<{ scope: string }>) {
  const meta = scopeBadgeMeta(scope)
  const toneClass =
    scope === 'owner'
      ? 'text-primary-ink bg-primary-soft border-primary-border/50'
      : scope === 'shared'
        ? 'text-moss-ink bg-moss-soft border-moss-border/50'
        : 'text-indigo-ink bg-indigo-soft border-indigo-border/50'

  return (
    <MossTooltip content={meta.label}>
      <span
        aria-label={meta.label}
        className={[
          'inline-flex size-5 shrink-0 items-center justify-center rounded-[5px] border',
          toneClass,
        ].join(' ')}
      >
        {scope === 'owner' ? (
          <RiLock2Line className="size-3" aria-hidden="true" />
        ) : scope === 'shared' ? (
          <RiTeamLine className="size-3" aria-hidden="true" />
        ) : (
          <RiHashtag className="size-3" aria-hidden="true" />
        )}
      </span>
    </MossTooltip>
  )
}

export function MemoryMasonry({
  botName = 'Moss',
  scope,
  category,
  query,
  refreshTick,
  onResetFilters,
  onMetaChange,
  onDocSaved,
}: Readonly<MemoryMasonryProps>) {
  const [data, setData] = useState<KnowledgeMemoryResponse | null>(null)
  const [cachedChannels, setCachedChannels] = useState<
    KnowledgeMemoryResponse['available_channels']
  >([])
  const [loading, setLoading] = useState<boolean>(true)
  const [error, setError] = useState<string | null>(null)
  const [selectedCard, setSelectedCard] = useState<KnowledgeMemoryCard | null>(null)
  const [editorMode, setEditorMode] = useState<MarkdownEditorMode>('preview')
  const [draft, setDraft] = useState<string>('')
  const [saving, setSaving] = useState<boolean>(false)

  const fetchMemory = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true)
      setError(null)
      try {
        const res = await api.getKnowledgeMemory(
          {
            scope,
            category: category === '全部' ? undefined : category,
            q: query.trim() || undefined,
          },
          signal,
        )
        if (!signal?.aborted) {
          setData(res)
          if (res.available_channels.length > 0) {
            setCachedChannels(res.available_channels)
          }
          const rawCats = res.categories ?? []
          const nextCategories =
            rawCats.length > 0
              ? rawCats
              : ['全部', ...Array.from(new Set(res.cards.map((c) => c.category)))]
          onMetaChange?.({
            count: res.cards.length,
            categories: nextCategories,
            availableChannels: res.available_channels,
            budgets: res.budgets ?? null,
          })
        }
      } catch (err) {
        if (signal?.aborted) return
        setSelectedCard(null)
        setData((prev) => (prev && prev.scope === scope ? prev : null))
        setError(err instanceof Error ? err.message : '加载记忆图谱失败')
      } finally {
        if (!signal?.aborted) {
          setLoading(false)
        }
      }
    },
    [scope, category, query, onMetaChange],
  )

  useEffect(() => {
    const controller = new AbortController()
    void fetchMemory(controller.signal)
    return () => controller.abort()
  }, [fetchMemory, refreshTick])

  const isChannelLens = scope.startsWith('channel:')
  const isRestrictedLens = scope !== 'owner'
  const scopeMatches = data !== null && data.scope === scope

  const isCardLocked = useCallback(
    (card: KnowledgeMemoryCard) =>
      card.locked ||
      (isRestrictedLens &&
        (card.scope === 'owner' ||
          (card.scope.startsWith('channel:') && card.scope !== scope))),
    [isRestrictedLens, scope],
  )

  useEffect(() => {
    if (!selectedCard) return
    if (error || !scopeMatches || isCardLocked(selectedCard)) {
      setSelectedCard(null)
      return
    }
    const latest = data.cards.find((c) => c.id === selectedCard.id)
    if (!latest || isCardLocked(latest)) {
      setSelectedCard(null)
    }
  }, [data, error, scopeMatches, selectedCard, isCardLocked])

  const availableChannels =
    data?.available_channels && data.available_channels.length > 0
      ? data.available_channels
      : cachedChannels
  const activeChannelName = useMemo(() => {
    if (!isChannelLens) return 'Owner 完整视角'
    const cid = scope.slice('channel:'.length)
    const found = availableChannels.find((c) => c.id === cid || c.name === cid)
    return found ? found.name : cid
  }, [availableChannels, isChannelLens, scope])

  const visibleCards = useMemo(() => {
    if (error || !scopeMatches) return []
    const cards = data.cards
    const q = query.trim().toLowerCase()
    return cards.filter((card) => {
      if (category !== '全部' && card.category !== category) return false
      if (q) {
        const locked = isCardLocked(card)
        const hay = [
          card.title,
          card.category,
          card.rel_path,
          locked ? '' : card.body ?? '',
          ...card.tags,
        ]
          .join(' ')
          .toLowerCase()
        if (!hay.includes(q)) return false
      }
      return true
    })
  }, [data, error, scopeMatches, category, query, isCardLocked])

  const lockedCount = useMemo(
    () => visibleCards.filter((c) => isCardLocked(c)).length,
    [visibleCards, isCardLocked],
  )

  const openCard = (card: KnowledgeMemoryCard) => {
    setSelectedCard(card)
    setEditorMode('preview')
    setDraft(card.body ?? '')
  }

  const copyPath = (relPath: string) => {
    if (navigator.clipboard) {
      void navigator.clipboard.writeText(relPath).then(
        () => notify.copied('文档路径', relPath),
        () => notify.error('复制失败', { description: '请检查浏览器剪贴板权限' }),
      )
    }
  }

  const handleCardKeyDown = (e: KeyboardEvent<HTMLElement>, card: KnowledgeMemoryCard) => {
    if (isCardLocked(card)) return
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault()
      openCard(card)
    }
  }

  const selectedEditable =
    selectedCard !== null && !isCardLocked(selectedCard) && selectedCard.editable !== false
  const isDirty = selectedCard !== null && selectedEditable && draft !== (selectedCard.body ?? '')

  const handleSave = useCallback(async () => {
    if (!selectedCard || !selectedEditable || saving) return
    setSaving(true)
    try {
      const res = await api.saveKnowledgeDoc(selectedCard.rel_path, draft)
      setSelectedCard((prev) =>
        prev ? { ...prev, body: res.body, updated_at: res.updated_at } : prev,
      )
      setDraft(res.body)
      setData((prev) =>
        prev
          ? {
              ...prev,
              cards: prev.cards.map((c) =>
                c.id === selectedCard.id ? { ...c, body: res.body, updated_at: res.updated_at } : c,
              ),
            }
          : prev,
      )
      notify.success('记忆文档已保存', { description: `${res.rel_path} · 已刷新本地索引` })
      onDocSaved?.()
    } catch (err) {
      notify.error('保存记忆文档失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
    } finally {
      setSaving(false)
    }
  }, [selectedCard, selectedEditable, draft, saving, onDocSaved])

  return (
    <div className="space-y-3.5">
      {/* Slim Isolation Banner (ONLY rendered when simulating a restricted channel lens) */}
      {isChannelLens && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-moss-border bg-moss-soft px-3.5 py-2 text-xs text-moss-ink">
          <div className="flex items-center gap-2">
            <RiLock2Line className="size-3.5 shrink-0" aria-hidden="true" />
            <span>
              当前模拟 <strong className="font-mono">{activeChannelName}</strong>{' '}
              群聊隔离视角：Owner 私密记忆已从服务端剥离正文并锁定。
            </span>
          </div>
          <span className="font-mono text-[11px] font-semibold tabular-nums">
            已隔离 {lockedCount} 张
          </span>
        </div>
      )}

      {/* Error / Shimmer / Empty / 3-Column Card Masonry Waterfall */}
      {error ? (
        <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-4 text-xs text-crimson-ink">
          <div className="font-semibold">记忆图谱加载失败</div>
          <p className="mt-1 mb-0 opacity-90">{error}</p>
        </div>
      ) : loading && (!data || !scopeMatches) ? (
        <div className="columns-1 gap-4 space-y-4 md:columns-2 xl:columns-3 2xl:columns-4">
          {Array.from({ length: 6 }).map((_, i) => (
            <div
              key={i}
              className={[
                'larry-shimmer break-inside-avoid rounded-[var(--r-card)]',
                i % 2 === 0 ? 'h-48' : 'h-36',
              ].join(' ')}
            />
          ))}
        </div>
      ) : visibleCards.length === 0 ? (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink">
            <RiBookOpenLine className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">没有找到匹配的记忆卡片</h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            清空搜索关键词或切回「全部」分类以查看 {botName} 的长期记忆。
          </p>
          {(scope !== 'owner' || category !== '全部' || query.trim() !== '') && onResetFilters && (
            <MossTooltip content="重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={onResetFilters}
                className="mt-4 inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>
      ) : (
        <div
          data-slot="memory-masonry"
          className={[
            'columns-1 gap-3 space-y-3 transition-opacity duration-150 sm:gap-4 sm:space-y-4 md:columns-2 xl:columns-3 2xl:columns-4',
            loading ? 'opacity-70' : 'opacity-100',
          ].join(' ')}
        >
          {visibleCards.map((card) => {
            const freshPct = Math.min(100, Math.max(0, Math.round(card.freshness_pct)))
            const freshOpacity = Number((0.35 + freshPct / 155).toFixed(2))
            const locked = isCardLocked(card)

            if (locked) {
              // DOM-ABSENT SECURITY INVARIANT: never mount `card.body` in the DOM when locked!
              return (
                <article
                  key={card.id}
                  data-slot="memory-card-locked"
                  aria-label={`${card.title}（群聊视角物理隔离）`}
                  className="relative break-inside-avoid overflow-hidden rounded-[var(--r-card)] border border-moss-border/70 bg-card p-4 shadow-[var(--shadow-card)]"
                >
                  <div className="space-y-3 opacity-45 select-none" aria-hidden="true">
                    <div className="flex items-center justify-between gap-2">
                      <StatusPill tone="primary" size="xs">
                        {card.category}
                      </StatusPill>
                      <span className="font-mono text-[11px] text-subtle">{card.rel_path}</span>
                    </div>
                    <div className="h-4 w-4/5 rounded bg-surface-stage" />
                    <div className="space-y-2">
                      <div className="h-3 w-full rounded bg-surface-stage" />
                      <div className="h-3 w-11/12 rounded bg-surface-stage" />
                      <div className="h-3 w-2/3 rounded bg-surface-stage" />
                    </div>
                  </div>

                  <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 bg-background/88 p-5 text-center backdrop-blur-[5px]">
                    <span className="inline-flex size-9 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
                      <RiLock2Line className="size-4.5" aria-hidden="true" />
                    </span>
                    <div className="text-[13px] font-semibold text-foreground">
                      {card.scope === 'owner' ? 'Owner 私密记忆已上锁' : '其他频道隔离记忆已上锁'}
                    </div>
                    <div className="font-mono text-[11px] text-muted-foreground">
                      {activeChannelName} 无权读取 {card.rel_path}
                    </div>
                  </div>
                </article>
              )
            }

            return (
              <article
                key={card.id}
                role="button"
                tabIndex={0}
                data-slot="memory-card"
                onClick={() => openCard(card)}
                onKeyDown={(e) => handleCardKeyDown(e, card)}
                className="larry-craft-card flex break-inside-avoid cursor-pointer flex-col gap-2 p-3 sm:gap-2.5 sm:p-4"
              >
                {/* Header: Scope Icon + Category + Edit Glyph + Age */}
                <div className="flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-1.5">
                    <ScopeIconGlyph scope={card.scope} />
                    <span className="truncate text-[11.5px] font-medium text-muted-foreground">
                      {card.category}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5">
                    <RiEditLine className="size-3 text-subtle/70" aria-hidden="true" />
                    <span className="font-mono text-[11px] text-subtle tabular-nums">
                      {formatUpdatedAt(card.updated_at)}
                    </span>
                  </div>
                </div>

                {/* Title & Rel Path */}
                <div className="space-y-0.5">
                  <h3 className="m-0 text-[14.5px] font-bold leading-snug text-foreground">
                    {card.title}
                  </h3>
                  <div className="inline-flex max-w-full items-center gap-1 font-mono text-[11px] text-subtle">
                    <RiFileTextLine className="size-3 shrink-0" aria-hidden="true" />
                    <span className="truncate">{card.rel_path}</span>
                  </div>
                </div>

                {/* Formatted Markdown Preview Excerpt (compact on small screens, zero overlap with footer) */}
                {card.body && (() => {
                  const isLong = card.body.length > 140 || card.body.split('\n').length > 4
                  return (
                    <div className="relative max-h-[76px] overflow-hidden sm:max-h-[124px]">
                      <MarkdownView
                        content={card.body}
                        compact
                        maxBlocks={4}
                        stripLeadingTitle={card.title}
                      />
                      {isLong && (
                        <div
                          aria-hidden="true"
                          className="pointer-events-none absolute inset-x-0 bottom-0 h-6 bg-gradient-to-t from-card via-card/85 to-transparent"
                        />
                      )}
                    </div>
                  )
                })()}

                {/* Tags */}
                {card.tags.length > 0 && (
                  <div className="flex flex-wrap gap-1.5 pt-0.5">
                    {card.tags.map((tag) => (
                      <span
                        key={tag}
                        className="rounded-[4px] border border-border bg-surface-stage px-1.5 py-0.5 text-[10.5px] text-muted-foreground"
                      >
                        {tag}
                      </span>
                    ))}
                  </div>
                )}

                {/* 30-Day Freshness Bar */}
                <MossTooltip content={`30 天时间衰减鲜活度 ${freshPct}%`}>
                  <div className="mt-0.5 flex items-center gap-2 border-t border-border/80 pt-2">
                    <div className="h-1 flex-1 overflow-hidden rounded-full bg-secondary">
                      <div
                        className="h-full w-full origin-left rounded-full bg-primary transition-transform duration-300"
                        style={{
                          transform: `scaleX(${freshPct / 100})`,
                          opacity: freshOpacity,
                        }}
                      />
                    </div>
                    <span className="font-mono text-[10.5px] text-subtle tabular-nums">
                      {freshPct}%
                    </span>
                  </div>
                </MossTooltip>
              </article>
            )
          })}
        </div>
      )}

      {/* Wide Markdown Reader & Editor DetailSheet (auto-expands to split width in split mode) */}
      <DetailSheet
        open={selectedCard !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedCard(null)
        }}
        size={selectedEditable && editorMode === 'split' ? 'split' : 'wide'}
        leadingIcon={
          selectedCard && (
            <MossTooltip
              content={
                selectedCard.scope === 'owner'
                  ? 'Owner 私密记忆 · 仅主对话可读，任何群聊均物理隔离'
                  : selectedCard.scope.startsWith('channel:')
                    ? '频道专属记忆 · 仅 Owner 与对应白名单频道可读'
                    : '团队共享记忆 · Owner 与白名单群聊均可按鲜活度检索'
              }
            >
              <span
                className={[
                  'inline-flex size-9 items-center justify-center rounded-[var(--r-card)] border',
                  selectedCard.scope === 'owner'
                    ? 'border-primary-border bg-primary-soft text-primary-ink'
                    : selectedCard.scope === 'shared'
                      ? 'border-moss-border bg-moss-soft text-moss-ink'
                      : 'border-indigo-border bg-indigo-soft text-indigo-ink',
                ].join(' ')}
              >
                {selectedCard.scope === 'owner' ? (
                  <RiLock2Line className="size-4" aria-hidden="true" />
                ) : selectedCard.scope === 'shared' ? (
                  <RiTeamLine className="size-4" aria-hidden="true" />
                ) : (
                  <RiHashtag className="size-4" aria-hidden="true" />
                )}
              </span>
            </MossTooltip>
          )
        }
        title={
          selectedCard ? (
            <>
              <span className="truncate">{selectedCard.title}</span>
              {isDirty && (
                <StatusPill tone="amber" size="xs" dot>
                  未保存
                </StatusPill>
              )}
            </>
          ) : (
            ''
          )
        }
        description={
          selectedCard ? (
            <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11.5px] text-muted-foreground">
              <span className="font-medium text-foreground/85">{selectedCard.category}</span>
              <span aria-hidden="true" className="text-border-control">
                ·
              </span>
              <MossTooltip content="点击复制文档路径">
                <button
                  type="button"
                  onClick={() => copyPath(selectedCard.rel_path)}
                  className="inline-flex max-w-[220px] cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1 py-0.5 font-mono text-[11px] text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
                >
                  <span className="truncate">{selectedCard.rel_path}</span>
                  <RiFileCopyLine className="size-3 shrink-0 opacity-70" aria-hidden="true" />
                </button>
              </MossTooltip>
              <span aria-hidden="true" className="text-border-control">
                ·
              </span>
              <span className="inline-flex items-center gap-1 font-mono tabular-nums">
                <RiTimeLine className="size-3 text-subtle" aria-hidden="true" />
                <span>{formatUpdatedAt(selectedCard.updated_at)}</span>
              </span>
              <span aria-hidden="true" className="text-border-control">
                ·
              </span>
              <span className="inline-flex items-center gap-1 font-mono tabular-nums">
                <span className="size-1.5 rounded-full bg-primary" aria-hidden="true" />
                <span>鲜活度 {Math.round(selectedCard.freshness_pct)}%</span>
              </span>
            </div>
          ) : undefined
        }
        headerExtra={
          selectedEditable ? (
            <div className="hidden sm:block">
              <AdaptiveTabSwitch
                size="sm"
                variant="segmented"
                label="文档视图模式"
                items={MARKDOWN_MODE_ITEMS}
                value={editorMode}
                onChange={setEditorMode}
              />
            </div>
          ) : undefined
        }
        footer={
          selectedEditable ? (
            <>
              <button
                type="button"
                disabled={!isDirty || saving}
                onClick={() => void handleSave()}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RiSave3Line className="size-3.5" aria-hidden="true" />
                <span>{saving ? '保存中…' : '保存更改'}</span>
              </button>
              <button
                type="button"
                onClick={() => setSelectedCard(null)}
                className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] border border-border bg-card px-3.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                关闭
              </button>
              <span className="text-[11px] text-subtle">自动保留访问隔离元信息并重建索引</span>
            </>
          ) : (
            <button
              type="button"
              onClick={() => setSelectedCard(null)}
              className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
            >
              关闭
            </button>
          )
        }
      >
        {selectedCard && !isCardLocked(selectedCard) && (
          <div className="space-y-4">
            {selectedEditable && (
              <div className="sm:hidden">
                <AdaptiveTabSwitch
                  size="sm"
                  variant="segmented"
                  label="文档视图模式"
                  items={MARKDOWN_MODE_ITEMS}
                  value={editorMode}
                  onChange={setEditorMode}
                />
              </div>
            )}

            <MarkdownEditor
              value={draft}
              onChange={setDraft}
              editable={selectedEditable}
              mode={editorMode}
              onModeChange={setEditorMode}
              hideModeBar
              onSaveShortcut={() => void handleSave()}
            />

            {selectedCard.tags.length > 0 && (
              <div className="flex flex-wrap items-center gap-1.5 pt-1">
                <span className="text-[11px] font-medium text-muted-foreground">标签：</span>
                {selectedCard.tags.map((tag) => (
                  <span
                    key={tag}
                    className="rounded-[4px] border border-border bg-card px-2 py-0.5 text-xs text-muted-foreground"
                  >
                    {tag}
                  </span>
                ))}
              </div>
            )}
          </div>
        )}
      </DetailSheet>
    </div>
  )
}
