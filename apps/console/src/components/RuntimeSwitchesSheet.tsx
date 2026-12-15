import {
  RiCalendarScheduleLine,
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
import { Switch as SwitchPrimitive } from 'radix-ui'
import { useCallback, useEffect, useRef, useState } from 'react'
import { api } from '../lib/api'
import { notify } from '../lib/notify'
import { reconnectMossEvents, useMossEvents } from '../lib/sse'
import type { SwitchesResponse } from '../lib/types'
import { useActionCooldown } from '../lib/useActionCooldown'
import { DetailSheet, MossTooltip, PopConfirm, StatusPill } from './larry-ui'

export interface RuntimeSwitchesSheetProps {
  botName?: string
  open: boolean
  onOpenChange: (open: boolean) => void
}

function formatClock(date: Date): string {
  return date.toLocaleTimeString('zh-CN', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
}

function MossSwitch({
  checked,
  disabled,
  ariaLabel,
  onCheckedChange,
}: Readonly<{
  checked: boolean
  disabled?: boolean
  ariaLabel: string
  onCheckedChange: (next: boolean) => void
}>) {
  return (
    <SwitchPrimitive.Root
      checked={checked}
      disabled={disabled}
      aria-label={ariaLabel}
      onCheckedChange={onCheckedChange}
      className="inline-flex h-[22px] w-[38px] shrink-0 cursor-pointer items-center rounded-full border border-transparent p-[2px] transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40 disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-moss data-[state=unchecked]:bg-border-control"
    >
      <SwitchPrimitive.Thumb className="block size-[16px] rounded-full bg-card shadow-xs transition-transform duration-150 data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0" />
    </SwitchPrimitive.Root>
  )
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
  const [data, setData] = useState<SwitchesResponse | null>(null)
  const [loading, setLoading] = useState(false)
  const [saving, setSaving] = useState(false)
  const [rotating, setRotating] = useState(false)
  const [rotatedAtLabel, setRotatedAtLabel] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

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
        setError(err instanceof Error ? err.message : '无法加载运行开关')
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

  const handleToggleCron = async (jobId: string, jobName: string, nextEnabled: boolean) => {
    if (!data || savingRef.current) return
    const prev = data
    savingRef.current = true
    loadSeqRef.current += 1
    loadAbortRef.current?.abort()
    setData({
      ...data,
      cron_jobs: data.cron_jobs.map((j) =>
        j.id === jobId ? { ...j, enabled: nextEnabled } : j,
      ),
    })
    setSaving(true)
    try {
      const updated = await api.patchSwitches({
        cron_toggles: [{ id: jobId, enabled: nextEnabled }],
      })
      setData(updated)
      notify.success(nextEnabled ? `已启用「${jobName}」` : `已暂停「${jobName}」`)
    } catch (err) {
      setData(prev)
      notify.error('更新定时开关失败', {
        description: err instanceof Error ? err.message : '变更已自动回滚',
      })
    } finally {
      savingRef.current = false
      setSaving(false)
    }
  }

  const handleToggleJoinIntro = async (nextVal: boolean) => {
    if (!data || savingRef.current) return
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
      notify.error('更新入群开关失败', {
        description: err instanceof Error ? err.message : '变更已自动回滚',
      })
    } finally {
      savingRef.current = false
      setSaving(false)
    }
  }

  const rotateCooldown = useActionCooldown('switches:rotate-token', 30)

  const handleRotateToken = async () => {
    if (savingRef.current || rotateCooldown.active) return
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
      setRotatedAtLabel(formatClock(new Date()))
      pending.settle.success('访问令牌已轮换', {
        description: '当前浏览器会话与实时连接已无感续期',
      })
      await loadSwitches({ silent: true, force: true })
    } catch (err) {
      pending.settle.error('轮换本地访问令牌失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
      throw err
    } finally {
      savingRef.current = false
      setRotating(false)
    }
  }

  const enabledCronCount = data ? data.cron_jobs.filter((j) => j.enabled).length : 0

  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="form"
      title="运行开关"
      description={`${botName} 的定时习惯、群聊礼仪与访问安全`}
      headerExtra={
        <MossTooltip side="bottom" content="刷新状态">
          <button
            type="button"
            aria-label="刷新运行开关"
            disabled={loading || saving || rotating}
            onClick={() => void loadSwitches()}
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RiRefreshLine
              className={['size-4', loading && 'animate-spin'].filter(Boolean).join(' ')}
              aria-hidden="true"
            />
          </button>
        </MossTooltip>
      }
      footer={
        <div className="flex w-full items-start gap-2 text-[11.5px] leading-snug text-muted-foreground">
          <RiMacbookLine className="mt-0.5 size-3.5 shrink-0 text-subtle" aria-hidden="true" />
          <span className="min-w-0 leading-snug">
            引擎、权限与 Slack 连接项请在桌面端 <strong className="font-medium text-foreground">cc-moss › 设置</strong> 中管理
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
        <div className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-4 text-xs text-crimson-ink">
          <div className="font-semibold">读取运行开关失败</div>
          <p className="mt-1 opacity-90">{error}</p>
          <button
            type="button"
            onClick={() => void loadSwitches()}
            className="mt-3 inline-flex cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-2.5 py-1 text-xs font-medium text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      ) : data ? (
        <>
          {/* Section 1: Scheduled Habits */}
          <section aria-label="定时习惯" className="space-y-2">
            <div className="flex items-center justify-between px-0.5">
              <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-muted-foreground">
                <RiTimeLine className="size-3.5 text-primary" aria-hidden="true" />
                <span>定时习惯</span>
              </span>
              {data.cron_jobs.length > 0 && (
                <StatusPill tone="neutral" size="xs" mono>
                  {enabledCronCount}/{data.cron_jobs.length}
                </StatusPill>
              )}
            </div>

            <div className="divide-y divide-border overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
              {data.cron_jobs.length === 0 ? (
                <div className="flex items-center gap-3 px-4 py-4">
                  <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-[10px] border border-border bg-surface-stage text-subtle">
                    <RiCalendarScheduleLine className="size-4" aria-hidden="true" />
                  </span>
                  <div className="min-w-0">
                    <div className="text-[13px] font-medium text-foreground">暂无定时习惯</div>
                    <div className="mt-0.5 text-[11.5px] text-muted-foreground">
                      可在对话中让 {botName} 创建定时巡检或汇总任务
                    </div>
                  </div>
                </div>
              ) : (
                data.cron_jobs.map((job) => (
                  <div
                    key={job.id}
                    className="flex items-center justify-between gap-3 px-4 py-3.5"
                  >
                    <div className="flex min-w-0 items-center gap-3">
                      <span
                        className={[
                          'inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border',
                          job.enabled
                            ? 'border-moss-border/60 bg-moss-soft text-moss-ink'
                            : 'border-border bg-surface-stage text-subtle',
                        ].join(' ')}
                      >
                        <RiCalendarScheduleLine className="size-4" aria-hidden="true" />
                      </span>
                      <div className="min-w-0">
                        <div className="truncate text-[13px] font-semibold text-foreground">
                          {job.name}
                        </div>
                        <div className="mt-0.5 font-mono text-[11px] text-muted-foreground">
                          {job.schedule}
                        </div>
                      </div>
                    </div>
                    <MossSwitch
                      checked={job.enabled}
                      disabled={saving || rotating}
                      ariaLabel={`切换 ${job.name}`}
                      onCheckedChange={(next) => void handleToggleCron(job.id, job.name, next)}
                    />
                  </div>
                ))
              )}
            </div>
          </section>

          {/* Section 2: Channel Etiquette (gated behind Slack connection) */}
          <section aria-label="群聊礼仪" className="space-y-2">
            <div className="flex items-center justify-between px-0.5">
              <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-muted-foreground">
                <RiChatSmile2Line className="size-3.5 text-primary" aria-hidden="true" />
                <span>群聊礼仪</span>
              </span>
              {data.slack_enabled === false && (
                <StatusPill tone="neutral" size="xs">
                  未接入 Slack
                </StatusPill>
              )}
            </div>

            <div
              className={[
                'overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]',
                data.slack_enabled === false && 'opacity-60',
              ]
                .filter(Boolean)
                .join(' ')}
            >
              <div className="flex items-center justify-between gap-3 px-4 py-3.5">
                <div className="flex min-w-0 items-center gap-3">
                  <span
                    className={[
                      'inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border',
                      data.slack_enabled !== false && data.slack_join_intro
                        ? 'border-primary-border/60 bg-primary-soft text-primary-ink'
                        : 'border-border bg-surface-stage text-subtle',
                    ].join(' ')}
                  >
                    <RiUserSmileLine className="size-4" aria-hidden="true" />
                  </span>
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold text-foreground">新进群自我介绍</div>
                    <div className="mt-0.5 text-[11.5px] leading-snug text-muted-foreground">
                      {data.slack_enabled === false
                        ? '需先在桌面端 cc-moss › 设置 › Slack 接入 Slack 后可启用'
                        : '加入新频道时自动发送简短的能力与隐私边界说明'}
                    </div>
                  </div>
                </div>
                {data.slack_enabled === false ? (
                  <MossTooltip
                    side="left"
                    content="未接入 Slack · 请先在桌面端 cc-moss › 设置 › Slack 完成连接"
                  >
                    <span tabIndex={0} className="inline-flex shrink-0">
                      <MossSwitch
                        checked={false}
                        disabled
                        ariaLabel="切换新进群自我介绍（需先接入 Slack）"
                        onCheckedChange={() => {}}
                      />
                    </span>
                  </MossTooltip>
                ) : (
                  <MossSwitch
                    checked={data.slack_join_intro}
                    disabled={saving || rotating}
                    ariaLabel="切换新进群自我介绍"
                    onCheckedChange={(next) => void handleToggleJoinIntro(next)}
                  />
                )}
              </div>
            </div>
          </section>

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
                    <div className="mt-0.5 text-[11.5px] leading-snug text-muted-foreground">
                      轮换 <span className="font-mono text-foreground/80">web-token</span> 后旧链接立即作废，当前页面无感续期
                    </div>
                  </div>
                </div>

                <PopConfirm
                  mask
                  destructive
                  side="top"
                  align="end"
                  title="轮换本地访问令牌？"
                  description="轮换 web-token 后，旧的本地控制台链接与书签将立即作废；当前标签页与实时连接会自动无感续期。"
                  confirmLabel="确认轮换"
                  confirmingLabel="轮换中…"
                  onConfirm={handleRotateToken}
                  trigger={
                    <button
                      type="button"
                      disabled={rotating || saving || loading || rotateCooldown.active}
                      className="inline-flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border-control bg-card-soft px-2.5 text-xs font-semibold text-foreground transition-colors hover:border-crimson-border hover:bg-crimson-soft hover:text-crimson-ink disabled:cursor-not-allowed disabled:opacity-50"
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
                  }
                />
              </div>

              {rotatedAtLabel && (
                <div
                  role="status"
                  className="flex items-center gap-2 border-t border-moss-border/60 bg-moss-soft/75 px-4 py-2.5 text-[11.5px] text-moss-ink"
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
