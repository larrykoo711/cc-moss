import {
  RiCompass3Fill,
  RiFlashlightFill,
  RiFlaskFill,
  RiHeart2Fill,
  RiLightbulbFlashFill,
  RiMagicFill,
  RiMusic2Fill,
  RiPaletteFill,
  RiQuillPenFill,
  RiScales3Fill,
  RiShieldCheckFill,
  RiSparkling2Fill,
  RiSunFill,
  RiTeamFill,
  RiToolsFill,
  RiVipCrownFill,
  type RemixiconComponentType,
} from '@remixicon/react'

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

export type MbtiCode = (typeof MBTI_TYPES)[number]
export type MbtiVariant = '' | 'A' | 'T'
export type MbtiGroupKey = 'analyst' | 'diplomat' | 'sentinel' | 'explorer'

export interface MbtiGroupSpec {
  key: MbtiGroupKey
  code: 'NT' | 'NF' | 'SJ' | 'SP'
  label: string
  types: readonly MbtiCode[]
  dotClass: string
  badgeClass: string
  tabActiveClass: string
}

export interface MbtiTypeMeta {
  code: MbtiCode
  group: MbtiGroupKey
  groupLabel: string
  archetype: string
  trait: string
  iconName: string
  icon: RemixiconComponentType
  dotClass: string
  solidIconClass: string
  softIconClass: string
  pillClass: string
  cardWashClass: string
  tileActiveClass: string
  accentTextClass: string
}

export const MBTI_GROUPS: readonly MbtiGroupSpec[] = [
  {
    key: 'analyst',
    code: 'NT',
    label: '分析家',
    types: ['INTJ', 'INTP', 'ENTJ', 'ENTP'],
    dotClass: 'bg-violet-500',
    badgeClass:
      'border-violet-500/28 bg-violet-500/10 text-violet-700 dark:border-violet-400/30 dark:bg-violet-400/15 dark:text-violet-300',
    tabActiveClass:
      'border-violet-500/35 bg-violet-500/12 text-violet-700 dark:border-violet-400/35 dark:bg-violet-400/18 dark:text-violet-200',
  },
  {
    key: 'diplomat',
    code: 'NF',
    label: '外交家',
    types: ['INFJ', 'INFP', 'ENFJ', 'ENFP'],
    dotClass: 'bg-emerald-500',
    badgeClass:
      'border-emerald-500/28 bg-emerald-500/10 text-emerald-700 dark:border-emerald-400/30 dark:bg-emerald-400/15 dark:text-emerald-300',
    tabActiveClass:
      'border-emerald-500/35 bg-emerald-500/12 text-emerald-700 dark:border-emerald-400/35 dark:bg-emerald-400/18 dark:text-emerald-200',
  },
  {
    key: 'sentinel',
    code: 'SJ',
    label: '守护者',
    types: ['ISTJ', 'ISFJ', 'ESTJ', 'ESFJ'],
    dotClass: 'bg-sky-500',
    badgeClass:
      'border-sky-500/28 bg-sky-500/10 text-sky-700 dark:border-sky-400/30 dark:bg-sky-400/15 dark:text-sky-300',
    tabActiveClass:
      'border-sky-500/35 bg-sky-500/12 text-sky-700 dark:border-sky-400/35 dark:bg-sky-400/18 dark:text-sky-200',
  },
  {
    key: 'explorer',
    code: 'SP',
    label: '探险家',
    types: ['ISTP', 'ISFP', 'ESTP', 'ESFP'],
    dotClass: 'bg-amber-500',
    badgeClass:
      'border-amber-500/28 bg-amber-500/10 text-amber-700 dark:border-amber-400/30 dark:bg-amber-400/15 dark:text-amber-300',
    tabActiveClass:
      'border-amber-500/35 bg-amber-500/12 text-amber-700 dark:border-amber-400/35 dark:bg-amber-400/18 dark:text-amber-200',
  },
]

/**
 * Full 16-MBTI catalog with individual Tailwind v4 color palettes and distinct RemixIcons.
 * Every utility string is spelled out literally so Tailwind v4 scans and emits all tokens cleanly.
 */
export const MBTI_CATALOG: readonly MbtiTypeMeta[] = [
  // Analysts (NT - Indigo / Violet / Purple / Fuchsia)
  {
    code: 'INTJ',
    group: 'analyst',
    groupLabel: '分析家',
    archetype: '建筑师',
    trait: '战略全局 · 极简笃定',
    iconName: 'RiCompass3Fill',
    icon: RiCompass3Fill,
    dotClass: 'bg-indigo-500',
    solidIconClass: 'bg-indigo-600 text-white shadow-xs dark:bg-indigo-500',
    softIconClass:
      'bg-indigo-500/12 text-indigo-600 ring-1 ring-indigo-500/20 dark:bg-indigo-400/16 dark:text-indigo-300 dark:ring-indigo-400/25',
    pillClass:
      'border-indigo-500/28 bg-indigo-500/10 text-indigo-700 hover:border-indigo-500/45 hover:bg-indigo-500/16 dark:border-indigo-400/30 dark:bg-indigo-400/14 dark:text-indigo-300 dark:hover:bg-indigo-400/22',
    cardWashClass:
      'border-indigo-500/30 bg-indigo-50/75 hover:border-indigo-500/50 dark:border-indigo-400/30 dark:bg-indigo-500/10 dark:hover:border-indigo-400/45',
    tileActiveClass:
      'border-indigo-500/45 bg-indigo-50/90 ring-1 ring-indigo-500/20 dark:border-indigo-400/45 dark:bg-indigo-500/16',
    accentTextClass: 'text-indigo-700 dark:text-indigo-300',
  },
  {
    code: 'INTP',
    group: 'analyst',
    groupLabel: '分析家',
    archetype: '逻辑学家',
    trait: '抽丝剥茧 · 好奇严谨',
    iconName: 'RiFlaskFill',
    icon: RiFlaskFill,
    dotClass: 'bg-violet-500',
    solidIconClass: 'bg-violet-600 text-white shadow-xs dark:bg-violet-500',
    softIconClass:
      'bg-violet-500/12 text-violet-600 ring-1 ring-violet-500/20 dark:bg-violet-400/16 dark:text-violet-300 dark:ring-violet-400/25',
    pillClass:
      'border-violet-500/28 bg-violet-500/10 text-violet-700 hover:border-violet-500/45 hover:bg-violet-500/16 dark:border-violet-400/30 dark:bg-violet-400/14 dark:text-violet-300 dark:hover:bg-violet-400/22',
    cardWashClass:
      'border-violet-500/30 bg-violet-50/75 hover:border-violet-500/50 dark:border-violet-400/30 dark:bg-violet-500/10 dark:hover:border-violet-400/45',
    tileActiveClass:
      'border-violet-500/45 bg-violet-50/90 ring-1 ring-violet-500/20 dark:border-violet-400/45 dark:bg-violet-500/16',
    accentTextClass: 'text-violet-700 dark:text-violet-300',
  },
  {
    code: 'ENTJ',
    group: 'analyst',
    groupLabel: '分析家',
    archetype: '指挥官',
    trait: '决断高效 · 目标驱动',
    iconName: 'RiVipCrownFill',
    icon: RiVipCrownFill,
    dotClass: 'bg-purple-500',
    solidIconClass: 'bg-purple-600 text-white shadow-xs dark:bg-purple-500',
    softIconClass:
      'bg-purple-500/12 text-purple-600 ring-1 ring-purple-500/20 dark:bg-purple-400/16 dark:text-purple-300 dark:ring-purple-400/25',
    pillClass:
      'border-purple-500/28 bg-purple-500/10 text-purple-700 hover:border-purple-500/45 hover:bg-purple-500/16 dark:border-purple-400/30 dark:bg-purple-400/14 dark:text-purple-300 dark:hover:bg-purple-400/22',
    cardWashClass:
      'border-purple-500/30 bg-purple-50/75 hover:border-purple-500/50 dark:border-purple-400/30 dark:bg-purple-500/10 dark:hover:border-purple-400/45',
    tileActiveClass:
      'border-purple-500/45 bg-purple-50/90 ring-1 ring-purple-500/20 dark:border-purple-400/45 dark:bg-purple-500/16',
    accentTextClass: 'text-purple-700 dark:text-purple-300',
  },
  {
    code: 'ENTP',
    group: 'analyst',
    groupLabel: '分析家',
    archetype: '辩论家',
    trait: '思维跳跃 · 善破定式',
    iconName: 'RiLightbulbFlashFill',
    icon: RiLightbulbFlashFill,
    dotClass: 'bg-fuchsia-500',
    solidIconClass: 'bg-fuchsia-600 text-white shadow-xs dark:bg-fuchsia-500',
    softIconClass:
      'bg-fuchsia-500/12 text-fuchsia-600 ring-1 ring-fuchsia-500/20 dark:bg-fuchsia-400/16 dark:text-fuchsia-300 dark:ring-fuchsia-400/25',
    pillClass:
      'border-fuchsia-500/28 bg-fuchsia-500/10 text-fuchsia-700 hover:border-fuchsia-500/45 hover:bg-fuchsia-500/16 dark:border-fuchsia-400/30 dark:bg-fuchsia-400/14 dark:text-fuchsia-300 dark:hover:bg-fuchsia-400/22',
    cardWashClass:
      'border-fuchsia-500/30 bg-fuchsia-50/75 hover:border-fuchsia-500/50 dark:border-fuchsia-400/30 dark:bg-fuchsia-500/10 dark:hover:border-fuchsia-400/45',
    tileActiveClass:
      'border-fuchsia-500/45 bg-fuchsia-50/90 ring-1 ring-fuchsia-500/20 dark:border-fuchsia-400/45 dark:bg-fuchsia-500/16',
    accentTextClass: 'text-fuchsia-700 dark:text-fuchsia-300',
  },

  // Diplomats (NF - Emerald / Teal / Green / Lime)
  {
    code: 'INFJ',
    group: 'diplomat',
    groupLabel: '外交家',
    archetype: '提倡者',
    trait: '洞察共情 · 务实笃定',
    iconName: 'RiSparkling2Fill',
    icon: RiSparkling2Fill,
    dotClass: 'bg-emerald-500',
    solidIconClass: 'bg-emerald-600 text-white shadow-xs dark:bg-emerald-500',
    softIconClass:
      'bg-emerald-500/12 text-emerald-600 ring-1 ring-emerald-500/20 dark:bg-emerald-400/16 dark:text-emerald-300 dark:ring-emerald-400/25',
    pillClass:
      'border-emerald-500/28 bg-emerald-500/10 text-emerald-700 hover:border-emerald-500/45 hover:bg-emerald-500/16 dark:border-emerald-400/30 dark:bg-emerald-400/14 dark:text-emerald-300 dark:hover:bg-emerald-400/22',
    cardWashClass:
      'border-emerald-500/30 bg-emerald-50/75 hover:border-emerald-500/50 dark:border-emerald-400/30 dark:bg-emerald-500/10 dark:hover:border-emerald-400/45',
    tileActiveClass:
      'border-emerald-500/45 bg-emerald-50/90 ring-1 ring-emerald-500/20 dark:border-emerald-400/45 dark:bg-emerald-500/16',
    accentTextClass: 'text-emerald-700 dark:text-emerald-300',
  },
  {
    code: 'INFP',
    group: 'diplomat',
    groupLabel: '外交家',
    archetype: '调停者',
    trait: '细腻真诚 · 价值导向',
    iconName: 'RiQuillPenFill',
    icon: RiQuillPenFill,
    dotClass: 'bg-teal-500',
    solidIconClass: 'bg-teal-600 text-white shadow-xs dark:bg-teal-500',
    softIconClass:
      'bg-teal-500/12 text-teal-600 ring-1 ring-teal-500/20 dark:bg-teal-400/16 dark:text-teal-300 dark:ring-teal-400/25',
    pillClass:
      'border-teal-500/28 bg-teal-500/10 text-teal-700 hover:border-teal-500/45 hover:bg-teal-500/16 dark:border-teal-400/30 dark:bg-teal-400/14 dark:text-teal-300 dark:hover:bg-teal-400/22',
    cardWashClass:
      'border-teal-500/30 bg-teal-50/75 hover:border-teal-500/50 dark:border-teal-400/30 dark:bg-teal-500/10 dark:hover:border-teal-400/45',
    tileActiveClass:
      'border-teal-500/45 bg-teal-50/90 ring-1 ring-teal-500/20 dark:border-teal-400/45 dark:bg-teal-500/16',
    accentTextClass: 'text-teal-700 dark:text-teal-300',
  },
  {
    code: 'ENFJ',
    group: 'diplomat',
    groupLabel: '外交家',
    archetype: '主人公',
    trait: '温暖凝聚 · 乐于成全',
    iconName: 'RiSunFill',
    icon: RiSunFill,
    dotClass: 'bg-green-500',
    solidIconClass: 'bg-green-600 text-white shadow-xs dark:bg-green-500',
    softIconClass:
      'bg-green-500/12 text-green-600 ring-1 ring-green-500/20 dark:bg-green-400/16 dark:text-green-300 dark:ring-green-400/25',
    pillClass:
      'border-green-500/28 bg-green-500/10 text-green-700 hover:border-green-500/45 hover:bg-green-500/16 dark:border-green-400/30 dark:bg-green-400/14 dark:text-green-300 dark:hover:bg-green-400/22',
    cardWashClass:
      'border-green-500/30 bg-green-50/75 hover:border-green-500/50 dark:border-green-400/30 dark:bg-green-500/10 dark:hover:border-green-400/45',
    tileActiveClass:
      'border-green-500/45 bg-green-50/90 ring-1 ring-green-500/20 dark:border-green-400/45 dark:bg-green-500/16',
    accentTextClass: 'text-green-700 dark:text-green-300',
  },
  {
    code: 'ENFP',
    group: 'diplomat',
    groupLabel: '外交家',
    archetype: '竞选者',
    trait: '热情鲜活 · 创意发散',
    iconName: 'RiMagicFill',
    icon: RiMagicFill,
    dotClass: 'bg-lime-500',
    solidIconClass: 'bg-lime-600 text-white shadow-xs dark:bg-lime-500',
    softIconClass:
      'bg-lime-500/12 text-lime-700 ring-1 ring-lime-500/22 dark:bg-lime-400/16 dark:text-lime-300 dark:ring-lime-400/25',
    pillClass:
      'border-lime-500/30 bg-lime-500/10 text-lime-700 hover:border-lime-500/48 hover:bg-lime-500/16 dark:border-lime-400/30 dark:bg-lime-400/14 dark:text-lime-300 dark:hover:bg-lime-400/22',
    cardWashClass:
      'border-lime-500/32 bg-lime-50/75 hover:border-lime-500/50 dark:border-lime-400/30 dark:bg-lime-500/10 dark:hover:border-lime-400/45',
    tileActiveClass:
      'border-lime-500/45 bg-lime-50/90 ring-1 ring-lime-500/20 dark:border-lime-400/45 dark:bg-lime-500/16',
    accentTextClass: 'text-lime-700 dark:text-lime-300',
  },

  // Sentinels (SJ - Blue / Sky / Slate / Cyan)
  {
    code: 'ISTJ',
    group: 'sentinel',
    groupLabel: '守护者',
    archetype: '物流师',
    trait: '靠谱稳健 · 注重事实',
    iconName: 'RiShieldCheckFill',
    icon: RiShieldCheckFill,
    dotClass: 'bg-blue-500',
    solidIconClass: 'bg-blue-600 text-white shadow-xs dark:bg-blue-500',
    softIconClass:
      'bg-blue-500/12 text-blue-600 ring-1 ring-blue-500/20 dark:bg-blue-400/16 dark:text-blue-300 dark:ring-blue-400/25',
    pillClass:
      'border-blue-500/28 bg-blue-500/10 text-blue-700 hover:border-blue-500/45 hover:bg-blue-500/16 dark:border-blue-400/30 dark:bg-blue-400/14 dark:text-blue-300 dark:hover:bg-blue-400/22',
    cardWashClass:
      'border-blue-500/30 bg-blue-50/75 hover:border-blue-500/50 dark:border-blue-400/30 dark:bg-blue-500/10 dark:hover:border-blue-400/45',
    tileActiveClass:
      'border-blue-500/45 bg-blue-50/90 ring-1 ring-blue-500/20 dark:border-blue-400/45 dark:bg-blue-500/16',
    accentTextClass: 'text-blue-700 dark:text-blue-300',
  },
  {
    code: 'ISFJ',
    group: 'sentinel',
    groupLabel: '守护者',
    archetype: '守卫者',
    trait: '体贴周全 · 默默托底',
    iconName: 'RiHeart2Fill',
    icon: RiHeart2Fill,
    dotClass: 'bg-sky-500',
    solidIconClass: 'bg-sky-600 text-white shadow-xs dark:bg-sky-500',
    softIconClass:
      'bg-sky-500/12 text-sky-600 ring-1 ring-sky-500/20 dark:bg-sky-400/16 dark:text-sky-300 dark:ring-sky-400/25',
    pillClass:
      'border-sky-500/28 bg-sky-500/10 text-sky-700 hover:border-sky-500/45 hover:bg-sky-500/16 dark:border-sky-400/30 dark:bg-sky-400/14 dark:text-sky-300 dark:hover:bg-sky-400/22',
    cardWashClass:
      'border-sky-500/30 bg-sky-50/75 hover:border-sky-500/50 dark:border-sky-400/30 dark:bg-sky-500/10 dark:hover:border-sky-400/45',
    tileActiveClass:
      'border-sky-500/45 bg-sky-50/90 ring-1 ring-sky-500/20 dark:border-sky-400/45 dark:bg-sky-500/16',
    accentTextClass: 'text-sky-700 dark:text-sky-300',
  },
  {
    code: 'ESTJ',
    group: 'sentinel',
    groupLabel: '守护者',
    archetype: '总经理',
    trait: '条理清晰 · 执行力强',
    iconName: 'RiScales3Fill',
    icon: RiScales3Fill,
    dotClass: 'bg-slate-600',
    solidIconClass: 'bg-slate-700 text-white shadow-xs dark:bg-slate-500',
    softIconClass:
      'bg-slate-500/12 text-slate-700 ring-1 ring-slate-500/22 dark:bg-slate-400/16 dark:text-slate-300 dark:ring-slate-400/25',
    pillClass:
      'border-slate-500/28 bg-slate-500/10 text-slate-700 hover:border-slate-500/45 hover:bg-slate-500/16 dark:border-slate-400/30 dark:bg-slate-400/14 dark:text-slate-300 dark:hover:bg-slate-400/22',
    cardWashClass:
      'border-slate-500/30 bg-slate-50/85 hover:border-slate-500/50 dark:border-slate-400/30 dark:bg-slate-500/12 dark:hover:border-slate-400/45',
    tileActiveClass:
      'border-slate-500/45 bg-slate-100/90 ring-1 ring-slate-500/20 dark:border-slate-400/45 dark:bg-slate-500/18',
    accentTextClass: 'text-slate-700 dark:text-slate-300',
  },
  {
    code: 'ESFJ',
    group: 'sentinel',
    groupLabel: '守护者',
    archetype: '执政官',
    trait: '热心周到 · 注重共识',
    iconName: 'RiTeamFill',
    icon: RiTeamFill,
    dotClass: 'bg-cyan-500',
    solidIconClass: 'bg-cyan-600 text-white shadow-xs dark:bg-cyan-500',
    softIconClass:
      'bg-cyan-500/12 text-cyan-600 ring-1 ring-cyan-500/20 dark:bg-cyan-400/16 dark:text-cyan-300 dark:ring-cyan-400/25',
    pillClass:
      'border-cyan-500/28 bg-cyan-500/10 text-cyan-700 hover:border-cyan-500/45 hover:bg-cyan-500/16 dark:border-cyan-400/30 dark:bg-cyan-400/14 dark:text-cyan-300 dark:hover:bg-cyan-400/22',
    cardWashClass:
      'border-cyan-500/30 bg-cyan-50/75 hover:border-cyan-500/50 dark:border-cyan-400/30 dark:bg-cyan-500/10 dark:hover:border-cyan-400/45',
    tileActiveClass:
      'border-cyan-500/45 bg-cyan-50/90 ring-1 ring-cyan-500/20 dark:border-cyan-400/45 dark:bg-cyan-500/16',
    accentTextClass: 'text-cyan-700 dark:text-cyan-300',
  },

  // Explorers (SP - Amber / Pink / Orange / Rose)
  {
    code: 'ISTP',
    group: 'explorer',
    groupLabel: '探险家',
    archetype: '鉴赏家',
    trait: '冷静实操 · 直击问题',
    iconName: 'RiToolsFill',
    icon: RiToolsFill,
    dotClass: 'bg-amber-500',
    solidIconClass: 'bg-amber-600 text-white shadow-xs dark:bg-amber-500',
    softIconClass:
      'bg-amber-500/12 text-amber-600 ring-1 ring-amber-500/22 dark:bg-amber-400/16 dark:text-amber-300 dark:ring-amber-400/25',
    pillClass:
      'border-amber-500/28 bg-amber-500/10 text-amber-700 hover:border-amber-500/45 hover:bg-amber-500/16 dark:border-amber-400/30 dark:bg-amber-400/14 dark:text-amber-300 dark:hover:bg-amber-400/22',
    cardWashClass:
      'border-amber-500/30 bg-amber-50/75 hover:border-amber-500/50 dark:border-amber-400/30 dark:bg-amber-500/10 dark:hover:border-amber-400/45',
    tileActiveClass:
      'border-amber-500/45 bg-amber-50/90 ring-1 ring-amber-500/20 dark:border-amber-400/45 dark:bg-amber-500/16',
    accentTextClass: 'text-amber-700 dark:text-amber-300',
  },
  {
    code: 'ISFP',
    group: 'explorer',
    groupLabel: '探险家',
    archetype: '探险家',
    trait: '审美敏锐 · 温和随性',
    iconName: 'RiPaletteFill',
    icon: RiPaletteFill,
    dotClass: 'bg-pink-500',
    solidIconClass: 'bg-pink-600 text-white shadow-xs dark:bg-pink-500',
    softIconClass:
      'bg-pink-500/12 text-pink-600 ring-1 ring-pink-500/20 dark:bg-pink-400/16 dark:text-pink-300 dark:ring-pink-400/25',
    pillClass:
      'border-pink-500/28 bg-pink-500/10 text-pink-700 hover:border-pink-500/45 hover:bg-pink-500/16 dark:border-pink-400/30 dark:bg-pink-400/14 dark:text-pink-300 dark:hover:bg-pink-400/22',
    cardWashClass:
      'border-pink-500/30 bg-pink-50/75 hover:border-pink-500/50 dark:border-pink-400/30 dark:bg-pink-500/10 dark:hover:border-pink-400/45',
    tileActiveClass:
      'border-pink-500/45 bg-pink-50/90 ring-1 ring-pink-500/20 dark:border-pink-400/45 dark:bg-pink-500/16',
    accentTextClass: 'text-pink-700 dark:text-pink-300',
  },
  {
    code: 'ESTP',
    group: 'explorer',
    groupLabel: '探险家',
    archetype: '企业家',
    trait: '反应极快 · 敢闯敢干',
    iconName: 'RiFlashlightFill',
    icon: RiFlashlightFill,
    dotClass: 'bg-orange-500',
    solidIconClass: 'bg-orange-600 text-white shadow-xs dark:bg-orange-500',
    softIconClass:
      'bg-orange-500/12 text-orange-600 ring-1 ring-orange-500/20 dark:bg-orange-400/16 dark:text-orange-300 dark:ring-orange-400/25',
    pillClass:
      'border-orange-500/28 bg-orange-500/10 text-orange-700 hover:border-orange-500/45 hover:bg-orange-500/16 dark:border-orange-400/30 dark:bg-orange-400/14 dark:text-orange-300 dark:hover:bg-orange-400/22',
    cardWashClass:
      'border-orange-500/30 bg-orange-50/75 hover:border-orange-500/50 dark:border-orange-400/30 dark:bg-orange-500/10 dark:hover:border-orange-400/45',
    tileActiveClass:
      'border-orange-500/45 bg-orange-50/90 ring-1 ring-orange-500/20 dark:border-orange-400/45 dark:bg-orange-500/16',
    accentTextClass: 'text-orange-700 dark:text-orange-300',
  },
  {
    code: 'ESFP',
    group: 'explorer',
    groupLabel: '探险家',
    archetype: '表演者',
    trait: '轻松活跃 · 带动气氛',
    iconName: 'RiMusic2Fill',
    icon: RiMusic2Fill,
    dotClass: 'bg-rose-500',
    solidIconClass: 'bg-rose-600 text-white shadow-xs dark:bg-rose-500',
    softIconClass:
      'bg-rose-500/12 text-rose-600 ring-1 ring-rose-500/20 dark:bg-rose-400/16 dark:text-rose-300 dark:ring-rose-400/25',
    pillClass:
      'border-rose-500/28 bg-rose-500/10 text-rose-700 hover:border-rose-500/45 hover:bg-rose-500/16 dark:border-rose-400/30 dark:bg-rose-400/14 dark:text-rose-300 dark:hover:bg-rose-400/22',
    cardWashClass:
      'border-rose-500/30 bg-rose-50/75 hover:border-rose-500/50 dark:border-rose-400/30 dark:bg-rose-500/10 dark:hover:border-rose-400/45',
    tileActiveClass:
      'border-rose-500/45 bg-rose-50/90 ring-1 ring-rose-500/20 dark:border-rose-400/45 dark:bg-rose-500/16',
    accentTextClass: 'text-rose-700 dark:text-rose-300',
  },
]

export const MBTI_BY_CODE: Readonly<Record<MbtiCode, MbtiTypeMeta>> = Object.fromEntries(
  MBTI_CATALOG.map((item) => [item.code, item]),
) as Record<MbtiCode, MbtiTypeMeta>

export function splitMbti(raw: string | null | undefined): { base: string; variant: MbtiVariant } {
  const clean = (raw ?? '').trim().toUpperCase()
  if (!clean) return { base: '', variant: '' }
  const [base, suffix] = clean.split('-')
  const variant: MbtiVariant = suffix === 'A' || suffix === 'T' ? suffix : ''
  return { base: base ?? '', variant }
}

export function getMbtiMeta(rawMbti: string | null | undefined): MbtiTypeMeta | null {
  const { base } = splitMbti(rawMbti)
  if (!base) return null
  return MBTI_BY_CODE[base as MbtiCode] ?? null
}

export function getMbtiGroupSpec(rawMbti: string | null | undefined): MbtiGroupSpec {
  const meta = getMbtiMeta(rawMbti)
  if (meta) {
    return MBTI_GROUPS.find((g) => g.key === meta.group) ?? MBTI_GROUPS[0]!
  }
  return MBTI_GROUPS[0]!
}
