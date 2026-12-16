// @larry-ui-source: components/console/cloud-drive-explorer-model.ts
import type { ReactNode } from 'react'

export type DriveFileCategory = 'image' | 'video' | 'document' | 'code' | 'archive' | 'other'

export type DriveAccessScope = 'private' | 'shared' | 'isolated' | 'readonly'

export type DriveViewMode = 'grid' | 'list'

export type DriveGridDensity = 'compact' | 'comfortable'

export type DriveSortField = 'name' | 'updatedAt' | 'size'

export type DriveSortDir = 'asc' | 'desc'

export type DriveStorageTone = 'teal' | 'indigo' | 'orange' | 'rose' | 'neutral'

export interface DriveStorageSegment {
  id: string
  label: string
  bytes: number
  tone: DriveStorageTone
}

export interface DriveEntry {
  id: string
  /** Parent folder id, or `null` when located at the drive root. */
  parentId: string | null
  kind: 'folder' | 'file'
  name: string
  /** Semantic category for files (`undefined` for folders). */
  category?: DriveFileCategory
  sizeBytes: number
  /** Optional item count badge displayed on folder cards. */
  itemCount?: number
  /** ISO timestamp or display date string. */
  updatedAt: string
  /** Optional numeric timestamp in ms for deterministic sorting. */
  updatedAtMs?: number
  owner?: string
  scope?: DriveAccessScope
  mimeType?: string
  dimensions?: string
  /** Optional explicit full filesystem or storage path displayed in Quick Look & Inspector (overrides virtual breadcrumb path). */
  path?: string
  /** Image or video source URL for previews and Quick Look. */
  src?: string
  /** Optional pre-rendered thumbnail/poster URL (for videos, PDFs, or server-rendered previews). */
  thumbnailUrl?: string
  /** Optional media duration badge (e.g. `"02:18"`) shown on video/audio cards. */
  duration?: string
  /** Standalone HTML markup rendered inside Quick Look HTML preview. */
  html?: string
  /** Short document or code excerpt shown in cards, inspector, and Quick Look. */
  excerpt?: string
  /** Custom visual renderer for grid cards, list icons, inspector preview, or lightbox stage. */
  renderThumbnail?: (mode: 'grid' | 'list' | 'inspector' | 'lightbox') => ReactNode
}

export interface DriveBreadcrumbItem {
  id: string | null
  label: string
}

export interface DriveFolderQueryOptions {
  folderId: string | null
  category?: DriveFileCategory | 'all'
  query?: string
  sortBy: DriveSortField
  sortDir: DriveSortDir
}

export interface DriveFolderQueryResult {
  folders: DriveEntry[]
  files: DriveEntry[]
  orderedIds: string[]
}

export interface DriveComputedQuotaSegment extends DriveStorageSegment {
  percent: number
}

export type DriveSelectionMode = 'single' | 'toggle' | 'range'

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'] as const

function trimTrailingZeros(text: string): string {
  return text.replace(/\.0+$|(\.\d*[1-9])0+$/, '$1')
}

/**
 * Format byte sizes into concise binary units (`0 B`, `842 B`, `12.4 KB`, `3.2 MB`, `1.85 GB`).
 */
export function formatDriveBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  let value = bytes
  let unitIndex = 0
  while (value >= 1024 && unitIndex < BYTE_UNITS.length - 1) {
    value /= 1024
    unitIndex += 1
  }
  if (unitIndex === 0) return `${Math.round(value)} B`
  const decimals = value >= 100 ? 0 : value >= 10 ? 1 : 2
  return `${trimTrailingZeros(value.toFixed(decimals))} ${BYTE_UNITS[unitIndex]}`
}

/**
 * Build the clickable breadcrumb trail from the root down to `currentFolderId`.
 * Guards against missing parents and cyclic parent references.
 */
export function buildDriveBreadcrumbs(
  entries: readonly DriveEntry[],
  currentFolderId: string | null,
  rootLabel = 'My Drive',
): DriveBreadcrumbItem[] {
  const root: DriveBreadcrumbItem = { id: null, label: rootLabel }
  if (currentFolderId === null) return [root]

  const byId = new Map<string, DriveEntry>()
  for (const entry of entries) {
    byId.set(entry.id, entry)
  }

  const chain: DriveBreadcrumbItem[] = []
  const visited = new Set<string>()
  let cursor: string | null = currentFolderId

  while (cursor !== null && !visited.has(cursor)) {
    visited.add(cursor)
    const found = byId.get(cursor)
    if (!found || found.kind !== 'folder') break
    chain.push({ id: found.id, label: found.name })
    cursor = found.parentId
  }

  chain.reverse()
  return [root, ...chain]
}

/**
 * Build a human-readable slash path for an entry (e.g. `My Drive / Agent Artifacts / report.html`).
 */
export function resolveDriveEntryPath(
  entries: readonly DriveEntry[],
  entryId: string,
  rootLabel = 'My Drive',
): string {
  const byId = new Map<string, DriveEntry>()
  for (const entry of entries) {
    byId.set(entry.id, entry)
  }
  const target = byId.get(entryId)
  if (!target) return rootLabel
  const ancestors = buildDriveBreadcrumbs(entries, target.parentId, rootLabel)
  return [...ancestors.map((item) => item.label), target.name].join(' / ')
}

function resolveUpdatedMs(entry: DriveEntry): number {
  if (typeof entry.updatedAtMs === 'number' && Number.isFinite(entry.updatedAtMs)) {
    return entry.updatedAtMs
  }
  const parsed = Date.parse(entry.updatedAt)
  return Number.isFinite(parsed) ? parsed : 0
}

function compareDriveEntries(
  a: DriveEntry,
  b: DriveEntry,
  sortBy: DriveSortField,
  sortDir: DriveSortDir,
): number {
  let diff = 0
  if (sortBy === 'name') {
    diff = a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' })
  } else if (sortBy === 'updatedAt') {
    diff = resolveUpdatedMs(a) - resolveUpdatedMs(b)
  } else if (sortBy === 'size') {
    diff = a.sizeBytes - b.sizeBytes
  }

  if (diff === 0) {
    diff = a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' })
  }
  if (diff === 0) {
    diff = a.id.localeCompare(b.id)
  }
  return sortDir === 'desc' ? -diff : diff
}

function matchesSearchQuery(entry: DriveEntry, normalizedQuery: string): boolean {
  if (!normalizedQuery) return true
  if (entry.name.toLowerCase().includes(normalizedQuery)) return true
  if (entry.owner && entry.owner.toLowerCase().includes(normalizedQuery)) return true
  if (entry.mimeType && entry.mimeType.toLowerCase().includes(normalizedQuery)) return true
  if (entry.excerpt && entry.excerpt.toLowerCase().includes(normalizedQuery)) return true
  return false
}

/**
 * Filter and sort entries inside a single folder.
 * Strictly returns folders pinned first, followed by files, plus `orderedIds` matching render order.
 */
export function queryDriveFolder(
  entries: readonly DriveEntry[],
  options: DriveFolderQueryOptions,
): DriveFolderQueryResult {
  const { folderId, category = 'all', query = '', sortBy, sortDir } = options
  const normalizedQuery = query.trim().toLowerCase()

  const folders: DriveEntry[] = []
  const files: DriveEntry[] = []

  for (const entry of entries) {
    if (entry.parentId !== folderId) continue
    if (!matchesSearchQuery(entry, normalizedQuery)) continue

    if (entry.kind === 'folder') {
      if (category === 'all') {
        folders.push(entry)
      }
    } else {
      const entryCategory: DriveFileCategory = entry.category ?? 'other'
      if (category === 'all' || entryCategory === category) {
        files.push(entry)
      }
    }
  }

  folders.sort((a, b) => compareDriveEntries(a, b, sortBy, sortDir))
  files.sort((a, b) => compareDriveEntries(a, b, sortBy, sortDir))

  const orderedIds = [...folders.map((item) => item.id), ...files.map((item) => item.id)]
  return { folders, files, orderedIds }
}

/**
 * Compute normalized quota bar segment percentages clamped safely within 0..100%.
 */
export function computeDriveQuotaSegments(
  segments: readonly DriveStorageSegment[],
  totalBytes: number,
): DriveComputedQuotaSegment[] {
  if (!Number.isFinite(totalBytes) || totalBytes <= 0) {
    return segments.map((segment) => ({ ...segment, percent: 0 }))
  }

  const rawPercents = segments.map((segment) => {
    const safeBytes = Number.isFinite(segment.bytes) && segment.bytes > 0 ? segment.bytes : 0
    return (safeBytes / totalBytes) * 100
  })

  const sum = rawPercents.reduce((acc, value) => acc + value, 0)
  const scale = sum > 100 ? 100 / sum : 1

  return segments.map((segment, index) => {
    const scaled = (rawPercents[index] ?? 0) * scale
    const percent = Math.round(scaled * 100) / 100
    return { ...segment, percent }
  })
}

/**
 * Update multi-selection state for single-click, Cmd/Ctrl toggle, and Shift range selection.
 */
export function toggleDriveSelection(
  selected: readonly string[],
  id: string,
  mode: DriveSelectionMode,
  orderedIds: readonly string[],
  anchorId: string | null,
): string[] {
  if (mode === 'single') {
    return [id]
  }

  if (mode === 'toggle') {
    if (selected.includes(id)) {
      return selected.filter((item) => item !== id)
    }
    return [...selected, id]
  }

  const targetIndex = orderedIds.indexOf(id)
  if (targetIndex === -1) {
    return [id]
  }

  let anchorIndex = anchorId !== null ? orderedIds.indexOf(anchorId) : -1
  if (anchorIndex === -1 && selected.length > 0) {
    for (let i = selected.length - 1; i >= 0; i -= 1) {
      const candidate = selected[i]
      if (candidate !== undefined) {
        const idx = orderedIds.indexOf(candidate)
        if (idx !== -1) {
          anchorIndex = idx
          break
        }
      }
    }
  }

  if (anchorIndex === -1) {
    return [id]
  }

  const start = Math.min(anchorIndex, targetIndex)
  const end = Math.max(anchorIndex, targetIndex)
  return orderedIds.slice(start, end + 1)
}

export interface DriveRect {
  left: number
  top: number
  right: number
  bottom: number
}

/** Return true when two axis-aligned rectangles overlap (used for marquee lasso selection). */
export function rectsIntersect(a: DriveRect, b: DriveRect): boolean {
  return a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

const ILLEGAL_DRIVE_NAME_RE = /[\\/:*?"<>|]/

export interface DriveNameValidation {
  valid: boolean
  trimmed: string
  reason?: 'empty' | 'illegal' | 'duplicate'
}

/**
 * Validate a candidate file or folder name during inline rename or creation.
 */
export function validateDriveEntryName(
  rawName: string,
  siblingNames: readonly string[] = [],
  currentName?: string,
): DriveNameValidation {
  const trimmed = rawName.trim()
  if (!trimmed || trimmed === '.' || trimmed === '..') {
    return { valid: false, trimmed, reason: 'empty' }
  }
  if (ILLEGAL_DRIVE_NAME_RE.test(trimmed)) {
    return { valid: false, trimmed, reason: 'illegal' }
  }
  const normalizedTarget = trimmed.toLowerCase()
  const normalizedCurrent = currentName?.trim().toLowerCase()
  for (const sibling of siblingNames) {
    const normalizedSibling = sibling.trim().toLowerCase()
    if (normalizedSibling === normalizedCurrent) continue
    if (normalizedSibling === normalizedTarget) {
      return { valid: false, trimmed, reason: 'duplicate' }
    }
  }
  return { valid: true, trimmed }
}

/**
 * Compute smart inline-rename selection bounds: selects only the filename stem before the
 * final extension dot so users never accidentally overwrite file extensions.
 */
export function getRenameSelectionRange(
  name: string,
  kind: 'folder' | 'file',
): { start: number; end: number } {
  if (kind === 'folder') {
    return { start: 0, end: name.length }
  }
  const lastDot = name.lastIndexOf('.')
  if (lastDot <= 0) {
    return { start: 0, end: name.length }
  }
  return { start: 0, end: lastDot }
}

/**
 * Determine whether `draggedIds` can legally be moved into `targetFolderId` (null = root).
 * Prevents dropping a folder into itself, into any of its descendants, or into the same parent.
 */
export function canDropEntriesIntoFolder(
  entries: readonly DriveEntry[],
  draggedIds: readonly string[],
  targetFolderId: string | null,
): boolean {
  if (draggedIds.length === 0) return false

  const byId = new Map<string, DriveEntry>()
  for (const entry of entries) {
    byId.set(entry.id, entry)
  }

  if (targetFolderId !== null) {
    const target = byId.get(targetFolderId)
    if (!target || target.kind !== 'folder') return false
  }

  const draggedSet = new Set(draggedIds)
  if (targetFolderId !== null && draggedSet.has(targetFolderId)) {
    return false
  }

  // Walk upward from targetFolderId to detect circular nesting into a dragged folder's descendant
  let cursor = targetFolderId
  const visited = new Set<string>()
  while (cursor !== null && !visited.has(cursor)) {
    if (draggedSet.has(cursor)) return false
    visited.add(cursor)
    const node = byId.get(cursor)
    cursor = node ? node.parentId : null
  }

  // Require at least one dragged entry to actually change parent directory
  let willMoveAny = false
  for (const id of draggedIds) {
    const entry = byId.get(id)
    if (entry && entry.parentId !== targetFolderId) {
      willMoveAny = true
      break
    }
  }
  return willMoveAny
}

/**
 * Immutably move valid `draggedIds` into `targetFolderId` (null = root) and refresh folder item counts.
 */
export function moveDriveEntries(
  entries: readonly DriveEntry[],
  draggedIds: readonly string[],
  targetFolderId: string | null,
): DriveEntry[] {
  if (!canDropEntriesIntoFolder(entries, draggedIds, targetFolderId)) {
    return [...entries]
  }
  const draggedSet = new Set(draggedIds)
  const moved = entries.map((entry) =>
    draggedSet.has(entry.id) ? { ...entry, parentId: targetFolderId } : entry,
  )

  const childCounts = new Map<string, number>()
  for (const entry of moved) {
    if (entry.parentId !== null) {
      childCounts.set(entry.parentId, (childCounts.get(entry.parentId) ?? 0) + 1)
    }
  }

  return moved.map((entry) => {
    if (entry.kind !== 'folder') return entry
    const actual = childCounts.get(entry.id)
    if (actual === undefined && entry.itemCount === undefined) return entry
    return { ...entry, itemCount: actual ?? 0 }
  })
}

/**
 * Collapse deep breadcrumb trails into `{ head, hidden, tail }` so long folder paths
 * stay single-line (`Root > ... > Parent > Current`).
 */
export function collapseDriveBreadcrumbs(
  items: readonly DriveBreadcrumbItem[],
  maxVisible = 4,
): {
  head: DriveBreadcrumbItem[]
  hidden: DriveBreadcrumbItem[]
  tail: DriveBreadcrumbItem[]
} {
  if (items.length <= maxVisible || maxVisible < 3) {
    return { head: [...items], hidden: [], tail: [] }
  }
  return {
    head: items.slice(0, 1),
    hidden: items.slice(1, items.length - 2),
    tail: items.slice(items.length - 2),
  }
}
