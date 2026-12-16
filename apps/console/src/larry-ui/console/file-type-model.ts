// @larry-ui-source: components/console/file-type-model.ts
export type UntitledFileIconType =
  | 'aep'
  | 'ai'
  | 'audio'
  | 'avi'
  | 'code'
  | 'css'
  | 'csv'
  | 'dmg'
  | 'doc'
  | 'document'
  | 'docx'
  | 'empty'
  | 'eps'
  | 'exe'
  | 'fig'
  | 'folder'
  | 'gif'
  | 'html'
  | 'image'
  | 'img'
  | 'indd'
  | 'java'
  | 'jpeg'
  | 'jpg'
  | 'js'
  | 'json'
  | 'mkv'
  | 'mp3'
  | 'mp4'
  | 'mpeg'
  | 'pdf'
  | 'pdf-simple'
  | 'png'
  | 'ppt'
  | 'pptx'
  | 'psd'
  | 'rar'
  | 'rss'
  | 'spreadsheets'
  | 'sql'
  | 'svg'
  | 'tiff'
  | 'txt'
  | 'video'
  | 'video-01'
  | 'video-02'
  | 'wav'
  | 'webp'
  | 'xls'
  | 'xlsx'
  | 'xml'
  | 'zip'

export type FilePreviewTier =
  | 'L1-image'
  | 'L1-svg'
  | 'L1-video'
  | 'L2-html'
  | 'L2-pdf'
  | 'L2-code-text'
  | 'L2-audio'
  | 'L3-office'
  | 'L3-design'
  | 'L3-archive'
  | 'L3-binary'
  | 'L4-unknown'

export type FileCategoryHint =
  | 'image'
  | 'video'
  | 'document'
  | 'code'
  | 'archive'
  | 'other'

export interface FileTypeDescriptorInput {
  name?: string
  extension?: string
  mimeType?: string
  kind?: 'file' | 'folder'
  category?: FileCategoryHint
  /** Explicit server-generated visual thumbnail URL (enables thumbnail rendering for L2/L3 files). */
  thumbnailUrl?: string
  /** Source media URL (used for L1 bitmap/SVG visual previews). */
  src?: string
  /** Custom visual renderer supplied by host app. */
  hasCustomThumbnail?: boolean
}

export interface FileTypeResolution {
  extension: string
  iconType: UntitledFileIconType
  tier: FilePreviewTier
  /** Whether a compact grid tile should render a true visual thumbnail instead of a file-type SVG icon. */
  supportsGridThumbnail: boolean
  /** Whether SVG/vector assets should use object-contain framing instead of object-cover cropping. */
  containThumbnail: boolean
  /** Whether the file can be meaningfully previewed inside MediaLightbox / Quick Look. */
  supportsLightboxPreview: boolean
}

const COMPOUND_EXTENSIONS = ['.tar.gz', '.tar.bz2', '.tar.xz', '.tar.zst'] as const

const EXACT_EXT_TO_ICON: Readonly<Record<string, UntitledFileIconType>> = {
  // Documents & Office
  pdf: 'pdf',
  doc: 'doc',
  docx: 'docx',
  xls: 'xls',
  xlsx: 'xlsx',
  csv: 'csv',
  tsv: 'spreadsheets',
  numbers: 'spreadsheets',
  ods: 'spreadsheets',
  ppt: 'ppt',
  pptx: 'pptx',
  key: 'ppt',
  odp: 'ppt',
  txt: 'txt',
  log: 'txt',
  rtf: 'document',
  md: 'document',
  mdx: 'document',
  pages: 'document',
  odt: 'document',
  // Web & Code
  html: 'html',
  htm: 'html',
  css: 'css',
  scss: 'css',
  sass: 'css',
  less: 'css',
  js: 'js',
  mjs: 'js',
  cjs: 'js',
  jsx: 'js',
  ts: 'code',
  tsx: 'code',
  mts: 'code',
  cts: 'code',
  json: 'json',
  jsonc: 'json',
  jsonl: 'json',
  xml: 'xml',
  rss: 'rss',
  sql: 'sql',
  java: 'java',
  py: 'code',
  go: 'code',
  rs: 'code',
  rb: 'code',
  php: 'code',
  c: 'code',
  h: 'code',
  cpp: 'code',
  hpp: 'code',
  cs: 'code',
  swift: 'code',
  kt: 'code',
  sh: 'code',
  bash: 'code',
  zsh: 'code',
  yaml: 'code',
  yml: 'code',
  toml: 'code',
  ini: 'code',
  env: 'code',
  graphql: 'code',
  gql: 'code',
  dockerfile: 'code',
  // Images
  png: 'png',
  jpg: 'jpg',
  jpeg: 'jpeg',
  webp: 'webp',
  gif: 'gif',
  svg: 'svg',
  tif: 'tiff',
  tiff: 'tiff',
  avif: 'image',
  heic: 'image',
  heif: 'image',
  bmp: 'img',
  ico: 'img',
  // Video
  mp4: 'mp4',
  m4v: 'mp4',
  mkv: 'mkv',
  avi: 'avi',
  mpeg: 'mpeg',
  mpg: 'mpeg',
  mov: 'video',
  webm: 'video',
  flv: 'video',
  wmv: 'video',
  // Audio
  mp3: 'mp3',
  wav: 'wav',
  flac: 'audio',
  aac: 'audio',
  ogg: 'audio',
  m4a: 'audio',
  opus: 'audio',
  wma: 'audio',
  // Design & Creative
  fig: 'fig',
  sketch: 'fig',
  xd: 'fig',
  psd: 'psd',
  ai: 'ai',
  eps: 'eps',
  aep: 'aep',
  indd: 'indd',
  // Archives
  zip: 'zip',
  rar: 'rar',
  '7z': 'zip',
  tar: 'zip',
  gz: 'zip',
  tgz: 'zip',
  bz2: 'zip',
  xz: 'zip',
  zst: 'zip',
  'tar.gz': 'zip',
  'tar.bz2': 'zip',
  'tar.xz': 'zip',
  'tar.zst': 'zip',
  // Installers & Binaries
  dmg: 'dmg',
  pkg: 'dmg',
  iso: 'dmg',
  exe: 'exe',
  msi: 'exe',
  apk: 'exe',
  ipa: 'exe',
  deb: 'exe',
  rpm: 'exe',
  wasm: 'exe',
  bin: 'exe',
}

const MIME_TO_ICON: Readonly<Record<string, UntitledFileIconType>> = {
  'application/pdf': 'pdf',
  'application/msword': 'doc',
  'application/vnd.openxmlformats-officedocument.wordprocessingml.document': 'docx',
  'application/vnd.ms-excel': 'xls',
  'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet': 'xlsx',
  'application/vnd.ms-powerpoint': 'ppt',
  'application/vnd.openxmlformats-officedocument.presentationml.presentation': 'pptx',
  'text/csv': 'csv',
  'text/html': 'html',
  'text/css': 'css',
  'text/javascript': 'js',
  'application/javascript': 'js',
  'text/typescript': 'code',
  'application/typescript': 'code',
  'application/json': 'json',
  'application/xml': 'xml',
  'text/xml': 'xml',
  'application/sql': 'sql',
  'text/markdown': 'document',
  'text/plain': 'txt',
  'image/png': 'png',
  'image/jpeg': 'jpeg',
  'image/webp': 'webp',
  'image/gif': 'gif',
  'image/svg+xml': 'svg',
  'image/tiff': 'tiff',
  'video/mp4': 'mp4',
  'video/x-matroska': 'mkv',
  'video/x-msvideo': 'avi',
  'video/mpeg': 'mpeg',
  'video/webm': 'video',
  'video/quicktime': 'video',
  'audio/mpeg': 'mp3',
  'audio/wav': 'wav',
  'audio/x-wav': 'wav',
  'application/zip': 'zip',
  'application/gzip': 'zip',
  'application/x-gzip': 'zip',
  'application/x-tar': 'zip',
  'application/vnd.rar': 'rar',
  'application/x-rar-compressed': 'rar',
  'application/x-7z-compressed': 'zip',
  'application/x-apple-diskimage': 'dmg',
  'application/x-msdownload': 'exe',
}

const L1_BITMAP_EXTS = new Set([
  'png',
  'jpg',
  'jpeg',
  'webp',
  'gif',
  'avif',
  'bmp',
  'ico',
  'tif',
  'tiff',
])
const L1_VIDEO_EXTS = new Set(['mp4', 'm4v', 'webm', 'mov', 'mkv', 'avi', 'mpeg', 'mpg'])
const L2_CODE_TEXT_EXTS = new Set([
  'md',
  'mdx',
  'txt',
  'log',
  'ts',
  'tsx',
  'mts',
  'cts',
  'js',
  'jsx',
  'mjs',
  'cjs',
  'css',
  'scss',
  'sass',
  'less',
  'json',
  'jsonc',
  'jsonl',
  'xml',
  'yaml',
  'yml',
  'toml',
  'ini',
  'env',
  'sql',
  'py',
  'go',
  'rs',
  'java',
  'rb',
  'php',
  'c',
  'h',
  'cpp',
  'hpp',
  'cs',
  'swift',
  'kt',
  'sh',
  'bash',
  'zsh',
  'graphql',
  'gql',
  'dockerfile',
])
const L2_AUDIO_EXTS = new Set(['mp3', 'wav', 'flac', 'aac', 'ogg', 'm4a', 'opus', 'wma'])
const L3_OFFICE_EXTS = new Set([
  'doc',
  'docx',
  'xls',
  'xlsx',
  'csv',
  'tsv',
  'ppt',
  'pptx',
  'pages',
  'numbers',
  'key',
  'odt',
  'ods',
  'odp',
  'rtf',
])
const L3_DESIGN_EXTS = new Set(['fig', 'sketch', 'xd', 'psd', 'ai', 'eps', 'aep', 'indd'])
const L3_ARCHIVE_EXTS = new Set([
  'zip',
  'rar',
  '7z',
  'tar',
  'gz',
  'tgz',
  'bz2',
  'xz',
  'zst',
  'tar.gz',
  'tar.bz2',
  'tar.xz',
  'tar.zst',
])
const L3_BINARY_EXTS = new Set(['dmg', 'pkg', 'iso', 'exe', 'msi', 'apk', 'ipa', 'deb', 'rpm', 'wasm', 'bin'])

/**
 * Extract a normalized lowercase extension (without leading dot) from a filename or raw extension.
 * Preserves common compound archive extensions such as `tar.gz` and `tar.xz`.
 */
export function extractFileExtension(nameOrExt?: string): string {
  if (!nameOrExt) return ''
  const trimmed = nameOrExt.trim().toLowerCase()
  if (!trimmed) return ''

  // Strip query/hash fragments if a path/URL was passed
  const clean = trimmed.split(/[?#]/)[0] ?? ''
  const base = clean.split('/').pop() ?? clean
  if (!base) return ''

  for (const compound of COMPOUND_EXTENSIONS) {
    if (base.endsWith(compound) && base.length > compound.length) {
      return compound.slice(1)
    }
  }

  if (base === 'dockerfile') return 'dockerfile'

  // Plain extension token (e.g. "pdf" or ".pdf")
  if (!base.includes('.')) {
    return base.length <= 10 ? base : ''
  }

  const lastDot = base.lastIndexOf('.')
  if (lastDot <= 0) {
    // Dotfile like ".env" or leading dot ".pdf"
    const after = base.slice(1)
    return after && after.length <= 10 ? after : ''
  }
  return base.slice(lastDot + 1)
}

function resolveTier(
  ext: string,
  mimeLower: string,
  category?: FileCategoryHint,
): FilePreviewTier {
  if (ext === 'svg' || mimeLower === 'image/svg+xml') return 'L1-svg'
  if (L1_BITMAP_EXTS.has(ext) || mimeLower.startsWith('image/')) return 'L1-image'
  if (L1_VIDEO_EXTS.has(ext) || mimeLower.startsWith('video/')) return 'L1-video'
  if (ext === 'html' || ext === 'htm' || mimeLower === 'text/html') return 'L2-html'
  if (ext === 'pdf' || mimeLower === 'application/pdf') return 'L2-pdf'
  if (L2_AUDIO_EXTS.has(ext) || mimeLower.startsWith('audio/')) return 'L2-audio'
  if (L3_OFFICE_EXTS.has(ext)) return 'L3-office'
  if (L3_DESIGN_EXTS.has(ext)) return 'L3-design'
  if (L3_ARCHIVE_EXTS.has(ext)) return 'L3-archive'
  if (L3_BINARY_EXTS.has(ext)) return 'L3-binary'
  if (L2_CODE_TEXT_EXTS.has(ext) || mimeLower.startsWith('text/')) return 'L2-code-text'

  switch (category) {
    case 'image':
      return 'L1-image'
    case 'video':
      return 'L1-video'
    case 'code':
      return 'L2-code-text'
    case 'document':
      return 'L2-code-text'
    case 'archive':
      return 'L3-archive'
    default:
      return 'L4-unknown'
  }
}

function resolveIconType(
  ext: string,
  mimeLower: string,
  kind?: 'file' | 'folder',
  category?: FileCategoryHint,
): UntitledFileIconType {
  if (kind === 'folder') return 'folder'
  if (ext && EXACT_EXT_TO_ICON[ext]) return EXACT_EXT_TO_ICON[ext]
  if (mimeLower && MIME_TO_ICON[mimeLower]) return MIME_TO_ICON[mimeLower]

  if (mimeLower.startsWith('image/')) return 'image'
  if (mimeLower.startsWith('video/')) return 'video'
  if (mimeLower.startsWith('audio/')) return 'audio'
  if (mimeLower.startsWith('text/')) return 'document'

  switch (category) {
    case 'image':
      return 'image'
    case 'video':
      return 'video'
    case 'document':
      return 'document'
    case 'code':
      return 'code'
    case 'archive':
      return 'zip'
    default:
      return 'empty'
  }
}

/**
 * Resolve a file or folder into its canonical `@untitledui/file-icons` type and L1-L4 previewability tier.
 *
 * Grid thumbnail rule:
 * - L1 bitmap/SVG images show true visual thumbnails when `src`, `thumbnailUrl`, or `hasCustomThumbnail` is provided.
 * - L1 videos show visual thumbnails when `thumbnailUrl` or `hasCustomThumbnail` is provided (otherwise crisp video SVG icon).
 * - L2/L3/L4 documents, code, archives, and binaries NEVER render raw truncated text blocks in the grid;
 *   they render a crisp `@untitledui/file-icons` SVG unless the host explicitly provides a real image `thumbnailUrl` or `hasCustomThumbnail`.
 */
export function resolveFileTypeSpec(input: FileTypeDescriptorInput): FileTypeResolution {
  if (input.kind === 'folder') {
    return {
      extension: '',
      iconType: 'folder',
      tier: 'L4-unknown',
      supportsGridThumbnail: false,
      containThumbnail: false,
      supportsLightboxPreview: false,
    }
  }

  const ext = input.extension
    ? extractFileExtension(input.extension)
    : extractFileExtension(input.name)
  const mimeLower = (input.mimeType ?? '').trim().toLowerCase().split(';')[0] ?? ''

  const iconType = resolveIconType(ext, mimeLower, input.kind, input.category)
  const tier = resolveTier(ext, mimeLower, input.category)

  const hasExplicitThumb = Boolean(input.thumbnailUrl || input.hasCustomThumbnail)
  const hasVisualSrc = Boolean(input.src)

  const supportsGridThumbnail =
    hasExplicitThumb ||
    ((tier === 'L1-image' || tier === 'L1-svg') && hasVisualSrc)

  const containThumbnail = tier === 'L1-svg'

  const supportsLightboxPreview =
    tier === 'L1-image' ||
    tier === 'L1-svg' ||
    tier === 'L1-video' ||
    tier === 'L2-html' ||
    tier === 'L2-pdf' ||
    tier === 'L2-code-text' ||
    tier === 'L2-audio'

  return {
    extension: ext,
    iconType,
    tier,
    supportsGridThumbnail,
    containThumbnail,
    supportsLightboxPreview,
  }
}
