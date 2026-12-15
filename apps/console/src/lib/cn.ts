export type ClassValue = string | false | null | undefined

/**
 * Join conditional CSS class names into a single space-separated string.
 */
export function cn(...parts: readonly ClassValue[]): string {
  return parts.filter(Boolean).join(' ')
}

export const joinClass = cn
