import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { fetchCaptainPick, fetchQuickPresets, submitCaptainPick } from '@/api/client'
import type { CaptainPickView } from '@/types/tournament'
import { invalidateTournamentCaches } from './useTournament'

const ACTIVE_POLL_MS = 3_000
const WAITING_POLL_MS = 10_000

export function useQuickPresets(enabled = true) {
  return useQuery({
    queryKey: ['admin', 'quick-presets'],
    queryFn: fetchQuickPresets,
    select: (data) => data.presets ?? [],
    enabled,
    staleTime: 60_000,
  })
}

export function captainPickKey(tournamentId: number) {
  return ['tournaments', tournamentId, 'captain-pick'] as const
}

export function useCaptainPick(tournamentId: number, enabled: boolean) {
  return useQuery({
    queryKey: captainPickKey(tournamentId),
    queryFn: () => fetchCaptainPick(tournamentId),
    enabled: enabled && tournamentId > 0,
    refetchInterval: (query) => {
      const state = query.state.data?.captain_pick?.state
      if (state === 'active') return ACTIVE_POLL_MS
      return state === 'completed' ? false : WAITING_POLL_MS
    },
  })
}

export function useSubmitCaptainPick(tournamentId: number) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: ({ playerId, turnIndex }: { playerId: string; turnIndex: number }) =>
      submitCaptainPick(tournamentId, playerId, turnIndex),
    onSuccess: (view: CaptainPickView) => {
      qc.setQueryData(captainPickKey(tournamentId), view)
      if (view.captain_pick?.state !== 'active') invalidateTournamentCaches(qc, tournamentId)
    },
    onError: () => {
      qc.invalidateQueries({ queryKey: captainPickKey(tournamentId) })
    },
  })
}
