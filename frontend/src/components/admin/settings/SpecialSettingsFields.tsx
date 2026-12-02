import { RANK_NAMES } from '@/lib/rankLabel'
import Field from './Field'
import { INPUT_CLASS } from './options'
import type { SpecialSettingsState } from './specialSettings'

interface SpecialSettingsFieldsProps {
  idPrefix: string
  value: SpecialSettingsState
  onChange: (value: SpecialSettingsState) => void
}

export default function SpecialSettingsFields({
  idPrefix,
  value,
  onChange,
}: SpecialSettingsFieldsProps) {
  const update = (patch: Partial<SpecialSettingsState>) => onChange({ ...value, ...patch })

  return (
    <div className="space-y-4">
      <div className="grid gap-4 sm:grid-cols-2">
        <label className="flex items-center gap-3">
          <input type="checkbox" checked={value.requireSteamLink ?? false}
            onChange={(event) => update({ requireSteamLink: event.target.checked })}
            className="h-4 w-4 accent-primary" />
          Steam-Verknüpfung erforderlich
        </label>
        <Field id={`${idPrefix}-min-rank`} label="Mindestrang">
          <select id={`${idPrefix}-min-rank`} className={INPUT_CLASS} value={value.minRank ?? ''}
            onChange={(event) => update({ minRank: event.target.value === '' ? null : Number(event.target.value) })}>
            <option value="">Kein Mindestrang</option>
            {RANK_NAMES.map((rank, index) => <option key={rank} value={index + 1}>{rank}</option>)}
          </select>
        </Field>
      </div>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field
          id={`${idPrefix}-no-show-grace`}
          label="No-Show-Frist (Minuten)"
          hint="So lange wartet ein Team auf den Gegner, bevor du das Match kampflos werten kannst."
        >
          <input
            id={`${idPrefix}-no-show-grace`}
            type="number"
            min={1}
            value={value.noShowGrace}
            onChange={(event) => update({ noShowGrace: Math.max(1, Number(event.target.value) || 1) })}
            className={INPUT_CLASS}
          />
        </Field>

        <label className="flex cursor-pointer items-start gap-3 self-start rounded-lg border border-border px-3 py-2.5 sm:mt-7">
          <input
            type="checkbox"
            checked={value.excludeFromLeaderboard}
            onChange={(event) => update({ excludeFromLeaderboard: event.target.checked })}
            className="mt-0.5 h-4 w-4 accent-primary"
          />
          <span>
            <span className="block text-sm font-medium text-foreground">Von Rangliste ausschließen</span>
            <span className="block text-xs text-muted">Ergebnisse zählen nicht für die Rangliste, z. B. bei Testturnieren oder internen Cups.</span>
          </span>
        </label>

      </div>
    </div>
  )
}
