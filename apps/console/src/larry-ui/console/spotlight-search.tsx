// @larry-ui-source: components/console/spotlight-search.tsx
import {
  RiApps2Line,
  RiArrowDownSLine,
  RiArrowLeftLine,
  RiArrowRightSLine,
  RiArrowUpDownLine,
  RiCheckLine,
  RiCloseLine,
  RiCodeSSlashLine,
  RiCommandLine,
  RiCornerDownLeftLine,
  RiDeleteBin6Line,
  RiFilePdf2Line,
  RiFileTextLine,
  RiFilmLine,
  RiFireLine,
  RiFullscreenLine,
  RiHistoryLine,
  RiImageLine,
  RiLoader4Line,
  RiMarkdownLine,
  RiMusic2Line,
  RiSearchLine,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiStarFill,
  RiStarLine,
  RiZoomInLine,
} from '@remixicon/react'
import { Dialog, Popover } from 'radix-ui'
import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { isComposingKey, useComposingKeyGuard } from '../hooks/use-composed-input'
import { NON_INPUT_POPOVER_FOCUS_PROPS, useRovingFocus } from '../hooks/use-focus-recovery'
import { useIsMobile, useIsTabletOrBelow } from '../hooks/use-media-query'
import { HIDDEN_SCROLLBAR, useScrollFade } from '../hooks/use-scroll-fade'
import { MarkdownPreview } from './markdown-preview'
import {
  buildFilterToken,
  buildPdfPreviewSrc,
  commitTrailingQualifier,
  computeResultTabCounts,
  createAsyncSearchGuard,
  createSearchHistoryStore,
  createSearchState,
  DEFAULT_SEARCH_SCOPE,
  filterGroupsByResultTab,
  filterSearchItems,
  formatRelativeSearchTime,
  getQualifierCompletion,
  getSearchHistoryWeightTier,
  hasActiveSearchQuery,
  isHeavyPreviewMediaKind,
  matchScopeAlias,
  resolvePreviewMediaSandbox,
  sameFilterToken,
  sanitizeSearchPreviewUrl,
  toggleFilterToken,
  tokenizeHighlight,
  type SearchControlSize,
  type SearchFilterToken,
  type SearchHistoryEntry,
  type SearchItemAction,
  type SearchNavFrame,
  type SearchPreviewMedia,
  type SearchQualifierDef,
  type SearchQueryState,
  type SearchQuickBadge,
  type SearchRecommendationItemDef,
  type SearchRecommendationMotion,
  type SearchRecommendationSectionDef,
  type SearchRecommendationTag,
  type SearchRecommendationTone,
  type SearchResultGroup,
  type SearchResultItem,
  type SearchResultTabDef,
  type SearchScopeDef,
} from './search-model'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function Keycap({
  children,
  variant = 'default',
  className,
}: Readonly<{
  children: ReactNode
  variant?: 'default' | 'primary'
  className?: string
}>) {
  return (
    <kbd
      className={joinClass(
        'inline-flex h-[18px] min-w-[18px] shrink-0 items-center justify-center rounded-[4px] border px-1 font-mono text-[10px] font-medium leading-none select-none',
        variant === 'primary'
          ? 'border-primary-foreground/25 bg-primary-foreground/15 text-primary-foreground'
          : 'border-border/90 bg-card text-muted-foreground shadow-[0_1px_0_0_var(--border)]',
        className,
      )}
    >
      {children}
    </kbd>
  )
}

export type SpotlightLayout = 'list' | 'split'
export type SpotlightMotion = 'center-fade' | 'top-slide' | 'instant'
export type SpotlightSize = SearchControlSize

export interface SpotlightResultTab<TMeta = unknown> extends SearchResultTabDef<TMeta> {
  /** Optional leading icon rendered inside the category tab (e.g. ProviderIcon or mailbox glyph). */
  icon?: ReactNode
}

export interface SpotlightRecommendationItem<TMeta = unknown>
  extends SearchRecommendationItemDef<TMeta> {
  /** Optional leading icon (list rows) or scaled 48px icon tile (grid cards when no `cover`/`coverUrl` is supplied). */
  icon?: ReactNode
  /** Optional custom 1:1 cover/avatar/artwork node for rich grid cards (product, podcast, user profile, task, model). */
  cover?: ReactNode
  /** Optional trailing icon paired with `trailingMotion` (e.g. flame, rise arrow, sparkle, play). */
  trailingIcon?: ReactNode
  /** Optional custom row surface className override. */
  rowClassName?: string
  /** Optional custom title className override (e.g. tinted editorial headline). */
  titleClassName?: string
  /** Optional per-item click handler (takes precedence over `query` autofill when provided). */
  onSelect?: (item: SpotlightRecommendationItem<TMeta>) => void
}

export interface SpotlightRecommendationSection<TMeta = unknown>
  extends Omit<SearchRecommendationSectionDef<TMeta>, 'items'> {
  /** Optional section header icon. */
  icon?: ReactNode
  /** Optional right-aligned header slot (e.g. Refresh / View Leaderboard action). */
  action?: ReactNode
  items: readonly SpotlightRecommendationItem<TMeta>[]
  /** Optional section-level full custom item renderer. */
  renderItem?: (
    item: SpotlightRecommendationItem<TMeta>,
    ctx: { index: number; rank?: number; select: () => void },
  ) => ReactNode
  /** Optional section-level custom data-tag renderer (e.g. podcast duration/plays, commerce price/discount). */
  renderTags?: (item: SpotlightRecommendationItem<TMeta>) => ReactNode
}

const REC_TONE_ROW: Record<SearchRecommendationTone, string> = {
  default: 'bg-secondary/35',
  brand: 'bg-gradient-to-r from-brand-accent-bg/65 via-brand-accent-bg/25 to-transparent',
  hot: 'bg-gradient-to-r from-destructive/[0.06] via-destructive/[0.02] to-transparent',
  new: 'bg-gradient-to-r from-status-teal-bg/80 via-status-teal-bg/30 to-transparent',
  gold: 'bg-gradient-to-r from-warning-bg/80 via-warning-bg/30 to-transparent',
  emerald: 'bg-gradient-to-r from-success/[0.06] via-success/[0.02] to-transparent',
  violet: 'bg-gradient-to-r from-status-indigo-bg/80 via-status-indigo-bg/30 to-transparent',
}

const REC_TONE_ICON: Record<SearchRecommendationTone, string> = {
  default: 'bg-secondary/80 text-muted-foreground',
  brand: 'bg-brand-accent-bg text-brand-accent-text',
  hot: 'bg-destructive/10 text-destructive',
  new: 'bg-status-teal-bg text-status-teal',
  gold: 'bg-warning-bg text-warning-foreground',
  emerald: 'bg-success/10 text-success',
  violet: 'bg-status-indigo-bg text-status-indigo',
}

const REC_TONE_BADGE: Record<SearchRecommendationTone, string> = {
  default: 'bg-secondary text-muted-foreground',
  brand: 'bg-brand-accent-bg text-brand-accent-text',
  hot: 'bg-destructive/12 text-destructive',
  new: 'bg-status-teal-bg text-status-teal',
  gold: 'bg-warning-bg text-warning-foreground',
  emerald: 'bg-success/12 text-success',
  violet: 'bg-status-indigo-bg text-status-indigo',
}

const REC_TONE_TRAILING: Record<SearchRecommendationTone, string> = {
  default: 'text-muted-foreground',
  brand: 'text-brand-accent-text',
  hot: 'text-destructive',
  new: 'text-status-teal',
  gold: 'text-warning-foreground',
  emerald: 'text-success',
  violet: 'text-status-indigo',
}

const REC_MOTION_CLASS: Record<SearchRecommendationMotion, string> = {
  none: '',
  flicker: 'larry-rec-flicker',
  rise: 'larry-rec-rise',
  sparkle: 'larry-rec-sparkle',
  pulse: 'larry-rec-pulse',
}

function renderRankBadge(rank: number) {
  const toneCls =
    rank === 1
      ? 'font-bold text-destructive'
      : rank === 2
        ? 'font-bold text-brand-accent-text'
        : rank === 3
          ? 'font-bold text-warning-foreground'
          : 'font-medium text-muted-foreground'
  return (
    <span
      data-slot="spotlight-rank-badge"
      data-rank={String(rank)}
      className={joinClass(
        'inline-flex w-4.5 shrink-0 items-center justify-center font-mono text-[12px] leading-none tabular-nums',
        toneCls,
      )}
    >
      {rank}
    </span>
  )
}

function renderDefaultRecTags(tags?: readonly SearchRecommendationTag[]) {
  if (!tags || tags.length === 0) return null
  return (
    <div data-slot="spotlight-rec-tags" className="mt-1 flex flex-wrap items-center gap-1">
      {tags.map((tag, idx) => (
        <span
          key={`${tag.label}-${idx}`}
          className={joinClass(
            'inline-flex h-4.5 items-center rounded px-1.5 text-[10px] leading-none font-medium',
            tag.mono && 'font-mono tabular-nums',
            tag.tone && tag.tone !== 'default'
              ? REC_TONE_BADGE[tag.tone]
              : 'bg-secondary/80 text-muted-foreground',
          )}
        >
          {tag.label}
        </span>
      ))}
    </div>
  )
}

const SPOTLIGHT_WIDTH_MAP: Record<SpotlightSize, { list: string; split: string }> = {
  sm: {
    list: 'md:w-[min(540px,calc(100vw-2rem))]',
    split: 'md:w-[min(780px,calc(100vw-2rem))]',
  },
  md: {
    list: 'md:w-[min(640px,calc(100vw-2rem))]',
    split: 'md:w-[min(900px,calc(100vw-2.5rem))]',
  },
  lg: {
    list: 'md:w-[min(740px,calc(100vw-2rem))]',
    split: 'md:w-[min(1020px,calc(100vw-2.5rem))]',
  },
}

/**
 * XSS-safe highlighted text renderer backed by pure tokenizeHighlight().
 */
export function HighlightText({
  text,
  query,
  className,
}: Readonly<{
  text: string
  query: string
  className?: string
}>) {
  const segments = useMemo(() => tokenizeHighlight(text, query), [text, query])
  return (
    <span className={className}>
      {segments.map((seg, idx) =>
        seg.matched ? (
          <mark
            key={`${idx}-${seg.text}`}
            className="rounded-[3px] bg-brand-accent-bg px-0.5 font-semibold text-brand-accent-text"
          >
            {seg.text}
          </mark>
        ) : (
          <span key={`${idx}-${seg.text}`}>{seg.text}</span>
        ),
      )}
    </span>
  )
}

function SpotlightListSkeleton() {
  const widths = ['w-3/4', 'w-2/3', 'w-4/5', 'w-3/5', 'w-5/6']
  return (
    <div data-slot="spotlight-skeleton-list" className="space-y-1.5 p-1">
      <div className="mb-2 h-3 w-16 rounded-full larry-shimmer" />
      {widths.map((w, idx) => (
        <div
          key={idx}
          className="flex items-center gap-3 rounded-xl px-2.5 py-2.5"
        >
          <div className="size-8 shrink-0 rounded-lg larry-shimmer" />
          <div className="min-w-0 flex-1 space-y-1.5">
            <div className={joinClass('h-3.5 rounded-md larry-shimmer', w)} />
            <div className="h-2.5 w-1/2 rounded-md larry-shimmer opacity-70" />
          </div>
          <div className="h-4.5 w-9 shrink-0 rounded-md larry-shimmer opacity-70" />
        </div>
      ))}
    </div>
  )
}

function SpotlightPreviewSkeleton() {
  return (
    <div data-slot="spotlight-skeleton-preview" className="flex h-full flex-col gap-5 p-6">
      <div className="flex items-start gap-3.5">
        <div className="size-10 shrink-0 rounded-xl larry-shimmer" />
        <div className="min-w-0 flex-1 space-y-2 pt-0.5">
          <div className="h-3 w-28 rounded-full larry-shimmer opacity-75" />
          <div className="h-4.5 w-4/5 rounded-md larry-shimmer" />
        </div>
      </div>
      <div className="space-y-2">
        <div className="h-3 w-full rounded-md larry-shimmer opacity-80" />
        <div className="h-3 w-5/6 rounded-md larry-shimmer opacity-70" />
      </div>
      <div className="h-20 w-full rounded-xl larry-shimmer opacity-60" />
      <div className="space-y-2.5 border-t border-border/60 pt-4">
        <div className="flex items-center justify-between">
          <div className="h-3 w-16 rounded larry-shimmer opacity-65" />
          <div className="h-3 w-24 rounded larry-shimmer" />
        </div>
        <div className="flex items-center justify-between">
          <div className="h-3 w-20 rounded larry-shimmer opacity-65" />
          <div className="h-3 w-28 rounded larry-shimmer" />
        </div>
        <div className="flex items-center justify-between">
          <div className="h-3 w-14 rounded larry-shimmer opacity-65" />
          <div className="h-3 w-20 rounded larry-shimmer" />
        </div>
      </div>
    </div>
  )
}

const PREVIEW_CHECKERBOARD_STYLE: CSSProperties = {
  backgroundImage:
    'repeating-conic-gradient(color-mix(in oklch, var(--foreground) 4.5%, transparent) 0% 25%, transparent 0% 50%)',
  backgroundSize: '14px 14px',
}

const AUDIO_WAVEFORM_BARS: readonly number[] = [
  32, 58, 86, 44, 96, 68, 38, 78, 100, 62, 48, 84, 54, 72, 40, 90, 64, 34, 76, 50,
]

const HEAVY_PREVIEW_DEBOUNCE_MS = 110

function SpotlightPreviewMediaFallback({
  icon,
  title,
  detail,
  onOpen,
}: Readonly<{
  icon: ReactNode
  title: string
  detail?: string
  onOpen?: () => void
}>) {
  return (
    <div
      data-slot="spotlight-preview-media-fallback"
      className="flex min-h-[124px] flex-col items-center justify-center gap-2 px-4 py-5 text-center"
    >
      <div className="inline-flex size-9 items-center justify-center rounded-xl border border-border/70 bg-card text-muted-foreground shadow-2xs">
        {icon}
      </div>
      <div className="space-y-0.5">
        <p className="text-xs font-medium text-foreground">{title}</p>
        {detail ? (
          <p className="font-mono text-[10.5px] text-muted-foreground">{detail}</p>
        ) : null}
      </div>
      {onOpen ? (
        <button
          type="button"
          onClick={onOpen}
          className="mt-1 inline-flex h-7 cursor-pointer items-center gap-1 rounded-md border border-border bg-card px-2.5 text-[11px] font-medium text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed"
        >
          <RiFullscreenLine className="size-3.5" aria-hidden="true" />
          <span>打开预览</span>
        </button>
      ) : null}
    </div>
  )
}

function SpotlightPreviewMediaStage<TMeta = unknown>({
  item,
  media,
  query,
  onOpenMedia,
  renderCodeBlock,
  renderMarkdown,
}: Readonly<{
  item: SearchResultItem<TMeta>
  media: SearchPreviewMedia
  query: string
  onOpenMedia?: (item: SearchResultItem<TMeta>) => void
  renderCodeBlock?: (code: string, language?: string, meta?: { filename?: string }) => ReactNode
  renderMarkdown?: (content: string, meta?: { query: string; filename?: string }) => ReactNode
}>) {
  const stageKey = `${item.id}:${media.kind}:${media.src ?? ''}:${media.content?.length ?? 0}`
  const isHeavy = isHeavyPreviewMediaKind(media.kind)
  const mountedOnceRef = useRef(false)
  const [settledHeavyKey, setSettledHeavyKey] = useState<string>(() => stageKey)

  useEffect(() => {
    if (!mountedOnceRef.current) {
      mountedOnceRef.current = true
      setSettledHeavyKey(stageKey)
      return
    }
    if (!isHeavy) {
      setSettledHeavyKey(stageKey)
      return
    }
    const timer = setTimeout(() => {
      setSettledHeavyKey(stageKey)
    }, HEAVY_PREVIEW_DEBOUNCE_MS)
    return () => clearTimeout(timer)
  }, [stageKey, isHeavy])

  const safeImageSrc = useMemo(
    () => sanitizeSearchPreviewUrl(media.src, { allowDataImage: true }),
    [media.src],
  )
  const safePosterSrc = useMemo(
    () => sanitizeSearchPreviewUrl(media.poster, { allowDataImage: true }),
    [media.poster],
  )
  const safeEmbedSrc = useMemo(
    () => sanitizeSearchPreviewUrl(media.src, { allowDataImage: false }),
    [media.src],
  )

  const imgRef = useRef<HTMLImageElement | null>(null)
  const [imgState, setImgState] = useState<'loading' | 'loaded' | 'error'>('loading')

  useLayoutEffect(() => {
    if (media.kind !== 'image') return
    if (!safeImageSrc) {
      setImgState('error')
      return
    }
    const el = imgRef.current
    if (el && el.complete && el.naturalWidth > 0) {
      setImgState('loaded')
      return
    }
    setImgState('loading')
  }, [media.kind, safeImageSrc])

  const openHandler = onOpenMedia ? () => onOpenMedia(item) : undefined
  const mediaLabel = media.alt ?? item.title
  const waitingHeavy = isHeavy && settledHeavyKey !== stageKey
  const aspectStyle: CSSProperties | undefined = media.aspectRatio
    ? { aspectRatio: media.aspectRatio }
    : undefined

  if (waitingHeavy) {
    return (
      <div
        data-slot="spotlight-preview-media"
        data-media-kind={media.kind}
        className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
      >
        <div
          data-slot="spotlight-preview-media-loading"
          className="flex h-[200px] flex-col items-center justify-center gap-2.5 p-4"
        >
          <div className="h-24 w-3/4 rounded-lg larry-shimmer" />
          <div className="h-2.5 w-1/3 rounded larry-shimmer opacity-70" />
        </div>
      </div>
    )
  }

  if (media.kind === 'image') {
    if (!safeImageSrc || imgState === 'error') {
      return (
        <div
          data-slot="spotlight-preview-media"
          data-media-kind="image"
          className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
        >
          <SpotlightPreviewMediaFallback
            icon={<RiImageLine className="size-4.5" aria-hidden="true" />}
            title="图片预览暂不可用"
            detail={media.mimeType ?? item.title}
            onOpen={openHandler}
          />
        </div>
      )
    }

    const imageBody = (
      <div
        style={{ ...PREVIEW_CHECKERBOARD_STYLE, ...aspectStyle }}
        className="relative flex min-h-[136px] max-h-[240px] w-full items-center justify-center overflow-hidden bg-muted/35 p-2"
      >
        {imgState === 'loading' ? (
          <div
            data-slot="spotlight-preview-media-loading"
            className="pointer-events-none absolute inset-3 rounded-lg larry-shimmer"
          />
        ) : null}
        <img
          ref={imgRef}
          key={safeImageSrc}
          src={safeImageSrc}
          alt={mediaLabel}
          decoding="async"
          onLoad={() => setImgState('loaded')}
          onError={() => setImgState('error')}
          className={joinClass(
            'max-h-[224px] w-full object-contain transition-opacity duration-200',
            imgState === 'loaded' ? 'opacity-100' : 'opacity-0',
          )}
        />
        {openHandler ? (
          <span
            data-slot="spotlight-preview-media-zoom"
            className="pointer-events-none absolute top-2 right-2 inline-flex items-center gap-1 rounded-full border border-border/80 bg-popover/90 px-2 py-0.5 text-[10.5px] font-medium text-foreground shadow-xs backdrop-blur-xs transition-[opacity,transform] delay-0 opacity-0 group-hover/media:opacity-100 group-hover/media:delay-[90ms] group-focus-visible/media:opacity-100 group-focus-visible/media:delay-0 [@media(hover:none)]:opacity-95"
          >
            <RiZoomInLine className="size-3" aria-hidden="true" />
            <span>点击放大</span>
          </span>
        ) : null}
      </div>
    )

    return (
      <div
        data-slot="spotlight-preview-media"
        data-media-kind="image"
        className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
      >
        {openHandler ? (
          <button
            type="button"
            data-slot="spotlight-preview-media-trigger"
            aria-label={`放大预览 ${mediaLabel}`}
            onClick={openHandler}
            className="group/media block w-full cursor-pointer text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring disabled:cursor-not-allowed"
          >
            {imageBody}
          </button>
        ) : (
          imageBody
        )}
      </div>
    )
  }

  if (media.kind === 'video') {
    if (!safeEmbedSrc) {
      return (
        <div
          data-slot="spotlight-preview-media"
          data-media-kind="video"
          className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
        >
          <SpotlightPreviewMediaFallback
            icon={<RiFilmLine className="size-4.5" aria-hidden="true" />}
            title="视频预览暂不可用"
            detail={media.mimeType ?? item.title}
            onOpen={openHandler}
          />
        </div>
      )
    }

    return (
      <div
        data-slot="spotlight-preview-media"
        data-media-kind="video"
        className="group/media relative overflow-hidden rounded-xl border border-border/70 bg-muted/35"
      >
        <video
          key={stageKey}
          src={safeEmbedSrc}
          poster={safePosterSrc ?? undefined}
          controls
          playsInline
          preload="metadata"
          aria-label={mediaLabel}
          style={aspectStyle}
          className="block max-h-[240px] w-full bg-background/85 object-contain"
        />
        {openHandler ? (
          <button
            type="button"
            data-slot="spotlight-preview-media-trigger"
            aria-label={`打开视频完整预览 ${mediaLabel}`}
            onClick={openHandler}
            className="absolute top-2 right-2 inline-flex size-7 cursor-pointer items-center justify-center rounded-full border border-border/80 bg-popover/90 text-foreground shadow-xs backdrop-blur-xs transition-[opacity,background-color] delay-0 opacity-0 hover:bg-accent group-hover/media:opacity-100 group-hover/media:delay-[90ms] focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-95 disabled:cursor-not-allowed"
          >
            <RiFullscreenLine className="size-3.5" aria-hidden="true" />
          </button>
        ) : null}
      </div>
    )
  }

  if (media.kind === 'audio') {
    if (!safeEmbedSrc) {
      return (
        <div
          data-slot="spotlight-preview-media"
          data-media-kind="audio"
          className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
        >
          <SpotlightPreviewMediaFallback
            icon={<RiMusic2Line className="size-4.5" aria-hidden="true" />}
            title="音频预览暂不可用"
            detail={media.mimeType ?? item.title}
            onOpen={openHandler}
          />
        </div>
      )
    }

    return (
      <div
        data-slot="spotlight-preview-media"
        data-media-kind="audio"
        className="overflow-hidden rounded-xl border border-border/70 bg-card/85 p-3.5 shadow-2xs"
      >
        <div className="mb-3 flex items-center gap-3">
          <div className="inline-flex size-9 shrink-0 items-center justify-center rounded-lg border border-brand-accent/25 bg-brand-accent-bg text-brand-accent">
            <RiMusic2Line className="size-4.5" aria-hidden="true" />
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex items-center justify-between gap-2">
              <p className="truncate text-xs font-medium text-foreground">{mediaLabel}</p>
              {media.mimeType ? (
                <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                  {media.mimeType}
                </span>
              ) : null}
            </div>
            <div className="mt-1.5 flex h-4 items-end gap-[3px]" aria-hidden="true">
              {AUDIO_WAVEFORM_BARS.map((pct, barIdx) => (
                <span
                  key={barIdx}
                  style={{ height: `${Math.max(20, pct)}%` }}
                  className="w-[3px] flex-1 rounded-full bg-brand-accent/40"
                />
              ))}
            </div>
          </div>
        </div>
        <audio
          key={stageKey}
          src={safeEmbedSrc}
          controls
          preload="metadata"
          aria-label={mediaLabel}
          className="h-9 w-full"
        />
      </div>
    )
  }

  if (media.kind === 'pdf') {
    if (!safeEmbedSrc) {
      return (
        <div
          data-slot="spotlight-preview-media"
          data-media-kind="pdf"
          className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
        >
          <SpotlightPreviewMediaFallback
            icon={<RiFilePdf2Line className="size-4.5" aria-hidden="true" />}
            title="PDF 文档预览暂不可用"
            detail={media.mimeType ?? 'application/pdf'}
            onOpen={openHandler}
          />
        </div>
      )
    }

    return (
      <div
        data-slot="spotlight-preview-media"
        data-media-kind="pdf"
        className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
      >
        <div className="flex h-7 items-center justify-between gap-2 border-b border-border/60 bg-card/90 px-2.5">
          <span className="inline-flex items-center gap-1.5 text-[10.5px] font-medium text-muted-foreground">
            <RiFilePdf2Line className="size-3.5 text-brand-accent" aria-hidden="true" />
            <span>PDF 预览</span>
          </span>
          {openHandler ? (
            <button
              type="button"
              data-slot="spotlight-preview-media-trigger"
              aria-label={`打开 PDF 完整预览 ${mediaLabel}`}
              onClick={openHandler}
              className="inline-flex h-5 cursor-pointer items-center gap-1 rounded px-1.5 text-[10.5px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed"
            >
              <RiFullscreenLine className="size-3" aria-hidden="true" />
              <span>放大</span>
            </button>
          ) : null}
        </div>
        <iframe
          key={stageKey}
          src={buildPdfPreviewSrc(safeEmbedSrc)}
          title={mediaLabel}
          sandbox={resolvePreviewMediaSandbox(media)}
          referrerPolicy="no-referrer"
          loading="lazy"
          className="block h-[212px] w-full border-0 bg-card"
        />
      </div>
    )
  }

  if (media.kind === 'html') {
    const hasInlineHtml = typeof media.content === 'string' && media.content.trim().length > 0
    if (!hasInlineHtml && !safeEmbedSrc) {
      return (
        <div
          data-slot="spotlight-preview-media"
          data-media-kind="html"
          className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
        >
          <SpotlightPreviewMediaFallback
            icon={<RiCodeSSlashLine className="size-4.5" aria-hidden="true" />}
            title="HTML 预览暂不可用"
            detail={media.mimeType ?? 'text/html'}
            onOpen={openHandler}
          />
        </div>
      )
    }

    const sandboxValue = resolvePreviewMediaSandbox(media)
    return (
      <div
        data-slot="spotlight-preview-media"
        data-media-kind="html"
        className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
      >
        <div className="flex h-7 items-center justify-between gap-2 border-b border-border/60 bg-card/90 px-2.5">
          <div className="flex items-center gap-1.5 text-[10.5px] font-medium text-muted-foreground">
            <RiCodeSSlashLine className="size-3.5 text-brand-accent" aria-hidden="true" />
            <span>{media.language ?? 'HTML'}</span>
            {!media.allowScripts ? (
              <span className="inline-flex items-center gap-0.5 rounded bg-muted px-1.5 py-px text-[10px] text-muted-foreground">
                <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
                <span>安全沙箱</span>
              </span>
            ) : null}
          </div>
          {openHandler ? (
            <button
              type="button"
              data-slot="spotlight-preview-media-trigger"
              aria-label={`打开 HTML 完整预览 ${mediaLabel}`}
              onClick={openHandler}
              className="inline-flex h-5 cursor-pointer items-center gap-1 rounded px-1.5 text-[10.5px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed"
            >
              <RiFullscreenLine className="size-3" aria-hidden="true" />
              <span>放大</span>
            </button>
          ) : null}
        </div>
        {hasInlineHtml ? (
          <iframe
            key={stageKey}
            srcDoc={media.content}
            title={mediaLabel}
            sandbox={sandboxValue}
            referrerPolicy="no-referrer"
            loading="lazy"
            className="block h-[212px] w-full border-0 bg-card"
          />
        ) : (
          <iframe
            key={stageKey}
            src={safeEmbedSrc ?? undefined}
            title={mediaLabel}
            sandbox={sandboxValue}
            referrerPolicy="no-referrer"
            loading="lazy"
            className="block h-[212px] w-full border-0 bg-card"
          />
        )}
      </div>
    )
  }

  // code | markdown
  const textContent = media.content?.trim() ?? ''
  if (!textContent) {
    return (
      <div
        data-slot="spotlight-preview-media"
        data-media-kind={media.kind}
        className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
      >
        <SpotlightPreviewMediaFallback
          icon={
            media.kind === 'markdown' ? (
              <RiMarkdownLine className="size-4.5" aria-hidden="true" />
            ) : (
              <RiCodeSSlashLine className="size-4.5" aria-hidden="true" />
            )
          }
          title={media.kind === 'markdown' ? '暂无 Markdown 预览片段' : '暂无代码预览片段'}
          detail={media.language ?? media.mimeType}
          onOpen={openHandler}
        />
      </div>
    )
  }

  const lineCount = textContent.split(/\r?\n/).length
  const badgeLabel = media.language ?? (media.kind === 'markdown' ? 'Markdown' : 'Code')

  return (
    <div
      data-slot="spotlight-preview-media"
      data-media-kind={media.kind}
      className="overflow-hidden rounded-xl border border-border/70 bg-card/85 shadow-2xs"
    >
      <div className="flex h-7 items-center justify-between gap-2 border-b border-border/60 bg-muted/40 px-2.5">
        <span className="inline-flex items-center gap-1.5 text-[10.5px] font-medium text-muted-foreground">
          {media.kind === 'markdown' ? (
            <RiMarkdownLine className="size-3.5 text-brand-accent" aria-hidden="true" />
          ) : (
            <RiCodeSSlashLine className="size-3.5 text-brand-accent" aria-hidden="true" />
          )}
          <span className="font-mono">{badgeLabel}</span>
        </span>
        <div className="flex items-center gap-1.5">
          <span className="font-mono text-[10px] tabular-nums text-muted-foreground">
            {lineCount} 行
          </span>
          {openHandler ? (
            <button
              type="button"
              data-slot="spotlight-preview-media-trigger"
              aria-label={`打开完整预览 ${mediaLabel}`}
              onClick={openHandler}
              className="inline-flex h-5 cursor-pointer items-center gap-1 rounded px-1.5 text-[10.5px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed"
            >
              <RiFullscreenLine className="size-3" aria-hidden="true" />
            </button>
          ) : null}
        </div>
      </div>
      <div className="scrollbar-slim max-h-[200px] overflow-y-auto overscroll-contain px-3 py-2.5">
        {media.kind === 'markdown' ? (
          renderMarkdown ? (
            renderMarkdown(textContent, { query, filename: item.title })
          ) : (
            <MarkdownPreview
              content={textContent}
              query={query}
              compact
              renderCodeBlock={
                renderCodeBlock
                  ? (code, lang) => renderCodeBlock(code, lang, { filename: item.title })
                  : undefined
              }
            />
          )
        ) : renderCodeBlock ? (
          renderCodeBlock(textContent, media.language, { filename: item.title })
        ) : (
          <pre className="font-mono text-[11px] leading-[1.55] whitespace-pre-wrap break-words text-foreground/90">
            <code>
              <HighlightText text={textContent} query={query} />
            </code>
          </pre>
        )}
      </div>
    </div>
  )
}

export interface SpotlightPreviewPaneProps<TMeta = unknown> {
  item: SearchResultItem<TMeta> | null
  query: string
  icon?: ReactNode
  qualifiers?: readonly SearchQualifierDef[]
  loading?: boolean
  /** Fired when user clicks an interactive media stage (e.g. image) or expand trigger to open full Lightbox/viewer. */
  onOpenMedia?: (item: SearchResultItem<TMeta>) => void
  /** Optional escape-hatch renderer for a custom media stage beneath Hero Header. */
  renderMedia?: (item: SearchResultItem<TMeta>) => ReactNode
  /** Optional syntax-highlighted code renderer (e.g. Shiki `<CodeBlock compact showHeader={false} />`) for `media.kind === 'code'` and fenced blocks inside Markdown. */
  renderCodeBlock?: (code: string, language?: string, meta?: { filename?: string }) => ReactNode
  /** Optional custom Markdown renderer overriding the built-in GFM-Lite `MarkdownPreview`. */
  renderMarkdown?: (content: string, meta?: { query: string; filename?: string }) => ReactNode
}

/**
 * Editorial Quick Look / Raycast-style right preview pane with clear hierarchy:
 * hero icon + eyebrow + 15px title -> optional live media stage -> lead summary -> recessed excerpt -> compact metadata + muted path block.
 */
export function SpotlightPreviewPane<TMeta = unknown>({
  item,
  query,
  icon,
  qualifiers = [],
  loading = false,
  onOpenMedia,
  renderMedia,
  renderCodeBlock,
  renderMarkdown,
}: Readonly<SpotlightPreviewPaneProps<TMeta>>) {
  if (loading && !item) {
    return <SpotlightPreviewSkeleton />
  }

  if (!item) {
    return (
      <div
        data-slot="spotlight-preview-empty"
        className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center"
      >
        <div className="inline-flex size-11 items-center justify-center rounded-2xl border border-border/70 bg-card text-muted-foreground shadow-2xs">
          <RiSearchLine className="size-5" aria-hidden="true" />
        </div>
        <div className="space-y-1">
          <p className="text-xs font-medium text-foreground">实时预览</p>
          <p className="text-[11.5px] text-muted-foreground">
            {qualifiers.length > 0
              ? `支持 ${qualifiers.slice(0, 2).map((q) => `${q.key}:`).join(' / ')} 与 Tab 锁域`
              : '上下选择结果即可预览详情'}
          </p>
        </div>
      </div>
    )
  }

  const preview = item.preview
  const crumbText =
    preview?.eyebrow ??
    (item.breadcrumbs && item.breadcrumbs.length > 0 ? item.breadcrumbs.join(' / ') : item.group)

  const customMediaNode = renderMedia ? renderMedia(item) : null
  const hasMediaStage = Boolean(customMediaNode || preview?.media)
  const standardFields = preview?.fields
    ? preview.fields.filter((field) => field.kind !== 'path')
    : []
  const pathFields = preview?.fields
    ? preview.fields.filter((field) => field.kind === 'path')
    : []
  const hasFields = standardFields.length > 0 || pathFields.length > 0

  const subtitleMatchesPath =
    Boolean(item.subtitle) && pathFields.some((field) => field.value === item.subtitle)
  const leadSummaryText = preview?.summary ?? (subtitleMatchesPath ? undefined : item.subtitle)
  const showExcerpt =
    Boolean(preview?.excerpt) &&
    !(
      (preview?.media?.kind === 'code' || preview?.media?.kind === 'markdown') &&
      preview.media.content?.trim() === preview.excerpt?.trim()
    )

  return (
    <div
      data-slot="spotlight-preview-pane"
      data-has-media={hasMediaStage ? 'true' : 'false'}
      className={joinClass('flex flex-col', hasMediaStage ? 'gap-3.5 p-5' : 'gap-5 p-6')}
    >
      {/* Hero Header */}
      <div className="flex items-start gap-3">
        <div className="inline-flex size-10 shrink-0 items-center justify-center rounded-xl border border-brand-accent/25 bg-brand-accent-bg text-brand-accent shadow-2xs">
          {icon ?? <RiFileTextLine className="size-5" aria-hidden="true" />}
        </div>
        <div className="min-w-0 flex-1 space-y-1">
          <div className="flex items-center justify-between gap-2">
            <span className="truncate text-[11px] font-medium text-muted-foreground">
              {crumbText}
            </span>
            <div className="flex shrink-0 items-center gap-1.5">
              {item.badge && (
                <span className="rounded-md bg-brand-accent-bg px-1.5 py-0.5 text-[10.5px] font-semibold text-brand-accent-text">
                  {item.badge}
                </span>
              )}
              {item.metaText && (
                <span className="font-mono text-[11px] tabular-nums text-muted-foreground">
                  {item.metaText}
                </span>
              )}
            </div>
          </div>
          <h3 className="break-words text-[15px] leading-snug font-semibold tracking-tight text-foreground">
            <HighlightText text={item.title} query={query} />
          </h3>
        </div>
      </div>

      {/* Live Rich Media / Previewable File Stage */}
      {customMediaNode ? (
        <div
          data-slot="spotlight-preview-media"
          data-media-kind="custom"
          className="overflow-hidden rounded-xl border border-border/70 bg-muted/35"
        >
          {customMediaNode}
        </div>
      ) : preview?.media ? (
        <SpotlightPreviewMediaStage
          item={item}
          media={preview.media}
          query={query}
          onOpenMedia={onOpenMedia}
          renderCodeBlock={renderCodeBlock}
          renderMarkdown={renderMarkdown}
        />
      ) : null}

      {/* Lead Summary */}
      {leadSummaryText && (
        <p className="text-[12.5px] leading-relaxed text-foreground/85">
          <HighlightText text={leadSummaryText} query={query} />
        </p>
      )}

      {/* Recessed Excerpt / Snippet */}
      {showExcerpt && preview?.excerpt && (
        <div className="rounded-xl border border-border/70 bg-card p-3 font-mono text-[11.5px] leading-relaxed whitespace-pre-wrap text-foreground shadow-2xs">
          <HighlightText text={preview.excerpt} query={query} />
        </div>
      )}

      {/* Raycast Inspector Metadata Card + Muted Path Block */}
      {hasFields && (
        <div className="overflow-hidden rounded-xl border border-border/70 bg-card">
          {standardFields.length > 0 && (
            <dl
              className={joinClass(
                'px-3.5',
                hasMediaStage ? 'py-1' : 'divide-y divide-border/60',
              )}
            >
              {standardFields.map((field) => (
                <div
                  key={field.label}
                  className={joinClass(
                    'flex items-start justify-between gap-3 text-xs',
                    hasMediaStage ? 'py-1.5' : 'py-2',
                  )}
                >
                  <dt className="shrink-0 text-[11px] text-muted-foreground">{field.label}</dt>
                  <dd
                    className={joinClass(
                      'min-w-0 break-words text-right text-[11.5px] font-medium text-foreground',
                      field.mono && 'break-all font-mono text-[11px] tabular-nums',
                    )}
                  >
                    {field.value}
                  </dd>
                </div>
              ))}
            </dl>
          )}
          {pathFields.length > 0 && (
            <div
              data-slot="spotlight-preview-path-section"
              className={joinClass(
                'bg-muted/45 px-3.5 py-2',
                standardFields.length > 0 && 'border-t border-border/70',
              )}
            >
              <div className="space-y-1.5">
                {pathFields.map((field) => (
                  <div key={field.label} className="flex flex-col gap-0.5">
                    <span className="text-[10.5px] font-medium text-muted-foreground">
                      {field.label}
                    </span>
                    <p
                      data-slot="spotlight-preview-path-value"
                      className="max-h-[4.6em] select-text overflow-y-auto overscroll-contain break-all font-mono text-[10.5px] leading-[1.45] text-muted-foreground"
                    >
                      {field.value}
                    </p>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {/* Tags & Drill-Down Affordance */}
      {((preview?.tags && preview.tags.length > 0) ||
        (item.children && item.children.length > 0)) && (
        <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
          {preview?.tags && preview.tags.length > 0 ? (
            <div className="flex flex-wrap gap-1.5">
              {preview.tags.map((tag) => (
                <span
                  key={tag}
                  className="rounded-full border border-border bg-card px-2 py-0.5 font-mono text-[10.5px] text-muted-foreground"
                >
                  #{tag}
                </span>
              ))}
            </div>
          ) : (
            <span />
          )}

          {item.children && item.children.length > 0 && (
            <span className="inline-flex items-center gap-1 rounded-full border border-brand-accent/30 bg-brand-accent-bg/60 px-2.5 py-0.5 text-[11px] font-medium text-brand-accent-text">
              <span>{item.children.length} 条子项</span>
              <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
            </span>
          )}
        </div>
      )}
    </div>
  )
}

export type AsyncSearchResult<TMeta = unknown> =
  | readonly SearchResultItem<TMeta>[]
  | { groups: readonly SearchResultGroup<TMeta>[]; totalCount?: number }

export interface SpotlightSearchProps<TMeta = unknown> {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Controlled query state; omit for uncontrolled internal query management. */
  query?: SearchQueryState
  onQueryChange?: (next: SearchQueryState) => void
  /** Client-side searchable items (used when `onSearch` is not provided). */
  items?: readonly SearchResultItem<TMeta>[]
  /** Optional async remote search provider guarded by AbortController + monotonic seq. */
  onSearch?: (
    state: SearchQueryState,
    signal: AbortSignal,
  ) => Promise<AsyncSearchResult<TMeta>>
  /** External loading state (displays top beam shimmer + staggered skeleton or stale dimming). */
  loading?: boolean
  /** Debounce window (ms) for async `onSearch` calls (default 180ms). */
  debounceMs?: number
  /** Group display label map keyed by `item.group`. */
  groupLabels?: Readonly<Record<string, string>>
  /** Maximum items rendered per group inside Spotlight before handing off to full page. */
  limitPerGroup?: number
  /**
   * Presentation layout:
   * - `'list'`: single-column command list
   * - `'split'`: Raycast / macOS Quick Look 42% list + 58% live preview (`>= lg`, graceful list on `< lg`)
   * Defaults to `'split'` when `renderPreview` or any item `preview` is supplied, otherwise `'list'`.
   */
  layout?: SpotlightLayout
  /**
   * Bidirectional floating entrance & exit animation (BOTH stay gracefully floating, never pinned flush to top):
   * - `'center-fade'` (default): fades & scales cleanly from center in/out
   * - `'top-slide'`: glides smoothly down from above into floating position and retracts upward on close
   */
  motion?: SpotlightMotion
  /** Width tier (`'sm' | 'md' | 'lg'`, default `'md'`). */
  size?: SpotlightSize
  /** Optional explicit max width overriding `size` preset (e.g. `720` or `'48rem'`). */
  maxWidth?: number | string
  /** Allow closing when clicking the backdrop mask outside the modal (default `true`). */
  closeOnOutsideClick?: boolean
  /** Allow closing via Escape key at root level (default `true`). */
  closeOnEscape?: boolean
  /** Optional custom Quick Look preview renderer for `layout="split"`. */
  renderPreview?: (item: SearchResultItem<TMeta> | null, state: SearchQueryState) => ReactNode
  /** Fired when user clicks the right preview media stage (or expand button) to open full Lightbox/viewer. */
  onOpenPreviewMedia?: (item: SearchResultItem<TMeta>) => void
  /** Optional custom media stage renderer passed to the built-in `SpotlightPreviewPane`. */
  renderPreviewMedia?: (item: SearchResultItem<TMeta>) => ReactNode
  /** Optional syntax-highlighted code renderer forwarded to `SpotlightPreviewPane` (`code` & Markdown fenced blocks). */
  renderPreviewCodeBlock?: (code: string, language?: string, meta?: { filename?: string }) => ReactNode
  /** Optional custom Markdown renderer forwarded to `SpotlightPreviewPane`. */
  renderPreviewMarkdown?: (content: string, meta?: { query: string; filename?: string }) => ReactNode
  /** Fired when the active/focused preview item changes (or becomes `null` on close/empty), enabling on-demand lazy chunk fetching. */
  onActiveItemChange?: (item: SearchResultItem<TMeta> | null, state: SearchQueryState) => void
  /** Optional category tabs rendered above search results (e.g. model vendors, modalities, or mail folders). */
  resultTabs?: readonly SpotlightResultTab<TMeta>[]
  /** Auto-derive category tabs from current result groups when `resultTabs` is not provided. */
  autoResultTabs?: boolean
  /** Controlled active result tab key. */
  activeResultTab?: string
  /** Initial result tab key when uncontrolled (defaults to first tab / `'all'`). */
  defaultResultTab?: string
  onResultTabChange?: (tabKey: string) => void
  /** Declared search scopes (Raycast right dropdown + macOS Spotlight Tab lock). */
  scopes?: readonly SearchScopeDef[]
  defaultScope?: string
  /** Declared inline qualifiers (`status:open`, `from:alice`) with live autocomplete & chip commit. */
  qualifiers?: readonly SearchQualifierDef[]
  /** One-click preset filter/scope badges displayed beneath the input bar. */
  quickBadges?: readonly SearchQuickBadge[]
  /** Optional micro-icon renderer for each quick badge. */
  renderBadgeIcon?: (badge: SearchQuickBadge) => ReactNode
  /** Optional icon renderer for Action Panel rows. */
  renderActionIcon?: (action: SearchItemAction<TMeta>) => ReactNode
  /** Fired when user selects a concrete result row (click or Enter). */
  onSelect: (item: SearchResultItem<TMeta>, state: SearchQueryState) => void
  /** Fired on Shift+Enter or footer "View all results" to hand off lossless SearchQueryState to a full page. */
  onHandoff?: (state: SearchQueryState) => void
  handoffLabel?: string
  /** Optional hybrid Ask AI action (Algolia DocSearch v4 / Fumadocs / macOS Tahoe pattern). */
  onAskAi?: (queryText: string, state: SearchQueryState) => void
  askAiLabel?: string
  /** Bind global Cmd/Ctrl+K shortcut while mounted (default true). */
  enableShortcut?: boolean
  /** Show Recent & Favorites search history when query is empty (default true). */
  showHistory?: boolean
  /** Optional initial history entries seeded only when storage is empty. */
  initialHistory?: readonly SearchHistoryEntry[]
  /**
   * Optional search recommendation / trending / leaderboard sections displayed when query is empty
   * (supports ranked lists, 2-col podcast/commerce cards, trending chips, tinted rows, animated trailing icons & custom data-tag renderers).
   */
  recommendations?: readonly SpotlightRecommendationSection<TMeta>[]
  /** Show recommendation sections when input is empty (default true). */
  showRecommendationsWhenEmpty?: boolean
  /** Callback fired when a recommendation item without an inline `onSelect` is clicked. */
  onSelectRecommendation?: (
    item: SpotlightRecommendationItem<TMeta>,
    section: SpotlightRecommendationSection<TMeta>,
  ) => void
  /** Optional global custom renderer for recommendation items. */
  renderRecommendationItem?: (
    item: SpotlightRecommendationItem<TMeta>,
    ctx: { section: SpotlightRecommendationSection<TMeta>; index: number; rank?: number; select: () => void },
  ) => ReactNode
  /** Optional global custom data-tag renderer for recommendation items (overrides default `item.tags` pills). */
  renderRecommendationTags?: (
    item: SpotlightRecommendationItem<TMeta>,
    section: SpotlightRecommendationSection<TMeta>,
  ) => ReactNode
  /** Persist Recent & Favorite queries in localStorage (set false for PII-sensitive surfaces). */
  persistHistory?: boolean
  historyStorageKey?: string
  maxRecent?: number
  /** Keep showing suggested items even when query is empty (below Favorites/Recent). */
  showItemsWhenEmpty?: boolean
  /** Optional custom leading icon renderer per result row. */
  renderItemIcon?: (item: SearchResultItem<TMeta>) => ReactNode
  title?: string
  placeholder?: string
  emptyTitle?: string
  emptyDescription?: string
  className?: string
}

/**
 * Refined Spotlight search command canvas:
 * - Bidirectional `center-fade` / `top-slide` floating open & close animations
 * - Customizable `size` / `maxWidth`, `closeOnOutsideClick` (with tactile nudge feedback), and `closeOnEscape`
 * - Adaptive empty-vs-filled whitespace + ScrollFade gradients on list, preview, and quick badges
 * - Shimmer skeleton & stale-while-revalidating loading states (`loading` prop or async `onSearch`)
 * - Split Quick Look preview, Raycast `⌘K` Action Panel, Push/Pop drill-down, Ask AI & `⇧↵` Page Handoff
 */
export function SpotlightSearch<TMeta = unknown>({
  open,
  onOpenChange,
  query,
  onQueryChange,
  items = [],
  onSearch,
  loading = false,
  debounceMs = 180,
  groupLabels,
  limitPerGroup = 6,
  layout,
  motion = 'center-fade',
  size = 'md',
  maxWidth,
  closeOnOutsideClick = true,
  closeOnEscape = true,
  renderPreview,
  onOpenPreviewMedia,
  renderPreviewMedia,
  renderPreviewCodeBlock,
  renderPreviewMarkdown,
  onActiveItemChange,
  resultTabs,
  autoResultTabs = false,
  activeResultTab,
  defaultResultTab,
  onResultTabChange,
  scopes,
  defaultScope = DEFAULT_SEARCH_SCOPE,
  qualifiers = [],
  quickBadges,
  renderBadgeIcon,
  renderActionIcon,
  onSelect,
  onHandoff,
  handoffLabel,
  onAskAi,
  askAiLabel = '问 AI',
  enableShortcut = true,
  showHistory = true,
  initialHistory,
  recommendations,
  showRecommendationsWhenEmpty = true,
  onSelectRecommendation,
  renderRecommendationItem,
  renderRecommendationTags,
  persistHistory = true,
  historyStorageKey = 'larry-ui:spotlight-history:v1',
  maxRecent = 8,
  showItemsWhenEmpty,
  renderItemIcon,
  title = '全局搜索',
  placeholder = '搜索…',
  emptyTitle = '未找到匹配结果',
  emptyDescription = '试试其他关键词或调整筛选条件',
  className,
}: Readonly<SpotlightSearchProps<TMeta>>) {
  const listId = useId()
  const [internalQuery, setInternalQuery] = useState<SearchQueryState>(() =>
    createSearchState({}, defaultScope),
  )
  const state = query ?? internalQuery
  const setState = useCallback(
    (next: SearchQueryState) => {
      if (onQueryChange) onQueryChange(next)
      else setInternalQuery(next)
    },
    [onQueryChange],
  )

  const [draft, setDraft] = useState(state.text)
  const [scopeOpen, setScopeOpen] = useState(false)
  const [activeIndex, setActiveIndex] = useState(0)
  const [previewIndex, setPreviewIndex] = useState(0)
  const [activeEmptyIndex, setActiveEmptyIndex] = useState(0)
  const [tabIndicator, setTabIndicator] = useState<{ left: number; width: number } | null>(null)
  const [completionIdx, setCompletionIdx] = useState(0)
  const [completionDismissed, setCompletionDismissed] = useState(false)
  const [actionPanelOpen, setActionPanelOpen] = useState(false)
  const [actionIdx, setActionIdx] = useState(0)
  const [navStack, setNavStack] = useState<readonly SearchNavFrame<TMeta>[]>([])
  const [asyncGroups, setAsyncGroups] = useState<readonly SearchResultGroup<TMeta>[]>([])
  const [asyncTotal, setAsyncTotal] = useState(0)
  const [asyncLoading, setAsyncLoading] = useState(false)
  const [internalTabKey, setInternalTabKey] = useState<string>(
    defaultResultTab ?? resultTabs?.[0]?.key ?? DEFAULT_SEARCH_SCOPE,
  )

  const contentRef = useRef<HTMLDivElement | null>(null)
  const inputRef = useRef<HTMLInputElement | null>(null)
  const scopeListRef = useRef<HTMLDivElement | null>(null)
  const actionPanelRef = useRef<HTMLDivElement | null>(null)
  const rowRefs = useRef<Array<HTMLButtonElement | null>>([])
  const emptyRowRefs = useRef<Array<HTMLElement | null>>([])
  const tabButtonRefs = useRef<Record<string, HTMLButtonElement | null>>({})
  const swipeStartYRef = useRef<number | null>(null)
  const previewTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const keyboardNavLockRef = useRef(false)
  const lastPointerPosRef = useRef<{ x: number; y: number } | null>(null)
  const listFadeRef = useScrollFade<HTMLDivElement>(undefined, { axis: 'y', fadePx: 22 })
  const previewFadeRef = useScrollFade<HTMLElement>(undefined, { axis: 'y', fadePx: 22 })
  const badgesFadeRef = useScrollFade<HTMLDivElement>(undefined, { axis: 'x', fadePx: 18 })
  const tabListRef = useRef<HTMLDivElement | null>(null)
  const tabsFadeRef = useScrollFade<HTMLDivElement>(tabListRef, { axis: 'x', fadePx: 18 })
  const onScopeKeyDown = useRovingFocus(scopeListRef, { orientation: 'vertical' })
  const onTabsKeyDown = useRovingFocus(tabListRef, { orientation: 'horizontal' })
  const ime = useComposingKeyGuard()
  const isMobile = useIsMobile()
  const isTabletOrBelow = useIsTabletOrBelow()
  const asyncGuardRef = useRef(createAsyncSearchGuard())
  const onSearchRef = useRef(onSearch)
  onSearchRef.current = onSearch

  const isLoading = loading || asyncLoading
  const desktopLayout: SpotlightLayout =
    layout ??
    (renderPreview || renderPreviewMedia || items.some((i) => Boolean(i.preview))
      ? 'split'
      : 'list')
  // Split Quick Look aligns with Tailwind lg: (>=1024px) so 768-1023px portrait tablets stay clean single-column with breadcrumbs.
  const resolvedLayout: SpotlightLayout = isTabletOrBelow ? 'list' : desktopLayout
  const isSplit = resolvedLayout === 'split'
  const showKeyboardHighlight = !isMobile
  const activeFrame = navStack.length > 0 ? navStack[navStack.length - 1] : null
  const activeSourceItems = activeFrame ? activeFrame.items : items

  const historyStore = useMemo(
    () =>
      createSearchHistoryStore({
        storageKey: historyStorageKey,
        maxRecent,
        persist: persistHistory,
        defaultScope,
        scopes,
        initialEntries: initialHistory,
      }),
    [historyStorageKey, maxRecent, persistHistory, defaultScope, scopes, initialHistory],
  )
  const [historyTick, setHistoryTick] = useState(0)
  const { favorites, recent } = useMemo(() => {
    void historyTick
    return historyStore.getAll()
  }, [historyStore, historyTick])

  const cancelPreviewTimer = useCallback(() => {
    if (previewTimerRef.current !== null) {
      clearTimeout(previewTimerRef.current)
      previewTimerRef.current = null
    }
  }, [])

  // Keyboard navigation updates both list highlight and right Quick Look immediately (0ms)
  // and locks out synthetic pointerenter events caused by scrollIntoView under a stationary cursor.
  const selectIndexImmediate = useCallback(
    (next: number, fromKeyboard = false) => {
      cancelPreviewTimer()
      if (fromKeyboard) keyboardNavLockRef.current = true
      setActiveIndex(next)
      setPreviewIndex(next)
    },
    [cancelPreviewTimer],
  )

  // Pointer hover tracks the list highlight at 0ms (zero lag) while giving the heavy split
  // preview pane a light 50ms dwell so rapid vertical sweeps never thrash preview content.
  const selectIndexFromPointer = useCallback(
    (next: number) => {
      if (keyboardNavLockRef.current) return
      setActiveIndex(next)
      cancelPreviewTimer()
      if (!isSplit) {
        setPreviewIndex(next)
        return
      }
      previewTimerRef.current = setTimeout(() => {
        previewTimerRef.current = null
        setPreviewIndex(next)
      }, 50)
    },
    [cancelPreviewTimer, isSplit],
  )

  const unlockPointerOnRealMove = useCallback((x: number, y: number) => {
    const prev = lastPointerPosRef.current
    if (!prev) {
      lastPointerPosRef.current = { x, y }
      return
    }
    if (Math.abs(x - prev.x) >= 2 || Math.abs(y - prev.y) >= 2) {
      lastPointerPosRef.current = { x, y }
      keyboardNavLockRef.current = false
    }
  }, [])

  useEffect(() => {
    if (!open) {
      cancelPreviewTimer()
      keyboardNavLockRef.current = false
      lastPointerPosRef.current = null
      selectIndexImmediate(0)
      setActiveEmptyIndex(0)
      setCompletionDismissed(false)
      setActionPanelOpen(false)
      setNavStack([])
    }
  }, [open, cancelPreviewTimer, selectIndexImmediate])

  useEffect(() => {
    return () => {
      cancelPreviewTimer()
    }
  }, [cancelPreviewTimer])

  useEffect(() => {
    if (!ime.isComposingRef.current && state.text !== draft) {
      setDraft(state.text)
    }
  }, [state.text])

  const completion = useMemo(
    () => (completionDismissed ? null : getQualifierCompletion(draft, qualifiers)),
    [completionDismissed, draft, qualifiers],
  )

  useEffect(() => {
    setCompletionDismissed(false)
  }, [draft])

  useEffect(() => {
    setCompletionIdx(0)
  }, [completion?.qualifierKey, completion?.fragment])

  const hasQuery = hasActiveSearchQuery(state, defaultScope)
  const hasAnyRecommendations = Boolean(
    showRecommendationsWhenEmpty &&
      recommendations &&
      recommendations.some((sec) => sec.items.length > 0),
  )
  const hasAnyHistory = showHistory && (favorites.length > 0 || recent.length > 0)
  const effectiveShowEmptyItems =
    Boolean(activeFrame) ||
    (showItemsWhenEmpty !== undefined
      ? showItemsWhenEmpty
      : isSplit && !hasAnyRecommendations && !hasAnyHistory)

  // Async remote search with debounce, delayed spinner (>140ms) & AbortController seq guard
  useEffect(() => {
    if (!open || !onSearchRef.current || activeFrame) {
      setAsyncLoading(false)
      return
    }
    if (!hasQuery && !effectiveShowEmptyItems) {
      asyncGuardRef.current.cancel()
      setAsyncGroups([])
      setAsyncTotal(0)
      setAsyncLoading(false)
      return
    }

    const guard = asyncGuardRef.current
    let spinnerTimer: ReturnType<typeof setTimeout> | null = null
    const debounceTimer = setTimeout(() => {
      const { seq, signal } = guard.start()
      spinnerTimer = setTimeout(() => {
        if (guard.isCurrent(seq)) setAsyncLoading(true)
      }, 140)

      onSearchRef
        .current?.(state, signal)
        .then((res) => {
          if (!guard.isCurrent(seq)) return
          if (spinnerTimer) clearTimeout(spinnerTimer)
          setAsyncLoading(false)
          if (Array.isArray(res)) {
            const list = res as readonly SearchResultItem<TMeta>[]
            const grouped = filterSearchItems<TMeta>(
              list,
              createSearchState({ scope: defaultScope }, defaultScope),
              {
                defaultScope,
                groupLabels,
                limitPerGroup,
              },
            )
            setAsyncGroups(grouped.groups)
            setAsyncTotal(list.length)
          } else {
            const obj = res as { groups: readonly SearchResultGroup<TMeta>[]; totalCount?: number }
            setAsyncGroups(obj.groups)
            const count =
              obj.totalCount ?? obj.groups.reduce((acc, g) => acc + g.items.length, 0)
            setAsyncTotal(count)
          }
        })
        .catch(() => {
          if (!guard.isCurrent(seq)) return
          if (spinnerTimer) clearTimeout(spinnerTimer)
          setAsyncLoading(false)
        })
    }, debounceMs)

    return () => {
      clearTimeout(debounceTimer)
      if (spinnerTimer) clearTimeout(spinnerTimer)
    }
  }, [
    open,
    activeFrame,
    state,
    hasQuery,
    effectiveShowEmptyItems,
    debounceMs,
    defaultScope,
    groupLabels,
    limitPerGroup,
  ])

  const clientFiltered = useMemo(() => {
    if (onSearch && !activeFrame) return null
    if (!hasQuery && !effectiveShowEmptyItems) {
      return { groups: [] as SearchResultGroup<TMeta>[], totalCount: 0 }
    }
    return filterSearchItems(activeSourceItems, state, {
      defaultScope,
      groupLabels,
      limitPerGroup,
    })
  }, [
    onSearch,
    activeFrame,
    activeSourceItems,
    state,
    hasQuery,
    effectiveShowEmptyItems,
    defaultScope,
    groupLabels,
    limitPerGroup,
  ])

  const baseGroups = onSearch && !activeFrame ? asyncGroups : (clientFiltered?.groups ?? [])
  const baseTotalCount = onSearch && !activeFrame ? asyncTotal : (clientFiltered?.totalCount ?? 0)
  const baseFlatItems = useMemo(() => baseGroups.flatMap((g) => g.items), [baseGroups])

  const resolvedResultTabs = useMemo<readonly SpotlightResultTab<TMeta>[]>(() => {
    if (activeFrame) return []
    if (resultTabs && resultTabs.length > 0) return resultTabs
    if (!autoResultTabs || baseGroups.length <= 1) return []
    return [
      { key: DEFAULT_SEARCH_SCOPE, label: '全部' },
      ...baseGroups.map((g) => ({ key: g.key, label: g.label })),
    ]
  }, [activeFrame, resultTabs, autoResultTabs, baseGroups])

  const tabAllKey = resolvedResultTabs[0]?.key ?? DEFAULT_SEARCH_SCOPE
  const currentTabKey = activeResultTab ?? internalTabKey
  const activeTabDef = useMemo(() => {
    if (resolvedResultTabs.length === 0) return null
    return resolvedResultTabs.find((t) => t.key === currentTabKey) ?? resolvedResultTabs[0] ?? null
  }, [resolvedResultTabs, currentTabKey])

  const setResultTab = useCallback(
    (nextKey: string) => {
      if (activeResultTab === undefined) setInternalTabKey(nextKey)
      onResultTabChange?.(nextKey)
    },
    [activeResultTab, onResultTabChange],
  )

  useEffect(() => {
    if (resolvedResultTabs.length === 0) return
    if (activeResultTab === undefined && !resolvedResultTabs.some((t) => t.key === internalTabKey)) {
      setInternalTabKey(resolvedResultTabs[0]!.key)
    }
  }, [resolvedResultTabs, activeResultTab, internalTabKey])

  const resultTabCounts = useMemo(
    () => computeResultTabCounts(baseFlatItems, resolvedResultTabs, tabAllKey),
    [baseFlatItems, resolvedResultTabs, tabAllKey],
  )

  const tabFiltered = useMemo(
    () => filterGroupsByResultTab(baseGroups, activeTabDef, tabAllKey),
    [baseGroups, activeTabDef, tabAllKey],
  )

  const groups = resolvedResultTabs.length > 0 ? tabFiltered.groups : baseGroups
  const totalCount = resolvedResultTabs.length > 0 ? tabFiltered.totalCount : baseTotalCount

  const flatItems = useMemo(() => groups.flatMap((g) => g.items), [groups])
  const activeItem = flatItems[activeIndex] ?? null
  const previewItem = flatItems[previewIndex] ?? activeItem

  const onActiveItemChangeRef = useRef(onActiveItemChange)
  onActiveItemChangeRef.current = onActiveItemChange
  const latestStateRef = useRef(state)
  latestStateRef.current = state
  const lastReportedActiveKeyRef = useRef<string | null>(null)
  const previewItemRef = useRef(previewItem)
  previewItemRef.current = previewItem

  const activeReportKey = open && previewItem ? `${navStack.length}:${previewItem.id}` : null
  useEffect(() => {
    if (activeReportKey === lastReportedActiveKeyRef.current) return
    lastReportedActiveKeyRef.current = activeReportKey
    onActiveItemChangeRef.current?.(activeReportKey ? previewItemRef.current : null, latestStateRef.current)
  }, [activeReportKey])
  const showInitialSkeleton = isLoading && baseFlatItems.length === 0
  const hasHistoryEntries = showHistory && (favorites.length > 0 || recent.length > 0)
  const hasRecommendations = Boolean(
    showRecommendationsWhenEmpty &&
      !activeFrame &&
      !hasQuery &&
      !showInitialSkeleton &&
      recommendations &&
      recommendations.some((sec) => sec.items.length > 0),
  )
  const navigableEmptyItems = useMemo(() => {
    if (activeFrame || hasQuery || showInitialSkeleton) return []
    const list: Array<
      | { kind: 'history'; entry: SearchHistoryEntry }
      | {
          kind: 'rec'
          item: SpotlightRecommendationItem<TMeta>
          section: SpotlightRecommendationSection<TMeta>
        }
    > = []
    if (hasHistoryEntries && !hasRecommendations) {
      for (const entry of favorites) list.push({ kind: 'history', entry })
      for (const entry of recent) list.push({ kind: 'history', entry })
    }
    if (hasRecommendations && recommendations) {
      for (const sec of recommendations) {
        if ((sec.layout ?? 'list') === 'chips') continue
        for (const item of sec.items) {
          if (!item.disabled) list.push({ kind: 'rec', item, section: sec })
        }
      }
    }
    return list
  }, [
    activeFrame,
    hasQuery,
    showInitialSkeleton,
    hasHistoryEntries,
    hasRecommendations,
    favorites,
    recent,
    recommendations,
  ])
  const isEmptyNavMode = flatItems.length === 0 && navigableEmptyItems.length > 0
  const activeEmptyEntry = isEmptyNavMode ? (navigableEmptyItems[activeEmptyIndex] ?? null) : null
  const showSplitPane = isSplit && (showInitialSkeleton || flatItems.length > 0)

  const activeItemActions = useMemo<readonly SearchItemAction<TMeta>[]>(() => {
    if (!activeItem) return []
    const list: SearchItemAction<TMeta>[] = []
    if (activeItem.children && activeItem.children.length > 0) {
      list.push({
        id: '__drill_down__',
        label: activeItem.drillDownTitle ? `进入「${activeItem.drillDownTitle}」` : '进入子视图',
        shortcut: '→',
        onSelect: () => pushSubView(activeItem),
      })
    }
    list.push({
      id: '__primary__',
      label: activeItem.primaryActionLabel ?? '打开',
      shortcut: '↵',
      onSelect: (it, st) => {
        recordCurrentQuery(st)
        onSelect(it, st)
        onOpenChange(false)
      },
    })
    if (activeItem.actions) {
      for (const act of activeItem.actions) list.push(act)
    }
    if (onHandoff && hasQuery) {
      list.push({
        id: '__handoff__',
        label: handoffLabel ?? '在搜索页查看全部',
        shortcut: '⇧↵',
        onSelect: () => commitHandoff(),
      })
    }
    return list
  }, [activeItem, onHandoff, hasQuery, handoffLabel])

  useEffect(() => {
    selectIndexImmediate(0)
    setActiveEmptyIndex(0)
    setActionPanelOpen(false)
  }, [state.text, state.scope, state.tokens.length, navStack.length, activeTabDef?.key, selectIndexImmediate])

  useEffect(() => {
    if (navigableEmptyItems.length > 0 && activeEmptyIndex >= navigableEmptyItems.length) {
      setActiveEmptyIndex(navigableEmptyItems.length - 1)
    }
  }, [navigableEmptyItems.length, activeEmptyIndex])

  useEffect(() => {
    if (!actionPanelOpen) return
    function onPointerDown(e: PointerEvent) {
      const target = e.target as Node | null
      if (!target) return
      if (actionPanelRef.current?.contains(target)) return
      const trigger = contentRef.current?.querySelector('[data-slot="spotlight-actions-trigger"]')
      if (trigger?.contains(target)) return
      setActionPanelOpen(false)
    }
    document.addEventListener('pointerdown', onPointerDown)
    return () => document.removeEventListener('pointerdown', onPointerDown)
  }, [actionPanelOpen])

  useEffect(() => {
    if (!isEmptyNavMode || !open) return
    const el = emptyRowRefs.current[activeEmptyIndex]
    if (el) el.scrollIntoView({ block: 'nearest' })
  }, [activeEmptyIndex, isEmptyNavMode, open])

  // Measure sliding tab underline indicator on tab change, count updates, open, portal mount, and resize.
  const showResultTabs = resolvedResultTabs.length > 1 && (hasQuery || baseFlatItems.length > 0)

  const measureTabIndicator = useCallback(() => {
    if (!open || !showResultTabs || !activeTabDef) {
      setTabIndicator(null)
      return
    }
    const btn = tabButtonRefs.current[activeTabDef.key]
    if (!btn) return
    const inset = 8
    const nextLeft = btn.offsetLeft + inset
    const nextWidth = Math.max(12, btn.offsetWidth - inset * 2)
    setTabIndicator((prev) =>
      prev && prev.left === nextLeft && prev.width === nextWidth
        ? prev
        : { left: nextLeft, width: nextWidth },
    )
  }, [open, showResultTabs, activeTabDef])

  useLayoutEffect(() => {
    if (!open || !showResultTabs || !activeTabDef) {
      setTabIndicator(null)
      return
    }
    measureTabIndicator()
    // Radix Dialog.Portal mounts asynchronously after open flips true; re-measure on next frame.
    const rafId = requestAnimationFrame(() => {
      measureTabIndicator()
      const btn = tabButtonRefs.current[activeTabDef.key]
      if (btn && typeof btn.scrollIntoView === 'function') {
        const reduced =
          typeof window !== 'undefined' &&
          typeof window.matchMedia === 'function' &&
          window.matchMedia('(prefers-reduced-motion: reduce)').matches
        btn.scrollIntoView({
          behavior: reduced ? 'auto' : 'smooth',
          inline: 'nearest',
          block: 'nearest',
        })
      }
    })
    const container = tabListRef.current
    if (!container || typeof ResizeObserver === 'undefined') {
      return () => cancelAnimationFrame(rafId)
    }
    const ro = new ResizeObserver(measureTabIndicator)
    ro.observe(container)
    return () => {
      cancelAnimationFrame(rafId)
      ro.disconnect()
    }
  }, [open, showResultTabs, resolvedResultTabs, activeTabDef, resultTabCounts, measureTabIndicator])

  useEffect(() => {
    setActionIdx(0)
  }, [actionPanelOpen, activeItem?.id])

  useEffect(() => {
    const el = rowRefs.current[activeIndex]
    if (el && open) {
      el.scrollIntoView({ block: 'nearest' })
    }
  }, [activeIndex, open])

  useEffect(() => {
    if (!enableShortcut) return
    function onKeyDown(e: KeyboardEvent) {
      if (isComposingKey(e)) return
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k' && !e.altKey) {
        e.preventDefault()
        if (open && activeItemActions.length > 1) {
          setActionPanelOpen((prev) => !prev)
          return
        }
        onOpenChange(!open)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [enableShortcut, open, onOpenChange, activeItemActions.length])

  const activeScopeObj = useMemo(
    () => scopes?.find((s) => s.key === state.scope) ?? scopes?.[0],
    [scopes, state.scope],
  )

  const unmatchedTokens = useMemo(() => {
    if (!quickBadges || quickBadges.length === 0) return state.tokens
    return state.tokens.filter(
      (tok) => !quickBadges.some((b) => b.token && sameFilterToken(b.token, tok)),
    )
  }, [quickBadges, state.tokens])

  const hasScopeDropdown = !activeFrame && Boolean(scopes && scopes.length > 1)
  const hasActiveScopeBadge = Boolean(
    !activeFrame &&
      state.scope !== defaultScope &&
      quickBadges?.some((b) => b.scope === state.scope && isBadgeActive(b)),
  )
  const showUnmatchedScopeChip =
    !activeFrame && state.scope !== defaultScope && !hasScopeDropdown && !hasActiveScopeBadge
  const showFilterStrip =
    !activeFrame &&
    Boolean(
      (quickBadges && quickBadges.length > 0) || unmatchedTokens.length > 0 || showUnmatchedScopeChip,
    )

  const resolvedPlaceholder =
    activeFrame?.placeholder ?? activeScopeObj?.placeholder ?? placeholder

  function triggerOutsideNudge() {
    const el = contentRef.current
    if (!el || typeof el.animate !== 'function') return
    if (
      typeof window !== 'undefined' &&
      typeof window.matchMedia === 'function' &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
      return
    }
    el.animate(
      [
        { transform: 'scale(1)' },
        { transform: 'scale(1.012)', offset: 0.4 },
        { transform: 'scale(0.996)', offset: 0.75 },
        { transform: 'scale(1)' },
      ],
      { duration: 200, easing: 'ease-out' },
    )
  }

  function recordCurrentQuery(targetState: SearchQueryState) {
    if (hasActiveSearchQuery(targetState, defaultScope)) {
      historyStore.record(targetState)
      setHistoryTick((t) => t + 1)
    }
  }

  function pushSubView(item: SearchResultItem<TMeta>) {
    if (!item.children || item.children.length === 0) return
    setNavStack((prev) => [
      ...prev,
      {
        id: item.id,
        title: item.drillDownTitle ?? item.title,
        placeholder: item.drillDownPlaceholder ?? `在「${item.title}」中过滤…`,
        items: item.children!,
        savedQuery: state,
      },
    ])
    setDraft('')
    setState(createSearchState({}, defaultScope))
    setActionPanelOpen(false)
    inputRef.current?.focus()
  }

  function popSubView() {
    if (navStack.length === 0) return
    const last = navStack[navStack.length - 1]
    setNavStack((prev) => prev.slice(0, -1))
    setDraft(last.savedQuery.text)
    setState(last.savedQuery)
    setActionPanelOpen(false)
    inputRef.current?.focus()
  }

  function applyCompletion(sug: NonNullable<typeof completion>['suggestions'][number]) {
    if (!completion || !sug.value) return
    const before = draft.slice(0, completion.replaceStart).trimEnd()
    const nextDraft = before ? `${before} ` : ''
    const token = buildFilterToken(sug.key, sug.value, qualifiers)
    const nextTokens = state.tokens.some((t) => sameFilterToken(t, token))
      ? state.tokens
      : [...state.tokens, token]
    setDraft(nextDraft)
    setState({ ...state, text: nextDraft, tokens: nextTokens })
    inputRef.current?.focus()
  }

  function handleDraftChange(raw: string, nativeComposing: boolean) {
    if (!nativeComposing && !ime.isComposingRef.current && qualifiers.length > 0) {
      const committed = commitTrailingQualifier(raw, qualifiers)
      if (committed.token) {
        const nextTokens = state.tokens.some((t) => sameFilterToken(t, committed.token!))
          ? state.tokens
          : [...state.tokens, committed.token]
        setDraft(committed.nextDraft)
        setState({ ...state, text: committed.nextDraft, tokens: nextTokens })
        return
      }
    }
    setDraft(raw)
    if (!nativeComposing && !ime.isComposingRef.current) {
      setState({ ...state, text: raw })
    }
  }

  function commitSelect(item: SearchResultItem<TMeta>) {
    if (item.disabled) return
    if (item.children && item.children.length > 0) {
      pushSubView(item)
      return
    }
    recordCurrentQuery(state)
    onSelect(item, state)
    onOpenChange(false)
  }

  function runAction(action: SearchItemAction<TMeta>) {
    if (!activeItem || action.disabled) return
    setActionPanelOpen(false)
    action.onSelect(activeItem, state)
    if (action.id !== '__drill_down__' && action.id !== '__primary__' && action.id !== '__handoff__') {
      recordCurrentQuery(state)
      onOpenChange(false)
    }
  }

  function commitHandoff() {
    if (!onHandoff) return
    const nextState: SearchQueryState = { ...state, text: draft }
    recordCurrentQuery(nextState)
    onHandoff(nextState)
    onOpenChange(false)
  }

  function commitAskAi() {
    if (!onAskAi) return
    const text = draft.trim() || state.text.trim()
    if (!text) return
    const nextState: SearchQueryState = { ...state, text }
    recordCurrentQuery(nextState)
    onAskAi(text, nextState)
    onOpenChange(false)
  }

  function applyHistoryEntry(entry: SearchHistoryEntry) {
    setDraft(entry.query.text)
    setState(createSearchState(entry.query, defaultScope))
    inputRef.current?.focus()
  }

  function handleRecommendationSelect(
    item: SpotlightRecommendationItem<TMeta>,
    section: SpotlightRecommendationSection<TMeta>,
  ) {
    if (item.disabled) return
    if (item.onSelect) {
      item.onSelect(item)
      return
    }
    if (item.query !== undefined) {
      const nextState =
        typeof item.query === 'string'
          ? createSearchState({ text: item.query }, defaultScope)
          : createSearchState(item.query, defaultScope)
      setDraft(nextState.text)
      setState(nextState)
      recordCurrentQuery(nextState)
      inputRef.current?.focus()
    }
    onSelectRecommendation?.(item, section)
  }

  function removeToken(tok: SearchFilterToken) {
    setState({
      ...state,
      tokens: state.tokens.filter((t) => !sameFilterToken(t, tok)),
    })
    inputRef.current?.focus()
  }

  function clearFiltersOnly() {
    setState({ ...state, scope: defaultScope, tokens: [] })
    inputRef.current?.focus()
  }

  function clearAll() {
    setDraft('')
    setState(createSearchState({}, defaultScope))
    inputRef.current?.focus()
  }

  function isBadgeActive(badge: SearchQuickBadge): boolean {
    if (badge.token && !state.tokens.some((t) => sameFilterToken(t, badge.token!))) return false
    if (badge.scope && state.scope !== badge.scope) return false
    if (badge.text && state.text.trim().toLowerCase() !== badge.text.trim().toLowerCase()) return false
    return Boolean(badge.token || badge.scope || badge.text)
  }

  function handleBadgeToggle(badge: SearchQuickBadge) {
    let nextTokens = [...state.tokens]
    let nextScope = state.scope
    let nextText = state.text
    if (badge.token) nextTokens = toggleFilterToken(nextTokens, badge.token)
    if (badge.scope) nextScope = state.scope === badge.scope ? defaultScope : badge.scope
    if (badge.text !== undefined) {
      const same = state.text.trim().toLowerCase() === badge.text.trim().toLowerCase()
      nextText = same ? '' : badge.text
      setDraft(nextText)
    }
    setState({ ...state, text: nextText, scope: nextScope, tokens: nextTokens })
    inputRef.current?.focus()
  }

  function formatHistoryMeta(entry: SearchHistoryEntry): string[] {
    const parts: string[] = []
    if (entry.query.scope && entry.query.scope !== defaultScope) {
      const scopeLabel = scopes?.find((s) => s.key === entry.query.scope)?.label ?? entry.query.scope
      parts.push(scopeLabel)
    }
    for (const tok of entry.query.tokens) {
      parts.push(`${tok.label}:${tok.displayValue ?? tok.value}`)
    }
    return parts
  }

  function renderFavoriteCard(entry: SearchHistoryEntry, navIdx: number) {
    const isActive = showKeyboardHighlight && isEmptyNavMode && navIdx >= 0 && navIdx === activeEmptyIndex
    const metaParts = formatHistoryMeta(entry)
    const displayTitle = entry.query.text.trim() || metaParts[0] || entry.label
    const subParts = entry.query.text.trim() ? metaParts : metaParts.slice(1)
    const countPart = entry.usedCount >= 2 ? `${entry.usedCount}次` : ''
    const subtitle = [...subParts, countPart].filter(Boolean).join(' · ')

    return (
      <div
        key={entry.id}
        id={`${listId}-empty-hist-${entry.id}`}
        ref={(el) => {
          if (navIdx >= 0) emptyRowRefs.current[navIdx] = el
        }}
        data-slot="spotlight-history-row"
        data-favorite="true"
        data-active={isActive ? 'true' : 'false'}
        data-used-count={entry.usedCount}
        onPointerEnter={(e) => {
          if (e.pointerType !== 'mouse') return
          if (isEmptyNavMode && navIdx >= 0 && !keyboardNavLockRef.current) {
            setActiveEmptyIndex(navIdx)
          }
        }}
        className={joinClass(
          'group relative flex items-center gap-2 rounded-lg border px-2.5 py-2 transition-[background-color,border-color] active:bg-accent/80',
          isActive
            ? 'border-brand-accent/40 bg-accent/90'
            : 'border-border/75 bg-card/85',
        )}
      >
        <button
          type="button"
          onClick={() => applyHistoryEntry(entry)}
          className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 text-left outline-none"
        >
          <span
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-md bg-brand-accent-bg text-brand-accent"
            aria-hidden="true"
          >
            <RiStarFill className="size-3.5" />
          </span>
          <span className="min-w-0 flex-1">
            <span className="block truncate text-[12.5px] font-medium text-foreground">
              {displayTitle}
            </span>
            {subtitle && (
              <span className="mt-0.5 block truncate text-[10.5px] tabular-nums text-muted-foreground">
                {subtitle}
              </span>
            )}
          </span>
        </button>

        <div className="flex shrink-0 items-center gap-1">
          <button
            type="button"
            data-compact-target=""
            aria-label={`取消收藏 ${entry.label}`}
            onClick={() => {
              historyStore.toggleFavorite(entry.id)
              setHistoryTick((t) => t + 1)
            }}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-brand-accent opacity-100 transition-opacity duration-150 hover:bg-card sm:size-6 sm:opacity-0 sm:delay-0 sm:group-hover:opacity-100 sm:group-hover:delay-[120ms] sm:group-focus-within:opacity-100 sm:group-focus-within:delay-0 [@media(hover:none)]:opacity-100"
          >
            <RiStarFill className="size-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            data-compact-target=""
            aria-label={`删除记录 ${entry.label}`}
            onClick={() => {
              historyStore.remove(entry.id)
              setHistoryTick((t) => t + 1)
            }}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-100 transition-opacity duration-150 hover:bg-card hover:text-destructive sm:size-6 sm:opacity-0 sm:delay-0 sm:group-hover:opacity-100 sm:group-hover:delay-[120ms] sm:group-focus-within:opacity-100 sm:group-focus-within:delay-0 [@media(hover:none)]:opacity-100"
          >
            <RiDeleteBin6Line className="size-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
    )
  }

  function renderWeightedRecentRow(entry: SearchHistoryEntry, navIdx: number) {
    const isActive = showKeyboardHighlight && isEmptyNavMode && navIdx >= 0 && navIdx === activeEmptyIndex
    const tier = getSearchHistoryWeightTier(entry)
    const metaParts = formatHistoryMeta(entry)
    const displayText = entry.query.text.trim() || metaParts[0] || entry.label
    const subMeta = entry.query.text.trim() ? metaParts.join(' · ') : metaParts.slice(1).join(' · ')
    const relTime = formatRelativeSearchTime(entry.lastUsedAt)
    const signalParts = [entry.usedCount >= 2 ? `${entry.usedCount}次` : '', relTime].filter(Boolean)

    return (
      <div
        key={entry.id}
        id={`${listId}-empty-hist-${entry.id}`}
        ref={(el) => {
          if (navIdx >= 0) emptyRowRefs.current[navIdx] = el
        }}
        data-slot="spotlight-history-row"
        data-favorite="false"
        data-weight-tier={tier}
        data-used-count={entry.usedCount}
        data-active={isActive ? 'true' : 'false'}
        onPointerEnter={(e) => {
          if (e.pointerType !== 'mouse') return
          if (isEmptyNavMode && navIdx >= 0 && !keyboardNavLockRef.current) {
            setActiveEmptyIndex(navIdx)
          }
        }}
        className={joinClass(
          'group relative flex min-h-11 items-center gap-2.5 rounded-lg px-2.5 py-1.5 active:bg-accent/80 md:min-h-9',
          isActive && 'bg-accent/90 text-accent-foreground',
        )}
      >
        {isActive && (
          <span
            aria-hidden="true"
            className="absolute top-2 bottom-2 left-0.5 w-[2.5px] rounded-full bg-brand-accent"
          />
        )}

        <button
          type="button"
          onClick={() => applyHistoryEntry(entry)}
          className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 text-left outline-none"
        >
          <span
            className={joinClass(
              'inline-flex size-5 shrink-0 items-center justify-center',
              tier === 'high'
                ? 'text-brand-accent-text'
                : tier === 'medium'
                  ? 'text-foreground'
                  : 'text-muted-foreground',
            )}
            aria-hidden="true"
          >
            {tier === 'high' ? (
              <RiFireLine className="size-3.5" />
            ) : (
              <RiHistoryLine className="size-3.5" />
            )}
          </span>
          <span className="min-w-0 flex-1">
            <span className="flex min-w-0 items-center gap-2">
              <span
                className={joinClass(
                  'truncate text-[13px] md:text-[12.5px]',
                  tier === 'high'
                    ? 'font-medium text-foreground'
                    : tier === 'medium'
                      ? 'font-medium text-foreground'
                      : 'font-normal text-foreground',
                )}
              >
                {displayText}
              </span>
              {tier === 'high' && (
                <span className="shrink-0 rounded bg-brand-accent-bg px-1 py-0.5 text-[9.5px] leading-none font-semibold text-brand-accent-text">
                  高频
                </span>
              )}
              {subMeta && (
                <span className="hidden truncate text-[11px] text-muted-foreground sm:inline [@media(hover:none)]:hidden">
                  {subMeta}
                </span>
              )}
            </span>
            {(subMeta || signalParts.length > 0) && (
              <span className="mt-0.5 block truncate text-[10.5px] tabular-nums text-muted-foreground sm:hidden [@media(hover:none)]:block">
                {[subMeta, ...signalParts].filter(Boolean).join(' · ')}
              </span>
            )}
          </span>
        </button>

        <div className="relative flex shrink-0 items-center justify-end">
          {signalParts.length > 0 && (
            <span className="hidden font-mono text-[10.5px] tabular-nums text-muted-foreground transition-opacity duration-150 sm:inline sm:delay-0 sm:group-hover:opacity-0 sm:group-hover:delay-[120ms] sm:group-focus-within:opacity-0 sm:group-focus-within:delay-0 [@media(hover:none)]:hidden">
              {signalParts.join(' · ')}
            </span>
          )}
          <div className="flex items-center gap-1 sm:absolute sm:right-0 [@media(hover:none)]:static">
            <button
              type="button"
              data-compact-target=""
              aria-label={`收藏搜索 ${entry.label}`}
              onClick={() => {
                historyStore.toggleFavorite(entry.id)
                setHistoryTick((t) => t + 1)
              }}
              className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-100 transition-opacity duration-150 hover:bg-card hover:text-brand-accent sm:size-6 sm:opacity-0 sm:delay-0 sm:group-hover:opacity-100 sm:group-hover:delay-[120ms] sm:group-focus-within:opacity-100 sm:group-focus-within:delay-0 [@media(hover:none)]:opacity-100"
            >
              <RiStarLine className="size-3.5" aria-hidden="true" />
            </button>

            <button
              type="button"
              data-compact-target=""
              aria-label={`删除记录 ${entry.label}`}
              onClick={() => {
                historyStore.remove(entry.id)
                setHistoryTick((t) => t + 1)
              }}
              className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-100 transition-opacity duration-150 hover:bg-card hover:text-destructive sm:size-6 sm:opacity-0 sm:delay-0 sm:group-hover:opacity-100 sm:group-hover:delay-[120ms] sm:group-focus-within:opacity-100 sm:group-focus-within:delay-0 [@media(hover:none)]:opacity-100"
            >
              <RiDeleteBin6Line className="size-3.5" aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>
    )
  }

  const acListId = `${listId}-ac`
  const resultsListId = `${listId}-results`
  const showAutocomplete = Boolean(completion && completion.suggestions.length > 0)
  const activeControlsId = showAutocomplete
    ? acListId
    : groups.length > 0
      ? resultsListId
      : undefined
  const activeDescendantId = showAutocomplete && completion?.suggestions[completionIdx]
    ? `${acListId}-opt-${completion.suggestions[completionIdx].id}`
    : flatItems.length > 0 && flatItems[activeIndex]
      ? `${listId}-opt-${flatItems[activeIndex].id}`
      : undefined

  const customMaxWidthStyle =
    !isMobile && maxWidth !== undefined
      ? {
          maxWidth:
            typeof maxWidth === 'number' && Number.isFinite(maxWidth)
              ? `${Math.round(maxWidth)}px`
              : String(maxWidth),
        }
      : undefined

  const widthPresetCls = isMobile
    ? ''
    : maxWidth
      ? 'md:w-[calc(100vw-2rem)]'
      : isSplit
        ? SPOTLIGHT_WIDTH_MAP[size].split
        : SPOTLIGHT_WIDTH_MAP[size].list

  // Mobile (<768px) uses a unified top slide-down drawer; desktop uses floating Spotlight heights.
  const heightCls = isMobile
    ? 'max-h-[88dvh]'
    : showSplitPane
      ? 'md:h-[min(540px,74dvh)]'
      : 'md:max-h-[min(520px,74dvh)]'

  let runningIdx = 0
  let runningEmptyIdx = 0

  return (
    <Dialog.Root
      open={open}
      onOpenChange={onOpenChange}
    >
      <Dialog.Portal>
        <Dialog.Overlay
          data-slot="spotlight-backdrop"
          className="larry-spotlight-backdrop fixed inset-0 z-50 bg-black/45"
        />
        <Dialog.Content
          ref={contentRef}
          data-slot="spotlight-search"
          data-layout={resolvedLayout}
          data-mobile-sheet={isMobile ? 'true' : 'false'}
          data-motion={motion}
          data-size={size}
          data-loading={isLoading ? 'true' : 'false'}
          data-outside-close={closeOnOutsideClick ? 'true' : 'false'}
          style={customMaxWidthStyle}
          aria-describedby={undefined}
          onOpenAutoFocus={(e) => {
            e.preventDefault()
            inputRef.current?.focus({ preventScroll: true })
          }}
          onPointerDownOutside={(e) => {
            if (!closeOnOutsideClick) {
              e.preventDefault()
              triggerOutsideNudge()
            }
          }}
          onInteractOutside={(e) => {
            if (!closeOnOutsideClick) {
              e.preventDefault()
            }
          }}
          onEscapeKeyDown={(e) => {
            if (ime.isGuardedKey(e) || isComposingKey(e)) {
              e.preventDefault()
              return
            }
            if (showAutocomplete) {
              e.preventDefault()
              setCompletionDismissed(true)
              return
            }
            if (actionPanelOpen) {
              e.preventDefault()
              setActionPanelOpen(false)
              inputRef.current?.focus()
              return
            }
            if (navStack.length > 0) {
              e.preventDefault()
              popSubView()
              return
            }
            if (!closeOnEscape) {
              e.preventDefault()
              triggerOutsideNudge()
            }
          }}
          className={joinClass(
            'fixed inset-x-0 top-0 z-50 flex w-full max-w-none flex-col overflow-hidden rounded-b-2xl border-b border-border bg-popover pt-[env(safe-area-inset-top)] text-popover-foreground shadow-2xl outline-none md:top-[11vh] md:mx-auto md:rounded-[var(--r-panel,14px)] md:border md:pt-0 md:ring-1 md:ring-border/60',
            motion === 'instant'
              ? ''
              : motion === 'top-slide'
                ? 'larry-spotlight-top'
                : 'larry-spotlight-center',
            widthPresetCls,
            heightCls,
            className,
          )}
        >
          <Dialog.Title className="sr-only">{title}</Dialog.Title>

          {/* Animated top beam sheen while searching asynchronously */}
          <div
            data-slot="spotlight-loading-track"
            className={joinClass(
              'h-[2px] w-full shrink-0 overflow-hidden transition-colors duration-150',
              isLoading ? 'bg-brand-accent/15' : 'bg-transparent',
            )}
          >
            {isLoading && (
              <div className="larry-spotlight-beam h-full rounded-full bg-brand-accent" />
            )}
          </div>

          {/* Top Command Input Bar (always crisp single-line; active filters live in unified filter strip below) */}
          <div className="relative flex h-13.5 shrink-0 items-center gap-2.5 border-b border-border px-3.5 md:px-4">
            {activeFrame ? (
              <button
                type="button"
                data-slot="spotlight-back-btn"
                aria-label={`${activeFrame.title}，返回上一级`}
                onClick={popSubView}
                className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-lg border border-border-control bg-secondary/80 px-2 text-xs font-medium text-foreground transition-colors hover:bg-accent"
              >
                <RiArrowLeftLine className="size-3.5" aria-hidden="true" />
                <span className="max-w-[96px] truncate sm:max-w-[130px]">{activeFrame.title}</span>
              </button>
            ) : isLoading ? (
              <RiLoader4Line className="size-4.5 shrink-0 text-brand-accent motion-safe:animate-spin" aria-hidden="true" />
            ) : (
              <RiSearchLine className="size-4.5 shrink-0 text-muted-foreground" aria-hidden="true" />
            )}

            <div className="flex min-w-0 flex-1 items-center">
              <input
                ref={inputRef}
                data-plain-input=""
                data-slot="spotlight-input"
                type="text"
                enterKeyHint="search"
                autoComplete="off"
                spellCheck={false}
                role="combobox"
                aria-expanded={Boolean(activeControlsId)}
                aria-controls={activeControlsId}
                aria-activedescendant={activeDescendantId}
                aria-autocomplete="list"
                aria-label={title}
                value={draft}
                onChange={(e) => {
                  const nativeComposing =
                    (e.nativeEvent as InputEvent | undefined)?.isComposing ?? false
                  handleDraftChange(e.target.value, nativeComposing)
                }}
                onCompositionStart={ime.onCompositionStart}
                onCompositionEnd={(e) => {
                  ime.onCompositionEnd()
                  handleDraftChange(e.currentTarget.value, false)
                }}
                onKeyDown={(e) => {
                  if (ime.isGuardedKey(e)) return

                  if (actionPanelOpen && activeItemActions.length > 0) {
                    if (e.key === 'ArrowDown') {
                      e.preventDefault()
                      setActionIdx((prev) => (prev + 1) % activeItemActions.length)
                      return
                    }
                    if (e.key === 'ArrowUp') {
                      e.preventDefault()
                      setActionIdx(
                        (prev) => (prev - 1 + activeItemActions.length) % activeItemActions.length,
                      )
                      return
                    }
                    if (e.key === 'Enter') {
                      e.preventDefault()
                      const chosen = activeItemActions[actionIdx]
                      if (chosen) runAction(chosen)
                      return
                    }
                    if (e.key === 'Escape') {
                      e.preventDefault()
                      setActionPanelOpen(false)
                      return
                    }
                  }

                  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k' && activeItemActions.length > 1) {
                    e.preventDefault()
                    e.stopPropagation()
                    setActionPanelOpen((prev) => !prev)
                    return
                  }

                  if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && onAskAi && draft.trim()) {
                    e.preventDefault()
                    commitAskAi()
                    return
                  }

                  if (completion && completion.suggestions.length > 0) {
                    if (e.key === 'ArrowDown') {
                      e.preventDefault()
                      setCompletionIdx((prev) => (prev + 1) % completion.suggestions.length)
                      return
                    }
                    if (e.key === 'ArrowUp') {
                      e.preventDefault()
                      setCompletionIdx(
                        (prev) => (prev - 1 + completion.suggestions.length) % completion.suggestions.length,
                      )
                      return
                    }
                    if (e.key === 'Enter' || e.key === 'Tab') {
                      e.preventDefault()
                      const picked = completion.suggestions[completionIdx] ?? completion.suggestions[0]
                      if (picked) applyCompletion(picked)
                      return
                    }
                    if (e.key === 'Escape') {
                      e.preventDefault()
                      e.stopPropagation()
                      setCompletionDismissed(true)
                      return
                    }
                  }

                  if (e.key === 'Tab' && !activeFrame && scopes && scopes.length > 0 && draft.trim()) {
                    const matched = matchScopeAlias(draft, scopes)
                    if (matched) {
                      e.preventDefault()
                      setDraft('')
                      setState({ ...state, scope: matched.key, text: '' })
                      return
                    }
                  }

                  if (e.altKey && showResultTabs && (e.key === 'ArrowRight' || e.key === 'ArrowLeft')) {
                    e.preventDefault()
                    const curIdx = resolvedResultTabs.findIndex((t) => t.key === activeTabDef?.key)
                    const step = e.key === 'ArrowLeft' ? -1 : 1
                    const nextTab =
                      resolvedResultTabs[
                        (curIdx + step + resolvedResultTabs.length) % resolvedResultTabs.length
                      ]
                    if (nextTab) setResultTab(nextTab.key)
                    return
                  }

                  if (
                    e.key === 'ArrowRight' &&
                    activeItem?.children &&
                    activeItem.children.length > 0 &&
                    inputRef.current &&
                    inputRef.current.selectionStart === draft.length &&
                    inputRef.current.selectionEnd === draft.length
                  ) {
                    e.preventDefault()
                    pushSubView(activeItem)
                    return
                  }

                  if (
                    e.key === 'Backspace' &&
                    inputRef.current &&
                    inputRef.current.selectionStart === 0 &&
                    inputRef.current.selectionEnd === 0
                  ) {
                    if (state.tokens.length > 0) {
                      e.preventDefault()
                      setState({ ...state, tokens: state.tokens.slice(0, -1) })
                      return
                    }
                    if (!activeFrame && state.scope !== defaultScope) {
                      e.preventDefault()
                      setState({ ...state, scope: defaultScope })
                      return
                    }
                    if (activeFrame) {
                      e.preventDefault()
                      popSubView()
                      return
                    }
                  }

                  if (e.key === 'ArrowDown') {
                    if (flatItems.length > 0) {
                      e.preventDefault()
                      selectIndexImmediate((activeIndex + 1) % flatItems.length, true)
                      return
                    }
                    if (isEmptyNavMode) {
                      e.preventDefault()
                      keyboardNavLockRef.current = true
                      setActiveEmptyIndex((prev) => (prev + 1) % navigableEmptyItems.length)
                      return
                    }
                  }

                  if (e.key === 'ArrowUp') {
                    if (flatItems.length > 0) {
                      e.preventDefault()
                      selectIndexImmediate((activeIndex - 1 + flatItems.length) % flatItems.length, true)
                      return
                    }
                    if (isEmptyNavMode) {
                      e.preventDefault()
                      keyboardNavLockRef.current = true
                      setActiveEmptyIndex(
                        (prev) => (prev - 1 + navigableEmptyItems.length) % navigableEmptyItems.length,
                      )
                      return
                    }
                  }

                  if (e.key === 'Enter') {
                    e.preventDefault()
                    if (e.shiftKey && onHandoff) {
                      commitHandoff()
                      return
                    }
                    if (activeItem && !activeItem.disabled) {
                      commitSelect(activeItem)
                    } else if (activeEmptyEntry) {
                      if (activeEmptyEntry.kind === 'history') {
                        applyHistoryEntry(activeEmptyEntry.entry)
                      } else {
                        handleRecommendationSelect(activeEmptyEntry.item, activeEmptyEntry.section)
                      }
                    } else if (onHandoff && hasActiveSearchQuery({ ...state, text: draft }, defaultScope)) {
                      commitHandoff()
                    }
                  }
                }}
                placeholder={resolvedPlaceholder}
                className="h-8 min-w-0 flex-1 bg-transparent text-[16px] text-ellipsis text-foreground outline-none placeholder:text-muted-foreground md:text-[14.5px]"
              />
            </div>

            <div className="flex shrink-0 items-center gap-1.5">
              {(hasQuery || draft.length > 0) && (
                <button
                  type="button"
                  data-compact-target=""
                  aria-label="清空输入与筛选"
                  onClick={clearAll}
                  className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                >
                  <RiCloseLine className="size-4" aria-hidden="true" />
                </button>
              )}

              {!activeFrame && scopes && scopes.length > 1 && (
                <Popover.Root open={scopeOpen} onOpenChange={setScopeOpen}>
                  <Popover.Trigger asChild>
                    <button
                      type="button"
                      data-compact-target=""
                      data-slot="spotlight-scope-dropdown"
                      aria-label={`搜索范围：${activeScopeObj?.label ?? state.scope}`}
                      className={joinClass(
                        'inline-flex h-7 cursor-pointer items-center gap-1 rounded-lg border px-2 text-xs font-medium transition-colors',
                        state.scope !== defaultScope
                          ? 'border-brand-accent/40 bg-brand-accent-bg text-brand-accent-text'
                          : 'border-border-control bg-input-surface text-foreground hover:bg-accent',
                      )}
                    >
                      <RiApps2Line className="size-3.5 shrink-0" aria-hidden="true" />
                      <span className="max-w-[76px] truncate">{activeScopeObj?.label ?? state.scope}</span>
                      <RiArrowDownSLine
                        className={joinClass(
                          'size-3.5 shrink-0 transition-transform duration-150 motion-reduce:transition-none',
                          scopeOpen && 'rotate-180',
                        )}
                        aria-hidden="true"
                      />
                    </button>
                  </Popover.Trigger>
                  <Popover.Portal>
                    <Popover.Content
                      {...NON_INPUT_POPOVER_FOCUS_PROPS}
                      align="end"
                      sideOffset={6}
                      className="console-popover-surface z-[60] min-w-[152px] origin-[var(--radix-popover-content-transform-origin)] rounded-[var(--r-popover,10px)] border border-border bg-popover p-1 text-popover-foreground shadow-lg outline-none"
                    >
                      <div
                        ref={scopeListRef}
                        role="listbox"
                        aria-label="选择搜索域"
                        onKeyDown={onScopeKeyDown}
                        className="max-h-60 overflow-y-auto overscroll-contain"
                      >
                        {scopes.map((sc) => {
                          const selected = sc.key === state.scope
                          return (
                            <button
                              key={sc.key}
                              type="button"
                              role="option"
                              aria-selected={selected}
                              onClick={() => {
                                setState({ ...state, scope: sc.key })
                                setScopeOpen(false)
                                inputRef.current?.focus()
                              }}
                              className={joinClass(
                                'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[max(4px,calc(var(--r-popover,10px)-4px))] px-2 py-1.5 text-left text-xs transition-colors',
                                selected
                                  ? 'bg-accent font-medium text-accent-foreground'
                                  : 'text-foreground hover:bg-accent/70',
                              )}
                            >
                              <span>{sc.label}</span>
                              {selected && (
                                <RiCheckLine className="size-3.5 text-brand-accent" aria-hidden="true" />
                              )}
                            </button>
                          )
                        })}
                      </div>
                    </Popover.Content>
                  </Popover.Portal>
                </Popover.Root>
              )}

              <Dialog.Close asChild>
                <button
                  type="button"
                  data-slot="spotlight-close-btn"
                  aria-label={isMobile ? undefined : '关闭搜索'}
                  className={joinClass(
                    'touch-target-44 inline-flex h-8 shrink-0 cursor-pointer items-center justify-center rounded-lg px-1.5 text-[13.5px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground md:size-7 md:px-0',
                    closeOnOutsideClick && 'md:hidden',
                  )}
                >
                  <span className="md:hidden">取消</span>
                  <RiCloseLine className="hidden size-4 md:block" aria-hidden="true" />
                </button>
              </Dialog.Close>
            </div>

            {/* Live Qualifier Autocomplete Dropdown */}
            {showAutocomplete && completion && (
              <div
                data-slot="spotlight-qualifier-autocomplete"
                className="console-popover-surface absolute top-full left-4 z-30 mt-1 w-64 rounded-[var(--r-popover,10px)] border border-border bg-popover p-1 text-popover-foreground shadow-xl"
              >
                <div className="px-2 py-1 text-[10.5px] font-medium text-muted-foreground">
                  {completion.suggestions[0]?.label}
                </div>
                <div
                  id={acListId}
                  role="listbox"
                  aria-label="筛选条件建议"
                  className="max-h-60 overflow-y-auto overscroll-contain"
                >
                  {completion.suggestions.map((sug, idx) => (
                    <button
                      key={sug.id}
                      id={`${acListId}-opt-${sug.id}`}
                      type="button"
                      role="option"
                      aria-selected={idx === completionIdx}
                      onMouseDown={(e) => {
                        e.preventDefault()
                        applyCompletion(sug)
                      }}
                      onPointerEnter={(e) => {
                        if (e.pointerType !== 'mouse') return
                        if (!keyboardNavLockRef.current) setCompletionIdx(idx)
                      }}
                      className={joinClass(
                        'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[max(4px,calc(var(--r-popover,10px)-4px))] px-2 py-1.5 text-left text-xs transition-colors',
                        idx === completionIdx ? 'bg-accent font-medium text-accent-foreground' : 'text-foreground',
                      )}
                    >
                      <span>{sug.displayValue}</span>
                      <span className="font-mono text-[10.5px] text-muted-foreground">{sug.insertText}</span>
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>

          {/* Unified Filter Strip (Quick Badges + unmatched custom tokens; single source of truth, zero input duplication) */}
          {showFilterStrip && (
            <div className="shrink-0 border-b border-border/70 bg-muted/20 px-3.5 py-2 md:px-4">
              <div
                ref={badgesFadeRef}
                data-slot="spotlight-quick-badges"
                className={joinClass(
                  '-my-1 flex items-center gap-1.5 overflow-x-auto overscroll-x-contain py-1',
                  HIDDEN_SCROLLBAR,
                )}
              >
                {quickBadges?.map((badge) => {
                  const active = isBadgeActive(badge)
                  const badgeIcon = renderBadgeIcon?.(badge)
                  return (
                    <button
                      key={badge.id}
                      type="button"
                      data-compact-target=""
                      aria-pressed={active}
                      data-slot="spotlight-quick-badge"
                      data-active={active ? 'true' : 'false'}
                      onClick={() => handleBadgeToggle(badge)}
                      className={joinClass(
                        'inline-flex h-6.5 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-[color,background-color,border-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring enabled:active:scale-[var(--dl-press-scale,0.97)] motion-reduce:active:scale-100',
                        active
                          ? 'border-brand-accent/45 bg-brand-accent-bg pr-2 text-brand-accent-text'
                          : 'border-border bg-card text-muted-foreground hover:border-border-control hover:bg-accent/70 hover:text-foreground',
                      )}
                    >
                      {badgeIcon ? (
                        <span className="shrink-0" aria-hidden="true">
                          {badgeIcon}
                        </span>
                      ) : active ? (
                        <span aria-hidden="true" className="size-1.5 rounded-full bg-brand-accent" />
                      ) : null}
                      <span>{badge.label}</span>
                      {active && (
                        <RiCloseLine className="size-3 shrink-0" aria-hidden="true" />
                      )}
                    </button>
                  )
                })}

                {quickBadges &&
                  quickBadges.length > 0 &&
                  (unmatchedTokens.length > 0 || showUnmatchedScopeChip) && (
                    <span aria-hidden="true" className="mx-0.5 h-3.5 w-px shrink-0 bg-border" />
                  )}

                {showUnmatchedScopeChip && (
                  <span
                    data-slot="spotlight-scope-chip"
                    className="larry-chip-in inline-flex h-6.5 shrink-0 items-center gap-1 rounded-full border border-brand-accent/45 bg-brand-accent-bg pr-1 pl-2.5 text-[11.5px] font-medium whitespace-nowrap text-brand-accent-text"
                  >
                    <span>{activeScopeObj?.label ?? state.scope}</span>
                    <button
                      type="button"
                      data-compact-target=""
                      aria-label={`退出搜索域 ${activeScopeObj?.label ?? state.scope}`}
                      onClick={() => {
                        setState({ ...state, scope: defaultScope })
                        inputRef.current?.focus()
                      }}
                      className="inline-flex size-5 cursor-pointer items-center justify-center rounded-full hover:bg-brand-accent/15"
                    >
                      <RiCloseLine className="size-3" aria-hidden="true" />
                    </button>
                  </span>
                )}

                {unmatchedTokens.map((tok) => (
                  <span
                    key={`${tok.key}:${tok.value}`}
                    data-slot="spotlight-token-chip"
                    className="larry-chip-in inline-flex h-6.5 shrink-0 items-center gap-1 rounded-full border border-brand-accent/40 bg-brand-accent-bg/85 pr-1 pl-2.5 text-[11.5px] whitespace-nowrap text-brand-accent-text"
                  >
                    <span className="text-muted-foreground">{tok.label}</span>
                    <span className="font-medium">{tok.displayValue ?? tok.value}</span>
                    <button
                      type="button"
                      data-compact-target=""
                      aria-label={`移除筛选 ${tok.label}:${tok.displayValue ?? tok.value}`}
                      onClick={() => removeToken(tok)}
                      className="inline-flex size-5 cursor-pointer items-center justify-center rounded-full hover:bg-brand-accent/15"
                    >
                      <RiCloseLine className="size-3" aria-hidden="true" />
                    </button>
                  </span>
                ))}
              </div>
            </div>
          )}

          {/* Result Category Tabs (e.g. model vendor / modality / mail folders) with pure GPU scaleX sliding underline, roving ArrowLeft/Right & horizontal ScrollFade */}
          {showResultTabs && (
            <div className="shrink-0 border-b border-border/75 bg-popover px-3.5 md:px-4">
              <div
                ref={tabsFadeRef}
                role="tablist"
                aria-label="结果分类"
                data-slot="spotlight-result-tabs"
                onKeyDown={onTabsKeyDown}
                className={joinClass(
                  'relative flex items-center gap-1 overflow-x-auto overscroll-x-contain',
                  HIDDEN_SCROLLBAR,
                )}
              >
                {tabIndicator && (
                  <span
                    aria-hidden="true"
                    data-slot="spotlight-tab-indicator"
                    className="pointer-events-none absolute bottom-0 left-0 h-[2px] w-px origin-left rounded-full bg-brand-accent transition-transform duration-200 ease-[var(--ease-spring-soft)] motion-reduce:transition-none"
                    style={{
                      transform: `translate3d(${tabIndicator.left}px, 0, 0) scaleX(${tabIndicator.width})`,
                    }}
                  />
                )}
                {resolvedResultTabs.map((tab) => {
                  const selected = tab.key === activeTabDef?.key
                  const count = resultTabCounts[tab.key] ?? 0
                  return (
                    <button
                      key={tab.key}
                      ref={(el) => {
                        tabButtonRefs.current[tab.key] = el
                      }}
                      type="button"
                      role="tab"
                      tabIndex={selected ? 0 : -1}
                      aria-selected={selected}
                      aria-controls={groups.length > 0 ? resultsListId : undefined}
                      data-slot="spotlight-result-tab"
                      data-tab-key={tab.key}
                      data-active={selected ? 'true' : 'false'}
                      onClick={() => {
                        setResultTab(tab.key)
                        inputRef.current?.focus({ preventScroll: true })
                      }}
                      className={joinClass(
                        'relative inline-flex h-9 shrink-0 cursor-pointer items-center gap-1.5 px-2.5 text-xs whitespace-nowrap transition-colors outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring',
                        selected
                          ? 'font-medium text-foreground'
                          : 'text-muted-foreground hover:text-foreground',
                      )}
                    >
                      {tab.icon && (
                        <span className="inline-flex size-3.5 shrink-0 items-center justify-center" aria-hidden="true">
                          {tab.icon}
                        </span>
                      )}
                      <span>{tab.label}</span>
                      <span
                        className={joinClass(
                          'inline-flex h-4 min-w-4 items-center justify-center rounded-full px-1 font-mono text-[10px] leading-none tabular-nums transition-colors duration-150',
                          selected
                            ? 'bg-brand-accent-bg text-brand-accent-text'
                            : 'bg-muted text-muted-foreground',
                        )}
                      >
                        {count}
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>
          )}

          {/* Screen-reader live region */}
          <div className="sr-only" aria-live="polite" role="status">
            {isLoading
              ? '正在搜索…'
              : activeFrame
                ? `${activeFrame.title}，共 ${totalCount} 条子项`
                : hasQuery || showResultTabs
                  ? `${activeTabDef ? `${activeTabDef.label}，` : ''}共 ${totalCount} 条结果`
                  : ''}
          </div>

          {/* Main Content: ScrollFade Body + Optional 58% Quick Look Split Preview */}
          <div
            className="relative flex min-h-0 flex-1 overflow-hidden"
            onPointerMove={(e) => {
              if (e.pointerType !== 'mouse') return
              unlockPointerOnRealMove(e.clientX, e.clientY)
            }}
          >
            <div
              ref={listFadeRef}
              id={listId}
              data-refreshing={isLoading && flatItems.length > 0 ? 'true' : undefined}
              className={joinClass(
                'larry-refreshable scrollbar-slim min-h-0 flex-1 overflow-y-auto overscroll-contain p-2.5',
                showSplitPane && 'lg:w-[42%] lg:flex-none',
              )}
            >
              {!activeFrame && !hasQuery && !showInitialSkeleton && hasHistoryEntries && (
                hasRecommendations ? (
                  <div
                    data-slot="spotlight-history-compact"
                    className="mb-2.5 flex items-center gap-2 border-b border-border/60 px-2 pb-2.5"
                  >
                    <span className="inline-flex shrink-0 items-center gap-1 text-[11px] font-medium text-muted-foreground">
                      <RiHistoryLine className="size-3" aria-hidden="true" />
                      <span>常用</span>
                    </span>
                    <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
                      {[...favorites, ...recent].slice(0, 5).map((entry) => (
                        <div
                          key={entry.id}
                          data-slot="spotlight-history-row"
                          data-favorite={entry.favorite ? 'true' : 'false'}
                          data-used-count={entry.usedCount}
                          className={joinClass(
                            'group inline-flex h-6 max-w-[200px] items-center gap-1 rounded-full pr-1 pl-2 text-[11.5px] transition-colors',
                            entry.favorite
                              ? 'bg-brand-accent-bg/80 font-medium text-brand-accent-text hover:bg-brand-accent-bg'
                              : 'bg-secondary/75 text-foreground hover:bg-accent',
                          )}
                        >
                          <button
                            type="button"
                            data-compact-target=""
                            onClick={() => applyHistoryEntry(entry)}
                            className="inline-flex min-w-0 cursor-pointer items-center gap-1 truncate outline-none"
                          >
                            {entry.favorite && (
                              <RiStarFill className="size-2.5 shrink-0 text-brand-accent" aria-hidden="true" />
                            )}
                            <span className="truncate">{entry.label}</span>
                            {!entry.favorite && entry.usedCount >= 3 && (
                              <span className="shrink-0 font-mono text-[9.5px] tabular-nums text-muted-foreground">
                                ×{entry.usedCount}
                              </span>
                            )}
                          </button>
                          <button
                            type="button"
                            data-compact-target=""
                            aria-label={`删除历史 ${entry.label}`}
                            onClick={() => {
                              historyStore.remove(entry.id)
                              setHistoryTick((t) => t + 1)
                            }}
                            className="inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded-full text-muted-foreground hover:bg-card hover:text-foreground"
                          >
                            <RiCloseLine className="size-2.5" aria-hidden="true" />
                          </button>
                        </div>
                      ))}
                    </div>
                    {recent.length > 0 && (
                      <button
                        type="button"
                        data-compact-target=""
                        onClick={() => {
                          historyStore.clearRecent()
                          setHistoryTick((t) => t + 1)
                        }}
                        className="shrink-0 cursor-pointer rounded px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-accent hover:text-destructive"
                      >
                        清空最近
                      </button>
                    )}
                  </div>
                ) : (
                  <div
                    className={joinClass(
                      'space-y-3',
                      groups.length > 0 && 'mb-3 border-b border-border/65 pb-3',
                    )}
                  >
                    {favorites.length > 0 && (
                      <section data-slot="spotlight-favorites">
                        <div className="flex items-center justify-between px-2 pb-1.5">
                          <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
                            <RiStarFill className="size-3 text-brand-accent" aria-hidden="true" />
                            <span>置顶收藏</span>
                            <span className="font-mono text-[10px] tabular-nums text-muted-foreground">
                              {favorites.length}
                            </span>
                          </span>
                        </div>
                        <div
                          className={joinClass(
                            'grid gap-1.5 px-1',
                            favorites.length >= 2 ? 'grid-cols-1 sm:grid-cols-2' : 'grid-cols-1',
                          )}
                        >
                          {favorites.map((entry) =>
                            renderFavoriteCard(entry, isEmptyNavMode ? runningEmptyIdx++ : -1),
                          )}
                        </div>
                      </section>
                    )}

                    {recent.length > 0 && (
                      <section data-slot="spotlight-recent">
                        <div className="flex items-center justify-between px-2 pb-1">
                          <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
                            <RiHistoryLine className="size-3" aria-hidden="true" />
                            <span>历史搜索</span>
                            <span className="text-[10.5px] font-normal text-muted-foreground">· 按热度与时间</span>
                          </span>
                          <button
                            type="button"
                            data-compact-target=""
                            onClick={() => {
                              historyStore.clearRecent()
                              setHistoryTick((t) => t + 1)
                            }}
                            className="cursor-pointer rounded px-1.5 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-accent hover:text-destructive"
                          >
                            清空
                          </button>
                        </div>
                        <div className="space-y-0.5">
                          {recent.map((entry) =>
                            renderWeightedRecentRow(entry, isEmptyNavMode ? runningEmptyIdx++ : -1),
                          )}
                        </div>
                      </section>
                    )}
                  </div>
                )
              )}

              {/* Search Recommendations / Leaderboards / Custom Discovery Sections */}
              {hasRecommendations && recommendations && (
                <div
                  data-slot="spotlight-recommendations"
                  className={joinClass(
                    'space-y-3',
                    groups.length > 0 && 'mb-3 border-b border-border/65 pb-3',
                  )}
                >
                  {recommendations
                    .filter((sec) => sec.items.length > 0)
                    .map((section) => {
                      const secLayout = section.layout ?? 'list'
                      return (
                        <section
                          key={section.id}
                          data-slot="spotlight-recommendation-section"
                          data-layout={secLayout}
                          data-ranked={section.ranked ? 'true' : 'false'}
                        >
                          <div className="flex items-center justify-between gap-2 px-2 pb-1.5">
                            <div className="flex min-w-0 items-center gap-1.5">
                              {section.icon && (
                                <span className="inline-flex size-3.5 shrink-0 items-center justify-center text-muted-foreground" aria-hidden="true">
                                  {section.icon}
                                </span>
                              )}
                              <span className="truncate text-[11.5px] font-medium text-muted-foreground">
                                {section.title}
                              </span>
                              {section.subtitle && (
                                <span className="truncate text-[10.5px] text-muted-foreground">
                                  · {section.subtitle}
                                </span>
                              )}
                            </div>
                            {section.action && <div className="shrink-0">{section.action}</div>}
                          </div>

                          {secLayout === 'chips' ? (
                            <div className="flex flex-wrap items-center gap-1.5 px-2">
                              {section.items.map((item, idx) => {
                                const tone = item.tone ?? 'default'
                                const motionCls = REC_MOTION_CLASS[item.trailingMotion ?? 'none']
                                const rank = item.rank ?? (section.ranked ? idx + 1 : undefined)
                                const select = () => handleRecommendationSelect(item, section)
                                if (section.renderItem) {
                                  return (
                                    <div key={item.id}>
                                      {section.renderItem(item, { index: idx, rank, select })}
                                    </div>
                                  )
                                }
                                if (renderRecommendationItem) {
                                  return (
                                    <div key={item.id}>
                                      {renderRecommendationItem(item, { section, index: idx, rank, select })}
                                    </div>
                                  )
                                }
                                return (
                                  <button
                                    key={item.id}
                                    type="button"
                                    disabled={item.disabled}
                                    data-slot="spotlight-recommendation-item"
                                    data-tone={tone}
                                    onClick={select}
                                    className={joinClass(
                                      'inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-full bg-secondary/75 px-2.5 text-xs font-medium text-foreground transition-[color,background-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] hover:bg-accent enabled:active:scale-[var(--dl-press-scale,0.97)] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-45',
                                      item.rowClassName,
                                    )}
                                  >
                                    {item.icon && (
                                      <span
                                        className={joinClass(
                                          'inline-flex size-3.5 shrink-0 items-center justify-center',
                                          REC_TONE_TRAILING[tone],
                                        )}
                                        aria-hidden="true"
                                      >
                                        {item.icon}
                                      </span>
                                    )}
                                    <span className={item.titleClassName}>{item.title}</span>
                                    {item.badge && (
                                      <span
                                        className={joinClass(
                                          'rounded px-1 py-0.5 text-[9.5px] leading-none font-semibold',
                                          REC_TONE_BADGE[item.badgeTone ?? tone],
                                        )}
                                      >
                                        {item.badge}
                                      </span>
                                    )}
                                    {item.trailingIcon && (
                                      <span
                                        data-slot="spotlight-rec-trailing-icon"
                                        data-motion={item.trailingMotion ?? 'none'}
                                        className={joinClass(
                                          'inline-flex size-3.5 shrink-0 items-center justify-center',
                                          REC_TONE_TRAILING[tone],
                                          motionCls,
                                        )}
                                        aria-hidden="true"
                                      >
                                        {item.trailingIcon}
                                      </span>
                                    )}
                                  </button>
                                )
                              })}
                            </div>
                          ) : secLayout === 'grid' ? (
                            <div className="grid grid-cols-1 gap-2 px-1 sm:grid-cols-2">
                              {section.items.map((item, idx) => {
                                const tone = item.tone ?? 'default'
                                const rank = item.rank ?? (section.ranked ? idx + 1 : undefined)
                                const motionCls = REC_MOTION_CLASS[item.trailingMotion ?? 'none']
                                const select = () => handleRecommendationSelect(item, section)
                                const myRecIdx = !item.disabled ? runningEmptyIdx++ : -1
                                const isRecActive =
                                  showKeyboardHighlight && isEmptyNavMode && myRecIdx >= 0 && myRecIdx === activeEmptyIndex

                                if (section.renderItem) {
                                  return (
                                    <div key={item.id}>
                                      {section.renderItem(item, { index: idx, rank, select })}
                                    </div>
                                  )
                                }
                                if (renderRecommendationItem) {
                                  return (
                                    <div key={item.id}>
                                      {renderRecommendationItem(item, { section, index: idx, rank, select })}
                                    </div>
                                  )
                                }

                                const customTags = section.renderTags
                                  ? section.renderTags(item)
                                  : renderRecommendationTags
                                    ? renderRecommendationTags(item, section)
                                    : renderDefaultRecTags(item.tags)

                                const mediaPos = item.mediaPosition ?? section.mediaPosition ?? 'start'
                                const coverShape = item.coverShape ?? 'square'
                                const shapeCls = coverShape === 'circle' ? 'rounded-full' : 'rounded-md'
                                const isCoverFramed = item.coverFramed ?? Boolean(item.coverUrl)
                                const hasMedia = Boolean(item.coverUrl || item.cover || item.icon)

                                return (
                                  <button
                                    key={item.id}
                                    id={`${listId}-empty-rec-${item.id}`}
                                    ref={(el) => {
                                      if (myRecIdx >= 0) emptyRowRefs.current[myRecIdx] = el
                                    }}
                                    type="button"
                                    disabled={item.disabled}
                                    data-slot="spotlight-recommendation-item"
                                    data-card-layout="grid"
                                    data-media-pos={mediaPos}
                                    data-tone={tone}
                                    data-active={isRecActive ? 'true' : 'false'}
                                    data-rank={rank !== undefined ? String(rank) : undefined}
                                    onPointerEnter={(e) => {
                                      if (e.pointerType !== 'mouse') return
                                      if (isEmptyNavMode && myRecIdx >= 0 && !keyboardNavLockRef.current) {
                                        setActiveEmptyIndex(myRecIdx)
                                      }
                                    }}
                                    onClick={select}
                                    className={joinClass(
                                      'group relative flex w-full cursor-pointer items-center gap-3 rounded-lg border p-2.5 text-left transition-[background-color,border-color,box-shadow] outline-none active:bg-accent/80 disabled:cursor-not-allowed disabled:opacity-45',
                                      mediaPos === 'end' && 'flex-row-reverse',
                                      isRecActive
                                        ? 'border-brand-accent/45 bg-accent/90 shadow-xs'
                                        : item.highlight
                                          ? joinClass('border-border/80', REC_TONE_ROW[tone])
                                          : 'border-border/75 bg-card',
                                      item.rowClassName,
                                    )}
                                  >
                                    {hasMedia && (
                                      <span
                                        data-slot="spotlight-card-media"
                                        data-cover-shape={coverShape}
                                        className={joinClass(
                                          'relative flex shrink-0 items-center justify-center overflow-hidden',
                                          item.coverUrl || item.cover
                                            ? joinClass(
                                                'size-14',
                                                shapeCls,
                                                isCoverFramed && 'larry-media-frame bg-secondary/60',
                                              )
                                            : joinClass('size-12 [&>svg]:size-5', shapeCls, REC_TONE_ICON[tone]),
                                        )}
                                        aria-hidden={item.coverUrl ? undefined : true}
                                      >
                                        {item.coverUrl ? (
                                          <img
                                            src={item.coverUrl}
                                            alt={item.coverAlt ?? ''}
                                            decoding="async"
                                            loading="lazy"
                                            className="size-full object-cover"
                                          />
                                        ) : item.cover ? (
                                          item.cover
                                        ) : (
                                          item.icon
                                        )}
                                      </span>
                                    )}

                                    <div className="flex min-w-0 flex-1 flex-col justify-between self-stretch py-0.5">
                                      <div>
                                        {item.eyebrow && (
                                          <div className="mb-0.5 flex items-center justify-between gap-1.5">
                                            <span className="truncate text-[10.5px] font-medium text-muted-foreground">
                                              {item.eyebrow}
                                            </span>
                                            {item.badge && (
                                              <span
                                                className={joinClass(
                                                  'inline-flex h-4 shrink-0 items-center rounded px-1 text-[9.5px] leading-none font-semibold',
                                                  REC_TONE_BADGE[item.badgeTone ?? tone],
                                                )}
                                              >
                                                {item.badge}
                                              </span>
                                            )}
                                          </div>
                                        )}
                                        <div className="flex items-center gap-1.5">
                                          <span
                                            className={joinClass(
                                              'truncate text-[13px] leading-snug font-semibold text-foreground',
                                              item.titleClassName,
                                            )}
                                          >
                                            {item.title}
                                          </span>
                                          {!item.eyebrow && item.badge && (
                                            <span
                                              className={joinClass(
                                                'inline-flex h-4 shrink-0 items-center rounded px-1 text-[9.5px] leading-none font-semibold',
                                                REC_TONE_BADGE[item.badgeTone ?? tone],
                                              )}
                                            >
                                              {item.badge}
                                            </span>
                                          )}
                                        </div>
                                        {item.subtitle && (
                                          <div className="mt-0.5 truncate text-[11.5px] text-muted-foreground">
                                            {item.subtitle}
                                          </div>
                                        )}
                                      </div>

                                      {(customTags || item.trailingText || item.trailingIcon) && (
                                        <div className="mt-1.5 flex items-center justify-between gap-2">
                                          <div className="min-w-0 flex-1">{customTags}</div>
                                          {(item.trailingText || item.trailingIcon) && (
                                            <span className="inline-flex shrink-0 items-center gap-1 font-mono text-[11px] font-medium tabular-nums text-muted-foreground">
                                              {item.trailingText && <span>{item.trailingText}</span>}
                                              {item.trailingIcon && (
                                                <span
                                                  data-slot="spotlight-rec-trailing-icon"
                                                  data-motion={item.trailingMotion ?? 'none'}
                                                  className={joinClass(
                                                    'inline-flex size-3.5 shrink-0 items-center justify-center',
                                                    REC_TONE_TRAILING[tone],
                                                    motionCls,
                                                  )}
                                                  aria-hidden="true"
                                                >
                                                  {item.trailingIcon}
                                                </span>
                                              )}
                                            </span>
                                          )}
                                        </div>
                                      )}
                                    </div>
                                  </button>
                                )
                              })}
                            </div>
                          ) : (
                            <div className="space-y-0.5">
                              {section.items.map((item, idx) => {
                                const tone = item.tone ?? 'default'
                                const rank = item.rank ?? (section.ranked ? idx + 1 : undefined)
                                const motionCls = REC_MOTION_CLASS[item.trailingMotion ?? 'none']
                                const select = () => handleRecommendationSelect(item, section)
                                const myRecIdx = !item.disabled ? runningEmptyIdx++ : -1
                                const isRecActive =
                                  showKeyboardHighlight && isEmptyNavMode && myRecIdx >= 0 && myRecIdx === activeEmptyIndex

                                if (section.renderItem) {
                                  return (
                                    <div key={item.id}>
                                      {section.renderItem(item, { index: idx, rank, select })}
                                    </div>
                                  )
                                }
                                if (renderRecommendationItem) {
                                  return (
                                    <div key={item.id}>
                                      {renderRecommendationItem(item, { section, index: idx, rank, select })}
                                    </div>
                                  )
                                }

                                const customTags = section.renderTags
                                  ? section.renderTags(item)
                                  : renderRecommendationTags
                                    ? renderRecommendationTags(item, section)
                                    : renderDefaultRecTags(item.tags)

                                const isListCoverFramed = item.coverFramed ?? Boolean(item.coverUrl)

                                return (
                                  <button
                                    key={item.id}
                                    id={`${listId}-empty-rec-${item.id}`}
                                    ref={(el) => {
                                      if (myRecIdx >= 0) emptyRowRefs.current[myRecIdx] = el
                                    }}
                                    type="button"
                                    disabled={item.disabled}
                                    data-slot="spotlight-recommendation-item"
                                    data-card-layout="list"
                                    data-tone={tone}
                                    data-active={isRecActive ? 'true' : 'false'}
                                    data-rank={rank !== undefined ? String(rank) : undefined}
                                    onPointerEnter={(e) => {
                                      if (e.pointerType !== 'mouse') return
                                      if (isEmptyNavMode && myRecIdx >= 0 && !keyboardNavLockRef.current) {
                                        setActiveEmptyIndex(myRecIdx)
                                      }
                                    }}
                                    onClick={select}
                                    className={joinClass(
                                      'relative flex w-full cursor-pointer items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left outline-none active:bg-accent/80 disabled:cursor-not-allowed disabled:opacity-45',
                                      isRecActive
                                        ? 'bg-accent/90 text-accent-foreground'
                                        : item.highlight
                                          ? REC_TONE_ROW[tone]
                                          : '',
                                      item.rowClassName,
                                    )}
                                  >
                                    {isRecActive && (
                                      <span
                                        aria-hidden="true"
                                        className="absolute top-2 bottom-2 left-0.5 w-[2.5px] rounded-full bg-brand-accent"
                                      />
                                    )}

                                    {rank !== undefined && renderRankBadge(rank)}

                                    {item.coverUrl ? (
                                      <span
                                        className={joinClass(
                                          'inline-flex size-8 shrink-0 overflow-hidden',
                                          item.coverShape === 'circle' ? 'rounded-full' : 'rounded-md',
                                          isListCoverFramed && 'larry-media-frame bg-secondary/60',
                                        )}
                                      >
                                        <img
                                          src={item.coverUrl}
                                          alt={item.coverAlt ?? ''}
                                          decoding="async"
                                          loading="lazy"
                                          className="size-full object-cover"
                                        />
                                      </span>
                                    ) : item.cover ? (
                                      <span
                                        className={joinClass(
                                          'inline-flex size-8 shrink-0 items-center justify-center overflow-hidden',
                                          item.coverShape === 'circle' ? 'rounded-full' : 'rounded-md',
                                          isListCoverFramed && 'larry-media-frame bg-secondary/60',
                                        )}
                                        aria-hidden="true"
                                      >
                                        {item.cover}
                                      </span>
                                    ) : item.icon ? (
                                      <span
                                        className={joinClass(
                                          'inline-flex size-7.5 shrink-0 items-center justify-center rounded-md',
                                          REC_TONE_ICON[tone],
                                        )}
                                        aria-hidden="true"
                                      >
                                        {item.icon}
                                      </span>
                                    ) : null}

                                    <div className="min-w-0 flex-1">
                                      <div className="flex items-center gap-1.5">
                                        <span
                                          className={joinClass(
                                            'truncate text-[13px] font-medium text-foreground',
                                            item.titleClassName,
                                          )}
                                        >
                                          {item.title}
                                        </span>
                                        {item.badge && (
                                          <span
                                            className={joinClass(
                                              'inline-flex h-4 shrink-0 items-center rounded px-1 text-[10px] leading-none font-semibold',
                                              REC_TONE_BADGE[item.badgeTone ?? tone],
                                            )}
                                          >
                                            {item.badge}
                                          </span>
                                        )}
                                      </div>
                                      {item.subtitle && (
                                        <div className="mt-0.5 truncate text-[11.5px] text-muted-foreground">
                                          {item.subtitle}
                                        </div>
                                      )}
                                      {customTags}
                                    </div>

                                    {(item.trailingText || item.trailingIcon) && (
                                      <div className="flex shrink-0 items-center gap-1.5">
                                        {item.trailingText && (
                                          <span className="font-mono text-[11.5px] font-medium tabular-nums text-muted-foreground">
                                            {item.trailingText}
                                          </span>
                                        )}
                                        {item.trailingIcon && (
                                          <span
                                            data-slot="spotlight-rec-trailing-icon"
                                            data-motion={item.trailingMotion ?? 'none'}
                                            className={joinClass(
                                              'inline-flex size-4 shrink-0 items-center justify-center',
                                              REC_TONE_TRAILING[tone],
                                              motionCls,
                                            )}
                                            aria-hidden="true"
                                          >
                                            {item.trailingIcon}
                                          </span>
                                        )}
                                      </div>
                                    )}
                                  </button>
                                )
                              })}
                            </div>
                          )}
                        </section>
                      )
                    })}
                </div>
              )}

              {showInitialSkeleton ? (
                <SpotlightListSkeleton />
              ) : groups.length > 0 ? (
                <div className="space-y-3">
                  <div
                    id={resultsListId}
                    data-slot="spotlight-results-listbox"
                    role="listbox"
                    aria-label={title}
                    className="space-y-3"
                  >
                    {groups.map((group) => {
                      const groupHeadingId = `${resultsListId}-grp-${group.key}`
                      return (
                        <div
                          key={group.key}
                          role="group"
                          aria-labelledby={groupHeadingId}
                          data-slot="spotlight-group"
                        >
                          <div className="flex items-center justify-between px-2 pb-1.5">
                            <span
                              id={groupHeadingId}
                              className="text-[11px] font-medium text-muted-foreground"
                            >
                              {group.label}
                            </span>
                            <span className="rounded-full bg-muted px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums text-muted-foreground">
                              {group.items.length}
                            </span>
                          </div>
                          <div className="space-y-1">
                            {group.items.map((item) => {
                              const myIdx = runningIdx++
                              const isActive = showKeyboardHighlight && myIdx === activeIndex
                              const isDrillable = Boolean(item.children && item.children.length > 0)
                              return (
                                <button
                                  key={item.id}
                                  id={`${listId}-opt-${item.id}`}
                                  ref={(el) => {
                                    rowRefs.current[myIdx] = el
                                  }}
                                  type="button"
                                  role="option"
                                  aria-selected={isActive}
                                  disabled={item.disabled}
                                  data-slot="spotlight-result-item"
                                  data-active={isActive ? 'true' : 'false'}
                                  onPointerEnter={(e) => {
                                    if (e.pointerType !== 'mouse') return
                                    selectIndexFromPointer(myIdx)
                                  }}
                                  onClick={() => {
                                    cancelPreviewTimer()
                                    commitSelect(item)
                                  }}
                                  className={joinClass(
                                    'relative flex min-h-12 w-full cursor-pointer items-center gap-3 rounded-lg px-2.5 py-2.5 text-left outline-none active:bg-accent/80 disabled:cursor-not-allowed disabled:opacity-45 md:min-h-11 md:py-2',
                                    isActive ? 'bg-accent/90 text-accent-foreground' : 'text-foreground',
                                  )}
                                >
                                  {isActive && (
                                    <span
                                      aria-hidden="true"
                                      className="absolute top-2.5 bottom-2.5 left-0.5 w-[2.5px] rounded-full bg-brand-accent"
                                    />
                                  )}

                                  <span
                                    aria-hidden="true"
                                    className={joinClass(
                                      'inline-flex size-8 shrink-0 items-center justify-center rounded-md border transition-colors',
                                      isActive
                                        ? 'border-brand-accent/30 bg-brand-accent-bg text-brand-accent'
                                        : 'border-border/70 bg-secondary/65 text-muted-foreground',
                                    )}
                                  >
                                    {renderItemIcon ? (
                                      renderItemIcon(item)
                                    ) : (
                                      <RiFileTextLine className="size-4" aria-hidden="true" />
                                    )}
                                  </span>

                                  <span className="min-w-0 flex-1 space-y-0.5">
                                    {!isSplit && item.breadcrumbs && item.breadcrumbs.length > 0 && (
                                      <span className="block truncate text-[10.5px] text-muted-foreground">
                                        {item.breadcrumbs.join(' / ')}
                                      </span>
                                    )}
                                    <span className="block truncate text-[13px] font-medium text-foreground">
                                      <HighlightText text={item.title} query={state.text} />
                                    </span>
                                    {item.subtitle && (
                                      <span className="block truncate text-[11.5px] text-muted-foreground">
                                        <HighlightText text={item.subtitle} query={state.text} />
                                      </span>
                                    )}
                                  </span>

                                  <span className="flex shrink-0 items-center gap-1.5">
                                    {!isSplit && item.metaText && (
                                      <span className="hidden font-mono text-[11px] tabular-nums text-muted-foreground sm:inline">
                                        {item.metaText}
                                      </span>
                                    )}
                                    {item.badge && (
                                      <span className="rounded-md bg-secondary px-1.5 py-0.5 text-[10.5px] font-medium text-secondary-foreground">
                                        {item.badge}
                                      </span>
                                    )}
                                    {isDrillable ? (
                                      <RiArrowRightSLine
                                        className={joinClass(
                                          'size-4',
                                          isActive ? 'text-brand-accent' : 'text-muted-foreground',
                                        )}
                                        aria-hidden="true"
                                      />
                                    ) : isActive ? (
                                      <RiCornerDownLeftLine
                                        className="size-3.5 text-brand-accent"
                                        aria-hidden="true"
                                      />
                                    ) : null}
                                  </span>
                                </button>
                              )
                            })}
                          </div>
                        </div>
                      )
                    })}
                  </div>

                  {onAskAi && draft.trim().length > 0 && (
                    <div className="border-t border-border/70 pt-2">
                      <button
                        type="button"
                        data-slot="spotlight-ask-ai-row"
                        onClick={commitAskAi}
                        className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-xl border border-brand-accent/25 bg-brand-accent-bg/45 px-3 py-2 text-left text-xs transition-colors hover:bg-brand-accent-bg"
                      >
                        <span className="flex min-w-0 items-center gap-2 font-medium text-brand-accent-text">
                          <RiSparkling2Line className="size-4 shrink-0" aria-hidden="true" />
                          <span className="truncate">
                            {askAiLabel}：「{draft.trim()}」
                          </span>
                        </span>
                        <kbd className="shrink-0 rounded border border-brand-accent/30 bg-card px-1.5 py-0.5 font-mono text-[10px] text-brand-accent-text">
                          ⌘↵
                        </kbd>
                      </button>
                    </div>
                  )}
                </div>
              ) : hasQuery || (activeTabDef && activeTabDef.key !== tabAllKey && baseTotalCount > 0) ? (
                <div
                  data-slot="spotlight-empty"
                  className="flex flex-col items-center justify-center gap-2.5 px-4 py-10 text-center"
                >
                  <div className="inline-flex size-10 items-center justify-center rounded-2xl border border-border/70 bg-muted/60 text-muted-foreground">
                    <RiSearchLine className="size-4.5" aria-hidden="true" />
                  </div>
                  <div className="space-y-0.5">
                    <p className="text-sm font-medium text-foreground">{emptyTitle}</p>
                    <p className="text-xs text-muted-foreground">{emptyDescription}</p>
                  </div>
                  <div className="mt-1 flex flex-wrap items-center justify-center gap-2">
                    {activeTabDef && activeTabDef.key !== tabAllKey && baseTotalCount > 0 && (
                      <button
                        type="button"
                        onClick={() => setResultTab(tabAllKey)}
                        className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-border-control bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-accent"
                      >
                        <span className="tabular-nums">查看全部 ({baseTotalCount})</span>
                      </button>
                    )}
                    {(state.tokens.length > 0 || state.scope !== defaultScope) && (
                      <button
                        type="button"
                        onClick={clearFiltersOnly}
                        className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-border-control bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-accent"
                      >
                        <RiCloseLine className="size-3.5" aria-hidden="true" />
                        <span>清除筛选</span>
                      </button>
                    )}
                    {onAskAi && draft.trim().length > 0 && (
                      <button
                        type="button"
                        data-slot="spotlight-ask-ai-empty"
                        onClick={commitAskAi}
                        className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-primary px-3 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary-hover"
                      >
                        <RiSparkling2Line className="size-3.5" aria-hidden="true" />
                        <span>{askAiLabel}</span>
                      </button>
                    )}
                  </div>
                </div>
              ) : favorites.length === 0 && recent.length === 0 && !hasRecommendations ? (
                <div className="flex flex-col items-center justify-center gap-2.5 px-4 py-10 text-center">
                  <div className="inline-flex size-10 items-center justify-center rounded-2xl border border-border/70 bg-muted/50 text-muted-foreground">
                    <RiSearchLine className="size-4.5" aria-hidden="true" />
                  </div>
                  <p className="text-xs font-medium text-foreground">
                    {showFilterStrip ? '输入关键词或点选上方快捷筛选' : '输入关键词开始搜索'}
                  </p>
                  {qualifiers.length > 0 && (
                    <div className="flex flex-wrap items-center justify-center gap-1.5">
                      {qualifiers.slice(0, 3).map((q) => (
                        <button
                          key={q.key}
                          type="button"
                          onClick={() => {
                            const nextDraft = `${q.key}:`
                            setDraft(nextDraft)
                            setState({ ...state, text: nextDraft })
                            inputRef.current?.focus()
                          }}
                          className="cursor-pointer rounded-md border border-border bg-card px-2 py-0.5 font-mono text-[11px] text-muted-foreground transition-colors hover:border-border-control hover:bg-accent hover:text-foreground"
                        >
                          {q.key}:
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              ) : null}
            </div>

            {/* Right 58% Quick Look Preview Pane with vertical ScrollFade */}
            {showSplitPane && (
              <aside
                ref={previewFadeRef}
                aria-label="实时预览"
                className="scrollbar-slim hidden min-h-0 flex-1 overflow-y-auto overscroll-contain border-l border-border/70 bg-surface-stage/55 lg:block"
              >
                {renderPreview ? (
                  renderPreview(previewItem, state)
                ) : (
                  <SpotlightPreviewPane
                    item={previewItem}
                    query={state.text}
                    icon={previewItem && renderItemIcon ? renderItemIcon(previewItem) : undefined}
                    qualifiers={qualifiers}
                    loading={showInitialSkeleton}
                    onOpenMedia={onOpenPreviewMedia}
                    renderMedia={renderPreviewMedia}
                    renderCodeBlock={renderPreviewCodeBlock}
                    renderMarkdown={renderPreviewMarkdown}
                  />
                )}
              </aside>
            )}

            {/* Raycast Floating Action Panel */}
            {actionPanelOpen && activeItemActions.length > 0 && (
              <div
                ref={actionPanelRef}
                data-slot="spotlight-action-panel"
                role="menu"
                aria-label="当前项可执行动作"
                className="console-popover-surface absolute right-3 bottom-2 z-40 w-64 origin-bottom-right overflow-hidden rounded-[var(--r-popover,10px)] border border-border bg-popover p-1.5 text-popover-foreground shadow-2xl"
              >
                <div className="truncate border-b border-border/70 px-2 pb-1.5 text-[11px] font-medium text-muted-foreground">
                  {activeItem?.title ?? '动作'}
                </div>
                <div className="mt-1 max-h-56 space-y-0.5 overflow-y-auto overscroll-contain">
                  {activeItemActions.map((act, idx) => (
                    <button
                      key={act.id}
                      type="button"
                      role="menuitem"
                      disabled={act.disabled}
                      data-active={idx === actionIdx ? 'true' : 'false'}
                      onPointerEnter={(e) => {
                        if (e.pointerType !== 'mouse') return
                        if (!keyboardNavLockRef.current) setActionIdx(idx)
                      }}
                      onClick={() => {
                        cancelPreviewTimer()
                        runAction(act)
                      }}
                      className={joinClass(
                        'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[max(4px,calc(var(--r-popover,10px)-6px))] px-2 py-1.5 text-left text-xs disabled:cursor-not-allowed disabled:opacity-45',
                        idx === actionIdx
                          ? act.destructive
                            ? 'bg-destructive/12 font-medium text-destructive'
                            : 'bg-accent font-medium text-accent-foreground'
                          : act.destructive
                            ? 'text-destructive'
                            : 'text-foreground',
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-2">
                        {renderActionIcon && (
                          <span className="shrink-0 opacity-75" aria-hidden="true">
                            {renderActionIcon(act)}
                          </span>
                        )}
                        <span className="truncate">{act.label}</span>
                      </span>
                      {act.shortcut && (
                        <kbd className="shrink-0 rounded border border-border bg-card px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                          {act.shortcut}
                        </kbd>
                      )}
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>

          {/* Mobile Top-Drawer Action Strip + Swipe-Up Handle (<768px) vs Desktop Adaptive Footer (>=768px) */}
          {isMobile ? (
            <div
              data-slot="spotlight-mobile-footer"
              className="shrink-0 border-t border-border/70 bg-surface-stage/80"
            >
              {onHandoff && hasQuery && (
                <div className="px-3.5 pt-2.5 pb-0.5">
                  <button
                    type="button"
                    data-slot="spotlight-handoff-btn"
                    onClick={commitHandoff}
                    className="inline-flex h-10 w-full cursor-pointer items-center justify-center gap-1.5 rounded-xl bg-primary px-4 text-sm font-medium text-primary-foreground shadow-xs transition-[background-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] active:scale-[var(--dl-press-scale,0.98)] motion-reduce:active:scale-100"
                  >
                    <span className="tabular-nums">
                      {handoffLabel ?? (totalCount > 0 ? `查看全部 ${totalCount} 条结果` : '前往搜索页')}
                    </span>
                    <RiArrowRightSLine className="size-4" aria-hidden="true" />
                  </button>
                </div>
              )}
              <button
                type="button"
                data-slot="spotlight-mobile-handle"
                aria-label="上滑或点击收起搜索"
                onClick={() => onOpenChange(false)}
                onTouchStart={(e) => {
                  swipeStartYRef.current = e.touches[0]?.clientY ?? null
                }}
                onTouchEnd={(e) => {
                  const startY = swipeStartYRef.current
                  swipeStartYRef.current = null
                  const endY = e.changedTouches[0]?.clientY
                  if (startY !== null && endY !== undefined && startY - endY >= 36) {
                    onOpenChange(false)
                  }
                }}
                className="flex min-h-11 w-full cursor-pointer items-center justify-center touch-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
              >
                <span aria-hidden="true" className="h-1 w-9 rounded-full bg-border-control" />
              </button>
            </div>
          ) : (
          <div
            data-slot="spotlight-footer"
            className="@container flex h-11.5 shrink-0 items-center justify-between gap-3 border-t border-border/80 bg-surface-stage/80 px-3.5 text-[11.5px] text-muted-foreground md:px-4"
          >
            <div className="hidden items-center gap-3 @[480px]:flex">
              <span className="inline-flex items-center gap-1.5">
                <Keycap>
                  <RiArrowUpDownLine className="size-2.5" aria-hidden="true" />
                </Keycap>
                <span>导航</span>
              </span>
              {showResultTabs && (
                <span className="inline-flex items-center gap-1.5">
                  <Keycap>⌥←→</Keycap>
                  <span>分类</span>
                </span>
              )}
              <span className="inline-flex items-center gap-1.5">
                <Keycap>Esc</Keycap>
                <span>{activeFrame ? '返回' : '关闭'}</span>
              </span>
            </div>

            <div className="flex w-full items-center justify-end gap-1.5 @[480px]:ml-auto @[480px]:w-auto @[640px]:gap-2">
              {onHandoff && hasQuery && (
                <button
                  type="button"
                  data-slot="spotlight-handoff-btn"
                  onClick={commitHandoff}
                  className="inline-flex h-8 shrink-0 cursor-pointer items-center justify-center gap-2 rounded-lg border border-border/75 bg-card/85 px-2.5 text-xs font-medium text-foreground/85 shadow-2xs transition-colors hover:border-border-control hover:bg-card hover:text-foreground @[640px]:px-3"
                >
                  <span className="tabular-nums">
                    {handoffLabel ?? (totalCount > 0 ? `全部 ${totalCount}` : '搜索页')}
                  </span>
                  <span className="hidden items-center gap-0.5 @[480px]:inline-flex" aria-hidden="true">
                    <Keycap>⇧</Keycap>
                    <Keycap>
                      <RiCornerDownLeftLine className="size-2.5" />
                    </Keycap>
                  </span>
                </button>
              )}

              {activeItemActions.length > 1 && (
                <button
                  type="button"
                  data-slot="spotlight-actions-trigger"
                  aria-label="更多动作（⌘K）"
                  aria-expanded={actionPanelOpen}
                  aria-haspopup="menu"
                  onClick={() => {
                    setActionPanelOpen((prev) => {
                      const next = !prev
                      if (next) inputRef.current?.focus({ preventScroll: true })
                      return next
                    })
                  }}
                  className={joinClass(
                    'inline-flex h-8 shrink-0 cursor-pointer items-center justify-center gap-2 rounded-lg border px-2.5 text-xs font-medium shadow-2xs transition-colors @[640px]:px-3',
                    actionPanelOpen
                      ? 'border-brand-accent/40 bg-brand-accent-bg text-brand-accent-text'
                      : 'border-border/75 bg-card/85 text-foreground/85 hover:border-border-control hover:bg-card hover:text-foreground',
                  )}
                >
                  <span>动作</span>
                  <span className="hidden items-center gap-0.5 @[480px]:inline-flex" aria-hidden="true">
                    <Keycap>
                      <RiCommandLine className="size-2.5" />
                    </Keycap>
                    <Keycap>K</Keycap>
                  </span>
                </button>
              )}

              {activeItem ? (
                <button
                  type="button"
                  data-slot="spotlight-primary-action"
                  onClick={() => commitSelect(activeItem)}
                  className="inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-2.5 rounded-lg bg-primary px-3.5 text-xs font-medium text-primary-foreground shadow-xs transition-[background-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] hover:bg-primary-hover enabled:active:scale-[var(--dl-press-scale,0.97)] motion-reduce:active:scale-100 @[480px]:flex-none @[480px]:min-w-[96px] @[640px]:min-w-[112px] @[640px]:px-4"
                >
                  <span>
                    {activeItem.children && activeItem.children.length > 0
                      ? '进入'
                      : (activeItem.primaryActionLabel ?? '打开')}
                  </span>
                  <Keycap variant="primary">
                    <RiCornerDownLeftLine className="size-2.5" aria-hidden="true" />
                  </Keycap>
                </button>
              ) : activeEmptyEntry ? (
                <button
                  type="button"
                  data-slot="spotlight-primary-action"
                  onClick={() => {
                    if (activeEmptyEntry.kind === 'history') {
                      applyHistoryEntry(activeEmptyEntry.entry)
                    } else {
                      handleRecommendationSelect(activeEmptyEntry.item, activeEmptyEntry.section)
                    }
                  }}
                  className="inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-2.5 rounded-lg bg-primary px-3.5 text-xs font-medium text-primary-foreground shadow-xs transition-[background-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] hover:bg-primary-hover enabled:active:scale-[var(--dl-press-scale,0.97)] motion-reduce:active:scale-100 @[480px]:flex-none @[480px]:min-w-[96px] @[640px]:min-w-[112px] @[640px]:px-4"
                >
                  <span>
                    {activeEmptyEntry.kind === 'history'
                      ? '应用搜索'
                      : activeEmptyEntry.item.query !== undefined
                        ? '搜索'
                        : '打开'}
                  </span>
                  <Keycap variant="primary">
                    <RiCornerDownLeftLine className="size-2.5" aria-hidden="true" />
                  </Keycap>
                </button>
              ) : null}
            </div>
          </div>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
