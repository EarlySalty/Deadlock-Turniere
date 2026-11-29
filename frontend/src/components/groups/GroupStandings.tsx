import { LayoutGrid, CheckCircle2 } from 'lucide-react'
import Card from '@/components/ui/Card'
import TeamRosterTooltip from '@/components/ui/TeamRosterTooltip'
import { LEAGUE_SCORING_TEXT, isDecided } from '@/lib/league'
import { GroupMatchRows } from '@/components/groups/GroupMatchList'
import type { Group, TeamPublic } from '@/types/tournament'

interface Props {
  groups: Group[]
  teams?: TeamPublic[]
  league?: boolean
  admin?: boolean
  qualifiersPerGroup?: number
  showMatches?: boolean
}

export default function GroupStandings({
  groups, teams = [], league = false, admin = false, qualifiersPerGroup = 0, showMatches = false,
}: Props) {
  if (groups.length === 0) {
    return (
      <Card className="p-6 text-center">
        <LayoutGrid size={32} className="mx-auto text-muted mb-3" />
        <p className="text-muted">
          {league
            ? 'Die Tabelle erscheint, sobald der Check-in abgeschlossen ist und der Spielplan steht.'
            : 'Die Gruppen stehen noch nicht fest.'}
        </p>
      </Card>
    )
  }

  const teamById = new Map(teams.map((team) => [team.id, team]))

  return (
    <div className={`grid min-w-0 grid-cols-1 items-start gap-5 ${league ? '' : 'xl:grid-cols-2'}`}>
      {groups.map((group) => {
        const qualifierCount = league ? 0 : Math.min(qualifiersPerGroup, group.teams.length)
        const finished = group.matches.filter(isDecided).length
        const complete = group.matches.length > 0 && group.matches.every((match) => isDecided(match) || match.status === 'cancelled')
        return (
          <Card key={group.id} className="min-w-0 overflow-hidden p-0">
            <header className="flex flex-wrap items-baseline justify-between gap-2 border-b border-border px-4 py-4 sm:px-5">
              <h3 className="text-lg font-semibold text-foreground">{group.name}</h3>
              <span className="text-xs text-muted tabular-nums">{finished} von {group.matches.length} Spielen gewertet</span>
            </header>
            <table className="w-full table-fixed text-sm">
              <thead>
                <tr className="border-b border-border bg-background/30 text-xs text-muted">
                  <th scope="col" className="w-10 px-2 py-3 text-center sm:w-14">Platz</th>
                  <th scope="col" className="px-2 py-3 text-left">Team</th>
                  <th scope="col" className="w-9 px-1 py-3 text-right sm:w-14"><abbr title="Siege" className="no-underline">S</abbr></th>
                  <th scope="col" className="w-9 px-1 py-3 text-right sm:w-14"><abbr title="Niederlagen" className="no-underline">N</abbr></th>
                  <th scope="col" className="w-14 px-2 py-3 text-right sm:w-20 sm:px-4">Pkt.</th>
                </tr>
              </thead>
              <tbody>
                {group.teams.map((team, index) => {
                  const qualifies = index < qualifierCount
                  const fullTeam = teamById.get(team.team_id)
                  return (
                    <tr key={team.team_id} className={`border-b border-border/50 last:border-0 ${qualifies ? 'bg-success/10' : ''}`}>
                      <td className={`border-l-2 px-2 py-3 text-center font-semibold tabular-nums ${qualifies ? 'border-success text-success' : 'border-transparent text-muted'}`}>{index + 1}</td>
                      <td className="min-w-0 px-2 py-3">
                        <TeamRosterTooltip teamName={team.team_name} members={fullTeam?.members ?? []} align="left">
                          <span className="wrap-anywhere text-foreground font-medium cursor-help hover:underline">{team.team_name}</span>
                        </TeamRosterTooltip>
                        {qualifies && (
                          <span className="mt-1 flex items-center gap-1 text-xs text-success">
                            <CheckCircle2 size={12} className="shrink-0" aria-hidden="true" />
                            <span className="min-w-0 break-words">{complete ? 'Weitergekommen' : 'Weiterkommensplatz'}</span>
                          </span>
                        )}
                        {admin && team.seed_tiebreak && (
                          <span className="mt-1 block text-xs text-warning">Gleichstand, Reihenfolge nach Setzliste</span>
                        )}
                      </td>
                      <td className="px-1 py-3 text-right tabular-nums text-muted">{team.wins}</td>
                      <td className="px-1 py-3 text-right tabular-nums text-muted">{team.losses}</td>
                      <td className="px-2 py-3 text-right font-semibold tabular-nums text-foreground sm:px-4">{team.points}</td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
            <div className="border-t border-border px-4 py-3 text-xs leading-relaxed text-muted sm:px-5">
              {league ? LEAGUE_SCORING_TEXT : qualifierCount > 0 ? (
                <>Die besten {qualifierCount} Teams kommen in die K.-o.-Phase. S = Siege, N = Niederlagen, Pkt. = Punkte.</>
              ) : 'S = Siege, N = Niederlagen, Pkt. = Punkte.'}
            </div>
            {showMatches && (
              <div className="border-t border-border">
                <h4 className="px-4 pt-4 pb-2 font-semibold text-foreground sm:px-5">Gruppenspiele</h4>
                <GroupMatchRows group={group} teams={teams} />
              </div>
            )}
          </Card>
        )
      })}
    </div>
  )
}
