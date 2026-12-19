// @larry-ui-source: components/console/cloud-drive-explorer.tsx
import {
  RiArrowLeftSLine,
  RiArrowRightSLine,
  RiCheckLine,
  RiCloseLine,
  RiDeleteBinLine,
  RiDownload2Line,
  RiEditLine,
  RiEyeLine,
  RiFolder3Fill,
  RiFolderAddLine,
  RiFolderOpenLine,
  RiGroupLine,
  RiHardDrive2Line,
  RiInformationLine,
  RiLayoutGridLine,
  RiListUnordered,
  RiLockLine,
  RiMore2Fill,
  RiMoreFill,
  RiPlayCircleLine,
  RiShareForwardLine,
  RiShieldKeyholeLine,
  RiSortAsc,
  RiSortDesc,
  RiUpload2Line,
  RiUploadCloud2Line,
} from '@remixicon/react'
import { ContextMenu, Dialog, DropdownMenu, Popover } from 'radix-ui'
import {
  Fragment,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type DragEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type RefObject,
} from 'react'
import {
  MediaLightbox,
  type MediaLightboxItem,
  type MediaLightboxMetaItem,
} from '../ai/media-lightbox-and-versions'
import { isComposingKey } from '../hooks/use-composed-input'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../hooks/use-focus-recovery'
import { useIsMobile, useIsTabletOrBelow } from '../hooks/use-media-query'
import { usePersistentState } from '../hooks/use-persistent-state'
import { attachScrollFade, useScrollFade } from '../hooks/use-scroll-fade'
import { AdaptiveTabSwitch, type AdaptiveTabItem } from './adaptive-tab-switch'
import {
  buildDriveBreadcrumbs,
  canDropEntriesIntoFolder,
  collapseDriveBreadcrumbs,
  computeDriveQuotaSegments,
  formatDriveBytes,
  getRenameSelectionRange,
  queryDriveFolder,
  rectsIntersect,
  resolveDriveEntryPath,
  toggleDriveSelection,
  validateDriveEntryName,
  type DriveAccessScope,
  type DriveBreadcrumbItem,
  type DriveEntry,
  type DriveFileCategory,
  type DriveGridDensity,
  type DriveRect,
  type DriveSortDir,
  type DriveSortField,
  type DriveStorageSegment,
  type DriveStorageTone,
  type DriveViewMode,
} from './cloud-drive-explorer-model'
export { moveDriveEntries } from './cloud-drive-explorer-model'
import { DRAWER_SURFACE_CLASS, DRAWER_WIDTH } from './drawer-standards'
import {
  FileTypeIcon,
  resolveFileTypeSpec,
  type FileTypeIconTone,
  type FileTypeIconVariant,
} from './file-type-icons'
import { MarkdownPreview } from './markdown-preview'
import { SearchInputBar } from './search-input-bar'
import {
  buildPdfPreviewSrc,
  createSearchState,
  sanitizeSearchPreviewUrl,
  type SearchPreviewField,
  type SearchPreviewMedia,
  type SearchQueryState,
  type SearchResultItem,
} from './search-model'
import { SpotlightPreviewPane, SpotlightSearch } from './spotlight-search'

export {
  buildDriveBreadcrumbs,
  canDropEntriesIntoFolder,
  collapseDriveBreadcrumbs,
  computeDriveQuotaSegments,
  formatDriveBytes,
  getRenameSelectionRange,
  queryDriveFolder,
  rectsIntersect,
  resolveDriveEntryPath,
  toggleDriveSelection,
  validateDriveEntryName,
  type DriveAccessScope,
  type DriveBreadcrumbItem,
  type DriveComputedQuotaSegment,
  type DriveEntry,
  type DriveFileCategory,
  type DriveFolderQueryOptions,
  type DriveFolderQueryResult,
  type DriveGridDensity,
  type DriveNameValidation,
  type DriveRect,
  type DriveSelectionMode,
  type DriveSortDir,
  type DriveSortField,
  type DriveStorageSegment,
  type DriveStorageTone,
  type DriveViewMode,
} from './cloud-drive-explorer-model'
export {
  FileTypeIcon,
  extractFileExtension,
  resolveFileTypeSpec,
  type FilePreviewTier,
  type FileTypeIconProps,
  type FileTypeIconTheme,
  type FileTypeIconTone,
  type FileTypeIconVariant,
  type FileTypeResolution,
  type UntitledFileIconType,
} from './file-type-icons'

export type DriveCardMetaVisibility = 'hover' | 'always'

export interface DriveQuotaConfig {
  usedBytes: number
  totalBytes: number
  segments: readonly DriveStorageSegment[]
  label?: string
}

export interface DriveLabels {
  root?: string
  allCategory?: string
  categories?: Partial<Record<DriveFileCategory, string>>
  categoryFilterLabel?: string
  foldersHeading?: string
  filesHeading?: string
  sortBy?: string
  sortFields?: Partial<Record<DriveSortField, string>>
  sortAscending?: string
  sortDescending?: string
  gridView?: string
  listView?: string
  inspector?: string
  inspectorEmpty?: string
  closeInspector?: string
  quickLook?: string
  open?: string
  inspectInfo?: string
  download?: string
  rename?: string
  share?: string
  move?: string
  delete?: string
  newFolder?: string
  newFolderPlaceholder?: string
  createAction?: string
  saveAction?: string
  cancelAction?: string
  confirmDeleteTitle?: string
  confirmDeleteSingle?: (name: string) => string
  confirmDeleteMultiple?: (count: number) => string
  confirmDeleteFolderWarn?: (folderCount: number, childCount: number) => string
  readonlyHint?: string
  moreToolbarActions?: string
  copyAll?: string
  copied?: string
  copyValue?: string
  upload?: string
  back?: string
  forward?: string
  hiddenPathMenu?: string
  selectMode?: string
  doneSelecting?: string
  clearSelection?: string
  selectItem?: string
  selectAll?: string
  switchView?: string
  moreActions?: string
  selectedCount?: (count: number) => string
  itemCount?: (count: number) => string
  folderSummary?: (folderCount: number, fileCount: number) => string
  spacePreviewHint?: string
  dropToUpload?: (folderName: string) => string
  loadMore?: (remaining: number) => string
  emptyFolder?: string
  emptyFiltered?: string
  resetFilters?: string
  searchPlaceholder?: string
  spotlightTitle?: string
  spotlightPlaceholder?: string
  spotlightHandoff?: string
  clearSearch?: string
  scopes?: Partial<Record<DriveAccessScope, string>>
  storageLabel?: string
  storageUsedOf?: (used: string, total: string) => string
  renameErrors?: {
    empty?: string
    illegal?: string
    duplicate?: string
  }
  columns?: {
    name?: string
    type?: string
    size?: string
    updated?: string
    actions?: string
  }
  meta?: {
    size?: string
    type?: string
    owner?: string
    updated?: string
    dimensions?: string
    path?: string
    scope?: string
    items?: string
  }
}

export interface CloudDriveExplorerProps {
  entries: readonly DriveEntry[]
  /** Controlled active folder id (`null` = root). Omit for internal navigation state. */
  folderId?: string | null
  defaultFolderId?: string | null
  onFolderChange?: (folderId: string | null) => void
  /** Controlled view mode (`grid` | `list`). Omit for internal (+ optional persisted) state. */
  viewMode?: DriveViewMode
  defaultViewMode?: DriveViewMode
  onViewModeChange?: (mode: DriveViewMode) => void
  /** Controlled grid card density (`compact` = 1/4 area 6-8 cols default, `comfortable` = 4 cols). */
  gridDensity?: DriveGridDensity
  defaultGridDensity?: DriveGridDensity
  onGridDensityChange?: (density: DriveGridDensity) => void
  /** Visual style for `@untitledui/file-icons` file-type SVGs (`default` | `solid` | `gray`). */
  fileIconVariant?: FileTypeIconVariant
  /** Saturation tone for file-type SVGs (`muted` harmonizes with skins by default; `vivid` keeps original colors). */
  fileIconTone?: FileTypeIconTone
  /** Controls whether top card header metadata (scope, duration, file size) reveals on hover (`'hover'`, default) or stays visible (`'always'`). */
  cardMetaVisibility?: DriveCardMetaVisibility
  /** Optional localStorage key used via `usePersistentState` to remember view mode. */
  storageKey?: string
  /** Optional storage quota displayed as a compact bottom status bar trigger + breakdown popover. */
  quota?: DriveQuotaConfig
  /** Initial and incremental lazy pagination count (defaults to 24). */
  pageSize?: number
  /** Show unified SearchInputBar (with SpotlightSearch escalation) in the toolbar. */
  searchable?: boolean
  /** Show outer card frame (`border` + `rounded` + `shadow`). Pass `false` when embedding flush inside a full-bleed shell or `DemoBox canvas="flush"`. Defaults to `true`. */
  framed?: boolean
  /** Require lightweight built-in confirmation dialog before invoking `onDelete` (defaults to `true`). Set `false` if host provides instant Undo Toast. */
  confirmDelete?: boolean
  /** Initial open state for the Inspector panel (defaults to `false`). */
  defaultInspectorOpen?: boolean
  /** Controlled inline rename entry id. */
  renamingEntryId?: string | null
  onRenamingEntryIdChange?: (id: string | null) => void
  /** Create a new folder in `parentId` with the user-entered `name`. Return the new folder id to select and focus it. */
  onCreateFolder?: (
    parentId: string | null,
    name?: string,
  ) => string | void | Promise<string | void>
  /** Handle uploaded OS files from toolbar button or canvas dropzone. */
  onUploadFiles?: (files: readonly File[], parentId: string | null) => void
  /**
   * Built-in preview routing for non-visual files (`.md`, code, PDF, HTML):
   * - `'drawer'` (default): opens a wide side reading drawer (`DRAWER_WIDTH.wide`) for documents/code/HTML/PDF while keeping images/videos in `MediaLightbox`.
   * - `'lightbox'`: routes all file types into `MediaLightbox`.
   */
  documentPreviewMode?: 'drawer' | 'lightbox'
  /** Custom Quick Look handler (Spacebar, context menu, Inspector button, Spotlight file click). Overrides built-in Lightbox & Document Reader Drawer. */
  onQuickLook?: (entry: DriveEntry) => void
  /** Custom file open handler (double-click / Enter; also used by Quick Look when `onQuickLook` is omitted). */
  onOpenFile?: (entry: DriveEntry) => void
  /** Fired whenever the active selection changes, enabling on-demand lazy chunk fetching for Inspector previews. */
  onSelectionChange?: (ids: readonly string[]) => void
  /** Fired when the active/focused entry changes inside the built-in SpotlightSearch (for lazy excerpt fetching). */
  onSpotlightActiveItemChange?: (entry: DriveEntry | null) => void
  /** Optional syntax-highlighted code renderer (e.g. Shiki `<CodeBlock />`) shared across Inspector, Document Reader Drawer, and Spotlight. */
  renderCodeBlock?: (code: string, language?: string, meta?: { filename?: string }) => ReactNode
  /** Optional custom Markdown renderer overriding the built-in GFM-Lite `MarkdownPreview`. */
  renderMarkdown?: (
    content: string,
    meta?: { entry?: DriveEntry; query?: string; compact?: boolean },
  ) => ReactNode
  onDownload?: (entries: readonly DriveEntry[]) => void
  onRename?: (entry: DriveEntry, nextName?: string) => void
  onShare?: (entries: readonly DriveEntry[]) => void
  onMove?: (entries: readonly DriveEntry[], targetFolderId: string | null) => void
  onDelete?: (entries: readonly DriveEntry[]) => void
  labels?: DriveLabels
  className?: string
}

const DEFAULT_CATEGORIES: Record<DriveFileCategory, string> = {
  image: '图片',
  video: '视频',
  document: '文档',
  code: '代码',
  archive: '压缩包',
  other: '其他',
}

const DEFAULT_SCOPES: Record<DriveAccessScope, string> = {
  private: '私有',
  shared: '共享',
  isolated: '隔离区',
  readonly: '只读',
}

const DEFAULT_SORT_FIELDS: Record<DriveSortField, string> = {
  name: '名称',
  updatedAt: '修改时间',
  size: '大小',
}

const CATEGORY_FILTER_ORDER: ReadonlyArray<DriveFileCategory | 'all'> = [
  'all',
  'image',
  'document',
  'code',
  'video',
  'archive',
  'other',
]

const SORT_FIELD_ORDER: readonly DriveSortField[] = ['name', 'updatedAt', 'size']

const QUOTA_TONE_CLASS: Record<DriveStorageTone, string> = {
  teal: 'bg-status-teal',
  indigo: 'bg-status-indigo',
  orange: 'bg-status-orange',
  rose: 'bg-status-rose',
  neutral: 'bg-muted-foreground/40',
}

const SCOPE_BADGE_CLASS: Record<DriveAccessScope, string> = {
  isolated: 'border-status-indigo-border bg-status-indigo-bg text-status-indigo',
  shared: 'border-status-teal-border bg-status-teal-bg text-status-teal',
  readonly: 'border-status-orange-border bg-status-orange-bg text-status-orange',
  private: 'border-border bg-muted text-muted-foreground',
}

const FOLDER_ICON_TONE: Record<DriveAccessScope, string> = {
  isolated: 'text-status-indigo',
  shared: 'text-status-teal',
  readonly: 'text-status-orange',
  private: 'text-primary/85',
}

const INTERNAL_DRAG_MIME = 'application/x-larry-drive-entries'

const MENU_CONTENT_CLASS =
  'console-popover-surface z-50 min-w-[172px] rounded-[var(--r-popover,12px)] border border-border bg-popover p-1 text-xs text-popover-foreground shadow-lg outline-none'

const MENU_ITEM_CLASS =
  'flex w-full cursor-pointer items-center gap-2 rounded-[max(4px,calc(var(--r-popover,12px)-4px))] px-2.5 py-1.5 text-left text-xs text-popover-foreground outline-none select-none data-[highlighted]:bg-accent data-[highlighted]:text-accent-foreground data-[disabled]:cursor-not-allowed data-[disabled]:opacity-40'

const MENU_DESTRUCTIVE_ITEM_CLASS =
  'flex w-full cursor-pointer items-center gap-2 rounded-[max(4px,calc(var(--r-popover,12px)-4px))] px-2.5 py-1.5 text-left text-xs text-destructive outline-none select-none data-[highlighted]:bg-destructive/10 data-[highlighted]:text-destructive data-[disabled]:cursor-not-allowed data-[disabled]:opacity-40'

const HOVER_REVEAL_ACTION_CLASS =
  'transition-opacity duration-150 sm:opacity-0 sm:delay-0 sm:group-hover:delay-[120ms] sm:group-hover:opacity-100 sm:group-focus-within:delay-0 sm:group-focus-within:opacity-100 sm:has-[button[data-state=open]]:delay-0 sm:has-[button[data-state=open]]:opacity-100 [@media(hover:none)]:opacity-100'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function isDriveViewMode(candidate: unknown): candidate is DriveViewMode {
  return candidate === 'grid' || candidate === 'list'
}

function isReadonlyEntry(entry: DriveEntry): boolean {
  return entry.scope === 'readonly'
}

function renderPopoverArrow() {
  return (
    <Popover.Arrow asChild width={14} height={7}>
      <svg
        viewBox="0 0 14 7"
        aria-hidden="true"
        data-slot="drive-popover-arrow"
        className="block overflow-visible"
      >
        <polygon points="0,-0.5 14,-0.5 14,1 7,7 0,1" className="fill-popover" />
        <polyline
          points="0,0.5 7,6.8 14,0.5"
          fill="none"
          className="stroke-border"
          strokeWidth={1}
          strokeLinejoin="round"
        />
      </svg>
    </Popover.Arrow>
  )
}

function getSubtleScopeIcon(
  scope: DriveAccessScope | undefined,
  scopeLabel: string | undefined,
): ReactNode {
  if (!scope || scope === 'private') return null
  switch (scope) {
    case 'isolated':
      return (
        <span
          role="img"
          className="inline-flex shrink-0 items-center text-status-indigo/80"
          aria-label={scopeLabel}
        >
          <RiShieldKeyholeLine className="size-3" aria-hidden="true" />
        </span>
      )
    case 'shared':
      return (
        <span
          role="img"
          className="inline-flex shrink-0 items-center text-status-teal/85"
          aria-label={scopeLabel}
        >
          <RiGroupLine className="size-3" aria-hidden="true" />
        </span>
      )
    case 'readonly':
      return (
        <span
          role="img"
          className="inline-flex shrink-0 items-center text-status-orange/85"
          aria-label={scopeLabel}
        >
          <RiLockLine className="size-3" aria-hidden="true" />
        </span>
      )
    default:
      return null
  }
}

function renderScopeBadge(
  scope: DriveAccessScope | undefined,
  scopeLabels: Record<DriveAccessScope, string>,
): ReactNode {
  if (!scope) return null
  return (
    <span
      className={joinClass(
        'inline-flex shrink-0 items-center gap-1 rounded-full border px-2 py-0.5 text-[10.5px] leading-none font-medium',
        SCOPE_BADGE_CLASS[scope],
      )}
    >
      {scope === 'isolated' && <RiShieldKeyholeLine className="size-3 shrink-0" aria-hidden="true" />}
      {scope === 'shared' && <RiGroupLine className="size-3 shrink-0" aria-hidden="true" />}
      {scope === 'readonly' && <RiLockLine className="size-3 shrink-0" aria-hidden="true" />}
      <span>{scopeLabels[scope]}</span>
    </span>
  )
}

function isMarkdownDriveEntry(entry: DriveEntry): boolean {
  const mime = entry.mimeType?.toLowerCase() ?? ''
  return mime === 'text/markdown' || MARKDOWN_EXT_RE.test(entry.name)
}

function isVisualMediaDriveEntry(entry: DriveEntry): boolean {
  if (entry.kind !== 'file') return false
  if (entry.html) return false
  const mime = entry.mimeType?.toLowerCase() ?? ''
  if (entry.category === 'image' || entry.category === 'video') return true
  if (mime.startsWith('image/') || mime.startsWith('video/')) return true
  return IMAGE_EXT_RE.test(entry.name) || VIDEO_EXT_RE.test(entry.name)
}

function renderFilePreviewSurface(
  entry: DriveEntry,
  mode: 'grid' | 'inspector' | 'lightbox',
  categoryLabel: string,
  options?: {
    density?: DriveGridDensity
    iconVariant?: FileTypeIconVariant
    iconTone?: FileTypeIconTone
    renderCodeBlock?: (code: string, language?: string, meta?: { filename?: string }) => ReactNode
    renderMarkdown?: (
      content: string,
      meta?: { entry?: DriveEntry; query?: string; compact?: boolean },
    ) => ReactNode
  },
): ReactNode {
  const density = options?.density ?? 'compact'
  const iconVariant = options?.iconVariant ?? 'default'
  const iconTone = options?.iconTone ?? 'muted'
  const spec = resolveFileTypeSpec({
    name: entry.name,
    mimeType: entry.mimeType,
    kind: entry.kind,
    category: entry.category,
    thumbnailUrl: entry.thumbnailUrl,
    src: entry.src,
    hasCustomThumbnail: Boolean(entry.renderThumbnail),
  })

  if (entry.renderThumbnail) {
    return (
      <div
        className={
          mode === 'grid'
            ? 'size-full transition-transform duration-200 ease-out delay-0 group-hover:delay-[90ms] group-hover:scale-[1.03] motion-reduce:transform-none'
            : 'size-full'
        }
      >
        {entry.renderThumbnail(mode)}
      </div>
    )
  }

  const visualUrl = entry.thumbnailUrl ?? entry.src
  if (spec.supportsGridThumbnail && visualUrl) {
    return (
      <div className="relative flex size-full items-center justify-center overflow-hidden bg-muted/25">
        <img
          src={visualUrl}
          alt={entry.name}
          loading="lazy"
          decoding="async"
          className={joinClass(
            spec.containThumbnail
              ? mode === 'grid'
                ? 'size-full object-contain px-2 pt-3 pb-7'
                : 'size-full object-contain p-2'
              : 'size-full object-cover',
            mode === 'grid' &&
              'transition-transform duration-200 ease-out delay-0 group-hover:delay-[90ms] group-hover:scale-[1.03] motion-reduce:transform-none',
          )}
        />
        {spec.tier === 'L1-video' && (
          <span
            aria-hidden="true"
            className="pointer-events-none flex size-8 items-center justify-center rounded-full border border-border/80 bg-card/85 text-foreground shadow-xs backdrop-blur-xs"
          >
            <RiPlayCircleLine className="size-4.5 text-foreground/80" />
          </span>
        )}
      </div>
    )
  }

  if (mode === 'grid') {
    const isCompact = density === 'compact'
    const iconSize = isCompact ? 54 : 72
    return (
      <div
        className={joinClass(
          'relative flex size-full items-center justify-center bg-gradient-to-b from-muted/35 via-card to-muted/40',
          isCompact ? 'pt-5 pb-5' : 'pt-5 pb-6',
        )}
      >
        <span className="relative z-[1] inline-flex drop-shadow-xs transition-transform duration-200 ease-out delay-0 group-hover:delay-[90ms] group-hover:-translate-y-0.5 group-hover:scale-[1.04] motion-reduce:transform-none">
          <FileTypeIcon
            name={entry.name}
            mimeType={entry.mimeType}
            category={entry.category}
            variant={iconVariant}
            tone={iconTone}
            size={iconSize}
          />
        </span>
      </div>
    )
  }

  if (mode === 'inspector' && !entry.excerpt) {
    return (
      <div className="flex size-full flex-col items-center justify-center gap-2 bg-gradient-to-b from-muted/35 via-card to-muted/45 p-4">
        <span className="drop-shadow-xs">
          <FileTypeIcon
            name={entry.name}
            mimeType={entry.mimeType}
            category={entry.category}
            variant={iconVariant}
            tone={iconTone}
            size={60}
          />
        </span>
        <span className="max-w-full truncate font-mono text-[11px] font-medium text-muted-foreground">
          {spec.extension ? `.${spec.extension.toUpperCase()}` : entry.mimeType ?? categoryLabel}
        </span>
      </div>
    )
  }

  if (entry.excerpt) {
    const isMarkdown = isMarkdownDriveEntry(entry)
    const isCode = entry.category === 'code'
    const isCompactSurface = mode === 'inspector'
    return (
      <div className="relative flex max-h-[70vh] size-full flex-col justify-between overflow-y-auto overscroll-contain bg-card p-4 text-left">
        <div className="mb-2.5 flex items-center gap-2 border-b border-border/70 pb-2 text-xs font-medium text-muted-foreground">
          <FileTypeIcon
            name={entry.name}
            mimeType={entry.mimeType}
            category={entry.category}
            variant={iconVariant}
            size={20}
          />
          <span className="truncate font-semibold text-foreground">{entry.name}</span>
          {entry.mimeType && (
            <span className="ml-auto shrink-0 font-mono text-[10.5px] text-muted-foreground">
              {entry.mimeType}
            </span>
          )}
        </div>
        {isMarkdown ? (
          <div className="flex-1">
            {options?.renderMarkdown ? (
              options.renderMarkdown(entry.excerpt, { entry, compact: isCompactSurface })
            ) : (
              <MarkdownPreview
                content={entry.excerpt}
                compact={isCompactSurface}
                renderCodeBlock={
                  options?.renderCodeBlock
                    ? (code, lang) => options.renderCodeBlock!(code, lang, { filename: entry.name })
                    : undefined
                }
              />
            )}
          </div>
        ) : isCode && options?.renderCodeBlock ? (
          <div className="flex-1">
            {options.renderCodeBlock(entry.excerpt, extractFileExtLabel(entry.name), {
              filename: entry.name,
            })}
          </div>
        ) : (
          <pre
            className={joinClass(
              'm-0 flex-1 whitespace-pre-wrap break-words text-foreground/85',
              isCode ? 'font-mono text-xs leading-relaxed' : 'font-sans text-xs leading-relaxed',
            )}
          >
            {entry.excerpt}
          </pre>
        )}
      </div>
    )
  }

  return (
    <div className="flex size-full min-h-[260px] flex-col items-center justify-center gap-3 bg-muted/25 p-8 text-center">
      <FileTypeIcon
        name={entry.name}
        mimeType={entry.mimeType}
        category={entry.category}
        variant={iconVariant}
        size={64}
      />
      <div className="space-y-1">
        <p className="text-sm font-semibold text-foreground">{entry.name}</p>
        <p className="font-mono text-xs text-muted-foreground">
          {entry.mimeType ?? categoryLabel} · {formatDriveBytes(entry.sizeBytes)}
        </p>
      </div>
    </div>
  )
}

function buildLightboxItem(
  entry: DriveEntry,
  pathLabel: string,
  categoryLabels: Record<DriveFileCategory, string>,
  scopeLabels: Record<DriveAccessScope, string>,
  metaLabels: {
    size: string
    type: string
    owner: string
    updated: string
    dimensions: string
    path: string
    scope: string
  },
  iconVariant: FileTypeIconVariant = 'default',
  iconTone: FileTypeIconTone = 'muted',
): MediaLightboxItem {
  const category = entry.category ?? 'other'
  const categoryLabel = categoryLabels[category]

  let kind: MediaLightboxItem['kind'] = 'custom'
  if (entry.html) {
    kind = 'html'
  } else if (category === 'image') {
    kind = 'image'
  } else if (category === 'video') {
    kind = 'video'
  } else if (category === 'document' || category === 'code') {
    kind = 'document'
  }

  const meta: MediaLightboxMetaItem[] = [
    { label: metaLabels.size, value: formatDriveBytes(entry.sizeBytes), mono: true },
    { label: metaLabels.type, value: entry.mimeType ?? categoryLabel, mono: Boolean(entry.mimeType) },
    { label: metaLabels.updated, value: entry.updatedAt, mono: true },
  ]
  if (entry.owner) {
    meta.push({ label: metaLabels.owner, value: entry.owner })
  }
  if (entry.scope) {
    meta.push({ label: metaLabels.scope, value: scopeLabels[entry.scope] })
  }
  if (entry.dimensions) {
    meta.push({ label: metaLabels.dimensions, value: entry.dimensions, mono: true })
  }
  meta.push({ label: metaLabels.path, value: pathLabel, mono: true, kind: 'path' })

  const renderVisual: MediaLightboxItem['renderVisual'] = entry.renderThumbnail
    ? (mode) =>
        mode === 'stage' ? (
          <div className="aspect-[16/10] max-h-[72dvh] w-[min(84vw,820px)] overflow-hidden rounded-2xl border border-border bg-card shadow-xl">
            {entry.renderThumbnail!('lightbox')}
          </div>
        ) : (
          <div className="flex size-full items-center justify-center overflow-hidden bg-muted/40">
            {entry.renderThumbnail!('list')}
          </div>
        )
    : kind === 'document' || kind === 'custom' || kind === 'html'
      ? (mode) =>
          mode === 'stage' ? (
            <div className="w-[min(84vw,720px)] overflow-hidden rounded-2xl border border-border bg-card shadow-xl">
              {renderFilePreviewSurface(entry, 'lightbox', categoryLabel, { iconVariant, iconTone })}
            </div>
          ) : (
            <div className="flex size-full items-center justify-center bg-muted/40">
              <FileTypeIcon
                name={entry.name}
                mimeType={entry.mimeType}
                category={entry.category}
                variant={iconVariant}
                tone={iconTone}
                size={24}
              />
            </div>
          )
      : undefined

  return {
    id: entry.id,
    kind,
    src: entry.src,
    html: entry.html,
    renderVisual,
    alt: entry.name,
    dimensions: entry.dimensions,
    downloadUrl: entry.src,
    meta,
  }
}

const IMAGE_EXT_RE = /\.(?:png|jpe?g|webp|gif|avif|svg|bmp|ico)$/i
const VIDEO_EXT_RE = /\.(?:mp4|webm|mov|m4v|ogv)$/i
const AUDIO_EXT_RE = /\.(?:mp3|wav|ogg|m4a|flac|aac)$/i
const HTML_EXT_RE = /\.(?:html?)$/i
const MARKDOWN_EXT_RE = /\.(?:mdx?|markdown)$/i
const PDF_EXT_RE = /\.pdf$/i

function extractFileExtLabel(name: string): string | undefined {
  const dot = name.lastIndexOf('.')
  if (dot <= 0 || dot >= name.length - 1) return undefined
  return name.slice(dot + 1).toUpperCase()
}

function buildDriveSpotlightMedia(entry: DriveEntry): SearchPreviewMedia | undefined {
  if (entry.kind !== 'file') return undefined
  const mime = entry.mimeType?.toLowerCase() ?? ''
  const name = entry.name

  if (entry.html) {
    return {
      kind: 'html',
      content: entry.html,
      alt: name,
      mimeType: entry.mimeType ?? 'text/html',
    }
  }

  if (entry.category === 'image' || mime.startsWith('image/') || IMAGE_EXT_RE.test(name)) {
    const src = entry.src ?? entry.thumbnailUrl
    if (src) {
      return { kind: 'image', src, alt: name, mimeType: entry.mimeType }
    }
  }

  if (mime.startsWith('audio/') || AUDIO_EXT_RE.test(name)) {
    if (entry.src) {
      return { kind: 'audio', src: entry.src, alt: name, mimeType: entry.mimeType }
    }
  }

  if (entry.category === 'video' || mime.startsWith('video/') || VIDEO_EXT_RE.test(name)) {
    if (entry.src) {
      return {
        kind: 'video',
        src: entry.src,
        poster: entry.thumbnailUrl,
        alt: name,
        mimeType: entry.mimeType,
      }
    }
    if (entry.thumbnailUrl) {
      return { kind: 'image', src: entry.thumbnailUrl, alt: name, mimeType: entry.mimeType }
    }
  }

  if (mime === 'application/pdf' || PDF_EXT_RE.test(name)) {
    if (entry.src) {
      return { kind: 'pdf', src: entry.src, alt: name, mimeType: entry.mimeType ?? 'application/pdf' }
    }
    if (entry.thumbnailUrl) {
      return { kind: 'image', src: entry.thumbnailUrl, alt: name, mimeType: entry.mimeType }
    }
  }

  if (mime === 'text/html' || HTML_EXT_RE.test(name)) {
    if (entry.src) {
      return { kind: 'html', src: entry.src, alt: name, mimeType: entry.mimeType ?? 'text/html' }
    }
  }

  if ((mime === 'text/markdown' || MARKDOWN_EXT_RE.test(name)) && entry.excerpt) {
    return {
      kind: 'markdown',
      content: entry.excerpt,
      language: 'Markdown',
      alt: name,
      mimeType: entry.mimeType,
    }
  }

  if (entry.category === 'code' && entry.excerpt) {
    return {
      kind: 'code',
      content: entry.excerpt,
      language: extractFileExtLabel(name) ?? 'Code',
      alt: name,
      mimeType: entry.mimeType,
    }
  }

  if (entry.thumbnailUrl) {
    return { kind: 'image', src: entry.thumbnailUrl, alt: name, mimeType: entry.mimeType }
  }

  return undefined
}

interface EntryActionLabels {
  open: string
  quickLook: string
  inspectInfo: string
  download: string
  rename: string
  share: string
  delete: string
}

interface EntryContextMenuProps {
  entry: DriveEntry
  labels: EntryActionLabels
  onOpen: (entry: DriveEntry) => void
  onQuickLook: (entry: DriveEntry) => void
  onInspect: (entry: DriveEntry) => void
  onDownload?: (entries: readonly DriveEntry[]) => void
  onStartRename?: (entry: DriveEntry) => void
  onShare?: (entries: readonly DriveEntry[]) => void
  onDelete?: (entries: readonly DriveEntry[]) => void
  onContextOpen?: (entry: DriveEntry) => void
  children: ReactNode
}

function EntryContextMenu({
  entry,
  labels,
  onOpen,
  onQuickLook,
  onInspect,
  onDownload,
  onStartRename,
  onShare,
  onDelete,
  onContextOpen,
  children,
}: Readonly<EntryContextMenuProps>) {
  const skipCloseFocusRef = useRef(false)
  return (
    <ContextMenu.Root
      onOpenChange={(open) => {
        if (open) {
          skipCloseFocusRef.current = false
          onContextOpen?.(entry)
        }
      }}
    >
      <ContextMenu.Trigger asChild>{children}</ContextMenu.Trigger>
      <ContextMenu.Portal>
        <ContextMenu.Content
          data-instant-open="true"
          onCloseAutoFocus={(event) => {
            if (skipCloseFocusRef.current) {
              skipCloseFocusRef.current = false
              event.preventDefault()
            }
          }}
          className={MENU_CONTENT_CLASS}
        >
          {entry.kind === 'folder' ? (
            <ContextMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onOpen(entry)}>
              <RiFolderOpenLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>{labels.open}</span>
            </ContextMenu.Item>
          ) : (
            <>
              <ContextMenu.Item
                className={MENU_ITEM_CLASS}
                onSelect={() => {
                  skipCloseFocusRef.current = true
                  requestAnimationFrame(() => onQuickLook(entry))
                }}
              >
                <RiEyeLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>{labels.quickLook}</span>
              </ContextMenu.Item>
              <ContextMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onOpen(entry)}>
                <RiFolderOpenLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>{labels.open}</span>
              </ContextMenu.Item>
            </>
          )}
          <ContextMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onInspect(entry)}>
            <RiInformationLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
            <span>{labels.inspectInfo}</span>
          </ContextMenu.Item>
          {onStartRename && (
            <ContextMenu.Item
              disabled={isReadonlyEntry(entry)}
              className={MENU_ITEM_CLASS}
              onSelect={() => {
                if (!isReadonlyEntry(entry)) {
                  skipCloseFocusRef.current = true
                  requestAnimationFrame(() => onStartRename(entry))
                }
              }}
            >
              <RiEditLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span className="flex-1">{labels.rename}</span>
              {isReadonlyEntry(entry) && (
                <RiLockLine className="size-3 shrink-0 text-muted-foreground/70" aria-hidden="true" />
              )}
            </ContextMenu.Item>
          )}
          {onDownload && (
            <ContextMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onDownload([entry])}>
              <RiDownload2Line className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>{labels.download}</span>
            </ContextMenu.Item>
          )}
          {onShare && (
            <ContextMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onShare([entry])}>
              <RiShareForwardLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>{labels.share}</span>
            </ContextMenu.Item>
          )}
          {onDelete && (
            <>
              <ContextMenu.Separator className="my-1 h-px bg-border" />
              <ContextMenu.Item
                disabled={isReadonlyEntry(entry)}
                className={MENU_DESTRUCTIVE_ITEM_CLASS}
                onSelect={() => {
                  if (!isReadonlyEntry(entry)) {
                    skipCloseFocusRef.current = true
                    requestAnimationFrame(() => onDelete([entry]))
                  }
                }}
              >
                <RiDeleteBinLine className="size-3.5 shrink-0" aria-hidden="true" />
                <span className="flex-1">{labels.delete}</span>
                {isReadonlyEntry(entry) && (
                  <RiLockLine className="size-3 shrink-0 opacity-70" aria-hidden="true" />
                )}
              </ContextMenu.Item>
            </>
          )}
        </ContextMenu.Content>
      </ContextMenu.Portal>
    </ContextMenu.Root>
  )
}

interface EntryOverflowDropdownProps {
  entry: DriveEntry
  triggerLabel: string
  triggerClassName?: string
  triggerTabIndex?: number
  labels: EntryActionLabels
  onOpen: (entry: DriveEntry) => void
  onQuickLook: (entry: DriveEntry) => void
  onInspect: (entry: DriveEntry) => void
  onDownload?: (entries: readonly DriveEntry[]) => void
  onStartRename?: (entry: DriveEntry) => void
  onShare?: (entries: readonly DriveEntry[]) => void
  onDelete?: (entries: readonly DriveEntry[]) => void
}

function EntryOverflowDropdown({
  entry,
  triggerLabel,
  triggerClassName,
  triggerTabIndex,
  labels,
  onOpen,
  onQuickLook,
  onInspect,
  onDownload,
  onStartRename,
  onShare,
  onDelete,
}: Readonly<EntryOverflowDropdownProps>) {
  const readonly = isReadonlyEntry(entry)
  const skipCloseFocusRef = useRef(false)
  return (
    <DropdownMenu.Root
      onOpenChange={(open) => {
        if (open) skipCloseFocusRef.current = false
      }}
    >
      <DropdownMenu.Trigger asChild>
        <button
          type="button"
          tabIndex={triggerTabIndex}
          aria-label={triggerLabel}
          onClick={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          onPointerDown={(e) => e.stopPropagation()}
          className={joinClass(
            'touch-target-44 inline-flex shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors disabled:cursor-not-allowed disabled:opacity-40',
            triggerClassName ??
              'size-6 hover:bg-accent hover:text-foreground data-[state=open]:bg-accent data-[state=open]:text-foreground',
          )}
        >
          <RiMore2Fill className="size-3.5" aria-hidden="true" />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          data-instant-open="true"
          align="end"
          sideOffset={4}
          onCloseAutoFocus={(event) => {
            if (skipCloseFocusRef.current) {
              skipCloseFocusRef.current = false
              event.preventDefault()
            }
          }}
          className={MENU_CONTENT_CLASS}
        >
          {entry.kind === 'folder' ? (
            <DropdownMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onOpen(entry)}>
              <RiFolderOpenLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>{labels.open}</span>
            </DropdownMenu.Item>
          ) : (
            <DropdownMenu.Item
              className={MENU_ITEM_CLASS}
              onSelect={() => {
                skipCloseFocusRef.current = true
                requestAnimationFrame(() => onQuickLook(entry))
              }}
            >
              <RiEyeLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>{labels.quickLook}</span>
            </DropdownMenu.Item>
          )}
          <DropdownMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onInspect(entry)}>
            <RiInformationLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
            <span>{labels.inspectInfo}</span>
          </DropdownMenu.Item>
          {onStartRename && (
            <DropdownMenu.Item
              disabled={readonly}
              className={MENU_ITEM_CLASS}
              onSelect={() => {
                if (!readonly) {
                  skipCloseFocusRef.current = true
                  requestAnimationFrame(() => onStartRename(entry))
                }
              }}
            >
              <RiEditLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span className="flex-1">{labels.rename}</span>
              {readonly && (
                <RiLockLine className="size-3 shrink-0 text-muted-foreground/70" aria-hidden="true" />
              )}
            </DropdownMenu.Item>
          )}
          {onDownload && (
            <DropdownMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onDownload([entry])}>
              <RiDownload2Line className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>{labels.download}</span>
            </DropdownMenu.Item>
          )}
          {onShare && (
            <DropdownMenu.Item className={MENU_ITEM_CLASS} onSelect={() => onShare([entry])}>
              <RiShareForwardLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>{labels.share}</span>
            </DropdownMenu.Item>
          )}
          {onDelete && (
            <>
              <DropdownMenu.Separator className="my-1 h-px bg-border" />
              <DropdownMenu.Item
                disabled={readonly}
                className={MENU_DESTRUCTIVE_ITEM_CLASS}
                onSelect={() => {
                  if (!readonly) {
                    skipCloseFocusRef.current = true
                    requestAnimationFrame(() => onDelete([entry]))
                  }
                }}
              >
                <RiDeleteBinLine className="size-3.5 shrink-0" aria-hidden="true" />
                <span className="flex-1">{labels.delete}</span>
                {readonly && (
                  <RiLockLine className="size-3 shrink-0 opacity-70" aria-hidden="true" />
                )}
              </DropdownMenu.Item>
            </>
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  )
}

interface RenameEntryPopoverProps {
  entry: DriveEntry | null
  anchorEl: HTMLElement | null
  siblingNames: readonly string[]
  title: string
  kindLabel: string
  saveLabel: string
  cancelLabel: string
  errorMessages: {
    empty: string
    illegal: string
    duplicate: string
  }
  onCommit: (entry: DriveEntry, nextName: string) => void
  onCancel: (entryId: string) => void
}

function RenameEntryPopover({
  entry,
  anchorEl,
  siblingNames,
  title,
  kindLabel,
  saveLabel,
  cancelLabel,
  errorMessages,
  onCommit,
  onCancel,
}: Readonly<RenameEntryPopoverProps>) {
  const [draft, setDraft] = useState('')
  const [errorText, setErrorText] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement | null>(null)
  const anchorRef = useRef<HTMLElement | null>(null)
  anchorRef.current = anchorEl

  useEffect(() => {
    if (!entry) return
    setDraft(entry.name)
    setErrorText(null)
  }, [entry?.id, entry?.name])

  const resolveError = useCallback(
    (reason?: 'empty' | 'illegal' | 'duplicate') => {
      if (reason === 'illegal') return errorMessages.illegal
      if (reason === 'duplicate') return errorMessages.duplicate
      return errorMessages.empty
    },
    [errorMessages],
  )

  const handleSubmit = useCallback(() => {
    if (!entry) return
    const validation = validateDriveEntryName(draft, siblingNames, entry.name)
    if (!validation.valid) {
      setErrorText(resolveError(validation.reason))
      inputRef.current?.focus({ preventScroll: true })
      return
    }
    if (validation.trimmed !== entry.name) {
      onCommit(entry, validation.trimmed)
    } else {
      onCancel(entry.id)
    }
  }, [draft, entry, onCancel, onCommit, resolveError, siblingNames])

  if (!entry || !anchorEl) return null

  return (
    <Popover.Root
      open
      onOpenChange={(nextOpen) => {
        if (!nextOpen) onCancel(entry.id)
      }}
    >
      <Popover.Anchor virtualRef={anchorRef as RefObject<HTMLElement>} />
      <Popover.Portal>
        <Popover.Content
          data-slot="drive-rename-popover"
          side="bottom"
          align="center"
          sideOffset={8}
          collisionPadding={12}
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            const node = inputRef.current
            if (!node) return
            node.focus({ preventScroll: true })
            const { start, end } = getRenameSelectionRange(entry.name, entry.kind)
            node.setSelectionRange(start, end)
          }}
          onEscapeKeyDown={(event) => {
            if (isComposingKey(event)) event.preventDefault()
          }}
          className="console-popover-surface relative z-50 w-[276px] max-w-[calc(100vw-2rem)] rounded-[var(--r-popover,12px)] border border-border bg-popover p-3.5 text-popover-foreground shadow-lg outline-none"
        >
          {renderPopoverArrow()}
          <form
            onSubmit={(event) => {
              event.preventDefault()
              handleSubmit()
            }}
            className="space-y-2.5"
          >
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                <RiEditLine className="size-3.5 text-primary" aria-hidden="true" />
                <span>{title}</span>
              </span>
              <span className="max-w-[120px] truncate text-[11px] text-muted-foreground">
                {kindLabel}
              </span>
            </div>
            <div className="space-y-1">
              <input
                ref={inputRef}
                type="text"
                spellCheck={false}
                data-slot="drive-rename-input"
                aria-label={`${title}: ${entry.name}`}
                aria-invalid={errorText ? true : undefined}
                value={draft}
                onChange={(event) => {
                  const nextVal = event.target.value
                  setDraft(nextVal)
                  if (errorText) {
                    const check = validateDriveEntryName(nextVal, siblingNames, entry.name)
                    setErrorText(check.valid ? null : resolveError(check.reason))
                  }
                }}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' && isComposingKey(event)) {
                    event.preventDefault()
                  }
                }}
                className={joinClass(
                  'h-8 w-full rounded-[var(--r-control,8px)] border bg-card px-2.5 text-xs text-foreground outline-none transition-colors placeholder:text-muted-foreground/75 focus-visible:ring-2 focus-visible:ring-focus-halo',
                  errorText
                    ? 'border-destructive focus-visible:border-destructive'
                    : 'border-border-control focus-visible:border-primary',
                )}
              />
              {errorText && (
                <p role="alert" className="text-[11px] text-destructive">
                  {errorText}
                </p>
              )}
            </div>
            <div className="flex items-center justify-end gap-1.5 pt-0.5">
              <button
                type="button"
                onClick={() => onCancel(entry.id)}
                className="inline-flex h-7 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] border border-border-control bg-card px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
              >
                {cancelLabel}
              </button>
              <button
                type="submit"
                data-slot="drive-rename-submit"
                disabled={draft.trim().length === 0}
                className="inline-flex h-7 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-40"
              >
                {saveLabel}
              </button>
            </div>
          </form>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}

interface MarqueeBox {
  left: number
  top: number
  width: number
  height: number
}

interface MarqueeDragSession {
  pointerId: number
  startClientX: number
  startClientY: number
  startCanvasX: number
  startCanvasY: number
  additive: boolean
  initialSelection: readonly string[]
  active: boolean
}

/**
 * Cloud Drive Explorer (v2) modeled after Google Drive, iCloud Drive, Cloudreve v4, and macOS Finder:
 * - Single-row 48px toolbar with Back/Forward history, collapsible drop-target breadcrumbs, unified
 *   SearchInputBar + SpotlightSearch escalation, Sort, persistent Grid/List view toggle, and Inspector toggle.
 * - AdaptiveTabSwitch (`pill-tabs`, `sm`) secondary category filter strip.
 * - Zero checkboxes on desktop cards/rows: native selection surface, Shift range, Cmd/Ctrl toggle,
 *   blank-canvas marquee lasso selection, internal drag-and-drop move, external OS file upload dropzone,
 *   F2 / menu inline rename protecting file extensions, dual Radix ContextMenu, and Space Quick Look.
 * - Non-blocking docked right Inspector on desktop (`>= 1024px`, default CLOSED) with Dialog drawer
 *   fallback on narrow screens, plus a 32px bottom status bar hosting a compact quota breakdown popover.
 */
export function CloudDriveExplorer({
  entries,
  folderId,
  defaultFolderId = null,
  onFolderChange,
  viewMode,
  defaultViewMode = 'grid',
  onViewModeChange,
  gridDensity,
  defaultGridDensity = 'compact',
  onGridDensityChange: _onGridDensityChange,
  fileIconVariant = 'default',
  fileIconTone = 'muted',
  cardMetaVisibility = 'hover',
  storageKey,
  quota,
  pageSize = 24,
  searchable = false,
  framed = true,
  confirmDelete = true,
  defaultInspectorOpen = false,
  renamingEntryId,
  onRenamingEntryIdChange,
  onCreateFolder,
  onUploadFiles,
  documentPreviewMode = 'drawer',
  onQuickLook,
  onOpenFile,
  onSelectionChange,
  onSpotlightActiveItemChange,
  renderCodeBlock,
  renderMarkdown,
  onDownload,
  onRename,
  onShare,
  onMove,
  onDelete,
  labels,
  className,
}: Readonly<CloudDriveExplorerProps>) {
  const isMobile = useIsMobile()
  const isTabletOrBelow = useIsTabletOrBelow()

  const [internalFolderId, setInternalFolderId] = useState<string | null>(defaultFolderId)
  const currentFolderId = folderId !== undefined ? folderId : internalFolderId

  const [historyState, setHistoryState] = useState<{
    stack: Array<string | null>
    index: number
  }>(() => ({
    stack: [defaultFolderId],
    index: 0,
  }))

  useEffect(() => {
    setHistoryState((prev) => {
      if (prev.stack[prev.index] === currentFolderId) return prev
      const trimmed = prev.stack.slice(0, prev.index + 1)
      return { stack: [...trimmed, currentFolderId], index: trimmed.length }
    })
  }, [currentFolderId])

  const persistentKey = storageKey ? `${storageKey}:view-mode` : 'larry-ui:cloud-drive:ephemeral'
  const [persistedViewMode, setPersistedViewMode] = usePersistentState<DriveViewMode>(
    persistentKey,
    defaultViewMode,
    { validate: isDriveViewMode },
  )
  const [ephemeralViewMode, setEphemeralViewMode] = useState<DriveViewMode>(defaultViewMode)
  const resolvedViewMode: DriveViewMode =
    viewMode !== undefined ? viewMode : storageKey ? persistedViewMode : ephemeralViewMode
  const resolvedGridDensity: DriveGridDensity = gridDensity ?? defaultGridDensity

  const [category, setCategory] = useState<DriveFileCategory | 'all'>('all')
  const [searchState, setSearchState] = useState<SearchQueryState>(() => createSearchState())
  const [spotlightOpen, setSpotlightOpen] = useState(false)
  const [sortBy, setSortBy] = useState<DriveSortField>('name')
  const [sortDir, setSortDir] = useState<DriveSortDir>('asc')
  const [selectedIds, setSelectedIds] = useState<string[]>([])
  const [anchorId, setAnchorId] = useState<string | null>(null)
  const [mobileSelectMode, setMobileSelectMode] = useState(false)
  const [inspectorOpen, setInspectorOpen] = useState(defaultInspectorOpen)
  const [internalRenamingId, setInternalRenamingId] = useState<string | null>(null)
  const [visibleCount, setVisibleCount] = useState(pageSize)
  const [lightboxOpen, setLightboxOpen] = useState(false)
  const [lightboxIndex, setLightboxIndex] = useState(0)
  const [docDrawerEntryId, setDocDrawerEntryId] = useState<string | null>(null)
  const [marqueeBox, setMarqueeBox] = useState<MarqueeBox | null>(null)
  const [activeDropTargetId, setActiveDropTargetId] = useState<string | null>(null)
  const [isExternalDragOver, setIsExternalDragOver] = useState(false)
  const [newFolderOpen, setNewFolderOpen] = useState(false)
  const [newFolderDraft, setNewFolderDraft] = useState('')
  const [newFolderError, setNewFolderError] = useState<string | null>(null)
  const [newFolderSubmitting, setNewFolderSubmitting] = useState(false)
  const [listBottomFade, setListBottomFade] = useState(false)
  const [pendingDeleteEntries, setPendingDeleteEntries] = useState<readonly DriveEntry[] | null>(
    null,
  )
  const [liveAnnouncement, setLiveAnnouncement] = useState('')
  const inspectorDesktopScrollRef = useScrollFade<HTMLDivElement>(undefined, {
    axis: 'y',
    fadePx: 20,
  })
  const inspectorMobileScrollRef = useScrollFade<HTMLDivElement>(undefined, {
    axis: 'y',
    fadePx: 20,
  })

  const activeRenamingId = renamingEntryId !== undefined ? renamingEntryId : internalRenamingId

  const setRenamingId = useCallback(
    (next: string | null) => {
      if (renamingEntryId === undefined) setInternalRenamingId(next)
      onRenamingEntryIdChange?.(next)
    },
    [onRenamingEntryIdChange, renamingEntryId],
  )

  const rootRef = useRef<HTMLDivElement | null>(null)
  const canvasRef = useRef<HTMLDivElement | null>(null)
  const canvasContentRef = useRef<HTMLDivElement | null>(null)
  const fileInputRef = useRef<HTMLInputElement | null>(null)
  const inspectorToggleRef = useRef<HTMLButtonElement | null>(null)
  const sentinelRef = useRef<HTMLDivElement | null>(null)
  const itemNodeMapRef = useRef<Map<string, HTMLElement>>(new Map())
  const openingLightboxFromInspectorRef = useRef(false)
  const internalDragIdsRef = useRef<string[]>([])
  const dropDepthMapRef = useRef<Map<string, number>>(new Map())
  const externalDragDepthRef = useRef(0)
  const marqueeSessionRef = useRef<MarqueeDragSession | null>(null)
  const marqueeRafRef = useRef<number | null>(null)
  const pendingFocusIdRef = useRef<string | null>(null)
  const newFolderInputRef = useRef<HTMLInputElement | null>(null)

  const searchQuery = searchState.text

  const categoryLabels = useMemo<Record<DriveFileCategory, string>>(
    () => ({ ...DEFAULT_CATEGORIES, ...labels?.categories }),
    [labels?.categories],
  )
  const scopeLabels = useMemo<Record<DriveAccessScope, string>>(
    () => ({ ...DEFAULT_SCOPES, ...labels?.scopes }),
    [labels?.scopes],
  )
  const sortFieldLabels = useMemo<Record<DriveSortField, string>>(
    () => ({ ...DEFAULT_SORT_FIELDS, ...labels?.sortFields }),
    [labels?.sortFields],
  )

  const ui = useMemo(
    () => ({
      root: labels?.root ?? '我的云盘',
      allCategory: labels?.allCategory ?? '全部',
      categoryFilterLabel: labels?.categoryFilterLabel ?? '文件类型筛选',
      foldersHeading: labels?.foldersHeading ?? '文件夹',
      filesHeading: labels?.filesHeading ?? '文件',
      sortBy: labels?.sortBy ?? '排序',
      sortAscending: labels?.sortAscending ?? '升序',
      sortDescending: labels?.sortDescending ?? '降序',
      gridView: labels?.gridView ?? '网格视图',
      listView: labels?.listView ?? '列表视图',
      inspector: labels?.inspector ?? '详细信息',
      inspectorEmpty: labels?.inspectorEmpty ?? '选择一个文件或文件夹查看详细属性。',
      closeInspector: labels?.closeInspector ?? '关闭详细信息面板',
      quickLook: labels?.quickLook ?? '快速预览',
      open: labels?.open ?? '打开',
      inspectInfo: labels?.inspectInfo ?? '详细信息',
      download: labels?.download ?? '下载',
      rename: labels?.rename ?? '重命名',
      share: labels?.share ?? '分享',
      move: labels?.move ?? '移动',
      delete: labels?.delete ?? '删除',
      newFolder: labels?.newFolder ?? '新建文件夹',
      newFolderPlaceholder: labels?.newFolderPlaceholder ?? '输入文件夹名称…',
      createAction: labels?.createAction ?? '创建',
      saveAction: labels?.saveAction ?? '保存',
      cancelAction: labels?.cancelAction ?? '取消',
      confirmDeleteTitle: labels?.confirmDeleteTitle ?? '确认删除',
      confirmDeleteSingle:
        labels?.confirmDeleteSingle ?? ((name: string) => `确定要删除「${name}」吗？`),
      confirmDeleteMultiple:
        labels?.confirmDeleteMultiple ?? ((count: number) => `确定要删除已选的 ${count} 个项目吗？`),
      confirmDeleteFolderWarn:
        labels?.confirmDeleteFolderWarn ??
        ((folderCount: number, childCount: number) =>
          folderCount === 1
            ? `该文件夹内包含 ${childCount} 个项目，将一并移除。`
            : `其中 ${folderCount} 个文件夹共包含 ${childCount} 个子项目，将一并移除。`),
      readonlyHint: labels?.readonlyHint ?? '只读项目不可修改或删除',
      moreToolbarActions: labels?.moreToolbarActions ?? '更多工具操作',
      copyAll: labels?.copyAll ?? '复制全部',
      copied: labels?.copied ?? '已复制',
      copyValue: labels?.copyValue ?? '复制',
      upload: labels?.upload ?? '上传',
      back: labels?.back ?? '后退',
      forward: labels?.forward ?? '前进',
      hiddenPathMenu: labels?.hiddenPathMenu ?? '展开中间路径',
      selectMode: labels?.selectMode ?? '选择',
      doneSelecting: labels?.doneSelecting ?? '完成',
      clearSelection: labels?.clearSelection ?? '取消选择',
      selectItem: labels?.selectItem ?? '选择项目',
      selectAll: labels?.selectAll ?? '全选',
      switchView: labels?.switchView ?? '切换视图',
      moreActions: labels?.moreActions ?? '更多操作',
      selectedCount: labels?.selectedCount ?? ((count: number) => `已选 ${count} 项`),
      itemCount: labels?.itemCount ?? ((count: number) => `${count} 项`),
      folderSummary:
        labels?.folderSummary ??
        ((folderCount: number, fileCount: number) => {
          if (folderCount > 0 && fileCount > 0) {
            return `${folderCount} 个文件夹，${fileCount} 个文件`
          }
          if (folderCount > 0) return `${folderCount} 个文件夹`
          if (fileCount > 0) return `${fileCount} 个文件`
          return '空文件夹'
        }),
      spacePreviewHint: labels?.spacePreviewHint ?? '空格预览',
      dropToUpload:
        labels?.dropToUpload ?? ((folderName: string) => `松手上传至「${folderName}」`),
      loadMore: labels?.loadMore ?? ((remaining: number) => `加载更多（剩余 ${remaining} 项）`),
      emptyFolder: labels?.emptyFolder ?? '此文件夹为空',
      emptyFiltered: labels?.emptyFiltered ?? '当前筛选条件下没有匹配文件',
      resetFilters: labels?.resetFilters ?? '重置筛选',
      searchPlaceholder: labels?.searchPlaceholder ?? '筛选目录或 ⌘K 全局搜索…',
      spotlightTitle: labels?.spotlightTitle ?? '全局搜索云盘',
      spotlightPlaceholder: labels?.spotlightPlaceholder ?? '搜索全部文件夹与文件…',
      spotlightHandoff: labels?.spotlightHandoff ?? '同步筛选词到当前目录',
      clearSearch: labels?.clearSearch ?? '清空筛选词',
      storageLabel: labels?.storageLabel ?? quota?.label ?? '存储空间',
      storageUsedOf:
        labels?.storageUsedOf ?? ((used: string, total: string) => `${used} / ${total}`),
      renameErrors: {
        empty: labels?.renameErrors?.empty ?? '名称不能为空',
        illegal: labels?.renameErrors?.illegal ?? '名称不能包含 \\ / : * ? " < > |',
        duplicate: labels?.renameErrors?.duplicate ?? '当前目录下已存在同名项目',
      },
      columns: {
        name: labels?.columns?.name ?? '名称',
        type: labels?.columns?.type ?? '类型',
        size: labels?.columns?.size ?? '大小',
        updated: labels?.columns?.updated ?? '修改时间',
        actions: labels?.columns?.actions ?? '操作',
      },
      meta: {
        size: labels?.meta?.size ?? '大小',
        type: labels?.meta?.type ?? '类型',
        owner: labels?.meta?.owner ?? '所有者',
        updated: labels?.meta?.updated ?? '修改时间',
        dimensions: labels?.meta?.dimensions ?? '尺寸',
        path: labels?.meta?.path ?? '位置',
        scope: labels?.meta?.scope ?? '权限',
        items: labels?.meta?.items ?? '包含项目',
      },
    }),
    [labels, quota?.label],
  )

  const entriesById = useMemo(() => {
    const map = new Map<string, DriveEntry>()
    for (const entry of entries) {
      map.set(entry.id, entry)
    }
    return map
  }, [entries])

  const folderChildCountMap = useMemo(() => {
    const counts = new Map<string, number>()
    for (const entry of entries) {
      if (entry.parentId !== null) {
        counts.set(entry.parentId, (counts.get(entry.parentId) ?? 0) + 1)
      }
    }
    return counts
  }, [entries])

  const breadcrumbs = useMemo(
    () => buildDriveBreadcrumbs(entries, currentFolderId, ui.root),
    [entries, currentFolderId, ui.root],
  )

  const collapsedCrumbs = useMemo(
    () => collapseDriveBreadcrumbs(breadcrumbs, isMobile ? 3 : 4),
    [breadcrumbs, isMobile],
  )

  const currentFolderName = breadcrumbs[breadcrumbs.length - 1]?.label ?? ui.root
  const currentFolderPath = breadcrumbs.map((crumb) => crumb.label).join(' / ')

  const categoryCounts = useMemo(() => {
    const counts: Record<DriveFileCategory | 'all', number> = {
      all: 0,
      image: 0,
      video: 0,
      document: 0,
      code: 0,
      archive: 0,
      other: 0,
    }
    for (const entry of entries) {
      if (entry.parentId !== currentFolderId) continue
      counts.all += 1
      if (entry.kind !== 'file') continue
      const cat = entry.category ?? 'other'
      counts[cat] += 1
    }
    return counts
  }, [entries, currentFolderId])

  const categoryTabItems = useMemo<AdaptiveTabItem<DriveFileCategory | 'all'>[]>(() => {
    const list: AdaptiveTabItem<DriveFileCategory | 'all'>[] = []
    for (const key of CATEGORY_FILTER_ORDER) {
      const count = categoryCounts[key]
      if (key !== 'all' && count === 0) continue
      list.push({
        value: key,
        label: key === 'all' ? ui.allCategory : categoryLabels[key],
        count,
      })
    }
    return list
  }, [categoryCounts, categoryLabels, ui.allCategory])

  useEffect(() => {
    if (category !== 'all' && categoryCounts[category] === 0) {
      setCategory('all')
    }
  }, [category, categoryCounts])

  useEffect(() => {
    setNewFolderOpen(false)
    setNewFolderDraft('')
    setNewFolderError(null)
  }, [currentFolderId])

  const queried = useMemo(
    () =>
      queryDriveFolder(entries, {
        folderId: currentFolderId,
        category,
        query: searchQuery,
        sortBy,
        sortDir,
      }),
    [entries, currentFolderId, category, searchQuery, sortBy, sortDir],
  )

  const totalCurrentFolderCounts = useMemo(() => {
    let folders = 0
    let files = 0
    let totalBytes = 0
    for (const entry of entries) {
      if (entry.parentId !== currentFolderId) continue
      totalBytes += entry.sizeBytes
      if (entry.kind === 'folder') folders += 1
      else files += 1
    }
    return { folders, files, totalBytes }
  }, [entries, currentFolderId])

  const siblingNamesInCurrentFolder = useMemo(
    () =>
      entries
        .filter((entry) => entry.parentId === currentFolderId)
        .map((entry) => entry.name),
    [entries, currentFolderId],
  )

  const totalItems = queried.folders.length + queried.files.length
  const visibleFolders = useMemo(
    () => queried.folders.slice(0, visibleCount),
    [queried.folders, visibleCount],
  )
  const remainingSlotsForFiles = Math.max(0, visibleCount - visibleFolders.length)
  const visibleFiles = useMemo(
    () => queried.files.slice(0, remainingSlotsForFiles),
    [queried.files, remainingSlotsForFiles],
  )
  const visibleOrderedEntries = useMemo(
    () => [...visibleFolders, ...visibleFiles],
    [visibleFolders, visibleFiles],
  )
  const visibleOrderedIds = useMemo(
    () => visibleOrderedEntries.map((item) => item.id),
    [visibleOrderedEntries],
  )
  const remainingCount = Math.max(0, totalItems - visibleOrderedEntries.length)

  // Attach ScrollFade mask on the main canvas in Grid mode; in List mode track bottom fade
  // separately so the sticky table <thead> stays 100% crisp and unmasked.
  useEffect(() => {
    const node = canvasRef.current
    if (!node) return
    if (resolvedViewMode === 'grid') {
      setListBottomFade(false)
      return attachScrollFade(node, { axis: 'y', fadePx: 28 })
    }
    const syncListFade = () => {
      setListBottomFade(node.scrollTop + node.clientHeight < node.scrollHeight - 2)
    }
    syncListFade()
    node.addEventListener('scroll', syncListFade, { passive: true })
    let ro: ResizeObserver | null = null
    if (typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(syncListFade)
      ro.observe(node)
    }
    return () => {
      node.removeEventListener('scroll', syncListFade)
      ro?.disconnect()
    }
  }, [resolvedViewMode, visibleOrderedEntries.length])

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds])
  const selectedEntries = useMemo(
    () =>
      selectedIds
        .map((id) => entriesById.get(id))
        .filter((entry): entry is DriveEntry => Boolean(entry)),
    [selectedIds, entriesById],
  )
  const selectedTotalBytes = useMemo(
    () => selectedEntries.reduce((sum, entry) => sum + entry.sizeBytes, 0),
    [selectedEntries],
  )
  const singleSelectedEntry = selectedEntries.length === 1 ? selectedEntries[0] ?? null : null

  const quotaSegments = useMemo(
    () => (quota ? computeDriveQuotaSegments(quota.segments, quota.totalBytes) : []),
    [quota],
  )
  const quotaUsedPercent = useMemo(() => {
    if (!quota || quota.totalBytes <= 0) return 0
    return Math.min(100, Math.round((quota.usedBytes / quota.totalBytes) * 1000) / 10)
  }, [quota])

  const lightboxItems = useMemo<MediaLightboxItem[]>(
    () =>
      queried.files.map((file) =>
        buildLightboxItem(
          file,
          file.path ?? resolveDriveEntryPath(entries, file.id, ui.root),
          categoryLabels,
          scopeLabels,
          ui.meta,
          fileIconVariant,
          fileIconTone,
        ),
      ),
    [queried.files, entries, ui.root, categoryLabels, scopeLabels, ui.meta, fileIconVariant, fileIconTone],
  )

  const spotlightItems = useMemo<SearchResultItem<DriveEntry>[]>(() => {
    return entries.map((entry) => {
      const path = entry.path ?? resolveDriveEntryPath(entries, entry.id, ui.root)
      const ancestors = buildDriveBreadcrumbs(entries, entry.parentId, ui.root).map(
        (crumb) => crumb.label,
      )
      const parentPath = ancestors.join(' / ')
      const isFolder = entry.kind === 'folder'
      const cat = entry.category ?? 'other'
      const childCount = entry.itemCount ?? folderChildCountMap.get(entry.id) ?? 0
      const fields: SearchPreviewField[] = [
        {
          label: ui.meta.type,
          value: isFolder ? ui.foldersHeading : entry.mimeType ?? categoryLabels[cat],
          mono: !isFolder && Boolean(entry.mimeType),
        },
        {
          label: isFolder ? ui.meta.items : ui.meta.size,
          value: isFolder ? ui.itemCount(childCount) : formatDriveBytes(entry.sizeBytes),
          mono: true,
        },
        { label: ui.meta.updated, value: entry.updatedAt, mono: true },
        { label: ui.meta.path, value: entry.path ?? parentPath, mono: true, kind: 'path' },
      ]
      if (entry.owner) {
        fields.push({ label: ui.meta.owner, value: entry.owner })
      }
      if (entry.scope) {
        fields.push({ label: ui.meta.scope, value: scopeLabels[entry.scope] })
      }
      if (entry.dimensions) {
        fields.push({ label: ui.meta.dimensions, value: entry.dimensions, mono: true })
      }

      const previewMedia = buildDriveSpotlightMedia(entry)

      return {
        id: entry.id,
        title: entry.name,
        subtitle: path,
        group: isFolder ? 'folder' : 'file',
        breadcrumbs: ancestors,
        keywords: [
          entry.owner ?? '',
          entry.mimeType ?? '',
          entry.scope ? scopeLabels[entry.scope] : '',
          !isFolder ? categoryLabels[cat] : ui.foldersHeading,
          entry.excerpt ?? '',
        ].filter(Boolean),
        badge: isFolder ? ui.foldersHeading : categoryLabels[cat],
        metaText: isFolder ? ui.itemCount(childCount) : formatDriveBytes(entry.sizeBytes),
        primaryActionLabel: isFolder ? ui.open : ui.quickLook,
        preview: {
          eyebrow: parentPath,
          media: previewMedia,
          excerpt: entry.excerpt,
          fields,
          tags: [
            isFolder ? ui.foldersHeading : categoryLabels[cat],
            ...(entry.scope ? [scopeLabels[entry.scope]] : []),
          ],
        },
        meta: entry,
      }
    })
  }, [entries, ui, folderChildCountMap, categoryLabels, scopeLabels])

  const spotlightGroupLabels = useMemo(
    () => ({
      folder: ui.foldersHeading,
      file: ui.filesHeading,
    }),
    [ui.filesHeading, ui.foldersHeading],
  )

  useEffect(() => {
    setVisibleCount(pageSize)
  }, [currentFolderId, category, searchQuery, sortBy, sortDir, pageSize])

  useEffect(() => {
    setSelectedIds((prev) => {
      const next = prev.filter((id) => queried.orderedIds.includes(id))
      return next.length === prev.length ? prev : next
    })
  }, [queried.orderedIds])

  const onSelectionChangeRef = useRef(onSelectionChange)
  onSelectionChangeRef.current = onSelectionChange
  const lastSelectionSigRef = useRef('')

  useEffect(() => {
    const sig = selectedIds.join('\0')
    if (sig === lastSelectionSigRef.current) return
    lastSelectionSigRef.current = sig
    onSelectionChangeRef.current?.(selectedIds)
  }, [selectedIds])

  const activeDocDrawerEntry = useMemo(
    () => (docDrawerEntryId ? entriesById.get(docDrawerEntryId) ?? null : null),
    [docDrawerEntryId, entriesById],
  )

  useEffect(() => {
    if (docDrawerEntryId && !activeDocDrawerEntry) {
      setDocDrawerEntryId(null)
    }
  }, [docDrawerEntryId, activeDocDrawerEntry])

  useEffect(() => {
    if (!isMobile && mobileSelectMode) {
      setMobileSelectMode(false)
    }
  }, [isMobile, mobileSelectMode])

  useEffect(() => {
    if (!pendingFocusIdRef.current) return
    const targetId = pendingFocusIdRef.current
    const node = itemNodeMapRef.current.get(targetId)
    if (node) {
      pendingFocusIdRef.current = null
      node.focus({ preventScroll: true })
    }
  }, [visibleOrderedEntries])

  useEffect(() => {
    if (remainingCount <= 0) return
    const sentinel = sentinelRef.current
    const root = canvasRef.current
    if (!sentinel || typeof IntersectionObserver === 'undefined') return
    const observer = new IntersectionObserver(
      (records) => {
        if (records.some((record) => record.isIntersecting)) {
          setVisibleCount((prev) => prev + pageSize)
        }
      },
      { root, rootMargin: '180px 0px' },
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [remainingCount, pageSize])

  const navigateToFolder = useCallback(
    (nextFolderId: string | null, options?: { fromHistory?: boolean }) => {
      if (folderId === undefined) {
        setInternalFolderId(nextFolderId)
      }
      onFolderChange?.(nextFolderId)
      setSelectedIds([])
      setAnchorId(null)
      setCategory('all')
      setRenamingId(null)
      if (!options?.fromHistory) {
        setHistoryState((prev) => {
          if (prev.stack[prev.index] === nextFolderId) return prev
          const nextStack = [...prev.stack.slice(0, prev.index + 1), nextFolderId]
          return { stack: nextStack, index: nextStack.length - 1 }
        })
      }
    },
    [folderId, onFolderChange, setRenamingId],
  )

  const canGoBack = historyState.index > 0
  const canGoForward = historyState.index < historyState.stack.length - 1

  const handleGoBack = useCallback(() => {
    if (!canGoBack) return
    const nextIndex = historyState.index - 1
    const targetId = historyState.stack[nextIndex] ?? null
    setHistoryState((prev) => ({ ...prev, index: nextIndex }))
    navigateToFolder(targetId, { fromHistory: true })
  }, [canGoBack, historyState, navigateToFolder])

  const handleGoForward = useCallback(() => {
    if (!canGoForward) return
    const nextIndex = historyState.index + 1
    const targetId = historyState.stack[nextIndex] ?? null
    setHistoryState((prev) => ({ ...prev, index: nextIndex }))
    navigateToFolder(targetId, { fromHistory: true })
  }, [canGoForward, historyState, navigateToFolder])

  const handleSetViewMode = useCallback(
    (nextMode: DriveViewMode) => {
      if (viewMode === undefined) {
        if (storageKey) {
          setPersistedViewMode(nextMode)
        } else {
          setEphemeralViewMode(nextMode)
        }
      }
      onViewModeChange?.(nextMode)
    },
    [viewMode, storageKey, setPersistedViewMode, onViewModeChange],
  )

  const openQuickLook = useCallback(
    (entry: DriveEntry) => {
      if (entry.kind !== 'file') return
      if (onQuickLook) {
        onQuickLook(entry)
        return
      }
      if (onOpenFile) {
        onOpenFile(entry)
        return
      }
      if (documentPreviewMode === 'drawer' && !isVisualMediaDriveEntry(entry)) {
        setDocDrawerEntryId(entry.id)
        return
      }
      const idx = queried.files.findIndex((file) => file.id === entry.id)
      if (idx === -1) return
      setLightboxIndex(idx)
      setLightboxOpen(true)
    },
    [documentPreviewMode, onOpenFile, onQuickLook, queried.files],
  )

  const handleOpenEntry = useCallback(
    (entry: DriveEntry) => {
      if (entry.kind === 'folder') {
        navigateToFolder(entry.id)
        return
      }
      if (onOpenFile) {
        onOpenFile(entry)
      } else {
        openQuickLook(entry)
      }
    },
    [navigateToFolder, onOpenFile, openQuickLook],
  )

  const handleInspectEntry = useCallback((entry: DriveEntry) => {
    setSelectedIds([entry.id])
    setAnchorId(entry.id)
    setInspectorOpen(true)
  }, [])

  const handleStartRename = useCallback(
    (entry: DriveEntry) => {
      if (!onRename) return
      if (isReadonlyEntry(entry)) {
        setLiveAnnouncement(ui.readonlyHint)
        return
      }
      setSelectedIds([entry.id])
      setAnchorId(entry.id)
      setRenamingId(entry.id)
    },
    [onRename, setRenamingId, ui.readonlyHint],
  )

  const handleCommitRename = useCallback(
    (entry: DriveEntry, nextName: string) => {
      setRenamingId(null)
      onRename?.(entry, nextName)
      setLiveAnnouncement(`${ui.rename}: ${nextName}`)
      queueMicrotask(() => {
        itemNodeMapRef.current.get(entry.id)?.focus({ preventScroll: true })
      })
    },
    [onRename, setRenamingId, ui.rename],
  )

  const handleCancelRename = useCallback(
    (entryId: string) => {
      setRenamingId(null)
      queueMicrotask(() => {
        itemNodeMapRef.current.get(entryId)?.focus({ preventScroll: true })
      })
    },
    [setRenamingId],
  )

  const requestDeleteEntries = useCallback(
    (targets: readonly DriveEntry[]) => {
      if (!onDelete || targets.length === 0) return
      const deletable = targets.filter((item) => !isReadonlyEntry(item))
      if (deletable.length === 0) {
        setLiveAnnouncement(ui.readonlyHint)
        return
      }
      if (confirmDelete) {
        setPendingDeleteEntries(deletable)
        return
      }
      onDelete(deletable)
      setLiveAnnouncement(`${ui.delete}: ${deletable.length}`)
    },
    [confirmDelete, onDelete, ui.delete, ui.readonlyHint],
  )

  const handleConfirmDelete = useCallback(() => {
    if (!onDelete || !pendingDeleteEntries || pendingDeleteEntries.length === 0) {
      setPendingDeleteEntries(null)
      return
    }
    const targets = pendingDeleteEntries
    setPendingDeleteEntries(null)
    onDelete(targets)
    setLiveAnnouncement(`${ui.delete}: ${targets.length}`)
  }, [onDelete, pendingDeleteEntries, ui.delete])

  const handleNewFolderOpenChange = useCallback((nextOpen: boolean) => {
    setNewFolderOpen(nextOpen)
    if (nextOpen) {
      setNewFolderDraft('')
      setNewFolderError(null)
    }
  }, [])

  const handleNewFolderDraftChange = useCallback(
    (nextValue: string) => {
      setNewFolderDraft(nextValue)
      if (newFolderError) {
        const check = validateDriveEntryName(nextValue, siblingNamesInCurrentFolder)
        setNewFolderError(check.valid ? null : ui.renameErrors[check.reason ?? 'empty'])
      }
    },
    [newFolderError, siblingNamesInCurrentFolder, ui.renameErrors],
  )

  const handleSubmitNewFolder = useCallback(async () => {
    if (!onCreateFolder || newFolderSubmitting) return
    const check = validateDriveEntryName(newFolderDraft, siblingNamesInCurrentFolder)
    if (!check.valid) {
      setNewFolderError(ui.renameErrors[check.reason ?? 'empty'])
      newFolderInputRef.current?.focus({ preventScroll: true })
      return
    }
    setNewFolderSubmitting(true)
    try {
      const createdId = await onCreateFolder(currentFolderId, check.trimmed)
      setNewFolderOpen(false)
      setNewFolderDraft('')
      setNewFolderError(null)
      if (typeof createdId === 'string' && createdId.length > 0) {
        setSelectedIds([createdId])
        setAnchorId(createdId)
        pendingFocusIdRef.current = createdId
      }
    } finally {
      setNewFolderSubmitting(false)
    }
  }, [
    currentFolderId,
    newFolderDraft,
    newFolderSubmitting,
    onCreateFolder,
    siblingNamesInCurrentFolder,
    ui.renameErrors,
  ])

  const handleFileInputChange = useCallback(
    (event: ChangeEvent<HTMLInputElement>) => {
      const files = event.target.files ? Array.from(event.target.files) : []
      event.target.value = ''
      if (files.length > 0 && onUploadFiles) {
        onUploadFiles(files, currentFolderId)
      }
    },
    [currentFolderId, onUploadFiles],
  )

  const handleEntryClick = useCallback(
    (entry: DriveEntry, event: ReactMouseEvent<HTMLElement>) => {
      if (activeRenamingId === entry.id) return
      event.stopPropagation()

      if (isMobile) {
        if (mobileSelectMode) {
          const next = toggleDriveSelection(
            selectedIds,
            entry.id,
            'toggle',
            visibleOrderedIds,
            anchorId,
          )
          setSelectedIds(next)
          setAnchorId(entry.id)
        } else {
          handleOpenEntry(entry)
        }
        return
      }

      const mode = event.shiftKey
        ? 'range'
        : event.metaKey || event.ctrlKey
          ? 'toggle'
          : 'single'
      const next = toggleDriveSelection(selectedIds, entry.id, mode, visibleOrderedIds, anchorId)
      setSelectedIds(next)
      if (mode !== 'range') {
        setAnchorId(entry.id)
      }
      itemNodeMapRef.current.get(entry.id)?.focus({ preventScroll: true })
    },
    [
      activeRenamingId,
      anchorId,
      handleOpenEntry,
      isMobile,
      mobileSelectMode,
      selectedIds,
      visibleOrderedIds,
    ],
  )

  const handleEntryDoubleClick = useCallback(
    (entry: DriveEntry, event: ReactMouseEvent<HTMLElement>) => {
      if (activeRenamingId === entry.id || isMobile) return
      event.stopPropagation()
      handleOpenEntry(entry)
    },
    [activeRenamingId, handleOpenEntry, isMobile],
  )

  const handleEntryContextOpen = useCallback(
    (entry: DriveEntry) => {
      if (!selectedSet.has(entry.id)) {
        setSelectedIds([entry.id])
        setAnchorId(entry.id)
      }
    },
    [selectedSet],
  )

  const handleSortHeaderClick = useCallback(
    (field: DriveSortField) => {
      if (sortBy === field) {
        setSortDir((prev) => (prev === 'asc' ? 'desc' : 'asc'))
      } else {
        setSortBy(field)
        setSortDir(field === 'name' ? 'asc' : 'desc')
      }
    },
    [sortBy],
  )

  const clearSelection = useCallback(() => {
    setSelectedIds([])
    setAnchorId(null)
  }, [])

  const selectAllVisible = useCallback(() => {
    setSelectedIds(visibleOrderedIds)
    if (visibleOrderedIds.length > 0) {
      setAnchorId(visibleOrderedIds[0] ?? null)
    }
  }, [visibleOrderedIds])

  const resetFilters = useCallback(() => {
    setCategory('all')
    setSearchState(createSearchState())
  }, [])

  // --- Internal Drag-and-Drop Move ---
  const handleEntryDragStart = useCallback(
    (entry: DriveEntry, event: DragEvent<HTMLElement>) => {
      if (!onMove || isMobile || activeRenamingId === entry.id || isReadonlyEntry(entry)) {
        event.preventDefault()
        return
      }
      const rawIds = selectedSet.has(entry.id) ? selectedIds : [entry.id]
      const dragIds = rawIds.filter((id) => {
        const candidate = entriesById.get(id)
        return Boolean(candidate && !isReadonlyEntry(candidate))
      })
      if (dragIds.length === 0) {
        event.preventDefault()
        return
      }
      internalDragIdsRef.current = dragIds
      event.dataTransfer.effectAllowed = 'move'
      event.dataTransfer.setData(INTERNAL_DRAG_MIME, JSON.stringify(dragIds))
      event.dataTransfer.setData('text/plain', entry.name)
    },
    [activeRenamingId, entriesById, isMobile, onMove, selectedIds, selectedSet],
  )

  const handleEntryDragEnd = useCallback(() => {
    internalDragIdsRef.current = []
    dropDepthMapRef.current.clear()
    setActiveDropTargetId(null)
  }, [])

  const getDropKey = (targetFolderId: string | null) =>
    targetFolderId === null ? '__drive_root__' : targetFolderId

  const handleTargetDragEnter = useCallback(
    (targetFolderId: string | null, event: DragEvent<HTMLElement>) => {
      if (!onMove) return
      const dragIds = internalDragIdsRef.current
      if (dragIds.length === 0) return
      if (!canDropEntriesIntoFolder(entries, dragIds, targetFolderId)) return
      event.preventDefault()
      event.stopPropagation()
      const key = getDropKey(targetFolderId)
      const nextDepth = (dropDepthMapRef.current.get(key) ?? 0) + 1
      dropDepthMapRef.current.set(key, nextDepth)
      setActiveDropTargetId(key)
    },
    [entries, onMove],
  )

  const handleTargetDragOver = useCallback(
    (targetFolderId: string | null, event: DragEvent<HTMLElement>) => {
      if (!onMove) return
      const dragIds = internalDragIdsRef.current
      if (dragIds.length === 0) return
      if (!canDropEntriesIntoFolder(entries, dragIds, targetFolderId)) return
      event.preventDefault()
      event.stopPropagation()
      event.dataTransfer.dropEffect = 'move'
    },
    [entries, onMove],
  )

  const handleTargetDragLeave = useCallback(
    (targetFolderId: string | null, event: DragEvent<HTMLElement>) => {
      const dragIds = internalDragIdsRef.current
      if (dragIds.length === 0) return
      event.stopPropagation()
      const key = getDropKey(targetFolderId)
      const nextDepth = Math.max(0, (dropDepthMapRef.current.get(key) ?? 1) - 1)
      if (nextDepth === 0) {
        dropDepthMapRef.current.delete(key)
        setActiveDropTargetId((prev) => (prev === key ? null : prev))
      } else {
        dropDepthMapRef.current.set(key, nextDepth)
      }
    },
    [],
  )

  const handleTargetDrop = useCallback(
    (targetFolderId: string | null, event: DragEvent<HTMLElement>) => {
      if (!onMove) return
      const dragIds = internalDragIdsRef.current
      if (dragIds.length === 0) return
      event.preventDefault()
      event.stopPropagation()
      dropDepthMapRef.current.clear()
      setActiveDropTargetId(null)
      internalDragIdsRef.current = []

      if (!canDropEntriesIntoFolder(entries, dragIds, targetFolderId)) return
      const movedEntries = dragIds
        .map((id) => entriesById.get(id))
        .filter((item): item is DriveEntry => Boolean(item))
      if (movedEntries.length > 0) {
        onMove(movedEntries, targetFolderId)
        setSelectedIds([])
        setAnchorId(null)
      }
    },
    [entries, entriesById, onMove],
  )

  // --- External OS File Upload Dropzone ---
  const isExternalFileDrag = (event: DragEvent<HTMLElement>): boolean => {
    if (!onUploadFiles || internalDragIdsRef.current.length > 0) return false
    return Array.from(event.dataTransfer.types).includes('Files')
  }

  const handleCanvasDragEnter = useCallback(
    (event: DragEvent<HTMLDivElement>) => {
      if (!isExternalFileDrag(event)) return
      event.preventDefault()
      externalDragDepthRef.current += 1
      setIsExternalDragOver(true)
    },
    [onUploadFiles],
  )

  const handleCanvasDragOver = useCallback(
    (event: DragEvent<HTMLDivElement>) => {
      if (!isExternalFileDrag(event)) return
      event.preventDefault()
      event.dataTransfer.dropEffect = 'copy'
    },
    [onUploadFiles],
  )

  const handleCanvasDragLeave = useCallback(
    (event: DragEvent<HTMLDivElement>) => {
      if (!onUploadFiles || internalDragIdsRef.current.length > 0) return
      if (!Array.from(event.dataTransfer.types).includes('Files')) return
      externalDragDepthRef.current = Math.max(0, externalDragDepthRef.current - 1)
      if (externalDragDepthRef.current === 0) {
        setIsExternalDragOver(false)
      }
    },
    [onUploadFiles],
  )

  const handleCanvasDrop = useCallback(
    (event: DragEvent<HTMLDivElement>) => {
      if (!isExternalFileDrag(event)) return
      event.preventDefault()
      externalDragDepthRef.current = 0
      setIsExternalDragOver(false)
      const files = Array.from(event.dataTransfer.files)
      if (files.length > 0) {
        onUploadFiles?.(files, currentFolderId)
      }
    },
    [currentFolderId, onUploadFiles],
  )

  // --- Blank-Canvas Marquee Lasso Selection ---
  useEffect(() => {
    return () => {
      if (marqueeRafRef.current !== null) {
        cancelAnimationFrame(marqueeRafRef.current)
      }
    }
  }, [])

  const handleCanvasPointerDown = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (event.button !== 0 || activeRenamingId !== null) return
      const target = event.target as HTMLElement | null
      if (!target) return
      if (
        target.closest(
          '[data-drive-item], button, a, input, textarea, [data-slot="drive-selection-bar"], [role="columnheader"]',
        )
      ) {
        return
      }
      if (isMobile) {
        clearSelection()
        return
      }
      const canvasEl = canvasRef.current
      const contentEl = canvasContentRef.current
      if (!canvasEl || !contentEl) return

      const contentRect = contentEl.getBoundingClientRect()
      const startCanvasX = event.clientX - contentRect.left
      const startCanvasY = event.clientY - contentRect.top
      const additive = event.shiftKey || event.metaKey || event.ctrlKey

      marqueeSessionRef.current = {
        pointerId: event.pointerId,
        startClientX: event.clientX,
        startClientY: event.clientY,
        startCanvasX,
        startCanvasY,
        additive,
        initialSelection: selectedIds,
        active: false,
      }

      const handlePointerMove = (moveEvent: PointerEvent) => {
        const session = marqueeSessionRef.current
        if (!session || moveEvent.pointerId !== session.pointerId) return
        const dx = moveEvent.clientX - session.startClientX
        const dy = moveEvent.clientY - session.startClientY
        if (!session.active && Math.hypot(dx, dy) <= 4) return

        if (!session.active) {
          session.active = true
        }

        const currentContentEl = canvasContentRef.current
        if (!currentContentEl) return
        const rect = currentContentEl.getBoundingClientRect()
        const curCanvasX = Math.max(0, Math.min(rect.width, moveEvent.clientX - rect.left))
        const curCanvasY = Math.max(0, Math.min(rect.height, moveEvent.clientY - rect.top))

        const left = Math.min(session.startCanvasX, curCanvasX)
        const top = Math.min(session.startCanvasY, curCanvasY)
        const width = Math.abs(curCanvasX - session.startCanvasX)
        const height = Math.abs(curCanvasY - session.startCanvasY)

        const viewportBox: DriveRect = {
          left: Math.min(session.startClientX, moveEvent.clientX),
          top: Math.min(session.startClientY, moveEvent.clientY),
          right: Math.max(session.startClientX, moveEvent.clientX),
          bottom: Math.max(session.startClientY, moveEvent.clientY),
        }

        if (marqueeRafRef.current !== null) {
          cancelAnimationFrame(marqueeRafRef.current)
        }
        marqueeRafRef.current = requestAnimationFrame(() => {
          marqueeRafRef.current = null
          setMarqueeBox({ left, top, width, height })
          const hitIds: string[] = []
          for (const [id, node] of itemNodeMapRef.current.entries()) {
            const nodeRect = node.getBoundingClientRect()
            if (
              rectsIntersect(viewportBox, {
                left: nodeRect.left,
                top: nodeRect.top,
                right: nodeRect.right,
                bottom: nodeRect.bottom,
              })
            ) {
              hitIds.push(id)
            }
          }
          if (session.additive) {
            const merged = new Set(session.initialSelection)
            for (const id of hitIds) merged.add(id)
            setSelectedIds(Array.from(merged))
          } else {
            setSelectedIds(hitIds)
          }
        })
      }

      const handlePointerUp = (upEvent: PointerEvent) => {
        const session = marqueeSessionRef.current
        if (!session || upEvent.pointerId !== session.pointerId) return
        const wasMarquee = session.active
        marqueeSessionRef.current = null
        if (marqueeRafRef.current !== null) {
          cancelAnimationFrame(marqueeRafRef.current)
          marqueeRafRef.current = null
        }
        setMarqueeBox(null)
        if (!wasMarquee) {
          clearSelection()
        }
        window.removeEventListener('pointermove', handlePointerMove)
        window.removeEventListener('pointerup', handlePointerUp)
        window.removeEventListener('pointercancel', handlePointerUp)
      }

      window.addEventListener('pointermove', handlePointerMove)
      window.addEventListener('pointerup', handlePointerUp)
      window.addEventListener('pointercancel', handlePointerUp)
    },
    [activeRenamingId, clearSelection, isMobile, selectedIds],
  )

  // --- Root Escape handler (closes docked desktop Inspector cleanly when focus is inside explorer) ---
  const handleRootKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (isComposingKey(event)) return
      if (searchable && (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        const target = event.target as HTMLElement | null
        if (target && rootRef.current?.contains(target)) {
          event.preventDefault()
          setSpotlightOpen(true)
        }
        return
      }
      if (
        event.key === 'Escape' &&
        !lightboxOpen &&
        !docDrawerEntryId &&
        !spotlightOpen &&
        activeRenamingId === null &&
        inspectorOpen &&
        !isTabletOrBelow
      ) {
        const target = event.target as HTMLElement | null
        if (target && rootRef.current?.contains(target)) {
          const isInsideCanvas = Boolean(canvasRef.current?.contains(target))
          if (isInsideCanvas && selectedIds.length > 0) {
            return
          }
          event.preventDefault()
          setInspectorOpen(false)
          inspectorToggleRef.current?.focus({ preventScroll: true })
        }
      }
    },
    [
      activeRenamingId,
      inspectorOpen,
      isTabletOrBelow,
      docDrawerEntryId,
      lightboxOpen,
      searchable,
      selectedIds.length,
      spotlightOpen,
    ],
  )

  // --- Canvas Keyboard Navigation & Space Quick Look ---
  const handleCanvasKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (
        isComposingKey(event) ||
        lightboxOpen ||
        Boolean(docDrawerEntryId) ||
        spotlightOpen ||
        activeRenamingId !== null
      ) {
        return
      }
      const target = event.target as HTMLElement | null
      if (!target || !canvasRef.current?.contains(target)) return
      if (target.closest('input, textarea, [contenteditable="true"]')) return

      const key = event.key

      if ((event.metaKey || event.ctrlKey) && key.toLowerCase() === 'a') {
        event.preventDefault()
        selectAllVisible()
        return
      }

      if (key === 'Escape') {
        if (selectedIds.length > 0) {
          event.preventDefault()
          clearSelection()
        } else if (inspectorOpen && !isTabletOrBelow) {
          event.preventDefault()
          setInspectorOpen(false)
        }
        return
      }

      if (key === 'Backspace' && !event.metaKey && !event.ctrlKey) {
        if (breadcrumbs.length > 1) {
          event.preventDefault()
          const parentCrumb = breadcrumbs[breadcrumbs.length - 2]
          navigateToFolder(parentCrumb ? parentCrumb.id : null)
        }
        return
      }

      if ((key === 'Delete' || (key === 'Backspace' && (event.metaKey || event.ctrlKey))) && onDelete) {
        if (selectedEntries.length > 0) {
          event.preventDefault()
          requestDeleteEntries(selectedEntries)
        }
        return
      }

      if (key === 'F2' && onRename && singleSelectedEntry) {
        event.preventDefault()
        handleStartRename(singleSelectedEntry)
        return
      }

      if (key === ' ' || event.code === 'Space') {
        if (target.closest('button')) return
        if (singleSelectedEntry && singleSelectedEntry.kind === 'file') {
          event.preventDefault()
          openQuickLook(singleSelectedEntry)
        }
        return
      }

      if (key === 'Enter') {
        if (target.closest('button')) return
        if (singleSelectedEntry) {
          event.preventDefault()
          handleOpenEntry(singleSelectedEntry)
        }
        return
      }

      if (
        key === 'ArrowDown' ||
        key === 'ArrowUp' ||
        key === 'ArrowRight' ||
        key === 'ArrowLeft'
      ) {
        if (visibleOrderedIds.length === 0) return
        event.preventDefault()
        const currentId = selectedIds[selectedIds.length - 1] ?? anchorId
        const currentIndex = currentId ? visibleOrderedIds.indexOf(currentId) : -1
        let nextIndex: number

        if (currentIndex === -1) {
          nextIndex = key === 'ArrowDown' || key === 'ArrowRight' ? 0 : visibleOrderedIds.length - 1
        } else if (
          resolvedViewMode === 'grid' &&
          (key === 'ArrowDown' || key === 'ArrowUp')
        ) {
          const curNode = currentId ? itemNodeMapRef.current.get(currentId) : null
          const curRect = curNode?.getBoundingClientRect()
          if (curRect) {
            const curCenterX = curRect.left + curRect.width / 2
            const curTop = curRect.top
            const movingDown = key === 'ArrowDown'
            let bestIdx = -1
            let bestRowDelta = Infinity
            let bestXDelta = Infinity
            for (let i = 0; i < visibleOrderedIds.length; i += 1) {
              const id = visibleOrderedIds[i]
              if (!id || id === currentId) continue
              const node = itemNodeMapRef.current.get(id)
              if (!node) continue
              const r = node.getBoundingClientRect()
              const rowDelta = movingDown ? r.top - curTop : curTop - r.top
              if (rowDelta <= 10) continue
              const xDelta = Math.abs(r.left + r.width / 2 - curCenterX)
              if (
                rowDelta < bestRowDelta - 10 ||
                (Math.abs(rowDelta - bestRowDelta) <= 10 && xDelta < bestXDelta)
              ) {
                bestRowDelta = rowDelta
                bestXDelta = xDelta
                bestIdx = i
              }
            }
            nextIndex = bestIdx !== -1 ? bestIdx : currentIndex
          } else {
            const step = key === 'ArrowDown' ? 1 : -1
            nextIndex = Math.min(visibleOrderedIds.length - 1, Math.max(0, currentIndex + step))
          }
        } else {
          const delta = key === 'ArrowDown' || key === 'ArrowRight' ? 1 : -1
          nextIndex = Math.min(visibleOrderedIds.length - 1, Math.max(0, currentIndex + delta))
        }
        const nextId = visibleOrderedIds[nextIndex]
        if (nextId) {
          if (event.shiftKey) {
            const range = toggleDriveSelection(
              selectedIds,
              nextId,
              'range',
              visibleOrderedIds,
              anchorId ?? currentId ?? nextId,
            )
            setSelectedIds(range)
          } else {
            setSelectedIds([nextId])
            setAnchorId(nextId)
          }
          itemNodeMapRef.current.get(nextId)?.focus()
        }
      }
    },
    [
      activeRenamingId,
      anchorId,
      breadcrumbs,
      clearSelection,
      handleOpenEntry,
      handleStartRename,
      inspectorOpen,
      isTabletOrBelow,
      docDrawerEntryId,
      lightboxOpen,
      navigateToFolder,
      onDelete,
      onRename,
      openQuickLook,
      requestDeleteEntries,
      resolvedViewMode,
      selectAllVisible,
      selectedEntries,
      selectedIds,
      singleSelectedEntry,
      spotlightOpen,
      visibleOrderedIds,
    ],
  )

  const handleSpotlightSelect = useCallback(
    (item: SearchResultItem<DriveEntry>) => {
      const entry = item.meta
      setSpotlightOpen(false)
      if (!entry) return
      if (entry.kind === 'folder') {
        navigateToFolder(entry.id)
        return
      }
      if (entry.parentId !== currentFolderId) {
        navigateToFolder(entry.parentId)
      }
      setCategory('all')
      setSearchState(createSearchState())
      setSelectedIds([entry.id])
      setAnchorId(entry.id)
      pendingFocusIdRef.current = entry.id

      if (onQuickLook) {
        onQuickLook(entry)
        return
      }
      if (onOpenFile) {
        onOpenFile(entry)
        return
      }
      if (documentPreviewMode === 'drawer' && !isVisualMediaDriveEntry(entry)) {
        setDocDrawerEntryId(entry.id)
        return
      }

      const targetFiles = queryDriveFolder(entries, {
        folderId: entry.parentId,
        category: 'all',
        query: '',
        sortBy,
        sortDir,
      }).files
      const idx = targetFiles.findIndex((file) => file.id === entry.id)
      if (idx !== -1) {
        setLightboxIndex(idx)
        setLightboxOpen(true)
      } else {
        handleOpenEntry(entry)
      }
    },
    [
      currentFolderId,
      documentPreviewMode,
      entries,
      handleOpenEntry,
      navigateToFolder,
      onOpenFile,
      onQuickLook,
      sortBy,
      sortDir,
    ],
  )

  const handleSpotlightHandoff = useCallback((nextState: SearchQueryState) => {
    setSearchState(nextState)
    setSpotlightOpen(false)
  }, [])

  const renderSpotlightItemIcon = useCallback(
    (item: SearchResultItem<DriveEntry>) => {
      const entry = item.meta
      if (!entry) {
        return <FileTypeIcon iconType="empty" variant={fileIconVariant} size={18} />
      }
      if (entry.kind === 'folder') {
        return (
          <RiFolder3Fill
            className={joinClass('size-4', FOLDER_ICON_TONE[entry.scope ?? 'private'])}
            aria-hidden="true"
          />
        )
      }
      return (
        <FileTypeIcon
          name={entry.name}
          mimeType={entry.mimeType}
          category={entry.category}
          variant={fileIconVariant}
          tone={fileIconTone}
          size={18}
        />
      )
    },
    [fileIconTone, fileIconVariant],
  )

  const renderSpotlightPreview = useCallback(
    (item: SearchResultItem<DriveEntry> | null, state: SearchQueryState) => {
      const entry = item?.meta
      if (!item || !entry) {
        return <SpotlightPreviewPane item={item} query={state.text} />
      }
      const hasCustomRenderer = entry.kind === 'file' && Boolean(entry.renderThumbnail)
      return (
        <SpotlightPreviewPane
          item={item}
          query={state.text}
          icon={renderSpotlightItemIcon(item)}
          onOpenMedia={entry.kind === 'file' ? handleSpotlightSelect : undefined}
          renderCodeBlock={renderCodeBlock}
          renderMarkdown={
            renderMarkdown
              ? (content, meta) =>
                  renderMarkdown(content, { entry, query: meta?.query, compact: true })
              : undefined
          }
          renderMedia={
            hasCustomRenderer
              ? () => (
                  <button
                    type="button"
                    data-slot="spotlight-preview-media-trigger"
                    aria-label={`${ui.quickLook} ${entry.name}`}
                    onClick={() => handleSpotlightSelect(item)}
                    className="group/media relative block aspect-[16/10] max-h-[240px] w-full cursor-pointer overflow-hidden bg-muted/30 text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring disabled:cursor-not-allowed"
                  >
                    {renderFilePreviewSurface(
                      entry,
                      'inspector',
                      categoryLabels[entry.category ?? 'other'],
                      {
                        iconVariant: fileIconVariant,
                        iconTone: fileIconTone,
                        renderCodeBlock,
                        renderMarkdown,
                      },
                    )}
                  </button>
                )
              : undefined
          }
        />
      )
    },
    [
      categoryLabels,
      fileIconTone,
      fileIconVariant,
      handleSpotlightSelect,
      renderCodeBlock,
      renderMarkdown,
      renderSpotlightItemIcon,
      ui.quickLook,
    ],
  )

  const registerItemNode = useCallback((id: string, node: HTMLElement | null) => {
    if (node) {
      itemNodeMapRef.current.set(id, node)
    } else {
      itemNodeMapRef.current.delete(id)
    }
  }, [])

  const actionLabels = useMemo<EntryActionLabels>(
    () => ({
      open: ui.open,
      quickLook: ui.quickLook,
      inspectInfo: ui.inspectInfo,
      download: ui.download,
      rename: ui.rename,
      share: ui.share,
      delete: ui.delete,
    }),
    [ui],
  )

  const hasActiveFilter = category !== 'all' || searchQuery.trim().length > 0
  const showFloatingBar =
    selectedEntries.length >= 2 || (isMobile && mobileSelectMode && selectedEntries.length >= 1)

  const renderBreadcrumbSegment = (crumb: DriveBreadcrumbItem, isCurrent: boolean) => {
    const dropKey = getDropKey(crumb.id)
    const isDropTarget = activeDropTargetId === dropKey
    return (
      <button
        type="button"
        aria-current={isCurrent ? 'page' : undefined}
        data-drop-target={isDropTarget ? 'true' : undefined}
        onClick={() => {
          if (!isCurrent) navigateToFolder(crumb.id)
        }}
        onDragEnter={(e) => handleTargetDragEnter(crumb.id, e)}
        onDragOver={(e) => handleTargetDragOver(crumb.id, e)}
        onDragLeave={(e) => handleTargetDragLeave(crumb.id, e)}
        onDrop={(e) => handleTargetDrop(crumb.id, e)}
        className={joinClass(
          'inline-flex h-7 max-w-[160px] shrink-0 cursor-pointer items-center gap-1.5 rounded-md border border-transparent px-1.5 text-xs transition-colors disabled:cursor-not-allowed disabled:opacity-40',
          isCurrent
            ? 'font-semibold text-foreground'
            : 'text-muted-foreground hover:bg-accent hover:text-foreground',
          isDropTarget && 'border-primary bg-primary/10 text-primary ring-2 ring-focus-halo',
        )}
      >
        {crumb.id === null && (
          <RiHardDrive2Line className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
        )}
        <span className="truncate">{crumb.label}</span>
      </button>
    )
  }

  const renderInspectorContent = () => {
    if (singleSelectedEntry) {
      const entry = singleSelectedEntry
      const isFolder = entry.kind === 'folder'
      const cat = entry.category ?? 'other'
      const entryPath = entry.path ?? resolveDriveEntryPath(entries, entry.id, ui.root)
      const childCount = entry.itemCount ?? folderChildCountMap.get(entry.id) ?? 0

      return (
        <div className="space-y-4">
          <div className="overflow-hidden rounded-xl border border-border bg-muted/25">
            {isFolder ? (
              <div className="flex aspect-[16/10] flex-col items-center justify-center gap-2 bg-muted/30">
                <RiFolder3Fill
                  className={joinClass('size-12', FOLDER_ICON_TONE[entry.scope ?? 'private'])}
                  aria-hidden="true"
                />
                <span className="text-xs font-medium text-muted-foreground">
                  {ui.itemCount(childCount)}
                </span>
              </div>
            ) : (
              <div className="aspect-[16/10] w-full overflow-hidden">
                {renderFilePreviewSurface(entry, 'inspector', categoryLabels[cat], {
                  iconVariant: fileIconVariant,
                  iconTone: fileIconTone,
                  renderCodeBlock,
                  renderMarkdown,
                })}
              </div>
            )}
          </div>

          <div className="space-y-2">
            <h3 className="break-words text-sm font-semibold text-foreground">{entry.name}</h3>
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="rounded-md border border-border bg-muted/60 px-1.5 py-0.5 text-[10.5px] font-medium text-muted-foreground">
                {isFolder ? ui.foldersHeading : entry.mimeType ?? categoryLabels[cat]}
              </span>
              {renderScopeBadge(entry.scope, scopeLabels)}
            </div>
          </div>

          <div className="flex flex-wrap gap-1.5">
            {isFolder ? (
              <button
                type="button"
                onClick={() => handleOpenEntry(entry)}
                className="inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control,8px)] bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiFolderOpenLine className="size-3.5" aria-hidden="true" />
                <span>{ui.open}</span>
              </button>
            ) : (
              <button
                type="button"
                onClick={() => {
                  if (isTabletOrBelow) {
                    openingLightboxFromInspectorRef.current = true
                    setInspectorOpen(false)
                  }
                  openQuickLook(entry)
                }}
                className="inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control,8px)] bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiEyeLine className="size-3.5" aria-hidden="true" />
                <span>{ui.quickLook}</span>
              </button>
            )}
            {onRename && (
              <button
                type="button"
                disabled={isReadonlyEntry(entry)}
                onClick={() => {
                  if (isTabletOrBelow) setInspectorOpen(false)
                  handleStartRename(entry)
                }}
                className="inline-flex h-8 cursor-pointer items-center justify-center gap-1 rounded-[var(--r-control,8px)] border border-border-control bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiEditLine className="size-3.5" aria-hidden="true" />
                <span>{ui.rename}</span>
              </button>
            )}
            {onDownload && (
              <button
                type="button"
                aria-label={ui.download}
                onClick={() => onDownload([entry])}
                className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] border border-border-control bg-card text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiDownload2Line className="size-3.5" aria-hidden="true" />
              </button>
            )}
          </div>

          <dl className="divide-y divide-border/60 border-y border-border/60 text-xs">
            <div className="flex items-center justify-between gap-3 py-2">
              <dt className="shrink-0 text-muted-foreground">{ui.meta.size}</dt>
              <dd className="font-mono font-medium tabular-nums text-foreground">
                {formatDriveBytes(entry.sizeBytes)}
              </dd>
            </div>
            {isFolder && (
              <div className="flex items-center justify-between gap-3 py-2">
                <dt className="shrink-0 text-muted-foreground">{ui.meta.items}</dt>
                <dd className="font-mono font-medium tabular-nums text-foreground">
                  {ui.itemCount(childCount)}
                </dd>
              </div>
            )}
            <div className="flex items-center justify-between gap-3 py-2">
              <dt className="shrink-0 text-muted-foreground">{ui.meta.type}</dt>
              <dd className="min-w-0 truncate text-right font-medium text-foreground">
                {isFolder ? ui.foldersHeading : entry.mimeType ?? categoryLabels[cat]}
              </dd>
            </div>
            {entry.owner && (
              <div className="flex items-center justify-between gap-3 py-2">
                <dt className="shrink-0 text-muted-foreground">{ui.meta.owner}</dt>
                <dd className="min-w-0 truncate text-right font-medium text-foreground">
                  {entry.owner}
                </dd>
              </div>
            )}
            <div className="flex items-center justify-between gap-3 py-2">
              <dt className="shrink-0 text-muted-foreground">{ui.meta.updated}</dt>
              <dd className="font-mono tabular-nums text-foreground">{entry.updatedAt}</dd>
            </div>
            {entry.dimensions && (
              <div className="flex items-center justify-between gap-3 py-2">
                <dt className="shrink-0 text-muted-foreground">{ui.meta.dimensions}</dt>
                <dd className="font-mono tabular-nums text-foreground">{entry.dimensions}</dd>
              </div>
            )}
            <div className="flex items-start justify-between gap-3 py-2">
              <dt className="shrink-0 text-muted-foreground">{ui.meta.path}</dt>
              <dd className="min-w-0 break-all text-right font-mono text-[11px] text-foreground/90">
                {entryPath}
              </dd>
            </div>
          </dl>

          {onDelete && (
            <div className="pt-1">
              <button
                type="button"
                disabled={isReadonlyEntry(entry)}
                onClick={() => requestDeleteEntries([entry])}
                className="inline-flex h-8 w-full cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control,8px)] border border-destructive/25 bg-destructive/6 px-3 text-xs font-medium text-destructive transition-colors hover:bg-destructive/12 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiDeleteBinLine className="size-3.5" aria-hidden="true" />
                <span>{ui.delete}</span>
                {isReadonlyEntry(entry) && (
                  <RiLockLine className="size-3 opacity-70" aria-hidden="true" />
                )}
              </button>
            </div>
          )}
        </div>
      )
    }

    if (selectedEntries.length >= 2) {
      const folderCount = selectedEntries.filter((e) => e.kind === 'folder').length
      const fileCount = selectedEntries.length - folderCount
      return (
        <div className="space-y-4">
          <div className="flex flex-col items-center justify-center gap-2 rounded-xl border border-border bg-muted/25 py-8 text-center">
            <div className="flex size-12 items-center justify-center rounded-2xl border border-primary/25 bg-primary/10 text-base font-semibold tabular-nums text-primary">
              {selectedEntries.length}
            </div>
            <p className="text-sm font-semibold text-foreground">
              {ui.selectedCount(selectedEntries.length)}
            </p>
            <p className="text-xs tabular-nums text-muted-foreground">
              {ui.folderSummary(folderCount, fileCount)}
            </p>
          </div>

          <dl className="divide-y divide-border/60 border-y border-border/60 text-xs">
            <div className="flex items-center justify-between gap-3 py-2">
              <dt className="text-muted-foreground">{ui.meta.size}</dt>
              <dd className="font-mono font-medium tabular-nums text-foreground">
                {formatDriveBytes(selectedTotalBytes)}
              </dd>
            </div>
            <div className="flex items-center justify-between gap-3 py-2">
              <dt className="text-muted-foreground">{ui.foldersHeading}</dt>
              <dd className="font-mono tabular-nums text-foreground">{folderCount}</dd>
            </div>
            <div className="flex items-center justify-between gap-3 py-2">
              <dt className="text-muted-foreground">{ui.filesHeading}</dt>
              <dd className="font-mono tabular-nums text-foreground">{fileCount}</dd>
            </div>
          </dl>

          <div className="flex flex-wrap gap-1.5">
            {onDownload && (
              <button
                type="button"
                onClick={() => onDownload(selectedEntries)}
                className="inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control,8px)] bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiDownload2Line className="size-3.5" aria-hidden="true" />
                <span>{ui.download}</span>
              </button>
            )}
            {onShare && (
              <button
                type="button"
                onClick={() => onShare(selectedEntries)}
                className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control,8px)] border border-border-control bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiShareForwardLine className="size-3.5" aria-hidden="true" />
                <span>{ui.share}</span>
              </button>
            )}
            {onDelete && (
              <button
                type="button"
                disabled={selectedEntries.every((item) => isReadonlyEntry(item))}
                onClick={() => requestDeleteEntries(selectedEntries)}
                className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control,8px)] border border-destructive/30 bg-destructive/10 px-2.5 text-xs font-medium text-destructive transition-colors hover:bg-destructive/15 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiDeleteBinLine className="size-3.5" aria-hidden="true" />
                <span>{ui.delete}</span>
              </button>
            )}
          </div>
        </div>
      )
    }

    const activeFolderEntry = currentFolderId ? entriesById.get(currentFolderId) : null
    return (
      <div className="space-y-4">
        <div className="flex flex-col items-center justify-center gap-2 rounded-xl border border-border bg-muted/25 py-8 text-center">
          <RiFolder3Fill
            className={joinClass(
              'size-12',
              FOLDER_ICON_TONE[activeFolderEntry?.scope ?? 'private'],
            )}
            aria-hidden="true"
          />
          <p className="max-w-full truncate px-4 text-sm font-semibold text-foreground">
            {currentFolderName}
          </p>
          <p className="text-xs tabular-nums text-muted-foreground">
            {ui.folderSummary(totalCurrentFolderCounts.folders, totalCurrentFolderCounts.files)}
          </p>
        </div>

        <dl className="divide-y divide-border/60 border-y border-border/60 text-xs">
          <div className="flex items-start justify-between gap-3 py-2">
            <dt className="shrink-0 text-muted-foreground">{ui.meta.path}</dt>
            <dd className="min-w-0 break-all text-right font-mono text-[11px] text-foreground/90">
              {currentFolderPath}
            </dd>
          </div>
          <div className="flex items-center justify-between gap-3 py-2">
            <dt className="text-muted-foreground">{ui.meta.size}</dt>
            <dd className="font-mono font-medium tabular-nums text-foreground">
              {formatDriveBytes(totalCurrentFolderCounts.totalBytes)}
            </dd>
          </div>
          <div className="flex items-center justify-between gap-3 py-2">
            <dt className="text-muted-foreground">{ui.foldersHeading}</dt>
            <dd className="font-mono tabular-nums text-foreground">
              {totalCurrentFolderCounts.folders}
            </dd>
          </div>
          <div className="flex items-center justify-between gap-3 py-2">
            <dt className="text-muted-foreground">{ui.filesHeading}</dt>
            <dd className="font-mono tabular-nums text-foreground">
              {totalCurrentFolderCounts.files}
            </dd>
          </div>
        </dl>

        <p className="text-center text-[11.5px] leading-relaxed text-muted-foreground">
          {ui.inspectorEmpty}
        </p>
      </div>
    )
  }

  const rovingFocusId = useMemo(() => {
    const lastSelected = selectedIds[selectedIds.length - 1]
    if (lastSelected && visibleOrderedIds.includes(lastSelected)) return lastSelected
    if (anchorId && visibleOrderedIds.includes(anchorId)) return anchorId
    return visibleOrderedIds[0] ?? null
  }, [anchorId, selectedIds, visibleOrderedIds])

  const activeRenamingEntry = useMemo(
    () => (activeRenamingId ? entriesById.get(activeRenamingId) ?? null : null),
    [activeRenamingId, entriesById],
  )
  const activeRenamingAnchorEl = activeRenamingEntry
    ? itemNodeMapRef.current.get(activeRenamingEntry.id) ?? null
    : null

  const pendingDeleteFolderStats = useMemo(() => {
    if (!pendingDeleteEntries) return { folderCount: 0, childCount: 0 }
    let folderCount = 0
    let childCount = 0
    for (const item of pendingDeleteEntries) {
      if (item.kind === 'folder') {
        folderCount += 1
        childCount += item.itemCount ?? folderChildCountMap.get(item.id) ?? 0
      }
    }
    return { folderCount, childCount }
  }, [folderChildCountMap, pendingDeleteEntries])

  const showToolbarSort = !isMobile && resolvedViewMode === 'grid'

  return (
    <div
      ref={rootRef}
      data-slot="cloud-drive-explorer"
      data-framed={framed ? 'true' : 'false'}
      onKeyDown={handleRootKeyDown}
      className={joinClass(
        'flex min-h-[520px] flex-col overflow-hidden bg-card text-foreground',
        framed && 'rounded-[var(--r-card,12px)] border border-border shadow-2xs',
        className,
      )}
    >
      {/* Hidden native file input for toolbar Upload button */}
      {onUploadFiles && (
        <input
          ref={fileInputRef}
          type="file"
          multiple
          tabIndex={-1}
          aria-hidden="true"
          onChange={handleFileInputChange}
          className="sr-only cursor-pointer"
        />
      )}

      {/* 1. Responsive Toolbar (single-row 48px on >=640px, clean 2-row wrap on <640px mobile) */}
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-x-2 gap-y-2 border-b border-border/80 bg-card px-3 py-2 sm:h-12 sm:flex-nowrap sm:px-4 sm:py-0">
        <div className="flex w-full min-w-0 items-center gap-1 sm:w-auto sm:flex-1">
          {/* Back / Forward directory history */}
          <div className="flex shrink-0 items-center gap-0.5">
            <button
              type="button"
              aria-label={ui.back}
              disabled={!canGoBack}
              onClick={handleGoBack}
              className="touch-target-44 inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-35"
            >
              <RiArrowLeftSLine className="size-4" aria-hidden="true" />
            </button>
            <button
              type="button"
              aria-label={ui.forward}
              disabled={!canGoForward}
              onClick={handleGoForward}
              className="touch-target-44 inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-35"
            >
              <RiArrowRightSLine className="size-4" aria-hidden="true" />
            </button>
          </div>

          <span aria-hidden="true" className="mx-0.5 hidden h-4 w-px shrink-0 bg-border sm:inline-block" />

          {/* Collapsible Drop-Target Breadcrumbs */}
          <nav
            data-slot="drive-breadcrumbs"
            aria-label={ui.root}
            className="flex min-w-0 flex-1 items-center gap-0.5 overflow-hidden"
          >
            {collapsedCrumbs.head.map((crumb, idx) => {
              const isLast =
                collapsedCrumbs.hidden.length === 0 &&
                collapsedCrumbs.tail.length === 0 &&
                idx === collapsedCrumbs.head.length - 1
              return (
                <Fragment key={crumb.id ?? '__root__'}>
                  {idx > 0 && (
                    <RiArrowRightSLine
                      className="size-3.5 shrink-0 text-muted-foreground/60"
                      aria-hidden="true"
                    />
                  )}
                  {renderBreadcrumbSegment(crumb, isLast)}
                </Fragment>
              )
            })}

            {collapsedCrumbs.hidden.length > 0 && (
              <>
                <RiArrowRightSLine
                  className="size-3.5 shrink-0 text-muted-foreground/60"
                  aria-hidden="true"
                />
                <DropdownMenu.Root>
                  <DropdownMenu.Trigger asChild>
                    <button
                      type="button"
                      aria-label={ui.hiddenPathMenu}
                      className="touch-target-44 inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                    >
                      <RiMoreFill className="size-3.5" aria-hidden="true" />
                    </button>
                  </DropdownMenu.Trigger>
                  <DropdownMenu.Portal>
                    <DropdownMenu.Content data-instant-open="true" align="start" sideOffset={4} className={MENU_CONTENT_CLASS}>
                      {collapsedCrumbs.hidden.map((crumb) => (
                        <DropdownMenu.Item
                          key={crumb.id ?? '__hidden_root__'}
                          className={MENU_ITEM_CLASS}
                          onSelect={() => navigateToFolder(crumb.id)}
                        >
                          <RiFolder3Fill
                            className="size-3.5 shrink-0 text-muted-foreground"
                            aria-hidden="true"
                          />
                          <span className="truncate">{crumb.label}</span>
                        </DropdownMenu.Item>
                      ))}
                    </DropdownMenu.Content>
                  </DropdownMenu.Portal>
                </DropdownMenu.Root>
              </>
            )}

            {collapsedCrumbs.tail.map((crumb, idx) => {
              const isLast = idx === collapsedCrumbs.tail.length - 1
              return (
                <Fragment key={crumb.id ?? `__tail_${idx}`}>
                  <RiArrowRightSLine
                    className="size-3.5 shrink-0 text-muted-foreground/60"
                    aria-hidden="true"
                  />
                  {renderBreadcrumbSegment(crumb, isLast)}
                </Fragment>
              )
            })}
          </nav>
        </div>

        {/* Right Toolbar Controls */}
        <div className="flex w-full shrink-0 items-center justify-between gap-1.5 sm:w-auto sm:justify-end">
          {searchable && (
            <SearchInputBar
              variant="lite"
              size="sm"
              mode={isMobile ? 'expandable' : 'bar'}
              width={isMobile ? undefined : 210}
              shortcut={false}
              value={searchState}
              onChange={setSearchState}
              onExpandSpotlight={(nextState) => {
                setSearchState(nextState)
                setSpotlightOpen(true)
              }}
              placeholder={ui.searchPlaceholder}
            />
          )}

          {onCreateFolder && (
            <Popover.Root open={newFolderOpen} onOpenChange={handleNewFolderOpenChange}>
              <Popover.Trigger asChild>
                <button
                  type="button"
                  data-slot="drive-new-folder-trigger"
                  aria-label={ui.newFolder}
                  className={joinClass(
                    'touch-target-44 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control,8px)] border px-2 text-xs font-medium transition-colors sm:px-2.5 disabled:cursor-not-allowed disabled:opacity-40',
                    newFolderOpen
                      ? 'border-primary/40 bg-primary/10 text-primary'
                      : 'border-border-control bg-card text-foreground hover:bg-accent',
                  )}
                >
                  <RiFolderAddLine
                    className={joinClass(
                      'size-3.5 shrink-0',
                      newFolderOpen ? 'text-primary' : 'text-muted-foreground',
                    )}
                    aria-hidden="true"
                  />
                  <span className="hidden lg:inline">{ui.newFolder}</span>
                </button>
              </Popover.Trigger>
              <Popover.Portal>
                <Popover.Content
                  data-slot="drive-new-folder-popover"
                  align="end"
                  sideOffset={8}
                  collisionPadding={12}
                  onOpenAutoFocus={(event) => {
                    event.preventDefault()
                    newFolderInputRef.current?.focus({ preventScroll: true })
                  }}
                  onEscapeKeyDown={(event) => {
                    if (newFolderSubmitting || isComposingKey(event)) event.preventDefault()
                  }}
                  onInteractOutside={(event) => {
                    if (newFolderSubmitting) event.preventDefault()
                  }}
                  className="console-popover-surface relative z-50 w-[268px] max-w-[calc(100vw-2rem)] rounded-[var(--r-popover,12px)] border border-border bg-popover p-3.5 text-popover-foreground shadow-lg outline-none"
                >
                  {renderPopoverArrow()}
                  <form
                    onSubmit={(event) => {
                      event.preventDefault()
                      void handleSubmitNewFolder()
                    }}
                    className="space-y-2.5"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                        <RiFolderAddLine className="size-3.5 text-primary" aria-hidden="true" />
                        <span>{ui.newFolder}</span>
                      </span>
                      <span className="max-w-[120px] truncate text-[11px] text-muted-foreground">
                        {currentFolderName}
                      </span>
                    </div>
                    <div className="space-y-1">
                      <input
                        ref={newFolderInputRef}
                        type="text"
                        spellCheck={false}
                        data-slot="drive-new-folder-input"
                        aria-label={ui.newFolder}
                        aria-invalid={newFolderError ? true : undefined}
                        value={newFolderDraft}
                        disabled={newFolderSubmitting}
                        placeholder={ui.newFolderPlaceholder}
                        onChange={(event) => handleNewFolderDraftChange(event.target.value)}
                        onKeyDown={(event) => {
                          if (event.key === 'Enter' && isComposingKey(event)) {
                            event.preventDefault()
                          }
                        }}
                        className={joinClass(
                          'h-8 w-full rounded-[var(--r-control,8px)] border bg-card px-2.5 text-xs text-foreground outline-none transition-colors placeholder:text-muted-foreground/75 focus-visible:ring-2 focus-visible:ring-focus-halo disabled:cursor-not-allowed disabled:opacity-50',
                          newFolderError
                            ? 'border-destructive focus-visible:border-destructive'
                            : 'border-border-control focus-visible:border-primary',
                        )}
                      />
                      {newFolderError && (
                        <p role="alert" className="text-[11px] text-destructive">
                          {newFolderError}
                        </p>
                      )}
                    </div>
                    <div className="flex items-center justify-end gap-1.5 pt-0.5">
                      <button
                        type="button"
                        disabled={newFolderSubmitting}
                        onClick={() => handleNewFolderOpenChange(false)}
                        className="inline-flex h-7 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] border border-border-control bg-card px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                      >
                        {ui.cancelAction}
                      </button>
                      <button
                        type="submit"
                        data-slot="drive-new-folder-submit"
                        disabled={newFolderSubmitting || newFolderDraft.trim().length === 0}
                        className="inline-flex h-7 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-40"
                      >
                        {ui.createAction}
                      </button>
                    </div>
                  </form>
                </Popover.Content>
              </Popover.Portal>
            </Popover.Root>
          )}

          {onUploadFiles && (
            <button
              type="button"
              aria-label={ui.upload}
              onClick={() => fileInputRef.current?.click()}
              className="touch-target-44 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control,8px)] bg-primary px-2 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90 sm:px-2.5 disabled:cursor-not-allowed disabled:opacity-40"
            >
              <RiUpload2Line className="size-3.5 shrink-0" aria-hidden="true" />
              <span className="hidden sm:inline">{ui.upload}</span>
            </button>
          )}

          {/* Sort Dropdown (desktop Grid only; List view sorts via table headers, mobile consolidates into More menu) */}
          {showToolbarSort && (
            <DropdownMenu.Root>
              <DropdownMenu.Trigger asChild>
                <button
                  type="button"
                  aria-label={ui.sortBy}
                  className="touch-target-44 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control,8px)] border border-border-control bg-card px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                >
                  {sortDir === 'asc' ? (
                    <RiSortAsc className="size-3.5 shrink-0" aria-hidden="true" />
                  ) : (
                    <RiSortDesc className="size-3.5 shrink-0" aria-hidden="true" />
                  )}
                  <span className="hidden xl:inline">{sortFieldLabels[sortBy]}</span>
                </button>
              </DropdownMenu.Trigger>
              <DropdownMenu.Portal>
                <DropdownMenu.Content data-instant-open="true" align="end" sideOffset={4} className={MENU_CONTENT_CLASS}>
                  {SORT_FIELD_ORDER.map((field) => (
                    <DropdownMenu.Item
                      key={field}
                      className={MENU_ITEM_CLASS}
                      onSelect={() => setSortBy(field)}
                    >
                      <span className="inline-flex size-3.5 shrink-0 items-center justify-center">
                        {sortBy === field && <RiCheckLine className="size-3.5 text-primary" aria-hidden="true" />}
                      </span>
                      <span>{sortFieldLabels[field]}</span>
                    </DropdownMenu.Item>
                  ))}
                  <DropdownMenu.Separator className="my-1 h-px bg-border" />
                  <DropdownMenu.Item className={MENU_ITEM_CLASS} onSelect={() => setSortDir('asc')}>
                    <span className="inline-flex size-3.5 shrink-0 items-center justify-center">
                      {sortDir === 'asc' && <RiCheckLine className="size-3.5 text-primary" aria-hidden="true" />}
                    </span>
                    <span>{ui.sortAscending}</span>
                  </DropdownMenu.Item>
                  <DropdownMenu.Item className={MENU_ITEM_CLASS} onSelect={() => setSortDir('desc')}>
                    <span className="inline-flex size-3.5 shrink-0 items-center justify-center">
                      {sortDir === 'desc' && <RiCheckLine className="size-3.5 text-primary" aria-hidden="true" />}
                    </span>
                    <span>{ui.sortDescending}</span>
                  </DropdownMenu.Item>
                </DropdownMenu.Content>
              </DropdownMenu.Portal>
            </DropdownMenu.Root>
          )}

          {/* Grid / List View Mode Toggle */}
          <div
            data-slot="drive-view-toggle"
            role="group"
            aria-label={ui.switchView}
            className="inline-flex h-8 shrink-0 items-center rounded-[var(--r-control,8px)] border border-border-control bg-muted/50 p-0.5"
          >
            <button
              type="button"
              aria-label={ui.gridView}
              aria-pressed={resolvedViewMode === 'grid'}
              onClick={() => handleSetViewMode('grid')}
              className={joinClass(
                'touch-target-44 inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[max(4px,calc(var(--r-control,8px)-3px))] transition-colors disabled:cursor-not-allowed disabled:opacity-40',
                resolvedViewMode === 'grid'
                  ? 'bg-card text-foreground shadow-2xs'
                  : 'text-muted-foreground hover:text-foreground',
              )}
            >
              <RiLayoutGridLine className="size-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              aria-label={ui.listView}
              aria-pressed={resolvedViewMode === 'list'}
              onClick={() => handleSetViewMode('list')}
              className={joinClass(
                'touch-target-44 inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[max(4px,calc(var(--r-control,8px)-3px))] transition-colors disabled:cursor-not-allowed disabled:opacity-40',
                resolvedViewMode === 'list'
                  ? 'bg-card text-foreground shadow-2xs'
                  : 'text-muted-foreground hover:text-foreground',
              )}
            >
              <RiListUnordered className="size-3.5" aria-hidden="true" />
            </button>
          </div>

          {/* Desktop Inspector Toggle; Mobile consolidates Select / Sort / Inspector into compact More menu */}
          {!isMobile ? (
            <button
              ref={inspectorToggleRef}
              type="button"
              data-slot="drive-inspector-toggle"
              aria-label={ui.inspector}
              aria-pressed={inspectorOpen}
              onClick={() => setInspectorOpen((prev) => !prev)}
              className={joinClass(
                'touch-target-44 inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] border transition-colors disabled:cursor-not-allowed disabled:opacity-40',
                inspectorOpen
                  ? 'border-primary/40 bg-primary/10 text-primary'
                  : 'border-border-control bg-card text-muted-foreground hover:bg-accent hover:text-foreground',
              )}
            >
              <RiInformationLine className="size-4" aria-hidden="true" />
            </button>
          ) : (
            <DropdownMenu.Root>
              <DropdownMenu.Trigger asChild>
                <button
                  ref={inspectorToggleRef}
                  type="button"
                  data-slot="drive-mobile-more-trigger"
                  aria-label={ui.moreToolbarActions}
                  className="touch-target-44 inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] border border-border-control bg-card text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <RiMore2Fill className="size-4" aria-hidden="true" />
                </button>
              </DropdownMenu.Trigger>
              <DropdownMenu.Portal>
                <DropdownMenu.Content data-instant-open="true" align="end" sideOffset={4} className={MENU_CONTENT_CLASS}>
                  <DropdownMenu.Item
                    className={MENU_ITEM_CLASS}
                    onSelect={() => {
                      setMobileSelectMode((prev) => {
                        if (prev) clearSelection()
                        return !prev
                      })
                    }}
                  >
                    <RiCheckLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                    <span>{mobileSelectMode ? ui.doneSelecting : ui.selectMode}</span>
                  </DropdownMenu.Item>
                  <DropdownMenu.Item
                    className={MENU_ITEM_CLASS}
                    onSelect={() => setInspectorOpen((prev) => !prev)}
                  >
                    <RiInformationLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                    <span>{ui.inspector}</span>
                  </DropdownMenu.Item>
                  <DropdownMenu.Separator className="my-1 h-px bg-border" />
                  {SORT_FIELD_ORDER.map((field) => (
                    <DropdownMenu.Item
                      key={field}
                      className={MENU_ITEM_CLASS}
                      onSelect={() => setSortBy(field)}
                    >
                      <span className="inline-flex size-3.5 shrink-0 items-center justify-center">
                        {sortBy === field && <RiCheckLine className="size-3.5 text-primary" aria-hidden="true" />}
                      </span>
                      <span>{sortFieldLabels[field]}</span>
                    </DropdownMenu.Item>
                  ))}
                  <DropdownMenu.Separator className="my-1 h-px bg-border" />
                  <DropdownMenu.Item
                    className={MENU_ITEM_CLASS}
                    onSelect={() => setSortDir((prev) => (prev === 'asc' ? 'desc' : 'asc'))}
                  >
                    {sortDir === 'asc' ? (
                      <RiSortAsc className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                    ) : (
                      <RiSortDesc className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                    )}
                    <span>{sortDir === 'asc' ? ui.sortDescending : ui.sortAscending}</span>
                  </DropdownMenu.Item>
                </DropdownMenu.Content>
              </DropdownMenu.Portal>
            </DropdownMenu.Root>
          )}
        </div>
      </header>

      {/* 2. Slim Secondary Category Strip powered by AdaptiveTabSwitch (segmented keeps brand CTA singular & contrast AA+) */}
      {categoryCounts.all > 0 && categoryTabItems.length > 1 && (
        <div className="shrink-0 border-b border-border/60 bg-background/40 px-3 py-1.5 sm:px-4">
          <AdaptiveTabSwitch
            variant="segmented"
            size="sm"
            align="start"
            value={category}
            onChange={(nextCat) => {
              setCategory(nextCat)
              setLiveAnnouncement(
                nextCat === 'all'
                  ? `${ui.allCategory} ${categoryCounts.all}`
                  : `${categoryLabels[nextCat]} ${categoryCounts[nextCat]}`,
              )
            }}
            items={categoryTabItems}
            label={ui.categoryFilterLabel}
          />
        </div>
      )}

      {/* 3. Main Workspace Split: File Canvas + Non-Blocking Docked Desktop Inspector */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <ContextMenu.Root>
          <ContextMenu.Trigger asChild>
            <div
              ref={canvasRef}
              tabIndex={0}
              onKeyDown={handleCanvasKeyDown}
              onPointerDown={handleCanvasPointerDown}
              onDragEnter={handleCanvasDragEnter}
              onDragOver={handleCanvasDragOver}
              onDragLeave={handleCanvasDragLeave}
              onDrop={handleCanvasDrop}
              className={joinClass(
                '@container relative min-w-0 flex-1 overflow-y-auto overscroll-contain outline-none select-none',
                resolvedViewMode === 'list' ? 'bg-card' : 'bg-background/30',
              )}
            >
              {/* External OS File Upload Dropzone */}
              {isExternalDragOver && onUploadFiles && (
                <div
                  data-slot="drive-upload-dropzone"
                  className="pointer-events-none absolute inset-3 z-40 flex flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed border-primary bg-primary/8 backdrop-blur-xs"
                >
                  <div className="flex size-12 items-center justify-center rounded-2xl bg-primary/15 text-primary">
                    <RiUploadCloud2Line className="size-6" aria-hidden="true" />
                  </div>
                  <p className="text-sm font-semibold text-foreground">
                    {ui.dropToUpload(currentFolderName)}
                  </p>
                </div>
              )}

              <div
                ref={canvasContentRef}
                data-slot="drive-canvas-content"
                className={joinClass(
                  'relative flex min-h-full flex-col',
                  resolvedViewMode === 'list' ? 'p-0 pb-10' : 'p-3 sm:p-4',
                )}
              >
                {/* Marquee Lasso Rectangle */}
                {marqueeBox && (
                  <div
                    data-slot="drive-marquee"
                    aria-hidden="true"
                    style={{
                      left: `${marqueeBox.left}px`,
                      top: `${marqueeBox.top}px`,
                      width: `${marqueeBox.width}px`,
                      height: `${marqueeBox.height}px`,
                    }}
                    className="pointer-events-none absolute z-30 rounded-xs border border-primary bg-primary/10"
                  />
                )}

                {totalItems === 0 ? (
                  <div className="flex flex-1 flex-col items-center justify-center gap-3 py-16 text-center">
                    <div className="flex size-12 items-center justify-center rounded-2xl border border-border bg-card text-muted-foreground shadow-2xs">
                      <RiFolderOpenLine className="size-6" aria-hidden="true" />
                    </div>
                    <div className="space-y-1">
                      <p className="text-sm font-medium text-foreground">
                        {hasActiveFilter ? ui.emptyFiltered : ui.emptyFolder}
                      </p>
                    </div>
                    {hasActiveFilter && (
                      <button
                        type="button"
                        onClick={resetFilters}
                        className="inline-flex h-8 cursor-pointer items-center rounded-[var(--r-control,8px)] border border-border-control bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40"
                      >
                        {ui.resetFilters}
                      </button>
                    )}
                  </div>
                ) : resolvedViewMode === 'grid' ? (
                  <div className="space-y-5">
                    {/* Pinned Compact 48px Horizontal Folder Cards */}
                    {visibleFolders.length > 0 && (
                      <section
                        data-slot="drive-folders-section"
                        aria-label={ui.foldersHeading}
                        className="space-y-2"
                      >
                        <div className="flex items-center justify-between">
                          <h2 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                            {ui.foldersHeading}
                            <span className="ml-1.5 font-mono tabular-nums opacity-75">
                              {queried.folders.length}
                            </span>
                          </h2>
                        </div>
                        <div className="grid grid-cols-1 gap-2 @[440px]:grid-cols-2 @[740px]:grid-cols-3 @[1060px]:grid-cols-4">
                          {visibleFolders.map((folder) => {
                            const isSelected = selectedSet.has(folder.id)
                            const isRenaming = activeRenamingId === folder.id
                            const isRoving = rovingFocusId === folder.id
                            const isDropTarget = activeDropTargetId === getDropKey(folder.id)

                            return (
                              <EntryContextMenu
                                key={folder.id}
                                entry={folder}
                                labels={actionLabels}
                                onOpen={handleOpenEntry}
                                onQuickLook={openQuickLook}
                                onInspect={handleInspectEntry}
                                onDownload={onDownload}
                                onStartRename={onRename ? handleStartRename : undefined}
                                onShare={onShare}
                                onDelete={onDelete ? requestDeleteEntries : undefined}
                                onContextOpen={handleEntryContextOpen}
                              >
                                <div
                                  ref={(node) => registerItemNode(folder.id, node)}
                                  role="button"
                                  tabIndex={isRoving ? 0 : -1}
                                  data-drive-item={folder.id}
                                  data-selected={isSelected ? 'true' : 'false'}
                                  data-drop-target={isDropTarget ? 'true' : undefined}
                                  draggable={
                                    Boolean(onMove) &&
                                    !isMobile &&
                                    !isRenaming &&
                                    !isReadonlyEntry(folder)
                                  }
                                  onClick={(e) => handleEntryClick(folder, e)}
                                  onDoubleClick={(e) => handleEntryDoubleClick(folder, e)}
                                  onContextMenu={(e) => e.stopPropagation()}
                                  onDragStart={(e) => handleEntryDragStart(folder, e)}
                                  onDragEnd={handleEntryDragEnd}
                                  onDragEnter={(e) => handleTargetDragEnter(folder.id, e)}
                                  onDragOver={(e) => handleTargetDragOver(folder.id, e)}
                                  onDragLeave={(e) => handleTargetDragLeave(folder.id, e)}
                                  onDrop={(e) => handleTargetDrop(folder.id, e)}
                                  className={joinClass(
                                    'group relative flex h-12 cursor-pointer items-center gap-2.5 rounded-[var(--r-control,10px)] border px-3 outline-none transition-[color,background-color,border-color,box-shadow] focus-visible:ring-2 focus-visible:ring-focus-halo',
                                    isDropTarget
                                      ? 'border-primary bg-primary/8 ring-2 ring-focus-halo'
                                      : isSelected || isRenaming
                                        ? 'border-primary/70 bg-primary/6 ring-1 ring-primary/25 shadow-2xs'
                                        : 'border-border/75 bg-card shadow-2xs hover:border-border-control hover:bg-accent/35 hover:shadow-xs',
                                  )}
                                >
                                  {isMobile && mobileSelectMode && (
                                    <span
                                      aria-hidden="true"
                                      className={joinClass(
                                        'inline-flex size-4 shrink-0 items-center justify-center rounded-full border transition-colors',
                                        isSelected
                                          ? 'border-primary bg-primary text-primary-foreground'
                                          : 'border-border-control bg-background',
                                      )}
                                    >
                                      {isSelected && <RiCheckLine className="size-3" />}
                                    </span>
                                  )}

                                  <RiFolder3Fill
                                    className={joinClass(
                                      'size-5 shrink-0',
                                      FOLDER_ICON_TONE[folder.scope ?? 'private'],
                                    )}
                                    aria-hidden="true"
                                  />

                                  <div className="flex min-w-0 flex-1 items-center gap-1.5">
                                    <span className="truncate text-[13px] font-medium text-foreground">
                                      {folder.name}
                                    </span>
                                    {getSubtleScopeIcon(
                                      folder.scope,
                                      folder.scope ? scopeLabels[folder.scope] : undefined,
                                    )}
                                  </div>

                                  <span
                                    className={joinClass(
                                      HOVER_REVEAL_ACTION_CLASS,
                                      'shrink-0',
                                    )}
                                  >
                                    <EntryOverflowDropdown
                                      entry={folder}
                                      triggerLabel={`${ui.moreActions}: ${folder.name}`}
                                      triggerTabIndex={isRoving ? 0 : -1}
                                      labels={actionLabels}
                                      onOpen={handleOpenEntry}
                                      onQuickLook={openQuickLook}
                                      onInspect={handleInspectEntry}
                                      onDownload={onDownload}
                                      onStartRename={onRename ? handleStartRename : undefined}
                                      onShare={onShare}
                                      onDelete={onDelete ? requestDeleteEntries : undefined}
                                    />
                                  </span>
                                </div>
                              </EntryContextMenu>
                            )
                          })}
                        </div>
                      </section>
                    )}

                    {/* Thumbnail File Cards */}
                    {visibleFiles.length > 0 && (
                      <section
                        data-slot="drive-files-section"
                        aria-label={ui.filesHeading}
                        className="space-y-2"
                      >
                        <div className="flex items-center justify-between">
                          <h2 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                            {ui.filesHeading}
                            <span className="ml-1.5 font-mono tabular-nums opacity-75">
                              {queried.files.length}
                            </span>
                          </h2>
                        </div>
                        <div
                          data-slot="drive-files-grid"
                          data-density={resolvedGridDensity}
                          className={
                            resolvedGridDensity === 'compact'
                              ? 'grid grid-cols-2 gap-2.5 @[340px]:grid-cols-3 @[500px]:grid-cols-4 @[660px]:grid-cols-5 @[820px]:grid-cols-6 @[1000px]:grid-cols-7 @[1160px]:grid-cols-8'
                              : 'grid grid-cols-1 gap-3 @[400px]:grid-cols-2 @[640px]:grid-cols-3 @[920px]:grid-cols-4'
                          }
                        >
                          {visibleFiles.map((file) => {
                            const isSelected = selectedSet.has(file.id)
                            const isRenaming = activeRenamingId === file.id
                            const isRoving = rovingFocusId === file.id
                            const cat = file.category ?? 'other'
                            const isCompactCard = resolvedGridDensity === 'compact'

                            return (
                              <EntryContextMenu
                                key={file.id}
                                entry={file}
                                labels={actionLabels}
                                onOpen={handleOpenEntry}
                                onQuickLook={openQuickLook}
                                onInspect={handleInspectEntry}
                                onDownload={onDownload}
                                onStartRename={onRename ? handleStartRename : undefined}
                                onShare={onShare}
                                onDelete={onDelete ? requestDeleteEntries : undefined}
                                onContextOpen={handleEntryContextOpen}
                              >
                                <div
                                  ref={(node) => registerItemNode(file.id, node)}
                                  role="button"
                                  tabIndex={isRoving ? 0 : -1}
                                  data-drive-item={file.id}
                                  data-selected={isSelected ? 'true' : 'false'}
                                  data-density={resolvedGridDensity}
                                  draggable={
                                    Boolean(onMove) &&
                                    !isMobile &&
                                    !isRenaming &&
                                    !isReadonlyEntry(file)
                                  }
                                  onClick={(e) => handleEntryClick(file, e)}
                                  onDoubleClick={(e) => handleEntryDoubleClick(file, e)}
                                  onContextMenu={(e) => e.stopPropagation()}
                                  onDragStart={(e) => handleEntryDragStart(file, e)}
                                  onDragEnd={handleEntryDragEnd}
                                  className={joinClass(
                                    'group relative flex cursor-pointer flex-col border outline-none transition-[color,background-color,border-color,box-shadow] focus-visible:ring-2 focus-visible:ring-focus-halo',
                                    isCompactCard
                                      ? 'h-[140px] rounded-[var(--r-card,12px)]'
                                      : 'h-[184px] rounded-[var(--r-card,14px)]',
                                    isSelected || isRenaming
                                      ? 'border-primary/75 bg-card ring-2 ring-primary/20 shadow-xs'
                                      : 'border-border/75 bg-card shadow-2xs hover:border-border-control hover:shadow-sm',
                                  )}
                                >
                                  {/* Full-Bleed Visual Stage (clipped cleanly to card radius without clipping header touch targets) */}
                                  <div className="absolute inset-0 overflow-hidden rounded-[inherit]">
                                    {renderFilePreviewSurface(file, 'grid', categoryLabels[cat], {
                                      density: resolvedGridDensity,
                                      iconVariant: fileIconVariant,
                                      iconTone: fileIconTone,
                                    })}
                                  </div>

                                  {/* Top Card Header Bar: Left [Scope + Media Duration] · Right [Size + Overflow Menu] */}
                                  <div
                                    data-slot="drive-file-card-header"
                                    data-meta-visibility={cardMetaVisibility}
                                    className="pointer-events-none absolute inset-x-1.5 top-1.5 z-20 flex items-center justify-between gap-0.5"
                                  >
                                    <div className="flex min-w-0 items-center gap-0.5">
                                      {isMobile && mobileSelectMode && (
                                        <span
                                          aria-hidden="true"
                                          className={joinClass(
                                            'inline-flex size-4.5 shrink-0 items-center justify-center rounded-full border shadow-xs transition-colors',
                                            isSelected
                                              ? 'border-primary bg-primary text-primary-foreground'
                                              : 'border-border-control bg-card/90 backdrop-blur-xs',
                                          )}
                                        >
                                          {isSelected && <RiCheckLine className="size-3" />}
                                        </span>
                                      )}
                                      <div
                                        data-slot="drive-file-card-meta-left"
                                        className={joinClass(
                                          'flex min-w-0 items-center gap-0.5',
                                          cardMetaVisibility === 'hover' && HOVER_REVEAL_ACTION_CLASS,
                                        )}
                                      >
                                        {file.scope && file.scope !== 'private' && (
                                          <span className="inline-flex size-5 shrink-0 items-center justify-center rounded-full border border-border/80 bg-secondary/90 shadow-2xs backdrop-blur-md">
                                            {getSubtleScopeIcon(
                                              file.scope,
                                              scopeLabels[file.scope],
                                            )}
                                          </span>
                                        )}
                                        {file.duration && (
                                          <span className="inline-flex h-5 shrink-0 items-center rounded-full border border-border/80 bg-secondary/90 px-1.5 font-mono text-[11px] leading-none font-medium tabular-nums text-foreground/90 shadow-2xs backdrop-blur-md">
                                            {file.duration}
                                          </span>
                                        )}
                                      </div>
                                    </div>

                                    <div className="pointer-events-auto flex shrink-0 items-center gap-0.5">
                                      <span
                                        data-slot="drive-file-card-size"
                                        className={joinClass(
                                          'pointer-events-none inline-flex h-5 shrink-0 items-center rounded-full border border-border/80 bg-secondary/90 px-1.5 font-mono text-[11px] leading-none font-medium tabular-nums text-foreground/85 shadow-2xs backdrop-blur-md',
                                          cardMetaVisibility === 'hover' && HOVER_REVEAL_ACTION_CLASS,
                                        )}
                                      >
                                        {formatDriveBytes(file.sizeBytes)}
                                      </span>
                                      <span
                                        className={joinClass(
                                          HOVER_REVEAL_ACTION_CLASS,
                                          'inline-flex shrink-0',
                                        )}
                                      >
                                        <EntryOverflowDropdown
                                          entry={file}
                                          triggerLabel={`${ui.moreActions}: ${file.name}`}
                                          triggerTabIndex={isRoving ? 0 : -1}
                                          triggerClassName="size-5 border border-border/80 bg-secondary/90 text-foreground/80 shadow-2xs backdrop-blur-md hover:border-border-control hover:bg-card hover:text-foreground hover:shadow-xs data-[state=open]:border-primary/45 data-[state=open]:bg-card data-[state=open]:text-primary"
                                          labels={actionLabels}
                                          onOpen={handleOpenEntry}
                                          onQuickLook={openQuickLook}
                                          onInspect={handleInspectEntry}
                                          onDownload={onDownload}
                                          onStartRename={onRename ? handleStartRename : undefined}
                                          onShare={onShare}
                                          onDelete={onDelete ? requestDeleteEntries : undefined}
                                        />
                                      </span>
                                    </div>
                                  </div>

                                  {/* Pure Translucent Floating Filename Footer (Zero Card-in-Card Box) */}
                                  <div
                                    data-slot="drive-file-card-footer"
                                    className={joinClass(
                                      'absolute inset-x-0 bottom-0 z-10 overflow-hidden rounded-b-[inherit] bg-gradient-to-t backdrop-blur-[2px] transition-colors',
                                      isCompactCard
                                        ? 'px-2.5 pt-3.5 pb-2 text-center'
                                        : 'px-3 pt-4 pb-2.5 text-center',
                                      isSelected || isRenaming
                                        ? 'from-card/95 via-card/78 to-transparent'
                                        : 'from-card/90 via-card/65 to-transparent',
                                    )}
                                  >
                                    <span
                                      className={joinClass(
                                        'block truncate leading-snug font-medium text-foreground',
                                        isCompactCard ? 'text-[11.5px]' : 'text-[12.5px]',
                                      )}
                                    >
                                      {file.name}
                                    </span>
                                  </div>
                                </div>
                              </EntryContextMenu>
                            )
                          })}
                        </div>
                      </section>
                    )}
                  </div>
                ) : (
                  /* Full-Bleed Flush High-Density List View (Finder / Linear style: zero nested card box, flush sticky thead) */
                  <>
                    <section
                      data-slot="drive-files-section"
                      aria-label={ui.filesHeading}
                      className="w-full"
                    >
                      <table
                        role="grid"
                        aria-multiselectable="true"
                        className="w-full border-collapse text-left text-xs"
                      >
                        <thead className="sticky top-0 z-10 border-b border-border/80 bg-muted/85 text-[11px] font-medium text-muted-foreground backdrop-blur-xs">
                          <tr>
                            <th
                              scope="col"
                              aria-sort={
                                sortBy === 'name'
                                  ? sortDir === 'asc'
                                    ? 'ascending'
                                    : 'descending'
                                  : 'none'
                              }
                              className="h-9 pl-3 pr-2 font-medium sm:pl-4"
                            >
                              <button
                                type="button"
                                onClick={() => handleSortHeaderClick('name')}
                                className="inline-flex h-9 w-full cursor-pointer items-center gap-1 text-left font-medium text-muted-foreground transition-colors hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                              >
                                <span>{ui.columns.name}</span>
                                {sortBy === 'name' &&
                                  (sortDir === 'asc' ? (
                                    <RiSortAsc className="size-3 text-primary" aria-hidden="true" />
                                  ) : (
                                    <RiSortDesc className="size-3 text-primary" aria-hidden="true" />
                                  ))}
                              </button>
                            </th>
                            <th
                              scope="col"
                              aria-sort={
                                sortBy === 'size'
                                  ? sortDir === 'asc'
                                    ? 'ascending'
                                    : 'descending'
                                  : 'none'
                              }
                              className="hidden h-9 w-28 px-3 text-right font-medium sm:table-cell"
                            >
                              <button
                                type="button"
                                onClick={() => handleSortHeaderClick('size')}
                                className="ml-auto inline-flex h-9 cursor-pointer items-center justify-end gap-1 font-medium text-muted-foreground transition-colors hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                              >
                                <span>{ui.columns.size}</span>
                                {sortBy === 'size' &&
                                  (sortDir === 'asc' ? (
                                    <RiSortAsc className="size-3 text-primary" aria-hidden="true" />
                                  ) : (
                                    <RiSortDesc className="size-3 text-primary" aria-hidden="true" />
                                  ))}
                              </button>
                            </th>
                            <th
                              scope="col"
                              aria-sort={
                                sortBy === 'updatedAt'
                                  ? sortDir === 'asc'
                                    ? 'ascending'
                                    : 'descending'
                                  : 'none'
                              }
                              className="hidden h-9 w-40 px-3 text-right font-medium md:table-cell"
                            >
                              <button
                                type="button"
                                onClick={() => handleSortHeaderClick('updatedAt')}
                                className="ml-auto inline-flex h-9 cursor-pointer items-center justify-end gap-1 font-medium text-muted-foreground transition-colors hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                              >
                                <span>{ui.columns.updated}</span>
                                {sortBy === 'updatedAt' &&
                                  (sortDir === 'asc' ? (
                                    <RiSortAsc className="size-3 text-primary" aria-hidden="true" />
                                  ) : (
                                    <RiSortDesc className="size-3 text-primary" aria-hidden="true" />
                                  ))}
                              </button>
                            </th>
                            <th scope="col" className="h-9 w-10 pr-2 pl-1 text-right font-medium sm:pr-3">
                              <span className="sr-only">{ui.columns.actions}</span>
                            </th>
                          </tr>
                        </thead>
                        <tbody className="divide-y divide-border/60">
                          {visibleOrderedEntries.map((entry) => {
                            const isFolder = entry.kind === 'folder'
                            const isSelected = selectedSet.has(entry.id)
                            const isRenaming = activeRenamingId === entry.id
                            const isRoving = rovingFocusId === entry.id
                            const isDropTarget =
                              isFolder && activeDropTargetId === getDropKey(entry.id)
                            const childCount =
                              entry.itemCount ?? folderChildCountMap.get(entry.id) ?? 0
                            const compactSizeLabel = isFolder
                              ? ui.itemCount(childCount)
                              : formatDriveBytes(entry.sizeBytes)

                            return (
                              <EntryContextMenu
                                key={entry.id}
                                entry={entry}
                                labels={actionLabels}
                                onOpen={handleOpenEntry}
                                onQuickLook={openQuickLook}
                                onInspect={handleInspectEntry}
                                onDownload={onDownload}
                                onStartRename={onRename ? handleStartRename : undefined}
                                onShare={onShare}
                                onDelete={onDelete ? requestDeleteEntries : undefined}
                                onContextOpen={handleEntryContextOpen}
                              >
                                <tr
                                  ref={(node) => registerItemNode(entry.id, node)}
                                  tabIndex={isRoving ? 0 : -1}
                                  aria-selected={isSelected}
                                  data-drive-item={entry.id}
                                  data-selected={isSelected ? 'true' : 'false'}
                                  data-drop-target={isDropTarget ? 'true' : undefined}
                                  draggable={
                                    Boolean(onMove) &&
                                    !isMobile &&
                                    !isRenaming &&
                                    !isReadonlyEntry(entry)
                                  }
                                  onClick={(e) => handleEntryClick(entry, e)}
                                  onDoubleClick={(e) => handleEntryDoubleClick(entry, e)}
                                  onContextMenu={(e) => e.stopPropagation()}
                                  onDragStart={(e) => handleEntryDragStart(entry, e)}
                                  onDragEnd={handleEntryDragEnd}
                                  onDragEnter={
                                    isFolder ? (e) => handleTargetDragEnter(entry.id, e) : undefined
                                  }
                                  onDragOver={
                                    isFolder ? (e) => handleTargetDragOver(entry.id, e) : undefined
                                  }
                                  onDragLeave={
                                    isFolder ? (e) => handleTargetDragLeave(entry.id, e) : undefined
                                  }
                                  onDrop={
                                    isFolder ? (e) => handleTargetDrop(entry.id, e) : undefined
                                  }
                                  className={joinClass(
                                    'group cursor-pointer outline-none transition-colors focus-visible:bg-primary/10',
                                    isDropTarget
                                      ? 'bg-primary/10 ring-2 ring-inset ring-focus-halo'
                                      : isSelected || isRenaming
                                        ? 'bg-primary/8'
                                        : 'hover:bg-accent/40',
                                  )}
                                >
                                  <td className="max-w-0 py-2 pl-3 pr-2 sm:py-2 sm:pl-4">
                                    <div className="flex min-w-0 items-center gap-2.5">
                                      {isMobile && mobileSelectMode && (
                                        <span
                                          aria-hidden="true"
                                          className={joinClass(
                                            'inline-flex size-4 shrink-0 items-center justify-center rounded-full border transition-colors',
                                            isSelected
                                              ? 'border-primary bg-primary text-primary-foreground'
                                              : 'border-border-control bg-background',
                                          )}
                                        >
                                          {isSelected && <RiCheckLine className="size-3" />}
                                        </span>
                                      )}
                                      <span className="flex size-6 shrink-0 items-center justify-center overflow-hidden rounded-xs">
                                        {isFolder ? (
                                          <RiFolder3Fill
                                            className={joinClass(
                                              'size-4.5',
                                              FOLDER_ICON_TONE[entry.scope ?? 'private'],
                                            )}
                                            aria-hidden="true"
                                          />
                                        ) : entry.renderThumbnail ? (
                                          entry.renderThumbnail('list')
                                        ) : (
                                          <FileTypeIcon
                                            name={entry.name}
                                            mimeType={entry.mimeType}
                                            category={entry.category}
                                            variant={fileIconVariant}
                                            tone={fileIconTone}
                                            size={22}
                                          />
                                        )}
                                      </span>

                                      <div className="min-w-0 flex-1">
                                        <div className="flex min-w-0 items-center gap-1.5">
                                          <span className="truncate font-medium text-foreground">
                                            {entry.name}
                                          </span>
                                          {getSubtleScopeIcon(
                                            entry.scope,
                                            entry.scope ? scopeLabels[entry.scope] : undefined,
                                          )}
                                        </div>
                                        <span className="mt-0.5 block truncate font-mono text-[11px] tabular-nums text-muted-foreground sm:hidden">
                                          {compactSizeLabel} · {entry.updatedAt}
                                        </span>
                                      </div>
                                    </div>
                                  </td>

                                  <td className="hidden px-3 py-2 text-right font-mono text-[11.5px] whitespace-nowrap tabular-nums text-muted-foreground sm:table-cell">
                                    {compactSizeLabel}
                                  </td>

                                  <td className="hidden px-3 py-2 text-right font-mono text-[11.5px] whitespace-nowrap tabular-nums text-muted-foreground md:table-cell">
                                    {entry.updatedAt}
                                  </td>

                                  <td className="py-2 pr-2 pl-1 text-right sm:pr-3">
                                    <span
                                      className={joinClass('inline-flex', HOVER_REVEAL_ACTION_CLASS)}
                                    >
                                      <EntryOverflowDropdown
                                        entry={entry}
                                        triggerLabel={`${ui.moreActions}: ${entry.name}`}
                                        triggerTabIndex={isRoving ? 0 : -1}
                                        labels={actionLabels}
                                        onOpen={handleOpenEntry}
                                        onQuickLook={openQuickLook}
                                        onInspect={handleInspectEntry}
                                        onDownload={onDownload}
                                        onStartRename={onRename ? handleStartRename : undefined}
                                        onShare={onShare}
                                        onDelete={onDelete ? requestDeleteEntries : undefined}
                                      />
                                    </span>
                                  </td>
                                </tr>
                              </EntryContextMenu>
                            )
                          })}
                        </tbody>
                      </table>
                    </section>
                    {listBottomFade && (
                      <div
                        aria-hidden="true"
                        data-slot="drive-list-bottom-fade"
                        className="pointer-events-none sticky inset-x-0 bottom-0 z-10 -mt-7 h-7 bg-gradient-to-t from-card via-card/85 to-transparent"
                      />
                    )}
                  </>
                )}

                {/* Lazy Pagination Sentinel + Accessible Load More Fallback */}
                {remainingCount > 0 && (
                  <div
                    ref={sentinelRef}
                    data-slot="drive-sentinel"
                    className="flex justify-center pt-5 pb-2"
                  >
                    <button
                      type="button"
                      onClick={() => setVisibleCount((prev) => prev + pageSize)}
                      className="inline-flex h-8 cursor-pointer items-center rounded-[var(--r-control,8px)] border border-border-control bg-card px-3 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                    >
                      {ui.loadMore(remainingCount)}
                    </button>
                  </div>
                )}

                {/* Floating Multi-Select Action Bar */}
                {showFloatingBar && (
                  <div
                    data-slot="drive-selection-bar"
                    className="pointer-events-none sticky bottom-3 z-20 mt-auto flex justify-center pt-4"
                  >
                    <div
                      onClick={(e) => e.stopPropagation()}
                      className="pointer-events-auto inline-flex items-center gap-1.5 rounded-full border border-border bg-popover/95 px-3 py-1.5 text-xs text-popover-foreground shadow-lg backdrop-blur-md"
                    >
                      <span className="px-1 font-medium tabular-nums">
                        {ui.selectedCount(selectedEntries.length)}
                      </span>
                      <span className="hidden font-mono text-[11px] tabular-nums text-muted-foreground sm:inline">
                        · {formatDriveBytes(selectedTotalBytes)}
                      </span>
                      <span aria-hidden="true" className="mx-1 h-3.5 w-px bg-border" />
                      {onDownload && (
                        <button
                          type="button"
                          onClick={() => onDownload(selectedEntries)}
                          className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40"
                        >
                          <RiDownload2Line className="size-3.5" aria-hidden="true" />
                          <span>{ui.download}</span>
                        </button>
                      )}
                      {onShare && (
                        <button
                          type="button"
                          onClick={() => onShare(selectedEntries)}
                          className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40"
                        >
                          <RiShareForwardLine className="size-3.5" aria-hidden="true" />
                          <span className="hidden sm:inline">{ui.share}</span>
                        </button>
                      )}
                      {onDelete && (
                        <button
                          type="button"
                          disabled={selectedEntries.every((item) => isReadonlyEntry(item))}
                          onClick={() => requestDeleteEntries(selectedEntries)}
                          className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full px-2.5 text-xs font-medium text-destructive transition-colors hover:bg-destructive/10 disabled:cursor-not-allowed disabled:opacity-40"
                        >
                          <RiDeleteBinLine className="size-3.5" aria-hidden="true" />
                          <span>{ui.delete}</span>
                        </button>
                      )}
                      <button
                        type="button"
                        aria-label={ui.clearSelection}
                        onClick={clearSelection}
                        className="inline-flex size-7 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                      >
                        <RiCloseLine className="size-3.5" aria-hidden="true" />
                      </button>
                    </div>
                  </div>
                )}
              </div>
            </div>
          </ContextMenu.Trigger>

          {/* Empty Canvas Directory ContextMenu */}
          <ContextMenu.Portal>
            <ContextMenu.Content data-instant-open="true" className={MENU_CONTENT_CLASS}>
              {onCreateFolder && (
                <ContextMenu.Item
                  className={MENU_ITEM_CLASS}
                  onSelect={() => {
                    requestAnimationFrame(() => handleNewFolderOpenChange(true))
                  }}
                >
                  <RiFolderAddLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span>{ui.newFolder}</span>
                </ContextMenu.Item>
              )}
              {onUploadFiles && (
                <ContextMenu.Item
                  className={MENU_ITEM_CLASS}
                  onSelect={() => fileInputRef.current?.click()}
                >
                  <RiUpload2Line className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span>{ui.upload}</span>
                </ContextMenu.Item>
              )}
              {(onCreateFolder || onUploadFiles) && (
                <ContextMenu.Separator className="my-1 h-px bg-border" />
              )}
              <ContextMenu.Item
                className={MENU_ITEM_CLASS}
                disabled={visibleOrderedIds.length === 0}
                onSelect={selectAllVisible}
              >
                <RiCheckLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>{ui.selectAll}</span>
              </ContextMenu.Item>
              <ContextMenu.Item
                className={MENU_ITEM_CLASS}
                onSelect={() => handleSetViewMode(resolvedViewMode === 'grid' ? 'list' : 'grid')}
              >
                {resolvedViewMode === 'grid' ? (
                  <RiListUnordered className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                ) : (
                  <RiLayoutGridLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                )}
                <span>{resolvedViewMode === 'grid' ? ui.listView : ui.gridView}</span>
              </ContextMenu.Item>
              <ContextMenu.Item
                className={MENU_ITEM_CLASS}
                onSelect={() => setInspectorOpen((prev) => !prev)}
              >
                <RiInformationLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>{ui.inspector}</span>
              </ContextMenu.Item>
            </ContextMenu.Content>
          </ContextMenu.Portal>
        </ContextMenu.Root>

        {/* Desktop Non-Blocking Docked Right Inspector (>= 1024px) */}
        {inspectorOpen && !isTabletOrBelow && (
          <aside
            data-slot="drive-inspector"
            aria-label={ui.inspector}
            className="flex w-[304px] shrink-0 flex-col border-l border-border bg-card"
          >
            <div className="flex h-[37px] shrink-0 items-center justify-between border-b border-border/80 px-4">
              <h2 className="text-xs font-semibold text-foreground">{ui.inspector}</h2>
              <button
                type="button"
                aria-label={ui.closeInspector}
                onClick={() => setInspectorOpen(false)}
                className="inline-flex size-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </div>
            <div
              ref={inspectorDesktopScrollRef}
              className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-4"
            >
              {renderInspectorContent()}
            </div>
          </aside>
        )}
      </div>

      {/* 4. Bottom 32px Status Bar + Compact Storage Quota Popover */}
      <footer
        data-slot="drive-status-bar"
        className="flex h-8 shrink-0 items-center justify-between gap-3 border-t border-border/80 bg-muted/25 px-3 text-[11px] text-muted-foreground sm:px-4"
      >
        <div className="flex min-w-0 items-center gap-2 tabular-nums">
          {selectedEntries.length > 0 ? (
            <>
              <span className="truncate font-medium text-foreground">
                {ui.selectedCount(selectedEntries.length)} · {formatDriveBytes(selectedTotalBytes)}
              </span>
              <button
                type="button"
                onClick={clearSelection}
                className="shrink-0 cursor-pointer text-[11px] font-medium text-primary transition-colors hover:underline disabled:cursor-not-allowed disabled:opacity-40"
              >
                {ui.clearSelection}
              </button>
              {!isMobile && singleSelectedEntry && singleSelectedEntry.kind === 'file' && (
                <span className="hidden items-center gap-1 text-muted-foreground/80 md:inline-flex">
                  <span aria-hidden="true">·</span>
                  <kbd className="rounded border border-border bg-card px-1 py-0.25 font-mono text-[10px] leading-tight text-muted-foreground">
                    Space
                  </kbd>
                  <span>{ui.spacePreviewHint}</span>
                </span>
              )}
            </>
          ) : (
            <span className="truncate">
              {ui.folderSummary(queried.folders.length, queried.files.length)}
            </span>
          )}
        </div>

        {quota && (
          <Popover.Root>
            <Popover.Trigger asChild>
              <button
                type="button"
                data-slot="drive-quota-bar"
                aria-label={`${ui.storageLabel}: ${ui.storageUsedOf(
                  formatDriveBytes(quota.usedBytes),
                  formatDriveBytes(quota.totalBytes),
                )}`}
                className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-2 rounded-md px-1.5 text-[11px] text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
              >
                <span
                  aria-hidden="true"
                  className="flex h-1.5 w-20 overflow-hidden rounded-full bg-muted"
                >
                  {quotaSegments.map((seg) => (
                    <span
                      key={seg.id}
                      style={{ width: `${seg.percent}%` }}
                      className={joinClass('h-full shrink-0', QUOTA_TONE_CLASS[seg.tone])}
                    />
                  ))}
                </span>
                <span className="font-mono text-[11px] tabular-nums">
                  {ui.storageUsedOf(
                    formatDriveBytes(quota.usedBytes),
                    formatDriveBytes(quota.totalBytes),
                  )}
                </span>
              </button>
            </Popover.Trigger>
            <Popover.Portal>
              <Popover.Content
                align="end"
                side="top"
                sideOffset={8}
                {...NON_INPUT_POPOVER_FOCUS_PROPS}
                className="console-popover-surface z-50 w-72 rounded-[var(--r-popover,12px)] border border-border bg-popover p-3 text-popover-foreground shadow-lg outline-none"
              >
                <div className="space-y-3">
                  <div className="flex items-baseline justify-between gap-2">
                    <span className="text-xs font-semibold text-foreground">{ui.storageLabel}</span>
                    <span className="font-mono text-[11px] font-medium tabular-nums text-muted-foreground">
                      {quotaUsedPercent}% ·{' '}
                      {ui.storageUsedOf(
                        formatDriveBytes(quota.usedBytes),
                        formatDriveBytes(quota.totalBytes),
                      )}
                    </span>
                  </div>

                  <div className="flex h-2 w-full overflow-hidden rounded-full bg-muted">
                    {quotaSegments.map((seg) => (
                      <div
                        key={seg.id}
                        style={{ width: `${seg.percent}%` }}
                        className={joinClass('h-full shrink-0', QUOTA_TONE_CLASS[seg.tone])}
                      />
                    ))}
                  </div>

                  <ul className="space-y-1.5">
                    {quotaSegments.map((seg) => (
                      <li
                        key={seg.id}
                        className="flex items-center justify-between gap-2 text-xs"
                      >
                        <span className="flex min-w-0 items-center gap-2 text-foreground/90">
                          <span
                            aria-hidden="true"
                            className={joinClass(
                              'size-2 shrink-0 rounded-full',
                              QUOTA_TONE_CLASS[seg.tone],
                            )}
                          />
                          <span className="truncate">{seg.label}</span>
                        </span>
                        <span className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
                          {formatDriveBytes(seg.bytes)}
                        </span>
                      </li>
                    ))}
                  </ul>
                </div>
              </Popover.Content>
            </Popover.Portal>
          </Popover.Root>
        )}
      </footer>

      {/* Narrow-Viewport Slide-Over Inspector Drawer (< 1024px) */}
      {isTabletOrBelow && (
        <Dialog.Root open={inspectorOpen} onOpenChange={setInspectorOpen}>
          <Dialog.Portal>
            <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-scrim backdrop-blur-xs" />
            <Dialog.Content
              data-slot="drive-inspector"
              aria-describedby={undefined}
              onCloseAutoFocus={(event) => {
                if (openingLightboxFromInspectorRef.current) {
                  openingLightboxFromInspectorRef.current = false
                  event.preventDefault()
                  return
                }
                if (inspectorToggleRef.current) {
                  event.preventDefault()
                  inspectorToggleRef.current.focus({ preventScroll: true })
                }
              }}
              className="larry-drawer-right fixed inset-y-0 right-0 z-50 flex w-[min(92vw,340px)] flex-col border-l border-border bg-card shadow-xl outline-none"
            >
              <div className="flex h-12 shrink-0 items-center justify-between border-b border-border/80 px-4">
                <Dialog.Title className="text-sm font-semibold text-foreground">
                  {ui.inspector}
                </Dialog.Title>
                <Dialog.Close asChild>
                  <button
                    type="button"
                    aria-label={ui.closeInspector}
                    className="touch-target-44 inline-flex size-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
                  >
                    <RiCloseLine className="size-4" aria-hidden="true" />
                  </button>
                </Dialog.Close>
              </div>
              <div
                ref={inspectorMobileScrollRef}
                className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-4"
              >
                {renderInspectorContent()}
              </div>
            </Dialog.Content>
          </Dialog.Portal>
        </Dialog.Root>
      )}

      {/* Global Drive SpotlightSearch (escalated from SearchInputBar or Cmd/Ctrl+K inside drive) */}
      {searchable && (
        <SpotlightSearch<DriveEntry>
          open={spotlightOpen}
          onOpenChange={setSpotlightOpen}
          query={searchState}
          onQueryChange={setSearchState}
          items={spotlightItems}
          groupLabels={spotlightGroupLabels}
          enableShortcut={false}
          showItemsWhenEmpty
          showHistory={false}
          layout="split"
          size="lg"
          title={ui.spotlightTitle}
          placeholder={ui.spotlightPlaceholder}
          handoffLabel={ui.spotlightHandoff}
          renderItemIcon={renderSpotlightItemIcon}
          renderPreview={renderSpotlightPreview}
          onActiveItemChange={
            onSpotlightActiveItemChange
              ? (item) => onSpotlightActiveItemChange(item?.meta ?? null)
              : undefined
          }
          onSelect={handleSpotlightSelect}
          onHandoff={handleSpotlightHandoff}
        />
      )}

      {/* Anchored Popover Rename Bubble (same design family as New Folder) */}
      <RenameEntryPopover
        entry={activeRenamingEntry}
        anchorEl={activeRenamingAnchorEl}
        siblingNames={siblingNamesInCurrentFolder}
        title={ui.rename}
        kindLabel={
          activeRenamingEntry?.kind === 'folder'
            ? ui.foldersHeading
            : categoryLabels[activeRenamingEntry?.category ?? 'other']
        }
        saveLabel={ui.saveAction}
        cancelLabel={ui.cancelAction}
        errorMessages={ui.renameErrors}
        onCommit={handleCommitRename}
        onCancel={handleCancelRename}
      />

      {/* Built-in Lightweight Delete Confirmation Guardrail (opt-out via confirmDelete={false}) */}
      <Dialog.Root
        open={Boolean(pendingDeleteEntries && pendingDeleteEntries.length > 0)}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setPendingDeleteEntries(null)
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-scrim backdrop-blur-xs" />
          <Dialog.Content
            data-slot="drive-delete-dialog"
            className="larry-dialog-surface fixed top-1/2 left-1/2 z-50 w-[min(92vw,380px)] -translate-x-1/2 -translate-y-1/2 rounded-[var(--r-popover,14px)] border border-border bg-popover p-5 text-popover-foreground shadow-xl outline-none"
          >
            <Dialog.Title className="flex items-center gap-2 text-sm font-semibold text-foreground">
              <RiDeleteBinLine className="size-4 text-destructive" aria-hidden="true" />
              <span>{ui.confirmDeleteTitle}</span>
            </Dialog.Title>
            <Dialog.Description className="mt-2 text-xs leading-relaxed text-muted-foreground">
              {pendingDeleteEntries && pendingDeleteEntries.length === 1 && pendingDeleteEntries[0]
                ? ui.confirmDeleteSingle(pendingDeleteEntries[0].name)
                : ui.confirmDeleteMultiple(pendingDeleteEntries?.length ?? 0)}
            </Dialog.Description>
            {pendingDeleteFolderStats.folderCount > 0 && pendingDeleteFolderStats.childCount > 0 && (
              <p className="mt-2 rounded-lg border border-destructive/25 bg-destructive/8 px-2.5 py-2 text-xs font-medium text-destructive">
                {ui.confirmDeleteFolderWarn(
                  pendingDeleteFolderStats.folderCount,
                  pendingDeleteFolderStats.childCount,
                )}
              </p>
            )}
            <div className="mt-4 flex items-center justify-end gap-2">
              <Dialog.Close asChild>
                <button
                  type="button"
                  className="inline-flex h-8 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] border border-border-control bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40"
                >
                  {ui.cancelAction}
                </button>
              </Dialog.Close>
              <button
                type="button"
                data-slot="drive-delete-confirm"
                onClick={handleConfirmDelete}
                className="inline-flex h-8 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] bg-destructive px-3.5 text-xs font-medium text-destructive-foreground transition-colors hover:bg-destructive/90 disabled:cursor-not-allowed disabled:opacity-40"
              >
                {ui.delete}
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      {/* Screen-Reader Polite Status Announcer */}
      <div role="status" aria-live="polite" className="sr-only">
        {liveAnnouncement}
      </div>

      {/* Wide Document / Code / HTML / PDF Reader Drawer (`documentPreviewMode="drawer"`) */}
      <Dialog.Root
        open={Boolean(activeDocDrawerEntry)}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setDocDrawerEntryId(null)
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-scrim backdrop-blur-xs" />
          <Dialog.Content
            data-slot="drive-document-sheet"
            data-sheet-side="right"
            aria-describedby={undefined}
            className={joinClass(
              'larry-drawer-right',
              DRAWER_SURFACE_CLASS,
              DRAWER_WIDTH.table,
            )}
          >
            {activeDocDrawerEntry && (() => {
              const docEntry = activeDocDrawerEntry
              const docCat = docEntry.category ?? 'other'
              const docPath = docEntry.path ?? resolveDriveEntryPath(entries, docEntry.id, ui.root)
              const mime = docEntry.mimeType?.toLowerCase() ?? ''
              const isMarkdown = isMarkdownDriveEntry(docEntry)
              const isHtml = Boolean(docEntry.html) || mime === 'text/html' || HTML_EXT_RE.test(docEntry.name)
              const isPdf = mime === 'application/pdf' || PDF_EXT_RE.test(docEntry.name)
              const safeSrc = sanitizeSearchPreviewUrl(docEntry.src, { allowDataImage: false })

              return (
                <>
                  <header className="flex shrink-0 items-start justify-between gap-3 border-b border-border/70 px-5 py-3.5">
                    <div className="flex min-w-0 flex-1 items-start gap-2.5">
                      <span className="mt-0.5 shrink-0">
                        <FileTypeIcon
                          name={docEntry.name}
                          mimeType={docEntry.mimeType}
                          category={docEntry.category}
                          variant={fileIconVariant}
                          tone={fileIconTone}
                          size={22}
                        />
                      </span>
                      <div className="min-w-0 flex-1">
                        <Dialog.Title className="truncate text-sm font-semibold text-foreground">
                          {docEntry.name}
                        </Dialog.Title>
                        <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[11px] text-muted-foreground">
                          <span className="font-mono tabular-nums">
                            {formatDriveBytes(docEntry.sizeBytes)}
                          </span>
                          <span aria-hidden="true">·</span>
                          <span className="font-mono">
                            {docEntry.mimeType ?? categoryLabels[docCat]}
                          </span>
                          <span aria-hidden="true">·</span>
                          <span className="font-mono tabular-nums">{docEntry.updatedAt}</span>
                          {renderScopeBadge(docEntry.scope, scopeLabels)}
                        </div>
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-1">
                      {onDownload && (
                        <button
                          type="button"
                          aria-label={ui.download}
                          onClick={() => onDownload([docEntry])}
                          className="inline-flex size-8 cursor-pointer items-center justify-center rounded-lg border border-border-control bg-card text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                        >
                          <RiDownload2Line className="size-4" aria-hidden="true" />
                        </button>
                      )}
                      <Dialog.Close asChild>
                        <button
                          type="button"
                          aria-label={ui.closeInspector}
                          className="inline-flex size-8 cursor-pointer items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                        >
                          <RiCloseLine className="size-4" aria-hidden="true" />
                        </button>
                      </Dialog.Close>
                    </div>
                  </header>

                  <div className="scrollbar-slim min-h-0 flex-1 overflow-y-auto overscroll-contain px-5 py-4">
                    {isHtml && (docEntry.html || safeSrc) ? (
                      <div className="overflow-hidden rounded-xl border border-border bg-card shadow-2xs">
                        {docEntry.html ? (
                          <iframe
                            srcDoc={docEntry.html}
                            title={docEntry.name}
                            sandbox=""
                            referrerPolicy="no-referrer"
                            className="block h-[min(68dvh,640px)] w-full border-0 bg-card"
                          />
                        ) : (
                          <iframe
                            src={safeSrc ?? undefined}
                            title={docEntry.name}
                            sandbox=""
                            referrerPolicy="no-referrer"
                            className="block h-[min(68dvh,640px)] w-full border-0 bg-card"
                          />
                        )}
                      </div>
                    ) : isPdf && safeSrc ? (
                      <div className="overflow-hidden rounded-xl border border-border bg-card shadow-2xs">
                        <iframe
                          src={buildPdfPreviewSrc(safeSrc)}
                          title={docEntry.name}
                          sandbox="allow-same-origin"
                          referrerPolicy="no-referrer"
                          className="block h-[min(70dvh,680px)] w-full border-0 bg-card"
                        />
                      </div>
                    ) : isMarkdown && docEntry.excerpt ? (
                      <div className="rounded-xl border border-border/70 bg-card p-5 shadow-2xs">
                        {renderMarkdown ? (
                          renderMarkdown(docEntry.excerpt, { entry: docEntry, compact: false })
                        ) : (
                          <MarkdownPreview
                            content={docEntry.excerpt}
                            renderCodeBlock={
                              renderCodeBlock
                                ? (code, lang) =>
                                    renderCodeBlock(code, lang, { filename: docEntry.name })
                                : undefined
                            }
                          />
                        )}
                      </div>
                    ) : docEntry.category === 'code' && docEntry.excerpt ? (
                      renderCodeBlock ? (
                        renderCodeBlock(docEntry.excerpt, extractFileExtLabel(docEntry.name), {
                          filename: docEntry.name,
                        })
                      ) : (
                        <div className="overflow-hidden rounded-xl border border-border/70 bg-card shadow-2xs">
                          <pre className="scrollbar-slim overflow-x-auto overscroll-x-contain p-4 font-mono text-xs leading-relaxed text-foreground/90">
                            <code>{docEntry.excerpt}</code>
                          </pre>
                        </div>
                      )
                    ) : docEntry.excerpt ? (
                      <div className="rounded-xl border border-border/70 bg-card p-5 shadow-2xs">
                        <pre className="m-0 whitespace-pre-wrap break-words font-sans text-[13px] leading-relaxed text-foreground/90">
                          {docEntry.excerpt}
                        </pre>
                      </div>
                    ) : (
                      <div className="flex min-h-[260px] flex-col items-center justify-center gap-3 rounded-xl border border-border/70 bg-muted/25 p-8 text-center">
                        <FileTypeIcon
                          name={docEntry.name}
                          mimeType={docEntry.mimeType}
                          category={docEntry.category}
                          variant={fileIconVariant}
                          tone={fileIconTone}
                          size={56}
                        />
                        <div className="space-y-1">
                          <p className="text-sm font-semibold text-foreground">{docEntry.name}</p>
                          <p className="font-mono text-xs text-muted-foreground">
                            {docEntry.mimeType ?? categoryLabels[docCat]} ·{' '}
                            {formatDriveBytes(docEntry.sizeBytes)}
                          </p>
                        </div>
                      </div>
                    )}
                  </div>

                  <footer
                    data-slot="drive-document-sheet-path"
                    className="shrink-0 border-t border-border/70 bg-muted/40 px-5 py-2.5"
                  >
                    <p className="max-h-[3.2em] select-text overflow-y-auto overscroll-contain break-all font-mono text-[10.5px] leading-[1.45] text-muted-foreground">
                      {docPath}
                    </p>
                  </footer>
                </>
              )
            })()}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      {/* Space Quick Look MediaLightbox */}
      <MediaLightbox
        open={lightboxOpen}
        onOpenChange={setLightboxOpen}
        items={lightboxItems}
        activeIndex={lightboxIndex}
        onIndexChange={setLightboxIndex}
        infoLabels={{
          infoTrigger: ui.inspectInfo,
          copyAll: ui.copyAll,
          copied: ui.copied,
          copyValue: ui.copyValue,
          dimensions: ui.meta.dimensions,
        }}
        onDownload={
          onDownload
            ? (item) => {
                const found = entriesById.get(item.id)
                if (found) onDownload([found])
              }
            : undefined
        }
      />
    </div>
  )
}
