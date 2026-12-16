import {
  RiBookOpenLine,
  RiDashboardLine,
  RiFolder3Line,
  RiKanbanView2,
  RiRadarLine,
  RiSearchLine,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiTeamLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { SearchTrigger } from '../larry-ui/console/search-input-bar'
import {
  createSearchState,
  sameFilterToken,
  type SearchFilterToken,
  type SearchQueryState,
  type SearchResultItem,
} from '../larry-ui/console/search-model'
import { SpotlightPreviewPane, SpotlightSearch } from '../larry-ui/console/spotlight-search'
import { usePageSearchState } from './PageSearchContext'

/**
 * Raycast-style space-triggered command conversion:
 * When the user types a known command keyword followed by a trailing space
 * (e.g. `pdf `, `image `, `png `, `gif `), automatically commit it as a
 * structured `SearchFilterToken` chip and keep the input ready for further text.
 */
export function consumeSpaceCommandAlias(
  next: SearchQueryState,
  aliases?: Readonly<Record<string, SearchFilterToken>>,
): SearchQueryState {
  if (!aliases || !next.text.endsWith(' ')) return next
  const trimmed = next.text.trim()
  if (!trimmed || /\s/.test(trimmed)) return next
  const matched = aliases[trimmed.toLowerCase()]
  if (!matched) return next
  const alreadyPresent = next.tokens.some((tok) => sameFilterToken(tok, matched))
  return {
    ...next,
    text: '',
    tokens: alreadyPresent ? next.tokens : [...next.tokens, matched],
  }
}

interface SpotlightMeta {
  onSelect: () => void
  onOpenMedia?: () => void
  icon?: ReactNode
}

interface QuickRouteDef {
  path: string
  title: string
  subtitle: string
  keywords: readonly string[]
  icon: ReactNode
}

const QUICK_ROUTES: readonly QuickRouteDef[] = [
  {
    path: '/',
    title: '概览',
    subtitle: '系统状态、安全动态与核心指标总览',
    keywords: ['overview', 'home', 'dashboard', 'gailan', '首页', '总览'],
    icon: <RiDashboardLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/todos',
    title: '任务',
    subtitle: '看板任务流、子步骤与派单编排',
    keywords: ['todos', 'tasks', 'kanban', 'renwu', '待办', '看板'],
    icon: <RiKanbanView2 className="size-4" aria-hidden="true" />,
  },
  {
    path: '/space',
    title: '空间',
    subtitle: '成品画廊、资料箱与 Finder 文件系统浏览',
    keywords: [
      'space',
      'files',
      'finder',
      'drive',
      'gallery',
      'inbox',
      'kongjian',
      '空间',
      '画廊',
      '资料箱',
      '文件',
    ],
    icon: <RiFolder3Line className="size-4" aria-hidden="true" />,
  },
  {
    path: '/knowledge',
    title: '知识',
    subtitle: '人设文档与结构化记忆索引',
    keywords: ['knowledge', 'memory', 'persona', 'zhishi', '记忆', '文档'],
    icon: <RiBookOpenLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/team',
    title: '团队',
    subtitle: '组织协作拓扑图、同事通讯录与 Slack 群组权限',
    keywords: ['team', 'topology', 'contacts', 'channels', 'tuandui', '拓扑', '编队', '群组'],
    icon: <RiTeamLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/audit',
    title: '审计',
    subtitle: '脱敏 audit.jsonl 动作流水与 Slack 待批观察',
    keywords: ['audit', 'security', 'logs', 'shenji', '安全', '审批'],
    icon: <RiShieldCheckLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/skills',
    title: '技能',
    subtitle: '全局单源技能库、版本对账与上游更新检查',
    keywords: ['skills', 'plugins', 'jineng', '单源', '升级'],
    icon: <RiSparkling2Line className="size-4" aria-hidden="true" />,
  },
  {
    path: '/watch',
    title: '巡检',
    subtitle: '运行时版本治理、环境卫生与 5-Watch 0-Token 巡检总线',
    keywords: ['watch', 'runtime', 'doctor', 'xunjian', '巡检', '版本', '磁盘'],
    icon: <RiRadarLine className="size-4" aria-hidden="true" />,
  },
]

/**
 * Compact Header SearchTrigger capsule placed consistently in the Global Header.
 * Clicking or pressing Cmd/Ctrl+K expands the unified LarryUI SpotlightSearch modal.
 */
export function HeaderSpotlightTrigger() {
  const { search, setSpotlightOpen } = usePageSearchState()
  const activeText = (search.query ?? '').trim()

  const activeQuery = useMemo<SearchQueryState | undefined>(() => {
    if (!activeText) return undefined
    return { ...createSearchState(), text: activeText }
  }, [activeText])

  const handleClear = useMemo(() => {
    if (!activeText || !search.onQueryChange) return undefined
    return () => search.onQueryChange?.('')
  }, [activeText, search])

  return (
    <SearchTrigger
      onOpen={() => setSpotlightOpen(true)}
      activeQuery={activeQuery}
      onClear={handleClear}
      placeholder={search.placeholder ?? '快速搜索…'}
      shortcutHint="⌘K"
      size="sm"
      mode="auto"
      collapseBelow="md"
      surface="card"
      className="h-9 min-w-9 w-9 shrink-0 justify-center md:h-8 md:w-44 md:justify-start"
    />
  )
}

export interface ConsoleSpotlightProps {
  currentPath: string
  onNavigate: (href: string) => void
}

/**
 * Unified lightweight SpotlightSearch modal powered by LarryUI:
 * - Shows current page's concrete items first (click/Enter jumps or opens detail directly)
 * - Always offers 1-keystroke quick navigation across all 7 console pages
 * - Supports Shift+Enter / footer handoff to filter the current page when supported
 */
export function ConsoleSpotlight({
  currentPath,
  onNavigate,
}: Readonly<ConsoleSpotlightProps>) {
  const { search, spotlightOpen, setSpotlightOpen } = usePageSearchState()
  const [queryState, setQueryState] = useState<SearchQueryState>(() => createSearchState())

  useEffect(() => {
    if (spotlightOpen) {
      setQueryState({ ...createSearchState(), text: search.query ?? '' })
    }
  }, [spotlightOpen, search.query])

  const items = useMemo<SearchResultItem<SpotlightMeta>[]>(() => {
    const pageItems: SearchResultItem<SpotlightMeta>[] = (search.items ?? []).map((item) => ({
      id: item.id,
      title: item.title,
      subtitle: item.subtitle,
      group: item.group,
      badge: item.badge,
      metaText: item.metaText,
      keywords: item.keywords,
      facets: item.facets,
      preview: item.preview,
      meta: {
        onSelect: item.onSelect,
        onOpenMedia: item.onOpenMedia,
        icon: item.icon,
      },
    }))

    const routeItems: SearchResultItem<SpotlightMeta>[] = QUICK_ROUTES.filter(
      (r) => r.path !== currentPath,
    ).map((route) => ({
      id: `route:${route.path}`,
      title: route.title,
      subtitle: route.subtitle,
      group: 'routes',
      badge: '页面',
      keywords: route.keywords,
      meta: {
        onSelect: () => onNavigate(route.path),
        icon: route.icon,
      },
    }))

    return [...pageItems, ...routeItems]
  }, [search.items, currentPath, onNavigate])

  const groupLabels = useMemo<Record<string, string>>(
    () => ({
      ...(search.groupLabels ?? {}),
      routes: '快速跳转',
    }),
    [search.groupLabels],
  )

  const handleSelect = useCallback((item: SearchResultItem<SpotlightMeta>) => {
    item.meta?.onSelect()
  }, [])

  const handleHandoff = useMemo(() => {
    if (!search.onQueryChange) return undefined
    return (state: SearchQueryState) => {
      search.onQueryChange?.(state.text.trim())
    }
  }, [search])

  const renderItemIcon = useCallback((item: SearchResultItem<SpotlightMeta>) => {
    return item.meta?.icon ?? <RiSearchLine className="size-4" aria-hidden="true" />
  }, [])

  const handleQueryChange = useCallback(
    (next: SearchQueryState) => {
      setQueryState(consumeSpaceCommandAlias(next, search.commandAliases))
    },
    [search.commandAliases],
  )

  const handleOpenPreviewMedia = useCallback(
    (item: SearchResultItem<SpotlightMeta>) => {
      setSpotlightOpen(false)
      if (item.meta?.onOpenMedia) {
        item.meta.onOpenMedia()
      } else {
        item.meta?.onSelect()
      }
    },
    [setSpotlightOpen],
  )

  const renderPreview = useCallback(
    (item: SearchResultItem<SpotlightMeta> | null, state: SearchQueryState) => (
      <SpotlightPreviewPane
        item={item}
        query={state.text}
        icon={item?.meta?.icon}
        qualifiers={search.qualifiers}
        onOpenMedia={handleOpenPreviewMedia}
      />
    ),
    [handleOpenPreviewMedia, search.qualifiers],
  )

  const activeLayout = search.layout ?? 'list'

  return (
    <SpotlightSearch<SpotlightMeta>
      open={spotlightOpen}
      onOpenChange={setSpotlightOpen}
      query={queryState}
      onQueryChange={handleQueryChange}
      items={items}
      groupLabels={groupLabels}
      qualifiers={search.qualifiers}
      quickBadges={search.quickBadges}
      limitPerGroup={8}
      layout={activeLayout}
      size={activeLayout === 'split' ? 'lg' : 'md'}
      motion="center-fade"
      enableShortcut
      showHistory={false}
      showItemsWhenEmpty
      onSelect={handleSelect}
      onHandoff={handleHandoff}
      handoffLabel={
        queryState.text.trim()
          ? `在当前页筛选「${queryState.text.trim()}」`
          : '在当前页应用筛选'
      }
      renderItemIcon={renderItemIcon}
      renderPreview={activeLayout === 'split' ? renderPreview : undefined}
      title="快速搜索"
      placeholder={search.placeholder ?? '搜索当前页内容或跳转页面…'}
      emptyTitle="没有匹配结果"
      emptyDescription={
        search.commandAliases
          ? '可输入 pdf / image / png / gif / md / html 按空格触发命令筛选，或更换关键词。'
          : search.onQueryChange
            ? '尝试更换关键词，或按 ⇧↵ 直接在当前页筛选。'
            : '尝试搜索其他名称、标识或目标页面。'
      }
    />
  )
}
