import {
  RiAlertLine,
  RiArrowRightSLine,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiPauseCircleLine,
  RiPulseLine,
  RiShieldCheckLine,
  RiStethoscopeLine,
} from '@remixicon/react'
import { AgentIcon } from '../../components/AgentIcon'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { DetailSheet, MossTooltip, PopConfirm, StatusPill } from '../../components/larry-ui'
import { cn } from '../../lib/cn'
import type {
  OverviewClone,
  OverviewRecentAudit,
  OverviewSignal,
  SignalHealth,
} from '../../lib/types'
import { planeDisplayLabel } from '../Audit/AuditDetailSheet'
import { AuditStatusGlyph, CloneStatusGlyph } from './OverviewRightRail'

function healthBannerMeta(health: SignalHealth): {
  title: string
  tone: 'moss' | 'amber' | 'crimson' | 'neutral'
  boxClass: string
  iconClass: string
} {
  if (health === 'err') {
    return {
      title: '节点运行异常',
      tone: 'crimson',
      boxClass: 'border-crimson-border bg-crimson-soft text-crimson-ink',
      iconClass: 'text-crimson',
    }
  }
  if (health === 'warn') {
    return {
      title: '节点待关注',
      tone: 'amber',
      boxClass: 'border-amber-border bg-amber-soft text-amber-ink',
      iconClass: 'text-amber',
    }
  }
  if (health === 'off') {
    return {
      title: '节点未启用',
      tone: 'neutral',
      boxClass: 'border-border bg-surface-stage text-muted-foreground',
      iconClass: 'text-subtle',
    }
  }
  return {
    title: '节点在线健康',
    tone: 'moss',
    boxClass: 'border-moss-border bg-moss-soft text-moss-ink',
    iconClass: 'text-moss',
  }
}

function HealthToneIcon({
  health,
  className,
}: Readonly<{ health: SignalHealth; className?: string }>) {
  if (health === 'err') return <RiCloseCircleFill className={className} aria-hidden="true" />
  if (health === 'warn') return <RiAlertLine className={className} aria-hidden="true" />
  if (health === 'off') return <RiPauseCircleLine className={className} aria-hidden="true" />
  return <RiCheckboxCircleFill className={className} aria-hidden="true" />
}

function matchStationClones(
  station: OverviewSignal,
  clones: readonly OverviewClone[],
): OverviewClone[] {
  if (station.id === 'plane-b') {
    return clones.filter((c) => c.agent === 'channel' || c.status === 'warm_pool')
  }
  if (station.id === 'plane-c') {
    return clones.filter((c) => c.agent !== 'channel' && c.status !== 'warm_pool')
  }
  return []
}

function matchStationAudits(
  station: OverviewSignal,
  audits: readonly OverviewRecentAudit[],
): OverviewRecentAudit[] {
  const id = station.id.toLowerCase()
  const filtered = audits.filter((item) => {
    const plane = item.plane.toLowerCase()
    if (id === 'slack') {
      return item.result === 'slack_pending' || plane.includes('slack') || plane.includes('a')
    }
    if (id === 'plane-a') return plane.includes('a') || item.result === 'slack_pending'
    if (id === 'patrol') return plane.includes('patrol') || plane.includes('daemon')
    if (id === 'audit') return true
    return plane.includes(id)
  })
  return (filtered.length > 0 ? filtered : audits).slice(0, 4)
}

export interface OverviewStationSheetProps {
  botName?: string
  station: OverviewSignal | null
  clones: readonly OverviewClone[]
  recentAudit: readonly OverviewRecentAudit[]
  diagnoseCooldownActive: boolean
  diagnoseCooldownSec: number
  onClose: () => void
  onDiagnose: (station: OverviewSignal) => Promise<void>
  onOpenAudit: (item: OverviewRecentAudit) => void
  onNavigate: (href: string) => void
}

export function OverviewStationSheet({
  botName = '分身',
  station,
  clones,
  recentAudit,
  diagnoseCooldownActive,
  diagnoseCooldownSec,
  onClose,
  onDiagnose,
  onOpenAudit,
  onNavigate,
}: Readonly<OverviewStationSheetProps>) {
  const { isFrozen, freezeTooltip } = useNetworkFreeze()
  const stationBanner = station ? healthBannerMeta(station.health) : null
  const stationIsAlert =
    station !== null && (station.health === 'warn' || station.health === 'err')
  const stationIsPlaneClones =
    station !== null && (station.id === 'plane-b' || station.id === 'plane-c')
  const stationClones =
    station && stationIsPlaneClones ? matchStationClones(station, clones) : []
  const stationAudits =
    station && !stationIsPlaneClones ? matchStationAudits(station, recentAudit) : []

  return (
    <DetailSheet
      open={station !== null}
      onOpenChange={(open) => {
        if (!open) onClose()
      }}
      title={station?.name ?? ''}
      description={station ? `最近心跳：${station.time}` : undefined}
      badges={
        station &&
        stationBanner && (
          <>
            <StatusPill tone={stationBanner.tone} dot>
              {stationBanner.title}
            </StatusPill>
            {station.badge && (
              <StatusPill tone={station.health === 'err' ? 'crimson' : 'amber'}>
                {station.badge}
              </StatusPill>
            )}
          </>
        )
      }
      footer={
        station && (
          <>
            <PopConfirm
              mask
              align="start"
              side="top"
              title={`请 ${botName} 帮「${station.name}」做个体检？`}
              description="只做安全查看，汇总这台节点近期的状态、异常记录与会话情况，并整理排查建议。"
              confirmLabel="开始体检"
              confirmingLabel="通知中…"
              onConfirm={() => onDiagnose(station)}
              trigger={
                <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                  <span className="inline-flex">
                    <button
                      type="button"
                      data-slot="station-diagnose-btn"
                      disabled={diagnoseCooldownActive || isFrozen}
                      className={cn(
                        'inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] px-3.5 text-xs font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-55',
                        stationIsAlert
                          ? 'bg-primary text-primary-foreground shadow-[var(--shadow-sm)] hover:bg-primary-hover'
                          : 'border border-border bg-card text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                      )}
                    >
                      <RiStethoscopeLine className="size-3.5" aria-hidden="true" />
                      <span className="font-mono tabular-nums">
                        {diagnoseCooldownActive
                          ? `体检中 · ${diagnoseCooldownSec}s`
                          : '体检诊断'}
                      </span>
                    </button>
                  </span>
                </MossTooltip>
              }
            />

            <button
              type="button"
              onClick={() => {
                const target = station.target_hub === 'audit' ? '/audit' : '/todos'
                onClose()
                onNavigate(target)
              }}
              className={cn(
                'inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] px-3.5 text-xs font-semibold transition-colors',
                stationIsAlert
                  ? 'border border-border bg-card text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink'
                  : 'bg-primary text-primary-foreground hover:bg-primary-hover',
              )}
            >
              <span>{station.target_hub === 'audit' ? '前往安全审计' : '前往任务看板'}</span>
              <RiArrowRightSLine className="size-4" aria-hidden="true" />
            </button>

            <button
              type="button"
              onClick={onClose}
              className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] px-3 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
            >
              关闭
            </button>
          </>
        )
      }
    >
      {station && stationBanner && (
        <div className="space-y-4">
          <div
            data-slot="station-health-banner"
            className={cn('rounded-[var(--r-card)] border p-4', stationBanner.boxClass)}
          >
            <div className="flex items-start gap-3">
              <span className="mt-0.5 inline-flex size-8 shrink-0 items-center justify-center rounded-[var(--r-control)] bg-card/85 shadow-2xs">
                <HealthToneIcon
                  health={station.health}
                  className={cn('size-4.5', stationBanner.iconClass)}
                />
              </span>
              <div className="min-w-0 flex-1 space-y-1">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-[13px] font-semibold">{stationBanner.title}</span>
                  <span className="inline-flex items-center gap-1 font-mono text-[11px] opacity-85 tabular-nums">
                    <RiPulseLine className="size-3" aria-hidden="true" />
                    <span>{station.time}</span>
                  </span>
                </div>
                <p className="m-0 text-xs leading-relaxed opacity-95">{station.summary}</p>
              </div>
            </div>
          </div>

          <div
            data-slot="station-meta-strip"
            className="flex flex-wrap items-center gap-2 rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5"
          >
            <span className="inline-flex items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2 py-0.5 font-mono text-[11px] text-foreground">
              <span className="text-muted-foreground">ID</span>
              <span>{station.id}</span>
            </span>
            <StatusPill tone={station.target_hub === 'audit' ? 'indigo' : 'primary'} size="xs">
              <span>汇入：{station.target_hub === 'audit' ? '安全审计（只读）' : '任务与成品'}</span>
            </StatusPill>
            <StatusPill tone="moss" size="xs">
              <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
              <span>敏感操作在 Slack 确认</span>
            </StatusPill>
          </div>

          {stationIsPlaneClones ? (
            <section className="space-y-2">
              <div className="flex items-center justify-between text-xs">
                <span className="font-semibold text-foreground">关联活跃会话</span>
                <StatusPill tone="neutral" size="xs" mono>
                  {stationClones.length} 个
                </StatusPill>
              </div>
              {stationClones.length === 0 ? (
                <div className="rounded-[var(--r-control)] border border-dashed border-border bg-surface-stage/60 px-3.5 py-4 text-center text-xs text-muted-foreground">
                  该平面当前无活跃会话，处于空闲待命状态。
                </div>
              ) : (
                <div className="space-y-2">
                  {stationClones.map((clone) => (
                    <div
                      key={clone.slot}
                      className="flex items-center justify-between gap-2.5 rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5"
                    >
                      <div className="flex min-w-0 items-center gap-2.5">
                        <AgentIcon agent={clone.agent} size="sm" />
                        <div className="min-w-0">
                          <div className="truncate font-mono text-xs font-semibold text-foreground">
                            {clone.slot}
                          </div>
                          <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
                            {clone.subtitle}
                          </div>
                        </div>
                      </div>
                      <CloneStatusGlyph status={clone.status} label={clone.status_label} />
                    </div>
                  ))}
                </div>
              )}
            </section>
          ) : (
            <section className="space-y-2">
              <div className="flex items-center justify-between text-xs">
                <span className="font-semibold text-foreground">近期关联动态</span>
                <StatusPill tone="neutral" size="xs" mono>
                  {stationAudits.length} 条
                </StatusPill>
              </div>
              {stationAudits.length === 0 ? (
                <div className="rounded-[var(--r-control)] border border-dashed border-border bg-surface-stage/60 px-3.5 py-4 text-center text-xs text-muted-foreground">
                  暂无关联的近期审计与巡检事件。
                </div>
              ) : (
                <div className="divide-y divide-border overflow-hidden rounded-[var(--r-control)] border border-border bg-card">
                  {stationAudits.map((item) => (
                    <button
                      key={item.id}
                      type="button"
                      onClick={() => {
                        onClose()
                        onOpenAudit(item)
                      }}
                      className="flex w-full cursor-pointer items-center justify-between gap-2.5 px-3 py-2.5 text-left transition-colors hover:bg-primary-soft/60"
                    >
                      <div className="min-w-0">
                        <div className="truncate text-xs font-semibold text-foreground">
                          {item.title}
                        </div>
                        <div className="mt-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
                          {item.at} · {planeDisplayLabel(item.plane)}
                        </div>
                      </div>
                      <AuditStatusGlyph result={item.result} label={item.result_label} />
                    </button>
                  ))}
                </div>
              )}
            </section>
          )}
        </div>
      )}
    </DetailSheet>
  )
}
