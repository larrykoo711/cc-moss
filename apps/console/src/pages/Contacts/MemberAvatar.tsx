import { RiRobot2Fill, RiUserFill, RiVipCrownFill } from '@remixicon/react'
import { Tooltip as TooltipPrimitive } from 'radix-ui'
import { useEffect, useState, type ReactNode } from 'react'
import { StatusPill } from '../../components/larry-ui'

export interface MemberAvatarProfile {
  uid: string
  name: string
  username?: string | null
  initials: string
  member_kind?: 'human' | 'agent'
  is_owner?: boolean
  role?: string
  has_avatar?: boolean
  avatar_url?: string | null
}

const AVATAR_RING_CLASSES = [
  'bg-primary-soft text-primary-ink ring-1 ring-inset ring-primary-border',
  'bg-moss-soft text-moss-ink ring-1 ring-inset ring-moss-border',
  'bg-amber-soft text-amber-ink ring-1 ring-inset ring-amber-border',
  'bg-indigo-soft text-indigo-ink ring-1 ring-inset ring-indigo-border',
] as const

export function avatarRingFor(uid: string, idx = 0): string {
  let hash = idx
  for (let i = 0; i < uid.length; i++) {
    hash = (hash * 31 + uid.charCodeAt(i)) | 0
  }
  return AVATAR_RING_CLASSES[Math.abs(hash) % AVATAR_RING_CLASSES.length]!
}

const SIZE_MAP = {
  xs: {
    box: 'size-7',
    text: 'text-xs',
    badge: 'size-3.5 -right-0.5 -bottom-0.5 border-[1.5px]',
    badgeIcon: 'size-2',
  },
  sm: {
    box: 'size-8',
    text: 'text-xs',
    badge: 'size-3.5 -right-0.5 -bottom-0.5 border-[1.5px]',
    badgeIcon: 'size-2',
  },
  md: {
    box: 'size-[38px]',
    text: 'text-xs',
    badge: 'size-4 -right-0.5 -bottom-0.5 border-[1.5px]',
    badgeIcon: 'size-2.5',
  },
} as const

export interface MemberAvatarProps {
  member: MemberAvatarProfile
  size?: keyof typeof SIZE_MAP
  idx?: number
  ringClassName?: string
  showKindBadge?: boolean
}

/**
 * Unified Slack colleague / channel member avatar with crisp bottom-right corner
 * micro-badge distinguishing Owner (Crown), Agent (Robot), and Human (User).
 */
export function MemberAvatar({
  member,
  size = 'md',
  idx = 0,
  ringClassName,
  showKindBadge = true,
}: Readonly<MemberAvatarProps>) {
  const [imgBroken, setImgBroken] = useState(false)
  const spec = SIZE_MAP[size]
  const showImage = Boolean(member.has_avatar && member.avatar_url && !imgBroken)
  const isAgent = member.member_kind === 'agent'
  const isOwner = Boolean(member.is_owner)

  const badgeTone = isOwner
    ? 'bg-primary text-primary-foreground'
    : isAgent
      ? 'bg-indigo text-primary-foreground'
      : 'bg-moss text-primary-foreground'

  const badgeLabel = isOwner ? 'Owner' : isAgent ? 'Agent' : '真人'

  return (
    <span className="relative inline-flex shrink-0 select-none">
      {showImage ? (
        <img
          src={member.avatar_url!}
          alt={`${member.name} 头像`}
          loading="lazy"
          draggable={false}
          onError={() => setImgBroken(true)}
          className={[
            'larry-media-frame rounded-full object-cover',
            spec.box,
            ringClassName,
          ]
            .filter(Boolean)
            .join(' ')}
        />
      ) : (
        <span
          className={[
            'inline-flex items-center justify-center rounded-full font-mono font-bold',
            spec.box,
            spec.text,
            avatarRingFor(member.uid, idx),
            ringClassName,
          ]
            .filter(Boolean)
            .join(' ')}
        >
          {member.initials}
        </span>
      )}

      {showKindBadge && (
        <span
          aria-label={badgeLabel}
          data-slot="avatar-kind-badge"
          data-kind={isOwner ? 'owner' : isAgent ? 'agent' : 'human'}
          className={[
            'pointer-events-none absolute inline-flex items-center justify-center rounded-full border-card shadow-2xs',
            spec.badge,
            badgeTone,
          ].join(' ')}
        >
          {isOwner ? (
            <RiVipCrownFill className={spec.badgeIcon} aria-hidden="true" />
          ) : isAgent ? (
            <RiRobot2Fill className={spec.badgeIcon} aria-hidden="true" />
          ) : (
            <RiUserFill className={spec.badgeIcon} aria-hidden="true" />
          )}
        </span>
      )}
    </span>
  )
}

export interface MemberProfileTooltipProps {
  member: MemberAvatarProfile
  caption?: string
  side?: 'top' | 'right' | 'bottom' | 'left'
  disabled?: boolean
  children: ReactNode
}

/**
 * Rich hover mini profile card built on Radix Tooltip (inherits MossTooltipProvider 450ms delay).
 */
export function MemberProfileTooltip({
  member,
  caption,
  side = 'top',
  disabled = false,
  children,
}: Readonly<MemberProfileTooltipProps>) {
  const [open, setOpen] = useState(false)
  const effectiveOpen = disabled ? false : open

  useEffect(() => {
    if (disabled && open) {
      setOpen(false)
    }
  }, [disabled, open])

  const isAgent = member.member_kind === 'agent'
  const isOwner = Boolean(member.is_owner)
  const cleanRole = member.role?.trim()

  return (
    <TooltipPrimitive.Root
      open={effectiveOpen}
      onOpenChange={(next) => {
        setOpen(disabled ? false : next)
      }}
    >
      <TooltipPrimitive.Trigger asChild>{children}</TooltipPrimitive.Trigger>
      {!disabled && (
        <TooltipPrimitive.Portal>
          <TooltipPrimitive.Content
            side={side}
            sideOffset={8}
            className="larry-popover-surface z-50 w-60 max-w-[calc(100dvw-1.5rem)] rounded-[var(--r-popover)] border border-border bg-popover p-2.5 break-words [overflow-wrap:anywhere] text-popover-foreground shadow-[var(--shadow-md)] outline-none select-none"
          >
            <div className="flex items-start gap-2.5">
              <MemberAvatar member={member} size="sm" />
              <div className="min-w-0 flex-1 space-y-0.5">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="truncate text-xs font-semibold text-foreground">
                    {member.name}
                  </span>
                  {isOwner ? (
                    <StatusPill tone="primary" size="xs">
                      Owner
                    </StatusPill>
                  ) : (
                    <StatusPill tone={isAgent ? 'indigo' : 'moss'} size="xs">
                      {isAgent ? 'Agent' : '真人'}
                    </StatusPill>
                  )}
                </div>
                {member.username && (
                  <div className="truncate font-mono text-xs text-muted-foreground">
                    @{member.username}
                  </div>
                )}
                {cleanRole && cleanRole !== '团队成员' && (
                  <div className="line-clamp-2 text-xs leading-snug break-words [overflow-wrap:anywhere] text-muted-foreground">
                    {cleanRole}
                  </div>
                )}
                {caption && (
                  <div className="pt-0.5 text-xs font-medium break-words [overflow-wrap:anywhere] text-primary-ink">
                    {caption}
                  </div>
                )}
              </div>
            </div>
          </TooltipPrimitive.Content>
        </TooltipPrimitive.Portal>
      )}
    </TooltipPrimitive.Root>
  )
}
