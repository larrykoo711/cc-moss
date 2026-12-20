import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const srcDir = resolve(here, '../..')

const readSrc = (rel) => readFileSync(resolve(srcDir, rel), 'utf8')

test('App.tsx enforces clean 5-route Plan A IA with zero legacy redirects and 1:1 mobile tabs', () => {
  const appSrc = readSrc('App.tsx')
  const mobileNavSrc = readSrc('components/larry-ui/mobile-bottom-nav.tsx')
  const shellSrc = readSrc('components/larry-ui/console-shell.tsx')

  // Exact 5 canonical routes
  assert.ok(
    appSrc.includes("type CanonicalPath = '/' | '/work' | '/memory' | '/team' | '/status'"),
    'App.tsx must define exact 5 canonical routes',
  )
  assert.ok(
    appSrc.includes("new Set<CanonicalPath>(['/', '/work', '/memory', '/team', '/status'])"),
    'VALID_PATHS must contain only the 5 canonical routes',
  )

  // Zero legacy route aliases or redirects
  for (const legacy of [
    "'/contacts'",
    "'/todos'",
    "'/space'",
    "'/knowledge'",
    "'/audit'",
    "'/skills'",
    "'/watch'",
  ]) {
    assert.ok(!appSrc.includes(legacy), `App.tsx must not retain legacy route ${legacy}`)
  }

  // Exact humanized titles & Remixicon imports
  for (const token of [
    'RiHomeSmile2Line',
    'RiBriefcase4Line',
    'RiBookOpenLine',
    'RiTeamLine',
    'RiHeartPulseLine',
    "title: '近况'",
    "title: '工作'",
    "title: '记忆'",
    "title: '伙伴'",
    "title: '状态'",
    'const statusAlertCount = watchAlertCount + slackPendingCount',
  ]) {
    assert.ok(appSrc.includes(token), `App.tsx must include Plan A nav token: ${token}`)
  }

  // Mobile bottom nav supports all 5 tabs 1:1 without overflow slicing
  assert.ok(
    mobileNavSrc.includes('const primaryTabs = tabs.slice(0, 5)'),
    'MobileBottomNav must support 5 primary tabs directly without overflow',
  )
  assert.ok(
    shellSrc.includes('flatItems.slice(0, 5)'),
    'ConsoleShell fallback mobileTabs must match 5 primary tabs',
  )
})

test('WorkPage and StatusPage forward headerCenter without competing usePageChrome calls', () => {
  const workSrc = readSrc('pages/Work/WorkPage.tsx')
  const statusSrc = readSrc('pages/Status/StatusPage.tsx')
  const todosSrc = readSrc('pages/Todos/TodosPage.tsx')
  const spaceSrc = readSrc('pages/Space/SpacePage.tsx')
  const watchSrc = readSrc('pages/Watch/WatchPage.tsx')
  const meshSrc = readSrc('pages/Mesh/MeshTopologyCanvas.tsx')
  const skillsSrc = readSrc('pages/Skills/SkillsPage.tsx')
  const auditSrc = readSrc('pages/Audit/AuditPage.tsx')
  const knowledgeSrc = readSrc('pages/Knowledge/KnowledgePage.tsx')
  const teamSrc = readSrc('pages/Team/TeamPage.tsx')

  // Wrapper pages must NOT call usePageChrome directly
  assert.ok(!workSrc.includes('usePageChrome'), 'WorkPage must delegate usePageChrome to child pages')
  assert.ok(
    !statusSrc.includes('usePageChrome'),
    'StatusPage must delegate usePageChrome to child pages',
  )

  // WorkPage tabs & chrome forwarding
  assert.ok(workSrc.includes("label: '任务'") && workSrc.includes("label: '空间'"))
  assert.ok(workSrc.includes("usePersistedState<WorkTab>('work.tab', 'todos'"))
  assert.ok(workSrc.includes('headerCenter={workHeaderCenter}'))
  assert.ok(todosSrc.includes('center: headerCenter'))
  assert.ok(spaceSrc.includes('center: headerCenter'))

  // StatusPage tabs & chrome forwarding
  assert.ok(
    statusSrc.includes("label: '体检'") &&
      statusSrc.includes("label: '互联'") &&
      statusSrc.includes("label: '技能'") &&
      statusSrc.includes("label: '安全'"),
  )
  assert.ok(statusSrc.includes('headerCenter={statusHeaderCenter}'))
  assert.ok(watchSrc.includes('center: headerCenter'))
  assert.ok(meshSrc.includes('center: headerCenter'))
  assert.ok(skillsSrc.includes('center: headerCenter ?? viewTabsElement'))
  assert.ok(skillsSrc.includes('data-slot="skills-track-toolbar"'))
  assert.ok(auditSrc.includes('center: headerCenter ?? subViewTabsElement'))
  assert.ok(auditSrc.includes('data-slot="audit-subview-toolbar"'))
  assert.ok(auditSrc.includes("label: '总览'") && auditSrc.includes("label: '记录'"))

  // KnowledgePage & TeamPage humanized tab labels
  assert.ok(knowledgeSrc.includes("label: '记忆'") && knowledgeSrc.includes("label: '人设'"))
  assert.ok(
    teamSrc.includes("label: '编队'") &&
      teamSrc.includes("label: '同事'") &&
      teamSrc.includes("label: '群聊'"),
  )
})

test('internal console navigation links target only the 5 canonical Plan A routes', () => {
  const files = [
    'App.tsx',
    'components/StatusCapsule.tsx',
    'components/ConsoleSpotlight.tsx',
    'pages/Overview/OverviewPage.tsx',
    'pages/Overview/OverviewRightRail.tsx',
    'pages/Overview/OverviewKpiRow.tsx',
    'pages/Overview/OverviewProfileHero.tsx',
    'pages/Todos/TodoDetailSheet.tsx',
  ]
  const legacyRouteRe = /['"`]\/(?:knowledge|todos|space|audit|skills|watch|contacts)(?:[/?'"`]|$)/

  for (const rel of files) {
    const src = readSrc(rel)
    assert.ok(!legacyRouteRe.test(src), `${rel} must not contain stale legacy route paths`)
  }
})
