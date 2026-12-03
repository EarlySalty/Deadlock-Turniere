import { localInputToIso, modeUndecided, toLocalInput } from '@/lib/league'
import type { Tournament, TournamentUpdate } from '@/types/tournament'
import { pugSettingsOf, pugUpdatePayload, type PugSettings } from '@/lib/pugSettings'
import { lobbyChanged, lobbyFromStored, resolveLobbyPayload, type GameRulesState } from './gameRules'
import { DATE_HINTS, type TournamentFormat } from './options'
import { DEFAULT_REMINDER_OFFSETS, DEFAULT_START_REMINDER_OFFSETS, offsetsOrDefault } from '../reminderOffsets'
import type { SpecialSettingsState } from './specialSettings'
import type { BasicsValue, DateEntry, MatchFormatValue, ReminderValue } from './StandardFields'
import type { SeriesFormat } from './createFormValues'

export interface EditForm extends BasicsValue, MatchFormatValue, ReminderValue {
  tournamentMode: TournamentFormat
  registrationStart: string
  registrationEnd: string
  checkinStart: string
  groupPhaseStart: string
  bracketStart: string
}

export interface EditState {
  form: EditForm
  special: SpecialSettingsState
  gameRules: GameRulesState
  pug: PugSettings
}

export type UpdatePayloadResult = { ok: true; payload: TournamentUpdate } | { ok: false; error: string }

export function storedGroupStart(tournament: Tournament): string {
  return toLocalInput(tournament.group_phase_start)
}

export function storedTournamentFormat(tournament: Tournament): TournamentFormat {
  return modeUndecided(tournament) ? 'auto' : tournament.tournament_mode
}

export function autoFormatSelectable(tournament: Tournament): boolean {
  return tournament.status === 'draft' || tournament.status === 'checkin'
}

export function initialEditState(tournament: Tournament): EditState {
  return {
    form: {
      name: tournament.name,
      description: tournament.description ?? '',
      rules: tournament.rules ?? '',
      teamSize: tournament.team_size,
      benchSlots: tournament.bench_slots ?? 0,
      seriesFormat: tournament.series_format as SeriesFormat,
      finalSeriesFormat: tournament.final_series_format as SeriesFormat | null,
      bracketFormat: tournament.bracket_format,
      tournamentMode: storedTournamentFormat(tournament),
      registrationStart: toLocalInput(tournament.registration_start),
      registrationEnd: toLocalInput(tournament.registration_end),
      checkinStart: toLocalInput(tournament.checkin_start ?? null),
      groupPhaseStart: storedGroupStart(tournament),
      bracketStart: toLocalInput(tournament.bracket_start),
      reminderOffsets: offsetsOrDefault(tournament.reminder_offsets ?? [], DEFAULT_REMINDER_OFFSETS),
      startReminderOffsets: offsetsOrDefault(tournament.start_reminder_offsets ?? [], DEFAULT_START_REMINDER_OFFSETS),
    },
    special: {
      inviteMode: tournament.invite_mode,
      inviteWindowStart: toLocalInput(tournament.invite_window_start),
      inviteWindowEnd: toLocalInput(tournament.invite_window_end),
      noShowGrace: tournament.no_show_grace_minutes,
      requireSteamLink: tournament.require_steam_link ?? false,
      minRank: tournament.min_rank ?? null,
      excludeFromLeaderboard: tournament.exclude_from_leaderboard,
    },
    gameRules: {
      gameMode: tournament.tournament_game_mode,
      autoLobby: tournament.auto_lobby_enabled,
      matchObjective: tournament.match_objective,
      ...lobbyFromStored(tournament.lobby_settings),
    },
    pug: pugSettingsOf(tournament),
  }
}

function singleMatchClamp(payload: TournamentUpdate, singleMatch: boolean): TournamentUpdate {
  if (!singleMatch) return payload
  const next: TournamentUpdate = { ...payload, bracket_format: 'single_elimination', final_series_format: null }
  if (next.force_tournament_mode !== undefined && next.force_tournament_mode !== 'bracket_only') delete next.force_tournament_mode
  return next
}

function groupStartPayload(form: EditForm, tournament: Tournament): string | undefined {
  if (form.groupPhaseStart === storedGroupStart(tournament)) return undefined
  return localInputToIso(form.groupPhaseStart)
}

function windowBoundPayload(windowed: boolean, value: string, stored: string | null | undefined): string | null | undefined {
  if (windowed) return localInputToIso(value) ?? null
  return stored ? null : undefined
}

function specialPayload(special: SpecialSettingsState, tournament: Tournament): TournamentUpdate {
  const windowed = special.inviteMode === 'window'
  return {
    invite_mode: special.inviteMode,
    invite_window_start: windowBoundPayload(windowed, special.inviteWindowStart, tournament.invite_window_start),
    invite_window_end: windowBoundPayload(windowed, special.inviteWindowEnd, tournament.invite_window_end),
    no_show_grace_minutes: special.noShowGrace,
    require_steam_link: special.requireSteamLink ?? false,
    min_rank: special.minRank ?? null,
    exclude_from_leaderboard: special.excludeFromLeaderboard,
  }
}

export function buildUpdatePayload(
  state: EditState,
  initial: EditState,
  tournament: Tournament,
  canChangeTournamentMode: boolean,
): UpdatePayloadResult {
  const { form, gameRules } = state
  const payload: TournamentUpdate = {
    name: form.name.trim(),
    description: form.description.trim() || undefined,
    team_size: form.teamSize,
    bench_slots: form.benchSlots,
    series_format: form.seriesFormat,
    final_series_format: form.finalSeriesFormat ?? null,
    bracket_format: form.bracketFormat,
    tournament_game_mode: gameRules.gameMode,
    auto_lobby_enabled: gameRules.autoLobby,
    match_objective: gameRules.matchObjective,
    registration_start: localInputToIso(form.registrationStart),
    registration_end: localInputToIso(form.registrationEnd),
    checkin_start: localInputToIso(form.checkinStart),
    group_phase_start: groupStartPayload(form, tournament),
    bracket_start: localInputToIso(form.bracketStart),
    reminder_offsets: offsetsOrDefault(form.reminderOffsets, DEFAULT_REMINDER_OFFSETS),
    start_reminder_offsets: offsetsOrDefault(form.startReminderOffsets, DEFAULT_START_REMINDER_OFFSETS),
    rules: form.rules.trim() || null,
    ...specialPayload(state.special, tournament),
    ...pugUpdatePayload(state.pug, initial.pug),
  }
  if (canChangeTournamentMode && form.tournamentMode !== storedTournamentFormat(tournament)) {
    payload.force_tournament_mode = form.tournamentMode === 'auto' ? null : form.tournamentMode
  }
  const clamped = singleMatchClamp(payload, state.pug.matchFormat === 'single_match')
  if (!lobbyChanged(gameRules, initial.gameRules)) return { ok: true, payload: clamped }
  const lobby = resolveLobbyPayload(gameRules)
  if (!lobby.ok) return lobby
  return { ok: true, payload: { ...clamped, lobby_settings_preset: lobby.preset, lobby_settings: lobby.settings } }
}

export function editDateEntries(
  form: EditForm,
  update: (patch: Partial<EditForm>) => void,
  mode: TournamentFormat,
): DateEntry[] {
  const league = mode === 'league'
  const entries: DateEntry[] = [
    { key: 'reg-start', label: 'Anmeldung Start', value: form.registrationStart, onChange: (registrationStart) => update({ registrationStart }) },
    { key: 'reg-end', label: 'Turnier-Start', hint: DATE_HINTS.registrationEnd, value: form.registrationEnd, onChange: (registrationEnd) => update({ registrationEnd }) },
    { key: 'checkin-start', label: 'Check-in Start', hint: DATE_HINTS.checkinStart, value: form.checkinStart, onChange: (checkinStart) => update({ checkinStart }) },
  ]
  const groupStart: DateEntry = {
    key: 'group-start',
    label: league ? 'Erste Runde beginnt' : 'Gruppenphase Start',
    hint: league ? 'Verschiebt den ganzen Spielplan, sobald er steht. Die Rundenlänge stellst du unter „Spielplan“ ein.' : DATE_HINTS.groupStart,
    value: form.groupPhaseStart,
    onChange: (groupPhaseStart) => update({ groupPhaseStart }),
  }
  const bracketStart: DateEntry = {
    key: 'bracket-start',
    label: 'Bracket Start',
    hint: mode === 'bracket_only' ? DATE_HINTS.bracketOnly : DATE_HINTS.bracketAfterGroups,
    value: form.bracketStart,
    onChange: (bracketStart) => update({ bracketStart }),
  }
  if (league) return [...entries, groupStart]
  if (mode === 'bracket_only') return [...entries, bracketStart]
  return [...entries, groupStart, bracketStart]
}
