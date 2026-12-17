import {
  RiChatSmile2Line,
  RiCheckLine,
  RiEqualizerLine,
  RiRestartLine,
  RiShieldCheckLine,
} from '@remixicon/react'
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import { MossTooltip, StatusPill } from './larry-ui'
import { useNetworkFreeze } from './NetworkContext'
import { api } from '../lib/api'
import { cn } from '../lib/cn'
import { isNetworkFrozenError } from '../lib/networkState'
import { notify } from '../lib/notify'
import type {
  PersonaDialsInfo,
  PersonaDialsValues,
  PersonaPresetOption,
  UpdatePersonaDialsInput,
} from '../lib/types'

export type PersonaDialKey = keyof PersonaDialsValues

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

const DIAL_META: readonly {
  key: PersonaDialKey
  label: string
  english: string
}[] = [
  { key: 'honesty', label: '坦率度', english: 'Honesty' },
  { key: 'humor', label: '幽默感', english: 'Humor' },
  { key: 'warmth', label: '温度', english: 'Warmth' },
  { key: 'brevity', label: '简洁度', english: 'Brevity' },
]

const SAVE_TOAST_ID = 'persona-dials-hot-applied'
const SLIDER_DEBOUNCE_MS = 320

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

function pickValues(info: PersonaDialsInfo | null | undefined): PersonaDialsValues {
  if (!info) return { ...FALLBACK_DEFAULTS }
  return {
    honesty: clampDial(info.honesty),
    humor: clampDial(info.humor),
    warmth: clampDial(info.warmth),
    brevity: clampDial(info.brevity),
  }
}

export function describeDialBand(key: PersonaDialKey, raw: number): string {
  const v = clampDial(raw)
  switch (key) {
    case 'honesty':
      if (v <= 30) return '委婉铺垫为主，给建议前先照顾情绪'
      if (v <= 70) return '坦诚与分寸并重，先说结论再温和展开'
      if (v <= 85) return '真话直给有分寸，不确定就直说，零奉承'
      return '极度坦率不绕弯，直接指出漏洞与风险'
    case 'humor':
      if (v <= 15) return '零调侃零闲聊，全程保持沉稳克制'
      if (v <= 45) return '平时稳重，顺口时偶尔抛一句轻机灵'
      if (v <= 75) return '熟人搭档式冷幽默，日常互动更轻松'
      return '爱接梗善调侃，聊天与脑暴氛围活跃'
    case 'warmth':
      if (v <= 30) return '客观理性、情绪克制，专注事实本身'
      if (v <= 60) return '友善平和，带有自然的同事礼貌与温度'
      if (v <= 85) return '大白话有同理心，赢了一起高兴，累了提醒歇会'
      return '高情绪价值与鼓励感，主动共情并积极回应'
    case 'brevity':
      if (v <= 35) return '娓娓道来、背景铺垫充分，细节一次说清'
      if (v <= 65) return '表达自然清晰，保留必要上下文不啰嗦'
      if (v <= 85) return '短句直达重点，带一句自然过渡，细节沉到文档'
      return '极简电报体，只留最核心结论与数字'
  }
}

export function composeSlackVoicePreview(dials: PersonaDialsValues): string {
  const honesty = clampDial(dials.honesty)
  const humor = clampDial(dials.humor)
  const warmth = clampDial(dials.warmth)
  const brevity = clampDial(dials.brevity)

  if (brevity >= 86) {
    const core =
      warmth >= 65
        ? '重试超时修好了，12/12 回归全绿，可以先松口气。'
        : honesty >= 86
          ? '根因是退避上限写死导致重试超时，已修，12/12 全绿。'
          : '重试超时已修复，回归 12/12 通过，可直接合入。'
    if (humor >= 46) {
      return `${core}${warmth >= 65 ? '这回接口总算不赖床了。' : '顺手把那个硬编码请出去了。'}`
    }
    return core
  }

  const opening =
    honesty >= 86
      ? '直说根因：重试超时就是退避上限被硬编码卡死了，刚已修好，12/12 回归全绿。'
      : honesty >= 71
        ? '刚把超时重试那个坑填上了，根因是退避上限偏低，12/12 回归已全绿。'
        : honesty >= 31
          ? '好消息，超时重试的问题已经定位并修好了，12/12 回归全部通过。'
          : '顺手帮你把超时重试那块理顺了，主要是退避上限稍微紧了点，现在 12/12 回归都绿啦。'

  const context =
    brevity <= 35
      ? '我顺带核对了最近三天的失败日志，确认只影响长尾请求，没有波及其他接口；改动清单也整理进交付文档了。'
      : brevity <= 65
        ? '顺便扫了近三天日志，确认没波及其他接口，改动点已记进交付记录。'
        : ''

  const wit =
    humor >= 76
      ? '这 bug 藏得还挺会挑日子，好在被咱们精准拎出来了。'
      : humor >= 46
        ? '那个硬编码总算光荣下岗了。'
        : humor >= 16
          ? '这次接口总算能按时下班了。'
          : ''

  const closing =
    warmth >= 86
      ? '辛苦盯了这么久，这下可以放心喝口水歇会儿，后面上线我继续帮你看着！'
      : warmth >= 61
        ? '忙了一阵先歇口气，后面有动静我再叫你。'
        : warmth >= 31
          ? '随时可以合入，有需要再喊我。'
          : ''

  return [opening, context, wit, closing].filter(Boolean).join('')
}

export interface PersonaDialsCardProps {
  botName?: string
  dials?: PersonaDialsInfo | null
  onSaved?: (next: PersonaDialsInfo) => void
}

export function PersonaDialsCard({
  botName = 'Moss',
  dials = null,
  onSaved,
}: Readonly<PersonaDialsCardProps>) {
  const freeze = useNetworkFreeze()
  const baseId = useId()

  const presets = useMemo(
    () => (dials?.presets && dials.presets.length > 0 ? dials.presets : FALLBACK_PRESETS),
    [dials?.presets],
  )
  const defaults = useMemo(
    () => (dials?.defaults ? dials.defaults : FALLBACK_DEFAULTS),
    [dials?.defaults],
  )

  const [values, setValues] = useState<PersonaDialsValues>(() => pickValues(dials))
  const [saving, setSaving] = useState<boolean>(false)

  const committedRef = useRef<PersonaDialsValues>(pickValues(dials))
  const latestValuesRef = useRef<PersonaDialsValues>(pickValues(dials))
  const debounceRef = useRef<number | null>(null)
  const saveSeqRef = useRef<number>(0)

  const clearPendingTimer = useCallback(() => {
    if (debounceRef.current !== null && typeof window !== 'undefined') {
      window.clearTimeout(debounceRef.current)
      debounceRef.current = null
    }
  }, [])

  useEffect(() => {
    const incoming = pickValues(dials)
    committedRef.current = incoming
    if (debounceRef.current === null) {
      latestValuesRef.current = incoming
      setValues(incoming)
    }
  }, [dials])

  useEffect(() => {
    return () => {
      clearPendingTimer()
    }
  }, [clearPendingTimer])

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

  const previewText = useMemo(() => composeSlackVoicePreview(values), [values])

  const persistDials = useCallback(
    async (payload: UpdatePersonaDialsInput, optimistic: PersonaDialsValues) => {
      if (!freeze.guardAction('调整人格标尺')) {
        setValues(committedRef.current)
        latestValuesRef.current = committedRef.current
        return
      }
      const seq = saveSeqRef.current + 1
      saveSeqRef.current = seq
      setSaving(true)
      try {
        const res = await api.updatePersonaDials(payload)
        if (seq !== saveSeqRef.current) return
        const nextValues = pickValues(res.dials)
        committedRef.current = nextValues
        latestValuesRef.current = nextValues
        setValues(nextValues)
        onSaved?.(res.dials)

        const matched =
          presets.find((p) => p.id === res.dials.preset) ?? null
        const summary = matched
          ? `${matched.archetype} · ${matched.label}`
          : `坦率 ${nextValues.honesty}% · 幽默 ${nextValues.humor}% · 温度 ${nextValues.warmth}% · 简洁 ${nextValues.brevity}%`
        notify.success('人格标尺已热生效', {
          id: SAVE_TOAST_ID,
          description: `${summary}（已写入 config.toml 与 PERSONA_DIALS.md）`,
        })
      } catch (err) {
        if (seq !== saveSeqRef.current) return
        const rollback = committedRef.current
        latestValuesRef.current = rollback
        setValues(rollback)
        if (!isNetworkFrozenError(err)) {
          notify.error('保存人格标尺失败', {
            id: SAVE_TOAST_ID,
            description:
              err instanceof Error ? err.message : `无法更新 ${optimistic.honesty}% 等标尺设置`,
          })
        }
      } finally {
        if (seq === saveSeqRef.current) {
          setSaving(false)
        }
      }
    },
    [freeze, onSaved, presets],
  )

  const scheduleDebouncedSave = useCallback(
    (next: PersonaDialsValues) => {
      clearPendingTimer()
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
    [clearPendingTimer, persistDials],
  )

  const flushSliderCommit = useCallback(() => {
    clearPendingTimer()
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
  }, [clearPendingTimer, persistDials])

  const handleSliderChange = useCallback(
    (key: PersonaDialKey, nextVal: number) => {
      if (freeze.isFrozen) return
      const clamped = clampDial(nextVal)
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
      clearPendingTimer()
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
    [clearPendingTimer, freeze.isFrozen, persistDials],
  )

  const handleResetDefault = useCallback(() => {
    if (freeze.isFrozen || isAtDefault) return
    clearPendingTimer()
    const next: PersonaDialsValues = { ...defaults }
    latestValuesRef.current = next
    setValues(next)
    void persistDials({ reset: true }, next)
  }, [clearPendingTimer, defaults, freeze.isFrozen, isAtDefault, persistDials])

  const resetTooltip = freeze.isFrozen
    ? freeze.freezeTooltip
    : isAtDefault
      ? '当前已处于 INFJ-A 校准默认值'
      : `恢复为默认标尺（${defaults.honesty}% / ${defaults.humor}% / ${defaults.warmth}% / ${defaults.brevity}%）`

  return (
    <section
      data-slot="persona-dials-card"
      aria-label="人格标尺"
      className="rounded-[var(--r-panel)] border border-border bg-card p-4 shadow-[var(--shadow-card)] md:p-5"
    >
      {/* Header Row */}
      <div className="flex flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <span
            aria-hidden="true"
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-[var(--r-control-sm)] border border-primary-border bg-primary-soft text-primary-ink"
          >
            <RiEqualizerLine className="size-3.5" />
          </span>
          <h3 className="m-0 text-[14.5px] font-bold tracking-[-0.01em] text-foreground">
            人格标尺
          </h3>
          <StatusPill tone={activePreset ? 'primary' : 'amber'} size="xs" dot>
            {activePreset ? `${activePreset.archetype} · ${activePreset.label}` : '自定义标尺'}
          </StatusPill>
          {saving && (
            <span className="font-mono text-[11px] text-muted-foreground">同步中…</span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1 rounded-[var(--r-micro)] border border-border bg-surface-stage px-2 py-1 text-[11px] text-muted-foreground">
            <RiShieldCheckLine className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
            <span>P0 故障/不可逆确认时幽默自动归 0</span>
          </span>

          <MossTooltip content={resetTooltip}>
            <span className="inline-flex">
              <button
                type="button"
                data-slot="persona-dials-reset-btn"
                disabled={isAtDefault || saving || freeze.isFrozen}
                onClick={handleResetDefault}
                className="inline-flex h-7.5 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RiRestartLine className="size-3.5 shrink-0" aria-hidden="true" />
                <span>恢复默认</span>
              </button>
            </span>
          </MossTooltip>
        </div>
      </div>

      {/* 4 One-Click Preset Pills */}
      <div
        role="group"
        aria-label="一键人格预设"
        className="mt-3.5 grid grid-cols-1 gap-2 sm:grid-cols-2 xl:grid-cols-4"
      >
        {presets.map((preset) => {
          const selected = activePreset?.id === preset.id
          const presetTip = freeze.isFrozen
            ? freeze.freezeTooltip
            : `${preset.archetype} · 坦率 ${preset.honesty}% / 幽默 ${preset.humor}% / 温度 ${preset.warmth}% / 简洁 ${preset.brevity}%`
          return (
            <MossTooltip key={preset.id} content={presetTip}>
              <button
                type="button"
                data-slot="persona-preset-btn"
                data-preset={preset.id}
                aria-pressed={selected}
                disabled={freeze.isFrozen}
                onClick={() => handlePresetSelect(preset)}
                className={cn(
                  'group flex w-full cursor-pointer flex-col gap-0.5 rounded-[var(--r-control)] border px-3 py-2 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-50',
                  selected
                    ? 'border-primary-border bg-primary-soft text-foreground shadow-[var(--shadow-sm)]'
                    : 'border-border bg-surface-stage/60 text-foreground hover:border-primary-border/75 hover:bg-primary-soft/45',
                )}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-xs font-semibold text-foreground">
                    {preset.label}
                  </span>
                  <span className="inline-flex shrink-0 items-center gap-1">
                    <span
                      className={cn(
                        'rounded-[var(--r-micro)] border px-1.5 py-0.5 font-mono text-[10px] font-semibold tracking-[0.01em]',
                        selected
                          ? 'border-primary-border bg-card text-primary-ink'
                          : 'border-border bg-card text-muted-foreground',
                      )}
                    >
                      {preset.archetype}
                    </span>
                    {selected && (
                      <RiCheckLine
                        className="size-3.5 shrink-0 text-primary-ink"
                        aria-hidden="true"
                      />
                    )}
                  </span>
                </div>
                <span className="truncate text-[11px] text-muted-foreground">
                  {preset.summary}
                </span>
              </button>
            </MossTooltip>
          )
        })}
      </div>

      {/* 4 Orthogonal Sliders (2x2 Responsive Grid) */}
      <div className="mt-3.5 grid grid-cols-1 gap-2.5 sm:grid-cols-2">
        {DIAL_META.map((dial) => {
          const current = values[dial.key]
          const inputId = `${baseId}-${dial.key}`
          const bandNote = describeDialBand(dial.key, current)
          return (
            <div
              key={dial.key}
              data-slot={`persona-dial-${dial.key}`}
              className="rounded-[var(--r-control)] border border-border/85 bg-surface-stage/50 px-3 py-2.5"
            >
              <div className="flex items-baseline justify-between gap-2">
                <label
                  htmlFor={inputId}
                  className="inline-flex items-baseline gap-1.5 text-xs font-semibold text-foreground"
                >
                  <span>{dial.label}</span>
                  <span className="font-mono text-[10.5px] font-normal text-subtle">
                    {dial.english}
                  </span>
                </label>
                <span className="font-mono text-xs font-bold tabular-nums text-primary-ink">
                  {current}%
                </span>
              </div>

              <MossTooltip content={freeze.isFrozen ? freeze.freezeTooltip : `${dial.label} ${current}%`}>
                <input
                  id={inputId}
                  type="range"
                  min={0}
                  max={100}
                  step={5}
                  value={current}
                  disabled={freeze.isFrozen}
                  aria-label={`${dial.label}（${dial.english}）`}
                  aria-valuetext={`${current}%，${bandNote}`}
                  onChange={(e) => handleSliderChange(dial.key, Number(e.target.value))}
                  onPointerUp={flushSliderCommit}
                  onTouchEnd={flushSliderCommit}
                  className="mt-2 h-1.5 w-full cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
                />
              </MossTooltip>

              <p className="mt-1.5 mb-0 truncate text-[11px] leading-snug text-muted-foreground">
                {bandNote}
              </p>
            </div>
          )
        })}
      </div>

      {/* Live Slack Voice Preview Strip */}
      <div
        data-slot="persona-dials-preview"
        className="mt-3.5 flex items-start gap-2.5 rounded-[var(--r-control)] border border-border bg-surface-stage/85 px-3 py-2.5"
      >
        <span
          aria-hidden="true"
          className="mt-0.5 inline-flex size-6 shrink-0 items-center justify-center rounded-[var(--r-micro)] border border-moss-border bg-moss-soft text-moss-ink"
        >
          <RiChatSmile2Line className="size-3.5" />
        </span>
        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex flex-wrap items-center gap-2 text-[11px]">
            <span className="font-semibold text-foreground">{botName} · Slack 实时语气预览</span>
            <span className="text-subtle">场景：修完超时重试 bug 且回归全绿</span>
          </div>
          <p className="m-0 text-xs leading-relaxed text-foreground/95">{previewText}</p>
        </div>
      </div>
    </section>
  )
}
