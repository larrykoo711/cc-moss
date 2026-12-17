import assert from 'node:assert/strict'
import test from 'node:test'
import {
  DAEMON_FAILURE_THRESHOLD,
  FREEZE_TOAST_ID,
  NetworkFrozenError,
  NetworkStateController,
  RECOVERY_SETTLE_WINDOW_MS,
  computeOfflineProbeDelayMs,
  formatOfflineDuration,
  getFreezeTooltip,
  isNetworkFrozenError,
  normalizeDaemonNetworkStatus,
} from '../networkState.ts'

test('starts online and detects daemon offline_hibernating + recovering phases', () => {
  let now = 1_700_000_000_000
  const ctrl = new NetworkStateController({
    now: () => now,
    initialBrowserOnline: true,
  })

  assert.equal(ctrl.getSnapshot().phase, 'online')
  assert.equal(ctrl.getSnapshot().isFrozen, false)
  assert.equal(ctrl.getSnapshot().countdownSecs, 0)

  // Daemon transitions to offline_hibernating
  const offlineSince = now - 15_000
  const s1 = ctrl.updateDaemonStatus(
    {
      schema: 1,
      phase: 'offline_hibernating',
      since_ms: offlineSince,
      updated_at_ms: now,
      reason: 'dns_timeout',
      offline_count: 1,
      last_recovery_at_ms: null,
    },
    now,
  )
  assert.equal(s1.phase, 'offline_hibernating')
  assert.equal(s1.source, 'daemon')
  assert.equal(s1.isFrozen, true)
  assert.equal(s1.isOffline, true)
  assert.equal(s1.offlineSinceMs, offlineSince)
  assert.equal(s1.reason, 'dns_timeout')

  // Daemon enters recovering
  now += 5_000
  const s2 = ctrl.updateDaemonStatus(
    {
      schema: 1,
      phase: 'recovering',
      since_ms: now,
      updated_at_ms: now,
      reason: null,
      offline_count: 1,
      last_recovery_at_ms: null,
    },
    now,
  )
  assert.equal(s2.phase, 'recovering')
  assert.equal(s2.isFrozen, true)
  assert.equal(s2.isRecovering, true)
  assert.equal(s2.isOffline, false)

  // Daemon reports online -> enters 5s post-recovery settling freeze window
  now += 3_000
  const s3 = ctrl.updateDaemonStatus(
    {
      schema: 1,
      phase: 'online',
      since_ms: now,
      updated_at_ms: now,
      reason: null,
      offline_count: 1,
      last_recovery_at_ms: now,
    },
    now,
  )
  assert.equal(s3.phase, 'settling')
  assert.equal(s3.isFrozen, true)
  assert.equal(s3.isSettling, true)
  assert.equal(s3.countdownSecs, 5)

  // Advance 2.1s -> 3s remaining
  now += 2_100
  const s4 = ctrl.tick(now)
  assert.equal(s4.phase, 'settling')
  assert.equal(s4.isFrozen, true)
  assert.equal(s4.countdownSecs, 3)

  // Advance past 5s window -> fully unfrozen online
  now += RECOVERY_SETTLE_WINDOW_MS
  const s5 = ctrl.tick(now)
  assert.equal(s5.phase, 'online')
  assert.equal(s5.isFrozen, false)
  assert.equal(s5.isSettling, false)
  assert.equal(s5.countdownSecs, 0)
})

test('combines browser offline event and consecutive daemon fetch failures', () => {
  let now = 2_000_000_000_000
  const ctrl = new NetworkStateController({
    now: () => now,
    initialBrowserOnline: true,
  })

  // Single fetch failure does not immediately mark daemon unreachable
  ctrl.recordFetchNetworkError(now)
  assert.equal(ctrl.getSnapshot().consecutiveFetchFailures, 1)
  assert.equal(ctrl.getSnapshot().daemonUnreachable, false)
  assert.equal(ctrl.getSnapshot().isFrozen, false)

  // Threshold fetch failure marks daemon_unreachable and freezes mutations
  now += 1_000
  for (let i = 1; i < DAEMON_FAILURE_THRESHOLD; i += 1) {
    ctrl.recordFetchNetworkError(now)
  }
  assert.equal(ctrl.getSnapshot().phase, 'daemon_unreachable')
  assert.equal(ctrl.getSnapshot().isFrozen, true)
  assert.equal(ctrl.getSnapshot().isOffline, true)

  // Successful fetch clears daemonUnreachable -> enters 5s settling window
  now += 2_000
  ctrl.recordFetchSuccess(now)
  assert.equal(ctrl.getSnapshot().daemonUnreachable, false)
  assert.equal(ctrl.getSnapshot().phase, 'settling')
  assert.equal(ctrl.getSnapshot().isFrozen, true)
  assert.equal(ctrl.getSnapshot().countdownSecs, 5)

  // Reconnect flap: browser goes offline during settling -> cancels settle and re-enters offline
  now += 1_500
  ctrl.setBrowserOnline(false, now)
  assert.equal(ctrl.getSnapshot().phase, 'offline_hibernating')
  assert.equal(ctrl.getSnapshot().source, 'browser')
  assert.equal(ctrl.getSnapshot().isFrozen, true)
  assert.equal(ctrl.getSnapshot().isSettling, false)

  // Browser returns online -> restarts fresh 5s settling window
  now += 4_000
  ctrl.setBrowserOnline(true, now)
  assert.equal(ctrl.getSnapshot().phase, 'settling')
  assert.equal(ctrl.getSnapshot().countdownSecs, 5)

  // Completes after 5s
  now += RECOVERY_SETTLE_WINDOW_MS
  ctrl.tick(now)
  assert.equal(ctrl.getSnapshot().phase, 'online')
  assert.equal(ctrl.getSnapshot().isFrozen, false)
})

test('honors daemon last_recovery_at_ms within 5s even on fresh tab load', () => {
  let now = 3_000_000_000_000
  const ctrl = new NetworkStateController({
    now: () => now,
    initialBrowserOnline: true,
  })

  // Fresh tab receives overview showing daemon recovered 2 seconds ago
  const snap = ctrl.updateDaemonStatus(
    {
      schema: 1,
      phase: 'online',
      since_ms: now - 2_000,
      updated_at_ms: now,
      reason: null,
      offline_count: 2,
      last_recovery_at_ms: now - 2_000,
    },
    now,
  )
  assert.equal(snap.phase, 'settling')
  assert.equal(snap.isFrozen, true)
  assert.equal(snap.countdownSecs, 3)

  // 3 seconds later, unfrozen
  now += 3_000
  const done = ctrl.tick(now)
  assert.equal(done.phase, 'online')
  assert.equal(done.isFrozen, false)
})

test('mutation guard blocks while frozen with deduplicated toast ID and allows once unfrozen', () => {
  let now = 4_000_000_000_000
  const ctrl = new NetworkStateController({
    now: () => now,
    initialBrowserOnline: true,
  })

  const toasts = []
  ctrl.registerNotifier((title, description, dedupeId) => {
    toasts.push({ title, description, dedupeId })
  })

  // Online -> mutation allowed, no toast
  assert.deepEqual(ctrl.guardMutation('派发升级', now), { allowed: true })
  assert.equal(toasts.length, 0)

  // Offline -> rapid clicks blocked with fixed dedupe ID & NetworkFrozenError
  ctrl.setBrowserOnline(false, now)
  const v1 = ctrl.guardMutation('派发升级', now)
  assert.equal(v1.allowed, false)
  assert.ok(v1.error instanceof NetworkFrozenError)
  assert.equal(isNetworkFrozenError(v1.error), true)
  assert.equal(v1.error.code, 'network_frozen')
  assert.equal(v1.error.phase, 'offline_hibernating')

  assert.throws(
    () => ctrl.assertMutationAllowed('新建任务', now),
    (err) => isNetworkFrozenError(err) && err.phase === 'offline_hibernating',
  )
  assert.equal(toasts.length, 2)
  assert.equal(toasts[0].dedupeId, FREEZE_TOAST_ID)
  assert.equal(toasts[1].dedupeId, FREEZE_TOAST_ID)

  // Transition to settling -> still blocked during 5s cooldown
  now += 1_000
  ctrl.setBrowserOnline(true, now)
  const vSettling = ctrl.guardMutation('运行定时任务', now)
  assert.equal(vSettling.allowed, false)
  assert.equal(vSettling.error.phase, 'settling')
  assert.equal(vSettling.error.countdownSecs, 5)
  assert.ok(getFreezeTooltip(ctrl.getSnapshot()).includes('5s'))

  // After 5s cooldown -> mutation allowed again
  now += RECOVERY_SETTLE_WINDOW_MS
  assert.deepEqual(ctrl.guardMutation('运行定时任务', now), { allowed: true })
})

test('normalizes malformed daemon payloads, probe backoff schedule, and offline duration formatting', () => {
  const def = normalizeDaemonNetworkStatus(undefined)
  assert.equal(def.phase, 'online')
  assert.equal(def.since_ms, 0)
  assert.equal(def.reason, null)

  const unknownPhase = normalizeDaemonNetworkStatus({
    phase: /** @type {any} */ ('weird_state'),
    since_ms: -10,
    reason: '   ',
  })
  assert.equal(unknownPhase.phase, 'online')
  assert.equal(unknownPhase.since_ms, 0)
  assert.equal(unknownPhase.reason, null)

  assert.equal(computeOfflineProbeDelayMs(0), 5_000)
  assert.equal(computeOfflineProbeDelayMs(1), 7_500)
  assert.equal(computeOfflineProbeDelayMs(2), 10_000)
  assert.equal(computeOfflineProbeDelayMs(99), 10_000)

  assert.equal(formatOfflineDuration(null, 100_000), '')
  assert.equal(formatOfflineDuration(100_000, 118_000), '18 秒')
  assert.equal(formatOfflineDuration(100_000, 100_000 + 135_000), '2 分 15 秒')
  assert.equal(formatOfflineDuration(100_000, 100_000 + 3_900_000), '1 小时 5 分')
})
