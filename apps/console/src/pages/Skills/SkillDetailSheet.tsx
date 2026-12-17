import {
  RiAlertLine,
  RiArrowUpCircleLine,
  RiCheckLine,
  RiCodeSSlashLine,
  RiErrorWarningLine,
  RiExternalLinkLine,
  RiEyeLine,
  RiFileCopyLine,
  RiFileTextLine,
  RiGitBranchLine,
  RiHistoryLine,
  RiLoader4Line,
  RiLockLine,
  RiRefreshLine,
  RiRestartLine,
  RiShieldCheckLine,
  RiShieldFlashLine,
  RiSlackLine,
  RiSparkling2Fill,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useNetworkFreeze } from '../../components/NetworkContext'
import {
  AdaptiveTabSwitch,
  DetailSheet,
  MarkdownView,
  MossTooltip,
  PopConfirm,
  StatusPill,
  type AdaptiveTabItem,
  type StatusPillTone,
} from '../../components/larry-ui'
import { api } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { isNetworkFrozenError } from '../../lib/networkState'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { notify } from '../../lib/notify'
import type { SkillDetailResponse, SkillItem } from '../../lib/types'

export interface SkillDetailSheetProps {
  skill: SkillItem | null
  open: boolean
  onOpenChange: (open: boolean) => void
  onOverrideReset?: () => void
  refreshKey?: number
}

type SkillDetailTab = 'overview' | 'markdown' | 'snapshots'
type MarkdownViewMode = 'preview' | 'source'

const MARKDOWN_MODE_TABS: readonly AdaptiveTabItem<MarkdownViewMode>[] = [
  { value: 'preview', label: '预览', icon: RiEyeLine },
  { value: 'source', label: '源码', icon: RiCodeSSlashLine },
]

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
  return 'moss'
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

function UnifiedDiffPreview({ diff }: Readonly<{ diff: string }>) {
  const lines = diff.replace(/\r\n/g, '\n').split('\n')

  return (
    <div className="scrollbar-slim max-h-64 overflow-auto overscroll-contain rounded-[var(--r-control-sm)] border border-amber-border/70 bg-card font-mono text-[11.5px] leading-[1.6]">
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

export function SkillDetailSheet({
  skill,
  open,
  onOpenChange,
  onOverrideReset,
  refreshKey = 0,
}: Readonly<SkillDetailSheetProps>) {
  const [detail, setDetail] = useState<SkillDetailResponse | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [activeTab, setActiveTab] = useState<SkillDetailTab>('overview')
  const [copiedPath, setCopiedPath] = useState(false)
  const [copiedMarkdown, setCopiedMarkdown] = useState(false)
  const [copiedSnapId, setCopiedSnapId] = useState<string | null>(null)
  const [markdownViewMode, setMarkdownViewMode] = useState<MarkdownViewMode>('preview')
  const [dispatchingUpgrade, setDispatchingUpgrade] = useState(false)
  const [resettingOverride, setResettingOverride] = useState(false)
  const [retryNonce, setRetryNonce] = useState(0)

  const pathCopyTimerRef = useRef<number | null>(null)
  const mdCopyTimerRef = useRef<number | null>(null)
  const snapCopyTimerRef = useRef<number | null>(null)

  const skillId = skill?.id ?? null

  useEffect(() => {
    return () => {
      if (pathCopyTimerRef.current !== null) window.clearTimeout(pathCopyTimerRef.current)
      if (mdCopyTimerRef.current !== null) window.clearTimeout(mdCopyTimerRef.current)
      if (snapCopyTimerRef.current !== null) window.clearTimeout(snapCopyTimerRef.current)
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
    setActiveTab('overview')
    setCopiedPath(false)
    setCopiedMarkdown(false)
    setCopiedSnapId(null)
    setMarkdownViewMode('preview')
  }, [skillId, open])

  const activeItem = detail?.item ?? skill

  const handleCopyPath = useCallback(async () => {
    const path = activeItem?.path
    if (!path) return
    const ok = await copyWithToast(path, '技能路径', {
      detail: path,
      errorTitle: '复制技能路径失败',
      errorDescription: '请检查剪贴板权限或手动选中路径复制',
    })
    if (!ok) return
    setCopiedPath(true)
    if (pathCopyTimerRef.current !== null) window.clearTimeout(pathCopyTimerRef.current)
    pathCopyTimerRef.current = window.setTimeout(() => {
      setCopiedPath(false)
      pathCopyTimerRef.current = null
    }, 1800)
  }, [activeItem?.path])

  const handleCopyMarkdown = useCallback(async () => {
    const body = detail?.body_markdown
    if (!body) return
    const ok = await copyWithToast(body, 'SKILL.md 正文', {
      errorTitle: '复制正文失败',
      errorDescription: '请检查剪贴板权限或手动选中正文复制',
    })
    if (!ok) return
    setCopiedMarkdown(true)
    if (mdCopyTimerRef.current !== null) window.clearTimeout(mdCopyTimerRef.current)
    mdCopyTimerRef.current = window.setTimeout(() => {
      setCopiedMarkdown(false)
      mdCopyTimerRef.current = null
    }, 1800)
  }, [detail?.body_markdown])

  const handleCopySnapshotId = useCallback(async (snapId: string) => {
    const ok = await copyWithToast(snapId, '快照 ID', {
      detail: snapId,
      errorTitle: '复制快照 ID 失败',
      errorDescription: '请检查剪贴板权限',
    })
    if (!ok) return
    setCopiedSnapId(snapId)
    if (snapCopyTimerRef.current !== null) window.clearTimeout(snapCopyTimerRef.current)
    snapCopyTimerRef.current = window.setTimeout(() => {
      setCopiedSnapId((curr) => (curr === snapId ? null : curr))
      snapCopyTimerRef.current = null
    }, 1800)
  }, [])

  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const skillUpgradeCooldown = useActionCooldown(
    `skills:single-upgrade:${activeItem?.name ?? 'none'}`,
    60,
  )

  const handleDispatchSingleUpgrade = useCallback(async () => {
    const name = activeItem?.name
    if (!name) return
    if (!guardAction(`升级技能 ${name}`)) return
    setDispatchingUpgrade(true)
    const pending = notify.loading(`正在派发 ${name} 升级指令…`, {
      id: `moss-skill-upgrade-${name}`,
    })
    try {
      const res = await api.dispatchSkillUpgrade([name])
      skillUpgradeCooldown.trigger()
      pending.settle.success(res.message || `已派发 ${name} 升级指令`, {
        description: `指令：${res.command}`,
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error('派发技能升级指令失败', {
        description: err instanceof Error ? err.message : '请确认 Moss 会话在线',
      })
      throw err
    } finally {
      setDispatchingUpgrade(false)
    }
  }, [activeItem?.name, guardAction, skillUpgradeCooldown])

  const handleResetBuiltinOverride = useCallback(async () => {
    const name = activeItem?.name
    if (!name || resettingOverride) return
    if (!guardAction(`恢复 ${name} 默认规则`)) return
    setResettingOverride(true)
    const pending = notify.loading(`正在恢复 ${name} 官方默认规则…`, {
      id: `moss-skill-override-reset-${name}`,
    })
    try {
      const res = await api.resetBuiltinSkillOverride(name)
      pending.settle.success(
        res.reset ? `已恢复 ${name} 官方默认` : `${name} 当前已是官方默认`,
        {
          description: res.reset
            ? 'L1 热叠加覆写层已移除（历史快照已留档），内置底座立即生效'
            : undefined,
        },
      )
      setRetryNonce((n) => n + 1)
      onOverrideReset?.()
    } catch (err) {
      if (isNetworkFrozenError(err)) {
        pending.dismiss()
        return
      }
      pending.settle.error(`恢复 ${name} 官方默认失败`, {
        description: err instanceof Error ? err.message : '请确认守护进程在线后重试',
      })
      throw err
    } finally {
      setResettingOverride(false)
    }
  }, [activeItem?.name, guardAction, onOverrideReset, resettingOverride])

  const markdownBody = detail?.body_markdown ?? ''
  const parsedMarkdown = useMemo(() => splitSkillFrontmatter(markdownBody), [markdownBody])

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
  const overrideActive = Boolean(
    detail?.item?.override_active ?? detail?.override_active ?? activeItem.override_active,
  )
  const overrideContent =
    detail?.item?.override_content ?? detail?.override_content ?? activeItem.override_content ?? null
  const overrideUpdatedAt =
    detail?.item?.override_updated_at ??
    detail?.override_updated_at ??
    activeItem.override_updated_at ??
    null
  const isQuarantined = activeItem.status === 'quarantine' || activeItem.guard === 'dangerous'
  const isCaution = !isQuarantined && activeItem.guard === 'caution'
  const isPending = activeItem.status === 'pending' || Boolean(pendingProposal)
  const needsUpgrade = Boolean(
    activeItem.update_available || activeItem.consistency_status === 'version_drift',
  )
  const markdownLineCount = markdownBody ? markdownBody.split(/\r?\n/).length : 0
  const findingsCount = linterFindings.length + guardFindings.length
  const snapshotTotal = Math.max(activeItem.snapshot_count, snapshots.length)

  const guardTone: StatusPillTone =
    activeItem.guard === 'dangerous'
      ? 'crimson'
      : activeItem.guard === 'caution'
        ? 'amber'
        : 'moss'

  const tabItems: readonly AdaptiveTabItem<SkillDetailTab>[] = [
    {
      value: 'overview',
      label: '概览与安全',
      icon: RiShieldCheckLine,
      count: findingsCount > 0 ? findingsCount : undefined,
    },
    {
      value: 'markdown',
      label: 'SKILL.md',
      icon: RiFileTextLine,
      count: markdownLineCount > 0 ? `${markdownLineCount}行` : undefined,
    },
    {
      value: 'snapshots',
      label: '版本快照',
      icon: RiHistoryLine,
      count: snapshotTotal,
    },
  ]

  const versionChipText =
    activeItem.installed_commit &&
    activeItem.latest_commit &&
    activeItem.installed_commit !== activeItem.latest_commit
      ? `${activeItem.version} · @${activeItem.installed_commit} → @${activeItem.latest_commit}`
      : activeItem.installed_commit
        ? `${activeItem.version} · @${activeItem.installed_commit}`
        : activeItem.version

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
          {overrideActive && (
            <StatusPill tone="primary" size="xs">
              已覆写
            </StatusPill>
          )}
        </>
      }
      title={<span className="font-mono">{activeItem.name}</span>}
      description={activeItem.description || '暂无能力说明（L0）'}
      headerExtra={
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            aria-label="复制技能路径"
            onClick={() => void handleCopyPath()}
            className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card-soft px-2.5 text-xs font-medium text-foreground transition-colors hover:border-border-control hover:bg-surface-stage"
          >
            {copiedPath ? (
              <RiCheckLine className="size-3.5 text-moss" aria-hidden="true" />
            ) : (
              <RiFileCopyLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
            )}
            <span className="hidden sm:inline">{copiedPath ? '已复制' : '复制路径'}</span>
          </button>

          {!isQuarantined && (
            <PopConfirm
              mask
              side="bottom"
              align="end"
              title={`派发 %skills-upgrade ${activeItem.name}？`}
              description={
                needsUpgrade
                  ? `检测到该技能存在更新或版本漂移，将通知 Agent 对比差异并执行安全单源升级。`
                  : `按需通知 Agent 核查并刷新 ${activeItem.name} 的上游版本与单源一致性。`
              }
              confirmLabel="派发升级"
              confirmingLabel="派发中…"
              onConfirm={handleDispatchSingleUpgrade}
              trigger={
                <MossTooltip content={isFrozen ? freezeTooltip : ''} disabled={!isFrozen}>
                  <span className="inline-flex">
                    <button
                      type="button"
                      aria-label="派发升级"
                      data-slot="detail-dispatch-skill-upgrade-btn"
                      disabled={dispatchingUpgrade || skillUpgradeCooldown.active || isFrozen}
                      className={[
                        'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-55',
                        needsUpgrade
                          ? 'border-primary bg-primary text-primary-foreground shadow-xs hover:bg-primary-hover'
                          : 'border-border bg-card text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                      ].join(' ')}
                    >
                      {dispatchingUpgrade ? (
                        <RiLoader4Line className="size-3.5 animate-spin" aria-hidden="true" />
                      ) : (
                        <RiSparkling2Fill className="size-3.5 shrink-0" aria-hidden="true" />
                      )}
                      <span className="hidden sm:inline font-mono tabular-nums">
                        {dispatchingUpgrade
                          ? '派发中…'
                          : skillUpgradeCooldown.active
                            ? `已派发 ${skillUpgradeCooldown.remainingSec}s`
                            : '派发升级'}
                      </span>
                    </button>
                  </span>
                </MossTooltip>
              }
            />
          )}
        </div>
      }
      badges={
        <>
          <StatusPill tone={getTrackTone(activeItem.track)} size="xs">
            {activeItem.track_label}
          </StatusPill>
          <StatusPill tone={guardTone} size="xs">
            {activeItem.guard === 'safe' ? (
              <RiShieldCheckLine className="size-3 shrink-0" aria-hidden="true" />
            ) : (
              <RiShieldFlashLine className="size-3 shrink-0" aria-hidden="true" />
            )}
            <span>Guard · {activeItem.guard_label}</span>
          </StatusPill>
          <StatusPill tone={getLinterTone(activeItem.linter)} size="xs">
            <span>Linter · {activeItem.linter}</span>
          </StatusPill>
          <StatusPill tone={needsUpgrade ? 'amber' : 'neutral'} size="xs" mono>
            {versionChipText}
          </StatusPill>
          <StatusPill tone="neutral" size="xs" mono>
            <RiHistoryLine className="size-3 shrink-0" aria-hidden="true" />
            <span>{snapshotTotal} 快照</span>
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
            <RiSlackLine className="size-3.5 text-subtle" aria-hidden="true" />
            <span>只读检视 · 技能变更仅由 Owner 在 Slack 批复</span>
          </span>
        </>
      }
    >
      {/* Internal Tab Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <AdaptiveTabSwitch
          size="sm"
          variant="segmented"
          collapseStrategy="never"
          label="技能详情标签页"
          items={tabItems}
          value={activeTab}
          onChange={setActiveTab}
          className="w-fit"
        />
        <span className="font-mono text-[11px] text-subtle tabular-nums">
          更新于 {activeItem.updated_label}
        </span>
      </div>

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
      ) : activeTab === 'overview' ? (
        <div className="space-y-4">
          {/* Pending Slack Proposal Diff */}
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

              {pendingProposal?.summary && (
                <div className="rounded-[var(--r-micro)] border border-amber-border/60 bg-card/85 px-2.5 py-2 text-xs leading-relaxed text-foreground">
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

          {/* L1 Hot-Overlay Override Section (Built-In Skills) */}
          {overrideActive && (
            <section
              data-slot="skill-override-section"
              className="space-y-2.5 rounded-[var(--r-control)] border border-primary-border bg-primary-soft/55 p-3.5"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="inline-flex min-w-0 items-center gap-1.5 text-xs font-semibold text-primary-ink">
                  <RiSparkling2Fill className="size-4 shrink-0" aria-hidden="true" />
                  <span>热叠加规则（L1 覆写 · 优先于底座）</span>
                </div>
                <div className="flex items-center gap-2">
                  {overrideUpdatedAt && (
                    <span className="font-mono text-[10.5px] text-muted-foreground tabular-nums">
                      {overrideUpdatedAt.replace('T', ' ').slice(0, 16)}
                    </span>
                  )}
                  <PopConfirm
                    side="bottom"
                    align="end"
                    destructive
                    mask
                    title={`恢复 ${activeItem.name} 官方默认？`}
                    description="将移除本地 L1 热叠加覆写文件并自动保留备份快照，内置底座规则会立即恢复生效。"
                    confirmLabel="确认恢复"
                    confirmingLabel="恢复中…"
                    onConfirm={handleResetBuiltinOverride}
                    trigger={
                      <button
                        type="button"
                        data-slot="skill-override-reset-btn"
                        disabled={resettingOverride}
                        className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-primary-border bg-card px-2.5 text-[11px] font-semibold text-primary-ink transition-colors hover:border-crimson-border hover:bg-crimson-soft hover:text-crimson-ink disabled:cursor-not-allowed disabled:opacity-55"
                      >
                        <RiRestartLine className="size-3.5 shrink-0" aria-hidden="true" />
                        <span>{resettingOverride ? '恢复中…' : '恢复官方默认'}</span>
                      </button>
                    }
                  />
                </div>
              </div>

              {overrideContent && overrideContent.trim().length > 0 ? (
                <div className="max-h-72 overflow-y-auto overscroll-contain rounded-[var(--r-control-sm)] border border-primary-border/60 bg-card px-3.5 py-2.5">
                  <MarkdownView content={overrideContent} />
                </div>
              ) : (
                <p className="m-0 text-xs text-muted-foreground">
                  已启用本地热叠加覆写层，发版更新内置底座时不会覆盖该覆写规则。
                </p>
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
                命中高危特征，已移入 <code className="font-mono">.quarantine/</code> 阻断加载。
              </p>
            </section>
          )}

          {/* Provenance & Consistency Visual Cards */}
          <section data-slot="skill-provenance-card" className="space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="font-semibold text-muted-foreground">来源与版本一致性</span>
              <StatusPill tone={getStatusTone(activeItem.status)} size="xs" dot={isPending || isQuarantined}>
                {activeItem.status_label}
              </StatusPill>
            </div>

            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)]">
                <div className="text-[11px] text-muted-foreground">作用域 / 轨道</div>
                <div className="mt-1 flex items-center justify-between gap-2">
                  <span className="truncate text-xs font-semibold text-foreground">
                    {activeItem.target}
                  </span>
                  <StatusPill tone={getTrackTone(activeItem.track)} size="xs">
                    {activeItem.track_label}
                  </StatusPill>
                </div>
              </div>

              <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)]">
                <div className="text-[11px] text-muted-foreground">一致性状态</div>
                <div className="mt-1 flex items-center justify-between gap-2">
                  <span className="truncate font-mono text-xs font-semibold text-foreground">
                    {activeItem.version}
                  </span>
                  <StatusPill tone={getConsistencyTone(activeItem.consistency_status)} size="xs">
                    {getConsistencyLabel(activeItem.consistency_status)}
                  </StatusPill>
                </div>
              </div>

              {(activeItem.source_repo || activeItem.installed_commit || activeItem.latest_commit) && (
                <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)] sm:col-span-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="inline-flex items-center gap-1.5 text-[11px] text-muted-foreground">
                      {activeItem.update_available ? (
                        <RiArrowUpCircleLine className="size-3.5 text-amber" aria-hidden="true" />
                      ) : (
                        <RiGitBranchLine className="size-3.5 text-subtle" aria-hidden="true" />
                      )}
                      <span>第三方上游溯源</span>
                    </span>
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                      {activeItem.installed_commit && (
                        <span className="rounded-[var(--r-micro)] border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-muted-foreground">
                          本地 @{activeItem.installed_commit}
                        </span>
                      )}
                      {activeItem.latest_commit && (
                        <span
                          className={[
                            'rounded-[var(--r-micro)] border px-1.5 py-0.5 font-mono',
                            activeItem.update_available
                              ? 'border-amber-border bg-amber-soft font-semibold text-amber-ink'
                              : 'border-border bg-surface-stage text-moss-ink',
                          ].join(' ')}
                        >
                          上游 @{activeItem.latest_commit}
                        </span>
                      )}
                    </div>
                  </div>

                  {activeItem.source_repo && (
                    <div className="mt-1.5">
                      {activeItem.source_url ? (
                        <a
                          href={activeItem.source_url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="inline-flex cursor-pointer items-center gap-1 font-mono text-xs font-medium text-foreground transition-colors hover:text-primary-ink"
                        >
                          <span>{activeItem.source_repo}</span>
                          <RiExternalLinkLine className="size-3 text-subtle" aria-hidden="true" />
                        </a>
                      ) : (
                        <span className="font-mono text-xs font-medium text-foreground">
                          {activeItem.source_repo}
                        </span>
                      )}
                    </div>
                  )}

                  {activeItem.consistency_detail && (
                    <p className="mt-1.5 mb-0 text-[11.5px] leading-relaxed text-muted-foreground">
                      {activeItem.consistency_detail}
                    </p>
                  )}
                </div>
              )}

              <div className="rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5 shadow-[var(--shadow-sm)] sm:col-span-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[11px] text-muted-foreground">文件路径</span>
                  <button
                    type="button"
                    aria-label="复制技能文件路径"
                    onClick={() => void handleCopyPath()}
                    className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2 text-[10.5px] font-medium text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
                  >
                    {copiedPath ? (
                      <>
                        <RiCheckLine className="size-3 text-moss" aria-hidden="true" />
                        <span>已复制</span>
                      </>
                    ) : (
                      <>
                        <RiFileCopyLine className="size-3" aria-hidden="true" />
                        <span>复制</span>
                      </>
                    )}
                  </button>
                </div>
                <code className="mt-1 block font-mono text-[11.5px] leading-relaxed break-all text-foreground">
                  {activeItem.path}
                </code>
              </div>
            </div>
          </section>

          {/* Structured Linter & Guard Findings */}
          <section className="space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="font-semibold text-muted-foreground">安全守卫与 Linter 体检</span>
              <span className="font-mono text-[11px] text-subtle tabular-nums">
                Guard {guardFindings.length} · Linter {linterFindings.length}
              </span>
            </div>

            <div className="space-y-2.5 rounded-[var(--r-control)] border border-border bg-card p-3.5 shadow-[var(--shadow-sm)]">
              <div className="flex flex-wrap items-center gap-2 border-b border-border/75 pb-2.5">
                <StatusPill tone={guardTone} size="xs">
                  {activeItem.guard === 'safe' ? (
                    <RiShieldCheckLine className="size-3 shrink-0" aria-hidden="true" />
                  ) : (
                    <RiShieldFlashLine className="size-3 shrink-0" aria-hidden="true" />
                  )}
                  <span>skills_guard: {activeItem.guard_label}</span>
                </StatusPill>
                <StatusPill tone={getLinterTone(activeItem.linter)} size="xs">
                  <span>Linter: {activeItem.linter}</span>
                </StatusPill>
              </div>

              {linterFindings.length === 0 && guardFindings.length === 0 ? (
                <div
                  className={[
                    'flex items-center gap-2 text-xs',
                    isQuarantined
                      ? 'text-crimson-ink'
                      : getLinterTone(activeItem.linter) !== 'moss'
                        ? 'text-amber-ink'
                        : 'text-moss-ink',
                  ].join(' ')}
                >
                  {isQuarantined ? (
                    <RiShieldFlashLine className="size-4 shrink-0 text-crimson" aria-hidden="true" />
                  ) : getLinterTone(activeItem.linter) !== 'moss' ? (
                    <RiAlertLine className="size-4 shrink-0 text-amber" aria-hidden="true" />
                  ) : (
                    <RiShieldCheckLine className="size-4 shrink-0 text-moss" aria-hidden="true" />
                  )}
                  <span>
                    {isQuarantined
                      ? '已阻断加载，当前无额外细项条目。'
                      : getLinterTone(activeItem.linter) !== 'moss'
                        ? `Linter 状态为「${activeItem.linter}」，skills_guard 扫描通过。`
                        : '安全守卫与语法体检均通过，零异常命中。'}
                  </span>
                </div>
              ) : (
                <ul className="m-0 space-y-1.5 pl-0">
                  {guardFindings.map((finding, idx) => (
                    <li
                      key={`guard-${idx}`}
                      className={[
                        'flex list-none items-start gap-2 rounded-[var(--r-micro)] border px-2.5 py-2 text-xs leading-relaxed',
                        isCaution
                          ? 'border-amber-border bg-amber-soft text-amber-ink'
                          : 'border-crimson-border bg-crimson-soft text-crimson-ink',
                      ].join(' ')}
                    >
                      {isCaution ? (
                        <RiAlertLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                      ) : (
                        <RiErrorWarningLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                      )}
                      <div className="min-w-0 flex-1 space-y-1">
                        <StatusPill tone={isCaution ? 'amber' : 'crimson'} size="xs">
                          skills_guard
                        </StatusPill>
                        <div className="break-words">{finding}</div>
                      </div>
                    </li>
                  ))}
                  {linterFindings.map((finding, idx) => (
                    <li
                      key={`lint-${idx}`}
                      className="flex list-none items-start gap-2 rounded-[var(--r-micro)] border border-amber-border bg-amber-soft px-2.5 py-2 text-xs leading-relaxed text-amber-ink"
                    >
                      <RiAlertLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                      <div className="min-w-0 flex-1 space-y-1">
                        <StatusPill tone="amber" size="xs">
                          Linter
                        </StatusPill>
                        <div className="break-words">{finding}</div>
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </section>
        </div>
      ) : activeTab === 'markdown' ? (
        <section className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <AdaptiveTabSwitch
              size="sm"
              variant="segmented"
              collapseStrategy="never"
              label="SKILL.md 视图模式"
              items={MARKDOWN_MODE_TABS}
              value={markdownViewMode}
              onChange={setMarkdownViewMode}
              className="w-fit"
            />
            {markdownBody && (
              <button
                type="button"
                aria-label="复制 SKILL.md 正文"
                onClick={() => void handleCopyMarkdown()}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
              >
                {copiedMarkdown ? (
                  <>
                    <RiCheckLine className="size-3.5 text-moss" aria-hidden="true" />
                    <span>已复制</span>
                  </>
                ) : (
                  <>
                    <RiFileCopyLine className="size-3.5" aria-hidden="true" />
                    <span>复制正文</span>
                  </>
                )}
              </button>
            )}
          </div>

          <div
            data-slot="skill-md-viewer"
            className="overflow-hidden rounded-[var(--r-control)] border border-border bg-card shadow-[var(--shadow-sm)]"
          >
            {markdownBody ? (
              markdownViewMode === 'preview' ? (
                <div className="scrollbar-slim max-h-[calc(100dvh-280px)] min-h-[360px] overflow-auto overscroll-contain p-4">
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
                <pre className="scrollbar-slim m-0 max-h-[calc(100dvh-280px)] min-h-[360px] overflow-auto overscroll-contain bg-surface-stage/75 p-4 font-mono text-[12px] leading-relaxed whitespace-pre-wrap break-words text-foreground">
                  {markdownBody}
                </pre>
              )
            ) : (
              <div className="px-4 py-8 text-center text-xs text-subtle">
                暂无可展示的 SKILL.md 正文内容
              </div>
            )}
          </div>
        </section>
      ) : (
        <section className="space-y-2.5">
          <div className="flex items-center justify-between gap-2 text-xs">
            <span className="inline-flex items-center gap-1.5 font-semibold text-muted-foreground">
              <RiHistoryLine className="size-3.5 text-subtle" aria-hidden="true" />
              <span>版本快照时间轴（只读）</span>
            </span>
            <span className="font-mono text-[11px] text-subtle tabular-nums">
              共 {snapshots.length} 个存档
            </span>
          </div>

          <div className="rounded-[var(--r-control)] border border-border bg-card p-4 shadow-[var(--shadow-sm)]">
            {snapshots.length === 0 ? (
              <div className="py-6 text-center text-xs leading-relaxed text-subtle">
                暂无历史快照。技能经 Slack Owner 批复更新后，旧版本会自动只读归档至{' '}
                <code className="font-mono">.snapshots/</code>。
              </div>
            ) : (
              <ol className="relative m-0 space-y-3 border-l border-border pl-4">
                {snapshots.map((snap, idx) => {
                  const isCopied = copiedSnapId === snap.id
                  return (
                    <li key={snap.id} className="relative list-none">
                      <span
                        aria-hidden="true"
                        className={[
                          'absolute -left-[21px] top-2.5 size-2.5 rounded-full border-2 border-card',
                          idx === 0 ? 'bg-primary' : 'bg-border-control',
                        ].join(' ')}
                      />
                      <div className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/60 px-3 py-2">
                        <div className="min-w-0 space-y-0.5">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate font-mono text-xs font-semibold text-foreground">
                              {snap.id}
                            </span>
                            {idx === 0 && (
                              <StatusPill tone="primary" size="xs">
                                最新存档
                              </StatusPill>
                            )}
                          </div>
                          <div className="font-mono text-[11px] text-muted-foreground tabular-nums">
                            {snap.created_at}
                          </div>
                        </div>

                        <button
                          type="button"
                          aria-label={`复制快照 ID ${snap.id}`}
                          onClick={() => void handleCopySnapshotId(snap.id)}
                          className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border bg-card px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:border-border-control hover:text-foreground"
                        >
                          {isCopied ? (
                            <>
                              <RiCheckLine className="size-3 text-moss" aria-hidden="true" />
                              <span>已复制</span>
                            </>
                          ) : (
                            <>
                              <RiFileCopyLine className="size-3" aria-hidden="true" />
                              <span>复制 ID</span>
                            </>
                          )}
                        </button>
                      </div>
                    </li>
                  )
                })}
              </ol>
            )}
          </div>
        </section>
      )}
    </DetailSheet>
  )
}
