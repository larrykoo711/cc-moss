// @larry-ui-source: components/hooks/ime.ts
/**
 * Framework-free CJK/IME composition keydown guard.
 * Handles both standard `isComposing` (Chromium/Firefox) and legacy `keyCode === 229` (Safari/WebKit).
 */

export interface ComposingKeyEvent {
  isComposing?: boolean
  keyCode?: number
  nativeEvent?: { isComposing?: boolean; keyCode?: number }
}

export function isComposingKey(event: ComposingKeyEvent): boolean {
  if (event.isComposing || event.nativeEvent?.isComposing) return true
  const code = event.nativeEvent?.keyCode ?? event.keyCode
  return code === 229
}
