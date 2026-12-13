import type { StatusPillTone } from '../../components/larry-ui'
import type { TeamSessionNode } from '../../lib/types'

export interface SessionStatusMeta {
  label: string
  tone: StatusPillTone
  pulse: boolean
  live: boolean
  rank: number
}

/**
 * Single source of truth for session status badges across topology cards,
 * inspector drawers, and session lists.
 */
export function sessionStatusMeta(session: TeamSessionNode): SessionStatusMeta {
  if (session.status === 'running' && session.attention) {
    return { label: '等你确认', tone: 'amber', pulse: true, live: true, rank: 0 }
  }
  if (session.status === 'running') {
    if (session.busy) {
      return { label: '忙碌', tone: 'primary', pulse: true, live: true, rank: 1 }
    }
    return { label: '待命', tone: 'moss', pulse: false, live: true, rank: 2 }
  }
  if (session.status === 'interrupted') {
    return { label: '已中断', tone: 'crimson', pulse: false, live: false, rank: 3 }
  }
  return { label: '已关闭', tone: 'neutral', pulse: false, live: false, rank: 4 }
}

/**
 * Sorts sessions live-first (attention -> busy -> idle -> interrupted -> closed),
 * then alphabetically by name.
 */
export function sortSessionsByStatus(sessions: readonly TeamSessionNode[]): TeamSessionNode[] {
  return [...sessions].sort((a, b) => {
    const rankDiff = sessionStatusMeta(a).rank - sessionStatusMeta(b).rank
    if (rankDiff !== 0) return rankDiff
    return a.name.localeCompare(b.name)
  })
}
