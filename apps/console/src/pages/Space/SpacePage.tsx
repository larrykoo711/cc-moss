import {
  RiDeleteBin6Line,
  RiFolder3Line,
  RiFolderOpenLine,
  RiRefreshLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  CloudDriveExplorer,
  FileTypeIcon,
  formatDriveBytes,
  MossTooltip,
  PopConfirm,
  useDashboardRefresh,
  type DriveEntry,
  type DriveLabels,
} from '../../components/larry-ui'
import type {
  SearchFilterToken,
  SearchQualifierDef,
  SearchQuickBadge,
} from '../../larry-ui/console/search-model'
import { api, isDemoMode } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { formatShortTimestamp } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import { useMossEvents } from '../../lib/sse'
import type { DeliverableItem, InboxResponse } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import {
  MediaLightbox,
  type MediaLightboxItem,
} from '../../larry-ui/ai/media-lightbox-and-versions'
import {
  buildDemoPreview,
  buildSpaceDriveModel,
  buildSpaceSpotlightMedia,
  MAX_PREVIEW_FETCH_BYTES,
  resolveInitialSpaceFolderId,
  resolveSpaceTopSection,
  serializeSpaceFolderParam,
  type SpacePreviewData,
} from './spaceAdapter'

export interface SpacePageProps {
  botName?: string
  headerCenter?: ReactNode
  initialFolder?: string | null
  refreshSeq?: number
  onFolderParamChange?: (folderParam: string | null) => void
}

const MAX_EXCERPT_CHARS = 16_000
const PREVIEW_CONCURRENCY = 4

const SPACE_SPOTLIGHT_QUALIFIERS: readonly SearchQualifierDef[] = [
  {
    key: 'type',
    label: '类型',
    valueLabels: {
      image: '图片',
      document: '文档',
      code: '代码',
      video: '视频',
      archive: '归档',
      folder: '文件夹',
    },
    suggestions: [
      { value: 'image', label: '图片' },
      { value: 'document', label: '文档' },
      { value: 'code', label: '代码' },
      { value: 'video', label: '视频' },
      { value: 'archive', label: '归档' },
      { value: 'folder', label: '文件夹' },
    ],
  },
  {
    key: 'ext',
    label: '格式',
    valueLabels: {
      pdf: 'PDF',
      png: 'PNG',
      jpg: 'JPG',
      gif: 'GIF',
      webp: 'WEBP',
      svg: 'SVG',
      md: 'Markdown',
      html: 'HTML',
      json: 'JSON',
      zip: 'ZIP',
    },
    suggestions: [
      { value: 'pdf', label: 'PDF' },
      { value: 'png', label: 'PNG' },
      { value: 'jpg', label: 'JPG' },
      { value: 'gif', label: 'GIF' },
      { value: 'webp', label: 'WEBP' },
      { value: 'md', label: 'Markdown' },
      { value: 'html', label: 'HTML' },
    ],
  },
  {
    key: 'in',
    label: '分区',
    valueLabels: {
      gallery: '成品画廊',
      inbox: '资料箱',
    },
    suggestions: [
      { value: 'gallery', label: '成品画廊' },
      { value: 'inbox', label: '资料箱' },
    ],
  },
]

const SPACE_SPOTLIGHT_QUICK_BADGES: readonly SearchQuickBadge[] = [
  { id: 'type-image', label: '图片', token: { key: 'type', value: 'image', label: '类型: 图片' } },
  { id: 'ext-pdf', label: 'PDF', token: { key: 'ext', value: 'pdf', label: '格式: PDF' } },
  { id: 'ext-png', label: 'PNG', token: { key: 'ext', value: 'png', label: '格式: PNG' } },
  { id: 'ext-webp', label: 'WEBP', token: { key: 'ext', value: 'webp', label: '格式: WEBP' } },
  { id: 'ext-html', label: 'HTML', token: { key: 'ext', value: 'html', label: '格式: HTML' } },
  { id: 'ext-md', label: 'Markdown', token: { key: 'ext', value: 'md', label: '格式: Markdown' } },
  { id: 'type-code', label: '代码', token: { key: 'type', value: 'code', label: '类型: 代码' } },
  { id: 'in-gallery', label: '成品画廊', token: { key: 'in', value: 'gallery', label: '分区: 成品画廊' } },
  { id: 'in-inbox', label: '资料箱', token: { key: 'in', value: 'inbox', label: '分区: 资料箱' } },
]

/**
 * Raycast-style space-triggered command map:
 * typing any file-type keyword + Space inside Cmd+K Spotlight converts it into a filter chip.
 */
const SPACE_SPOTLIGHT_COMMAND_ALIASES: Readonly<Record<string, SearchFilterToken>> = {
  pdf: { key: 'ext', value: 'pdf', label: '格式: PDF' },
  image: { key: 'type', value: 'image', label: '类型: 图片' },
  img: { key: 'type', value: 'image', label: '类型: 图片' },
  jpg: { key: 'ext', value: 'jpg', label: '格式: JPG' },
  jpeg: { key: 'ext', value: 'jpg', label: '格式: JPG' },
  png: { key: 'ext', value: 'png', label: '格式: PNG' },
  gif: { key: 'ext', value: 'gif', label: '格式: GIF' },
  webp: { key: 'ext', value: 'webp', label: '格式: WEBP' },
  svg: { key: 'ext', value: 'svg', label: '格式: SVG' },
  md: { key: 'ext', value: 'md', label: '格式: Markdown' },
  markdown: { key: 'ext', value: 'md', label: '格式: Markdown' },
  html: { key: 'ext', value: 'html', label: '格式: HTML' },
  htm: { key: 'ext', value: 'html', label: '格式: HTML' },
  doc: { key: 'type', value: 'document', label: '类型: 文档' },
  docs: { key: 'type', value: 'document', label: '类型: 文档' },
  document: { key: 'type', value: 'document', label: '类型: 文档' },
  code: { key: 'type', value: 'code', label: '类型: 代码' },
  json: { key: 'ext', value: 'json', label: '格式: JSON' },
  txt: { key: 'ext', value: 'txt', label: '格式: TXT' },
  video: { key: 'type', value: 'video', label: '类型: 视频' },
  mp4: { key: 'ext', value: 'mp4', label: '格式: MP4' },
  zip: { key: 'ext', value: 'zip', label: '格式: ZIP' },
  archive: { key: 'type', value: 'archive', label: '类型: 归档' },
  folder: { key: 'type', value: 'folder', label: '类型: 文件夹' },
  dir: { key: 'type', value: 'folder', label: '类型: 文件夹' },
  gallery: { key: 'in', value: 'gallery', label: '分区: 成品画廊' },
  outbox: { key: 'in', value: 'gallery', label: '分区: 成品画廊' },
  inbox: { key: 'in', value: 'inbox', label: '分区: 资料箱' },
}

function extractNormalizedExts(filename: string): string[] {
  const dot = filename.lastIndexOf('.')
  if (dot <= 0 || dot === filename.length - 1) return []
  const ext = filename.slice(dot + 1).toLowerCase()
  if (ext === 'jpeg') return ['jpeg', 'jpg']
  if (ext === 'htm') return ['htm', 'html']
  if (ext === 'markdown' || ext === 'mdx') return [ext, 'md']
  return [ext]
}

const SPACE_DRIVE_LABELS: DriveLabels = {
  root: '全部空间',
  allCategory: '全部',
  categories: {
    image: '图片',
    video: '视频',
    document: '文档',
    code: '代码',
    archive: '归档',
    other: '其他',
  },
  categoryFilterLabel: '文件类型筛选',
  foldersHeading: '文件夹',
  filesHeading: '文件',
  sortBy: '排序方式',
  sortFields: {
    name: '名称',
    updatedAt: '时间',
    size: '大小',
  },
  sortAscending: '升序',
  sortDescending: '降序',
  gridView: '网格视图',
  listView: '列表视图',
  inspector: '详情',
  inspectorEmpty: '选一个文件夹或文件看详情',
  closeInspector: '关闭详情',
  quickLook: '快速查看',
  open: '打开',
  inspectInfo: '查看详情',
  download: '下载',
  share: '复制路径',
  searchPlaceholder: '筛选当前目录或展开检索…',
  spotlightTitle: '检索空间文件',
  spotlightPlaceholder: '搜索成品画廊与资料箱中的全部文件…',
  spotlightHandoff: '在当前目录应用筛选',
  emptyFolder: '此目录暂无文件',
  emptyFiltered: '当前筛选条件下没有匹配文件',
  resetFilters: '重置筛选',
  storageLabel: '空间存储配额',
  scopes: {
    private: 'Owner 私聊',
    shared: '交付成品',
    isolated: '频道隔离',
    readonly: '只读',
  },
  columns: {
    name: '名称',
    type: '类型',
    size: '大小',
    updated: '时间',
    actions: '操作',
  },
  meta: {
    size: '大小',
    type: '类型',
    owner: '来源',
    updated: '时间',
    dimensions: '尺寸',
    path: '路径',
    scope: '作用域',
    items: '包含项目',
  },
}

function triggerBrowserDownload(url: string, filename: string): void {
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = filename
  anchor.rel = 'noreferrer'
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
}

// Module-level SWR cache eliminates route-switch skeleton flicker
let cachedSpaceDeliverables: DeliverableItem[] | null = null
let cachedSpaceInbox: InboxResponse | null = null

function readPersistedSpaceViewMode(): 'grid' | 'list' {
  if (typeof window === 'undefined') return 'grid'
  try {
    const raw =
      window.localStorage.getItem('cc-moss:space:view-mode:view-mode') ??
      window.localStorage.getItem('cc-moss:space:view-mode')
    if (!raw) return 'grid'
    if (raw === 'list' || raw === '"list"') return 'list'
    if (raw === 'grid' || raw === '"grid"') return 'grid'
    const parsed: unknown = JSON.parse(raw)
    return parsed === 'list' ? 'list' : 'grid'
  } catch {
    return 'grid'
  }
}

export function SpacePage({
  botName = 'Moss',
  headerCenter,
  initialFolder = null,
  refreshSeq = 0,
  onFolderParamChange,
}: Readonly<SpacePageProps>) {
  const [deliverables, setDeliverables] = useState<DeliverableItem[]>(
    () => cachedSpaceDeliverables ?? [],
  )
  const [inbox, setInbox] = useState<InboxResponse | null>(() => cachedSpaceInbox)
  const [loading, setLoading] = useState(
    () => cachedSpaceDeliverables === null && cachedSpaceInbox === null,
  )
  const skeletonViewMode = useMemo(() => readPersistedSpaceViewMode(), [])
  const [deliverablesError, setDeliverablesError] = useState<string | null>(null)
  const [inboxError, setInboxError] = useState<string | null>(null)
  const [folderId, setFolderId] = useState<string | null>(() =>
    resolveInitialSpaceFolderId(initialFolder),
  )
  const [previewCache, setPreviewCache] = useState<Record<string, SpacePreviewData>>({})
  const [spotlightLightboxItem, setSpotlightLightboxItem] = useState<MediaLightboxItem | null>(null)

  const loadAbortRef = useRef<AbortController | null>(null)
  const previewInFlightRef = useRef<Set<string>>(new Set())
  const prevRefreshSeqRef = useRef(refreshSeq)

  // Sync controlled folder when route query parameter changes externally (e.g. Spotlight / Overview links)
  useEffect(() => {
    const resolved = resolveInitialSpaceFolderId(initialFolder)
    setFolderId((prev) => (prev === resolved ? prev : resolved))
  }, [initialFolder])

  const handleFolderChange = useCallback(
    (nextFolderId: string | null) => {
      setFolderId(nextFolderId)
      onFolderParamChange?.(serializeSpaceFolderParam(nextFolderId))
    },
    [onFolderParamChange],
  )

  const loadAll = useCallback(async (options?: { silent?: boolean }) => {
    const silent = options?.silent ?? false
    loadAbortRef.current?.abort()
    const controller = new AbortController()
    loadAbortRef.current = controller

    if (!silent) {
      setLoading(true)
    }

    try {
      const [delRes, inboxRes] = await Promise.allSettled([
        api.getDeliverables(controller.signal),
        api.getInbox(controller.signal),
      ])

      if (controller.signal.aborted) return

      if (delRes.status === 'fulfilled') {
        cachedSpaceDeliverables = delRes.value.items
        setDeliverables(delRes.value.items)
        setDeliverablesError(null)
      } else {
        const err = delRes.reason
        setDeliverablesError(err instanceof Error ? err.message : '加载成品画廊失败')
      }

      if (inboxRes.status === 'fulfilled') {
        cachedSpaceInbox = inboxRes.value
        setInbox(inboxRes.value)
        setInboxError(null)
      } else {
        const err = inboxRes.reason
        setInboxError(err instanceof Error ? err.message : '加载资料箱失败')
      }
    } finally {
      if (loadAbortRef.current === controller) {
        loadAbortRef.current = null
      }
      if (!controller.signal.aborted) {
        setLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    const hasCache = cachedSpaceDeliverables !== null || cachedSpaceInbox !== null
    void loadAll({ silent: hasCache })
    return () => {
      loadAbortRef.current?.abort()
    }
  }, [loadAll])

  useEffect(() => {
    if (prevRefreshSeqRef.current === refreshSeq) return
    prevRefreshSeqRef.current = refreshSeq
    void loadAll({ silent: true })
  }, [refreshSeq, loadAll])

  useMossEvents(
    () => {
      void loadAll({ silent: true })
    },
    { kinds: ['todos', 'overview'] },
  )

  const driveModel = useMemo(
    () =>
      buildSpaceDriveModel({
        deliverables,
        inbox,
        botName,
        previewCache,
        formatTimestamp: formatShortTimestamp,
      }),
    [deliverables, inbox, botName, previewCache],
  )

  // Reset invalid deep-linked folder once data finishes loading
  useEffect(() => {
    if (loading || folderId === null) return
    const exists = driveModel.entries.some(
      (entry) => entry.kind === 'folder' && entry.id === folderId,
    )
    if (!exists) {
      handleFolderChange(null)
    }
  }, [loading, folderId, driveModel.entries, handleFolderChange])

  // Lazily hydrate HTML and text/code previews for files inside the active folder
  useEffect(() => {
    const candidates = driveModel.entries
      .filter((entry) => entry.kind === 'file' && entry.parentId === folderId)
      .map((entry) => driveModel.metaById[entry.id])
      .filter((meta): meta is NonNullable<typeof meta> => {
        if (!meta) return false
        if (!meta.isHtml && !meta.isTextPreviewable) return false
        if (meta.sizeBytes > MAX_PREVIEW_FETCH_BYTES) return false
        if (previewCache[meta.id] !== undefined) return false
        if (previewInFlightRef.current.has(meta.id)) return false
        return true
      })
      .slice(0, 12)

    if (candidates.length === 0) return

    if (isDemoMode()) {
      const demoUpdates: Record<string, SpacePreviewData> = {}
      for (const meta of candidates) {
        const preview = buildDemoPreview(meta)
        if (preview) demoUpdates[meta.id] = preview
      }
      if (Object.keys(demoUpdates).length > 0) {
        setPreviewCache((prev) => ({ ...prev, ...demoUpdates }))
      }
      return
    }

    const controller = new AbortController()
    let cursor = 0

    const worker = async () => {
      while (!controller.signal.aborted && cursor < candidates.length) {
        const meta = candidates[cursor++]
        if (!meta || !meta.previewUrl) continue
        previewInFlightRef.current.add(meta.id)
        try {
          const res = await fetch(meta.previewUrl, {
            method: 'GET',
            credentials: 'same-origin',
            signal: controller.signal,
          })
          if (!res.ok || controller.signal.aborted) continue
          const rawText = await res.text()
          if (controller.signal.aborted) continue
          const nextData: SpacePreviewData = meta.isHtml
            ? { html: rawText }
            : {
                excerpt:
                  rawText.length > MAX_EXCERPT_CHARS
                    ? `${rawText.slice(0, MAX_EXCERPT_CHARS)}\n\n…（内容较长，请下载原件查看完整文件）`
                    : rawText,
              }
          setPreviewCache((prev) =>
            prev[meta.id] !== undefined ? prev : { ...prev, [meta.id]: nextData },
          )
        } catch {
          // Non-fatal: fallback to metadata summary or download link in Quick Look
        } finally {
          previewInFlightRef.current.delete(meta.id)
        }
      }
    }

    const workerCount = Math.min(PREVIEW_CONCURRENCY, candidates.length)
    for (let i = 0; i < workerCount; i += 1) {
      void worker()
    }

    return () => {
      controller.abort()
    }
  }, [driveModel.entries, driveModel.metaById, folderId, previewCache])

  const activeTopSection = useMemo(() => resolveSpaceTopSection(folderId), [folderId])

  const handleDownload = useCallback(
    (entries: readonly DriveEntry[]) => {
      const files = entries.filter((entry) => entry.kind === 'file')
      if (files.length === 0) {
        notify.info('请先选中具体文件')
        return
      }

      let downloaded = 0
      for (const file of files) {
        const meta = driveModel.metaById[file.id]
        const url = meta?.downloadUrl ?? file.src
        if (!url) continue
        triggerBrowserDownload(url, file.name)
        downloaded += 1
      }

      if (downloaded === 1) {
        notify.success(`开始下载 ${files[0]!.name}`)
      } else if (downloaded > 1) {
        notify.success(`开始下载 ${downloaded} 个文件`)
      }
    },
    [driveModel.metaById],
  )

  const handleCopyPaths = useCallback(
    (entries: readonly DriveEntry[]) => {
      const paths = entries
        .map((entry) => driveModel.metaById[entry.id]?.canonicalPath ?? entry.name)
        .filter(Boolean)
      if (paths.length === 0) return
      const joined = paths.join('\n')
      const subject = paths.length > 1 ? `${paths.length} 条路径` : '文件路径'
      void copyWithToast(joined, subject, {
        detail: joined,
        errorTitle: '复制路径失败',
        errorDescription: '当前浏览器环境限制剪贴板写入',
      })
    },
    [driveModel.metaById],
  )

  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const cleanupCooldown = useActionCooldown('space:cleanup-inbox-cache', 60)

  const handleCleanupInboxCache = useCallback(async () => {
    if (!guardAction('整理资料箱')) return
    const toastHandle = notify.loading('我去翻一下资料箱…', {
      id: 'space-inbox-cleanup',
    })
    try {
      await api.dispatchInboxAction('cleanup')
      cleanupCooldown.trigger()
      toastHandle.settle.success('我开始整理资料箱了', {
        description: '稍后在 Slack 问你删哪些。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        toastHandle.dismiss()
        return
      }
      toastHandle.settle.error('暂时没能开始整理', {
        description: err instanceof Error ? err.message : '稍后再试',
      })
      throw err
    }
  }, [cleanupCooldown, guardAction])

  const handleOpenLocalFinder = useCallback(async () => {
    const subdir =
      activeTopSection === 'gallery'
        ? 'outbox'
        : activeTopSection === 'inbox'
          ? 'media-inbox'
          : undefined
    const label =
      subdir === 'outbox'
        ? '成品画廊'
        : subdir === 'media-inbox'
          ? '资料箱'
          : '我的家目录'
    try {
      await api.openKnowledgeFinder(subdir)
      notify.success(`已在 Finder 中打开${label}`)
    } catch (err) {
      notify.error('打开 Finder 失败', {
        description: err instanceof Error ? err.message : '请检查本地文件系统访问权限',
      })
    }
  }, [activeTopSection])

  // Register all Space folders & files into Global Header Spotlight (Cmd+K)
  // with Raycast-style file-type commands (`pdf `, `image `, `png `, `gif `, etc.) + split preview
  const pageSearchItems = useMemo<PageSearchItem[]>(
    () =>
      driveModel.entries.map((entry) => {
        const meta = driveModel.metaById[entry.id]
        const isFolder = entry.kind === 'folder'
        const group = isFolder
          ? 'folders'
          : meta?.source === 'gallery'
            ? 'gallery'
            : 'inbox'
        const exts = isFolder ? [] : extractNormalizedExts(entry.name)
        const categoryFacet = isFolder ? 'folder' : (entry.category ?? 'other')
        const sectionFacet =
          meta?.source === 'gallery'
            ? 'gallery'
            : meta?.source === 'inbox'
              ? 'inbox'
              : entry.id.includes('gallery')
                ? 'gallery'
                : 'inbox'
        const displayPath = entry.path ?? meta?.canonicalPath ?? entry.name
        const categoryLabel = isFolder
          ? '文件夹'
          : (SPACE_DRIVE_LABELS.categories?.[entry.category ?? 'other'] ?? '文件')
        const previewMedia = buildSpaceSpotlightMedia(entry)

        return {
          id: `space:${entry.id}`,
          title: entry.name,
          subtitle: displayPath,
          group,
          badge: isFolder
            ? `${entry.itemCount ?? 0} 项`
            : meta?.source === 'gallery'
              ? '成品'
              : '资料',
          metaText: isFolder ? entry.updatedAt : formatDriveBytes(entry.sizeBytes),
          keywords: [
            entry.name,
            entry.owner ?? '',
            entry.mimeType ?? '',
            displayPath,
            entry.excerpt ?? '',
            ...exts,
          ].filter(Boolean),
          facets: {
            type: [categoryFacet, categoryLabel],
            ext: exts,
            in: [sectionFacet],
          },
          preview: {
            eyebrow: isFolder ? '空间目录' : meta?.source === 'gallery' ? '成品画廊' : '资料箱',
            media: previewMedia,
            summary: entry.excerpt
              ? entry.excerpt.slice(0, 160)
              : `${categoryLabel} · ${isFolder ? `${entry.itemCount ?? 0} 项` : formatDriveBytes(entry.sizeBytes)}`,
            fields: [
              { label: '类型', value: entry.mimeType ?? categoryLabel, mono: Boolean(entry.mimeType) },
              { label: '大小', value: formatDriveBytes(entry.sizeBytes), mono: true },
              ...(entry.dimensions ? [{ label: '尺寸', value: entry.dimensions, mono: true }] : []),
              { label: '时间', value: entry.updatedAt, mono: true },
              { label: '路径', value: displayPath, mono: true, kind: 'path' as const },
            ],
          },
          icon: isFolder ? (
            <RiFolder3Line className="size-4 text-primary" aria-hidden="true" />
          ) : (
            <FileTypeIcon
              name={entry.name}
              mimeType={entry.mimeType}
              category={entry.category}
              size={18}
            />
          ),
          onSelect: () => {
            if (isFolder) {
              handleFolderChange(entry.id)
            } else {
              handleFolderChange(entry.parentId)
              notify.info(`已定位至「${entry.name}」所在目录`, {
                description: displayPath,
              })
            }
          },
          onOpenMedia:
            !isFolder && previewMedia
              ? () => {
                  handleFolderChange(entry.parentId)
                  if (previewMedia.kind === 'image' && previewMedia.src) {
                    setSpotlightLightboxItem({
                      id: entry.id,
                      kind: 'image',
                      src: previewMedia.src,
                      alt: entry.name,
                      caption: entry.name,
                      dimensions: entry.dimensions,
                      downloadUrl: meta?.downloadUrl ?? previewMedia.src,
                      meta: [
                        { label: '类型', value: entry.mimeType ?? categoryLabel, mono: Boolean(entry.mimeType) },
                        { label: '大小', value: formatDriveBytes(entry.sizeBytes), mono: true },
                        ...(entry.dimensions ? [{ label: '尺寸', value: entry.dimensions, mono: true }] : []),
                        { label: '时间', value: entry.updatedAt, mono: true },
                        { label: '位置', value: displayPath, mono: true, kind: 'path' },
                      ],
                    })
                  } else if (meta?.previewUrl) {
                    window.open(meta.previewUrl, '_blank', 'noopener,noreferrer')
                  }
                }
              : undefined,
        }
      }),
    [driveModel.entries, driveModel.metaById, handleFolderChange],
  )

  usePageSearch({
    placeholder: '搜索空间（pdf / image / png + 空格）…',
    layout: 'split',
    items: pageSearchItems,
    qualifiers: SPACE_SPOTLIGHT_QUALIFIERS,
    quickBadges: SPACE_SPOTLIGHT_QUICK_BADGES,
    commandAliases: SPACE_SPOTLIGHT_COMMAND_ALIASES,
    groupLabels: {
      gallery: '成品画廊',
      inbox: '资料箱',
      folders: '空间目录',
    },
  })

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        <MossTooltip
          side="bottom"
          content={
            activeTopSection === 'gallery'
              ? '在 Finder 中打开成品画廊'
              : activeTopSection === 'inbox'
                ? '在 Finder 中打开资料箱'
                : '在 Finder 中打开工作空间'
          }
        >
          <button
            type="button"
            aria-label="在 Finder 中打开当前目录"
            onClick={() => void handleOpenLocalFinder()}
            className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2 text-xs font-medium text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink sm:px-2.5"
          >
            <RiFolderOpenLine className="size-3.5 shrink-0" aria-hidden="true" />
            <span className="hidden lg:inline">Finder</span>
          </button>
        </MossTooltip>

        <PopConfirm
          side="bottom"
          align="end"
          mask
          title="整理下资料箱？"
          description="我找出占空间的旧文件，在 Slack 问你删不删。"
          confirmLabel="去整理"
          confirmingLabel="开始中…"
          onConfirm={handleCleanupInboxCache}
          trigger={
            <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
              <span className="inline-flex">
                <button
                  type="button"
                  disabled={cleanupCooldown.active || isFrozen}
                  aria-label="清理旧文件"
                  className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-50 sm:px-2.5"
                >
                  <RiDeleteBin6Line className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span className="hidden font-mono tabular-nums xl:inline">
                    {cleanupCooldown.active
                      ? `整理中 · ${cleanupCooldown.remainingSec}s`
                      : '清理旧文件'}
                  </span>
                </button>
              </span>
            </MossTooltip>
          }
        />
      </div>
    ),
    [
      isFrozen,
      freezeTooltip,
      activeTopSection,
      cleanupCooldown.active,
      cleanupCooldown.remainingSec,
      handleCleanupInboxCache,
      handleOpenLocalFinder,
    ],
  )

  usePageChrome({
    center: headerCenter,
    right: headerRight,
    layoutMode: 'fixed',
    contentMaxWidth: 'full',
    contentPadding: 'compact',
  })

  useDashboardRefresh(
    () => loadAll({ silent: cachedSpaceDeliverables !== null || cachedSpaceInbox !== null }),
    { mode: 'auto', label: '刷新空间文件' },
  )

  const combinedError = deliverablesError && inboxError
    ? `成品画廊：${deliverablesError}；资料箱：${inboxError}`
    : deliverablesError
      ? `成品画廊刷新失败：${deliverablesError}`
      : inboxError
        ? `资料箱刷新失败：${inboxError}`
        : null

  return (
    <div data-slot="space-page" className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5">
      {combinedError && (
        <div
          role="alert"
          className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3.5 py-2 text-xs text-crimson-ink"
        >
          <span>{combinedError}</span>
          <button
            type="button"
            onClick={() => void loadAll()}
            className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2 py-0.5 text-[11px] font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )}

      {loading && deliverables.length === 0 && inbox === null ? (
        <div
          aria-busy="true"
          aria-label="空间加载中"
          className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-2xs"
        >
          {/* Finder toolbar skeleton */}
          <div className="flex h-12 shrink-0 items-center justify-between gap-3 border-b border-border/70 px-4">
            <div className="larry-shimmer h-6 w-44 rounded-[var(--r-control-sm)]" />
            <div className="larry-shimmer h-7 w-20 rounded-[var(--r-control-sm)]" />
          </div>

          {/* Category filter pill strip skeleton */}
          <div className="flex items-center gap-2 px-4 pt-3">
            <div className="larry-shimmer h-6 w-16 rounded-full" />
            <div className="larry-shimmer h-6 w-16 rounded-full" />
            <div className="larry-shimmer h-6 w-16 rounded-full" />
          </div>

          {/* View-mode-accurate body skeleton */}
          {skeletonViewMode === 'list' ? (
            <div className="flex flex-col gap-2 p-4">
              {Array.from({ length: 7 }).map((_, idx) => (
                <div key={idx} className="larry-shimmer h-10 rounded-[var(--r-control-sm)]" />
              ))}
            </div>
          ) : (
            <div className="grid grid-cols-2 gap-3 p-4 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-6">
              {Array.from({ length: 8 }).map((_, idx) => (
                <div key={idx} className="larry-shimmer h-[124px] rounded-[var(--r-card)]" />
              ))}
            </div>
          )}
        </div>
      ) : (
        <CloudDriveExplorer
          entries={driveModel.entries}
          folderId={folderId}
          onFolderChange={handleFolderChange}
          storageKey="cc-moss:space:view-mode"
          defaultViewMode="grid"
          defaultGridDensity="compact"
          fileIconVariant="default"
          fileIconTone="muted"
          searchable={false}
          framed
          quota={driveModel.quota}
          labels={SPACE_DRIVE_LABELS}
          onDownload={handleDownload}
          onShare={handleCopyPaths}
          className="min-h-0 flex-1"
        />
      )}

      {spotlightLightboxItem && (
        <MediaLightbox
          open
          onOpenChange={(nextOpen) => {
            if (!nextOpen) setSpotlightLightboxItem(null)
          }}
          items={[spotlightLightboxItem]}
          activeIndex={0}
          onIndexChange={() => {}}
        />
      )}
    </div>
  )
}
