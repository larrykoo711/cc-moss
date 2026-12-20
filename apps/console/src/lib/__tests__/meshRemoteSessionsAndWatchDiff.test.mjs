import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { stripTypeScriptTypes } from 'node:module'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const srcDir = resolve(here, '../..')
const readSrc = (rel) => readFileSync(resolve(srcDir, rel), 'utf8')

/**
 * Extracts a contiguous block of TypeScript helper functions from a `.tsx` file,
 * strips type annotations using Node's built-in TypeScript stripper, and evaluates
 * the exact production implementation with zero duplicated test logic.
 */
function loadHelpersFromTsx(relPath, startMarker, endMarker, exportedNames) {
  const src = readSrc(relPath)
  const startIdx = src.indexOf(startMarker)
  assert.notEqual(startIdx, -1, `could not find start marker "${startMarker}" in ${relPath}`)
  const endIdx = src.indexOf(endMarker, startIdx)
  assert.notEqual(endIdx, -1, `could not find end marker "${endMarker}" in ${relPath}`)

  const tsSlice = src.slice(startIdx, endIdx).replaceAll(/^export\s+/gm, '')
  const jsCode = stripTypeScriptTypes(tsSlice, { mode: 'strip' })
  const factory = new Function(`${jsCode}\nreturn { ${exportedNames.join(', ')} };`)
  return factory()
}

test('formatCompactVersionDiff preserves full readable target versions and normalizes v prefixes', () => {
  const { formatCompactVersionDiff } = loadHelpersFromTsx(
    'pages/Watch/WatchPage.tsx',
    'function normalizeVersionLabel(',
    '/** Parse maintenance window strings',
    ['formatCompactVersionDiff'],
  )

  // Regression: v1.6.0 -> v1.6.1 must NEVER strip shared prefix down to "v1.6.0 → 1"
  assert.deepEqual(formatCompactVersionDiff('v1.6.0', 'v1.6.1'), {
    display: 'v1.6.0 → v1.6.1',
    full: 'v1.6.0 → v1.6.1',
  })

  // Bare semver versions receive consistent v prefixes on both sides
  assert.deepEqual(formatCompactVersionDiff('2.1.353', '2.1.360'), {
    display: 'v2.1.353 → v2.1.360',
    full: 'v2.1.353 → v2.1.360',
  })

  // Mixed prefix & uppercase V normalize cleanly
  assert.deepEqual(formatCompactVersionDiff('v1.6.0', '1.6.1'), {
    display: 'v1.6.0 → v1.6.1',
    full: 'v1.6.0 → v1.6.1',
  })
  assert.deepEqual(formatCompactVersionDiff('V0.4.1-dev.81', '0.4.1-dev.82'), {
    display: 'v0.4.1-dev.81 → v0.4.1-dev.82',
    full: 'v0.4.1-dev.81 → v0.4.1-dev.82',
  })

  // Major/minor bumps keep full readable versions
  assert.deepEqual(formatCompactVersionDiff('v1.6.0', 'v2.0.0'), {
    display: 'v1.6.0 → v2.0.0',
    full: 'v1.6.0 → v2.0.0',
  })

  // Non-numeric prefixes remain intact without spurious v
  assert.deepEqual(formatCompactVersionDiff('tmux 3.4', 'tmux 3.5a'), {
    display: 'tmux 3.4 → tmux 3.5a',
    full: 'tmux 3.4 → tmux 3.5a',
  })

  // Identical or blank versions return null so callers fall back to plain current version
  assert.equal(formatCompactVersionDiff('v1.6.0', 'v1.6.0'), null)
  assert.equal(formatCompactVersionDiff('1.6.0', 'v1.6.0'), null)
  assert.equal(formatCompactVersionDiff('', 'v1.6.1'), null)
  assert.equal(formatCompactVersionDiff('v1.6.0', '   '), null)
})

test('MeshNodeDrawer remote session helpers format transport meta, status dots, agent tags, and send toasts', () => {
  const {
    formatPeerSessionsTransportMeta,
    resolveRemoteSessionDot,
    formatRemoteSessionAgent,
    formatPeerSendSuccessToast,
  } = loadHelpersFromTsx(
    'pages/Mesh/MeshNodeDrawer.tsx',
    'function resolveTransportLabel(',
    'function isAbortLikeError(',
    [
      'formatPeerSessionsTransportMeta',
      'resolveRemoteSessionDot',
      'formatRemoteSessionAgent',
      'formatPeerSendSuccessToast',
    ],
  )

  // Transport + latency badge formatting
  assert.equal(
    formatPeerSessionsTransportMeta({
      ok: true,
      transport: 'ws',
      rtt_ms: 18,
      hop_count: 1,
      via_hub: null,
    }),
    'WS · 18ms',
  )
  assert.equal(
    formatPeerSessionsTransportMeta({
      ok: true,
      transport: 'ws',
      rtt_ms: 34,
      hop_count: 2,
      via_hub: 'home-hub',
    }),
    '经 home-hub · 2 跳 · 34ms',
  )
  assert.equal(
    formatPeerSessionsTransportMeta({
      ok: true,
      transport: 'ssh',
      rtt_ms: null,
      hop_count: 1,
      via_hub: null,
    }),
    'SSH',
  )
  assert.equal(
    formatPeerSessionsTransportMeta({
      ok: false,
      transport: 'none',
      rtt_ms: null,
      hop_count: 1,
      via_hub: null,
    }),
    null,
  )

  // Status dot classification
  const workingDot = resolveRemoteSessionDot({
    status: 'running',
    activity: 'working',
    busy: true,
    attention: null,
  })
  assert.equal(workingDot.pulsing, true)
  assert.ok(workingDot.dotClass.includes('bg-moss'))

  const waitingDot = resolveRemoteSessionDot({
    status: 'running',
    activity: 'waiting',
    busy: false,
    attention: 'approval',
  })
  assert.equal(waitingDot.pulsing, false)
  assert.ok(waitingDot.dotClass.includes('bg-amber'))

  const idleDot = resolveRemoteSessionDot({
    status: 'running',
    activity: 'idle',
    busy: false,
    attention: null,
  })
  assert.equal(idleDot.pulsing, false)
  assert.equal(idleDot.dotClass, 'bg-moss')

  const interruptedDot = resolveRemoteSessionDot({
    status: 'interrupted',
    activity: 'interrupted',
    busy: false,
    attention: null,
  })
  assert.equal(interruptedDot.pulsing, false)
  assert.ok(interruptedDot.dotClass.includes('bg-muted-foreground'))

  // Agent tag normalization
  assert.equal(formatRemoteSessionAgent('agy').label, 'AGY')
  assert.equal(formatRemoteSessionAgent('claude').label, 'Claude')
  assert.equal(formatRemoteSessionAgent('codex').label, 'codex')

  // Send toast feedback copy
  assert.deepEqual(
    formatPeerSendSuccessToast('home-hub', 'api-gateway', {
      delivered: true,
      queued: false,
      rtt_ms: 18,
    }),
    { title: '已直达 home-hub · api-gateway（18ms）' },
  )
  assert.deepEqual(
    formatPeerSendSuccessToast('home-mini', 'ops-digest', {
      delivered: false,
      queued: true,
      rtt_ms: null,
    }),
    {
      title: '已入暂存队列，对端上线后自动送达',
      description: 'home-mini · ops-digest',
    },
  )
})

test('Mesh remote session API, drawer outbound guard, and topology refresh wiring stay intact', () => {
  const typesSrc = readSrc('lib/types.ts')
  const apiSrc = readSrc('lib/api.ts')
  const drawerSrc = readSrc('pages/Mesh/MeshNodeDrawer.tsx')
  const canvasSrc = readSrc('pages/Mesh/MeshTopologyCanvas.tsx')

  // Contract types exist
  assert.ok(typesSrc.includes('export interface MeshRemoteSession'))
  assert.ok(typesSrc.includes('export interface MeshPeerSessionsResponse'))
  assert.ok(typesSrc.includes('export interface MeshPeerSendRequest'))
  assert.ok(typesSrc.includes('export interface MeshPeerSendResponse'))

  // API endpoints & CSRF-aware requestJson wiring
  assert.ok(apiSrc.includes('async getMeshPeerSessions('))
  assert.ok(apiSrc.includes('/api/v1/mesh/peers/${encodeURIComponent(peer)}/sessions${qs}'))
  assert.ok(apiSrc.includes('async sendMeshPeerMessage('))
  assert.ok(apiSrc.includes('/api/v1/mesh/peers/${encodeURIComponent(peer)}/send'))

  // Drawer enforces allow_outbound gate, AbortController cleanup, IME guard, maxLength 4000, and calm offline state
  assert.ok(drawerSrc.includes('peer.allow_outbound === true'))
  assert.ok(drawerSrc.includes('new AbortController()'))
  assert.ok(drawerSrc.includes('useComposingKeyGuard'))
  assert.ok(drawerSrc.includes('maxLength={4000}'))
  assert.ok(drawerSrc.includes('暂无法实时拉取（'))
  assert.ok(drawerSrc.includes('暂无活跃会话'))
  assert.ok(drawerSrc.includes('onRefreshTopology?.()'))

  // Canvas forwards silent topology refresh callback to MeshNodeDrawer
  assert.ok(canvasSrc.includes('onRefreshTopology={onRefreshTopology}'))
  assert.ok(canvasSrc.includes('onRefreshTopology={handleSilentRefresh}'))
})
