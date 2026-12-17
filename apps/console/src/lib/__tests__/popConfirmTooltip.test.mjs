import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const tooltipPath = resolve(here, '../../components/larry-ui/Tooltip.tsx')
const confirmOverlaysPath = resolve(here, '../../larry-ui/console/confirm-overlays.tsx')

test('MossTooltip forwards Radix asChild trigger props in both disabled and active branches', () => {
  const src = readFileSync(tooltipPath, 'utf8')
  assert.match(
    src,
    /Slot as SlotPrimitive/,
    'MossTooltip must import Radix Slot to forward injected asChild props when tooltip is disabled',
  )
  assert.match(
    src,
    /\.\.\.triggerProps/,
    'MossTooltip must accept and spread triggerProps injected by Popover.Trigger asChild',
  )
  assert.match(
    src,
    /<SlotPrimitive\.Root\s+ref=\{ref\}\s+\{\.\.\.triggerProps\}>/,
    'Disabled/empty MossTooltip branch must forward ref and triggerProps through SlotPrimitive.Root',
  )
  assert.match(
    src,
    /<TooltipPrimitive\.Trigger\s+asChild\s+ref=\{ref[^}]*\}\s+\{\.\.\.triggerProps\}>/,
    'Active MossTooltip branch must forward ref and triggerProps onto TooltipPrimitive.Trigger',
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
