import {
  RiCloseLine,
  RiDownload2Line,
  RiEyeLine,
  RiFileCodeLine,
  RiFileTextLine,
  RiGalleryView2,
  RiImageLine,
  RiLayoutMasonryLine,
} from '@remixicon/react'
import { useMemo, useState } from 'react'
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

function normalizeKind(kind: string, filename: string): Exclude<KindFilter, 'ALL'> {
  const k = kind.toLowerCase()
  const lower = filename.toLowerCase()
  if (k === 'html' || /\.html?$/.test(lower)) return 'html'
  if (k === 'canvas') return 'canvas'
  if (k === 'image' || k === 'png' || /\.(png|jpe?g|webp|gif|avif)$/.test(lower)) return 'image'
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

function DeliverableThumbnail({
  item,
  kind,
}: Readonly<{
  item: DeliverableItem
  kind: Exclude<KindFilter, 'ALL'>
}>) {
  const [imgFailed, setImgFailed] = useState(false)
  const meta = KIND_META[kind]

  if (kind === 'image' && !imgFailed) {
    return (
      <div className="relative h-36 overflow-hidden rounded-[var(--r-control)] border border-border bg-surface-stage">
        <img
          src={item.preview_url}
          alt={item.filename}
          onError={() => setImgFailed(true)}
          className="larry-media-frame size-full object-cover outline-1 -outline-offset-1 outline-[oklch(0_0_0_/_0.1)] transition-transform duration-200 group-hover:scale-[1.02] dark:outline-[oklch(1_0_0_/_0.1)]"
        />
        <div className="absolute inset-x-2.5 top-2.5 flex items-center justify-between gap-2">
          <StatusPill tone={meta.tone} size="xs">
            {meta.label}
          </StatusPill>
          <StatusPill tone="moss" size="xs">
            已送达
          </StatusPill>
        </div>
      </div>
    )
  }

  const stageTint =
    kind === 'html'
      ? 'bg-primary-soft/65 border-primary-border/60'
      : kind === 'canvas'
        ? 'bg-indigo-soft/75 border-indigo-border/60'
        : kind === 'image'
          ? 'bg-moss-soft/75 border-moss-border/60'
          : 'bg-surface-stage/85 border-border'

  return (
    <div
      className={[
        'relative flex h-36 flex-col justify-between overflow-hidden rounded-[var(--r-control)] border p-3',
        stageTint,
      ].join(' ')}
    >
      <div className="flex items-center justify-between gap-2">
        <StatusPill tone={meta.tone} size="xs">
          {meta.label}
        </StatusPill>
        <StatusPill tone="moss" size="xs">
          已送达
        </StatusPill>
      </div>

      {/* Subtle Warm Moss preview silhouette */}
      <div className="my-auto flex items-center gap-2.5 py-1">
        <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-primary shadow-[var(--shadow-card)]">
          {kind === 'html' ? (
            <RiFileCodeLine className="size-4.5" aria-hidden="true" />
          ) : kind === 'canvas' ? (
            <RiLayoutMasonryLine className="size-4.5 text-indigo" aria-hidden="true" />
          ) : kind === 'image' ? (
            <RiImageLine className="size-4.5 text-moss" aria-hidden="true" />
          ) : (
            <RiFileTextLine className="size-4.5 text-muted-foreground" aria-hidden="true" />
          )}
        </span>
        <div className="min-w-0 flex-1 space-y-1.5" aria-hidden="true">
          <div className="h-1.5 w-3/4 rounded-full bg-foreground/15" />
          <div className="h-1.5 w-1/2 rounded-full bg-foreground/10" />
        </div>
      </div>

      <div className="flex items-center justify-between gap-2 font-mono text-[11px] text-muted-foreground">
        <span className="truncate">{item.rel_path || item.filename}</span>
        <span className="shrink-0 tabular-nums">{formatBytes(item.size_bytes)}</span>
      </div>
    </div>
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
  const [lightboxIndex, setLightboxIndex] = useState<number>(0)
  const [lightboxOpen, setLightboxOpen] = useState(false)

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
        }
      }),
    [filtered],
  )

  const openLightbox = (idx: number) => {
    setLightboxIndex(idx)
    setLightboxOpen(true)
  }

  if (loading && items.length === 0) {
    return (
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
        {Array.from({ length: 3 }).map((_, i) => (
          <div key={i} className="larry-shimmer h-64 rounded-[var(--r-card)]" />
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
              ['html', 'HTML'],
              ['md', 'Markdown'],
              ['canvas', 'Canvas'],
              ['image', 'Image'],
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
          显示 {filtered.length} / {items.length} 份交付成品
        </span>
      </div>

      {/* Empty State */}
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
              ? `${botName} 在私聊或频道交付的 HTML 报告、Markdown 附件、Canvas 与高清图表会自动归档在 outbox/ 目录并呈现于此。`
              : '可以切换其他类型筛选，或回到全部成品列表查看。'}
          </p>
          {kindFilter !== 'ALL' && (
            <MossTooltip content="重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={() => setKindFilter('ALL')}
                className="mt-4 inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          {filtered.map((item, idx) => {
            const nk = normalizeKind(item.kind, item.filename)
            return (
              <article
                key={item.id}
                data-slot="deliverable-card"
                className="group flex flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card p-3.5 shadow-[var(--shadow-card)] transition-[border-color,box-shadow] duration-150 hover:border-border-control hover:shadow-[var(--shadow-hover)]"
              >
                <button
                  type="button"
                  onClick={() => openLightbox(idx)}
                  className="flex flex-1 cursor-pointer flex-col gap-3 rounded-[var(--r-control)] text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40"
                >
                  <DeliverableThumbnail item={item} kind={nk} />

                  <div className="space-y-1.5 px-0.5">
                    <div className="truncate font-mono text-[13.5px] font-semibold text-foreground">
                      {item.filename}
                    </div>
                    <p className="m-0 line-clamp-3 text-xs leading-relaxed text-muted-foreground">
                      {item.summary || '已完成交付并留档于本地 outbox/，点击打开全屏预览。'}
                    </p>
                  </div>
                </button>

                <div className="mt-3 flex items-center justify-between gap-2 border-t border-border pt-2.5 text-[11.5px] text-muted-foreground">
                  <div className="flex min-w-0 items-center gap-1.5 truncate">
                    <span className="truncate font-medium text-foreground">{item.channel}</span>
                    <span className="text-subtle">·</span>
                    <span className="shrink-0 font-mono tabular-nums">
                      {formatBytes(item.size_bytes)}
                    </span>
                    <span className="hidden text-subtle sm:inline">·</span>
                    <span className="hidden shrink-0 font-mono text-subtle tabular-nums sm:inline">
                      {formatStamp(item.created_at)}
                    </span>
                  </div>

                  <div className="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      onClick={() => openLightbox(idx)}
                      className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-primary-border bg-primary-soft px-2 text-[11px] font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground"
                    >
                      <RiEyeLine className="size-3" aria-hidden="true" />
                      <span>预览</span>
                    </button>
                    <a
                      href={item.download_url}
                      download={item.filename}
                      aria-label={`下载 ${item.filename}`}
                      className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
                    >
                      <RiDownload2Line className="size-3.5" aria-hidden="true" />
                    </a>
                  </div>
                </div>
              </article>
            )
          })}
        </div>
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
