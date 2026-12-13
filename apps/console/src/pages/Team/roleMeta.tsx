import {
  RiCodeSSlashLine,
  RiHeartPulseLine,
  RiSearchEyeLine,
  RiSubtractLine,
  RiUserLine,
  RiVipCrownFill,
} from '@remixicon/react'
import type { ReactNode } from 'react'

export type PresetRoleKey = 'leader' | 'worker' | 'reviewer' | 'watchdog'

export interface RoleVisualMeta {
  key: PresetRoleKey | 'custom' | 'none'
  value: string
  label: string
  /** Chip styling for role badges in topology cards & drawer header. */
  chipClass: string
  /** Small circular corner emblem fill on Agent avatar tiles in topology & drawer header. */
  emblemBg: string
  /** Semantic icon tint when selected in the RolePillSwitch. */
  activeIconClass: string
  renderIcon: (className?: string) => ReactNode
}

const ROLE_VISUALS: Record<PresetRoleKey, RoleVisualMeta> = {
  leader: {
    key: 'leader',
    value: 'leader',
    label: 'Leader',
    chipClass: 'border-indigo-border bg-indigo-soft text-indigo-ink',
    emblemBg: '#4F6EF7',
    activeIconClass: 'text-indigo-ink',
    renderIcon: (cls = 'size-3') => <RiVipCrownFill className={cls} aria-hidden="true" />,
  },
  worker: {
    key: 'worker',
    value: 'worker',
    label: 'Worker',
    chipClass: 'border-primary-border/75 bg-primary-soft/75 text-primary-ink',
    emblemBg: '#EA580C',
    activeIconClass: 'text-primary',
    renderIcon: (cls = 'size-3') => <RiCodeSSlashLine className={cls} aria-hidden="true" />,
  },
  reviewer: {
    key: 'reviewer',
    value: 'reviewer',
    label: 'Reviewer',
    chipClass: 'border-[#0284C7]/30 bg-[#0284C7]/10 text-[#0369A1] dark:text-[#38BDF8]',
    emblemBg: '#0284C7',
    activeIconClass: 'text-[#0284C7]',
    renderIcon: (cls = 'size-3') => <RiSearchEyeLine className={cls} aria-hidden="true" />,
  },
  watchdog: {
    key: 'watchdog',
    value: 'watchdog',
    label: 'Watchdog',
    chipClass: 'border-moss-border bg-moss-soft text-moss-ink',
    emblemBg: '#0D9488',
    activeIconClass: 'text-moss-ink',
    renderIcon: (cls = 'size-3') => <RiHeartPulseLine className={cls} aria-hidden="true" />,
  },
}

export const PRESET_ROLE_OPTIONS: readonly RoleVisualMeta[] = [
  ROLE_VISUALS.leader,
  ROLE_VISUALS.worker,
  ROLE_VISUALS.reviewer,
  ROLE_VISUALS.watchdog,
  {
    key: 'none',
    value: '',
    label: '未指定',
    chipClass: 'border-border bg-surface-stage text-muted-foreground',
    emblemBg: '',
    activeIconClass: 'text-muted-foreground',
    renderIcon: (cls = 'size-3') => <RiSubtractLine className={cls} aria-hidden="true" />,
  },
]

export function getRoleVisual(role: string | null | undefined): RoleVisualMeta | null {
  const trimmed = (role ?? '').trim()
  if (!trimmed) return null
  const lower = trimmed.toLowerCase()
  if (lower === 'leader') return ROLE_VISUALS.leader
  if (lower === 'worker') return ROLE_VISUALS.worker
  if (lower === 'reviewer') return ROLE_VISUALS.reviewer
  if (lower === 'watchdog') return ROLE_VISUALS.watchdog
  return {
    key: 'custom',
    value: trimmed,
    label: trimmed,
    chipClass: 'border-border bg-surface-stage text-muted-foreground',
    emblemBg: '#64748B',
    activeIconClass: 'text-primary',
    renderIcon: (cls = 'size-3') => <RiUserLine className={cls} aria-hidden="true" />,
  }
}
