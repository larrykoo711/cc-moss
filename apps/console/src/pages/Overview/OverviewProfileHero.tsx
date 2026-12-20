import {
  RiArrowDownSLine,
  RiArrowRightLine,
  RiCheckLine,
  RiCpuLine,
  RiEmotionLaughLine,
  RiEqualizerLine,
  RiErrorWarningLine,
  RiFileCopyLine,
  RiFlashlightLine,
  RiHeart3Line,
  RiHeartPulseLine,
  RiMacbookLine,
  RiMoonClearFill,
  RiQuillPenLine,
  RiRefreshLine,
  RiRestartLine,
  RiScales3Line,
  RiServerLine,
  RiShieldCheckLine,
  RiSlackLine,
  RiSparkling2Fill,
  RiSparkling2Line,
  RiTerminalLine,
  type RemixiconComponentType,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import { useCapabilities } from '../../components/CapabilitiesContext'
import { MarkdownView, MossTooltip, PopConfirm, StatusPill } from '../../components/larry-ui'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../../larry-ui/hooks/use-focus-recovery'
import { api } from '../../lib/api'
import { copyWithToast } from '../../lib/clipboard'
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
  if (!report) return '夜间入梦'
  const ts = report.started_at_ms
  const clock = formatClockTime(ts, { seconds: false, emptyFallback: '' })
  if (!clock) return '夜间入梦'

  const now = new Date()
  const runDate = new Date(ts)
  const dayStartNow = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const dayStartRun = new Date(runDate.getFullYear(), runDate.getMonth(), runDate.getDate()).getTime()
  const diffDays = Math.round((dayStartNow - dayStartRun) / 86_400_000)

  if (diffDays === 0) {
    return runDate.getHours() < 10 ? `昨晚梦过 · ${clock}` : `刚梦完 · ${clock}`
  }
  if (diffDays === 1) {
    return `昨晚梦过 · ${clock}`
  }
  return `上次梦过 · ${formatShortTimestamp(ts)}`
}

let cachedHeroIdentityDrift: IdentityDriftInfo | null = null
let cachedHeroDialsInfo: PersonaDialsInfo | null = null
let cachedHeroDream: DreamPayload | null = null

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
  const caps = useCapabilities()
  const freeze = useNetworkFreeze()
  const sliderIdBase = useId()

  const [avatarFailed, setAvatarFailed] = useState(false)
  const [hostGuideOpen, setHostGuideOpen] = useState(false)
  const [hostCmdCopied, setHostCmdCopied] = useState(false)
  const hostCopyTimerRef = useRef<number | null>(null)
  const [identityDrift, setIdentityDrift] = useState<IdentityDriftInfo | null>(
    () => cachedHeroIdentityDrift,
  )
  const [dialsInfo, setDialsInfo] = useState<PersonaDialsInfo | null>(() => cachedHeroDialsInfo)
  const [dream, setDream] = useState<DreamPayload | null>(() => cachedHeroDream)

  const [dialsOpen, setDialsOpen] = useState(false)
  const [reflectOpen, setReflectOpen] = useState(false)
  const [dreamOpen, setDreamOpen] = useState(false)

  const [values, setValues] = useState<PersonaDialsValues>(() =>
    pickDialValues(cachedHeroDialsInfo),
  )
  const [savingDials, setSavingDials] = useState(false)
  const [reflecting, setReflecting] = useState(false)

  const committedRef = useRef<PersonaDialsValues>(pickDialValues(cachedHeroDialsInfo))
  const latestValuesRef = useRef<PersonaDialsValues>(pickDialValues(cachedHeroDialsInfo))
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
      const nextDrift = persona.identity_drift ?? null
      cachedHeroIdentityDrift = nextDrift
      setIdentityDrift(nextDrift)
      if (persona.dials) {
        cachedHeroDialsInfo = persona.dials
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
      cachedHeroDream = dreamRes.value
      setDream(dreamRes.value)
    }
  }, [])

  useEffect(() => {
    if (!caps.host_mode) return
    const controller = new AbortController()
    void loadHeroMeta(controller.signal)
    return () => {
      controller.abort()
    }
  }, [caps.host_mode, loadHeroMeta, refreshSeq])

  useEffect(() => {
    return () => {
      clearPendingDebounce()
      if (hostCopyTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(hostCopyTimerRef.current)
      }
    }
  }, [clearPendingDebounce])

  const handleCopyHostCmd = useCallback(async () => {
    const cmd = 'cc-moss config set moss.mode host'
    const ok = await copyWithToast(cmd, '切换命令', { detail: cmd })
    if (ok) {
      setHostCmdCopied(true)
      if (hostCopyTimerRef.current !== null) window.clearTimeout(hostCopyTimerRef.current)
      hostCopyTimerRef.current = window.setTimeout(() => setHostCmdCopied(false), 1800)
    }
  }, [])

  const resolvedName = identity?.name || identityDrift?.slack_name || botName
  const targetSyncName = identityDrift?.slack_name || resolvedName
  const driftDetected = caps.slack_enabled && Boolean(identityDrift?.detected)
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
      if (!freeze.guardAction('调整性格')) {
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
        cachedHeroDialsInfo = res.dials
        setDialsInfo(res.dials)
        if (debounceRef.current === null && dialsEqual(latestValuesRef.current, optimistic)) {
          latestValuesRef.current = nextValues
          setValues(nextValues)
        }
        const summary = formatDialsSummary(nextValues)
        if (kind.type === 'preset') {
          notify.success(`好，切换到「${kind.label}」`, {
            id: DIALS_SUCCESS_TOAST_ID,
            description: summary,
          })
        } else if (kind.type === 'reset') {
          notify.success('已恢复我默认的性格', {
            id: DIALS_SUCCESS_TOAST_ID,
            description: summary,
          })
        } else {
          notify.success('好，我记住这个节奏了', {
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
          notify.error('暂时没能记住这次调整', {
            id: DIALS_ERROR_TOAST_ID,
            description: err instanceof Error ? err.message : '稍后再试试',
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
    if (!freeze.guardAction('同步名字')) return
    try {
      const res = await api.syncPersonaIdentity(true)
      syncIdentityCooldown.trigger()
      notify.success(`好，我以后就叫「${res.name}」了`, {
        description: '名片和自我介绍已更新。',
      })
      await Promise.allSettled([Promise.resolve(onRefreshIdentity?.()), loadHeroMeta()])
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('同步名字失败', {
        description: err instanceof Error ? err.message : '稍后再试试',
      })
      throw err
    }
  }, [freeze, loadHeroMeta, onRefreshIdentity, syncIdentityCooldown])

  const handleReflectPersona = useCallback(async () => {
    if (reflecting || polishPersonaCooldown.active) return
    if (!freeze.guardAction('开始自省')) return
    setReflecting(true)
    try {
      await api.dispatchKnowledgeTidy('polish-persona')
      polishPersonaCooldown.trigger()
      setReflectOpen(false)
      notify.success('我去自省一会儿', {
        description: '整理完我会记进习惯里。',
      })
    } catch (err) {
      if (isNetworkFrozenError(err)) return
      notify.error('暂时没能开始自省', {
        description: err instanceof Error ? err.message : '稍后再试试',
      })
    } finally {
      setReflecting(false)
    }
  }, [freeze, polishPersonaCooldown, reflecting])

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
    : `我的性格 · ${formatDialsSummary(values)}`

  const reflectTriggerStatus = polishPersonaCooldown.active
    ? `自省中 · ${polishPersonaCooldown.remainingSec}s`
    : '回看表达'

  const reflectTooltip = freeze.isFrozen
    ? freeze.freezeTooltip
    : '让我静下来回看下最近的表达'

  const dreamTooltip = latestReport
    ? `我最近在 ${formatRelativeTime(latestReport.started_at_ms)} 做过梦`
    : '夜深安静时我会做梦'

  if (!caps.host_mode) {
    const DeviceIcon = caps.mesh_role === 'router' ? RiServerLine : RiMacbookLine
    const modeLabel = caps.mesh_role === 'router' ? '常驻中枢' : '管家模式'
    const hostCmd = 'cc-moss config set moss.mode host'

    return (
      <section
        data-slot="overview-profile-hero"
        data-mode="device"
        aria-label="设备节点状态"
        className="relative overflow-hidden rounded-[var(--r-panel)] border border-border bg-card px-4 py-3.5 shadow-[var(--shadow-card)] sm:px-5 sm:py-4"
      >
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-0 top-0 h-px bg-gradient-to-r from-transparent via-primary-border/65 to-transparent"
        />

        <div className="relative flex flex-col gap-3.5 lg:flex-row lg:items-center lg:justify-between">
          <div className="flex min-w-0 items-start gap-3.5 sm:items-center">
            <div className="relative flex size-[54px] shrink-0 items-center justify-center">
              <svg
                viewBox="0 0 56 56"
                className="pointer-events-none absolute -inset-[1px] size-[56px] overflow-visible"
                aria-hidden="true"
              >
                <g className="larry-orbit-cw motion-reduce:animate-none">
                  <circle cx="28" cy="28" r="27" fill="transparent" />
                  <circle
                    cx="28"
                    cy="28"
                    r="26.5"
                    fill="none"
                    stroke="var(--status-ok)"
                    strokeOpacity="0.34"
                    strokeWidth="1.1"
                    strokeDasharray="3.5 4.5"
                  />
                </g>
              </svg>
              <span className="relative inline-flex size-11 items-center justify-center rounded-[12px] border border-border bg-surface-stage text-foreground shadow-[var(--shadow-sm)]">
                <DeviceIcon className="size-5 text-primary" aria-hidden="true" />
              </span>
            </div>

            <div className="min-w-0 flex-1 space-y-1">
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="m-0 truncate font-brand text-[17px] font-bold leading-tight tracking-[-0.025em] text-foreground">
                  {resolvedName}
                </h2>
                <StatusPill tone={caps.mesh_role === 'router' ? 'indigo' : 'moss'} size="xs" dot>
                  {modeLabel}
                </StatusPill>
                {caps.mesh_configured && (
                  <StatusPill tone="neutral" size="xs">
                    P2P 互联
                  </StatusPill>
                )}
              </div>
              <p className="m-0 text-xs text-muted-foreground">
                本地会话托管、运行时体检与多机互联中枢
              </p>
            </div>
          </div>

          <div className="flex shrink-0 items-center">
            <PopoverPrimitive.Root open={hostGuideOpen} onOpenChange={setHostGuideOpen}>
              <PopoverPrimitive.Trigger asChild>
                <button
                  type="button"
                  data-slot="profile-enable-host-trigger"
                  aria-label="开启主人模式指引"
                  className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] border border-border bg-surface-stage/80 px-3 text-xs font-semibold text-foreground transition-[border-color,background-color,color,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft/55 hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.97] motion-reduce:active:scale-100 data-[state=open]:border-primary-border data-[state=open]:bg-primary-soft/65 data-[state=open]:text-primary-ink"
                >
                  <RiSparkling2Line className="size-3.5 text-primary" aria-hidden="true" />
                  <span>开启主人模式</span>
                  <RiArrowDownSLine
                    className="size-3.5 text-muted-foreground transition-transform duration-150 group-data-[state=open]:rotate-180 motion-reduce:transition-none"
                    aria-hidden="true"
                  />
                </button>
              </PopoverPrimitive.Trigger>

              <PopoverPrimitive.Portal>
                <PopoverPrimitive.Content
                  {...NON_INPUT_POPOVER_FOCUS_PROPS}
                  data-slot="profile-enable-host-popover"
                  align="end"
                  sideOffset={8}
                  collisionPadding={12}
                  className="console-popover-surface z-50 w-[316px] max-w-[calc(100dvw-1.5rem)] rounded-[var(--r-panel)] border border-border bg-popover p-4 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
                >
                  <div className="flex items-center gap-1.5 text-[13px] font-semibold text-foreground">
                    <RiSparkling2Line className="size-4 text-primary" aria-hidden="true" />
                    <span>开启主人模式</span>
                  </div>
                  <p className="mt-1.5 mb-0 text-xs leading-relaxed text-muted-foreground">
                    解锁任务看板、长期记忆、性格调节与夜间整理能力。
                  </p>

                  <div className="mt-3 divide-y divide-border/75 overflow-hidden rounded-[var(--r-control)] border border-border bg-surface-stage/70 text-xs">
                    <div className="flex items-center gap-2 px-3 py-2 text-muted-foreground">
                      <RiMacbookLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                      <span>
                        桌面端 <strong className="font-medium text-foreground">cc-moss › 设置</strong>
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 px-3 py-2">
                      <span className="flex min-w-0 items-center gap-1.5 font-mono text-xs text-foreground">
                        <RiTerminalLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                        <code className="truncate">{hostCmd}</code>
                      </span>
                      <MossTooltip content={hostCmdCopied ? '已复制' : '复制命令'}>
                        <button
                          type="button"
                          aria-label={`复制命令 ${hostCmd}`}
                          onClick={() => void handleCopyHostCmd()}
                          className={cn(
                            'inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                            hostCmdCopied
                              ? 'border-moss-border bg-moss-soft text-moss-ink'
                              : 'border-border bg-card text-muted-foreground hover:border-primary-border hover:text-primary-ink',
                          )}
                        >
                          {hostCmdCopied ? (
                            <RiCheckLine className="size-3.5" aria-hidden="true" />
                          ) : (
                            <RiFileCopyLine className="size-3.5" aria-hidden="true" />
                          )}
                        </button>
                      </MossTooltip>
                    </div>
                  </div>
                </PopoverPrimitive.Content>
              </PopoverPrimitive.Portal>
            </PopoverPrimitive.Root>
          </div>
        </div>
      </section>
    )
  }

  return (
    <section
      data-slot="overview-profile-hero"
      aria-label="我的档案与状态"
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
        {/* Left: Moss Identity Portrait with Live Orbital Halo */}
        <div className="flex min-w-0 items-start gap-3.5 sm:items-center">
          <div className="relative flex size-[58px] shrink-0 items-center justify-center">
            {/* Soft breathing ambient aura behind avatar */}
            <span
              aria-hidden="true"
              className="larry-core-aura pointer-events-none absolute inset-0 rounded-full motion-reduce:animate-none"
              style={{
                background:
                  'radial-gradient(circle, color-mix(in srgb, var(--brand-accent) 16%, transparent) 0%, transparent 72%)',
              }}
            />

            {/* Concentric orbital halo rings around persona portrait */}
            <svg
              viewBox="0 0 60 60"
              className="pointer-events-none absolute -inset-[1px] size-[60px] overflow-visible"
              aria-hidden="true"
            >
              <g className="larry-orbit-cw motion-reduce:animate-none">
                <circle cx="30" cy="30" r="29" fill="transparent" />
                <circle
                  cx="30"
                  cy="30"
                  r="28.5"
                  fill="none"
                  stroke="var(--brand-accent)"
                  strokeOpacity="0.34"
                  strokeWidth="1.15"
                  strokeDasharray="3.5 4.5"
                />
              </g>
              <g className="larry-orbit-ccw motion-reduce:animate-none">
                <circle cx="30" cy="30" r="26" fill="transparent" />
                <circle
                  cx="30"
                  cy="30"
                  r="25.8"
                  fill="none"
                  stroke={identity?.online ? 'var(--status-ok)' : 'var(--brand-accent)'}
                  strokeOpacity="0.46"
                  strokeWidth="1.25"
                  strokeLinecap="round"
                  strokeDasharray="22 58 12 70"
                />
                <circle
                  cx="30"
                  cy="4.2"
                  r="1.6"
                  fill={identity?.online ? 'var(--status-ok)' : 'var(--brand-accent)'}
                  fillOpacity="0.82"
                />
              </g>
            </svg>

            {showAvatarImage ? (
              <img
                src={identity?.avatar_url || '/api/v1/identity/avatar'}
                alt={resolvedName}
                onError={() => setAvatarFailed(true)}
                className="larry-media-frame relative size-12 rounded-[13px] border border-border/80 object-cover shadow-[var(--shadow-sm)]"
              />
            ) : (
              <span
                aria-hidden="true"
                className="relative inline-flex size-12 items-center justify-center rounded-[13px] border border-primary-border bg-primary-soft font-brand text-[17px] font-bold tracking-[-0.02em] text-primary-ink shadow-[var(--shadow-sm)]"
              >
                {resolveMonogram(resolvedName)}
              </span>
            )}

            {caps.slack_enabled && identity?.online && (
              <MossTooltip content="Slack 在线">
                <span
                  aria-label="Slack 在线"
                  className="absolute right-0.5 bottom-0.5 flex size-3.5 items-center justify-center"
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

              {caps.slack_enabled && identity?.slack_team && (
                <span className="inline-flex items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-xs text-muted-foreground">
                  <RiSlackLine className="size-3 shrink-0 text-subtle" aria-hidden="true" />
                  <span className="truncate">{identity.slack_team}</span>
                </span>
              )}

              {driftDetected ? (
                <>
                  <StatusPill tone="amber" size="xs" dot pulse>
                    名字待同步
                  </StatusPill>
                  <PopConfirm
                    align="start"
                    title={`把我的名字改成「${targetSyncName}」？`}
                    description="我会把名片和自我介绍一起同步过来。"
                    confirmLabel="同步"
                    confirmingLabel="同步中…"
                    onConfirm={handleSyncIdentity}
                    trigger={
                      <button
                        type="button"
                        data-slot="profile-sync-identity-btn"
                        disabled={freeze.isFrozen || syncIdentityCooldown.active}
                        className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2 text-xs font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-[background-color,transform] duration-150 ease-out hover:bg-primary-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:active:scale-100"
                      >
                        <RiRefreshLine className="size-3 shrink-0" aria-hidden="true" />
                        <span className="font-mono tabular-nums">
                          {syncIdentityCooldown.active
                            ? `${syncIdentityCooldown.remainingSec}s`
                            : '同步'}
                        </span>
                      </button>
                    }
                  />
                </>
              ) : (
                <StatusPill tone="moss" size="xs" dot>
                  {caps.slack_enabled ? '已同步 Slack' : '本地主理人'}
                </StatusPill>
              )}
            </div>

            <p className="m-0 text-xs text-muted-foreground">
              {hostModeEnabled ? '主理人模式' : '分身模式'}
            </p>

            {driftDetected && (
              <div className="flex items-start gap-1.5 pt-0.5 text-xs leading-snug text-amber-ink">
                <RiErrorWarningLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                <span>我名片里还是旧称呼，要同步成「{targetSyncName}」吗？</span>
              </div>
            )}
          </div>
        </div>

        {/* Right: Cohesive Interactive Motion Pills with Floating Radix Popovers */}
        <div className="grid grid-cols-2 gap-2 sm:flex sm:flex-wrap sm:items-center lg:shrink-0">
          {/* Pill 1: Persona Dials Trigger & Popover */}
          <PopoverPrimitive.Root
            open={dialsOpen}
            onOpenChange={(nextOpen) => {
              if (!nextOpen) flushSliderCommit()
              setDialsOpen(nextOpen)
            }}
          >
            <PopoverPrimitive.Trigger asChild>
              <MossTooltip side="bottom" align="end" content={dialsTooltip} disabled={dialsOpen}>
                <button
                  type="button"
                  data-slot="profile-dials-trigger"
                  aria-label={`调整我的性格，当前 ${activePresetLabel}`}
                  className="group inline-flex min-h-11 w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-surface-stage/75 px-3 py-1.5 text-left transition-[border-color,background-color,box-shadow,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft/45 hover:shadow-[var(--shadow-sm)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.985] data-[state=open]:border-primary-border data-[state=open]:bg-primary-soft/60 data-[state=open]:shadow-[var(--shadow-sm)] sm:w-auto sm:justify-start motion-reduce:active:scale-100"
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <span
                      aria-hidden="true"
                      className="inline-flex size-6.5 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-border/80 bg-card text-primary-ink shadow-[var(--shadow-sm)] transition-colors duration-200 group-hover:border-primary-border/75"
                    >
                      <ActivePresetIcon className="size-3.5" aria-hidden={true} />
                    </span>

                    <span className="min-w-0">
                      <span className="block text-xs font-medium leading-tight text-muted-foreground">
                        性格
                      </span>
                      <span className="block truncate text-xs font-semibold leading-tight text-foreground">
                        {activePresetLabel}
                      </span>
                    </span>
                  </span>

                  <span className="flex shrink-0 items-center gap-1.5">
                    {/* Animated 4-bar miniature audio-equalizer glyph (GPU scaleY) */}
                    <span
                      aria-hidden="true"
                      data-slot="profile-dials-equalizer"
                      className="flex h-4 items-end gap-[2.5px] px-0.5"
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
                  </span>
                </button>
              </MossTooltip>
            </PopoverPrimitive.Trigger>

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
                      我的性格
                    </span>
                    {savingDials && (
                      <span className="font-mono text-xs text-muted-foreground">同步中…</span>
                    )}
                  </div>

                  {!isAtDefault && (
                    <button
                      type="button"
                      data-slot="profile-dials-reset-btn"
                      disabled={savingDials || freeze.isFrozen}
                      onClick={handleResetDefault}
                      className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] px-2 text-xs font-medium text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-surface-stage hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-45 motion-reduce:active:scale-100"
                    >
                      <RiRestartLine className="size-3.5 shrink-0" aria-hidden="true" />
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
                          'flex cursor-pointer items-center gap-2 rounded-[var(--r-control)] border px-2.5 py-2 text-left transition-[border-color,background-color,color,transform] duration-150 ease-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:active:scale-100',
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
                          <span className="mt-0.5 block truncate text-xs leading-tight text-muted-foreground">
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
              </PopoverPrimitive.Content>
            </PopoverPrimitive.Portal>
          </PopoverPrimitive.Root>

          {/* Pill 2: Self-Reflection Trigger & Popover */}
          <PopoverPrimitive.Root open={reflectOpen} onOpenChange={setReflectOpen}>
            <PopoverPrimitive.Trigger asChild>
              <MossTooltip side="bottom" align="end" content={reflectTooltip} disabled={reflectOpen}>
                <button
                  type="button"
                  data-slot="profile-reflect-trigger"
                  aria-label={`打开自省面板，${reflectTriggerStatus}`}
                  className="group inline-flex min-h-11 w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control)] border border-primary-border/55 bg-primary-soft/45 px-3 py-1.5 text-left text-primary-ink transition-[border-color,background-color,box-shadow,transform] duration-150 ease-out hover:border-primary-border hover:bg-primary-soft/75 hover:shadow-[var(--shadow-sm)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.985] data-[state=open]:border-primary-border data-[state=open]:bg-primary-soft/85 data-[state=open]:shadow-[var(--shadow-sm)] sm:w-auto sm:justify-start motion-reduce:active:scale-100"
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <span
                      aria-hidden="true"
                      className="inline-flex size-6.5 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-primary-border/60 bg-card/95 text-primary-ink shadow-[var(--shadow-sm)] transition-colors duration-200 group-hover:border-primary-border"
                    >
                      <RiQuillPenLine className="size-3.5" aria-hidden="true" />
                    </span>

                    <span className="min-w-0">
                      <span className="block text-xs font-medium leading-tight text-primary-ink/80">
                        自省
                      </span>
                      <span className="block truncate text-xs font-semibold leading-tight text-foreground tabular-nums">
                        {reflectTriggerStatus}
                      </span>
                    </span>
                  </span>

                  <RiArrowDownSLine
                    className="size-3.5 shrink-0 text-primary-ink/70 transition-transform duration-200 group-data-[state=open]:rotate-180 motion-reduce:transition-none"
                    aria-hidden="true"
                  />
                </button>
              </MossTooltip>
            </PopoverPrimitive.Trigger>

            <PopoverPrimitive.Portal>
              <PopoverPrimitive.Content
                {...NON_INPUT_POPOVER_FOCUS_PROPS}
                data-slot="profile-reflect-popover"
                align="end"
                sideOffset={8}
                collisionPadding={12}
                className="console-popover-surface relative z-50 w-[308px] max-w-[calc(100dvw-1.5rem)] overflow-hidden rounded-[var(--r-panel)] border border-border bg-popover p-4 text-popover-foreground shadow-[var(--shadow-md)] outline-none"
              >
                {/* Soft warm ambient top glow */}
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute -top-10 -left-8 h-24 w-44 rounded-full bg-primary-soft/55 blur-2xl dark:bg-primary-soft/25"
                />

                {/* Minimal First-Person Header */}
                <div className="relative flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      aria-hidden="true"
                      className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-primary-border/65 bg-primary-soft text-primary-ink"
                    >
                      <RiQuillPenLine className="size-3.5" aria-hidden="true" />
                    </span>
                    <span className="truncate text-[13px] font-bold tracking-[-0.01em] text-foreground">
                      自省
                    </span>
                  </div>

                  {polishPersonaCooldown.active && (
                    <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-primary-border/60 bg-primary-soft/75 px-2 py-0.5 text-xs font-medium text-primary-ink tabular-nums">
                      <span
                        aria-hidden="true"
                        className="size-1.5 rounded-full bg-primary dot-live motion-reduce:animate-none"
                      />
                      <span>自省中 · {polishPersonaCooldown.remainingSec}s</span>
                    </span>
                  )}
                </div>

                {/* Single-Line First-Person Prompt */}
                <p className="relative mt-2.5 mb-0 text-xs leading-relaxed text-muted-foreground">
                  回看下最近聊得顺不顺，把表达调得更自然。
                </p>

                {/* Footer Actions */}
                <div className="relative mt-3.5 flex items-center justify-end gap-2 border-t border-border/75 pt-2.5">
                  <button
                    type="button"
                    disabled={reflecting}
                    onClick={() => setReflectOpen(false)}
                    className="inline-flex h-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border-control bg-card px-2.5 text-xs font-medium text-foreground transition-[background-color,transform] duration-150 ease-out hover:bg-surface-stage focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-45 motion-reduce:active:scale-100"
                  >
                    先不用
                  </button>
                  <button
                    type="button"
                    data-slot="profile-reflect-confirm-btn"
                    disabled={reflecting || polishPersonaCooldown.active || freeze.isFrozen}
                    onClick={() => void handleReflectPersona()}
                    className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3 text-xs font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-[background-color,transform] duration-150 ease-out hover:bg-primary-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:active:scale-100"
                  >
                    <RiQuillPenLine className="size-3.5 shrink-0" aria-hidden="true" />
                    <span className="tabular-nums">
                      {reflecting
                        ? '准备中…'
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
            <PopoverPrimitive.Trigger asChild>
              <MossTooltip side="bottom" align="end" content={dreamTooltip} disabled={dreamOpen}>
                <button
                  type="button"
                  data-slot="profile-dream-trigger"
                  aria-label={`查看我的梦境，${dreamTriggerStatus}`}
                  className="group col-span-2 inline-flex min-h-11 w-full cursor-pointer items-center justify-between gap-2.5 rounded-[var(--r-control)] border border-indigo-border/60 bg-indigo-soft/65 px-3 py-1.5 text-left text-indigo-ink transition-[border-color,background-color,box-shadow,transform] duration-150 ease-out hover:border-indigo-border hover:bg-indigo-soft hover:shadow-[var(--shadow-sm)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.985] data-[state=open]:border-indigo-border data-[state=open]:bg-indigo-soft data-[state=open]:shadow-[var(--shadow-sm)] sm:col-span-1 sm:w-auto sm:justify-start motion-reduce:active:scale-100"
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    <span
                      aria-hidden="true"
                      className="relative inline-flex size-6.5 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-indigo-border/55 bg-card/90 text-indigo-ink shadow-[var(--shadow-sm)] transition-colors duration-200 group-hover:border-indigo-border"
                    >
                      <span className="pointer-events-none absolute -inset-1 animate-pulse rounded-full bg-indigo/20 blur-[5px] motion-reduce:animate-none" />
                      <RiMoonClearFill className="larry-err-badge relative size-3.5 motion-reduce:animate-none" />
                      <RiSparkling2Fill className="larry-err-twinkle pointer-events-none absolute -top-0.5 -right-0.5 size-2 text-indigo motion-reduce:animate-none" />
                    </span>

                    <span className="min-w-0">
                      <span className="block text-xs font-medium leading-tight text-indigo-ink/80">
                        梦境
                      </span>
                      <span className="block truncate text-xs font-semibold leading-tight text-indigo-ink tabular-nums">
                        {dreamTriggerStatus}
                      </span>
                    </span>
                  </span>

                  <RiArrowDownSLine
                    className="size-3.5 shrink-0 text-indigo-ink/70 transition-transform duration-200 group-data-[state=open]:rotate-180 motion-reduce:transition-none"
                    aria-hidden="true"
                  />
                </button>
              </MossTooltip>
            </PopoverPrimitive.Trigger>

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

                {/* Minimal First-Person Header */}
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
                      我的梦境
                    </span>
                  </div>

                  {latestReport && (
                    <span className="shrink-0 font-mono text-xs text-subtle tabular-nums">
                      {formatRelativeTime(latestReport.started_at_ms)}
                    </span>
                  )}
                </div>

                {/* Latest Dream Note (Read-Only Frosted Preview) */}
                <div
                  data-slot="profile-dream-trace"
                  className="relative mt-3 rounded-[var(--r-control)] border border-border/80 bg-surface-stage/75 px-3 py-2.5"
                >
                  {latestDigest ? (
                    <div className="max-h-[112px] overflow-y-auto overscroll-contain pr-1">
                      <MarkdownView content={latestDigest} compact maxBlocks={3} />
                    </div>
                  ) : (
                    <p className="m-0 text-xs leading-relaxed text-muted-foreground">
                      今晚安静下来，我就去做第一场梦。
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
                      onNavigate('/memory')
                    }}
                    className="inline-flex cursor-pointer items-center gap-1 rounded-[var(--r-micro)] text-xs font-medium text-brand-accent-text transition-[color,transform] duration-150 ease-out hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-focus enabled:active:scale-[0.96] motion-reduce:active:scale-100"
                  >
                    <span>看看我的记忆与性格</span>
                    <RiArrowRightLine className="size-3.5" aria-hidden="true" />
                  </button>
                  {dream?.state.total_runs ? (
                    <span className="font-mono text-xs text-subtle tabular-nums">
                      第 {dream.state.total_runs} 场梦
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
