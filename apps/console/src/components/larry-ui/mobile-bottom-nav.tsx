import { RiCloseLine, RiMenuLine, type RemixiconComponentType } from '@remixicon/react'
import { joinClass } from '../../lib/cn'
import {
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
} from 'react'

export interface MobileNavTab {
  id: string
  title: string
  href: string
  icon: RemixiconComponentType
  activeIcon?: RemixiconComponentType
}

export type MobileGlassVariant = 'split' | 'unified'
export type MobileGlassSurface = 'auto' | 'light' | 'dark'

export interface MobileBottomNavProps {
  pathname: string
  tabs: readonly MobileNavTab[]
  moreOpen: boolean
  onMoreOpenChange: (open: boolean) => void
  onNavigate: (href: string) => void
  moreLabel?: string
  closeLabel?: string
  ariaLabel?: string
  variant?: MobileGlassVariant
  surface?: MobileGlassSurface
  contained?: boolean
  className?: string
}

function isTabActive(pathname: string, href: string): boolean {
  if (href === '/') return pathname === '/'
  return pathname === href || pathname.startsWith(`${href}/`)
}

function detectDarkDocument(): boolean {
  if (typeof document === 'undefined') return false
  const root = document.documentElement
  return root.dataset.theme === 'dark' || root.classList.contains('dark')
}

function getGlassShellStyle(isDark: boolean): CSSProperties {
  return {
    backdropFilter: isDark
      ? 'blur(12px) saturate(185%) brightness(1.06)'
      : 'blur(12px) saturate(185%) brightness(1.03)',
    WebkitBackdropFilter: isDark
      ? 'blur(12px) saturate(185%) brightness(1.06)'
      : 'blur(12px) saturate(185%) brightness(1.03)',
    background: isDark
      ? 'linear-gradient(180deg, rgba(40, 35, 31, 0.90) 0%, rgba(28, 25, 23, 0.86) 100%)'
      : 'linear-gradient(180deg, rgba(255, 255, 255, 0.94) 0%, rgba(249, 247, 244, 0.90) 100%)',
    boxShadow: isDark
      ? 'inset 0 1px 1px rgba(255, 255, 255, 0.14), 0 0 0 1px rgba(255, 255, 255, 0.10), 0 12px 30px -6px rgba(0, 0, 0, 0.52)'
      : 'inset 0 1px 1px rgba(255, 255, 255, 0.94), 0 0 0 1px rgba(68, 52, 36, 0.10), 0 12px 28px -8px rgba(68, 52, 36, 0.18)',
  }
}

function getGlassLensStyle(isDark: boolean, lifted: boolean): CSSProperties {
  if (isDark) {
    return {
      background: lifted
        ? 'rgba(227, 138, 108, 0.22)'
        : 'rgba(227, 138, 108, 0.15)',
      boxShadow: 'inset 0 1px 1px rgba(255, 255, 255, 0.14)',
    }
  }
  return {
    background: lifted ? 'rgba(217, 119, 87, 0.18)' : 'rgba(217, 119, 87, 0.12)',
    boxShadow: 'inset 0 1px 1px rgba(255, 255, 255, 0.85)',
  }
}

export function MobileBottomNav({
  pathname,
  tabs,
  moreOpen,
  onMoreOpenChange,
  onNavigate,
  moreLabel = '更多',
  closeLabel = '关闭',
  ariaLabel = '移动端主导航',
  variant = 'split',
  surface = 'auto',
  contained = false,
  className,
}: Readonly<MobileBottomNavProps>) {
  const [autoDark, setAutoDark] = useState<boolean>(() =>
    surface === 'auto' ? detectDarkDocument() : false,
  )

  useEffect(() => {
    if (surface !== 'auto' || typeof document === 'undefined') return
    const sync = () => setAutoDark(detectDarkDocument())
    sync()
    const observer = new MutationObserver(sync)
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme', 'class'],
    })
    return () => observer.disconnect()
  }, [surface])

  const primaryTabs = tabs.slice(0, 5)
  const activePrimaryIndex = primaryTabs.findIndex((tab) => isTabActive(pathname, tab.href))
  const isSecondaryRoute = activePrimaryIndex === -1
  const isMoreActive = moreOpen || isSecondaryRoute
  const isDark = surface === 'dark' || (surface === 'auto' && autoDark)

  const slotCount = variant === 'unified' ? primaryTabs.length + 1 : primaryTabs.length
  const committedLensIndex =
    variant === 'unified'
      ? isMoreActive
        ? primaryTabs.length
        : activePrimaryIndex
      : isMoreActive
        ? -1
        : activePrimaryIndex

  const trackRef = useRef<HTMLDivElement>(null)
  const dragOriginRef = useRef<{ x: number; pointerId: number } | null>(null)
  const didScrubRef = useRef(false)
  const [scrubIndex, setScrubIndex] = useState<number | null>(null)
  const [isPressingTrack, setIsPressingTrack] = useState(false)

  const displayLensIndex = scrubIndex !== null ? scrubIndex : committedLensIndex
  const showLens = displayLensIndex >= 0 && displayLensIndex < slotCount

  const activeColor = 'var(--primary-ink)'
  const glassShellStyle = getGlassShellStyle(isDark)
  const glassLensStyle = getGlassLensStyle(isDark, isPressingTrack || scrubIndex !== null)

  function resolveSlotFromClientX(clientX: number): number | null {
    const el = trackRef.current
    if (!el || slotCount <= 0) return null
    const rect = el.getBoundingClientRect()
    if (rect.width <= 0) return null
    const ratio = (clientX - rect.left) / rect.width
    const clamped = Math.max(0, Math.min(0.9999, ratio))
    return Math.floor(clamped * slotCount)
  }

  function handleTrackPointerDown(e: ReactPointerEvent<HTMLDivElement>) {
    e.stopPropagation()
    if (e.button !== 0) return
    dragOriginRef.current = { x: e.clientX, pointerId: e.pointerId }
    didScrubRef.current = false
    setIsPressingTrack(true)
  }

  function handleTrackPointerMove(e: ReactPointerEvent<HTMLDivElement>) {
    const origin = dragOriginRef.current
    if (!origin) return
    if (!didScrubRef.current && Math.abs(e.clientX - origin.x) < 8) return
    if (!didScrubRef.current) {
      didScrubRef.current = true
      try {
        e.currentTarget.setPointerCapture(origin.pointerId)
      } catch {
        // Ignore capture failures on synthetic events
      }
    }
    const idx = resolveSlotFromClientX(e.clientX)
    if (idx !== null) setScrubIndex(idx)
  }

  function finishScrub(commit: boolean) {
    const finalIdx = scrubIndex
    const wasScrub = didScrubRef.current
    dragOriginRef.current = null
    setIsPressingTrack(false)
    setScrubIndex(null)
    if (commit && wasScrub && finalIdx !== null) {
      if (finalIdx < primaryTabs.length) {
        const target = primaryTabs[finalIdx]
        if (target) {
          onMoreOpenChange(false)
          onNavigate(target.href)
        }
      } else if (variant === 'unified') {
        onMoreOpenChange(!moreOpen)
      }
    }
    if (wasScrub) {
      setTimeout(() => {
        didScrubRef.current = false
      }, 0)
    }
  }

  function renderMoreButton(isDetachedOrb: boolean) {
    const highlighted =
      variant === 'unified'
        ? displayLensIndex === primaryTabs.length
        : isMoreActive
    const activeMoreLabel = moreOpen ? closeLabel : moreLabel

    const swapIcon = (
      <span className="larry-icon-swap size-[18px] shrink-0">
        <span className="larry-icon-swap-item" data-active={moreOpen ? 'false' : 'true'}>
          <RiMenuLine className="size-[18px]" aria-hidden="true" />
        </span>
        <span className="larry-icon-swap-item" data-active={moreOpen ? 'true' : 'false'}>
          <RiCloseLine className="size-[18px]" aria-hidden="true" />
        </span>
      </span>
    )

    if (isDetachedOrb) {
      return (
        <button
          type="button"
          data-slot="mobile-nav-more-orb"
          aria-label={activeMoreLabel}
          aria-expanded={moreOpen}
          aria-current={isSecondaryRoute && !moreOpen ? 'page' : undefined}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation()
            onMoreOpenChange(!moreOpen)
          }}
          style={glassShellStyle}
          className="pointer-events-auto relative flex size-[56px] shrink-0 cursor-pointer touch-manipulation flex-col items-center justify-center gap-[2px] overflow-hidden rounded-full border border-transparent text-muted-foreground transition-[color,transform] duration-150 ease-out hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          {highlighted && (
            <span
              aria-hidden="true"
              data-slot="glass-orb-lens"
              style={getGlassLensStyle(isDark, false)}
              className="pointer-events-none absolute inset-[4px] rounded-full"
            />
          )}
          <span
            className="relative z-10 inline-flex flex-col items-center justify-center gap-[2px]"
            style={highlighted ? { color: activeColor } : undefined}
          >
            <span className="relative inline-flex">
              {swapIcon}
              {isSecondaryRoute && !moreOpen && (
                <span
                  aria-hidden="true"
                  data-slot="secondary-route-dot"
                  className="absolute -top-0.5 -right-1.5 size-1.5 rounded-full bg-primary"
                />
              )}
            </span>
            <span className={joinClass('text-xs leading-none', highlighted ? 'font-semibold' : 'font-medium')}>
              {activeMoreLabel}
            </span>
          </span>
        </button>
      )
    }

    return (
      <button
        type="button"
        aria-label={activeMoreLabel}
        aria-expanded={moreOpen}
        aria-current={isSecondaryRoute && !moreOpen ? 'page' : undefined}
        onClick={() => {
          if (didScrubRef.current) return
          onMoreOpenChange(!moreOpen)
        }}
        style={highlighted ? { color: activeColor } : undefined}
        className="relative z-10 flex h-[48px] min-w-0 flex-1 cursor-pointer flex-col items-center justify-center gap-[2px] rounded-full px-1 text-xs leading-none text-muted-foreground transition-[color,transform] duration-150 ease-out hover:text-foreground enabled:active:scale-[0.96] motion-reduce:active:scale-100"
      >
        <span className="relative inline-flex">
          {swapIcon}
          {isSecondaryRoute && !moreOpen && (
            <span
              aria-hidden="true"
              data-slot="secondary-route-dot"
              className="absolute -top-0.5 -right-1.5 size-1.5 rounded-full bg-primary"
            />
          )}
        </span>
        <span className="truncate">{activeMoreLabel}</span>
      </button>
    )
  }

  return (
    <nav
      aria-label={ariaLabel}
      data-slot="mobile-bottom-nav"
      data-variant={variant}
      className={joinClass(
        'pointer-events-none inset-x-0 bottom-0 z-40 flex justify-center px-3 pt-4 pb-[calc(0.625rem+env(safe-area-inset-bottom))]',
        contained ? 'absolute' : 'fixed md:hidden',
        className,
      )}
    >
      <div
        onPointerDown={(e) => e.stopPropagation()}
        onClick={(e) => e.stopPropagation()}
        className={joinClass(
          'pointer-events-auto relative z-10 flex w-full max-w-[396px] items-center',
          variant === 'split' ? 'gap-2.5' : 'justify-center',
        )}
      >
        <div
          ref={trackRef}
          data-slot="liquid-glass-pill"
          onPointerDown={handleTrackPointerDown}
          onPointerMove={handleTrackPointerMove}
          onPointerUp={(e) => {
            e.stopPropagation()
            finishScrub(true)
          }}
          onPointerCancel={(e) => {
            e.stopPropagation()
            finishScrub(false)
          }}
          style={glassShellStyle}
          className="pointer-events-auto relative flex h-[56px] min-w-0 flex-1 cursor-pointer touch-pan-y select-none items-center overflow-hidden rounded-full border border-transparent p-[4px] active:cursor-grabbing"
        >
          <span
            aria-hidden="true"
            data-slot="glass-active-lens"
            data-active-index={displayLensIndex}
            style={{
              ...glassLensStyle,
              width: `calc((100% - 8px) / ${slotCount})`,
              transform: showLens
                ? `translate3d(${displayLensIndex * 100}%, 0, 0) scale(${scrubIndex !== null ? '1.04, 1.03' : isPressingTrack ? '1.01, 1.01' : '1, 1'})`
                : 'translate3d(0, 0, 0) scale(0.86)',
              opacity: showLens ? 1 : 0,
            }}
            className={joinClass(
              'pointer-events-none absolute top-[4px] bottom-[4px] left-[4px] rounded-full transition-[transform,opacity] motion-reduce:transition-none',
              scrubIndex !== null
                ? 'duration-[95ms] ease-[var(--ease-spring-soft)]'
                : 'duration-[320ms] ease-[var(--ease-spring-lens)]',
            )}
          />

          {primaryTabs.map((tab, idx) => {
            const active =
              scrubIndex !== null
                ? scrubIndex === idx
                : !moreOpen && isTabActive(pathname, tab.href)
            const Icon = active && tab.activeIcon ? tab.activeIcon : tab.icon
            return (
              <button
                key={tab.id}
                type="button"
                aria-current={!moreOpen && isTabActive(pathname, tab.href) ? 'page' : undefined}
                onClick={(e) => {
                  e.stopPropagation()
                  if (didScrubRef.current) return
                  onMoreOpenChange(false)
                  onNavigate(tab.href)
                }}
                style={active ? { color: activeColor } : undefined}
                className={joinClass(
                  'relative z-10 flex h-[48px] min-w-0 flex-1 cursor-pointer touch-manipulation flex-col items-center justify-center gap-[2px] rounded-full px-1 text-xs leading-none transition-[color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                  active ? 'font-semibold' : 'font-medium text-muted-foreground hover:text-foreground',
                )}
              >
                <Icon
                  aria-hidden="true"
                  className={joinClass('size-[18px] shrink-0 transition-transform duration-200 motion-reduce:transition-none', active && 'scale-[1.06]')}
                />
                <span className="truncate">{tab.title}</span>
              </button>
            )
          })}

          {variant === 'unified' && renderMoreButton(false)}
        </div>

        {variant === 'split' && renderMoreButton(true)}
      </div>
    </nav>
  )
}
