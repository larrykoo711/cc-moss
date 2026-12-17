import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { demoApi } from '../demo-fallback.ts'

const here = dirname(fileURLToPath(import.meta.url))
const heroPath = resolve(here, '../../pages/Overview/OverviewProfileHero.tsx')
const masonryPath = resolve(here, '../../pages/Knowledge/PersonaMasonry.tsx')
const removedDreamCardPath = resolve(here, '../../pages/Knowledge/DreamConsoleCard.tsx')
const apiPath = resolve(here, '../api.ts')

test('demoApi.getDream returns rich default config, eligibility, and 2 recent runs', () => {
  const initial = demoApi.getDream()
  assert.equal(initial.host_mode_enabled, true)
  assert.equal(initial.config.enabled, true)
  assert.equal(initial.config.window_start_hour, 2)
  assert.equal(initial.config.window_end_hour, 6)
  assert.equal(initial.config.deliver_digest, true)
  assert.deepEqual(initial.config.modules, {
    memory_space: true,
    slack_voice: true,
    colleagues: true,
    fleet_ops: true,
  })
  assert.ok(initial.latest_report, 'latest_report must be present in demo fixture')
  assert.ok(
    initial.latest_report.digest_markdown.includes('记忆与空间整理'),
    'demo latest digest should contain natural Chinese summary',
  )
  assert.ok(initial.recent_runs.length >= 2, 'demo fixture should include at least 2 recent runs')
})

test('demoApi.updateDreamConfig merges partial config patches, clamps bounds, and updates eligibility', () => {
  const updated = demoApi.updateDreamConfig({
    enabled: false,
    window_start_hour: 27,
    window_end_hour: -3,
    deliver_digest: false,
    modules: { colleagues: false, fleet_ops: false },
  })
  assert.equal(updated.config.enabled, false)
  assert.equal(updated.config.window_start_hour, 23)
  assert.equal(updated.config.window_end_hour, 0)
  assert.equal(updated.config.deliver_digest, false)
  assert.equal(updated.config.modules.colleagues, false)
  assert.equal(updated.config.modules.fleet_ops, false)
  assert.equal(updated.config.modules.memory_space, true)
  assert.equal(updated.config.modules.slack_voice, true)
  assert.equal(updated.eligibility.eligible, false)
  assert.equal(updated.eligibility.reason, 'dream_disabled')

  // Restore clean defaults for subsequent tests
  const restored = demoApi.updateDreamConfig({
    enabled: true,
    window_start_hour: 2,
    window_end_hour: 6,
    deliver_digest: true,
    modules: {
      memory_space: true,
      slack_voice: true,
      colleagues: true,
      fleet_ops: true,
    },
  })
  assert.equal(restored.config.enabled, true)
  assert.equal(restored.config.window_start_hour, 2)
  assert.equal(restored.config.window_end_hour, 6)
})

test('demoApi.runDream records manual runs, supports dry_run, and refreshes latest_report', () => {
  const before = demoApi.getDream()
  const beforeTotal = before.state.total_runs

  // Dry run should NOT mutate total_runs or recent_runs
  const dryRes = demoApi.runDream({ no_llm: true, dry_run: true, module: 'memory_space' })
  assert.equal(dryRes.report.dry_run, true)
  assert.equal(dryRes.report.mode, 'deterministic_only')
  assert.equal(dryRes.report.modules.length, 1)
  assert.equal(dryRes.report.modules[0]?.module, 'memory_space')
  assert.equal(dryRes.dream.state.total_runs, beforeTotal)

  // Real manual run persists report and increments total_runs
  const liveRes = demoApi.runDream({ no_llm: true, dry_run: false })
  assert.equal(liveRes.report.dry_run, false)
  assert.equal(liveRes.report.trigger, 'manual')
  assert.equal(liveRes.report.status, 'completed')
  assert.equal(liveRes.dream.state.total_runs, beforeTotal + 1)
  assert.equal(liveRes.dream.latest_report?.run_id, liveRes.report.run_id)
  assert.equal(liveRes.dream.recent_runs[0]?.run_id, liveRes.report.run_id)
})

test('OverviewProfileHero renders read-only ambient Dream popover with zero settings and removes DreamConsoleCard', () => {
  assert.equal(
    existsSync(removedDreamCardPath),
    false,
    'DreamConsoleCard.tsx must be deleted after moving Dream to read-only ambient popover',
  )

  const heroSrc = readFileSync(heroPath, 'utf8')
  const masonrySrc = readFileSync(masonryPath, 'utf8')
  const apiSrc = readFileSync(apiPath, 'utf8')

  // Backend API guardrails remain intact
  assert.ok(
    apiSrc.includes("assertMutationAllowed('更新夜间整理设置')") &&
      apiSrc.includes("assertMutationAllowed('立即执行夜间整理')"),
    'api.ts mutating dream methods must enforce assertMutationAllowed',
  )

  // PersonaMasonry is clean of DreamConsoleCard, PersonaDialsCard, and persona-identity-hero
  assert.ok(!masonrySrc.includes('DreamConsoleCard'), 'PersonaMasonry must not import DreamConsoleCard')
  assert.ok(!masonrySrc.includes('PersonaDialsCard'), 'PersonaMasonry must not import PersonaDialsCard')
  assert.ok(
    !masonrySrc.includes('persona-identity-hero'),
    'PersonaMasonry must not render moved persona-identity-hero',
  )

  // Minimal first-person Dream popover structure (zero explanatory walls)
  assert.ok(heroSrc.includes('data-slot="profile-dream-trigger"'), 'must render Dream trigger pill')
  assert.ok(heroSrc.includes('data-slot="profile-dream-popover"'), 'must render Dream popover')
  assert.ok(heroSrc.includes('我的梦境'), 'must render first-person popover header 我的梦境')
  assert.ok(heroSrc.includes('夜间入梦'), 'must show concise default trigger status 夜间入梦')
  assert.ok(
    heroSrc.includes('昨晚梦过') && heroSrc.includes('刚梦完') && heroSrc.includes('上次梦过'),
    'must format recent dream status concisely',
  )
  assert.ok(
    heroSrc.includes('今晚安静下来，我就去做第一场梦。'),
    'must include concise first-person empty-state copy',
  )
  assert.ok(heroSrc.includes('看看我的记忆与性格'), 'must use first-person link to knowledge archive')
  assert.ok(heroSrc.includes('夜深安静时我会做梦'), 'must use first-person Dream trigger tooltip')

  // Zero explanatory walls, third-person wording, or marketing slogans
  assert.ok(!heroSrc.includes('像人一样'), 'Dream popover must not contain explanatory 像人一样 copy')
  assert.ok(!heroSrc.includes('它的'), 'OverviewProfileHero must not use third-person 它的 copy')
  assert.ok(!heroSrc.includes('每晚好梦'), 'Dream popover must not show marketing pill 每晚好梦')
  assert.ok(!heroSrc.includes('每晚做梦'), 'Dream trigger must not use verbose 每晚做梦 copy')
  assert.ok(!heroSrc.includes('夜间梦境'), 'Dream trigger eyebrow must be concise 梦境')

  // Zero technical Dream module cards or ops jargon in UI
  assert.ok(!heroSrc.includes('DREAM_DIMENSIONS'), 'must remove DREAM_DIMENSIONS technical grid')
  assert.ok(!heroSrc.includes('dream-dimension-'), 'must not render technical module dimension boxes')
  assert.ok(!heroSrc.includes('Moss Dream'), 'must not expose internal Moss Dream codename')
  assert.ok(!heroSrc.includes('潜意识整理'), 'must not expose engineering subtitle 潜意识整理')
  assert.ok(!heroSrc.includes('自动运行中'), 'must not expose ops badge 自动运行中')
  assert.ok(!heroSrc.includes('记忆沉淀'), 'must not expose technical module 记忆沉淀')
  assert.ok(!heroSrc.includes('表达自省'), 'must not expose technical module 表达自省')
  assert.ok(!heroSrc.includes('同事感知'), 'must not expose technical module 同事感知')
  assert.ok(!heroSrc.includes('运行复盘'), 'must not expose technical module 运行复盘')
  assert.ok(!heroSrc.includes('最近沉淀痕迹'), 'must not expose technical heading 最近沉淀痕迹')
  assert.ok(!heroSrc.includes('静待今晚空闲时段首次整理'), 'must not expose cold empty-state wording')

  // Strictly zero settings, switches, window pickers, or manual Dream mutations in the UI
  assert.ok(!heroSrc.includes('MossSwitch'), 'Dream popover must have zero switches')
  assert.ok(!heroSrc.includes('role="switch"'), 'Dream popover must have zero switch roles')
  assert.ok(!heroSrc.includes('SelectMenu'), 'Dream popover must have zero time window selectors')
  assert.ok(!heroSrc.includes('window_start_hour'), 'Dream popover must not expose window settings')
  assert.ok(!heroSrc.includes('deliver_digest'), 'Dream popover must not expose digest toggle')
  assert.ok(!heroSrc.includes('api.updateDreamConfig'), 'Dream popover must be strictly read-only')
  assert.ok(!heroSrc.includes('api.runDream'), 'Dream popover must not expose manual run controls')

  // Single-engine and larry-ui static gates
  assert.ok(heroSrc.includes('useNetworkFreeze'), 'OverviewProfileHero must use useNetworkFreeze')
  assert.ok(heroSrc.includes('NON_INPUT_POPOVER_FOCUS_PROPS'), 'Popover must guard focus on open')
  assert.ok(heroSrc.includes('console-popover-surface'), 'Popover must use console-popover-surface')
  assert.ok(heroSrc.includes('overscroll-contain'), 'scrollable Dream trace must use overscroll-contain')
  assert.ok(heroSrc.includes('tabular-nums'), 'timestamps and counters must use tabular-nums')
  assert.ok(heroSrc.includes('motion-reduce:animate-none'), 'ambient motion must respect reduced-motion')
  assert.ok(!heroSrc.includes('motion/react'), 'must not import motion/react')
  assert.ok(!heroSrc.includes('framer-motion'), 'must not import framer-motion')
  assert.ok(!heroSrc.includes('lucide-react'), 'must not import lucide-react')
  assert.ok(!/#[0-9a-fA-F]{3,8}\b/.test(heroSrc), 'must not contain hardcoded hex colors')
  assert.ok(!/\btransition-all\b/.test(heroSrc), 'must not use transition-all')
  assert.ok(!/<select(?:\s|>|$)/.test(heroSrc), 'must not use native <select>')
  assert.ok(!/<[a-z][^>]*\btitle=/.test(heroSrc), 'must not use native HTML title= tooltips')
  assert.ok(!heroSrc.includes('disabled:pointer-events-none'), 'must not hide disabled cursor')
})
