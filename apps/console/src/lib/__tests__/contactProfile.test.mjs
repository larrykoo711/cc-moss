import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { demoApi } from '../demo-fallback.ts'

const here = dirname(fileURLToPath(import.meta.url))
const contactsPagePath = resolve(here, '../../pages/Contacts/ContactsPage.tsx')
const drawerPath = resolve(here, '../../pages/Contacts/ContactProfileDrawer.tsx')
const mbtiCatalogPath = resolve(here, '../../pages/Contacts/mbtiCatalog.tsx')

const EXPECTED_MBTI_CODES = [
  'INTJ',
  'INTP',
  'ENTJ',
  'ENTP',
  'INFJ',
  'INFP',
  'ENFJ',
  'ENFP',
  'ISTJ',
  'ISFJ',
  'ESTJ',
  'ESFJ',
  'ISTP',
  'ISFP',
  'ESTP',
  'ESFP',
]

test('demoApi.getContacts includes presence, required tags, live local_time, MBTI, and missing_required_tags', () => {
  const res = demoApi.getContacts()
  assert.ok(res.colleagues.length >= 6)

  const owner = res.colleagues.find((c) => c.uid === 'U001')
  assert.ok(owner)
  assert.equal(owner.presence, 'active')
  assert.equal(owner.language, 'zh')
  assert.equal(owner.timezone, 'Asia/Shanghai')
  assert.equal(owner.tz_offset_secs, 8 * 3600)
  assert.equal(owner.local_time?.offset_label, 'UTC+8')
  assert.equal(owner.mbti, 'INTJ-A')
  assert.equal(owner.mbti_confidence, 'confirmed')
  assert.deepEqual(owner.missing_required_tags, [])

  const qa = res.colleagues.find((c) => c.uid === 'U006')
  assert.ok(qa)
  assert.deepEqual(qa.missing_required_tags, ['timezone'])

  const incomplete = res.colleagues.find((c) => c.uid === 'U007')
  assert.ok(incomplete)
  assert.deepEqual(incomplete.missing_required_tags, ['language', 'timezone'])
})

test('demoApi.updateContactProfile persists language, timezone, MBTI, tags, and clears MBTI cleanly', () => {
  const saved = demoApi.updateContactProfile('U007', {
    language: '日本語',
    timezone: 'Asia/Tokyo',
    mbti: 'infj-a',
    mbti_notes: '沟通清晰、重视边界条件',
    tags: ['开发', 'frontend', '开发'],
    role: '高级前端工程师',
  })
  assert.equal(saved.ok, true)
  assert.equal(saved.contact.language, 'ja')
  assert.equal(saved.contact.timezone, 'Asia/Tokyo')
  assert.equal(saved.contact.tz_offset_secs, 9 * 3600)
  assert.equal(saved.contact.local_time?.offset_label, 'UTC+9')
  assert.equal(saved.contact.mbti, 'INFJ-A')
  assert.equal(saved.contact.mbti_confidence, 'confirmed')
  assert.equal(saved.contact.mbti_notes, '沟通清晰、重视边界条件')
  assert.deepEqual(saved.contact.tags, ['开发', 'frontend'])
  assert.equal(saved.contact.role, '高级前端工程师')
  assert.deepEqual(saved.contact.missing_required_tags, [])

  const inferred = demoApi.updateContactProfile('U007', {
    mbti: 'ENFP-T',
    mbti_confidence: 'medium',
  })
  assert.equal(inferred.contact.mbti, 'ENFP-T')
  assert.equal(inferred.contact.mbti_confidence, 'medium')

  assert.throws(
    () => demoApi.updateContactProfile('U007', { mbti: 'INVALID' }),
    /无效的 MBTI 类型/,
  )

  const cleared = demoApi.updateContactProfile('U007', { mbti: null })
  assert.equal(cleared.contact.mbti, null)
  assert.equal(cleared.contact.mbti_confidence, null)
  assert.equal(cleared.contact.mbti_notes, null)
  assert.equal(cleared.contact.language, 'ja')
  assert.equal(cleared.contact.timezone, 'Asia/Tokyo')
  assert.deepEqual(cleared.contact.tags, ['开发', 'frontend'])
})

test('mbtiCatalog defines all 16 MBTI types with unique RemixIcons, archetype labels, and individual colors', () => {
  const catalogSrc = readFileSync(mbtiCatalogPath, 'utf8')

  const entryRe =
    /code:\s*'([A-Z]{4})'[\s\S]*?archetype:\s*'([^']+)'[\s\S]*?trait:\s*'([^']+)'[\s\S]*?iconName:\s*'([^']+)'[\s\S]*?solidIconClass:\s*'([^']+)'/g

  const entries = new Map()
  for (const match of catalogSrc.matchAll(entryRe)) {
    const [, code, archetype, trait, iconName, solidIconClass] = match
    entries.set(code, { archetype, trait, iconName, solidIconClass })
  }

  assert.equal(entries.size, 16, 'mbtiCatalog must declare all 16 MBTI entries')
  for (const code of EXPECTED_MBTI_CODES) {
    assert.ok(entries.has(code), `mbtiCatalog missing ${code}`)
    const entry = entries.get(code)
    assert.ok(entry.archetype.length >= 2, `${code} must define an archetype label`)
    assert.ok(entry.trait.length >= 4, `${code} must define a trait phrase`)
    assert.ok(entry.iconName.startsWith('Ri'), `${code} icon must come from @remixicon/react`)
    assert.ok(entry.solidIconClass.includes('bg-'), `${code} must define color styling`)
  }

  const uniqueIcons = new Set([...entries.values()].map((e) => e.iconName))
  assert.equal(uniqueIcons.size, 16, 'all 16 MBTI types must have distinct RemixIcons')

  const uniqueColors = new Set([...entries.values()].map((e) => e.solidIconClass))
  assert.equal(uniqueColors.size, 16, 'all 16 MBTI types must have distinct individual color styles')
})

test('ContactProfileDrawer and ContactsPage use floating Radix Popovers, larry-ui tokens, and freeze guard', () => {
  const catalogSrc = readFileSync(mbtiCatalogPath, 'utf8')
  const drawerSrc = readFileSync(drawerPath, 'utf8')
  const pageSrc = readFileSync(contactsPagePath, 'utf8')

  assert.ok(drawerSrc.includes('DetailSheet'), 'drawer must use LarryUI DetailSheet')
  assert.ok(drawerSrc.includes('useNetworkFreeze'), 'drawer must respect useNetworkFreeze')
  assert.ok(drawerSrc.includes('isNetworkFrozenError'), 'drawer must guard NetworkFrozenError')
  assert.ok(drawerSrc.includes('useComposingKeyGuard'), 'drawer must guard CJK IME Enter keys')
  assert.ok(drawerSrc.includes('overscroll-contain'), 'drawer scrollable picker must contain overscroll')
  assert.ok(drawerSrc.includes('contact-profile-saved'), 'drawer must emit deduped success toast')
  assert.ok(drawerSrc.includes('agent:chief'), 'drawer must include agent quick tags')
  assert.ok(drawerSrc.includes('timezone-live-preview'), 'drawer must show live local time preview')
  assert.ok(drawerSrc.includes('mbti-confidence-btn'), 'drawer must expose 3-step MBTI confidence control')
  assert.ok(drawerSrc.includes('mbti-grid-picker'), 'drawer must render floating 16-MBTI grid popover')
  assert.ok(
    drawerSrc.includes('e.metaKey || e.ctrlKey'),
    'drawer must support Cmd+S / Ctrl+S keyboard save',
  )

  // Floating Radix Popover contracts (zero inline accordion dropdowns)
  assert.ok(drawerSrc.includes('PopoverPrimitive.Root'), 'drawer must use Radix Popover.Root')
  assert.ok(drawerSrc.includes('PopoverPrimitive.Portal'), 'drawer must portal popovers')
  assert.ok(drawerSrc.includes('PopoverPrimitive.Content'), 'drawer must render Popover.Content')
  assert.ok(
    drawerSrc.includes('console-popover-surface'),
    'drawer popovers must declare console-popover-surface',
  )
  assert.ok(
    drawerSrc.includes('NON_INPUT_POPOVER_FOCUS_PROPS'),
    'non-input MBTI popover must spread NON_INPUT_POPOVER_FOCUS_PROPS',
  )
  assert.ok(drawerSrc.includes('sideOffset={6}'), 'drawer popovers must use sideOffset={6}')
  assert.ok(
    drawerSrc.includes('collisionPadding={12}'),
    'drawer popovers must use collisionPadding={12}',
  )
  assert.ok(
    !drawerSrc.includes('{tzPickerOpen &&') &&
      !drawerSrc.includes('{mbtiPickerOpen &&') &&
      !drawerSrc.includes('{customLangOpen &&') &&
      !drawerSrc.includes('{addingTag &&'),
    'drawer must not render inline expanding accordion panels',
  )

  // ContactsPage integration with mbtiCatalog + icon cues + clickable colleague card
  assert.ok(pageSrc.includes('./mbtiCatalog'), 'contacts page must import getMbtiMeta from mbtiCatalog')
  assert.ok(pageSrc.includes('getMbtiMeta'), 'contacts card must resolve per-type MBTI metadata')
  assert.ok(pageSrc.includes('RiTranslate2'), 'contacts card must render language icon')
  assert.ok(pageSrc.includes('RiArrowRightSLine'), 'contacts card footer must render detail chevron cue')
  assert.ok(pageSrc.includes('colleague-presence-dot'), 'contacts card must render presence dot')
  assert.ok(pageSrc.includes('待补语言'), 'contacts card must show missing language prompt')
  assert.ok(pageSrc.includes('待补时区'), 'contacts card must show missing timezone prompt')
  assert.ok(pageSrc.includes('colleague-mbti-pill'), 'contacts card must render MBTI badge')
  assert.ok(pageSrc.includes('ContactProfileDrawer'), 'contacts page must mount ContactProfileDrawer')
  assert.ok(pageSrc.includes('overscroll-contain'), 'contacts modal scroller must contain overscroll')

  // Full clickable colleague card affordance without hover tag overlap or nested metadata buttons
  assert.ok(
    !pageSrc.includes('colleague-edit-profile-btn'),
    'contacts card must remove overlapping hover tag edit button',
  )
  assert.ok(
    !pageSrc.includes('RiPriceTag3Line'),
    'contacts page must remove unused RiPriceTag3Line import',
  )
  assert.ok(
    pageSrc.includes('role="button"') &&
      pageSrc.includes('tabIndex={0}') &&
      pageSrc.includes('data-slot="colleague-card"'),
    'entire colleague card must be keyboard- and pointer-accessible as a button',
  )
  assert.ok(
    pageSrc.includes('isComposingKey(e)') &&
      pageSrc.includes('e.target !== e.currentTarget') &&
      pageSrc.includes("e.key === 'Enter' || e.key === ' '"),
    'clickable colleague card must guard IME composition and inner button key events',
  )
  assert.ok(
    (pageSrc.match(/e\.stopPropagation\(\)/g) ?? []).length >= 4,
    'distinct inner card actions (handle, follow, copy-id, private notes) must call e.stopPropagation()',
  )
  assert.ok(
    pageSrc.includes('data-slot="colleague-profile-cue"') && pageSrc.includes('编辑画像'),
    'colleague card footer must display clear profile drawer affordance cue',
  )
  assert.ok(
    pageSrc.includes('data-slot="colleague-role-summary"') &&
      pageSrc.includes('line-clamp-2') &&
      pageSrc.includes('grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3'),
    'colleague card must give role/summary a dedicated full-width multi-line row inside a spacious 3-column grid',
  )
  assert.ok(
    !pageSrc.includes('type="button"\n                      data-slot="colleague-localtime-pill"') &&
      !pageSrc.includes('type="button"\n                      data-slot="colleague-language-pill"') &&
      !pageSrc.includes('type="button"\n                        data-slot="colleague-mbti-pill"') &&
      !pageSrc.includes('type="button"\n                      data-slot="colleague-custom-tag"'),
    'passive metadata pills must be non-interactive spans inside the clickable card',
  )

  // Concise private notes copy with zero redundant disclaimers or DOM jargon
  assert.ok(
    pageSrc.includes('content="拆封私密备注"'),
    'private notes button tooltip must be concise 拆封私密备注',
  )
  assert.ok(
    drawerSrc.includes('已封存 · 拆封可见'),
    'private notes drawer row caption must be concise 已封存 · 拆封可见',
  )
  assert.ok(
    drawerSrc.includes('这是我从对话里猜的，点「确认」锁定'),
    'inferred MBTI notice must use calm first-person wording',
  )
  assert.ok(
    !pageSrc.includes('默认加密隐藏') &&
      !pageSrc.includes('查看会留痕') &&
      !pageSrc.includes('安全留痕') &&
      !pageSrc.includes('不入 DOM'),
    'contacts page must not expose redundant privacy disclaimers or DOM jargon',
  )
  assert.ok(
    !drawerSrc.includes('查看会留痕') &&
      !drawerSrc.includes('默认不入 DOM') &&
      !drawerSrc.includes('Moss 根据对话推测') &&
      !drawerSrc.includes('供 Moss 持续校准'),
    'contact drawer must remove verbose disclaimers and third-person Moss copy',
  )

  for (const [name, src] of [
    ['mbtiCatalog.tsx', catalogSrc],
    ['ContactProfileDrawer.tsx', drawerSrc],
    ['ContactsPage.tsx', pageSrc],
  ]) {
    assert.ok(!/#[0-9a-fA-F]{3,8}\b/.test(src), `${name} must not contain hardcoded hex colors`)
    assert.ok(!/\btransition-all\b/.test(src), `${name} must not use transition-all`)
    assert.ok(!/<select(?:\s|>|$)/.test(src), `${name} must not use native <select>`)
    assert.ok(
      !/\bdisabled:pointer-events-none\b/.test(src),
      `${name} must not use disabled:pointer-events-none`,
    )
    assert.ok(
      !/from\s+['"](?:motion\/react|framer-motion|lucide-react)['"]/.test(src),
      `${name} must not import banned motion/react or lucide-react packages`,
    )
    assert.ok(
      !/<[a-z][a-z0-9-]*[^>]*\stitle\s*=(?!=)/.test(src),
      `${name} must not use native title= attributes (use MossTooltip + aria-label)`,
    )
  }
})
