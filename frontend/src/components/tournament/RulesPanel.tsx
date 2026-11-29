import { useQuery } from '@tanstack/react-query'
import ReactMarkdown from 'react-markdown'
import { ExternalLink } from 'lucide-react'
import { fetchRules } from '@/api/client'
import Card from '@/components/ui/Card'
import LoadingSpinner from '@/components/ui/LoadingSpinner'
import { TOURNAMENT_RULES_URL } from '@/lib/discord'

const legacyReference = /^die regeln finden sich im discord unter [„"“]?turnier regeln[„"“]?[.!]?$/iu

function tournamentAdditions(value?: string | null): string {
  const text = value?.trim() ?? ''
  return legacyReference.test(text) ? '' : text
}

function RulesMarkdown({ markdown, contents = false }: { markdown: string; contents?: boolean }) {
  const sections = contents ? markdown.split('\n').flatMap((line, index) => {
    const match = line.match(/^##\s+(.+)$/u)
    return match ? [{ title: match[1], id: `rules-section-${index + 1}` }] : []
  }) : []

  return (
    <div className="space-y-6">
      {sections.length > 1 && (
        <nav aria-label="Inhaltsverzeichnis" className="max-w-[72ch] rounded-lg border border-border bg-background/40 p-4">
          <h3 className="font-semibold text-foreground mb-3">Inhalt</h3>
          <ol className="grid gap-2 sm:grid-cols-2">
            {sections.map((section) => (
              <li key={section.id}>
                <a className="block py-1 text-sm text-primary hover:underline focus-visible:underline" href={`#${section.id}`}>{section.title}</a>
              </li>
            ))}
          </ol>
        </nav>
      )}
      <div className="prose prose-invert prose-amber max-w-[72ch] break-words prose-headings:font-semibold prose-headings:tracking-normal prose-h2:text-xl prose-h3:text-lg prose-p:leading-relaxed prose-li:my-1">
        <ReactMarkdown components={{
          h1: ({ children }) => <h2>{children}</h2>,
          h2: ({ children, node }) => <h3 id={contents && node?.position ? `rules-section-${node.position.start.line}` : undefined} className="scroll-mt-24">{children}</h3>,
          h3: ({ children }) => <h4>{children}</h4>,
          img: ({ alt }) => <span>{alt}</span>,
        }}>{markdown}</ReactMarkdown>
      </div>
    </div>
  )
}

export default function RulesPanel({ tournamentRules }: { tournamentRules?: string | null }) {
  const { data, isPending, isError } = useQuery({
    queryKey: ['rules'],
    queryFn: fetchRules,
    staleTime: 60_000,
  })
  const discordUrl = data?.discord_url || TOURNAMENT_RULES_URL
  const additions = tournamentAdditions(tournamentRules)

  return (
    <div className="space-y-5">
      <Card className="p-4 sm:p-8">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border pb-4 mb-5">
          <div>
            <h3 className="text-lg font-semibold text-foreground">Allgemeine Turnierregeln</h3>
            <p className="mt-1 text-sm text-muted">Es gelten die im Discord gepflegten Regeln.</p>
          </div>
          <a href={discordUrl} target="_blank" rel="noopener noreferrer" className="inline-flex items-center gap-2 text-sm text-primary hover:underline">
            Im Discord ansehen <ExternalLink size={14} aria-hidden="true" />
          </a>
        </div>
        {isPending ? (
          <LoadingSpinner className="py-8" />
        ) : data?.markdown ? (
          <>
            {(data.stale || isError) && <p role="status" className="mb-5 text-sm text-warning">Die Regeln konnten gerade nicht aktualisiert werden. Du siehst die zuletzt geladene Fassung.</p>}
            <RulesMarkdown markdown={data.markdown.replace(/^# Regeln\s*\n/u, '')} contents />
          </>
        ) : (
          <p role="status" className="text-sm text-muted">Das Regelwerk konnte gerade nicht geladen werden. Bitte lies die aktuellen Regeln über den Link zu Discord.</p>
        )}
      </Card>
      {additions && (
        <Card className="space-y-4 p-4 sm:p-8">
          <h3 className="text-lg font-semibold text-foreground">Ergänzungen für dieses Turnier</h3>
          <RulesMarkdown markdown={additions} />
        </Card>
      )}
    </div>
  )
}
