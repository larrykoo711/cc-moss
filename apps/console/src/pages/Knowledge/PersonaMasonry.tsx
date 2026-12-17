import {
  RiCheckboxCircleLine,
  RiCloseCircleLine,
  RiEditLine,
  RiErrorWarningLine,
  RiFileCopyLine,
  RiFileTextLine,
  RiFolder3Line,
  RiFolderOpenLine,
  RiHashtag,
  RiLock2Line,
  RiRefreshLine,
  RiSave3Line,
  RiShieldKeyholeLine,
  RiSlackLine,
  RiSparkling2Line,
  RiUserHeartLine,
} from '@remixicon/react'
import { useCallback, useEffect, useState, type KeyboardEvent, type MouseEvent } from 'react'
import {
  AdaptiveTabSwitch,
  DetailSheet,
  isComposingKey,
  MARKDOWN_MODE_ITEMS,
  MarkdownEditor,
  MarkdownView,
  MossTooltip,
  PopConfirm,
  StatusPill,
  type MarkdownEditorMode,
  type StatusPillTone,
} from '../../components/larry-ui'
import { PersonaDialsCard } from '../../components/PersonaDialsCard'
import { DreamConsoleCard } from './DreamConsoleCard'
import { api } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
import { isNetworkFrozenError } from '../../lib/networkState'
import { useActionCooldown } from '../../lib/useActionCooldown'
import { notify } from '../../lib/notify'
import type {
  IdentityDriftInfo,
  IdentityInfo,
  KnowledgePersonaCard,
  PersonaDialsInfo,
} from '../../lib/types'

export interface PersonaMasonryProps {
  botName?: string
  identity?: IdentityInfo | null
  identityDrift?: IdentityDriftInfo | null
  dials?: PersonaDialsInfo | null
  cards: readonly KnowledgePersonaCard[]
  loading?: boolean
  error?: string | null
  onDocSaved?: () => void
  onDialsUpdated?: (dials: PersonaDialsInfo) => void
  onPersonaSynced?: () => void
  onRetry?: () => void
}

function isSecurityCard(card: KnowledgePersonaCard): boolean {
  return card.kind.toUpperCase() === 'SECURITY.MD' || card.id.toLowerCase().includes('security')
}

function isVoiceCard(card: KnowledgePersonaCard): boolean {
  return (
    card.kind === 'moss-voice' ||
    (Array.isArray(card.examples) && card.examples.length > 0)
  )
}

function isWorkspaceIndexCard(card: KnowledgePersonaCard): boolean {
  return (
    card.kind === 'workspace-index' ||
    card.kind === '<home>/' ||
    (Array.isArray(card.entries) && card.entries.length > 0)
  )
}

function isChannelRoleCard(card: KnowledgePersonaCard): boolean {
  return card.kind === 'channel-role' || card.kind.startsWith('roles/')
}

function isEditablePersonaCard(card: KnowledgePersonaCard): boolean {
  if (isSecurityCard(card) || isWorkspaceIndexCard(card) || isVoiceCard(card)) return false
  return Boolean(card.editable && card.rel_path)
}

function isIdentityCard(card: KnowledgePersonaCard): boolean {
  return card.id === 'p-identity' || card.kind.toUpperCase() === 'IDENTITY.MD'
}

function isSoulCard(card: KnowledgePersonaCard): boolean {
  return card.id === 'p-soul' || card.kind.toUpperCase() === 'SOUL.MD'
}

function getCardDriftMeta(
  card: KnowledgePersonaCard,
  drift: IdentityDriftInfo | null | undefined,
): { label: string; tip: string } | null {
  if (!drift?.detected) return null
  if (isIdentityCard(card) && drift.identity_name_mismatch) {
    return {
      label: '名称滞后',
      tip: `IDENTITY.md 当前名称「${drift.identity_file_name || '未对齐'}」与 Slack 绑定名「${drift.slack_name}」不一致`,
    }
  }
  if (isSoulCard(card) && drift.has_legacy_moss_soul) {
    return {
      label: '沿用旧称',
      tip: `SOUL.md 仍包含默认旧称介绍，建议一键同步为「${drift.slack_name}」`,
    }
  }
  return null
}

function safeTone(tone: KnowledgePersonaCard['tone'] | string): StatusPillTone {
  if (
    tone === 'primary' ||
    tone === 'moss' ||
    tone === 'amber' ||
    tone === 'crimson' ||
    tone === 'indigo' ||
    tone === 'neutral'
  ) {
    return tone
  }
  return 'neutral'
}

function cardAccentBorder(card: KnowledgePersonaCard, hasDrift: boolean): string {
  if (hasDrift) return 'border-amber-border/80 border-t-2 border-t-amber'
  if (isSecurityCard(card)) return 'border-crimson-border/65 bg-crimson-soft/15'
  if (isWorkspaceIndexCard(card)) return 'border-t-2 border-t-primary'
  if (card.kind === 'IDENTITY.md') return 'border-t-2 border-t-primary/70'
  if (card.kind === 'SOUL.md') return 'border-t-2 border-t-moss'
  if (isChannelRoleCard(card)) return 'border-t-2 border-t-indigo'
  return ''
}

function resolveMonogram(name: string): string {
  const cleaned = name.trim()
  if (!cleaned) return 'M'
  const parts = cleaned.split(/[\s_-]+/).filter(Boolean)
  if (parts.length >= 2) {
    return `${parts[0]![0] ?? ''}${parts[1]![0] ?? ''}`.toUpperCase()
  }
  return cleaned.slice(0, 2).toUpperCase()
}

export function PersonaMasonry({
  botName = 'Moss',
  identity = null,
  identityDrift = null,
  dials = null,
  cards,
  loading = false,
  error = null,
  onDocSaved,
  onDialsUpdated,
  onPersonaSynced,
  onRetry,
}: Readonly<PersonaMasonryProps>) {
  const [selectedCard, setSelectedCard] = useState<KnowledgePersonaCard | null>(null)
  const [editorMode, setEditorMode] = useState<MarkdownEditorMode>('preview')
  const [draft, setDraft] = useState<string>('')
  const [saving, setSaving] = useState<boolean>(false)
  const [openingFinder, setOpeningFinder] = useState<boolean>(false)
  const [avatarFailed, setAvatarFailed] = useState<boolean>(false)

  useEffect(() => {
    setAvatarFailed(false)
  }, [identity?.avatar_url, identity?.has_avatar])

  useEffect(() => {
    if (!selectedCard) return
    const refreshed = cards.find((c) => c.id === selectedCard.id)
    if (refreshed && refreshed !== selectedCard) {
      setSelectedCard(refreshed)
      setDraft(refreshed.body)
    }
  }, [cards, selectedCard])

  const openCard = (card: KnowledgePersonaCard) => {
    setSelectedCard(card)
    setEditorMode('preview')
    setDraft(card.body ?? '')
  }

  const copyPath = (relPath: string) => {
    void copyWithToast(relPath, '文档路径', { detail: relPath })
  }

  const handleCardKeyDown = (e: KeyboardEvent<HTMLElement>, card: KnowledgePersonaCard) => {
    if (e.target !== e.currentTarget || isComposingKey(e)) return
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault()
      openCard(card)
    }
  }

  const handleOpenFinder = useCallback(
    async (subdir?: string, e?: MouseEvent) => {
      e?.stopPropagation()
      if (openingFinder) return
      setOpeningFinder(true)
      try {
        const res = await api.openKnowledgeFinder(subdir)
        notify.success('已在 Finder 中打开目录', { description: res.target })
      } catch (err) {
        notify.error('无法打开 Finder', {
          description: err instanceof Error ? err.message : '请检查本地目录权限',
        })
      } finally {
        setOpeningFinder(false)
      }
    },
    [openingFinder],
  )

  const syncIdentityCooldown = useActionCooldown('knowledge:sync-identity', 30)
  const polishPersonaCooldown = useActionCooldown('knowledge:polish-persona', 60)

  const handleSyncIdentity = useCallback(async () => {
    try {
      const res = await api.syncPersonaIdentity(true)
      syncIdentityCooldown.trigger()
      const filesText =
        res.updated_files.length > 0
          ? `已更新 ${res.updated_files.join('、')} 并刷新渲染配置`
          : '人格档案与渲染配置已对齐'
      notify.success(`已同步人设为「${res.name}」`, {
        description: `${filesText}（旧版本已备份至 .snapshots/）`,
      })
      if (onPersonaSynced) {
        onPersonaSynced()
      } else {
        onDocSaved?.()
      }
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('同步人格身份失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
      throw err
    }
  }, [onPersonaSynced, onDocSaved, syncIdentityCooldown])

  const handlePolishPersona = useCallback(async () => {
    try {
      const res = await api.dispatchKnowledgeTidy('polish-persona')
      polishPersonaCooldown.trigger()
      notify.success('已派发人设润色请求', {
        description: res.message || `已交由 ${res.bot_name || botName} 审阅并润色 IDENTITY.md 与 SOUL.md`,
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('派发人设润色失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
      throw err
    }
  }, [botName, polishPersonaCooldown])

  const selectedEditable = selectedCard ? isEditablePersonaCard(selectedCard) : false
  const isDirty = selectedCard !== null && selectedEditable && draft !== (selectedCard.body ?? '')

  const handleSave = useCallback(async () => {
    if (!selectedCard || !selectedEditable || !selectedCard.rel_path || saving) return
    setSaving(true)
    try {
      const res = await api.saveKnowledgeDoc(selectedCard.rel_path, draft)
      setSelectedCard((prev) => (prev ? { ...prev, body: res.body } : prev))
      setDraft(res.body)
      notify.success('文档已保存', { description: `${res.rel_path} · 已刷新本地索引` })
      onDocSaved?.()
    } catch (err) {
      if (!isNetworkFrozenError(err)) {
        notify.error('保存 Markdown 失败', {
          description: err instanceof Error ? err.message : '请稍后重试',
        })
      }
    } finally {
      setSaving(false)
    }
  }, [selectedCard, selectedEditable, draft, saving, onDocSaved])

  const resolvedName = identity?.name || identityDrift?.slack_name || botName
  const driftDetected = Boolean(identityDrift?.detected)
  const targetSyncName = identityDrift?.slack_name || resolvedName
  const showAvatarImage = Boolean(identity?.has_avatar && !avatarFailed)
  const driftReasons: string[] = []
  if (identityDrift?.identity_name_mismatch) {
    driftReasons.push(`IDENTITY.md 为「${identityDrift.identity_file_name || '未命名'}」`)
  }
  if (identityDrift?.has_legacy_moss_soul) {
    driftReasons.push('SOUL.md 仍沿用默认旧称')
  }

  const heroBanner = (
    <section
      data-slot="persona-identity-hero"
      aria-label="数字员工身份与同步状态"
      className={[
        'rounded-[var(--r-panel)] border bg-card p-4 shadow-[var(--shadow-card)] md:p-5',
        driftDetected ? 'border-amber-border/90' : 'border-border',
      ].join(' ')}
    >
      <div className="flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
        {/* Left: Avatar + Resolved Identity + Sync Pill */}
        <div className="flex min-w-0 items-start gap-3.5 sm:items-center">
          <div className="relative shrink-0">
            {showAvatarImage ? (
              <img
                src={identity?.avatar_url || '/api/v1/identity/avatar'}
                alt={resolvedName}
                onError={() => setAvatarFailed(true)}
                className="larry-media-frame size-12 rounded-[12px] border border-border object-cover shadow-xs"
              />
            ) : (
              <span
                aria-hidden="true"
                className="inline-flex size-12 items-center justify-center rounded-[12px] border border-primary-border bg-primary-soft font-brand text-[17px] font-bold tracking-[-0.02em] text-primary-ink"
              >
                {resolveMonogram(resolvedName)}
              </span>
            )}
            {identity?.online && (
              <MossTooltip content="Slack 分身在线">
                <span
                  aria-label="Slack 分身在线"
                  className="absolute -right-0.5 -bottom-0.5 size-3 rounded-full border-2 border-card bg-moss"
                />
              </MossTooltip>
            )}
          </div>

          <div className="min-w-0 flex-1 space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="m-0 truncate font-brand text-[17px] font-bold leading-tight tracking-[-0.02em] text-foreground">
                {resolvedName}
              </h2>
              {driftDetected ? (
                <StatusPill tone="amber" size="xs" dot pulse>
                  档案人设名滞后
                </StatusPill>
              ) : (
                <StatusPill tone="moss" size="xs" dot>
                  已与 Slack 对齐
                </StatusPill>
              )}
              {identity?.slack_team && (
                <span className="inline-flex items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-[10.5px] text-muted-foreground">
                  <RiSlackLine className="size-3 shrink-0 text-subtle" aria-hidden="true" />
                  <span className="truncate">{identity.slack_team}</span>
                </span>
              )}
            </div>

            <p className="m-0 text-xs text-muted-foreground">数字员工档案 · 单一事实源</p>

            {driftDetected && driftReasons.length > 0 && (
              <div className="flex items-start gap-1.5 pt-0.5 text-[11.5px] leading-snug text-amber-ink">
                <RiErrorWarningLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                <span>
                  检测到身份漂移：{driftReasons.join(' · ')}，与 Slack 绑定名「{targetSyncName}」不一致。
                </span>
              </div>
            )}
          </div>
        </div>

        {/* Right: PopConfirm Primary Sync & Secondary Polish Actions */}
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          {driftDetected && (
            <PopConfirm
              align="end"
              title={`一键同步人格档案为「${targetSyncName}」？`}
              description="同步前会自动将现有档案备份至 .snapshots/，对齐 IDENTITY.md 名称与默认 SOUL.md 自我介绍，并重新渲染 AGENTS.md 与 Workers 配置，所有自定义规则均完整保留。"
              confirmLabel="确认同步"
              confirmingLabel="同步中…"
              onConfirm={handleSyncIdentity}
              trigger={
                <button
                  type="button"
                  data-slot="persona-sync-identity-btn"
                  disabled={syncIdentityCooldown.active}
                  className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-55"
                >
                  <RiRefreshLine className="size-3.5 shrink-0" aria-hidden="true" />
                  <span className="font-mono tabular-nums">
                    {syncIdentityCooldown.active
                      ? `已同步 ${syncIdentityCooldown.remainingSec}s`
                      : `一键同步为 ${targetSyncName}`}
                  </span>
                </button>
              }
            />
          )}

          <PopConfirm
            align="end"
            title={`让 ${resolvedName} 润色人设档案？`}
            description="将向分身派发安全整理请求，审阅并润色 IDENTITY.md 与 SOUL.md 的表达与角色边界，绝不改写只读安全骨架。"
            confirmLabel="立即派发"
            confirmingLabel="派发中…"
            onConfirm={handlePolishPersona}
            trigger={
              <button
                type="button"
                data-slot="persona-polish-btn"
                disabled={polishPersonaCooldown.active}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-card px-3 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-55"
              >
                <RiSparkling2Line className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
                <span className="font-mono tabular-nums">
                  {polishPersonaCooldown.active
                    ? `已派发 ${polishPersonaCooldown.remainingSec}s`
                    : '让分身润色人设'}
                </span>
              </button>
            }
          />
        </div>
      </div>
    </section>
  )

  if (error && cards.length === 0) {
    const retryHandler = onRetry ?? onPersonaSynced
    return (
      <div className="space-y-4">
        {heroBanner}
        <div
          role="alert"
          className="rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft p-4 text-xs text-crimson-ink"
        >
          <div className="font-semibold">人格档案加载失败</div>
          <p className="mt-1 mb-0 opacity-90">{error}</p>
          {retryHandler && (
            <button
              type="button"
              onClick={() => retryHandler()}
              className="mt-3 inline-flex h-7.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-2.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
            >
              <RiRefreshLine className="size-3.5" aria-hidden="true" />
              <span>重试</span>
            </button>
          )}
        </div>
      </div>
    )
  }

  if (loading && cards.length === 0) {
    return (
      <div className="space-y-4">
        {heroBanner}
        <div className="columns-1 gap-4 space-y-4 md:columns-2 xl:columns-3 2xl:columns-4">
          {Array.from({ length: 6 }).map((_, i) => (
            <div
              key={i}
              className={[
                'larry-shimmer break-inside-avoid rounded-[var(--r-card)]',
                i % 2 === 0 ? 'h-52' : 'h-40',
              ].join(' ')}
            />
          ))}
        </div>
      </div>
    )
  }

  if (cards.length === 0) {
    return (
      <div className="space-y-4">
        {heroBanner}
        <PersonaDialsCard botName={resolvedName} dials={dials} onSaved={onDialsUpdated} />
        <DreamConsoleCard botName={resolvedName} onDreamRan={onDocSaved} />
        <div className="flex flex-col items-center justify-center rounded-[var(--r-panel)] border border-dashed border-border-control bg-card px-6 py-14 text-center shadow-[var(--shadow-card)]">
          <span className="mb-3 inline-flex size-11 items-center justify-center rounded-full border border-primary-border bg-primary-soft text-primary-ink">
            <RiUserHeartLine className="size-5" aria-hidden="true" />
          </span>
          <h3 className="m-0 text-sm font-semibold text-foreground">暂无人格与骨架卡片</h3>
          <p className="mt-1.5 mb-0 max-w-md text-xs leading-relaxed text-muted-foreground">
            初始化 {resolvedName} 工作空间后，家目录索引、身份档案、语料对照与只读安全骨架会呈现在这里。
          </p>
        </div>
      </div>
    )
  }

  // Ensure workspace-index is ALWAYS Top-1 even in demo mode or older snapshots
  const orderedCards = [...cards].sort((a, b) => {
    const aHome = isWorkspaceIndexCard(a) ? 0 : 1
    const bHome = isWorkspaceIndexCard(b) ? 0 : 1
    return aHome - bHome
  })

  const selectedDrift = selectedCard ? getCardDriftMeta(selectedCard, identityDrift) : null

  return (
    <div className="space-y-4">
      {heroBanner}

      <PersonaDialsCard botName={resolvedName} dials={dials} onSaved={onDialsUpdated} />

      <DreamConsoleCard botName={resolvedName} onDreamRan={onDocSaved} />

      {/* Responsive CSS Masonry Waterfall with Formatted Markdown Excerpts */}
      <div
        data-slot="persona-masonry"
        className="columns-1 gap-3 space-y-3 sm:gap-4 sm:space-y-4 md:columns-2 xl:columns-3 2xl:columns-4"
      >
        {orderedCards.map((card) => {
          const security = isSecurityCard(card)
          const voice = isVoiceCard(card)
          const bookshelf = isWorkspaceIndexCard(card)
          const channelRole = isChannelRoleCard(card)
          const editable = isEditablePersonaCard(card)
          const cardDrift = getCardDriftMeta(card, identityDrift)

          if (bookshelf) {
            return (
              <article
                key={card.id}
                data-slot="persona-card"
                data-kind={card.kind}
                className={[
                  'larry-craft-card flex break-inside-avoid flex-col gap-2 p-3 sm:gap-2.5 sm:p-4',
                  cardAccentBorder(card, cardDrift !== null),
                ]
                  .filter(Boolean)
                  .join(' ')}
              >
                {/* Bookshelf Header: Badge + Sibling Finder Action */}
                <div className="flex items-center justify-between gap-2">
                  <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                    <StatusPill tone={safeTone(card.tone)} size="xs">
                      <span>{card.badge}</span>
                    </StatusPill>
                    {cardDrift && (
                      <MossTooltip content={cardDrift.tip}>
                        <StatusPill tone="amber" size="xs" dot>
                          {cardDrift.label}
                        </StatusPill>
                      </MossTooltip>
                    )}
                  </div>

                  <button
                    type="button"
                    data-slot="open-finder-btn"
                    disabled={openingFinder}
                    onClick={(e) => void handleOpenFinder(undefined, e)}
                    className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2.5 text-[11.5px] font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RiFolderOpenLine className="size-3.5" aria-hidden="true" />
                    <span>打开 Finder</span>
                  </button>
                </div>

                {/* Clickable Title Trigger (sibling to Finder buttons, zero nested buttons) */}
                <button
                  type="button"
                  onClick={() => openCard(card)}
                  className="group block w-full cursor-pointer space-y-0.5 rounded-[var(--r-control-sm)] text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                >
                  <h3 className="m-0 text-[14.5px] font-bold leading-snug text-foreground transition-colors group-hover:text-primary-ink">
                    {card.title}
                  </h3>
                  {card.home_display && (
                    <div className="truncate font-mono text-[11px] text-subtle">
                      {card.home_display}
                    </div>
                  )}
                </button>

                {/* Top-1 Workspace Directory Bookshelf */}
                {card.entries && card.entries.length > 0 && (
                  <div className="space-y-1">
                    {card.entries.slice(0, 8).map((entry) => {
                      const subdir = entry.dir ?? entry.name.replace(/\/$/, '')
                      return (
                        <div
                          key={entry.name}
                          className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage px-2.5 py-1.5 text-xs transition-colors hover:bg-primary-soft/60"
                        >
                          <span className="inline-flex min-w-0 items-center gap-1.5 font-mono font-semibold text-foreground">
                            <RiFolder3Line
                              className="size-3.5 shrink-0 text-primary"
                              aria-hidden="true"
                            />
                            <span className="truncate">{entry.name}</span>
                          </span>
                          <span className="flex shrink-0 items-center gap-2 text-[11px] text-muted-foreground">
                            <span className="truncate">{entry.note}</span>
                            <span className="rounded-full border border-border bg-card px-1.5 py-0.5 font-mono text-[10px] font-semibold text-foreground tabular-nums">
                              {entry.count}
                            </span>
                            <MossTooltip content={`在 Finder 中打开 ${entry.name}`}>
                              <button
                                type="button"
                                aria-label={`在 Finder 中打开 ${entry.name}`}
                                onClick={(e) => void handleOpenFinder(subdir, e)}
                                className="inline-flex size-5 cursor-pointer items-center justify-center rounded-[4px] text-subtle transition-colors hover:bg-card hover:text-primary"
                              >
                                <RiFolderOpenLine className="size-3" aria-hidden="true" />
                              </button>
                            </MossTooltip>
                          </span>
                        </div>
                      )
                    })}
                  </div>
                )}

                {/* Sibling Footer Trigger to open full directory drawer */}
                <button
                  type="button"
                  onClick={() => openCard(card)}
                  className="flex w-full cursor-pointer items-center justify-between border-t border-border/80 pt-2 text-[11px] text-subtle transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                >
                  <span className="truncate">{card.meta || '工作区目录索引'}</span>
                  <span className="shrink-0 font-medium text-brand-accent-text">
                    {card.entries && card.entries.length > 8
                      ? `查看全部 ${card.entries.length} 个目录`
                      : '查看目录详情'}
                  </span>
                </button>
              </article>
            )
          }

          return (
            <article
              key={card.id}
              role="button"
              tabIndex={0}
              data-slot="persona-card"
              data-kind={card.kind}
              onClick={() => openCard(card)}
              onKeyDown={(e) => handleCardKeyDown(e, card)}
              className={[
                'larry-craft-card flex break-inside-avoid cursor-pointer flex-col gap-2 p-3 sm:gap-2.5 sm:p-4',
                cardAccentBorder(card, cardDrift !== null),
              ]
                .filter(Boolean)
                .join(' ')}
            >
              {/* Card Header */}
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                  <StatusPill tone={security ? 'crimson' : safeTone(card.tone)} size="xs">
                    {security && <RiLock2Line className="size-2.5" aria-hidden="true" />}
                    {channelRole && <RiHashtag className="size-2.5" aria-hidden="true" />}
                    <span>{card.badge}</span>
                  </StatusPill>
                  {cardDrift && (
                    <MossTooltip content={cardDrift.tip}>
                      <StatusPill tone="amber" size="xs" dot>
                        {cardDrift.label}
                      </StatusPill>
                    </MossTooltip>
                  )}
                  {editable ? (
                    <MossTooltip content="点击展开宽抽屉并编辑 Markdown">
                      <span className="inline-flex size-5 items-center justify-center rounded-[var(--r-micro)] bg-primary-soft text-primary-ink">
                        <RiEditLine className="size-3" aria-hidden="true" />
                      </span>
                    </MossTooltip>
                  ) : (
                    <MossTooltip content="受保护只读文档">
                      <span className="inline-flex size-5 items-center justify-center rounded-[var(--r-micro)] bg-muted text-subtle">
                        <RiLock2Line className="size-3" aria-hidden="true" />
                      </span>
                    </MossTooltip>
                  )}
                </div>

                <span className="truncate font-mono text-[11px] text-subtle">{card.kind}</span>
              </div>

              {/* Prominent SECURITY.md Read-Only Lock Strip */}
              {security && (
                <div className="flex items-center gap-2 rounded-[var(--r-control-sm)] border border-crimson-border bg-crimson-soft px-2.5 py-1.5 text-[11.5px] font-semibold text-crimson-ink">
                  <RiShieldKeyholeLine className="size-3.5 shrink-0" aria-hidden="true" />
                  <span>只读安全骨架 · 不可由 Web 或 Agent 改写</span>
                </div>
              )}

              {/* Title */}
              <div className="space-y-0.5">
                <h3 className="m-0 text-[14.5px] font-bold leading-snug text-foreground">
                  {card.title}
                </h3>
              </div>

              {/* Formatted Markdown Preview Excerpt (clamped with bottom fade only when long) */}
              {card.body && (() => {
                const isLong = card.body.length > 220 || card.body.split('\n').length > 6
                return (
                  <div className={isLong ? 'relative max-h-[152px] overflow-hidden' : undefined}>
                    <MarkdownView
                      content={card.body}
                      compact
                      maxBlocks={5}
                      stripLeadingTitle={card.title}
                    />
                    {isLong && (
                      <div
                        aria-hidden="true"
                        className="pointer-events-none absolute inset-x-0 bottom-0 h-8 bg-gradient-to-t from-card via-card/80 to-transparent"
                      />
                    )}
                  </div>
                )
              })()}

              {/* moss-voice compact example preview */}
              {voice && card.examples && card.examples.length > 0 && (
                <div className="space-y-1.5">
                  {card.examples.slice(0, 1).map((ex, idx) => (
                    <div key={idx} className="space-y-1.5">
                      <div className="flex items-start gap-2 rounded-[var(--r-control-sm)] border border-crimson-border/60 bg-crimson-soft px-2.5 py-1.5 text-xs leading-relaxed text-crimson-ink">
                        <RiCloseCircleLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                        <span className="line-clamp-2">{ex.bad}</span>
                      </div>
                      <div className="flex items-start gap-2 rounded-[var(--r-control-sm)] border border-moss-border/60 bg-moss-soft px-2.5 py-1.5 text-xs leading-relaxed text-moss-ink">
                        <RiCheckboxCircleLine
                          className="mt-0.5 size-3.5 shrink-0"
                          aria-hidden="true"
                        />
                        <span className="line-clamp-2">{ex.good}</span>
                      </div>
                    </div>
                  ))}
                </div>
              )}

              {/* Compact Footer */}
              <div className="flex items-center justify-between border-t border-border/80 pt-2 text-[11px] text-subtle">
                <span className="truncate">{card.meta || (editable ? '支持 Markdown 编辑' : '只读')}</span>
                <span className="shrink-0 font-medium text-brand-accent-text">
                  {editable ? '阅读 / 编辑' : '阅读全文'}
                </span>
              </div>
            </article>
          )
        })}
      </div>

      {/* Wide Markdown Reader & Editor DetailSheet */}
      <DetailSheet
        open={selectedCard !== null}
        onOpenChange={(open) => {
          if (!open) setSelectedCard(null)
        }}
        size={selectedEditable && editorMode === 'split' ? 'split' : 'wide'}
        leadingIcon={
          selectedCard && (
            <span
              className={[
                'inline-flex size-9 items-center justify-center rounded-[var(--r-card)] border',
                isSecurityCard(selectedCard)
                  ? 'border-crimson-border bg-crimson-soft text-crimson-ink'
                  : isWorkspaceIndexCard(selectedCard)
                    ? 'border-primary-border bg-primary-soft text-primary-ink'
                    : isChannelRoleCard(selectedCard)
                      ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                      : 'border-moss-border bg-moss-soft text-moss-ink',
              ].join(' ')}
            >
              {isSecurityCard(selectedCard) ? (
                <RiShieldKeyholeLine className="size-4" aria-hidden="true" />
              ) : isWorkspaceIndexCard(selectedCard) ? (
                <RiFolder3Line className="size-4" aria-hidden="true" />
              ) : isChannelRoleCard(selectedCard) ? (
                <RiHashtag className="size-4" aria-hidden="true" />
              ) : (
                <RiUserHeartLine className="size-4" aria-hidden="true" />
              )}
            </span>
          )
        }
        title={
          selectedCard ? (
            <>
              <span className="truncate">{selectedCard.title}</span>
              {isDirty && (
                <StatusPill tone="amber" size="xs" dot>
                  未保存
                </StatusPill>
              )}
            </>
          ) : (
            ''
          )
        }
        description={
          selectedCard
            ? selectedCard.meta
              ? `${selectedCard.badge} · ${selectedCard.meta}`
              : selectedCard.badge
            : undefined
        }
        headerExtra={
          selectedCard && isWorkspaceIndexCard(selectedCard) ? (
            <button
              type="button"
              disabled={openingFinder}
              onClick={() => void handleOpenFinder(undefined)}
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-50"
            >
              <RiFolderOpenLine className="size-3.5" aria-hidden="true" />
              <span>在 Finder 中打开</span>
            </button>
          ) : selectedEditable ? (
            <div className="hidden sm:block">
              <AdaptiveTabSwitch
                size="sm"
                variant="segmented"
                label="文档视图模式"
                items={MARKDOWN_MODE_ITEMS}
                value={editorMode}
                onChange={setEditorMode}
              />
            </div>
          ) : undefined
        }
        footer={
          selectedEditable ? (
            <>
              <button
                type="button"
                disabled={!isDirty || saving}
                onClick={() => void handleSave()}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RiSave3Line className="size-3.5" aria-hidden="true" />
                <span>{saving ? '保存中…' : '保存更改'}</span>
              </button>
              <button
                type="button"
                onClick={() => setSelectedCard(null)}
                className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] border border-border bg-card px-3.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
              >
                关闭
              </button>
              <span className="text-[11px] text-subtle">自动保留 YAML 前置元数据并重建索引</span>
            </>
          ) : (
            <button
              type="button"
              onClick={() => setSelectedCard(null)}
              className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control)] bg-primary px-4 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
            >
              关闭
            </button>
          )
        }
      >
        {selectedCard && (
          <div className="space-y-4">
            {/* Visual Metadata Chips Strip */}
            <div
              data-slot="persona-sheet-meta"
              className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-card px-3 py-2.5"
            >
              <div className="flex flex-wrap items-center gap-2">
                {selectedCard.rel_path ? (
                  <MossTooltip content="点击复制文档相对路径">
                    <button
                      type="button"
                      onClick={() => copyPath(selectedCard.rel_path!)}
                      className="inline-flex max-w-[260px] cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2 py-1 font-mono text-[11px] text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
                    >
                      <RiFileTextLine className="size-3 shrink-0 text-subtle" aria-hidden="true" />
                      <span className="truncate">{selectedCard.rel_path}</span>
                      <RiFileCopyLine className="size-3 shrink-0 opacity-70" aria-hidden="true" />
                    </button>
                  </MossTooltip>
                ) : (
                  <span className="inline-flex items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2 py-1 font-mono text-[11px] text-muted-foreground">
                    <RiFolder3Line className="size-3 shrink-0 text-subtle" aria-hidden="true" />
                    <span>{selectedCard.home_display || selectedCard.kind}</span>
                  </span>
                )}

                {!isWorkspaceIndexCard(selectedCard) && (
                  <StatusPill
                    tone={
                      isSecurityCard(selectedCard)
                        ? 'crimson'
                        : selectedEditable
                          ? 'primary'
                          : 'neutral'
                    }
                    size="xs"
                  >
                    {selectedEditable ? (
                      <RiEditLine className="size-2.5" aria-hidden="true" />
                    ) : (
                      <RiLock2Line className="size-2.5" aria-hidden="true" />
                    )}
                    <span>{selectedEditable ? '可编辑 Markdown' : '只读受保护'}</span>
                  </StatusPill>
                )}

                {selectedDrift ? (
                  <MossTooltip content={selectedDrift.tip}>
                    <StatusPill tone="amber" size="xs" dot>
                      {selectedDrift.label}
                    </StatusPill>
                  </MossTooltip>
                ) : (
                  <StatusPill
                    tone={identity?.synced_from_slack || identityDrift?.synced_from_slack ? 'moss' : 'neutral'}
                    size="xs"
                    dot
                  >
                    {identity?.synced_from_slack || identityDrift?.synced_from_slack
                      ? '已与 Slack 对齐'
                      : '工作区事实源'}
                  </StatusPill>
                )}
              </div>

              {selectedDrift && (
                <PopConfirm
                  mask
                  align="end"
                  title={`同步此档案至「${targetSyncName}」？`}
                  description="将自动备份至 .snapshots/ 并同步人设名与渲染配置，保留所有自定义规则。"
                  confirmLabel="确认同步"
                  confirmingLabel="同步中…"
                  onConfirm={handleSyncIdentity}
                  trigger={
                    <button
                      type="button"
                      className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2.5 text-[11px] font-semibold text-primary-foreground transition-colors hover:bg-primary-hover"
                    >
                      <RiRefreshLine className="size-3" aria-hidden="true" />
                      <span>一键同步为 {targetSyncName}</span>
                    </button>
                  }
                />
              )}
            </div>

            {isSecurityCard(selectedCard) && (
              <div className="flex items-start gap-2 rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft p-3 text-xs leading-relaxed text-crimson-ink">
                <RiLock2Line className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
                <div>
                  只读安全骨架 · 不可由 Web 或 Agent 改写。系统升级时自动保持最新，确保隔离与审批底线永不被篡改。
                </div>
              </div>
            )}

            {selectedEditable && (
              <div className="sm:hidden">
                <AdaptiveTabSwitch
                  size="sm"
                  variant="segmented"
                  label="文档视图模式"
                  items={MARKDOWN_MODE_ITEMS}
                  value={editorMode}
                  onChange={setEditorMode}
                />
              </div>
            )}

            {!isWorkspaceIndexCard(selectedCard) && (
              <MarkdownEditor
                value={draft}
                onChange={setDraft}
                editable={selectedEditable}
                mode={editorMode}
                onModeChange={setEditorMode}
                hideModeBar
                onSaveShortcut={() => void handleSave()}
              />
            )}

            {selectedCard.examples && selectedCard.examples.length > 0 && (
              <section className="space-y-2.5">
                <div className="text-xs font-semibold text-muted-foreground">
                  正反语料对照（moss-voice）
                </div>
                <div className="space-y-3">
                  {selectedCard.examples.map((ex, idx) => (
                    <div
                      key={idx}
                      className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3"
                    >
                      <div className="flex items-start gap-2 rounded-[var(--r-control-sm)] border border-crimson-border/60 bg-crimson-soft px-3 py-2 text-xs leading-relaxed text-crimson-ink">
                        <RiCloseCircleLine className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
                        <div>
                          <div className="mb-0.5 text-[11px] font-semibold">反例 · AI 客服腔</div>
                          <div>{ex.bad}</div>
                        </div>
                      </div>
                      <div className="flex items-start gap-2 rounded-[var(--r-control-sm)] border border-moss-border/60 bg-moss-soft px-3 py-2 text-xs leading-relaxed text-moss-ink">
                        <RiCheckboxCircleLine
                          className="mt-0.5 size-4 shrink-0"
                          aria-hidden="true"
                        />
                        <div>
                          <div className="mb-0.5 text-[11px] font-semibold">
                            正例 · {resolvedName} 口吻
                          </div>
                          <div>{ex.good}</div>
                        </div>
                      </div>
                    </div>
                  ))}
                </div>
              </section>
            )}

            {selectedCard.entries && selectedCard.entries.length > 0 && (
              <section className="space-y-2.5">
                <div className="flex items-center justify-between gap-2 text-xs text-muted-foreground">
                  <span className="font-semibold">工作空间全部子目录</span>
                  {selectedCard.home_display && (
                    <span className="font-mono text-[11px] text-subtle">
                      {selectedCard.home_display}
                    </span>
                  )}
                </div>
                <div className="divide-y divide-border overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
                  {selectedCard.entries.map((entry) => {
                    const subdir = entry.dir ?? entry.name.replace(/\/$/, '')
                    return (
                      <div
                        key={entry.name}
                        className="flex items-center justify-between gap-3 px-3.5 py-2.5 text-xs"
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5 font-mono font-semibold text-foreground">
                            <RiFolder3Line
                              className="size-3.5 shrink-0 text-primary"
                              aria-hidden="true"
                            />
                            <span className="truncate">{entry.name}</span>
                          </div>
                          <div className="mt-0.5 text-[11.5px] text-muted-foreground">
                            {entry.note}
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-2">
                          <StatusPill tone="neutral" size="xs" mono>
                            {entry.count} 项
                          </StatusPill>
                          <button
                            type="button"
                            onClick={() => void handleOpenFinder(subdir)}
                            className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2 text-[11px] font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
                          >
                            <RiFolderOpenLine className="size-3" aria-hidden="true" />
                            <span>打开</span>
                          </button>
                        </div>
                      </div>
                    )
                  })}
                </div>
              </section>
            )}
          </div>
        )}
      </DetailSheet>
    </div>
  )
}
