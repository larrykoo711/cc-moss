import { notify } from './notify'

/**
 * Copy plain text to the system clipboard with a textarea execCommand fallback.
 */
export async function copyToClipboard(text: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      // Fallback to hidden textarea selection copy below.
    }
  }
  if (typeof document === 'undefined') return false
  const textarea = document.createElement('textarea')
  textarea.value = text
  textarea.setAttribute('readonly', '')
  textarea.style.position = 'fixed'
  textarea.style.opacity = '0'
  textarea.style.pointerEvents = 'none'
  document.body.appendChild(textarea)
  textarea.select()
  let copied = false
  try {
    copied = document.execCommand('copy')
  } catch {
    copied = false
  } finally {
    document.body.removeChild(textarea)
  }
  return copied
}

export interface CopyWithToastOptions {
  detail?: string
  errorTitle?: string
  errorDescription?: string
}

/**
 * Copy text to clipboard and display a unified feedback toast.
 */
export async function copyWithToast(
  text: string,
  subject: string,
  options: CopyWithToastOptions = {},
): Promise<boolean> {
  const ok = await copyToClipboard(text)
  if (ok) {
    notify.copied(subject, options.detail)
  } else {
    notify.error(options.errorTitle ?? '复制失败', {
      description: options.errorDescription ?? '请检查浏览器剪贴板权限或手动复制',
    })
  }
  return ok
}
