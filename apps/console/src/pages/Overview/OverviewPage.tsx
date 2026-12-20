import { RiArrowRightUpLine, RiHeartPulseLine, RiNodeTree, RiShieldCheckLine } from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useCapabilities } from '../../components/CapabilitiesContext'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { QuotaHibernateStage } from '../../components/QuotaHibernateStage'
import { ConsoleErrorState, StatusPill, useDashboardRefresh } from '../../components/larry-ui'
import { activeAccount, isQuotaHibernating, tightestBucket } from '../../lib/agyQuota'
import { api } from '../../lib/api'
import { useMossEvents } from '../../lib/sse'
import type {
  AgyAccountsResponse,
  AgyQuotaRefreshResponse,
  IdentityInfo,
  MeshTopologyResponse,
  OverviewResponse,
  OverviewSignal,
  RuntimeWatchResponse,
} from '../../lib/types'
import { MossSignalMap } from './MossSignalMap'
import { OverviewActivityCharts } from './OverviewActivityCharts'
import { OverviewKpiRow, type OverviewOpsSummary } from './OverviewKpiRow'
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
  if (station.id === 'mesh' || station.target_hub === 'mesh') {
    return '/status?tab=mesh'
  }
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
  const caps = useCapabilities()

  const [heroRefreshSeq, setHeroRefreshSeq] = useState(0)
  const [opsSummary, setOpsSummary] = useState<OverviewOpsSummary>({
    mesh: null,
    watch: null,
    skillsCount: null,
    agy: null,
  })

  const loadOpsSummary = useCallback(async (signal?: AbortSignal) => {
    const [meshRes, watchRes, skillsRes, agyRes] = await Promise.allSettled([
      api.getMeshTopology(signal),
      api.getRuntimeWatch(signal),
      api.getSkills({ view: 'all' }, signal),
      api.getAgyAccounts(signal),
    ])
    if (signal?.aborted) return
    setOpsSummary((prev) => ({
      mesh: meshRes.status === 'fulfilled' ? (meshRes.value as MeshTopologyResponse) : prev.mesh,
      watch: watchRes.status === 'fulfilled' ? (watchRes.value as RuntimeWatchResponse) : prev.watch,
      skillsCount: skillsRes.status === 'fulfilled' ? skillsRes.value.counts.all : prev.skillsCount,
      agy: agyRes.status === 'fulfilled' ? (agyRes.value as AgyAccountsResponse | null) : prev.agy,
    }))
  }, [])

  useEffect(() => {
    if (caps.host_mode) return
    const controller = new AbortController()
    void loadOpsSummary(controller.signal)
    return () => controller.abort()
  }, [caps.host_mode, loadOpsSummary, heroRefreshSeq])

  const meshRefreshTimerRef = useRef<number | null>(null)
  useEffect(() => {
    return () => {
      if (meshRefreshTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(meshRefreshTimerRef.current)
        meshRefreshTimerRef.current = null
      }
    }
  }, [])

  useMossEvents((event) => {
    if (caps.host_mode || event.kind !== 'mesh' || typeof window === 'undefined') return
    if (meshRefreshTimerRef.current !== null) {
      window.clearTimeout(meshRefreshTimerRef.current)
    }
    meshRefreshTimerRef.current = window.setTimeout(() => {
      meshRefreshTimerRef.current = null
      void loadOpsSummary()
    }, 200)
  })

  const handleGlobalRefresh = useCallback(async () => {
    setHeroRefreshSeq((seq) => seq + 1)
    await Promise.all([
      Promise.resolve(onRefresh()),
      Promise.resolve(onRefreshIdentity?.()),
      caps.host_mode ? Promise.resolve() : loadOpsSummary(),
    ])
  }, [onRefresh, onRefreshIdentity, caps.host_mode, loadOpsSummary])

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
      <ConsoleErrorState
        variant="page"
        title="无法连接本地控制台后端"
        error={error}
        retrying={loading}
        onRetry={() => void handleGlobalRefresh()}
      />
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
        opsSummary={caps.host_mode ? undefined : opsSummary}
        onNavigate={onNavigate}
      />

      {caps.host_mode ? (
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
      ) : (
        <section
          aria-label="实例快捷入口"
          data-slot="overview-ops-shortcuts"
          className="grid grid-cols-1 gap-4 lg:grid-cols-2"
        >
          {/* Direct Card 1: P2P Mesh Topology (/status?tab=mesh) */}
          <button
            type="button"
            data-slot="overview-ops-mesh-card"
            onClick={() => onNavigate('/status?tab=mesh')}
            className="group flex w-full cursor-pointer flex-col justify-between gap-4 rounded-2xl border border-border bg-card p-5 text-left shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform] duration-150 ease-out hover:border-border-control hover:shadow-[var(--shadow-hover)] enabled:active:scale-[0.99] motion-reduce:active:scale-100"
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex min-w-0 items-center gap-2.5">
                <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-xl border border-indigo-border/60 bg-indigo-soft text-indigo-ink">
                  <RiNodeTree className="size-4.5" aria-hidden="true" />
                </span>
                <div className="min-w-0">
                  <div className="text-[14px] font-semibold text-foreground">P2P 设备互联</div>
                  <div className="mt-0.5 text-xs text-muted-foreground">
                    {opsSummary.mesh && (opsSummary.mesh.role === 'router' || opsSummary.mesh.peers.length > 0)
                      ? `${opsSummary.mesh.stats.zone_count} 个隔离分区 · ${opsSummary.mesh.stats.connected_count}/${opsSummary.mesh.stats.peer_count} 台在线`
                      : '查看多机私网拓扑与节点连通状态'}
                  </div>
                </div>
              </div>
              <RiArrowRightUpLine
                className="size-4 shrink-0 text-muted-foreground transition-colors group-hover:text-foreground"
                aria-hidden="true"
              />
            </div>

            <div className="flex flex-wrap items-center gap-2 border-t border-border/65 pt-3 text-xs">
              <StatusPill tone={caps.mesh_role === 'router' ? 'indigo' : 'moss'} size="xs" dot>
                {caps.mesh_role === 'router' ? '常驻中枢' : '边缘节点'}
              </StatusPill>
              {(opsSummary.mesh?.zones ?? []).slice(0, 3).map((zone) => {
                const zonePeers = (opsSummary.mesh?.peers ?? []).filter((p) => p.zone === zone.name)
                const zoneConnected = zonePeers.filter((p) => p.state === 'ws_connected').length
                return (
                  <span
                    key={zone.name}
                    className="inline-flex items-center gap-1 rounded-full border border-border bg-surface-stage px-2 py-0.5 font-mono text-xs text-muted-foreground tabular-nums"
                  >
                    <span>{zone.name}</span>
                    <span className="text-foreground">
                      {zoneConnected}/{zonePeers.length}
                    </span>
                  </span>
                )
              })}
              {!(opsSummary.mesh && (opsSummary.mesh.role === 'router' || opsSummary.mesh.peers.length > 0)) && (
                <span className="text-xs text-muted-foreground">暂未接入对端节点</span>
              )}
            </div>
          </button>

          {/* Direct Card 2: Runtime Watch & Quota (/status?tab=watch) */}
          <button
            type="button"
            data-slot="overview-ops-watch-card"
            onClick={() => onNavigate('/status?tab=watch')}
            className="group flex w-full cursor-pointer flex-col justify-between gap-4 rounded-2xl border border-border bg-card p-5 text-left shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform] duration-150 ease-out hover:border-border-control hover:shadow-[var(--shadow-hover)] enabled:active:scale-[0.99] motion-reduce:active:scale-100"
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex min-w-0 items-center gap-2.5">
                <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-xl border border-moss-border/60 bg-moss-soft text-moss-ink">
                  <RiHeartPulseLine className="size-4.5" aria-hidden="true" />
                </span>
                <div className="min-w-0">
                  <div className="text-[14px] font-semibold text-foreground">运行时体检与额度</div>
                  <div className="mt-0.5 text-xs text-muted-foreground">
                    {opsSummary.watch
                      ? `运行时 ${opsSummary.watch.runtimes.filter((r) => r.installed).length}/${opsSummary.watch.runtimes.length} 就绪 · 磁盘可用 ${opsSummary.watch.disk.avail_gib.toFixed(1)}G`
                      : '查看本机运行时版本、环境健康与 agy 额度'}
                  </div>
                </div>
              </div>
              <RiArrowRightUpLine
                className="size-4 shrink-0 text-muted-foreground transition-colors group-hover:text-foreground"
                aria-hidden="true"
              />
            </div>

            <div className="flex flex-wrap items-center gap-2 border-t border-border/65 pt-3 text-xs">
              <StatusPill
                tone={(opsSummary.watch?.alert_count ?? 0) > 0 ? 'amber' : 'moss'}
                size="xs"
                dot
              >
                {(opsSummary.watch?.alert_count ?? 0) > 0
                  ? `${opsSummary.watch!.alert_count} 项待关注`
                  : '体检全部正常'}
              </StatusPill>
              {(() => {
                const current = activeAccount(opsSummary.agy)
                const tight = tightestBucket(current)
                if (!caps.agy_installed) return null
                if (!current || !tight) {
                  return (
                    <span className="inline-flex items-center gap-1 text-xs text-muted-foreground">
                      <RiShieldCheckLine className="size-3.5 text-subtle" aria-hidden="true" />
                      <span>等待额度采集</span>
                    </span>
                  )
                }
                return (
                  <span className="inline-flex items-center gap-1.5 rounded-full border border-border bg-surface-stage px-2 py-0.5 font-mono text-xs text-muted-foreground tabular-nums">
                    <span>{current.email_masked}</span>
                    <span className="font-semibold text-foreground">{tight.percent}%</span>
                  </span>
                )
              })()}
            </div>
          </button>
        </section>
      )}
    </div>
  )
}
