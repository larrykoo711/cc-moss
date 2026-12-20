import {
  RiChatSmile2Line,
  RiCheckLine,
  RiKey2Line,
  RiLock2Line,
  RiMacbookLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiTimeLine,
  RiUserSmileLine,
} from '@remixicon/react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { api } from '../lib/api'
import { formatClockTime } from '../lib/format'
import { isNetworkFrozenError } from '../lib/networkState'
import { notify } from '../lib/notify'
import { reconnectMossEvents, useMossEvents } from '../lib/sse'
import type { SwitchesResponse } from '../lib/types'
import { useActionCooldown } from '../lib/useActionCooldown'
import { useCapabilities } from './CapabilitiesContext'
import { CronManagerPanel } from './CronManagerPanel'
import {
  ConsoleErrorState,
  DetailSheet,
  formatConsoleError,
  MossTooltip,
  PopConfirm,
  StatusPill,
} from './larry-ui'
import { MossSwitch } from './MossSwitch'
import { useNetworkFreeze } from './NetworkContext'

export interface RuntimeSwitchesSheetProps {
  botName?: string
  open: boolean
  onOpenChange: (open: boolean) => void
}

/**
 * C-end Preferences drawer for Web-exclusive runtime controls:
 *   - Scheduled habits (cron jobs)
 *   - Channel join etiquette (slack.join_intro)
 *   - Local access token security & rotation (zero plaintext, 0600, Agent-blocked)
 * Zero duplication with macOS cc-moss Preferences.
 */
export function RuntimeSwitchesSheet({
  botName = 'Moss',
  open,
  onOpenChange,
}: Readonly<RuntimeSwitchesSheetProps>) {
  const caps = useCapabilities()
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [data, setData] = useState<SwitchesResponse | null>(null)
  const [loading, setLoading] = useState(false)
  const [saving, setSaving] = useState(false)
  const [rotating, setRotating] = useState(false)
  const [rotatedAtLabel, setRotatedAtLabel] = useState<string | null>(null)
  const [error, setError] = useState<unknown>(null)

  const loadSeqRef = useRef(0)
  const savingRef = useRef(false)
  const loadAbortRef = useRef<AbortController | null>(null)

  const loadSwitches = useCallback(async (options?: { silent?: boolean; force?: boolean }) => {
    const silent = options?.silent ?? false
    const force = options?.force ?? false
    if (silent && !force && savingRef.current) return

    loadAbortRef.current?.abort()
    const controller = new AbortController()
    loadAbortRef.current = controller
    const seq = ++loadSeqRef.current

    if (!silent) {
      setLoading(true)
      setError(null)
    }
    try {
      const res = await api.getSwitches(controller.signal)
      if (
        controller.signal.aborted ||
        seq !== loadSeqRef.current ||
        (silent && !force && savingRef.current)
      ) {
        return
      }
      setData(res)
      setError(null)
    } catch (err) {
      if (controller.signal.aborted || seq !== loadSeqRef.current) return
      if (!silent) {
        setError(err)
      }
    } finally {
      if (loadAbortRef.current === controller) {
        loadAbortRef.current = null
      }
      if (!controller.signal.aborted && seq === loadSeqRef.current && !silent) {
        setLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    if (open) {
      void loadSwitches()
    } else {
      loadAbortRef.current?.abort()
      setRotatedAtLabel(null)
    }
    return () => {
      loadAbortRef.current?.abort()
    }
  }, [open, loadSwitches])

  useMossEvents(
    () => {
      void loadSwitches({ silent: true })
    },
    { kinds: ['switches'], enabled: open },
  )

  const handleToggleJoinIntro = async (nextVal: boolean) => {
    if (!data || savingRef.current) return
    if (!guardAction('切换入群自我介绍')) return
    const prev = data
    savingRef.current = true
    loadSeqRef.current += 1
    loadAbortRef.current?.abort()
    setData({ ...data, slack_join_intro: nextVal })
    setSaving(true)
    try {
      const updated = await api.patchSwitches({ slack_join_intro: nextVal })
      setData(updated)
      notify.success(nextVal ? '已开启新进群自我介绍' : '已关闭新进群自我介绍')
    } catch (err) {
      setData(prev)
      if (!isNetworkFrozenError(err)) {
        notify.error('更新入群开关失败', {
          description: formatConsoleError(err, '变更已自动回滚'),
        })
      }
    } finally {
      savingRef.current = false
      setSaving(false)
    }
  }

  const rotateCooldown = useActionCooldown('switches:rotate-token', 30)

  const handleRotateToken = async () => {
    if (savingRef.current || rotateCooldown.active) return
    if (!guardAction('轮换本地访问令牌')) return
    savingRef.current = true
    loadSeqRef.current += 1
    loadAbortRef.current?.abort()
    setRotating(true)
    const pending = notify.loading('正在轮换本地访问令牌…', {
      id: 'moss-rotate-web-token',
      description: '旧令牌即将失效，当前页面将自动续期',
    })
    try {
      await api.rotateWebToken()
      rotateCooldown.trigger()
      reconnectMossEvents()
      setRotatedAtLabel(formatClockTime(new Date()))
      pending.settle.success('访问令牌已轮换', {
        description: '当前浏览器会话与实时连接已无感续期',
      })
      await loadSwitches({ silent: true, force: true })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('轮换本地访问令牌失败', {
        description: formatConsoleError(err, '请稍后重试'),
      })
      throw err
    } finally {
      savingRef.current = false
      setRotating(false)
    }
  }

  const showSlackJoinIntro = caps.slack_enabled && data?.slack_enabled !== false
  const sheetDescription = !caps.host_mode
    ? '本地访问安全与实例控制'
    : showSlackJoinIntro
      ? '我的定时习惯、群聊礼仪与访问安全'
      : '我的定时习惯与访问安全'

  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="form"
      title="运行开关"
      description={sheetDescription}
      headerExtra={
        <MossTooltip side="bottom" content="刷新状态">
          <button
            type="button"
            aria-label="刷新运行开关"
            disabled={loading || saving || rotating}
            onClick={() => void loadSwitches()}
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-surface-stage hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RiRefreshLine
              className={['size-4', loading && 'animate-spin motion-reduce:animate-none'].filter(Boolean).join(' ')}
              aria-hidden="true"
            />
          </button>
        </MossTooltip>
      }
      footer={
        <div className="flex w-full items-start gap-2 text-xs leading-snug text-muted-foreground">
          <RiMacbookLine className="mt-0.5 size-3.5 shrink-0 text-subtle" aria-hidden="true" />
          <span className="min-w-0 leading-snug">
            引擎与 Slack 设置在桌面端 <strong className="font-medium text-foreground">cc-moss › 设置</strong> 中管理
          </span>
        </div>
      }
    >
      {loading && !data ? (
        <div className="space-y-4">
          <div className="larry-shimmer h-20 rounded-[var(--r-card)]" />
          <div className="larry-shimmer h-20 rounded-[var(--r-card)]" />
          <div className="larry-shimmer h-24 rounded-[var(--r-card)]" />
        </div>
      ) : error && !data ? (
        <ConsoleErrorState
          variant="container"
          title="读取运行开关失败"
          error={error}
          onRetry={() => void loadSwitches()}
          retrying={loading}
        />
      ) : data ? (
        <>
          {/* Section 1: Scheduled Habits & Full Fleet Cron CRUD (gated on host_mode) */}
          <section aria-label="定时习惯" className="space-y-2">
            {caps.host_mode ? (
              <CronManagerPanel
                botName={botName}
                compact
                externalJobs={data.cron_jobs}
                onJobsChanged={() => void loadSwitches({ silent: true, force: true })}
              />
            ) : (
              <div
                data-slot="switches-cron-host-hint"
                className="flex items-center gap-2.5 rounded-[var(--r-card)] border border-border bg-surface-stage/75 px-3.5 py-3 text-xs text-muted-foreground"
              >
                <RiTimeLine className="size-4 shrink-0 text-subtle" aria-hidden="true" />
                <span className="leading-snug">
                  定时任务在开启主人模式后可用，可在桌面端{' '}
                  <strong className="font-medium text-foreground">cc-moss › 设置</strong> 中切换。
                </span>
              </div>
            )}
          </section>

          {/* Section 2: Channel Etiquette (hidden cleanly when Slack is disabled) */}
          {showSlackJoinIntro && (
            <section aria-label="群聊礼仪" className="space-y-2">
              <div className="flex items-center justify-between px-0.5">
                <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-muted-foreground">
                  <RiChatSmile2Line className="size-3.5 text-primary" aria-hidden="true" />
                  <span>群聊礼仪</span>
                </span>
              </div>

              <div className="overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
                <div className="flex items-center justify-between gap-3 px-4 py-3.5">
                  <div className="flex min-w-0 items-center gap-3">
                    <span
                      className={[
                        'inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border',
                        data.slack_join_intro
                          ? 'border-primary-border/60 bg-primary-soft text-primary-ink'
                          : 'border-border bg-surface-stage text-subtle',
                      ].join(' ')}
                    >
                      <RiUserSmileLine className="size-4" aria-hidden="true" />
                    </span>
                    <div className="min-w-0">
                      <div className="text-[13px] font-semibold text-foreground">新进群自我介绍</div>
                      <div className="mt-0.5 text-xs leading-snug text-muted-foreground">
                        进新群时我发一句简短自我介绍
                      </div>
                    </div>
                  </div>
                  <MossSwitch
                    checked={data.slack_join_intro}
                    disabled={saving || rotating || isFrozen}
                    ariaLabel="切换新进群自我介绍"
                    onCheckedChange={(next) => void handleToggleJoinIntro(next)}
                  />
                </div>
              </div>
            </section>
          )}

          {/* Section 3: Local Access Security */}
          <section aria-label="访问安全" className="space-y-2">
            <div className="flex items-center justify-between px-0.5">
              <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-muted-foreground">
                <RiShieldCheckLine className="size-3.5 text-moss" aria-hidden="true" />
                <span>访问安全</span>
              </span>
              <MossTooltip
                side="left"
                content={`权限 ${data.token_meta.mode} · ${data.token_meta.path_display} · 禁止所有 Agent 子进程读取`}
              >
                <span tabIndex={0} className="inline-flex">
                  <StatusPill tone={data.token_meta.agent_blocked ? 'moss' : 'amber'} size="xs" dot>
                    {data.token_meta.agent_blocked ? 'Agent 隔离保护' : '受保护'}
                  </StatusPill>
                </span>
              </MossTooltip>
            </div>

            <div className="overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
              <div className="flex items-center justify-between gap-3 px-4 py-3.5">
                <div className="flex min-w-0 items-center gap-3">
                  <span className="inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border border-moss-border/60 bg-moss-soft text-moss-ink">
                    <RiLock2Line className="size-4" aria-hidden="true" />
                  </span>
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold text-foreground">本地访问令牌</div>
                    <div className="mt-0.5 text-xs leading-snug text-muted-foreground">
                      轮换后旧链接作废，当前页自动续期
                    </div>
                  </div>
                </div>

                <PopConfirm
                  mask
                  destructive
                  side="top"
                  align="end"
                  title="轮换本地访问令牌？"
                  description="旧链接将立即作废，当前页面自动续期。"
                  confirmLabel="确认轮换"
                  confirmingLabel="轮换中…"
                  onConfirm={handleRotateToken}
                  trigger={
                    <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                      <span className="inline-flex">
                        <button
                          type="button"
                          disabled={rotating || saving || loading || rotateCooldown.active || isFrozen}
                          className="inline-flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border-control bg-card-soft px-2.5 text-xs font-semibold text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-crimson-border hover:bg-crimson-soft hover:text-crimson-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <RiKey2Line className="size-3.5" aria-hidden="true" />
                          <span className="font-mono tabular-nums">
                            {rotating
                              ? '轮换中…'
                              : rotateCooldown.active
                                ? `已轮换 ${rotateCooldown.remainingSec}s`
                                : '轮换'}
                          </span>
                        </button>
                      </span>
                    </MossTooltip>
                  }
                />
              </div>

              {rotatedAtLabel && (
                <div
                  role="status"
                  className="flex items-center gap-2 border-t border-moss-border/60 bg-moss-soft/75 px-4 py-2.5 text-xs text-moss-ink"
                >
                  <RiCheckLine className="size-3.5 shrink-0" aria-hidden="true" />
                  <span>
                    已于 <span className="font-mono tabular-nums">{rotatedAtLabel}</span> 轮换并无感刷新当前会话
                  </span>
                </div>
              )}
            </div>
          </section>
        </>
      ) : null}
    </DetailSheet>
  )
}
