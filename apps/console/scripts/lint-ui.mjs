#!/usr/bin/env node
/**
 * Static 4-in-1 UI Gate for apps/console/ (larry-ui Single-Engine & Warm Moss Studio).
 *
 * Checks:
 *   1. Zero `transition-all` in CSS or TS/TSX
 *   2. Zero blacklisted packages in package.json or src/ imports
 *   3. Zero native `title=` attributes on `<button` or `<a` elements
 *   4. Zero hardcoded `hover:bg-black` / `hover:text-[#` / `hover:bg-[#`
 *   5. Zero Web approval button literals (`>批准<`, `>驳回<`, `>Approve<`, `>Deny<`)
 *   6. Zero inline arrow function `content={` on Recharts `<Tooltip`
 *   7. Zero `disabled:pointer-events-none` (disabled buttons must show not-allowed cursor)
 *   8. Zero native `<select>` elements (use LarryUI Radix `SelectMenu` / `FacetedFilter`)
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, extname, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const srcDir = join(rootDir, 'src')
const pkgPath = join(rootDir, 'package.json')

const BLACKLISTED_DEPS = [
  'framer-motion',
  'motion',
  'lucide-react',
  'monaco-editor',
  'photoswipe',
  '@radix-ui/react-',
  'react-aria-components',
]

const violations = []
let scannedFiles = 0

function walk(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === 'node_modules' || entry.name === 'dist') continue
    const full = join(dir, entry.name)
    if (entry.isDirectory()) {
      walk(full, out)
    } else if (['.ts', '.tsx', '.css'].includes(extname(entry.name))) {
      out.push(full)
    }
  }
  return out
}

function lineNumberAt(text, index) {
  let line = 1
  for (let i = 0; i < index; i++) {
    if (text.charCodeAt(i) === 10) line++
  }
  return line
}

/**
 * Extracts JSX opening tags matching `tagNames` while tracking brace/quote depth
 * so `=>` inside `onClick={() => ...}` never prematurely terminates the tag scan.
 */
function findJsxOpeningTags(text, tagNames) {
  const results = []
  const re = new RegExp(`<(${tagNames.join('|')})(?=[\\s/>])`, 'g')
  for (const match of text.matchAll(re)) {
    const start = match.index ?? 0
    const tag = match[1]
    let i = start + match[0].length
    let braceDepth = 0
    let quote = null

    while (i < text.length) {
      const ch = text[i]
      if (quote) {
        if (ch === '\\') {
          i += 2
          continue
        }
        if (ch === quote) quote = null
      } else {
        if (ch === '"' || ch === "'" || ch === '`') {
          quote = ch
        } else if (ch === '{') {
          braceDepth++
        } else if (ch === '}') {
          braceDepth = Math.max(0, braceDepth - 1)
        } else if (ch === '>' && braceDepth === 0) {
          results.push({
            tag,
            start,
            attrs: text.slice(start + match[0].length, i),
          })
          break
        }
      }
      i++
    }
  }
  return results
}

// 1. Check package.json dependencies
const pkg = JSON.parse(readFileSync(pkgPath, 'utf8'))
const allDeps = {
  ...(pkg.dependencies ?? {}),
  ...(pkg.devDependencies ?? {}),
  ...(pkg.peerDependencies ?? {}),
}
for (const depName of Object.keys(allDeps)) {
  if (
    BLACKLISTED_DEPS.some((bad) =>
      bad.endsWith('-') ? depName.startsWith(bad) : depName === bad,
    )
  ) {
    violations.push(`package.json: blacklisted dependency "${depName}"`)
  }
}

// 2. Scan src/ files
for (const filePath of walk(srcDir)) {
  if (!statSync(filePath).isFile()) continue
  scannedFiles++
  const rel = relative(rootDir, filePath).replaceAll('\\', '/')
  const text = readFileSync(filePath, 'utf8')
  const lines = text.split('\n')

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    const trimmed = line.trim()
    const isComment =
      trimmed.startsWith('//') ||
      trimmed.startsWith('/*') ||
      trimmed.startsWith('*') ||
      trimmed.startsWith('{/*')

    if (!isComment) {
      // Rule 1: zero transition-all
      if (/\btransition-all\b/.test(line)) {
        violations.push(`${rel}:${i + 1}: forbidden "transition-all"`)
      }

      // Rule 4: zero hardcoded hover colors
      if (/hover:(?:bg-black|text-\[#|bg-\[#)/.test(line)) {
        violations.push(`${rel}:${i + 1}: forbidden hardcoded hover color (${trimmed})`)
      }

      // Rule 5: zero Web approval button literals
      if (/>\s*(?:批准|驳回|Approve|Deny)\s*</.test(line)) {
        violations.push(`${rel}:${i + 1}: forbidden Web approval button literal (${trimmed})`)
      }

      // Rule 7: zero disabled:pointer-events-none
      if (/\bdisabled:pointer-events-none\b/.test(line)) {
        violations.push(
          `${rel}:${i + 1}: forbidden "disabled:pointer-events-none" (use disabled:cursor-not-allowed)`,
        )
      }

      // Rule 2 (imports): zero blacklisted imports
      for (const bad of BLACKLISTED_DEPS) {
        const importRe = new RegExp(`from\\s+['"]${bad.replace('/', '\\/')}`)
        if (importRe.test(line)) {
          violations.push(`${rel}:${i + 1}: blacklisted package import "${bad}"`)
        }
      }

      // Rule 8: zero native <select> elements (use Radix SelectMenu / FacetedFilter)
      if (/<select(?:\s|>|$)/.test(line)) {
        violations.push(
          `${rel}:${i + 1}: forbidden native <select> element (use LarryUI SelectMenu or FacetedFilter)`,
        )
      }
    }
  }

  if (filePath.endsWith('.tsx')) {
    // Rule 3: zero native title= on <button or <a elements (ignore JS comparisons like `title === ...`)
    for (const found of findJsxOpeningTags(text, ['button', 'a'])) {
      if (/(?:^|\s)title\s*=(?!=)/.test(found.attrs)) {
        const lineNo = lineNumberAt(text, found.start)
        violations.push(
          `${rel}:${lineNo}: native "title=" attribute on <${found.tag}> (use aria-label instead)`,
        )
      }
    }

    // Rule 6: zero inline arrow function content={ on Recharts <Tooltip
    for (const found of findJsxOpeningTags(text, ['Tooltip'])) {
      if (/content=\{\s*(?:\([^)]*\)|[a-zA-Z_$][\w$]*)\s*=>/.test(found.attrs)) {
        const lineNo = lineNumberAt(text, found.start)
        violations.push(
          `${rel}:${lineNo}: inline arrow function in Recharts <Tooltip content={...}> (hoist to module-level component)`,
        )
      }
    }
  }
}

if (violations.length > 0) {
  console.error(`\n[lint-ui] FAILED with ${violations.length} violation(s):\n`)
  for (const v of violations) {
    console.error(`  - ${v}`)
  }
  console.error('')
  process.exit(1)
}

console.log(`[lint-ui] OK — ${scannedFiles} source files + package.json passed all 8 UI gates.`)
