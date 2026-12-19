import type {
  DriveAccessScope,
  DriveEntry,
  DriveFileCategory,
  DriveQuotaConfig,
  DriveStorageSegment,
} from '../../components/larry-ui'
import type { SearchPreviewMedia } from '../../larry-ui/console/search-model'
import type {
  DeliverableItem,
  InboxMediaItem,
  InboxResponse,
  SpaceTextChunkResponse,
} from '../../lib/types'

export const SPACE_GALLERY_FOLDER_ID = 'root:gallery'
export const SPACE_INBOX_FOLDER_ID = 'root:inbox'
export const DEFAULT_INBOX_QUOTA_BYTES = 524_288_000
export const MAX_PREVIEW_FETCH_BYTES = 256 * 1024
export const SPACE_CHUNK_INITIAL_BYTES = 64 * 1024
export const SPACE_CHUNK_LOAD_MORE_BYTES = 128 * 1024
export const SPACE_CHUNK_SPOTLIGHT_BYTES = 32 * 1024
export const SPACE_CHUNK_LRU_MAX = 24

export type SpaceTopSection = 'all' | 'gallery' | 'inbox'

export type SpaceFilePreviewKind =
  | 'image'
  | 'video'
  | 'markdown'
  | 'html'
  | 'pdf'
  | 'audio'
  | 'code'
  | 'text'
  | 'binary'

export interface SpaceChunkState {
  content: string
  loadedBytes: number
  nextOffset: number
  totalBytes: number
  hasMore: boolean
  isBinary: boolean
  loading: boolean
  loadingMore: boolean
  error: string | null
}

export interface SpacePreviewData {
  html?: string
  excerpt?: string
}

export interface SpaceEntryMeta {
  id: string
  source: 'gallery' | 'inbox' | 'folder'
  relPath: string
  canonicalPath: string
  previewUrl?: string
  downloadUrl?: string
  isHtml: boolean
  isTextPreviewable: boolean
  sizeBytes: number
  deliverable?: DeliverableItem
  inboxItem?: InboxMediaItem
}

export interface SpaceDriveModel {
  entries: DriveEntry[]
  metaById: Record<string, SpaceEntryMeta>
  quota: DriveQuotaConfig
  stats: {
    galleryCount: number
    inboxCount: number
    totalCount: number
    galleryBytes: number
    inboxBytes: number
  }
}

const IMAGE_EXT_RE = /\.(png|jpe?g|webp|gif|avif|svg|bmp|ico|tiff?)$/i
const VIDEO_EXT_RE = /\.(mp4|m4v|webm|mov|mkv|avi|mpeg|mpg)$/i
const AUDIO_EXT_RE = /\.(mp3|wav|m4a|ogg|flac|aac|opus)$/i
const PDF_EXT_RE = /\.pdf$/i
const MARKDOWN_EXT_RE = /\.(md|markdown|mdx)$/i
const ARCHIVE_EXT_RE = /\.(zip|rar|7z|tar|gz|tgz|bz2|xz|zst|dmg|pkg|iso)$/i
const HTML_EXT_RE = /\.html?$/i
const DOC_EXT_RE = /\.(md|markdown|mdx|txt|pdf|docx?|pptx?|xlsx?|rtf|pages|numbers|key|csv|tsv)$/i
const CODE_EXT_RE =
  /\.(log|json|jsonc|jsonl|xml|toml|ya?ml|ini|conf|cfg|env|rs|ts|tsx|mts|cts|js|jsx|mjs|cjs|css|scss|sass|less|py|sh|bash|zsh|sql|go|rb|java|php|c|h|cpp|hpp|cc|cs|swift|kt|graphql|gql|diff|patch|dockerfile)$/i
const TEXT_PREVIEW_EXT_RE =
  /\.(md|markdown|mdx|txt|log|json|jsonc|jsonl|xml|toml|ya?ml|ini|conf|cfg|env|csv|tsv|rs|ts|tsx|mts|cts|js|jsx|mjs|cjs|css|scss|py|sh|bash|zsh|sql|go|rb|java|php|c|h|cpp|hpp|cc|cs|swift|kt|graphql|gql|diff|patch|dockerfile)$/i

const SPACE_EXT_LANG_MAP: Readonly<Record<string, string>> = {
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
  rs: 'rust',
  rust: 'rust',
  py: 'python',
  python: 'python',
  go: 'go',
  swift: 'swift',
  json: 'json',
  jsonl: 'json',
  jsonc: 'jsonc',
  yaml: 'yaml',
  yml: 'yaml',
  toml: 'toml',
  md: 'markdown',
  markdown: 'markdown',
  mdx: 'markdown',
  html: 'html',
  htm: 'html',
  css: 'css',
  scss: 'scss',
  sass: 'scss',
  bash: 'bash',
  sh: 'bash',
  zsh: 'bash',
  sql: 'sql',
  java: 'java',
  kt: 'kotlin',
  kotlin: 'kotlin',
  c: 'c',
  h: 'c',
  cpp: 'cpp',
  hpp: 'cpp',
  cc: 'cpp',
  cs: 'csharp',
  php: 'php',
  rb: 'ruby',
  ruby: 'ruby',
  graphql: 'graphql',
  gql: 'graphql',
  xml: 'xml',
  svg: 'xml',
  diff: 'diff',
  patch: 'diff',
  dockerfile: 'dockerfile',
  ini: 'ini',
  conf: 'ini',
  cfg: 'ini',
  env: 'ini',
  csv: 'csv',
  tsv: 'csv',
}

const SPACE_LANG_LABEL_MAP: Readonly<Record<string, string>> = {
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

export function inferSpaceCodeLanguage(filename: string, mime?: string): string | null {
  const base = filename.split('/').pop()?.trim().toLowerCase() ?? ''
  if (base === 'dockerfile' || base.startsWith('dockerfile.')) return 'dockerfile'
  if (base === '.env' || base.startsWith('.env.')) return 'ini'
  if (base === '.bashrc' || base === '.zshrc' || base === '.profile') return 'bash'
  if (base === 'cargo.lock') return 'toml'
  if (base === 'tsconfig.json' || base === 'jsconfig.json') return 'jsonc'

  const dot = base.lastIndexOf('.')
  if (dot > 0 && dot < base.length - 1) {
    const ext = base.slice(dot + 1)
    if (SPACE_EXT_LANG_MAP[ext]) return SPACE_EXT_LANG_MAP[ext]
  }

  const m = (mime ?? '').trim().toLowerCase().split(';')[0] ?? ''
  if (m === 'application/json' || m.endsWith('+json')) return 'json'
  if (m === 'text/markdown') return 'markdown'
  if (m === 'text/html') return 'html'
  if (m === 'text/css') return 'css'
  if (m === 'text/csv') return 'csv'
  if (m === 'application/xml' || m === 'text/xml') return 'xml'
  if (m === 'application/javascript' || m === 'text/javascript') return 'javascript'
  if (m === 'application/typescript' || m === 'text/typescript') return 'typescript'
  if (m === 'text/yaml' || m === 'application/x-yaml') return 'yaml'
  if (m === 'text/toml' || m === 'application/toml') return 'toml'
  if (m === 'text/x-shellscript' || m === 'application/x-sh') return 'bash'
  if (m === 'application/sql' || m === 'text/x-sql') return 'sql'
  return null
}

export function formatSpaceLanguageLabel(
  filename: string,
  mime?: string,
  fallback = '文件',
): string {
  const lang = inferSpaceCodeLanguage(filename, mime)
  if (lang && SPACE_LANG_LABEL_MAP[lang]) {
    return SPACE_LANG_LABEL_MAP[lang]
  }
  const m = (mime ?? '').trim().toLowerCase().split(';')[0] ?? ''
  if (m === 'application/pdf' || PDF_EXT_RE.test(filename)) return 'PDF'
  if (m.startsWith('audio/') || AUDIO_EXT_RE.test(filename)) return '音频'
  if (m.startsWith('video/') || VIDEO_EXT_RE.test(filename)) return '视频'
  if (m.startsWith('image/') || IMAGE_EXT_RE.test(filename)) return '图片'
  const dot = filename.lastIndexOf('.')
  if (dot > 0 && dot < filename.length - 1) {
    const ext = filename.slice(dot + 1).toUpperCase()
    if (ext === 'LOG') return 'Log'
    if (ext === 'TXT') return 'Plain Text'
    return ext
  }
  return fallback
}

/**
 * Deterministic preview classification for every Space file.
 * Only `'image'` and `'video'` route to `MediaLightbox`; every other file routes to `SpaceFileDrawer`.
 */
export function resolveSpacePreviewKind(
  entry: Pick<DriveEntry, 'kind' | 'name' | 'category' | 'mimeType'>,
): SpaceFilePreviewKind {
  if (entry.kind !== 'file') return 'binary'
  const name = entry.name
  const mime = (entry.mimeType ?? '').trim().toLowerCase().split(';')[0] ?? ''

  if (entry.category === 'image' || mime.startsWith('image/') || IMAGE_EXT_RE.test(name)) {
    return 'image'
  }
  if (entry.category === 'video' || mime.startsWith('video/') || VIDEO_EXT_RE.test(name)) {
    return 'video'
  }
  if (isHtmlFilenameOrMime(name, mime)) {
    return 'html'
  }
  if (mime === 'application/pdf' || PDF_EXT_RE.test(name)) {
    return 'pdf'
  }
  if (mime.startsWith('audio/') || AUDIO_EXT_RE.test(name)) {
    return 'audio'
  }
  if (mime === 'text/markdown' || MARKDOWN_EXT_RE.test(name)) {
    return 'markdown'
  }
  if (
    entry.category === 'code' ||
    CODE_EXT_RE.test(name) ||
    inferSpaceCodeLanguage(name, mime) !== null
  ) {
    return 'code'
  }
  if (isTextPreviewableFile(name, mime)) {
    return 'text'
  }
  return 'binary'
}

/**
 * Strict viewer routing guard: ONLY images & videos open in `MediaLightbox`.
 */
export function isVisualLightboxEntry(
  entry: Pick<DriveEntry, 'kind' | 'name' | 'category' | 'mimeType'>,
): boolean {
  if (entry.kind !== 'file') return false
  const kind = resolveSpacePreviewKind(entry)
  return kind === 'image' || kind === 'video'
}

export function resolveSpaceChunkScope(
  meta?: Pick<SpaceEntryMeta, 'source'>,
): 'outbox' | 'inbox' | null {
  if (!meta) return null
  if (meta.source === 'gallery') return 'outbox'
  if (meta.source === 'inbox') return 'inbox'
  return null
}

export function supportsSpaceTextChunk(
  entry: Pick<DriveEntry, 'kind' | 'name' | 'category' | 'mimeType'>,
  meta?: Pick<SpaceEntryMeta, 'source' | 'relPath'>,
): boolean {
  if (entry.kind !== 'file') return false
  if (!meta || !resolveSpaceChunkScope(meta) || !meta.relPath) return false
  const kind = resolveSpacePreviewKind(entry)
  return kind === 'markdown' || kind === 'html' || kind === 'code' || kind === 'text'
}

export function mergeSpaceChunkResponse(
  prev: SpaceChunkState | undefined,
  chunk: SpaceTextChunkResponse,
  mode: 'replace' | 'append',
): SpaceChunkState {
  if (chunk.is_binary) {
    return {
      content: '',
      loadedBytes: 0,
      nextOffset: 0,
      totalBytes: chunk.total_bytes,
      hasMore: false,
      isBinary: true,
      loading: false,
      loadingMore: false,
      error: null,
    }
  }
  const content = mode === 'append' && prev ? `${prev.content}${chunk.content}` : chunk.content
  const loadedBytes =
    mode === 'append' && prev
      ? Math.max(prev.loadedBytes + chunk.bytes_read, chunk.next_offset)
      : Math.max(chunk.bytes_read, chunk.next_offset)
  return {
    content,
    loadedBytes,
    nextOffset: chunk.next_offset,
    totalBytes: Math.max(chunk.total_bytes, loadedBytes),
    hasMore: chunk.has_more,
    isBinary: false,
    loading: false,
    loadingMore: false,
    error: null,
  }
}

export function upsertSpaceChunkLru(
  cache: Readonly<Record<string, SpaceChunkState>>,
  order: readonly string[],
  key: string,
  value: SpaceChunkState,
  maxEntries = SPACE_CHUNK_LRU_MAX,
  pinnedKey?: string | null,
): { cache: Record<string, SpaceChunkState>; order: string[] } {
  const nextCache: Record<string, SpaceChunkState> = { ...cache, [key]: value }
  const nextOrder = order.filter((k) => k !== key)
  nextOrder.push(key)

  while (nextOrder.length > maxEntries) {
    const evictIdx = nextOrder.findIndex((k) => k !== key && k !== pinnedKey && !nextCache[k]?.loading)
    if (evictIdx === -1) break
    const [evicted] = nextOrder.splice(evictIdx, 1)
    if (evicted) {
      delete nextCache[evicted]
    }
  }

  return { cache: nextCache, order: nextOrder }
}

export function computeChunkProgressPct(loadedBytes: number, totalBytes: number): number {
  if (!Number.isFinite(totalBytes) || totalBytes <= 0) return 100
  if (!Number.isFinite(loadedBytes) || loadedBytes <= 0) return 0
  return Math.max(0, Math.min(100, Math.round((loadedBytes / totalBytes) * 100)))
}

export function isOwnerScope(scope: string): boolean {
  return scope.trim().toLowerCase() === 'owner'
}

export function formatInboxOwner(scope: string): string {
  const trimmed = scope.trim()
  if (!trimmed || isOwnerScope(trimmed)) return 'Owner 私聊'
  if (trimmed.startsWith('channel:')) {
    return trimmed.slice('channel:'.length)
  }
  return trimmed
}

export function inferDriveCategory(
  filename: string,
  mimeOrKind?: string,
): DriveFileCategory {
  const lower = filename.toLowerCase()
  const hint = (mimeOrKind ?? '').trim().toLowerCase().split(';')[0] ?? ''

  if (hint === 'image' || hint.startsWith('image/') || IMAGE_EXT_RE.test(lower)) {
    return 'image'
  }
  if (hint === 'video' || hint.startsWith('video/') || VIDEO_EXT_RE.test(lower)) {
    return 'video'
  }
  if (
    hint === 'html' ||
    hint === 'text/html' ||
    HTML_EXT_RE.test(lower) ||
    hint === 'md' ||
    hint === 'canvas' ||
    hint === 'text/markdown' ||
    hint === 'application/pdf' ||
    DOC_EXT_RE.test(lower)
  ) {
    return 'document'
  }
  if (
    hint.includes('zip') ||
    hint.includes('gzip') ||
    hint.includes('tar') ||
    hint.includes('rar') ||
    hint.includes('7z') ||
    ARCHIVE_EXT_RE.test(lower)
  ) {
    return 'archive'
  }
  if (
    hint.includes('json') ||
    hint.includes('javascript') ||
    hint.includes('typescript') ||
    hint.includes('xml') ||
    hint.includes('yaml') ||
    hint.includes('sql') ||
    CODE_EXT_RE.test(lower)
  ) {
    return 'code'
  }
  if (hint.startsWith('text/')) {
    return 'document'
  }
  return 'other'
}

export function inferDeliverableMime(filename: string, kind: string): string {
  const lower = filename.toLowerCase()
  const k = kind.trim().toLowerCase()

  if (k === 'html' || HTML_EXT_RE.test(lower)) return 'text/html'
  if (k === 'md' || k === 'canvas' || /\.(md|markdown|mdx)$/.test(lower)) return 'text/markdown'
  if (/\.png$/.test(lower)) return 'image/png'
  if (/\.jpe?g$/.test(lower)) return 'image/jpeg'
  if (/\.webp$/.test(lower)) return 'image/webp'
  if (/\.gif$/.test(lower)) return 'image/gif'
  if (/\.svg$/.test(lower)) return 'image/svg+xml'
  if (/\.pdf$/.test(lower)) return 'application/pdf'
  if (/\.mp4$|\.m4v$/.test(lower)) return 'video/mp4'
  if (/\.webm$/.test(lower)) return 'video/webm'
  if (/\.mov$/.test(lower)) return 'video/quicktime'
  if (/\.mp3$/.test(lower)) return 'audio/mpeg'
  if (/\.wav$/.test(lower)) return 'audio/wav'
  if (/\.m4a$/.test(lower)) return 'audio/mp4'
  if (/\.ogg$|\.opus$/.test(lower)) return 'audio/ogg'
  if (/\.flac$/.test(lower)) return 'audio/flac'
  if (/\.aac$/.test(lower)) return 'audio/aac'
  if (/\.jsonc?$/.test(lower) || /\.jsonl$/.test(lower)) return 'application/json'
  if (/\.ya?ml$/.test(lower)) return 'text/yaml'
  if (/\.toml$/.test(lower)) return 'text/toml'
  if (/\.(ts|tsx|mts|cts)$/.test(lower)) return 'text/typescript'
  if (/\.(js|jsx|mjs|cjs)$/.test(lower)) return 'text/javascript'
  if (/\.rs$/.test(lower)) return 'text/x-rust'
  if (/\.py$/.test(lower)) return 'text/x-python'
  if (/\.go$/.test(lower)) return 'text/x-go'
  if (/\.csv$/.test(lower)) return 'text/csv'
  if (/\.(txt|log)$/.test(lower)) return 'text/plain'
  if (/\.zip$/.test(lower)) return 'application/zip'
  if (k === 'image') return 'image/png'
  return 'application/octet-stream'
}

export function isHtmlFilenameOrMime(filename: string, mime?: string): boolean {
  const m = (mime ?? '').toLowerCase().split(';')[0] ?? ''
  return m === 'text/html' || HTML_EXT_RE.test(filename)
}

export function isTextPreviewableFile(filename: string, mime?: string): boolean {
  if (isHtmlFilenameOrMime(filename, mime)) return false
  const m = (mime ?? '').toLowerCase().split(';')[0] ?? ''
  if (
    m.startsWith('text/') ||
    m === 'application/json' ||
    m === 'application/xml' ||
    m === 'application/javascript' ||
    m === 'application/typescript'
  ) {
    return true
  }
  const base = filename.split('/').pop()?.trim().toLowerCase() ?? ''
  if (base === 'dockerfile' || base.startsWith('dockerfile.') || base === '.env' || base.startsWith('.env.')) {
    return true
  }
  return TEXT_PREVIEW_EXT_RE.test(filename)
}

export function appendDownloadQuery(url: string): string {
  if (!url) return url
  if (/[?&]download=1(?:&|$)/.test(url)) return url
  return `${url}${url.includes('?') ? '&' : '?'}download=1`
}

/**
 * Derive a structured `SearchPreviewMedia` payload for `SpotlightPreviewPane` (larry-ui v3.11.6)
 * so every browser-previewable file in Space (image, video, audio, PDF, HTML, Markdown, code)
 * renders an interactive live preview directly in the Spotlight right pane.
 */
export function buildSpaceSpotlightMedia(entry: DriveEntry): SearchPreviewMedia | undefined {
  if (entry.kind !== 'file') return undefined
  const mime = (entry.mimeType ?? '').toLowerCase().split(';')[0] ?? ''
  const name = entry.name

  if (entry.html) {
    return {
      kind: 'html',
      content: entry.html,
      alt: name,
      mimeType: entry.mimeType ?? 'text/html',
    }
  }

  if (entry.category === 'image' || mime.startsWith('image/') || IMAGE_EXT_RE.test(name)) {
    const src = entry.src ?? entry.thumbnailUrl
    if (src) {
      return { kind: 'image', src, alt: name, mimeType: entry.mimeType }
    }
  }

  if (mime.startsWith('audio/') || AUDIO_EXT_RE.test(name)) {
    if (entry.src) {
      return { kind: 'audio', src: entry.src, alt: name, mimeType: entry.mimeType }
    }
  }

  if (entry.category === 'video' || mime.startsWith('video/') || VIDEO_EXT_RE.test(name)) {
    if (entry.src) {
      return {
        kind: 'video',
        src: entry.src,
        poster: entry.thumbnailUrl,
        alt: name,
        mimeType: entry.mimeType,
      }
    }
    if (entry.thumbnailUrl) {
      return { kind: 'image', src: entry.thumbnailUrl, alt: name, mimeType: entry.mimeType }
    }
  }

  if (mime === 'application/pdf' || PDF_EXT_RE.test(name)) {
    if (entry.src) {
      return {
        kind: 'pdf',
        src: entry.src,
        alt: name,
        mimeType: entry.mimeType ?? 'application/pdf',
      }
    }
    if (entry.thumbnailUrl) {
      return { kind: 'image', src: entry.thumbnailUrl, alt: name, mimeType: entry.mimeType }
    }
  }

  if (mime === 'text/html' || HTML_EXT_RE.test(name)) {
    if (entry.src) {
      return {
        kind: 'html',
        src: entry.src,
        alt: name,
        mimeType: entry.mimeType ?? 'text/html',
      }
    }
  }

  if ((mime === 'text/markdown' || MARKDOWN_EXT_RE.test(name)) && entry.excerpt) {
    return {
      kind: 'markdown',
      content: entry.excerpt,
      language: 'Markdown',
      alt: name,
      mimeType: entry.mimeType,
    }
  }

  if (
    (entry.category === 'code' ||
      CODE_EXT_RE.test(name) ||
      mime === 'application/json' ||
      mime === 'application/xml' ||
      mime === 'text/xml' ||
      mime === 'text/csv' ||
      mime === 'text/plain') &&
    entry.excerpt
  ) {
    const ext = name.includes('.') ? name.slice(name.lastIndexOf('.') + 1).toUpperCase() : undefined
    return {
      kind: 'code',
      content: entry.excerpt,
      language: ext,
      alt: name,
      mimeType: entry.mimeType,
    }
  }

  if (entry.thumbnailUrl) {
    return { kind: 'image', src: entry.thumbnailUrl, alt: name, mimeType: entry.mimeType }
  }

  return undefined
}

function normalizeRelPath(raw: string): string {
  return raw
    .replaceAll('\\', '/')
    .split('/')
    .filter((seg) => seg.length > 0 && seg !== '.' && seg !== '..')
    .join('/')
}

function parseIsoMs(iso: string | undefined): number {
  if (!iso) return 0
  const parsed = Date.parse(iso)
  return Number.isFinite(parsed) ? parsed : 0
}

function formatDimensions(width?: number | null, height?: number | null): string | undefined {
  if (
    typeof width === 'number' &&
    typeof height === 'number' &&
    Number.isFinite(width) &&
    Number.isFinite(height) &&
    width > 0 &&
    height > 0
  ) {
    return `${Math.round(width)} × ${Math.round(height)}`
  }
  return undefined
}

export function resolveSpaceTopSection(folderId: string | null): SpaceTopSection {
  if (folderId === null) return 'all'
  if (folderId === SPACE_GALLERY_FOLDER_ID || folderId.startsWith('dir:gallery:')) {
    return 'gallery'
  }
  if (folderId === SPACE_INBOX_FOLDER_ID || folderId.startsWith('dir:inbox:')) {
    return 'inbox'
  }
  return 'all'
}

export function resolveInitialSpaceFolderId(param: string | null | undefined): string | null {
  if (!param) return null
  const trimmed = param.trim()
  if (!trimmed) return null
  if (trimmed === 'gallery' || trimmed === SPACE_GALLERY_FOLDER_ID) {
    return SPACE_GALLERY_FOLDER_ID
  }
  if (trimmed === 'inbox' || trimmed === SPACE_INBOX_FOLDER_ID) {
    return SPACE_INBOX_FOLDER_ID
  }
  if (trimmed.startsWith('dir:inbox:') || trimmed.startsWith('dir:gallery:')) {
    return trimmed
  }
  return null
}

export function serializeSpaceFolderParam(folderId: string | null): string | null {
  if (folderId === null) return null
  if (folderId === SPACE_GALLERY_FOLDER_ID) return 'gallery'
  if (folderId === SPACE_INBOX_FOLDER_ID) return 'inbox'
  return folderId
}

export function buildDemoPreview(meta: SpaceEntryMeta): SpacePreviewData | undefined {
  if (meta.isHtml) {
    const title = meta.deliverable?.filename ?? meta.inboxItem?.filename ?? 'HTML Preview'
    const summary =
      meta.deliverable?.summary ?? '本地沙箱 HTML 预览（演示数据）'
    return {
      html: `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8" /><style>body{margin:0;padding:28px;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;background:oklch(0.985 0.004 80);color:oklch(0.24 0.01 250);line-height:1.6}header{border-bottom:1px solid oklch(0.9 0.008 80);padding-bottom:14px;margin-bottom:18px}h1{margin:0 0 6px;font-size:18px}p{margin:0 0 12px;color:oklch(0.48 0.01 250);font-size:13px}.badge{display:inline-block;padding:2px 8px;border-radius:999px;background:oklch(0.94 0.04 150);color:oklch(0.42 0.1 150);font-size:11px;font-weight:600}pre{background:oklch(1 0 0);border:1px solid oklch(0.9 0.008 80);border-radius:10px;padding:14px;font-size:12px;overflow:auto}</style></head><body><header><span class="badge">Sandboxed Preview</span><h1>${title}</h1><p>${summary}</p></header><pre>Status: PASS\nHigh-severity vulnerabilities: 0\nRegression suite: 100% green</pre></body></html>`,
    }
  }
  if (meta.isTextPreviewable) {
    if (meta.deliverable) {
      return {
        excerpt: `# ${meta.deliverable.filename}\n\n${meta.deliverable.summary}\n\n- 投递渠道：${meta.deliverable.channel}\n- 归档路径：${meta.canonicalPath}\n`,
      }
    }
    if (meta.inboxItem) {
      return {
        excerpt: `[${meta.inboxItem.received_at}] INFO gateway: retry backoff=200ms attempt=1/3\n[${meta.inboxItem.received_at}] INFO gateway: upstream healthy (p95=42ms)\n# Source: ${meta.canonicalPath}`,
      }
    }
  }
  return undefined
}

function defaultFormatTimestamp(raw: string | undefined, fallback = '—'): string {
  const trimmed = (raw ?? '').trim()
  if (!trimmed) return fallback
  const match = trimmed.match(/^\d{4}-(\d{2}-\d{2})[T ](\d{2}:\d{2})/)
  if (match) return `${match[1]} ${match[2]}`
  return trimmed
}

export function buildSpaceDriveModel(options: {
  deliverables: readonly DeliverableItem[]
  inbox: InboxResponse | null
  botName?: string
  previewCache?: Readonly<Record<string, SpacePreviewData>>
  formatTimestamp?: (raw: string | undefined, fallback?: string) => string
}): SpaceDriveModel {
  const {
    deliverables,
    inbox,
    botName = 'Moss',
    previewCache = {},
    formatTimestamp = defaultFormatTimestamp,
  } = options
  const inboxItems = inbox?.items ?? []

  const entries: DriveEntry[] = []
  const metaById: Record<string, SpaceEntryMeta> = {}

  const bucketBytes = {
    image: 0,
    document: 0,
    code: 0,
    videoArchive: 0,
    other: 0,
  }

  const recordCategoryBytes = (category: DriveFileCategory, sizeBytes: number) => {
    const safeBytes = Number.isFinite(sizeBytes) && sizeBytes > 0 ? sizeBytes : 0
    if (category === 'image') bucketBytes.image += safeBytes
    else if (category === 'document') bucketBytes.document += safeBytes
    else if (category === 'code') bucketBytes.code += safeBytes
    else if (category === 'video' || category === 'archive') bucketBytes.videoArchive += safeBytes
    else bucketBytes.other += safeBytes
  }

  // 1. Deliverables -> flat smart folder under root:gallery
  let galleryBytes = 0
  let galleryLatestMs = 0
  let galleryLatestIso = ''
  const galleryEntries: DriveEntry[] = []

  for (const item of deliverables) {
    const id = `del:${item.id}`
    const relPath = normalizeRelPath(item.rel_path || item.filename)
    const canonicalPath = `outbox/${relPath}`
    const mimeType = inferDeliverableMime(item.filename, item.kind)
    const category = inferDriveCategory(item.filename, item.kind || mimeType)
    const updatedAtMs = parseIsoMs(item.created_at)
    const updatedAt = formatTimestamp(item.created_at, item.created_at || '—')
    const sizeBytes = Math.max(0, item.size_bytes || 0)

    galleryBytes += sizeBytes
    if (updatedAtMs >= galleryLatestMs) {
      galleryLatestMs = updatedAtMs
      galleryLatestIso = item.created_at
    }
    recordCategoryBytes(category, sizeBytes)

    const isHtml = isHtmlFilenameOrMime(item.filename, mimeType)
    const isTextPreviewable = isTextPreviewableFile(item.filename, mimeType)
    const cached = previewCache[id]

    metaById[id] = {
      id,
      source: 'gallery',
      relPath,
      canonicalPath,
      previewUrl: item.preview_url,
      downloadUrl: appendDownloadQuery(item.download_url || item.preview_url),
      isHtml,
      isTextPreviewable,
      sizeBytes,
      deliverable: item,
    }

    galleryEntries.push({
      id,
      parentId: SPACE_GALLERY_FOLDER_ID,
      kind: 'file',
      name: item.filename,
      category,
      sizeBytes,
      updatedAt,
      updatedAtMs,
      owner: item.channel || botName,
      scope: 'shared',
      mimeType,
      dimensions: formatDimensions(item.width, item.height),
      path: canonicalPath,
      src: item.preview_url,
      html: cached?.html,
      excerpt: cached?.excerpt ?? (item.summary || undefined),
    })
  }

  // 2. Inbox -> preserve nested directory hierarchy under root:inbox
  let inboxFileBytes = 0
  let inboxLatestMs = 0
  let inboxLatestIso = ''

  interface InboxDirAgg {
    id: string
    parentId: string
    name: string
    relPath: string
    sizeBytes: number
    latestMs: number
    latestIso: string
    hasPrivate: boolean
    hasIsolated: boolean
  }

  const inboxDirs = new Map<string, InboxDirAgg>()
  const inboxFileEntries: DriveEntry[] = []

  const ensureInboxDirChain = (
    dirSegments: readonly string[],
    sizeBytes: number,
    updatedAtMs: number,
    iso: string,
    ownerScoped: boolean,
  ): string => {
    let parentId = SPACE_INBOX_FOLDER_ID
    let prefix = ''

    for (const seg of dirSegments) {
      prefix = prefix ? `${prefix}/${seg}` : seg
      const dirId = `dir:inbox:${prefix}`
      const existing = inboxDirs.get(dirId)
      if (!existing) {
        inboxDirs.set(dirId, {
          id: dirId,
          parentId,
          name: seg,
          relPath: prefix,
          sizeBytes,
          latestMs: updatedAtMs,
          latestIso: iso,
          hasPrivate: ownerScoped,
          hasIsolated: !ownerScoped,
        })
      } else {
        existing.sizeBytes += sizeBytes
        if (updatedAtMs >= existing.latestMs) {
          existing.latestMs = updatedAtMs
          existing.latestIso = iso
        }
        if (ownerScoped) existing.hasPrivate = true
        else existing.hasIsolated = true
      }
      parentId = dirId
    }

    return parentId
  }

  for (const item of inboxItems) {
    const id = `in:${item.id}`
    const relPath = normalizeRelPath(item.rel_path || item.filename)
    const canonicalPath = `media-inbox/${relPath}`
    const segments = relPath.split('/').filter(Boolean)
    const dirSegments = segments.length > 1 ? segments.slice(0, -1) : []
    const ownerScoped = isOwnerScope(item.scope)
    const scope: DriveAccessScope = ownerScoped ? 'private' : 'isolated'
    const updatedAtMs = parseIsoMs(item.received_at)
    const updatedAt = formatTimestamp(item.received_at, item.received_at || '—')
    const sizeBytes = Math.max(0, item.size_bytes || 0)
    const category = inferDriveCategory(item.filename, item.mime)

    inboxFileBytes += sizeBytes
    if (updatedAtMs >= inboxLatestMs) {
      inboxLatestMs = updatedAtMs
      inboxLatestIso = item.received_at
    }
    recordCategoryBytes(category, sizeBytes)

    const parentId = ensureInboxDirChain(
      dirSegments,
      sizeBytes,
      updatedAtMs,
      item.received_at,
      ownerScoped,
    )

    const isHtml = isHtmlFilenameOrMime(item.filename, item.mime)
    const isTextPreviewable = isTextPreviewableFile(item.filename, item.mime)
    const cached = previewCache[id]

    metaById[id] = {
      id,
      source: 'inbox',
      relPath,
      canonicalPath,
      previewUrl: item.preview_url,
      downloadUrl: appendDownloadQuery(item.preview_url),
      isHtml,
      isTextPreviewable,
      sizeBytes,
      inboxItem: item,
    }

    inboxFileEntries.push({
      id,
      parentId,
      kind: 'file',
      name: item.filename,
      category,
      sizeBytes,
      updatedAt,
      updatedAtMs,
      owner: formatInboxOwner(item.scope),
      scope,
      mimeType: item.mime || undefined,
      dimensions: formatDimensions(item.width, item.height),
      path: canonicalPath,
      src: item.preview_url,
      html: cached?.html,
      excerpt: cached?.excerpt,
    })
  }

  // Compute direct child counts for inbox folders
  const directChildCounts = new Map<string, number>()
  const bumpChild = (parentId: string) => {
    directChildCounts.set(parentId, (directChildCounts.get(parentId) ?? 0) + 1)
  }
  for (const dir of inboxDirs.values()) {
    bumpChild(dir.parentId)
  }
  for (const file of inboxFileEntries) {
    if (file.parentId) bumpChild(file.parentId)
  }

  const inboxEffectiveBytes = Math.max(inbox?.used_bytes ?? 0, inboxFileBytes)
  const totalQuotaBytes =
    inbox?.quota_bytes && inbox.quota_bytes > 0 ? inbox.quota_bytes : DEFAULT_INBOX_QUOTA_BYTES

  // Top-level virtual folders at root (parentId: null)
  entries.push(
    {
      id: SPACE_GALLERY_FOLDER_ID,
      parentId: null,
      kind: 'folder',
      name: '成品画廊',
      sizeBytes: galleryBytes,
      itemCount: galleryEntries.length,
      updatedAt: galleryLatestIso ? formatTimestamp(galleryLatestIso, '—') : '—',
      updatedAtMs: galleryLatestMs,
      owner: botName,
      scope: 'shared',
    },
    {
      id: SPACE_INBOX_FOLDER_ID,
      parentId: null,
      kind: 'folder',
      name: '资料箱',
      sizeBytes: inboxEffectiveBytes,
      itemCount: directChildCounts.get(SPACE_INBOX_FOLDER_ID) ?? 0,
      updatedAt: inboxLatestIso ? formatTimestamp(inboxLatestIso, '—') : '—',
      updatedAtMs: inboxLatestMs,
      owner: 'Owner',
      scope: 'private',
    },
  )

  metaById[SPACE_GALLERY_FOLDER_ID] = {
    id: SPACE_GALLERY_FOLDER_ID,
    source: 'folder',
    relPath: '',
    canonicalPath: 'outbox/',
    isHtml: false,
    isTextPreviewable: false,
    sizeBytes: galleryBytes,
  }
  metaById[SPACE_INBOX_FOLDER_ID] = {
    id: SPACE_INBOX_FOLDER_ID,
    source: 'folder',
    relPath: '',
    canonicalPath: 'media-inbox/',
    isHtml: false,
    isTextPreviewable: false,
    sizeBytes: inboxEffectiveBytes,
  }

  for (const dir of inboxDirs.values()) {
    const dirScope: DriveAccessScope =
      dir.hasIsolated && !dir.hasPrivate ? 'isolated' : 'private'
    entries.push({
      id: dir.id,
      parentId: dir.parentId,
      kind: 'folder',
      name: dir.name,
      sizeBytes: dir.sizeBytes,
      itemCount: directChildCounts.get(dir.id) ?? 0,
      updatedAt: dir.latestIso ? formatTimestamp(dir.latestIso, '—') : '—',
      updatedAtMs: dir.latestMs,
      owner: dirScope === 'isolated' ? '频道隔离' : 'Owner',
      scope: dirScope,
    })
    metaById[dir.id] = {
      id: dir.id,
      source: 'folder',
      relPath: dir.relPath,
      canonicalPath: `media-inbox/${dir.relPath}/`,
      isHtml: false,
      isTextPreviewable: false,
      sizeBytes: dir.sizeBytes,
    }
  }

  entries.push(...galleryEntries, ...inboxFileEntries)

  // Account for unenumerated cached bytes (e.g. paginated or historical cache) cleanly
  const enumeratedTotal =
    bucketBytes.image +
    bucketBytes.document +
    bucketBytes.code +
    bucketBytes.videoArchive +
    bucketBytes.other
  const totalUsedBytes = Math.max(enumeratedTotal, inboxEffectiveBytes + galleryBytes)
  const remainderBytes = Math.max(0, totalUsedBytes - enumeratedTotal)

  const segments: DriveStorageSegment[] = [
    { id: 'image', label: '图片', bytes: bucketBytes.image, tone: 'teal' },
    { id: 'document', label: '文档', bytes: bucketBytes.document, tone: 'indigo' },
    { id: 'code', label: '代码', bytes: bucketBytes.code, tone: 'orange' },
    { id: 'video_archive', label: '视频与归档', bytes: bucketBytes.videoArchive, tone: 'rose' },
    {
      id: 'other',
      label: remainderBytes > 0 ? '其他与缓存' : '其他',
      bytes: bucketBytes.other + remainderBytes,
      tone: 'neutral',
    },
  ]

  return {
    entries,
    metaById,
    quota: {
      usedBytes: totalUsedBytes,
      totalBytes: totalQuotaBytes,
      segments,
      label: '空间存储配额',
    },
    stats: {
      galleryCount: deliverables.length,
      inboxCount: inboxItems.length,
      totalCount: deliverables.length + inboxItems.length,
      galleryBytes,
      inboxBytes: inboxEffectiveBytes,
    },
  }
}
