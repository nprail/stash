import { useQuery } from '@tanstack/react-query'
import { ChevronRight } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Dialog } from '@/components/dialog'
import { FolderGlyph } from '@/components/FileIcon'
import { Button, Empty, ErrorNote, Spinner } from '@/components/ui'
import { api } from '@/lib/api'
import { crumbs } from '@/lib/files'
import type { Level, ListResponse } from '@/lib/types'

export function FolderPicker({ open, onOpenChange, title, confirm, startAt, exclude = [], onPick }: {
  open: boolean; onOpenChange: (b: boolean) => void; title: string; confirm: string; startAt: string; exclude?: string[]; onPick: (dest: string) => Promise<unknown>
}) {
  const [path, setPath] = useState(startAt)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<unknown>(null)
  useEffect(() => { if (open) { setPath(startAt); setErr(null) } }, [open, startAt])
  const q = useQuery({ queryKey: ['picker', path], enabled: open, queryFn: () => api.get<ListResponse>('/files', { path, type: 'folder', limit: 500 }) })
  const access: Level | undefined = q.data?.access
  const folders = (q.data?.items ?? []).filter((i) => i.is_dir && !exclude.some((x) => i.path === x || i.path.startsWith(x + '/')))
  const parts = crumbs(path)
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={title}
      footer={<>
        <Button onClick={() => onOpenChange(false)}>Cancel</Button>
        <Button variant="primary" loading={busy} disabled={path === '/' || access !== 'write'} onClick={async () => {
          setBusy(true); setErr(null)
          try { await onPick(path); onOpenChange(false) } catch (e) { setErr(e) } finally { setBusy(false) }
        }}>{confirm}</Button>
      </>}>
      <nav aria-label="Destination" className="mb-2 flex flex-wrap items-center gap-1 text-sm text-muted">
        <button className="rounded px-1 hover:bg-surface-2 hover:text-fg" onClick={() => setPath('/')}>Drives</button>
        {parts.map((c) => (<span key={c.path} className="flex items-center gap-1"><ChevronRight className="h-3.5 w-3.5" /><button className="rounded px-1 hover:bg-surface-2 hover:text-fg" onClick={() => setPath(c.path)}>{c.name}</button></span>))}
      </nav>
      <div className="h-64 overflow-y-auto rounded-lg border border-line">
        {q.isLoading ? <div className="flex h-full items-center justify-center"><Spinner /></div> : folders.length === 0 ? <Empty title="No subfolders">You can still choose this folder.</Empty> :
          folders.map((f) => (
            <button key={f.path} onClick={() => setPath(f.path)} className="flex w-full items-center gap-3 border-b border-line px-3 py-2.5 text-left text-sm last:border-0 hover:bg-surface-2">
              <FolderGlyph size={20} /><span className="truncate">{f.name}</span><ChevronRight className="ml-auto h-4 w-4 text-muted" />
            </button>
          ))}
      </div>
      {path !== '/' && access && access !== 'write' && <p className="mt-2 text-xs text-danger">You can’t write to this folder.</p>}
      <div className="mt-2"><ErrorNote error={err} /></div>
    </Dialog>
  )
}
