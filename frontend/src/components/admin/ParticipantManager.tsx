import { useMemo, useState } from 'react'
import SoloBalancePanel from '@/components/admin/SoloBalancePanel'
import { latestActionError } from '@/lib/latestError'
import Card from '@/components/ui/Card'
import Button from '@/components/ui/Button'
import { useAuth } from '@/hooks/useAuth'
import {
  useAddMember,
  useAssignSignupToAdminTeam,
  useChangeAdminCaptain,
  useCreateAdminTeam,
  useDeleteAdminSignup,
  useDeleteAdminTeam,
  useMoveAdminTeamMember,
  useRemoveAdminTeamMember,
  useRenameAdminTeam,
  useSetAdminRecruitingStatus,
} from '@/hooks/useTournament'
import type { Team, TeamMember, TournamentSignup, RecruitmentStatus } from '@/types/tournament'
import {
  AlertCircle,
  ArrowRightLeft,
  Crown,
  Plus,
  Trash2,
  UserMinus,
  UserPlus,
  Users,
} from 'lucide-react'
import { playerName } from '@/lib/playerName'
import { pluralize } from '@/lib/countLabel'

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
  teams,
  signups,
  soloOnly,
}: ParticipantManagerProps) {
  const { user } = useAuth()
  const addMemberMutation = useAddMember(tournamentId)
  const createTeamMutation = useCreateAdminTeam()
  const renameTeamMutation = useRenameAdminTeam()
  const deleteTeamMutation = useDeleteAdminTeam()
  const changeCaptainMutation = useChangeAdminCaptain()
  const removeMemberMutation = useRemoveAdminTeamMember()
  const moveMemberMutation = useMoveAdminTeamMember()
  const assignSignupMutation = useAssignSignupToAdminTeam()
  const deleteSignupMutation = useDeleteAdminSignup()
  const recruitingMutation = useSetAdminRecruitingStatus(tournamentId)

  const [newTeamName, setNewTeamName] = useState('')
  const [renameValues, setRenameValues] = useState<Record<number, string>>({})
  const [moveTargets, setMoveTargets] = useState<Record<string, string>>({})
  const [signupTargets, setSignupTargets] = useState<Record<number, string>>({})
  const [replacementTeam, setReplacementTeam] = useState<Team | null>(null)
  const [replacementDiscordId, setReplacementDiscordId] = useState('')
  const [replacementDiscordName, setReplacementDiscordName] = useState('')
  const [feedback, setFeedback] = useState('')

  const pendingSignups = useMemo(
    () => signups.filter((signup) => signup.team_id === null),
    [signups]
  )
  const canAddReplacementPlayers = user?.is_admin === true
  const showDiscordIds = user?.is_admin === true

  const error = latestActionError([
    addMemberMutation,
    createTeamMutation,
    renameTeamMutation,
    deleteTeamMutation,
    changeCaptainMutation,
    removeMemberMutation,
    moveMemberMutation,
    assignSignupMutation,
    deleteSignupMutation,
    recruitingMutation,
  ])

  const isBusy =
    addMemberMutation.isPending ||
    createTeamMutation.isPending ||
    renameTeamMutation.isPending ||
    deleteTeamMutation.isPending ||
    changeCaptainMutation.isPending ||
    removeMemberMutation.isPending ||
    moveMemberMutation.isPending ||
    assignSignupMutation.isPending ||
    deleteSignupMutation.isPending ||
    recruitingMutation.isPending

  const handleCreateTeam = () => {
    if (!newTeamName.trim()) return
    createTeamMutation.mutate(
      { tournamentId, name: newTeamName.trim() },
      {
        onSuccess: () => {
          setFeedback('Team wurde erstellt.')
          setNewTeamName('')
        },
      }
    )
  }

  const handleRenameTeam = (teamId: number) => {
    const name = renameValues[teamId]?.trim()
    if (!name) return
    renameTeamMutation.mutate(
      { tournamentId, teamId, name },
      { onSuccess: () => setFeedback('Teamname gespeichert.') }
    )
  }

  const handleDeleteTeam = (teamId: number, teamName: string) => {
    if (!window.confirm(`Team "${teamName}" wirklich löschen?`)) return
    deleteTeamMutation.mutate(
      { tournamentId, teamId },
      { onSuccess: () => setFeedback('Team wurde gelöscht.') }
    )
  }

  const handleChangeCaptain = (teamId: number, discordId: string) => {
    changeCaptainMutation.mutate(
      { tournamentId, teamId, discordId },
      { onSuccess: () => setFeedback('Captain wurde aktualisiert.') }
    )
  }

  const handleRemoveMember = (teamId: number, member: TeamMember) => {
    if (!window.confirm(`${playerName(member.discord_name)} aus dem Team entfernen?`)) return
    removeMemberMutation.mutate(
      { tournamentId, teamId, discordId: member.discord_id },
      { onSuccess: () => setFeedback('Spieler wurde aus dem Team entfernt.') }
    )
  }

  const handleMoveMember = (fromTeamId: number, member: TeamMember) => {
    const key = `${fromTeamId}:${member.discord_id}`
    const targetTeamId = Number(moveTargets[key])
    if (!targetTeamId) return
    moveMemberMutation.mutate(
      {
        tournamentId,
        targetTeamId,
        data: { from_team_id: fromTeamId, discord_id: member.discord_id },
      },
      {
        onSuccess: () => {
          setFeedback('Spieler wurde verschoben.')
          setMoveTargets((current) => ({ ...current, [key]: '' }))
        },
      }
    )
  }

  const handleAssignSignup = (signupId: number) => {
    const teamId = Number(signupTargets[signupId])
    if (!teamId) return
    assignSignupMutation.mutate(
      { tournamentId, teamId, signupId },
      {
        onSuccess: () => {
          setFeedback('Solo-Anmeldung wurde einem Team zugewiesen.')
          setSignupTargets((current) => ({ ...current, [signupId]: '' }))
        },
      }
    )
  }

  const handleDeleteSignup = (signupId: number, label: string) => {
    if (!window.confirm(`Solo-Anmeldung von ${label} löschen?`)) return
    deleteSignupMutation.mutate(
      { tournamentId, signupId },
      { onSuccess: () => setFeedback('Solo-Anmeldung wurde gelöscht.') }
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
        <div className="flex items-center gap-2">
          <Users size={18} className="text-primary" />
          <h2 className="text-lg font-semibold text-foreground">Teams & Teilnehmer</h2>
        </div>
        <p className="text-sm text-muted">
          Teams erstellen, Spieler verschieben, Captains setzen und offene Solo-Anmeldungen zuweisen.
        </p>
        {canAddReplacementPlayers && replacementsOpen && (
          <p className="text-sm text-muted">
            Ersatzspieler werden direkt über die jeweilige Teamkarte hinzugefügt.
          </p>
        )}

        <div className="flex flex-col gap-2 sm:flex-row">
          <input
            type="text"
            value={newTeamName}
            onChange={(event) => setNewTeamName(event.target.value)}
            placeholder="Neues Team anlegen..."
            className="min-w-0 flex-1 rounded-lg border border-border bg-background px-3 py-2 text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
          />
          <Button variant="primary" size="sm" disabled={isBusy || !newTeamName.trim()} onClick={handleCreateTeam}>
            <Plus size={14} />
            {createTeamMutation.isPending ? 'Erstellt...' : 'Team erstellen'}
          </Button>
        </div>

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

      <div className="dl-roster grid min-w-0 items-start gap-5 xl:grid-cols-[minmax(300px,0.9fr)_minmax(0,2.1fr)]" data-testid="teilnehmer-arbeitsflaeche">
        <section className="min-w-0 xl:sticky xl:top-20 xl:self-start xl:max-h-[calc(100vh-6rem)] xl:overflow-y-auto" aria-label="Solo-Spieler">
          <div className="dl-roster__pool min-w-0 p-4 transition-all duration-300 sm:p-5">
            <div className="relative z-10 p-5">
            <div className="flex items-center justify-between gap-3 border-b border-primary/25 pb-3">
              <div>
                <div className="text-[11px] font-bold uppercase tracking-[0.22em] text-primary">Spielerpool</div>
                <h3 className="ddc-occult-title mt-1 text-lg text-foreground">Solo-Spieler</h3>
                <p className="mt-1 text-xs text-muted">{pendingSignups.length} ohne Team</p>
              </div>
              <span className="rounded border border-primary/40 bg-primary/10 px-3 py-1 font-mono text-xl font-bold text-primary" aria-label={`${pendingSignups.length} Solo-Spieler`}>
                {pendingSignups.length}
              </span>
            </div>

        {pendingSignups.length === 0 ? (
          <p className="text-sm text-muted">Keine offenen Solo-Anmeldungen vorhanden.</p>
        ) : (
          <div className="space-y-3">
            {pendingSignups.map((signup) => (
              <div key={signup.id} className="rounded-xl border border-border bg-background/60 p-4">
                <div className="flex flex-col gap-3">
                  <div className="min-w-0 space-y-1">
                    <div className="wrap-anywhere font-medium text-foreground">{playerName(signup.discord_name)}</div>
                    {showDiscordIds && <div className="text-xs text-muted">{signup.discord_id}</div>}
                    <div className="text-xs text-muted">
                      {signup.rank ? `${signup.rank} · Score ${signup.rank_score}` : `Score ${signup.rank_score}`}
                    </div>
                  </div>

                  <div className="flex flex-wrap gap-2">
                    <select
                      value={signupTargets[signup.id] ?? ''}
                      onChange={(event) => setSignupTargets((current) => ({ ...current, [signup.id]: event.target.value }))}
                      className="w-full min-w-0 rounded-lg border border-border bg-card px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
                    >
                      <option value="">Team wählen...</option>
                      {teams
                        .filter((team) => team.members.length < teamSize)
                        .map((team) => (
                          <option key={team.id} value={team.id}>
                            {team.name} ({team.members.length}/{teamSize})
                          </option>
                        ))}
                    </select>
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={isBusy || !signupTargets[signup.id]}
                      onClick={() => handleAssignSignup(signup.id)}
                    >
                      <UserPlus size={14} />
                      Zuweisen
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={isBusy}
                      onClick={() => handleDeleteSignup(signup.id, playerName(signup.discord_name))}
                    >
                      <Trash2 size={14} />
                      Entfernen
                    </Button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
            </div>
          </div>
        </section>

        <section className="min-w-0 space-y-3" aria-label="Teams und Mitglieder">
          <div className="flex flex-wrap items-end justify-between gap-2 border-b border-primary/25 pb-3">
            <div>
              <div className="text-[11px] font-bold uppercase tracking-[0.22em] text-primary">Aufstellung</div>
              <h3 className="ddc-occult-title mt-1 text-lg text-foreground">Teams und Kader</h3>
            </div>
            <span className="text-sm text-muted">{pluralize(teams.length, 'Team', 'Teams')} · {teams.reduce((sum, team) => sum + team.members.length, 0)} Spieler</span>
          </div>
          {teams.length === 0 && <p className="rounded border border-dashed border-primary/30 p-5 text-sm text-muted">Noch keine Teams angelegt.</p>}
          <div className="grid min-w-0 gap-4 2xl:grid-cols-2">
            {teams.map((team) => (
              <div key={team.id} className="dl-roster__team min-w-0 p-4 transition-all duration-300 sm:p-5">
                <div className="relative z-10 p-5">
            <div className="flex flex-col gap-3">
              <div className="flex flex-col gap-2 sm:flex-row">
                <input
                  type="text"
                  value={renameValues[team.id] ?? team.name}
                  onChange={(event) =>
                    setRenameValues((current) => ({ ...current, [team.id]: event.target.value }))
                  }
                  className="min-w-0 flex-1 rounded-lg border border-border bg-background px-3 py-2 text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
                />
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={isBusy || !(renameValues[team.id] ?? '').trim()}
                  onClick={() => handleRenameTeam(team.id)}
                >
                  Speichern
                </Button>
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
                <span className="font-mono font-bold text-primary">{team.members.length}/{teamSize} Mitglieder</span>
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

              <div className="rounded-md border border-primary/25 bg-background/60 p-3">
                <div className="mb-2 flex items-center justify-between">
                  <span className="text-[11px] font-bold uppercase tracking-[0.18em] text-primary">Kader auf einen Blick</span>
                  <span className="text-xs text-muted">{Math.max(0, teamSize - team.members.length)} frei</span>
                </div>
                <ul className="grid gap-1.5 sm:grid-cols-2">
                  {team.members.map((member) => (
                    <li key={member.discord_id} className="flex min-w-0 items-center gap-2 rounded border border-white/10 bg-white/[0.025] px-2.5 py-2">
                      {member.discord_id === team.captain_discord_id
                        ? <Crown size={13} aria-label="Captain" className="shrink-0 text-primary" />
                        : <Users size={13} aria-hidden="true" className="shrink-0 text-muted" />}
                      <span className="min-w-0 flex-1 truncate text-sm text-foreground" title={playerName(member.discord_name)}>{playerName(member.discord_name)}</span>
                      <span className="max-w-[7rem] min-w-0 shrink-0 truncate text-[11px] text-muted" title={member.rank || 'Kein Rang'}>{member.rank || '—'}</span>
                    </li>
                  ))}
                  {team.members.length === 0 && <li className="text-sm text-muted">Noch keine Mitglieder.</li>}
                </ul>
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
                    disabled={isBusy || team.members.length >= teamSize}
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

              {team.members.length > 0 && (
                <div className="flex flex-col gap-2 sm:flex-row sm:items-center">
                  <div className="flex shrink-0 items-center gap-2 text-sm text-muted">
                    <Crown size={14} />
                    <span>Captain wechseln</span>
                  </div>
                  <select
                    value={team.captain_discord_id}
                    onChange={(event) => handleChangeCaptain(team.id, event.target.value)}
                    className="w-full min-w-0 sm:flex-1 rounded-lg border border-border bg-card px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
                  >
                    {team.members.map((member) => (
                      <option key={member.discord_id} value={member.discord_id}>
                        {playerName(member.discord_name)}
                      </option>
                    ))}
                  </select>
                </div>
              )}
            </div>

            {team.members.length === 0 ? (
              <p className="text-sm text-muted">Dieses Team ist aktuell leer.</p>
            ) : (
              <div className="space-y-3">
                {team.members.map((member) => {
                  const moveKey = `${team.id}:${member.discord_id}`
                  const availableTargets = teams.filter(
                    (candidate) => candidate.id !== team.id && candidate.members.length < teamSize
                  )

                  return (
                    <div key={member.discord_id} className="rounded-lg border border-border bg-background/60 p-3">
                      <div className="flex flex-col gap-3">
                        <div className="flex items-start justify-between gap-3">
                          <div className="min-w-0">
                            <div className="wrap-anywhere font-medium text-foreground">{playerName(member.discord_name)}</div>
                            {showDiscordIds && <div className="text-xs text-muted">{member.discord_id}</div>}
                            <div className="text-xs text-muted">
                              {member.role === 'captain' ? 'Captain' : 'Mitglied'}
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

                        {availableTargets.length > 0 && (
                          <div className="flex flex-col gap-2 sm:flex-row">
                            <select
                              value={moveTargets[moveKey] ?? ''}
                              onChange={(event) =>
                                setMoveTargets((current) => ({ ...current, [moveKey]: event.target.value }))
                              }
                              className="min-w-0 flex-1 rounded-lg border border-border bg-card px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
                            >
                              <option value="">In anderes Team verschieben...</option>
                              {availableTargets.map((candidate) => (
                                <option key={candidate.id} value={candidate.id}>
                                  {candidate.name} ({candidate.members.length}/{teamSize})
                                </option>
                              ))}
                            </select>
                            <Button
                              variant="secondary"
                              size="sm"
                              disabled={isBusy || !moveTargets[moveKey]}
                              onClick={() => handleMoveMember(team.id, member)}
                            >
                              <ArrowRightLeft size={14} />
                              Verschieben
                            </Button>
                          </div>
                        )}
                      </div>
                    </div>
                  )
                })}
              </div>
            )}
                </div>
              </div>
            ))}
          </div>
        </section>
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
