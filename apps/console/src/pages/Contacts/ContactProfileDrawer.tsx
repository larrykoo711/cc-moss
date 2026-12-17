import {
  RiAddLine,
  RiArrowDownSLine,
  RiCheckLine,
  RiCloseLine,
  RiLock2Line,
  RiRestartLine,
  RiSave3Line,
  RiSearchLine,
  RiSparklingLine,
  RiTimeLine,
} from '@remixicon/react'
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
import { MemberAvatar } from './MemberAvatar'

export interface LanguagePreset {
  code: string
  label: string
  shortLabel: string
}

export const LANGUAGE_PRESETS: readonly LanguagePreset[] = [
  { code: 'zh', label: '中文', shortLabel: '中文' },
  { code: 'en', label: 'EN', shortLabel: 'EN' },
  { code: 'ja', label: '日本語', shortLabel: '日本語' },
  { code: 'zh-en', label: '双语', shortLabel: '双语' },
]

const EXTRA_LANGUAGE_CHIPS: readonly LanguagePreset[] = [
  { code: 'zh-TW', label: '繁體', shortLabel: '繁體' },
  { code: 'ko', label: '한국어', shortLabel: '한국어' },
  { code: 'fr', label: 'Français', shortLabel: 'Français' },
  { code: 'de', label: 'Deutsch', shortLabel: 'Deutsch' },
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
    label: '北京 / 新加坡',
    shortLabel: '北京/新加坡 +8',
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
    label: '美西 · 洛杉矶',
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

export type MbtiGroupKey = 'analyst' | 'diplomat' | 'sentinel' | 'explorer'

interface MbtiGroupSpec {
  key: MbtiGroupKey
  code: string
  label: string
  types: readonly (typeof MBTI_TYPES)[number][]
  badgeClass: string
  activeBtnClass: string
  dotClass: string
}

const MBTI_GROUPS: readonly MbtiGroupSpec[] = [
  {
    key: 'analyst',
    code: 'NT',
    label: '分析家',
    types: ['INTJ', 'INTP', 'ENTJ', 'ENTP'],
    badgeClass: 'border-indigo-border bg-indigo-soft text-indigo-ink',
    activeBtnClass: 'border-indigo-border bg-indigo-soft text-indigo-ink shadow-[var(--shadow-sm)]',
    dotClass: 'bg-indigo',
  },
  {
    key: 'diplomat',
    code: 'NF',
    label: '外交家',
    types: ['INFJ', 'INFP', 'ENFJ', 'ENFP'],
    badgeClass: 'border-moss-border bg-moss-soft text-moss-ink',
    activeBtnClass: 'border-moss-border bg-moss-soft text-moss-ink shadow-[var(--shadow-sm)]',
    dotClass: 'bg-moss',
  },
  {
    key: 'sentinel',
    code: 'SJ',
    label: '守护者',
    types: ['ISTJ', 'ISFJ', 'ESTJ', 'ESFJ'],
    badgeClass: 'border-primary-border bg-primary-soft text-primary-ink',
    activeBtnClass:
      'border-primary-border bg-primary-soft text-primary-ink shadow-[var(--shadow-sm)]',
    dotClass: 'bg-primary',
  },
  {
    key: 'explorer',
    code: 'SP',
    label: '探险家',
    types: ['ISTP', 'ISFP', 'ESTP', 'ESFP'],
    badgeClass: 'border-amber-border bg-amber-soft text-amber-ink',
    activeBtnClass: 'border-amber-border bg-amber-soft text-amber-ink shadow-[var(--shadow-sm)]',
    dotClass: 'bg-amber',
  },
]

const MBTI_TEMPERAMENT_COPY: Readonly<Record<string, { short: string; phrase: string }>> = {
  INTJ: { short: '策略', phrase: '系统架构 · 逻辑决断' },
  INTP: { short: '推演', phrase: '第一性原理 · 冷静求真' },
  ENTJ: { short: '统御', phrase: '目标导向 · 果断推进' },
  ENTP: { short: '破局', phrase: '思辨敏捷 · 善用反问' },
  INFJ: { short: '洞察', phrase: '洞察共情 · 务实笃定' },
  INFP: { short: '价值', phrase: '重视初衷 · 温和坚定' },
  ENFJ: { short: '凝聚', phrase: '善于共识 · 节奏感强' },
  ENFP: { short: '灵感', phrase: '开放发散 · 热情联动' },
  ISTJ: { short: '稳健', phrase: '契约严谨 · 证据优先' },
  ISFJ: { short: '周全', phrase: '细心可靠 · 默默兜底' },
  ESTJ: { short: '执行', phrase: '秩序清晰 · 进度导向' },
  ESFJ: { short: '协同', phrase: '顾及全局 · 协作顺滑' },
  ISTP: { short: '实操', phrase: '直奔根因 · 少说多做' },
  ISFP: { short: '审美', phrase: '质感敏感 · 柔和务实' },
  ESTP: { short: '敏捷', phrase: '现场决策 · 快速试错' },
  ESFP: { short: '活力', phrase: '氛围带动 · 直观坦诚' },
}

export const AGENT_QUICK_TAGS = [
  'agent:chief',
  'agent:leader',
  'agent:worker',
  'agent:watcher',
] as const

export const HUMAN_QUICK_TAGS = ['决策者', '产品', '研发', '跨时区', '偏直接'] as const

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
} {
  switch (period) {
    case 'working':
      return {
        label: '工作中',
        tone: 'moss',
        dotClass: 'bg-moss',
        pillClass: 'border-moss-border/75 bg-moss-soft/75 text-moss-ink hover:border-moss',
      }
    case 'evening':
      return {
        label: '晚间',
        tone: 'amber',
        dotClass: 'bg-amber',
        pillClass: 'border-amber-border/75 bg-amber-soft/70 text-amber-ink hover:border-amber',
      }
    default:
      return {
        label: '非工作时间',
        tone: 'indigo',
        dotClass: 'bg-indigo',
        pillClass: 'border-indigo-border/75 bg-indigo-soft/65 text-indigo-ink hover:border-indigo',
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

export function getMbtiGroupSpec(rawMbti: string | null | undefined): MbtiGroupSpec {
  const base = (rawMbti ?? '').trim().toUpperCase().split('-')[0] ?? ''
  return (
    MBTI_GROUPS.find((g) => g.types.includes(base as (typeof MBTI_TYPES)[number])) ??
    MBTI_GROUPS[0]!
  )
}

function getMbtiTemperamentCopy(base: string): { short: string; phrase: string } | null {
  return MBTI_TEMPERAMENT_COPY[base.toUpperCase()] ?? null
}

function splitMbti(raw: string | null | undefined): { base: string; variant: MbtiVariant } {
  const clean = (raw ?? '').trim().toUpperCase()
  if (!clean) return { base: '', variant: '' }
  const [base, suffix] = clean.split('-')
  const variant: MbtiVariant = suffix === 'A' || suffix === 'T' ? suffix : ''
  return { base: base ?? '', variant }
}

function normalizeConfidenceStep(raw: string | null | undefined): ContactMbtiConfidence {
  if (raw === 'low') return 'low'
  if (raw === 'medium' || raw === 'high') return 'medium'
  return 'confirmed'
}

function confidenceStepDots(conf: ContactMbtiConfidence): number {
  if (conf === 'low') return 1
  if (conf === 'medium' || conf === 'high') return 2
  return 3
}

function nextConfidenceStep(conf: ContactMbtiConfidence): ContactMbtiConfidence {
  if (conf === 'low') return 'medium'
  if (conf === 'medium' || conf === 'high') return 'confirmed'
  return 'low'
}

function resolveTimezoneDisplayLabel(tz: string): string {
  const clean = tz.trim()
  if (!clean) return '未设置时区'
  const match = IANA_CATALOG.find((item) => item.iana === clean)
  return match ? `${match.city} · ${match.iana}` : clean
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
  const [customLangOpen, setCustomLangOpen] = useState(false)
  const [timezone, setTimezone] = useState('')
  const [tzPickerOpen, setTzPickerOpen] = useState(false)
  const [tzSearch, setTzSearch] = useState('')
  const [mbtiBase, setMbtiBase] = useState('')
  const [mbtiVariant, setMbtiVariant] = useState<MbtiVariant>('')
  const [mbtiConfidence, setMbtiConfidence] = useState<ContactMbtiConfidence>('confirmed')
  const [mbtiNotes, setMbtiNotes] = useState('')
  const [mbtiPickerOpen, setMbtiPickerOpen] = useState(false)
  const [mbtiTouched, setMbtiTouched] = useState(false)
  const [tags, setTags] = useState<string[]>([])
  const [tagDraft, setTagDraft] = useState('')
  const [addingTag, setAddingTag] = useState(false)
  const [role, setRole] = useState('')
  const [saving, setSaving] = useState(false)
  const [clockNowMs, setClockNowMs] = useState(() => Date.now())

  const customLangInputRef = useRef<HTMLInputElement>(null)
  const tzSearchInputRef = useRef<HTMLInputElement>(null)
  const tagInputRef = useRef<HTMLInputElement>(null)

  const hydrateFromPerson = useCallback((target: ContactColleague) => {
    const initLang = target.language ?? ''
    setLanguage(initLang)
    const matchesPrimaryLang =
      !initLang ||
      LANGUAGE_PRESETS.some((p) => p.code.toLowerCase() === initLang.trim().toLowerCase())
    setCustomLangOpen(!matchesPrimaryLang)
    setTimezone(target.timezone ?? '')
    setTzPickerOpen(false)
    setTzSearch('')
    const parsedMbti = splitMbti(target.mbti)
    setMbtiBase(parsedMbti.base)
    setMbtiVariant(parsedMbti.variant)
    setMbtiConfidence(normalizeConfidenceStep(target.mbti_confidence))
    setMbtiNotes(target.mbti_notes ?? '')
    setMbtiPickerOpen(false)
    setMbtiTouched(false)
    setTags([...(target.tags ?? [])])
    setTagDraft('')
    setAddingTag(false)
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

  useEffect(() => {
    if (customLangOpen) customLangInputRef.current?.focus()
  }, [customLangOpen])

  useEffect(() => {
    if (tzPickerOpen) tzSearchInputRef.current?.focus()
  }, [tzPickerOpen])

  useEffect(() => {
    if (addingTag) tagInputRef.current?.focus()
  }, [addingTag])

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
    } else if (e.key === 'Escape') {
      e.preventDefault()
      setTagDraft('')
      setAddingTag(false)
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
    setMbtiBase(nextBase)
    if (!person?.mbti || nextBase !== splitMbti(person.mbti).base) {
      setMbtiConfidence('confirmed')
    }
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
        description: `${person.name} 的沟通基准、认知画像与标签已更新`,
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
  const kindCaption = isOwner ? 'Owner' : isAgent ? 'Agent 同事' : '人类同事'
  const presenceMeta = formatPresenceMeta(person?.presence)
  const statusLine = [person?.status_emoji, person?.status_text].filter(Boolean).join(' ')
  const primaryQuickTags = isAgent ? AGENT_QUICK_TAGS : HUMAN_QUICK_TAGS
  const mbtiGroupSpec = mbtiBase ? getMbtiGroupSpec(mbtiBase) : null
  const mbtiCopy = mbtiBase ? getMbtiTemperamentCopy(mbtiBase) : null
  const filledDots = confidenceStepDots(mbtiConfidence)
  const langUnset = !language.trim()
  const tzUnset = !timezone.trim()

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
            <span className="inline-flex shrink-0 items-center rounded-full border border-border/80 bg-surface-stage px-2 py-0.5 text-[10.5px] font-medium text-muted-foreground">
              {kindCaption}
            </span>
          </span>
        ) : (
          '同事画像'
        )
      }
      description={
        person ? (
          <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 pt-0.5 text-xs text-muted-foreground">
            {person.username && (
              <span className="font-mono text-[11.5px] text-foreground/75">@{person.username}</span>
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
            <span
              aria-hidden="true"
              className={cn(
                'size-1.5 shrink-0 rounded-full',
                isDirty ? 'bg-amber' : 'bg-moss',
              )}
            />
            <span className={cn('truncate', isDirty ? 'font-medium text-foreground' : 'text-muted-foreground')}>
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
        <div className="space-y-6">
          {/* 1. Live Time & Atmosphere Strip */}
          <div
            data-slot="timezone-live-preview"
            className="rounded-[var(--r-card)] border border-border/70 bg-card px-4 py-3 shadow-[var(--shadow-sm)]"
          >
            <div className="flex items-center justify-between gap-3">
              <div className="flex min-w-0 items-baseline gap-2.5">
                {livePreview ? (
                  <>
                    <span className="font-mono text-[22px] leading-none font-semibold tracking-[-0.03em] text-foreground tabular-nums">
                      {livePreview.hhmm}
                    </span>
                    <span className="font-mono text-[11px] font-medium text-muted-foreground tabular-nums">
                      {livePreview.offset_label}
                    </span>
                    <span className="hidden truncate text-[11px] text-subtle sm:inline">
                      {timezone.trim()}
                    </span>
                  </>
                ) : (
                  <span className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
                    <RiTimeLine className="size-3.5 text-subtle" aria-hidden="true" />
                    <span>
                      {timezone.trim()
                        ? `自定义时区 · ${timezone.trim()}`
                        : '设定时区后将实时显示当地时间与作息氛围'}
                    </span>
                  </span>
                )}
              </div>

              {livePreview && previewPeriodMeta && (
                <StatusPill tone={previewPeriodMeta.tone} size="xs" dot>
                  {previewPeriodMeta.label}
                </StatusPill>
              )}
            </div>

            {statusLine && (
              <div className="mt-2.5 flex items-center gap-2 border-t border-border/55 pt-2 text-xs text-muted-foreground">
                <span className="shrink-0 text-[10.5px] font-medium tracking-[0.02em] text-subtle">
                  Slack 状态
                </span>
                <span className="truncate text-foreground/85">{statusLine}</span>
              </div>
            )}
          </div>

          {/* 2. Essential Communication Axis (Hairline Key-Value Inspector Rows) */}
          <section data-slot="profile-required-section" aria-label="沟通基准" className="space-y-2">
            <div className="flex items-center justify-between px-0.5">
              <h3 className="m-0 text-[11px] font-semibold tracking-[0.04em] text-muted-foreground uppercase">
                沟通基准
              </h3>
              {(langUnset || tzUnset) && (
                <span className="inline-flex items-center gap-1 text-[11px] font-medium text-amber-ink">
                  <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                  <span>有必选项待补全</span>
                </span>
              )}
            </div>

            <div className="divide-y divide-border/60 border-y border-border/60">
              {/* Row 2a: Language */}
              <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-start sm:gap-4">
                <div className="flex shrink-0 items-center justify-between sm:w-20 sm:flex-col sm:items-start sm:gap-1 sm:pt-1.5">
                  <span className="text-xs font-medium text-muted-foreground">沟通语言</span>
                  {langUnset && (
                    <span className="inline-flex items-center gap-1 text-[10.5px] font-medium text-amber-ink">
                      <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                      <span>待补全</span>
                    </span>
                  )}
                </div>

                <div className="min-w-0 flex-1 space-y-2">
                  <div
                    role="group"
                    aria-label="选择沟通语言"
                    className="inline-flex max-w-full flex-wrap items-center gap-1 rounded-[10px] border border-border/70 bg-surface-stage p-1"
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
                          onClick={() => {
                            setLanguage(preset.code)
                            setCustomLangOpen(false)
                          }}
                          className={cn(
                            'inline-flex h-7 cursor-pointer items-center gap-1 rounded-[6px] px-2.5 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                            selected
                              ? 'bg-card text-foreground shadow-[var(--shadow-sm)] ring-1 ring-border/75'
                              : 'text-muted-foreground hover:text-foreground',
                          )}
                        >
                          <span>{preset.label}</span>
                        </button>
                      )
                    })}

                    <button
                      type="button"
                      aria-expanded={customLangOpen}
                      onClick={() => setCustomLangOpen((prev) => !prev)}
                      className={cn(
                        'inline-flex h-7 cursor-pointer items-center gap-1 rounded-[6px] px-2 text-[11.5px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                        customLangOpen
                          ? 'bg-card text-primary-ink shadow-[var(--shadow-sm)] ring-1 ring-primary-border/75'
                          : 'text-muted-foreground hover:text-foreground',
                      )}
                    >
                      <RiAddLine className="size-3" aria-hidden="true" />
                      <span>
                        {!customLangOpen &&
                        language.trim() &&
                        !LANGUAGE_PRESETS.some(
                          (p) => p.code.toLowerCase() === language.trim().toLowerCase(),
                        )
                          ? formatLanguageLabel(language)
                          : '其他'}
                      </span>
                    </button>
                  </div>

                  {customLangOpen && (
                    <div className="space-y-1.5 pt-0.5">
                      <label htmlFor="contact-language-input" className="sr-only">
                        自定义沟通语言
                      </label>
                      <input
                        ref={customLangInputRef}
                        id="contact-language-input"
                        type="text"
                        value={language}
                        onCompositionStart={langIme.onCompositionStart}
                        onCompositionEnd={langIme.onCompositionEnd}
                        onChange={(e) => setLanguage(e.target.value)}
                        onKeyDown={(e) => {
                          if (langIme.isGuardedKey(e)) return
                          if (e.key === 'Enter') {
                            e.preventDefault()
                            setCustomLangOpen(false)
                          }
                        }}
                        placeholder="输入语言码，如 zh-TW / ko / fr / de"
                        className="h-8 w-full rounded-[var(--r-input)] border border-border-control bg-input-surface px-2.5 font-mono text-xs text-foreground outline-none transition-colors placeholder:font-sans placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20"
                      />
                      <div className="flex flex-wrap items-center gap-1">
                        {EXTRA_LANGUAGE_CHIPS.map((chip) => {
                          const active =
                            language.trim().toLowerCase() === chip.code.toLowerCase()
                          return (
                            <button
                              key={chip.code}
                              type="button"
                              onClick={() => setLanguage(chip.code)}
                              className={cn(
                                'inline-flex h-6 cursor-pointer items-center gap-1 rounded-full border px-2 text-[11px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                                active
                                  ? 'border-primary-border bg-primary-soft font-medium text-primary-ink'
                                  : 'border-border/75 bg-card text-muted-foreground hover:border-border-control hover:text-foreground',
                              )}
                            >
                              <span>{chip.label}</span>
                              <span className="font-mono text-[10px] opacity-65">{chip.code}</span>
                            </button>
                          )
                        })}
                      </div>
                    </div>
                  )}
                </div>
              </div>

              {/* Row 2b: Timezone */}
              <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-start sm:gap-4">
                <div className="flex shrink-0 items-center justify-between sm:w-20 sm:flex-col sm:items-start sm:gap-1 sm:pt-2">
                  <span className="text-xs font-medium text-muted-foreground">所在时区</span>
                  {tzUnset && (
                    <span className="inline-flex items-center gap-1 text-[10.5px] font-medium text-amber-ink">
                      <span aria-hidden="true" className="size-1.5 rounded-full bg-amber" />
                      <span>待补全</span>
                    </span>
                  )}
                </div>

                <div className="min-w-0 flex-1 space-y-2">
                  {/* Searchable IANA Trigger */}
                  <button
                    type="button"
                    aria-expanded={tzPickerOpen}
                    aria-label="选择所在时区"
                    onClick={() => setTzPickerOpen((prev) => !prev)}
                    className={cn(
                      'flex h-9 w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control)] border bg-input-surface px-3 text-xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25',
                      tzPickerOpen
                        ? 'border-primary ring-2 ring-primary/15'
                        : 'border-border-control hover:border-primary-border',
                    )}
                  >
                    <span
                      className={cn(
                        'truncate font-medium',
                        timezone.trim() ? 'text-foreground' : 'text-subtle',
                      )}
                    >
                      {timezone.trim() ? resolveTimezoneDisplayLabel(timezone) : '选择 IANA 时区或输入 UTC±H…'}
                    </span>

                    <span className="flex shrink-0 items-center gap-1.5">
                      {livePreview && (
                        <span className="font-mono text-[11px] text-muted-foreground tabular-nums">
                          {livePreview.hhmm}
                        </span>
                      )}
                      <RiArrowDownSLine
                        className={cn(
                          'size-3.5 text-muted-foreground transition-transform duration-150',
                          tzPickerOpen && 'rotate-180',
                        )}
                        aria-hidden="true"
                      />
                    </span>
                  </button>

                  {/* Quick One-Click Timezone Presets */}
                  <div className="flex flex-wrap gap-1.5">
                    {TIMEZONE_PRESETS.map((preset) => {
                      const selected = timezone.trim() === preset.iana
                      return (
                        <button
                          key={preset.iana}
                          type="button"
                          aria-pressed={selected}
                          data-slot={`tz-preset-${preset.iana}`}
                          onClick={() => {
                            setTimezone(preset.iana)
                            setTzPickerOpen(false)
                            setTzSearch('')
                          }}
                          className={cn(
                            'inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-full border px-2.5 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                            selected
                              ? 'border-primary-border bg-primary-soft text-primary-ink'
                              : 'border-border/75 bg-card text-muted-foreground hover:border-border-control hover:text-foreground',
                          )}
                        >
                          <span>{preset.shortLabel}</span>
                        </button>
                      )
                    })}
                  </div>

                  {/* Collapsible Searchable IANA Selector */}
                  {tzPickerOpen && (
                    <div
                      data-slot="timezone-picker-panel"
                      className="overflow-hidden rounded-[var(--r-card)] border border-border-control bg-card shadow-[var(--shadow-sm)]"
                    >
                      <div className="flex items-center gap-2 border-b border-border/60 bg-input-surface px-2.5">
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
                            } else if (e.key === 'Escape') {
                              e.preventDefault()
                              setTzPickerOpen(false)
                            }
                          }}
                          placeholder="搜索城市、IANA（如 Asia/Singapore）或直接输入 UTC+8 回车"
                          className="h-8.5 w-full bg-transparent text-xs text-foreground outline-none placeholder:text-subtle"
                        />
                        {tzSearch && (
                          <button
                            type="button"
                            aria-label="清空搜索"
                            onClick={() => setTzSearch('')}
                            className="inline-flex size-5 cursor-pointer items-center justify-center rounded-full text-muted-foreground hover:bg-surface-stage hover:text-foreground"
                          >
                            <RiCloseLine className="size-3" aria-hidden="true" />
                          </button>
                        )}
                      </div>

                      <div className="max-h-44 divide-y divide-border/40 overflow-y-auto overscroll-contain p-1">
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
                                'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] px-2.5 py-1.5 text-left text-xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                                selected
                                  ? 'bg-primary-soft text-primary-ink'
                                  : 'text-foreground hover:bg-surface-stage',
                              )}
                            >
                              <div className="flex min-w-0 items-center gap-2">
                                <span className="truncate font-medium">{item.city}</span>
                                <span className="truncate font-mono text-[10.5px] text-subtle">
                                  {item.iana}
                                </span>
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
                                {selected && (
                                  <RiCheckLine
                                    className="size-3.5 text-primary-ink"
                                    aria-hidden="true"
                                  />
                                )}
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
                              className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] px-2.5 py-2 text-left text-xs text-primary-ink hover:bg-primary-soft/60"
                            >
                              <span>使用自定义时区「{tzSearch.trim()}」</span>
                              <span className="font-mono text-[10.5px] opacity-75">Enter</span>
                            </button>
                          )}
                      </div>
                    </div>
                  )}
                </div>
              </div>
            </div>
          </section>

          {/* 3. Cognitive Style / MBTI Portrait (Optional · Evolving) */}
          <section data-slot="profile-mbti-section" aria-label="认知画像" className="space-y-2">
            <div className="flex items-center justify-between px-0.5">
              <div className="flex items-baseline gap-2">
                <h3 className="m-0 text-[11px] font-semibold tracking-[0.04em] text-muted-foreground uppercase">
                  认知画像
                </h3>
                <span className="text-[11px] text-subtle">可选 · 随对话演进</span>
              </div>
            </div>

            <div className="space-y-3 border-y border-border/60 py-3.5">
              {/* MBTI Portrait Summary Row */}
              {mbtiBase && mbtiGroupSpec ? (
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="flex min-w-0 items-center gap-3">
                    <span
                      className={cn(
                        'inline-flex h-9 min-w-[68px] shrink-0 items-center justify-center rounded-[var(--r-control)] border px-2.5 font-mono text-sm font-bold tracking-[0.06em]',
                        mbtiGroupSpec.badgeClass,
                      )}
                    >
                      {composedMbti}
                    </span>

                    <div className="min-w-0 space-y-0.5">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-xs font-medium text-foreground">
                          {mbtiCopy?.phrase ?? mbtiGroupSpec.label}
                        </span>

                        {/* Tactile 3-Dot Confidence Meter */}
                        <MossTooltip content="点击切换置信度：初步 → 较准 → 确认">
                          <button
                            type="button"
                            data-slot="mbti-confidence-btn"
                            aria-label={`MBTI 置信度：${formatMbtiConfidenceLabel(mbtiConfidence)}，点击切换`}
                            onClick={() => {
                              setMbtiTouched(true)
                              setMbtiConfidence((prev) => nextConfidenceStep(prev))
                            }}
                            className="inline-flex h-5.5 cursor-pointer items-center gap-1.5 rounded-full border border-border/80 bg-card px-2 text-[10.5px] font-medium text-muted-foreground transition-colors hover:border-border-control hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                          >
                            <span className="inline-flex items-center gap-0.5" aria-hidden="true">
                              {[1, 2, 3].map((step) => (
                                <span
                                  key={step}
                                  className={cn(
                                    'size-1.5 rounded-full transition-colors',
                                    step <= filledDots
                                      ? mbtiGroupSpec.dotClass
                                      : 'bg-border-control',
                                  )}
                                />
                              ))}
                            </span>
                            <span>{formatMbtiConfidenceLabel(mbtiConfidence)}</span>
                          </button>
                        </MossTooltip>
                      </div>

                      {person.mbti && isInferredMbti(person.mbti_confidence) && !mbtiTouched && (
                        <p className="m-0 inline-flex items-center gap-1 text-[11px] text-muted-foreground">
                          <RiSparklingLine
                            className="size-3 shrink-0 text-indigo-ink"
                            aria-hidden="true"
                          />
                          <span>Moss 对话推测，点击置信度或保存即可确认</span>
                        </p>
                      )}
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      aria-expanded={mbtiPickerOpen}
                      onClick={() => setMbtiPickerOpen((prev) => !prev)}
                      className="inline-flex h-7 cursor-pointer items-center rounded-[var(--r-control-sm)] px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                    >
                      {mbtiPickerOpen ? '收起' : '更换'}
                    </button>
                    <button
                      type="button"
                      data-slot="mbti-clear-btn"
                      onClick={handleClearMbti}
                      className="inline-flex h-7 cursor-pointer items-center rounded-[var(--r-control-sm)] px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-crimson-soft hover:text-crimson-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-crimson/35"
                    >
                      清除
                    </button>
                  </div>
                </div>
              ) : (
                <div className="flex items-center justify-between gap-3">
                  <div className="space-y-0.5">
                    <div className="text-xs font-medium text-foreground">未设定 MBTI 画像</div>
                    <p className="m-0 text-[11px] text-muted-foreground">
                      帮助 Moss 拿捏沟通节奏与信息密度
                    </p>
                  </div>
                  <button
                    type="button"
                    aria-expanded={mbtiPickerOpen}
                    onClick={() => setMbtiPickerOpen((prev) => !prev)}
                    className="inline-flex h-7.5 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border-control bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                  >
                    <span>{mbtiPickerOpen ? '收起网格' : '选择类型'}</span>
                  </button>
                </div>
              )}

              {/* Collapsible 4-Group x 4-Type Compact Grid */}
              {mbtiPickerOpen && (
                <div
                  data-slot="mbti-grid-picker"
                  className="space-y-2.5 rounded-[var(--r-card)] border border-border/75 bg-surface-stage/65 p-3"
                >
                  <div className="space-y-2" role="group" aria-label="按四大气质分组选择 MBTI">
                    {MBTI_GROUPS.map((group) => (
                      <div
                        key={group.key}
                        className="grid grid-cols-1 gap-1.5 sm:grid-cols-[68px_minmax(0,1fr)] sm:items-center"
                      >
                        <div className="flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
                          <span
                            aria-hidden="true"
                            className={cn('size-1.5 shrink-0 rounded-full', group.dotClass)}
                          />
                          <span>{group.label}</span>
                        </div>

                        <div className="grid grid-cols-4 gap-1.5">
                          {group.types.map((code) => {
                            const selected = mbtiBase === code
                            const copy = getMbtiTemperamentCopy(code)
                            return (
                              <button
                                key={code}
                                type="button"
                                aria-pressed={selected}
                                onClick={() => handleSelectMbtiBase(code)}
                                className={cn(
                                  'flex h-10 cursor-pointer flex-col items-center justify-center rounded-[var(--r-control-sm)] border px-1.5 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                                  selected
                                    ? group.activeBtnClass
                                    : 'border-border/75 bg-card text-foreground hover:border-border-control hover:bg-surface-stage',
                                )}
                              >
                                <span className="font-mono text-xs leading-tight font-semibold tracking-[0.03em]">
                                  {code}
                                </span>
                                {copy && (
                                  <span className="text-[10px] leading-tight opacity-70">
                                    {copy.short}
                                  </span>
                                )}
                              </button>
                            )
                          })}
                        </div>
                      </div>
                    ))}
                  </div>

                  {mbtiBase && (
                    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border/60 pt-2.5">
                      <span className="text-[11px] text-muted-foreground">人格变体</span>
                      <div className="inline-flex items-center gap-1 rounded-[8px] border border-border/70 bg-card p-0.5">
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
                            aria-pressed={mbtiVariant === opt.value}
                            onClick={() => {
                              setMbtiTouched(true)
                              setMbtiVariant(opt.value)
                            }}
                            className={cn(
                              'inline-flex h-6 cursor-pointer items-center rounded-[5px] px-2 text-[11px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                              mbtiVariant === opt.value
                                ? 'bg-surface-stage text-foreground shadow-[var(--shadow-sm)]'
                                : 'text-muted-foreground hover:text-foreground',
                            )}
                          >
                            {opt.label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* Whisper-Quiet Observation Notes Input */}
              <div className="pt-0.5">
                <label htmlFor="contact-mbti-notes-input" className="sr-only">
                  沟通风格观察依据
                </label>
                <input
                  id="contact-mbti-notes-input"
                  type="text"
                  value={mbtiNotes}
                  disabled={!mbtiBase}
                  onChange={(e) => setMbtiNotes(e.target.value)}
                  placeholder={
                    mbtiBase
                      ? '记录对话中的沟通风格线索，供 Moss 持续校准…'
                      : '选定 MBTI 后可记录沟通风格观察线索…'
                  }
                  className="h-8 w-full rounded-[var(--r-input)] border border-transparent bg-transparent px-2 text-xs text-foreground outline-none transition-colors placeholder:text-subtle hover:bg-surface-stage/70 focus:border-border-control focus:bg-input-surface focus-visible:ring-2 focus-visible:ring-primary/20 disabled:cursor-not-allowed disabled:opacity-50"
                />
              </div>
            </div>
          </section>

          {/* 4. Relationship Tags, Role & Context */}
          <section data-slot="profile-tags-section" aria-label="标签与上下文" className="space-y-2">
            <div className="flex items-center justify-between px-0.5">
              <h3 className="m-0 text-[11px] font-semibold tracking-[0.04em] text-muted-foreground uppercase">
                标签与上下文
              </h3>
              <span className="font-mono text-[10.5px] text-subtle tabular-nums">
                {tags.length}/16
              </span>
            </div>

            <div className="divide-y divide-border/60 border-y border-border/60">
              {/* Row 4a: Relationship Tags */}
              <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-start sm:gap-4">
                <span className="shrink-0 text-xs font-medium text-muted-foreground sm:w-20 sm:pt-1">
                  关系标签
                </span>

                <div className="min-w-0 flex-1 space-y-2.5">
                  <div className="flex flex-wrap items-center gap-1.5">
                    {tags.map((tag) => (
                      <span
                        key={tag}
                        className="group/chip inline-flex h-7 items-center gap-1 rounded-full border border-border-control/85 bg-card pr-1.5 pl-2.5 text-xs font-medium text-foreground"
                      >
                        <span className="max-w-[168px] truncate">{tag}</span>
                        <button
                          type="button"
                          aria-label={`移除标签 ${tag}`}
                          onClick={() => setTags((prev) => prev.filter((item) => item !== tag))}
                          className="inline-flex size-4 cursor-pointer items-center justify-center rounded-full text-muted-foreground/75 transition-colors hover:bg-crimson-soft hover:text-crimson-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-crimson/35"
                        >
                          <RiCloseLine className="size-3" aria-hidden="true" />
                        </button>
                      </span>
                    ))}

                    {!addingTag && tags.length < 16 && (
                      <button
                        type="button"
                        data-slot="add-tag-trigger"
                        onClick={() => setAddingTag(true)}
                        className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full border border-dashed border-border-control bg-transparent px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:border-primary-border hover:bg-primary-soft/50 hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                      >
                        <RiAddLine className="size-3.5" aria-hidden="true" />
                        <span>标签</span>
                      </button>
                    )}
                  </div>

                  {addingTag && (
                    <div className="space-y-2">
                      <div className="flex items-center gap-1.5">
                        <label htmlFor="contact-tags-input" className="sr-only">
                          新增关系标签
                        </label>
                        <input
                          ref={tagInputRef}
                          id="contact-tags-input"
                          type="text"
                          value={tagDraft}
                          onCompositionStart={tagIme.onCompositionStart}
                          onCompositionEnd={tagIme.onCompositionEnd}
                          onChange={(e) => setTagDraft(e.target.value)}
                          onKeyDown={handleTagInputKeyDown}
                          placeholder="输入标签后回车或逗号添加"
                          className="h-8 flex-1 rounded-[var(--r-input)] border border-border-control bg-input-surface px-2.5 text-xs text-foreground outline-none transition-colors placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20"
                        />
                        <button
                          type="button"
                          aria-label="确认添加标签"
                          disabled={!tagDraft.trim() || tags.length >= 16}
                          onClick={() => {
                            addTagValue(tagDraft)
                            setTagDraft('')
                            tagInputRef.current?.focus()
                          }}
                          className="inline-flex h-8 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-border-control bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 disabled:cursor-not-allowed disabled:opacity-45"
                        >
                          <RiCheckLine className="size-3.5" aria-hidden="true" />
                          <span>添加</span>
                        </button>
                        <button
                          type="button"
                          aria-label="收起标签输入"
                          onClick={() => {
                            setTagDraft('')
                            setAddingTag(false)
                          }}
                          className="inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-colors hover:bg-surface-stage hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                        >
                          <RiCloseLine className="size-3.5" aria-hidden="true" />
                        </button>
                      </div>

                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="text-[10.5px] text-subtle">推荐：</span>
                        {primaryQuickTags.map((chip) => {
                          const active = tags.some((t) => t.toLowerCase() === chip.toLowerCase())
                          return (
                            <button
                              key={chip}
                              type="button"
                              onClick={() => handleToggleQuickTag(chip)}
                              className={cn(
                                'inline-flex h-6 cursor-pointer items-center gap-1 rounded-full border px-2 text-[11px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35',
                                active
                                  ? 'border-moss-border bg-moss-soft font-medium text-moss-ink'
                                  : 'border-border/80 bg-card text-muted-foreground hover:border-primary-border hover:text-foreground',
                              )}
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
                  )}
                </div>
              </div>

              {/* Row 4b: Role / Title */}
              <div className="flex flex-col gap-1.5 py-2.5 sm:flex-row sm:items-center sm:gap-4">
                <label
                  htmlFor="contact-role-input"
                  className="shrink-0 text-xs font-medium text-muted-foreground sm:w-20"
                >
                  岗位角色
                </label>
                <input
                  id="contact-role-input"
                  type="text"
                  value={role}
                  onChange={(e) => setRole(e.target.value)}
                  placeholder="例如：架构师、产品负责人、发布协作 Agent"
                  className="h-8 flex-1 rounded-[var(--r-input)] border border-transparent bg-transparent px-2 text-xs text-foreground outline-none transition-colors placeholder:text-subtle hover:bg-surface-stage/70 focus:border-border-control focus:bg-input-surface focus-visible:ring-2 focus-visible:ring-primary/20"
                />
              </div>

              {/* Row 4c: Private Notes Bridge (when present) */}
              {person.has_private_notes && onOpenPrivateNotes && (
                <div className="flex items-center justify-between gap-4 py-2.5">
                  <span className="shrink-0 text-xs font-medium text-muted-foreground sm:w-20">
                    私密备注
                  </span>
                  <div className="flex flex-1 items-center justify-between gap-2">
                    <span className="text-xs text-muted-foreground">
                      已封存 · 默认不入 DOM，拆封计入审计
                    </span>
                    <button
                      type="button"
                      onClick={() => onOpenPrivateNotes(person)}
                      className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-amber-border/80 bg-amber-soft/75 px-2.5 text-xs font-medium text-amber-ink transition-colors hover:border-amber hover:bg-amber-soft focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber/35"
                    >
                      <RiLock2Line className="size-3" aria-hidden="true" />
                      <span>拆封查看</span>
                    </button>
                  </div>
                </div>
              )}
            </div>
          </section>
        </div>
      )}
    </DetailSheet>
  )
}
