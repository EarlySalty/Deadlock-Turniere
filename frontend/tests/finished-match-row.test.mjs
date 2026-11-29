import assert from 'node:assert/strict'
import test from 'node:test'
import { mkdtempSync, rmSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { build } from 'esbuild'

const root = dirname(dirname(fileURLToPath(import.meta.url)))

async function loadRow() {
  const dir = mkdtempSync(join(tmpdir(), 'finished-row-'))
  const outfile = join(dir, 'bundle.cjs')
  await build({
    stdin: {
      contents: [
        "export { default as FinishedMatchRow } from './src/components/admin/FinishedMatchRow.tsx'",
        "export { createElement } from 'react'",
        "export { renderToStaticMarkup } from 'react-dom/server'",
      ].join('\n'),
      resolveDir: root,
      loader: 'tsx',
    },
    bundle: true,
    platform: 'node',
    format: 'cjs',
    jsx: 'automatic',
    alias: { '@': join(root, 'src') },
    outfile,
    logLevel: 'silent',
  })
  const mod = createRequire(import.meta.url)(outfile)
  rmSync(dir, { recursive: true, force: true })
  return mod
}

const { FinishedMatchRow, createElement, renderToStaticMarkup } = await loadRow()

const render = (props) =>
  renderToStaticMarkup(
    createElement(
      FinishedMatchRow,
      {
        title: 'Winner Bracket Finale',
        team1Name: 'Team 3',
        team2Name: 'Juicer',
        winnerSide: 1,
        score: null,
        statusText: 'Abgeschlossen',
        onToggle: () => {},
        ...props,
      },
      createElement('p', null, 'Detailinhalt'),
    ),
  )

test('Speicher-Rückmeldung bleibt sichtbar, wenn das Match zugeklappt ist', () => {
  const html = render({ expanded: false, notice: createElement('span', null, 'Ergebnis gespeichert.') })
  assert.match(html, /Ergebnis gespeichert\./)
  assert.doesNotMatch(html, /Detailinhalt/)
  assert.match(html, /Sieg: Team 3/)
})

test('Details erscheinen erst nach dem Aufklappen', () => {
  assert.doesNotMatch(render({ expanded: false }), /Detailinhalt/)
  assert.match(render({ expanded: true }), /Detailinhalt/)
})
