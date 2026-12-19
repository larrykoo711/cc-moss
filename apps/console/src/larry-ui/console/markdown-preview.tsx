// @larry-ui-source: components/console/markdown-preview.tsx
import {
  RiCheckboxBlankLine,
  RiCheckboxLine,
  RiExternalLinkLine,
} from '@remixicon/react'
import { Fragment, useMemo, type ReactNode } from 'react'
import {
  formatCodeLanguageLabel,
  normalizeCodeLanguage,
  parseMarkdownBlocks,
  parseMarkdownInline,
  type MarkdownInlineToken,
} from './code-block-model'
import { tokenizeHighlight } from './search-model'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

function renderHighlightedText(text: string, query?: string): ReactNode {
  if (!query || !query.trim()) return text
  const parts = tokenizeHighlight(text, query)
  return (
    <>
      {parts.map((part, idx) =>
        part.matched ? (
          <mark
            key={idx}
            className="rounded-[3px] bg-brand-accent-bg px-0.5 font-semibold text-brand-accent-text"
          >
            {part.text}
          </mark>
        ) : (
          <Fragment key={idx}>{part.text}</Fragment>
        ),
      )}
    </>
  )
}

function renderInlineTokens(
  tokens: readonly MarkdownInlineToken[],
  query?: string,
  keyPrefix = 'in',
): ReactNode {
  return tokens.map((token, idx) => {
    const key = `${keyPrefix}-${idx}`
    switch (token.type) {
      case 'text':
        return <Fragment key={key}>{renderHighlightedText(token.text, query)}</Fragment>
      case 'code':
        return (
          <code
            key={key}
            className="rounded-[4px] border border-border/70 bg-muted/75 px-1 py-px font-mono text-[0.9em] text-foreground"
          >
            {renderHighlightedText(token.text, query)}
          </code>
        )
      case 'bold':
        return (
          <strong key={key} className="font-semibold text-foreground">
            {renderInlineTokens(token.children, query, `${key}-b`)}
          </strong>
        )
      case 'italic':
        return (
          <em key={key} className="italic text-foreground/90">
            {renderInlineTokens(token.children, query, `${key}-i`)}
          </em>
        )
      case 'strike':
        return (
          <del key={key} className="text-muted-foreground line-through">
            {renderInlineTokens(token.children, query, `${key}-s`)}
          </del>
        )
      case 'link': {
        const external = token.href.startsWith('http://') || token.href.startsWith('https://')
        return (
          <a
            key={key}
            href={token.href}
            target={external ? '_blank' : undefined}
            rel={external ? 'noopener noreferrer' : undefined}
            className="inline-flex cursor-pointer items-baseline gap-0.5 font-medium text-brand-accent-text underline decoration-brand-accent/45 underline-offset-2 transition-colors hover:decoration-brand-accent"
          >
            <span>{renderHighlightedText(token.label, query)}</span>
            {external ? (
              <RiExternalLinkLine className="inline size-2.5 shrink-0 self-center opacity-75" aria-hidden="true" />
            ) : null}
          </a>
        )
      }
    }
  })
}

export interface MarkdownPreviewProps {
  content: string
  /** Optional search query string to highlight matching text fragments. */
  query?: string
  /** Compact density preset for SpotlightPreviewPane and docked Inspector cards. */
  compact?: boolean
  /** Optional code block renderer (e.g. Shiki `<CodeBlock compact />`) for fenced code blocks. */
  renderCodeBlock?: (code: string, language?: string) => ReactNode
  className?: string
}

/**
 * Zero-dependency GFM-Lite Markdown renderer shared across SpotlightPreviewPane,
 * CloudDriveExplorer Inspector, and Document Reader Drawer.
 *
 * Supports headings (h1-h4), inline formatting (bold, italic, strike, inline code,
 * protocol-sanitized links), GFM pipe tables, task lists, ordered/unordered lists,
 * blockquotes, horizontal rules, and fenced code blocks.
 */
export function MarkdownPreview({
  content,
  query,
  compact = false,
  renderCodeBlock,
  className,
}: Readonly<MarkdownPreviewProps>) {
  const blocks = useMemo(() => parseMarkdownBlocks(content), [content])

  if (blocks.length === 0) return null

  const bodyTextClass = compact ? 'text-[11.5px] leading-relaxed' : 'text-[13px] leading-relaxed'

  return (
    <div
      data-slot="markdown-preview"
      data-density={compact ? 'compact' : 'comfortable'}
      className={joinClass(compact ? 'space-y-2' : 'space-y-3', 'text-foreground/90', className)}
    >
      {blocks.map((block, idx) => {
        const key = `md-${idx}`
        switch (block.type) {
          case 'heading': {
            const headingClass =
              block.level === 1
                ? compact
                  ? 'text-[13px] font-semibold tracking-tight text-foreground'
                  : 'border-b border-border/70 pb-1.5 text-base font-semibold tracking-tight text-foreground'
                : block.level === 2
                  ? compact
                    ? 'text-xs font-semibold tracking-tight text-foreground'
                    : 'text-[14.5px] font-semibold tracking-tight text-foreground'
                  : compact
                    ? 'text-[11.5px] font-semibold text-foreground'
                    : 'text-[13.5px] font-semibold text-foreground'
            return (
              <p key={key} data-md-heading={block.level} className={headingClass}>
                {renderInlineTokens(parseMarkdownInline(block.text), query, key)}
              </p>
            )
          }

          case 'paragraph':
            return (
              <p key={key} className={joinClass(bodyTextClass, 'break-words text-foreground/85')}>
                {renderInlineTokens(parseMarkdownInline(block.text), query, key)}
              </p>
            )

          case 'blockquote':
            return (
              <blockquote
                key={key}
                className={joinClass(
                  'space-y-1 border-l-2 border-brand-accent/45 pl-3 text-muted-foreground',
                  bodyTextClass,
                )}
              >
                {block.lines.map((line, lineIdx) => (
                  <p key={lineIdx}>
                    {renderInlineTokens(parseMarkdownInline(line), query, `${key}-q${lineIdx}`)}
                  </p>
                ))}
              </blockquote>
            )

          case 'hr':
            return <hr key={key} className="border-t border-border/70" />

          case 'task-list':
            return (
              <ul
                key={key}
                data-slot="markdown-task-list"
                className={joinClass('space-y-1.5', bodyTextClass)}
              >
                {block.items.map((item, itemIdx) => (
                  <li key={itemIdx} className="flex items-start gap-2">
                    {item.checked ? (
                      <RiCheckboxLine
                        className="mt-0.5 size-3.5 shrink-0 text-status-teal"
                        aria-hidden="true"
                      />
                    ) : (
                      <RiCheckboxBlankLine
                        className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/75"
                        aria-hidden="true"
                      />
                    )}
                    <span
                      className={joinClass(
                        'min-w-0 flex-1 break-words',
                        item.checked && 'text-muted-foreground line-through',
                      )}
                    >
                      {renderInlineTokens(parseMarkdownInline(item.text), query, `${key}-t${itemIdx}`)}
                    </span>
                  </li>
                ))}
              </ul>
            )

          case 'list': {
            const ListTag = block.ordered ? 'ol' : 'ul'
            return (
              <ListTag
                key={key}
                className={joinClass(
                  block.ordered ? 'list-decimal' : 'list-disc',
                  'space-y-1 pl-4 text-foreground/85',
                  bodyTextClass,
                )}
              >
                {block.items.map((item, itemIdx) => (
                  <li key={itemIdx} className="break-words">
                    {renderInlineTokens(parseMarkdownInline(item), query, `${key}-l${itemIdx}`)}
                  </li>
                ))}
              </ListTag>
            )
          }

          case 'table':
            return (
              <div
                key={key}
                data-slot="markdown-table-wrap"
                className="overflow-x-auto overscroll-x-contain rounded-lg border border-border/70 bg-card"
              >
                <table className="w-full border-collapse text-left">
                  <thead>
                    <tr className="border-b border-border/70 bg-muted/45">
                      {block.headers.map((header, colIdx) => {
                        const align = block.alignments[colIdx] ?? 'left'
                        return (
                          <th
                            key={colIdx}
                            className={joinClass(
                              'font-semibold text-foreground',
                              compact ? 'px-2 py-1 text-[10.5px]' : 'px-2.5 py-1.5 text-xs',
                              align === 'center'
                                ? 'text-center'
                                : align === 'right'
                                  ? 'text-right'
                                  : 'text-left',
                            )}
                          >
                            {renderInlineTokens(parseMarkdownInline(header), query, `${key}-th${colIdx}`)}
                          </th>
                        )
                      })}
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border/55">
                    {block.rows.map((row, rowIdx) => (
                      <tr key={rowIdx}>
                        {row.map((cell, colIdx) => {
                          const align = block.alignments[colIdx] ?? 'left'
                          return (
                            <td
                              key={colIdx}
                              className={joinClass(
                                'align-top text-foreground/85',
                                compact ? 'px-2 py-1 text-[10.5px]' : 'px-2.5 py-1.5 text-xs',
                                align === 'center'
                                  ? 'text-center'
                                  : align === 'right'
                                    ? 'text-right font-mono tabular-nums'
                                    : 'text-left',
                              )}
                            >
                              {renderInlineTokens(
                                parseMarkdownInline(cell),
                                query,
                                `${key}-td${rowIdx}-${colIdx}`,
                              )}
                            </td>
                          )
                        })}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )

          case 'code': {
            if (renderCodeBlock) {
              return <div key={key}>{renderCodeBlock(block.code, block.language)}</div>
            }
            const resolved = normalizeCodeLanguage(block.language)
            const langLabel =
              block.language ? formatCodeLanguageLabel(resolved, block.language) : undefined
            return (
              <div
                key={key}
                className="overflow-hidden rounded-lg border border-border/70 bg-muted/50"
              >
                {langLabel ? (
                  <div className="border-b border-border/60 bg-muted/60 px-2.5 py-1 font-mono text-[10px] font-medium text-muted-foreground">
                    {langLabel}
                  </div>
                ) : null}
                <pre
                  className={joinClass(
                    'overflow-x-auto overscroll-x-contain px-2.5 py-2 font-mono text-foreground/90',
                    compact ? 'text-[10.5px] leading-[1.5]' : 'text-xs leading-[1.55]',
                  )}
                >
                  <code>{renderHighlightedText(block.code, query)}</code>
                </pre>
              </div>
            )
          }
        }
      })}
    </div>
  )
}
