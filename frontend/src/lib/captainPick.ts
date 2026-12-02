import type { CaptainPickPlayer, CaptainPickView } from '@/types/tournament'

export type PlayerNames = ReadonlyMap<string, CaptainPickPlayer>

export function mergePlayerNames(previous: PlayerNames, view: CaptainPickView | undefined): PlayerNames {
  if (!view?.captain_pick) return previous
  const next = new Map(previous)
  for (const player of [...view.captain_pick.pool, ...(view.players ?? [])]) {
    const known = next.get(player.discord_id)
    next.set(player.discord_id, { ...known, ...player, display_name: player.display_name ?? known?.display_name ?? null })
  }
  return next
}

export function secondsLeft(deadline: string | null | undefined, now: number): number | null {
  if (!deadline) return null
  const at = Date.parse(deadline)
  if (!Number.isFinite(at)) return null
  return Math.max(0, Math.ceil((at - now) / 1000))
}

export function formatCountdown(seconds: number): string {
  const minutes = Math.floor(seconds / 60)
  const rest = seconds % 60
  return `${minutes}:${String(rest).padStart(2, '0')}`
}

export function pickErrorMessage(status: number | undefined, detail: string | undefined): string {
  if (detail) return detail
  if (status === 403) return 'Du bist gerade nicht dran.'
  if (status === 409) return 'Der Pick ist nicht mehr möglich. Die Ansicht ist aktualisiert.'
  if (status === 404) return 'Für dieses Turnier läuft kein Captain-Pick.'
  return 'Der Pick konnte nicht gespeichert werden.'
}
