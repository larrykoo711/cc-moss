import ClaudeColor from '@lobehub/icons/es/Claude/components/Color.mjs'
import GeminiColor from '@lobehub/icons/es/Gemini/components/Color.mjs'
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

/**
 * Official larry-ui AI Brand Icon badge powered by `@lobehub/icons` leaf `.mjs` imports.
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
      ? 'border-primary-border/50 bg-primary-soft/75'
      : kind === 'agy'
        ? 'border-indigo-border/50 bg-indigo-soft/80'
        : kind === 'channel'
          ? 'border-moss-border/60 bg-moss-soft text-moss-ink'
          : 'border-border bg-surface-stage text-muted-foreground'

  const glyph =
    kind === 'claude' ? (
      <ClaudeColor size={iconPx} aria-hidden="true" />
    ) : kind === 'agy' ? (
      <GeminiColor size={iconPx} aria-hidden="true" />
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
