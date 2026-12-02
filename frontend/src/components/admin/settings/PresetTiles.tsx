import type { QuickPreset } from '@/types/tournament'
import { MATCH_FORMAT_OPTIONS, TEAM_FORMATION_OPTIONS } from './options'

interface PresetTilesProps {
  presets: QuickPreset[]
  loading: boolean
  failed: boolean
  selectedId: number | null
  onSelect: (preset: QuickPreset | null) => void
}

function labelOf<T extends string>(options: { value: T; label: string }[], value: T): string {
  return options.find((option) => option.value === value)?.label ?? value
}

function presetFacts(preset: QuickPreset): string {
  const size = `${preset.team_size}v${preset.team_size}`
  return [size, labelOf(MATCH_FORMAT_OPTIONS, preset.match_format), labelOf(TEAM_FORMATION_OPTIONS, preset.team_formation)].join(' · ')
}

export default function PresetTiles({ presets, loading, failed, selectedId, onSelect }: PresetTilesProps) {
  if (loading) return <p className="mb-5 text-sm text-muted">Vorlagen werden geladen …</p>
  if (failed) return <p className="mb-5 text-sm text-muted">Vorlagen konnten nicht geladen werden. Du kannst das Turnier trotzdem frei anlegen.</p>
  if (presets.length === 0) return null

  return (
    <section aria-labelledby="preset-tiles-heading" className="mb-6 space-y-2">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h3 id="preset-tiles-heading" className="text-sm font-medium text-foreground">Mit Vorlage starten</h3>
        {selectedId !== null && (
          <button type="button" onClick={() => onSelect(null)} className="text-xs text-primary underline-offset-2 hover:underline">
            Ohne Vorlage anlegen
          </button>
        )}
      </div>
      <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-4">
        {presets.map((preset) => {
          const selected = preset.id === selectedId
          const description = preset.description ?? preset.description_template ?? ''
          return (
            <button
              key={preset.id}
              type="button"
              aria-pressed={selected}
              onClick={() => onSelect(selected ? null : preset)}
              className={`flex flex-col items-start gap-1 rounded-lg border px-3 py-2.5 text-left transition-colors focus-visible:outline-2 focus-visible:outline-primary ${
                selected ? 'border-primary/60 bg-primary/10' : 'border-border hover:bg-card-hover'
              }`}
            >
              <span className="text-sm font-medium text-foreground">{preset.name}</span>
              <span className="text-xs text-foreground/80">{presetFacts(preset)}</span>
              {description && <span className="line-clamp-2 text-xs text-muted">{description}</span>}
            </button>
          )
        })}
      </div>
    </section>
  )
}
