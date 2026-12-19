import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { formatActionError } from '../../larry-ui/console/error-sanitizer.ts'
import {
  clearAuthExpired,
  CONSOLE_AUTH_EXPIRED_MESSAGE,
  getAuthExpired,
  hasAuthErrorUiSubscribers,
  isConsoleAuthError,
  markAuthExpired,
  subscribeAuthExpired,
} from '../authState.ts'

const here = dirname(fileURLToPath(import.meta.url))
const srcDir = resolve(here, '../..')
const readSrc = (rel) => readFileSync(resolve(srcDir, rel), 'utf8')

test('authState classifies 401 and raw "Authentication required" cleanly without leaks', () => {
  clearAuthExpired()
  assert.equal(getAuthExpired(), false)
  assert.equal(isConsoleAuthError(new Error('Authentication required')), true)
  assert.equal(isConsoleAuthError('Authentication required'), true)
  assert.equal(isConsoleAuthError({ status: 401, message: 'unauthorized' }), true)
  assert.equal(isConsoleAuthError('Invalid web console token'), true)
  assert.equal(isConsoleAuthError('网络超时'), false)

  assert.equal(
    CONSOLE_AUTH_EXPIRED_MESSAGE,
    '当前会话已过期，重新打开控制台链接即可继续',
  )
  assert.ok(
    !formatActionError(new Error('SQLITE_ERROR: no such table: secrets')).includes('SQLITE'),
    'must never leak raw technical diagnostics',
  )
})

test('authState tracks UI subscribers to deduplicate 401 header toasts', () => {
  clearAuthExpired()
  assert.equal(hasAuthErrorUiSubscribers(), false)
  let notifications = 0
  const unsub = subscribeAuthExpired(() => {
    notifications += 1
  })
  try {
    assert.equal(hasAuthErrorUiSubscribers(), true)
    markAuthExpired()
    assert.equal(getAuthExpired(), true)
    assert.equal(notifications, 1)
    markAuthExpired()
    assert.equal(notifications, 1)
    clearAuthExpired()
    assert.equal(getAuthExpired(), false)
    assert.equal(notifications, 2)
  } finally {
    unsub()
    clearAuthExpired()
  }
  assert.equal(hasAuthErrorUiSubscribers(), false)
})

test('sse.ts tears down EventSource synchronously on pagehide/beforeunload and deduplicates 401 toast', () => {
  const sseSrc = readSrc('lib/sse.ts')
  assert.match(sseSrc, /addEventListener\('pagehide',/)
  assert.match(sseSrc, /addEventListener\('beforeunload',/)
  assert.match(sseSrc, /addEventListener\('pageshow',/)
  assert.match(sseSrc, /!hasAuthErrorUiSubscribers\(\)/)
  assert.ok(
    !sseSrc.includes('cc-moss moss web'),
    'SSE 401 copy must avoid CLI jargon and use plain Chinese copy',
  )
})

test('AdaptiveTabSwitch collapsed trigger separates badge and chevron in a shrink-0 cluster', () => {
  const src = readSrc('larry-ui/console/adaptive-tab-switch.tsx')
  assert.match(
    src,
    /inline-flex min-w-\[68px\] max-w-full shrink-0 cursor-pointer items-center justify-between/,
    'collapsed trigger button must keep stable minimum width while bounding max-w-full',
  )
  assert.match(
    src,
    /<span className="inline-flex min-w-0 items-center gap-1\.5">/,
    'left label slot must own min-w-0 truncation',
  )
  assert.match(
    src,
    /data-slot="adaptive-tab-trigger-end"\s+className="inline-flex shrink-0 items-center gap-1"\s*>\s*\{renderCountBadge\(activeItem\?\.count, true, 'trigger'\)\}/,
    'badge and chevron must share a dedicated shrink-0 right cluster so they never collide',
  )
})
