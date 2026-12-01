import { Lock, Sparkles, TriangleAlert } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { ExtBadge } from '@/components/FileIcon'
import { Spinner } from '@/components/ui'
import { filesUrl, parentPath } from '@/lib/files'
import type { Source } from '@/lib/types'

import { getCsrf } from '@/lib/api'

interface State { text: string; sources: Source[]; model?: string; leaves?: boolean; status: 'idle' | 'loading' | 'streaming' | 'done' | 'error'; error?: string }

async function* sse(res: Response): AsyncGenerator<{ event: string; data: any }> {
  const reader = res.body!.getReader()
  const dec = new TextDecoder()
  let buf = ''
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    buf += dec.decode(value, { stream: true })
    let i: number
    while ((i = buf.indexOf('\n\n')) >= 0) {
      const block = buf.slice(0, i); buf = buf.slice(i + 2)
      let event = 'message'; let data = ''
      for (const line of block.split('\n')) { if (line.startsWith('event:')) event = line.slice(6).trim(); else if (line.startsWith('data:')) data += line.slice(5).trim() }
      if (data) { try { yield { event, data: JSON.parse(data) } } catch { /* keepalive */ } }
    }
  }
}

function withCitations(text: string, sources: Source[], open: (s: Source) => void): ReactNode[] {
  const out: ReactNode[] = []
  const re = /\[(\d+)\]/g
  let last = 0; let m: RegExpExecArray | null
  while ((m = re.exec(text))) {
    out.push(text.slice(last, m.index))
    const n = Number(m[1]); const s = sources.find((x) => x.n === n)
    out.push(s
      ? <button key={m.index} onClick={() => open(s)} title={s.name} className="mx-0.5 inline-flex h-[18px] min-w-[18px] -translate-y-px items-center justify-center rounded-md bg-primary-soft px-1 text-[11px] font-bold text-primary-ink hover:bg-primary-line">{n}</button>
      : m[0])
    last = m.index + m[0].length
  }
  out.push(text.slice(last))
  return out
}

export function AskPanel({ q, scope }: { q: string; scope?: string }) {
  const nav = useNavigate()
  const [st, setSt] = useState<State>({ text: '', sources: [], status: 'idle' })
  const ctrl = useRef<AbortController | null>(null)
  useEffect(() => {
    if (!q.trim()) return
    ctrl.current?.abort()
    const c = new AbortController(); ctrl.current = c
    setSt({ text: '', sources: [], status: 'loading' })
    ;(async () => {
      try {
        const res = await fetch('/api/v1/ask', { method: 'POST', credentials: 'same-origin', signal: c.signal, headers: { 'Content-Type': 'application/json', ...(getCsrf() ? { 'X-CSRF-Token': getCsrf()! } : {}) }, body: JSON.stringify({ q, scope: scope || undefined }) })
        if (!res.ok) { const j = await res.json().catch(() => ({})); throw new Error(j.message ?? res.statusText) }
        for await (const ev of sse(res)) {
          if (ev.event === 'sources') setSt((s) => ({ ...s, sources: ev.data.sources, model: ev.data.model, leaves: ev.data.leaves_network, status: 'streaming' }))
          else if (ev.event === 'delta') setSt((s) => ({ ...s, text: s.text + ev.data.text, status: 'streaming' }))
          else if (ev.event === 'error') throw new Error(ev.data.message)
          else if (ev.event === 'done') setSt((s) => ({ ...s, status: 'done' }))
        }
        setSt((s) => (s.status === 'streaming' ? { ...s, status: 'done' } : s))
      } catch (e) {
        if ((e as Error).name !== 'AbortError') setSt((s) => ({ ...s, status: 'error', error: (e as Error).message }))
      }
    })()
    return () => c.abort()
  }, [q, scope])

  const go = (s: Source) => nav(`${filesUrl(parentPath(s.path))}?preview=${encodeURIComponent(s.path)}`)
  return (
    <div className="flex flex-col gap-6">
      <section aria-label="Answer" aria-live="polite" className="rounded-xl border border-primary-line bg-primary-soft/60 p-5">
        <div className="mb-3 flex items-center gap-2 text-xs font-semibold text-teal">
          <Sparkles className="h-4 w-4" aria-hidden />
          <span>Answer · {st.model ?? '…'} {st.leaves ? 'via a cloud provider' : 'on your network'} · {st.sources.length} {st.sources.length === 1 ? 'source' : 'sources'}</span>
        </div>
        {st.leaves && <div className="mb-3 flex items-center gap-2 rounded-lg bg-warn-soft px-3 py-2 text-xs font-medium text-warn"><TriangleAlert className="h-4 w-4 shrink-0" />Excerpts from the matching files were sent to this provider to write the answer.</div>}
        {st.status === 'loading' && <div className="flex items-center gap-2 text-sm text-muted"><Spinner className="h-4 w-4" />Searching your files…</div>}
        {st.text && <p className="whitespace-pre-wrap text-[15px] leading-relaxed">{withCitations(st.text, st.sources, go)}{st.status === 'streaming' && <span className="ml-0.5 inline-block h-4 w-1.5 animate-pulse bg-fg/60 align-middle" />}</p>}
        {st.status === 'error' && <p role="alert" className="text-sm text-danger">{st.error}</p>}
      </section>
      {st.sources.length > 0 && (
        <div>
          <h2 className="mb-3 text-sm font-semibold">Sources and related files</h2>
          <ol className="flex flex-col gap-3">
            {st.sources.map((s) => (
              <li key={s.n}>
                <button onClick={() => go(s)} className="flex w-full min-w-0 gap-3 overflow-hidden rounded-xl border border-line bg-surface p-4 text-left hover:border-line-strong">
                  <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-primary-soft text-xs font-bold text-primary-ink">{s.n}</span>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2"><ExtBadge e={{ ext: s.ext, is_dir: false }} /><span className="min-w-0 text-sm font-semibold [overflow-wrap:anywhere]">{s.name}</span><span className="min-w-0 max-w-full truncate text-xs text-muted">{parentPath(s.path)}</span></div>
                    {s.snippet && <p className="mt-1.5 text-[13px] leading-relaxed text-fg-2">{s.snippet.map((p, i) => (p.h ? <mark key={i}>{p.t}</mark> : <span key={i}>{p.t}</span>))}</p>}
                    {s.loc && <div className="mt-1 text-xs text-muted">{s.loc}</div>}
                  </div>
                </button>
              </li>
            ))}
          </ol>
        </div>
      )}
    </div>
  )
}

export function PrivacyPill({ leaves, localOnly }: { leaves?: boolean; localOnly: boolean }) {
  return leaves
    ? <span className="inline-flex items-center gap-1.5 rounded-full bg-warn-soft px-3 py-1 text-xs font-semibold text-warn"><TriangleAlert className="h-3.5 w-3.5" />Cloud provider · content leaves your network</span>
    : <span className="inline-flex items-center gap-1.5 rounded-full bg-ok-soft px-3 py-1 text-xs font-semibold text-teal"><Lock className="h-3.5 w-3.5" />{localOnly ? 'Local only · nothing leaves your network' : 'Local provider · nothing leaves your network'}</span>
}
