import {
  RiAddLine,
  RiCalendarScheduleLine,
  RiChat3Line,
  RiCommandLine,
  RiDeleteBin6Line,
  RiEditLine,
  RiPlayFill,
  RiSparkling2Line,
  RiTerminalBoxLine,
  RiTimeLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api } from '../lib/api'
import { cn } from '../lib/cn'
import { formatRelativeTime, formatShortTimestamp } from '../lib/format'
import { isNetworkFrozenError } from '../lib/networkState'
import { notify } from '../lib/notify'
import { useMossEvents } from '../lib/sse'
import type {
  CronJobItem,
  CronJobMutationInput,
  TeamSessionNode,
} from '../lib/types'
import { useActionCooldown } from '../lib/useActionCooldown'
import { CronEditorSheet } from './CronEditorSheet'
import { formatConsoleError, MossTooltip, PopConfirm, StatusPill } from './larry-ui'
import { MossSwitch } from './MossSwitch'
import { useNetworkFreeze } from './NetworkContext'

export interface CronManagerPanelProps {
  botName?: string
  compact?: boolean
  externalJobs?: readonly CronJobItem[]
  onJobsChanged?: () => void
}

function CronRunNowButton({
  job,
  disabled,
  freezeTooltip,
  onRunNow,
}: Readonly<{
  job: CronJobItem
  disabled: boolean
  freezeTooltip?: string
  onRunNow: (job: CronJobItem) => Promise<void>
}>) {
  const cooldown = useActionCooldown(`cron:run:${job.id}`, 20)
  const [running, setRunning] = useState(false)

  const handleClick = async () => {
    if (running || cooldown.active || disabled) return
    setRunning(true)
    try {
      await onRunNow(job)
      cooldown.trigger()
    } finally {
      setRunning(false)
    }
  }

  return (
    <MossTooltip
      content={
        freezeTooltip ||
        (cooldown.active
          ? `已触发执行，${cooldown.remainingSec}s 后可再次手动运行`
          : `立即运行「${job.name}」`)
      }
    >
      <span className="inline-flex">
        <button
          type="button"
          data-slot={`cron-run-${job.id}`}
          aria-label={`立即运行 ${job.name}`}
          disabled={disabled || running || cooldown.active}
          onClick={() => void handleClick()}
          className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2 text-xs font-medium text-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
        >
          <RiPlayFill className="size-3 shrink-0" aria-hidden="true" />
          <span className="font-mono tabular-nums">
            {running ? '触发中' : cooldown.active ? `${cooldown.remainingSec}s` : '运行'}
          </span>
        </button>
      </span>
    </MossTooltip>
  )
}

function resolveScheduleDisplay(job: CronJobItem): string {
  const kind = job.trigger_kind ?? (job.run_at_ms ? 'once' : 'recurring')
  if (kind === 'once') {
    if (job.completed_at_ms) {
      return `已于 ${formatShortTimestamp(job.completed_at_ms)} 完结`
    }
    if (job.run_at_ms) {
      return `定于 ${formatShortTimestamp(job.run_at_ms)} 触发`
    }
    return '单次触发'
  }
  return job.schedule || '—'
}

export function CronManagerPanel({
  compact = false,
  externalJobs,
  onJobsChanged,
}: Readonly<CronManagerPanelProps>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const [internalJobs, setInternalJobs] = useState<CronJobItem[]>([])
  const [loading, setLoading] = useState(externalJobs === undefined)
  const [sessions, setSessions] = useState<TeamSessionNode[]>([])
  const [mutating, setMutating] = useState(false)
  const [editorOpen, setEditorOpen] = useState(false)
  const [editingJob, setEditingJob] = useState<CronJobItem | null>(null)
  const abortRef = useRef<AbortController | null>(null)

  const jobs = externalJobs ?? internalJobs

  const loadJobs = useCallback(
    async (silent = false) => {
      if (externalJobs !== undefined) {
        onJobsChanged?.()
        return
      }
      abortRef.current?.abort()
      const controller = new AbortController()
      abortRef.current = controller
      if (!silent) setLoading(true)
      try {
        const res = await api.getSwitches(controller.signal)
        if (!controller.signal.aborted) {
          setInternalJobs(res.cron_jobs)
        }
      } catch {
        // Keep last good snapshot on transient errors.
      } finally {
        if (!controller.signal.aborted && !silent) setLoading(false)
      }
    },
    [externalJobs, onJobsChanged],
  )

  const loadSessions = useCallback(async () => {
    try {
      const topo = await api.teamTopology()
      setSessions(topo.nodes)
    } catch {
      // Session list is optional enhancement for Session target picker.
    }
  }, [])

  useEffect(() => {
    if (externalJobs === undefined) {
      void loadJobs()
    }
    return () => abortRef.current?.abort()
  }, [externalJobs, loadJobs])

  useEffect(() => {
    if (editorOpen && sessions.length === 0) {
      void loadSessions()
    }
  }, [editorOpen, sessions.length, loadSessions])

  useMossEvents(
    () => {
      if (externalJobs === undefined) {
        void loadJobs(true)
      }
    },
    { kinds: ['switches'], enabled: externalJobs === undefined },
  )

  const sessionNameById = useMemo(() => {
    const map = new Map<string, string>()
    for (const s of sessions) map.set(s.slot_id, s.name)
    return map
  }, [sessions])

  const handleOpenCreate = () => {
    setEditingJob(null)
    setEditorOpen(true)
  }

  const handleOpenEdit = (job: CronJobItem) => {
    setEditingJob(job)
    setEditorOpen(true)
  }

  const handleSubmitEditor = async (payload: CronJobMutationInput, editingId: string | null) => {
    if (!guardAction(editingId ? '更新定时任务' : '创建定时任务')) return
    setMutating(true)
    try {
      if (editingId) {
        await api.updateCronJob(editingId, payload)
        notify.success(`已更新定时任务「${payload.name}」`)
      } else {
        await api.createCronJob(payload)
        notify.success(`已创建定时任务「${payload.name}」`)
      }
      setEditorOpen(false)
      setEditingJob(null)
      await loadJobs(true)
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error(editingId ? '更新定时任务失败' : '创建定时任务失败', {
        description: formatConsoleError(err, '请稍后重试'),
      })
    } finally {
      setMutating(false)
    }
  }

  const handleToggleEnabled = async (job: CronJobItem, nextEnabled: boolean) => {
    if (mutating) return
    if (!guardAction(nextEnabled ? '启用定时任务' : '暂停定时任务')) return
    setMutating(true)
    if (externalJobs === undefined) {
      setInternalJobs((prev) =>
        prev.map((j) => (j.id === job.id ? { ...j, enabled: nextEnabled } : j)),
      )
    }
    try {
      await api.patchSwitches({ cron_toggles: [{ id: job.id, enabled: nextEnabled }] })
      notify.success(nextEnabled ? `已启用「${job.name}」` : `已暂停「${job.name}」`)
      await loadJobs(true)
    } catch (err) {
      if (!isNetworkFrozenError(err)) {
        notify.error('更新定时任务状态失败', {
          description: formatConsoleError(err, '请稍后重试'),
        })
      }
      await loadJobs(true)
    } finally {
      setMutating(false)
    }
  }

  const handleRunNow = async (job: CronJobItem) => {
    if (!guardAction(`运行定时任务「${job.name}」`)) return
    const pending = notify.loading(`我去跑一下「${job.name}」…`, {
      id: `moss-cron-run-${job.id}`,
    })
    try {
      const res = await api.runCronJobNow(job.id)
      pending.settle.success(`我开始跑「${job.name}」了`, {
        description: res.message,
      })
      await loadJobs(true)
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error(`没能跑起「${job.name}」`, {
        description: formatConsoleError(err, '稍后再试'),
      })
      throw err
    }
  }

  const handleDelete = async (job: CronJobItem) => {
    if (!guardAction('删除定时任务')) return
    setMutating(true)
    try {
      await api.deleteCronJob(job.id)
      notify.info(`已删除定时任务「${job.name}」`)
      await loadJobs(true)
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('删除定时任务失败', {
        description: formatConsoleError(err, '请稍后重试'),
      })
      throw err
    } finally {
      setMutating(false)
    }
  }

  const enabledCount = jobs.filter((j) => j.enabled).length

  return (
    <>
      <div
        data-slot="fleet-cron-manager"
        className={cn(
          'overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]',
        )}
      >
        {/* Header Bar */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/75 px-4 py-3">
          <div className="flex items-center gap-2">
            <RiCalendarScheduleLine className="size-4 text-primary" aria-hidden="true" />
            <h2 className="m-0 text-[14px] font-semibold text-foreground">
              {compact ? '定时习惯与任务' : '舰队定时任务 (Fleet Cron)'}
            </h2>
            <StatusPill tone={enabledCount > 0 ? 'moss' : 'neutral'} size="xs" mono>
              {enabledCount}/{jobs.length} 启用
            </StatusPill>
          </div>
          <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
            <span className="inline-flex">
              <button
                type="button"
                data-slot="cron-create-btn"
                disabled={mutating || isFrozen}
                onClick={handleOpenCreate}
                className="inline-flex h-7.5 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-primary bg-primary px-2.5 text-xs font-semibold text-primary-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RiAddLine className="size-3.5" aria-hidden="true" />
                <span>新建任务</span>
              </button>
            </span>
          </MossTooltip>
        </div>

        {/* Jobs List */}
        {loading && jobs.length === 0 ? (
          <div className="space-y-2 p-4">
            <div className="larry-shimmer h-14 rounded-[var(--r-control)]" />
            <div className="larry-shimmer h-14 rounded-[var(--r-control)]" />
          </div>
        ) : jobs.length === 0 ? (
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-5">
            <div className="flex items-center gap-3">
              <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-[10px] border border-border bg-surface-stage text-subtle">
                <RiCalendarScheduleLine className="size-4" aria-hidden="true" />
              </span>
              <div className="min-w-0">
                <div className="text-[13px] font-medium text-foreground">暂无定时任务</div>
                <div className="mt-0.5 text-xs text-muted-foreground">
                  点右上角新建，或直接叫我帮你定一个
                </div>
              </div>
            </div>
          </div>
        ) : (
          <div className="divide-y divide-border/70">
            {jobs.map((job) => {
              const triggerKind = job.trigger_kind ?? (job.run_at_ms ? 'once' : 'recurring')
              const targetKind = job.target_kind ?? 'slack'
              const execMode = job.mode ?? 'agent'
              const isCompletedOnce = triggerKind === 'once' && Boolean(job.completed_at_ms)
              const targetLabel =
                targetKind === 'session'
                  ? sessionNameById.get(job.target_id ?? '') || job.target_id || 'Session'
                  : job.target_id
                    ? `Slack ${job.target_id}`
                    : 'Slack'

              return (
                <div
                  key={job.id}
                  data-slot={`cron-row-${job.id}`}
                  className={cn(
                    'flex flex-col gap-2.5 px-4 py-3 transition-colors hover:bg-surface-stage/40 sm:flex-row sm:items-center sm:justify-between',
                    (!job.enabled || isCompletedOnce) && 'opacity-75',
                  )}
                >
                  <div className="flex min-w-0 flex-1 items-start gap-3">
                    <span
                      className={cn(
                        'mt-0.5 inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border',
                        job.enabled && !isCompletedOnce
                          ? 'border-moss-border/60 bg-moss-soft text-moss-ink'
                          : 'border-border bg-surface-stage text-subtle',
                      )}
                    >
                      <RiCalendarScheduleLine className="size-4" aria-hidden="true" />
                    </span>

                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="truncate text-[13px] font-semibold text-foreground">
                          {job.name}
                        </span>
                        {/* Trigger Kind Badge */}
                        <StatusPill
                          tone={triggerKind === 'once' ? 'amber' : 'moss'}
                          size="xs"
                        >
                          <RiTimeLine className="size-2.5" aria-hidden="true" />
                          <span>{triggerKind === 'once' ? '单次' : '周期'}</span>
                        </StatusPill>
                        {/* Target Badge */}
                        <StatusPill
                          tone={targetKind === 'session' ? 'indigo' : 'primary'}
                          size="xs"
                        >
                          {targetKind === 'session' ? (
                            <RiTerminalBoxLine className="size-2.5" aria-hidden="true" />
                          ) : (
                            <RiChat3Line className="size-2.5" aria-hidden="true" />
                          )}
                          <span>{targetLabel}</span>
                        </StatusPill>
                        {/* Mode Badge */}
                        <StatusPill
                          tone={execMode === 'no_agent' ? 'neutral' : 'primary'}
                          size="xs"
                        >
                          {execMode === 'no_agent' ? (
                            <RiCommandLine className="size-2.5" aria-hidden="true" />
                          ) : (
                            <RiSparkling2Line className="size-2.5" aria-hidden="true" />
                          )}
                          <span>{execMode === 'no_agent' ? 'NoAgent' : 'Agent'}</span>
                        </StatusPill>
                      </div>

                      <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
                        <span className="font-mono text-foreground/85">
                          {resolveScheduleDisplay(job)}
                        </span>
                        {job.last_run_at && (
                          <>
                            <span aria-hidden="true">·</span>
                            <span>上次运行 {formatRelativeTime(job.last_run_at)}</span>
                          </>
                        )}
                      </div>

                      {!compact && (job.prompt || (job.command && job.command.length > 0)) && (
                        <p className="mt-1 mb-0 line-clamp-1 font-mono text-xs text-muted-foreground/85">
                          {execMode === 'no_agent' && job.command
                            ? `$ ${job.command.join(' ')}`
                            : job.prompt}
                        </p>
                      )}
                    </div>
                  </div>

                  {/* Row Actions: Run Now, Edit, Delete PopConfirm, Pause/Resume Switch */}
                  <div className="flex shrink-0 items-center justify-end gap-1.5">
                    <CronRunNowButton
                      job={job}
                      disabled={mutating || isFrozen}
                      freezeTooltip={isFrozen ? freezeTooltip : undefined}
                      onRunNow={handleRunNow}
                    />

                    <MossTooltip content={isFrozen ? freezeTooltip : `编辑「${job.name}」`}>
                      <span className="inline-flex">
                        <button
                          type="button"
                          aria-label={`编辑 ${job.name}`}
                          disabled={mutating || isFrozen}
                          onClick={() => handleOpenEdit(job)}
                          className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <RiEditLine className="size-3.5" aria-hidden="true" />
                        </button>
                      </span>
                    </MossTooltip>

                    <PopConfirm
                      mask
                      destructive
                      side="left"
                      align="end"
                      title={`删除「${job.name}」？`}
                      description="移除后不再触发，无法撤销。"
                      confirmLabel="确认删除"
                      confirmingLabel="删除中…"
                      onConfirm={() => handleDelete(job)}
                      trigger={
                        <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                          <span className="inline-flex">
                            <button
                              type="button"
                              aria-label={`删除 ${job.name}`}
                              disabled={mutating || isFrozen}
                              className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border bg-card text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-crimson-border hover:bg-crimson-soft hover:text-crimson-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
                            >
                              <RiDeleteBin6Line className="size-3.5" aria-hidden="true" />
                            </button>
                          </span>
                        </MossTooltip>
                      }
                    />

                    <div className="ml-1 pl-1.5 border-l border-border/70">
                      <MossSwitch
                        checked={job.enabled}
                        disabled={mutating || isCompletedOnce || isFrozen}
                        ariaLabel={`切换 ${job.name} 启用状态`}
                        onCheckedChange={(next) => void handleToggleEnabled(job, next)}
                      />
                    </div>
                  </div>
                </div>
              )
            })}
          </div>
        )}
      </div>

      <CronEditorSheet
        open={editorOpen}
        editingJob={editingJob}
        sessions={sessions}
        saving={mutating}
        onOpenChange={setEditorOpen}
        onSubmit={handleSubmitEditor}
      />
    </>
  )
}
