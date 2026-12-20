import {
  RiBookOpenLine,
  RiContactsBook2Line,
  RiFolder3Line,
  RiHashtag,
  RiHeartPulseLine,
  RiHomeSmile2Line,
  RiKanbanView2,
  RiLinksLine,
  RiSearchLine,
  RiShieldCheckLine,
  RiSparkling2Line,
  RiTeamLine,
  RiUserHeartLine,
} from '@remixicon/react'
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { CodeBlock } from '../larry-ui/console/code-block'
import { SearchTrigger } from '../larry-ui/console/search-input-bar'
import {
  createSearchState,
  sameFilterToken,
  type SearchFilterToken,
  type SearchQueryState,
  type SearchResultItem,
} from '../larry-ui/console/search-model'
import { SpotlightSearch } from '../larry-ui/console/spotlight-search'
import { isSpotlightGroupAllowed, isSpotlightRouteAllowed } from '../lib/capabilities'
import { useCapabilities } from './CapabilitiesContext'
import { usePageSearchState, type PageSearchItem } from './PageSearchContext'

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
  pageItem?: PageSearchItem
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
    title: '近况',
    subtitle: '最近动态、线路信号与核心指标',
    keywords: ['overview', 'home', 'dashboard', 'jinkuang', '首页', '近况', '总览'],
    icon: <RiHomeSmile2Line className="size-4" aria-hidden="true" />,
  },
  {
    path: '/work?tab=todos',
    title: '工作 · 任务',
    subtitle: '看板任务流、子步骤与派单编排',
    keywords: ['work', 'todos', 'tasks', 'kanban', 'gongzuo', 'renwu', '工作', '任务', '待办', '看板'],
    icon: <RiKanbanView2 className="size-4" aria-hidden="true" />,
  },
  {
    path: '/work?tab=space',
    title: '工作 · 空间',
    subtitle: '成品画廊、资料箱与 Finder 文件系统浏览',
    keywords: [
      'work',
      'space',
      'files',
      'finder',
      'drive',
      'gallery',
      'inbox',
      'kongjian',
      '工作',
      '空间',
      '画廊',
      '资料箱',
      '文件',
    ],
    icon: <RiFolder3Line className="size-4" aria-hidden="true" />,
  },
  {
    path: '/memory',
    title: '记忆 · 记忆',
    subtitle: '结构化记忆文档与检索视角',
    keywords: ['memory', 'jiyi', '记忆', '文档', '知识'],
    icon: <RiBookOpenLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/memory?tab=persona',
    title: '记忆 · 人设',
    subtitle: '人设文档、核心准则与家目录索引',
    keywords: ['persona', 'memory', 'renshe', '人设', '人格', '性格'],
    icon: <RiUserHeartLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/team',
    title: '伙伴 · 编队',
    subtitle: '编队拓扑图、协作连线与会话管理',
    keywords: ['team', 'org', 'topology', 'huoban', 'biandui', '伙伴', '编队', '拓扑', '团队'],
    icon: <RiTeamLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/team?tab=colleagues',
    title: '伙伴 · 同事',
    subtitle: '同事画像、时区信息与私密备注',
    keywords: ['colleagues', 'people', 'tongshi', '同事', '名片', '通讯录'],
    icon: <RiContactsBook2Line className="size-4" aria-hidden="true" />,
  },
  {
    path: '/team?tab=channels',
    title: '伙伴 · 群聊',
    subtitle: 'Slack 群聊频道与对话权限设置',
    keywords: ['channels', 'slack', 'qunliao', '群聊', '频道', '群组'],
    icon: <RiHashtag className="size-4" aria-hidden="true" />,
  },
  {
    path: '/status?tab=watch',
    title: '状态 · 体检',
    subtitle: '运行时体检、环境健康与磁盘空间',
    keywords: ['status', 'watch', 'runtime', 'doctor', 'zhuangtai', 'tijian', '状态', '体检', '巡检', '版本', '磁盘'],
    icon: <RiHeartPulseLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/status?tab=mesh',
    title: '状态 · 互联',
    subtitle: '设备互联网络、分区隔离与实时延迟',
    keywords: [
      'status',
      'mesh',
      'p2p',
      'network',
      'topology',
      'hulian',
      '设备互联网络',
      '状态',
      '互联',
      '拓扑',
      '节点',
      '分区',
    ],
    icon: <RiLinksLine className="size-4" aria-hidden="true" />,
  },
  {
    path: '/status?tab=skills',
    title: '状态 · 技能',
    subtitle: '技能库、版本检查与安全分级',
    keywords: ['status', 'skills', 'plugins', 'jineng', '状态', '技能', '单源', '升级'],
    icon: <RiSparkling2Line className="size-4" aria-hidden="true" />,
  },
  {
    path: '/status?tab=audit',
    title: '状态 · 安全',
    subtitle: '安全总览、审计记录与待确认动态',
    keywords: ['status', 'audit', 'security', 'logs', 'anquan', 'shenji', '状态', '安全', '审计', '审批'],
    icon: <RiShieldCheckLine className="size-4" aria-hidden="true" />,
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
      className="h-9 min-w-9 w-9 shrink-0 justify-center md:h-8 md:min-w-44 md:w-44 md:justify-start"
    />
  )
}

export interface ConsoleSpotlightProps {
  currentPath: string
  currentSearch?: string
  onNavigate: (href: string) => void
}

/**
 * Unified lightweight SpotlightSearch modal powered by LarryUI:
 * - Shows current page's concrete items first (click/Enter jumps or opens detail directly)
 * - Always offers 1-keystroke quick navigation across all 5 console pages & sub-tabs
 * - Supports Shift+Enter / footer handoff to filter the current page when supported
 */
export function ConsoleSpotlight({
  currentPath,
  currentSearch = '',
  onNavigate,
}: Readonly<ConsoleSpotlightProps>) {
  const caps = useCapabilities()
  const { search, spotlightOpen, setSpotlightOpen } = usePageSearchState()
  const [queryState, setQueryState] = useState<SearchQueryState>(() => createSearchState())

  useEffect(() => {
    if (spotlightOpen) {
      setQueryState({ ...createSearchState(), text: search.query ?? '' })
    }
  }, [spotlightOpen, search.query])

  const items = useMemo<SearchResultItem<SpotlightMeta>[]>(() => {
    const pageItems: SearchResultItem<SpotlightMeta>[] = (search.items ?? [])
      .filter((item) => isSpotlightGroupAllowed(item.group, caps))
      .map((item) => ({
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
          pageItem: item,
        },
      }))

    const currentTab = new URLSearchParams(currentSearch).get('tab')
    const currentFull = currentTab ? `${currentPath}?tab=${currentTab}` : currentPath
    const routeItems: SearchResultItem<SpotlightMeta>[] = QUICK_ROUTES.filter(
      (r) =>
        isSpotlightRouteAllowed(r.path, caps) &&
        r.path !== currentFull &&
        !(r.path === '/' && currentPath === '/'),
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
  }, [search.items, currentPath, currentSearch, onNavigate, caps])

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

  const renderPreviewMedia = useMemo(() => {
    if (!search.renderPreviewMedia) return undefined
    return (activeItem: SearchResultItem<SpotlightMeta>) => {
      const pageItem = activeItem.meta?.pageItem
      if (!pageItem) return null
      return search.renderPreviewMedia?.(pageItem, queryState.text, () =>
        handleOpenPreviewMedia(activeItem),
      )
    }
  }, [handleOpenPreviewMedia, queryState.text, search.renderPreviewMedia])

  const defaultRenderPreviewCodeBlock = useCallback(
    (code: string, language?: string, meta?: { filename?: string }) => (
      <CodeBlock
        code={code}
        language={language}
        filename={meta?.filename}
        compact
        showHeader={false}
        showLineNumbers={false}
        copyable={false}
      />
    ),
    [],
  )

  const handleActiveItemChange = useCallback(
    (item: SearchResultItem<SpotlightMeta> | null, state: SearchQueryState) => {
      search.onActiveItemChange?.(item?.meta?.pageItem ?? null, state)
    },
    [search.onActiveItemChange],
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
      onOpenPreviewMedia={handleOpenPreviewMedia}
      onActiveItemChange={handleActiveItemChange}
      handoffLabel={
        queryState.text.trim()
          ? `在当前页筛选「${queryState.text.trim()}」`
          : '在当前页应用筛选'
      }
      renderItemIcon={renderItemIcon}
      renderPreviewMedia={activeLayout === 'split' ? renderPreviewMedia : undefined}
      renderPreviewCodeBlock={
        activeLayout === 'split'
          ? (search.renderPreviewCodeBlock ?? defaultRenderPreviewCodeBlock)
          : undefined
      }
      renderPreviewMarkdown={activeLayout === 'split' ? search.renderPreviewMarkdown : undefined}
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
