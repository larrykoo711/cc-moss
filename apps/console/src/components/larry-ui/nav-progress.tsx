import { useEffect, useMemo, useRef, useState, type CSSProperties } from 'react'
import { createPortal } from 'react-dom'
import {
  resolveLinearBeamStyle,
  toCssLength,
  type BeamStyleMode,
  type BorderBeamColor,
  type BorderBeamPreset,
} from './border-beam-model'
import { usePrefersReducedMotion } from '../../larry-ui/hooks/use-media-query'

export type NavProgressVariant = BeamStyleMode
export type NavProgressScope = 'component' | 'page'

export interface NavProgressProps {
  active: boolean
  delayMs?: number
  label?: string
  scope?: NavProgressScope
  variant?: NavProgressVariant
  preset?: BorderBeamPreset
  color?: BorderBeamColor
  height?: number | string
  className?: string
}

function joinClass(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ')
}

export function NavProgress({
  active,
  delayMs = 120,
  label = '加载中',
  scope = 'component',
  variant = 'mono',
  preset,
  color,
  height = 2.5,
  className,
}: Readonly<NavProgressProps>) {
  const reducedMotion = usePrefersReducedMotion()
  const [phase, setPhase] = useState<'idle' | 'running' | 'finishing'>('idle')
  const showTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const doneTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const resolvedPreset: BorderBeamPreset = preset ?? (variant === 'mono' ? 'mono' : 'brand')
  const beamStyle = useMemo(
    () => resolveLinearBeamStyle({ mode: variant, preset: resolvedPreset, color }),
    [color, resolvedPreset, variant],
  )
  const resolvedHeight = toCssLength(height, 2.5)

  useEffect(() => {
    if (showTimerRef.current !== null) clearTimeout(showTimerRef.current)
    if (doneTimerRef.current !== null) clearTimeout(doneTimerRef.current)

    if (active) {
      showTimerRef.current = setTimeout(() => {
        showTimerRef.current = null
        setPhase('running')
      }, delayMs)
      return
    }

    setPhase((prev) => {
      if (prev === 'idle') return 'idle'
      doneTimerRef.current = setTimeout(() => {
        doneTimerRef.current = null
        setPhase('idle')
      }, 180)
      return 'finishing'
    })
  }, [active, delayMs])

  useEffect(() => {
    return () => {
      if (showTimerRef.current !== null) clearTimeout(showTimerRef.current)
      if (doneTimerRef.current !== null) clearTimeout(doneTimerRef.current)
    }
  }, [])

  if (phase === 'idle') return null

  const useSweep = phase === 'running' && !reducedMotion
  const showSheen =
    variant === 'beam' && beamStyle.sheenGradient !== null && phase === 'running' && !reducedMotion

  const trackStyle = {
    height: resolvedHeight,
    '--larry-beam-track': beamStyle.track,
  } as CSSProperties

  const fillStyle = {
    '--larry-beam-fill': beamStyle.fill,
    '--larry-beam-glow': beamStyle.glowColor,
    ...(useSweep
      ? {}
      : {
          transform: 'scaleX(1)',
          opacity: phase === 'finishing' ? 0 : 1,
          transition:
            phase === 'finishing'
              ? reducedMotion
                ? 'opacity var(--dur-fast) var(--ease-standard)'
                : 'transform var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-standard)'
              : undefined,
        }),
  } as CSSProperties

  const bar = (
    <div
      role="progressbar"
      aria-label={label}
      aria-busy={phase === 'running'}
      data-slot="motion-nav-progress"
      data-phase={phase}
      data-scope={scope}
      data-variant={variant}
      data-preset={resolvedPreset}
      className={joinClass(
        'larry-nav-beam-track pointer-events-none overflow-hidden',
        scope === 'page' ? 'fixed inset-x-0 top-0 z-[120]' : 'w-full',
        className,
      )}
      style={trackStyle}
    >
      <div
        data-slot="motion-nav-progress-fill"
        data-flowing={beamStyle.flowingFill && !reducedMotion ? 'true' : undefined}
        className={joinClass('larry-nav-beam-fill h-full origin-left', useSweep && 'larry-nav-sweep')}
        style={fillStyle}
      >
        {showSheen && (
          <span
            aria-hidden="true"
            data-slot="motion-nav-progress-sheen"
            className="larry-nav-beam-sheen"
            style={{ '--larry-beam-gradient': beamStyle.sheenGradient } as CSSProperties}
          />
        )}
      </div>
    </div>
  )

  if (scope === 'page' && typeof document !== 'undefined') {
    return createPortal(bar, document.body)
  }
  return bar
}
