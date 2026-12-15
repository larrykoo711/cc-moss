import {
  RiAddLine,
  RiArrowRightSLine,
  RiCloseLine,
  RiDeleteBin6Line,
  RiEyeLine,
  RiFileCopyLine,
  RiFolder3Fill,
  RiFolderReceivedLine,
  RiFolderShield2Fill,
  RiHardDrive2Line,
  RiInformationLine,
  RiLayoutGridLine,
  RiListCheck2,
  RiShieldCheckLine,
  RiShieldLine,
  RiSortAsc,
  RiSortDesc,
  RiSparkling2Line,
} from '@remixicon/react'
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
} from 'react'
import { ErrorBoundary } from '../../components/ErrorBoundary'
import {
  AdaptiveTabSwitch,
  CHART_PALETTE_SEQUENCE,
  isComposingKey,
  MossTooltip,
  PopConfirm,
  SelectMenu,
  StatusPill,
  type AdaptiveTabItem,
  type SelectMenuOption,
  type StatusPillTone,
} from '../../components/larry-ui'
import type { LightboxItem } from '../../components/larry-ui/MediaLightbox'
import { api } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { cn } from '../../lib/cn'
import { formatBytes, formatShortTimestamp } from '../../lib/format'
import { notify } from '../../lib/notify'
import type { InboxMediaItem, InboxResponse } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { InboxDetailSheet } from './InboxDetailSheet'
import {
  classifyFileKind,
  InboxFileGrid,
  InboxFileTable,
  isOwnerScope,
  scopeFolderLabel,
  scopeShortBadge,
  type DriveActionCallbacks,
  type InboxFileKind,
  type InboxSortKey,
} from './InboxFileViews'

const MediaLightbox = lazy(() =>
  import('../../components/larry-ui/MediaLightbox').then((m) => ({ default: m.MediaLightbox })),
)

export interface InboxPanelProps {
  botName?: string
  inbox: InboxResponse | null
  loading?: boolean
}

type InboxKindFilter = 'ALL' | InboxFileKind
type InboxViewMode = 'grid' | 'list'

const DEFAULT_QUOTA_BYTES = 524_288_000
const PAGE_SIZE = 30

const isInboxViewMode = isOneOf<InboxViewMode>(['grid', 'list'])
const isInboxSortKey = isOneOf<InboxSortKey>(['newest', 'name', 'size'])

const SORT_OPTIONS: readonly SelectMenuOption<InboxSortKey>[] = [
  { value: 'newest', label: '最新接收' },
  { value: 'name', label: '文件名称' },
  { value: 'size', label: '文件大小' },
]

const VIEW_TABS: readonly AdaptiveTabItem<InboxViewMode>[] = [
  { value: 'grid', label: '网格', icon: RiLayoutGridLine },
  { value: 'list', label: '列表', icon: RiListCheck2 },
]

const KIND_SEGMENTS: readonly { key: InboxFileKind; label: string; color: string }[] = [
  { key: 'image', label: '图片', color: CHART_PALETTE_SEQUENCE[0] },
  { key: 'doc', label: '文档', color: CHART_PALETTE_SEQUENCE[1] },
  { key: 'code', label: '代码与日志', color: CHART_PALETTE_SEQUENCE[2] },
  { key: 'other', label: '其他', color: CHART_PALETTE_SEQUENCE[3] },
]

const KIND_FILTER_CHIPS: readonly [InboxKindFilter, string][] = [
  ['ALL', '全部'],
  ['image', '图片'],
  ['doc', '文档'],
  ['code', '代码与日志'],
  ['other', '其他'],
]

function resolveQuotaHealth(usedPct: number): { tone: StatusPillTone; label: string } {
  if (usedPct >= 90) return { tone: 'crimson', label: '接近上限' }
  if (usedPct >= 70) return { tone: 'amber', label: '水位偏高' }
  return { tone: 'moss', label: '空间充裕' }
}

export function InboxPanel({
  botName = 'Moss',
  inbox,
  loading = false,
}: Readonly<InboxPanelProps>) {
  const [viewMode, setViewMode] = usePersistedState<InboxViewMode>('todos.inbox.viewMode', 'grid', {
    validate: isInboxViewMode,
  })
  const [sortBy, setSortBy] = usePersistedState<InboxSortKey>('todos.inbox.sortBy', 'newest', {
    validate: isInboxSortKey,
  })
  const [sortAsc, setSortAsc] = useState(false)
  const [currentFolder, setCurrentFolder] = useState<string | null>(null)
  const [kindFilter, setKindFilter] = useState<InboxKindFilter>('ALL')
  const [selectedIds, setSelectedIds] = useState<ReadonlySet<string>>(() => new Set())
  const [activeId, setActiveId] = useState<string | null>(null)
  const [detailsOpen, setDetailsOpen] = useState(false)
  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE)
  const [lightboxIndex, setLightboxIndex] = useState(0)
  const [lightboxOpen, setLightboxOpen] = useState(false)
  const [lightboxMounted, setLightboxMounted] = useState(false)

  const sentinelRef = useRef<HTMLDivElement | null>(null)

  const allItems = inbox?.items ?? []
  const usedBytes = inbox?.used_bytes ?? 0
  const quotaBytes =
    inbox?.quota_bytes && inbox.quota_bytes > 0 ? inbox.quota_bytes : DEFAULT_QUOTA_BYTES

  const storageBreakdown = useMemo(() => {
    const map: Record<InboxFileKind, { bytes: number; count: number }> = {
      image: { bytes: 0, count: 0 },
      doc: { bytes: 0, count: 0 },
      code: { bytes: 0, count: 0 },
      other: { bytes: 0, count: 0 },
    }
    for (const item of allItems) {
      const k = classifyFileKind(item)
      map[k].bytes += item.size_bytes
      map[k].count += 1
    }
    return map
  }, [allItems])

  const folders = useMemo(() => {
    const byScope = new Map<
      string,
      { scope: string; count: number; bytes: number; latestIso: string }
    >()
    for (const item of allItems) {
      const key = isOwnerScope(item.scope) ? 'owner' : item.scope
      const prev = byScope.get(key)
      if (!prev) {
        byScope.set(key, {
          scope: key,
          count: 1,
          bytes: item.size_bytes,
          latestIso: item.received_at,
        })
      } else {
        prev.count += 1
        prev.bytes += item.size_bytes
        if (Date.parse(item.received_at) > Date.parse(prev.latestIso)) {
          prev.latestIso = item.received_at
        }
      }
    }
    return Array.from(byScope.values()).sort((a, b) => {
      if (isOwnerScope(a.scope)) return -1
      if (isOwnerScope(b.scope)) return 1
      return b.count - a.count
    })
  }, [allItems])

  const folderItems = useMemo(() => {
    if (!currentFolder) return allItems
    return allItems.filter((item) => {
      if (isOwnerScope(currentFolder)) return isOwnerScope(item.scope)
      return item.scope === currentFolder
    })
  }, [allItems, currentFolder])

  const kindCounts = useMemo(() => {
    const counts = { ALL: folderItems.length, image: 0, doc: 0, code: 0, other: 0 }
    for (const item of folderItems) {
      counts[classifyFileKind(item)] += 1
    }
    return counts
  }, [folderItems])

  const filteredItems = useMemo(() => {
    const base =
      kindFilter === 'ALL'
        ? folderItems
        : folderItems.filter((item) => classifyFileKind(item) === kindFilter)

    const dir = sortAsc ? 1 : -1
    return [...base].sort((a, b) => {
      if (sortBy === 'name') {
        return a.filename.localeCompare(b.filename, 'zh-CN') * dir
      }
      if (sortBy === 'size') {
        return (a.size_bytes - b.size_bytes) * dir
      }
      const ta = Date.parse(a.received_at) || 0
      const tb = Date.parse(b.received_at) || 0
      return (ta - tb) * dir
    })
  }, [folderItems, kindFilter, sortBy, sortAsc])

  useEffect(() => {
    setVisibleCount(PAGE_SIZE)
  }, [currentFolder, kindFilter, sortBy, sortAsc])

  useEffect(() => {
    const validIds = new Set(filteredItems.map((i) => i.id))
    setSelectedIds((prev) => {
      let changed = false
      const next = new Set<string>()
      for (const id of prev) {
        if (validIds.has(id)) next.add(id)
        else changed = true
      }
      return changed ? next : prev
    })
    if (activeId && !validIds.has(activeId)) {
      setActiveId(null)
    }
  }, [filteredItems, activeId])

  const visibleItems = useMemo(
    () => filteredItems.slice(0, visibleCount),
    [filteredItems, visibleCount],
  )
  const remainingCount = Math.max(0, filteredItems.length - visibleItems.length)

  useEffect(() => {
    if (remainingCount <= 0) return
    const sentinel = sentinelRef.current
    if (!sentinel || typeof IntersectionObserver === 'undefined') return

    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisibleCount((prev) => Math.min(filteredItems.length, prev + PAGE_SIZE))
        }
      },
      { rootMargin: '260px 0px' },
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [remainingCount, filteredItems.length])

  const lightboxItems: readonly LightboxItem[] = useMemo(
    () =>
      filteredItems.map((item) => ({
        id: item.id,
        filename: item.filename,
        relPath: item.rel_path,
        url: item.preview_url,
        downloadUrl: item.preview_url,
        mime: item.mime,
        sizeBytes: item.size_bytes,
        channelOrScope: scopeShortBadge(item.scope),
        timestamp: formatShortTimestamp(item.received_at, item.received_at),
        width: item.width,
        height: item.height,
        summary: isOwnerScope(item.scope)
          ? `Owner 私聊入站原件 · ${item.rel_path}`
          : `频道入站隔离件（${item.scope}）· 已套安全隔离壳`,
      })),
    [filteredItems],
  )

  const openQuickLookById = useCallback(
    (id: string) => {
      const idx = filteredItems.findIndex((i) => i.id === id)
      if (idx < 0) return
      setActiveId(id)
      setLightboxIndex(idx)
      setLightboxMounted(true)
      setLightboxOpen(true)
    },
    [filteredItems],
  )

  const handleCopyPath = useCallback((relPaths: string | readonly string[]) => {
    const isList = typeof relPaths !== 'string'
    const text = isList ? relPaths.join('\n') : relPaths
    if (!text) return
    const subject = isList && relPaths.length > 1 ? `${relPaths.length} 条文件路径` : '文件路径'
    void copyWithToast(text, subject, {
      detail: text,
      errorTitle: '复制路径失败',
      errorDescription: '当前浏览器环境限制剪贴板写入',
    })
  }, [])

  const cleanupCooldown = useActionCooldown('inbox:cleanup-cache', 60)
  const inspectCooldown = useActionCooldown('inbox:inspect-items', 30)

  const handleCleanupCache = useCallback(async () => {
    const toastHandle = notify.loading(`正在通知 ${botName} 清理旧缓存…`, {
      id: 'inbox-cleanup-dispatch',
    })
    try {
      const ack = await api.dispatchInboxAction('cleanup')
      cleanupCooldown.trigger()
      toastHandle.settle.success(`已派发缓存清理指令给 ${ack.bot_name ?? botName}`, {
        description: ack.message || '旧入站缓存将按 LRU 策略安全回收',
      })
    } catch (err) {
      toastHandle.settle.error('派发清理指令失败', {
        description: err instanceof Error ? err.message : '请确认本地守护进程在线',
      })
      throw err
    }
  }, [botName, cleanupCooldown])

  const handleInspectItems = useCallback(
    async (itemsToInspect: readonly InboxMediaItem[]) => {
      if (itemsToInspect.length === 0) return
      if (inspectCooldown.active) {
        notify.warning(`请 ${inspectCooldown.remainingSec} 秒后再派发读取分析`)
        return
      }
      const primary = itemsToInspect[0]!
      const label =
        itemsToInspect.length === 1
          ? primary.filename
          : `${primary.filename} 等 ${itemsToInspect.length} 份资料`
      const toastHandle = notify.loading(`正在让 ${botName} 读取分析…`, {
        id: 'inbox-inspect-dispatch',
        description: label,
      })
      try {
        const joinedPaths = itemsToInspect.map((i) => i.rel_path).join('\n')
        const ack = await api.dispatchInboxAction('inspect', joinedPaths)
        inspectCooldown.trigger()
        toastHandle.settle.success(`已交给 ${ack.bot_name ?? botName} 读取分析`, {
          description: ack.message || label,
        })
      } catch (err) {
        toastHandle.settle.error('派发读取分析失败', {
          description: err instanceof Error ? err.message : '请确认本地守护进程在线',
        })
        throw err
      }
    },
    [botName, inspectCooldown],
  )

  const toggleSelect = useCallback((id: string, e?: MouseEvent) => {
    e?.stopPropagation()
    setActiveId(id)
    setSelectedIds((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }, [])

  const handleCardSelectClick = useCallback((item: InboxMediaItem, e: MouseEvent) => {
    setActiveId(item.id)
    if (e.metaKey || e.ctrlKey) {
      setSelectedIds((prev) => {
        const next = new Set(prev)
        if (next.has(item.id)) next.delete(item.id)
        else next.add(item.id)
        return next
      })
    } else {
      setSelectedIds(new Set([item.id]))
    }
  }, [])

  const selectedItems = useMemo(
    () => filteredItems.filter((item) => selectedIds.has(item.id)),
    [filteredItems, selectedIds],
  )

  const activeItem = useMemo(() => {
    if (activeId) {
      const found = filteredItems.find((i) => i.id === activeId)
      if (found) return found
    }
    if (selectedItems.length > 0) return selectedItems[0]!
    return filteredItems[0] ?? null
  }, [activeId, filteredItems, selectedItems])

  const actionCallbacks = useMemo<DriveActionCallbacks>(
    () => ({
      onQuickLook: (item) => openQuickLookById(item.id),
      onOpenDetails: (item) => {
        setActiveId(item.id)
        setSelectedIds(new Set([item.id]))
        setDetailsOpen(true)
      },
      onCopyPath: (item) => handleCopyPath(item.rel_path),
      onInspectWithAgent: (item) => {
        void handleInspectItems([item])
      },
    }),
    [openQuickLookById, handleCopyPath, handleInspectItems],
  )

  const handleCardKeyDown = useCallback(
    (item: InboxMediaItem, e: KeyboardEvent<HTMLElement>) => {
      if (e.target !== e.currentTarget || isComposingKey(e)) return
      if (e.key === 'Enter') {
        e.preventDefault()
        setActiveId(item.id)
        if (e.metaKey || e.ctrlKey) {
          setSelectedIds((prev) => {
            const next = new Set(prev)
            if (next.has(item.id)) next.delete(item.id)
            else next.add(item.id)
            return next
          })
        } else {
          setSelectedIds(new Set([item.id]))
        }
      } else if (e.key === ' ') {
        e.preventDefault()
        e.stopPropagation()
        openQuickLookById(item.id)
      }
    },
    [openQuickLookById],
  )

  const handleExplorerKeyDown = useCallback(
    (e: KeyboardEvent<HTMLElement>) => {
      if (lightboxOpen || detailsOpen || isComposingKey(e)) return
      const target = e.target as HTMLElement | null
      if (
        target?.closest(
          'input,textarea,select,button,a,[contenteditable],[role="dialog"],[role="menu"],[role="listbox"],[role="tab"],[role="menuitem"],[role="option"],[role="combobox"]',
        )
      ) {
        return
      }

      if (e.key === 'Escape') {
        if (selectedIds.size > 0 || activeId !== null) {
          e.preventDefault()
          setSelectedIds(new Set())
          setActiveId(null)
        }
        return
      }

      if (e.key === 'i' || e.key === 'I') {
        if (!e.metaKey && !e.ctrlKey && !e.altKey) {
          e.preventDefault()
          setDetailsOpen((prev) => !prev)
        }
        return
      }

      if (visibleItems.length === 0) return

      if (e.key === ' ') {
        const current = activeId ?? visibleItems[0]?.id
        if (current) {
          e.preventDefault()
          openQuickLookById(current)
        }
        return
      }

      if (
        e.key === 'ArrowRight' ||
        e.key === 'ArrowDown' ||
        e.key === 'ArrowLeft' ||
        e.key === 'ArrowUp'
      ) {
        e.preventDefault()
        const currIdx = activeId ? visibleItems.findIndex((i) => i.id === activeId) : -1
        const delta = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : -1
        let nextIdx: number
        if (currIdx < 0) {
          nextIdx = delta > 0 ? 0 : visibleItems.length - 1
        } else {
          nextIdx = Math.min(visibleItems.length - 1, Math.max(0, currIdx + delta))
        }
        const nextItem = visibleItems[nextIdx]
        if (nextItem) {
          setActiveId(nextItem.id)
          setSelectedIds(new Set([nextItem.id]))
        }
      }
    },
    [lightboxOpen, detailsOpen, selectedIds.size, activeId, visibleItems, openQuickLookById],
  )

  const handleHeaderSortToggle = useCallback(
    (key: InboxSortKey) => {
      if (sortBy === key) {
        setSortAsc((prev) => !prev)
      } else {
        setSortBy(key)
        setSortAsc(key === 'name')
      }
    },
    [sortBy, setSortBy],
  )

  const handleToggleSelectAll = useCallback(() => {
    if (selectedIds.size === visibleItems.length && visibleItems.length > 0) {
      setSelectedIds(new Set())
    } else {
      setSelectedIds(new Set(visibleItems.map((i) => i.id)))
    }
  }, [selectedIds.size, visibleItems])

  if (loading && !inbox) {
    return (
      <div className="space-y-4">
        <div className="larry-shimmer h-28 rounded-[var(--r-card)]" />
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
          {Array.from({ length: 3 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-20 rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 lg:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-48 rounded-[var(--r-card)]" />
          ))}
        </div>
      </div>
    )
  }

  const usedPct = Math.min(100, Math.max(0, (usedBytes / quotaBytes) * 100))
  const quotaHealth = resolveQuotaHealth(usedPct)

  return (
    <section
      data-slot="inbox-drive-explorer"
      tabIndex={-1}
      onKeyDown={handleExplorerKeyDown}
      className="space-y-4 pb-16 outline-none"
    >
      {/* Top Drive Header & Segmented Storage Bar */}
      <div className="space-y-3 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <nav aria-label="资料箱目录路径" className="flex min-w-0 items-center gap-1.5 text-sm">
            <button
              type="button"
              onClick={() => setCurrentFolder(null)}
              className={cn(
                'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] px-2 py-1 font-semibold transition-colors',
                currentFolder === null
                  ? 'bg-surface-stage text-foreground'
                  : 'text-muted-foreground hover:bg-surface-stage hover:text-foreground',
              )}
            >
              <RiHardDrive2Line className="size-4 text-primary" aria-hidden="true" />
              <span>我的资料箱</span>
            </button>
            {currentFolder !== null && (
              <>
                <RiArrowRightSLine className="size-4 shrink-0 text-subtle" aria-hidden="true" />
                <span className="inline-flex min-w-0 items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary-soft/75 px-2.5 py-1 text-xs font-semibold text-primary-ink">
                  {isOwnerScope(currentFolder) ? (
                    <RiShieldCheckLine className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
                  ) : (
                    <RiShieldLine className="size-3.5 shrink-0 text-amber" aria-hidden="true" />
                  )}
                  <span className="truncate">{scopeFolderLabel(currentFolder)}</span>
                </span>
              </>
            )}
          </nav>

          <div className="flex flex-wrap items-center gap-2.5">
            <div className="flex items-center gap-2 text-xs">
              <StatusPill tone={quotaHealth.tone} size="xs">
                {quotaHealth.label}
              </StatusPill>
              <span className="font-mono font-semibold text-foreground tabular-nums">
                {formatBytes(usedBytes)} / {formatBytes(quotaBytes)}
              </span>
            </div>

            <PopConfirm
              title={`让 ${botName} 清理旧入站缓存？`}
              description="将按 LRU 顺序回收较早的入站附件副本，释放 media-inbox/ 配额空间，不会影响已归档的成品。"
              confirmLabel="派发清理"
              confirmingLabel="派发中…"
              onConfirm={handleCleanupCache}
              trigger={
                <button
                  type="button"
                  disabled={cleanupCooldown.active}
                  className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-55"
                >
                  <RiDeleteBin6Line className="size-3.5" aria-hidden="true" />
                  <span className="font-mono tabular-nums">
                    {cleanupCooldown.active
                      ? `已派发 ${cleanupCooldown.remainingSec}s`
                      : '让分身清理旧缓存'}
                  </span>
                </button>
              }
            />
          </div>
        </div>

        <div className="space-y-2">
          <div
            role="img"
            aria-label={`资料箱配额使用 ${Math.round(usedPct)}%，共 ${formatBytes(usedBytes)}`}
            className="flex h-2 w-full overflow-hidden rounded-full bg-surface-stage"
          >
            {KIND_SEGMENTS.map((seg) => {
              const segBytes = storageBreakdown[seg.key].bytes
              if (segBytes <= 0) return null
              const pct = Math.max(1.2, (segBytes / quotaBytes) * 100)
              return (
                <div
                  key={seg.key}
                  style={{ width: `${Math.min(100, pct)}%`, backgroundColor: seg.color }}
                  className="h-full border-r border-card/80 last:border-r-0"
                />
              )
            })}
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted-foreground">
            <div className="flex flex-wrap items-center gap-3">
              {KIND_SEGMENTS.map((seg) => {
                const stat = storageBreakdown[seg.key]
                return (
                  <button
                    key={seg.key}
                    type="button"
                    onClick={() => setKindFilter((prev) => (prev === seg.key ? 'ALL' : seg.key))}
                    className={cn(
                      'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] px-1 py-0.5 transition-colors hover:bg-surface-stage',
                      kindFilter === seg.key && 'font-semibold text-foreground',
                    )}
                  >
                    <span
                      aria-hidden="true"
                      className="size-2 shrink-0 rounded-full"
                      style={{ backgroundColor: seg.color }}
                    />
                    <span>{seg.label}</span>
                    <span className="font-mono text-subtle tabular-nums">
                      {formatBytes(stat.bytes)}
                    </span>
                  </button>
                )
              })}
            </div>
            <span className="hidden font-mono text-[10.5px] text-subtle sm:inline">
              Space 快速查看 · I 详情抽屉 · 右键更多操作
            </span>
          </div>
        </div>
      </div>

      {/* Drive Toolbar Row */}
      <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-[var(--r-card)] border border-border bg-card px-3.5 py-2 shadow-[var(--shadow-card)]">
        <div className="flex flex-wrap items-center gap-1.5">
          {KIND_FILTER_CHIPS.map(([val, label]) => {
            const active = kindFilter === val
            return (
              <button
                key={val}
                type="button"
                onClick={() => setKindFilter(val)}
                className={cn(
                  'inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium transition-colors',
                  active
                    ? 'border-primary-border bg-primary-soft font-semibold text-primary-ink'
                    : 'border-dashed border-border-control bg-card text-muted-foreground hover:border-primary hover:text-foreground',
                )}
              >
                <span>{label}</span>
                <span className="font-mono text-[10.5px] opacity-80 tabular-nums">
                  {kindCounts[val]}
                </span>
              </button>
            )
          })}

          {(kindFilter !== 'ALL' || currentFolder !== null) && (
            <MossTooltip content="返回根目录并重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={() => {
                  setKindFilter('ALL')
                  setCurrentFolder(null)
                }}
                className="inline-flex size-7.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1">
            <SelectMenu
              value={sortBy}
              onValueChange={setSortBy}
              options={SORT_OPTIONS}
              ariaLabel="排序字段"
              size="sm"
              className="w-28"
            />
            <MossTooltip content={sortAsc ? '当前升序，点击切降序' : '当前降序，点击切升序'}>
              <button
                type="button"
                aria-label={sortAsc ? '切换降序' : '切换升序'}
                onClick={() => setSortAsc((v) => !v)}
                className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border-control bg-input-surface text-muted-foreground transition-colors hover:border-primary-border hover:text-foreground"
              >
                {sortAsc ? (
                  <RiSortAsc className="size-3.5" aria-hidden="true" />
                ) : (
                  <RiSortDesc className="size-3.5" aria-hidden="true" />
                )}
              </button>
            </MossTooltip>
          </div>

          <AdaptiveTabSwitch
            size="sm"
            variant="segmented"
            collapseStrategy="never"
            label="切换资料箱视图"
            items={VIEW_TABS}
            value={viewMode}
            onChange={setViewMode}
            className="w-fit"
          />

          <MossTooltip content={detailsOpen ? '关闭详情抽屉 (I)' : '打开详情抽屉 (I)'}>
            <button
              type="button"
              aria-label="切换右侧详情抽屉"
              aria-pressed={detailsOpen}
              onClick={() => setDetailsOpen((v) => !v)}
              className={cn(
                'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-colors',
                detailsOpen
                  ? 'border-primary bg-primary text-primary-foreground shadow-2xs'
                  : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
              )}
            >
              <RiInformationLine className="size-4" aria-hidden="true" />
            </button>
          </MossTooltip>
        </div>
      </div>

      {/* Folders Section */}
      {currentFolder === null && folders.length > 0 && (
        <div className="space-y-2">
          <div className="flex items-center justify-between px-0.5 text-xs font-semibold text-muted-foreground">
            <span>目录与安全隔离域</span>
            <span className="font-mono text-[11px] font-normal text-subtle tabular-nums">
              {folders.length} 个目录
            </span>
          </div>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
            {folders.map((folder) => {
              const owner = isOwnerScope(folder.scope)
              return (
                <button
                  key={folder.scope}
                  type="button"
                  data-slot="inbox-folder-card"
                  onClick={() => setCurrentFolder(folder.scope)}
                  className="group flex cursor-pointer items-center gap-3 rounded-[var(--r-card)] border border-border bg-card p-3.5 text-left shadow-[var(--shadow-card)] transition-[border-color,box-shadow,background-color] duration-150 hover:border-primary-border hover:bg-surface-stage/50 hover:shadow-[var(--shadow-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                >
                  <span
                    className={cn(
                      'inline-flex size-10 shrink-0 items-center justify-center rounded-[var(--r-control)] border',
                      owner
                        ? 'border-moss-border bg-moss-soft text-moss'
                        : 'border-amber-border bg-amber-soft text-amber',
                    )}
                  >
                    {owner ? (
                      <RiFolder3Fill className="size-5" aria-hidden="true" />
                    ) : (
                      <RiFolderShield2Fill className="size-5" aria-hidden="true" />
                    )}
                  </span>

                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-[13px] font-semibold text-foreground">
                        {scopeFolderLabel(folder.scope)}
                      </span>
                    </div>
                    <div className="mt-1 flex items-center gap-2 text-[11px] text-muted-foreground">
                      <StatusPill tone={owner ? 'moss' : 'amber'} size="xs">
                        {owner ? 'Owner 信任' : '频道隔离壳'}
                      </StatusPill>
                      <span className="font-mono tabular-nums">
                        {folder.count} 项 · {formatBytes(folder.bytes)}
                      </span>
                    </div>
                  </div>
                </button>
              )
            })}
          </div>
        </div>
      )}

      {/* Files Section */}
      {filteredItems.length === 0 ? (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
            <RiFolderReceivedLine className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">
            {allItems.length === 0 ? '资料箱目前是空的' : '当前目录或类型下暂无文件'}
          </h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            {allItems.length === 0
              ? `当 Owner 私聊或白名单频道向 ${botName} 发送图片、日志或附件时，会按作用域自动落盘到 media-inbox/ 并在此集中管理与预览。`
              : '切换类型筛选或返回根目录查看全部入站文件。'}
          </p>
        </div>
      ) : viewMode === 'grid' ? (
        <InboxFileGrid
          visibleItems={visibleItems}
          totalCount={filteredItems.length}
          botName={botName}
          selectedIds={selectedIds}
          activeId={activeId}
          actionCallbacks={actionCallbacks}
          onSelectClick={handleCardSelectClick}
          onToggleSelect={toggleSelect}
          onQuickLookById={openQuickLookById}
          onCardKeyDown={handleCardKeyDown}
        />
      ) : (
        <InboxFileTable
          visibleItems={visibleItems}
          botName={botName}
          selectedIds={selectedIds}
          activeId={activeId}
          sortBy={sortBy}
          sortAsc={sortAsc}
          actionCallbacks={actionCallbacks}
          onToggleSelectAll={handleToggleSelectAll}
          onHeaderSortToggle={handleHeaderSortToggle}
          onSelectClick={handleCardSelectClick}
          onToggleSelect={toggleSelect}
          onQuickLookById={openQuickLookById}
          onCardKeyDown={handleCardKeyDown}
        />
      )}

      {/* Pagination Sentinel */}
      {filteredItems.length > 0 && (
        <div className="flex flex-col items-center gap-2 pt-1">
          {remainingCount > 0 ? (
            <>
              <div ref={sentinelRef} aria-hidden="true" className="h-2 w-full" />
              <button
                type="button"
                onClick={() =>
                  setVisibleCount((prev) => Math.min(filteredItems.length, prev + PAGE_SIZE))
                }
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-4 text-xs font-semibold text-foreground shadow-[var(--shadow-sm)] transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiAddLine className="size-3.5" aria-hidden="true" />
                <span>加载更多（剩余 {remainingCount} 项）</span>
              </button>
            </>
          ) : (
            <span className="font-mono text-[11px] text-subtle tabular-nums">
              已展示全部 {filteredItems.length} 项资料
            </span>
          )}
        </div>
      )}

      {/* Floating Selection Pill Bar */}
      {selectedItems.length > 0 && (
        <div
          role="region"
          aria-label="已选文件批量操作栏"
          className="fixed bottom-[calc(4.75rem+env(safe-area-inset-bottom))] left-1/2 z-[45] flex max-w-[calc(100vw-2rem)] -translate-x-1/2 flex-wrap items-center gap-1.5 rounded-2xl border border-border bg-popover/95 px-3 py-1.5 text-xs text-popover-foreground shadow-[var(--shadow-md)] backdrop-blur-md sm:rounded-full md:bottom-5"
        >
          <span className="inline-flex items-center gap-1.5 pl-1 font-semibold text-foreground">
            <span className="inline-flex size-5 items-center justify-center rounded-full bg-primary font-mono text-[11px] text-primary-foreground tabular-nums">
              {selectedItems.length}
            </span>
            <span className="hidden sm:inline">项已选中</span>
          </span>

          <span className="mx-0.5 h-4 w-px bg-border" aria-hidden="true" />

          <button
            type="button"
            onClick={() => openQuickLookById(selectedItems[0]!.id)}
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full px-2.5 font-medium text-foreground transition-colors hover:bg-surface-stage"
          >
            <RiEyeLine className="size-3.5" aria-hidden="true" />
            <span>快速预览</span>
          </button>

          <button
            type="button"
            onClick={() => handleCopyPath(selectedItems.map((i) => i.rel_path))}
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full px-2.5 font-medium text-foreground transition-colors hover:bg-surface-stage"
          >
            <RiFileCopyLine className="size-3.5" aria-hidden="true" />
            <span>复制路径</span>
          </button>

          <PopConfirm
            side="top"
            align="center"
            title={`让 ${botName} 读取分析所选 ${selectedItems.length} 份资料？`}
            description="分身将在安全上下文中读取并总结关键结论，完成后通过实时推送与 Slack 通知你。"
            confirmLabel="立即派发"
            confirmingLabel="派发中…"
            onConfirm={() => handleInspectItems(selectedItems)}
            trigger={
              <button
                type="button"
                disabled={inspectCooldown.active}
                aria-label="让分身读取分析所选资料"
                className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-full bg-primary px-3 font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55"
              >
                <RiSparkling2Line className="size-3.5" aria-hidden="true" />
                <span className="font-mono tabular-nums">
                  {inspectCooldown.active
                    ? `已派发 ${inspectCooldown.remainingSec}s`
                    : '让分身读取分析'}
                </span>
              </button>
            }
          />

          <MossTooltip content="清空选择 (Esc)">
            <button
              type="button"
              aria-label="清空选择"
              onClick={() => {
                setSelectedIds(new Set())
                setActiveId(null)
              }}
              className="touch-target-44 inline-flex size-8 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground"
            >
              <RiCloseLine className="size-4" aria-hidden="true" />
            </button>
          </MossTooltip>
        </div>
      )}

      {/* Details Drawer */}
      <InboxDetailSheet
        open={detailsOpen}
        activeItem={activeItem}
        botName={botName}
        inspectCooldownActive={inspectCooldown.active}
        inspectCooldownSec={inspectCooldown.remainingSec}
        onOpenChange={setDetailsOpen}
        onQuickLook={openQuickLookById}
        onCopyPath={(relPath) => handleCopyPath(relPath)}
        onInspectItem={(item) => handleInspectItems([item])}
      />

      {/* Fullscreen Lightbox */}
      {lightboxMounted && (
        <ErrorBoundary
          compact
          resetKey={lightboxOpen ? 'open' : 'closed'}
          title="媒体预览异常"
          onReset={() => setLightboxOpen(false)}
        >
          <Suspense fallback={null}>
            <MediaLightbox
              items={lightboxItems}
              index={lightboxIndex}
              open={lightboxOpen}
              onOpenChange={setLightboxOpen}
              onIndexChange={setLightboxIndex}
            />
          </Suspense>
        </ErrorBoundary>
      )}
    </section>
  )
}
