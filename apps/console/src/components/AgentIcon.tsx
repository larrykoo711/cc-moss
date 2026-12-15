import { RiHashtag, RiTerminalBoxLine } from '@remixicon/react'
import { MossTooltip } from './larry-ui/Tooltip'

export interface AgentIconProps {
  agent?: string | null
  size?: 'xs' | 'sm'
  showTooltip?: boolean
}

function normalizeAgent(agent?: string | null): 'claude' | 'agy' | 'channel' | 'other' {
  const lower = (agent ?? '').trim().toLowerCase()
  if (lower.includes('claude')) return 'claude'
  if (lower.includes('agy') || lower.includes('antigravity') || lower.includes('gemini')) {
    return 'agy'
  }
  if (lower === 'channel' || lower.includes('slack') || lower.includes('pool')) return 'channel'
  return 'other'
}

export function agentDisplayName(agent?: string | null): string {
  const kind = normalizeAgent(agent)
  if (kind === 'claude') return 'Claude Code'
  if (kind === 'agy') return 'Antigravity'
  if (kind === 'channel') return '群聊隔离池'
  return agent?.trim() || '工作会话'
}

/** Static inline Claude sunburst spark mark (zero external icon-pack runtime overhead). */
function ClaudeSparkSvg({ size }: Readonly<{ size: number }>) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      className="shrink-0"
    >
      <path d="M12 2.2c.55 0 .98.42 1.03.97l.54 5.9 3.68-4.63a1.03 1.03 0 0 1 1.62 1.27l-3.6 4.7 5.75-1.45a1.03 1.03 0 0 1 .5 2l-5.73 1.53 5.28 2.68a1.03 1.03 0 0 1-.93 1.84l-5.32-2.61 2.52 5.36a1.03 1.03 0 0 1-1.86.88l-2.6-5.33-.54 5.9a1.03 1.03 0 0 1-2.06 0l-.54-5.9-3.68 4.63a1.03 1.03 0 0 1-1.62-1.27l3.6-4.7-5.75 1.45a1.03 1.03 0 0 1-.5-2l5.73-1.53-5.28-2.68a1.03 1.03 0 0 1 .93-1.84l5.32 2.61-2.52-5.36a1.03 1.03 0 0 1 1.86-.88l2.6 5.33.54-5.9c.05-.55.48-.97 1.03-.97Z" />
    </svg>
  )
}

/** Static inline Gemini / Antigravity four-point star mark (zero external icon-pack runtime overhead). */
function GeminiStarSvg({ size }: Readonly<{ size: number }>) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      className="shrink-0"
    >
      <path d="M12 2c.38 5.26 4.74 9.62 10 10-5.26.38-9.62 4.74-10 10-.38-5.26-4.74-9.62-10-10 5.26-.38 9.62-4.74 10-10Z" />
    </svg>
  )
}

/**
 * Compact AI runtime brand badge powered by zero-dependency inline SVGs.
 */
export function AgentIcon({
  agent,
  size = 'sm',
  showTooltip = true,
}: Readonly<AgentIconProps>) {
  const kind = normalizeAgent(agent)
  const label = agentDisplayName(agent)
  const boxClass = size === 'xs' ? 'size-4.5 rounded-[5px]' : 'size-5.5 rounded-[6px]'
  const iconPx = size === 'xs' ? 12 : 14
  const svgClass = size === 'xs' ? 'size-3' : 'size-3.5'

  const toneClass =
    kind === 'claude'
      ? 'border-primary-border/50 bg-primary-soft/75 text-primary-ink'
      : kind === 'agy'
        ? 'border-indigo-border/50 bg-indigo-soft/80 text-indigo-ink'
        : kind === 'channel'
          ? 'border-moss-border/60 bg-moss-soft text-moss-ink'
          : 'border-border bg-surface-stage text-muted-foreground'

  const glyph =
    kind === 'claude' ? (
      <ClaudeSparkSvg size={iconPx} />
    ) : kind === 'agy' ? (
      <GeminiStarSvg size={iconPx} />
    ) : kind === 'channel' ? (
      <RiHashtag className={svgClass} aria-hidden="true" />
    ) : (
      <RiTerminalBoxLine className={svgClass} aria-hidden="true" />
    )

  const badge = (
    <span
      role="img"
      aria-label={label}
      className={[
        'inline-flex shrink-0 items-center justify-center border',
        boxClass,
        toneClass,
      ].join(' ')}
    >
      {glyph}
    </span>
  )

  return showTooltip ? <MossTooltip content={label}>{badge}</MossTooltip> : badge
}
