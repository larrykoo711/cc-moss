import assert from 'node:assert/strict'
import test from 'node:test'
import {
  formatBytes,
  formatClockTime,
  formatCompactDuration,
  formatRelativeTime,
  formatShortTimestamp,
  formatTokenCount,
} from '../format.ts'

test('formatBytes handles B, KB, MB, GB, decimals, and empty fallbacks', () => {
  assert.equal(formatBytes(0), '0 B')
  assert.equal(formatBytes(-5), '0 B')
  assert.equal(formatBytes(undefined), '0 B')
  assert.equal(formatBytes(undefined, { emptyFallback: '' }), '')
  assert.equal(formatBytes(512), '512 B')
  assert.equal(formatBytes(1024), '1 KB')
  assert.equal(formatBytes(1536, { kbDecimals: 1 }), '1.5 KB')
  assert.equal(formatBytes(2.5 * 1024 * 1024), '2.5 MB')
  assert.equal(formatBytes(2.5 * 1024 * 1024, { mbDecimals: 2 }), '2.50 MB')
  assert.equal(formatBytes(3.2 * 1024 * 1024 * 1024), '3.2 GB')
})

test('formatShortTimestamp formats plain local and ISO timestamps cleanly', () => {
  assert.equal(formatShortTimestamp('2026-12-10 14:22:05'), '12-10 14:22')
  assert.equal(formatShortTimestamp('2026-12-10T09:05:00'), '12-10 09:05')
  assert.equal(formatShortTimestamp(''), '—')
  assert.equal(formatShortTimestamp(null, 'N/A'), 'N/A')
  assert.equal(formatShortTimestamp('not-a-date'), 'not-a-date')
})

test('formatRelativeTime supports long, compact, and fallbackAfterDays modes', () => {
  const now = Date.UTC(2026, 11, 15, 12, 0, 0)
  assert.equal(formatRelativeTime(now - 20_000, { nowMs: now }), '刚刚')
  assert.equal(formatRelativeTime(now - 5 * 60_000, { nowMs: now }), '5 分钟前')
  assert.equal(formatRelativeTime(now - 5 * 60_000, { nowMs: now, style: 'compact' }), '5m')
  assert.equal(formatRelativeTime(now - 3 * 3600_000, { nowMs: now }), '3 小时前')
  assert.equal(formatRelativeTime(now - 3 * 3600_000, { nowMs: now, style: 'compact' }), '3h')
  assert.equal(formatRelativeTime(now - 4 * 86_400_000, { nowMs: now }), '4 天前')
  assert.equal(formatRelativeTime(now - 4 * 86_400_000, { nowMs: now, style: 'compact' }), '4d')
  assert.equal(formatRelativeTime(null, { emptyFallback: '尚未核查' }), '尚未核查')
  assert.equal(formatRelativeTime('invalid', { invalidFallback: '刚刚' }), '刚刚')

  const oldTs = now - 35 * 86_400_000
  const monthDay = formatRelativeTime(oldTs, {
    nowMs: now,
    style: 'compact',
    fallbackAfterDays: 30,
    fallbackFormat: 'month-day',
  })
  assert.match(monthDay, /^\d{1,2}-\d{1,2}$/)
})

test('formatClockTime formats 24h HH:mm:ss and HH:mm', () => {
  const sample = new Date(2026, 11, 15, 8, 5, 9)
  assert.equal(formatClockTime(sample), '08:05:09')
  assert.equal(formatClockTime(sample, { seconds: false }), '08:05')
  assert.equal(formatClockTime(null, { emptyFallback: '未记录' }), '未记录')
})

test('formatCompactDuration formats idle seconds and uptime durations', () => {
  assert.equal(formatCompactDuration(null), '—')
  assert.equal(formatCompactDuration(0, { zeroLabel: '刚启动', showDays: true }), '刚启动')
  assert.equal(formatCompactDuration(42), '42s')
  assert.equal(formatCompactDuration(780), '13m')
  assert.equal(formatCompactDuration(3 * 3600 + 15 * 60), '3h 15m')
  assert.equal(formatCompactDuration(2 * 86_400 + 5 * 3600, { showDays: true }), '2d 5h')
})

test('formatTokenCount formats tokens into compact units', () => {
  assert.equal(formatTokenCount(0), '0')
  assert.equal(formatTokenCount(850), '850')
  assert.equal(formatTokenCount(4_200), '4.2k')
  assert.equal(formatTokenCount(108_400), '108k')
  assert.equal(formatTokenCount(1_000_000), '1.0M')
})
