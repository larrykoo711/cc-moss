import {
  RiAddLine,
  RiArrowRightSLine,
  RiBrainLine,
  RiBriefcase4Line,
  RiChatQuoteLine,
  RiCheckLine,
  RiCheckboxCircleFill,
  RiCloseLine,
  RiCodeSSlashLine,
  RiCompassDiscoverLine,
  RiExpandUpDownLine,
  RiEye2Line,
  RiFlashlightLine,
  RiGlobalLine,
  RiHazeLine,
  RiLayoutGridLine,
  RiLock2Line,
  RiMapPin2Line,
  RiMoonClearLine,
  RiPaletteLine,
  RiPriceTag3Line,
  RiRestartLine,
  RiRobot2Line,
  RiSave3Line,
  RiSearchLine,
  RiSeedlingLine,
  RiShieldStarLine,
  RiSparkling2Line,
  RiSparklingLine,
  RiSunLine,
  RiTerminalBoxLine,
  RiTimeLine,
  RiTranslate2,
  RiUserSmileLine,
  RiVerifiedBadgeFill,
  RiVipCrownLine,
  type RemixiconComponentType,
} from '@remixicon/react'
import { Popover as PopoverPrimitive } from 'radix-ui'
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from 'react'
import {
  DetailSheet,
  MossTooltip,
  StatusPill,
  useComposingKeyGuard,
  type StatusPillTone,
} from '../../components/larry-ui'
import { useNetworkFreeze } from '../../components/NetworkContext'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../../larry-ui/hooks/use-focus-recovery'
import { api } from '../../lib/api'
import { cn } from '../../lib/cn'
import { isNetworkFrozenError } from '../../lib/networkState'
import { notify } from '../../lib/notify'
import type {
  ContactColleague,
  ContactLocalTime,
  ContactMbtiConfidence,
  ContactProfileUpdateInput,
} from '../../lib/types'
import {
  MBTI_CATALOG,
  MBTI_GROUPS,
  MBTI_TYPES,
  getMbtiGroupSpec,
  getMbtiMeta,
  splitMbti,
  type MbtiGroupKey,
  type MbtiVariant,
} from './mbtiCatalog'
import { MemberAvatar } from './MemberAvatar'

export { MBTI_TYPES, getMbtiGroupSpec, getMbtiMeta, type MbtiGroupKey, type MbtiVariant }

export interface LanguagePreset {
  code: string
  label: string
  shortLabel: string
  glyph: string
}

export const LANGUAGE_PRESETS: readonly LanguagePreset[] = [
  { code: 'zh', label: '中文', shortLabel: '中文', glyph: '中' },
  { code: 'en', label: 'English', shortLabel: 'EN', glyph: 'En' },
  { code: 'ja', label: '日本語', shortLabel: '日本語', glyph: 'あ' },
  { code: 'zh-en', label: '双语', shortLabel: '双语', glyph: '中/E' },
]

const EXTRA_LANGUAGE_CHIPS: readonly LanguagePreset[] = [
  { code: 'zh-TW', label: '繁體', shortLabel: '繁體', glyph: '繁' },
  { code: 'ko', label: '한국어', shortLabel: '한국어', glyph: '한' },
  { code: 'fr', label: 'Français', shortLabel: 'Français', glyph: 'Fr' },
  { code: 'de', label: 'Deutsch', shortLabel: 'Deutsch', glyph: 'De' },
  { code: 'es', label: 'Español', shortLabel: 'Español', glyph: 'Es' },
]

export interface TimezonePreset {
  iana: string
  label: string
  shortLabel: string
  offsetLabel: string
  offsetSecs: number
}

export const TIMEZONE_PRESETS: readonly TimezonePreset[] = [
  {
    iana: 'Asia/Shanghai',
    label: '北京 / 上海',
    shortLabel: '北京 +8',
    offsetLabel: 'UTC+8',
    offsetSecs: 8 * 3600,
  },
  {
    iana: 'Asia/Tokyo',
    label: '东京',
    shortLabel: '东京 +9',
    offsetLabel: 'UTC+9',
    offsetSecs: 9 * 3600,
  },
  {
    iana: 'America/Los_Angeles',
    label: '美西 · 旧金山',
    shortLabel: '美西 -8',
    offsetLabel: 'UTC-8',
    offsetSecs: -8 * 3600,
  },
  {
    iana: 'America/New_York',
    label: '美东 · 纽约',
    shortLabel: '美东 -5',
    offsetLabel: 'UTC-5',
    offsetSecs: -5 * 3600,
  },
  {
    iana: 'Europe/London',
    label: '伦敦',
    shortLabel: '伦敦 +0',
    offsetLabel: 'UTC',
    offsetSecs: 0,
  },
]

interface IanaOption {
  iana: string
  city: string
  region: string
  offsetSecs: number
}

const IANA_CATALOG: readonly IanaOption[] = [
  { iana: 'Asia/Shanghai', city: '北京 / 上海', region: '中国标准时间', offsetSecs: 8 * 3600 },
  { iana: 'Asia/Singapore', city: '新加坡', region: '新加坡时间', offsetSecs: 8 * 3600 },
  { iana: 'Asia/Hong_Kong', city: '香港', region: '香港时间', offsetSecs: 8 * 3600 },
  { iana: 'Asia/Taipei', city: '台北', region: '台北时间', offsetSecs: 8 * 3600 },
  { iana: 'Asia/Tokyo', city: '东京', region: '日本标准时间', offsetSecs: 9 * 3600 },
  { iana: 'Asia/Seoul', city: '首尔', region: '韩国标准时间', offsetSecs: 9 * 3600 },
  { iana: 'Asia/Bangkok', city: '曼谷', region: '中南半岛时间', offsetSecs: 7 * 3600 },
  { iana: 'Asia/Jakarta', city: '雅加达', region: '印尼西部时间', offsetSecs: 7 * 3600 },
  { iana: 'Asia/Kolkata', city: '班加罗尔 / 孟买', region: '印度标准时间', offsetSecs: 5 * 3600 + 1800 },
  { iana: 'Asia/Dubai', city: '迪拜', region: '海湾标准时间', offsetSecs: 4 * 3600 },
  { iana: 'Australia/Sydney', city: '悉尼', region: '澳东时间', offsetSecs: 10 * 3600 },
  { iana: 'Pacific/Auckland', city: '奥克兰', region: '新西兰时间', offsetSecs: 12 * 3600 },
  { iana: 'Europe/London', city: '伦敦', region: '格林威治时间', offsetSecs: 0 },
  { iana: 'UTC', city: 'UTC', region: '协调世界时', offsetSecs: 0 },
  { iana: 'Europe/Berlin', city: '柏林', region: '中欧时间', offsetSecs: 3600 },
  { iana: 'Europe/Paris', city: '巴黎', region: '中欧时间', offsetSecs: 3600 },
  { iana: 'Europe/Amsterdam', city: '阿姆斯特丹', region: '中欧时间', offsetSecs: 3600 },
  { iana: 'Europe/Zurich', city: '苏黎世', region: '中欧时间', offsetSecs: 3600 },
  { iana: 'America/Los_Angeles', city: '洛杉矶 / 旧金山', region: '美西太平洋时间', offsetSecs: -8 * 3600 },
  { iana: 'America/Vancouver', city: '温哥华', region: '加西太平洋时间', offsetSecs: -8 * 3600 },
  { iana: 'America/Denver', city: '丹佛', region: '美山地时间', offsetSecs: -7 * 3600 },
  { iana: 'America/Chicago', city: '芝加哥', region: '美中部时间', offsetSecs: -6 * 3600 },
  { iana: 'America/New_York', city: '纽约', region: '美东时间', offsetSecs: -5 * 3600 },
  { iana: 'America/Toronto', city: '多伦多', region: '加东时间', offsetSecs: -5 * 3600 },
  { iana: 'America/Sao_Paulo', city: '圣保罗', region: '巴西时间', offsetSecs: -3 * 3600 },
]

interface QuickTagSpec {
  value: string
  icon: RemixiconComponentType
}

export const AGENT_QUICK_TAGS = [
  'agent:chief',
  'agent:leader',
  'agent:worker',
  'agent:watcher',
] as const

export const HUMAN_QUICK_TAGS = ['决策者', '技术', '产品', '设计', '跨时区', '偏直接'] as const

const AGENT_QUICK_TAG_SPECS: readonly QuickTagSpec[] = [
  { value: 'agent:chief', icon: RiVipCrownLine },
  { value: 'agent:leader', icon: RiShieldStarLine },
  { value: 'agent:worker', icon: RiTerminalBoxLine },
  { value: 'agent:watcher', icon: RiEye2Line },
]

const HUMAN_QUICK_TAG_SPECS: readonly QuickTagSpec[] = [
  { value: '决策者', icon: RiVipCrownLine },
  { value: '技术', icon: RiCodeSSlashLine },
  { value: '产品', icon: RiLayoutGridLine },
  { value: '设计', icon: RiPaletteLine },
  { value: '跨时区', icon: RiGlobalLine },
  { value: '偏直接', icon: RiFlashlightLine },
]

const TAG_ICON_LOOKUP: ReadonlyMap<string, RemixiconComponentType> = new Map<
  string,
  RemixiconComponentType
>([
  ...AGENT_QUICK_TAG_SPECS.map((s) => [s.value.toLowerCase(), s.icon] as const),
  ...HUMAN_QUICK_TAG_SPECS.map((s) => [s.value.toLowerCase(), s.icon] as const),
  ['研发', RiCodeSSlashLine],
  ['开发', RiCodeSSlashLine],
])

interface ConfidenceOption {
  value: ContactMbtiConfidence
  label: string
  icon: RemixiconComponentType
}

const CONFIDENCE_OPTIONS: readonly ConfidenceOption[] = [
  { value: 'low', label: '初步', icon: RiSeedlingLine },
  { value: 'medium', label: '较准', icon: RiCompassDiscoverLine },
  { value: 'confirmed', label: '确认', icon: RiVerifiedBadgeFill },
]

const MBTI_VARIANT_OPTIONS: readonly { value: MbtiVariant; label: string; short: string }[] = [
  { value: '', label: '不区分', short: '通用' },
  { value: 'A', label: '-A 笃定', short: '-A' },
  { value: 'T', label: '-T 谨慎', short: '-T' },
]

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
  const matchedExtra = EXTRA_LANGUAGE_CHIPS.find((p) => p.code.toLowerCase() === lower)
  if (matchedExtra) return matchedExtra.shortLabel
  if (lower === 'zh-cn' || lower === 'zh_cn') return '中文'
  if (lower === 'zh-hk' || lower === 'zh_tw') return '繁體'
  if (lower === 'en-us' || lower === 'en-gb') return 'EN'
  if (lower === 'bilingual' || lower === 'zh-en' || lower === 'zh_en') return '双语'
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
  dotClass: string
  pillClass: string
  icon: RemixiconComponentType
  iconBoxClass: string
  iconTextClass: string
} {
  switch (period) {
    case 'working':
      return {
        label: '工作中',
        tone: 'moss',
        dotClass: 'bg-moss',
        pillClass: 'border-moss-border/75 bg-moss-soft/75 text-moss-ink hover:border-moss',
        icon: RiSunLine,
        iconBoxClass: 'bg-moss-soft text-moss-ink border-moss-border/60',
        iconTextClass: 'text-moss-ink',
      }
    case 'evening':
      return {
        label: '晚间',
        tone: 'amber',
        dotClass: 'bg-amber',
        pillClass: 'border-amber-border/75 bg-amber-soft/70 text-amber-ink hover:border-amber',
        icon: RiHazeLine,
        iconBoxClass: 'bg-amber-soft text-amber-ink border-amber-border/60',
        iconTextClass: 'text-amber-ink',
      }
    default:
      return {
        label: '非工作时间',
        tone: 'indigo',
        dotClass: 'bg-indigo',
        pillClass: 'border-indigo-border/75 bg-indigo-soft/65 text-indigo-ink hover:border-indigo',
        icon: RiMoonClearLine,
        iconBoxClass: 'bg-indigo-soft text-indigo-ink border-indigo-border/60',
        iconTextClass: 'text-indigo-ink',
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
        dotClass: 'bg-muted-foreground/45 ring-card',
        tone: 'neutral',
      }
    default:
      return {
        label: '状态未知',
        dotClass: 'bg-muted-foreground/35 ring-card',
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
      return '确认'
    case 'high':
      return '较准'
    case 'medium':
      return '较准'
    case 'low':
      return '初步'
    default:
      return '确认'
  }
}

function normalizeConfidenceStep(raw: string | null | undefined): ContactMbtiConfidence {
  if (raw === 'low') return 'low'
  if (raw === 'medium' || raw === 'high') return 'medium'
  return 'confirmed'
}

function resolveTimezoneParts(tz: string): { city: string; iana: string | null } {
  const clean = tz.trim()
  if (!clean) return { city: '', iana: null }
  const match = IANA_CATALOG.find((item) => item.iana === clean)
  if (match) return { city: match.city, iana: match.iana }
  return { city: clean, iana: null }
}

function sameTagList(a: readonly string[], b: readonly string[]): boolean {
  if (a.length !== b.length) return false
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false
  }
  return true
}

export interface ContactProfileDrawerProps {
  person: ContactColleague | null
  open: boolean
  onOpenChange: (open: boolean) => void
  onSaved: (updated: ContactColleague) => void
  onOpenPrivateNotes?: (person: ContactColleague) => void
}

export function ContactProfileDrawer({
  person,
  open,
  onOpenChange,
  onSaved,
  onOpenPrivateNotes,
}: Readonly<ContactProfileDrawerProps>) {
  const { isFrozen, freezeTooltip, guardAction } = useNetworkFreeze()
  const tagIme = useComposingKeyGuard()
  const langIme = useComposingKeyGuard()
  const tzIme = useComposingKeyGuard()

  const [language, setLanguage] = useState('')
  const [customLangDraft, setCustomLangDraft] = useState('')
  const [customLangOpen, setCustomLangOpen] = useState(false)
  const [timezone, setTimezone] = useState('')
  const [tzPickerOpen, setTzPickerOpen] = useState(false)
  const [tzSearch, setTzSearch] = useState('')
  const [mbtiBase, setMbtiBase] = useState('')
  const [mbtiVariant, setMbtiVariant] = useState<MbtiVariant>('')
  const [mbtiConfidence, setMbtiConfidence] = useState<ContactMbtiConfidence>('confirmed')
  const [mbtiNotes, setMbtiNotes] = useState('')
  const [mbtiPickerOpen, setMbtiPickerOpen] = useState(false)
  const [mbtiFilterGroup, setMbtiFilterGroup] = useState<'all' | MbtiGroupKey>('all')
  const [mbtiTouched, setMbtiTouched] = useState(false)
  const [tags, setTags] = useState<string[]>([])
  const [tagDraft, setTagDraft] = useState('')
  const [tagPopoverOpen, setTagPopoverOpen] = useState(false)
  const [role, setRole] = useState('')
  const [saving, setSaving] = useState(false)
  const [clockNowMs, setClockNowMs] = useState(() => Date.now())

  const customLangInputRef = useRef<HTMLInputElement>(null)
  const tzSearchInputRef = useRef<HTMLInputElement>(null)
  const tagInputRef = useRef<HTMLInputElement>(null)

  const hydrateFromPerson = useCallback((target: ContactColleague) => {
    const initLang = target.language ?? ''
    setLanguage(initLang)
    setCustomLangDraft(initLang)
    setCustomLangOpen(false)
    setTimezone(target.timezone ?? '')
    setTzPickerOpen(false)
    setTzSearch('')
    const parsedMbti = splitMbti(target.mbti)
    setMbtiBase(parsedMbti.base)
    setMbtiVariant(parsedMbti.variant)
    setMbtiConfidence(normalizeConfidenceStep(target.mbti_confidence))
    setMbtiNotes(target.mbti_notes ?? '')
    setMbtiPickerOpen(false)
    setMbtiFilterGroup('all')
    setMbtiTouched(false)
    setTags([...(target.tags ?? [])])
    setTagDraft('')
    setTagPopoverOpen(false)
    setRole(target.role && target.role !== '团队成员' ? target.role : '')
    setClockNowMs(Date.now())
  }, [])

  useEffect(() => {
    if (!person || !open) return
    hydrateFromPerson(person)
  }, [person, open, hydrateFromPerson])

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

  const filteredTimezones = useMemo(() => {
    const q = tzSearch.trim().toLowerCase()
    if (!q) return IANA_CATALOG
    return IANA_CATALOG.filter((item) => {
      const offsetStr = formatClientUtcOffset(item.offsetSecs).toLowerCase()
      return (
        item.iana.toLowerCase().includes(q) ||
        item.city.toLowerCase().includes(q) ||
        item.region.toLowerCase().includes(q) ||
        offsetStr.includes(q)
      )
    })
  }, [tzSearch])

  const filteredMbtiCatalog = useMemo(() => {
    if (mbtiFilterGroup === 'all') return MBTI_CATALOG
    return MBTI_CATALOG.filter((item) => item.group === mbtiFilterGroup)
  }, [mbtiFilterGroup])

  const composedMbti = mbtiBase ? (mbtiVariant ? `${mbtiBase}-${mbtiVariant}` : mbtiBase) : null

  const isDirty = useMemo(() => {
    if (!person) return false
    const initLang = (person.language ?? '').trim()
    const initTz = (person.timezone ?? '').trim()
    const initMbti = (person.mbti ?? '').trim().toUpperCase() || null
    const initConf = normalizeConfidenceStep(person.mbti_confidence)
    const initMbtiNotes = (person.mbti_notes ?? '').trim()
    const initRole = person.role && person.role !== '团队成员' ? person.role.trim() : ''
    const initTags = person.tags ?? []

    if (language.trim() !== initLang) return true
    if (timezone.trim() !== initTz) return true
    if (composedMbti !== initMbti) return true
    if (composedMbti && mbtiConfidence !== initConf) return true
    if (composedMbti && mbtiNotes.trim() !== initMbtiNotes) return true
    if (role.trim() !== initRole) return true
    if (!sameTagList(tags, initTags)) return true
    if (tagDraft.trim().length > 0) return true
    return false
  }, [person, language, timezone, composedMbti, mbtiConfidence, mbtiNotes, role, tags, tagDraft])

  const addTagValue = useCallback((raw: string) => {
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
  }, [])

  const handleTagInputKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (tagIme.isGuardedKey(e)) return
    if (e.key === 'Enter' || e.key === ',') {
      e.preventDefault()
      if (tagDraft.trim()) {
        addTagValue(tagDraft)
        setTagDraft('')
      }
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
    setMbtiBase(nextBase)
    if (!person?.mbti || nextBase !== splitMbti(person.mbti).base) {
      setMbtiConfidence('confirmed')
    }
    setMbtiPickerOpen(false)
  }

  const handleClearMbti = () => {
    setMbtiTouched(true)
    setMbtiBase('')
    setMbtiVariant('')
    setMbtiNotes('')
    setMbtiPickerOpen(false)
  }

  const handleSave = useCallback(async () => {
    if (!person || saving || !isDirty) return
    if (!guardAction('保存同事画像')) return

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
      payload.mbti_confidence = mbtiConfidence
      if (mbtiNotes.trim() || person.mbti_notes) {
        payload.mbti_notes = mbtiNotes.trim()
      }
    } else if (hadMbti || mbtiTouched) {
      payload.mbti = null
    }

    setSaving(true)
    try {
      const res = await api.updateContactProfile(person.uid, payload)
      onSaved(res.contact)
      notify.success('已保存同事画像', {
        id: SAVE_TOAST_ID,
        description: `${person.name} 的沟通设置、性格画像与关系标签已更新`,
      })
      onOpenChange(false)
    } catch (err) {
      if (!isNetworkFrozenError(err)) {
        notify.error('保存同事画像失败', {
          description: err instanceof Error ? err.message : '请检查输入格式后重试',
        })
      }
    } finally {
      setSaving(false)
    }
  }, [
    person,
    saving,
    isDirty,
    guardAction,
    tags,
    tagDraft,
    language,
    timezone,
    role,
    composedMbti,
    mbtiConfidence,
    mbtiNotes,
    mbtiTouched,
    onSaved,
    onOpenChange,
  ])

  useEffect(() => {
    if (!open || typeof window === 'undefined') return
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's') {
        e.preventDefault()
        if (isDirty && !saving && !isFrozen) {
          void handleSave()
        }
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [open, isDirty, saving, isFrozen, handleSave])

  const isAgent = person?.member_kind === 'agent'
  const isOwner = Boolean(person?.is_owner)
  const presenceMeta = formatPresenceMeta(person?.presence)
  const statusLine = [person?.status_emoji, person?.status_text].filter(Boolean).join(' ')
  const quickTagSpecs = isAgent ? AGENT_QUICK_TAG_SPECS : HUMAN_QUICK_TAG_SPECS
  const mbtiMeta = mbtiBase ? getMbtiMeta(mbtiBase) : null
  const mbtiGroupSpec = mbtiBase ? getMbtiGroupSpec(mbtiBase) : null
  const langUnset = !language.trim()
  const tzUnset = !timezone.trim()
  const isCustomLang =
    Boolean(language.trim()) &&
    !LANGUAGE_PRESETS.some((p) => p.code.toLowerCase() === language.trim().toLowerCase())
  const tzParts = resolveTimezoneParts(timezone)
  const PeriodIcon = previewPeriodMeta?.icon ?? RiTimeLine

  const saveTooltip = isFrozen
    ? freezeTooltip
    : !isDirty
      ? '当前画像已与档案同步'
      : '保存画像更改（快捷键 ⌘S / Ctrl+S）'

  return (
    <DetailSheet
      open={open && Boolean(person)}
      onOpenChange={onOpenChange}
      size="detail"
      leadingIcon={
        person ? (
          <span className="relative inline-flex shrink-0">
            <MemberAvatar
              member={person}
              size="md"
              ringClassName={
                isOwner ? 'ring-2 ring-primary/45 ring-offset-2 ring-offset-card' : undefined
              }
            />
            <span
              aria-label={`Slack 状态：${presenceMeta.label}`}
              className={cn(
                'pointer-events-none absolute -top-0.5 -right-0.5 size-2.5 rounded-full ring-2',
                presenceMeta.dotClass,
              )}
            />
          </span>
        ) : undefined
      }
      title={
        person ? (
          <span className="flex min-w-0 items-center gap-2">
            <span className="truncate">{person.name}</span>
            {isOwner ? (
              <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-primary-border bg-primary-soft px-2 py-0.5 text-[10.5px] font-semibold text-primary-ink">
                <RiVipCrownLine className="size-3" aria-hidden="true" />
                <span>Owner</span>
              </span>
            ) : isAgent ? (
              <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-indigo-border bg-indigo-soft px-2 py-0.5 text-[10.5px] font-medium text-indigo-ink">
                <RiRobot2Line className="size-3" aria-hidden="true" />
                <span>Agent 同事</span>
              </span>
            ) : (
              <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-border/80 bg-surface-stage px-2 py-0.5 text-[10.5px] font-medium text-muted-foreground">
                <RiUserSmileLine className="size-3" aria-hidden="true" />
                <span>人类同事</span>
              </span>
            )}
          </span>
        ) : (
          '同事画像'
        )
      }
      description={
        person ? (
          <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 pt-0.5 text-xs text-muted-foreground">
            {person.username && (
              <span className="font-mono text-[11.5px] text-foreground/80">@{person.username}</span>
            )}
            <span className="inline-flex items-center gap-1 text-[11.5px]">
              <span
                aria-hidden="true"
                className={cn('size-1.5 rounded-full', presenceMeta.dotClass.split(' ')[0])}
              />
              <span>{presenceMeta.label}</span>
            </span>
            {person.role && person.role !== '团队成员' && (
              <>
                <span aria-hidden="true" className="opacity-35">
                  ·
                </span>
                <span className="truncate">{person.role}</span>
              </>
            )}
          </div>
        ) : undefined
      }
      footer={
        <div className="flex w-full items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-1.5 text-xs">
            {isDirty ? (
              <span aria-hidden="true" className="size-2 shrink-0 rounded-full bg-amber" />
            ) : (
              <RiCheckboxCircleFill className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
            )}
            <span
              className={cn(
                'truncate',
                isDirty ? 'font-medium text-foreground' : 'text-muted-foreground',
              )}
            >
              {isDirty ? '有未保存修改' : '已同步'}
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-2">
            {isDirty && person && (
              <button
                type="button"
                disabled={saving}
                onClick={() => hydrateFromPerson(person)}
                className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border bg-card px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:border-border-control hover:bg-surface-stage hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RiRestartLine className="size-3.5" aria-hidden="true" />
                <span>重置</span>
              </button>
            )}

            <MossTooltip content={saveTooltip}>
              <span className="inline-flex">
                <button
                  type="button"
                  data-slot="contact-profile-save-btn"
                  disabled={!isDirty || saving || isFrozen}
                  onClick={() => void handleSave()}
                  className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] bg-primary px-3.5 text-xs font-semibold text-primary-foreground shadow-[var(--shadow-sm)] transition-colors hover:bg-primary-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <RiSave3Line className="size-3.5" aria-hidden="true" />
                  <span>{saving ? '保存中…' : '保存画像'}</span>
                  {isDirty && !saving && !isFrozen && (
                    <kbd className="ml-0.5 hidden rounded-[3px] bg-primary-foreground/15 px-1 py-0.2 font-mono text-[10px] font-normal text-primary-foreground/90 sm:inline">
                      ⌘S
                    </kbd>
                  )}
                </button>
              </span>
            </MossTooltip>
          </div>
        </div>
      }
    >
      {person && (
        <div className="space-y-4">
          {/* Atmospheric Local-Time Strip */}
          <div
            data-slot="timezone-live-preview"
            className="rounded-[12px] border border-border/80 bg-card px-3.5 py-2.5 shadow-[var(--dl-card-shadow)]"
          >
            <div className="flex items-center justify-between gap-3">
              <div className="flex min-w-0 items-center gap-2.5">
                <span
                  aria-hidden="true"
                  className={cn(
                    'inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border',
                    previewPeriodMeta
                      ? previewPeriodMeta.iconBoxClass
                      : 'border-border/75 bg-surface-stage text-muted-foreground',
                  )}
                >
                  <PeriodIcon className="size-4" />
                </span>

                <div className="min-w-0">
                  {livePreview ? (
                    <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                      <span className="font-mono text-[19px] leading-none font-semibold tracking-[-0.02em] text-foreground tabular-nums">
                        {livePreview.hhmm}
                      </span>
                      <span className="font-mono text-[11px] font-medium text-muted-foreground tabular-nums">
                        {livePreview.offset_label}
                      </span>
                      {tzParts.city && (
                        <span className="truncate text-[11.5px] text-subtle">
                          {tzParts.city}
                        </span>
                      )}
                    </div>
                  ) : (
                    <span className="text-xs text-muted-foreground">
                      {timezone.trim()
                        ? `自定义时区 · ${timezone.trim()}`
                        : '设定所在时区后将实时显示当地时间'}
                    </span>
                  )}
                </div>
              </div>

              {livePreview && previewPeriodMeta && (
                <StatusPill tone={previewPeriodMeta.tone} size="xs" dot>
                  {previewPeriodMeta.label}
                </StatusPill>
              )}
            </div>

            {statusLine && (
              <div className="mt-2 flex items-center gap-2 border-t border-border/55 pt-2 text-xs text-muted-foreground">
                <span className="shrink-0 rounded-[4px] bg-surface-stage px-1.5 py-0.5 text-[10px] font-medium text-subtle">
                  Slack 状态
                </span>
                <span className="truncate text-foreground/85">{statusLine}</span>
              </div>
            )}
          </div>

          {/* Card 1: Communication Settings (Language Tiles + Floating Timezone Popover) */}
          <section
            data-slot="profile-required-section"
            aria-label="沟通设置"
            className="space-y-4 rounded-[14px] border border-border/80 bg-card p-4 shadow-[var(--dl-card-shadow)]"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span
                  aria-hidden="true"
                  className="inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] border border-primary-border/60 bg-primary-soft text-primary-ink"
                >
                  <RiTranslate2 className="size-3.5" />
                </span>
                <div>
                  <h3 className="m-0 text-[13px] leading-tight font-semibold text-foreground">
                    沟通设置
                  </h3>
                  <p className="m-0 text-[11px] text-muted-foreground">语言偏好与所在时区</p>
                </div>
              </div>
              {(langUnset || tzUnset) && (
                <span className="inline-flex items-center gap-1 rounded-full border border-amber-border/75 bg-amber-soft/80 px-2 py-0.5 text-[10.5px] font-medium text-amber-ink">
                  <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                  <span>待补全</span>
                </span>
              )}
            </div>

            {/* Block 1a: Language 4-Tile Selector + Floating Custom Language Popover */}
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 text-xs font-medium text-foreground/90">
                  <RiTranslate2 className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  <span>沟通语言</span>
                  {langUnset && (
                    <span className="inline-flex items-center gap-1 text-[10.5px] font-medium text-amber-ink">
                      <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                      <span>必选</span>
                    </span>
                  )}
                </div>

                <PopoverPrimitive.Root
                  modal
                  open={customLangOpen}
                  onOpenChange={(nextOpen) => {
                    setCustomLangOpen(nextOpen)
                    if (nextOpen) {
                      setCustomLangDraft(isCustomLang ? language : '')
                    }
                  }}
                >
                  <PopoverPrimitive.Trigger asChild>
                    <button
                      type="button"
                      data-slot="custom-language-trigger"
                      aria-expanded={customLangOpen}
                      className={cn(
                        'inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-full border px-2 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                        isCustomLang
                          ? 'border-primary-border bg-primary-soft text-primary-ink'
                          : 'border-border/80 bg-surface-stage/70 text-muted-foreground hover:border-primary-border hover:bg-primary-soft/50 hover:text-primary-ink',
                      )}
                    >
                      <RiAddLine className="size-3" aria-hidden="true" />
                      <span>{isCustomLang ? formatLanguageLabel(language) : '其他语言'}</span>
                    </button>
                  </PopoverPrimitive.Trigger>

                  <PopoverPrimitive.Portal>
                    <PopoverPrimitive.Content
                      side="bottom"
                      align="end"
                      sideOffset={6}
                      collisionPadding={12}
                      onOpenAutoFocus={(e) => {
                        e.preventDefault()
                        customLangInputRef.current?.focus({ preventScroll: true })
                      }}
                      className="console-popover-surface z-[70] w-[min(92vw,284px)] overflow-hidden rounded-[12px] border border-border bg-popover p-3 text-popover-foreground shadow-[var(--shadow-lg)] outline-none"
                    >
                      <div className="space-y-2.5">
                        <div className="flex items-center justify-between">
                          <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                            <RiTranslate2 className="size-3.5 text-primary-ink" aria-hidden="true" />
                            <span>更多或自定义语言</span>
                          </span>
                        </div>

                        <div className="flex flex-wrap gap-1.5">
                          {EXTRA_LANGUAGE_CHIPS.map((chip) => {
                            const active =
                              language.trim().toLowerCase() === chip.code.toLowerCase()
                            return (
                              <button
                                key={chip.code}
                                type="button"
                                onClick={() => {
                                  setLanguage(chip.code)
                                  setCustomLangDraft(chip.code)
                                  setCustomLangOpen(false)
                                }}
                                className={cn(
                                  'inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-[8px] border px-2 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                                  active
                                    ? 'border-primary-border bg-primary-soft text-primary-ink'
                                    : 'border-border/80 bg-surface-stage/60 text-foreground hover:border-primary-border hover:bg-card',
                                )}
                              >
                                <span className="inline-flex size-4 items-center justify-center rounded-[4px] bg-card font-mono text-[9.5px] font-semibold text-muted-foreground ring-1 ring-border/70">
                                  {chip.glyph}
                                </span>
                                <span>{chip.label}</span>
                              </button>
                            )
                          })}
                        </div>

                        <div className="flex items-center gap-1.5 pt-0.5">
                          <label htmlFor="contact-language-input" className="sr-only">
                            自定义沟通语言码
                          </label>
                          <div
                            data-focus-shell=""
                            className="flex h-8 flex-1 items-center rounded-[var(--r-input)] border border-border-control bg-input-surface px-2.5"
                          >
                            <input
                              ref={customLangInputRef}
                              id="contact-language-input"
                              data-plain-input=""
                              type="text"
                              value={customLangDraft}
                              onCompositionStart={langIme.onCompositionStart}
                              onCompositionEnd={langIme.onCompositionEnd}
                              onChange={(e) => setCustomLangDraft(e.target.value)}
                              onKeyDown={(e) => {
                                if (langIme.isGuardedKey(e)) return
                                if (e.key === 'Enter') {
                                  e.preventDefault()
                                  const clean = customLangDraft.trim()
                                  if (clean) {
                                    setLanguage(clean)
                                    setCustomLangOpen(false)
                                  }
                                }
                              }}
                              placeholder="ISO 码，如 zh-TW / ko"
                              className="w-full bg-transparent font-mono text-xs text-foreground outline-none placeholder:font-sans placeholder:text-subtle"
                            />
                          </div>
                          <button
                            type="button"
                            disabled={!customLangDraft.trim()}
                            onClick={() => {
                              const clean = customLangDraft.trim()
                              if (!clean) return
                              setLanguage(clean)
                              setCustomLangOpen(false)
                            }}
                            className="inline-flex h-8 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2.5 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-45"
                          >
                            <RiCheckLine className="size-3.5" aria-hidden="true" />
                            <span>应用</span>
                          </button>
                        </div>
                      </div>
                    </PopoverPrimitive.Content>
                  </PopoverPrimitive.Portal>
                </PopoverPrimitive.Root>
              </div>

              <div
                role="group"
                aria-label="选择沟通语言"
                className="grid grid-cols-2 gap-2 sm:grid-cols-4"
              >
                {LANGUAGE_PRESETS.map((preset) => {
                  const selected =
                    language.trim().toLowerCase() === preset.code.toLowerCase()
                  return (
                    <button
                      key={preset.code}
                      type="button"
                      aria-pressed={selected}
                      data-slot={`lang-preset-${preset.code}`}
                      onClick={() => setLanguage(preset.code)}
                      className={cn(
                        'relative flex cursor-pointer flex-col items-center justify-center gap-1.5 rounded-[10px] border px-2 py-2.5 transition-[border-color,background-color,box-shadow] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                        selected
                          ? 'border-primary-border bg-primary-soft/65 text-primary-ink ring-1 ring-primary/20 shadow-[var(--shadow-sm)]'
                          : 'border-border/80 bg-surface-stage/55 text-foreground hover:border-primary-border/75 hover:bg-card',
                      )}
                    >
                      {selected && (
                        <span
                          aria-hidden="true"
                          className="absolute top-1.5 right-1.5 inline-flex size-4 items-center justify-center rounded-full bg-primary text-primary-foreground"
                        >
                          <RiCheckLine className="size-2.5" />
                        </span>
                      )}
                      <span
                        aria-hidden="true"
                        className={cn(
                          'inline-flex h-7 min-w-7 items-center justify-center rounded-[7px] px-1.5 font-mono text-[11px] font-bold tracking-tight transition-colors',
                          selected
                            ? 'bg-primary text-primary-foreground shadow-2xs'
                            : 'border border-border/80 bg-card text-foreground/80',
                        )}
                      >
                        {preset.glyph}
                      </span>
                      <span className="text-[11.5px] leading-none font-medium">{preset.label}</span>
                    </button>
                  )
                })}
              </div>
            </div>

            <div className="border-t border-border/60" />

            {/* Block 1b: Unified Timezone Trigger + Floating Radix Popover */}
            <div className="space-y-2">
              <div className="flex items-center gap-1.5 text-xs font-medium text-foreground/90">
                <RiGlobalLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>所在时区</span>
                {tzUnset && (
                  <span className="inline-flex items-center gap-1 text-[10.5px] font-medium text-amber-ink">
                    <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                    <span>必选</span>
                  </span>
                )}
              </div>

              <PopoverPrimitive.Root
                modal
                open={tzPickerOpen}
                onOpenChange={(nextOpen) => {
                  setTzPickerOpen(nextOpen)
                  if (!nextOpen) setTzSearch('')
                }}
              >
                <PopoverPrimitive.Trigger asChild>
                  <button
                    type="button"
                    role="combobox"
                    aria-expanded={tzPickerOpen}
                    aria-label="选择所在时区"
                    data-slot="timezone-picker-trigger"
                    className={cn(
                      'flex w-full cursor-pointer items-center justify-between gap-2.5 rounded-[10px] border bg-input-surface px-3 py-2 text-left transition-[border-color,box-shadow,background-color] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25',
                      tzPickerOpen
                        ? 'border-primary ring-2 ring-primary/15'
                        : 'border-border-control/90 hover:border-primary-border hover:bg-surface-stage/40',
                    )}
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      <span
                        aria-hidden="true"
                        className={cn(
                          'inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border',
                          timezone.trim()
                            ? 'border-primary-border/60 bg-primary-soft text-primary-ink'
                            : 'border-border/80 bg-surface-stage text-muted-foreground',
                        )}
                      >
                        <RiTimeLine className="size-4" />
                      </span>
                      <div className="min-w-0">
                        <div
                          className={cn(
                            'truncate text-xs font-semibold',
                            timezone.trim() ? 'text-foreground' : 'font-normal text-subtle',
                          )}
                        >
                          {timezone.trim() ? tzParts.city : '选择同事所在城市或 IANA 时区…'}
                        </div>
                        {tzParts.iana && (
                          <div className="truncate font-mono text-[10.5px] text-muted-foreground">
                            {tzParts.iana}
                          </div>
                        )}
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-2">
                      {livePreview && (
                        <span className="inline-flex items-center gap-1 rounded-[6px] border border-border/75 bg-surface-stage px-2 py-0.5 font-mono text-[11px] font-medium text-foreground tabular-nums">
                          <span className="text-muted-foreground">{livePreview.offset_label}</span>
                          <span aria-hidden="true" className="opacity-35">
                            ·
                          </span>
                          <span>{livePreview.hhmm}</span>
                        </span>
                      )}
                      <RiExpandUpDownLine
                        className="size-4 shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                    </div>
                  </button>
                </PopoverPrimitive.Trigger>

                <PopoverPrimitive.Portal>
                  <PopoverPrimitive.Content
                    side="bottom"
                    align="end"
                    sideOffset={6}
                    collisionPadding={12}
                    data-slot="timezone-picker-panel"
                    onOpenAutoFocus={(e) => {
                      e.preventDefault()
                      tzSearchInputRef.current?.focus({ preventScroll: true })
                    }}
                    className="console-popover-surface z-[70] w-[min(92vw,340px)] overflow-hidden rounded-[12px] border border-border bg-popover text-popover-foreground shadow-[var(--shadow-lg)] outline-none"
                  >
                    <div className="border-b border-border/70 p-2.5">
                      <div
                        data-focus-shell=""
                        className="flex h-8.5 items-center gap-2 rounded-[8px] border border-border-control bg-input-surface px-2.5"
                      >
                        <label htmlFor="contact-timezone-input" className="sr-only">
                          搜索或输入所在时区
                        </label>
                        <RiSearchLine
                          className="size-3.5 shrink-0 text-muted-foreground"
                          aria-hidden="true"
                        />
                        <input
                          ref={tzSearchInputRef}
                          id="contact-timezone-input"
                          data-plain-input=""
                          type="text"
                          value={tzSearch}
                          onCompositionStart={tzIme.onCompositionStart}
                          onCompositionEnd={tzIme.onCompositionEnd}
                          onChange={(e) => setTzSearch(e.target.value)}
                          onKeyDown={(e) => {
                            if (tzIme.isGuardedKey(e)) return
                            if (e.key === 'Enter') {
                              e.preventDefault()
                              const trimmed = tzSearch.trim()
                              if (filteredTimezones.length === 1) {
                                setTimezone(filteredTimezones[0]!.iana)
                                setTzPickerOpen(false)
                                setTzSearch('')
                              } else if (trimmed) {
                                setTimezone(trimmed)
                                setTzPickerOpen(false)
                                setTzSearch('')
                              }
                            }
                          }}
                          placeholder="搜索城市、IANA 或输入 UTC+8 回车"
                          className="w-full bg-transparent text-xs text-foreground outline-none placeholder:text-subtle"
                        />
                        {tzSearch && (
                          <button
                            type="button"
                            aria-label="清空搜索"
                            onClick={() => setTzSearch('')}
                            className="inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded-full text-muted-foreground hover:bg-surface-stage hover:text-foreground"
                          >
                            <RiCloseLine className="size-3" aria-hidden="true" />
                          </button>
                        )}
                      </div>

                      {!tzSearch.trim() && (
                        <div className="mt-2 flex flex-wrap gap-1">
                          {TIMEZONE_PRESETS.map((preset) => {
                            const selected = timezone.trim() === preset.iana
                            return (
                              <button
                                key={preset.iana}
                                type="button"
                                data-slot={`tz-preset-${preset.iana}`}
                                onClick={() => {
                                  setTimezone(preset.iana)
                                  setTzPickerOpen(false)
                                  setTzSearch('')
                                }}
                                className={cn(
                                  'inline-flex h-6 cursor-pointer items-center gap-1 rounded-full border px-2 text-[10.5px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                                  selected
                                    ? 'border-primary-border bg-primary-soft text-primary-ink'
                                    : 'border-border/80 bg-surface-stage/60 text-muted-foreground hover:border-primary-border hover:text-foreground',
                                )}
                              >
                                <span>{preset.shortLabel}</span>
                              </button>
                            )
                          })}
                        </div>
                      )}
                    </div>

                    <div className="scrollbar-slim max-h-[260px] space-y-0.5 overflow-y-auto overscroll-contain p-1.5">
                      {filteredTimezones.map((item) => {
                        const selected = timezone.trim() === item.iana
                        const itemLive = computeLiveLocalTime(item.offsetSecs, item.iana, clockNowMs)
                        return (
                          <button
                            key={item.iana}
                            type="button"
                            onClick={() => {
                              setTimezone(item.iana)
                              setTzPickerOpen(false)
                              setTzSearch('')
                            }}
                            className={cn(
                              'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[8px] px-2.5 py-2 text-left text-xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                              selected
                                ? 'bg-primary-soft text-primary-ink'
                                : 'text-foreground hover:bg-surface-stage',
                            )}
                          >
                            <div className="flex min-w-0 items-center gap-2">
                              <RiMapPin2Line
                                className={cn(
                                  'size-3.5 shrink-0',
                                  selected ? 'text-primary-ink' : 'text-muted-foreground/80',
                                )}
                                aria-hidden="true"
                              />
                              <div className="min-w-0">
                                <div className="truncate font-medium">{item.city}</div>
                                <div className="truncate font-mono text-[10px] text-subtle">
                                  {item.iana}
                                </div>
                              </div>
                            </div>
                            <div className="flex shrink-0 items-center gap-2 font-mono text-[11px] tabular-nums">
                              <span className="text-muted-foreground">
                                {formatClientUtcOffset(item.offsetSecs)}
                              </span>
                              {itemLive && (
                                <span className="font-semibold text-foreground">
                                  {itemLive.hhmm}
                                </span>
                              )}
                              <span className="inline-flex w-3.5 justify-center">
                                {selected && (
                                  <RiCheckLine
                                    className="size-3.5 text-primary-ink"
                                    aria-hidden="true"
                                  />
                                )}
                              </span>
                            </div>
                          </button>
                        )
                      })}

                      {tzSearch.trim() &&
                        !filteredTimezones.some(
                          (item) => item.iana.toLowerCase() === tzSearch.trim().toLowerCase(),
                        ) && (
                          <button
                            type="button"
                            onClick={() => {
                              setTimezone(tzSearch.trim())
                              setTzPickerOpen(false)
                              setTzSearch('')
                            }}
                            className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-[8px] px-2.5 py-2 text-left text-xs font-medium text-primary-ink hover:bg-primary-soft/60"
                          >
                            <span>使用自定义时区「{tzSearch.trim()}」</span>
                            <span className="font-mono text-[10.5px] opacity-75">Enter</span>
                          </button>
                        )}
                    </div>
                  </PopoverPrimitive.Content>
                </PopoverPrimitive.Portal>
              </PopoverPrimitive.Root>
            </div>
          </section>

          {/* Card 2: MBTI Personality Showcase Card + Floating Radix Popover Picker */}
          <section
            data-slot="profile-mbti-section"
            aria-label="MBTI 性格画像"
            className="space-y-3 rounded-[14px] border border-border/80 bg-card p-4 shadow-[var(--dl-card-shadow)]"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span
                  aria-hidden="true"
                  className={cn(
                    'inline-flex size-7 shrink-0 items-center justify-center rounded-[8px]',
                    mbtiMeta
                      ? mbtiMeta.softIconClass
                      : 'border border-indigo-border/60 bg-indigo-soft text-indigo-ink',
                  )}
                >
                  <RiBrainLine className="size-3.5" />
                </span>
                <div>
                  <h3 className="m-0 text-[13px] leading-tight font-semibold text-foreground">
                    MBTI 性格画像
                  </h3>
                  <p className="m-0 text-[11px] text-muted-foreground">可选 · 随对话演进</p>
                </div>
              </div>

              {mbtiBase && (
                <button
                  type="button"
                  data-slot="mbti-clear-btn"
                  onClick={handleClearMbti}
                  className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-full px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-crimson-soft hover:text-crimson-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-crimson/35"
                >
                  <RiCloseLine className="size-3" aria-hidden="true" />
                  <span>清除</span>
                </button>
              )}
            </div>

            <PopoverPrimitive.Root modal open={mbtiPickerOpen} onOpenChange={setMbtiPickerOpen}>
              <PopoverPrimitive.Trigger asChild>
                {mbtiMeta && mbtiGroupSpec ? (
                  <button
                    type="button"
                    data-slot="mbti-picker-trigger"
                    aria-expanded={mbtiPickerOpen}
                    aria-label={`当前 MBTI ${composedMbti} ${mbtiMeta.archetype}，点击更换`}
                    className={cn(
                      'flex w-full cursor-pointer items-center justify-between gap-3 rounded-[12px] border p-3 text-left transition-[border-color,background-color,box-shadow] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                      mbtiMeta.cardWashClass,
                    )}
                  >
                    <div className="flex min-w-0 items-center gap-3">
                      <span
                        aria-hidden="true"
                        className={cn(
                          'inline-flex size-11 shrink-0 items-center justify-center rounded-[10px]',
                          mbtiMeta.solidIconClass,
                        )}
                      >
                        <mbtiMeta.icon className="size-5.5" />
                      </span>

                      <div className="min-w-0 space-y-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span
                            className={cn(
                              'font-mono text-[15px] leading-none font-bold tracking-[0.04em]',
                              mbtiMeta.accentTextClass,
                            )}
                          >
                            {composedMbti}
                          </span>
                          <span className="text-[13px] font-semibold text-foreground">
                            {mbtiMeta.archetype}
                          </span>
                          <span
                            className={cn(
                              'inline-flex items-center gap-1 rounded-full border px-1.5 py-0.5 text-[10px] font-medium',
                              mbtiGroupSpec.badgeClass,
                            )}
                          >
                            <span
                              aria-hidden="true"
                              className={cn('size-1.5 rounded-full', mbtiMeta.dotClass)}
                            />
                            <span>{mbtiMeta.groupLabel}</span>
                          </span>
                        </div>
                        <p className="m-0 truncate text-[11.5px] text-muted-foreground">
                          {mbtiMeta.trait}
                        </p>
                      </div>
                    </div>

                    <span className="inline-flex shrink-0 items-center gap-0.5 text-[11.5px] font-medium text-muted-foreground">
                      <span>更换</span>
                      <RiArrowRightSLine className="size-4" aria-hidden="true" />
                    </span>
                  </button>
                ) : (
                  <button
                    type="button"
                    data-slot="mbti-picker-trigger"
                    aria-expanded={mbtiPickerOpen}
                    aria-label="选择同事的 MBTI 类型"
                    className="flex w-full cursor-pointer items-center justify-between gap-3 rounded-[12px] border border-dashed border-border-control bg-surface-stage/55 p-3 text-left transition-[border-color,background-color] duration-150 hover:border-primary-border hover:bg-primary-soft/25 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                  >
                    <div className="flex min-w-0 items-center gap-3">
                      <span
                        aria-hidden="true"
                        className="inline-flex size-10 shrink-0 items-center justify-center rounded-[10px] border border-border/80 bg-card text-primary-ink shadow-[var(--shadow-sm)]"
                      >
                        <RiSparkling2Line className="size-5" />
                      </span>
                      <div className="min-w-0 space-y-1">
                        <div className="text-xs font-semibold text-foreground">
                          选择同事的 MBTI 类型
                        </div>
                        <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                          <span className="inline-flex items-center gap-1" aria-hidden="true">
                            <span className="size-2 rounded-full bg-violet-500" />
                            <span className="size-2 rounded-full bg-emerald-500" />
                            <span className="size-2 rounded-full bg-sky-500" />
                            <span className="size-2 rounded-full bg-amber-500" />
                          </span>
                          <span className="truncate">16 种专属人格色彩与沟通风格</span>
                        </div>
                      </div>
                    </div>
                    <RiArrowRightSLine
                      className="size-4 shrink-0 text-muted-foreground"
                      aria-hidden="true"
                    />
                  </button>
                )}
              </PopoverPrimitive.Trigger>

              <PopoverPrimitive.Portal>
                <PopoverPrimitive.Content
                  {...NON_INPUT_POPOVER_FOCUS_PROPS}
                  side="bottom"
                  align="end"
                  sideOffset={6}
                  collisionPadding={12}
                  data-slot="mbti-grid-picker"
                  className="console-popover-surface z-[70] w-[min(92vw,396px)] overflow-hidden rounded-[14px] border border-border bg-popover text-popover-foreground shadow-[var(--shadow-lg)] outline-none"
                >
                  {/* Group Filter Tabs */}
                  <div className="border-b border-border/70 bg-surface-stage/55 px-2.5 pt-2.5 pb-2">
                    <div
                      role="tablist"
                      aria-label="按气质筛选 MBTI"
                      className="flex flex-wrap items-center gap-1"
                    >
                      <button
                        type="button"
                        role="tab"
                        aria-selected={mbtiFilterGroup === 'all'}
                        onClick={() => setMbtiFilterGroup('all')}
                        className={cn(
                          'inline-flex h-6.5 cursor-pointer items-center rounded-full border px-2.5 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                          mbtiFilterGroup === 'all'
                            ? 'border-foreground/15 bg-foreground text-background'
                            : 'border-transparent bg-transparent text-muted-foreground hover:bg-card hover:text-foreground',
                        )}
                      >
                        全部 16
                      </button>
                      {MBTI_GROUPS.map((group) => {
                        const active = mbtiFilterGroup === group.key
                        return (
                          <button
                            key={group.key}
                            type="button"
                            role="tab"
                            aria-selected={active}
                            onClick={() => setMbtiFilterGroup(group.key)}
                            className={cn(
                              'inline-flex h-6.5 cursor-pointer items-center gap-1.5 rounded-full border px-2 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                              active
                                ? group.tabActiveClass
                                : 'border-transparent bg-transparent text-muted-foreground hover:bg-card hover:text-foreground',
                            )}
                          >
                            <span
                              aria-hidden="true"
                              className={cn('size-1.5 rounded-full', group.dotClass)}
                            />
                            <span>{group.label}</span>
                          </button>
                        )
                      })}
                    </div>

                    {/* Variant Segmented Pill (-A / -T) + Ghost Clear */}
                    <div className="mt-2 flex items-center justify-between gap-2">
                      <div
                        role="group"
                        aria-label="选择人格变体"
                        className="inline-flex items-center gap-0.5 rounded-[8px] border border-border/75 bg-card p-0.5"
                      >
                        {MBTI_VARIANT_OPTIONS.map((opt) => (
                          <button
                            key={opt.value || 'none'}
                            type="button"
                            aria-pressed={mbtiVariant === opt.value}
                            onClick={() => {
                              setMbtiTouched(true)
                              setMbtiVariant(opt.value)
                            }}
                            className={cn(
                              'inline-flex h-5.5 cursor-pointer items-center rounded-[6px] px-2 text-[10.5px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                              mbtiVariant === opt.value
                                ? 'bg-primary-soft text-primary-ink shadow-2xs'
                                : 'text-muted-foreground hover:text-foreground',
                            )}
                          >
                            {opt.label}
                          </button>
                        ))}
                      </div>

                      {mbtiBase && (
                        <button
                          type="button"
                          onClick={handleClearMbti}
                          className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[6px] px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-crimson-soft hover:text-crimson-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-crimson/35"
                        >
                          <RiCloseLine className="size-3" aria-hidden="true" />
                          <span>清除</span>
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Scrollable 2-Column Icon-Rich 16-MBTI Grid */}
                  <div className="scrollbar-slim grid max-h-[320px] grid-cols-2 gap-1.5 overflow-y-auto overscroll-contain p-2.5">
                    {filteredMbtiCatalog.map((item) => {
                      const selected = mbtiBase === item.code
                      const TypeIcon = item.icon
                      return (
                        <button
                          key={item.code}
                          type="button"
                          aria-pressed={selected}
                          data-slot={`mbti-option-${item.code}`}
                          onClick={() => handleSelectMbtiBase(item.code)}
                          className={cn(
                            'flex cursor-pointer items-center gap-2.5 rounded-[10px] border p-2 text-left transition-[border-color,background-color,box-shadow] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                            selected
                              ? item.tileActiveClass
                              : 'border-border/75 bg-card hover:border-border-control hover:bg-surface-stage/70',
                          )}
                        >
                          <span
                            aria-hidden="true"
                            className={cn(
                              'inline-flex size-8.5 shrink-0 items-center justify-center rounded-[8px] transition-colors',
                              selected ? item.solidIconClass : item.softIconClass,
                            )}
                          >
                            <TypeIcon className="size-4" />
                          </span>

                          <div className="min-w-0 flex-1">
                            <div className="flex items-center justify-between gap-1">
                              <span
                                className={cn(
                                  'font-mono text-xs leading-tight font-bold tracking-[0.03em]',
                                  selected ? item.accentTextClass : 'text-foreground',
                                )}
                              >
                                {item.code}
                              </span>
                              {selected && (
                                <RiCheckLine
                                  className={cn('size-3.5 shrink-0', item.accentTextClass)}
                                  aria-hidden="true"
                                />
                              )}
                            </div>
                            <div className="truncate text-[11px] font-medium text-foreground/85">
                              {item.archetype}
                            </div>
                            <div className="truncate text-[10px] text-muted-foreground">
                              {item.trait}
                            </div>
                          </div>
                        </button>
                      )
                    })}
                  </div>
                </PopoverPrimitive.Content>
              </PopoverPrimitive.Portal>
            </PopoverPrimitive.Root>

            {/* Confidence Segmented Pill + Observation Clue (shown when MBTI is selected) */}
            {mbtiBase && mbtiMeta && (
              <div className="space-y-2.5 pt-0.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div
                    role="group"
                    aria-label="MBTI 置信度"
                    data-slot="mbti-confidence-btn"
                    className="inline-flex items-center gap-0.5 rounded-[9px] border border-border/80 bg-surface-stage p-0.5"
                  >
                    {CONFIDENCE_OPTIONS.map((opt) => {
                      const active = mbtiConfidence === opt.value
                      const StepIcon = opt.icon
                      return (
                        <button
                          key={opt.value}
                          type="button"
                          aria-pressed={active}
                          onClick={() => {
                            setMbtiTouched(true)
                            setMbtiConfidence(opt.value)
                          }}
                          className={cn(
                            'inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-[7px] px-2.5 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                            active
                              ? 'bg-card text-foreground shadow-[var(--shadow-sm)] ring-1 ring-border/75'
                              : 'text-muted-foreground hover:text-foreground',
                          )}
                        >
                          <StepIcon
                            className={cn(
                              'size-3.5',
                              active ? mbtiMeta.accentTextClass : 'opacity-70',
                            )}
                            aria-hidden="true"
                          />
                          <span>{opt.label}</span>
                        </button>
                      )
                    })}
                  </div>

                  {/* Quick inline -A / -T variant switcher */}
                  <div
                    role="group"
                    aria-label="快速切换 -A / -T"
                    className="inline-flex items-center gap-0.5 rounded-[8px] border border-border/75 bg-surface-stage p-0.5"
                  >
                    {MBTI_VARIANT_OPTIONS.map((opt) => (
                      <button
                        key={opt.value || 'base'}
                        type="button"
                        aria-pressed={mbtiVariant === opt.value}
                        onClick={() => {
                          setMbtiTouched(true)
                          setMbtiVariant(opt.value)
                        }}
                        className={cn(
                          'inline-flex h-6 cursor-pointer items-center rounded-[6px] px-2 font-mono text-[10.5px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                          mbtiVariant === opt.value
                            ? 'bg-card text-foreground shadow-[var(--shadow-sm)]'
                            : 'text-muted-foreground hover:text-foreground',
                        )}
                      >
                        {opt.short}
                      </button>
                    ))}
                  </div>
                </div>

                {person.mbti && isInferredMbti(person.mbti_confidence) && !mbtiTouched && (
                  <p className="m-0 flex items-center gap-1.5 rounded-[8px] border border-indigo-border/60 bg-indigo-soft/55 px-2.5 py-1.5 text-[11px] text-indigo-ink">
                    <RiSparklingLine className="size-3.5 shrink-0" aria-hidden="true" />
                    <span>Moss 根据对话推测，点击「确认」或保存即可锁定</span>
                  </p>
                )}

                <div
                  data-focus-shell=""
                  className="flex h-9 items-center gap-2 rounded-[var(--r-input)] border border-border-control/85 bg-input-surface px-2.5"
                >
                  <label htmlFor="contact-mbti-notes-input" className="sr-only">
                    沟通风格观察依据
                  </label>
                  <RiChatQuoteLine
                    className="size-3.5 shrink-0 text-muted-foreground"
                    aria-hidden="true"
                  />
                  <input
                    id="contact-mbti-notes-input"
                    data-plain-input=""
                    type="text"
                    value={mbtiNotes}
                    onChange={(e) => setMbtiNotes(e.target.value)}
                    placeholder="记录沟通风格线索，供 Moss 持续校准…"
                    className="w-full bg-transparent text-xs text-foreground outline-none placeholder:text-subtle"
                  />
                </div>
              </div>
            )}
          </section>

          {/* Card 3: Relationship Tags, Role & Private Notes */}
          <section
            data-slot="profile-tags-section"
            aria-label="关系标签与私密备注"
            className="space-y-3.5 rounded-[14px] border border-border/80 bg-card p-4 shadow-[var(--dl-card-shadow)]"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span
                  aria-hidden="true"
                  className="inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] border border-border/80 bg-surface-stage text-foreground/80"
                >
                  <RiPriceTag3Line className="size-3.5" />
                </span>
                <div className="flex items-baseline gap-1.5">
                  <h3 className="m-0 text-[13px] leading-tight font-semibold text-foreground">
                    关系标签
                  </h3>
                  <span className="font-mono text-[10.5px] text-subtle tabular-nums">
                    {tags.length}/16
                  </span>
                </div>
              </div>

              <PopoverPrimitive.Root
                modal
                open={tagPopoverOpen}
                onOpenChange={(nextOpen) => {
                  setTagPopoverOpen(nextOpen)
                  if (!nextOpen) setTagDraft('')
                }}
              >
                <PopoverPrimitive.Trigger asChild>
                  <button
                    type="button"
                    data-slot="add-tag-trigger"
                    disabled={tags.length >= 16}
                    aria-expanded={tagPopoverOpen}
                    className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full border border-border-control/90 bg-card px-2.5 text-[11.5px] font-medium text-foreground shadow-[var(--shadow-sm)] transition-colors hover:border-primary-border hover:bg-primary-soft/60 hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    <RiAddLine className="size-3.5" aria-hidden="true" />
                    <span>添加标签</span>
                  </button>
                </PopoverPrimitive.Trigger>

                <PopoverPrimitive.Portal>
                  <PopoverPrimitive.Content
                    side="bottom"
                    align="end"
                    sideOffset={6}
                    collisionPadding={12}
                    data-slot="tag-picker-popover"
                    onOpenAutoFocus={(e) => {
                      e.preventDefault()
                      tagInputRef.current?.focus({ preventScroll: true })
                    }}
                    className="console-popover-surface z-[70] w-[min(92vw,316px)] overflow-hidden rounded-[12px] border border-border bg-popover p-3 text-popover-foreground shadow-[var(--shadow-lg)] outline-none"
                  >
                    <div className="space-y-3">
                      <div className="flex items-center gap-1.5">
                        <label htmlFor="contact-tags-input" className="sr-only">
                          新增关系标签
                        </label>
                        <div
                          data-focus-shell=""
                          className="flex h-8.5 flex-1 items-center gap-1.5 rounded-[var(--r-input)] border border-border-control bg-input-surface px-2.5"
                        >
                          <RiPriceTag3Line
                            className="size-3.5 shrink-0 text-muted-foreground"
                            aria-hidden="true"
                          />
                          <input
                            ref={tagInputRef}
                            id="contact-tags-input"
                            data-plain-input=""
                            type="text"
                            value={tagDraft}
                            onCompositionStart={tagIme.onCompositionStart}
                            onCompositionEnd={tagIme.onCompositionEnd}
                            onChange={(e) => setTagDraft(e.target.value)}
                            onKeyDown={handleTagInputKeyDown}
                            placeholder="输入自定义标签后回车添加"
                            className="w-full bg-transparent text-xs text-foreground outline-none placeholder:text-subtle"
                          />
                        </div>
                        <button
                          type="button"
                          aria-label="确认添加标签"
                          disabled={!tagDraft.trim() || tags.length >= 16}
                          onClick={() => {
                            addTagValue(tagDraft)
                            setTagDraft('')
                            tagInputRef.current?.focus()
                          }}
                          className="inline-flex h-8.5 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2.5 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-45"
                        >
                          <RiCheckLine className="size-3.5" aria-hidden="true" />
                          <span>添加</span>
                        </button>
                      </div>

                      <div className="space-y-1.5">
                        <div className="text-[10.5px] font-medium text-muted-foreground">
                          {isAgent ? '常用 Agent 角色标签' : '推荐关系标签'}
                        </div>
                        <div className="flex flex-wrap gap-1.5">
                          {quickTagSpecs.map((spec) => {
                            const active = tags.some(
                              (t) => t.toLowerCase() === spec.value.toLowerCase(),
                            )
                            const ChipIcon = spec.icon
                            return (
                              <button
                                key={spec.value}
                                type="button"
                                aria-pressed={active}
                                onClick={() => handleToggleQuickTag(spec.value)}
                                className={cn(
                                  'inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-[8px] border px-2.5 text-[11.5px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                                  active
                                    ? 'border-moss-border bg-moss-soft text-moss-ink'
                                    : 'border-border/80 bg-surface-stage/60 text-foreground hover:border-primary-border hover:bg-card',
                                )}
                              >
                                <ChipIcon className="size-3.5 shrink-0" aria-hidden="true" />
                                <span>{spec.value}</span>
                                {active && <RiCheckLine className="size-3 shrink-0" aria-hidden="true" />}
                              </button>
                            )
                          })}
                        </div>
                      </div>
                    </div>
                  </PopoverPrimitive.Content>
                </PopoverPrimitive.Portal>
              </PopoverPrimitive.Root>
            </div>

            {/* Selected Tag Chips */}
            {tags.length > 0 ? (
              <div className="flex flex-wrap items-center gap-1.5">
                {tags.map((tag) => {
                  const TagIcon = TAG_ICON_LOOKUP.get(tag.toLowerCase()) ?? RiPriceTag3Line
                  return (
                    <span
                      key={tag}
                      className="group/chip inline-flex h-7 items-center gap-1.5 rounded-full border border-border-control/85 bg-surface-stage/65 pr-1.5 pl-2.5 text-xs font-medium text-foreground"
                    >
                      <TagIcon
                        className="size-3 shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                      <span className="max-w-[168px] truncate">{tag}</span>
                      <button
                        type="button"
                        aria-label={`移除标签 ${tag}`}
                        onClick={() => setTags((prev) => prev.filter((item) => item !== tag))}
                        className="inline-flex size-4 cursor-pointer items-center justify-center rounded-full text-muted-foreground opacity-60 delay-0 transition-[opacity,background-color,color] duration-150 group-focus-within/chip:opacity-100 group-hover/chip:opacity-100 group-hover/chip:delay-[120ms] hover:bg-crimson-soft hover:text-crimson-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-crimson/35 [@media(hover:none)]:opacity-100"
                      >
                        <RiCloseLine className="size-3" aria-hidden="true" />
                      </button>
                    </span>
                  )
                })}
              </div>
            ) : (
              <p className="m-0 text-xs text-muted-foreground">
                暂无关系标签，点击右上角「添加标签」快速归类
              </p>
            )}

            <div className="border-t border-border/60" />

            {/* Role / Title Row */}
            <div className="space-y-1.5">
              <label
                htmlFor="contact-role-input"
                className="inline-flex items-center gap-1.5 text-xs font-medium text-foreground/90"
              >
                <RiBriefcase4Line className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>岗位角色</span>
              </label>
              <div
                data-focus-shell=""
                className="flex h-9 items-center gap-2 rounded-[var(--r-input)] border border-border-control/85 bg-input-surface px-2.5"
              >
                <input
                  id="contact-role-input"
                  data-plain-input=""
                  type="text"
                  value={role}
                  onChange={(e) => setRole(e.target.value)}
                  placeholder="例如：架构师、产品负责人、发布协作 Agent"
                  className="w-full bg-transparent text-xs text-foreground outline-none placeholder:text-subtle"
                />
              </div>
            </div>

            {/* Private Notes Reveal Bridge (DOM-absent until clicked) */}
            {person.has_private_notes && onOpenPrivateNotes && (
              <>
                <div className="border-t border-border/60" />
                <div className="flex items-center justify-between gap-3 rounded-[10px] border border-amber-border/75 bg-amber-soft/50 px-3 py-2.5">
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      aria-hidden="true"
                      className="inline-flex size-7 shrink-0 items-center justify-center rounded-[7px] bg-amber-soft text-amber-ink ring-1 ring-amber-border/75"
                    >
                      <RiLock2Line className="size-3.5" />
                    </span>
                    <div className="min-w-0">
                      <div className="text-xs font-semibold text-foreground">Owner 私密备注</div>
                      <div className="truncate text-[11px] text-muted-foreground">
                        已私密封存 · 点击拆封后可见，查看会留痕
                      </div>
                    </div>
                  </div>

                  <button
                    type="button"
                    onClick={() => onOpenPrivateNotes(person)}
                    className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-amber-border bg-card px-2.5 text-xs font-semibold text-amber-ink shadow-[var(--shadow-sm)] transition-colors hover:border-amber hover:bg-amber-soft focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber/35"
                  >
                    <RiLock2Line className="size-3" aria-hidden="true" />
                    <span>拆封查看</span>
                  </button>
                </div>
              </>
            )}
          </section>
        </div>
      )}
    </DetailSheet>
  )
}
