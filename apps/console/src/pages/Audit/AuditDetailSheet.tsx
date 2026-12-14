import {
  RiArrowDownSLine,
  RiArrowRightSLine,
  RiCheckLine,
  RiFileCopyLine,
  RiInformationLine,
  RiLockLine,
  RiShieldCheckLine,
  RiTimeLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { DetailSheet, StatusPill, type StatusPillTone } from '../../components/larry-ui'
import { notify } from '../../lib/notify'
import type { AuditRow } from '../../lib/types'

export interface AuditDetailSheetProps {
  row: AuditRow | null
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Live countdown seconds synced with table row when result === 'slack_pending'. */
  liveRemainingSec?: number | null
}

function severityMeta(severity: string): { label: string; tone: StatusPillTone } {
  if (severity === 'high') return { label: '高危', tone: 'crimson' }
  if (severity === 'warn') return { label: '提醒', tone: 'amber' }
  return { label: '常规', tone: 'neutral' }
}

export function planeDisplayLabel(plane: string): string {
  if (plane === 'Plane A') return '主对话'
  if (plane === 'Plane B') return '群聊隔离'
  if (plane === 'Plane C') return '工作会话'
  if (plane === 'Daemon') return '后台服务'
  return plane || '主对话'
}

function planeTone(plane: string): StatusPillTone {
  if (plane === 'Plane A') return 'primary'
  if (plane === 'Plane B') return 'moss'
  return 'neutral'
}

function resultTone(result: string): StatusPillTone {
  if (result === 'denied') return 'crimson'
  if (result === 'slack_pending') return 'amber'
  return 'moss'
}

function buildDiagnosticPrompt(row: AuditRow, remainingSec: number | null): string {
  const sev = severityMeta(row.severity).label
  const resultText =
    row.result === 'slack_pending' && remainingSec !== null
      ? remainingSec > 0
        ? `Slack 待批（剩余 ${remainingSec}s）`
        : 'Slack 待批（窗口已到期）'
      : row.result_label

  const lines: string[] = [
    '请帮我排查以下 Moss 只读安全审计记录（已脱敏，不含任何密钥）：',
    `- 事件 ID：${row.id}`,
    `- 时间：${row.at}`,
    `- 来源场景：${planeDisplayLabel(row.plane)}`,
    `- 操作者：${row.actor.replace(/\s*主脑$/, '')}${row.actor_type ? `（${row.actor_type === '主脑' ? '主对话' : row.actor_type}）` : ''}`,
    `- 严重级 / 分类：${sev} / ${row.category_label}`,
    `- 动作：${row.action}`,
    `- 对象：${row.target}`,
    `- 结果：${resultText}`,
    `- 通道 / 槽位：${row.channel}${row.slot && row.slot !== '—' ? ` / ${row.slot}` : ''}`,
    `- 事件解读：${row.explanation || '无'}`,
  ]

  if (row.kv.length > 0) {
    lines.push('- 结构化上下文：')
    for (const pair of row.kv) {
      lines.push(`  - ${pair.k}：${pair.v}`)
    }
  }

  lines.push('请结合当前仓库与运行环境分析根因，并给出只读核查步骤与安全处置建议。')
  return lines.join('\n')
}

async function copyPlainText(text: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      // Fallback to execCommand copy below
    }
  }
  if (typeof document === 'undefined') return false
  const textarea = document.createElement('textarea')
  textarea.value = text
  textarea.setAttribute('readonly', '')
  textarea.style.position = 'fixed'
  textarea.style.opacity = '0'
  document.body.appendChild(textarea)
  textarea.select()
  let copied = false
  try {
    copied = document.execCommand('copy')
  } catch {
    copied = false
  } finally {
    document.body.removeChild(textarea)
  }
  return copied
}

/**
 * Strictly read-only Audit Detail slide-over sheet.
 * ZERO Web approval controls by architectural contract.
 */
export function AuditDetailSheet({
  row,
  open,
  onOpenChange,
  liveRemainingSec,
}: Readonly<AuditDetailSheetProps>) {
  const [rawExpanded, setRawExpanded] = useState(false)
  const [copiedPrompt, setCopiedPrompt] = useState(false)
  const [copiedJson, setCopiedJson] = useState(false)
  const promptTimerRef = useRef<number | null>(null)
  const jsonTimerRef = useRef<number | null>(null)
  const activeRowIdRef = useRef<string | null>(row?.id ?? null)
  activeRowIdRef.current = row?.id ?? null

  const clearCopyTimers = useCallback(() => {
    if (promptTimerRef.current !== null && typeof window !== 'undefined') {
      window.clearTimeout(promptTimerRef.current)
      promptTimerRef.current = null
    }
    if (jsonTimerRef.current !== null && typeof window !== 'undefined') {
      window.clearTimeout(jsonTimerRef.current)
      jsonTimerRef.current = null
    }
  }, [])

  useEffect(() => {
    clearCopyTimers()
    setRawExpanded(false)
    setCopiedPrompt(false)
    setCopiedJson(false)
    return clearCopyTimers
  }, [row?.id, open, clearCopyTimers])

  const formattedRaw = useMemo(() => {
    if (!row) return ''
    try {
      return JSON.stringify(row.raw ?? {}, null, 2)
    } catch {
      return '{}'
    }
  }, [row])

  const kvEntries = useMemo(() => {
    if (!row) return []
    const cleanActor = row.actor.replace(/\s*主脑$/, '')
    const cleanActorType = row.actor_type === '主脑' ? '主对话' : row.actor_type
    const base: { k: string; v: string; mono?: boolean }[] = [
      { k: '操作者', v: cleanActorType ? `${cleanActor}（${cleanActorType}）` : cleanActor },
      { k: '来源场景', v: planeDisplayLabel(row.plane) },
      { k: '动作', v: row.action },
      { k: '对象', v: row.target || '—', mono: true },
      {
        k: '通道 / 槽位',
        v: row.slot && row.slot !== '—' ? `${row.channel} · ${row.slot}` : row.channel || '—',
        mono: true,
      },
    ]

    const seen = new Set(base.map((item) => `${item.k}:${item.v}`))
    for (const pair of row.kv ?? []) {
      const sig = `${pair.k}:${pair.v}`
      if (!seen.has(sig)) {
        seen.add(sig)
        base.push({ k: pair.k, v: pair.v, mono: true })
      }
    }
    return base
  }, [row])

  if (!row) {
    return (
      <DetailSheet open={false} onOpenChange={onOpenChange} size="detail" title="">
        <div />
      </DetailSheet>
    )
  }

  const sev = severityMeta(row.severity)
  const effectiveRemaining =
    row.result === 'slack_pending'
      ? liveRemainingSec !== undefined
        ? liveRemainingSec
        : (row.step_up_remaining_sec ?? null)
      : null

  const resultLabelDisplay =
    row.result === 'slack_pending' && effectiveRemaining !== null
      ? effectiveRemaining > 0
        ? `Slack 待批 · ${effectiveRemaining}s`
        : 'Slack 待批 · 已超时'
      : row.result_label

  const handleCopyPrompt = async () => {
    const targetRowId = row.id
    const prompt = buildDiagnosticPrompt(row, effectiveRemaining)
    const ok = await copyPlainText(prompt)
    if (activeRowIdRef.current !== targetRowId) return
    if (ok) {
      setCopiedPrompt(true)
      notify.copied('排查提示', '可直接粘贴给 Agent 定位原因')
      if (promptTimerRef.current !== null) {
        window.clearTimeout(promptTimerRef.current)
      }
      promptTimerRef.current = window.setTimeout(() => {
        promptTimerRef.current = null
        setCopiedPrompt(false)
      }, 1800)
    } else {
      notify.error('复制失败', { description: '请检查浏览器剪贴板权限' })
    }
  }

  const handleCopyJson = async () => {
    const targetRowId = row.id
    const ok = await copyPlainText(formattedRaw)
    if (activeRowIdRef.current !== targetRowId) return
    if (ok) {
      setCopiedJson(true)
      notify.copied('脱敏原始 JSON', '来自 audit.jsonl 脱敏快照')
      if (jsonTimerRef.current !== null) {
        window.clearTimeout(jsonTimerRef.current)
      }
      jsonTimerRef.current = window.setTimeout(() => {
        jsonTimerRef.current = null
        setCopiedJson(false)
      }, 1800)
    } else {
      notify.error('复制失败', { description: '请检查浏览器剪贴板权限' })
    }
  }

  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="detail"
      eyebrow={
        <>
          <span className="font-mono tabular-nums">{row.at}</span>
          <span aria-hidden="true">·</span>
          <span className="font-mono">{row.id}</span>
          <StatusPill tone={planeTone(row.plane)} size="xs">
            {planeDisplayLabel(row.plane)}
          </StatusPill>
        </>
      }
      title={row.action}
      headerExtra={
        <button
          type="button"
          onClick={() => void handleCopyPrompt()}
          className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-medium text-foreground transition-colors hover:border-border-control hover:bg-surface-stage"
        >
          {copiedPrompt ? (
            <RiCheckLine className="size-3.5 text-moss" aria-hidden="true" />
          ) : (
            <RiFileCopyLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
          )}
          <span>{copiedPrompt ? '已复制' : '复制排查提示'}</span>
        </button>
      }
      badges={
        <>
          <StatusPill tone={sev.tone} size="sm">
            {sev.label}
          </StatusPill>
          <StatusPill tone="neutral" size="sm">
            {row.category_label}
          </StatusPill>
          <StatusPill
            tone={resultTone(row.result)}
            size="sm"
            dot={row.result === 'slack_pending'}
            pulse={row.result === 'slack_pending' && (effectiveRemaining === null || effectiveRemaining > 0)}
            mono={row.result === 'slack_pending' && effectiveRemaining !== null}
          >
            {resultLabelDisplay}
          </StatusPill>
        </>
      }
      footer={
        <>
          <button
            type="button"
            onClick={() => onOpenChange(false)}
            className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] border border-border bg-card px-3.5 text-xs font-semibold text-foreground transition-colors hover:border-border-control hover:bg-surface-stage"
          >
            关闭
          </button>
          <span className="inline-flex items-center gap-1.5 text-[11.5px] text-muted-foreground">
            <RiShieldCheckLine className="size-3.5 text-moss" aria-hidden="true" />
            <span>纯只读审计视图 · 所有审批仅在 Slack Owner 生效</span>
          </span>
        </>
      }
    >
      {/* Slack-only Read-Only Callout Banner when slack_pending */}
      {row.result === 'slack_pending' && (
        <section
          aria-label="Slack 审批只读提示"
          className="rounded-[var(--r-control)] border border-amber-border bg-amber-soft p-3.5 text-xs text-amber-ink"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="inline-flex items-center gap-1.5 font-semibold">
              <RiLockLine className="size-3.5 shrink-0" aria-hidden="true" />
              <span>等待 Slack Owner 批复（控制台只读追踪）</span>
            </div>
            {effectiveRemaining !== null && (
              <span className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-card/75 px-2 py-0.5 font-mono text-[11px] font-semibold tabular-nums">
                <RiTimeLine className="size-3" aria-hidden="true" />
                <span>{effectiveRemaining > 0 ? `剩余 ${effectiveRemaining}s` : '窗口已到期'}</span>
              </span>
            )}
          </div>
          <p className="mt-1.5 mb-0 leading-relaxed opacity-90">
            此高敏动作已推送至 Owner 的 Slack 审批卡片。Web 控制台按安全架构不注册任何审批写接口，请在 Slack 客户端完成复核。
          </p>
        </section>
      )}

      {/* Human-Readable Explanation Card */}
      <section
        aria-label="事件解读"
        className="rounded-[var(--r-control)] border border-border bg-card p-3.5 shadow-[var(--shadow-sm)]"
      >
        <div className="mb-1.5 flex items-center gap-1.5 text-xs font-semibold text-foreground">
          <RiInformationLine className="size-3.5 text-primary" aria-hidden="true" />
          <span>事件解读 · {row.plane}</span>
        </div>
        <p className="m-0 text-[13px] leading-relaxed text-muted-foreground">
          {row.explanation || '该条审计事件暂无额外自然语言解读，请展开下方脱敏 JSON 查看原始载荷。'}
        </p>
      </section>

      {/* Structured KeyValueList */}
      <section aria-label="结构化字段" className="space-y-2">
        <div className="flex items-center justify-between text-xs">
          <span className="font-semibold text-muted-foreground">概况与结构化字段</span>
          <span className="font-mono text-[11px] text-subtle tabular-nums">
            {kvEntries.length} 项
          </span>
        </div>
        <dl className="m-0 divide-y divide-border overflow-hidden rounded-[var(--r-control)] border border-border bg-card text-xs">
          {kvEntries.map((item) => (
            <div
              key={`${item.k}-${item.v}`}
              className="grid grid-cols-[108px_minmax(0,1fr)] gap-3 px-3.5 py-2.5"
            >
              <dt className="truncate text-muted-foreground">{item.k}</dt>
              <dd
                className={[
                  'm-0 break-all text-foreground',
                  item.mono ? 'font-mono text-[11.5px]' : 'font-medium',
                ].join(' ')}
              >
                {item.v}
              </dd>
            </div>
          ))}
        </dl>
      </section>

      {/* Collapsible Sanitized Raw audit.jsonl JSON */}
      <section aria-label="原始脱敏 JSON" className="space-y-2">
        <div className="overflow-hidden rounded-[var(--r-control)] border border-border bg-card">
          <div className="flex items-center justify-between gap-2 bg-surface-stage/60 px-3.5 py-2.5">
            <button
              type="button"
              aria-expanded={rawExpanded}
              onClick={() => setRawExpanded((prev) => !prev)}
              className="inline-flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 text-left text-xs font-semibold text-foreground transition-colors hover:text-primary-ink"
            >
              {rawExpanded ? (
                <RiArrowDownSLine className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              ) : (
                <RiArrowRightSLine className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              )}
              <span className="truncate">原始 audit.jsonl 记录（已脱敏）</span>
              <StatusPill tone="moss" size="xs" className="ml-1">
                零密钥
              </StatusPill>
            </button>
            {rawExpanded && (
              <button
                type="button"
                onClick={() => void handleCopyJson()}
                className="inline-flex h-6.5 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
              >
                {copiedJson ? (
                  <RiCheckLine className="size-3 text-moss" aria-hidden="true" />
                ) : (
                  <RiFileCopyLine className="size-3" aria-hidden="true" />
                )}
                <span>{copiedJson ? '已复制' : '复制 JSON'}</span>
              </button>
            )}
          </div>

          {rawExpanded && (
            <div className="border-t border-border bg-card-soft p-3">
              <pre className="scrollbar-slim m-0 max-h-72 overflow-x-auto rounded-[var(--r-micro)] border border-border bg-surface-stage/70 p-3 font-mono text-xs leading-relaxed text-foreground">
                <code>{formattedRaw}</code>
              </pre>
            </div>
          )}
        </div>
      </section>
    </DetailSheet>
  )
}
