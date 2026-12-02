import DateTimeInput from '@/components/ui/DateTimeInput'
import {
  PICK_SECONDS_MAX,
  PICK_SECONDS_MIN,
  clampPickSeconds,
  inviteModeForFormation,
  type PugSettings,
} from '@/lib/pugSettings'
import type { InviteMode, TeamFormation } from '@/types/tournament'
import ChoiceCards from './ChoiceCards'
import Field from './Field'
import { INPUT_CLASS, MATCH_FORMAT_OPTIONS, PLAYER_INVITE_MODE_OPTIONS, TEAM_FORMATION_OPTIONS } from './options'
import type { SpecialSettingsState } from './specialSettings'

interface TeamFormationFieldsProps {
  idPrefix: string
  pug: PugSettings
  special: SpecialSettingsState
  onPugChange: (value: PugSettings) => void
  onSpecialChange: (value: SpecialSettingsState) => void
  locked?: boolean
  formatLocked?: boolean
}

export default function TeamFormationFields({
  idPrefix,
  pug,
  special,
  onPugChange,
  onSpecialChange,
  locked = false,
  formatLocked = false,
}: TeamFormationFieldsProps) {
  const updatePug = (patch: Partial<PugSettings>) => onPugChange({ ...pug, ...patch })
  const updateSpecial = (patch: Partial<SpecialSettingsState>) => onSpecialChange({ ...special, ...patch })

  const changeFormation = (teamFormation: TeamFormation) => {
    updatePug({ teamFormation })
    const inviteMode = inviteModeForFormation(teamFormation, special.inviteMode)
    if (inviteMode !== special.inviteMode) updateSpecial({ inviteMode })
  }

  return (
    <div className="space-y-4">
      <ChoiceCards
        name={`${idPrefix}-team-formation`}
        legend="Teambildung"
        options={TEAM_FORMATION_OPTIONS}
        value={pug.teamFormation}
        onChange={changeFormation}
        disabled={locked}
        hint={locked ? 'Die Teambildung lässt sich nur vor dem Check-in ändern.' : undefined}
      />

      {pug.teamFormation === 'players' && (
        <ChoiceCards<InviteMode>
          name={`${idPrefix}-invite-mode`}
          legend="Einladungen unter Spielern"
          options={PLAYER_INVITE_MODE_OPTIONS}
          value={special.inviteMode === 'solo_only' ? 'always' : special.inviteMode}
          onChange={(inviteMode) => updateSpecial({ inviteMode })}
          disabled={locked}
        />
      )}

      {pug.teamFormation === 'players' && special.inviteMode === 'window' && (
        <div className="grid gap-4 sm:grid-cols-2">
          <Field id={`${idPrefix}-invite-start`} label="Einladungen möglich ab">
            <DateTimeInput
              id={`${idPrefix}-invite-start`}
              value={special.inviteWindowStart}
              onChange={(event) => updateSpecial({ inviteWindowStart: event.target.value })}
              className={INPUT_CLASS}
            />
          </Field>
          <Field id={`${idPrefix}-invite-end`} label="Einladungen möglich bis">
            <DateTimeInput
              id={`${idPrefix}-invite-end`}
              value={special.inviteWindowEnd}
              onChange={(event) => updateSpecial({ inviteWindowEnd: event.target.value })}
              className={INPUT_CLASS}
            />
          </Field>
        </div>
      )}

      {pug.teamFormation === 'captain_pick' && (
        <Field
          id={`${idPrefix}-pick-seconds`}
          label="Zeit pro Pick (Sekunden)"
          hint={`Zwischen ${PICK_SECONDS_MIN} und ${PICK_SECONDS_MAX} Sekunden. Läuft die Zeit ab, wählt der Bot den Spieler, der die Teams am besten ausgleicht.`}
          className="sm:max-w-xs"
        >
          <input
            id={`${idPrefix}-pick-seconds`}
            type="number"
            min={PICK_SECONDS_MIN}
            max={PICK_SECONDS_MAX}
            step={10}
            value={pug.captainPickSeconds}
            disabled={locked}
            onChange={(event) => updatePug({ captainPickSeconds: Number(event.target.value) })}
            onBlur={() => updatePug({ captainPickSeconds: clampPickSeconds(pug.captainPickSeconds) })}
            className={INPUT_CLASS}
          />
        </Field>
      )}

      <ChoiceCards
        name={`${idPrefix}-match-format`}
        legend="Format"
        options={MATCH_FORMAT_OPTIONS}
        value={pug.matchFormat}
        onChange={(matchFormat) => updatePug({ matchFormat })}
        disabled={locked || formatLocked}
      />

      <label className="flex cursor-pointer items-start gap-3 rounded-lg border border-border px-3 py-2.5">
        <input
          type="checkbox"
          checked={pug.discordMirror}
          onChange={(event) => updatePug({ discordMirror: event.target.checked })}
          className="mt-0.5 h-4 w-4 accent-primary"
        />
        <span>
          <span className="block text-sm font-medium text-foreground">In Discord spiegeln</span>
          <span className="block text-xs text-muted">Anmeldung, Check-in und Teams erscheinen zusätzlich als Beitrag im Turnierkanal.</span>
        </span>
      </label>
    </div>
  )
}
