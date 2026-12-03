import { useEffect, useMemo, useState, type DragEvent } from 'react'
import { rankLabel } from '@/lib/rankLabel'
import { useQueryClient } from '@tanstack/react-query'
import { AlertCircle, Pencil, Plus, Save, Star, Trash2, Undo2, UserMinus, UserPlus, Users, X } from 'lucide-react'
import Card from '@/components/ui/Card'
import Button from '@/components/ui/Button'
import {
  EMPTY_EDITS,
  buildView,
  captainChanges,
  displayedCaptains,
  finalLocations,
  nameKey,
  pinCaptains,
  planSave,
  rebaseEdits,
  restoreTemporaryNames,
  serverTeamKey,
  snapshotOf,
  temporaryRenames,
  type BuilderEdits,
  type BuilderPlayer,
  type BuilderTeamView,
  type ServerSnapshot,
  type TemporaryRename,
} from '@/lib/teamBuilder'
import { saveTeamBuilder, type SaveContext } from '@/components/admin/teamBuilderSave'
import { readDraft, writeDraft } from '@/components/admin/teamBuilderDrafts'
import { useAddAdminSignupByName, useDeleteAdminSignup } from '@/hooks/useTournament'
import ParticipantManager from '@/components/admin/ParticipantManager'
import ParticipantMarks from '@/components/admin/ParticipantMarks'
import type { Team, TournamentSignup } from '@/types/tournament'
import { pluralWord, pluralize } from '@/lib/countLabel'

interface TeamBuilderPanelProps {
  tournamentId: number
  teamSize: number
  benchSlots: number
  teams: Team[]
  signups: TournamentSignup[]
  checkedInIds: string[]
  canAddPlayers: boolean
  replacementsOpen: boolean
  soloOnly: boolean
}

const DRAG_TYPE = 'text/plain'

function formatSignupTime(value: string | null): string {
  if (!value) return 'aus Team'
  return new Date(value).toLocaleString('de-DE', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}

function matchesFilter(player: BuilderPlayer, filter: string): boolean {
  const needle = filter.trim().toLowerCase()
  if (!needle) return true
  return `${player.name} ${player.rank ?? ''}`.toLowerCase().includes(needle)
}

function validateTeamName(name: string, teams: BuilderTeamView[], ownKey: string | null): string | null {
  const length = [...name.trim()].length
  if (length < 2 || length > 32) return 'Der Teamname braucht 2 bis 32 Zeichen.'
  const taken = teams.some((t) => t.key !== ownKey && nameKey(t.name) === nameKey(name))
  return taken ? 'Diesen Teamnamen gibt es schon.' : null
}

function withPlacement(
  edits: BuilderEdits,
  snapshot: ServerSnapshot,
  discordId: string,
  teamKey: string | null,
): BuilderEdits {
  const base = finalLocations(snapshot, EMPTY_EDITS).get(discordId)
  const placements = { ...edits.placements }
  delete placements[discordId]
  if (base !== teamKey) placements[discordId] = teamKey
  const captains = Object.fromEntries(
    Object.entries(edits.captains).filter(([key, id]) => id !== discordId || key === teamKey),
  )
  return { ...edits, placements, captains }
}

function withoutNewTeam(edits: BuilderEdits, teamKey: string): BuilderEdits {
  const placements = Object.fromEntries(
    Object.entries(edits.placements).filter(([, key]) => key !== teamKey),
  )
  const names = { ...edits.names }
  delete names[teamKey]
  const captains = { ...edits.captains }
  delete captains[teamKey]
  return { newTeams: edits.newTeams.filter((t) => t.key !== teamKey), names, placements, captains }
}

function withCaptain(edits: BuilderEdits, snapshot: ServerSnapshot, teamKey: string, discordId: string): BuilderEdits {
  const current = snapshot.teams.find((t) => t.key === teamKey)?.captainId ?? null
  const captains = { ...edits.captains }
  if (current === discordId) delete captains[teamKey]
  else captains[teamKey] = discordId
  return { ...edits, captains }
}

function withName(edits: BuilderEdits, snapshot: ServerSnapshot, teamKey: string, name: string): BuilderEdits {
  const trimmed = name.trim()
  const original = snapshot.teams.find((t) => t.key === teamKey)?.name
  const names = { ...edits.names }
  if (original === trimmed) delete names[teamKey]
  else names[teamKey] = trimmed
  return { ...edits, names }
}

function readDrag(event: DragEvent): string | null {
  const id = event.dataTransfer.getData(DRAG_TYPE)
  return id || null
}

interface PlayerChipProps {
  player: BuilderPlayer
  selected: boolean
  onSelect: (discordId: string) => void
  compact?: boolean
}

function PlayerChip({ player, selected, onSelect, compact = false }: PlayerChipProps) {
  return (
    <button
      type="button"
      draggable
      onDragStart={(event) => {
        event.dataTransfer.setData(DRAG_TYPE, player.discordId)
        event.dataTransfer.effectAllowed = 'move'
      }}
      onClick={() => onSelect(player.discordId)}
      aria-pressed={selected}
      className={`flex w-full min-w-0 cursor-grab items-center justify-between gap-2 rounded-lg border px-3 py-2 text-left text-sm transition-colors active:cursor-grabbing ${
        selected
          ? 'border-primary bg-primary/15 ring-2 ring-primary/40'
          : 'border-border bg-background/60 hover:border-border-hover hover:bg-card-hover'
      }`}
    >
      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center">
          <span className="min-w-0 wrap-anywhere font-medium text-foreground">{player.name}</span>
          <ParticipantMarks discordId={player.discordId} />
        </span>
        <span className="block wrap-anywhere text-xs text-muted">
          {rankLabel(player.rankScore, player.rank)}
          {compact ? '' : ` · ${formatSignupTime(player.signedUpAt)}`}
        </span>
      </span>
    </button>
  )
}

interface DropZoneHandlers {
  onDragOver: (event: DragEvent) => void
  onDrop: (event: DragEvent) => void
}

function dropHandlers(accepts: boolean, onDropId: (discordId: string) => void): DropZoneHandlers {
  return {
    onDragOver: (event) => {
      if (!accepts) return
      event.preventDefault()
      event.dataTransfer.dropEffect = 'move'
    },
    onDrop: (event) => {
      event.preventDefault()
      const id = readDrag(event)
      if (id) onDropId(id)
    },
  }
}

interface TeamCardProps {
  team: BuilderTeamView
  teamSize: number
  benchSlots: number
  serverBench: ReadonlySet<string>
  selectedId: string | null
  allTeams: BuilderTeamView[]
  onSelect: (discordId: string) => void
  onPlace: (discordId: string, teamKey: string | null) => void
  onCaptain: (teamKey: string, discordId: string) => void
  onRename: (teamKey: string, name: string) => void
  onDiscard: (teamKey: string) => void
}

function TeamHeader({ team, allTeams, onRename, onDiscard }: Pick<TeamCardProps, 'team' | 'allTeams' | 'onRename' | 'onDiscard'>) {
  const [editing, setEditing] = useState(false)
  const [value, setValue] = useState(team.name)
  const problem = editing ? validateTeamName(value, allTeams, team.key) : null

  const commit = () => {
    if (problem) return
    onRename(team.key, value)
    setEditing(false)
  }

  if (editing) {
    return (
      <div className="space-y-1">
        <div className="flex gap-2">
          <input
            autoFocus
            value={value}
            onChange={(event) => setValue(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter') commit()
              if (event.key === 'Escape') setEditing(false)
            }}
            aria-label="Teamname"
            className="min-w-0 flex-1 rounded-lg border border-border bg-background px-2 py-1 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
          />
          <Button variant="secondary" size="sm" disabled={Boolean(problem)} onClick={commit}>
            OK
          </Button>
        </div>
        {problem && <p className="text-xs text-red-400">{problem}</p>}
      </div>
    )
  }

  return (
    <div className="flex items-center justify-between gap-2">
      <h4 className="min-w-0 truncate font-semibold text-foreground" title={team.name}>
        {team.name}
        {team.serverId === null && <span className="ml-2 text-xs font-normal text-primary">neu</span>}
      </h4>
      <div className="flex shrink-0 gap-1">
        <button
          type="button"
          onClick={() => {
            setValue(team.name)
            setEditing(true)
          }}
          aria-label={`${team.name} umbenennen`}
          className="rounded p-1 text-muted hover:bg-card-hover hover:text-foreground"
        >
          <Pencil size={14} />
        </button>
        {team.serverId === null && (
          <button
            type="button"
            onClick={() => onDiscard(team.key)}
            aria-label={`${team.name} verwerfen`}
            className="rounded p-1 text-muted hover:bg-red-500/10 hover:text-red-300"
          >
            <Trash2 size={14} />
          </button>
        )}
      </div>
    </div>
  )
}

function MemberSlot({
  team,
  player,
  selected,
  onSelect,
  onPlace,
  onCaptain,
  isBench,
}: Pick<TeamCardProps, 'team' | 'onSelect' | 'onPlace' | 'onCaptain'> & { player: BuilderPlayer; selected: boolean; isBench: boolean }) {
  const isCaptain = team.captainId === player.discordId
  return (
    <li className="flex min-w-0 items-center gap-1 rounded-lg bg-background/35 p-1">
      <button
        type="button"
        onClick={() => onCaptain(team.key, player.discordId)}
        aria-label={isCaptain ? `${player.name} ist Captain` : `${player.name} zum Captain machen`}
        aria-pressed={isCaptain}
        title={isCaptain ? 'Captain' : 'Zum Captain machen'}
        className={`shrink-0 rounded p-1.5 ${isCaptain ? 'text-primary' : 'text-muted hover:text-foreground'}`}
      >
        <Star size={15} fill={isCaptain ? 'currentColor' : 'none'} />
      </button>
      <div className="min-w-0 flex-1">
        <PlayerChip player={player} selected={selected} onSelect={onSelect} compact />
        {isBench && <span className="text-xs text-muted" title="Gespeicherte Aufstellung">Ersatz</span>}
      </div>
      <button
        type="button"
        onClick={() => onPlace(player.discordId, null)}
        aria-label={`${player.name} zurück in die Liste`}
        title="Zurück in die Liste"
        className="shrink-0 rounded p-1.5 text-muted hover:bg-card-hover hover:text-foreground"
      >
        <UserMinus size={15} />
      </button>
    </li>
  )
}

function builderSeats(team: BuilderTeamView, teamSize: number, serverBench: ReadonlySet<string>) {
  const keptBench = team.members.filter((m) => serverBench.has(`${team.key}|${m.discordId}`)).length
  const others = team.members.length - keptBench
  const starters = Math.min(others, teamSize)
  return { starters, bench: keptBench + others - starters }
}

function TeamCard(props: TeamCardProps) {
  const { team, teamSize, benchSlots, serverBench, selectedId, onSelect, onPlace } = props
  const seats = builderSeats(team, teamSize, serverBench)
  const starterFree = Math.max(teamSize - seats.starters, 0)
  const benchFree = Math.max(benchSlots - seats.bench, 0)
  const free = starterFree + benchFree
  const selectedOutside = selectedId !== null && !team.members.some((m) => m.discordId === selectedId)
  const handlers = dropHandlers(free > 0, (id) => onPlace(id, team.key))

  return (
    <div {...handlers} className="min-w-0 space-y-3 rounded-xl border border-border bg-card/70 p-4 shadow-sm">
      <TeamHeader {...props} />
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted">
        <span>{seats.starters}/{teamSize} {benchSlots > 0 ? 'Stammspieler' : 'Spieler'}{benchSlots > 0 ? ` · ${seats.bench}/${benchSlots} Ersatz` : ''}</span>
        <span>{starterFree > 0 ? `${pluralize(starterFree, 'Platz', 'Plätze')} frei` : benchFree > 0 ? `Vollständig · ${pluralize(benchFree, 'Ersatzplatz', 'Ersatzplätze')} frei` : 'Vollständig'}</span>
      </div>
      <ul className="space-y-1.5">
        {team.members.map((player) => (
          <MemberSlot
            key={player.discordId}
            team={team}
            player={player}
            isBench={serverBench.has(`${team.key}|${player.discordId}`)}
            selected={selectedId === player.discordId}
            onSelect={onSelect}
            onPlace={onPlace}
            onCaptain={props.onCaptain}
          />
        ))}
        {free > 0 && (
          <li>
            <button
              type="button"
              disabled={!selectedOutside}
              onClick={() => selectedId && onPlace(selectedId, team.key)}
              className={`w-full rounded-lg border border-dashed px-3 py-2 text-left text-xs transition-colors ${
                selectedOutside
                  ? 'border-primary/60 text-primary hover:bg-primary/10'
                  : 'border-border text-muted'
              }`}
            >
              {selectedOutside ? 'Ausgewählten Spieler hier einsetzen' : pluralize(free, 'freier Platz', 'freie Plätze')}
            </button>
          </li>
        )}
      </ul>
    </div>
  )
}

interface PoolProps {
  pool: BuilderPlayer[]
  selectedId: string | null
  removing: boolean
  canAddPlayers: boolean
  onSelect: (discordId: string) => void
  onPlace: (discordId: string, teamKey: string | null) => void
  onRemove: (player: BuilderPlayer) => void
  onAdd: (name: string) => Promise<boolean>
}

function AddPlayerForm({ onAdd }: { onAdd: (name: string) => Promise<boolean> }) {
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)

  const submit = async () => {
    const trimmed = name.trim()
    if (!trimmed || busy) return
    setBusy(true)
    const added = await onAdd(trimmed)
    setBusy(false)
    if (added) setName('')
  }

  return (
    <div className="space-y-1">
      <div className="flex flex-wrap gap-2">
        <input
          value={name}
          onChange={(event) => setName(event.target.value)}
          onKeyDown={(event) => event.key === 'Enter' && void submit()}
          placeholder="Spieler ohne Anmeldung"
          aria-label="Name eines Spielers ohne Anmeldung"
          className="min-w-0 flex-[1_1_10rem] rounded-lg border border-border bg-background px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
        />
        <Button variant="secondary" size="sm" disabled={!name.trim() || busy} onClick={() => void submit()}>
          <UserPlus size={14} />
          Hinzufügen
        </Button>
      </div>
      <p className="text-xs text-muted">
        Für Spieler, die nur im Voice dabei sind. Wer im Check-in hinzukommt, ist sofort eingecheckt. Wer schon während der Anmeldung hinzukommt, braucht im Check-in noch „Einchecken“.
      </p>
    </div>
  )
}

function PoolColumn({ pool, selectedId, removing, canAddPlayers, onSelect, onPlace, onRemove, onAdd }: PoolProps) {
  const [filter, setFilter] = useState('')
  const visible = pool.filter((player) => matchesFilter(player, filter))
  const selectedInTeam = selectedId !== null && !pool.some((p) => p.discordId === selectedId)
  const handlers = dropHandlers(true, (id) => onPlace(id, null))

  return (
    <div {...handlers} className="space-y-3 rounded-xl border border-border bg-background/40 p-4">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h4 className="font-semibold text-foreground">Solo-Spieler ohne Team</h4>
        <span className="text-xs text-muted">{pool.length} noch nicht zugeteilt</span>
      </div>
      <input
        type="search"
        value={filter}
        onChange={(event) => setFilter(event.target.value)}
        placeholder="Name oder Rang suchen"
        aria-label="Spieler filtern"
        className="w-full rounded-lg border border-border bg-background px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
      />
      {canAddPlayers && <AddPlayerForm onAdd={onAdd} />}
      {selectedInTeam && (
        <Button variant="secondary" size="sm" className="w-full" onClick={() => onPlace(selectedId, null)}>
          <Undo2 size={14} />
          Zurück in die Liste
        </Button>
      )}
      {visible.length === 0 ? (
        <p className="text-sm text-muted">
          {pool.length === 0 ? 'Alle Solo-Anmeldungen sind einem Team zugeteilt.' : 'Kein Treffer.'}
        </p>
      ) : (
        <ul className="grid max-h-[28rem] grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2 xl:grid-cols-3">
          {visible.map((player) => (
            <li key={player.discordId} className="flex items-center gap-1">
              <div className="min-w-0 flex-1">
                <PlayerChip player={player} selected={selectedId === player.discordId} onSelect={onSelect} />
              </div>
              {player.signupId !== null && (
                <button
                  type="button"
                  onClick={() => onRemove(player)}
                  disabled={removing}
                  aria-label={`${player.name} aus dem Turnier entfernen`}
                  title="Aus dem Turnier entfernen"
                  className="shrink-0 rounded p-1.5 text-muted hover:bg-red-500/10 hover:text-red-300 disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <X size={15} />
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

function NewTeamForm({ teams, onCreate }: { teams: BuilderTeamView[]; onCreate: (name: string) => void }) {
  const [name, setName] = useState('')
  const problem = name.trim() ? validateTeamName(name, teams, null) : null

  const submit = () => {
    if (!name.trim() || problem) return
    onCreate(name.trim())
    setName('')
  }

  return (
    <div className="space-y-1">
      <div className="flex flex-col gap-2 sm:flex-row">
        <input
          value={name}
          onChange={(event) => setName(event.target.value)}
          onKeyDown={(event) => event.key === 'Enter' && submit()}
          placeholder="Name für ein neues Team"
          aria-label="Name für ein neues Team"
          className="min-w-0 flex-1 rounded-lg border border-border bg-background px-3 py-2 text-sm text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
        />
        <Button variant="secondary" size="sm" disabled={!name.trim() || Boolean(problem)} onClick={submit}>
          <Plus size={14} />
          Team anlegen
        </Button>
      </div>
      {problem && <p className="text-xs text-red-400">{problem}</p>}
    </div>
  )
}

function saveContext(tournamentId: number, snapshot: ServerSnapshot, teams: BuilderTeamView[], players: BuilderPlayer[]): SaveContext {
  return {
    tournamentId,
    teamIds: new Map(snapshot.teams.map((t) => [t.key, t.id])),
    teamNames: new Map(teams.map((t) => [t.key, t.name])),
    playerNames: new Map(players.map((p) => [p.discordId, p.name])),
  }
}

function useUnloadWarning(active: boolean) {
  useEffect(() => {
    if (!active) return
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault()
      event.returnValue = ''
    }
    window.addEventListener('beforeunload', warn)
    return () => window.removeEventListener('beforeunload', warn)
  }, [active])
}

export default function TeamBuilderPanel({
  tournamentId,
  teamSize,
  benchSlots,
  teams,
  signups,
  checkedInIds,
  canAddPlayers,
  replacementsOpen,
  soloOnly,
}: TeamBuilderPanelProps) {
  const capacity = teamSize + benchSlots
  const serverBench = useMemo(
    () => new Set(teams.flatMap((t) => t.members.filter((m) => m.is_bench).map((m) => `${serverTeamKey(t.id)}|${m.discord_id}`))),
    [teams],
  )
  const queryClient = useQueryClient()
  const [edits, setEdits] = useState<BuilderEdits>(() => readDraft(tournamentId).edits)
  const [renames, setRenames] = useState<TemporaryRename[]>(() => readDraft(tournamentId).renames)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null)
  const [notice, setNotice] = useState<{ tone: 'ok' | 'error'; text: string } | null>(null)

  const snapshot = useMemo(() => snapshotOf(teams, signups, checkedInIds), [teams, signups, checkedInIds])
  const view = useMemo(
    () => buildView(teams, signups, edits, { teamSize, benchSlots, checkedIn: checkedInIds }),
    [teams, signups, edits, teamSize, benchSlots, checkedInIds],
  )
  const steps = useMemo(() => planSave(snapshot, edits, teamSize, benchSlots), [snapshot, edits, teamSize, benchSlots])
  const captains = useMemo(() => captainChanges(view, snapshot, edits, steps, teamSize), [view, snapshot, edits, steps, teamSize])
  const changeCount = steps.length + captains.length
  const saving = progress !== null

  useEffect(() => {
    if (!saving) writeDraft(tournamentId, { edits, renames }, changeCount)
  }, [tournamentId, edits, renames, changeCount, saving])
  useUnloadWarning(changeCount > 0)

  const deleteSignup = useDeleteAdminSignup()
  const addSignup = useAddAdminSignupByName(tournamentId)

  const removePlayer = (player: BuilderPlayer) => {
    if (saving || changeCount > 0 || deleteSignup.isPending || player.signupId === null) return
    if (!window.confirm(`${player.name} aus dem Turnier entfernen? Anmeldung und Check-in werden gelöscht.`)) return
    setNotice(null)
    deleteSignup.mutate(
      { tournamentId, signupId: player.signupId },
      {
        onSuccess: () => setNotice({ tone: 'ok', text: `${player.name} wurde aus dem Turnier entfernt.` }),
        onError: (error) => setNotice({ tone: 'error', text: error instanceof Error ? error.message : 'Entfernen fehlgeschlagen.' }),
      },
    )
  }

  const addPlayer = async (name: string): Promise<boolean> => {
    setNotice(null)
    try {
      await addSignup.mutateAsync(name)
      setNotice({ tone: 'ok', text: `${name} steht jetzt in der Liste.` })
      return true
    } catch (error) {
      setNotice({ tone: 'error', text: error instanceof Error ? error.message : 'Hinzufügen fehlgeschlagen.' })
      return false
    }
  }

  const edit = (change: (current: BuilderEdits) => BuilderEdits) => {
    if (!saving) setEdits(change)
  }

  const place = (discordId: string, teamKey: string | null) => {
    if (saving) return
    const target = view.teams.find((t) => t.key === teamKey)
    const alreadyThere = target?.members.some((m) => m.discordId === discordId) ?? false
    if (target && !alreadyThere && target.members.length >= capacity) {
      setNotice({ tone: 'error', text: `„${target.name}“ ist schon voll.` })
      return
    }
    edit((current) => withPlacement(current, snapshot, discordId, teamKey))
    setSelectedId(null)
    setNotice(null)
  }

  const select = (discordId: string) => {
    if (!saving) setSelectedId((current) => (current === discordId ? null : discordId))
  }

  const createTeam = (name: string) =>
    edit((current) => ({ ...current, newTeams: [...current.newTeams, { key: `n${Date.now()}`, name }] }))

  const rename = (teamKey: string, name: string) => {
    const isNew = edits.newTeams.some((t) => t.key === teamKey)
    edit((current) =>
      isNew
        ? { ...current, newTeams: current.newTeams.map((t) => (t.key === teamKey ? { ...t, name: name.trim() } : t)) }
        : withName(current, snapshot, teamKey, name),
    )
  }

  const refresh = async () => {
    await queryClient.invalidateQueries({ queryKey: ['admin', 'tournaments'] })
    await queryClient.invalidateQueries({ queryKey: ['tournaments'] })
  }

  const save = async () => {
    const players = [...view.pool, ...view.teams.flatMap((t) => t.members)]
    const ctx = saveContext(tournamentId, snapshot, view.teams, players)
    const pinned = pinCaptains(edits, view)
    const pendingRenames = [...renames, ...temporaryRenames(snapshot, edits, steps)]
    setNotice(null)
    setSelectedId(null)
    setProgress({ done: 0, total: steps.length })
    let finished = 0
    try {
      await saveTeamBuilder(ctx, steps, displayedCaptains(view), (done, total) => {
        finished = done
        setProgress({ done, total })
      })
      writeDraft(tournamentId, { edits: EMPTY_EDITS, renames: [] }, 0)
      await refresh()
      setEdits(EMPTY_EDITS)
      setRenames([])
      setNotice({ tone: 'ok', text: 'Teams gespeichert.' })
    } catch (error) {
      const rebased = rebaseEdits(pinned, ctx.teamIds)
      writeDraft(tournamentId, { edits: rebased, renames: pendingRenames }, Math.max(1, changeCount - finished))
      await refresh().catch(() => undefined)
      setEdits(rebased)
      setRenames(pendingRenames)
      const text = error instanceof Error ? error.message : 'Speichern fehlgeschlagen.'
      setNotice({ tone: 'error', text: `${text} Die übrigen Änderungen sind noch offen.` })
    } finally {
      setProgress(null)
    }
  }

  const reset = () => {
    const restore = restoreTemporaryNames(snapshot, renames)
    const restoring = Object.keys(restore.names).length > 0
    setEdits(restoring ? restore : EMPTY_EDITS)
    if (!restoring) setRenames([])
    setSelectedId(null)
    setNotice(null)
  }

  return (
    <Card className="space-y-4 p-6">
      <div className="flex items-start gap-2">
        <Users size={18} className="mt-1 shrink-0 text-primary" />
        <div>
          <h2 className="text-lg font-semibold text-foreground">Teams von Hand bilden</h2>
          <p className="mt-1 text-sm text-muted">
            Oben sind alle Teams mit ihren Spielern. Solo-Spieler stehen darunter und können per Drag-and-drop
            oder durch Antippen und Einsetzen zugeteilt werden. Der Stern bestimmt den Captain. Erst „Speichern“ übernimmt Änderungen.
          </p>
        </div>
      </div>

      {changeCount > 0 && !saving && (
        <div role="status" className="flex flex-wrap items-center gap-3 rounded-lg border border-amber-500/30 bg-amber-500/10 p-3 text-sm text-amber-200">
          <AlertCircle size={16} className="shrink-0" />
          <span className="min-w-0 flex-1">
            {`${pluralize(changeCount, 'Änderung', 'Änderungen')} ${pluralWord(changeCount, 'ist', 'sind')} noch nicht gespeichert.`}{' '}
            Die öffentliche Seite und der Check-in-Abschluss sehen nur gespeicherte Teams.
          </span>
          <Button variant="primary" size="sm" onClick={() => void save()}>
            <Save size={14} />
            Jetzt speichern
          </Button>
        </div>
      )}

      <fieldset disabled={saving} className="min-w-0 space-y-4">
        <NewTeamForm teams={view.teams} onCreate={createTeam} />

        <section aria-label="Teams" className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-base font-semibold text-foreground">Teams und Mitglieder</h3>
            <span className="text-xs text-muted">{pluralize(view.teams.length, 'Team', 'Teams')} · {view.teams.reduce((sum, team) => sum + team.members.length, 0)} Spieler zugeteilt</span>
          </div>
          {view.teams.length === 0 ? (
            <p className="rounded-xl border border-dashed border-border p-4 text-sm text-muted">
              Noch kein Team vorhanden. Lege oben ein Team an und weise anschließend Solo-Spieler zu.
            </p>
          ) : (
            <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
              {view.teams.map((team) => (
                <TeamCard
                  key={team.key}
                  team={team}
                  teamSize={teamSize}
                  benchSlots={benchSlots}
                  serverBench={serverBench}
                  selectedId={selectedId}
                  allTeams={view.teams}
                  onSelect={select}
                  onPlace={place}
                  onCaptain={(key, id) => edit((current) => withCaptain(current, snapshot, key, id))}
                  onRename={rename}
                  onDiscard={(key) => edit((current) => withoutNewTeam(current, key))}
                />
              ))}
            </div>
          )}
        </section>
        <section aria-label="Solo-Spieler" className="space-y-2 border-t border-border pt-4">
          <PoolColumn
            pool={view.pool}
            selectedId={selectedId}
            removing={deleteSignup.isPending || changeCount > 0}
            canAddPlayers={canAddPlayers && changeCount === 0}
            onSelect={select}
            onPlace={place}
            onRemove={removePlayer}
            onAdd={addPlayer}
          />
        </section>
      </fieldset>

      {notice && (
        <div
          role="status"
          className={`flex items-start gap-2 rounded-lg border p-3 text-sm ${
            notice.tone === 'ok'
              ? 'border-green-500/20 bg-green-500/10 text-green-400'
              : 'border-red-500/20 bg-red-500/10 text-red-400'
          }`}
        >
          {notice.tone === 'error' && <AlertCircle size={16} className="mt-0.5 shrink-0" />}
          <span>{notice.text}</span>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-end gap-2 border-t border-border pt-4">
        {progress && (
          <span className="mr-auto text-sm text-muted">
            Speichere {Math.min(progress.done + 1, progress.total)} von {progress.total}
          </span>
        )}
        {!progress && changeCount > 0 && (
          <span className="mr-auto text-sm text-muted">
            {`${pluralize(changeCount, 'Änderung', 'Änderungen')} offen`}
          </span>
        )}
        <Button variant="ghost" size="sm" disabled={saving || changeCount === 0} onClick={reset}>
          <Undo2 size={14} />
          Verwerfen
        </Button>
        <Button variant="primary" size="sm" disabled={saving || changeCount === 0} onClick={() => void save()}>
          <Save size={14} />
          {saving ? 'Speichert …' : 'Speichern'}
        </Button>
      </div>
      <details className="min-w-0 rounded-xl border border-border bg-card/40">
        <summary className="cursor-pointer px-4 py-3 text-sm font-medium text-foreground hover:text-primary">
          Weitere Teamaktionen (Solo-Balance, Löschen, Recruiting, Ersatzspieler)
        </summary>
        {saving || changeCount > 0 ? (
          <p className="px-4 pb-4 text-sm text-muted">Speichere oder verwirf zuerst die offenen Änderungen.</p>
        ) : (
          <ParticipantManager
            tournamentId={tournamentId}
            replacementsOpen={replacementsOpen}
            teamSize={teamSize}
            benchSlots={benchSlots}
            teams={teams}
            signups={signups}
            soloOnly={soloOnly}
          />
        )}
      </details>
    </Card>
  )
}
