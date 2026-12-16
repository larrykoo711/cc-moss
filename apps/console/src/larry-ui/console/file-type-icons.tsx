// @larry-ui-source: components/console/file-type-icons.tsx
import { FileIcon as UntitledFileIcon } from '@untitledui/file-icons'
import { useEffect, useMemo, useState, type SVGProps } from 'react'
import {
  resolveFileTypeSpec,
  type FileCategoryHint,
  type UntitledFileIconType,
} from './file-type-model'

export {
  extractFileExtension,
  resolveFileTypeSpec,
  type FileCategoryHint,
  type FilePreviewTier,
  type FileTypeDescriptorInput,
  type FileTypeResolution,
  type UntitledFileIconType,
} from './file-type-model'

export type FileTypeIconVariant = 'default' | 'solid' | 'gray'
export type FileTypeIconTheme = 'auto' | 'light' | 'dark'
export type FileTypeIconTone = 'muted' | 'vivid'

export interface FileTypeIconProps extends Omit<SVGProps<SVGSVGElement>, 'type'> {
  /** Filename (e.g. `"report.pdf"`, `"archive.tar.gz"`). Used to infer the icon type automatically. */
  name?: string
  /** Explicit file extension (e.g. `"pdf"`, `"tsx"`, `"docx"`). Takes precedence over `name`. */
  extension?: string
  /** Optional MIME type fallback (e.g. `"application/pdf"`, `"text/markdown"`). */
  mimeType?: string
  /** Entry kind (`'file'` or `'folder'`). Defaults to `'file'`. */
  kind?: 'file' | 'folder'
  /** Optional coarse category fallback when extension and MIME are unavailable. */
  category?: FileCategoryHint
  /** Explicit `@untitledui/file-icons` type override (skips inference when set). */
  iconType?: UntitledFileIconType
  /** Visual style from `@untitledui/file-icons`. Defaults to `'default'` (folded page + color badge). */
  variant?: FileTypeIconVariant
  /** Saturation tone (`'muted'` softens vivid primary fills to harmonize with console skins). Defaults to `'muted'`. */
  tone?: FileTypeIconTone
  /** Theme mode (`'auto'` tracks `html[data-theme="dark"]` / `.dark` SSR-safely). Defaults to `'auto'`. */
  theme?: FileTypeIconTheme
  /** Icon pixel size (`width` & `height`). Defaults to `40`. */
  size?: number
}

const themeListeners = new Set<() => void>()
let sharedThemeObserver: MutationObserver | null = null
let cachedDocDark = false

function detectDarkDocument(): boolean {
  if (typeof document === 'undefined') return false
  const root = document.documentElement
  return root.dataset.theme === 'dark' || root.classList.contains('dark')
}

function subscribeDocumentTheme(listener: () => void): () => void {
  if (typeof document === 'undefined') return () => {}
  if (themeListeners.size === 0) {
    cachedDocDark = detectDarkDocument()
    if (typeof MutationObserver !== 'undefined') {
      sharedThemeObserver = new MutationObserver(() => {
        const next = detectDarkDocument()
        if (next !== cachedDocDark) {
          cachedDocDark = next
          for (const fn of themeListeners) fn()
        }
      })
      sharedThemeObserver.observe(document.documentElement, {
        attributes: true,
        attributeFilter: ['data-theme', 'class'],
      })
    }
  }
  themeListeners.add(listener)
  return () => {
    themeListeners.delete(listener)
    if (themeListeners.size === 0 && sharedThemeObserver) {
      sharedThemeObserver.disconnect()
      sharedThemeObserver = null
    }
  }
}

function useResolvedIconTheme(theme: FileTypeIconTheme): 'light' | 'dark' {
  // Always initialize as 'light' to keep SSR and first client hydration deterministic.
  const [docDark, setDocDark] = useState(false)

  useEffect(() => {
    if (theme !== 'auto' || typeof document === 'undefined') return
    const sync = () => setDocDark(detectDarkDocument())
    sync()
    return subscribeDocumentTheme(sync)
  }, [theme])

  if (theme === 'dark') return 'dark'
  if (theme === 'light') return 'light'
  return docDark ? 'dark' : 'light'
}

/**
 * Cohesive open-source file-type SVG icon powered by `@untitledui/file-icons` (MIT).
 * Automatically resolves 100+ extensions, compound archive suffixes (`.tar.gz`), and MIME types
 * into crisp folded-page SVGs while tracking `larry-ui` light/dark theme switches SSR-safely.
 */
export function FileTypeIcon({
  name,
  extension,
  mimeType,
  kind = 'file',
  category,
  iconType,
  variant = 'default',
  tone = 'muted',
  theme = 'auto',
  size = 40,
  className,
  ...svgProps
}: Readonly<FileTypeIconProps>) {
  const resolvedTheme = useResolvedIconTheme(theme)

  const resolution = useMemo(
    () =>
      resolveFileTypeSpec({
        name,
        extension,
        mimeType,
        kind,
        category,
      }),
    [name, extension, mimeType, kind, category],
  )

  const resolvedType = iconType ?? resolution.iconType
  const toneClass =
    tone === 'muted' && variant !== 'gray'
      ? resolvedTheme === 'dark'
        ? 'saturate-[0.65] brightness-[0.92] contrast-[0.95] opacity-90'
        : 'saturate-[0.58] brightness-[1.04] contrast-[0.94] opacity-90'
      : ''
  const mergedClassName = ['shrink-0', toneClass, className].filter(Boolean).join(' ')

  return (
    <UntitledFileIcon
      type={resolvedType}
      variant={variant}
      theme={resolvedTheme}
      size={size}
      data-slot="file-type-icon"
      data-file-icon-type={resolvedType}
      data-file-icon-tone={tone}
      data-file-preview-tier={resolution.tier}
      className={mergedClassName}
      aria-hidden="true"
      {...svgProps}
    />
  )
}
