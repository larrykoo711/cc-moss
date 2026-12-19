import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { demoApi } from '../demo-fallback.ts'
import {
  CODE_BLOCK_MAX_HIGHLIGHT_BYTES,
  normalizeCodeLanguage,
  parseMarkdownBlocks,
  parseMarkdownInline,
  shouldHighlightCode,
} from '../../larry-ui/console/code-block-model.ts'
import {
  formatCodeLanguageLabel,
  inferCodeLanguageFromFilename,
  isTooLargeForShiki,
  normalizeShikiLanguage,
  SHIKI_MAX_HIGHLIGHT_CHARS,
  tokenizeCode,
} from '../shiki.ts'

const here = dirname(fileURLToPath(import.meta.url))
const srcDir = resolve(here, '../..')
const readSrc = (rel) => readFileSync(resolve(srcDir, rel), 'utf8')

test('shiki language helpers normalize aliases, filenames, and size guardrails', () => {
  assert.equal(normalizeShikiLanguage('ts'), 'typescript')
  assert.equal(normalizeShikiLanguage('RS'), 'rust')
  assert.equal(normalizeShikiLanguage('yml'), 'yaml')
  assert.equal(normalizeShikiLanguage('zsh'), 'bash')
  assert.equal(normalizeShikiLanguage('mdx'), 'markdown')
  assert.equal(normalizeShikiLanguage('unknown-xyz'), null)

  assert.equal(inferCodeLanguageFromFilename('retry-backoff.rs'), 'rust')
  assert.equal(inferCodeLanguageFromFilename('Dockerfile'), 'dockerfile')
  assert.equal(inferCodeLanguageFromFilename('.env.production'), 'ini')
  assert.equal(formatCodeLanguageLabel('tsx'), 'TSX')
  assert.equal(formatCodeLanguageLabel(undefined, 'service-policy.json'), 'JSON')

  assert.equal(isTooLargeForShiki('const a = 1'), false)
  assert.equal(isTooLargeForShiki('a'.repeat(SHIKI_MAX_HIGHLIGHT_CHARS + 1)), true)
  assert.equal(isTooLargeForShiki('x\n'.repeat(3505)), true)
})

test('tokenizeCode highlights curated languages using pure-JS engine without WASM', async () => {
  const tsTokens = await tokenizeCode('export const count: number = 42', 'ts', 'light')
  assert.ok(tsTokens && tsTokens.length === 1)
  assert.ok(tsTokens[0].some((tok) => tok.content === 'export' && Boolean(tok.color)))

  const rsTokens = await tokenizeCode('pub fn retry(n: u32) -> bool { n > 0 }', 'rust', 'dark')
  assert.ok(rsTokens && rsTokens.length === 1)
  assert.ok(rsTokens[0].some((tok) => tok.content === 'pub' && Boolean(tok.color)))

  const unsupported = await tokenizeCode('hello', 'not-a-lang', 'light')
  assert.equal(unsupported, null)

  const oversized = await tokenizeCode('a'.repeat(SHIKI_MAX_HIGHLIGHT_CHARS + 10), 'ts', 'light')
  assert.equal(oversized, null)
})

test('demoApi Space fixtures expose rich preview types and multi-chunk UTF-8 pagination', () => {
  const deliverables = demoApi.getDeliverables().items
  const inbox = demoApi.getInbox().items

  assert.ok(deliverables.some((item) => item.filename.endsWith('.md')))
  assert.ok(deliverables.some((item) => item.filename.endsWith('.rs')))
  assert.ok(deliverables.some((item) => item.filename.endsWith('.html')))
  assert.ok(deliverables.some((item) => item.filename.endsWith('.pdf')))
  assert.ok(deliverables.some((item) => item.filename.endsWith('.png')))
  assert.ok(inbox.some((item) => item.filename.endsWith('.ts')))
  assert.ok(inbox.some((item) => item.filename.endsWith('.json')))
  assert.ok(inbox.some((item) => item.filename.endsWith('.log')))

  const mdChunk = demoApi.getFileTextChunk('outbox', '20261206/scope-report.md', {
    offset: 0,
    maxBytes: 65_536,
  })
  assert.equal(mdChunk.is_binary, false)
  assert.equal(mdChunk.has_more, false)
  assert.ok(mdChunk.content.includes('| 检查项 | 状态 | 说明 |'))
  assert.ok(mdChunk.content.includes('```typescript'))
  assert.ok(mdChunk.content.includes('```rust'))

  // Multi-chunk large log concatenates seamlessly across sequential offsets
  const logChunk1 = demoApi.getFileTextChunk('inbox', '20261207/gateway-trace.log', {
    offset: 0,
    maxBytes: 65_536,
  })
  assert.equal(logChunk1.is_binary, false)
  assert.equal(logChunk1.has_more, true)
  assert.ok(logChunk1.next_offset > 0 && logChunk1.next_offset < logChunk1.total_bytes)

  let combined = logChunk1.content
  let cursor = logChunk1.next_offset
  let chunkCount = 1
  let hasMore = logChunk1.has_more
  while (hasMore) {
    const next = demoApi.getFileTextChunk('inbox', '20261207/gateway-trace.log', {
      offset: cursor,
      maxBytes: 131_072,
    })
    assert.equal(next.offset, cursor)
    combined += next.content
    cursor = next.next_offset
    hasMore = next.has_more
    chunkCount += 1
    assert.ok(chunkCount <= 10, 'pagination must terminate cleanly')
  }
  assert.ok(chunkCount >= 2)
  assert.equal(cursor, logChunk1.total_bytes)
  assert.ok(combined.includes('trace_id=tr-1650'))

  const binaryChunk = demoApi.getFileTextChunk('outbox', '20261207/weekly-p95.png')
  assert.equal(binaryChunk.is_binary, true)
  assert.equal(binaryChunk.has_more, false)
})

test('Space preview implementation maintains strict CSP, zero WASM, and zero barrel import hygiene', () => {
  const shikiSrc = readSrc('lib/shiki.ts')
  const upstreamCodeBlockSrc = readSrc('larry-ui/console/code-block.tsx')
  const upstreamMarkdownSrc = readSrc('larry-ui/console/markdown-preview.tsx')
  const markdownSrc = readSrc('components/larry-ui/MarkdownView.tsx')
  const drawerSrc = readSrc('pages/Space/SpaceFileDrawer.tsx')
  const spacePageSrc = readSrc('pages/Space/SpacePage.tsx')

  for (const [name, src] of [
    ['lib/shiki.ts', shikiSrc],
    ['larry-ui/console/code-block.tsx', upstreamCodeBlockSrc],
  ]) {
    assert.doesNotMatch(src, /from\s+['"]shiki\/langs['"]/, `${name} must not barrel-import shiki/langs`)
    assert.doesNotMatch(src, /from\s+['"]shiki\/themes['"]/, `${name} must not barrel-import shiki/themes`)
    assert.doesNotMatch(
      src,
      /shiki\/(?:engine\/oniguruma|wasm|onig\.wasm)/,
      `${name} must never pull WASM/oniguruma`,
    )
    assert.match(src, /shiki\/engine\/javascript/, `${name} must use pure-JS Shiki regex engine`)
  }

  for (const [name, src] of [
    ['larry-ui/console/code-block.tsx', upstreamCodeBlockSrc],
    ['larry-ui/console/markdown-preview.tsx', upstreamMarkdownSrc],
    ['MarkdownView.tsx', markdownSrc],
    ['SpaceFileDrawer.tsx', drawerSrc],
    ['SpacePage.tsx', spacePageSrc],
  ]) {
    assert.doesNotMatch(
      src,
      /dangerouslySetInnerHTML\s*=/,
      `${name} must never use dangerouslySetInnerHTML`,
    )
  }

  assert.doesNotMatch(spacePageSrc, /\.slice\(0,\s*12\)/, 'SpacePage must not eagerly pre-fetch 12 files')

  // Verify upstream larry-ui v3.12.0 code-block-model helpers & XSS-safe GFM parser
  assert.equal(normalizeCodeLanguage('rs'), 'rust')
  assert.equal(normalizeCodeLanguage(undefined, 'Dockerfile.prod'), 'dockerfile')
  assert.equal(normalizeCodeLanguage('unknown-xyz'), 'text')
  assert.equal(shouldHighlightCode('const ok = true'), true)
  assert.equal(shouldHighlightCode('x'.repeat(CODE_BLOCK_MAX_HIGHLIGHT_BYTES + 1)), false)

  const blocks = parseMarkdownBlocks('# Title\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n- [x] Done')
  assert.deepEqual(
    blocks.map((b) => b.type),
    ['heading', 'table', 'task-list'],
  )
  const inlineTokens = parseMarkdownInline('[bad](javascript:alert(1)) and [ok](https://example.com)')
  assert.equal(
    inlineTokens.some((tok) => tok.type === 'link' && tok.href.startsWith('javascript:')),
    false,
    'javascript: links must degrade to plain text',
  )
  assert.equal(
    inlineTokens.some((tok) => tok.type === 'link' && tok.href === 'https://example.com'),
    true,
  )
})

test('RuntimeWatch demo fixture and WatchPage support autonomous auto_upgrade mode', () => {
  const watch = demoApi.getRuntimeWatch()
  assert.equal(watch.auto_upgrade, 'autonomous')
  const watchPageSrc = readSrc('pages/Watch/WatchPage.tsx')
  assert.match(watchPageSrc, /mode === 'autonomous'/)
  assert.match(watchPageSrc, /自主静默维护/)
})
