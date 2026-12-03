import assert from 'node:assert/strict'
import test from 'node:test'
import {
  clampPickSeconds,
  effectiveFormation,
  inviteModeForFormation,
  pugSettingsOf,
  preAssignsOnePlayerTeams,
  pugUpdatePayload,
} from '../src/lib/pugSettings.ts'
import { formatCountdown, mergePlayerNames, secondsLeft } from '../src/lib/captainPick.ts'

test('Teambildung alter Zeilen: offene Einladungen lesen sich als Spieler, Solo ohne Feld als Orga', () => {
  assert.equal(effectiveFormation({ invite_mode: 'always', team_formation: 'auto' }), 'players')
  assert.equal(effectiveFormation({ invite_mode: 'solo_only' }), 'orga')
  assert.equal(effectiveFormation({ invite_mode: 'solo_only', team_formation: null }), 'orga')
  assert.equal(effectiveFormation({ invite_mode: 'solo_only', team_formation: 'players' }), 'orga')
  assert.equal(effectiveFormation({ invite_mode: 'solo_only', team_formation: 'captain_pick' }), 'captain_pick')
})

test('Einladungsmodus folgt der Teambildung', () => {
  assert.equal(inviteModeForFormation('auto', 'always'), 'solo_only')
  assert.equal(inviteModeForFormation('players', 'solo_only'), 'always')
  assert.equal(inviteModeForFormation('players', 'window'), 'window')
})

test('Pick-Zeit bleibt zwischen 30 und 900 Sekunden', () => {
  assert.equal(clampPickSeconds(5), 30)
  assert.equal(clampPickSeconds(5000), 900)
  assert.equal(clampPickSeconds(Number.NaN), 120)
  assert.equal(clampPickSeconds(90.4), 90)
})

test('Update sendet nur geänderte PUG-Felder, damit alte Zeilen nach dem Check-in nicht abgelehnt werden', () => {
  const initial = pugSettingsOf({ invite_mode: 'always', match_format: null, captain_pick_seconds: null, discord_mirror: null })
  assert.deepEqual(pugUpdatePayload(initial, initial), {})
  assert.deepEqual(pugUpdatePayload({ ...initial, captainPickSeconds: 10 }, initial), { captain_pick_seconds: 30 })
  assert.deepEqual(pugUpdatePayload({ ...initial, discordMirror: true }, initial), { discord_mirror: true })
})

test('Countdown und Restzeit', () => {
  const now = Date.parse('2026-12-02T12:00:00Z')
  assert.equal(secondsLeft('2026-12-02T12:01:30Z', now), 90)
  assert.equal(secondsLeft('2026-12-02T11:59:00Z', now), 0)
  assert.equal(secondsLeft(null, now), null)
  assert.equal(secondsLeft('kaputt', now), null)
  assert.equal(formatCountdown(65), '1:05')
})

test('Namen aus dem Pool bleiben bekannt, nachdem der Spieler gewählt wurde', () => {
  const pool = { player_key: '1', display_name: 'Anna', rank_label: 'Oracle' }
  const first = mergePlayerNames(new Map(), { captain_pick: { pool: [pool] } })
  const second = mergePlayerNames(first, { captain_pick: { pool: [] }, players: [{ player_key: '1', display_name: null, rank_label: null }] })
  assert.equal(second.get('1').display_name, 'Anna')
})

test('1v1 bekommt nur ohne Rangverteilung beim Check-in eigene Teams', () => {
  assert.equal(preAssignsOnePlayerTeams({ invite_mode: 'solo_only', team_formation: 'orga', team_size: 1 }), true)
  assert.equal(preAssignsOnePlayerTeams({ invite_mode: 'solo_only', team_size: 1 }), true)
  assert.equal(preAssignsOnePlayerTeams({ invite_mode: 'solo_only', team_formation: 'auto', team_size: 1 }), false)
  assert.equal(preAssignsOnePlayerTeams({ invite_mode: 'solo_only', team_formation: 'captain_pick', team_size: 1 }), false)
  assert.equal(preAssignsOnePlayerTeams({ invite_mode: 'solo_only', team_formation: 'orga', team_size: 6 }), false)
  assert.equal(preAssignsOnePlayerTeams({ invite_mode: 'always', team_formation: 'orga', team_size: 1 }), false)
})
