import { useState } from 'react'
import type { FormEvent } from 'react'
import Card from '@/components/ui/Card'
import Button from '@/components/ui/Button'
import { useCreateTournament } from '@/hooks/useTournament'
import { localInputToIso } from '@/lib/league'
import { registrationWindowError } from '@/lib/registrationWindow'
import { AlertCircle, Copy, Trophy } from 'lucide-react'
import { useQuickPresets } from '@/hooks/usePug'
import { checkinStartBefore, earliestPresetStart, pugCreatePayload } from '@/lib/pugSettings'
import type { QuickPreset } from '@/types/tournament'
import ChoiceCards from './settings/ChoiceCards'
import GameRulesFields from './settings/GameRulesFields'
import PresetTiles from './settings/PresetTiles'
import SpecialSettingsFields from './settings/SpecialSettingsFields'
import TeamFormationFields from './settings/TeamFormationFields'
import { CollapsibleSection, SettingsSection, SubHeading } from './settings/SettingsSection'
import { resolveLobbyPayload, type GameRulesState } from './settings/gameRules'
import {
  defaultCreateValues,
  presetCreateValues,
  type CreateFormValues,
  type CreateTemplate,
} from './settings/createFormValues'
import {
  BasicsFields,
  DateFields,
  MatchFormatFields,
  ReminderFields,
  type DateEntry,
} from './settings/StandardFields'
import {
  DATE_HINTS,
  FORMAT_OPTIONS,
  GAME_MODE_OPTIONS,
  PRESET_LABELS,
  TEAM_FORMATION_OPTIONS,
} from './settings/options'
import { DEFAULT_REMINDER_OFFSETS, DEFAULT_START_REMINDER_OFFSETS, offsetsOrDefault } from './reminderOffsets'

interface CreateTournamentFormProps {
  template?: CreateTemplate
  onCreated?: (tournament: { id: number; name: string }) => void
}

interface CreateFormDates {
  regStart: string
  regEnd: string
  checkinStart: string
  leagueStart: string
}

const EMPTY_DATES: CreateFormDates = { regStart: '', regEnd: '', checkinStart: '', leagueStart: '' }

function dateEntries(
  dates: CreateFormDates,
  updateDates: (patch: Partial<CreateFormDates>) => void,
  league: boolean,
): DateEntry[] {
  const entries: DateEntry[] = [
    { key: 'reg-start', label: 'Anmeldung Start', value: dates.regStart, onChange: (regStart) => updateDates({ regStart }) },
    { key: 'reg-end', label: 'Turnier-Start', hint: DATE_HINTS.registrationEnd, value: dates.regEnd, onChange: (regEnd) => updateDates({ regEnd }) },
    { key: 'checkin-start', label: 'Check-in Start', hint: DATE_HINTS.checkinStart, value: dates.checkinStart, onChange: (checkinStart) => updateDates({ checkinStart }) },
  ]
  if (!league) return entries
  return [
    ...entries,
    {
      key: 'league-first-round',
      label: 'Erste Runde beginnt',
      hint: 'Der Spielplan entsteht beim Abschluss des Check-ins, jede Runde dauert zunächst 50 Minuten. Start und Rundenlänge änderst du später unter „Spielplan“.',
      value: dates.leagueStart,
      onChange: (leagueStart) => updateDates({ leagueStart }),
    },
  ]
}

function gameRulesSummary(rules: GameRulesState): string {
  const mode = GAME_MODE_OPTIONS.find((option) => option.value === rules.gameMode)?.label ?? rules.gameMode
  const lobby = rules.autoLobby ? 'Lobby-Knopf in Discord' : 'Lobby nur auf der Seite'
  return `Aktuell: ${mode} · Preset ${PRESET_LABELS[rules.preset]} · ${lobby}`
}

function presetSummary(preset: QuickPreset, values: CreateFormValues): string {
  const teams = values.pug.matchFormat === 'single_match' ? 'Einzelmatch' : 'Turnier'
  const formation = TEAM_FORMATION_OPTIONS.find((option) => option.value === values.pug.teamFormation)?.label ?? ''
  return `${preset.name}: ${values.teamSize}v${values.teamSize} · ${teams} · ${formation}`
}

export default function CreateTournamentForm({ template, onCreated }: CreateTournamentFormProps) {
  const [values, setValues] = useState<CreateFormValues>(() => template?.values ?? defaultCreateValues())
  const [dates, setDates] = useState<CreateFormDates>(EMPTY_DATES)
  const [rulesOpen, setRulesOpen] = useState(false)
  const [detailsOpen, setDetailsOpen] = useState(false)
  const [customJsonError, setCustomJsonError] = useState('')
  const [dateError, setDateError] = useState('')
  const [templateSource, setTemplateSource] = useState(template?.sourceName ?? null)
  const [preset, setPreset] = useState<QuickPreset | null>(null)
  const presetsQuery = useQuickPresets(!template)
  const createMutation = useCreateTournament()
  const singleMatch = values.pug.matchFormat === 'single_match'
  const league = !singleMatch && values.tournamentFormat === 'league'

  const update = (patch: Partial<CreateFormValues>) => setValues((current) => ({ ...current, ...patch }))
  const updateDates = (patch: Partial<CreateFormDates>) => {
    setDates((current) => {
      const next = { ...current, ...patch }
      if (preset && patch.regEnd !== undefined && current.checkinStart === checkinStartBefore(current.regEnd, preset.checkin_lead_minutes)) {
        next.checkinStart = checkinStartBefore(next.regEnd, preset.checkin_lead_minutes)
      }
      return next
    })
  }

  const selectPreset = (next: QuickPreset | null) => {
    setPreset(next)
    setTemplateSource(null)
    setDetailsOpen(false)
    setDateError('')
    createMutation.reset()
    if (!next) {
      setValues(defaultCreateValues())
      setDates(EMPTY_DATES)
      return
    }
    setValues(presetCreateValues(next))
    const start = earliestPresetStart(next.checkin_lead_minutes)
    setDates({ ...EMPTY_DATES, regEnd: start, checkinStart: checkinStartBefore(start, next.checkin_lead_minutes) })
  }

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault()
    const windowError = registrationWindowError(localInputToIso(dates.regStart), localInputToIso(dates.regEnd))
    setDateError(windowError)
    if (windowError) return
    const lobby = resolveLobbyPayload(values.gameRules)
    if (!lobby.ok) {
      setCustomJsonError(lobby.error)
      setRulesOpen(true)
      return
    }
    setCustomJsonError('')
    const { special, gameRules } = values
    const tournamentFormat = singleMatch ? 'bracket_only' : values.tournamentFormat
    createMutation.mutate(
      {
        name: values.name.trim(),
        description: values.description.trim() || undefined,
        preset_id: preset?.id,
        team_size: values.teamSize,
        bench_slots: values.benchSlots,
        bracket_format: singleMatch ? 'single_elimination' : values.bracketFormat,
        force_tournament_mode: tournamentFormat === 'auto' ? undefined : tournamentFormat,
        group_phase_start: league ? localInputToIso(dates.leagueStart) : undefined,
        series_format: league ? undefined : values.seriesFormat,
        final_series_format: league || singleMatch ? undefined : values.finalSeriesFormat ?? undefined,
        registration_start: localInputToIso(dates.regStart),
        registration_end: localInputToIso(dates.regEnd),
        checkin_start: localInputToIso(dates.checkinStart),
        invite_mode: special.inviteMode,
        invite_window_start: special.inviteMode === 'window' ? localInputToIso(special.inviteWindowStart) : undefined,
        invite_window_end: special.inviteMode === 'window' ? localInputToIso(special.inviteWindowEnd) : undefined,
        lobby_settings_preset: lobby.preset,
        lobby_settings: lobby.settings,
        tournament_game_mode: gameRules.gameMode,
        auto_lobby_enabled: gameRules.autoLobby,
        require_steam_link: special.requireSteamLink ?? false,
        min_rank: special.minRank ?? null,
        exclude_from_leaderboard: special.excludeFromLeaderboard,
        reminder_offsets: preset ? values.reminderOffsets : offsetsOrDefault(values.reminderOffsets, DEFAULT_REMINDER_OFFSETS),
        start_reminder_offsets: preset ? values.startReminderOffsets : offsetsOrDefault(values.startReminderOffsets, DEFAULT_START_REMINDER_OFFSETS),
        match_objective: gameRules.matchObjective,
        no_show_grace_minutes: special.noShowGrace,
        rules: values.rules.trim() || undefined,
        ...pugCreatePayload(values.pug),
      },
      {
        onSuccess: (tournament) => {
          setValues(defaultCreateValues())
          setDates(EMPTY_DATES)
          setTemplateSource(null)
          setPreset(null)
          onCreated?.(tournament)
        },
      },
    )
  }

  const ablauf = (
    <div className="space-y-4">
      <SubHeading>Ablauf</SubHeading>
      {!singleMatch && (
        <ChoiceCards
          name="create-tournament-format"
          legend="Turniermodus"
          options={FORMAT_OPTIONS}
          value={values.tournamentFormat}
          onChange={(tournamentFormat) => update({ tournamentFormat })}
        />
      )}
      <MatchFormatFields idPrefix="create" value={values} onChange={update} league={league} singleMatch={singleMatch} />
    </div>
  )

  const teamFormation = (
    <TeamFormationFields
      idPrefix="create"
      pug={values.pug}
      special={values.special}
      onPugChange={(pug) => update({ pug })}
      onSpecialChange={(special) => update({ special })}
    />
  )

  const special = (
    <SpecialSettingsFields
      idPrefix="create"
      value={values.special}
      onChange={(next) => update({ special: next })}
    />
  )

  return (
    <Card className="sm:p-7">
      <div className="mb-5 flex items-center gap-2">
        <Trophy size={20} className="text-primary" />
        <h2 className="text-lg font-semibold text-foreground">Name, Termine und Format</h2>
      </div>

      {!template && (
        <PresetTiles
          presets={presetsQuery.data ?? []}
          loading={presetsQuery.isLoading}
          failed={presetsQuery.isError}
          selectedId={preset?.id ?? null}
          onSelect={selectPreset}
        />
      )}

      {templateSource && (
        <div className="mb-5 flex items-start gap-2 rounded-lg border border-primary/30 bg-primary/5 p-3 text-sm text-foreground">
          <Copy size={16} className="mt-0.5 shrink-0 text-primary" />
          <span>
            Einstellungen aus „{templateSource}“ übernommen. Teams und Anmeldungen werden nicht kopiert,
            die Termine setzt du neu.
          </span>
        </div>
      )}

      <form onSubmit={handleSubmit} className="space-y-5">
        {preset ? (
          <>
            <SettingsSection
              title="Name und Termine"
              description="Alles Weitere kommt aus der Vorlage. Check-in und Erinnerungen richten sich nach dem Start."
            >
              <BasicsFields idPrefix="create" value={values} onChange={update} required />
              <DateFields idPrefix="create" entries={dateEntries(dates, updateDates, league)} />
            </SettingsSection>
            <CollapsibleSection
              title="Details anpassen"
              description="Jeder Wert der Vorlage lässt sich für dieses Turnier ändern."
              summary={presetSummary(preset, values)}
              open={detailsOpen}
              onToggle={setDetailsOpen}
            >
              {teamFormation}
              {ablauf}
              <ReminderFields idPrefix="create" value={values} onChange={update} />
              {special}
            </CollapsibleSection>
          </>
        ) : (
          <>
            <SettingsSection
              title="Standard-Einstellungen"
              description="Das Wichtigste für jedes Turnier: Name, Ablauf, Termine und Erinnerungen."
            >
              <BasicsFields idPrefix="create" value={values} onChange={update} required />
              {ablauf}
              <DateFields idPrefix="create" entries={dateEntries(dates, updateDates, league)} />
              <ReminderFields idPrefix="create" value={values} onChange={update} />
            </SettingsSection>

            <SettingsSection
              title="Teambildung und Format"
              description="Wie die Teams entstehen und ob ein Bracket oder ein einzelnes Match gespielt wird."
            >
              {teamFormation}
            </SettingsSection>

            <SettingsSection
              title="Spezielle Einstellungen"
              description="Nur ändern, wenn das Turnier von den üblichen Regeln abweicht."
            >
              {special}
            </SettingsSection>
          </>
        )}

        <CollapsibleSection
          title="Spielregeln"
          description="Was in jeder Lobby gilt. Die Voreinstellungen passen für ein normales Turnier und lassen sich später ändern."
          summary={gameRulesSummary(values.gameRules)}
          open={rulesOpen}
          onToggle={setRulesOpen}
        >
          <GameRulesFields
            idPrefix="create"
            value={values.gameRules}
            onChange={(gameRules) => {
              update({ gameRules })
              setCustomJsonError('')
            }}
            league={league}
            customJsonError={customJsonError}
          />
        </CollapsibleSection>

        {createMutation.isError && (
          <div role="alert" className="flex items-center gap-2 rounded-lg border border-red-500/20 bg-red-500/10 p-3 text-sm text-red-400">
            <AlertCircle size={16} />
            <span>
              {createMutation.error instanceof Error ? createMutation.error.message : 'Fehler beim Erstellen'}
            </span>
          </div>
        )}

        {customJsonError && (
          <div className="flex items-center gap-2 rounded-lg border border-red-500/20 bg-red-500/10 p-3 text-sm text-red-400">
            <AlertCircle size={16} />
            <span>Spielregeln: {customJsonError}</span>
          </div>
        )}

        {dateError && (
          <div role="alert" className="flex items-center gap-2 rounded-lg border border-red-500/20 bg-red-500/10 p-3 text-sm text-red-400">
            <AlertCircle size={16} />
            <span>{dateError}</span>
          </div>
        )}

        <Button
          type="submit"
          variant="primary"
          size="lg"
          disabled={createMutation.isPending || !values.name.trim()}
          className="w-full"
        >
          {createMutation.isPending ? 'Wird erstellt...' : 'Turnier erstellen'}
        </Button>
      </form>
    </Card>
  )
}
