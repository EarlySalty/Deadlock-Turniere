import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { URL } from 'node:url'
import test from 'node:test'

const quelle = (pfad) => readFileSync(new URL(pfad, import.meta.url), 'utf8')

test('die Draft-Arena zeigt den Hero-Pool im Hauptlayout statt in einer Bottom-Bar', () => {
  const board = quelle('../src/pages/DraftBoard.tsx')
  const hero = quelle('../src/components/draft/HeroLeiste.tsx')
  const css = quelle('../src/draft.css')
  const pulp = quelle('../src/draft-pulp.css')

  assert.match(board, /lg:grid-cols-\[minmax\(180px,230px\)_minmax\(0,1fr\)_minmax\(180px,230px\)\]/)
  assert.ok(board.includes('<HeroLeiste'))
  assert.ok(hero.includes('draft-hero-panel'))
  assert.ok(hero.includes('Heldenauswahl'))
  assert.ok(!hero.includes('absolute bottom-4'))
  assert.match(pulp, /\.draft-hero-grid-v2 \{[^}]*minmax\(87px,1fr\)/)
  assert.ok(!/minmax\(76px/.test(css + pulp))
  assert.ok(!css.includes('max-height: 180px'))
})

test('Picks und Bans müssen explizit bestätigt werden', () => {
  const board = quelle('../src/pages/DraftBoard.tsx')
  assert.ok(board.includes('Ban bestätigen'))
  assert.ok(board.includes('Pick bestätigen'))
  assert.ok(board.includes('disabled={!amZug || bestaetigtLaeuft}'))
  assert.ok(board.includes('onClick={() => onAuswahl(null)}'))
})

test('die Draft-Reihenfolge ist sichtbar und kennzeichnet den aktiven Schritt', () => {
  const board = quelle('../src/pages/DraftBoard.tsx')
  assert.ok(board.includes('aria-label="Draft-Reihenfolge"'))
  assert.ok(board.includes("aria-current={aktuell ? 'step' : undefined}"))
  assert.ok(board.includes('zustand.sequence.map'))
})

test('Room-Wechsel setzt die Ereignisposition zurück', () => {
  const board = quelle('../src/pages/DraftBoard.tsx')
  assert.ok(board.includes('bekanntRef.current.raum !== s.code'))
  assert.ok(board.includes('bekanntRef.current.anzahl = s.actions.length'))
})

test('die Draft-Startseite verwendet eine eigenständige Bühne ohne externe Hero-Collagen', () => {
  const lobby = quelle('../src/pages/DraftLobbyNeu.tsx')
  const style = quelle('../src/draft-pulp.css')
  const index = quelle('../src/index.css')
  assert.ok(lobby.includes('draft-pulp__poster'))
  assert.ok(lobby.includes('draft-pulp__desk'))
  assert.ok(lobby.includes('draft-pulp__skyline'))
  assert.ok(!lobby.includes('heroCardImageUrl'))
  assert.ok(!lobby.includes('useDraftHeroList'))
  assert.ok(!lobby.includes('heldenListe.slice(0, 40)'))
  assert.ok(style.includes('draft-pulp__poster h1 strong'))
  assert.ok(style.includes('draft-arena-screen'))
  assert.ok(index.includes('@import "./draft-pulp.css"'))
})

test('die Lobby hat keine scheinbar klickbaren, funktionslosen Spielmodus-Pills', () => {
  const lobby = quelle('../src/pages/DraftLobbyNeu.tsx')
  assert.ok(lobby.includes('6 gegen 6'))
  assert.ok(!lobby.includes('onWahl={() => {}}'))
  assert.ok(lobby.includes('Draft-Raum erstellen'))
  assert.ok(!lobby.includes('Live-Vorschau'))
})

test('die Draft-Farbvariablen spiegeln farben.ts', () => {
  const farben = quelle('../src/components/draft/farben.ts')
  const css = quelle('../src/draft.css')
  const paare = { GOLD: 'gold', BLAU: 'blau', ROT: 'rot', BEREIT_GRUEN: 'gruen', TINTE: 'tinte' }
  for (const [konstante, variable] of Object.entries(paare)) {
    const wert = farben.match(new RegExp(`export const ${konstante} = '(#[0-9a-f]{6})'`))?.[1]
    assert.ok(wert, konstante)
    assert.match(css, new RegExp(`--draft-${variable}:\\s*${wert};`))
  }
})

test('Draft-Komponenten nehmen ihre Farben nur aus farben.ts oder den Draft-Variablen', () => {
  const ordner = new URL('../src/components/draft/', import.meta.url)
  const komponenten = readdirSync(ordner).filter((name) => name.endsWith('.tsx')).map((name) => `../src/components/draft/${name}`)
  const dateien = [...komponenten, '../src/pages/DraftBoard.tsx', '../src/pages/DraftLobbyNeu.tsx']
  for (const datei of dateien) {
    const code = quelle(datei)
    assert.ok(!/#[0-9a-f]{3,8}\b|rgba?\(\s*\d/i.test(code), datei)
  }
})

test('draft-pulp.css kopiert keinen Wert der Draft-Variablen und färbt Team 2 mit der Teamfarbe', () => {
  const css = quelle('../src/draft.css')
  const pulp = quelle('../src/draft-pulp.css')
  const werte = [...css.matchAll(/--draft-[\w-]+:\s*(#[0-9a-f]{3,8});/gi)].map((treffer) => treffer[1].toLowerCase())
  assert.ok(werte.length >= 10)
  for (const wert of werte) assert.ok(!pulp.toLowerCase().includes(wert), wert)
  assert.match(pulp, /div:last-child \.draft-team-column \{ border-top-color: var\(--draft-blau\); \}/)
})
