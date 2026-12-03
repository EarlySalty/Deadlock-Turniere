import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { URL } from 'node:url'
import test from 'node:test'

const source = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('öffentliche Turnierseite zeigt alle Teammitglieder und offene Solo-Spieler', () => {
  const tournament = source('../src/pages/Tournament.tsx')
  assert.ok(tournament.includes('aria-label="Solo-Spieler ohne Team"'))
  assert.ok(tournament.includes('aria-label={`Mitglieder von ${team.name}`}'))
  assert.ok(tournament.includes('...team.members.filter((m) => !m.is_bench), ...team.members.filter((m) => m.is_bench)'))
  assert.ok(tournament.includes('playerName(m.discord_name)'))
  assert.ok(!tournament.includes('team.members.slice(0, 3)'))
})

test('schwere Seiten werden nur bei Bedarf geladen, statt den Draft-Start zu blockieren', () => {
  const app = source('../src/App.tsx')
  assert.ok(app.includes("lazy(() => import('@/pages/Tournament'))"))
  assert.ok(app.includes("lazy(() => import('@/pages/Admin'))"))
  assert.ok(app.includes("lazy(() => import('@/pages/DraftBoard'))"))
  const layout = source('../src/components/layout/Layout.tsx')
  assert.ok(app.includes("lazy(() => import('@/pages/Home'))"))
  assert.ok(app.includes("lazy(() => import('@/pages/DraftLobbyNeu'))"))
  assert.ok(layout.includes('<Suspense fallback='))
  assert.ok(!app.includes('<Suspense fallback='))
})
