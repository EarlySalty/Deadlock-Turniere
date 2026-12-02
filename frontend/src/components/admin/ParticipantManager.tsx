import { useState } from 'react'
import SoloBalancePanel from '@/components/admin/SoloBalancePanel'
import { latestActionError } from '@/lib/latestError'
import { starterCount } from '@/lib/lineup'
import Card from '@/components/ui/Card'
import Button from '@/components/ui/Button'
import { useAuth } from '@/hooks/useAuth'
import {
  useAddMember,
  useDeleteAdminTeam,
  useRemoveAdminTeamMember,
  useSetAdminMemberLineup,
  useSetAdminRecruitingStatus,
} from '@/hooks/useTournament'
import type { Team, TeamMember, TournamentSignup, RecruitmentStatus } from '@/types/tournament'
import {
  AlertCircle,
  Trash2,
  UserMinus,
  UserPlus,
} from 'lucide-react'
import { playerName } from '@/lib/playerName'

const RECRUITING_OPTIONS: { value: RecruitmentStatus; label: string }[] = [
  { value: 'open', label: 'Offen' },
  { value: 'application', label: 'Bewerbung' },
  { value: 'closed', label: 'Geschlossen' },
]

function recruitingBadgeClass(status: RecruitmentStatus): string {
  if (status === 'application') return 'text-amber-400 bg-amber-500/15 border border-amber-500/30'
  if (status === 'closed') return 'text-muted bg-border/30 border border-border'
  return 'text-green-400 bg-green-500/15 border border-green-500/30'
}

interface ParticipantManagerProps {
  tournamentId: number
  replacementsOpen: boolean
  teamSize: number
  benchSlots: number
  teams: Team[]
  signups: TournamentSignup[]
  soloOnly: boolean
}

function captainLabel(team: Team): string {
  const captain = team.members.find((member) => member.discord_id === team.captain_discord_id)
  return captain ? playerName(captain.discord_name) : 'noch keiner gesetzt'
}

export default function ParticipantManager({
  tournamentId,
  replacementsOpen,
  teamSize,
  benchSlots,
  teams,
  signups,
  soloOnly,
}: ParticipantManagerProps) {
  const { user } = useAuth()
  const addMemberMutation = useAddMember(tournamentId)
  const deleteTeamMutation = useDeleteAdminTeam()
  const removeMemberMutation = useRemoveAdminTeamMember()
  const lineupMutation = useSetAdminMemberLineup()
  const capacity = teamSize + benchSlots
  const recruitingMutation = useSetAdminRecruitingStatus(tournamentId)

  const [replacementTeam, setReplacementTeam] = useState<Team | null>(null)
  const [replacementDiscordId, setReplacementDiscordId] = useState('')
  const [replacementDiscordName, setReplacementDiscordName] = useState('')
  const [feedback, setFeedback] = useState('')

  const [selectedTeamId, setSelectedTeamId] = useState('')
  const [selectedMemberId, setSelectedMemberId] = useState('')
  const canAddReplacementPlayers = user?.is_admin === true
  const showDiscordIds = user?.is_admin === true

  const error = latestActionError([
    addMemberMutation,
    deleteTeamMutation,
    removeMemberMutation,
    lineupMutation,
    recruitingMutation,
  ])

  const isBusy =
    addMemberMutation.isPending ||
    deleteTeamMutation.isPending ||
    removeMemberMutation.isPending ||
    lineupMutation.isPending ||
    recruitingMutation.isPending

  const handleDeleteTeam = (teamId: number, teamName: string) => {
    if (!window.confirm(`Team "${teamName}" wirklich löschen?`)) return
    deleteTeamMutation.mutate(
      { tournamentId, teamId },
      { onSuccess: () => setFeedback('Team wurde gelöscht.') }
    )
  }

  const handleRemoveMember = (teamId: number, member: TeamMember) => {
    if (!window.confirm(`${playerName(member.discord_name)} aus dem Team entfernen?`)) return
    removeMemberMutation.mutate(
      { tournamentId, teamId, discordId: member.discord_id },
      { onSuccess: () => setFeedback('Spieler wurde aus dem Team entfernt.') }
    )
  }

  const handleSwap = (teamId: number, member: TeamMember, partnerDiscordId: string) => {
    if (!partnerDiscordId) return
    lineupMutation.mutate(
      { tournamentId, teamId, discordId: member.discord_id, isBench: false, swapDiscordId: partnerDiscordId },
      { onSuccess: () => setFeedback('Spieler wurden getauscht.') }
    )
  }

  const handleLineup = (teamId: number, member: TeamMember) => {
    lineupMutation.mutate(
      { tournamentId, teamId, discordId: member.discord_id, isBench: !member.is_bench },
      { onSuccess: () => setFeedback(member.is_bench ? 'Spieler steht jetzt in der Startaufstellung.' : 'Spieler sitzt jetzt auf der Ersatzbank.') }
    )
  }

  const handleAddReplacement = () => {
    if (!replacementTeam || !replacementDiscordId.trim() || !replacementDiscordName.trim()) return
    addMemberMutation.mutate(
      {
        teamId: replacementTeam.id,
        discordId: replacementDiscordId.trim(),
        discordName: replacementDiscordName.trim(),
      },
      {
        onSuccess: () => {
          setFeedback('Ersatzspieler wurde hinzugefügt.')
          setReplacementTeam(null)
          setReplacementDiscordId('')
          setReplacementDiscordName('')
        },
      }
    )
  }

  return (
    <div className="space-y-6">
      {user?.is_admin && teamSize > 1 && (
        <SoloBalancePanel
          key={tournamentId}
          tournamentId={tournamentId}
          teamSize={teamSize}
          signupCount={signups.length}
          teams={teams}
        />
      )}
      <Card className="p-6 space-y-4">
        <label className="block text-sm text-foreground" htmlFor="additional-team-actions">Team für weitere Aktionen auswählen</label>
        <select id="additional-team-actions" value={selectedTeamId} onChange={(event) => { setSelectedTeamId(event.target.value); setSelectedMemberId('') }}
          className="w-full rounded-lg border border-border bg-card p-2 text-foreground">
          <option value="">Team auswählen</option>
          {teams.map((team) => <option key={team.id} value={team.id}>{team.name}</option>)}
        </select>
        {feedback && (
          <div className="rounded-lg border border-green-500/20 bg-green-500/10 p-3 text-sm text-green-400">
            {feedback}
          </div>
        )}

        {error && (
          <div className="flex items-center gap-2 rounded-lg border border-red-500/20 bg-red-500/10 p-3 text-sm text-red-400">
            <AlertCircle size={16} />
            <span>{error instanceof Error ? error.message : 'Ein Fehler ist aufgetreten'}</span>
          </div>
        )}
      </Card>

      <div className="grid grid-cols-1 gap-4">
        {teams.filter((team) => String(team.id) === selectedTeamId).map((team) => (
          <Card key={team.id} className="p-5 space-y-4">
            <div className="flex flex-col gap-3">
              <div className="flex flex-col gap-2 sm:flex-row">
                <span className="flex-1 font-medium">{team.name}</span>
                <Button
                  variant="danger"
                  size="sm"
                  disabled={isBusy}
                  onClick={() => handleDeleteTeam(team.id, team.name)}
                >
                  <Trash2 size={14} />
                  Löschen
                </Button>
              </div>

              <div className="flex flex-wrap items-center gap-3 text-sm text-muted">
                <span>{starterCount(team.members)}/{teamSize} {benchSlots > 0 ? 'Stammspieler' : 'Mitglieder'}</span>
                {benchSlots > 0 && <span>{team.members.length - starterCount(team.members)}/{benchSlots} Ersatz</span>}
                <span>Captain: {captainLabel(team)}</span>
                {!soloOnly && (
                  <span className={`text-xs px-2 py-0.5 rounded-full font-medium ${recruitingBadgeClass(team.recruitment_status as RecruitmentStatus)}`}>
                    {RECRUITING_OPTIONS.find((o) => o.value === team.recruitment_status)?.label ?? team.recruitment_status}
                  </span>
                )}
                {team.has_pending_applications && (
                  <span className="text-xs px-2 py-0.5 rounded-full border border-amber-500/30 bg-amber-500/10 text-amber-400 font-medium">
                    Bewerbungen offen
                  </span>
                )}
              </div>

              {!soloOnly && (
              <div className="flex flex-col gap-1 sm:flex-row sm:items-center">
                <span className="text-xs text-muted">Recruiting:</span>
                <select
                  value={team.recruitment_status}
                  onChange={(event) =>
                    recruitingMutation.mutate({ teamId: team.id, status: event.target.value })
                  }
                  disabled={isBusy}
                  className="rounded-lg border border-border bg-card px-2 py-1 text-xs text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
                >
                  {RECRUITING_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>{opt.label}</option>
                  ))}
                </select>
              </div>
              )}

              {canAddReplacementPlayers && replacementsOpen && (
                <div>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={isBusy || team.members.length >= capacity}
                    onClick={() => {
                      addMemberMutation.reset()
                      setReplacementTeam(team)
                    }}
                  >
                    <UserPlus size={14} />
                    Spieler ersetzen
                  </Button>
                </div>
              )}

            </div>

            {team.members.length === 0 ? (
              <p className="text-sm text-muted">Dieses Team ist aktuell leer.</p>
            ) : (
              <div className="space-y-3">
                <label htmlFor="additional-member-actions" className="block text-sm text-muted">Spieler für Aufstellungs- und Ersatzaktionen</label>
                <select id="additional-member-actions" value={selectedMemberId} onChange={(event) => setSelectedMemberId(event.target.value)}
                  className="w-full rounded-lg border border-border bg-card p-2 text-foreground">
                  <option value="">Spieler auswählen</option>
                  {team.members.map((member) => <option key={member.discord_id} value={member.discord_id}>{playerName(member.discord_name)}</option>)}
                </select>
                {team.members.filter((member) => member.discord_id === selectedMemberId).map((member) => {
                  return (
                    <div key={member.discord_id} className="rounded-lg border border-border bg-background/60 p-3">
                      <div className="flex flex-col gap-3">
                        <div className="flex items-start justify-between gap-3">
                          <div className="min-w-0">
                            <div className="break-words font-medium text-foreground">{playerName(member.discord_name)}</div>
                            {showDiscordIds && <div className="text-xs text-muted">{member.discord_id}</div>}
                            <div className="text-xs text-muted">
                              {member.role === 'captain' ? 'Captain' : 'Mitglied'}
                              {member.is_bench ? ' · Ersatz' : ''}
                              {member.rank ? ` · ${member.rank}` : ''}
                              {member.rank_score ? ` · Score ${member.rank_score}` : ''}
                            </div>
                          </div>

                          <Button
                            variant="ghost"
                            size="sm"
                            disabled={isBusy}
                            onClick={() => handleRemoveMember(team.id, member)}
                          >
                            <UserMinus size={14} />
                            Entfernen
                          </Button>
                        </div>

                        {benchSlots > 0 && member.role !== 'captain' && (member.is_bench ? starterCount(team.members) < teamSize : team.members.length - starterCount(team.members) < benchSlots) && (
                          <Button
                            variant="ghost"
                            size="sm"
                            className="self-start"
                            disabled={isBusy}
                            onClick={() => handleLineup(team.id, member)}
                          >
                            {member.is_bench ? 'In die Startaufstellung' : 'Auf die Ersatzbank'}
                          </Button>
                        )}

                        {benchSlots > 0 && member.is_bench && starterCount(team.members) >= teamSize && (
                          <select
                            value=""
                            disabled={isBusy}
                            aria-label={`${playerName(member.discord_name)} einwechseln`}
                            onChange={(event) => handleSwap(team.id, member, event.target.value)}
                            className="self-start rounded-lg border border-border bg-card px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
                          >
                            <option value="">Tauschen mit …</option>
                            {team.members.filter((starter) => !starter.is_bench && starter.role !== 'captain').map((starter) => (
                              <option key={starter.discord_id} value={starter.discord_id}>
                                {playerName(starter.discord_name)}
                              </option>
                            ))}
                          </select>
                        )}

                      </div>
                    </div>
                  )
                })}
              </div>
            )}
          </Card>
        ))}
      </div>

      {replacementTeam && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 px-4">
          <div className="w-full max-w-md rounded-xl border border-border bg-card p-6 shadow-xl">
            <h3 className="text-lg font-semibold text-foreground">Ersatzspieler für {replacementTeam.name}</h3>
            <p className="mt-1 text-sm text-muted">
              Fügt einen Discord-User direkt zum Team hinzu. Falls das Team voll ist, entferne zuerst ein Mitglied.
            </p>

            <div className="mt-4 space-y-3">
              <input
                type="text"
                value={replacementDiscordId}
                onChange={(event) => setReplacementDiscordId(event.target.value)}
                placeholder="Discord ID"
                className="w-full rounded-lg border border-border bg-background px-3 py-2 text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
              />
              <input
                type="text"
                value={replacementDiscordName}
                onChange={(event) => setReplacementDiscordName(event.target.value)}
                placeholder="Discord Name"
                className="w-full rounded-lg border border-border bg-background px-3 py-2 text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
              />
            </div>

            {addMemberMutation.error && (
              <div role="alert" className="mt-4 flex items-start gap-2 rounded-lg border border-red-500/20 bg-red-500/10 p-3 text-sm text-red-400">
                <AlertCircle size={16} className="mt-0.5 shrink-0" />
                <span>{addMemberMutation.error instanceof Error ? addMemberMutation.error.message : 'Ein Fehler ist aufgetreten'}</span>
              </div>
            )}

            <div className="mt-5 flex justify-end gap-2">
              <Button
                variant="ghost"
                size="sm"
                disabled={isBusy}
                onClick={() => {
                  setReplacementTeam(null)
                  setReplacementDiscordId('')
                  setReplacementDiscordName('')
                }}
              >
                Abbrechen
              </Button>
              <Button
                variant="primary"
                size="sm"
                disabled={isBusy || !replacementDiscordId.trim() || !replacementDiscordName.trim()}
                onClick={handleAddReplacement}
              >
                {addMemberMutation.isPending ? 'Fügt hinzu...' : 'Ersatzspieler hinzufügen'}
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
