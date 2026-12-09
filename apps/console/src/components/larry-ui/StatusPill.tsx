import type { ReactNode } from 'react'

export type StatusPillTone =
  | 'primary'
  | 'moss'
  | 'amber'
  | 'crimson'
  | 'indigo'
  | 'neutral'

export interface StatusPillProps {
  tone?: StatusPillTone
  size?: 'xs' | 'sm'
  dot?: boolean
  pulse?: boolean
  mono?: boolean
  className?: string
  children: ReactNode
}

const TONE_CLASS: Record<StatusPillTone, string> = {
  primary: 'bg-primary-soft text-primary-ink border-primary-border',
  moss: 'bg-moss-soft text-moss-ink border-moss-border',
  amber: 'bg-amber-soft text-amber-ink border-amber-border',
  crimson: 'bg-crimson-soft text-crimson-ink border-crimson-border',
  indigo: 'bg-indigo-soft text-indigo-ink border-indigo-border',
  neutral: 'bg-muted text-muted-foreground border-border',
}

const DOT_CLASS: Record<StatusPillTone, string> = {
  primary: 'bg-primary',
  moss: 'bg-moss',
  amber: 'bg-amber',
  crimson: 'bg-crimson',
  indigo: 'bg-indigo',
  neutral: 'bg-subtle',
}

export function StatusPill({
  tone = 'neutral',
  size = 'sm',
  dot = false,
  pulse = false,
  mono = false,
  className,
  children,
}: Readonly<StatusPillProps>) {
  return (
    <span
      data-slot="status-pill"
      data-tone={tone}
      className={[
        'inline-flex shrink-0 items-center gap-1.5 rounded-full border font-semibold whitespace-nowrap tabular-nums',
        size === 'xs' ? 'px-1.5 py-0.5 text-[10px] leading-tight' : 'px-2 py-0.5 text-[11px] leading-tight',
        mono && 'font-mono',
        TONE_CLASS[tone],
        className,
      ]
        .filter(Boolean)
        .join(' ')}
    >
      {dot && (
        <span
          aria-hidden="true"
          className={[
            'size-1.5 shrink-0 rounded-full',
            DOT_CLASS[tone],
            pulse && 'dot-live',
          ]
            .filter(Boolean)
            .join(' ')}
        />
      )}
      {children}
    </span>
  )
}
