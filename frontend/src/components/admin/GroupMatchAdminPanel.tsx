import { useMemo, useState } from 'react'
import Card from '@/components/ui/Card'
import Button from '@/components/ui/Button'
import FinishedMatchRow from '@/components/admin/FinishedMatchRow'
import {
  useCreateGroupLobby,
  useFetchGroupMatchResult,
  useLeaveGroupLobby,
  useResetGroupMatch,
  useSetManualGroupMatchLobby,
  useDeliverGroupMatchLobbyCode,
  useStartGroupMatch,
  useSubmitMatchResult,
} from '@/hooks/useTournament'
import { formatRoundTime, leagueRounds } from '@/lib/league'
import type { AdminGroup as Group, AdminGroupMatch as GroupMatch, Team } from '@/types/tournament'
import {
  AlertCircle,
  CheckCircle2,
  Copy,
  DoorOpen,
  Gavel,
  KeyRound,
  Play,
  Radio,
  RefreshCcw,
  Send,
  Swords,
  Trophy,
} from 'lucide-react'
import { teamNameById } from '@/lib/teamName'
import { LOBBY_CODE_NOT_DELIVERED, lobbyDeliveryMessage, lobbyResendMessage } from '@/lib/lobbyDelivery'
import AutoLobbyNotice from '@/components/admin/AutoLobbyNotice'
import type { AutoLobbyNotice as AutoLobbyNoticeData } from '@/types/tournament'

interface GroupMatchAdminPanelProps {
  tournamentId: number
  groups: Group[]
  teams: Team[]
  onRefresh?: () => void
  league?: boolean
  autoLobbyNotices?: AutoLobbyNoticeData[]
}

function currentRoundOf(group: Group): number | null {
  return leagueRounds(group.matches).find((round) => round.openMatches > 0)?.round ?? null
}

type MatchMessage = {
  kind: 'success' | 'error'
  text: string
}

type ActiveAction = {
  matchId: number
  action: 'create' | 'start' | 'fetch' | 'leave'
}

function getTeamName(teamId: number, teams: Team[], group: Group): string {
  const groupedTeam = group.teams.find((team) => team.team_id === teamId)
  if (groupedTeam) return groupedTeam.team_name
  return teamNameById(teams, teamId)
}

function isTerminalStatus(status: string): boolean {
  return ['completed', 'forfeit', 'cancelled'].includes(status)
}

function openFirst(matches: GroupMatch[]): GroupMatch[] {
  return [...matches].sort((a, b) => Number(isTerminalStatus(a.status)) - Number(isTerminalStatus(b.status)))
}

function winnerSideOf(match: GroupMatch): 1 | 2 | null {
  if (match.winner_id === match.team1_id) return 1
  if (match.winner_id === match.team2_id) return 2
  return null
}

function getStatusLabel(status: string): string {
  switch (status) {
    case 'lobby_created':
      return 'Lobby erstellt'
    case 'in_progress':
      return 'Läuft'
    case 'completed':
      return 'Abgeschlossen'
    case 'forfeit':
      return 'Forfeit'
    case 'cancelled':
      return 'Abgesagt'
    default:
      return 'Ausstehend'
  }
}

function formatSchedule(value: string | null): string | null {
  if (!value) return null
  return new Date(value).toLocaleString('de-DE', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}

export default function GroupMatchAdminPanel({
  tournamentId,
  groups,
  teams,
  onRefresh,
  league = false,
  autoLobbyNotices,
}: GroupMatchAdminPanelProps) {
  const submitResultMutation = useSubmitMatchResult()
  const createLobbyMutation = useCreateGroupLobby()
  const startMatchMutation = useStartGroupMatch()
  const fetchResultMutation = useFetchGroupMatchResult()
  const leaveLobbyMutation = useLeaveGroupLobby()
  const resetMatchMutation = useResetGroupMatch()
  const setManualLobbyMutation = useSetManualGroupMatchLobby()
  const deliverCodeMutation = useDeliverGroupMatchLobbyCode()

  const [selectedWinners, setSelectedWinners] = useState<Record<number, number>>({})
  const [submittingMatchId, setSubmittingMatchId] = useState<number | null>(null)
  const [activeAction, setActiveAction] = useState<ActiveAction | null>(null)
  const [messages, setMessages] = useState<Record<number, MatchMessage>>({})
  const [copyFeedback, setCopyFeedback] = useState<Record<number, boolean>>({})
  const [manualCodes, setManualCodes] = useState<Record<number, string>>({})
  const [expanded, setExpanded] = useState<Record<number, boolean>>({})

  const groupsWithMatches = useMemo(
    () => groups.filter((group) => group.matches.length > 0),
    [groups],
  )

  if (groupsWithMatches.length === 0) {
    return (
      <Card className="p-5">
        <div className="flex items-center gap-2 text-muted">
          <Swords size={18} />
          <span>Keine Gruppenspiele vorhanden.</span>
        </div>
      </Card>
    )
  }

  const isLocked = submittingMatchId !== null || activeAction !== null

  const setMessage = (matchId: number, message: MatchMessage) => {
    setMessages((current) => ({ ...current, [matchId]: message }))
  }

  const clearMessage = (matchId: number) => {
    setMessages((current) => {
      const next = { ...current }
      delete next[matchId]
      return next
    })
  }

  const handleSubmit = async (matchId: number, chosenWinnerId?: number) => {
    const winnerId = chosenWinnerId ?? selectedWinners[matchId]
    if (!winnerId || isLocked) return

    setSubmittingMatchId(matchId)
    clearMessage(matchId)

    try {
      await submitResultMutation.mutateAsync({
        tournamentId,
        matchId,
        data: { winner_id: winnerId },
      })
      setMessage(matchId, { kind: 'success', text: 'Ergebnis gespeichert.' })
      setSelectedWinners((current) => {
        const next = { ...current }
        delete next[matchId]
        return next
      })
      onRefresh?.()
    } catch (error) {
      setMessage(matchId, {
        kind: 'error',
        text: error instanceof Error ? error.message : 'Ergebnis konnte nicht gespeichert werden',
      })
    } finally {
      setSubmittingMatchId(null)
    }
  }

  const handleAction = async (
    matchId: number,
    action: ActiveAction['action'],
  ) => {
    if (isLocked) return
    setActiveAction({ matchId, action })
    clearMessage(matchId)

    try {
      if (action === 'create') {
        const result = await createLobbyMutation.mutateAsync({ tournamentId, matchId })
        setMessage(
          matchId,
          lobbyDeliveryMessage(league ? 'Lobby wurde erstellt.' : 'Gruppen-Lobby wurde erstellt.', result.discord_channel_id),
        )
      } else if (action === 'start') {
        await startMatchMutation.mutateAsync({ tournamentId, matchId })
        setMessage(matchId, { kind: 'success', text: league ? 'Match wurde gestartet.' : 'Gruppen-Match wurde gestartet.' })
      } else if (action === 'fetch') {
        await fetchResultMutation.mutateAsync({ tournamentId, matchId })
        setMessage(matchId, { kind: 'success', text: 'Ergebnis wurde aus Deadlock übernommen.' })
      } else {
        await leaveLobbyMutation.mutateAsync({ tournamentId, matchId })
        setMessage(matchId, { kind: 'success', text: league ? 'Bot hat die Lobby verlassen.' : 'Bot hat die Gruppen-Lobby verlassen.' })
      }
      onRefresh?.()
    } catch (error) {
      setMessage(matchId, {
        kind: 'error',
        text: error instanceof Error ? error.message : 'Aktion konnte nicht ausgeführt werden',
      })
    } finally {
      setActiveAction(null)
    }
  }

  const handleCopyCode = async (matchId: number, partyCode: string) => {
    try {
      await navigator.clipboard.writeText(partyCode)
      setCopyFeedback((current) => ({ ...current, [matchId]: true }))
      window.setTimeout(() => {
        setCopyFeedback((current) => ({ ...current, [matchId]: false }))
      }, 1500)
    } catch {
      setMessage(matchId, { kind: 'error', text: 'Party-Code konnte nicht kopiert werden.' })
    }
  }

  const handleResetMatch = async (matchId: number) => {
    const confirmText = league
      ? 'Spiel wirklich zurücksetzen? Das Ergebnis wird gelöscht und die Tabelle neu berechnet.'
      : 'Gruppen-Match wirklich zurücksetzen?'
    if (isLocked || !window.confirm(confirmText)) return
    setActiveAction({ matchId, action: 'leave' })
    clearMessage(matchId)
    try {
      await resetMatchMutation.mutateAsync({ tournamentId, matchId })
      setMessage(matchId, { kind: 'success', text: league ? 'Spiel wurde zurückgesetzt.' : 'Gruppen-Match wurde zurückgesetzt.' })
      onRefresh?.()
    } catch (error) {
      setMessage(matchId, {
        kind: 'error',
        text: error instanceof Error ? error.message : 'Gruppen-Match konnte nicht zurückgesetzt werden',
      })
    } finally {
      setActiveAction(null)
    }
  }

  const handleDeliverCode = async (matchId: number) => {
    if (isLocked) return
    setActiveAction({ matchId, action: 'create' })
    clearMessage(matchId)
    try {
      const result = await deliverCodeMutation.mutateAsync({ tournamentId, matchId })
      setMessage(matchId, lobbyResendMessage(result.discord_channel_id))
    } catch (error) {
      setMessage(matchId, {
        kind: 'error',
        text: error instanceof Error ? error.message : LOBBY_CODE_NOT_DELIVERED,
      })
    } finally {
      setActiveAction(null)
    }
  }

  const handleSetManualLobby = async (matchId: number) => {
    if (isLocked) return
    const partyCode = manualCodes[matchId]?.trim()
    if (!partyCode) {
      setMessage(matchId, { kind: 'error', text: 'Bitte zuerst einen Party-Code eingeben.' })
      return
    }
    setActiveAction({ matchId, action: 'create' })
    clearMessage(matchId)
    try {
      const result = await setManualLobbyMutation.mutateAsync({ tournamentId, matchId, partyCode })
      setMessage(matchId, lobbyDeliveryMessage('Party-Code wurde manuell gespeichert.', result.discord_channel_id))
      onRefresh?.()
    } catch (error) {
      setMessage(matchId, {
        kind: 'error',
        text: error instanceof Error ? error.message : 'Party-Code konnte nicht gespeichert werden',
      })
    } finally {
      setActiveAction(null)
    }
  }

  const matchTitle = (group: Group, match: GroupMatch, siblings: GroupMatch[]) => {
    const number = siblings.findIndex((candidate) => candidate.id === match.id) + 1
    const label = league ? `Spiel ${number}` : `${group.name} · Spiel ${number}`
    return `${label} · Match #${match.id}`
  }

  const renderMatch = (group: Group, match: GroupMatch, isCurrentRound: boolean, siblings: GroupMatch[]) => {
  const team1Name = getTeamName(match.team1_id, teams, group)
  const team2Name = getTeamName(match.team2_id, teams, group)
  const winnerName = match.winner_id
    ? getTeamName(match.winner_id, teams, group)
    : null
  const message = messages[match.id]
  const isTerminal = isTerminalStatus(match.status)
  const title = matchTitle(group, match, siblings)
  const isSubmitting = submittingMatchId === match.id
  const currentAction = activeAction?.matchId === match.id ? activeAction.action : null
  const canCreateLobby = isCurrentRound && !match.steam_party_id && ['pending', 'checkin'].includes(match.status)
  const canStartMatch = match.status === 'lobby_created' && Boolean(match.steam_party_id)
  const canFetchResult = match.status === 'in_progress' && (Boolean(match.steam_party_id) || Boolean(match.deadlock_match_id))
  const canLeaveLobby = ['lobby_created', 'in_progress'].includes(match.status) && Boolean(match.steam_party_id)
  const canReset = league
    ? match.status !== 'pending' || match.winner_id !== null
    : !['completed', 'forfeit', 'cancelled'].includes(match.status)

  const header = (
      <div className="flex flex-col gap-2 md:flex-row md:items-center md:justify-between">
        <div>
          <div className="flex items-center gap-2 text-sm text-muted">
            <Gavel size={14} className="text-primary" />
            <span>{title}</span>
          </div>
          <h4 className="mt-1 text-base font-semibold text-foreground">
            {team1Name} vs {team2Name}
          </h4>
        </div>
        <div className="text-sm text-muted">
          Status: <span className="text-foreground">{getStatusLabel(match.status)}</span>
        </div>
      </div>
  )

  const details = (
    <>
      <div className="mt-3 flex flex-wrap gap-3 text-xs text-muted empty:hidden">
        {match.deadlock_match_id && <span>Deadlock Match-ID: {match.deadlock_match_id}</span>}
        {match.match_duration_s !== null && <span>Dauer: {Math.floor(match.match_duration_s / 60)}m</span>}
        {formatSchedule(match.scheduled_at) && <span>Termin: {formatSchedule(match.scheduled_at)}</span>}
      </div>

      {match.party_code && (
        <div className="mt-3 rounded-xl border border-primary/20 bg-primary/10 px-4 py-3">
          <div className="flex items-center gap-2 text-xs uppercase tracking-wider text-primary/80">
            <KeyRound size={14} />
            Party-Code
          </div>
          <div className="mt-2 text-xl font-bold tracking-[0.18em] text-foreground">
            {match.party_code}
          </div>
          <Button
            variant="secondary"
            size="sm"
            className="mt-3"
            onClick={() => void handleCopyCode(match.id, match.party_code!)}
          >
            <Copy size={14} />
            {copyFeedback[match.id] ? 'Kopiert' : 'Code kopieren'}
          </Button>
          {['lobby_created', 'in_progress'].includes(match.status) && (
            <Button
              variant="secondary"
              size="sm"
              className="mt-3 ml-2"
              disabled={isLocked || Boolean(activeAction)}
              onClick={() => void handleDeliverCode(match.id)}
            >
              <Send size={14} />
              Code an Teams senden
            </Button>
          )}
        </div>
      )}

      {winnerName && !isTerminal && (
        <p className="mt-3 text-sm text-success">
          Gewinner: <span className="font-semibold">{winnerName}</span>
        </p>
      )}

      {canCreateLobby && (
        <div className="mt-3 empty:hidden">
          <AutoLobbyNotice notices={autoLobbyNotices} kind="group" matchId={match.id} />
        </div>
      )}

      <div className="mt-4 flex flex-wrap gap-2 empty:hidden">
        {canCreateLobby && (
          <Button
            variant="primary"
            size="sm"
            disabled={isLocked}
            onClick={() => void handleAction(match.id, 'create')}
          >
            <Radio size={14} />
            {currentAction === 'create' ? 'Erstellt...' : 'Lobby erstellen'}
          </Button>
        )}
        {canStartMatch && (
          <Button
            variant="primary"
            size="sm"
            disabled={isLocked}
            onClick={() => void handleAction(match.id, 'start')}
          >
            <Play size={14} />
            {currentAction === 'start' ? 'Startet...' : 'Match starten'}
          </Button>
        )}
        {canFetchResult && (
          <Button
            variant="secondary"
            size="sm"
            disabled={isLocked}
            onClick={() => void handleAction(match.id, 'fetch')}
          >
            <RefreshCcw size={14} />
            {currentAction === 'fetch' ? 'Lädt...' : 'Ergebnis abrufen'}
          </Button>
        )}
        {canLeaveLobby && (
          <Button
            variant="ghost"
            size="sm"
            disabled={isLocked}
            onClick={() => void handleAction(match.id, 'leave')}
          >
            <DoorOpen size={14} />
            {currentAction === 'leave' ? 'Verlässt...' : 'Lobby verlassen'}
          </Button>
        )}
        {canReset && (
          <Button
            variant="ghost"
            size="sm"
            disabled={isLocked}
            onClick={() => void handleResetMatch(match.id)}
          >
            <RefreshCcw size={14} />
            Match zurücksetzen
          </Button>
        )}
      </div>

      {isCurrentRound && !match.steam_party_id && !isTerminal && (
        <div className="mt-3 grid gap-2 sm:grid-cols-[1fr_auto]">
          <input
            type="text"
            value={manualCodes[match.id] ?? ''}
            onChange={(event) => setManualCodes((current) => ({ ...current, [match.id]: event.target.value }))}
            placeholder="Manuellen Party-Code eintragen"
            className="w-full rounded-lg border border-border bg-background px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
          />
          <Button
            variant="secondary"
            size="sm"
            disabled={isLocked}
            onClick={() => void handleSetManualLobby(match.id)}
          >
            Code speichern
          </Button>
        </div>
      )}

      {league && (
          <div className="mt-4 flex flex-wrap gap-2">
            {[match.team1_id, match.team2_id]
              .filter((teamId) => teamId !== match.winner_id)
              .map((teamId) => {
                const name = teamId === match.team1_id ? team1Name : team2Name
                return (
                  <Button
                    key={teamId}
                    variant={isTerminal ? 'ghost' : 'secondary'}
                    size="sm"
                    className="max-w-full wrap-anywhere"
                    disabled={isLocked}
                    onClick={() => {
                      const correction = `Ergebnis korrigieren: ${name} hat gewonnen?`
                      if (!isTerminal || window.confirm(correction)) {
                        void handleSubmit(match.id, teamId)
                      }
                    }}
                  >
                    <Trophy size={14} />
                    {isTerminal ? `Korrigieren: ${name} gewinnt` : `${name} gewinnt`}
                  </Button>
                )
              })}
          </div>
        )}

      {!league && !isTerminal && (
        <div className="mt-4 space-y-3">
          <div className="space-y-2">
            <label className="flex items-center gap-2 text-sm text-foreground">
              <input
                type="radio"
                name={`group-winner-${match.id}`}
                checked={selectedWinners[match.id] === match.team1_id}
                onChange={() =>
                  setSelectedWinners((current) => ({ ...current, [match.id]: match.team1_id }))
                }
                className="accent-primary"
              />
              <span>{team1Name} gewonnen</span>
            </label>
            <label className="flex items-center gap-2 text-sm text-foreground">
              <input
                type="radio"
                name={`group-winner-${match.id}`}
                checked={selectedWinners[match.id] === match.team2_id}
                onChange={() =>
                  setSelectedWinners((current) => ({ ...current, [match.id]: match.team2_id }))
                }
                className="accent-primary"
              />
              <span>{team2Name} gewonnen</span>
            </label>
          </div>

          <Button
            variant="primary"
            size="sm"
            disabled={!selectedWinners[match.id] || isLocked}
            onClick={() => void handleSubmit(match.id)}
          >
            {isSubmitting ? 'Speichert...' : 'Ergebnis speichern'}
          </Button>
        </div>
      )}

    </>
  )

  const notice = message ? (
    <div
      className={`flex items-center gap-2 rounded-lg p-3 text-sm ${
        message.kind === 'error'
          ? 'border border-red-500/20 bg-red-500/10 text-red-400'
          : 'border border-green-500/20 bg-green-500/10 text-green-400'
      }`}
    >
      {message.kind === 'error' ? <AlertCircle size={16} /> : <CheckCircle2 size={16} />}
      <span>{message.text}</span>
    </div>
  ) : null

  if (isTerminal) {
    return (
      <FinishedMatchRow
        key={match.id}
        title={title}
        team1Name={team1Name}
        team2Name={team2Name}
        winnerSide={winnerSideOf(match)}
        score={null}
        statusText={getStatusLabel(match.status)}
        expanded={Boolean(expanded[match.id])}
        onToggle={() => setExpanded((current) => ({ ...current, [match.id]: !current[match.id] }))}
        onCorrect={league ? () => setExpanded((current) => ({ ...current, [match.id]: true })) : undefined}
        notice={notice}
      >
        {details}
        {!league && (
          <p className="text-sm text-muted">
            Gruppenergebnisse lassen sich nach dem Eintragen nicht mehr ändern.
          </p>
        )}
      </FinishedMatchRow>
    )
  }

  return (
    <div key={match.id} className="rounded-xl border border-primary/30 bg-background/60 p-4">
      {header}
      {details}
      {notice && <div className="mt-3">{notice}</div>}
    </div>
  )
  }

  return (
    <div className="grid min-w-0 grid-cols-1 gap-4">
      {groupsWithMatches.map((group) => (
        <Card key={group.id} className="p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div>
              <h3 className="text-lg font-semibold text-foreground">{league ? 'Spielplan' : group.name}</h3>
              <p className="mt-1 text-sm text-muted">
                {league
                  ? 'Sieger eintragen oder korrigieren. Lobbys gibt es für die aktuelle Runde.'
                  : 'Gruppen-Lobbys steuern, Ergebnisse abrufen oder manuell eintragen.'}
              </p>
            </div>
            <span className="text-xs text-muted">
              {group.matches.filter((match) => match.status === 'completed').length}/{group.matches.length} gespielt
            </span>
          </div>

          <div className="space-y-3">
            {league
              ? leagueRounds(group.matches).map((round) => (
                  <details
                    key={round.round}
                    open={round.round === currentRoundOf(group)}
                    className="rounded-xl border border-border bg-background/30"
                  >
                    <summary className="flex cursor-pointer flex-wrap items-center gap-x-3 gap-y-1 px-4 py-3 text-sm">
                      <span className="font-semibold text-foreground">Runde {round.round}</span>
                      <span className="text-muted">{formatRoundTime(round.scheduledAt)}</span>
                      <span className="ml-auto text-xs text-muted">
                        {round.matches.length - round.openMatches}/{round.matches.length} gewertet
                      </span>
                    </summary>
                    <div className="space-y-3 px-3 pb-3">
                      {openFirst(round.matches).map((match) =>
                        renderMatch(group, match, round.round === currentRoundOf(group), round.matches),
                      )}
                    </div>
                  </details>
                ))
              : openFirst(group.matches).map((match) => renderMatch(group, match, true, group.matches))}
          </div>
        </Card>
      ))}
    </div>
  )
}
