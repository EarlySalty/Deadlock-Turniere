import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { URL, fileURLToPath } from 'node:url'
import test from 'node:test'

const src = fileURLToPath(new URL('../src/', import.meta.url))

const tsxDateien = (ordner) =>
  readdirSync(ordner, { withFileTypes: true }).flatMap((eintrag) => {
    const pfad = join(ordner, eintrag.name)
    if (eintrag.isDirectory()) return tsxDateien(pfad)
    return eintrag.name.endsWith('.tsx') ? [pfad] : []
  })

const ueberschrift = /<h[1-4]\b[^>]*?className=(\{`[^`]*`\}|"[^"]*"|\{[^}]*\})/gs
const display = /className=("[^"]*font-display[^"]*"|\{`[^`]*font-display[^`]*`\})/gs

test('Überschriften setzen keine tracking-Utility, die die globale Überschriftenregel überdeckt', () => {
  const index = readFileSync(join(src, 'index.css'), 'utf8')
  assert.match(index, /h1, h2, h3, h4, \.font-display \{[^}]*letter-spacing: var\(--tracking-snug\)/)
  const funde = tsxDateien(src).flatMap((datei) => {
    const code = readFileSync(datei, 'utf8')
    return [...code.matchAll(ueberschrift), ...code.matchAll(display)]
      .filter((treffer) => /\btracking-/.test(treffer[1]))
      .map((treffer) => `${datei.slice(src.length)}: ${treffer[1].slice(0, 80)}`)
  })
  assert.deepEqual(funde, [])
})
