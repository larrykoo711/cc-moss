import { RiCheckLine } from '@remixicon/react'
import { Fragment, type ReactNode } from 'react'

export interface MarkdownViewProps {
  content: string
  /**
   * Compact excerpt mode for Masonry waterfall cards: tighter spacing, smaller headings,
   * optional line/height clipping with subtle bottom fade gradient.
   */
  compact?: boolean
  maxBlocks?: number
  /** Optionally hide a duplicated leading `# Heading` when it matches the card title. */
  stripLeadingTitle?: string
  className?: string
}

function isSafeHref(raw: string): boolean {
  const trimmed = raw.trim().toLowerCase()
  return (
    trimmed.startsWith('https://') ||
    trimmed.startsWith('http://') ||
    trimmed.startsWith('mailto:')
  )
}

/**
 * Pure React inline Markdown parser (ZERO `dangerouslySetInnerHTML`, 100% XSS safe).
 * Supports inline code, links, bold, italic, strikethrough.
 */
function renderInline(text: string, keyPrefix: string): ReactNode[] {
  const out: ReactNode[] = []
  // Respect CommonMark intraword underscore rule: `_italic_` / `__bold__` never split snake_case identifiers.
  const tokenRe =
    /(`[^`]+`|\[[^\]]+\]\(([^)\s]+)\)|\*\*[^*]+\*\*|(?<![A-Za-z0-9_])__[^_]+__(?![A-Za-z0-9_])|~~[^~]+~~|\*[^*\n]+\*|(?<![A-Za-z0-9_])_[^_\n]+_(?![A-Za-z0-9_]))/g
  let lastIndex = 0
  let match: RegExpExecArray | null
  let idx = 0

  while ((match = tokenRe.exec(text)) !== null) {
    if (match.index > lastIndex) {
      out.push(text.slice(lastIndex, match.index))
    }
    const token = match[0]
    const k = `${keyPrefix}-${idx++}`

    if (token.startsWith('`') && token.endsWith('`')) {
      out.push(
        <code
          key={k}
          className="rounded-[4px] border border-border/80 bg-muted px-1 py-0.5 font-mono text-[0.88em] text-foreground"
        >
          {token.slice(1, -1)}
        </code>,
      )
    } else if (token.startsWith('[')) {
      const m = token.match(/^\[([^\]]+)\]\(([^)\s]+)\)$/)
      if (m && isSafeHref(m[2]!)) {
        out.push(
          <a
            key={k}
            href={m[2]}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => e.stopPropagation()}
            className="cursor-pointer font-medium text-brand-accent-text underline decoration-brand-accent/40 underline-offset-2 transition-colors hover:text-primary hover:decoration-primary"
          >
            {m[1]}
          </a>,
        )
      } else {
        out.push(m ? m[1] : token)
      }
    } else if (
      (token.startsWith('**') && token.endsWith('**')) ||
      (token.startsWith('__') && token.endsWith('__'))
    ) {
      out.push(
        <strong key={k} className="font-semibold text-foreground">
          {renderInline(token.slice(2, -2), k)}
        </strong>,
      )
    } else if (token.startsWith('~~') && token.endsWith('~~')) {
      out.push(
        <del key={k} className="text-muted-foreground line-through">
          {renderInline(token.slice(2, -2), k)}
        </del>,
      )
    } else if (
      (token.startsWith('*') && token.endsWith('*')) ||
      (token.startsWith('_') && token.endsWith('_'))
    ) {
      out.push(
        <em key={k} className="italic">
          {renderInline(token.slice(1, -1), k)}
        </em>,
      )
    } else {
      out.push(token)
    }

    lastIndex = match.index + token.length
  }

  if (lastIndex < text.length) {
    out.push(text.slice(lastIndex))
  }
  return out
}

type Block =
  | { type: 'heading'; level: number; text: string }
  | { type: 'code'; lang: string; code: string }
  | { type: 'quote'; lines: string[] }
  | { type: 'ul'; items: { text: string; checked?: boolean }[] }
  | { type: 'ol'; items: string[] }
  | { type: 'table'; headers: string[]; rows: string[][] }
  | { type: 'hr' }
  | { type: 'paragraph'; text: string }

function splitTableRow(line: string): string[] {
  return line
    .trim()
    .replace(/^\|/, '')
    .replace(/\|$/, '')
    .split('|')
    .map((cell) => cell.trim())
}

function isTableSeparator(line: string): boolean {
  const cells = splitTableRow(line)
  return cells.length >= 1 && cells.every((c) => /^:?-{3,}:?$/.test(c))
}

function parseBlocks(markdown: string): Block[] {
  const lines = markdown.replace(/\r\n/g, '\n').split('\n')
  const blocks: Block[] = []
  let i = 0

  while (i < lines.length) {
    const raw = lines[i]!
    const trimmed = raw.trim()

    if (!trimmed) {
      i++
      continue
    }

    // Fenced code block
    const fence = trimmed.match(/^```([\w.+-]*)/)
    if (fence) {
      const lang = fence[1] || ''
      const codeLines: string[] = []
      i++
      while (i < lines.length && !lines[i]!.trim().startsWith('```')) {
        codeLines.push(lines[i]!)
        i++
      }
      if (i < lines.length) i++
      blocks.push({ type: 'code', lang, code: codeLines.join('\n') })
      continue
    }

    // Horizontal rule
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push({ type: 'hr' })
      i++
      continue
    }

    // ATX heading
    const heading = trimmed.match(/^(#{1,4})\s+(.+)$/)
    if (heading) {
      blocks.push({
        type: 'heading',
        level: heading[1]!.length,
        text: heading[2]!.replace(/\s+#+$/, '').trim(),
      })
      i++
      continue
    }

    // GFM Table
    if (
      trimmed.includes('|') &&
      i + 1 < lines.length &&
      lines[i + 1]!.includes('|') &&
      isTableSeparator(lines[i + 1]!)
    ) {
      const headers = splitTableRow(trimmed)
      i += 2
      const rows: string[][] = []
      while (i < lines.length && lines[i]!.trim() && lines[i]!.includes('|')) {
        rows.push(splitTableRow(lines[i]!))
        i++
      }
      blocks.push({ type: 'table', headers, rows })
      continue
    }

    // Blockquote
    if (trimmed.startsWith('>')) {
      const quoteLines: string[] = []
      while (i < lines.length && lines[i]!.trim().startsWith('>')) {
        quoteLines.push(lines[i]!.trim().replace(/^>\s?/, ''))
        i++
      }
      blocks.push({ type: 'quote', lines: quoteLines })
      continue
    }

    // Unordered or task list
    if (/^[-*+]\s+/.test(trimmed)) {
      const items: { text: string; checked?: boolean }[] = []
      while (i < lines.length && /^[-*+]\s+/.test(lines[i]!.trim())) {
        const body = lines[i]!.trim().replace(/^[-*+]\s+/, '')
        const task = body.match(/^\[([ xX])\]\s+(.*)$/)
        if (task) {
          items.push({ text: task[2]!, checked: task[1]!.toLowerCase() === 'x' })
        } else {
          items.push({ text: body })
        }
        i++
      }
      blocks.push({ type: 'ul', items })
      continue
    }

    // Ordered list
    if (/^\d+\.\s+/.test(trimmed)) {
      const items: string[] = []
      while (i < lines.length && /^\d+\.\s+/.test(lines[i]!.trim())) {
        items.push(lines[i]!.trim().replace(/^\d+\.\s+/, ''))
        i++
      }
      blocks.push({ type: 'ol', items })
      continue
    }

    // Paragraph (join consecutive plain text lines)
    const paraLines: string[] = []
    while (
      i < lines.length &&
      lines[i]!.trim() &&
      !lines[i]!.trim().startsWith('```') &&
      !/^(#{1,4})\s+/.test(lines[i]!.trim()) &&
      !/^(-{3,}|\*{3,}|_{3,})$/.test(lines[i]!.trim()) &&
      !lines[i]!.trim().startsWith('>') &&
      !/^[-*+]\s+/.test(lines[i]!.trim()) &&
      !/^\d+\.\s+/.test(lines[i]!.trim())
    ) {
      paraLines.push(lines[i]!.trim())
      i++
    }
    if (paraLines.length > 0) {
      blocks.push({ type: 'paragraph', text: paraLines.join(' ') })
    }
  }

  return blocks
}

/**
 * Pure React JSX Markdown renderer — ZERO `dangerouslySetInnerHTML`, CSP-safe, zero bloat.
 */
export function MarkdownView({
  content,
  compact = false,
  maxBlocks,
  stripLeadingTitle,
  className,
}: Readonly<MarkdownViewProps>) {
  let allBlocks = parseBlocks(content)
  if (
    stripLeadingTitle &&
    allBlocks.length > 1 &&
    allBlocks[0]?.type === 'heading' &&
    allBlocks[0].text.trim().toLowerCase() === stripLeadingTitle.trim().toLowerCase()
  ) {
    allBlocks = allBlocks.slice(1)
  }
  const blocks = maxBlocks ? allBlocks.slice(0, maxBlocks) : allBlocks

  if (blocks.length === 0) {
    return (
      <p className="m-0 text-xs italic text-subtle">
        （暂无正文内容）
      </p>
    )
  }

  return (
    <div
      className={[
        'min-w-0 break-words [overflow-wrap:anywhere]',
        compact ? 'space-y-1.5 text-[12.5px] leading-relaxed text-muted-foreground' : 'space-y-3 text-[13.5px] leading-7 text-foreground',
        className,
      ]
        .filter(Boolean)
        .join(' ')}
    >
      {blocks.map((block, idx) => {
        const key = `md-${idx}`
        switch (block.type) {
          case 'heading': {
            if (compact) {
              return (
                <div key={key} className="font-semibold text-foreground/90">
                  {renderInline(block.text, key)}
                </div>
              )
            }
            const cls =
              block.level === 1
                ? 'mt-1 border-b border-border pb-1.5 text-[16px] font-bold tracking-[-0.02em] text-foreground'
                : block.level === 2
                  ? 'mt-2 text-[14.5px] font-bold tracking-[-0.015em] text-foreground'
                  : 'mt-1.5 text-[13.5px] font-semibold text-foreground'
            return (
              <div key={key} role="heading" aria-level={Math.min(6, block.level + 1)} className={cls}>
                {renderInline(block.text, key)}
              </div>
            )
          }

          case 'hr':
            return <hr key={key} className="my-2 border-0 border-t border-border" />

          case 'code':
            return (
              <div
                key={key}
                className="overflow-hidden rounded-[var(--r-control)] border border-border bg-surface-stage"
              >
                {block.lang && !compact && (
                  <div className="border-b border-border/70 bg-muted/60 px-3 py-1 font-mono text-xs text-muted-foreground">
                    {block.lang}
                  </div>
                )}
                <pre
                  className={[
                    'scrollbar-slim m-0 overflow-x-auto font-mono text-foreground',
                    compact ? 'px-2.5 py-1.5 text-xs leading-snug' : 'px-3 py-2.5 text-xs leading-relaxed',
                  ].join(' ')}
                >
                  <code>{block.code}</code>
                </pre>
              </div>
            )

          case 'quote':
            return (
              <blockquote
                key={key}
                className={[
                  'm-0 border-l-[3px] border-primary/50 bg-primary-soft/45 text-muted-foreground',
                  compact ? 'rounded-r-[var(--r-micro)] py-1 pr-2 pl-2.5 text-[12px]' : 'rounded-r-[var(--r-control-sm)] py-2 pr-3 pl-3.5 text-[13px]',
                ].join(' ')}
              >
                {block.lines.map((line, li) => (
                  <Fragment key={`${key}-q-${li}`}>
                    {li > 0 && <br />}
                    {renderInline(line, `${key}-q-${li}`)}
                  </Fragment>
                ))}
              </blockquote>
            )

          case 'ul':
            return (
              <ul
                key={key}
                className={[
                  'm-0 list-none space-y-1 p-0',
                  compact ? 'space-y-0.5' : 'space-y-1.5',
                ].join(' ')}
              >
                {block.items.map((item, li) => (
                  <li key={`${key}-li-${li}`} className="flex items-start gap-2">
                    {item.checked !== undefined ? (
                      <span
                        aria-hidden="true"
                        className={[
                          'mt-[5px] inline-flex size-3.5 shrink-0 items-center justify-center rounded-[3px] border',
                          item.checked
                            ? 'border-moss bg-moss text-primary-foreground'
                            : 'border-border-control bg-card text-transparent',
                        ].join(' ')}
                      >
                        <RiCheckLine className="size-2.5" aria-hidden="true" />
                      </span>
                    ) : (
                      <span
                        aria-hidden="true"
                        className="mt-[9px] size-1.5 shrink-0 rounded-full bg-primary/65"
                      />
                    )}
                    <span className="min-w-0 flex-1">{renderInline(item.text, `${key}-li-${li}`)}</span>
                  </li>
                ))}
              </ul>
            )

          case 'ol':
            return (
              <ol key={key} className="m-0 list-none space-y-1 p-0">
                {block.items.map((item, li) => (
                  <li key={`${key}-ol-${li}`} className="flex items-start gap-2">
                    <span className="mt-0.5 shrink-0 font-mono text-xs font-semibold text-brand-accent-text tabular-nums">
                      {li + 1}.
                    </span>
                    <span className="min-w-0 flex-1">{renderInline(item, `${key}-ol-${li}`)}</span>
                  </li>
                ))}
              </ol>
            )

          case 'table':
            return (
              <div
                key={key}
                className="scrollbar-slim overflow-x-auto rounded-[var(--r-control)] border border-border bg-card"
              >
                <table className="w-full border-collapse text-left text-xs">
                  <thead>
                    <tr className="border-b border-border bg-surface-stage">
                      {block.headers.map((h, hi) => (
                        <th key={`${key}-th-${hi}`} className="px-2.5 py-1.5 font-semibold text-foreground">
                          {renderInline(h, `${key}-th-${hi}`)}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border/70">
                    {block.rows.map((row, ri) => (
                      <tr key={`${key}-tr-${ri}`}>
                        {block.headers.map((_, ci) => (
                          <td key={`${key}-td-${ri}-${ci}`} className="px-2.5 py-1.5 text-muted-foreground">
                            {renderInline(row[ci] ?? '', `${key}-td-${ri}-${ci}`)}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )

          case 'paragraph':
          default:
            return (
              <p key={key} className="m-0">
                {renderInline(block.text, key)}
              </p>
            )
        }
      })}
    </div>
  )
}
