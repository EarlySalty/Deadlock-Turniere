import { isLeague } from '@/lib/league'
import type { TournamentStatus } from '@/types/tournament'

interface BadgeProps {
  status: TournamentStatus
  mode?: string | null
  label?: string
  className?: string
}

const statusConfig: Record<TournamentStatus, { label: string; style: string }> = {
  draft: { label: 'Entwurf', style: 'border-white/10 text-muted bg-white/5' },
  registration: { label: 'Anmeldung offen', style: 'border-success/30 text-success bg-success/10' },
  checkin: { label: 'Check-in', style: 'border-amber-500/30 text-amber-300 bg-amber-500/10' },
  group_phase: { label: 'Gruppenphase', style: 'border-accent/30 text-accent bg-accent/10' },
  bracket: { label: 'K.-o.-Phase', style: 'border-primary/30 text-primary bg-primary/10' },
  completed: { label: 'Abgeschlossen', style: 'border-white/10 text-muted bg-white/5' },
  archived: { label: 'Archiviert', style: 'border-white/10 text-muted bg-white/5' },
}

export default function Badge({ status, mode, label, className = '' }: BadgeProps) {
  const config = statusConfig[status]
  const statusLabel = label ?? (status === 'group_phase' && isLeague(mode) ? 'Läuft' : config.label)
  return (
    <span className={`inline-flex items-center whitespace-nowrap rounded-md border px-2 py-0.5 text-xs font-semibold ${config.style} ${className}`}>
      {statusLabel}
    </span>
  )
}
