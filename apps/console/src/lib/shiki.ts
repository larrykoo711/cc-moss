import type { HighlighterCore, LanguageInput, ThemeInput, ThemedToken } from 'shiki/core'

export type ShikiThemeMode = 'light' | 'dark'

export type ShikiLangId =
  | 'typescript'
  | 'tsx'
  | 'javascript'
  | 'jsx'
  | 'rust'
  | 'python'
  | 'go'
  | 'swift'
  | 'json'
  | 'jsonc'
  | 'yaml'
  | 'toml'
  | 'markdown'
  | 'html'
  | 'css'
  | 'scss'
  | 'bash'
  | 'sql'
  | 'java'
  | 'kotlin'
  | 'c'
  | 'cpp'
  | 'csharp'
  | 'php'
  | 'ruby'
  | 'graphql'
  | 'xml'
  | 'diff'
  | 'dockerfile'
  | 'ini'
  | 'csv'

export interface ShikiToken {
  content: string
  color?: string
  fontStyle?: number
}

export type ShikiTokenLine = readonly ShikiToken[]

/**
 * Guardrails so extremely large files never block the main thread during tokenization.
 */
export const SHIKI_MAX_HIGHLIGHT_CHARS = 180_000
export const SHIKI_MAX_HIGHLIGHT_LINES = 3500

const THEME_NAME_BY_MODE: Record<ShikiThemeMode, 'github-light' | 'github-dark-dimmed'> = {
  light: 'github-light',
  dark: 'github-dark-dimmed',
}

const THEME_LOADERS: Record<'github-light' | 'github-dark-dimmed', () => Promise<ThemeInput>> = {
  'github-light': () => import('shiki/themes/github-light.mjs'),
  'github-dark-dimmed': () => import('shiki/themes/github-dark-dimmed.mjs'),
}

/**
 * Curated explicit dynamic import map (~31 common languages).
 * Never import `shiki/langs` or `shiki/themes` barrels so Vite only emits
 * these lazy grammar chunks into `dist/assets/`.
 */
const LANG_LOADERS: Record<ShikiLangId, () => Promise<LanguageInput>> = {
  typescript: () => import('shiki/langs/typescript.mjs'),
  tsx: () => import('shiki/langs/tsx.mjs'),
  javascript: () => import('shiki/langs/javascript.mjs'),
  jsx: () => import('shiki/langs/jsx.mjs'),
  rust: () => import('shiki/langs/rust.mjs'),
  python: () => import('shiki/langs/python.mjs'),
  go: () => import('shiki/langs/go.mjs'),
  swift: () => import('shiki/langs/swift.mjs'),
  json: () => import('shiki/langs/json.mjs'),
  jsonc: () => import('shiki/langs/jsonc.mjs'),
  yaml: () => import('shiki/langs/yaml.mjs'),
  toml: () => import('shiki/langs/toml.mjs'),
  markdown: () => import('shiki/langs/markdown.mjs'),
  html: () => import('shiki/langs/html.mjs'),
  css: () => import('shiki/langs/css.mjs'),
  scss: () => import('shiki/langs/scss.mjs'),
  bash: () => import('shiki/langs/bash.mjs'),
  sql: () => import('shiki/langs/sql.mjs'),
  java: () => import('shiki/langs/java.mjs'),
  kotlin: () => import('shiki/langs/kotlin.mjs'),
  c: () => import('shiki/langs/c.mjs'),
  cpp: () => import('shiki/langs/cpp.mjs'),
  csharp: () => import('shiki/langs/csharp.mjs'),
  php: () => import('shiki/langs/php.mjs'),
  ruby: () => import('shiki/langs/ruby.mjs'),
  graphql: () => import('shiki/langs/graphql.mjs'),
  xml: () => import('shiki/langs/xml.mjs'),
  diff: () => import('shiki/langs/diff.mjs'),
  dockerfile: () => import('shiki/langs/dockerfile.mjs'),
  ini: () => import('shiki/langs/ini.mjs'),
  csv: () => import('shiki/langs/csv.mjs'),
}

const LANG_ALIAS_MAP: Readonly<Record<string, ShikiLangId>> = {
  typescript: 'typescript',
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  tsx: 'tsx',
  javascript: 'javascript',
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  jsx: 'jsx',
  rust: 'rust',
  rs: 'rust',
  python: 'python',
  py: 'python',
  pyi: 'python',
  go: 'go',
  golang: 'go',
  swift: 'swift',
  json: 'json',
  jsonl: 'json',
  ndjson: 'json',
  jsonc: 'jsonc',
  yaml: 'yaml',
  yml: 'yaml',
  toml: 'toml',
  markdown: 'markdown',
  md: 'markdown',
  mdx: 'markdown',
  html: 'html',
  htm: 'html',
  css: 'css',
  scss: 'scss',
  sass: 'scss',
  bash: 'bash',
  sh: 'bash',
  zsh: 'bash',
  shell: 'bash',
  shellscript: 'bash',
  sql: 'sql',
  java: 'java',
  kotlin: 'kotlin',
  kt: 'kotlin',
  kts: 'kotlin',
  c: 'c',
  h: 'c',
  cpp: 'cpp',
  'c++': 'cpp',
  hpp: 'cpp',
  hh: 'cpp',
  cc: 'cpp',
  cxx: 'cpp',
  csharp: 'csharp',
  cs: 'csharp',
  'c#': 'csharp',
  php: 'php',
  ruby: 'ruby',
  rb: 'ruby',
  graphql: 'graphql',
  gql: 'graphql',
  xml: 'xml',
  svg: 'xml',
  plist: 'xml',
  diff: 'diff',
  patch: 'diff',
  dockerfile: 'dockerfile',
  docker: 'dockerfile',
  ini: 'ini',
  env: 'ini',
  dotenv: 'ini',
  conf: 'ini',
  cfg: 'ini',
  properties: 'ini',
  csv: 'csv',
  tsv: 'csv',
}

const LANG_DISPLAY_LABELS: Readonly<Record<ShikiLangId, string>> = {
  typescript: 'TypeScript',
  tsx: 'TSX',
  javascript: 'JavaScript',
  jsx: 'JSX',
  rust: 'Rust',
  python: 'Python',
  go: 'Go',
  swift: 'Swift',
  json: 'JSON',
  jsonc: 'JSONC',
  yaml: 'YAML',
  toml: 'TOML',
  markdown: 'Markdown',
  html: 'HTML',
  css: 'CSS',
  scss: 'SCSS',
  bash: 'Shell',
  sql: 'SQL',
  java: 'Java',
  kotlin: 'Kotlin',
  c: 'C',
  cpp: 'C++',
  csharp: 'C#',
  php: 'PHP',
  ruby: 'Ruby',
  graphql: 'GraphQL',
  xml: 'XML',
  diff: 'Diff',
  dockerfile: 'Dockerfile',
  ini: 'INI',
  csv: 'CSV',
}

const SPECIAL_FILENAME_MAP: Readonly<Record<string, ShikiLangId>> = {
  dockerfile: 'dockerfile',
  '.env': 'ini',
  '.env.local': 'ini',
  '.env.example': 'ini',
  '.bashrc': 'bash',
  '.zshrc': 'bash',
  '.profile': 'bash',
  '.zprofile': 'bash',
  'cargo.lock': 'toml',
  'tsconfig.json': 'jsonc',
  'jsconfig.json': 'jsonc',
}

/**
 * Resolve any language tag or file extension alias into a curated Shiki language ID.
 */
export function normalizeShikiLanguage(raw?: string | null): ShikiLangId | null {
  if (!raw) return null
  const cleaned = raw.trim().toLowerCase().replace(/^\./, '')
  if (!cleaned) return null
  return LANG_ALIAS_MAP[cleaned] ?? null
}

/**
 * Infer a curated Shiki language ID from a filename and optional MIME type.
 */
export function inferCodeLanguageFromFilename(
  filename?: string | null,
  mimeType?: string | null,
): ShikiLangId | null {
  if (filename) {
    const base = filename.split('/').pop()?.trim().toLowerCase() ?? ''
    if (base) {
      if (SPECIAL_FILENAME_MAP[base]) {
        return SPECIAL_FILENAME_MAP[base]
      }
      if (base.startsWith('dockerfile.')) {
        return 'dockerfile'
      }
      if (base.startsWith('.env.')) {
        return 'ini'
      }
      const dot = base.lastIndexOf('.')
      if (dot > 0 && dot < base.length - 1) {
        const ext = base.slice(dot + 1)
        const byExt = normalizeShikiLanguage(ext)
        if (byExt) return byExt
      }
    }
  }

  const mime = (mimeType ?? '').trim().toLowerCase().split(';')[0] ?? ''
  if (!mime) return null
  if (mime === 'application/json' || mime.endsWith('+json')) return 'json'
  if (mime === 'text/markdown') return 'markdown'
  if (mime === 'text/html') return 'html'
  if (mime === 'text/css') return 'css'
  if (mime === 'text/csv' || mime === 'text/tab-separated-values') return 'csv'
  if (mime === 'application/xml' || mime === 'text/xml' || mime === 'image/svg+xml') return 'xml'
  if (mime === 'application/javascript' || mime === 'text/javascript') return 'javascript'
  if (mime === 'application/typescript' || mime === 'text/typescript') return 'typescript'
  if (mime === 'application/x-yaml' || mime === 'text/yaml') return 'yaml'
  if (mime === 'application/toml' || mime === 'text/toml') return 'toml'
  if (mime === 'application/x-sh' || mime === 'text/x-shellscript') return 'bash'
  if (mime === 'application/sql' || mime === 'text/x-sql') return 'sql'
  return null
}

/**
 * Format a concise human-readable language badge label.
 */
export function formatCodeLanguageLabel(
  language?: string | null,
  filename?: string | null,
): string {
  const normalized =
    normalizeShikiLanguage(language) ?? inferCodeLanguageFromFilename(filename)
  if (normalized) {
    return LANG_DISPLAY_LABELS[normalized]
  }
  const trimmedLang = language?.trim()
  if (trimmedLang) {
    return trimmedLang.length <= 4 ? trimmedLang.toUpperCase() : trimmedLang
  }
  if (filename) {
    const dot = filename.lastIndexOf('.')
    if (dot > 0 && dot < filename.length - 1) {
      return filename.slice(dot + 1).toUpperCase()
    }
  }
  return 'Plain Text'
}

/**
 * Fast O(n) check to skip Shiki highlighting when content exceeds safe interactive limits.
 */
export function isTooLargeForShiki(code: string): boolean {
  if (code.length > SHIKI_MAX_HIGHLIGHT_CHARS) return true
  let lineCount = 1
  for (let i = 0; i < code.length; i += 1) {
    if (code.charCodeAt(i) === 10) {
      lineCount += 1
      if (lineCount > SHIKI_MAX_HIGHLIGHT_LINES) return true
    }
  }
  return false
}

let highlighterPromise: Promise<HighlighterCore> | null = null
const loadedThemes = new Set<'github-light' | 'github-dark-dimmed'>()
const themeLoadInFlight = new Map<'github-light' | 'github-dark-dimmed', Promise<void>>()
const loadedLangs = new Set<ShikiLangId>()
const langLoadInFlight = new Map<ShikiLangId, Promise<void>>()

const TOKEN_CACHE_LIMIT = 32
const tokenLruCache = new Map<string, readonly ShikiTokenLine[]>()

function hashContentSample(code: string): string {
  let h = 2166136261
  const len = code.length
  const step = len > 4096 ? Math.floor(len / 512) : 1
  for (let i = 0; i < len; i += step) {
    h ^= code.charCodeAt(i)
    h = Math.imul(h, 16777619)
  }
  return `${len}:${(h >>> 0).toString(36)}`
}

function readCachedTokens(key: string): readonly ShikiTokenLine[] | undefined {
  const hit = tokenLruCache.get(key)
  if (!hit) return undefined
  tokenLruCache.delete(key)
  tokenLruCache.set(key, hit)
  return hit
}

function writeCachedTokens(key: string, lines: readonly ShikiTokenLine[]): void {
  if (tokenLruCache.has(key)) {
    tokenLruCache.delete(key)
  } else if (tokenLruCache.size >= TOKEN_CACHE_LIMIT) {
    const oldest = tokenLruCache.keys().next().value
    if (oldest !== undefined) tokenLruCache.delete(oldest)
  }
  tokenLruCache.set(key, lines)
}

async function getHighlighter(): Promise<HighlighterCore> {
  if (!highlighterPromise) {
    highlighterPromise = Promise.all([
      import('shiki/core'),
      import('shiki/engine/javascript'),
    ]).then(([core, jsEngine]) =>
      core.createHighlighterCore({
        themes: [],
        langs: [],
        engine: jsEngine.createJavaScriptRegexEngine({ forgiving: true }),
      }),
    )
  }
  return highlighterPromise
}

async function ensureThemeLoaded(
  highlighter: HighlighterCore,
  themeName: 'github-light' | 'github-dark-dimmed',
): Promise<void> {
  if (loadedThemes.has(themeName)) return
  const existing = themeLoadInFlight.get(themeName)
  if (existing) return existing

  const task = THEME_LOADERS[themeName]()
    .then((themeMod) => highlighter.loadTheme(themeMod))
    .then(() => {
      loadedThemes.add(themeName)
    })
    .finally(() => {
      themeLoadInFlight.delete(themeName)
    })

  themeLoadInFlight.set(themeName, task)
  return task
}

async function ensureLanguageLoaded(
  highlighter: HighlighterCore,
  langId: ShikiLangId,
): Promise<void> {
  if (loadedLangs.has(langId)) return
  const existing = langLoadInFlight.get(langId)
  if (existing) return existing

  const task = LANG_LOADERS[langId]()
    .then((langMod) => highlighter.loadLanguage(langMod))
    .then(() => {
      loadedLangs.add(langId)
    })
    .finally(() => {
      langLoadInFlight.delete(langId)
    })

  langLoadInFlight.set(langId, task)
  return task
}

function mapTokenLine(line: readonly ThemedToken[]): ShikiTokenLine {
  return line.map((tok) => ({
    content: tok.content,
    color: tok.color,
    fontStyle: tok.fontStyle,
  }))
}

/**
 * Lazily tokenize code with Shiki's pure-JS Regex engine (zero WASM, strict-CSP safe).
 * Returns `null` when the language is unsupported or content exceeds size limits.
 */
export async function tokenizeCode(
  code: string,
  language: string | null | undefined,
  mode: ShikiThemeMode,
): Promise<readonly ShikiTokenLine[] | null> {
  const langId = normalizeShikiLanguage(language)
  if (!langId || !code || isTooLargeForShiki(code)) {
    return null
  }

  const themeName = THEME_NAME_BY_MODE[mode]
  const cacheKey = `${themeName}:${langId}:${hashContentSample(code)}`
  const cached = readCachedTokens(cacheKey)
  if (cached) return cached

  try {
    const highlighter = await getHighlighter()
    await Promise.all([
      ensureThemeLoaded(highlighter, themeName),
      ensureLanguageLoaded(highlighter, langId),
    ])
    const result = highlighter.codeToTokens(code, {
      lang: langId,
      theme: themeName,
    })
    const mapped = result.tokens.map(mapTokenLine)
    writeCachedTokens(cacheKey, mapped)
    return mapped
  } catch {
    return null
  }
}
