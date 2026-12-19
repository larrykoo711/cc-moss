import {
  createContext,
  useContext,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from 'react'
import type {
  SearchFilterToken,
  SearchQualifierDef,
  SearchQuickBadge,
  SearchQueryState,
  SearchResultItem,
} from '../larry-ui/console/search-model'

export interface PageSearchItem {
  id: string
  title: string
  subtitle?: string
  group: string
  badge?: string
  metaText?: string
  keywords?: readonly string[]
  /** Structured facet values matched by Spotlight filter tokens (`type`, `ext`, `in`, etc.). */
  facets?: Readonly<Record<string, string | readonly string[] | undefined>>
  /** Optional rich preview payload for split-layout Spotlight preview pane. */
  preview?: SearchResultItem['preview']
  icon?: ReactNode
  onSelect: () => void
  /** Optional handler when user clicks the right-side rich media preview stage. */
  onOpenMedia?: () => void
}

export interface PageSearchConfig {
  /** Short placeholder shown in the Header SearchTrigger capsule. */
  placeholder?: string
  /** Active text filter currently applied on this page (echoed in Header SearchTrigger). */
  query?: string
  /** Callback to update or clear this page's active text filter. */
  onQueryChange?: (next: string) => void
  /** Concrete items on the current page searchable directly inside Spotlight. */
  items?: readonly PageSearchItem[]
  /** Group display label map keyed by `item.group`. */
  groupLabels?: Readonly<Record<string, string>>
  /** Spotlight layout (`'list'` default, or `'split'` with live right preview pane). */
  layout?: 'list' | 'split'
  /** Declared inline qualifiers (`type:image`, `ext:pdf`, `in:gallery`). */
  qualifiers?: readonly SearchQualifierDef[]
  /** One-click filter badges shown beneath the Spotlight input bar. */
  quickBadges?: readonly SearchQuickBadge[]
  /** Raycast-style space-triggered command aliases (e.g. `"pdf"` + Space -> `ext:pdf` chip). */
  commandAliases?: Readonly<Record<string, SearchFilterToken>>
  /** Optional custom media stage renderer forwarded to SpotlightPreviewPane. */
  renderPreviewMedia?: (item: PageSearchItem, query: string, onOpen: () => void) => ReactNode
  /** Optional syntax-highlighted code renderer forwarded to SpotlightPreviewPane. */
  renderPreviewCodeBlock?: (
    code: string,
    language?: string,
    meta?: { filename?: string },
  ) => ReactNode
  /** Optional custom Markdown renderer forwarded to SpotlightPreviewPane. */
  renderPreviewMarkdown?: (
    content: string,
    meta?: { query: string; filename?: string },
  ) => ReactNode
  /** Fired when the active/focused Spotlight preview item changes (for lazy chunk fetching). */
  onActiveItemChange?: (item: PageSearchItem | null, state: SearchQueryState) => void
}

interface InternalPageSearchState extends PageSearchConfig {
  _owner?: symbol
}

interface PageSearchActionsValue {
  setSearch: Dispatch<SetStateAction<InternalPageSearchState>>
  setSpotlightOpen: Dispatch<SetStateAction<boolean>>
}

interface PageSearchReadValue {
  search: InternalPageSearchState
  spotlightOpen: boolean
}

const PageSearchActionsContext = createContext<PageSearchActionsValue | null>(null)
const PageSearchReadContext = createContext<PageSearchReadValue | null>(null)

function shallowEqualRecord(
  a?: Readonly<Record<string, string>>,
  b?: Readonly<Record<string, string>>,
): boolean {
  if (a === b) return true
  if (!a || !b) return false
  const aKeys = Object.keys(a)
  const bKeys = Object.keys(b)
  if (aKeys.length !== bKeys.length) return false
  for (const key of aKeys) {
    if (a[key] !== b[key]) return false
  }
  return true
}

export function PageSearchProvider({ children }: Readonly<{ children: ReactNode }>) {
  const [search, setSearch] = useState<InternalPageSearchState>({})
  const [spotlightOpen, setSpotlightOpen] = useState(false)

  // Stable actions context so pages calling `usePageSearch` never re-render when state changes.
  const actions = useMemo(() => ({ setSearch, setSpotlightOpen }), [])
  const readValue = useMemo(() => ({ search, spotlightOpen }), [search, spotlightOpen])

  return (
    <PageSearchActionsContext.Provider value={actions}>
      <PageSearchReadContext.Provider value={readValue}>
        {children}
      </PageSearchReadContext.Provider>
    </PageSearchActionsContext.Provider>
  )
}

export function usePageSearchState() {
  const read = useContext(PageSearchReadContext)
  const actions = useContext(PageSearchActionsContext)
  return {
    search: read?.search ?? {},
    spotlightOpen: read?.spotlightOpen ?? false,
    setSpotlightOpen: actions?.setSpotlightOpen ?? (() => {}),
  }
}

/**
 * Lets the active page register lightweight contextual Spotlight search items and
 * optional page-level filter handoff into the unified Global Header SearchTrigger.
 * Uses split read/write contexts + shallow record equality so inline `groupLabels`
 * never trigger render loops, and owner-guarded cleanup preserves incoming pages.
 */
export function usePageSearch(config: PageSearchConfig) {
  const actions = useContext(PageSearchActionsContext)
  const setSearch = actions?.setSearch
  const ownerRef = useRef<symbol | null>(null)
  if (ownerRef.current === null) {
    ownerRef.current = Symbol('page-search')
  }
  const {
    placeholder,
    query,
    onQueryChange,
    items,
    groupLabels,
    layout,
    qualifiers,
    quickBadges,
    commandAliases,
    renderPreviewMedia,
    renderPreviewCodeBlock,
    renderPreviewMarkdown,
    onActiveItemChange,
  } = config

  useLayoutEffect(() => {
    if (!setSearch) return
    const owner = ownerRef.current!
    setSearch((prev) => {
      if (
        prev._owner === owner &&
        prev.placeholder === placeholder &&
        prev.query === query &&
        prev.onQueryChange === onQueryChange &&
        prev.items === items &&
        prev.layout === layout &&
        prev.qualifiers === qualifiers &&
        prev.quickBadges === quickBadges &&
        prev.commandAliases === commandAliases &&
        prev.renderPreviewMedia === renderPreviewMedia &&
        prev.renderPreviewCodeBlock === renderPreviewCodeBlock &&
        prev.renderPreviewMarkdown === renderPreviewMarkdown &&
        prev.onActiveItemChange === onActiveItemChange &&
        shallowEqualRecord(prev.groupLabels, groupLabels)
      ) {
        return prev
      }
      return {
        _owner: owner,
        placeholder,
        query,
        onQueryChange,
        items,
        groupLabels,
        layout,
        qualifiers,
        quickBadges,
        commandAliases,
        renderPreviewMedia,
        renderPreviewCodeBlock,
        renderPreviewMarkdown,
        onActiveItemChange,
      }
    })
  }, [
    setSearch,
    placeholder,
    query,
    onQueryChange,
    items,
    groupLabels,
    layout,
    qualifiers,
    quickBadges,
    commandAliases,
    renderPreviewMedia,
    renderPreviewCodeBlock,
    renderPreviewMarkdown,
    onActiveItemChange,
  ])

  useLayoutEffect(() => {
    if (!setSearch) return
    const owner = ownerRef.current!
    return () => {
      setSearch((prev) => (prev._owner === owner ? {} : prev))
    }
  }, [setSearch])
}
