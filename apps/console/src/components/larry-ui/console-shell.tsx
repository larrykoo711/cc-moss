import { joinClass } from '../../lib/cn'
import {
  RiCloseLine,
  RiSideBarFill,
  type RemixiconComponentType,
} from '@remixicon/react'
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import type { BorderBeamPreset } from './border-beam-model'
import { MobileBottomNav, type MobileNavTab } from './mobile-bottom-nav'
import {
  NavProgress,
  type NavProgressScope,
  type NavProgressVariant,
} from './nav-progress'
import { MossTooltip } from './Tooltip'
import { isComposingKey } from '../../larry-ui/hooks/use-composed-input'
import { BREAKPOINTS, useMediaQuery } from '../../larry-ui/hooks/use-media-query'

const DRAWER_FOCUSABLE_SELECTOR =
  'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'

export type ConsoleShellVariant = 'classic' | 'inset' | 'floating'
export type SidebarCollapseMode = 'icon' | 'offcanvas' | 'none'
export type SidebarWidthTier = 'compact' | 'default' | 'wide'
export type ShellHeaderVariant = 'solid' | 'translucent' | 'minimal'
export type ShellContentWidth = 'full' | 'xl' | 'lg' | 'prose'
export type ShellContentPadding = 'none' | 'compact' | 'comfortable'
export type ShellLayoutMode = 'scroll' | 'fixed'
export type NavBadgeTone = 'primary' | 'moss' | 'amber' | 'crimson' | 'neutral'

export const SIDEBAR_WIDTH_TIERS: Record<
  SidebarWidthTier,
  { expanded: number; collapsed: number }
> = {
  compact: { expanded: 132, collapsed: 48 },
  default: { expanded: 224, collapsed: 60 },
  wide: { expanded: 256, collapsed: 60 },
}

export interface ConsoleNavItem {
  id: string
  title: string
  href: string
  icon: RemixiconComponentType
  badge?: string | number
  badgeTone?: NavBadgeTone
  meta?: string
  muted?: boolean
}

export interface ConsoleNavGroup {
  id?: string
  title?: string
  items: readonly ConsoleNavItem[]
}

export interface ShellRenderContext {
  collapsed: boolean
  compact: boolean
  variant: ConsoleShellVariant
  isMobile: boolean
}

export type ShellContextualSlot = ReactNode | ((ctx: ShellRenderContext) => ReactNode)

export interface ConsoleShellProps {
  variant?: ConsoleShellVariant
  appName: string
  appLogo?: ReactNode
  pathname: string
  navGroups: readonly ConsoleNavGroup[]
  mobileTabs?: readonly MobileNavTab[]
  showMobileBottomNav?: boolean
  onNavigate: (href: string) => void
  loading?: boolean
  loadingScope?: NavProgressScope
  loadingVariant?: NavProgressVariant
  loadingPreset?: BorderBeamPreset
  sidebarHeader?: ShellContextualSlot
  sidebarPrimaryAction?: ShellContextualSlot
  sidebarFooter?: ShellContextualSlot
  headerLeft?: ReactNode
  headerCenter?: ReactNode
  headerRight?: ReactNode
  /** Optional slim banner mounted flush below header across both scroll and fixed layouts. */
  topBanner?: ReactNode
  headerVariant?: ShellHeaderVariant
  sidebarCollapsible?: SidebarCollapseMode
  sidebarOpen?: boolean
  defaultSidebarOpen?: boolean
  onSidebarOpenChange?: (open: boolean) => void
  sidebarSize?: SidebarWidthTier
  sidebarWidth?: number
  contentMaxWidth?: ShellContentWidth
  contentPadding?: ShellContentPadding
  layoutMode?: ShellLayoutMode
  contained?: boolean
  children: ReactNode
}

function isRouteActive(pathname: string, href: string): boolean {
  if (href === '/') return pathname === '/'
  return pathname === href || pathname.startsWith(`${href}/`)
}

function resolveSlot(slot: ShellContextualSlot | undefined, ctx: ShellRenderContext): ReactNode {
  if (typeof slot === 'function') return slot(ctx)
  return slot ?? null
}

const CONTENT_WIDTH_CLASS: Record<ShellContentWidth, string> = {
  full: 'w-full',
  xl: 'mx-auto w-full max-w-[1320px]',
  lg: 'mx-auto w-full max-w-[1080px]',
  prose: 'mx-auto w-full max-w-[820px]',
}

const CONTENT_PADDING_CLASS: Record<ShellContentPadding, string> = {
  none: 'p-0',
  compact: 'p-3 md:p-4',
  comfortable: 'px-4 py-4 md:px-7 md:py-5',
}

const BADGE_TONE_CLASS: Record<NavBadgeTone, string> = {
  primary: 'bg-primary-soft text-primary-ink border border-primary-border',
  moss: 'bg-moss-soft text-moss-ink border border-moss-border',
  amber: 'bg-amber-soft text-amber-ink border border-amber-border',
  crimson: 'bg-crimson-soft text-crimson-ink border border-crimson-border',
  neutral: 'bg-muted text-muted-foreground border border-border',
}

/**
 * LarryUI ConsoleShell adapted for Warm Moss Studio.
 * Default `variant="inset"` mounts the sidebar directly on `--sidebar` and elevates the
 * main workspace inside a rounded inset card (`rounded-2xl border border-border bg-background shadow-xs`).
 */
export function ConsoleShell({
  variant = 'inset',
  appName,
  appLogo,
  pathname,
  navGroups,
  mobileTabs,
  showMobileBottomNav = true,
  onNavigate,
  loading = false,
  loadingScope,
  loadingVariant = 'beam',
  loadingPreset = 'brand',
  sidebarHeader,
  sidebarPrimaryAction,
  sidebarFooter,
  headerLeft,
  headerCenter,
  headerRight,
  topBanner,
  headerVariant,
  sidebarCollapsible = 'icon',
  sidebarOpen: controlledSidebarOpen,
  defaultSidebarOpen = true,
  onSidebarOpenChange,
  sidebarSize = 'default',
  sidebarWidth,
  contentMaxWidth = 'xl',
  contentPadding = 'comfortable',
  layoutMode = 'scroll',
  contained = false,
  children,
}: Readonly<ConsoleShellProps>) {
  const resolvedHeaderVariant: ShellHeaderVariant =
    headerVariant ?? (variant === 'inset' || variant === 'floating' ? 'minimal' : 'solid')
  const sizeSpec = SIDEBAR_WIDTH_TIERS[sidebarSize]
  const expandedSidebarWidth = sidebarWidth ?? sizeSpec.expanded
  const collapsedSidebarWidth = sizeSpec.collapsed
  const isCompactSidebar = sidebarSize === 'compact' || expandedSidebarWidth <= 164

  const [uncontrolledSidebarOpen, setUncontrolledSidebarOpen] = useState(defaultSidebarOpen)
  const sidebarOpen = controlledSidebarOpen ?? uncontrolledSidebarOpen
  const setSidebarOpen = (next: boolean) => {
    setUncontrolledSidebarOpen(next)
    onSidebarOpenChange?.(next)
  }

  const isNarrowViewport = useMediaQuery(BREAKPOINTS.tabletOrBelow, false)
  const [mobileDrawerOpen, setMobileDrawerOpen] = useState(false)
  const mobileDrawerRef = useRef<HTMLElement>(null)
  const mobileDrawerTriggerRef = useRef<HTMLElement | null>(null)

  useEffect(() => {
    if (!isNarrowViewport && mobileDrawerOpen) {
      setMobileDrawerOpen(false)
    }
  }, [isNarrowViewport, mobileDrawerOpen])

  useEffect(() => {
    if (!mobileDrawerOpen) return
    const prev = document.activeElement instanceof HTMLElement ? document.activeElement : null
    mobileDrawerTriggerRef.current = prev
    const drawerEl = mobileDrawerRef.current
    drawerEl?.focus()

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isComposingKey(e)) {
        e.preventDefault()
        setMobileDrawerOpen(false)
        return
      }
      if (e.key === 'Tab' && drawerEl) {
        const focusables = Array.from(
          drawerEl.querySelectorAll<HTMLElement>(DRAWER_FOCUSABLE_SELECTOR),
        ).filter((el) => el.offsetParent !== null || el.getClientRects().length > 0)
        if (focusables.length === 0) {
          e.preventDefault()
          drawerEl.focus()
          return
        }
        const first = focusables[0]!
        const last = focusables[focusables.length - 1]!
        const active = document.activeElement instanceof HTMLElement ? document.activeElement : null

        if (e.shiftKey) {
          if (!active || active === first || active === drawerEl || !drawerEl.contains(active)) {
            e.preventDefault()
            last.focus()
          }
        } else if (!active || active === last || !drawerEl.contains(active)) {
          e.preventDefault()
          first.focus()
        }
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      if (mobileDrawerTriggerRef.current?.isConnected) {
        mobileDrawerTriggerRef.current.focus()
      }
    }
  }, [mobileDrawerOpen])

  const flatItems = navGroups.flatMap((g) => g.items)
  const resolvedMobileTabs: readonly MobileNavTab[] =
    mobileTabs ??
    flatItems.slice(0, 5).map((i) => ({
      id: i.id,
      title: i.title,
      href: i.href,
      icon: i.icon,
    }))

  const sidebarCollapsed = !sidebarOpen && sidebarCollapsible === 'icon'
  const sidebarHidden = !sidebarOpen && sidebarCollapsible === 'offcanvas'
  const desktopNavContentRef = useRef<HTMLDivElement>(null)
  const [navIndicator, setNavIndicator] = useState<{
    top: number
    height: number
    animate: boolean
  } | null>(null)

  const measureDesktopNavIndicator = useCallback(() => {
    const container = desktopNavContentRef.current
    if (!container) return
    const activeEl = container.querySelector<HTMLElement>(
      '[data-slot="shell-nav-item"][aria-current="page"]',
    )
    if (!activeEl) {
      setNavIndicator(null)
      return
    }
    const containerRect = container.getBoundingClientRect()
    const activeRect = activeEl.getBoundingClientRect()
    if (activeRect.height <= 0) return
    const nextTop = Math.round(activeRect.top - containerRect.top)
    const nextHeight = Math.round(activeRect.height)
    setNavIndicator((prev) => {
      if (prev && prev.top === nextTop && prev.height === nextHeight) return prev
      return { top: nextTop, height: nextHeight, animate: prev !== null }
    })
  }, [])

  useLayoutEffect(() => {
    measureDesktopNavIndicator()
  }, [measureDesktopNavIndicator, pathname, sidebarCollapsed, sidebarHidden, navGroups])

  useEffect(() => {
    const container = desktopNavContentRef.current
    if (!container || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(() => measureDesktopNavIndicator())
    ro.observe(container)
    return () => ro.disconnect()
  }, [measureDesktopNavIndicator, sidebarHidden])

  const slotCtx: ShellRenderContext = {
    collapsed: sidebarCollapsed,
    compact: isCompactSidebar,
    variant,
    isMobile: false,
  }

  const handleToggleSidebar = () => {
    const isNarrow =
      isNarrowViewport || (typeof window !== 'undefined' && window.innerWidth < 1024)
    if (isNarrow) {
      setMobileDrawerOpen((o) => !o)
    } else if (sidebarCollapsible !== 'none') {
      setSidebarOpen(!sidebarOpen)
    }
  }

  const sidebarToggleExpanded = isNarrowViewport ? mobileDrawerOpen : sidebarOpen

  const headerChromeClass =
    resolvedHeaderVariant === 'translucent'
      ? 'border-b border-border bg-card/85 backdrop-blur-md'
      : resolvedHeaderVariant === 'minimal'
        ? 'border-b border-border/75 bg-background/85 backdrop-blur-md'
        : 'border-b border-border bg-card'

  const renderBrandLockup = (collapsed: boolean, compact = false) => {
    const custom = resolveSlot(sidebarHeader, { ...slotCtx, collapsed, compact })
    if (custom) return custom
    return (
      <div className="flex min-w-0 items-center gap-2">
        {appLogo ?? (
          <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] bg-primary font-mono text-xs font-semibold text-primary-foreground">
            {appName.charAt(0).toUpperCase()}
          </span>
        )}
        {!collapsed && (
          <span className="truncate font-brand text-[15px] font-bold tracking-[-0.025em] text-sidebar-foreground">
            {appName}
          </span>
        )}
      </div>
    )
  }

  const renderNavList = (
    groups: readonly ConsoleNavGroup[],
    collapsed: boolean,
    closeMobile?: boolean,
  ) => {
    const isDesktopRail = !closeMobile
    const useGlidingPill = isDesktopRail && navIndicator !== null
    return (
      <nav
        aria-label="控制台主导航"
        className={joinClass(
          'scrollbar-slim flex-1 overflow-y-auto overscroll-contain py-1.5',
          collapsed ? 'px-1.5' : isCompactSidebar ? 'px-2' : 'px-2.5',
        )}
      >
        <div
          ref={isDesktopRail ? desktopNavContentRef : undefined}
          className="relative space-y-2.5"
        >
          {useGlidingPill && navIndicator && (
            <span
              aria-hidden="true"
              data-slot="shell-nav-indicator"
              data-collapsed={collapsed ? 'true' : undefined}
              style={{
                height: `${navIndicator.height}px`,
                transform: `translateY(${navIndicator.top}px)`,
              }}
              className={joinClass(
                'console-nav-indicator',
                navIndicator.animate &&
                  'transition-[transform,height] duration-200 ease-[var(--dl-ease-enter)] motion-reduce:transition-none',
              )}
            />
          )}
          {groups.map((group, gIdx) => (
            <div key={group.id ?? group.title ?? gIdx} className="space-y-0.5">
              {group.title && !collapsed && (
                <div className="px-2 pb-1 text-xs font-medium tracking-[0.02em] text-muted-foreground">
                  {group.title}
                </div>
              )}
              {group.items.map((item) => {
                const Icon = item.icon
                const active = isRouteActive(pathname, item.href)
                const badgeTone = item.badgeTone ?? 'neutral'
                const btn = (
                  <button
                    key={item.id}
                    type="button"
                    data-slot="shell-nav-item"
                    data-route={item.href}
                    data-collapsed={collapsed ? 'true' : undefined}
                    aria-label={collapsed ? item.title : undefined}
                    aria-current={active ? 'page' : undefined}
                    onClick={() => {
                      onNavigate(item.href)
                      if (closeMobile) setMobileDrawerOpen(false)
                    }}
                    className={joinClass(
                      'relative z-10 flex w-full cursor-pointer items-center overflow-hidden rounded-[var(--r-control)] border border-transparent transition-[background-color,color,border-color,box-shadow,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                      collapsed
                        ? 'h-9 justify-center px-0'
                        : isCompactSidebar
                          ? 'h-9 gap-2 px-2.5 text-[13px]'
                          : 'min-h-9.5 gap-2.5 px-3 py-2 text-[13.5px]',
                      active
                        ? useGlidingPill
                          ? 'font-semibold text-sidebar-accent-foreground'
                          : 'console-nav-selected'
                        : item.muted
                          ? 'font-medium text-muted-foreground/65 hover:bg-primary-soft/60 hover:text-foreground'
                          : 'font-medium text-muted-foreground hover:bg-primary-soft/80 hover:text-foreground',
                    )}
                  >
                    <Icon className="size-4 shrink-0" aria-hidden="true" />
                    {!collapsed && (
                      <span className="min-w-0 flex-1 truncate text-left">{item.title}</span>
                    )}
                    {!collapsed && item.badge !== undefined && (
                      <span
                        className={joinClass(
                          'shrink-0 rounded-full font-mono text-xs font-semibold leading-none tabular-nums',
                          isCompactSidebar ? 'px-1.5 py-0.5' : 'px-2 py-0.5',
                          BADGE_TONE_CLASS[badgeTone],
                        )}
                      >
                        {item.badge}
                      </span>
                    )}
                    {!collapsed && item.badge === undefined && item.muted && !active && (
                      <span
                        aria-hidden="true"
                        data-slot="shell-nav-muted-dot"
                        className="size-1.5 shrink-0 rounded-full bg-border-control"
                      />
                    )}
                    {collapsed && item.badge !== undefined && item.badgeTone === 'amber' && (
                      <span
                        aria-hidden="true"
                        className="absolute top-1.5 right-1.5 size-1.5 rounded-full bg-amber"
                      />
                    )}
                    {collapsed && item.badge === undefined && item.muted && !active && (
                      <span
                        aria-hidden="true"
                        data-slot="shell-nav-muted-dot"
                        className="absolute top-2 right-2 size-1 rounded-full bg-border-control"
                      />
                    )}
                  </button>
                )
                return collapsed ? (
                  <MossTooltip key={item.id} side="right" content={item.title}>
                    {btn}
                  </MossTooltip>
                ) : (
                  btn
                )
              })}
            </div>
          ))}
        </div>
      </nav>
    )
  }

  const renderDesktopSidebar = () => {
    if (sidebarHidden) return null
    const primaryAction = resolveSlot(sidebarPrimaryAction, slotCtx)
    const footerNode = resolveSlot(sidebarFooter, slotCtx)
    const widthPx = sidebarCollapsed ? collapsedSidebarWidth : expandedSidebarWidth

    const asideContainerClass =
      variant === 'floating'
        ? 'm-2.5 mr-0 rounded-2xl border border-sidebar-border bg-sidebar shadow-xs'
        : variant === 'inset'
          ? 'bg-transparent'
          : 'border-r border-sidebar-border bg-sidebar'

    return (
      <aside
        data-slot="app-sidebar"
        data-variant={variant}
        data-collapsed={sidebarCollapsed ? 'true' : undefined}
        style={{ width: `${widthPx}px` }}
        className={joinClass(
          'hidden shrink-0 flex-col overflow-hidden lg:flex',
          asideContainerClass,
        )}
      >
        <div
          className={joinClass(
            'flex h-[54px] shrink-0 items-center',
            sidebarCollapsed ? 'justify-center px-0' : isCompactSidebar ? 'px-3 pt-1' : 'px-4 pt-1',
          )}
        >
          {renderBrandLockup(sidebarCollapsed, isCompactSidebar)}
        </div>

        {primaryAction && <div className="shrink-0 px-2 pb-1">{primaryAction}</div>}

        {renderNavList(navGroups, sidebarCollapsed, false)}

        {footerNode && (
          <div
            data-slot="sidebar-footer"
            className={joinClass(
              'shrink-0',
              sidebarCollapsed
                ? 'flex flex-col items-center px-1.5 py-2.5'
                : isCompactSidebar
                  ? 'px-2 py-2.5'
                  : 'border-t border-sidebar-border/80 p-3',
            )}
          >
            {footerNode}
          </div>
        )}
      </aside>
    )
  }

  const renderMobileDrawer = () => {
    if (!mobileDrawerOpen) return null
    const mobileFooter = resolveSlot(sidebarFooter, {
      collapsed: false,
      compact: false,
      variant,
      isMobile: true,
    })

    return (
      <>
        <button
          type="button"
          tabIndex={-1}
          aria-label="关闭导航抽屉"
          onClick={() => setMobileDrawerOpen(false)}
          className={joinClass(
            'larry-overlay-backdrop inset-0 z-40 cursor-pointer border-0 bg-[var(--mask-bg)] p-0 backdrop-blur-[2px]',
            contained ? 'absolute' : 'fixed lg:hidden',
          )}
          data-state="open"
        />
        <aside
          ref={mobileDrawerRef}
          role="dialog"
          aria-modal="true"
          tabIndex={-1}
          aria-label="控制台移动导航"
          className={joinClass(
            'larry-drawer-left inset-y-0 left-0 z-50 flex w-64 flex-col border-r border-sidebar-border bg-sidebar shadow-2xl outline-none',
            contained ? 'absolute' : 'fixed lg:hidden',
          )}
        >
          <div className="flex h-14 shrink-0 items-center justify-between border-b border-sidebar-border px-3.5">
            {renderBrandLockup(false)}
            <button
              type="button"
              aria-label="关闭导航"
              onClick={() => setMobileDrawerOpen(false)}
              className="inline-flex size-8 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              <RiCloseLine className="size-4" aria-hidden="true" />
            </button>
          </div>
          {renderNavList(navGroups, false, true)}
          {mobileFooter && (
            <div className="shrink-0 border-t border-sidebar-border p-3">{mobileFooter}</div>
          )}
        </aside>
      </>
    )
  }

  const resolvedLoadingScope: NavProgressScope = loadingScope ?? (contained ? 'component' : 'page')
  const shellOuterBg = variant === 'inset' ? 'bg-sidebar' : 'bg-background'
  const insetWrapperClass =
    variant === 'inset'
      ? 'm-0 flex min-w-0 flex-1 flex-col overflow-hidden bg-background md:m-2 md:rounded-[var(--r-panel)] md:border md:border-border md:shadow-[var(--shadow-sm)] lg:m-2.5'
      : 'flex min-w-0 flex-1 flex-col overflow-hidden'

  return (
    <div
      data-slot="console-shell"
      data-variant={variant}
      className={joinClass(
        'relative flex w-full overflow-hidden text-foreground',
        shellOuterBg,
        contained ? 'h-full' : 'h-dvh',
      )}
    >
      <NavProgress
        active={loading}
        delayMs={0}
        height={3}
        scope={resolvedLoadingScope}
        variant={loadingVariant}
        preset={loadingPreset}
        className={resolvedLoadingScope === 'component' ? 'absolute inset-x-0 top-0 z-50' : undefined}
      />

      {renderDesktopSidebar()}
      {renderMobileDrawer()}

      {/* Main Inset Canvas */}
      <div data-slot="console-inset-canvas" className={joinClass('relative', insetWrapperClass)}>
        <header
          data-slot="console-header"
          className={joinClass(
            'relative z-30 flex min-h-[52px] shrink-0 items-center justify-between gap-1.5 border-b border-border bg-card px-3 md:gap-2.5 md:px-5',
            headerChromeClass,
          )}
        >
          <div className="flex min-w-0 flex-1 items-center gap-1.5 sm:gap-2">
            {sidebarCollapsible !== 'none' && (
              <MossTooltip
                side="bottom"
                content={
                  isNarrowViewport
                    ? mobileDrawerOpen
                      ? '关闭导航'
                      : '打开导航'
                    : sidebarOpen
                      ? '收起侧边栏'
                      : '展开侧边栏'
                }
              >
                <button
                  type="button"
                  data-slot="shell-sidebar-toggle"
                  aria-expanded={sidebarToggleExpanded}
                  aria-label={
                    isNarrowViewport
                      ? mobileDrawerOpen
                        ? '关闭导航抽屉'
                        : '打开导航抽屉'
                      : sidebarOpen
                        ? '收起侧边栏'
                        : '展开侧边栏'
                  }
                  onClick={handleToggleSidebar}
                  className={joinClass(
                    'size-8 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control-sm)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                    showMobileBottomNav ? 'hidden md:inline-flex' : 'inline-flex',
                  )}
                >
                  <RiSideBarFill
                    className={joinClass(
                      'size-[17px] transition-transform duration-150 motion-reduce:transition-none',
                      sidebarToggleExpanded ? '-scale-x-100' : '',
                    )}
                    aria-hidden="true"
                  />
                </button>
              </MossTooltip>
            )}
            <div className="min-w-0 shrink-0">{headerLeft}</div>
            {headerCenter && (
              <div className="ml-1 flex min-w-0 flex-1 items-center overflow-hidden sm:ml-1.5">{headerCenter}</div>
            )}
          </div>

          {headerRight && (
            <div className="flex shrink-0 items-center gap-1 sm:gap-1.5">{headerRight}</div>
          )}
        </header>

        {topBanner}

        <div className="relative flex min-h-0 min-w-0 flex-1 overflow-hidden">
          <main
            id="console-main-content"
            tabIndex={-1}
            data-slot="page-content"
            data-layout-mode={layoutMode}
            className={joinClass(
              'min-h-0 flex-1 outline-none',
              layoutMode === 'fixed'
                ? 'flex flex-col overflow-hidden'
                : 'scrollbar-slim overflow-x-hidden overflow-y-auto overscroll-contain',
              CONTENT_PADDING_CLASS[contentPadding],
              showMobileBottomNav &&
                (layoutMode === 'fixed'
                  ? 'pb-[calc(4.75rem+env(safe-area-inset-bottom))] md:pb-4'
                  : 'pb-[calc(5.25rem+env(safe-area-inset-bottom))] md:pb-6'),
            )}
          >
            <div
              className={joinClass(
                CONTENT_WIDTH_CLASS[contentMaxWidth],
                layoutMode === 'fixed' && 'flex min-h-0 min-w-0 flex-1 flex-col',
              )}
            >
              {children}
            </div>
          </main>
        </div>

        {showMobileBottomNav && (
          <MobileBottomNav
            contained={contained}
            pathname={pathname}
            tabs={resolvedMobileTabs}
            moreOpen={mobileDrawerOpen}
            onMoreOpenChange={setMobileDrawerOpen}
            onNavigate={onNavigate}
          />
        )}
      </div>
    </div>
  )
}
