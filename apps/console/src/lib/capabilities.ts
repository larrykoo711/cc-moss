import type { ConsoleCapabilities, OverviewSignal } from './types'

/**
 * Full-capability defaults preserve 100% backward compatibility when talking
 * to older daemons that predate the `capabilities` payload or demo fixtures.
 */
export const DEFAULT_FULL_CAPABILITIES: ConsoleCapabilities = {
  daemon: true,
  moss_enabled: true,
  moss_mode: 'host',
  host_mode: true,
  slack_enabled: true,
  slack_connected: true,
  mesh_configured: false,
  mesh_role: 'sed',
  agy_installed: true,
}

/**
 * Normalizes a partial or missing capabilities object into a strict,
 * internally coherent `ConsoleCapabilities` snapshot.
 */
export function normalizeCapabilities(
  raw?: Partial<ConsoleCapabilities> | null,
  fallback?: Partial<ConsoleCapabilities> | null,
): ConsoleCapabilities {
  const merged = {
    ...DEFAULT_FULL_CAPABILITIES,
    ...(fallback ?? {}),
    ...(raw ?? {}),
  }

  const hostMode =
    typeof raw?.host_mode === 'boolean'
      ? raw.host_mode
      : raw?.moss_mode !== undefined
        ? raw.moss_mode === 'host'
        : typeof fallback?.host_mode === 'boolean'
          ? fallback.host_mode
          : fallback?.moss_mode !== undefined
            ? fallback.moss_mode === 'host'
            : DEFAULT_FULL_CAPABILITIES.host_mode

  const mossMode: 'steward' | 'host' =
    raw?.moss_mode === 'steward' || raw?.moss_mode === 'host'
      ? raw.moss_mode
      : hostMode
        ? 'host'
        : 'steward'

  const slackEnabled = Boolean(merged.slack_enabled)
  const slackConnected = slackEnabled && Boolean(merged.slack_connected)
  const meshRole: 'sed' | 'router' = merged.mesh_role === 'router' ? 'router' : 'sed'

  return {
    daemon: Boolean(merged.daemon),
    moss_enabled: Boolean(merged.moss_enabled),
    moss_mode: mossMode,
    host_mode: hostMode,
    slack_enabled: slackEnabled,
    slack_connected: slackConnected,
    mesh_configured: Boolean(merged.mesh_configured),
    mesh_role: meshRole,
    agy_installed: Boolean(merged.agy_installed),
  }
}

/**
 * Pure shallow equality check across all `ConsoleCapabilities` fields.
 * Guards React state updates when freshly parsed JSON payloads carry identical capability flags.
 */
export function areCapabilitiesEqual(
  a: ConsoleCapabilities | null | undefined,
  b: ConsoleCapabilities | null | undefined,
): boolean {
  if (a === b) return true
  if (!a || !b) return false
  return (
    a.daemon === b.daemon &&
    a.moss_enabled === b.moss_enabled &&
    a.moss_mode === b.moss_mode &&
    a.host_mode === b.host_mode &&
    a.slack_enabled === b.slack_enabled &&
    a.slack_connected === b.slack_connected &&
    a.mesh_configured === b.mesh_configured &&
    a.mesh_role === b.mesh_role &&
    a.agy_installed === b.agy_installed
  )
}

/**
 * Filters Overview/StatusCapsule signals so non-host or no-Slack instances
 * never surface false warnings for intentionally disabled capabilities.
 */
export function filterSignalsByCapabilities(
  signals: readonly OverviewSignal[],
  caps: ConsoleCapabilities,
): OverviewSignal[] {
  return signals.filter((sig) => {
    if (!caps.slack_enabled && (sig.id === 'slack' || sig.id === 'plane-b')) {
      return false
    }
    if (!caps.host_mode && (sig.id === 'plane-a' || sig.id === 'plane-b' || sig.id === 'patrol')) {
      return false
    }
    return true
  })
}

/**
 * Returns whether a ConsoleSpotlight quick-route path is active under `caps`.
 */
export function isSpotlightRouteAllowed(path: string, caps: ConsoleCapabilities): boolean {
  if (path.startsWith('/work')) return caps.host_mode
  if (path.startsWith('/memory')) return caps.host_mode
  if (path.startsWith('/team?tab=colleagues') || path.startsWith('/team?tab=channels')) {
    return caps.host_mode && caps.slack_enabled
  }
  return true
}

/**
 * Returns whether a ConsoleSpotlight item group should be exposed under `caps`.
 */
export function isSpotlightGroupAllowed(group: string | undefined, caps: ConsoleCapabilities): boolean {
  if (!group) return true
  const g = group.toLowerCase()
  if (!caps.host_mode && (g === 'todos' || g === 'memory' || g === 'space' || g === 'deliverables')) {
    return false
  }
  if ((!caps.host_mode || !caps.slack_enabled) && (g === 'colleagues' || g === 'channels')) {
    return false
  }
  return true
}

/**
 * Returns true when a top-level Plan A nav item is currently gated behind
 * host mode (rendered with a calm muted cue while keeping all 5 items stable).
 */
export function isNavRouteGated(routeId: string, caps: ConsoleCapabilities): boolean {
  if (caps.host_mode) return false
  return routeId === 'work' || routeId === 'memory'
}
