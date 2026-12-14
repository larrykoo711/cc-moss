import {
  RiAddLine,
  RiCloseLine,
  RiDownload2Line,
  RiEyeLine,
  RiFileCodeLine,
  RiFileTextLine,
  RiGalleryView2,
  RiImageLine,
  RiLayoutMasonryLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { MossTooltip, StatusPill, type StatusPillTone } from '../../components/larry-ui'
import {
  MediaLightbox,
  type LightboxItem,
  type LightboxMediaKind,
} from '../../components/larry-ui/MediaLightbox'
import type { DeliverableItem } from '../../lib/types'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'

export interface OutboxGalleryProps {
  botName?: string
  items: readonly DeliverableItem[]
  loading?: boolean
}

type KindFilter = 'ALL' | 'html' | 'md' | 'canvas' | 'image'

const PAGE_SIZE = 24

function normalizeKind(kind: string, filename: string): Exclude<KindFilter, 'ALL'> {
  const k = kind.toLowerCase()
  const lower = filename.toLowerCase()
  if (k === 'html' || /\.html?$/.test(lower)) return 'html'
  if (k === 'canvas') return 'canvas'
  if (k === 'image' || k === 'png' || /\.(png|jpe?g|webp|gif|avif|svg)$/.test(lower)) return 'image'
  return 'md'
}

const KIND_META: Record<
  Exclude<KindFilter, 'ALL'>,
  { label: string; tone: StatusPillTone; lightboxKind: LightboxMediaKind }
> = {
  html: { label: 'HTML', tone: 'primary', lightboxKind: 'html' },
  md: { label: 'Markdown', tone: 'neutral', lightboxKind: 'markdown' },
  canvas: { label: 'Canvas', tone: 'indigo', lightboxKind: 'markdown' },
  image: { label: 'Image', tone: 'moss', lightboxKind: 'image' },
}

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

function resolveColumnCount(width: number): number {
  if (width >= 1400) return 4
  if (width >= 1000) return 3
  if (width >= 620) return 2
  return 1
}

function estimateNormalizedHeight(
  item: DeliverableItem,
  kind: Exclude<KindFilter, 'ALL'>,
  measuredRatio?: number,
): number {
  if (kind === 'image') {
    if (measuredRatio && measuredRatio > 0.25 && measuredRatio < 4) {
      return 1 / measuredRatio + 0.14
    }
    if (item.width && item.height && item.width > 0 && item.height > 0) {
      const ratio = Math.min(3.5, Math.max(0.35, item.width / item.height))
      return 1 / ratio + 0.14
    }
    return 0.88
  }
  const summaryLen = (item.summary ?? '').length
  if (summaryLen > 120) return 0.92
  if (summaryLen > 60) return 0.8
  return 0.68
}

interface MasonryImageCardProps {
  item: DeliverableItem
  measuredRatio?: number
  onAspectMeasured: (id: string, ratio: number) => void
  onOpen: () => void
}

function MasonryImageCard({
  item,
  measuredRatio,
  onAspectMeasured,
  onOpen,
}: Readonly<MasonryImageCardProps>) {
  const [imgFailed, setImgFailed] = useState(false)

  const knownRatio =
    measuredRatio ??
    (item.width && item.height && item.width > 0 && item.height > 0
      ? item.width / item.height
      : undefined)

  if (imgFailed) {
    return (
      <MasonryDocumentCard item={item} kind="image" onOpen={onOpen} />
    )
  }

  return (
    <article
      data-slot="deliverable-card"
      data-kind="image"
      className="group relative overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-border-control hover:shadow-[var(--shadow-hover)]"
    >
      <button
        type="button"
        onClick={onOpen}
        aria-label={`预览图片 ${item.filename}`}
        className="block w-full cursor-pointer overflow-hidden bg-surface-stage text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/50"
        style={knownRatio ? { aspectRatio: String(knownRatio) } : undefined}
      >
        <img
          src={item.preview_url}
          alt={item.filename}
          loading="lazy"
          decoding="async"
          onLoad={(e) => {
            const img = e.currentTarget
            if (img.naturalWidth > 0 && img.naturalHeight > 0) {
              const r = img.naturalWidth / img.naturalHeight
              if (!measuredRatio || Math.abs(measuredRatio - r) > 0.04) {
                onAspectMeasured(item.id, r)
              }
            }
          }}
          onError={() => setImgFailed(true)}
          className="larry-media-frame block h-auto w-full object-cover transition-transform duration-200 delay-0 group-hover:scale-[1.02] group-hover:delay-[90ms]"
        />
      </button>

      {/* Top Subtle Status Pill (visible on hover / touch) */}
      <div className="pointer-events-none absolute inset-x-2.5 top-2.5 flex items-center justify-between gap-2 opacity-0 transition-opacity duration-150 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] group-focus-within:opacity-100 group-focus-within:delay-0 [@media(hover:none)]:opacity-100">
        <StatusPill tone="moss" size="xs">
          Image
        </StatusPill>
        <span className="rounded-full bg-[oklch(0.12_0_0_/_0.66)] px-2 py-0.5 font-mono text-[10.5px] font-medium text-[oklch(0.98_0_0)] backdrop-blur-sm tabular-nums">
          {formatBytes(item.size_bytes)}
        </span>
      </div>

      {/* Bottom Frosted Editorial Overlay */}
      <div className="pointer-events-none absolute inset-x-0 bottom-0 flex flex-col justify-end bg-gradient-to-t from-[oklch(0.1_0_0_/_0.84)] via-[oklch(0.1_0_0_/_0.46)] to-transparent px-3 pt-10 pb-2.5 opacity-0 transition-opacity duration-150 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] group-focus-within:opacity-100 group-focus-within:delay-0 [@media(hover:none)]:opacity-100">
        <div className="truncate font-mono text-xs font-semibold text-[oklch(0.98_0_0)]">
          {item.filename}
        </div>
        <div className="mt-1.5 flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-1.5 text-[11px] text-[oklch(0.9_0_0_/_0.85)]">
            <span className="truncate rounded-[var(--r-micro)] bg-[oklch(1_0_0_/_0.14)] px-1.5 py-0.5 font-medium backdrop-blur-xs">
              {item.channel}
            </span>
            <span className="shrink-0 font-mono text-[10.5px] tabular-nums">
              {formatStamp(item.created_at)}
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            <span
              aria-hidden="true"
              className="inline-flex h-6.5 items-center gap-1 rounded-[var(--r-micro)] bg-primary px-2 text-[11px] font-semibold text-primary-foreground shadow-xs"
            >
              <RiEyeLine className="size-3" aria-hidden="true" />
              <span>预览</span>
            </span>
            <MossTooltip content={`下载 ${item.filename}`}>
              <a
                href={item.download_url}
                download={item.filename}
                onClick={(e) => e.stopPropagation()}
                aria-label={`下载 ${item.filename}`}
                className="pointer-events-auto inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border border-[oklch(1_0_0_/_0.22)] bg-[oklch(0.15_0_0_/_0.65)] text-[oklch(0.98_0_0)] backdrop-blur-xs transition-colors hover:bg-[oklch(0.22_0_0_/_0.85)]"
              >
                <RiDownload2Line className="size-3.5" aria-hidden="true" />
              </a>
            </MossTooltip>
          </div>
        </div>
      </div>
    </article>
  )
}

function MasonryDocumentCard({
  item,
  kind,
  onOpen,
}: Readonly<{
  item: DeliverableItem
  kind: Exclude<KindFilter, 'ALL'>
  onOpen: () => void
}>) {
  const meta = KIND_META[kind]

  const headerTint =
    kind === 'html'
      ? 'bg-primary-soft/65 border-primary-border/50'
      : kind === 'canvas'
        ? 'bg-indigo-soft/70 border-indigo-border/50'
        : kind === 'image'
          ? 'bg-moss-soft/70 border-moss-border/50'
          : 'bg-surface-stage/85 border-border'

  return (
    <article
      data-slot="deliverable-card"
      data-kind={kind}
      className="group relative flex flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-border-control hover:shadow-[var(--shadow-hover)]"
    >
      <button
        type="button"
        onClick={onOpen}
        className="flex flex-1 cursor-pointer flex-col text-left after:absolute after:inset-0 after:content-[''] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/40"
      >
        {/* Type-Tinted Editorial Header */}
        <div
          className={[
            'flex items-center justify-between gap-2 border-b px-3.5 py-2.5',
            headerTint,
          ].join(' ')}
        >
          <div className="flex items-center gap-2">
            <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card shadow-[var(--shadow-sm)]">
              {kind === 'html' ? (
                <RiFileCodeLine className="size-3.5 text-primary" aria-hidden="true" />
              ) : kind === 'canvas' ? (
                <RiLayoutMasonryLine className="size-3.5 text-indigo" aria-hidden="true" />
              ) : kind === 'image' ? (
                <RiImageLine className="size-3.5 text-moss" aria-hidden="true" />
              ) : (
                <RiFileTextLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
              )}
            </span>
            <StatusPill tone={meta.tone} size="xs">
              {meta.label}
            </StatusPill>
          </div>
          <div className="flex items-center gap-1.5">
            <StatusPill tone="moss" size="xs">
              已送达
            </StatusPill>
            <span className="font-mono text-[10.5px] text-muted-foreground tabular-nums">
              {formatBytes(item.size_bytes)}
            </span>
          </div>
        </div>

        {/* Clean Editorial Body */}
        <div className="space-y-2 p-3.5">
          <div className="break-words font-mono text-[13px] font-semibold leading-snug text-foreground">
            {item.filename}
          </div>
          <p className="m-0 line-clamp-5 text-xs leading-relaxed text-muted-foreground">
            {item.summary || '已完成交付并归档于本地 outbox/，点击打开全屏阅读与预览。'}
          </p>
          {item.rel_path && (
            <div className="truncate font-mono text-[10.5px] text-subtle">{item.rel_path}</div>
          )}
        </div>
      </button>

      {/* Footer Metadata & Actions */}
      <div className="flex items-center justify-between gap-2 border-t border-border bg-surface-stage/40 px-3.5 py-2 text-[11px] text-muted-foreground">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="truncate font-medium text-foreground">{item.channel}</span>
          <span className="text-subtle">·</span>
          <span className="shrink-0 font-mono text-subtle tabular-nums">
            {formatStamp(item.created_at)}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1 opacity-0 transition-opacity duration-150 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] group-focus-within:opacity-100 group-focus-within:delay-0 [@media(hover:none)]:opacity-100">
          <span
            aria-hidden="true"
            className="pointer-events-none inline-flex h-6.5 items-center gap-1 rounded-[var(--r-micro)] border border-primary-border bg-primary-soft px-2 text-[11px] font-semibold text-primary-ink"
          >
            <RiEyeLine className="size-3" aria-hidden="true" />
            <span>预览</span>
          </span>
          <MossTooltip content={`下载 ${item.filename}`}>
            <a
              href={item.download_url}
              download={item.filename}
              aria-label={`下载 ${item.filename}`}
              className="relative z-10 inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border border-border bg-card text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
            >
              <RiDownload2Line className="size-3.5" aria-hidden="true" />
            </a>
          </MossTooltip>
        </div>
      </div>
    </article>
  )
}

const isOutboxKindFilter = isOneOf<KindFilter>(['ALL', 'html', 'md', 'canvas', 'image'])

export function OutboxGallery({
  botName = 'Moss',
  items,
  loading = false,
}: Readonly<OutboxGalleryProps>) {
  const [kindFilter, setKindFilter] = usePersistedState<KindFilter>('todos.gallery.kind', 'ALL', {
    validate: isOutboxKindFilter,
  })
  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE)
  const [columnCount, setColumnCount] = useState(3)
  const [aspectMap, setAspectMap] = useState<Record<string, number>>({})
  const [lightboxIndex, setLightboxIndex] = useState(0)
  const [lightboxOpen, setLightboxOpen] = useState(false)

  const gridRef = useRef<HTMLDivElement | null>(null)
  const sentinelRef = useRef<HTMLDivElement | null>(null)

  const counts = useMemo(() => {
    const c = { ALL: items.length, html: 0, md: 0, canvas: 0, image: 0 }
    for (const item of items) {
      c[normalizeKind(item.kind, item.filename)] += 1
    }
    return c
  }, [items])

  const filtered = useMemo(() => {
    if (kindFilter === 'ALL') return items
    return items.filter((item) => normalizeKind(item.kind, item.filename) === kindFilter)
  }, [items, kindFilter])

  // Reset pagination window whenever the active filter changes.
  useEffect(() => {
    setVisibleCount(PAGE_SIZE)
  }, [kindFilter])

  const visibleItems = useMemo(
    () => filtered.slice(0, visibleCount),
    [filtered, visibleCount],
  )
  const remainingCount = Math.max(0, filtered.length - visibleItems.length)

  // Track responsive column count via ResizeObserver.
  useEffect(() => {
    const el = gridRef.current
    if (!el) return
    const update = () => {
      const nextCols = resolveColumnCount(el.getBoundingClientRect().width)
      setColumnCount((prev) => (prev === nextCols ? prev : nextCols))
    }
    update()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(update)
    ro.observe(el)
    return () => ro.disconnect()
  }, [filtered.length])

  // Progressive infinite reveal via IntersectionObserver sentinel.
  useEffect(() => {
    if (remainingCount <= 0) return
    const sentinel = sentinelRef.current
    if (!sentinel || typeof IntersectionObserver === 'undefined') return

    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisibleCount((prev) => Math.min(filtered.length, prev + PAGE_SIZE))
        }
      },
      { rootMargin: '280px 0px' },
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [remainingCount, filtered.length])

  const handleAspectMeasured = useCallback((id: string, ratio: number) => {
    setAspectMap((prev) => {
      if (prev[id] && Math.abs(prev[id] - ratio) < 0.04) return prev
      return { ...prev, [id]: ratio }
    })
  }, [])

  // Shortest-column masonry bucketing preserving exact global index for Lightbox navigation.
  const masonryColumns = useMemo(() => {
    const cols: Array<
      Array<{ item: DeliverableItem; kind: Exclude<KindFilter, 'ALL'>; globalIndex: number }>
    > = Array.from({ length: columnCount }, () => [])
    const heights = new Array<number>(columnCount).fill(0)

    visibleItems.forEach((item, idx) => {
      const kind = normalizeKind(item.kind, item.filename)
      let shortest = 0
      for (let c = 1; c < columnCount; c++) {
        if (heights[c]! < heights[shortest]!) {
          shortest = c
        }
      }
      cols[shortest]!.push({ item, kind, globalIndex: idx })
      heights[shortest]! += estimateNormalizedHeight(item, kind, aspectMap[item.id])
    })

    return cols
  }, [visibleItems, columnCount, aspectMap])

  const lightboxItems: readonly LightboxItem[] = useMemo(
    () =>
      filtered.map((item) => {
        const nk = normalizeKind(item.kind, item.filename)
        const meta = KIND_META[nk]
        return {
          id: item.id,
          filename: item.filename,
          relPath: item.rel_path,
          url: item.preview_url,
          downloadUrl: item.download_url,
          kind: meta.lightboxKind,
          sizeBytes: item.size_bytes,
          channelOrScope: item.channel,
          timestamp: formatStamp(item.created_at),
          summary: item.summary,
          badgeLabel: meta.label,
          width: item.width,
          height: item.height,
        }
      }),
    [filtered],
  )

  const openLightbox = useCallback((idx: number) => {
    setLightboxIndex(idx)
    setLightboxOpen(true)
  }, [])

  if (loading && items.length === 0) {
    return (
      <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
        {Array.from({ length: 8 }).map((_, i) => (
          <div
            key={i}
            className={[
              'larry-shimmer rounded-[var(--r-card)]',
              i % 3 === 0 ? 'h-64' : i % 3 === 1 ? 'h-48' : 'h-56',
            ].join(' ')}
          />
        ))}
      </div>
    )
  }

  return (
    <section className="space-y-4">
      {/* Compact Filter Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-[var(--r-card)] border border-border bg-card px-3.5 py-2.5 shadow-[var(--shadow-card)]">
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              ['ALL', '全部成品'],
              ['image', '图片'],
              ['html', 'HTML'],
              ['md', 'Markdown'],
              ['canvas', 'Canvas'],
            ] as const
          ).map(([val, label]) => {
            const active = kindFilter === val
            const count = counts[val]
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
                <span className="font-mono text-[10.5px] opacity-80 tabular-nums">{count}</span>
              </button>
            )
          })}

          {kindFilter !== 'ALL' && (
            <MossTooltip content="重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={() => setKindFilter('ALL')}
                className="inline-flex size-7.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>

        <span className="font-mono text-xs text-muted-foreground tabular-nums">
          已展示 {visibleItems.length} / {filtered.length} 份成品
        </span>
      </div>

      {/* Empty State or Masonry Waterfall */}
      {filtered.length === 0 ? (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink">
            <RiGalleryView2 className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">
            {items.length === 0 ? '成品画廊还没有交付件' : '当前类型下没有匹配的成品'}
          </h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            {items.length === 0
              ? `${botName} 在私聊或频道交付的高清图表、HTML 报告、Markdown 附件与 Canvas 会自动归档在 outbox/ 目录并按瀑布流呈现于此。`
              : '可以切换其他类型筛选，或回到全部成品列表查看。'}
          </p>
          {kindFilter !== 'ALL' && (
            <button
              type="button"
              onClick={() => setKindFilter('ALL')}
              className="mt-4 inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-card-soft px-3 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
            >
              <RiCloseLine className="size-3.5" aria-hidden="true" />
              <span>重置筛选</span>
            </button>
          )}
        </div>
      ) : (
        <>
          <div
            ref={gridRef}
            data-slot="outbox-masonry"
            className="flex items-start gap-3.5"
          >
            {masonryColumns.map((col, colIdx) => (
              <div key={colIdx} className="flex min-w-0 flex-1 flex-col gap-3.5">
                {col.map(({ item, kind, globalIndex }) =>
                  kind === 'image' ? (
                    <MasonryImageCard
                      key={item.id}
                      item={item}
                      measuredRatio={aspectMap[item.id]}
                      onAspectMeasured={handleAspectMeasured}
                      onOpen={() => openLightbox(globalIndex)}
                    />
                  ) : (
                    <MasonryDocumentCard
                      key={item.id}
                      item={item}
                      kind={kind}
                      onOpen={() => openLightbox(globalIndex)}
                    />
                  ),
                )}
              </div>
            ))}
          </div>

          {/* Progressive Lazy Pagination Sentinel + Fallback Trigger */}
          <div className="flex flex-col items-center gap-2 pt-2">
            {remainingCount > 0 ? (
              <>
                <div ref={sentinelRef} aria-hidden="true" className="h-2 w-full" />
                <button
                  type="button"
                  onClick={() =>
                    setVisibleCount((prev) => Math.min(filtered.length, prev + PAGE_SIZE))
                  }
                  className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-4 text-xs font-semibold text-foreground shadow-[var(--shadow-sm)] transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
                >
                  <RiAddLine className="size-3.5" aria-hidden="true" />
                  <span>加载更多（剩余 {remainingCount} 项）</span>
                </button>
              </>
            ) : (
              <span className="font-mono text-[11px] text-subtle tabular-nums">
                已展示全部 {filtered.length} 份成品
              </span>
            )}
          </div>
        </>
      )}

      <MediaLightbox
        items={lightboxItems}
        index={lightboxIndex}
        open={lightboxOpen}
        onOpenChange={setLightboxOpen}
        onIndexChange={setLightboxIndex}
      />
    </section>
  )
}
