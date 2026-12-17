import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { demoApi } from '../demo-fallback.ts'

const here = dirname(fileURLToPath(import.meta.url))
const heroPath = resolve(here, '../../pages/Overview/OverviewProfileHero.tsx')
const overviewPath = resolve(here, '../../pages/Overview/OverviewPage.tsx')
const masonryPath = resolve(here, '../../pages/Knowledge/PersonaMasonry.tsx')
const removedDialsCardPath = resolve(here, '../../components/PersonaDialsCard.tsx')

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

test('OverviewProfileHero mounts popover persona dials and PersonaMasonry stays clean', () => {
  assert.equal(
    existsSync(removedDialsCardPath),
    false,
    'PersonaDialsCard.tsx must be removed after moving dials into OverviewProfileHero',
  )

  const heroSrc = readFileSync(heroPath, 'utf8')
  const overviewSrc = readFileSync(overviewPath, 'utf8')
  const masonrySrc = readFileSync(masonryPath, 'utf8')

  // PersonaMasonry is strictly document masonry without dials, dream, or identity hero
  assert.ok(!masonrySrc.includes('PersonaDialsCard'), 'PersonaMasonry must not reference PersonaDialsCard')
  assert.ok(!masonrySrc.includes('DreamConsoleCard'), 'PersonaMasonry must not reference DreamConsoleCard')
  assert.ok(
    !masonrySrc.includes('persona-identity-hero'),
    'PersonaMasonry must not render moved persona-identity-hero banner',
  )

  // OverviewPage mounts OverviewProfileHero above KPIs
  assert.ok(overviewSrc.includes("import { OverviewProfileHero } from './OverviewProfileHero'"))
  assert.ok(overviewSrc.includes('<OverviewProfileHero'))

  // OverviewProfileHero Radix Popover Dials + debounced save + unified top toast
  assert.ok(heroSrc.includes('PopoverPrimitive.Root'), 'must use Radix Popover')
  assert.ok(heroSrc.includes('NON_INPUT_POPOVER_FOCUS_PROPS'), 'must guard Popover focus')
  assert.ok(heroSrc.includes('console-popover-surface'), 'must use console-popover-surface')
  assert.ok(heroSrc.includes('data-slot="profile-dials-trigger"'), 'must expose dials trigger slot')
  assert.ok(heroSrc.includes('data-slot="profile-dials-equalizer"'), 'must render 4-bar equalizer')
  assert.ok(heroSrc.includes('useNetworkFreeze'), 'must respect network freeze window')
  assert.ok(heroSrc.includes('isNetworkFrozenError'), 'must guard NetworkFrozenError')
  assert.ok(heroSrc.includes('api.updatePersonaDials'), 'must persist dials via API')
  assert.ok(heroSrc.includes('INFJ-A') && heroSrc.includes('TARS') && heroSrc.includes('值班官') && heroSrc.includes('ENFP-A'))
  assert.ok(heroSrc.includes('坦诚') && heroSrc.includes('幽默') && heroSrc.includes('温度') && heroSrc.includes('简洁'))
  assert.ok(heroSrc.includes('step={5}'), 'sliders must step by 5')
  assert.ok(heroSrc.includes('SLIDER_DEBOUNCE_MS = 800'), 'slider debounce must be 800ms to prevent flicker')
  assert.ok(
    !heroSrc.includes('onPointerUp={flushSliderCommit}') &&
      !heroSrc.includes('onTouchEnd={flushSliderCommit}') &&
      !heroSrc.includes('onBlur={flushSliderCommit}'),
    'sliders must not prematurely flush on pointerup/touchend/blur',
  )
  assert.ok(
    heroSrc.includes('if (!nextOpen) flushSliderCommit()'),
    'dials popover must flush pending slider changes on close',
  )
  assert.ok(
    heroSrc.includes("DIALS_SUCCESS_TOAST_ID = 'overview-persona-dials-saved'") &&
      heroSrc.includes("notify.success('好，我记住这个节奏了'") &&
      heroSrc.includes("notify.success('已恢复我默认的性格'"),
    'dials updates must emit deduped first-person top toast via notify.success',
  )
  assert.ok(heroSrc.includes('我的性格'), 'dials popover must use first-person heading 我的性格')
  assert.ok(
    !heroSrc.includes('幽默自动归零') && !heroSrc.includes('故障排查或高危确认时'),
    'dials popover must remove bottom explanatory safety tip',
  )
  assert.ok(
    !heroSrc.includes('justSavedDials') && !heroSrc.includes('已生效'),
    'dials popover must not render inline 已生效 badge (unified into top toast)',
  )
  assert.ok(heroSrc.includes('tabular-nums'), 'numeric dial readouts must use tabular-nums')
  assert.ok(heroSrc.includes('motion-reduce:animate-none'), 'must honor prefers-reduced-motion')

  // First-person minimal self-reflection popover pill & identity sync
  assert.ok(
    heroSrc.includes('data-slot="profile-reflect-trigger"') &&
      heroSrc.includes('data-slot="profile-reflect-popover"') &&
      heroSrc.includes('data-slot="profile-reflect-confirm-btn"'),
    'OverviewProfileHero must render minimal self-reflection popover pill',
  )
  assert.ok(
    heroSrc.includes('开始自省') &&
      heroSrc.includes('回看表达') &&
      heroSrc.includes('先不用') &&
      heroSrc.includes('我去自省一会儿') &&
      heroSrc.includes('回看下最近聊得顺不顺，把表达调得更自然。'),
    'self-reflection popover must use crisp first-person copy',
  )
  assert.ok(
    !heroSrc.includes('会守住核心安全底线') &&
      !heroSrc.includes('随时可做') &&
      !heroSrc.includes('静心回顾') &&
      !heroSrc.includes('不会改动重要原则'),
    'self-reflection popover must remove unnecessary disclaimer tips and status fluff',
  )
  assert.ok(
    heroSrc.includes('名字待同步') &&
      heroSrc.includes('把我的名字改成') &&
      heroSrc.includes('好，我以后就叫') &&
      heroSrc.includes('主理人模式') &&
      heroSrc.includes('分身模式'),
    'identity sync and mode subtitle must use crisp first-person copy',
  )
  assert.ok(
    !heroSrc.includes('profile-polish-persona-btn') &&
      !heroSrc.includes('润色人设') &&
      !heroSrc.includes('IDENTITY.md') &&
      !heroSrc.includes('SOUL.md') &&
      !heroSrc.includes('.snapshots/') &&
      !heroSrc.includes('只读安全骨架') &&
      !heroSrc.includes('派发安全整理请求'),
    'OverviewProfileHero must not expose raw filenames or cold engineering copy',
  )

  // Single-engine and token hygiene
  assert.ok(!heroSrc.includes('motion/react'), 'must not import motion/react')
  assert.ok(!heroSrc.includes('framer-motion'), 'must not import framer-motion')
  assert.ok(!heroSrc.includes('lucide-react'), 'must not import lucide-react')
  assert.ok(!/#[0-9a-fA-F]{3,8}\b/.test(heroSrc), 'must not contain hardcoded hex colors')
  assert.ok(!/\btransition-all\b/.test(heroSrc), 'must not use transition-all')
  assert.ok(!/<[a-z][^>]*\btitle=/.test(heroSrc), 'must not use native HTML title= attributes')
  assert.ok(!heroSrc.includes('disabled:pointer-events-none'), 'must not hide disabled cursor')
})
