import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import {
  areCapabilitiesEqual,
  DEFAULT_FULL_CAPABILITIES,
  filterSignalsByCapabilities,
  isNavRouteGated,
  isSpotlightGroupAllowed,
  isSpotlightRouteAllowed,
  normalizeCapabilities,
} from '../capabilities.ts'
import { demoApi } from '../demo-fallback.ts'

const here = dirname(fileURLToPath(import.meta.url))
const srcDir = resolve(here, '../..')
const readSrc = (rel) => readFileSync(resolve(srcDir, rel), 'utf8')

test('AgyAccountsCard orders 7d (weekly) outer/index-0 and 5h inner/index-1 with primary brand hues on 7d', () => {
  const src = readSrc('pages/Watch/AgyAccountsCard.tsx')

  // FamilyHalfGauge sorts weekly (7d) before 5h so index 0 = outer large ring and index 1 = inner small ring
  assert.match(
    src,
    /QUOTA_METER_SPECS\.filter\(\(s\) => s\.family === family\)\.sort\(\(a, b\) =>\s*a\.window === b\.window \? 0 : a\.window === 'weekly' \? -1 : 1/,
    'FamilyHalfGauge must order weekly (7d) as index 0 (outer large ring) and 5h as index 1 (inner small ring)',
  )

  // resolveQuotaArcColor gives primary brand hues to outer weekly (7d) and companion hues to inner 5h
  assert.ok(
    src.includes("return window === 'weekly' ? 'var(--ring-cool-5)' : 'var(--ring-cool-4)'"),
    'Gemini outer 7d ring must use Sapphire (--ring-cool-5) and inner 5h must use Aqua (--ring-cool-4)',
  )
  assert.ok(
    src.includes("return window === 'weekly' ? 'var(--ring-warm-2)' : 'var(--ring-warm-3)'"),
    'Claude outer 7d ring must use Terracotta (--ring-warm-2) and inner 5h must use Gold (--ring-warm-3)',
  )

  // Critical threshold overrides remain intact
  assert.ok(src.includes("if (pct < 15) return 'var(--status-err)'"))
  assert.ok(src.includes("if (pct < 25) return 'var(--status-warn)'"))
})

test('Capabilities normalization, signal filtering, spotlight filtering, and nav gating behave deterministically', () => {
  // Default full capabilities preserve backward compat with older daemons
  assert.equal(DEFAULT_FULL_CAPABILITIES.daemon, true)
  assert.equal(DEFAULT_FULL_CAPABILITIES.host_mode, true)
  assert.equal(DEFAULT_FULL_CAPABILITIES.moss_mode, 'host')
  assert.equal(DEFAULT_FULL_CAPABILITIES.slack_enabled, true)
  assert.equal(DEFAULT_FULL_CAPABILITIES.slack_connected, true)

  // Steward mode derivation
  const steward = normalizeCapabilities({
    moss_mode: 'steward',
    slack_enabled: false,
    slack_connected: true, // must clamp to false when slack_enabled is false
    mesh_configured: true,
    mesh_role: 'router',
  })
  assert.equal(steward.host_mode, false)
  assert.equal(steward.moss_mode, 'steward')
  assert.equal(steward.slack_enabled, false)
  assert.equal(steward.slack_connected, false)
  assert.equal(steward.mesh_configured, true)
  assert.equal(steward.mesh_role, 'router')

  // Host without Slack
  const hostNoSlack = normalizeCapabilities({
    host_mode: true,
    slack_enabled: false,
    slack_connected: false,
  })
  assert.equal(hostNoSlack.host_mode, true)
  assert.equal(hostNoSlack.moss_mode, 'host')
  assert.equal(hostNoSlack.slack_enabled, false)

  // Signal filtering strips disabled Slack / host-only stations
  const sampleSignals = [
    { id: 'slack', name: 'Slack', health: 'warn', time: '', summary: '', badge: null, target_hub: 'audit' },
    { id: 'plane-a', name: 'Plane A', health: 'ok', time: '', summary: '', badge: null, target_hub: 'tasks' },
    { id: 'plane-b', name: 'Plane B', health: 'warn', time: '', summary: '', badge: null, target_hub: 'audit' },
    { id: 'plane-c', name: 'Plane C', health: 'ok', time: '', summary: '', badge: null, target_hub: 'tasks' },
    { id: 'patrol', name: 'Patrol', health: 'warn', time: '', summary: '', badge: null, target_hub: 'audit' },
  ]
  assert.deepEqual(
    filterSignalsByCapabilities(sampleSignals, steward).map((s) => s.id),
    ['plane-c'],
  )
  assert.deepEqual(
    filterSignalsByCapabilities(sampleSignals, hostNoSlack).map((s) => s.id),
    ['plane-a', 'plane-c', 'patrol'],
  )
  assert.equal(filterSignalsByCapabilities(sampleSignals, DEFAULT_FULL_CAPABILITIES).length, 5)

  // Spotlight route & group filtering
  assert.equal(isSpotlightRouteAllowed('/', steward), true)
  assert.equal(isSpotlightRouteAllowed('/work?tab=todos', steward), false)
  assert.equal(isSpotlightRouteAllowed('/memory', steward), false)
  assert.equal(isSpotlightRouteAllowed('/team', steward), true)
  assert.equal(isSpotlightRouteAllowed('/team?tab=colleagues', steward), false)
  assert.equal(isSpotlightRouteAllowed('/team?tab=channels', hostNoSlack), false)
  assert.equal(isSpotlightRouteAllowed('/work?tab=todos', hostNoSlack), true)
  assert.equal(isSpotlightRouteAllowed('/status?tab=watch', steward), true)

  assert.equal(isSpotlightGroupAllowed('todos', steward), false)
  assert.equal(isSpotlightGroupAllowed('memory', steward), false)
  assert.equal(isSpotlightGroupAllowed('colleagues', hostNoSlack), false)
  assert.equal(isSpotlightGroupAllowed('channels', hostNoSlack), false)
  assert.equal(isSpotlightGroupAllowed('skills', steward), true)

  // Nav muted hints
  assert.equal(isNavRouteGated('work', steward), true)
  assert.equal(isNavRouteGated('memory', steward), true)
  assert.equal(isNavRouteGated('team', steward), false)
  assert.equal(isNavRouteGated('status', steward), false)
  assert.equal(isNavRouteGated('work', DEFAULT_FULL_CAPABILITIES), false)
})

test('Capability gating is wired cleanly across App, pages, drawers, and onboarding gate', () => {
  const appSrc = readSrc('App.tsx')
  const workSrc = readSrc('pages/Work/WorkPage.tsx')
  const knowledgeSrc = readSrc('pages/Knowledge/KnowledgePage.tsx')
  const teamSrc = readSrc('pages/Team/TeamPage.tsx')
  const overviewSrc = readSrc('pages/Overview/OverviewPage.tsx')
  const heroSrc = readSrc('pages/Overview/OverviewProfileHero.tsx')
  const kpiSrc = readSrc('pages/Overview/OverviewKpiRow.tsx')
  const auditSrc = readSrc('pages/Audit/AuditPage.tsx')
  const auditBoardSrc = readSrc('pages/Audit/AuditBoard.tsx')
  const watchSrc = readSrc('pages/Watch/WatchPage.tsx')
  const skillsSrc = readSrc('pages/Skills/SkillsPage.tsx')
  const switchesSrc = readSrc('components/RuntimeSwitchesSheet.tsx')
  const capsuleSrc = readSrc('components/StatusCapsule.tsx')
  const spotlightSrc = readSrc('components/ConsoleSpotlight.tsx')
  const gateSrc = readSrc('components/CapabilityGate.tsx')

  // App wires CapabilitiesProvider and skips todos fetch when !host_mode
  assert.ok(appSrc.includes('<CapabilitiesProvider capabilities={capabilities}>'))
  assert.ok(appSrc.includes('if (hostMode) {'))
  assert.ok(appSrc.includes('isNavRouteGated('))

  // Work & Knowledge gate on host_mode with CapabilityGate
  assert.ok(workSrc.includes('<CapabilityGate capability="host_mode" feature="work"'))
  assert.ok(knowledgeSrc.includes('<CapabilityGate capability="host_mode" feature="memory"'))

  // TeamPage keeps org topology readable and gates colleagues/channels on host_mode + slack
  assert.ok(teamSrc.includes('readOnly={!caps.host_mode}'))
  assert.ok(teamSrc.includes("capability={caps.host_mode ? 'slack' : 'host_mode'}"))
  assert.ok(teamSrc.includes('feature="team"'))

  // Overview switches cleanly between host digital-teammate view and non-host ops view
  assert.ok(overviewSrc.includes("onNavigate('/status?tab=mesh')"))
  assert.ok(overviewSrc.includes("onNavigate('/status?tab=watch')"))
  assert.ok(heroSrc.includes('data-mode="device"'))
  assert.ok(heroSrc.includes('开启主人模式'))
  assert.ok(heroSrc.includes('本地主理人'))
  assert.ok(kpiSrc.includes('P2P 互联设备') && kpiSrc.includes('agy 额度'))

  // Audit hides slack_pending filters & counters when !caps.slack_enabled
  assert.ok(auditSrc.includes("opt.value !== 'slack_pending'"))
  assert.ok(auditSrc.includes('if (caps.slack_enabled) {'))
  assert.ok(auditBoardSrc.includes('caps.slack_enabled'))

  // Watch & Skills avoid 409 Moss upgrade dispatch in non-host mode via copy-command fallback
  assert.ok(watchSrc.includes('anyUpgradeable && caps.host_mode'))
  assert.ok(watchSrc.includes('data-slot="watch-copy-upgrade-btn"'))
  assert.ok(skillsSrc.includes('actionableTotal > 0 && caps.host_mode'))
  assert.ok(skillsSrc.includes('data-slot="skills-copy-upgrade-btn"'))

  // RuntimeSwitchesSheet hides slack_join_intro when !slack, replaces cron with guidance when !host_mode, keeps token rotation
  assert.ok(switchesSrc.includes('{showSlackJoinIntro && ('))
  assert.ok(switchesSrc.includes('data-slot="switches-cron-host-hint"'))
  assert.ok(switchesSrc.includes('handleRotateToken'))

  // StatusCapsule & Spotlight filter by capabilities
  assert.ok(capsuleSrc.includes('filterSignalsByCapabilities'))
  assert.ok(spotlightSrc.includes('isSpotlightRouteAllowed'))
  assert.ok(spotlightSrc.includes('isSpotlightGroupAllowed'))

  // CapabilityGate follows taste & UI gate rules (zero hardcoded hex, zero transition-all, zero title=)
  assert.ok(gateSrc.includes('cc-moss config set moss.mode host'))
  assert.ok(gateSrc.includes('cc-moss slack setup'))
  assert.ok(gateSrc.includes('motion-reduce:animate-none'))
  assert.ok(!/#[0-9a-fA-F]{3,8}\b/.test(gateSrc), 'CapabilityGate must not use hardcoded hex colors')
  assert.ok(!/\btransition-all\b/.test(gateSrc), 'CapabilityGate must not use transition-all')
  assert.ok(!/<[a-z][^>]*\btitle=/.test(gateSrc), 'CapabilityGate must not use native title=')
})

test('demoApi mesh fixtures expose isolated dual-zone topology, standby hub, ping, and outbox flush', () => {
  const topo = demoApi.getMeshTopology()
  assert.equal(topo.schema, 1)
  assert.equal(topo.device_id, 'laptop-main')
  assert.equal(topo.role, 'sed')
  assert.equal(topo.allow_cross_zone_relay, false)
  assert.equal(topo.zones.length, 2)
  assert.deepEqual(
    topo.zones.map((z) => z.name).sort(),
    ['home', 'office'],
  )
  assert.ok(
    topo.zones.every((z) => z.hubs.length >= 1),
    'each demo mesh zone must declare its isolated hub list',
  )

  const standbyHub = topo.peers.find((p) => p.state === 'standby')
  assert.ok(standbyHub, 'office zone must include a standby hub peer')
  assert.equal(standbyHub.peer, 'office-hub-2')
  assert.equal(standbyHub.zone, 'office')
  assert.equal(standbyHub.role_hint, 'router')
  assert.equal(standbyHub.is_primary_hub, false)
  assert.ok(
    topo.edges.some((e) => e.target === 'office-hub-2' && e.kind === 'standby_failover' && e.state === 'standby'),
    'edges must include standby_failover edge to office-hub-2',
  )

  // Verify zero private/real hostnames or leaked secrets
  const serialized = JSON.stringify(topo)
  assert.ok(!/192\.168\.|10\.\d+\.\d+\.\d+/.test(serialized), 'demo mesh must not embed private RFC 1918 IPs')
  assert.ok(
    topo.peers.every((p) => !('psk' in p)),
    'peer payloads must never expose raw PSK material (boolean psk_configured only)',
  )

  // Verify ping updates peer RTT and returns ok
  const pingRes = demoApi.pingMeshPeer('home-hub')
  assert.equal(pingRes.ok, true)
  assert.equal(pingRes.peer, 'home-hub')
  assert.equal(pingRes.zone, 'home')
  assert.equal(pingRes.transport, 'ws')
  assert.equal(typeof pingRes.rtt_ms, 'number')

  // Verify outbox flush drains buffered messages cleanly
  const beforePending = topo.stats.outbox_total
  assert.ok(beforePending > 0, 'demo fixture should start with buffered messages on sleeping peer')
  const flushRes = demoApi.flushMeshOutbox('home-mini')
  assert.equal(flushRes.ok, true)
  assert.equal(flushRes.delivered, beforePending)
  assert.equal(flushRes.buffered, 0)

  const afterTopo = demoApi.getMeshTopology()
  assert.equal(afterTopo.stats.outbox_total, 0)
  assert.equal(afterTopo.recent_events[0]?.outcome, 'accepted')
})

test('areCapabilitiesEqual prevents redundant state updates on structurally identical capability snapshots', () => {
  const base = { ...DEFAULT_FULL_CAPABILITIES }
  const clone = { ...DEFAULT_FULL_CAPABILITIES }

  assert.equal(areCapabilitiesEqual(base, base), true)
  assert.equal(areCapabilitiesEqual(base, clone), true)
  assert.equal(areCapabilitiesEqual(null, null), true)
  assert.equal(areCapabilitiesEqual(undefined, undefined), true)
  assert.equal(areCapabilitiesEqual(null, undefined), false)
  assert.equal(areCapabilitiesEqual(null, base), false)
  assert.equal(areCapabilitiesEqual(base, null), false)

  // Every single capability field change must be detected
  const mutations = [
    { daemon: false },
    { moss_enabled: false },
    { moss_mode: 'steward' },
    { host_mode: false },
    { slack_enabled: false },
    { slack_connected: false },
    { mesh_configured: true },
    { mesh_role: 'router' },
    { agy_installed: false },
  ]
  for (const patch of mutations) {
    assert.equal(
      areCapabilitiesEqual(base, { ...base, ...patch }),
      false,
      `areCapabilitiesEqual must detect diff on ${Object.keys(patch).join(', ')}`,
    )
  }
})

test('App.tsx bootstrap eliminates auth/session render-fetch loop and WatchPage runtime KPI stays consistent', () => {
  const appSrc = readSrc('App.tsx')
  const watchSrc = readSrc('pages/Watch/WatchPage.tsx')

  // App.tsx guards setSessionCapabilities with areCapabilitiesEqual at every call site
  const setCapMatches = appSrc.match(/setSessionCapabilities\(/g) ?? []
  const guardedMatches = appSrc.match(/areCapabilitiesEqual\(prev,\s*nextCaps\)/g) ?? []
  assert.equal(
    setCapMatches.length,
    2,
    'expected exactly 2 setSessionCapabilities call sites (bootstrap + reauth)',
  )
  assert.equal(
    guardedMatches.length,
    setCapMatches.length,
    'every setSessionCapabilities call must be guarded by areCapabilitiesEqual',
  )

  // loadOverview must NOT depend on sessionCapabilities (permanently stable [] deps)
  const loadOverviewBlock = appSrc.slice(
    appSrc.indexOf('const loadOverview = useCallback'),
    appSrc.indexOf('const scheduleSilentOverviewRefresh'),
  )
  assert.ok(
    !loadOverviewBlock.includes('[sessionCapabilities]'),
    'loadOverview must never list sessionCapabilities in useCallback deps',
  )
  assert.ok(
    loadOverviewBlock.includes('capabilitiesRef.current'),
    'loadOverview must read capabilitiesRef.current to stay permanently stable',
  )
  assert.match(
    loadOverviewBlock,
    /\},\s*\[\]\)/,
    'loadOverview useCallback must have an empty dependency array []',
  )

  // WatchPage KPI card, patrol summary, and runtime pill must all handle stale_sessions distinctly from update_available
  assert.ok(watchSrc.includes('function runtimeSummaryText('))
  assert.ok(watchSrc.includes('function runtimeBadgeLabel('))
  assert.ok(watchSrc.includes('`${unlinkedCount} 个需重连`'))
  assert.ok(watchSrc.includes('`${upgradeableCount} 项可升级`'))
  assert.ok(watchSrc.includes('`${staleCount} 个旧版会话`'))
  assert.ok(watchSrc.includes("return '需重连'"))
  assert.ok(watchSrc.includes("return '可升级'"))
  assert.ok(watchSrc.includes("return '旧版会话'"))
  assert.ok(watchSrc.includes("return '已最新'"))
  assert.ok(
    watchSrc.includes('model.upgradeableCount > 0 || model.staleCount > 0'),
    'WatchPage KPI icon and subtitle tone must surface amber when staleCount > 0',
  )
})
