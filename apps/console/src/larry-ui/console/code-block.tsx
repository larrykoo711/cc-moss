// @larry-ui-source: components/console/code-block.tsx
import {
  RiCheckLine,
  RiCodeSSlashLine,
  RiFileCopyLine,
  RiTextWrap,
} from '@remixicon/react'
import { createHighlighterCore, type HighlighterCore, type ThemedToken } from 'shiki/core'
import { createJavaScriptRegexEngine } from 'shiki/engine/javascript'
import { useEffect, useMemo, useState, type CSSProperties } from 'react'
import { useCopy } from '../hooks/use-copy'
import {
  CODE_BLOCK_MAX_HIGHLIGHT_BYTES,
  countCodeLines,
  formatCodeLanguageLabel,
  normalizeCodeLanguage,
  shouldHighlightCode,
  type CuratedCodeLanguage,
} from './code-block-model'

export {
  CODE_BLOCK_MAX_HIGHLIGHT_BYTES,
  CURATED_CODE_LANGUAGES,
  countCodeLines,
  formatCodeLanguageLabel,
  getUtf8ByteLength,
  normalizeCodeLanguage,
  shouldHighlightCode,
  type CuratedCodeLanguage,
  type ResolvedCodeLanguage,
} from './code-block-model'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

type LanguageModuleLoader = () => Promise<{ default: unknown }>

/**
 * Curated 32-language lazy loader map.
 * Uses explicit static `import('shiki/langs/<lang>.mjs')` branches so Vite/Rollup
 * emits tiny on-demand language chunks instead of bundling all ~250 Shiki grammars.
 */
const LANG_LOADERS: Readonly<Record<CuratedCodeLanguage, LanguageModuleLoader>> = {
  typescript: () => import('shiki/langs/typescript.mjs'),
  tsx: () => import('shiki/langs/tsx.mjs'),
  javascript: () => import('shiki/langs/javascript.mjs'),
  jsx: () => import('shiki/langs/jsx.mjs'),
  json: () => import('shiki/langs/json.mjs'),
  jsonc: () => import('shiki/langs/jsonc.mjs'),
  yaml: () => import('shiki/langs/yaml.mjs'),
  toml: () => import('shiki/langs/toml.mjs'),
  markdown: () => import('shiki/langs/markdown.mjs'),
  html: () => import('shiki/langs/html.mjs'),
  css: () => import('shiki/langs/css.mjs'),
  scss: () => import('shiki/langs/scss.mjs'),
  bash: () => import('shiki/langs/bash.mjs'),
  shellscript: () => import('shiki/langs/shellscript.mjs'),
  sql: () => import('shiki/langs/sql.mjs'),
  python: () => import('shiki/langs/python.mjs'),
  rust: () => import('shiki/langs/rust.mjs'),
  go: () => import('shiki/langs/go.mjs'),
  java: () => import('shiki/langs/java.mjs'),
  kotlin: () => import('shiki/langs/kotlin.mjs'),
  swift: () => import('shiki/langs/swift.mjs'),
  c: () => import('shiki/langs/c.mjs'),
  cpp: () => import('shiki/langs/cpp.mjs'),
  csharp: () => import('shiki/langs/csharp.mjs'),
  php: () => import('shiki/langs/php.mjs'),
  ruby: () => import('shiki/langs/ruby.mjs'),
  dockerfile: () => import('shiki/langs/dockerfile.mjs'),
  nginx: () => import('shiki/langs/nginx.mjs'),
  graphql: () => import('shiki/langs/graphql.mjs'),
  xml: () => import('shiki/langs/xml.mjs'),
  diff: () => import('shiki/langs/diff.mjs'),
  ini: () => import('shiki/langs/ini.mjs'),
}

const LIGHT_THEME_ID = 'github-light'
const DARK_THEME_ID = 'github-dark-dimmed'

let highlighterPromise: Promise<HighlighterCore> | null = null
const loadedLangs = new Set<string>()
const inflightLangLoads = new Map<string, Promise<void>>()

function getSharedHighlighter(): Promise<HighlighterCore> {
  if (!highlighterPromise) {
    highlighterPromise = Promise.all([
      import('shiki/themes/github-light.mjs'),
      import('shiki/themes/github-dark-dimmed.mjs'),
    ])
      .then(([lightMod, darkMod]) =>
        createHighlighterCore({
          themes: [lightMod.default, darkMod.default],
          langs: [],
          engine: createJavaScriptRegexEngine({ forgiving: true }),
        }),
      )
      .catch((err) => {
        highlighterPromise = null
        throw err
      })
  }
  return highlighterPromise
}

async function ensureLanguageLoaded(
  hl: HighlighterCore,
  lang: CuratedCodeLanguage,
): Promise<void> {
  if (loadedLangs.has(lang)) return
  const existing = inflightLangLoads.get(lang)
  if (existing) return existing

  const task = LANG_LOADERS[lang]()
    .then((mod) => hl.loadLanguage(mod.default as Parameters<HighlighterCore['loadLanguage']>[0]))
    .then(() => {
      loadedLangs.add(lang)
    })
    .finally(() => {
      inflightLangLoads.delete(lang)
    })

  inflightLangLoads.set(lang, task)
  return task
}

function detectDocumentDark(): boolean {
  if (typeof document === 'undefined') return false
  const root = document.documentElement
  return root.dataset.theme === 'dark' || root.classList.contains('dark')
}

function useDocumentDarkMode(): boolean {
  // Always start false for SSR/client hydration parity; sync immediately in useEffect.
  const [isDark, setIsDark] = useState(false)

  useEffect(() => {
    const sync = () => setIsDark(detectDocumentDark())
    sync()
    if (typeof MutationObserver === 'undefined' || typeof document === 'undefined') return
    const observer = new MutationObserver(sync)
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme', 'class'],
    })
    return () => observer.disconnect()
  }, [])

  return isDark
}

function tokenStyleFromShiki(token: ThemedToken): CSSProperties | undefined {
  const style: CSSProperties = {}
  let hasStyle = false
  if (token.color) {
    style.color = token.color
    hasStyle = true
  }
  if (token.fontStyle) {
    if (token.fontStyle & 1) {
      style.fontStyle = 'italic'
      hasStyle = true
    }
    if (token.fontStyle & 2) {
      style.fontWeight = 600
      hasStyle = true
    }
    if (token.fontStyle & 4) {
      style.textDecoration = 'underline'
      hasStyle = true
    }
  }
  return hasStyle ? style : undefined
}

export interface CodeBlockProps {
  code: string
  /** Language identifier or alias (e.g. `'ts'`, `'rust'`, `'sql'`, `'json'`). Auto-detected from `filename` if omitted. */
  language?: string
  /** Optional filename shown in the header bar (also used to infer language when `language` is omitted). */
  filename?: string
  /** Display line number gutter (defaults to `true`, or `false` when `compact` is set). */
  showLineNumbers?: boolean
  /** Display top header bar with language/filename badge, wrap toggle & copy button (default `true`). */
  showHeader?: boolean
  /** Controlled word-wrap state. */
  wrap?: boolean
  /** Initial word-wrap state when uncontrolled (default `false`). */
  defaultWrap?: boolean
  onWrapChange?: (wrapped: boolean) => void
  /** Show one-click copy button in header (default `true`). */
  copyable?: boolean
  /** Optional scroll container max-height (e.g. `220`, `'360px'`, `'50vh'`). */
  maxHeight?: number | string
  /** Byte limit above which syntax highlighting degrades to fast plain text (default `180 KB`). */
  maxHighlightBytes?: number
  /** Compact density for embedded SpotlightPreviewPane and docked Inspector cards. */
  compact?: boolean
  /** Optional localized button/status labels. */
  labels?: Readonly<{
    copy?: string
    copied?: string
    wrap?: string
    largeFileFallback?: string
    lines?: (count: number) => string
  }>
  className?: string
}

/**
 * Pure-JS Shiki lazy-loading syntax highlighter (`shiki/core` + `shiki/engine/javascript`):
 * - Zero WASM: 100% compatible with strict CSP (`script-src 'self'`, no `wasm-unsafe-eval`) & offline SPAs.
 * - Curated 32-language dynamic chunks (never bundles all ~250 grammars).
 * - Pure React JSX token rendering (`codeToTokens`, zero `dangerouslySetInnerHTML`).
 * - Auto-syncs `github-light` / `github-dark-dimmed` with `<html data-theme>` without SSR hydration mismatch.
 * - Built-in line numbers, wrap toggle, one-click copy, and `>180KB` plain-text safety guard.
 */
export function CodeBlock({
  code,
  language,
  filename,
  showLineNumbers,
  showHeader = true,
  wrap,
  defaultWrap = false,
  onWrapChange,
  copyable = true,
  maxHeight,
  maxHighlightBytes = CODE_BLOCK_MAX_HIGHLIGHT_BYTES,
  compact = false,
  labels,
  className,
}: Readonly<CodeBlockProps>) {
  const isDark = useDocumentDarkMode()
  const { copied, copy } = useCopy(code)
  const [internalWrap, setInternalWrap] = useState(defaultWrap)
  const wrapped = wrap !== undefined ? wrap : internalWrap

  const resolvedLang = useMemo(
    () => normalizeCodeLanguage(language, filename),
    [language, filename],
  )
  const langLabel = useMemo(
    () => formatCodeLanguageLabel(resolvedLang, language),
    [resolvedLang, language],
  )
  const lineCount = useMemo(() => countCodeLines(code), [code])
  const withinHighlightBudget = useMemo(
    () => shouldHighlightCode(code, maxHighlightBytes),
    [code, maxHighlightBytes],
  )
  const canHighlight = resolvedLang !== 'text' && withinHighlightBudget
  const themeId = isDark ? DARK_THEME_ID : LIGHT_THEME_ID

  const [tokenState, setTokenState] = useState<{
    key: string
    lines: readonly (readonly ThemedToken[])[]
  } | null>(null)
  const [highlightFailed, setHighlightFailed] = useState(false)

  const renderKey = `${resolvedLang}:${themeId}:${code}`

  useEffect(() => {
    if (!canHighlight) {
      setTokenState(null)
      setHighlightFailed(false)
      return
    }
    let cancelled = false
    setHighlightFailed(false)

    getSharedHighlighter()
      .then(async (hl) => {
        await ensureLanguageLoaded(hl, resolvedLang)
        if (cancelled) return
        const result = hl.codeToTokens(code, {
          lang: resolvedLang,
          theme: themeId,
        })
        if (!cancelled) {
          setTokenState({ key: renderKey, lines: result.tokens })
        }
      })
      .catch(() => {
        if (!cancelled) {
          setTokenState(null)
          setHighlightFailed(true)
        }
      })

    return () => {
      cancelled = true
    }
  }, [canHighlight, code, renderKey, resolvedLang, themeId])

  const activeTokens =
    canHighlight && tokenState && tokenState.key === renderKey ? tokenState.lines : null
  const highlightStatus: 'ready' | 'loading' | 'plain' | 'fallback-large' = !withinHighlightBudget
    ? 'fallback-large'
    : resolvedLang === 'text' || highlightFailed
      ? 'plain'
      : activeTokens
        ? 'ready'
        : 'loading'

  const resolvedShowLines = showLineNumbers ?? !compact
  const rawLines = useMemo(() => {
    const normalized = code.replace(/\r\n/g, '\n')
    const trimmed = normalized.endsWith('\n') ? normalized.slice(0, -1) : normalized
    return trimmed.split('\n')
  }, [code])

  const scrollStyle: CSSProperties | undefined =
    maxHeight !== undefined
      ? { maxHeight: typeof maxHeight === 'number' ? `${maxHeight}px` : maxHeight }
      : undefined

  const uiCopy = labels?.copy ?? '复制'
  const uiCopied = labels?.copied ?? '已复制'
  const uiWrap = labels?.wrap ?? '自动换行'
  const uiLargeFallback = labels?.largeFileFallback ?? '大文件纯文本'
  const uiLines = labels?.lines ?? ((count: number) => `${count} 行`)

  const handleToggleWrap = () => {
    const next = !wrapped
    if (wrap === undefined) setInternalWrap(next)
    onWrapChange?.(next)
  }

  return (
    <div
      data-slot="code-block"
      data-language={resolvedLang}
      data-theme-mode={isDark ? 'dark' : 'light'}
      data-highlight-state={highlightStatus}
      data-wrapped={wrapped ? 'true' : 'false'}
      className={joinClass(
        'overflow-hidden rounded-xl border border-border/75 bg-card text-foreground shadow-2xs',
        className,
      )}
    >
      {showHeader && (
        <div
          data-slot="code-block-header"
          className={joinClass(
            'flex items-center justify-between gap-2 border-b border-border/65 bg-muted/40',
            compact ? 'h-7 px-2.5' : 'h-9 px-3',
          )}
        >
          <div className="flex min-w-0 items-center gap-1.5">
            <RiCodeSSlashLine
              className={joinClass('shrink-0 text-brand-accent', compact ? 'size-3.5' : 'size-4')}
              aria-hidden="true"
            />
            {filename ? (
              <span className="truncate font-mono text-[11px] font-medium text-foreground">
                {filename}
              </span>
            ) : (
              <span className="font-mono text-[11px] font-medium text-muted-foreground">
                {langLabel}
              </span>
            )}
            {filename && (
              <span className="shrink-0 rounded bg-muted px-1.5 py-px font-mono text-[10px] text-muted-foreground">
                {langLabel}
              </span>
            )}
            {highlightStatus === 'fallback-large' && (
              <span
                data-slot="code-block-large-badge"
                className="shrink-0 rounded border border-warning-border bg-warning-bg px-1.5 py-px text-[10px] font-medium text-warning"
              >
                {uiLargeFallback}
              </span>
            )}
          </div>

          <div className="flex shrink-0 items-center gap-1">
            <span className="mr-0.5 font-mono text-[10px] tabular-nums text-muted-foreground">
              {uiLines(lineCount)}
            </span>
            <button
              type="button"
              data-slot="code-block-wrap-toggle"
              aria-label={uiWrap}
              aria-pressed={wrapped}
              onClick={handleToggleWrap}
              className={joinClass(
                'inline-flex cursor-pointer items-center justify-center rounded-md transition-colors disabled:cursor-not-allowed',
                compact ? 'size-5' : 'size-6',
                wrapped
                  ? 'bg-brand-accent-bg text-brand-accent-text'
                  : 'text-muted-foreground hover:bg-accent hover:text-foreground',
              )}
            >
              <RiTextWrap className="size-3.5" aria-hidden="true" />
            </button>
            {copyable && (
              <button
                type="button"
                data-slot="code-block-copy"
                aria-label={copied ? uiCopied : uiCopy}
                onClick={() => void copy()}
                className={joinClass(
                  'inline-flex cursor-pointer items-center gap-1 rounded-md border border-transparent font-medium transition-colors disabled:cursor-not-allowed',
                  compact ? 'h-5 px-1.5 text-[10.5px]' : 'h-6 px-2 text-[11px]',
                  copied
                    ? 'bg-status-teal-bg text-status-teal'
                    : 'text-muted-foreground hover:bg-accent hover:text-foreground',
                )}
              >
                {copied ? (
                  <>
                    <RiCheckLine className="size-3" aria-hidden="true" />
                    <span>{uiCopied}</span>
                  </>
                ) : (
                  <>
                    <RiFileCopyLine className="size-3" aria-hidden="true" />
                    {!compact && <span>{uiCopy}</span>}
                  </>
                )}
              </button>
            )}
          </div>
        </div>
      )}

      <div
        data-slot="code-block-scroller"
        style={scrollStyle}
        className={joinClass(
          'scrollbar-slim overflow-auto overscroll-contain',
          compact ? 'px-2.5 py-2' : 'px-3 py-2.5',
        )}
      >
        <pre
          className={joinClass(
            'm-0 font-mono',
            compact ? 'text-[11px] leading-[1.55]' : 'text-xs leading-[1.6]',
            wrapped ? 'whitespace-pre-wrap break-words' : 'whitespace-pre',
          )}
        >
          <code className="block min-w-full">
            {activeTokens
              ? activeTokens.map((lineTokens, lineIdx) => (
                  <span key={lineIdx} data-slot="code-block-line" className="flex">
                    {resolvedShowLines && (
                      <span
                        aria-hidden="true"
                        className="mr-3 inline-block w-7 shrink-0 select-none text-right font-mono text-[10.5px] tabular-nums text-muted-foreground/55"
                      >
                        {lineIdx + 1}
                      </span>
                    )}
                    <span className="min-w-0 flex-1">
                      {lineTokens.length > 0 ? (
                        lineTokens.map((token, tokIdx) => (
                          <span
                            key={tokIdx}
                            data-slot="code-block-token"
                            style={tokenStyleFromShiki(token)}
                          >
                            {token.content}
                          </span>
                        ))
                      ) : (
                        '\n'
                      )}
                    </span>
                  </span>
                ))
              : rawLines.map((lineText, lineIdx) => (
                  <span key={lineIdx} data-slot="code-block-line" className="flex">
                    {resolvedShowLines && (
                      <span
                        aria-hidden="true"
                        className="mr-3 inline-block w-7 shrink-0 select-none text-right font-mono text-[10.5px] tabular-nums text-muted-foreground/55"
                      >
                        {lineIdx + 1}
                      </span>
                    )}
                    <span className="min-w-0 flex-1 text-foreground/90">
                      {lineText.length > 0 ? lineText : '\n'}
                    </span>
                  </span>
                ))}
          </code>
        </pre>
      </div>
    </div>
  )
}
