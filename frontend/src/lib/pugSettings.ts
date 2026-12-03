import type { InviteMode, MatchFormat, TeamFormation, Tournament, TournamentUpdate } from '@/types/tournament'
import { localInputToIso, toLocalInput } from './league.ts'

export const PICK_SECONDS_MIN = 30
export const PICK_SECONDS_MAX = 900
export const PICK_SECONDS_DEFAULT = 120

export interface PugSettings {
  teamFormation: TeamFormation
  matchFormat: MatchFormat
  captainPickSeconds: number
  discordMirror: boolean
}

type FormationSource = Pick<Tournament, 'invite_mode' | 'team_formation'>

export function effectiveFormation(t: FormationSource): TeamFormation {
  if (t.invite_mode !== 'solo_only') return 'players'
  if (!t.team_formation || t.team_formation === 'players') return 'orga'
  return t.team_formation
}

export function preAssignsOnePlayerTeams(t: FormationSource & Pick<Tournament, 'team_size'>): boolean {
  const formation = effectiveFormation(t)
  return t.invite_mode === 'solo_only' && t.team_size <= 1 && formation !== 'auto' && formation !== 'captain_pick'
}

export function effectiveMatchFormat(t: Pick<Tournament, 'match_format'>): MatchFormat {
  return t.match_format === 'single_match' ? 'single_match' : 'tournament'
}

export function isSingleMatch(t: Pick<Tournament, 'match_format'>): boolean {
  return effectiveMatchFormat(t) === 'single_match'
}

export function isCaptainPick(t: FormationSource): boolean {
  return effectiveFormation(t) === 'captain_pick'
}

export function clampPickSeconds(value: number): number {
  if (!Number.isFinite(value)) return PICK_SECONDS_DEFAULT
  return Math.min(PICK_SECONDS_MAX, Math.max(PICK_SECONDS_MIN, Math.round(value)))
}

export function inviteModeForFormation(formation: TeamFormation, current: InviteMode): InviteMode {
  if (formation !== 'players') return 'solo_only'
  return current === 'solo_only' ? 'always' : current
}

export function pugSettingsOf(t: FormationSource & Pick<Tournament, 'match_format' | 'captain_pick_seconds' | 'discord_mirror'>): PugSettings {
  return {
    teamFormation: effectiveFormation(t),
    matchFormat: effectiveMatchFormat(t),
    captainPickSeconds: t.captain_pick_seconds ?? PICK_SECONDS_DEFAULT,
    discordMirror: t.discord_mirror ?? false,
  }
}

export function defaultPugSettings(): PugSettings {
  return {
    teamFormation: 'auto',
    matchFormat: 'tournament',
    captainPickSeconds: PICK_SECONDS_DEFAULT,
    discordMirror: false,
  }
}

export function pugCreatePayload(settings: PugSettings) {
  return {
    team_formation: settings.teamFormation,
    match_format: settings.matchFormat,
    captain_pick_seconds: clampPickSeconds(settings.captainPickSeconds),
    discord_mirror: settings.discordMirror,
  }
}

export function pugUpdatePayload(next: PugSettings, initial: PugSettings): TournamentUpdate {
  const payload: TournamentUpdate = {}
  if (next.teamFormation !== initial.teamFormation) payload.team_formation = next.teamFormation
  if (next.matchFormat !== initial.matchFormat) payload.match_format = next.matchFormat
  const seconds = clampPickSeconds(next.captainPickSeconds)
  if (seconds !== initial.captainPickSeconds) payload.captain_pick_seconds = seconds
  if (next.discordMirror !== initial.discordMirror) payload.discord_mirror = next.discordMirror
  return payload
}

export function formationEditable(status: Tournament['status']): boolean {
  return status === 'draft' || status === 'registration'
}

export function checkinStartBefore(startLocal: string, leadMinutes: number): string {
  const iso = localInputToIso(startLocal)
  if (!iso) return ''
  return toLocalInput(new Date(Date.parse(iso) - leadMinutes * 60_000).toISOString())
}

export function earliestPresetStart(leadMinutes: number, now: Date = new Date()): string {
  const next = new Date(now.getTime() + (leadMinutes + 5) * 60_000)
  next.setSeconds(0, 0)
  return toLocalInput(next.toISOString())
}
