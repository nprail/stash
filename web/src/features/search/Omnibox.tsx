import { useQuery } from '@tanstack/react-query'
import clsx from 'clsx'
import { Loader2, Search, Sparkles } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { ExtBadge, FolderGlyph } from '@/components/FileIcon'
import { api } from '@/lib/api'
import { parentPath, filesUrl } from '@/lib/files'
import { useDebounced, useHotkey, useMe } from '@/lib/hooks'
import type { SearchResult } from '@/lib/types'

const QUESTION = /^(what|who|when|where|why|how|which|is|are|do|does|did|can|could|should|summari[sz]e|find out)\b|\?$/i

export function searchUrl(q: string, mode: string) { return `/search?q=${encodeURIComponent(q)}&mode=${mode}` }

export function Omnibox() {
  const nav = useNavigate()
  const loc = useLocation()
  const me = useMe().data
  const ai = !!me?.ai.enabled
  const input = useRef<HTMLInputElement>(null)
  const box = useRef<HTMLDivElement>(null)
  const [q, setQ] = useState('')
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)

  useEffect(() => {
    if (loc.pathname === '/search') setQ(new URLSearchParams(loc.search).get('q') ?? '')
  }, [loc.pathname, loc.search])
  useHotkey('/', (e) => { e.preventDefault(); input.current?.focus(); input.current?.select() })
  useEffect(() => {
    const h = (e: MouseEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false) }
    document.addEventListener('mousedown', h)
    return () => document.removeEventListener('mousedown', h)
  }, [])

  const dq = useDebounced(q.trim(), 160)
  const quick = useQuery({ queryKey: ['quick', dq], enabled: open && dq.length > 0, queryFn: () => api.get<SearchResult>('/search', { q: dq, mode: 'names', limit: 6 }), staleTime: 10_000 })
  const hits = dq === q.trim() ? quick.data?.hits ?? [] : []
  const actions = q.trim() ? [{ k: 'content', label: `Search file contents for “${q.trim()}”`, icon: <Search className="h-4 w-4" /> }, ...(ai ? [{ k: 'ask', label: `Ask: ${q.trim()}`, icon: <Sparkles className="h-4 w-4 text-teal" /> }] : [])] : []
  const total = actions.length + hits.length

  const run = (i: number) => {
    setOpen(false)
    if (i < actions.length) { nav(searchUrl(q.trim(), actions[i].k)); return }
    const h = hits[i - actions.length]
    if (!h) return
    input.current?.blur()
    nav(h.is_dir ? filesUrl(h.path) : `${filesUrl(parentPath(h.path))}?preview=${encodeURIComponent(h.path)}`)
  }

  return (
    <div ref={box} className="relative min-w-0 max-w-[640px] flex-1">
      <div className="flex h-11 items-center gap-2.5 rounded-xl border border-line-strong bg-bg px-3.5 text-sm text-muted focus-within:border-primary focus-within:bg-surface focus-within:ring-2 focus-within:ring-primary/25">
        <Search className="h-[18px] w-[18px] shrink-0" aria-hidden />
        <input
          ref={input} value={q} role="combobox" aria-expanded={open && total > 0} aria-controls="omni-list" aria-label="Search files, or ask a question"
          placeholder={ai ? 'Search files, or ask a question…' : 'Search files…'}
          className="min-w-0 flex-1 bg-transparent text-fg outline-none placeholder:text-muted" style={{ outline: 'none' }}
          onChange={(e) => { setQ(e.target.value); setOpen(true); setActive(0) }}
          onFocus={() => setOpen(true)}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown') { e.preventDefault(); setActive((a) => Math.min(total - 1, a + 1)) }
            else if (e.key === 'ArrowUp') { e.preventDefault(); setActive((a) => Math.max(0, a - 1)) }
            else if (e.key === 'Escape') { setOpen(false); input.current?.blur() }
            else if (e.key === 'Enter' && q.trim()) {
              e.preventDefault()
              if (active === 0 && ai && QUESTION.test(q.trim())) { setOpen(false); nav(searchUrl(q.trim(), 'ask')) } else run(active)
            }
          }}
        />
        {quick.isFetching && open ? <Loader2 className="h-4 w-4 animate-spin" aria-hidden /> : <kbd className="hidden sm:inline">/</kbd>}
      </div>
      {open && total > 0 && (
        <ul id="omni-list" role="listbox" className="absolute left-0 right-0 top-[calc(100%+6px)] z-40 animate-in overflow-hidden rounded-xl border border-line bg-surface py-1 shadow-pop">
          {actions.map((a, i) => (
            <li key={a.k} role="option" aria-selected={active === i} onMouseEnter={() => setActive(i)} onMouseDown={(e) => { e.preventDefault(); run(i) }}
              className={clsx('flex cursor-pointer items-center gap-3 px-3.5 py-2.5 text-sm', active === i && 'bg-surface-2')}>
              <span className="text-muted">{a.icon}</span><span className="truncate">{a.label}</span>
            </li>
          ))}
          {hits.length > 0 && <li className="px-3.5 pb-1 pt-2 text-[11px] font-semibold uppercase tracking-wider text-muted" aria-hidden>Files and folders</li>}
          {hits.map((h, j) => {
            const i = actions.length + j
            return (
              <li key={h.id} role="option" aria-selected={active === i} onMouseEnter={() => setActive(i)} onMouseDown={(e) => { e.preventDefault(); run(i) }}
                className={clsx('flex cursor-pointer items-center gap-3 px-3.5 py-2 text-sm', active === i && 'bg-surface-2')}>
                {h.is_dir ? <FolderGlyph size={22} /> : <ExtBadge e={h} />}
                <div className="min-w-0"><div className="truncate font-medium">{h.name}</div><div className="truncate text-xs text-muted">{parentPath(h.path)}</div></div>
              </li>
            )
          })}
        </ul>
      )}
    </div>
  )
}
