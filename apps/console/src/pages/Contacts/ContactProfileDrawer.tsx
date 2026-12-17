import {
  RiAddLine,
  RiCheckLine,
  RiCloseLine,
  RiGlobalLine,
  RiMentalHealthLine,
  RiPriceTag3Line,
  RiSave3Line,
  RiSparklingLine,
  RiTimeLine,
  RiTranslate2,
} from '@remixicon/react'
import { useEffect, useMemo, useState, type KeyboardEvent } from 'react'
import { DetailSheet, MossTooltip, StatusPill, type StatusPillTone } from '../../components/larry-ui'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { api } from '../../lib/api'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type {
  ContactColleague,
  ContactLocalTime,
  ContactProfileUpdateInput,
} from '../../lib/types'
import { MemberAvatar } from './MemberAvatar'

export interface LanguagePreset {
  code: string
  label: string
  shortLabel: string
}

export const LANGUAGE_PRESETS: readonly LanguagePreset[] = [
  { code: 'zh', label: '中文', shortLabel: '中文' },
  { code: 'en', label: 'English', shortLabel: 'English' },
  { code: 'ja', label: '日本語', shortLabel: '日本語' },
  { code: 'ko', label: '한국어', shortLabel: '한국어' },
  { code: 'zh-TW', label: '繁體', shortLabel: '繁體' },
]

export interface TimezonePreset {
  iana: string
  label: string
  offsetLabel: string
  offsetSecs: number
}

export const TIMEZONE_PRESETS: readonly TimezonePreset[] = [
  { iana: 'Asia/Shanghai', label: '北京 / 上海', offsetLabel: 'UTC+8', offsetSecs: 8 * 3600 },
  { iana: 'Asia/Tokyo', label: '东京', offsetLabel: 'UTC+9', offsetSecs: 9 * 3600 },
  {
    iana: 'America/Los_Angeles',
    label: '洛杉矶',
    offsetLabel: 'UTC-8',
    offsetSecs: -8 * 3600,
  },
  { iana: 'America/New_York', label: '纽约', offsetLabel: 'UTC-5', offsetSecs: -5 * 3600 },
  { iana: 'Europe/London', label: '伦敦', offsetLabel: 'UTC', offsetSecs: 0 },
  { iana: 'UTC', label: 'UTC', offsetLabel: 'UTC', offsetSecs: 0 },
]

export const MBTI_TYPES = [
  'INTJ',
  'INTP',
  'ENTJ',
  'ENTP',
  'INFJ',
  'INFP',
  'ENFJ',
  'ENFP',
  'ISTJ',
  'ISFJ',
  'ESTJ',
  'ESFJ',
  'ISTP',
  'ISFP',
  'ESTP',
  'ESFP',
] as const

export type MbtiVariant = '' | 'A' | 'T'

export const AGENT_QUICK_TAGS = [
  'agent:chief',
  'agent:leader',
  'agent:worker',
  'agent:watcher',
] as const

export const HUMAN_QUICK_TAGS = ['决策人', '开发', '产品', '设计'] as const

const KNOWN_TZ_OFFSETS: Readonly<Record<string, number>> = {
  UTC: 0,
  'Etc/UTC': 0,
  GMT: 0,
  'Europe/London': 0,
  'Europe/Paris': 3600,
  'Europe/Berlin': 3600,
  'Europe/Amsterdam': 3600,
  'Europe/Zurich': 3600,
  'Europe/Helsinki': 2 * 3600,
  'Europe/Athens': 2 * 3600,
  'Europe/Moscow': 3 * 3600,
  'Asia/Riyadh': 3 * 3600,
  'Asia/Dubai': 4 * 3600,
  'Asia/Kolkata': 5 * 3600 + 1800,
  'Asia/Calcutta': 5 * 3600 + 1800,
  'Asia/Bangkok': 7 * 3600,
  'Asia/Ho_Chi_Minh': 7 * 3600,
  'Asia/Jakarta': 7 * 3600,
  'Asia/Shanghai': 8 * 3600,
  'Asia/Chongqing': 8 * 3600,
  'Asia/Hong_Kong': 8 * 3600,
  'Asia/Taipei': 8 * 3600,
  'Asia/Singapore': 8 * 3600,
  'Asia/Kuala_Lumpur': 8 * 3600,
  'Asia/Manila': 8 * 3600,
  'Australia/Perth': 8 * 3600,
  'Asia/Tokyo': 9 * 3600,
  'Asia/Seoul': 9 * 3600,
  'Australia/Sydney': 10 * 3600,
  'Australia/Melbourne': 10 * 3600,
  'Pacific/Auckland': 12 * 3600,
  'America/Los_Angeles': -8 * 3600,
  'America/Vancouver': -8 * 3600,
  'US/Pacific': -8 * 3600,
  'America/Denver': -7 * 3600,
  'US/Mountain': -7 * 3600,
  'America/Chicago': -6 * 3600,
  'US/Central': -6 * 3600,
  'America/New_York': -5 * 3600,
  'America/Toronto': -5 * 3600,
  'US/Eastern': -5 * 3600,
  'America/Sao_Paulo': -3 * 3600,
}

const SAVE_TOAST_ID = 'contact-profile-saved'

export function formatLanguageLabel(code: string | null | undefined): string {
  const clean = (code ?? '').trim()
  if (!clean) return ''
  const lower = clean.toLowerCase()
  const matched = LANGUAGE_PRESETS.find((p) => p.code.toLowerCase() === lower)
  if (matched) return matched.shortLabel
  if (lower === 'zh-cn' || lower === 'zh_cn') return '中文'
  if (lower === 'zh-hk' || lower === 'zh_tw') return '繁體'
  if (lower === 'en-us' || lower === 'en-gb') return 'English'
  if (lower === 'fr') return 'Français'
  if (lower === 'de') return 'Deutsch'
  if (lower === 'es') return 'Español'
  return clean
}

export function inferClientTzOffsetSecs(timezone: string | null | undefined): number | null {
  const tz = (timezone ?? '').trim()
  if (!tz) return null
  if (Object.prototype.hasOwnProperty.call(KNOWN_TZ_OFFSETS, tz)) {
    return KNOWN_TZ_OFFSETS[tz]!
  }
  const upper = tz.toUpperCase()
  const rest = upper.startsWith('UTC')
    ? upper.slice(3)
    : upper.startsWith('GMT')
      ? upper.slice(3)
      : null
  if (rest === null) return null
  if (rest === '') return 0
  const m = /^([+-])(\d{1,2})(?::(\d{2}))?$/.exec(rest)
  if (!m) return null
  const sign = m[1] === '-' ? -1 : 1
  const h = Number.parseInt(m[2]!, 10)
  const mins = m[3] ? Number.parseInt(m[3], 10) : 0
  if (h > 14 || mins > 59) return null
  return sign * (h * 3600 + mins * 60)
}

export function formatClientUtcOffset(offsetSecs: number): string {
  if (offsetSecs === 0) return 'UTC'
  const sign = offsetSecs >= 0 ? '+' : '-'
  const abs = Math.abs(offsetSecs)
  const h = Math.floor(abs / 3600)
  const m = Math.floor((abs % 3600) / 60)
  return m === 0 ? `UTC${sign}${h}` : `UTC${sign}${h}:${String(m).padStart(2, '0')}`
}

export function computeLiveLocalTime(
  tzOffsetSecs: number | null | undefined,
  timezone: string | null | undefined,
  nowMs = Date.now(),
): ContactLocalTime | null {
  const offset =
    typeof tzOffsetSecs === 'number' && Number.isFinite(tzOffsetSecs)
      ? tzOffsetSecs
      : inferClientTzOffsetSecs(timezone)
  if (offset === null) return null
  const nowUnixSecs = Math.floor(nowMs / 1000)
  const secsInDay = (((nowUnixSecs + offset) % 86400) + 86400) % 86400
  const hour = Math.floor(secsInDay / 3600)
  const minute = Math.floor((secsInDay % 3600) / 60)
  const minsTotal = hour * 60 + minute
  const period =
    minsTotal >= 9 * 60 && minsTotal < 19 * 60
      ? 'working'
      : minsTotal >= 19 * 60 && minsTotal < 22 * 60 + 30
        ? 'evening'
        : 'off_hours'
  return {
    hhmm: `${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`,
    offset_label: formatClientUtcOffset(offset),
    period,
    hour,
  }
}

export function formatLocalPeriodMeta(period: string | null | undefined): {
  label: string
  tone: StatusPillTone
  pillClass: string
} {
  switch (period) {
    case 'working':
      return {
        label: '工作时间',
        tone: 'moss',
        pillClass: 'border-moss-border/75 bg-moss-soft/75 text-moss-ink hover:border-moss',
      }
    case 'evening':
      return {
        label: '晚间',
        tone: 'neutral',
        pillClass:
          'border-border bg-muted/80 text-muted-foreground hover:border-border-control hover:text-foreground',
      }
    default:
      return {
        label: '深夜勿扰',
        tone: 'crimson',
        pillClass:
          'border-crimson-border/75 bg-crimson-soft/75 text-crimson-ink hover:border-crimson',
      }
  }
}

export function formatPresenceMeta(presence: string | null | undefined): {
  label: string
  dotClass: string
  tone: StatusPillTone
} {
  switch ((presence ?? '').toLowerCase()) {
    case 'active':
    case 'online':
      return {
        label: '在线',
        dotClass: 'bg-moss ring-card',
        tone: 'moss',
      }
    case 'away':
      return {
        label: '离开',
        dotClass: 'bg-amber ring-card',
        tone: 'amber',
      }
    case 'offline':
      return {
        label: '离线',
        dotClass: 'bg-muted ring-border-control',
        tone: 'neutral',
      }
    default:
      return {
        label: '状态未知',
        dotClass: 'bg-muted ring-border-control',
        tone: 'neutral',
      }
  }
}

export function isInferredMbti(confidence: string | null | undefined): boolean {
  return confidence === 'low' || confidence === 'medium'
}

export function formatMbtiConfidenceLabel(confidence: string | null | undefined): string {
  switch (confidence) {
    case 'confirmed':
      return '已确认'
    case 'high':
      return '高置信'
    case 'medium':
      return '中置信 · 推测'
    case 'low':
      return '低置信 · 推测'
    default:
      return '已设定'
  }
}

function splitMbti(raw: string | null | undefined): { base: string; variant: MbtiVariant } {
  const clean = (raw ?? '').trim().toUpperCase()
  if (!clean) return { base: '', variant: '' }
  const [base, suffix] = clean.split('-')
  const variant: MbtiVariant = suffix === 'A' || suffix === 'T' ? suffix : ''
  return { base: base ?? '', variant }
}

export interface ContactProfileDrawerProps {
  person: ContactColleague | null
  open: boolean
  onOpenChange: (open: boolean) => void
  onSaved: (updated: ContactColleague) => void
}

export function ContactProfileDrawer({
  person,
  open,
  onOpenChange,
  onSaved,
}: Readonly<ContactProfileDrawerProps>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()

  const [language, setLanguage] = useState('')
  const [timezone, setTimezone] = useState('')
  const [mbtiBase, setMbtiBase] = useState('')
  const [mbtiVariant, setMbtiVariant] = useState<MbtiVariant>('')
  const [mbtiNotes, setMbtiNotes] = useState('')
  const [mbtiTouched, setMbtiTouched] = useState(false)
  const [tags, setTags] = useState<string[]>([])
  const [tagDraft, setTagDraft] = useState('')
  const [role, setRole] = useState('')
  const [saving, setSaving] = useState(false)
  const [clockNowMs, setClockNowMs] = useState(() => Date.now())

  useEffect(() => {
    if (!person || !open) return
    setLanguage(person.language ?? '')
    setTimezone(person.timezone ?? '')
    const parsedMbti = splitMbti(person.mbti)
    setMbtiBase(parsedMbti.base)
    setMbtiVariant(parsedMbti.variant)
    setMbtiNotes(person.mbti_notes ?? '')
    setMbtiTouched(false)
    setTags([...(person.tags ?? [])])
    setTagDraft('')
    setRole(person.role && person.role !== '团队成员' ? person.role : '')
    setClockNowMs(Date.now())
  }, [person, open])

  useEffect(() => {
    if (!open || typeof window === 'undefined') return
    const timer = window.setInterval(() => {
      setClockNowMs(Date.now())
    }, 30_000)
    return () => window.clearInterval(timer)
  }, [open])

  const livePreview = useMemo(() => {
    const cleanTz = timezone.trim()
    if (!cleanTz) return null
    const useStoredOffset =
      person && cleanTz === (person.timezone ?? '').trim() ? person.tz_offset_secs : null
    return computeLiveLocalTime(useStoredOffset, cleanTz, clockNowMs)
  }, [timezone, person, clockNowMs])

  const previewPeriodMeta = useMemo(
    () => (livePreview ? formatLocalPeriodMeta(livePreview.period) : null),
    [livePreview],
  )

  const addTagValue = (raw: string) => {
    const pieces = raw
      .split(',')
      .map((part) => part.trim().slice(0, 32).trim())
      .filter(Boolean)
    if (pieces.length === 0) return
    setTags((prev) => {
      const next = [...prev]
      for (const piece of pieces) {
        if (next.length >= 16) break
        if (!next.some((item) => item.toLowerCase() === piece.toLowerCase())) {
          next.push(piece)
        }
      }
      return next
    })
  }

  const handleTagInputKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter' || e.key === ',') {
      e.preventDefault()
      if (tagDraft.trim()) {
        addTagValue(tagDraft)
        setTagDraft('')
      }
    } else if (e.key === 'Backspace' && tagDraft === '' && tags.length > 0) {
      setTags((prev) => prev.slice(0, -1))
    }
  }

  const handleToggleQuickTag = (tag: string) => {
    setTags((prev) => {
      const exists = prev.some((t) => t.toLowerCase() === tag.toLowerCase())
      if (exists) {
        return prev.filter((t) => t.toLowerCase() !== tag.toLowerCase())
      }
      if (prev.length >= 16) return prev
      return [...prev, tag]
    })
  }

  const handleSelectMbtiBase = (nextBase: string) => {
    setMbtiTouched(true)
    if (mbtiBase === nextBase) {
      setMbtiBase('')
      setMbtiVariant('')
      return
    }
    setMbtiBase(nextBase)
  }

  const handleClearMbti = () => {
    setMbtiTouched(true)
    setMbtiBase('')
    setMbtiVariant('')
    setMbtiNotes('')
  }

  const composedMbti = mbtiBase ? (mbtiVariant ? `${mbtiBase}-${mbtiVariant}` : mbtiBase) : null

  const handleSave = async () => {
    if (!person || saving) return
    if (!guardAction('保存同事标签')) return

    const finalTags = [...tags]
    if (tagDraft.trim()) {
      for (const piece of tagDraft
        .split(',')
        .map((p) => p.trim().slice(0, 32).trim())
        .filter(Boolean)) {
        if (finalTags.length >= 16) break
        if (!finalTags.some((t) => t.toLowerCase() === piece.toLowerCase())) {
          finalTags.push(piece)
        }
      }
    }

    const payload: ContactProfileUpdateInput = {
      tags: finalTags,
    }
    const cleanLang = language.trim()
    if (cleanLang) payload.language = cleanLang
    const cleanTz = timezone.trim()
    if (cleanTz) payload.timezone = cleanTz
    const cleanRole = role.trim()
    if (cleanRole) payload.role = cleanRole

    const hadMbti = Boolean(person.mbti)
    if (composedMbti) {
      payload.mbti = composedMbti
      if (mbtiTouched || composedMbti !== person.mbti) {
        payload.mbti_confidence = 'confirmed'
      }
      if (mbtiNotes.trim()) {
        payload.mbti_notes = mbtiNotes.trim()
      }
    } else if (hadMbti || mbtiTouched) {
      payload.mbti = null
    }

    setSaving(true)
    try {
      const res = await api.updateContactProfile(person.uid, payload)
      onSaved(res.contact)
      notify.success('已保存同事标签与画像', {
        id: SAVE_TOAST_ID,
        description: `${person.name} 的沟通语言、时区与自定义标签已生效`,
      })
      onOpenChange(false)
    } catch (err) {
      if (!isNetworkFrozenError(err)) {
        notify.error('保存同事标签失败', {
          description: err instanceof Error ? err.message : '请检查输入格式后重试',
        })
      }
    } finally {
      setSaving(false)
    }
  }

  const isAgent = person?.member_kind === 'agent'
  const presenceMeta = formatPresenceMeta(person?.presence)
  const statusLine = [person?.status_emoji, person?.status_text].filter(Boolean).join(' ')
  const primaryQuickTags = isAgent ? AGENT_QUICK_TAGS : HUMAN_QUICK_TAGS
  const secondaryQuickTags = isAgent ? HUMAN_QUICK_TAGS : AGENT_QUICK_TAGS

  return (
    <DetailSheet
      open={open && Boolean(person)}
      onOpenChange={onOpenChange}
      size="form"
      leadingIcon={person ? <MemberAvatar member={person} size="sm" /> : undefined}
      title={person ? `${person.name} · 标签与画像` : '编辑同事标签'}
      description={
        person ? (
          <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
            {person.username && <span className="font-mono">@{person.username}</span>}
            <StatusPill tone={presenceMeta.tone} size="xs" dot>
              {presenceMeta.label}
            </StatusPill>
            {statusLine && <span className="truncate text-muted-foreground">{statusLine}</span>}
          </div>
        ) : undefined
      }
      footer={
        <>
          <MossTooltip content={isFrozen ? freezeTooltip : '保存并立即生效到同事档案'}>
            <span>
              <button
                type="button"
                data-slot="contact-profile-save-btn"
                disabled={saving || isFrozen}
                onClick={() => void handleSave()}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RiSave3Line className="size-3.5" aria-hidden="true" />
                <span>{saving ? '保存中…' : '保存更改'}</span>
              </button>
            </span>
          </MossTooltip>
          <button
            type="button"
            disabled={saving}
            onClick={() => onOpenChange(false)}
            className="inline-flex h-8.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border border-border-control bg-card px-3 text-xs font-medium text-foreground transition-colors hover:bg-surface-stage disabled:cursor-not-allowed disabled:opacity-50"
          >
            取消
          </button>
        </>
      }
    >
      {person && (
        <div className="space-y-5">
          {/* 1. Required Section: Communication Language & Timezone */}
          <section
            data-slot="profile-required-section"
            className="space-y-4 rounded-[var(--r-card)] border border-border bg-card p-3.5"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                <RiGlobalLine className="size-3.5 text-primary-ink" aria-hidden="true" />
                <span>核心必填标签</span>
              </div>
              <StatusPill tone={language.trim() && timezone.trim() ? 'moss' : 'amber'} size="xs">
                {language.trim() && timezone.trim() ? '已补齐' : '建议补全'}
              </StatusPill>
            </div>

            {/* Language */}
            <div className="space-y-2">
              <label
                htmlFor="contact-language-input"
                className="flex items-center gap-1.5 text-xs font-medium text-foreground"
              >
                <RiTranslate2 className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>沟通语言</span>
                <span className="text-[11px] font-normal text-muted-foreground">
                  决定 Moss 优先使用的沟通语种
                </span>
              </label>

              <div className="flex flex-wrap gap-1.5">
                {LANGUAGE_PRESETS.map((preset) => {
                  const selected = language.trim().toLowerCase() === preset.code.toLowerCase()
                  return (
                    <button
                      key={preset.code}
                      type="button"
                      data-slot={`lang-preset-${preset.code}`}
                      onClick={() => setLanguage(preset.code)}
                      className={[
                        'inline-flex h-7 cursor-pointer items-center gap-1 rounded-full border px-2.5 text-xs font-medium transition-colors',
                        selected
                          ? 'border-primary-border bg-primary-soft text-primary-ink'
                          : 'border-border-control bg-background text-muted-foreground hover:border-primary-border/70 hover:text-foreground',
                      ].join(' ')}
                    >
                      {selected && <RiCheckLine className="size-3" aria-hidden="true" />}
                      <span>{preset.label}</span>
                      <span className="font-mono text-[10px] opacity-75">{preset.code}</span>
                    </button>
                  )
                })}
              </div>

              <input
                id="contact-language-input"
                type="text"
                value={language}
                onChange={(e) => setLanguage(e.target.value)}
                placeholder="自定义语言码，例如 fr / de / es"
                className="h-8.5 w-full rounded-[var(--r-input)] border border-border-control bg-background px-2.5 font-mono text-xs text-foreground outline-none transition-colors placeholder:font-sans placeholder:text-subtle focus:border-primary"
              />
            </div>

            {/* Timezone + Live Local Clock Preview */}
            <div className="space-y-2 border-t border-border/70 pt-3.5">
              <label
                htmlFor="contact-timezone-input"
                className="flex items-center gap-1.5 text-xs font-medium text-foreground"
              >
                <RiTimeLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>所在时区</span>
                <span className="text-[11px] font-normal text-muted-foreground">
                  避免非工作时段打扰同事
                </span>
              </label>

              <div className="flex flex-wrap gap-1.5">
                {TIMEZONE_PRESETS.map((preset) => {
                  const selected = timezone.trim() === preset.iana
                  return (
                    <button
                      key={preset.iana}
                      type="button"
                      data-slot={`tz-preset-${preset.iana}`}
                      onClick={() => setTimezone(preset.iana)}
                      className={[
                        'inline-flex h-7 cursor-pointer items-center gap-1 rounded-full border px-2.5 text-[11.5px] font-medium transition-colors',
                        selected
                          ? 'border-primary-border bg-primary-soft text-primary-ink'
                          : 'border-border-control bg-background text-muted-foreground hover:border-primary-border/70 hover:text-foreground',
                      ].join(' ')}
                    >
                      {selected && <RiCheckLine className="size-3" aria-hidden="true" />}
                      <span>{preset.label}</span>
                      <span className="font-mono text-[10px] opacity-75">{preset.offsetLabel}</span>
                    </button>
                  )
                })}
              </div>

              <input
                id="contact-timezone-input"
                type="text"
                value={timezone}
                onChange={(e) => setTimezone(e.target.value)}
                placeholder="输入 IANA 时区（如 Asia/Singapore）或 UTC+8"
                className="h-8.5 w-full rounded-[var(--r-input)] border border-border-control bg-background px-2.5 font-mono text-xs text-foreground outline-none transition-colors placeholder:font-sans placeholder:text-subtle focus:border-primary"
              />

              {livePreview && previewPeriodMeta ? (
                <div
                  data-slot="timezone-live-preview"
                  className="flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage/75 px-3 py-2 text-xs"
                >
                  <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                    <RiTimeLine className="size-3.5 text-foreground" aria-hidden="true" />
                    <span>实时当地时间</span>
                  </span>
                  <div className="flex items-center gap-2">
                    <span className="font-mono font-semibold text-foreground tabular-nums">
                      {livePreview.hhmm}
                    </span>
                    <StatusPill tone={previewPeriodMeta.tone} size="xs">
                      {previewPeriodMeta.label}
                    </StatusPill>
                    <span className="font-mono text-[10.5px] text-subtle">
                      {livePreview.offset_label}
                    </span>
                  </div>
                </div>
              ) : timezone.trim() ? (
                <p className="m-0 text-[11px] text-muted-foreground">
                  将保存自定义时区「{timezone.trim()}」（标准 IANA 或 UTC±H 格式可自动推算当地时间）
                </p>
              ) : null}
            </div>
          </section>

          {/* 2. Optional Evolving MBTI Section */}
          <section
            data-slot="profile-mbti-section"
            className="space-y-3 rounded-[var(--r-card)] border border-border bg-card p-3.5"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                <RiMentalHealthLine className="size-3.5 text-indigo-ink" aria-hidden="true" />
                <span>MBTI 沟通画像</span>
                <span className="text-[11px] font-normal text-muted-foreground">可选</span>
              </div>

              <div className="flex items-center gap-1.5">
                {composedMbti ? (
                  <StatusPill
                    tone={
                      mbtiTouched || composedMbti !== person.mbti
                        ? 'indigo'
                        : isInferredMbti(person.mbti_confidence)
                          ? 'amber'
                          : 'indigo'
                    }
                    size="xs"
                    mono
                  >
                    {composedMbti} ·{' '}
                    {mbtiTouched || composedMbti !== person.mbti
                      ? '保存后已确认'
                      : formatMbtiConfidenceLabel(person.mbti_confidence)}
                  </StatusPill>
                ) : (
                  <StatusPill tone="neutral" size="xs">
                    未设定
                  </StatusPill>
                )}

                {composedMbti && (
                  <button
                    type="button"
                    data-slot="mbti-clear-btn"
                    onClick={handleClearMbti}
                    className="inline-flex h-5.5 cursor-pointer items-center gap-0.5 rounded-[var(--r-micro)] border border-border bg-background px-1.5 text-[10.5px] text-muted-foreground transition-colors hover:border-crimson-border hover:bg-crimson-soft hover:text-crimson-ink"
                  >
                    <RiCloseLine className="size-3" aria-hidden="true" />
                    <span>清空</span>
                  </button>
                )}
              </div>
            </div>

            {person.mbti && isInferredMbti(person.mbti_confidence) && !mbtiTouched && (
              <div className="flex items-start gap-2 rounded-[var(--r-control-sm)] border border-dashed border-indigo-border/80 bg-indigo-soft/45 px-2.5 py-2 text-[11.5px] leading-relaxed text-indigo-ink">
                <RiSparklingLine className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
                <div>
                  Moss 基于历史对话推测为 <strong className="font-mono">{person.mbti}</strong>（
                  {formatMbtiConfidenceLabel(person.mbti_confidence)}
                  ）。如准确，点击保存即可确认为「已确认」。
                </div>
              </div>
            )}

            <div className="grid grid-cols-4 gap-1.5" role="group" aria-label="选择 16 型 MBTI">
              {MBTI_TYPES.map((code) => {
                const selected = mbtiBase === code
                return (
                  <button
                    key={code}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => handleSelectMbtiBase(code)}
                    className={[
                      'inline-flex h-7.5 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] border font-mono text-xs font-semibold transition-colors',
                      selected
                        ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                        : 'border-border-control bg-background text-muted-foreground hover:border-indigo-border/70 hover:text-foreground',
                    ].join(' ')}
                  >
                    {code}
                  </button>
                )
              })}
            </div>

            {mbtiBase && (
              <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
                <span className="text-[11px] text-muted-foreground">人格变体（可选）</span>
                <div className="flex items-center gap-1.5">
                  {(
                    [
                      { value: '' as MbtiVariant, label: '不区分' },
                      { value: 'A' as MbtiVariant, label: '-A 笃定' },
                      { value: 'T' as MbtiVariant, label: '-T 敏感' },
                    ] as const
                  ).map((opt) => (
                    <button
                      key={opt.value || 'none'}
                      type="button"
                      onClick={() => {
                        setMbtiTouched(true)
                        setMbtiVariant(opt.value)
                      }}
                      className={[
                        'inline-flex h-6.5 cursor-pointer items-center rounded-full border px-2.5 text-[11px] font-medium transition-colors',
                        mbtiVariant === opt.value
                          ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                          : 'border-border-control bg-background text-muted-foreground hover:text-foreground',
                      ].join(' ')}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>
              </div>
            )}

            <div className="space-y-1.5">
              <label
                htmlFor="contact-mbti-notes-input"
                className="block text-[11.5px] font-medium text-muted-foreground"
              >
                沟通偏好观察 / 证据备注
              </label>
              <input
                id="contact-mbti-notes-input"
                type="text"
                value={mbtiNotes}
                disabled={!mbtiBase}
                onChange={(e) => setMbtiNotes(e.target.value)}
                placeholder={
                  mbtiBase
                    ? '例如：偏好结论先行、直给关键数字与权衡'
                    : '先选择 MBTI 类型后可记录沟通观察'
                }
                className="h-8.5 w-full rounded-[var(--r-input)] border border-border-control bg-background px-2.5 text-xs text-foreground outline-none transition-colors placeholder:text-subtle focus:border-primary disabled:cursor-not-allowed disabled:opacity-55"
              />
            </div>
          </section>

          {/* 3. Custom Tags Section */}
          <section
            data-slot="profile-tags-section"
            className="space-y-3 rounded-[var(--r-card)] border border-border bg-card p-3.5"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                <RiPriceTag3Line className="size-3.5 text-moss-ink" aria-hidden="true" />
                <span>自定义标签</span>
              </div>
              <span className="font-mono text-[10.5px] text-subtle tabular-nums">
                {tags.length}/16
              </span>
            </div>

            {tags.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {tags.map((tag) => (
                  <span
                    key={tag}
                    className="inline-flex items-center gap-1 rounded-full border border-border-control bg-surface-stage px-2.5 py-0.5 text-[11.5px] font-medium text-foreground"
                  >
                    <span className="max-w-[160px] truncate">{tag}</span>
                    <button
                      type="button"
                      aria-label={`移除标签 ${tag}`}
                      onClick={() => setTags((prev) => prev.filter((item) => item !== tag))}
                      className="inline-flex size-4 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-colors hover:bg-crimson-soft hover:text-crimson-ink"
                    >
                      <RiCloseLine className="size-3" aria-hidden="true" />
                    </button>
                  </span>
                ))}
              </div>
            )}

            <div className="flex items-center gap-1.5">
              <input
                id="contact-tags-input"
                type="text"
                value={tagDraft}
                onChange={(e) => setTagDraft(e.target.value)}
                onKeyDown={handleTagInputKeyDown}
                placeholder="输入标签后按回车或逗号添加，如 backend"
                className="h-8.5 flex-1 rounded-[var(--r-input)] border border-border-control bg-background px-2.5 text-xs text-foreground outline-none transition-colors placeholder:text-subtle focus:border-primary"
              />
              <button
                type="button"
                aria-label="添加标签"
                disabled={!tagDraft.trim() || tags.length >= 16}
                onClick={() => {
                  addTagValue(tagDraft)
                  setTagDraft('')
                }}
                className="inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border-control bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RiAddLine className="size-3.5" aria-hidden="true" />
                <span>添加</span>
              </button>
            </div>

            <div className="space-y-1.5">
              <div className="text-[11px] text-muted-foreground">快捷标签</div>
              <div className="flex flex-wrap gap-1.5">
                {[...primaryQuickTags, ...secondaryQuickTags].map((chip) => {
                  const active = tags.some((t) => t.toLowerCase() === chip.toLowerCase())
                  return (
                    <button
                      key={chip}
                      type="button"
                      onClick={() => handleToggleQuickTag(chip)}
                      className={[
                        'inline-flex h-6 cursor-pointer items-center gap-1 rounded-full border px-2 text-[11px] transition-colors',
                        active
                          ? 'border-moss-border bg-moss-soft font-medium text-moss-ink'
                          : 'border-dashed border-border-control bg-background text-muted-foreground hover:border-primary-border hover:text-foreground',
                      ].join(' ')}
                    >
                      {active ? (
                        <RiCheckLine className="size-2.5" aria-hidden="true" />
                      ) : (
                        <RiAddLine className="size-2.5" aria-hidden="true" />
                      )}
                      <span>{chip}</span>
                    </button>
                  )
                })}
              </div>
            </div>
          </section>

          {/* 4. Optional Role Title */}
          <section className="space-y-1.5 rounded-[var(--r-card)] border border-border bg-card p-3.5">
            <label
              htmlFor="contact-role-input"
              className="block text-xs font-semibold text-foreground"
            >
              岗位 / 角色补充
              <span className="ml-1.5 text-[11px] font-normal text-muted-foreground">可选</span>
            </label>
            <input
              id="contact-role-input"
              type="text"
              value={role}
              onChange={(e) => setRole(e.target.value)}
              placeholder="例如：后端架构师、产品负责人、发布协作 Agent"
              className="h-8.5 w-full rounded-[var(--r-input)] border border-border-control bg-background px-2.5 text-xs text-foreground outline-none transition-colors placeholder:text-subtle focus:border-primary"
            />
          </section>
        </div>
      )}
    </DetailSheet>
  )
}
