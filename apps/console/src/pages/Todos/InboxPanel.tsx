import {
  RiCloseLine,
  RiEyeLine,
  RiFileCodeLine,
  RiFileLine,
  RiFileTextLine,
  RiFolderReceivedLine,
  RiImageLine,
  RiShieldLine,
} from '@remixicon/react'
import { useMemo, useState } from 'react'
import { MossTooltip, StatusPill, type StatusPillTone } from '../../components/larry-ui'
import {
  MediaLightbox,
  type LightboxItem,
} from '../../components/larry-ui/MediaLightbox'
import type { InboxMediaItem, InboxResponse } from '../../lib/types'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'

export interface InboxPanelProps {
  botName?: string
  inbox: InboxResponse | null
  loading?: boolean
}

type InboxScopeFilter = 'ALL' | 'owner' | 'channel'

const DEFAULT_QUOTA_BYTES = 524_288_000 // 500 MB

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

function isOwnerScope(scope: string): boolean {
  return scope.toLowerCase() === 'owner'
}

function scopeDisplayLabel(scope: string): string {
  if (isOwnerScope(scope)) return 'Owner 私聊'
  if (scope.startsWith('channel:')) {
    return `${scope.slice('channel:'.length)} · 安全隔离`
  }
  return `${scope} · 频道隔离`
}

function QuotaRing({
  usedBytes,
  quotaBytes,
}: Readonly<{
  usedBytes: number
  quotaBytes: number
}>) {
  const safeQuota = quotaBytes > 0 ? quotaBytes : DEFAULT_QUOTA_BYTES
  const rawPct = (usedBytes / safeQuota) * 100
  const clampedPct = Math.min(100, Math.max(0, rawPct))
  const displayPct = clampedPct > 0 && clampedPct < 1 ? '<1%' : `${Math.round(clampedPct)}%`

  const size = 68
  const strokeWidth = 6
  const radius = (size - strokeWidth) / 2
  const circumference = 2 * Math.PI * radius
  const dashOffset = circumference * (1 - clampedPct / 100)

  const strokeColor =
    clampedPct >= 90 ? 'var(--crimson)' : clampedPct >= 70 ? 'var(--amber)' : 'var(--moss)'
  const healthTone: StatusPillTone =
    clampedPct >= 90 ? 'crimson' : clampedPct >= 70 ? 'amber' : 'moss'
  const healthLabel = clampedPct >= 90 ? '接近上限' : clampedPct >= 70 ? '水位偏高' : '空间充裕'

  return (
    <div className="flex items-center gap-4">
      <div className="relative size-[68px] shrink-0">
        <svg
          width={size}
          height={size}
          viewBox={`0 0 ${size} ${size}`}
          role="img"
          aria-label={`资料箱配额已使用 ${Math.round(clampedPct)}%`}
          className="block -rotate-90"
        >
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke="var(--surface-stage)"
            strokeWidth={strokeWidth}
          />
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke={strokeColor}
            strokeWidth={strokeWidth}
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={dashOffset}
            className="transition-[stroke-dashoffset] duration-300"
          />
        </svg>
        <div className="absolute inset-0 flex items-center justify-center">
          <span className="font-mono text-xs font-bold text-foreground tabular-nums">
            {displayPct}
          </span>
        </div>
      </div>

      <div className="min-w-0 space-y-1">
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="m-0 text-[14.5px] font-semibold text-foreground">
            入站媒体资料箱（media-inbox/）
          </h3>
          <StatusPill tone={healthTone} size="xs">
            {healthLabel}
          </StatusPill>
        </div>
        <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
          <span className="font-mono font-semibold text-foreground tabular-nums">
            {formatBytes(usedBytes)} / {formatBytes(safeQuota)}
          </span>
          <span>·</span>
          <span>500 MB 上限，LRU 自动回收最旧入站件</span>
        </div>
      </div>
    </div>
  )
}

function InboxCardPreview({ item }: Readonly<{ item: InboxMediaItem }>) {
  const [imgFailed, setImgFailed] = useState(false)
  const isImage =
    item.mime.toLowerCase().startsWith('image/') ||
    /\.(png|jpe?g|webp|gif|avif)$/i.test(item.filename)
  const isCodeOrLog =
    item.mime.toLowerCase().includes('json') ||
    /\.(log|json|jsonl|html?|xml|csv|rs|ts|py|sh)$/i.test(item.filename)

  if (isImage && !imgFailed) {
    return (
      <div className="relative h-28 overflow-hidden rounded-[var(--r-control-sm)] border border-border bg-surface-stage">
        <img
          src={item.preview_url}
          alt={item.filename}
          onError={() => setImgFailed(true)}
          className="larry-media-frame size-full object-cover outline-1 -outline-offset-1 outline-[oklch(0_0_0_/_0.1)] transition-transform duration-200 group-hover:scale-[1.02] dark:outline-[oklch(1_0_0_/_0.1)]"
        />
      </div>
    )
  }

  return (
    <div className="flex h-28 items-center justify-between gap-3 rounded-[var(--r-control-sm)] border border-border bg-surface-stage/80 px-3.5">
      <div className="flex min-w-0 items-center gap-2.5">
        <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground shadow-[var(--shadow-card)]">
          {isImage ? (
            <RiImageLine className="size-4.5 text-moss" aria-hidden="true" />
          ) : isCodeOrLog ? (
            <RiFileCodeLine className="size-4.5 text-amber" aria-hidden="true" />
          ) : item.mime.startsWith('text/') ? (
            <RiFileTextLine className="size-4.5 text-primary" aria-hidden="true" />
          ) : (
            <RiFileLine className="size-4.5" aria-hidden="true" />
          )}
        </span>
        <div className="min-w-0">
          <div className="truncate font-mono text-[11px] font-medium text-muted-foreground">
            {item.mime || 'application/octet-stream'}
          </div>
          <div className="mt-0.5 truncate text-[11px] text-subtle">
            {isOwnerScope(item.scope) ? 'Owner 信任来源' : '外部附件 · 已套安全隔离壳'}
          </div>
        </div>
      </div>

      {!isOwnerScope(item.scope) && (
        <RiShieldLine className="size-4 shrink-0 text-amber" aria-hidden="true" />
      )}
    </div>
  )
}

const isInboxScopeFilter = isOneOf<InboxScopeFilter>(['ALL', 'owner', 'channel'])

export function InboxPanel({
  botName = 'Moss',
  inbox,
  loading = false,
}: Readonly<InboxPanelProps>) {
  const [scopeFilter, setScopeFilter] = usePersistedState<InboxScopeFilter>(
    'todos.inbox.scope',
    'ALL',
    { validate: isInboxScopeFilter },
  )
  const [lightboxIndex, setLightboxIndex] = useState(0)
  const [lightboxOpen, setLightboxOpen] = useState(false)

  const allItems = inbox?.items ?? []

  const counts = useMemo(() => {
    let owner = 0
    let channel = 0
    for (const item of allItems) {
      if (isOwnerScope(item.scope)) owner += 1
      else channel += 1
    }
    return { ALL: allItems.length, owner, channel }
  }, [allItems])

  const filtered = useMemo(() => {
    if (scopeFilter === 'ALL') return allItems
    if (scopeFilter === 'owner') return allItems.filter((item) => isOwnerScope(item.scope))
    return allItems.filter((item) => !isOwnerScope(item.scope))
  }, [allItems, scopeFilter])

  const lightboxItems: readonly LightboxItem[] = useMemo(
    () =>
      filtered.map((item) => ({
        id: item.id,
        filename: item.filename,
        relPath: item.rel_path,
        url: item.preview_url,
        downloadUrl: item.preview_url,
        mime: item.mime,
        sizeBytes: item.size_bytes,
        channelOrScope: scopeDisplayLabel(item.scope),
        timestamp: formatStamp(item.received_at),
        summary: isOwnerScope(item.scope)
          ? `Owner 私聊入站原件 · ${item.rel_path}`
          : `频道入站隔离件（${item.scope}）· 已套安全隔离壳`,
      })),
    [filtered],
  )

  const openLightbox = (idx: number) => {
    setLightboxIndex(idx)
    setLightboxOpen(true)
  }

  if (loading && !inbox) {
    return (
      <div className="space-y-4">
        <div className="larry-shimmer h-28 rounded-[var(--r-card)]" />
        <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2 xl:grid-cols-3">
          {Array.from({ length: 3 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-48 rounded-[var(--r-card)]" />
          ))}
        </div>
      </div>
    )
  }

  const usedBytes = inbox?.used_bytes ?? 0
  const quotaBytes = inbox?.quota_bytes ?? DEFAULT_QUOTA_BYTES

  return (
    <section className="space-y-4">
      {/* Quota Ring + Scope Filter Card */}
      <div className="flex flex-wrap items-center justify-between gap-4 rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5">
        <QuotaRing usedBytes={usedBytes} quotaBytes={quotaBytes} />

        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              ['ALL', '全部'],
              ['owner', 'Owner'],
              ['channel', '频道隔离'],
            ] as const
          ).map(([val, label]) => {
            const active = scopeFilter === val
            return (
              <button
                key={val}
                type="button"
                onClick={() => setScopeFilter(val)}
                className={[
                  'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-3 text-xs font-medium transition-colors',
                  active
                    ? 'border-primary-border bg-primary-soft font-semibold text-primary-ink'
                    : 'border-dashed border-border-control bg-card text-muted-foreground hover:border-primary hover:text-foreground',
                ].join(' ')}
              >
                <span>{label}</span>
                <span className="font-mono text-[10.5px] opacity-80 tabular-nums">
                  {counts[val]}
                </span>
              </button>
            )
          })}

          {scopeFilter !== 'ALL' && (
            <MossTooltip content="重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={() => setScopeFilter('ALL')}
                className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>
      </div>

      {/* File Cards or Empty State */}
      {filtered.length === 0 ? (
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-moss-border bg-moss-soft text-moss-ink">
            <RiFolderReceivedLine className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">
            {allItems.length === 0 ? '资料箱目前是空的' : '该作用域下暂无入站文件'}
          </h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            {allItems.length === 0
              ? `当 Owner 私聊或白名单频道向 ${botName} 发送图片、日志或附件时，会按作用域自动落盘到 media-inbox/ 并在此集中预览。`
              : '切换作用域筛选可查看其他来源的入站资料。'}
          </p>
          {scopeFilter !== 'ALL' && (
            <MossTooltip content="重置筛选">
              <button
                type="button"
                aria-label="重置筛选"
                onClick={() => setScopeFilter('ALL')}
                className="mt-4 inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                <RiCloseLine className="size-3.5" aria-hidden="true" />
              </button>
            </MossTooltip>
          )}
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2 xl:grid-cols-3">
          {filtered.map((item, idx) => {
            const owner = isOwnerScope(item.scope)
            return (
              <button
                key={item.id}
                type="button"
                data-slot="inbox-file-card"
                onClick={() => openLightbox(idx)}
                className="larry-craft-card group flex cursor-pointer flex-col gap-3 p-3.5 text-left"
              >
                <div className="flex items-center justify-between gap-2">
                  <StatusPill tone={owner ? 'moss' : 'amber'} size="xs">
                    {scopeDisplayLabel(item.scope)}
                  </StatusPill>
                  <span className="font-mono text-[11px] text-subtle tabular-nums">
                    {formatBytes(item.size_bytes)}
                  </span>
                </div>

                <InboxCardPreview item={item} />

                <div className="min-w-0 space-y-1">
                  <div className="truncate font-mono text-[13px] font-semibold text-foreground">
                    {item.filename}
                  </div>
                  <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                    <span className="font-mono tabular-nums">{formatStamp(item.received_at)}</span>
                    <span className="inline-flex items-center gap-1 font-semibold text-primary-ink">
                      <RiEyeLine className="size-3" aria-hidden="true" />
                      <span>预览</span>
                    </span>
                  </div>
                </div>
              </button>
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
