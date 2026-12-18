// @larry-ui-source: components/console/error-state.tsx
import {
  RiCheckLine,
  RiFileCopyLine,
  RiHome4Line,
  RiRefreshLine,
} from '@remixicon/react'
import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { skipActiveViewTransition } from '../motions/view-transition'
import {
  parseFriendlyError,
  type ErrorStateKind,
  type ErrorStateLocale,
} from './error-sanitizer'

const useIsomorphicLayoutEffect = typeof window !== 'undefined' ? useLayoutEffect : useEffect

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export type ErrorStateVariant = 'page' | 'container'

export interface ErrorStateProps {
  /** Explicit error category override; otherwise inferred automatically from `error` / `message`. */
  kind?: ErrorStateKind
  /** Calm headline displayed below the geometric SVG illustration. */
  title?: string
  /** Raw error object or string; always sanitized through `parseFriendlyError` to block SQL/stack leaks. */
  error?: unknown
  /** Alias for `error` (compatible with `{ message }` call sites). Always sanitized. */
  message?: unknown
  /** Optional secondary hint line; hidden by default to keep copy to one crisp friendly line. */
  hint?: string
  /** Show the built-in secondary hint line even when `hint` is not explicitly provided (default `false`). */
  showHint?: boolean
  /** Explicit server correlation reference code (takes precedence over any code parsed from text). */
  refCode?: string | null
  /** Visual density: `'page'` for route-level `RouteError` screens, `'container'` for card/tab areas. */
  variant?: ErrorStateVariant
  /** Enable subtle pure-CSS ambient micro-animations on the SVG & entrance (default `true`; respects `prefers-reduced-motion`). */
  animated?: boolean
  /**
   * Abort any in-flight `document.activeViewTransition` synchronously before paint so full-page
   * route errors are never clipped by a mid-flight stage slide or shadowed by `::view-transition`.
   * Defaults to `true` when `variant === 'page'`, `false` when `variant === 'container'`.
   */
  skipActiveTransition?: boolean
  /** Primary retry handler. */
  onRetry?: () => void
  /** Disables the primary action button and spins the refresh icon while refetching. */
  retrying?: boolean
  /** Custom primary action button label. */
  retryLabel?: string
  /** Optional custom handler for `kind="auth"` re-login (falls back to `onRetry` or `window.location.reload()`). */
  onReauthenticate?: () => void
  /** Show a secondary home navigation action alongside retry. */
  showHomeAction?: boolean
  /** Destination href when `showHomeAction` renders an anchor link (default `'/'`). */
  homeHref?: string
  /** Custom label for the home action. */
  homeLabel?: string
  /** Optional SPA navigation callback for the home action (renders a button instead of `<a href>`). */
  onGoHome?: () => void
  /** Optional extra secondary action slot rendered beside retry / home actions. */
  secondaryAction?: ReactNode
  /** Built-in copy language (`'zh'` default). */
  locale?: ErrorStateLocale
  /** Optional domain-specific unsafe technical regexes merged into the leak guard. */
  extraUnsafePatterns?: readonly RegExp[]
  /** Invoked when the user copies the correlation reference code pill. */
  onCopyRefCode?: (refCode: string) => void
  className?: string
}

export type FriendlyErrorStateProps = ErrorStateProps

const DEFAULT_TITLES: Record<ErrorStateLocale, Record<ErrorStateKind, string>> = {
  zh: {
    service: '服务稍微开了个小差',
    network: '信号好像去兜风了',
    auth: '登录小门票刚好过期啦',
    permission: '这里暂时还没对你开放',
    'not-found': '这页似乎搬家走丢了',
  },
  en: {
    service: 'The server stepped out for a sec',
    network: 'Signal wandered off',
    auth: 'Session pass timed out',
    permission: 'Off-limits for now',
    'not-found': 'This page wandered off',
  },
}

const LABELS: Record<
  ErrorStateLocale,
  {
    retry: string
    retrying: string
    reauth: string
    home: string
    refPrefix: string
    copyRefAria: (code: string) => string
    copiedRefStatus: (code: string) => string
  }
> = {
  zh: {
    retry: '重新加载',
    retrying: '正在重试…',
    reauth: '重新登录',
    home: '返回首页',
    refPrefix: '参考码',
    copyRefAria: (code) => `复制排查参考码 ${code}`,
    copiedRefStatus: (code) => `已复制排查参考码 ${code}`,
  },
  en: {
    retry: 'Reload',
    retrying: 'Retrying...',
    reauth: 'Sign in again',
    home: 'Back to Home',
    refPrefix: 'Ref',
    copyRefAria: (code) => `Copy reference code ${code}`,
    copiedRefStatus: (code) => `Copied reference code ${code}`,
  },
}

function resolveIllustrationAccent(kind: ErrorStateKind): { primary: string; secondary: string } {
  if (kind === 'network') {
    return { primary: 'var(--chart-2)', secondary: 'var(--chart-1)' }
  }
  if (kind === 'auth' || kind === 'permission') {
    return { primary: 'var(--warning)', secondary: 'var(--chart-3)' }
  }
  if (kind === 'not-found') {
    return { primary: 'var(--status-indigo)', secondary: 'var(--brand-accent)' }
  }
  return { primary: 'var(--status-teal)', secondary: 'var(--chart-1)' }
}

const CALIBRATION_XS = [48, 72, 96, 120, 144, 168, 192, 216, 232] as const
const CALIBRATION_YS = [38, 62, 86, 110, 134] as const

/**
 * Calm geometric telemetry SVG illustration powered exclusively by larry-ui semantic tokens.
 * Adapts automatically across Light/Dark modes and all 10 Design Skins with zero hardcoded hex
 * and zero external image or animation-engine dependencies.
 */
export function ErrorStateIllustration({
  kind = 'service',
  compact = false,
  animated = true,
  className,
}: Readonly<{
  kind?: ErrorStateKind
  compact?: boolean
  animated?: boolean
  className?: string
}>) {
  const uid = useId().replace(/[^a-zA-Z0-9-]/g, '')
  const { primary, secondary } = resolveIllustrationAccent(kind)

  return (
    <div
      aria-hidden="true"
      data-slot="error-state-illustration"
      data-kind={kind}
      data-animated={animated ? 'true' : 'false'}
      className={joinClass(
        'relative mx-auto select-none',
        compact ? 'w-44 sm:w-48' : 'w-52 sm:w-60',
        className,
      )}
    >
      <svg
        viewBox="0 0 280 188"
        className="h-auto w-full overflow-visible"
        fill="none"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <defs>
          <radialGradient id={`larry-err-aura-${uid}`} cx="50%" cy="48%" r="48%">
            <stop offset="0%" stopColor={secondary} stopOpacity="0.20" />
            <stop offset="65%" stopColor={primary} stopOpacity="0.06" />
            <stop offset="100%" stopColor={primary} stopOpacity="0" />
          </radialGradient>
          <linearGradient id={`larry-err-card-${uid}`} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor={secondary} stopOpacity="0.11" />
            <stop offset="100%" stopColor={primary} stopOpacity="0.02" />
          </linearGradient>
          <linearGradient id={`larry-err-wave-${uid}`} x1="0%" y1="0%" x2="100%" y2="0%">
            <stop offset="0%" stopColor={primary} stopOpacity="0.35" />
            <stop offset="50%" stopColor={primary} stopOpacity="0.95" />
            <stop offset="100%" stopColor={secondary} stopOpacity="0.50" />
          </linearGradient>
        </defs>

        <g transform="translate(0, 6)">
          <ellipse cx="140" cy="88" rx="112" ry="70" fill={`url(#larry-err-aura-${uid})`} />

          <g className="fill-foreground/15">
            {CALIBRATION_XS.map((x) =>
              CALIBRATION_YS.map((y) => <circle key={`${x}-${y}`} cx={x} cy={y} r="1.15" />),
            )}
          </g>

          <ellipse
            cx="140"
            cy="156"
            rx="72"
            ry="8"
            className={joinClass('fill-foreground/[0.06]', animated && 'larry-err-shadow')}
          />
          <line x1="42" y1="156" x2="238" y2="156" strokeWidth="1.25" className="stroke-border" />

          <g className={animated ? 'larry-err-back-card' : undefined}>
            <rect
              x="74"
              y="44"
              width="132"
              height="84"
              rx="16"
              className="fill-muted/55 stroke-foreground/15"
              strokeWidth="1.5"
              transform="rotate(-3.5 140 86)"
            />
          </g>

          <g className={animated ? 'larry-err-float' : undefined}>
            <rect
              x="72"
              y="50"
              width="136"
              height="86"
              rx="16"
              className="fill-card stroke-foreground/75"
              strokeWidth="1.75"
            />
            <rect
              x="73"
              y="51"
              width="134"
              height="84"
              rx="15"
              fill={`url(#larry-err-card-${uid})`}
            />

            <circle cx="88" cy="64" r="2.3" className="fill-foreground/25" />
            <circle cx="97" cy="64" r="2.3" className="fill-foreground/18" />
            <circle cx="106" cy="64" r="2.3" className="fill-foreground/12" />
            <line x1="73" y1="74" x2="207" y2="74" strokeWidth="1.2" className="stroke-border" />

            {kind === 'network' ? (
              <g>
                <path
                  d="M88 114 C102 114, 106 94, 120 98"
                  stroke={`url(#larry-err-wave-${uid})`}
                  strokeWidth="2.2"
                />
                <path
                  d="M126 100 L152 100"
                  stroke={primary}
                  strokeWidth="2"
                  strokeDasharray="3.5 5"
                  strokeOpacity="0.62"
                  className={animated ? 'larry-err-dash-flow' : undefined}
                />
                <path
                  d="M158 100 C170 100, 174 88, 192 88"
                  stroke={`url(#larry-err-wave-${uid})`}
                  strokeWidth="2.2"
                />
              </g>
            ) : kind === 'not-found' ? (
              <g>
                <rect
                  x="88"
                  y="86"
                  width="104"
                  height="34"
                  rx="8"
                  stroke={primary}
                  strokeWidth="1.5"
                  strokeDasharray="4 4"
                  strokeOpacity="0.45"
                />
                <line x1="104" y1="103" x2="146" y2="103" strokeWidth="2.2" className="stroke-foreground/20" />
                <circle cx="170" cy="103" r="6" stroke={primary} strokeWidth="1.8" />
                <line x1="174.5" y1="107.5" x2="179" y2="112" stroke={primary} strokeWidth="1.8" />
              </g>
            ) : (
              <g>
                <path
                  d="M88 116 C102 116, 108 96, 122 100 C134 103, 142 86, 156 91 C168 95, 176 107, 192 96"
                  stroke={`url(#larry-err-wave-${uid})`}
                  strokeWidth="2.25"
                />
                <line x1="88" y1="124" x2="128" y2="124" strokeWidth="2.2" className="stroke-foreground/15" />
                <line x1="138" y1="124" x2="162" y2="124" strokeWidth="2.2" className="stroke-foreground/10" />
              </g>
            )}
          </g>

          <g className={animated ? 'larry-err-badge' : undefined}>
            <g transform="translate(198, 54)">
              <circle
                cx="0"
                cy="0"
                r="22"
                stroke={secondary}
                strokeWidth="1.2"
                strokeOpacity="0.32"
                strokeDasharray="3 4"
                className={animated ? 'larry-err-orbit' : undefined}
              />
              <circle cx="0" cy="0" r="15.5" className="fill-card stroke-foreground/75" strokeWidth="1.75" />
              <circle cx="0" cy="0" r="12" fill={secondary} fillOpacity="0.14" />
              {kind === 'auth' || kind === 'permission' ? (
                <g stroke={primary} strokeWidth="1.85">
                  <rect x="-5.5" y="-1" width="11" height="8" rx="2.2" />
                  <path d="M-3 -1 V-4 a3 3 0 0 1 6 0 V-1" />
                </g>
              ) : kind === 'network' ? (
                <g stroke={primary} strokeWidth="1.85">
                  <path d="M-6 2 a8.5 8.5 0 0 1 12 0" />
                  <path d="M-3.5 5 a5 5 0 0 1 7 0" />
                  <circle cx="0" cy="7.5" r="1.2" fill={primary} stroke="none" />
                  <path d="M-5 -5 L5 5" strokeWidth="1.6" />
                </g>
              ) : kind === 'not-found' ? (
                <g stroke={primary} strokeWidth="1.85">
                  <circle cx="-1.5" cy="-1.5" r="5" />
                  <path d="M2.2 2.2 L6 6" />
                </g>
              ) : (
                <g stroke={primary} strokeWidth="1.9">
                  <path d="M-5.5 0 a5.5 5.5 0 1 1 1.6 3.9" />
                  <path d="M-6.5 -3.5 V0.5 H-2.5" />
                </g>
              )}
            </g>
          </g>

          <g className={animated ? 'larry-err-pill' : undefined}>
            <g transform="translate(56, 110)">
              <rect
                x="-14"
                y="-9"
                width="28"
                height="18"
                rx="9"
                className="fill-card stroke-foreground/30"
                strokeWidth="1.4"
              />
              <circle
                cx="-4"
                cy="0"
                r="2.2"
                fill={secondary}
                className={animated ? 'larry-err-dot' : undefined}
              />
              <line x1="2" y1="0" x2="8" y2="0" strokeWidth="1.8" className="stroke-foreground/35" />
            </g>
          </g>

          <path
            d="M52 56 v8 M48 60 h8"
            stroke={secondary}
            strokeWidth="1.6"
            strokeOpacity="0.72"
            className={animated ? 'larry-err-twinkle' : undefined}
          />
          <circle
            cx="228"
            cy="114"
            r="3"
            stroke={primary}
            strokeWidth="1.5"
            strokeOpacity="0.55"
            className={animated ? 'larry-err-twinkle larry-err-twinkle-delay-1' : undefined}
          />
          <path
            d="M226 32 l2 4 l4 2 l-4 2 l-2 4 l-2 -4 l-4 -2 l4 -2 z"
            fill={secondary}
            fillOpacity="0.48"
            className={animated ? 'larry-err-twinkle larry-err-twinkle-delay-2' : undefined}
          />
        </g>
      </svg>
    </div>
  )
}

/**
 * Operator-friendly, leak-proof error state for both route-level screens (`variant="page"`)
 * and inline card/tab failures (`variant="container"`).
 *
 * Built-in defense-in-depth sanitization guarantees raw SQL, ORM queries, stack traces, and
 * filesystem paths are never exposed to users while preserving an optional copyable server
 * correlation reference code (`refCode`).
 */
export function ErrorState({
  kind,
  title,
  error,
  message,
  hint,
  showHint = false,
  refCode,
  variant = 'page',
  animated = true,
  skipActiveTransition,
  onRetry,
  retrying = false,
  retryLabel,
  onReauthenticate,
  showHomeAction = false,
  homeHref = '/',
  homeLabel,
  onGoHome,
  secondaryAction,
  locale = 'zh',
  extraUnsafePatterns,
  onCopyRefCode,
  className,
}: Readonly<ErrorStateProps>) {
  const rawInput = error !== undefined ? error : message
  const parsed = parseFriendlyError(rawInput, {
    kind,
    hint,
    refCode,
    locale,
    extraUnsafePatterns,
  })

  const [copiedRef, setCopiedRef] = useState(false)
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const shouldSkipTransition = skipActiveTransition ?? variant === 'page'

  useIsomorphicLayoutEffect(() => {
    if (shouldSkipTransition) {
      skipActiveViewTransition()
    }
  }, [shouldSkipTransition])

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        clearTimeout(copyTimerRef.current)
      }
    }
  }, [])

  const labels = LABELS[locale]
  const effectiveTitle = title ?? DEFAULT_TITLES[locale][parsed.kind]
  const effectiveRetryLabel =
    retryLabel ??
    (parsed.kind === 'auth'
      ? labels.reauth
      : retrying
        ? labels.retrying
        : labels.retry)
  const effectiveHomeLabel = homeLabel ?? labels.home

  const handlePrimaryAction = () => {
    if (retrying) return
    if (parsed.kind === 'auth') {
      if (onReauthenticate) {
        onReauthenticate()
        return
      }
      if (onRetry) {
        onRetry()
        return
      }
      if (typeof window !== 'undefined') {
        window.location.reload()
      }
      return
    }
    onRetry?.()
  }

  const handleCopyRef = async () => {
    if (!parsed.refCode) return
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(parsed.refCode)
      }
      setCopiedRef(true)
      onCopyRefCode?.(parsed.refCode)
      if (copyTimerRef.current !== null) clearTimeout(copyTimerRef.current)
      copyTimerRef.current = setTimeout(() => {
        copyTimerRef.current = null
        setCopiedRef(false)
      }, 1800)
    } catch {
      // Ignore clipboard permission failures in restricted browsing contexts.
    }
  }

  const isContainer = variant === 'container'
  const showPrimary = Boolean(onRetry || onReauthenticate || parsed.kind === 'auth')
  const visibleHint = hint !== undefined ? hint.trim() : showHint ? parsed.hint : ''

  return (
    <div
      data-slot="error-state"
      data-variant={variant}
      data-kind={parsed.kind}
      data-animated={animated ? 'true' : 'false'}
      role="alert"
      className={joinClass(
        'flex w-full flex-col items-center justify-center text-center',
        animated && 'larry-err-enter',
        isContainer
          ? 'min-h-[220px] rounded-[var(--r-panel,12px)] border border-border bg-card/70 px-5 py-7'
          : 'min-h-[320px] flex-1 px-6 py-10',
        className,
      )}
    >
      <div className={joinClass('flex w-full flex-col items-center', isContainer ? 'max-w-sm' : 'max-w-md')}>
        <ErrorStateIllustration kind={parsed.kind} compact={isContainer} animated={animated} />

        <h2
          className={joinClass(
            'font-semibold tracking-tight text-foreground',
            isContainer ? 'mt-2.5 text-sm sm:text-base' : 'mt-3.5 text-base sm:text-lg',
          )}
        >
          {effectiveTitle}
        </h2>

        <p
          data-slot="error-state-message"
          className={joinClass(
            'leading-relaxed text-muted-foreground',
            isContainer ? 'mt-1 text-xs sm:text-[13px]' : 'mt-1.5 text-[13px] sm:text-sm',
          )}
        >
          {parsed.message}
        </p>

        {visibleHint && (
          <p
            data-slot="error-state-hint"
            className="mt-1 max-w-sm text-xs leading-relaxed text-muted-foreground/80"
          >
            {visibleHint}
          </p>
        )}

        {parsed.refCode && (
          <>
            <button
              type="button"
              data-slot="error-state-ref-pill"
              aria-label={labels.copyRefAria(parsed.refCode)}
              onClick={() => void handleCopyRef()}
              className="mt-3.5 inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-border/80 bg-muted/65 px-3 py-1 font-mono text-[11px] tabular-nums text-muted-foreground transition-colors hover:border-border-control hover:bg-muted hover:text-foreground"
            >
              <span>
                {labels.refPrefix} {parsed.refCode}
              </span>
              <span aria-hidden="true" className="larry-icon-swap size-3.5 shrink-0">
                <span className="larry-icon-swap-item" data-active={copiedRef ? 'false' : 'true'}>
                  <RiFileCopyLine className="size-3.5 opacity-75" />
                </span>
                <span className="larry-icon-swap-item" data-active={copiedRef ? 'true' : 'false'}>
                  <RiCheckLine className="size-3.5 text-success" />
                </span>
              </span>
            </button>
            <span role="status" aria-live="polite" className="sr-only">
              {copiedRef ? labels.copiedRefStatus(parsed.refCode) : ''}
            </span>
          </>
        )}

        {(showPrimary || showHomeAction || secondaryAction) && (
          <div
            className={joinClass(
              'flex flex-wrap items-center justify-center gap-2.5',
              isContainer ? 'mt-4' : 'mt-5',
            )}
          >
            {showPrimary && (
              <button
                type="button"
                data-slot="error-state-primary"
                disabled={retrying}
                onClick={handlePrimaryAction}
                className="console-btn-primary inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control,8px)] px-4 text-xs font-medium disabled:cursor-not-allowed disabled:opacity-60"
              >
                <RiRefreshLine
                  className={joinClass('size-3.5', retrying && 'animate-spin motion-reduce:animate-none')}
                  aria-hidden="true"
                />
                <span>{effectiveRetryLabel}</span>
              </button>
            )}

            {showHomeAction &&
              (onGoHome ? (
                <button
                  type="button"
                  data-slot="error-state-home"
                  onClick={onGoHome}
                  className="console-btn-outline inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control,8px)] px-3.5 text-xs font-medium"
                >
                  <RiHome4Line className="size-3.5" aria-hidden="true" />
                  <span>{effectiveHomeLabel}</span>
                </button>
              ) : (
                <a
                  href={homeHref}
                  data-slot="error-state-home"
                  className="console-btn-outline inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control,8px)] px-3.5 text-xs font-medium"
                >
                  <RiHome4Line className="size-3.5" aria-hidden="true" />
                  <span>{effectiveHomeLabel}</span>
                </a>
              ))}

            {secondaryAction}
          </div>
        )}
      </div>
    </div>
  )
}

/** Semantic alias matching `FriendlyErrorState` call sites. */
export const FriendlyErrorState = ErrorState
