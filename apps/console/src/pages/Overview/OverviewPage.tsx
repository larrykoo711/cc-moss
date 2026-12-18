import { RiRefreshLine } from '@remixicon/react'
import { useCallback, useMemo, useState } from 'react'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { QuotaHibernateStage } from '../../components/QuotaHibernateStage'
import { useDashboardRefresh } from '../../components/larry-ui'
import { isQuotaHibernating } from '../../lib/agyQuota'
import type {
  AgyQuotaRefreshResponse,
  IdentityInfo,
  OverviewResponse,
  OverviewSignal,
} from '../../lib/types'
import { MossSignalMap } from './MossSignalMap'
import { OverviewActivityCharts } from './OverviewActivityCharts'
import { OverviewKpiRow } from './OverviewKpiRow'
import { OverviewProfileHero } from './OverviewProfileHero'
import { OverviewRightRail } from './OverviewRightRail'

export interface OverviewPageProps {
  data: OverviewResponse | null
  loading: boolean
  error: string | null
  botName?: string
  identity?: IdentityInfo | null
  stepUpSec: number | null
  livePendingCount?: number
  quotaRefreshing?: boolean
  onRefresh: () => void | Promise<unknown>
  onRefreshQuota?: () => Promise<AgyQuotaRefreshResponse | void>
  onRefreshIdentity?: (signal?: AbortSignal) => Promise<void> | void
  onNavigate: (href: string) => void
}

function resolveStationRoute(station: OverviewSignal): string {
  if (station.id === 'plane-b' || station.id === 'patrol' || station.id === 'audit') {
    return '/status?tab=audit'
  }
  if (station.id === 'slack' || station.id === 'plane-a' || station.id === 'plane-c') {
    return '/team'
  }
  return station.target_hub === 'tasks' ? '/work?tab=todos' : '/status?tab=audit'
}

export function OverviewPage({
  data,
  loading,
  error,
  botName = 'Moss',
  identity = null,
  stepUpSec,
  livePendingCount,
  quotaRefreshing = false,
  onRefresh,
  onRefreshQuota,
  onRefreshIdentity,
  onNavigate,
}: Readonly<OverviewPageProps>) {
  usePageChrome({ layoutMode: 'scroll', contentMaxWidth: 'full', contentPadding: 'comfortable' })

  const [heroRefreshSeq, setHeroRefreshSeq] = useState(0)
  const handleGlobalRefresh = useCallback(async () => {
    setHeroRefreshSeq((seq) => seq + 1)
    await Promise.all([Promise.resolve(onRefresh()), Promise.resolve(onRefreshIdentity?.())])
  }, [onRefresh, onRefreshIdentity])

  useDashboardRefresh(handleGlobalRefresh, { mode: 'auto', label: '刷新运行概览' })

  const handleSelectStation = useCallback(
    (station: OverviewSignal) => {
      onNavigate(resolveStationRoute(station))
    },
    [onNavigate],
  )

  const passRatePct = useMemo(() => {
    if (!data) return undefined
    let passed = 0
    let blocked = 0
    for (const pt of data.trend_7d) {
      passed += pt.done + pt.channel
      blocked += pt.blocked
    }
    return passed + blocked > 0 ? Math.round((passed / (passed + blocked)) * 100) : 100
  }, [data])

  if (error && !data) {
    return (
      <div className="rounded-2xl border border-crimson-border bg-crimson-soft p-6 text-sm text-crimson-ink">
        <div className="font-semibold">无法连接本地控制台后端</div>
        <p className="mt-1.5 text-xs opacity-90">{error}</p>
        <button
          type="button"
          onClick={onRefresh}
          className="mt-4 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-card px-3 py-1.5 text-xs font-semibold text-crimson-ink transition-colors duration-200 hover:bg-crimson-soft"
        >
          <RiRefreshLine className="size-3.5" aria-hidden="true" />
          <span>重新加载</span>
        </button>
      </div>
    )
  }

  if (loading && !data) {
    return (
      <div className="space-y-4">
        <div className="larry-shimmer h-[84px] rounded-2xl" />
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[112px] rounded-2xl" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="space-y-4 xl:col-span-8">
            <div className="larry-shimmer h-[304px] rounded-2xl" />
            <div className="larry-shimmer h-[324px] rounded-2xl" />
          </div>
          <div className="space-y-4 xl:col-span-4">
            <div className="larry-shimmer h-[228px] rounded-2xl" />
            <div className="larry-shimmer h-[244px] rounded-2xl" />
          </div>
        </div>
      </div>
    )
  }

  if (!data) return null

  return (
    <div className="space-y-4">
      <OverviewProfileHero
        botName={botName}
        identity={identity}
        refreshSeq={heroRefreshSeq}
        onRefreshIdentity={onRefreshIdentity}
        onNavigate={onNavigate}
      />

      {isQuotaHibernating(data.quota_hibernation) && onRefreshQuota && (
        <QuotaHibernateStage
          hibernation={data.quota_hibernation!}
          variant="hero"
          botName={botName}
          refreshing={quotaRefreshing}
          onRefreshQuota={onRefreshQuota}
          onNavigate={onNavigate}
        />
      )}

      <OverviewKpiRow
        data={data}
        stepUpSec={stepUpSec}
        livePendingCount={livePendingCount}
        onNavigate={onNavigate}
      />

      <section className="grid grid-cols-1 items-start gap-4 xl:grid-cols-12">
        <div className="space-y-4 xl:col-span-8">
          <MossSignalMap
            signals={data.signals}
            hubs={data.hubs}
            passRatePct={passRatePct}
            onSelectStation={handleSelectStation}
            onNavigateHub={(hub) =>
              onNavigate(hub === 'tasks' ? '/work?tab=todos' : '/status?tab=audit')
            }
          />

          <OverviewActivityCharts trend7d={data.trend_7d} rhythm24h={data.rhythm_24h} />
        </div>

        <div className="xl:col-span-4">
          <OverviewRightRail data={data} onNavigate={onNavigate} />
        </div>
      </section>
    </div>
  )
}
