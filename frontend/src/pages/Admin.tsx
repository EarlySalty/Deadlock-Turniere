import { useEffect, useMemo, useRef, useState } from 'react'
import {
  useAdminTournament,
  useAdminTournaments,
  useDeleteTournament,
} from '@/hooks/useTournament'
import ActionError from '@/components/ui/ActionError'
import Card from '@/components/ui/Card'
import Badge from '@/components/ui/Badge'
import Button from '@/components/ui/Button'
import LoadingSpinner from '@/components/ui/LoadingSpinner'
import CreateTournamentForm from '@/components/admin/CreateTournamentForm'
import TournamentManager from '@/components/admin/TournamentManager'
import TeamBuilderPanel from '@/components/admin/TeamBuilderPanel'
import { ParticipantMarksContext } from '@/components/admin/participantMarksContext'
import AdminWorkflowPanel from '@/components/admin/AdminWorkflowPanel'
import {
  CollapsedTournamentRow,
  TournamentSidebar,
  TournamentSummaryCard,
} from '@/components/admin/TournamentOverview'
import { sortByStart } from '@/lib/adminTournaments'
import CheckinManager from '@/components/admin/CheckinManager'
import MatchAdminPanel from '@/components/admin/MatchAdminPanel'
import MatchEventPanel from '@/components/admin/MatchEventPanel'
import GroupMatchAdminPanel from '@/components/admin/GroupMatchAdminPanel'
import VoiceChannelPanel from '@/components/admin/VoiceChannelPanel'
import TournamentCasterPanel from '@/components/admin/TournamentCasterPanel'
import ArchivedTournamentView from '@/components/admin/ArchivedTournamentView'
import {
  templateFromTournament,
  type CreateTemplate,
} from '@/components/admin/settings/createFormValues'
import TestModePanel from '@/components/admin/TestModePanel'
import AutomatikPanel from '@/components/admin/automatik/AutomatikPanel'
import ObserverPanel from '@/components/admin/ObserverPanel'
import { AUTOMATIK_COPY } from '@/components/admin/automatik/copy'
import Leitstand from '@/components/admin/Leitstand'
import AdminPhaseNav from '@/components/admin/AdminPhaseNav'
import { defaultPhaseFor, type AdminPhase } from '@/components/admin/adminPhase'
import GroupStandings from '@/components/groups/GroupStandings'
import GroupMatchList from '@/components/groups/GroupMatchList'
import LeaguePlanPanel from '@/components/admin/LeaguePlanPanel'
import { LEAGUE_LABEL, isLeague } from '@/lib/league'
import BracketView from '@/components/bracket/BracketView'
import MiniGroupPanel from '@/components/bracket/MiniGroupPanel'
import AutoLobbyButton from '@/components/admin/AutoLobbyButton'
import { effectiveBracketFormat } from '@/lib/bracketFormat'
import { bracketHasResults, isPugTournament } from '@/lib/adminWorkflow'
import SoloBalancePanel from '@/components/admin/SoloBalancePanel'
import CaptainPickBoard from '@/components/tournament/CaptainPickBoard'
import { effectiveFormation, isSingleMatch } from '@/lib/pugSettings'
import { useAuth } from '@/hooks/useAuth'
import {
  Archive,
  CalendarClock,
  CheckCircle,
  Crosshair,
  FlaskConical,
  Plus,
  Radio,
  Sparkles,
  Trash2,
  Trophy,
} from 'lucide-react'

type AdminMode = 'live' | 'archive' | 'test' | 'automatik' | 'observer'

const MODE_TABS: { key: AdminMode; label: string; icon: typeof Trophy }[] = [
  { key: 'live', label: 'Live', icon: Radio },
  { key: 'archive', label: 'Archiv', icon: Archive },
  { key: 'test', label: 'Test-Modus', icon: FlaskConical },
  { key: 'automatik', label: AUTOMATIK_COPY.tabLabel, icon: CalendarClock },
  { key: 'observer', label: 'Observer', icon: Crosshair },
]

type AdminNotice = { tournamentId: number; text: string; writtenAt: number; status: string | null }

function newNotice(tournamentId: number, text: string): AdminNotice {
  return { tournamentId, text, writtenAt: Date.now(), status: null }
}

function noticeText(notice: AdminNotice | null, detail: { id: number; status: string } | undefined): string {
  if (!notice || !detail || notice.tournamentId !== detail.id) return ''
  return notice.status === null || notice.status === detail.status ? notice.text : ''
}

function settleNotice(
  notice: AdminNotice | null,
  detail: { id: number; status: string } | undefined,
  detailUpdatedAt: number,
): AdminNotice | null {
  if (!notice || !detail || notice.tournamentId !== detail.id) return notice
  if (notice.status === null) {
    return detailUpdatedAt > notice.writtenAt ? { ...notice, status: detail.status } : notice
  }
  return notice.status === detail.status ? notice : null
}

export default function Admin() {
  const { data: tournaments, isLoading, isError: tournamentsError, refetch: refetchTournaments } = useAdminTournaments()
  const [adminMode, setAdminMode] = useState<AdminMode>('live')
  const [selectedLiveId, setSelectedLiveId] = useState<number | null>(null)
  const [selectedArchiveId, setSelectedArchiveId] = useState<number | null>(null)
  const [showCreateForm, setShowCreateForm] = useState(false)
  const [createTemplate, setCreateTemplate] = useState<CreateTemplate | null>(null)
  const [createFormKey, setCreateFormKey] = useState(0)
  const [activePhase, setActivePhase] = useState<AdminPhase | null>(null)
  const [finishedLiveId, setFinishedLiveId] = useState<number | null>(null)
  const [liveNotice, setLiveNotice] = useState<AdminNotice | null>(null)
  const { user } = useAuth()
  const [managerNotice, setManagerNotice] = useState<AdminNotice | null>(null)
  const [removedNotice, setRemovedNotice] = useState('')
  const deleteMutation = useDeleteTournament()

  const liveTournaments = useMemo(
    () =>
      sortByStart(
        (tournaments ?? []).filter(
          (t) =>
            ['draft', 'registration', 'checkin', 'group_phase', 'bracket'].includes(t.status) ||
            (t.id === finishedLiveId && t.status === 'completed'),
        ),
      ).sort((a, b) => Number(a.is_test) - Number(b.is_test)),
    [tournaments, finishedLiveId],
  )
  const archivedTournaments = useMemo(
    () =>
      (tournaments ?? []).filter(
        (t) => ['completed', 'archived'].includes(t.status) && !t.is_test,
      ),
    [tournaments],
  )

  const liveSelectedId =
    (selectedLiveId && liveTournaments.some((t) => t.id === selectedLiveId)
      ? selectedLiveId
      : liveTournaments[0]?.id) ?? null
  const selectedSummary = liveTournaments.find((t) => t.id === liveSelectedId) ?? null
  const otherLiveTournaments = liveTournaments.filter((t) => t.id !== liveSelectedId)
  const archiveSelectedId =
    selectedArchiveId && archivedTournaments.some((t) => t.id === selectedArchiveId)
      ? selectedArchiveId
      : null

  const {
    data: liveDetail,
    isLoading: loadingLiveDetail,
    error: liveDetailError,
    refetch: refetchLiveDetail,
    dataUpdatedAt: liveDetailUpdatedAt,
  } = useAdminTournament(adminMode === 'live' && liveSelectedId ? liveSelectedId : 0)

  const { data: archiveDetail, isLoading: loadingArchiveDetail } = useAdminTournament(
    adminMode === 'archive' && archiveSelectedId ? archiveSelectedId : 0,
  )

  const participantMarks = useMemo(
    () => ({
      guestIds: new Set(liveDetail?.guest_ids ?? []),
      duplicateNameIds: new Set(liveDetail?.duplicate_name_ids ?? []),
    }),
    [liveDetail?.guest_ids, liveDetail?.duplicate_name_ids],
  )
  const hasGroups = Boolean(liveDetail?.groups.some((g) => g.matches.length > 0))
  const hasBracket = Boolean(liveDetail?.bracket_matches.length)
  const liveLeague = isLeague(liveDetail?.tournament_mode)
  const liveSingleMatch = liveDetail ? isSingleMatch(liveDetail) : false

  const phaseKey = useRef<string | null>(null)
  const liveManagerNotice = noticeText(managerNotice, liveDetail)
  const topNotice =
    activePhase !== 'setup' && liveManagerNotice ? liveManagerNotice : noticeText(liveNotice, liveDetail)

  const settledLiveNotice = settleNotice(liveNotice, liveDetail, liveDetailUpdatedAt)
  if (settledLiveNotice !== liveNotice) setLiveNotice(settledLiveNotice)
  const settledManagerNotice = settleNotice(managerNotice, liveDetail, liveDetailUpdatedAt)
  if (settledManagerNotice !== managerNotice) setManagerNotice(settledManagerNotice)

  useEffect(() => {
    if (!liveDetail) {
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setActivePhase(null)
      return
    }
    const key = `${liveDetail.id}:${liveDetail.status}`
    const switched = phaseKey.current !== key
    phaseKey.current = key
    setActivePhase((current) => {
      const fallback = defaultPhaseFor(liveDetail.status, hasGroups, hasBracket)
      return switched ? fallback : current ?? fallback
    })
  }, [liveDetail, hasGroups, hasBracket])

  if (isLoading) return <LoadingSpinner />
  if (tournamentsError && !tournaments) {
    return (
      <Card className="space-y-4 p-6">
        <h1 className="text-lg font-semibold text-foreground">Turnier-Verwaltung nicht erreichbar</h1>
        <p className="text-sm text-muted">Die Turnierliste konnte nicht geladen werden. Bitte die Verbindung prüfen und erneut versuchen.</p>
        <Button variant="secondary" size="sm" onClick={() => void refetchTournaments()}>
          Erneut laden
        </Button>
      </Card>
    )
  }

  const teamCount = liveDetail?.teams.length ?? 0
  const playerCount =
    liveDetail?.teams.reduce((sum, t) => sum + t.members.length, 0) ?? 0
  const matchCount =
    (liveDetail?.bracket_matches.length ?? 0) +
    (liveDetail?.groups.reduce((sum, g) => sum + g.matches.length, 0) ?? 0)
  const groupMatchesStarted = liveDetail
    ? liveDetail.groups.some((g) =>
        g.matches.some(
          (m) => m.status !== 'pending' || m.winner_id !== null || m.played_at !== null,
        ),
      )
    : false
  const canChangeTournamentMode = liveDetail
    ? liveDetail.status === 'draft' ||
      liveDetail.status === 'checkin' ||
      (liveDetail.status === 'group_phase' && !groupMatchesStarted)
    : false
  const canManageParticipants = liveDetail
    ? ['draft', 'registration', 'checkin', 'group_phase', 'bracket'].includes(
        liveDetail.status,
      )
    : false
  const allowManualOverride = liveDetail
    ? ['bracket', 'completed', 'archived'].includes(liveDetail.status)
    : false
  const allowResultReset = liveDetail?.status === 'bracket'
  const openBracketMatches =
    liveDetail?.bracket_matches.filter(
      (m) => !['completed', 'forfeit', 'cancelled'].includes(m.status),
    ) ?? []
  const currentBracketMatchId = openBracketMatches[0]?.id ?? null

  const handleDeleteArchived = (id: number, name: string) => {
    if (!window.confirm(`Turnier "${name}" endgültig löschen?`)) return
    deleteMutation.mutate(id)
    if (selectedArchiveId === id) setSelectedArchiveId(null)
  }

  const openCreateForm = (template: CreateTemplate | null) => {
    setCreateTemplate(template)
    setCreateFormKey((key) => key + 1)
    setShowCreateForm(true)
    setAdminMode('live')
    setRemovedNotice('')
  }

  const handleSelectLive = (id: number) => {
    setSelectedLiveId(id)
    setShowCreateForm(false)
    setRemovedNotice('')
    window.scrollTo({ top: 0, behavior: 'smooth' })
  }

  return (
    <div className="space-y-6">
      <header className="flex flex-col gap-2 border-b border-primary/30 pb-4">
        <h1 className="font-display text-3xl font-black uppercase tracking-wide text-foreground">Turnier-Verwaltung</h1>
        <p className="text-sm text-muted">
          Live-Turniere steuern, Archiv einsehen oder im Test-Modus trockene Probeläufe
          fahren.
        </p>
      </header>

      <div role="tablist" className="flex flex-wrap gap-1 border-b border-border">
        {MODE_TABS.map((tab) => {
          const Icon = tab.icon
          const isActive = adminMode === tab.key
          const count =
            tab.key === 'live'
              ? liveTournaments.length
              : tab.key === 'archive'
                ? archivedTournaments.length
                : tab.key === 'test'
                  ? (tournaments ?? []).filter((t) => t.is_test).length
                  : 0
          return (
            <button
              key={tab.key}
              role="tab"
              aria-selected={isActive}
              onClick={() => {
                setAdminMode(tab.key)
                setRemovedNotice('')
              }}
              className={`flex items-center gap-2 border-b-2 px-4 py-2.5 text-sm font-medium transition-colors ${
                isActive
                  ? 'border-primary text-primary'
                  : 'border-transparent text-muted hover:text-foreground'
              }`}
            >
              <Icon size={14} />
              {tab.label}
              <span
                className={`rounded-full px-2 py-0.5 text-[10px] ${
                  isActive ? 'bg-primary/20 text-primary' : 'bg-muted/20 text-muted'
                }`}
              >
                {count}
              </span>
            </button>
          )
        })}
      </div>

      {adminMode === 'live' && (
        <div className="grid min-w-0 grid-cols-1 gap-6 lg:grid-cols-[300px_minmax(0,1fr)]">
          <aside className="lg:sticky lg:top-20 lg:self-start lg:max-h-[calc(100vh-6rem)] lg:overflow-y-auto">
            <TournamentSidebar
              tournaments={liveTournaments}
              selectedId={liveSelectedId}
              creating={showCreateForm}
              onSelect={handleSelectLive}
              onCreate={() => openCreateForm(null)}
            />
          </aside>

          <main className="min-w-0 space-y-6">
            {removedNotice && !showCreateForm && (
              <div
                role="status"
                className="flex items-center gap-2 rounded-lg border border-green-500/20 bg-green-500/10 p-3 text-sm text-green-400"
              >
                <CheckCircle size={16} className="shrink-0" />
                <span>{removedNotice}</span>
              </div>
            )}
            {showCreateForm ? (
              <section className="space-y-3">
                <div className="flex items-center justify-between">
                  <h2 className="flex items-center gap-2 text-lg font-semibold text-foreground">
                    <Sparkles size={18} className="text-primary" />
                    Neues Turnier anlegen
                  </h2>
                  <button
                    type="button"
                    onClick={() => setShowCreateForm(false)}
                    className="text-xs text-muted hover:text-foreground"
                  >
                    Abbrechen
                  </button>
                </div>
                <CreateTournamentForm
                  key={createFormKey}
                  template={createTemplate ?? undefined}
                  onCreated={(created) => {
                    handleSelectLive(created.id)
                    setManagerNotice(null)
                    setLiveNotice(
                      newNotice(
                        created.id,
                        `Turnier „${created.name}“ angelegt. Als Nächstes Termine und Regeln prüfen und die Anmeldung starten.`,
                      ),
                    )
                  }}
                />
              </section>
            ) : loadingLiveDetail && liveSelectedId ? (
              <section role="status" className="min-w-0 space-y-5" aria-label="Turnierdetails laden">
                {selectedSummary && <TournamentSummaryCard tournament={selectedSummary} />}
                <div className="grid gap-5 lg:grid-cols-[185px_minmax(0,1fr)]">
                  <div className="space-y-3">
                    <div className="h-12 animate-pulse bg-white/5" />
                    <div className="h-12 animate-pulse bg-white/5" />
                    <div className="h-12 animate-pulse bg-white/5" />
                  </div>
                  <div className="space-y-4">
                    <div className="h-20 animate-pulse bg-white/5" />
                    <div className="h-48 animate-pulse bg-white/5" />
                  </div>
                </div>
                <p className="text-sm text-muted">Turnierdetails werden geladen …</p>
              </section>
            ) : liveDetail && activePhase ? (
              <>
                {topNotice && (
                  <div
                    role="status"
                    className="flex items-center gap-2 rounded-lg border border-green-500/20 bg-green-500/10 p-3 text-sm text-green-400"
                  >
                    <Trophy size={16} className="shrink-0" />
                    <span>{topNotice}</span>
                  </div>
                )}
                {selectedSummary && <TournamentSummaryCard tournament={selectedSummary} />}
                <AdminWorkflowPanel
                  tournament={liveDetail}
                  hasGroups={hasGroups}
                  hasBracket={hasBracket}
                  activePhase={activePhase}
                  onNavigate={setActivePhase}
                />
                <AdminPhaseNav
                  status={liveDetail.status}
                  hasGroups={hasGroups}
                  hasBracket={hasBracket}
                  league={liveLeague}
                  activePhase={activePhase}
                  onChange={setActivePhase}
                />

                <div className="min-w-0 space-y-5">
                    {(liveDetail.status === 'group_phase' ||
                      liveDetail.status === 'bracket') && (
                      <Leitstand tournamentId={liveDetail.id} />
                    )}

                    {activePhase === 'setup' && (
                      <TournamentManager
                        key={`${liveDetail.id}-${liveDetail.updated_at}`}
                        tournament={liveDetail}
                        teamCount={teamCount}
                        playerCount={playerCount}
                        matchCount={matchCount}
                        canChangeTournamentMode={canChangeTournamentMode}
                        bracketHasResults={bracketHasResults(liveDetail)}
                        openBracketMatches={openBracketMatches.length}
                        onFinished={() => {
                          setFinishedLiveId(liveDetail.id)
                          setLiveNotice(
                            newNotice(liveDetail.id, 'Turnier abgeschlossen. Ergebnisse und Platzierungen sind gespeichert.'),
                          )
                        }}
                        onRemoved={(notice) => {
                          setLiveNotice(null)
                          setManagerNotice(null)
                          setFinishedLiveId(null)
                          setRemovedNotice(notice)
                        }}
                        successMessage={liveManagerNotice}
                        onSuccessMessage={(text) => {
                          setLiveNotice(null)
                          setManagerNotice(newNotice(liveDetail.id, text))
                        }}
                      />
                    )}

                    {activePhase === 'participants' && canManageParticipants && (
                      <ParticipantMarksContext.Provider value={participantMarks}>
                        {effectiveFormation(liveDetail) === 'captain_pick' && liveDetail.status === 'checkin' && (
                          <CaptainPickBoard
                            tournamentId={liveDetail.id}
                            enabled
                            readOnly
                            adminNote="Solange gewählt wird, entstehen die Teams aus den Picks. Ändere sie im Team-Builder erst nach dem letzten Pick."
                          />
                        )}
                        <TeamBuilderPanel
                          key={liveDetail.id}
                          tournamentId={liveDetail.id}
                          teamSize={liveDetail.team_size}
                          benchSlots={liveDetail.bench_slots ?? 0}
                          teams={liveDetail.teams}
                          signups={liveDetail.signups}
                          checkedInIds={liveDetail.checked_in_ids}
                          canAddPlayers={liveDetail.registration_open}
                          replacementsOpen={liveDetail.replacements_open}
                          soloOnly={liveDetail.invite_mode === 'solo_only'}
                        />
                      </ParticipantMarksContext.Provider>
                    )}

                    {activePhase === 'checkin' && liveDetail.status === 'checkin' && (
                      <ParticipantMarksContext.Provider value={participantMarks}>
                        {effectiveFormation(liveDetail) === 'captain_pick' && (
                          <CaptainPickBoard
                            tournamentId={liveDetail.id}
                            enabled
                            readOnly
                            adminNote="Die Captains wählen auf der Turnierseite oder in Discord. Läuft die Zeit ab, wählt der Bot."
                          />
                        )}
                        {isPugTournament(liveDetail) && effectiveFormation(liveDetail) !== 'captain_pick' && liveDetail.team_size > 1 && user?.is_admin && (
                          <SoloBalancePanel
                            key={liveDetail.id}
                            tournamentId={liveDetail.id}
                            teamSize={liveDetail.team_size}
                            signupCount={liveDetail.signups.length}
                            teams={liveDetail.teams}
                          />
                        )}
                        {isPugTournament(liveDetail) && effectiveFormation(liveDetail) !== 'captain_pick' && liveDetail.team_size > 1 && !user?.is_admin && (
                          <p className="rounded-lg border border-border bg-card px-4 py-3 text-sm text-muted">
                            „Teams ausgleichen“ darf nur ein Admin. Du kannst die Teams selbst im Team-Builder unter „Teilnehmer“ bauen und danach das Turnier starten.
                          </p>
                        )}
                        <CheckinManager
                          tournamentId={liveDetail.id}
                          teamSize={liveDetail.team_size}
                          teams={liveDetail.teams}
                          signups={liveDetail.signups}
                          league={liveLeague}
                          formation={effectiveFormation(liveDetail)}
                          onStatusChanged={(text) => {
                            setManagerNotice(null)
                            setLiveNotice(newNotice(liveDetail.id, text))
                          }}
                        />
                      </ParticipantMarksContext.Provider>
                    )}

                    {activePhase === 'group_phase' && hasGroups && liveLeague && (
                      <section className="space-y-4">
                        <header>
                          <h2 className="text-lg font-semibold text-foreground">{LEAGUE_LABEL}</h2>
                          <p className="mt-1 text-sm text-muted">
                            Tabelle und Spielplan. Kein Bracket: am Ende entscheidet die Tabelle.
                          </p>
                        </header>
                        <GroupStandings groups={liveDetail.groups} teams={liveDetail.teams} league />
                        {liveDetail.status === 'group_phase' ? (
                          <LeaguePlanPanel
                            tournamentId={liveDetail.id}
                            groups={liveDetail.groups}
                            teams={liveDetail.teams}
                            autoLobby={liveDetail.auto_lobby_enabled}
                            countsForLeaderboard={!liveDetail.exclude_from_leaderboard}
                            onRefresh={() => void refetchLiveDetail()}
                            autoLobbyNotices={liveDetail.auto_lobby_notices}
                          />
                        ) : (
                          <GroupMatchList groups={liveDetail.groups} teams={liveDetail.teams} league />
                        )}
                      </section>
                    )}

                    {activePhase === 'group_phase' && hasGroups && !liveLeague && (
                      <section className="space-y-4">
                        <header>
                          <h2 className="text-lg font-semibold text-foreground">Gruppenphase</h2>
                          <p className="mt-1 text-sm text-muted">
                            Tabellen einsehen, Gruppenspiele steuern und fehlende Ergebnisse
                            nachtragen.
                          </p>
                        </header>
                        <GroupStandings groups={liveDetail.groups} teams={liveDetail.teams} qualifiersPerGroup={liveDetail.qualifiers_per_group} admin />
                        <GroupMatchAdminPanel
                          tournamentId={liveDetail.id}
                          groups={liveDetail.groups}
                          teams={liveDetail.teams}
                          onRefresh={() => void refetchLiveDetail()}
                          autoLobbyNotices={liveDetail.auto_lobby_notices}
                        />
                      </section>
                    )}

                    {activePhase === 'bracket' && hasBracket && (
                      <section className="space-y-4">
                        <header>
                          <h2 className="text-lg font-semibold text-foreground">{liveSingleMatch ? 'Match' : 'Matches'}</h2>
                          {!liveSingleMatch && (
                            <p className="mt-1 text-sm text-muted">
                              {effectiveBracketFormat(liveDetail) === 'double_elimination'
                                ? 'Bracket-Übersicht und Match-Steuerung. Winner-Bracket läuft auf Stream, Loser-Bracket parallel.'
                                : 'Bracket-Übersicht und Match-Steuerung im K.-o.-System.'}
                            </p>
                          )}
                        </header>
                        <AutoLobbyButton
                          tournamentId={liveDetail.id}
                          enabled={liveDetail.auto_lobby_enabled}
                        />
                        {!liveSingleMatch && liveDetail.mini_groups.length > 0 && (
                          <MiniGroupPanel
                            miniGroups={liveDetail.mini_groups}
                            matches={liveDetail.bracket_matches}
                            teams={liveDetail.teams}
                          />
                        )}
                        {!liveSingleMatch && (
                          <BracketView
                            matches={liveDetail.bracket_matches}
                            teams={liveDetail.teams}
                            format={effectiveBracketFormat(liveDetail)}
                            miniGroups={liveDetail.mini_groups}
                          />
                        )}
                        <MatchAdminPanel
                          tournamentId={liveDetail.id}
                          matches={liveDetail.bracket_matches}
                          teams={liveDetail.teams}
                          onRefresh={() => void refetchLiveDetail()}
                          allowManualOverride={allowManualOverride}
                          allowResultReset={allowResultReset}
                          autoLobbyNotices={liveDetail.auto_lobby_notices}
                        />
                        <details className="rounded-xl border border-border bg-card">
                          <summary className="cursor-pointer px-4 py-3 text-sm font-medium text-foreground/85">
                            Match-Events (erweitert)
                          </summary>
                          <div className="border-t border-border p-4">
                            <MatchEventPanel
                              tournamentId={liveDetail.id}
                              matches={liveDetail.bracket_matches}
                              teams={liveDetail.teams}
                              onRefresh={() => void refetchLiveDetail()}
                            />
                          </div>
                        </details>
                      </section>
                    )}

                    {activePhase === 'voice' && (
                      <section className="space-y-4">
                        <header>
                          <h2 className="text-lg font-semibold text-foreground">
                            Voice & Caster
                          </h2>
                          <p className="mt-1 text-sm text-muted">
                            Caster-Liste fürs gesamte Turnier pflegen und Voice-Channel-Splits
                            für laufende Matches steuern.
                          </p>
                        </header>
                        <TournamentCasterPanel tournamentId={liveDetail.id} />
                        {hasBracket && (
                          <VoiceChannelPanel
                            tournamentId={liveDetail.id}
                            currentMatchId={currentBracketMatchId}
                          />
                        )}
                      </section>
                    )}
                </div>
                {otherLiveTournaments.length > 0 && (
                  <section className="space-y-2">
                    <h2 className="text-xs font-semibold uppercase tracking-wider text-muted">
                      Weitere geplante Turniere
                    </h2>
                    {otherLiveTournaments.map((t) => (
                      <CollapsedTournamentRow key={t.id} tournament={t} onSelect={handleSelectLive} />
                    ))}
                  </section>
                )}
              </>
            ) : liveDetailError && !liveDetail ? (
              <Card className="p-8 text-center">
                <p className="text-sm text-red-300">
                  Turnier konnte nicht geladen werden: {liveDetailError.message}
                </p>
              </Card>
            ) : liveTournaments.length === 0 ? (
              <Card className="p-8 text-center">
                <Trophy size={32} className="mx-auto mb-3 text-muted" />
                <p className="text-muted">Gerade ist kein Turnier geplant.</p>
                <Button variant="primary" size="sm" className="mt-4" onClick={() => openCreateForm(null)}>
                  <Plus size={14} />
                  Turnier erstellen
                </Button>
              </Card>
            ) : (
              <LoadingSpinner />
            )}
          </main>
        </div>
      )}

      {adminMode === 'archive' && (
        <div className="grid gap-6 lg:grid-cols-[320px_1fr]">
          <aside className="lg:sticky lg:top-20 lg:self-start lg:max-h-[calc(100vh-6rem)] lg:overflow-y-auto">
            <Card className="space-y-3 p-4">
              <h2 className="flex items-center gap-2 text-sm font-semibold uppercase tracking-wider text-muted">
                <Archive size={14} />
                Archiv ({archivedTournaments.length})
              </h2>
              <ActionError actions={[deleteMutation]} />
              {archivedTournaments.length === 0 ? (
                <p className="rounded-lg border border-dashed border-border px-3 py-4 text-center text-xs text-muted">
                  Keine archivierten Turniere
                </p>
              ) : (
                <ul className="space-y-2">
                  {archivedTournaments.map((t) => (
                    <li key={t.id}>
                      <div
                        className={`group rounded-lg border transition-colors ${
                          archiveSelectedId === t.id
                            ? 'border-primary/60 bg-primary/10'
                            : 'border-border hover:bg-card-hover'
                        }`}
                      >
                        <button
                          type="button"
                          onClick={() => setSelectedArchiveId(t.id)}
                          className="block w-full p-3 text-left"
                        >
                          <div className="min-w-0 truncate text-sm font-medium text-foreground" title={t.name}>
                            {t.name}
                          </div>
                          <div className="mt-1 flex items-center gap-2">
                            <Badge status={t.status} mode={t.tournament_mode} />
                            <span className="text-[10px] text-muted">
                              {new Date(t.created_at).toLocaleDateString('de-DE')}
                            </span>
                          </div>
                        </button>
                        <div className="border-t border-border/40 px-2 py-1.5 opacity-0 transition-opacity group-hover:opacity-100">
                          <button
                            type="button"
                            onClick={() => handleDeleteArchived(t.id, t.name)}
                            disabled={deleteMutation.isPending}
                            className="flex w-full items-center justify-center gap-1.5 rounded px-2 py-1 text-[11px] text-red-300 hover:bg-red-500/10 disabled:opacity-50"
                          >
                            <Trash2 size={11} />
                            Endgültig löschen
                          </button>
                        </div>
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </Card>
          </aside>

          <main className="min-w-0 space-y-6">
            {!archiveSelectedId ? (
              <Card className="p-8 text-center">
                <Archive size={32} className="mx-auto mb-3 text-muted" />
                <p className="text-muted">
                  Wähle links ein archiviertes Turnier, um Bracket, Teams und Caster-Liste
                  einzusehen. Nur lesen, keine Bearbeitung möglich.
                </p>
              </Card>
            ) : loadingArchiveDetail ? (
              <LoadingSpinner />
            ) : archiveDetail ? (
              <ArchivedTournamentView
                tournament={archiveDetail}
                onUseAsTemplate={() => openCreateForm(templateFromTournament(archiveDetail))}
              />
            ) : (
              <Card className="p-8 text-center">
                <p className="text-muted">Turnier konnte nicht geladen werden.</p>
              </Card>
            )}
          </main>
        </div>
      )}

      {adminMode === 'test' && <TestModePanel />}
      {adminMode === 'automatik' && <AutomatikPanel />}
      {adminMode === 'observer' && <ObserverPanel />}
    </div>
  )
}
