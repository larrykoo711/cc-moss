import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { demoApi } from '../demo-fallback.ts'

const here = dirname(fileURLToPath(import.meta.url))
const cardPath = resolve(here, '../../components/PersonaDialsCard.tsx')

test('demoApi persona dials starts at calibrated INFJ-A defaults with 4 presets', () => {
  demoApi.updatePersonaDials({ reset: true })
  const persona = demoApi.getKnowledgePersona()
  assert.ok(persona.dials, 'dials payload must be included in persona response')
  assert.equal(persona.dials.honesty, 80)
  assert.equal(persona.dials.humor, 35)
  assert.equal(persona.dials.warmth, 75)
  assert.equal(persona.dials.brevity, 70)
  assert.equal(persona.dials.preset, 'infj_a')
  assert.deepEqual(persona.dials.defaults, {
    honesty: 80,
    humor: 35,
    warmth: 75,
    brevity: 70,
  })
  assert.deepEqual(
    persona.dials.presets.map((p) => p.id),
    ['infj_a', 'tars', 'oncall', 'enfp_a'],
  )
})

test('demoApi updatePersonaDials applies presets, clamps custom values, and resets cleanly', () => {
  const tars = demoApi.updatePersonaDials({ preset: 'tars' })
  assert.equal(tars.ok, true)
  assert.equal(tars.dials.preset, 'tars')
  assert.equal(tars.dials.honesty, 90)
  assert.equal(tars.dials.humor, 55)
  assert.equal(tars.dials.warmth, 45)
  assert.equal(tars.dials.brevity, 85)

  const oncall = demoApi.updatePersonaDials({ preset: 'ISTJ-A' })
  assert.equal(oncall.dials.preset, 'oncall')
  assert.equal(oncall.dials.humor, 5)
  assert.equal(oncall.dials.brevity, 90)

  const custom = demoApi.updatePersonaDials({
    honesty: 140,
    humor: -20,
    warmth: 65,
  })
  assert.equal(custom.dials.honesty, 100)
  assert.equal(custom.dials.humor, 0)
  assert.equal(custom.dials.warmth, 65)
  assert.equal(custom.dials.brevity, 90)
  assert.equal(custom.dials.preset, null)

  const restored = demoApi.updatePersonaDials({ reset: true })
  assert.equal(restored.dials.preset, 'infj_a')
  assert.equal(restored.dials.honesty, 80)
  assert.equal(restored.dials.humor, 35)
  assert.equal(restored.dials.warmth, 75)
  assert.equal(restored.dials.brevity, 70)
})

test('PersonaDialsCard adheres to larry-ui semantic tokens, freeze guard, and 4-dial layout', () => {
  const src = readFileSync(cardPath, 'utf8')
  assert.ok(src.includes('useNetworkFreeze'), 'must respect network freeze window')
  assert.ok(src.includes('isNetworkFrozenError'), 'must guard NetworkFrozenError')
  assert.ok(src.includes('人格标尺已热生效'), 'must emit hot-applied toast')
  assert.ok(src.includes('P0 故障/不可逆确认时幽默自动归 0'), 'must display incident safety valve')
  assert.ok(src.includes('step={5}'), 'sliders must step by 5')
  assert.ok(!/#[0-9a-fA-F]{3,8}\b/.test(src), 'must not contain hardcoded hex colors')
  assert.ok(!/\btransition-all\b/.test(src), 'must not use transition-all')
})
