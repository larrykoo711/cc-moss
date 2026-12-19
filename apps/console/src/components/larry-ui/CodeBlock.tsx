import { RiCheckLine, RiFileCopyLine } from '@remixicon/react'
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from 'react'
import { copyWithToast } from '../../lib/clipboard'
import {
  formatCodeLanguageLabel,
  inferCodeLanguageFromFilename,
  isTooLargeForShiki,
  normalizeShikiLanguage,
  tokenizeCode,
  type ShikiThemeMode,
  type ShikiToken,
  type ShikiTokenLine,
} from '../../lib/shiki'

export interface CodeBlockProps {
  code: string
  language?: string | null
  filename?: string
  /** Compact spacing for Spotlight previews, Inspector panels, and compact Markdown excerpts. */
  compact?: boolean
  /** Render left line-number gutter (defaults to `true` in full mode, `false` in compact mode). */
  showLineNumbers?: boolean
  /** Soft-wrap long lines instead of horizontal scrolling. */
  wrapLines?: boolean
  /** Optional vertical scroll height limit class (e.g. `'max-h-[240px]'`). */
  maxHeightClass?: string
  /** Render header bar with language/filename label and optional copy button (defaults to `!compact`). */
  showHeader?: boolean
  /** Render 1-click Copy button in header bar (defaults to `!compact`). */
  showCopyButton?: boolean
  /** Toast subject when copying code. */
  copySubject?: string
  className?: string
}

function readDocumentThemeMode(): ShikiThemeMode {
  if (typeof document === 'undefined') return 'light'
  const root = document.documentElement
  return root.dataset.theme === 'dark' || root.classList.contains('dark') ? 'dark' : 'light'
}

function useDocumentThemeMode(): ShikiThemeMode {
  const [mode, setMode] = useState<ShikiThemeMode>(() => readDocumentThemeMode())

  useEffect(() => {
    if (typeof document === 'undefined' || typeof MutationObserver === 'undefined') return
    const root = document.documentElement
    const sync = () => {
      const next = readDocumentThemeMode()
      setMode((prev) => (prev === next ? prev : next))
    }
    sync()
    const observer = new MutationObserver(sync)
    observer.observe(root, {
      attributes: true,
      attributeFilter: ['class', 'data-theme'],
    })
    return () => observer.disconnect()
  }, [])

  return mode
}

function buildTokenStyle(token: ShikiToken): CSSProperties | undefined {
  const fontStyle = token.fontStyle ?? 0
  const hasItalic = (fontStyle & 1) !== 0
  const hasBold = (fontStyle & 2) !== 0
  const hasUnderline = (fontStyle & 4) !== 0
  const hasStrike = (fontStyle & 8) !== 0

  if (!token.color && !hasItalic && !hasBold && !hasUnderline && !hasStrike) {
    return undefined
  }

  const style: CSSProperties = {}
  if (token.color) style.color = token.color
  if (hasItalic) style.fontStyle = 'italic'
  if (hasBold) style.fontWeight = 600
  if (hasUnderline && hasStrike) style.textDecoration = 'underline line-through'
  else if (hasUnderline) style.textDecoration = 'underline'
  else if (hasStrike) style.textDecoration = 'line-through'
  return style
}

/**
 * Pure React JSX syntax-highlighted code block powered by lazy JS-engine Shiki (zero WASM,
 * zero `dangerouslySetInnerHTML`, instant plain-text fallback with zero layout shift).
 */
export function CodeBlock({
  code,
  language,
  filename,
  compact = false,
  showLineNumbers,
  wrapLines = false,
  maxHeightClass,
  showHeader,
  showCopyButton,
  copySubject,
  className,
}: Readonly<CodeBlockProps>) {
  const themeMode = useDocumentThemeMode()
  const resolvedShowLineNumbers = showLineNumbers ?? !compact
  const resolvedShowHeader = showHeader ?? !compact
  const resolvedShowCopy = showCopyButton ?? !compact

  const normalizedCode = useMemo(() => code.replace(/\r\n/g, '\n'), [code])
  const tooLarge = useMemo(() => isTooLargeForShiki(normalizedCode), [normalizedCode])
  const resolvedLang = useMemo(
    () => normalizeShikiLanguage(language) ?? inferCodeLanguageFromFilename(filename),
    [language, filename],
  )
  const languageLabel = useMemo(
    () => formatCodeLanguageLabel(language, filename),
    [language, filename],
  )

  const [tokenState, setTokenState] = useState<{
    key: string
    lines: readonly ShikiTokenLine[]
  } | null>(null)
  const [copied, setCopied] = useState(false)
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const requestKey = `${themeMode}:${resolvedLang ?? ''}:${normalizedCode}`

  useEffect(() => {
    if (!resolvedLang || tooLarge || !normalizedCode) {
      setTokenState(null)
      return
    }
    let cancelled = false
    void tokenizeCode(normalizedCode, resolvedLang, themeMode).then((lines) => {
      if (cancelled || !lines) return
      setTokenState({ key: requestKey, lines })
    })
    return () => {
      cancelled = true
    }
  }, [normalizedCode, requestKey, resolvedLang, themeMode, tooLarge])

  useEffect(() => {
    return () => {
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current)
    }
  }, [])

  const handleCopy = useCallback(async () => {
    const ok = await copyWithToast(normalizedCode, copySubject ?? filename ?? '代码内容')
    if (!ok) return
    setCopied(true)
    if (copyTimerRef.current) clearTimeout(copyTimerRef.current)
    copyTimerRef.current = setTimeout(() => {
      setCopied(false)
    }, 1600)
  }, [copySubject, filename, normalizedCode])

  const activeTokenLines = tokenState?.key === requestKey ? tokenState.lines : null
  const plainLines = useMemo(
    () => (tooLarge ? null : normalizedCode.split('\n')),
    [normalizedCode, tooLarge],
  )

  const lineCount = activeTokenLines?.length ?? plainLines?.length ?? 0
  const gutterWidthCh = Math.max(2, String(lineCount).length)

  return (
    <div
      data-slot="code-block"
      data-highlighted={activeTokenLines ? 'true' : 'false'}
      data-lang={resolvedLang ?? 'plain'}
      className={[
        'min-w-0 overflow-hidden rounded-[var(--r-control)] border border-border bg-surface-stage text-foreground',
        className,
      ]
        .filter(Boolean)
        .join(' ')}
    >
      {resolvedShowHeader && (
        <div className="flex items-center justify-between gap-2 border-b border-border/75 bg-muted/55 px-3 py-1.5">
          <div className="flex min-w-0 items-center gap-2">
            {filename ? (
              <span className="truncate font-mono text-xs font-medium text-foreground">
                {filename}
              </span>
            ) : null}
            <span className="shrink-0 font-mono text-xs text-muted-foreground">
              {languageLabel}
            </span>
            {tooLarge && (
              <span className="truncate text-xs text-muted-foreground">
                · 文件较大，已跳过语法着色
              </span>
            )}
          </div>
          {resolvedShowCopy && (
            <button
              type="button"
              onClick={() => void handleCopy()}
              aria-label="复制代码"
              className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-micro)] border border-border/80 bg-card px-2 text-xs font-medium text-muted-foreground transition-[background-color,border-color,color,transform] duration-150 hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
            >
              {copied ? (
                <>
                  <RiCheckLine className="size-3.5 text-moss-ink" aria-hidden="true" />
                  <span>已复制</span>
                </>
              ) : (
                <>
                  <RiFileCopyLine className="size-3.5" aria-hidden="true" />
                  <span>复制</span>
                </>
              )}
            </button>
          )}
        </div>
      )}

      {!resolvedShowHeader && tooLarge && (
        <div className="border-b border-border/70 bg-muted/50 px-3 py-1.5 text-xs text-muted-foreground">
          纯文本快速模式 · 文件较大已跳过语法着色
        </div>
      )}

      <div
        className={[
          'scrollbar-slim overflow-x-auto',
          maxHeightClass ? `${maxHeightClass} overflow-y-auto overscroll-contain` : '',
        ]
          .filter(Boolean)
          .join(' ')}
      >
        {tooLarge ? (
          <pre
            className={[
              'm-0 font-mono text-xs text-foreground',
              compact ? 'px-2.5 py-2 leading-snug' : 'px-3.5 py-3 leading-relaxed',
              wrapLines ? 'whitespace-pre-wrap break-words [overflow-wrap:anywhere]' : 'whitespace-pre',
            ].join(' ')}
          >
            <code>{normalizedCode}</code>
          </pre>
        ) : (
          <pre
            className={[
              'm-0 font-mono text-xs text-foreground',
              compact
                ? resolvedShowLineNumbers
                  ? 'py-2 leading-snug'
                  : 'px-2.5 py-2 leading-snug'
                : resolvedShowLineNumbers
                  ? 'py-3 leading-relaxed'
                  : 'px-3.5 py-3 leading-relaxed',
            ].join(' ')}
          >
            <code className="block min-w-full">
              {(activeTokenLines ?? plainLines ?? []).map((lineData, lineIdx) => (
                <div
                  key={lineIdx}
                  className={[
                    'flex min-w-full',
                    resolvedShowLineNumbers ? 'pr-3.5' : '',
                  ]
                    .filter(Boolean)
                    .join(' ')}
                >
                  {resolvedShowLineNumbers && (
                    <span
                      aria-hidden="true"
                      style={{ minWidth: `${gutterWidthCh + 2}ch` }}
                      className="shrink-0 select-none border-r border-border/55 pr-3 pl-3 text-right text-xs text-muted-foreground/65 tabular-nums"
                    >
                      {lineIdx + 1}
                    </span>
                  )}
                  <span
                    className={[
                      'min-w-0 flex-1',
                      resolvedShowLineNumbers ? 'pl-3.5' : '',
                      wrapLines
                        ? 'whitespace-pre-wrap break-words [overflow-wrap:anywhere]'
                        : 'whitespace-pre',
                    ]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    {typeof lineData === 'string' ? (
                      lineData || '\n'
                    ) : lineData.length === 0 ? (
                      '\n'
                    ) : (
                      lineData.map((tok, tokIdx) => (
                        <span key={tokIdx} style={buildTokenStyle(tok)}>
                          {tok.content}
                        </span>
                      ))
                    )}
                  </span>
                </div>
              ))}
            </code>
          </pre>
        )}
      </div>
    </div>
  )
}
