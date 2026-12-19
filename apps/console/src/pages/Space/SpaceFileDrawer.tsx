import {
  RiArrowLeftSLine,
  RiArrowRightSLine,
  RiCheckLine,
  RiCodeSSlashLine,
  RiDownload2Line,
  RiExternalLinkLine,
  RiEyeLine,
  RiFileCopyLine,
  RiFolderOpenLine,
  RiLoader4Line,
  RiMusic2Line,
  RiRefreshLine,
  RiShieldCheckLine,
  RiTextWrap,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  CodeBlock,
  DetailSheet,
  FileTypeIcon,
  formatConsoleError,
  formatDriveBytes,
  MarkdownView,
  MossTooltip,
  type DriveEntry,
} from '../../components/larry-ui'
import { buildPdfPreviewSrc, sanitizeSearchPreviewUrl } from '../../larry-ui/console/search-model'
import { isDemoMode } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import {
  computeChunkProgressPct,
  formatSpaceLanguageLabel,
  inferSpaceCodeLanguage,
  resolveSpacePreviewKind,
  SPACE_CHUNK_INITIAL_BYTES,
  supportsSpaceTextChunk,
  type SpaceChunkState,
  type SpaceEntryMeta,
} from './spaceAdapter'

export interface SpaceFileDrawerProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  entries: readonly DriveEntry[]
  activeIndex: number
  onIndexChange: (nextIndex: number) => void
  metaById: Readonly<Record<string, SpaceEntryMeta>>
  chunkState?: SpaceChunkState
  onEnsureChunk: (entryId: string, options?: { maxBytes?: number }) => void
  onLoadMoreChunk: (entryId: string) => void
  onRetryChunk: (entryId: string) => void
  onDownload: (entry: DriveEntry) => void
  onOpenFinder?: (meta: SpaceEntryMeta) => void
}

type DrawerViewMode = 'rendered' | 'source'

function isEditableEventTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT'
}

function escapePdfText(raw: string): string {
  return raw.replace(/[^\x20-\x7e]/g, ' ').replaceAll('\\', '\\\\').replaceAll('(', '\\(').replaceAll(')', '\\)')
}

/**
 * Build a minimal valid single-page PDF document for dev-only `?demo=1` preview so
 * browser PDF viewers render cleanly without hitting an unbacked `/api/v1/files/media` route.
 */
function buildDemoPdfBlob(title: string, path: string): Blob {
  const safeTitle = escapePdfText(title)
  const safePath = escapePdfText(path)
  const stream = [
    'BT',
    '/F1 18 Tf',
    '56 740 Td',
    `(${safeTitle}) Tj`,
    '0 -28 Td',
    '/F1 11 Tf',
    `(Path: ${safePath}) Tj`,
    '0 -24 Td',
    '(Demo PDF Preview - Verified in Space Reading Drawer) Tj',
    '0 -20 Td',
    '(1. Dependency audit: PASS - 0 high-severity issues) Tj',
    '0 -18 Td',
    '(2. Regression tests: PASS - 100% green) Tj',
    '0 -18 Td',
    '(3. Release artifact integrity: Verified) Tj',
    'ET',
  ].join('\n')

  const objects = [
    '1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n',
    '2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n',
    '3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n',
    '4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n',
    `5 0 obj\n<< /Length ${stream.length} >>\nstream\n${stream}\nendstream\nendobj\n`,
  ]

  let pdf = '%PDF-1.4\n'
  const offsets: number[] = [0]
  for (const obj of objects) {
    offsets.push(pdf.length)
    pdf += obj
  }
  const xrefStart = pdf.length
  pdf += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`
  for (let i = 1; i <= objects.length; i += 1) {
    pdf += `${String(offsets[i]).padStart(10, '0')} 00000 n \n`
  }
  pdf += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xrefStart}\n%%EOF\n`
  return new Blob([pdf], { type: 'application/pdf' })
}

function DrawerTextSkeleton() {
  return (
    <div
      aria-busy="true"
      aria-label="正在加载文件内容"
      className="space-y-3 rounded-[var(--r-card)] border border-border bg-card p-5"
    >
      <div className="larry-shimmer h-5 w-2/5 rounded-[var(--r-control-sm)]" />
      <div className="space-y-2 pt-1">
        <div className="larry-shimmer h-3.5 w-full rounded-[var(--r-micro)]" />
        <div className="larry-shimmer h-3.5 w-11/12 rounded-[var(--r-micro)]" />
        <div className="larry-shimmer h-3.5 w-4/5 rounded-[var(--r-micro)]" />
      </div>
      <div className="larry-shimmer h-28 w-full rounded-[var(--r-control)]" />
      <div className="space-y-2">
        <div className="larry-shimmer h-3.5 w-5/6 rounded-[var(--r-micro)]" />
        <div className="larry-shimmer h-3.5 w-3/4 rounded-[var(--r-micro)]" />
        <div className="larry-shimmer h-3.5 w-2/3 rounded-[var(--r-micro)]" />
      </div>
    </div>
  )
}

/**
 * Slide-over reading drawer for non-visual Space files (Markdown, Code, HTML, PDF, Audio,
 * Plain Text, and Binary/Archive fallback). Images & Videos stay exclusively in MediaLightbox.
 */
export function SpaceFileDrawer({
  open,
  onOpenChange,
  entries,
  activeIndex,
  onIndexChange,
  metaById,
  chunkState,
  onEnsureChunk,
  onLoadMoreChunk,
  onRetryChunk,
  onDownload,
  onOpenFinder,
}: Readonly<SpaceFileDrawerProps>) {
  const safeIndex =
    entries.length > 0 ? Math.max(0, Math.min(entries.length - 1, activeIndex)) : -1
  const entry = safeIndex >= 0 ? entries[safeIndex] : undefined
  const meta = entry ? metaById[entry.id] : undefined

  const [viewMode, setViewMode] = useState<DrawerViewMode>('rendered')
  const [wrapLines, setWrapLines] = useState(false)
  const [copied, setCopied] = useState(false)
  const [demoPdfUrl, setDemoPdfUrl] = useState<string | null>(null)
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const previewKind = useMemo(
    () => (entry ? resolveSpacePreviewKind(entry) : 'binary'),
    [entry],
  )
  const inferredLang = useMemo(
    () => (entry ? inferSpaceCodeLanguage(entry.name, entry.mimeType) : null),
    [entry],
  )
  const languageLabel = useMemo(
    () => (entry ? formatSpaceLanguageLabel(entry.name, entry.mimeType, '文件') : '文件'),
    [entry],
  )
  const canChunkFetch = useMemo(
    () => (entry ? supportsSpaceTextChunk(entry, meta) : false),
    [entry, meta],
  )

  const hasPrev = safeIndex > 0
  const hasNext = safeIndex >= 0 && safeIndex < entries.length - 1
  const demoMode = isDemoMode()

  // Reset rendered/source mode whenever switching to another file.
  useEffect(() => {
    setViewMode('rendered')
    setCopied(false)
  }, [entry?.id])

  // Lazy-fetch initial 64 KiB text chunk on open or file switch.
  useEffect(() => {
    if (!open || !entry || !canChunkFetch) return
    onEnsureChunk(entry.id, { maxBytes: SPACE_CHUNK_INITIAL_BYTES })
  }, [open, entry, canChunkFetch, onEnsureChunk])

  // Generate an in-memory PDF blob URL in dev `?demo=1` mode and revoke on cleanup.
  useEffect(() => {
    if (!open || !entry || previewKind !== 'pdf' || !demoMode) {
      setDemoPdfUrl(null)
      return
    }
    const blob = buildDemoPdfBlob(entry.name, meta?.canonicalPath ?? entry.name)
    const objectUrl = URL.createObjectURL(blob)
    setDemoPdfUrl(objectUrl)
    return () => {
      URL.revokeObjectURL(objectUrl)
    }
  }, [demoMode, entry, meta?.canonicalPath, open, previewKind])

  // Left / Right keyboard navigation across non-visual files in the current folder.
  useEffect(() => {
    if (!open || entries.length <= 1) return
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return
      if (isEditableEventTarget(event.target)) return
      if (event.key === 'ArrowLeft' && hasPrev) {
        event.preventDefault()
        onIndexChange(safeIndex - 1)
      } else if (event.key === 'ArrowRight' && hasNext) {
        event.preventDefault()
        onIndexChange(safeIndex + 1)
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [entries.length, hasNext, hasPrev, onIndexChange, open, safeIndex])

  useEffect(() => {
    return () => {
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current)
    }
  }, [])

  const isSourceCodeVisible =
    previewKind === 'code' ||
    previewKind === 'text' ||
    ((previewKind === 'markdown' || previewKind === 'html') && viewMode === 'source')

  const handleCopyContentOrPath = useCallback(async () => {
    if (!entry) return
    const hasLoadedText = Boolean(chunkState && !chunkState.isBinary && chunkState.content.length > 0)
    const targetText = hasLoadedText
      ? chunkState!.content
      : (meta?.canonicalPath ?? entry.path ?? entry.name)
    const subject = hasLoadedText ? `${entry.name} 内容` : '文件路径'
    const ok = await copyWithToast(targetText, subject)
    if (!ok) return
    setCopied(true)
    if (copyTimerRef.current) clearTimeout(copyTimerRef.current)
    copyTimerRef.current = setTimeout(() => {
      setCopied(false)
    }, 1600)
  }, [chunkState, entry, meta?.canonicalPath])

  const safePreviewUrl = useMemo(
    () => sanitizeSearchPreviewUrl(meta?.previewUrl ?? entry?.src, { allowDataImage: false }),
    [entry?.src, meta?.previewUrl],
  )

  const handleOpenHtmlNewTab = useCallback(() => {
    if (!entry) return
    if (demoMode && chunkState?.content) {
      const blob = new Blob([chunkState.content], { type: 'text/html;charset=utf-8' })
      const url = URL.createObjectURL(blob)
      window.open(url, '_blank', 'noopener,noreferrer')
      setTimeout(() => URL.revokeObjectURL(url), 60_000)
      return
    }
    if (safePreviewUrl) {
      window.open(safePreviewUrl, '_blank', 'noopener,noreferrer')
    }
  }, [chunkState?.content, demoMode, entry, safePreviewUrl])

  const resolvedPdfUrl = demoMode ? demoPdfUrl : safePreviewUrl
  const pdfIframeSrc = useMemo(
    () => (resolvedPdfUrl ? buildPdfPreviewSrc(resolvedPdfUrl) : null),
    [resolvedPdfUrl],
  )

  if (!entry) {
    return null
  }

  const partitionLabel = meta?.source === 'gallery' ? '成品画廊' : '资料箱'
  const canonicalPath = meta?.canonicalPath ?? entry.path ?? entry.name
  const effectiveBinary = previewKind === 'binary' || Boolean(chunkState?.isBinary)

  const headerExtra = (
    <div className="flex items-center gap-1.5">
      {entries.length > 1 && (
        <div className="inline-flex items-center rounded-[var(--r-control-sm)] border border-border bg-muted/45 p-0.5">
          <MossTooltip side="bottom" content="上一个文件（←）" disabled={!hasPrev}>
            <button
              type="button"
              disabled={!hasPrev}
              aria-label="上一个文件"
              onClick={() => hasPrev && onIndexChange(safeIndex - 1)}
              className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-card hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
            >
              <RiArrowLeftSLine className="size-4" aria-hidden="true" />
            </button>
          </MossTooltip>
          <span className="px-1.5 font-mono text-xs tabular-nums text-muted-foreground">
            {safeIndex + 1} / {entries.length}
          </span>
          <MossTooltip side="bottom" content="下一个文件（→）" disabled={!hasNext}>
            <button
              type="button"
              disabled={!hasNext}
              aria-label="下一个文件"
              onClick={() => hasNext && onIndexChange(safeIndex + 1)}
              className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-card hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
            >
              <RiArrowRightSLine className="size-4" aria-hidden="true" />
            </button>
          </MossTooltip>
        </div>
      )}

      {(previewKind === 'markdown' || previewKind === 'html') && !effectiveBinary && (
        <div
          role="group"
          aria-label="切换阅读模式"
          className="inline-flex items-center rounded-[var(--r-control-sm)] border border-border bg-muted/55 p-0.5"
        >
          <button
            type="button"
            aria-pressed={viewMode === 'rendered'}
            onClick={() => setViewMode('rendered')}
            className={[
              'inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-2 text-xs font-medium transition-colors',
              viewMode === 'rendered'
                ? 'bg-card text-foreground shadow-2xs'
                : 'text-muted-foreground hover:text-foreground',
            ].join(' ')}
          >
            <RiEyeLine className="size-3.5" aria-hidden="true" />
            <span>{previewKind === 'markdown' ? '渲染' : '预览'}</span>
          </button>
          <button
            type="button"
            aria-pressed={viewMode === 'source'}
            onClick={() => setViewMode('source')}
            className={[
              'inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-2 text-xs font-medium transition-colors',
              viewMode === 'source'
                ? 'bg-card text-foreground shadow-2xs'
                : 'text-muted-foreground hover:text-foreground',
            ].join(' ')}
          >
            <RiCodeSSlashLine className="size-3.5" aria-hidden="true" />
            <span>源码</span>
          </button>
        </div>
      )}

      {isSourceCodeVisible && !effectiveBinary && (
        <MossTooltip side="bottom" content={wrapLines ? '取消自动换行' : '自动换行'}>
          <button
            type="button"
            aria-pressed={wrapLines}
            aria-label="自动换行"
            onClick={() => setWrapLines((prev) => !prev)}
            className={[
              'inline-flex h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border px-2 text-xs font-medium transition-[background-color,border-color,color,transform] duration-150 enabled:active:scale-[0.96] motion-reduce:active:scale-100',
              wrapLines
                ? 'border-primary-border bg-primary-soft text-primary-ink'
                : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
            ].join(' ')}
          >
            <RiTextWrap className="size-3.5" aria-hidden="true" />
            <span className="hidden md:inline">自动换行</span>
          </button>
        </MossTooltip>
      )}

      <MossTooltip
        side="bottom"
        content={
          chunkState && !chunkState.isBinary && chunkState.content.length > 0
            ? '复制已加载内容'
            : '复制文件路径'
        }
      >
        <button
          type="button"
          aria-label="复制内容或路径"
          onClick={() => void handleCopyContentOrPath()}
          className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          {copied ? (
            <RiCheckLine className="size-4 text-moss-ink" aria-hidden="true" />
          ) : (
            <RiFileCopyLine className="size-4" aria-hidden="true" />
          )}
        </button>
      </MossTooltip>

      <MossTooltip side="bottom" content="下载文件">
        <button
          type="button"
          aria-label="下载文件"
          onClick={() => onDownload(entry)}
          className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiDownload2Line className="size-4" aria-hidden="true" />
        </button>
      </MossTooltip>

      {onOpenFinder && meta && (
        <MossTooltip side="bottom" content="在 Finder 中打开所在目录">
          <button
            type="button"
            aria-label="在 Finder 中打开"
            onClick={() => onOpenFinder(meta)}
            className="hidden size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 sm:inline-flex"
          >
            <RiFolderOpenLine className="size-4" aria-hidden="true" />
          </button>
        </MossTooltip>
      )}
    </div>
  )

  const progressPct = chunkState
    ? computeChunkProgressPct(chunkState.loadedBytes, chunkState.totalBytes)
    : 100

  const footer =
    chunkState && !chunkState.isBinary && chunkState.hasMore ? (
      <div className="flex w-full flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2.5">
          <span className="font-mono text-xs tabular-nums text-muted-foreground">
            已加载 {formatDriveBytes(chunkState.loadedBytes)} /{' '}
            {formatDriveBytes(chunkState.totalBytes)}
          </span>
          <span
            aria-hidden="true"
            className="inline-flex h-1.5 w-24 overflow-hidden rounded-full bg-muted"
          >
            <span
              style={{ transform: `scaleX(${progressPct / 100})` }}
              className="h-full w-full origin-left rounded-full bg-primary transition-transform duration-200"
            />
          </span>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            disabled={chunkState.loadingMore}
            onClick={() => onLoadMoreChunk(entry.id)}
            className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3 text-xs font-medium text-primary-foreground transition-[background-color,transform] duration-150 hover:bg-primary/90 enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
          >
            {chunkState.loadingMore && (
              <RiLoader4Line className="size-3.5 animate-spin" aria-hidden="true" />
            )}
            <span>{chunkState.loadingMore ? '加载中…' : '继续加载 (+128 KB)'}</span>
          </button>
          <button
            type="button"
            onClick={() => onDownload(entry)}
            className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-foreground transition-[background-color,border-color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
          >
            <RiDownload2Line className="size-3.5" aria-hidden="true" />
            <span>下载完整原件</span>
          </button>
        </div>
      </div>
    ) : (
      <div className="flex w-full items-center justify-between gap-3 text-xs text-muted-foreground">
        <span className="min-w-0 truncate font-mono">{canonicalPath}</span>
        {chunkState && !chunkState.isBinary && chunkState.totalBytes > 0 && (
          <span className="shrink-0 font-mono tabular-nums">
            已完整加载 · {formatDriveBytes(chunkState.totalBytes)}
          </span>
        )}
      </div>
    )

  const renderBody = () => {
    if (effectiveBinary) {
      return (
        <div className="flex min-h-[320px] flex-col items-center justify-center gap-5 rounded-[var(--r-card)] border border-border bg-card p-8 text-center">
          <FileTypeIcon
            name={entry.name}
            mimeType={entry.mimeType}
            category={entry.category}
            size={60}
          />
          <div className="max-w-md space-y-1.5">
            <h3 className="m-0 break-words text-sm font-semibold text-foreground">{entry.name}</h3>
            <p className="m-0 font-mono text-xs text-muted-foreground">
              {entry.mimeType ?? languageLabel} · {formatDriveBytes(entry.sizeBytes)} ·{' '}
              {entry.updatedAt}
            </p>
            <p className="m-0 text-xs text-muted-foreground">
              该文件为二进制或归档格式，请下载原件或在本地 Finder 中查看。
            </p>
          </div>
          <div className="flex flex-wrap items-center justify-center gap-2">
            <button
              type="button"
              onClick={() => onDownload(entry)}
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3.5 text-xs font-medium text-primary-foreground transition-[background-color,transform] duration-150 hover:bg-primary/90 enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiDownload2Line className="size-3.5" aria-hidden="true" />
              <span>下载原件</span>
            </button>
            {onOpenFinder && meta && (
              <button
                type="button"
                onClick={() => onOpenFinder(meta)}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3.5 text-xs font-medium text-foreground transition-[background-color,border-color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiFolderOpenLine className="size-3.5" aria-hidden="true" />
                <span>在 Finder 中打开</span>
              </button>
            )}
          </div>
        </div>
      )
    }

    if (previewKind === 'pdf') {
      return (
        <div className="space-y-3">
          {resolvedPdfUrl && (
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs text-muted-foreground">PDF 内嵌阅读器</span>
              <button
                type="button"
                onClick={() => window.open(resolvedPdfUrl, '_blank', 'noopener,noreferrer')}
                className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiExternalLinkLine className="size-3.5" aria-hidden="true" />
                <span>新标签页打开</span>
              </button>
            </div>
          )}
          {pdfIframeSrc ? (
            <iframe
              title={entry.name}
              src={pdfIframeSrc}
              className="h-[min(74dvh,720px)] w-full rounded-xl border border-border bg-card"
            />
          ) : (
            <div className="flex min-h-[260px] flex-col items-center justify-center gap-3 rounded-[var(--r-card)] border border-border bg-card p-6 text-center">
              <p className="m-0 text-xs text-muted-foreground">PDF 预览地址不可用，请下载原件查看。</p>
              <button
                type="button"
                onClick={() => onDownload(entry)}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90"
              >
                <RiDownload2Line className="size-3.5" aria-hidden="true" />
                <span>下载原件</span>
              </button>
            </div>
          )}
        </div>
      )
    }

    if (previewKind === 'audio') {
      return (
        <div className="rounded-[var(--r-card)] border border-border bg-card p-6">
          <div className="mb-4 flex items-center gap-3.5">
            <span className="inline-flex size-11 shrink-0 items-center justify-center rounded-xl border border-primary-border bg-primary-soft text-primary-ink">
              <RiMusic2Line className="size-5" aria-hidden="true" />
            </span>
            <div className="min-w-0 flex-1">
              <div className="truncate text-sm font-semibold text-foreground">{entry.name}</div>
              <div className="mt-0.5 truncate font-mono text-xs text-muted-foreground">
                {entry.mimeType ?? 'audio'} · {formatDriveBytes(entry.sizeBytes)}
              </div>
            </div>
          </div>
          {safePreviewUrl ? (
            <audio
              src={safePreviewUrl}
              controls
              preload="metadata"
              aria-label={entry.name}
              className="w-full"
            />
          ) : (
            <p className="m-0 text-xs text-muted-foreground">音频地址暂不可用，请下载原件播放。</p>
          )}
        </div>
      )
    }

    if (previewKind === 'html') {
      if (viewMode === 'rendered') {
        const useSrcDoc = demoMode || !safePreviewUrl
        if (useSrcDoc && (!chunkState || chunkState.loading) && !chunkState?.content) {
          return <DrawerTextSkeleton />
        }
        return (
          <div className="space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
                <RiShieldCheckLine className="size-3.5 text-moss-ink" aria-hidden="true" />
                <span>安全沙箱预览（脚本已隔离）</span>
              </span>
              {(safePreviewUrl || (demoMode && chunkState?.content)) && (
                <button
                  type="button"
                  onClick={handleOpenHtmlNewTab}
                  className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
                >
                  <RiExternalLinkLine className="size-3.5" aria-hidden="true" />
                  <span>新标签页打开</span>
                </button>
              )}
            </div>
            {useSrcDoc ? (
              <iframe
                key={`${entry.id}:srcdoc`}
                title={entry.name}
                sandbox=""
                referrerPolicy="no-referrer"
                srcDoc={chunkState?.content ?? ''}
                className="h-[min(72dvh,680px)] w-full rounded-xl border border-border bg-card"
              />
            ) : (
              <iframe
                key={`${entry.id}:src`}
                title={entry.name}
                sandbox=""
                referrerPolicy="no-referrer"
                src={safePreviewUrl ?? undefined}
                className="h-[min(72dvh,680px)] w-full rounded-xl border border-border bg-card"
              />
            )}
          </div>
        )
      }

      if (!chunkState || (chunkState.loading && !chunkState.content)) {
        return <DrawerTextSkeleton />
      }
      if (chunkState.error && !chunkState.content) {
        return (
          <div className="flex flex-col items-start gap-3 rounded-[var(--r-card)] border border-amber-border bg-amber-soft/50 p-4 text-xs text-amber-ink">
            <span>读取 HTML 源码失败：{formatConsoleError(chunkState.error, '请稍后重试')}</span>
            <button
              type="button"
              onClick={() => onRetryChunk(entry.id)}
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-amber-border bg-card px-2.5 text-xs font-medium text-amber-ink transition-colors hover:bg-amber-soft"
            >
              <RiRefreshLine className="size-3.5" aria-hidden="true" />
              <span>重试</span>
            </button>
          </div>
        )
      }
      return (
        <CodeBlock
          code={chunkState.content}
          language="html"
          filename={entry.name}
          showLineNumbers
          wrapLines={wrapLines}
          showHeader={false}
          showCopyButton={false}
        />
      )
    }

    // Markdown, Code, and Plain Text views rely on lazy text-chunk data.
    if (!chunkState || (chunkState.loading && !chunkState.content)) {
      return <DrawerTextSkeleton />
    }

    if (chunkState.error && !chunkState.content) {
      return (
        <div className="flex flex-col items-start gap-3 rounded-[var(--r-card)] border border-amber-border bg-amber-soft/50 p-5 text-xs text-amber-ink">
          <span>文件内容读取失败：{formatConsoleError(chunkState.error, '请稍后重试')}</span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => onRetryChunk(entry.id)}
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-amber-border bg-card px-2.5 text-xs font-medium text-amber-ink transition-colors hover:bg-amber-soft"
            >
              <RiRefreshLine className="size-3.5" aria-hidden="true" />
              <span>重试</span>
            </button>
            <button
              type="button"
              onClick={() => onDownload(entry)}
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
            >
              <RiDownload2Line className="size-3.5" aria-hidden="true" />
              <span>下载原件</span>
            </button>
          </div>
        </div>
      )
    }

    if (previewKind === 'markdown' && viewMode === 'rendered') {
      return (
        <div className="rounded-[var(--r-card)] border border-border bg-card p-5 sm:p-6">
          <MarkdownView content={chunkState.content} />
        </div>
      )
    }

    return (
      <CodeBlock
        code={chunkState.content}
        language={previewKind === 'markdown' ? 'markdown' : inferredLang}
        filename={entry.name}
        showLineNumbers
        wrapLines={wrapLines}
        showHeader={false}
        showCopyButton={false}
      />
    )
  }

  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="wide"
      leadingIcon={
        <FileTypeIcon
          name={entry.name}
          mimeType={entry.mimeType}
          category={entry.category}
          size={26}
        />
      }
      eyebrow={
        <>
          <span>{partitionLabel}</span>
          <span aria-hidden="true">·</span>
          <span className="font-mono">{languageLabel}</span>
          <span aria-hidden="true">·</span>
          <span className="font-mono tabular-nums">{formatDriveBytes(entry.sizeBytes)}</span>
          <span aria-hidden="true">·</span>
          <span className="font-mono tabular-nums">{entry.updatedAt}</span>
        </>
      }
      title={<span className="truncate">{entry.name}</span>}
      headerExtra={headerExtra}
      footer={footer}
    >
      {renderBody()}
    </DetailSheet>
  )
}
