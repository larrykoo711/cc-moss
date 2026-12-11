// @larry-ui-source: components/console/launcher-and-search.tsx
import {
  RiApps2Line,
  RiArrowLeftLine,
  RiCloseLine,
  RiSearchLine,
} from '@remixicon/react'
import { Dialog } from 'radix-ui'
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import { isComposingKey, useComposingKeyGuard } from '../hooks/use-composed-input'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export interface LauncherAppGroup {
  key: string
  title: string
}

export interface LauncherAppEntry {
  key: string
  name: string
  label: string
  group: string
  href?: string
  icon: ReactNode
}

/**
 * Generic data-driven AppLauncher (zero hardcoded brand entries or hex colors):
 * - Desktop (>= md): centered 5-column command sheet
 * - Mobile (< md): top-slide 3-column sheet with 16px no-iOS-zoom search input
 * - Active app leads its group; IME-safe Escape/Enter handling; zero native title=
 */
export function AppLauncher({
  currentKey,
  groups,
  apps,
  onSelectApp,
  trigger,
  searchPlaceholder = '搜索应用…',
  emptyText = '没有匹配的应用',
  className,
}: Readonly<{
  currentKey: string
  groups: readonly LauncherAppGroup[]
  apps: readonly LauncherAppEntry[]
  onSelectApp?: (app: LauncherAppEntry) => void
  trigger?: ReactNode
  searchPlaceholder?: string
  emptyText?: string
  className?: string
}>) {
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')
  const [activeIndex, setActiveIndex] = useState(0)
  const [isDesktop, setIsDesktop] = useState(false)
  const inputRef = useRef<HTMLInputElement | null>(null)
  const launcherId = useId()
  const ime = useComposingKeyGuard()

  useEffect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return
    const mq = window.matchMedia('(min-width: 768px)')
    const sync = () => setIsDesktop(mq.matches)
    sync()
    mq.addEventListener('change', sync)
    return () => mq.removeEventListener('change', sync)
  }, [])

  const grouped = useMemo(() => {
    const q = query.trim().toLowerCase()
    return groups
      .map((g) => ({
        ...g,
        apps: apps
          .filter(
            (a) =>
              a.group === g.key &&
              (!q || `${a.name} ${a.label} ${a.key}`.toLowerCase().includes(q)),
          )
          .sort((a, b) => Number(b.key === currentKey) - Number(a.key === currentKey)),
      }))
      .filter((g) => g.apps.length > 0)
  }, [apps, currentKey, groups, query])

  const flatApps = useMemo(() => grouped.flatMap((g) => g.apps), [grouped])

  useEffect(() => {
    setActiveIndex(0)
  }, [query, open])

  const clampedIndex = flatApps.length > 0 ? Math.min(activeIndex, flatApps.length - 1) : -1
  const activeApp = clampedIndex >= 0 ? flatApps[clampedIndex] : undefined

  function close() {
    setOpen(false)
    setQuery('')
  }

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        setOpen(next)
        if (!next) setQuery('')
      }}
    >
      <Dialog.Trigger asChild>
        {trigger ?? (
          <button
            type="button"
            data-slot="app-launcher-trigger"
            aria-label="切换应用"
            className={joinClass(
              'inline-flex h-8.5 cursor-pointer items-center gap-2 rounded-lg border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent',
              className,
            )}
          >
            <RiApps2Line className="size-4 text-muted-foreground" aria-hidden="true" />
            <span>应用切换</span>
          </button>
        )}
      </Dialog.Trigger>

      <Dialog.Portal>
        <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-black/45 backdrop-blur-[2px]" />
        <Dialog.Content
          data-slot="app-launcher"
          data-instant-open={isDesktop ? 'true' : undefined}
          aria-describedby={undefined}
          onOpenAutoFocus={(e) => {
            e.preventDefault()
            inputRef.current?.focus({ preventScroll: true })
          }}
          onEscapeKeyDown={(e) => {
            if (isComposingKey(e)) e.preventDefault()
          }}
          className="larry-top-sheet-enter larry-dialog-surface fixed top-0 right-0 left-0 z-50 flex max-h-[calc(100dvh-56px)] flex-col overflow-hidden rounded-b-2xl border-b border-border bg-card pt-[env(safe-area-inset-top)] text-foreground shadow-xl outline-none md:top-[16dvh] md:right-auto md:left-1/2 md:max-h-none md:w-[min(36rem,calc(100%-2rem))] md:-translate-x-1/2 md:animate-none md:rounded-2xl md:border md:pt-0"
        >
          <Dialog.Title className="sr-only">应用切换台</Dialog.Title>
          <div role="status" aria-live="polite" className="sr-only">
            {open ? (flatApps.length === 0 ? emptyText : `${flatApps.length} 个匹配应用`) : ''}
          </div>

          <div className="group flex h-13 shrink-0 items-center gap-1 border-b border-border px-2 transition-colors focus-within:border-b-brand-accent focus-within:bg-accent/25 md:px-4">
            <Dialog.Close asChild>
              <button
                type="button"
                aria-label="返回"
                className="inline-flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-lg text-foreground hover:bg-accent md:hidden"
              >
                <RiArrowLeftLine className="size-5" aria-hidden="true" />
              </button>
            </Dialog.Close>

            <RiSearchLine
              className="hidden size-4 shrink-0 text-muted-foreground transition-colors group-focus-within:text-foreground md:block"
              aria-hidden="true"
            />
            <input
              ref={inputRef}
              data-plain-input=""
              type="text"
              enterKeyHint="go"
              autoComplete="off"
              spellCheck={false}
              value={query}
              aria-activedescendant={activeApp ? `${launcherId}-app-${activeApp.key}` : undefined}
              onChange={(e) => setQuery(e.target.value)}
              onCompositionStart={ime.onCompositionStart}
              onCompositionEnd={ime.onCompositionEnd}
              onKeyDown={(e) => {
                if (ime.isGuardedKey(e)) return
                if (flatApps.length === 0) return
                const cols = isDesktop ? 5 : 3
                if (e.key === 'Enter' && activeApp) {
                  e.preventDefault()
                  onSelectApp?.(activeApp)
                  close()
                } else if (e.key === 'ArrowRight') {
                  e.preventDefault()
                  setActiveIndex((clampedIndex + 1) % flatApps.length)
                } else if (e.key === 'ArrowLeft') {
                  e.preventDefault()
                  setActiveIndex((clampedIndex - 1 + flatApps.length) % flatApps.length)
                } else if (e.key === 'ArrowDown') {
                  e.preventDefault()
                  setActiveIndex(Math.min(flatApps.length - 1, clampedIndex + cols))
                } else if (e.key === 'ArrowUp') {
                  e.preventDefault()
                  setActiveIndex(Math.max(0, clampedIndex - cols))
                } else if (e.key === 'Home') {
                  e.preventDefault()
                  setActiveIndex(0)
                } else if (e.key === 'End') {
                  e.preventDefault()
                  setActiveIndex(flatApps.length - 1)
                }
              }}
              placeholder={searchPlaceholder}
              aria-label={searchPlaceholder}
              className="min-w-0 flex-1 bg-transparent px-1.5 text-[16px] text-foreground outline-none placeholder:text-muted-foreground md:text-sm"
            />
            <kbd className="hidden rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground md:inline-block">
              Esc
            </kbd>
          </div>

          <div className="scrollbar-slim flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto overscroll-contain p-3 md:max-h-[min(26rem,60dvh)]">
            {grouped.length === 0 ? (
              <p className="py-8 text-center text-xs text-muted-foreground">{emptyText}</p>
            ) : (
              grouped.map((group) => (
                <section key={group.key} aria-label={group.title}>
                  <h3 className="px-2 pb-1.5 text-[11px] font-medium text-muted-foreground">
                    {group.title}
                  </h3>
                  <ul className="grid grid-cols-3 gap-1 md:grid-cols-5">
                    {group.apps.map((app) => {
                      const isCurrent = app.key === currentKey
                      const flatIdx = flatApps.findIndex((item) => item.key === app.key)
                      const isActive = flatIdx === clampedIndex
                      return (
                        <li key={app.key}>
                          <button
                            id={`${launcherId}-app-${app.key}`}
                            type="button"
                            aria-current={isCurrent ? 'page' : undefined}
                            onMouseEnter={() => {
                              if (flatIdx >= 0) setActiveIndex(flatIdx)
                            }}
                            onClick={() => {
                              onSelectApp?.(app)
                              close()
                            }}
                            className={joinClass(
                              'group/app flex w-full cursor-pointer flex-col items-center gap-1.5 rounded-xl px-1.5 py-3 text-center transition-colors',
                              isActive
                                ? 'bg-accent/80 ring-2 ring-ring/50'
                                : isCurrent
                                  ? 'bg-muted'
                                  : 'hover:bg-accent/70',
                            )}
                          >
                            <span
                              className={joinClass(
                                'flex size-11 items-center justify-center rounded-xl border border-border bg-background text-foreground transition-transform group-hover/app:scale-[1.04]',
                                isCurrent && 'ring-2 ring-brand-accent ring-offset-2 ring-offset-card',
                              )}
                            >
                              {app.icon}
                            </span>
                            <span className="flex w-full min-w-0 flex-col leading-tight">
                              <span className="truncate text-xs font-medium text-foreground">
                                {app.name}
                              </span>
                              <span className="truncate text-[11px] text-muted-foreground">
                                {app.label}
                              </span>
                            </span>
                          </button>
                        </li>
                      )
                    })}
                  </ul>
                </section>
              ))
            )}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

export interface SearchScopeOption {
  key: string
  label: string
}

/**
 * HeaderSearch & ScopedSearch bar:
 * - Compact inline desktop input with scope chips & "/" shortcut
 * - Mobile opens a clean top-slide search sheet (16px input, no iOS zoom)
 */
export function HeaderSearch({
  value,
  onChange,
  onSubmit,
  scopes,
  activeScope,
  onScopeChange,
  placeholder = '搜索资源、订单或请求 ID…',
  shortcutHint = '/',
  mobileIconOnly = false,
  className,
}: Readonly<{
  value: string
  onChange: (next: string) => void
  onSubmit?: (query: string, scope?: string) => void
  scopes?: readonly SearchScopeOption[]
  activeScope?: string
  onScopeChange?: (scope: string) => void
  placeholder?: string
  shortcutHint?: string
  /** Render a compact 32px icon trigger on `< md` viewports so header tabs never clip. */
  mobileIconOnly?: boolean
  className?: string
}>) {
  const [mobileOpen, setMobileOpen] = useState(false)
  const desktopInputRef = useRef<HTMLInputElement | null>(null)
  const mobileInputRef = useRef<HTMLInputElement | null>(null)
  const desktopIme = useComposingKeyGuard()
  const mobileIme = useComposingKeyGuard()

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (isComposingKey(e) || e.key !== '/' || e.metaKey || e.ctrlKey || e.altKey) return
      const tag = (e.target as HTMLElement | null)?.tagName
      if (tag === 'INPUT' || tag === 'TEXTAREA' || (e.target as HTMLElement | null)?.isContentEditable) {
        return
      }
      if (window.innerWidth >= 768) {
        e.preventDefault()
        desktopInputRef.current?.focus()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])

  return (
    <div data-slot="header-search" className={joinClass('flex items-center gap-2', className)}>
      {/* Desktop Inline Scoped Search */}
      <div
        data-focus-shell=""
        className="hidden h-8.5 w-full max-w-md items-center gap-1.5 rounded-lg border border-border bg-card px-2.5 transition-[border-color,box-shadow] focus-within:border-ring focus-within:ring-2 focus-within:ring-ring/20 md:flex"
      >
        <RiSearchLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        {scopes && scopes.length > 0 && (
          <div className="flex shrink-0 items-center gap-0.5 border-r border-border pr-1.5">
            {scopes.map((sc) => {
              const active = sc.key === activeScope
              return (
                <button
                  key={sc.key}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onScopeChange?.(sc.key)}
                  className={joinClass(
                    'h-5.5 cursor-pointer rounded border border-transparent px-1.5 text-[11px] font-medium transition-colors',
                    active
                      ? 'bg-brand-accent-bg text-brand-accent-text'
                      : 'text-muted-foreground hover:text-foreground',
                  )}
                >
                  {sc.label}
                </button>
              )
            })}
          </div>
        )}
        <input
          ref={desktopInputRef}
          data-plain-input=""
          type="text"
          value={value}
          onChange={(e) => onChange(e.target.value)}
          onCompositionStart={desktopIme.onCompositionStart}
          onCompositionEnd={desktopIme.onCompositionEnd}
          onKeyDown={(e) => {
            if (desktopIme.isGuardedKey(e)) return
            if (e.key === 'Enter') {
              e.preventDefault()
              onSubmit?.(value, activeScope)
            } else if (e.key === 'Escape') {
              onChange('')
              desktopInputRef.current?.blur()
            }
          }}
          placeholder={placeholder}
          aria-label={placeholder}
          className="h-full min-w-0 flex-1 bg-transparent text-xs text-foreground outline-none placeholder:text-muted-foreground"
        />
        {value ? (
          <button
            type="button"
            aria-label="清空搜索"
            onClick={() => onChange('')}
            className="touch-target-44 inline-flex size-6 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
          >
            <RiCloseLine className="size-3.5" aria-hidden="true" />
          </button>
        ) : (
          <kbd className="rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
            {shortcutHint}
          </kbd>
        )}
      </div>

      {/* Mobile Top-Slide Search Sheet */}
      <Dialog.Root open={mobileOpen} onOpenChange={setMobileOpen}>
        <Dialog.Trigger asChild>
          {mobileIconOnly ? (
            <button
              type="button"
              aria-label={placeholder}
              className={joinClass(
                'relative inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-lg border text-muted-foreground transition-colors md:hidden',
                value
                  ? 'border-primary-border bg-primary-soft text-primary-ink'
                  : 'border-border bg-card hover:border-primary-border hover:text-foreground',
              )}
            >
              <RiSearchLine className="size-3.5 shrink-0" aria-hidden="true" />
              {value && (
                <span
                  aria-hidden="true"
                  className="absolute top-1 right-1 size-1.5 rounded-full bg-primary"
                />
              )}
            </button>
          ) : (
            <button
              type="button"
              aria-label={placeholder}
              className="inline-flex h-8.5 w-full cursor-pointer items-center gap-2 rounded-lg border border-border bg-card px-2.5 text-xs text-muted-foreground md:hidden"
            >
              <RiSearchLine className="size-4 shrink-0" aria-hidden="true" />
              <span className="truncate">{value || placeholder}</span>
            </button>
          )}
        </Dialog.Trigger>
        <Dialog.Portal>
          <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-black/45 md:hidden" />
          <Dialog.Content
            aria-describedby={undefined}
            onOpenAutoFocus={(e) => {
              e.preventDefault()
              mobileInputRef.current?.focus({ preventScroll: true })
            }}
            onEscapeKeyDown={(e) => {
              if (isComposingKey(e)) e.preventDefault()
            }}
            className="larry-top-sheet-enter fixed top-0 right-0 left-0 z-50 flex flex-col gap-2.5 overscroll-contain rounded-b-2xl border-b border-border bg-card px-3 pt-[max(0.75rem,env(safe-area-inset-top))] pb-3.5 shadow-xl outline-none md:hidden"
          >
            <Dialog.Title className="sr-only">搜索</Dialog.Title>
            <div className="flex items-center gap-1.5">
              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label="关闭搜索"
                  className="inline-flex size-10 shrink-0 cursor-pointer items-center justify-center rounded-lg text-foreground hover:bg-accent"
                >
                  <RiArrowLeftLine className="size-5" aria-hidden="true" />
                </button>
              </Dialog.Close>
              <div className="relative flex min-w-0 flex-1 items-center">
                <input
                  ref={mobileInputRef}
                  type="search"
                  value={value}
                  onChange={(e) => onChange(e.target.value)}
                  onCompositionStart={mobileIme.onCompositionStart}
                  onCompositionEnd={mobileIme.onCompositionEnd}
                  onKeyDown={(e) => {
                    if (mobileIme.isGuardedKey(e)) return
                    if (e.key === 'Enter') {
                      e.preventDefault()
                      onSubmit?.(value, activeScope)
                      setMobileOpen(false)
                    }
                  }}
                  placeholder={placeholder}
                  aria-label={placeholder}
                  className={joinClass(
                    'h-10 min-w-0 flex-1 rounded-lg border border-border bg-background pl-3 text-[16px] text-foreground outline-none focus-visible:border-brand-accent focus-visible:ring-2 focus-visible:ring-ring/25',
                    value ? 'pr-9' : 'pr-3',
                  )}
                />
                {value && (
                  <button
                    type="button"
                    aria-label="清空搜索"
                    onClick={() => {
                      onChange('')
                      mobileInputRef.current?.focus()
                    }}
                    className="touch-target-44 absolute right-2 inline-flex size-6 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
                  >
                    <RiCloseLine className="size-4" aria-hidden="true" />
                  </button>
                )}
              </div>
            </div>
            {scopes && scopes.length > 0 && (
              <div className="flex flex-wrap gap-1.5 pl-1">
                {scopes.map((sc) => {
                  const active = sc.key === activeScope
                  return (
                    <button
                      key={sc.key}
                      type="button"
                      aria-pressed={active}
                      onClick={() => onScopeChange?.(sc.key)}
                      className={joinClass(
                        'h-7 cursor-pointer rounded-full border px-2.5 text-xs font-medium',
                        active
                          ? 'border-brand-accent/45 bg-brand-accent-bg text-brand-accent-text'
                          : 'border-border bg-card text-muted-foreground',
                      )}
                    >
                      {sc.label}
                    </button>
                  )
                })}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  )
}
