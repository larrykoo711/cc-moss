import {
  RiCheckboxBlankLine,
  RiCheckboxFill,
  RiDownload2Line,
  RiEyeLine,
  RiFileCodeLine,
  RiFileCopyLine,
  RiFileLine,
  RiFileTextLine,
  RiImageLine,
  RiInformationLine,
  RiMore2Fill,
  RiShieldLine,
  RiSparkling2Line,
} from '@remixicon/react'
import { ContextMenu as ContextMenuPrimitive, DropdownMenu as DropdownMenuPrimitive } from 'radix-ui'
import { useState, type KeyboardEvent, type MouseEvent } from 'react'
import { MossTooltip, StatusPill } from '../../components/larry-ui'
import { cn } from '../../lib/cn'
import { formatBytes, formatShortTimestamp } from '../../lib/format'
import type { InboxMediaItem } from '../../lib/types'

export type InboxFileKind = 'image' | 'doc' | 'code' | 'other'
export type InboxSortKey = 'newest' | 'name' | 'size'

export interface DriveActionCallbacks {
  onQuickLook: (item: InboxMediaItem) => void
  onOpenDetails: (item: InboxMediaItem) => void
  onCopyPath: (item: InboxMediaItem) => void
  onInspectWithAgent: (item: InboxMediaItem) => void
}

export function isOwnerScope(scope: string): boolean {
  return scope.toLowerCase() === 'owner'
}

export function scopeFolderLabel(scope: string): string {
  if (isOwnerScope(scope)) return 'Owner 私聊'
  if (scope.startsWith('channel:')) {
    return `#频道隔离 · ${scope.slice('channel:'.length)}`
  }
  return `#频道隔离 · ${scope}`
}

export function scopeShortBadge(scope: string): string {
  if (isOwnerScope(scope)) return 'Owner 私聊'
  if (scope.startsWith('channel:')) {
    return `${scope.slice('channel:'.length)} · 隔离`
  }
  return `${scope} · 隔离`
}

export function classifyFileKind(item: InboxMediaItem): InboxFileKind {
  const mime = item.mime.toLowerCase()
  const lower = item.filename.toLowerCase()
  if (mime.startsWith('image/') || /\.(png|jpe?g|webp|gif|avif|bmp|ico|svg)$/.test(lower)) {
    return 'image'
  }
  if (
    mime.includes('json') ||
    mime.includes('javascript') ||
    mime.includes('xml') ||
    /\.(log|json|jsonl|html?|xml|csv|toml|ya?ml|rs|ts|tsx|js|jsx|css|py|sh|sql|go|rb)$/.test(lower)
  ) {
    return 'code'
  }
  if (
    mime === 'text/markdown' ||
    mime === 'application/pdf' ||
    mime.startsWith('text/') ||
    /\.(md|markdown|txt|pdf|docx?|pptx?|xlsx?|rtf)$/.test(lower)
  ) {
    return 'doc'
  }
  return 'other'
}

export function FileTypeIcon({
  kind,
  className = 'size-4',
}: Readonly<{ kind: InboxFileKind; className?: string }>) {
  if (kind === 'image') return <RiImageLine className={cn(className, 'text-moss')} aria-hidden="true" />
  if (kind === 'doc') return <RiFileTextLine className={cn(className, 'text-primary')} aria-hidden="true" />
  if (kind === 'code') return <RiFileCodeLine className={cn(className, 'text-amber')} aria-hidden="true" />
  return <RiFileLine className={cn(className, 'text-muted-foreground')} aria-hidden="true" />
}

function fileExtensionBadge(filename: string): string {
  const dot = filename.lastIndexOf('.')
  if (dot <= 0 || dot === filename.length - 1) return 'FILE'
  return filename.slice(dot + 1, dot + 6).toUpperCase()
}

export function DriveThumbnail({
  item,
  kind,
  compact = false,
}: Readonly<{
  item: InboxMediaItem
  kind: InboxFileKind
  compact?: boolean
}>) {
  const [failed, setFailed] = useState(false)

  if (kind === 'image' && !failed) {
    if (compact) {
      return (
        <span className="relative inline-flex size-8 shrink-0 overflow-hidden rounded-[var(--r-micro)] border border-border bg-surface-stage">
          <img
            src={item.preview_url}
            alt={item.filename}
            loading="lazy"
            decoding="async"
            onError={() => setFailed(true)}
            className="size-full object-cover"
          />
        </span>
      )
    }
    return (
      <div className="relative aspect-[16/10] w-full overflow-hidden rounded-[var(--r-control-sm)] border border-border bg-surface-stage">
        <img
          src={item.preview_url}
          alt={item.filename}
          loading="lazy"
          decoding="async"
          onError={() => setFailed(true)}
          className="larry-media-frame size-full object-cover transition-transform duration-200 delay-0 group-hover:scale-[1.02] group-hover:delay-[90ms]"
        />
      </div>
    )
  }

  if (compact) {
    return (
      <span className="inline-flex size-8 shrink-0 items-center justify-center rounded-[var(--r-micro)] border border-border bg-surface-stage">
        <FileTypeIcon kind={kind} className="size-4" />
      </span>
    )
  }

  const ext = fileExtensionBadge(item.filename)
  const owner = isOwnerScope(item.scope)

  return (
    <div className="relative flex aspect-[16/10] w-full flex-col items-center justify-center gap-2 overflow-hidden rounded-[var(--r-control-sm)] border border-border bg-surface-stage/85 px-3 text-center">
      <span className="inline-flex size-10 items-center justify-center rounded-[var(--r-control)] border border-border bg-card shadow-[var(--shadow-sm)]">
        <FileTypeIcon kind={kind} className="size-5" />
      </span>
      <span className="rounded-[var(--r-micro)] border border-border bg-card px-2 py-0.5 font-mono text-[10px] font-semibold tracking-wider text-muted-foreground">
        {ext}
      </span>
      {!owner && (
        <span className="absolute right-2 bottom-2 inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-1.5 py-0.5 text-[10px] font-medium text-amber-ink">
          <RiShieldLine className="size-2.5" aria-hidden="true" />
          <span>隔离</span>
        </span>
      )}
    </div>
  )
}

function DriveMenuItems({
  item,
  botName,
  variant,
  callbacks,
}: Readonly<{
  item: InboxMediaItem
  botName: string
  variant: 'context' | 'dropdown'
  callbacks: DriveActionCallbacks
}>) {
  const ItemComp =
    variant === 'context' ? ContextMenuPrimitive.Item : DropdownMenuPrimitive.Item
  const SepComp =
    variant === 'context' ? ContextMenuPrimitive.Separator : DropdownMenuPrimitive.Separator

  const itemClass =
    'relative flex cursor-pointer items-center justify-between gap-3 rounded-[var(--r-control-sm)] px-2.5 py-1.5 text-xs font-medium text-popover-foreground outline-none select-none data-[highlighted]:bg-primary-soft/85 data-[highlighted]:text-primary-ink'

  return (
    <>
      <ItemComp className={itemClass} onSelect={() => callbacks.onQuickLook(item)}>
        <span className="inline-flex items-center gap-2">
          <RiEyeLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>快速查看</span>
        </span>
        <span className="font-mono text-[10.5px] text-subtle">Space</span>
      </ItemComp>
      <ItemComp className={itemClass} onSelect={() => callbacks.onOpenDetails(item)}>
        <span className="inline-flex items-center gap-2">
          <RiInformationLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>查看详情</span>
        </span>
        <span className="font-mono text-[10.5px] text-subtle">I</span>
      </ItemComp>
      <ItemComp
        className={itemClass}
        onSelect={() => {
          const a = document.createElement('a')
          a.href = item.preview_url
          a.download = item.filename
          a.rel = 'noreferrer'
          document.body.appendChild(a)
          a.click()
          a.remove()
        }}
      >
        <span className="inline-flex items-center gap-2">
          <RiDownload2Line className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>下载原件</span>
        </span>
      </ItemComp>
      <ItemComp className={itemClass} onSelect={() => callbacks.onCopyPath(item)}>
        <span className="inline-flex items-center gap-2">
          <RiFileCopyLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <span>复制路径</span>
        </span>
      </ItemComp>
      <SepComp className="my-1 h-px bg-border" />
      <ItemComp className={itemClass} onSelect={() => callbacks.onInspectWithAgent(item)}>
        <span className="inline-flex items-center gap-2 font-semibold text-primary-ink">
          <RiSparkling2Line className="size-3.5" aria-hidden="true" />
          <span>让 {botName} 读取分析</span>
        </span>
      </ItemComp>
    </>
  )
}

export interface InboxFileGridProps {
  visibleItems: readonly InboxMediaItem[]
  totalCount: number
  botName: string
  selectedIds: ReadonlySet<string>
  activeId: string | null
  actionCallbacks: DriveActionCallbacks
  onSelectClick: (item: InboxMediaItem, e: MouseEvent) => void
  onToggleSelect: (id: string, e?: MouseEvent) => void
  onQuickLookById: (id: string) => void
  onCardKeyDown: (item: InboxMediaItem, e: KeyboardEvent<HTMLElement>) => void
}

export function InboxFileGrid({
  visibleItems,
  totalCount,
  botName,
  selectedIds,
  activeId,
  actionCallbacks,
  onSelectClick,
  onToggleSelect,
  onQuickLookById,
  onCardKeyDown,
}: Readonly<InboxFileGridProps>) {
  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between px-0.5 text-xs font-semibold text-muted-foreground">
        <span>文件</span>
        <span className="font-mono text-[11px] font-normal text-subtle tabular-nums">
          已展示 {visibleItems.length} / {totalCount} 项
        </span>
      </div>
      <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
        {visibleItems.map((item) => {
          const kind = classifyFileKind(item)
          const selected = selectedIds.has(item.id)
          const active = activeId === item.id
          return (
            <ContextMenuPrimitive.Root key={item.id}>
              <ContextMenuPrimitive.Trigger asChild>
                <article
                  data-slot="inbox-file-card"
                  data-selected={selected ? 'true' : 'false'}
                  tabIndex={0}
                  aria-label={item.filename}
                  onClick={(e) => onSelectClick(item, e)}
                  onDoubleClick={() => onQuickLookById(item.id)}
                  onKeyDown={(e) => onCardKeyDown(item, e)}
                  className={cn(
                    'group relative flex cursor-pointer flex-col gap-2.5 rounded-[var(--r-card)] border bg-card p-3 text-left shadow-[var(--shadow-card)] transition-[border-color,box-shadow,background-color] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40',
                    selected || active
                      ? 'border-primary bg-primary-soft/25 ring-2 ring-primary/20'
                      : 'border-border hover:border-border-control hover:shadow-[var(--shadow-hover)]',
                  )}
                >
                  <div className="relative">
                    <DriveThumbnail item={item} kind={kind} />

                    <button
                      type="button"
                      aria-label={selected ? `取消选中 ${item.filename}` : `选中 ${item.filename}`}
                      aria-pressed={selected}
                      onClick={(e) => onToggleSelect(item.id, e)}
                      className={cn(
                        'absolute top-2 left-2 inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border bg-card/90 shadow-xs backdrop-blur-xs transition-opacity duration-150 after:absolute after:-inset-1.5 after:content-[""]',
                        selected
                          ? 'border-primary text-primary opacity-100'
                          : 'border-border text-muted-foreground opacity-0 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100',
                      )}
                    >
                      {selected ? (
                        <RiCheckboxFill className="size-4" aria-hidden="true" />
                      ) : (
                        <RiCheckboxBlankLine className="size-4" aria-hidden="true" />
                      )}
                    </button>

                    <button
                      type="button"
                      aria-label={`快速查看 ${item.filename}`}
                      onClick={(e) => {
                        e.stopPropagation()
                        onQuickLookById(item.id)
                      }}
                      className="absolute right-2 bottom-2 inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card/92 px-2.5 text-[11px] font-semibold text-foreground opacity-0 shadow-xs backdrop-blur-xs transition-opacity duration-150 delay-0 after:absolute after:-inset-1.5 after:content-[''] group-hover:opacity-100 group-hover:delay-[120ms] hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100"
                    >
                      <RiEyeLine className="size-3" aria-hidden="true" />
                      <span>预览</span>
                    </button>

                    <DropdownMenuPrimitive.Root>
                      <DropdownMenuPrimitive.Trigger asChild>
                        <button
                          type="button"
                          aria-label={`${item.filename} 更多操作`}
                          onClick={(e) => e.stopPropagation()}
                          className="absolute top-2 right-2 inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] border border-border bg-card/92 text-muted-foreground opacity-0 shadow-xs backdrop-blur-xs transition-opacity duration-150 delay-0 after:absolute after:-inset-1.5 after:content-[''] group-hover:opacity-100 group-hover:delay-[120ms] hover:border-border-control hover:text-foreground focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100"
                        >
                          <RiMore2Fill className="size-3.5" aria-hidden="true" />
                        </button>
                      </DropdownMenuPrimitive.Trigger>
                      <DropdownMenuPrimitive.Portal>
                        <DropdownMenuPrimitive.Content
                          align="end"
                          sideOffset={4}
                          onClick={(e) => e.stopPropagation()}
                          className="console-popover-surface z-50 min-w-[184px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]"
                        >
                          <DriveMenuItems
                            item={item}
                            botName={botName}
                            variant="dropdown"
                            callbacks={actionCallbacks}
                          />
                        </DropdownMenuPrimitive.Content>
                      </DropdownMenuPrimitive.Portal>
                    </DropdownMenuPrimitive.Root>
                  </div>

                  <div className="min-w-0 space-y-1">
                    <div className="flex items-center gap-1.5">
                      <FileTypeIcon kind={kind} className="size-3.5 shrink-0" />
                      <span className="truncate font-mono text-[12.5px] font-semibold text-foreground">
                        {item.filename}
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                      <span className="truncate">{scopeShortBadge(item.scope)}</span>
                      <span className="shrink-0 font-mono text-subtle tabular-nums">
                        {formatBytes(item.size_bytes)} · {formatShortTimestamp(item.received_at, item.received_at)}
                      </span>
                    </div>
                  </div>
                </article>
              </ContextMenuPrimitive.Trigger>

              <ContextMenuPrimitive.Portal>
                <ContextMenuPrimitive.Content className="console-popover-surface z-50 min-w-[196px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]">
                  <DriveMenuItems
                    item={item}
                    botName={botName}
                    variant="context"
                    callbacks={actionCallbacks}
                  />
                </ContextMenuPrimitive.Content>
              </ContextMenuPrimitive.Portal>
            </ContextMenuPrimitive.Root>
          )
        })}
      </div>
    </div>
  )
}

export interface InboxFileTableProps {
  visibleItems: readonly InboxMediaItem[]
  botName: string
  selectedIds: ReadonlySet<string>
  activeId: string | null
  sortBy: InboxSortKey
  sortAsc: boolean
  actionCallbacks: DriveActionCallbacks
  onToggleSelectAll: () => void
  onHeaderSortToggle: (key: InboxSortKey) => void
  onSelectClick: (item: InboxMediaItem, e: MouseEvent) => void
  onToggleSelect: (id: string, e?: MouseEvent) => void
  onQuickLookById: (id: string) => void
  onCardKeyDown: (item: InboxMediaItem, e: KeyboardEvent<HTMLElement>) => void
}

export function InboxFileTable({
  visibleItems,
  botName,
  selectedIds,
  activeId,
  sortBy,
  sortAsc,
  actionCallbacks,
  onToggleSelectAll,
  onHeaderSortToggle,
  onSelectClick,
  onToggleSelect,
  onQuickLookById,
  onCardKeyDown,
}: Readonly<InboxFileTableProps>) {
  const allSelected = selectedIds.size === visibleItems.length && visibleItems.length > 0

  return (
    <div className="overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
      <div className="scrollbar-slim max-h-[64dvh] overflow-auto overscroll-contain">
        <table className="w-full border-collapse text-left text-xs">
          <thead className="sticky top-0 z-10 border-b border-border bg-surface-stage/95 backdrop-blur-sm">
            <tr className="text-[11px] font-semibold text-muted-foreground">
              <th className="w-9 py-2.5 pl-3.5 pr-1">
                <button
                  type="button"
                  aria-label={allSelected ? '取消全选' : '全选当前列表'}
                  onClick={onToggleSelectAll}
                  className="inline-flex cursor-pointer items-center text-muted-foreground hover:text-foreground"
                >
                  {allSelected ? (
                    <RiCheckboxFill className="size-4 text-primary" aria-hidden="true" />
                  ) : (
                    <RiCheckboxBlankLine className="size-4" aria-hidden="true" />
                  )}
                </button>
              </th>
              <th className="py-2.5 pr-3">
                <button
                  type="button"
                  onClick={() => onHeaderSortToggle('name')}
                  className="inline-flex cursor-pointer items-center gap-1 font-semibold hover:text-foreground"
                >
                  <span>名称</span>
                  {sortBy === 'name' && (
                    <span className="font-mono text-[10px] text-primary">
                      {sortAsc ? '↑' : '↓'}
                    </span>
                  )}
                </button>
              </th>
              <th className="hidden py-2.5 pr-3 sm:table-cell">来源 / 隔离域</th>
              <th className="py-2.5 pr-3 text-right">
                <button
                  type="button"
                  onClick={() => onHeaderSortToggle('size')}
                  className="inline-flex cursor-pointer items-center gap-1 font-semibold hover:text-foreground"
                >
                  <span>大小</span>
                  {sortBy === 'size' && (
                    <span className="font-mono text-[10px] text-primary">
                      {sortAsc ? '↑' : '↓'}
                    </span>
                  )}
                </button>
              </th>
              <th className="hidden py-2.5 pr-6 text-right md:table-cell">
                <button
                  type="button"
                  onClick={() => onHeaderSortToggle('newest')}
                  className="inline-flex cursor-pointer items-center gap-1 font-semibold hover:text-foreground"
                >
                  <span>接收时间</span>
                  {sortBy === 'newest' && (
                    <span className="font-mono text-[10px] text-primary">
                      {sortAsc ? '↑' : '↓'}
                    </span>
                  )}
                </button>
              </th>
              <th className="w-20 py-2.5 pr-3.5 text-right">操作</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-border/75">
            {visibleItems.map((item) => {
              const kind = classifyFileKind(item)
              const owner = isOwnerScope(item.scope)
              const selected = selectedIds.has(item.id)
              const active = activeId === item.id

              return (
                <ContextMenuPrimitive.Root key={item.id}>
                  <ContextMenuPrimitive.Trigger asChild>
                    <tr
                      data-slot="inbox-file-row"
                      data-selected={selected ? 'true' : 'false'}
                      tabIndex={0}
                      aria-label={item.filename}
                      onClick={(e) => onSelectClick(item, e)}
                      onDoubleClick={() => onQuickLookById(item.id)}
                      onKeyDown={(e) => onCardKeyDown(item, e)}
                      className={cn(
                        'group cursor-pointer transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/40',
                        selected || active ? 'bg-primary-soft/45' : 'hover:bg-surface-stage/65',
                      )}
                    >
                      <td className="py-2 pl-3.5 pr-1">
                        <button
                          type="button"
                          aria-label={selected ? `取消选中 ${item.filename}` : `选中 ${item.filename}`}
                          aria-pressed={selected}
                          onClick={(e) => onToggleSelect(item.id, e)}
                          className="touch-target-44 inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground hover:text-foreground"
                        >
                          {selected ? (
                            <RiCheckboxFill className="size-4 text-primary" aria-hidden="true" />
                          ) : (
                            <RiCheckboxBlankLine className="size-4" aria-hidden="true" />
                          )}
                        </button>
                      </td>
                      <td className="max-w-[320px] py-2 pr-3">
                        <div className="flex min-w-0 items-center gap-2.5">
                          <DriveThumbnail item={item} kind={kind} compact />
                          <div className="min-w-0">
                            <div className="truncate font-mono text-[12.5px] font-semibold text-foreground">
                              {item.filename}
                            </div>
                            <div className="truncate font-mono text-[10.5px] text-subtle">
                              {item.mime || 'application/octet-stream'}
                            </div>
                          </div>
                        </div>
                      </td>
                      <td className="hidden py-2 pr-3 sm:table-cell">
                        <StatusPill tone={owner ? 'moss' : 'amber'} size="xs">
                          {scopeShortBadge(item.scope)}
                        </StatusPill>
                      </td>
                      <td className="py-2 pr-3 text-right font-mono text-[11.5px] text-foreground tabular-nums">
                        {formatBytes(item.size_bytes)}
                      </td>
                      <td className="hidden py-2 pr-6 text-right font-mono text-[11.5px] text-muted-foreground tabular-nums md:table-cell">
                        {formatShortTimestamp(item.received_at, item.received_at)}
                      </td>
                      <td className="py-2 pr-3.5 text-right">
                        <div className="inline-flex items-center justify-end gap-1">
                          <MossTooltip content="快速查看">
                            <button
                              type="button"
                              aria-label={`快速查看 ${item.filename}`}
                              onClick={(e) => {
                                e.stopPropagation()
                                onQuickLookById(item.id)
                              }}
                              className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground opacity-0 transition-opacity duration-150 delay-0 group-hover:opacity-100 group-hover:delay-[120ms] hover:bg-primary-soft hover:text-primary-ink focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-100"
                            >
                              <RiEyeLine className="size-3.5" aria-hidden="true" />
                            </button>
                          </MossTooltip>

                          <DropdownMenuPrimitive.Root>
                            <DropdownMenuPrimitive.Trigger asChild>
                              <button
                                type="button"
                                aria-label={`${item.filename} 更多操作`}
                                onClick={(e) => e.stopPropagation()}
                                className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground"
                              >
                                <RiMore2Fill className="size-3.5" aria-hidden="true" />
                              </button>
                            </DropdownMenuPrimitive.Trigger>
                            <DropdownMenuPrimitive.Portal>
                              <DropdownMenuPrimitive.Content
                                align="end"
                                sideOffset={4}
                                onClick={(e) => e.stopPropagation()}
                                className="console-popover-surface z-50 min-w-[184px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]"
                              >
                                <DriveMenuItems
                                  item={item}
                                  botName={botName}
                                  variant="dropdown"
                                  callbacks={actionCallbacks}
                                />
                              </DropdownMenuPrimitive.Content>
                            </DropdownMenuPrimitive.Portal>
                          </DropdownMenuPrimitive.Root>
                        </div>
                      </td>
                    </tr>
                  </ContextMenuPrimitive.Trigger>

                  <ContextMenuPrimitive.Portal>
                    <ContextMenuPrimitive.Content className="console-popover-surface z-50 min-w-[196px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-1 text-popover-foreground shadow-[var(--shadow-md)]">
                      <DriveMenuItems
                        item={item}
                        botName={botName}
                        variant="context"
                        callbacks={actionCallbacks}
                      />
                    </ContextMenuPrimitive.Content>
                  </ContextMenuPrimitive.Portal>
                </ContextMenuPrimitive.Root>
              )
            })}
          </tbody>
        </table>
      </div>
    </div>
  )
}
