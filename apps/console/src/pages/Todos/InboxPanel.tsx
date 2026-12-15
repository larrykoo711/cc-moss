import {
  RiAddLine,
  RiArrowRightSLine,
  RiCheckboxBlankLine,
  RiCheckboxFill,
  RiCloseLine,
  RiDeleteBin6Line,
  RiDownload2Line,
  RiEyeLine,
  RiFileCodeLine,
  RiFileCopyLine,
  RiFileLine,
  RiFileTextLine,
  RiFolder3Fill,
  RiFolderReceivedLine,
  RiFolderShield2Fill,
  RiHardDrive2Line,
  RiImageLine,
  RiInformationLine,
  RiLayoutGridLine,
  RiListCheck2,
  RiMore2Fill,
  RiShieldCheckLine,
  RiShieldLine,
  RiSortAsc,
  RiSortDesc,
  RiSparkling2Line,
} from '@remixicon/react'
import { ContextMenu as ContextMenuPrimitive, DropdownMenu as DropdownMenuPrimitive } from 'radix-ui'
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
  DetailSheet,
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

const MediaLightbox = lazy(() =>
  import('../../components/larry-ui/MediaLightbox').then((m) => ({ default: m.MediaLightbox })),
)
import { useActionCooldown } from '../../lib/useActionCooldown'
import { notify } from '../../lib/notify'
import type { InboxMediaItem, InboxResponse } from '../../lib/types'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'

export interface InboxPanelProps {
  botName?: string
  inbox: InboxResponse | null
  loading?: boolean
}

type InboxFileKind = 'image' | 'doc' | 'code' | 'other'
type InboxKindFilter = 'ALL' | InboxFileKind
type InboxSortKey = 'newest' | 'name' | 'size'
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

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`
  return `${bytes} B`
}

function formatStamp(iso: string): string {
  const ts = Date.parse(iso)
  if (Number.isNaN(ts)) return iso
  const d = new Date(ts)
  const mm = String(d.getMonth() + 1).padStart(2, '0')
  const dd = String(d.getDate()).padStart(2, '0')
  const hh = String(d.getHours()).padStart(2, '0')
  const min = String(d.getMinutes()).padStart(2, '0')
  return `${mm}-${dd} ${hh}:${min}`
}

function isOwnerScope(scope: string): boolean {
  return scope.toLowerCase() === 'owner'
}

function scopeFolderLabel(scope: string): string {
  if (isOwnerScope(scope)) return 'Owner 私聊'
  if (scope.startsWith('channel:')) {
    return `#频道隔离 · ${scope.slice('channel:'.length)}`
  }
  return `#频道隔离 · ${scope}`
}

function scopeShortBadge(scope: string): string {
  if (isOwnerScope(scope)) return 'Owner 私聊'
  if (scope.startsWith('channel:')) {
    return `${scope.slice('channel:'.length)} · 隔离`
  }
  return `${scope} · 隔离`
}

function classifyFileKind(item: InboxMediaItem): InboxFileKind {
  const mime = item.mime.toLowerCase()
  const lower = item.filename.toLowerCase()
  if (mime.startsWith('image/') || /\.(png|jpe?g|webp|gif|avif|bmp|ico|svg)$/.test(lower)) {
    return 'image'
  }
  if (
    mime.includes('json') ||
    mime.includes('javascript') ||
    mime.includes('xml') ||
    /\.(log|json|jsonl|html?|xml|csv|toml|ya?ml|rs|ts|tsx|js|jsx|css|py|sh|sql|go|rb)$/.test(lower)
  ) {
    return 'code'
  }
  if (
    mime === 'text/markdown' ||
    mime === 'application/pdf' ||
    mime.startsWith('text/') ||
    /\.(md|markdown|txt|pdf|docx?|pptx?|xlsx?|rtf)$/.test(lower)
  ) {
    return 'doc'
  }
  return 'other'
}

function FileTypeIcon({
  kind,
  className = 'size-4',
}: Readonly<{ kind: InboxFileKind; className?: string }>) {
  if (kind === 'image') return <RiImageLine className={`${className} text-moss`} aria-hidden="true" />
  if (kind === 'doc') return <RiFileTextLine className={`${className} text-primary`} aria-hidden="true" />
  if (kind === 'code') return <RiFileCodeLine className={`${className} text-amber`} aria-hidden="true" />
  return <RiFileLine className={`${className} text-muted-foreground`} aria-hidden="true" />
}

function fileExtensionBadge(filename: string): string {
  const dot = filename.lastIndexOf('.')
  if (dot <= 0 || dot === filename.length - 1) return 'FILE'
  return filename.slice(dot + 1, dot + 6).toUpperCase()
}

function DriveThumbnail({
  item,
  kind,
  compact = false,
}: Readonly<{
  item: InboxMediaItem
  kind: InboxFileKind
  compact?: boolean
}>) {
  const [failed, setFailed] = useState(false)

  if (kind === 'image' && !failed) {
    if (compact) {
      return (
        <span className="relative inline-flex size-8 shrink-0 overflow-hidden rounded-[var(--r-micro)] border border-border bg-surface-stage">
          <img
            src={item.preview_url}
            alt={item.filename}
            loading="lazy"
            decoding="async"
            onError={() => setFailed(true)}
            className="size-full object-cover"
          />
        </span>
      )
    }
    return (
      <div className="relative aspect-[16/10] w-full overflow-hidden rounded-[var(--r-control-sm)] border border-border bg-surface-stage">
        <img
          src={item.preview_url}
          alt={item.filename}
          loading="lazy"
          decoding="async"
          onError={() => setFailed(true)}
          className="larry-media-frame size-full object-cover transition-transform duration-200 delay-0 group-hover:scale-[1.02] group-hover:delay-[90ms]"
        />
      </div>
    )
  }

  if (compact) {
    return (
      <span className="inline-flex size-8 shrink-0 items-center justify-center rounded-[var(--r-micro)] border border-border bg-surface-stage">
        <FileTypeIcon kind={kind} className="size-4" />
      </span>
    )
  }

  const ext = fileExtensionBadge(item.filename)
  const owner = isOwnerScope(item.scope)

  return (
    <div className="relative flex aspect-[16/10] w-full flex-col items-center justify-center gap-2 overflow-hidden rounded-[var(--r-control-sm)] border border-border bg-surface-stage/85 px-3 text-center">
      <span className="inline-flex size-10 items-center justify-center rounded-[var(--r-control)] border border-border bg-card shadow-[var(--shadow-sm)]">
        <FileTypeIcon kind={kind} className="size-5" />
      </span>
      <span className="rounded-[var(--r-micro)] border border-border bg-card px-2 py-0.5 font-mono text-[10px] font-semibold tracking-wider text-muted-foreground">
        {ext}
      </span>
      {!owner && (
        <span className="absolute right-2 bottom-2 inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-1.5 py-0.5 text-[10px] font-medium text-amber-ink">
          <RiShieldLine className="size-2.5" aria-hidden="true" />
          <span>隔离</span>
        </span>
      )}
    </div>
  )
}

interface DriveActionCallbacks {
  onQuickLook: (item: InboxMediaItem) => void
  onOpenDetails: (item: InboxMediaItem) => void
  onCopyPath: (item: InboxMediaItem) => void
  onInspectWithAgent: (item: InboxMediaItem) => void
}

function DriveMenuItems({
  item,
  botName,
  variant,
  callbacks,
}: Readonly<{
  item: InboxMediaItem
  botName: string
  variant: 'context' | 'dropdown'
  callbacks: DriveActionCallbacks
}>) {
  const ItemComp =
    variant === 'context' ? ContextMenuPrimitive.Item : DropdownMenuPrimitive.Item
  const SepComp =
    variant === 'context' ? ContextMenuPrimitive.Separator : DropdownMenuPrimitive.Separator

  const itemClass =
    'relative flex cursor-pointer items-center justify-between gap-3 rounded-[var(--r-control-sm)] px-2.5 py-1.5 text-xs font-medium text-popover-foreground outline-none select-none data-[highlighted]:bg-primary-soft/85 data-[highlighted]:text-primary-ink'

  return (
    <>
      <ItemComp className={itemClass} onSelect={() => callbacks.onQuickLook(item)}>
        <span className="inline-flex items-center gap-2">
          <RiEyeLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>快速查看</span>
        </span>
        <span className="font-mono text-[10.5px] text-subtle">Space</span>
      </ItemComp>
      <ItemComp className={itemClass} onSelect={() => callbacks.onOpenDetails(item)}>
        <span className="inline-flex items-center gap-2">
          <RiInformationLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>查看详情</span>
        </span>
        <span className="font-mono text-[10.5px] text-subtle">I</span>
      </ItemComp>
      <ItemComp
        className={itemClass}
        onSelect={() => {
          const a = document.createElement('a')
          a.href = item.preview_url
          a.download = item.filename
          a.rel = 'noreferrer'
          document.body.appendChild(a)
          a.click()
          a.remove()
        }}
      >
        <span className="inline-flex items-center gap-2">
          <RiDownload2Line className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>下载原件</span>
        </span>
      </ItemComp>
      <ItemComp className={itemClass} onSelect={() => callbacks.onCopyPath(item)}>
        <span className="inline-flex items-center gap-2">
          <RiFileCopyLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>复制路径</span>
        </span>
      </ItemComp>
      <SepComp className="my-1 h-px bg-border" />
      <ItemComp className={itemClass} onSelect={() => callbacks.onInspectWithAgent(item)}>
        <span className="inline-flex items-center gap-2 font-semibold text-primary-ink">
          <RiSparkling2Line className="size-3.5" aria-hidden="true" />
          <span>让 {botName} 读取分析</span>
        </span>
      </ItemComp>
    </>
  )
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
  const quotaBytes = inbox?.quota_bytes && inbox.quota_bytes > 0 ? inbox.quota_bytes : DEFAULT_QUOTA_BYTES

  // Storage breakdown by file kind for the segmented Drive storage bar.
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

  // Drive folder cards at root (Owner DM + each channel:<id> isolated folder).
  const folders = useMemo(() => {
    const byScope = new Map<string, { scope: string; count: number; bytes: number; latestIso: string }>()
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

  // Items in the currently navigated folder (or all items at root).
  const folderItems = useMemo(() => {
    if (!currentFolder) return allItems
    return allItems.filter((item) => {
      if (isOwnerScope(currentFolder)) return isOwnerScope(item.scope)
      return item.scope === currentFolder
    })
  }, [allItems, currentFolder])

  // Kind filter counts scoped to current folder.
  const kindCounts = useMemo(() => {
    const counts = { ALL: folderItems.length, image: 0, doc: 0, code: 0, other: 0 }
    for (const item of folderItems) {
      counts[classifyFileKind(item)] += 1
    }
    return counts
  }, [folderItems])

  // Filtered and sorted file list.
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

  // Reset pagination & stale selection when switching folder or filter.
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

  // Progressive infinite loading via IntersectionObserver.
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
        timestamp: formatStamp(item.received_at),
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
    if (navigator.clipboard?.writeText) {
      void navigator.clipboard
        .writeText(text)
        .then(() => {
          notify.copied(
            isList && relPaths.length > 1 ? `${relPaths.length} 条文件路径` : '文件路径',
            text,
          )
        })
        .catch(() => {
          notify.error('复制路径失败', { description: '当前浏览器环境限制剪贴板写入' })
        })
    } else {
      notify.info('路径文本', { description: text })
    }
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

  // Explorer keyboard navigation: Arrow keys, Space (Quick Look), I (Details Drawer), Escape (Clear).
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
        const nextIdx =
          currIdx < 0
            ? delta > 0
              ? 0
              : visibleItems.length - 1
            : Math.min(visibleItems.length - 1, Math.max(0, currIdx + delta))
        const nextItem = visibleItems[nextIdx]
        if (nextItem) {
          setActiveId(nextItem.id)
          setSelectedIds(new Set([nextItem.id]))
        }
      }
    },
    [lightboxOpen, detailsOpen, selectedIds.size, activeId, visibleItems, openQuickLookById],
  )

  const handleHeaderSortToggle = (key: InboxSortKey) => {
    if (sortBy === key) {
      setSortAsc((prev) => !prev)
    } else {
      setSortBy(key)
      setSortAsc(key === 'name')
    }
  }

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
  const healthTone: StatusPillTone =
    usedPct >= 90 ? 'crimson' : usedPct >= 70 ? 'amber' : 'moss'
  const healthLabel = usedPct >= 90 ? '接近上限' : usedPct >= 70 ? '水位偏高' : '空间充裕'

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
          {/* Clickable Drive Breadcrumb Trail */}
          <nav aria-label="资料箱目录路径" className="flex min-w-0 items-center gap-1.5 text-sm">
            <button
              type="button"
              onClick={() => setCurrentFolder(null)}
              className={[
                'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] px-2 py-1 font-semibold transition-colors',
                currentFolder === null
                  ? 'bg-surface-stage text-foreground'
                  : 'text-muted-foreground hover:bg-surface-stage hover:text-foreground',
              ].join(' ')}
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

          {/* Right Storage Quota Summary + Cleanup PopConfirm */}
          <div className="flex flex-wrap items-center gap-2.5">
            <div className="flex items-center gap-2 text-xs">
              <StatusPill tone={healthTone} size="xs">
                {healthLabel}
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

        {/* Segmented Color Storage Bar */}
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
                  style={{
                    width: `${Math.min(100, pct)}%`,
                    backgroundColor: seg.color,
                  }}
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
                    onClick={() =>
                      setKindFilter((prev) => (prev === seg.key ? 'ALL' : seg.key))
                    }
                    className={[
                      'inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] px-1 py-0.5 transition-colors hover:bg-surface-stage',
                      kindFilter === seg.key ? 'font-semibold text-foreground' : '',
                    ].join(' ')}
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
        {/* Kind Filter Chips */}
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              ['ALL', '全部'],
              ['image', '图片'],
              ['doc', '文档'],
              ['code', '代码与日志'],
              ['other', '其他'],
            ] as const
          ).map(([val, label]) => {
            const active = kindFilter === val
            return (
              <button
                key={val}
                type="button"
                onClick={() => setKindFilter(val)}
                className={[
                  'inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-medium transition-colors',
                  active
                    ? 'border-primary-border bg-primary-soft font-semibold text-primary-ink'
                    : 'border-dashed border-border-control bg-card text-muted-foreground hover:border-primary hover:text-foreground',
                ].join(' ')}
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

        {/* Right Controls: Sort + View Mode + Details Drawer Toggle */}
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
              className={[
                'inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-colors',
                detailsOpen
                  ? 'border-primary bg-primary text-primary-foreground shadow-2xs'
                  : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
              ].join(' ')}
            >
              <RiInformationLine className="size-4" aria-hidden="true" />
            </button>
          </MossTooltip>
        </div>
      </div>

      {/* Folders Section (Root Level Only) */}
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
                    className={[
                      'inline-flex size-10 shrink-0 items-center justify-center rounded-[var(--r-control)] border',
                      owner
                        ? 'border-moss-border bg-moss-soft text-moss'
                        : 'border-amber-border bg-amber-soft text-amber',
                    ].join(' ')}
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
        <div className="space-y-2">
          <div className="flex items-center justify-between px-0.5 text-xs font-semibold text-muted-foreground">
            <span>文件</span>
            <span className="font-mono text-[11px] font-normal text-subtle tabular-nums">
              已展示 {visibleItems.length} / {filteredItems.length} 项
            </span>
          </div>
          <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
            {visibleItems.map((item) => {
              const kind = classifyFileKind(item)
              const selected = selectedIds.has(item.id)
              const active = activeId === item.id
              return (
                <ContextMenuPrimitive.Root key={item.id}>
                  <ContextMenuPrimitive.Trigger asChild>
                    <article
                      data-slot="inbox-file-card"
                      data-selected={selected ? 'true' : 'false'}
                      tabIndex={0}
                      aria-label={item.filename}
                      onClick={(e) => handleCardSelectClick(item, e)}
                      onDoubleClick={() => openQuickLookById(item.id)}
                      onKeyDown={(e) => handleCardKeyDown(item, e)}
                      className={[
                        'group relative flex cursor-pointer flex-col gap-2.5 rounded-[var(--r-card)] border bg-card p-3 text-left shadow-[var(--shadow-card)] transition-[border-color,box-shadow,background-color] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40',
                        selected || active
                          ? 'border-primary bg-primary-soft/25 ring-2 ring-primary/20'
                          : 'border-border hover:border-border-control hover:shadow-[var(--shadow-hover)]',
                      ].join(' ')}
                    >
                      {/* Thumbnail Stage + Floating Controls */}
                      <div className="relative">
                        <DriveThumbnail item={item} kind={kind} />

                        {/* Selection Checkbox (expanded 40px invisible touch hit-area) */}
                        <button
                          type="button"
                          aria-label={selected ? `取消选中 ${item.filename}` : `选中 ${item.filename}`}
                          aria-pressed={selected}
                          onClick={(e) => toggleSelect(item.id, e)}
                          className={[
                            'absolute top-2 left-2 inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border bg-card/90 shadow-xs backdrop-blur-xs transition-opacity duration-150 after:absolute after:-inset-1.5 after:content-[""]',
                            selected
                              ? 'border-primary text-primary opacity-100'
                              : 'border-border text-muted-foreground opacity-0 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100',
                          ].join(' ')}
                        >
                          {selected ? (
                            <RiCheckboxFill className="size-4" aria-hidden="true" />
                          ) : (
                            <RiCheckboxBlankLine className="size-4" aria-hidden="true" />
                          )}
                        </button>

                        {/* Hover Quick Look Pill (expanded invisible touch hit-area) */}
                        <button
                          type="button"
                          aria-label={`快速查看 ${item.filename}`}
                          onClick={(e) => {
                            e.stopPropagation()
                            openQuickLookById(item.id)
                          }}
                          className="absolute right-2 bottom-2 inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card/92 px-2.5 text-[11px] font-semibold text-foreground opacity-0 shadow-xs backdrop-blur-xs transition-opacity duration-150 delay-0 after:absolute after:-inset-1.5 after:content-[''] group-hover:opacity-100 group-hover:delay-[120ms] hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100"
                        >
                          <RiEyeLine className="size-3" aria-hidden="true" />
                          <span>预览</span>
                        </button>

                        {/* Action Menu Trigger (expanded invisible touch hit-area) */}
                        <DropdownMenuPrimitive.Root>
                          <DropdownMenuPrimitive.Trigger asChild>
                            <button
                              type="button"
                              aria-label={`${item.filename} 更多操作`}
                              onClick={(e) => e.stopPropagation()}
                              className="absolute top-2 right-2 inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border border-border bg-card/92 text-muted-foreground opacity-0 shadow-xs backdrop-blur-xs transition-opacity duration-150 delay-0 after:absolute after:-inset-1.5 after:content-[''] group-hover:opacity-100 group-hover:delay-[120ms] hover:border-border-control hover:text-foreground focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100"
                            >
                              <RiMore2Fill className="size-3.5" aria-hidden="true" />
                            </button>
                          </DropdownMenuPrimitive.Trigger>
                          <DropdownMenuPrimitive.Portal>
                            <DropdownMenuPrimitive.Content
                              align="end"
                              sideOffset={4}
                              onClick={(e) => e.stopPropagation()}
                              className="console-popover-surface z-50 min-w-[184px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]"
                            >
                              <DriveMenuItems
                                item={item}
                                botName={botName}
                                variant="dropdown"
                                callbacks={actionCallbacks}
                              />
                            </DropdownMenuPrimitive.Content>
                          </DropdownMenuPrimitive.Portal>
                        </DropdownMenuPrimitive.Root>
                      </div>

                      {/* File Meta Footer */}
                      <div className="min-w-0 space-y-1">
                        <div className="flex items-center gap-1.5">
                          <FileTypeIcon kind={kind} className="size-3.5 shrink-0" />
                          <span className="truncate font-mono text-[12.5px] font-semibold text-foreground">
                            {item.filename}
                          </span>
                        </div>
                        <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                          <span className="truncate">{scopeShortBadge(item.scope)}</span>
                          <span className="shrink-0 font-mono text-subtle tabular-nums">
                            {formatBytes(item.size_bytes)} · {formatStamp(item.received_at)}
                          </span>
                        </div>
                      </div>
                    </article>
                  </ContextMenuPrimitive.Trigger>

                  <ContextMenuPrimitive.Portal>
                    <ContextMenuPrimitive.Content className="console-popover-surface z-50 min-w-[196px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]">
                      <DriveMenuItems
                        item={item}
                        botName={botName}
                        variant="context"
                        callbacks={actionCallbacks}
                      />
                    </ContextMenuPrimitive.Content>
                  </ContextMenuPrimitive.Portal>
                </ContextMenuPrimitive.Root>
              )
            })}
          </div>
        </div>
      ) : (
        /* Sticky-Header Sortable Drive List View */
        <div className="overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
          <div className="scrollbar-slim max-h-[64dvh] overflow-auto overscroll-contain">
            <table className="w-full border-collapse text-left text-xs">
              <thead className="sticky top-0 z-10 border-b border-border bg-surface-stage/95 backdrop-blur-sm">
                <tr className="text-[11px] font-semibold text-muted-foreground">
                  <th className="w-9 py-2.5 pl-3.5 pr-1">
                    <button
                      type="button"
                      aria-label={
                        selectedIds.size === visibleItems.length && visibleItems.length > 0
                          ? '取消全选'
                          : '全选当前列表'
                      }
                      onClick={() => {
                        if (selectedIds.size === visibleItems.length && visibleItems.length > 0) {
                          setSelectedIds(new Set())
                        } else {
                          setSelectedIds(new Set(visibleItems.map((i) => i.id)))
                        }
                      }}
                      className="inline-flex cursor-pointer items-center text-muted-foreground hover:text-foreground"
                    >
                      {selectedIds.size === visibleItems.length && visibleItems.length > 0 ? (
                        <RiCheckboxFill className="size-4 text-primary" aria-hidden="true" />
                      ) : (
                        <RiCheckboxBlankLine className="size-4" aria-hidden="true" />
                      )}
                    </button>
                  </th>
                  <th className="py-2.5 pr-3">
                    <button
                      type="button"
                      onClick={() => handleHeaderSortToggle('name')}
                      className="inline-flex cursor-pointer items-center gap-1 font-semibold hover:text-foreground"
                    >
                      <span>名称</span>
                      {sortBy === 'name' && (
                        <span className="font-mono text-[10px] text-primary">
                          {sortAsc ? '↑' : '↓'}
                        </span>
                      )}
                    </button>
                  </th>
                  <th className="hidden py-2.5 pr-3 sm:table-cell">来源 / 隔离域</th>
                  <th className="py-2.5 pr-3 text-right">
                    <button
                      type="button"
                      onClick={() => handleHeaderSortToggle('size')}
                      className="inline-flex cursor-pointer items-center gap-1 font-semibold hover:text-foreground"
                    >
                      <span>大小</span>
                      {sortBy === 'size' && (
                        <span className="font-mono text-[10px] text-primary">
                          {sortAsc ? '↑' : '↓'}
                        </span>
                      )}
                    </button>
                  </th>
                  <th className="hidden py-2.5 pr-6 text-right md:table-cell">
                    <button
                      type="button"
                      onClick={() => handleHeaderSortToggle('newest')}
                      className="inline-flex cursor-pointer items-center gap-1 font-semibold hover:text-foreground"
                    >
                      <span>接收时间</span>
                      {sortBy === 'newest' && (
                        <span className="font-mono text-[10px] text-primary">
                          {sortAsc ? '↑' : '↓'}
                        </span>
                      )}
                    </button>
                  </th>
                  <th className="w-20 py-2.5 pr-3.5 text-right">操作</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border/75">
                {visibleItems.map((item) => {
                  const kind = classifyFileKind(item)
                  const owner = isOwnerScope(item.scope)
                  const selected = selectedIds.has(item.id)
                  const active = activeId === item.id

                  return (
                    <ContextMenuPrimitive.Root key={item.id}>
                      <ContextMenuPrimitive.Trigger asChild>
                        <tr
                          data-slot="inbox-file-row"
                          data-selected={selected ? 'true' : 'false'}
                          tabIndex={0}
                          aria-label={item.filename}
                          onClick={(e) => handleCardSelectClick(item, e)}
                          onDoubleClick={() => openQuickLookById(item.id)}
                          onKeyDown={(e) => handleCardKeyDown(item, e)}
                          className={[
                            'group cursor-pointer transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/40',
                            selected || active
                              ? 'bg-primary-soft/45'
                              : 'hover:bg-surface-stage/65',
                          ].join(' ')}
                        >
                          <td className="py-2 pl-3.5 pr-1">
                            <button
                              type="button"
                              aria-label={selected ? `取消选中 ${item.filename}` : `选中 ${item.filename}`}
                              aria-pressed={selected}
                              onClick={(e) => toggleSelect(item.id, e)}
                              className="touch-target-44 inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground hover:text-foreground"
                            >
                              {selected ? (
                                <RiCheckboxFill className="size-4 text-primary" aria-hidden="true" />
                              ) : (
                                <RiCheckboxBlankLine className="size-4" aria-hidden="true" />
                              )}
                            </button>
                          </td>
                          <td className="max-w-[320px] py-2 pr-3">
                            <div className="flex min-w-0 items-center gap-2.5">
                              <DriveThumbnail item={item} kind={kind} compact />
                              <div className="min-w-0">
                                <div className="truncate font-mono text-[12.5px] font-semibold text-foreground">
                                  {item.filename}
                                </div>
                                <div className="truncate font-mono text-[10.5px] text-subtle">
                                  {item.mime || 'application/octet-stream'}
                                </div>
                              </div>
                            </div>
                          </td>
                          <td className="hidden py-2 pr-3 sm:table-cell">
                            <StatusPill tone={owner ? 'moss' : 'amber'} size="xs">
                              {scopeShortBadge(item.scope)}
                            </StatusPill>
                          </td>
                          <td className="py-2 pr-3 text-right font-mono text-[11.5px] text-foreground tabular-nums">
                            {formatBytes(item.size_bytes)}
                          </td>
                          <td className="hidden py-2 pr-6 text-right font-mono text-[11.5px] text-muted-foreground tabular-nums md:table-cell">
                            {formatStamp(item.received_at)}
                          </td>
                          <td className="py-2 pr-3.5 text-right">
                            <div className="inline-flex items-center justify-end gap-1">
                              <MossTooltip content="快速查看">
                                <button
                                  type="button"
                                  aria-label={`快速查看 ${item.filename}`}
                                  onClick={(e) => {
                                    e.stopPropagation()
                                    openQuickLookById(item.id)
                                  }}
                                  className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground opacity-0 transition-opacity duration-150 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] hover:bg-primary-soft hover:text-primary-ink focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100"
                                >
                                  <RiEyeLine className="size-3.5" aria-hidden="true" />
                                </button>
                              </MossTooltip>

                              <DropdownMenuPrimitive.Root>
                                <DropdownMenuPrimitive.Trigger asChild>
                                  <button
                                    type="button"
                                    aria-label={`${item.filename} 更多操作`}
                                    onClick={(e) => e.stopPropagation()}
                                    className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground"
                                  >
                                    <RiMore2Fill className="size-3.5" aria-hidden="true" />
                                  </button>
                                </DropdownMenuPrimitive.Trigger>
                                <DropdownMenuPrimitive.Portal>
                                  <DropdownMenuPrimitive.Content
                                    align="end"
                                    sideOffset={4}
                                    onClick={(e) => e.stopPropagation()}
                                    className="console-popover-surface z-50 min-w-[184px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]"
                                  >
                                    <DriveMenuItems
                                      item={item}
                                      botName={botName}
                                      variant="dropdown"
                                      callbacks={actionCallbacks}
                                    />
                                  </DropdownMenuPrimitive.Content>
                                </DropdownMenuPrimitive.Portal>
                              </DropdownMenuPrimitive.Root>
                            </div>
                          </td>
                        </tr>
                      </ContextMenuPrimitive.Trigger>

                      <ContextMenuPrimitive.Portal>
                        <ContextMenuPrimitive.Content className="console-popover-surface z-50 min-w-[196px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]">
                          <DriveMenuItems
                            item={item}
                            botName={botName}
                            variant="context"
                            callbacks={actionCallbacks}
                          />
                        </ContextMenuPrimitive.Content>
                      </ContextMenuPrimitive.Portal>
                    </ContextMenuPrimitive.Root>
                  )
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* Progressive Pagination Sentinel + Fallback Trigger */}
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

      {/* Contextual Floating Selection Pill Bar */}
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

      {/* Toggleable Right Details Drawer (Closed by default) */}
      <DetailSheet
        open={detailsOpen}
        onOpenChange={setDetailsOpen}
        size="form"
        eyebrow={
          activeItem ? (
            <StatusPill tone={isOwnerScope(activeItem.scope) ? 'moss' : 'amber'} size="xs">
              {scopeShortBadge(activeItem.scope)}
            </StatusPill>
          ) : undefined
        }
        title={activeItem ? activeItem.filename : '资料详情'}
        footer={
          activeItem ? (
            <>
              <button
                type="button"
                onClick={() => openQuickLookById(activeItem.id)}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
              >
                <RiEyeLine className="size-3.5" aria-hidden="true" />
                <span>全屏预览</span>
              </button>
              <a
                href={activeItem.preview_url}
                download={activeItem.filename}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-surface-stage"
              >
                <RiDownload2Line className="size-3.5" aria-hidden="true" />
                <span>下载</span>
              </a>
              <PopConfirm
                side="top"
                align="end"
                mask
                triggerWrapperClassName="ml-auto"
                title={`让 ${botName} 读取并总结此文件？`}
                description={activeItem.filename}
                confirmLabel="派发读取"
                confirmingLabel="派发中…"
                onConfirm={() => handleInspectItems([activeItem])}
                trigger={
                  <button
                    type="button"
                    disabled={inspectCooldown.active}
                    aria-label={`让 ${botName} 读取并总结 ${activeItem.filename}`}
                    className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-primary-border bg-primary-soft px-3 text-xs font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
                  >
                    <RiSparkling2Line className="size-3.5" aria-hidden="true" />
                    <span className="font-mono tabular-nums">
                      {inspectCooldown.active
                        ? `已派发 ${inspectCooldown.remainingSec}s`
                        : '让分身读取总结'}
                    </span>
                  </button>
                }
              />
            </>
          ) : undefined
        }
      >
        {activeItem ? (
          <>
            <button
              type="button"
              onClick={() => openQuickLookById(activeItem.id)}
              aria-label={`全屏预览 ${activeItem.filename}`}
              className="group block w-full cursor-pointer overflow-hidden rounded-[var(--r-control)] text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40"
            >
              <DriveThumbnail item={activeItem} kind={classifyFileKind(activeItem)} />
            </button>

            <section className="space-y-2.5 rounded-[var(--r-control)] border border-border bg-card p-3.5 text-xs">
              <div className="flex items-center justify-between gap-2">
                <span className="text-muted-foreground">安全边界</span>
                <StatusPill tone={isOwnerScope(activeItem.scope) ? 'moss' : 'amber'} size="xs">
                  {isOwnerScope(activeItem.scope) ? 'Owner 信任来源' : '外部附件 · 已套隔离壳'}
                </StatusPill>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-muted-foreground">MIME 类型</span>
                <span className="font-mono text-foreground">
                  {activeItem.mime || 'application/octet-stream'}
                </span>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-muted-foreground">文件大小</span>
                <span className="font-mono text-foreground tabular-nums">
                  {formatBytes(activeItem.size_bytes)}
                </span>
              </div>
              {activeItem.width && activeItem.height && (
                <div className="flex items-center justify-between gap-2">
                  <span className="text-muted-foreground">图像尺寸</span>
                  <span className="font-mono text-foreground tabular-nums">
                    {activeItem.width} × {activeItem.height}
                  </span>
                </div>
              )}
              <div className="flex items-center justify-between gap-2">
                <span className="text-muted-foreground">接收时间</span>
                <span className="font-mono text-foreground tabular-nums">
                  {formatStamp(activeItem.received_at)}
                </span>
              </div>
            </section>

            <section className="space-y-1.5">
              <div className="flex items-center justify-between text-xs">
                <span className="font-semibold text-muted-foreground">本地相对路径</span>
                <button
                  type="button"
                  onClick={() => handleCopyPath(activeItem.rel_path)}
                  className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1.5 py-0.5 text-[11px] font-medium text-primary-ink transition-colors hover:bg-primary-soft"
                >
                  <RiFileCopyLine className="size-3" aria-hidden="true" />
                  <span>复制</span>
                </button>
              </div>
              <div className="break-all rounded-[var(--r-control)] border border-border bg-surface-stage px-3 py-2 font-mono text-[11.5px] text-foreground">
                {activeItem.rel_path}
              </div>
            </section>
          </>
        ) : (
          <div className="py-10 text-center text-xs text-muted-foreground">
            点击任意文件即可在此查看元信息、路径与分身操作。
          </div>
        )}
      </DetailSheet>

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
