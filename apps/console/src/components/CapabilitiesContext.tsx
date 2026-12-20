import { createContext, useContext, useMemo, type ReactNode } from 'react'
import { DEFAULT_FULL_CAPABILITIES, normalizeCapabilities } from '../lib/capabilities'
import type { ConsoleCapabilities } from '../lib/types'

export { DEFAULT_FULL_CAPABILITIES, normalizeCapabilities }

const CapabilitiesContext = createContext<ConsoleCapabilities>(DEFAULT_FULL_CAPABILITIES)

export interface CapabilitiesProviderProps {
  capabilities?: Partial<ConsoleCapabilities> | null
  children: ReactNode
}

export function CapabilitiesProvider({
  capabilities,
  children,
}: Readonly<CapabilitiesProviderProps>) {
  const value = useMemo(() => normalizeCapabilities(capabilities), [capabilities])
  return <CapabilitiesContext.Provider value={value}>{children}</CapabilitiesContext.Provider>
}

export function useCapabilities(): ConsoleCapabilities {
  return useContext(CapabilitiesContext)
}
