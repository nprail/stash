import { useQuery } from '@tanstack/react-query'
import hljs from 'highlight.js/lib/common'
import { Download, FileQuestion } from 'lucide-react'
import { lazy, Suspense, useMemo } from 'react'
import remarkGfm from 'remark-gfm'
import { Button, Spinner } from '@/components/ui'
import { Thumb } from '@/components/FileIcon'
import { kindOf, LANG, type Kind } from '@/lib/files'
import { bytes } from '@/lib/format'
import type { Entry } from '@/lib/types'

const Markdown = lazy(() => import('react-markdown'))

export interface PreviewSource {
  name: string; ext: string | null; mime: string | null; size?: number
  contentUrl: string; downloadUrl: string
  loadText: (max: number) => Promise<{ text: string; truncated: boolean }>
  loadOffice?: () => Promise<{ segments: { loc: string; text: string }[]; truncated: boolean }>
}

export function kindFor(s: Pick<PreviewSource, 'name' | 'ext' | 'mime'>): Kind {
  return kindOf({ is_dir: false, ext: s.ext, mime: s.mime, name: s.name })
}

function Loading() { return <div className="flex h-full min-h-40 items-center justify-center"><Spinner className="h-6 w-6" /></div> }
function Failed({ s, msg }: { s: PreviewSource; msg?: string }) {
  return <Generic s={s} note={msg ?? 'This file can’t be previewed.'} />
}

function Generic({ s, note }: { s: PreviewSource; note?: string }) {
  const e = { id: 0, name: s.name, path: '', is_dir: false, size: s.size ?? 0, mtime: 0, mime: s.mime, ext: s.ext, access: 'read' } as Entry
  return (
    <div className="flex h-full min-h-60 flex-col items-center justify-center gap-4 p-8 text-center">
      <Thumb e={e} className="h-24 w-24 rounded-xl" />
      <div><div className="text-base font-semibold">{s.name}</div>{s.size != null && <div className="text-sm text-muted">{bytes(s.size)}</div>}</div>
      <p className="flex items-center gap-2 text-sm text-muted"><FileQuestion className="h-4 w-4" />{note ?? 'No preview available for this file type.'}</p>
      <a href={s.downloadUrl}><Button variant="primary" icon={<Download className="h-4 w-4" />}>Download</Button></a>
    </div>
  )
}

function TextView({ s, kind }: { s: PreviewSource; kind: Kind }) {
  const q = useQuery({ queryKey: ['preview-text', s.contentUrl], queryFn: () => s.loadText(1_000_000), staleTime: 60_000 })
  const lang = LANG[(s.ext ?? '').toLowerCase()] ?? (s.ext ?? '').toLowerCase()
  const html = useMemo(() => {
    if (!q.data) return ''
    const t = q.data.text
    try {
      if (kind === 'code' && lang && hljs.getLanguage(lang)) return hljs.highlight(t, { language: lang, ignoreIllegals: true }).value
    } catch { /* fall through */ }
    return t.replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]!)
  }, [q.data, kind, lang])
  if (q.isLoading) return <Loading />
  if (q.isError) return <Failed s={s} />
  if (q.data!.text.includes('\u0000')) return <Failed s={s} msg="This looks like a binary file." />
  const lines = html.split('\n')
  return (
    <div className="h-full overflow-auto bg-surface-2/50 font-mono text-[13px] leading-6">
      <table className="min-w-full border-collapse"><tbody>
        {lines.map((l, i) => (
          <tr key={i}><td className="select-none whitespace-nowrap border-r border-line px-3 text-right align-top text-xs text-muted/70">{i + 1}</td>
            <td className="whitespace-pre px-4 align-top hljs" dangerouslySetInnerHTML={{ __html: l || ' ' }} /></tr>
        ))}
      </tbody></table>
      {q.data!.truncated && <div className="border-t border-line bg-warn-soft px-4 py-2 text-xs text-warn">Showing the first 1 MB. Download the file to see everything.</div>}
    </div>
  )
}

function MarkdownView({ s }: { s: PreviewSource }) {
  const q = useQuery({ queryKey: ['preview-text', s.contentUrl], queryFn: () => s.loadText(1_000_000), staleTime: 60_000 })
  if (q.isLoading) return <Loading />
  if (q.isError) return <Failed s={s} />
  return (
    <div className="h-full overflow-auto px-8 py-6">
      <article className="prose-stash mx-auto max-w-3xl">
        <Suspense fallback={<Loading />}>
          <Markdown remarkPlugins={[remarkGfm]} components={{
            a: ({ href, children }) => <a href={href} target="_blank" rel="noopener noreferrer nofollow">{children}</a>,
            img: ({ alt }) => <span className="italic text-muted">[image: {alt}]</span>,
            code: ({ className, children }) => {
              const m = /language-(\w+)/.exec(className ?? '')
              const text = String(children).replace(/\n$/, '')
              if (m && hljs.getLanguage(m[1])) return <code className="hljs" dangerouslySetInnerHTML={{ __html: hljs.highlight(text, { language: m[1], ignoreIllegals: true }).value }} />
              return <code className={className}>{children}</code>
            },
          }}>{q.data!.text}</Markdown>
        </Suspense>
      </article>
    </div>
  )
}

function OfficeView({ s }: { s: PreviewSource }) {
  const q = useQuery({ queryKey: ['preview-office', s.contentUrl], enabled: !!s.loadOffice, queryFn: () => s.loadOffice!(), staleTime: 60_000, retry: false })
  if (!s.loadOffice) return <Generic s={s} note="Office files can be downloaded and opened in your editor." />
  if (q.isLoading) return <Loading />
  if (q.isError) return <Failed s={s} msg="Couldn’t extract text from this file." />
  const segs = q.data!.segments
  return (
    <div className="h-full overflow-auto px-8 py-6">
      <div className="mx-auto max-w-3xl">
        <p className="mb-4 rounded-lg bg-surface-2 px-3 py-2 text-xs text-muted">Text extracted from {s.name}. Formatting isn’t shown; download the file for the full document.</p>
        {segs.length === 0 && <p className="text-sm text-muted">No text found.</p>}
        {segs.map((g, i) => (
          <section key={i} className="mb-5">
            {segs.length > 1 || g.loc !== 'Document' ? <h3 className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted">{g.loc}</h3> : null}
            <pre className="whitespace-pre-wrap break-words font-sans text-sm leading-relaxed">{g.text.replace(/\n{3,}/g, '\n\n').trim()}</pre>
          </section>
        ))}
        {q.data!.truncated && <p className="text-xs text-warn">Truncated — download for the rest.</p>}
      </div>
    </div>
  )
}

export function FileViewer({ s }: { s: PreviewSource }) {
  const kind = kindFor(s)
  switch (kind) {
    case 'image': return <div className="flex h-full items-center justify-center overflow-auto bg-black/5 p-4 dark:bg-white/5"><img src={s.contentUrl} alt={s.name} className="max-h-full max-w-full rounded object-contain" /></div>
    case 'video': return <div className="flex h-full items-center justify-center bg-black"><video key={s.contentUrl} src={s.contentUrl} controls autoPlay playsInline className="max-h-full max-w-full" /></div>
    case 'audio': return <div className="flex h-full flex-col items-center justify-center gap-6 p-8"><Thumb e={{ id: 0, name: s.name, path: '', is_dir: false, size: 0, mtime: 0, mime: s.mime, ext: s.ext, access: 'read' }} className="h-28 w-28 rounded-2xl" /><audio key={s.contentUrl} src={s.contentUrl} controls autoPlay className="w-full max-w-md" /></div>
    case 'pdf': return <iframe title={s.name} src={s.contentUrl} className="h-full w-full border-0 bg-white" />
    case 'markdown': return <MarkdownView s={s} />
    case 'code': case 'text': return <TextView s={s} kind={kind} />
    case 'office': return <OfficeView s={s} />
    default: return <Generic s={s} />
  }
}
