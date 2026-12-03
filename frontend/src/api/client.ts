import type {
  UserSession,
  AdminTournamentSummary,
  Tournament,
  TournamentDetail,
  TournamentDetailPublic,
  MyTournamentStatus,
  Team,
  TournamentSignup,
  TournamentCreate,
  TournamentUpdate,
  ManualResult,
  LobbyCreateResult,
  MatchStartResult,
  MatchFetchResult,
  MatchEventPresetListResult,
  ApplyMatchConvarsRequest,
  ApplyMatchConvarsResult,
  ApplyMatchEventPresetRequest,
  ApplyMatchEventPresetResult,
  CheckinStatus,
  FinalizeCheckinResult,
  TeamMoveRequest,
  VoiceTeamMoveResult,
  VoiceMoveResult,
  VoiceTarget,
  AutoLobbyRun,
  DraftState,
  SeriesGameResult,
  ConsentStatus,
  UserProfile,
  UserProfileUpdate,
  MatchCaster,
  TeamApplication,
  TeamInvitation,
  LeaderboardEntry,
  PlayerProfile,
  BracketMiniGroup,
  TestTournamentOptions,
  TestUser,
  CreateTestTournamentRequest,
  CreateTestTournamentResult,
  CreateTestUsersResult,
  SimulateTestRoundResult,
  WipeTestDataResult,
  MatchResultReport,
  MatchResultReportCreate,
  ActionItemsResult,
  Preset,
  NewPresetInput,
  PresetUpdateInput,
  QuickPreset,
  CaptainPickView,
  Proposal,
  ProposalDetail,
  ProposalEventInput,
  ProposalState,
  VoteDecision,
  DmScope,
  DmOptoutStatus,
  DraftHero,
  CreateLobbyBody,
  LobbyCredentials,
  LobbyDeliveryResult,
  ManualLobbyResult,
  LobbyState,
  ObserverBot2Lease,
  ObserverMode,
  ObserverSession,
  ObserverSessionDetail,
} from '@/types/tournament'

import type { BalanceAvailability, BalancePreview, BalanceWaitlistEntry } from '@/types/soloBalance'

const API_BASE = '/turnier/api'

export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

export class AuthRequiredError extends ApiError {
  constructor() {
    super(401, 'Deine Anmeldung ist abgelaufen. Bitte melde dich neu an.')
  }
}

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const res = await fetch(`${API_BASE}${path}`, {
    credentials: 'include',
    headers: { 'Content-Type': 'application/json', ...options?.headers },
    ...options,
  })
  if (res.status === 401) {
    throw new AuthRequiredError()
  }
  if (!res.ok) {
    const body = await res.json().catch(() => ({}))
    throw new ApiError(res.status, body.detail || 'Fehler')
  }
  if (res.status === 204) return undefined as T
  return res.json()
}

// Auth
export const fetchMe = () => request<UserSession>('/me')

export const loginGuest = (name: string) =>
  request<Record<string, never>>('/auth/guest', {
    method: 'POST',
    body: JSON.stringify({ name }),
  })

// Tournaments (public)
export interface RulesResponse {
  markdown: string | null
  fetched_at: string | null
  stale: boolean
  discord_url: string
}

export const fetchRules = () => request<RulesResponse>('/rules')

export const fetchTournaments = () => request<Tournament[]>('/tournaments')
export const fetchTournament = (id: number) => request<TournamentDetailPublic>(`/tournaments/${id}`)
export const fetchMyTournamentStatus = (id: number) => request<MyTournamentStatus>(`/tournaments/${id}/me`)

// Tournaments (admin)
export const fetchAdminTournaments = () => request<AdminTournamentSummary[]>('/admin/tournaments')
export const fetchAdminTournament = (id: number) => request<TournamentDetail>(`/admin/tournaments/${id}`)

// Teams
export const createTeam = (tournamentId: number, name: string) =>
  request<Team>(`/tournaments/${tournamentId}/teams`, {
    method: 'POST', body: JSON.stringify({ name }),
  })
export const joinTeam = (tournamentId: number, teamId: number, asBench = false) =>
  request<void>(`/tournaments/${tournamentId}/teams/${teamId}/join`, {
    method: 'POST', body: JSON.stringify({ as_bench: asBench }),
  })

export const setMemberLineup = (tournamentId: number, teamId: number, memberId: number, isBench: boolean, swapMemberId?: number) =>
  request<void>(`/tournaments/${tournamentId}/teams/${teamId}/lineup`, {
    method: 'PATCH', body: JSON.stringify({ member_id: memberId, is_bench: isBench, swap_member_id: swapMemberId ?? null }),
  })

// Admin
export const createTournament = (data: TournamentCreate) =>
  request<Tournament>('/admin/tournaments', { method: 'POST', body: JSON.stringify(data) })

export const updateTournament = (id: number, data: TournamentUpdate) =>
  request<Tournament>(`/admin/tournaments/${id}`, { method: 'PUT', body: JSON.stringify(data) })

export const deleteTournament = (id: number) =>
  request<void>(`/admin/tournaments/${id}`, { method: 'DELETE' })

export const advanceTournament = (id: number) =>
  request<Tournament>(`/admin/tournaments/${id}/advance`, { method: 'POST' })

export const openCheckin = (id: number) =>
  request<Tournament>(`/admin/tournaments/${id}/open-checkin`, { method: 'POST' })

export const revertCheckin = (id: number) =>
  request<Tournament>(`/admin/tournaments/${id}/revert-checkin`, { method: 'POST' })

export const finalizeCheckin = (
  id: number,
  confirm: boolean,
  fillFromSolos: boolean,
  allowedTeamIds: number[] = [],
  snapshotToken?: string,
) => request<FinalizeCheckinResult>(
  `/admin/tournaments/${id}/finalize-checkin${confirm ? '?confirm=true' : ''}`,
  {
    method: 'POST',
    body: JSON.stringify({
      allowed_team_ids: allowedTeamIds,
      snapshot_token: snapshotToken,
      fill_from_solos: fillFromSolos,
    }),
  }
)

export const previewSoloBalance = (tournamentId: number, teamCount?: number) =>
  request<BalancePreview>(`/admin/tournaments/${tournamentId}/solo-balance/preview`, {
    method: 'POST', body: JSON.stringify({ team_count: teamCount ?? null }),
  })

export const applySoloBalance = (tournamentId: number, preview: BalancePreview) =>
  request<BalancePreview>(`/admin/tournaments/${tournamentId}/solo-balance/apply`, {
    method: 'POST', body: JSON.stringify({ team_count: preview.team_count, preview_token: preview.preview_token }),
  })

export const fetchSoloBalanceWaitlist = (tournamentId: number) =>
  request<BalanceWaitlistEntry[]>(`/admin/tournaments/${tournamentId}/solo-balance/waitlist`)

export const fetchSoloBalanceAvailability = (tournamentId: number) =>
  request<BalanceAvailability>(`/admin/tournaments/${tournamentId}/solo-balance/availability`)

export const assignRandomTeams = (id: number) =>
  request<{ teams_created: number }>(`/admin/tournaments/${id}/assign-random`, { method: 'POST' })

export const submitMatchResult = (
  tournamentId: number,
  matchId: number,
  data: ManualResult,
  options?: { force?: boolean },
) => {
  const query = options?.force ? '?force=true' : ''
  return request<void>(`/admin/tournaments/${tournamentId}/matches/${matchId}/result${query}`, {
    method: 'POST', body: JSON.stringify(data),
  })
}

export const createLobby = (tournamentId: number, matchId: number) =>
  request<LobbyCreateResult>(`/admin/tournaments/${tournamentId}/matches/${matchId}/create-lobby`, {
    method: 'POST',
  })

export const startMatch = (tournamentId: number, matchId: number) =>
  request<MatchStartResult>(`/admin/tournaments/${tournamentId}/matches/${matchId}/start`, {
    method: 'POST',
  })

export const fetchMatchResult = (tournamentId: number, matchId: number) =>
  request<MatchFetchResult>(`/admin/tournaments/${tournamentId}/matches/${matchId}/fetch-result`, {
    method: 'POST',
  })

export const leaveLobby = (tournamentId: number, matchId: number) =>
  request<{ success: boolean }>(`/admin/tournaments/${tournamentId}/matches/${matchId}/leave-lobby`, {
    method: 'POST',
  })

export const resetMatch = (tournamentId: number, matchId: number, options?: { force?: boolean }) =>
  request<{ success: boolean }>(
    `/admin/tournaments/${tournamentId}/matches/${matchId}/reset${options?.force ? '?force=true' : ''}`,
    { method: 'POST' },
  )

export const setManualMatchLobby = (
  tournamentId: number,
  matchId: number,
  data: { party_code: string; steam_party_id?: string },
) =>
  request<ManualLobbyResult>(`/admin/tournaments/${tournamentId}/matches/${matchId}/manual-lobby`, {
    method: 'POST',
    body: JSON.stringify(data),
  })

export const createGroupLobby = (tournamentId: number, matchId: number) =>
  request<LobbyCreateResult>(`/admin/tournaments/${tournamentId}/group-matches/${matchId}/create-lobby`, {
    method: 'POST',
  })

export const startGroupMatch = (tournamentId: number, matchId: number) =>
  request<MatchStartResult>(`/admin/tournaments/${tournamentId}/group-matches/${matchId}/start`, {
    method: 'POST',
  })

export const fetchGroupMatchResult = (tournamentId: number, matchId: number) =>
  request<MatchFetchResult>(`/admin/tournaments/${tournamentId}/group-matches/${matchId}/fetch-result`, {
    method: 'POST',
  })

export const leaveGroupLobby = (tournamentId: number, matchId: number) =>
  request<{ success: boolean }>(`/admin/tournaments/${tournamentId}/group-matches/${matchId}/leave-lobby`, {
    method: 'POST',
  })

export const resetGroupMatch = (tournamentId: number, matchId: number) =>
  request<{ success: boolean }>(`/admin/tournaments/${tournamentId}/group-matches/${matchId}/reset`, {
    method: 'POST',
  })

export const setManualGroupMatchLobby = (
  tournamentId: number,
  matchId: number,
  data: { party_code: string; steam_party_id?: string },
) =>
  request<ManualLobbyResult>(`/admin/tournaments/${tournamentId}/group-matches/${matchId}/manual-lobby`, {
    method: 'POST',
    body: JSON.stringify(data),
  })

export const fetchAvailableCasters = () =>
  request<MatchCaster[]>('/admin/casters')

export const fetchTournamentCasters = (tournamentId: number) =>
  request<MatchCaster[]>(`/admin/tournaments/${tournamentId}/casters`)

export const assignTournamentCaster = (tournamentId: number, discordId: string) =>
  request<MatchCaster[]>(`/admin/tournaments/${tournamentId}/casters`, {
    method: 'POST',
    body: JSON.stringify({ discord_id: discordId }),
  })

export const removeTournamentCaster = (tournamentId: number, discordId: string) =>
  request<MatchCaster[]>(
    `/admin/tournaments/${tournamentId}/casters/${encodeURIComponent(discordId)}`,
    { method: 'DELETE' },
  )

// Turnier-Automatik
export const fetchQuickPresets = () =>
  request<{ presets: QuickPreset[] }>('/admin/quick-presets')

export const fetchCaptainPick = (tournamentId: number) =>
  request<CaptainPickView>(`/tournaments/${tournamentId}/captain-pick`)

export const submitCaptainPick = (tournamentId: number, playerKey: string, turnIndex: number) =>
  request<CaptainPickView>(`/tournaments/${tournamentId}/captain-pick/picks`, {
    method: 'POST',
    body: JSON.stringify({ player_key: playerKey, turn_index: turnIndex }),
  })

export const fetchPresets = () =>
  request<Preset[]>('/admin/presets')

export const createPreset = (data: NewPresetInput) =>
  request<Preset>('/admin/presets', {
    method: 'POST',
    body: JSON.stringify(data),
  })

export const fetchPreset = (id: number) =>
  request<Preset>(`/admin/presets/${id}`)

export const updatePreset = (id: number, data: PresetUpdateInput) =>
  request<Preset>(`/admin/presets/${id}`, {
    method: 'PUT',
    body: JSON.stringify(data),
  })

export const setPresetActive = (id: number, active: boolean) =>
  request<Preset>(`/admin/presets/${id}/active`, {
    method: 'PATCH',
    body: JSON.stringify({ active }),
  })

export const deletePreset = (id: number) =>
  request<void>(`/admin/presets/${id}`, { method: 'DELETE' })

export const fetchProposals = (state?: ProposalState) => {
  const query = state ? `?state=${encodeURIComponent(state)}` : ''
  return request<Proposal[]>(`/admin/proposals${query}`)
}

export const fetchProposal = (id: number) =>
  request<ProposalDetail>(`/admin/proposals/${id}`)

export const createManualProposal = (data: {
  preset_id: number
  name: string
  proposed_start?: string | null
}) =>
  request<Proposal>('/admin/proposals', {
    method: 'POST',
    body: JSON.stringify(data),
  })

export const applyProposalEvent = (id: number, event: ProposalEventInput) =>
  request<{ state: ProposalState }>(`/admin/proposals/${id}/event`, {
    method: 'POST',
    body: JSON.stringify({ event }),
  })

export const recordProposalVote = (
  id: number,
  data: { caster_id: string; decision: VoteDecision },
) =>
  request<void>(`/admin/proposals/${id}/votes`, {
    method: 'POST',
    body: JSON.stringify(data),
  })

export const recordProposalFeedback = (id: number, data: { raw_text: string }) =>
  request<{ id: number }>(`/admin/proposals/${id}/feedback`, {
    method: 'POST',
    body: JSON.stringify(data),
  })

// Test-Modus
export const fetchTestUsers = () =>
  request<TestUser[]>('/admin/test/users')

export const createTestUsers = (count: number) =>
  request<CreateTestUsersResult>('/admin/test/users', {
    method: 'POST',
    body: JSON.stringify({ count }),
  })

export const wipeTestUsers = () =>
  request<{ deleted: number }>('/admin/test/users', { method: 'DELETE' })

export const getTestTournamentOptions = () =>
  request<TestTournamentOptions>('/admin/test/tournaments/options')

export const createTestTournament = (data: CreateTestTournamentRequest) =>
  request<CreateTestTournamentResult>('/admin/test/tournaments', {
    method: 'POST',
    body: JSON.stringify(data),
  })

export const simulateTestRound = (tournamentId: number) =>
  request<SimulateTestRoundResult>(
    `/admin/test/tournaments/${tournamentId}/simulate-round`,
    { method: 'POST' },
  )

export const wipeTestData = () =>
  request<WipeTestDataResult>('/admin/test/wipe', { method: 'DELETE' })

export const fetchMatchEventPresets = (tournamentId: number, matchId: number) =>
  request<MatchEventPresetListResult>(
    `/admin/tournaments/${tournamentId}/matches/${matchId}/event-presets`
  )

export const applyMatchConvars = (
  tournamentId: number,
  matchId: number,
  data: ApplyMatchConvarsRequest,
) =>
  request<ApplyMatchConvarsResult>(
    `/admin/tournaments/${tournamentId}/matches/${matchId}/apply-convars`,
    {
      method: 'POST',
      body: JSON.stringify(data),
    }
  )

export const applyMatchEventPreset = (
  tournamentId: number,
  matchId: number,
  data: ApplyMatchEventPresetRequest,
) =>
  request<ApplyMatchEventPresetResult>(
    `/admin/tournaments/${tournamentId}/matches/${matchId}/apply-event-preset`,
    {
      method: 'POST',
      body: JSON.stringify(data),
    }
  )

export const createAdminTeam = (tournamentId: number, name: string) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams`, {
    method: 'POST',
    body: JSON.stringify({ name }),
  })

export const renameAdminTeam = (tournamentId: number, teamId: number, name: string) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams/${teamId}`, {
    method: 'PUT',
    body: JSON.stringify({ name }),
  })

export const deleteAdminTeam = (tournamentId: number, teamId: number) =>
  request<{ status: string; team_id: number }>(`/admin/tournaments/${tournamentId}/teams/${teamId}`, {
    method: 'DELETE',
  })

export const changeAdminCaptain = (tournamentId: number, teamId: number, discordId: string) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams/${teamId}/captain`, {
    method: 'PUT',
    body: JSON.stringify({ discord_id: discordId }),
  })

export const removeAdminTeamMember = (tournamentId: number, teamId: number, discordId: string) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams/${teamId}/members/${discordId}`, {
    method: 'DELETE',
  })

export const setAdminMemberLineup = (tournamentId: number, teamId: number, discordId: string, isBench: boolean, swapDiscordId?: string) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams/${teamId}/members/${discordId}/lineup`, {
    method: 'PATCH',
    body: JSON.stringify({ is_bench: isBench, swap_discord_id: swapDiscordId ?? null }),
  })

export const moveAdminTeamMember = (tournamentId: number, targetTeamId: number, data: TeamMoveRequest) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams/${targetTeamId}/members/move`, {
    method: 'POST',
    body: JSON.stringify(data),
  })

export const assignSignupToAdminTeam = (tournamentId: number, teamId: number, signupId: number) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams/${teamId}/signups/assign`, {
    method: 'POST',
    body: JSON.stringify({ signup_id: signupId }),
  })

export const addTeamMember = (
  tournamentId: number,
  teamId: number,
  discordId: string,
  discordName: string,
) =>
  request<Team>(`/admin/tournaments/${tournamentId}/teams/${teamId}/add-member`, {
    method: 'POST',
    body: JSON.stringify({ discord_id: discordId, discord_name: discordName }),
  })

export const deleteAdminSignup = (tournamentId: number, signupId: number) =>
  request<TournamentSignup>(`/admin/tournaments/${tournamentId}/signups/${signupId}`, {
    method: 'DELETE',
  })

export const addAdminSignupByName = (tournamentId: number, name: string) =>
  request<TournamentSignup>(`/admin/tournaments/${tournamentId}/signups`, {
    method: 'POST',
    body: JSON.stringify({ name }),
  })

export const checkinAdminParticipant = (tournamentId: number, discordId: string) =>
  request<{ checked_in: boolean; already_checked_in: boolean }>(
    `/admin/tournaments/${tournamentId}/checkins/${encodeURIComponent(discordId)}`,
    { method: 'POST' }
  )

export const fetchAdminCheckins = (tournamentId: number) =>
  request<{ discord_id: string; checked_in_at: string }[]>(`/admin/tournaments/${tournamentId}/checkins`)

// Groups & Bracket Generation
export const generateGroups = (tournamentId: number, numGroups: number = 4, slotMinutes?: number) =>
  request<{ groups_created: number; matches_created: number }>(
    `/admin/tournaments/${tournamentId}/groups/generate`,
    { method: 'POST', body: JSON.stringify({ num_groups: numGroups, slot_minutes: slotMinutes }) }
  )

export const rescheduleLeaguePlan = (tournamentId: number, start: string, slotMinutes: number) =>
  request<{ matches_updated: number }>(
    `/admin/tournaments/${tournamentId}/league/schedule`,
    { method: 'POST', body: JSON.stringify({ start, slot_minutes: slotMinutes }) }
  )

export const generateBracket = (tournamentId: number) =>
  request<{ bracket_matches_created: number }>(
    `/admin/tournaments/${tournamentId}/bracket/generate`,
    { method: 'POST' }
  )

// Auto-Lobby + Mini-Groups
export const triggerAutoLobby = (tournamentId: number) =>
  request<AutoLobbyRun>(
    `/admin/tournaments/${tournamentId}/auto-lobby/run`,
    { method: 'POST' },
  )

export const fetchMiniGroups = (tournamentId: number) =>
  request<BracketMiniGroup[]>(`/admin/tournaments/${tournamentId}/mini-groups`)

// Solo Signup
export const signupSolo = (tournamentId: number) =>
  request<void>(`/tournaments/${tournamentId}/signup`, { method: 'POST' })

export const checkinPlayer = (tournamentId: number) =>
  request<{ checked_in: boolean; already_checked_in: boolean }>(`/tournaments/${tournamentId}/checkin`, { method: 'POST' })

export const getCheckinStatus = (tournamentId: number) =>
  request<CheckinStatus>(`/tournaments/${tournamentId}/checkin-status`)

export const withdrawSolo = (tournamentId: number) =>
  request<void>(`/tournaments/${tournamentId}/signup`, { method: 'DELETE' })

export const kickMember = (tournamentId: number, teamId: number, discordId: string) =>
  request<void>(`/tournaments/${tournamentId}/teams/${teamId}/members/${discordId}`, { method: 'DELETE' })

export const inviteBySignup = (tournamentId: number, teamId: number, signupId: number) =>
  request<{ status: string }>(`/tournaments/${tournamentId}/teams/${teamId}/invite-by-signup/${signupId}`, { method: 'POST' })

export const leaveTeam = (tournamentId: number, teamId: number) =>
  request<void>(`/tournaments/${tournamentId}/teams/${teamId}/leave`, { method: 'DELETE' })

// Recruiting Status
export const setAdminRecruitingStatus = (tournamentId: number, teamId: number, recruitmentStatus: string) =>
  request<void>(`/admin/tournaments/${tournamentId}/teams/${teamId}/recruiting`, {
    method: 'PATCH',
    body: JSON.stringify({ recruitment_status: recruitmentStatus }),
  })

// Invitations
export const fetchMyInvitations = (tournamentId: number) =>
  request<TeamInvitation[]>(`/tournaments/${tournamentId}/my-invitations`)

export const acceptInvitation = (tournamentId: number, inviteId: number) =>
  request<void>(`/tournaments/${tournamentId}/invitations/${inviteId}/accept`, { method: 'POST' })

export const rejectInvitation = (tournamentId: number, inviteId: number) =>
  request<void>(`/tournaments/${tournamentId}/invitations/${inviteId}/reject`, { method: 'POST' })

// Applications
export const applyToTeam = (tournamentId: number, teamId: number, asBench = false) =>
  request<void>(`/tournaments/${tournamentId}/teams/${teamId}/apply`, {
    method: 'POST', body: JSON.stringify({ as_bench: asBench }),
  })

export const fetchTeamApplications = (tournamentId: number, teamId: number) =>
  request<TeamApplication[]>(`/tournaments/${tournamentId}/teams/${teamId}/applications`)

export const acceptApplication = (tournamentId: number, teamId: number, appId: number) =>
  request<void>(`/tournaments/${tournamentId}/teams/${teamId}/applications/${appId}/accept`, { method: 'POST' })

export const rejectApplication = (tournamentId: number, teamId: number, appId: number) =>
  request<void>(`/tournaments/${tournamentId}/teams/${teamId}/applications/${appId}/reject`, { method: 'POST' })

// Consent
export const fetchConsent = () => request<ConsentStatus>('/consent')
export const setConsent = (version: number = 2) =>
  request<ConsentStatus>('/consent', { method: 'POST', body: JSON.stringify({ consent_version: version }) })
export const revokeConsent = () => request<void>('/consent', { method: 'DELETE' })

// Profile
export const fetchMyProfile = () => request<UserProfile>('/profile')
export const updateMyProfile = (data: UserProfileUpdate) =>
  request<UserProfile>('/profile', { method: 'PUT', body: JSON.stringify(data) })

export const fetchMyDmOptout = () =>
  request<DmOptoutStatus>('/me/dm-optout')

export const setMyDmOptout = (scope: DmScope) =>
  request<DmOptoutStatus>('/me/dm-optout', {
    method: 'PUT',
    body: JSON.stringify({ scope }),
  })

export const clearMyDmOptout = (scope: DmScope) =>
  request<DmOptoutStatus>(`/me/dm-optout/${encodeURIComponent(scope)}`, {
    method: 'DELETE',
  })

export const uploadProfileAvatar = async (file: File): Promise<UserProfile> => {
  const formData = new FormData()
  formData.append('avatar', file)
  const res = await fetch(`${API_BASE}/profile/avatar`, {
    method: 'POST',
    credentials: 'include',
    body: formData,
  })
  if (res.status === 401) throw new AuthRequiredError()
  if (!res.ok) {
    const body = await res.json().catch(() => ({}))
    throw new ApiError(res.status, body.detail || 'Upload fehlgeschlagen')
  }
  return res.json()
}

// Leaderboard & Player Profiles
export const fetchLeaderboard = () => request<LeaderboardEntry[]>('/leaderboard')
export const fetchPlayerProfile = (discordName: string) =>
  request<PlayerProfile>(`/players/${encodeURIComponent(discordName)}`)

// --- Voice Channel Management ---
export const voiceMoveTeams = (tournamentId: number, matchId: number) =>
  request<VoiceTeamMoveResult>(
    `/admin/tournaments/${tournamentId}/voice/move-teams?match_id=${matchId}`,
    { method: 'POST' }
  )

export const voiceMoveSammelpunkt = (tournamentId: number) =>
  request<VoiceMoveResult>(
    `/admin/tournaments/${tournamentId}/voice/move-sammelpunkt`,
    { method: 'POST' }
  )

export const voiceMoveUser = (discordId: string, target: VoiceTarget) =>
  request<VoiceMoveResult>('/admin/voice/move-user', {
    method: 'POST',
    body: JSON.stringify({ discord_id: discordId, target }),
  })

// --- Draft ---
// fetchDraftHeroes liefert seit der Live-Heldenquelle Objekte statt nackter
// Strings (id/name/image_url) und steht weiter unten bei den Lobby-Funktionen.

export const startDraft = (matchId: number) =>
  request<DraftState>(`/draft/matches/${matchId}/start`, { method: 'POST' })

export const fetchDraftSession = (sessionId: number) =>
  request<DraftState>(`/draft/sessions/${sessionId}`)

export const submitDraftAction = (sessionId: number, heroName: string) =>
  request<DraftState>(`/draft/sessions/${sessionId}/action`, {
    method: 'POST',
    body: JSON.stringify({ hero_name: heroName, force: true }),
  })

// --- Ergebnis-Meldung, Leitstand & Stream-Marker ---
export const reportMatchResult = (
  tournamentId: number,
  matchId: number,
  data: MatchResultReportCreate,
) =>
  request<MatchResultReport>(
    `/tournaments/${tournamentId}/matches/${matchId}/report-result`,
    { method: 'POST', body: JSON.stringify(data) },
  )

export const fetchActionItems = (tournamentId: number) =>
  request<ActionItemsResult>(`/admin/tournaments/${tournamentId}/action-items`)

export const confirmResultReport = (reportId: number) =>
  request<{ status: string; match_id: number; winner_id: number }>(
    `/admin/result-reports/${reportId}/confirm`,
    { method: 'POST' },
  )

export const rejectResultReport = (reportId: number) =>
  request<{ status: string; report_id: number }>(
    `/admin/result-reports/${reportId}/reject`,
    { method: 'POST' },
  )

export const setMatchStreamFlag = (
  tournamentId: number,
  matchId: number,
  onStream: boolean,
) =>
  request<{ status: string; match_id: number; on_stream: boolean }>(
    `/admin/tournaments/${tournamentId}/matches/${matchId}/stream`,
    { method: 'PATCH', body: JSON.stringify({ on_stream: onStream }) },
  )

// --- Series Games ---
export const startSeriesGame = (tournamentId: number, matchId: number, gameNumber: number) =>
  request<{ game_id: number; game_number: number; games: unknown[] }>(
    `/admin/tournaments/${tournamentId}/matches/${matchId}/games/${gameNumber}/start`,
    { method: 'POST' }
  )

export const submitSeriesGameResult = (
  tournamentId: number,
  matchId: number,
  gameNumber: number,
  winnerTeam: 1 | 2,
  durationS?: number
) =>
  request<SeriesGameResult>(
    `/admin/tournaments/${tournamentId}/matches/${matchId}/games/${gameNumber}/result`,
    {
      method: 'POST',
      body: JSON.stringify({ winner_team: winnerTeam, duration_s: durationS ?? null }),
    }
  )

// --- Freie Draft-Lobbys (oeffentlich, kein Login) ---
//
// Eigener Request-Pfad statt request<T>: der wirft bei JEDEM 401 pauschal
// "Nicht authentifiziert" und verschluckt den Body. Hier sind 401/403 aber
// fachliche Antworten ("kein Captain", "anderes Team ist am Zug"), die will
// der Spieler wortwoertlich sehen.
async function lobbyRequest<T>(path: string, options?: RequestInit): Promise<T> {
  const res = await fetch(`${API_BASE}${path}`, {
    headers: { 'Content-Type': 'application/json', ...options?.headers },
    ...options,
  })
  if (!res.ok) {
    const body = await res.json().catch(() => ({}))
    throw new ApiError(res.status, body.detail || 'Der Draft antwortet gerade nicht')
  }
  return res.json()
}

export const fetchDraftHeroes = () => lobbyRequest<{ heroes: DraftHero[] }>('/draft/heroes')

export const createDraftLobby = (body: CreateLobbyBody) =>
  lobbyRequest<LobbyCredentials>('/draft/lobbies', {
    method: 'POST',
    body: JSON.stringify(body),
  })

export const fetchDraftLobby = (code: string) =>
  lobbyRequest<LobbyState>(`/draft/lobbies/${encodeURIComponent(code)}`)

export const submitDraftLobbyAction = (code: string, token: string, heroName: string) =>
  lobbyRequest<LobbyState>(`/draft/lobbies/${encodeURIComponent(code)}/action`, {
    method: 'POST',
    body: JSON.stringify({ token, hero_name: heroName }),
  })

// --- Auto-Observer (Admin) ---
export const fetchObserverSessions = () =>
  request<{ sessions: ObserverSession[] }>('/observer/sessions')

export const fetchObserverSession = (id: number) =>
  request<ObserverSessionDetail>(`/observer/sessions/${id}`)

export const createObserverSession = (body: {
  steam_match_id?: string
  scrim_match_id?: number
  draft_code?: string
  mode?: ObserverMode
}) =>
  request<ObserverSession>('/observer/sessions', {
    method: 'POST',
    body: JSON.stringify(body),
  })

export const setObserverMode = (id: number, mode: ObserverMode) =>
  request<ObserverSession>(`/observer/sessions/${id}/mode`, {
    method: 'POST',
    body: JSON.stringify({ mode }),
  })

export const retryObserverSession = (id: number) =>
  request<ObserverSession>(`/observer/sessions/${id}/retry`, { method: 'POST' })

export const finishObserverSession = (id: number) =>
  request<ObserverSession>(`/observer/sessions/${id}/finish`, { method: 'POST' })

export const fetchObserverBot2Lease = () =>
  request<ObserverBot2Lease>('/observer/bot2/lease')

export const setObserverBot2Lease = (reserved: boolean) =>
  request<ObserverBot2Lease>('/observer/bot2/lease', {
    method: 'POST',
    body: JSON.stringify({ reserved }),
  })

export const deliverMatchLobbyCode = (tournamentId: number, matchId: number) =>
  request<LobbyDeliveryResult>(`/admin/tournaments/${tournamentId}/matches/${matchId}/deliver-lobby-code`, {
    method: 'POST',
  })

export const deliverGroupMatchLobbyCode = (tournamentId: number, matchId: number) =>
  request<LobbyDeliveryResult>(`/admin/tournaments/${tournamentId}/group-matches/${matchId}/deliver-lobby-code`, {
    method: 'POST',
  })
