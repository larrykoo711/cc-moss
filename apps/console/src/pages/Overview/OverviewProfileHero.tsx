import {
  RiArrowDownSLine,
  RiArrowRightLine,
  RiChatSmile2Line,
  RiCheckLine,
  RiCpuLine,
  RiDatabase2Line,
  RiEmotionLaughLine,
  RiEqualizerLine,
  RiErrorWarningLine,
  RiFlashlightLine,
  RiGroupLine,
  RiHeart3Line,
  RiHeartPulseLine,
  RiMoonClearFill,
  RiPulseLine,
  RiRefreshLine,
  RiRestartLine,
  RiScales3Line,
  RiShieldCheckLine,
  RiSlackLine,
  RiSparkling2Fill,
  RiSparkling2Line,
  type RemixiconComponentType,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import { MarkdownView, MossTooltip, PopConfirm, StatusPill } from '../../components/larry-ui'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../../larry-ui/hooks/use-focus-recovery'
import { api } from '../../lib/api'
import { cn } from '../../lib/cn'
import { formatClockTime, formatRelativeTime, formatShortTimestamp } from '../../lib/format'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type {
  DreamModuleId,
  DreamPayload,
  DreamReport,
  IdentityDriftInfo,
  IdentityInfo,
  PersonaDialsInfo,
  PersonaDialsValues,
  PersonaPresetOption,
  UpdatePersonaDialsInput,
} from '../../lib/types'
import { useActionCooldown } from '../../lib/useActionCooldown'

type PersonaDialKey = keyof PersonaDialsValues

const FALLBACK_DEFAULTS: PersonaDialsValues = {
  honesty: 80,
  humor: 35,
  warmth: 75,
  brevity: 70,
}

const FALLBACK_PRESETS: readonly PersonaPresetOption[] = [
  {
    id: 'infj_a',
    label: '温柔笃定搭档',
    archetype: 'INFJ-A',
    summary: '大白话、懂情绪、抓重点、真话有分寸',
    honesty: 80,
    humor: 35,
    warmth: 75,
    brevity: 70,
  },
  {
    id: 'tars',
    label: '极客搭档',
    archetype: 'INTJ-A',
    summary: '高密度直给、带点冷幽默、效率优先',
    honesty: 90,
    humor: 55,
    warmth: 45,
    brevity: 85,
  },
  {
    id: 'oncall',
    label: '冷静值班官',
    archetype: 'ISTJ-A',
    summary: '纯运维值守、零闲聊、短句直达要点',
    honesty: 95,
    humor: 5,
    warmth: 35,
    brevity: 90,
  },
  {
    id: 'enfp_a',
    label: '活力共创伙伴',
    archetype: 'ENFP-A',
    summary: '高情绪价值、脑暴活跃、爱接梗互动',
    honesty: 75,
    humor: 75,
    warmth: 90,
    brevity: 55,
  },
]

interface PresetDisplayMeta {
  shortTitle: string
  tagline: string
  icon: RemixiconComponentType
}

const PRESET_DISPLAY_META: Record<string, PresetDisplayMeta> = {
  infj_a: {
    shortTitle: 'INFJ-A',
    tagline: '温柔笃定',
    icon: RiHeartPulseLine,
  },
  tars: {
    shortTitle: 'TARS',
    tagline: '极客直给',
    icon: RiCpuLine,
  },
  oncall: {
    shortTitle: '值班官',
    tagline: '冷静',
    icon: RiShieldCheckLine,
  },
  enfp_a: {
    shortTitle: 'ENFP-A',
    tagline: '活力共创',
    icon: RiSparkling2Line,
  },
}

interface DialControlMeta {
  key: PersonaDialKey
  label: string
  barToneClass: string
  icon: RemixiconComponentType
}

const DIAL_CONTROLS: readonly DialControlMeta[] = [
  { key: 'honesty', label: '坦诚', barToneClass: 'bg-primary-ink/95', icon: RiScales3Line },
  { key: 'humor', label: '幽默', barToneClass: 'bg-primary-ink/70', icon: RiEmotionLaughLine },
  { key: 'warmth', label: '温度', barToneClass: 'bg-primary-ink/85', icon: RiHeart3Line },
  { key: 'brevity', label: '简洁', barToneClass: 'bg-primary-ink/60', icon: RiFlashlightLine },
]

interface DreamDimensionMeta {
  id: DreamModuleId
  label: string
  icon: RemixiconComponentType
}

const DREAM_DIMENSIONS: readonly DreamDimensionMeta[] = [
  { id: 'memory_space', label: '记忆沉淀', icon: RiDatabase2Line },
  { id: 'slack_voice', label: '表达自省', icon: RiChatSmile2Line },
  { id: 'colleagues', label: '同事感知', icon: RiGroupLine },
  { id: 'fleet_ops', label: '运行复盘', icon: RiPulseLine },
]

const SLIDER_DEBOUNCE_MS = 320
const DIALS_ERROR_TOAST_ID = 'overview-persona-dials-error'

function clampDial(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.max(0, Math.min(100, Math.round(value)))
}

function dialsEqual(a: PersonaDialsValues, b: PersonaDialsValues): boolean {
  return (
    a.honesty === b.honesty &&
    a.humor === b.humor &&
    a.warmth === b.warmth &&
    a.brevity === b.brevity
  )
}

function pickDialValues(info: PersonaDialsInfo | null | undefined): PersonaDialsValues {
  if (!info) return { ...FALLBACK_DEFAULTS }
  return {
    honesty: clampDial(info.honesty),
    humor: clampDial(info.humor),
    warmth: clampDial(info.warmth),
    brevity: clampDial(info.brevity),
  }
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

function formatDreamTriggerStatus(report: DreamReport | null): string {
  if (!report) return '夜间自主整理'
  const ts = report.started_at_ms
  const clock = formatClockTime(ts, { seconds: false, emptyFallback: '' })
  if (!clock) return '夜间自主整理'

  const now = new Date()
  const runDate = new Date(ts)
  const dayStartNow = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const dayStartRun = new Date(runDate.getFullYear(), runDate.getMonth(), runDate.getDate()).getTime()
  const diffDays = Math.round((dayStartNow - dayStartRun) / 86_400_000)

  if (diffDays === 0) {
    return runDate.getHours() < 10 ? `昨晚已整理 · ${clock}` : `今日已整理 · ${clock}`
  }
  if (diffDays === 1) {
    return `昨晚已整理 · ${clock}`
  }
  return `上次整理 · ${formatShortTimestamp(ts)}`
}

export interface OverviewProfileHeroProps {
  botName?: string
  identity?: IdentityInfo | null
  refreshSeq?: number
  onRefreshIdentity?: (signal?: AbortSignal) => Promise<void> | void
  onNavigate: (href: string) => void
}

export function OverviewProfileHero({
  botName = 'Moss',
  identity = null,
  refreshSeq = 0,
  onRefreshIdentity,
  onNavigate,
}: Readonly<OverviewProfileHeroProps>) {
  const freeze = useNetworkFreeze()
  const sliderIdBase = useId()

  const [avatarFailed, setAvatarFailed] = useState(false)
  const [identityDrift, setIdentityDrift] = useState<IdentityDriftInfo | null>(null)
  const [dialsInfo, setDialsInfo] = useState<PersonaDialsInfo | null>(null)
  const [dream, setDream] = useState<DreamPayload | null>(null)

  const [dialsOpen, setDialsOpen] = useState(false)
  const [dreamOpen, setDreamOpen] = useState(false)

  const [values, setValues] = useState<PersonaDialsValues>(() => ({ ...FALLBACK_DEFAULTS }))
  const [savingDials, setSavingDials] = useState(false)
  const [justSavedDials, setJustSavedDials] = useState(false)

  const committedRef = useRef<PersonaDialsValues>({ ...FALLBACK_DEFAULTS })
  const latestValuesRef = useRef<PersonaDialsValues>({ ...FALLBACK_DEFAULTS })
  const debounceRef = useRef<number | null>(null)
  const savedBadgeTimerRef = useRef<number | null>(null)
  const saveSeqRef = useRef<number>(0)

  const syncIdentityCooldown = useActionCooldown('overview:sync-identity', 30)
  const polishPersonaCooldown = useActionCooldown('overview:polish-persona', 60)

  useEffect(() => {
    setAvatarFailed(false)
  }, [identity?.avatar_url, identity?.has_avatar])

  const clearPendingDebounce = useCallback(() => {
    if (debounceRef.current !== null && typeof window !== 'undefined') {
      window.clearTimeout(debounceRef.current)
      debounceRef.current = null
    }
  }, [])

  const flashSavedBadge = useCallback(() => {
    if (typeof window === 'undefined') return
    if (savedBadgeTimerRef.current !== null) {
      window.clearTimeout(savedBadgeTimerRef.current)
    }
    setJustSavedDials(true)
    savedBadgeTimerRef.current = window.setTimeout(() => {
      savedBadgeTimerRef.current = null
      setJustSavedDials(false)
    }, 1800)
  }, [])

  const loadHeroMeta = useCallback(async (signal?: AbortSignal) => {
    const [personaRes, dreamRes] = await Promise.allSettled([
      api.getKnowledgePersona(signal),
      api.getDream(signal),
    ])

    if (signal?.aborted) return

    if (personaRes.status === 'fulfilled') {
      const persona = personaRes.value
      setIdentityDrift(persona.identity_drift ?? null)
      if (persona.dials) {
        setDialsInfo(persona.dials)
        const nextValues = pickDialValues(persona.dials)
        committedRef.current = nextValues
        if (debounceRef.current === null) {
          latestValuesRef.current = nextValues
          setValues(nextValues)
        }
      }
    }

    if (dreamRes.status === 'fulfilled') {
      setDream(dreamRes.value)
    }
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    void loadHeroMeta(controller.signal)
    return () => {
      controller.abort()
    }
  }, [loadHeroMeta, refreshSeq])

  useEffect(() => {
    return () => {
      clearPendingDebounce()
      if (savedBadgeTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(savedBadgeTimerRef.current)
        savedBadgeTimerRef.current = null
      }
    }
  }, [clearPendingDebounce])

  const presets = useMemo(
    () => (dialsInfo?.presets && dialsInfo.presets.length > 0 ? dialsInfo.presets : FALLBACK_PRESETS),
    [dialsInfo?.presets],
  )
  const defaults = useMemo(
    () => (dialsInfo?.defaults ? dialsInfo.defaults : FALLBACK_DEFAULTS),
    [dialsInfo?.defaults],
  )

  const activePreset = useMemo(
    () =>
      presets.find(
        (p) =>
          p.honesty === values.honesty &&
          p.humor === values.humor &&
          p.warmth === values.warmth &&
          p.brevity === values.brevity,
      ) ?? null,
    [presets, values],
  )

  const isAtDefault = useMemo(() => dialsEqual(values, defaults), [values, defaults])

  const persistDials = useCallback(
    async (payload: UpdatePersonaDialsInput, optimistic: PersonaDialsValues) => {
      if (!freeze.guardAction('调整性格标尺')) {
        setValues(committedRef.current)
        latestValuesRef.current = committedRef.current
        return
      }
      const seq = saveSeqRef.current + 1
      saveSeqRef.current = seq
      setSavingDials(true)
      try {
        const res = await api.updatePersonaDials(payload)
        if (seq !== saveSeqRef.current) return
        const nextValues = pickDialValues(res.dials)
        committedRef.current = nextValues
        latestValuesRef.current = nextValues
        setValues(nextValues)
        setDialsInfo(res.dials)
        flashSavedBadge()
      } catch (err) {
        if (seq !== saveSeqRef.current) return
        const rollback = committedRef.current
        latestValuesRef.current = rollback
        setValues(rollback)
        if (!isNetworkFrozenError(err)) {
          notify.error('保存性格标尺失败', {
            id: DIALS_ERROR_TOAST_ID,
            description:
              err instanceof Error ? err.message : `无法更新 ${optimistic.honesty}% 等标尺设置`,
          })
        }
      } finally {
        if (seq === saveSeqRef.current) {
          setSavingDials(false)
        }
      }
    },
    [flashSavedBadge, freeze],
  )

  const scheduleDebouncedSave = useCallback(
    (next: PersonaDialsValues) => {
      clearPendingDebounce()
      if (typeof window === 'undefined') return
      debounceRef.current = window.setTimeout(() => {
        debounceRef.current = null
        if (dialsEqual(next, committedRef.current)) return
        void persistDials(
          {
            honesty: next.honesty,
            humor: next.humor,
            warmth: next.warmth,
            brevity: next.brevity,
          },
          next,
        )
      }, SLIDER_DEBOUNCE_MS)
    },
    [clearPendingDebounce, persistDials],
  )

  const flushSliderCommit = useCallback(() => {
    clearPendingDebounce()
    const current = latestValuesRef.current
    if (dialsEqual(current, committedRef.current)) return
    void persistDials(
      {
        honesty: current.honesty,
        humor: current.humor,
        warmth: current.warmth,
        brevity: current.brevity,
      },
      current,
    )
  }, [clearPendingDebounce, persistDials])

  const handleSliderChange = useCallback(
    (key: PersonaDialKey, rawVal: number) => {
      if (freeze.isFrozen) return
      const clamped = clampDial(rawVal)
      const next: PersonaDialsValues = {
        ...latestValuesRef.current,
        [key]: clamped,
      }
      latestValuesRef.current = next
      setValues(next)
      scheduleDebouncedSave(next)
    },
    [freeze.isFrozen, scheduleDebouncedSave],
  )

  const handlePresetSelect = useCallback(
    (preset: PersonaPresetOption) => {
      if (freeze.isFrozen) return
      clearPendingDebounce()
      const next: PersonaDialsValues = {
        honesty: clampDial(preset.honesty),
        humor: clampDial(preset.humor),
        warmth: clampDial(preset.warmth),
        brevity: clampDial(preset.brevity),
      }
      latestValuesRef.current = next
      setValues(next)
      if (dialsEqual(next, committedRef.current)) return
      void persistDials({ preset: preset.id }, next)
    },
    [clearPendingDebounce, freeze.isFrozen, persistDials],
  )

  const handleResetDefault = useCallback(() => {
    if (freeze.isFrozen || isAtDefault) return
    clearPendingDebounce()
    const next: PersonaDialsValues = { ...defaults }
    latestValuesRef.current = next
    setValues(next)
    void persistDials({ reset: true }, next)
  }, [clearPendingDebounce, defaults, freeze.isFrozen, isAtDefault, persistDials])

  const handleSyncIdentity = useCallback(async () => {
    if (!freeze.guardAction('同步人格身份')) return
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
      await Promise.allSettled([Promise.resolve(onRefreshIdentity?.()), loadHeroMeta()])
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('同步人格身份失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
      throw err
    }
  }, [freeze, loadHeroMeta, onRefreshIdentity, syncIdentityCooldown])

  const handlePolishPersona = useCallback(async () => {
    if (!freeze.guardAction('派发人设润色')) return
    try {
      const res = await api.dispatchKnowledgeTidy('polish-persona')
      polishPersonaCooldown.trigger()
      notify.success('已派发人设润色请求', {
        description:
          res.message || `已交由 ${res.bot_name || botName} 审阅并润色 IDENTITY.md 与 SOUL.md`,
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('派发人设润色失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
      throw err
    }
  }, [botName, freeze, polishPersonaCooldown])

  const resolvedName = identity?.name || identityDrift?.slack_name || botName
  const targetSyncName = identityDrift?.slack_name || resolvedName
  const driftDetected = Boolean(identityDrift?.detected)
  const showAvatarImage = Boolean(identity?.has_avatar && !avatarFailed)
  const hostModeEnabled = dream?.host_mode_enabled ?? true

  const driftReasons: string[] = []
  if (identityDrift?.identity_name_mismatch) {
    driftReasons.push(`IDENTITY.md 为「${identityDrift.identity_file_name || '未命名'}」`)
  }
  if (identityDrift?.has_legacy_moss_soul) {
    driftReasons.push('SOUL.md 仍沿用旧称')
  }

  const activePresetMeta = activePreset ? PRESET_DISPLAY_META[activePreset.id] : null
  const ActivePresetIcon = activePresetMeta?.icon ?? RiEqualizerLine
  const activePresetLabel = activePresetMeta?.shortTitle ?? activePreset?.archetype ?? '自定义'

  const latestReport = dream?.latest_report ?? null
  const dreamTriggerStatus = useMemo(
    () => formatDreamTriggerStatus(latestReport),
    [latestReport],
  )
  const latestDigest = latestReport?.digest_markdown?.trim() ?? ''

  const dialsTooltip = freeze.isFrozen
    ? freeze.freezeTooltip
    : `性格标尺 · 坦诚 ${values.honesty}% / 幽默 ${values.humor}% / 温度 ${values.warmth}% / 简洁 ${values.brevity}%`

  const dreamTooltip = latestReport
    ? `Moss Dream · 最近沉淀于 ${formatRelativeTime(latestReport.started_at_ms)}`
    : 'Moss Dream · 夜间潜意识自主整理'

  return (
    <section
      data-slot="overview-profile-hero"
      aria-label="数字分身档案与人格状态"
      className={cn(
        'relative overflow-hidden rounded-[var(--r-panel)] border bg-card px-4 py-3.5 shadow-[var(--shadow-card)] sm:px-5 sm:py-4',
        driftDetected ? 'border-amber-border/85' : 'border-border',
      )}
    >
      {/* Subtle ambient top sheen & nocturnal horizon glow */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 top-0 h-px bg-gradient-to-r from-transparent via-primary-border/75 to-transparent"
      />
      <div
        aria-hidden="true"
        className="pointer-events-none absolute -top-14 right-4 h-28 w-72 rounded-full bg-indigo-soft/45 blur-2xl dark:bg-indigo-soft/20"
      />

      <div className="relative flex flex-col gap-3.5 lg:flex-row lg:items-center lg:justify-between">
        {/* Left: Moss Identity Portrait */}
        <div className="flex min-w-0 items-start gap-3.5 sm:items-center">
          <div className="relative shrink-0">
            {showAvatarImage ? (
              <img
                src={identity?.avatar_url || '/api/v1/identity/avatar'}
                alt={resolvedName}
                onError={() => setAvatarFailed(true)}
                className="larry-media-frame size-12 rounded-[13px] border border-border/80 object-cover shadow-[var(--shadow-sm)]"
              />
            ) : (
              <span
                aria-hidden="true"
                className="inline-flex size-12 items-center justify-center rounded-[13px] border border-primary-border bg-primary-soft font-brand text-[17px] font-bold tracking-[-0.02em] text-primary-ink shadow-[var(--shadow-sm)]"
              >
                {resolveMonogram(resolvedName)}
              </span>
            )}

            {identity?.online && (
              <MossTooltip content="Slack 分身在线">
                <span
                  aria-label="Slack 分身在线"
                  className="absolute -right-0.5 -bottom-0.5 flex size-3.5 items-center justify-center"
                >
                  <span
                    aria-hidden="true"
                    className="absolute inline-flex size-full animate-ping rounded-full bg-moss/45 [animation-duration:2.6s] motion-reduce:animate-none"
                  />
                  <span className="relative inline-flex size-2.5 rounded-full border-2 border-card bg-moss" />
                </span>
              </MossTooltip>
            )}
          </div>

          <div className="min-w-0 flex-1 space-y-1">
            <div className="flex flex-wrap items-center gap-1.5 sm:gap-2">
              <h2 className="m-0 truncate font-brand text-[17px] font-bold leading-tight tracking-[-0.025em] text-foreground">
                {resolvedName}
              </h2>

              {identity?.slack_team && (
                <span className="inline-flex items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-[10.5px] text-muted-foreground">
                  <RiSlackLine className="size-3 shrink-0 text-subtle" aria-hidden="true" />
                  <span className="truncate">{identity.slack_team}</span>
                </span>
              )}

              {driftDetected ? (
                <>
                  <StatusPill tone="amber" size="xs" dot pulse>
                    档案名滞后
                  </StatusPill>
                  <PopConfirm
                    align="start"
                    title={`一键同步人格档案为「${targetSyncName}」？`}
                    description="同步前会自动备份至 .snapshots/，对齐 IDENTITY.md 名称与默认 SOUL.md 自我介绍，所有自定义规则完整保留。"
                    confirmLabel="确认同步"
                    confirmingLabel="同步中…"
                    onConfirm={handleSyncIdentity}
                    trigger={
                      <button
                        type="button"
                        data-slot="profile-sync-identity-btn"
                        disabled={freeze.isFrozen || syncIdentityCooldown.active}
                        className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2 text-[11px] font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-colors hover:bg-primary-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <RiRefreshLine className="size-3 shrink-0" aria-hidden="true" />
                        <span className="font-mono tabular-nums">
                          {syncIdentityCooldown.active
                            ? `${syncIdentityCooldown.remainingSec}s`
                            : '一键同步'}
                        </span>
                      </button>
                    }
                  />
                </>
              ) : (
                <StatusPill tone="moss" size="xs" dot>
                  已与 Slack 对齐
                </StatusPill>
              )}

              <PopConfirm
                align="start"
                title={`让 ${resolvedName} 润色人设档案？`}
                description="将向分身派发安全整理请求，审阅并润色 IDENTITY.md 与 SOUL.md 的表达与角色边界，绝不改写只读安全骨架。"
                confirmLabel="立即派发"
                confirmingLabel="派发中…"
                onConfirm={handlePolishPersona}
                trigger={
                  <button
                    type="button"
                    data-slot="profile-polish-persona-btn"
                    disabled={freeze.isFrozen || polishPersonaCooldown.active}
                    className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-transparent bg-surface-stage/80 px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RiSparkling2Line className="size-3 shrink-0 text-primary-ink" aria-hidden="true" />
                    <span className="tabular-nums">
                      {polishPersonaCooldown.active
                        ? `已派发 ${polishPersonaCooldown.remainingSec}s`
                        : '润色人设'}
                    </span>
                  </button>
                }
              />
            </div>

            <p className="m-0 text-xs text-muted-foreground">
              {hostModeEnabled ? '数字主理人 · 主人模式' : '数字员工分身'}
            </p>

            {driftDetected && driftReasons.length > 0 && (
              <div className="flex items-start gap-1.5 pt-0.5 text-[11px] leading-snug text-amber-ink">
                <RiErrorWarningLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                <span>
                  检测到名称漂移：{driftReasons.join(' · ')}，建议同步为「{targetSyncName}」。
                </span>
              </div>
            )}
          </div>
        </div>

        {/* Right: Interactive Motion Pills with Floating Radix Popovers */}
        <div className="flex flex-wrap items-center gap-2 lg:shrink-0">
          {/* Pill 1: Persona Dials Trigger & Popover */}
          <PopoverPrimitive.Root open={dialsOpen} onOpenChange={setDialsOpen}>
            <MossTooltip side="bottom" align="end" content={dialsTooltip} disabled={dialsOpen}>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  data-slot="profile-dials-trigger"
                  aria-label={`打开性格标尺设置，当前 ${activePresetLabel}`}
                  className="group inline-flex h-10 cursor-pointer items-center gap-2.5 rounded-[var(--r-control)] border border-border bg-surface-stage/75 px-3 text-left transition-[border-color,background-color,box-shadow] duration-150 hover:border-primary-border hover:bg-primary-soft/45 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus data-[state=open]:border-primary-border data-[state=open]:bg-primary-soft/60 data-[state=open]:shadow-[var(--shadow-sm)]"
                >
                  <span
                    aria-hidden="true"
                    className="inline-flex size-6.5 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-border/80 bg-card text-primary-ink shadow-[var(--shadow-sm)]"
                  >
                    <ActivePresetIcon className="size-3.5" aria-hidden={true} />
                  </span>

                  <div className="min-w-0">
                    <div className="text-[10px] font-medium leading-none text-muted-foreground">
                      性格标尺
                    </div>
                    <div className="mt-0.5 truncate text-xs font-semibold leading-tight text-foreground">
                      {activePresetLabel}
                    </div>
                  </div>

                  {/* Animated 4-bar miniature audio-equalizer glyph (GPU scaleY) */}
                  <span
                    aria-hidden="true"
                    data-slot="profile-dials-equalizer"
                    className="ml-0.5 flex h-4 items-end gap-[2.5px] px-0.5"
                  >
                    {DIAL_CONTROLS.map((dial) => {
                      const ratio = Math.max(0.18, values[dial.key] / 100)
                      return (
                        <span
                          key={dial.key}
                          className={cn(
                            'h-full w-[3px] origin-bottom rounded-full transition-transform duration-300 ease-out motion-reduce:transition-none',
                            dial.barToneClass,
                          )}
                          style={{ transform: `scaleY(${ratio.toFixed(2)})` }}
                        />
                      )
                    })}
                  </span>

                  <RiArrowDownSLine
                    className="size-3.5 shrink-0 text-muted-foreground transition-transform duration-200 group-data-[state=open]:rotate-180 motion-reduce:transition-none"
                    aria-hidden="true"
                  />
                </button>
              </PopoverPrimitive.Trigger>
            </MossTooltip>

            <PopoverPrimitive.Portal>
              <PopoverPrimitive.Content
                {...NON_INPUT_POPOVER_FOCUS_PROPS}
                data-slot="profile-dials-popover"
                align="end"
                sideOffset={8}
                collisionPadding={12}
                className="console-popover-surface z-50 w-[328px] max-w-[calc(100dvw-1.5rem)] rounded-[var(--r-panel)] border border-border bg-popover p-4 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
              >
                {/* Popover Header */}
                <div className="flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-2">
                    <span className="text-[13.5px] font-bold tracking-[-0.01em] text-foreground">
                      性格标尺
                    </span>
                    {savingDials ? (
                      <span className="font-mono text-[10.5px] text-muted-foreground">同步中…</span>
                    ) : justSavedDials ? (
                      <span className="inline-flex items-center gap-0.5 rounded-full bg-moss-soft px-1.5 py-0.5 text-[10.5px] font-medium text-moss-ink">
                        <RiCheckLine className="size-3" aria-hidden="true" />
                        <span>已生效</span>
                      </span>
                    ) : null}
                  </div>

                  {!isAtDefault && (
                    <button
                      type="button"
                      data-slot="profile-dials-reset-btn"
                      disabled={savingDials || freeze.isFrozen}
                      onClick={handleResetDefault}
                      className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus disabled:cursor-not-allowed disabled:opacity-45"
                    >
                      <RiRestartLine className="size-3 shrink-0" aria-hidden="true" />
                      <span>恢复默认</span>
                    </button>
                  )}
                </div>

                {/* 4 Preset Pills in Clean 2x2 Grid */}
                <div
                  role="group"
                  aria-label="性格预设"
                  className="mt-3 grid grid-cols-2 gap-1.5"
                >
                  {presets.map((preset) => {
                    const selected = activePreset?.id === preset.id
                    const meta = PRESET_DISPLAY_META[preset.id]
                    const PresetIcon = meta?.icon ?? RiEqualizerLine
                    const titleText = meta?.shortTitle ?? preset.archetype
                    const taglineText = meta?.tagline ?? preset.label
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        data-slot="profile-dials-preset-btn"
                        data-preset={preset.id}
                        aria-pressed={selected}
                        disabled={freeze.isFrozen}
                        onClick={() => handlePresetSelect(preset)}
                        className={cn(
                          'flex cursor-pointer items-center gap-2 rounded-[var(--r-control)] border px-2.5 py-2 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus disabled:cursor-not-allowed disabled:opacity-50',
                          selected
                            ? 'border-primary-border bg-primary-soft text-primary-ink shadow-[var(--shadow-sm)]'
                            : 'border-border bg-surface-stage/60 text-foreground hover:border-primary-border/70 hover:bg-primary-soft/35',
                        )}
                      >
                        <span
                          aria-hidden="true"
                          className={cn(
                            'inline-flex size-6 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border',
                            selected
                              ? 'border-primary-border/80 bg-card text-primary-ink'
                              : 'border-border/80 bg-card text-muted-foreground',
                          )}
                        >
                          <PresetIcon className="size-3.5" aria-hidden={true} />
                        </span>
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-xs font-semibold leading-tight text-foreground">
                            {titleText}
                          </span>
                          <span className="mt-0.5 block truncate text-[10.5px] leading-tight text-muted-foreground">
                            {taglineText}
                          </span>
                        </span>
                        {selected && (
                          <RiCheckLine
                            className="size-3.5 shrink-0 text-primary-ink"
                            aria-hidden="true"
                          />
                        )}
                      </button>
                    )
                  })}
                </div>

                {/* 4 Ultra-Clean Slim Sliders */}
                <div className="mt-3.5 space-y-2.5">
                  {DIAL_CONTROLS.map((dial) => {
                    const DialIcon = dial.icon
                    const current = values[dial.key]
                    const inputId = `${sliderIdBase}-${dial.key}`
                    return (
                      <div
                        key={dial.key}
                        data-slot={`profile-dial-${dial.key}`}
                        className="flex items-center gap-2.5"
                      >
                        <label
                          htmlFor={inputId}
                          className="inline-flex w-13 shrink-0 items-center gap-1.5 text-xs font-medium text-foreground"
                        >
                          <DialIcon
                            className="size-3.5 shrink-0 text-muted-foreground"
                            aria-hidden={true}
                          />
                          <span>{dial.label}</span>
                        </label>

                        <div className="relative flex h-6 flex-1 items-center">
                          <div
                            aria-hidden="true"
                            className="pointer-events-none relative h-1.5 w-full overflow-hidden rounded-full bg-surface-stage ring-1 ring-border/70"
                          >
                            <div
                              className="h-full w-full origin-left rounded-full bg-primary transition-transform duration-100 ease-out motion-reduce:transition-none"
                              style={{ transform: `scaleX(${(current / 100).toFixed(2)})` }}
                            />
                          </div>

                          <input
                            id={inputId}
                            type="range"
                            min={0}
                            max={100}
                            step={5}
                            value={current}
                            disabled={freeze.isFrozen}
                            aria-label={`${dial.label} ${current}%`}
                            aria-valuetext={`${current}%`}
                            onChange={(e) => handleSliderChange(dial.key, Number(e.target.value))}
                            onPointerUp={flushSliderCommit}
                            onTouchEnd={flushSliderCommit}
                            onBlur={flushSliderCommit}
                            className="peer absolute inset-0 h-full w-full cursor-pointer opacity-0 disabled:cursor-not-allowed"
                          />

                          <span
                            aria-hidden="true"
                            className="pointer-events-none absolute top-1/2 size-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-primary bg-card shadow-[var(--shadow-sm)] transition-transform duration-100 peer-active:scale-110 peer-focus-visible:ring-2 peer-focus-visible:ring-brand-focus peer-disabled:opacity-50 motion-reduce:transition-none"
                            style={{ left: `${current}%` }}
                          />
                        </div>

                        <span className="w-9 shrink-0 text-right font-mono text-xs font-semibold tabular-nums text-foreground">
                          {current}%
                        </span>
                      </div>
                    )
                  })}
                </div>

                {/* Quiet Safety Valve Note */}
                <div className="mt-3 flex items-center gap-1.5 border-t border-border/75 pt-2.5 text-[11px] text-muted-foreground">
                  <RiShieldCheckLine className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
                  <span>故障排查或高危确认时，幽默自动归零</span>
                </div>
              </PopoverPrimitive.Content>
            </PopoverPrimitive.Portal>
          </PopoverPrimitive.Root>

          {/* Pill 2: Ambient Private Moss Dream (Strictly Read-Only, Zero Settings) */}
          <PopoverPrimitive.Root open={dreamOpen} onOpenChange={setDreamOpen}>
            <MossTooltip side="bottom" align="end" content={dreamTooltip} disabled={dreamOpen}>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  data-slot="profile-dream-trigger"
                  aria-label={`查看 Moss Dream 潜意识整理状态，${dreamTriggerStatus}`}
                  className="group inline-flex h-10 cursor-pointer items-center gap-2.5 rounded-[var(--r-control)] border border-indigo-border/60 bg-indigo-soft/65 px-3 text-left text-indigo-ink transition-[border-color,background-color,box-shadow] duration-150 hover:border-indigo-border hover:bg-indigo-soft focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus data-[state=open]:border-indigo-border data-[state=open]:bg-indigo-soft data-[state=open]:shadow-[var(--shadow-sm)]"
                >
                  <span
                    aria-hidden="true"
                    className="relative inline-flex size-6.5 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-indigo-border/55 bg-card/90 text-indigo-ink shadow-[var(--shadow-sm)]"
                  >
                    <span className="pointer-events-none absolute -inset-1 animate-pulse rounded-full bg-indigo/20 blur-[5px] motion-reduce:animate-none" />
                    <RiMoonClearFill className="larry-err-badge relative size-3.5 motion-reduce:animate-none" />
                    <RiSparkling2Fill className="larry-err-twinkle pointer-events-none absolute -top-0.5 -right-0.5 size-2 text-indigo motion-reduce:animate-none" />
                  </span>

                  <div className="min-w-0">
                    <div className="text-[10px] font-medium leading-none text-indigo-ink/80">
                      Moss Dream
                    </div>
                    <div className="mt-0.5 truncate text-xs font-semibold leading-tight text-indigo-ink tabular-nums">
                      {dreamTriggerStatus}
                    </div>
                  </div>

                  <RiArrowDownSLine
                    className="size-3.5 shrink-0 text-indigo-ink/70 transition-transform duration-200 group-data-[state=open]:rotate-180 motion-reduce:transition-none"
                    aria-hidden="true"
                  />
                </button>
              </PopoverPrimitive.Trigger>
            </MossTooltip>

            <PopoverPrimitive.Portal>
              <PopoverPrimitive.Content
                {...NON_INPUT_POPOVER_FOCUS_PROPS}
                data-slot="profile-dream-popover"
                align="end"
                sideOffset={8}
                collisionPadding={12}
                className="console-popover-surface relative z-50 w-[320px] max-w-[calc(100dvw-1.5rem)] overflow-hidden rounded-[var(--r-panel)] border border-border bg-popover p-4 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
              >
                {/* Soft atmospheric lunar glow */}
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute -top-10 -left-8 h-24 w-44 rounded-full bg-indigo-soft/75 blur-2xl dark:bg-indigo-soft/30"
                />

                {/* Calm Header */}
                <div className="relative flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      aria-hidden="true"
                      className="relative inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-indigo-border/65 bg-indigo-soft text-indigo-ink"
                    >
                      <span className="pointer-events-none absolute inset-0 animate-pulse rounded-[var(--r-control-sm)] bg-indigo/15 blur-[4px] motion-reduce:animate-none" />
                      <RiMoonClearFill className="larry-err-badge relative size-3.5 motion-reduce:animate-none" />
                    </span>
                    <span className="truncate text-[13px] font-bold tracking-[-0.01em] text-foreground">
                      Moss Dream · 潜意识整理
                    </span>
                  </div>

                  <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-indigo-border/60 bg-indigo-soft/75 px-2 py-0.5 text-[10.5px] font-medium text-indigo-ink">
                    <span
                      aria-hidden="true"
                      className="dot-live bg-indigo motion-reduce:animate-none"
                    />
                    <span>自动运行中</span>
                  </span>
                </div>

                {/* Serene 1-Sentence Explanation */}
                <p className="relative mt-2.5 mb-0 text-[11.5px] leading-relaxed text-muted-foreground">
                  每晚空闲时在后台静默整理记忆、校准表达与同事画像，并自动沉淀到知识与人格档案中，无需手动干预。
                </p>

                {/* 4 Quiet Read-Only Dimension Pills */}
                <div className="relative mt-3 grid grid-cols-2 gap-1.5">
                  {DREAM_DIMENSIONS.map((dim) => {
                    const DimIcon = dim.icon
                    const modSummary = latestReport?.modules.find((m) => m.module === dim.id)
                    const activityCount =
                      (modSummary?.actions_count ?? 0) || (modSummary?.findings_count ?? 0)
                    return (
                      <div
                        key={dim.id}
                        data-slot={`dream-dimension-${dim.id}`}
                        className="flex items-center justify-between gap-1.5 rounded-[var(--r-control-sm)] border border-border/80 bg-surface-stage/65 px-2.5 py-1.5"
                      >
                        <span className="inline-flex min-w-0 items-center gap-1.5 text-[11.5px] font-medium text-foreground">
                          <DimIcon
                            className="size-3.5 shrink-0 text-indigo-ink/85"
                            aria-hidden={true}
                          />
                          <span className="truncate">{dim.label}</span>
                        </span>

                        {activityCount > 0 ? (
                          <span className="inline-flex shrink-0 items-center gap-1 font-mono text-[10.5px] font-semibold text-indigo-ink tabular-nums">
                            <span
                              aria-hidden="true"
                              className="inline-block size-1.5 rounded-full bg-indigo"
                            />
                            <span>+{activityCount}</span>
                          </span>
                        ) : (
                          <span
                            aria-hidden="true"
                            className={cn(
                              'inline-block size-1.5 shrink-0 rounded-full',
                              modSummary ? 'bg-moss' : 'bg-indigo/45',
                            )}
                          />
                        )}
                      </div>
                    )
                  })}
                </div>

                {/* Latest Gentle Trace (Read-Only Frosted Preview) */}
                <div
                  data-slot="profile-dream-trace"
                  className="relative mt-3 rounded-[var(--r-control)] border border-border/80 bg-surface-stage/75 px-3 py-2.5"
                >
                  <div className="flex items-center justify-between gap-2 text-[10.5px]">
                    <span className="font-medium text-muted-foreground">最近沉淀痕迹</span>
                    {latestReport && (
                      <span className="font-mono text-subtle tabular-nums">
                        {formatRelativeTime(latestReport.started_at_ms)}
                      </span>
                    )}
                  </div>

                  {latestDigest ? (
                    <div className="mt-1.5 max-h-[96px] overflow-y-auto overscroll-contain pr-1">
                      <MarkdownView content={latestDigest} compact maxBlocks={3} />
                    </div>
                  ) : (
                    <p className="mt-1.5 mb-0 text-[11.5px] leading-relaxed text-muted-foreground">
                      静待今晚空闲时段首次整理
                    </p>
                  )}
                </div>

                {/* Subtle Footer Link to Knowledge & Persona */}
                <div className="relative mt-3 flex items-center justify-between border-t border-border/75 pt-2.5">
                  <button
                    type="button"
                    data-slot="profile-dream-knowledge-link"
                    onClick={() => {
                      setDreamOpen(false)
                      onNavigate('/knowledge')
                    }}
                    className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] text-xs font-medium text-brand-accent-text transition-colors hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus"
                  >
                    <span>前往知识与人格档案</span>
                    <RiArrowRightLine className="size-3.5" aria-hidden="true" />
                  </button>
                  {dream?.state.total_runs ? (
                    <span className="font-mono text-[10.5px] text-subtle tabular-nums">
                      累计 {dream.state.total_runs} 次
                    </span>
                  ) : null}
                </div>
              </PopoverPrimitive.Content>
            </PopoverPrimitive.Portal>
          </PopoverPrimitive.Root>
        </div>
      </div>
    </section>
  )
}
