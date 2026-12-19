import {
  RiCodeSSlashLine,
  RiDeleteBin6Line,
  RiFilePdf2Line,
  RiFileTextLine,
  RiFolder3Line,
  RiFolderOpenLine,
  RiFullscreenLine,
  RiMarkdownLine,
  RiRefreshLine,
  RiShieldCheckLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  CloudDriveExplorer,
  CodeBlock,
  ConsoleErrorState,
  FileTypeIcon,
  formatConsoleError,
  formatDriveBytes,
  MarkdownView,
  MossTooltip,
  PopConfirm,
  useDashboardRefresh,
  type DriveEntry,
  type DriveLabels,
} from '../../components/larry-ui'
import {
  type SearchFilterToken,
  type SearchQualifierDef,
  type SearchQuickBadge,
} from '../../larry-ui/console/search-model'
import {
  MediaLightbox,
  type MediaLightboxItem,
} from '../../larry-ui/ai/media-lightbox-and-versions'
import { api, isDemoMode } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { formatShortTimestamp } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import { useMossEvents } from '../../lib/sse'
import type { DeliverableItem, InboxResponse } from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { SpaceFileDrawer } from './SpaceFileDrawer'
import {
  buildSpaceDriveModel,
  buildSpaceSpotlightMedia,
  formatSpaceLanguageLabel,
  inferSpaceCodeLanguage,
  isVisualLightboxEntry,
  mergeSpaceChunkResponse,
  resolveInitialSpaceFolderId,
  resolveSpaceChunkScope,
  resolveSpacePreviewKind,
  resolveSpaceTopSection,
  serializeSpaceFolderParam,
  SPACE_CHUNK_INITIAL_BYTES,
  SPACE_CHUNK_LOAD_MORE_BYTES,
  SPACE_CHUNK_LRU_MAX,
  SPACE_CHUNK_SPOTLIGHT_BYTES,
  supportsSpaceTextChunk,
  upsertSpaceChunkLru,
  type SpaceChunkState,
  type SpaceEntryMeta,
} from './spaceAdapter'

export interface SpacePageProps {
  botName?: string
  headerCenter?: ReactNode
  initialFolder?: string | null
  refreshSeq?: number
  onFolderParamChange?: (folderParam: string | null) => void
}

const SPOTLIGHT_FETCH_DEBOUNCE_MS = 120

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
      ts: 'TypeScript',
      rs: 'Rust',
      log: 'Log',
      zip: 'ZIP',
    },
    suggestions: [
      { value: 'pdf', label: 'PDF' },
      { value: 'png', label: 'PNG' },
      { value: 'jpg', label: 'JPG' },
      { value: 'md', label: 'Markdown' },
      { value: 'html', label: 'HTML' },
      { value: 'ts', label: 'TypeScript' },
      { value: 'rs', label: 'Rust' },
      { value: 'json', label: 'JSON' },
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
  ts: { key: 'ext', value: 'ts', label: '格式: TypeScript' },
  rs: { key: 'ext', value: 'rs', label: '格式: Rust' },
  rust: { key: 'ext', value: 'rs', label: '格式: Rust' },
  json: { key: 'ext', value: 'json', label: '格式: JSON' },
  log: { key: 'ext', value: 'log', label: '格式: Log' },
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

function isAbortError(err: unknown): boolean {
  return Boolean(err && typeof err === 'object' && (err as { name?: unknown }).name === 'AbortError')
}

/**
 * Strictly build MediaLightbox items for visual media (Images & Videos ONLY).
 * All other file types route to SpaceFileDrawer.
 */
function buildVisualLightboxItem(
  entry: DriveEntry,
  meta: SpaceEntryMeta | undefined,
): MediaLightboxItem | null {
  const kind = resolveSpacePreviewKind(entry)
  if (kind !== 'image' && kind !== 'video') return null
  const src = meta?.previewUrl ?? entry.src ?? entry.thumbnailUrl
  if (!src) return null

  const categoryLabel = SPACE_DRIVE_LABELS.categories?.[entry.category ?? 'other'] ?? '媒体'
  const displayPath = entry.path ?? meta?.canonicalPath ?? entry.name
  const downloadUrl = meta?.downloadUrl ?? src
  const metaRows = [
    { label: '类型', value: entry.mimeType ?? categoryLabel, mono: Boolean(entry.mimeType) },
    { label: '大小', value: formatDriveBytes(entry.sizeBytes), mono: true },
    ...(entry.dimensions ? [{ label: '尺寸', value: entry.dimensions, mono: true }] : []),
    { label: '时间', value: entry.updatedAt, mono: true },
    { label: '位置', value: displayPath, mono: true, kind: 'path' as const },
  ]

  return {
    id: entry.id,
    kind,
    src,
    alt: entry.name,
    caption: entry.name,
    dimensions: entry.dimensions,
    downloadUrl,
    meta: metaRows,
  }
}

interface SpaceInspectorTextPreviewProps {
  entry: DriveEntry
  chunkState?: SpaceChunkState
}

/**
 * Compact live Inspector preview for Markdown, Code, and Plain Text entries inside CloudDriveExplorer.
 */
function SpaceInspectorTextPreview({ entry, chunkState }: Readonly<SpaceInspectorTextPreviewProps>) {
  const previewKind = resolveSpacePreviewKind(entry)
  const inferredLang = inferSpaceCodeLanguage(entry.name, entry.mimeType)

  if (!chunkState || (chunkState.loading && !chunkState.content)) {
    return (
      <div
        aria-busy="true"
        aria-label="预览加载中"
        className="flex size-full flex-col justify-center gap-2 bg-card p-3.5"
      >
        <div className="larry-shimmer h-3 w-2/3 rounded-[var(--r-micro)]" />
        <div className="larry-shimmer h-3 w-full rounded-[var(--r-micro)]" />
        <div className="larry-shimmer h-3 w-5/6 rounded-[var(--r-micro)]" />
        <div className="larry-shimmer h-3 w-3/4 rounded-[var(--r-micro)]" />
      </div>
    )
  }

  if (chunkState.isBinary || chunkState.error || !chunkState.content) {
    return (
      <div className="flex size-full flex-col items-center justify-center gap-2 bg-muted/25 p-4">
        <FileTypeIcon
          name={entry.name}
          mimeType={entry.mimeType}
          category={entry.category}
          size={52}
        />
        <span className="max-w-full truncate font-mono text-xs text-muted-foreground">
          {formatSpaceLanguageLabel(entry.name, entry.mimeType, '文件')}
        </span>
      </div>
    )
  }

  if (previewKind === 'markdown') {
    return (
      <div className="scrollbar-slim size-full overflow-y-auto overscroll-contain bg-card p-3 text-left">
        <MarkdownView content={chunkState.content} compact maxBlocks={6} />
      </div>
    )
  }

  return (
    <div className="scrollbar-slim size-full overflow-y-auto overscroll-contain bg-surface-stage text-left">
      <CodeBlock
        code={chunkState.content}
        language={inferredLang}
        filename={entry.name}
        compact
        showLineNumbers={false}
        showHeader={false}
        showCopyButton={false}
        className="rounded-none border-0"
      />
    </div>
  )
}

interface SpaceSpotlightMediaPreviewProps {
  entry: DriveEntry
  meta?: SpaceEntryMeta
  chunkState?: SpaceChunkState
  onEnsureChunk: (entryId: string, options?: { maxBytes?: number }) => void
  onOpen: () => void
}

/**
 * On-demand debounced (120ms) Spotlight preview stage for Markdown, Code, Logs, and Demo HTML/PDF.
 * Works across all Space files regardless of folder depth or file size without eager pre-fetching.
 */
function SpaceSpotlightMediaPreview({
  entry,
  meta,
  chunkState,
  onEnsureChunk,
  onOpen,
}: Readonly<SpaceSpotlightMediaPreviewProps>) {
  const previewKind = resolveSpacePreviewKind(entry)
  const inferredLang = inferSpaceCodeLanguage(entry.name, entry.mimeType)
  const languageLabel = formatSpaceLanguageLabel(entry.name, entry.mimeType, 'Code')
  const demoMode = isDemoMode()
  const needsChunk =
    previewKind === 'markdown' ||
    previewKind === 'code' ||
    previewKind === 'text' ||
    (previewKind === 'html' && demoMode)

  useEffect(() => {
    if (!needsChunk || !supportsSpaceTextChunk(entry, meta)) return
    if (
      chunkState &&
      (chunkState.loading || chunkState.loadedBytes > 0 || chunkState.isBinary || chunkState.error)
    ) {
      return
    }
    const timer = setTimeout(() => {
      onEnsureChunk(entry.id, { maxBytes: SPACE_CHUNK_SPOTLIGHT_BYTES })
    }, SPOTLIGHT_FETCH_DEBOUNCE_MS)
    return () => clearTimeout(timer)
  }, [chunkState, entry, meta, needsChunk, onEnsureChunk])

  const lineCount = useMemo(() => {
    if (!chunkState?.content) return 0
    return chunkState.content.replace(/\r\n/g, '\n').split('\n').length
  }, [chunkState?.content])

  if (previewKind === 'pdf' && demoMode) {
    return (
      <div className="bg-card">
        <div className="flex h-8 items-center justify-between gap-2 border-b border-border/60 bg-muted/35 px-3">
          <span className="inline-flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
            <RiFilePdf2Line className="size-3.5 text-brand-accent" aria-hidden="true" />
            <span className="font-mono">PDF</span>
          </span>
          <button
            type="button"
            onClick={onOpen}
            className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            <RiFullscreenLine className="size-3.5" aria-hidden="true" />
            <span>在抽屉中阅读</span>
          </button>
        </div>
        <div className="flex min-h-[144px] flex-col items-center justify-center gap-2 p-5 text-center">
          <FileTypeIcon
            name={entry.name}
            mimeType={entry.mimeType}
            category={entry.category}
            size={44}
          />
          <p className="m-0 text-xs font-medium text-foreground">{entry.name}</p>
          <p className="m-0 font-mono text-xs text-muted-foreground">
            PDF · {formatDriveBytes(entry.sizeBytes)}
          </p>
        </div>
      </div>
    )
  }

  const statusBadge = chunkState?.hasMore
    ? `已预览 ${formatDriveBytes(chunkState.loadedBytes)} / ${formatDriveBytes(chunkState.totalBytes)}`
    : lineCount > 0
      ? `${lineCount} 行`
      : formatDriveBytes(entry.sizeBytes)

  const headerIcon =
    previewKind === 'markdown' ? (
      <RiMarkdownLine className="size-3.5 text-brand-accent" aria-hidden="true" />
    ) : previewKind === 'html' ? (
      <RiShieldCheckLine className="size-3.5 text-moss-ink" aria-hidden="true" />
    ) : previewKind === 'code' ? (
      <RiCodeSSlashLine className="size-3.5 text-brand-accent" aria-hidden="true" />
    ) : (
      <RiFileTextLine className="size-3.5 text-brand-accent" aria-hidden="true" />
    )

  return (
    <div className="bg-card">
      <div className="flex h-8 items-center justify-between gap-2 border-b border-border/60 bg-muted/40 px-3">
        <div className="flex min-w-0 items-center gap-1.5 text-xs font-medium text-muted-foreground">
          {headerIcon}
          <span className="truncate font-mono">{languageLabel}</span>
          <span aria-hidden="true">·</span>
          <span className="shrink-0 font-mono tabular-nums">{statusBadge}</span>
        </div>
        <button
          type="button"
          data-slot="spotlight-preview-media-trigger"
          aria-label={`在抽屉中阅读 ${entry.name}`}
          onClick={onOpen}
          className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
        >
          <RiFullscreenLine className="size-3.5" aria-hidden="true" />
          <span>在抽屉中阅读</span>
        </button>
      </div>

      {!chunkState || (chunkState.loading && !chunkState.content) ? (
        <div
          aria-busy="true"
          aria-label="加载预览片段"
          className="space-y-2 bg-card p-3.5"
        >
          <div className="larry-shimmer h-3.5 w-1/2 rounded-[var(--r-micro)]" />
          <div className="larry-shimmer h-3 w-full rounded-[var(--r-micro)]" />
          <div className="larry-shimmer h-3 w-11/12 rounded-[var(--r-micro)]" />
          <div className="larry-shimmer h-3 w-4/5 rounded-[var(--r-micro)]" />
          <div className="larry-shimmer h-3 w-3/5 rounded-[var(--r-micro)]" />
        </div>
      ) : chunkState.isBinary ? (
        <div className="flex min-h-[120px] flex-col items-center justify-center gap-1.5 p-4 text-center">
          <p className="m-0 text-xs font-medium text-foreground">二进制文件</p>
          <p className="m-0 text-xs text-muted-foreground">按回车或在右侧打开抽屉下载原件</p>
        </div>
      ) : chunkState.error && !chunkState.content ? (
        <div className="flex min-h-[120px] flex-col items-center justify-center gap-2 p-4 text-center">
          <p className="m-0 text-xs text-muted-foreground">
            预览加载失败：{formatConsoleError(chunkState.error, '请稍后重试')}
          </p>
          <button
            type="button"
            onClick={onOpen}
            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
          >
            <span>在抽屉中打开</span>
          </button>
        </div>
      ) : previewKind === 'html' ? (
        <iframe
          key={`${entry.id}:spotlight-html`}
          title={entry.name}
          sandbox=""
          referrerPolicy="no-referrer"
          srcDoc={chunkState.content}
          className="block h-[212px] w-full border-0 bg-card"
        />
      ) : previewKind === 'markdown' ? (
        <div className="scrollbar-slim max-h-[224px] overflow-y-auto overscroll-contain bg-card px-3.5 py-3">
          <MarkdownView content={chunkState.content} compact maxBlocks={8} />
        </div>
      ) : (
        <div className="scrollbar-slim max-h-[224px] overflow-y-auto overscroll-contain bg-surface-stage">
          <CodeBlock
            code={chunkState.content}
            language={inferredLang}
            filename={entry.name}
            compact
            showLineNumbers={false}
            showHeader={false}
            showCopyButton={false}
            className="rounded-none border-0"
          />
        </div>
      )}
    </div>
  )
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

  // On-demand bounded LRU text-chunk cache (max 24 files, zero eager folder pre-fetching).
  const [chunkCache, setChunkCache] = useState<Record<string, SpaceChunkState>>({})
  const chunkCacheRef = useRef<Record<string, SpaceChunkState>>({})
  const chunkLruOrderRef = useRef<string[]>([])
  const chunkAbortMapRef = useRef<Map<string, AbortController>>(new Map())
  const chunkInFlightRef = useRef<Map<string, Promise<void>>>(new Map())

  // Separate viewer states: visual media (images/videos) -> MediaLightbox; everything else -> SpaceFileDrawer.
  const [visualLightboxState, setVisualLightboxState] = useState<{
    items: MediaLightboxItem[]
    activeIndex: number
  } | null>(null)
  const [drawerState, setDrawerState] = useState<{
    entryIds: string[]
    activeIndex: number
  } | null>(null)

  const [selectedIds, setSelectedIds] = useState<readonly string[]>([])
  const [inspectorOpen, setInspectorOpen] = useState(false)

  const loadAbortRef = useRef<AbortController | null>(null)
  const prevRefreshSeqRef = useRef(refreshSeq)
  const activeDrawerEntryIdRef = useRef<string | null>(null)

  activeDrawerEntryIdRef.current = drawerState
    ? (drawerState.entryIds[drawerState.activeIndex] ?? null)
    : null
  chunkCacheRef.current = chunkCache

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

  // Abort any in-flight text-chunk fetches on unmount.
  useEffect(() => {
    const controllers = chunkAbortMapRef.current
    const inFlight = chunkInFlightRef.current
    return () => {
      for (const ctrl of controllers.values()) {
        ctrl.abort()
      }
      controllers.clear()
      inFlight.clear()
    }
  }, [])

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

  const baseDriveModel = useMemo(
    () =>
      buildSpaceDriveModel({
        deliverables,
        inbox,
        botName,
        formatTimestamp: formatShortTimestamp,
      }),
    [deliverables, inbox, botName],
  )

  const entriesById = useMemo(() => {
    const map = new Map<string, DriveEntry>()
    for (const entry of baseDriveModel.entries) {
      map.set(entry.id, entry)
    }
    return map
  }, [baseDriveModel.entries])

  const commitChunkEntry = useCallback((entryId: string, nextState: SpaceChunkState) => {
    setChunkCache((prev) => {
      const updated = upsertSpaceChunkLru(
        prev,
        chunkLruOrderRef.current,
        entryId,
        nextState,
        SPACE_CHUNK_LRU_MAX,
        activeDrawerEntryIdRef.current,
      )
      chunkLruOrderRef.current = updated.order
      chunkCacheRef.current = updated.cache
      return updated.cache
    })
  }, [])

  const ensureFileChunk = useCallback(
    (entryId: string, options?: { maxBytes?: number; force?: boolean }) => {
      const meta = baseDriveModel.metaById[entryId]
      const scope = resolveSpaceChunkScope(meta)
      if (!meta || !scope || !meta.relPath) return

      const maxBytes = options?.maxBytes ?? SPACE_CHUNK_INITIAL_BYTES
      const existing = chunkCacheRef.current[entryId]
      if (
        !options?.force &&
        existing &&
        (existing.isBinary ||
          existing.loadedBytes >= Math.min(maxBytes, meta.sizeBytes || maxBytes) ||
          (!existing.hasMore && existing.loadedBytes > 0))
      ) {
        // Refresh LRU recency in-place without triggering an unnecessary re-render.
        chunkLruOrderRef.current = [
          ...chunkLruOrderRef.current.filter((k) => k !== entryId),
          entryId,
        ]
        return
      }

      if (!options?.force && chunkInFlightRef.current.has(entryId)) {
        return
      }

      chunkAbortMapRef.current.get(entryId)?.abort()
      const controller = new AbortController()
      chunkAbortMapRef.current.set(entryId, controller)

      commitChunkEntry(entryId, {
        content: existing?.content ?? '',
        loadedBytes: existing?.loadedBytes ?? 0,
        nextOffset: existing?.nextOffset ?? 0,
        totalBytes: existing?.totalBytes || meta.sizeBytes,
        hasMore: existing?.hasMore ?? false,
        isBinary: false,
        loading: true,
        loadingMore: false,
        error: null,
      })

      const task = api
        .getFileTextChunk(scope, meta.relPath, {
          offset: 0,
          maxBytes,
          signal: controller.signal,
        })
        .then((res) => {
          if (controller.signal.aborted) return
          commitChunkEntry(entryId, mergeSpaceChunkResponse(undefined, res, 'replace'))
        })
        .catch((err) => {
          if (controller.signal.aborted || isAbortError(err)) return
          commitChunkEntry(entryId, {
            content: existing?.content ?? '',
            loadedBytes: existing?.loadedBytes ?? 0,
            nextOffset: existing?.nextOffset ?? 0,
            totalBytes: existing?.totalBytes || meta.sizeBytes,
            hasMore: existing?.hasMore ?? false,
            isBinary: false,
            loading: false,
            loadingMore: false,
            error: err instanceof Error ? err.message : '读取文件内容失败',
          })
        })
        .finally(() => {
          if (chunkAbortMapRef.current.get(entryId) === controller) {
            chunkAbortMapRef.current.delete(entryId)
          }
          if (chunkInFlightRef.current.get(entryId) === task) {
            chunkInFlightRef.current.delete(entryId)
          }
        })

      chunkInFlightRef.current.set(entryId, task)
    },
    [baseDriveModel.metaById, commitChunkEntry],
  )

  const loadMoreFileChunk = useCallback(
    (entryId: string) => {
      const meta = baseDriveModel.metaById[entryId]
      const scope = resolveSpaceChunkScope(meta)
      const current = chunkCacheRef.current[entryId]
      if (!meta || !scope || !meta.relPath) return
      if (!current || !current.hasMore || current.loadingMore || current.isBinary) return
      if (chunkInFlightRef.current.has(entryId)) return

      const controller = new AbortController()
      chunkAbortMapRef.current.set(entryId, controller)
      commitChunkEntry(entryId, { ...current, loadingMore: true, error: null })

      const task = api
        .getFileTextChunk(scope, meta.relPath, {
          offset: current.nextOffset,
          maxBytes: SPACE_CHUNK_LOAD_MORE_BYTES,
          signal: controller.signal,
        })
        .then((res) => {
          if (controller.signal.aborted) return
          const latest = chunkCacheRef.current[entryId] ?? current
          commitChunkEntry(entryId, mergeSpaceChunkResponse(latest, res, 'append'))
        })
        .catch((err) => {
          if (controller.signal.aborted || isAbortError(err)) return
          const latest = chunkCacheRef.current[entryId] ?? current
          commitChunkEntry(entryId, {
            ...latest,
            loadingMore: false,
            error: err instanceof Error ? err.message : '继续加载失败',
          })
          notify.error('继续加载文件内容失败', {
            description: formatConsoleError(err, '请稍后再试'),
          })
        })
        .finally(() => {
          if (chunkAbortMapRef.current.get(entryId) === controller) {
            chunkAbortMapRef.current.delete(entryId)
          }
          if (chunkInFlightRef.current.get(entryId) === task) {
            chunkInFlightRef.current.delete(entryId)
          }
        })

      chunkInFlightRef.current.set(entryId, task)
    },
    [baseDriveModel.metaById, commitChunkEntry],
  )

  const retryFileChunk = useCallback(
    (entryId: string) => {
      ensureFileChunk(entryId, { maxBytes: SPACE_CHUNK_INITIAL_BYTES, force: true })
    },
    [ensureFileChunk],
  )

  // Lazily hydrate first chunk for the single selected file when Inspector is open.
  useEffect(() => {
    if (!inspectorOpen || selectedIds.length !== 1) return
    const selectedId = selectedIds[0]
    if (!selectedId) return
    const entry = entriesById.get(selectedId)
    const meta = baseDriveModel.metaById[selectedId]
    if (!entry || !supportsSpaceTextChunk(entry, meta)) return
    const kind = resolveSpacePreviewKind(entry)
    if (kind === 'markdown' || kind === 'code' || kind === 'text') {
      ensureFileChunk(selectedId, { maxBytes: SPACE_CHUNK_SPOTLIGHT_BYTES })
    }
  }, [baseDriveModel.metaById, ensureFileChunk, entriesById, inspectorOpen, selectedIds])

  // Attach inspector-only Markdown/Code live preview renderers while keeping default Grid/List icons.
  const explorerEntries = useMemo<DriveEntry[]>(
    () =>
      baseDriveModel.entries.map((entry) => {
        if (entry.kind !== 'file') return entry
        const kind = resolveSpacePreviewKind(entry)
        if (kind !== 'markdown' && kind !== 'code' && kind !== 'text') {
          return entry
        }
        const chunk = chunkCache[entry.id]
        return {
          ...entry,
          renderThumbnail: (mode) =>
            mode === 'inspector' ? (
              <SpaceInspectorTextPreview entry={entry} chunkState={chunk} />
            ) : null,
        }
      }),
    [baseDriveModel.entries, chunkCache],
  )

  // Reset invalid deep-linked folder once data finishes loading
  useEffect(() => {
    if (loading || folderId === null) return
    const exists = baseDriveModel.entries.some(
      (entry) => entry.kind === 'folder' && entry.id === folderId,
    )
    if (!exists) {
      handleFolderChange(null)
    }
  }, [loading, folderId, baseDriveModel.entries, handleFolderChange])

  const activeTopSection = useMemo(() => resolveSpaceTopSection(folderId), [folderId])

  const handleOpenSpaceEntry = useCallback(
    (entry: DriveEntry) => {
      if (entry.kind === 'folder') {
        handleFolderChange(entry.id)
        return
      }

      if (isVisualLightboxEntry(entry)) {
        const siblingVisuals = baseDriveModel.entries.filter(
          (candidate) =>
            candidate.kind === 'file' &&
            candidate.parentId === entry.parentId &&
            isVisualLightboxEntry(candidate),
        )
        const items: MediaLightboxItem[] = []
        let targetIndex = 0
        for (const candidate of siblingVisuals) {
          const item = buildVisualLightboxItem(candidate, baseDriveModel.metaById[candidate.id])
          if (!item) continue
          if (candidate.id === entry.id) {
            targetIndex = items.length
          }
          items.push(item)
        }
        if (items.length > 0) {
          setDrawerState(null)
          setVisualLightboxState({ items, activeIndex: targetIndex })
          return
        }
      }

      const siblingDocs = baseDriveModel.entries.filter(
        (candidate) =>
          candidate.kind === 'file' &&
          candidate.parentId === entry.parentId &&
          !isVisualLightboxEntry(candidate),
      )
      const entryIds = siblingDocs.map((item) => item.id)
      const activeIndex = Math.max(0, entryIds.indexOf(entry.id))
      setVisualLightboxState(null)
      setDrawerState({
        entryIds: entryIds.length > 0 ? entryIds : [entry.id],
        activeIndex,
      })
    },
    [baseDriveModel.entries, baseDriveModel.metaById, handleFolderChange],
  )

  const handleDownload = useCallback(
    (entries: readonly DriveEntry[]) => {
      const files = entries.filter((entry) => entry.kind === 'file')
      if (files.length === 0) {
        notify.info('请先选中具体文件')
        return
      }

      let downloaded = 0
      for (const file of files) {
        const meta = baseDriveModel.metaById[file.id]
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
    [baseDriveModel.metaById],
  )

  const handleDownloadSingle = useCallback(
    (entry: DriveEntry) => {
      handleDownload([entry])
    },
    [handleDownload],
  )

  const handleCopyPaths = useCallback(
    (entries: readonly DriveEntry[]) => {
      const paths = entries
        .map((entry) => baseDriveModel.metaById[entry.id]?.canonicalPath ?? entry.name)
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
    [baseDriveModel.metaById],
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

  const openFinderForSubdir = useCallback(async (subdir?: 'outbox' | 'media-inbox') => {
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
  }, [])

  const handleOpenLocalFinder = useCallback(async () => {
    const subdir =
      activeTopSection === 'gallery'
        ? 'outbox'
        : activeTopSection === 'inbox'
          ? 'media-inbox'
          : undefined
    await openFinderForSubdir(subdir)
  }, [activeTopSection, openFinderForSubdir])

  const handleOpenDrawerFinder = useCallback(
    (meta: SpaceEntryMeta) => {
      const subdir =
        meta.source === 'gallery' ? 'outbox' : meta.source === 'inbox' ? 'media-inbox' : undefined
      void openFinderForSubdir(subdir)
    },
    [openFinderForSubdir],
  )

  // Register all Space folders & files into Global Header Spotlight (Cmd+K)
  // with Raycast-style file-type commands (`pdf `, `image `, `md `, `ts `, etc.) + split live preview.
  const pageSearchItems = useMemo<PageSearchItem[]>(
    () =>
      baseDriveModel.entries.map((entry) => {
        const meta = baseDriveModel.metaById[entry.id]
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

        const openFromSpotlight = () => {
          if (isFolder) {
            handleFolderChange(entry.id)
            return
          }
          handleFolderChange(entry.parentId)
          handleOpenSpaceEntry(entry)
        }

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
            meta?.deliverable?.summary ?? '',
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
            summary: isFolder
              ? `${categoryLabel} · ${entry.itemCount ?? 0} 项`
              : meta?.deliverable?.summary || undefined,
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
          onSelect: openFromSpotlight,
          onOpenMedia: !isFolder ? openFromSpotlight : undefined,
        }
      }),
    [baseDriveModel.entries, baseDriveModel.metaById, handleFolderChange, handleOpenSpaceEntry],
  )

  const renderSpotlightPreviewMedia = useCallback(
    (item: PageSearchItem, _query: string, onOpen: () => void): ReactNode => {
      if (!item.id.startsWith('space:')) return null
      const entryId = item.id.slice('space:'.length)
      const entry = entriesById.get(entryId)
      if (!entry || entry.kind !== 'file') return null
      const meta = baseDriveModel.metaById[entryId]
      const kind = resolveSpacePreviewKind(entry)
      const demoMode = isDemoMode()

      const useCustomStage =
        kind === 'markdown' ||
        kind === 'code' ||
        kind === 'text' ||
        (demoMode && (kind === 'html' || kind === 'pdf'))

      if (!useCustomStage) return null

      return (
        <SpaceSpotlightMediaPreview
          key={entry.id}
          entry={entry}
          meta={meta}
          chunkState={chunkCache[entry.id]}
          onEnsureChunk={ensureFileChunk}
          onOpen={onOpen}
        />
      )
    },
    [baseDriveModel.metaById, chunkCache, ensureFileChunk, entriesById],
  )

  usePageSearch({
    placeholder: '搜索空间（pdf / image / md / ts + 空格）…',
    layout: 'split',
    items: pageSearchItems,
    qualifiers: SPACE_SPOTLIGHT_QUALIFIERS,
    quickBadges: SPACE_SPOTLIGHT_QUICK_BADGES,
    commandAliases: SPACE_SPOTLIGHT_COMMAND_ALIASES,
    renderPreviewMedia: renderSpotlightPreviewMedia,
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
            className="hidden h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2 text-xs font-medium text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 sm:inline-flex sm:px-2.5"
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
                  className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50 sm:px-2.5"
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

  const drawerEntries = useMemo<DriveEntry[]>(() => {
    if (!drawerState) return []
    return drawerState.entryIds
      .map((id) => entriesById.get(id))
      .filter((item): item is DriveEntry => Boolean(item))
  }, [drawerState, entriesById])

  const activeDrawerEntry =
    drawerState && drawerEntries.length > 0
      ? drawerEntries[Math.max(0, Math.min(drawerEntries.length - 1, drawerState.activeIndex))]
      : undefined

  const hasAnyData = deliverables.length > 0 || inbox !== null
  const primaryError = deliverablesError ?? inboxError
  const partialErrorLabel =
    deliverablesError && inboxError
      ? `成品画廊与资料箱刷新失败：${formatConsoleError(primaryError, '请稍后再试')}`
      : deliverablesError
        ? `成品画廊刷新失败：${formatConsoleError(deliverablesError, '请稍后再试')}`
        : inboxError
          ? `资料箱刷新失败：${formatConsoleError(inboxError, '请稍后再试')}`
          : null

  return (
    <div data-slot="space-page" className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5">
      {!loading && !hasAnyData && primaryError ? (
        <ConsoleErrorState
          variant="container"
          title="空间文件暂时没加载出来"
          error={primaryError}
          onRetry={() => void loadAll()}
          className="flex-1"
        />
      ) : (
        <>
          {partialErrorLabel && hasAnyData && (
            <div
              role="alert"
              className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-amber-border/80 bg-amber-soft/60 px-3.5 py-2 text-xs text-amber-ink"
            >
              <span>{partialErrorLabel}</span>
              <button
                type="button"
                onClick={() => void loadAll()}
                className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-amber-border bg-card px-2.5 text-xs font-semibold text-amber-ink transition-[background-color,transform] duration-150 hover:bg-amber-soft enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiRefreshLine className="size-3.5" aria-hidden="true" />
                <span>重试</span>
              </button>
            </div>
          )}

          {loading && !hasAnyData ? (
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
              entries={explorerEntries}
              folderId={folderId}
              onFolderChange={handleFolderChange}
              storageKey="cc-moss:space:view-mode"
              defaultViewMode="grid"
              defaultGridDensity="compact"
              fileIconVariant="default"
              fileIconTone="muted"
              searchable={false}
              framed
              quota={baseDriveModel.quota}
              labels={SPACE_DRIVE_LABELS}
              onOpenFile={handleOpenSpaceEntry}
              onQuickLook={handleOpenSpaceEntry}
              onSelectionChange={setSelectedIds}
              onInspectorOpenChange={setInspectorOpen}
              onDownload={handleDownload}
              onShare={handleCopyPaths}
              className="min-h-0 flex-1"
            />
          )}
        </>
      )}

      {/* Slide-over reading drawer for Markdown, Code, HTML, PDF, Audio, Text, and Binary files */}
      <SpaceFileDrawer
        open={Boolean(drawerState && drawerEntries.length > 0)}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setDrawerState(null)
        }}
        entries={drawerEntries}
        activeIndex={drawerState?.activeIndex ?? 0}
        onIndexChange={(nextIndex) => {
          setDrawerState((prev) => (prev ? { ...prev, activeIndex: nextIndex } : prev))
        }}
        metaById={baseDriveModel.metaById}
        chunkState={activeDrawerEntry ? chunkCache[activeDrawerEntry.id] : undefined}
        onEnsureChunk={ensureFileChunk}
        onLoadMoreChunk={loadMoreFileChunk}
        onRetryChunk={retryFileChunk}
        onDownload={handleDownloadSingle}
        onOpenFinder={handleOpenDrawerFinder}
      />

      {/* Fullscreen MediaLightbox exclusively for Images & Videos */}
      {visualLightboxState && (
        <MediaLightbox
          open
          onOpenChange={(nextOpen) => {
            if (!nextOpen) setVisualLightboxState(null)
          }}
          items={visualLightboxState.items}
          activeIndex={visualLightboxState.activeIndex}
          onIndexChange={(nextIndex) => {
            setVisualLightboxState((prev) => (prev ? { ...prev, activeIndex: nextIndex } : prev))
          }}
          onDownload={(item) => {
            if (item.downloadUrl) {
              triggerBrowserDownload(item.downloadUrl, item.alt)
              notify.success(`开始下载 ${item.alt}`)
            }
          }}
        />
      )}
    </div>
  )
}
