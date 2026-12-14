// @larry-ui-source: components/console/secret-mask-model.ts
/**
 * Framework-free identifier and PII masking utilities.
 * Masking replaces sensitive characters before rendering so raw values
 * are never placed in the DOM while hidden.
 */

export function maskIdentifier(raw: string): string {
  const trimmed = raw.trim()
  if (!trimmed) return '—'
  if (trimmed.startsWith('/')) {
    const segs = trimmed.split('/').filter(Boolean)
    const tail = segs.at(-1) ?? trimmed.slice(-4)
    return tail.length > 6 ? `••••/${tail.slice(-6)}` : `••••/${tail}`
  }
  const tail = trimmed.slice(-4)
  return `••••${tail}`
}

export function maskEmail(email: string): string {
  const at = email.lastIndexOf('@')
  if (at <= 0) return '•••'
  const local = email.slice(0, at)
  const visible = Math.min(2, Math.max(1, local.length - 1))
  return `${local.slice(0, visible)}•••${email.slice(at)}`
}

export function maskName(name: string): string {
  const trimmed = name.trim()
  if (!trimmed) return ''
  const chars = [...trimmed]
  return `${chars[0]}•••`
}
