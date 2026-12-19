import { useCallback, useMemo } from 'react'
import { CodeBlock } from '../../larry-ui/console/code-block'
import { parseMarkdownBlocks } from '../../larry-ui/console/code-block-model'
import { MarkdownPreview } from '../../larry-ui/console/markdown-preview'

export interface MarkdownViewProps {
  content: string
  /**
   * Compact excerpt mode for Masonry waterfall cards: tighter spacing, smaller headings,
   * optional block limit for truncated card previews.
   */
  compact?: boolean
  maxBlocks?: number
  /** Optionally hide a duplicated leading `# Heading` when it matches the card title. */
  stripLeadingTitle?: string
  /** Optional search query string to highlight matching text fragments. */
  query?: string
  className?: string
}

const HEADING_RE = /^(#{1,4})\s+(.+?)\s*#*$/
const HR_RE = /^(?:---+|\*\*\*+|___+)$/
const TASK_ITEM_RE = /^[-*+]\s+\[([ xX])\]\s+(.+)$/
const UNORDERED_ITEM_RE = /^[-*+]\s+(.+)$/
const ORDERED_ITEM_RE = /^\d+[.)]\s+(.+)$/
const TABLE_DIVIDER_CELL_RE = /^:?-{3,}:?$/

function isTableStart(lines: readonly string[], idx: number): boolean {
  const cur = (lines[idx] ?? '').trim()
  const next = (lines[idx + 1] ?? '').trim()
  if (!cur.includes('|') || !next.includes('-')) return false
  const split = (line: string) =>
    line
      .replace(/^\|/, '')
      .replace(/\|$/, '')
      .split('|')
      .map((cell) => cell.trim())
  const headers = split(cur)
  const divider = split(next)
  return (
    headers.length >= 2 &&
    divider.length === headers.length &&
    divider.every((cell) => TABLE_DIVIDER_CELL_RE.test(cell.replace(/\s+/g, '')))
  )
}

function isBlockBoundary(lines: readonly string[], idx: number): boolean {
  const trimmed = (lines[idx] ?? '').trim()
  if (!trimmed) return true
  if (trimmed.startsWith('```') || trimmed.startsWith('~~~')) return true
  if (HEADING_RE.test(trimmed)) return true
  if (trimmed.startsWith('>')) return true
  if (HR_RE.test(trimmed)) return true
  if (
    TASK_ITEM_RE.test(trimmed) ||
    UNORDERED_ITEM_RE.test(trimmed) ||
    ORDERED_ITEM_RE.test(trimmed)
  ) {
    return true
  }
  return isTableStart(lines, idx)
}

function prepareMarkdownContent(
  content: string,
  options: { stripLeadingTitle?: string; maxBlocks?: number },
): string {
  const lines = content.replace(/\r\n/g, '\n').split('\n')
  let idx = 0
  while (idx < lines.length && !(lines[idx] ?? '').trim()) idx += 1

  if (options.stripLeadingTitle && idx < lines.length) {
    const headingMatch = HEADING_RE.exec((lines[idx] ?? '').trim())
    if (
      headingMatch &&
      headingMatch[2]!.trim().toLowerCase() === options.stripLeadingTitle.trim().toLowerCase()
    ) {
      const rest = lines.slice(idx + 1).join('\n').trim()
      if (rest.length > 0) {
        idx += 1
      }
    }
  }

  const maxBlocks = options.maxBlocks
  if (!maxBlocks || maxBlocks <= 0) {
    return lines.slice(idx).join('\n')
  }

  const sliceStart = idx
  let blockCount = 0
  let sliceEnd = idx

  while (idx < lines.length && blockCount < maxBlocks) {
    const trimmed = (lines[idx] ?? '').trim()
    if (!trimmed) {
      idx += 1
      continue
    }

    const fenceMatch = /^(`{3,}|~{3,})/.exec(trimmed)
    if (fenceMatch) {
      const fenceChar = fenceMatch[1]![0]!
      const fenceLen = fenceMatch[1]!.length
      idx += 1
      while (idx < lines.length) {
        const candidate = (lines[idx] ?? '').trim()
        idx += 1
        if (candidate.length >= fenceLen && candidate.split('').every((ch) => ch === fenceChar)) {
          break
        }
      }
    } else if (HEADING_RE.test(trimmed) || HR_RE.test(trimmed)) {
      idx += 1
    } else if (isTableStart(lines, idx)) {
      idx += 2
      while (idx < lines.length) {
        const row = (lines[idx] ?? '').trim()
        if (!row || !row.includes('|')) break
        idx += 1
      }
    } else if (trimmed.startsWith('>')) {
      while (idx < lines.length && (lines[idx] ?? '').trim().startsWith('>')) idx += 1
    } else if (TASK_ITEM_RE.test(trimmed)) {
      while (idx < lines.length && TASK_ITEM_RE.test((lines[idx] ?? '').trim())) idx += 1
    } else if (UNORDERED_ITEM_RE.test(trimmed)) {
      while (idx < lines.length) {
        const t = (lines[idx] ?? '').trim()
        if (TASK_ITEM_RE.test(t) || !UNORDERED_ITEM_RE.test(t)) break
        idx += 1
      }
    } else if (ORDERED_ITEM_RE.test(trimmed)) {
      while (idx < lines.length && ORDERED_ITEM_RE.test((lines[idx] ?? '').trim())) idx += 1
    } else {
      idx += 1
      while (idx < lines.length && !isBlockBoundary(lines, idx)) idx += 1
    }

    blockCount += 1
    sliceEnd = idx
  }

  return lines.slice(sliceStart, sliceEnd).join('\n')
}

/**
 * Console Markdown facade delegating to upstream `larry-ui` GFM-Lite `MarkdownPreview`
 * and pure-JS Shiki `CodeBlock` (zero `dangerouslySetInnerHTML`, zero WASM).
 */
export function MarkdownView({
  content,
  compact = false,
  maxBlocks,
  stripLeadingTitle,
  query,
  className,
}: Readonly<MarkdownViewProps>) {
  const prepared = useMemo(
    () => prepareMarkdownContent(content, { stripLeadingTitle, maxBlocks }),
    [content, stripLeadingTitle, maxBlocks],
  )
  const hasContent = useMemo(() => parseMarkdownBlocks(prepared).length > 0, [prepared])

  const renderCodeBlock = useCallback(
    (code: string, language?: string) => {
      const enableShiki = Boolean(language) && (!compact || code.length <= 4_000)
      return (
        <CodeBlock
          code={code}
          language={enableShiki ? language : 'text'}
          compact={compact}
          showLineNumbers={false}
          showHeader={!compact}
          copyable={!compact}
        />
      )
    },
    [compact],
  )

  if (!hasContent) {
    return <p className="m-0 text-xs italic text-subtle">（暂无正文内容）</p>
  }

  return (
    <MarkdownPreview
      content={prepared}
      query={query}
      compact={compact}
      renderCodeBlock={renderCodeBlock}
      className={['min-w-0 break-words [overflow-wrap:anywhere]', className]
        .filter(Boolean)
        .join(' ')}
    />
  )
}
