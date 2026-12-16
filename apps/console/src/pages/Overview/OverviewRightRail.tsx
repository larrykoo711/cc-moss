import {
  RiArrowRightSLine,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiFileTextLine,
  RiFireFill,
  RiKanbanView2,
  RiShieldLine,
  RiTerminalBoxLine,
  RiTimeFill,
} from '@remixicon/react'
import { AgentIcon } from '../../components/AgentIcon'
import { CHART_PALETTE_SEQUENCE, MossTooltip, StatusPill } from '../../components/larry-ui'
import type { OverviewRecentAudit, OverviewResponse, OverviewSignal } from '../../lib/types'
import { planeDisplayLabel } from '../Audit/AuditDetailSheet'

export function CloneStatusGlyph({ status, label }: Readonly<{ status: string; label: string }>) {
  if (status === 'waiting') {
    return (
      <StatusPill tone="amber" size="xs" dot pulse>
        {label || '等你确认'}
      </StatusPill>
    )
  }
  if (status === 'running') {
    return (
      <StatusPill tone="primary" size="xs" dot pulse>
        {label || '忙碌'}
      </StatusPill>
    )
  }
  if (status === 'warm_pool') {
    return (
      <MossTooltip content={`群聊隔离温池 · ${label}`}>
        <StatusPill tone="moss" size="xs" dot mono>
          <RiFireFill className="size-2.5" aria-hidden="true" />
          <span>{label.replace(/^剩\s*/, '')}</span>
        </StatusPill>
      </MossTooltip>
    )
  }
  return (
    <StatusPill tone="neutral" size="xs" dot>
      {label || '待命'}
    </StatusPill>
  )
}

export function AuditStatusGlyph({ result, label }: Readonly<{ result: string; label: string }>) {
  if (result === 'denied') {
    return (
      <MossTooltip content={label || '已拦截'}>
        <span aria-label={label || '已拦截'} className="inline-flex shrink-0 text-crimson">
          <RiCloseCircleFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (result === 'slack_pending') {
    return (
      <MossTooltip content={label || 'Slack 待批'}>
        <span aria-label={label || 'Slack 待批'} className="inline-flex shrink-0 text-amber">
          <RiTimeFill className="size-4" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  return (
    <MossTooltip content={label || '已放行'}>
      <span aria-label={label || '已放行'} className="inline-flex shrink-0 text-moss">
        <RiCheckboxCircleFill className="size-4" aria-hidden="true" />
      </span>
    </MossTooltip>
  )
}

export interface OverviewRightRailProps {
  data: OverviewResponse
  onSelectStation: (station: OverviewSignal) => void
  onOpenAuditInline: (item: OverviewRecentAudit) => void
  onNavigate: (href: string) => void
}

export function OverviewRightRail({
  data,
  onSelectStation,
  onOpenAuditInline,
  onNavigate,
}: Readonly<OverviewRightRailProps>) {
  const todoCounts = data.todo_counts
  const todoTotal = todoCounts ? Math.max(0, todoCounts.total) : 0
  const todoDonePct =
    todoCounts && todoTotal > 0 ? Math.round((todoCounts.done / todoTotal) * 100) : 0

  return (
    <div className="space-y-4">
      {/* Busy-Only Working Sessions */}
      {data.clones.length === 0 ? (
        <div className="flex items-center justify-between gap-2 rounded-[var(--r-card)] border border-border bg-card px-4 py-3 shadow-[var(--shadow-card)]">
          <div className="flex items-center gap-2 text-[13px] font-semibold text-foreground">
            <RiTerminalBoxLine className="size-4 text-moss" aria-hidden="true" />
            <span>在忙会话</span>
          </div>
          <span className="text-xs text-muted-foreground">当前全部空闲待命</span>
        </div>
      ) : (
        <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
          <div className="mb-2.5 flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
              <RiTerminalBoxLine className="size-4 text-moss" aria-hidden="true" />
              <span>在忙会话</span>
            </h3>
            <StatusPill tone="moss" size="xs" dot mono>
              {data.clones.length}
            </StatusPill>
          </div>

          <div>
            {data.clones.map((clone) => (
              <div
                key={clone.slot}
                className="border-b border-border/70 py-1 first:pt-0 last:border-b-0 last:pb-0"
              >
                <button
                  type="button"
                  onClick={() => {
                    const target =
                      data.signals.find((s) =>
                        clone.agent === 'channel' ? s.id === 'plane-b' : s.id === 'plane-c',
                      ) ?? data.signals[0]
                    if (target) onSelectStation(target)
                  }}
                  className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-2 py-2 text-left transition-colors hover:bg-primary-soft/70"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <AgentIcon agent={clone.agent} size="sm" />
                    <div className="min-w-0">
                      <div className="truncate font-mono text-[13px] font-semibold text-foreground">
                        {clone.slot}
                      </div>
                      <div className="mt-0.5 truncate text-[11.5px] text-muted-foreground">
                        {clone.subtitle}
                      </div>
                    </div>
                  </div>
                  <CloneStatusGlyph status={clone.status} label={clone.status_label} />
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Compact Fleet Task Distribution Visual Bar */}
      {todoCounts && (
        <div
          data-slot="fleet-task-distribution"
          className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]"
        >
          <div className="mb-2.5 flex items-center justify-between gap-2">
            <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
              <RiKanbanView2 className="size-4 text-primary" aria-hidden="true" />
              <span>任务分布</span>
            </h3>
            <button
              type="button"
              onClick={() => onNavigate('/todos')}
              className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
            >
              <span>看板</span>
              <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
            </button>
          </div>

          <button
            type="button"
            aria-label={`任务分布共 ${todoTotal} 项，已完成 ${todoDonePct}%，点击前往任务看板`}
            onClick={() => onNavigate('/todos')}
            className="group block w-full cursor-pointer space-y-2.5 rounded-[var(--r-control-sm)] p-1 text-left transition-colors hover:bg-surface-stage/80"
          >
            <div className="flex h-2.5 w-full overflow-hidden rounded-full bg-secondary">
              {todoTotal > 0 ? (
                <>
                  {todoCounts.done > 0 && (
                    <div
                      className="h-full"
                      style={{
                        flexGrow: todoCounts.done,
                        backgroundColor: CHART_PALETTE_SEQUENCE[1],
                      }}
                    />
                  )}
                  {todoCounts.review > 0 && (
                    <div
                      className="h-full"
                      style={{
                        flexGrow: todoCounts.review,
                        backgroundColor: CHART_PALETTE_SEQUENCE[5],
                      }}
                    />
                  )}
                  {todoCounts.doing > 0 && (
                    <div
                      className="h-full"
                      style={{
                        flexGrow: todoCounts.doing,
                        backgroundColor: CHART_PALETTE_SEQUENCE[0],
                      }}
                    />
                  )}
                  {todoCounts.backlog > 0 && (
                    <div
                      className="h-full bg-border-control/75"
                      style={{ flexGrow: todoCounts.backlog }}
                    />
                  )}
                </>
              ) : (
                <div className="h-full w-full bg-secondary" />
              )}
            </div>

            <div className="grid grid-cols-4 gap-1.5 text-[11px]">
              <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                <span className="inline-flex items-center gap-1 text-muted-foreground">
                  <span className="size-1.5 rounded-full bg-border-control" aria-hidden="true" />
                  <span>待办</span>
                </span>
                <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                  {todoCounts.backlog}
                </span>
              </div>
              <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                <span className="inline-flex items-center gap-1 text-muted-foreground">
                  <span
                    className="size-1.5 rounded-full"
                    style={{ backgroundColor: CHART_PALETTE_SEQUENCE[0] }}
                    aria-hidden="true"
                  />
                  <span>正在追</span>
                </span>
                <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                  {todoCounts.doing}
                </span>
              </div>
              <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                <span className="inline-flex items-center gap-1 text-muted-foreground">
                  <span
                    className="size-1.5 rounded-full"
                    style={{ backgroundColor: CHART_PALETTE_SEQUENCE[5] }}
                    aria-hidden="true"
                  />
                  <span>待过目</span>
                </span>
                <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                  {todoCounts.review}
                </span>
              </div>
              <div className="flex flex-col rounded-[var(--r-micro)] bg-surface-stage px-2 py-1">
                <span className="inline-flex items-center gap-1 text-muted-foreground">
                  <span
                    className="size-1.5 rounded-full"
                    style={{ backgroundColor: CHART_PALETTE_SEQUENCE[1] }}
                    aria-hidden="true"
                  />
                  <span>已交差</span>
                </span>
                <span className="font-mono text-xs font-semibold text-foreground tabular-nums">
                  {todoCounts.done}
                </span>
              </div>
            </div>
          </button>
        </div>
      )}

      {/* Recent Security & Approvals */}
      <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
        <div className="mb-2.5 flex items-center justify-between gap-2">
          <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
            <RiShieldLine className="size-4 text-amber" aria-hidden="true" />
            <span>安全动态</span>
          </h3>
          <button
            type="button"
            onClick={() => onNavigate('/audit')}
            className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
          >
            <span>全部</span>
            <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
          </button>
        </div>

        <div>
          {data.recent_audit.length === 0 ? (
            <div className="py-5 text-center text-xs text-muted-foreground">近期无安全事件</div>
          ) : (
            data.recent_audit.map((item) => (
              <div
                key={item.id}
                className="border-b border-border/70 py-1 first:pt-0 last:border-b-0 last:pb-0"
              >
                <button
                  type="button"
                  data-slot="overview-audit-row"
                  onClick={() => onOpenAuditInline(item)}
                  className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-2 py-2 text-left transition-colors hover:bg-primary-soft/70"
                >
                  <div className="min-w-0">
                    <div className="truncate text-[12.5px] font-semibold text-foreground">
                      {item.title}
                    </div>
                    <div className="mt-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
                      {item.at} · {planeDisplayLabel(item.plane)}
                    </div>
                  </div>
                  <AuditStatusGlyph result={item.result} label={item.result_label} />
                </button>
              </div>
            ))
          )}
        </div>
      </div>

      {/* Recent Deliverables */}
      <div className="rounded-[var(--r-card)] border border-border bg-card p-4 shadow-[var(--shadow-card)]">
        <div className="mb-2.5 flex items-center justify-between gap-2">
          <h3 className="m-0 flex items-center gap-1.5 text-[14px] font-semibold text-foreground">
            <RiFileTextLine className="size-4 text-primary" aria-hidden="true" />
            <span>最近交付</span>
          </h3>
          <button
            type="button"
            onClick={() => onNavigate('/space?folder=gallery')}
            className="inline-flex cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] px-1.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-primary-soft hover:text-primary-ink"
          >
            <span>空间画廊</span>
            <RiArrowRightSLine className="size-3.5" aria-hidden="true" />
          </button>
        </div>

        <div>
          {data.recent_deliverables.length === 0 ? (
            <div className="py-5 text-center text-xs text-muted-foreground">
              今日尚无新交付成品
            </div>
          ) : (
            data.recent_deliverables.map((del) => (
              <div
                key={del.id}
                className="border-b border-border/70 py-1 first:pt-0 last:border-b-0 last:pb-0"
              >
                <button
                  type="button"
                  onClick={() => onNavigate('/space?folder=gallery')}
                  className="flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control-sm)] px-2 py-2 text-left transition-colors hover:bg-primary-soft/70"
                >
                  <div className="min-w-0">
                    <div className="truncate font-mono text-[12.5px] font-semibold text-foreground">
                      {del.name}
                    </div>
                    <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
                      {del.at} · {del.summary}
                    </div>
                  </div>
                  <MossTooltip content="已送达">
                    <span aria-label="已送达" className="inline-flex shrink-0 text-moss">
                      <RiCheckboxCircleFill className="size-4" aria-hidden="true" />
                    </span>
                  </MossTooltip>
                </button>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  )
}
