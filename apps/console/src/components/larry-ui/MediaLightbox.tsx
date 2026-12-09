import {
  RiArrowLeftSLine,
  RiArrowRightSLine,
  RiCloseLine,
  RiDownload2Line,
  RiFileCodeLine,
  RiFileTextLine,
  RiImageLine,
  RiShieldCheckLine,
  RiZoomInLine,
  RiZoomOutLine,
} from '@remixicon/react'
import { Dialog } from 'radix-ui'
import { useCallback, useEffect, useState } from 'react'
import { isComposingKey } from './ime'
import { StatusPill, type StatusPillTone } from './StatusPill'

export type LightboxMediaKind = 'image' | 'html' | 'markdown' | 'text' | 'other'

export interface LightboxItem {
  id: string
  filename: string
  relPath?: string
  url: string
  downloadUrl?: string
  kind?: LightboxMediaKind
  mime?: string
  sizeBytes?: number
  channelOrScope?: string
  timestamp?: string
  summary?: string
  badgeLabel?: string
}

export interface MediaLightboxProps {
  items: readonly LightboxItem[]
  index: number
  open: boolean
  onOpenChange: (open: boolean) => void
  onIndexChange: (index: number) => void
}

function formatBytes(bytes?: number): string {
  if (bytes === undefined || !Number.isFinite(bytes)) return ''
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`
  return `${bytes} B`
}

export function detectLightboxKind(item: LightboxItem): LightboxMediaKind {
  if (item.kind) return item.kind
  const mime = (item.mime ?? '').toLowerCase()
  const lower = item.filename.toLowerCase()
  if (
    mime.startsWith('image/') ||
    /\.(png|jpe?g|webp|gif|avif|bmp|ico|svg)$/.test(lower)
  ) {
    return 'image'
  }
  if (mime === 'text/html' || /\.html?$/.test(lower)) {
    return 'html'
  }
  if (mime === 'text/markdown' || /\.(md|markdown)$/.test(lower)) {
    return 'markdown'
  }
  if (
    mime.startsWith('text/') ||
    mime === 'application/json' ||
    /\.(txt|log|json|jsonl|toml|ya?ml|csv|xml|rs|ts|tsx|js|jsx|css|sh|py|sql)$/.test(lower)
  ) {
    return 'text'
  }
  return 'other'
}

function kindBadgeMeta(kind: LightboxMediaKind): { label: string; tone: StatusPillTone } {
  switch (kind) {
    case 'image':
      return { label: 'IMAGE', tone: 'moss' }
    case 'html':
      return { label: 'HTML', tone: 'primary' }
    case 'markdown':
      return { label: 'MARKDOWN', tone: 'indigo' }
    case 'text':
      return { label: 'TEXT', tone: 'neutral' }
    default:
      return { label: 'FILE', tone: 'neutral' }
  }
}

/**
 * Zero-dependency frosted full-viewport media lightbox (Warm Moss / larry-ui):
 * - Image preview with `.larry-media-frame` crisp inner outline & 1x / 1.5x zoom toggle
 * - HTML preview strictly sandboxed via `<iframe sandbox="" srcDoc={...}>` (zero scripts / zero same-origin)
 * - Markdown / text preview inside an `overscroll-contain` paper reader
 * - Keyboard navigation: Escape, ArrowLeft, ArrowRight, +/-/0 zoom
 * - Zero native `title=` on interactive controls
 */
export function MediaLightbox({
  items,
  index,
  open,
  onOpenChange,
  onIndexChange,
}: Readonly<MediaLightboxProps>) {
  const safeIndex = items.length > 0 ? Math.min(Math.max(index, 0), items.length - 1) : 0
  const current = items[safeIndex] ?? null
  const currentId = current?.id ?? null
  const currentUrl = current?.url ?? null
  const mediaKind = current ? detectLightboxKind(current) : 'other'

  const [zoomed, setZoomed] = useState(false)
  const [imgFailed, setImgFailed] = useState(false)
  const [docContent, setDocContent] = useState<string | null>(null)
  const [docLoading, setDocLoading] = useState(false)
  const [docError, setDocError] = useState<string | null>(null)

  const hasMulti = items.length > 1

  const stepPrev = useCallback(() => {
    if (!hasMulti) return
    onIndexChange((safeIndex - 1 + items.length) % items.length)
  }, [hasMulti, items.length, onIndexChange, safeIndex])

  const stepNext = useCallback(() => {
    if (!hasMulti) return
    onIndexChange((safeIndex + 1) % items.length)
  }, [hasMulti, items.length, onIndexChange, safeIndex])

  const toggleZoom = useCallback(() => {
    if (mediaKind !== 'image' || imgFailed) return
    setZoomed((z) => !z)
  }, [imgFailed, mediaKind])

  // Keep parent `open` state in sync if the underlying items list empties out while open
  useEffect(() => {
    if (open && !current) {
      onOpenChange(false)
    }
  }, [open, current, onOpenChange])

  // Reset transient media view state when switching item or closing
  useEffect(() => {
    setZoomed(false)
    setImgFailed(false)
    setDocContent(null)
    setDocError(null)
  }, [currentId, currentUrl, open])

  // Load HTML / Markdown / Text content via same-origin fetch so SameSite=Strict cookie works
  // and HTML renders safely inside `<iframe sandbox="" srcDoc={...}>` without scripts or origin.
  useEffect(() => {
    if (!open || !currentUrl) return
    if (mediaKind !== 'html' && mediaKind !== 'markdown' && mediaKind !== 'text') return

    const controller = new AbortController()
    setDocLoading(true)
    setDocError(null)
    setDocContent(null)

    fetch(currentUrl, {
      credentials: 'same-origin',
      signal: controller.signal,
    })
      .then(async (res) => {
        if (!res.ok) {
          throw new Error(`HTTP ${res.status}`)
        }
        const text = await res.text()
        if (!controller.signal.aborted) {
          setDocContent(text)
        }
      })
      .catch((err: unknown) => {
        if (controller.signal.aborted) return
        const msg = err instanceof Error ? err.message : '无法加载预览内容'
        setDocError(msg)
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setDocLoading(false)
        }
      })

    return () => controller.abort()
  }, [open, currentId, currentUrl, mediaKind])

  // Keyboard navigation: ArrowLeft / ArrowRight / Zoom (+/- / 0)
  // Escape is natively handled by Radix Dialog.Root
  useEffect(() => {
    if (!open) return
    const onKeyDown = (e: KeyboardEvent) => {
      if (isComposingKey(e)) return
      const tag = (e.target as HTMLElement | null)?.tagName
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return

      if (e.key === 'ArrowLeft') {
        if (hasMulti) {
          e.preventDefault()
          stepPrev()
        }
      } else if (e.key === 'ArrowRight') {
        if (hasMulti) {
          e.preventDefault()
          stepNext()
        }
      } else if (mediaKind === 'image' && !imgFailed) {
        if (e.key === '+' || e.key === '=') {
          e.preventDefault()
          setZoomed(true)
        } else if (e.key === '-' || e.key === '0') {
          e.preventDefault()
          setZoomed(false)
        }
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [open, hasMulti, stepPrev, stepNext, mediaKind, imgFailed])

  if (!current) {
    return null
  }

  const badge = kindBadgeMeta(mediaKind)
  const downloadHref = current.downloadUrl ?? current.url
  const formattedSize = formatBytes(current.sizeBytes)

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay
          data-slot="media-lightbox-overlay"
          className="larry-overlay-backdrop fixed inset-0 z-50 bg-black/75 backdrop-blur-md"
        />
        <Dialog.Content
          data-slot="media-lightbox"
          aria-describedby={undefined}
          className="pointer-events-none fixed inset-0 z-50 flex flex-col justify-between overflow-hidden overscroll-contain p-3 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40 sm:p-5"
        >
          <Dialog.Title className="sr-only">{current.filename}</Dialog.Title>
          <div role="status" aria-live="polite" className="sr-only">
            {open
              ? `${safeIndex + 1} / ${items.length} · ${current.filename}${
                  mediaKind === 'image' ? ` · ${zoomed ? '150%' : '100%'}` : ''
                }`
              : ''}
          </div>

          {/* Floating Top Header Bar */}
          <header className="pointer-events-auto mx-auto flex w-full max-w-6xl items-center justify-between gap-3 rounded-[var(--r-card)] border border-border bg-card/95 px-3.5 py-2.5 text-foreground shadow-[var(--shadow-md)] backdrop-blur-sm">
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
              <StatusPill tone={badge.tone} size="xs">
                {current.badgeLabel ?? badge.label}
              </StatusPill>
              <span className="truncate font-mono text-xs font-semibold text-foreground sm:text-[13px]">
                {current.filename}
              </span>
              {formattedSize && (
                <span className="font-mono text-[11px] text-muted-foreground tabular-nums">
                  {formattedSize}
                </span>
              )}
              {current.channelOrScope && (
                <span className="hidden text-[11px] text-muted-foreground sm:inline">
                  · {current.channelOrScope}
                </span>
              )}
              {current.timestamp && (
                <span className="hidden font-mono text-[11px] text-subtle tabular-nums md:inline">
                  · {current.timestamp}
                </span>
              )}
              {hasMulti && (
                <span className="rounded-full border border-border bg-surface-stage px-2 py-0.5 font-mono text-[10.5px] font-semibold text-muted-foreground tabular-nums">
                  {safeIndex + 1} / {items.length}
                </span>
              )}
            </div>

            <div className="flex shrink-0 items-center gap-1.5">
              {mediaKind === 'image' && !imgFailed && (
                <button
                  type="button"
                  aria-label={zoomed ? '还原图片至 1x' : '放大图片至 1.5x'}
                  onClick={toggleZoom}
                  className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-medium text-foreground transition-colors hover:border-border-control hover:bg-surface-stage"
                >
                  {zoomed ? (
                    <RiZoomOutLine className="size-3.5" aria-hidden="true" />
                  ) : (
                    <RiZoomInLine className="size-3.5" aria-hidden="true" />
                  )}
                  <span className="font-mono tabular-nums">{zoomed ? '1.5x' : '1x'}</span>
                </button>
              )}

              <a
                href={downloadHref}
                download={current.filename}
                aria-label={`下载 ${current.filename}`}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-semibold text-foreground transition-colors hover:border-border-control hover:bg-surface-stage"
              >
                <RiDownload2Line className="size-3.5" aria-hidden="true" />
                <span className="hidden sm:inline">下载</span>
              </a>

              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label="关闭灯箱预览"
                  className="touch-target-44 inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
                >
                  <RiCloseLine className="size-4" aria-hidden="true" />
                </button>
              </Dialog.Close>
            </div>
          </header>

          {/* Main Preview Stage */}
          <div className="relative my-3 flex min-h-0 flex-1 items-center justify-center">
            {hasMulti && (
              <button
                type="button"
                aria-label="预览上一项"
                onClick={stepPrev}
                className="pointer-events-auto absolute left-0 z-10 inline-flex size-10 cursor-pointer items-center justify-center rounded-full border border-border bg-card/90 text-foreground shadow-[var(--shadow-md)] transition-colors hover:border-border-control hover:bg-card sm:left-2"
              >
                <RiArrowLeftSLine className="size-5" aria-hidden="true" />
              </button>
            )}

            <div
              className={[
                'pointer-events-auto flex max-h-full w-full max-w-5xl overflow-auto overscroll-contain px-2 sm:px-12',
                mediaKind === 'image' && zoomed && !imgFailed
                  ? 'h-full items-start justify-start'
                  : 'items-center justify-center',
              ].join(' ')}
            >
              {mediaKind === 'image' ? (
                imgFailed ? (
                  <div className="w-full max-w-lg rounded-[var(--r-panel)] border border-border bg-card p-6 text-center shadow-[var(--shadow-md)]">
                    <div className="mx-auto mb-3 inline-flex size-12 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
                      <RiImageLine className="size-6" aria-hidden="true" />
                    </div>
                    <div className="font-mono text-sm font-semibold text-foreground">
                      {current.filename}
                    </div>
                    <p className="mt-2 mb-0 text-xs leading-relaxed text-muted-foreground">
                      {current.summary || '当前环境未挂载原始图像文件，可连接本地 Daemon 后直接查看高清图像。'}
                    </p>
                  </div>
                ) : (
                  <button
                    type="button"
                    aria-label={zoomed ? '点击还原图片尺寸' : '点击放大图片至 1.5 倍'}
                    onClick={toggleZoom}
                    className={[
                      'm-auto rounded-[var(--r-panel)] bg-transparent p-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40',
                      zoomed
                        ? 'block w-[150%] max-w-none shrink-0 cursor-zoom-out'
                        : 'inline-flex max-w-full cursor-zoom-in items-center justify-center',
                    ].join(' ')}
                  >
                    <img
                      src={current.url}
                      alt={current.filename}
                      onError={() => setImgFailed(true)}
                      className={[
                        'larry-media-frame block rounded-[var(--r-panel)] shadow-xl outline-1 -outline-offset-1 outline-[oklch(0_0_0_/_0.1)] dark:outline-[oklch(1_0_0_/_0.1)]',
                        zoomed
                          ? 'h-auto w-full max-w-none'
                          : 'max-h-[72dvh] max-w-full object-contain',
                      ].join(' ')}
                    />
                  </button>
                )
              ) : mediaKind === 'html' ? (
                <div className="flex h-[74dvh] w-full flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-card shadow-[var(--shadow-md)]">
                  <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border bg-surface-stage px-3.5 py-2 text-[11px] text-muted-foreground">
                    <span className="inline-flex items-center gap-1.5 font-medium text-moss-ink">
                      <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
                      <span>安全沙箱只读预览 · 已禁用脚本与同源访问</span>
                    </span>
                    {current.relPath && (
                      <span className="hidden truncate font-mono text-subtle sm:inline">
                        {current.relPath}
                      </span>
                    )}
                  </div>
                  {docLoading ? (
                    <div className="flex flex-1 items-center justify-center p-6">
                      <div className="larry-shimmer h-full w-full rounded-[var(--r-control)]" />
                    </div>
                  ) : docContent !== null ? (
                    <iframe
                      title={`安全沙箱预览 ${current.filename}`}
                      sandbox=""
                      srcDoc={docContent}
                      className="h-full w-full flex-1 border-0 bg-white"
                    />
                  ) : (
                    <div className="flex flex-1 flex-col items-center justify-center gap-2.5 p-6 text-center">
                      <RiFileCodeLine className="size-7 text-primary" aria-hidden="true" />
                      <div className="font-mono text-sm font-semibold text-foreground">
                        {current.filename}
                      </div>
                      <p className="max-w-md text-xs leading-relaxed text-muted-foreground">
                        {current.summary ||
                          `暂时无法读取 HTML 正文（${docError ?? '本地文件不可达'}），可使用右上角按钮下载查看。`}
                      </p>
                    </div>
                  )}
                </div>
              ) : mediaKind === 'markdown' || mediaKind === 'text' ? (
                <div className="flex max-h-[74dvh] w-full flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-card shadow-[var(--shadow-md)]">
                  <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border bg-surface-stage px-4 py-2 text-[11px] text-muted-foreground">
                    <span className="inline-flex items-center gap-1.5 font-medium text-foreground">
                      <RiFileTextLine className="size-3.5 text-primary" aria-hidden="true" />
                      <span>只读文本预览</span>
                    </span>
                    <span className="font-mono text-subtle">
                      {current.mime ?? (mediaKind === 'markdown' ? 'text/markdown' : 'text/plain')}
                    </span>
                  </div>
                  <div className="scrollbar-slim flex-1 overflow-auto overscroll-contain p-4 sm:p-5">
                    {docLoading ? (
                      <div className="space-y-2.5">
                        <div className="larry-shimmer h-4 w-2/3 rounded" />
                        <div className="larry-shimmer h-4 w-full rounded" />
                        <div className="larry-shimmer h-4 w-5/6 rounded" />
                      </div>
                    ) : docContent !== null ? (
                      <pre className="m-0 font-mono text-xs leading-relaxed whitespace-pre-wrap break-words text-foreground">
                        {docContent}
                      </pre>
                    ) : (
                      <div className="space-y-2 py-8 text-center">
                        <div className="font-mono text-sm font-semibold text-foreground">
                          {current.filename}
                        </div>
                        <p className="mx-auto max-w-md text-xs leading-relaxed text-muted-foreground">
                          {current.summary ||
                            `未能拉取原文（${docError ?? '本地文件不可达'}），请通过下载按钮获取完整文件。`}
                        </p>
                      </div>
                    )}
                  </div>
                </div>
              ) : (
                <div className="w-full max-w-md rounded-[var(--r-panel)] border border-border bg-card p-6 text-center shadow-[var(--shadow-md)]">
                  <div className="mx-auto mb-3 inline-flex size-12 items-center justify-center rounded-full border border-border bg-surface-stage text-muted-foreground">
                    <RiFileTextLine className="size-6" aria-hidden="true" />
                  </div>
                  <div className="font-mono text-sm font-semibold text-foreground">
                    {current.filename}
                  </div>
                  <p className="mt-2 text-xs leading-relaxed text-muted-foreground">
                    {current.summary || '该格式暂不支持内联预览，请点击下载查看原件。'}
                  </p>
                  <a
                    href={downloadHref}
                    download={current.filename}
                    className="mt-4 inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
                  >
                    <RiDownload2Line className="size-3.5" aria-hidden="true" />
                    <span>下载文件</span>
                  </a>
                </div>
              )}
            </div>

            {hasMulti && (
              <button
                type="button"
                aria-label="预览下一项"
                onClick={stepNext}
                className="pointer-events-auto absolute right-0 z-10 inline-flex size-10 cursor-pointer items-center justify-center rounded-full border border-border bg-card/90 text-foreground shadow-[var(--shadow-md)] transition-colors hover:border-border-control hover:bg-card sm:right-2"
              >
                <RiArrowRightSLine className="size-5" aria-hidden="true" />
              </button>
            )}
          </div>

          {/* Floating Bottom Caption / Shortcut Hints */}
          <footer className="pointer-events-auto mx-auto flex w-full max-w-6xl flex-wrap items-center justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card/95 px-4 py-2 text-xs text-muted-foreground shadow-[var(--shadow-md)] backdrop-blur-sm">
            <p className="m-0 min-w-0 flex-1 truncate text-foreground">
              {current.summary || current.relPath || current.filename}
            </p>
            <div className="flex shrink-0 items-center gap-2 font-mono text-[11px] text-subtle">
              <span>Esc 关闭</span>
              {hasMulti && <span>· ←/→ 切换</span>}
              {mediaKind === 'image' && !imgFailed && <span>· 点击/± 缩放</span>}
            </div>
          </footer>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
