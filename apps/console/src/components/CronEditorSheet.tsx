import {
  RiCalendarScheduleLine,
  RiChat3Line,
  RiCommandLine,
  RiSaveLine,
  RiSparkling2Line,
  RiTerminalBoxLine,
  RiTimeLine,
} from '@remixicon/react'
import { useEffect, useMemo, useState } from 'react'
import {
  AdaptiveTabSwitch,
  DetailSheet,
  SelectMenu,
  type AdaptiveTabItem,
  type SelectMenuOption,
} from './larry-ui'
import { MossSwitch } from './MossSwitch'
import type {
  CronExecutionMode,
  CronJobItem,
  CronJobMutationInput,
  CronTargetKind,
  CronTriggerKind,
  TeamSessionNode,
} from '../lib/types'

export interface CronEditorSheetProps {
  open: boolean
  editingJob: CronJobItem | null
  sessions: readonly TeamSessionNode[]
  saving: boolean
  onOpenChange: (open: boolean) => void
  onSubmit: (payload: CronJobMutationInput, editingId: string | null) => Promise<void>
}

type OnceInputMode = 'after' | 'datetime'

const TRIGGER_ITEMS: readonly AdaptiveTabItem<CronTriggerKind>[] = [
  { value: 'recurring', label: '周期重复 (Cron)' },
  { value: 'once', label: '单次触发 (Once)' },
]

const ONCE_MODE_ITEMS: readonly AdaptiveTabItem<OnceInputMode>[] = [
  { value: 'after', label: '延迟分钟 (--after)' },
  { value: 'datetime', label: '指定时间点' },
]

const TARGET_ITEMS: readonly AdaptiveTabItem<CronTargetKind>[] = [
  { value: 'slack', label: 'Slack 频道 / 私信', icon: RiChat3Line },
  { value: 'session', label: '本机会话 (Session)', icon: RiTerminalBoxLine },
]

const MODE_ITEMS: readonly AdaptiveTabItem<CronExecutionMode>[] = [
  { value: 'agent', label: 'Agent 提示词', icon: RiSparkling2Line },
  { value: 'no_agent', label: 'NoAgent 直跑命令', icon: RiCommandLine },
]

const CRON_PRESETS: readonly { label: string; expr: string }[] = [
  { label: '每 30 分钟', expr: '*/30 * * * *' },
  { label: '每小时整点', expr: '0 * * * *' },
  { label: '每天 09:00', expr: '0 9 * * *' },
  { label: '工作日 18:00', expr: '0 18 * * 1-5' },
]

function toDatetimeLocalValue(ms: number): string {
  const d = new Date(ms)
  if (Number.isNaN(d.getTime())) return ''
  const yyyy = d.getFullYear()
  const mm = String(d.getMonth() + 1).padStart(2, '0')
  const dd = String(d.getDate()).padStart(2, '0')
  const hh = String(d.getHours()).padStart(2, '0')
  const min = String(d.getMinutes()).padStart(2, '0')
  return `${yyyy}-${mm}-${dd}T${hh}:${min}`
}

/**
 * Split a simple shell command string into argv tokens respecting single/double quotes.
 */
function splitCommandArgs(raw: string): string[] {
  const args: string[] = []
  let current = ''
  let quote: '"' | "'" | null = null
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i]!
    if (quote) {
      if (ch === quote) {
        quote = null
      } else {
        current += ch
      }
      continue
    }
    if (ch === '"' || ch === "'") {
      quote = ch
      continue
    }
    if (/\s/.test(ch)) {
      if (current.length > 0) {
        args.push(current)
        current = ''
      }
      continue
    }
    current += ch
  }
  if (current.length > 0) args.push(current)
  return args
}

function formatCommandArgs(cmd?: string[] | null): string {
  if (!cmd || cmd.length === 0) return ''
  return cmd
    .map((part) => (/\s/.test(part) ? `"${part.replaceAll('"', '\\"')}"` : part))
    .join(' ')
}

export function CronEditorSheet({
  open,
  editingJob,
  sessions,
  saving,
  onOpenChange,
  onSubmit,
}: Readonly<CronEditorSheetProps>) {
  const [name, setName] = useState('')
  const [triggerKind, setTriggerKind] = useState<CronTriggerKind>('recurring')
  const [schedule, setSchedule] = useState('0 9 * * *')
  const [onceInputMode, setOnceInputMode] = useState<OnceInputMode>('after')
  const [afterMinutes, setAfterMinutes] = useState('30')
  const [runAtLocal, setRunAtLocal] = useState('')
  const [targetKind, setTargetKind] = useState<CronTargetKind>('slack')
  const [targetId, setTargetId] = useState('')
  const [mode, setMode] = useState<CronExecutionMode>('agent')
  const [prompt, setPrompt] = useState('')
  const [commandText, setCommandText] = useState('')
  const [enabled, setEnabled] = useState(true)
  const [formError, setFormError] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    setFormError(null)
    if (editingJob) {
      setName(editingJob.name)
      const kind = editingJob.trigger_kind ?? (editingJob.run_at_ms ? 'once' : 'recurring')
      setTriggerKind(kind)
      setSchedule(editingJob.schedule ?? '0 9 * * *')
      if (editingJob.run_at_ms && editingJob.run_at_ms > 0) {
        setOnceInputMode('datetime')
        setRunAtLocal(toDatetimeLocalValue(editingJob.run_at_ms))
        const diffMin = Math.max(1, Math.round((editingJob.run_at_ms - Date.now()) / 60_000))
        setAfterMinutes(String(diffMin))
      } else {
        setOnceInputMode('after')
        setAfterMinutes('30')
        setRunAtLocal(toDatetimeLocalValue(Date.now() + 30 * 60_000))
      }
      setTargetKind(editingJob.target_kind ?? 'slack')
      setTargetId(editingJob.target_id ?? '')
      setMode(editingJob.mode ?? 'agent')
      setPrompt(editingJob.prompt ?? '')
      setCommandText(formatCommandArgs(editingJob.command))
      setEnabled(editingJob.enabled)
    } else {
      setName('')
      setTriggerKind('recurring')
      setSchedule('0 9 * * *')
      setOnceInputMode('after')
      setAfterMinutes('30')
      setRunAtLocal(toDatetimeLocalValue(Date.now() + 30 * 60_000))
      setTargetKind('slack')
      setTargetId('')
      setMode('agent')
      setPrompt('')
      setCommandText('')
      setEnabled(true)
    }
  }, [open, editingJob])

  const sessionOptions = useMemo<SelectMenuOption<string>[]>(() => {
    const sorted = [...sessions].sort((a, b) => {
      if (a.status === 'running' && b.status !== 'running') return -1
      if (a.status !== 'running' && b.status === 'running') return 1
      return a.name.localeCompare(b.name)
    })
    const opts: SelectMenuOption<string>[] = sorted.map((s) => ({
      value: s.slot_id,
      label: s.name || s.slot_id,
      hint: [s.agent, s.status === 'running' ? '运行中' : '离线', s.team_group]
        .filter(Boolean)
        .join(' · '),
    }))
    if (targetId && !opts.some((o) => o.value === targetId)) {
      opts.unshift({ value: targetId, label: targetId, hint: '已绑定槽位' })
    }
    return opts
  }, [sessions, targetId])

  const handleSave = async () => {
    const trimmedName = name.trim()
    if (!trimmedName) {
      setFormError('请填写定时任务名称')
      return
    }

    let finalSchedule: string | undefined
    let finalAfter: string | undefined
    let finalRunAtMs: number | null | undefined

    if (triggerKind === 'recurring') {
      const expr = schedule.trim()
      const fields = expr.split(/\s+/).filter(Boolean)
      if (fields.length !== 5) {
        setFormError('周期表达式必须为标准 5 段 Cron（分 时 日 月 周），例如 0 9 * * *')
        return
      }
      finalSchedule = expr
    } else if (onceInputMode === 'after') {
      const mins = Number.parseInt(afterMinutes, 10)
      if (!Number.isFinite(mins) || mins < 1) {
        setFormError('请输入大于 0 的延迟分钟数')
        return
      }
      finalAfter = `${mins}m`
      finalRunAtMs = Date.now() + mins * 60_000
    } else {
      const parsed = Date.parse(runAtLocal)
      if (Number.isNaN(parsed)) {
        setFormError('请选择有效的触发日期与时间')
        return
      }
      finalRunAtMs = parsed
    }

    if (targetKind === 'session' && !targetId.trim()) {
      setFormError('请选择目标本机会话')
      return
    }

    let finalPrompt: string | null = null
    let finalCommand: string[] | null = null
    if (mode === 'agent') {
      const trimmedPrompt = prompt.trim()
      if (!trimmedPrompt) {
        setFormError('Agent 模式下请填写需要执行的提示词内容')
        return
      }
      finalPrompt = trimmedPrompt
    } else {
      const argv = splitCommandArgs(commandText.trim())
      if (argv.length === 0) {
        setFormError('NoAgent 模式下请填写需要执行的命令行参数')
        return
      }
      finalCommand = argv
    }

    setFormError(null)
    const payload: CronJobMutationInput = {
      name: trimmedName,
      trigger_kind: triggerKind,
      ...(finalSchedule !== undefined ? { schedule: finalSchedule } : {}),
      ...(finalAfter !== undefined ? { after: finalAfter } : {}),
      ...(finalRunAtMs !== undefined ? { run_at_ms: finalRunAtMs } : {}),
      target_kind: targetKind,
      target_id: targetId.trim() || null,
      mode,
      prompt: finalPrompt,
      command: finalCommand,
      enabled,
    }
    await onSubmit(payload, editingJob?.id ?? null)
  }

  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="form"
      leadingIcon={
        <span className="inline-flex size-8 items-center justify-center rounded-lg border border-primary-border bg-primary-soft text-primary-ink">
          <RiCalendarScheduleLine className="size-4" aria-hidden="true" />
        </span>
      }
      title={editingJob ? `编辑定时任务 · ${editingJob.name}` : '新建定时任务'}
      footer={
        <>
          <button
            type="button"
            disabled={saving}
            onClick={() => onOpenChange(false)}
            className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:bg-surface-stage hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
          >
            取消
          </button>
          <button
            type="button"
            disabled={saving}
            onClick={() => void handleSave()}
            className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:bg-primary-hover enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RiSaveLine className="size-3.5" aria-hidden="true" />
            <span>{saving ? '保存中…' : editingJob ? '保存修改' : '创建任务'}</span>
          </button>
        </>
      }
    >
      <div className="space-y-4">
        {formError && (
          <div
            role="alert"
            className="rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft px-3 py-2 text-xs font-medium text-crimson-ink"
          >
            {formError}
          </div>
        )}

        {/* Job Name */}
        <div className="space-y-1.5">
          <label htmlFor="cron-name-input" className="block text-xs font-semibold text-foreground">
            任务名称
          </label>
          <input
            id="cron-name-input"
            type="text"
            value={name}
            disabled={saving}
            onChange={(e) => setName(e.target.value)}
            placeholder="例如：每日晨间健康巡检"
            className="h-9 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-3 text-xs text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
          />
        </div>

        {/* Trigger Kind: Recurring vs Once */}
        <div className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
              <RiTimeLine className="size-3.5 text-primary" aria-hidden="true" />
              <span>触发机制</span>
            </span>
          </div>
          <AdaptiveTabSwitch
            size="sm"
            variant="segmented"
            label="触发机制切换"
            items={TRIGGER_ITEMS}
            value={triggerKind}
            onChange={setTriggerKind}
          />

          {triggerKind === 'recurring' ? (
            <div className="space-y-2">
              <label
                htmlFor="cron-schedule-input"
                className="block text-xs font-medium text-muted-foreground"
              >
                5 段 Cron 表达式（分 时 日 月 周）
              </label>
              <input
                id="cron-schedule-input"
                type="text"
                value={schedule}
                disabled={saving}
                onChange={(e) => setSchedule(e.target.value)}
                placeholder="0 9 * * *"
                className="h-8.5 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 font-mono text-xs text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
              />
              <div className="flex flex-wrap gap-1.5">
                {CRON_PRESETS.map((preset) => (
                  <button
                    key={preset.expr}
                    type="button"
                    disabled={saving}
                    onClick={() => setSchedule(preset.expr)}
                    className="inline-flex cursor-pointer items-center gap-1 rounded-full border border-border bg-surface-stage px-2.5 py-0.5 text-xs font-medium text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <span>{preset.label}</span>
                    <span className="font-mono text-xs opacity-75">{preset.expr}</span>
                  </button>
                ))}
              </div>
            </div>
          ) : (
            <div className="space-y-2.5">
              <AdaptiveTabSwitch
                size="sm"
                variant="pill-tabs"
                label="单次触发输入方式"
                items={ONCE_MODE_ITEMS}
                value={onceInputMode}
                onChange={setOnceInputMode}
              />
              {onceInputMode === 'after' ? (
                <div className="flex items-center gap-2">
                  <input
                    id="cron-after-minutes"
                    type="number"
                    min={1}
                    max={43200}
                    aria-label="延迟触发分钟数"
                    value={afterMinutes}
                    disabled={saving}
                    onChange={(e) => setAfterMinutes(e.target.value)}
                    className="h-8.5 w-28 rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 font-mono text-xs text-foreground shadow-[var(--shadow-sm)] focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
                  />
                  <span className="text-xs text-muted-foreground">分钟后执行一次（执行完自动完结）</span>
                </div>
              ) : (
                <div className="space-y-1">
                  <label
                    htmlFor="cron-run-at-input"
                    className="block text-xs font-medium text-muted-foreground"
                  >
                    本地触发时间
                  </label>
                  <input
                    id="cron-run-at-input"
                    type="datetime-local"
                    value={runAtLocal}
                    disabled={saving}
                    onChange={(e) => setRunAtLocal(e.target.value)}
                    className="h-8.5 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 font-mono text-xs text-foreground shadow-[var(--shadow-sm)] focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
                  />
                </div>
              )}
            </div>
          )}
        </div>

        {/* Target: Slack vs Session */}
        <div className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <div className="text-xs font-semibold text-foreground">投递目标</div>
          <AdaptiveTabSwitch
            size="sm"
            variant="segmented"
            label="投递目标类型"
            items={TARGET_ITEMS}
            value={targetKind}
            onChange={(next) => {
              setTargetKind(next)
              if (next === 'slack') setTargetId('')
            }}
          />

          {targetKind === 'session' ? (
            <div className="space-y-1.5">
              <label className="block text-xs font-medium text-muted-foreground">
                选择目标本机会话
              </label>
              {sessionOptions.length > 0 ? (
                <SelectMenu
                  ariaLabel="选择目标本机会话"
                  value={targetId}
                  onValueChange={setTargetId}
                  options={sessionOptions}
                  placeholder="选择活跃会话槽位…"
                  disabled={saving}
                />
              ) : (
                <input
                  type="text"
                  aria-label="目标会话 Slot ID"
                  value={targetId}
                  disabled={saving}
                  onChange={(e) => setTargetId(e.target.value)}
                  placeholder="输入目标会话 slot_id（当前无在线会话列表）"
                  className="h-8.5 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 font-mono text-xs text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none"
                />
              )}
            </div>
          ) : (
            <div className="space-y-1.5">
              <label
                htmlFor="cron-slack-target-input"
                className="block text-xs font-medium text-muted-foreground"
              >
                Slack 频道 ID（可选，留空默认推送 Owner 私信）
              </label>
              <input
                id="cron-slack-target-input"
                type="text"
                value={targetId}
                disabled={saving}
                onChange={(e) => setTargetId(e.target.value)}
                placeholder="例如 C0123456789（留空默认 Owner DM）"
                className="h-8.5 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 font-mono text-xs text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none"
              />
            </div>
          )}
        </div>

        {/* Mode: Agent Prompt vs NoAgent Command */}
        <div className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3.5">
          <div className="text-xs font-semibold text-foreground">执行方式</div>
          <AdaptiveTabSwitch
            size="sm"
            variant="segmented"
            label="执行方式切换"
            items={MODE_ITEMS}
            value={mode}
            onChange={setMode}
          />

          {mode === 'agent' ? (
            <div className="space-y-1.5">
              <label
                htmlFor="cron-prompt-input"
                className="block text-xs font-medium text-muted-foreground"
              >
                提示词（到点后由我或目标会话执行）
              </label>
              <textarea
                id="cron-prompt-input"
                rows={4}
                value={prompt}
                disabled={saving}
                onChange={(e) => setPrompt(e.target.value)}
                placeholder="例如：巡检本机活跃会话与磁盘余量，有异常则简明汇报，无异常静默。"
                className="w-full resize-y rounded-[var(--r-control)] border border-border-control bg-input-surface p-2.5 text-xs leading-relaxed text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
              />
            </div>
          ) : (
            <div className="space-y-1.5">
              <label
                htmlFor="cron-command-input"
                className="block text-xs font-medium text-muted-foreground"
              >
                命令（空格分隔参数，支持引号）
              </label>
              <input
                id="cron-command-input"
                type="text"
                value={commandText}
                disabled={saving}
                onChange={(e) => setCommandText(e.target.value)}
                placeholder='例如：cc-moss doctor --json'
                className="h-8.5 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 font-mono text-xs text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
              />
            </div>
          )}
        </div>

        {/* Initial Enabled Switch */}
        <div className="flex items-center justify-between gap-3 rounded-[var(--r-card)] border border-border bg-surface-stage/60 px-3.5 py-2.5">
          <div className="min-w-0">
            <div className="text-xs font-semibold text-foreground">启用该定时任务</div>
          </div>
          <MossSwitch
            checked={enabled}
            disabled={saving}
            ariaLabel="切换定时任务启用状态"
            onCheckedChange={setEnabled}
          />
        </div>
      </div>
    </DetailSheet>
  )
}
