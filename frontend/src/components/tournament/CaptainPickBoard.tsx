import { useEffect, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { AlertCircle, Crown, Timer } from 'lucide-react'
import { ApiError } from '@/api/client'
import Card from '@/components/ui/Card'
import Button from '@/components/ui/Button'
import { useCaptainPick, useSubmitCaptainPick } from '@/hooks/usePug'
import { invalidateTournamentCaches } from '@/hooks/useTournament'
import { formatCountdown, mergePlayerNames, pickErrorMessage, secondsLeft, type PlayerNames } from '@/lib/captainPick'
import type { CaptainPickSession, CaptainPickView } from '@/types/tournament'

interface CaptainPickBoardProps {
  tournamentId: number
  enabled?: boolean
  view?: CaptainPickView | null
  readOnly?: boolean
  adminNote?: string
}

function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!active) return
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [active])
  return now
}

function usePlayerNames(view: CaptainPickView | undefined): PlayerNames {
  const [names, setNames] = useState<PlayerNames>(() => new Map())
  const [seen, setSeen] = useState<CaptainPickView | undefined>(undefined)
  if (view !== seen) {
    setSeen(view)
    setNames((current) => mergePlayerNames(current, view))
  }
  return names
}

function useRefreshOnFinish(tournamentId: number, state: CaptainPickSession['state'] | undefined) {
  const qc = useQueryClient()
  const previous = useRef(state)
  useEffect(() => {
    if (previous.current === 'active' && state === 'completed') invalidateTournamentCaches(qc, tournamentId)
    previous.current = state
  }, [qc, state, tournamentId])
}

function nameOf(names: PlayerNames, playerKey: string | null): string {
  return (playerKey ? names.get(playerKey)?.display_name?.trim() : undefined) || 'Spieler'
}

function errorText(error: unknown): string {
  if (error instanceof ApiError) return pickErrorMessage(error.status, error.message !== 'Fehler' ? error.message : undefined)
  return pickErrorMessage(undefined, undefined)
}

function turnSentence(session: CaptainPickSession, names: PlayerNames, myTurn: boolean): string {
  if (session.state === 'completed') return 'Alle Picks sind gemacht, die Teams stehen.'
  if (myTurn) return `Pick ${session.turn_index + 1} von ${session.total_turns}: Du bist dran.`
  const team = session.teams.find((entry) => entry.team_id === session.team_on_turn)
  const captain = team ? nameOf(names, team.captain_key) : 'Ein Captain'
  return `Pick ${session.turn_index + 1} von ${session.total_turns}: ${captain} wählt für ${team?.name ?? 'das eigene Team'}.`
}

export default function CaptainPickBoard({ tournamentId, enabled = true, view, readOnly = false, adminNote }: CaptainPickBoardProps) {
  const query = useCaptainPick(tournamentId, enabled && view === undefined)
  const pick = useSubmitCaptainPick(tournamentId)
  const data = view === undefined ? query.data : view ?? undefined
  const names = usePlayerNames(data)
  const session = data?.captain_pick ?? null
  const active = session?.state === 'active'
  const now = useNow(active)
  useRefreshOnFinish(tournamentId, session?.state)

  if (!session) return null

  const viewer = data?.viewer ?? null
  const myTurn = active && !readOnly && viewer?.my_turn === true
  const remaining = active ? secondsLeft(session.deadline, now) : null
  const timeoutPicks = new Set(session.picks.filter((entry) => entry.source === 'timeout').map((entry) => entry.player_key))

  const choose = (playerId: string) => {
    pick.mutate({ playerId, turnIndex: session.turn_index })
  }

  return (
    <Card className="space-y-4">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold text-foreground">Captain-Pick</h2>
          <p aria-live="polite" className="mt-1 text-sm text-foreground">{turnSentence(session, names, myTurn)}</p>
        </div>
        {remaining !== null && (
          <p className="flex items-center gap-1.5 rounded-lg border border-border px-2.5 py-1 text-sm tabular-nums text-foreground">
            <Timer size={14} className="text-primary" aria-hidden="true" />
            <span className="sr-only">Restzeit für diesen Pick:</span>
            {remaining > 0 ? formatCountdown(remaining) : 'Zeit um, der Bot wählt gleich'}
          </p>
        )}
      </header>

      {adminNote && active && <p className="rounded-lg border border-border bg-background/60 px-3 py-2 text-sm text-muted">{adminNote}</p>}

      {pick.isError && (
        <div role="alert" className="flex items-center gap-2 rounded-lg border border-red-500/20 bg-red-500/10 p-3 text-sm text-red-400">
          <AlertCircle size={16} className="shrink-0" />
          <span>{errorText(pick.error)}</span>
        </div>
      )}

      <div className="grid gap-3 sm:grid-cols-2">
        {session.teams.map((team) => {
          const onTurn = active && team.team_id === session.team_on_turn
          const players = team.members.filter((id) => id !== team.captain_key)
          return (
            <section
              key={team.team_id}
              aria-label={team.name}
              className={`rounded-xl border p-3 ${onTurn ? 'border-primary/60 bg-primary/10' : 'border-border bg-background/60'}`}
            >
              <h3 className="font-semibold text-foreground">{team.name}</h3>
              <ul className="mt-2 space-y-0.5 text-sm text-foreground">
                <li className="flex items-center gap-1.5">
                  <Crown size={14} className="text-primary" aria-hidden="true" />
                  {nameOf(names, team.captain_key)}
                  <span className="text-xs text-primary">Captain</span>
                </li>
                {players.map((id) => (
                  <li key={id}>
                    {nameOf(names, id)}
                    {timeoutPicks.has(id) && <span className="ml-1 text-xs text-muted">vom Bot gewählt</span>}
                  </li>
                ))}
              </ul>
            </section>
          )
        })}
      </div>

      {active && session.pool.length > 0 && (
        <section aria-labelledby={`captain-pool-${tournamentId}`} className="space-y-2">
          <h3 id={`captain-pool-${tournamentId}`} className="text-sm font-medium text-foreground">
            Noch frei ({session.pool.length})
          </h3>
          <ul className="grid gap-2 sm:grid-cols-2">
            {session.pool.map((player) => {
              const name = player.display_name?.trim() || 'Spieler'
              return (
                <li key={player.player_key} className="flex items-center justify-between gap-3 rounded-lg border border-border px-3 py-2">
                  <span className="min-w-0">
                    <span className="block truncate text-sm text-foreground">{name}</span>
                    <span className="block text-xs text-muted">{player.rank_label ?? 'Ohne Rang'}</span>
                  </span>
                  {myTurn && (
                    <Button
                      variant="primary"
                      size="sm"
                      disabled={pick.isPending}
                      aria-label={`${name} wählen`}
                      onClick={() => choose(player.player_key)}
                    >
                      Wählen
                    </Button>
                  )}
                </li>
              )
            })}
          </ul>
        </section>
      )}
    </Card>
  )
}
