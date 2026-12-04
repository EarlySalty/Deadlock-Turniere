import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { AnimatePresence, motion } from 'framer-motion'
import { Eye } from 'lucide-react'
import LoadingSpinner from '@/components/ui/LoadingSpinner'
import DraftHintergrund from '@/components/draft/DraftHintergrund'
import RaumCode from '@/components/draft/RaumCode'
import TeamKarte from '@/components/draft/TeamKarte'
import BanLeiste from '@/components/draft/BanLeiste'
import TeamSpalte from '@/components/draft/TeamSpalte'
import HeroLeiste from '@/components/draft/HeroLeiste'
import BanStempel from '@/components/draft/BanStempel'
import PickAnsage from '@/components/draft/PickAnsage'
import Endkarten from '@/components/draft/Endkarten'
import LobbyBox from '@/components/draft/LobbyBox'
import KopierKnopf from '@/components/draft/KopierKnopf'
import RotesX from '@/components/draft/RotesX'
import { BLAU, GOLD, NEUTRAL, teamFarbe } from '@/components/draft/farben'
import {
  DraftApiFehler,
  useClaimCaptain,
  useCountdown,
  useCountdownText,
  useDraftAktion,
  useDraftHeroList,
  useLeaveCaptain,
  useLobbyRetry,
  usePhasenKopf,
  useReadyTeam,
  useRematch,
  useScrimLobby,
} from '@/hooks/useDraftLobby'
import { heroCardImageUrl, heroImageUrl, loescheClaimToken, raumUrl } from '@/hooks/draftLobbyState'
import type { DraftHero, DraftRaumZustand } from '@/types/draft'
import { pluralWord, pluralize } from '@/lib/countLabel'

interface Uebergang {
  art: 'ban' | 'pick'
  held: DraftHero
  team: 1 | 2
  teamName: string
}

function Kopf({ zustand }: { zustand: DraftRaumZustand }) {
  const rest = useCountdown(zustand.deadline_at)
  const text = useCountdownText(rest)
  const zug = usePhasenKopf(zustand.sequence, zustand.current_action_index)
  const rot = rest !== null && rest <= 5
  const abgelaufen = rest !== null && rest === 0
  const teamName = zug ? (zug.team === 1 ? zustand.team1.name : zustand.team2.name) : ''
  const farbe = zug ? teamFarbe(zug.team) : undefined
  const amZug = zug !== null && zustand.you.team === zug.team

  return (
    <div
      key={abgelaufen ? 'abgelaufen' : 'laeuft'}
      className={`draft-arena-heading relative z-20 flex flex-col items-center ${abgelaufen ? 'draft-shake' : ''}`}
    >
      <AnimatePresence mode="wait">
        <motion.div
          key={zustand.current_action_index}
          initial={{ y: 10, opacity: 0 }}
          animate={{ y: 0, opacity: 1 }}
          exit={{ y: 5, opacity: 0 }}
          transition={{ duration: 0.2 }}
          className="flex flex-col items-center"
        >
          <div className="text-xs font-semibold uppercase tracking-[0.22em] text-white/65">
            {zug?.label ?? ''}{' '}
            <span className="text-white/25">{zug?.anteil ?? ''}</span>
          </div>
          <div className="draft-arena-heading__zug wrap-anywhere" style={{ color: farbe }}>
            {zug ? `${teamName} · ${zug.action === 'ban' ? 'Bannen' : 'Pickt'}` : ''}
          </div>
        </motion.div>
      </AnimatePresence>
      {amZug && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          className="mt-2 rounded border border-emerald-500/40 bg-emerald-500/10 px-3 py-1 text-xs font-bold uppercase tracking-[0.14em] text-emerald-300"
        >
          Du bist dran
        </motion.div>
      )}
      {rest !== null && (
        <div className="draft-countdown" data-dringend={rot || undefined}>
          <span key={rest} className={`inline-block ${rot ? 'draft-shake' : ''}`}>
            {text}
          </span>
        </div>
      )}
    </div>
  )
}

function Warteraum({
  zustand,
  claimLaeuft,
  claimFehler,
  aktionsFehler,
  onClaim,
  onReady,
  onLeave,
}: {
  zustand: DraftRaumZustand
  claimLaeuft: boolean
  claimFehler: string | null
  aktionsFehler: string | null
  onClaim: (team: 1 | 2) => void
  onReady: () => void
  onLeave: () => void
}) {
  const beideBereit = zustand.team1.ready && zustand.team2.ready

  return (
    <div className="draft-waiting-screen relative min-h-[calc(100vh-4rem)] overflow-clip">
      <DraftHintergrund />
      <div className="relative z-10 mx-auto flex min-h-[calc(100vh-5rem)] max-w-3xl flex-col items-center justify-center gap-6 px-4 py-10">
        <div className="fade-in-up flex items-center gap-2 rounded-full border border-white/[0.08] bg-white/[0.03] px-4 py-1.5">
          <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-(--draft-gruen)" />
          <span className="text-[10px] uppercase tracking-[0.25em] text-white/50">
            Warten auf Spieler
          </span>
        </div>

        <motion.h1
          initial={{ y: 20, opacity: 0 }}
          animate={{ y: 0, opacity: 1 }}
          transition={{ duration: 0.4, ease: 'easeOut' }}
          className="max-w-full wrap-anywhere text-center uppercase"
        >
          <span style={{ color: GOLD }}>{zustand.team1.name}</span>{' '}
          <span className="align-middle text-sm font-bold text-white/30">vs</span>{' '}
          <span style={{ color: BLAU }}>{zustand.team2.name}</span>
        </motion.h1>

        <RaumCode code={zustand.code} />

        <div className="text-[9px] uppercase tracking-[0.3em] text-white/25">
          6v6 · {pluralize(zustand.bans_per_team, 'Ban', 'Bans')} ·{' '}
          {zustand.round_seconds > 0 ? `${zustand.round_seconds}s Timer` : 'ohne Timer'}
        </div>

        <div className="flex w-full flex-col items-center justify-center gap-4 md:flex-row md:gap-8">
          {([1, 2] as const).map((team) => (
            <div key={team} className="flex items-center gap-8">
              {team === 2 && <div className="hidden h-28 w-px bg-white/10 md:block" />}
              <TeamKarte
                team={team}
                name={team === 1 ? zustand.team1.name : zustand.team2.name}
                claimed={team === 1 ? zustand.team1.claimed : zustand.team2.claimed}
                ready={team === 1 ? zustand.team1.ready : zustand.team2.ready}
                duBistEs={zustand.you.team === team}
                gesperrt={claimLaeuft}
                onClaim={() => onClaim(team as 1 | 2)}
                onReady={onReady}
                onLeave={onLeave}
              />
            </div>
          ))}
        </div>

        {claimFehler && <p className="text-xs text-(--draft-rot)">{claimFehler}</p>}
        {aktionsFehler && <p className="text-xs text-(--draft-rot)">{aktionsFehler}</p>}

        {beideBereit && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            className="flex items-center gap-3"
          >
            <span className="h-10 w-10 animate-spin rounded-full border-2 border-(--draft-gruen)/30 border-t-(--draft-gruen)" />
            <span className="text-xs uppercase tracking-[0.25em] text-(--draft-gruen)">
              Draft startet...
            </span>
          </motion.div>
        )}

        <div className="flex flex-col items-center gap-3">
          <div className="flex items-center gap-2 text-xs text-white/30">
            <Eye size={13} />
            {zustand.spectators === 0
              ? 'Keine Zuschauer'
              : `${zustand.spectators} ${pluralWord(zustand.spectators, 'schaut', 'schauen')} zu`}
          </div>
          <motion.p
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            transition={{ delay: 0.7 }}
            className="text-[11px] text-white/25"
          >
            Teile den Raum-Link und übernimm deinen Captain-Platz. Beide Captains müssen Bereit
            drücken.
          </motion.p>
        </div>

        <Link
          to="/draft"
          className="mt-2 text-[9px] uppercase tracking-[0.3em] text-white/20 transition-colors hover:text-white/50"
        >
          Neuen Draft anlegen
        </Link>
      </div>
    </div>
  )
}

function DraftTisch({
  zustand,
  helden,
  vergeben,
  auswahl,
  onAuswahl,
  onBestaetigen,
  bestaetigtLaeuft,
  aktionsFehler,
  uebergang,
}: {
  zustand: DraftRaumZustand
  helden: DraftHero[]
  vergeben: Set<string>
  auswahl: string | null
  onAuswahl: (name: string | null) => void
  onBestaetigen: () => void
  bestaetigtLaeuft: boolean
  aktionsFehler: string | null
  uebergang: Uebergang | null
}) {
  const zug = usePhasenKopf(zustand.sequence, zustand.current_action_index)
  const amZug = zug !== null && zustand.you.team === zug.team
  const istBanZug = zug?.action === 'ban'
  const aktivesTeam = zug?.team ?? null
  const farbe = zug ? teamFarbe(zug.team) : NEUTRAL

  const banne = zustand.actions.filter((a) => a.action_type === 'ban')
  const picks1 = zustand.actions.filter((a) => a.action_type === 'pick' && a.team_slot === 1)
  const picks2 = zustand.actions.filter((a) => a.action_type === 'pick' && a.team_slot === 2)

  const portraits = useMemo(() => {
    const karte = new Map<string, string>()
    for (const h of helden) {
      const url = heroImageUrl(h.image_url)
      if (url) karte.set(h.name, url)
    }
    return karte
  }, [helden])

  const ausgewaehlt = helden.find((h) => h.name === auswahl) ?? null
  const aktiverSlot1 = !istBanZug && aktivesTeam === 1 ? picks1.length : null
  const aktiverSlot2 = !istBanZug && aktivesTeam === 2 ? picks2.length : null

  return (
    <div className="draft-arena-screen draft-arena-screen--live relative min-h-[calc(100vh-4rem)] overflow-clip">
      <DraftHintergrund mitte />
      <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
        <span className="max-w-full select-none wrap-anywhere text-center font-display text-4xl font-black uppercase text-white/[0.05] md:text-6xl">
          {zustand.team1.name}
          <span className="mx-3 text-[0.45em] align-middle">vs</span>
          {zustand.team2.name}
        </span>
      </div>

      <span className="absolute left-5 top-5 z-20 min-w-0 max-w-[calc(50%-2.5rem)] truncate text-[11px] font-black uppercase tracking-[0.25em]" style={{ color: GOLD }} title={zustand.team1.name}>
        {zustand.team1.name}
      </span>
      <span className="absolute right-5 top-5 z-20 min-w-0 max-w-[calc(50%-2.5rem)] truncate text-[11px] font-black uppercase tracking-[0.25em]" style={{ color: BLAU }} title={zustand.team2.name}>
        {zustand.team2.name}
      </span>

      <div className="relative z-20 flex flex-col items-center pt-4">
        <Kopf zustand={zustand} />
        <div className="mt-3">
          <BanLeiste
            bansProTeam={zustand.bans_per_team}
            banne={banne}
            aktivesTeam={aktivesTeam}
            istBanZug={!!istBanZug}
            portraits={portraits}
          />
        </div>
        {aktionsFehler && (
          <p className="mt-2 text-xs text-(--draft-rot)">{aktionsFehler}</p>
        )}
      </div>

      <div
        className="draft-sequence-strip relative z-20 mx-auto mt-5 flex max-w-[1580px] gap-1 overflow-x-auto px-4 pb-2 lg:px-8"
        role="list"
        aria-label="Draft-Reihenfolge"
      >
        {zustand.sequence.map((schritt) => {
          const fertig = schritt.index < zustand.current_action_index
          const aktuell = schritt.index === zustand.current_action_index
          return (
            <div
              key={schritt.index}
              role="listitem"
              title={`Schritt ${schritt.index + 1}: Team ${schritt.team} ${schritt.action === 'ban' ? 'bannt' : 'pickt'}`}
              aria-current={aktuell ? 'step' : undefined}
              className={`min-w-[30px] flex-1 border text-center ${aktuell ? 'border-(--draft-gold) bg-(--draft-gold)/15 text-(--draft-gold)' : fertig ? 'border-white/15 bg-white/5 text-white/50' : 'border-white/10 text-white/30'}`}
            >
              {schritt.action === 'ban' ? 'B' : 'P'}
              <span className="ml-1 text-[9px]">{schritt.team}</span>
            </div>
          )
        })}
      </div>

      <div className="draft-arena-layout relative z-20 mx-auto mt-5 grid w-full max-w-[1580px] grid-cols-2 items-start gap-3 px-4 pb-12 lg:grid-cols-[minmax(180px,230px)_minmax(0,1fr)_minmax(180px,230px)] lg:gap-6 lg:px-8">
        <div className="order-2 lg:order-1">
          <TeamSpalte team={1} name={zustand.team1.name} picks={picks1} aktiverSlot={aktiverSlot1} portraits={portraits} />
        </div>

        <div className="order-1 col-span-2 min-w-0 lg:order-2 lg:col-span-1">
          {ausgewaehlt && zug && !uebergang && (
            <div
              className="sticky top-20 z-30 mb-3 flex flex-wrap items-center gap-3 rounded-lg border border-(--draft-gold)/50 bg-(--draft-nacht)/95 p-3 shadow-xl backdrop-blur-md"
              role="status"
            >
              {heroImageUrl(ausgewaehlt.image_url) && (
                <img src={heroImageUrl(ausgewaehlt.image_url)!} alt="" className="h-14 w-12 rounded object-cover object-top" />
              )}
              <div className="min-w-0 flex-1">
                <div className="text-xs uppercase tracking-[0.16em] text-white/55">
                  {istBanZug ? 'Ban vorbereiten' : 'Pick vorbereiten'}
                </div>
                <div className="min-w-0 truncate text-lg font-bold text-white" title={ausgewaehlt.name}>{ausgewaehlt.name}</div>
              </div>
              <button
                type="button"
                onClick={() => onAuswahl(null)}
                className="rounded border border-white/20 px-3 py-2 text-sm text-white/75 hover:border-white/50"
              >
                Abbrechen
              </button>
              <button
                type="button"
                onClick={onBestaetigen}
                disabled={!amZug || bestaetigtLaeuft}
                className="rounded border border-(--draft-gold) bg-(--draft-gold) px-4 py-2 text-sm font-bold text-(--draft-tinte) hover:brightness-110 disabled:opacity-50"
              >
                {bestaetigtLaeuft ? 'Wird bestätigt …' : istBanZug ? 'Ban bestätigen' : 'Pick bestätigen'}
              </button>
            </div>
          )}
          <HeroLeiste
            helden={helden}
            vergeben={vergeben}
            modus={istBanZug ? 'ban' : 'pick'}
            amZug={amZug}
            auswahl={auswahl}
            farbe={farbe}
            onAuswahl={(name) => onAuswahl(auswahl === name ? null : name)}
          />
        </div>

        <div className="order-3 lg:order-3">
          <TeamSpalte team={2} name={zustand.team2.name} picks={picks2} aktiverSlot={aktiverSlot2} portraits={portraits} />
        </div>
      </div>

      <AnimatePresence>
        {uebergang && zug && (
          <>
            {uebergang.art === 'ban' ? (
              <BanStempel key="ban-stempel" held={uebergang.held} />
            ) : (
              <PickAnsage key="pick-ansage" held={uebergang.held} team={uebergang.team} teamName={uebergang.teamName} />
            )}
          </>
        )}
      </AnimatePresence>
    </div>
  )
}

function Endbild({
  zustand,
  splashQuellen,
  onRematch,
  rematchLaeuft,
  rematchFehler,
  onRetry,
  retryLaeuft,
  retryFehler,
}: {
  zustand: DraftRaumZustand
  splashQuellen: Map<string, string>
  onRematch: () => void
  rematchLaeuft: boolean
  rematchFehler: string | null
  onRetry: () => void
  retryLaeuft: boolean
  retryFehler: string | null
}) {
  const banne = zustand.actions.filter((a) => a.action_type === 'ban')
  const picks1 = zustand.actions.filter((a) => a.action_type === 'pick' && a.team_slot === 1)
  const picks2 = zustand.actions.filter((a) => a.action_type === 'pick' && a.team_slot === 2)

  return (
    <div className="draft-arena-screen relative min-h-[calc(100vh-4rem)] overflow-clip">
      <DraftHintergrund />
      <div className="relative z-10 mx-auto flex max-w-6xl flex-col items-center gap-6 px-4 py-10">
        <motion.div
          initial={{ letterSpacing: '1em', opacity: 0 }}
          animate={{ letterSpacing: '0.6em', opacity: 1 }}
          transition={{ delay: 0.1, duration: 0.8 }}
          className="text-[10px] uppercase text-white/40"
        >
          Draft abgeschlossen
        </motion.div>

        <h1 className="max-w-full wrap-anywhere text-center font-display text-4xl font-black uppercase md:text-5xl">
          <motion.span
            initial={{ x: -30, opacity: 0 }}
            animate={{ x: 0, opacity: 1 }}
            transition={{ delay: 0.15, duration: 0.5 }}
            style={{ color: GOLD }}
          >
            {zustand.team1.name}
          </motion.span>
          <span className="mx-3 text-lg text-white/30">vs</span>
          <motion.span
            initial={{ x: 30, opacity: 0 }}
            animate={{ x: 0, opacity: 1 }}
            transition={{ delay: 0.15, duration: 0.5 }}
            style={{ color: BLAU }}
          >
            {zustand.team2.name}
          </motion.span>
        </h1>

        <div className="fade-in-up flex items-center gap-6" style={{ animationDelay: '0.18s' }}>
          {banne.length === 0 ? (
            <span className="text-[10px] uppercase tracking-[0.25em] text-white/25">
              Keine Bans
            </span>
          ) : (
            banne.map((b) => {
              const bild = splashQuellen.get(b.hero_name)
              return (
                <div key={b.sequence_index} className="relative h-9 w-9 overflow-hidden rounded border border-white/10">
                  {bild && (
                    <img src={bild} alt={b.hero_name} className="h-full w-full object-cover opacity-35 grayscale" />
                  )}
                  <RotesX groesse={16} />
                </div>
              )
            })
          )}
        </div>

        <LobbyBox
          lobby={zustand.lobby}
          captainsBereit={
            zustand.team1.claimed && zustand.team1.ready && zustand.team2.claimed && zustand.team2.ready
          }
          istCaptain={zustand.you.team !== null}
          onRetry={onRetry}
          retryLaeuft={retryLaeuft}
          retryFehler={retryFehler}
        />

        <div className="flex w-full flex-col items-center gap-8 lg:flex-row lg:items-start lg:justify-center">
          <Endkarten team={1} name={zustand.team1.name} picks={picks1} splashQuellen={splashQuellen} />
          <Endkarten team={2} name={zustand.team2.name} picks={picks2} splashQuellen={splashQuellen} />
        </div>

        <div className="fade-in-up flex items-center gap-3" style={{ animationDelay: '0.75s' }}>
          <KopierKnopf text={raumUrl(zustand.code)} label="Teilen" />
          <motion.button
            whileHover={{ scale: 1.03 }}
            whileTap={{ scale: 0.95 }}
            type="button"
            onClick={onRematch}
            disabled={rematchLaeuft}
            className="rounded-lg bg-(--draft-gold) px-5 py-2 text-[10px] font-black uppercase tracking-[0.2em] text-(--draft-tinte) disabled:opacity-50"
          >
            Rematch
          </motion.button>
          <Link
            to="/draft"
            className="text-[10px] uppercase tracking-[0.2em] text-white/40 transition-colors hover:text-white/80"
          >
            Zurück
          </Link>
        </div>

        {rematchFehler && <p className="text-xs text-(--draft-rot)">{rematchFehler}</p>}
      </div>
    </div>
  )
}

export default function DraftBoard() {
  const { code } = useParams<{ code: string }>()
  const navigate = useNavigate()
  const lobby = useScrimLobby(code)
  const helden = useDraftHeroList()
  const claim = useClaimCaptain(code)
  const bereit = useReadyTeam(code)
  const verlassen = useLeaveCaptain(code)
  const aktion = useDraftAktion(code)
  const rematch = useRematch(code)
  const wiederholung = useLobbyRetry(code)
  const [auswahl, setAuswahl] = useState<string | null>(null)
  const [uebergang, setUebergang] = useState<Uebergang | null>(null)
  const bekanntRef = useRef<{ raum: string; anzahl: number } | null>(null)

  const heldenListe = useMemo(() => helden.data?.heroes ?? [], [helden.data])

  const splashQuellen = useMemo(() => {
    const karte = new Map<string, string>()
    for (const h of heldenListe) {
      const url = heroCardImageUrl(h.card_image_url, h.image_url)
      if (url) karte.set(h.name, url)
    }
    return karte
  }, [heldenListe])

  const vergeben = useMemo(
    () => new Set((lobby.data?.actions ?? []).map((a) => a.hero_name)),
    [lobby.data],
  )

  useEffect(() => {
    const s = lobby.data
    if (!s) return
    if (!bekanntRef.current || bekanntRef.current.raum !== s.code) {
      bekanntRef.current = { raum: s.code, anzahl: s.actions.length }
      return
    }
    if (s.actions.length < bekanntRef.current.anzahl) {
      bekanntRef.current.anzahl = s.actions.length
      return
    }
    if (s.actions.length > bekanntRef.current.anzahl) {
      const neu = s.actions[s.actions.length - 1]
      bekanntRef.current.anzahl = s.actions.length
      const held = heldenListe.find((h) => h.name === neu.hero_name)
      if (!held || s.phase !== 'laeuft') return
      const id = window.setTimeout(() => {
        setAuswahl(null)
        setUebergang({
          art: neu.action_type,
          held,
          team: neu.team_slot,
          teamName: neu.team_slot === 1 ? s.team1.name : s.team2.name,
        })
      }, 0)
      return () => window.clearTimeout(id)
    }
  }, [lobby.data, heldenListe])

  useEffect(() => {
    if (!uebergang) return
    const id = window.setTimeout(
      () => setUebergang(null),
      uebergang.art === 'ban' ? 2000 : 1300,
    )
    return () => window.clearTimeout(id)
  }, [uebergang])

  if (lobby.isLoading) {
    return (
      <div className="flex min-h-[50vh] items-center justify-center">
        <LoadingSpinner />
      </div>
    )
  }

  if (lobby.isError || !lobby.data) {
    const meldung =
      lobby.error instanceof DraftApiFehler && lobby.error.status === 404
        ? 'Diesen Draft gibt es nicht. Vielleicht ein Tippfehler im Code?'
        : 'Der Draft antwortet gerade nicht, bitte die Seite neu laden.'
    return (
      <div className="mx-auto max-w-lg px-4 py-24 text-center">
        <h1 className="text-2xl text-foreground">Raum nicht gefunden</h1>
        <p className="mt-2 text-sm text-muted">{meldung}</p>
        <Link to="/draft" className="mt-6 inline-block text-xs text-primary hover:underline">
          Neuen Draft anlegen
        </Link>
      </div>
    )
  }

  const zustand = lobby.data
  const claimFehler =
    claim.isError && claim.error instanceof Error ? claim.error.message : null
  const aktionsFehler =
    bereit.isError && bereit.error instanceof Error
      ? bereit.error.message
      : verlassen.isError && verlassen.error instanceof Error
        ? verlassen.error.message
        : aktion.isError && aktion.error instanceof Error
          ? aktion.error.message
          : null

  const bestaetigen = () => {
    if (!auswahl || !code) return
    aktion.mutate(auswahl, {
      onSuccess: () => setAuswahl(null),
    })
  }

  const rematchStarten = () => {
    if (!code) return
    rematch.mutate(undefined, {
      onSuccess: (raum) => {
        setAuswahl(null)
        bekanntRef.current = null
        navigate(`/draft/${raum.code}`)
      },
    })
  }

  return (
    <div className="relative">
      <AnimatePresence mode="wait">
        {zustand.phase === 'warteraum' && (
          <motion.div
            key="warteraum"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0, scale: 0.9 }}
            transition={{ duration: 0.3, ease: 'easeOut' }}
          >
            <Warteraum
              zustand={zustand}
              claimLaeuft={claim.isPending}
              claimFehler={claimFehler}
              aktionsFehler={aktionsFehler}
              onClaim={(team) => claim.mutate(team)}
              onReady={() => bereit.mutate({})}
              onLeave={() =>
                verlassen.mutate(
                  {},
                  {
                    onSuccess: () => {
                      if (code) loescheClaimToken(code)
                      setAuswahl(null)
                    },
                  },
                )
              }
            />
          </motion.div>
        )}
        {zustand.phase === 'laeuft' && (
          <motion.div
            key="laeuft"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0, scale: 0.95 }}
            transition={{ duration: 0.3, ease: 'easeOut' }}
          >
            <DraftTisch
              zustand={zustand}
              helden={heldenListe}
              vergeben={vergeben}
              auswahl={auswahl}
              onAuswahl={setAuswahl}
              onBestaetigen={bestaetigen}
              bestaetigtLaeuft={aktion.isPending}
              aktionsFehler={aktionsFehler}
              uebergang={uebergang}
            />
          </motion.div>
        )}
        {zustand.phase === 'abgeschlossen' && (
          <motion.div
            key="abgeschlossen"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.3, ease: 'easeOut' }}
          >
            <Endbild
              zustand={zustand}
              splashQuellen={splashQuellen}
              onRematch={rematchStarten}
              rematchLaeuft={rematch.isPending}
              rematchFehler={
                rematch.isError && rematch.error instanceof Error ? rematch.error.message : null
              }
              onRetry={() => wiederholung.mutate({})}
              retryLaeuft={wiederholung.isPending}
              retryFehler={
                wiederholung.isError
                  ? wiederholung.error instanceof Error
                    ? wiederholung.error.message
                    : 'Unbekannter Fehler'
                  : null
              }
            />
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  )
}
