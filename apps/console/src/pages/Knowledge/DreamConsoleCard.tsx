import {
  RiArrowDownSLine,
  RiChatSmile2Line,
  RiDatabase2Line,
  RiGroupLine,
  RiHistoryLine,
  RiLoader4Line,
  RiMailSendLine,
  RiMoonClearLine,
  RiPulseLine,
  RiRefreshLine,
  RiSparkling2Line,
  RiTimeLine,
  type RemixiconComponentType,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  MarkdownView,
  MossTooltip,
  SelectMenu,
  StatusPill,
  type SelectMenuOption,
  type StatusPillTone,
} from '../../components/larry-ui'
import { MossSwitch } from '../../components/MossSwitch'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { api } from '../../lib/api'
import { cn } from '../../lib/cn'
import { formatCompactDuration, formatRelativeTime, formatShortTimestamp } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type {
  DreamConfigUpdatePayload,
  DreamEligibility,
  DreamModuleId,
  DreamPayload,
  DreamReport,
} from '../../lib/types'

const DREAM_TOAST_ID = 'moss-dream-action'

interface DreamModuleMeta {
  id: DreamModuleId
  label: string
  description: string
  icon: RemixiconComponentType
}

const DREAM_MODULES: readonly DreamModuleMeta[] = [
  {
    id: 'memory_space',
    label: '记忆与空间',
    description: '归并重复笔记、清理过期缓存与索引体检',
    icon: RiDatabase2Line,
  },
  {
    id: 'slack_voice',
    label: 'Slack 表达复盘',
    description: '复盘语气分寸、精简度与零泄漏边界',
    icon: RiChatSmile2Line,
  },
  {
    id: 'colleagues',
    label: '同事画像演进',
    description: '补齐语言时区标签、温和校准沟通偏好',
    icon: RiGroupLine,
  },
  {
    id: 'fleet_ops',
    label: '机队与运维复盘',
    description: '汇总会话健康度、巡检异常与进化建议',
    icon: RiPulseLine,
  },
]

const HOUR_OPTIONS: readonly SelectMenuOption<string>[] = Array.from({ length: 24 }, (_, hour) => {
  const label = `${String(hour).padStart(2, '0')}:00`
  return { value: String(hour), label }
})

function formatHour(hour: number): string {
  const clamped = Number.isFinite(hour) ? Math.max(0, Math.min(23, Math.round(hour))) : 0
  return `${String(clamped).padStart(2, '0')}:00`
}

function countReportFindings(report: DreamReport | null): number {
  if (!report) return 0
  return report.modules.reduce((acc, m) => acc + (m.findings_count || 0), 0)
}

function formatRunDuration(report: DreamReport): string {
  const diffMs = Math.max(0, report.finished_at_ms - report.started_at_ms)
  if (diffMs < 1000) return '<1s'
  return formatCompactDuration(Math.round(diffMs / 1000))
}

function describeEligibility(eligibility: DreamEligibility | undefined): string {
  if (!eligibility) return ''
  if (eligibility.eligible) return '当前处于窗口内 · 空闲就绪'
  const reason = eligibility.reason
  if (reason === 'host_mode_disabled') return '需开启主人模式（moss-kube）'
  if (reason === 'dream_disabled') return '夜间自动整理已暂停'
  if (reason === 'network_offline') return '离线休眠中 · 联网后恢复'
  if (reason === 'interval_not_elapsed') return '本周期已整理 · 等待下个窗口'
  if (reason === 'owner_turn_active') return '对话活跃中 · 稍后空闲执行'
  if (reason === 'idle_threshold_not_met') return '等待安静空闲窗口'
  if (reason.startsWith('outside_window_')) return '等待进入夜间时间窗'
  return ''
}

function runStatusDotClass(status: DreamReport['status']): string {
  switch (status) {
    case 'completed':
      return 'bg-moss'
    case 'skipped':
      return 'bg-amber'
    case 'failed':
      return 'bg-crimson'
  }
}

function runStatusLabel(status: DreamReport['status']): string {
  switch (status) {
    case 'completed':
      return '已完成'
    case 'skipped':
      return '已跳过'
    case 'failed':
      return '失败'
  }
}

export interface DreamConsoleCardProps {
  botName?: string
  onDreamRan?: () => void
}

export function DreamConsoleCard({
  botName = 'Moss',
  onDreamRan,
}: Readonly<DreamConsoleCardProps>) {
  const freeze = useNetworkFreeze()
  const [dream, setDream] = useState<DreamPayload | null>(null)
  const [loading, setLoading] = useState<boolean>(true)
  const [error, setError] = useState<string | null>(null)
  const [saving, setSaving] = useState<boolean>(false)
  const [running, setRunning] = useState<boolean>(false)
  const [digestExpanded, setDigestExpanded] = useState<boolean>(false)
  const [historyOpen, setHistoryOpen] = useState<boolean>(false)

  const abortRef = useRef<AbortController | null>(null)
  const committedRef = useRef<DreamPayload | null>(null)
  const saveSeqRef = useRef<number>(0)

  const loadDream = useCallback(async (signal?: AbortSignal) => {
    abortRef.current?.abort()
    const controller = signal ? null : new AbortController()
    if (controller) abortRef.current = controller
    const effectiveSignal = signal ?? controller?.signal

    setError(null)
    try {
      const res = await api.getDream(effectiveSignal)
      if (!effectiveSignal?.aborted) {
        committedRef.current = res
        setDream(res)
      }
    } catch (err) {
      if (effectiveSignal?.aborted) return
      setError(err instanceof Error ? err.message : '加载夜间整理状态失败')
    } finally {
      if (controller && abortRef.current === controller) {
        abortRef.current = null
      }
      if (!effectiveSignal?.aborted) {
        setLoading(false)
      }
    }
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    void loadDream(controller.signal)
    return () => {
      controller.abort()
      abortRef.current?.abort()
    }
  }, [loadDream])

  const commitConfigPatch = useCallback(
    async (
      patch: DreamConfigUpdatePayload,
      optimisticMutator: (prev: DreamPayload) => DreamPayload,
      successTitle: string,
    ) => {
      if (!dream) return
      if (!freeze.guardAction('调整夜间整理配置')) {
        return
      }
      const seq = saveSeqRef.current + 1
      saveSeqRef.current = seq
      setDream((prev) => (prev ? optimisticMutator(prev) : prev))
      setSaving(true)
      try {
        const updated = await api.updateDreamConfig(patch)
        if (seq !== saveSeqRef.current) return
        committedRef.current = updated
        setDream(updated)
        notify.success(successTitle, {
          id: DREAM_TOAST_ID,
          description: updated.config.enabled
            ? `时间窗 ${formatHour(updated.config.window_start_hour)}–${formatHour(updated.config.window_end_hour)} · 晨报${updated.config.deliver_digest ? '开启' : '关闭'}`
            : '自动整理已暂停，仍可随时手动触发',
        })
      } catch (err) {
        if (seq !== saveSeqRef.current) return
        if (committedRef.current) {
          setDream(committedRef.current)
        }
        if (!isNetworkFrozenError(err)) {
          notify.error('保存夜间整理配置失败', {
            id: DREAM_TOAST_ID,
            description: err instanceof Error ? err.message : '请稍后重试',
          })
        }
      } finally {
        if (seq === saveSeqRef.current) {
          setSaving(false)
        }
      }
    },
    [dream, freeze],
  )

  const handleToggleMaster = useCallback(
    (nextEnabled: boolean) => {
      void commitConfigPatch(
        { enabled: nextEnabled },
        (prev) => ({
          ...prev,
          config: { ...prev.config, enabled: nextEnabled },
        }),
        nextEnabled ? '已开启夜间整理' : '已暂停夜间整理',
      )
    },
    [commitConfigPatch],
  )

  const handleToggleModule = useCallback(
    (moduleId: DreamModuleId) => {
      if (!dream || freeze.isFrozen) return
      const nextVal = !dream.config.modules[moduleId]
      const meta = DREAM_MODULES.find((m) => m.id === moduleId)
      void commitConfigPatch(
        { modules: { [moduleId]: nextVal } },
        (prev) => ({
          ...prev,
          config: {
            ...prev.config,
            modules: {
              ...prev.config.modules,
              [moduleId]: nextVal,
            },
          },
        }),
        `${meta?.label ?? moduleId}${nextVal ? '已开启' : '已关闭'}`,
      )
    },
    [commitConfigPatch, dream, freeze.isFrozen],
  )

  const handleWindowHourChange = useCallback(
    (bound: 'window_start_hour' | 'window_end_hour', raw: string) => {
      const parsed = Number.parseInt(raw, 10)
      if (!Number.isFinite(parsed) || parsed < 0 || parsed > 23) return
      void commitConfigPatch(
        { [bound]: parsed },
        (prev) => ({
          ...prev,
          config: {
            ...prev.config,
            [bound]: parsed,
          },
        }),
        '已更新夜间整理时间窗',
      )
    },
    [commitConfigPatch],
  )

  const handleToggleDigest = useCallback(
    (nextDeliver: boolean) => {
      void commitConfigPatch(
        { deliver_digest: nextDeliver },
        (prev) => ({
          ...prev,
          config: {
            ...prev.config,
            deliver_digest: nextDeliver,
          },
        }),
        nextDeliver ? '已开启晨报推送' : '已关闭晨报推送',
      )
    },
    [commitConfigPatch],
  )

  const handleRunNow = useCallback(async () => {
    if (running) return
    if (!freeze.guardAction('立即执行夜间整理')) return
    setRunning(true)
    try {
      const res = await api.runDream({ no_llm: true, dry_run: false })
      committedRef.current = res.dream
      setDream(res.dream)
      const findings = countReportFindings(res.report)
      const actions = res.report.actions_applied.length
      notify.success('已完成一次快速整理', {
        id: DREAM_TOAST_ID,
        description:
          findings > 0 || actions > 0
            ? `发现 ${findings} 项信号 · 自动收口 ${actions} 项（${formatRunDuration(res.report)}）`
            : `记忆、表达、同事档案与运行态均保持干净（${formatRunDuration(res.report)}）`,
      })
      onDreamRan?.()
    } catch (err) {
      if (!isNetworkFrozenError(err)) {
        notify.error('执行整理失败', {
          id: DREAM_TOAST_ID,
          description: err instanceof Error ? err.message : '请稍后重试',
        })
      }
    } finally {
      setRunning(false)
    }
  }, [freeze, onDreamRan, running])

  const statusPillMeta = useMemo<{ tone: StatusPillTone; label: string; dot: boolean }>(() => {
    if (!dream) return { tone: 'neutral', label: '加载中', dot: false }
    if (!dream.host_mode_enabled) {
      return { tone: 'neutral', label: '需主人模式', dot: false }
    }
    if (dream.config.enabled) {
      return {
        tone: 'moss',
        label: `已开启 · ${formatHour(dream.config.window_start_hour)}–${formatHour(dream.config.window_end_hour)}`,
        dot: true,
      }
    }
    return { tone: 'neutral', label: '已暂停', dot: false }
  }, [dream])

  const latestReport = dream?.latest_report ?? null
  const recentRuns = useMemo(() => (dream?.recent_runs ?? []).slice(0, 5), [dream?.recent_runs])
  const latestFindings = useMemo(() => countReportFindings(latestReport), [latestReport])
  const latestActions = latestReport?.actions_applied.length ?? 0
  const latestProposals = latestReport?.proposals_created.length ?? 0
  const digestText = latestReport?.digest_markdown?.trim() ?? ''
  const isLongDigest = digestText.length > 260 || digestText.split('\n').length > 5
  const eligibilityNote = useMemo(
    () => describeEligibility(dream?.eligibility),
    [dream?.eligibility],
  )

  if (loading && !dream) {
    return (
      <section
        data-slot="dream-console-card"
        aria-label="夜间整理 · Moss Dream"
        className="rounded-[var(--r-panel)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5"
      >
        <div className="larry-shimmer h-36 rounded-[var(--r-control)]" />
      </section>
    )
  }

  if (error && !dream) {
    return (
      <section
        data-slot="dream-console-card"
        aria-label="夜间整理 · Moss Dream"
        className="rounded-[var(--r-panel)] border border-crimson-border bg-crimson-soft/45 p-4 text-xs text-crimson-ink shadow-[var(--shadow-card)] md:p-5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="font-semibold">夜间整理 · Moss Dream 状态加载失败</div>
            <p className="mt-0.5 mb-0 opacity-90">{error}</p>
          </div>
          <button
            type="button"
            onClick={() => void loadDream()}
            className="inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-2.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      </section>
    )
  }

  if (!dream) return null

  const controlsDisabled = freeze.isFrozen || saving
  const runTooltip = freeze.isFrozen
    ? freeze.freezeTooltip
    : running
      ? '正在执行本地整理扫描…'
      : `立即执行一次快速整理（覆盖当前已开启的模块，不打断 ${botName} 对话）`

  return (
    <section
      data-slot="dream-console-card"
      aria-label="夜间整理 · Moss Dream"
      className="rounded-[var(--r-panel)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5"
    >
      {/* Calm Header */}
      <div className="flex flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <span
            aria-hidden="true"
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-indigo-border bg-indigo-soft text-indigo-ink"
          >
            <RiMoonClearLine className="size-3.5" />
          </span>
          <h3 className="m-0 text-[14.5px] font-bold tracking-[-0.01em] text-foreground">
            夜间整理 · Moss Dream
          </h3>
          <StatusPill tone={statusPillMeta.tone} size="xs" dot={statusPillMeta.dot}>
            {statusPillMeta.label}
          </StatusPill>
          {saving && (
            <span className="font-mono text-[11px] text-muted-foreground">同步中…</span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <MossTooltip
            content={
              freeze.isFrozen
                ? freeze.freezeTooltip
                : dream.config.enabled
                  ? '关闭夜间自动定时整理（仍可随时手动触发）'
                  : '开启夜间空闲窗口自动整理'
            }
          >
            <div className="inline-flex items-center gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage/70 px-2.5 py-1">
              <span className="text-[11.5px] font-medium text-muted-foreground">自动整理</span>
              <MossSwitch
                checked={dream.config.enabled}
                disabled={controlsDisabled}
                ariaLabel="夜间自动整理总开关"
                onCheckedChange={handleToggleMaster}
              />
            </div>
          </MossTooltip>

          <MossTooltip content={runTooltip}>
            <span className="inline-flex">
              <button
                type="button"
                data-slot="dream-run-now-btn"
                disabled={freeze.isFrozen || running}
                onClick={() => void handleRunNow()}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary-border bg-primary-soft px-3 text-xs font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-50"
              >
                {running ? (
                  <RiLoader4Line className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />
                ) : (
                  <RiSparkling2Line className="size-3.5 shrink-0" aria-hidden="true" />
                )}
                <span>{running ? '整理中…' : '立即整理'}</span>
              </button>
            </span>
          </MossTooltip>
        </div>
      </div>

      {/* 4 Orthogonal Module Toggles (2x2 Interactive Grid) */}
      <div
        role="group"
        aria-label="整理模块开关"
        className="mt-3.5 grid grid-cols-1 gap-2 sm:grid-cols-2"
      >
        {DREAM_MODULES.map((mod) => {
          const Icon = mod.icon
          const active = dream.config.modules[mod.id]
          const modSummary = latestReport?.modules.find((m) => m.module === mod.id)
          const tip = freeze.isFrozen
            ? freeze.freezeTooltip
            : `${mod.label}：${active ? '已启用，点击暂停' : '已暂停，点击启用'}`
          return (
            <MossTooltip key={mod.id} content={tip}>
              <button
                type="button"
                role="switch"
                aria-checked={active}
                data-slot={`dream-module-${mod.id}`}
                disabled={controlsDisabled}
                onClick={() => handleToggleModule(mod.id)}
                className={cn(
                  'group flex w-full cursor-pointer items-start justify-between gap-2.5 rounded-[var(--r-control)] border px-3 py-2.5 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-50',
                  active
                    ? 'border-primary-border/85 bg-primary-soft/45 text-foreground hover:bg-primary-soft/70'
                    : 'border-border bg-surface-stage/55 text-muted-foreground hover:border-border-control hover:bg-surface-stage',
                )}
              >
                <div className="flex min-w-0 items-start gap-2.5">
                  <span
                    aria-hidden="true"
                    className={cn(
                      'mt-0.5 inline-flex size-6 shrink-0 items-center justify-center rounded-[var(--r-micro)] border transition-colors',
                      active
                        ? 'border-primary-border bg-card text-primary-ink'
                        : 'border-border bg-card text-subtle',
                    )}
                  >
                    <Icon className="size-3.5" aria-hidden={true} />
                  </span>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span
                        className={cn(
                          'truncate text-xs font-semibold',
                          active ? 'text-foreground' : 'text-muted-foreground',
                        )}
                      >
                        {mod.label}
                      </span>
                      {modSummary && modSummary.findings_count > 0 && (
                        <span className="rounded-[var(--r-micro)] border border-border bg-card px-1.5 py-0.25 font-mono text-[10px] font-semibold text-muted-foreground tabular-nums">
                          {modSummary.findings_count} 项
                        </span>
                      )}
                    </div>
                    <p className="mt-0.5 mb-0 truncate text-[11px] text-muted-foreground">
                      {mod.description}
                    </p>
                  </div>
                </div>

                <span
                  aria-hidden="true"
                  className={cn(
                    'mt-1.5 inline-flex size-2 shrink-0 rounded-full transition-colors',
                    active ? 'bg-moss' : 'bg-border-control',
                  )}
                />
              </button>
            </MossTooltip>
          )
        })}
      </div>

      {/* Compact Settings Row: Window Hours + Morning Digest */}
      <div
        data-slot="dream-settings-row"
        className="mt-3 flex flex-wrap items-center justify-between gap-x-4 gap-y-2.5 rounded-[var(--r-control)] border border-border/85 bg-surface-stage/55 px-3 py-2"
      >
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1.5 text-xs font-medium text-foreground">
            <RiTimeLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
            <span>整理时间窗</span>
          </span>
          <div className="flex items-center gap-1.5">
            <SelectMenu
              value={String(dream.config.window_start_hour)}
              onValueChange={(v) => handleWindowHourChange('window_start_hour', v)}
              options={HOUR_OPTIONS}
              ariaLabel="夜间整理开始时间"
              size="sm"
              disabled={controlsDisabled}
              className="h-7 w-[82px] px-2 font-mono text-[11.5px] tabular-nums"
            />
            <span className="text-xs text-subtle" aria-hidden="true">
              –
            </span>
            <SelectMenu
              value={String(dream.config.window_end_hour)}
              onValueChange={(v) => handleWindowHourChange('window_end_hour', v)}
              options={HOUR_OPTIONS}
              ariaLabel="夜间整理结束时间"
              size="sm"
              disabled={controlsDisabled}
              className="h-7 w-[82px] px-2 font-mono text-[11.5px] tabular-nums"
            />
          </div>
          {eligibilityNote && (
            <span className="text-[11px] text-muted-foreground">
              {eligibilityNote}
            </span>
          )}
        </div>

        <MossTooltip
          content={
            freeze.isFrozen
              ? freeze.freezeTooltip
              : '夜间发现重要变化或进化建议时，次晨在 Slack 私信发送简洁晨报'
          }
        >
          <div className="inline-flex items-center gap-2">
            <RiMailSendLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
            <span className="text-xs font-medium text-foreground">晨报推送</span>
            <MossSwitch
              checked={dream.config.deliver_digest}
              disabled={controlsDisabled}
              ariaLabel="开启或关闭晨报推送"
              onCheckedChange={handleToggleDigest}
            />
          </div>
        </MossTooltip>
      </div>

      {/* Latest Dream Digest & Telemetry Counters */}
      <div
        data-slot="dream-latest-digest"
        className="mt-3 rounded-[var(--r-control)] border border-border bg-surface-stage/75 px-3 py-2.5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-semibold text-foreground">最新整理摘要</span>
            {latestReport ? (
              <span className="font-mono text-subtle tabular-nums">
                {formatRelativeTime(latestReport.started_at_ms)}
              </span>
            ) : (
              <span className="text-subtle">尚未运行</span>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2.5 font-mono text-[11px] text-muted-foreground tabular-nums">
            <span>累计 {dream.state.total_runs} 次</span>
            {latestReport && (
              <>
                <span>发现 {latestFindings}</span>
                <span>收口 {latestActions}</span>
                {latestProposals > 0 && (
                  <span className="font-semibold text-primary-ink">
                    待拍板 {latestProposals}
                  </span>
                )}
              </>
            )}
          </div>
        </div>

        {digestText ? (
          <div className="mt-2">
            <div
              className={cn(
                isLongDigest && !digestExpanded
                  ? 'max-h-[144px] overflow-y-auto overscroll-contain pr-1'
                  : 'max-h-[340px] overflow-y-auto overscroll-contain pr-1',
              )}
            >
              <MarkdownView content={digestText} compact />
            </div>
            {isLongDigest && (
              <button
                type="button"
                onClick={() => setDigestExpanded((v) => !v)}
                className="mt-1.5 inline-flex cursor-pointer items-center gap-1 text-[11px] font-medium text-brand-accent-text transition-colors hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
              >
                <span>{digestExpanded ? '收起摘要' : '展开完整摘要'}</span>
              </button>
            )}
          </div>
        ) : (
          <p className="mt-1.5 mb-0 text-xs leading-relaxed text-muted-foreground">
            尚未生成整理摘要。开启夜间时间窗后将在空闲时段安静运行，也可点击「立即整理」进行首次体检。
          </p>
        )}
      </div>

      {/* Compact Expandable Recent Run History */}
      {recentRuns.length > 0 && (
        <div className="mt-2.5 border-t border-border/75 pt-2">
          <button
            type="button"
            data-slot="dream-history-toggle"
            aria-expanded={historyOpen}
            onClick={() => setHistoryOpen((v) => !v)}
            className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] px-1 py-1 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
          >
            <span className="inline-flex items-center gap-1.5">
              <RiHistoryLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
              <span>最近记录</span>
              <span className="font-mono text-[11px] text-subtle tabular-nums">
                ({recentRuns.length})
              </span>
            </span>
            <RiArrowDownSLine
              className={cn(
                'size-4 shrink-0 text-subtle transition-transform duration-150',
                historyOpen && 'rotate-180',
              )}
              aria-hidden="true"
            />
          </button>

          {historyOpen && (
            <ul
              data-slot="dream-history-list"
              className="mt-1.5 max-h-56 divide-y divide-border/70 overflow-y-auto overscroll-contain rounded-[var(--r-control)] border border-border/80 bg-surface-stage/40 px-2.5 py-0.5"
            >
              {recentRuns.map((run) => {
                const findings = countReportFindings(run)
                const actions = run.actions_applied.length
                return (
                  <li
                    key={run.run_id}
                    className="flex flex-wrap items-center justify-between gap-2 py-2 text-[11.5px]"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <MossTooltip content={runStatusLabel(run.status)}>
                        <span
                          aria-label={runStatusLabel(run.status)}
                          className={cn(
                            'inline-block size-2 shrink-0 rounded-full',
                            runStatusDotClass(run.status),
                          )}
                        />
                      </MossTooltip>
                      <span className="font-mono text-foreground tabular-nums">
                        {formatShortTimestamp(run.started_at_ms)}
                      </span>
                      <span className="rounded-[var(--r-micro)] border border-border bg-card px-1.5 py-0.25 text-[10.5px] font-medium text-muted-foreground">
                        {run.trigger === 'scheduled' ? '夜间自动' : '手动'}
                      </span>
                      {run.dry_run && (
                        <span className="rounded-[var(--r-micro)] border border-amber-border bg-amber-soft px-1.5 py-0.25 font-mono text-[10px] text-amber-ink">
                          演练
                        </span>
                      )}
                    </div>

                    <div className="flex shrink-0 items-center gap-3 font-mono text-[11px] text-muted-foreground tabular-nums">
                      <span>{formatRunDuration(run)}</span>
                      <span>
                        发现 {findings} · 收口 {actions}
                      </span>
                    </div>
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      )}
    </section>
  )
}
