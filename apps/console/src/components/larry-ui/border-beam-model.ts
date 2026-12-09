/**
 * Shared linear light-beam style resolver for NavProgress.
 */

export interface BorderBeamColorStop {
  color: string
  percent: number
}

export type BorderBeamColor =
  | string
  | readonly string[]
  | readonly BorderBeamColorStop[]

export type BorderBeamPreset = 'mono' | 'brand' | 'ai' | 'spectrum' | 'gold' | 'emerald'
export type BeamStyleMode = 'mono' | 'beam'

export interface ResolvedLinearBeamStyle {
  fill: string
  track: string
  sheenGradient: string | null
  glowColor: string
  flowingFill: boolean
}

const PRESET_PRIMARY_COLOR: Readonly<Record<BorderBeamPreset, string>> = {
  mono: 'var(--brand-accent)',
  brand: 'var(--brand-accent)',
  ai: 'var(--chart-2)',
  spectrum: 'var(--chart-1)',
  gold: 'var(--gold-700)',
  emerald: 'var(--success)',
}

const PRESET_TRACK_STOPS: Readonly<Record<BorderBeamPreset, readonly string[]>> = {
  mono: ['var(--brand-accent)'],
  brand: ['var(--brand-accent)', 'var(--primary)', 'var(--pal-2)'],
  ai: ['var(--chart-2)', 'var(--chart-4)', 'var(--brand-accent)'],
  spectrum: ['var(--chart-1)', 'var(--chart-2)', 'var(--chart-4)', 'var(--chart-3)'],
  gold: ['var(--chart-3)', 'var(--gold-700)', 'var(--chart-3)'],
  emerald: ['var(--status-teal)', 'var(--success)', 'var(--status-teal)'],
}

export function toCssLength(value: number | string | undefined, fallbackPx: number): string {
  if (typeof value === 'number') {
    return Number.isFinite(value) ? `${value}px` : `${fallbackPx}px`
  }
  if (typeof value === 'string' && value.trim() !== '') {
    return value.trim()
  }
  return `${fallbackPx}px`
}

function isStopArray(
  color: readonly string[] | readonly BorderBeamColorStop[],
): color is readonly BorderBeamColorStop[] {
  return color.length > 0 && typeof color[0] === 'object' && color[0] !== null
}

function extractLinearColors(
  color: BorderBeamColor | undefined,
  preset: BorderBeamPreset,
): readonly string[] {
  if (typeof color === 'string' && color.trim() !== '') {
    return [color.trim()]
  }
  if (Array.isArray(color) && color.length > 0) {
    if (isStopArray(color)) {
      const sorted = [...color]
        .filter((s) => typeof s.color === 'string' && s.color.trim() !== '' && Number.isFinite(s.percent))
        .sort((a, b) => a.percent - b.percent)
        .map((s) => s.color.trim())
      if (sorted.length > 0) return sorted
    } else {
      const clean = (color as readonly string[]).map((c) => c.trim()).filter(Boolean)
      if (clean.length > 0) return clean
    }
  }
  return PRESET_TRACK_STOPS[preset] ?? PRESET_TRACK_STOPS.brand
}

export function resolveLinearBeamStyle(options?: {
  mode?: BeamStyleMode
  preset?: BorderBeamPreset
  color?: BorderBeamColor
}): ResolvedLinearBeamStyle {
  const mode: BeamStyleMode = options?.mode ?? 'mono'
  const preset: BorderBeamPreset = options?.preset ?? (mode === 'mono' ? 'mono' : 'brand')
  const colors = extractLinearColors(options?.color, preset)
  const leadColor =
    colors[colors.length - 1] ?? PRESET_PRIMARY_COLOR[preset] ?? PRESET_PRIMARY_COLOR.mono

  if (mode === 'mono') {
    const solid =
      options?.color !== undefined
        ? leadColor
        : PRESET_PRIMARY_COLOR[preset] ?? PRESET_PRIMARY_COLOR.mono
    return {
      fill: solid,
      track: `color-mix(in oklab, ${solid} 14%, transparent)`,
      sheenGradient: null,
      glowColor: `color-mix(in oklab, ${solid} 42%, transparent)`,
      flowingFill: false,
    }
  }

  if (colors.length <= 1) {
    const c = colors[0] ?? PRESET_PRIMARY_COLOR.mono
    return {
      fill: `linear-gradient(to right, color-mix(in oklab, ${c} 64%, transparent) 0%, ${c} 100%)`,
      track: `color-mix(in oklab, ${c} 14%, transparent)`,
      sheenGradient: `linear-gradient(to right, transparent 0%, color-mix(in oklab, white 38%, ${c}) 46%, color-mix(in oklab, white 82%, ${c}) 78%, transparent 100%)`,
      glowColor: `color-mix(in oklab, ${c} 58%, transparent)`,
      flowingFill: false,
    }
  }

  const loopStops = [...colors, colors[0]!]
  const fillStops = loopStops
    .map((c, idx) => `${c} ${Math.round((idx / (loopStops.length - 1)) * 100)}%`)
    .join(', ')

  return {
    fill: `linear-gradient(to right, ${fillStops})`,
    track: `color-mix(in oklab, ${leadColor} 14%, transparent)`,
    sheenGradient: `linear-gradient(to right, transparent 0%, color-mix(in oklab, white 48%, transparent) 48%, color-mix(in oklab, white 86%, transparent) 78%, transparent 100%)`,
    glowColor: `color-mix(in oklab, ${leadColor} 58%, transparent)`,
    flowingFill: true,
  }
}
