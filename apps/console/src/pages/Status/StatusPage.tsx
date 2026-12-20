import { RiLinksLine, RiRadarLine, RiShieldCheckLine, RiSparkling2Line } from '@remixicon/react'
import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from 'react'
import { useCapabilities } from '../../components/CapabilitiesContext'
import { AdaptiveTabSwitch, SwapStage, type AdaptiveTabItem } from '../../components/larry-ui'
import type { AgyQuotaRefreshResponse, AuditViewFilter } from '../../lib/types'
import { AuditPage } from '../Audit/AuditPage'
import { SkillsPage } from '../Skills/SkillsPage'
import { WatchPage } from '../Watch/WatchPage'

const MeshTopologyCanvas = lazy(() =>
  import('../Mesh/MeshTopologyCanvas').then((m) => ({ default: m.MeshTopologyCanvas })),
)

export type StatusTab = 'watch' | 'mesh' | 'skills' | 'audit'

function MeshTopologyCanvasSkeleton() {
  return (
    <div
      aria-busy="true"
      aria-label="设备互联拓扑加载中"
      className="relative flex min-h-0 flex-1 overflow-hidden rounded-[var(--r-panel)] border border-border bg-card"
    >
      <div className="larry-shimmer size-full opacity-55" />
      <div className="larry-shimmer absolute top-3 left-3 h-8 w-56 rounded-full" />
    </div>
  )
}

export interface StatusPageProps {
  botName?: string
  initialTab?: StatusTab
  auditInitialView?: AuditViewFilter
  watchAlertCount?: number
  slackPendingCount?: number
  refreshSeq?: number
  quotaRefreshing?: boolean
  onRefreshQuota?: () => Promise<AgyQuotaRefreshResponse | void>
  onTabChange?: (tab: StatusTab) => void
  onAlertCountChange?: (count: number) => void
  onSkillsCountChange?: (total: number) => void
}

export function StatusPage({
  botName = 'Moss',
  initialTab,
  auditInitialView,
  watchAlertCount = 0,
  slackPendingCount = 0,
  refreshSeq = 0,
  quotaRefreshing = false,
  onRefreshQuota,
  onTabChange,
  onAlertCountChange,
  onSkillsCountChange,
}: Readonly<StatusPageProps>) {
  const caps = useCapabilities()
  const [tab, setTab] = useState<StatusTab>(initialTab ?? 'watch')

  useEffect(() => {
    if (initialTab !== undefined) {
      setTab(initialTab)
    }
  }, [initialTab])

  const handleTabChange = useCallback(
    (next: StatusTab) => {
      setTab(next)
      onTabChange?.(next)
    },
    [onTabChange],
  )

  const tabs: readonly AdaptiveTabItem<StatusTab>[] = useMemo(
    () => [
      {
        value: 'watch',
        label: '体检',
        count: watchAlertCount > 0 ? watchAlertCount : undefined,
        icon: RiRadarLine,
      },
      {
        value: 'mesh',
        label: '互联',
        icon: RiLinksLine,
      },
      {
        value: 'skills',
        label: '技能',
        icon: RiSparkling2Line,
      },
      {
        value: 'audit',
        label: '安全',
        count: caps.slack_enabled && slackPendingCount > 0 ? slackPendingCount : undefined,
        icon: RiShieldCheckLine,
      },
    ],
    [watchAlertCount, slackPendingCount, caps.slack_enabled],
  )

  const statusHeaderCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="状态视图切换"
        items={tabs}
        value={tab}
        onChange={handleTabChange}
      />
    ),
    [tabs, tab, handleTabChange],
  )

  return (
    <SwapStage
      activeKey={tab}
      slot="status-tab-stage"
      className={tab === 'watch' ? undefined : 'flex min-h-0 min-w-0 flex-1 flex-col'}
    >
      {tab === 'watch' && (
        <WatchPage
          botName={botName}
          headerCenter={statusHeaderCenter}
          quotaRefreshing={quotaRefreshing}
          onRefreshQuota={onRefreshQuota}
          onAlertCountChange={onAlertCountChange}
        />
      )}
      {tab === 'mesh' && (
        <Suspense fallback={<MeshTopologyCanvasSkeleton />}>
          <MeshTopologyCanvas headerCenter={statusHeaderCenter} refreshSeq={refreshSeq} />
        </Suspense>
      )}
      {tab === 'skills' && (
        <SkillsPage
          headerCenter={statusHeaderCenter}
          onSkillsCountChange={onSkillsCountChange}
        />
      )}
      {tab === 'audit' && (
        <AuditPage
          headerCenter={statusHeaderCenter}
          initialView={auditInitialView}
          refreshSeq={refreshSeq}
        />
      )}
    </SwapStage>
  )
}
