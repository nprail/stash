import * as D from '@radix-ui/react-dialog'
import { useQuery } from '@tanstack/react-query'
import { ChevronLeft, ChevronRight, Download, FilePen, FolderOpen, Link2, X } from 'lucide-react'
import { useEffect } from 'react'
import { IconButton } from '@/components/ui'
import { api, fetchText, urls } from '@/lib/api'
import { docFormat } from '@/lib/docs'
import { bytes, date } from '@/lib/format'
import { baseName, kindOf, parentPath, previewable } from '@/lib/files'
import type { Entry } from '@/lib/types'
import { FileViewer, type PreviewSource } from './viewers'

export function sourceFor(e: Pick<Entry, 'path' | 'name' | 'ext' | 'mime' | 'size'>): PreviewSource {
  return {
    name: e.name, ext: e.ext ?? null, mime: e.mime ?? null, size: e.size,
    contentUrl: urls.content(e.path), downloadUrl: urls.content(e.path, true),
    loadText: (max) => fetchText(e.path, max),
    loadOffice: () => api.get('/files/text', { path: e.path }),
  }
}

export function PreviewDialog({ path, siblings, onClose, onNavigate, onShare, onReveal, onEdit }: {
  path: string | null; siblings: Entry[]; onClose: () => void; onNavigate: (p: string) => void; onShare?: (e: Entry) => void; onReveal?: (e: Entry) => void; onEdit?: (e: Entry) => void
}) {
  const open = path !== null
  const known = siblings.find((s) => s.path === path)
  const info = useQuery({ queryKey: ['info', path], enabled: open && !known, queryFn: () => api.get<Entry>('/files/info', { path: path! }) })
  const e = known ?? info.data
  const list = siblings.filter((s) => !s.is_dir && previewable(s))
  const idx = list.findIndex((s) => s.path === path)
  const go = (d: number) => { const n = list[idx + d]; if (n) onNavigate(n.path) }
  useEffect(() => {
    if (!open) return
    const h = (ev: KeyboardEvent) => {
      if (ev.target instanceof HTMLElement && /^(INPUT|TEXTAREA|VIDEO|AUDIO)$/.test(ev.target.tagName)) return
      if (ev.key === 'ArrowRight') go(1)
      if (ev.key === 'ArrowLeft') go(-1)
    }
    addEventListener('keydown', h)
    return () => removeEventListener('keydown', h)
  })
  return (
    <D.Root open={open} onOpenChange={(b) => { if (!b) onClose() }}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-50 bg-black/60" />
        <D.Content aria-describedby={undefined} className="fixed inset-2 z-50 flex animate-in flex-col overflow-hidden rounded-2xl border border-line bg-surface shadow-pop sm:inset-6">
          <header className="flex items-center gap-2 border-b border-line px-4 py-2.5">
            <div className="min-w-0 flex-1">
              <D.Title className="truncate text-sm font-semibold">{e?.name ?? (path ? baseName(path) : '')}</D.Title>
              <div className="truncate text-xs text-muted">{e ? `${parentPath(e.path)} · ${bytes(e.size)} · ${date(e.mtime)}` : ''}</div>
            </div>
            {idx >= 0 && <span className="hidden text-xs text-muted sm:block">{idx + 1} / {list.length}</span>}
            <IconButton label="Previous file" disabled={idx <= 0} onClick={() => go(-1)}><ChevronLeft className="h-5 w-5" /></IconButton>
            <IconButton label="Next file" disabled={idx < 0 || idx >= list.length - 1} onClick={() => go(1)}><ChevronRight className="h-5 w-5" /></IconButton>
            {e && onEdit && docFormat(e) && e.access === 'write' && <button onClick={() => onEdit(e)} className="inline-flex h-9 items-center gap-1.5 rounded-lg px-2.5 text-[13px] font-medium text-fg-2 hover:bg-surface-2"><FilePen className="h-[18px] w-[18px]" /><span className="hidden sm:inline">Edit</span></button>}
            {e && onShare && <IconButton label="Share" className="hidden sm:inline-flex" onClick={() => onShare(e)}><Link2 className="h-[18px] w-[18px]" /></IconButton>}
            {e && onReveal && <IconButton label="Show in folder" className="hidden sm:inline-flex" onClick={() => onReveal(e)}><FolderOpen className="h-[18px] w-[18px]" /></IconButton>}
            {e && <a href={urls.content(e.path, true)} aria-label="Download" title="Download" className="inline-flex h-9 w-9 items-center justify-center rounded-lg text-fg-2 hover:bg-surface-2"><Download className="h-[18px] w-[18px]" /></a>}
            <D.Close aria-label="Close preview" className="inline-flex h-11 w-11 items-center justify-center rounded-lg text-fg-2 hover:bg-surface-2 sm:h-9 sm:w-9"><X className="h-5 w-5" /></D.Close>
          </header>
          <div className="min-h-0 flex-1">{e && kindOf(e) !== 'folder' ? <FileViewer key={e.path} s={sourceFor(e)} /> : <div className="p-10 text-center text-sm text-muted">{info.isError ? 'File not found.' : 'Loading…'}</div>}</div>
        </D.Content>
      </D.Portal>
    </D.Root>
  )
}
