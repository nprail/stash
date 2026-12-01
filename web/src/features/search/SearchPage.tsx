import { useQueries, useQuery } from '@tanstack/react-query'
import clsx from 'clsx'
import { SearchX } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { ExtBadge, FolderGlyph } from '@/components/FileIcon'
import { Empty, Field, Select, Spinner } from '@/components/ui'
import { api } from '@/lib/api'
import { filesUrl, parentPath } from '@/lib/files'
import { bytes, date } from '@/lib/format'
import { useIndexStatus, useMe } from '@/lib/hooks'
import type { ListResponse, SearchHit, SearchResult } from '@/lib/types'
import { AskPanel, PrivacyPill } from './AskPanel'

const KIND_LABEL: Record<string, string> = { keyword: 'Keyword', semantic: 'Semantic', both: 'Semantic + keyword', name: 'Name' }
const TYPES: [string, string][] = [['pdf', 'PDF'], ['markdown', 'Markdown'], ['document', 'Document'], ['spreadsheet', 'Spreadsheet'], ['presentation', 'Presentation'], ['image', 'Image'], ['code', 'Code'], ['text', 'Text'], ['archive', 'Archive']]
const EXT_TYPE: Record<string, string> = { pdf: 'pdf', md: 'markdown', markdown: 'markdown', doc: 'document', docx: 'document', odt: 'document', rtf: 'document', xls: 'spreadsheet', xlsx: 'spreadsheet', csv: 'spreadsheet', tsv: 'spreadsheet', ods: 'spreadsheet', ppt: 'presentation', pptx: 'presentation', key: 'presentation', jpg: 'image', jpeg: 'image', png: 'image', gif: 'image', webp: 'image', heic: 'image', zip: 'archive', gz: 'archive', tar: 'archive', '7z': 'archive', txt: 'text', log: 'text' }
const typeOf = (h: SearchHit) => EXT_TYPE[(h.ext ?? '').toLowerCase()] ?? (/^(rs|py|js|ts|tsx|jsx|go|java|c|cpp|h|swift|sh|rb|css|html|json|ya?ml|toml)$/.test(h.ext ?? '') ? 'code' : 'other')
const AFTER: [string, string, number][] = [['any', 'Any time', 0], ['day', 'Past 24 hours', 86400], ['week', 'Past 7 days', 7 * 86400], ['month', 'Past 30 days', 30 * 86400], ['year', 'Past year', 365 * 86400]]

export function SearchPage() {
  const nav = useNavigate()
  const me = useMe().data!
  const [sp, setSp] = useSearchParams()
  const q = (sp.get('q') ?? '').trim()
  const ai = me.ai.enabled
  let mode = sp.get('mode') ?? 'content'
  if (mode === 'ask' && !ai) mode = 'content'
  const [types, setTypes] = useState<string[]>([])
  const [folder, setFolder] = useState('')
  const [when, setWhen] = useState('any')
  const roots = (useIndexStatus().data?.roots ?? []) as { name: string }[]
  const rootFolders = useQueries({ queries: roots.map((r) => ({ queryKey: ['picker', `/${r.name}`], queryFn: () => api.get<ListResponse>('/files', { path: `/${r.name}`, type: 'folder', limit: 100 }) })) })
  const folderOpts = useMemo(() => {
    const o: { v: string; l: string }[] = []
    roots.forEach((r, i) => { o.push({ v: `/${r.name}`, l: `All of ${r.name}` }); for (const f of rootFolders[i]?.data?.items ?? []) if (f.is_dir) o.push({ v: f.path, l: `${r.name} / ${f.name}` }) })
    return o
  }, [roots, rootFolders])

  const after = AFTER.find((a) => a[0] === when)![2]
  const apiMode = mode === 'names' ? 'names' : 'hybrid'
  const base = { q, mode: apiMode, folder: folder || undefined, after: after ? Math.floor(Date.now() / 1000) - after : undefined }
  const res = useQuery({ queryKey: ['search', base, types], enabled: !!q && mode !== 'ask', queryFn: () => api.get<SearchResult>('/search', { ...base, type: types.join(',') || undefined, limit: 50 }) })
  const facets = useQuery({ queryKey: ['search-facets', base], enabled: !!q && mode === 'content', queryFn: () => api.get<SearchResult>('/search', { ...base, limit: 100 }) })
  const counts = useMemo(() => { const c: Record<string, number> = {}; for (const h of facets.data?.hits ?? []) c[typeOf(h)] = (c[typeOf(h)] ?? 0) + 1; return c }, [facets.data])

  const setMode = (m: string) => setSp((p) => { const n = new URLSearchParams(p); n.set('mode', m); return n })
  const tabs: [string, string][] = [['names', 'Names'], ['content', 'Content'], ...(ai ? [['ask', 'Ask'] as [string, string]] : [])]
  const open = (h: SearchHit) => nav(h.is_dir ? filesUrl(h.path) : `${filesUrl(parentPath(h.path))}?preview=${encodeURIComponent(h.path)}`)
  const hits = res.data?.hits ?? []

  return (
    <div className="flex flex-col">
      <div className="flex flex-wrap items-center gap-4 border-b border-line bg-surface px-4 py-3 md:px-8">
        <h1 className="min-w-0 truncate text-lg font-semibold">{q ? <>Results for <span className="text-primary">“{q}”</span></> : 'Search'}</h1>
        <div role="tablist" aria-label="Search mode" className="flex rounded-xl bg-surface-2 p-1">
          {tabs.map(([k, l]) => <button key={k} role="tab" aria-selected={mode === k} onClick={() => setMode(k)} className={clsx('h-8 rounded-lg px-4 text-[13px] font-semibold', mode === k ? 'bg-surface text-primary-ink shadow-sm' : 'text-muted hover:text-fg')}>{l}</button>)}
        </div>
        {ai && <span className="ml-auto"><PrivacyPill leaves={me.ai.leaves_network} localOnly={me.ai.local_only} /></span>}
      </div>
      <div className="mx-auto flex w-full max-w-6xl flex-col gap-8 px-4 py-6 md:px-8 lg:flex-row">
        <div className="min-w-0 flex-1">
          {!q ? <Empty icon={<SearchX className="h-6 w-6" />} title="Search your files">Type in the search bar above. Press <kbd>/</kbd> anywhere to jump to it.</Empty>
            : mode === 'ask' ? <AskPanel q={q} scope={folder || undefined} />
            : res.isLoading ? <div className="flex justify-center py-16"><Spinner /></div>
            : res.isError ? <div role="alert" className="rounded-lg bg-danger-soft px-3 py-2 text-sm text-danger">{(res.error as Error).message}</div>
            : hits.length === 0 ? <Empty icon={<SearchX className="h-6 w-6" />} title="No matches">{mode === 'names' ? 'No file or folder names look like that.' : 'Nothing in your indexed files matches. Newly added files can take a moment to be indexed.'}</Empty>
            : (<>
              <div className="mb-3 flex flex-wrap items-baseline justify-between gap-2">
                <h2 className="text-sm font-semibold">{mode === 'names' ? 'Files and folders' : 'Matching files'} <span className="font-normal text-muted">· {hits.length}{hits.length >= 50 ? '+' : ''}</span></h2>
                <span className="text-xs text-muted">{mode === 'names' ? `${res.data!.keyword_ms} ms` : res.data!.semantic ? `Hybrid ranking · ${res.data!.keyword_ms} ms keyword + ${res.data!.semantic_ms} ms semantic` : `Keyword ranking · ${res.data!.keyword_ms} ms`}</span>
              </div>
              <ol className="flex flex-col gap-3">
                {hits.map((h, i) => (
                  <li key={h.id + ':' + (h.chunk_id ?? '')}>
                    <button onClick={() => open(h)} className="flex w-full min-w-0 gap-3 overflow-hidden rounded-xl border border-line bg-surface p-4 text-left hover:border-line-strong">
                      <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-primary-soft text-xs font-bold text-primary-ink">{i + 1}</span>
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                          {h.is_dir ? <FolderGlyph size={20} /> : <ExtBadge e={h} />}
                          <span className="min-w-0 text-sm font-semibold [overflow-wrap:anywhere]">{h.name}</span>
                          <span className="min-w-0 max-w-full truncate text-xs text-muted">{parentPath(h.path)}</span>
                          {mode !== 'names' && <span className="text-xs font-semibold text-teal" title="Relative to the best match">{h.relevance}% match</span>}
                        </div>
                        {h.snippet && <p className="mt-1.5 text-[13px] leading-relaxed text-fg-2">{h.snippet.map((p, j) => (p.h ? <mark key={j}>{p.t}</mark> : <span key={j}>{p.t}</span>))}</p>}
                        <div className="mt-1 text-xs text-muted">{mode === 'names' ? `${date(h.mtime)}${h.is_dir ? '' : ` · ${bytes(h.size)}`}` : `${h.loc ? `${h.loc} · ` : ''}${KIND_LABEL[h.kind] ?? h.kind}`}</div>
                      </div>
                    </button>
                  </li>
                ))}
              </ol>
            </>)}
        </div>
        <aside aria-label="Filters" className="flex w-full shrink-0 flex-col gap-5 lg:w-60">
          <div className="text-xs font-semibold uppercase tracking-wider text-muted">Filters</div>
          {mode === 'content' && (
            <fieldset className="flex flex-col gap-2"><legend className="mb-1 text-xs font-semibold text-muted">Type</legend>
              {TYPES.filter(([k]) => counts[k] || types.includes(k)).map(([k, l]) => (
                <label key={k} className="flex cursor-pointer items-center gap-2 text-sm"><input type="checkbox" className="h-4 w-4" checked={types.includes(k)} onChange={(e) => setTypes((t) => (e.target.checked ? [...t, k] : t.filter((x) => x !== k)))} />{l}<span className="ml-auto text-xs text-muted">{counts[k] ?? 0}</span></label>
              ))}
              {Object.keys(counts).length === 0 && <span className="text-xs text-muted">—</span>}
            </fieldset>
          )}
          <Field label="Folder" htmlFor="f-folder"><Select id="f-folder" value={folder} onChange={(e) => setFolder(e.target.value)}><option value="">All drives</option>{folderOpts.map((o) => <option key={o.v} value={o.v}>{o.l}</option>)}</Select></Field>
          {mode !== 'ask' && <Field label="Modified" htmlFor="f-date"><Select id="f-date" value={when} onChange={(e) => setWhen(e.target.value)}>{AFTER.map(([k, l]) => <option key={k} value={k}>{l}</option>)}</Select></Field>}
          <p className="rounded-lg bg-surface-2 p-3 text-xs leading-relaxed text-muted">Files in folders marked <strong>.stash-noai</strong> are never embedded or sent to a model.</p>
        </aside>
      </div>
    </div>
  )
}
