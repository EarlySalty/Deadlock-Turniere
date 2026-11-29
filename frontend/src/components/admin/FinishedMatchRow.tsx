import type { ReactNode } from 'react'
import Button from '@/components/ui/Button'
import { ChevronDown, PencilLine, Trophy } from 'lucide-react'

interface FinishedMatchRowProps {
  title: string
  team1Name: string
  team2Name: string
  winnerSide: 1 | 2 | null
  score: string | null
  statusText: string
  expanded: boolean
  onToggle: () => void
  onCorrect?: () => void
  notice?: ReactNode
  children: ReactNode
}

function teamClass(side: 1 | 2, winnerSide: 1 | 2 | null): string {
  if (winnerSide === null) return 'text-foreground'
  return winnerSide === side ? 'font-semibold text-foreground' : 'text-muted'
}

export default function FinishedMatchRow({
  title,
  team1Name,
  team2Name,
  winnerSide,
  score,
  statusText,
  expanded,
  onToggle,
  onCorrect,
  notice,
  children,
}: FinishedMatchRowProps) {
  const winnerName = winnerSide === 1 ? team1Name : winnerSide === 2 ? team2Name : null

  return (
    <div className="rounded-xl border border-border bg-background/40">
      <div className="flex flex-col gap-3 px-4 py-3 sm:flex-row sm:items-center">
        <div className="min-w-0 flex-1 space-y-1">
          <div className="text-xs text-muted">{title}</div>
          <div className="flex flex-wrap items-baseline gap-x-2 text-sm">
            <span className={`break-words ${teamClass(1, winnerSide)}`}>{team1Name}</span>
            <span className="font-semibold text-muted">{score ?? 'vs'}</span>
            <span className={`break-words ${teamClass(2, winnerSide)}`}>{team2Name}</span>
          </div>
          <div className="flex items-center gap-1 text-xs">
            {winnerName ? (
              <span className="flex items-center gap-1 text-success">
                <Trophy size={12} />
                Sieg: {winnerName}
              </span>
            ) : (
              <span className="text-muted">{statusText}</span>
            )}
          </div>
        </div>
        <div className="flex shrink-0 flex-wrap gap-2">
          {onCorrect && (
            <Button variant="secondary" size="sm" onClick={onCorrect}>
              <PencilLine size={14} />
              Korrigieren
            </Button>
          )}
          <Button variant="ghost" size="sm" aria-expanded={expanded} onClick={onToggle}>
            <ChevronDown size={14} className={`transition-transform ${expanded ? 'rotate-180' : ''}`} />
            {expanded ? 'Zuklappen' : 'Details'}
          </Button>
        </div>
      </div>
      {notice && <div className="px-4 pb-3">{notice}</div>}
      {expanded && <div className="space-y-4 border-t border-border p-4">{children}</div>}
    </div>
  )
}
