import { RiRefreshLine } from '@remixicon/react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { useDashboardRefresh } from '../../components/larry-ui'
import { api } from '../../lib/api'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type {
  AuditRow,
  IdentityInfo,
  OverviewRecentAudit,
  OverviewResponse,
  OverviewSignal,
} from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { AuditDetailSheet, planeDisplayLabel } from '../Audit/AuditDetailSheet'
import { MossSignalMap } from './MossSignalMap'
import { OverviewActivityCharts } from './OverviewActivityCharts'
import { OverviewKpiRow } from './OverviewKpiRow'
import { OverviewProfileHero } from './OverviewProfileHero'
import { OverviewRightRail } from './OverviewRightRail'
import { OverviewStationSheet } from './OverviewStationSheet'

export interface OverviewPageProps {
  data: OverviewResponse | null
  loading: boolean
  error: string | null
  botName?: string
  identity?: IdentityInfo | null
  stepUpSec: number | null
  livePendingCount?: number
  onRefresh: () => void | Promise<unknown>
  onRefreshIdentity?: (signal?: AbortSignal) => Promise<void> | void
  onNavigate: (href: string) => void
}

const AUDIT_ROW_CACHE_TTL_MS = 60_000
const AUDIT_ROW_CACHE_MAX_ENTRIES = 50

function resolveOptimisticSeverity(result: string): 'high' | 'warn' | 'info' {
  if (result === 'denied') return 'high'
  if (result === 'slack_pending') return 'warn'
  return 'info'
}

function buildOptimisticAuditRow(item: OverviewRecentAudit): AuditRow {
  return {
    id: item.id,
    at: item.at,
    actor: planeDisplayLabel(item.plane),
    actor_type: '',
    plane: item.plane,
    severity: resolveOptimisticSeverity(item.result),
    category: 'security',
    category_label: '安全动态',
    action: item.title,
    target: '—',
    result: item.result,
    result_label: item.result_label,
    channel: planeDisplayLabel(item.plane),
    slot: '—',
    explanation: '正在加载完整审计上下文…',
    kv: [],
    raw: { id: item.id, at: item.at, plane: item.plane, title: item.title, result: item.result },
  }
}

export function OverviewPage({
  data,
  loading,
  error,
  botName = 'Moss',
  identity = null,
  stepUpSec,
  livePendingCount,
  onRefresh,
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

  const [selectedStation, setSelectedStation] = useState<OverviewSignal | null>(null)
  const [selectedAuditRow, setSelectedAuditRow] = useState<AuditRow | null>(null)
  const auditRowCacheRef = useRef<Map<string, { row: AuditRow; fetchedAt: number }>>(new Map())
  const auditFetchAbortRef = useRef<AbortController | null>(null)
  const diagnoseCooldown = useActionCooldown(
    `overview-diagnose:${selectedStation?.id ?? 'none'}`,
    45,
  )

  useEffect(() => {
    return () => {
      auditFetchAbortRef.current?.abort()
    }
  }, [])

  const handleOpenAuditInline = useCallback((item: OverviewRecentAudit) => {
    const cache = auditRowCacheRef.current
    const cached = cache.get(item.id)
    const now = Date.now()
    if (cached) {
      if (now - cached.fetchedAt <= AUDIT_ROW_CACHE_TTL_MS) {
        cache.delete(item.id)
        cache.set(item.id, cached)
        setSelectedAuditRow(cached.row)
        return
      }
      cache.delete(item.id)
    }
    setSelectedAuditRow(buildOptimisticAuditRow(item))
    auditFetchAbortRef.current?.abort()
    const ctrl = new AbortController()
    auditFetchAbortRef.current = ctrl
    void api
      .getAuditById(item.id, ctrl.signal)
      .then((full) => {
        if (ctrl.signal.aborted || !full) return
        const fetchedAt = Date.now()
        for (const [key, entry] of cache) {
          if (fetchedAt - entry.fetchedAt > AUDIT_ROW_CACHE_TTL_MS) {
            cache.delete(key)
          }
        }
        cache.delete(item.id)
        while (cache.size >= AUDIT_ROW_CACHE_MAX_ENTRIES) {
          const oldestKey = cache.keys().next().value
          if (oldestKey === undefined) break
          cache.delete(oldestKey)
        }
        cache.set(item.id, { row: full, fetchedAt })
        setSelectedAuditRow((curr) => (curr && curr.id === item.id ? full : curr))
      })
      .catch(() => {
        // Keep optimistic summary row if full fetch is unavailable.
      })
  }, [])

  const handleDiagnoseStation = useCallback(
    async (station: OverviewSignal) => {
      try {
        const res = await api.dispatchOverviewDiagnose(station.id, station.name)
        diagnoseCooldown.trigger()
        const targetBot = res.bot_name || botName
        notify.success(`已请 ${targetBot} 为「${station.name}」体检`, {
          description: '正在安全查看近期状态与记录，排查建议稍后会同步给你。',
        })
      } catch (err) {
        if (isNetworkFrozenError(err)) return
        notify.error('暂时没能发起体检', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
        throw err
      }
    },
    [botName, diagnoseCooldown],
  )

  if (error && !data) {
    return (
      <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-6 text-sm text-crimson-ink">
        <div className="font-semibold">无法连接本地控制台后端</div>
        <p className="mt-1.5 text-xs opacity-90">{error}</p>
        <button
          type="button"
          onClick={onRefresh}
          className="mt-4 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-crimson-border bg-card px-3 py-1.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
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
        <div className="larry-shimmer h-[82px] rounded-[var(--r-panel)]" />
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-28 rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-3">
          <div className="larry-shimmer h-80 rounded-[var(--r-card)] xl:col-span-2" />
          <div className="larry-shimmer h-80 rounded-[var(--r-card)]" />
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

      <OverviewKpiRow
        data={data}
        stepUpSec={stepUpSec}
        livePendingCount={livePendingCount}
        onNavigate={onNavigate}
      />

      <section className="grid grid-cols-1 items-start gap-4 xl:grid-cols-3">
        <div className="space-y-4 xl:col-span-2">
          <MossSignalMap
            signals={data.signals}
            hubs={data.hubs}
            onSelectStation={setSelectedStation}
            onNavigateHub={(hub) => onNavigate(hub === 'tasks' ? '/todos' : '/audit')}
          />

          <OverviewActivityCharts trend7d={data.trend_7d} rhythm24h={data.rhythm_24h} />
        </div>

        <OverviewRightRail
          data={data}
          onSelectStation={setSelectedStation}
          onOpenAuditInline={handleOpenAuditInline}
          onNavigate={onNavigate}
        />
      </section>

      <OverviewStationSheet
        botName={botName}
        station={selectedStation}
        clones={data.clones}
        recentAudit={data.recent_audit}
        diagnoseCooldownActive={diagnoseCooldown.active}
        diagnoseCooldownSec={diagnoseCooldown.remainingSec}
        onClose={() => setSelectedStation(null)}
        onDiagnose={handleDiagnoseStation}
        onOpenAudit={handleOpenAuditInline}
        onNavigate={onNavigate}
      />

      <AuditDetailSheet
        botName={botName}
        row={selectedAuditRow}
        open={selectedAuditRow !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedAuditRow(null)
        }}
        liveRemainingSec={selectedAuditRow?.result === 'slack_pending' ? stepUpSec : undefined}
        onOpenFullAudit={() => {
          const targetId = selectedAuditRow?.id
          setSelectedAuditRow(null)
          onNavigate(targetId ? `/audit?id=${encodeURIComponent(targetId)}` : '/audit')
        }}
      />
    </div>
  )
}
