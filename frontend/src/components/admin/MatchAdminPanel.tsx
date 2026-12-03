import { useState } from 'react'
import Card from '@/components/ui/Card'
import Button from '@/components/ui/Button'
import ManualResultForm from '@/components/admin/ManualResultForm'
import DraftPanel from '@/components/admin/DraftPanel'
import FinishedMatchRow from '@/components/admin/FinishedMatchRow'
import {
  useCreateLobby,
  useFetchMatchResult,
  useLeaveLobby,
  useResetMatch,
  useSetManualMatchLobby,
  useDeliverMatchLobbyCode,
  useSetMatchStreamFlag,
  useStartMatch,
} from '@/hooks/useTournament'
import type { AdminBracketMatch as BracketMatch, AdminMatchGame as MatchGame, AutoLobbyNotice as AutoLobbyNoticeData, Team } from '@/types/tournament'
import AutoLobbyNotice from '@/components/admin/AutoLobbyNotice'
import {
  AlertCircle,
  Copy,
  DoorOpen,
  KeyRound,
  CheckCircle2,
  Play,
  Radio,
  RefreshCcw,
  Send,
  Swords,
} from 'lucide-react'
import { teamNameById } from '@/lib/teamName'
import { reachesMiniGroup } from '@/lib/miniGroupReach'
import { bracketStageTitle } from '@/lib/bracketStage'
import { LOBBY_CODE_NOT_DELIVERED, lobbyDeliveryMessage, lobbyResendMessage } from '@/lib/lobbyDelivery'

interface MatchAdminPanelProps {
  tournamentId: number
  matches: BracketMatch[]
  teams: Team[]
  onRefresh?: () => void
  allowManualOverride?: boolean
  allowResultReset?: boolean
  autoLobbyNotices?: AutoLobbyNoticeData[]
}

type ActionKey = 'create' | 'start' | 'result' | 'leave'
type MessageKind = 'success' | 'error'

interface ActiveAction {
  matchId: number
  action: ActionKey
}

interface MatchMessage {
  kind: MessageKind
  text: string
}

function formatDuration(seconds: number): string {
  const mins = Math.floor(seconds / 60)
  const secs = seconds % 60
  return `${mins}:${String(secs).padStart(2, '0')} min`
}

function teamName(teamId: number | null, teams: Team[]): string {
  if (teamId === null) return 'Offen'
  return teamNameById(teams, teamId)
}

function statusLabel(match: BracketMatch): string {
  switch (match.status) {
    case 'checkin':
      return 'Check-in'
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

function isTerminalMatch(match: BracketMatch): boolean {
  return ['completed', 'forfeit', 'cancelled'].includes(match.status)
}

function stageMatchCount(match: BracketMatch, matches: BracketMatch[]): number {
  return matches.filter((m) => m.bracket_type === match.bracket_type && m.round === match.round).length
}

function matchTitleIn(match: BracketMatch, matches: BracketMatch[]): string {
  const stage = bracketStageTitle(match, matches)
  return stageMatchCount(match, matches) > 1 ? `${stage} · Spiel ${match.position + 1}` : stage
}

export default function MatchAdminPanel({
  tournamentId,
  matches,
  teams,
  onRefresh,
  allowManualOverride = false,
  allowResultReset = false,
  autoLobbyNotices,
}: MatchAdminPanelProps) {
  const createLobbyMutation = useCreateLobby()
  const startMatchMutation = useStartMatch()
  const fetchResultMutation = useFetchMatchResult()
  const leaveLobbyMutation = useLeaveLobby()
  const resetMatchMutation = useResetMatch()
  const setManualLobbyMutation = useSetManualMatchLobby()
  const deliverCodeMutation = useDeliverMatchLobbyCode()
  const streamFlagMutation = useSetMatchStreamFlag(tournamentId)

  const [activeAction, setActiveAction] = useState<ActiveAction | null>(null)
  const [messages, setMessages] = useState<Record<number, MatchMessage>>({})
  const [copyFeedback, setCopyFeedback] = useState<Record<number, boolean>>({})
  const [manualCodes, setManualCodes] = useState<Record<number, string>>({})

  const [expanded, setExpanded] = useState<Record<number, boolean>>({})

  const actionableMatches = matches.filter((match) => match.team1_id !== null && match.team2_id !== null)
  const openMatches = actionableMatches.filter((match) => !isTerminalMatch(match))
  const finishedMatches = actionableMatches.filter(isTerminalMatch)
  const touchesMiniGroup = (match: BracketMatch) => reachesMiniGroup(match, matches)
  const matchTitle = (match: BracketMatch) => matchTitleIn(match, matches)

  if (actionableMatches.length === 0) {
    return (
      <Card className="p-5">
        <div className="flex items-center gap-2 text-muted">
          <Swords size={18} />
          <span>Keine Matches bereit, warte auf Gegner-Zuweisung.</span>
        </div>
      </Card>
    )
  }

  const isLocked = Boolean(activeAction)

  const getActiveActionType = (matchId: number): ActionKey | null => {
    if (!activeAction) return null
    return activeAction.matchId === matchId ? activeAction.action : null
  }

  const setMessage = (matchId: number, kind: MessageKind, text: string) => {
    setMessages((current) => ({ ...current, [matchId]: { kind, text } }))
  }

  const clearMessage = (matchId: number) => {
    setMessages((current) => {
      const next = { ...current }
      delete next[matchId]
      return next
    })
  }

  const handleRefresh = () => {
    onRefresh?.()
  }

  const handleResultSaved = (matchId: number, text: string) => {
    setMessage(matchId, 'success', text)
    handleRefresh()
  }

  const handleCreateLobby = async (matchId: number) => {
    if (isLocked) return
    setActiveAction({ matchId, action: 'create' })
    clearMessage(matchId)
    try {
      const result = await createLobbyMutation.mutateAsync({ tournamentId, matchId })
      const note = lobbyDeliveryMessage('Lobby erstellt und Party-Code gespeichert.', result.discord_channel_id)
      setMessage(matchId, note.kind, note.text)
      handleRefresh()
    } catch (err) {
      setMessage(
        matchId,
        'error',
        err instanceof Error ? err.message : 'Lobby konnte nicht erstellt werden'
      )
    } finally {
      setActiveAction(null)
    }
  }

  const handleStartMatch = async (matchId: number) => {
    if (isLocked) return
    setActiveAction({ matchId, action: 'start' })
    clearMessage(matchId)
    try {
      await startMatchMutation.mutateAsync({ tournamentId, matchId })
      setMessage(matchId, 'success', 'Match erfolgreich gestartet.')
      handleRefresh()
    } catch (err) {
      setMessage(
        matchId,
        'error',
        err instanceof Error ? err.message : 'Match konnte nicht gestartet werden'
      )
    } finally {
      setActiveAction(null)
    }
  }

  const handleFetchResult = async (matchId: number) => {
    if (isLocked) return
    setActiveAction({ matchId, action: 'result' })
    clearMessage(matchId)
    try {
      await fetchResultMutation.mutateAsync({ tournamentId, matchId })
      setMessage(matchId, 'success', 'Match-Ergebnis übernommen.')
      handleRefresh()
    } catch (err) {
      setMessage(
        matchId,
        'error',
        err instanceof Error ? err.message : 'Match-Ergebnis konnte nicht geladen werden'
      )
    } finally {
      setActiveAction(null)
    }
  }

  const handleLeaveLobby = async (matchId: number) => {
    if (isLocked) return
    setActiveAction({ matchId, action: 'leave' })
    clearMessage(matchId)
    try {
      await leaveLobbyMutation.mutateAsync({ tournamentId, matchId })
      setMessage(matchId, 'success', 'Bot hat die Lobby verlassen.')
      handleRefresh()
    } catch (err) {
      setMessage(
        matchId,
        'error',
        err instanceof Error ? err.message : 'Lobby konnte nicht verlassen werden'
      )
    } finally {
      setActiveAction(null)
    }
  }

  const handleResetMatch = async (match: BracketMatch) => {
    const matchId = match.id
    const withResult = match.status === 'completed'
    const question = withResult
      ? `Ergebnis von ${teamName(match.team1_id, teams)} vs ${teamName(match.team2_id, teams)} wirklich zurücksetzen? Der Sieger wird gelöscht und spätere Matches, in die dieses Ergebnis schon eingegangen ist, werden ebenfalls zurückgesetzt.`
      : 'Match wirklich zurücksetzen? Lobby-Daten und Match-Channel werden gelöscht.'
    if (isLocked || !window.confirm(question)) return
    setActiveAction({ matchId, action: 'leave' })
    clearMessage(matchId)
    try {
      await resetMatchMutation.mutateAsync({ tournamentId, matchId, force: withResult })
      setMessage(matchId, 'success', withResult ? 'Ergebnis wurde zurückgesetzt. Das Match ist wieder offen.' : 'Match wurde zurückgesetzt.')
      handleRefresh()
    } catch (err) {
      setMessage(matchId, 'error', err instanceof Error ? err.message : 'Match konnte nicht zurückgesetzt werden')
    } finally {
      setActiveAction(null)
    }
  }

  const handleSetManualLobby = async (matchId: number) => {
    if (isLocked) return
    const partyCode = manualCodes[matchId]?.trim()
    if (!partyCode) {
      setMessage(matchId, 'error', 'Bitte zuerst einen Party-Code eingeben.')
      return
    }
    setActiveAction({ matchId, action: 'create' })
    clearMessage(matchId)
    try {
      const result = await setManualLobbyMutation.mutateAsync({ tournamentId, matchId, partyCode })
      const note = lobbyDeliveryMessage('Party-Code wurde manuell gespeichert.', result.discord_channel_id)
      setMessage(matchId, note.kind, note.text)
      handleRefresh()
    } catch (err) {
      setMessage(matchId, 'error', err instanceof Error ? err.message : 'Party-Code konnte nicht gespeichert werden')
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
      const note = lobbyResendMessage(result.discord_channel_id)
      setMessage(matchId, note.kind, note.text)
    } catch (err) {
      setMessage(matchId, 'error', err instanceof Error ? err.message : LOBBY_CODE_NOT_DELIVERED)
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
      setMessage(matchId, 'error', 'Party-Code konnte nicht kopiert werden.')
    }
  }

  const toggleExpanded = (matchId: number) => {
    setExpanded((current) => ({ ...current, [matchId]: !current[matchId] }))
  }

  const openCorrection = (matchId: number) => {
    setExpanded((current) => ({ ...current, [matchId]: true }))
  }

  const canCorrect = (match: BracketMatch) => allowManualOverride && !touchesMiniGroup(match)

  const renderMessage = (match: BracketMatch) => {
    const message = messages[match.id]
    if (!message) return null
    return (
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
    )
  }

  const renderGames = (match: BracketMatch) => {
    if (!match.games || match.games.length === 0) return null
    return (
      <div className="border-t border-border pt-3">
        <p className="mb-2 text-xs font-medium uppercase tracking-wider text-muted">Spiele</p>
        <div className="flex flex-wrap gap-2">
          {match.games.map((game: MatchGame) => (
            <div
              key={game.id}
              className={`rounded-lg border px-3 py-2 text-xs ${
                game.status === 'completed'
                  ? 'border-green-500/20 bg-green-500/10 text-green-400'
                  : 'border-border bg-background text-muted'
              }`}
            >
              Spiel {game.game_number}
              {game.winner_team &&
                `: ${
                  game.winner_team === 1
                    ? teamName(match.team1_id, teams)
                    : teamName(match.team2_id, teams)
                } gewinnt`}
              {game.duration_s && ` (${Math.floor(game.duration_s / 60)}m)`}
            </div>
          ))}
        </div>
      </div>
    )
  }

  const renderStats = (match: BracketMatch) => {
    if (match.status !== 'completed' || !match.match_stats) return null
    try {
      const stats = JSON.parse(match.match_stats) as {
        players?: Array<{
          hero_id?: number
          kills?: number
          deaths?: number
          assists?: number
        }>
      }
      if (!stats.players?.length) return null
      return (
        <details className="border-t border-border pt-3">
          <summary className="cursor-pointer text-xs font-medium uppercase tracking-wider text-muted hover:text-foreground">
            Match-Stats anzeigen
          </summary>
          <div className="mt-2 overflow-x-auto">
            <table className="w-full text-xs">
              <thead>
                <tr className="text-left text-muted">
                  <th className="pb-1 pr-3">Hero ID</th>
                  <th className="pb-1 pr-3">K</th>
                  <th className="pb-1 pr-3">D</th>
                  <th className="pb-1">A</th>
                </tr>
              </thead>
              <tbody>
                {stats.players.map((player, index) => (
                  <tr key={index} className="border-t border-border/50 text-foreground">
                    <td className="py-1 pr-3">{player.hero_id ?? '-'}</td>
                    <td className="py-1 pr-3">{player.kills ?? '-'}</td>
                    <td className="py-1 pr-3">{player.deaths ?? '-'}</td>
                    <td className="py-1">{player.assists ?? '-'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </details>
      )
    } catch {
      return null
    }
  }

  const renderMatchMeta = (match: BracketMatch) => (
    <div className="flex flex-wrap items-center gap-3 text-xs text-muted">
      <span>Status: {statusLabel(match)}</span>
      <button
        type="button"
        disabled={streamFlagMutation.isPending}
        onClick={() =>
          streamFlagMutation.mutate(
            { matchId: match.id, onStream: !match.on_stream },
            { onError: (err) => setMessage(match.id, 'error', err.message) },
          )
        }
        title="Stream-Marker umschalten"
        className={`flex items-center gap-1 rounded-full px-2 py-0.5 transition-colors disabled:opacity-50 ${
          match.on_stream
            ? 'bg-primary/15 text-primary hover:bg-primary/25'
            : 'bg-muted/15 text-muted hover:bg-muted/25'
        }`}
      >
        <Radio size={11} />
        {match.on_stream ? 'Auf Stream' : 'Parallel'}
      </button>
      {match.deadlock_match_id && <span>Deadlock Match-ID: {match.deadlock_match_id}</span>}
      {match.match_duration_s !== null && <span>Dauer: {formatDuration(match.match_duration_s)}</span>}
    </div>
  )

  const renderOpenMatch = (match: BracketMatch) => {
    const activeActionType = getActiveActionType(match.id)
    const isBusy = isLocked
    const canCreateLobby = !match.steam_party_id && ['pending', 'checkin'].includes(match.status)
    const canStartMatch = match.status === 'lobby_created' && Boolean(match.steam_party_id)
    const canFetchResult = match.status === 'in_progress' && (Boolean(match.deadlock_match_id) || Boolean(match.steam_party_id))
    const canLeaveLobby =
      ['lobby_created', 'in_progress'].includes(match.status) && Boolean(match.steam_party_id)

    return (
      <Card key={match.id} className="p-5 space-y-4 border-primary/30">
        <div className="flex flex-col gap-3 lg:flex-row lg:items-start lg:justify-between">
          <div className="space-y-2">
            <div className="flex items-center gap-2 text-sm text-primary">
              <Swords size={16} />
              <span>{matchTitle(match)}</span>
            </div>
            <h3 className="text-lg font-semibold text-foreground break-words">
              {teamName(match.team1_id, teams)} vs {teamName(match.team2_id, teams)}
            </h3>
            {(match.series_wins_team1 + match.series_wins_team2) > 0 && (
              <div className="text-sm font-medium text-foreground">
                Serie: {teamName(match.team1_id, teams)} {match.series_wins_team1} : {match.series_wins_team2} {teamName(match.team2_id, teams)}
              </div>
            )}
            {renderMatchMeta(match)}
          </div>

          {match.party_code && (
            <div className="min-w-[220px] rounded-xl border border-primary/20 bg-primary/10 px-4 py-3">
              <div className="flex items-center gap-2 text-xs uppercase tracking-wider text-primary/80">
                <KeyRound size={14} />
                Party-Code
              </div>
              <div className="mt-2 text-2xl font-bold tracking-[0.2em] text-foreground">
                {match.party_code}
              </div>
              <Button
                variant="secondary"
                size="sm"
                className="mt-3 w-full"
                onClick={() => void handleCopyCode(match.id, match.party_code!)}
              >
                <Copy size={14} />
                {copyFeedback[match.id] ? 'Kopiert' : 'Code kopieren'}
              </Button>
              {['lobby_created', 'in_progress'].includes(match.status) && (
                <Button
                  variant="secondary"
                  size="sm"
                  className="mt-2 w-full"
                  disabled={isBusy}
                  onClick={() => void handleDeliverCode(match.id)}
                >
                  <Send size={14} />
                  Code an Teams senden
                </Button>
              )}
            </div>
          )}
        </div>

        {renderMessage(match)}

        {touchesMiniGroup(match) && (
          <p className="text-sm text-amber-200">
            Dieses Ergebnis bestimmt die Mini-Gruppe und lässt sich nach dem Speichern nicht mehr ändern.
          </p>
        )}

        <ManualResultForm
          tournamentId={tournamentId}
          match={match}
          teams={teams}
          onSuccess={(text) => handleResultSaved(match.id, text)}
        />

        <div className="space-y-3 border-t border-border pt-4">
          <p className="text-xs font-medium uppercase tracking-wider text-muted">Lobby</p>
          {canCreateLobby && (
            <AutoLobbyNotice notices={autoLobbyNotices} kind="bracket" matchId={match.id} />
          )}
          <div className="flex flex-wrap gap-2">
            {canCreateLobby && (
              <Button
                variant="primary"
                size="sm"
                disabled={isBusy}
                onClick={() => void handleCreateLobby(match.id)}
              >
                <Radio size={14} />
                {activeActionType === 'create' ? 'Lobby wird erstellt...' : 'Lobby erstellen'}
              </Button>
            )}

            {canStartMatch && (
              <Button
                variant="primary"
                size="sm"
                disabled={isBusy}
                onClick={() => void handleStartMatch(match.id)}
              >
                <Play size={14} />
                {activeActionType === 'start' ? "Los geht's..." : "Los geht's"}
              </Button>
            )}

            {canFetchResult && (
              <Button
                variant="secondary"
                size="sm"
                disabled={isBusy}
                onClick={() => void handleFetchResult(match.id)}
              >
                <RefreshCcw size={14} />
                {activeActionType === 'result' ? 'Ergebnis wird geladen...' : 'Ergebnis abrufen'}
              </Button>
            )}

            {canLeaveLobby && (
              <Button
                variant="ghost"
                size="sm"
                disabled={isBusy}
                onClick={() => void handleLeaveLobby(match.id)}
              >
                <DoorOpen size={14} />
                {activeActionType === 'leave' ? 'Lobby wird verlassen...' : 'Lobby verlassen'}
              </Button>
            )}

            <Button
              variant="ghost"
              size="sm"
              disabled={isBusy}
              onClick={() => void handleResetMatch(match)}
            >
              <RefreshCcw size={14} />
              Match zurücksetzen
            </Button>
          </div>

          {!match.steam_party_id && (
            <div className="grid gap-2 sm:grid-cols-[1fr_auto]">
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
                disabled={isBusy}
                onClick={() => void handleSetManualLobby(match.id)}
              >
                Code speichern
              </Button>
            </div>
          )}

          {!match.steam_party_id && (
            <div className="rounded-lg border border-amber-500/20 bg-amber-500/10 p-3 text-xs text-amber-300">
              Dieses Match kann auch ohne Bot-Lobby gespielt werden. Den Sieger trägst du dann oben unter „Ergebnis eintragen“ ein.
            </div>
          )}
        </div>

        {renderGames(match)}

        <DraftPanel
          matchId={match.id}
          team1Name={teamName(match.team1_id, teams)}
          team2Name={teamName(match.team2_id, teams)}
        />
      </Card>
    )
  }

  const renderFinishedMatch = (match: BracketMatch) => {
    const correctable = canCorrect(match)
    const canResetResult = allowResultReset && match.status === 'completed' && !touchesMiniGroup(match)
    const series = match.series_wins_team1 + match.series_wins_team2 > 0
    const winnerSide = match.winner_id === null ? null : match.winner_id === match.team1_id ? 1 : match.winner_id === match.team2_id ? 2 : null

    return (
      <FinishedMatchRow
        key={match.id}
        title={matchTitle(match)}
        team1Name={teamName(match.team1_id, teams)}
        team2Name={teamName(match.team2_id, teams)}
        winnerSide={winnerSide}
        score={series ? `${match.series_wins_team1} : ${match.series_wins_team2}` : null}
        statusText={statusLabel(match)}
        expanded={Boolean(expanded[match.id])}
        onToggle={() => toggleExpanded(match.id)}
        onCorrect={correctable ? () => openCorrection(match.id) : undefined}
        notice={renderMessage(match)}
      >
        {correctable && (
          <ManualResultForm
            tournamentId={tournamentId}
            match={match}
            teams={teams}
            onSuccess={(text) => handleResultSaved(match.id, text)}
            allowOverride
          />
        )}

        {canResetResult && (
          <div className="flex flex-wrap items-center gap-3">
            <Button
              variant="ghost"
              size="sm"
              disabled={isLocked}
              onClick={() => void handleResetMatch(match)}
            >
              <RefreshCcw size={14} />
              Ergebnis zurücksetzen
            </Button>
            <span className="text-xs text-muted">Das Match wird wieder offen und kann neu gespielt werden.</span>
          </div>
        )}

        {allowManualOverride && touchesMiniGroup(match) && (
          <p className="text-sm text-muted">
            Ergebnisse rund um die Mini-Gruppe lassen sich nachträglich nicht korrigieren.
          </p>
        )}

        {renderMatchMeta(match)}
        {renderGames(match)}
        {renderStats(match)}
      </FinishedMatchRow>
    )
  }

  return (
    <div className="space-y-6">
      {openMatches.length > 0 ? (
        <section className="space-y-4">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-primary">
            Offene Matches ({openMatches.length})
          </h3>
          {openMatches.map(renderOpenMatch)}
        </section>
      ) : (
        <Card className="p-5">
          <div className="flex items-center gap-2 text-muted">
            <CheckCircle2 size={18} className="text-success" />
            <span>{finishedMatches.some(canCorrect) ? 'Gerade ist kein Match offen. Abgeschlossene Ergebnisse kannst du unten korrigieren.' : 'Gerade ist kein Match offen.'}</span>
          </div>
        </Card>
      )}

      {finishedMatches.length > 0 && (
        <section className="space-y-3">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-muted">
            Abgeschlossene Matches ({finishedMatches.length})
          </h3>
          {finishedMatches.map(renderFinishedMatch)}
        </section>
      )}
    </div>
  )
}
