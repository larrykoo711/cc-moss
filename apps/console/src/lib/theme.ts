import { useCallback, useEffect, useState } from 'react'

export type ThemeMode = 'light' | 'dark'
export type ConsoleSkinId = 'taobao'

/**
 * Official larry-ui Taobao Commerce skin (`data-skin="taobao"`) is Light-only
 * (`supportedModes: ['light']`), matching `larry-ui/components/theme/design-skins.ts`.
 */
export const ACTIVE_SKIN: ConsoleSkinId = 'taobao'

export function applyThemeToDom(): void {
  if (typeof document === 'undefined') return
  const root = document.documentElement
  root.dataset.skin = ACTIVE_SKIN
  root.dataset.theme = 'light'
  root.classList.remove('dark')
}

export function useTheme() {
  const [theme] = useState<ThemeMode>('light')

  useEffect(() => {
    applyThemeToDom()
  }, [])

  const toggleTheme = useCallback(() => {
    // Taobao Commerce skin is Light-only by larry-ui specification.
    applyThemeToDom()
  }, [])

  return { theme, skin: ACTIVE_SKIN, toggleTheme }
}
