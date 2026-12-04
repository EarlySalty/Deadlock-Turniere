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
        {reasonText(notice)} Ein Mod kann die Lobby hier erneut erstellen, oder über den Knopf auf der Discord-Lobbykarte, falls eine gepostet wurde.
      </span>
    </div>
  )
}
