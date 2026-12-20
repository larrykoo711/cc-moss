import {
  RiBarChartBoxLine,
  RiChatPrivateLine,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiCloseLine,
  RiComputerLine,
  RiDownloadLine,
  RiErrorWarningFill,
  RiFilter3Line,
  RiFolder3Line,
  RiLock2Fill,
  RiPulseLine,
  RiRefreshLine,
  RiSendPlane2Line,
  RiShieldCheckLine,
  RiShieldFlashFill,
  RiSlackLine,
  RiSparkling2Line,
  RiStackLine,
  RiTableLine,
  RiTerminalBoxLine,
  RiTimeFill,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useCapabilities } from '../../components/CapabilitiesContext'
import { usePageChrome } from '../../components/HeaderSlotContext'
import { usePageSearch, type PageSearchItem } from '../../components/PageSearchContext'
import {
  AdaptiveTabSwitch,
  ConsoleErrorState,
  createMossTableColumns,
  DataTable,
  FacetedFilter,
  formatConsoleError,
  MossTooltip,
  StatusPill,
  SwapStage,
  useDashboardRefresh,
  type AdaptiveTabItem,
  type FacetedFilterOption,
  type GateBarTone,
  type StatusPillTone,
} from '../../components/larry-ui'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../../larry-ui/hooks/use-focus-recovery'
import { api, isDemoMode } from '../../lib/api'
import {
  AUDIT_PAGE_SIZE,
  auditRecordsCacheKey,
  isAuditBoardRange,
  isAuditPlaneFilter,
  isAuditResultFilter,
  isAuditSearchScope,
  isAuditSubView,
  isAuditViewFilter,
  readCachedAuditRecords,
  writeCachedAuditRecords,
  type AuditBoardRange,
  type AuditPlaneFilter,
  type AuditResultFilter,
  type AuditSearchScope,
  type AuditSubView,
} from '../../lib/auditPrefetch'
import { formatShortTimestamp } from '../../lib/format'
import { notify } from '../../lib/notify'
import { useMossEvents } from '../../lib/sse'
import type { AuditResponse, AuditRow, AuditViewFilter } from '../../lib/types'
import { usePersistedState } from '../../lib/usePersistedState'
import { AuditBoard, planeDisplayLabel, type AuditDrillOptions } from './AuditBoard'

export interface AuditPageProps {
  headerCenter?: ReactNode
  initialView?: AuditViewFilter
  refreshSeq?: number
}

const PAGE_SIZE = AUDIT_PAGE_SIZE

/** Sub-view tab order: overview board first, read-only audit records second. */
const SUB_VIEW_TABS: readonly AdaptiveTabItem<AuditSubView>[] = [
  {
    value: 'board',
    label: '审计总览',
    icon: RiBarChartBoxLine,
  },
  {
    value: 'records',
    label: '审计记录',
    icon: RiTableLine,
  },
]

const INLINE_SUB_VIEW_TABS: readonly AdaptiveTabItem<AuditSubView>[] = [
  {
    value: 'board',
    label: '总览',
    icon: RiBarChartBoxLine,
  },
  {
    value: 'records',
    label: '记录',
    icon: RiTableLine,
  },
]

const BOARD_RANGE_TABS: readonly AdaptiveTabItem<AuditBoardRange>[] = [
  { value: '24h', label: '24h' },
  { value: '7d', label: '7天' },
  { value: '30d', label: '30天' },
]

/** C-end friendly labels for execution sources (values remain API-compatible). */
const PLANE_FILTER_OPTIONS: readonly FacetedFilterOption<AuditPlaneFilter>[] = [
  { value: 'ALL', label: '全部来源' },
  { value: 'Plane A', label: '主对话', dotColor: 'var(--primary)' },
  { value: 'Plane B', label: '群聊隔离', dotColor: 'var(--moss)' },
  { value: 'Plane C', label: '工作会话', dotColor: 'var(--indigo)' },
  { value: 'Daemon', label: '后台服务', dotColor: 'var(--subtle)' },
]

const RESULT_FILTER_OPTIONS: readonly FacetedFilterOption<AuditResultFilter>[] = [
  { value: 'ALL', label: '全部结果' },
  { value: 'allowed', label: '已放行', dotColor: 'var(--moss)' },
  { value: 'denied', label: '已拦截', dotColor: 'var(--crimson)' },
  { value: 'slack_pending', label: 'Slack 待批', dotColor: 'var(--amber)' },
]

const columnHelper = createMossTableColumns<AuditRow>()

function getRowGateTone(row: AuditRow): GateBarTone {
  if (row.result === 'denied') return 'crimson'
  if (row.result === 'slack_pending') return 'amber'
  if (row.severity === 'high') return 'crimson'
  return null
}

function formatCompactTime(raw: string): string {
  return formatShortTimestamp(raw, raw)
}

function cleanActorName(raw: string): string {
  return raw.replace(/\s*主脑$/, '').trim() || raw
}

function planePillTone(plane: string): StatusPillTone {
  if (plane === 'Plane A') return 'primary'
  if (plane === 'Plane B') return 'moss'
  if (plane === 'Plane C') return 'indigo'
  return 'neutral'
}

const PLANE_TONE_CLASSES: Record<string, string> = {
  'Plane A': 'border-primary-border/60 bg-primary-soft text-primary-ink',
  'Plane B': 'border-moss-border/60 bg-moss-soft text-moss-ink',
  'Plane C': 'border-indigo-border/60 bg-indigo-soft text-indigo-ink',
}

function ActorGlyph({ plane, actorType }: Readonly<{ plane: string; actorType?: string }>) {
  const planeLabel = planeDisplayLabel(plane)
  const cleanType = actorType === '主脑' ? '主对话' : actorType
  const tip = cleanType && cleanType !== planeLabel ? `${planeLabel} · ${cleanType}` : planeLabel
  const toneClass =
    PLANE_TONE_CLASSES[plane] ?? 'border-border bg-surface-stage text-muted-foreground'

  return (
    <MossTooltip content={tip}>
      <span
        aria-label={tip}
        className={[
          'inline-flex size-5.5 shrink-0 items-center justify-center rounded-[6px] border',
          toneClass,
        ].join(' ')}
      >
        {plane === 'Plane A' ? (
          <RiSparkling2Line className="size-3.5" aria-hidden="true" />
        ) : plane === 'Plane B' ? (
          <RiChatPrivateLine className="size-3.5" aria-hidden="true" />
        ) : plane === 'Plane C' ? (
          <RiTerminalBoxLine className="size-3.5" aria-hidden="true" />
        ) : (
          <RiPulseLine className="size-3.5" aria-hidden="true" />
        )}
      </span>
    </MossTooltip>
  )
}

function CategorySeverityGlyph({ row }: Readonly<{ row: AuditRow }>) {
  const sevLabel = row.severity === 'high' ? '高危' : row.severity === 'warn' ? '提醒' : '常规'
  const tip = `${sevLabel} · ${row.category_label} · ${planeDisplayLabel(row.plane)}`

  if (row.category === 'isolation') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-6 items-center justify-center rounded-[6px] border border-moss-border/60 bg-moss-soft text-moss-ink"
        >
          <RiLock2Fill className="size-3.5" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (row.severity === 'high' || row.category === 'security') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-6 items-center justify-center rounded-[6px] border border-crimson-border/60 bg-crimson-soft text-crimson-ink"
        >
          <RiShieldFlashFill className="size-3.5" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (row.severity === 'warn' || row.result === 'slack_pending') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-6 items-center justify-center rounded-[6px] border border-amber-border/60 bg-amber-soft text-amber-ink"
        >
          <RiErrorWarningFill className="size-3.5" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  if (row.category === 'patrol') {
    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex size-6 items-center justify-center rounded-[6px] border border-border bg-surface-stage text-muted-foreground"
        >
          <RiPulseLine className="size-3.5" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }
  return (
    <MossTooltip content={tip}>
      <span
        aria-label={tip}
        className="inline-flex size-6 items-center justify-center rounded-[6px] border border-border bg-surface-stage text-primary"
      >
        <RiSendPlane2Line className="size-3.5" aria-hidden="true" />
      </span>
    </MossTooltip>
  )
}

function ResultGlyph({
  row,
  elapsedSec,
}: Readonly<{ row: AuditRow; elapsedSec: number }>) {
  if (row.result === 'denied') {
    return (
      <MossTooltip content={row.result_label || '已拦截'}>
        <span aria-label="已拦截" className="inline-flex items-center justify-center text-crimson">
          <RiCloseCircleFill className="size-4.5" aria-hidden="true" />
        </span>
      </MossTooltip>
    )
  }

  if (row.result === 'slack_pending') {
    const hasCountdown = row.step_up_remaining_sec != null
    const remaining = hasCountdown
      ? Math.max(0, (row.step_up_remaining_sec ?? 0) - elapsedSec)
      : null
    const tip = hasCountdown
      ? remaining !== null && remaining > 0
        ? `待 Slack 确认 · 剩余 ${remaining}s`
        : 'Slack 待批 · 已超时'
      : '待 Slack 确认'

    return (
      <MossTooltip content={tip}>
        <span
          aria-label={tip}
          className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-1.5 py-0.5 text-amber-ink"
        >
          <RiTimeFill className="size-3.5 shrink-0" aria-hidden="true" />
          {remaining !== null && remaining > 0 && (
            <span className="font-mono text-xs font-semibold tabular-nums">
              {remaining}s
            </span>
          )}
        </span>
      </MossTooltip>
    )
  }

  return (
    <MossTooltip content={row.result_label || '已放行'}>
      <span aria-label="已放行" className="inline-flex items-center justify-center text-moss">
        <RiCheckboxCircleFill className="size-4.5" aria-hidden="true" />
      </span>
    </MossTooltip>
  )
}

function formatExportFilename(): string {
  const now = new Date()
  const pad = (n: number) => String(n).padStart(2, '0')
  const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`
  return `moss-audit-${stamp}.jsonl`
}

function triggerBlobDownload(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = filename
  document.body.appendChild(link)
  link.click()
  document.body.removeChild(link)
  window.setTimeout(() => URL.revokeObjectURL(url), 1000)
}

export function AuditPage({
  headerCenter,
  initialView,
  refreshSeq = 0,
}: Readonly<AuditPageProps>) {
  const caps = useCapabilities()
  const isEmbedded = Boolean(headerCenter)
  const [persistedSubView, setPersistedSubView] = usePersistedState<AuditSubView>(
    'audit.subView',
    'board',
    { validate: isAuditSubView },
  )
  const [subView, setSubViewState] = useState<AuditSubView>(
    initialView !== undefined ? 'records' : persistedSubView,
  )
  const [boardRange, setBoardRange] = usePersistedState<AuditBoardRange>(
    'audit.boardRange',
    '7d',
    { validate: isAuditBoardRange },
  )
  const boardRefreshRef = useRef<(() => Promise<void>) | null>(null)

  const [persistedView, setPersistedView] = usePersistedState<AuditViewFilter>(
    'audit.records.view',
    'all',
    { validate: isAuditViewFilter },
  )
  const [persistedPlane, setPersistedPlane] = usePersistedState<AuditPlaneFilter>(
    'audit.records.plane',
    'ALL',
    { validate: isAuditPlaneFilter },
  )
  const [persistedResultFilter, setPersistedResultFilter] = usePersistedState<AuditResultFilter>(
    'audit.records.result',
    'ALL',
    { validate: isAuditResultFilter },
  )
  const [view, setViewState] = useState<AuditViewFilter>(initialView ?? persistedView)
  const [plane, setPlaneState] = useState<AuditPlaneFilter>(persistedPlane)
  const [resultFilter, setResultFilterState] = useState<AuditResultFilter>(persistedResultFilter)
  const [scope, setScope] = usePersistedState<AuditSearchScope>('audit.records.scope', 'actor', {
    validate: isAuditSearchScope,
  })
  const [query, setQuery] = useState('')
  const [page, setPage] = useState(0)

  const initialCacheKey = auditRecordsCacheKey({
    view,
    plane,
    result: resultFilter,
    scope,
    q: '',
    page: 0,
  })
  const initialCachedData = subView === 'records' ? readCachedAuditRecords(initialCacheKey) : null

  const [data, setData] = useState<AuditResponse | null>(initialCachedData)
  const [loading, setLoading] = useState(initialCachedData === null)
  const [error, setError] = useState<string | null>(null)
  const [exporting, setExporting] = useState(false)
  const [elapsedSec, setElapsedSec] = useState(0)

  const hasCachedInitialRef = useRef(initialCachedData !== null)
  const silentAbortRef = useRef<AbortController | null>(null)
  const prevRefreshSeqRef = useRef(refreshSeq)

  const setSubView = useCallback(
    (next: AuditSubView) => {
      setSubViewState(next)
      setPersistedSubView(next)
    },
    [setPersistedSubView],
  )

  const setView = useCallback(
    (next: AuditViewFilter) => {
      setViewState(next)
      setPersistedView(next)
    },
    [setPersistedView],
  )

  const setPlane = useCallback(
    (next: AuditPlaneFilter) => {
      setPlaneState(next)
      setPersistedPlane(next)
    },
    [setPersistedPlane],
  )

  const setResultFilter = useCallback(
    (next: AuditResultFilter) => {
      setResultFilterState(next)
      setPersistedResultFilter(next)
    },
    [setPersistedResultFilter],
  )

  useEffect(() => {
    if (!caps.slack_enabled) {
      if (view === 'slack_pending') {
        setView('all')
        setPage(0)
      }
      if (resultFilter === 'slack_pending') {
        setResultFilter('ALL')
        setPage(0)
      }
    }
  }, [caps.slack_enabled, view, resultFilter, setView, setResultFilter])

  useEffect(() => {
    if (initialView !== undefined) {
      const normalizedView =
        !caps.slack_enabled && initialView === 'slack_pending' ? 'all' : initialView
      setViewState(normalizedView)
      setPersistedView(normalizedView)
      setPage(0)
      if (normalizedView !== 'all') {
        setSubViewState('records')
        setPersistedSubView('records')
      }
    }
  }, [initialView, caps.slack_enabled, setPersistedView, setPersistedSubView])

  const handleQueryCommit = useCallback((next: string) => {
    setQuery(next)
    setPage(0)
  }, [])

  const load = useCallback(
    async (signal?: AbortSignal, options?: { silent?: boolean }) => {
      const silent = options?.silent ?? false
      if (!silent) {
        setLoading(true)
        setError(null)
      }
      try {
        const res = await api.getAudit(
          {
            view,
            plane,
            result: resultFilter,
            scope,
            q: query.trim() || undefined,
            page,
            page_size: PAGE_SIZE,
          },
          signal,
        )
        if (!signal?.aborted) {
          writeCachedAuditRecords(
            auditRecordsCacheKey({ view, plane, result: resultFilter, scope, q: query.trim(), page }),
            res,
          )
          setData(res)
          setElapsedSec(0)
          setError(null)
        }
      } catch (err) {
        if (signal?.aborted) return
        if (!silent) {
          setError(formatConsoleError(err, '加载审计记录失败'))
        }
      } finally {
        if (!signal?.aborted && !silent) {
          setLoading(false)
        }
      }
    },
    [view, plane, resultFilter, scope, query, page],
  )

  const triggerSilentRefresh = useCallback(() => {
    silentAbortRef.current?.abort()
    const controller = new AbortController()
    silentAbortRef.current = controller
    void load(controller.signal, { silent: true })
  }, [load])

  const handleManualRefresh = useCallback(() => {
    if (subView === 'board') {
      return boardRefreshRef.current?.() ?? Promise.resolve()
    }
    return load()
  }, [subView, load])

  useDashboardRefresh(handleManualRefresh, {
    mode: 'auto',
    label: subView === 'board' ? '刷新审计总览' : '刷新审计记录',
  })

  useEffect(() => {
    if (subView !== 'records') return
    const controller = new AbortController()
    const cached = hasCachedInitialRef.current
    hasCachedInitialRef.current = false
    void load(controller.signal, { silent: cached })
    return () => {
      controller.abort()
      silentAbortRef.current?.abort()
    }
  }, [subView, load])

  useEffect(() => {
    if (prevRefreshSeqRef.current === refreshSeq) return
    prevRefreshSeqRef.current = refreshSeq
    if (subView === 'records') {
      triggerSilentRefresh()
    }
  }, [refreshSeq, subView, triggerSilentRefresh])

  useMossEvents(
    () => {
      triggerSilentRefresh()
    },
    { kinds: ['audit', 'step_up'], enabled: subView === 'records' },
  )

  const { visibleRows, totalRecords, effectivePageSize } = useMemo(() => {
    const rawRows = data?.rows ?? []
    if (!isDemoMode()) {
      return {
        visibleRows: rawRows,
        totalRecords: data?.total ?? rawRows.length,
        effectivePageSize: data?.page_size ?? PAGE_SIZE,
      }
    }

    const q = query.trim().toLowerCase()
    const filtered = rawRows.filter((row) => {
      if (view === 'slack_pending' && row.result !== 'slack_pending') return false
      if (
        (view === 'security' ||
          view === 'isolation' ||
          view === 'patrol' ||
          view === 'delivery') &&
        row.category !== view
      ) {
        return false
      }
      if (plane !== 'ALL' && row.plane !== plane) return false
      if (resultFilter !== 'ALL' && row.result !== resultFilter) return false
      if (q) {
        const field =
          scope === 'actor' ? row.actor : scope === 'action' ? row.action : row.target
        if (!field.toLowerCase().includes(q)) return false
      }
      return true
    })

    const start = page * PAGE_SIZE
    return {
      visibleRows: filtered.slice(start, start + PAGE_SIZE),
      totalRecords: filtered.length,
      effectivePageSize: PAGE_SIZE,
    }
  }, [data, view, plane, resultFilter, scope, query, page])

  useEffect(() => {
    if (!data) return
    const totalPages = Math.ceil(totalRecords / Math.max(1, effectivePageSize))
    if (totalPages > 0 && page >= totalPages) {
      setPage(Math.max(0, totalPages - 1))
    } else if (totalPages === 0 && page !== 0) {
      setPage(0)
    }
  }, [data, totalRecords, effectivePageSize, page])

  const hasActiveCountdown = useMemo(
    () =>
      visibleRows.some(
        (r) =>
          r.result === 'slack_pending' &&
          r.step_up_remaining_sec != null &&
          r.step_up_remaining_sec - elapsedSec > 0,
      ),
    [visibleRows, elapsedSec],
  )

  useEffect(() => {
    if (!hasActiveCountdown) return
    const timer = window.setInterval(() => {
      setElapsedSec((prev) => prev + 1)
    }, 1000)
    return () => window.clearInterval(timer)
  }, [hasActiveCountdown])

  const counts = data?.counts ?? {
    all: 0,
    security: 0,
    slack_pending: 0,
    isolation: 0,
    patrol: 0,
    delivery: 0,
  }

  const resultFilterOptions = useMemo<readonly FacetedFilterOption<AuditResultFilter>[]>(
    () =>
      caps.slack_enabled
        ? RESULT_FILTER_OPTIONS
        : RESULT_FILTER_OPTIONS.filter((opt) => opt.value !== 'slack_pending'),
    [caps.slack_enabled],
  )

  const categoryFilterOptions = useMemo<readonly FacetedFilterOption<AuditViewFilter>[]>(
    () => {
      const options: FacetedFilterOption<AuditViewFilter>[] = [
        { value: 'all', label: '全部分类', count: counts.all },
        { value: 'security', label: '安全拦截', dotColor: 'var(--crimson)', count: counts.security },
      ]
      if (caps.slack_enabled) {
        options.push({
          value: 'slack_pending',
          label: '待批复',
          dotColor: 'var(--amber)',
          count: counts.slack_pending,
        })
      }
      options.push(
        { value: 'isolation', label: '越界隔离', dotColor: 'var(--moss)', count: counts.isolation },
        { value: 'patrol', label: '后台巡检', dotColor: 'var(--subtle)', count: counts.patrol },
        { value: 'delivery', label: '技能与交付', dotColor: 'var(--primary)', count: counts.delivery },
      )
      return options
    },
    [
      caps.slack_enabled,
      counts.all,
      counts.security,
      counts.slack_pending,
      counts.isolation,
      counts.patrol,
      counts.delivery,
    ],
  )

  const columns = useMemo(
    () => [
      columnHelper.accessor('at', {
        header: '时间',
        cell: (info) => {
          const full = info.getValue()
          return (
            <MossTooltip content={full}>
              <span className="font-mono text-xs text-muted-foreground tabular-nums">
                {formatCompactTime(full)}
              </span>
            </MossTooltip>
          )
        },
      }),
      columnHelper.accessor('actor', {
        header: '操作者',
        cell: (info) => (
          <div className="inline-flex items-center gap-2">
            <ActorGlyph
              plane={info.row.original.plane}
              actorType={info.row.original.actor_type}
            />
            <span className="font-medium text-foreground">{cleanActorName(info.getValue())}</span>
            <StatusPill tone={planePillTone(info.row.original.plane)} size="xs">
              {planeDisplayLabel(info.row.original.plane)}
            </StatusPill>
          </div>
        ),
      }),
      columnHelper.accessor('category', {
        header: '类型',
        meta: { align: 'center' },
        cell: (info) => <CategorySeverityGlyph row={info.row.original} />,
      }),
      columnHelper.accessor('action', {
        header: '动作 · 对象',
        cell: (info) => {
          const row = info.row.original
          const summary = row.target || row.explanation
          const content = (
            <div className="inline-flex max-w-[460px] items-center gap-2">
              <ResultGlyph row={row} elapsedSec={elapsedSec} />
              <div className="min-w-0 truncate">
                <strong className="font-semibold text-foreground">{info.getValue()}</strong>
                {summary && (
                  <span className="ml-1.5 font-mono text-xs text-muted-foreground">
                    · {summary}
                  </span>
                )}
              </div>
            </div>
          )
          return row.explanation ? (
            <MossTooltip content={row.explanation}>{content}</MossTooltip>
          ) : (
            content
          )
        },
      }),
      columnHelper.accessor('channel', {
        header: '来源',
        meta: { align: 'right' },
        cell: (info) => {
          const ch = info.getValue() || 'Local'
          const slot = info.row.original.slot
          const isSlack = ch.startsWith('#') || ch.toLowerCase().includes('dm') || ch.toLowerCase().includes('slack')
          const tip = slot && slot !== '—' ? `${ch} · ${slot}` : ch
          return (
            <MossTooltip content={tip}>
              <div className="inline-flex items-center justify-end gap-1.5 text-right text-muted-foreground">
                {isSlack ? (
                  <RiSlackLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                ) : (
                  <RiComputerLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                )}
                <span className="max-w-[140px] truncate font-mono text-xs text-subtle">
                  {slot && slot !== '—' ? slot : ch}
                </span>
              </div>
            </MossTooltip>
          )
        },
      }),
    ],
    [elapsedSec],
  )

  const hasHeaderFilters =
    view !== 'all' ||
    plane !== 'ALL' ||
    resultFilter !== 'ALL' ||
    scope !== 'actor' ||
    query.trim() !== ''

  const handleResetFilters = useCallback(() => {
    setView('all')
    setPlane('ALL')
    setResultFilter('ALL')
    setScope('actor')
    setQuery('')
    setPage(0)
  }, [setView, setPlane, setResultFilter, setScope])

  const pageSearchItems = useMemo<PageSearchItem[]>(
    () =>
      visibleRows.slice(0, 60).map((row) => ({
        id: `audit:${row.id}`,
        title: `${row.action}${row.target ? ` · ${row.target}` : ''}`,
        subtitle: row.explanation || row.actor,
        group: 'audit',
        badge: row.result_label,
        metaText: row.at,
        keywords: [row.actor, row.action, row.target, row.plane, row.category_label, row.result_label].filter(Boolean),
        icon: <RiShieldCheckLine className="size-4" aria-hidden="true" />,
        onSelect: () => {
          setSubView('records')
          setScope('action')
          setQuery(row.action)
          setPage(0)
        },
      })),
    [visibleRows, setSubView, setScope],
  )

  usePageSearch({
    placeholder: '搜索审计记录…',
    query,
    onQueryChange: handleQueryCommit,
    items: pageSearchItems,
    groupLabels: { audit: '审计流水' },
  })

  const handleExportJsonl = useCallback(async () => {
    setExporting(true)
    const pending = notify.loading('正在准备脱敏审计导出…', { id: 'moss-audit-export' })
    try {
      const filename = formatExportFilename()
      if (isDemoMode()) {
        const lines = visibleRows.map((r) => JSON.stringify(r.raw ?? { id: r.id, at: r.at }))
        const blob = new Blob([`${lines.join('\n')}\n`], {
          type: 'text/plain;charset=utf-8',
        })
        triggerBlobDownload(blob, filename)
        pending.settle.success('脱敏审计记录已导出', {
          description: `${filename}（${visibleRows.length} 条）`,
        })
        return
      }

      const res = await fetch('/api/v1/audit/export', {
        method: 'GET',
        credentials: 'same-origin',
      })
      if (!res.ok) {
        throw new Error(`导出失败 (${res.status})`)
      }
      const blob = await res.blob()
      triggerBlobDownload(blob, filename)
      pending.settle.success('脱敏 audit.jsonl 已下载', { description: filename })
    } catch (err) {
      pending.settle.error('导出审计 JSONL 失败', {
        description: formatConsoleError(err, '请稍后重试'),
      })
    } finally {
      setExporting(false)
    }
  }, [visibleRows])

  const handleDrillDown = useCallback(
    (targetView: AuditViewFilter, opts?: AuditDrillOptions) => {
      setView(targetView)
      setPlane((opts?.plane as AuditPlaneFilter) ?? 'ALL')
      setResultFilter((opts?.result as AuditResultFilter) ?? 'ALL')
      if (opts?.actor) {
        setScope('actor')
        setQuery(opts.actor)
      } else {
        setQuery('')
      }
      setPage(0)
      setSubView('records')
    },
    [setView, setPlane, setResultFilter, setScope, setSubView],
  )

  const subViewTabsElement = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="审计子视图切换"
        items={SUB_VIEW_TABS}
        value={subView}
        onChange={setSubView}
      />
    ),
    [subView, setSubView],
  )

  const headerRight = useMemo(
    () => (
      <div className="flex items-center gap-1.5">
        {subView === 'board' ? (
          !isEmbedded ? (
            <div className="w-fit shrink-0">
              <AdaptiveTabSwitch
                size="sm"
                variant="segmented"
                collapseStrategy="lg"
                align="end"
                label="统计时间窗口"
                items={BOARD_RANGE_TABS}
                value={boardRange}
                onChange={setBoardRange}
                className="w-fit"
              />
            </div>
          ) : null
        ) : (
          <>
            <MossTooltip
              side="bottom"
              content={
                <div className="space-y-1 text-left">
                  <div className="font-semibold">审计日志路径</div>
                  <div className="font-mono text-xs opacity-90">
                    ~/.local/state/cc-moss/moss/audit.jsonl
                  </div>
                </div>
              }
            >
              <span
                tabIndex={0}
                aria-label="审计日志路径说明"
                className="hidden size-8 items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground sm:inline-flex"
              >
                <RiFolder3Line className="size-3.5" aria-hidden="true" />
              </span>
            </MossTooltip>

            {/* Desktop inline faceted filters */}
            <div className="hidden items-center gap-1.5 md:flex">
              <FacetedFilter
                compact="lit"
                align="end"
                label="分类"
                ariaLabel="审计分类筛选"
                value={view}
                allValue="all"
                onChange={(next) => {
                  setView(next)
                  setPage(0)
                }}
                options={categoryFilterOptions}
                icon={<RiFilter3Line className="size-3.5 shrink-0" aria-hidden="true" />}
              />

              <FacetedFilter
                compact="lit"
                align="end"
                label="来源"
                ariaLabel="执行来源筛选"
                value={plane}
                allValue="ALL"
                onChange={(next) => {
                  setPlane(next)
                  setPage(0)
                }}
                options={PLANE_FILTER_OPTIONS}
                icon={<RiStackLine className="size-3.5 shrink-0" aria-hidden="true" />}
              />

              <FacetedFilter
                compact="lit"
                align="end"
                label="结果"
                ariaLabel="审计结果筛选"
                value={resultFilter}
                allValue="ALL"
                onChange={(next) => {
                  setResultFilter(next)
                  setPage(0)
                }}
                options={resultFilterOptions}
                icon={<RiShieldCheckLine className="size-3.5 shrink-0" aria-hidden="true" />}
              />
            </div>

            {/* Mobile grouped filter popover */}
            <PopoverPrimitive.Root>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  aria-label="审计筛选条件"
                  className={[
                    'relative inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[border-color,background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] md:hidden motion-reduce:active:scale-100',
                    view !== 'all' || plane !== 'ALL' || resultFilter !== 'ALL'
                      ? 'border-primary-border bg-primary-soft text-primary-ink'
                      : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:text-foreground',
                  ].join(' ')}
                >
                  <RiFilter3Line className="size-3.5" aria-hidden="true" />
                  {(view !== 'all' || plane !== 'ALL' || resultFilter !== 'ALL') && (
                    <span
                      aria-hidden="true"
                      className="absolute top-1 right-1 size-1.5 rounded-full bg-primary"
                    />
                  )}
                </button>
              </PopoverPrimitive.Trigger>
              <PopoverPrimitive.Portal>
                <PopoverPrimitive.Content
                  {...NON_INPUT_POPOVER_FOCUS_PROPS}
                  align="end"
                  sideOffset={6}
                  className="console-popover-surface z-50 max-h-[70dvh] w-64 space-y-3 overflow-y-auto overscroll-contain rounded-[var(--r-popover)] border border-border bg-popover p-3 text-xs text-popover-foreground shadow-[var(--shadow-md)] outline-none"
                >
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-xs font-semibold text-muted-foreground">执行来源</span>
                      {(view !== 'all' || plane !== 'ALL' || resultFilter !== 'ALL') && (
                        <MossTooltip side="top" content="重置筛选">
                          <button
                            type="button"
                            aria-label="重置筛选"
                            onClick={handleResetFilters}
                            className="inline-flex size-6 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                          >
                            <RiCloseLine className="size-3.5" aria-hidden="true" />
                          </button>
                        </MossTooltip>
                      )}
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {PLANE_FILTER_OPTIONS.map((opt) => (
                        <button
                          key={opt.value}
                          type="button"
                          onClick={() => {
                            setPlane(opt.value)
                            setPage(0)
                          }}
                          className={[
                            'inline-flex h-7 cursor-pointer items-center rounded-[var(--r-control-sm)] border px-2 text-xs font-medium transition-[border-color,background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                            plane === opt.value
                              ? 'border-primary-border bg-primary-soft text-primary-ink'
                              : 'border-border bg-card text-foreground hover:bg-surface-stage',
                          ].join(' ')}
                        >
                          {opt.label}
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="space-y-1.5 border-t border-border pt-2.5">
                    <div className="text-xs font-semibold text-muted-foreground">审计结果</div>
                    <div className="flex flex-wrap gap-1.5">
                      {resultFilterOptions.map((opt) => (
                        <button
                          key={opt.value}
                          type="button"
                          onClick={() => {
                            setResultFilter(opt.value)
                            setPage(0)
                          }}
                          className={[
                            'inline-flex h-7 cursor-pointer items-center rounded-[var(--r-control-sm)] border px-2 text-xs font-medium transition-[border-color,background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                            resultFilter === opt.value
                              ? 'border-primary-border bg-primary-soft text-primary-ink'
                              : 'border-border bg-card text-foreground hover:bg-surface-stage',
                          ].join(' ')}
                        >
                          {opt.label}
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="space-y-1.5 border-t border-border pt-2.5">
                    <div className="text-xs font-semibold text-muted-foreground">审计分类</div>
                    <div className="flex flex-wrap gap-1.5">
                      {categoryFilterOptions.map((opt) => (
                        <button
                          key={opt.value}
                          type="button"
                          onClick={() => {
                            setView(opt.value)
                            setPage(0)
                          }}
                          className={[
                            'inline-flex h-7 cursor-pointer items-center rounded-[var(--r-control-sm)] border px-2 text-xs font-medium transition-[border-color,background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                            view === opt.value
                              ? 'border-primary-border bg-primary-soft text-primary-ink'
                              : 'border-border bg-card text-foreground hover:bg-surface-stage',
                          ].join(' ')}
                        >
                          {opt.label}
                        </button>
                      ))}
                    </div>
                  </div>
                </PopoverPrimitive.Content>
              </PopoverPrimitive.Portal>
            </PopoverPrimitive.Root>

            {hasHeaderFilters && (
              <MossTooltip side="bottom" content="重置筛选">
                <button
                  type="button"
                  aria-label="重置筛选"
                  onClick={handleResetFilters}
                  className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card-soft text-muted-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiCloseLine className="size-3.5" aria-hidden="true" />
                </button>
              </MossTooltip>
            )}
          </>
        )}

        <MossTooltip side="bottom" content={exporting ? '正在导出…' : '导出脱敏 JSONL'}>
          <button
            type="button"
            aria-label="导出脱敏 JSONL"
            disabled={exporting}
            onClick={() => void handleExportJsonl()}
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:active:scale-100"
          >
            <RiDownloadLine className="size-3.5" aria-hidden="true" />
          </button>
        </MossTooltip>
      </div>
    ),
    [
      isEmbedded,
      subView,
      boardRange,
      setBoardRange,
      view,
      setView,
      categoryFilterOptions,
      plane,
      setPlane,
      resultFilter,
      setResultFilter,
      resultFilterOptions,
      hasHeaderFilters,
      exporting,
      handleResetFilters,
      handleExportJsonl,
    ],
  )

  usePageChrome({
    center: headerCenter ?? subViewTabsElement,
    right: headerRight,
    layoutMode: subView === 'records' ? 'fixed' : 'scroll',
    contentMaxWidth: 'full',
    contentPadding: subView === 'records' ? 'compact' : 'comfortable',
  })

  return (
    <div
      className={
        subView === 'records' ? 'flex min-h-0 min-w-0 flex-1 flex-col gap-3' : 'space-y-4'
      }
    >
      {isEmbedded && (
        <div
          data-slot="audit-subview-toolbar"
          className="flex shrink-0 flex-wrap items-center justify-between gap-2"
        >
          <AdaptiveTabSwitch
            size="sm"
            variant="segmented"
            collapseStrategy="never"
            label="安全视图切换"
            items={INLINE_SUB_VIEW_TABS}
            value={subView}
            onChange={setSubView}
          />
          {subView === 'board' ? (
            <AdaptiveTabSwitch
              size="sm"
              variant="segmented"
              collapseStrategy="never"
              align="end"
              label="统计时间窗口"
              items={BOARD_RANGE_TABS}
              value={boardRange}
              onChange={setBoardRange}
            />
          ) : (
            <span className="font-mono text-xs text-muted-foreground tabular-nums">
              共 {totalRecords} 条记录
            </span>
          )}
        </div>
      )}

      <SwapStage
        activeKey={subView}
        slot="audit-tab-stage"
        className={
          subView === 'records' ? 'flex min-h-0 min-w-0 flex-1 flex-col gap-3' : 'space-y-4'
        }
      >
        {subView === 'board' ? (
          <AuditBoard
            range={boardRange}
            refreshSeq={refreshSeq}
            refreshHandlerRef={boardRefreshRef}
            onDrillDown={handleDrillDown}
          />
        ) : (
          <>
            {error && data && (
              <div
                role="alert"
                className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-card px-3.5 py-2 text-xs text-foreground shadow-[var(--shadow-sm)]"
              >
                <span className="text-muted-foreground">刷新审计记录失败：{error}</span>
                <button
                  type="button"
                  onClick={handleManualRefresh}
                  className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2.5 text-xs font-semibold text-foreground transition-[border-color,background-color,transform] duration-150 ease-out hover:border-border-control hover:bg-muted enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiRefreshLine className="size-3.5" aria-hidden="true" />
                  <span>重试</span>
                </button>
              </div>
            )}

            {error && !data ? (
              <ConsoleErrorState
                variant="container"
                title="加载审计记录失败"
                error={error}
                retrying={loading}
                onRetry={handleManualRefresh}
              />
            ) : (
              <DataTable
                fillHeight
                data={visibleRows}
                columns={columns}
                getRowId={(r) => r.id}
                getRowGateTone={getRowGateTone}
                loading={loading}
                ariaLabel="安全审计记录表"
                emptyTitle="暂无匹配的审计记录"
                emptyDescription="尝试切换分类或清空筛选条件"
                footerHint={`共 ${totalRecords} 条`}
                manualPagination={{
                  page,
                  pageSize: effectivePageSize,
                  total: totalRecords,
                  onPageChange: setPage,
                }}
              />
            )}
          </>
        )}
      </SwapStage>
    </div>
  )
}
