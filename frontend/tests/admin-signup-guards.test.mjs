import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { URL } from 'node:url'

const source = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('Ersatzmarkierung verwendet den Team- und Spieler-Schlüssel des Servers', () => {
  const panel = source('../src/components/admin/TeamBuilderPanel.tsx')
  assert.ok(panel.includes('`${serverTeamKey(t.id)}|${m.discord_id}`'))
  assert.ok(panel.includes('isBench={serverBench.has(`${team.key}|${player.discordId}`)}'))
})

test('Mindestrang-Label und Select verwenden denselben formularspezifischen DOM-Identifier', () => {
  const fields = source('../src/components/admin/settings/SpecialSettingsFields.tsx')
  assert.ok(fields.includes('<Field id={`${idPrefix}-min-rank`}'))
  assert.ok(fields.includes('<select id={`${idPrefix}-min-rank`}'))
})
