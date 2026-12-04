import { AlertTriangle } from 'lucide-react'
import type { AutoLobbyNotice as Notice, MatchKind } from '@/types/tournament'

interface AutoLobbyNoticeProps {
  notices?: Notice[]
  kind: MatchKind
  matchId: number
}

function reasonText(notice: Notice): string {
  return notice.reason === 'timeout'
    ? 'Steam hat nicht rechtzeitig geantwortet.'
    : 'Die Lobby-Erstellung ist fehlgeschlagen.'
}

function clockTime(value: string | null): string | null {
  if (!value) return null
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return null
  return date.toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' })
}

function stateText(notice: Notice): string {
  if (notice.state === 'stopped') {
    return `Die automatische Lobby ist ${notice.failures}-mal in Folge fehlgeschlagen und bleibt aus. Bitte die Lobby von Hand erstellen.`
  }
  if (notice.state === 'waiting') {
    const time = clockTime(notice.next_attempt_at)
    const attempt = `Versuch ${notice.failures} von ${notice.max_failures} fehlgeschlagen.`
    return time
      ? `${attempt} Nächster automatischer Versuch ab ${time} Uhr.`
      : `${attempt} Nächster automatischer Versuch im nächsten Durchlauf.`
  }
  return 'Bitte die Lobby von Hand erstellen.'
}

export default function AutoLobbyNotice({ notices, kind, matchId }: AutoLobbyNoticeProps) {
  const notice = notices?.find((entry) => entry.match_kind === kind && entry.match_id === matchId)
  if (!notice) return null
  return (
    <div
      role="status"
      className="flex items-start gap-2 rounded-lg border border-amber-500/25 bg-amber-500/10 p-3 text-sm text-amber-300"
    >
      <AlertTriangle size={16} className="mt-0.5 shrink-0" />
      <span className="min-w-0 break-words">
        {reasonText(notice)} {stateText(notice)}
      </span>
    </div>
  )
}
