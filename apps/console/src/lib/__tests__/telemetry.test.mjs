import assert from 'node:assert/strict'
import test from 'node:test'
import {
  CLIENT_EVENT_ENDPOINT,
  TELEMETRY_DEDUPE_WINDOW_MS,
  TELEMETRY_MAX_EVENTS_PER_WINDOW,
  TELEMETRY_RATE_WINDOW_MS,
  configureClientTelemetry,
  isTelemetryEndpoint,
  redactSensitiveText,
  reportClientEvent,
  resetClientTelemetryForTests,
} from '../telemetry.ts'

function createMockFetch(calls, { rejectWith, throwSync } = {}) {
  return (url, init) => {
    calls.push({ url, init })
    if (throwSync) {
      throw throwSync
    }
    if (rejectWith) {
      return Promise.reject(rejectWith)
    }
    return Promise.resolve({ ok: true, status: 204 })
  }
}

test('deduplicates identical (event, reason) within 30s and allows again after window', () => {
  resetClientTelemetryForTests()
  const calls = []
  let nowMs = 1_000_000

  configureClientTelemetry({
    fetchImpl: createMockFetch(calls),
    getCsrfToken: () => 'csrf-abc-123',
    getRoute: () => '/overview',
    now: () => nowMs,
  })

  assert.equal(
    reportClientEvent({ level: 'error', event: 'api_request_failed', reason: 'GET /api/v1/overview (502)' }),
    true,
  )
  assert.equal(calls.length, 1)

  // Duplicate within 30s is dropped
  nowMs += TELEMETRY_DEDUPE_WINDOW_MS - 1
  assert.equal(
    reportClientEvent({ level: 'error', event: 'api_request_failed', reason: 'GET /api/v1/overview (502)' }),
    false,
  )
  assert.equal(calls.length, 1)

  // Different reason is allowed
  assert.equal(
    reportClientEvent({ level: 'error', event: 'api_request_failed', reason: 'GET /api/v1/todos (500)' }),
    true,
  )
  assert.equal(calls.length, 2)

  // Same (event, reason) after 30s window is allowed again
  nowMs += 1
  assert.equal(
    reportClientEvent({ level: 'error', event: 'api_request_failed', reason: 'GET /api/v1/overview (502)' }),
    true,
  )
  assert.equal(calls.length, 3)

  // Verify CSRF header and keepalive flag
  const first = calls[0]
  assert.equal(first.url, CLIENT_EVENT_ENDPOINT)
  assert.equal(first.init.method, 'POST')
  assert.equal(first.init.keepalive, true)
  assert.equal(first.init.credentials, 'same-origin')
  assert.equal(first.init.headers['X-Moss-CSRF'], 'csrf-abc-123')
})

test('caps telemetry at 15 events per 60s window and recovers after 60s', () => {
  resetClientTelemetryForTests()
  const calls = []
  let nowMs = 2_000_000

  configureClientTelemetry({
    fetchImpl: createMockFetch(calls),
    now: () => nowMs,
  })

  for (let i = 0; i < TELEMETRY_MAX_EVENTS_PER_WINDOW; i += 1) {
    assert.equal(
      reportClientEvent({ level: 'error', event: 'window_error', reason: `err-${i}` }),
      true,
    )
  }
  assert.equal(calls.length, TELEMETRY_MAX_EVENTS_PER_WINDOW)

  // 16th distinct event within 60s must be dropped
  nowMs += TELEMETRY_RATE_WINDOW_MS - 1
  assert.equal(
    reportClientEvent({ level: 'error', event: 'window_error', reason: 'err-overflow' }),
    false,
  )
  assert.equal(calls.length, TELEMETRY_MAX_EVENTS_PER_WINDOW)

  // After 60s window passes, dispatching resumes
  nowMs += 1
  assert.equal(
    reportClientEvent({ level: 'error', event: 'window_error', reason: 'err-recovered' }),
    true,
  )
  assert.equal(calls.length, TELEMETRY_MAX_EVENTS_PER_WINDOW + 1)
})

test('never sends telemetry for /api/v1/debug/client-event itself', () => {
  resetClientTelemetryForTests()
  const calls = []

  configureClientTelemetry({
    fetchImpl: createMockFetch(calls),
  })

  assert.equal(isTelemetryEndpoint('/api/v1/debug/client-event'), true)
  assert.equal(isTelemetryEndpoint('/api/v1/debug/client-event?foo=1'), true)
  assert.equal(isTelemetryEndpoint('http://127.0.0.1:17420/api/v1/debug/client-event'), true)
  assert.equal(isTelemetryEndpoint('/api/v1/overview'), false)

  assert.equal(
    reportClientEvent({
      level: 'error',
      event: 'api_request_failed',
      reason: 'POST /api/v1/debug/client-event (500)',
    }),
    false,
  )
  assert.equal(
    reportClientEvent({
      level: 'error',
      event: 'api_request_failed',
      reason: 'Network failure',
      data: { path: '/api/v1/debug/client-event' },
    }),
    false,
  )
  assert.equal(
    reportClientEvent({
      level: 'error',
      event: 'api_request_failed',
      reason: 'Network failure',
      data: { url: 'http://127.0.0.1:17420/api/v1/debug/client-event?retry=1' },
    }),
    false,
  )
  assert.equal(calls.length, 0)
})

test('redacts tokens and secrets client-side across reason, route, and data', () => {
  resetClientTelemetryForTests()
  const calls = []

  configureClientTelemetry({
    fetchImpl: createMockFetch(calls),
  })

  const fakeAnthropicKey = ['sk', 'ant', 'api03', 'secret123456789'].join('-')
  const fakeSlackToken = ['xoxb', '1234', '5678', 'abcdefg'].join('-')
  const fakeSlackToken2 = ['xoxb', '999', '888', '777777'].join('-')
  const fakeProjKey = ['sk', 'proj', '9999999999'].join('-')

  const sample = `Failed with ${fakeAnthropicKey} and ${fakeSlackToken} and Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig at https://example.com/cb?token=topsecret123&ok=1`
  const redacted = redactSensitiveText(sample)
  assert.ok(!redacted.includes(fakeAnthropicKey))
  assert.ok(!redacted.includes(fakeSlackToken))
  assert.ok(!redacted.includes('eyJhbGciOiJIUzI1NiJ9'))
  assert.ok(!redacted.includes('topsecret123'))
  assert.ok(redacted.includes('Bearer [REDACTED]'))
  assert.ok(redacted.includes('?token=[REDACTED]'))

  assert.equal(
    reportClientEvent({
      level: 'warn',
      event: 'sse_disconnected',
      reason: `Stream failed with Bearer abcdef123456 and ${fakeProjKey}`,
      route: '/status?token=should-strip-query',
      duration_ms: 1420.6,
      data: {
        note: `slack token ${fakeSlackToken2}`,
        api_key: 'never-leak-this',
        attempt: 2,
      },
    }),
    true,
  )

  assert.equal(calls.length, 1)
  const sent = JSON.parse(calls[0].init.body)
  assert.equal(sent.level, 'warn')
  assert.equal(sent.route, '/status')
  assert.equal(sent.duration_ms, 1421)
  assert.ok(!sent.reason.includes('abcdef123456'))
  assert.ok(!sent.reason.includes(fakeProjKey))
  assert.equal(sent.data.api_key, '[REDACTED]')
  assert.ok(!sent.data.note.includes(fakeSlackToken2))
  assert.equal(sent.data.attempt, 2)
})

test('never throws when fetch rejects or throws synchronously, and respects isDisabled', async () => {
  resetClientTelemetryForTests()
  const calls = []

  configureClientTelemetry({
    fetchImpl: createMockFetch(calls, { rejectWith: new Error('daemon down') }),
  })
  assert.equal(
    reportClientEvent({ level: 'error', event: 'window_error', reason: 'async-reject-case' }),
    true,
  )

  configureClientTelemetry({
    fetchImpl: createMockFetch(calls, { throwSync: new Error('sync boom') }),
  })
  assert.equal(
    reportClientEvent({ level: 'error', event: 'window_error', reason: 'sync-throw-case' }),
    true,
  )

  configureClientTelemetry({
    fetchImpl: createMockFetch(calls),
    isDisabled: () => true,
  })
  assert.equal(
    reportClientEvent({ level: 'error', event: 'window_error', reason: 'disabled-case' }),
    false,
  )
  assert.equal(calls.length, 2)

  // Flush microtasks to verify no unhandled rejection escapes
  await new Promise((resolve) => setTimeout(resolve, 10))
})
