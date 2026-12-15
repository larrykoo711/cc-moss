import {
  RiKanbanView2,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
} from '@remixicon/react'
import { MetricSparkCard } from '../../components/larry-ui'
import type { OverviewResponse } from '../../lib/types'

export interface OverviewKpiRowProps {
  data: OverviewResponse
  stepUpSec: number | null
  livePendingCount?: number
  onNavigate: (href: string) => void
}

function resolveSlackPendingIconTone(
  slackEnabled: boolean | undefined,
  pendingCount: number,
): 'neutral' | 'amber' | 'moss' {
  if (slackEnabled === false) return 'neutral'
  if (pendingCount > 0) return 'amber'
  return 'moss'
}

function resolveSlackPendingBadge(
  slackEnabled: boolean | undefined,
  pendingCount: number,
  stepUpSec: number | null,
  fallbackBadge: string,
): string | undefined {
  if (slackEnabled === false && pendingCount === 0) return '未接入'
  if (pendingCount <= 0) return undefined
  if (stepUpSec !== null && stepUpSec > 0) return `${stepUpSec}s`
  return fallbackBadge
}

export function OverviewKpiRow({
  data,
  stepUpSec,
  livePendingCount,
  onNavigate,
}: Readonly<OverviewKpiRowProps>) {
  const effectivePendingCount = livePendingCount ?? data.kpis.slack_pending.value
  const pendingBadge = resolveSlackPendingBadge(
    data.slack_enabled,
    effectivePendingCount,
    stepUpSec,
    data.kpis.slack_pending.badge,
  )
  const pendingBadgeTone =
    data.slack_enabled === false && effectivePendingCount === 0 ? 'neutral' : 'amber'
  const memoryAlertBadge =
    data.kpis.memory_health.badge === '配额告警' ? '配额告警' : undefined

  return (
    <section
      aria-label="核心运行指标"
      className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4"
    >
      <MetricSparkCard
        label="在忙会话"
        icon={<RiTerminalBoxLine className="size-3.5" />}
        iconTone="moss"
        value={data.kpis.active_clones.value}
        spark={data.kpis.active_clones.spark}
        sparkMode="bar"
        sparkColor="var(--moss)"
        metaLeft={data.kpis.active_clones.meta_left}
        metaRight={data.kpis.active_clones.meta_right}
        onClick={() => onNavigate('/todos')}
      />

      <MetricSparkCard
        label="进行中任务"
        icon={<RiKanbanView2 className="size-3.5" />}
        iconTone="primary"
        value={data.kpis.todos_doing.value}
        spark={data.kpis.todos_doing.spark}
        sparkMode="bar"
        sparkColor="var(--primary)"
        metaLeft={data.kpis.todos_doing.meta_left}
        metaRight={data.kpis.todos_doing.meta_right}
        onClick={() => onNavigate('/todos')}
      />

      <MetricSparkCard
        label="Slack 待批"
        icon={<RiShieldCheckLine className="size-3.5" />}
        iconTone={resolveSlackPendingIconTone(data.slack_enabled, effectivePendingCount)}
        value={effectivePendingCount}
        badge={pendingBadge}
        badgeTone={pendingBadgeTone}
        badgeMono={data.slack_enabled !== false || effectivePendingCount > 0}
        alert={effectivePendingCount > 0}
        valueTone={effectivePendingCount > 0 ? 'amber' : 'default'}
        spark={data.kpis.slack_pending.spark}
        sparkMode="bar"
        sparkColor={data.slack_enabled === false ? 'var(--border-control)' : 'var(--amber)'}
        metaLeft={data.kpis.slack_pending.meta_left}
        metaRight={data.kpis.slack_pending.meta_right}
        onClick={() => onNavigate('/audit?view=slack_pending')}
      />

      <MetricSparkCard
        label="索引覆盖率"
        icon={<RiSparkling2Line className="size-3.5" />}
        iconTone="moss"
        value={`${data.kpis.memory_health.cache_hit_pct.toFixed(1)}%`}
        badge={memoryAlertBadge}
        badgeTone="amber"
        spark={data.kpis.memory_health.spark}
        sparkMode="area"
        sparkColor="var(--moss)"
        metaLeft={`MEMORY ${data.kpis.memory_health.memory_pct}%`}
        metaRight={`USER ${data.kpis.memory_health.user_pct}%`}
        onClick={() => onNavigate('/knowledge')}
      />
    </section>
  )
}
