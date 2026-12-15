import { RiDownload2Line, RiEyeLine, RiFileCopyLine, RiSparkling2Line } from '@remixicon/react'
import { DetailSheet, PopConfirm, StatusPill } from '../../components/larry-ui'
import { formatBytes, formatShortTimestamp } from '../../lib/format'
import type { InboxMediaItem } from '../../lib/types'
import {
  classifyFileKind,
  DriveThumbnail,
  isOwnerScope,
  scopeShortBadge,
} from './InboxFileViews'

export interface InboxDetailSheetProps {
  open: boolean
  activeItem: InboxMediaItem | null
  botName: string
  inspectCooldownActive: boolean
  inspectCooldownSec: number
  onOpenChange: (open: boolean) => void
  onQuickLook: (id: string) => void
  onCopyPath: (relPath: string) => void
  onInspectItem: (item: InboxMediaItem) => Promise<void>
}

export function InboxDetailSheet({
  open,
  activeItem,
  botName,
  inspectCooldownActive,
  inspectCooldownSec,
  onOpenChange,
  onQuickLook,
  onCopyPath,
  onInspectItem,
}: Readonly<InboxDetailSheetProps>) {
  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="form"
      eyebrow={
        activeItem ? (
          <StatusPill tone={isOwnerScope(activeItem.scope) ? 'moss' : 'amber'} size="xs">
            {scopeShortBadge(activeItem.scope)}
          </StatusPill>
        ) : undefined
      }
      title={activeItem ? activeItem.filename : '资料详情'}
      footer={
        activeItem ? (
          <>
            <button
              type="button"
              onClick={() => onQuickLook(activeItem.id)}
              className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
            >
              <RiEyeLine className="size-3.5" aria-hidden="true" />
              <span>全屏预览</span>
            </button>
            <a
              href={activeItem.preview_url}
              download={activeItem.filename}
              className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-surface-stage"
            >
              <RiDownload2Line className="size-3.5" aria-hidden="true" />
              <span>下载</span>
            </a>
            <PopConfirm
              side="top"
              align="end"
              mask
              triggerWrapperClassName="ml-auto"
              title={`让 ${botName} 读取并总结此文件？`}
              description={activeItem.filename}
              confirmLabel="派发读取"
              confirmingLabel="派发中…"
              onConfirm={() => onInspectItem(activeItem)}
              trigger={
                <button
                  type="button"
                  disabled={inspectCooldownActive}
                  aria-label={`让 ${botName} 读取并总结 ${activeItem.filename}`}
                  className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-primary-border bg-primary-soft px-3 text-xs font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-55"
                >
                  <RiSparkling2Line className="size-3.5" aria-hidden="true" />
                  <span className="font-mono tabular-nums">
                    {inspectCooldownActive ? `已派发 ${inspectCooldownSec}s` : '让分身读取总结'}
                  </span>
                </button>
              }
            />
          </>
        ) : undefined
      }
    >
      {activeItem ? (
        <>
          <button
            type="button"
            onClick={() => onQuickLook(activeItem.id)}
            aria-label={`全屏预览 ${activeItem.filename}`}
            className="group block w-full cursor-pointer overflow-hidden rounded-[var(--r-control)] text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40"
          >
            <DriveThumbnail item={activeItem} kind={classifyFileKind(activeItem)} />
          </button>

          <section className="space-y-2.5 rounded-[var(--r-control)] border border-border bg-card p-3.5 text-xs">
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">安全边界</span>
              <StatusPill tone={isOwnerScope(activeItem.scope) ? 'moss' : 'amber'} size="xs">
                {isOwnerScope(activeItem.scope) ? 'Owner 信任来源' : '外部附件 · 已套隔离壳'}
              </StatusPill>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">MIME 类型</span>
              <span className="font-mono text-foreground">
                {activeItem.mime || 'application/octet-stream'}
              </span>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">文件大小</span>
              <span className="font-mono text-foreground tabular-nums">
                {formatBytes(activeItem.size_bytes)}
              </span>
            </div>
            {activeItem.width && activeItem.height && (
              <div className="flex items-center justify-between gap-2">
                <span className="text-muted-foreground">图像尺寸</span>
                <span className="font-mono text-foreground tabular-nums">
                  {activeItem.width} × {activeItem.height}
                </span>
              </div>
            )}
            <div className="flex items-center justify-between gap-2">
              <span className="text-muted-foreground">接收时间</span>
              <span className="font-mono text-foreground tabular-nums">
                {formatShortTimestamp(activeItem.received_at, activeItem.received_at)}
              </span>
            </div>
          </section>

          <section className="space-y-1.5">
            <div className="flex items-center justify-between text-xs">
              <span className="font-semibold text-muted-foreground">本地相对路径</span>
              <button
                type="button"
                onClick={() => onCopyPath(activeItem.rel_path)}
                className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] px-1.5 py-0.5 text-[11px] font-medium text-primary-ink transition-colors hover:bg-primary-soft"
              >
                <RiFileCopyLine className="size-3" aria-hidden="true" />
                <span>复制</span>
              </button>
            </div>
            <div className="break-all rounded-[var(--r-control)] border border-border bg-surface-stage px-3 py-2 font-mono text-[11.5px] text-foreground">
              {activeItem.rel_path}
            </div>
          </section>
        </>
      ) : (
        <div className="py-10 text-center text-xs text-muted-foreground">
          点击任意文件即可在此查看元信息、路径与分身操作。
        </div>
      )}
    </DetailSheet>
  )
}
