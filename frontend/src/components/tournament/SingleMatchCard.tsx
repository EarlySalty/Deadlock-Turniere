import Card from '@/components/ui/Card'
import { playerName } from '@/lib/playerName'
import { teamNameById } from '@/lib/teamName'
import type { BracketMatch, MatchStatus, TeamPublic } from '@/types/tournament'

const STATUS_LABEL: Record<MatchStatus, string> = {
  pending: 'Wartet auf den Start',
  checkin: 'Check-in',
  lobby_created: 'Lobby offen',
  in_progress: 'Läuft',
  completed: 'Beendet',
  forfeit: 'Kampflos gewertet',
  cancelled: 'Abgesagt',
}

interface SingleMatchCardProps {
  match: BracketMatch | undefined
  teams: TeamPublic[]
  seriesFormat: number
}

function TeamColumn({ teamId, teams, winner }: { teamId: number | null; teams: TeamPublic[]; winner: boolean }) {
  if (teamId === null) return <p className="text-sm text-muted">Team steht noch nicht fest</p>
  const team = teams.find((entry) => entry.id === teamId)
  return (
    <div className="min-w-0 space-y-2">
      <p className={`truncate text-lg font-semibold ${winner ? 'text-primary' : 'text-foreground'}`}>
        {teamNameById(teams, teamId)}
        {winner && <span className="ml-2 text-xs font-medium">Sieger</span>}
      </p>
      <ul className="space-y-0.5 text-sm text-foreground">
        {(team?.members ?? []).map((member, index) => (
          <li key={member.id ?? `${teamId}-${index}`}>
            {playerName(member.discord_name)}
            {member.role === 'captain' && <span className="ml-1 text-xs text-primary">Captain</span>}
          </li>
        ))}
      </ul>
    </div>
  )
}

export default function SingleMatchCard({ match, teams, seriesFormat }: SingleMatchCardProps) {
  if (!match) {
    return (
      <Card>
        <p className="text-sm text-muted">Das Match entsteht, sobald die Teams stehen.</p>
      </Card>
    )
  }
  const series = seriesFormat > 1
  return (
    <Card className="space-y-4">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-lg font-semibold text-foreground">Das Match</h2>
        <p className="text-sm text-muted">{STATUS_LABEL[match.status]}</p>
      </div>
      <div className="grid gap-4 sm:grid-cols-[1fr_auto_1fr] sm:items-start">
        <TeamColumn teamId={match.team1_id} teams={teams} winner={match.winner_id !== null && match.winner_id === match.team1_id} />
        <p className="text-center text-lg font-semibold tabular-nums text-foreground sm:pt-0.5" aria-label={series ? `Spielstand ${match.series_wins_team1} zu ${match.series_wins_team2}` : undefined}>
          {series ? `${match.series_wins_team1} : ${match.series_wins_team2}` : 'gegen'}
        </p>
        <TeamColumn teamId={match.team2_id} teams={teams} winner={match.winner_id !== null && match.winner_id === match.team2_id} />
      </div>
    </Card>
  )
}
