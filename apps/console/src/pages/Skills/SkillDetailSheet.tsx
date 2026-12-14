import {
  RiAlertLine,
  RiArrowDownSLine,
  RiArrowUpCircleLine,
  RiArrowUpSLine,
  RiCheckLine,
  RiCodeSSlashLine,
  RiErrorWarningLine,
  RiExternalLinkLine,
  RiEyeLine,
  RiFileCopyLine,
  RiGitBranchLine,
  RiHistoryLine,
  RiLoader4Line,
  RiLockLine,
  RiRefreshLine,
  RiShieldCheckLine,
  RiShieldFlashLine,
  RiSlackLine,
  RiSparkling2Fill,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { DetailSheet, MarkdownView, StatusPill, type StatusPillTone } from '../../components/larry-ui'
import { api } from '../../lib/api'
import { notify } from '../../lib/notify'
import type { SkillDetailResponse, SkillItem } from '../../lib/types'

export interface SkillDetailSheetProps {
  skill: SkillItem | null
  open: boolean
  onOpenChange: (open: boolean) => void
  refreshKey?: number
}

function getTrackTone(track: string): StatusPillTone {
  if (track === 'global') return 'indigo'
  if (track === 'user') return 'primary'
  if (track === 'quarantine') return 'crimson'
  return 'neutral'
}

function getStatusTone(status: string): StatusPillTone {
  if (status === 'quarantine') return 'crimson'
  if (status === 'pending' || status === 'outdated') return 'amber'
  return 'moss'
}

function getLinterTone(linter: string): StatusPillTone {
  const lower = linter.toLowerCase()
  if (lower.includes('阻断') || lower.includes('error') || lower.includes('fail')) return 'crimson'
  if (
    lower.includes('oversized') ||
    lower.includes('warn') ||
    (lower.includes('告警') && !lower.startsWith('0'))
  ) {
    return 'amber'
  }
  return 'neutral'
}

function UnifiedDiffPreview({ diff }: Readonly<{ diff: string }>) {
  const lines = diff.replace(/\r\n/g, '\n').split('\n')

  return (
    <div className="scrollbar-slim max-h-64 overflow-auto rounded-[var(--r-control-sm)] border border-amber-border/70 bg-card font-mono text-[11.5px] leading-[1.6]">
      <div className="min-w-max py-1.5">
        {lines.map((line, idx) => {
          let lineClass = 'text-muted-foreground'
          if (line.startsWith('+++') || line.startsWith('---')) {
            lineClass = 'font-semibold text-foreground'
          } else if (line.startsWith('@@')) {
            lineClass = 'bg-indigo-soft text-indigo-ink'
          } else if (line.startsWith('+')) {
            lineClass = 'bg-moss-soft text-moss-ink'
          } else if (line.startsWith('-')) {
            lineClass = 'bg-crimson-soft text-crimson-ink'
          }

          return (
            <div key={idx} className={`px-3 whitespace-pre ${lineClass}`}>
              {line.length > 0 ? line : ' '}
            </div>
          )
        })}
      </div>
    </div>
  )
}

function splitSkillFrontmatter(raw: string): {
  meta: { key: string; value: string }[]
  body: string
} {
  const normalized = raw.replace(/\r\n/g, '\n')
  if (!normalized.startsWith('---\n')) {
    return { meta: [], body: normalized }
  }
  const endIdx = normalized.indexOf('\n---', 4)
  if (endIdx < 0) {
    return { meta: [], body: normalized }
  }
  const fmBlock = normalized.slice(4, endIdx)
  const restStart = normalized.indexOf('\n', endIdx + 4)
  const body = (restStart >= 0 ? normalized.slice(restStart + 1) : '').replace(/^\n+/, '')

  const meta: { key: string; value: string }[] = []
  for (const line of fmBlock.split('\n')) {
    if (!line.trim() || line.startsWith(' ') || line.startsWith('\t') || line.trim().startsWith('#')) {
      continue
    }
    const colon = line.indexOf(':')
    if (colon <= 0) continue
    const key = line.slice(0, colon).trim()
    const rawVal = line.slice(colon + 1).trim()
    if (
      !key ||
      key === 'description' ||
      !rawVal ||
      rawVal === '>' ||
      rawVal === '|' ||
      rawVal === '>-' ||
      rawVal === '|-'
    ) {
      continue
    }
    const cleanVal = rawVal.replace(/^["']|["']$/g, '').trim()
    if (cleanVal && cleanVal.length <= 80) {
      meta.push({ key, value: cleanVal })
    }
  }
  return { meta, body: body || normalized }
}

function getConsistencyTone(status?: string): StatusPillTone {
  if (status === 'version_drift') return 'crimson'
  if (status === 'update_available' || status === 'unpinned') return 'amber'
  return 'moss'
}

function getConsistencyLabel(status?: string): string {
  if (status === 'version_drift') return '版本不一致'
  if (status === 'update_available') return '有新版本'
  if (status === 'unpinned') return '缺 commit 指纹'
  return '版本一致'
}

export function SkillDetailSheet({
  skill,
  open,
  onOpenChange,
  refreshKey = 0,
}: Readonly<SkillDetailSheetProps>) {
  const [detail, setDetail] = useState<SkillDetailResponse | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [copiedPath, setCopiedPath] = useState(false)
  const [copiedMarkdown, setCopiedMarkdown] = useState(false)
  const [markdownExpanded, setMarkdownExpanded] = useState(true)
  const [markdownViewMode, setMarkdownViewMode] = useState<'preview' | 'source'>('preview')
  const [dispatchingUpgrade, setDispatchingUpgrade] = useState(false)
  const [retryNonce, setRetryNonce] = useState(0)
  const pathCopyTimerRef = useRef<number | null>(null)
  const mdCopyTimerRef = useRef<number | null>(null)

  const skillId = skill?.id ?? null

  useEffect(() => {
    return () => {
      if (pathCopyTimerRef.current !== null) window.clearTimeout(pathCopyTimerRef.current)
      if (mdCopyTimerRef.current !== null) window.clearTimeout(mdCopyTimerRef.current)
    }
  }, [])

  useEffect(() => {
    if (!open || !skillId) {
      setDetail(null)
      setError(null)
      setLoading(false)
      return
    }

    const controller = new AbortController()
    setLoading(true)
    setError(null)
    setDetail(null)

    api
      .getSkillDetail(skillId, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) {
          setDetail(res)
        }
      })
      .catch((err: unknown) => {
        if (controller.signal.aborted) return
        setError(err instanceof Error ? err.message : '加载技能详情失败')
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false)
        }
      })

    return () => controller.abort()
  }, [open, skillId, refreshKey, retryNonce])

  useEffect(() => {
    setCopiedPath(false)
    setCopiedMarkdown(false)
    setMarkdownExpanded(true)
    setMarkdownViewMode('preview')
  }, [skillId, open])

  const activeItem = detail?.item ?? skill

  const handleCopyPath = useCallback(async () => {
    const path = activeItem?.path
    if (!path) return
    try {
      await navigator.clipboard.writeText(path)
      setCopiedPath(true)
      notify.copied('技能路径', path)
      if (pathCopyTimerRef.current !== null) window.clearTimeout(pathCopyTimerRef.current)
      pathCopyTimerRef.current = window.setTimeout(() => {
        setCopiedPath(false)
        pathCopyTimerRef.current = null
      }, 1800)
    } catch {
      notify.error('复制技能路径失败', { description: '请检查剪贴板权限或手动选中路径复制' })
    }
  }, [activeItem?.path])

  const handleCopyMarkdown = useCallback(async () => {
    const body = detail?.body_markdown
    if (!body) return
    try {
      await navigator.clipboard.writeText(body)
      setCopiedMarkdown(true)
      notify.copied('SKILL.md 正文')
      if (mdCopyTimerRef.current !== null) window.clearTimeout(mdCopyTimerRef.current)
      mdCopyTimerRef.current = window.setTimeout(() => {
        setCopiedMarkdown(false)
        mdCopyTimerRef.current = null
      }, 1800)
    } catch {
      notify.error('复制正文失败', { description: '请检查剪贴板权限或手动选中正文复制' })
    }
  }, [detail?.body_markdown])

  const handleDispatchSingleUpgrade = useCallback(async () => {
    const name = activeItem?.name
    if (!name) return
    setDispatchingUpgrade(true)
    const pending = notify.loading(`正在派发 ${name} 升级指令…`, {
      id: `moss-skill-upgrade-${name}`,
    })
    try {
      const res = await api.dispatchSkillUpgrade([name])
      pending.settle.success(res.message || `已派发 ${name} 升级指令`, {
        description: `指令：${res.command}`,
      })
    } catch (err) {
      pending.settle.error('派发技能升级指令失败', {
        description: err instanceof Error ? err.message : '请确认 Moss 会话在线',
      })
    } finally {
      setDispatchingUpgrade(false)
    }
  }, [activeItem?.name])

  if (!activeItem) {
    return (
      <DetailSheet open={false} onOpenChange={onOpenChange} size="detail" title="">
        <div />
      </DetailSheet>
    )
  }

  const linterFindings = detail?.linter_findings ?? []
  const guardFindings = detail?.guard_findings ?? []
  const snapshots = detail?.snapshots ?? []
  const pendingProposal = detail?.pending_proposal
  const isQuarantined = activeItem.status === 'quarantine' || activeItem.guard === 'dangerous'
  const isCaution = !isQuarantined && activeItem.guard === 'caution'
  const isPending = activeItem.status === 'pending' || Boolean(pendingProposal)
  const markdownBody = detail?.body_markdown ?? ''
  const markdownLineCount = markdownBody ? markdownBody.split(/\r?\n/).length : 0
  const parsedMarkdown = useMemo(() => splitSkillFrontmatter(markdownBody), [markdownBody])
  const showProvenanceCard = Boolean(
    activeItem.source_repo ||
      activeItem.update_available ||
      activeItem.consistency_status ||
      activeItem.consistency_detail,
  )

  return (
    <DetailSheet
      open={open}
      onOpenChange={onOpenChange}
      size="detail"
      eyebrow={
        <>
          <span className="font-mono text-[11px] font-medium text-muted-foreground">
            {activeItem.id}
          </span>
          <span aria-hidden="true" className="text-border-control">
            ·
          </span>
          <span className="text-[11px] text-muted-foreground">{activeItem.target}</span>
        </>
      }
      title={<span className="font-mono">{activeItem.name}</span>}
      description={activeItem.description || '暂无能力说明（L0）'}
      badges={
        <>
          <StatusPill tone={getTrackTone(activeItem.track)} size="xs">
            {activeItem.track_label}
          </StatusPill>
          <StatusPill tone="neutral" size="xs" mono>
            {activeItem.version}
          </StatusPill>
          <StatusPill
            tone={getStatusTone(activeItem.status)}
            size="xs"
            dot={activeItem.status === 'pending' || activeItem.status === 'quarantine'}
            pulse={activeItem.status === 'pending'}
          >
            {activeItem.status_label}
          </StatusPill>
          <StatusPill
            tone={
              activeItem.guard === 'dangerous'
                ? 'crimson'
                : activeItem.guard === 'caution'
                  ? 'amber'
                  : 'moss'
            }
            size="xs"
          >
            skills_guard: {activeItem.guard_label}
          </StatusPill>
          {activeItem.consistency_status === 'version_drift' ? (
            <StatusPill tone="crimson" size="xs" dot>
              版本不一致
            </StatusPill>
          ) : activeItem.update_available ? (
            <StatusPill tone="amber" size="xs" dot>
              有新版本
            </StatusPill>
          ) : null}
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
            <RiSlackLine className="size-3.5 text-subtle" aria-hidden="true" />
            <span>只读检视 · 技能变更仅由 Owner 在 Slack 批复</span>
          </span>
        </>
      }
    >
      {/* Strictly Read-Only Slack Pending Proposal Callout + Unified Diff */}
      {isPending && (
        <section className="space-y-2.5 rounded-[var(--r-control)] border border-amber-border bg-amber-soft p-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-amber-ink">
              <RiSlackLine className="size-4 shrink-0" aria-hidden="true" />
              <span>Slack 待批提案（只读追踪）</span>
            </div>
            <StatusPill tone="amber" size="xs" dot pulse>
              {pendingProposal?.id ? `提案 ${pendingProposal.id}` : '等待 Slack Owner 批复'}
            </StatusPill>
          </div>

          <p className="m-0 text-xs leading-relaxed text-amber-ink">
            此提案已推送至 Slack 等待 Owner 批复，Web 控制台仅作只读追踪。
          </p>

          {pendingProposal?.summary && (
            <div className="rounded-[var(--r-micro)] border border-amber-border/60 bg-card/80 px-2.5 py-2 text-xs leading-relaxed text-foreground">
              {pendingProposal.summary}
            </div>
          )}

          {pendingProposal?.diff_preview && (
            <div className="space-y-1.5">
              <div className="text-[11px] font-semibold text-amber-ink">
                只读变更预览（Unified Diff）
              </div>
              <UnifiedDiffPreview diff={pendingProposal.diff_preview} />
            </div>
          )}
        </section>
      )}

      {/* Quarantine Alert */}
      {isQuarantined && (
        <section className="rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft p-3.5 text-xs text-crimson-ink">
          <div className="flex items-center gap-1.5 font-semibold">
            <RiLockLine className="size-4 shrink-0" aria-hidden="true" />
            <span>已隔离检疫 · 永不注入模型上下文</span>
          </div>
          <p className="mt-1 mb-0 leading-relaxed opacity-95">
            该技能命中安全守卫高危特征，已被移入 <code className="font-mono">.quarantine/</code>{' '}
            阻断加载，仅保留只读证据供离线核查。
          </p>
        </section>
      )}

      {/* Full File Path + One-Click Copy */}
      <section className="space-y-1.5">
        <div className="text-xs font-semibold text-muted-foreground">文件路径</div>
        <div className="flex items-start justify-between gap-2 rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)]">
          <code className="min-w-0 flex-1 font-mono text-[11.5px] leading-relaxed break-all text-foreground">
            {activeItem.path}
          </code>
          <button
            type="button"
            aria-label="复制技能文件路径"
            onClick={() => void handleCopyPath()}
            className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 text-[11px] font-medium text-foreground transition-colors hover:border-border-control hover:bg-card-soft"
          >
            {copiedPath ? (
              <>
                <RiCheckLine className="size-3.5 text-moss" aria-hidden="true" />
                <span>已复制</span>
              </>
            ) : (
              <>
                <RiFileCopyLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>复制</span>
              </>
            )}
          </button>
        </div>
      </section>

      {/* Metadata Summary Grid */}
      <section className="grid grid-cols-2 gap-2.5">
        <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)]">
          <div className="text-[11px] text-muted-foreground">作用域</div>
          <div className="mt-1 truncate text-xs font-semibold text-foreground">
            {activeItem.target}
          </div>
        </div>
        <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)]">
          <div className="text-[11px] text-muted-foreground">当前版本</div>
          <div className="mt-1 flex items-center gap-1.5 font-mono text-xs font-semibold text-foreground">
            <span>{activeItem.version}</span>
            {activeItem.latest_commit &&
              activeItem.installed_commit &&
              activeItem.latest_commit !== activeItem.installed_commit && (
                <span className="rounded bg-amber-soft px-1.5 py-0.5 text-[10px] font-medium text-amber-ink">
                  → @{activeItem.latest_commit}
                </span>
              )}
          </div>
        </div>
        <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)]">
          <div className="text-[11px] text-muted-foreground">Linter 体检</div>
          <div className="mt-1">
            <StatusPill tone={getLinterTone(activeItem.linter)} size="xs">
              {activeItem.linter}
            </StatusPill>
          </div>
        </div>
        <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)]">
          <div className="text-[11px] text-muted-foreground">更新 / 快照</div>
          <div className="mt-1 font-mono text-xs font-semibold text-foreground tabular-nums">
            {activeItem.updated_label} · {activeItem.snapshot_count} 快照
          </div>
        </div>
      </section>

      {/* Third-Party Source Provenance & Version Consistency */}
      {showProvenanceCard && (
        <section
          data-slot="skill-provenance-card"
          className={[
            'space-y-2 rounded-[var(--r-control)] border p-3.5',
            activeItem.consistency_status === 'version_drift'
              ? 'border-crimson-border bg-crimson-soft/60'
              : activeItem.update_available || activeItem.consistency_status === 'unpinned'
                ? 'border-amber-border bg-amber-soft/60'
                : 'border-border bg-card',
          ].join(' ')}
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
              {activeItem.update_available ? (
                <RiArrowUpCircleLine className="size-4 shrink-0 text-amber" aria-hidden="true" />
              ) : (
                <RiGitBranchLine className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              )}
              <span>来源追踪与版本一致性</span>
            </div>
            {activeItem.consistency_status && (
              <StatusPill tone={getConsistencyTone(activeItem.consistency_status)} size="xs">
                {getConsistencyLabel(activeItem.consistency_status)}
              </StatusPill>
            )}
          </div>

          {(activeItem.source_repo || activeItem.installed_commit || activeItem.latest_commit) && (
            <div className="flex flex-wrap items-center gap-2 text-[11.5px]">
              {activeItem.source_repo &&
                (activeItem.source_url ? (
                  <a
                    href={activeItem.source_url}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 py-0.5 font-mono text-foreground transition-colors hover:border-primary-border hover:text-primary-ink"
                  >
                    <span>{activeItem.source_repo}</span>
                    <RiExternalLinkLine className="size-3 text-subtle" aria-hidden="true" />
                  </a>
                ) : (
                  <span className="inline-flex items-center rounded-[var(--r-micro)] border border-border bg-card px-2 py-0.5 font-mono text-foreground">
                    {activeItem.source_repo}
                  </span>
                ))}
              {activeItem.installed_commit && (
                <span className="rounded-[var(--r-micro)] border border-border bg-card px-2 py-0.5 font-mono text-muted-foreground">
                  本地 @{activeItem.installed_commit}
                </span>
              )}
              {activeItem.latest_commit && (
                <span
                  className={[
                    'rounded-[var(--r-micro)] border px-2 py-0.5 font-mono',
                    activeItem.update_available
                      ? 'border-amber-border bg-amber-soft font-semibold text-amber-ink'
                      : 'border-border bg-card text-moss-ink',
                  ].join(' ')}
                >
                  上游 @{activeItem.latest_commit}
                </span>
              )}
            </div>
          )}

          {activeItem.consistency_detail && (
            <p className="m-0 text-xs leading-relaxed text-muted-foreground">
              {activeItem.consistency_detail}
            </p>
          )}

          {(activeItem.update_available || activeItem.consistency_status === 'version_drift') && (
            <div className="pt-1">
              <button
                type="button"
                data-slot="detail-dispatch-skill-upgrade-btn"
                disabled={dispatchingUpgrade}
                onClick={() => void handleDispatchSingleUpgrade()}
                className="inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3 text-xs font-semibold text-primary-foreground shadow-xs transition-colors hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-55"
              >
                {dispatchingUpgrade ? (
                  <RiLoader4Line className="size-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <RiSparkling2Fill className="size-3.5 shrink-0" aria-hidden="true" />
                )}
                <span>
                  {dispatchingUpgrade
                    ? '正在派发升级指令…'
                    : `一键派发 %skills-upgrade ${activeItem.name}`}
                </span>
              </button>
            </div>
          )}
        </section>
      )}

      {/* Loading / Error State for Deep Detail Payload */}
      {loading ? (
        <div className="space-y-3" aria-busy="true" aria-label="正在加载技能详细内容">
          <div className="larry-shimmer h-20 rounded-[var(--r-control)]" />
          <div className="larry-shimmer h-44 rounded-[var(--r-control)]" />
          <div className="larry-shimmer h-16 rounded-[var(--r-control)]" />
        </div>
      ) : error ? (
        <div className="rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft p-4 text-xs text-crimson-ink">
          <div className="font-semibold">读取技能详情失败</div>
          <p className="mt-1 mb-0 opacity-90">{error}</p>
          <button
            type="button"
            onClick={() => setRetryNonce((n) => n + 1)}
            className="mt-3 inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-micro)] border border-crimson-border bg-card px-2.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试加载</span>
          </button>
        </div>
      ) : (
        <>
          {/* Linter & Security Guard Findings Card */}
          <section className="space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="font-semibold text-muted-foreground">Linter 与安全守卫报告</span>
              <span className="font-mono text-[11px] text-subtle tabular-nums">
                {linterFindings.length} 项体检 · {guardFindings.length} 项安全命中
              </span>
            </div>

            <div className="space-y-2.5 rounded-[var(--r-control)] border border-border bg-card p-3.5">
              {linterFindings.length === 0 && guardFindings.length === 0 ? (
                isQuarantined ? (
                  <div className="flex items-center gap-2 text-xs text-crimson-ink">
                    <RiShieldFlashLine className="size-4 shrink-0 text-crimson" aria-hidden="true" />
                    <span>
                      skills_guard 已标记为 {activeItem.guard_label} 并阻断加载，当前无额外明细条目。
                    </span>
                  </div>
                ) : getLinterTone(activeItem.linter) !== 'neutral' ? (
                  <div className="flex items-center gap-2 text-xs text-amber-ink">
                    <RiAlertLine className="size-4 shrink-0 text-amber" aria-hidden="true" />
                    <span>
                      Linter 体检状态为「{activeItem.linter}」，skills_guard 安全扫描通过。
                    </span>
                  </div>
                ) : (
                  <div className="flex items-center gap-2 text-xs text-moss-ink">
                    <RiShieldCheckLine className="size-4 shrink-0 text-moss" aria-hidden="true" />
                    <span>Linter 语法体检与 skills_guard 安全扫描全部通过，未发现异常条目。</span>
                  </div>
                )
              ) : (
                <>
                  {guardFindings.length > 0 && (
                    <div className="space-y-1.5">
                      <div
                        className={[
                          'inline-flex items-center gap-1.5 text-xs font-semibold',
                          isCaution ? 'text-amber-ink' : 'text-crimson-ink',
                        ].join(' ')}
                      >
                        {isCaution ? (
                          <RiAlertLine className="size-3.5 shrink-0" aria-hidden="true" />
                        ) : (
                          <RiShieldFlashLine className="size-3.5 shrink-0" aria-hidden="true" />
                        )}
                        <span>
                          {isCaution
                            ? '高权限与边界提示（skills_guard）'
                            : '高危安全守卫命中（skills_guard）'}
                        </span>
                      </div>
                      <ul className="m-0 space-y-1.5 pl-0">
                        {guardFindings.map((finding, idx) => (
                          <li
                            key={`guard-${idx}`}
                            className={[
                              'flex items-start gap-2 rounded-[var(--r-micro)] border px-2.5 py-2 text-xs leading-relaxed',
                              isCaution
                                ? 'border-amber-border bg-amber-soft text-amber-ink'
                                : 'border-crimson-border bg-crimson-soft text-crimson-ink',
                            ].join(' ')}
                          >
                            {isCaution ? (
                              <RiAlertLine
                                className="mt-0.5 size-3.5 shrink-0"
                                aria-hidden="true"
                              />
                            ) : (
                              <RiErrorWarningLine
                                className="mt-0.5 size-3.5 shrink-0"
                                aria-hidden="true"
                              />
                            )}
                            <span className="min-w-0 break-words">{finding}</span>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}

                  {linterFindings.length > 0 && (
                    <div className="space-y-1.5">
                      <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-amber-ink">
                        <RiAlertLine className="size-3.5 shrink-0" aria-hidden="true" />
                        <span>Linter 体检提示</span>
                      </div>
                      <ul className="m-0 space-y-1.5 pl-0">
                        {linterFindings.map((finding, idx) => (
                          <li
                            key={`lint-${idx}`}
                            className="flex items-start gap-2 rounded-[var(--r-micro)] border border-amber-border bg-amber-soft px-2.5 py-2 text-xs leading-relaxed text-amber-ink"
                          >
                            <RiAlertLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                            <span className="min-w-0 break-words">{finding}</span>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                </>
              )}
            </div>
          </section>

          {/* Collapsible L1 SKILL.md Markdown Viewer (Rendered Preview + Raw Source Toggle) */}
          <section className="space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-muted-foreground">
                {markdownViewMode === 'preview' ? (
                  <RiEyeLine className="size-3.5 text-subtle" aria-hidden="true" />
                ) : (
                  <RiCodeSSlashLine className="size-3.5 text-subtle" aria-hidden="true" />
                )}
                <span>L1 技能正文（SKILL.md）</span>
                {markdownLineCount > 0 && (
                  <span className="rounded-full bg-muted px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground tabular-nums">
                    {markdownLineCount} 行
                  </span>
                )}
              </div>

              <div className="flex items-center gap-1.5">
                {markdownBody && markdownExpanded && (
                  <div
                    role="group"
                    aria-label="SKILL.md 视图切换"
                    data-slot="skill-md-mode-switch"
                    className="inline-flex items-center rounded-[var(--r-micro)] border border-border bg-surface-stage p-0.5"
                  >
                    <button
                      type="button"
                      aria-pressed={markdownViewMode === 'preview'}
                      onClick={() => setMarkdownViewMode('preview')}
                      className={[
                        'inline-flex h-5.5 cursor-pointer items-center gap-1 rounded-[4px] px-2 text-[11px] font-semibold transition-colors',
                        markdownViewMode === 'preview'
                          ? 'bg-primary text-primary-foreground shadow-xs'
                          : 'text-muted-foreground hover:text-foreground',
                      ].join(' ')}
                    >
                      <RiEyeLine className="size-3" aria-hidden="true" />
                      <span>预览</span>
                    </button>
                    <button
                      type="button"
                      aria-pressed={markdownViewMode === 'source'}
                      onClick={() => setMarkdownViewMode('source')}
                      className={[
                        'inline-flex h-5.5 cursor-pointer items-center gap-1 rounded-[4px] px-2 text-[11px] font-semibold transition-colors',
                        markdownViewMode === 'source'
                          ? 'bg-primary text-primary-foreground shadow-xs'
                          : 'text-muted-foreground hover:text-foreground',
                      ].join(' ')}
                    >
                      <RiCodeSSlashLine className="size-3" aria-hidden="true" />
                      <span>源码</span>
                    </button>
                  </div>
                )}

                {markdownBody && (
                  <button
                    type="button"
                    aria-label="复制 SKILL.md 正文"
                    onClick={() => void handleCopyMarkdown()}
                    className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
                  >
                    {copiedMarkdown ? (
                      <>
                        <RiCheckLine className="size-3 text-moss" aria-hidden="true" />
                        <span>已复制</span>
                      </>
                    ) : (
                      <>
                        <RiFileCopyLine className="size-3" aria-hidden="true" />
                        <span>复制正文</span>
                      </>
                    )}
                  </button>
                )}

                <button
                  type="button"
                  aria-expanded={markdownExpanded}
                  onClick={() => setMarkdownExpanded((v) => !v)}
                  className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
                >
                  <span>{markdownExpanded ? '收起' : '展开'}</span>
                  {markdownExpanded ? (
                    <RiArrowUpSLine className="size-3.5" aria-hidden="true" />
                  ) : (
                    <RiArrowDownSLine className="size-3.5" aria-hidden="true" />
                  )}
                </button>
              </div>
            </div>

            {markdownExpanded && (
              <div
                data-slot="skill-md-viewer"
                className="overflow-hidden rounded-[var(--r-control)] border border-border bg-card"
              >
                {markdownBody ? (
                  markdownViewMode === 'preview' ? (
                    <div className="scrollbar-slim max-h-[460px] overflow-auto p-4">
                      {parsedMarkdown.meta.length > 0 && (
                        <div className="mb-3 flex flex-wrap gap-1.5 border-b border-border/70 pb-3">
                          {parsedMarkdown.meta.map((entry) => (
                            <span
                              key={entry.key}
                              className="inline-flex items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2 py-0.5 text-[11px]"
                            >
                              <span className="font-mono text-subtle">{entry.key}:</span>
                              <span className="font-mono font-medium text-foreground">
                                {entry.value}
                              </span>
                            </span>
                          ))}
                        </div>
                      )}
                      <MarkdownView content={parsedMarkdown.body} />
                    </div>
                  ) : (
                    <pre className="scrollbar-slim m-0 max-h-[460px] overflow-auto bg-surface-stage/75 p-3.5 font-mono text-[12px] leading-relaxed whitespace-pre-wrap break-words text-foreground">
                      {markdownBody}
                    </pre>
                  )
                ) : (
                  <div className="px-3.5 py-4 text-xs text-subtle">
                    暂无可展示的 SKILL.md 正文内容
                  </div>
                )}
              </div>
            )}
          </section>

          {/* Snapshots Timeline (Read-Only Version History) */}
          <section className="space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="inline-flex items-center gap-1.5 font-semibold text-muted-foreground">
                <RiHistoryLine className="size-3.5 text-subtle" aria-hidden="true" />
                <span>快照历史（只读）</span>
              </span>
              <span className="font-mono text-[11px] text-subtle tabular-nums">
                {snapshots.length} 个存档
              </span>
            </div>

            <div className="rounded-[var(--r-control)] border border-border bg-card p-3.5">
              {snapshots.length === 0 ? (
                <div className="text-xs leading-relaxed text-subtle">
                  暂无历史快照。技能经 Slack Owner 批复更新后，旧版本会自动只读归档至{' '}
                  <code className="font-mono">.snapshots/</code>。
                </div>
              ) : (
                <ol className="relative m-0 space-y-3 border-l border-border pl-4">
                  {snapshots.map((snap, idx) => (
                    <li key={snap.id} className="relative list-none">
                      <span
                        aria-hidden="true"
                        className={[
                          'absolute -left-[21px] top-1.5 size-2.5 rounded-full border-2 border-card',
                          idx === 0 ? 'bg-primary' : 'bg-border-control',
                        ].join(' ')}
                      />
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="font-mono text-xs font-semibold text-foreground">
                          {snap.id}
                        </span>
                        <span className="font-mono text-[11px] text-muted-foreground tabular-nums">
                          {snap.created_at}
                        </span>
                      </div>
                    </li>
                  ))}
                </ol>
              )}
            </div>
          </section>
        </>
      )}
    </DetailSheet>
  )
}
