import { useState } from 'react'
import { AlertCircle, CalendarDays, ChevronDown, Plus, Trophy, Users } from 'lucide-react'
import { pluralize } from '@/lib/countLabel'
import Card from '@/components/ui/Card'
import Badge from '@/components/ui/Badge'
import Button from '@/components/ui/Button'
import { tournamentStart } from '@/lib/adminTournaments'
import type { AdminTournamentSummary } from '@/types/tournament'

function formatDate(value: string | null): string {
  if (!value) return 'offen'
  return new Date(value).toLocaleString('de-DE', {
    weekday: 'short',
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}

function signupLine(t: AdminTournamentSummary): string {
  if (t.team_size <= 1) return pluralize(t.signup_count, 'Anmeldung', 'Anmeldungen')
  return `${pluralize(t.team_count, 'Team', 'Teams')} · ${t.open_signup_count} Solo offen`
}

function nextStep(tournament: AdminTournamentSummary): { label: string; time: string | null } {
  switch (tournament.status) {
    case 'draft':
      return { label: 'Anmeldung öffnen', time: tournament.registration_start }
    case 'registration':
      return { label: 'Check-in', time: tournament.checkin_start ?? tournament.registration_end }
    case 'checkin':
      return { label: 'Spielbeginn', time: tournamentStart(tournament) }
    case 'group_phase':
      if (tournament.next_match_at) return { label: 'Nächstes Spiel', time: tournament.next_match_at }
      return tournament.tournament_mode === 'league'
        ? { label: 'Nächste Spiele', time: null }
        : { label: 'K.-o.-Phase', time: tournament.bracket_start }
    case 'bracket':
      return tournament.next_match_at
        ? { label: 'Nächstes Spiel', time: tournament.next_match_at }
        : { label: 'Laufende Spiele', time: null }
    default:
      return { label: 'Abgeschlossen', time: null }
  }
}

interface SidebarProps {
  tournaments: AdminTournamentSummary[]
  selectedId: number | null
  creating: boolean
  onSelect: (id: number) => void
  onCreate: () => void
}

export function TournamentSidebar({ tournaments, selectedId, creating, onSelect, onCreate }: SidebarProps) {
  const [expanded, setExpanded] = useState(false)
  const selected = tournaments.find((tournament) => tournament.id === selectedId)
  return (
    <Card className="p-3 sm:p-4">
      <div className="flex items-center justify-between gap-2 pb-3">
        <h2 className="text-sm font-semibold text-foreground">Turniere <span className="text-muted font-normal">({tournaments.length})</span></h2>
        <Button variant="secondary" size="sm" onClick={onCreate} aria-pressed={creating}>
          <Plus size={14} aria-hidden="true" />
          Erstellen
        </Button>
      </div>
      <div>
        <button type="button" aria-expanded={expanded} onClick={() => setExpanded(!expanded)} className="flex w-full min-h-11 cursor-pointer items-center justify-between gap-3 rounded-lg border border-border px-3 py-2 text-sm text-muted lg:hidden">
          <span className="min-w-0 truncate">{creating ? 'Neues Turnier' : selected?.name ?? 'Turniere auswählen'}</span>
          <ChevronDown size={16} className={expanded ? "shrink-0 rotate-180" : "shrink-0"} aria-hidden="true" />
        </button>
        <div className={`mt-3 border-t border-border pt-3 lg:mt-0 ${expanded ? "" : "hidden lg:block"}`}>
          <p className="mb-2 px-1 text-xs text-muted">Geplant und laufend</p>
          {tournaments.length === 0 ? (
            <p className="px-1 py-2 text-sm text-muted">Noch nichts geplant.</p>
          ) : (
            <ul className="space-y-2">
              {tournaments.map((t) => {
                const active = !creating && selectedId === t.id
                const step = nextStep(t)
                const count = t.pending_report_count
                return (
                  <li key={t.id}>
                    <button
                      type="button"
                      onClick={() => { onSelect(t.id); setExpanded(false) }}
                      aria-current={active}
                      className={`w-full rounded-lg border border-l-2 px-3 py-3 text-left transition-colors focus-visible:outline-2 focus-visible:outline-primary ${active ? 'border-primary/50 border-l-primary bg-primary/10' : 'border-border border-l-transparent hover:bg-card-hover'}`}
                    >
                      <span className="block wrap-anywhere text-sm font-semibold leading-snug text-foreground">{t.name}</span>
                      <span className="mt-2 flex flex-wrap items-center gap-1.5">
                        <Badge status={t.status} mode={t.tournament_mode} />
                        {t.is_test && <TestBadge />}
                      </span>
                      <span className="mt-3 flex items-start gap-1.5 text-xs text-muted">
                        <CalendarDays size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
                        <span>{step.label}{step.time ? <span className="block font-medium tabular-nums text-foreground">{formatDate(step.time)}</span> : null}</span>
                      </span>
                      {count > 0 && (
                        <span className="mt-2 flex items-center gap-1.5 text-xs font-medium text-warning">
                          <AlertCircle size={13} className="shrink-0" aria-hidden="true" />
                          {pluralize(count, 'offene Meldung', 'offene Meldungen')}
                        </span>
                      )}
                      {count === 0 && <span className="mt-2 block text-xs text-muted">Keine offenen Meldungen</span>}
                    </button>
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      </div>
    </Card>
  )
}

export function TestBadge() {
  return <span className="rounded-full bg-amber-500/15 px-2 py-0.5 text-[10px] font-medium text-amber-300">Test</span>
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-[11px] uppercase tracking-wider text-muted">{label}</dt>
      <dd className="min-w-0 truncate text-sm text-foreground" title={value}>{value}</dd>
    </div>
  )
}

export function TournamentSummaryCard({ tournament: t }: { tournament: AdminTournamentSummary }) {
  return (
    <Card>
      <div className="space-y-4">
        <div className="flex flex-wrap items-center gap-3">
          <Trophy size={20} className="shrink-0 text-primary" />
          <h2 className="min-w-0 flex-1 wrap-anywhere text-xl font-bold text-foreground">{t.name}</h2>
          <Badge status={t.status} mode={t.tournament_mode} />
          {t.is_test && <TestBadge />}
        </div>
        <dl className="grid grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-4">
          <Fact label="Anmeldung bis" value={formatDate(t.registration_end)} />
          <Fact label="Check-in ab" value={formatDate(t.checkin_start)} />
          <Fact label="Start" value={formatDate(tournamentStart(t))} />
          <Fact label="Teamgröße" value={t.team_size <= 1 ? 'Einzelspieler' : `${t.team_size} Spieler`} />
          <Fact label="Teams" value={String(t.team_count)} />
          <Fact label="Spieler in Teams" value={String(t.player_count)} />
          <Fact label="Anmeldungen" value={`${t.signup_count} (${t.open_signup_count} ohne Team)`} />
        </dl>
      </div>
    </Card>
  )
}

export function CollapsedTournamentRow({ tournament: t, onSelect }: { tournament: AdminTournamentSummary; onSelect: (id: number) => void }) {
  return (
    <button
      type="button"
      onClick={() => onSelect(t.id)}
      aria-expanded={false}
      className="flex w-full flex-wrap items-center gap-x-4 gap-y-1 rounded-xl border border-border bg-card/60 px-4 py-3 text-left transition-colors hover:border-border-hover hover:bg-card-hover"
    >
      <span className="min-w-0 basis-full truncate font-medium text-foreground sm:basis-auto sm:flex-1" title={t.name}>{t.name}</span>
      <Badge status={t.status} mode={t.tournament_mode} />
      {t.is_test && <TestBadge />}
      <span className="flex items-center gap-1 text-xs text-muted">
        <CalendarDays size={12} />
        Start {formatDate(tournamentStart(t))}
      </span>
      <span className="flex items-center gap-1 text-xs text-muted">
        <Users size={12} />
        {signupLine(t)}
      </span>
      <ChevronDown size={16} className="text-muted" />
    </button>
  )
}
