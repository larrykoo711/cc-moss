import {
  RiAddLine,
  RiArrowDownSLine,
  RiCheckLine,
  RiCloseLine,
  RiFolder3Line,
  RiSearchLine,
} from '@remixicon/react'
import { Command } from 'cmdk'
import { Popover as PopoverPrimitive } from 'radix-ui'
import { useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { AgentIcon, agentDisplayName } from '../../components/AgentIcon'
import { CcMossIcon } from '../../components/CcMossIcon'
import { isComposingKey, StatusPill } from '../../components/larry-ui'
import type { TeamSessionNode } from '../../lib/types'
import { PRESET_ROLE_OPTIONS } from './roleMeta'
import { sessionStatusMeta } from './sessionStatus'

export interface SessionPickerOption {
  value: string
  label: string
  kind: 'moss' | 'session'
  session?: TeamSessionNode
  mossBackend?: string
  mossRunning?: boolean
  subtitle?: string
  searchText: string
}

export interface SessionPickerProps {
  value: string
  onValueChange: (next: string) => void
  options: readonly SessionPickerOption[]
  ariaLabel: string
  placeholder?: string
  searchPlaceholder?: string
  disabled?: boolean
}

/**
 * Searchable Radix Popover + cmdk Combobox for picking a superior or peer session.
 * Renders Claude / Antigravity / Moss icons alongside live status pills in both
 * the trigger and every dropdown row.
 */
export function SessionPicker({
  value,
  onValueChange,
  options,
  ariaLabel,
  placeholder = '选择会话…',
  searchPlaceholder = '搜索会话名称、角色、小组或代理…',
  disabled = false,
}: Readonly<SessionPickerProps>) {
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')

  const selected = useMemo(
    () => options.find((opt) => opt.value === value) ?? null,
    [options, value],
  )

  const handleOpenChange = (next: boolean) => {
    setOpen(next)
    if (!next) setQuery('')
  }

  const renderBadge = (opt: SessionPickerOption) => {
    if (opt.kind === 'moss') {
      return (
        <StatusPill tone={opt.mossRunning ? 'moss' : 'neutral'} size="xs" dot pulse={opt.mossRunning}>
          L1 主脑
        </StatusPill>
      )
    }
    if (!opt.session) return null
    const st = sessionStatusMeta(opt.session)
    return (
      <StatusPill tone={st.tone} size="xs" dot pulse={st.pulse}>
        {st.label}
      </StatusPill>
    )
  }

  const renderLeadingIcon = (opt: SessionPickerOption) => {
    if (opt.kind === 'moss') {
      return <CcMossIcon className="block size-4 shrink-0" />
    }
    return <AgentIcon agent={opt.session?.agent ?? 'claude'} size="xs" showTooltip={false} />
  }

  return (
    <PopoverPrimitive.Root modal open={open} onOpenChange={handleOpenChange}>
      <PopoverPrimitive.Trigger asChild>
        <button
          type="button"
          role="combobox"
          aria-expanded={open}
          aria-label={ariaLabel}
          disabled={disabled}
          data-slot="team-session-picker-trigger"
          className="flex h-9 w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 text-left text-xs text-foreground shadow-[var(--shadow-sm)] transition-colors hover:border-primary-border hover:bg-primary-soft/25 focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/25 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50"
        >
          {selected ? (
            <span className="flex min-w-0 flex-1 items-center justify-between gap-2">
              <span className="flex min-w-0 items-center gap-2">
                {renderLeadingIcon(selected)}
                <span className="truncate font-medium text-foreground">{selected.label}</span>
              </span>
              <span className="shrink-0">{renderBadge(selected)}</span>
            </span>
          ) : (
            <span className="truncate text-muted-foreground">{placeholder}</span>
          )}
          <RiArrowDownSLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        </button>
      </PopoverPrimitive.Trigger>

      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          align="start"
          sideOffset={4}
          collisionPadding={12}
          className="console-popover-surface larry-popover-surface z-[70] w-[var(--radix-popover-trigger-width)] min-w-[300px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-0 text-popover-foreground shadow-[var(--shadow-lg)]"
        >
          <Command shouldFilter>
            <div className="flex items-center gap-2 border-b border-border px-2.5 py-2">
              <RiSearchLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
              <Command.Input
                value={query}
                onValueChange={setQuery}
                onKeyDown={(e) => {
                  if (isComposingKey(e)) e.stopPropagation()
                }}
                placeholder={searchPlaceholder}
                className="w-full bg-transparent text-xs text-foreground placeholder:text-subtle focus:outline-none"
              />
              {query && (
                <button
                  type="button"
                  aria-label="清空搜索"
                  onClick={() => setQuery('')}
                  className="inline-flex size-4.5 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
                >
                  <RiCloseLine className="size-3" aria-hidden="true" />
                </button>
              )}
            </div>

            <Command.List className="max-h-72 overflow-y-auto overscroll-contain p-1">
              <Command.Empty className="px-3 py-6 text-center text-xs text-muted-foreground">
                未找到匹配的会话
              </Command.Empty>
              {options.map((opt) => {
                const isSelected = opt.value === value
                return (
                  <Command.Item
                    key={opt.value}
                    value={opt.searchText}
                    onSelect={() => {
                      onValueChange(opt.value)
                      handleOpenChange(false)
                    }}
                    className="flex cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] px-2 py-2 text-xs text-popover-foreground outline-none select-none data-[selected=true]:bg-primary-soft/80 data-[selected=true]:text-primary-ink"
                  >
                    <div className="flex min-w-0 flex-1 items-center gap-2">
                      {renderLeadingIcon(opt)}
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate font-medium text-foreground">{opt.label}</span>
                          {opt.kind === 'session' && opt.session && (
                            <span className="shrink-0 text-xs text-muted-foreground">
                              {agentDisplayName(opt.session.agent)}
                            </span>
                          )}
                        </div>
                        {opt.subtitle && (
                          <div className="truncate text-xs text-muted-foreground">
                            {opt.subtitle}
                          </div>
                        )}
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      {renderBadge(opt)}
                      <span className="inline-flex w-3.5 justify-center text-primary">
                        {isSelected && <RiCheckLine className="size-3.5" aria-hidden="true" />}
                      </span>
                    </div>
                  </Command.Item>
                )
              })}
            </Command.List>
          </Command>
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  )
}

export interface GroupPickerOption {
  name: string
  sessionCount: number
  runningCount: number
}

export interface GroupPickerProps {
  value: string
  onValueChange: (next: string) => void
  options: readonly GroupPickerOption[]
  ariaLabel: string
  disabled?: boolean
}

/**
 * Searchable work-group selector displaying non-worktree squad names + live session counts,
 * with inline custom group creation.
 */
export function GroupPicker({
  value,
  onValueChange,
  options,
  ariaLabel,
  disabled = false,
}: Readonly<GroupPickerProps>) {
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')

  const trimmedValue = value.trim()
  const selectedMeta = useMemo(
    () => options.find((g) => g.name.toLowerCase() === trimmedValue.toLowerCase()) ?? null,
    [options, trimmedValue],
  )

  const trimmedQuery = query.trim()
  const exactExists = useMemo(
    () =>
      trimmedQuery.length > 0 &&
      options.some((g) => g.name.toLowerCase() === trimmedQuery.toLowerCase()),
    [options, trimmedQuery],
  )

  const handleOpenChange = (next: boolean) => {
    setOpen(next)
    if (!next) setQuery('')
  }

  const canClear = trimmedValue.length > 0 && !disabled

  return (
    <PopoverPrimitive.Root modal open={open} onOpenChange={handleOpenChange}>
      <div className="relative flex w-full items-center">
        <PopoverPrimitive.Trigger asChild>
          <button
            type="button"
            role="combobox"
            aria-expanded={open}
            aria-label={ariaLabel}
            disabled={disabled}
            data-slot="team-group-picker-trigger"
            className={[
              'flex h-9 w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control)] border border-border-control bg-input-surface pl-2.5 text-left text-xs text-foreground shadow-[var(--shadow-sm)] transition-colors hover:border-primary-border hover:bg-primary-soft/25 focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/25 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50',
              canClear ? 'pr-8' : 'pr-2.5',
            ].join(' ')}
          >
            <span className="flex min-w-0 flex-1 items-center justify-between gap-2">
              <span className="flex min-w-0 items-center gap-2">
                <RiFolder3Line className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
                {trimmedValue ? (
                  <span className="truncate font-mono font-medium text-foreground">
                    {trimmedValue}
                  </span>
                ) : (
                  <span className="truncate text-muted-foreground">直属 / 不分组</span>
                )}
              </span>
              {selectedMeta && (
                <span className="shrink-0 rounded-full border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-xs font-medium text-muted-foreground tabular-nums">
                  {selectedMeta.sessionCount} 个会话
                </span>
              )}
            </span>
            {!canClear && (
              <RiArrowDownSLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
            )}
          </button>
        </PopoverPrimitive.Trigger>
        {canClear && (
          <button
            type="button"
            aria-label="清除工作小组"
            onClick={() => onValueChange('')}
            className="absolute right-2 inline-flex size-5 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-muted hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30"
          >
            <RiCloseLine className="size-3.5" aria-hidden="true" />
          </button>
        )}
      </div>

      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          align="start"
          sideOffset={4}
          collisionPadding={12}
          className="console-popover-surface larry-popover-surface z-[70] w-[var(--radix-popover-trigger-width)] min-w-[280px] overflow-hidden rounded-[var(--r-popover)] border border-border bg-popover p-0 text-popover-foreground shadow-[var(--shadow-lg)]"
        >
          <Command shouldFilter>
            <div className="flex items-center gap-2 border-b border-border px-2.5 py-2">
              <RiSearchLine className="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
              <Command.Input
                value={query}
                onValueChange={setQuery}
                onKeyDown={(e) => {
                  if (isComposingKey(e)) e.stopPropagation()
                }}
                placeholder="搜索或输入新工作小组名称…"
                className="w-full bg-transparent text-xs text-foreground placeholder:text-subtle focus:outline-none"
              />
              {query && (
                <button
                  type="button"
                  aria-label="清空搜索"
                  onClick={() => setQuery('')}
                  className="inline-flex size-4.5 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
                >
                  <RiCloseLine className="size-3" aria-hidden="true" />
                </button>
              )}
            </div>

            <Command.List className="max-h-64 overflow-y-auto overscroll-contain p-1">
              <Command.Item
                value="__none__ 直属 不分组 无分组 清空"
                onSelect={() => {
                  onValueChange('')
                  handleOpenChange(false)
                }}
                className="mb-1 flex cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border-b border-border/60 px-2.5 py-2 text-xs text-popover-foreground outline-none select-none data-[selected=true]:bg-primary-soft/80 data-[selected=true]:text-primary-ink"
              >
                <span className="flex min-w-0 items-center gap-2">
                  <RiCloseLine className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span className="truncate font-medium text-muted-foreground">直属 / 不分组</span>
                </span>
                <span className="inline-flex w-3.5 shrink-0 justify-center text-primary">
                  {!trimmedValue && <RiCheckLine className="size-3.5" aria-hidden="true" />}
                </span>
              </Command.Item>

              {options.map((g) => {
                const isSelected = g.name.toLowerCase() === trimmedValue.toLowerCase()
                return (
                  <Command.Item
                    key={g.name}
                    value={`${g.name} ${g.sessionCount}`}
                    onSelect={() => {
                      onValueChange(g.name)
                      handleOpenChange(false)
                    }}
                    className="flex cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] px-2.5 py-2 text-xs text-popover-foreground outline-none select-none data-[selected=true]:bg-primary-soft/80 data-[selected=true]:text-primary-ink"
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <RiFolder3Line className="size-3.5 shrink-0 text-moss" aria-hidden="true" />
                      <span className="truncate font-mono font-medium text-foreground">
                        {g.name}
                      </span>
                    </span>
                    <span className="flex shrink-0 items-center gap-1.5">
                      <span className="rounded-full border border-border bg-surface-stage px-1.5 py-0.5 font-mono text-xs font-medium text-muted-foreground tabular-nums">
                        {g.sessionCount} 个会话
                      </span>
                      <span className="inline-flex w-3.5 justify-center text-primary">
                        {isSelected && <RiCheckLine className="size-3.5" aria-hidden="true" />}
                      </span>
                    </span>
                  </Command.Item>
                )
              })}

              {trimmedQuery.length > 0 && !exactExists && (
                <Command.Item
                  value={`__create__ ${trimmedQuery}`}
                  onSelect={() => {
                    onValueChange(trimmedQuery)
                    handleOpenChange(false)
                  }}
                  className="mt-1 flex cursor-pointer items-center gap-2 rounded-[var(--r-control-sm)] border-t border-border/70 px-2.5 py-2 text-xs font-medium text-primary-ink outline-none select-none data-[selected=true]:bg-primary-soft/80"
                >
                  <RiAddLine className="size-3.5 shrink-0" aria-hidden="true" />
                  <span className="truncate">新建工作小组「{trimmedQuery}」</span>
                </Command.Item>
              )}

              {options.length === 0 && !trimmedQuery && (
                <div className="px-3 py-5 text-center text-xs text-muted-foreground">
                  输入名称以创建工作小组
                </div>
              )}
            </Command.List>
          </Command>
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  )
}

export interface RolePillSwitchProps {
  value: string
  onValueChange: (next: string) => void
  disabled?: boolean
}

/**
 * Compact segmented pill-switch bar for organization role selection, using
 * shared semantic role icons (`roleMeta.tsx`) mirrored directly onto topology cards.
 */
export function RolePillSwitch({
  value,
  onValueChange,
  disabled = false,
}: Readonly<RolePillSwitchProps>) {
  const trimmed = value.trim()
  const normalized = trimmed.toLowerCase()
  const isCustom =
    normalized.length > 0 && !PRESET_ROLE_OPTIONS.some((r) => r.value === normalized)

  const buttonRefs = useRef<Array<HTMLButtonElement | null>>([])
  const allValues = useMemo(
    () => (isCustom ? [...PRESET_ROLE_OPTIONS.map((r) => r.value), trimmed] : PRESET_ROLE_OPTIONS.map((r) => r.value)),
    [isCustom, trimmed],
  )
  const activeIndex = useMemo(() => {
    if (isCustom) return PRESET_ROLE_OPTIONS.length
    const idx = PRESET_ROLE_OPTIONS.findIndex((r) => r.value === normalized)
    return idx >= 0 ? idx : 0
  }, [isCustom, normalized])

  const handleRadioKeyDown = (e: KeyboardEvent<HTMLButtonElement>, idx: number) => {
    if (disabled) return
    const total = allValues.length
    let nextIdx: number | null = null
    if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
      nextIdx = (idx + 1) % total
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
      nextIdx = (idx - 1 + total) % total
    } else if (e.key === 'Home') {
      nextIdx = 0
    } else if (e.key === 'End') {
      nextIdx = total - 1
    }
    if (nextIdx !== null) {
      e.preventDefault()
      onValueChange(allValues[nextIdx]!)
      buttonRefs.current[nextIdx]?.focus()
    }
  }

  return (
    <div
      role="radiogroup"
      aria-label="角色定位"
      data-slot="team-role-pill-switch"
      className="flex flex-wrap gap-1.5 rounded-[var(--r-control)] border border-border-control/75 bg-secondary p-1"
    >
      {PRESET_ROLE_OPTIONS.map((choice, idx) => {
        const active = !isCustom && normalized === choice.value
        return (
          <button
            key={choice.value || '__none__'}
            ref={(el) => {
              buttonRefs.current[idx] = el
            }}
            type="button"
            role="radio"
            aria-checked={active}
            tabIndex={idx === activeIndex ? 0 : -1}
            disabled={disabled}
            onClick={() => onValueChange(choice.value)}
            onKeyDown={(e) => handleRadioKeyDown(e, idx)}
            className={[
              'inline-flex h-7.5 flex-1 min-w-[78px] cursor-pointer items-center justify-center gap-1 rounded-[var(--r-control-sm)] px-2 text-xs transition-[background-color,color,transform] duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50',
              active
                ? 'bg-primary font-semibold text-primary-foreground shadow-xs'
                : 'font-medium text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground',
            ].join(' ')}
          >
            <span className={active ? 'text-primary-foreground' : 'opacity-75'}>
              {choice.renderIcon('size-3')}
            </span>
            <span>{choice.label}</span>
          </button>
        )
      })}
      {isCustom && (
        <button
          ref={(el) => {
            buttonRefs.current[PRESET_ROLE_OPTIONS.length] = el
          }}
          type="button"
          role="radio"
          aria-checked
          tabIndex={activeIndex === PRESET_ROLE_OPTIONS.length ? 0 : -1}
          disabled={disabled}
          onClick={() => onValueChange(trimmed)}
          onKeyDown={(e) => handleRadioKeyDown(e, PRESET_ROLE_OPTIONS.length)}
          className="inline-flex h-7.5 cursor-pointer items-center justify-center gap-1 rounded-[var(--r-control-sm)] bg-primary px-2.5 text-xs font-semibold text-primary-foreground shadow-xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35 enabled:active:scale-[0.96] motion-reduce:active:scale-100 disabled:cursor-not-allowed disabled:opacity-50"
        >
          <span>{trimmed}</span>
        </button>
      )}
    </div>
  )
}

const WORKTREE_PATH_RE = /(?:^|\/)(?:\.claude\/worktrees|\.worktrees|worktrees)\/([^/]+)/i

/**
 * Derive non-worktree project group options with accurate session counts.
 * Any ephemeral worktree folder name (from `.worktrees/*`, `.claude/worktrees/*`,
 * or `worktrees/*`) is excluded from the group dropdown so only true project squads appear.
 */
export function buildProjectGroupOptions(nodes: readonly TeamSessionNode[]): GroupPickerOption[] {
  const worktreeLeafNames = new Set<string>()
  for (const n of nodes) {
    const normalizedCwd = n.cwd.replace(/\\/g, '/')
    const match = WORKTREE_PATH_RE.exec(normalizedCwd)
    if (match?.[1]) {
      worktreeLeafNames.add(match[1].trim().toLowerCase())
    }
  }

  const bucket = new Map<string, { name: string; sessionCount: number; runningCount: number }>()
  for (const n of nodes) {
    const raw = n.team_group?.trim()
    if (!raw) continue
    const key = raw.toLowerCase()
    // Exclude ephemeral worktree leaf names if a historical session was tagged with one
    if (worktreeLeafNames.has(key)) continue
    const existing = bucket.get(key)
    if (existing) {
      existing.sessionCount += 1
      if (n.status === 'running') existing.runningCount += 1
    } else {
      bucket.set(key, {
        name: raw,
        sessionCount: 1,
        runningCount: n.status === 'running' ? 1 : 0,
      })
    }
  }

  return [...bucket.values()].sort((a, b) => {
    if (b.sessionCount !== a.sessionCount) return b.sessionCount - a.sessionCount
    return a.name.localeCompare(b.name)
  })
}
