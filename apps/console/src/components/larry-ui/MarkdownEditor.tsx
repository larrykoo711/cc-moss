import {
  RiBold,
  RiCodeLine,
  RiCodeSSlashLine,
  RiDoubleQuotesL,
  RiEditLine,
  RiEyeLine,
  RiH2,
  RiItalic,
  RiLayoutColumnLine,
  RiListUnordered,
} from '@remixicon/react'
import { useCallback, useRef, useState, type KeyboardEvent } from 'react'
import { AdaptiveTabSwitch, type AdaptiveTabItem } from '../../larry-ui/console/adaptive-tab-switch'
import { isComposingKey } from '../../larry-ui/hooks/ime'
import { MarkdownView } from './MarkdownView'
import { MossTooltip } from './Tooltip'

export type MarkdownEditorMode = 'preview' | 'edit' | 'split'

export const MARKDOWN_MODE_ITEMS: readonly AdaptiveTabItem<MarkdownEditorMode>[] = [
  { value: 'preview', label: '预览', icon: RiEyeLine },
  { value: 'edit', label: '编辑', icon: RiEditLine },
  { value: 'split', label: '分栏', icon: RiLayoutColumnLine },
]

export interface MarkdownEditorProps {
  value: string
  onChange: (next: string) => void
  onSaveShortcut?: () => void
  editable?: boolean
  mode?: MarkdownEditorMode
  defaultMode?: MarkdownEditorMode
  onModeChange?: (mode: MarkdownEditorMode) => void
  /** When true, the parent drawer hosts the mode switcher in its Header. */
  hideModeBar?: boolean
  placeholder?: string
}

/**
 * Clean Markdown reading + editing workbench modeled after larry-ui `RichEditor`:
 * - Supports controlled `mode` / `onModeChange` so host drawers expand seamlessly in split mode
 * - Formatting toolbar (`H2 B I <> ≡ “ </>`) stays physically attached to the Markdown Source pane header
 * - IME-safe ⌘S / Ctrl+S save shortcut
 */
export function MarkdownEditor({
  value,
  onChange,
  onSaveShortcut,
  editable = true,
  mode: controlledMode,
  defaultMode = 'preview',
  onModeChange,
  hideModeBar = false,
  placeholder = '输入 Markdown 内容…',
}: Readonly<MarkdownEditorProps>) {
  const [internalMode, setInternalMode] = useState<MarkdownEditorMode>(
    editable ? defaultMode : 'preview',
  )
  const textareaRef = useRef<HTMLTextAreaElement>(null)

  const currentMode = controlledMode ?? internalMode
  const effectiveMode: MarkdownEditorMode = editable ? currentMode : 'preview'

  const setMode = useCallback(
    (next: MarkdownEditorMode) => {
      if (controlledMode === undefined) {
        setInternalMode(next)
      }
      onModeChange?.(next)
    },
    [controlledMode, onModeChange],
  )

  const applyWrap = useCallback(
    (prefix: string, suffix = '', fallback = '文本') => {
      const el = textareaRef.current
      if (!el) return
      const start = el.selectionStart
      const end = el.selectionEnd
      const selected = value.slice(start, end) || fallback
      const next = `${value.slice(0, start)}${prefix}${selected}${suffix}${value.slice(end)}`
      onChange(next)
      requestAnimationFrame(() => {
        el.focus()
        const cursorStart = start + prefix.length
        el.setSelectionRange(cursorStart, cursorStart + selected.length)
      })
    },
    [value, onChange],
  )

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isComposingKey(e)) return
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's') {
      e.preventDefault()
      onSaveShortcut?.()
    }
  }

  const editorToolbar = (
    <div
      role="toolbar"
      aria-label="Markdown 格式工具栏"
      data-slot="md-editor-toolbar"
      className="flex items-center gap-0.5"
    >
      <MossTooltip content="二级标题">
        <button
          type="button"
          aria-label="插入二级标题"
          onClick={() => applyWrap('\n## ', '\n', '小节标题')}
          className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiH2 className="size-3.5" aria-hidden="true" />
        </button>
      </MossTooltip>
      <MossTooltip content="加粗">
        <button
          type="button"
          aria-label="加粗"
          onClick={() => applyWrap('**', '**', '重点内容')}
          className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiBold className="size-3.5" aria-hidden="true" />
        </button>
      </MossTooltip>
      <MossTooltip content="斜体">
        <button
          type="button"
          aria-label="斜体"
          onClick={() => applyWrap('*', '*', '强调文本')}
          className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiItalic className="size-3.5" aria-hidden="true" />
        </button>
      </MossTooltip>
      <MossTooltip content="行内代码">
        <button
          type="button"
          aria-label="行内代码"
          onClick={() => applyWrap('`', '`', 'code')}
          className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiCodeLine className="size-3.5" aria-hidden="true" />
        </button>
      </MossTooltip>
      <MossTooltip content="无序列表">
        <button
          type="button"
          aria-label="无序列表"
          onClick={() => applyWrap('\n- ', '', '列表项')}
          className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiListUnordered className="size-3.5" aria-hidden="true" />
        </button>
      </MossTooltip>
      <MossTooltip content="引用">
        <button
          type="button"
          aria-label="引用"
          onClick={() => applyWrap('\n> ', '', '引用说明')}
          className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiDoubleQuotesL className="size-3.5" aria-hidden="true" />
        </button>
      </MossTooltip>
      <MossTooltip content="代码块">
        <button
          type="button"
          aria-label="代码块"
          onClick={() => applyWrap('\n```\n', '\n```\n', 'code')}
          className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-primary-soft hover:text-primary-ink enabled:active:scale-[0.96] motion-reduce:active:scale-100"
        >
          <RiCodeSSlashLine className="size-3.5" aria-hidden="true" />
        </button>
      </MossTooltip>
    </div>
  )

  return (
    <div className="flex flex-col gap-3">
      {editable && !hideModeBar && (
        <div className="flex items-center justify-between gap-2">
          <div className="min-w-0 max-w-[240px]">
            <AdaptiveTabSwitch
              size="sm"
              variant="segmented"
              label="文档视图模式"
              items={MARKDOWN_MODE_ITEMS}
              value={effectiveMode}
              onChange={setMode}
            />
          </div>
        </div>
      )}

      {effectiveMode === 'preview' ? (
        <div className="rounded-[var(--r-card)] border border-border bg-card p-5 shadow-[var(--shadow-card)]">
          <MarkdownView content={value} />
        </div>
      ) : effectiveMode === 'edit' ? (
        <div className="flex flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border bg-surface-stage px-3 py-1.5">
            <span className="text-xs font-semibold text-muted-foreground">Markdown 源码</span>
            {editorToolbar}
          </div>
          <textarea
            ref={textareaRef}
            data-plain-input=""
            value={value}
            onChange={(e) => onChange(e.target.value)}
            onKeyDown={handleKeyDown}
            placeholder={placeholder}
            aria-label="Markdown 编辑器"
            className="scrollbar-slim block h-[calc(100dvh-235px)] min-h-[440px] w-full resize-none border-0 bg-transparent p-4 font-mono text-[13px] leading-relaxed text-foreground outline-none placeholder:text-subtle"
          />
          <div className="flex items-center justify-between border-t border-border bg-surface-stage px-3.5 py-1.5 text-xs text-muted-foreground">
            <span>标准 Markdown · ⌘S 快速保存</span>
            <span className="font-mono tabular-nums">{value.length} 字</span>
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-2">
          {/* Left Pane: Markdown Source with tightly attached formatting toolbar */}
          <div
            data-slot="md-split-source"
            className="flex flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]"
          >
            <div className="flex flex-wrap items-center justify-between gap-1.5 border-b border-border bg-surface-stage px-3 py-1.5">
              <span className="text-xs font-semibold text-muted-foreground">
                Markdown 源码
              </span>
              {editorToolbar}
            </div>
            <textarea
              ref={textareaRef}
              data-plain-input=""
              value={value}
              onChange={(e) => onChange(e.target.value)}
              onKeyDown={handleKeyDown}
              placeholder={placeholder}
              aria-label="Markdown 分栏编辑器"
              className="scrollbar-slim block h-[calc(100dvh-235px)] min-h-[440px] w-full resize-none border-0 bg-transparent p-4 font-mono text-[12.5px] leading-relaxed text-foreground outline-none placeholder:text-subtle"
            />
            <div className="flex items-center justify-between border-t border-border bg-surface-stage px-3 py-1 text-xs text-subtle">
              <span>⌘S 快速保存</span>
              <span className="font-mono tabular-nums">{value.length} 字</span>
            </div>
          </div>

          {/* Right Pane: Live Rendered Preview */}
          <div
            data-slot="md-split-preview"
            className="flex flex-col overflow-hidden rounded-[var(--r-card)] border border-border bg-card shadow-[var(--shadow-card)]"
          >
            <div className="flex items-center justify-between gap-2 border-b border-border bg-surface-stage px-3.5 py-2">
              <span className="text-xs font-semibold text-muted-foreground">实时渲染预览</span>
              <span className="inline-flex items-center gap-1 text-xs text-moss-ink">
                <span className="size-1.5 rounded-full bg-moss" aria-hidden="true" />
                <span>同步渲染</span>
              </span>
            </div>
            <div className="scrollbar-slim h-[calc(100dvh-208px)] min-h-[468px] overflow-y-auto overscroll-contain p-5">
              <MarkdownView content={value} />
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
