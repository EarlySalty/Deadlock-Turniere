import assert from 'node:assert/strict'
import test from 'node:test'
import {
  EMPTY_EDITS,
  buildView,
  captainChanges,
  captainsAfterSteps,
  planSave,
  rebaseEdits,
  restoreTemporaryNames,
  snapshotOf,
  temporaryRenames,
} from '../src/lib/teamBuilder.ts'

const member = (id, role = 'member') => ({
  discord_id: id,
  discord_name: `Spieler ${id}`,
  steam_id: null,
  rank: null,
  rank_score: 0,
  role,
  joined_at: '2026-11-01T10:00:00Z',
})

const team = (id, ids) => ({
  id,
  tournament_id: 1,
  name: `Team ${id}`,
  name_key: `team ${id}`,
  captain_discord_id: ids[0] ?? '0',
  members: ids.map((m, i) => member(m, i === 0 ? 'captain' : 'member')),
  created_at: '2026-11-01T10:00:00Z',
  recruitment_status: 'open',
  has_pending_applications: false,
})

const signup = (id, discordId, teamId = null) => ({
  id,
  tournament_id: 1,
  discord_id: discordId,
  discord_name: `Solo ${discordId}`,
  steam_id: null,
  rank: 'Oracle',
  rank_score: 50,
  team_id: teamId,
  signed_up_at: '2026-11-01T09:00:00Z',
})

test('neue Teams entstehen vor den Zuweisungen aus der Solo-Liste', () => {
  const signups = [signup(11, 'a'), signup(12, 'b')]
  const edits = {
    ...EMPTY_EDITS,
    newTeams: [{ key: 'n1', name: 'Neu' }],
    placements: { a: 'n1', b: 'n1' },
  }
  const steps = planSave(snapshotOf([], signups), edits, 6)
  assert.deepEqual(steps.map((s) => s.kind), ['create', 'assign', 'assign'])
  assert.deepEqual(steps.slice(1).map((s) => s.signupId), [11, 12])
})

test('Tausch zwischen zwei vollen Teams löst den Kreis über die Solo-Liste auf', () => {
  const teams = [team(1, ['a', 'b']), team(2, ['c', 'd'])]
  const edits = { ...EMPTY_EDITS, placements: { a: 's2', c: 's1' } }
  const steps = planSave(snapshotOf(teams, []), edits, 2)
  assert.deepEqual(
    steps.map((s) => `${s.kind}:${s.discordId}:${s.teamKey}`),
    ['remove:a:s1', 'move:c:s1', 'assign:a:s2'],
  )
  assert.equal(steps[2].signupId, null)
})

test('Tausch mit freiem Ersatzplatz hält beide Teams bei voller Stammbesetzung', () => {
  const ids = (prefix) => [1, 2, 3, 4, 5, 6].map((n) => `${prefix}${n}`)
  const teams = [team(1, ids('a')), team(2, ids('b'))]
  const edits = { ...EMPTY_EDITS, placements: { a6: 's2', b6: 's1' } }
  const steps = planSave(snapshotOf(teams, []), edits, 6, 1)
  assert.deepEqual(
    steps.map((s) => `${s.kind}:${s.discordId}:${s.teamKey}`),
    ['remove:a6:s1', 'move:b6:s1', 'assign:a6:s2'],
  )
})

test('Ersatzplatz wird erst belegt, wenn kein Stammplatz mehr frei wird', () => {
  const teams = [team(1, ['a1', 'a2']), team(2, ['b1', 'b2'])]
  const edits = { ...EMPTY_EDITS, placements: { a2: 's2' } }
  const steps = planSave(snapshotOf(teams, []), edits, 2, 1)
  assert.deepEqual(steps.map((s) => `${s.kind}:${s.discordId}:${s.teamKey}`), ['move:a2:s2'])
})

test('Entfernen aus einem Team kommt vor dem Auffüllen desselben Teams', () => {
  const teams = [team(1, ['a', 'b'])]
  const edits = { ...EMPTY_EDITS, placements: { a: null, x: 's1' } }
  const steps = planSave(snapshotOf(teams, [signup(20, 'x')]), edits, 2)
  assert.deepEqual(steps.map((s) => s.kind), ['remove', 'assign'])
  const view = buildView(teams, [signup(20, 'x')], edits)
  assert.deepEqual(view.pool.map((p) => p.discordId), ['a'])
  assert.deepEqual(view.teams[0].members.map((p) => p.discordId), ['b', 'x'])
})

const named = (id, name, ids = []) => ({ ...team(id, ids), name, name_key: name.toLowerCase() })

test('Namenstausch läuft über einen freien Zwischennamen', () => {
  const teams = [named(1, 'Alpha'), named(2, 'Beta')]
  const edits = { ...EMPTY_EDITS, names: { s1: 'Beta', s2: 'Alpha' } }
  const steps = planSave(snapshotOf(teams, []), edits, 6)
  assert.deepEqual(
    steps.map((s) => `${s.teamKey}:${s.name}`),
    ['s1:Umbenennung 1', 's2:Alpha', 's1:Beta'],
  )
})

test('Ein Name wird erst frei, dann neu vergeben', () => {
  const teams = [named(1, 'Alpha'), named(2, 'Straße')]
  const edits = {
    ...EMPTY_EDITS,
    newTeams: [
      { key: 'n1', name: 'ALPHA' },
      { key: 'n2', name: 'Strasse' },
    ],
    names: { s1: 'Gamma', s2: 'Delta' },
  }
  const steps = planSave(snapshotOf(teams, []), edits, 6)
  assert.deepEqual(
    steps.map((s) => `${s.kind}:${s.teamKey}`),
    ['rename:s1', 'create:n1', 'rename:s2', 'create:n2'],
  )
})

test('Der zuerst eingesetzte Spieler bleibt Captain, auch nach dem Speichern', () => {
  const signups = [signup(11, 'a'), signup(12, 'b')]
  const edits = { ...EMPTY_EDITS, newTeams: [{ key: 'n1', name: 'Neu' }], placements: { b: 'n1', a: 'n1' } }
  const snapshot = snapshotOf([], signups)
  const view = buildView([], signups, edits)
  assert.equal(view.teams[0].captainId, 'b')
  const steps = planSave(snapshot, edits, 6)
  assert.deepEqual(captainChanges(view, snapshot, edits, steps, 6), [{ teamKey: 'n1', discordId: 'b' }])
})

test('Nach einem Teilfehler wird ein schon angelegtes Team nicht erneut angelegt', () => {
  const edits = {
    ...EMPTY_EDITS,
    newTeams: [{ key: 'n1', name: 'Neu' }],
    placements: { b: 'n1', a: 'n1' },
    captains: { n1: 'b' },
  }
  const rebased = rebaseEdits(edits, new Map([['n1', 5]]))
  const teams = [{ ...named(5, 'Neu', ['a']) }]
  const signups = [signup(11, 'a', 5), signup(12, 'b')]
  const snapshot = snapshotOf(teams, signups)
  const steps = planSave(snapshot, rebased, 6)
  assert.deepEqual(
    steps.map((s) => `${s.kind}:${s.discordId}:${s.teamKey}`),
    ['assign:b:s5'],
  )
  const view = buildView(teams, signups, rebased)
  assert.equal(view.teams.length, 1)
  assert.equal(view.teams[0].captainId, 'b')
  assert.deepEqual(captainChanges(view, snapshot, rebased, steps, 6), [{ teamKey: 's5', discordId: 'b' }])
})

test('Wird das Zielteam gelöscht, landet der Spieler wieder in der Liste', () => {
  const teams = [team(1, ['a'])]
  const signups = [signup(11, 'b')]
  const edits = { ...EMPTY_EDITS, placements: { b: 's5' } }
  const view = buildView(teams, signups, edits)
  assert.deepEqual(view.pool.map((p) => p.discordId), ['b'])
  assert.deepEqual(planSave(snapshotOf(teams, signups), edits, 6), [])
})

test('Verwerfen nach Teilfehler lässt keinen Zwischennamen stehen', () => {
  const before = [named(1, 'Alpha'), named(2, 'Beta')]
  const edits = { ...EMPTY_EDITS, names: { s1: 'Beta', s2: 'Alpha' } }
  const snapshot = snapshotOf(before, [])
  const renames = temporaryRenames(snapshot, edits, planSave(snapshot, edits, 6))
  const stuck = snapshotOf([named(1, 'Umbenennung 1'), named(2, 'Beta')], [])
  assert.deepEqual(restoreTemporaryNames(stuck, renames).names, { s1: 'Alpha' })
  const swapped = snapshotOf([named(1, 'Umbenennung 1'), named(2, 'Alpha')], [])
  assert.deepEqual(restoreTemporaryNames(swapped, renames).names, { s1: 'Beta' })
})

const joined = (id, at, isBench = false) => ({ ...member(id), joined_at: at, is_bench: isBench })

test('Verlässt der Captain im Check-in das Team, übernimmt der eingecheckte spätere Spieler', () => {
  const roster = {
    ...team(1, []),
    captain_discord_id: 'c',
    members: [
      { ...joined('c', '2026-11-01T10:00:00Z'), role: 'captain' },
      joined('a', '2026-11-01T10:01:00Z'),
      joined('p', '2026-11-01T10:02:00Z'),
    ],
  }
  const signups = [signup(11, 'c', 1), signup(12, 'a', 1), signup(13, 'p', 1)]
  const edits = { ...EMPTY_EDITS, placements: { c: null } }
  const snapshot = snapshotOf([roster], signups, ['p'])
  const steps = planSave(snapshot, edits, 3)
  assert.equal(captainsAfterSteps(snapshot, edits, steps, 3).get('s1'), 'p')
  const view = buildView([roster], signups, edits, { teamSize: 3, checkedIn: ['p'] })
  assert.equal(view.teams[0].captainId, 'p')
  assert.deepEqual(captainChanges(view, snapshot, edits, steps, 3), [])
})

test('Ein Ersatzspieler wird in einem Team ohne Captain nicht zum Captain', () => {
  const roster = {
    ...team(1, []),
    captain_discord_id: '0',
    members: [joined('a', '2026-11-01T10:00:00Z'), joined('b', '2026-11-01T10:01:00Z')],
  }
  const snapshot = snapshotOf([roster], [signup(20, 'x')])
  const steps = planSave(snapshot, { ...EMPTY_EDITS, placements: { x: 's1' } }, 2, 1)
  assert.deepEqual(steps.map((s) => `${s.kind}:${s.discordId}`), ['assign:x'])
  assert.equal(captainsAfterSteps(snapshot, EMPTY_EDITS, steps, 2).get('s1'), null)
})

test('Ein aus einem anderen Team verschobener Spieler behält seinen Beitrittszeitpunkt für die Captain-Wahl', () => {
  const alpha = {
    ...team(1, []),
    captain_discord_id: 'a',
    members: [{ ...joined('a', '2026-11-01T09:00:00Z'), role: 'captain' }, joined('x', '2026-11-01T10:00:00Z')],
  }
  const beta = {
    ...team(2, []),
    captain_discord_id: 'c',
    members: [{ ...joined('c', '2026-11-01T09:30:00Z'), role: 'captain' }, joined('m', '2026-11-01T10:05:00Z')],
  }
  const edits = { ...EMPTY_EDITS, placements: { x: 's2', c: 's1' } }
  const snapshot = snapshotOf([alpha, beta], [])
  const steps = planSave(snapshot, edits, 6)
  assert.equal(captainsAfterSteps(snapshot, edits, steps, 6).get('s2'), 'x')
  const view = buildView([alpha, beta], [], edits, { teamSize: 6 })
  assert.equal(view.teams[1].captainId, 'x')
  assert.deepEqual(captainChanges(view, snapshot, edits, steps, 6), [])
})

const captainless = (members) => ({ ...team(1, []), captain_discord_id: '0', members })

const predicted = (roster, checkedIn, teamSize, benchSlots = 1) => {
  const snapshot = snapshotOf([roster], [], checkedIn)
  const steps = planSave(snapshot, EMPTY_EDITS, teamSize, benchSlots)
  const view = buildView([roster], [], EMPTY_EDITS, { teamSize, benchSlots, checkedIn })
  return { captain: view.teams[0].captainId, changes: captainChanges(view, snapshot, EMPTY_EDITS, steps, teamSize) }
}

test('Ohne Captain und mit voller Stammbesetzung wird ein eingecheckter Ersatzspieler nicht Captain', () => {
  const roster = captainless([
    joined('a', '2026-11-01T10:00:00Z'),
    joined('b', '2026-11-01T10:01:00Z'),
    joined('x', '2026-11-01T10:02:00Z', true),
  ])
  const { captain, changes } = predicted(roster, ['x'], 2)
  assert.equal(captain, 'a')
  assert.deepEqual(changes, [{ teamKey: 's1', discordId: 'a' }])
})

test('Ohne Captain und mit freiem Stammplatz darf der eingecheckte Ersatzspieler Captain werden', () => {
  const roster = captainless([joined('a', '2026-11-01T10:00:00Z'), joined('x', '2026-11-01T10:02:00Z', true)])
  assert.equal(predicted(roster, ['x'], 2).captain, 'x')
})

test('Ohne Captain und ohne Ersatzspieler wird der früheste Stammspieler Captain', () => {
  const roster = captainless([joined('a', '2026-11-01T10:00:00Z'), joined('b', '2026-11-01T10:01:00Z')])
  assert.equal(predicted(roster, [], 2, 0).captain, 'a')
})

test('Ohne Captain wird ein nicht eingecheckter Ersatzspieler bei voller Stammbesetzung nicht Captain', () => {
  const roster = captainless([
    joined('x', '2026-11-01T09:00:00Z', true),
    joined('a', '2026-11-01T10:00:00Z'),
    joined('b', '2026-11-01T10:01:00Z'),
  ])
  assert.equal(predicted(roster, [], 2).captain, 'a')
})

test('Ist nur der Captain eingecheckt, bleibt er Captain', () => {
  const roster = {
    ...team(1, []),
    captain_discord_id: 'c',
    members: [
      { ...joined('c', '2026-11-01T10:00:00Z'), role: 'captain' },
      joined('a', '2026-11-01T10:01:00Z'),
      joined('x', '2026-11-01T10:02:00Z', true),
    ],
  }
  const { captain, changes } = predicted(roster, ['c'], 2)
  assert.equal(captain, 'c')
  assert.deepEqual(changes, [])
})

test('Verlässt der Captain das Team, folgt die Ansicht der Nachfolge des Servers', () => {
  const roster = {
    ...team(1, []),
    captain_discord_id: 'c',
    members: [
      { ...joined('c', '2026-11-01T10:00:00Z'), role: 'captain' },
      joined('a', '2026-11-01T10:01:00Z'),
      joined('p', '2026-11-01T10:02:00Z'),
      joined('b', '2026-11-01T10:03:00Z', true),
    ],
  }
  const signups = [signup(20, 'x')]
  const edits = { ...EMPTY_EDITS, placements: { c: null, x: 's1' } }
  const snapshot = snapshotOf([roster], signups, ['b'])
  const steps = planSave(snapshot, edits, 3, 1)
  assert.equal(captainsAfterSteps(snapshot, edits, steps, 3).get('s1'), 'b')
  const view = buildView([roster], signups, edits, { teamSize: 3, benchSlots: 1, checkedIn: ['b'] })
  assert.equal(view.teams[0].captainId, 'b')
  assert.deepEqual(captainChanges(view, snapshot, edits, steps, 3), [])
})
