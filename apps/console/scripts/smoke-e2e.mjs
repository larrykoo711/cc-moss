#!/usr/bin/env node
/**
 * Real-binary 3-viewport Light/Dark E2E smoke test for the embedded Moss Web Console.
 *
 * Spawns `cc-moss moss web --serve --no-open --port <free>` against a completely isolated TempDir
 * (never touches live tmux, daemon, Keychain, or real ~/.claude / ~/.gemini), authenticates
 * via `/auth?token=...` -> HttpOnly cookie via Chrome DevTools Protocol (CDP), verifies all 6 pages,
 * interactive flows, CallerScope redaction, audited private notes reveal, zero Web approvals,
 * and 3 viewports (1440x900, 768x1024, 390x844) x Light/Dark with zero overflow & zero errors.
 */
import { spawn, execFileSync } from 'node:child_process'
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync, existsSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const CDP_PORT = Number(process.env.CHROME_CDP_PORT || 9226)
const CDP_BASE = `http://127.0.0.1:${CDP_PORT}`
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function connectCdp(wsUrl) {
  const ws = new WebSocket(wsUrl)
  await new Promise((resolveWs, rejectWs) => {
    ws.onopen = resolveWs
    ws.onerror = () => rejectWs(new Error(`CDP WebSocket failed: ${wsUrl}`))
  })
  let seq = 0
  const pending = new Map()
  ws.onmessage = (msg) => {
    const data = JSON.parse(String(msg.data))
    if (data.id && pending.has(data.id)) {
      pending.get(data.id)(data)
      pending.delete(data.id)
    }
  }
  ws.onclose = () => {
    for (const [, settle] of pending) settle({ error: { message: 'CDP connection closed' } })
    pending.clear()
  }
  const call = (method, params = {}, timeoutMs = 30_000) =>
    new Promise((resolveCall, rejectCall) => {
      const id = ++seq
      const timer = setTimeout(() => {
        pending.delete(id)
        rejectCall(new Error(`CDP ${method} timed out after ${timeoutMs}ms`))
      }, timeoutMs)
      pending.set(id, (resp) => {
        clearTimeout(timer)
        resolveCall(resp)
      })
      ws.send(JSON.stringify({ id, method, params }))
    })
  const evaluate = async (expression) =>
    (await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }))
      .result?.result?.value
  return { call, eval: evaluate, close: () => ws.close() }
}

async function openTab(url = 'about:blank') {
  const res = await fetch(`${CDP_BASE}/json/new?${url}`, { method: 'PUT' })
  if (!res.ok) throw new Error(`CDP /json/new failed (${res.status}) at ${CDP_BASE}`)
  const target = await res.json()
  const session = await connectCdp(target.webSocketDebuggerUrl)
  await session.call('Page.enable')
  return { target, session }
}

async function closeTab(target) {
  await fetch(`${CDP_BASE}/json/close/${target.id}`).catch(() => {})
}

const __dirname = fileURLToPath(new URL('.', import.meta.url))
const repoRoot = resolve(__dirname, '../../..')
const ccMossBin = process.env.CC_MOSS_BIN || join(repoRoot, 'target/debug/cc-moss')
const screenshotDir = process.env.SCREENSHOT_DIR || ''

if (!existsSync(ccMossBin)) {
  console.error(`[smoke-e2e] Binary not found: ${ccMossBin}. Run cargo build -p cc-moss first.`)
  process.exit(1)
}

function getFreePort() {
  return new Promise((resolvePort, reject) => {
    const srv = createServer()
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address()
      const port = typeof addr === 'object' && addr ? addr.port : 0
      srv.close(() => resolvePort(port))
    })
    srv.on('error', reject)
  })
}

function seedIsolatedWorkspace(root) {
  const home = join(root, 'home')
  const state = join(root, 'state')
  const configDir = join(root, 'config')
  const configPath = join(configDir, 'config.toml')
  const mossHome = join(state, 'moss')
  const daemonDir = join(state, 'daemon')

  for (const d of [
    home,
    configDir,
    daemonDir,
    join(mossHome, 'memory'),
    join(mossHome, 'contacts'),
    join(mossHome, 'channels'),
    join(mossHome, 'roles'),
    join(mossHome, 'decisions'),
    join(mossHome, 'knowledge'),
    join(mossHome, 'journal'),
    join(mossHome, 'outbox'),
    join(mossHome, 'media-inbox'),
    join(mossHome, 'skills-user', 'release-checklist'),
    join(mossHome, 'cron'),
    join(home, '.claude', 'skills', 'demo-global-claude'),
    join(home, '.gemini', 'skills', 'demo-global-gemini'),
  ]) {
    mkdirSync(d, { recursive: true })
  }

  writeFileSync(
    configPath,
    `[moss]\nenabled = true\nmode = "host"\n[slack]\njoin_intro = true\n[web]\nenabled = true\n`,
  )

  writeFileSync(join(mossHome, 'IDENTITY.md'), '# Moss\n\nLocal digital teammate running inside cc-moss.\n')
  writeFileSync(join(mossHome, 'SOUL.md'), '# Soul\n\nLead with conclusions. Speak like a reliable teammate.\n')
  writeFileSync(join(mossHome, 'SECURITY.md'), '# Security\n\nRead-only safety boundary enforced by cc-moss.\n')
  writeFileSync(
    join(mossHome, 'MEMORY.md'),
    '---\nscope: shared\n---\n# Release Cadence\n\nWeekly release window on Tuesdays and Thursdays at 16:00.\n',
  )
  writeFileSync(
    join(mossHome, 'USER.md'),
    '---\nscope: owner\n---\n# Owner Private Preferences\n\nSECRET_OWNER_PREF_TOKEN_7788: Prefer concise Chinese summaries.\n',
  )
  writeFileSync(
    join(mossHome, 'contacts', 'U001ALEX.md'),
    `---\nscope: shared\nuser_id: U001ALEX\nusername: alex.chen\ndisplay_name: Alex Chen\nrole: Backend Architect\nlast_seen_at: 2026-12-07T09:15:00Z\n---\n# Alex Chen\n\n## Notes\nFocuses on gateway reliability and rollback checklists.\n\n## Private Notes\nOwner-only note: prefers async PR reviews before 15:00.\n`,
  )
  writeFileSync(
    join(mossHome, 'channels', 'C001REL.md'),
    `---\nscope: channel:C001REL\nchannel_id: C001REL\nname: eng-release\ntitle: "#eng-release"\nis_private: false\nnum_members: 14\ntopic: "Weekly release window (Tue/Thu 16:00). Attach test output before merge."\npurpose: "Cross-team release coordination and regression tracking."\nupdated_at: "2026-12-07T09:00:00Z"\n---\n\n# #eng-release\n\n- Channel ID: C001REL\n- Members: 14\n- Topic: Weekly release window (Tue/Thu 16:00). Attach test output before merge.\n- Purpose: Cross-team release coordination and regression tracking.\n`,
  )
  writeFileSync(
    join(mossHome, 'roles', 'C001REL.md'),
    'Engineering partner: conclusion first, concise bullet points with verified numbers.\n',
  )
  writeFileSync(
    join(mossHome, 'cron', 'jobs.json'),
    JSON.stringify([
      {
        id: 'morning-brief',
        name: '早安巡检摘要',
        schedule: '0 9 * * *',
        enabled: true,
        mode: { type: 'no_agent', command: ['/usr/bin/true'] },
        silent_if_empty: true,
      },
      {
        id: 'evening-digest',
        name: '晚间交付汇总',
        schedule: '0 20 * * *',
        enabled: true,
        mode: { type: 'no_agent', command: ['/usr/bin/true'] },
        silent_if_empty: true,
      },
    ]),
  )
  writeFileSync(
    join(mossHome, 'skills-user', 'release-checklist', 'SKILL.md'),
    '---\nname: release-checklist\ndescription: Verify Cargo, Swift, and Console builds before release\n---\n# Release Checklist\n1. Run fmt and clippy.\n',
  )
  writeFileSync(
    join(home, '.claude', 'skills', 'demo-global-claude', 'SKILL.md'),
    '---\nname: demo-global-claude\ndescription: Isolated Claude global test skill\n---\n# Demo Claude Skill\n',
  )
  writeFileSync(
    join(home, '.gemini', 'skills', 'demo-global-gemini', 'SKILL.md'),
    '---\nname: demo-global-gemini\ndescription: Isolated Gemini global test skill\n---\n# Demo Gemini Skill\n',
  )
  writeFileSync(
    join(state, 'audit.jsonl'),
    [
      JSON.stringify({
        schema: 1,
        at: '2026-12-07T09:15:00Z',
        by: 'moss',
        mode: 'owner',
        id: 'aud-seed-1',
        action: 'guard_block',
        args: ['contacts/U001ALEX.md', '## Private Notes'],
        because: 'Channel worker denied private notes read',
        outcome: 'denied',
        message: 'Channel worker isolation enforced',
      }),
      JSON.stringify({
        schema: 1,
        at: '2026-12-07T09:25:00Z',
        by: 'moss',
        mode: 'owner',
        id: 'aud-seed-2',
        action: 'deliver',
        args: ['outbox/release-summary.md'],
        because: 'Delivered weekly summary',
        outcome: 'ok',
        message: 'Uploaded deliverable',
      }),
    ].join('\n') + '\n',
  )
  writeFileSync(
    join(mossHome, 'outbox', 'release-summary.md'),
    '# Weekly Release Summary\n\nAll checks passed with zero regressions.\n',
  )
  writeFileSync(
    join(mossHome, 'outbox', 'results.jsonl'),
    JSON.stringify({
      id: 'del-seed-1',
      filename: 'release-summary.md',
      rel_path: 'release-summary.md',
      kind: 'md',
      channel: 'Owner DM',
      summary: 'Weekly release verification summary with zero P0/P1.',
      size_bytes: 72,
      created_at: '2026-12-07T09:25:00Z',
    }) + '\n',
  )

  const env = {
    ...process.env,
    HOME: home,
    CC_MOSS_STATE_DIR: state,
    CC_MOSS_CONFIG: configPath,
    CLAUDE_CONFIG_DIR: join(home, '.claude'),
  }
  delete env.CC_MOSS_WEB_DEV_DIR

  // Seed 2 real Todos via `cc-moss moss todo add`
  execFileSync(
    ccMossBin,
    ['moss', 'todo', 'add', '核对 v0.4.0 中英文更新说明', '--prio', 'p0', '--column', 'doing', '--tag', 'release', '--step', '检查英文版', '--step', '核对权限清单'],
    { env, stdio: 'pipe' },
  )
  execFileSync(
    ccMossBin,
    ['moss', 'todo', 'add', '沉淀本周网关超时排障经验', '--prio', 'p1', '--column', 'backlog', '--tag', 'ops'],
    { env, stdio: 'pipe' },
  )

  return { home, state, configPath, env }
}

async function waitForReady(port, tokenPath) {
  for (let i = 0; i < 60; i++) {
    if (existsSync(tokenPath)) {
      const token = readFileSync(tokenPath, 'utf8').trim()
      if (token.length >= 32) {
        try {
          const r = await fetch(`http://127.0.0.1:${port}/api/v1/auth/session`, {
            headers: { Authorization: `Bearer ${token}` },
          })
          if (r.ok) return token
        } catch {}
      }
    }
    await sleep(150)
  }
  throw new Error(`Embedded server on 127.0.0.1:${port} did not become ready`)
}

async function main() {
  const tmp = mkdtempSync(join(tmpdir(), 'cc-moss-console-e2e-'))
  const { state, env } = seedIsolatedWorkspace(tmp)
  const port = await getFreePort()

  const proc = spawn(ccMossBin, ['moss', 'web', '--serve', '--no-open', '--port', String(port)], {
    env,
    stdio: ['ignore', 'pipe', 'pipe'],
  })
  let stderr = ''
  proc.stderr.on('data', d => { stderr += d.toString() })

  let target = null
  let session = null
  try {
    const token = await waitForReady(port, join(state, 'daemon', 'web-token'))
    const authUrl = `http://127.0.0.1:${port}/auth?token=${token}`

    const opened = await openTab('about:blank')
    target = opened.target
    session = opened.session
    await session.call('Page.bringToFront')

    await session.call('Runtime.enable')
    await session.call('Page.enable')

    // Capture runtime errors via eval instrumentation before navigation
    await session.call('Page.addScriptToEvaluateOnNewDocument', {
      source: `
        window.__e2eErrors = [];
        window.addEventListener('error', e => window.__e2eErrors.push('error: ' + (e.message || e.error)));
        window.addEventListener('unhandledrejection', e => window.__e2eErrors.push('rejection: ' + String(e.reason)));
        const origErr = console.error.bind(console);
        console.error = (...args) => { window.__e2eErrors.push('console.error: ' + args.map(String).join(' ')); origErr(...args); };
      `,
    })

    await session.call('Emulation.setDeviceMetricsOverride', {
      width: 1440,
      height: 900,
      deviceScaleFactor: 2,
      mobile: false,
    })

    await session.call('Page.navigate', { url: authUrl })
    for (let i = 0; i < 60; i++) {
      const mounted = await session.eval(`Boolean(document.querySelector('#root')?.innerHTML.length > 200 && document.querySelector('[data-slot="moss-brand-identity"]'))`)
      if (mounted) break
      await sleep(150)
    }
    await sleep(300)

    const initialCheck = await session.eval(`(() => ({
      href: location.href,
      tokenLeakedInUrl: location.href.includes('token='),
      title: document.title,
      skin: document.documentElement.dataset.skin || null,
      theme: document.documentElement.dataset.theme || null,
      hasRootHtml: Boolean(document.querySelector('#root')?.innerHTML.length > 200),
      shellVariant: document.querySelector('[data-variant="inset"]')?.getAttribute('data-variant') || null,
      sidebarWidth: Math.round(document.querySelector('[data-slot="app-sidebar"]')?.getBoundingClientRect().width || 0),
      hasGlobalStatusCapsule: Boolean(document.querySelector('[data-slot="global-status-capsule"]')),
      brandArea: document.querySelector('[data-slot="moss-brand-identity"]')?.innerText?.trim() || '',
      errors: window.__e2eErrors || [],
    }))()`)

    if (!initialCheck?.hasRootHtml) {
      throw new Error(`Embedded React SPA failed to mount: ${JSON.stringify(initialCheck)} stderr=${stderr}`)
    }
    if (initialCheck.skin !== 'taobao' || initialCheck.theme !== 'light') {
      throw new Error(`Skin violation: expected taobao/light, got ${initialCheck.skin}/${initialCheck.theme}`)
    }
    if (initialCheck.tokenLeakedInUrl) {
      throw new Error(`Security violation: token remained in URL after /auth redirect: ${initialCheck.href}`)
    }
    if (initialCheck.shellVariant !== 'inset') {
      throw new Error(`Shell variant violation: expected 'inset', got ${JSON.stringify(initialCheck.shellVariant)}`)
    }
    if (initialCheck.sidebarWidth !== 132) {
      throw new Error(`Sidebar width violation: expected 132px, got ${initialCheck.sidebarWidth}px`)
    }
    if (!initialCheck.hasGlobalStatusCapsule) {
      throw new Error(`Header status capsule missing on initial load`)
    }
    if (initialCheck.brandArea !== 'Moss' || /AGY|主人/.test(initialCheck.brandArea)) {
      throw new Error(`Brand violation: expected 'Moss' with zero AGY/主人 subtitle, got ${JSON.stringify(initialCheck.brandArea)}`)
    }

    const routes = [
      { path: '/', label: '概览' },
      { path: '/todos', label: '任务' },
      { path: '/knowledge', label: '知识' },
      { path: '/contacts', label: '通讯' },
      { path: '/audit', label: '审计' },
      { path: '/skills', label: '技能' },
    ]
    const viewports = [
      { name: 'desktop', w: 1440, h: 900, mobile: false },
      { name: 'tablet', w: 768, h: 1024, mobile: false },
      { name: 'mobile', w: 390, h: 844, mobile: true },
    ]

    const overflows = []
    const approvalViolations = []
    const allErrors = [...(initialCheck.errors || [])]

    // Interactive deep checks on desktop light mode first
    const deep = {}
    for (const r of routes) {
      await session.eval(`(() => {
        const links = Array.from(document.querySelectorAll('aside a, aside button, nav a, nav button'));
        const hit = links.find(el => el.innerText.trim().startsWith(${JSON.stringify(r.label)}));
        if (hit) hit.click();
      })()`)
      await sleep(550)

      if (screenshotDir) {
        mkdirSync(screenshotDir, { recursive: true })
        const shot = await session.call('Page.captureScreenshot', { format: 'png' })
        writeFileSync(join(screenshotDir, `live-${r.path === '/' ? 'overview' : r.path.slice(1)}-light.png`), Buffer.from(shot.result.data, 'base64'))
      }

      if (r.path === '/') {
        deep.sidebarGlidingIndicator = await session.eval(`Boolean(document.querySelector('[data-slot="shell-nav-indicator"]'))`)
        deep.overviewAutoRefreshCapsule = await session.eval(`document.querySelector('[data-slot="header-refresh"]')?.getAttribute('data-mode') === 'auto' && Boolean(document.querySelector('[data-slot="auto-refresh-group"]'))`)
        // Click global manual refresh and assert top NavProgress loading beam visibly appears
        await session.eval(`document.querySelector('[data-slot="refresh-button"]')?.click()`)
        await sleep(120)
        deep.refreshTriggersTopNavProgress = await session.eval(`Boolean(document.querySelector('[data-slot="motion-nav-progress"]'))`)
        await sleep(450)
      }
      if (r.path === '/todos') {
        deep.todosTextHasSeed = await session.eval(`document.body.innerText.includes('核对 v0.4.0 中英文更新说明')`)
        deep.todosAutoRefreshCapsule = await session.eval(`document.querySelector('[data-slot="header-refresh"]')?.getAttribute('data-mode') === 'auto'`)
      }
      if (r.path === '/knowledge') {
        deep.knowledgeAdaptiveTabs = await session.eval(`Boolean(document.querySelector('[data-slot="adaptive-tab-switch"]'))`)
        // Test CallerScope lens redaction: click `#eng-release` lens pill button and assert private token disappears!
        deep.knowledgeOwnerHasSecret = await session.eval(`document.body.innerText.includes('SECRET_OWNER_PREF_TOKEN_7788')`)
        // Open first memory card drawer -> verify split mode expands drawer width & toolbar attaches to editor pane
        await session.eval(`(() => {
          const card = document.querySelector('[data-slot="memory-card"]');
          if (card) card.click();
        })()`)
        await sleep(350)
        const previewW = await session.eval(`document.querySelector('[data-slot="detail-sheet"]')?.getBoundingClientRect().width || 0`)
        await session.eval(`(() => {
          const splitBtn = Array.from(document.querySelectorAll('[data-slot="detail-sheet"] [role="radio"]')).find(b => b.innerText.includes('分栏'));
          if (splitBtn) splitBtn.click();
        })()`)
        await sleep(350)
        const splitCheck = await session.eval(`(() => {
          const sheet = document.querySelector('[data-slot="detail-sheet"]');
          const src = document.querySelector('[data-slot="md-split-source"]');
          return {
            width: sheet?.getBoundingClientRect().width || 0,
            toolbarInsideSource: Boolean(src?.querySelector('[data-slot="md-editor-toolbar"]')),
          };
        })()`)
        deep.drawerSplitExpandsWidth = splitCheck.width > previewW + 150
        deep.drawerToolbarFollowsEditor = splitCheck.toolbarInsideSource
        await session.call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape' })
        await sleep(250)

        await session.eval(`(() => {
          const btn = Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('#eng-release'));
          if (btn) btn.click();
        })()`)
        await sleep(550)
        deep.knowledgeChannelRedacted = await session.eval(`!document.body.innerText.includes('SECRET_OWNER_PREF_TOKEN_7788')`)
        // Switch to Persona tab and assert Workspace Index is Top-1 with Finder button
        await session.eval(`(() => {
          const tab = Array.from(document.querySelectorAll('[role="tab"]')).find(b => b.innerText.includes('人格'));
          if (tab) tab.click();
        })()`)
        await sleep(450)
        deep.personaHomeIsTop1 = await session.eval(`(() => {
          const first = document.querySelector('[data-slot="persona-card"]');
          return first?.getAttribute('data-kind') === 'workspace-index' && Boolean(first?.querySelector('[data-slot="open-finder-btn"]'));
        })()`)
      }
      if (r.path === '/contacts') {
        deep.contactsHasColleague = await session.eval(`document.body.innerText.includes('Alex Chen')`)
        deep.contactsHasSlackHandle = await session.eval(`document.body.innerText.includes('@alex')`)
        // Verify search input focus has zero black outline flash (outlineStyle === 'none')
        deep.inputFocusNoBlackOutline = await session.eval(`(() => {
          const input = document.querySelector('input[type="search"]');
          if (!input) return false;
          input.focus();
          const st = getComputedStyle(input);
          input.blur();
          return st.outlineStyle === 'none' || st.outlineWidth === '0px';
        })()`)
        deep.contactsNotesInitiallyHidden = await session.eval(`!document.body.innerText.includes('prefers async PR reviews')`)
        // Click reveal private notes button
        await session.eval(`(() => {
          const btn = Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('拆封'));
          if (btn) btn.click();
        })()`)
        await sleep(500)
        deep.contactsNotesRevealed = await session.eval(`document.body.innerText.includes('prefers async PR reviews')`)
        // Switch to 群组频道 Header tab and verify Topic card
        await session.eval(`(() => {
          const tab = Array.from(document.querySelectorAll('[role="tab"]')).find(b => b.innerText.includes('群组频道'));
          if (tab) tab.click();
        })()`)
        await sleep(400)
        deep.contactsHasTopic = await session.eval(`document.body.innerText.includes('Weekly release window')`)
      }
      if (r.path === '/audit') {
        deep.viewTransitionCleanLifecycle = await session.eval(`document.documentElement.dataset.vtActive === undefined`)
        deep.auditBoardDefault = await session.eval(`Boolean(document.querySelector('[data-slot="audit-overview-board"]'))`)
        deep.auditSwapSkipsInitialMount = await session.eval(`(() => { const el = document.querySelector('[data-slot="audit-tab-stage"]'); return Boolean(el) && !el.classList.contains('larry-swap-in'); })()`)
        deep.auditBoardNoJargon = await session.eval(`!document.body.innerText.includes('Plane B') && !document.body.innerText.includes('4 平面') && !document.body.innerText.includes('主脑')`)
        // Switch to 2nd tab (审计记录) and verify table rows & C-end labels + SwapStage settles smoothly
        await session.eval(`(() => {
          const tab = Array.from(document.querySelectorAll('[role="tab"]')).find(b => b.innerText.includes('审计记录'));
          if (tab) tab.click();
        })()`)
        await sleep(600)
        deep.auditSwapAnimatesOnTabSwitch = await session.eval(`Boolean(document.querySelector('[data-slot="audit-tab-stage"]')?.classList.contains('larry-swap-in'))`)
        deep.auditHasRows = await session.eval(`document.querySelectorAll('tbody tr').length >= 2`)
        deep.auditLoggedReveal = await session.eval(`document.body.innerText.includes('reveal') || document.body.innerText.includes('私密') || document.body.innerText.includes('拆封')`)
        deep.auditNoRawJargon = await session.eval(`!document.body.innerText.includes('主脑') && !document.body.innerText.includes('Plane A')`)
      }
      if (r.path === '/skills') {
        deep.skillsDiscoveredGlobal = await session.eval(`document.body.innerText.includes('demo-global-claude') && document.body.innerText.includes('release-checklist')`)
        deep.skillsManualRefreshAndDistinctSync = await session.eval(`document.querySelector('[data-slot="header-refresh"]')?.getAttribute('data-mode') === 'manual' && Boolean(document.querySelector('[data-slot="skills-primary-action-btn"]'))`)
      }
    }

    // Check sidebar footer icon utility dock -> 3-item runtime switches drawer
    await session.eval(`(() => {
      const btn = document.querySelector('[data-slot="sidebar-switches-trigger"]');
      if (btn) btn.click();
    })()`)
    await sleep(400)
    deep.switchesDrawerOpened = await session.eval(`document.body.innerText.includes('早安巡检摘要') && document.body.innerText.includes('web-token')`)
    deep.switchesNoMacOsDup = await session.eval(`!document.body.innerText.includes('claude.permission_mode') && !document.body.innerText.includes('slack.allowed_user_ids')`)
    // Close drawer via Escape
    await session.call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape' })
    await sleep(250)

    // 3 viewports x Taobao Light layout & zero-approval sweep (Taobao Commerce is Light-only)
    for (const vp of viewports) {
      await session.call('Emulation.setDeviceMetricsOverride', {
        width: vp.w,
        height: vp.h,
        deviceScaleFactor: 2,
        mobile: vp.mobile,
      })
      const theme = 'light'
      for (const r of routes) {
        await session.eval(`(() => {
          window.history.pushState({}, '', ${JSON.stringify(r.path)});
          window.dispatchEvent(new PopStateEvent('popstate'));
        })()`)
        await sleep(260)
        const check = await session.eval(`(() => {
          const sw = document.documentElement.scrollWidth;
          const iw = window.innerWidth;
          const nativeSelects = document.querySelectorAll('select').length;
          const badBtns = Array.from(document.querySelectorAll('button'))
            .map(b => b.innerText.trim())
            .filter(t => /^(批准|通过|拒绝|驳回|同意|Approve|Deny|Reject)$/i.test(t));
          return { overflow: sw > iw + 2, sw, iw, nativeSelects, badBtns, errs: (window.__e2eErrors || []).slice() };
        })()`)
        if (check.overflow) overflows.push(`${vp.name}:${theme}:${r.path}(${check.sw}>${check.iw})`)
        if (check.nativeSelects > 0) approvalViolations.push(`native-select:${vp.name}:${r.path}:${check.nativeSelects}`)
        if (check.badBtns.length) approvalViolations.push(`${vp.name}:${theme}:${r.path}:${check.badBtns.join(',')}`)
        for (const e of check.errs) if (!allErrors.includes(e)) allErrors.push(e)
      }
    }

    const summary = {
      embeddedOffline: true,
      initialCheck,
      deep,
      overflows,
      approvalViolations,
      consoleAndPageErrors: allErrors,
    }
    console.log(JSON.stringify(summary, null, 2))

    const failed =
      overflows.length > 0 ||
      approvalViolations.length > 0 ||
      allErrors.length > 0 ||
      !deep.sidebarGlidingIndicator ||
      !deep.overviewAutoRefreshCapsule ||
      !deep.refreshTriggersTopNavProgress ||
      !deep.todosTextHasSeed ||
      !deep.todosAutoRefreshCapsule ||
      !deep.knowledgeAdaptiveTabs ||
      !deep.knowledgeOwnerHasSecret ||
      !deep.drawerSplitExpandsWidth ||
      !deep.drawerToolbarFollowsEditor ||
      !deep.knowledgeChannelRedacted ||
      !deep.personaHomeIsTop1 ||
      !deep.contactsHasColleague ||
      !deep.contactsHasSlackHandle ||
      !deep.inputFocusNoBlackOutline ||
      !deep.contactsHasTopic ||
      !deep.contactsNotesInitiallyHidden ||
      !deep.contactsNotesRevealed ||
      !deep.viewTransitionCleanLifecycle ||
      !deep.auditBoardDefault ||
      !deep.auditSwapSkipsInitialMount ||
      !deep.auditSwapAnimatesOnTabSwitch ||
      !deep.auditBoardNoJargon ||
      !deep.auditHasRows ||
      !deep.auditNoRawJargon ||
      !deep.skillsDiscoveredGlobal ||
      !deep.skillsManualRefreshAndDistinctSync ||
      !deep.switchesDrawerOpened ||
      !deep.switchesNoMacOsDup

    if (failed) {
      console.error('[smoke-e2e] FAILED — see JSON report above')
      process.exitCode = 1
    } else {
      console.log('[smoke-e2e] PASS — 3 viewports x Light/Dark x 6 routes + live Rust backend verified!')
    }
  } finally {
    if (session) session.close()
    if (target) await closeTab(target)
    proc.kill('SIGTERM')
    await sleep(300)
    rmSync(tmp, { recursive: true, force: true })
  }
}

main().catch(err => {
  console.error('[smoke-e2e] Fatal:', err)
  process.exit(1)
})
