import {
  RiDownload2Line,
  RiFileCodeLine,
  RiFileLine,
  RiFileTextLine,
  RiImageLine,
  RiShieldCheckLine,
} from '@remixicon/react'
import { useEffect, useMemo, useState, type CSSProperties } from 'react'
import Lightbox, { type GenericSlide, type Slide, type SlideImage } from 'yet-another-react-lightbox'
import Fullscreen from 'yet-another-react-lightbox/plugins/fullscreen'
import Thumbnails from 'yet-another-react-lightbox/plugins/thumbnails'
import 'yet-another-react-lightbox/plugins/thumbnails.css'
import Zoom from 'yet-another-react-lightbox/plugins/zoom'
import 'yet-another-react-lightbox/styles.css'
import { formatBytes as formatByteSize } from '../../lib/format'
import { MarkdownView } from './MarkdownView'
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
  width?: number | null
  height?: number | null
}

export interface MediaLightboxProps {
  items: readonly LightboxItem[]
  index: number
  open: boolean
  onOpenChange: (open: boolean) => void
  onIndexChange: (index: number) => void
}

interface MossDocumentSlide extends GenericSlide {
  type: 'document'
  mossItem: LightboxItem
  mossKind: Exclude<LightboxMediaKind, 'image'>
}

declare module 'yet-another-react-lightbox' {
  interface SlideTypes {
    document: MossDocumentSlide
  }
}

function formatBytes(bytes?: number): string {
  return formatByteSize(bytes, { emptyFallback: '' })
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

function buildDescriptionLine(item: LightboxItem): string {
  const parts: string[] = []
  const size = formatBytes(item.sizeBytes)
  if (size) parts.push(size)
  if (item.channelOrScope) parts.push(item.channelOrScope)
  if (item.timestamp) parts.push(item.timestamp)
  if (item.summary) parts.push(item.summary)
  else if (item.relPath) parts.push(item.relPath)
  return parts.join(' · ')
}

function DocumentSlideStage({
  item,
  kind,
}: Readonly<{
  item: LightboxItem
  kind: Exclude<LightboxMediaKind, 'image'>
}>) {
  const [docContent, setDocContent] = useState<string | null>(null)
  const [docLoading, setDocLoading] = useState(false)
  const [docError, setDocError] = useState<string | null>(null)

  const badge = kindBadgeMeta(kind)
  const downloadHref = item.downloadUrl ?? item.url
  const formattedSize = formatBytes(item.sizeBytes)

  useEffect(() => {
    if (kind !== 'html' && kind !== 'markdown' && kind !== 'text') {
      setDocContent(null)
      setDocError(null)
      setDocLoading(false)
      return
    }

    const controller = new AbortController()
    setDocLoading(true)
    setDocError(null)
    setDocContent(null)

    fetch(item.url, {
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
        setDocError(err instanceof Error ? err.message : '无法加载预览内容')
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setDocLoading(false)
        }
      })

    return () => controller.abort()
  }, [item.id, item.url, kind])

  const stopSlidePropagation = (e: { stopPropagation: () => void }) => {
    e.stopPropagation()
  }

  if (kind === 'html') {
    return (
      <div
        onWheel={stopSlidePropagation}
        onPointerDown={stopSlidePropagation}
        className="flex h-[min(78dvh,820px)] w-[min(92vw,1080px)] flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-card text-foreground shadow-[var(--shadow-md)]"
      >
        <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border bg-surface-stage px-4 py-2 text-xs text-muted-foreground">
          <div className="flex min-w-0 items-center gap-2">
            <StatusPill tone={badge.tone} size="xs">
              {item.badgeLabel ?? badge.label}
            </StatusPill>
            <span className="truncate font-mono font-semibold text-foreground">{item.filename}</span>
            <span className="hidden items-center gap-1 font-medium text-moss-ink sm:inline-flex">
              <RiShieldCheckLine className="size-3.5" aria-hidden="true" />
              <span>安全沙箱只读预览 · 已禁用脚本与同源访问</span>
            </span>
          </div>
          {item.relPath && (
            <span className="hidden truncate font-mono text-xs text-subtle md:inline">
              {item.relPath}
            </span>
          )}
        </div>

        {docLoading ? (
          <div className="flex flex-1 items-center justify-center p-6">
            <div className="larry-shimmer h-full w-full rounded-[var(--r-control)]" />
          </div>
        ) : docContent !== null ? (
          <iframe
            title={`安全沙箱预览 ${item.filename}`}
            sandbox=""
            srcDoc={docContent}
            className="h-full w-full flex-1 border-0 bg-[oklch(0.99_0_0)] [color-scheme:light]"
          />
        ) : (
          <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
            <span className="inline-flex size-12 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink">
              <RiFileCodeLine className="size-6" aria-hidden="true" />
            </span>
            <div className="font-mono text-sm font-semibold text-foreground">{item.filename}</div>
            <p className="m-0 max-w-md text-xs leading-relaxed text-muted-foreground">
              {item.summary ||
                `暂时无法读取 HTML 正文（${docError ?? '本地文件不可达'}），可使用下载按钮获取完整文件。`}
            </p>
            <a
              href={downloadHref}
              download={item.filename}
              className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-[background-color,transform] duration-150 ease-out hover:bg-primary-hover active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiDownload2Line className="size-3.5" aria-hidden="true" />
              <span>下载 HTML 原件</span>
            </a>
          </div>
        )}
      </div>
    )
  }

  if (kind === 'markdown') {
    return (
      <div
        onWheel={stopSlidePropagation}
        onPointerDown={stopSlidePropagation}
        className="flex max-h-[min(78dvh,820px)] w-[min(92vw,900px)] flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-card text-foreground shadow-[var(--shadow-md)]"
      >
        <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border bg-surface-stage px-4 py-2.5 text-xs text-muted-foreground">
          <div className="flex min-w-0 items-center gap-2">
            <StatusPill tone={badge.tone} size="xs">
              {item.badgeLabel ?? badge.label}
            </StatusPill>
            <span className="truncate font-mono font-semibold text-foreground">{item.filename}</span>
          </div>
          <div className="flex shrink-0 items-center gap-2 font-mono text-xs text-subtle tabular-nums">
            {formattedSize && <span>{formattedSize}</span>}
            {item.timestamp && <span>{item.timestamp}</span>}
          </div>
        </div>

        <div
          tabIndex={0}
          role="region"
          aria-label={item.filename}
          className="scrollbar-slim flex-1 overflow-y-auto overscroll-contain px-6 py-5 outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/40 sm:px-8 sm:py-6"
        >
          {docLoading ? (
            <div className="space-y-3">
              <div className="larry-shimmer h-5 w-1/2 rounded" />
              <div className="larry-shimmer h-4 w-full rounded" />
              <div className="larry-shimmer h-4 w-5/6 rounded" />
              <div className="larry-shimmer h-4 w-4/5 rounded" />
            </div>
          ) : docContent !== null ? (
            <MarkdownView content={docContent} />
          ) : (
            <div className="space-y-2.5 py-8 text-center">
              <div className="font-mono text-sm font-semibold text-foreground">{item.filename}</div>
              <p className="mx-auto m-0 max-w-md text-xs leading-relaxed text-muted-foreground">
                {item.summary ||
                  `未能拉取 Markdown 原文（${docError ?? '本地文件不可达'}），请通过下载按钮获取原件。`}
              </p>
            </div>
          )}
        </div>
      </div>
    )
  }

  if (kind === 'text') {
    return (
      <div
        onWheel={stopSlidePropagation}
        onPointerDown={stopSlidePropagation}
        className="flex max-h-[min(78dvh,820px)] w-[min(92vw,960px)] flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-card text-foreground shadow-[var(--shadow-md)]"
      >
        <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border bg-surface-stage px-4 py-2.5 text-xs text-muted-foreground">
          <div className="flex min-w-0 items-center gap-2">
            <StatusPill tone={badge.tone} size="xs">
              {item.badgeLabel ?? badge.label}
            </StatusPill>
            <span className="truncate font-mono font-semibold text-foreground">{item.filename}</span>
          </div>
          <div className="flex shrink-0 items-center gap-2 font-mono text-xs text-subtle">
            <span>{item.mime ?? 'text/plain'}</span>
            {formattedSize && <span className="tabular-nums">· {formattedSize}</span>}
          </div>
        </div>

        <div
          tabIndex={0}
          role="region"
          aria-label={item.filename}
          className="scrollbar-slim flex-1 overflow-auto overscroll-contain p-4 outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/40 sm:p-5"
        >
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
            <div className="space-y-3 py-8 text-center">
              <div className="font-mono text-sm font-semibold text-foreground">{item.filename}</div>
              <p className="mx-auto m-0 max-w-md text-xs leading-relaxed text-muted-foreground">
                {item.summary ||
                  `未能拉取原文（${docError ?? '本地文件不可达'}），请通过下载按钮获取完整文件。`}
              </p>
              <a
                href={downloadHref}
                download={item.filename}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-[background-color,transform] duration-150 ease-out hover:bg-primary-hover active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiDownload2Line className="size-3.5" aria-hidden="true" />
                <span>下载原件</span>
              </a>
            </div>
          )}
        </div>
      </div>
    )
  }

  return (
    <div
      onPointerDown={stopSlidePropagation}
      className="w-[min(92vw,460px)] rounded-[var(--r-panel)] border border-border bg-card p-6 text-center text-foreground shadow-[var(--shadow-md)]"
    >
      <div className="mx-auto mb-3 inline-flex size-12 items-center justify-center rounded-full border border-border bg-surface-stage text-muted-foreground">
        <RiFileLine className="size-6" aria-hidden="true" />
      </div>
      <div className="flex items-center justify-center gap-2">
        <StatusPill tone={badge.tone} size="xs">
          {item.badgeLabel ?? badge.label}
        </StatusPill>
        {formattedSize && (
          <span className="font-mono text-xs text-muted-foreground tabular-nums">{formattedSize}</span>
        )}
      </div>
      <div className="mt-2.5 break-all font-mono text-sm font-semibold text-foreground">
        {item.filename}
      </div>
      {item.mime && (
        <div className="mt-1 font-mono text-xs text-subtle">{item.mime}</div>
      )}
      <p className="mt-2.5 mb-0 text-xs leading-relaxed text-muted-foreground">
        {item.summary || '该格式暂不支持内联预览，请点击下方按钮下载查看原件。'}
      </p>
      <a
        href={downloadHref}
        download={item.filename}
        className="mt-4 inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-[background-color,transform] duration-150 ease-out hover:bg-primary-hover active:scale-[0.96] motion-reduce:active:scale-100"
      >
        <RiDownload2Line className="size-3.5" aria-hidden="true" />
        <span>下载文件</span>
      </a>
    </div>
  )
}

function DocumentThumbnailTile({
  kind,
  label,
}: Readonly<{
  kind: Exclude<LightboxMediaKind, 'image'>
  label: string
}>) {
  return (
    <div className="flex size-full flex-col items-center justify-center gap-1 bg-surface-stage px-1 text-center">
      {kind === 'html' ? (
        <RiFileCodeLine className="size-4.5 text-primary" aria-hidden="true" />
      ) : kind === 'markdown' ? (
        <RiFileTextLine className="size-4.5 text-indigo" aria-hidden="true" />
      ) : kind === 'text' ? (
        <RiFileTextLine className="size-4.5 text-muted-foreground" aria-hidden="true" />
      ) : (
        <RiFileLine className="size-4.5 text-muted-foreground" aria-hidden="true" />
      )}
      <span className="max-w-full truncate font-mono text-xs font-semibold text-foreground">
        {label}
      </span>
    </div>
  )
}

const LIGHTBOX_ROOT_VARS = {
  '--yarl__portal_zindex': 60,
  '--yarl__color_backdrop': 'oklch(0.11 0.006 260 / 0.92)',
  '--yarl__container_background_color': 'oklch(0.11 0.006 260 / 0.92)',
  '--yarl__color_button': 'oklch(0.95 0 0 / 0.86)',
  '--yarl__color_button_active': 'oklch(1 0 0)',
  '--yarl__color_button_disabled': 'oklch(0.95 0 0 / 0.28)',
  '--yarl__thumbnails_container_background_color': 'oklch(0.09 0.006 260 / 0.92)',
  '--yarl__thumbnails_thumbnail_background': 'oklch(0.18 0.006 260)',
  '--yarl__thumbnails_thumbnail_border_color': 'oklch(1 0 0 / 0.14)',
  '--yarl__thumbnails_thumbnail_active_border_color': 'var(--primary)',
  '--yarl__thumbnails_vignette_size': '0px',
} as CSSProperties & Record<`--yarl__${string}`, string | number>

const LIGHTBOX_LABELS = {
  Previous: '上一项',
  Next: '下一项',
  Close: '关闭预览',
  Lightbox: '媒体灯箱预览',
  'Photo gallery': '媒体画廊',
  'Zoom in': '放大',
  'Zoom out': '缩小',
  'Enter Fullscreen': '全屏',
  'Exit Fullscreen': '退出全屏',
}

/**
 * Full-featured media lightbox powered by `yet-another-react-lightbox`:
 * - Strictly finite carousel (`finite: true`): zero infinite wraparound and exact 1:1 thumbnail count
 * - Smooth focal wheel / pinch / double-click zoom (`maxZoomPixelRatio: 4`, `scrollToZoom: true`)
 * - Non-overlapping top-left frosted filename + counter pill and bottom metadata strip
 * - Custom `render.slide` for strictly sandboxed HTML (`sandbox=""`), Markdown paper reader (`MarkdownView`),
 *   monospace text/log reader, and downloadable binary metadata card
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

  useEffect(() => {
    if (open && items.length === 0) {
      onOpenChange(false)
    }
  }, [open, items.length, onOpenChange])

  const slides = useMemo<Slide[]>(
    () =>
      items.map((item) => {
        const kind = detectLightboxKind(item)
        if (kind === 'image') {
          const imgSlide: SlideImage = {
            type: 'image',
            src: item.url,
            alt: item.filename,
            ...(item.width && item.width > 0 ? { width: item.width } : {}),
            ...(item.height && item.height > 0 ? { height: item.height } : {}),
          }
          return imgSlide
        }
        const docSlide: MossDocumentSlide = {
          type: 'document',
          mossItem: item,
          mossKind: kind,
        }
        return docSlide
      }),
    [items],
  )

  if (items.length === 0 || !current) {
    return null
  }

  const downloadHref = current.downloadUrl ?? current.url
  const currentMeta = buildDescriptionLine(current)
  const showThumbs = items.length > 1

  return (
    <Lightbox
      open={open}
      close={() => onOpenChange(false)}
      index={safeIndex}
      slides={slides}
      plugins={[Zoom, Thumbnails, Fullscreen]}
      labels={LIGHTBOX_LABELS}
      styles={{ root: LIGHTBOX_ROOT_VARS }}
      controller={{
        closeOnBackdropClick: true,
        closeOnEscape: true,
      }}
      carousel={{
        finite: true,
        padding: '52px',
      }}
      zoom={{
        maxZoomPixelRatio: 4,
        scrollToZoom: true,
        doubleClickMaxStops: 2,
        zoomInMultiplier: 2,
      }}
      thumbnails={{
        position: 'bottom',
        width: 76,
        height: 50,
        border: 2,
        borderRadius: 10,
        padding: 0,
        gap: 10,
        showToggle: false,
        hidden: !showThumbs,
      }}
      toolbar={{
        buttons: [
          <a
            key="moss-download"
            href={downloadHref}
            download={current.filename}
            aria-label={`下载 ${current.filename}`}
            className="yarl__button inline-flex cursor-pointer items-center justify-center"
          >
            <RiDownload2Line className="size-5" aria-hidden="true" />
          </a>,
          'close',
        ],
      }}
      on={{
        view: ({ index: nextIdx }) => {
          if (nextIdx !== safeIndex) {
            onIndexChange(nextIdx)
          }
        },
      }}
      render={{
        controls: () => (
          <>
            {/* Top-left frosted header pill: crisp counter + filename (zero overlap) */}
            <div
              data-slot="lightbox-header-pill"
              className="pointer-events-none fixed top-3.5 left-4 z-10 flex max-w-[min(56vw,440px)] items-center gap-2 rounded-full border border-[oklch(1_0_0_/_0.14)] bg-[oklch(0.14_0.008_260_/_0.78)] px-3 py-1.5 text-xs text-[oklch(0.98_0_0)] shadow-md backdrop-blur-md"
            >
              <span className="shrink-0 rounded-full bg-[oklch(1_0_0_/_0.14)] px-2 py-0.5 font-mono text-xs font-semibold tabular-nums">
                {safeIndex + 1} / {items.length}
              </span>
              <span className="truncate font-mono text-xs font-medium">
                {current.filename}
              </span>
            </div>

            {/* Bottom floating frosted caption pill (clears thumbnail dock cleanly) */}
            {currentMeta && (
              <div
                data-slot="lightbox-caption-pill"
                className={[
                  'pointer-events-none fixed left-1/2 z-10 max-w-[min(90vw,680px)] -translate-x-1/2 truncate rounded-full border border-[oklch(1_0_0_/_0.12)] bg-[oklch(0.13_0.008_260_/_0.78)] px-3.5 py-1.5 font-mono text-xs text-[oklch(0.92_0_0_/_0.9)] shadow-md backdrop-blur-md',
                  showThumbs ? 'bottom-[82px]' : 'bottom-5',
                ].join(' ')}
              >
                {currentMeta}
              </div>
            )}
          </>
        ),
        slide: ({ slide }) => {
          if (slide.type === 'document') {
            return <DocumentSlideStage item={slide.mossItem} kind={slide.mossKind} />
          }
          return undefined
        },
        thumbnail: ({ slide }) => {
          if (slide.type === 'document') {
            const badge = kindBadgeMeta(slide.mossKind)
            return (
              <DocumentThumbnailTile
                kind={slide.mossKind}
                label={slide.mossItem.badgeLabel ?? badge.label}
              />
            )
          }
          return undefined
        },
        iconError: () => (
          <div className="flex flex-col items-center gap-2 rounded-[var(--r-panel)] border border-border bg-card px-6 py-5 text-center text-foreground shadow-[var(--shadow-md)]">
            <span className="inline-flex size-10 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
              <RiImageLine className="size-5" aria-hidden="true" />
            </span>
            <div className="font-mono text-xs font-semibold">{current.filename}</div>
            <p className="m-0 max-w-xs text-xs leading-relaxed text-muted-foreground">
              当前环境未挂载原始图像文件，连接本地 Daemon 后可直接查看高清原图。
            </p>
          </div>
        ),
      }}
    />
  )
}
