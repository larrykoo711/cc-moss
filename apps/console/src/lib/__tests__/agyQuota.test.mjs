import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import {
  QUOTA_METER_SPECS,
  activeAccount,
  bucketCaption,
  computeResetArcPercent,
  formatLiveCountdown,
  formatResetCountdown,
  formatSleepElapsed,
  isBucketExhausted,
  isClaudeFallbackOnly,
  isQuotaHibernating,
  quotaPercent,
  quotaTone,
  sortAccounts,
  tightestBucket,
} from '../agyQuota.ts'

const NOW = 1_800_000_000_000
const HOUR = 3_600_000

function account(overrides = {}) {
  return {
    account_key: 'sha256-000000000000',
    email_masked: 'a*****ce@example.com',
    plan_tier: 'Google AI Ultra',
    is_active_login: false,
    observed_at_ms: NOW,
    buckets: {},
    sessions: [],
    ...overrides,
  }
}

test('quotaTone follows >50 ok, 20..50 warn, <20 err thresholds', () => {
  assert.equal(quotaTone({ remaining_fraction: 0.51, exhausted: false }), 'ok')
  assert.equal(quotaTone({ remaining_fraction: 0.5, exhausted: false }), 'warn')
  assert.equal(quotaTone({ remaining_fraction: 0.2, exhausted: false }), 'warn')
  assert.equal(quotaTone({ remaining_fraction: 0.19, exhausted: false }), 'err')
  assert.equal(quotaTone({ remaining_fraction: 0.9, exhausted: true }), 'err')
  assert.equal(quotaTone(undefined), 'err')
})

test('quotaPercent clamps, rounds and never shows 0 while quota is left', () => {
  assert.equal(quotaPercent({ remaining_fraction: 1, exhausted: false }), 100)
  assert.equal(quotaPercent({ remaining_fraction: 1.4, exhausted: false }), 100)
  assert.equal(quotaPercent({ remaining_fraction: 0.604, exhausted: false }), 60)
  assert.equal(quotaPercent({ remaining_fraction: 0.002, exhausted: false }), 1)
  assert.equal(quotaPercent({ remaining_fraction: 0, exhausted: false }), 0)
  assert.equal(quotaPercent({ remaining_fraction: 0.7, exhausted: true }), 0)
  assert.equal(isBucketExhausted({ remaining_fraction: 0.00001, exhausted: false }), true)
})

test('formatResetCountdown renders compact d/h/m and handles unknowns', () => {
  assert.equal(formatResetCountdown(null, NOW), null)
  assert.equal(formatResetCountdown(0, NOW), null)
  assert.equal(formatResetCountdown(NOW - 1000, NOW), '<1m')
  assert.equal(formatResetCountdown(NOW + 12 * 60_000, NOW), '12m')
  assert.equal(formatResetCountdown(NOW + 3 * HOUR + 12 * 60_000, NOW), '3h 12m')
  assert.equal(formatResetCountdown(NOW + 5 * HOUR, NOW), '5h')
  assert.equal(formatResetCountdown(NOW + 51 * HOUR + 18 * 60_000, NOW), '2d 3h')
  assert.equal(formatResetCountdown(NOW + 48 * HOUR + 30 * 60_000, NOW), '2d')
})

test('bucketCaption shows exhausted reset hint', () => {
  const resetAt = NOW + 51 * HOUR + 18 * 60_000
  assert.equal(bucketCaption({ remaining_fraction: 0, reset_at_ms: resetAt, exhausted: true }, NOW), '已用完 · 2d 3h 后重置')
  assert.equal(bucketCaption({ remaining_fraction: 0, reset_at_ms: null, exhausted: true }, NOW), '已用完')
  assert.equal(bucketCaption({ remaining_fraction: 0.6, reset_at_ms: NOW + 2 * HOUR, exhausted: false }, NOW), '2h 后重置')
  assert.equal(bucketCaption({ remaining_fraction: 1, reset_at_ms: null, exhausted: false }, NOW), '—')
  assert.equal(bucketCaption(undefined, NOW), '—')
})

test('meter specs order Gemini before Claude', () => {
  assert.deepEqual(
    QUOTA_METER_SPECS.map((s) => s.key),
    ['gemini_5h', 'gemini_weekly', 'claude_5h', 'claude_weekly'],
  )
})

test('isClaudeFallbackOnly flags Claude as the only pool left', () => {
  const old = account({
    buckets: {
      gemini_5h: { remaining_fraction: 0.3, exhausted: false },
      gemini_weekly: { remaining_fraction: 0, exhausted: true },
      claude_5h: { remaining_fraction: 0.6, exhausted: false },
      claude_weekly: { remaining_fraction: 0.58, exhausted: false },
    },
  })
  assert.equal(isClaudeFallbackOnly(old), true)
  const fresh = account({
    buckets: {
      gemini_weekly: { remaining_fraction: 1, exhausted: false },
      claude_weekly: { remaining_fraction: 1, exhausted: false },
    },
  })
  assert.equal(isClaudeFallbackOnly(fresh), false)
  const allOut = account({
    buckets: {
      gemini_weekly: { remaining_fraction: 0, exhausted: true },
      claude_weekly: { remaining_fraction: 0, exhausted: true },
    },
  })
  assert.equal(isClaudeFallbackOnly(allOut), false)
})

test('tightestBucket, activeAccount and sortAccounts', () => {
  const a = account({
    account_key: 'a',
    is_active_login: true,
    buckets: {
      gemini_5h: { remaining_fraction: 0.9, exhausted: false },
      claude_weekly: { remaining_fraction: 0.15, exhausted: false },
    },
  })
  const b = account({ account_key: 'b', sessions: [{ name: 'x', source: 'tmux', stale_account: true }] })
  const c = account({ account_key: 'c', observed_at_ms: NOW + 1 })
  const t = tightestBucket(a)
  assert.equal(t?.spec.key, 'claude_weekly')
  assert.equal(t?.percent, 15)
  assert.equal(t?.tone, 'err')
  assert.equal(tightestBucket(account()), null)
  assert.equal(tightestBucket(null), null)
  assert.equal(activeAccount({ accounts: [b, a] })?.account_key, 'a')
  assert.equal(activeAccount(null), null)
  assert.deepEqual(
    sortAccounts([c, b, a]).map((x) => x.account_key),
    ['a', 'b', 'c'],
  )
})

test('isQuotaHibernating reflects active hibernation flag safely', () => {
  assert.equal(isQuotaHibernating(null), false)
  assert.equal(isQuotaHibernating(undefined), false)
  assert.equal(
    isQuotaHibernating({
      schema: 1,
      active: false,
      since_ms: 0,
      updated_at_ms: NOW,
      reason: null,
      email_masked: null,
      plan_tier: null,
      gemini_reset_at_ms: null,
      claude_reset_at_ms: null,
      earliest_reset_at_ms: null,
      paused_sessions: 0,
      last_woke_at_ms: null,
    }),
    false,
  )
  assert.equal(
    isQuotaHibernating({
      schema: 1,
      active: true,
      since_ms: NOW - 60_000,
      updated_at_ms: NOW,
      reason: 'all_model_families_exhausted',
      email_masked: 'l*****11@example.com',
      plan_tier: 'Google AI Ultra',
      gemini_reset_at_ms: NOW + HOUR,
      claude_reset_at_ms: NOW + 2 * HOUR,
      earliest_reset_at_ms: NOW + HOUR,
      paused_sessions: 2,
      last_woke_at_ms: null,
    }),
    true,
  )
})

test('formatLiveCountdown renders HH:MM:SS under 24h, day/hour over 24h, and terminal labels', () => {
  assert.equal(formatLiveCountdown(null, NOW), '等待中')
  assert.equal(formatLiveCountdown(0, NOW), '等待中')
  assert.equal(formatLiveCountdown(NOW, NOW), '即将重置')
  assert.equal(formatLiveCountdown(NOW - 5_000, NOW), '即将重置')
  assert.equal(formatLiveCountdown(NOW + 500, NOW), '即将重置')
  assert.equal(formatLiveCountdown(NOW + HOUR + 12 * 60_000 + 8_000, NOW), '01:12:08')
  assert.equal(formatLiveCountdown(NOW + 59_000, NOW), '00:00:59')
  assert.equal(formatLiveCountdown(NOW + 23 * HOUR + 59 * 60_000 + 59_000, NOW), '23:59:59')
  assert.equal(formatLiveCountdown(NOW + 24 * HOUR, NOW), '1天')
  assert.equal(formatLiveCountdown(NOW + 38 * HOUR + 15 * 60_000, NOW), '1天 14时')
})

test('computeResetArcPercent smoothly clamps elapsed fraction and handles edge cases', () => {
  assert.equal(computeResetArcPercent(NOW - HOUR, null, NOW), 0)
  assert.equal(computeResetArcPercent(NOW - HOUR, 0, NOW), 0)
  assert.equal(computeResetArcPercent(NOW - HOUR, NOW - 1000, NOW), 100)
  assert.equal(computeResetArcPercent(NOW - HOUR, NOW + HOUR, NOW), 50)
  assert.equal(computeResetArcPercent(NOW, NOW + 4 * HOUR, NOW), 0)
  assert.equal(computeResetArcPercent(NOW - 3 * HOUR, NOW + HOUR, NOW), 75)
  assert.equal(computeResetArcPercent(0, NOW + 2.5 * HOUR, NOW), 50)
  assert.equal(computeResetArcPercent(NOW + 10_000, NOW + 10 * HOUR, NOW), 0)
})

test('formatSleepElapsed formats compact elapsed duration', () => {
  assert.equal(formatSleepElapsed(null, NOW), null)
  assert.equal(formatSleepElapsed(0, NOW), null)
  assert.equal(formatSleepElapsed(NOW - 12_000, NOW), '<1m')
  assert.equal(formatSleepElapsed(NOW - 28 * 60_000, NOW), '28m')
  assert.equal(formatSleepElapsed(NOW - (2 * HOUR + 5 * 60_000), NOW), '2h 5m')
  assert.equal(formatSleepElapsed(NOW - 26 * HOUR, NOW), '1d 2h')
})

test('logged-out AgyAccountsResponse has no activeAccount and AgyAccountsCard gates badge and notice cleanly', () => {
  const historical = account({ account_key: 'old-a', is_active_login: false })
  const loggedOutPayload = {
    active_login: null,
    accounts: [historical],
    migration: { pending: 0, queued: 0, asked_at_ms: null },
    recent_failovers: [],
    tap_installed: true,
    logged_out: true,
    logged_out_at_ms: NOW - 5 * 60_000,
    last_known_email_masked: 'a*****ce@example.com',
  }
  assert.equal(activeAccount(loggedOutPayload), null)

  const here = dirname(fileURLToPath(import.meta.url))
  const cardSrc = readFileSync(resolve(here, '../../pages/Watch/AgyAccountsCard.tsx'), 'utf8')
  assert.ok(cardSrc.includes('Boolean(data?.logged_out) && !data?.active_login'))
  assert.ok(cardSrc.includes('data-slot="watch-agy-logged-out-pill"'))
  assert.ok(cardSrc.includes('已退出登录'))
  assert.ok(cardSrc.includes('data-slot="watch-agy-logged-out-banner"'))
  assert.ok(cardSrc.includes('Antigravity 已退出登录（原账号 ${lastKnownEmail}），请在终端重新登录。'))
  assert.ok(cardSrc.includes('Antigravity 当前已退出登录，请在终端重新登录。'))
  // Non-active historical/logged-out accounts must stay collapsed in DormantAccountRow
  // instead of competing with the active login's full-color hero gauges.
  assert.ok(!cardSrc.includes('if (acc.is_active_login || accountHasAnyReading(acc))'))
  assert.ok(cardSrc.includes('data-slot="watch-agy-dormant-badge"'))
  assert.ok(cardSrc.includes('data-slot="watch-agy-dormant-snapshot"'))
})
