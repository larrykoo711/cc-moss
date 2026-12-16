import {
  RiDeleteBin6Line,
  RiFolder3Line,
  RiFolderOpenLine,
  RiFolderReceivedLine,
  RiGalleryView2,
  RiHardDrive2Line,
  RiRefreshLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  AdaptiveTabSwitch,
  CloudDriveExplorer,
  FileTypeIcon,
  formatDriveBytes,
  MossTooltip,
  PopConfirm,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type DriveEntry,
  type DriveLabels,
} from '../../components/larry-ui'
import { api, isDemoMode } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { formatShortTimestamp } from '../../lib/format'
import { notify } from '../../lib/notify'
import { useMossEvents } from '../../lib/sse'
import type { DeliverableItem, InboxResponse } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import {
  buildDemoPreview,
  buildSpaceDriveModel,
  MAX_PREVIEW_FETCH_BYTES,
  resolveInitialSpaceFolderId,
  resolveSpaceTopSection,
  serializeSpaceFolderParam,
  SPACE_GALLERY_FOLDER_ID,
  SPACE_INBOX_FOLDER_ID,
  type SpacePreviewData,
  type SpaceTopSection,
} from './spaceAdapter'

export interface SpacePageProps {
  botName?: string
  initialFolder?: string | null
  refreshSeq?: number
  onFolderParamChange?: (folderParam: string | null) => void
}

const MAX_EXCERPT_CHARS = 16_000
const PREVIEW_CONCURRENCY = 4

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
  inspectorEmpty: '选择任意文件夹或文件查看路径、尺寸与归属详情',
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
    path: '位置',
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

export function SpacePage({
  botName = 'Moss',
  initialFolder = null,
  refreshSeq = 0,
  onFolderParamChange,
}: Readonly<SpacePageProps>) {
  const [deliverables, setDeliverables] = useState<DeliverableItem[]>([])
  const [inbox, setInbox] = useState<InboxResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [deliverablesError, setDeliverablesError] = useState<string | null>(null)
  const [inboxError, setInboxError] = useState<string | null>(null)
  const [folderId, setFolderId] = useState<string | null>(() =>
    resolveInitialSpaceFolderId(initialFolder),
  )
  const [previewCache, setPreviewCache] = useState<Record<string, SpacePreviewData>>({})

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
        setDeliverables(delRes.value.items)
        setDeliverablesError(null)
      } else {
        const err = delRes.reason
        setDeliverablesError(err instanceof Error ? err.message : '加载成品画廊失败')
      }

      if (inboxRes.status === 'fulfilled') {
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
      if (!controller.signal.aborted && !silent) {
        setLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    void loadAll()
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

  const handleSelectTopSection = useCallback(
    (next: SpaceTopSection) => {
      if (next === 'gallery') {
        handleFolderChange(SPACE_GALLERY_FOLDER_ID)
      } else if (next === 'inbox') {
        handleFolderChange(SPACE_INBOX_FOLDER_ID)
      } else {
        handleFolderChange(null)
      }
    },
    [handleFolderChange],
  )

  const handleDownload = useCallback(
    (entries: readonly DriveEntry[]) => {
      const files = entries.filter((entry) => entry.kind === 'file')
      if (files.length === 0) {
        notify.info('请选择具体文件后再下载', {
          description: '文件夹可在右上角通过「打开 Finder」访问本地目录。',
        })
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

  const cleanupCooldown = useActionCooldown('space:cleanup-inbox-cache', 60)

  const handleCleanupInboxCache = useCallback(async () => {
    const toastHandle = notify.loading(`正在通知 ${botName} 整理资料箱缓存…`, {
      id: 'space-inbox-cleanup',
    })
    try {
      const ack = await api.dispatchInboxAction('cleanup')
      cleanupCooldown.trigger()
      toastHandle.settle.success(`已派发资料箱整理评估给 ${ack.bot_name ?? botName}`, {
        description: ack.message || '旧入站缓存将生成清理建议并同步至 Slack 私信',
      })
    } catch (err) {
      toastHandle.settle.error('派发整理指令失败', {
        description: err instanceof Error ? err.message : '请确认本地守护进程在线',
      })
      throw err
    }
  }, [botName, cleanupCooldown])

  const handleOpenLocalFinder = useCallback(async () => {
    const subdir =
      activeTopSection === 'gallery'
        ? 'outbox'
        : activeTopSection === 'inbox'
          ? 'media-inbox'
          : undefined
    const label =
      subdir === 'outbox'
        ? '成品画廊 (outbox)'
        : subdir === 'media-inbox'
          ? '资料箱 (media-inbox)'
          : `${botName} 家目录`
    try {
      await api.openKnowledgeFinder(subdir)
      notify.success(`已在 Finder 中打开${label}`)
    } catch (err) {
      notify.error('打开 Finder 失败', {
        description: err instanceof Error ? err.message : '请检查本地文件系统访问权限',
      })
    }
  }, [activeTopSection, botName])

  // Register all Space folders & files into Global Header Spotlight (Cmd+K)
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
        return {
          id: `space:${entry.id}`,
          title: entry.name,
          subtitle: meta?.canonicalPath ?? entry.owner ?? '空间',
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
            meta?.canonicalPath ?? '',
            entry.excerpt ?? '',
          ].filter(Boolean),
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
                description: meta?.canonicalPath,
              })
            }
          },
        }
      }),
    [driveModel.entries, driveModel.metaById, handleFolderChange],
  )

  usePageSearch({
    placeholder: '搜索空间文件与目录…',
    items: pageSearchItems,
    groupLabels: {
      gallery: '成品画廊',
      inbox: '资料箱',
      folders: '空间目录',
    },
  })

  const sectionTabs: readonly AdaptiveTabItem<SpaceTopSection>[] = useMemo(
    () => [
      {
        value: 'all',
        label: '全部空间',
        count: driveModel.stats.totalCount,
        icon: RiHardDrive2Line,
      },
      {
        value: 'gallery',
        label: '成品画廊',
        count: driveModel.stats.galleryCount,
        icon: RiGalleryView2,
      },
      {
        value: 'inbox',
        label: '资料箱',
        count: driveModel.stats.inboxCount,
        icon: RiFolderReceivedLine,
      },
    ],
    [driveModel.stats.totalCount, driveModel.stats.galleryCount, driveModel.stats.inboxCount],
  )

  const headerCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="空间分区切换"
        items={sectionTabs}
        value={activeTopSection}
        onChange={handleSelectTopSection}
      />
    ),
    [sectionTabs, activeTopSection, handleSelectTopSection],
  )

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        <MossTooltip
          side="bottom"
          content={
            activeTopSection === 'gallery'
              ? '在 Finder 中打开 outbox/'
              : activeTopSection === 'inbox'
                ? '在 Finder 中打开 media-inbox/'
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
          title={`让 ${botName} 整理资料箱旧缓存？`}
          description="将统计 media-inbox/ 中占用较大的旧附件，并在 Slack 私信发送清理建议（不会影响已归档的成品）。"
          confirmLabel="派发整理"
          confirmingLabel="派发中…"
          onConfirm={handleCleanupInboxCache}
          trigger={
            <button
              type="button"
              disabled={cleanupCooldown.active}
              aria-label="让分身整理资料箱旧缓存"
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-50 sm:px-2.5"
            >
              <RiDeleteBin6Line className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span className="hidden font-mono tabular-nums xl:inline">
                {cleanupCooldown.active
                  ? `已派发 ${cleanupCooldown.remainingSec}s`
                  : '整理缓存'}
              </span>
            </button>
          }
        />
      </div>
    ),
    [
      activeTopSection,
      botName,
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

  useDashboardRefresh(() => loadAll(), { mode: 'auto', label: '刷新空间文件' })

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
          className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card p-4 shadow-2xs"
        >
          <div className="mb-4 flex items-center justify-between gap-3">
            <div className="larry-shimmer h-8 w-52 rounded-[var(--r-control-sm)]" />
            <div className="flex items-center gap-2">
              <div className="larry-shimmer h-8 w-36 rounded-[var(--r-control-sm)]" />
              <div className="larry-shimmer h-8 w-16 rounded-[var(--r-control-sm)]" />
            </div>
          </div>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-6">
            {Array.from({ length: 12 }).map((_, idx) => (
              <div key={idx} className="larry-shimmer aspect-[4/3] rounded-[var(--r-card)]" />
            ))}
          </div>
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
          searchable
          framed
          quota={driveModel.quota}
          labels={SPACE_DRIVE_LABELS}
          onDownload={handleDownload}
          onShare={handleCopyPaths}
          className="min-h-0 flex-1"
        />
      )}
    </div>
  )
}
