// @larry-ui-source: components/console/search-model.ts
/**
 * Pure TypeScript search model shared across inline SearchInputBar,
 * SearchTrigger, global SpotlightSearch, and full-page URL handoff.
 *
 * Zero React or DOM runtime dependencies — safe for SSR, Edge Workers,
 * and direct Node native TypeScript unit tests.
 */

export interface SearchFilterToken {
  key: string
  label: string
  value: string
  displayValue?: string
}

export interface SearchQueryState {
  text: string
  scope: string
  tokens: readonly SearchFilterToken[]
  sort?: 'relevance' | 'recent'
}

export type SearchControlSize = 'sm' | 'md' | 'lg'
export type SearchControlWidth = 'sm' | 'md' | 'lg' | 'full' | number | string

export type SearchRecommendationTone =
  | 'default'
  | 'brand'
  | 'hot'
  | 'new'
  | 'gold'
  | 'emerald'
  | 'violet'

export type SearchRecommendationMotion = 'none' | 'pulse' | 'flicker' | 'rise' | 'sparkle'
export type SearchRecommendationLayout = 'list' | 'grid' | 'chips'
export type SearchRecommendationMediaPosition = 'start' | 'end'
export type SearchRecommendationCoverShape = 'square' | 'circle'

export interface SearchRecommendationTag {
  label: string
  tone?: SearchRecommendationTone
  mono?: boolean
}

export interface SearchRecommendationItemDef<TMeta = unknown> {
  id: string
  title: string
  subtitle?: string
  /** Optional tiny eyebrow/meta prefix above title on rich cards (e.g. category, role, or model vendor). */
  eyebrow?: string
  /** Optional explicit ranking position (1-based). Auto-filled when section.ranked is true. */
  rank?: number
  /** Semantic accent tone for icon, badge, title highlight & optional tinted row surface. */
  tone?: SearchRecommendationTone
  /** Apply a subtle tone-matched row surface background & border highlight. */
  highlight?: boolean
  /** Optional 1:1 cover image URL (product photo, podcast artwork, avatar, preview thumbnail). */
  coverUrl?: string
  /** Accessible alt text for `coverUrl` (defaults to empty decorative alt when title describes it). */
  coverAlt?: string
  /** Visual crop shape for 1:1 cover/avatar (`'square'` default, `'circle'` for user cards). */
  coverShape?: SearchRecommendationCoverShape
  /** Apply 1px oklch photo frame & subtle surface tile around cover (defaults to `true` for `coverUrl`, `false` for custom transparent `cover` nodes). */
  coverFramed?: boolean
  /** Placement of 1:1 cover/media inside grid cards (`'start'` left or `'end'` right). */
  mediaPosition?: SearchRecommendationMediaPosition
  /** Compact trailing status pill (e.g. 'HOT', 'NEW', 'RISING', 'PICK'). */
  badge?: string
  badgeTone?: SearchRecommendationTone
  /** Compact trailing metric/price/duration text (tabular-nums, e.g. '1.8M', '$299', '48m'). */
  trailingText?: string
  /** Subtle GPU-composited CSS micro-motion on the trailing icon (honors prefers-reduced-motion). */
  trailingMotion?: SearchRecommendationMotion
  /** Structured custom data tags rendered beneath/beside the row (overridable via renderRecommendationTags). */
  tags?: readonly SearchRecommendationTag[]
  /** Optional search query applied directly when clicked (string or partial SearchQueryState). */
  query?: string | Partial<SearchQueryState>
  /** Arbitrary user payload for custom data tag/card renderers (podcast, product, user, task, model, etc.). */
  meta?: TMeta
  disabled?: boolean
}

export interface SearchRecommendationSectionDef<TMeta = unknown> {
  id: string
  title: string
  subtitle?: string
  /** Display format: ranked/editorial 'list' (default), 2-col rich 'grid' cards, or horizontal 'chips'. */
  layout?: SearchRecommendationLayout
  /** Default 1:1 media placement for grid cards (`'start'` or `'end'`; overridable per item). */
  mediaPosition?: SearchRecommendationMediaPosition
  /** Automatically display 1..N leaderboard rank badges when item.rank is omitted. */
  ranked?: boolean
  items: readonly SearchRecommendationItemDef<TMeta>[]
}

/** Resolve preset or custom CSS width for SearchTrigger / SearchInputBar / SpotlightSearch. */
export function resolveSearchWidthStyle(
  width: SearchControlWidth | undefined,
): { className?: string; style?: { width?: string; maxWidth?: string } } {
  if (width === undefined) return {}
  if (width === 'sm') return { className: 'w-48 max-w-full' }
  if (width === 'md') return { className: 'w-64 max-w-full' }
  if (width === 'lg') return { className: 'w-88 max-w-full' }
  if (width === 'full') return { className: 'w-full' }
  if (typeof width === 'number' && Number.isFinite(width) && width > 0) {
    return { style: { width: `${Math.round(width)}px`, maxWidth: '100%' } }
  }
  if (typeof width === 'string' && width.trim()) {
    return { style: { width: width.trim(), maxWidth: '100%' } }
  }
  return {}
}

export interface SearchScopeDef {
  key: string
  label: string
  /** Optional aliases matched when pressing Tab to lock into a scope. */
  aliases?: readonly string[]
  /** Optional input placeholder displayed while this scope is locked. */
  placeholder?: string
}

export interface SearchQualifierDef {
  key: string
  label: string
  /** Optional display labels keyed by raw token value. */
  valueLabels?: Readonly<Record<string, string | undefined>>
  /** Optional suggested values for UI hints. */
  suggestions?: readonly { value: string; label?: string }[]
}

export interface SearchQuickBadge {
  id: string
  label: string
  /** Structured filter token toggled when clicked. */
  token?: SearchFilterToken
  /** Scope switched when clicked. */
  scope?: string
  /** Query text applied when clicked. */
  text?: string
}

export interface SearchPreviewField {
  label: string
  value: string
  mono?: boolean
  /** Layout role inside SpotlightPreviewPane: `'path'` renders in a dedicated muted bottom path block. */
  kind?: 'default' | 'path'
}

export type SearchPreviewMediaKind =
  | 'image'
  | 'video'
  | 'audio'
  | 'pdf'
  | 'html'
  | 'code'
  | 'markdown'

export interface SearchPreviewMedia {
  kind: SearchPreviewMediaKind
  /** Preview URL (`https:`, `http:`, `/` relative path, `blob:`, or `data:image/` for image/poster). */
  src?: string
  /** Inline markup (`html` srcDoc) or text snippet (`code` / `markdown`). */
  content?: string
  /** Accessible alt text or iframe title (defaults to item title). */
  alt?: string
  /** Optional poster image URL for video previews. */
  poster?: string
  /** Language or format badge displayed on code / markdown / document previews. */
  language?: string
  /** Optional MIME type metadata badge. */
  mimeType?: string
  /** Optional CSS aspect-ratio hint (e.g. `'16 / 9'`, `'4 / 3'`, `'1 / 1'`). */
  aspectRatio?: string
  /** Allow script execution in HTML iframe sandbox (defaults to `false` -> strict `sandbox=""`). */
  allowScripts?: boolean
}

export interface SearchResultPreview {
  /** Concise eyebrow / category label above title. */
  eyebrow?: string
  /** Optional rich media or web-previewable file stage rendered beneath Hero Header. */
  media?: SearchPreviewMedia
  /** Optional rich summary paragraph displayed inside Quick Look pane. */
  summary?: string
  /** Optional body / code / log snippet lines. */
  excerpt?: string
  /** Structured key-value metadata grid. */
  fields?: readonly SearchPreviewField[]
  /** Optional semantic tags displayed in preview footer. */
  tags?: readonly string[]
}

export interface SearchItemAction<TMeta = unknown> {
  id: string
  label: string
  /** Optional shortcut hint rendered inside Action Panel (e.g. '↵', '⌘C', '⇧↵'). */
  shortcut?: string
  destructive?: boolean
  disabled?: boolean
  onSelect: (item: SearchResultItem<TMeta>, state: SearchQueryState) => void
}

export interface SearchResultItem<TMeta = unknown> {
  id: string
  title: string
  subtitle?: string
  group: string
  /** Scope key matched when active scope is not defaultScope. */
  scope?: string
  /** Optional result-category tab key (e.g. model vendor 'anthropic' or mailbox 'inbox'). */
  tab?: string
  /** Hierarchical breadcrumb trail (e.g. ['Docs', 'ConsoleShell']). */
  breadcrumbs?: readonly string[]
  /** Additional keywords indexed for client-side matching. */
  keywords?: readonly string[]
  /** Facet attributes matched against active SearchFilterToken entries. */
  facets?: Readonly<Record<string, string | readonly string[] | undefined>>
  /** Trailing pill label (e.g. 'P0', 'Docs'). */
  badge?: string
  /** Trailing compact metadata (e.g. timestamp or resource ID). */
  metaText?: string
  /** Optional structured Quick Look preview rendered in split layout. */
  preview?: SearchResultPreview
  /** Optional primary action verb shown in Spotlight footer (default: 'Open'). */
  primaryActionLabel?: string
  /** Optional secondary actions exposed via Raycast-style Cmd+K Action Panel. */
  actions?: readonly SearchItemAction<TMeta>[]
  /** Optional nested child items enabling Raycast-style Push/Pop sub-view drill-down. */
  children?: readonly SearchResultItem<TMeta>[]
  /** Optional title for pushed child navigation level. */
  drillDownTitle?: string
  /** Optional input placeholder when drilled into this item's child view. */
  drillDownPlaceholder?: string
  /** Optional arbitrary payload passed back to onSelect. */
  meta?: TMeta
  disabled?: boolean
}

export interface SearchNavFrame<TMeta = unknown> {
  id: string
  title: string
  placeholder?: string
  items: readonly SearchResultItem<TMeta>[]
  savedQuery: SearchQueryState
}

export interface QualifierCompletionState {
  mode: 'key' | 'value'
  qualifierKey?: string
  fragment: string
  /** Character offset in draft where the active qualifier fragment starts. */
  replaceStart: number
  suggestions: readonly {
    id: string
    key: string
    label: string
    value?: string
    displayValue?: string
    insertText: string
  }[]
}

export interface SearchResultTabDef<TMeta = unknown> {
  key: string
  label: string
  /** Optional explicit count override (e.g. server facet totals); auto-computed when omitted. */
  count?: number
  /** Optional custom predicate; defaults to matching item.tab / item.group / item.scope === key. */
  match?: (item: SearchResultItem<TMeta>) => boolean
}

export function matchesResultTab<TMeta = unknown>(
  item: SearchResultItem<TMeta>,
  tab: SearchResultTabDef<TMeta>,
  allKey = DEFAULT_SEARCH_SCOPE,
): boolean {
  if (tab.key === allKey) return true
  if (tab.match) return tab.match(item)
  if (item.tab !== undefined) return item.tab === tab.key
  return item.group === tab.key || item.scope === tab.key
}

export function computeResultTabCounts<TMeta = unknown>(
  items: readonly SearchResultItem<TMeta>[],
  tabs: readonly SearchResultTabDef<TMeta>[],
  allKey = DEFAULT_SEARCH_SCOPE,
): Record<string, number> {
  const counts: Record<string, number> = {}
  for (const tab of tabs) {
    if (typeof tab.count === 'number') {
      counts[tab.key] = tab.count
      continue
    }
    if (tab.key === allKey) {
      counts[tab.key] = items.length
      continue
    }
    let hit = 0
    for (const item of items) {
      if (matchesResultTab(item, tab, allKey)) hit += 1
    }
    counts[tab.key] = hit
  }
  return counts
}

export function filterGroupsByResultTab<TMeta = unknown>(
  groups: readonly SearchResultGroup<TMeta>[],
  tab: SearchResultTabDef<TMeta> | null | undefined,
  allKey = DEFAULT_SEARCH_SCOPE,
): { groups: SearchResultGroup<TMeta>[]; totalCount: number } {
  if (!tab || tab.key === allKey) {
    let total = 0
    for (const g of groups) total += g.items.length
    return { groups: [...groups], totalCount: total }
  }
  const out: SearchResultGroup<TMeta>[] = []
  let total = 0
  for (const g of groups) {
    const filtered = g.items.filter((item) => matchesResultTab(item, tab, allKey))
    if (filtered.length > 0) {
      out.push({ ...g, items: filtered })
      total += filtered.length
    }
  }
  return { groups: out, totalCount: total }
}

export interface SearchResultGroup<TMeta = unknown> {
  key: string
  label: string
  items: readonly SearchResultItem<TMeta>[]
}

export interface SearchHistoryEntry {
  id: string
  query: SearchQueryState
  label: string
  favorite: boolean
  usedCount: number
  lastUsedAt: number
  /** Optional explicit priority weight boost (e.g. synced or workspace-pinned importance). */
  weight?: number
}

export type SearchHistoryWeightTier = 'high' | 'medium' | 'normal'

/**
 * Computes a Frecency (Frequency + Recency + explicit weight boost) score for a history entry.
 * Uses logarithmic frequency damping + 48-hour half-life recency decay so recurring queries
 * stay prominent without drowning out brand-new searches.
 */
export function computeSearchHistoryWeight(
  entry: SearchHistoryEntry,
  now = Date.now(),
): number {
  const count = Math.max(1, entry.usedCount || 1)
  const ageMs = Math.max(0, now - (entry.lastUsedAt || 0))
  const ageHours = ageMs / 3_600_000
  const recencyScore = 60 * Math.pow(0.5, ageHours / 48)
  const frequencyScore = Math.log2(count + 1) * 38
  const explicitBoost = typeof entry.weight === 'number' && Number.isFinite(entry.weight) ? entry.weight : 0
  return Math.round((recencyScore + frequencyScore + explicitBoost) * 100) / 100
}

/**
 * Classifies a history entry's relative importance tier for visual hierarchy cues.
 */
export function getSearchHistoryWeightTier(
  entry: SearchHistoryEntry,
  now = Date.now(),
): SearchHistoryWeightTier {
  const score = computeSearchHistoryWeight(entry, now)
  if ((entry.usedCount ?? 1) >= 5 || score >= 145) return 'high'
  if ((entry.usedCount ?? 1) >= 3 || score >= 105) return 'medium'
  return 'normal'
}

/**
 * Formats a concise relative timestamp for search history rows (tabular-nums friendly).
 */
export function formatRelativeSearchTime(timestamp: number, now = Date.now()): string {
  if (!Number.isFinite(timestamp) || timestamp <= 0) return ''
  const diffMs = Math.max(0, now - timestamp)
  const mins = Math.floor(diffMs / 60_000)
  if (mins < 1) return '刚刚'
  if (mins < 60) return `${mins}分钟前`
  const hours = Math.floor(mins / 60)
  if (hours < 24) return `${hours}小时前`
  const days = Math.floor(hours / 24)
  if (days < 7) return `${days}天前`
  const d = new Date(timestamp)
  const mm = String(d.getMonth() + 1).padStart(2, '0')
  const dd = String(d.getDate()).padStart(2, '0')
  return `${mm}/${dd}`
}

export interface HighlightSegment {
  text: string
  matched: boolean
}

export interface SearchStorageLike {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

export const DEFAULT_SEARCH_SCOPE = 'all'

export const EMPTY_SEARCH_STATE: Readonly<SearchQueryState> = {
  text: '',
  scope: DEFAULT_SEARCH_SCOPE,
  tokens: [],
}

export function createSearchState(
  partial?: Partial<SearchQueryState>,
  defaultScope = DEFAULT_SEARCH_SCOPE,
): SearchQueryState {
  return {
    text: partial?.text ?? '',
    scope: partial?.scope ?? defaultScope,
    tokens: partial?.tokens ? [...partial.tokens] : [],
    ...(partial?.sort ? { sort: partial.sort } : {}),
  }
}

export function sameFilterToken(a: SearchFilterToken, b: SearchFilterToken): boolean {
  return (
    a.key.toLowerCase() === b.key.toLowerCase() &&
    a.value.toLowerCase() === b.value.toLowerCase()
  )
}

export function hasActiveSearchQuery(
  state: SearchQueryState,
  defaultScope = DEFAULT_SEARCH_SCOPE,
): boolean {
  return (
    state.text.trim().length > 0 ||
    state.tokens.length > 0 ||
    (state.scope !== '' && state.scope !== defaultScope)
  )
}

export function toggleFilterToken(
  tokens: readonly SearchFilterToken[],
  target: SearchFilterToken,
  options?: { replaceSameKey?: boolean },
): SearchFilterToken[] {
  const exists = tokens.some((t) => sameFilterToken(t, target))
  if (exists) {
    return tokens.filter((t) => !sameFilterToken(t, target))
  }
  if (options?.replaceSameKey) {
    return [
      ...tokens.filter((t) => t.key.toLowerCase() !== target.key.toLowerCase()),
      target,
    ]
  }
  return [...tokens, target]
}

export function buildFilterToken(
  key: string,
  value: string,
  qualifiers?: readonly SearchQualifierDef[],
): SearchFilterToken {
  const cleanKey = key.trim().toLowerCase()
  const cleanVal = value.trim()
  const def = qualifiers?.find((q) => q.key.toLowerCase() === cleanKey)
  const displayValue = def?.valueLabels?.[cleanVal] ?? def?.valueLabels?.[cleanVal.toLowerCase()]
  return {
    key: def?.key ?? cleanKey,
    label: def?.label ?? cleanKey,
    value: cleanVal,
    ...(displayValue ? { displayValue } : {}),
  }
}

const QUALIFIER_TOKEN_RE = /(?:^|\s)([a-zA-Z][a-zA-Z0-9_-]{0,24}):(?:"([^"]+)"|'([^']+)'|(\S+))/g

/**
 * Extracts structured `key:value` qualifiers from free text.
 * When `qualifiers` is provided (and `allowUnknown` is false), only declared keys are extracted.
 */
export function parseInlineQualifiers(
  rawText: string,
  qualifiers?: readonly SearchQualifierDef[],
  options?: { allowUnknown?: boolean },
): { text: string; tokens: SearchFilterToken[] } {
  const allowUnknown = options?.allowUnknown ?? !qualifiers
  const knownKeys = new Set((qualifiers ?? []).map((q) => q.key.toLowerCase()))
  const tokens: SearchFilterToken[] = []
  const kept: string[] = []
  let lastIdx = 0

  QUALIFIER_TOKEN_RE.lastIndex = 0
  let match: RegExpExecArray | null
  while ((match = QUALIFIER_TOKEN_RE.exec(rawText)) !== null) {
    const full = match[0]
    const rawKey = match[1]
    const rawVal = (match[2] ?? match[3] ?? match[4] ?? '').trim()
    const keyLower = rawKey.toLowerCase()

    if (!rawVal || (!allowUnknown && !knownKeys.has(keyLower))) {
      continue
    }

    const leadingSpace = full.startsWith(' ') || full.startsWith('\t') ? 1 : 0
    const tokenStart = match.index + leadingSpace
    if (tokenStart > lastIdx) {
      kept.push(rawText.slice(lastIdx, tokenStart))
    }
    const token = buildFilterToken(rawKey, rawVal, qualifiers)
    if (!tokens.some((t) => sameFilterToken(t, token))) {
      tokens.push(token)
    }
    lastIdx = match.index + full.length
  }

  if (lastIdx < rawText.length) {
    kept.push(rawText.slice(lastIdx))
  }

  const remaining = kept.join(' ').replace(/\s+/g, ' ').trim()
  return { text: remaining, tokens }
}

/**
 * Checks whether a live input string ends with a completed qualifier (terminated by space)
 * and peels it into a structured token without disrupting the remaining text.
 */
export function commitTrailingQualifier(
  draft: string,
  qualifiers: readonly SearchQualifierDef[],
): { nextDraft: string; token: SearchFilterToken | null } {
  if (!draft.endsWith(' ') || qualifiers.length === 0) {
    return { nextDraft: draft, token: null }
  }
  const trimmedEnd = draft.slice(0, -1)
  const m = trimmedEnd.match(/(?:^|\s)([a-zA-Z][a-zA-Z0-9_-]{0,24}):(?:"([^"]+)"|'([^']+)'|(\S+))$/)
  if (!m) return { nextDraft: draft, token: null }

  const rawKey = m[1]
  const rawVal = (m[2] ?? m[3] ?? m[4] ?? '').trim()
  const def = qualifiers.find((q) => q.key.toLowerCase() === rawKey.toLowerCase())
  if (!def || !rawVal) return { nextDraft: draft, token: null }

  const prefixLen = trimmedEnd.length - m[0].length
  const nextDraft = trimmedEnd.slice(0, prefixLen).trimEnd()
  return {
    nextDraft: nextDraft ? `${nextDraft} ` : '',
    token: buildFilterToken(def.key, rawVal, qualifiers),
  }
}

/**
 * Matches a typed alias against scope definitions (used for macOS Spotlight-style Tab scope locking).
 */
export function matchScopeAlias(
  draft: string,
  scopes: readonly SearchScopeDef[],
): SearchScopeDef | null {
  const clean = draft.trim().toLowerCase()
  if (!clean) return null
  for (const sc of scopes) {
    if (sc.key.toLowerCase() === clean || sc.label.toLowerCase() === clean) {
      return sc
    }
    if (sc.aliases?.some((a) => a.toLowerCase() === clean)) {
      return sc
    }
  }
  return null
}

/**
 * Computes active inline qualifier completion suggestions when the user types
 * `key:` / `key:partial` (value mode) or a partial known qualifier key before `:`.
 */
export function getQualifierCompletion(
  draft: string,
  qualifiers: readonly SearchQualifierDef[],
): QualifierCompletionState | null {
  if (!draft || qualifiers.length === 0) return null

  const valueMatch = draft.match(/(?:^|\s)([a-zA-Z][a-zA-Z0-9_-]{0,24}):(\S*)$/)
  if (valueMatch) {
    const rawKey = valueMatch[1]
    const valFrag = valueMatch[2] ?? ''
    const def = qualifiers.find((q) => q.key.toLowerCase() === rawKey.toLowerCase())
    if (!def) return null

    const candidates: Array<{ value: string; label?: string }> = []
    if (def.suggestions && def.suggestions.length > 0) {
      for (const s of def.suggestions) candidates.push(s)
    } else if (def.valueLabels) {
      for (const [k, lbl] of Object.entries(def.valueLabels)) {
        if (lbl !== undefined) candidates.push({ value: k, label: lbl })
      }
    }
    if (candidates.length === 0) return null

    const fragLower = valFrag.toLowerCase()
    const matched = candidates
      .filter(
        (c) =>
          !fragLower ||
          c.value.toLowerCase().includes(fragLower) ||
          (c.label ?? '').toLowerCase().includes(fragLower),
      )
      .slice(0, 8)
      .map((c) => ({
        id: `${def.key}:${c.value}`,
        key: def.key,
        label: def.label,
        value: c.value,
        displayValue: c.label ?? def.valueLabels?.[c.value] ?? c.value,
        insertText: `${def.key}:${c.value}`,
      }))

    if (matched.length === 0) return null
    const tokenPartLen = rawKey.length + 1 + valFrag.length
    return {
      mode: 'value',
      qualifierKey: def.key,
      fragment: valFrag,
      replaceStart: draft.length - tokenPartLen,
      suggestions: matched,
    }
  }

  return null
}

/**
 * XSS-safe text highlighter that splits `text` into plain / matched segments.
 * Supports multi-term queries (whitespace-separated) and merges overlapping ranges.
 */
export function tokenizeHighlight(text: string, query: string): HighlightSegment[] {
  if (!text) return []
  const terms = query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter((t) => t.length > 0)
    .slice(0, 8)
  if (terms.length === 0) {
    return [{ text, matched: false }]
  }

  const lower = text.toLowerCase()
  const ranges: Array<[number, number]> = []

  for (const term of terms) {
    let from = 0
    while (from < lower.length) {
      const idx = lower.indexOf(term, from)
      if (idx === -1) break
      ranges.push([idx, idx + term.length])
      from = idx + term.length
    }
  }

  if (ranges.length === 0) {
    return [{ text, matched: false }]
  }

  ranges.sort((a, b) => a[0] - b[0] || a[1] - b[1])
  const merged: Array<[number, number]> = []
  for (const [start, end] of ranges) {
    const prev = merged[merged.length - 1]
    if (prev && start <= prev[1]) {
      if (end > prev[1]) prev[1] = end
    } else {
      merged.push([start, end])
    }
  }

  const segments: HighlightSegment[] = []
  let cursor = 0
  for (const [start, end] of merged) {
    if (start > cursor) {
      segments.push({ text: text.slice(cursor, start), matched: false })
    }
    segments.push({ text: text.slice(start, end), matched: true })
    cursor = end
  }
  if (cursor < text.length) {
    segments.push({ text: text.slice(cursor), matched: false })
  }
  return segments
}

/**
 * Serializes SearchQueryState into clean URL query parameters for lossless Page Handoff.
 */
export function serializeSearchState(
  state: SearchQueryState,
  defaultScope = DEFAULT_SEARCH_SCOPE,
): Record<string, string> {
  const params: Record<string, string> = {}
  const trimmed = state.text.trim()
  if (trimmed) params.q = trimmed
  if (state.scope && state.scope !== defaultScope) params.scope = state.scope
  if (state.tokens.length > 0) {
    params.f = state.tokens
      .map((t) => `${encodeURIComponent(t.key)}:${encodeURIComponent(t.value)}`)
      .join(',')
  }
  if (state.sort && state.sort !== 'relevance') {
    params.sort = state.sort
  }
  return params
}

export function toSearchQueryString(
  state: SearchQueryState,
  defaultScope = DEFAULT_SEARCH_SCOPE,
): string {
  const record = serializeSearchState(state, defaultScope)
  const sp = new URLSearchParams()
  for (const [k, v] of Object.entries(record)) {
    sp.set(k, v)
  }
  return sp.toString()
}

/**
 * Parses URLSearchParams, a query string, or a plain record back into SearchQueryState.
 */
export function parseSearchState(
  input: string | URLSearchParams | Readonly<Record<string, string | undefined | null>>,
  qualifiers?: readonly SearchQualifierDef[],
  defaultScope = DEFAULT_SEARCH_SCOPE,
): SearchQueryState {
  const get = (key: string): string | null => {
    if (typeof input === 'string') {
      const cleaned = input.startsWith('?') ? input.slice(1) : input
      return new URLSearchParams(cleaned).get(key)
    }
    if (input instanceof URLSearchParams) {
      return input.get(key)
    }
    const v = input[key]
    return typeof v === 'string' ? v : null
  }

  const text = (get('q') ?? '').trim()
  const scope = (get('scope') ?? '').trim() || defaultScope
  const rawF = (get('f') ?? '').trim()
  const tokens: SearchFilterToken[] = []

  if (rawF) {
    for (const part of rawF.split(',')) {
      const colonIdx = part.indexOf(':')
      if (colonIdx <= 0) continue
      try {
        const key = decodeURIComponent(part.slice(0, colonIdx)).trim()
        const val = decodeURIComponent(part.slice(colonIdx + 1)).trim()
        if (!key || !val) continue
        const tok = buildFilterToken(key, val, qualifiers)
        if (!tokens.some((t) => sameFilterToken(t, tok))) {
          tokens.push(tok)
        }
      } catch {
        // Ignore malformed percent-encoding from external links
      }
    }
  }

  const rawSort = get('sort')
  const sort = rawSort === 'recent' ? 'recent' : rawSort === 'relevance' ? 'relevance' : undefined

  return {
    text,
    scope,
    tokens,
    ...(sort ? { sort } : {}),
  }
}

export function formatSearchSummary(
  state: SearchQueryState,
  scopes?: readonly SearchScopeDef[],
  defaultScope = DEFAULT_SEARCH_SCOPE,
): string {
  const parts: string[] = []
  if (state.scope && state.scope !== defaultScope) {
    const label = scopes?.find((s) => s.key === state.scope)?.label ?? state.scope
    parts.push(`[${label}]`)
  }
  for (const tok of state.tokens) {
    parts.push(`${tok.label}:${tok.displayValue ?? tok.value}`)
  }
  const trimmed = state.text.trim()
  if (trimmed) parts.push(trimmed)
  return parts.join(' · ')
}

export function createSearchQueryFingerprint(
  state: SearchQueryState,
  defaultScope = DEFAULT_SEARCH_SCOPE,
): string {
  const normalizedScope = state.scope || defaultScope
  const sortedTokens = [...state.tokens]
    .map((t) => `${t.key.toLowerCase()}:${t.value.toLowerCase()}`)
    .sort()
    .join('|')
  return `${normalizedScope.toLowerCase()}::${sortedTokens}::${state.text.trim().toLowerCase()}`
}

function itemMatchesTokens<TMeta>(
  item: SearchResultItem<TMeta>,
  tokens: readonly SearchFilterToken[],
): boolean {
  if (tokens.length === 0) return true
  const facets = item.facets
  for (const tok of tokens) {
    const keyLower = tok.key.toLowerCase()
    const valLower = tok.value.toLowerCase()
    if (!facets) return false
    const facetEntry = Object.entries(facets).find(([k]) => k.toLowerCase() === keyLower)
    if (!facetEntry) return false
    const raw = facetEntry[1]
    if (raw === undefined) return false
    if (Array.isArray(raw)) {
      if (!raw.some((v) => String(v).toLowerCase().includes(valLower))) return false
    } else if (!String(raw).toLowerCase().includes(valLower)) {
      return false
    }
  }
  return true
}

function scoreItem<TMeta>(item: SearchResultItem<TMeta>, terms: readonly string[]): number {
  if (terms.length === 0) return 1
  const title = item.title.toLowerCase()
  const subtitle = (item.subtitle ?? '').toLowerCase()
  const crumbs = (item.breadcrumbs ?? []).join(' ').toLowerCase()
  const keywords = (item.keywords ?? []).join(' ').toLowerCase()
  const badge = (item.badge ?? '').toLowerCase()
  const metaText = (item.metaText ?? '').toLowerCase()

  let total = 0
  for (const term of terms) {
    if (title === term) total += 100
    else if (title.startsWith(term)) total += 70
    else if (title.includes(term)) total += 45
    else if (metaText.includes(term)) total += 35
    else if (keywords.includes(term)) total += 30
    else if (crumbs.includes(term)) total += 24
    else if (subtitle.includes(term)) total += 18
    else if (badge.includes(term)) total += 12
    else return 0
  }
  return total
}

export interface FilterSearchItemsOptions {
  defaultScope?: string
  groupLabels?: Readonly<Record<string, string>>
  limitPerGroup?: number
}

/**
 * Zero-config client-side matcher and grouper over SearchResultItem lists.
 */
export function filterSearchItems<TMeta = unknown>(
  items: readonly SearchResultItem<TMeta>[],
  state: SearchQueryState,
  options?: FilterSearchItemsOptions,
): { groups: SearchResultGroup<TMeta>[]; totalCount: number } {
  const defaultScope = options?.defaultScope ?? DEFAULT_SEARCH_SCOPE
  const limitPerGroup = options?.limitPerGroup ?? Infinity
  const terms = state.text
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)

  const scored: Array<{ item: SearchResultItem<TMeta>; score: number; index: number }> = []
  for (let i = 0; i < items.length; i++) {
    const item = items[i]
    if (state.scope && state.scope !== defaultScope && item.scope && item.scope !== state.scope) {
      continue
    }
    if (!itemMatchesTokens(item, state.tokens)) continue
    const score = scoreItem(item, terms)
    if (score <= 0) continue
    scored.push({ item, score, index: i })
  }

  scored.sort((a, b) => b.score - a.score || a.index - b.index)

  const groupOrder: string[] = []
  const byGroup = new Map<string, SearchResultItem<TMeta>[]>()
  for (const { item } of scored) {
    let bucket = byGroup.get(item.group)
    if (!bucket) {
      bucket = []
      byGroup.set(item.group, bucket)
      groupOrder.push(item.group)
    }
    if (bucket.length < limitPerGroup) {
      bucket.push(item)
    }
  }

  const groups: SearchResultGroup<TMeta>[] = groupOrder.map((key) => ({
    key,
    label: options?.groupLabels?.[key] ?? key,
    items: byGroup.get(key) ?? [],
  }))

  return { groups, totalCount: scored.length }
}

export interface SearchHistoryStoreOptions {
  storageKey?: string
  maxRecent?: number
  maxFavorites?: number
  persist?: boolean
  storage?: SearchStorageLike | null
  defaultScope?: string
  scopes?: readonly SearchScopeDef[]
  /** Ranking order for non-favorite history: `'frecency'` (default, frequency+recency) or `'recent'` (chronological). */
  sortBy?: 'frecency' | 'recent'
  /** Optional seed entries populated only when storage has no persisted record yet. */
  initialEntries?: readonly SearchHistoryEntry[]
}

export interface SearchHistoryStore {
  getAll(now?: number): { favorites: SearchHistoryEntry[]; recent: SearchHistoryEntry[] }
  record(state: SearchQueryState, now?: number): SearchHistoryEntry | null
  toggleFavorite(id: string): boolean
  remove(id: string): void
  clearRecent(): void
}

function getDefaultStorage(): SearchStorageLike | null {
  try {
    if (typeof globalThis !== 'undefined' && 'localStorage' in globalThis && globalThis.localStorage) {
      return globalThis.localStorage
    }
  } catch {
    // Restricted storage environment
  }
  return null
}

/**
 * Storage-safe Recent + Favorite + Frecency history store with graceful in-memory fallback.
 */
export function createSearchHistoryStore(
  options: SearchHistoryStoreOptions = {},
): SearchHistoryStore {
  const {
    storageKey = 'larry-ui:search-history:v1',
    maxRecent = 8,
    maxFavorites = 12,
    persist = true,
    defaultScope = DEFAULT_SEARCH_SCOPE,
    scopes,
    sortBy = 'frecency',
    initialEntries,
  } = options

  const storage = persist ? (options.storage === undefined ? getDefaultStorage() : options.storage) : null
  let memoryEntries: SearchHistoryEntry[] = initialEntries
    ? initialEntries.map((e) => ({
        ...e,
        query: {
          ...e.query,
          tokens: e.query.tokens.map((t) => ({ ...t })),
        },
      }))
    : []

  function load(): SearchHistoryEntry[] {
    if (!storage) return memoryEntries
    try {
      const raw = storage.getItem(storageKey)
      if (raw === null) return memoryEntries
      const parsed = JSON.parse(raw)
      if (!Array.isArray(parsed)) return []
      return parsed.filter(
        (e): e is SearchHistoryEntry =>
          Boolean(e) &&
          typeof e.id === 'string' &&
          typeof e.label === 'string' &&
          Boolean(e.query) &&
          typeof e.query.text === 'string' &&
          Array.isArray(e.query.tokens),
      )
    } catch {
      return memoryEntries
    }
  }

  function save(entries: SearchHistoryEntry[]): void {
    memoryEntries = entries
    if (!storage) return
    try {
      storage.setItem(storageKey, JSON.stringify(entries))
    } catch {
      // Ignore quota / privacy mode errors
    }
  }

  function sortEntries(entries: SearchHistoryEntry[], mode: 'frecency' | 'recent', now = Date.now()): SearchHistoryEntry[] {
    return [...entries].sort((a, b) => {
      if (mode === 'frecency') {
        const diff = computeSearchHistoryWeight(b, now) - computeSearchHistoryWeight(a, now)
        if (Math.abs(diff) > 0.01) return diff
      }
      return b.lastUsedAt - a.lastUsedAt || b.usedCount - a.usedCount
    })
  }

  function prune(entries: SearchHistoryEntry[], now = Date.now()): SearchHistoryEntry[] {
    const favorites = sortEntries(entries.filter((e) => e.favorite), 'frecency', now).slice(0, maxFavorites)
    const recent = sortEntries(entries.filter((e) => !e.favorite), sortBy, now).slice(0, maxRecent)
    return [...favorites, ...recent]
  }

  return {
    getAll(now = Date.now()) {
      const all = load()
      const favorites = sortEntries(all.filter((e) => e.favorite), 'frecency', now)
      const recent = sortEntries(all.filter((e) => !e.favorite), sortBy, now)
      return { favorites, recent }
    },

    record(state: SearchQueryState, now = Date.now()) {
      if (!hasActiveSearchQuery(state, defaultScope)) return null
      const id = createSearchQueryFingerprint(state, defaultScope)
      const label = formatSearchSummary(state, scopes, defaultScope)
      const all = load()
      const idx = all.findIndex((e) => e.id === id)
      const cleanQuery: SearchQueryState = {
        text: state.text.trim(),
        scope: state.scope || defaultScope,
        tokens: state.tokens.map((t) => ({ ...t })),
        ...(state.sort ? { sort: state.sort } : {}),
      }
      let nextEntry: SearchHistoryEntry
      if (idx >= 0) {
        const existing = all[idx]
        nextEntry = {
          ...existing,
          query: cleanQuery,
          label,
          usedCount: existing.usedCount + 1,
          lastUsedAt: now,
        }
        all[idx] = nextEntry
      } else {
        nextEntry = {
          id,
          query: cleanQuery,
          label,
          favorite: false,
          usedCount: 1,
          lastUsedAt: now,
        }
        all.push(nextEntry)
      }
      save(prune(all, now))
      return nextEntry
    },

    toggleFavorite(id: string) {
      const all = load()
      const entry = all.find((e) => e.id === id)
      if (!entry) return false
      entry.favorite = !entry.favorite
      save(prune(all))
      return entry.favorite
    },

    remove(id: string) {
      const all = load().filter((e) => e.id !== id)
      save(all)
    },

    clearRecent() {
      const all = load().filter((e) => e.favorite)
      save(all)
    },
  }
}

export interface AsyncSearchGuard {
  start(): { seq: number; signal: AbortSignal }
  isCurrent(seq: number): boolean
  cancel(): void
}

/**
 * Monotonic sequence + AbortController guard preventing stale async search results
 * from overwriting newer user queries.
 */
export function createAsyncSearchGuard(): AsyncSearchGuard {
  let seq = 0
  let controller: AbortController | null = null

  return {
    start() {
      controller?.abort()
      controller = new AbortController()
      seq += 1
      return { seq, signal: controller.signal }
    },
    isCurrent(candidateSeq: number) {
      return candidateSeq === seq
    },
    cancel() {
      seq += 1
      controller?.abort()
      controller = null
    },
  }
}

const SAFE_DATA_IMAGE_RE = /^data:image\/(?:png|jpeg|jpg|webp|gif|avif|svg\+xml);/i
const CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/

/**
 * Validates and normalizes preview media URLs against a strict protocol allowlist:
 * - `https:` / `http:`
 * - root-relative paths starting with `/` (rejecting protocol-relative `//` or `/\`)
 * - `blob:` object URLs
 * - optionally `data:image/*` when `allowDataImage` is explicitly enabled (images/posters only)
 */
export function sanitizeSearchPreviewUrl(
  raw: string | undefined | null,
  options?: Readonly<{ allowDataImage?: boolean }>,
): string | null {
  if (typeof raw !== 'string') return null
  const trimmed = raw.trim()
  if (!trimmed || CONTROL_CHAR_RE.test(trimmed)) return null

  if (trimmed.startsWith('/')) {
    if (trimmed.startsWith('//') || trimmed.startsWith('/\\')) return null
    return trimmed
  }

  const lower = trimmed.toLowerCase()
  if (lower.startsWith('https://') || lower.startsWith('http://') || lower.startsWith('blob:')) {
    return trimmed
  }

  if (options?.allowDataImage && SAFE_DATA_IMAGE_RE.test(trimmed)) {
    return trimmed
  }

  return null
}

/**
 * Appends clean PDF viewer fragment parameters (`#toolbar=0&navpanes=0`) when absent.
 */
export function buildPdfPreviewSrc(safeSrc: string): string {
  if (safeSrc.includes('#')) return safeSrc
  return `${safeSrc}#toolbar=0&navpanes=0`
}

/**
 * Resolves the iframe `sandbox` attribute for embeddable preview media.
 * HTML defaults to strict empty `sandbox=""` (zero script execution, zero same-origin);
 * PDF uses `allow-same-origin` without `allow-scripts`.
 */
export function resolvePreviewMediaSandbox(
  media: Readonly<Pick<SearchPreviewMedia, 'kind' | 'allowScripts'>>,
): string {
  if (media.kind === 'html') {
    return media.allowScripts ? 'allow-scripts' : ''
  }
  if (media.kind === 'pdf') {
    return 'allow-same-origin'
  }
  return ''
}

/**
 * Heavy embedded media kinds benefit from a short mount debounce when navigating
 * rapidly with ArrowUp/ArrowDown keys to avoid iframe/decoder thrashing.
 */
export function isHeavyPreviewMediaKind(kind: SearchPreviewMediaKind | undefined): boolean {
  return kind === 'pdf' || kind === 'html' || kind === 'video'
}
