import {
  RiArrowDownSLine,
  RiArrowUpSLine,
  RiBarChartGroupedLine,
  RiBookOpenLine,
  RiCloseLine,
  RiDatabase2Line,
  RiEditLine,
  RiFileCopyLine,
  RiFileTextLine,
  RiHashtag,
  RiLock2Line,
  RiPieChart2Line,
  RiPriceTag3Line,
  RiSave3Line,
  RiSparkling2Line,
  RiTeamLine,
  RiTimeLine,
} from '@remixicon/react'
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useState,
  type CSSProperties,
  type KeyboardEvent,
} from 'react'
import {
  Bar,
  BarChart,
  CartesianGrid,
  LabelList,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts'
import {
  AdaptiveTabSwitch,
  BoardRechartsTooltip,
  CHART_TOOLTIP_MOTION,
  ConsoleErrorState,
  DetailSheet,
  DonutChart,
  MARKDOWN_MODE_ITEMS,
  MarkdownEditor,
  MarkdownView,
  MossTooltip,
  PopConfirm,
  SpotlightBarShape,
  StatusPill,
  type MarkdownEditorMode,
  type StatusPillTone,
} from '../../components/larry-ui'
import { parseChartTooltipIndex } from '../../larry-ui/console/chart-primitives'
import { CHART_OUTLINE_RESET_CLASS } from '../../larry-ui/console/data-display-primitives'
import { api } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { formatBytes, formatRelativeTime } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { notify } from '../../lib/notify'
import type {
  BrainPillarsSummary,
  KnowledgeMemoryCard,
  KnowledgeMemoryResponse,
} from '../../lib/types'
import { isBoolean, usePersistedState } from '../../lib/usePersistedState'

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

const MEMORY_DISTRIBUTION_META: readonly {
  key: keyof Omit<BrainPillarsSummary, 'db_size_bytes'>
  label: string
}[] = [
  { key: 'journal', label: '工作日志' },
  { key: 'memory', label: '长期记忆' },
  { key: 'decisions', label: '团队决策' },
  { key: 'threads', label: '会话线程' },
  { key: 'roles', label: '频道角色' },
  { key: 'knowledge', label: '领域知识' },
  { key: 'contacts', label: '同事档案' },
  { key: 'channels', label: '群聊频道' },
  { key: 'persona', label: '人设档案' },
]

const BRAIN_PILLAR_COLORS = [
  'var(--status-info)',
  'var(--status-ok)',
  'color-mix(in oklab, var(--brand-accent) 82%, var(--card))',
  'color-mix(in oklab, var(--status-info) 64%, var(--card))',
  'color-mix(in oklab, var(--status-ok) 64%, var(--card))',
  'var(--status-warn)',
  'color-mix(in oklab, var(--brand-accent) 56%, var(--card))',
  'var(--status-slate)',
  'var(--status-indigo)',
] as const

const FRESHNESS_BAR_COLOR = 'var(--status-ok)'
const FRESHNESS_BAR_ACTIVE = 'var(--status-teal)'
const FRESHNESS_BUCKET_COLORS = [
  'var(--status-ok)',
  'var(--status-info)',
  'var(--status-warn)',
  'var(--status-slate)',
] as const

const NEURAL_CLUSTER_NODES = [
  { x: 7, y: 14, r: 2.3, color: 'var(--status-info)' },
  { x: 19, y: 6, r: 2.1, color: 'var(--status-ok)' },
  { x: 29, y: 17, r: 2.5, color: 'var(--brand-accent)' },
  { x: 40, y: 7, r: 2.2, color: 'var(--status-ok)' },
  { x: 49, y: 14, r: 2.3, color: 'var(--status-info)' },
] as const

const NEURAL_CLUSTER_EDGES = [
  'M 7 14 L 19 6 L 29 17 L 40 7 L 49 14',
  'M 7 14 L 29 17 L 49 14',
  'M 19 6 L 40 7',
] as const

/** Crisp hoisted Recharts LabelList renderer showing exact non-zero bar counts directly above columns. */
function FreshnessBarValueLabel(props: {
  x?: number | string
  y?: number | string
  width?: number | string
  value?: string | number | boolean | null
}) {
  const numericVal = typeof props.value === 'boolean' ? 0 : Number(props.value ?? 0)
  if (!Number.isFinite(numericVal) || numericVal <= 0) return null
  const x = Number(props.x ?? 0)
  const y = Number(props.y ?? 0)
  const width = Number(props.width ?? 0)
  return (
    <text
      x={x + width / 2}
      y={Math.max(10, y - 5)}
      textAnchor="middle"
      fill="var(--foreground)"
      fillOpacity={0.82}
      fontSize={12}
      fontWeight={600}
      fontFamily="var(--dl-font-mono)"
      style={{ fontVariantNumeric: 'tabular-nums' }}
    >
      {numericVal}
    </text>
  )
}

/** Mini 56x24 animated SVG Neural Synapse Node Cluster for persistent memory telemetry. */
function NeuralSynapseCluster() {
  return (
    <svg
      width={56}
      height={24}
      viewBox="0 0 56 24"
      aria-hidden="true"
      className="h-6 w-14 shrink-0 overflow-visible"
    >
      {NEURAL_CLUSTER_EDGES.map((d, idx) => (
        <path
          key={idx}
          d={d}
          pathLength={100}
          fill="none"
          stroke={idx === 0 ? 'var(--status-info)' : 'var(--border-control)'}
          strokeOpacity={idx === 0 ? 0.52 : 0.48}
          strokeWidth={idx === 0 ? 1.2 : 0.9}
          strokeLinecap="round"
          strokeLinejoin="round"
          strokeDasharray={idx === 0 ? 100 : undefined}
          style={
            idx === 0
              ? ({ '--ring-circ': '100', '--ring-target': '0' } as CSSProperties)
              : undefined
          }
          className={idx === 0 ? 'larry-ring-draw motion-reduce:animate-none' : undefined}
        />
      ))}
      {NEURAL_CLUSTER_NODES.map((node, idx) => (
        <g key={idx}>
          <circle
            cx={node.x}
            cy={node.y}
            r={node.r + 2.6}
            fill={node.color}
            fillOpacity={0.22}
            style={{ animationDelay: `${idx * 240}ms` }}
            className="larry-synapse-pulse motion-reduce:animate-none"
          />
          <circle
            cx={node.x}
            cy={node.y}
            r={node.r}
            fill={node.color}
            stroke="var(--card)"
            strokeWidth={1.1}
          />
        </g>
      ))}
    </svg>
  )
}

const FRESHNESS_BUCKET_RANGES: Record<string, string> = {
  活跃: '活跃 · 80-100%',
  温和: '温和 · 50-79%',
  衰减: '衰减 · 20-49%',
  沉睡: '沉睡 · <20%',
}

function formatFreshnessTooltipLabel(label: string | number): string {
  const key = String(label)
  return FRESHNESS_BUCKET_RANGES[key] ?? key
}

function formatCardCountValue(val: number | string): string {
  return `${val} 张`
}

function formatDocSliceValue(val: number): string {
  return `${val.toLocaleString()} 篇`
}

function formatDbSize(bytes: number | undefined): string | null {
  if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes <= 0) return null
  return formatBytes(bytes)
}

function formatUpdatedAt(iso: string): string {
  return formatRelativeTime(iso, {
    style: 'compact',
    emptyFallback: iso,
    fallbackAfterDays: 30,
    fallbackFormat: 'month-day',
  })
}

function scopeBadgeMeta(scope: string): { label: string; tone: StatusPillTone } {
  if (scope === 'owner') return { label: 'Owner 私密', tone: 'primary' }
  if (scope === 'shared') return { label: '团队共享', tone: 'moss' }
  if (scope.startsWith('channel')) return { label: '频道专属', tone: 'indigo' }
  return { label: scope || '共享', tone: 'neutral' }
}

function quotaBarColorClass(pct: number, defaultClass: string): string {
  if (pct >= 90) return 'bg-crimson'
  if (pct > 70) return 'bg-warning'
  return defaultClass
}

function quotaPillTone(pct: number): StatusPillTone {
  if (pct >= 90) return 'crimson'
  if (pct > 70) return 'amber'
  return 'neutral'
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

const MEMORY_CACHE_MAX_ENTRIES = 32
const cachedMemoryResponses = new Map<string, KnowledgeMemoryResponse>()
const MEMORY_SKELETON_HEIGHTS = ['h-48', 'h-36', 'h-44', 'h-36', 'h-52', 'h-40'] as const

function setCachedMemoryResponse(key: string, value: KnowledgeMemoryResponse): void {
  if (cachedMemoryResponses.has(key)) {
    cachedMemoryResponses.delete(key)
  }
  cachedMemoryResponses.set(key, value)
  if (cachedMemoryResponses.size > MEMORY_CACHE_MAX_ENTRIES) {
    const oldestKey = cachedMemoryResponses.keys().next().value
    if (oldestKey !== undefined) {
      cachedMemoryResponses.delete(oldestKey)
    }
  }
}

export function MemoryMasonry({
  scope,
  category,
  query,
  refreshTick,
  onResetFilters,
  onMetaChange,
  onDocSaved,
}: Readonly<MemoryMasonryProps>) {
  const cacheKey = `${scope}::${category}::${query.trim()}`
  const [data, setData] = useState<KnowledgeMemoryResponse | null>(
    () => cachedMemoryResponses.get(cacheKey) ?? null,
  )
  const [cachedChannels, setCachedChannels] = useState<
    KnowledgeMemoryResponse['available_channels']
  >(() => cachedMemoryResponses.get(cacheKey)?.available_channels ?? [])
  const [loading, setLoading] = useState<boolean>(() => !cachedMemoryResponses.has(cacheKey))
  const [error, setError] = useState<string | null>(null)
  const [selectedCard, setSelectedCard] = useState<KnowledgeMemoryCard | null>(null)
  const [editorMode, setEditorMode] = useState<MarkdownEditorMode>('preview')
  const [draft, setDraft] = useState<string>('')
  const [saving, setSaving] = useState<boolean>(false)
  const [freshnessHoveredIndex, setFreshnessHoveredIndex] = useState<number | null>(null)
  const brainAuraId = `memory-brain-aura-${useId().replaceAll(':', '')}`
  const [analyticsOpen, setAnalyticsOpen] = usePersistedState<boolean>(
    'knowledge.memory.analytics_open',
    true,
    { validate: isBoolean },
  )

  const emitMeta = useCallback(
    (res: KnowledgeMemoryResponse) => {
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
    },
    [onMetaChange],
  )

  const fetchMemory = useCallback(
    async (signal?: AbortSignal) => {
      const cached = cachedMemoryResponses.get(cacheKey)
      const hasCached = cached !== undefined

      if (hasCached) {
        setData(cached)
        setLoading(false)
        setError(null)
        if (cached.available_channels.length > 0) {
          setCachedChannels(cached.available_channels)
        }
        emitMeta(cached)
      } else {
        setLoading(true)
        setError(null)
      }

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
          setCachedMemoryResponse(cacheKey, res)
          setData(res)
          setError(null)
          if (res.available_channels.length > 0) {
            setCachedChannels(res.available_channels)
          }
          emitMeta(res)
        }
      } catch (err) {
        if (signal?.aborted) return
        if (!hasCached) {
          setSelectedCard(null)
          setData((prev) => (prev && prev.scope === scope ? prev : null))
          setError(err instanceof Error ? err.message : '加载记忆图谱失败')
        }
      } finally {
        if (!signal?.aborted) {
          setLoading(false)
        }
      }
    },
    [cacheKey, scope, category, query, emitMeta],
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

  // Build memory distribution DonutChart slices so the ring total ALWAYS matches the header count.
  // Any indexed docs outside named buckets are cleanly folded into a single "Other" slice.
  const brainPillarSlices = useMemo(() => {
    const MAX_DONUT_SLICES = 6
    const pillars = data?.brain_pillars
    const indexedDocs = Math.max(0, Number(data?.budgets?.indexed_docs ?? 0))

    let baseSlices: { key: string; label: string; value: number; color: string }[] = []
    if (pillars) {
      baseSlices = MEMORY_DISTRIBUTION_META.map((item, idx) => ({
        key: item.key,
        label: item.label,
        value: Math.max(0, Number(pillars[item.key] ?? 0)),
        color: BRAIN_PILLAR_COLORS[idx % BRAIN_PILLAR_COLORS.length],
      })).filter((s) => s.value > 0)
    }

    if (baseSlices.length === 0) {
      const counts = new Map<string, number>()
      for (const card of data?.cards ?? []) {
        const cat = card.category || '未分类'
        counts.set(cat, (counts.get(cat) ?? 0) + 1)
      }
      baseSlices = Array.from(counts.entries()).map(([label, value], idx) => ({
        key: label,
        label,
        value,
        color: BRAIN_PILLAR_COLORS[idx % BRAIN_PILLAR_COLORS.length],
      }))
    }

    const sorted = [...baseSlices].sort((a, b) => b.value - a.value)
    const knownSum = sorted.reduce((acc, s) => acc + s.value, 0)
    const remainder = indexedDocs > knownSum ? indexedDocs - knownSum : 0

    if (sorted.length + (remainder > 0 ? 1 : 0) <= MAX_DONUT_SLICES) {
      return remainder > 0
        ? [
            ...sorted,
            { key: 'other_indexed', label: '其他', value: remainder, color: 'var(--chart-neutral)' },
          ]
        : sorted
    }

    const head = sorted.slice(0, MAX_DONUT_SLICES - 1)
    const tailSum = sorted.slice(MAX_DONUT_SLICES - 1).reduce((acc, s) => acc + s.value, 0)
    return [
      ...head,
      {
        key: 'other_indexed',
        label: '其他',
        value: tailSum + remainder,
        color: 'var(--chart-neutral)',
      },
    ]
  }, [data?.brain_pillars, data?.budgets?.indexed_docs, data?.cards])

  const distributionTotal = useMemo(
    () => brainPillarSlices.reduce((acc, s) => acc + s.value, 0),
    [brainPillarSlices],
  )

  // Bucketed freshness distribution of visible memory cards
  const freshnessStats = useMemo(() => {
    let active = 0
    let warm = 0
    let fading = 0
    let dormant = 0
    let sum = 0
    for (const card of visibleCards) {
      const pct = Math.min(100, Math.max(0, Math.round(card.freshness_pct)))
      sum += pct
      if (pct >= 80) active += 1
      else if (pct >= 50) warm += 1
      else if (pct >= 20) fading += 1
      else dormant += 1
    }
    const avg: number | null =
      visibleCards.length > 0 ? Math.round(sum / visibleCards.length) : null
    return {
      avg,
      buckets: [
        { bucket: '活跃', range: '80-100%', count: active },
        { bucket: '温和', range: '50-79%', count: warm },
        { bucket: '衰减', range: '20-49%', count: fading },
        { bucket: '沉睡', range: '<20%', count: dormant },
      ],
    }
  }, [visibleCards])

  const compactCooldown = useActionCooldown('knowledge:compact-memory', 60)

  const handleCompactMemory = useCallback(async () => {
    try {
      await api.dispatchKnowledgeTidy('compact-memory')
      compactCooldown.trigger()
      notify.success('我去梳理下记忆', {
        description: '重复和旧条目收好后会同步更新。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('没能开始梳理记忆', {
        description: err instanceof Error ? err.message : '稍后再试',
      })
      throw err
    }
  }, [compactCooldown])

  const openCard = (card: KnowledgeMemoryCard) => {
    setSelectedCard(card)
    setEditorMode('preview')
    setDraft(card.body ?? '')
  }

  const copyPath = (relPath: string) => {
    void copyWithToast(relPath, '文档路径', { detail: relPath })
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
      for (const [entryKey, entryVal] of cachedMemoryResponses.entries()) {
        if (entryVal.cards.some((c) => c.id === selectedCard.id)) {
          cachedMemoryResponses.set(entryKey, {
            ...entryVal,
            cards: entryVal.cards.map((c) =>
              c.id === selectedCard.id ? { ...c, body: res.body, updated_at: res.updated_at } : c,
            ),
          })
        }
      }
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
      notify.success('记忆已保存', { description: res.rel_path })
      onDocSaved?.()
    } catch (err) {
      if (!isNetworkFrozenError(err)) {
        notify.error('保存记忆文档失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
      }
    } finally {
      setSaving(false)
    }
  }, [selectedCard, selectedEditable, draft, saving, onDocSaved])

  const budgets = data?.budgets ?? null
  const memPct = budgets
    ? Math.min(100, Math.round((budgets.memory_chars / Math.max(1, budgets.memory_max)) * 100))
    : 0
  const userPct = budgets
    ? Math.min(100, Math.round((budgets.user_chars / Math.max(1, budgets.user_max)) * 100))
    : 0
  const quotaAlert = memPct > 70 || userPct > 70
  const dbSizeLabel = formatDbSize(data?.brain_pillars?.db_size_bytes)

  return (
    <div className="space-y-3.5">
      {/* Slim Isolation Banner (ONLY rendered when simulating a restricted channel lens) */}
      {isChannelLens && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-moss-border bg-moss-soft px-3.5 py-2 text-xs text-moss-ink">
          <div className="flex items-center gap-2">
            <RiLock2Line className="size-3.5 shrink-0" aria-hidden="true" />
            <span>
              当前视角：<strong className="font-mono">{activeChannelName}</strong> · 私密记忆已隔离
            </span>
          </div>
          <span className="font-mono text-xs font-semibold tabular-nums">
            已隔离 {lockedCount} 张
          </span>
        </div>
      )}

      {/* Collapsible Memory Overview Visual Strip */}
      {budgets && !error && (
        <section
          data-slot="fleet-brain-strip"
          aria-label="记忆概览"
          className="space-y-3"
        >
          {/* Ultra-clean collapsible header; summary chips appear ONLY when collapsed */}
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-border bg-card px-4 py-2.5 shadow-[var(--shadow-card)]">
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <span className="inline-flex items-center gap-2 font-semibold text-foreground">
                <RiDatabase2Line className="size-4 text-primary" aria-hidden="true" />
                <span className="text-[13.5px]">记忆概览</span>
              </span>
              {!analyticsOpen && (
                <>
                  <StatusPill tone="neutral" size="xs" mono>
                    {distributionTotal > 0 ? distributionTotal : budgets.indexed_docs} 篇
                  </StatusPill>
                  {dbSizeLabel && (
                    <StatusPill tone="neutral" size="xs" mono>
                      占用 {dbSizeLabel}
                    </StatusPill>
                  )}
                  <StatusPill tone="moss" size="xs" mono>
                    覆盖率 {budgets.cache_hit_pct.toFixed(1)}%
                  </StatusPill>
                  <span className="hidden items-center gap-2 font-mono text-xs text-muted-foreground tabular-nums md:inline-flex">
                    <span>长期记忆 {memPct}%</span>
                    <span>·</span>
                    <span>习惯 {userPct}%</span>
                  </span>
                  {quotaAlert && (
                    <StatusPill tone="amber" size="xs" dot>
                      空间偏满
                    </StatusPill>
                  )}
                </>
              )}
            </div>

            <button
              type="button"
              aria-expanded={analyticsOpen}
              onClick={() => setAnalyticsOpen((prev) => !prev)}
              className="inline-flex h-7.5 cursor-pointer items-center gap-1 rounded-lg border border-border bg-surface-stage px-2.5 text-xs font-medium text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-border-control hover:bg-muted/60 hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <span>{analyticsOpen ? '收起' : '展开'}</span>
              {analyticsOpen ? (
                <RiArrowUpSLine className="size-3.5" aria-hidden="true" />
              ) : (
                <RiArrowDownSLine className="size-3.5" aria-hidden="true" />
              )}
            </button>
          </div>

          {analyticsOpen && (
            <div className="grid grid-cols-1 items-stretch gap-3.5 lg:grid-cols-3">
              {/* Card 1: Memory Distribution (DonutChart + Neural Grid & Orbital Ring) */}
              <div
                style={{ '--stagger-ms': '0ms' } as CSSProperties}
                className="larry-board-card-enter relative flex flex-col justify-between overflow-hidden rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] motion-reduce:animate-none"
              >
                <span
                  aria-hidden="true"
                  className="larry-neural-grid pointer-events-none absolute inset-0 opacity-55"
                />
                <div className="relative z-10 mb-3 flex items-center justify-between gap-2">
                  <h3 className="m-0 flex items-center gap-2 text-[13.5px] font-semibold text-foreground">
                    <RiPieChart2Line className="size-4 text-status-indigo" aria-hidden="true" />
                    <span>记忆分布</span>
                  </h3>
                  <span className="font-mono text-xs text-muted-foreground tabular-nums">
                    {dbSizeLabel
                      ? `${distributionTotal} 篇 · ${dbSizeLabel}`
                      : `${distributionTotal} 篇`}
                  </span>
                </div>
                <div className="relative z-10 flex flex-1 items-center">
                  <div className="relative w-full">
                    {brainPillarSlices.length > 0 && (
                      <div
                        aria-hidden="true"
                        className="pointer-events-none absolute inset-x-0 top-0 flex items-center justify-center"
                        style={{ height: 156 }}
                      >
                        <svg
                          width={156}
                          height={156}
                          viewBox="0 0 156 156"
                          className="shrink-0 overflow-visible"
                        >
                          <defs>
                            <radialGradient id={brainAuraId} cx="50%" cy="50%" r="50%">
                              <stop offset="0%" stopColor="var(--status-info)" stopOpacity={0.16} />
                              <stop offset="68%" stopColor="var(--status-info)" stopOpacity={0.04} />
                              <stop offset="100%" stopColor="var(--status-info)" stopOpacity={0} />
                            </radialGradient>
                          </defs>
                          <circle
                            cx={78}
                            cy={78}
                            r={35}
                            fill={`url(#${brainAuraId})`}
                            className="larry-core-aura motion-reduce:animate-none"
                          />
                          <circle
                            cx={78}
                            cy={78}
                            r={70}
                            fill="none"
                            stroke="var(--status-info)"
                            strokeOpacity={0.28}
                            strokeWidth={1}
                            strokeDasharray="3 5"
                            className="larry-orbit-cw motion-reduce:animate-none"
                          />
                          <circle
                            cx={78}
                            cy={78}
                            r={42}
                            fill="none"
                            stroke="var(--brand-accent)"
                            strokeOpacity={0.28}
                            strokeWidth={0.95}
                            strokeDasharray="2 4"
                            className="larry-orbit-ccw motion-reduce:animate-none"
                          />
                        </svg>
                      </div>
                    )}

                    <DonutChart
                      data={brainPillarSlices}
                      maxSlices={6}
                      centerLabel={dbSizeLabel ? `占用 ${dbSizeLabel}` : '已收录'}
                      formatValue={formatDocSliceValue}
                      height={156}
                      className="w-full !gap-3 !rounded-none !border-0 !bg-transparent !p-0 hover:!border-transparent"
                    />
                  </div>
                </div>
              </div>

              {/* Card 2: Freshness Distribution (Recharts v3 BarChart + SpotlightBarShape + Crisp Count Labels) */}
              <div
                style={{ '--stagger-ms': '55ms' } as CSSProperties}
                className="larry-board-card-enter flex flex-col justify-between rounded-2xl border border-border bg-card p-5 shadow-[var(--shadow-card)] motion-reduce:animate-none"
              >
                <div className="mb-3 flex items-center justify-between gap-2">
                  <h3 className="m-0 flex items-center gap-2 text-[13.5px] font-semibold text-foreground">
                    <RiBarChartGroupedLine className="size-4 text-status-teal" aria-hidden="true" />
                    <span>记忆新鲜度分布</span>
                  </h3>
                  <StatusPill tone="neutral" size="xs" mono>
                    均值 {freshnessStats.avg !== null ? `${freshnessStats.avg}%` : '—'}
                  </StatusPill>
                </div>

                <div className={`h-[156px] min-h-[156px] w-full shrink-0 ${CHART_OUTLINE_RESET_CLASS}`}>
                  <ResponsiveContainer width="100%" height={156}>
                    <BarChart
                      data={freshnessStats.buckets}
                      margin={{ top: 20, right: 6, left: -24, bottom: 0 }}
                      barCategoryGap="26%"
                      onMouseMove={(state) => {
                        const idx = parseChartTooltipIndex(
                          state?.activeTooltipIndex,
                          freshnessStats.buckets.length,
                        )
                        setFreshnessHoveredIndex(idx)
                      }}
                      onMouseLeave={() => setFreshnessHoveredIndex(null)}
                    >
                      <CartesianGrid
                        vertical={false}
                        stroke="var(--border)"
                        strokeDasharray="3 3"
                      />
                      <XAxis
                        dataKey="bucket"
                        axisLine={false}
                        tickLine={false}
                        tick={{ fill: 'var(--muted-foreground)', fontSize: 12 }}
                      />
                      <YAxis
                        axisLine={false}
                        tickLine={false}
                        allowDecimals={false}
                        tick={{ fill: 'var(--subtle)', fontSize: 12 }}
                      />
                      <Tooltip
                        cursor={false}
                        offset={14}
                        {...CHART_TOOLTIP_MOTION}
                        content={
                          <BoardRechartsTooltip
                            formatLabel={formatFreshnessTooltipLabel}
                            formatValue={formatCardCountValue}
                          />
                        }
                      />
                      <Bar
                        dataKey="count"
                        name="可见卡片"
                        fill={FRESHNESS_BAR_ACTIVE}
                        maxBarSize={32}
                        isAnimationActive={false}
                        shape={
                          <SpotlightBarShape
                            color={FRESHNESS_BAR_COLOR}
                            activeColor={FRESHNESS_BAR_ACTIVE}
                            hoveredIndex={freshnessHoveredIndex}
                          />
                        }
                      >
                        <LabelList dataKey="count" position="top" content={FreshnessBarValueLabel} />
                      </Bar>
                    </BarChart>
                  </ResponsiveContainer>
                </div>

                <div className="mt-2 space-y-1.5">
                  <div
                    aria-hidden="true"
                    className="flex h-1 w-full gap-0.5 overflow-hidden rounded-full bg-muted"
                  >
                    {freshnessStats.buckets.map((b, idx) =>
                      b.count > 0 ? (
                        <span
                          key={b.bucket}
                          style={
                            {
                              '--stagger-ms': `${110 + idx * 45}ms`,
                              flexGrow: b.count,
                              backgroundColor: FRESHNESS_BUCKET_COLORS[idx % FRESHNESS_BUCKET_COLORS.length],
                            } as CSSProperties
                          }
                          className="larry-bar-grow h-full origin-left first:rounded-l-full last:rounded-r-full motion-reduce:animate-none"
                        />
                      ) : null,
                    )}
                  </div>
                  <div className="flex items-center justify-between text-xs text-muted-foreground">
                    <span>活跃 80-100% · 温和 50-79%</span>
                    <span>衰减 20-49% · 沉睡 &lt;20%</span>
                  </div>
                </div>
              </div>

              {/* Card 3: Persistent Memory Space */}
              <div
                style={{ '--stagger-ms': '110ms' } as CSSProperties}
                className={[
                  'larry-board-card-enter flex flex-col justify-between gap-4 rounded-2xl border bg-card p-5 shadow-[var(--shadow-card)] motion-reduce:animate-none',
                  quotaAlert ? 'border-warning-border' : 'border-border',
                ].join(' ')}
              >
                <div className="space-y-3.5">
                  <div className="flex items-center justify-between gap-2">
                    <h3 className="m-0 flex items-center gap-2 text-[13.5px] font-semibold text-foreground">
                      <RiDatabase2Line className="size-4 text-primary" aria-hidden="true" />
                      <span>常驻记忆</span>
                    </h3>
                    <span className="inline-flex items-center rounded-full bg-status-teal-bg px-2 py-0.5 font-mono text-xs font-semibold text-status-teal tabular-nums">
                      覆盖率 {budgets.cache_hit_pct.toFixed(1)}%
                    </span>
                  </div>

                  {/* Long-term memory gauge */}
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <span className="font-medium text-foreground">长期记忆</span>
                      <div className="flex items-center gap-1.5">
                        <span className="font-mono text-xs text-muted-foreground tabular-nums">
                          {budgets.memory_chars.toLocaleString()} / {budgets.memory_max.toLocaleString()}
                        </span>
                        <StatusPill tone={quotaPillTone(memPct)} size="xs" mono>
                          {memPct}%
                        </StatusPill>
                      </div>
                    </div>
                    <div className="h-2 overflow-hidden rounded-full bg-muted">
                      <div
                        className={[
                          'larry-bar-grow h-full origin-left rounded-full motion-reduce:animate-none',
                          quotaBarColorClass(memPct, 'bg-status-indigo'),
                        ].join(' ')}
                        style={
                          {
                            '--stagger-ms': '140ms',
                            width: `${memPct > 0 ? Math.max(2, memPct) : 0}%`,
                          } as CSSProperties
                        }
                      />
                    </div>
                  </div>

                  {/* User preferences gauge */}
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <span className="font-medium text-foreground">关于你的习惯</span>
                      <div className="flex items-center gap-1.5">
                        <span className="font-mono text-xs text-muted-foreground tabular-nums">
                          {budgets.user_chars.toLocaleString()} / {budgets.user_max.toLocaleString()}
                        </span>
                        <StatusPill tone={quotaPillTone(userPct)} size="xs" mono>
                          {userPct}%
                        </StatusPill>
                      </div>
                    </div>
                    <div className="h-2 overflow-hidden rounded-full bg-muted">
                      <div
                        className={[
                          'larry-bar-grow h-full origin-left rounded-full motion-reduce:animate-none',
                          quotaBarColorClass(userPct, 'bg-status-teal'),
                        ].join(' ')}
                        style={
                          {
                            '--stagger-ms': '200ms',
                            width: `${userPct > 0 ? Math.max(2, userPct) : 0}%`,
                          } as CSSProperties
                        }
                      />
                    </div>
                  </div>
                </div>

                {/* Decay Cycle + Neural Synapse Cluster + 1-click PopConfirm Compact Memory Action */}
                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
                  <div className="flex items-center gap-2.5">
                    <span className="inline-flex items-center gap-1 text-xs text-muted-foreground">
                      <RiTimeLine className="size-3.5" aria-hidden="true" />
                      <span>淡忘周期</span>
                      <strong className="font-mono font-semibold text-foreground tabular-nums">
                        {budgets.half_life_days} 天
                      </strong>
                    </span>
                    <NeuralSynapseCluster />
                  </div>

                  <PopConfirm
                    align="end"
                    title="帮我梳理下记忆？"
                    description="我把重复和过时的收一收，重要的都留着。"
                    confirmLabel="开始梳理"
                    confirmingLabel="开始中…"
                    onConfirm={handleCompactMemory}
                    trigger={
                      <button
                        type="button"
                        data-slot="compact-memory-btn"
                        disabled={compactCooldown.active}
                        className={[
                          'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg px-3 text-xs font-semibold transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-55',
                          quotaAlert
                            ? 'bg-primary text-primary-foreground shadow-[var(--shadow-sm)] hover:bg-primary-hover'
                            : 'border border-border bg-surface-stage text-foreground hover:border-border-control hover:bg-muted/60',
                        ].join(' ')}
                      >
                        <RiSparkling2Line className="size-3.5 shrink-0" aria-hidden="true" />
                        <span className="font-mono tabular-nums">
                          {compactCooldown.active
                            ? `梳理中 · ${compactCooldown.remainingSec}s`
                            : '梳理记忆'}
                        </span>
                      </button>
                    }
                  />
                </div>
              </div>
            </div>
          )}
        </section>
      )}

      {/* Error / Shimmer / Empty / Responsive Card Masonry Waterfall */}
      {error ? (
        <ConsoleErrorState
          variant="container"
          title="记忆暂时没加载出来"
          error={error}
          onRetry={() => void fetchMemory()}
        />
      ) : loading && (!data || !scopeMatches) ? (
        <div aria-busy="true" aria-label="记忆图谱加载中" className="space-y-3.5">
          {analyticsOpen ? (
            <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
              {Array.from({ length: 3 }).map((_, i) => (
                <div key={i} className="larry-shimmer h-[108px] rounded-[var(--r-card)]" />
              ))}
            </div>
          ) : (
            <div className="larry-shimmer h-11 rounded-[var(--r-control)]" />
          )}
          <div className="columns-1 gap-4 space-y-4 md:columns-2 xl:columns-3">
            {MEMORY_SKELETON_HEIGHTS.map((heightClass, i) => (
              <div
                key={i}
                className={`larry-shimmer break-inside-avoid rounded-[var(--r-card)] ${heightClass}`}
              />
            ))}
          </div>
        </div>
      ) : visibleCards.length === 0 ? (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink">
            <RiBookOpenLine className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">没有找到匹配的记忆卡片</h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            清空搜索词或切回「全部」查看我的记忆。
          </p>
          {(scope !== 'owner' || category !== '全部' || query.trim() !== '') && onResetFilters && (
            <button
              type="button"
              onClick={onResetFilters}
              className="mt-4 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-card-soft px-3 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiCloseLine className="size-3.5" aria-hidden="true" />
              <span>重置筛选</span>
            </button>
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
                    <div className="text-xs text-muted-foreground">
                      {activeChannelName} 无法查看此私密记忆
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
                    <span className="truncate text-xs font-medium text-muted-foreground">
                      {card.category}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5">
                    <RiEditLine className="size-3 text-subtle/70" aria-hidden="true" />
                    <span className="font-mono text-xs text-subtle tabular-nums">
                      {formatUpdatedAt(card.updated_at)}
                    </span>
                  </div>
                </div>

                {/* Clean Title (keep raw rel_path inside DetailSheet only) */}
                <h3 className="m-0 text-[14.5px] font-bold leading-snug text-foreground">
                  {card.title}
                </h3>

                {/* Formatted Markdown Preview Excerpt */}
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
                        className="rounded-[4px] bg-surface-stage px-1.5 py-0.5 text-xs text-muted-foreground"
                      >
                        {tag}
                      </span>
                    ))}
                  </div>
                )}

                {/* 30-Day Freshness Bar */}
                <MossTooltip content={`鲜活度 ${freshPct}%`}>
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
                    <span className="font-mono text-xs text-subtle tabular-nums">
                      {freshPct}%
                    </span>
                  </div>
                </MossTooltip>
              </article>
            )
          })}
        </div>
      )}

      {/* Wide Markdown Reader & Editor DetailSheet */}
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
                  ? 'Owner 私密'
                  : selectedCard.scope.startsWith('channel:')
                    ? '频道专属'
                    : '团队共享'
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
          selectedCard
            ? `${scopeBadgeMeta(selectedCard.scope).label} · ${selectedCard.category}`
            : undefined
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
        {selectedCard && !isCardLocked(selectedCard) && (() => {
          const scopeMeta = scopeBadgeMeta(selectedCard.scope)
          const selectedFreshPct = Math.min(100, Math.max(0, Math.round(selectedCard.freshness_pct)))
          return (
            <div className="space-y-4">
              {/* Structured Visual Header Metadata Strip */}
              <div
                data-slot="memory-sheet-meta"
                className="space-y-2.5 rounded-[var(--r-control)] border border-border bg-card p-3"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <StatusPill tone={scopeMeta.tone} size="xs">
                      {selectedCard.scope === 'owner' ? (
                        <RiLock2Line className="size-2.5" aria-hidden="true" />
                      ) : selectedCard.scope === 'shared' ? (
                        <RiTeamLine className="size-2.5" aria-hidden="true" />
                      ) : (
                        <RiHashtag className="size-2.5" aria-hidden="true" />
                      )}
                      <span>{scopeMeta.label}</span>
                    </StatusPill>

                    <StatusPill tone="neutral" size="xs">
                      <RiPriceTag3Line className="size-2.5" aria-hidden="true" />
                      <span>{selectedCard.category}</span>
                    </StatusPill>

                    <MossTooltip content="点击复制文档路径">
                      <button
                        type="button"
                        onClick={() => copyPath(selectedCard.rel_path)}
                        className="inline-flex max-w-[240px] cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-surface-stage px-2 py-0.5 font-mono text-xs text-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                      >
                        <RiFileTextLine className="size-3 shrink-0 text-subtle" aria-hidden="true" />
                        <span className="truncate">{selectedCard.rel_path}</span>
                        <RiFileCopyLine className="size-3 shrink-0 opacity-70" aria-hidden="true" />
                      </button>
                    </MossTooltip>
                  </div>

                  <span className="inline-flex items-center gap-1 font-mono text-xs text-muted-foreground tabular-nums">
                    <RiTimeLine className="size-3 text-subtle" aria-hidden="true" />
                    <span>更新于 {formatUpdatedAt(selectedCard.updated_at)}</span>
                  </span>
                </div>

                {/* Freshness Visual Bar + Tags Row */}
                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border/70 pt-2">
                  <div className="flex min-w-[168px] flex-1 items-center gap-2">
                    <span className="shrink-0 text-xs text-muted-foreground">鲜活度</span>
                    <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-secondary">
                      <div
                        className="h-full w-full origin-left rounded-full bg-primary transition-transform duration-300"
                        style={{ transform: `scaleX(${selectedFreshPct / 100})` }}
                      />
                    </div>
                    <span className="shrink-0 font-mono text-xs font-semibold text-foreground tabular-nums">
                      {selectedFreshPct}%
                    </span>
                  </div>

                  {selectedCard.tags.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1">
                      {selectedCard.tags.map((tag) => (
                        <span
                          key={tag}
                          className="rounded-[4px] bg-surface-stage px-1.5 py-0.5 text-xs text-muted-foreground"
                        >
                          {tag}
                        </span>
                      ))}
                    </div>
                  )}
                </div>
              </div>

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
            </div>
          )
        })()}
      </DetailSheet>
    </div>
  )
}
