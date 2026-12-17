import {
  RiArrowDownSLine,
  RiArrowRightLine,
  RiCheckLine,
  RiCpuLine,
  RiEmotionLaughLine,
  RiEqualizerLine,
  RiErrorWarningLine,
  RiFlashlightLine,
  RiHeart3Line,
  RiHeartPulseLine,
  RiMoonClearFill,
  RiQuillPenLine,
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

type DialSaveKind =
  | { type: 'preset'; label: string }
  | { type: 'reset' }
  | { type: 'custom' }

const SLIDER_DEBOUNCE_MS = 800
const DIALS_SUCCESS_TOAST_ID = 'overview-persona-dials-saved'
const DIALS_ERROR_TOAST_ID = 'overview-persona-dials-error'

function formatDialsSummary(values: PersonaDialsValues): string {
  return `坦诚 ${values.honesty}% · 幽默 ${values.humor}% · 温度 ${values.warmth}% · 简洁 ${values.brevity}%`
}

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
  if (!report) return '每晚做梦'
  const ts = report.started_at_ms
  const clock = formatClockTime(ts, { seconds: false, emptyFallback: '' })
  if (!clock) return '每晚做梦'

  const now = new Date()
  const runDate = new Date(ts)
  const dayStartNow = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const dayStartRun = new Date(runDate.getFullYear(), runDate.getMonth(), runDate.getDate()).getTime()
  const diffDays = Math.round((dayStartNow - dayStartRun) / 86_400_000)

  if (diffDays === 0) {
    return runDate.getHours() < 10 ? `昨晚做过梦 · ${clock}` : `刚做完梦 · ${clock}`
  }
  if (diffDays === 1) {
    return `昨晚做过梦 · ${clock}`
  }
  return `上次做梦 · ${formatShortTimestamp(ts)}`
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
  const [reflectOpen, setReflectOpen] = useState(false)
  const [dreamOpen, setDreamOpen] = useState(false)

  const [values, setValues] = useState<PersonaDialsValues>(() => ({ ...FALLBACK_DEFAULTS }))
  const [savingDials, setSavingDials] = useState(false)
  const [reflecting, setReflecting] = useState(false)

  const committedRef = useRef<PersonaDialsValues>({ ...FALLBACK_DEFAULTS })
  const latestValuesRef = useRef<PersonaDialsValues>({ ...FALLBACK_DEFAULTS })
  const debounceRef = useRef<number | null>(null)
  const inFlightSaveRef = useRef(false)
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
        if (debounceRef.current === null && !inFlightSaveRef.current) {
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
    }
  }, [clearPendingDebounce])

  const resolvedName = identity?.name || identityDrift?.slack_name || botName
  const targetSyncName = identityDrift?.slack_name || resolvedName
  const driftDetected = Boolean(identityDrift?.detected)
  const showAvatarImage = Boolean(identity?.has_avatar && !avatarFailed)
  const hostModeEnabled = dream?.host_mode_enabled ?? true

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
    async (
      payload: UpdatePersonaDialsInput,
      optimistic: PersonaDialsValues,
      kind: DialSaveKind,
    ) => {
      if (!freeze.guardAction('调整性格标尺')) {
        setValues(committedRef.current)
        latestValuesRef.current = committedRef.current
        return
      }
      const seq = saveSeqRef.current + 1
      saveSeqRef.current = seq
      inFlightSaveRef.current = true
      setSavingDials(true)
      try {
        const res = await api.updatePersonaDials(payload)
        if (seq !== saveSeqRef.current) return
        const nextValues = pickDialValues(res.dials)
        committedRef.current = nextValues
        setDialsInfo(res.dials)
        if (debounceRef.current === null && dialsEqual(latestValuesRef.current, optimistic)) {
          latestValuesRef.current = nextValues
          setValues(nextValues)
        }
        const summary = formatDialsSummary(nextValues)
        if (kind.type === 'preset') {
          notify.success(`已切换为「${kind.label}」`, {
            id: DIALS_SUCCESS_TOAST_ID,
            description: summary,
          })
        } else if (kind.type === 'reset') {
          notify.success('已恢复默认性格标尺', {
            id: DIALS_SUCCESS_TOAST_ID,
            description: summary,
          })
        } else {
          notify.success('性格标尺已更新', {
            id: DIALS_SUCCESS_TOAST_ID,
            description: summary,
          })
        }
      } catch (err) {
        if (seq !== saveSeqRef.current) return
        if (debounceRef.current === null && dialsEqual(latestValuesRef.current, optimistic)) {
          const rollback = committedRef.current
          latestValuesRef.current = rollback
          setValues(rollback)
        }
        if (!isNetworkFrozenError(err)) {
          notify.error('保存性格标尺失败', {
            id: DIALS_ERROR_TOAST_ID,
            description:
              err instanceof Error ? err.message : `无法更新 ${optimistic.honesty}% 等标尺设置`,
          })
        }
      } finally {
        if (seq === saveSeqRef.current) {
          inFlightSaveRef.current = false
          setSavingDials(false)
        }
      }
    },
    [freeze],
  )

  const scheduleDebouncedSave = useCallback(
    () => {
      clearPendingDebounce()
      if (typeof window === 'undefined') return
      debounceRef.current = window.setTimeout(() => {
        debounceRef.current = null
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
          { type: 'custom' },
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
      { type: 'custom' },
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
      scheduleDebouncedSave()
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
      void persistDials({ preset: preset.id }, next, { type: 'preset', label: preset.label })
    },
    [clearPendingDebounce, freeze.isFrozen, persistDials],
  )

  const handleResetDefault = useCallback(() => {
    if (freeze.isFrozen || isAtDefault) return
    clearPendingDebounce()
    const next: PersonaDialsValues = { ...defaults }
    latestValuesRef.current = next
    setValues(next)
    void persistDials({ reset: true }, next, { type: 'reset' })
  }, [clearPendingDebounce, defaults, freeze.isFrozen, isAtDefault, persistDials])

  const handleSyncIdentity = useCallback(async () => {
    if (!freeze.guardAction('对齐称呼')) return
    try {
      const res = await api.syncPersonaIdentity(true)
      syncIdentityCooldown.trigger()
      notify.success(`称呼已对齐为「${res.name}」`, {
        description: '名片与自我介绍已更新，原有版本已自动留档。',
      })
      await Promise.allSettled([Promise.resolve(onRefreshIdentity?.()), loadHeroMeta()])
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('对齐称呼失败', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
      throw err
    }
  }, [freeze, loadHeroMeta, onRefreshIdentity, syncIdentityCooldown])

  const handleReflectPersona = useCallback(async () => {
    if (reflecting || polishPersonaCooldown.active) return
    if (!freeze.guardAction('唤醒自省')) return
    setReflecting(true)
    try {
      await api.dispatchKnowledgeTidy('polish-persona')
      polishPersonaCooldown.trigger()
      setReflectOpen(false)
      notify.success(`${resolvedName} 已开始自省`, {
        description: '正在静心回顾近期的表达与分寸，稍后会自动消化进性格与记忆里。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('暂时没能唤醒自省', {
        description: err instanceof Error ? err.message : '请稍后重试',
      })
    } finally {
      setReflecting(false)
    }
  }, [freeze, polishPersonaCooldown, reflecting, resolvedName])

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
    : `性格标尺 · ${formatDialsSummary(values)}`

  const reflectTriggerStatus = polishPersonaCooldown.active
    ? `自省中 · ${polishPersonaCooldown.remainingSec}s`
    : '静心回顾'

  const reflectTooltip = freeze.isFrozen
    ? freeze.freezeTooltip
    : `让 ${resolvedName} 静下来回顾近期的表达习惯与分寸`

  const dreamTooltip = latestReport
    ? `${resolvedName} 最近在 ${formatRelativeTime(latestReport.started_at_ms)} 做过一场梦`
    : `夜深安静时，${resolvedName} 会像人一样做一场梦`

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
                    名称待对齐
                  </StatusPill>
                  <PopConfirm
                    align="start"
                    title={`把称呼对齐为「${targetSyncName}」？`}
                    description={`会将 ${resolvedName} 的名片和自我介绍更新为最新 Slack 昵称，原有内容会自动留档，你的自定义习惯完整保留。`}
                    confirmLabel="确认对齐"
                    confirmingLabel="对齐中…"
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
                            : '一键对齐'}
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
            </div>

            <p className="m-0 text-xs text-muted-foreground">
              {hostModeEnabled ? '数字主理人 · 主人模式' : '数字员工分身'}
            </p>

            {driftDetected && (
              <div className="flex items-start gap-1.5 pt-0.5 text-[11px] leading-snug text-amber-ink">
                <RiErrorWarningLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                <span>
                  检测到自我介绍中的称呼还是旧名字，建议一键对齐为「{targetSyncName}」。
                </span>
              </div>
            )}
          </div>
        </div>

        {/* Right: Cohesive Interactive Motion Pills with Floating Radix Popovers */}
        <div className="flex flex-wrap items-center gap-2 lg:shrink-0">
          {/* Pill 1: Persona Dials Trigger & Popover */}
          <PopoverPrimitive.Root
            open={dialsOpen}
            onOpenChange={(nextOpen) => {
              if (!nextOpen) flushSliderCommit()
              setDialsOpen(nextOpen)
            }}
          >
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
                    {savingDials && (
                      <span className="font-mono text-[10.5px] text-muted-foreground">同步中…</span>
                    )}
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

          {/* Pill 2: Self-Reflection Trigger & Popover */}
          <PopoverPrimitive.Root open={reflectOpen} onOpenChange={setReflectOpen}>
            <MossTooltip side="bottom" align="end" content={reflectTooltip} disabled={reflectOpen}>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  data-slot="profile-reflect-trigger"
                  aria-label={`打开 ${resolvedName} 的自省面板，${reflectTriggerStatus}`}
                  className="group inline-flex h-10 cursor-pointer items-center gap-2.5 rounded-[var(--r-control)] border border-primary-border/55 bg-primary-soft/45 px-3 text-left text-primary-ink transition-[border-color,background-color,box-shadow] duration-150 hover:border-primary-border hover:bg-primary-soft/75 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus data-[state=open]:border-primary-border data-[state=open]:bg-primary-soft/85 data-[state=open]:shadow-[var(--shadow-sm)]"
                >
                  <span
                    aria-hidden="true"
                    className="inline-flex size-6.5 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-primary-border/60 bg-card/95 text-primary-ink shadow-[var(--shadow-sm)]"
                  >
                    <RiQuillPenLine className="size-3.5" aria-hidden="true" />
                  </span>

                  <div className="min-w-0">
                    <div className="text-[10px] font-medium leading-none text-primary-ink/75">
                      自省
                    </div>
                    <div className="mt-0.5 truncate text-xs font-semibold leading-tight text-foreground tabular-nums">
                      {reflectTriggerStatus}
                    </div>
                  </div>

                  <RiArrowDownSLine
                    className="size-3.5 shrink-0 text-primary-ink/70 transition-transform duration-200 group-data-[state=open]:rotate-180 motion-reduce:transition-none"
                    aria-hidden="true"
                  />
                </button>
              </PopoverPrimitive.Trigger>
            </MossTooltip>

            <PopoverPrimitive.Portal>
              <PopoverPrimitive.Content
                {...NON_INPUT_POPOVER_FOCUS_PROPS}
                data-slot="profile-reflect-popover"
                align="end"
                sideOffset={8}
                collisionPadding={12}
                className="console-popover-surface relative z-50 w-[316px] max-w-[calc(100dvw-1.5rem)] overflow-hidden rounded-[var(--r-panel)] border border-border bg-popover p-4 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
              >
                {/* Soft warm ambient top glow */}
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute -top-10 -left-8 h-24 w-44 rounded-full bg-primary-soft/55 blur-2xl dark:bg-primary-soft/25"
                />

                {/* Calm Header */}
                <div className="relative flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      aria-hidden="true"
                      className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-primary-border/65 bg-primary-soft text-primary-ink"
                    >
                      <RiQuillPenLine className="size-3.5" aria-hidden="true" />
                    </span>
                    <span className="truncate text-[13px] font-bold tracking-[-0.01em] text-foreground">
                      让 {resolvedName} 自省一次
                    </span>
                  </div>

                  <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-primary-border/60 bg-primary-soft/75 px-2 py-0.5 text-[10.5px] font-medium text-primary-ink tabular-nums">
                    <span
                      aria-hidden="true"
                      className={cn(
                        'size-1.5 rounded-full bg-primary',
                        polishPersonaCooldown.active && 'dot-live motion-reduce:animate-none',
                      )}
                    />
                    <span>
                      {polishPersonaCooldown.active
                        ? `自省中 · ${polishPersonaCooldown.remainingSec}s`
                        : '随时可做'}
                    </span>
                  </span>
                </div>

                {/* Warm Humanized Narrative */}
                <p className="relative mt-2.5 mb-0 text-[11.5px] leading-relaxed text-muted-foreground">
                  给 {resolvedName}{' '}
                  一点安静时间，回看近期的对话习惯、相处分寸和自我表达，把不够自然的地方悄悄调顺。
                </p>

                {/* Quiet Reassurance Note */}
                <div className="relative mt-3 flex items-start gap-2 rounded-[var(--r-control)] border border-border/80 bg-surface-stage/75 px-3 py-2 text-[11.5px] leading-relaxed text-muted-foreground">
                  <RiShieldCheckLine
                    className="mt-0.5 size-3.5 shrink-0 text-moss"
                    aria-hidden="true"
                  />
                  <span>会守住核心安全底线，不会改动重要原则，调整前自动留档。</span>
                </div>

                {/* Footer Actions */}
                <div className="relative mt-3.5 flex items-center justify-end gap-2 border-t border-border/75 pt-2.5">
                  <button
                    type="button"
                    disabled={reflecting}
                    onClick={() => setReflectOpen(false)}
                    className="inline-flex h-7.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border-control bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-surface-stage focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    data-slot="profile-reflect-confirm-btn"
                    disabled={reflecting || polishPersonaCooldown.active || freeze.isFrozen}
                    onClick={() => void handleReflectPersona()}
                    className="inline-flex h-7.5 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3 text-xs font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-colors hover:bg-primary-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RiQuillPenLine className="size-3.5 shrink-0" aria-hidden="true" />
                    <span className="tabular-nums">
                      {reflecting
                        ? '唤醒中…'
                        : polishPersonaCooldown.active
                          ? `自省中 · ${polishPersonaCooldown.remainingSec}s`
                          : '开始自省'}
                    </span>
                  </button>
                </div>
              </PopoverPrimitive.Content>
            </PopoverPrimitive.Portal>
          </PopoverPrimitive.Root>

          {/* Pill 3: Ambient Nocturnal Dreaming (Strictly Read-Only, Zero Settings) */}
          <PopoverPrimitive.Root open={dreamOpen} onOpenChange={setDreamOpen}>
            <MossTooltip side="bottom" align="end" content={dreamTooltip} disabled={dreamOpen}>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  data-slot="profile-dream-trigger"
                  aria-label={`查看 ${resolvedName} 的夜间梦境，${dreamTriggerStatus}`}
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
                      夜间梦境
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
                      {resolvedName} 的梦境
                    </span>
                  </div>

                  <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-indigo-border/60 bg-indigo-soft/75 px-2 py-0.5 text-[10.5px] font-medium text-indigo-ink">
                    <span
                      aria-hidden="true"
                      className="dot-live bg-indigo motion-reduce:animate-none"
                    />
                    <span>每晚好梦</span>
                  </span>
                </div>

                {/* Warm Humanized Narrative */}
                <p className="relative mt-2.5 mb-0 text-[11.5px] leading-relaxed text-muted-foreground">
                  像人一样，{resolvedName}{' '}
                  会在夜深无人打扰时做一场梦——把白天的对话、相处默契和零散记忆慢慢消化，悄悄长进记忆与性格里。
                </p>

                {/* Latest Dream Note (Read-Only Frosted Preview) */}
                <div
                  data-slot="profile-dream-trace"
                  className="relative mt-3 rounded-[var(--r-control)] border border-border/80 bg-surface-stage/75 px-3 py-2.5"
                >
                  <div className="flex items-center justify-between gap-2 text-[10.5px]">
                    <span className="font-medium text-muted-foreground">最近一场梦</span>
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
                      今晚夜深人静时，会做它的第一场梦。
                    </p>
                  )}
                </div>

                {/* Subtle Footer Link to Memory & Persona */}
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
                    <span>看看它的记忆与性格</span>
                    <RiArrowRightLine className="size-3.5" aria-hidden="true" />
                  </button>
                  {dream?.state.total_runs ? (
                    <span className="font-mono text-[10.5px] text-subtle tabular-nums">
                      做过 {dream.state.total_runs} 场梦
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
