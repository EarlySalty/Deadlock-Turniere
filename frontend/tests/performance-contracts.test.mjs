import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { URL } from 'node:url'
import test from 'node:test'

const read = (relative) => readFileSync(new URL(relative, import.meta.url), 'utf8')

test('Turnier- und Admin-Abfragen wiederholen sich nicht alle drei Sekunden', () => {
  const hooks = read('../src/hooks/useTournament.ts')
  const adminStart = hooks.indexOf('export function useAdminTournaments()')
  const adminEnd = hooks.indexOf('export function useSoloBalance(', adminStart)
  const admin = hooks.slice(adminStart, adminEnd)

  assert.match(admin, /staleTime: 15_000/)
  assert.match(admin, /refetchInterval: 30_000/)
  assert.match(admin, /refetchIntervalInBackground: false/)
  assert.doesNotMatch(admin, /refetchInterval: 3_000/)
  assert.match(admin, /query\.state\.data\?\.status/)
})

test('Admin-Datenfehler bleiben sichtbar und ausführbare Wiederholungen stehen bereit', () => {
  const admin = read('../src/pages/Admin.tsx')
  assert.ok(admin.includes('Turnier-Verwaltung nicht erreichbar'))
  assert.ok(admin.includes('Turnier konnte nicht geladen werden'))
  assert.ok(admin.includes('liveDetailError && !liveDetail'))
  assert.ok(admin.includes('refetchTournaments()'))
  assert.ok(admin.includes('Turnierdetails werden geladen'))
})

test('Seitenlayouts nutzen die Breite und überschneiden den gemeinsamen Header nicht', () => {
  const layout = read('../src/components/layout/Layout.tsx')
  const draft = read('../src/pages/DraftLobbyNeu.tsx')
  const css = read('../src/draft-pulp.css')
  assert.match(layout, /max-w-\[1600px\]/)
  assert.match(layout, /max-w-none px-0 py-0/)
  assert.ok(layout.includes("isDraft"))
  assert.ok(!draft.includes('-my-8'))
  assert.match(css, /\.draft-pulp \{[^}]*width: 100%;[^}]*overflow: hidden;/)
})


test('öffentliche Turnierdetails vermeiden N+1-Mitglieds- und Bewerbungsabfragen', () => {
  const helpers = read('../../rust/crates/turnier-api/src/public/helpers.rs')
  const routes = read('../../rust/crates/turnier-api/src/public/tournaments.rs')
  const start = helpers.indexOf('pub async fn load_teams_public(')
  const end = helpers.indexOf('pub async fn load_team_response(', start)
  const teamLoader = helpers.slice(start, end)
  assert.ok(teamLoader.includes('load_member_rows_batch(pool, &team_ids)'))
  assert.ok(teamLoader.includes('pending_team_ids'))
  assert.ok(teamLoader.includes('members_by_team.remove(&t.id)'))
  assert.ok(!teamLoader.includes('load_member_rows(pool, t.id).await?'))
  assert.ok(helpers.includes('tm.team_id = ANY($1) ORDER BY tm.team_id, tm.is_bench, tm.joined_at, tm.id'))
  assert.ok(routes.includes('tokio::try_join!'))
})

test('der Lasttest ist streng auf bekannte lesende Endpunkte begrenzt', () => {
  const benchmark = read('../../scripts/perf/bench-readonly.mjs')
  assert.ok(benchmark.includes("method: 'GET'"))
  assert.ok(benchmark.includes("concurrency: 8, requests: 96"))
  assert.ok(benchmark.includes("'/api/health'"))
  assert.ok(benchmark.includes("'/api/draft/heroes'"))
  assert.ok(benchmark.includes('`/api/tournaments/${tournamentId}`'))
  assert.ok(benchmark.includes('const choice = process.argv[2]\n'))
  assert.ok(!benchmark.includes("process.argv[2] ||"))
  assert.ok(benchmark.includes('const P95_LIMIT_MS = 300'))
})

test('Schriftarten werden nur einmal über HTML angefordert', () => {
  const css = read('../src/index.css')
  const html = read('../index.html')
  assert.ok(!css.includes("@import url('https://fonts.googleapis.com"))
  assert.ok(html.includes('https://fonts.googleapis.com/css2?family=Manrope'))
  assert.ok(html.includes('rel="preconnect"'))
})

test('Live-Polling bleibt nur bei sichtbaren aktiven Screens hochfrequent', () => {
  const draft = read('../src/hooks/useDraftLobby.ts')
  const observer = read('../src/components/admin/ObserverPanel.tsx')
  const comp = read('../src/hooks/useCompFinder.ts')
  assert.ok(draft.includes('refetchIntervalInBackground: false'))
  assert.ok(!draft.includes('refetchIntervalInBackground: true'))
  assert.ok(observer.includes('refetchIntervalInBackground: false'))
  assert.ok(observer.includes("session?.state === 'live' ? 1_000 : 5_000"))
  assert.ok(observer.includes("session?.state === 'finished'"))
  assert.ok(comp.includes('retry: false'))
})

test('Profilkopf lädt Profil, Rang und Avatar in einem Join, Identität, Verlauf und Punkte bleiben eigene Abfragen', () => {
  const leaderboard = read('../../rust/crates/turnier-api/src/leaderboard.rs')
  const route = leaderboard.slice(leaderboard.indexOf('async fn get_player_profile('))
  assert.ok(route.includes('struct ProfileHeadRow') || leaderboard.includes('struct ProfileHeadRow'))
  assert.ok(route.includes('LEFT JOIN LATERAL'))
  assert.ok(route.includes('LEFT JOIN turnier."user_profiles"'))
  assert.ok(route.includes('LEFT JOIN turnier."rank_cache"'))
  assert.ok(!route.includes('turnier."player_points"'))
  assert.ok(route.includes('player_standings(pool)'))
  assert.ok(route.includes('discord_account_id_by_name(pool, &discord_name)'))
  assert.ok(!route.includes('SELECT rank FROM turnier."rank_cache" WHERE discord_id = $1'))
})

test('Server-Timing misst die API global und loggt keine privaten dynamischen URL-Segmente', () => {
  const app = read('../../rust/crates/turnier-api/src/app.rs')
  assert.ok(app.includes('MatchedPath'))
  assert.ok(app.includes('from_fn_with_state'))
  assert.ok(app.includes('pool_size = state.pool.size()'))
  assert.ok(app.includes('pool_idle = state.pool.num_idle()'))
  assert.ok(app.includes('server-timing'))
  const timing = app.slice(app.indexOf('async fn server_timing('), app.indexOf('"turnier request above preferred budget"'))
  assert.ok(timing.includes('route = %route'))
  assert.ok(!/uri|request\.path|OriginalUri/.test(timing))
})

test('Rust-Routen messen langsame Requests und laden Turnierdetails parallel', () => {
  const app = read('../../rust/crates/turnier-api/src/app.rs')
  const adminRoute = read('../../rust/crates/turnier-api/src/admin/tournaments.rs')
  assert.ok(app.includes('server-timing'))
  assert.ok(app.includes('const SLOW_REQUEST_MS: f64 = 300.0;'))
  assert.ok(app.includes('duration_ms > SLOW_REQUEST_MS'))
  assert.ok(adminRoute.includes('tokio::try_join!'))
})
