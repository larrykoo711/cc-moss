import { RiCpuLine, RiNotificationOffLine, RiVolumeUpLine } from '@remixicon/react'
import { MossSwitch } from '../../components/MossSwitch'
import { cn } from '../../lib/cn'
import { formatRelativeTime, formatTokenCount } from '../../lib/format'
import type { ContextUsageSnapshot } from '../../lib/types'

export interface ContextUsageVisual {
  level: 'neutral' | 'amber' | 'orange' | 'rose'
  pillClass: string
  barClass: string
  textClass: string
}

/**
 * Resolve semantic color ramp for session context window usage:
 *   <50% neutral, 50-69% amber, 70-84% orange, >=85% rose.
 */
export function resolveContextUsageVisual(pct: number): ContextUsageVisual {
  const clamped = Math.max(0, Math.min(100, Math.round(pct)))
  if (clamped >= 85) {
    return {
      level: 'rose',
      pillClass: 'border-status-rose-border bg-status-rose-bg text-status-rose',
      barClass: 'bg-status-rose',
      textClass: 'text-status-rose',
    }
  }
  if (clamped >= 70) {
    return {
      level: 'orange',
      pillClass: 'border-status-orange-border bg-status-orange-bg text-status-orange',
      barClass: 'bg-status-orange',
      textClass: 'text-status-orange',
    }
  }
  if (clamped >= 50) {
    return {
      level: 'amber',
      pillClass: 'border-amber-border bg-amber-soft text-amber-ink',
      barClass: 'bg-amber',
      textClass: 'text-amber-ink',
    }
  }
  return {
    level: 'neutral',
    pillClass: 'border-border bg-surface-stage text-muted-foreground',
    barClass: 'bg-moss',
    textClass: 'text-muted-foreground',
  }
}

export interface NodeInspectorContextSectionProps {
  slotId: string
  sessionName: string
  enrolled: boolean
  contextUsage?: ContextUsageSnapshot | null
  stopNotifyMuted: boolean
  mutating: boolean
  onToggleStopMute?: (slotId: string, muted: boolean) => Promise<void>
}

export function NodeInspectorContextSection({
  slotId,
  sessionName,
  enrolled,
  contextUsage,
  stopNotifyMuted,
  mutating,
  onToggleStopMute,
}: Readonly<NodeInspectorContextSectionProps>) {
  const pct = contextUsage ? Math.max(0, Math.min(100, Math.round(contextUsage.pct))) : null
  const visual = pct !== null ? resolveContextUsageVisual(pct) : null

  return (
    <section
      aria-label="上下文窗口与上报静音"
      data-slot="node-inspector-context-section"
      className="space-y-3 rounded-[var(--r-card)] border border-border bg-card p-3.5"
    >
      {/* Context Window Meter */}
      <div className="space-y-2">
        <div className="flex items-center justify-between gap-2">
          <h3 className="m-0 inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
            <RiCpuLine className="size-3.5 text-primary" aria-hidden="true" />
            <span>上下文窗口占用</span>
          </h3>
          {contextUsage && visual ? (
            <span
              className={cn(
                'inline-flex items-center rounded-full border px-2 py-0.5 font-mono text-[10.5px] font-semibold tabular-nums',
                visual.pillClass,
              )}
            >
              {formatTokenCount(contextUsage.used_tokens)} / {formatTokenCount(contextUsage.window_tokens)} · {pct}%
            </span>
          ) : (
            <span className="font-mono text-[11px] text-subtle">暂无采样</span>
          )}
        </div>

        {contextUsage && visual ? (
          <>
            <div
              role="progressbar"
              aria-label="上下文窗口占用率"
              aria-valuenow={pct ?? 0}
              aria-valuemin={0}
              aria-valuemax={100}
              className="h-2 w-full overflow-hidden rounded-full bg-surface-stage"
            >
              <div
                style={{ transform: `scaleX(${(pct ?? 0) / 100})` }}
                className={cn(
                  'h-full w-full origin-left rounded-full transition-transform duration-300',
                  visual.barClass,
                )}
              />
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted-foreground">
              <span className="font-mono tabular-nums">
                {contextUsage.used_tokens.toLocaleString()} / {contextUsage.window_tokens.toLocaleString()} tokens
              </span>
              {contextUsage.updated_at_ms > 0 && (
                <span>更新于 {formatRelativeTime(contextUsage.updated_at_ms)}</span>
              )}
            </div>

            {pct !== null && pct >= 50 && (
              <div
                className={cn(
                  'rounded-[var(--r-control-sm)] border px-2.5 py-1.5 text-[11px] leading-snug',
                  visual.pillClass,
                )}
              >
                超过 50% · 可按任务粒度决定继续、compact 或 handoff
              </div>
            )}
          </>
        ) : (
          <p className="m-0 text-[11.5px] text-muted-foreground">
            会话产生对话轮次后自动采集 Claude / AGY 上下文占用率并在拓扑卡片实时展示。
          </p>
        )}
      </div>

      {/* Per-Slot Stop Notify Mute Toggle */}
      {enrolled && onToggleStopMute && (
        <div className="flex items-center justify-between gap-3 border-t border-border/75 pt-3">
          <div className="flex min-w-0 items-start gap-2">
            <span
              className={cn(
                'mt-0.5 inline-flex size-6 shrink-0 items-center justify-center rounded-[6px] border',
                stopNotifyMuted
                  ? 'border-amber-border bg-amber-soft text-amber-ink'
                  : 'border-border bg-surface-stage text-muted-foreground',
              )}
            >
              {stopNotifyMuted ? (
                <RiNotificationOffLine className="size-3.5" aria-hidden="true" />
              ) : (
                <RiVolumeUpLine className="size-3.5" aria-hidden="true" />
              )}
            </span>
            <div className="min-w-0">
              <div className="text-xs font-semibold text-foreground">下级完成静音（Stop 上报）</div>
              <p className="mt-0.5 mb-0 text-[11px] leading-snug text-muted-foreground">
                {stopNotifyMuted
                  ? '已静音：该会话每轮自然结束不再向上级发送 Stop 完成汇报（异常仍会上报）。'
                  : '开启后将抑制该会话常规轮次结束的 Stop 完成通知，减少上级收件箱噪音。'}
              </p>
            </div>
          </div>
          <MossSwitch
            checked={stopNotifyMuted}
            disabled={mutating}
            ariaLabel={`切换 ${sessionName} 的下级完成静音（Stop 上报）`}
            onCheckedChange={(next) => void onToggleStopMute(slotId, next)}
          />
        </div>
      )}
    </section>
  )
}
