import {
  RiBookOpenLine,
  RiBriefcase4Line,
  RiEqualizerLine,
  RiFolderOpenLine,
  RiHeartPulseLine,
  RiHomeSmile2Line,
  RiTeamLine,
} from '@remixicon/react'
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { CcMossIcon } from './components/CcMossIcon'
import {
  CapabilitiesProvider,
  DEFAULT_FULL_CAPABILITIES,
  normalizeCapabilities,
} from './components/CapabilitiesContext'
import { ConsoleSpotlight, HeaderSpotlightTrigger } from './components/ConsoleSpotlight'
import { ErrorBoundary } from './components/ErrorBoundary'
import { PageChromeProvider, usePageChromeState } from './components/HeaderSlotContext'
import { NetworkProvider, useNetworkFreeze } from './components/NetworkContext'
import { NetworkFreezeBanner } from './components/NetworkFreezeBanner'
import { PageSearchProvider } from './components/PageSearchContext'
import { QuotaHibernateStage } from './components/QuotaHibernateStage'
import {
  ConsoleErrorState,
  ConsoleShell,
  DashboardRefreshProvider,
  formatConsoleError,
  HeaderRefresh,
  MossToaster,
  MossTooltip,
  MossTooltipProvider,
  runViewTransition,
  shouldAnimatePathChange,
  useDashboardRefreshState,
  type ConsoleNavGroup,
  type MobileNavTab,
} from './components/larry-ui'
import { RuntimeSwitchesSheet } from './components/RuntimeSwitchesSheet'
import { StatusCapsule } from './components/StatusCapsule'
import { isQuotaHibernating } from './lib/agyQuota'
import { api, subscribeCsrfTokenChange } from './lib/api'
import { prefetchAuditRoute } from './lib/auditPrefetch'
import { clearAuthExpired, useAuthExpired } from './lib/authState'
import { areCapabilitiesEqual, isNavRouteGated } from './lib/capabilities'
import { isNetworkFrozenError } from './lib/networkState'
import { notify } from './lib/notify'
import { useMossEvents, useMossEventStream } from './lib/sse'
import { useTheme } from './lib/theme'
import type {
  AgyQuotaRefreshResponse,
  AuditViewFilter,
  ConsoleCapabilities,
  IdentityInfo,
  MossSseStatus,
  OverviewResponse,
} from './lib/types'
import type { KnowledgeTab } from './pages/Knowledge/KnowledgePage'
import { OverviewPage } from './pages/Overview/OverviewPage'
import type { StatusTab } from './pages/Status/StatusPage'
import type { TeamTab } from './pages/Team/TeamPage'
import type { WorkTab } from './pages/Work/WorkPage'

const loadWorkPage = () =>
  import('./pages/Work/WorkPage').then((m) => ({ default: m.WorkPage }))
const loadKnowledgePage = () =>
  import('./pages/Knowledge/KnowledgePage').then((m) => ({ default: m.KnowledgePage }))
const loadTeamPage = () =>
  import('./pages/Team/TeamPage').then((m) => ({ default: m.TeamPage }))
const loadStatusPage = () =>
  import('./pages/Status/StatusPage').then((m) => ({ default: m.StatusPage }))
const loadMeshTopologyCanvas = () =>
  import('./pages/Mesh/MeshTopologyCanvas').then((m) => ({ default: m.MeshTopologyCanvas }))

const WorkPage = lazy(loadWorkPage)
const KnowledgePage = lazy(loadKnowledgePage)
const TeamPage = lazy(loadTeamPage)
const StatusPage = lazy(loadStatusPage)

const ROUTE_CHUNK_LOADERS: Partial<Record<CanonicalPath, () => Promise<unknown>>> = {
  '/work': loadWorkPage,
  '/memory': loadKnowledgePage,
  '/team': loadTeamPage,
  '/status': loadStatusPage,
}

function resolveRouteLayoutDefaults(route: ParsedRoute): {
  layoutMode: 'scroll' | 'fixed'
  contentPadding: 'comfortable' | 'compact'
} {
  if (route.path === '/work') {
    return { layoutMode: 'fixed', contentPadding: 'compact' }
  }
  if (route.path === '/team') {
    const tab = new URLSearchParams(route.search).get('tab')
    return tab === 'colleagues' || tab === 'channels'
      ? { layoutMode: 'scroll', contentPadding: 'comfortable' }
      : { layoutMode: 'fixed', contentPadding: 'compact' }
  }
  if (route.path === '/status') {
    const sp = new URLSearchParams(route.search)
    const tab = sp.get('tab')
    if (tab === 'skills' || tab === 'mesh') {
      return { layoutMode: 'fixed', contentPadding: 'compact' }
    }
    if (tab === 'audit') {
      const view = sp.get('view')
      return view && view !== 'board'
        ? { layoutMode: 'fixed', contentPadding: 'compact' }
        : { layoutMode: 'scroll', contentPadding: 'comfortable' }
    }
    return { layoutMode: 'scroll', contentPadding: 'comfortable' }
  }
  return { layoutMode: 'scroll', contentPadding: 'comfortable' }
}

function RouteLoadingFallback({
  path,
  search,
}: Readonly<{ path: CanonicalPath; search: string }>) {
  if (path === '/work') {
    const workTab = new URLSearchParams(search).get('tab')
    if (workTab === 'space') {
      return (
        <div
          data-slot="route-loading-fallback"
          aria-busy="true"
          aria-label="页面加载中"
          className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-2xs"
        >
          <div className="flex h-12 shrink-0 items-center justify-between gap-3 border-b border-border/70 px-4">
            <div className="larry-shimmer h-6 w-40 rounded-[var(--r-control-sm)]" />
            <div className="larry-shimmer h-7 w-24 rounded-[var(--r-control-sm)]" />
          </div>
          <div className="space-y-2 p-4">
            {Array.from({ length: 6 }).map((_, i) => (
              <div key={i} className="larry-shimmer h-10 rounded-[var(--r-control-sm)]" />
            ))}
          </div>
        </div>
      )
    }

    return (
      <div
        data-slot="route-loading-fallback"
        aria-busy="true"
        aria-label="页面加载中"
        className="grid min-h-0 flex-1 grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4"
      >
        {Array.from({ length: 4 }).map((_, i) => (
          <div
            key={i}
            className="flex min-h-[360px] flex-col gap-2.5 rounded-[var(--r-panel)] border border-border/70 bg-surface-stage/60 p-3"
          >
            <div className="larry-shimmer h-6 w-24 rounded-[var(--r-micro)]" />
            <div className="larry-shimmer h-24 rounded-[var(--r-card)]" />
            <div className="larry-shimmer h-20 rounded-[var(--r-card)]" />
          </div>
        ))}
      </div>
    )
  }

  if (path === '/team') {
    return (
      <div
        data-slot="route-loading-fallback"
        aria-busy="true"
        aria-label="页面加载中"
        className="relative flex min-h-0 flex-1 flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-card"
      >
        <div className="larry-shimmer flex-1" />
      </div>
    )
  }

  if (path === '/status') {
    const statusTab = new URLSearchParams(search).get('tab')
    if (statusTab === 'mesh') {
      return (
        <div
          data-slot="route-loading-fallback"
          aria-busy="true"
          aria-label="页面加载中"
          className="relative flex min-h-0 flex-1 flex-col overflow-hidden rounded-[var(--r-panel)] border border-border bg-card"
        >
          <div className="larry-shimmer flex-1 opacity-55" />
          <div className="larry-shimmer absolute top-3 left-3 h-8 w-56 rounded-full" />
        </div>
      )
    }
    if (statusTab === 'skills') {
      return (
        <div
          data-slot="route-loading-fallback"
          aria-busy="true"
          aria-label="页面加载中"
          className="flex min-h-0 flex-1 flex-col gap-3"
        >
          <div className="grid grid-cols-1 gap-3 lg:grid-cols-12">
            <div className="larry-shimmer h-[140px] rounded-[var(--r-card)] lg:col-span-5" />
            <div className="larry-shimmer h-[140px] rounded-[var(--r-card)] lg:col-span-7" />
          </div>
          <div className="larry-shimmer min-h-[260px] flex-1 rounded-[var(--r-card)]" />
        </div>
      )
    }

    return (
      <div
        data-slot="route-loading-fallback"
        aria-busy="true"
        aria-label="页面加载中"
        className="space-y-4"
      >
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
          {Array.from({ length: 5 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[116px] rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="larry-shimmer h-80 rounded-[var(--r-card)] xl:col-span-7" />
          <div className="larry-shimmer h-80 rounded-[var(--r-card)] xl:col-span-5" />
        </div>
      </div>
    )
  }

  if (path === '/memory') {
    return (
      <div
        data-slot="route-loading-fallback"
        aria-busy="true"
        aria-label="页面加载中"
        className="space-y-4"
      >
        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          {Array.from({ length: 3 }).map((_, i) => (
            <div key={i} className="larry-shimmer h-[108px] rounded-[var(--r-card)]" />
          ))}
        </div>
        <div className="columns-1 gap-4 md:columns-2 xl:columns-3">
          <div className="larry-shimmer mb-4 h-44 break-inside-avoid rounded-[var(--r-card)]" />
          <div className="larry-shimmer mb-4 h-36 break-inside-avoid rounded-[var(--r-card)]" />
          <div className="larry-shimmer mb-4 h-52 break-inside-avoid rounded-[var(--r-card)]" />
        </div>
      </div>
    )
  }

  return (
    <div
      data-slot="route-loading-fallback"
      aria-busy="true"
      aria-label="页面加载中"
      className="space-y-4"
    >
      <div className="larry-shimmer h-[84px] rounded-[var(--r-panel)]" />
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {Array.from({ length: 4 }).map((_, i) => (
          <div key={i} className="larry-shimmer h-[116px] rounded-[var(--r-card)]" />
        ))}
      </div>
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-3">
        <div className="larry-shimmer h-80 rounded-[var(--r-card)] xl:col-span-2" />
        <div className="larry-shimmer h-80 rounded-[var(--r-card)]" />
      </div>
    </div>
  )
}

type CanonicalPath = '/' | '/work' | '/memory' | '/team' | '/status'

interface ParsedRoute {
  path: CanonicalPath
  search: string
}

const VALID_PATHS = new Set<CanonicalPath>(['/', '/work', '/memory', '/team', '/status'])

function parseLocationHref(raw: string): ParsedRoute {
  const cleaned = raw.replace(/^#/, '') || '/'
  const [rawPath = '/', rawSearch = ''] = cleaned.split('?')
  const normalizedPath =
    (rawPath.startsWith('/') ? rawPath : `/${rawPath}`).replace(/\/+$/, '') || '/'
  const path = VALID_PATHS.has(normalizedPath as CanonicalPath)
    ? (normalizedPath as CanonicalPath)
    : '/'
  return { path, search: rawSearch ? `?${rawSearch}` : '' }
}

function readCurrentRoute(): ParsedRoute {
  if (typeof window === 'undefined') return { path: '/', search: '' }
  if (window.location.hash && window.location.hash !== '#') {
    return parseLocationHref(window.location.hash)
  }
  return parseLocationHref(`${window.location.pathname}${window.location.search}`)
}

const PAGE_TITLES: Record<CanonicalPath, string> = {
  '/': '近况',
  '/work': '工作',
  '/memory': '记忆',
  '/team': '伙伴',
  '/status': '状态',
}

const DOCUMENT_TITLES: Record<CanonicalPath, string> = {
  '/': '近况',
  '/work': '工作',
  '/memory': '记忆',
  '/team': '伙伴',
  '/status': '状态',
}

const ROUTE_ORDER: Record<CanonicalPath, number> = {
  '/': 0,
  '/work': 1,
  '/memory': 2,
  '/team': 3,
  '/status': 4,
}

type NavTransitionDirection = 'forward' | 'backward' | 'fade'

let activeNavTransitionSeq = 0

async function runDirectionalViewTransition(
  direction: NavTransitionDirection,
  update: () => void | Promise<void>,
): Promise<boolean> {
  const root = typeof document !== 'undefined' ? document.documentElement : null
  const seq = ++activeNavTransitionSeq
  if (root) {
    root.dataset.vtActive = 'true'
    root.dataset.navDir = direction
  }
  try {
    return await runViewTransition(update)
  } finally {
    if (root && activeNavTransitionSeq === seq) {
      delete root.dataset.vtActive
      delete root.dataset.navDir
    }
  }
}

function HeaderRefreshWithFreeze() {
  const { isFrozen } = useNetworkFreeze()
  return (
    <HeaderRefresh
      intervals={[10, 30, 60, 300]}
      defaultInterval={30}
      defaultEnabled
      externalOffline={isFrozen}
      storageKey="cc-moss:auto-refresh"
    />
  )
}

function ConsoleAppInner() {
  const { theme } = useTheme()
  const authExpired = useAuthExpired()
  const { status: sseStatus, reconnect: reconnectSse } = useMossEventStream()
  const chrome = usePageChromeState()
  const [reauthChecking, setReauthChecking] = useState(false)
  const [route, setRoute] = useState<ParsedRoute>(readCurrentRoute)
  const [navMotion, setNavMotion] = useState<{
    seq: number
    dir: NavTransitionDirection
    fallback: boolean
  }>({ seq: 0, dir: 'fade', fallback: false })
  const [port, setPort] = useState<number>(17420)
  const [identity, setIdentity] = useState<IdentityInfo>({
    name: 'Moss',
    avatar_url: '/api/v1/identity/avatar',
    has_avatar: false,
    synced_from_slack: false,
    online: true,
    slack_team: '',
    bot_user_id: '',
  })
  const [avatarFailed, setAvatarFailed] = useState(false)

  const [overview, setOverview] = useState<OverviewResponse | null>(null)
  const [overviewLoading, setOverviewLoading] = useState(true)
  const [overviewError, setOverviewError] = useState<string | null>(null)
  const [sessionCapabilities, setSessionCapabilities] = useState<ConsoleCapabilities | null>(null)

  const [activeTodosCount, setActiveTodosCount] = useState<number | null>(null)
  const [watchAlertCount, setWatchAlertCount] = useState<number>(0)
  const [slackPendingCount, setSlackPendingCount] = useState<number>(0)
  const [stepUpSec, setStepUpSec] = useState<number | null>(null)
  const [recoverySeq, setRecoverySeq] = useState<number>(0)
  const [switchesOpen, setSwitchesOpen] = useState(false)
  const [quotaRefreshing, setQuotaRefreshing] = useState(false)

  const computedCapabilities = normalizeCapabilities(
    overview?.capabilities ?? sessionCapabilities ?? identity.capabilities ?? DEFAULT_FULL_CAPABILITIES,
    overview
      ? {
          ...(overview.slack_enabled !== undefined ? { slack_enabled: overview.slack_enabled } : {}),
          ...(overview.slack_connected !== undefined
            ? { slack_connected: overview.slack_connected }
            : {}),
        }
      : null,
  )
  const {
    daemon: capDaemon,
    moss_enabled: capMossEnabled,
    moss_mode: capMossMode,
    host_mode: capHostMode,
    slack_enabled: capSlackEnabled,
    slack_connected: capSlackConnected,
    mesh_configured: capMeshConfigured,
    mesh_role: capMeshRole,
    agy_installed: capAgyInstalled,
  } = computedCapabilities
  const capabilities = useMemo<ConsoleCapabilities>(
    () => ({
      daemon: capDaemon,
      moss_enabled: capMossEnabled,
      moss_mode: capMossMode,
      host_mode: capHostMode,
      slack_enabled: capSlackEnabled,
      slack_connected: capSlackConnected,
      mesh_configured: capMeshConfigured,
      mesh_role: capMeshRole,
      agy_installed: capAgyInstalled,
    }),
    [
      capDaemon,
      capMossEnabled,
      capMossMode,
      capHostMode,
      capSlackEnabled,
      capSlackConnected,
      capMeshConfigured,
      capMeshRole,
      capAgyInstalled,
    ],
  )
  const capabilitiesRef = useRef(capabilities)
  capabilitiesRef.current = capabilities

  const prevPendingRef = useRef<number | null>(null)
  const routePathRef = useRef(route.path)
  routePathRef.current = route.path
  const routeSearchRef = useRef(route.search)
  routeSearchRef.current = route.search
  const overviewTimerRef = useRef<number | null>(null)
  const overviewAbortRef = useRef<AbortController | null>(null)
  const todosCountTimerRef = useRef<number | null>(null)
  const todosCountAbortRef = useRef<AbortController | null>(null)
  const prevSseStatusRef = useRef<MossSseStatus>(sseStatus)
  const hadSseConnectedRef = useRef(sseStatus === 'connected')

  const botName = identity.name || 'Moss'
  const customBotPersona =
    identity.synced_from_slack &&
    botName.trim() !== '' &&
    !['moss', 'cc-moss'].includes(botName.trim().toLowerCase())
      ? botName.trim()
      : null

  useEffect(() => {
    if (typeof document !== 'undefined') {
      const pageLabel = DOCUMENT_TITLES[route.path]
      document.title = customBotPersona
        ? `cc-moss · ${pageLabel} (${customBotPersona})`
        : `cc-moss · ${pageLabel}`
    }
  }, [customBotPersona, route.path])

  const applyRouteTransition = useCallback((parsed: ParsedRoute) => {
    const prevPath = routePathRef.current
    if (!shouldAnimatePathChange(prevPath, parsed.path)) {
      setRoute(parsed)
      return
    }
    const prevIdx = ROUTE_ORDER[prevPath] ?? 0
    const nextIdx = ROUTE_ORDER[parsed.path] ?? 0
    const dir: NavTransitionDirection =
      nextIdx > prevIdx ? 'forward' : nextIdx < prevIdx ? 'backward' : 'fade'
    const supportsNativeVt =
      typeof document !== 'undefined' &&
      typeof (document as Document & { startViewTransition?: unknown }).startViewTransition ===
        'function'

    void runDirectionalViewTransition(dir, async () => {
      // Pre-warm the incoming route chunk (and Audit data) bounded to 160ms BEFORE flushSync
      // so View Transitions never snapshot `<RouteLoadingFallback />` and triple-flash.
      const chunkLoader = ROUTE_CHUNK_LOADERS[parsed.path]
      const prewarmTasks: Promise<unknown>[] = []
      if (chunkLoader) {
        prewarmTasks.push(chunkLoader().catch(() => {}))
      }
      if (parsed.path === '/status') {
        const nextStatusTab = new URLSearchParams(parsed.search).get('tab')
        if (nextStatusTab === 'audit') {
          prewarmTasks.push(prefetchAuditRoute(parsed.search).catch(() => {}))
        } else if (nextStatusTab === 'mesh') {
          prewarmTasks.push(loadMeshTopologyCanvas().catch(() => {}))
        }
      }
      if (prewarmTasks.length > 0) {
        await Promise.race([
          Promise.all(prewarmTasks),
          new Promise<void>((resolve) => window.setTimeout(resolve, 160)),
        ])
      }
      flushSync(() => {
        setRoute(parsed)
        setNavMotion((prev) => ({
          seq: prev.seq + 1,
          dir,
          fallback: !supportsNativeVt,
        }))
      })
      const mainEl = document.getElementById('console-main-content')
      if (mainEl) {
        mainEl.scrollTop = 0
      }
    })
  }, [])

  const navigate = useCallback(
    (href: string) => {
      const parsed = parseLocationHref(href)
      if (typeof window !== 'undefined') {
        const nextParams = new URLSearchParams(parsed.search)
        const activeDemo = import.meta.env.DEV
          ? new URLSearchParams(window.location.search).get('demo')
          : null
        if (activeDemo && !nextParams.has('demo')) {
          nextParams.set('demo', activeDemo)
        }
        const nextQuery = nextParams.toString()
        const normalizedPath = `${parsed.path}${nextQuery ? `?${nextQuery}` : ''}`
        const currentUrl = `${window.location.pathname}${window.location.search}`
        if (currentUrl !== normalizedPath || window.location.hash) {
          window.history.pushState({}, '', normalizedPath)
        }
      }
      applyRouteTransition(parsed)
    },
    [applyRouteTransition],
  )

  useEffect(() => {
    const sync = () => applyRouteTransition(readCurrentRoute())
    window.addEventListener('hashchange', sync)
    window.addEventListener('popstate', sync)
    return () => {
      window.removeEventListener('hashchange', sync)
      window.removeEventListener('popstate', sync)
    }
  }, [applyRouteTransition])

  const loadOverview = useCallback(async (options?: { silent?: boolean }) => {
    const silent = options?.silent ?? false
    overviewAbortRef.current?.abort()
    const controller = new AbortController()
    overviewAbortRef.current = controller

    if (!silent) {
      setOverviewLoading(true)
      setOverviewError(null)
    }
    try {
      const res = await api.getOverview(controller.signal)
      if (controller.signal.aborted) return
      setOverview(res)
      setOverviewError(null)
      const overviewSlackFallback = {
        ...(res.slack_enabled !== undefined ? { slack_enabled: res.slack_enabled } : {}),
        ...(res.slack_connected !== undefined ? { slack_connected: res.slack_connected } : {}),
      }
      const effectiveCaps = normalizeCapabilities(
        res.capabilities ?? {
          ...capabilitiesRef.current,
          ...overviewSlackFallback,
        },
        overviewSlackFallback,
      )
      const pending = effectiveCaps.slack_enabled ? res.kpis.slack_pending.value : 0
      setSlackPendingCount(pending)
      setStepUpSec(effectiveCaps.slack_enabled ? res.kpis.slack_pending.earliest_step_up_sec : null)
      if (!effectiveCaps.host_mode) {
        setActiveTodosCount(null)
      }
      prevPendingRef.current = pending
    } catch (err) {
      if (controller.signal.aborted) return
      if (!silent) {
        setOverviewError(formatConsoleError(err, '加载概览失败'))
      }
    } finally {
      if (overviewAbortRef.current === controller) {
        overviewAbortRef.current = null
      }
      if (!controller.signal.aborted && !silent) {
        setOverviewLoading(false)
      }
    }
  }, [])

  const scheduleSilentOverviewRefresh = useCallback(() => {
    if (typeof window === 'undefined') return
    if (overviewTimerRef.current !== null) {
      window.clearTimeout(overviewTimerRef.current)
    }
    overviewTimerRef.current = window.setTimeout(() => {
      overviewTimerRef.current = null
      void loadOverview({ silent: true })
    }, 150)
  }, [loadOverview])

  const scheduleSilentTodosCountRefresh = useCallback(() => {
    if (typeof window === 'undefined') return
    if (!capabilitiesRef.current.host_mode) {
      setActiveTodosCount(null)
      return
    }
    if (todosCountTimerRef.current !== null) {
      window.clearTimeout(todosCountTimerRef.current)
    }
    todosCountTimerRef.current = window.setTimeout(() => {
      todosCountTimerRef.current = null
      todosCountAbortRef.current?.abort()
      const controller = new AbortController()
      todosCountAbortRef.current = controller
      api
        .getTodos(controller.signal)
        .then((res) => {
          if (!controller.signal.aborted) {
            setActiveTodosCount(res.items.filter((t) => t.column !== 'done').length)
          }
        })
        .catch(() => {})
        .finally(() => {
          if (todosCountAbortRef.current === controller) {
            todosCountAbortRef.current = null
          }
        })
    }, 150)
  }, [])

  useEffect(() => {
    return () => {
      if (overviewTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(overviewTimerRef.current)
        overviewTimerRef.current = null
      }
      if (todosCountTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(todosCountTimerRef.current)
        todosCountTimerRef.current = null
      }
      overviewAbortRef.current?.abort()
      todosCountAbortRef.current?.abort()
    }
  }, [])

  useEffect(() => {
    return subscribeCsrfTokenChange((ev) => {
      if (ev.source === 'rotate') {
        reconnectSse()
      }
    })
  }, [reconnectSse])

  useEffect(() => {
    const prev = prevSseStatusRef.current
    prevSseStatusRef.current = sseStatus

    if (sseStatus === 'connected') {
      const wasDisconnected =
        hadSseConnectedRef.current && (prev === 'reconnecting' || prev === 'offline')
      hadSseConnectedRef.current = true
      if (wasDisconnected) {
        scheduleSilentOverviewRefresh()
        setRecoverySeq((seq) => seq + 1)
      }
    }
  }, [sseStatus, scheduleSilentOverviewRefresh])

  useMossEvents((event) => {
    const slackEnabled = capabilitiesRef.current.slack_enabled
    const nextPending = event.slack_pending_total ?? event.step_up_pending
    if (typeof nextPending === 'number') {
      if (!slackEnabled) {
        setSlackPendingCount(0)
        setStepUpSec(null)
        prevPendingRef.current = 0
      } else {
        const prevPending = prevPendingRef.current
        setSlackPendingCount(nextPending)
        if (prevPending !== null && nextPending > prevPending) {
          const delta = nextPending - prevPending
          notify.warning(`新增 ${delta} 项待确认动作`, {
            id: 'moss-slack-pending',
            description: '已发到 Slack 等你确认。',
            duration: 6500,
            action: {
              label: '去安全查看',
              onClick: () => navigate('/status?tab=audit&view=slack_pending'),
            },
          })
        }
        prevPendingRef.current = nextPending
        if (nextPending === 0 && event.earliest_step_up_sec === undefined) {
          setStepUpSec(null)
        }
      }
    }

    if (event.earliest_step_up_sec !== undefined) {
      setStepUpSec(slackEnabled ? event.earliest_step_up_sec : null)
    }

    if (event.kind === 'overview' || event.kind === 'step_up') {
      scheduleSilentOverviewRefresh()
    } else if (event.kind === 'audit' || event.kind === 'mesh') {
      if (routePathRef.current === '/') {
        scheduleSilentOverviewRefresh()
      }
    } else if (event.kind === 'todos') {
      if (!capabilitiesRef.current.host_mode) return
      if (routePathRef.current === '/') {
        scheduleSilentOverviewRefresh()
      }
      const onTodosTab =
        routePathRef.current === '/work' &&
        new URLSearchParams(routeSearchRef.current).get('tab') !== 'space'
      if (!onTodosTab) {
        scheduleSilentTodosCountRefresh()
      }
    }
  })

  const refreshIdentity = useCallback(async (signal?: AbortSignal) => {
    try {
      const id = await api.getIdentity(signal)
      if (!signal?.aborted) {
        setIdentity(id)
        setAvatarFailed(false)
      }
    } catch {
      // Non-fatal: keep existing identity state
    }
  }, [])

  useEffect(() => {
    let active = true
    const controller = new AbortController()
    const bootstrap = async () => {
      let hostMode = DEFAULT_FULL_CAPABILITIES.host_mode
      try {
        const session = await api.getAuthSession()
        if (active && session.port) setPort(session.port)
        if (active && session.capabilities) {
          const nextCaps = session.capabilities
          capabilitiesRef.current = normalizeCapabilities(nextCaps)
          setSessionCapabilities((prev) => (areCapabilitiesEqual(prev, nextCaps) ? prev : nextCaps))
          hostMode = nextCaps.host_mode
        }
      } catch {
        // Handled per-page
      }

      void refreshIdentity(controller.signal)

      if (hostMode) {
        api
          .getTodos(controller.signal)
          .then((res) => {
            if (active && !controller.signal.aborted) {
              setActiveTodosCount(res.items.filter((t) => t.column !== 'done').length)
            }
          })
          .catch(() => {})
      } else if (active) {
        setActiveTodosCount(null)
      }

      api
        .getRuntimeWatch(controller.signal)
        .then((res) => {
          if (active && !controller.signal.aborted) setWatchAlertCount(res.alert_count)
        })
        .catch(() => {})

      if (active) {
        await loadOverview()
      }
    }

    void bootstrap()

    // Idle-warm all lazy route bundles once initial paint settles so first-time clicks
    // across local localhost routes switch with zero Suspense fallback flash.
    const prewarmTimer = window.setTimeout(() => {
      if (!active) return
      for (const loader of Object.values(ROUTE_CHUNK_LOADERS)) {
        void loader?.().catch(() => {})
      }
      void loadMeshTopologyCanvas().catch(() => {})
    }, 350)

    return () => {
      active = false
      window.clearTimeout(prewarmTimer)
      controller.abort()
    }
  }, [loadOverview, refreshIdentity])

  const hasLiveCountdown = slackPendingCount > 0 && stepUpSec !== null && stepUpSec > 0
  useEffect(() => {
    if (!hasLiveCountdown) return
    const timer = window.setInterval(() => {
      setStepUpSec((prev) => (prev !== null && prev > 0 ? prev - 1 : 0))
    }, 1000)
    return () => window.clearInterval(timer)
  }, [hasLiveCountdown])

  const statusAlertCount = watchAlertCount + slackPendingCount

  const navGroups: readonly ConsoleNavGroup[] = useMemo(
    () => [
      {
        id: 'primary',
        items: [
          { id: 'overview', title: '近况', href: '/', icon: RiHomeSmile2Line },
          {
            id: 'work',
            title: '工作',
            href: '/work',
            icon: RiBriefcase4Line,
            badge:
              capabilities.host_mode && activeTodosCount !== null && activeTodosCount > 0
                ? activeTodosCount
                : undefined,
            badgeTone: 'primary',
            muted: isNavRouteGated('work', capabilities),
          },
          {
            id: 'memory',
            title: '记忆',
            href: '/memory',
            icon: RiBookOpenLine,
            muted: isNavRouteGated('memory', capabilities),
          },
          { id: 'team', title: '伙伴', href: '/team', icon: RiTeamLine },
          {
            id: 'status',
            title: '状态',
            href: '/status',
            icon: RiHeartPulseLine,
            badge: statusAlertCount > 0 ? statusAlertCount : undefined,
            badgeTone: 'amber',
          },
        ],
      },
    ],
    [activeTodosCount, statusAlertCount, capabilities],
  )

  const mobileTabs: readonly MobileNavTab[] = useMemo(
    () => [
      { id: 'overview', title: '近况', href: '/', icon: RiHomeSmile2Line },
      { id: 'work', title: '工作', href: '/work', icon: RiBriefcase4Line },
      { id: 'memory', title: '记忆', href: '/memory', icon: RiBookOpenLine },
      { id: 'team', title: '伙伴', href: '/team', icon: RiTeamLine },
      { id: 'status', title: '状态', href: '/status', icon: RiHeartPulseLine },
    ],
    [],
  )

  const routeParams = useMemo(() => new URLSearchParams(route.search), [route.search])
  const workInitialTab = ((): WorkTab | undefined => {
    const t = routeParams.get('tab')
    if (t === 'todos' || t === 'space') return t
    if (routeParams.get('folder')) return 'space'
    return undefined
  })()

  const handleWorkTabChange = useCallback((nextTab: WorkTab) => {
    if (typeof window === 'undefined') return
    const sp = new URLSearchParams(window.location.search)
    sp.set('tab', nextTab)
    if (nextTab !== 'space') {
      sp.delete('folder')
    }
    const qs = sp.toString()
    const nextUrl = `/work${qs ? `?${qs}` : ''}`
    window.history.replaceState({}, '', nextUrl)
    setRoute((prev) =>
      prev.path === '/work' ? { path: '/work', search: qs ? `?${qs}` : '' } : prev,
    )
  }, [])

  const spaceInitialFolder = routeParams.get('folder')
  const handleSpaceFolderChange = useCallback((nextFolderParam: string | null) => {
    if (typeof window === 'undefined') return
    const sp = new URLSearchParams(window.location.search)
    sp.set('tab', 'space')
    if (!nextFolderParam) {
      sp.delete('folder')
    } else {
      sp.set('folder', nextFolderParam)
    }
    const qs = sp.toString()
    const nextUrl = `/work${qs ? `?${qs}` : ''}`
    window.history.replaceState({}, '', nextUrl)
    setRoute((prev) =>
      prev.path === '/work' ? { path: '/work', search: qs ? `?${qs}` : '' } : prev,
    )
  }, [])

  const memoryInitialTab = ((): KnowledgeTab | undefined => {
    const t = routeParams.get('tab')
    if (t === 'memory' || t === 'persona') return t
    return undefined
  })()

  const handleMemoryTabChange = useCallback((nextTab: KnowledgeTab) => {
    if (typeof window === 'undefined') return
    const sp = new URLSearchParams(window.location.search)
    if (nextTab === 'memory') {
      sp.delete('tab')
    } else {
      sp.set('tab', nextTab)
    }
    const qs = sp.toString()
    const nextUrl = `/memory${qs ? `?${qs}` : ''}`
    window.history.replaceState({}, '', nextUrl)
    setRoute((prev) =>
      prev.path === '/memory' ? { path: '/memory', search: qs ? `?${qs}` : '' } : prev,
    )
  }, [])

  const teamInitialTab = ((): TeamTab | undefined => {
    const t = routeParams.get('tab')
    if (t === 'colleagues' || t === 'channels' || t === 'org') return t
    return undefined
  })()

  const handleTeamTabChange = useCallback((nextTab: TeamTab) => {
    if (typeof window === 'undefined') return
    const sp = new URLSearchParams(window.location.search)
    if (nextTab === 'org') {
      sp.delete('tab')
    } else {
      sp.set('tab', nextTab)
    }
    const qs = sp.toString()
    const nextUrl = `/team${qs ? `?${qs}` : ''}`
    window.history.replaceState({}, '', nextUrl)
    setRoute((prev) =>
      prev.path === '/team' ? { path: '/team', search: qs ? `?${qs}` : '' } : prev,
    )
  }, [])

  const auditInitialView = ((): AuditViewFilter | undefined => {
    const v = routeParams.get('view')
    if (
      v === 'all' ||
      v === 'security' ||
      v === 'isolation' ||
      v === 'patrol' ||
      v === 'delivery' ||
      v === 'slack_pending'
    ) {
      return v
    }
    return undefined
  })()

  const statusInitialTab = ((): StatusTab | undefined => {
    const t = routeParams.get('tab')
    if (t === 'watch' || t === 'mesh' || t === 'skills' || t === 'audit') return t
    if (auditInitialView !== undefined) return 'audit'
    return undefined
  })()

  const handleStatusTabChange = useCallback((nextTab: StatusTab) => {
    if (typeof window === 'undefined') return
    const sp = new URLSearchParams(window.location.search)
    sp.set('tab', nextTab)
    if (nextTab !== 'audit') {
      sp.delete('view')
    }
    const qs = sp.toString()
    const nextUrl = `/status${qs ? `?${qs}` : ''}`
    window.history.replaceState({}, '', nextUrl)
    setRoute((prev) =>
      prev.path === '/status' ? { path: '/status', search: qs ? `?${qs}` : '' } : prev,
    )
  }, [])

  const handleOpenHomeFinder = useCallback(async () => {
    try {
      await api.openKnowledgeFinder()
      notify.success('已在 Finder 中打开我的家目录')
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('打开 Finder 失败', {
        description: formatConsoleError(err, '请检查本地文件系统访问权限'),
      })
    }
  }, [])

  const handleReauthenticate = useCallback(async () => {
    setReauthChecking(true)
    try {
      const session = await api.getAuthSession(true)
      if (session.port) setPort(session.port)
      if (session.capabilities) {
        const nextCaps = session.capabilities
        capabilitiesRef.current = normalizeCapabilities(nextCaps)
        setSessionCapabilities((prev) => (areCapabilitiesEqual(prev, nextCaps) ? prev : nextCaps))
      }
      clearAuthExpired()
      reconnectSse()
      void refreshIdentity()
      await loadOverview()
      setRecoverySeq((seq) => seq + 1)
    } catch {
      // Keep the inline auth-expired ErrorState visible without popping a duplicate toast.
    } finally {
      setReauthChecking(false)
    }
  }, [loadOverview, reconnectSse, refreshIdentity])

  const handleRefreshOverview = useCallback(() => loadOverview(), [loadOverview])
  const handleOpenSwitches = useCallback(() => setSwitchesOpen(true), [])

  const handleProbeOverview = useCallback(async () => {
    await loadOverview({ silent: true })
  }, [loadOverview])

  const handleRefreshQuota = useCallback(async (): Promise<AgyQuotaRefreshResponse> => {
    setQuotaRefreshing(true)
    try {
      const res = await api.refreshAgyQuota()
      setOverview((prev) => (prev ? { ...prev, quota_hibernation: res.hibernation } : prev))
      scheduleSilentOverviewRefresh()
      return res
    } finally {
      setQuotaRefreshing(false)
    }
  }, [scheduleSilentOverviewRefresh])

  const handleNetworkUnfrozen = useCallback(() => {
    scheduleSilentOverviewRefresh()
    setRecoverySeq((seq) => seq + 1)
  }, [scheduleSilentOverviewRefresh])

  const showAvatarImage = identity.has_avatar && !avatarFailed
  const { refreshing: globalRefreshing, hasHandler: hasGlobalRefresh } = useDashboardRefreshState()

  const routeLayoutDefaults = resolveRouteLayoutDefaults(route)
  const resolvedLayoutMode = chrome.layoutMode ?? routeLayoutDefaults.layoutMode
  const resolvedContentPadding = chrome.contentPadding ?? routeLayoutDefaults.contentPadding

  return (
    <CapabilitiesProvider capabilities={capabilities}>
      <NetworkProvider
        daemonNetwork={overview?.network}
        onProbe={handleProbeOverview}
        onUnfrozen={handleNetworkUnfrozen}
      >
      <ConsoleShell
        variant="inset"
        sidebarSize="compact"
        layoutMode={resolvedLayoutMode}
        contentMaxWidth={chrome.contentMaxWidth ?? 'full'}
        contentPadding={resolvedContentPadding}
        appName={botName}
        pathname={route.path}
        navGroups={navGroups}
        mobileTabs={mobileTabs}
        onNavigate={navigate}
        loading={globalRefreshing || (route.path === '/' && overviewLoading)}
        loadingVariant="beam"
        loadingPreset="brand"
        topBanner={
          <>
            <NetworkFreezeBanner />
            {route.path !== '/' && isQuotaHibernating(overview?.quota_hibernation) && (
              <QuotaHibernateStage
                hibernation={overview!.quota_hibernation!}
                variant="banner"
                botName={botName}
                refreshing={quotaRefreshing}
                onRefreshQuota={handleRefreshQuota}
                onNavigate={navigate}
              />
            )}
          </>
        }
        sidebarHeader={({ collapsed }) => {
          const brandButton = (
            <button
              type="button"
              data-slot="moss-brand-identity"
              aria-label={`${botName}，返回近况`}
              onClick={() => navigate('/')}
              className={[
                'group flex min-w-0 cursor-pointer items-center rounded-[var(--r-control-sm)] py-0.5 text-left outline-none transition-transform duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:ring-2 focus-visible:ring-brand-focus',
                collapsed ? 'justify-center' : 'w-full gap-2',
              ].join(' ')}
            >
              <div className="relative size-7 shrink-0">
                {showAvatarImage ? (
                  <img
                    src={identity.avatar_url || '/api/v1/identity/avatar'}
                    alt={botName}
                    onError={() => setAvatarFailed(true)}
                    className="size-7 rounded-[8px] border border-border/80 object-cover shadow-2xs transition-transform duration-150 delay-0 group-hover:scale-[1.04] group-hover:delay-[90ms]"
                  />
                ) : (
                  <CcMossIcon className="block size-7 shrink-0 drop-shadow-[0_2px_6px_rgba(255,90,60,0.22)] transition-transform duration-150 delay-0 group-hover:scale-[1.04] group-hover:delay-[90ms]" />
                )}
                {identity.online && capabilities.slack_enabled && (
                  <span
                    aria-label="Slack App 在线"
                    className="absolute -right-0.5 -bottom-0.5 size-2 rounded-full border-[1.5px] border-sidebar bg-moss"
                  />
                )}
              </div>
              {!collapsed && (
                <span className="truncate font-brand text-[15px] font-bold tracking-[-0.025em] text-sidebar-foreground">
                  {botName}
                </span>
              )}
            </button>
          )
          return collapsed ? (
            <MossTooltip side="right" content={botName}>
              {brandButton}
            </MossTooltip>
          ) : (
            brandButton
          )
        }}
        sidebarFooter={({ collapsed, isMobile }) =>
          isMobile ? (
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                data-slot="sidebar-switches-trigger"
                onClick={() => setSwitchesOpen(true)}
                className="inline-flex h-9 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-border-control enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiEqualizerLine className="size-4 text-muted-foreground" aria-hidden="true" />
                <span>运行开关</span>
              </button>
              <button
                type="button"
                data-slot="sidebar-finder-trigger"
                onClick={() => void handleOpenHomeFinder()}
                className="inline-flex h-9 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-border-control enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiFolderOpenLine className="size-4 text-muted-foreground" aria-hidden="true" />
                <span>家目录</span>
              </button>
            </div>
          ) : collapsed ? (
            <div className="flex flex-col items-center gap-1.5">
              <MossTooltip side="right" content="运行开关">
                <button
                  type="button"
                  data-slot="sidebar-switches-trigger"
                  aria-label="运行开关"
                  onClick={() => setSwitchesOpen(true)}
                  className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-muted hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiEqualizerLine className="size-4" aria-hidden="true" />
                </button>
              </MossTooltip>
              <MossTooltip side="right" content="在 Finder 中打开家目录">
                <button
                  type="button"
                  data-slot="sidebar-finder-trigger"
                  aria-label="在 Finder 中打开家目录"
                  onClick={() => void handleOpenHomeFinder()}
                  className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-muted hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiFolderOpenLine className="size-4" aria-hidden="true" />
                </button>
              </MossTooltip>
            </div>
          ) : (
            <div
              data-slot="sidebar-utility-dock"
              className="grid grid-cols-2 gap-1 rounded-[var(--r-control)] border border-sidebar-border bg-surface-stage p-1"
            >
              <MossTooltip side="top" content="运行开关">
                <button
                  type="button"
                  data-slot="sidebar-switches-trigger"
                  aria-label="运行开关"
                  onClick={() => setSwitchesOpen(true)}
                  className="inline-flex h-7.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,box-shadow,transform] duration-150 ease-out hover:bg-card hover:text-foreground hover:shadow-[var(--shadow-sm)] enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiEqualizerLine className="size-4" aria-hidden="true" />
                </button>
              </MossTooltip>
              <MossTooltip side="top" content="在 Finder 中打开家目录">
                <button
                  type="button"
                  data-slot="sidebar-finder-trigger"
                  aria-label="在 Finder 中打开家目录"
                  onClick={() => void handleOpenHomeFinder()}
                  className="inline-flex h-7.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,box-shadow,transform] duration-150 ease-out hover:bg-card hover:text-foreground hover:shadow-[var(--shadow-sm)] enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                >
                  <RiFolderOpenLine className="size-4" aria-hidden="true" />
                </button>
              </MossTooltip>
            </div>
          )
        }
        headerLeft={
          <h1 className="m-0 font-display text-[16px] font-semibold leading-tight tracking-[-0.02em] text-foreground">
            {PAGE_TITLES[route.path]}
          </h1>
        }
        headerCenter={
          chrome.center ? (
            <div className="flex min-w-0 flex-1 items-center overflow-hidden">{chrome.center}</div>
          ) : undefined
        }
        headerRight={
          <>
            {chrome.right}
            {chrome.right && (
              <span className="mx-0.5 hidden h-4 w-px shrink-0 bg-border sm:inline-block" aria-hidden="true" />
            )}
            <HeaderSpotlightTrigger />
            {hasGlobalRefresh && (
              <span className="mx-0.5 hidden h-4 w-px shrink-0 bg-border sm:inline-block" aria-hidden="true" />
            )}
            <div className="flex items-center">
              <HeaderRefreshWithFreeze />
            </div>
            <span className="mx-0.5 hidden h-4 w-px shrink-0 bg-border sm:inline-block" aria-hidden="true" />
            <StatusCapsule
              botName={botName}
              overview={overview}
              sseStatus={sseStatus}
              slackPendingCount={slackPendingCount}
              stepUpSec={stepUpSec}
              port={port}
              loading={overviewLoading}
              onRefresh={handleRefreshOverview}
              onOpenSwitches={handleOpenSwitches}
              onNavigate={navigate}
            />
          </>
        }
      >
        <div
          key={navMotion.fallback ? `${route.path}-${navMotion.seq}` : 'active-route-canvas'}
          className={[
            resolvedLayoutMode === 'fixed' ? 'flex min-h-0 min-w-0 flex-1 flex-col' : '',
            navMotion.fallback && navMotion.seq > 0
              ? navMotion.dir === 'backward'
                ? 'larry-page-enter-backward'
                : navMotion.dir === 'fade'
                  ? 'larry-page-enter-fade'
                  : 'larry-page-enter-forward'
              : '',
          ]
            .filter(Boolean)
            .join(' ') || undefined}
        >
          <ErrorBoundary resetKey={`${route.path}${route.search}`} title="页面渲染异常">
            {authExpired ? (
              <ConsoleErrorState
                variant="page"
                kind="auth"
                retrying={reauthChecking}
                onReauthenticate={() => void handleReauthenticate()}
              />
            ) : (
              <Suspense fallback={<RouteLoadingFallback path={route.path} search={route.search} />}>
              {route.path === '/' && (
                <OverviewPage
                  data={overview}
                  loading={overviewLoading}
                  error={overviewError}
                  botName={botName}
                  identity={identity}
                  stepUpSec={stepUpSec}
                  livePendingCount={slackPendingCount}
                  quotaRefreshing={quotaRefreshing}
                  onRefresh={handleRefreshOverview}
                  onRefreshQuota={handleRefreshQuota}
                  onRefreshIdentity={refreshIdentity}
                  onNavigate={navigate}
                />
              )}
              {route.path === '/work' && (
                <WorkPage
                  botName={botName}
                  initialTab={workInitialTab}
                  initialFolder={spaceInitialFolder}
                  activeTodosCount={activeTodosCount}
                  refreshSeq={recoverySeq}
                  onTabChange={handleWorkTabChange}
                  onFolderParamChange={handleSpaceFolderChange}
                  onTodosCountChange={setActiveTodosCount}
                  onNavigate={navigate}
                />
              )}
              {route.path === '/memory' && (
                <KnowledgePage
                  botName={botName}
                  identity={identity}
                  initialTab={memoryInitialTab}
                  onTabChange={handleMemoryTabChange}
                  onRefreshIdentity={refreshIdentity}
                />
              )}
              {route.path === '/team' && (
                <TeamPage
                  botName={botName}
                  initialTab={teamInitialTab}
                  refreshSeq={recoverySeq}
                  onTabChange={handleTeamTabChange}
                />
              )}
              {route.path === '/status' && (
                <StatusPage
                  botName={botName}
                  initialTab={statusInitialTab}
                  auditInitialView={auditInitialView}
                  watchAlertCount={watchAlertCount}
                  slackPendingCount={slackPendingCount}
                  refreshSeq={recoverySeq}
                  quotaRefreshing={quotaRefreshing}
                  onRefreshQuota={handleRefreshQuota}
                  onTabChange={handleStatusTabChange}
                  onAlertCountChange={setWatchAlertCount}
                />
              )}
              </Suspense>
            )}
          </ErrorBoundary>
        </div>
      </ConsoleShell>

      <RuntimeSwitchesSheet
        botName={botName}
        open={switchesOpen}
        onOpenChange={setSwitchesOpen}
      />
      <ConsoleSpotlight currentPath={route.path} currentSearch={route.search} onNavigate={navigate} />
      <MossToaster theme={theme} />
    </NetworkProvider>
    </CapabilitiesProvider>
  )
}

export function App() {
  return (
    <MossTooltipProvider>
      <DashboardRefreshProvider>
        <PageChromeProvider>
          <PageSearchProvider>
            <ConsoleAppInner />
          </PageSearchProvider>
        </PageChromeProvider>
      </DashboardRefreshProvider>
    </MossTooltipProvider>
  )
}
