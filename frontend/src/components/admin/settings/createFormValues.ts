import type { BracketFormat, QuickPreset, TournamentDetail } from '@/types/tournament'
import { defaultPugSettings, pugSettingsOf, type PugSettings } from '@/lib/pugSettings'
import { defaultGameRules, lobbyFromStored, type GameRulesState } from './gameRules'
import { PRESET_LABELS, type TournamentFormat } from './options'
import { DEFAULT_REMINDER_OFFSETS, DEFAULT_START_REMINDER_OFFSETS, offsetsOrDefault } from '../reminderOffsets'
import { defaultSpecialSettings, type SpecialSettingsState } from './specialSettings'

export type SeriesFormat = 1 | 3 | 5

export interface CreateFormValues {
  name: string
  description: string
  rules: string
  teamSize: number
  benchSlots: number
  tournamentFormat: TournamentFormat
  bracketFormat: BracketFormat
  seriesFormat: SeriesFormat
  finalSeriesFormat: SeriesFormat | null
  reminderOffsets: number[]
  startReminderOffsets: number[]
  special: SpecialSettingsState
  gameRules: GameRulesState
  pug: PugSettings
}

export interface CreateTemplate {
  sourceName: string
  values: CreateFormValues
}

export function defaultCreateValues(): CreateFormValues {
  return {
    name: '',
    description: '',
    rules: '',
    teamSize: 6,
    benchSlots: 0,
    tournamentFormat: 'auto',
    bracketFormat: 'single_elimination',
    seriesFormat: 1,
    finalSeriesFormat: null,
    reminderOffsets: DEFAULT_REMINDER_OFFSETS,
    startReminderOffsets: DEFAULT_START_REMINDER_OFFSETS,
    special: { ...defaultSpecialSettings(), inviteMode: 'solo_only' },
    gameRules: defaultGameRules(),
    pug: defaultPugSettings(),
  }
}

export function nextEditionName(name: string): string {
  const trimmed = name.trim()
  const match = /^(.*?)[\s#]*(\d+)$/.exec(trimmed)
  if (!match) return trimmed
  const next = Number(match[2]) + 1
  return match[1] ? `${match[1]} #${next}` : String(next)
}

function seriesOf(value: number | null): SeriesFormat | null {
  return value === 1 || value === 3 || value === 5 ? value : null
}

export function templateFromTournament(tournament: TournamentDetail): CreateTemplate {
  return {
    sourceName: tournament.name,
    values: {
      name: nextEditionName(tournament.name),
      description: tournament.description ?? '',
      rules: tournament.rules ?? '',
      teamSize: tournament.team_size,
      benchSlots: tournament.bench_slots ?? 0,
      tournamentFormat: tournament.tournament_mode_auto && tournament.tournament_mode !== 'league' ? 'auto' : tournament.tournament_mode,
      bracketFormat: tournament.bracket_format,
      seriesFormat: seriesOf(tournament.series_format) ?? 1,
      finalSeriesFormat: seriesOf(tournament.final_series_format),
      reminderOffsets: offsetsOrDefault(tournament.reminder_offsets ?? [], DEFAULT_REMINDER_OFFSETS),
      startReminderOffsets: offsetsOrDefault(tournament.start_reminder_offsets ?? [], DEFAULT_START_REMINDER_OFFSETS),
      special: {
        inviteMode: tournament.invite_mode,
        inviteWindowStart: '',
        inviteWindowEnd: '',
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
    },
  }
}

function presetOffsets(value: QuickPreset['reminder_offsets'], fallback: number[]): number[] {
  if (Array.isArray(value)) return value.filter((entry) => Number.isFinite(entry) && entry > 0)
  if (typeof value === 'string') {
    try {
      const parsed: unknown = JSON.parse(value)
      if (Array.isArray(parsed)) return parsed.filter((entry): entry is number => typeof entry === 'number' && entry > 0)
    } catch {
      return fallback
    }
  }
  return fallback
}

function presetFormat(preset: QuickPreset): CreateFormValues['tournamentFormat'] {
  if (preset.match_format === 'single_match') return 'bracket_only'
  return preset.tournament_mode ?? 'auto'
}

export function presetCreateValues(preset: QuickPreset): CreateFormValues {
  const base = defaultCreateValues()
  const singleMatch = preset.match_format === 'single_match'
  return {
    ...base,
    name: preset.name,
    description: preset.description ?? preset.description_template ?? '',
    rules: preset.rules ?? '',
    teamSize: preset.team_size,
    benchSlots: preset.bench_slots ?? 0,
    tournamentFormat: presetFormat(preset),
    bracketFormat: singleMatch ? 'single_elimination' : preset.bracket_format,
    seriesFormat: seriesOf(preset.series_format) ?? 1,
    finalSeriesFormat: singleMatch ? null : seriesOf(preset.final_series_format),
    reminderOffsets: presetOffsets(preset.reminder_offsets, base.reminderOffsets),
    startReminderOffsets: presetOffsets(preset.start_reminder_offsets, base.startReminderOffsets),
    special: {
      ...base.special,
      inviteMode: preset.invite_mode,
      requireSteamLink: preset.require_steam_link,
      minRank: preset.min_rank,
      excludeFromLeaderboard: preset.exclude_from_leaderboard,
    },
    gameRules: {
      ...base.gameRules,
      gameMode: preset.tournament_game_mode,
      preset: preset.lobby_settings_preset !== 'custom' && Object.hasOwn(PRESET_LABELS, preset.lobby_settings_preset) ? preset.lobby_settings_preset : 'standard',
      autoLobby: preset.auto_lobby_enabled,
      matchObjective: preset.match_objective,
    },
    pug: pugSettingsOf({
      invite_mode: preset.invite_mode,
      team_formation: preset.team_formation,
      match_format: preset.match_format,
      captain_pick_seconds: preset.captain_pick_seconds,
      discord_mirror: preset.discord_mirror_default ?? true,
    }),
  }
}
