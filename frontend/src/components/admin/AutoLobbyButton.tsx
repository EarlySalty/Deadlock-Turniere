import { useState } from 'react'
import { Sparkles, AlertCircle, CheckCircle2 } from 'lucide-react'
import Button from '@/components/ui/Button'
import { useTriggerAutoLobby } from '@/hooks/useTournament'
import { pluralize } from '@/lib/countLabel'
import type { AutoLobbyRun } from '@/types/tournament'

interface AutoLobbyButtonProps {
  tournamentId: number
  enabled: boolean
}

type Feedback = { kind: 'success' | 'error'; text: string }

function runFeedback(run: AutoLobbyRun): Feedback {
  if (!run.active) {
    return { kind: 'error', text: 'Keine Karte gepostet: Die Discord-Lobbykarte ist für dieses Turnier aus, es ist ein Testturnier oder Lobbykarten sind global noch nicht freigeschaltet.' }
  }
  if (run.created === 0 && run.failed === 0 && run.deferred === 0 && run.skipped === 0) {
    return { kind: 'success', text: 'Keine spielbereiten Matches ohne Lobby-Karte gefunden.' }
  }
  const parts = [
    `${pluralize(run.created, 'Lobby-Karte', 'Lobby-Karten')} in Discord gepostet`,
    `${run.skipped} übersprungen (vor dem Starttermin der Lobbykarten bereit oder kein Discord-Versand eingerichtet)`,
    `${run.failed} fehlgeschlagen`,
    run.deferred > 0 ? `${run.deferred} hatten schon eine Karte` : null,
    run.failed > 0
      ? 'Bei Ligaturnieren versucht es der nächste automatische Durchlauf nach der Wartezeit erneut, bei allen anderen Turnieren den Button erneut drücken'
      : null,
  ].filter((part): part is string => part !== null)
  const kind = run.failed > 0 ? 'error' : 'success'
  return { kind, text: parts.join(', ') }
}

export default function AutoLobbyButton({ tournamentId, enabled }: AutoLobbyButtonProps) {
  const triggerMutation = useTriggerAutoLobby()
  const [feedback, setFeedback] = useState<Feedback | null>(null)

  const handleClick = () => {
    setFeedback(null)
    triggerMutation.mutate(tournamentId, { onSuccess: (run) => setFeedback(runFeedback(run)) })
  }

  return (
    <div className="flex flex-wrap items-center gap-3">
      <Button
        variant="secondary"
        size="sm"
        disabled={triggerMutation.isPending}
        onClick={handleClick}
      >
        <Sparkles size={14} />
        {triggerMutation.isPending ? 'Karten werden gepostet…' : 'Lobby-Karten in Discord posten'}
      </Button>

      {!enabled && (
        <span className="text-xs text-amber-300">
          Die Discord-Lobbykarte ist aus. Der Button postet dann keine Karten.
        </span>
      )}

      {feedback && !triggerMutation.isError && (
        <span
          role="status"
          className={`flex items-center gap-1 text-xs ${feedback.kind === 'error' ? 'text-red-400' : 'text-success'}`}
        >
          {feedback.kind === 'error' ? <AlertCircle size={12} /> : <CheckCircle2 size={12} />}
          {feedback.text}
        </span>
      )}

      {triggerMutation.isError && (
        <span className="flex items-center gap-1 text-xs text-red-400">
          <AlertCircle size={12} />
          {triggerMutation.error instanceof Error
            ? triggerMutation.error.message
            : 'Posten fehlgeschlagen'}
        </span>
      )}
    </div>
  )
}
