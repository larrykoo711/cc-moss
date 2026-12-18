import assert from 'node:assert/strict'
import test from 'node:test'
import {
  QUOTA_METER_SPECS,
  activeAccount,
  bucketCaption,
  formatResetCountdown,
  isBucketExhausted,
  isClaudeFallbackOnly,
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
