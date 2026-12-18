import assert from 'node:assert/strict'
import test from 'node:test'
import {
  appendDownloadQuery,
  buildDemoPreview,
  buildSpaceDriveModel,
  buildSpaceSpotlightMedia,
  inferDeliverableMime,
  inferDriveCategory,
  resolveInitialSpaceFolderId,
  resolveSpaceTopSection,
  serializeSpaceFolderParam,
  SPACE_GALLERY_FOLDER_ID,
  SPACE_INBOX_FOLDER_ID,
} from './spaceAdapter.ts'

test('inferDriveCategory classifies images, documents, code, videos, archives, and fallback', () => {
  assert.equal(inferDriveCategory('weekly-p95.png', 'image'), 'image')
  assert.equal(inferDriveCategory('pr-284-audit.html', 'html'), 'document')
  assert.equal(inferDriveCategory('scope-report.md', 'md'), 'document')
  assert.equal(inferDriveCategory('gateway-trace.log', 'text/plain'), 'code')
  assert.equal(inferDriveCategory('schema.json', 'application/json'), 'code')
  assert.equal(inferDriveCategory('demo.mp4', 'video/mp4'), 'video')
  assert.equal(inferDriveCategory('bundle.tar.gz', 'application/gzip'), 'archive')
  assert.equal(inferDriveCategory('unknown.bin', 'application/octet-stream'), 'other')
})

test('inferDeliverableMime maps deliverable kinds and extensions deterministically', () => {
  assert.equal(inferDeliverableMime('report.html', 'html'), 'text/html')
  assert.equal(inferDeliverableMime('notes.md', 'md'), 'text/markdown')
  assert.equal(inferDeliverableMime('chart.webp', 'image'), 'image/webp')
  assert.equal(inferDeliverableMime('sheet.csv', 'file'), 'text/csv')
  assert.equal(inferDeliverableMime('clip.mp4', 'video'), 'video/mp4')
  assert.equal(inferDeliverableMime('briefing.mp3', 'file'), 'audio/mpeg')
})

test('folder URL param helpers round-trip gallery, inbox, nested folders, and root', () => {
  assert.equal(resolveInitialSpaceFolderId(null), null)
  assert.equal(resolveInitialSpaceFolderId('gallery'), SPACE_GALLERY_FOLDER_ID)
  assert.equal(resolveInitialSpaceFolderId('inbox'), SPACE_INBOX_FOLDER_ID)
  assert.equal(resolveInitialSpaceFolderId('dir:inbox:20261207'), 'dir:inbox:20261207')
  assert.equal(resolveInitialSpaceFolderId('unknown'), null)

  assert.equal(serializeSpaceFolderParam(null), null)
  assert.equal(serializeSpaceFolderParam(SPACE_GALLERY_FOLDER_ID), 'gallery')
  assert.equal(serializeSpaceFolderParam(SPACE_INBOX_FOLDER_ID), 'inbox')
  assert.equal(serializeSpaceFolderParam('dir:inbox:20261207'), 'dir:inbox:20261207')

  assert.equal(resolveSpaceTopSection(null), 'all')
  assert.equal(resolveSpaceTopSection(SPACE_GALLERY_FOLDER_ID), 'gallery')
  assert.equal(resolveSpaceTopSection(SPACE_INBOX_FOLDER_ID), 'inbox')
  assert.equal(resolveSpaceTopSection('dir:inbox:20261207/sub'), 'inbox')
})

test('appendDownloadQuery safely appends download=1 without duplicating', () => {
  assert.equal(
    appendDownloadQuery('/api/v1/files/media?scope=inbox&path=a.png'),
    '/api/v1/files/media?scope=inbox&path=a.png&download=1',
  )
  assert.equal(
    appendDownloadQuery('/api/v1/files/media?scope=outbox&path=a.png&download=1'),
    '/api/v1/files/media?scope=outbox&path=a.png&download=1',
  )
})

test('buildSpaceDriveModel constructs virtual root, flat gallery, nested inbox tree, and quota', () => {
  const model = buildSpaceDriveModel({
    botName: 'Moss',
    deliverables: [
      {
        id: 'del-1',
        filename: 'pr-284-audit.html',
        rel_path: '20261207/pr-284-audit.html',
        kind: 'html',
        channel: 'Owner DM',
        summary: 'Security audit pass',
        size_bytes: 48_200,
        created_at: '2026-12-07T08:58:00Z',
        preview_url: '/api/v1/files/media?scope=outbox&path=20261207/pr-284-audit.html',
        download_url: '/api/v1/files/media?scope=outbox&path=20261207/pr-284-audit.html&download=1',
      },
      {
        id: 'del-2',
        filename: 'weekly-p95.png',
        rel_path: '20261207/weekly-p95.png',
        kind: 'image',
        channel: '#eng-release',
        summary: 'Latency chart',
        size_bytes: 186_400,
        created_at: '2026-12-07T03:40:00Z',
        preview_url: '/api/v1/files/media?scope=outbox&path=20261207/weekly-p95.png',
        download_url: '/api/v1/files/media?scope=outbox&path=20261207/weekly-p95.png&download=1',
        width: 1440,
        height: 900,
      },
    ],
    inbox: {
      used_bytes: 1_000_000,
      quota_bytes: 10_000_000,
      items: [
        {
          id: 'in-1',
          filename: 'gateway-trace.log',
          rel_path: '20261207/logs/gateway-trace.log',
          mime: 'text/plain',
          size_bytes: 245_000,
          received_at: '2026-12-07T08:12:00Z',
          scope: 'channel:#eng-release',
          preview_url: '/api/v1/files/media?scope=inbox&path=20261207/logs/gateway-trace.log',
        },
        {
          id: 'in-2',
          filename: 'root-note.md',
          rel_path: 'root-note.md',
          mime: 'text/markdown',
          size_bytes: 12_000,
          received_at: '2026-12-07T09:00:00Z',
          scope: 'owner',
          preview_url: '/api/v1/files/media?scope=inbox&path=root-note.md',
        },
      ],
    },
    previewCache: {
      'del:del-1': { html: '<h1>OK</h1>' },
    },
  })

  const rootFolders = model.entries.filter((e) => e.parentId === null)
  assert.deepEqual(
    rootFolders.map((e) => e.id),
    [SPACE_GALLERY_FOLDER_ID, SPACE_INBOX_FOLDER_ID],
  )
  assert.equal(rootFolders[0]?.itemCount, 2)
  assert.equal(rootFolders[1]?.itemCount, 2) // 20261207 dir + root-note.md

  // Gallery files sit directly under root:gallery
  const galleryFiles = model.entries.filter((e) => e.parentId === SPACE_GALLERY_FOLDER_ID)
  assert.equal(galleryFiles.length, 2)
  assert.equal(galleryFiles[0]?.html, '<h1>OK</h1>')
  assert.equal(galleryFiles[1]?.dimensions, '1440 × 900')

  // Nested inbox folders preserved
  const dateFolder = model.entries.find((e) => e.id === 'dir:inbox:20261207')
  const logsFolder = model.entries.find((e) => e.id === 'dir:inbox:20261207/logs')
  const logFile = model.entries.find((e) => e.id === 'in:in-1')
  assert.equal(dateFolder?.parentId, SPACE_INBOX_FOLDER_ID)
  assert.equal(dateFolder?.scope, 'isolated')
  assert.equal(logsFolder?.parentId, 'dir:inbox:20261207')
  assert.equal(logFile?.parentId, 'dir:inbox:20261207/logs')
  assert.equal(logFile?.scope, 'isolated')
  assert.equal(logFile?.owner, '#eng-release')

  // Download URL normalized for inbox files
  assert.equal(
    model.metaById['in:in-1']?.downloadUrl,
    '/api/v1/files/media?scope=inbox&path=20261207/logs/gateway-trace.log&download=1',
  )

  // Demo preview builder produces HTML & text previews
  const htmlDemo = buildDemoPreview(model.metaById['del:del-1'])
  assert.ok(htmlDemo?.html?.includes('pr-284-audit.html'))
  const logDemo = buildDemoPreview(model.metaById['in:in-1'])
  assert.ok(logDemo?.excerpt?.includes('media-inbox/20261207/logs/gateway-trace.log'))

  // Quota totals & segments consistent
  assert.equal(model.quota.totalBytes, 10_000_000)
  assert.equal(model.quota.usedBytes, 1_000_000 + 48_200 + 186_400)
  const segSum = model.quota.segments.reduce((acc, s) => acc + s.bytes, 0)
  assert.equal(segSum, model.quota.usedBytes)
})

test('buildSpaceSpotlightMedia maps all browser-previewable file types for SpotlightPreviewPane', () => {
  assert.equal(
    buildSpaceSpotlightMedia({ id: 'f', parentId: null, kind: 'folder', name: '成品画廊', updatedAt: '12-08' }),
    undefined,
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'img',
      parentId: 'root:gallery',
      kind: 'file',
      name: 'iphone-duo.webp',
      category: 'image',
      mimeType: 'image/webp',
      src: '/api/deliverables/1/raw',
      updatedAt: '12-08',
    }),
    { kind: 'image', src: '/api/deliverables/1/raw', alt: 'iphone-duo.webp', mimeType: 'image/webp' },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'pdf',
      parentId: 'root:inbox',
      kind: 'file',
      name: 'invoice.pdf',
      category: 'document',
      mimeType: 'application/pdf',
      src: '/api/inbox/2/raw',
      updatedAt: '12-08',
    }),
    { kind: 'pdf', src: '/api/inbox/2/raw', alt: 'invoice.pdf', mimeType: 'application/pdf' },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'html',
      parentId: 'root:gallery',
      kind: 'file',
      name: 'dashboard.html',
      category: 'document',
      mimeType: 'text/html',
      src: '/api/deliverables/3/raw',
      updatedAt: '12-08',
    }),
    { kind: 'html', src: '/api/deliverables/3/raw', alt: 'dashboard.html', mimeType: 'text/html' },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'md',
      parentId: 'root:gallery',
      kind: 'file',
      name: 'rfc.md',
      category: 'document',
      mimeType: 'text/markdown',
      excerpt: '# RFC\nDetails',
      updatedAt: '12-08',
    }),
    { kind: 'markdown', content: '# RFC\nDetails', language: 'Markdown', alt: 'rfc.md', mimeType: 'text/markdown' },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'vid',
      parentId: 'root:inbox',
      kind: 'file',
      name: 'demo.mp4',
      category: 'video',
      mimeType: 'video/mp4',
      src: '/api/inbox/4/raw',
      updatedAt: '12-08',
    }),
    { kind: 'video', src: '/api/inbox/4/raw', poster: undefined, alt: 'demo.mp4', mimeType: 'video/mp4' },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'aud',
      parentId: 'root:inbox',
      kind: 'file',
      name: 'voice.mp3',
      category: 'other',
      mimeType: 'audio/mpeg',
      src: '/api/inbox/5/raw',
      updatedAt: '12-08',
    }),
    { kind: 'audio', src: '/api/inbox/5/raw', alt: 'voice.mp3', mimeType: 'audio/mpeg' },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'html-inline',
      parentId: 'root:gallery',
      kind: 'file',
      name: 'summary.html',
      category: 'document',
      mimeType: 'text/html',
      html: '<h1>Ready</h1>',
      updatedAt: '12-08',
    }),
    { kind: 'html', content: '<h1>Ready</h1>', alt: 'summary.html', mimeType: 'text/html' },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'code-log',
      parentId: 'root:inbox',
      kind: 'file',
      name: 'gateway-trace.log',
      category: 'code',
      mimeType: 'text/plain',
      excerpt: 'INFO upstream healthy',
      updatedAt: '12-08',
    }),
    {
      kind: 'code',
      content: 'INFO upstream healthy',
      language: 'LOG',
      alt: 'gateway-trace.log',
      mimeType: 'text/plain',
    },
  )
  assert.deepEqual(
    buildSpaceSpotlightMedia({
      id: 'thumb-fallback',
      parentId: 'root:inbox',
      kind: 'file',
      name: 'deck.key',
      category: 'document',
      thumbnailUrl: '/api/inbox/6/thumb.png',
      updatedAt: '12-08',
    }),
    { kind: 'image', src: '/api/inbox/6/thumb.png', alt: 'deck.key', mimeType: undefined },
  )
})
