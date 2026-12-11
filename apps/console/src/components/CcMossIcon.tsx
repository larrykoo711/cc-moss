export interface CcMossIconProps {
  className?: string
}

/** Canonical cc-moss app icon (served from public/favicon.svg, matching macOS AppIcon.icns). */
export function CcMossIcon({ className }: Readonly<CcMossIconProps>) {
  return (
    <img
      src="/favicon.svg"
      alt=""
      aria-hidden="true"
      draggable={false}
      className={className ?? 'block size-7 shrink-0 select-none'}
    />
  )
}
