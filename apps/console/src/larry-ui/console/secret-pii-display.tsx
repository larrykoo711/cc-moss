// @larry-ui-source: components/console/secret-pii-display.tsx
import {
  RiCheckLine,
  RiEyeLine,
  RiEyeOffLine,
  RiFileCopyLine,
} from '@remixicon/react'
import { Tooltip } from 'radix-ui'
import {
  createContext,
  useContext,
  useId,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from 'react'
import { useCopy } from '../hooks/use-copy'
import { CopyButton } from './display-feedback-kit'
import { maskEmail, maskIdentifier, maskName } from './secret-mask-model'

export { maskEmail, maskIdentifier, maskName } from './secret-mask-model'

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

/**
 * Unified masked ID display + 1-click copy icon button (never renders raw UUIDs
 * or long resource paths on screen, uses Radix Tooltip with 450ms delay).
 */
export function MaskedIdCopy({
  value,
  label,
  mode = 'masked',
  revealOnGroupHover = false,
  onCopied,
  onError,
  className,
}: Readonly<{
  value: string
  label: string
  mode?: 'masked' | 'icon-only'
  revealOnGroupHover?: boolean
  onCopied?: () => void
  onError?: (err: unknown) => void
  className?: string
}>) {
  const trimmed = value.trim()
  if (!trimmed) {
    return <span className="font-mono text-xs text-muted-foreground">—</span>
  }

  const copyBtn = (
    <CopyButton
      value={trimmed}
      label={`复制完整${label}`}
      copiedLabel={`已复制完整${label}`}
      iconOnly
      variant="ghost"
      size="xs"
      revealOnGroupHover={revealOnGroupHover}
      onCopied={onCopied}
      onError={onError}
    />
  )

  if (mode === 'icon-only') {
    return <span className={joinClass('inline-flex items-center', className)}>{copyBtn}</span>
  }

  return (
    <span
      data-slot="masked-id"
      className={joinClass(
        'group inline-flex max-w-full items-center gap-1 font-mono text-xs tabular-nums text-muted-foreground',
        className,
      )}
    >
      <span className="truncate select-none">
        <span className="sr-only">{label}（已脱敏）：</span>
        {maskIdentifier(trimmed)}
      </span>
      {copyBtn}
    </span>
  )
}

/**
 * One-time secret reveal field (API key / webhook signing secret).
 * Security contract: while hidden, plaintext is NEVER mounted into the DOM;
 * copying still copies the true secret without forcing on-screen reveal.
 */
export function SecretReveal({
  value,
  label,
  masked,
  revealLabel = '显示完整密钥',
  hideLabel = '隐藏密钥',
  copyLabel = '复制密钥',
  copiedLabel = '已复制密钥',
  onCopied,
  onCopyFailed,
  className,
}: Readonly<{
  value: string
  label: string
  masked?: string
  revealLabel?: string
  hideLabel?: string
  copyLabel?: string
  copiedLabel?: string
  onCopied?: () => void
  onCopyFailed?: (err: unknown) => void
  className?: string
}>) {
  const [revealed, setRevealed] = useState(false)
  const [toggleStatus, setToggleStatus] = useState('')
  const fieldId = useId()
  const { copied, copy } = useCopy(value, { onCopied, onError: onCopyFailed })

  const maskText =
    masked ??
    (value.length <= 10
      ? '•'.repeat(Math.max(8, value.length))
      : `${value.slice(0, 6)}${'•'.repeat(Math.max(12, Math.min(28, value.length - 10)))}${value.slice(-4)}`)
  const toggleLabel = revealed ? hideLabel : revealLabel
  const liveStatus = copied ? copiedLabel : toggleStatus

  return (
    <div data-slot="secret-reveal" className={joinClass('flex flex-col gap-1.5', className)}>
      <label htmlFor={fieldId} className="text-xs font-medium text-foreground">
        {label}
      </label>
      <div
        data-focus-shell=""
        className="flex items-center gap-1 rounded-lg border border-border bg-muted/60 px-3 py-1.5 transition-[border-color,box-shadow]"
      >
        <input
          id={fieldId}
          data-slot="secret-value"
          data-plain-input=""
          readOnly
          type="text"
          value={revealed ? value : maskText}
          className="w-full min-w-0 bg-transparent font-mono text-base sm:text-xs leading-5 text-foreground outline-none focus-visible:ring-0"
        />
        <Tooltip.Provider delayDuration={450}>
          <Tooltip.Root>
            <Tooltip.Trigger asChild>
              <button
                type="button"
                data-slot="secret-toggle"
                aria-pressed={revealed}
                aria-label={toggleLabel}
                onClick={() => {
                  setRevealed((prev) => {
                    const next = !prev
                    setToggleStatus(next ? revealLabel : hideLabel)
                    return next
                  })
                }}
                className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              >
                <span className="larry-icon-swap size-3.5 shrink-0" aria-hidden="true">
                  <span
                    className="larry-icon-swap-item"
                    data-active={revealed ? 'false' : 'true'}
                  >
                    <RiEyeLine className="size-3.5" aria-hidden="true" />
                  </span>
                  <span
                    className="larry-icon-swap-item"
                    data-active={revealed ? 'true' : 'false'}
                  >
                    <RiEyeOffLine className="size-3.5" aria-hidden="true" />
                  </span>
                </span>
              </button>
            </Tooltip.Trigger>
            <Tooltip.Portal>
              <Tooltip.Content
                sideOffset={6}
                className="z-50 max-w-[220px] origin-[var(--radix-tooltip-content-transform-origin)] rounded-md border border-border bg-popover px-2 py-1 text-[11px] text-popover-foreground shadow-sm break-words [overflow-wrap:anywhere]"
              >
                {toggleLabel}
              </Tooltip.Content>
            </Tooltip.Portal>
          </Tooltip.Root>

          <Tooltip.Root>
            <Tooltip.Trigger asChild>
              <button
                type="button"
                data-slot="secret-copy"
                aria-label={copied ? copiedLabel : copyLabel}
                onClick={() => {
                  setToggleStatus('')
                  void copy(value)
                }}
                className={joinClass(
                  'inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors hover:bg-accent',
                  copied ? 'text-success' : 'text-muted-foreground hover:text-foreground',
                )}
              >
                <span className="larry-icon-swap size-3.5 shrink-0" aria-hidden="true">
                  <span
                    className="larry-icon-swap-item"
                    data-active={copied ? 'false' : 'true'}
                  >
                    <RiFileCopyLine className="size-3.5" aria-hidden="true" />
                  </span>
                  <span
                    className="larry-icon-swap-item"
                    data-active={copied ? 'true' : 'false'}
                  >
                    <RiCheckLine className="size-3.5" aria-hidden="true" />
                  </span>
                </span>
              </button>
            </Tooltip.Trigger>
            <Tooltip.Portal>
              <Tooltip.Content
                sideOffset={6}
                className="z-50 max-w-[220px] origin-[var(--radix-tooltip-content-transform-origin)] rounded-md border border-border bg-popover px-2 py-1 text-[11px] text-popover-foreground shadow-sm break-words [overflow-wrap:anywhere]"
              >
                {copied ? copiedLabel : copyLabel}
              </Tooltip.Content>
            </Tooltip.Portal>
          </Tooltip.Root>
        </Tooltip.Provider>
      </div>
      <span role="status" aria-live="polite" className="sr-only">
        {liveStatus}
      </span>
    </div>
  )
}

/* ---------------------------------------------------------------------------
 * Scoped PII Privacy Store (masks/reveals a contact's name & email together
 * across cards, headers, and tables during screen-sharing or screenshots).
 * --------------------------------------------------------------------------- */

const hiddenOwners = new Set<string>()
const piiListeners = new Set<() => void>()

function emitPiiChange(): void {
  for (const listener of piiListeners) listener()
}

function subscribePii(listener: () => void): () => void {
  piiListeners.add(listener)
  return () => {
    piiListeners.delete(listener)
  }
}

function normalizeOwner(owner: string): string {
  return owner.trim().toLowerCase()
}

const PiiOwnerContext = createContext<string | null>(null)

export function PiiScope({
  owner,
  children,
}: Readonly<{
  owner: string
  children: ReactNode
}>) {
  return <PiiOwnerContext.Provider value={owner}>{children}</PiiOwnerContext.Provider>
}

export function usePiiRevealed(owner?: string): boolean {
  const scopeOwner = useContext(PiiOwnerContext)
  const key = normalizeOwner(owner ?? scopeOwner ?? '')
  return useSyncExternalStore(
    subscribePii,
    () => !hiddenOwners.has(key),
    () => true,
  )
}

export function togglePiiOwner(owner: string): void {
  const key = normalizeOwner(owner)
  if (hiddenOwners.has(key)) hiddenOwners.delete(key)
  else hiddenOwners.add(key)
  emitPiiChange()
}

export function Pii({
  kind,
  value,
  owner,
  className,
}: Readonly<{
  kind: 'email' | 'name'
  value: string
  owner?: string
  className?: string
}>) {
  const scopeOwner = useContext(PiiOwnerContext)
  const revealed = usePiiRevealed(owner ?? scopeOwner ?? (kind === 'email' ? value : undefined))
  const text = revealed ? value : kind === 'email' ? maskEmail(value) : maskName(value)

  return (
    <span
      data-slot="pii"
      data-kind={kind}
      data-masked={!revealed || undefined}
      className={className}
    >
      {text}
    </span>
  )
}

export function PiiRevealToggle({
  owner,
  hideLabel = '遮蔽联系人隐私',
  revealLabel = '显示联系人隐私',
  className,
}: Readonly<{
  owner?: string
  hideLabel?: string
  revealLabel?: string
  className?: string
}>) {
  const scopeOwner = useContext(PiiOwnerContext)
  const effectiveOwner = owner ?? scopeOwner ?? ''
  const revealed = usePiiRevealed(effectiveOwner)
  const [statusMsg, setStatusMsg] = useState('')
  const label = revealed ? hideLabel : revealLabel

  return (
    <>
      <Tooltip.Provider delayDuration={450}>
        <Tooltip.Root>
          <Tooltip.Trigger asChild>
            <button
              type="button"
              data-slot="pii-toggle"
              aria-pressed={!revealed}
              aria-label={label}
              onClick={(e) => {
                e.stopPropagation()
                setStatusMsg(revealed ? hideLabel : revealLabel)
                togglePiiOwner(effectiveOwner)
              }}
              className={joinClass(
                'touch-target-44 inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground',
                className,
              )}
            >
              <span className="larry-icon-swap size-3.5 shrink-0" aria-hidden="true">
                <span
                  className="larry-icon-swap-item"
                  data-active={revealed ? 'true' : 'false'}
                >
                  <RiEyeLine className="size-3.5" aria-hidden="true" />
                </span>
                <span
                  className="larry-icon-swap-item"
                  data-active={revealed ? 'false' : 'true'}
                >
                  <RiEyeOffLine className="size-3.5" aria-hidden="true" />
                </span>
              </span>
            </button>
          </Tooltip.Trigger>
          <Tooltip.Portal>
            <Tooltip.Content
              sideOffset={6}
              className="z-50 max-w-[220px] origin-[var(--radix-tooltip-content-transform-origin)] rounded-md border border-border bg-popover px-2 py-1 text-[11px] text-popover-foreground shadow-sm break-words [overflow-wrap:anywhere]"
            >
              {label}
            </Tooltip.Content>
          </Tooltip.Portal>
        </Tooltip.Root>
      </Tooltip.Provider>
      <span role="status" aria-live="polite" className="sr-only">
        {statusMsg}
      </span>
    </>
  )
}
