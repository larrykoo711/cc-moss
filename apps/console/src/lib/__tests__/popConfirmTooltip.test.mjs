import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const tooltipPath = resolve(here, '../../components/larry-ui/Tooltip.tsx')
const confirmOverlaysPath = resolve(here, '../../larry-ui/console/confirm-overlays.tsx')

test('MossTooltip keeps a stable Radix Tooltip tree and forwards asChild trigger props', () => {
  const src = readFileSync(tooltipPath, 'utf8')
  assert.match(
    src,
    /\.\.\.triggerProps/,
    'MossTooltip must accept and spread triggerProps injected by Popover.Trigger asChild',
  )
  assert.match(
    src,
    /<TooltipPrimitive\.Trigger\s+asChild\s+ref=\{ref[^}]*\}\s+\{\.\.\.triggerProps\}>/,
    'MossTooltip must always forward ref and triggerProps onto TooltipPrimitive.Trigger',
  )
  assert.doesNotMatch(
    src,
    /if\s*\(\s*disabled\b[\s\S]*?return\s*</,
    'MossTooltip must NOT conditionally branch away from TooltipPrimitive.Root when disabled toggles (causes trigger button unmount/remount flicker)',
  )
  assert.match(
    src,
    /open=\{effectiveOpen\}/,
    'MossTooltip must suppress tooltips via controlled open state instead of unmounting its children',
  )
})

test('PopConfirm guards against opening when its wrapped single button trigger is disabled', () => {
  const src = readFileSync(confirmOverlaysPath, 'utf8')
  assert.match(
    src,
    /triggerWrapRef\.current\?\.querySelectorAll\('button'\)/,
    'PopConfirm must inspect wrapped button disabled state before opening',
  )
  assert.match(
    src,
    /buttons\.length === 1 && buttons\[0\]\?\.disabled/,
    'PopConfirm must block opening when a disabled button sits inside a tooltip span wrapper',
  )
})
