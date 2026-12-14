// @larry-ui-source: components/console/column-filters.ts
/**
 * Order-insensitive equality check for TanStack Table `ColumnFiltersState`.
 * Prevents resetting facets back to defaults from triggering a false "filtered" indicator.
 */

export interface ColumnFilterEntry {
  id: string
  value: unknown
}

export function sameColumnFilters(
  a: readonly ColumnFilterEntry[],
  b: readonly ColumnFilterEntry[],
): boolean {
  if (a.length !== b.length) return false
  const mapA = new Map<string, unknown>(a.map((entry) => [entry.id, entry.value]))
  for (const entry of b) {
    if (!mapA.has(entry.id)) return false
    const va = mapA.get(entry.id)
    const vb = entry.value
    if (Array.isArray(va) && Array.isArray(vb)) {
      if (va.length !== vb.length) return false
      const sortedA = [...va].map(String).sort()
      const sortedB = [...vb].map(String).sort()
      if (sortedA.some((v, idx) => v !== sortedB[idx])) return false
    } else if (!Object.is(va, vb)) {
      return false
    }
  }
  return true
}
