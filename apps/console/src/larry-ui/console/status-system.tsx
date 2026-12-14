// @larry-ui-source: components/console/status-system.tsx
import {
  RiAlarmWarningFill,
  RiArchiveFill,
  RiCalculatorFill,
  RiDashboard3Fill,
  RiKeyFill,
} from '@remixicon/react'
import { Tooltip } from 'radix-ui'
import type { ComponentType } from 'react'

export type StatusPaletteKey =
  | 'grey'
  | 'green'
  | 'amber'
  | 'red'
  | 'indigo'
  | 'orange'
  | 'rose'
  | 'teal'

export interface StatusMeta {
  label: string
  className: string
  dot: string
  text: string
  row: string
  card: string
}

/**
 * 8 semantic status palettes built exclusively on Light/Dark semantic tokens
 * (zero hardcoded hex values).
 */
export const STATUS_PALETTES: Record<StatusPaletteKey, Omit<StatusMeta, 'label'>> = {
  grey: {
    className: 'bg-muted text-muted-foreground border-border',
    dot: 'bg-muted-foreground/65',
    text: 'text-muted-foreground',
    row: 'text-muted-foreground [&_svg]:opacity-70',
    card: 'bg-muted/45 border-border',
  },
  green: {
    className: 'bg-success/12 text-success border-transparent',
    dot: 'bg-success',
    text: 'text-success',
    row: '',
    card: 'bg-success/[0.06] border-success/30',
  },
  amber: {
    className: 'bg-warning-bg text-warning-foreground border-warning-border/60',
    dot: 'bg-gold-700',
    text: 'text-warning-foreground',
    row: 'bg-warning-bg/70 text-foreground',
    card: 'bg-warning-bg border-warning-border',
  },
  red: {
    className: 'bg-destructive/12 text-destructive border-transparent',
    dot: 'bg-destructive',
    text: 'text-destructive',
    row: 'bg-destructive/[0.06] text-foreground',
    card: 'bg-destructive/[0.06] border-destructive/30',
  },
  indigo: {
    className:
      'bg-[var(--status-indigo-bg)] text-[var(--status-indigo)] border-[var(--status-indigo-border)]',
    dot: 'bg-[var(--status-indigo)]',
    text: 'text-[var(--status-indigo)]',
    row: '',
    card: 'bg-[var(--status-indigo-bg)] border-[var(--status-indigo-border)]',
  },
  orange: {
    className:
      'bg-[var(--status-orange-bg)] text-[var(--status-orange)] border-[var(--status-orange-border)]',
    dot: 'bg-[var(--status-orange)]',
    text: 'text-[var(--status-orange)]',
    row: '',
    card: 'bg-[var(--status-orange-bg)] border-[var(--status-orange-border)]',
  },
  rose: {
    className:
      'bg-[var(--status-rose-bg)] text-[var(--status-rose)] border-[var(--status-rose-border)]',
    dot: 'bg-[var(--status-rose)]',
    text: 'text-[var(--status-rose)]',
    row: 'bg-[var(--status-rose-bg)]',
    card: 'bg-[var(--status-rose-bg)] border-[var(--status-rose-border)]',
  },
  teal: {
    className:
      'bg-[var(--status-teal-bg)] text-[var(--status-teal)] border-[var(--status-teal-border)]',
    dot: 'bg-[var(--status-teal)]',
    text: 'text-[var(--status-teal)]',
    row: '',
    card: 'bg-[var(--status-teal-bg)] border-[var(--status-teal-border)]',
  },
}

export const STATUS_META: Record<string, StatusMeta> = {
  draft: { label: '草稿', ...STATUS_PALETTES.amber },
  active: { label: '启用', ...STATUS_PALETTES.green },
  disabled: { label: '停用', ...STATUS_PALETTES.red },
  archived: {
    label: '归档',
    className: 'bg-secondary text-muted-foreground border-transparent line-through',
    dot: 'bg-muted-foreground/45',
    text: 'text-muted-foreground line-through',
    row: 'bg-muted/55 text-muted-foreground',
    card: 'bg-muted/55 border-border',
  },
  on: { label: '开', ...STATUS_PALETTES.green },
  off: { label: '关', ...STATUS_PALETTES.grey },
  healthy: { label: '正常', ...STATUS_PALETTES.green },
  degraded: { label: '劣化', ...STATUS_PALETTES.amber },
  down: { label: '不可用', ...STATUS_PALETTES.red },
  unknown: { label: '未知', ...STATUS_PALETTES.grey },
  pending: { label: '待处理', ...STATUS_PALETTES.indigo },
  succeeded: { label: '已完成', ...STATUS_PALETTES.green },
  failed: { label: '失败', ...STATUS_PALETTES.red },
  refunded: { label: '已退款', ...STATUS_PALETTES.grey },
  canceled: { label: '已取消', ...STATUS_PALETTES.grey },
  deprecation_warning: { label: '即将废弃', ...STATUS_PALETTES.rose },
  deprecated: { label: '已废弃', ...STATUS_PALETTES.rose },
  breaker_open: { label: '已摘除', ...STATUS_PALETTES.red },
  breaker_half_open: { label: '半开探测', ...STATUS_PALETTES.orange },
  breaker_rate_limited: { label: '限流冻结', ...STATUS_PALETTES.teal },
  breaker_frozen: { label: '账号冻结', ...STATUS_PALETTES.rose },
  quota_near: { label: '临近配额', ...STATUS_PALETTES.amber },
  quota_full: { label: '配额已满', ...STATUS_PALETTES.red },
  missing: { label: '缺失', ...STATUS_PALETTES.grey },
  ok: { label: '正常', ...STATUS_PALETTES.green },
  error: { label: '异常', ...STATUS_PALETTES.red },
}

const FALLBACK_META: StatusMeta = {
  label: '—',
  ...STATUS_PALETTES.grey,
}

export type StatusLabels = Partial<Record<string, string | Partial<StatusMeta>>>

export function resolveStatusMeta(
  value: string | null | undefined,
  labels?: StatusLabels,
): StatusMeta {
  if (!value) return FALLBACK_META
  const base = STATUS_META[value] ?? { ...FALLBACK_META, label: value }
  const override = labels?.[value]
  if (!override) return base
  return typeof override === 'string'
    ? { ...base, label: override }
    : { ...base, ...override }
}

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export type StatusBadgeVariant = 'pill' | 'text' | 'dot'

/**
 * Unified semantic status indicator supporting 3 visual variants via `variant`:
 * - `'pill'` (default): tinted capsule with dot + text
 * - `'text'`: bare dot + semantic text (for menus, filter lists, inline summaries)
 * - `'dot'`: compact dot-only indicator with accessible `aria-label` (also supports legacy `dotOnly`)
 */
export function StatusBadge({
  value,
  labels,
  variant,
  dotOnly = false,
  className,
}: Readonly<{
  value: string | null | undefined
  labels?: StatusLabels
  variant?: StatusBadgeVariant
  dotOnly?: boolean
  className?: string
}>) {
  const meta = resolveStatusMeta(value, labels)
  const resolvedVariant: StatusBadgeVariant = variant ?? (dotOnly ? 'dot' : 'pill')

  if (resolvedVariant === 'dot') {
    return (
      <span
        data-slot="status-dot"
        data-status={value ?? ''}
        role="img"
        aria-label={meta.label}
        className={joinClass('inline-block size-2 shrink-0 rounded-full', meta.dot, className)}
      />
    )
  }

  if (resolvedVariant === 'text') {
    return (
      <span
        data-slot="status-text"
        data-status={value ?? ''}
        className={joinClass('inline-flex items-center gap-1.5 text-xs font-medium', meta.text, className)}
      >
        <span className={joinClass('size-1.5 shrink-0 rounded-full', meta.dot)} aria-hidden />
        <span>{meta.label}</span>
      </span>
    )
  }

  return (
    <span
      data-slot="status-badge"
      data-status={value ?? ''}
      className={joinClass(
        'inline-flex h-5 items-center gap-1.5 rounded-md border px-1.5 text-[11px] font-medium whitespace-nowrap',
        meta.className,
        className,
      )}
    >
      <span className={joinClass('size-1.5 shrink-0 rounded-full', meta.dot)} aria-hidden />
      <span>{meta.label}</span>
    </span>
  )
}

/** Text-only dot + label preset delegating directly to unified `StatusBadge(variant="text")`. */
export function StatusText({
  value,
  labels,
  className,
}: Readonly<{
  value: string | null | undefined
  labels?: StatusLabels
  className?: string
}>) {
  return <StatusBadge value={value} labels={labels} variant="text" className={className} />
}

export type GateLayer = {
  layer: string
  label: string
  status: string
}

export type GateConditionKey =
  | 'credential_missing'
  | 'pricing_missing'
  | 'quota_missing'
  | 'deprecation_warning'
  | 'deprecated'

export interface RoutingGateInfo {
  routable: boolean
  archived?: boolean
  recoveryHint?: string
  chain: readonly GateLayer[]
  conditions?: readonly GateConditionKey[]
}

const CONDITION_META: Record<
  GateConditionKey,
  {
    icon: ComponentType<{ className?: string; 'aria-hidden'?: boolean | 'true' | 'false' }>
    label: string
    colorClass: string
  }
> = {
  credential_missing: {
    icon: RiKeyFill,
    label: '缺少凭据',
    colorClass: 'text-[var(--status-orange)]',
  },
  pricing_missing: {
    icon: RiCalculatorFill,
    label: '缺少定价',
    colorClass: 'text-[var(--status-indigo)]',
  },
  quota_missing: {
    icon: RiDashboard3Fill,
    label: '缺少配额',
    colorClass: 'text-[var(--status-teal)]',
  },
  deprecation_warning: {
    icon: RiAlarmWarningFill,
    label: '即将废弃',
    colorClass: 'text-[var(--status-rose)]',
  },
  deprecated: {
    icon: RiArchiveFill,
    label: '已废弃',
    colorClass: 'text-[var(--status-rose)]',
  },
}

/** 4px multi-layer vertical routing-gate bar mounted on the left edge of a table cell. */
export function StatusStack({
  gate,
  labels,
  className,
}: Readonly<{
  gate: RoutingGateInfo
  labels?: StatusLabels
  className?: string
}>) {
  const summary = gate.chain
    .map((seg) => `${seg.label}: ${resolveStatusMeta(gate.archived ? 'archived' : seg.status, labels).label}`)
    .join(' -> ')

  return (
    <span
      role="img"
      aria-label={summary}
      data-slot="status-stack"
      data-routable={gate.routable ? 'true' : 'false'}
      className={joinClass('inline-flex h-full w-1 flex-col overflow-hidden rounded-full', className)}
    >
      {gate.chain.map((seg) => {
        const meta = resolveStatusMeta(gate.archived ? 'archived' : seg.status, labels)
        return (
          <span
            key={seg.layer}
            data-layer={seg.layer}
            className={joinClass('min-h-0 flex-1 border border-border/40', meta.dot)}
          />
        )
      })}
    </span>
  )
}

/** Condition glyph cluster with Radix Tooltip (450ms hover-intent, zero native title=). */
export function ConditionIcons({
  conditions,
  labels,
  className,
}: Readonly<{
  conditions: readonly GateConditionKey[]
  labels?: Partial<Record<GateConditionKey, string>>
  className?: string
}>) {
  if (conditions.length === 0) return null
  return (
    <Tooltip.Provider delayDuration={450}>
      <Tooltip.Root>
        <Tooltip.Trigger asChild>
          <span
            tabIndex={0}
            data-slot="condition-icons"
            className={joinClass(
              'inline-flex shrink-0 cursor-help items-center gap-1 rounded outline-none focus-visible:ring-2 focus-visible:ring-ring',
              className,
            )}
          >
            {conditions.map((key) => {
              const item = CONDITION_META[key]
              const Icon = item.icon
              const resolvedLabel = labels?.[key] ?? item.label
              return (
                <span
                  key={key}
                  role="img"
                  aria-label={resolvedLabel}
                  className={joinClass('inline-flex size-4 items-center justify-center', item.colorClass)}
                >
                  <Icon className="size-3.5" aria-hidden="true" />
                </span>
              )
            })}
          </span>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content
            sideOffset={6}
            className="z-50 max-w-[240px] origin-[var(--radix-tooltip-content-transform-origin)] rounded-lg border border-border bg-popover px-2.5 py-2 text-xs text-popover-foreground shadow-md break-words [overflow-wrap:anywhere]"
          >
            <div className="space-y-1">
              {conditions.map((key) => {
                const item = CONDITION_META[key]
                const Icon = item.icon
                const resolvedLabel = labels?.[key] ?? item.label
                return (
                  <div key={key} className="flex items-center gap-1.5">
                    <Icon
                      className={joinClass('size-3.5 shrink-0', item.colorClass)}
                      aria-hidden="true"
                    />
                    <span>{resolvedLabel}</span>
                  </div>
                )
              })}
            </div>
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </Tooltip.Provider>
  )
}

/** Horizontal status chain for detail drawers where horizontal space is available. */
export function StatusChain({
  gate,
  labels,
  conditionLabels,
  className,
}: Readonly<{
  gate: RoutingGateInfo
  labels?: StatusLabels
  conditionLabels?: Partial<Record<GateConditionKey, string>>
  className?: string
}>) {
  return (
    <div data-slot="status-chain" className={joinClass('flex flex-col gap-1.5', className)}>
      <div className="flex flex-wrap items-center gap-1.5 text-xs">
        {gate.chain.map((seg, idx) => (
          <span key={seg.layer} className="inline-flex items-center gap-1.5">
            {idx > 0 && (
              <span aria-hidden="true" className="text-muted-foreground/60">
                →
              </span>
            )}
            <span className="text-muted-foreground">{seg.label}</span>
            <StatusBadge value={gate.archived ? 'archived' : seg.status} labels={labels} />
          </span>
        ))}
        <span aria-hidden="true" className="text-muted-foreground/60">
          ⇒
        </span>
        <span
          className={joinClass(
            'font-medium',
            gate.routable ? 'text-success' : 'text-destructive',
          )}
        >
          {gate.routable
            ? '可路由'
            : `不可路由${gate.recoveryHint ? `（${gate.recoveryHint}）` : ''}`}
        </span>
      </div>
      {gate.conditions && gate.conditions.length > 0 && (
        <div className="flex flex-wrap items-center gap-2 text-xs">
          {gate.conditions.map((key) => {
            const item = CONDITION_META[key]
            const Icon = item.icon
            const resolvedLabel = conditionLabels?.[key] ?? item.label
            return (
              <span key={key} className={joinClass('inline-flex items-center gap-1', item.colorClass)}>
                <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                <span>{resolvedLabel}</span>
              </span>
            )
          })}
        </div>
      )}
    </div>
  )
}
