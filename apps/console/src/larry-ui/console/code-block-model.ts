// @larry-ui-source: components/console/code-block-model.ts
/**
 * Pure TypeScript models for CodeBlock (curated Shiki JS-engine languages & large-file guards)
 * and GFM-Lite MarkdownPreview (headings, inline formatting, tables, task lists, safe links).
 *
 * Zero React, DOM, or external module dependencies — safe for SSR, Edge Workers,
 * standalone Copy-In, and direct Node native TypeScript unit tests.
 */

const MD_CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/

function sanitizeMarkdownHref(raw: string | undefined | null): string | null {
  if (typeof raw !== 'string') return null
  const trimmed = raw.trim()
  if (!trimmed || MD_CONTROL_CHAR_RE.test(trimmed)) return null
  if (trimmed.startsWith('/')) {
    if (trimmed.startsWith('//') || trimmed.startsWith('/\\')) return null
    return trimmed
  }
  const lower = trimmed.toLowerCase()
  if (lower.startsWith('https://') || lower.startsWith('http://') || lower.startsWith('mailto:')) {
    return trimmed
  }
  return null
}

export const CURATED_CODE_LANGUAGES = [
  'typescript',
  'tsx',
  'javascript',
  'jsx',
  'json',
  'jsonc',
  'yaml',
  'toml',
  'markdown',
  'html',
  'css',
  'scss',
  'bash',
  'shellscript',
  'sql',
  'python',
  'rust',
  'go',
  'java',
  'kotlin',
  'swift',
  'c',
  'cpp',
  'csharp',
  'php',
  'ruby',
  'dockerfile',
  'nginx',
  'graphql',
  'xml',
  'diff',
  'ini',
] as const

export type CuratedCodeLanguage = (typeof CURATED_CODE_LANGUAGES)[number]
export type ResolvedCodeLanguage = CuratedCodeLanguage | 'text'

/** Default byte ceiling (180 KB) above which CodeBlock falls back to plain text to keep UI frames smooth. */
export const CODE_BLOCK_MAX_HIGHLIGHT_BYTES = 180 * 1024

const LANGUAGE_ALIASES: Readonly<Record<string, CuratedCodeLanguage>> = {
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  typescript: 'typescript',
  tsx: 'tsx',
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  javascript: 'javascript',
  jsx: 'jsx',
  json: 'json',
  json5: 'jsonc',
  jsonc: 'jsonc',
  yml: 'yaml',
  yaml: 'yaml',
  toml: 'toml',
  md: 'markdown',
  mdx: 'markdown',
  markdown: 'markdown',
  htm: 'html',
  html: 'html',
  css: 'css',
  scss: 'scss',
  sass: 'scss',
  sh: 'bash',
  zsh: 'bash',
  bash: 'bash',
  shell: 'shellscript',
  shellscript: 'shellscript',
  sql: 'sql',
  sqlite: 'sql',
  postgres: 'sql',
  postgresql: 'sql',
  mysql: 'sql',
  py: 'python',
  python: 'python',
  rs: 'rust',
  rust: 'rust',
  go: 'go',
  golang: 'go',
  java: 'java',
  kt: 'kotlin',
  kts: 'kotlin',
  kotlin: 'kotlin',
  swift: 'swift',
  c: 'c',
  h: 'c',
  cc: 'cpp',
  cxx: 'cpp',
  cpp: 'cpp',
  hpp: 'cpp',
  cs: 'csharp',
  csharp: 'csharp',
  php: 'php',
  rb: 'ruby',
  ruby: 'ruby',
  docker: 'dockerfile',
  dockerfile: 'dockerfile',
  nginx: 'nginx',
  conf: 'nginx',
  gql: 'graphql',
  graphql: 'graphql',
  xml: 'xml',
  svg: 'xml',
  plist: 'xml',
  diff: 'diff',
  patch: 'diff',
  ini: 'ini',
  env: 'ini',
  dotenv: 'ini',
  properties: 'ini',
}

const LANGUAGE_LABELS: Readonly<Record<ResolvedCodeLanguage, string>> = {
  typescript: 'TypeScript',
  tsx: 'TSX',
  javascript: 'JavaScript',
  jsx: 'JSX',
  json: 'JSON',
  jsonc: 'JSONC',
  yaml: 'YAML',
  toml: 'TOML',
  markdown: 'Markdown',
  html: 'HTML',
  css: 'CSS',
  scss: 'SCSS',
  bash: 'Bash',
  shellscript: 'Shell',
  sql: 'SQL',
  python: 'Python',
  rust: 'Rust',
  go: 'Go',
  java: 'Java',
  kotlin: 'Kotlin',
  swift: 'Swift',
  c: 'C',
  cpp: 'C++',
  csharp: 'C#',
  php: 'PHP',
  ruby: 'Ruby',
  dockerfile: 'Dockerfile',
  nginx: 'Nginx',
  graphql: 'GraphQL',
  xml: 'XML',
  diff: 'Diff',
  ini: 'INI',
  text: 'Plain Text',
}

function normalizeFromFilename(filename: string | undefined): CuratedCodeLanguage | null {
  if (!filename) return null
  const base = filename.split(/[\\/]/).pop()?.trim() ?? ''
  if (!base) return null
  const lower = base.toLowerCase()
  if (lower === 'dockerfile' || lower.startsWith('dockerfile.')) return 'dockerfile'
  if (lower === '.env' || lower.startsWith('.env.')) return 'ini'
  if (lower === 'nginx.conf') return 'nginx'
  const dot = lower.lastIndexOf('.')
  if (dot <= 0 || dot >= lower.length - 1) return null
  const ext = lower.slice(dot + 1)
  return LANGUAGE_ALIASES[ext] ?? null
}

/**
 * Resolves an arbitrary language hint or filename extension to one of the 32 curated
 * Shiki JS-engine grammars, falling back to `'text'` when unrecognized.
 */
export function normalizeCodeLanguage(
  raw?: string | null,
  filename?: string | null,
): ResolvedCodeLanguage {
  if (raw) {
    const cleaned = raw.trim().toLowerCase().replace(/^language-/, '').replace(/^\./, '')
    if (cleaned === 'text' || cleaned === 'txt' || cleaned === 'plain' || cleaned === 'plaintext') {
      return 'text'
    }
    const mapped = LANGUAGE_ALIASES[cleaned]
    if (mapped) return mapped
  }
  const fromFile = normalizeFromFilename(filename ?? undefined)
  if (fromFile) return fromFile
  return 'text'
}

export function formatCodeLanguageLabel(
  resolved: ResolvedCodeLanguage,
  rawFallback?: string | null,
): string {
  if (resolved !== 'text') return LANGUAGE_LABELS[resolved]
  const trimmed = rawFallback?.trim()
  if (trimmed && trimmed.toLowerCase() !== 'text' && trimmed.toLowerCase() !== 'plaintext') {
    return trimmed
  }
  return LANGUAGE_LABELS.text
}

export function getUtf8ByteLength(text: string): number {
  if (typeof TextEncoder !== 'undefined') {
    return new TextEncoder().encode(text).length
  }
  let bytes = 0
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i)
    if (code < 0x80) bytes += 1
    else if (code < 0x800) bytes += 2
    else if (code >= 0xd800 && code <= 0xdbff) {
      bytes += 4
      i += 1
    } else bytes += 3
  }
  return bytes
}

export function shouldHighlightCode(
  code: string,
  maxBytes: number = CODE_BLOCK_MAX_HIGHLIGHT_BYTES,
): boolean {
  if (!code) return false
  if (maxBytes <= 0) return false
  return getUtf8ByteLength(code) <= maxBytes
}

export function countCodeLines(code: string): number {
  if (!code) return 0
  const normalized = code.replace(/\r\n/g, '\n')
  const trimmedTrailing = normalized.endsWith('\n') ? normalized.slice(0, -1) : normalized
  if (!trimmedTrailing) return 1
  return trimmedTrailing.split('\n').length
}

/* -------------------------------------------------------------------------- */
/* GFM-Lite Markdown AST Parser (Zero External Dependencies)                  */
/* -------------------------------------------------------------------------- */

export type MarkdownTableAlign = 'left' | 'center' | 'right'

export type MarkdownInlineToken =
  | { type: 'text'; text: string }
  | { type: 'code'; text: string }
  | { type: 'bold'; children: readonly MarkdownInlineToken[] }
  | { type: 'italic'; children: readonly MarkdownInlineToken[] }
  | { type: 'strike'; children: readonly MarkdownInlineToken[] }
  | { type: 'link'; label: string; href: string }

export type MarkdownBlock =
  | { type: 'heading'; level: 1 | 2 | 3 | 4; text: string }
  | { type: 'paragraph'; text: string }
  | { type: 'blockquote'; lines: readonly string[] }
  | { type: 'code'; language?: string; code: string }
  | { type: 'list'; ordered: boolean; items: readonly string[] }
  | { type: 'task-list'; items: readonly { checked: boolean; text: string }[] }
  | {
      type: 'table'
      headers: readonly string[]
      alignments: readonly MarkdownTableAlign[]
      rows: readonly (readonly string[])[]
    }
  | { type: 'hr' }

const TABLE_DIVIDER_CELL_RE = /^:?-{3,}:?$/
const TASK_ITEM_RE = /^[-*+]\s+\[([ xX])\]\s+(.+)$/
const UNORDERED_ITEM_RE = /^[-*+]\s+(.+)$/
const ORDERED_ITEM_RE = /^\d+[.)]\s+(.+)$/
const HR_RE = /^(?:---+|\*\*\*+|___+)$/

function splitTableRow(line: string): string[] {
  let trimmed = line.trim()
  if (trimmed.startsWith('|')) trimmed = trimmed.slice(1)
  if (trimmed.endsWith('|') && !trimmed.endsWith('\\|')) trimmed = trimmed.slice(0, -1)
  const cells: string[] = []
  let current = ''
  for (let i = 0; i < trimmed.length; i++) {
    const ch = trimmed[i]!
    if (ch === '\\' && trimmed[i + 1] === '|') {
      current += '|'
      i += 1
      continue
    }
    if (ch === '|') {
      cells.push(current.trim())
      current = ''
      continue
    }
    current += ch
  }
  cells.push(current.trim())
  return cells
}

function parseTableDivider(line: string, expectedCols: number): MarkdownTableAlign[] | null {
  if (!line.includes('-')) return null
  const cells = splitTableRow(line)
  if (cells.length < 2 || cells.length !== expectedCols) return null
  const aligns: MarkdownTableAlign[] = []
  for (const raw of cells) {
    const cell = raw.replace(/\s+/g, '')
    if (!TABLE_DIVIDER_CELL_RE.test(cell)) return null
    const left = cell.startsWith(':')
    const right = cell.endsWith(':')
    if (left && right) aligns.push('center')
    else if (right) aligns.push('right')
    else aligns.push('left')
  }
  return aligns
}

function isBlockBoundary(lines: readonly string[], idx: number): boolean {
  const trimmed = (lines[idx] ?? '').trim()
  if (!trimmed) return true
  if (trimmed.startsWith('```') || trimmed.startsWith('~~~')) return true
  if (/^#{1,4}\s+/.test(trimmed)) return true
  if (trimmed.startsWith('>')) return true
  if (HR_RE.test(trimmed)) return true
  if (TASK_ITEM_RE.test(trimmed) || UNORDERED_ITEM_RE.test(trimmed) || ORDERED_ITEM_RE.test(trimmed)) {
    return true
  }
  if (trimmed.includes('|') && idx + 1 < lines.length) {
    const headerCells = splitTableRow(trimmed)
    if (headerCells.length >= 2 && parseTableDivider((lines[idx + 1] ?? '').trim(), headerCells.length)) {
      return true
    }
  }
  return false
}

/**
 * Parses GFM-Lite Markdown into structured block nodes:
 * headings, fenced code blocks, blockquotes, pipe tables, task lists,
 * ordered/unordered lists, horizontal rules, and paragraphs.
 */
export function parseMarkdownBlocks(content: string): MarkdownBlock[] {
  const lines = content.replace(/\r\n/g, '\n').split('\n')
  const blocks: MarkdownBlock[] = []
  let idx = 0

  while (idx < lines.length) {
    const raw = lines[idx] ?? ''
    const trimmed = raw.trim()

    if (!trimmed) {
      idx += 1
      continue
    }

    // Fenced code block (``` or ~~~)
    const fenceMatch = /^(`{3,}|~{3,})\s*([^\s`~]*)/.exec(trimmed)
    if (fenceMatch) {
      const fenceChar = fenceMatch[1]![0]!
      const fenceLen = fenceMatch[1]!.length
      const lang = fenceMatch[2]?.trim() || undefined
      const codeLines: string[] = []
      idx += 1
      while (idx < lines.length) {
        const candidate = (lines[idx] ?? '').trim()
        if (
          candidate.length >= fenceLen &&
          candidate.split('').every((ch) => ch === fenceChar)
        ) {
          idx += 1
          break
        }
        codeLines.push(lines[idx] ?? '')
        idx += 1
      }
      blocks.push({ type: 'code', language: lang, code: codeLines.join('\n') })
      continue
    }

    // Heading (# .. ####)
    const headingMatch = /^(#{1,4})\s+(.+?)\s*#*$/.exec(trimmed)
    if (headingMatch) {
      const level = Math.min(4, Math.max(1, headingMatch[1]!.length)) as 1 | 2 | 3 | 4
      blocks.push({ type: 'heading', level, text: headingMatch[2]!.trim() })
      idx += 1
      continue
    }

    // Horizontal rule
    if (HR_RE.test(trimmed)) {
      blocks.push({ type: 'hr' })
      idx += 1
      continue
    }

    // GFM Pipe Table
    if (trimmed.includes('|') && idx + 1 < lines.length) {
      const headers = splitTableRow(trimmed)
      const alignments =
        headers.length >= 2
          ? parseTableDivider((lines[idx + 1] ?? '').trim(), headers.length)
          : null
      if (alignments) {
        idx += 2
        const rows: string[][] = []
        while (idx < lines.length) {
          const rowLine = (lines[idx] ?? '').trim()
          if (!rowLine || !rowLine.includes('|')) break
          const parsed = splitTableRow(rowLine)
          const normalizedRow = Array.from({ length: headers.length }, (_, col) => parsed[col] ?? '')
          rows.push(normalizedRow)
          idx += 1
        }
        blocks.push({ type: 'table', headers, alignments, rows })
        continue
      }
    }

    // Blockquote
    if (trimmed.startsWith('>')) {
      const quoteLines: string[] = []
      while (idx < lines.length && (lines[idx] ?? '').trim().startsWith('>')) {
        quoteLines.push((lines[idx] ?? '').trim().replace(/^>\s?/, ''))
        idx += 1
      }
      blocks.push({ type: 'blockquote', lines: quoteLines })
      continue
    }

    // Task list (- [x] / - [ ])
    if (TASK_ITEM_RE.test(trimmed)) {
      const items: { checked: boolean; text: string }[] = []
      while (idx < lines.length) {
        const m = TASK_ITEM_RE.exec((lines[idx] ?? '').trim())
        if (!m) break
        items.push({ checked: m[1]!.toLowerCase() === 'x', text: m[2]!.trim() })
        idx += 1
      }
      blocks.push({ type: 'task-list', items })
      continue
    }

    // Unordered list
    if (UNORDERED_ITEM_RE.test(trimmed)) {
      const items: string[] = []
      while (idx < lines.length) {
        const lineTrimmed = (lines[idx] ?? '').trim()
        if (TASK_ITEM_RE.test(lineTrimmed)) break
        const m = UNORDERED_ITEM_RE.exec(lineTrimmed)
        if (!m) break
        items.push(m[1]!.trim())
        idx += 1
      }
      blocks.push({ type: 'list', ordered: false, items })
      continue
    }

    // Ordered list
    if (ORDERED_ITEM_RE.test(trimmed)) {
      const items: string[] = []
      while (idx < lines.length) {
        const m = ORDERED_ITEM_RE.exec((lines[idx] ?? '').trim())
        if (!m) break
        items.push(m[1]!.trim())
        idx += 1
      }
      blocks.push({ type: 'list', ordered: true, items })
      continue
    }

    // Paragraph (coalesce contiguous non-boundary lines)
    const paraLines: string[] = [trimmed]
    idx += 1
    while (idx < lines.length && !isBlockBoundary(lines, idx)) {
      paraLines.push((lines[idx] ?? '').trim())
      idx += 1
    }
    blocks.push({ type: 'paragraph', text: paraLines.join(' ') })
  }

  return blocks
}

const INLINE_TOKEN_SOURCE =
  '`([^`]+)`|\\[([^\\]]+)\\]\\(([^)\\s]+)\\)|\\*\\*([^*]+)\\*\\*|__([^_]+)__|~~([^~]+)~~|\\*([^*\\n]+)\\*'

/**
 * Parses inline GFM formatting (`code`, `**bold**`, `*italic*`, `~~strike~~`, `[label](url)`).
 * Links are strictly validated against `sanitizeMarkdownHref` (disallowing `javascript:` etc.);
 * unsafe links degrade safely to plain text.
 */
export function parseMarkdownInline(text: string, depth = 0): MarkdownInlineToken[] {
  if (!text) return []
  if (depth > 3) return [{ type: 'text', text }]

  const tokens: MarkdownInlineToken[] = []
  const re = new RegExp(INLINE_TOKEN_SOURCE, 'g')
  let lastIndex = 0
  let match: RegExpExecArray | null

  while ((match = re.exec(text)) !== null) {
    if (match.index > lastIndex) {
      tokens.push({ type: 'text', text: text.slice(lastIndex, match.index) })
    }

    if (match[1] !== undefined) {
      tokens.push({ type: 'code', text: match[1] })
    } else if (match[2] !== undefined && match[3] !== undefined) {
      const safeHref = sanitizeMarkdownHref(match[3])
      if (safeHref) {
        tokens.push({ type: 'link', label: match[2], href: safeHref })
      } else {
        tokens.push({ type: 'text', text: match[2] })
      }
    } else if (match[4] !== undefined || match[5] !== undefined) {
      const inner = match[4] ?? match[5] ?? ''
      tokens.push({ type: 'bold', children: parseMarkdownInline(inner, depth + 1) })
    } else if (match[6] !== undefined) {
      tokens.push({ type: 'strike', children: parseMarkdownInline(match[6], depth + 1) })
    } else if (match[7] !== undefined) {
      tokens.push({ type: 'italic', children: parseMarkdownInline(match[7], depth + 1) })
    }

    lastIndex = re.lastIndex
  }

  if (lastIndex < text.length) {
    tokens.push({ type: 'text', text: text.slice(lastIndex) })
  }

  return tokens
}
