// @larry-ui-source: components/hooks/use-copy.ts
import { useCallback, useEffect, useRef, useState } from 'react'

export interface UseCopyOptions {
  /** Duration in milliseconds before `copied` resets to false (default 1500ms). */
  timeoutMs?: number
  onCopied?: () => void
  onError?: (error: unknown) => void
}

async function writeClipboardText(text: string): Promise<void> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text)
    return
  }
  if (typeof document === 'undefined') {
    throw new Error('Clipboard API is unavailable in this environment')
  }
  const textarea = document.createElement('textarea')
  textarea.value = text
  textarea.setAttribute('readonly', '')
  textarea.style.position = 'fixed'
  textarea.style.opacity = '0'
  document.body.appendChild(textarea)
  textarea.select()
  const ok = document.execCommand('copy')
  document.body.removeChild(textarea)
  if (!ok) {
    throw new Error('Fallback execCommand("copy") failed')
  }
}

/**
 * Clipboard copy hook supporting lazy getters (for live editor buffers),
 * automatic timer cleanup on unmount, and caller-controlled error handling.
 */
export function useCopy(
  source: string | (() => string),
  options: UseCopyOptions = {},
) {
  const { timeoutMs = 1500, onCopied, onError } = options
  const [copied, setCopied] = useState(false)
  const [failed, setFailed] = useState(false)
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const sourceRef = useRef(source)
  const onCopiedRef = useRef(onCopied)
  const onErrorRef = useRef(onError)

  sourceRef.current = source
  onCopiedRef.current = onCopied
  onErrorRef.current = onError

  const reset = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current)
      timerRef.current = null
    }
    setCopied(false)
    setFailed(false)
  }, [])

  useEffect(() => reset, [reset])

  const copy = useCallback(
    async (overrideText?: string): Promise<boolean> => {
      const text =
        overrideText !== undefined
          ? overrideText
          : typeof sourceRef.current === 'function'
            ? sourceRef.current()
            : sourceRef.current

      try {
        await writeClipboardText(text)
        if (timerRef.current !== null) clearTimeout(timerRef.current)
        setFailed(false)
        setCopied(true)
        onCopiedRef.current?.()
        timerRef.current = setTimeout(() => {
          timerRef.current = null
          setCopied(false)
        }, timeoutMs)
        return true
      } catch (err) {
        setCopied(false)
        setFailed(true)
        onErrorRef.current?.(err)
        return false
      }
    },
    [timeoutMs],
  )

  return { copied, failed, copy, reset }
}
