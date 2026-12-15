import { api } from './api'
import type { AuditBoardResponse, AuditResponse, AuditViewFilter } from './types'
import { isOneOf, readPersistedState } from './usePersistedState'

export type AuditBoardRange = '24h' | '7d' | '30d'
export type AuditSubView = 'board' | 'records'
export type AuditSearchScope = 'actor' | 'action' | 'target'
export type AuditPlaneFilter = 'ALL' | 'Plane A' | 'Plane B' | 'Plane C' | 'Daemon'
export type AuditResultFilter = 'ALL' | 'allowed' | 'denied' | 'slack_pending'

export const AUDIT_PAGE_SIZE = 20

const AUDIT_CACHE_TTL_MS = 15_000

export const isAuditSubView = isOneOf<AuditSubView>(['board', 'records'])
export const isAuditBoardRange = isOneOf<AuditBoardRange>(['24h', '7d', '30d'])
export const isAuditViewFilter = isOneOf<AuditViewFilter>([
  'all',
  'security',
  'isolation',
  'patrol',
  'delivery',
  'slack_pending',
])
export const isAuditPlaneFilter = isOneOf<AuditPlaneFilter>([
  'ALL',
  'Plane A',
  'Plane B',
  'Plane C',
  'Daemon',
])
export const isAuditResultFilter = isOneOf<AuditResultFilter>([
  'ALL',
  'allowed',
  'denied',
  'slack_pending',
])
export const isAuditSearchScope = isOneOf<AuditSearchScope>(['actor', 'action', 'target'])

const auditBoardCache = new Map<
  AuditBoardRange,
  { data: AuditBoardResponse; fetchedAt: number }
>()

const auditRecordsCache = new Map<string, { data: AuditResponse; fetchedAt: number }>()

export function readCachedAuditBoard(range: AuditBoardRange): AuditBoardResponse | null {
  const entry = auditBoardCache.get(range)
  if (!entry) return null
  if (Date.now() - entry.fetchedAt > AUDIT_CACHE_TTL_MS) {
    auditBoardCache.delete(range)
    return null
  }
  return entry.data
}

export function writeCachedAuditBoard(range: AuditBoardRange, data: AuditBoardResponse): void {
  auditBoardCache.set(range, { data, fetchedAt: Date.now() })
}

export async function prefetchAuditBoard(range: AuditBoardRange): Promise<void> {
  if (readCachedAuditBoard(range)) return
  try {
    const res = await api.getAuditBoard(range)
    writeCachedAuditBoard(range, res)
  } catch {
    // Non-fatal: AuditBoard will load and surface any real error on mount.
  }
}

export function auditRecordsCacheKey(params: {
  view: AuditViewFilter
  plane: AuditPlaneFilter
  result: AuditResultFilter
  scope: AuditSearchScope
  q: string
  page: number
}): string {
  return `${params.view}|${params.plane}|${params.result}|${params.scope}|${params.q}|${params.page}`
}

export function readCachedAuditRecords(key: string): AuditResponse | null {
  const entry = auditRecordsCache.get(key)
  if (!entry) return null
  if (Date.now() - entry.fetchedAt > AUDIT_CACHE_TTL_MS) {
    auditRecordsCache.delete(key)
    return null
  }
  return entry.data
}

export function writeCachedAuditRecords(key: string, data: AuditResponse): void {
  auditRecordsCache.set(key, { data, fetchedAt: Date.now() })
}

/**
 * Prefetches the exact target Audit sub-view payload before `startViewTransition`
 * commits so navigating from Overview security feed renders populated data + detail
 * drawer on Frame 1 with zero shimmer-list flash.
 */
export async function prefetchAuditRoute(search: string): Promise<void> {
  const params = new URLSearchParams(search.startsWith('?') ? search.slice(1) : search)
  const rawView = params.get('view')
  const validView = rawView && isAuditViewFilter(rawView) ? rawView : undefined
  const deepId = params.get('id')
  const hasDeepLink = validView !== undefined || Boolean(deepId)
  const targetSubView: AuditSubView = hasDeepLink
    ? 'records'
    : readPersistedState<AuditSubView>('audit.subView', 'board', isAuditSubView)

  if (targetSubView === 'board') {
    const range = readPersistedState<AuditBoardRange>('audit.boardRange', '7d', isAuditBoardRange)
    await prefetchAuditBoard(range)
    return
  }

  const view: AuditViewFilter =
    validView ??
    (deepId
      ? 'all'
      : readPersistedState<AuditViewFilter>('audit.records.view', 'all', isAuditViewFilter))
  const plane: AuditPlaneFilter = deepId
    ? 'ALL'
    : readPersistedState<AuditPlaneFilter>('audit.records.plane', 'ALL', isAuditPlaneFilter)
  const result: AuditResultFilter = deepId
    ? 'ALL'
    : readPersistedState<AuditResultFilter>('audit.records.result', 'ALL', isAuditResultFilter)
  const scope = readPersistedState<AuditSearchScope>(
    'audit.records.scope',
    'actor',
    isAuditSearchScope,
  )
  const key = auditRecordsCacheKey({ view, plane, result, scope, q: '', page: 0 })
  if (readCachedAuditRecords(key)) return
  try {
    const res = await api.getAudit({
      view,
      plane,
      result,
      scope,
      page: 0,
      page_size: AUDIT_PAGE_SIZE,
    })
    writeCachedAuditRecords(key, res)
  } catch {
    // Non-fatal: AuditPage will load and show error UI if backend is unreachable.
  }
}
