import {
  RiArrowLeftDownLine,
  RiArrowRightUpLine,
  RiErrorWarningLine,
  RiFlashlightLine,
  RiInboxArchiveLine,
  RiLoader4Line,
  RiLock2Line,
  RiLockUnlockLine,
  RiMacbookLine,
  RiPulseLine,
  RiRefreshLine,
  RiSendPlane2Line,
  RiServerLine,
  RiShieldCheckLine,
  RiSparkling2Line,
} from '@remixicon/react'
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
} from 'react'
import { useNetworkFreeze } from '../../components/NetworkContext'
import {
  DetailSheet,
  formatConsoleError,
  MossTooltip,
  StatusPill,
  useComposingKeyGuard,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { formatRelativeTime } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type {
  MeshPeerNode,
  MeshPeerSendResponse,
  MeshPeerSessionsResponse,
  MeshRecentEvent,
  MeshRemoteSession,
  MeshTopologyResponse,
} from '../../lib/types'
import {
  computeMeshHudReadiness,
  formatShortAppVersion,
  hasPeerTelemetry,
  MESH_LOCAL_NODE_ID,
  resolvePeerLinkMeta,
  resolvePeerRouteInfo,
  resolveReadinessLabel,
  resolveZoneMeta,
} from './meshLayout'
import { renderZoneIcon } from './MeshNodes'

export interface MeshNodeDrawerProps {
  open: boolean
  nodeId: string | null
  data: MeshTopologyResponse
  onClose: () => void
  onRefresh: () => Promise<void> | void
  onRefreshTopology?: () => Promise<void> | void
}

function buildSmoothSparkPath(points: readonly (readonly [number, number])[]): string {
  if (points.length === 0) return ''
  if (points.length === 1) return `M ${points[0]![0]} ${points[0]![1]}`
  let d = `M ${points[0]![0]} ${points[0]![1]}`
  for (let i = 1; i < points.length; i++) {
    const prev = points[i - 1]!
    const curr = points[i]!
    const midX = Number(((prev[0] + curr[0]) / 2).toFixed(1))
    d += ` C ${midX} ${prev[1]}, ${midX} ${curr[1]}, ${curr[0]} ${curr[1]}`
  }
  return d
}

function resolveTransportLabel(transport: string): string {
  const lower = transport.toLowerCase()
  if (lower === 'ws' || lower === 'websocket') return 'WS'
  if (lower === 'ssh') return 'SSH'
  if (lower === 'queued' || lower === 'outbox' || lower === 'buffered') return '队列'
  return transport.toUpperCase()
}

function resolveOutcomeDotClass(outcome: string): string {
  const lower = outcome.toLowerCase()
  if (lower === 'accepted' || lower === 'ok' || lower === 'delivered') return 'bg-moss'
  if (lower === 'queued') return 'bg-amber'
  return 'bg-crimson'
}

function resolveOutcomeLabel(outcome: string): string {
  const lower = outcome.toLowerCase()
  if (lower === 'accepted' || lower === 'ok' || lower === 'delivered') return '已投递'
  if (lower === 'queued') return '已暂存'
  if (lower === 'rejected') return '已拒绝'
  return '投递异常'
}

export function formatPeerSessionsTransportMeta(
  res: Pick<MeshPeerSessionsResponse, 'ok' | 'transport' | 'rtt_ms' | 'hop_count' | 'via_hub'>,
): string | null {
  if (!res.ok || res.transport === 'none') return null
  const rttPart =
    typeof res.rtt_ms === 'number' && Number.isFinite(res.rtt_ms)
      ? `${Math.max(0, Math.round(res.rtt_ms))}ms`
      : null
  const viaHub = res.via_hub?.trim() || null
  if (viaHub && res.hop_count >= 2) {
    return [`经 ${viaHub}`, `${res.hop_count} 跳`, rttPart].filter(Boolean).join(' · ')
  }
  if (res.hop_count >= 2) {
    return [resolveTransportLabel(res.transport), `${res.hop_count} 跳`, rttPart]
      .filter(Boolean)
      .join(' · ')
  }
  return [resolveTransportLabel(res.transport), rttPart].filter(Boolean).join(' · ')
}

export function resolveRemoteSessionDot(
  session: Pick<MeshRemoteSession, 'status' | 'activity' | 'busy' | 'attention'>,
): { dotClass: string; label: string; pulsing: boolean } {
  const activity = (session.activity || '').trim().toLowerCase()
  const status = (session.status || '').trim().toLowerCase()
  if (activity === 'waiting' || (status === 'running' && Boolean(session.attention))) {
    return { dotClass: 'bg-amber', label: '等待中', pulsing: false }
  }
  if (activity === 'working' || (status === 'running' && session.busy && activity !== 'idle')) {
    return {
      dotClass: 'bg-moss larry-dot-breathe motion-reduce:animate-none',
      label: '工作中',
      pulsing: true,
    }
  }
  if (activity === 'idle' || status === 'running') {
    return { dotClass: 'bg-moss', label: '待命', pulsing: false }
  }
  if (activity === 'closed' || status === 'closed') {
    return { dotClass: 'bg-muted-foreground/45', label: '已关闭', pulsing: false }
  }
  return { dotClass: 'bg-muted-foreground/55', label: '已中断', pulsing: false }
}

export function formatRemoteSessionAgent(agent: string): { label: string; toneClass: string } {
  const lower = (agent || '').trim().toLowerCase()
  if (lower.includes('agy') || lower.includes('antigravity') || lower.includes('gemini')) {
    return {
      label: 'AGY',
      toneClass: 'border-indigo-border/70 bg-indigo-soft/75 text-indigo-ink',
    }
  }
  if (lower.includes('claude')) {
    return {
      label: 'Claude',
      toneClass: 'border-primary-border/70 bg-primary-soft/75 text-primary-ink',
    }
  }
  return {
    label: agent.trim() || 'Agent',
    toneClass: 'border-border bg-surface-stage text-muted-foreground',
  }
}

export function formatPeerSendSuccessToast(
  peer: string,
  sessionName: string,
  res: Pick<MeshPeerSendResponse, 'delivered' | 'queued' | 'rtt_ms'>,
): { title: string; description?: string } {
  if (res.delivered) {
    if (typeof res.rtt_ms === 'number' && Number.isFinite(res.rtt_ms)) {
      return {
        title: `已直达 ${peer} · ${sessionName}（${Math.max(0, Math.round(res.rtt_ms))}ms）`,
      }
    }
    return { title: `已直达 ${peer} · ${sessionName}` }
  }
  if (res.queued) {
    return {
      title: '已入暂存队列，对端上线后自动送达',
      description: `${peer} · ${sessionName}`,
    }
  }
  return { title: `已发送至 ${peer} · ${sessionName}` }
}

function isAbortLikeError(err: unknown): boolean {
  return Boolean(
    err && typeof err === 'object' && (err as { name?: unknown }).name === 'AbortError',
  )
}

function RemoteSessionsSection({
  peer,
  isFrozen,
  onRefreshTopology,
}: Readonly<{
  peer: MeshPeerNode
  isFrozen: boolean
  onRefreshTopology?: () => Promise<void> | void
}>) {
  const [result, setResult] = useState<MeshPeerSessionsResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [refreshing, setRefreshing] = useState(false)
  const [activeSlotId, setActiveSlotId] = useState<string | null>(null)
  const [draftBody, setDraftBody] = useState('')
  const [urgent, setUrgent] = useState(false)
  const [sending, setSending] = useState(false)

  const abortRef = useRef<AbortController | null>(null)
  const composerInputRef = useRef<HTMLInputElement | null>(null)
  const peerMetaRef = useRef({
    zone: peer.zone,
    hopCount: peer.hop_count,
    viaHub: peer.via_hub,
  })
  peerMetaRef.current = {
    zone: peer.zone,
    hopCount: peer.hop_count,
    viaHub: peer.via_hub,
  }
  const imeGuard = useComposingKeyGuard()

  const canSend = peer.allow_outbound === true

  const loadSessions = useCallback(
    async (mode: 'initial' | 'refresh') => {
      abortRef.current?.abort()
      const controller = new AbortController()
      abortRef.current = controller

      if (mode === 'initial') {
        setLoading(true)
      }
      setRefreshing(true)

      try {
        const res = await api.getMeshPeerSessions(peer.peer, undefined, controller.signal)
        if (controller.signal.aborted) return
        setResult(res)
        if (!res.ok) {
          setActiveSlotId(null)
        } else {
          setActiveSlotId((curr) =>
            curr && res.sessions.some((s) => s.slot_id === curr) ? curr : null,
          )
        }
      } catch (err) {
        if (controller.signal.aborted || isAbortLikeError(err)) return
        const meta = peerMetaRef.current
        setResult({
          ok: false,
          peer: peer.peer,
          zone: meta.zone,
          transport: 'none',
          rtt_ms: null,
          hop_count: Math.max(1, meta.hopCount || 1),
          via_hub: meta.viaHub,
          sessions: [],
          error: formatConsoleError(err, '对端离线或版本较旧'),
        })
      } finally {
        if (abortRef.current === controller) {
          abortRef.current = null
        }
        if (!controller.signal.aborted) {
          setLoading(false)
          setRefreshing(false)
        }
      }
    },
    [peer.peer],
  )

  useEffect(() => {
    void loadSessions('initial')
    return () => {
      abortRef.current?.abort()
      abortRef.current = null
    }
  }, [loadSessions])

  useEffect(() => {
    if (!canSend && activeSlotId !== null) {
      setActiveSlotId(null)
    }
  }, [canSend, activeSlotId])

  useEffect(() => {
    if (!activeSlotId) return
    const raf = window.requestAnimationFrame(() => {
      const input = composerInputRef.current
      if (!input) return
      input.focus({ preventScroll: true })
      input.scrollIntoView({ block: 'nearest' })
    })
    return () => window.cancelAnimationFrame(raf)
  }, [activeSlotId])

  const handleToggleComposer = useCallback(
    (slotId: string) => {
      if (!canSend) return
      setActiveSlotId((prev) => {
        if (prev === slotId) return null
        setDraftBody('')
        setUrgent(false)
        return slotId
      })
    },
    [canSend],
  )

  const handleSubmitMessage = useCallback(
    async (event: FormEvent<HTMLFormElement>, session: MeshRemoteSession) => {
      event.preventDefault()
      if (!canSend || sending || isFrozen) return
      const trimmed = draftBody.trim()
      if (!trimmed) return

      setSending(true)
      try {
        const res = await api.sendMeshPeerMessage(peer.peer, {
          slot: session.slot_id,
          body: trimmed.slice(0, 4000),
          ...(urgent ? { urgent: true } : {}),
        })
        if (res.ok) {
          const toast = formatPeerSendSuccessToast(peer.peer, session.name, res)
          notify.success(
            toast.title,
            toast.description ? { description: toast.description } : undefined,
          )
          setDraftBody('')
          setUrgent(false)
          setActiveSlotId(null)
          void Promise.resolve(onRefreshTopology?.())
        } else {
          notify.error('消息发送失败', {
            description: res.error?.trim() || '请稍后重试',
          })
        }
      } catch (err) {
        if (isNetworkFrozenError(err)) return
        notify.error('消息发送失败', {
          description: formatConsoleError(err, '请稍后重试'),
        })
      } finally {
        setSending(false)
      }
    },
    [canSend, sending, isFrozen, draftBody, urgent, peer.peer, onRefreshTopology],
  )

  const handleComposerKeyDown = useCallback(
    (event: KeyboardEvent<HTMLInputElement>) => {
      if (event.key === 'Enter' && imeGuard.isGuardedKey(event)) {
        event.preventDefault()
        return
      }
      if (event.key === 'Escape' && !imeGuard.isGuardedKey(event)) {
        event.preventDefault()
        event.stopPropagation()
        setActiveSlotId(null)
        setDraftBody('')
        setUrgent(false)
      }
    },
    [imeGuard],
  )

  const sessions = result?.ok ? result.sessions : []
  const transportMeta = result ? formatPeerSessionsTransportMeta(result) : null

  return (
    <section
      aria-label="远端会话"
      data-slot="mesh-remote-sessions-section"
      className="space-y-2.5 border-b border-border/75 pb-4"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="shrink-0 text-xs font-semibold text-foreground">远端会话</span>
          {result?.ok && (
            <span
              data-slot="mesh-remote-sessions-count"
              className="inline-flex shrink-0 items-center rounded-full border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-xs leading-4 font-semibold text-foreground tabular-nums"
            >
              {sessions.length}
            </span>
          )}
        </div>

        <div className="flex min-w-0 items-center gap-1.5">
          {transportMeta && (
            <MossTooltip content={transportMeta}>
              <span
                data-slot="mesh-remote-sessions-transport"
                className="max-w-[196px] truncate rounded-full border border-border bg-surface-stage px-2 py-0.5 font-mono text-xs leading-4 text-muted-foreground tabular-nums"
              >
                {transportMeta}
              </span>
            </MossTooltip>
          )}
          <MossTooltip content="刷新远端会话">
            <button
              type="button"
              data-slot="mesh-remote-sessions-refresh-btn"
              aria-label="刷新远端会话"
              disabled={refreshing || isFrozen}
              onClick={() => void loadSessions('refresh')}
              className="inline-flex size-6.5 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.95] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none motion-reduce:active:scale-100"
            >
              <RiRefreshLine
                className={[
                  'size-3.5',
                  refreshing && 'animate-spin motion-reduce:animate-none',
                ]
                  .filter(Boolean)
                  .join(' ')}
                aria-hidden="true"
              />
            </button>
          </MossTooltip>
        </div>
      </div>

      {loading && result === null ? (
        <div
          aria-busy="true"
          aria-label="远端会话加载中"
          data-slot="mesh-remote-sessions-loading"
          className="divide-y divide-border/75 border-y border-border/75"
        >
          {[0, 1].map((idx) => (
            <div key={idx} className="flex items-center justify-between gap-2.5 py-2.5">
              <div className="flex min-w-0 flex-1 items-center gap-2">
                <span className="larry-shimmer size-2 shrink-0 rounded-full" />
                <span className="larry-shimmer h-3.5 w-28 rounded" />
                <span className="larry-shimmer h-4.5 w-11 rounded-full" />
              </div>
              <span className="larry-shimmer h-3.5 w-16 rounded" />
            </div>
          ))}
        </div>
      ) : result && !result.ok ? (
        <p
          data-slot="mesh-remote-sessions-offline"
          className="m-0 border-t border-border/75 py-3.5 text-xs text-muted-foreground"
        >
          暂无法实时拉取（{result.error?.trim() || '对端离线或版本较旧'}）
        </p>
      ) : sessions.length === 0 ? (
        <p
          data-slot="mesh-remote-sessions-empty"
          className="m-0 border-t border-border/75 py-3.5 text-xs text-muted-foreground"
        >
          暂无活跃会话
        </p>
      ) : (
        <ul
          data-slot="mesh-remote-sessions-list"
          className={[
            'm-0 list-none divide-y divide-border/75 border-y border-border/75 p-0',
            sessions.length > 8 &&
              'scrollbar-slim max-h-[344px] overflow-y-auto overscroll-contain',
          ]
            .filter(Boolean)
            .join(' ')}
        >
          {sessions.map((session) => {
            const dot = resolveRemoteSessionDot(session)
            const agentMeta = formatRemoteSessionAgent(session.agent)
            const isComposerOpen = canSend && activeSlotId === session.slot_id
            const cwdLabel = session.cwd_label?.trim() || null

            return (
              <li
                key={session.slot_id}
                data-slot="mesh-remote-session-row"
                data-slot-id={session.slot_id}
                className="py-2"
              >
                <div className="flex items-center justify-between gap-2 text-xs">
                  {canSend ? (
                    <button
                      type="button"
                      aria-expanded={isComposerOpen}
                      aria-label={`给 ${session.name} 发消息`}
                      onClick={() => handleToggleComposer(session.slot_id)}
                      className="group flex min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-[var(--r-control-sm)] py-0.5 text-left transition-colors duration-150 hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30 motion-reduce:transition-none"
                    >
                      <span
                        aria-label={dot.label}
                        className={['size-2 shrink-0 rounded-full', dot.dotClass].join(' ')}
                      />
                      <span className="min-w-0 truncate font-medium text-foreground transition-colors duration-150 group-hover:text-primary-ink motion-reduce:transition-none">
                        {session.name}
                      </span>
                      <span
                        className={[
                          'shrink-0 rounded-full border px-1.5 py-0.5 text-xs leading-4 font-medium',
                          agentMeta.toneClass,
                        ].join(' ')}
                      >
                        {agentMeta.label}
                      </span>
                    </button>
                  ) : (
                    <div className="flex min-w-0 flex-1 items-center gap-2 py-0.5">
                      <span
                        aria-label={dot.label}
                        className={['size-2 shrink-0 rounded-full', dot.dotClass].join(' ')}
                      />
                      <span className="min-w-0 truncate font-medium text-foreground">
                        {session.name}
                      </span>
                      <span
                        className={[
                          'shrink-0 rounded-full border px-1.5 py-0.5 text-xs leading-4 font-medium',
                          agentMeta.toneClass,
                        ].join(' ')}
                      >
                        {agentMeta.label}
                      </span>
                    </div>
                  )}

                  <div className="flex shrink-0 items-center gap-1.5">
                    {cwdLabel && (
                      <MossTooltip content={cwdLabel}>
                        <span className="max-w-[96px] truncate font-mono text-xs text-muted-foreground">
                          {cwdLabel}
                        </span>
                      </MossTooltip>
                    )}

                    {canSend && (
                      <MossTooltip content={isComposerOpen ? '收起输入框' : '发消息'}>
                        <button
                          type="button"
                          data-slot="mesh-remote-session-send-btn"
                          aria-label={
                            isComposerOpen
                              ? `收起 ${session.name} 消息框`
                              : `给 ${session.name} 发消息`
                          }
                          aria-expanded={isComposerOpen}
                          onClick={() => handleToggleComposer(session.slot_id)}
                          className={[
                            'inline-flex size-6.5 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] transition-[background-color,color,transform] duration-150 ease-out enabled:active:scale-[0.94] motion-reduce:transition-none motion-reduce:active:scale-100',
                            isComposerOpen
                              ? 'bg-primary-soft text-primary-ink'
                              : 'text-muted-foreground hover:bg-primary-soft hover:text-primary-ink',
                          ].join(' ')}
                        >
                          <RiSendPlane2Line className="size-3.5" aria-hidden="true" />
                        </button>
                      </MossTooltip>
                    )}
                  </div>
                </div>

                {isComposerOpen && (
                  <form
                    data-slot="mesh-remote-session-composer"
                    onSubmit={(event) => void handleSubmitMessage(event, session)}
                    className="larry-swap-in mt-2 flex items-center gap-1.5 rounded-[var(--r-control)] border border-border-control bg-card px-2 py-1 focus-within:border-primary focus-within:ring-2 focus-within:ring-primary/20 motion-reduce:animate-none"
                  >
                    <input
                      ref={composerInputRef}
                      type="text"
                      data-slot="mesh-remote-session-input"
                      maxLength={4000}
                      disabled={sending || isFrozen}
                      value={draftBody}
                      onChange={(event) => setDraftBody(event.target.value)}
                      onCompositionStart={imeGuard.onCompositionStart}
                      onCompositionEnd={imeGuard.onCompositionEnd}
                      onKeyDown={handleComposerKeyDown}
                      placeholder={`给 ${session.name} 发一条跨机消息…`}
                      aria-label={`给 ${session.name} 发一条跨机消息`}
                      className="min-w-0 flex-1 border-0 bg-transparent py-1 text-xs text-foreground placeholder:text-muted-foreground/75 focus:outline-none disabled:cursor-not-allowed disabled:opacity-55"
                    />

                    <MossTooltip content={urgent ? '已开启紧急优先投递' : '切换为紧急优先投递'}>
                      <button
                        type="button"
                        data-slot="mesh-remote-session-urgent-btn"
                        aria-pressed={urgent}
                        aria-label="紧急"
                        disabled={sending || isFrozen}
                        onClick={() => setUrgent((prev) => !prev)}
                        className={[
                          'inline-flex h-6 shrink-0 cursor-pointer items-center gap-0.5 rounded-full border px-2 text-xs leading-none transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.95] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none motion-reduce:active:scale-100',
                          urgent
                            ? 'border-amber-border bg-amber-soft font-semibold text-amber-ink'
                            : 'border-border bg-surface-stage font-medium text-muted-foreground hover:border-border-control hover:text-foreground',
                        ].join(' ')}
                      >
                        <RiFlashlightLine className="size-3 shrink-0" aria-hidden="true" />
                        <span>紧急</span>
                      </button>
                    </MossTooltip>

                    <MossTooltip content="发送">
                      <button
                        type="submit"
                        data-slot="mesh-remote-session-submit-btn"
                        aria-label="发送消息"
                        disabled={sending || isFrozen || !draftBody.trim()}
                        className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] bg-primary text-primary-foreground transition-[opacity,transform] duration-150 ease-out hover:opacity-92 enabled:active:scale-[0.94] disabled:cursor-not-allowed disabled:opacity-45 motion-reduce:transition-none motion-reduce:active:scale-100"
                      >
                        {sending ? (
                          <RiLoader4Line
                            className="size-3.5 animate-spin motion-reduce:animate-none"
                            aria-hidden="true"
                          />
                        ) : (
                          <RiSendPlane2Line className="size-3.5" aria-hidden="true" />
                        )}
                      </button>
                    </MossTooltip>
                  </form>
                )}
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}

function RttSparklineSection({
  samples,
  currentRtt,
  tone,
}: Readonly<{
  samples: readonly number[]
  currentRtt: number | null
  tone: 'moss' | 'indigo' | 'amber' | 'neutral'
}>) {
  const uid = useId().replaceAll(':', '')
  const areaGradId = `mesh-rtt-area-${uid}`

  const validSamples = useMemo(
    () => samples.filter((v) => Number.isFinite(v) && v >= 0),
    [samples],
  )
  const effectiveSeries = useMemo(() => {
    if (validSamples.length > 0) return validSamples
    if (typeof currentRtt === 'number' && Number.isFinite(currentRtt)) return [currentRtt]
    return []
  }, [validSamples, currentRtt])

  const stats = useMemo(() => {
    if (effectiveSeries.length === 0) return null
    const curr = currentRtt ?? effectiveSeries[effectiveSeries.length - 1]!
    const min = Math.min(...effectiveSeries)
    const avg = Math.round(
      effectiveSeries.reduce((sum, v) => sum + v, 0) / effectiveSeries.length,
    )
    return { curr, min, avg }
  }, [effectiveSeries, currentRtt])

  const strokeColor =
    tone === 'amber'
      ? 'var(--status-warn)'
      : tone === 'indigo'
        ? 'var(--indigo)'
        : tone === 'neutral'
          ? 'var(--status-slate)'
          : 'var(--status-ok)'

  const width = 320
  const height = 76
  const padX = 10
  const padTop = 12
  const padBottom = 14
  const plotW = width - padX * 2
  const plotH = height - padTop - padBottom

  const coords = useMemo(() => {
    if (effectiveSeries.length === 0) return []
    const minV = Math.min(...effectiveSeries)
    const maxV = Math.max(...effectiveSeries)
    const span = Math.max(4, maxV - minV)
    if (effectiveSeries.length === 1) {
      return [
        [padX, Math.round(padTop + plotH / 2)],
        [width - padX, Math.round(padTop + plotH / 2)],
      ] as const
    }
    return effectiveSeries.map((val, idx) => {
      const x = Number((padX + (idx / (effectiveSeries.length - 1)) * plotW).toFixed(1))
      const norm = (val - minV) / span
      const y = Number((padTop + plotH - norm * plotH).toFixed(1))
      return [x, y] as const
    })
  }, [effectiveSeries, plotW, plotH])

  const linePath = useMemo(() => buildSmoothSparkPath(coords), [coords])
  const areaPath = useMemo(() => {
    if (coords.length < 2) return ''
    const first = coords[0]!
    const last = coords[coords.length - 1]!
    const baseY = height - padBottom + 4
    return `${linePath} L ${last[0]} ${baseY} L ${first[0]} ${baseY} Z`
  }, [coords, linePath])
  const lastPt = coords.length > 0 ? coords[coords.length - 1]! : null

  return (
    <section aria-label="延迟趋势" className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-xs font-semibold text-foreground">延迟趋势</span>
        {stats ? (
          <div className="flex items-center gap-3 font-mono text-xs text-muted-foreground tabular-nums">
            <span>
              当前 <strong className="font-semibold text-foreground">{stats.curr}ms</strong>
            </span>
            <span>
              最低 <strong className="font-semibold text-foreground">{stats.min}ms</strong>
            </span>
            <span>
              均值 <strong className="font-semibold text-foreground">{stats.avg}ms</strong>
            </span>
          </div>
        ) : (
          <span className="font-mono text-xs text-muted-foreground tabular-nums">—</span>
        )}
      </div>

      <div className="rounded-[var(--r-card)] border border-border/80 bg-surface-stage/55 px-3 py-2.5">
        {effectiveSeries.length === 0 ? (
          <div className="relative flex h-[64px] items-center justify-center">
            <svg
              viewBox={`0 0 ${width} 64`}
              className="absolute inset-0 size-full"
              aria-hidden="true"
            >
              <line
                x1={padX}
                y1={32}
                x2={width - padX}
                y2={32}
                stroke="var(--border-control)"
                strokeWidth="1.25"
                strokeDasharray="4 4"
              />
            </svg>
            <span className="relative rounded-full bg-surface-stage px-2.5 py-0.5 text-xs text-muted-foreground">
              暂无延迟样本
            </span>
          </div>
        ) : (
          <svg
            viewBox={`0 0 ${width} ${height}`}
            className="block h-[76px] w-full overflow-visible"
            role="img"
            aria-label={`延迟趋势：当前 ${stats?.curr ?? 0}ms`}
          >
            <defs>
              <linearGradient id={areaGradId} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor={strokeColor} stopOpacity="0.24" />
                <stop offset="100%" stopColor={strokeColor} stopOpacity="0.01" />
              </linearGradient>
            </defs>

            <line
              x1={padX}
              y1={padTop}
              x2={width - padX}
              y2={padTop}
              stroke="var(--border)"
              strokeOpacity="0.6"
              strokeDasharray="2 3"
            />
            <line
              x1={padX}
              y1={Math.round(padTop + plotH / 2)}
              x2={width - padX}
              y2={Math.round(padTop + plotH / 2)}
              stroke="var(--border)"
              strokeOpacity="0.5"
              strokeDasharray="2 3"
            />
            <line
              x1={padX}
              y1={height - padBottom + 4}
              x2={width - padX}
              y2={height - padBottom + 4}
              stroke="var(--border)"
              strokeOpacity="0.7"
            />

            {areaPath && <path d={areaPath} fill={`url(#${areaGradId})`} />}
            {linePath && (
              <path
                d={linePath}
                fill="none"
                stroke={strokeColor}
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            )}

            {effectiveSeries.length > 1 &&
              coords.slice(0, -1).map(([cx, cy], idx) => (
                <circle
                  key={idx}
                  cx={cx}
                  cy={cy}
                  r="2.2"
                  fill={strokeColor}
                  fillOpacity="0.55"
                />
              ))}

            {lastPt && (
              <g>
                <circle
                  cx={lastPt[0]}
                  cy={lastPt[1]}
                  r="6"
                  fill={strokeColor}
                  fillOpacity="0.22"
                />
                <circle
                  cx={lastPt[0]}
                  cy={lastPt[1]}
                  r="3"
                  fill={strokeColor}
                  stroke="var(--card)"
                  strokeWidth="1.5"
                />
              </g>
            )}
          </svg>
        )}
      </div>
    </section>
  )
}

function RecentActivitySection({
  events,
  showPeerName = false,
}: Readonly<{
  events: readonly MeshRecentEvent[]
  showPeerName?: boolean
}>) {
  const capped = events.slice(0, 5)

  return (
    <section aria-label="近期跨机活动" className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-semibold text-foreground">近期跨机活动</span>
        <span className="font-mono text-xs text-muted-foreground tabular-nums">
          近 {capped.length} 条
        </span>
      </div>

      {capped.length === 0 ? (
        <p className="m-0 border-t border-border/75 py-4 text-xs text-muted-foreground">
          近期暂无跨机活动
        </p>
      ) : (
        <ul className="m-0 list-none divide-y divide-border/75 border-y border-border/75 p-0">
          {capped.map((ev) => {
            const isInbound = ev.direction === 'in'
            const transportLabel = resolveTransportLabel(ev.transport)
            const outcomeLabel = resolveOutcomeLabel(ev.outcome)
            return (
              <li
                key={ev.id}
                data-slot="mesh-activity-row"
                className="flex items-center justify-between gap-2.5 py-2.5 text-xs"
              >
                <div className="flex min-w-0 flex-1 items-center gap-2">
                  <span
                    aria-label={isInbound ? '收到' : '发出'}
                    className={[
                      'inline-flex size-6 shrink-0 items-center justify-center rounded-md border',
                      isInbound
                        ? 'border-indigo-border/70 bg-indigo-soft/75 text-indigo-ink'
                        : 'border-moss-border/70 bg-moss-soft/75 text-moss-ink',
                    ].join(' ')}
                  >
                    {isInbound ? (
                      <RiArrowLeftDownLine className="size-3.5" aria-hidden="true" />
                    ) : (
                      <RiArrowRightUpLine className="size-3.5" aria-hidden="true" />
                    )}
                  </span>

                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate font-mono text-xs font-medium text-foreground">
                        {ev.slot || 'moss'}
                      </span>
                      {showPeerName && ev.peer && (
                        <span className="truncate text-xs text-muted-foreground">· {ev.peer}</span>
                      )}
                    </div>
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-2">
                  <span className="rounded-full border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-xs leading-4 font-medium text-muted-foreground">
                    {transportLabel}
                  </span>
                  <span className="font-mono text-xs text-muted-foreground tabular-nums">
                    {formatRelativeTime(ev.at, { style: 'compact' })}
                  </span>
                  <span
                    aria-label={outcomeLabel}
                    className={['size-2 shrink-0 rounded-full', resolveOutcomeDotClass(ev.outcome)].join(
                      ' ',
                    )}
                  />
                </div>
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}

export function MeshNodeDrawer({
  open,
  nodeId,
  data,
  onClose,
  onRefresh,
  onRefreshTopology,
}: Readonly<MeshNodeDrawerProps>) {
  const { isFrozen } = useNetworkFreeze()
  const [pinging, setPinging] = useState(false)
  const [flushing, setFlushing] = useState(false)
  const refreshTopology = onRefreshTopology ?? onRefresh

  const isLocal = nodeId === MESH_LOCAL_NODE_ID

  const selectedPeer: MeshPeerNode | null = useMemo(() => {
    if (!nodeId || !nodeId.startsWith('mesh-peer:')) return null
    const peerName = nodeId.slice('mesh-peer:'.length)
    return data.peers.find((p) => p.peer === peerName) ?? null
  }, [nodeId, data.peers])

  const peerEvents = useMemo(() => {
    if (!selectedPeer) return []
    return data.recent_events.filter((ev) => ev.peer === selectedPeer.peer).slice(0, 5)
  }, [data.recent_events, selectedPeer])

  const handlePing = useCallback(async () => {
    if (!selectedPeer || pinging || isFrozen) return
    setPinging(true)
    try {
      const res = await api.pingMeshPeer(selectedPeer.peer)
      if (res.ok && typeof res.rtt_ms === 'number') {
        notify.success(`${selectedPeer.peer} · ${res.rtt_ms}ms`, {
          description: res.transport === 'ssh' ? '通过 SSH 通道连通' : '端到端链路畅通',
        })
      } else if (res.ok) {
        notify.success(`${selectedPeer.peer} 已连通`)
      } else {
        notify.info(`${selectedPeer.peer} 当前离线`, {
          description: res.reason || '节点可能正在休眠，唤醒后自动恢复',
        })
      }
      await Promise.resolve(onRefresh())
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('测速失败', {
        description: formatConsoleError(err, '请稍后重试'),
      })
    } finally {
      setPinging(false)
    }
  }, [selectedPeer, pinging, isFrozen, onRefresh])

  const handleFlushOutbox = useCallback(async () => {
    if (!selectedPeer || flushing || isFrozen) return
    setFlushing(true)
    try {
      const res = await api.flushMeshOutbox(selectedPeer.peer)
      if (res.ok && res.delivered > 0) {
        notify.success(`已同步 ${res.delivered} 条消息`, {
          description:
            res.buffered > 0
              ? `仍有 ${res.buffered} 条等待 ${selectedPeer.peer} 唤醒`
              : `${selectedPeer.peer} 队列已清空`,
        })
      } else {
        notify.info('队列暂未投递', {
          description: res.reason || `当前有 ${res.buffered} 条消息仍在队列中`,
        })
      }
      await Promise.resolve(onRefresh())
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('同步队列失败', {
        description: formatConsoleError(err, '请稍后重试'),
      })
    } finally {
      setFlushing(false)
    }
  }, [selectedPeer, flushing, isFrozen, onRefresh])

  if (!open || (!isLocal && !selectedPeer)) {
    return (
      <DetailSheet open={false} onOpenChange={(next) => !next && onClose()} title="节点详情" size="form">
        <div />
      </DetailSheet>
    )
  }

  if (isLocal) {
    const isRouter = data.role === 'router'
    const readinessLabel = resolveReadinessLabel(data.local_node_state)
    const primaryZone = data.zones[0]?.name ? resolveZoneMeta(data.zones[0].name, 0, false) : null
    const hudReadiness = computeMeshHudReadiness(data)

    return (
      <DetailSheet
        open={open}
        onOpenChange={(next) => !next && onClose()}
        size="form"
        title={data.device_id}
        leadingIcon={
          <span
            className={[
              'inline-flex size-10 items-center justify-center rounded-xl border',
              isRouter
                ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                : 'border-primary-border bg-primary-soft text-primary-ink',
            ].join(' ')}
          >
            {isRouter ? (
              <RiServerLine className="size-5" aria-hidden="true" />
            ) : (
              <RiMacbookLine className="size-5" aria-hidden="true" />
            )}
          </span>
        }
        badges={
          <>
            <StatusPill tone={isRouter ? 'indigo' : 'primary'} size="xs">
              {isRouter ? '常驻中枢' : '便携主控'}
            </StatusPill>
            <StatusPill
              tone={
                data.local_node_state === 'ready'
                  ? 'moss'
                  : data.local_node_state === 'sleeping'
                    ? 'indigo'
                    : 'amber'
              }
              size="xs"
              dot
              pulse={data.local_node_state === 'ready'}
            >
              {readinessLabel}
            </StatusPill>
            {isRouter && primaryZone && (
              <StatusPill tone="neutral" size="xs">
                {renderZoneIcon(primaryZone.iconKind, 'size-3 shrink-0')}
                <span>{primaryZone.displayName}</span>
              </StatusPill>
            )}
          </>
        }
      >
        <section aria-label="本机通道与隔离策略" className="grid grid-cols-2 gap-x-4 gap-y-4 border-b border-border/75 pb-4">
          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">入站暴露面</div>
            <div className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
              {isRouter ? (
                <span className="truncate font-mono">{data.listen_addr || '本地监听未开启'}</span>
              ) : (
                <>
                  <RiShieldCheckLine className="size-3.5 shrink-0 text-moss-ink" aria-hidden="true" />
                  <span>0 入站端口</span>
                </>
              )}
            </div>
          </div>

          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">跨区隔离</div>
            <div className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
              <RiLock2Line
                className={[
                  'size-3.5 shrink-0',
                  data.allow_cross_zone_relay ? 'text-amber-ink' : 'text-moss-ink',
                ].join(' ')}
                aria-hidden="true"
              />
              <span>{data.allow_cross_zone_relay ? '允许跨区转发' : '严格隔离'}</span>
            </div>
          </div>

          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">对端连通</div>
            <div className="font-mono text-xs font-semibold text-foreground tabular-nums">
              {hudReadiness.standbyCount > 0
                ? hudReadiness.label
                : `${data.stats.connected_count}/${data.stats.peer_count} 台在线`}
            </div>
          </div>

          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">本地总线</div>
            <div className="text-xs font-semibold text-foreground">
              {data.uds_active ? '实时通道就绪' : '待机中'}
            </div>
          </div>
        </section>

        <RecentActivitySection events={data.recent_events} showPeerName />
      </DetailSheet>
    )
  }

  const peer = selectedPeer!
  const linkMeta = resolvePeerLinkMeta(peer)
  const routeInfo = resolvePeerRouteInfo(peer, data.routes)
  const zoneMeta = resolveZoneMeta(peer.zone, 0, true)
  const isRouter = peer.role_hint === 'router'
  const hopLabel = routeInfo.label
  const channelLabel =
    peer.state === 'ws_connected' && routeInfo.isMultiHop && routeInfo.viaHub
      ? `中枢转发（${routeInfo.viaHub}）`
      : linkMeta.channelLabel
  const telemetry = peer.telemetry
  const showTelemetry = hasPeerTelemetry(telemetry)
  const shortVersion = formatShortAppVersion(telemetry?.app_version)
  const mossName = telemetry?.moss_name?.trim() || null
  const modeAndPersonaLabel =
    typeof telemetry?.host_mode === 'boolean'
      ? telemetry.host_mode
        ? mossName
          ? `主人模式 · ${mossName}`
          : '主人模式'
        : mossName
          ? `管家模式 · ${mossName}`
          : '管家模式'
      : mossName

  return (
    <DetailSheet
      open={open}
      onOpenChange={(next) => !next && onClose()}
      size="form"
      title={peer.peer}
      leadingIcon={
        <span
          className={[
            'inline-flex size-10 items-center justify-center rounded-xl border',
            linkMeta.tone === 'moss'
              ? 'border-moss-border bg-moss-soft text-moss-ink'
              : linkMeta.tone === 'indigo'
                ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                : linkMeta.tone === 'amber'
                  ? 'border-amber-border bg-amber-soft text-amber-ink'
                  : 'border-border bg-surface-stage text-muted-foreground',
          ].join(' ')}
        >
          {isRouter ? (
            <RiServerLine className="size-5" aria-hidden="true" />
          ) : (
            <RiMacbookLine className="size-5" aria-hidden="true" />
          )}
        </span>
      }
      badges={
        <>
          <StatusPill tone={peer.is_primary_hub ? 'primary' : isRouter ? 'indigo' : 'neutral'} size="xs">
            {peer.is_primary_hub ? '主中枢' : isRouter ? '常驻中枢' : '便携主控'}
          </StatusPill>
          {peer.zone && (
            <StatusPill tone="neutral" size="xs">
              {renderZoneIcon(zoneMeta.iconKind, 'size-3 shrink-0')}
              <span>{zoneMeta.displayName}</span>
            </StatusPill>
          )}
          <StatusPill tone={linkMeta.tone} size="xs" dot pulse={linkMeta.pulse}>
            {linkMeta.shortLabel}
          </StatusPill>
        </>
      }
      footer={
        <>
          <button
            type="button"
            data-slot="mesh-drawer-ping-btn"
            disabled={isFrozen || pinging}
            onClick={() => void handlePing()}
            className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-primary bg-primary px-3.5 text-xs font-semibold text-primary-foreground shadow-2xs transition-[background-color,opacity,transform] duration-150 ease-out hover:opacity-92 enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none motion-reduce:active:scale-100"
          >
            {pinging ? (
              <RiLoader4Line className="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            ) : (
              <RiPulseLine className="size-3.5" aria-hidden="true" />
            )}
            <span>测速 (Ping)</span>
          </button>

          {peer.outbox_depth > 0 && (
            <button
              type="button"
              data-slot="mesh-drawer-flush-btn"
              disabled={isFrozen || flushing}
              onClick={() => void handleFlushOutbox()}
              className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-amber-border bg-amber-soft px-3 text-xs font-semibold text-amber-ink transition-[background-color,border-color,opacity,transform] duration-150 ease-out hover:border-amber enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none motion-reduce:active:scale-100"
            >
              {flushing ? (
                <RiLoader4Line className="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              ) : (
                <RiSendPlane2Line className="size-3.5" aria-hidden="true" />
              )}
              <span>立即同步队列</span>
            </button>
          )}
        </>
      }
    >
      {/* Compact Security & Channel Info Grid (zero card-in-card nesting) */}
      <section aria-label="安全与通道信息" className="space-y-3 border-b border-border/75 pb-4">
        <div className="grid grid-cols-2 gap-x-4 gap-y-4">
          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">端到端加密</div>
            <div
              className={[
                'flex items-center gap-1.5 text-xs font-semibold',
                peer.psk_configured ? 'text-moss-ink' : 'text-amber-ink',
              ].join(' ')}
            >
              {peer.psk_configured ? (
                <>
                  <RiLock2Line className="size-3.5 shrink-0" aria-hidden="true" />
                  <span>已加密</span>
                </>
              ) : (
                <>
                  <RiLockUnlockLine className="size-3.5 shrink-0" aria-hidden="true" />
                  <span>未配对</span>
                </>
              )}
            </div>
          </div>

          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">连接通道</div>
            <div className="truncate text-xs font-semibold text-foreground">
              {channelLabel}
            </div>
          </div>

          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">路由路径</div>
            <div className="truncate font-mono text-xs font-medium text-foreground">
              {hopLabel}
            </div>
          </div>

          <div className="space-y-1">
            <div className="text-xs text-muted-foreground">待发队列</div>
            <div
              className={[
                'flex items-center gap-1.5 font-mono text-xs font-semibold tabular-nums',
                peer.outbox_depth > 0 ? 'text-amber-ink' : 'text-foreground',
              ].join(' ')}
            >
              {peer.outbox_depth > 0 && (
                <RiInboxArchiveLine className="size-3.5 shrink-0" aria-hidden="true" />
              )}
              <span>{peer.outbox_depth} 条</span>
            </div>
          </div>
        </div>

        {peer.last_seen_ms !== null && (
          <div className="flex items-center justify-between gap-2 pt-1 text-xs text-muted-foreground">
            <span>最近活跃</span>
            <span className="font-mono tabular-nums">{formatRelativeTime(peer.last_seen_ms)}</span>
          </div>
        )}

        {peer.last_error && (
          <div className="flex items-start gap-2 rounded-[var(--r-control)] border border-amber-border bg-amber-soft/75 px-3 py-2 text-xs text-amber-ink">
            <RiErrorWarningLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
            <span className="break-words [overflow-wrap:anywhere]">{peer.last_error}</span>
          </div>
        )}
      </section>

      {/* Optional Peer Runtime Telemetry (zero clutter when absent/null) */}
      {showTelemetry && telemetry && (
        <section
          aria-label="运行信息"
          data-slot="mesh-peer-telemetry-section"
          className="space-y-2.5 border-b border-border/75 pb-4"
        >
          <span className="block text-xs font-semibold text-foreground">运行信息</span>
          <div className="grid grid-cols-2 gap-x-4 gap-y-3">
            {shortVersion && (
              <div className="space-y-1">
                <div className="text-xs text-muted-foreground">版本</div>
                <div className="truncate font-mono text-xs font-semibold text-foreground tabular-nums">
                  {shortVersion}
                </div>
              </div>
            )}

            {modeAndPersonaLabel && (
              <div className="space-y-1">
                <div className="text-xs text-muted-foreground">模式与分身</div>
                <div className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
                  {telemetry.host_mode && (
                    <RiSparkling2Line
                      className="size-3.5 shrink-0 text-primary-ink"
                      aria-hidden="true"
                    />
                  )}
                  <span className="truncate">{modeAndPersonaLabel}</span>
                </div>
              </div>
            )}

            {typeof telemetry.running_sessions === 'number' &&
              Number.isFinite(telemetry.running_sessions) && (
                <div className="space-y-1">
                  <div className="text-xs text-muted-foreground">活跃会话</div>
                  <div className="font-mono text-xs font-semibold text-foreground tabular-nums">
                    {Math.max(0, Math.floor(telemetry.running_sessions))} 个
                  </div>
                </div>
              )}

            {typeof telemetry.slack_connected === 'boolean' && (
              <div className="space-y-1">
                <div className="text-xs text-muted-foreground">Slack 状态</div>
                <div
                  className={[
                    'flex items-center gap-1.5 text-xs font-semibold',
                    telemetry.slack_connected ? 'text-moss-ink' : 'text-muted-foreground',
                  ].join(' ')}
                >
                  <span
                    aria-hidden="true"
                    className={[
                      'size-2 shrink-0 rounded-full',
                      telemetry.slack_connected ? 'bg-moss' : 'bg-subtle',
                    ].join(' ')}
                  />
                  <span>{telemetry.slack_connected ? '已连接' : '未连接'}</span>
                </div>
              </div>
            )}
          </div>
        </section>
      )}

      {/* Live Remote Sessions & On-Demand Inline Quick Send */}
      <RemoteSessionsSection
        key={peer.peer}
        peer={peer}
        isFrozen={isFrozen}
        onRefreshTopology={refreshTopology}
      />

      {/* Pure SVG RTT Sparkline */}
      <RttSparklineSection
        samples={peer.rtt_history_ms}
        currentRtt={peer.rtt_ms}
        tone={linkMeta.tone}
      />

      {/* Recent Cross-Device Activity (metadata only, zero raw message body) */}
      <RecentActivitySection events={peerEvents} />
    </DetailSheet>
  )
}
