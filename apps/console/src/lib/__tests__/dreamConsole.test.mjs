import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { demoApi } from '../demo-fallback.ts'

const here = dirname(fileURLToPath(import.meta.url))
const cardPath = resolve(here, '../../pages/Knowledge/DreamConsoleCard.tsx')
const masonryPath = resolve(here, '../../pages/Knowledge/PersonaMasonry.tsx')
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

test('DreamConsoleCard and PersonaMasonry adhere to larry-ui tokens, freeze guard, and single-engine rules', () => {
  const cardSrc = readFileSync(cardPath, 'utf8')
  const masonrySrc = readFileSync(masonryPath, 'utf8')
  const apiSrc = readFileSync(apiPath, 'utf8')

  // Freeze guard & error handling
  assert.ok(cardSrc.includes('useNetworkFreeze'), 'DreamConsoleCard must use useNetworkFreeze')
  assert.ok(cardSrc.includes('isNetworkFrozenError'), 'DreamConsoleCard must guard NetworkFrozenError')
  assert.ok(
    apiSrc.includes("assertMutationAllowed('更新夜间整理设置')") &&
      apiSrc.includes("assertMutationAllowed('立即执行夜间整理')"),
    'api.ts mutating dream methods must enforce assertMutationAllowed',
  )

  // Required UI copy & 4 orthogonal modules
  assert.ok(cardSrc.includes('夜间整理 · Moss Dream'), 'must render card title')
  assert.ok(cardSrc.includes('立即整理'), 'must render run-now CTA')
  assert.ok(cardSrc.includes('记忆与空间'), 'must include memory_space module')
  assert.ok(cardSrc.includes('Slack 表达复盘'), 'must include slack_voice module')
  assert.ok(cardSrc.includes('同事画像演进'), 'must include colleagues module')
  assert.ok(cardSrc.includes('机队与运维复盘'), 'must include fleet_ops module')
  assert.ok(cardSrc.includes('晨报推送'), 'must include deliver_digest toggle')
  assert.ok(cardSrc.includes('最新整理摘要'), 'must include latest digest block')
  assert.ok(cardSrc.includes('最近记录'), 'must include expandable run history')

  // Single-engine & larry-ui static gates
  assert.ok(!cardSrc.includes('motion/react'), 'must not import motion/react')
  assert.ok(!cardSrc.includes('framer-motion'), 'must not import framer-motion')
  assert.ok(!cardSrc.includes('lucide-react'), 'must not import lucide-react')
  assert.ok(!/#[0-9a-fA-F]{3,8}\b/.test(cardSrc), 'must not contain hardcoded hex colors')
  assert.ok(!/\btransition-all\b/.test(cardSrc), 'must not use transition-all')
  assert.ok(!/<select(?:\s|>|$)/.test(cardSrc), 'must not use native <select>')
  assert.ok(!/\btitle=/.test(cardSrc), 'must not use native title= tooltips')
  assert.ok(!cardSrc.includes('disabled:pointer-events-none'), 'must not hide disabled cursor')
  assert.ok(cardSrc.includes('overscroll-contain'), 'scrollable digest/history must use overscroll-contain')
  assert.ok(cardSrc.includes('tabular-nums'), 'numeric metrics must use tabular-nums')

  // Mounted in PersonaMasonry
  assert.ok(masonrySrc.includes("import { DreamConsoleCard } from './DreamConsoleCard'"))
  assert.ok(masonrySrc.includes('<DreamConsoleCard'))
})
