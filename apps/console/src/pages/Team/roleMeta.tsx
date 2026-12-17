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
  /** High-contrast icon color inside the circular corner emblem. */
  emblemFg: string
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
    emblemBg: 'var(--squad-indigo-accent)',
    emblemFg: 'var(--squad-indigo-badge-fg)',
    activeIconClass: 'text-indigo-ink',
    renderIcon: (cls = 'size-3') => <RiVipCrownFill className={cls} aria-hidden="true" />,
  },
  worker: {
    key: 'worker',
    value: 'worker',
    label: 'Worker',
    chipClass: 'border-primary-border/75 bg-primary-soft/75 text-primary-ink',
    emblemBg: 'var(--status-orange)',
    emblemFg: 'var(--squad-amber-badge-fg)',
    activeIconClass: 'text-primary-ink',
    renderIcon: (cls = 'size-3') => <RiCodeSSlashLine className={cls} aria-hidden="true" />,
  },
  reviewer: {
    key: 'reviewer',
    value: 'reviewer',
    label: 'Reviewer',
    chipClass: 'border-sky-600/30 bg-sky-500/10 text-sky-700 dark:border-sky-400/35 dark:bg-sky-400/15 dark:text-sky-300',
    emblemBg: 'var(--squad-sky-accent)',
    emblemFg: 'var(--squad-sky-badge-fg)',
    activeIconClass: 'text-sky-700 dark:text-sky-300',
    renderIcon: (cls = 'size-3') => <RiSearchEyeLine className={cls} aria-hidden="true" />,
  },
  watchdog: {
    key: 'watchdog',
    value: 'watchdog',
    label: 'Watchdog',
    chipClass: 'border-moss-border bg-moss-soft text-moss-ink',
    emblemBg: 'var(--squad-teal-accent)',
    emblemFg: 'var(--squad-teal-badge-fg)',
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
    emblemFg: '',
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
  if (lower === 'watchdog' || lower === 'watcher') return ROLE_VISUALS.watchdog
  return {
    key: 'custom',
    value: trimmed,
    label: trimmed,
    chipClass: 'border-border bg-surface-stage text-muted-foreground',
    emblemBg: 'var(--muted-foreground)',
    emblemFg: 'var(--primary-foreground)',
    activeIconClass: 'text-primary-ink',
    renderIcon: (cls = 'size-3') => <RiUserLine className={cls} aria-hidden="true" />,
  }
}
