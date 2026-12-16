// @larry-ui-source: components/console/search-input-bar.tsx
import {
  RiArrowDownSLine,
  RiCheckLine,
  RiCloseLine,
  RiEqualizerLine,
  RiExpandDiagonalLine,
  RiSearchLine,
} from '@remixicon/react'
import { Popover, Tooltip } from 'radix-ui'
import { useCallback, useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import { isComposingKey, useComposingKeyGuard } from '../hooks/use-composed-input'
import { NON_INPUT_POPOVER_FOCUS_PROPS, useRovingFocus } from '../hooks/use-focus-recovery'
import { HIDDEN_SCROLLBAR, useScrollFade } from '../hooks/use-scroll-fade'
import {
  buildFilterToken,
  commitTrailingQualifier,
  createSearchState,
  DEFAULT_SEARCH_SCOPE,
  formatSearchSummary,
  getQualifierCompletion,
  hasActiveSearchQuery,
  matchScopeAlias,
  resolveSearchWidthStyle,
  sameFilterToken,
  toggleFilterToken,
  type SearchControlSize,
  type SearchControlWidth,
  type SearchFilterToken,
  type SearchQualifierDef,
  type SearchQueryState,
  type SearchQuickBadge,
  type SearchScopeDef,
} from './search-model'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export type SearchTriggerSurface = 'card' | 'track'
export type SearchTriggerSize = SearchControlSize
export type SearchTriggerMode = 'auto' | 'bar' | 'icon'

const TRIGGER_SIZE_TOKENS: Record<
  SearchTriggerSize,
  { h: string; iconBox: string; icon: string; text: string }
> = {
  sm: { h: 'h-8', iconBox: 'size-8', icon: 'size-3.5', text: 'text-xs' },
  md: { h: 'h-9', iconBox: 'size-9', icon: 'size-4', text: 'text-[13px]' },
  lg: { h: 'h-10', iconBox: 'size-10', icon: 'size-4', text: 'text-sm' },
}

const COLLAPSE_HIDE_TEXT: Record<'sm' | 'md' | 'lg', { text: string; kbd: string; pad: string }> = {
  sm: { text: 'hidden sm:inline', kbd: 'hidden sm:inline-flex', pad: 'px-2 sm:px-2.5' },
  md: { text: 'hidden md:inline', kbd: 'hidden md:inline-flex', pad: 'px-2 md:px-2.5' },
  lg: { text: 'hidden lg:inline', kbd: 'hidden lg:inline-flex', pad: 'px-2 lg:px-2.5' },
}

export interface SearchTriggerProps {
  onOpen: () => void
  /** Optional current SearchQueryState echoed inside the trigger capsule when active. */
  activeQuery?: SearchQueryState
  /** Optional clear callback rendered as a sibling icon button beside the trigger. */
  onClear?: () => void
  scopes?: readonly SearchScopeDef[]
  defaultScope?: string
  placeholder?: string
  shortcutHint?: string
  /** Visual surface aligned with card controls or track-family neighbors (AdaptiveTabSwitch / AutoRefreshCountdown). */
  surface?: SearchTriggerSurface
  /** Height tier (`sm` = 32px, `md` = 36px, `lg` = 40px). */
  size?: SearchTriggerSize
  /**
   * Display mode:
   * - `'icon'`: pure single search icon button (with active indicator dot when query is active)
   * - `'bar'`: always full search capsule bar
   * - `'auto'` (default): adapts across viewports — icon-only below `collapseBelow`, full bar above
   */
  mode?: SearchTriggerMode
  /** Viewport breakpoint below which `mode="auto"` collapses to icon-only (default `'sm'`). */
  collapseBelow?: 'sm' | 'md' | 'lg'
  /** Custom preset or exact CSS width for bar mode (`'sm' | 'md' | 'lg' | 'full' | number | string`). */
  width?: SearchControlWidth
  /** Deprecated alias kept for backward compatibility (maps to `mode="bar"` when `false`). */
  compactOnMobile?: boolean
  disabled?: boolean
  className?: string
}

/**
 * Responsive search trigger supporting pure icon-only mode, custom width presets,
 * three coordinated height tiers, and active query summary echo.
 */
export function SearchTrigger({
  onOpen,
  activeQuery,
  onClear,
  scopes,
  defaultScope = DEFAULT_SEARCH_SCOPE,
  placeholder = '搜索…',
  shortcutHint = '⌘K',
  surface = 'card',
  size = 'sm',
  mode,
  collapseBelow = 'sm',
  width,
  compactOnMobile = true,
  disabled = false,
  className,
}: Readonly<SearchTriggerProps>) {
  const resolvedMode: SearchTriggerMode = mode ?? (compactOnMobile ? 'auto' : 'bar')
  const isActive = Boolean(activeQuery && hasActiveSearchQuery(activeQuery, defaultScope))
  const filterCount = activeQuery
    ? activeQuery.tokens.length + (activeQuery.scope && activeQuery.scope !== defaultScope ? 1 : 0)
    : 0
  const summary = useMemo(
    () => (activeQuery && isActive ? formatSearchSummary(activeQuery, scopes, defaultScope) : ''),
    [activeQuery, isActive, scopes, defaultScope],
  )

  const sz = TRIGGER_SIZE_TOKENS[size]
  const widthSpec = resolvedMode === 'icon' ? {} : resolveSearchWidthStyle(width)

  const surfaceCls =
    surface === 'track'
      ? 'rounded-[10px] border border-transparent bg-secondary text-muted-foreground hover:bg-secondary/80 hover:text-foreground'
      : 'rounded-[var(--r-control,8px)] border border-border-control bg-input-surface text-muted-foreground shadow-2xs hover:border-[var(--dl-input-hover-border,var(--border-control))] hover:bg-card hover:text-foreground'

  if (resolvedMode === 'icon') {
    return (
      <button
        type="button"
        data-slot="search-trigger"
        data-mode="icon"
        data-surface={surface}
        data-size={size}
        data-active={isActive ? 'true' : 'false'}
        disabled={disabled}
        onClick={onOpen}
        aria-label={isActive ? `${placeholder}（当前：${summary}）` : `${placeholder}（${shortcutHint}）`}
        className={joinClass(
          'touch-target-44 relative inline-flex shrink-0 cursor-pointer items-center justify-center transition-[color,background-color,border-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] enabled:active:scale-[var(--dl-press-scale,0.97)] motion-reduce:active:scale-100 outline-none disabled:cursor-not-allowed disabled:opacity-45',
          sz.iconBox,
          surfaceCls,
          isActive && 'border-brand-accent/45 text-brand-accent',
          className,
        )}
      >
        <RiSearchLine className={sz.icon} aria-hidden="true" />
        {isActive && (
          <span
            aria-hidden="true"
            className="absolute top-1.5 right-1.5 size-1.5 rounded-full bg-brand-accent ring-2 ring-card"
          />
        )}
      </button>
    )
  }

  const collapseCls = resolvedMode === 'auto' ? COLLAPSE_HIDE_TEXT[collapseBelow] : null

  return (
    <div
      data-slot="search-trigger"
      data-mode={resolvedMode}
      data-surface={surface}
      data-size={size}
      data-active={isActive ? 'true' : 'false'}
      style={widthSpec.style}
      className={joinClass(
        'group inline-flex min-w-0 items-center transition-[color,background-color,border-color,box-shadow] duration-150 has-[>button:focus-visible]:ring-2 has-[>button:focus-visible]:ring-ring',
        sz.h,
        surfaceCls,
        widthSpec.className,
        isActive && surface === 'card' && 'border-brand-accent/45',
        className,
      )}
    >
      <button
        type="button"
        disabled={disabled}
        onClick={onOpen}
        aria-label={isActive ? `${placeholder}（当前：${summary}）` : placeholder}
        className={joinClass(
          'inline-flex h-full min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-[inherit] text-left transition-transform duration-150 [-webkit-tap-highlight-color:transparent] enabled:active:scale-[var(--dl-press-scale,0.98)] motion-reduce:active:scale-100 outline-none disabled:cursor-not-allowed disabled:opacity-45',
          sz.text,
          collapseCls ? joinClass('touch-target-44 justify-center sm:justify-start', collapseCls.pad) : 'px-2.5',
        )}
      >
        <RiSearchLine
          className={joinClass(
            sz.icon,
            'shrink-0 transition-colors duration-150',
            isActive ? 'text-brand-accent' : 'text-muted-foreground group-hover:text-foreground',
          )}
          aria-hidden="true"
        />
        <span
          className={joinClass(
            'min-w-0 flex-1 truncate',
            collapseCls?.text,
            isActive ? 'font-medium text-foreground' : 'text-muted-foreground',
          )}
        >
          {isActive ? summary : placeholder}
        </span>
        {isActive && filterCount > 0 && (
          <span
            className={joinClass(
              'h-4.5 min-w-4.5 shrink-0 items-center justify-center rounded-full bg-brand-accent-bg px-1 font-mono text-[10px] font-semibold tabular-nums text-brand-accent-text',
              collapseCls ? collapseCls.kbd : 'inline-flex',
            )}
          >
            {filterCount}
          </span>
        )}
        {!isActive && shortcutHint && (
          <kbd
            className={joinClass(
              'shrink-0 items-center rounded-[5px] border border-border bg-card px-1.5 py-0.5 font-mono text-[10px] leading-none font-medium text-muted-foreground shadow-2xs',
              collapseCls ? collapseCls.kbd : 'hidden md:inline-flex',
            )}
          >
            {shortcutHint}
          </kbd>
        )}
      </button>

      {isActive && onClear && (
        <button
          type="button"
          data-compact-target=""
          disabled={disabled}
          aria-label="清空当前搜索"
          onClick={onClear}
          className="mr-1 inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-[max(4px,calc(var(--r-control,8px)-4px))] text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-45"
        >
          <RiCloseLine className="size-3.5" aria-hidden="true" />
        </button>
      )}
    </div>
  )
}

const INPUT_BAR_SIZE_TOKENS: Record<
  SearchControlSize,
  { shell: string; input: string; icon: string; iconBtn: string }
> = {
  sm: { shell: 'min-h-9 py-0.5 px-2 md:min-h-8', input: 'h-6 md:text-xs', icon: 'size-3.5', iconBtn: 'size-9 md:size-8' },
  md: { shell: 'min-h-10 py-1 px-2.5 md:min-h-9.5', input: 'h-6.5 md:text-xs', icon: 'size-3.5', iconBtn: 'size-10 md:size-9' },
  lg: { shell: 'min-h-11 py-1.5 px-3', input: 'h-7.5 md:text-sm', icon: 'size-4', iconBtn: 'size-10' },
}

export type SearchInputBarVariant = 'lite' | 'composite'

export interface SearchInputBarProps {
  value: SearchQueryState
  onChange: (next: SearchQueryState) => void
  onSubmit?: (state: SearchQueryState) => void
  /**
   * Complexity tier unified with SpotlightSearch:
   * - `'lite'` (default): clean Spotlight Lite inline filter bar (keyword + optional compact scope + active filter summary + seamless escalation into full Spotlight)
   * - `'composite'`: power-user inline bar exposing `key:` autocomplete, filter funnel popover & quick-badge strip
   */
  variant?: SearchInputBarVariant
  /** Optional scopes rendered in a single compact Radix Popover dropdown + Tab-lock support. */
  scopes?: readonly SearchScopeDef[]
  defaultScope?: string
  /** Declared structured qualifiers (e.g. `status:open`, `from:alice`) with live autocomplete & chip commit. */
  qualifiers?: readonly SearchQualifierDef[]
  /** One-click preset filter/scope pills (rendered beneath the bar in `variant="composite"`). */
  quickBadges?: readonly SearchQuickBadge[]
  /** Optional micro-icon renderer for each quick badge. */
  renderBadgeIcon?: (badge: SearchQuickBadge) => ReactNode
  placeholder?: string
  /** Height tier (`sm` | `md` | `lg`). */
  size?: SearchControlSize
  /** Custom preset or exact CSS width (`'sm' | 'md' | 'lg' | 'full' | number | string`). */
  width?: SearchControlWidth
  /** `'bar'` (always expanded) or `'expandable'` (icon button that expands into an inline bar on click). */
  mode?: 'bar' | 'expandable'
  /** Desktop keyboard shortcut to focus this bar (`'/'` by default; pass `false` to disable). */
  shortcut?: '/' | false
  /** Optional debounce window (ms) for free-text commits (default 0 = immediate). */
  debounceMs?: number
  /** Seamless escalation into full SpotlightSearch carrying the live SearchQueryState (also triggered by Cmd/Ctrl+K while focused). */
  onExpandSpotlight?: (state: SearchQueryState) => void
  /** Legacy callback alias to open SpotlightSearch (prefer `onExpandSpotlight`). */
  onOpenSpotlight?: () => void
  spotlightLabel?: string
  spotlightShortcutHint?: string
  disabled?: boolean
  className?: string
}

/**
 * Unified inline search bar (Spotlight Lite by default, or full `composite` mode).
 * Shares SearchQueryState with SpotlightSearch and supports lossless escalation into
 * full Spotlight via the trailing trigger or Cmd/Ctrl+K while focused.
 */
export function SearchInputBar({
  value,
  onChange,
  onSubmit,
  variant = 'lite',
  scopes,
  defaultScope = DEFAULT_SEARCH_SCOPE,
  qualifiers = [],
  quickBadges,
  renderBadgeIcon,
  placeholder,
  size = 'md',
  width = 'full',
  mode = 'bar',
  shortcut = '/',
  debounceMs = 0,
  onExpandSpotlight,
  onOpenSpotlight,
  spotlightLabel = '在完整全局搜索中展开',
  spotlightShortcutHint = '⌘K',
  disabled = false,
  className,
}: Readonly<SearchInputBarProps>) {
  const acListId = useId()
  const [draft, setDraft] = useState(value.text)
  const [expanded, setExpanded] = useState(mode === 'bar')
  const [scopeMenuOpen, setScopeMenuOpen] = useState(false)
  const [filterPickerOpen, setFilterPickerOpen] = useState(false)
  const [completionIdx, setCompletionIdx] = useState(0)
  const [completionDismissed, setCompletionDismissed] = useState(false)
  const [focused, setFocused] = useState(false)
  const containerRef = useRef<HTMLDivElement | null>(null)
  const scopeListRef = useRef<HTMLDivElement | null>(null)
  const inputRef = useRef<HTMLInputElement | null>(null)
  const blurTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const badgesFadeRef = useScrollFade<HTMLDivElement>(undefined, { axis: 'x', fadePx: 18 })
  const onScopeKeyDown = useRovingFocus(scopeListRef, { orientation: 'vertical' })
  const ime = useComposingKeyGuard()
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const valueRef = useRef(value)
  valueRef.current = value
  const onChangeRef = useRef(onChange)
  onChangeRef.current = onChange
  const popoversOpenRef = useRef(false)
  popoversOpenRef.current = scopeMenuOpen || filterPickerOpen

  const sz = INPUT_BAR_SIZE_TOKENS[size]
  const widthSpec = resolveSearchWidthStyle(width)

  useEffect(() => {
    if (mode === 'bar') {
      setExpanded(true)
    } else if (!hasActiveSearchQuery(valueRef.current, defaultScope) && draft.trim().length === 0) {
      setExpanded(false)
    }
  }, [mode, defaultScope])

  useEffect(() => {
    if (!ime.isComposingRef.current && value.text !== draft) {
      setDraft(value.text)
    }
  }, [value.text])

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) clearTimeout(timerRef.current)
      if (blurTimerRef.current !== null) clearTimeout(blurTimerRef.current)
    }
  }, [])

  const isLite = variant === 'lite'
  const canExpandSpotlight = Boolean(onExpandSpotlight || onOpenSpotlight)
  const defaultPlaceholder = isLite ? '搜索当前列表…' : '搜索关键词，或键入 status: 筛选…'
  const effectivePlaceholder = placeholder ?? defaultPlaceholder

  const completion = useMemo(
    () => (!isLite && focused && !completionDismissed ? getQualifierCompletion(draft, qualifiers) : null),
    [isLite, focused, completionDismissed, draft, qualifiers],
  )

  useEffect(() => {
    setCompletionDismissed(false)
  }, [draft])

  useEffect(() => {
    setCompletionIdx(0)
  }, [completion?.qualifierKey, completion?.fragment])

  const flushText = useCallback(
    (nextText: string, immediate = false) => {
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current)
        timerRef.current = null
      }
      const commit = () => {
        if (nextText === valueRef.current.text) return
        onChangeRef.current({ ...valueRef.current, text: nextText })
      }
      if (immediate || debounceMs <= 0) {
        commit()
      } else {
        timerRef.current = setTimeout(() => {
          timerRef.current = null
          commit()
        }, debounceMs)
      }
    },
    [debounceMs],
  )

  useEffect(() => {
    if (shortcut !== '/' || disabled) return
    function onWindowKeyDown(e: KeyboardEvent) {
      if (isComposingKey(e) || e.key !== '/' || e.metaKey || e.ctrlKey || e.altKey) return
      const target = e.target as HTMLElement | null
      const tag = target?.tagName
      if (tag === 'INPUT' || tag === 'TEXTAREA' || target?.isContentEditable) return
      if (window.innerWidth >= 768) {
        e.preventDefault()
        setExpanded(true)
        requestAnimationFrame(() => inputRef.current?.focus())
      }
    }
    window.addEventListener('keydown', onWindowKeyDown)
    return () => window.removeEventListener('keydown', onWindowKeyDown)
  }, [shortcut, disabled])

  const activeScopeObj = useMemo(
    () => scopes?.find((s) => s.key === value.scope) ?? scopes?.[0],
    [scopes, value.scope],
  )

  const resolvedPlaceholder = activeScopeObj?.placeholder ?? effectivePlaceholder
  const hasQuery = hasActiveSearchQuery(value, defaultScope) || draft.trim().length > 0

  const escalateToSpotlight = useCallback(() => {
    if (disabled || !canExpandSpotlight) return
    const nextState: SearchQueryState = { ...valueRef.current, text: draft }
    flushText(draft, true)
    onExpandSpotlight?.(nextState)
    onOpenSpotlight?.()
  }, [disabled, canExpandSpotlight, draft, flushText, onExpandSpotlight, onOpenSpotlight])

  const pickerQualifiers = useMemo(
    () =>
      qualifiers.filter(
        (q) =>
          (q.suggestions && q.suggestions.length > 0) ||
          (q.valueLabels && Object.keys(q.valueLabels).length > 0),
      ),
    [qualifiers],
  )

  const unmatchedTokens = useMemo(() => {
    if (!quickBadges || quickBadges.length === 0) return value.tokens
    return value.tokens.filter(
      (tok) => !quickBadges.some((b) => b.token && sameFilterToken(b.token, tok)),
    )
  }, [quickBadges, value.tokens])

  if (mode === 'expandable' && !expanded && !hasQuery) {
    return (
      <button
        type="button"
        data-slot="search-input-bar"
        data-mode="expandable-icon"
        disabled={disabled}
        aria-label={resolvedPlaceholder}
        onClick={() => {
          setExpanded(true)
          requestAnimationFrame(() => inputRef.current?.focus())
        }}
        className={joinClass(
          'touch-target-44 inline-flex shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-control,8px)] border border-border-control bg-input-surface text-muted-foreground shadow-2xs transition-[color,background-color,border-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] hover:bg-card hover:text-foreground enabled:active:scale-[var(--dl-press-scale,0.97)] motion-reduce:active:scale-100 outline-none disabled:cursor-not-allowed disabled:opacity-45',
          sz.iconBtn,
          className,
        )}
      >
        <RiSearchLine className={sz.icon} aria-hidden="true" />
      </button>
    )
  }

  function applyCompletion(item: NonNullable<typeof completion>['suggestions'][number]) {
    if (!completion || !item.value) return
    const before = draft.slice(0, completion.replaceStart).trimEnd()
    const nextDraft = before ? `${before} ` : ''
    const token = buildFilterToken(item.key, item.value, qualifiers)
    const nextTokens = value.tokens.some((t) => sameFilterToken(t, token))
      ? value.tokens
      : [...value.tokens, token]
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current)
      timerRef.current = null
    }
    setDraft(nextDraft)
    onChange({ ...value, text: nextDraft, tokens: nextTokens })
    inputRef.current?.focus()
  }

  function handleTextChange(raw: string, nativeComposing: boolean) {
    if (!nativeComposing && !ime.isComposingRef.current && qualifiers.length > 0) {
      const committed = commitTrailingQualifier(raw, qualifiers)
      if (committed.token) {
        const nextTokens = value.tokens.some((t) => sameFilterToken(t, committed.token!))
          ? value.tokens
          : [...value.tokens, committed.token]
        setDraft(committed.nextDraft)
        if (timerRef.current !== null) {
          clearTimeout(timerRef.current)
          timerRef.current = null
        }
        onChange({ ...value, text: committed.nextDraft, tokens: nextTokens })
        return
      }
    }
    setDraft(raw)
    if (!nativeComposing && !ime.isComposingRef.current) {
      flushText(raw, false)
    }
  }

  function removeToken(token: SearchFilterToken) {
    onChange({
      ...value,
      tokens: value.tokens.filter((t) => !sameFilterToken(t, token)),
    })
    inputRef.current?.focus()
  }

  function clearAll() {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current)
      timerRef.current = null
    }
    setDraft('')
    onChange(createSearchState({}, defaultScope))
    inputRef.current?.focus()
  }

  function isBadgeActive(badge: SearchQuickBadge): boolean {
    if (badge.token && !value.tokens.some((t) => sameFilterToken(t, badge.token!))) {
      return false
    }
    if (badge.scope && value.scope !== badge.scope) {
      return false
    }
    if (badge.text && value.text.trim().toLowerCase() !== badge.text.trim().toLowerCase()) {
      return false
    }
    return Boolean(badge.token || badge.scope || badge.text)
  }

  function handleBadgeToggle(badge: SearchQuickBadge) {
    let nextTokens = [...value.tokens]
    let nextScope = value.scope
    let nextText = value.text

    if (badge.token) {
      nextTokens = toggleFilterToken(nextTokens, badge.token)
    }
    if (badge.scope) {
      nextScope = value.scope === badge.scope ? defaultScope : badge.scope
    }
    if (badge.text !== undefined) {
      const same = value.text.trim().toLowerCase() === badge.text.trim().toLowerCase()
      nextText = same ? '' : badge.text
      setDraft(nextText)
    }

    onChange({
      ...value,
      text: nextText,
      scope: nextScope,
      tokens: nextTokens,
    })
  }

  const showFilterStrip = Boolean(
    !isLite && ((quickBadges && quickBadges.length > 0) || unmatchedTokens.length > 0),
  )
  const showLiteActiveTokens = isLite && value.tokens.length > 0

  const showAutocomplete = Boolean(completion && completion.suggestions.length > 0)
  const activeAcOptionId =
    showAutocomplete && completion?.suggestions[completionIdx]
      ? `${acListId}-opt-${completion.suggestions[completionIdx].id}`
      : undefined

  return (
    <div
      ref={containerRef}
      data-slot="search-input-bar"
      data-variant={variant}
      data-size={size}
      style={widthSpec.style}
      onFocusCapture={() => {
        if (blurTimerRef.current !== null) {
          clearTimeout(blurTimerRef.current)
          blurTimerRef.current = null
        }
      }}
      onBlurCapture={(e) => {
        const nextTarget = e.relatedTarget as Node | null
        if (nextTarget && containerRef.current?.contains(nextTarget)) return
        if (blurTimerRef.current !== null) clearTimeout(blurTimerRef.current)
        blurTimerRef.current = setTimeout(() => {
          blurTimerRef.current = null
          const activeEl = document.activeElement
          if (activeEl && containerRef.current?.contains(activeEl)) return
          if (popoversOpenRef.current) return
          setFocused(false)
          if (mode === 'expandable' && !hasActiveSearchQuery(valueRef.current, defaultScope)) {
            setExpanded(false)
          }
        }, 140)
      }}
      className={joinClass('relative flex min-w-0 flex-col gap-2', widthSpec.className, className)}
    >
      <div
        data-focus-shell=""
        className={joinClass(
          '@container flex w-full min-w-0 items-center gap-1.5 rounded-[var(--r-input,8px)] border border-border-control bg-input-surface shadow-2xs transition-[border-color,box-shadow]',
          sz.shell,
          disabled && 'opacity-50',
        )}
      >
        <RiSearchLine
          className={joinClass(
            sz.icon,
            'shrink-0 transition-colors',
            focused ? 'text-brand-accent' : 'text-muted-foreground',
          )}
          aria-hidden="true"
        />

        <input
          ref={inputRef}
          data-plain-input=""
          type="text"
          role={!isLite && qualifiers.length > 0 ? 'combobox' : undefined}
          aria-expanded={!isLite && qualifiers.length > 0 ? showAutocomplete : undefined}
          aria-controls={!isLite && qualifiers.length > 0 && showAutocomplete ? acListId : undefined}
          aria-activedescendant={activeAcOptionId}
          aria-autocomplete={!isLite && qualifiers.length > 0 ? 'list' : undefined}
          enterKeyHint="search"
          autoComplete="off"
          spellCheck={false}
          disabled={disabled}
          value={draft}
          onFocus={() => setFocused(true)}
          onChange={(e) => {
            const nativeComposing =
              (e.nativeEvent as InputEvent | undefined)?.isComposing ?? false
            handleTextChange(e.target.value, nativeComposing)
          }}
          onCompositionStart={ime.onCompositionStart}
          onCompositionEnd={(e) => {
            ime.onCompositionEnd()
            handleTextChange(e.currentTarget.value, false)
          }}
          onKeyDown={(e) => {
            if (ime.isGuardedKey(e)) return

            if (
              canExpandSpotlight &&
              ((e.metaKey || e.ctrlKey) &&
                (e.key.toLowerCase() === 'k' || (e.shiftKey && e.key === 'Enter')))
            ) {
              e.preventDefault()
              e.stopPropagation()
              escalateToSpotlight()
              return
            }

            if (completion && completion.suggestions.length > 0) {
              if (e.key === 'ArrowDown') {
                e.preventDefault()
                setCompletionIdx((prev) => (prev + 1) % completion.suggestions.length)
                return
              }
              if (e.key === 'ArrowUp') {
                e.preventDefault()
                setCompletionIdx(
                  (prev) => (prev - 1 + completion.suggestions.length) % completion.suggestions.length,
                )
                return
              }
              if (e.key === 'Enter' || e.key === 'Tab') {
                e.preventDefault()
                const picked = completion.suggestions[completionIdx] ?? completion.suggestions[0]
                if (picked) applyCompletion(picked)
                return
              }
              if (e.key === 'Escape') {
                e.preventDefault()
                setCompletionDismissed(true)
                return
              }
            }

            if (e.key === 'Tab' && scopes && scopes.length > 0 && draft.trim()) {
              const matched = matchScopeAlias(draft, scopes)
              if (matched) {
                e.preventDefault()
                setDraft('')
                onChange({ ...value, scope: matched.key, text: '' })
                return
              }
            }

            if (
              e.key === 'Backspace' &&
              inputRef.current &&
              inputRef.current.selectionStart === 0 &&
              inputRef.current.selectionEnd === 0
            ) {
              if (value.tokens.length > 0) {
                e.preventDefault()
                onChange({ ...value, tokens: value.tokens.slice(0, -1) })
                return
              }
              if (value.scope !== defaultScope) {
                e.preventDefault()
                onChange({ ...value, scope: defaultScope })
                return
              }
            }

            if (e.key === 'Enter') {
              e.preventDefault()
              const nextState = { ...value, text: draft }
              flushText(draft, true)
              onSubmit?.(nextState)
            } else if (e.key === 'Escape') {
              if (draft) {
                setDraft('')
                flushText('', true)
              } else {
                inputRef.current?.blur()
                if (mode === 'expandable' && !hasQuery) setExpanded(false)
              }
            }
          }}
          placeholder={resolvedPlaceholder}
          aria-label={resolvedPlaceholder}
          className={joinClass(
            'min-w-0 flex-1 bg-transparent text-base text-ellipsis text-foreground outline-none placeholder:text-muted-foreground',
            sz.input,
          )}
        />

        <div className="ml-auto flex shrink-0 items-center gap-1">
          {hasQuery && (
            <button
              type="button"
              data-compact-target=""
              disabled={disabled}
              aria-label="清空全部条件"
              onClick={clearAll}
              className="inline-flex size-6 cursor-pointer items-center justify-center rounded-[max(4px,calc(var(--r-input,8px)-4px))] text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed"
            >
              <RiCloseLine className="size-3.5" aria-hidden="true" />
            </button>
          )}

          {!isLite && pickerQualifiers.length > 0 && (
            <Popover.Root open={filterPickerOpen} onOpenChange={setFilterPickerOpen}>
              <Popover.Trigger asChild>
                <button
                  type="button"
                  data-compact-target=""
                  disabled={disabled}
                  data-slot="search-filter-trigger"
                  aria-label="添加结构化筛选"
                  className={joinClass(
                    'inline-flex size-6 cursor-pointer items-center justify-center rounded-[max(4px,calc(var(--r-input,8px)-4px))] border transition-colors disabled:cursor-not-allowed',
                    value.tokens.length > 0
                      ? 'border-brand-accent/35 bg-brand-accent-bg text-brand-accent-text'
                      : 'border-transparent text-muted-foreground hover:border-border hover:bg-secondary/70 hover:text-foreground',
                  )}
                >
                  <RiEqualizerLine className="size-3.5" aria-hidden="true" />
                </button>
              </Popover.Trigger>
              <Popover.Portal>
                <Popover.Content
                  {...NON_INPUT_POPOVER_FOCUS_PROPS}
                  align="end"
                  sideOffset={6}
                  className="console-popover-surface z-50 w-56 origin-[var(--radix-popover-content-transform-origin)] rounded-[var(--r-popover,10px)] border border-border bg-popover p-1.5 text-popover-foreground shadow-lg outline-none"
                >
                  <div className="max-h-64 space-y-2 overflow-y-auto overscroll-contain">
                    {pickerQualifiers.map((q) => {
                      const opts =
                        q.suggestions && q.suggestions.length > 0
                          ? q.suggestions
                          : Object.entries(q.valueLabels ?? {})
                              .filter(([, lbl]) => lbl !== undefined)
                              .map(([val, lbl]) => ({ value: val, label: lbl }))
                      return (
                        <div key={q.key} className="space-y-0.5">
                          <div className="px-2 py-0.5 text-[10.5px] font-medium text-muted-foreground">
                            {q.label} <span className="font-mono">{q.key}:</span>
                          </div>
                          {opts.map((opt) => {
                            const tok = buildFilterToken(q.key, opt.value, qualifiers)
                            const active = value.tokens.some((t) => sameFilterToken(t, tok))
                            return (
                              <button
                                key={`${q.key}:${opt.value}`}
                                type="button"
                                onClick={() => {
                                  onChange({
                                    ...value,
                                    tokens: toggleFilterToken(value.tokens, tok),
                                  })
                                  setFilterPickerOpen(false)
                                  inputRef.current?.focus()
                                }}
                                className={joinClass(
                                  'flex w-full cursor-pointer items-center justify-between gap-2 rounded-md px-2 py-1 text-left text-xs transition-colors',
                                  active
                                    ? 'bg-accent font-medium text-accent-foreground'
                                    : 'text-foreground hover:bg-accent/70',
                                )}
                              >
                                <span>{opt.label ?? opt.value}</span>
                                <span className="flex items-center gap-1">
                                  <span className="font-mono text-[10.5px] text-muted-foreground">
                                    {opt.value}
                                  </span>
                                  {active && (
                                    <RiCheckLine className="size-3.5 text-brand-accent" aria-hidden="true" />
                                  )}
                                </span>
                              </button>
                            )
                          })}
                        </div>
                      )
                    })}
                  </div>
                </Popover.Content>
              </Popover.Portal>
            </Popover.Root>
          )}

          {showLiteActiveTokens && (
            <Popover.Root open={filterPickerOpen} onOpenChange={setFilterPickerOpen}>
              <Popover.Trigger asChild>
                <button
                  type="button"
                  data-compact-target=""
                  disabled={disabled}
                  data-slot="search-lite-tokens-trigger"
                  aria-label={`已激活 ${value.tokens.length} 项筛选条件`}
                  className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[max(4px,calc(var(--r-input,8px)-4px))] bg-brand-accent-bg px-1.5 font-mono text-[11px] font-medium tabular-nums text-brand-accent-text transition-colors hover:bg-brand-accent-bg/80 disabled:cursor-not-allowed"
                >
                  <RiEqualizerLine className="size-3" aria-hidden="true" />
                  <span>{value.tokens.length}</span>
                </button>
              </Popover.Trigger>
              <Popover.Portal>
                <Popover.Content
                  {...NON_INPUT_POPOVER_FOCUS_PROPS}
                  align="end"
                  sideOffset={6}
                  className="console-popover-surface z-50 w-56 origin-[var(--radix-popover-content-transform-origin)] rounded-[var(--r-popover,10px)] border border-border bg-popover p-2 text-popover-foreground shadow-lg outline-none"
                >
                  <div className="mb-1.5 flex items-center justify-between px-1 text-[11px] font-medium text-muted-foreground">
                    <span>当前筛选条件</span>
                    <button
                      type="button"
                      data-compact-target=""
                      onClick={() => {
                        onChange({ ...value, tokens: [] })
                        setFilterPickerOpen(false)
                      }}
                      className="cursor-pointer text-[11px] text-muted-foreground hover:text-destructive"
                    >
                      清空
                    </button>
                  </div>
                  <div className="flex max-h-60 flex-wrap gap-1.5 overflow-y-auto overscroll-contain">
                    {value.tokens.map((tok) => (
                      <span
                        key={`${tok.key}:${tok.value}`}
                        data-slot="search-token-chip"
                        className="inline-flex h-6 items-center gap-1 rounded-full bg-secondary pr-1 pl-2 text-[11px] text-foreground"
                      >
                        <span className="text-muted-foreground">{tok.label}</span>
                        <span className="font-medium">{tok.displayValue ?? tok.value}</span>
                        <button
                          type="button"
                          data-compact-target=""
                          aria-label={`移除筛选 ${tok.label}:${tok.displayValue ?? tok.value}`}
                          onClick={() => removeToken(tok)}
                          className="inline-flex size-5 cursor-pointer items-center justify-center rounded-full text-muted-foreground hover:bg-card hover:text-foreground"
                        >
                          <RiCloseLine className="size-3" aria-hidden="true" />
                        </button>
                      </span>
                    ))}
                  </div>
                </Popover.Content>
              </Popover.Portal>
            </Popover.Root>
          )}

          {scopes && scopes.length > 1 && (
            <Popover.Root open={scopeMenuOpen} onOpenChange={setScopeMenuOpen}>
              <Popover.Trigger asChild>
                <button
                  type="button"
                  data-compact-target=""
                  disabled={disabled}
                  data-slot="search-scope-trigger"
                  aria-label={`当前搜索域：${activeScopeObj?.label ?? value.scope}`}
                  className={joinClass(
                    'inline-flex h-6 shrink-0 cursor-pointer items-center gap-0.5 rounded-[max(4px,calc(var(--r-input,8px)-4px))] px-1.5 text-[11px] font-medium transition-colors disabled:cursor-not-allowed',
                    value.scope !== defaultScope
                      ? 'bg-brand-accent-bg text-brand-accent-text'
                      : isLite
                        ? 'text-muted-foreground hover:bg-secondary/80 hover:text-foreground'
                        : 'border border-border bg-secondary/70 text-foreground hover:bg-secondary',
                  )}
                >
                  <span className="max-w-[76px] truncate">{activeScopeObj?.label ?? value.scope}</span>
                  <RiArrowDownSLine
                    className={joinClass(
                      'size-3 shrink-0 transition-transform duration-150 motion-reduce:transition-none',
                      scopeMenuOpen && 'rotate-180',
                    )}
                    aria-hidden="true"
                  />
                </button>
              </Popover.Trigger>
              <Popover.Portal>
                <Popover.Content
                  {...NON_INPUT_POPOVER_FOCUS_PROPS}
                  align="end"
                  sideOffset={6}
                  className="console-popover-surface z-50 min-w-[144px] origin-[var(--radix-popover-content-transform-origin)] rounded-[var(--r-popover,10px)] border border-border bg-popover p-1 text-popover-foreground shadow-lg outline-none"
                >
                  <div
                    ref={scopeListRef}
                    role="listbox"
                    aria-label="切换搜索范围"
                    onKeyDown={onScopeKeyDown}
                    className="max-h-60 overflow-y-auto overscroll-contain"
                  >
                    {scopes.map((sc) => {
                      const selected = sc.key === value.scope
                      return (
                        <button
                          key={sc.key}
                          type="button"
                          role="option"
                          aria-selected={selected}
                          onClick={() => {
                            onChange({ ...value, scope: sc.key })
                            setScopeMenuOpen(false)
                            inputRef.current?.focus()
                          }}
                          className={joinClass(
                            'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[max(4px,calc(var(--r-popover,10px)-4px))] px-2 py-1.5 text-left text-xs transition-colors',
                            selected
                              ? 'bg-accent font-medium text-accent-foreground'
                              : 'text-foreground hover:bg-accent/70',
                          )}
                        >
                          <span>{sc.label}</span>
                          {selected && <RiCheckLine className="size-3.5 text-brand-accent" aria-hidden="true" />}
                        </button>
                      )
                    })}
                  </div>
                </Popover.Content>
              </Popover.Portal>
            </Popover.Root>
          )}

          {!hasQuery && shortcut === '/' && !canExpandSpotlight && (
            <kbd className="hidden rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-[10px] leading-none text-muted-foreground md:inline-flex">
              /
            </kbd>
          )}

          {canExpandSpotlight && (
            <>
              <span aria-hidden="true" className="mx-0.5 h-3.5 w-px shrink-0 bg-border/80" />
              <Tooltip.Provider delayDuration={450} skipDelayDuration={120}>
                <Tooltip.Root>
                  <Tooltip.Trigger asChild>
                    <button
                      type="button"
                      data-compact-target=""
                      disabled={disabled}
                      data-slot="search-expand-spotlight"
                      onClick={escalateToSpotlight}
                      aria-label={spotlightLabel}
                      className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[max(4px,calc(var(--r-input,8px)-4px))] px-1.5 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed"
                    >
                      <RiExpandDiagonalLine className="size-3.5 shrink-0" aria-hidden="true" />
                      {spotlightShortcutHint && (
                        <kbd className="hidden rounded-[4px] border border-border/80 bg-card px-1 py-0.5 font-mono text-[9.5px] leading-none text-muted-foreground @[290px]:inline-flex">
                          {spotlightShortcutHint}
                        </kbd>
                      )}
                    </button>
                  </Tooltip.Trigger>
                  <Tooltip.Portal>
                    <Tooltip.Content
                      side="bottom"
                      sideOffset={6}
                      className="console-popover-surface z-50 max-w-xs origin-[var(--radix-tooltip-content-transform-origin)] break-words [overflow-wrap:anywhere] rounded-md border border-border bg-popover px-2 py-1 text-[11px] text-popover-foreground shadow-md"
                    >
                      {spotlightLabel}
                    </Tooltip.Content>
                  </Tooltip.Portal>
                </Tooltip.Root>
              </Tooltip.Provider>
            </>
          )}
        </div>
      </div>

      {/* Live Qualifier Autocomplete Popover */}
      {showAutocomplete && completion && (
        <div
          data-slot="search-qualifier-autocomplete"
          className="console-popover-surface absolute top-11 left-0 z-40 w-64 rounded-[var(--r-popover,10px)] border border-border bg-popover p-1 text-popover-foreground shadow-lg"
        >
          <div className="px-2 py-1 text-[10.5px] font-medium text-muted-foreground">
            {completion.suggestions[0]?.label}
          </div>
          <div
            id={acListId}
            role="listbox"
            aria-label="筛选条件建议"
            className="max-h-60 overflow-y-auto overscroll-contain"
          >
            {completion.suggestions.map((sug, idx) => (
              <button
                key={sug.id}
                id={`${acListId}-opt-${sug.id}`}
                type="button"
                role="option"
                aria-selected={idx === completionIdx}
                onMouseDown={(e) => {
                  e.preventDefault()
                  applyCompletion(sug)
                }}
                onPointerEnter={(e) => {
                  if (e.pointerType !== 'mouse') return
                  setCompletionIdx(idx)
                }}
                className={joinClass(
                  'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[max(4px,calc(var(--r-popover,10px)-4px))] px-2 py-1.5 text-left text-xs',
                  idx === completionIdx ? 'bg-accent font-medium text-accent-foreground' : 'text-foreground',
                )}
              >
                <span>{sug.displayValue}</span>
                <span className="font-mono text-[10.5px] text-muted-foreground">{sug.insertText}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {showFilterStrip && (
        <div
          ref={badgesFadeRef}
          data-slot="search-quick-badges"
          className={joinClass(
            '-my-1 flex items-center gap-1.5 overflow-x-auto overscroll-x-contain py-1',
            HIDDEN_SCROLLBAR,
          )}
        >
          {quickBadges?.map((badge) => {
            const active = isBadgeActive(badge)
            const icon = renderBadgeIcon?.(badge)
            return (
              <button
                key={badge.id}
                type="button"
                data-compact-target=""
                disabled={disabled}
                aria-pressed={active}
                data-slot="search-quick-badge"
                data-active={active ? 'true' : 'false'}
                onClick={() => handleBadgeToggle(badge)}
                className={joinClass(
                  'inline-flex h-6.5 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-[color,background-color,border-color,transform] duration-150 [-webkit-tap-highlight-color:transparent] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring enabled:active:scale-[var(--dl-press-scale,0.97)] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-45',
                  active
                    ? 'border-brand-accent/45 bg-brand-accent-bg pr-2 text-brand-accent-text'
                    : 'border-border bg-card text-muted-foreground hover:border-border-control hover:bg-accent/60 hover:text-foreground',
                )}
              >
                {icon ? (
                  <span className="shrink-0" aria-hidden="true">
                    {icon}
                  </span>
                ) : active ? (
                  <span aria-hidden="true" className="size-1.5 rounded-full bg-brand-accent" />
                ) : null}
                <span>{badge.label}</span>
                {active && (
                  <RiCloseLine className="size-3 shrink-0" aria-hidden="true" />
                )}
              </button>
            )
          })}

          {quickBadges && quickBadges.length > 0 && unmatchedTokens.length > 0 && (
            <span aria-hidden="true" className="mx-0.5 h-3.5 w-px shrink-0 bg-border" />
          )}

          {unmatchedTokens.map((tok) => (
            <span
              key={`${tok.key}:${tok.value}`}
              data-slot="search-token-chip"
              className="larry-chip-in inline-flex h-6.5 shrink-0 items-center gap-1 rounded-full border border-brand-accent/40 bg-brand-accent-bg/85 pr-1 pl-2.5 text-[11.5px] whitespace-nowrap text-brand-accent-text"
            >
              <span className="text-muted-foreground">{tok.label}</span>
              <span className="font-medium">{tok.displayValue ?? tok.value}</span>
              <button
                type="button"
                data-compact-target=""
                disabled={disabled}
                aria-label={`移除筛选 ${tok.label}:${tok.displayValue ?? tok.value}`}
                onClick={() => removeToken(tok)}
                className="inline-flex size-5 cursor-pointer items-center justify-center rounded-full hover:bg-brand-accent/15 disabled:cursor-not-allowed"
              >
                <RiCloseLine className="size-3" aria-hidden="true" />
              </button>
            </span>
          ))}
        </div>
      )}
    </div>
  )
}
