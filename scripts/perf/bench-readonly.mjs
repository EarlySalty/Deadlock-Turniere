#!/usr/bin/env node
import http from 'node:http'
import https from 'node:https'
import { performance } from 'node:perf_hooks'

const targets = {
  local: 'http://127.0.0.1:8900',
  staging: 'http://127.0.0.1:8901',
  public: 'https://deutsche-deadlock-community.de/turnier',
}
const coreRoutes = tournamentId => [
  ['health', '/api/health'],
  ['heroes', '/api/draft/heroes'],
  ['tournament-detail', `/api/tournaments/${tournamentId}`],
]
const siteRoutes = tournamentId => [
  ...coreRoutes(tournamentId),
  ['tournaments-list', '/api/tournaments'],
  ['leaderboard', '/api/leaderboard'],
]
const P95_LIMIT_MS = 300
const stages = [
  { concurrency: 1, requests: 24 },
  { concurrency: 4, requests: 56 },
  { concurrency: 8, requests: 96 },
]
const choice = process.argv[2]
const scope = process.argv[3] || 'core'
const requestedTournament = process.argv[4]
if (!['both', 'local', 'public', 'staging'].includes(choice) || !['core', 'site'].includes(scope)
  || (requestedTournament !== undefined && !/^[1-9][0-9]*$/.test(requestedTournament))) {
  console.error('Usage: node scripts/perf/bench-readonly.mjs <local|public|staging|both> [core (default)|site] [tournament-id]\nThere is no default target: on the DDC host, local (127.0.0.1:8900) is the production backend.')
  process.exit(2)
}
const chosen = choice === 'both' ? ['local', 'public'] : [choice]
const results = []
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms))
const quantile = (sorted, q) => sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * q) - 1)]
const round = n => Math.round(n * 10) / 10

function measure(url, agent) {
  return new Promise(resolve => {
    const start = performance.now()
    const module = url.protocol === 'https:' ? https : http
    let finished = false
    const finish = (sample) => {
      if (!finished) {
        finished = true
        resolve({ ...sample, totalMs: round(performance.now() - start) })
      }
    }
    const req = module.request(url, {
      agent, method: 'GET', headers: { Accept: 'application/json' },
      timeout: 3500,
    }, res => {
      const headMs = round(performance.now() - start)
      let bytes = 0
      res.on('data', chunk => { bytes += chunk.length })
      res.on('end', () => finish({
        status: res.statusCode, headMs, bytes,
        serverTiming: String(res.headers['server-timing'] || ''),
        reusedSocket: req.reusedSocket,
      }))
      res.on('error', e => finish({ error: e.code || e.message }))
    })
    req.on('timeout', () => req.destroy(new Error('timeout')))
    req.on('error', e => finish({ error: e.code || e.message }))
    req.end()
  })
}
async function firstTournamentId(base, agent) {
  const url = new URL(base + '/api/tournaments')
  const module = url.protocol === 'https:' ? https : http
  const body = await new Promise((resolve, reject) => {
    const req = module.request(url, { agent, method: 'GET', headers: { Accept: 'application/json' }, timeout: 3500 }, res => {
      let text = ''
      res.on('data', chunk => { text += chunk })
      res.on('end', () => res.statusCode === 200 ? resolve(text) : reject(new Error('status ' + res.statusCode)))
      res.on('error', reject)
    })
    req.on('timeout', () => req.destroy(new Error('timeout')))
    req.on('error', reject)
    req.end()
  })
  const list = JSON.parse(body)
  const id = Array.isArray(list) && list.length ? list[0].id : null
  if (!Number.isInteger(id)) throw new Error('no public tournament on ' + base)
  return id
}
function summarize(target, route, stage, samples, elapsed) {
  const ok = samples.filter(s => s.status === 200)
  const sorted = ok.map(s => s.totalMs).sort((a, b) => a - b)
  const ttfbs = ok.map(s => s.headMs).sort((a,b) => a - b)
  const bad = samples.filter(s => s.status !== 200)
  return {
    target, route, concurrency: stage.concurrency, requests: stage.requests,
    ok: ok.length, errors: bad.length,
    p50: sorted.length ? quantile(sorted,.5) : null,
    p95: sorted.length ? quantile(sorted,.95) : null,
    p99: sorted.length ? quantile(sorted,.99) : null,
    ttfbP95: ttfbs.length ? quantile(ttfbs,.95) : null,
    over50: ok.filter(s => s.totalMs > 50).length,
    over100: ok.filter(s => s.totalMs > 100).length,
    over300: ok.filter(s => s.totalMs > 300).length,
    rate: round(samples.length / (elapsed / 1000)),
    serverTiming: ok.find(s => s.serverTiming)?.serverTiming || '',
    sampleErrors: bad.slice(0, 3),
  }
}
for (const target of chosen) {
  const base = targets[target]
  const agent = target === 'public'
    ? new https.Agent({ keepAlive: true, maxSockets: 8, maxFreeSockets: 8 })
    : new http.Agent({ keepAlive: true, maxSockets: 8, maxFreeSockets: 8 })
  let tournamentId = requestedTournament
  if (tournamentId === undefined) {
    try {
      tournamentId = await firstTournamentId(base, agent)
    } catch (e) {
      console.error('Cannot pick a tournament for ' + target + ': ' + e.message + '. Pass a tournament id as third argument.')
      agent.destroy()
      process.exit(2)
    }
  }
  const routes = scope === 'site' ? siteRoutes(tournamentId) : coreRoutes(tournamentId)
  for (const [name, path] of routes) {
    const url = new URL(base + path)
    for (let i = 0; i < 8; i++) await measure(url, agent)
    for (const stage of stages) {
      const samples = []
      let cursor = 0
      let stop = false
      const started = performance.now()
      async function worker() {
        while (!stop) {
          const i = cursor++
          if (i >= stage.requests) return
          const result = await measure(url, agent)
          samples.push(result)
          if (result.status !== 200) {
            if (samples.filter(x => x.status !== 200).length >= 3) stop = true
          }
        }
      }
      await Promise.all(Array.from({ length: stage.concurrency }, worker))
      const summary = summarize(target, name, stage, samples, performance.now() - started)
      results.push(summary)
      console.log(JSON.stringify(summary))
      if (summary.errors || (summary.p95 !== null && summary.p95 > P95_LIMIT_MS)) {
        console.error('Stopping after ' + target + ' ' + name + ': ' + summary.errors + ' errors, p95 ' + summary.p95 + ' ms (limit ' + P95_LIMIT_MS + ' ms)')
        agent.destroy()
        process.exit(1)
      }
      await sleep(200)
    }
  }
  agent.destroy()
}
console.log('FINAL_REPORT=' + JSON.stringify({ date: new Date().toISOString(), scope, results }))
